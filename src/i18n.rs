//! Translations (gettext, text domain `markshot`).
//!
//! Mark text where it is shown with `tr("…")`. Text kept in a
//! `&'static str` (menu labels, tool names) is marked with `N_("…")` so
//! `make pot` finds it, and translated where it is shown with `tr(label)`.
//! Placeholders are written `{}` and filled in with `fill`.

/// The gettext text domain: `/usr/share/locale/<lang>/LC_MESSAGES/markshot.mo`.
pub const DOMAIN: &str = "markshot";

/// Load the translations for the user's language. Call once at start-up.
/// `MARKSHOT_LOCALE_DIR` overrides the folder (to try translations from the
/// source tree).
pub fn init() {
    let dir = std::env::var("MARKSHOT_LOCALE_DIR").unwrap_or_else(|_| "/usr/share/locale".into());
    // Failures only mean untranslated text.
    // SAFETY: called first thing in main, before any other thread exists.
    let _ = unsafe { gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "") };
    let _ = gettextrs::bindtextdomain(DOMAIN, dir);
    let _ = gettextrs::bind_textdomain_codeset(DOMAIN, "UTF-8");
    let _ = gettextrs::textdomain(DOMAIN);
}

/// The translation of `msgid`, or `msgid` itself.
pub fn tr(msgid: &str) -> String {
    gettextrs::gettext(msgid)
}

/// Mark text for translation without translating it yet.
#[allow(non_snake_case)]
pub const fn N_(msgid: &'static str) -> &'static str {
    msgid
}

/// Replace each `{}` in `template` with the next value.
pub fn fill(template: &str, values: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut values = values.iter();
    let mut rest = template;
    while let Some(at) = rest.find("{}") {
        out.push_str(&rest[..at]);
        out.push_str(values.next().copied().unwrap_or("{}"));
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_replaces_placeholders_in_order() {
        assert_eq!(
            fill("Saved {} to {}", &["a.png", "~/Pictures"]),
            "Saved a.png to ~/Pictures"
        );
        assert_eq!(fill("no placeholders", &["x"]), "no placeholders");
        assert_eq!(fill("{} and {}", &["one"]), "one and {}");
    }
}
