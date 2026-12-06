//! "Start on login" support.
//!
//! The package installs `/etc/xdg/autostart/io.github.roky.MarkShot-autostart.desktop`,
//! which starts `markshot --background` for every user. A user turns it off by
//! placing a file with the same name and `Hidden=true` in `~/.config/autostart/`,
//! as described by the XDG Autostart specification.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use gtk::glib;

pub const DESKTOP_FILE: &str = "io.github.roky.MarkShot-autostart.desktop";

const DISABLED_ENTRY: &str = "\
[Desktop Entry]
Type=Application
Name=MarkShot
Exec=markshot --background
Hidden=true
X-MarkShot-Override=true
";

/// Path of the per-user override file.
pub fn override_path() -> PathBuf {
    glib::user_config_dir().join("autostart").join(DESKTOP_FILE)
}

/// Apply the "Start on login" setting for the current user.
pub fn sync(enabled: bool) -> io::Result<()> {
    sync_at(&override_path(), enabled)
}

fn sync_at(path: &Path, enabled: bool) -> io::Result<()> {
    if enabled {
        // Only remove a file we wrote; never delete a user's own customised entry.
        match fs::read_to_string(path) {
            Ok(contents) if contents.contains("X-MarkShot-Override=true") => fs::remove_file(path),
            Ok(_) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    } else {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, DISABLED_ENTRY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "markshot-autostart-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir.join("autostart").join(DESKTOP_FILE)
    }

    #[test]
    fn disabling_writes_hidden_override_and_enabling_removes_it() {
        let path = temp_path("toggle");
        sync_at(&path, false).unwrap();
        let contents = fs::read_to_string(&path).unwrap();
        assert!(contents.contains("Hidden=true"));

        sync_at(&path, true).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn enabling_keeps_a_user_written_entry() {
        let path = temp_path("user-entry");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "[Desktop Entry]\nExec=markshot --background --custom\n",
        )
        .unwrap();

        sync_at(&path, true).unwrap();
        assert!(path.exists());
    }

    #[test]
    fn enabling_without_override_is_a_no_op() {
        let path = temp_path("missing");
        sync_at(&path, true).unwrap();
        assert!(!path.exists());
    }
}
