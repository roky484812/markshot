//! Putting captures on the clipboard.

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use image::RgbaImage;

thread_local! {
    /// Keeps the app alive while it owns the clipboard (Wayland clipboard data
    /// lives in the owning process), even if "Run in background" is off.
    static OWNER_HOLD: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

/// Convert an RGBA image to a GDK texture.
pub fn texture(image: &RgbaImage) -> gdk::Texture {
    let (width, height) = image.dimensions();
    gdk::MemoryTexture::new(
        width as i32,
        height as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from(image.as_raw().as_slice()),
        (width * 4) as usize,
    )
    .upcast()
}

/// Put `texture` on the clipboard. Must be called while one of our windows is
/// focused, or GNOME ignores the request.
pub fn copy(app: &adw::Application, texture: &gdk::Texture) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let clipboard = display.clipboard();
    clipboard.set_texture(texture);
    own(app, &clipboard);
}

/// Put `text` on the clipboard. Must be called while one of our windows is
/// focused, like [`copy`].
pub fn copy_text(app: &adw::Application, text: &str) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let clipboard = display.clipboard();
    clipboard.set_text(text);
    own(app, &clipboard);
}

/// Stay alive while we own the clipboard.
fn own(app: &adw::Application, clipboard: &gdk::Clipboard) {
    OWNER_HOLD.with_borrow_mut(|hold| {
        if hold.is_none() {
            *hold = Some(app.hold());
        }
    });
    if !WATCHING.replace(true) {
        clipboard.connect_changed(|clipboard| {
            if !clipboard.is_local() {
                // Someone else owns the clipboard now; we may exit.
                OWNER_HOLD.take();
            }
        });
    }
}
