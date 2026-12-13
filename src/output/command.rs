//! Run the user's command after a screenshot is saved (`after-save-command`),
//! e.g. an upload script. `%f` is replaced by the file's path; the first
//! line the command prints (such as a link) is shown in a notification.

use std::ffi::OsString;
use std::path::Path;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::APP_ID;
use crate::i18n::{fill, tr};

/// Start `template` for `path` without waiting for it.
pub fn run_after_save(app: &adw::Application, template: &str, path: &Path) {
    let template = template.trim();
    if template.is_empty() {
        return;
    }
    let argv = match expand(template, path) {
        Ok(argv) => argv,
        Err(err) => {
            report(
                app,
                Err(fill(&tr("the command can't be read: {}"), &[&err])),
            );
            return;
        }
    };
    let app = app.clone();
    glib::spawn_future_local(async move {
        let result = run(&argv).await;
        if let Err(err) = &result {
            eprintln!("markshot: after-save command failed: {err}");
        }
        report(&app, result);
    });
}

/// Split `template` like a shell would (quotes, no variables) and put the
/// path where `%f` is, or at the end when there's no `%f`. The path is one
/// argument, never parsed by a shell.
pub fn expand(template: &str, path: &Path) -> Result<Vec<OsString>, String> {
    let words = glib::shell_parse_argv(template).map_err(|e| e.to_string())?;
    let mut has_placeholder = false;
    let mut argv: Vec<OsString> = words
        .iter()
        .map(|word| {
            let word = word.to_string_lossy();
            if word.contains("%f") {
                has_placeholder = true;
                let mut out = OsString::new();
                let mut parts = word.split("%f");
                if let Some(first) = parts.next() {
                    out.push(first);
                }
                for part in parts {
                    out.push(path.as_os_str());
                    out.push(part);
                }
                out
            } else {
                OsString::from(word.into_owned())
            }
        })
        .collect();
    if !has_placeholder {
        argv.push(path.as_os_str().to_owned());
    }
    Ok(argv)
}

/// Run `argv`; Ok(first line of output) or Err(why).
async fn run(argv: &[OsString]) -> Result<String, String> {
    let args: Vec<&std::ffi::OsStr> = argv.iter().map(OsString::as_os_str).collect();
    let process = gio::Subprocess::newv(
        &args,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|e| e.to_string())?;
    let (stdout, stderr) = process
        .communicate_utf8_future(None)
        .await
        .map_err(|e| e.to_string())?;
    let first = |text: Option<glib::GString>| {
        text.as_deref()
            .and_then(|s| s.lines().find(|l| !l.trim().is_empty()))
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    if process.is_successful() {
        Ok(first(stdout))
    } else {
        let why = first(stderr);
        Err(if why.is_empty() {
            fill(
                &tr("it exited with status {}"),
                &[&process.exit_status().to_string()],
            )
        } else {
            why
        })
    }
}

/// Tell the user how the command went. Silent success stays silent.
fn report(app: &adw::Application, result: Result<String, String>) {
    let notification = match result {
        Ok(line) if line.is_empty() => return,
        Ok(line) => {
            let notification = gio::Notification::new(&tr("Command finished"));
            notification.set_body(Some(&line));
            if is_link(&line) {
                let target = line.to_variant();
                notification.set_default_action_and_target_value("app.open-uri", Some(&target));
                notification.add_button_with_target_value(
                    &tr("Open"),
                    "app.open-uri",
                    Some(&target),
                );
            }
            notification
        }
        Err(why) => {
            let notification = gio::Notification::new(&tr("The command after saving failed"));
            notification.set_body(Some(&why));
            notification
        }
    };
    notification.set_icon(&gio::ThemedIcon::new(APP_ID));
    app.send_notification(Some("command"), &notification);
}

fn is_link(text: &str) -> bool {
    (text.starts_with("https://") || text.starts_with("http://"))
        && !text.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(argv: Vec<OsString>) -> Vec<String> {
        argv.into_iter().map(|a| a.into_string().unwrap()).collect()
    }

    #[test]
    fn placeholder_becomes_one_argument() {
        let path = Path::new("/home/me/Shots/a b'; rm -rf ~.png");
        assert_eq!(
            strings(expand("upload --file=%f 'two words'", path).unwrap()),
            [
                "upload",
                "--file=/home/me/Shots/a b'; rm -rf ~.png",
                "two words"
            ]
        );
    }

    #[test]
    fn path_goes_last_without_placeholder() {
        let path = Path::new("/tmp/x.png");
        assert_eq!(
            strings(expand("curl -F", path).unwrap()),
            ["curl", "-F", "/tmp/x.png"]
        );
    }

    #[test]
    fn unbalanced_quotes_are_an_error() {
        assert!(expand("upload 'oops", Path::new("/x.png")).is_err());
    }

    #[test]
    fn links_are_recognised() {
        assert!(is_link("https://example.com/i/abc.png"));
        assert!(!is_link("Uploaded to https://example.com"));
        assert!(!is_link("done"));
    }
}
