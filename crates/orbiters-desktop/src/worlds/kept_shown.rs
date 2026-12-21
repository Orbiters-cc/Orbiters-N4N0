//! Orbiters' pictures kept on this computer at the size they are shown (batch 1230, "pictures-lists"): an event's cover,
//! a gallery's and a capture's tile. A page seen before, in this run or the last, shows them in its first frame (read
//! here within the frame's budget, [`super::at_once`]) instead of fetching and decoding the whole file again.
//!
//! Each file is named by what the picture is and whose it is: a members-only cover or a private capture is kept for the
//! Orbiters member who read it, and never shown to another (another member, or nobody signed in, names another file).
//! A picture whose address names its revision (a gallery's, a capture's own picture) is the same picture for good; an
//! event's cover and a shared capture can change under the same name, so what is kept is shown at once and read again
//! once in each run, the new one taking its place.
//!
//! The folder: `<cache>/shown-v1`, at most [`LIMIT`] bytes and 20,000 files, the oldest written going first.

use super::{cache_dir, Picture};
use egui::ColorImage;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

/// The folder's most bytes; past it the oldest files go until it is three quarters full.
pub const LIMIT: u64 = 256 << 20;
/// The widest a kept tile is (a card's picture at twice its width on the widest window); larger pictures are not kept.
const WIDEST: usize = 2048;

/// What a picture kept here is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Its address names its revision: kept is exact.
    Revisioned,
    /// Shown at once from here, read again once in each run.
    Refreshed,
}

/// The picture's file name here and what it is; none for pictures kept elsewhere or not at all.
pub fn of(p: &Picture) -> Option<(String, Kind)> {
    let development = match p {
        Picture::EventCover { development, .. } | Picture::Capture { development, .. } => *development,
        _ => false,
    };
    of_member(p, &member(development))
}

/// [`of`] for the member whose key is `member`.
fn of_member(p: &Picture, member: &str) -> Option<(String, Kind)> {
    let (tag, kind) = match p {
        // At a revision (its card names it): another file per revision, kept for good once the server said so.
        Picture::EventCover { development, id, revision: None } => (format!("e|{development}|{id}|{member}"), Kind::Refreshed),
        Picture::EventCover { development, id, revision: Some(revision) } => (format!("e|{development}|{id}|{member}|{revision}"), Kind::Refreshed),
        Picture::Capture { development, id, large: false } => (format!("c|{development}|{id}|{member}"), Kind::Refreshed),
        Picture::CaptureView { development, id, url, large: false } => (format!("v|{development}|{id}|{url}"), Kind::Revisioned),
        // A gallery's picture: by its placement and address (a renewed address is another file: Discord's expire).
        Picture::Gallery { development, asset, id, url, large: false } if !url.is_empty() => (format!("g|{development}|{asset}|{id}|{url}"), Kind::Revisioned),
        _ => return None,
    };
    // FNV-1a: the same name in every build.
    let h = tag.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    Some((format!("{h:016x}"), kind))
}

/// The Orbiters member reading pictures of that environment now, by the key pages keep theirs by ("" when nobody is).
fn member(development: bool) -> String {
    let server = if development { orbiters_core::account::Server::Development } else { orbiters_core::account::Server::Production };
    crate::member::reading(server).map(|m| m.key()).unwrap_or_default()
}

fn dir() -> PathBuf {
    cache_dir().join("shown-v1")
}

/// Pictures read again in this run (a [`Kind::Refreshed`] kept one is exact once read again).
fn refreshed() -> std::sync::MutexGuard<'static, HashSet<String>> {
    static SET: std::sync::OnceLock<Mutex<HashSet<String>>> = std::sync::OnceLock::new();
    SET.get_or_init(Mutex::default).locked()
}

/// The lists bench: a second start (nothing read again yet in this run).
#[cfg(test)]
pub(crate) fn forget_run() {
    refreshed().clear();
}

/// The picture as kept here, and whether it is exact (else shown until it is read again): its address names its
/// revision, it was read again in this run, or the server said it is the same picture for good ([`write_for_good`]).
pub fn read(p: &Picture) -> Option<(ColorImage, bool)> {
    let (name, kind) = of(p)?;
    if let Some(image) = read_file(&format!("{name}.good.qoi")) {
        return Some((image, true));
    }
    let image = read_file(&format!("{name}.qoi"))?;
    Some((image, kind == Kind::Revisioned || refreshed().contains(&name)))
}

fn read_file(file: &str) -> Option<ColorImage> {
    let bytes = std::fs::read(dir().join(file)).ok()?;
    let (header, rgba) = orbiters_contracts::qoi::decode_rgba_max(&bytes, (WIDEST * WIDEST * 2 * 4) as u64).ok()?;
    let (w, h) = (header.width as usize, header.height as usize);
    if w == 0 || h == 0 || w > WIDEST * 2 || rgba.len() != w * h * 4 {
        return None;
    }
    // The colours as the texture had them (premultiplied): the same pixels as the picture read anew.
    let pixels = rgba.chunks_exact(4).map(|c| egui::Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3])).collect();
    Some(ColorImage::new([w, h], pixels))
}

/// Keeps the picture as read now (on a loader thread).
pub fn write(p: &Picture, image: &ColorImage) {
    let Some((name, _)) = of(p) else { return };
    refreshed().insert(name.clone());
    write_file(&format!("{name}.qoi"), image);
}

/// Keeps the picture as read now, which the server answered as the same picture for good (`Cache-Control: immutable`:
/// a photo's tile, a cover at its revision): shown from here, never asked again.
pub fn write_for_good(p: &Picture, image: &ColorImage) {
    let Some((name, _)) = of(p) else { return };
    refreshed().insert(name.clone());
    write_file(&format!("{name}.good.qoi"), image);
    let _ = std::fs::remove_file(dir().join(format!("{name}.qoi")));
}

fn write_file(file: &str, image: &ColorImage) {
    let [w, h] = image.size;
    if w == 0 || h == 0 || w > WIDEST * 2 {
        return;
    }
    let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
    let bytes = orbiters_contracts::qoi::encode(&rgba, w as u32, h as u32, 4);
    let dir = dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    static WRITTEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if WRITTEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 32 == 0 {
        super::trim_folder(&dir, 20_000, LIMIT);
    }
    orbiters_core::write_atomic(&dir.join(file), &bytes).or_log("a file could not be written");
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A members-only cover or a private capture is kept under its member's name: another member, or nobody signed in,
    /// names another file and reads nothing of it; a gallery's tile is the same for everyone; a large picture is not kept.
    #[test]
    fn private_pictures_are_kept_per_member() {
        let cover = Picture::EventCover { development: false, id: "evt-1".into(), revision: None };
        let capture = Picture::Capture { development: false, id: 7, large: false };
        for p in [&cover, &capture] {
            let (a, b, nobody) = (of_member(p, "pmember-a"), of_member(p, "pmember-b"), of_member(p, ""));
            assert_ne!(a, b, "{p:?}");
            assert_ne!(a, nobody, "{p:?}");
            assert_eq!(a.unwrap().1, Kind::Refreshed, "read again once in each run");
        }
        let tile = Picture::Gallery { development: false, asset: 0, id: 3, url: "https://cdn.example/a.jpg".into(), large: false };
        assert_eq!(of_member(&tile, "pmember-a"), of_member(&tile, "pmember-b"));
        assert_eq!(of_member(&tile, "").unwrap().1, Kind::Revisioned);
        assert_eq!(of_member(&Picture::Capture { development: false, id: 7, large: true }, "pmember-a"), None);
        assert_eq!(of_member(&Picture::Gallery { development: false, asset: 0, id: 3, url: "https://cdn.example/a.jpg".into(), large: true }, ""), None);
    }

    /// A kept picture reads back as the very pixels it was shown with, see-through ones included.
    #[test]
    fn a_kept_picture_is_the_pixels_it_was_shown_with() {
        let p = Picture::Gallery { development: false, asset: 0, id: 41, url: "https://cdn.example/kept-pixels.png".into(), large: false };
        let rgba: Vec<u8> = (0..64u32 * 48 * 4).map(|i| (i * 37 % 251) as u8).collect();
        let image = ColorImage::from_rgba_unmultiplied([64, 48], &rgba);
        write(&p, &image);
        let (kept, exact) = read(&p).expect("kept");
        assert!(exact, "a gallery tile names its revision");
        assert_eq!((kept.size, kept.pixels), (image.size, image.pixels));
    }
}
