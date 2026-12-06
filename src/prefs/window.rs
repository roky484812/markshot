use adw::prelude::*;
use gtk::{gio, glib};

use crate::settings::{RUN_IN_BACKGROUND, SHOW_TRAY_ICON, START_ON_LOGIN};

const WIDGET_NAME: &str = "markshot-preferences";

/// Show the Preferences window, reusing it if it's already open.
pub fn present(app: &adw::Application, settings: &gio::Settings) {
    if let Some(window) = app
        .windows()
        .into_iter()
        .find(|w| w.widget_name() == WIDGET_NAME)
    {
        window.present();
        return;
    }
    build(app, settings).present();
}

fn build(app: &adw::Application, settings: &gio::Settings) -> adw::ApplicationWindow {
    let tray_banner = adw::Banner::builder()
        .title("The top-bar icon needs tray support: install the AppIndicator extension (gnome-shell-extension-appindicator) and log in again.")
        .revealed(false)
        .build();

    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.add_top_bar(&tray_banner);
    content.set_content(Some(&general_page(settings)));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("MarkShot Preferences")
        .default_width(560)
        .default_height(560)
        .content(&content)
        .build();
    window.set_widget_name(WIDGET_NAME);

    watch_tray_support(app, settings, &tray_banner);
    window
}

fn general_page(settings: &gio::Settings) -> adw::PreferencesPage {
    let show_tray = switch_row(
        settings,
        SHOW_TRAY_ICON,
        "Show in Top Bar",
        "Show the MarkShot icon with the capture menu in the top bar",
    );
    let top_bar = adw::PreferencesGroup::builder().title("Top Bar").build();
    top_bar.add(&show_tray);

    let start_on_login = switch_row(
        settings,
        START_ON_LOGIN,
        "Start on Login",
        "Start MarkShot in the background when you log in",
    );
    let run_in_background = switch_row(
        settings,
        RUN_IN_BACKGROUND,
        "Run in Background",
        "Keep running after closing windows, so shortcuts respond instantly and copied images stay on the clipboard",
    );
    let background = adw::PreferencesGroup::builder().title("Background").build();
    background.add(&start_on_login);
    background.add(&run_in_background);

    let page = adw::PreferencesPage::builder()
        .title("General")
        .icon_name("preferences-system-symbolic")
        .build();
    page.add(&top_bar);
    page.add(&background);
    page
}

fn switch_row(settings: &gio::Settings, key: &str, title: &str, subtitle: &str) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .build();
    settings.bind(key, &row, "active").build();
    row
}

/// Reveal the banner when the icon is enabled but no tray host
/// (`org.kde.StatusNotifierWatcher`) is running, e.g. on Debian GNOME without
/// the AppIndicator extension.
fn watch_tray_support(app: &adw::Application, settings: &gio::Settings, banner: &adw::Banner) {
    let Some(connection) = app.dbus_connection() else {
        return;
    };

    let update = {
        let banner = banner.downgrade();
        let settings = settings.clone();
        let connection = connection.clone();
        move || {
            let banner = banner.clone();
            let settings = settings.clone();
            let connection = connection.clone();
            glib::spawn_future_local(async move {
                let has_host = tray_host_running(&connection).await;
                if let Some(banner) = banner.upgrade() {
                    banner.set_revealed(settings.boolean(SHOW_TRAY_ICON) && !has_host);
                }
            });
        }
    };

    update();
    let on_setting = update.clone();
    let handler = settings.connect_changed(Some(SHOW_TRAY_ICON), move |_, _| on_setting());
    let subscription = connection.subscribe_to_signal(
        Some("org.freedesktop.DBus"),
        Some("org.freedesktop.DBus"),
        Some("NameOwnerChanged"),
        Some("/org/freedesktop/DBus"),
        Some("org.kde.StatusNotifierWatcher"),
        gio::DBusSignalFlags::NONE,
        move |_| update(),
    );

    // Disconnect when the window goes away (dropping the subscription unsubscribes).
    let settings = settings.clone();
    let handler = std::cell::Cell::new(Some(handler));
    let subscription = std::cell::Cell::new(Some(subscription));
    banner.connect_destroy(move |_| {
        if let Some(handler) = handler.take() {
            settings.disconnect(handler);
        }
        drop(subscription.take());
    });
}

async fn tray_host_running(connection: &gio::DBusConnection) -> bool {
    let reply = connection
        .call_future(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&("org.kde.StatusNotifierWatcher",).to_variant()),
            Some(glib::VariantTy::new("(b)").expect("valid type string")),
            gio::DBusCallFlags::NONE,
            1000,
        )
        .await;
    match reply {
        Ok(reply) => reply.get::<(bool,)>().is_some_and(|(owned,)| owned),
        // If we can't tell, don't nag.
        Err(_) => true,
    }
}
