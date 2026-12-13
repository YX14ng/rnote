//! A selection dragged over the page: the page without it and the selection alone, with what
//! the selector draws over it, are drawn once, and each frame of the drag lays the selection
//! over the page where it moved to.
//!
//! Only for a selection of handwriting and pictures that a whole frame draws above whatever
//! it covers: a highlighter is blended over the ink under it, and ink lies on pictures, so a
//! selection with a highlighter, under one, or with ink of the rest on its pictures keeps the
//! frames drawn as usual.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::Arc;

use parry2d_f64::bounding_volume::{Aabb, BoundingVolume};
use parry2d_f64::math::Vector2;
use rnote_compose::shapes::Shapeable;
use rnote_engine::engine::strokecontent::LayeredStroke;
use rnote_engine::store::chrono_comp::StrokeLayer;
use rnote_engine::strokes::Stroke;

use super::Kept;
use crate::render::{Scene, new_surface};

/// How far, relative to the coordinates, bounds may be off a common move and still count.
const SAME_MOVE_TOLERANCE: f64 = 1e-9;

#[derive(Default)]
pub(super) struct DragLayer {
    dragging: RefCell<Option<Dragging>>,
    frames: Cell<usize>,
}

struct Dragging {
    base: cairo::ImageSurface,
    layer: cairo::ImageSurface,
    // The strokes not selected, as the base shows them.
    others: Vec<(Arc<Stroke>, Aabb)>,
    // The bounds of the selected strokes as the layer shows them, in drawing order.
    selection: Vec<Aabb>,
}

/// The strokes on screen as the selection being dragged and the rest, when the selection
/// can be laid over the rest.
pub(super) struct Split {
    others: Vec<LayeredStroke>,
    selection: Vec<LayeredStroke>,
}

impl Split {
    pub(super) fn of(scene: &Scene<'_>, content: &[LayeredStroke]) -> Option<Self> {
        let selected: HashSet<*const Stroke> =
            scene.dragged_selection()?.iter().map(|layered| Arc::as_ptr(&layered.stroke)).collect();
        let is_selected =
            |layered: &LayeredStroke| selected.contains(&Arc::as_ptr(&layered.stroke));
        let ink = |layered: &LayeredStroke| matches!(layered.layer, StrokeLayer::UserLayer(_));
        let picture = |layered: &LayeredStroke| {
            matches!(layered.layer, StrokeLayer::Image | StrokeLayer::Document)
        };
        // The selected ink is drawn after all other ink, so it lies on top of it.
        if let Some(first) = content.iter().position(|layered| is_selected(layered) && ink(layered))
            && content[first..].iter().any(|layered| !is_selected(layered) && ink(layered))
        {
            return None;
        }
        let (selection, others): (Vec<LayeredStroke>, Vec<LayeredStroke>) =
            content.iter().cloned().partition(is_selected);
        if !selection.iter().all(|layered| ink(layered) || picture(layered)) {
            return None;
        }
        let merged = |strokes: &mut dyn Iterator<Item = &LayeredStroke>| {
            strokes.map(|layered| layered.stroke.bounds()).reduce(|a, b| a.merged(&b))
        };
        let area = merged(&mut selection.iter())?;
        let pictures = merged(&mut selection.iter().filter(|layered| picture(layered)));
        // Laid on top, the selection would cover what a whole frame draws over it: the
        // highlighters, and any ink on its pictures.
        let covered = others.iter().any(|layered| {
            let bounds = layered.stroke.bounds();
            (layered.layer == StrokeLayer::Highlighter && bounds.intersects(&area))
                || (ink(layered) && pictures.is_some_and(|pictures| bounds.intersects(&pictures)))
        });
        (!covered).then_some(Self { others, selection })
    }

    /// The strokes not selected with their bounds, as a kept frame lists them.
    pub(super) fn others(&self) -> Vec<(Arc<Stroke>, Aabb)> {
        with_bounds(&self.others)
    }
}

impl DragLayer {
    /// How many frames were laid together from the page and the dragged selection.
    #[cfg(test)]
    pub(super) fn frames(&self) -> usize {
        self.frames.get()
    }

    /// The drag ended, or can't go on this way: the layers go. Returns whether it was going.
    pub(super) fn stop(&self) -> bool {
        self.dragging.borrow_mut().take().is_some()
    }

    /// Lays the frame of `scene` into `kept`, which shows the same view, from the page and the
    /// dragged selection, drawing them first if the drag just started. False when it can't.
    pub(super) fn render(
        &self,
        scene: &Scene<'_>,
        split: &Split,
        kept: &mut Kept,
    ) -> anyhow::Result<bool> {
        let others = split.others();
        let selection: Vec<Aabb> = split.selection.iter().map(|l| l.stroke.bounds()).collect();
        let mut dragging = self.dragging.borrow_mut();
        let goes_on = dragging.as_ref().is_some_and(|dragging| {
            same_strokes(&dragging.others, &others)
                && common_move(&dragging.selection, &selection).is_some()
        });
        if !goes_on {
            let layout = scene.layout;
            let base = new_surface(layout.width, layout.height)?;
            scene.draw_base(&base, &split.others, None)?;
            let layer = new_surface(layout.width, layout.height)?;
            scene.draw_ink(&layer, &split.selection)?;
            // The selector's highlight and frame of the selection, which move along with it:
            // drawn each frame they would cost as much as the selection.
            scene.draw_pen(&layer)?;
            *dragging = Some(Dragging { base, layer, others, selection: selection.clone() });
        }
        let dragging = dragging.as_ref().expect("drawn by now");
        let Some(moved) = common_move(&dragging.selection, &selection) else {
            return Ok(false);
        };
        let zoom = scene.viewport.zoom;
        let cx = cairo::Context::new(&kept.surface)?;
        cx.set_operator(cairo::Operator::Source);
        dragging.base.flush();
        cx.set_source_surface(&dragging.base, 0.0, 0.0)?;
        cx.paint()?;
        cx.set_operator(cairo::Operator::Over);
        dragging.layer.flush();
        // Whole pixels, so the layer stays sharp; the drop draws it exactly where it landed.
        cx.set_source_surface(&dragging.layer, (moved.x * zoom).round(), (moved.y * zoom).round())?;
        cx.paint()?;
        self.frames.set(self.frames.get() + 1);
        Ok(true)
    }
}

fn with_bounds(strokes: &[LayeredStroke]) -> Vec<(Arc<Stroke>, Aabb)> {
    strokes.iter().map(|layered| (Arc::clone(&layered.stroke), layered.stroke.bounds())).collect()
}

/// Whether `a` and `b` are the same strokes at the same places.
fn same_strokes(a: &[(Arc<Stroke>, Aabb)], b: &[(Arc<Stroke>, Aabb)]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((sa, ba), (sb, bb))| Arc::ptr_eq(sa, sb) && ba == bb)
}

/// The move that takes every bound of `before` to the one of `now` at its place, if one does.
fn common_move(before: &[Aabb], now: &[Aabb]) -> Option<Vector2> {
    if before.len() != now.len() || before.is_empty() {
        return None;
    }
    let moved = now[0].mins - before[0].mins;
    let close = |a: Vector2, b: Vector2| {
        let scale = 1.0 + a.abs().max(b.abs()).max_element();
        (a - b).abs().max_element() <= SAME_MOVE_TOLERANCE * scale
    };
    before
        .iter()
        .zip(now)
        .all(|(b, n)| close(b.mins + moved, n.mins) && close(b.maxs + moved, n.maxs))
        .then_some(moved)
}
