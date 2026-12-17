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

/// Capture delay in seconds (the schema limits it to 0–60).
pub fn capture_delay(settings: &gio::Settings) -> u32 {
    settings.int(CAPTURE_DELAY).clamp(0, 60) as u32
}
