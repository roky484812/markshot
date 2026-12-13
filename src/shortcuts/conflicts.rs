//! Finding other users of a shortcut, for the warning in Preferences.

use gtk::gio;
use gtk::prelude::*;

use super::ACTIONS;
use super::accel::Accel;

/// GNOME schemas whose keys are shortcuts.
const SCHEMAS: [(&str, &str); 5] = [
    ("org.gnome.shell.keybindings", "GNOME Shell"),
    ("org.gnome.desktop.wm.keybindings", "Windows"),
    ("org.gnome.mutter.keybindings", "Windows"),
    ("org.gnome.mutter.wayland.keybindings", "Windows"),
    ("org.gnome.settings-daemon.plugins.media-keys", "GNOME"),
];
const MEDIA_KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const CUSTOM: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";

/// Everything else that uses `accel`, described for the user
/// ("GNOME Shell: Take a screenshot"). `own_key` is the setting being edited.
pub fn find(accel: &str, settings: &gio::Settings, own_key: &str) -> Vec<String> {
    let Some(wanted) = Accel::parse(accel) else {
        return Vec::new();
    };
    let same = |text: &str| Accel::parse(text).is_some_and(|a| a.same_keys(&wanted));
    let mut found = Vec::new();

    for action in ACTIONS.iter().filter(|a| a.key != own_key) {
        if same(settings.string(action.key).as_str()) {
            found.push(format!("MarkShot: {}", crate::i18n::tr(action.label)));
        }
    }

    let Some(source) = gio::SettingsSchemaSource::default() else {
        return found;
    };
    for (id, owner) in SCHEMAS {
        let Some(schema) = source.lookup(id, true) else {
            continue;
        };
        let values = gio::Settings::new(id);
        for key in schema.list_keys() {
            if id == MEDIA_KEYS && key == "custom-keybindings" {
                continue;
            }
            let value = values.value(&key);
            let accels: Vec<String> = match value.str() {
                Some(single) => vec![single.to_owned()],
                None => value.get::<Vec<String>>().unwrap_or_default(),
            };
            if accels.iter().any(|a| same(a)) {
                let summary = schema
                    .key(&key)
                    .summary()
                    .map_or_else(|| key.to_string(), |s| s.to_string());
                found.push(format!("{owner}: {summary}"));
            }
        }
    }

    // The user's own custom shortcuts (MarkShot's are covered above).
    if source.lookup(CUSTOM, true).is_some() && source.lookup(MEDIA_KEYS, true).is_some() {
        let media = gio::Settings::new(MEDIA_KEYS);
        for path in media.strv("custom-keybindings") {
            if path.contains("/markshot-") {
                continue;
            }
            let entry = gio::Settings::with_path(CUSTOM, &path);
            if same(entry.string("binding").as_str()) {
                found.push(crate::i18n::fill(
                    &crate::i18n::tr("Custom shortcut: {}"),
                    &[&entry.string("name")],
                ));
            }
        }
    }
    found
}
