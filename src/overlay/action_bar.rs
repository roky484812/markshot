//! The floating bar next to the selection: Capture, Copy, Extract Text, Pin
//! and Cancel.

use crate::i18n::tr;
use std::rc::Rc;

use adw::prelude::*;

use super::Action;

/// What a bar button asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarAction {
    Accept(Action),
    Cancel,
}

/// Build the bar. The `default` action's button is highlighted. Extract Text
/// is only offered when `ocr` (tesseract is installed).
pub fn build(default: Action, ocr: bool, on_action: impl Fn(BarAction) + 'static) -> gtk::Box {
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
        if action == BarAction::Accept(default) {
            button.remove_css_class("flat");
            button.add_css_class("suggested-action");
        }
        button
    };

    button(
        "camera-photo-symbolic",
        Some(tr("Capture").as_str()),
        &if default == Action::Capture {
            tr("Capture the selection (Enter)")
        } else {
            tr("Capture the selection")
        },
        BarAction::Accept(Action::Capture),
    );
    button(
        "edit-copy-symbolic",
        Some(tr("Copy").as_str()),
        tr("Copy to the clipboard without saving (Ctrl+C)").as_str(),
        BarAction::Accept(Action::Copy),
    );
    if ocr {
        button(
            "markshot-text-recognition-symbolic",
            (default == Action::Text)
                .then(|| tr("Copy Text"))
                .as_deref(),
            tr("Copy the text in the selection (Ctrl+T)").as_str(),
            BarAction::Accept(Action::Text),
        );
    }
    button(
        "view-pin-symbolic",
        None,
        tr("Pin to the screen (Ctrl+P)").as_str(),
        BarAction::Accept(Action::Pin),
    );
    button(
        "window-close-symbolic",
        None,
        tr("Cancel (Esc)").as_str(),
        BarAction::Cancel,
    );
    bar
}
