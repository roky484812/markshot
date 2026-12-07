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
}
