//! The avatar worn, drawn for the headset: a thread of its own with the avatar on a device of its own, made when it is to be seen and gone,
//! with all it holds, once it is not. A frame: where everything will be when the picture is seen, one pose of the body, each eye's part of
//! it, and the mirror's every second time.
use super::face::Teller;
use super::kept::News;
use super::seen::{self, Device};
use super::view::{self, Eye, Pane, Thrift};
use super::when::FADE;
use crate::overlay::home_walk;
use crate::overlay::orbit::pacing::{until_after_vsync, HighResTimer, AFTER_VSYNC};
use crate::overlay::worlds::interop::{Face, OverlaySide, RenderSide};
use crate::overlay::worlds::{pacing::prediction, render};
use anyhow::{anyhow, Context};
use eframe::wgpu;
use orbiters_character::format::Character;
use orbiters_character::glam::{Vec2, Vec3};
use orbiters_character::light::Light;
use orbiters_character::rig::Rig;
use orbiters_character::stage::worn::{Look, Stance, Worn};
use orbiters_character::stage::{Pipes, Stage};
use orbiters_character::wear::{Calibration, HandInput, How, Input, Kept, Known, Point, Pose, Seen, Wearer};
use orbiters_core::app_log::{fault, fault_of};
use orbiters_core::locks::*;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34, OverlayHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Under the menus (from 4), and the body over its mirror.
const BODY_ORDER: u32 = 2;
const MIRROR_ORDER: u32 = 1;
/// Which board is whose.
const BODY: usize = 0;
const GLASS: usize = 1;
/// A board that shows nothing keeps its pictures for this long.
const EMPTY_FOR: Duration = Duration::from_secs(2);
/// The tracked points come and go over this, seconds.
const MARKS_FADE: f32 = 0.18;
/// What is known of where the trackers sit is looked at again this often, and said where it is off by more than this, metres.
const KEPT_EVERY: Duration = Duration::from_secs(10);
const KEPT_OFF: f32 = 0.005;
/// Pictures change their size by this many pixels.
const STEP: u32 = 64;
/// Where the sheet stands that the body's picture is on, before the eyes: about where the hands and the chest are, so that they are the least off
/// where a picture is seen from a little beside the place it was drawn for. (Not `SetOverlayTransformProjection`: that puts it 10 m away, and
/// takes an overlay an eye, both measured in SteamVR on 2026-12-29.)
const SHEET_AHEAD: f32 = 0.7;
/// The body's picture reaches this much farther than the eye sees, tangents: while the head turns fast it is seen from a little beside where it
/// was drawn for, and an arm would end before the view does.
const BEYOND: f32 = 0.05;
/// A picture SteamVR has shown another in place of is drawn into again after this many of the headset's frames, or this long where nobody counts them.
/// (SteamVR opens a texture in the frame it makes next, not as it is given it.)
const FRAMES_KEPT: u32 = 3;
/// After two of them where that is this long: a headset of 72 Hz needs one picture less, 68 MB at its largest.
const LONG_ENOUGH: Duration = Duration::from_millis(25);
pub(in crate::overlay) const KEPT_FOR: Duration = Duration::from_millis(80);
/// SteamVR's count of its frames says nothing once it has not moved for this long: it does not count, or shows none.
const STANDS_STILL: Duration = Duration::from_millis(250);
/// Nobody's head goes farther than this between two pictures, metres.
const STEP_MOST: f32 = 0.25;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calibrate {
    Start,
    Finish,
    Cancel,
}

/// The headset as SteamVR has it, read again now and then: the person can move its lenses and change its rate.
#[derive(Clone, Copy, Debug)]
pub struct Headset {
    pub eyes: [Eye; 2],
    pub hz: f32,
    pub photons: f32,
    /// Pixels a tangent straight ahead, as SteamVR would have a game draw them.
    pub fine: f32,
}

/// What the overlay's loop wants of it.
#[derive(Default)]
pub struct Ask {
    pub devices: Vec<Device>,
    pub hands: [HandInput; 2],
    pub headset: Option<Headset>,
    pub shows: bool,
    /// Where the mirror stands (Unity's space) and how large it is, metres; none: it is closed.
    pub mirror: Option<(Pose, Vec2)>,
    pub calibrate: Option<Calibrate>,
    /// The colour of a tracked point that is taken, the screen's values.
    pub ink: Vec3,
    /// Fade, and end.
    pub end: bool,
}

/// What it says.
#[derive(Clone, Debug, Default)]
pub struct Told {
    /// It is there to be seen.
    pub stands: bool,
    pub calibration: Calibration,
    /// Of the calibration, until it is taken ([`Drawn::news`]).
    news: Vec<News>,
}

#[derive(Default)]
struct Shared {
    ask: Mutex<Ask>,
    bell: Condvar,
    told: Mutex<Told>,
    /// Now, without fading.
    drop: Arc<AtomicBool>,
}

const GONE: &str = "SteamVR is gone"; // i18n: not shown (the log)
const OVERLAY_ERROR: &str = "SteamVR overlay error"; // i18n: not shown (the log)

type Load = Box<dyn FnOnce(Arc<AtomicBool>) -> anyhow::Result<(Arc<Character>, Vec<bool>)> + Send>;

pub struct Start {
    pub overlays: vr::OverlaySource,
    pub poses: vr::HeadPoseSource,
    pub luid: Option<u64>,
    pub load: Load,
    pub how: How,
    /// Calibrations of before, the likeliest first.
    pub recall: Vec<Kept>,
    pub face: Option<Box<dyn Teller>>,
    /// SteamVR's keys for its overlays begin with this.
    pub key: String,
}

pub struct Drawn {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drawn {
    pub fn start(s: Start) -> Self {
        let shared = Arc::new(Shared::default());
        let to = shared.clone();
        let thread = std::thread::Builder::new().name("worn-avatar".into()).spawn(move || {
            if let Err(e) = run(s, &to) {
                // (Someone else's avatar is worn, as often: nothing went wrong.)
                if fault_of(&e).is_some_and(|f| f.what == crate::home_character::NOWHERE) {
                    log_info!("the avatar in the headset: {e}", e = e);
                } else {
                    log_warn!("the avatar in the headset: {e}", e = e);
                }
            }
            to.told.locked().stands = false;
        });
        let thread = thread.map_err(|e| log_warn!("the avatar in the headset: {e}", e = e)).ok();
        Self { shared, thread }
    }

    pub fn ask(&self, change: impl FnOnce(&mut Ask)) {
        change(&mut self.shared.ask.locked());
        self.shared.bell.notify_one();
    }

    pub fn stands(&self) -> bool {
        self.shared.told.locked().stands
    }

    pub fn calibration(&self) -> Calibration {
        self.shared.told.locked().calibration.clone()
    }

    /// What came of the calibration since this was asked last.
    pub fn news(&self) -> Vec<News> {
        std::mem::take(&mut self.shared.told.locked().news)
    }

    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}

impl Drawn {
    /// At once, without fading: its overlays are SteamVR's no more when this returns, and it has said all it says ([`Self::news`]).
    pub fn stop(&self) {
        self.shared.drop.store(true, Ordering::Relaxed);
        self.shared.bell.notify_one();
        // (A graphics driver that hangs must not hold the overlay's end.)
        let since = Instant::now();
        while !self.ended() && since.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Drawn {
    fn drop(&mut self) {
        self.stop();
        if let Some(t) = self.thread.take().filter(|t| t.is_finished()) {
            let _ = t.join();
        }
    }
}

/// One picture SteamVR can be shown.
pub(in crate::overlay) struct Slot {
    picture: wgpu::Texture,
    face: Face,
    /// When another was shown in its place: the frame, and the time.
    left: Option<(Option<u32>, Instant)>,
}

impl Slot {
    /// SteamVR reads it no more. `quick`: nothing holds the card up.
    fn done(&self, frame: Option<u32>, now: Instant, quick: bool) -> bool {
        match (self.left, frame) {
            (None, _) => true,
            // (It may count none: the time says it then.)
            (Some((Some(then), at)), Some(frame)) => {
                let (frames, long) = (frame.wrapping_sub(then), now.duration_since(at));
                frames >= FRAMES_KEPT || (quick && frames >= 2 && long >= LONG_ENOUGH) || long > STANDS_STILL
            }
            (Some((_, at)), _) => now.duration_since(at) > KEPT_FOR,
        }
    }
}

/// One overlay and the pictures it shows by turns.
pub(in crate::overlay) struct Board {
    handle: OverlayHandle,
    slots: Vec<Slot>,
    /// Which one shows.
    shown: Option<usize>,
    /// Or this one, of the size before, until there is one of the new size: there may be none free for a moment, and it is not to vanish for that.
    last: Option<Slot>,
    /// Of another size than now: until SteamVR is done with them.
    old: Vec<Slot>,
    size: [u32; 2],
    /// Since when it is much larger than what is drawn.
    roomy: Option<Instant>,
    up: bool,
    alpha: f32,
    /// As SteamVR has it, metres.
    wide: f32,
    /// Its pictures are drawn into again as soon as they may be.
    quick: bool,
}

impl Board {
    pub(in crate::overlay) fn new(overlay: &vr::Overlay, key: &str, name: &str, order: u32) -> anyhow::Result<Self> {
        let handle = overlay.create(key, name).map_err(|c| fault(OVERLAY_ERROR, Some(c as i64), OVERLAY_ERROR))?; // i18n: not shown (the log)
        let _ = overlay.set_flag(handle, overlay_flag::SIDE_BY_SIDE_PARALLEL, true);
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, order);
        let _ = overlay.set_alpha(handle, 0.0);
        Ok(Self { handle, slots: vec![], shown: None, last: None, old: vec![], size: [0; 2], roomy: None, up: false, alpha: 0.0, wide: 0.0, quick: false })
    }

    /// How large each eye's picture is made, for one that needs `need`: as it was while that does, so that nothing is made anew with every breath.
    pub(in crate::overlay) fn sized(&mut self, need: [u32; 2], now: Instant) -> [u32; 2] {
        let fits = need[0] <= self.size[0] && need[1] <= self.size[1];
        let much = u64::from(self.size[0]) * u64::from(self.size[1]) * 2 > 3 * u64::from(need[0]) * u64::from(need[1]);
        self.roomy = (fits && much).then(|| self.roomy.unwrap_or(now));
        let size = if !fits {
            [need[0].max(self.size[0]), need[1].max(self.size[1])]
        } else if self.roomy.is_some_and(|r| now.duration_since(r) > Duration::from_secs(2)) {
            need
        } else {
            return self.size;
        };
        self.size = size;
        self.roomy = None;
        if let Some(k) = self.shown.take() {
            self.last = Some(self.slots.swap_remove(k));
        }
        self.old.append(&mut self.slots);
        size
    }

    /// There is a picture of it to be seen.
    fn shows(&self) -> bool {
        self.shown.is_some() || self.last.is_some()
    }

    /// SteamVR has something else now, or nothing.
    pub(in crate::overlay) fn leave(&mut self, frame: Option<u32>, now: Instant) {
        if let Some(k) = self.shown.take() {
            self.slots[k].left = Some((frame, now));
        }
        if let Some(mut last) = self.last.take() {
            last.left = Some((frame, now));
            self.old.push(last);
        }
    }

    /// One SteamVR is done with. None while it reads them all: it stands still, and so does what it shows.
    pub(in crate::overlay) fn free(&mut self, device: &wgpu::Device, side: &RenderSide, frame: Option<u32>, now: Instant) -> anyhow::Result<Option<usize>> {
        let done = |s: &Slot| s.done(frame, now, self.quick);
        if let Some(k) = (0..self.slots.len()).find(|k| self.shown != Some(*k) && done(&self.slots[*k])) {
            return Ok(Some(k));
        }
        if self.slots.len() + self.old.len() + usize::from(self.last.is_some()) > FRAMES_KEPT as usize + 1 {
            return Ok(None);
        }
        let (picture, face) = side.fresh_of(device, [2 * self.size[0], self.size[1]])?;
        self.slots.push(Slot { picture, face, left: None });
        Ok(Some(self.slots.len() - 1))
    }

    /// Lets go of what it needs no more, and says whether there was any: pictures of another size, and all of them once it has shown none for a
    /// while (the mirror is closed, nothing of the body is in view).
    pub(in crate::overlay) fn tidy(&mut self, frame: Option<u32>, now: Instant) -> bool {
        let had = self.slots.len() + self.old.len();
        let quick = self.quick;
        self.old.retain(|s| !s.done(frame, now, quick));
        if !self.shows() && self.slots.iter().all(|s| s.left.is_none_or(|(_, at)| now.duration_since(at) > EMPTY_FOR)) {
            self.slots.clear();
            self.size = [0; 2];
        }
        self.slots.len() + self.old.len() < had
    }

    pub(in crate::overlay) fn show(&mut self, overlay: &vr::Overlay, k: usize, side: &mut OverlaySide, frame: Option<u32>, now: Instant) -> Result<(), i32> {
        side.give(overlay, self.handle, &self.slots[k].face)?;
        self.leave(frame, now);
        self.shown = Some(k);
        self.slots[k].left = None;
        Ok(())
    }

    pub(in crate::overlay) fn place(&mut self, overlay: &vr::Overlay, at: Pose, wide: f32) -> Result<(), i32> {
        if wide != self.wide {
            overlay.set_width_in_meters(self.handle, wide)?;
            self.wide = wide;
        }
        overlay.set_transform_absolute(self.handle, &seen::matrix(at.flipped()))
    }

    pub(in crate::overlay) fn set(&mut self, overlay: &vr::Overlay, alpha: f32) {
        if alpha != self.alpha {
            self.alpha = alpha;
            let _ = overlay.set_alpha(self.handle, alpha);
        }
        let up = alpha > 0.0 && self.shows();
        if up != self.up {
            self.up = up;
            let _ = if up { overlay.show(self.handle) } else { overlay.hide(self.handle) };
        }
    }

    /// What slot `k` is drawn into.
    pub(in crate::overlay) fn picture(&self, k: usize) -> &wgpu::Texture {
        &self.slots[k].picture
    }

    /// What SteamVR has of it, both eyes' beside one another, and its size.
    #[cfg(test)]
    pub(in crate::overlay) fn read(&self, side: &OverlaySide) -> Option<(Vec<u8>, [u32; 2])> {
        Some((side.read(&self.slots[self.shown?].face).ok()?, [2 * self.size[0], self.size[1]]))
    }

    pub(in crate::overlay) fn destroy(&self, overlay: &vr::Overlay) {
        let _ = overlay.destroy(self.handle);
    }

    /// Its pictures go: SteamVR has long shown none of them.
    pub(in crate::overlay) fn clear(&mut self) {
        self.slots.clear();
        self.old.clear();
        self.last = None;
        self.shown = None;
    }

    fn bytes(&self) -> u64 {
        self.slots.iter().chain(&self.old).chain(&self.last).map(|s| u64::from(s.picture.width()) * u64::from(s.picture.height()) * 4).sum()
    }
}

/// What it cost, for the log.
#[derive(Default)]
struct Cost {
    frames: u32,
    /// The headset's frames with something of it in view that had no new picture: on purpose, for want of one to draw into, and those the thread was
    /// too late for.
    skipped: u32,
    waited: u32,
    late: u32,
    /// Seconds: how old its poses were as SteamVR was given a picture, and how far ahead of that it was seen.
    age: f64,
    ahead: f64,
    /// The farthest its sheet was put right by since its poses, metres.
    righted: f32,
    /// Seconds: the pose; asking the card; until the card had it.
    pose: f64,
    record: f64,
    card: f64,
    worst: f64,
    most: [u32; 2],
    dropped: u32,
    held: Held,
}

/// Graphics memory at its most, bytes: what everything is drawn in, the pictures SteamVR reads, and all of this process's as Windows counts it.
#[derive(Clone, Copy, Default)]
struct Held {
    sheet: u64,
    shared: u64,
    all: u64,
}

impl Cost {
    /// How many of the headset's frames with something of it in view had a new picture, 0 to 1.
    fn share(&self) -> f64 {
        f64::from(self.frames) / f64::from((self.frames + self.skipped + self.waited + self.late).max(1))
    }

    fn log(&self, fine: f32, hz: f32) {
        let hundredths = |v: f64| (v * 100.0).round() / 100.0;
        let ms = |s: f64| hundredths(s * 1000.0 / f64::from(self.frames.max(1)));
        log_info!(
            "worn avatar: {pictures} pictures, a new one in {share} % of the headset's frames at {hz} Hz ({over} passed over, {waited} without a free one, {late} too late), its pose {age} ms old when handed over and {ahead} ms before it was seen, put right by {righted} mm at most, {pose} ms pose, {record} ms recording, {card} ms until the card had it, {worst} ms at worst, an eye at most {w} x {h}, fineness {fine}, {dropped} of SteamVR's frames dropped; graphics memory at most {all} MB in this process, {shared} MB of them pictures SteamVR reads, {sheet} MB what they are drawn in", // i18n: not shown (the log)
            pictures = self.frames,
            share = hundredths(self.share() * 100.0),
            hz = f64::from(hz).round(),
            over = self.skipped,
            waited = self.waited,
            late = self.late,
            age = ms(self.age),
            ahead = ms(self.ahead),
            righted = hundredths(f64::from(self.righted) * 1000.0),
            pose = ms(self.pose),
            record = ms(self.record),
            card = ms(self.card),
            worst = hundredths(self.worst * 1000.0),
            w = self.most[0],
            h = self.most[1],
            fine = hundredths(f64::from(fine)),
            dropped = self.dropped,
            all = self.held.all >> 20,
            shared = self.held.shared >> 20,
            sheet = self.held.sheet >> 20
        );
    }
}

fn run(s: Start, shared: &Shared) -> anyhow::Result<()> {
    let Start { overlays, poses, luid, load, how, recall, face, key } = s;
    let s = Link { overlays, poses };
    let Some(mut it) = Running::new(&s, luid, load, how, face, &key, shared)? else { return Ok(()) };
    it.wearer.recall(recall);
    let ended = it.go(&s, shared);
    let last = it.kept(true, &[], Instant::now());
    shared.told.locked().news.extend(last);
    it.cost.log(it.thrift.fine(), it.hz);
    it.end(&s);
    ended
}

/// This process's graphics memory, bytes.
fn held(adapter: &wgpu::Adapter) -> u64 {
    use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO};
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: a read-only query of the adapter's DXGI object, into a valid out parameter.
    unsafe { adapter.as_hal::<wgpu::hal::api::Dx12>().and_then(|a| a.as_raw().QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).ok()) };
    info.CurrentUsage
}

/// Where the body's sheet belongs once the head has gone on: it was drawn for a head at `was` with the play space as it stood `then`, and now the
/// head is at `head` with it as it stands `now`. As far as the head itself went and no farther: what the play space did meanwhile (the person walks
/// by the stick) moves both. `at`, `was` and `head` in Unity's space, the play space of their own moment.
fn gone_on(at: Pose, was: Vec3, head: Vec3, then: Option<Matrix34>, now: Option<Matrix34>) -> (Pose, f32) {
    let stands = then.zip(now).filter(|(a, b)| a != b);
    let head = stands.map_or(head, |(then, now)| seen::pose(&home_walk::as_it_stands(&seen::matrix(Pose { at: head, ..Pose::HERE }.flipped()), &now, &then)).flipped().at);
    let step = head - was;
    // (Farther is no step: the play space was moved by another, and the next picture is where that is.)
    let step = if step.length() < STEP_MOST { step } else { Vec3::ZERO };
    let at = Pose { at: at.at + step, ..at };
    let at = stands.map_or(at, |(then, now)| seen::pose(&home_walk::as_it_stands(&seen::matrix(at.flipped()), &then, &now)).flipped());
    (at, step.length())
}

/// SteamVR, for the thread.
struct Link {
    overlays: vr::OverlaySource,
    poses: vr::HeadPoseSource,
}

struct Running {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    worn: Worn,
    wearer: Wearer,
    face: Option<Box<dyn Teller>>,
    rig: Arc<Rig>,
    /// How large its hips' bone is where it was not made as large as the person.
    rest: f32,
    render: RenderSide,
    overlay_side: OverlaySide,
    /// The body's, the mirror's.
    boards: [Board; 2],
    /// Where the mirror stands (Unity's space) and how large it is, while it is open or going.
    glass: Option<(Pose, Vec2)>,
    /// The tracked points, and how much of them is seen: as the person calibrates.
    points: Vec<Point>,
    marks: f32,
    ink: Vec3,
    /// The calibration as it was said last, when, and how often one was ended and made then.
    kept: Option<Kept>,
    kept_at: Instant,
    counts: (u32, u32),
    thrift: Thrift,
    /// Seconds a picture takes from its poses to the card having it.
    ready: f64,
    alpha: f32,
    glass_alpha: f32,
    /// The thread turns once a frame of the headset, and each has its picture. (Not by [`vr::OverlaySource::frame_timing`]: that counts the frames of
    /// whatever has the scene. SteamVR's own empty room makes every second one, a game that loads none for a while, and the avatar went at that
    /// pace: 36 pictures a second in a headset of 72, 2026-12-29.)
    turn: u32,
    /// The turn each board was drawn in last.
    drawn: [Option<u32>; 2],
    /// The body's sheet as it was drawn.
    sheet: Option<Sheet>,
    /// Where the play space stood as the last poses were read.
    stood: Option<Matrix34>,
    /// There was no picture free to draw into.
    waits: bool,
    hz: f32,
    /// When the memory was looked at.
    weighed: Instant,
    last: Option<Instant>,
    /// The scene's last frame.
    scene: Option<u32>,
    poses: Box<[vr::Pose; vr::MAX_DEVICES]>,
    seen: Vec<Seen>,
    palettes: [Vec<orbiters_character::glam::Mat4>; 2],
    light: Light,
    cost: Cost,
}

/// Where the body's picture stands (Unity's space) and how wide it is, where the head was as it was drawn, and where the play space stood.
#[derive(Clone, Copy)]
struct Sheet {
    at: Pose,
    wide: f32,
    head: Vec3,
    stood: Option<Matrix34>,
}

/// A picture that is drawn: which slot of its board, and where the sheet it is on stands (Unity's space) and how wide it is.
struct Placed {
    board: usize,
    slot: usize,
    at: Pose,
    wide: f32,
}

impl Running {
    /// Reads the avatar and makes all it needs. None: not wanted any more.
    fn new(s: &Link, luid: Option<u64>, load: Load, how: How, mut face: Option<Box<dyn Teller>>, key: &str, shared: &Shared) -> anyhow::Result<Option<Self>> {
        let began = Instant::now();
        let gone = || shared.drop.load(Ordering::Relaxed) || shared.ask.locked().end;
        // (The projects' reader has its own word for stopping.)
        let (character, hidden) = load(shared.drop.clone())?;
        if gone() {
            return Ok(None);
        }
        let read = began.elapsed();
        let (adapter, device, queue) = render::device(luid)?;
        let bare = held(&adapter);
        let luid = render::adapter_luid(&adapter).ok_or_else(|| fault("the headset's adapter", None, "the headset's adapter"))?; // i18n: not shown (the log)
        let Some((stage, player)) = Stage::told(&device, &queue, Arc::new(Pipes::new(&device)), &character, &gone).map_err(|e| anyhow!("{e:?}"))? else { return Ok(None) };
        if let Some(f) = &mut face {
            f.avatar(&character);
        }
        drop(character);
        let (rig, skel, chains, binds) = player.into_parts();
        let mut worn = Worn::new(&device, stage);
        worn.hide(hidden);
        // (The mirror's too: it opens at once.)
        worn.ready(&device, false);
        worn.ready(&device, true);
        let (render, overlay_side) = (RenderSide::new(&device)?, OverlaySide::new(luid)?);
        let made = |name: &str, order| s.overlays.with(|o| Board::new(o, &format!("{key}.worn-{name}"), "Orbiters", order)).ok_or_else(|| fault(GONE, None, GONE))?; // i18n: not shown (the log)
        let boards = [made("body", BODY_ORDER)?, made("mirror", MIRROR_ORDER)?];
        let mb = |bytes: u64| bytes >> 20;
        log_info!(
            "worn avatar: ready after {all} ms, {read} ms of them reading; graphics memory {before} MB with its device, {avatar} MB more with the avatar", // i18n: not shown (the log)
            all = began.elapsed().as_millis(),
            read = read.as_millis(),
            before = mb(bare),
            avatar = mb(held(&adapter).saturating_sub(bare))
        );
        Ok(Some(Self {
            rest: skel.world[rig.hips].x_axis.length(),
            wearer: Wearer::new(rig.clone(), skel, chains, binds, how),
            face,
            adapter,
            device,
            queue,
            worn,
            rig,
            render,
            overlay_side,
            boards,
            glass: None,
            points: vec![],
            marks: 0.0,
            ink: Vec3::ONE,
            kept: None,
            kept_at: began,
            counts: (0, 0),
            thrift: Thrift::default(),
            ready: 0.004,
            alpha: 0.0,
            glass_alpha: 0.0,
            turn: 0,
            drawn: [None; 2],
            sheet: None,
            stood: None,
            waits: false,
            hz: 90.0,
            weighed: began,
            last: None,
            scene: None,
            poses: Box::new([vr::Pose::default(); vr::MAX_DEVICES]),
            seen: vec![],
            palettes: Default::default(),
            light: Light::default(),
            cost: Cost::default(),
        }))
    }

    /// Its overlays are SteamVR's no more.
    fn end(mut self, s: &Link) {
        let _ = s.overlays.with(|o| {
            for b in &self.boards {
                b.destroy(o);
            }
        });
        // SteamVR may be reading the last picture still.
        std::thread::sleep(KEPT_FOR);
        // The pictures before the context they are destroyed by is flushed: let go of after that, as this struct's end alone would have it, they
        // stayed until something else was shown (95 MB in SteamVR, 2026-12-29).
        for b in &mut self.boards {
            b.clear();
        }
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        self.overlay_side.flush();
    }

    fn go(&mut self, s: &Link, shared: &Shared) -> anyhow::Result<()> {
        let timer = HighResTimer::new();
        loop {
            let (devices, hands, headset, shows, mirror, calibrate, end) = {
                let mut a = shared.ask.locked();
                self.ink = a.ink;
                (a.devices.clone(), a.hands, a.headset, a.shows, a.mirror, a.calibrate.take(), a.end)
            };
            if shared.drop.load(Ordering::Relaxed) || (end && self.alpha == 0.0) {
                return Ok(());
            }
            match calibrate {
                Some(Calibrate::Start) => self.wearer.start_calibrating(),
                Some(Calibrate::Finish) => self.wearer.finish_calibrating(),
                Some(Calibrate::Cancel) => self.wearer.cancel_calibrating(),
                None => {}
            }
            let shows = shows && !end;
            let Some(headset) = headset.filter(|_| shows || self.alpha > 0.0) else {
                // The headset lies on the desk: nothing is worked out until it is back.
                self.last = None;
                let a = shared.ask.locked();
                if !a.end && !a.shows && !shared.drop.load(Ordering::Relaxed) {
                    drop(shared.bell.wait_timeout(a, Duration::from_millis(250)));
                }
                continue;
            };
            let since = s.poses.time_since_vsync().unwrap_or(0.0);
            timer.sleep(until_after_vsync(headset.hz, since, AFTER_VSYNC), true);
            self.picture(s, &devices, hands, &headset, shows, mirror)?;
            let news = self.kept(false, &devices, Instant::now());
            let mut told = shared.told.locked();
            told.stands = self.alpha > 0.0;
            told.news.extend(news);
            if told.calibration != *self.wearer.calibration() {
                told.calibration = self.wearer.calibration().clone();
            }
        }
    }

    /// What is new of the person's calibration: they calibrated, what is known of a second tracking system became better, or it does not hold any
    /// more. `last`: it is asked once more, and then not again.
    fn kept(&mut self, last: bool, devices: &[Device], now: Instant) -> Option<News> {
        let c = self.wearer.calibration();
        let counts = (c.ended, c.finished);
        let was = std::mem::replace(&mut self.counts, counts);
        if counts.0 != was.0 {
            self.log_calibration(devices);
            return self.kept.take().map(News::Ended);
        }
        if counts.1 == was.1 && !last && now.duration_since(self.kept_at) < KEPT_EVERY {
            return None;
        }
        self.kept_at = now;
        let kept = self.wearer.kept().filter(|_| c.known == Known::Done)?;
        // (One that was taken up is known as it is: a tracker of it that is asleep is in it all the same.)
        let same = self.kept.as_ref().is_some_and(|k| k.off(&kept).is_some_and(|off| off < KEPT_OFF));
        if same && counts.1 == was.1 {
            return None;
        }
        if !last && (counts.1 != was.1 || self.kept.is_none()) {
            self.log_calibration(devices);
        }
        self.kept = Some(kept.clone());
        Some(News::Is(kept))
    }

    /// Which tracker is on which part, and why one is on none: no names and no numbers of theirs, only SteamVR's places for them.
    fn log_calibration(&self, devices: &[Device]) {
        let c = self.wearer.calibration();
        let each = c.trackers.iter().map(|t| {
            let said = devices.iter().find(|d| d.id == t.id).and_then(|d| d.said);
            let off = t.part.map_or(String::new(), |p| format!(", {} cm from it", (p.distance(t.at.at) * 100.0).round())); // i18n: not shown (the log)
            match t.role {
                Some(part) => format!("{}: {part:?}{off} (SteamVR has it as {said:?})", t.id), // i18n: not shown (the log)
                None => format!("{}: none, {:?} (SteamVR has it as {said:?})", t.id, t.why), // i18n: not shown (the log)
            }
        });
        let each = each.collect::<Vec<_>>().join("; ");
        log_info!("worn avatar: the trackers are {known:?}, calibrated {times} times here and let go of {ended} times: {each}; {away} more that were never tracked", known = c.known, times = c.finished, ended = c.ended, each = each, away = c.away); // i18n: not shown (the log)
    }

    fn picture(&mut self, s: &Link, devices: &[Device], hands: [HandInput; 2], headset: &Headset, shows: bool, mirror: Option<(Pose, Vec2)>) -> anyhow::Result<()> {
        let began = Instant::now();
        let dt = self.last.replace(began).map_or(1.0 / headset.hz, |l| began.duration_since(l).as_secs_f32().min(0.25));
        // Frames of the headset that passed without a turn of this.
        let missed = (dt * headset.hz).round().clamp(1.0, 1000.0) as u32 - 1;
        self.hz = headset.hz;
        let timing = s.overlays.frame_timing();
        let anew = timing.map(|t| t.frame_index) != self.scene;
        self.scene = timing.map(|t| t.frame_index);
        let dropped = timing.filter(|_| anew).map_or(0, |t| t.num_dropped_frames);
        self.cost.dropped += dropped;
        self.turn = self.turn.wrapping_add(1);
        let this = self.turn;
        let frame = Some(this);
        self.waits = false;
        self.boards.iter_mut().for_each(|b| b.quick = self.thrift.easy());
        let step = dt / FADE.as_secs_f32();
        let toward = |a: f32, on: bool| if on { (a + step).min(1.0) } else { (a - step).max(0.0) };

        let since = s.poses.time_since_vsync().unwrap_or(0.0);
        let ahead = prediction(self.ready, 0.0, headset.hz, since, headset.photons, 0.0);
        self.stood = home_walk::stands(&s.poses);
        if !s.poses.poses_at(ahead, &mut self.poses) {
            return Err(fault(GONE, None, GONE));
        }
        seen::places(devices, &self.poses, &mut self.seen);
        let Some(head) = self.seen.iter().find(|s| s.what == orbiters_character::wear::What::Head).and_then(|s| s.pose) else {
            // It has no place without the headset's.
            self.alpha = toward(self.alpha, false);
            self.fade(s);
            return Ok(());
        };
        self.alpha = toward(self.alpha, shows);
        if let Some(f) = &mut self.face {
            f.now(dt, self.glass_alpha > 0.0 || mirror.is_some(), self.wearer.face_told());
        }
        self.wearer.step(&Input { seen: &self.seen, hands, dt });
        self.glass = mirror.or(self.glass);
        self.glass_alpha = toward(self.glass_alpha, mirror.is_some() && shows);
        if mirror.is_none() && self.glass_alpha == 0.0 && self.glass.take().is_some() {
            self.unseen(GLASS, began);
        }
        let calibrates = self.wearer.calibration().known == Known::Calibrating;
        self.marks = (self.marks + (if calibrates { dt } else { -dt }) / MARKS_FADE).clamp(0.0, 1.0);
        if self.marks > 0.0 {
            self.wearer.points(&mut self.points);
        } else {
            self.points.clear();
        }
        let mut less = false;
        self.boards.iter_mut().for_each(|b| less |= b.tidy(frame, began));
        if less {
            // (The render device lets go of its side as it is asked for the next picture.)
            self.overlay_side.flush();
        }
        if began.duration_since(self.weighed) > Duration::from_secs(1) {
            self.weighed = began;
            let h = &mut self.cost.held;
            h.all = h.all.max(held(&self.adapter));
            h.shared = h.shared.max(self.boards.iter().map(Board::bytes).sum());
            h.sheet = h.sheet.max(self.worn.sheet_bytes());
        }
        let posed = began.elapsed().as_secs_f64();
        if self.thrift.halves() && !view::due(self.drawn[BODY], this, 2) {
            if self.sheet.is_some() {
                self.cost.skipped += 1;
                self.cost.late += missed;
            }
            return self.go_with(s, head.flipped().at, self.stood);
        }

        for (k, p) in self.palettes.iter_mut().enumerate() {
            self.wearer.palette(k == 1, p);
        }
        let skel = self.wearer.skeleton();
        let unit = self.rig.unit * skel.world[self.rig.hips].x_axis.length() / self.rest.max(1e-6);
        let mut enc = self.device.create_command_encoder(&Default::default());
        // Its face is in the mirror alone.
        let glass = self.glass_alpha > 0.0 && view::due(self.drawn[GLASS], this, self.thrift.mirror_every());
        let stance = Stance { palettes: [&self.palettes[0], &self.palettes[1]], shaped: glass.then(|| self.wearer.shaped()), hips: skel.world_pos(self.rig.hips), unit };
        self.worn.pose(&self.queue, &mut enc, &self.device, &stance, &self.light, dt);
        self.worn.mark(&self.device, &self.queue, &self.points, self.ink, view::eased(self.marks));
        let fine = headset.fine * self.thrift.fine();
        let mut placed: Vec<Placed> = vec![];
        let eyes = headset.eyes.map(|e| (head.of(e.at).flipped(), e.sides));
        if let Some(p) = self.body(&mut enc, head.flipped(), eyes, fine, began)? {
            placed.push(p);
        }
        self.drawn[BODY] = Some(this);
        if glass {
            let glass = self.mirror(&mut enc, [eyes[0].0.at, eyes[1].0.at], fine, began)?;
            // (Where there was no picture free for it, the next frame has it.)
            self.drawn[GLASS] = glass.is_some().then_some(this);
            placed.extend(glass);
        }
        if placed.is_empty() {
            // (What was written for it is let go of with nothing.)
            drop(enc);
            self.queue.submit([]);
            if self.waits {
                self.cost.waited += 1;
                self.cost.late += missed;
            }
            return self.go_with(s, head.flipped().at, self.stood);
        }
        self.queue.submit([enc.finish()]);
        let recorded = began.elapsed().as_secs_f64();
        self.device.poll(wgpu::PollType::wait_indefinitely()).context("the card")?; // i18n: not shown (the log)
        let all = began.elapsed().as_secs_f64();
        // The head once more, for the moment the picture is seen: it was foreseen from before all this, and a step begun or ended since then would
        // show the body beside the person until the next picture.
        let since = s.poses.time_since_vsync().unwrap_or(0.0);
        let left = prediction(0.0, 0.0, headset.hz, since, headset.photons, 0.0);
        let was = head.flipped().at;
        let now = s.poses.poses_at(left, &mut self.poses).then_some(&self.poses[0]).filter(|p| p.pose_is_valid).map_or(was, |p| seen::pose(&p.device_to_absolute).flipped().at);
        let (stood, stands) = (self.stood, home_walk::stands(&s.poses));
        let mut righted = 0.0;
        let shown = s.overlays.with(|o| -> Result<(), i32> {
            for p in &placed {
                let b = &mut self.boards[p.board];
                b.show(o, p.slot, &mut self.overlay_side, frame, began)?;
                // (The mirror stands in the room, wherever the person goes.)
                let (at, by) = if p.board == BODY { gone_on(p.at, was, now, stood, stands) } else { (p.at, 0.0) };
                b.place(o, at, p.wide)?;
                righted = by.max(righted);
            }
            Ok(())
        });
        match placed.iter().find(|p| p.board == BODY) {
            Some(p) => self.sheet = Some(Sheet { at: p.at, wide: p.wide, head: was, stood }),
            // (The mirror had a picture free, the body none.)
            None => self.go_with(s, now, stands)?,
        }
        match shown {
            None => return Err(fault(GONE, None, GONE)),
            Some(Ok(())) => {}
            Some(Err(code)) => return Err(fault(OVERLAY_ERROR, Some(code as i64), OVERLAY_ERROR)),
        }
        self.fade(s);
        self.ready += (all - self.ready) * 0.1;
        self.thrift.took(all, 1.0 / f64::from(headset.hz.max(1.0)), dropped > 0, began);
        let c = &mut self.cost;
        c.frames += 1;
        c.late += if c.frames > 1 { missed } else { 0 };
        c.age += began.elapsed().as_secs_f64();
        c.ahead += f64::from(left);
        c.righted = c.righted.max(righted);
        c.pose += posed;
        c.record += recorded - posed;
        c.card += all - recorded;
        c.worst = c.worst.max(all);
        c.most = [c.most[0].max(self.boards[BODY].size[0]), c.most[1].max(self.boards[BODY].size[1])];
        Ok(())
    }

    /// A frame without a new picture: the body goes with the head all the same, as far as a picture of a moment ago can. (Its turn is SteamVR's to put
    /// right: the sheet stands in the room.)
    fn go_with(&mut self, s: &Link, head: Vec3, stands: Option<Matrix34>) -> anyhow::Result<()> {
        if let Some(sheet) = self.sheet.filter(|_| self.boards[BODY].shows()) {
            let (at, _) = gone_on(sheet.at, sheet.head, head, sheet.stood, stands);
            let _ = s.overlays.with(|o| self.boards[BODY].place(o, at, sheet.wide));
        }
        self.fade(s);
        Ok(())
    }

    fn fade(&mut self, s: &Link) {
        let [body, mirror] = &mut self.boards;
        let (a, m) = (view::eased(self.alpha), view::eased(self.glass_alpha.min(self.alpha)));
        let _ = s.overlays.with(|o| {
            body.set(o, a);
            mirror.set(o, m);
        });
    }

    fn body(&mut self, enc: &mut wgpu::CommandEncoder, head: Pose, eyes: [(Pose, [f32; 4]); 2], fine: f32, now: Instant) -> anyhow::Result<Option<Placed>> {
        let pane = Pane { at: head.of(Pose { at: Vec3::Z * SHEET_AHEAD, ..Pose::HERE }) };
        let looks = eyes.map(|(at, [l, r, d, u])| Look::eye(Pose::new(at.at, head.turn), [l - BEYOND, r + BEYOND, d - BEYOND, u + BEYOND]));
        let parts = [self.worn.seen(&looks[0]), self.worn.seen(&looks[1])];
        let at = [eyes[0].0.at, eyes[1].0.at];
        let Some((start, need)) = pane.takes(at, parts, fine / SHEET_AHEAD, STEP) else { return Ok(self.unseen(BODY, now)) };
        let size = self.boards[BODY].sized(need, now);
        let (sides, middle, wide) = pane.sides(at, start, size, fine / SHEET_AHEAD);
        self.draw(enc, BODY, 0, &[looks[0].within(sides[0]), looks[1].within(sides[1])], size, (middle, wide), now)
    }

    fn mirror(&mut self, enc: &mut wgpu::CommandEncoder, eyes: [Vec3; 2], fine: f32, now: Instant) -> anyhow::Result<Option<Placed>> {
        let Some((glass, large)) = self.glass else { return Ok(None) };
        let [Some(l), Some(r)] = eyes.map(|e| Look::mirror(e, glass, large)) else { return Ok(self.unseen(GLASS, now)) };
        let parts = [self.worn.seen(&l), self.worn.seen(&r)];
        let pane = Pane { at: glass };
        let per_metre = fine / pane.far(eyes).max(0.3);
        let Some((start, need)) = pane.takes(eyes, parts, per_metre, STEP) else { return Ok(self.unseen(GLASS, now)) };
        let size = self.boards[GLASS].sized(need, now);
        let (sides, middle, wide) = pane.sides(eyes, start, size, per_metre);
        self.draw(enc, GLASS, 2, &[l.within(sides[0]), r.within(sides[1])], size, (middle, wide), now)
    }

    /// Nothing of it is in view: what its board showed is not seen again. (Not so where only every picture is SteamVR's still: the last one stays.)
    fn unseen(&mut self, board: usize, now: Instant) -> Option<Placed> {
        self.boards[board].leave(Some(self.turn), now);
        if board == BODY {
            self.sheet = None;
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, enc: &mut wgpu::CommandEncoder, board: usize, first: usize, looks: &[Look; 2], size: [u32; 2], (at, wide): (Pose, f32), now: Instant) -> anyhow::Result<Option<Placed>> {
        let Some(slot) = self.boards[board].free(&self.device, &self.render, Some(self.turn), now)? else {
            self.waits = true;
            return Ok(None);
        };
        self.worn.draw(&self.device, &self.queue, enc, first, looks, size, &self.boards[board].slots[slot].picture);
        Ok(Some(Placed { board, slot, at, wide }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::floating::screen::stand_in::ONE_TEST;
    use orbiters_character::made_up::{character, Build};
    use orbiters_openvr::compositor::Eye as Side;
    use orbiters_openvr::stand_in;

    /// The stand-in of SteamVR is the process's own, its headset and controllers with it: one test at a time moves them, the menus' too (under a
    /// lock of its own a test here looked straight ahead once one of the menus had put the headset back: 2026-12-29). The next one finds them as
    /// they were.
    struct Alone {
        was: [orbiters_openvr::Matrix34; 3],
        _one: std::sync::MutexGuard<'static, ()>,
    }
    fn alone() -> Alone {
        let one = ONE_TEST.locked();
        Alone { was: *stand_in::controls().poses.locked(), _one: one }
    }
    impl Drop for Alone {
        fn drop(&mut self) {
            *stand_in::controls().poses.locked() = self.was;
            stand_in::controls().game_hz.store(0, Ordering::Relaxed);
        }
    }

    fn made_up() -> Load {
        Box::new(|_| Ok((Arc::new(character(Build::DIGITIGRADE)), vec![])))
    }

    fn headset(client: &vr::Client) -> Headset {
        let eyes = [Side::Left, Side::Right].map(|e| {
            let [l, r, a, b] = client.projection_raw(e);
            Eye { at: seen::pose(&client.eye_to_head(e)), sides: [l, r, a.min(b), a.max(b)] }
        });
        Headset { eyes, hz: 90.0, photons: 0.011, fine: 500.0 }
    }

    /// The person stands at the room's middle and looks this far down, their hands before them.
    fn stand(down: f32) {
        use orbiters_character::glam::Quat;
        let at = |x: f32, y: f32, z: f32, pitch: f32| seen::matrix(Pose::new(Vec3::new(x, y, z), Quat::from_rotation_x(-pitch.to_radians())));
        *stand_in::controls().poses.locked() = [at(0.0, 1.6, 0.0, down), at(-0.2, 1.1, -0.35, 0.0), at(0.2, 1.1, -0.35, 0.0)];
    }

    /// The mirror as it opens before them.
    fn glass() -> Option<(Pose, Vec2)> {
        use crate::overlay::worn::glass::{AHEAD, SIZE};
        Some((view::before(Pose { at: Vec3::new(0.0, 1.6, 0.0), ..Pose::HERE }, SIZE.y, AHEAD), SIZE))
    }

    /// With `ORBITERS_CHARACTER_PICTURES` naming a folder, what SteamVR has is kept there to look at.
    fn keep(name: &str, pixels: &[u8], [w, h]: [u32; 2]) {
        let Some(folder) = std::env::var_os("ORBITERS_CHARACTER_PICTURES").map(std::path::PathBuf::from) else { return };
        let page: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [0, 1, 2].map(|k| p[k].saturating_add(((255 - u32::from(p[3])) * 90 / 255) as u8))).collect();
        image::save_buffer(folder.join(name), &page, w, h, image::ExtendedColorType::Rgb8).unwrap();
    }

    /// Where a place of the room is in what SteamVR shows an eye of the body, by what it was told of the picture: covered or not.
    struct Shows {
        pixels: Vec<u8>,
        size: [u32; 2],
        /// Where the sheet is, its width and height, and each eye.
        sheet: Pose,
        wide: [f32; 2],
        eyes: [Vec3; 2],
    }

    impl Shows {
        fn of(it: &Running, headset: &Headset) -> Option<Self> {
            let b = &it.boards[0];
            let pixels = it.overlay_side.read(&b.slots[b.shown?].face).unwrap();
            let head = seen::pose(&stand_in::controls().poses.locked()[0]);
            let sheet = seen::pose(&stand_in::controls().overlays().iter().find(|(k, ..)| k.ends_with("one.worn-body"))?.2?.1);
            Some(Self { pixels, size: b.size, sheet, wide: [b.wide, b.wide * b.size[1] as f32 / b.size[0] as f32], eyes: headset.eyes.map(|e| head.of(e.at).at) })
        }

        fn alpha(&self, eye: usize, place: Vec3) -> Option<u8> {
            // Where the line from the eye to the place goes through the sheet.
            let on = |p: Vec3| self.sheet.inverse().turn * (p - self.sheet.at);
            let (e, p) = (on(self.eyes[eye]), on(place));
            let hit = e + (p - e) * (e.z / (e.z - p.z));
            let (x, y) = (hit.x / self.wide[0] + 0.5, 0.5 - hit.y / self.wide[1]);
            if e.z <= p.z || !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
                return None;
            }
            let (x, y) = (((x + eye as f32) * self.size[0] as f32) as usize, (y * self.size[1] as f32) as usize);
            Some(self.pixels[(y * 2 * self.size[0] as usize + x) * 4 + 3])
        }
    }

    /// What SteamVR is given and where it is told that belongs are one: the person's hips and feet are where the picture has the body, for
    /// each eye. And they see it only where they look at it.
    #[test]
    fn each_eye_s_picture_is_where_the_body_is() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source() };
        let shared = Shared::default();
        stand(65.0);
        let Ok(it) = Running::new(&link, None, made_up(), How::default(), None, "test.one", &shared) else { return };
        let mut it = it.unwrap();
        let (devices, headset) = (seen::devices(&client), headset(&client));
        assert_eq!(devices.len(), 3);
        for turn in 0..60 {
            it.picture(&link, &devices, Default::default(), &headset, true, glass()).unwrap();
            assert!(turn == 0 || it.boards.iter().all(Board::shows), "picture {turn}: it vanished");
        }
        // (Far more often than SteamVR lets go of them: the last one stays. One of a new size may have to wait for that.)
        while it.boards[BODY].shown.is_none() || it.boards[GLASS].shown.is_none() {
            assert!(it.boards.iter().all(Board::shows), "it vanished");
            std::thread::sleep(Duration::from_millis(5));
            it.picture(&link, &devices, Default::default(), &headset, true, glass()).unwrap();
        }
        let shows = Shows::of(&it, &headset).expect("looking down they see their body");
        keep("vr-body-down.png", &shows.pixels, [2 * shows.size[0], shows.size[1]]);
        let (skel, rig) = (it.wearer.skeleton(), it.rig.clone());
        let hips = skel.world_pos(rig.hips);
        for eye in 0..2 {
            assert!(shows.alpha(eye, Pose { at: hips, ..Pose::HERE }.flipped().at).is_none_or(|a| a > 200), "eye {eye}: the hips");
            let covered = (0..20).filter_map(|k| shows.alpha(eye, Pose { at: hips.with_y(hips.y * k as f32 / 20.0), ..Pose::HERE }.flipped().at)).filter(|a| *a > 200).count();
            assert!(covered >= 4, "eye {eye}: {covered} places between the hips and the ground");
            // Beside the body there is nothing.
            assert_ne!(shows.alpha(eye, Vec3::new(0.9, 0.2, -0.9)), Some(255));
        }
        let b = &it.boards[1];
        keep("vr-mirror.png", &it.overlay_side.read(&b.slots[b.shown.unwrap()].face).unwrap(), [2 * b.size[0], b.size[1]]);
        let up = |key: &str| stand_in::controls().overlays().iter().any(|(k, up, _)| k.ends_with(key) && *up);
        assert!(up("one.worn-body") && up("one.worn-mirror"));

        // They look up: nothing of the body is before their eyes, and nothing is drawn of it. The mirror closes.
        stand(-60.0);
        for _ in 0..60 {
            it.picture(&link, &devices, Default::default(), &headset, true, None).unwrap();
            std::thread::sleep(Duration::from_millis(8));
        }
        assert!(!up("one.worn-body") && !up("one.worn-mirror") && it.glass.is_none());
        assert!(it.boards.iter().all(|b| b.slots.len() + b.old.len() <= FRAMES_KEPT as usize + 2));
        it.cost.log(it.thrift.fine(), it.hz);
        it.end(&link);
        assert!(!stand_in::controls().overlays().iter().any(|(k, up, _)| k.contains("test.one") && *up));
    }

    /// SteamVR's own room makes every second of the headset's frames, and a game that loads makes none: the avatar and its mirror have a new picture
    /// in every one all the same. (They had one for each of the scene's: 36 a second in a headset of 72 Hz, and a step sideways was choppy.)
    #[test]
    fn every_frame_of_the_headset_has_its_picture_whatever_the_scene_does() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source() };
        stand(65.0);
        let Ok(it) = Running::new(&link, None, made_up(), How::default(), None, "test.four", &Shared::default()) else { return };
        let mut it = it.unwrap();
        let (devices, headset) = (seen::devices(&client), headset(&client));
        for scene in [45, 5] {
            stand_in::controls().game_hz.store(scene, Ordering::Relaxed);
            it.cost = Cost::default();
            let mut gone = 0;
            for _ in 0..90 {
                let since = Instant::now();
                it.picture(&link, &devices, Default::default(), &headset, true, glass()).unwrap();
                gone += u32::from(it.drawn != [Some(it.turn); 2]);
                std::thread::sleep(Duration::from_secs_f32(1.0 / 90.0).saturating_sub(since.elapsed()));
            }
            // (The first ones wait for the mirror to open. A loaded computer may hold one up, and give the mirror every second one for a while.)
            assert!(it.cost.frames >= 86 && it.cost.skipped == 0, "a scene at {scene} Hz: {} pictures of 90, {} waited", it.cost.frames, it.cost.waited);
            println!("a scene at {scene} Hz: {} pictures of 90, {gone} without the mirror's", it.cost.frames);
        }
        it.end(&link);
    }

    /// Without a new picture the body goes with the head's step, and does not stay behind in the room; as far as nobody steps, it stays.
    #[test]
    fn a_frame_without_a_picture_takes_the_body_along() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source() };
        stand(65.0);
        let Ok(it) = Running::new(&link, None, made_up(), How::default(), None, "test.five", &Shared::default()) else { return };
        let mut it = it.unwrap();
        let (devices, headset) = (seen::devices(&client), headset(&client));
        for _ in 0..3 {
            it.picture(&link, &devices, Default::default(), &headset, true, None).unwrap();
        }
        let sheet = || stand_in::controls().overlays().iter().find(|(k, ..)| k.ends_with("five.worn-body")).and_then(|o| o.2).map(|(_, m)| seen::pose(&m).at).unwrap();
        let (was, head) = (sheet(), it.sheet.unwrap().head);
        it.go_with(&link, head + Vec3::new(0.04, 0.0, 0.01), it.stood).unwrap();
        assert!((sheet() - was - Vec3::new(0.04, 0.0, -0.01)).length() < 1e-4, "{was:?} {:?}", sheet());
        // From the picture's own place each time, not from the last step.
        it.go_with(&link, head + Vec3::new(0.05, 0.0, 0.0), it.stood).unwrap();
        assert!((sheet() - was - Vec3::new(0.05, 0.0, 0.0)).length() < 1e-4);
        it.go_with(&link, head + Vec3::X, it.stood).unwrap();
        assert!((sheet() - was).length() < 1e-4, "no step is that long");
        it.end(&link);
    }

    /// The person walks by the stick: the play space goes on under a picture that is being drawn, and the head with it. The sheet stays before the
    /// head, wherever the two are, and goes with the head's own step alone.
    #[test]
    fn the_sheet_stays_before_a_head_whose_play_space_moves() {
        use orbiters_character::glam::Quat;
        let place = |x: f32, z: f32, yaw: f32| Pose::new(Vec3::new(x, 0.0, z), Quat::from_rotation_y(yaw));
        // The head in the raw space, and the play space there, then and now.
        let (raw, step) = (Vec3::new(0.3, 1.6, -0.2), Vec3::new(0.02, 0.0, 0.01));
        let (then, now) = (place(1.0, 2.0, 0.4), place(1.5, 1.4, 0.9));
        let seen_in = |space: Pose, p: Pose| space.inverse().of(p).flipped();
        let sheet = Pose::new(raw + Vec3::new(0.1, -0.5, -0.6), Quat::from_rotation_x(-0.7));
        let head = |space: Pose, at: Vec3| seen_in(space, Pose { at, ..Pose::HERE }).at;
        let (at, by) = gone_on(seen_in(then, sheet), head(then, raw), head(now, raw + step), Some(seen::matrix(then)), Some(seen::matrix(now)));
        let want = seen_in(now, Pose { at: sheet.at + step, ..sheet });
        assert!((at.at - want.at).length() < 1e-4 && at.turn.angle_between(want.turn) < 2e-3, "{at:?} {want:?}");
        assert!((by - step.length()).abs() < 1e-4);
        // Nobody knows where it stands: with the head, as it is seen.
        let (at, _) = gone_on(seen_in(then, sheet), head(then, raw), head(then, raw + step), None, None);
        assert!((at.at - seen_in(then, Pose { at: sheet.at + step, ..sheet }).at).length() < 1e-4);
    }

    /// A headset as fine as today's, and a person who looks about before a mirror: pictures of every size come and go, and what it holds stays
    /// little. Once the mirror is closed and nothing of the body is in view, it holds none of it.
    #[test]
    fn it_holds_little_however_they_look_about() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source() };
        stand(65.0);
        let Ok(it) = Running::new(&link, None, made_up(), How::default(), None, "test.three", &Shared::default()) else { return };
        let mut it = it.unwrap();
        let (devices, headset) = (seen::devices(&client), Headset { fine: 900.0, ..headset(&client) });
        // (SteamVR counts its frames: slower than these pictures come, so that several fall on one.)
        stand_in::controls().game_hz.store(90, Ordering::Relaxed);
        let bare = held(&it.adapter);
        let look = |it: &mut Running, down: f32, seconds: f32, mirror: bool| {
            let since = Instant::now();
            let mut most = 0;
            while since.elapsed().as_secs_f32() < seconds {
                stand(down + 12.0 * (since.elapsed().as_secs_f32() * 5.0).sin());
                it.picture(&link, &devices, Default::default(), &headset, true, glass().filter(|_| mirror)).unwrap();
                assert!(!mirror || since.elapsed().as_secs_f32() < 0.2 || it.boards[GLASS].shows(), "no mirror, looking {down} down, after {:?}", since.elapsed());
                most = most.max(it.worn.sheet_bytes() + it.boards.iter().map(Board::bytes).sum::<u64>());
                std::thread::sleep(Duration::from_millis(5));
            }
            most >> 20
        };
        let most = [65.0, 20.0, 75.0, 40.0].map(|down| look(&mut it, down, 2.5, true));
        println!("worn avatar: at most {most:?} MB drawn in and shown, {} MB more in this process", held(&it.adapter).saturating_sub(bare) >> 20);
        assert!(most.iter().all(|m| *m < 260), "{most:?} MB");
        look(&mut it, -60.0, 5.0, false);
        stand_in::controls().game_hz.store(0, Ordering::Relaxed);
        assert_eq!((it.worn.sheet_bytes(), it.boards.iter().map(Board::bytes).sum::<u64>()), (0, 0));
        it.cost.log(it.thrift.fine(), it.hz);
        // They look down again, and it ends with its pictures as large as they get: nothing of them stays.
        look(&mut it, 65.0, 0.5, true);
        let adapter = it.adapter.clone();
        it.end(&link);
        let after = held(&adapter);
        println!("worn avatar: {} MB with its avatar and device, {} MB once it is gone", bare >> 20, after >> 20);
        assert!(after < bare + (20 << 20), "{} MB stayed", after.saturating_sub(bare) >> 20);
    }

    /// The thread: it comes, stands still while the headset lies on the desk, and is gone with all it holds once it is told to end.
    #[test]
    fn it_comes_and_goes() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        stand(65.0);
        let d = Drawn::start(Start { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source(), luid: None, load: made_up(), how: How::default(), recall: vec![], face: None, key: "test.two".into() });
        let (devices, headset) = (seen::devices(&client), headset(&client));
        d.ask(|a| (a.devices, a.headset, a.shows) = (devices, Some(headset), true));
        let wait = |what: &str, is: &dyn Fn() -> bool| {
            let since = Instant::now();
            while !is() && since.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(5));
            }
            is() || d.ended() || panic!("{what}")
        };
        wait("it never stood", &|| d.stands());
        if d.ended() {
            // (No graphics card here.)
            return;
        }
        d.ask(|a| a.shows = false);
        wait("it stayed", &|| !d.stands());
        assert!(!d.ended());
        d.ask(|a| a.shows = true);
        wait("it did not come back", &|| d.stands());
        d.ask(|a| a.end = true);
        wait("it did not end", &|| d.ended());
        assert!(!d.stands() && !stand_in::controls().overlays().iter().any(|(k, up, _)| k.contains("test.two") && *up));
    }
}
