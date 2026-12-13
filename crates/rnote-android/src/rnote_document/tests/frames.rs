//! Frames after small changes redraw only where something changed, and look the same as
//! frames drawn whole.

use super::*;
use crate::render::BYTES_PER_PIXEL;

const VIEW_SIZE: (u32, u32) = (500, 400);
const AT: Viewport = Viewport { x: 0.0, y: 0.0, zoom: 1.0 };

/// A page of short lines in rows, on a grid background.
fn written() -> RnoteDocument {
    let mut document = plain_document();
    document.engine.document.config.background.pattern = PatternStyle::Grid;
    document.set_brush(Color::BLACK, 3.0);
    for row in 0..8 {
        let y = 30.0 + 45.0 * f64::from(row);
        let samples: Vec<PenSample> = (0..=20)
            .map(|i| PenSample {
                x: 20.0 + 22.0 * f64::from(i),
                y: y + (f64::from(i) * 0.7).sin() * 8.0,
                pressure: 0.8,
                time_ms: 4.0 * f64::from(i),
            })
            .collect();
        let (moves, last) = samples.split_at(samples.len() - 1);
        document.handle_pen(PenPhase::Down, Tool::Brush, moves, IDENTITY, VIEW);
        document.handle_pen(PenPhase::Up, Tool::Brush, last, IDENTITY, VIEW);
    }
    // A margin line down across every row: any region repainted has ink of it to redraw.
    let margin: Vec<PenSample> = (0..=40)
        .map(|i| PenSample {
            x: 100.0,
            y: 10.0 + 9.0 * f64::from(i),
            pressure: 0.8,
            time_ms: 4.0 * f64::from(i),
        })
        .collect();
    let (moves, last) = margin.split_at(margin.len() - 1);
    document.handle_pen(PenPhase::Down, Tool::Brush, moves, IDENTITY, VIEW);
    document.handle_pen(PenPhase::Up, Tool::Brush, last, IDENTITY, VIEW);
    document
}

fn layout() -> PixelLayout {
    PixelLayout {
        width: VIEW_SIZE.0,
        height: VIEW_SIZE.1,
        stride: VIEW_SIZE.0 as usize * BYTES_PER_PIXEL,
    }
}

/// A frame as the canvas gets it, from the kept frame when it can.
fn frame(document: &mut RnoteDocument, viewport: Viewport) -> Vec<u8> {
    let mut out = vec![0_u8; layout().min_len()];
    document.render_rgba(viewport, layout(), &mut out).expect("renders");
    out
}

/// The same frame drawn whole.
fn whole(document: &mut RnoteDocument, viewport: Viewport) -> Vec<u8> {
    let mut out = vec![0_u8; layout().min_len()];
    document.render_rgba_whole(viewport, layout(), &mut out).expect("renders");
    out
}

fn assert_same(got: &[u8], want: &[u8]) {
    assert_close(got, want, 1);
}

fn assert_close(got: &[u8], want: &[u8], most: u8) {
    let worst = got.iter().zip(want).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    assert!(worst <= most, "pixels differ by up to {worst}");
}

/// A frame of a drag, laid together from the page and the selection with the selector's
/// translucent highlight over it, each kept in 8 bits: a level more off than drawn at once.
fn assert_like_dragged(got: &[u8], want: &[u8]) {
    assert_close(got, want, 2);
}

fn pen(document: &mut RnoteDocument, tool: Tool, points: &[(f64, f64)]) {
    let samples: Vec<PenSample> = points
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| PenSample { x, y, pressure: 1.0, time_ms: 4.0 * i as f64 })
        .collect();
    let (moves, last) = samples.split_at(samples.len() - 1);
    document.handle_pen(PenPhase::Down, tool, moves, IDENTITY, VIEW);
    document.handle_pen(PenPhase::Up, tool, last, IDENTITY, VIEW);
}

#[test]
fn erasing_redraws_only_around_what_went_and_looks_the_same() {
    let mut document = written();
    frame(&mut document, AT);

    // Down across the second row of lines, with a pen's dense samples.
    let across: Vec<(f64, f64)> = (0..15).map(|i| (205.0, 50.0 + 4.0 * f64::from(i))).collect();
    pen(&mut document, Tool::Eraser, &across);
    let partial = frame(&mut document, AT);

    assert_eq!(document.frames.partial_frames(), 1);
    assert_same(&partial, &whole(&mut document, AT));
}

#[test]
fn moving_a_selection_looks_the_same_as_a_whole_frame() {
    let mut document = written();
    pen(
        &mut document,
        Tool::Selector,
        &[(10.0, 15.0), (480.0, 15.0), (480.0, 55.0), (10.0, 55.0), (10.0, 15.0)],
    );
    frame(&mut document, AT);

    pen(&mut document, Tool::Selector, &[(100.0, 30.0), (110.0, 40.0), (120.0, 200.0)]);
    let partial = frame(&mut document, AT);

    assert_same(&partial, &whole(&mut document, AT));
}

#[test]
fn undo_looks_the_same_as_a_whole_frame() {
    let mut document = written();
    frame(&mut document, AT);
    document.undo();

    let partial = frame(&mut document, AT);

    assert_eq!(document.frames.partial_frames(), 1);
    assert_same(&partial, &whole(&mut document, AT));
}

#[test]
fn scrolling_by_whole_pixels_moves_the_frame_and_looks_the_same() {
    for (from, to) in [
        // Down, past rows of lines leaving at the top and coming in at the bottom.
        (AT, Viewport { y: 30.0, ..AT }),
        // Sideways and up at once.
        (Viewport { x: 40.0, y: 60.0, ..AT }, Viewport { x: 23.0, y: 37.0, ..AT }),
        // Zoomed in, 20 pixels: a step that isn't whole in document units.
        (Viewport { zoom: 1.5, ..AT }, Viewport { y: 20.0 / 1.5, zoom: 1.5, ..AT }),
    ] {
        let mut document = written();
        frame(&mut document, from);

        let moved = frame(&mut document, to);

        assert_eq!(document.frames.partial_frames(), 1, "{from:?} → {to:?}");
        assert_same(&moved, &whole(&mut document, to));
    }
}

#[test]
fn an_edit_while_scrolling_looks_the_same() {
    let mut document = written();
    frame(&mut document, AT);
    let across: Vec<(f64, f64)> = (0..15).map(|i| (205.0, 140.0 + 4.0 * f64::from(i))).collect();
    pen(&mut document, Tool::Eraser, &across);

    let to = Viewport { y: 25.0, ..AT };
    let moved = frame(&mut document, to);

    assert_eq!(document.frames.partial_frames(), 1);
    assert_same(&moved, &whole(&mut document, to));
}

#[test]
fn scrolling_by_part_of_a_pixel_is_drawn_whole() {
    let mut document = written();
    frame(&mut document, AT);

    frame(&mut document, Viewport { y: 30.4, ..AT });

    assert_eq!(document.frames.partial_frames(), 0);
}

#[test]
fn another_zoom_is_drawn_whole() {
    let mut document = written();
    frame(&mut document, AT);

    frame(&mut document, Viewport { zoom: 1.25, ..AT });

    assert_eq!(document.frames.partial_frames(), 0);
}

#[test]
fn scrolling_most_of_the_view_away_is_drawn_whole() {
    let mut document = written();
    frame(&mut document, AT);

    frame(&mut document, Viewport { y: 300.0, ..AT });

    assert_eq!(document.frames.partial_frames(), 0);
}

/// The first rows selected with a lasso.
fn with_rows_selected() -> RnoteDocument {
    let mut document = written();
    pen(
        &mut document,
        Tool::Selector,
        &[(10.0, 15.0), (480.0, 15.0), (480.0, 100.0), (10.0, 100.0), (10.0, 15.0)],
    );
    document
}

fn drag_to(document: &mut RnoteDocument, x: f64, y: f64, time_ms: f64) {
    let sample = PenSample { x, y, pressure: 1.0, time_ms };
    document.handle_pen(PenPhase::Down, Tool::Selector, &[sample], IDENTITY, VIEW);
}

#[test]
fn a_dragged_selection_is_laid_over_the_page_and_looks_the_same() {
    let mut document = with_rows_selected();
    frame(&mut document, AT);

    for (i, (x, y)) in
        [(100.0, 30.0), (107.0, 41.0), (121.0, 60.0), (140.0, 95.0)].into_iter().enumerate()
    {
        drag_to(&mut document, x, y, 8.0 * i as f64);
        let dragged = frame(&mut document, AT);

        assert_like_dragged(&dragged, &whole(&mut document, AT));
    }
    assert!(document.frames.dragged_frames() >= 3, "{}", document.frames.dragged_frames());
}

#[test]
fn a_dropped_selection_is_drawn_where_it_landed() {
    let mut document = with_rows_selected();
    frame(&mut document, AT);
    drag_to(&mut document, 100.0, 30.0, 0.0);
    frame(&mut document, AT);
    drag_to(&mut document, 131.0, 77.0, 8.0);
    frame(&mut document, AT);

    let up = PenSample { x: 131.0, y: 77.0, pressure: 1.0, time_ms: 16.0 };
    document.handle_pen(PenPhase::Up, Tool::Selector, &[up], IDENTITY, VIEW);
    let dropped = frame(&mut document, AT);

    assert_same(&dropped, &whole(&mut document, AT));
}

#[test]
fn a_dragged_selection_with_a_picture_looks_the_same() {
    const PHOTO: &[u8] = include_bytes!("../../tests/fixtures/girada.jpg");
    let mut document = written();
    // Pictures drawn from their source, as the dragged layer draws them.
    document.images = crate::image_layer::ImageLayer::with_budget(0);
    document.paste_image(PHOTO.to_vec(), Vector2::new(300.0, 60.0)).expect("pastes");
    // Pasting selects the photo; the lasso takes it with the rows.
    document.deselect_all();
    pen(
        &mut document,
        Tool::Selector,
        &[(10.0, 15.0), (480.0, 15.0), (480.0, 140.0), (10.0, 140.0), (10.0, 15.0)],
    );
    frame(&mut document, AT);

    for (i, (x, y)) in [(100.0, 30.0), (109.0, 47.0), (127.0, 81.0)].into_iter().enumerate() {
        drag_to(&mut document, x, y, 8.0 * i as f64);
        let dragged = frame(&mut document, AT);

        assert_like_dragged(&dragged, &whole(&mut document, AT));
    }
    assert!(document.frames.dragged_frames() >= 2, "{}", document.frames.dragged_frames());
}
