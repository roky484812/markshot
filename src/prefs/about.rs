//! The About dialog.

use adw::prelude::*;

use crate::APP_ID;
use crate::i18n::tr;

const WEBSITE: &str = "https://github.com/roky484812/markshot";

/// Show About over the focused MarkShot window, or on its own.
pub fn present(app: &adw::Application) {
    let dialog = adw::AboutDialog::builder()
        .application_name("MarkShot")
        .application_icon(APP_ID)
        .version(env!("CARGO_PKG_VERSION"))
        .comments(tr("Capture, annotate and share screenshots"))
        .developer_name("Hasanuzzaman Roky")
        .developers(["Hasanuzzaman Roky"])
        .copyright("© 2026 Hasanuzzaman Roky")
        .license_type(gtk::License::MitX11)
        .website(WEBSITE)
        .issue_url(format!("{WEBSITE}/issues"))
        .build();
    dialog.present(app.active_window().as_ref());
}
