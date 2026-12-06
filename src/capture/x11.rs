//! Fallback capture for X11 sessions without a screenshot portal backend.

use image::RgbaImage;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat, ImageOrder};

/// Whether this looks like an X11 session.
pub fn is_x11_session() -> bool {
    match std::env::var("XDG_SESSION_TYPE") {
        Ok(kind) => kind == "x11",
        Err(_) => {
            std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_some()
        }
    }
}

/// Grab the whole root window of the default screen.
pub fn grab_root() -> Result<RgbaImage, String> {
    let (conn, screen_num) =
        x11rb::connect(None).map_err(|e| format!("cannot connect to X server: {e}"))?;
    let setup = conn.setup();
    let screen = &setup.roots[screen_num];
    let (width, height) = (screen.width_in_pixels, screen.height_in_pixels);

    let reply = conn
        .get_image(
            ImageFormat::Z_PIXMAP,
            screen.root,
            0,
            0,
            width,
            height,
            u32::MAX,
        )
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| format!("GetImage failed: {e}"))?;

    let bits_per_pixel = setup
        .pixmap_formats
        .iter()
        .find(|f| f.depth == reply.depth)
        .map(|f| f.bits_per_pixel)
        .unwrap_or(0);
    if bits_per_pixel != 32 || !(reply.depth == 24 || reply.depth == 32) {
        return Err(format!(
            "unsupported X11 pixel format (depth {}, {bits_per_pixel} bpp)",
            reply.depth
        ));
    }

    bgrx_to_rgba(
        &reply.data,
        u32::from(width),
        u32::from(height),
        setup.image_byte_order == ImageOrder::LSB_FIRST,
    )
    .ok_or_else(|| "X11 image data has an unexpected size".to_owned())
}

/// Convert 32-bit TrueColor pixels (0x00RRGGBB) to opaque RGBA.
fn bgrx_to_rgba(data: &[u8], width: u32, height: u32, lsb_first: bool) -> Option<RgbaImage> {
    let pixels = (width as usize) * (height as usize);
    if data.len() < pixels * 4 {
        return None;
    }
    let mut out = Vec::with_capacity(pixels * 4);
    for px in data[..pixels * 4].as_chunks::<4>().0 {
        let (r, g, b) = if lsb_first {
            (px[2], px[1], px[0])
        } else {
            (px[1], px[2], px[3])
        };
        out.extend_from_slice(&[r, g, b, 255]);
    }
    RgbaImage::from_raw(width, height, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_lsb_first_pixels() {
        // Two pixels: pure red, pure blue (stored B, G, R, X).
        let data = [0, 0, 255, 0, 255, 0, 0, 0];
        let img = bgrx_to_rgba(&data, 2, 1, true).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [0, 0, 255, 255]);
    }

    #[test]
    fn converts_msb_first_pixels() {
        let data = [0, 255, 0, 0];
        let img = bgrx_to_rgba(&data, 1, 1, false).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
    }

    /// Needs an X server: `Xvfb :99 -screen 0 640x480x24 & DISPLAY=:99 cargo test -- --ignored`
    #[test]
    #[ignore = "needs an X server (run under Xvfb)"]
    fn grabs_root_window_from_x_server() {
        let img = grab_root().expect("X11 capture");
        assert_eq!(img.dimensions(), (640, 480));
        assert!(img.pixels().all(|p| p.0[3] == 255), "pixels must be opaque");
    }

    #[test]
    fn rejects_short_buffers() {
        assert!(bgrx_to_rgba(&[0; 7], 2, 1, true).is_none());
    }
}
