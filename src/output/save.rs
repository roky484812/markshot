//! Encoding and writing captures to disk.

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ImageEncoder, RgbaImage};

use super::filename::{self, Timestamp};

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

/// Save `image` as PNG in `dir` using the filename `template`; returns the path written.
///
/// Blocking: call from `gio::spawn_blocking`.
pub fn save_png(image: &RgbaImage, dir: &Path, template: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let path = filename::unique_path(dir, template, &Timestamp::now(), "png");

    // Write to a temporary name first so a half-written file never appears.
    let partial = path.with_extension("png.part");
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&partial)
            .map_err(|e| format!("cannot write {}: {e}", partial.display()))?;
        let mut writer = BufWriter::new(file);
        encode_png(image, &mut writer).map_err(|e| format!("cannot encode PNG: {e}"))?;
        writer
            .flush()
            .map_err(|e| format!("cannot write {}: {e}", partial.display()))?;
        std::fs::rename(&partial, &path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result.map(|()| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_png_round_trips() {
        let dir = std::env::temp_dir().join(format!("markshot-save-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let mut img = RgbaImage::new(3, 2);
        img.put_pixel(1, 1, image::Rgba([10, 20, 30, 255]));

        let first = save_png(&img, &dir, "shot").unwrap();
        let second = save_png(&img, &dir, "shot").unwrap();
        assert_eq!(first, dir.join("shot.png"));
        assert_eq!(second, dir.join("shot_1.png"));

        let loaded = image::open(&first).unwrap().to_rgba8();
        assert_eq!(loaded, img);
        assert!(!dir.join("shot.png.part").exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
