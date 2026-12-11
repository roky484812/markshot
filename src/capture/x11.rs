//! Fallback capture for X11 sessions without a screenshot portal backend.

use image::RgbaImage;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt, ImageFormat, ImageOrder, Window};

use super::geometry::Rect;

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

/// A top-level window, in X (physical) pixels.
pub struct XWindow {
    pub title: String,
    pub focused: bool,
    pub rect: Rect,
}

/// Visible windows on the current desktop, topmost first, as the window
/// manager lists them (`_NET_CLIENT_LIST_STACKING`).
pub fn list_windows() -> Result<Vec<XWindow>, String> {
    let (conn, screen_num) =
        x11rb::connect(None).map_err(|e| format!("cannot connect to X server: {e}"))?;
    let root = conn.setup().roots[screen_num].root;
    let atom = |name: &str| -> Result<Atom, String> {
        conn.intern_atom(false, name.as_bytes())
            .map_err(|e| e.to_string())?
            .reply()
            .map(|r| r.atom)
            .map_err(|e| e.to_string())
    };
    let stacking = atom("_NET_CLIENT_LIST_STACKING")?;
    let active = atom("_NET_ACTIVE_WINDOW")?;
    let current_desktop = atom("_NET_CURRENT_DESKTOP")?;
    let wm_desktop = atom("_NET_WM_DESKTOP")?;
    let wm_state = atom("_NET_WM_STATE")?;
    let hidden = atom("_NET_WM_STATE_HIDDEN")?;
    let wm_type = atom("_NET_WM_WINDOW_TYPE")?;
    let wanted_types = [
        atom("_NET_WM_WINDOW_TYPE_NORMAL")?,
        atom("_NET_WM_WINDOW_TYPE_DIALOG")?,
        atom("_NET_WM_WINDOW_TYPE_UTILITY")?,
    ];
    let net_frame = atom("_NET_FRAME_EXTENTS")?;
    let gtk_frame = atom("_GTK_FRAME_EXTENTS")?;
    let net_name = atom("_NET_WM_NAME")?;
    let utf8 = atom("UTF8_STRING")?;

    let cardinals = |window: Window, property: Atom, kind: AtomEnum| -> Vec<u32> {
        conn.get_property(false, window, property, kind, 0, 1024)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32().map(Iterator::collect))
            .unwrap_or_default()
    };
    let text = |window: Window, property: Atom, kind: Atom| -> Option<String> {
        let reply = conn
            .get_property(false, window, property, kind, 0, 4096)
            .ok()?
            .reply()
            .ok()?;
        (!reply.value.is_empty()).then(|| String::from_utf8_lossy(&reply.value).into_owned())
    };
    let extents = |window: Window, property: Atom| -> Option<[u32; 4]> {
        cardinals(window, property, AtomEnum::CARDINAL)
            .try_into()
            .ok()
    };

    let focused = cardinals(root, active, AtomEnum::WINDOW).first().copied();
    let desktop = cardinals(root, current_desktop, AtomEnum::CARDINAL)
        .first()
        .copied();

    let mut windows = Vec::new();
    for window in cardinals(root, stacking, AtomEnum::WINDOW)
        .into_iter()
        .rev()
    {
        if let (Some(current), Some(&on)) = (
            desktop,
            cardinals(window, wm_desktop, AtomEnum::CARDINAL).first(),
        ) && on != current
            && on != u32::MAX
        {
            continue;
        }
        if cardinals(window, wm_state, AtomEnum::ATOM).contains(&hidden) {
            continue;
        }
        let types = cardinals(window, wm_type, AtomEnum::ATOM);
        if !types.is_empty() && !types.iter().any(|t| wanted_types.contains(t)) {
            continue;
        }
        let Ok(Ok(geometry)) = conn.get_geometry(window).map(|c| c.reply()) else {
            continue;
        };
        let Ok(Ok(origin)) = conn
            .translate_coordinates(window, root, 0, 0)
            .map(|c| c.reply())
        else {
            continue;
        };
        let client = Rect::new(
            i32::from(origin.dst_x),
            i32::from(origin.dst_y),
            i32::from(geometry.width),
            i32::from(geometry.height),
        );
        let rect = frame_rect(
            client,
            extents(window, net_frame),
            extents(window, gtk_frame),
        );
        if rect.is_empty() {
            continue;
        }
        let title = text(window, net_name, utf8)
            .or_else(|| text(window, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into()))
            .unwrap_or_default();
        windows.push(XWindow {
            title,
            focused: Some(window) == focused,
            rect,
        });
    }
    Ok(windows)
}

/// The pointer position on the root window, in X (physical) pixels.
pub fn pointer() -> Result<(i32, i32), String> {
    let (conn, screen_num) =
        x11rb::connect(None).map_err(|e| format!("cannot connect to X server: {e}"))?;
    let root = conn.setup().roots[screen_num].root;
    let reply = conn
        .query_pointer(root)
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?;
    Ok((i32::from(reply.root_x), i32::from(reply.root_y)))
}

/// The visible frame of a window whose client area is `client`:
/// server-side decorations (`_NET_FRAME_EXTENTS`) are added, client-side
/// shadows (`_GTK_FRAME_EXTENTS`) taken off. Both are [left, right, top, bottom].
fn frame_rect(client: Rect, net_frame: Option<[u32; 4]>, gtk_frame: Option<[u32; 4]>) -> Rect {
    let as_i32 = |e: [u32; 4]| e.map(|v| i32::try_from(v).unwrap_or(0));
    let mut r = client;
    if let Some([left, right, top, bottom]) = net_frame.map(as_i32) {
        r = Rect::new(
            r.x - left,
            r.y - top,
            r.width + left + right,
            r.height + top + bottom,
        );
    }
    if let Some([left, right, top, bottom]) = gtk_frame.map(as_i32) {
        r = Rect::new(
            r.x + left,
            r.y + top,
            r.width - left - right,
            r.height - top - bottom,
        );
    }
    r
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
    fn frame_adds_decorations_and_removes_shadows() {
        let client = Rect::new(100, 100, 400, 300);
        assert_eq!(frame_rect(client, None, None), client);
        // Server-side title bar 30 px, borders 2 px.
        assert_eq!(
            frame_rect(client, Some([2, 2, 30, 2]), None),
            Rect::new(98, 70, 404, 332)
        );
        // GTK client-side shadow of 20 px around a 40 px deep window.
        assert_eq!(
            frame_rect(client, None, Some([20, 20, 20, 20])),
            Rect::new(120, 120, 360, 260)
        );
    }

    /// Needs an X server with a window manager and a window, e.g. Xvfb +
    /// openbox + xlogo: `cargo test -- --ignored lists_windows`.
    #[test]
    #[ignore = "needs an X server with a window manager"]
    fn lists_windows_from_x_server() {
        let windows = list_windows().expect("X11 window list");
        for w in &windows {
            eprintln!("{:?} focused={} {:?}", w.title, w.focused, w.rect);
        }
        assert!(!windows.is_empty(), "expected at least one window");
    }

    #[test]
    fn rejects_short_buffers() {
        assert!(bgrx_to_rgba(&[0; 7], 2, 1, true).is_none());
    }
}
