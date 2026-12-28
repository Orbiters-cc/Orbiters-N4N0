//! A picture or a video of the person's own behind the window's pages (Settings, Appearance; batch 1129 E3, videos batch
//! 1232): the file they chose is read once and kept in `paths::backgrounds_dir`, by a name made of its own bytes, so that the
//! background goes on when the file is moved or deleted; the settings say only that name. A picture is kept as a JPEG of
//! ours no bigger than a large screen needs; a video as it is (it must play here first: its first picture is decoded before it
//! is kept). Shown "cover", blurred if asked ([`treated`]), under the person's filter and the veil every background has, so
//! that words stay readable whatever its colours (`appearance::Wallpaper`).

use egui::{Color32, ColorImage};
use orbiters_core::appearance::{is_kept_name, is_video_name, CustomBlur, CustomLook, LensShape, VIDEO_KINDS};
use orbiters_core::locks::Locked;
use orbiters_ui::photo::{self, blur::Aperture};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Held while a file is kept: two keepings of the same one at once would write over each other's half.
static KEEPING: Mutex<()> = Mutex::new(());

/// The most a kept picture has on its long and short sides: a 1440p screen's, filled "cover".
pub const LONG: u32 = 2560;
pub const SHORT: u32 = 1600;

/// The pictures a person may pick.
pub const KINDS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// The largest video kept (a copy of it is): 2 GB.
pub const VIDEO_MOST: u64 = 2 << 30;

/// Why a picture or a video could not be kept.
#[derive(Debug)]
pub enum Refused {
    /// Not a picture this app reads.
    NotAPicture,
    /// A video this computer cannot play.
    NotAVideo,
    /// A video over [`VIDEO_MOST`].
    TooBig,
    /// It could not be read or written.
    Io(std::io::Error),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotAPicture => f.write_str(orbiters_i18n::tr("That file is not a picture Orbiters can read (PNG, JPEG or WebP).")),
            Refused::NotAVideo => f.write_str(orbiters_i18n::tr("That video cannot be played on this computer (MP4, MOV, WebM, MKV or WMV, in a format the system plays).")),
            Refused::TooBig => f.write_str(orbiters_i18n::tr("That video is over 2 GB: choose a shorter or smaller one.")),
            Refused::Io(e) => f.write_str(&orbiters_i18n::tr!("The picture could not be kept: {reason}", reason = e.to_string())),
        }
    }
}

fn folder() -> PathBuf {
    orbiters_core::paths::backgrounds_dir()
}

/// Where the kept picture or video `name` is, when `name` is one this app gives.
pub fn path_of(name: &str) -> Option<PathBuf> {
    is_kept_name(name).then(|| folder().join(name))
}

/// What may be picked: pictures, then videos.
pub fn kinds() -> Vec<&'static str> {
    KINDS.iter().chain(VIDEO_KINDS.iter()).copied().collect()
}

/// Whether `path` is a video by its kind.
fn is_video_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| VIDEO_KINDS.contains(&e.to_ascii_lowercase().as_str()))
}

/// [`keep`] or [`keep_video`], by the file's kind.
pub fn keep_any(from: &Path) -> Result<String, Refused> {
    if is_video_path(from) {
        keep_video(from)
    } else {
        keep(from)
    }
}

/// Keeps a copy of the video at `from` once it is known to play here (its first picture decoded), and says its name: its
/// bytes' and its kind. The same video chosen twice is one file.
pub fn keep_video(from: &Path) -> Result<String, Refused> {
    use sha2::Digest;
    use std::io::Read as _;
    let kind = from.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).filter(|e| VIDEO_KINDS.contains(&e.as_str())).ok_or(Refused::NotAVideo)?;
    let size = std::fs::metadata(from).map_err(Refused::Io)?.len();
    if size > VIDEO_MOST {
        return Err(Refused::TooBig);
    }
    first_frame(from).ok_or(Refused::NotAVideo)?;
    let mut hash = sha2::Sha256::new();
    let mut file = std::fs::File::open(from).map_err(Refused::Io)?;
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer).map_err(Refused::Io)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    let digest = hash.finalize();
    let name = format!("{}.{kind}", digest.iter().take(10).map(|b| format!("{b:02x}")).collect::<String>());
    let dir = folder();
    std::fs::create_dir_all(&dir).map_err(Refused::Io)?;
    let to = dir.join(&name);
    let _one = KEEPING.locked();
    if !to.is_file() {
        let part = dir.join(format!("{name}.part"));
        std::fs::copy(from, &part).map_err(Refused::Io)?;
        std::fs::rename(&part, &to).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            Refused::Io(e)
        })?;
    }
    Ok(name)
}

/// A picture of a video, and where in it it is, in seconds.
pub struct VideoStill {
    pub picture: image::RgbaImage,
    pub at: f64,
}

/// The stills of the videos kept: each one's last picture shown, and the one that stands for it, made once.
fn stills() -> PathBuf {
    folder().join("stills") // i18n: not shown (a folder's name)
}

/// Where a still of the video `name` is: `kind` "last" or "poster".
fn still_path(name: &str, kind: &str) -> Option<PathBuf> {
    is_video_name(name).then(|| stills().join(format!("{name}.{kind}.jpg"))) // i18n: not shown (a file's name)
}

/// Keeps `picture` of the video `name`, whole or not at all, with its place in the video.
fn keep_still(name: &str, kind: &str, picture: &image::RgbaImage, at: f64) -> Option<()> {
    let to = still_path(name, kind)?;
    let (w, h) = fitted(picture.width(), picture.height());
    let rgb = if (w, h) == picture.dimensions() {
        image::DynamicImage::ImageRgba8(picture.clone()).into_rgb8()
    } else {
        image::DynamicImage::ImageRgba8(image::imageops::resize(picture, w, h, image::imageops::FilterType::Triangle)).into_rgb8()
    };
    // The picture, then its place in the video in eight bytes: a JPEG's reader stops at its end.
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 92).encode_image(&rgb).ok()?;
    bytes.extend_from_slice(&at.max(0.0).to_le_bytes());
    std::fs::create_dir_all(stills()).ok()?;
    let part = to.with_extension(format!("{}.part", std::process::id())); // i18n: not shown (a file's name)
    std::fs::write(&part, &bytes).ok()?;
    std::fs::rename(&part, &to).inspect_err(|_| drop(std::fs::remove_file(&part))).ok()
}

fn read_still(name: &str, kind: &str) -> Option<VideoStill> {
    let bytes = std::fs::read(still_path(name, kind)?).ok()?;
    let (jpeg, at) = bytes.split_last_chunk::<8>()?;
    let at = f64::from_le_bytes(*at);
    let picture = image::load_from_memory(jpeg).ok()?.to_rgba8();
    Some(VideoStill { picture, at: if at.is_finite() { at.max(0.0) } else { 0.0 } })
}

/// Keeps the last picture shown of the video `name`, for whatever shows it while it does not play (batch 1235: with VRChat running, a window opened
/// or drawn again showed the video's black first picture). Not for a video no longer kept.
pub fn keep_last(name: &str, width: u32, height: u32, rgba: &[u8], at: f64) {
    if path_of(name).is_some_and(|p| p.is_file()) {
        if let Some(picture) = image::RgbaImage::from_raw(width, height, rgba.to_vec()) {
            let _ = keep_still(name, "last", &picture, at);
        }
    }
}

/// The last picture shown of the video `name`.
pub fn last(name: &str) -> Option<VideoStill> {
    read_still(name, "last")
}

/// The picture that stands for the video `name`: its first one that shows something (many begin on black). Made once.
pub fn poster(name: &str) -> Option<VideoStill> {
    if let Some(made) = read_still(name, "poster") {
        return Some(made);
    }
    let found = telling_frame(&path_of(name)?)?;
    let _ = keep_still(name, "poster", &found.picture, found.at);
    Some(found)
}

/// How much light a picture needs to show something: a mean of 26 in 255.
const TELLING: f32 = 26.0;

/// How bright `picture` is on average, 0 to 255.
fn mean_light(picture: &image::RgbaImage) -> f32 {
    let small = image::imageops::resize(picture, 32, 18, image::imageops::FilterType::Triangle);
    small.pixels().map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])).sum::<f32>() / (32.0 * 18.0)
}

/// The first picture of the video at `path` with enough light in it, looked for at a few places; the brightest of them when none has.
fn telling_frame(path: &Path) -> Option<VideoStill> {
    use orbiters_video::player::VideoPlayer;
    use std::time::{Duration, Instant};
    let mut player = VideoPlayer::open(path.to_path_buf(), false, None, std::sync::Arc::new(|| {})).ok()?;
    let state = player.wait_ready(Duration::from_secs(8));
    let mut best: Option<(f32, VideoStill)> = None;
    if state.error.is_none() {
        let long = state.duration_s;
        for at in [0.0, 0.5, 1.5, 3.0, 6.0, long * 0.25, long * 0.5, long * 0.75] {
            if at > 0.0 && at >= long {
                continue;
            }
            let tag = if at > 0.0 { player.seek_tagged(at) } else { 0 };
            let until = Instant::now() + Duration::from_secs(3);
            let frame = loop {
                match player.current_frame().filter(|f| f.seek >= tag) {
                    Some(f) => break Some(f),
                    None if Instant::now() >= until => break None,
                    None => std::thread::sleep(Duration::from_millis(5)),
                }
            };
            let Some(frame) = frame else { continue };
            let Some(picture) = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone()) else { continue };
            let light = mean_light(&picture);
            if best.as_ref().is_none_or(|(most, _)| light > *most) {
                best = Some((light, VideoStill { picture, at: frame.pts_s }));
            }
            if light >= TELLING {
                break;
            }
        }
    }
    player.close_with_timeout(Duration::from_secs(2));
    best.map(|(_, still)| still)
}

/// How long a video is given to open before it counts as one that does not play here. Windows' reader now and then waits before it reads, once
/// 22 s on a busy computer, and a good video was refused after eight. (Asked for on a thread of its own.)
const OPENS_WITHIN: std::time::Duration = std::time::Duration::from_secs(60);

/// The first picture of the video at `path`, as the system's decoder gives it; none when it cannot be played here.
pub fn first_frame(path: &Path) -> Option<image::RgbaImage> {
    use orbiters_video::player::VideoPlayer;
    let mut player = VideoPlayer::open(path.to_path_buf(), false, None, std::sync::Arc::new(|| {})).ok()?;
    let state = player.wait_ready(OPENS_WITHIN);
    let frame = if state.error.is_none() { player.current_frame() } else { None };
    player.close_with_timeout(std::time::Duration::from_secs(2));
    let frame = frame?;
    image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone())
}

/// The lens shape of the settings, as the blurs draw it.
pub fn aperture(shape: LensShape) -> Aperture {
    match shape {
        LensShape::Round => Aperture::Round,
        LensShape::Hexagon => Aperture::Hexagon,
        LensShape::Pentagon => Aperture::Pentagon,
        LensShape::Octagon => Aperture::Octagon,
        LensShape::Star => Aperture::Star,
    }
}

/// The setting's shape of an opening ([`aperture`] the other way).
pub fn lens_shape(a: Aperture) -> LensShape {
    match a {
        Aperture::Round => LensShape::Round,
        Aperture::Hexagon => LensShape::Hexagon,
        Aperture::Pentagon => LensShape::Pentagon,
        Aperture::Octagon => LensShape::Octagon,
        Aperture::Star => LensShape::Star,
    }
}

/// How far a blur reaches at most (`blur_amount` 1), as a share of the picture's height: the gaussian's deviation, the lens's
/// radius, half the line's length.
fn reach(look: &CustomLook) -> f32 {
    let a = look.blur_amount.clamp(0.0, 1.0);
    match look.blur {
        CustomBlur::Off => 0.0,
        CustomBlur::Gaussian => 0.025 * a,
        CustomBlur::Lens => 0.04 * a,
        CustomBlur::Directional => 0.06 * a,
    }
}

/// `picture` blurred as `look` asks, at a working size where the blur reaches about eight pixels (a blurred picture needs
/// no more: it is shown "cover", scaled up and filtered smooth) and no taller than `most` pixels; as it is with no blur.
pub fn treated(picture: image::RgbaImage, look: &CustomLook, most: u32) -> image::RgbaImage {
    let share = reach(look);
    if !look.blurs() || share <= 0.0 || picture.height() == 0 || picture.width() == 0 {
        return picture;
    }
    let (w, h) = (picture.width(), picture.height());
    let work_h = ((8.0 / share).ceil() as u32).clamp(160, h.min(most).max(1)).min(h);
    let work_w = ((w as f64 * work_h as f64 / h as f64).round() as u32).max(1);
    let small = if work_h == h { picture } else { image::imageops::resize(&picture, work_w, work_h, image::imageops::FilterType::Triangle) };
    let mut img = photo::Image::from_rgba8(&photo::Rgba8::new(small.width(), small.height(), small.into_raw()));
    let px = share * img.height as f32;
    match look.blur {
        CustomBlur::Off => {}
        CustomBlur::Gaussian => photo::blur::gaussian(&mut img, px),
        CustomBlur::Lens => photo::blur::lens_shaped(&mut img, px, 0.6, aperture(look.lens_shape)),
        CustomBlur::Directional => photo::blur::directional(&mut img, px * 2.0, 0.0),
    }
    let out = img.to_rgba8();
    image::RgbaImage::from_raw(out.width, out.height, out.pixels).unwrap_or_default()
}

/// The brightest of `picture`'s parts the size of a word, or so (a 32 × 18 grid's).
pub fn peak_of<P: std::ops::Deref<Target = [u8]>>(picture: &image::ImageBuffer<image::Rgba<u8>, P>) -> Color32 {
    let small = image::imageops::resize(picture, 32, 18, image::imageops::FilterType::Triangle);
    small
        .pixels()
        .map(|p| Color32::from_rgb(p[0], p[1], p[2]))
        .max_by(|a, b| orbiters_ui::look::luminance(*a).total_cmp(&orbiters_ui::look::luminance(*b)))
        .unwrap_or(Color32::BLACK)
}

/// The size `w` by `h` made to fit [`LONG`] by [`SHORT`] (either way round), its proportions kept; never bigger.
pub fn fitted(w: u32, h: u32) -> (u32, u32) {
    let (long, short) = if w >= h { (LONG, SHORT) } else { (SHORT, LONG) };
    let k = (long as f64 / w.max(1) as f64).min(short as f64 / h.max(1) as f64).min(1.0);
    (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1))
}

/// Reads the picture at `from`, keeps a copy of it at a sensible size, and says its name. The same picture chosen twice is
/// one file.
pub fn keep(from: &Path) -> Result<String, Refused> {
    use sha2::Digest;
    let bytes = std::fs::read(from).map_err(Refused::Io)?;
    let picture = image::load_from_memory(&bytes).map_err(|_| Refused::NotAPicture)?;
    let (w, h) = fitted(picture.width(), picture.height());
    let picture = if (w, h) == (picture.width(), picture.height()) { picture } else { picture.resize_exact(w, h, image::imageops::FilterType::Triangle) };
    let rgb = picture.to_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&rgb).map_err(|_| Refused::NotAPicture)?;
    let digest = sha2::Sha256::digest(&jpeg);
    let name = format!("{}.jpg", digest.iter().take(10).map(|b| format!("{b:02x}")).collect::<String>());
    let dir = folder();
    std::fs::create_dir_all(&dir).map_err(Refused::Io)?;
    let to = dir.join(&name);
    let _one = KEEPING.locked();
    if !to.is_file() {
        // Whole or not at all: written beside, then put in place.
        let part = dir.join(format!("{name}.part"));
        std::fs::write(&part, &jpeg).map_err(Refused::Io)?;
        std::fs::rename(&part, &to).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            Refused::Io(e)
        })?;
    }
    Ok(name)
}

/// Gives back the kept picture `name` (one of ours, by its name), when no other name is the one kept now. A video's stills go with it.
pub fn forget(name: &str, kept: &str) {
    if name != kept {
        for still in ["last", "poster"].iter().filter_map(|kind| still_path(name, kind)) {
            let _ = std::fs::remove_file(still);
        }
        if let Some(path) = path_of(name) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A kept picture, read for the screen, and the brightest its words can lie on: the brightest of its parts the size of a
/// word, or so (a 32 × 18 grid's).
pub struct Shown {
    pub image: ColorImage,
    pub peak: Color32,
    /// Where in a video it is, in seconds: it goes on from there.
    pub at: f64,
}

/// The kept picture `name` as it is ([`load_as`] with no blur).
pub fn load(name: &str) -> Option<Shown> {
    load_as(name, &CustomLook::default(), None)
}

/// The kept picture `name` (of a video, the last one shown, or the one that stands for it), blurred as `look` asks, with the brightest its words
/// lie on; no longer than `most` on its long side, when what is laid over it needs no more.
pub fn load_as(name: &str, look: &CustomLook, most: Option<u32>) -> Option<Shown> {
    let path = path_of(name)?;
    let still = if is_video_name(name) {
        last(name).or_else(|| poster(name))?
    } else {
        VideoStill { picture: image::load_from_memory(&std::fs::read(path).ok()?).ok()?.to_rgba8(), at: 0.0 }
    };
    shown(still, look, most)
}

/// The picture that stands for the kept `name` on its card in Settings: a video's [`poster`].
pub fn load_card(name: &str) -> Option<Shown> {
    if is_video_name(name) {
        shown(poster(name)?, &CustomLook::default(), None)
    } else {
        load(name)
    }
}

/// The size of a picture of `w` by `h` whose long side is `most` at the most.
pub fn within(w: u32, h: u32, most: u32) -> (u32, u32) {
    let k = (f64::from(most) / f64::from(w.max(h).max(1))).min(1.0);
    (((f64::from(w) * k).round() as u32).max(1), ((f64::from(h) * k).round() as u32).max(1))
}

fn shown(VideoStill { picture, at }: VideoStill, look: &CustomLook, most: Option<u32>) -> Option<Shown> {
    let picture = treated(picture, look, SHORT);
    let picture = match most.map(|m| within(picture.width(), picture.height(), m)) {
        Some((w, h)) if (w, h) != picture.dimensions() => image::imageops::thumbnail(&picture, w, h),
        _ => picture,
    };
    let peak = peak_of(&picture);
    let size = [picture.width() as usize, picture.height() as usize];
    Some(Shown { image: ColorImage::from_rgba_unmultiplied(size, picture.as_raw()), peak, at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::appearance::is_picture_name;

    /// The same picture chosen by four at the same moment is kept once, and nobody is told that it could not be.
    #[test]
    fn the_same_file_kept_by_several_at_once_is_one_file() {
        let dir = orbiters_core::paths::stand_ins().join("wallpaper-at-once");
        std::fs::create_dir_all(&dir).unwrap();
        let own = dir.join("own.png");
        image::RgbImage::from_fn(900, 700, |x, y| image::Rgb([(x * 7) as u8, (y * 13) as u8, (x ^ y) as u8])).save(&own).unwrap();
        let start = std::sync::Barrier::new(4);
        let names: Vec<String> = std::thread::scope(|s| {
            let all: Vec<_> = (0..4).map(|_| s.spawn(|| { start.wait(); keep_any(&own).unwrap() })).collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(names.iter().all(|n| *n == names[0]) && load(&names[0]).is_some());
        assert!(!path_of(&names[0]).unwrap().with_file_name(format!("{}.part", names[0])).exists());
        forget(&names[0], "");
    }

    /// Batch 1232: a video that plays here is kept as it is (its first picture read for the screen), once; one that does not
    /// play, or is not a video, is refused before anything is kept.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_video_is_kept_only_once_it_plays_and_read_back_by_its_first_picture() {
        let dusk = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/controller/testdata/dusk-320x180-2s.mp4");
        let name = keep_any(&dusk).unwrap();
        assert!(is_video_name(&name) && name.ends_with(".mp4"), "{name}");
        assert_eq!(keep_any(&dusk).unwrap(), name, "the same video is the same file");
        assert_eq!(std::fs::metadata(path_of(&name).unwrap()).unwrap().len(), std::fs::metadata(&dusk).unwrap().len(), "kept as it is");
        let shown = load(&name).unwrap();
        assert_eq!(shown.image.size, [320, 180]);
        let dir = orbiters_core::paths::stand_ins().join("wallpaper-video");
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("holiday.mp4");
        std::fs::write(&fake, b"not a video at all").unwrap();
        assert!(matches!(keep_any(&fake), Err(Refused::NotAVideo)));
        let other = dir.join("holiday.avi");
        std::fs::write(&other, b"x").unwrap();
        assert!(matches!(keep_video(&other), Err(Refused::NotAVideo)));
        // Nothing kept: no file by the name its bytes would have had, whole or in part (the folder is shared with the other
        // tests, which keep the same dusk video: it stays).
        use sha2::Digest;
        let would = sha2::Sha256::digest(b"not a video at all").iter().take(10).map(|b| format!("{b:02x}")).collect::<String>();
        let left: Vec<_> = std::fs::read_dir(orbiters_core::paths::backgrounds_dir()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(left.iter().all(|n| !n.starts_with(&would)), "{left:?}");
    }

    /// Batch 1232: no blur leaves the picture as it is; each blur spreads a sharp edge, more at a higher strength, and keeps
    /// the picture's light; a lens blur's working size is small enough for a frame of a video.
    #[test]
    fn each_blur_softens_an_edge_more_as_it_grows_and_none_leaves_it_be() {
        let picture = image::RgbaImage::from_fn(640, 360, |x, _| if x < 320 { image::Rgba([240, 240, 240, 255]) } else { image::Rgba([10, 10, 10, 255]) });
        let same = treated(picture.clone(), &CustomLook::default(), SHORT);
        assert_eq!(same, picture, "no blur");
        // How wide the edge is: the columns that are neither the light nor the dark.
        let edge = |img: &image::RgbaImage| (0..img.width()).filter(|x| (30..220).contains(&img.get_pixel(*x, img.height() / 2)[0])).count() as f32 / img.width() as f32;
        let mean = |img: &image::RgbaImage| img.pixels().map(|p| p[0] as f64).sum::<f64>() / (img.width() * img.height()) as f64;
        for blur in [CustomBlur::Gaussian, CustomBlur::Lens, CustomBlur::Directional] {
            let soft = treated(picture.clone(), &CustomLook { blur, blur_amount: 0.3, ..Default::default() }, SHORT);
            let softer = treated(picture.clone(), &CustomLook { blur, blur_amount: 1.0, ..Default::default() }, SHORT);
            assert!(edge(&soft) > 0.0 && edge(&softer) > edge(&soft), "{blur:?}: {} then {}", edge(&soft), edge(&softer));
            assert!((mean(&softer) - mean(&picture)).abs() < 6.0, "{blur:?} keeps the light: {} {}", mean(&softer), mean(&picture));
            assert!(softer.height() <= 360);
        }
        let star = treated(picture.clone(), &CustomLook { blur: CustomBlur::Lens, blur_amount: 1.0, lens_shape: LensShape::Star, ..Default::default() }, SHORT);
        assert_ne!(star, treated(picture, &CustomLook { blur: CustomBlur::Lens, blur_amount: 1.0, ..Default::default() }, SHORT), "the shape is drawn");
    }

    /// Batch 1235: a video that begins on black is shown by a picture that shows something, on its card and behind the pages, and by the last one shown
    /// once it has played.
    #[cfg(windows)]
    #[test]
    fn a_video_that_begins_on_black_is_shown_by_a_picture_that_shows_something() {
        let dir = orbiters_core::paths::stand_ins().join("wallpaper-black-start");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("opens-on-black.mp4");
        let config = orbiters_video::encoder::EncoderConfig { path: path.clone(), out_width: 320, out_height: 180, fps: 24, bitrate_bps: 1_000_000, with_audio: false, fragmented: false };
        let mut encoder = orbiters_video::encoder::MfEncoder::open(config, None).unwrap();
        for i in 0..60i64 {
            let v = if i < 24 { 0u8 } else { 200 };
            let crop = orbiters_core::video::CropRect { x: 0, y: 0, width: 320, height: 180 };
            encoder.write_rgba_frame(&[v, v, v, 255].repeat(320 * 180), 320, 180, 320 * 4, false, crop, i * 10_000_000 / 24, 10_000_000 / 24).unwrap();
        }
        encoder.finalize().unwrap();
        let first = first_frame(&path).unwrap();
        assert!(mean_light(&first) < 10.0, "it begins on black");
        let name = keep_any(&path).unwrap();
        let shown = load(&name).unwrap();
        assert!(shown.at >= 0.99 && orbiters_ui::look::luminance(shown.peak) > 0.3, "at {} s: {:?}", shown.at, shown.peak);
        assert!(load_card(&name).is_some_and(|c| c.at == shown.at));
        keep_last(&name, 2, 2, &[30, 60, 90, 255].repeat(4), 1.5);
        let last = load(&name).unwrap();
        assert_eq!((last.at, last.image.size), (1.5, [2, 2]), "the last picture shown");
        assert!(load_card(&name).is_some_and(|c| c.image.size == [320, 180]), "its card keeps the one that stands for it");
        forget(&name, "");
        assert!(read_still(&name, "poster").is_none() && read_still(&name, "last").is_none());
    }

    fn written(name: &str, w: u32, h: u32, color: [u8; 3]) -> PathBuf {
        let dir = orbiters_core::paths::stand_ins().join("wallpaper-picture");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        image::RgbImage::from_fn(w, h, |x, _| if x < w / 2 { image::Rgb(color) } else { image::Rgb([10, 10, 10]) }).save(&path).unwrap();
        path
    }

    /// A big picture is kept at a large screen's size, in the app's own folder (the tests' own), as a JPEG named by its bytes;
    /// the same picture again is the same file; what is not a picture is refused and nothing is kept.
    #[test]
    fn a_picture_is_kept_small_enough_once_and_read_back_with_its_brightest_part() {
        assert_eq!(fitted(6000, 4000), (2400, 1600));
        assert_eq!(fitted(4000, 6000), (1600, 2400));
        assert_eq!(fitted(3840, 1080), (2560, 720));
        assert_eq!(fitted(800, 600), (800, 600), "never bigger");
        let big = written("big.png", 3000, 2000, [250, 240, 230]);
        let name = keep(&big).unwrap();
        assert!(is_picture_name(&name), "{name}");
        let kept = path_of(&name).unwrap();
        assert!(kept.starts_with(orbiters_core::paths::backgrounds_dir()) && kept.is_file());
        let back = image::open(&kept).unwrap();
        assert_eq!((back.width(), back.height()), (2400, 1600));
        assert_eq!(keep(&big).unwrap(), name, "the same picture is the same file");
        let shown = load(&name).unwrap();
        assert_eq!(shown.image.size, [2400, 1600]);
        assert!(orbiters_ui::look::luminance(shown.peak) > 0.7, "its bright half: {:?}", shown.peak);
        // Not a picture: refused, nothing more kept.
        let text = orbiters_core::paths::stand_ins().join("wallpaper-picture").join("notes.png");
        std::fs::write(&text, b"not a picture").unwrap();
        assert!(matches!(keep(&text), Err(Refused::NotAPicture)));
        // (Its own bytes are looked for, not the number of files: the folder is shared with the tests beside this one.)
        let kept_as_it_is = |e: std::fs::DirEntry| std::fs::read(e.path()).is_ok_and(|b| b == b"not a picture");
        assert!(!std::fs::read_dir(orbiters_core::paths::backgrounds_dir()).unwrap().flatten().any(kept_as_it_is));
        // Forgotten: its file goes, unless it is the one kept now; a name not of ours is never looked for.
        forget(&name, &name);
        assert!(kept.is_file());
        forget(&name, "");
        assert!(!kept.is_file());
        assert!(load(&name).is_none() && load("../settings.json").is_none() && path_of("..\\x.jpg").is_none());
    }
}
