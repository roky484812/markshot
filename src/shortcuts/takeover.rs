//! The Print key takeover (GNOME): Print opens MarkShot's launcher,
//! Shift+Print captures all screens and Alt+Print the active window, instead
//! of GNOME's screenshot UI.
//!
//! GNOME Shell's own keys are saved in `gnome-keys-backup`, cleared while the
//! takeover is on, and put back when it is switched off (or on
//! `--reset-shortcuts`). Keys added in later versions (Alt+Print) are
//! saved the first time the takeover runs with them.

use std::collections::HashMap;

use gtk::gio;
use gtk::prelude::*;

use crate::settings::GNOME_KEYS_BACKUP;

const SHELL_KEYS: &str = "org.gnome.shell.keybindings";
/// GNOME Shell keys that use Print, Shift+Print and Alt+Print.
const KEYS: [&str; 3] = ["show-screenshot-ui", "screenshot", "screenshot-window"];

pub fn available() -> bool {
    gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup(SHELL_KEYS, true))
        .is_some_and(|schema| KEYS.iter().all(|key| schema.has_key(key)))
}

type Backup = HashMap<String, Vec<String>>;

fn backup(settings: &gio::Settings) -> Backup {
    settings.value(GNOME_KEYS_BACKUP).get().unwrap_or_default()
}

/// Save GNOME's keys (once) and switch them off.
pub fn enable(settings: &gio::Settings) {
    if !available() {
        return;
    }
    let shell = gio::Settings::new(SHELL_KEYS);
    let mut saved = backup(settings);
    let mut changed = false;
    for key in KEYS {
        let current: Vec<String> = shell.strv(key).iter().map(|s| s.to_string()).collect();
        // The first backup is the user's real setting; keep it.
        if !saved.contains_key(key) {
            saved.insert(key.to_owned(), current.clone());
            changed = true;
        }
        if !current.is_empty()
            && let Err(err) = shell.set_strv(key, [] as [&str; 0])
        {
            eprintln!("markshot: could not switch off GNOME's {key} shortcut: {err}");
        }
    }
    if changed && let Err(err) = settings.set_value(GNOME_KEYS_BACKUP, &saved.to_variant()) {
        eprintln!("markshot: could not save GNOME's screenshot keys: {err}");
    }
}

/// Put GNOME's keys back, unless the user has set them to something since.
pub fn disable(settings: &gio::Settings) {
    let saved = backup(settings);
    if saved.is_empty() || !available() {
        return;
    }
    let shell = gio::Settings::new(SHELL_KEYS);
    for (key, value) in restore_plan(&saved, |key| shell.strv(key).is_empty()) {
        let value: Vec<&str> = value.iter().map(String::as_str).collect();
        if let Err(err) = shell.set_strv(key, value) {
            eprintln!("markshot: could not restore GNOME's {key} shortcut: {err}");
            return; // keep the backup for next time
        }
    }
    settings.reset(GNOME_KEYS_BACKUP);
}

/// Which saved keys to write back: only MarkShot's keys, and only those
/// still switched off (`is_cleared`).
fn restore_plan(
    saved: &Backup,
    is_cleared: impl Fn(&str) -> bool,
) -> Vec<(&'static str, &Vec<String>)> {
    KEYS.into_iter()
        .filter_map(|key| saved.get(key).map(|value| (key, value)))
        .filter(|(key, _)| is_cleared(key))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_only_keys_still_cleared() {
        let mut saved = Backup::new();
        saved.insert("show-screenshot-ui".into(), vec!["Print".into()]);
        saved.insert("screenshot".into(), vec!["<Shift>Print".into()]);
        saved.insert("unrelated".into(), vec!["x".into()]);

        let plan = restore_plan(&saved, |key| key != "screenshot");
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].0, "show-screenshot-ui");
        assert_eq!(plan[0].1, &vec!["Print".to_owned()]);

        assert_eq!(restore_plan(&saved, |_| true).len(), 2);
        assert!(restore_plan(&Backup::new(), |_| true).is_empty());
    }
}
