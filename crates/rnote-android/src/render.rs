//! Rasterization of a document region into RGBA pixel buffers.

use std::cell::RefCell;

use anyhow::{Context, bail};
use parry2d_f64::bounding_volume::{Aabb, BoundingVolume};
use parry2d_f64::math::Vector2;
use rnote_compose::SplitOrder;
use rnote_compose::ext::AabbExt;
use rnote_compose::shapes::Shapeable;
use rnote_engine::document::background::Background;
use rnote_engine::document::{Format, Layout};
use rnote_engine::engine::strokecontent::{LayeredStroke, StrokeContent};
use rnote_engine::store::chrono_comp::StrokeLayer;
use rnote_engine::{Engine, Image};

use crate::frame_cache::FrameCache;
use crate::image_layer::ImageLayer;

/// Color of the area around the document, as `[r, g, b]` in `0.0..=1.0`.
pub const DESK_COLOR: [f64; 3] = [0.24, 0.24, 0.26];

/// Bytes per pixel of the RGBA buffers written by [`render_rgba`].
pub const BYTES_PER_PIXEL: usize = 4;

/// Largest side, in pixels, of a rendered background tile. Beyond that, tiles are magnified.
const MAX_TILE_PIXELS: f64 = 2048.0;

/// The region of the document shown on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Document coordinate shown at the left edge of the target.
    pub x: f64,
    /// Document coordinate shown at the top edge of the target.
    pub y: f64,
    /// Target pixels per document unit.
    pub zoom: f64,
}

/// Size and layout of a pixel buffer that [`render_rgba`] writes into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelLayout {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Distance in bytes between the starts of two consecutive rows.
    pub stride: usize,
}

impl PixelLayout {
    /// Minimum buffer length, in bytes, needed to hold the pixels.
    #[must_use]
    pub fn min_len(&self) -> usize {
        if self.height == 0 {
            return 0;
        }
        self.stride * (self.height as usize - 1) + self.width as usize * BYTES_PER_PIXEL
    }
}

/// Renders the region of `engine`'s document given by `viewport` into `out`.
///
/// `out` receives premultiplied RGBA pixels laid out as described by `layout`, which is what
/// Android's `Bitmap.Config.ARGB_8888` uses. Areas outside of `doc_bounds` are filled with
/// [`DESK_COLOR`]. With `frames`, the frame is built from the previous one where nothing
/// changed (see [`FrameCache`]); without, it is drawn whole.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_rgba(
    engine: &Engine,
    tiles: &BackgroundTiles,
    images: &ImageLayer,
    frames: Option<&FrameCache>,
    doc_bounds: Aabb,
    viewport: Viewport,
    layout: PixelLayout,
    out: &mut [u8],
) -> anyhow::Result<()> {
    if !(viewport.zoom.is_finite() && viewport.zoom > 0.0) {
        bail!("Invalid zoom {}", viewport.zoom);
    }
    if layout.stride < layout.width as usize * BYTES_PER_PIXEL {
        bail!("Stride {} is too small for width {}", layout.stride, layout.width);
    }
    if out.len() < layout.min_len() {
        bail!("Buffer of {} bytes is too small for {layout:?}", out.len());
    }
    if layout.width == 0 || layout.height == 0 {
        return Ok(());
    }
    images.begin_frame();
    let scene = Scene { engine, tiles, images, doc_bounds, viewport, layout };
    match frames {
        Some(frames) => frames.render(&scene, out),
        None => {
            let mut surface = new_surface(layout.width, layout.height)?;
            scene.draw_base(&surface, &scene.content().strokes, None)?;
            scene.draw_pen(&surface)?;
            copy_surface_to_rgba(&mut surface, out, layout)
        }
    }
}

/// What a frame shows: the document region of `viewport`, `layout` large.
pub(crate) struct Scene<'a> {
    engine: &'a Engine,
    tiles: &'a BackgroundTiles,
    images: &'a ImageLayer,
    pub(crate) doc_bounds: Aabb,
    pub(crate) viewport: Viewport,
    pub(crate) layout: PixelLayout,
}

impl Scene<'_> {
    /// The document region on screen.
    pub(crate) fn viewport_bounds(&self) -> Aabb {
        Aabb::new(
            Vector2::new(self.viewport.x, self.viewport.y),
            Vector2::new(
                self.viewport.x + f64::from(self.layout.width) / self.viewport.zoom,
                self.viewport.y + f64::from(self.layout.height) / self.viewport.zoom,
            ),
        )
    }

    /// What the document's settings make the page look like, for telling frames apart.
    pub(crate) fn looks(&self) -> (Format, Background, Layout) {
        let config = &self.engine.document.config;
        (config.format, config.background, config.layout)
    }

    /// The strokes on screen, without the one being written: the app draws it itself, at
    /// once with every sample; the frame would show it a second time, late and shaped
    /// differently. Strokes can lie off the pages, e.g. beside a fixed-size page, so the
    /// whole view is taken.
    pub(crate) fn content(&self) -> StrokeContent {
        let writing = self.engine.penholder.brush_stroke_in_progress();
        self.engine.extract_content_in_bounds_except(self.viewport_bounds(), writing)
    }

    /// The strokes selected now, while the selector drags them to another place.
    pub(crate) fn dragged_selection(&self) -> Option<Vec<LayeredStroke>> {
        if !self.engine.penholder.selector_translating() {
            return None;
        }
        self.engine.extract_selection_content().map(|content| content.strokes)
    }

    /// Draws `strokes` (ink and pictures) alone onto `surface`, as a whole frame would draw
    /// them, leaving the rest of it as it is.
    pub(crate) fn draw_ink(
        &self,
        surface: &cairo::ImageSurface,
        strokes: &[LayeredStroke],
    ) -> anyhow::Result<()> {
        let cx = cairo::Context::new(surface).context("Creating the cairo context failed")?;
        cx.scale(self.viewport.zoom, self.viewport.zoom);
        cx.translate(-self.viewport.x, -self.viewport.y);
        StrokeContent::default()
            .with_strokes(strokes.to_vec())
            .with_bounds(self.viewport_bounds())
            .draw_onto_paper_to_cairo(
                &cx,
                self.engine.document.config.background.color,
                /* optimize_printing */ false,
                /* margin */ 0.0,
                /* image_scale */ self.viewport.zoom,
            )
    }

    /// Draws the desk, the background, the page borders and `strokes` onto `surface`, all of
    /// it or only `region` (document coordinates), which is then painted from scratch.
    pub(crate) fn draw_base(
        &self,
        surface: &cairo::ImageSurface,
        strokes: &[LayeredStroke],
        region: Option<Aabb>,
    ) -> anyhow::Result<()> {
        let cx = cairo::Context::new(surface).context("Creating the cairo context failed")?;
        let zoom = self.viewport.zoom;
        cx.scale(zoom, zoom);
        cx.translate(-self.viewport.x, -self.viewport.y);
        let area = region.unwrap_or_else(|| self.viewport_bounds());
        if let Some(region) = region {
            cx.rectangle(region.mins.x, region.mins.y, region.extents().x, region.extents().y);
            cx.clip();
        }
        let [r, g, b] = DESK_COLOR;
        cx.set_source_rgb(r, g, b);
        cx.paint()?;
        // Same order as the desktop app: background, page borders, then the strokes.
        if let Some(visible) = area.intersection(&self.doc_bounds) {
            draw_background(
                &cx,
                self.tiles,
                &self.engine.document.config.background,
                visible,
                zoom,
            )?;
            draw_page_borders(self.engine, &cx, self.doc_bounds, visible, zoom)?;
        }
        let in_area = strokes
            .iter()
            .filter(|layered| region.is_none() || layered.stroke.bounds().intersects(&area));
        // PDF pages and pictures lie on the layers under all the ink: drawn first, from
        // rasters kept between frames.
        let (under, ink): (Vec<&LayeredStroke>, Vec<&LayeredStroke>) =
            in_area.partition(|layered| {
                matches!(layered.layer, StrokeLayer::Document | StrokeLayer::Image)
                    && ImageLayer::takes(&layered.stroke)
            });
        for layered in under {
            self.images.draw(&cx, &layered.stroke, zoom)?;
        }
        StrokeContent::default()
            .with_strokes(ink.into_iter().cloned().collect())
            .with_bounds(self.viewport_bounds())
            // Onto the background drawn above, so highlighters blend with its color.
            .draw_onto_paper_to_cairo(
                &cx,
                self.engine.document.config.background.color,
                /* optimize_printing */ false,
                /* margin */ 0.0,
                /* image_scale */ zoom,
            )?;
        Ok(())
    }

    /// Draws what the current pen shows on top onto `surface`: e.g. a selection being
    /// dragged, also off the document. The app draws the brush stroke, the eraser and a lasso
    /// itself while the pen moves.
    pub(crate) fn draw_pen(&self, surface: &cairo::ImageSurface) -> anyhow::Result<()> {
        let penholder = &self.engine.penholder;
        if penholder.brush_stroke_in_progress().is_some()
            || penholder.eraser_down()
            || penholder.selector_lassoing()
        {
            return Ok(());
        }
        let cx = cairo::Context::new(surface).context("Creating the cairo context failed")?;
        cx.scale(self.viewport.zoom, self.viewport.zoom);
        cx.translate(-self.viewport.x, -self.viewport.y);
        self.engine.draw_pen_on_doc_to_cairo(&cx)
    }
}

pub(crate) fn new_surface(width: u32, height: u32) -> anyhow::Result<cairo::ImageSurface> {
    cairo::ImageSurface::create(
        cairo::Format::ARgb32,
        i32::try_from(width).context("Width too large")?,
        i32::try_from(height).context("Height too large")?,
    )
    .context("Creating the cairo surface failed")
}

/// Copies `surface` into the RGBA buffer `out`.
pub(crate) fn copy_surface_to_rgba(
    surface: &mut cairo::ImageSurface,
    out: &mut [u8],
    layout: PixelLayout,
) -> anyhow::Result<()> {
    surface.flush();
    let src_stride = usize::try_from(surface.stride()).context("Negative cairo stride")?;
    let src = surface.data().context("Accessing the cairo surface data failed")?;
    copy_bgra_to_rgba(&src, src_stride, out, layout);
    Ok(())
}

/// Caches the rendered background tile, which only changes with the background or the zoom.
///
/// Rendering the background as one large SVG costs time proportional to the drawn area, so
/// zoomed out views took seconds. Repeating a small pre-rendered tile, like the desktop app
/// does, is cheap at any size.
#[derive(Default)]
pub(crate) struct BackgroundTiles {
    cached: RefCell<Option<CachedTile>>,
}

struct CachedTile {
    background: Background,
    image_scale: f64,
    surface: cairo::ImageSurface,
}

impl BackgroundTiles {
    /// The tile for `background` at `image_scale`, rendering it when not cached.
    fn get(
        &self,
        background: &Background,
        image_scale: f64,
    ) -> anyhow::Result<cairo::ImageSurface> {
        let mut cached = self.cached.borrow_mut();
        if let Some(tile) = cached.as_ref()
            && tile.background == *background
            && tile.image_scale == image_scale
        {
            // Cloning a cairo surface only takes a reference.
            return Ok(tile.surface.clone());
        }
        let image = background
            .gen_tile_image(image_scale)
            .context("Rendering the background tile failed")?;
        let surface = image_to_surface(&image)?;
        *cached =
            Some(CachedTile { background: *background, image_scale, surface: surface.clone() });
        Ok(surface)
    }
}

/// Fills `visible` with the background, repeating its tile from the document origin.
fn draw_background(
    cx: &cairo::Context,
    tiles: &BackgroundTiles,
    background: &Background,
    visible: Aabb,
    zoom: f64,
) -> anyhow::Result<()> {
    let tile_size = background.tile_size();
    let largest_side = tile_size.x.max(tile_size.y);
    let smallest_side = tile_size.x.min(tile_size.y);
    // The tile is rasterized to whole pixels. Picking the scale that makes its largest side a
    // whole number of pixels avoids a partly transparent last row or column, which showed as
    // seams between tiles. Isometric tiles can't have both sides whole; the background color
    // painted below hides what is left. At least one pixel per side, at most MAX_TILE_PIXELS.
    let largest_side_pixels = (largest_side * zoom).round().clamp(1.0, MAX_TILE_PIXELS);
    let image_scale = (largest_side_pixels / largest_side).max(1.0 / smallest_side);
    let tile = tiles.get(background, image_scale)?;

    // Anchor the repetition at a tile boundary next to the visible area. Tiles repeat from the
    // document origin, so this is equivalent, but keeps the pattern offset small enough for
    // pixman's 16 bit device coordinates.
    let origin = Vector2::new(
        (visible.mins.x / tile_size.x).floor() * tile_size.x,
        (visible.mins.y / tile_size.y).floor() * tile_size.y,
    );
    let scale_x = f64::from(tile.width()) / tile_size.x;
    let scale_y = f64::from(tile.height()) / tile_size.y;
    let pattern = cairo::SurfacePattern::create(&tile);
    pattern.set_extend(cairo::Extend::Repeat);
    // Maps document coordinates to tile pixels.
    pattern.set_matrix(cairo::Matrix::new(
        scale_x,
        0.0,
        0.0,
        scale_y,
        -scale_x * origin.x,
        -scale_y * origin.y,
    ));

    cx.save()?;
    cx.rectangle(visible.mins.x, visible.mins.y, visible.extents().x, visible.extents().y);
    let color = background.color;
    cx.set_source_rgba(color.r, color.g, color.b, color.a);
    cx.fill_preserve()?;
    cx.set_source(&pattern)?;
    cx.fill()?;
    cx.restore()?;
    Ok(())
}

/// Copies an engine image (premultiplied RGBA) into a cairo surface.
fn image_to_surface(image: &Image) -> anyhow::Result<cairo::ImageSurface> {
    let layout = PixelLayout {
        width: image.pixel_width,
        height: image.pixel_height,
        stride: image.pixel_width as usize * BYTES_PER_PIXEL,
    };
    if image.data.len() < layout.min_len() {
        bail!("Image data of {} bytes is too small for {layout:?}", image.data.len());
    }
    let mut surface = cairo::ImageSurface::create(
        cairo::Format::ARgb32,
        i32::try_from(layout.width).context("Image width too large")?,
        i32::try_from(layout.height).context("Image height too large")?,
    )
    .context("Creating the tile surface failed")?;
    let dst_stride = usize::try_from(surface.stride()).context("Negative cairo stride")?;
    {
        let mut dst = surface.data().context("Accessing the tile surface data failed")?;
        copy_rgba_to_bgra(&image.data, layout, &mut dst, dst_stride);
    }
    surface.mark_dirty();
    Ok(surface)
}

/// Draws the outline of every page intersecting `visible`, one device pixel wide.
fn draw_page_borders(
    engine: &Engine,
    cx: &cairo::Context,
    doc_bounds: Aabb,
    visible: Aabb,
    zoom: f64,
) -> anyhow::Result<()> {
    let format = &engine.document.config.format;
    if !format.show_borders {
        return Ok(());
    }
    cx.save()?;
    // A little slack so the outer borders, which sit on the document edge, stay visible.
    let clip = doc_bounds.loosened(2.0 / zoom);
    cx.rectangle(clip.mins.x, clip.mins.y, clip.extents().x, clip.extents().y);
    cx.clip();
    for page in visible.split_extended_origin_aligned(format.size(), SplitOrder::default()) {
        if page.intersects(&visible) {
            cx.rectangle(page.mins.x, page.mins.y, page.extents().x, page.extents().y);
        }
    }
    let color = format.border_color;
    cx.set_source_rgba(color.r, color.g, color.b, color.a);
    cx.set_line_width(1.0 / zoom);
    cx.stroke()?;
    cx.restore()?;
    Ok(())
}

/// Converts cairo's `ARGB32` (native-endian, so BGRA bytes on little-endian targets) into
/// RGBA bytes. Both are premultiplied.
fn copy_bgra_to_rgba(src: &[u8], src_stride: usize, out: &mut [u8], layout: PixelLayout) {
    let row_len = layout.width as usize * BYTES_PER_PIXEL;
    for row in 0..layout.height as usize {
        let src_row = &src[row * src_stride..][..row_len];
        let out_row = &mut out[row * layout.stride..][..row_len];
        let (src_pixels, _) = src_row.as_chunks::<BYTES_PER_PIXEL>();
        let (out_pixels, _) = out_row.as_chunks_mut::<BYTES_PER_PIXEL>();
        for (src_pixel, out_pixel) in src_pixels.iter().zip(out_pixels) {
            let [alpha, red, green, blue] = u32::from_ne_bytes(*src_pixel).to_be_bytes();
            *out_pixel = [red, green, blue, alpha];
        }
    }
}

/// Converts RGBA bytes into cairo's `ARGB32` (native-endian). Both are premultiplied.
fn copy_rgba_to_bgra(src: &[u8], layout: PixelLayout, dst: &mut [u8], dst_stride: usize) {
    let row_len = layout.width as usize * BYTES_PER_PIXEL;
    for row in 0..layout.height as usize {
        let src_row = &src[row * layout.stride..][..row_len];
        let dst_row = &mut dst[row * dst_stride..][..row_len];
        let (src_pixels, _) = src_row.as_chunks::<BYTES_PER_PIXEL>();
        let (dst_pixels, _) = dst_row.as_chunks_mut::<BYTES_PER_PIXEL>();
        for (&[red, green, blue, alpha], dst_pixel) in src_pixels.iter().zip(dst_pixels) {
            *dst_pixel = u32::from_be_bytes([alpha, red, green, blue]).to_ne_bytes();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_red_and_blue_channels() {
        let pixel = u32::from_be_bytes([0x80, 0x10, 0x20, 0x30]).to_ne_bytes();
        let layout = PixelLayout { width: 1, height: 1, stride: BYTES_PER_PIXEL };
        let mut out = [0_u8; 4];

        copy_bgra_to_rgba(&pixel, BYTES_PER_PIXEL, &mut out, layout);

        assert_eq!(out, [0x10, 0x20, 0x30, 0x80]);
    }

    #[test]
    fn rgba_to_bgra_round_trips() {
        let rgba = [0x10, 0x20, 0x30, 0x80];
        let layout = PixelLayout { width: 1, height: 1, stride: BYTES_PER_PIXEL };
        let mut native = [0_u8; 4];
        let mut back = [0_u8; 4];

        copy_rgba_to_bgra(&rgba, layout, &mut native, BYTES_PER_PIXEL);
        copy_bgra_to_rgba(&native, BYTES_PER_PIXEL, &mut back, layout);

        assert_eq!(back, rgba);
    }

    #[test]
    fn min_len_ignores_padding_after_last_row() {
        let layout = PixelLayout { width: 2, height: 3, stride: 12 };

        assert_eq!(layout.min_len(), 12 * 2 + 2 * BYTES_PER_PIXEL);
    }
}
