//! A picture sent with a VRChat invite or invite request (VRChat Plus photo invites; batch 1201 D round 3, owner: "add a
//! picture button to be able to join picture(s) to a message").
//!
//! The chosen file is read here, on the Send press only, and made into what VRChat takes: one PNG of at most
//! [`MAX_SIDE`] pixels on its longer side and [`MAX_BYTES`] bytes (VRChat's own companion apps keep to those), made from
//! its pixels alone, so nothing of the file's metadata (a camera's place, its time, its maker) goes with it. The file itself
//! is never written. The PNG goes from this computer to VRChat with the account's own session, in the invite's request
//! ([`orbiters_core::vrchat_api::Client::invite_with_photo`]): through no Orbiters server and no relay. A copy is kept beside
//! the account's conversations here, for the bubble that shows what was sent.

use orbiters_i18n::tr;
use std::io::Cursor;
use std::path::{Path, PathBuf};

/// The longer side of the picture sent, at most.
pub const MAX_SIDE: u32 = 2000;
/// The PNG sent, at most.
pub const MAX_BYTES: usize = 10_000_000;
/// A file larger than this is not read at all.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;
/// The file kinds offered and read.
pub const KINDS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// Why a picture could not be made ready (in the person's language): nothing was sent.
pub fn problem_text(problem: Problem) -> String {
    match problem {
        Problem::Missing => tr("The picture is no longer where it was chosen.").into(),
        Problem::TooLarge => tr("The picture's file is too large (64 MB at most).").into(),
        Problem::NotPicture => tr("This file is not a picture N4N0 can read (PNG, JPEG or WebP).").into(),
        Problem::TooDetailed => tr("The picture stays over VRChat's 10 MB even made smaller.").into(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Missing,
    TooLarge,
    NotPicture,
    TooDetailed,
}

/// The file at `path` as the PNG VRChat takes: read (never written), its pixels only.
pub fn prepare(path: &Path) -> Result<Vec<u8>, Problem> {
    let size = std::fs::metadata(path).map_err(|_| Problem::Missing)?.len();
    if size > MAX_FILE {
        return Err(Problem::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|_| Problem::Missing)?;
    png_of(&bytes)
}

/// [`prepare`] of bytes in hand.
pub fn png_of(bytes: &[u8]) -> Result<Vec<u8>, Problem> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| Problem::NotPicture)?;
    // A small file that says it is enormous is refused before its pixels are made.
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let picture = reader.decode().map_err(|_| Problem::NotPicture)?;
    let (w, h) = (picture.width(), picture.height());
    if w == 0 || h == 0 {
        return Err(Problem::NotPicture);
    }
    let mut side = w.max(h).min(MAX_SIDE);
    for _ in 0..12 {
        let fitted = if w.max(h) > side { picture.resize(side, side, image::imageops::FilterType::Lanczos3) } else { picture.clone() };
        // Its pixels, in a new PNG: no text, no EXIF, no colour profile of the file's.
        let pixels = if fitted.color().has_alpha() { image::DynamicImage::ImageRgba8(fitted.to_rgba8()) } else { image::DynamicImage::ImageRgb8(fitted.to_rgb8()) };
        let mut out = Vec::new();
        pixels.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).map_err(|_| Problem::NotPicture)?;
        if out.len() <= MAX_BYTES {
            return Ok(out);
        }
        side = (side as f32 * 0.85) as u32;
        if side < 64 {
            break;
        }
    }
    Err(Problem::TooDetailed)
}

/// Where the copies of the pictures sent by `account` are kept (beside its conversations, `orbiters_core::social::file`).
pub fn kept_dir(account: &str) -> PathBuf {
    let log = orbiters_core::social::file(account);
    let name = log.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    log.with_file_name(format!("{name}-pictures"))
}

/// Keeps `png` (sent) in `dir`, named by its digest; its path, or `None` when it could not be written (the bubble then shows
/// no picture, the send stands).
pub fn keep(dir: &Path, png: &[u8]) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(png);
    let name: String = digest[..12].iter().map(|b| format!("{b:02x}")).collect();
    let path = dir.join(format!("{name}.png"));
    if path.is_file() {
        return Some(path);
    }
    std::fs::create_dir_all(dir).ok()?;
    let part = dir.join(format!("{name}.part"));
    std::fs::write(&part, png).ok()?;
    std::fs::rename(&part, &path).ok()?;
    Some(path)
}

/// Pictures pasted or dropped into the window wait here (as PNGs) until they are sent or taken away.
pub fn pending_dir() -> PathBuf {
    orbiters_core::paths::config_dir().join("social").join("pending-pictures")
}

/// Writes `rgba` (a pasted picture, `width` × `height`) as a PNG in `dir`; its path. Older ones left there (a day) go first.
pub fn save_pending(dir: &Path, width: u32, height: u32, rgba: Vec<u8>) -> Option<PathBuf> {
    let picture = image::RgbaImage::from_raw(width, height, rgba)?;
    std::fs::create_dir_all(dir).ok()?;
    if let Ok(read) = std::fs::read_dir(dir) {
        let day = std::time::Duration::from_secs(24 * 3600);
        for e in read.flatten() {
            if e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let path = dir.join(format!("pasted-{}.png", super::unix_ms()));
    picture.save_with_format(&path, image::ImageFormat::Png).ok()?;
    Some(path)
}

/// Whether `path` is one of [`pending_dir`]'s (the composer deletes those it no longer holds; never a file of the person's).
pub fn is_pending(dir: &Path, path: &Path) -> bool {
    path.parent() == Some(dir) && path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("pasted-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_with_text(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.add_text_chunk("GPSPosition".into(), "48.8584 N, 2.2945 E".into()).unwrap();
            let mut writer = enc.write_header().unwrap();
            let pixels: Vec<u8> = (0..w * h * 3).map(|i| (i % 251) as u8).collect();
            writer.write_image_data(&pixels).unwrap();
        }
        out
    }

    #[test]
    fn a_picture_goes_as_a_png_of_its_pixels_only() {
        let source = png_with_text(64, 48);
        assert!(source.windows(11).any(|w| w == b"GPSPosition"), "the made-up source carries a place");
        let sent = png_of(&source).unwrap();
        assert!(sent.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(!sent.windows(11).any(|w| w == b"GPSPosition"), "no text of the file's goes with it");
        let back = image::load_from_memory(&sent).unwrap();
        assert_eq!((back.width(), back.height()), (64, 48), "a small picture keeps its size");
    }

    #[test]
    fn a_large_picture_is_made_to_fit_vrchats_size() {
        let source = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(3000, 1500, image::Rgb([20, 120, 220])));
        let mut bytes = Vec::new();
        source.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg).unwrap();
        let back = image::load_from_memory(&png_of(&bytes).unwrap()).unwrap();
        assert_eq!((back.width(), back.height()), (2000, 1000));
    }

    #[test]
    fn what_is_no_picture_or_is_gone_is_said_and_nothing_is_written() {
        assert_eq!(png_of(b"not a picture at all"), Err(Problem::NotPicture));
        let dir = std::env::temp_dir().join(format!("orbiters-invite-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(prepare(&dir.join("gone.png")), Err(Problem::Missing));
        let file = dir.join("mine.png");
        let source = png_with_text(8, 8);
        std::fs::write(&file, &source).unwrap();
        prepare(&file).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), source, "the person's file is never written");
        let kept = keep(&dir.join("kept"), &png_of(&source).unwrap()).unwrap();
        assert_eq!(keep(&dir.join("kept"), &png_of(&source).unwrap()).unwrap(), kept, "the same picture is kept once");
        let pending = save_pending(&dir, 2, 2, vec![255; 16]).unwrap();
        assert!(is_pending(&dir, &pending) && !is_pending(&dir, &file), "only a pasted one is ever deleted by the composer");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
