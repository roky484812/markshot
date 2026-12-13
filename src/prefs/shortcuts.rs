//! The Shortcuts page: a recorder row per action, conflict warnings, reset,
//! and the Print key takeover.

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::i18n::{fill, tr};
use crate::settings::{SHORTCUTS_ENABLED, TAKEOVER_PRINT_KEY};
use crate::shortcuts::{self, ACTIONS, Action, Backend, accel::Accel, conflicts};

pub fn page(settings: &gio::Settings) -> adw::PreferencesPage {
    let backend = shortcuts::backend();
    let description = match backend {
        Backend::Gnome => {
            "They also appear in Settings → Keyboard → Custom Shortcuts. \
             Click a shortcut to change it."
        }
        Backend::Portal => {
            "Your desktop may ask you to confirm them and lets you change them in \
             its own settings. Click a shortcut to change MarkShot's suggestion."
        }
    };
    let group = adw::PreferencesGroup::builder()
        .title(tr("Keyboard Shortcuts"))
        .description(description)
        .build();

    let reset_all = gtk::Button::builder()
        .label(tr("Reset All"))
        .tooltip_text(tr("Use MarkShot's default shortcuts"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    {
        let settings = settings.clone();
        reset_all.connect_clicked(move |_| {
            for action in &ACTIONS {
                settings.reset(action.key);
            }
        });
    }
    group.set_header_suffix(Some(&reset_all));

    let enabled = adw::SwitchRow::builder()
        .title(tr("Enable Shortcuts"))
        .subtitle(tr("Register MarkShot's shortcuts with the desktop"))
        .build();
    settings.bind(SHORTCUTS_ENABLED, &enabled, "active").build();
    group.add(&enabled);

    for action in &ACTIONS {
        let row = shortcut_row(settings, action);
        settings
            .bind(SHORTCUTS_ENABLED, &row, "sensitive")
            .get_only()
            .build();
        group.add(&row);
    }

    let page = adw::PreferencesPage::builder()
        .title(tr("Shortcuts"))
        .icon_name("preferences-desktop-keyboard-shortcuts-symbolic")
        .build();
    page.add(&group);
    if shortcuts::takeover_available() {
        page.add(&print_key_group(settings));
    }
    page
}

fn print_key_group(settings: &gio::Settings) -> adw::PreferencesGroup {
    let row = adw::SwitchRow::builder()
        .title(tr("Use the Print Key"))
        .subtitle(
            "Print opens the MarkShot launcher, Shift+Print captures all screens and \
             Alt+Print the active window. \
             GNOME's own screenshot keys come back when this is switched off.",
        )
        .build();
    settings.bind(TAKEOVER_PRINT_KEY, &row, "active").build();
    settings
        .bind(SHORTCUTS_ENABLED, &row, "sensitive")
        .get_only()
        .build();
    let group = adw::PreferencesGroup::builder()
        .title(tr("Print Key"))
        .build();
    group.add(&row);
    group
}

/// A row showing one action's shortcut; clicking it records a new one.
fn shortcut_row(settings: &gio::Settings, action: &'static Action) -> adw::ActionRow {
    let label = gtk::ShortcutLabel::builder()
        .disabled_text(tr("Disabled"))
        .valign(gtk::Align::Center)
        .build();
    let reset = gtk::Button::builder()
        .icon_name("edit-undo-symbolic")
        .tooltip_text(tr("Use the default shortcut"))
        .valign(gtk::Align::Center)
        .css_classes(["flat", "circular"])
        .build();
    let row = adw::ActionRow::builder()
        .title(tr(action.label))
        .activatable(true)
        .build();
    row.add_suffix(&label);
    row.add_suffix(&reset);

    let update = {
        let settings = settings.clone();
        let row = row.clone();
        let label = label.clone();
        let reset = reset.clone();
        move || {
            let accel = settings.string(action.key);
            label.set_accelerator(&accel);
            reset.set_visible(settings.user_value(action.key).is_some());
            let others = conflicts::find(&accel, &settings, action.key);
            row.set_subtitle(&if others.is_empty() {
                String::new()
            } else {
                glib::markup_escape_text(&fill(&tr("⚠ Also used by {}"), &[&others.join(", ")]))
                    .to_string()
            });
        }
    };
    update();
    // Any shortcut change can add or clear a conflict on this row.
    let handler = settings.connect_changed(None, move |_, key| {
        if ACTIONS.iter().any(|a| a.key == key) {
            update();
        }
    });
    {
        // The settings object outlives the window.
        let settings = settings.clone();
        let handler = std::cell::Cell::new(Some(handler));
        row.connect_destroy(move |_| {
            if let Some(handler) = handler.take() {
                settings.disconnect(handler);
            }
        });
    }

    {
        let settings = settings.clone();
        reset.connect_clicked(move |_| settings.reset(action.key));
    }
    {
        let settings = settings.clone();
        row.connect_activated(move |row| record(row.upcast_ref(), &settings, action));
    }
    row
}

/// Ask for a new shortcut for `action`.
fn record(parent: &gtk::Widget, settings: &gio::Settings, action: &'static Action) {
    let hint = tr("Press the new keys. Esc cancels, Backspace turns it off.");
    let dialog = adw::AlertDialog::builder()
        .heading(fill(&tr("Shortcut for “{}”"), &[&tr(action.label)]))
        .body(hint.as_str())
        .build();
    dialog.add_response("cancel", tr("Cancel").as_str());
    dialog.set_close_response("cancel");

    // MarkShot's own shortcuts would run instead of being recorded: pause
    // them meanwhile. (Not the compositor's shortcut inhibitor: GNOME asks
    // the user to allow that.)
    let suspend = |widget: &gtk::Widget, on: bool| {
        let _ = widget.activate_action("app.suspend-shortcuts", Some(&on.to_variant()));
    };
    suspend(parent, true);
    {
        let parent = parent.clone();
        dialog.connect_closed(move |_| suspend(&parent, false));
    }

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let dialog = dialog.clone();
        let settings = settings.clone();
        keys.connect_key_pressed(move |_, keyval, _, state| {
            let mods = state & gtk::accelerator_get_default_mod_mask();
            if is_modifier(keyval) {
                return glib::Propagation::Stop;
            }
            if mods.is_empty() && keyval == gdk::Key::Escape {
                dialog.close();
                return glib::Propagation::Stop;
            }
            if mods.is_empty() && keyval == gdk::Key::BackSpace {
                let _ = settings.set_string(action.key, "");
                dialog.close();
                return glib::Propagation::Stop;
            }
            let accel = gtk::accelerator_name(keyval.to_lower(), mods).to_string();
            match Accel::parse(&accel) {
                Some(parsed) if !parsed.blocks_typing() => {
                    let _ = settings.set_string(action.key, &accel);
                    dialog.close();
                }
                _ => dialog.set_body(&format!(
                    "{}\n\n{hint}",
                    tr("Add Ctrl, Alt or Super to that key, so it doesn't get in the way of typing.")
                )),
            }
            glib::Propagation::Stop
        });
    }
    dialog.add_controller(keys);
    dialog.present(Some(parent));
}

fn is_modifier(key: gdk::Key) -> bool {
    matches!(
        key,
        gdk::Key::Shift_L
            | gdk::Key::Shift_R
            | gdk::Key::Control_L
            | gdk::Key::Control_R
            | gdk::Key::Alt_L
            | gdk::Key::Alt_R
            | gdk::Key::Super_L
            | gdk::Key::Super_R
            | gdk::Key::Meta_L
            | gdk::Key::Meta_R
            | gdk::Key::Hyper_L
            | gdk::Key::Hyper_R
            | gdk::Key::ISO_Level3_Shift
            | gdk::Key::Caps_Lock
            | gdk::Key::Num_Lock
    )
}
