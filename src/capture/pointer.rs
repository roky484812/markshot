//! Drawing the mouse pointer into screenshots.
//!
//! The screenshot portal leaves the pointer out, so MarkShot draws it itself:
//! the arrow comes from the user's cursor theme (Xcursor files) and the
//! position from the first pointer event our overlay or toast window receives.

use std::path::{Path, PathBuf};

use gtk::gio;
use gtk::prelude::*;
use image::RgbaImage;

use super::geometry::Rect;

/// Xcursor chunk type of an image.
const XCURSOR_IMAGE: u32 = 0xfffd_0002;
/// Cursor size used when the desktop doesn't say (logical px).
const DEFAULT_SIZE: u32 = 24;

/// One frame of a cursor at one nominal size.
#[derive(Debug, Clone)]
pub struct CursorImage {
    pub nominal: u32,
    pub xhot: u32,
    pub yhot: u32,
    pub pixels: RgbaImage,
}

/// The pointer arrow at all sizes its theme provides.
#[derive(Debug, Clone)]
pub struct Cursor {
    images: Vec<CursorImage>,
    /// Logical size the desktop draws cursors at.
    pub size: u32,
}

impl Cursor {
    /// The arrow from the desktop's cursor theme, or a built-in one.
    pub fn load() -> Self {
        let (theme, size) = desktop_cursor_settings();
        let images = find_cursor_file(&theme)
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| parse_xcursor(&bytes))
            .unwrap_or_else(|| {
                eprintln!("markshot: cursor theme '{theme}' not found; using a built-in pointer");
                vec![builtin_arrow()]
            });
        Self { images, size }
    }

    /// The cursor `size_px` pixels tall, with its hotspot. Uses the closest
    /// theme size at or above `size_px` and scales it if needed.
    pub fn render(&self, size_px: u32) -> (RgbaImage, u32, u32) {
        let size_px = size_px.max(1);
        let best = self
            .images
            .iter()
            .filter(|i| i.nominal >= size_px)
            .min_by_key(|i| i.nominal)
            .or_else(|| self.images.iter().max_by_key(|i| i.nominal))
            .expect("a cursor always has at least one image");
        if best.nominal == size_px {
            return (best.pixels.clone(), best.xhot, best.yhot);
        }
        let k = f64::from(size_px) / f64::from(best.nominal);
        let scale = |v: u32| ((f64::from(v) * k).round() as u32).max(1);
        let pixels = image::imageops::resize(
            &best.pixels,
            scale(best.pixels.width()),
            scale(best.pixels.height()),
            image::imageops::FilterType::CatmullRom,
        );
        let hot = |v: u32| (f64::from(v) * k).round() as u32;
        (pixels, hot(best.xhot), hot(best.yhot))
    }
}

/// Draw `cursor` into `desktop` (a screenshot of the whole logical `layout`)
/// with its hotspot at the global logical `pointer` position.
pub fn composite(desktop: &mut RgbaImage, layout: Rect, pointer: (f64, f64), cursor: &Cursor) {
    if layout.is_empty() {
        return;
    }
    // Pixels per logical pixel in this screenshot (the highest monitor scale).
    let scale = f64::from(desktop.width()) / f64::from(layout.width);
    let size_px = (f64::from(cursor.size) * scale).round() as u32;
    let (pixels, xhot, yhot) = cursor.render(size_px);
    let x = ((pointer.0 - f64::from(layout.x)) * scale).round() as i64 - i64::from(xhot);
    let y = ((pointer.1 - f64::from(layout.y)) * scale).round() as i64 - i64::from(yhot);
    image::imageops::overlay(desktop, &pixels, x, y);
}

/// Cursor theme name and logical size from GNOME settings (or the environment).
fn desktop_cursor_settings() -> (String, u32) {
    let mut theme = String::new();
    let mut size = 0;
    let has_schema = gio::SettingsSchemaSource::default()
        .and_then(|s| s.lookup("org.gnome.desktop.interface", true))
        .is_some();
    if has_schema {
        let settings = gio::Settings::new("org.gnome.desktop.interface");
        theme = settings.string("cursor-theme").to_string();
        size = settings.int("cursor-size").max(0) as u32;
    }
    if theme.is_empty() {
        theme = std::env::var("XCURSOR_THEME").unwrap_or_default();
    }
    if size == 0 {
        size = std::env::var("XCURSOR_SIZE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(DEFAULT_SIZE);
    }
    if theme.is_empty() {
        theme = "default".to_owned();
    }
    (theme, size.clamp(8, 256))
}

/// Directories cursor themes live in, in lookup order.
fn icon_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(Path::new(&home).join(".icons"));
    }
    dirs.push(gtk::glib::user_data_dir().join("icons"));
    for dir in gtk::glib::system_data_dirs() {
        dirs.push(dir.join("icons"));
    }
    dirs.push(PathBuf::from("/usr/share/pixmaps"));
    dirs
}

/// The arrow cursor file of `theme`, following `Inherits=` and falling back to Adwaita.
fn find_cursor_file(theme: &str) -> Option<PathBuf> {
    let dirs = icon_dirs();
    let mut queue = vec![theme.to_owned()];
    let mut seen = Vec::new();
    while let Some(name) = queue.pop() {
        if seen.contains(&name) || seen.len() > 16 {
            continue;
        }
        for dir in &dirs {
            for file in ["default", "left_ptr"] {
                let path = dir.join(&name).join("cursors").join(file);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
        let mut parents: Vec<String> = dirs
            .iter()
            .filter_map(|d| std::fs::read_to_string(d.join(&name).join("index.theme")).ok())
            .flat_map(|index| inherits(&index))
            .collect();
        seen.push(name);
        // Search parents in their listed order (the queue pops from the end).
        parents.reverse();
        queue.extend(parents);
        if queue.is_empty() && !seen.iter().any(|s| s == "Adwaita") {
            queue.push("Adwaita".to_owned());
        }
    }
    None
}

/// Theme names from an `index.theme` `Inherits=` line.
fn inherits(index: &str) -> Vec<String> {
    index
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Inherits"))
        .filter_map(|rest| rest.trim_start().strip_prefix('='))
        .flat_map(|list| list.split([',', ';']))
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The first frame of every size in an Xcursor file.
pub fn parse_xcursor(bytes: &[u8]) -> Option<Vec<CursorImage>> {
    if bytes.get(0..4)? != b"Xcur" {
        return None;
    }
    let ntoc = read_u32(bytes, 12)? as usize;
    let mut images: Vec<CursorImage> = Vec::new();
    for i in 0..ntoc.min(1024) {
        let entry = 16 + i * 12;
        if read_u32(bytes, entry)? != XCURSOR_IMAGE {
            continue;
        }
        let nominal = read_u32(bytes, entry + 4)?;
        if images.iter().any(|img| img.nominal == nominal) {
            continue; // a later animation frame
        }
        let pos = read_u32(bytes, entry + 8)? as usize;
        let header = read_u32(bytes, pos)? as usize;
        let (width, height) = (read_u32(bytes, pos + 16)?, read_u32(bytes, pos + 20)?);
        let (xhot, yhot) = (read_u32(bytes, pos + 24)?, read_u32(bytes, pos + 28)?);
        if width == 0 || height == 0 || width > 1024 || height > 1024 {
            continue;
        }
        let data = bytes.get(pos + header..pos + header + (width * height * 4) as usize)?;
        // ARGB32, premultiplied, little-endian → straight RGBA.
        let mut rgba = Vec::with_capacity(data.len());
        for px in data.as_chunks::<4>().0 {
            let [b, g, r, a] = *px;
            let unpremultiply = |c: u8| {
                if a == 0 {
                    0
                } else {
                    ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                }
            };
            rgba.extend_from_slice(&[unpremultiply(r), unpremultiply(g), unpremultiply(b), a]);
        }
        images.push(CursorImage {
            nominal,
            xhot: xhot.min(width - 1),
            yhot: yhot.min(height - 1),
            pixels: RgbaImage::from_raw(width, height, rgba)?,
        });
    }
    (!images.is_empty()).then_some(images)
}

/// A plain arrow (white with a black outline) for systems without a cursor theme.
fn builtin_arrow() -> CursorImage {
    const SIZE: u32 = 24;
    // The arrow outline, hotspot at (1, 1).
    const POLY: [(f64, f64); 7] = [
        (1.0, 1.0),
        (1.0, 18.0),
        (5.5, 14.0),
        (8.5, 21.0),
        (11.5, 19.8),
        (8.6, 13.0),
        (14.5, 13.0),
    ];
    let inside = |x: f64, y: f64| {
        // Even-odd rule: count edge crossings of a ray to the right.
        let previous = POLY.iter().cycle().skip(POLY.len() - 1);
        POLY.iter()
            .zip(previous)
            .filter(|&(&(xi, yi), &(xj, yj))| {
                (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi
            })
            .count()
            % 2
            == 1
    };
    let near_edge = |x: f64, y: f64| {
        (0..POLY.len()).any(|i| {
            let (ax, ay) = POLY[i];
            let (bx, by) = POLY[(i + 1) % POLY.len()];
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (ax + t * dx - x).hypot(ay + t * dy - y) <= 1.0
        })
    };
    let pixels = RgbaImage::from_fn(SIZE, SIZE, |x, y| {
        let (cx, cy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        if near_edge(cx, cy) {
            image::Rgba([0, 0, 0, 255])
        } else if inside(cx, cy) {
            image::Rgba([255, 255, 255, 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        }
    });
    CursorImage {
        nominal: SIZE,
        xhot: 1,
        yhot: 1,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal Xcursor file with one `size`×`size` image per entry.
    fn xcursor(sizes: &[u32]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"Xcur");
        for v in [16u32, 0x1_0000, sizes.len() as u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let mut pos = 16 + 12 * sizes.len();
        let mut chunks = Vec::new();
        for &size in sizes {
            for v in [XCURSOR_IMAGE, size, pos as u32] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            let mut chunk = Vec::new();
            for v in [36, XCURSOR_IMAGE, size, 1, size, size, 2, 3, 0] {
                chunk.extend_from_slice(&u32::to_le_bytes(v));
            }
            for _ in 0..size * size {
                // Half-transparent red, premultiplied: B G R A.
                chunk.extend_from_slice(&[0, 0, 64, 128]);
            }
            pos += chunk.len();
            chunks.push(chunk);
        }
        for chunk in chunks {
            out.extend_from_slice(&chunk);
        }
        out
    }

    #[test]
    fn parses_xcursor_images() {
        let images = parse_xcursor(&xcursor(&[24, 48])).unwrap();
        assert_eq!(images.len(), 2);
        assert_eq!(images[1].nominal, 48);
        assert_eq!((images[0].xhot, images[0].yhot), (2, 3));
        // Premultiplied 64/128 becomes straight 128.
        assert_eq!(images[0].pixels.get_pixel(0, 0).0, [128, 0, 0, 128]);
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse_xcursor(b"PNG\0garbage").is_none());
        assert!(parse_xcursor(&xcursor(&[24])[..40]).is_none());
    }

    #[test]
    fn picks_and_scales_the_closest_size() {
        let cursor = Cursor {
            images: parse_xcursor(&xcursor(&[24, 48])).unwrap(),
            size: 24,
        };
        assert_eq!(cursor.render(24).0.width(), 24);
        // 30 px (24 at 125 %) is scaled down from the 48 px image.
        let (img, xhot, yhot) = cursor.render(30);
        assert_eq!(img.dimensions(), (30, 30));
        assert_eq!((xhot, yhot), (1, 2));
        // Bigger than anything available: scale up the largest.
        assert_eq!(cursor.render(96).0.width(), 96);
    }

    #[test]
    fn composites_at_the_hotspot_in_image_pixels() {
        let cursor = Cursor {
            images: vec![builtin_arrow()],
            size: 24,
        };
        // A 200×100 logical layout captured at 2×.
        let mut desktop = RgbaImage::from_pixel(400, 200, image::Rgba([0, 128, 0, 255]));
        composite(
            &mut desktop,
            Rect::new(-100, 0, 200, 100),
            (0.0, 50.0),
            &cursor,
        );
        // The hotspot of the 48 px arrow lands at pixel (200, 100): the tip's
        // dark outline is there, the far corner is untouched.
        let tip = desktop.get_pixel(200, 100).0;
        assert!(tip[1] < 90, "tip should be dark, got {tip:?}");
        assert_eq!(desktop.get_pixel(150, 50).0, [0, 128, 0, 255]);
        // Inside the arrow is white.
        assert_eq!(desktop.get_pixel(206, 120).0, [255, 255, 255, 255]);
    }

    #[test]
    fn reads_inherited_themes() {
        let index = "[Icon Theme]\nName=Foo\nInherits = Adwaita, hicolor;\n";
        assert_eq!(inherits(index), vec!["Adwaita", "hicolor"]);
        assert!(inherits("[Icon Theme]\nName=Foo\n").is_empty());
    }

    #[test]
    fn builtin_arrow_has_tip_at_hotspot() {
        let arrow = builtin_arrow();
        assert_eq!(arrow.pixels.get_pixel(1, 1).0[3], 255);
        assert_eq!(arrow.pixels.get_pixel(20, 3).0[3], 0);
    }

    /// Reads the real system theme; skipped where no themes are installed.
    #[test]
    fn system_adwaita_cursor_parses_if_installed() {
        let path = Path::new("/usr/share/icons/Adwaita/cursors/default");
        if let Ok(bytes) = std::fs::read(path) {
            let images = parse_xcursor(&bytes).expect("Adwaita cursor parses");
            assert!(images.iter().any(|i| i.nominal == 24));
        }
    }
}
