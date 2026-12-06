//! Filename templates, e.g. `Screenshot_%Y%m%d_%H%M%S`.
//!
//! | Token | Meaning |
//! |---|---|
//! | `%Y` `%m` `%d` | year, month, day |
//! | `%H` `%M` `%S` | hour, minute, second |
//! | `%N` | counter: 1, 2, 3 … (next free number) |
//! | `%%` | a literal `%` |
//!
//! Unknown tokens are kept as typed.

use std::path::{Path, PathBuf};

/// Local date and time used to expand a template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Timestamp {
    pub fn now() -> Self {
        let now = gtk::glib::DateTime::now_local()
            .or_else(|_| gtk::glib::DateTime::now_utc())
            .expect("system clock must be readable");
        Self {
            year: now.year(),
            month: now.month() as u32,
            day: now.day_of_month() as u32,
            hour: now.hour() as u32,
            minute: now.minute() as u32,
            second: now.second() as u32,
        }
    }
}

pub const DEFAULT_TEMPLATE: &str = "Screenshot_%Y%m%d_%H%M%S";

/// Expand `template` with `time` and `counter`, and make it safe as a file name
/// (without extension).
pub fn expand(template: &str, time: &Timestamp, counter: u32) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut chars = template.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('Y') => out.push_str(&format!("{:04}", time.year)),
            Some('m') => out.push_str(&format!("{:02}", time.month)),
            Some('d') => out.push_str(&format!("{:02}", time.day)),
            Some('H') => out.push_str(&format!("{:02}", time.hour)),
            Some('M') => out.push_str(&format!("{:02}", time.minute)),
            Some('S') => out.push_str(&format!("{:02}", time.second)),
            Some('N') => out.push_str(&counter.to_string()),
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    sanitize(&out)
}

/// Replace characters that can't appear in a file name and trim whitespace.
fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        "Screenshot".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// First path in `dir` named after `template` with `extension` that doesn't exist yet.
///
/// With `%N` in the template the counter itself is incremented; otherwise
/// `_1`, `_2` … is appended on a clash.
pub fn unique_path(dir: &Path, template: &str, time: &Timestamp, extension: &str) -> PathBuf {
    unique_path_with(dir, template, time, extension, |p| p.exists())
}

fn unique_path_with(
    dir: &Path,
    template: &str,
    time: &Timestamp,
    extension: &str,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    let has_counter = template.contains("%N");
    for n in 1..=u32::MAX {
        let stem = if has_counter || n == 1 {
            expand(template, time, n)
        } else {
            format!("{}_{}", expand(template, time, n), n - 1)
        };
        let path = dir.join(format!("{stem}.{extension}"));
        if !exists(&path) {
            return path;
        }
    }
    unreachable!("ran out of file names")
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Timestamp = Timestamp {
        year: 2026,
        month: 12,
        day: 6,
        hour: 9,
        minute: 5,
        second: 3,
    };

    #[test]
    fn default_template() {
        assert_eq!(
            expand(DEFAULT_TEMPLATE, &T, 1),
            "Screenshot_20261206_090503"
        );
    }

    #[test]
    fn all_tokens() {
        assert_eq!(
            expand("%Y-%m-%d %H.%M.%S #%N 100%%", &T, 7),
            "2026-12-06 09.05.03 #7 100%"
        );
    }

    #[test]
    fn unknown_tokens_are_kept() {
        assert_eq!(expand("shot_%x_%", &T, 1), "shot_%x_%");
    }

    #[test]
    fn unsafe_characters_are_replaced() {
        assert_eq!(expand("a/b\\c\td", &T, 1), "a_b_c_d");
        assert_eq!(expand("  ..hidden  ", &T, 1), "hidden");
        assert_eq!(expand("   ", &T, 1), "Screenshot");
    }

    #[test]
    fn appends_suffix_on_clash() {
        let dir = Path::new("/shots");
        let taken = ["/shots/Shot.png", "/shots/Shot_1.png"];
        let path = unique_path_with(dir, "Shot", &T, "png", |p| {
            taken.iter().any(|t| Path::new(t) == p)
        });
        assert_eq!(path, Path::new("/shots/Shot_2.png"));
    }

    #[test]
    fn counter_token_increments() {
        let dir = Path::new("/shots");
        let taken = ["/shots/Shot 1.png", "/shots/Shot 2.png"];
        let path = unique_path_with(dir, "Shot %N", &T, "png", |p| {
            taken.iter().any(|t| Path::new(t) == p)
        });
        assert_eq!(path, Path::new("/shots/Shot 3.png"));
    }
}
