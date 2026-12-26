//! What someone wears on their VRChat profile, moving (batch 1239): the frame around their icon, their nameplate, the effect
//! over their card. Each is an animated picture VRChat gives by its address, kept on this computer once read. A thread of
//! its own decodes it, no faster than it shows and at the size it shows; the window takes a frame when one is due, only
//! while it moves at all (focused, in view, motion allowed), so that nothing is decoded nor drawn again otherwise. What
//! cannot be read, or is of a kind not known here, does not move: its still picture shows, or nothing.

use super::State;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::AnimationDecoder;
use orbiters_core::launcher::Decoration;
use orbiters_ui::anim;
use std::io::Cursor;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

/// Frames follow one another at least this far apart; those between are left out.
const APART: Duration = Duration::from_millis(33);
/// The most a whole loop may take, at the size shown, to be kept instead of decoded again each time round.
const KEPT: usize = 8 << 20;
/// Frames decoded ahead of the one on show.
const AHEAD: usize = 2;
/// A frame's largest side in the file, and the largest file.
const SIDE: u32 = 2048;
const FILE: usize = 24 << 20;
/// The files kept on this computer.
const FILES_KEPT: (usize, u64) = (200, 200 << 20);

/// Where the bytes at an address are read from; on the thread that decodes them.
type Read = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// One frame, and how long it stays.
#[derive(Clone)]
struct Frame {
    image: Arc<ColorImage>,
    stays: f64,
}

/// What moves in one opening of the window.
#[derive(Default)]
pub(super) struct Players {
    playing: Vec<Player>,
}

struct Player {
    key: String,
    /// `None` once it ended: a single frame, or a file that does not go on.
    frames: Option<Receiver<Frame>>,
    next: Option<Frame>,
    texture: Option<TextureHandle>,
    due: f64,
    /// Frames shown (the picture's textures were written so often).
    #[cfg(test)]
    shown: usize,
}

impl Player {
    fn new(ctx: &Context, worn: &Decoration, room: [u32; 2], read: Read) -> Self {
        let (tx, rx) = sync_channel(AHEAD);
        let (worn_, ctx) = (worn.clone(), ctx.clone());
        let started = std::thread::Builder::new().name("worn on a profile".into()).stack_size(1 << 20).spawn(move || play(&ctx, &worn_, room, &read, &tx)); // i18n: not shown (a thread)
        Self {
            key: worn.moving.clone(),
            frames: started.is_ok().then_some(rx),
            next: None,
            texture: None,
            due: 0.0,
            #[cfg(test)]
            shown: 0,
        }
    }

    /// The frame of `now`. `live`: it may move; else it stays at the one it shows, or at its first.
    fn at(&mut self, ctx: &Context, now: f64, live: bool, wait: bool) -> Option<&TextureHandle> {
        if live || self.texture.is_none() {
            self.fill(wait);
            if self.texture.is_none() || now >= self.due {
                if let Some(frame) = self.next.take() {
                    // On time as a whole; a window that was busy or away starts again from now.
                    self.due = if self.texture.is_none() || now - self.due > 0.25 { now } else { self.due } + frame.stays;
                    match &mut self.texture {
                        Some(t) => t.set(frame.image, TextureOptions::LINEAR),
                        None => self.texture = Some(ctx.load_texture("worn on a profile", frame.image, TextureOptions::LINEAR)), // i18n: not shown (a texture)
                    }
                    #[cfg(test)]
                    {
                        self.shown += 1;
                    }
                    self.fill(wait);
                }
            }
            if live && self.texture.is_some() && (self.frames.is_some() || self.next.is_some()) {
                // (Behind: the decoder is slower than the picture moves.)
                let after = if self.next.is_some() { (self.due - now).max(0.0) } else { (self.due - now).max(APART.as_secs_f64()) };
                ctx.request_repaint_after(Duration::from_secs_f64(after));
            }
        }
        self.texture.as_ref()
    }

    fn fill(&mut self, wait: bool) {
        if self.next.is_some() {
            return;
        }
        let Some(frames) = &self.frames else { return };
        let got = if wait { frames.recv_timeout(Duration::from_secs(5)).map_err(|_| TryRecvError::Disconnected) } else { frames.try_recv() };
        match got {
            Ok(frame) => self.next = Some(frame),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.frames = None,
        }
    }
}

/// `worn` as it stands now, at most `room` pixels: moving when it moves and may, else still.
pub(super) fn texture(ctx: &Context, state: &mut State, worn: &Decoration, room: [u32; 2]) -> Option<TextureHandle> {
    let live = anim::is_live(ctx);
    if !worn.moving.is_empty() && !state.stale() {
        let playing = state.modal.as_ref().is_some_and(|m| m.worn.playing.iter().any(|p| p.key == worn.moving));
        // (With motion off nothing is read but a picture that has no still one, for its first frame.)
        if playing || live || worn.still.is_empty() {
            if !playing {
                if let Some(read) = state.reads_worn() {
                    if let Some(m) = state.modal.as_mut() {
                        m.worn.playing.push(Player::new(ctx, worn, room, read));
                    }
                }
            }
            let (now, wait) = (ctx.input(|i| i.time), state.stands_in());
            let player = state.modal.as_mut().and_then(|m| m.worn.playing.iter_mut().find(|p| p.key == worn.moving));
            if let Some(t) = player.and_then(|p| p.at(ctx, now, live, wait)) {
                return Some(t.clone());
            }
        }
    }
    state.wide_picture(&worn.still)
}

impl State {
    /// How the animated pictures are read: kept on this computer, or asked of VRChat with the session of the list on show.
    fn reads_worn(&self) -> Option<Read> {
        if let Some(made) = &self.stand_in_worn {
            let made = made.clone();
            return Some(Arc::new(move |url: &str| made.get(url).cloned()));
        }
        let scope = self.scope.clone().filter(|s| s.signed_in())?;
        let (fetch, keeps) = (crate::worlds::profile_fetch(self.loader.as_ref()?.backend()?, &scope), scope.keeps());
        Some(Arc::new(move |url: &str| crate::worlds::worn_file(url, FILES_KEPT, keeps, |url| fetch(url).ok().filter(|b| b.len() <= FILE && frames(Arc::from(b.as_slice())).is_some()))))
    }

    /// Screenshots: the animated pictures at made-up addresses.
    pub(crate) fn provide_worn(&mut self, made: std::collections::HashMap<String, Vec<u8>>) {
        self.stand_in_worn = Some(Arc::new(made));
    }

    fn stands_in(&self) -> bool {
        self.stand_in_worn.is_some()
    }
}

/// The frames of an animated WebP or PNG, one after the other; `None` for anything else.
fn frames(bytes: Arc<[u8]>) -> Option<image::Frames<'static>> {
    use image::ImageDecoder;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(SIDE);
    limits.max_image_height = Some(SIDE);
    limits.max_alloc = Some(128 << 20);
    match image::guess_format(&bytes).ok()? {
        image::ImageFormat::WebP => {
            let mut d = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
            d.set_limits(limits).ok()?;
            d.has_animation().then(|| d.into_frames())
        }
        image::ImageFormat::Png => {
            let d = image::codecs::png::PngDecoder::with_limits(Cursor::new(bytes), limits).ok()?;
            d.is_apng().ok()?.then(|| d.apng().ok().map(|d| d.into_frames())).flatten()
        }
        _ => None,
    }
}

/// One time through `bytes`, at the size and pace it shows, each frame handed to `out` (which says whether to go on), for at
/// most `most` of it. `Some(false)`: `out` had enough; `None`: it is no moving picture, or broken before its first frame.
fn once(bytes: &Arc<[u8]>, room: [u32; 2], most: Option<Duration>, out: &mut dyn FnMut(Frame) -> bool) -> Option<bool> {
    let mut held: Option<(Arc<ColorImage>, Duration)> = None;
    let (mut total, mut any) = (Duration::ZERO, false);
    for frame in frames(bytes.clone())? {
        let Ok(frame) = frame else { break };
        // (A frame that says no time: as the browsers take it.)
        let stays = Some(Duration::from(frame.delay())).filter(|d| *d > Duration::from_millis(10)).unwrap_or(Duration::from_millis(100)).min(Duration::from_secs(10));
        any = true;
        // Too soon after the one before: left out, its time given to that one.
        if let Some((_, time)) = held.as_mut().filter(|(_, time)| *time < APART) {
            *time += stays;
        } else {
            let image = fitted(frame.into_buffer(), room);
            if let Some((image, time)) = held.replace((image, stays)) {
                if !out(Frame { image, stays: time.as_secs_f64() }) {
                    return Some(false);
                }
            }
        }
        total += stays;
        if most.is_some_and(|most| total >= most) {
            break;
        }
    }
    if let Some((image, time)) = held {
        if !out(Frame { image, stays: time.as_secs_f64() }) {
            return Some(false);
        }
    }
    any.then_some(true)
}

/// A frame made to fit `room`, never larger than it is; its colours taken with how much of them shows, so that nothing of
/// what is transparent bleeds in.
fn fitted(mut frame: image::RgbaImage, room: [u32; 2]) -> Arc<ColorImage> {
    for px in frame.pixels_mut() {
        let a = u16::from(px.0[3]);
        if a < 255 {
            for c in &mut px.0[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    let (w, h) = frame.dimensions();
    let k = (room[0] as f32 / w as f32).min(room[1] as f32 / h as f32);
    if k < 1.0 {
        let to = |n: u32| ((n as f32 * k).round() as u32).max(1);
        frame = image::imageops::thumbnail(&frame, to(w), to(h));
    }
    Arc::new(ColorImage::from_rgba_premultiplied([frame.width() as usize, frame.height() as usize], frame.as_raw()))
}

/// The decoder's thread: what plays once, then the rest over and over, each frame waiting to be taken; it ends when nobody
/// takes them any more.
fn play(ctx: &Context, worn: &Decoration, room: [u32; 2], read: &Read, tx: &SyncSender<Frame>) {
    let mut told = false;
    let mut send = |frame: Frame| {
        let taken = tx.send(frame).is_ok();
        if !std::mem::replace(&mut told, true) {
            ctx.request_repaint();
        }
        taken
    };
    let Some(moving) = read(&worn.moving).map(Arc::<[u8]>::from) else { return };
    if !worn.intro.is_empty() {
        if let Some(intro) = read(&worn.intro).map(Arc::<[u8]>::from) {
            if once(&intro, room, Some(Duration::from_millis(worn.intro_ms.into())), &mut send) == Some(false) {
                return;
            }
        }
    }
    // The first time round: kept as it goes, while it is small.
    let (mut kept, mut size) = (Some(Vec::new()), 0);
    let whole = once(&moving, room, None, &mut |frame| {
        size += frame.image.pixels.len() * 4;
        if size > KEPT {
            kept = None;
        }
        if let Some(kept) = &mut kept {
            kept.push(frame.clone());
        }
        send(frame)
    });
    if whole != Some(true) {
        return;
    }
    if let Some(kept) = kept {
        drop(moving);
        // (A single frame never changes.)
        while kept.len() > 1 {
            for frame in &kept {
                if !send(frame.clone()) {
                    return;
                }
            }
        }
        return;
    }
    while once(&moving, room, None, &mut send) == Some(true) {}
}

/// Made-up animated pictures, for the tests and the screenshots.
pub(crate) mod made {
    use image::{ExtendedColorType, ImageEncoder, RgbaImage};

    /// An animated WebP of `images`, each `ms` long.
    pub(crate) fn webp(images: &[RgbaImage], ms: u32) -> Vec<u8> {
        let (w, h) = images[0].dimensions();
        let u24 = |n: u32| n.to_le_bytes()[..3].to_vec();
        let chunk = |name: &[u8; 4], body: &[u8]| {
            let mut out = name.to_vec();
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(body);
            if body.len() % 2 == 1 {
                out.push(0);
            }
            out
        };
        // Transparent and animated, on nothing, over and over.
        let mut body = b"WEBP".to_vec();
        body.extend(chunk(b"VP8X", &[vec![0x12, 0, 0, 0], u24(w - 1), u24(h - 1)].concat()));
        body.extend(chunk(b"ANIM", &[0; 6]));
        for image in images {
            let mut still = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut still).write_image(image.as_raw(), w, h, ExtendedColorType::Rgba8).expect("a picture of memory");
            // What follows `RIFF….WEBP` is the picture's own chunk; not blended with the one before.
            let head = [u24(0), u24(0), u24(w - 1), u24(h - 1), u24(ms), vec![0b10]].concat();
            body.extend(chunk(b"ANMF", &[head, still[12..].to_vec()].concat()));
        }
        chunk(b"RIFF", &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn moving(n: u8, side: u32, ms: u32) -> Vec<u8> {
        made::webp(&(0..n).map(|i| RgbaImage::from_pixel(side, side, Rgba([10 * i, 200, 0, 255]))).collect::<Vec<_>>(), ms)
    }

    fn all(bytes: Vec<u8>, room: u32, most: Option<Duration>) -> (Option<bool>, Vec<(u8, usize, f64)>) {
        let mut seen = Vec::new();
        let end = once(&Arc::from(bytes), [room, room], most, &mut |f| {
            seen.push((f.image.pixels[0].r(), f.image.size[0], (f.stays * 1000.0).round()));
            true
        });
        (end, seen)
    }

    /// Decoded at the size it shows, no faster than it shows: frames too close together are left out, the time of the whole
    /// stays the same; an intro stops where it is said to.
    #[test]
    fn frames_come_at_the_size_and_pace_shown() {
        assert_eq!(all(moving(3, 64, 50), 32, None), (Some(true), vec![(0, 32, 50.0), (10, 32, 50.0), (20, 32, 50.0)]));
        assert_eq!(all(moving(3, 64, 50), 400, None).1[0].1, 64, "never made larger");
        let (_, fast) = all(moving(8, 8, 16), 8, None);
        assert_eq!((fast.iter().map(|f| f.0).collect::<Vec<_>>(), fast.iter().map(|f| f.2).sum::<f64>()), (vec![0, 30, 60], 128.0));
        assert_eq!(all(moving(9, 8, 50), 8, Some(Duration::from_millis(150))).1.len(), 3);
    }

    /// Anything that does not move, or is broken, says so and never panics.
    #[test]
    fn what_does_not_move_is_not_played() {
        let mut still = Vec::new();
        RgbaImage::new(4, 4).write_to(&mut Cursor::new(&mut still), image::ImageFormat::Png).unwrap();
        for bytes in [still, b"GIF89a".to_vec(), Vec::new(), moving(3, 8, 50)[..40].to_vec()] {
            assert_eq!(all(bytes, 8, None).0, None);
        }
        // Cut short in its middle: what is whole shows.
        let whole = moving(3, 64, 50);
        let cut = all(whole[..whole.len() - 20].to_vec(), 64, None);
        assert!(cut.1.len() < 3, "{cut:?}");
    }

    /// What shows through keeps its colour when it is made smaller: nothing dark of the transparent around it.
    #[test]
    fn transparent_edges_do_not_bleed() {
        let half = RgbaImage::from_fn(8, 8, |x, _| if x < 4 { Rgba([0, 0, 0, 0]) } else { Rgba([200, 100, 40, 255]) });
        let small = fitted(half, [1, 1]);
        let px = small.pixels[0];
        assert!((i32::from(px.a()) - 127).abs() < 3 && (i32::from(px.r()) - 100).abs() < 3, "{px:?}");
    }

    fn worn() -> Decoration {
        Decoration { moving: "m".into(), intro: "i".into(), intro_ms: 100, ..Default::default() }
    }

    fn shown(ctx: &Context, player: &mut Player, now: f64, live: bool) -> usize {
        let mut out = ctx.run_ui(egui::RawInput { time: Some(now), ..Default::default() }, |ui| {
            player.at(ui.ctx(), now, live, true);
        });
        out.textures_delta.clear();
        player.shown
    }

    /// It plays its intro once and then goes round; it takes no frame while nothing may move, starts again from there, and
    /// its thread ends with the window.
    #[test]
    fn it_moves_only_while_it_may_and_ends_with_the_window() {
        let ctx = Context::default();
        let reads = Arc::new(AtomicUsize::new(0));
        let r = reads.clone();
        let read: Read = Arc::new(move |url: &str| {
            r.fetch_add(1, Ordering::Relaxed);
            Some(if url == "i" { moving(2, 8, 50) } else { moving(3, 8, 50) })
        });
        let held = Arc::downgrade(&read);
        let mut p = Player::new(&ctx, &worn(), [8, 8], read);
        assert_eq!(shown(&ctx, &mut p, 1.0, false), 1, "its first frame, whatever moves");
        for i in 0..20 {
            assert_eq!(shown(&ctx, &mut p, 1.1 + 0.1 * f64::from(i), false), 1);
        }
        let from = 10.0;
        let n = (0..200).map(|i| shown(&ctx, &mut p, from + 0.01 * f64::from(i), true)).last().unwrap();
        assert!((38..=43).contains(&n), "20 frames a second for 2 seconds: {n}");
        assert_eq!(reads.load(Ordering::Relaxed), 2, "read once each");
        drop(p);
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while held.strong_count() > 0 && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        assert_eq!(held.strong_count(), 0, "the thread went with it");
    }

    /// One too large to keep is decoded again each time round, a few frames ahead at most.
    #[test]
    fn a_large_one_is_not_kept() {
        let ctx = Context::default();
        let side = 1024;
        let bytes = moving(3, side, 50);
        assert!(3 * (side * side * 4) as usize > KEPT);
        let mut p = Player::new(&ctx, &Decoration { moving: "m".into(), ..Default::default() }, [side, side], Arc::new(move |_: &str| Some(bytes.clone())));
        for i in 0..8 {
            shown(&ctx, &mut p, 1.0 + 0.051 * f64::from(i), true);
        }
        assert_eq!(p.shown, 8, "round more than twice");
    }
}
