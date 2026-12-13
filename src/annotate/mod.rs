//! Annotations ("markers") drawn on the region overlay: arrows, shapes, pen,
//! text, numbered markers, blur and pixelate.

pub mod model;
pub mod render;

use gtk::prelude::*;
use gtk::{gdk, graphene, gsk, pango};
use image::RgbaImage;

use crate::output::clipboard;
use model::Annotation;
use render::Background;

/// Burn `items` into `base`, an image of the annotation-space rectangle `area`.
/// Rendered by `renderer` (the GPU renderer of a window that is still open),
/// so the result matches what was drawn on screen. `None` if rendering fails.
pub fn flatten(
    renderer: &gsk::Renderer,
    base: &RgbaImage,
    area: graphene::Rect,
    items: &[Annotation],
    background: &Background,
    pango: &pango::Context,
) -> Option<RgbaImage> {
    let (width, height) = base.dimensions();
    if width == 0 || height == 0 || area.width() <= 0.0 || area.height() <= 0.0 {
        return None;
    }
    let base_texture = clipboard::texture(base);

    let snapshot = gtk::Snapshot::new();
    snapshot.scale(width as f32 / area.width(), height as f32 / area.height());
    snapshot.translate(&graphene::Point::new(-area.x(), -area.y()));
    snapshot.push_clip(&area);
    snapshot.append_texture(&base_texture, &area);
    render::draw(&snapshot, items, background, pango);
    snapshot.pop();
    let node = snapshot.to_node()?;

    let viewport = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let texture = renderer.render_texture(&node, Some(&viewport));
    if texture.width() != width as i32 || texture.height() != height as i32 {
        return None;
    }
    let mut downloader = gdk::TextureDownloader::new(&texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();
    let row = width as usize * 4;
    let mut pixels = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        pixels.extend_from_slice(bytes.get(y * stride..y * stride + row)?);
    }
    RgbaImage::from_raw(width, height, pixels)
}

/// `image` averaged over `block`×`block` squares, one pixel per square (the
/// last row and column cover what is left). Drawn scaled up by `block` with
/// nearest-neighbour filtering, it gives the Pixelate marker's mosaic.
pub fn mosaic(image: &RgbaImage, block: u32) -> RgbaImage {
    let block = block.max(1);
    let (width, height) = image.dimensions();
    let (cols, rows) = (width.div_ceil(block), height.div_ceil(block));
    RgbaImage::from_fn(cols, rows, |col, row| {
        let (x0, y0) = (col * block, row * block);
        let (x1, y1) = ((x0 + block).min(width), (y0 + block).min(height));
        let mut sum = [0u64; 4];
        for y in y0..y1 {
            for x in x0..x1 {
                for (total, value) in sum.iter_mut().zip(image.get_pixel(x, y).0) {
                    *total += u64::from(value);
                }
            }
        }
        let count = u64::from((x1 - x0) * (y1 - y0)).max(1);
        image::Rgba(sum.map(|total| (total / count) as u8))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mosaic_averages_blocks() {
        let image = RgbaImage::from_fn(5, 3, |x, _| {
            if x < 2 {
                image::Rgba([200, 0, 0, 255])
            } else {
                image::Rgba([0, 100, 0, 255])
            }
        });
        let small = mosaic(&image, 2);
        assert_eq!(small.dimensions(), (3, 2));
        assert_eq!(small.get_pixel(0, 0).0, [200, 0, 0, 255]);
        assert_eq!(small.get_pixel(1, 1).0, [0, 100, 0, 255]);
        // The leftover last column is one pixel wide.
        assert_eq!(small.get_pixel(2, 0).0, [0, 100, 0, 255]);
        assert_eq!(mosaic(&image, 0).dimensions(), (5, 3));
    }
}
