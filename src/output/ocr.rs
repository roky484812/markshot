//! Text recognition with `tesseract` (the package depends on `tesseract-ocr`;
//! builds from source may lack it).

use std::ffi::OsStr;
use std::path::PathBuf;

use gtk::{gio, glib};
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};

use crate::i18n::{fill, tr};

/// Screens show text at ~96 dpi; tesseract reads best at ~300 dpi, so small
/// captures are scaled up by this much first.
const UPSCALE: u32 = 3;
/// Don't scale up images that are already this wide or tall.
const UPSCALE_LIMIT: u32 = 2000;

/// The tesseract program, if installed.
fn program() -> Option<PathBuf> {
    glib::find_program_in_path("tesseract")
}

/// Whether text recognition can be offered.
pub fn available() -> bool {
    program().is_some()
}

/// Recognise the text in `image`. `languages` is tesseract's `-l` value
/// (`eng`, `eng+deu` …); empty uses tesseract's default.
pub async fn recognise(image: RgbaImage, languages: &str) -> Result<String, String> {
    let program = program().ok_or_else(|| tr("tesseract isn't installed."))?;

    let input = temp_path();
    let write_to = input.clone();
    gio::spawn_blocking(move || prepare(image).save(&write_to))
        .await
        .map_err(|_| tr("preparing the image crashed."))?
        .map_err(|e| e.to_string())?;

    let mut argv: Vec<&OsStr> = vec![program.as_os_str(), input.as_os_str(), OsStr::new("stdout")];
    let languages = languages.trim();
    if !languages.is_empty() {
        argv.extend([OsStr::new("-l"), OsStr::new(languages)]);
    }
    let result = run(&argv).await;
    let _ = std::fs::remove_file(&input);
    result.map(|text| clean(&text))
}

async fn run(argv: &[&OsStr]) -> Result<String, String> {
    let process = gio::Subprocess::newv(
        argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|e| e.to_string())?;
    let (stdout, stderr) = process
        .communicate_utf8_future(None)
        .await
        .map_err(|e| e.to_string())?;
    if process.is_successful() {
        Ok(stdout.map(|s| s.to_string()).unwrap_or_default())
    } else {
        let why = stderr
            .as_deref()
            .and_then(|s| s.lines().rfind(|l| !l.trim().is_empty()))
            .unwrap_or("")
            .trim()
            .to_owned();
        Err(fill(&tr("tesseract failed: {}"), &[&why]))
    }
}

/// A private file for the image (the runtime dir is only readable by us).
fn temp_path() -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    glib::user_runtime_dir().join(format!(
        "markshot-ocr-{}-{}.png",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Greyscale, flattened onto white and scaled up when small: what tesseract
/// reads best.
fn prepare(image: RgbaImage) -> image::GrayImage {
    let mut flat = image;
    for pixel in flat.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for c in 0..3 {
            pixel[c] = ((u32::from(pixel[c]) * alpha + 255 * (255 - alpha)) / 255) as u8;
        }
        pixel[3] = 255;
    }
    let grey = DynamicImage::ImageRgba8(flat).into_luma8();
    let (width, height) = grey.dimensions();
    if width.max(height) >= UPSCALE_LIMIT {
        return grey;
    }
    image::imageops::resize(
        &grey,
        width * UPSCALE,
        height * UPSCALE,
        FilterType::CatmullRom,
    )
}

/// Tidy tesseract's output: no form feeds or trailing spaces, at most one
/// blank line in a row, nothing around the text.
pub fn clean(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches(['\x0c', ' ', '\t', '\r']);
        if line.is_empty() && out.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        out.push(line);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_tidies_tesseract_output() {
        assert_eq!(
            clean("Hello  \nworld\n\n\n\nNext\n\x0c"),
            "Hello\nworld\n\nNext"
        );
        assert_eq!(clean("\n\n \x0c"), "");
        assert_eq!(clean("  indented"), "  indented");
    }

    #[test]
    fn prepare_scales_small_images_and_flattens_alpha() {
        let mut img = RgbaImage::new(10, 4);
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0])); // transparent → white
        let grey = prepare(img);
        assert_eq!(grey.dimensions(), (30, 12));
        assert_eq!(grey.get_pixel(0, 0)[0], 255);

        let big = prepare(RgbaImage::new(UPSCALE_LIMIT, 2));
        assert_eq!(big.dimensions(), (UPSCALE_LIMIT, 2));
    }
}
