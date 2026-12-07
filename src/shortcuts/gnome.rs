//! GNOME custom keybindings (Settings → Keyboard → Custom Shortcuts).
//!
//! Each MarkShot shortcut is a relocatable
//! `org.gnome.settings-daemon.plugins.media-keys.custom-keybinding` at
//! `…/custom-keybindings/markshot-<id>/`, listed in the media-keys
//! `custom-keybindings` key. Entries that aren't MarkShot's are never touched.

use gtk::prelude::*;
use gtk::{gio, glib};

use super::{Binding, command_line};

const MEDIA_KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const CUSTOM: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
const LIST_KEY: &str = "custom-keybindings";
const BASE: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/";
const PREFIX: &str = "markshot-";

/// Whether GNOME Settings Daemon's schemas are installed.
pub fn available() -> bool {
    let Some(source) = gio::SettingsSchemaSource::default() else {
        return false;
    };
    source.lookup(MEDIA_KEYS, true).is_some() && source.lookup(CUSTOM, true).is_some()
}

fn path(id: &str) -> String {
    format!("{BASE}{PREFIX}{id}/")
}

fn is_ours(path: &str) -> bool {
    path.strip_prefix(BASE)
        .is_some_and(|rest| rest.starts_with(PREFIX))
}

/// Make MarkShot's custom keybindings exactly `bindings`.
pub fn apply(bindings: &[Binding]) -> Result<(), glib::BoolError> {
    let media = gio::Settings::new(MEDIA_KEYS);
    let current: Vec<String> = media.strv(LIST_KEY).iter().map(|p| p.to_string()).collect();
    let wanted: Vec<String> = bindings.iter().map(|b| path(&b.id)).collect();

    for (binding, path) in bindings.iter().zip(&wanted) {
        let entry = gio::Settings::with_path(CUSTOM, path);
        set_if_changed(&entry, "name", &binding.name)?;
        set_if_changed(&entry, "command", &command_line(&binding.args))?;
        set_if_changed(&entry, "binding", &binding.accel)?;
    }
    for stale in current.iter().filter(|p| is_ours(p) && !wanted.contains(p)) {
        let entry = gio::Settings::with_path(CUSTOM, stale);
        for key in ["name", "command", "binding"] {
            entry.reset(key);
        }
    }

    let merged = merge_paths(&current, &wanted);
    if merged != current {
        let merged: Vec<&str> = merged.iter().map(String::as_str).collect();
        media.set_strv(LIST_KEY, merged)?;
    }
    Ok(())
}

fn set_if_changed(entry: &gio::Settings, key: &str, value: &str) -> Result<(), glib::BoolError> {
    if entry.string(key) != value {
        entry.set_string(key, value)?;
    }
    Ok(())
}

/// The new `custom-keybindings` list: everyone else's entries unchanged and
/// in order, MarkShot's limited to `wanted` (existing ones keep their place,
/// new ones go at the end).
fn merge_paths(current: &[String], wanted: &[String]) -> Vec<String> {
    let mut merged: Vec<String> = current
        .iter()
        .filter(|p| !is_ours(p) || wanted.contains(p))
        .cloned()
        .collect();
    for path in wanted {
        if !merged.contains(path) {
            merged.push(path.clone());
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn paths_are_markshot_entries() {
        assert_eq!(
            path("launcher"),
            "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/markshot-launcher/"
        );
        assert!(is_ours(&path("launcher")));
        assert!(!is_ours(
            "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/custom0/"
        ));
        assert!(!is_ours("/somewhere/else/markshot-launcher/"));
    }

    #[test]
    fn merging_keeps_other_entries_and_their_order() {
        let mine = path("launcher");
        let old_mine = path("region");
        let custom0 = format!("{BASE}custom0/");
        let custom1 = format!("{BASE}custom1/");
        let current = vec![
            custom0.clone(),
            old_mine.clone(),
            mine.clone(),
            custom1.clone(),
        ];
        let merged = merge_paths(&current, std::slice::from_ref(&mine));
        assert_eq!(merged, vec![custom0.clone(), mine.clone(), custom1.clone()]);

        let added = merge_paths(&paths(&[&custom0]), &[mine.clone(), old_mine.clone()]);
        assert_eq!(added, vec![custom0.clone(), mine, old_mine]);

        // Removing everything leaves only the user's entries.
        assert_eq!(merge_paths(&current, &[]), vec![custom0, custom1]);
    }
}
