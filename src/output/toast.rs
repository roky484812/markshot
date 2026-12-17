//! An invisible, focused window shown for a moment after a capture.
//!
//! It is a transparent fullscreen window with nothing in it, closed as soon as
//! its job is done; results are reported as desktop notifications. Being a
//! real, focused window matters on Wayland:
//! - GNOME only lets a focused client set the clipboard;
//! - the compositor opens it on the monitor with the pointer, which tells us
//!   which screen "Current Screen" means (apps can't read the pointer position);
//! - the pointer event it gets when it appears says where the pointer is, for
//!   "Include pointer".

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, glib};

pub struct Toast {
    window: gtk::Window,
    /// First pointer position seen over the toast (window coordinates).
    pointer: Rc<Cell<Option<(f64, f64)>>>,
}

impl Toast {
    pub fn show(app: &adw::Application) -> Self {
        let window = gtk::Window::builder()
            .application(app)
            .title("MarkShot")
            .decorated(false)
            // Not `resizable(false)`: GTK then keeps the window at the pill's
            // size, a small centred window instead of one covering the screen
            // (so it also misses the pointer unless that is at the centre).
            .css_classes(["markshot-toast"])
            .build();

        // Any click or key dismisses it early.
        let click = gtk::GestureClick::new();
        click.connect_pressed(glib::clone!(
            #[weak]
            window,
            move |_, _, _, _| window.close()
        ));
        window.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            window,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, _, _| {
                window.close();
                glib::Propagation::Stop
            }
        ));
        window.add_controller(keys);

        let pointer = Rc::new(Cell::new(None));
        let motion = gtk::EventControllerMotion::new();
        {
            let pointer = Rc::clone(&pointer);
            motion.connect_enter(move |_, x, y| {
                if pointer.get().is_none() {
                    pointer.set(Some((x, y)));
                }
            });
        }
        {
            let pointer = Rc::clone(&pointer);
            motion.connect_motion(move |_, x, y| {
                if pointer.get().is_none() {
                    pointer.set(Some((x, y)));
                }
            });
        }
        window.add_controller(motion);

        window.fullscreen();
        window.present();
        Self { window, pointer }
    }

    /// The monitor the toast was opened on (the one with the pointer).
    pub async fn monitor(&self) -> Option<gdk::Monitor> {
        let deadline = Instant::now() + Duration::from_millis(1500);
        loop {
            if let Some(surface) = self.window.surface()
                && self.window.is_mapped()
                && let Some(monitor) = WidgetExt::display(&self.window).monitor_at_surface(&surface)
            {
                return Some(monitor);
            }
            if Instant::now() > deadline {
                return None;
            }
            glib::timeout_future(Duration::from_millis(16)).await;
        }
    }

    /// Where the pointer is, in global logical coordinates, if the toast gets a
    /// pointer event soon after appearing (it does when it opens under the pointer).
    pub async fn pointer(&self) -> Option<(f64, f64)> {
        let monitor = self.monitor().await?;
        let deadline = Instant::now() + Duration::from_millis(600);
        loop {
            if let Some((x, y)) = self.pointer.get() {
                let origin = monitor.geometry();
                return Some((x + f64::from(origin.x()), y + f64::from(origin.y())));
            }
            if Instant::now() > deadline {
                return None;
            }
            glib::timeout_future(Duration::from_millis(16)).await;
        }
    }

    /// Wait until the toast has keyboard focus (needed to set the clipboard).
    pub async fn wait_until_active(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while !self.window.is_active() {
            if Instant::now() > deadline {
                return false;
            }
            glib::timeout_future(Duration::from_millis(16)).await;
        }
        true
    }

    /// Close the window now.
    pub fn close(self) {
        self.window.close();
    }
}
