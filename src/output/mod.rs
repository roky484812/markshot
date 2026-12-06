//! Where captures go. Saving, clipboard and notifications arrive in phase 2.

use std::path::PathBuf;

use gtk::glib;

/// Default screenshot folder: `~/Pictures/Screenshots` (localised Pictures dir).
pub fn default_save_dir() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Pictures)
        .unwrap_or_else(|| glib::home_dir().join("Pictures"))
        .join("Screenshots")
}
