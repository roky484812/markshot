//! Encoding and writing captures to disk.

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use gtk::gio;
use gtk::prelude::*;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::codecs::webp::WebPEncoder;
use image::{ImageEncoder, RgbaImage};

use super::filename::{self, Timestamp};
use crate::i18n::{fill, tr};
use crate::settings::{IMAGE_FORMAT, JPEG_QUALITY};

/// The file format captures are saved in (`image-format`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    /// Quality 1–100.
    Jpeg(u8),
    /// Lossless.
    Webp,
}

impl Format {
    pub fn from_settings(settings: &gio::Settings) -> Self {
        Self::parse(&settings.string(IMAGE_FORMAT), settings.int(JPEG_QUALITY))
    }

    fn parse(name: &str, quality: i32) -> Self {
        match name {
            "jpeg" => Format::Jpeg(quality.clamp(1, 100) as u8),
            "webp" => Format::Webp,
            _ => Format::Png,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg(_) => "jpg",
            Format::Webp => "webp",
        }
    }
}

/// Encode `image` as PNG. Uses fast compression: screenshots are large and the
/// user is waiting for the result.
pub fn encode_png(image: &RgbaImage, out: impl Write) -> image::ImageResult<()> {
    PngEncoder::new_with_quality(out, CompressionType::Fast, FilterType::Adaptive).write_image(
        image.as_raw(),
        image.width(),
        image.height(),
        image::ExtendedColorType::Rgba8,
    )
}

/// Encode `image` in `format`. JPEG has no transparency, so it gets RGB.
pub fn encode(image: &RgbaImage, format: Format, mut out: impl Write) -> image::ImageResult<()> {
    let (width, height) = image.dimensions();
    match format {
        Format::Png => encode_png(image, out),
        Format::Jpeg(quality) => {
            let rgb = image::DynamicImage::ImageRgba8(image.clone()).into_rgb8();
            JpegEncoder::new_with_quality(&mut out, quality).write_image(
                rgb.as_raw(),
                width,
                height,
                image::ExtendedColorType::Rgb8,
            )
        }
        Format::Webp => WebPEncoder::new_lossless(out).write_image(
            image.as_raw(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        ),
    }
}

/// Save `image` in `format` in `dir` using the filename `template`; returns
/// the path written.
///
/// Blocking: call from `gio::spawn_blocking`.
pub fn save(
    image: &RgbaImage,
    dir: &Path,
    template: &str,
    format: Format,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| explain(&e, dir))?;
    let path = filename::unique_path(dir, template, &Timestamp::now(), format.extension());

    // Write to a temporary name first so a half-written file never appears.
    let mut partial = path.clone().into_os_string();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&partial).map_err(|e| explain(&e, dir))?;
        let mut writer = BufWriter::new(file);
        encode(image, format, &mut writer).map_err(|e| match e {
            image::ImageError::IoError(e) => explain(&e, dir),
            e => fill(&tr("the image couldn't be encoded ({})"), &[&e.to_string()]),
        })?;
        writer.flush().map_err(|e| explain(&e, dir))?;
        std::fs::rename(&partial, &path).map_err(|e| explain(&e, dir))
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result.map(|()| path)
}

/// Say in plain words why writing into `dir` failed: the reason first (it
/// may be all a notification shows), the folder last.
fn explain(err: &std::io::Error, dir: &Path) -> String {
    use std::io::ErrorKind;
    let reason = match err.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
            tr("the disk is full. Free some space or choose another folder in Preferences.")
        }
        ErrorKind::PermissionDenied => {
            tr("MarkShot isn't allowed to write there. Choose another folder in Preferences.")
        }
        ErrorKind::ReadOnlyFilesystem => {
            tr("the drive is read-only. Choose another folder in Preferences.")
        }
        ErrorKind::NotADirectory => {
            tr("part of the folder's path is a file. Choose another folder in Preferences.")
        }
        _ => fill(&tr("writing failed ({})."), &[&err.to_string()]),
    };
    fill(&tr("{} Folder: {}"), &[&reason, &dir.display().to_string()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_common_write_failures() {
        use std::io::{Error, ErrorKind};
        let dir = Path::new("/media/usb");
        assert!(explain(&Error::from(ErrorKind::StorageFull), dir).contains("disk is full"));
        assert!(explain(&Error::from(ErrorKind::PermissionDenied), dir).contains("isn't allowed"));
        assert!(explain(&Error::from(ErrorKind::ReadOnlyFilesystem), dir).contains("read-only"));
    }

    #[test]
    fn unwritable_folder_is_explained() {
        // A file where the folder should be.
        let file = std::env::temp_dir().join(format!("markshot-notdir-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let err = save(
            &RgbaImage::new(1, 1),
            &file.join("sub"),
            "shot",
            Format::Png,
        )
        .unwrap_err();
        let _ = std::fs::remove_file(&file);
        assert!(
            err.contains("Choose another folder") || err.contains("failed"),
            "{err}"
        );
    }

    #[test]
    fn saved_png_round_trips() {
        let dir = std::env::temp_dir().join(format!("markshot-save-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let mut img = RgbaImage::new(3, 2);
        img.put_pixel(1, 1, image::Rgba([10, 20, 30, 255]));

        let first = save(&img, &dir, "shot", Format::Png).unwrap();
        let second = save(&img, &dir, "shot", Format::Png).unwrap();
        assert_eq!(first, dir.join("shot.png"));
        assert_eq!(second, dir.join("shot_1.png"));

        let loaded = image::open(&first).unwrap().to_rgba8();
        assert_eq!(loaded, img);
        assert!(!dir.join("shot.png.part").exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn formats_from_settings_values() {
        assert_eq!(Format::parse("png", 90), Format::Png);
        assert_eq!(Format::parse("jpeg", 90), Format::Jpeg(90));
        assert_eq!(Format::parse("jpeg", 500), Format::Jpeg(100));
        assert_eq!(Format::parse("webp", 90), Format::Webp);
        assert_eq!(Format::parse("bogus", 90), Format::Png);
        assert_eq!(Format::Jpeg(80).extension(), "jpg");
    }

    #[test]
    fn jpeg_and_webp_round_trip() {
        let dir = std::env::temp_dir().join(format!("markshot-format-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let img = RgbaImage::from_pixel(16, 8, image::Rgba([200, 40, 30, 255]));

        let webp = save(&img, &dir, "shot", Format::Webp).unwrap();
        assert_eq!(webp, dir.join("shot.webp"));
        assert_eq!(
            image::open(&webp).unwrap().to_rgba8(),
            img,
            "WebP is lossless"
        );

        let jpeg = save(&img, &dir, "shot", Format::Jpeg(95)).unwrap();
        assert_eq!(jpeg, dir.join("shot.jpg"));
        let loaded = image::open(&jpeg).unwrap().to_rgb8();
        assert_eq!(loaded.dimensions(), (16, 8));
        let [r, g, b] = loaded.get_pixel(8, 4).0;
        assert!(r.abs_diff(200) < 8 && g.abs_diff(40) < 8 && b.abs_diff(30) < 8);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
