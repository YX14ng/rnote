//! Rendering while strokes change (upstream #1805).

use crate::Engine;
use crate::engine::EngineTask;
use crate::store::render_comp::RenderCompState;
use crate::strokes::content::GeneratedContentImages;
use crate::strokes::{ShapeStroke, Stroke};
use p2d::math::Vector2;
use rnote_compose::Style;
use rnote_compose::shapes::{Line, Shape};

fn line_at(y: f64) -> Stroke {
    let line = Line {
        start: Vector2::new(0.0, y),
        end: Vector2::new(100.0, y),
    };
    Stroke::ShapeStroke(ShapeStroke::new(Shape::Line(line), Style::default()))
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
