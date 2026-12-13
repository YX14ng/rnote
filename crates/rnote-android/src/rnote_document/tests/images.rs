//! PDF pages and pictures under the ink are drawn from rasters kept between frames.

use crate::image_layer::ImageLayer;
use crate::render::BYTES_PER_PIXEL;
use rnote_library::creation::PdfPages;

use super::*;

const PDF: &[u8] = include_bytes!("../../tests/fixtures/tres_paginas.pdf");

fn with_pdf(vector: bool) -> RnoteDocument {
    let mut document = plain_document();
    document.set_layout(Layout::FixedSize);
    let format = document.engine.document.config.format;
    let mut pdf =
        PdfPages::new(PDF.to_vec(), None, 0..3, vector, format).expect("the test PDF opens");
    while pdf.import_next().expect("its pages read") {}
    document.insert_page_strokes(0, pdf.into_pages());
    draw_line(&mut document, 300.0);
    document
}

fn render(document: &mut RnoteDocument, viewport: Viewport) -> Vec<u8> {
    let layout = PixelLayout { width: 600, height: 800, stride: 600 * BYTES_PER_PIXEL };
    let mut out = vec![0_u8; layout.min_len()];
    document.render_rgba(viewport, layout, &mut out).expect("renders");
    out
}

const VIEW: Viewport = Viewport { x: 0.0, y: 0.0, zoom: 0.5 };

#[test]
fn pdf_pages_are_rasterized_once_for_many_frames() {
    for vector in [true, false] {
        let mut document = with_pdf(vector);

        render(&mut document, VIEW);
        let first = document.images.rasterizations();
        render(&mut document, Viewport { y: 40.0, ..VIEW });
        render(&mut document, VIEW);

        assert!(first > 0, "nothing was rasterized");
        assert_eq!(document.images.rasterizations(), first, "vector: {vector}");
    }
}

#[test]
fn another_zoom_rasterizes_again() {
    let mut document = with_pdf(true);
    render(&mut document, VIEW);
    let first = document.images.rasterizations();

    render(&mut document, Viewport { zoom: 1.5, ..VIEW });

    assert!(document.images.rasterizations() > first);
}

#[test]
fn cached_pages_look_like_pages_drawn_directly() {
    for vector in [true, false] {
        let mut document = with_pdf(vector);
        let cached = render(&mut document, VIEW);
        document.images = ImageLayer::with_budget(0);
        let direct = render(&mut document, VIEW);

        let differences: Vec<u32> =
            cached.iter().zip(&direct).map(|(a, b)| u32::from(a.abs_diff(*b))).collect();
        let mean = f64::from(differences.iter().sum::<u32>()) / differences.len() as f64;
        assert!(mean < 1.0, "vector: {vector}, mean difference {mean}");
    }
}

#[test]
fn bitmap_pages_stay_cached_however_far_one_zooms_in() {
    let mut document = with_pdf(false);
    let close_up = Viewport { x: 100.0, y: 100.0, zoom: 12.0 };
    render(&mut document, close_up);
    let first = document.images.rasterizations();

    render(&mut document, Viewport { x: 140.0, ..close_up });

    assert!(first > 0, "the bitmap page was drawn from its source");
    assert_eq!(document.images.rasterizations(), first);
}

/// At a zoom where two pages on screen don't fit in the budget together (the tablet held
/// sideways, a page as wide as the screen), each frame used to drop one page to keep the
/// other and so rasterized both again, every frame, while scrolling past where they meet.
#[test]
fn two_pages_on_screen_stay_cached_even_over_the_budget() {
    for vector in [true, false] {
        let mut document = with_pdf(vector);
        // A page is 1123 × 1587, rasterized at 0.5 for the zoom: about 446 000 pixels.
        let one_page = 500_000;
        document.images = ImageLayer::with_budget(one_page);
        let across_two_pages = Viewport { y: 900.0, ..VIEW };

        render(&mut document, across_two_pages);
        let first = document.images.rasterizations();
        render(&mut document, Viewport { y: 910.0, ..across_two_pages });

        assert_eq!(first, 2, "vector: {vector}: the view should show two pages");
        assert_eq!(document.images.rasterizations(), first, "vector: {vector}");
    }
}

#[test]
fn pages_left_behind_make_room_over_the_budget() {
    let mut document = with_pdf(true);
    // At zoom 1 a page is rasterized at 1123 × 1587, about 1 780 000 pixels.
    document.images = ImageLayer::with_budget(2_000_000);
    let first_page = Viewport { x: 0.0, y: 0.0, zoom: 1.0 };
    let third_page = Viewport { y: 3300.0, ..first_page };

    render(&mut document, first_page);
    render(&mut document, third_page);
    assert_eq!(document.images.rasterizations(), 2);
    render(&mut document, first_page);

    assert_eq!(document.images.rasterizations(), 3, "the first page should have made room");
}

/// When Android runs short of memory with the app in the background, the rasters and the
/// kept frame go; the next frame is made again from the document and looks the same.
#[test]
fn trimmed_caches_are_made_again_and_look_the_same() {
    let mut document = with_pdf(true);
    let before = render(&mut document, VIEW);

    document.trim_caches();
    assert_eq!(document.images.rasterizations(), 0);
    let after = render(&mut document, VIEW);

    assert!(document.images.rasterizations() > 0, "the pages were not rasterized again");
    assert!(before == after, "the frame changed");
}

/// A 40 × 20 photo whose EXIF data says to turn it a quarter: upright it is 20 × 40.
const TURNED_PHOTO: &[u8] = include_bytes!("../../tests/fixtures/girada.jpg");

#[test]
fn a_pasted_photo_stands_as_its_camera_says() {
    let mut document = plain_document();

    document.paste_image(TURNED_PHOTO.to_vec(), Vector2::new(300.0, 300.0)).expect("pastes");

    let bounds = document.selection_bounds().expect("the photo is selected");
    let size = bounds.extents();
    assert!(size[1] > size[0], "lies on its side: {size:?}");
}
