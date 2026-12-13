//! The delay countdown: a small window with the seconds left and a Cancel
//! button. It is deliberately small (not a full-screen overlay) so the desktop
//! stays usable during the delay: open the menu or tooltip you want to capture.

use crate::i18n::tr;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;

/// How long to wait after closing the window before the screenshot, so the
/// compositor's close animation is over and the window isn't in the shot.
const CLOSE_SETTLE: Duration = Duration::from_millis(450);
const TICK: Duration = Duration::from_millis(100);

/// Count down `seconds`. Returns `false` if the user cancelled.
pub async fn run(app: &adw::Application, seconds: u32) -> bool {
    if seconds == 0 {
        return true;
    }
    let cancelled = Rc::new(Cell::new(false));

    let number = gtk::Label::builder()
        .css_classes(["markshot-countdown-number"])
        .build();
    let caption = gtk::Label::builder()
        .label(tr("Capturing in"))
        .css_classes(["dim-label"])
        .build();
    let cancel = gtk::Button::builder()
        .label(tr("Cancel"))
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(30)
        .margin_end(30)
        .build();
    content.append(&caption);
    content.append(&number);
    content.append(&cancel);

    let window = gtk::Window::builder()
        .application(app)
        .title(tr("MarkShot: Delay"))
        .decorated(false)
        .resizable(false)
        // Keep GTK's default "background" class: replacing it leaves the
        // window see-through.
        .css_classes(["background", "markshot-countdown"])
        .child(&content)
        .build();

    {
        let cancelled = Rc::clone(&cancelled);
        cancel.connect_clicked(move |_| cancelled.set(true));
    }
    let keys = gtk::EventControllerKey::new();
    {
        let cancelled = Rc::clone(&cancelled);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                cancelled.set(true);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
    }
    window.add_controller(keys);
    {
        let cancelled = Rc::clone(&cancelled);
        window.connect_close_request(move |_| {
            cancelled.set(true);
            glib::Propagation::Stop
        });
    }

    let end = Instant::now() + Duration::from_secs(u64::from(seconds));
    number.set_text(&seconds.to_string());
    window.present();

    while !cancelled.get() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        number.set_text(&remaining_label(left));
        glib::timeout_future(TICK.min(left)).await;
    }

    window.destroy();
    if cancelled.get() {
        return false;
    }
    glib::timeout_future(CLOSE_SETTLE).await;
    true
}

/// Whole seconds left, rounded up (shows "3, 2, 1", never "0").
fn remaining_label(left: Duration) -> String {
    left.as_millis().div_ceil(1000).max(1).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_whole_seconds_rounding_up() {
        assert_eq!(remaining_label(Duration::from_millis(3000)), "3");
        assert_eq!(remaining_label(Duration::from_millis(2999)), "3");
        assert_eq!(remaining_label(Duration::from_millis(2001)), "3");
        assert_eq!(remaining_label(Duration::from_millis(2000)), "2");
        assert_eq!(remaining_label(Duration::from_millis(1)), "1");
    }
}
