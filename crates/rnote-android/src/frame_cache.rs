//! The last frame, kept to build the next one by redrawing only where something changed.
//!
//! Drawing a frame whole means drawing every stroke on screen again, which on a full page
//! takes a good part of a second per second of erasing or dragging. When the view and the
//! page's look are the same, the strokes that came, went or changed are found by comparing
//! the strokes on screen with the previous frame's, and only the region they cover is
//! painted again, from scratch: desk, background, pages, pictures and ink, in the same order
//! as a whole frame, so it looks the same.
//!
//! When the view only moved, by whole pixels, the kept frame is moved along and only the
//! strips that came into view are drawn, with what changed on the part that stayed.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use parry2d_f64::bounding_volume::{Aabb, BoundingVolume};
use parry2d_f64::math::Vector2;
use rnote_compose::shapes::Shapeable;
use rnote_engine::strokes::Stroke;

use rnote_engine::engine::strokecontent::LayeredStroke;

use self::drag::{DragLayer, Split};

use crate::render::{Scene, Viewport, copy_surface_to_rgba, new_surface};

mod drag;

/// Beyond this share of the view changed, a frame is drawn whole.
const MOST_OF_THE_VIEW: f64 = 0.5;

/// Device pixels added around what changed: antialiasing reaches a little past the bounds.
const MARGIN_PX: f64 = 2.0;

/// How far from whole pixels a move of the view may be and still move the kept frame.
const WHOLE_PIXEL_TOLERANCE: f64 = 1e-6;

/// The kept frame, without what the pen shows on top.
#[derive(Default)]
pub(crate) struct FrameCache {
    kept: RefCell<Option<Kept>>,
    // The pen's overlay is drawn on a copy, so the kept frame stays clean.
    scratch: RefCell<Option<cairo::ImageSurface>>,
    // The surface the kept frame is moved into when the view moves; the old one becomes it.
    spare: RefCell<Option<cairo::ImageSurface>>,
    drag: DragLayer,
    partial: Cell<usize>,
}

struct Kept {
    looks: Looks,
    surface: cairo::ImageSurface,
    // The strokes it shows: holding them keeps a changed stroke from ever reusing the same
    // allocation, so an unchanged pointer is an unchanged stroke.
    strokes: Vec<(Arc<Stroke>, Aabb)>,
}

/// What makes two frames comparable: the same view of the same-looking page.
struct Looks {
    origin: (f64, f64),
    zoom: u64,
    layout: (u32, u32),
    doc_bounds: [u64; 4],
    // The page's format, background and layout, as their JSON: not all compare directly.
    page: String,
}

impl FrameCache {
    /// How many frames since the last whole one were built from the one before.
    #[cfg(test)]
    pub(crate) fn partial_frames(&self) -> usize {
        self.partial.get()
    }

    /// How many frames were laid together from the page and a dragged selection.
    #[cfg(test)]
    pub(crate) fn dragged_frames(&self) -> usize {
        self.drag.frames()
    }

    /// Renders `scene` into `out` (see [`crate::render::render_rgba`]).
    pub(crate) fn render(&self, scene: &Scene<'_>, out: &mut [u8]) -> anyhow::Result<()> {
        let looks = Looks::of(scene);
        let content = scene.content();
        let strokes: Vec<(Arc<Stroke>, Aabb)> = content
            .strokes
            .iter()
            .map(|layered| (Arc::clone(&layered.stroke), layered.stroke.bounds()))
            .collect();
        let mut kept = self.kept.borrow_mut();
        if let Some(kept) = kept.as_mut().filter(|kept| kept.looks.same_view(&looks))
            && let Some(split) = Split::of(scene, &content.strokes)
            && self.drag.render(scene, &split, kept)?
        {
            // Without the selection: once the drag ends, it is drawn exactly where it landed.
            kept.strokes = split.others();
            // What the selector draws on top moves with the selection: it is in the layer.
            return self.finish(scene, kept, out, false);
        }
        if self.drag.stop() {
            // The kept frame has the selector's frame of the selection, wider than the
            // strokes: the frame after a drag is drawn whole.
            *kept = None;
        }
        let reused = match kept.as_mut() {
            Some(kept) if kept.looks.same_view(&looks) => {
                self.update_in_place(kept, scene, &content.strokes, &strokes)?
            }
            Some(kept) if kept.looks.same_but_origin(&looks) => {
                self.update_moved(kept, scene, &content.strokes, &strokes)?
            }
            _ => false,
        };
        match kept.as_mut() {
            Some(kept) if reused => {
                kept.looks = looks;
                kept.strokes = strokes;
            }
            _ => {
                let surface = new_surface(scene.layout.width, scene.layout.height)?;
                scene.draw_base(&surface, &content.strokes, None)?;
                *kept = Some(Kept { looks, surface, strokes });
                self.partial.set(0);
            }
        }
        let kept = kept.as_mut().expect("a frame is kept by now");
        self.finish(scene, kept, out, true)
    }

    /// Redraws where the strokes changed on the kept frame of the same view; false when a
    /// whole frame is cheaper.
    fn update_in_place(
        &self,
        kept: &Kept,
        scene: &Scene<'_>,
        content: &[LayeredStroke],
        strokes: &[(Arc<Stroke>, Aabb)],
    ) -> anyhow::Result<bool> {
        let Some(changed) = changed_region(&kept.strokes, strokes, None) else {
            return Ok(true);
        };
        if !small(&[changed], scene) {
            return Ok(false);
        }
        scene.draw_base(&kept.surface, content, Some(pixel_aligned(changed, scene.viewport)))?;
        self.partial.set(self.partial.get() + 1);
        Ok(true)
    }

    /// Moves the kept frame along with a view that moved by whole pixels, then draws the
    /// strips that came into view and what changed on the rest; false when it can't or a
    /// whole frame is cheaper.
    fn update_moved(
        &self,
        kept: &mut Kept,
        scene: &Scene<'_>,
        content: &[LayeredStroke],
        strokes: &[(Arc<Stroke>, Aabb)],
    ) -> anyhow::Result<bool> {
        let viewport = scene.viewport;
        let (from_x, from_y) = kept.looks.origin;
        let shift = Vector2::new(from_x - viewport.x, from_y - viewport.y);
        let (dx, dy) = (shift.x * viewport.zoom, shift.y * viewport.zoom);
        let whole = |px: f64| (px - px.round()).abs() <= WHOLE_PIXEL_TOLERANCE;
        if !(whole(dx) && whole(dy)) {
            return Ok(false);
        }
        let view = scene.viewport_bounds();
        let before = Aabb::new(view.mins + shift, view.maxs + shift);
        let Some(stayed) = before.intersection(&view) else {
            return Ok(false);
        };
        let mut regions = came_into_view(view, before);
        // What came into view is drawn with its strip; only changes where the frame stayed
        // count, or strokes leaving and coming in at opposite edges would span it all.
        regions.extend(changed_region(&kept.strokes, strokes, Some(stayed)));
        if !small(&regions, scene) {
            return Ok(false);
        }
        let moved = self.spare_surface(scene)?;
        {
            let cx = cairo::Context::new(&moved)?;
            cx.set_operator(cairo::Operator::Source);
            kept.surface.flush();
            cx.set_source_surface(&kept.surface, dx.round(), dy.round())?;
            cx.paint()?;
        }
        let old = std::mem::replace(&mut kept.surface, moved);
        *self.spare.borrow_mut() = Some(old);
        for region in regions {
            scene.draw_base(&kept.surface, content, Some(pixel_aligned(region, viewport)))?;
        }
        self.partial.set(self.partial.get() + 1);
        Ok(true)
    }

    /// The spare surface if it has the frame's size, or a new one.
    fn spare_surface(&self, scene: &Scene<'_>) -> anyhow::Result<cairo::ImageSurface> {
        let layout = scene.layout;
        match self.spare.borrow_mut().take() {
            Some(surface)
                if u32::try_from(surface.width()) == Ok(layout.width)
                    && u32::try_from(surface.height()) == Ok(layout.height) =>
            {
                Ok(surface)
            }
            _ => new_surface(layout.width, layout.height),
        }
    }

    /// Puts the pen's overlay, `with_pen`, on a copy of the kept frame and hands the pixels out.
    fn finish(
        &self,
        scene: &Scene<'_>,
        kept: &mut Kept,
        out: &mut [u8],
        with_pen: bool,
    ) -> anyhow::Result<()> {
        let layout = scene.layout;
        let mut scratch = self.scratch.borrow_mut();
        let fits = scratch.as_ref().is_some_and(|surface| {
            u32::try_from(surface.width()) == Ok(layout.width)
                && u32::try_from(surface.height()) == Ok(layout.height)
        });
        if !fits {
            *scratch = Some(new_surface(layout.width, layout.height)?);
        }
        let copy = scratch.as_mut().expect("just made");
        {
            let cx = cairo::Context::new(&*copy)?;
            cx.set_operator(cairo::Operator::Source);
            kept.surface.flush();
            cx.set_source_surface(&kept.surface, 0.0, 0.0)?;
            cx.paint()?;
        }
        if with_pen {
            scene.draw_pen(copy)?;
        }
        copy_surface_to_rgba(copy, out, layout)
    }
}

impl Looks {
    fn of(scene: &Scene<'_>) -> Self {
        let Viewport { x, y, zoom } = scene.viewport;
        let bounds = scene.doc_bounds;
        Self {
            origin: (x, y),
            zoom: zoom.to_bits(),
            layout: (scene.layout.width, scene.layout.height),
            doc_bounds: [bounds.mins.x, bounds.mins.y, bounds.maxs.x, bounds.maxs.y]
                .map(f64::to_bits),
            page: serde_json::to_string(&scene.looks()).unwrap_or_default(),
        }
    }

    /// The same view of the same-looking page.
    fn same_view(&self, other: &Self) -> bool {
        self.same_but_origin(other)
            && self.origin.0.to_bits() == other.origin.0.to_bits()
            && self.origin.1.to_bits() == other.origin.1.to_bits()
    }

    /// The same page at the same zoom and size, maybe seen from elsewhere.
    fn same_but_origin(&self, other: &Self) -> bool {
        self.zoom == other.zoom
            && self.layout == other.layout
            && self.doc_bounds == other.doc_bounds
            && self.page == other.page
    }
}

/// Where `now` differs from `before`: the bounds of the strokes that came, went or changed,
/// only the part `within` it if given.
fn changed_region(
    before: &[(Arc<Stroke>, Aabb)],
    now: &[(Arc<Stroke>, Aabb)],
    within: Option<Aabb>,
) -> Option<Aabb> {
    let mut gone: HashMap<*const Stroke, Aabb> =
        before.iter().map(|(stroke, bounds)| (Arc::as_ptr(stroke), *bounds)).collect();
    let mut changed: Option<Aabb> = None;
    let mut add = |bounds: Aabb| {
        let Some(bounds) = within.map_or(Some(bounds), |within| bounds.intersection(&within))
        else {
            return;
        };
        changed = Some(changed.map_or(bounds, |region| region.merged(&bounds)));
    };
    for (stroke, bounds) in now {
        match gone.remove(&Arc::as_ptr(stroke)) {
            Some(old) if old == *bounds => {}
            Some(old) => {
                add(old);
                add(*bounds);
            }
            None => add(*bounds),
        }
    }
    for old in gone.into_values() {
        add(old);
    }
    changed
}

/// Whether redrawing `regions` is cheaper than drawing the frame whole.
fn small(regions: &[Aabb], scene: &Scene<'_>) -> bool {
    let view = scene.viewport_bounds();
    let area = |bounds: Aabb| bounds.extents().x * bounds.extents().y;
    let shown: f64 = regions.iter().filter_map(|region| region.intersection(&view)).map(area).sum();
    shown <= MOST_OF_THE_VIEW * area(view)
}

/// The parts of `view` that `before` didn't show, as up to four strips.
fn came_into_view(view: Aabb, before: Aabb) -> Vec<Aabb> {
    let mut strips = Vec::new();
    let mut strip = |mins: Vector2, maxs: Vector2| {
        if mins.x < maxs.x && mins.y < maxs.y {
            strips.push(Aabb::new(mins, maxs));
        }
    };
    let (v, b) = (view, before);
    strip(v.mins, Vector2::new(b.mins.x.min(v.maxs.x), v.maxs.y));
    strip(Vector2::new(b.maxs.x.max(v.mins.x), v.mins.y), v.maxs);
    strip(v.mins, Vector2::new(v.maxs.x, b.mins.y.min(v.maxs.y)));
    strip(Vector2::new(v.mins.x, b.maxs.y.max(v.mins.y)), v.maxs);
    strips
}

/// `region` grown to whole device pixels, with a margin, in document coordinates.
fn pixel_aligned(region: Aabb, viewport: Viewport) -> Aabb {
    let to_px = |doc: f64, origin: f64| (doc - origin) * viewport.zoom;
    let to_doc = |px: f64, origin: f64| origin + px / viewport.zoom;
    let left = (to_px(region.mins.x, viewport.x) - MARGIN_PX).floor();
    let top = (to_px(region.mins.y, viewport.y) - MARGIN_PX).floor();
    let right = (to_px(region.maxs.x, viewport.x) + MARGIN_PX).ceil();
    let bottom = (to_px(region.maxs.y, viewport.y) + MARGIN_PX).ceil();
    Aabb::new(
        Vector2::new(to_doc(left, viewport.x), to_doc(top, viewport.y)),
        Vector2::new(to_doc(right, viewport.x), to_doc(bottom, viewport.y)),
    )
}
