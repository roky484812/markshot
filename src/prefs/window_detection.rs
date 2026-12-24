//! The Window Capture group on the Capture page: whether MarkShot can find
//! windows here, and (GNOME on Wayland) a switch for the helper extension.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::capture::windows::{self, HELPER_UUID, Source};
use crate::i18n::{fill, tr};

const SHELL_BUS: &str = "org.gnome.Shell.Extensions";
const SHELL_PATH: &str = "/org/gnome/Shell/Extensions";

/// What GNOME Shell says about the helper.
#[derive(Debug, Clone, PartialEq)]
enum Helper {
    /// Enabled and answering.
    Running,
    /// Installed, switched off.
    Off,
    /// Enabled, but it failed or doesn't answer.
    Broken(String),
    /// GNOME Shell doesn't know it yet (installed since login) or at all.
    NotFound,
    /// GNOME Shell's extension service isn't there.
    NoShell,
}

pub fn group() -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(tr("Window Capture"))
        .build();
    match windows::source() {
        Source::X11 => group.set_description(Some(
            "MarkShot finds windows itself in this X11 session: hover over a window in the \
             launcher's Window mode, or use Capture Active Window.",
        )),
        Source::Desktop => group.set_description(Some(
            "Apps can't see windows on Wayland, so window capture opens your desktop's own \
             screenshot tool to pick one.",
        )),
        Source::GnomeHelper => group.add(&helper_row()),
    }
    group
}

fn helper_row() -> adw::ActionRow {
    let switch = gtk::Switch::builder()
        .valign(gtk::Align::Center)
        .sensitive(false)
        .build();
    let row = adw::ActionRow::builder()
        .title(tr("Window Detection"))
        .subtitle(tr("Checking…"))
        .activatable_widget(&switch)
        .build();
    row.add_suffix(&switch);

    // Set while the switch shows the state, so that isn't taken as a click.
    let syncing = Rc::new(Cell::new(false));
    let update = {
        let row = row.clone();
        let switch = switch.clone();
        let syncing = Rc::clone(&syncing);
        move |state: Helper| {
            syncing.set(true);
            switch.set_active(matches!(state, Helper::Running | Helper::Broken(_)));
            switch.set_sensitive(!matches!(state, Helper::NotFound | Helper::NoShell));
            syncing.set(false);
            row.set_subtitle(&describe(&state));
        }
    };
    let update = Rc::new(update);
    {
        let update = Rc::clone(&update);
        glib::spawn_future_local(async move { update(helper_state().await) });
    }
    switch.connect_active_notify(move |switch| {
        if syncing.get() {
            return;
        }
        let on = switch.is_active();
        switch.set_sensitive(false);
        let update = Rc::clone(&update);
        glib::spawn_future_local(async move {
            if let Err(err) = set_enabled(on).await {
                eprintln!("markshot: could not switch the helper extension: {err}");
            }
            // The shell starts or stops it right after answering.
            glib::timeout_future(Duration::from_millis(400)).await;
            update(helper_state().await);
        });
    });
    row
}

fn describe(state: &Helper) -> String {
    match state {
        Helper::Running => {
            "On: hover over a window in the launcher's Window mode to pick it. Screenshots \
             are taken without GNOME's flash and shutter sound, and pinned ones stay on top."
                .into()
        }
        Helper::Off => "Turn on the MarkShot Helper extension so MarkShot can find windows, \
                        take screenshots without GNOME's flash and shutter sound and keep \
                        pinned ones on top. Without \
                        it, window capture uses GNOME's own screenshot tool."
            .into(),
        Helper::Broken(why) => fill(
            &tr("The MarkShot Helper extension isn't working: {}"),
            &[why],
        ),
        Helper::NotFound => "GNOME hasn't found the MarkShot Helper extension yet: log out and \
                             back in once after installing MarkShot."
            .into(),
        Helper::NoShell => "Can't reach GNOME Shell's extension service; window capture uses \
                            GNOME's own screenshot tool."
            .into(),
    }
}

async fn helper_state() -> Helper {
    if windows::helper_version().await.is_some() {
        return Helper::Running;
    }
    let Ok(info) = extension_info().await else {
        return Helper::NoShell;
    };
    if info.n_children() == 0 {
        return Helper::NotFound;
    }
    let dict = glib::VariantDict::new(Some(&info));
    let state = dict.lookup::<f64>("state").ok().flatten().unwrap_or(0.0) as i32;
    let error = dict
        .lookup::<String>("error")
        .ok()
        .flatten()
        .filter(|e| !e.is_empty());
    // GNOME's ExtensionState: 1 active, 2 inactive, 3 error, 4 out of date,
    // 6 initialized (never enabled), 7 deactivating, 8 activating.
    match state {
        2 | 6 | 7 => Helper::Off,
        3 => Helper::Broken(error.unwrap_or_else(|| tr("it failed to start"))),
        4 => Helper::Broken(tr("it doesn't support this GNOME version")),
        // Active (or starting) but not answering.
        _ => Helper::Broken(error.unwrap_or_else(|| tr("it doesn't answer"))),
    }
}

async fn shell_call(method: &str, reply: &str) -> Result<glib::Variant, glib::Error> {
    let connection = gio::bus_get_future(gio::BusType::Session).await?;
    connection
        .call_future(
            Some(SHELL_BUS),
            SHELL_PATH,
            SHELL_BUS,
            method,
            Some(&(HELPER_UUID,).to_variant()),
            glib::VariantTy::new(reply).ok(),
            gio::DBusCallFlags::NONE,
            5000,
        )
        .await
}

async fn extension_info() -> Result<glib::Variant, glib::Error> {
    Ok(shell_call("GetExtensionInfo", "(a{sv})")
        .await?
        .child_value(0))
}

async fn set_enabled(on: bool) -> Result<(), glib::Error> {
    let method = if on {
        "EnableExtension"
    } else {
        "DisableExtension"
    };
    shell_call(method, "(b)").await.map(|_| ())
}
