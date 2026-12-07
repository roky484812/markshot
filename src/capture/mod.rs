//! Taking screenshots and sending them to the clipboard, disk and notifications.

pub mod geometry;
pub mod pointer;
mod portal;
#[cfg(feature = "x11")]
mod x11;

use std::cell::Cell;
use std::fmt;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use image::RgbaImage;

use crate::cli::CaptureMode;
use crate::output::{self, clipboard, notify, save, toast::Toast};
use crate::overlay;
use crate::settings::{
    AUTO_SAVE, COPY_TO_CLIPBOARD, FILENAME_TEMPLATE, INCLUDE_POINTER, SHOW_NOTIFICATION,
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
    Portal(String),
    Decode(String),
    Save(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::Denied => write!(
                f,
                "MarkShot isn't allowed to take screenshots. Allow it in Settings → Apps → MarkShot, then try again."
            ),
            CaptureError::Portal(e) => write!(f, "The screenshot service failed: {e}"),
            CaptureError::Decode(e) => write!(f, "Could not read the screenshot: {e}"),
            CaptureError::Save(e) => write!(f, "Could not save the screenshot: {e}"),
        }
    }
}

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Whether `mode` is implemented yet (window capture arrives in phase 7).
pub fn is_supported(mode: CaptureMode) -> bool {
    matches!(
        mode,
        CaptureMode::Region | CaptureMode::Screen | CaptureMode::Monitor
    )
}

/// Start a capture. Ignored if one is already running.
pub fn start(
    app: &adw::Application,
    settings: &gio::Settings,
    mode: CaptureMode,
    copy_only: bool,
    delay: u32,
) {
    spawn(app, settings, move |app, settings| async move {
        run(&app, &settings, mode, copy_only, delay).await
    });
}

/// Open the launcher: freeze the screen and let the user pick a region or a
/// screen, the pointer and the delay. Ignored if a capture is running.
pub fn launch(app: &adw::Application, settings: &gio::Settings) {
    spawn(app, settings, |app, settings| async move {
        run_launcher(&app, &settings).await
    });
}

/// Run one capture job at a time, reporting failures.
fn spawn<F, Fut>(app: &adw::Application, settings: &gio::Settings, job: F)
where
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
            notify::failed(&app, &err.to_string());
        }
    });
}

async fn run_launcher(
    app: &adw::Application,
    settings: &gio::Settings,
) -> Result<(), CaptureError> {
    let desktop = grab_desktop().await?;
    let options = overlay::Options {
        copy_mode: false,
        launcher: true,
        cursor: Some(pointer::Cursor::load()),
    };
    match overlay::select_region(app, settings, desktop, options).await {
        None => Ok(()),
        Some(outcome) => finish_selection(app, settings, outcome).await,
    }
}

/// Deliver what the overlay produced.
async fn finish_selection(
    app: &adw::Application,
    settings: &gio::Settings,
    outcome: overlay::Outcome,
) -> Result<(), CaptureError> {
    match outcome {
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
        overlay::Outcome::Delayed(delayed) => capture_later(app, settings, delayed).await,
    }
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

    // Grab first, then show any UI, so our windows never appear in the shot.
    let mut desktop = grab_desktop().await?;
    let cursor = settings
        .boolean(INCLUDE_POINTER)
        .then(pointer::Cursor::load);

    match mode {
        CaptureMode::Region => {
            let options = overlay::Options {
                copy_mode: copy_only,
                launcher: false,
                cursor,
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
        let image = image.clone();
        gio::spawn_blocking(move || save::save_png(&image, &dir, &template))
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
                toast.set_message("dialog-error-symbolic", "Couldn't save the screenshot");
                toast.close_after(TOAST_DURATION);
                return Err(CaptureError::Save(match failure {
                    Ok(Err(err)) => err,
                    _ => "the save task crashed".to_owned(),
                }));
            }
        },
    };

    let (icon, text) = match (&saved, copied, copy) {
        (Some(_), true, _) => ("emblem-ok-symbolic", "Saved and copied to clipboard"),
        (Some(_), false, false) => ("emblem-ok-symbolic", "Screenshot saved"),
        (None, true, _) => ("edit-copy-symbolic", "Copied to clipboard"),
        (_, false, true) => (
            "dialog-warning-symbolic",
            "Couldn't copy: MarkShot didn't get focus",
        ),
        (None, false, false) => ("emblem-ok-symbolic", "Done"),
    };
    toast.set_message(icon, text);
    toast.close_after(TOAST_DURATION);

    if let Some(path) = &saved
        && settings.boolean(SHOW_NOTIFICATION)
    {
        notify::saved(app, path, copied);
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
