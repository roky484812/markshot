//! The resident background service: tray icon, staying alive without windows,
//! and the "Start on login" setting.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gio, glib};

use crate::settings::{self, CAPTURE_DELAY, RUN_IN_BACKGROUND, SHOW_TRAY_ICON, START_ON_LOGIN};
use crate::tray::{self, MarkTray, TrayAction};
use crate::{autostart, cli::CaptureMode};

pub struct Service {
    app: adw::Application,
    settings: gio::Settings,
    tray: RefCell<Option<tray::Handle>>,
    tray_tx: async_channel::Sender<TrayAction>,
    hold: RefCell<Option<gio::ApplicationHoldGuard>>,
    /// Started with `--background`: stay alive regardless of `run-in-background`.
    background_mode: Cell<bool>,
}

impl Service {
    pub fn new(app: &adw::Application) -> Rc<Self> {
        let (tray_tx, tray_rx) = async_channel::unbounded();
        let service = Rc::new(Self {
            app: app.clone(),
            settings: settings::new(),
            tray: RefCell::new(None),
            tray_tx,
            hold: RefCell::new(None),
            background_mode: Cell::new(false),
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
        self.watch(CAPTURE_DELAY, |s| {
            let delay = settings::capture_delay(&s.settings);
            if let Some(handle) = s.tray.borrow().as_ref() {
                handle.update(|tray| tray.delay = delay);
            }
        });

        self.update_tray();
        self.update_hold();
        self.update_autostart();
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
            let tray = MarkTray::new(
                self.tray_tx.clone(),
                settings::capture_delay(&self.settings),
            );
            match tray::spawn(tray) {
                Ok(handle) => *self.tray.borrow_mut() = Some(handle),
                Err(err) => eprintln!("markshot: could not start the tray icon: {err}"),
            }
        } else if !wanted && let Some(handle) = self.tray.take() {
            handle.shutdown().wait();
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
            TrayAction::Launcher => self.app.activate_action("launcher", None),
            TrayAction::Capture { mode, copy_only } => {
                let delay = settings::capture_delay(&self.settings);
                self.app
                    .activate_action("capture", Some(&capture_param(mode, copy_only, delay)));
            }
            TrayAction::SetDelay(delay) => {
                if let Err(err) = self.settings.set_int(CAPTURE_DELAY, delay as i32) {
                    eprintln!("markshot: could not save the delay: {err}");
                }
            }
            TrayAction::OpenFolder => self.app.activate_action("open-folder", None),
            TrayAction::Preferences => self.app.activate_action("preferences", None),
            TrayAction::Quit => self.app.activate_action("quit", None),
        }
    }
}

/// Parameter of the `app.capture` action: `(mode, copy_only, delay)`.
pub fn capture_param(mode: CaptureMode, copy_only: bool, delay: u32) -> glib::Variant {
    (mode.id(), copy_only, delay).to_variant()
}
