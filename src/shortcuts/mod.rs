//! Global keyboard shortcuts.
//!
//! Wayland apps can't grab keys themselves, so the desktop has to run the
//! shortcut for us:
//! - GNOME (and Ubuntu, Pop!_OS, Zorin, Budgie, …): custom keybindings in
//!   `org.gnome.settings-daemon.plugins.media-keys` that run `markshot --…`
//!   (see [`gnome`]). Only MarkShot's own `markshot-*` entries are touched.
//! - Other desktops (KDE Plasma, …): the GlobalShortcuts portal ([`portal`]).
//!
//! Optionally MarkShot takes over GNOME's Print key ([`takeover`]).

pub mod accel;
pub mod conflicts;
mod gnome;
mod portal;
mod takeover;

use crate::i18n::N_;
use std::cell::{Cell, RefCell};
use std::path::Path;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::settings::{
    SHORTCUT_ACTIVE_WINDOW, SHORTCUT_COPY_REGION, SHORTCUT_COPY_SCREEN, SHORTCUT_LAUNCHER,
    SHORTCUT_REGION, SHORTCUT_SCREEN, SHORTCUTS_ENABLED, TAKEOVER_PRINT_KEY,
};

/// A MarkShot action that can have a shortcut.
pub struct Action {
    /// Stable id (used in GNOME's keybinding path and the portal).
    pub id: &'static str,
    /// The setting holding the accelerator.
    pub key: &'static str,
    /// Shown in Preferences and GNOME Settings.
    pub label: &'static str,
    /// Command-line arguments that run it.
    pub args: &'static [&'static str],
}

/// The configurable shortcuts, in the order Preferences shows them.
pub const ACTIONS: [Action; 6] = [
    Action {
        id: "launcher",
        key: SHORTCUT_LAUNCHER,
        label: N_("Open the Launcher"),
        args: &["--launcher"],
    },
    Action {
        id: "region",
        key: SHORTCUT_REGION,
        label: N_("Capture a Region"),
        args: &["--region"],
    },
    Action {
        id: "screen",
        key: SHORTCUT_SCREEN,
        label: N_("Capture All Screens"),
        args: &["--screen"],
    },
    Action {
        id: "active-window",
        key: SHORTCUT_ACTIVE_WINDOW,
        label: N_("Capture the Active Window"),
        args: &["--active-window"],
    },
    Action {
        id: "copy-region",
        key: SHORTCUT_COPY_REGION,
        label: N_("Copy a Region"),
        args: &["--copy-region"],
    },
    Action {
        id: "copy-screen",
        key: SHORTCUT_COPY_SCREEN,
        label: N_("Copy the Current Screen"),
        args: &["--copy-screen"],
    },
];

/// Fixed bindings added by the Print key takeover (GNOME only).
const TAKEOVER: [(&str, &str, &str, &[&str]); 3] = [
    ("print", "Print", "Open the Launcher", &["--launcher"]),
    (
        "print-screen",
        "<Shift>Print",
        "Capture All Screens",
        &["--screen"],
    ),
    (
        "print-window",
        "<Alt>Print",
        "Capture the Active Window",
        &["--active-window"],
    ),
];

/// One shortcut to register.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub id: String,
    /// Shown in the desktop's shortcut settings.
    pub name: String,
    /// GTK accelerator, e.g. `<Super><Shift>s`.
    pub accel: String,
    pub args: Vec<&'static str>,
}

/// How shortcuts reach the desktop in this session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Gnome,
    Portal,
}

pub fn backend() -> Backend {
    if is_gnome() && gnome::available() {
        Backend::Gnome
    } else {
        Backend::Portal
    }
}

/// Whether this is GNOME or a desktop built on it (Ubuntu, Pop!_OS, …).
pub fn is_gnome() -> bool {
    is_gnome_family(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
}

/// GNOME and the desktops built on it use GNOME Settings Daemon's media keys.
fn is_gnome_family(desktop: &str) -> bool {
    desktop
        .split(':')
        .any(|d| d.eq_ignore_ascii_case("GNOME") || d.eq_ignore_ascii_case("Unity"))
}

/// Whether the Print key takeover can work here.
pub fn takeover_available() -> bool {
    backend() == Backend::Gnome && takeover::available()
}

/// The keys bound right now, as menu labels, by action id (`launcher`,
/// `region`, …). The Print key takeover's single keys come first.
pub fn labels(settings: &gio::Settings) -> Vec<(&'static str, String)> {
    let takeover = settings.boolean(TAKEOVER_PRINT_KEY) && takeover_available();
    let mut bindings = wanted(settings, takeover);
    bindings.sort_by_key(|b| ACTIONS.iter().any(|a| a.id == b.id));
    bindings
        .iter()
        .filter_map(|b| {
            let id = ACTIONS
                .iter()
                .find(|a| a.args == b.args.as_slice())
                .map(|a| a.id)?;
            let label = accel::Accel::parse(&b.accel)?.to_label();
            Some((id, label))
        })
        .collect()
}

/// The shortcuts MarkShot wants registered now.
fn wanted(settings: &gio::Settings, takeover: bool) -> Vec<Binding> {
    if !settings.boolean(SHORTCUTS_ENABLED) {
        return Vec::new();
    }
    let mut bindings: Vec<Binding> = ACTIONS
        .iter()
        .filter_map(|action| {
            let accel = settings.string(action.key).trim().to_owned();
            (!accel.is_empty()).then(|| Binding {
                id: action.id.to_owned(),
                name: format!("MarkShot: {}", action.label),
                accel,
                args: action.args.to_vec(),
            })
        })
        .collect();
    if takeover {
        bindings.extend(TAKEOVER.iter().map(|(id, accel, label, args)| Binding {
            id: (*id).to_owned(),
            name: format!("MarkShot: {label}"),
            accel: (*accel).to_owned(),
            args: args.to_vec(),
        }));
    }
    bindings
}

/// The command line a desktop shortcut runs.
fn command_line(args: &[&str]) -> String {
    let program = match std::env::current_exe() {
        Ok(path) => program_for(&path),
        Err(_) => "markshot".to_owned(),
    };
    std::iter::once(program)
        .chain(args.iter().map(|&a| a.to_owned()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `markshot` for an installed copy (found on PATH, and stable across
/// upgrades), else the quoted path of this build.
fn program_for(exe: &Path) -> String {
    // A binary replaced by an upgrade while running reads as "… (deleted)".
    let text = exe.to_string_lossy();
    let path = Path::new(text.strip_suffix(" (deleted)").unwrap_or(&text));
    if path.starts_with("/usr") {
        "markshot".to_owned()
    } else {
        glib::shell_quote(path).to_string_lossy().into_owned()
    }
}

/// Keeps the desktop's shortcuts in line with MarkShot's settings.
pub struct Shortcuts {
    settings: gio::Settings,
    /// Portal backend: the running session, and what it was bound with.
    portal: RefCell<Option<(portal::Session, Vec<Binding>)>>,
    activated: async_channel::Sender<String>,
    /// Preferences is recording a shortcut: MarkShot's own keys are off so
    /// they reach the recorder instead of running.
    suspended: Cell<bool>,
}

impl Shortcuts {
    /// `activated` receives the ids of portal shortcuts as they are pressed
    /// (GNOME runs the command line itself).
    pub fn new(settings: &gio::Settings, activated: async_channel::Sender<String>) -> Self {
        Self {
            settings: settings.clone(),
            portal: RefCell::new(None),
            activated,
            suspended: Cell::new(false),
        }
    }

    /// Register what the settings ask for and remove the rest.
    pub fn sync(&self) {
        match backend() {
            Backend::Gnome => self.sync_gnome(),
            Backend::Portal => self.sync_portal(),
        }
    }

    /// Switch MarkShot's GNOME shortcuts off while a new one is recorded
    /// (`true`), and back on (`false`). GNOME's own keys are left as they are.
    pub fn suspend(&self, suspended: bool) {
        if self.suspended.replace(suspended) != suspended && backend() == Backend::Gnome {
            self.sync();
        }
    }

    fn sync_gnome(&self) {
        if self.suspended.get() {
            if let Err(err) = gnome::apply(&[]) {
                eprintln!("markshot: could not pause the keyboard shortcuts: {err}");
            }
            return;
        }
        let takeover = self.settings.boolean(SHORTCUTS_ENABLED)
            && self.settings.boolean(TAKEOVER_PRINT_KEY)
            && takeover::available();
        // Print is never left without a handler: our keys go in before
        // GNOME's are switched off, and GNOME's come back before ours go.
        if !takeover {
            takeover::disable(&self.settings);
        }
        if let Err(err) = gnome::apply(&wanted(&self.settings, takeover)) {
            eprintln!("markshot: could not update the keyboard shortcuts: {err}");
            return;
        }
        if takeover {
            takeover::enable(&self.settings);
        }
        gio::Settings::sync();
    }

    fn sync_portal(&self) {
        let bindings = wanted(&self.settings, false);
        let mut current = self.portal.borrow_mut();
        if current
            .as_ref()
            .is_some_and(|(_, bound)| *bound == bindings)
        {
            return;
        }
        // A portal session binds once; start a new one for new shortcuts.
        *current = None;
        if !bindings.is_empty() {
            let session = portal::start(bindings.clone(), self.activated.clone());
            *current = Some((session, bindings));
        }
    }

    /// Remove every MarkShot shortcut and give Print back to GNOME
    /// (`markshot --reset-shortcuts`). They stay off until switched on again
    /// in Preferences.
    pub fn reset(&self) {
        let _ = self.settings.set_boolean(SHORTCUTS_ENABLED, false);
        let _ = self.settings.set_boolean(TAKEOVER_PRINT_KEY, false);
        self.sync();
    }
}

/// The command-line arguments of shortcut `id` (portal activations).
pub fn args_for(id: &str) -> Option<&'static [&'static str]> {
    ACTIONS
        .iter()
        .find(|a| a.id == id)
        .map(|a| a.args)
        .or_else(|| TAKEOVER.iter().find(|t| t.0 == id).map(|t| t.3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnome_family_desktops() {
        assert!(is_gnome_family("GNOME"));
        assert!(is_gnome_family("ubuntu:GNOME"));
        assert!(is_gnome_family("pop:GNOME"));
        assert!(is_gnome_family("Budgie:GNOME"));
        assert!(!is_gnome_family("KDE"));
        assert!(!is_gnome_family(""));
    }

    #[test]
    fn installed_copies_run_by_name() {
        assert_eq!(program_for(Path::new("/usr/bin/markshot")), "markshot");
        assert_eq!(
            program_for(Path::new("/usr/bin/markshot (deleted)")),
            "markshot"
        );
        assert_eq!(
            program_for(Path::new("/home/me/my dev/markshot")),
            "'/home/me/my dev/markshot'"
        );
    }

    #[test]
    fn every_shortcut_has_arguments() {
        for action in &ACTIONS {
            assert_eq!(args_for(action.id), Some(action.args));
        }
        assert_eq!(args_for("print"), Some(&["--launcher"][..]));
        assert_eq!(args_for("nope"), None);
    }

    #[test]
    fn default_shortcuts_parse() {
        for accel in ["<Super><Shift>s", "<Super><Shift>Print", "<Control>Print"] {
            assert!(accel::Accel::parse(accel).is_some(), "{accel}");
        }
        for (_, accel, _, _) in TAKEOVER {
            assert!(accel::Accel::parse(accel).is_some(), "{accel}");
        }
    }
}
