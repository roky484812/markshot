//! Taking screenshots and sending them to the clipboard, disk and notifications.

pub mod geometry;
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
use crate::settings::{AUTO_SAVE, COPY_TO_CLIPBOARD, FILENAME_TEMPLATE, SHOW_NOTIFICATION};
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

/// Whether `mode` is implemented yet (the rest arrive in phases 3 and 6).
pub fn is_supported(mode: CaptureMode) -> bool {
    matches!(mode, CaptureMode::Screen | CaptureMode::Monitor)
}

/// Start a capture. Ignored if one is already running.
pub fn start(
    app: &adw::Application,
    settings: &gio::Settings,
    mode: CaptureMode,
    copy_only: bool,
    delay: u32,
) {
    if BUSY.replace(true) {
        return;
    }
    let app = app.clone();
    let settings = settings.clone();
    glib::spawn_future_local(async move {
        let result = run(&app, &settings, mode, copy_only, delay).await;
        BUSY.set(false);
        if let Err(err) = result {
            eprintln!("markshot: capture failed: {err}");
            notify::failed(&app, &err.to_string());
        }
    });
}

async fn run(
    app: &adw::Application,
    settings: &gio::Settings,
    mode: CaptureMode,
    copy_only: bool,
    delay: u32,
) -> Result<(), CaptureError> {
    if delay > 0 {
        glib::timeout_future_seconds(delay).await;
    }

    // Grab first, then show any UI, so the toast never appears in the shot.
    let desktop = grab_desktop().await?;
    let toast = Toast::show(app);

    let image = match mode {
        CaptureMode::Monitor => {
            let monitor = toast.monitor().await;
            crop_to_monitor(desktop, monitor.as_ref())
        }
        _ => desktop,
    };

    let copy = copy_only || settings.boolean(COPY_TO_CLIPBOARD);
    let save = !copy_only && settings.boolean(AUTO_SAVE);

    // Encode and write in the background while we handle the clipboard.
    let save_job = save.then(|| {
        let dir = output::save_dir(settings);
        let template = settings.string(FILENAME_TEMPLATE).to_string();
        let image = image.clone();
        gio::spawn_blocking(move || save::save_png(&image, &dir, &template))
    });

    let copied = if copy && toast.wait_until_active(FOCUS_TIMEOUT).await {
        clipboard::copy(app, &clipboard::texture(&image));
        true
    } else {
        if copy {
            eprintln!("markshot: the toast never got keyboard focus; clipboard not set");
        }
        false
    };

    let saved = match save_job {
        Some(job) => Some(
            job.await
                .map_err(|_| CaptureError::Save("the save task crashed".to_owned()))?
                .map_err(CaptureError::Save)?,
        ),
        None => None,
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

    let r = geometry::monitor_in_image(
        logical_rect(monitor),
        layout,
        desktop.width(),
        desktop.height(),
    );
    if r.is_empty() {
        return desktop;
    }
    let cropped = image::imageops::crop_imm(
        &desktop,
        r.x as u32,
        r.y as u32,
        r.width as u32,
        r.height as u32,
    )
    .to_image();

    // With mixed scales GNOME renders the whole desktop at the highest scale,
    // so a 100 % monitor next to a 125 % one comes out upscaled. Bring it
    // back to the monitor's real pixel size.
    let (native_w, native_h) = geometry::native_size(logical_rect(monitor), monitor.scale());
    if native_w.abs_diff(cropped.width()) > 1 || native_h.abs_diff(cropped.height()) > 1 {
        image::imageops::resize(
            &cropped,
            native_w,
            native_h,
            image::imageops::FilterType::CatmullRom,
        )
    } else {
        cropped
    }
}

fn logical_rect(monitor: &gdk::Monitor) -> Rect {
    let g = monitor.geometry();
    Rect::new(g.x(), g.y(), g.width(), g.height())
}
