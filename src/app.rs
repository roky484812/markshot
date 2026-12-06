use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::APP_ID;

/// Build and run the MarkShot application.
pub fn run() -> glib::ExitCode {
    gio::resources_register_include!("markshot.gresource")
        .expect("compiled GResource bundle must be valid");

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| load_css());
    app.connect_activate(present_main_window);
    app.run()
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

fn present_main_window(app: &adw::Application) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }

    let status = adw::StatusPage::builder()
        .icon_name(APP_ID)
        .title("MarkShot")
        .description("Screenshot and annotation tool.\nCapture features arrive in the next phases.")
        .build();

    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&status));

    adw::ApplicationWindow::builder()
        .application(app)
        .title("MarkShot")
        .default_width(480)
        .default_height(400)
        .content(&content)
        .build()
        .present();
}
