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

/// How a social message or invite goes out (shared by both the window's Social page and the overlay's Social sheet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendKind {
    /// VRChat invite request (carries a flat photo for VRChat Plus members).
    Request,
    /// VRChat invite into the current instance (carries a flat photo for VRChat Plus members).
    Invite,
    /// Orbiters end-to-end encrypted message (text only; no picture).
    OrbitersMessage,
    /// VRChat boop (no text and no picture).
    Boop,
}

/// An item considered for attaching to a social send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind<'a> {
    /// A flat image file on disk.
    FlatPhoto(&'a Path),
    /// A 3D capture / Gaussian splat session (cannot be sent as a VRChat photo invite).
    Capture3d,
}

/// Why an attachment or a specific item cannot be sent with this message/invite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denied {
    OrbitersTextOnly,
    BoopNoPicture,
    NeedsVrchatPlus,
    Capture3dNotSendable,
    UnsupportedFile,
}

/// The active recipient + send mode for filtering a picture picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickRule {
    pub send: SendKind,
    pub vrchat_plus: bool,
    pub friend_has_orbiters: bool,
}

/// Whether `path` has a file extension VRChat photo invites accept (`png`, `jpg`, `jpeg`, `webp`).
pub fn is_supported_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// Whether a picture can be attached for `send` given `vrchat_plus` and whether the friend has Orbiters - N4N0.
/// One shared rule for both the picker and the send path.
pub fn can_attach_picture(send: SendKind, vrchat_plus: bool, _friend_has_orbiters: bool) -> Result<(), Denied> {
    match send {
        SendKind::OrbitersMessage => Err(Denied::OrbitersTextOnly),
        SendKind::Boop => Err(Denied::BoopNoPicture),
        SendKind::Request | SendKind::Invite if !vrchat_plus => Err(Denied::NeedsVrchatPlus),
        SendKind::Request | SendKind::Invite => Ok(()),
    }
}

/// Whether `item` can be sent with `send` to this friend.
/// Shared by both the desktop/overlay picture pickers (before showing) and the send paths.
pub fn can_send_item(send: SendKind, vrchat_plus: bool, friend_has_orbiters: bool, item: ItemKind<'_>) -> Result<(), Denied> {
    can_attach_picture(send, vrchat_plus, friend_has_orbiters)?;
    match item {
        ItemKind::Capture3d => Err(Denied::Capture3dNotSendable),
        ItemKind::FlatPhoto(path) if is_supported_file(path) => Ok(()),
        ItemKind::FlatPhoto(_) => Err(Denied::UnsupportedFile),
    }
}

/// User-facing explanation for why attaching or sending was denied.
pub fn denied_text(denied: Denied) -> &'static str {
    match denied {
        Denied::OrbitersTextOnly => tr("Orbiters messages carry text only: choose Request or Invite to send a picture."),
        Denied::BoopNoPicture => tr("A boop carries no picture: choose Request or Invite to send one."),
        Denied::NeedsVrchatPlus => tr("Sending a picture with an invite needs VRChat Plus."),
        Denied::Capture3dNotSendable => tr("Only a picture can go with an invite: choose one of your pictures."),
        Denied::UnsupportedFile => tr("This file is not a picture N4N0 can read (PNG, JPEG or WebP)."),
    }
}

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

    #[test]
    fn shared_picture_send_rule_covers_every_send_kind_recipient_and_item_combination() {
        let png = Path::new("shot.png");
        let jpg = Path::new("shot.JPG");
        let webp = Path::new("shot.webp");
        let gif = Path::new("anim.gif");
        let bin = Path::new("capture.ply");

        for friend_has_orbiters in [false, true] {
            // VRChat Request & Invite: require VRChat Plus and only allow flat supported photo files (never 3D captures).
            for send in [SendKind::Request, SendKind::Invite] {
                assert_eq!(can_attach_picture(send, false, friend_has_orbiters), Err(Denied::NeedsVrchatPlus));
                assert_eq!(can_attach_picture(send, true, friend_has_orbiters), Ok(()));
                for ok_path in [png, jpg, webp] {
                    assert_eq!(can_send_item(send, true, friend_has_orbiters, ItemKind::FlatPhoto(ok_path)), Ok(()));
                    assert_eq!(can_send_item(send, false, friend_has_orbiters, ItemKind::FlatPhoto(ok_path)), Err(Denied::NeedsVrchatPlus));
                }
                assert_eq!(can_send_item(send, true, friend_has_orbiters, ItemKind::Capture3d), Err(Denied::Capture3dNotSendable));
                assert_eq!(can_send_item(send, false, friend_has_orbiters, ItemKind::Capture3d), Err(Denied::NeedsVrchatPlus));
                for bad_path in [gif, bin] {
                    assert_eq!(can_send_item(send, true, friend_has_orbiters, ItemKind::FlatPhoto(bad_path)), Err(Denied::UnsupportedFile));
                }
            }
            // Orbiters messages are text-only regardless of VRChat Plus or item kind.
            for plus in [false, true] {
                assert_eq!(can_attach_picture(SendKind::OrbitersMessage, plus, friend_has_orbiters), Err(Denied::OrbitersTextOnly));
                assert_eq!(can_send_item(SendKind::OrbitersMessage, plus, friend_has_orbiters, ItemKind::FlatPhoto(png)), Err(Denied::OrbitersTextOnly));
                assert_eq!(can_send_item(SendKind::OrbitersMessage, plus, friend_has_orbiters, ItemKind::Capture3d), Err(Denied::OrbitersTextOnly));
                // Boop carries no picture regardless of VRChat Plus or item kind.
                assert_eq!(can_attach_picture(SendKind::Boop, plus, friend_has_orbiters), Err(Denied::BoopNoPicture));
                assert_eq!(can_send_item(SendKind::Boop, plus, friend_has_orbiters, ItemKind::FlatPhoto(png)), Err(Denied::BoopNoPicture));
                assert_eq!(can_send_item(SendKind::Boop, plus, friend_has_orbiters, ItemKind::Capture3d), Err(Denied::BoopNoPicture));
            }
        }
        for d in [Denied::OrbitersTextOnly, Denied::BoopNoPicture, Denied::NeedsVrchatPlus, Denied::Capture3dNotSendable, Denied::UnsupportedFile] {
            assert!(!denied_text(d).is_empty());
        }
    }
}
