//! The avatar worn, drawn for the headset: a thread of its own, there while one is to be seen. It takes the avatars from the [`Wardrobe`], ready as
//! they are, and draws on the [`card`]'s one device: another avatar is there from one picture to the next. A frame: where everything will be when the picture is seen, one pose of the body, each eye's part of
//! it, and the mirror's every second time.
use super::card::{self, Card};
use super::face::Teller;
use super::glass::Hung;
use super::kept::News;
use super::on_card::{Arrival, Marks};
use super::on_time::OnTime;
use super::seen::{self, Device};
use super::since;
use super::surround::{self, Surround};
use super::timing::{Of, Timing};
use crate::overlay::space_lines::{LinedUp, Put};
use super::view::{self, Eye, Pane, Thrift, Took, Usual};
use super::wardrobe::{card_s_fault, Dress, Wardrobe};
use super::when::FADE;
use crate::overlay::home_walk;
use crate::overlay::orbit::pacing::{HighResTimer, AFTER_VSYNC};
use crate::overlay::slots::held_elsewhere;
use crate::overlay::worlds::interop::{Face, OverlaySide, RenderSide};
use crate::overlay::worlds::pacing::prediction;
use eframe::wgpu;
use orbiters_character::glam::{Vec2, Vec3};
use orbiters_character::light::{Around, Light};
use orbiters_character::stage::worn::{Look, Stance};
use orbiters_character::wear::{Calibration, HandInput, How, Input, Kept, Known, LinedBy, Point, Pose, Seen};
use orbiters_core::app_log::fault;
use orbiters_core::locks::*;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34, OverlayHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Under the menus (from 4), and the body over its mirror.
const BODY_ORDER: u32 = 2;
const MIRROR_ORDER: u32 = 1;
/// So much of a screen behind the mirror shows through the avatar in it.
const THROUGH: f32 = 0.55;
/// Which board is whose.
const BODY: usize = 0;
const GLASS: usize = 1;
/// A board that shows nothing keeps its pictures for this long.
const EMPTY_FOR: Duration = Duration::from_secs(2);
/// Its overlays' keys are waited for this long where a process that was ended has them still.
const HELD_FOR: Duration = Duration::from_secs(120);
/// This much more graphics memory than it had is worth a line in the log, bytes.
const MUCH_MORE: u64 = 512 << 20;
/// The tracked points come and go over this, seconds.
const MARKS_FADE: f32 = 0.18;
/// What is known of where the trackers sit is looked at again this often, and said where it is off by more than this, metres.
const KEPT_EVERY: Duration = Duration::from_secs(10);
/// What is told of a second tracking system changes in the log no more often than this.
const LINED_EVERY: Duration = Duration::from_secs(10);
const KEPT_OFF: f32 = 0.005;
/// The light on it goes to another side once whoever looks at it, by their mirror or by themselves, is so far from where they were, degrees; and how
/// fast it goes, for what `Light::follow` does.
const GLASS_SIDE: f32 = 25.0;
const OWN_SIDE: f32 = 100.0;
/// The room is looked at so long after the last menu was gone: SteamVR's own fades.
const UNCOVERED: Duration = Duration::from_millis(1200);
const LIGHT_GOES: f32 = 0.4;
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
/// While the card is busy the last picture goes along with the head so long before each of the headset's vsyncs: in time for the frame SteamVR makes
/// for it, and after most pictures are there.
const ALONG_BEFORE: Duration = Duration::from_micros(4500);
/// A picture the card has not made by then is not waited for any more: the next is of where the person is.
const GIVEN_UP: Duration = Duration::from_secs(1);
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
    /// Which one is worn, and since when that is asked for.
    pub avatar: String,
    pub since: Option<Instant>,
    pub devices: Vec<Device>,
    pub hands: [HandInput; 2],
    pub headset: Option<Headset>,
    pub shows: bool,
    /// Menus of ours or SteamVR's are open: they are before the room.
    pub covered: bool,
    /// Where the mirror stands (Unity's space) and how large it is, metres; none: it is closed.
    pub mirror: Option<(Pose, Vec2)>,
    /// How much of a screen behind the mirror shows through the avatar in it, 0 to 1.
    pub clear: f32,
    /// What hangs there with the picture in it.
    pub hung: Option<Hung>,
    pub calibrate: Option<Calibrate>,
    /// The trackers' outlines are to be seen, not only while the person calibrates.
    pub outlines: bool,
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
    /// A picture is in the mirror, and what hangs there with it goes with that.
    mirror: bool,
    /// It ended because the driver took the card's device.
    lost: bool,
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

pub struct Start {
    pub overlays: vr::OverlaySource,
    pub poses: vr::HeadPoseSource,
    pub luid: Option<u64>,
    /// The first one worn, and where they are had.
    pub avatar: String,
    pub wardrobe: Arc<Wardrobe>,
    pub how: How,
    /// Calibrations of before, the likeliest first.
    pub recall: Vec<Kept>,
    pub face: Option<Box<dyn Teller>>,
    pub lined: LinedUp,
    /// SteamVR's keys for its overlays begin with this.
    pub key: String,
    /// What the headset shows, for the light of what is round the person.
    pub sight: Option<surround::Sight>,
}

pub struct Drawn {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drawn {
    pub fn start(s: Start) -> Self {
        let shared = Arc::new(Shared::default());
        shared.ask.locked().avatar = s.avatar.clone();
        let to = shared.clone();
        let thread = std::thread::Builder::new().name("worn-avatar".into()).spawn(move || {
            let _on_time = OnTime::new();
            if let Err(e) = run(s, &to) {
                to.told.locked().lost = card_s_fault(&e);
                if !crate::overlay::slots::is_full(&e) {
                    log_warn!("the avatar in the headset: {e}", e = e);
                }
            }
            let mut told = to.told.locked();
            (told.stands, told.mirror) = (false, false);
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

    /// It places what hangs with the mirror's picture ([`Hung`]).
    pub fn carries_mirror(&self) -> bool {
        self.shared.told.locked().mirror
    }

    pub fn calibration(&self) -> Calibration {
        self.shared.told.locked().calibration.clone()
    }

    /// What came of the calibration since this was asked last.
    pub fn news(&self) -> Vec<News> {
        std::mem::take(&mut self.shared.told.locked().news)
    }

    /// Nothing is wrong with the avatar: the graphics card was reset under it.
    pub fn lost_its_card(&self) -> bool {
        self.shared.told.locked().lost
    }

    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}

/// Its overlays' keys end in these.
pub const PARTS: [&str; 2] = ["body", "mirror"];

pub fn overlay_key(key: &str, part: &str) -> String {
    format!("{key}.worn-{part}")
}

impl Drawn {
    /// It is to end at once, without fading; nobody waits for it yet.
    pub fn leave(&self) {
        self.shared.drop.store(true, Ordering::Relaxed);
        self.shared.bell.notify_one();
    }

    /// At once, without fading: its overlays are SteamVR's no more when this returns, and it has said all it says ([`Self::news`]).
    pub fn stop(&self) {
        self.leave();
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
    /// How fine its pictures were asked for last, and that they are to be no larger than that takes from now on.
    fine: f32,
    tight: bool,
    up: bool,
    alpha: f32,
    /// As SteamVR has it, metres.
    wide: f32,
    /// Its pictures are drawn into again as soon as they may be.
    quick: bool,
    /// How many pictures it has at most.
    most: usize,
    /// How many pictures were made for it.
    made: u32,
}

impl Board {
    pub(in crate::overlay) fn new(overlay: &vr::Overlay, key: &str, name: &str, order: u32) -> anyhow::Result<Self> {
        let handle = overlay.create(key, name).map_err(|c| fault(OVERLAY_ERROR, Some(c as i64), OVERLAY_ERROR))?; // i18n: not shown (the log)
        let _ = overlay.set_flag(handle, overlay_flag::SIDE_BY_SIDE_PARALLEL, true);
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, order);
        let _ = overlay.set_alpha(handle, 0.0);
        Ok(Self { handle, slots: vec![], shown: None, last: None, old: vec![], size: [0; 2], roomy: None, fine: 0.0, tight: false, up: false, alpha: 0.0, wide: 0.0, quick: false, most: FRAMES_KEPT as usize + 2, made: 0 })
    }

    /// It may have this many pictures, where it must not stand still. SteamVR counts the game's frames, not the headset's: beside a game at half the
    /// headset's rate three of them are six pictures long. One more is made only when none is free.
    pub(in crate::overlay) fn at_most(&mut self, pictures: usize) {
        self.most = pictures;
    }

    /// How fine what is drawn next is. A coarser one is smaller at once: in the size before, it took the card as long as that, and was judged by it.
    pub(in crate::overlay) fn made_for(&mut self, fine: f32) {
        self.tight |= fine < self.fine;
        self.fine = fine;
    }

    /// How large each eye's picture is made, for one that needs `need`: as it was while that does, so that nothing is made anew with every breath.
    pub(in crate::overlay) fn sized(&mut self, need: [u32; 2], now: Instant) -> [u32; 2] {
        let fits = need[0] <= self.size[0] && need[1] <= self.size[1];
        let much = u64::from(self.size[0]) * u64::from(self.size[1]) * 2 > 3 * u64::from(need[0]) * u64::from(need[1]);
        self.roomy = (fits && much).then(|| self.roomy.unwrap_or(now));
        let size = if !fits {
            [need[0].max(self.size[0]), need[1].max(self.size[1])]
        } else if (std::mem::take(&mut self.tight) && need != self.size) || self.roomy.is_some_and(|r| now.duration_since(r) > Duration::from_secs(2)) {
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
        if self.count() >= self.most {
            return Ok(None);
        }
        let (picture, face) = side.fresh_of(device, [2 * self.size[0], self.size[1]])?;
        self.made += 1;
        self.slots.push(Slot { picture, face, left: None });
        Ok(Some(self.slots.len() - 1))
    }

    /// Lets go of what it needs no more, and says how many there were: pictures of another size, and all of them once it has shown none for a
    /// while (the mirror is closed, nothing of the body is in view).
    pub(in crate::overlay) fn tidy(&mut self, frame: Option<u32>, now: Instant) -> usize {
        let had = self.slots.len() + self.old.len();
        let quick = self.quick;
        self.old.retain(|s| !s.done(frame, now, quick));
        if !self.shows() && self.slots.iter().all(|s| s.left.is_none_or(|(_, at)| now.duration_since(at) > EMPTY_FOR)) {
            self.slots.clear();
            self.size = [0; 2];
        }
        had - self.slots.len() - self.old.len()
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

    fn count(&self) -> usize {
        self.slots.len() + self.old.len() + usize::from(self.last.is_some())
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
    /// Those too late by what took longest of the turn before ([`PARTS_OF_A_TURN`]).
    late_by: [u32; 6],
    /// Seconds: how old its poses were as SteamVR was given a picture, and how far ahead of that it was seen.
    age: f64,
    ahead: f64,
    /// The farthest its sheet was put right by since its poses, metres; all of that together, and how many of them by more than [`FAR`].
    righted: f32,
    righted_all: f64,
    righted_far: u32,
    /// Seconds: the pose; asking the card; until the card had it.
    pose: f64,
    record: f64,
    card: f64,
    /// Seconds: handing it to SteamVR.
    hand: f64,
    /// The longest turn, by which part, and how many seconds after the first one.
    worst: f64,
    worst_in: usize,
    worst_at: f64,
    /// How late the thread was woken at most, seconds.
    overslept: f32,
    most: [u32; 2],
    dropped: u32,
    held: Held,
    timing: Timing,
}

/// Graphics memory at its most, bytes: what everything is drawn in, the pictures SteamVR reads, and all of this process's as Windows counts it.
#[derive(Clone, Copy, Default)]
struct Held {
    sheet: u64,
    shared: u64,
    all: u64,
}

/// A turn that takes no longer than its frame was late for what lies between: it was woken too late, or was not let run.
const PARTS_OF_A_TURN: [&str; 6] = ["the pose", "recording", "the card", "handing over", "between", "waking"]; // i18n: not shown (the log's words)
const BETWEEN: usize = 4;
const WAKING: usize = 5;
/// A sheet put right by more than this was drawn for a head that is elsewhere by now, metres.
const FAR: f32 = 0.03;

/// What a turn took longest for, of the seconds its first four parts took and the frame's.
fn longest(parts: [f64; 4], frame: f64) -> usize {
    if parts.iter().sum::<f64>() < 0.9 * frame {
        return BETWEEN;
    }
    (0..4).max_by(|a, b| parts[*a].total_cmp(&parts[*b])).unwrap_or(BETWEEN)
}

/// How long until the thread's next turn: just after the headset's vsync, once a frame. `since` that vsync, and `ago` the last turn began, seconds.
/// A turn that took too long is followed by the next at once while there is time in the frame: slept until the vsync after it, one that ended
/// within 2 ms of its frame's end cost a whole frame more.
pub(in crate::overlay) fn next_turn(hz: f32, since: f32, ago: Option<f32>) -> Duration {
    let period = 1.0 / if hz.is_finite() { hz.clamp(30.0, 240.0) } else { 90.0 };
    let past = (since - AFTER_VSYNC.as_secs_f32()).rem_euclid(period);
    let ago = ago.unwrap_or(f32::MAX);
    if past < period / 2.0 && ago > past + period / 4.0 {
        return Duration::ZERO;
    }
    let wait = period - past;
    // (The timer rang a little early and the turn was short: this frame had its own.)
    Duration::from_secs_f32(if wait + ago < period / 2.0 { wait + period } else { wait })
}

/// How long until the last picture goes along, `since` the headset's vsync.
fn until_along(hz: f32, since: f32) -> Duration {
    let period = 1.0 / if hz.is_finite() { hz.clamp(30.0, 240.0) } else { 90.0 };
    let left = period - since.rem_euclid(period) - ALONG_BEFORE.as_secs_f32();
    // (It just went.)
    Duration::from_secs_f32(if left < 0.0005 { left + period } else { left }.max(0.0005))
}

/// For the log: of the trackers SteamVR's places for them, parts of the body and centimetres; seconds.
struct Fits(String);

impl std::fmt::Display for Fits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl orbiters_core::app_log::Plain for Fits {
    fn plain(&self) -> String {
        self.0.clone()
    }
}

impl Cost {
    /// `frames` of the headset passed without a turn, for what took longest of the last one.
    fn too_late(&mut self, frames: u32, by: usize) {
        self.late += frames;
        self.late_by[by] += frames;
        self.timing.late(frames);
    }

    /// How many of the headset's frames with something of it in view had a new picture, 0 to 1.
    fn share(&self) -> f64 {
        f64::from(self.frames) / f64::from((self.frames + self.skipped + self.waited + self.late).max(1))
    }

    fn log(&self, fine: f32, hz: f32) {
        let hundredths = |v: f64| (v * 100.0).round() / 100.0;
        let ms = |s: f64| hundredths(s * 1000.0 / f64::from(self.frames.max(1)));
        log_info!(
            "worn avatar: {pictures} pictures, a new one in {share} % of the headset's frames at {hz} Hz ({over} passed over, {waited} without a free one, {late} too late: {late_pose} for the pose, {late_record} for recording, {late_card} for the card, {late_hand} for handing over, {late_waking} for being woken late, by {overslept} ms at most, {late_between} between two turns), its pose {age} ms old when handed over and {ahead} ms before it was seen, put right by {righted} mm at most and {righted_usual} usually, {righted_far} times by more than {far} mm, {pose} ms pose, {record} ms recording, {card} ms until the card had it, {hand} ms handing over, {worst} ms at worst ({worst_in}, {worst_at} s after the first), an eye at most {w} x {h}, fineness {fine}, {dropped} of SteamVR's frames dropped", // i18n: not shown (the log)
            pictures = self.frames,
            share = hundredths(self.share() * 100.0),
            hz = f64::from(hz).round(),
            over = self.skipped,
            waited = self.waited,
            late = self.late,
            late_pose = self.late_by[0],
            late_record = self.late_by[1],
            late_card = self.late_by[2],
            late_hand = self.late_by[3],
            late_waking = self.late_by[WAKING],
            overslept = hundredths(f64::from(self.overslept) * 1000.0),
            late_between = self.late_by[BETWEEN],
            age = ms(self.age),
            ahead = ms(self.ahead),
            righted = hundredths(f64::from(self.righted) * 1000.0),
            righted_usual = ms(self.righted_all),
            righted_far = self.righted_far,
            far = hundredths(f64::from(FAR) * 1000.0),
            pose = ms(self.pose),
            record = ms(self.record),
            card = ms(self.card),
            hand = ms(self.hand),
            worst = hundredths(self.worst * 1000.0),
            worst_in = orbiters_core::app_log::Word(PARTS_OF_A_TURN[self.worst_in]),
            worst_at = self.worst_at.round(),
            w = self.most[0],
            h = self.most[1],
            fine = hundredths(f64::from(fine)),
            dropped = self.dropped
        );
        // (A line of its own: the log cuts one that is too long.)
        log_info!(
            "worn avatar: graphics memory at most {all} MB in this process, {shared} MB of them pictures SteamVR reads, {sheet} MB what they are drawn in", // i18n: not shown (the log)
            all = self.held.all >> 20,
            shared = self.held.shared >> 20,
            sheet = self.held.sheet >> 20
        );
    }
}

/// Takes the overlays away where the thread panics: SteamVR kept them for as long as the process ran, and with their keys in use no
/// avatar could be shown again (60535, then 60538).
struct OnPanic<'a> {
    overlays: &'a vr::OverlaySource,
    handles: [vr::OverlayHandle; 2],
    wardrobe: &'a Wardrobe,
}
impl Drop for OnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.overlays.with(|o| {
                for h in self.handles {
                    let _ = o.destroy(h);
                }
            });
            self.wardrobe.lost_the_worn();
        }
    }
}

fn run(s: Start, shared: &Shared) -> anyhow::Result<()> {
    let Start { overlays, poses, luid, avatar: _, wardrobe, how, recall, face, lined, key, sight } = s;
    let s = Link { overlays, poses, lined };
    let Some(mut it) = Running::new(&s, luid, &wardrobe, how, face, &key, shared)? else { return Ok(()) };
    let _left = OnPanic { overlays: &s.overlays, handles: it.boards.each_ref().map(|b| b.handle), wardrobe: &wardrobe };
    it.dress.wearer.recall(recall);
    it.surround = sight.and_then(|f| Surround::start(f).ok());
    let ended = it.go(&s, &wardrobe, shared);
    if let Some(took) = it.took.take() {
        took.log(false);
    }
    let last = it.kept(true, &[], Instant::now());
    shared.told.locked().news.extend(last);
    it.cost.log(it.thrift.fine(), it.hz);
    it.cost.timing.log(Instant::now());
    // (Whatever failed first, a card that is gone is why. It says so a moment later.)
    let since = Instant::now();
    while ended.is_err() && !it.card.is_gone() && since.elapsed() < Duration::from_millis(300) {
        let _ = it.card.device.poll(wgpu::PollType::Poll);
        std::thread::sleep(Duration::from_millis(5));
    }
    let lost = it.card.lost();
    wardrobe.give_back(it.end(&s));
    if lost { Err(fault(card::LOST, None, card::LOST)) } else { ended }
}

/// This process's graphics memory, bytes.
pub(super) fn held(adapter: &wgpu::Adapter) -> u64 {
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

/// What each eye sees of the body, and a little beyond.
fn body_looks(head: Pose, eyes: [(Pose, [f32; 4]); 2]) -> [Look; 2] {
    eyes.map(|(at, [l, r, d, u])| Look::eye(Pose::new(at.at, head.turn), [l - BEYOND, r + BEYOND, d - BEYOND, u + BEYOND]))
}

/// Where the head is when what SteamVR is given now is seen (Unity's space), and how far off that is, seconds.
fn head_next(s: &Link, headset: &Headset) -> (f32, Option<Vec3>) {
    let left = prediction(0.0, 0.0, headset.hz, s.poses.time_since_vsync().unwrap_or(0.0), headset.photons, 0.0);
    (left, s.poses.head_at(left).map(|h| seen::pose(&h).flipped().at))
}

/// SteamVR, for the thread.
struct Link {
    overlays: vr::OverlaySource,
    poses: vr::HeadPoseSource,
    lined: LinedUp,
}

struct Running {
    card: Arc<Card>,
    /// The avatar.
    dress: Dress,
    face: Option<Box<dyn Teller>>,
    /// The one asked for cannot be had, and why: this one fades away.
    refused: Option<anyhow::Error>,
    /// How it got ready, until that is said.
    took: Option<GotReady>,
    /// How late the last turn was woken, seconds, and when the one before ended.
    overslept: f32,
    ended: Option<Instant>,
    /// The card's own times.
    times: Option<Marks>,
    /// What waits for a picture.
    arrival: Option<Arrival>,
    render: RenderSide,
    overlay_side: OverlaySide,
    /// The body's, the mirror's.
    boards: [Board; 2],
    /// Where the mirror stands (Unity's space) and how large it is, while it is open or going.
    glass: Option<(Pose, Vec2)>,
    /// What hangs there with its picture, and what that was as it was placed last, as large.
    hung: Option<Hung>,
    hangs: Option<(Hung, Vec2)>,
    /// The tracked points, and how much of them is seen: as the person calibrates, and the trackers' outlines alone while no game runs.
    outlines: bool,
    points: Vec<Point>,
    marks: f32,
    ink: Vec3,
    /// The calibration as it was said last, when, and how often one was ended and made then.
    kept: Option<Kept>,
    kept_at: Instant,
    /// How each second tracking system was said to be lined up, and when.
    lined_said: (Vec<(LinedBy, u32)>, Instant),
    counts: (u32, u32),
    thrift: Thrift,
    /// Seconds a picture takes from its poses to the card having it: the usual one, for the moment the next is drawn for. (By their mean, one that the
    /// card was busy for had the next ones drawn for a frame too late.)
    ready: Usual,
    alpha: f32,
    glass_alpha: f32,
    clear: f32,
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
    /// What the driver had lined up then.
    lined: Put,
    /// There was no picture free to draw into.
    waits: bool,
    hz: f32,
    /// When the memory was looked at.
    weighed: Instant,
    last: Option<Instant>,
    /// When its first turn began, and what the last one took longest for.
    first: Option<Instant>,
    longest: usize,
    /// Flushes to come for pictures let go of, how many those were, and this process's memory as it was said last.
    flushes: u32,
    let_go: u32,
    said_held: u64,
    /// The scene's last frame.
    scene: Option<u32>,
    poses: Box<[vr::Pose; vr::MAX_DEVICES]>,
    /// Since when SteamVR only guesses where each is.
    guessed: Box<seen::Guessed>,
    seen: Vec<Seen>,
    palettes: [Vec<orbiters_character::glam::Mat4>; 2],
    /// The light on it, what that goes to, from which side they are looked at (degrees), and what is known of the room.
    light: Light,
    lit: Light,
    from: Option<f32>,
    around: Around,
    surround: Option<Surround>,
    /// When a menu was last before the room: what is seen of it then, and while that fades, is the menu's colors.
    covered: Instant,
    cost: Cost,
}

/// How long each part of getting ready took.
struct GotReady {
    all: Duration,
    boards: Duration,
    card: Duration,
    sides: Duration,
    avatar: Duration,
    /// This process's graphics memory then, bytes.
    memory: u64,
}

impl GotReady {
    /// Said as the person sees the avatar first, with how long that was from SteamVR's start on; or once it goes unseen.
    fn log(&self, seen: bool) {
        let since = if seen {
            since::mark(since::Mark::Seen, SystemTime::now());
            since::told().unwrap_or_default()
        } else {
            "; it was not seen".into() // i18n: not shown (the log)
        };
        log_info!(
            "worn avatar: ready after {all} ms: {boards} its overlays, {card} waiting for the card's device, {sides} what SteamVR's pictures go through, {avatar} waiting for the avatar; this process has {memory} MB of graphics memory{since}", // i18n: not shown (the log)
            all = self.all.as_millis(),
            boards = self.boards.as_millis(),
            card = self.card.as_millis(),
            sides = self.sides.as_millis(),
            avatar = self.avatar.as_millis(),
            memory = self.memory >> 20,
            since = Fits(since)
        );
    }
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

/// The overlays while the rest is made: SteamVR's no more where that fails.
struct Boards<'a> {
    all: Vec<Board>,
    overlays: &'a vr::OverlaySource,
}
impl Boards<'_> {
    fn keep(mut self) -> Vec<Board> {
        std::mem::take(&mut self.all)
    }
}
impl Drop for Boards<'_> {
    fn drop(&mut self) {
        if !self.all.is_empty() {
            let _ = self.overlays.with(|o| self.all.iter().for_each(|b| b.destroy(o)));
        }
    }
}

impl Running {
    /// All it needs, and the avatar as soon as that is ready. None: not wanted any more.
    fn new(s: &Link, luid: Option<u64>, wardrobe: &Wardrobe, how: How, mut face: Option<Box<dyn Teller>>, key: &str, shared: &Shared) -> anyhow::Result<Option<Self>> {
        let began = Instant::now();
        let gone = || shared.drop.load(Ordering::Relaxed) || shared.ask.locked().end;
        // The overlay before this one may have them still.
        let made = |name: &str, order| loop {
            match s.overlays.with(|o| Board::new(o, &overlay_key(key, name), "Orbiters", order)) { // i18n: not shown (a name for SteamVR)
                None => return Err(fault(GONE, None, GONE)),
                Some(Err(e)) if held_elsewhere(&e) && !gone() && began.elapsed() < HELD_FOR => std::thread::sleep(Duration::from_millis(250)),
                Some(made) => return made,
            }
        };
        let [body, mirror] = PARTS;
        let mut boards = Boards { all: vec![made(body, BODY_ORDER)?], overlays: &s.overlays };
        boards.all.push(made(mirror, MIRROR_ORDER)?);
        let placed = began.elapsed();
        let card = card::of(luid)?;
        let opened = began.elapsed();
        let (render, overlay_side) = (RenderSide::new(&card.device)?, OverlaySide::new(card.luid)?);
        let shared_with = began.elapsed();
        let mut dress = loop {
            if gone() {
                return Ok(None);
            }
            // (It is not to wait here with a card that is over: the avatar is made on the next, which there is once this one is let go of.)
            if card.is_gone() {
                return Err(fault(card::LOST, None, card::LOST));
            }
            let avatar = shared.ask.locked().avatar.clone();
            match wardrobe.take(&avatar, &card) {
                Some(dress) => break dress?,
                None => wardrobe.wait(Duration::from_millis(50)),
            }
        };
        dress.wearer.begin(how);
        if let Some(f) = &mut face {
            f.wears(dress.shapes.clone());
        }
        let all = began.elapsed();
        since::mark(since::Mark::Wanted, SystemTime::now() - all);
        let took = GotReady { all, boards: placed, card: opened - placed, sides: shared_with - opened, avatar: all - shared_with, memory: held(&card.adapter) };
        let Ok(boards) = <[Board; 2]>::try_from(boards.keep()) else { unreachable!("two were made") };
        let (times, arrival) = (Marks::new(&card.device, &card.queue), Arrival::new(&card.device));
        Ok(Some(Self {
            card,
            dress,
            face,
            refused: None,
            took: Some(took),
            overslept: 0.0,
            ended: None,
            times,
            arrival,
            render,
            overlay_side,
            boards,
            glass: None,
            hung: None,
            hangs: None,
            outlines: false,
            points: vec![],
            marks: 0.0,
            ink: Vec3::ONE,
            kept: None,
            kept_at: began,
            lined_said: (vec![], began),
            counts: (0, 0),
            thrift: Thrift::default(),
            ready: Usual::default(),
            alpha: 0.0,
            glass_alpha: 0.0,
            clear: 0.0,
            turn: 0,
            drawn: [None; 2],
            sheet: None,
            stood: None,
            lined: Put::default(),
            waits: false,
            hz: 90.0,
            weighed: began,
            last: None,
            first: None,
            longest: BETWEEN,
            flushes: 0,
            let_go: 0,
            said_held: 0,
            scene: None,
            poses: Box::new([vr::Pose::default(); vr::MAX_DEVICES]),
            guessed: Box::new([f32::INFINITY; vr::MAX_DEVICES]),
            seen: vec![],
            palettes: Default::default(),
            light: Light::default(),
            lit: Light::default(),
            from: None,
            around: Around::default(),
            covered: Instant::now(),
            surround: None,
            cost: Cost::default(),
        }))
    }

    /// Another avatar, from this picture to the next: the person, their trackers and their mirror stay as they are.
    fn put_on(&mut self, mut new: Dress, since: Option<Instant>, wardrobe: &Wardrobe) {
        let began = Instant::now();
        new.wearer.goes_on(&self.dress.wearer);
        new.worn.takes_over(&mut self.dress.worn);
        if let Some(f) = &mut self.face {
            f.wears(new.shapes.clone());
        }
        self.thrift.begin(began);
        wardrobe.give_back(std::mem::replace(&mut self.dress, new));
        log_info!("worn avatar: another one is worn {ms} ms after it was asked for, {here} of them here", ms = since.map_or(0, |s| s.elapsed().as_millis()), here = began.elapsed().as_millis()); // i18n: not shown (the log)
    }

    /// The light of what is round the person, as their headset shows it; from beside their mirror while that is there, else from beside themselves.
    fn lights(&mut self, s: &Link, head: Pose, eyes: [(Pose, [f32; 4]); 2], now: Instant, dt: f32) {
        let yaw = |v: Vec3| v.x.atan2(v.z).to_degrees();
        let ahead = head.turn * Vec3::Z;
        let glass = self.glass.filter(|_| self.glass_alpha > 0.0);
        let (side, most) = glass.map_or((yaw(ahead), OWN_SIDE), |(at, _)| (yaw(at.at - head.at), GLASS_SIDE));
        // (It is no lamp on their head: they turn a good deal before it goes along.)
        let turned = self.from.is_none_or(|f| ((side - f + 180.0).rem_euclid(360.0) - 180.0).abs() > most);
        let first = self.from.is_none();
        // (A menu that opened since is in it.)
        let seen = self.surround.as_ref().and_then(|s| s.seen().filter(|_| s.since().is_some_and(|l| l > self.covered)));
        if turned {
            self.from = Some(side);
        }
        if turned || seen.is_some() {
            self.around.look(seen.into_iter().flatten());
            self.lit = self.around.light(self.from.unwrap_or(side));
        }
        if first {
            self.light = self.lit;
        }
        self.light.follow(self.lit.nearest(&self.light), dt * LIGHT_GOES);
        if self.alpha >= 1.0 && now.saturating_duration_since(self.covered) >= UNCOVERED && self.surround.as_ref().is_some_and(|r| r.due(self.around.unknown(ahead), now)) && s.overlays.with(|o| o.is_dashboard_visible()) == Some(false) {
            let [body, _] = body_looks(head, eyes);
            let look = surround::Look { eye: eyes[0].0, sides: eyes[0].1, body: self.dress.worn.seen(&body).map(|b| (head.turn, b)), glass };
            self.surround.as_mut().unwrap().look(look, now);
        }
    }

    /// Its overlays are SteamVR's no more. Answers the avatar.
    fn end(mut self, s: &Link) -> Dress {
        self.surround = None;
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
        let _ = self.card.device.poll(wgpu::PollType::wait_indefinitely());
        self.overlay_side.flush();
        self.dress
    }

    fn go(&mut self, s: &Link, wardrobe: &Wardrobe, shared: &Shared) -> anyhow::Result<()> {
        let timer = HighResTimer::new();
        // (What it asked SteamVR for so far is of no picture.)
        vr::session::took();
        loop {
            let (devices, hands, headset, shows, mirror, calibrate, end, other) = {
                let mut a = shared.ask.locked();
                (self.ink, self.clear, self.hung, self.outlines) = (a.ink, a.clear, a.hung, a.outlines);
                if a.covered {
                    self.covered = Instant::now();
                }
                // (The files of the one that has a stand-in may have come.)
                let same = a.avatar == self.dress.avatar;
                let other = (!same || self.dress.stands_in).then(|| (a.avatar.clone(), a.since.filter(|_| !same)));
                (a.devices.clone(), a.hands, a.headset, a.shows, a.mirror, a.calibrate.take(), a.end, other)
            };
            if shared.drop.load(Ordering::Relaxed) || (end && self.alpha == 0.0) {
                return Ok(());
            }
            if self.card.lost() {
                return Err(fault(card::LOST, None, card::LOST));
            }
            // (Until it is ready the one worn stays.)
            match other {
                Some((avatar, since)) if !end => match wardrobe.take(&avatar, &self.card) {
                    Some(Ok(dress)) => {
                        self.refused = None;
                        self.put_on(dress, since, wardrobe);
                    }
                    Some(Err(e)) => self.refused = Some(e),
                    None => {}
                },
                _ => self.refused = None,
            }
            if self.alpha == 0.0 {
                if let Some(why) = self.refused.take() {
                    return Err(why);
                }
            }
            match calibrate {
                Some(Calibrate::Start) => self.dress.wearer.start_calibrating(),
                Some(Calibrate::Finish) => self.dress.wearer.finish_calibrating(),
                Some(Calibrate::Cancel) => self.dress.wearer.cancel_calibrating(),
                None => {}
            }
            let shows = shows && !end && self.refused.is_none();
            let Some(headset) = headset.filter(|_| shows || self.alpha > 0.0) else {
                // The headset lies on the desk: nothing is worked out until it is back.
                (self.last, self.ended) = (None, None);
                shared.told.locked().mirror = false;
                self.flush_one();
                let a = shared.ask.locked();
                if !a.end && !a.shows && !shared.drop.load(Ordering::Relaxed) {
                    drop(shared.bell.wait_timeout(a, Duration::from_millis(250)));
                }
                continue;
            };
            let since = s.poses.time_since_vsync().unwrap_or(0.0);
            let (asleep, long) = (Instant::now(), next_turn(headset.hz, since, self.last.map(|l| l.elapsed().as_secs_f32())));
            timer.sleep(long, true);
            let slept = asleep.elapsed().saturating_sub(long);
            self.overslept = slept.as_secs_f32();
            if let Some(ended) = self.ended {
                let t = &mut self.cost.timing;
                t.add(Of::Between, asleep.saturating_duration_since(ended).as_secs_f64());
                t.add(Of::Asleep, long.as_secs_f64());
                t.add(Of::Woken, slept.as_secs_f64());
            }
            self.picture(s, &devices, hands, &headset, shows, mirror)?;
            self.ended = Some(Instant::now());
            let news = self.kept(false, &devices, Instant::now());
            let mut told = shared.told.locked();
            (told.stands, told.mirror) = (self.alpha > 0.0, self.carries());
            told.news.extend(news);
            if told.calibration != *self.dress.wearer.calibration() {
                told.calibration = self.dress.wearer.calibration().clone();
            }
        }
    }

    /// What is new of the person's calibration: they calibrated, what is known of a second tracking system became better, or it does not hold any
    /// more. `last`: it is asked once more, and then not again.
    fn kept(&mut self, last: bool, devices: &[Device], now: Instant) -> Option<News> {
        let c = self.dress.wearer.calibration();
        let counts = (c.ended, c.finished);
        let was = std::mem::replace(&mut self.counts, counts);
        if !last && c.known != Known::None && c.second != self.lined_said.0 && now.duration_since(self.lined_said.1) >= LINED_EVERY {
            self.lined_said = (c.second.clone(), now);
            self.log_calibration(devices);
        }
        if counts.0 != was.0 {
            self.log_calibration(devices);
            return self.kept.take().map(News::Ended);
        }
        if counts.1 == was.1 && !last && now.duration_since(self.kept_at) < KEPT_EVERY {
            return None;
        }
        self.kept_at = now;
        let kept = self.dress.wearer.kept().filter(|_| c.known == Known::Done)?;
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
        let c = self.dress.wearer.calibration();
        let each = c.trackers.iter().map(|t| {
            let said = devices.iter().find(|d| d.id == t.id).and_then(|d| d.said);
            let off = t.part.map_or(String::new(), |p| format!(", {} cm from it", (p.distance(t.at.at) * 100.0).round())); // i18n: not shown (the log)
            match t.role {
                Some(part) => format!("{}: {part:?}{off} (SteamVR has it as {said:?})", t.id), // i18n: not shown (the log)
                None => format!("{}: none, {:?} (SteamVR has it as {said:?})", t.id, t.why), // i18n: not shown (the log)
            }
        });
        let each = each.collect::<Vec<_>>().join("; ");
        log_info!("worn avatar: the trackers are {known}, calibrated {times} times here and let go of {ended} times: {each}; {away} more that were never tracked; a second tracking system is lined up by, and was put elsewhere: {second}", known = Fits(format!("{:?}", c.known)), times = c.finished, ended = c.ended, each = Fits(each), away = c.away, second = Fits(format!("{:?}", c.second))); // i18n: not shown (the log)
    }

    /// Direct3D 11 destroys one of the pictures let go of at a flush, and only once the card is done with it (the render device lets go of its side as
    /// it is asked for the next picture): one flush for several left the others, up to 68 MB each, until some later one (2.4 GB with no menu up,
    /// 2026-12-30).
    fn flush_one(&mut self) {
        if self.flushes > 0 {
            self.flushes -= 1;
            self.overlay_side.flush();
        }
    }

    /// Whose the memory is, each time this process has much more of it than when that was said last.
    fn say_held(&mut self) {
        let all = held(&self.card.adapter);
        self.said_held = self.said_held.min(all);
        if all < self.said_held + MUCH_MORE {
            return;
        }
        self.said_held = all;
        let made: u32 = self.boards.iter().map(|b| b.made).sum();
        log_info!(
            "worn avatar: graphics memory of this process is {all} MB now: {body} MB the body's {bodies} pictures, {mirror} MB the mirror's {mirrors}, {sheet} MB what they are drawn in; {made} pictures made and {let_go} let go of so far, {flushes} flushes to come", // i18n: not shown (the log)
            all = all >> 20,
            body = self.boards[BODY].bytes() >> 20,
            bodies = self.boards[BODY].count(),
            mirror = self.boards[GLASS].bytes() >> 20,
            mirrors = self.boards[GLASS].count(),
            sheet = self.dress.worn.sheet_bytes() >> 20,
            made = made,
            let_go = self.let_go,
            flushes = self.flushes
        );
    }

    fn picture(&mut self, s: &Link, devices: &[Device], hands: [HandInput; 2], headset: &Headset, shows: bool, mirror: Option<(Pose, Vec2)>) -> anyhow::Result<()> {
        let began = Instant::now();
        let dt = self.last.replace(began).map_or(1.0 / headset.hz, |l| began.duration_since(l).as_secs_f32().min(0.25));
        // Frames of the headset that passed without a turn of this.
        let missed = (dt * headset.hz).round().clamp(1.0, 1000.0) as u32 - 1;
        self.hz = headset.hz;
        let first = *self.first.get_or_insert(began);
        // What made this one late; and what makes the next one, should this end early.
        let late_for = std::mem::replace(&mut self.longest, BETWEEN);
        let late_for = if late_for == BETWEEN && self.overslept * headset.hz > 0.25 { WAKING } else { late_for };
        self.cost.overslept = self.cost.overslept.max(self.overslept);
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
        self.cost.timing.add(Of::Phase, f64::from(since));
        let ahead = prediction(self.ready.get().unwrap_or(0.004), 0.0, headset.hz, since, headset.photons, 0.0);
        self.stood = home_walk::stands(&s.poses);
        if !s.poses.poses_at(ahead, &mut self.poses) {
            return Err(fault(GONE, None, GONE));
        }
        seen::places(devices, &self.poses, &mut self.guessed, dt, &mut self.seen);
        let Some(head) = self.seen.iter().find(|s| s.what == orbiters_character::wear::What::Head).and_then(|s| s.pose) else {
            // It has no place without the headset's.
            self.alpha = toward(self.alpha, false);
            self.fade(s);
            return Ok(());
        };
        self.alpha = toward(self.alpha, shows);
        if let Some(f) = &mut self.face {
            f.now(dt, self.glass_alpha > 0.0 || mirror.is_some(), self.dress.wearer.face_told());
        }
        let put = *s.lined.locked();
        let by = moved_by(&std::mem::replace(&mut self.lined, put), &put, self.stood.as_ref(), head);
        self.dress.wearer.room(self.stood.as_ref().map(seen::pose), put.devices, by);
        self.dress.wearer.step(&Input { seen: &self.seen, hands, dt });
        self.glass = mirror.or(self.glass);
        self.glass_alpha = toward(self.glass_alpha, mirror.is_some() && shows);
        if mirror.is_none() && self.glass_alpha == 0.0 && self.glass.take().is_some() {
            self.unseen(GLASS, began);
        }
        let calibrates = self.dress.wearer.calibration().known == Known::Calibrating;
        self.marks = (self.marks + (if calibrates || self.outlines { dt } else { -dt }) / MARKS_FADE).clamp(0.0, 1.0);
        match self.marks {
            m if m <= 0.0 => self.points.clear(),
            _ if calibrates => self.dress.wearer.points(&mut self.points),
            _ => self.dress.wearer.outlines(&mut self.points),
        }
        let gone: usize = self.boards.iter_mut().map(|b| b.tidy(frame, began)).sum();
        if gone > 0 {
            self.let_go += gone as u32;
            self.flushes = self.flushes.max(2) + gone as u32;
        }
        self.flush_one();
        if began.duration_since(self.weighed) > Duration::from_secs(1) {
            self.weighed = began;
            let h = &mut self.cost.held;
            h.all = h.all.max(held(&self.card.adapter));
            h.shared = h.shared.max(self.boards.iter().map(Board::bytes).sum());
            h.sheet = h.sheet.max(self.dress.worn.sheet_bytes());
            self.say_held();
        }
        let posed = began.elapsed().as_secs_f64();
        if self.thrift.halves() && !view::due(self.drawn[BODY], this, 2) {
            if self.sheet.is_some() {
                self.cost.skipped += 1;
                self.cost.too_late(missed, late_for);
            }
            return self.go_with(s, head.flipped().at, self.stood);
        }

        for (k, p) in self.palettes.iter_mut().enumerate() {
            self.dress.wearer.palette(k == 1, p);
        }
        self.dress.worn.stands([&self.palettes[0], &self.palettes[1]]);
        self.dress.worn.mark(&self.card.device, &self.card.queue, &self.points, self.ink, view::eased(self.marks));
        let eyes = headset.eyes.map(|e| (head.of(e.at).flipped(), e.sides));
        // Its face is in the mirror alone.
        let glass = self.glass_alpha > 0.0 && view::due(self.drawn[GLASS], this, self.thrift.mirror_every());
        let in_view = |l: &Look| self.dress.worn.seen(l).is_some();
        let body = body_looks(head.flipped(), eyes).iter().any(in_view);
        let mirrored = glass && self.glass.is_some_and(|(at, large)| eyes.iter().filter_map(|e| Look::mirror(e.0.at, at, large)).any(|l| in_view(&l)));
        if !body && !mirrored {
            if !self.points.is_empty() {
                // (Where they are was written for nothing: it goes to the card, and does not pile up.)
                self.card.queue.submit([]);
            }
            self.dress.worn.unseen(dt);
            self.unseen(BODY, began);
            self.drawn[BODY] = Some(this);
            if glass {
                self.unseen(GLASS, began);
                self.drawn[GLASS] = None;
            }
            // (What was let go of goes: no picture asks wgpu for that.)
            if self.flushes > 0 {
                let _ = self.card.device.poll(wgpu::PollType::Poll);
            }
            return self.go_with(s, head.flipped().at, self.stood);
        }
        self.lights(s, head.flipped(), eyes, began, dt);
        let skel = self.dress.wearer.skeleton();
        let unit = self.dress.rig.unit * skel.world[self.dress.rig.hips].x_axis.length() / self.dress.rest.max(1e-6);
        let mut enc = self.card.device.create_command_encoder(&Default::default());
        if let Some(m) = &self.times {
            m.begins(&mut enc);
        }
        let stance = Stance { palettes: [&self.palettes[0], &self.palettes[1]], shaped: glass.then(|| self.dress.wearer.shaped()), hips: skel.world_pos(self.dress.rig.hips), unit };
        self.dress.worn.pose(&self.card.queue, &mut enc, &self.card.device, &stance, &self.light, dt);
        let fine = headset.fine * self.thrift.fine();
        if self.thrift.fine() < self.boards[BODY].fine {
            self.dress.worn.fits_again();
        }
        self.boards.iter_mut().for_each(|b| b.made_for(self.thrift.fine()));
        let mut placed: Vec<Placed> = vec![];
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
            self.card.queue.submit([]);
            if self.waits {
                self.cost.waited += 1;
                self.cost.too_late(missed, late_for);
            }
            return self.go_with(s, head.flipped().at, self.stood);
        }
        if let Some(m) = &self.times {
            m.ends(&mut enc);
        }
        let commands = enc.finish();
        if let Some(m) = &mut self.times {
            m.sent(&self.card.queue);
        }
        let sent = self.card.queue.submit([commands]);
        // (This picture alone is waited for: what is sent from here on is not.)
        let sent = if self.arrival.as_mut().is_some_and(|a| a.sent(&self.card.queue)) { None } else { Some(sent) };
        self.card.after_picture();
        let recorded = began.elapsed().as_secs_f64();
        if !self.arrives(s, headset, sent) {
            self.cost.too_late(missed, late_for);
            self.longest = 2;
            self.fade(s);
            return Ok(());
        }
        let all = began.elapsed().as_secs_f64();
        // The head once more, for the moment the picture is seen: it was foreseen from before all this, and a step begun or ended since then would
        // show the body beside the person until the next picture.
        let was = head.flipped().at;
        let (left, now) = head_next(s, headset);
        let now = now.unwrap_or(was);
        let (stood, stands) = (self.stood, home_walk::stands(&s.poses));
        let mut righted = 0.0;
        let (hung, mut hangs) = (self.hung.zip(self.glass), self.hangs.take());
        let shown = s.overlays.with(|o| -> Result<(), i32> {
            for p in &placed {
                let b = &mut self.boards[p.board];
                b.show(o, p.slot, &mut self.overlay_side, frame, began)?;
                // (The mirror stands in the room, wherever the person goes.)
                let (at, by) = if p.board == BODY { gone_on(p.at, was, now, stood, stands) } else { (p.at, 0.0) };
                b.place(o, at, p.wide)?;
                if let Some((h, at)) = hung.filter(|_| p.board == GLASS) {
                    // (One that is gone meanwhile is the overlay's loop's to know.)
                    hangs = h.place(o, at, hangs != Some((h, at.1))).is_ok().then_some((h, at.1));
                }
                righted = by.max(righted);
            }
            Ok(())
        });
        self.hangs = hangs;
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
        if let Some(took) = self.took.take_if(|_| self.alpha > 0.0) {
            took.log(true);
        }
        self.ready.push(all);
        let frame = 1.0 / f64::from(headset.hz.max(1.0));
        let whole = began.elapsed().as_secs_f64();
        let parts = [posed, recorded - posed, all - recorded, whole - all];
        self.longest = longest(parts, frame);
        // (And wgpu lets go of what the picture was made with.)
        let drew = match &mut self.times {
            Some(m) => m.read(&self.card.device),
            None => {
                let _ = self.card.device.poll(wgpu::PollType::Poll);
                None
            }
        };
        let size = placed.first().map_or([0; 2], |p| self.boards[p.board].size);
        self.thrift.took(Took { card: parts[2], own: drew.map_or(parts[2], |d| d.1), whole: all, frame, size, dropped: dropped > 0 }, began);
        let c = &mut self.cost;
        for (what, took) in [(Of::Turn, whole), (Of::Pose, posed), (Of::Record, parts[1]), (Of::Card, parts[2]), (Of::Hand, parts[3])] {
            c.timing.add(what, took);
        }
        if let Some((queued, drew)) = drew {
            c.timing.add(Of::Drew, drew);
            queued.into_iter().for_each(|q| c.timing.add(Of::Queued, q));
        }
        c.timing.steam(&vr::session::took());
        c.timing.picture(began);
        c.frames += 1;
        if c.frames > 1 {
            c.too_late(missed, late_for);
        }
        c.age += whole;
        c.hand += whole - all;
        c.righted_all += f64::from(righted);
        c.righted_far += u32::from(righted > FAR);
        if whole > c.worst {
            (c.worst, c.worst_in, c.worst_at) = (whole, longest(parts, 0.0), began.duration_since(first).as_secs_f64());
        }
        c.ahead += f64::from(left);
        c.righted = c.righted.max(righted);
        c.pose += posed;
        c.record += recorded - posed;
        c.card += all - recorded;
        c.most = [c.most[0].max(self.boards[BODY].size[0]), c.most[1].max(self.boards[BODY].size[1])];
        Ok(())
    }

    /// What hangs with the mirror's picture is where that was drawn for, and stays there until the next. (While there is no picture in it, the overlay's
    /// loop places it.)
    fn carries(&self) -> bool {
        self.hangs.is_some() && self.hung == self.hangs.map(|h| h.0) && self.boards[GLASS].shows()
    }

    /// Until the picture that was just sent is there (`sent`: by wgpu's own waiting). Something else may have the card for several of the headset's
    /// frames: in each of them the last picture goes on with the head and the play space, and does not stay behind in the room. False: it is given up.
    fn arrives(&mut self, s: &Link, headset: &Headset, sent: Option<wgpu::SubmissionIndex>) -> bool {
        let since = Instant::now();
        loop {
            let long = until_along(headset.hz, s.poses.time_since_vsync().unwrap_or(0.0));
            let done = match (&self.arrival, &sent) {
                (Some(a), None) => a.within(long),
                _ => self.card.device.poll(wgpu::PollType::Wait { submission_index: sent.clone(), timeout: Some(long) }).is_ok(),
            };
            if done || self.card.lost() {
                return done;
            }
            if since.elapsed() > GIVEN_UP {
                self.cost.timing.gave_up();
                return false;
            }
            if let (_, Some(head)) = head_next(s, headset) {
                let _ = self.go_with(s, head, home_walk::stands(&s.poses));
                self.cost.timing.along();
            }
        }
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
        let (a, m) = (view::eased(self.alpha), view::eased(self.glass_alpha.min(self.alpha)) * (1.0 - THROUGH * self.clear));
        let _ = s.overlays.with(|o| {
            body.set(o, a);
            mirror.set(o, m);
        });
    }

    fn body(&mut self, enc: &mut wgpu::CommandEncoder, head: Pose, eyes: [(Pose, [f32; 4]); 2], fine: f32, now: Instant) -> anyhow::Result<Option<Placed>> {
        let pane = Pane { at: head.of(Pose { at: Vec3::Z * SHEET_AHEAD, ..Pose::HERE }) };
        let looks = body_looks(head, eyes);
        let parts = [self.dress.worn.seen(&looks[0]), self.dress.worn.seen(&looks[1])];
        let at = [eyes[0].0.at, eyes[1].0.at];
        let Some((start, need)) = pane.takes(at, parts, fine / SHEET_AHEAD, STEP) else { return Ok(self.unseen(BODY, now)) };
        let size = self.boards[BODY].sized(need, now);
        let (sides, middle, wide) = pane.sides(at, start, size, fine / SHEET_AHEAD);
        self.draw(enc, BODY, 0, &[looks[0].within(sides[0]), looks[1].within(sides[1])], size, (middle, wide), now)
    }

    fn mirror(&mut self, enc: &mut wgpu::CommandEncoder, eyes: [Vec3; 2], fine: f32, now: Instant) -> anyhow::Result<Option<Placed>> {
        let Some((glass, large)) = self.glass else { return Ok(None) };
        let [Some(l), Some(r)] = eyes.map(|e| Look::mirror(e, glass, large)) else { return Ok(self.unseen(GLASS, now)) };
        let parts = [self.dress.worn.seen(&l), self.dress.worn.seen(&r)];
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
        } else {
            self.hangs = None;
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, enc: &mut wgpu::CommandEncoder, board: usize, first: usize, looks: &[Look; 2], size: [u32; 2], (at, wide): (Pose, f32), now: Instant) -> anyhow::Result<Option<Placed>> {
        let Some(slot) = self.boards[board].free(&self.card.device, &self.render, Some(self.turn), now)? else {
            self.waits = true;
            return Ok(None);
        };
        self.dress.worn.draw(&self.card.device, &self.card.queue, enc, first, looks, size, &self.boards[board].slots[slot].picture);
        Ok(Some(Placed { board, slot, at, wide }))
    }
}

/// By what the driver has put the trackers elsewhere, in the standing universe. `stood`: where that is in the headset's own space; `head`: where it
/// has the headset.
fn moved_by(was: &Put, is: &Put, stood: Option<&Matrix34>, head: Pose) -> Option<Pose> {
    if was.place == is.place {
        return None;
    }
    let rigid = |r: &orbiters_smooth::calibrate::Rigid| {
        let [w, x, y, z] = r.q.map(|v| v as f32);
        Pose::new(Vec3::from_array(r.t.map(|v| v as f32)), orbiters_character::glam::Quat::from_xyzw(x, y, z, w).normalize())
    };
    let by = rigid(&is.place.then(&was.place.inverse()));
    // The driver adds fast walk to every device after that, so the turn is about a place that has gone along.
    let stands = seen::pose(stood?);
    let walked = is.head.map_or(Vec3::ZERO, |h| stands.of(head).at - Vec3::from_array(h.map(|v| v as f32)));
    let walked = if walked.length() < 0.05 { Vec3::ZERO } else { walked };
    let by = Pose::new(by.at + walked - by.turn * walked, by.turn);
    Some(stands.inverse().of(by).of(stands))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::floating::screen::stand_in::ONE_TEST;
    use crate::overlay::worn::wardrobe::Load;
    use anyhow::anyhow;
    use orbiters_character::made_up::{character, Build};
    use orbiters_character::parts::Looks;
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
        Box::new(|_| Ok((Arc::new(character(Build::DIGITIGRADE)), Looks::default())))
    }

    /// One that has this avatar, as `load` gives it.
    fn wardrobe(avatar: &str, load: Load) -> Arc<Wardrobe> {
        let (it, mut load) = (Wardrobe::new(None), Some(load));
        it.want(&[avatar], |_, _| load.take().unwrap());
        it
    }
    fn wants(avatar: &str) -> Shared {
        let shared = Shared::default();
        shared.ask.locked().avatar = avatar.into();
        shared
    }
    /// None: no graphics card here.
    fn running(link: &Link, key: &str) -> Option<Running> {
        let all = wardrobe("made up", made_up());
        let it = Running::new(link, None, &all, How::default(), None, key, &wants("made up"));
        all.close();
        it.ok().map(|it| it.unwrap())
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

    /// Turns are once a frame, just after the vsync. One that took longer is followed at once, and never costs a frame it did not take: one that
    /// ended within 2 ms of its frame's end had the next one slept through (a new picture in 86 % of the frames at 72 Hz, 2026-12-30).
    #[test]
    fn a_turn_that_took_long_costs_no_other() {
        let hz = 72.0;
        let period = 1.0 / hz;
        // Turns that take `took` seconds, the timer `early` by so much: how many begin in a second, and how many frames have two.
        let run = |took: f32, early: f32| {
            let (mut now, mut last, mut turns, mut frames) = (0.0004f32, None::<f32>, 0u32, std::collections::HashMap::<i32, u32>::new());
            while now < 1.0 {
                now += (next_turn(hz, now.rem_euclid(period), last.map(|l| now - l)).as_secs_f32() - early).max(0.0);
                last = Some(now);
                turns += 1;
                *frames.entry(((now - 0.0005) / period).floor() as i32).or_default() += 1;
                now += took;
            }
            (turns, frames.values().filter(|n| **n > 1).count())
        };
        for took in [0.0002, 0.003, 0.006, 0.0115, 0.0125, 0.0135] {
            for early in [0.0, 0.0003] {
                let (turns, twice) = run(took, early);
                assert!((71..=73).contains(&turns) && twice <= 1, "{took} s, {early} early: {turns} turns, {twice} frames with two");
            }
        }
        // A little longer than a frame: nearly as many as there can be, not every second one.
        assert!(run(0.0145, 0.0).0 >= 60, "{:?}", run(0.0145, 0.0));
        assert_eq!(longest([0.001, 0.003, 0.02, 0.001], period as f64), 2);
        assert_eq!(longest([0.001, 0.003, 0.002, 0.001], period as f64), BETWEEN);
    }

    /// Whatever the card is busy with, the last picture goes along once in every frame of the headset, late enough and not too late.
    #[test]
    fn while_the_card_is_busy_every_frame_takes_the_last_picture_along() {
        for hz in [72.0f32, 90.0, 120.0, 144.0] {
            let period = 1.0 / hz;
            for start in [0.001, 0.004, 0.4 * period, 0.9 * period] {
                let (mut now, mut frames) = (start, vec![]);
                for _ in 0..20 {
                    now += until_along(hz, now.rem_euclid(period)).as_secs_f32();
                    let left = period - now.rem_euclid(period);
                    assert!((0.0035..0.0046).contains(&left), "{hz} Hz: {left} s before the vsync");
                    frames.push((now / period) as i32);
                    // What it takes to do so.
                    now += 0.0002;
                }
                assert!(frames.windows(2).all(|w| w[1] == w[0] + 1), "{hz} Hz from {start}: {frames:?}");
            }
        }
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
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source(), lined: LinedUp::default() };
        stand(65.0);
        let Some(mut it) = running(&link, "test.one") else { return };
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
        let (skel, rig) = (it.dress.wearer.skeleton(), it.dress.rig.clone());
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
        // (Nothing is drawn for nobody; the body goes on all the same.)
        let (pictures, wearer) = (it.cost.frames, it.dress.wearer.skeleton().world_pos(it.dress.rig.hips));
        stand_in::controls().poses.locked()[0].m[0][3] += 0.3;
        for _ in 0..30 {
            it.picture(&link, &devices, Default::default(), &headset, true, None).unwrap();
            std::thread::sleep(Duration::from_millis(8));
        }
        assert_eq!(it.cost.frames, pictures);
        assert!((it.dress.wearer.skeleton().world_pos(it.dress.rig.hips) - wearer).length() > 0.02, "it stands still while nobody looks");
        assert!(it.boards.iter().all(|b| b.slots.len() + b.old.len() <= FRAMES_KEPT as usize + 2));
        it.cost.log(it.thrift.fine(), it.hz);
        it.end(&link);
        assert!(!stand_in::controls().overlays().iter().any(|(k, up, _)| k.contains("test.one") && *up));
    }

    /// A hand waves the mirror about, up to 2 m/s and half a turn a second. Its glass is right behind the avatar's picture all the while, at every corner
    /// of that: wherever it was before it, SteamVR showed the glass and not the avatar, up to a straight line (2026-12-30).
    #[test]
    fn a_mirror_that_is_waved_about_never_hides_its_picture() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source(), lined: LinedUp::default() };
        stand(10.0);
        let Some(mut it) = running(&link, "test.seven") else { return };
        let (devices, headset) = (seen::devices(&client), headset(&client));
        let made = |what: &str| link.overlays.with(|o| o.create(&format!("test.seven.{what}"), what)).unwrap().unwrap();
        let hung = Hung::of(made("glass"), made("handle"));
        let at = |key: &str| {
            let all = stand_in::controls().overlays();
            all.iter().find(|(k, ..)| k.ends_with(&format!("test.seven.{key}"))).and_then(|o| o.2).map(|(_, m)| seen::pose(&m))
        };
        let (still, size) = glass().unwrap();
        let hz = 72.0;
        let waved = |t: f32| {
            use orbiters_character::glam::Quat;
            let (w, k) = (7.3, (t / 0.5).min(1.0));
            // (As fast as that where it is fastest: a swing of a third of a metre, and of 30 degrees.)
            let turn = Quat::from_rotation_y(0.52 * k * (w * t).sin()) * Quat::from_rotation_x(0.35 * k * (0.8 * w * t).cos());
            (Pose::new(still.at + Vec3::new(0.24 * (w * t).sin(), 0.10 * (1.3 * w * t).sin(), 0.23 * (w * t).cos()) * k, still.turn * turn), size)
        };
        // How far a place of the room is before a glass there, metres.
        let before = |glass: Pose, p: Vec3| (glass.inverse().turn * (p - glass.at)).z;
        let (mut seen_in, mut hidden, mut fast) = (0, 0.0f32, 0.0f32);
        for turn in 0..216 {
            let since = Instant::now();
            let t = turn as f32 / hz;
            let mirror = waved(t);
            fast = fast.max(waved(t + 0.5 / hz).0.at.distance(waved(t - 0.5 / hz).0.at) * hz);
            // The overlay's loop, which knows sooner where the hand is.
            if !it.carries() {
                link.overlays.with(|o| hung.place(o, mirror, true)).unwrap().unwrap();
            }
            it.hung = Some(hung);
            it.picture(&link, &devices, Default::default(), &headset, true, Some(mirror)).unwrap();
            if it.boards[GLASS].shows() && it.carries() {
                seen_in += 1;
                let (sheet, glass) = (at("worn-mirror").unwrap(), at("glass").unwrap());
                let b = &it.boards[GLASS];
                let half = Vec2::new(b.wide, b.wide * b.size[1] as f32 / b.size[0] as f32) * 0.5;
                for corner in [Vec2::ONE, Vec2::NEG_ONE, Vec2::new(1.0, -1.0), Vec2::new(-1.0, 1.0)] {
                    let p = sheet.of(Pose { at: (half * corner).extend(0.0), ..Pose::HERE }).at;
                    let far = before(glass, p);
                    assert!((far - 0.006).abs() < 0.0015, "turn {turn}: the picture is {far} m before its glass");
                    // Where the hand is by the next frame, and the glass used to be with it.
                    hidden = hidden.max(-before(waved(t + 1.0 / hz).0.flipped(), p));
                }
            }
            std::thread::sleep(Duration::from_secs_f32(1.0 / hz).saturating_sub(since.elapsed()));
        }
        println!("{seen_in} of 216 turns with a picture, {fast:.1} m/s at most; a glass that went ahead was {:.0} mm before it", hidden * 1000.0);
        assert!(seen_in > 180 && fast > 1.8 && hidden > 0.02, "{seen_in} {fast} {hidden}");
        it.end(&link);
        link.overlays.with(|o| hung.both().map(|h| o.destroy(h))).unwrap().into_iter().for_each(|r| r.unwrap());
    }

    /// SteamVR's own room makes every second of the headset's frames, and a game that loads makes none: the avatar and its mirror have a new picture
    /// in every one all the same. (They had one for each of the scene's: 36 a second in a headset of 72 Hz, and a step sideways was choppy.)
    #[test]
    fn every_frame_of_the_headset_has_its_picture_whatever_the_scene_does() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source(), lined: LinedUp::default() };
        stand(65.0);
        let Some(mut it) = running(&link, "test.four") else { return };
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
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source(), lined: LinedUp::default() };
        stand(65.0);
        let Some(mut it) = running(&link, "test.five") else { return };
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
        // The graphics memory is the whole process's: in one of its own, what other tests draw meanwhile does not count.
        const CHILD: &str = "ORBITERS_WORN_MEMORY_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "overlay::worn::drawn::tests::it_holds_little_however_they_look_about", "--nocapture"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&result.stdout);
            println!("{said}");
            assert!(result.status.success() && said.contains("1 passed"), "{said} {}", String::from_utf8_lossy(&result.stderr));
            return;
        }
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source(), lined: LinedUp::default() };
        stand(65.0);
        let Some(mut it) = running(&link, "test.three") else { return };
        let (devices, headset) = (seen::devices(&client), Headset { fine: 900.0, ..headset(&client) });
        // (SteamVR counts its frames: slower than these pictures come, so that several fall on one.)
        stand_in::controls().game_hz.store(90, Ordering::Relaxed);
        let bare = held(&it.card.adapter);
        let look = |it: &mut Running, down: f32, seconds: f32, mirror: bool| {
            let since = Instant::now();
            let mut most = 0;
            while since.elapsed().as_secs_f32() < seconds {
                stand(down + 12.0 * (since.elapsed().as_secs_f32() * 5.0).sin());
                it.picture(&link, &devices, Default::default(), &headset, true, glass().filter(|_| mirror)).unwrap();
                assert!(!mirror || since.elapsed().as_secs_f32() < 0.2 || it.boards[GLASS].shows(), "no mirror, looking {down} down, after {:?}", since.elapsed());
                most = most.max(it.dress.worn.sheet_bytes() + it.boards.iter().map(Board::bytes).sum::<u64>());
                std::thread::sleep(Duration::from_millis(5));
            }
            most >> 20
        };
        let most = [65.0, 20.0, 75.0, 40.0].map(|down| look(&mut it, down, 2.5, true));
        println!("worn avatar: at most {most:?} MB drawn in and shown, {} MB more in this process", held(&it.card.adapter).saturating_sub(bare) >> 20);
        assert!(most.iter().all(|m| *m < 260), "{most:?} MB");
        look(&mut it, -60.0, 5.0, false);
        stand_in::controls().game_hz.store(0, Ordering::Relaxed);
        assert_eq!((it.dress.worn.sheet_bytes(), it.boards.iter().map(Board::bytes).sum::<u64>()), (0, 0));
        it.cost.log(it.thrift.fine(), it.hz);
        // They look down again, and it ends with its pictures as large as they get: nothing of them stays.
        look(&mut it, 65.0, 0.5, true);
        let adapter = it.card.adapter.clone();
        it.end(&link);
        let after = held(&adapter);
        println!("worn avatar: {} MB with its avatar and device, {} MB once it is gone", bare >> 20, after >> 20);
        assert!(after < bare + (20 << 20), "{} MB stayed", after.saturating_sub(bare) >> 20);
    }

    /// A thread the graphics driver holds lets go of nothing. Its overlays are taken from it all the same: the overlay that starts next needs their
    /// keys, and SteamVR had them for 47 s more (2026-12-30).
    #[test]
    fn a_thread_that_hangs_keeps_no_overlay() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        let overlay = client.overlay().unwrap();
        let keys = PARTS.map(|part| overlay_key(crate::overlay::KEY, part));
        keys.iter().for_each(|k| _ = overlay.create(k, "Orbiters").unwrap());
        let there = || stand_in::controls().overlays().iter().filter(|(k, ..)| keys.contains(k)).count();
        assert_eq!(there(), 2);
        let (go, held) = std::sync::mpsc::channel::<()>();
        let hangs = Drawn {
            shared: Arc::new(Shared::default()),
            thread: Some(std::thread::spawn(move || {
                let _ = held.recv();
            })),
        };
        let mut host = crate::overlay::worn::WornHost { drawn: Some(hangs), ..Default::default() };
        host.leaves();
        host.destroy(&overlay);
        assert_eq!(there(), 0);
        drop(go);
    }

    /// Another avatar: the one worn stays until that is ready, and then it is there from one picture to the next, before the same mirror. One that
    /// cannot be had leaves nobody standing there as the wrong one. The one taken off is there again at once.
    #[test]
    fn another_avatar_is_there_from_one_picture_to_the_next() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        stand(65.0);
        let all = Wardrobe::new(None);
        let (go, slow) = std::sync::mpsc::channel::<()>();
        let mut slow = Some(slow);
        let mut load = |id: &str| -> Load {
            match id {
                "first" => made_up(),
                "second" => {
                    let slow = slow.take().unwrap();
                    Box::new(move |_| {
                        let _ = slow.recv();
                        Ok((Arc::new(character(Build::HUMAN)), Looks::default()))
                    })
                }
                _ => Box::new(|_| Err(anyhow!("nobody has it"))),
            }
        };
        all.want(&["first"], |id, _| load(id));
        let d = Drawn::start(Start { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source(), luid: None, avatar: "first".into(), wardrobe: all.clone(), how: How::default(), recall: vec![], face: None, lined: LinedUp::default(), key: "test.six".into(), sight: None });
        let (devices, headset) = (seen::devices(&client), headset(&client));
        d.ask(|a| (a.devices, a.headset, a.shows, a.mirror) = (devices, Some(headset), true, glass()));
        let wait = |what: &str, is: &dyn Fn() -> bool| {
            let since = Instant::now();
            while !is() && since.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(2));
            }
            is() || d.ended() || panic!("{what}")
        };
        wait("it never stood", &|| d.stands());
        if d.ended() {
            all.close();
            return;
        }
        let up = || stand_in::controls().overlays().iter().filter(|(k, up, _)| k.contains("test.six") && *up).count();
        wait("no mirror", &|| up() == 2);
        let ask = |id: &str, load: &mut dyn FnMut(&str) -> Load| {
            all.want(&[id], |id, _| load(id));
            d.ask(|a| (a.avatar, a.since) = (id.into(), Some(Instant::now())));
        };
        let worn = |id: &str| all.wears().as_deref() == Some(id);
        ask("second", &mut load);
        for _ in 0..40 {
            assert!(d.stands() && worn("first") && up() == 2, "it stays until the other is ready");
            std::thread::sleep(Duration::from_millis(5));
        }
        go.send(()).unwrap();
        let since = Instant::now();
        while !worn("second") {
            assert!(d.stands() && up() == 2 && since.elapsed() < Duration::from_secs(30), "nothing went as it was made");
            std::thread::sleep(Duration::from_millis(1));
        }
        // Back to the first, which is kept.
        let since = Instant::now();
        ask("first", &mut load);
        while !worn("first") {
            assert!(d.stands() && up() == 2 && since.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("the one taken off was worn again after {:?}", since.elapsed());
        assert!(since.elapsed() < Duration::from_millis(300), "{:?}", since.elapsed());
        ask("nobody's", &mut load);
        wait("it stands there as another", &|| d.ended());
        assert!(!d.stands() && !d.lost_its_card() && up() == 0);
        all.close();
    }

    /// The thread: it comes, stands still while the headset lies on the desk, and is gone with all it holds once it is told to end.
    #[test]
    fn it_comes_and_goes() {
        let _alone = alone();
        let client = vr::Client::connect_stand_in().unwrap();
        stand(65.0);
        let all = wardrobe("made up", made_up());
        let d = Drawn::start(Start { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source(), luid: None, avatar: "made up".into(), wardrobe: all.clone(), how: How::default(), recall: vec![], face: None, lined: LinedUp::default(), key: "test.two".into(), sight: None });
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
        all.close();
    }
}
