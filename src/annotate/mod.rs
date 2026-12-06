//! Annotations ("markers"): arrows, shapes, pen, text, numbered markers, blur.
//!
//! Used by the region overlay now and by the editor later.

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
    background: &Background<'_>,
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
