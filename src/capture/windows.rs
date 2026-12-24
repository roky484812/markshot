//! Where windows are, for window capture.
//!
//! - X11: read from the window manager's properties ([`super::x11`]).
//! - GNOME on Wayland: asked from the optional MarkShot Helper extension
//!   (`helper-extension/`), which answers only the running MarkShot.
//! - Anywhere else apps can't know, and window capture uses the desktop's
//!   own picker instead (see [`super::portal::screenshot_interactive`]).
//!
//! Rectangles are in global logical coordinates, like monitor geometry.

use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::geometry::Rect;

pub const HELPER_UUID: &str = "markshot-helper@roky.github.io";
const HELPER_BUS: &str = "io.github.roky.MarkShot.Helper";
const HELPER_PATH: &str = "/io/github/roky/MarkShot/Helper";
const HELPER_IFACE: &str = "io.github.roky.MarkShot.Helper";
const TIMEOUT: Duration = Duration::from_millis(800);
/// Encoding a PNG of a large desktop takes a while.
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(10);

/// Where window positions come from in this session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    X11,
    /// GNOME on Wayland, with the helper extension.
    GnomeHelper,
    /// Nowhere: the desktop's screenshot tool picks windows.
    Desktop,
}

pub fn source() -> Source {
    #[cfg(feature = "x11")]
    if super::x11::is_x11_session() {
        return Source::X11;
    }
    if crate::shortcuts::is_gnome() {
        Source::GnomeHelper
    } else {
        Source::Desktop
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub title: String,
    pub focused: bool,
    pub rect: Rect,
}

/// Visible windows on the current workspace, topmost first. `None` when
/// this session can't tell (no X11, no helper). Ask before showing any
/// window of ours: MarkShot's own windows are listed too (so its
/// Preferences can be captured).
pub async fn list() -> Option<Vec<WindowInfo>> {
    #[cfg(feature = "x11")]
    if source() == Source::X11 {
        let scale = x11_scale();
        return match gio::spawn_blocking(super::x11::list_windows).await {
            Ok(Ok(windows)) => Some(
                windows
                    .into_iter()
                    .map(|w| WindowInfo {
                        title: w.title,
                        focused: w.focused,
                        rect: unscale(w.rect, scale),
                    })
                    .collect(),
            ),
            Ok(Err(err)) => {
                eprintln!("markshot: could not list X11 windows: {err}");
                None
            }
            Err(_) => None,
        };
    }
    if source() != Source::GnomeHelper {
        return None;
    }
    let reply = helper_call("GetWindows", "(a(sbiiii))").await?;
    let (windows,) = reply.get::<(Vec<(String, bool, i32, i32, i32, i32)>,)>()?;
    Some(
        windows
            .into_iter()
            .map(|(title, focused, x, y, w, h)| WindowInfo {
                title,
                focused,
                rect: Rect::new(x, y, w, h),
            })
            .collect(),
    )
}

/// The window "Active Window" captures: the focused one, else the topmost.
pub fn active(windows: &[WindowInfo]) -> Option<&WindowInfo> {
    windows
        .iter()
        .find(|w| w.focused)
        .or_else(|| windows.first())
}

/// The topmost window at (`x`, `y`).
pub fn at(windows: &[WindowInfo], x: f64, y: f64) -> Option<&WindowInfo> {
    let (x, y) = (x.floor() as i32, y.floor() as i32);
    windows.iter().find(|w| w.rect.contains(x, y))
}

/// The pointer position (global logical), where the session can tell
/// without a window of ours: X11 or the helper.
pub async fn pointer() -> Option<(f64, f64)> {
    #[cfg(feature = "x11")]
    if source() == Source::X11 {
        let scale = f64::from(x11_scale());
        let (x, y) = gio::spawn_blocking(super::x11::pointer).await.ok()?.ok()?;
        return Some((f64::from(x) / scale, f64::from(y) / scale));
    }
    let reply = helper_call("GetPointer", "(ii)").await?;
    let (x, y) = reply.get::<(i32, i32)>()?;
    Some((f64::from(x), f64::from(y)))
}

/// A PNG of the whole desktop from the helper (version 2 and later), taken
/// without GNOME's flash and shutter sound. `None` if the helper isn't
/// running or can't.
pub async fn helper_screenshot() -> Option<Vec<u8>> {
    let reply = helper_call_with("Screenshot", None, "(s)", SCREENSHOT_TIMEOUT).await?;
    let (path,) = reply.get::<(String,)>()?;
    let file = gio::File::for_path(&path);
    let bytes = file
        .load_contents_future()
        .await
        .ok()
        .map(|(bytes, _)| bytes.to_vec());
    if let Err(err) = file.delete_future(glib::Priority::DEFAULT).await {
        eprintln!("markshot: could not remove {path}: {err}");
    }
    bytes
}

/// Keep `window` (already presented) above other windows. Wayland apps can't
/// do that themselves, so the helper (version 3 and later) does; without it
/// nothing happens.
pub fn keep_above(window: &gtk::Window) {
    if source() != Source::GnomeHelper {
        return;
    }
    // Make sure GNOME knows the window before the helper looks for it.
    WidgetExt::display(window).sync();
    let title = window.title().unwrap_or_default();
    glib::spawn_future_local(async move {
        let args = (title.as_str(),).to_variant();
        helper_call_with("KeepAbove", Some(&args), "()", TIMEOUT).await;
    });
}

/// The helper's interface version, if it is running (anyone may read it).
pub async fn helper_version() -> Option<u32> {
    let connection = gio::bus_get_future(gio::BusType::Session).await.ok()?;
    let reply = connection
        .call_future(
            Some(HELPER_BUS),
            HELPER_PATH,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(HELPER_IFACE, "Version").to_variant()),
            Some(glib::VariantTy::new("(v)").ok()?),
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT.as_millis() as i32,
        )
        .await
        .ok()?;
    reply.child_value(0).as_variant()?.get::<u32>()
}

async fn helper_call(method: &str, reply: &str) -> Option<glib::Variant> {
    helper_call_with(method, None, reply, TIMEOUT).await
}

async fn helper_call_with(
    method: &str,
    args: Option<&glib::Variant>,
    reply: &str,
    timeout: Duration,
) -> Option<glib::Variant> {
    // The session connection GApplication uses, so the helper sees the
    // owner of MarkShot's bus name.
    let connection = gio::bus_get_future(gio::BusType::Session).await.ok()?;
    connection
        .call_future(
            Some(HELPER_BUS),
            HELPER_PATH,
            HELPER_IFACE,
            method,
            args,
            Some(glib::VariantTy::new(reply).ok()?),
            gio::DBusCallFlags::NO_AUTO_START,
            timeout.as_millis() as i32,
        )
        .await
        .ok()
}

/// X11 window coordinates are device pixels; GDK's are divided by its
/// (integer, display-wide) scale.
#[cfg(feature = "x11")]
fn x11_scale() -> i32 {
    gdk::Display::default()
        .and_then(|d| d.monitors().item(0).and_downcast::<gdk::Monitor>())
        .map_or(1, |m| m.scale_factor().max(1))
}

fn unscale(r: Rect, scale: i32) -> Rect {
    if scale <= 1 {
        return r;
    }
    Rect::new(r.x / scale, r.y / scale, r.width / scale, r.height / scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(title: &str, focused: bool) -> WindowInfo {
        WindowInfo {
            title: title.into(),
            focused,
            rect: Rect::new(0, 0, 10, 10),
        }
    }

    #[test]
    fn active_is_the_focused_window_else_the_topmost() {
        let windows = [window("top", false), window("focused", true)];
        assert_eq!(active(&windows).unwrap().title, "focused");
        let windows = [window("top", false), window("below", false)];
        assert_eq!(active(&windows).unwrap().title, "top");
        assert!(active(&[]).is_none());
    }

    #[test]
    fn finds_the_topmost_window_at_a_point() {
        let mut top = window("top", false);
        top.rect = Rect::new(50, 50, 100, 100);
        let mut below = window("below", false);
        below.rect = Rect::new(0, 0, 400, 400);
        let windows = [top, below];
        assert_eq!(at(&windows, 60.0, 60.0).unwrap().title, "top");
        assert_eq!(at(&windows, 10.5, 10.0).unwrap().title, "below");
        assert!(at(&windows, 500.0, 0.0).is_none());
    }

    #[test]
    fn unscales_x11_coordinates() {
        assert_eq!(
            unscale(Rect::new(200, 100, 800, 600), 2),
            Rect::new(100, 50, 400, 300)
        );
        assert_eq!(unscale(Rect::new(1, 2, 3, 4), 1), Rect::new(1, 2, 3, 4));
    }
}
