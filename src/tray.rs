//! Top-bar (system tray) icon, via the StatusNotifierItem D-Bus protocol.
//!
//! `ksni` runs the tray on its own thread. Menu clicks are sent to the GTK main
//! thread as [`TrayAction`]s over an `async_channel`; the tray never touches GTK.

use std::path::PathBuf;

use ksni::menu::{MenuItem, RadioGroup, RadioItem, StandardItem, SubMenu};

use crate::APP_ID;
use crate::cli::CaptureMode;
use crate::i18n::{fill, tr};

/// Delay choices offered in the tray menu, in seconds.
pub const DELAY_CHOICES: [u32; 6] = [0, 1, 2, 3, 5, 10];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    Launcher,
    Capture { mode: CaptureMode, copy_only: bool },
    SetDelay(u32),
    OpenFile(PathBuf),
    OpenFolder,
    Preferences,
    About,
    Quit,
}

pub type Handle = ksni::blocking::Handle<MarkTray>;

pub struct MarkTray {
    tx: async_channel::Sender<TrayAction>,
    /// Current capture delay, mirrored from GSettings by the service.
    pub delay: u32,
    /// Recently saved files, newest first, mirrored from GSettings.
    pub recent: Vec<PathBuf>,
    /// Keyboard shortcuts by action id (`launcher`, `region`, …), shown
    /// after the items they run. Kept up to date by the service.
    pub shortcuts: Vec<(&'static str, String)>,
}

impl MarkTray {
    pub fn new(tx: async_channel::Sender<TrayAction>, delay: u32, recent: Vec<PathBuf>) -> Self {
        Self {
            tx,
            delay,
            recent,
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

pub fn delay_label(seconds: u32) -> String {
    match seconds {
        0 => tr("No delay"),
        n => fill(
            &gettextrs::ngettext("{} second", "{} seconds", n),
            &[&n.to_string()],
        ),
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

fn capture_item(label: &str, mode: CaptureMode, copy_only: bool) -> MenuItem<MarkTray> {
    action_item(label, TrayAction::Capture { mode, copy_only })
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
        label: fill(&tr("Delay: {}"), &[&delay_label(current)]),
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

/// "Recent Screenshots": the saved files that still exist; a click opens one.
fn recent_menu(recent: &[PathBuf]) -> MenuItem<MarkTray> {
    let items: Vec<MenuItem<MarkTray>> = recent
        .iter()
        .filter(|path| path.exists())
        .map(|path| {
            let label = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            // Underscores would be read as mnemonics.
            action_item(
                &label.replace('_', "__"),
                TrayAction::OpenFile(path.clone()),
            )
        })
        .collect();
    SubMenu {
        label: tr("Recent Screenshots").to_owned(),
        enabled: !items.is_empty(),
        submenu: items,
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
            action_item(
                &self.with_shortcut(&tr("Open MarkShot…"), "launcher"),
                TrayAction::Launcher,
            ),
            MenuItem::Separator,
            capture_item(
                &self.with_shortcut(&tr(CaptureMode::Region.label()), "region"),
                CaptureMode::Region,
                false,
            ),
            capture_item(
                &self.with_shortcut(&tr(CaptureMode::Screen.label()), "screen"),
                CaptureMode::Screen,
                false,
            ),
            capture_item(
                &tr(CaptureMode::Monitor.label()),
                CaptureMode::Monitor,
                false,
            ),
            capture_item(
                &self.with_shortcut(&tr(CaptureMode::ActiveWindow.label()), "active-window"),
                CaptureMode::ActiveWindow,
                false,
            ),
            capture_item(&tr(CaptureMode::Window.label()), CaptureMode::Window, false),
            SubMenu {
                label: tr("Quick Copy").to_owned(),
                submenu: vec![
                    capture_item(
                        &self.with_shortcut(&tr("Region to Clipboard"), "copy-region"),
                        CaptureMode::Region,
                        true,
                    ),
                    capture_item(
                        &self.with_shortcut(&tr("Current Screen to Clipboard"), "copy-screen"),
                        CaptureMode::Monitor,
                        true,
                    ),
                ],
                ..Default::default()
            }
            .into(),
            delay_menu(self.delay),
            MenuItem::Separator,
            recent_menu(&self.recent),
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
    fn delay_labels() {
        assert_eq!(delay_label(0), "No delay");
        assert_eq!(delay_label(1), "1 second");
        assert_eq!(delay_label(5), "5 seconds");
    }

    #[test]
    fn menu_items_send_actions() {
        use ksni::Tray;

        let (tx, rx) = async_channel::unbounded();
        let mut tray = MarkTray::new(tx, 0, Vec::new());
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

        tray.shortcuts = vec![("region", "Super+Shift+Print".to_owned())];
        let menu = tray.menu();
        let MenuItem::Standard(item) = &menu[2] else {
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

    #[test]
    fn recent_menu_lists_existing_files() {
        let dir = std::env::temp_dir().join(format!("markshot-recent-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let kept = dir.join("Screenshot_1.png");
        std::fs::write(&kept, b"x").unwrap();
        let gone = dir.join("deleted.png");

        let (tx, rx) = async_channel::unbounded();
        let mut tray = MarkTray::new(tx, 0, Vec::new());
        let MenuItem::SubMenu(menu) = recent_menu(&[gone, kept.clone()]) else {
            panic!("expected a submenu");
        };
        assert!(menu.enabled);
        assert_eq!(menu.submenu.len(), 1);
        let MenuItem::Standard(item) = &menu.submenu[0] else {
            panic!("expected a standard item");
        };
        assert_eq!(item.label, "Screenshot__1.png");
        (item.activate)(&mut tray);
        assert_eq!(rx.try_recv().unwrap(), TrayAction::OpenFile(kept));

        let MenuItem::SubMenu(empty) = recent_menu(&[]) else {
            panic!("expected a submenu");
        };
        assert!(!empty.enabled);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn custom_delay_is_listed_and_selected() {
        let (tx, rx) = async_channel::unbounded();
        let mut tray = MarkTray::new(tx, 7, Vec::new());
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
