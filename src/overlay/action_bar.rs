//! The floating bar next to the selection: Capture, Copy, Cancel.

use std::rc::Rc;

use adw::prelude::*;

/// What a bar button asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarAction {
    Capture,
    Copy,
    Cancel,
}

/// Build the bar. In copy mode (`--copy-region`) Copy is the highlighted default.
pub fn build(copy_mode: bool, on_action: impl Fn(BarAction) + 'static) -> gtk::Box {
    let on_action = Rc::new(on_action);
    let bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(4)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .css_classes(["markshot-action-bar"])
        .visible(false)
        .build();

    let button = |icon: &str, label: Option<&str>, tooltip: &str, action: BarAction| {
        let button = gtk::Button::builder()
            .tooltip_text(tooltip)
            .focusable(false)
            .focus_on_click(false)
            .css_classes(["flat"])
            .build();
        match label {
            Some(label) => button.set_child(Some(
                &adw::ButtonContent::builder()
                    .icon_name(icon)
                    .label(label)
                    .build(),
            )),
            None => button.set_icon_name(icon),
        }
        let on_action = Rc::clone(&on_action);
        button.connect_clicked(move |_| on_action(action));
        bar.append(&button);
        button
    };

    let capture = button(
        "camera-photo-symbolic",
        Some("Capture"),
        if copy_mode {
            "Capture the selection"
        } else {
            "Capture the selection (Enter)"
        },
        BarAction::Capture,
    );
    let copy = button(
        "edit-copy-symbolic",
        Some("Copy"),
        "Copy to the clipboard without saving (Ctrl+C)",
        BarAction::Copy,
    );
    button(
        "window-close-symbolic",
        None,
        "Cancel (Esc)",
        BarAction::Cancel,
    );

    let default = if copy_mode { copy } else { capture };
    default.remove_css_class("flat");
    default.add_css_class("suggested-action");
    bar
}
