//! Screenshot via `org.freedesktop.portal.Screenshot` (works on Wayland).

use std::cell::Cell;

use ashpd::desktop::screenshot::Screenshot;
use gtk::gio;
use gtk::prelude::*;

use super::CaptureError;
use crate::APP_ID;

thread_local! {
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
}

/// Tell the portal our app ID. Non-Flatpak apps must do this before their
/// first portal call, so permission prompts and the permission store use
/// "MarkShot" instead of an anonymous host app.
async fn ensure_registered() {
    if REGISTERED.get() {
        return;
    }
    let app_id = match ashpd::AppID::try_from(APP_ID) {
        Ok(id) => id,
        Err(err) => {
            eprintln!("markshot: invalid app ID for portal registration: {err}");
            return;
        }
    };
    match ashpd::register_host_app(app_id).await {
        Ok(()) => REGISTERED.set(true),
        // Older portals don't have the registry; they still work, just anonymously.
        Err(err) => {
            eprintln!("markshot: portal host registration failed (continuing): {err}");
            REGISTERED.set(true);
        }
    }
}

/// Take a non-interactive screenshot of the whole desktop and return the PNG bytes.
pub async fn screenshot() -> Result<Vec<u8>, CaptureError> {
    take(false).await
}

/// Let the desktop's own screenshot UI pick what to capture (e.g. a window,
/// where MarkShot can't find windows itself). Returns the PNG bytes.
pub async fn screenshot_interactive() -> Result<Vec<u8>, CaptureError> {
    take(true).await
}

async fn take(interactive: bool) -> Result<Vec<u8>, CaptureError> {
    ensure_registered().await;

    let request = Screenshot::request()
        .interactive(interactive)
        .modal(false)
        .send()
        .await
        .map_err(map_error)?;
    let shot = request.response().map_err(|err| match err {
        // GNOME's screenshot UI answers "other" when it is closed.
        ashpd::Error::Response(ashpd::desktop::ResponseError::Other) if interactive => {
            CaptureError::Denied
        }
        err => map_error(err),
    })?;

    let file = gio::File::for_uri(&shot.uri().to_string());
    let (bytes, _etag) = file
        .load_contents_future()
        .await
        .map_err(|err| CaptureError::Portal(format!("could not read the screenshot: {err}")))?;
    remove_portal_file(&file).await;
    Ok(bytes.to_vec())
}

/// The portal writes its own copy of every screenshot (GNOME puts it in
/// `~/Pictures/Screenshot-N.png`). Remove it so captures only end up where
/// MarkShot's settings say. As a safety net, only delete the file if it was
/// written in the last two minutes, i.e. it really is the one just created
/// for this request.
async fn remove_portal_file(file: &gio::File) {
    let Some(path) = file.path() else { return };
    let info = match file
        .query_info_future(
            gio::FILE_ATTRIBUTE_TIME_MODIFIED,
            gio::FileQueryInfoFlags::NONE,
            gtk::glib::Priority::LOW,
        )
        .await
    {
        Ok(info) => info,
        Err(_) => return,
    };
    let modified = info.attribute_uint64(gio::FILE_ATTRIBUTE_TIME_MODIFIED) as i64;
    let now = gtk::glib::real_time() / 1_000_000;
    if !(0..=120).contains(&(now - modified)) {
        return;
    }
    if let Err(err) = file.delete_future(gtk::glib::Priority::LOW).await {
        eprintln!("markshot: could not remove {}: {err}", path.display());
    }
}

fn map_error(err: ashpd::Error) -> CaptureError {
    match err {
        ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled) => CaptureError::Denied,
        ashpd::Error::PortalNotFound(_) => CaptureError::NoPortal,
        other if is_missing_service(&other.to_string()) => CaptureError::NoPortal,
        other => CaptureError::Portal(other.to_string()),
    }
}

/// D-Bus errors meaning nothing answers at the portal's name or interface.
fn is_missing_service(message: &str) -> bool {
    [
        "org.freedesktop.DBus.Error.ServiceUnknown",
        "org.freedesktop.DBus.Error.UnknownInterface",
        "org.freedesktop.DBus.Error.UnknownMethod",
        "org.freedesktop.DBus.Error.NameHasNoOwner",
    ]
    .iter()
    .any(|name| message.contains(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_portal_is_recognised() {
        assert!(is_missing_service(
            "org.freedesktop.DBus.Error.ServiceUnknown: The name is not activatable"
        ));
        assert!(!is_missing_service(
            "org.freedesktop.portal.Error.Failed: boom"
        ));
    }
}
