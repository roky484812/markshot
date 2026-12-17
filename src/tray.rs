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
    /// Keyboard shortcuts by action id (`launcher`, `region`, …), shown
    /// after the items they run. Kept up to date by the service.
    pub shortcuts: Vec<(&'static str, String)>,
}

impl MarkTray {
    pub fn new(tx: async_channel::Sender<TrayAction>) -> Self {
        Self {
            tx,
            shortcuts: Vec::new(),
        }
    }

    /// `label` followed by the shortcut of action `id`, if it has one. The
    /// shortcut goes in the label itself: GNOME's tray extension ignores the
    /// menu protocol's own shortcut property.
    fn with_shortcut(&self, label: &str, id: &str) -> String {
        match self.shortcuts.iter().find(|(action, _)| *action == id) {
            // Underscores would be read as mnemonics.
            Some((_, keys)) => format!("{label}\u{2003}\u{2003}{}", keys.replace('_', "__")),
            None => label.to_owned(),
        }
    }

    fn send(&self, action: TrayAction) {
        // Unbounded channel: this only fails once the app is shutting down.
        let _ = self.tx.try_send(action);
    }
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
    // Left click opens the menu until the launcher exists (phase 6).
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

    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        // Keep running: the tray host may come back (shell restart, extension re-enabled).
        true
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        // Only what the desktop's own screenshot tool doesn't do; whole
        // screens and windows are in the launcher and on the command line.
        let region = CaptureMode::Region;
        vec![
            action_item(
                &self.with_shortcut(&tr("Open MarkShot…"), "launcher"),
                TrayAction::Launcher,
            ),
            action_item(
                &self.with_shortcut(&tr(region.label()), "region"),
                TrayAction::Capture {
                    mode: region,
                    copy_only: false,
                },
            ),
            MenuItem::Separator,
            action_item(
                tr("Open Screenshots Folder").as_str(),
                TrayAction::OpenFolder,
            ),
            action_item(tr("Preferences").as_str(), TrayAction::Preferences),
            action_item(tr("About MarkShot").as_str(), TrayAction::About),
            action_item(tr("Quit MarkShot").as_str(), TrayAction::Quit),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

        tray.shortcuts = vec![("region", "Super+Shift+Print".to_owned())];
        let menu = tray.menu();
        let MenuItem::Standard(item) = &menu[1] else {
            panic!("expected a standard item");
        };
        assert_eq!(
            item.label,
            "Rectangular Region\u{2003}\u{2003}Super+Shift+Print"
        );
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
