//! Top-bar (system tray) icon, via the StatusNotifierItem D-Bus protocol.
//!
//! `ksni` runs the tray on its own thread. Menu clicks are sent to the GTK main
//! thread as [`TrayAction`]s over an `async_channel`; the tray never touches GTK.

use ksni::menu::{MenuItem, StandardItem};

use crate::APP_ID;
use crate::cli::CaptureMode;
use crate::i18n::tr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    Launcher,
    Capture { mode: CaptureMode, copy_only: bool },
    OpenFolder,
    Preferences,
    About,
    Quit,
}

pub type Handle = ksni::blocking::Handle<MarkTray>;

pub struct MarkTray {
    tx: async_channel::Sender<TrayAction>,
    /// Item labels with their keyboard shortcuts, by action id (`launcher`,
    /// `region`). The service builds them (it can measure text, the tray
    /// thread can't) and keeps them up to date.
    pub labels: Vec<(&'static str, String)>,
}

impl MarkTray {
    pub fn new(tx: async_channel::Sender<TrayAction>) -> Self {
        Self {
            tx,
            labels: Vec::new(),
        }
    }

    /// The label of the item for action `id`: with its shortcut if the
    /// service gave one, else the plain title.
    fn label(&self, id: &str) -> String {
        self.labels
            .iter()
            .find(|(action, _)| *action == id)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| title(id))
    }

    fn send(&self, action: TrayAction) {
        // Unbounded channel: this only fails once the app is shutting down.
        let _ = self.tx.try_send(action);
    }
}

/// Ids of the menu items that can show a shortcut.
pub const SHORTCUT_ITEMS: [&str; 2] = ["launcher", "region"];

/// The title of the item for action `id` (without its shortcut).
pub fn title(id: &str) -> String {
    match id {
        "launcher" => tr("Open MarkShot…"),
        "region" => tr(CaptureMode::Region.label()),
        _ => String::new(),
    }
}

/// Titles of the items that never show a shortcut.
pub fn plain_titles() -> [String; 4] {
    [
        tr("Open Screenshots Folder"),
        tr("Preferences"),
        tr("About MarkShot"),
        tr("Quit MarkShot"),
    ]
}

/// Start the tray service. It keeps waiting if no tray host is running yet
/// (e.g. the AppIndicator extension is enabled later) and appears once one is.
pub fn spawn(tray: MarkTray) -> Result<Handle, ksni::Error> {
    use ksni::blocking::TrayMethods;
    tray.assume_sni_available(true).spawn()
}

fn action_item(label: &str, action: TrayAction) -> MenuItem<MarkTray> {
    StandardItem {
        label: label.to_owned(),
        activate: Box::new(move |tray: &mut MarkTray| tray.send(action.clone())),
        ..Default::default()
    }
    .into()
}

impl ksni::Tray for MarkTray {
    // Left click opens the menu at once (no Activate method, so GNOME does
    // not wait for a double click).
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        APP_ID.to_owned()
    }

    fn title(&self) -> String {
        "MarkShot".to_owned()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn icon_name(&self) -> String {
        format!("{APP_ID}-symbolic")
    }

    fn icon_theme_path(&self) -> String {
        // Installed: empty, so the tray host finds the icon in the system theme.
        // From the source tree (`make run`) the Makefile points this at the
        // folder holding the SVG itself: hosts like GNOME's AppIndicator
        // extension search *only* this path, without a theme index, so the
        // icon file must sit directly in it.
        std::env::var("MARKSHOT_ICON_DIR").unwrap_or_default()
    }

    // Middle-click: GNOME's AppIndicator extension sends SecondaryActivate
    // (right-click always opens the menu there).
    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        self.send(TrayAction::Capture {
            mode: CaptureMode::Region,
            copy_only: false,
        });
    }

    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        // Keep running: the tray host may come back (shell restart, extension re-enabled).
        true
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        // Only what the desktop's own screenshot tool doesn't do; whole
        // screens and windows are in the launcher and on the command line.
        let [folder, preferences, about, quit] = plain_titles();
        vec![
            action_item(&self.label("launcher"), TrayAction::Launcher),
            action_item(
                &self.label("region"),
                TrayAction::Capture {
                    mode: CaptureMode::Region,
                    copy_only: false,
                },
            ),
            MenuItem::Separator,
            action_item(&folder, TrayAction::OpenFolder),
            action_item(&preferences, TrayAction::Preferences),
            action_item(&about, TrayAction::About),
            action_item(&quit, TrayAction::Quit),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middle_click_captures_a_region() {
        use ksni::Tray;

        let (tx, rx) = async_channel::unbounded();
        let mut tray = MarkTray::new(tx);
        tray.secondary_activate(0, 0);
        assert_eq!(
            rx.try_recv().unwrap(),
            TrayAction::Capture {
                mode: CaptureMode::Region,
                copy_only: false
            }
        );
    }

    #[test]
    fn menu_items_send_actions() {
        use ksni::Tray;

        let (tx, rx) = async_channel::unbounded();
        let mut tray = MarkTray::new(tx);
        let menu = tray.menu();

        // Item 1 is "Rectangular Region".
        let MenuItem::Standard(item) = &menu[1] else {
            panic!("expected a standard item");
        };
        assert_eq!(item.label, "Rectangular Region");
        (item.activate)(&mut tray);
        assert_eq!(
            rx.try_recv().unwrap(),
            TrayAction::Capture {
                mode: CaptureMode::Region,
                copy_only: false
            }
        );

        tray.labels = vec![("region", "Rectangular Region  Super+Shift+Print".to_owned())];
        let menu = tray.menu();
        let MenuItem::Standard(item) = &menu[1] else {
            panic!("expected a standard item");
        };
        assert_eq!(item.label, "Rectangular Region  Super+Shift+Print");
        (item.activate)(&mut tray);
        assert_eq!(
            rx.try_recv().unwrap(),
            TrayAction::Capture {
                mode: CaptureMode::Region,
                copy_only: false
            }
        );
    }
}
