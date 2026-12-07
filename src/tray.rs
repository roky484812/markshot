//! Top-bar (system tray) icon, via the StatusNotifierItem D-Bus protocol.
//!
//! `ksni` runs the tray on its own thread. Menu clicks are sent to the GTK main
//! thread as [`TrayAction`]s over an `async_channel`; the tray never touches GTK.

use ksni::menu::{MenuItem, RadioGroup, RadioItem, StandardItem, SubMenu};

use crate::APP_ID;
use crate::cli::CaptureMode;

/// Delay choices offered in the tray menu, in seconds.
pub const DELAY_CHOICES: [u32; 6] = [0, 1, 2, 3, 5, 10];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    Launcher,
    Capture { mode: CaptureMode, copy_only: bool },
    SetDelay(u32),
    OpenFolder,
    Preferences,
    Quit,
}

pub type Handle = ksni::blocking::Handle<MarkTray>;

pub struct MarkTray {
    tx: async_channel::Sender<TrayAction>,
    /// Current capture delay, mirrored from GSettings by the service.
    pub delay: u32,
}

impl MarkTray {
    pub fn new(tx: async_channel::Sender<TrayAction>, delay: u32) -> Self {
        Self { tx, delay }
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

pub fn delay_label(seconds: u32) -> String {
    match seconds {
        0 => "No delay".to_owned(),
        1 => "1 second".to_owned(),
        n => format!("{n} seconds"),
    }
}

fn action_item(label: &str, action: TrayAction) -> MenuItem<MarkTray> {
    StandardItem {
        label: label.to_owned(),
        activate: Box::new(move |tray: &mut MarkTray| tray.send(action.clone())),
        ..Default::default()
    }
    .into()
}

fn capture_item(mode: CaptureMode, copy_only: bool) -> MenuItem<MarkTray> {
    action_item(mode.label(), TrayAction::Capture { mode, copy_only })
}

fn delay_menu(current: u32) -> MenuItem<MarkTray> {
    let mut choices = DELAY_CHOICES.to_vec();
    if !choices.contains(&current) {
        // A custom value set in Preferences.
        choices.push(current);
        choices.sort_unstable();
    }
    let selected = choices.iter().position(|&d| d == current).unwrap_or(0);
    let options = choices
        .iter()
        .map(|&d| RadioItem {
            label: delay_label(d),
            ..Default::default()
        })
        .collect();

    SubMenu {
        label: format!("Delay: {}", delay_label(current)),
        submenu: vec![
            RadioGroup {
                selected,
                select: Box::new(move |tray: &mut MarkTray, index| {
                    if let Some(&delay) = choices.get(index) {
                        tray.delay = delay;
                        tray.send(TrayAction::SetDelay(delay));
                    }
                }),
                options,
            }
            .into(),
        ],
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
        vec![
            action_item("Open MarkShot…", TrayAction::Launcher),
            MenuItem::Separator,
            capture_item(CaptureMode::Region, false),
            capture_item(CaptureMode::Screen, false),
            capture_item(CaptureMode::Monitor, false),
            capture_item(CaptureMode::ActiveWindow, false),
            capture_item(CaptureMode::Window, false),
            SubMenu {
                label: "Quick Copy".to_owned(),
                submenu: vec![
                    action_item(
                        "Region to Clipboard",
                        TrayAction::Capture {
                            mode: CaptureMode::Region,
                            copy_only: true,
                        },
                    ),
                    action_item(
                        "Current Screen to Clipboard",
                        TrayAction::Capture {
                            mode: CaptureMode::Monitor,
                            copy_only: true,
                        },
                    ),
                ],
                ..Default::default()
            }
            .into(),
            delay_menu(self.delay),
            MenuItem::Separator,
            action_item("Open Screenshots Folder", TrayAction::OpenFolder),
            action_item("Preferences", TrayAction::Preferences),
            action_item("Quit MarkShot", TrayAction::Quit),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_labels() {
        assert_eq!(delay_label(0), "No delay");
        assert_eq!(delay_label(1), "1 second");
        assert_eq!(delay_label(5), "5 seconds");
    }

    #[test]
    fn menu_items_send_actions() {
        use ksni::Tray;

        let (tx, rx) = async_channel::unbounded();
        let mut tray = MarkTray::new(tx, 0);
        let menu = tray.menu();

        // Item 2 is "Rectangular Region".
        let MenuItem::Standard(item) = &menu[2] else {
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
    }

    #[test]
    fn custom_delay_is_listed_and_selected() {
        let (tx, rx) = async_channel::unbounded();
        let mut tray = MarkTray::new(tx, 7);
        let MenuItem::SubMenu(menu) = delay_menu(7) else {
            panic!("expected a submenu");
        };
        assert_eq!(menu.label, "Delay: 7 seconds");
        let MenuItem::RadioGroup(group) = &menu.submenu[0] else {
            panic!("expected a radio group");
        };
        assert_eq!(group.options.len(), DELAY_CHOICES.len() + 1);
        assert_eq!(group.options[group.selected].label, "7 seconds");

        (group.select)(&mut tray, 0);
        assert_eq!(tray.delay, 0);
        assert_eq!(rx.try_recv().unwrap(), TrayAction::SetDelay(0));
    }
}
