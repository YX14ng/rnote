//! Rendering while strokes change, across undo and redo (upstream #1805), and while the view
//! moves away (upstream #1597).

use crate::Engine;
use crate::engine::EngineTask;
use crate::store::render_comp::RenderCompState;
use crate::strokes::content::GeneratedContentImages;
use crate::strokes::{ShapeStroke, Stroke};
use p2d::math::Vector2;
use rnote_compose::Style;
use rnote_compose::shapes::{Line, Shape};
use std::time::Instant;

fn line_at(y: f64) -> Stroke {
    let line = Line {
        start: Vector2::new(0.0, y),
        end: Vector2::new(100.0, y),
    };
    Stroke::ShapeStroke(ShapeStroke::new(Shape::Line(line), Style::default()))
}

/// Undoing a stroke must not render again every other stroke on screen, PDF pages
/// included: only what the undo changed.
#[test]
fn undo_keeps_the_rendering_of_strokes_it_did_not_change() {
    let mut engine = Engine::default();
    let kept = engine.store.insert_stroke(line_at(10.0), None);
    let _ = engine.store.record(Instant::now());
    engine
        .store
        .replace_rendering_with_images(kept, GeneratedContentImages::Full(vec![]));
    let _ = engine.store.insert_stroke(line_at(50.0), None);
    let _ = engine.store.record(Instant::now());

    let _ = engine.store.undo(Instant::now());

    assert_eq!(
        engine.store.render_comp_state(kept),
        Some(RenderCompState::Complete)
    );
}

/// A render started before a change finishes after it: its images are of the stroke as
/// it was and must not replace the ones of the render started after the change.
#[test]
fn a_render_from_before_a_change_is_dropped() {
    let mut engine = Engine::default();
    let key = engine.store.insert_stroke(line_at(10.0), None);
    let viewport = engine.camera.viewport();
    let image_scale = engine.camera.image_scale();
    engine.store.regenerate_rendering_for_stroke_threaded(
        engine.tasks_tx.clone(),
        key,
        viewport,
        image_scale,
    );
    let outdated = engine.store.render_generation(key).unwrap();
    engine.store.set_rendering_dirty(key);
    engine.store.regenerate_rendering_for_stroke_threaded(
        engine.tasks_tx.clone(),
        key,
        viewport,
        image_scale,
    );
    let current = engine.store.render_generation(key).unwrap();
    let rendered = |generation| EngineTask::UpdateStrokeWithImages {
        key,
        images: GeneratedContentImages::Full(vec![]),
        image_scale,
        generation,
    };

    let _ = engine.handle_engine_task(rendered(outdated));
    assert_eq!(
        engine.store.render_comp_state(key),
        Some(RenderCompState::BusyRenderingInTask)
    );

    let _ = engine.handle_engine_task(rendered(current));
    assert_eq!(
        engine.store.render_comp_state(key),
        Some(RenderCompState::Complete)
    );
}

/// A view 100 × 100 at `top`; a line at y = 10 is rendered for views that reach it within
/// 40 % of their size, and kept for views within one size of it (upstream #1597).
fn view_at(top: f64) -> p2d::bounding_volume::Aabb {
    p2d::bounding_volume::Aabb::new(Vector2::new(0.0, top), Vector2::new(100.0, top + 100.0))
}

fn rendered_line() -> (Engine, crate::store::StrokeKey) {
    let mut engine = Engine::default();
    let key = engine.store.insert_stroke(line_at(10.0), None);
    engine
        .store
        .replace_rendering_with_images(key, GeneratedContentImages::Full(vec![]));
    (engine, key)
}

#[test]
fn a_stroke_just_out_of_view_keeps_its_rendering() {
    let (mut engine, key) = rendered_line();

    let tasks = engine.tasks_tx.clone();
    engine
        .store
        .regenerate_rendering_in_viewport_threaded(tasks, false, view_at(100.0), 1.0);

    assert_eq!(
        engine.store.render_comp_state(key),
        Some(RenderCompState::Complete)
    );
}

#[test]
fn a_stroke_far_out_of_view_lets_go_of_its_rendering() {
    let (mut engine, key) = rendered_line();

    let tasks = engine.tasks_tx.clone();
    engine
        .store
        .regenerate_rendering_in_viewport_threaded(tasks, false, view_at(500.0), 1.0);

    assert_eq!(
        engine.store.render_comp_state(key),
        Some(RenderCompState::Dirty)
    );
}
