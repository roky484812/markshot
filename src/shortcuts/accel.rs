//! GTK accelerator strings (`<Super><Shift>s`), parsed without needing a
//! display, so shortcuts can be compared and converted anywhere.

/// Modifier flags.
pub const SHIFT: u8 = 1;
pub const CONTROL: u8 = 2;
pub const ALT: u8 = 4;
pub const SUPER: u8 = 8;

/// A parsed accelerator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accel {
    pub mods: u8,
    /// The key's keysym name as written (`s`, `Print`, `F5`).
    pub key: String,
}

impl Accel {
    /// Parse a GTK accelerator. `None` for empty or malformed strings.
    pub fn parse(text: &str) -> Option<Self> {
        let mut rest = text.trim();
        let mut mods = 0;
        while let Some(after) = rest.strip_prefix('<') {
            let (name, tail) = after.split_once('>')?;
            mods |= match name.to_ascii_lowercase().as_str() {
                "shift" => SHIFT,
                "control" | "ctrl" | "ctl" | "primary" => CONTROL,
                "alt" | "mod1" => ALT,
                "super" | "mod4" | "meta" | "hyper" => SUPER,
                _ => return None,
            };
            rest = tail;
        }
        if rest.is_empty() || rest.contains(['<', '>']) {
            return None;
        }
        Some(Self {
            mods,
            key: rest.to_owned(),
        })
    }

    /// Whether two accelerators are the same keys (key names compare without
    /// case: `S` and `s` are one key).
    pub fn same_keys(&self, other: &Accel) -> bool {
        self.mods == other.mods && self.key.eq_ignore_ascii_case(&other.key)
    }

    /// The trigger format of the XDG shortcuts spec (GlobalShortcuts portal),
    /// e.g. `LOGO+SHIFT+s`.
    pub fn to_portal_trigger(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        for (flag, name) in [
            (CONTROL, "CTRL"),
            (ALT, "ALT"),
            (SHIFT, "SHIFT"),
            (SUPER, "LOGO"),
        ] {
            if self.mods & flag != 0 {
                parts.push(name);
            }
        }
        parts.push(&self.key);
        parts.join("+")
    }

    /// How the shortcut reads in a menu, e.g. `Super+Shift+S` or `Ctrl+Print`.
    pub fn to_label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (flag, name) in [
            (SUPER, "Super"),
            (CONTROL, "Ctrl"),
            (ALT, "Alt"),
            (SHIFT, "Shift"),
        ] {
            if self.mods & flag != 0 {
                parts.push(name.to_owned());
            }
        }
        let mut key = self.key.clone();
        if key.chars().count() == 1 {
            key = key.to_uppercase();
        } else if let Some(first) = key.get(..1) {
            // Keysym names like `space` or `Return`: capitalise the first letter.
            key = first.to_uppercase() + &key[1..];
        }
        parts.push(key);
        parts.join("+")
    }

    /// A key without modifiers that would stop normal typing (letters, digits,
    /// space, …). Keys like Print or F5 are fine alone.
    pub fn blocks_typing(&self) -> bool {
        let modified = self.mods & (CONTROL | ALT | SUPER) != 0;
        let mut chars = self.key.chars();
        let single = matches!((chars.next(), chars.next()), (Some(_), None));
        let typing_key = single
            || matches!(
                self.key.to_ascii_lowercase().as_str(),
                "space" | "return" | "tab" | "backspace" | "minus" | "equal" | "comma" | "period"
            );
        !modified && typing_key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gtk_accelerators() {
        assert_eq!(
            Accel::parse("<Super><Shift>s"),
            Some(Accel {
                mods: SUPER | SHIFT,
                key: "s".into()
            })
        );
        assert_eq!(
            Accel::parse("<Ctrl><Shift><Alt>R"),
            Some(Accel {
                mods: CONTROL | SHIFT | ALT,
                key: "R".into()
            })
        );
        assert_eq!(
            Accel::parse("Print"),
            Some(Accel {
                mods: 0,
                key: "Print".into()
            })
        );
        assert_eq!(Accel::parse("<Primary>c").unwrap().mods, CONTROL);
        assert_eq!(Accel::parse(""), None);
        assert_eq!(Accel::parse("<Shift>"), None);
        assert_eq!(Accel::parse("<Bogus>a"), None);
        assert_eq!(Accel::parse("<Shift"), None);
    }

    #[test]
    fn compares_keys_without_case_or_modifier_order() {
        let a = Accel::parse("<Super><Shift>s").unwrap();
        let b = Accel::parse("<Shift><Super>S").unwrap();
        assert!(a.same_keys(&b));
        assert!(!a.same_keys(&Accel::parse("<Super>s").unwrap()));
    }

    #[test]
    fn portal_triggers() {
        assert_eq!(
            Accel::parse("<Super><Shift>s").unwrap().to_portal_trigger(),
            "SHIFT+LOGO+s"
        );
        assert_eq!(
            Accel::parse("<Control>Print").unwrap().to_portal_trigger(),
            "CTRL+Print"
        );
    }

    #[test]
    fn menu_labels() {
        let label = |text| Accel::parse(text).unwrap().to_label();
        assert_eq!(label("<Shift><Super>s"), "Super+Shift+S");
        assert_eq!(label("<Control>Print"), "Ctrl+Print");
        assert_eq!(label("<Alt>space"), "Alt+Space");
        assert_eq!(label("Print"), "Print");
    }

    #[test]
    fn plain_typing_keys_are_rejected() {
        assert!(Accel::parse("a").unwrap().blocks_typing());
        assert!(Accel::parse("<Shift>a").unwrap().blocks_typing());
        assert!(Accel::parse("space").unwrap().blocks_typing());
        assert!(!Accel::parse("Print").unwrap().blocks_typing());
        assert!(!Accel::parse("F5").unwrap().blocks_typing());
        assert!(!Accel::parse("<Control>a").unwrap().blocks_typing());
    }
}
