//! Drawing annotations with GTK render nodes (vector paths, text layouts and
//! blur), so the same code draws on screen and into the exported image.

use gtk::prelude::*;
use gtk::{gdk, graphene, gsk, pango};

use super::model::{Annotation, Point, Shape, Style};

/// The image under the annotations, needed by Blur and Pixelate: `texture`
/// drawn at `bounds` (in annotation coordinates), and its mosaic for
/// Pixelate (see [`super::mosaic`]), drawn at its own bounds.
pub struct Background {
    pub texture: gdk::Texture,
    pub bounds: graphene::Rect,
    pub mosaic: Option<(gdk::Texture, graphene::Rect)>,
}

const BLUR_RADIUS: f32 = 12.0;
const HIGHLIGHTER_ALPHA: f32 = 0.4;
const SHADOW: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 0.0, 0.35);

/// Draw `items` in order onto `snapshot` (in annotation coordinates).
pub fn draw<'a>(
    snapshot: &gtk::Snapshot,
    items: impl IntoIterator<Item = &'a Annotation>,
    background: &Background,
    pango: &pango::Context,
) {
    for item in items {
        draw_one(snapshot, item, background, pango);
    }
}

pub fn draw_one(
    snapshot: &gtk::Snapshot,
    item: &Annotation,
    background: &Background,
    pango: &pango::Context,
) {
    let style = &item.style;
    match &item.shape {
        Shape::Pen(points) => freehand(snapshot, points, style.width, style.color),
        Shape::Highlighter(points) => {
            let mut color = style.color;
            color.set_alpha(HIGHLIGHTER_ALPHA);
            freehand(snapshot, points, style.highlighter_width(), color);
        }
        Shape::Line(a, b) => {
            let path = builder_line(*a, *b).to_path();
            snapshot.append_stroke(&path, &stroke(style.width), &style.color);
        }
        Shape::Arrow(a, b) => arrow(snapshot, *a, *b, style),
        Shape::Rectangle(a, b) => {
            let builder = gsk::PathBuilder::new();
            builder.add_rect(&rect(*a, *b));
            let stroke = stroke(style.width);
            stroke.set_line_join(gsk::LineJoin::Miter);
            snapshot.append_stroke(&builder.to_path(), &stroke, &style.color);
        }
        Shape::Ellipse(a, b) => {
            let bounds = rect(*a, *b);
            let radius = graphene::Size::new(bounds.width() / 2.0, bounds.height() / 2.0);
            let builder = gsk::PathBuilder::new();
            builder.add_rounded_rect(&gsk::RoundedRect::new(
                bounds, radius, radius, radius, radius,
            ));
            snapshot.append_stroke(&builder.to_path(), &stroke(style.width), &style.color);
        }
        Shape::Blur(a, b) => {
            let area = rect(*a, *b);
            snapshot.push_clip(&area);
            snapshot.push_blur(f64::from(BLUR_RADIUS));
            snapshot.append_texture(&background.texture, &background.bounds);
            snapshot.pop();
            snapshot.pop();
        }
        Shape::Pixelate(a, b) => {
            if let Some((mosaic, bounds)) = &background.mosaic {
                snapshot.push_clip(&rect(*a, *b));
                // Nearest: hard-edged blocks at any zoom.
                snapshot.append_scaled_texture(mosaic, gsk::ScalingFilter::Nearest, bounds);
                snapshot.pop();
            }
        }
        Shape::Text { at, text } => {
            let layout = text_layout(pango, text, style.text_size(), true);
            snapshot.save();
            snapshot.translate(&graphene::Point::new(at.x as f32 + 1.0, at.y as f32 + 1.0));
            snapshot.append_layout(&layout, &SHADOW);
            snapshot.translate(&graphene::Point::new(-1.0, -1.0));
            snapshot.append_layout(&layout, &style.color);
            snapshot.restore();
        }
        Shape::Number { at, value } => number(snapshot, *at, *value, style, pango),
    }
}

/// The layout used for text annotations (also used to size the text entry).
pub fn text_layout(pango: &pango::Context, text: &str, size: f64, bold: bool) -> pango::Layout {
    let layout = pango::Layout::new(pango);
    let mut font = pango::FontDescription::new();
    font.set_family("Sans");
    if bold {
        font.set_weight(pango::Weight::Bold);
    }
    font.set_absolute_size(size * f64::from(pango::SCALE));
    layout.set_font_description(Some(&font));
    layout.set_text(text);
    layout
}

fn stroke(width: f64) -> gsk::Stroke {
    let stroke = gsk::Stroke::new(width as f32);
    stroke.set_line_cap(gsk::LineCap::Round);
    stroke.set_line_join(gsk::LineJoin::Round);
    stroke
}

fn gpoint(p: Point) -> graphene::Point {
    graphene::Point::new(p.x as f32, p.y as f32)
}

fn rect(a: Point, b: Point) -> graphene::Rect {
    graphene::Rect::new(
        a.x.min(b.x) as f32,
        a.y.min(b.y) as f32,
        (a.x - b.x).abs() as f32,
        (a.y - b.y).abs() as f32,
    )
}

fn builder_line(a: Point, b: Point) -> gsk::PathBuilder {
    let builder = gsk::PathBuilder::new();
    builder.move_to(a.x as f32, a.y as f32);
    builder.line_to(b.x as f32, b.y as f32);
    builder
}

fn freehand(snapshot: &gtk::Snapshot, points: &[Point], width: f64, color: gdk::RGBA) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let builder = gsk::PathBuilder::new();
    if rest.is_empty() {
        // A single click: a dot.
        builder.add_circle(&gpoint(*first), (width / 2.0) as f32);
        snapshot.append_fill(&builder.to_path(), gsk::FillRule::Winding, &color);
        return;
    }
    builder.move_to(first.x as f32, first.y as f32);
    for p in rest {
        builder.line_to(p.x as f32, p.y as f32);
    }
    snapshot.append_stroke(&builder.to_path(), &stroke(width), &color);
}

/// Geometry of an arrow from `a` to `b`: where the shaft ends and the three
/// corners of the head. Pure, so it can be tested.
pub fn arrow_geometry(a: Point, b: Point, width: f64) -> (Point, [Point; 3]) {
    let length = a.distance(b);
    let (dx, dy) = if length > 0.0 {
        ((b.x - a.x) / length, (b.y - a.y) / length)
    } else {
        (1.0, 0.0)
    };
    let head = (10.0 + width * 3.0).min(length * 0.6);
    let half = head * 0.55;
    let base = Point::new(b.x - dx * head, b.y - dy * head);
    let left = Point::new(base.x - dy * half, base.y + dx * half);
    let right = Point::new(base.x + dy * half, base.y - dx * half);
    // End the shaft inside the head so the round cap never pokes out.
    let shaft_end = Point::new(b.x - dx * head * 0.6, b.y - dy * head * 0.6);
    (shaft_end, [b, left, right])
}

fn arrow(snapshot: &gtk::Snapshot, a: Point, b: Point, style: &Style) {
    let (shaft_end, [tip, left, right]) = arrow_geometry(a, b, style.width);
    snapshot.append_stroke(
        &builder_line(a, shaft_end).to_path(),
        &stroke(style.width),
        &style.color,
    );
    let head = gsk::PathBuilder::new();
    head.move_to(tip.x as f32, tip.y as f32);
    head.line_to(left.x as f32, left.y as f32);
    head.line_to(right.x as f32, right.y as f32);
    head.close();
    let path = head.to_path();
    snapshot.append_fill(&path, gsk::FillRule::Winding, &style.color);
    // Round the head's corners a little.
    let edge = gsk::Stroke::new((style.width * 0.5) as f32);
    edge.set_line_join(gsk::LineJoin::Round);
    snapshot.append_stroke(&path, &edge, &style.color);
}

fn number(snapshot: &gtk::Snapshot, at: Point, value: u32, style: &Style, pango: &pango::Context) {
    let radius = style.marker_radius() as f32;
    let circle = gsk::PathBuilder::new();
    circle.add_circle(&gpoint(at), radius);
    let path = circle.to_path();
    snapshot.append_fill(&path, gsk::FillRule::Winding, &style.color);
    snapshot.append_stroke(&path, &gsk::Stroke::new(2.0), &gdk::RGBA::WHITE);

    let layout = text_layout(pango, &value.to_string(), f64::from(radius) * 1.15, true);
    let (_, logical) = layout.pixel_extents();
    let text_color = if luminance(style.color) > 0.6 {
        gdk::RGBA::BLACK
    } else {
        gdk::RGBA::WHITE
    };
    snapshot.save();
    snapshot.translate(&graphene::Point::new(
        at.x as f32 - logical.width() as f32 / 2.0 - logical.x() as f32,
        at.y as f32 - logical.height() as f32 / 2.0 - logical.y() as f32,
    ));
    snapshot.append_layout(&layout, &text_color);
    snapshot.restore();
}

/// Perceived brightness (0–1), to pick readable text on a coloured marker.
fn luminance(c: gdk::RGBA) -> f32 {
    0.299 * c.red() + 0.587 * c.green() + 0.114 * c.blue()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_head_points_at_the_target() {
        let (shaft_end, [tip, left, right]) =
            arrow_geometry(Point::new(0.0, 0.0), Point::new(100.0, 0.0), 4.0);
        assert_eq!(tip, Point::new(100.0, 0.0));
        // Head is 22 px long, symmetric about the shaft.
        assert!((left.x - 78.0).abs() < 1e-9 && (right.x - 78.0).abs() < 1e-9);
        assert!((left.y + right.y).abs() < 1e-9 && left.y != 0.0);
        assert!(shaft_end.x > left.x && shaft_end.x < tip.x);
    }

    #[test]
    fn short_arrows_keep_a_proportional_head() {
        let (_, [tip, left, _]) = arrow_geometry(Point::new(0.0, 0.0), Point::new(0.0, 10.0), 8.0);
        assert_eq!(tip, Point::new(0.0, 10.0));
        assert!((left.y - 4.0).abs() < 1e-9, "head is 60 % of a short arrow");
    }

    #[test]
    fn readable_marker_text() {
        assert!(luminance(gdk::RGBA::WHITE) > 0.6);
        assert!(luminance(gdk::RGBA::new(0.89, 0.11, 0.14, 1.0)) < 0.6);
    }
}
