//! Application setup: single instance, command forwarding and app actions.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::APP_ID;
use crate::cli::{CaptureMode, Command};
use crate::output::{self, notify};
use crate::service::{self, Service};
use crate::{capture, overlay, prefs, settings};

/// Build and run the MarkShot application.
pub fn run(command: Command) -> glib::ExitCode {
    gio::resources_register_include!("markshot.gresource")
        .expect("compiled GResource bundle must be valid");

    if !settings::schema_installed() {
        eprintln!(
            "markshot: GSettings schema '{APP_ID}' is not installed.\n\
             Install the package, or run from the source tree with `make run`."
        );
        return glib::ExitCode::FAILURE;
    }

    let app = adw::Application::builder().application_id(APP_ID).build();

    // Register first so we know whether another instance is already running.
    if let Err(err) = app.register(gio::Cancellable::NONE) {
        eprintln!("markshot: could not register on the session bus: {err}");
        return glib::ExitCode::FAILURE;
    }
    if app.is_remote() {
        forward_to_primary(&app, &command);
        // A remote instance never runs a main loop, so it can't unregister from
        // D-Bus the way `run()` does; finalizing it would only log a warning.
        // The process exits right after this, so skip the finalizer.
        std::mem::forget(app);
        return glib::ExitCode::SUCCESS;
    }

    // We are the primary instance. `startup` already ran during `register()`.
    let service = Service::new(&app);
    load_css();
    install_actions(&app, &service);
    service.start();

    let initial = RefCell::new(Some(command));
    let service_for_activate = Rc::clone(&service);
    app.connect_activate(move |app| match initial.take() {
        // First activation carries the command this process was started with.
        Some(command) => dispatch(app, &service_for_activate, command),
        // Later activations: someone ran plain `markshot` again.
        None => prefs::present(app, service_for_activate.settings()),
    });
    app.connect_shutdown(move |_| service.shutdown());

    // Our own arguments were already parsed by clap; don't let GApplication see them.
    app.run_with_args(&[] as &[&str])
}

/// Send the command to the running instance and exit.
fn forward_to_primary(app: &adw::Application, command: &Command) {
    match command_action(command) {
        Some((name, param)) => app.activate_action(name, param.as_ref()),
        None if matches!(command, Command::Background) => {} // already running
        None => app.activate(),
    }
    // D-Bus calls are asynchronous; make sure they leave before we exit.
    if let Some(connection) = app.dbus_connection()
        && let Err(err) = connection.flush_sync(gio::Cancellable::NONE)
    {
        eprintln!("markshot: could not reach the running instance: {err}");
    }
}

/// Handle the command the primary instance was started with.
fn dispatch(app: &adw::Application, service: &Service, command: Command) {
    match command_action(&command) {
        Some((name, param)) => app.activate_action(name, param.as_ref()),
        None if matches!(command, Command::Background) => service.enter_background_mode(),
        None => prefs::present(app, service.settings()),
    }
}

/// The app action (and parameter) that carries out a command, if any.
pub fn command_action(command: &Command) -> Option<(&'static str, Option<glib::Variant>)> {
    match command {
        Command::Open | Command::Background => None,
        Command::Launcher => Some(("launcher", None)),
        Command::Capture {
            mode,
            copy_only,
            delay,
        } => Some((
            "capture",
            Some(service::capture_param(*mode, *copy_only, *delay)),
        )),
        Command::Editor(path) => Some(("editor", Some(path.to_string_lossy().to_variant()))),
        Command::Preferences => Some(("preferences", None)),
        Command::ResetShortcuts => Some(("reset-shortcuts", None)),
        Command::Quit => Some(("quit", None)),
    }
}

fn install_actions(app: &adw::Application, service: &Rc<Service>) {
    let capture = {
        let service = Rc::clone(service);
        gio::ActionEntry::builder("capture")
            .parameter_type(Some(&<(String, bool, u32)>::static_variant_type()))
            .activate(move |app: &adw::Application, _, param| {
                let Some((mode, copy_only, delay)) =
                    param.and_then(|p| p.get::<(String, bool, u32)>())
                else {
                    return;
                };
                let Some(mode) = CaptureMode::from_id(&mode) else {
                    eprintln!("markshot: unknown capture mode '{mode}'");
                    return;
                };
                if capture::is_supported(mode) {
                    capture::start(app, service.settings(), mode, copy_only, delay);
                } else {
                    let what = if copy_only {
                        format!("Quick Copy: {}", mode.label())
                    } else {
                        mode.label().to_owned()
                    };
                    not_available_yet(app, &what);
                }
            })
            .build()
    };

    let open_file = gio::ActionEntry::builder("open-file")
        .parameter_type(Some(&String::static_variant_type()))
        .activate(|_, _, param| {
            if let Some(path) = param.and_then(|p| p.get::<String>()) {
                notify::open_file(Path::new(&path));
            }
        })
        .build();

    let show_in_folder = gio::ActionEntry::builder("show-in-folder")
        .parameter_type(Some(&String::static_variant_type()))
        .activate(|app: &adw::Application, _, param| {
            if let Some(path) = param.and_then(|p| p.get::<String>()) {
                notify::show_in_folder(app, Path::new(&path));
            }
        })
        .build();

    let launcher = {
        let service = Rc::clone(service);
        gio::ActionEntry::builder("launcher")
            .activate(move |app: &adw::Application, _, _| {
                // Pressing the shortcut again closes it, like GNOME's Print UI.
                if !overlay::close_active() {
                    capture::launch(app, service.settings());
                }
            })
            .build()
    };

    let editor = gio::ActionEntry::builder("editor")
        .parameter_type(Some(&String::static_variant_type()))
        .activate(|app: &adw::Application, _, _| not_available_yet(app, "The annotation editor"))
        .build();

    let reset_shortcuts = {
        let service = Rc::clone(service);
        gio::ActionEntry::builder("reset-shortcuts")
            .activate(move |_, _, _| service.reset_shortcuts())
            .build()
    };

    let suspend_shortcuts = {
        let service = Rc::clone(service);
        gio::ActionEntry::builder("suspend-shortcuts")
            .parameter_type(Some(&bool::static_variant_type()))
            .activate(move |_, _, param| {
                if let Some(suspended) = param.and_then(|p| p.get::<bool>()) {
                    service.suspend_shortcuts(suspended);
                }
            })
            .build()
    };

    let open_folder = {
        let service = Rc::clone(service);
        gio::ActionEntry::builder("open-folder")
            .activate(move |_, _, _| open_screenshots_folder(service.settings()))
            .build()
    };

    let preferences = {
        let service = Rc::clone(service);
        gio::ActionEntry::builder("preferences")
            .activate(move |app: &adw::Application, _, _| prefs::present(app, service.settings()))
            .build()
    };

    let quit = gio::ActionEntry::builder("quit")
        .activate(|app: &adw::Application, _, _| app.quit())
        .build();

    app.add_action_entries([
        capture,
        open_file,
        show_in_folder,
        launcher,
        editor,
        reset_shortcuts,
        suspend_shortcuts,
        open_folder,
        preferences,
        quit,
    ]);
}

fn load_css() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_resource("/io/github/roky/MarkShot/style.css");
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn open_screenshots_folder(settings: &gio::Settings) {
    let dir = output::save_dir(settings);
    if let Err(err) = std::fs::create_dir_all(&dir) {
        eprintln!("markshot: could not create {}: {err}", dir.display());
        return;
    }
    notify::open_file(&dir);
}

/// Placeholder for features that arrive in later phases.
fn not_available_yet(app: &adw::Application, what: &str) {
    let notification = gio::Notification::new("Coming soon");
    notification.set_body(Some(&format!(
        "{what} isn't available yet. It arrives in an upcoming MarkShot update."
    )));
    notification.set_icon(&gio::ThemedIcon::new(APP_ID));
    app.send_notification(Some("not-available-yet"), &notification);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_map_to_actions() {
        assert!(command_action(&Command::Open).is_none());
        assert!(command_action(&Command::Background).is_none());
        assert_eq!(command_action(&Command::Quit).unwrap().0, "quit");
        assert_eq!(command_action(&Command::Launcher).unwrap().0, "launcher");

        let (name, param) = command_action(&Command::Capture {
            mode: CaptureMode::Region,
            copy_only: true,
            delay: 3,
        })
        .unwrap();
        assert_eq!(name, "capture");
        assert_eq!(
            param.unwrap().get::<(String, bool, u32)>(),
            Some(("region".to_owned(), true, 3))
        );
    }
}
