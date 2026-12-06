mod app;

/// Application ID, shared by the desktop file, GSettings schema and D-Bus name.
pub const APP_ID: &str = "io.github.roky.MarkShot";

fn main() -> gtk::glib::ExitCode {
    app::run()
}
