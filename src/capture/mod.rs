//! Taking screenshots and sending them to the clipboard, disk and notifications.

pub mod geometry;
pub mod pointer;
mod portal;
pub mod windows;
#[cfg(feature = "x11")]
mod x11;

use std::cell::Cell;
use std::fmt;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use image::RgbaImage;

use crate::cli::CaptureMode;
use crate::i18n::{fill, tr};
use crate::output::{self, clipboard, command, notify, ocr, pin, save, toast::Toast};
use crate::overlay;
use crate::settings::{
    self, AFTER_SAVE_COMMAND, AUTO_SAVE, COPY_TO_CLIPBOARD, FILENAME_TEMPLATE, INCLUDE_POINTER,
    OCR_LANGUAGES, SHOW_NOTIFICATION,
};
use geometry::Rect;

/// How long the "Copied" / "Saved" toast stays up.
const TOAST_DURATION: Duration = Duration::from_millis(1200);
/// How long to wait for the toast to get focus before giving up on the clipboard.
const FOCUS_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Debug)]
pub enum CaptureError {
    /// The user (or a policy) refused the screenshot permission.
    Denied,
    /// No screenshot portal is installed or running.
    NoPortal,
    Portal(String),
    Decode(String),
    Save(String),
    /// Text recognition failed.
    Text(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::Denied => f.write_str(&tr(
                "MarkShot isn't allowed to take screenshots. Allow it in Settings → Apps → MarkShot, then try again.",
            )),
            CaptureError::NoPortal => f.write_str(&tr(
                "No screenshot service was found. Install xdg-desktop-portal and the one for your desktop (xdg-desktop-portal-gnome or xdg-desktop-portal-kde), then log out and back in.",
            )),
            CaptureError::Portal(e) => {
                f.write_str(&fill(&tr("The screenshot service failed: {}"), &[e]))
            }
            CaptureError::Decode(e) => {
                f.write_str(&fill(&tr("Could not read the screenshot: {}"), &[e]))
            }
            CaptureError::Save(e) => {
                f.write_str(&fill(&tr("Could not save the screenshot: {}"), &[e]))
            }
            CaptureError::Text(e) => f.write_str(&fill(&tr("Could not read the text: {}"), &[e])),
        }
    }
}

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Start a capture. Ignored if one is already running.
pub fn start(
    app: &adw::Application,
    settings: &gio::Settings,
    mode: CaptureMode,
    copy_only: bool,
    delay: u32,
) {
    let retry = (
        "app.capture",
        Some(crate::service::capture_param(mode, copy_only, delay)),
    );
    spawn(app, settings, retry, move |app, settings| async move {
        run(&app, &settings, mode, copy_only, delay).await
    });
}

/// Open the launcher: freeze the screen and let the user pick a region, a
/// screen or a window, the pointer and the delay. Ignored if a capture is
/// running.
pub fn launch(app: &adw::Application, settings: &gio::Settings) {
    spawn(
        app,
        settings,
        ("app.launcher", None),
        |app, settings| async move { run_launcher(&app, &settings).await },
    );
}

/// Run one capture job at a time, reporting failures. `retry` is the action
/// (and parameter) the failure notification's Try Again button runs.
fn spawn<F, Fut>(
    app: &adw::Application,
    settings: &gio::Settings,
    retry: (&'static str, Option<glib::Variant>),
    job: F,
) where
    F: FnOnce(adw::Application, gio::Settings) -> Fut + 'static,
    Fut: Future<Output = Result<(), CaptureError>> + 'static,
{
    if BUSY.replace(true) {
        return;
    }
    let app = app.clone();
    let settings = settings.clone();
    glib::spawn_future_local(async move {
        // Stay alive while no window is open (during the delay and the
        // portal call), even when not running in the background.
        let _hold = app.hold();
        let result = job(app.clone(), settings).await;
        BUSY.set(false);
        if let Err(err) = result {
            eprintln!("markshot: capture failed: {err}");
            notify::failed(&app, &err.to_string(), retry);
        }
    });
}

async fn run_launcher(
    app: &adw::Application,
    settings: &gio::Settings,
) -> Result<(), CaptureError> {
    let desktop = grab_desktop().await?;
    let windows = windows::list()
        .await
        .map(|windows| windows.into_iter().map(|w| w.rect).collect());
    let options = overlay::Options {
        default: overlay::Action::Capture,
        launcher: true,
        cursor: Some(pointer::Cursor::load()),
        windows,
        selection: None,
        markers: Default::default(),
    };
    match overlay::select_region(app, settings, desktop, options).await {
        None => Ok(()),
        Some(outcome) => finish_selection(app, settings, outcome).await,
    }
}

/// Select a region and copy the text in it (`--extract-text`). Ignored if a
/// capture is running.
pub fn extract_text(app: &adw::Application, settings: &gio::Settings) {
    spawn(
        app,
        settings,
        ("app.extract-text", None),
        |app, settings| async move {
            let desktop = grab_desktop().await?;
            let options = overlay::Options {
                default: overlay::Action::Text,
                launcher: false,
                cursor: None,
                windows: None,
                selection: None,
                markers: Default::default(),
            };
            match overlay::select_region(&app, &settings, desktop, options).await {
                None => Ok(()),
                Some(outcome) => finish_selection(&app, &settings, outcome).await,
            }
        },
    );
}

/// Recognise the text in `image` and put it on the clipboard.
async fn copy_text(
    app: &adw::Application,
    settings: &gio::Settings,
    image: RgbaImage,
) -> Result<(), CaptureError> {
    let toast = Toast::show(app);
    toast.set_message("edit-find-symbolic", &tr("Reading text…"));
    let text = match ocr::recognise(image, &settings.string(OCR_LANGUAGES)).await {
        Ok(text) => text,
        Err(err) => {
            toast.set_message("dialog-error-symbolic", &tr("Couldn't read the text"));
            toast.close_after(TOAST_DURATION);
            return Err(CaptureError::Text(err));
        }
    };
    if text.is_empty() {
        toast.set_message("dialog-information-symbolic", &tr("No text found"));
    } else if toast.wait_until_active(FOCUS_TIMEOUT).await {
        clipboard::copy_text(app, &text);
        toast.set_message("edit-copy-symbolic", &tr("Text copied to clipboard"));
    } else {
        eprintln!("markshot: the toast never got keyboard focus; clipboard not set");
        toast.set_message(
            "dialog-warning-symbolic",
            &tr("Couldn't copy: MarkShot didn't get focus"),
        );
    }
    toast.close_after(TOAST_DURATION);
    Ok(())
}

/// Deliver what the overlay produced.
async fn finish_selection(
    app: &adw::Application,
    settings: &gio::Settings,
    outcome: overlay::Outcome,
) -> Result<(), CaptureError> {
    match outcome {
        overlay::Outcome::Done(selected) if selected.action == overlay::Action::Text => {
            copy_text(app, settings, selected.image).await
        }
        overlay::Outcome::Done(selected) if selected.action == overlay::Action::Pin => {
            pin::show(app, &selected.image);
            Ok(())
        }
        overlay::Outcome::Done(selected) => {
            let copy_only = selected.action == overlay::Action::Copy;
            let toast = Toast::show(app);
            deliver(
                app,
                settings,
                toast,
                selected.image,
                copy_only,
                selected.copied,
            )
            .await
        }
        // Boxed: a delayed region opens the selection again (recursion).
        overlay::Outcome::Delayed(delayed) => Box::pin(capture_later(app, settings, delayed)).await,
        overlay::Outcome::PickWindow => desktop_picks_window(app, settings, false).await,
    }
}

/// Window capture where MarkShot can't find windows (Wayland without the
/// GNOME helper): the desktop's own screenshot tool lets the user pick one.
async fn desktop_picks_window(
    app: &adw::Application,
    settings: &gio::Settings,
    copy_only: bool,
) -> Result<(), CaptureError> {
    let png = match portal::screenshot_interactive().await {
        Ok(png) => png,
        // Closing the desktop's tool is a cancel, not a failure.
        Err(CaptureError::Denied) => return Ok(()),
        Err(err) => return Err(err),
    };
    let image = decode_png(png).await?;
    let toast = Toast::show(app);
    deliver(app, settings, toast, image, copy_only, false).await
}

/// Capture the window under the pointer (`Window`) or the focused one
/// (`ActiveWindow`) by cropping a screenshot to its frame. Falls back to the
/// desktop's picker where windows can't be found.
async fn capture_window(
    app: &adw::Application,
    settings: &gio::Settings,
    mode: CaptureMode,
    copy_only: bool,
) -> Result<(), CaptureError> {
    // Ask before grabbing; nothing of ours is on screen yet either way.
    let Some(list) = windows::list().await else {
        return desktop_picks_window(app, settings, copy_only).await;
    };
    let pointer_at = match mode {
        CaptureMode::Window => windows::pointer().await,
        _ => None,
    };
    let window = match (mode, pointer_at) {
        (CaptureMode::Window, Some((x, y))) => windows::at(&list, x, y),
        _ => windows::active(&list),
    };
    let Some(frame) = window.map(|w| w.rect) else {
        eprintln!("markshot: no window to capture; letting the desktop pick one");
        return desktop_picks_window(app, settings, copy_only).await;
    };

    let mut desktop = grab_desktop().await?;
    let Some(layout) = desktop_layout() else {
        return Err(CaptureError::Portal("no monitors".to_owned()));
    };
    let frame = frame.intersect(&layout);
    if frame.is_empty() {
        return desktop_picks_window(app, settings, copy_only).await;
    }
    let toast = Toast::show(app);
    if settings.boolean(INCLUDE_POINTER) {
        let cursor = pointer::Cursor::load();
        // The helper or X11 tell exactly; else wait for the toast to see it.
        let at = match pointer_at {
            Some(at) => Some(at),
            None => windows::pointer().await.or(toast.pointer().await),
        };
        match at {
            Some(at) => pointer::composite(&mut desktop, layout, at, &cursor),
            None => eprintln!("markshot: pointer position unknown; capturing without it"),
        }
    }
    let scale = native_scale(frame);
    let image = crop_logical(&desktop, layout, frame, scale).unwrap_or(desktop);
    deliver(app, settings, toast, image, copy_only, false).await
}

/// The scale of the monitor `rect` lies on, if it lies on one.
fn native_scale(rect: Rect) -> Option<f64> {
    let display = gdk::Display::default()?;
    display
        .monitors()
        .iter::<gdk::Monitor>()
        .filter_map(Result::ok)
        .find(|m| {
            let area = logical_rect(m);
            area.intersect(&rect) == rect
        })
        .map(|m| m.scale())
}

/// A delayed launcher capture: count down, grab the screen again and crop
/// the chosen area from the new image.
async fn capture_later(
    app: &adw::Application,
    settings: &gio::Settings,
    delayed: overlay::Delayed,
) -> Result<(), CaptureError> {
    if !overlay::countdown::run(app, delayed.delay).await {
        return Ok(());
    }
    let mut desktop = grab_desktop().await?;
    let cursor = settings
        .boolean(INCLUDE_POINTER)
        .then(pointer::Cursor::load);
    if delayed.reopen {
        // Show the new screenshot with the same area selected and the
        // markers drawn before the delay, to finish marking up.
        let options = overlay::Options {
            default: delayed.action,
            launcher: false,
            cursor,
            windows: None,
            selection: Some(delayed.rect),
            markers: delayed.markers,
        };
        return match overlay::select_region(app, settings, desktop, options).await {
            None => Ok(()),
            Some(outcome) => finish_selection(app, settings, outcome).await,
        };
    }
    let toast = Toast::show(app);
    draw_pointer(&mut desktop, &toast, cursor.as_ref()).await;
    let image = match desktop_layout() {
        Some(layout) => crop_logical(&desktop, layout, delayed.rect, delayed.scale),
        None => None,
    }
    .unwrap_or(desktop);
    let copy_only = delayed.action == overlay::Action::Copy;
    deliver(app, settings, toast, image, copy_only, false).await
}

async fn run(
    app: &adw::Application,
    settings: &gio::Settings,
    mode: CaptureMode,
    copy_only: bool,
    delay: u32,
) -> Result<(), CaptureError> {
    if !overlay::countdown::run(app, delay).await {
        return Ok(()); // cancelled during the countdown
    }
    if matches!(mode, CaptureMode::Window | CaptureMode::ActiveWindow) {
        return capture_window(app, settings, mode, copy_only).await;
    }

    // Grab first, then show any UI, so our windows never appear in the shot.
    let mut desktop = grab_desktop().await?;
    let cursor = settings
        .boolean(INCLUDE_POINTER)
        .then(pointer::Cursor::load);

    match mode {
        CaptureMode::Region => {
            let options = overlay::Options {
                default: if copy_only {
                    overlay::Action::Copy
                } else {
                    overlay::Action::Capture
                },
                launcher: false,
                cursor,
                windows: None,
                selection: None,
                markers: Default::default(),
            };
            match overlay::select_region(app, settings, desktop, options).await {
                None => Ok(()), // cancelled
                Some(outcome) => finish_selection(app, settings, outcome).await,
            }
        }
        CaptureMode::Monitor => {
            let toast = Toast::show(app);
            draw_pointer(&mut desktop, &toast, cursor.as_ref()).await;
            let monitor = toast.monitor().await;
            let image = crop_to_monitor(desktop, monitor.as_ref());
            deliver(app, settings, toast, image, copy_only, false).await
        }
        _ => {
            let toast = Toast::show(app);
            draw_pointer(&mut desktop, &toast, cursor.as_ref()).await;
            deliver(app, settings, toast, desktop, copy_only, false).await
        }
    }
}

/// Draw the pointer into `desktop` where the toast saw it (if wanted and known).
async fn draw_pointer(desktop: &mut RgbaImage, toast: &Toast, cursor: Option<&pointer::Cursor>) {
    let Some(cursor) = cursor else { return };
    let (Some(at), Some(layout)) = (toast.pointer().await, desktop_layout()) else {
        eprintln!("markshot: pointer position unknown; capturing without it");
        return;
    };
    pointer::composite(desktop, layout, at, cursor);
}

/// The logical area covered by all monitors (what a desktop screenshot shows).
pub fn desktop_layout() -> Option<Rect> {
    let display = gdk::Display::default()?;
    let monitors: Vec<Rect> = display
        .monitors()
        .iter::<gdk::Monitor>()
        .filter_map(Result::ok)
        .map(|m| logical_rect(&m))
        .collect();
    geometry::bounding_box(&monitors)
}

/// Save and/or copy `image` per the settings, then report the result in the
/// toast and a notification. `copied` means it is already on the clipboard.
async fn deliver(
    app: &adw::Application,
    settings: &gio::Settings,
    toast: Toast,
    image: RgbaImage,
    copy_only: bool,
    copied: bool,
) -> Result<(), CaptureError> {
    let copy = copy_only || settings.boolean(COPY_TO_CLIPBOARD);
    let save = !copy_only && settings.boolean(AUTO_SAVE);

    // Encode and write in the background while we handle the clipboard.
    let save_job = save.then(|| {
        let dir = output::save_dir(settings);
        let template = settings.string(FILENAME_TEMPLATE).to_string();
        let format = save::Format::from_settings(settings);
        let image = image.clone();
        gio::spawn_blocking(move || save::save(&image, &dir, &template, format))
    });

    let copied = if copied {
        true
    } else if copy && toast.wait_until_active(FOCUS_TIMEOUT).await {
        clipboard::copy(app, &clipboard::texture(&image));
        true
    } else {
        if copy {
            eprintln!("markshot: the toast never got keyboard focus; clipboard not set");
        }
        false
    };
    drop(image);

    let saved = match save_job {
        None => None,
        Some(job) => match job.await {
            Ok(Ok(path)) => Some(path),
            failure => {
                toast.set_message("dialog-error-symbolic", &tr("Couldn't save the screenshot"));
                toast.close_after(TOAST_DURATION);
                return Err(CaptureError::Save(match failure {
                    Ok(Err(err)) => err,
                    _ => "the save task crashed".to_owned(),
                }));
            }
        },
    };

    let (icon, text) = match (&saved, copied, copy) {
        (Some(_), true, _) => ("emblem-ok-symbolic", tr("Saved and copied to clipboard")),
        (Some(_), false, false) => ("emblem-ok-symbolic", tr("Screenshot saved")),
        (None, true, _) => ("edit-copy-symbolic", tr("Copied to clipboard")),
        (_, false, true) => (
            "dialog-warning-symbolic",
            tr("Couldn't copy: MarkShot didn't get focus"),
        ),
        (None, false, false) => ("emblem-ok-symbolic", tr("Done")),
    };
    toast.set_message(icon, &text);
    toast.close_after(TOAST_DURATION);

    if let Some(path) = &saved {
        settings::add_recent_capture(settings, path);
        if settings.boolean(SHOW_NOTIFICATION) {
            notify::saved(app, path, copied);
        }
        command::run_after_save(app, &settings.string(AFTER_SAVE_COMMAND), path);
    }
    Ok(())
}

/// Screenshot of the whole desktop.
async fn grab_desktop() -> Result<RgbaImage, CaptureError> {
    // On X11 the screen can be read directly: instant and no permission prompt.
    #[cfg(feature = "x11")]
    if x11::is_x11_session() {
        match gio::spawn_blocking(x11::grab_root).await {
            Ok(Ok(image)) => return Ok(image),
            Ok(Err(err)) => eprintln!("markshot: X11 capture failed, trying the portal: {err}"),
            Err(_) => eprintln!("markshot: X11 capture crashed, trying the portal"),
        }
    }

    let png = portal::screenshot().await?;
    decode_png(png).await
}

async fn decode_png(png: Vec<u8>) -> Result<RgbaImage, CaptureError> {
    gio::spawn_blocking(move || {
        image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .map(|img| img.to_rgba8())
            .map_err(|e| CaptureError::Decode(e.to_string()))
    })
    .await
    .map_err(|_| CaptureError::Decode("the decoder crashed".to_owned()))?
}

/// Crop a whole-desktop screenshot to one monitor.
fn crop_to_monitor(desktop: RgbaImage, monitor: Option<&gdk::Monitor>) -> RgbaImage {
    let Some(monitor) = monitor else {
        return desktop;
    };
    let Some(display) = gdk::Display::default() else {
        return desktop;
    };
    let monitors: Vec<Rect> = display
        .monitors()
        .iter::<gdk::Monitor>()
        .filter_map(Result::ok)
        .map(|m| logical_rect(&m))
        .collect();
    if monitors.len() < 2 {
        return desktop;
    }
    let Some(layout) = geometry::bounding_box(&monitors) else {
        return desktop;
    };
    crop_logical(
        &desktop,
        layout,
        logical_rect(monitor),
        Some(monitor.scale()),
    )
    .unwrap_or(desktop)
}

/// Crop the logical `rect` out of a screenshot of the whole `layout`,
/// resampling to the monitor's native size when `scale` is given (see
/// [`geometry::output_geometry`]). `None` if the area is empty.
pub fn crop_logical(
    desktop: &RgbaImage,
    layout: Rect,
    rect: Rect,
    scale: Option<f64>,
) -> Option<RgbaImage> {
    let (px, resize) = geometry::output_geometry(desktop.dimensions(), layout, rect, scale);
    if px.is_empty() {
        return None;
    }
    let cropped = image::imageops::crop_imm(
        desktop,
        px.x as u32,
        px.y as u32,
        px.width as u32,
        px.height as u32,
    )
    .to_image();
    Some(match resize {
        Some((w, h)) => {
            image::imageops::resize(&cropped, w, h, image::imageops::FilterType::CatmullRom)
        }
        None => cropped,
    })
}

/// A monitor's geometry in global logical coordinates.
pub fn logical_rect(monitor: &gdk::Monitor) -> Rect {
    let g = monitor.geometry();
    Rect::new(g.x(), g.y(), g.width(), g.height())
}
