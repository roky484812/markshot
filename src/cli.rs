//! Command-line interface.
//!
//! The CLI is parsed in the process that was started (so `--help` and errors
//! work without a display), then turned into a [`Command`]. The application
//! forwards that command to the running instance as a GAction, so shortcuts
//! like `markshot --copy-region` reach the resident service instantly.

use std::path::PathBuf;

use clap::{ArgGroup, Parser};

/// What to capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    /// A rectangular region selected by the user.
    Region,
    /// All screens.
    Screen,
    /// The screen under the pointer.
    Monitor,
    /// The window under the cursor (or picked by the user).
    Window,
    /// The focused window.
    ActiveWindow,
}

impl CaptureMode {
    pub const ALL: [CaptureMode; 5] = [
        CaptureMode::Region,
        CaptureMode::Screen,
        CaptureMode::Monitor,
        CaptureMode::Window,
        CaptureMode::ActiveWindow,
    ];

    /// Stable identifier used in GActions and GSettings.
    pub fn id(self) -> &'static str {
        match self {
            CaptureMode::Region => "region",
            CaptureMode::Screen => "screen",
            CaptureMode::Monitor => "monitor",
            CaptureMode::Window => "window",
            CaptureMode::ActiveWindow => "active-window",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.id() == id)
    }

    /// Human-readable name, as shown in menus.
    pub fn label(self) -> &'static str {
        match self {
            CaptureMode::Region => "Rectangular Region",
            CaptureMode::Screen => "All Screens",
            CaptureMode::Monitor => "Current Screen",
            CaptureMode::Window => "Window Under Cursor",
            CaptureMode::ActiveWindow => "Active Window",
        }
    }
}

/// A request for the running MarkShot instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// No flags: open MarkShot's main UI.
    Open,
    /// Start the resident service only (used by autostart).
    Background,
    Launcher,
    Capture {
        mode: CaptureMode,
        copy_only: bool,
        delay: u32,
    },
    Editor(PathBuf),
    Preferences,
    ResetShortcuts,
    Quit,
}

#[derive(Debug, Parser)]
#[command(
    name = "markshot",
    version,
    about = "Capture, annotate and share screenshots",
    group(ArgGroup::new("action").multiple(false))
)]
struct Cli {
    /// Start the background service only (used at login)
    #[arg(long, group = "action")]
    background: bool,

    /// Open the MarkShot launcher overlay
    #[arg(long, group = "action")]
    launcher: bool,

    /// Select a rectangular region to capture
    #[arg(long, group = "action")]
    region: bool,

    /// Capture all screens
    #[arg(long, group = "action")]
    screen: bool,

    /// Capture the screen under the pointer
    #[arg(long, group = "action")]
    monitor: bool,

    /// Capture the window under the cursor
    #[arg(long, group = "action")]
    window: bool,

    /// Capture the focused window
    #[arg(long, group = "action")]
    active_window: bool,

    /// Select a region and copy it to the clipboard (no file is saved)
    #[arg(long, group = "action")]
    copy_region: bool,

    /// Copy the current screen to the clipboard (no file is saved)
    #[arg(long, group = "action")]
    copy_screen: bool,

    /// Open an image in the annotation editor
    #[arg(long, value_name = "FILE", group = "action")]
    editor: Option<PathBuf>,

    /// Open Preferences
    #[arg(long, group = "action")]
    preferences: bool,

    /// Remove MarkShot's keyboard shortcuts and restore GNOME's Print key
    #[arg(long, group = "action")]
    reset_shortcuts: bool,

    /// Quit the running MarkShot instance
    #[arg(long, group = "action")]
    quit: bool,

    /// Wait SECONDS before capturing
    #[arg(
        long,
        value_name = "SECONDS",
        default_value_t = 0,
        value_parser = clap::value_parser!(u32).range(0..=60)
    )]
    delay: u32,
}

impl Cli {
    fn into_command(self) -> Command {
        let capture = |mode, copy_only| Command::Capture {
            mode,
            copy_only,
            delay: self.delay,
        };

        if self.background {
            Command::Background
        } else if self.launcher {
            Command::Launcher
        } else if self.region {
            capture(CaptureMode::Region, false)
        } else if self.screen {
            capture(CaptureMode::Screen, false)
        } else if self.monitor {
            capture(CaptureMode::Monitor, false)
        } else if self.window {
            capture(CaptureMode::Window, false)
        } else if self.active_window {
            capture(CaptureMode::ActiveWindow, false)
        } else if self.copy_region {
            capture(CaptureMode::Region, true)
        } else if self.copy_screen {
            capture(CaptureMode::Monitor, true)
        } else if let Some(path) = &self.editor {
            // The running instance may have a different working directory.
            Command::Editor(std::path::absolute(path).unwrap_or_else(|_| path.clone()))
        } else if self.preferences {
            Command::Preferences
        } else if self.reset_shortcuts {
            Command::ResetShortcuts
        } else if self.quit {
            Command::Quit
        } else {
            Command::Open
        }
    }
}

/// Parse the process arguments. Exits with a usage message on error or `--help`.
pub fn parse() -> Command {
    Cli::parse().into_command()
}

/// Parse MarkShot arguments (without the program name), e.g. a shortcut's.
pub fn parse_args(args: &[&str]) -> Option<Command> {
    Cli::try_parse_from(std::iter::once("markshot").chain(args.iter().copied()))
        .ok()
        .map(Cli::into_command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_from(args: &[&str]) -> Result<Command, clap::Error> {
        Cli::try_parse_from(std::iter::once("markshot").chain(args.iter().copied()))
            .map(Cli::into_command)
    }

    #[test]
    fn no_arguments_opens_main_ui() {
        assert_eq!(parse_from(&[]).unwrap(), Command::Open);
    }

    #[test]
    fn capture_modes() {
        let cases = [
            ("--region", CaptureMode::Region, false),
            ("--screen", CaptureMode::Screen, false),
            ("--monitor", CaptureMode::Monitor, false),
            ("--window", CaptureMode::Window, false),
            ("--active-window", CaptureMode::ActiveWindow, false),
            ("--copy-region", CaptureMode::Region, true),
            ("--copy-screen", CaptureMode::Monitor, true),
        ];
        for (flag, mode, copy_only) in cases {
            assert_eq!(
                parse_from(&[flag]).unwrap(),
                Command::Capture {
                    mode,
                    copy_only,
                    delay: 0
                },
                "{flag}"
            );
        }
    }

    #[test]
    fn delay_is_passed_to_capture() {
        assert_eq!(
            parse_from(&["--delay", "5", "--screen"]).unwrap(),
            Command::Capture {
                mode: CaptureMode::Screen,
                copy_only: false,
                delay: 5
            }
        );
    }

    #[test]
    fn delay_is_limited_to_one_minute() {
        assert!(parse_from(&["--delay", "61", "--screen"]).is_err());
    }

    #[test]
    fn actions_are_mutually_exclusive() {
        assert!(parse_from(&["--region", "--screen"]).is_err());
        assert!(parse_from(&["--quit", "--background"]).is_err());
    }

    #[test]
    fn editor_path_is_made_absolute() {
        let Command::Editor(path) = parse_from(&["--editor", "shot.png"]).unwrap() else {
            panic!("expected editor command");
        };
        assert!(path.is_absolute());
        assert!(path.ends_with("shot.png"));
    }

    #[test]
    fn other_commands() {
        assert_eq!(parse_from(&["--background"]).unwrap(), Command::Background);
        assert_eq!(parse_from(&["--launcher"]).unwrap(), Command::Launcher);
        assert_eq!(
            parse_from(&["--preferences"]).unwrap(),
            Command::Preferences
        );
        assert_eq!(
            parse_from(&["--reset-shortcuts"]).unwrap(),
            Command::ResetShortcuts
        );
        assert_eq!(parse_from(&["--quit"]).unwrap(), Command::Quit);
    }

    #[test]
    fn parses_shortcut_arguments() {
        assert_eq!(parse_args(&["--launcher"]), Some(Command::Launcher));
        assert_eq!(parse_args(&["--bogus"]), None);
    }

    #[test]
    fn mode_ids_round_trip() {
        for mode in CaptureMode::ALL {
            assert_eq!(CaptureMode::from_id(mode.id()), Some(mode));
        }
        assert_eq!(CaptureMode::from_id("nope"), None);
    }
}
