//! GSettings access. Keys are defined in `data/io.github.roky.MarkShot.gschema.xml`.

use gtk::gio;
use gtk::prelude::*;

use crate::APP_ID;

pub const SHOW_TRAY_ICON: &str = "show-tray-icon";
pub const START_ON_LOGIN: &str = "start-on-login";
pub const RUN_IN_BACKGROUND: &str = "run-in-background";
pub const CAPTURE_DELAY: &str = "capture-delay";
pub const INCLUDE_POINTER: &str = "include-pointer";
pub const AUTO_SAVE: &str = "auto-save";
pub const SAVE_DIRECTORY: &str = "save-directory";
pub const FILENAME_TEMPLATE: &str = "filename-template";
pub const IMAGE_FORMAT: &str = "image-format";
pub const JPEG_QUALITY: &str = "jpeg-quality";
pub const RECENT_CAPTURES: &str = "recent-captures";
pub const OCR_LANGUAGES: &str = "ocr-languages";
pub const AFTER_SAVE_COMMAND: &str = "after-save-command";
pub const COPY_TO_CLIPBOARD: &str = "copy-to-clipboard";
pub const SHOW_NOTIFICATION: &str = "show-notification";
pub const SHOW_MAGNIFIER: &str = "show-magnifier";
pub const REMEMBER_LAST_REGION: &str = "remember-last-region";
pub const LAST_REGION: &str = "last-region";
pub const MARKER_COLOR: &str = "marker-color";
pub const MARKER_WIDTH: &str = "marker-width";
pub const LAUNCHER_MODE: &str = "launcher-mode";
pub const SHORTCUTS_ENABLED: &str = "shortcuts-enabled";
pub const SHORTCUT_LAUNCHER: &str = "shortcut-launcher";
pub const SHORTCUT_REGION: &str = "shortcut-region";
pub const SHORTCUT_SCREEN: &str = "shortcut-screen";
pub const SHORTCUT_COPY_REGION: &str = "shortcut-copy-region";
pub const SHORTCUT_COPY_SCREEN: &str = "shortcut-copy-screen";
pub const SHORTCUT_ACTIVE_WINDOW: &str = "shortcut-active-window";
pub const TAKEOVER_PRINT_KEY: &str = "takeover-print-key";
pub const GNOME_KEYS_BACKUP: &str = "gnome-keys-backup";

/// Whether the MarkShot schema is installed (or found via `GSETTINGS_SCHEMA_DIR`).
///
/// `gio::Settings::new` aborts the process when the schema is missing, so check first.
pub fn schema_installed() -> bool {
    gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup(APP_ID, true))
        .is_some()
}

pub fn new() -> gio::Settings {
    gio::Settings::new(APP_ID)
}

/// How many recent captures the tray lists.
pub const RECENT_LIMIT: usize = 5;

/// The recently saved files, newest first.
pub fn recent_captures(settings: &gio::Settings) -> Vec<std::path::PathBuf> {
    settings
        .strv(RECENT_CAPTURES)
        .iter()
        .map(|p| std::path::PathBuf::from(p.as_str()))
        .collect()
}

/// Remember `path` as the newest capture.
pub fn add_recent_capture(settings: &gio::Settings, path: &std::path::Path) {
    let current: Vec<String> = settings
        .strv(RECENT_CAPTURES)
        .iter()
        .map(|p| p.to_string())
        .collect();
    let list = push_recent(current, &path.to_string_lossy(), RECENT_LIMIT);
    let list: Vec<&str> = list.iter().map(String::as_str).collect();
    if let Err(err) = settings.set_strv(RECENT_CAPTURES, list) {
        eprintln!("markshot: could not remember the capture: {err}");
    }
}

/// `list` with `item` moved or added to the front, at most `limit` long.
fn push_recent(mut list: Vec<String>, item: &str, limit: usize) -> Vec<String> {
    list.retain(|p| p != item);
    list.insert(0, item.to_owned());
    list.truncate(limit);
    list
}

/// Capture delay in seconds (the schema limits it to 0–60).
pub fn capture_delay(settings: &gio::Settings) -> u32 {
    settings.int(CAPTURE_DELAY).clamp(0, 60) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_list_is_newest_first_and_bounded() {
        let mut list = Vec::new();
        for name in ["a", "b", "c", "d", "e", "f"] {
            list = push_recent(list, name, 5);
        }
        assert_eq!(list, ["f", "e", "d", "c", "b"]);
        // An existing entry moves to the front instead of repeating.
        list = push_recent(list, "c", 5);
        assert_eq!(list, ["c", "f", "e", "d", "b"]);
    }
}
