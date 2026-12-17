//! Desktop notifications for finished and failed captures.

use std::io::Cursor;
use std::path::Path;

use adw::prelude::*;
use gtk::{gio, glib};
use image::RgbaImage;

use crate::APP_ID;
use crate::i18n::tr;

/// "Screenshot saved" with Open / Show in Folder buttons.
pub fn saved(app: &adw::Application, path: &Path, copied: bool) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let body = if copied {
        format!(
            "{name}\n{}",
            tr("Also copied to the clipboard: paste it with Ctrl+V.")
        )
    } else {
        format!("{name}\n{}", tr("Click to open it."))
    };
    let target = path.to_string_lossy().to_variant();

    let notification = gio::Notification::new(tr("Screenshot saved").as_str());
    notification.set_body(Some(&body));
    notification.set_icon(&gio::FileIcon::new(&gio::File::for_path(path)));
    notification.set_default_action_and_target_value("app.open-file", Some(&target));
    notification.add_button_with_target_value(tr("Open").as_str(), "app.open-file", Some(&target));
    notification.add_button_with_target_value(
        tr("Show in Folder").as_str(),
        "app.show-in-folder",
        Some(&target),
    );
    app.send_notification(Some("capture"), &notification);
}

/// A short message with what to do next underneath, shown with `picture`
/// (a thumbnail of the capture) or else MarkShot's icon.
pub fn info(app: &adw::Application, title: &str, hint: &str, picture: Option<&gio::BytesIcon>) {
    let notification = gio::Notification::new(title);
    notification.set_body(Some(hint));
    match picture {
        Some(picture) => notification.set_icon(picture),
        None => notification.set_icon(&gio::ThemedIcon::new(APP_ID)),
    }
    app.send_notification(Some("capture"), &notification);
}

/// A small PNG of `image` to show in a notification.
pub fn thumbnail(image: &RgbaImage) -> Option<gio::BytesIcon> {
    const SIZE: u32 = 256;
    let (width, height) = image.dimensions();
    let scale = (f64::from(SIZE) / f64::from(width.max(height).max(1))).min(1.0);
    let small = image::imageops::thumbnail(
        image,
        ((f64::from(width) * scale).round() as u32).max(1),
        ((f64::from(height) * scale).round() as u32).max(1),
    );
    let mut png = Vec::new();
    small
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(gio::BytesIcon::new(&glib::Bytes::from_owned(png)))
}

/// A capture failed. Try Again runs `retry` (a detailed app action).
pub fn failed(app: &adw::Application, message: &str, retry: (&str, Option<gtk::glib::Variant>)) {
    let notification = gio::Notification::new(tr("Screenshot failed").as_str());
    notification.set_body(Some(message));
    notification.set_icon(&gio::ThemedIcon::new(APP_ID));
    let (action, target) = retry;
    notification.add_button_with_target_value(tr("Try Again").as_str(), action, target.as_ref());
    app.send_notification(Some("capture"), &notification);
}

/// Open a file with its default application.
pub fn open_file(path: &Path) {
    let uri = gio::File::for_path(path).uri();
    if let Err(err) = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE) {
        eprintln!("markshot: could not open {}: {err}", path.display());
    }
}

/// Show a file selected in the file manager (`org.freedesktop.FileManager1`),
/// falling back to opening its folder.
pub fn show_in_folder(app: &adw::Application, path: &Path) {
    let uri = gio::File::for_path(path).uri();
    let fallback = path.parent().map(Path::to_path_buf);
    let Some(connection) = app.dbus_connection() else {
        if let Some(dir) = fallback {
            open_file(&dir);
        }
        return;
    };
    connection.call(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
        "ShowItems",
        Some(&(vec![uri.to_string()], "").to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        3000,
        gio::Cancellable::NONE,
        move |result| {
            if result.is_err()
                && let Some(dir) = &fallback
            {
                open_file(dir);
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_is_small_png() {
        let image = RgbaImage::new(1920, 1080);
        let icon = thumbnail(&image).expect("a thumbnail");
        let png = icon.bytes();
        let small = image::load_from_memory(&png).unwrap();
        assert_eq!((small.width(), small.height()), (256, 144));
    }
}
