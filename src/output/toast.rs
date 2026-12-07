//! A short on-screen message ("Copied to clipboard", "Screenshot saved").
//!
//! The toast is a transparent fullscreen window with a pill at the bottom.
//! Being a real, focused window matters on Wayland:
//! - GNOME only lets a focused client set the clipboard;
//! - the compositor opens it on the monitor with the pointer, which tells us
//!   which screen "Current Screen" means (apps can't read the pointer position).

use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, glib};

pub struct Toast {
    window: gtk::Window,
    icon: gtk::Image,
    label: gtk::Label,
}

impl Toast {
    pub fn show(app: &adw::Application) -> Self {
        let icon = gtk::Image::from_icon_name("camera-photo-symbolic");
        let label = gtk::Label::new(Some("Capturing…"));
        let pill = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .css_classes(["markshot-toast-pill"])
            .build();
        pill.append(&icon);
        pill.append(&label);

        let window = gtk::Window::builder()
            .application(app)
            .title("MarkShot")
            .decorated(false)
            // Not `resizable(false)`: GTK then keeps the window at the pill's
            // size, a small centred window instead of one covering the screen
            // (so it also misses the pointer unless that is at the centre).
            .css_classes(["markshot-toast"])
            .child(&pill)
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

        window.fullscreen();
        window.present();
        Self {
            window,
            icon,
            label,
        }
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

    pub fn set_message(&self, icon_name: &str, text: &str) {
        self.icon.set_icon_name(Some(icon_name));
        self.label.set_text(text);
    }

    /// Close the toast after `duration`.
    pub fn close_after(self, duration: Duration) {
        let window = self.window;
        glib::timeout_add_local_once(duration, move || window.close());
    }
}
