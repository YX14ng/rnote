//! The pen buttons' temporary tools (upstream #1346).

use crate::Engine;
use crate::pens::{PenMode, PenStyle};
use p2d::math::Vector2;
use rnote_compose::PenEvent;
use rnote_compose::penevent::ShortcutKey;
use rnote_compose::penpath::Element;
use std::collections::HashSet;
use std::time::Instant;

fn style(engine: &Engine) -> PenStyle {
    engine.current_pen_style_w_override()
}

fn pen(engine: &mut Engine, down: bool) {
    let element = Element::new(Vector2::new(100.0, 100.0), 0.5);
    let modifier_keys = HashSet::new();
    let event = if down {
        PenEvent::Down {
            element,
            modifier_keys,
        }
    } else {
        PenEvent::Up {
            element,
            modifier_keys,
        }
    };
    let _ = engine.handle_pen_event(event, Some(PenMode::Pen), Instant::now());
}

#[test]
fn releasing_the_button_in_the_air_gives_the_tool_back() {
    let mut engine = Engine::default();
    let _ = engine.handle_pressed_shortcut_key(ShortcutKey::StylusPrimaryButton, Instant::now());
    assert_eq!(style(&engine), PenStyle::Eraser);

    let _ = engine.handle_released_shortcut_key(ShortcutKey::StylusPrimaryButton, Instant::now());

    assert_eq!(style(&engine), PenStyle::Brush);
}

#[test]
fn releasing_the_button_mid_stroke_keeps_the_tool_until_the_pen_lifts() {
    let mut engine = Engine::default();
    let _ = engine.handle_pressed_shortcut_key(ShortcutKey::StylusPrimaryButton, Instant::now());
    pen(&mut engine, true);

    let _ = engine.handle_released_shortcut_key(ShortcutKey::StylusPrimaryButton, Instant::now());
    assert_eq!(style(&engine), PenStyle::Eraser);
    pen(&mut engine, false);

    assert_eq!(style(&engine), PenStyle::Brush);
}
