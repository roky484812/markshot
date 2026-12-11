//! Mapping monitor layout (logical coordinates) to pixels in a desktop screenshot.
//!
//! The screenshot portal returns one image of the whole desktop. Monitors are
//! reported by GDK in *logical* coordinates; with HiDPI or fractional scaling
//! the image is larger than the logical layout by the scale factor. We derive
//! the factor from the image size itself, which works for 100 %, 125 %, 200 %…

/// A rectangle in logical or pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(&self) -> i32 {
        self.x + self.width
    }

    pub const fn bottom(&self) -> i32 {
        self.y + self.height
    }

    pub const fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    /// The part of `self` inside `other` (empty if they don't overlap).
    pub fn intersect(&self, other: &Rect) -> Rect {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// The smallest rectangle containing all `rects`.
pub fn bounding_box(rects: &[Rect]) -> Option<Rect> {
    let first = rects.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.right(), first.bottom());
    for r in &rects[1..] {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.right());
        y1 = y1.max(r.bottom());
    }
    Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// Pixel rectangle of `rect` (a monitor or a selection) inside a screenshot of the whole `layout`
/// that is `image_width` × `image_height` pixels, clamped to the image.
pub fn rect_in_image(rect: Rect, layout: Rect, image_width: u32, image_height: u32) -> Rect {
    if layout.is_empty() || image_width == 0 || image_height == 0 {
        return Rect::new(0, 0, 0, 0);
    }
    let sx = f64::from(image_width) / f64::from(layout.width);
    let sy = f64::from(image_height) / f64::from(layout.height);

    let to_px = |logical: i32, origin: i32, scale: f64, max: u32| -> i32 {
        let px = (f64::from(logical - origin) * scale).round() as i64;
        px.clamp(0, i64::from(max)) as i32
    };

    let x0 = to_px(rect.x, layout.x, sx, image_width);
    let y0 = to_px(rect.y, layout.y, sy, image_height);
    let x1 = to_px(rect.right(), layout.x, sx, image_width);
    let y1 = to_px(rect.bottom(), layout.y, sy, image_height);
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// A monitor's real size in pixels: its logical size times its scale.
pub fn native_size(monitor: Rect, scale: f64) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let px = |logical: i32| (f64::from(logical.max(0)) * scale).round() as u32;
    (px(monitor.width), px(monitor.height))
}

/// Where a logical `rect` lies in a desktop image of `image_size`, and the size
/// to resample the crop to (if any).
///
/// With mixed scales GNOME renders the whole desktop at the highest scale, so
/// an area on a 100 % monitor next to a 125 % one comes out upscaled. When the
/// area lies on one monitor (`scale` is `Some`), bring it back to that
/// monitor's real pixel size; 1 px of rounding difference is ignored.
pub fn output_geometry(
    image_size: (u32, u32),
    layout: Rect,
    rect: Rect,
    scale: Option<f64>,
) -> (Rect, Option<(u32, u32)>) {
    let px = rect_in_image(rect, layout, image_size.0, image_size.1);
    let resize = scale.map(|s| native_size(rect, s)).filter(|&(w, h)| {
        w > 0
            && h > 0
            && (w.abs_diff(px.width.max(0) as u32) > 1 || h.abs_diff(px.height.max(0) as u32) > 1)
    });
    (px, resize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersects_rectangles() {
        let a = Rect::new(0, 0, 100, 100);
        assert_eq!(
            a.intersect(&Rect::new(50, -10, 100, 30)),
            Rect::new(50, 0, 50, 20)
        );
        assert!(a.intersect(&Rect::new(200, 0, 10, 10)).is_empty());
        assert!(a.contains(0, 99) && !a.contains(100, 0));
    }

    /// The dev machine: HDMI 1920×1080 at 100 % right of a laptop panel at
    /// 125 % (1536×864 logical) that sits 523 px lower. GNOME's screenshot is
    /// 4320×1734 (the whole layout at 125 %).
    #[test]
    fn mixed_scale_layout_from_dev_machine() {
        let hdmi = Rect::new(1536, 0, 1920, 1080);
        let laptop = Rect::new(0, 523, 1536, 864);
        let layout = bounding_box(&[hdmi, laptop]).unwrap();
        assert_eq!(layout, Rect::new(0, 0, 3456, 1387));

        // HDMI comes out upscaled to 125 % …
        assert_eq!(
            rect_in_image(hdmi, layout, 4320, 1734),
            Rect::new(1920, 0, 2400, 1350)
        );
        // … and is scaled back to its native size.
        assert_eq!(native_size(hdmi, 1.0), (1920, 1080));

        // The laptop panel is already at its native size.
        assert_eq!(
            rect_in_image(laptop, layout, 4320, 1734),
            Rect::new(0, 654, 1920, 1080)
        );
        assert_eq!(native_size(laptop, 1.25), (1920, 1080));
    }

    #[test]
    fn native_size_ignores_bad_scales() {
        let m = Rect::new(0, 0, 100, 50);
        assert_eq!(native_size(m, 0.0), (100, 50));
        assert_eq!(native_size(m, f64::NAN), (100, 50));
        assert_eq!(native_size(m, 2.0), (200, 100));
    }

    #[test]
    fn single_monitor_at_100_percent_is_the_whole_image() {
        let m = Rect::new(0, 0, 1920, 1080);
        assert_eq!(rect_in_image(m, m, 1920, 1080), m);
    }

    #[test]
    fn hidpi_200_percent() {
        let m = Rect::new(0, 0, 1920, 1080);
        assert_eq!(rect_in_image(m, m, 3840, 2160), Rect::new(0, 0, 3840, 2160));
    }

    #[test]
    fn fractional_125_percent() {
        // 1920×1080 panel at 125 % → 1536×864 logical.
        let m = Rect::new(0, 0, 1536, 864);
        assert_eq!(rect_in_image(m, m, 1920, 1080), Rect::new(0, 0, 1920, 1080));
    }

    #[test]
    fn two_monitors_side_by_side() {
        let left = Rect::new(0, 0, 1920, 1080);
        let right = Rect::new(1920, 0, 2560, 1440);
        let layout = bounding_box(&[left, right]).unwrap();
        assert_eq!(layout, Rect::new(0, 0, 4480, 1440));

        assert_eq!(rect_in_image(left, layout, 4480, 1440), left);
        assert_eq!(rect_in_image(right, layout, 4480, 1440), right);
    }

    #[test]
    fn negative_origin_layout() {
        // Second monitor placed to the left of the primary.
        let primary = Rect::new(0, 0, 1920, 1080);
        let left = Rect::new(-1280, 0, 1280, 1024);
        let layout = bounding_box(&[primary, left]).unwrap();
        assert_eq!(layout, Rect::new(-1280, 0, 3200, 1080));

        assert_eq!(
            rect_in_image(left, layout, 3200, 1080),
            Rect::new(0, 0, 1280, 1024)
        );
        assert_eq!(
            rect_in_image(primary, layout, 3200, 1080),
            Rect::new(1280, 0, 1920, 1080)
        );
    }

    #[test]
    fn result_is_clamped_to_image() {
        let layout = Rect::new(0, 0, 100, 100);
        let outside = Rect::new(50, 50, 100, 100);
        assert_eq!(
            rect_in_image(outside, layout, 100, 100),
            Rect::new(50, 50, 50, 50)
        );
    }

    #[test]
    fn degenerate_inputs_give_empty_rect() {
        let m = Rect::new(0, 0, 10, 10);
        assert!(rect_in_image(m, Rect::new(0, 0, 0, 0), 10, 10).is_empty());
        assert!(rect_in_image(m, m, 0, 10).is_empty());
        assert_eq!(bounding_box(&[]), None);
    }

    #[test]
    fn output_geometry_resamples_only_on_scale_mismatch() {
        let hdmi = Rect::new(1536, 0, 1920, 1080);
        let laptop = Rect::new(0, 523, 1536, 864);
        let layout = bounding_box(&[hdmi, laptop]).unwrap();
        let image = (4320, 1734);

        // A 100x50 area on the 100 % HDMI screen is 125x63 px in the image.
        let area = Rect::new(2000, 100, 100, 50);
        let (px, resize) = output_geometry(image, layout, area, Some(1.0));
        assert_eq!((px.width, px.height), (125, 63));
        assert_eq!(resize, Some((100, 50)));

        // On the 125 % panel the image already has native pixels.
        let area = Rect::new(100, 600, 100, 50);
        assert_eq!(output_geometry(image, layout, area, Some(1.25)).1, None);

        // Spanning both monitors: keep the image's pixels.
        let area = Rect::new(1400, 600, 300, 100);
        assert_eq!(output_geometry(image, layout, area, None).1, None);
    }
}
