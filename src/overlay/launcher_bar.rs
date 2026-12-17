//! The launcher panel at the bottom of the screen (`markshot --launcher`):
//! what to capture, the pointer and delay options, and Capture / Copy / Close.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use super::Action;
use crate::i18n::{fill, tr};
use crate::output::ocr;

/// Delay choices offered in the launcher, in seconds.
const DELAY_CHOICES: [u32; 6] = [0, 1, 2, 3, 5, 10];

fn delay_label(seconds: u32) -> String {
    match seconds {
        0 => tr("No delay"),
        n => fill(
            &gettextrs::ngettext("{} second", "{} seconds", n),
            &[&n.to_string()],
        ),
    }
}

/// What the launcher captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    /// A rectangle the user drags.
    Region,
    /// One whole monitor, picked with a click.
    Screen,
    /// One window, picked with a click.
    Window,
}

impl LaunchMode {
    /// Identifier stored in the `launcher-mode` setting.
    pub fn id(self) -> &'static str {
        match self {
            LaunchMode::Region => "region",
            LaunchMode::Screen => "screen",
            LaunchMode::Window => "window",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "screen" => LaunchMode::Screen,
            "window" => LaunchMode::Window,
            _ => LaunchMode::Region,
        }
    }
}

/// What a panel control asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherEvent {
    Mode(LaunchMode),
    Pointer(bool),
    Delay(u32),
    Accept(Action),
    Close,
}

pub struct LauncherBar {
    pub root: gtk::Box,
    region: gtk::ToggleButton,
    screen: gtk::ToggleButton,
    window: gtk::ToggleButton,
    pointer: gtk::ToggleButton,
    delay: gtk::DropDown,
    delays: Vec<u32>,
    capture: adw::ButtonContent,
    /// Set while `sync` updates the controls, so they don't echo events back.
    syncing: Rc<Cell<bool>>,
}

impl LauncherBar {
    /// Build the panel. `delay` is the current delay (it is added to the menu
    /// if Preferences set a value the menu doesn't offer). Without
    /// `windows_known`, Window hands over to the desktop's own picker.
    pub fn new(
        delay: u32,
        windows_known: bool,
        on_event: impl Fn(LauncherEvent) + 'static,
    ) -> Self {
        let on_event = Rc::new(on_event);
        let syncing = Rc::new(Cell::new(false));
        let emit = {
            let syncing = Rc::clone(&syncing);
            move |event| {
                if !syncing.get() {
                    on_event(event);
                }
            }
        };
        let emit = Rc::new(emit);

        let mode_button = |icon: &str, label: &str, tooltip: &str, mode: LaunchMode| {
            let button = gtk::ToggleButton::builder()
                .child(
                    &adw::ButtonContent::builder()
                        .icon_name(icon)
                        .label(label)
                        .build(),
                )
                .tooltip_text(tooltip)
                .focusable(false)
                .focus_on_click(false)
                .css_classes(["flat"])
                .build();
            let emit = Rc::clone(&emit);
            button.connect_toggled(move |button| {
                if button.is_active() {
                    emit(LauncherEvent::Mode(mode));
                }
            });
            button
        };
        let region = mode_button(
            "markshot-region-symbolic",
            tr("Region").as_str(),
            tr("Drag to select an area (Alt+R)").as_str(),
            LaunchMode::Region,
        );
        let screen = mode_button(
            "video-display-symbolic",
            tr("Screen").as_str(),
            tr("Click a screen to capture it (Alt+S)").as_str(),
            LaunchMode::Screen,
        );
        screen.set_group(Some(&region));
        let window = mode_button(
            "focus-windows-symbolic",
            tr("Window").as_str(),
            &if windows_known {
                tr("Click a window to capture it (Alt+W)")
            } else {
                tr("Pick a window with the desktop's screenshot tool (Alt+W)")
            },
            LaunchMode::Window,
        );
        window.set_group(Some(&region));

        let pointer = gtk::ToggleButton::builder()
            .child(
                &adw::ButtonContent::builder()
                    .icon_name("input-mouse-symbolic")
                    .label(tr("Pointer"))
                    .build(),
            )
            .tooltip_text(tr("Include the mouse pointer (Alt+P)"))
            .focusable(false)
            .focus_on_click(false)
            .css_classes(["flat"])
            .build();
        {
            let emit = Rc::clone(&emit);
            pointer.connect_toggled(move |button| emit(LauncherEvent::Pointer(button.is_active())));
        }

        let mut delays = DELAY_CHOICES.to_vec();
        if !delays.contains(&delay) {
            delays.push(delay);
            delays.sort_unstable();
        }
        let labels: Vec<String> = delays.iter().map(|&s| delay_label(s)).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let delay_menu = gtk::DropDown::from_strings(&labels);
        delay_menu.set_tooltip_text(Some(
            "Wait before capturing: the screen is captured again after the countdown, \
             without markers",
        ));
        delay_menu.set_focusable(false);
        delay_menu.add_css_class("flat");
        {
            let emit = Rc::clone(&emit);
            let delays = delays.clone();
            delay_menu.connect_selected_notify(move |menu| {
                if let Some(&seconds) = delays.get(menu.selected() as usize) {
                    emit(LauncherEvent::Delay(seconds));
                }
            });
        }

        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text(tr("Close (Esc)"))
            .focusable(false)
            .focus_on_click(false)
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .build();
        {
            let emit = Rc::clone(&emit);
            close.connect_clicked(move |_| emit(LauncherEvent::Close));
        }

        let options = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(4)
            .build();
        options.append(&region);
        options.append(&screen);
        options.append(&window);
        options.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        options.append(&pointer);
        options.append(&delay_menu);
        let spacer = gtk::Box::builder().hexpand(true).build();
        options.append(&spacer);
        options.append(&close);

        let capture_content = adw::ButtonContent::builder()
            .icon_name("camera-photo-symbolic")
            .label(tr("Capture"))
            .build();
        let capture = gtk::Button::builder()
            .child(&capture_content)
            .tooltip_text(tr("Capture and save (Enter)"))
            .focusable(false)
            .focus_on_click(false)
            .css_classes(["pill", "suggested-action"])
            .build();
        {
            let emit = Rc::clone(&emit);
            capture.connect_clicked(move |_| emit(LauncherEvent::Accept(Action::Capture)));
        }
        let copy = gtk::Button::builder()
            .child(
                &adw::ButtonContent::builder()
                    .icon_name("edit-copy-symbolic")
                    .label(tr("Copy"))
                    .build(),
            )
            .tooltip_text(tr("Copy to the clipboard without saving (Ctrl+C)"))
            .focusable(false)
            .focus_on_click(false)
            .css_classes(["pill"])
            .build();
        {
            let emit = Rc::clone(&emit);
            copy.connect_clicked(move |_| emit(LauncherEvent::Accept(Action::Copy)));
        }
        let actions = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(10)
            .halign(gtk::Align::Center)
            .build();
        actions.append(&capture);
        actions.append(&copy);
        let extra = |icon: &str, tooltip: String, action: Action| {
            let button = gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(tooltip)
                .focusable(false)
                .focus_on_click(false)
                .css_classes(["circular"])
                .valign(gtk::Align::Center)
                .build();
            let emit = Rc::clone(&emit);
            button.connect_clicked(move |_| emit(LauncherEvent::Accept(action)));
            actions.append(&button);
        };
        if ocr::available() {
            extra(
                "markshot-text-recognition-symbolic",
                tr("Copy the text in the selection (Ctrl+T)"),
                Action::Text,
            );
        }
        extra(
            "view-pin-symbolic",
            tr("Pin to the screen (Ctrl+P)"),
            Action::Pin,
        );

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .margin_bottom(PANEL_MARGIN)
            .css_classes(["markshot-action-bar", "markshot-launcher"])
            .build();
        root.append(&options);
        root.append(&actions);

        Self {
            root,
            region,
            screen,
            window,
            pointer,
            delay: delay_menu,
            delays,
            capture: capture_content,
            syncing,
        }
    }

    /// Show the current state without emitting events.
    pub fn sync(&self, mode: LaunchMode, pointer: bool, delay: u32) {
        self.syncing.set(true);
        match mode {
            LaunchMode::Region => self.region.set_active(true),
            LaunchMode::Screen => self.screen.set_active(true),
            LaunchMode::Window => self.window.set_active(true),
        }
        self.pointer.set_active(pointer);
        if let Some(index) = self.delays.iter().position(|&d| d == delay) {
            self.delay.set_selected(index as u32);
        }
        self.capture.set_label(&capture_label(delay));
        self.syncing.set(false);
    }
}

/// Space between the panel and the bottom of the screen.
pub const PANEL_MARGIN: i32 = 36;

fn capture_label(delay: u32) -> String {
    if delay == 0 {
        tr("Capture")
    } else {
        fill(&tr("Capture in {} s"), &[&delay.to_string()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_ids_round_trip() {
        for mode in [LaunchMode::Region, LaunchMode::Screen, LaunchMode::Window] {
            assert_eq!(LaunchMode::from_id(mode.id()), mode);
        }
        assert_eq!(LaunchMode::from_id("anything else"), LaunchMode::Region);
    }

    #[test]
    fn capture_label_mentions_the_delay() {
        assert_eq!(capture_label(0), "Capture");
        assert_eq!(capture_label(3), "Capture in 3 s");
    }
}
