//! Where captures go: disk, clipboard, notifications.

pub mod clipboard;
pub mod command;
pub mod filename;
pub mod notify;
pub mod ocr;
pub mod pin;
pub mod save;
pub mod toast;

use std::path::PathBuf;

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;

use crate::settings::SAVE_DIRECTORY;

/// Default screenshot folder: `~/Pictures/Screenshots` (localised Pictures dir).
pub fn default_save_dir() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Pictures)
        .unwrap_or_else(|| glib::home_dir().join("Pictures"))
        .join("Screenshots")
}

/// The folder captures are saved to: the `save-directory` setting, or the default.
pub fn save_dir(settings: &gio::Settings) -> PathBuf {
    let configured = settings.string(SAVE_DIRECTORY);
    if configured.trim().is_empty() {
        default_save_dir()
    } else {
        PathBuf::from(configured.as_str())
    }
}
