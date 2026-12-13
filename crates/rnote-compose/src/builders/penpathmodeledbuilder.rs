// Imports
use super::buildable::{Buildable, BuilderCreator, BuilderProgress};
use crate::PenEvent;
use crate::eventresult::EventPropagation;
use crate::penpath::{Element, Segment};
use crate::style::Composer;
use crate::{Constraints, EventResult};
use crate::{PenPath, Style};
use ink_stroke_modeler_rs::{
    ModelerInput, ModelerInputEventType, ModelerParams, StrokeModeler, error::ElementError,
    error::ModelerError,
};
use once_cell::sync::Lazy;
use p2d::bounding_volume::Aabb;
use p2d::math::Vector2;
use piet::RenderContext;
use std::time::Instant;
use tracing::{debug, error};

/// Pen path modeled builder.
pub struct PenPathModeledBuilder {
    /// Buffered elements, which are filled up by new pen events and used to build path segments.
    buffer: Vec<Element>,
    prediction_start: Element,
    /// Holding the current prediction. Is recalculated after the modeler is updated with a new element.
    prediction_buffer: Vec<Element>,
    start_time: Instant,
    last_element: Element,
    last_element_time: Instant,
    stroke_modeler: StrokeModeler,
}

impl std::fmt::Debug for PenPathModeledBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModeledPenPathBuilder")
            .field("buffer", &self.buffer)
            .field("prediction_buffer", &self.prediction_buffer)
            .field("start_time", &self.start_time)
            .field("last_element", &self.last_element)
            .field("last_element_time", &self.last_element_time)
            .field("stroke_modeler", &"{.. no debug impl ..}")
            .finish()
    }
}

impl BuilderCreator for PenPathModeledBuilder {
    fn start(element: Element, now: Instant) -> Self {
        let mut builder = Self {
            buffer: vec![],
            prediction_start: element,
            prediction_buffer: vec![],
            start_time: now,
            last_element: element,
            last_element_time: now,
            stroke_modeler: StrokeModeler::default(),
        };

        builder.restart(element, now);

        builder
    }
}

impl Buildable for PenPathModeledBuilder {
    type Emit = Segment;

    fn handle_event(
        &mut self,
        event: PenEvent,
        now: Instant,
        _constraints: Constraints,
    ) -> EventResult<BuilderProgress<Self::Emit>> {
        let progress = match event {
            PenEvent::Down { element, .. } => {
                // kDown is already fed into the modeler when the builder was instantiated (with start())
                self.update_modeler_w_element(element, ModelerInputEventType::Move, now);

                match self.try_build_segments() {
                    Some(segments) => BuilderProgress::EmitContinue(segments),
                    None => BuilderProgress::InProgress,
                }
            }
            PenEvent::Up { element, .. } => {
                self.update_modeler_w_element(element, ModelerInputEventType::Up, now);

                let segments = self.build_segments_end();

                BuilderProgress::Finished(segments)
            }
            PenEvent::Proximity { .. } | PenEvent::KeyPressed { .. } | PenEvent::Text { .. } => {
                BuilderProgress::InProgress
            }
            PenEvent::Cancel => BuilderProgress::Finished(vec![]),
        };

        EventResult {
            handled: true,
            propagate: EventPropagation::Stop,
            progress,
        }
    }

    fn bounds(&self, style: &Style, _zoom: f64) -> Option<Aabb> {
        PenPath::try_from_elements(
            self.buffer
                .iter()
                .chain(std::iter::once(&self.prediction_start))
                .chain(self.prediction_buffer.iter())
                .copied(),
        )
        .map(|pp| pp.composed_bounds(style))
    }

    fn draw_styled(&self, cx: &mut piet_cairo::CairoRenderContext, style: &Style, _zoom: f64) {
        cx.save().unwrap();

        let pen_path = PenPath::try_from_elements(
            self.buffer
                .iter()
                .chain(std::iter::once(&self.prediction_start))
                .chain(self.prediction_buffer.iter())
                .copied(),
        );

        if let Some(pen_path) = pen_path {
            pen_path.draw_composed(cx, style);
        }

        cx.restore().unwrap();
    }
}

static MODELER_PARAMS: Lazy<ModelerParams> = Lazy::new(|| ModelerParams {
    sampling_min_output_rate: 120.0,
    sampling_end_of_stroke_stopping_distance: 0.01,
    sampling_end_of_stroke_max_iterations: 20,
    sampling_max_outputs_per_call: 200,
    stylus_state_modeler_max_input_samples: 20,
    ..ModelerParams::suggested()
});

/// The farthest apart, in document units, two consecutive inputs reach the modeler.
///
/// The modeler gives about one point per input, so a fast pen that samples far apart
/// draws visible corners. Longer jumps are split into inputs along the way, which lets
/// the modeled motion round them; slow writing stays below this and is unchanged.
const MAX_INPUT_GAP: f64 = 2.0;

impl PenPathModeledBuilder {
    /// Feeds the modeler inputs on the way from the last element to `element`, as far
    /// apart as [`MAX_INPUT_GAP`] at most and evenly spread in time.
    fn fill_gap_to(&mut self, element: Element, now: Instant) {
        let from = self.last_element;
        let steps = ((element.pos - from.pos).length() / MAX_INPUT_GAP).ceil();
        let Some(elapsed) = now.checked_duration_since(self.last_element_time) else {
            return;
        };
        let start = self
            .last_element_time
            .duration_since(self.start_time)
            .as_secs_f64();
        for step in 1..steps as usize {
            let share = step as f64 / steps;
            let input = ModelerInput {
                event_type: ModelerInputEventType::Move,
                pos: (
                    from.pos[0] + (element.pos[0] - from.pos[0]) * share,
                    from.pos[1] + (element.pos[1] - from.pos[1]) * share,
                ),
                time: start + elapsed.as_secs_f64() * share,
                pressure: from.pressure + (element.pressure - from.pressure) * share,
            };
            match self.stroke_modeler.update(input) {
                Ok(results) => self.buffer.extend(results.into_iter().map(|r| {
                    let (x, y) = r.pos;
                    Element::new(Vector2::new(x, y), r.pressure)
                })),
                Err(_) => return,
            }
        }
    }

    fn try_build_segments(&mut self) -> Option<Vec<Segment>> {
        if self.buffer.is_empty() {
            return None;
        }

        Some(
            self.buffer
                .drain(..)
                .map(|el| Segment::LineTo { end: el })
                .collect(),
        )
    }

    fn build_segments_end(&mut self) -> Vec<Segment> {
        self.buffer
            .drain(..)
            .map(|el| Segment::LineTo { end: el })
            .collect()
    }

    fn update_modeler_w_element(
        &mut self,
        element: Element,
        event_type: ModelerInputEventType,
        now: Instant,
    ) {
        self.fill_gap_to(element, now);
        let modeler_input = ModelerInput {
            event_type,
            pos: (element.pos[0], element.pos[1]),
            time: now.duration_since(self.start_time).as_secs_f64(),
            pressure: element.pressure,
        };

        match self.stroke_modeler.update(modeler_input) {
            Ok(results) => self.buffer.extend(results.into_iter().map(|r| {
                let (x, y) = r.pos;
                let pressure = r.pressure;
                Element::new(Vector2::new(x, y), pressure)
            })),
            Err(e) => {
                match e {
                    ModelerError::Element {
                        src: ElementError::Duplicate,
                    } => return, // we have a duplicate element so go back
                    ModelerError::Element {
                        src: ElementError::NegativeTimeDelta,
                    } => return, //error on times
                    ModelerError::Element {
                        src: ElementError::TooFarApart,
                    } => {
                        self.last_element = element;
                        debug!(
                            "PenpathModeledBuilder: updating modeler with element failed,
            n_steps exceeds configured max outputs per call."
                        );
                        self.restart(element, now);
                    }
                    ModelerError::Element {
                        src: ElementError::Order { src: _ },
                    } => {
                        self.last_element = element;
                        error!("Updating stroke modeler with element failed, Err: {e:?}")
                    }
                    _ => {
                        error!("Updating stroke modeler with element failed, Err: {e:?}");
                        return;
                    }
                };
            }
        }
        self.last_element = element;
        self.last_element_time = now;

        // The prediction start is the last buffer element (which will get drained)
        if let Some(last) = self.buffer.last() {
            self.prediction_start = *last;
        }

        // When the stroke is finished it is invalid to predict, and the existing prediction should be cleared.
        if event_type == ModelerInputEventType::Up {
            self.prediction_buffer.clear();
        } else {
            self.prediction_buffer = match self.stroke_modeler.predict() {
                Ok(results) => results
                    .into_iter()
                    .map(|r| {
                        let (x, y) = r.pos;
                        let pressure = r.pressure;
                        Element::new(Vector2::new(x, y), pressure)
                    })
                    .collect::<Vec<Element>>(),
                Err(e) => {
                    error!("Stroke modeler predict failed, Err: {e:?}");
                    Vec::new()
                }
            }
        }
    }

    fn restart(&mut self, element: Element, now: Instant) {
        self.buffer.clear();
        self.prediction_buffer.clear();
        self.start_time = now;
        self.last_element_time = now;
        self.last_element = element;
        if let Err(e) = self.stroke_modeler.reset_w_params(*MODELER_PARAMS) {
            error!("Resetting stroke modeler failed while restarting, Err: {e:?}");
            return;
        }

        match self.stroke_modeler.update(ModelerInput {
            event_type: ModelerInputEventType::Down,
            pos: (element.pos[0], element.pos[1]),
            time: 0.0,
            pressure: element.pressure,
        }) {
            Ok(results) => {
                self.buffer.extend(results.into_iter().map(|r| {
                    let (x, y) = r.pos;
                    let pressure = r.pressure;
                    Element::new(Vector2::new(x, y), pressure)
                }));
            }
            Err(e) => {
                error!("Updating stroke modeler failed while restarting, Err: {e:?}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Constraints;
    use std::collections::HashSet;
    use std::time::Duration;

    /// Draws a half circle of radius 150 sampled every 5 ms, `step` units apart along the
    /// arc, and returns the positions the builder emitted.
    fn half_circle(step: f64) -> (usize, Vec<Vector2>) {
        let radius = 150.0;
        let count = (std::f64::consts::PI * radius / step) as usize;
        let at = |i: usize| {
            let angle = i as f64 * step / radius;
            Element::new(
                Vector2::new(radius * angle.cos(), radius * angle.sin()),
                0.5,
            )
        };
        let start = Instant::now();
        let mut builder = PenPathModeledBuilder::start(at(0), start);
        let mut emitted = Vec::new();
        for i in 1..=count {
            let element = at(i);
            let modifier_keys = HashSet::new();
            let event = if i == count {
                PenEvent::Up {
                    element,
                    modifier_keys,
                }
            } else {
                PenEvent::Down {
                    element,
                    modifier_keys,
                }
            };
            let now = start + Duration::from_millis(5 * i as u64);
            let segments = match builder
                .handle_event(event, now, Constraints::default())
                .progress
            {
                BuilderProgress::EmitContinue(segments) | BuilderProgress::Finished(segments) => {
                    segments
                }
                BuilderProgress::InProgress => Vec::new(),
            };
            emitted.extend(segments.into_iter().map(|segment| match segment {
                Segment::LineTo { end } => end.pos,
                other => panic!("unexpected segment {other:?}"),
            }));
        }
        (count, emitted)
    }

    /// The largest change of direction between consecutive emitted segments, in degrees,
    /// leaving out the last stretch where the model catches up with the lifted pen.
    fn sharpest_turn(points: &[Vector2]) -> f64 {
        let body = &points[..points.len() * 85 / 100];
        body.windows(3)
            .filter_map(|w| {
                let (a, b) = (w[1] - w[0], w[2] - w[1]);
                (a.length() > 1e-6 && b.length() > 1e-6).then(|| a.angle_to(b).abs().to_degrees())
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn fast_curves_come_out_round() {
        let (_, points) = half_circle(15.0);

        assert!(
            sharpest_turn(&points) < 3.0,
            "turns {:.1}°",
            sharpest_turn(&points)
        );
    }

    #[test]
    fn slow_strokes_keep_one_point_per_sample() {
        let (samples, points) = half_circle(0.5);

        assert!(
            points.len() <= samples + 25,
            "{} points for {samples} samples",
            points.len()
        );
    }
}
