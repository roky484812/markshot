//! The resident background service: tray icon, global shortcuts, staying
//! alive without windows, and the "Start on login" setting.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::settings::{
    self, RUN_IN_BACKGROUND, SHORTCUTS_ENABLED, SHOW_TRAY_ICON, START_ON_LOGIN, TAKEOVER_PRINT_KEY,
};
use crate::shortcuts::{self, Shortcuts};
use crate::tray::{self, MarkTray, TrayAction};
use crate::{app, autostart, cli, cli::CaptureMode};

/// How long to let the tray menu close before a capture it started grabs
/// the screen. The tray reports the click while the shell is still fading
/// the menu out, so grabbing at once puts the menu in the screenshot.
/// GNOME Shell's menus take 150 ms to fade out.
const TRAY_MENU_CLOSE: Duration = Duration::from_millis(200);

pub struct Service {
    app: adw::Application,
    settings: gio::Settings,
    tray: RefCell<Option<tray::Handle>>,
    tray_tx: async_channel::Sender<TrayAction>,
    hold: RefCell<Option<gio::ApplicationHoldGuard>>,
    /// Started with `--background`: stay alive regardless of `run-in-background`.
    background_mode: Cell<bool>,
    shortcuts: Shortcuts,
}

impl Service {
    pub fn new(app: &adw::Application) -> Rc<Self> {
        let (tray_tx, tray_rx) = async_channel::unbounded();
        let (shortcut_tx, shortcut_rx) = async_channel::unbounded::<String>();
        let settings = settings::new();
        let service = Rc::new(Self {
            app: app.clone(),
            shortcuts: Shortcuts::new(&settings, shortcut_tx),
            settings,
            tray: RefCell::new(None),
            tray_tx,
            hold: RefCell::new(None),
            background_mode: Cell::new(false),
        });

        // Portal shortcuts arrive here (GNOME runs `markshot --…` instead).
        let app = app.clone();
        glib::spawn_future_local(async move {
            while let Ok(id) = shortcut_rx.recv().await {
                let command = shortcuts::args_for(&id).and_then(cli::parse_args);
                if let Some((name, param)) = command.as_ref().and_then(app::command_action) {
                    app.activate_action(name, param.as_ref());
                }
            }
        });

        let weak = Rc::downgrade(&service);
        glib::spawn_future_local(async move {
            while let Ok(action) = tray_rx.recv().await {
                let Some(service) = weak.upgrade() else { break };
                service.handle_tray_action(action);
            }
        });

        service
    }

    pub fn settings(&self) -> &gio::Settings {
        &self.settings
    }

    /// Apply settings and start watching them. Called once, on application startup.
    pub fn start(self: &Rc<Self>) {
        self.watch(SHOW_TRAY_ICON, |s| s.update_tray());
        self.watch(RUN_IN_BACKGROUND, |s| s.update_hold());
        self.watch(START_ON_LOGIN, |s| s.update_autostart());
        for key in shortcuts::ACTIONS
            .iter()
            .map(|a| a.key)
            .chain([SHORTCUTS_ENABLED, TAKEOVER_PRINT_KEY])
        {
            self.watch(key, |s| {
                s.shortcuts.sync();
                s.update_tray_shortcuts();
            });
        }
        self.update_tray();
        self.update_hold();
        self.update_autostart();
        self.shortcuts.sync();
    }

    /// Pause MarkShot's shortcuts while Preferences records a new one.
    pub fn suspend_shortcuts(&self, suspended: bool) {
        self.shortcuts.suspend(suspended);
    }

    /// Remove MarkShot's shortcuts and give Print back to GNOME.
    pub fn reset_shortcuts(&self) {
        self.shortcuts.reset();
    }

    /// Keep running with no windows open (`markshot --background`).
    pub fn enter_background_mode(&self) {
        self.background_mode.set(true);
        self.update_hold();
    }

    /// Stop the tray before the process exits so the icon disappears immediately.
    pub fn shutdown(&self) {
        if let Some(handle) = self.tray.take() {
            handle.shutdown().wait();
        }
        self.hold.take();
    }

    fn watch(self: &Rc<Self>, key: &str, on_change: impl Fn(&Rc<Self>) + 'static) {
        let weak: Weak<Self> = Rc::downgrade(self);
        self.settings.connect_changed(Some(key), move |_, _| {
            if let Some(service) = weak.upgrade() {
                on_change(&service);
            }
        });
    }

    fn update_tray(&self) {
        let wanted = self.settings.boolean(SHOW_TRAY_ICON);
        let running = self.tray.borrow().is_some();

        if wanted && !running {
            let tray = MarkTray::new(self.tray_tx.clone());
            match tray::spawn(tray) {
                Ok(handle) => {
                    *self.tray.borrow_mut() = Some(handle);
                    self.update_tray_shortcuts();
                }
                Err(err) => eprintln!("markshot: could not start the tray icon: {err}"),
            }
        } else if !wanted && let Some(handle) = self.tray.take() {
            handle.shutdown().wait();
        }
    }

    /// Show the current keyboard shortcuts in the tray menu.
    fn update_tray_shortcuts(&self) {
        if let Some(handle) = self.tray.borrow().as_ref() {
            let labels = tray_labels(&shortcuts::labels(&self.settings));
            handle.update(|tray| tray.labels = labels);
        }
    }

    fn update_hold(&self) {
        let wanted = self.background_mode.get() || self.settings.boolean(RUN_IN_BACKGROUND);
        let mut hold = self.hold.borrow_mut();
        if wanted && hold.is_none() {
            *hold = Some(self.app.hold());
        } else if !wanted {
            // Dropping the guard lets the app exit once its last window closes.
            hold.take();
        }
    }

    fn update_autostart(&self) {
        if let Err(err) = autostart::sync(self.settings.boolean(START_ON_LOGIN)) {
            eprintln!("markshot: could not update the autostart entry: {err}");
        }
    }

    fn handle_tray_action(&self, action: TrayAction) {
        match action {
            TrayAction::Launcher => self.after_menu_closes("launcher", None),
            TrayAction::Capture { mode, copy_only } => {
                let delay = settings::capture_delay(&self.settings);
                self.after_menu_closes("capture", Some(capture_param(mode, copy_only, delay)));
            }
            TrayAction::RegionNow => {
                // Middle-click: no menu is open, so no need to wait.
                let delay = settings::capture_delay(&self.settings);
                let param = capture_param(CaptureMode::Region, false, delay);
                self.app.activate_action("capture", Some(&param));
            }
            TrayAction::OpenFolder => self.app.activate_action("open-folder", None),
            TrayAction::Preferences => self.app.activate_action("preferences", None),
            TrayAction::About => self.app.activate_action("about", None),
            TrayAction::Quit => self.app.activate_action("quit", None),
        }
    }
}

impl Service {
    /// Run a screen-grabbing action once the tray menu has left the screen.
    fn after_menu_closes(&self, action: &'static str, param: Option<glib::Variant>) {
        let app = self.app.clone();
        glib::timeout_add_local_once(TRAY_MENU_CLOSE, move || {
            app.activate_action(action, param.as_ref());
        });
    }
}

/// Tray item labels with the shortcut on the right: `keys` by action id.
///
/// A tray menu item is one line of text (GNOME's AppIndicator extension
/// ignores dbusmenu's shortcut property), so the shortcut is pushed right
/// with thin spaces. Widths are measured in the interface font, which the
/// shell's menus use too, so the shortcuts end in one column at the menu's
/// right edge (to within a thin space).
fn tray_labels(keys: &[(&'static str, String)]) -> Vec<(&'static str, String)> {
    const PAD: &str = "\u{2009}"; // thin space
    let probe = gtk::Label::new(None);
    let width = |text: &str| f64::from(probe.create_pango_layout(Some(text)).size().0);
    let pad = width(PAD).max(1.0);
    let gap = width("\u{2003}\u{2003}\u{2003}"); // at least three em spaces

    let rows: Vec<(&'static str, String, &str)> = tray::SHORTCUT_ITEMS
        .iter()
        .filter_map(|&id| {
            let (_, accel) = keys.iter().find(|(action, _)| *action == id)?;
            Some((id, tray::title(id), accel.as_str()))
        })
        .collect();
    let edge = rows
        .iter()
        .map(|(_, title, accel)| width(title) + gap + width(accel))
        .chain(tray::plain_titles().iter().map(|title| width(title)))
        .fold(0.0, f64::max);

    rows.into_iter()
        .map(|(id, title, accel)| {
            let room = edge - width(&title) - width(accel);
            let count = (room / pad).round().max(1.0) as usize;
            // Underscores would be read as mnemonics.
            let label = format!("{title}{}{}", PAD.repeat(count), accel.replace('_', "__"));
            (id, label)
        })
        .collect()
}

/// Parameter of the `app.capture` action: `(mode, copy_only, delay)`.
pub fn capture_param(mode: CaptureMode, copy_only: bool, delay: u32) -> glib::Variant {
    (mode.id(), copy_only, delay).to_variant()
}
