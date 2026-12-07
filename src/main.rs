mod annotate;
mod app;
mod autostart;
mod capture;
mod cli;
mod output;
mod overlay;
mod prefs;
mod service;
mod settings;
mod shortcuts;
mod tray;

/// Application ID, shared by the desktop file, GSettings schema and D-Bus name.
pub const APP_ID: &str = "io.github.roky.MarkShot";

fn main() -> gtk::glib::ExitCode {
    let command = cli::parse();
    app::run(command)
}
