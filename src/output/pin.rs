//! Pin a capture to the screen: a small borderless window showing it, to
//! keep a reference in view while working.
//!
//! Drag to move, scroll (or +/-) to zoom, Ctrl+C to copy, Esc or a
//! double-click to close; right-click for a menu. It stays above other
//! windows on GNOME with the MarkShot Helper; elsewhere Wayland doesn't let
//! apps do that, so use the desktop's "Always on Top".

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use image::RgbaImage;

use super::clipboard;
use crate::capture::windows;
use crate::i18n::tr;

/// Largest share of the screen a pinned image starts at.
const MAX_SHARE: f64 = 0.8;
const MIN_ZOOM: f64 = 0.2;
const MAX_ZOOM: f64 = 4.0;
const ZOOM_STEP: f64 = 1.1;

/// Open a pinned window showing `image` (physical pixels).
pub fn show(app: &adw::Application, image: &RgbaImage) {
    let texture = clipboard::texture(image);
    let (width, height) = start_size(image.width(), image.height());

    let picture = gtk::Picture::builder()
        .paintable(&texture)
        .content_fit(gtk::ContentFit::Fill)
        .can_shrink(true)
        .build();
    let window = gtk::Window::builder()
        .application(app)
        .title(tr("MarkShot: Pinned Screenshot"))
        .decorated(false)
        .resizable(true)
        .default_width(width)
        .default_height(height)
        .css_classes(["markshot-pin"])
        .child(&picture)
        .build();

    let zoom = Rc::new(Cell::new(1.0_f64));
    let set_zoom = {
        let window = window.downgrade();
        let zoom = Rc::clone(&zoom);
        move |factor: f64| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let z = factor.clamp(MIN_ZOOM, MAX_ZOOM);
            zoom.set(z);
            window.set_default_size(
                (f64::from(width) * z).round() as i32,
                (f64::from(height) * z).round() as i32,
            );
        }
    };
    let set_zoom = Rc::new(set_zoom);

    let actions = install_actions(app, &window, &texture);

    // Drag anywhere to move; double-click to close.
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .build();
    {
        let window = window.downgrade();
        click.connect_pressed(move |gesture, n_press, x, y| {
            let Some(window) = window.upgrade() else {
                return;
            };
            if n_press == 2 {
                window.close();
                return;
            }
            let toplevel = window.surface().and_downcast::<gdk::Toplevel>();
            if let (Some(toplevel), Some(device)) = (toplevel, gesture.current_event_device()) {
                toplevel.begin_move(
                    &device,
                    gesture.current_button() as i32,
                    x,
                    y,
                    gesture.current_event_time(),
                );
            }
        });
    }
    window.add_controller(click);

    // Right-click menu.
    let menu = gio::Menu::new();
    menu.append(Some(&tr("Copy")), Some("pin.copy"));
    menu.append(Some(&tr("Actual Size")), Some("pin.actual-size"));
    menu.append(Some(&tr("Close")), Some("pin.close"));
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_parent(&picture);
    popover.set_has_arrow(false);
    let right = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    {
        let popover = popover.downgrade();
        right.connect_pressed(move |_, _, x, y| {
            if let Some(popover) = popover.upgrade() {
                popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
            }
        });
    }
    window.add_controller(right);
    // The window's destroy comes too late: GTK warns about a picture
    // finalised with a child left.
    picture.connect_destroy(move |_| popover.unparent());

    // Scroll to zoom.
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    {
        let zoom = Rc::clone(&zoom);
        let set_zoom = Rc::clone(&set_zoom);
        scroll.connect_scroll(move |_, _, dy| {
            set_zoom(zoom.get() * ZOOM_STEP.powf(-dy));
            glib::Propagation::Stop
        });
    }
    window.add_controller(scroll);

    // Keys.
    let keys = gtk::EventControllerKey::new();
    {
        let window = window.downgrade();
        let zoom = Rc::clone(&zoom);
        let set_zoom = Rc::clone(&set_zoom);
        keys.connect_key_pressed(move |_, keyval, _, state| {
            let Some(window) = window.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            match keyval {
                gdk::Key::Escape => window.close(),
                gdk::Key::c | gdk::Key::C if ctrl => {
                    let _ = window.activate_action("pin.copy", None);
                }
                gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => {
                    set_zoom(zoom.get() * ZOOM_STEP)
                }
                gdk::Key::minus | gdk::Key::KP_Subtract => set_zoom(zoom.get() / ZOOM_STEP),
                gdk::Key::_0 | gdk::Key::KP_0 => set_zoom(1.0),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
    }
    window.add_controller(keys);

    {
        // "Actual Size" resets the zoom.
        let set_zoom = Rc::clone(&set_zoom);
        let actual = gio::SimpleAction::new("actual-size", None);
        actual.connect_activate(move |_, _| set_zoom(1.0));
        actions.add_action(&actual);
    }

    window.present();
    windows::keep_above(&window);
}

/// The `pin.copy` and `pin.close` actions.
fn install_actions(
    app: &adw::Application,
    window: &gtk::Window,
    texture: &gdk::Texture,
) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();
    let copy = gio::SimpleAction::new("copy", None);
    {
        let app = app.clone();
        let texture = texture.clone();
        copy.connect_activate(move |_, _| clipboard::copy(&app, &texture));
    }
    let close = gio::SimpleAction::new("close", None);
    {
        let window = window.downgrade();
        close.connect_activate(move |_, _| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        });
    }
    group.add_action(&copy);
    group.add_action(&close);
    window.insert_action_group("pin", Some(&group));
    group
}

/// The window size (logical pixels) for an image of `width`×`height`
/// physical pixels: its real size on screen, shrunk to fit the screen.
fn start_size(width: u32, height: u32) -> (i32, i32) {
    let monitor = gdk::Display::default().and_then(|d| {
        d.monitors()
            .iter::<gdk::Monitor>()
            .filter_map(Result::ok)
            .next()
    });
    let (scale, screen) = monitor.map_or((1.0, (1920.0, 1080.0)), |m| {
        let g = m.geometry();
        (m.scale(), (f64::from(g.width()), f64::from(g.height())))
    });
    fit(width, height, scale, screen)
}

fn fit(width: u32, height: u32, scale: f64, screen: (f64, f64)) -> (i32, i32) {
    let (w, h) = (f64::from(width) / scale, f64::from(height) / scale);
    let shrink = (screen.0 * MAX_SHARE / w)
        .min(screen.1 * MAX_SHARE / h)
        .min(1.0);
    (
        (w * shrink).round().max(1.0) as i32,
        (h * shrink).round().max(1.0) as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_size_is_logical_and_fits_the_screen() {
        assert_eq!(fit(400, 200, 2.0, (1920.0, 1080.0)), (200, 100));
        // 3000×1000 on a 1920×1080 screen: 80 % of the width.
        assert_eq!(fit(3000, 1000, 1.0, (1920.0, 1080.0)), (1536, 512));
    }
}
