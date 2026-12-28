//! The avatar worn, drawn for the headset: a thread of its own with the avatar on a device of its own, made when it is to be seen and gone,
//! with all it holds, once it is not. A frame: where everything will be when the picture is seen, one pose of the body, each eye's part of
//! it, and the mirror's every second time.
use super::seen::{self, Device};
use super::view::{self, Eye, Pane, Thrift};
use super::when::FADE;
use crate::overlay::orbit::pacing::{until_after_vsync, HighResTimer, AFTER_VSYNC};
use crate::overlay::worlds::interop::{Face, OverlaySide, RenderSide};
use crate::overlay::worlds::{pacing::prediction, render};
use anyhow::{anyhow, Context};
use eframe::wgpu;
use orbiters_character::format::Character;
use orbiters_character::glam::{Vec2, Vec3};
use orbiters_character::light::Light;
use orbiters_character::rig::Rig;
use orbiters_character::stage::worn::{Look, Stance, Which, Worn};
use orbiters_character::stage::{Pipes, Stage};
use orbiters_character::wear::{Calibration, HandInput, How, Input, Pose, Seen, Wearer};
use orbiters_core::locks::*;
use orbiters_openvr::compositor::Eye as Side;
use orbiters_openvr::{self as vr, overlay_flag, OverlayHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Under the menus (from 4), and the body over its mirror.
const BODY_ORDER: u32 = 2;
const MIRROR_ORDER: u32 = 1;
/// The mirror, metres, and how far before the person it stands.
const MIRROR: Vec2 = Vec2::new(1.4, 1.7);
const MIRROR_AHEAD: f32 = 1.1;
/// How fine its pictures are against the eyes' own.
const MIRROR_FINE: f32 = 0.75;
/// Pictures change their size by this many pixels.
const STEP: u32 = 64;
/// Where the body's picture stands when it is a sheet in the room ([`Fit::Sheet`]): about where the hands and the chest are.
const SHEET_AHEAD: f32 = 0.7;
/// A picture SteamVR has shown another in place of is drawn into again after this many of its frames, or this long where it counts none.
const FRAMES_KEPT: u32 = 3;
const KEPT_FOR: Duration = Duration::from_millis(80);
/// SteamVR's count of its frames says nothing once it has not moved for this long: it does not count, or shows none.
const STANDS_STILL: Duration = Duration::from_millis(250);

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
    pub mirror: bool,
    pub calibrate: Option<Calibrate>,
    /// Fade, and end.
    pub end: bool,
}

/// What it says.
#[derive(Clone, Debug, Default)]
pub struct Told {
    /// It is there to be seen.
    pub stands: bool,
    pub calibration: Calibration,
}

#[derive(Default)]
struct Shared {
    ask: Mutex<Ask>,
    bell: Condvar,
    told: Mutex<Told>,
    /// Now, without fading.
    drop: Arc<AtomicBool>,
}

type Load = Box<dyn FnOnce(Arc<AtomicBool>) -> Result<(Arc<Character>, Vec<bool>), String> + Send>;

pub struct Start {
    pub overlays: vr::OverlaySource,
    pub poses: vr::HeadPoseSource,
    pub luid: Option<u64>,
    pub load: Load,
    pub how: How,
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
                log_warn!("the avatar in the headset: {e}", e = format!("{e:#}"));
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

    pub fn told(&self) -> Told {
        self.shared.told.locked().clone()
    }

    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}

/// At once: its overlays are SteamVR's no more when this returns.
impl Drop for Drawn {
    fn drop(&mut self) {
        self.shared.drop.store(true, Ordering::Relaxed);
        self.shared.bell.notify_one();
        if let Some(t) = self.thread.take() {
            // (A graphics driver that hangs must not hold the overlay's end.)
            let since = Instant::now();
            while !t.is_finished() && since.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(2));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// How SteamVR is told where the body's picture belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    /// As what each eye sees from where it was drawn from.
    Projection,
    /// On a sheet that stands in the room before the eyes: where SteamVR refuses the other.
    Sheet,
}

/// One picture SteamVR can be shown.
struct Slot {
    picture: wgpu::Texture,
    face: Face,
    /// When another was shown in its place: SteamVR's frame, and the time.
    left: Option<(Option<u32>, Instant)>,
}

/// One overlay and the pictures it shows by turns.
struct Board {
    handle: OverlayHandle,
    slots: Vec<Slot>,
    /// Which one shows.
    shown: Option<usize>,
    /// Of another size than now: until SteamVR is done with them.
    old: Vec<Slot>,
    size: [u32; 2],
    /// Since when it is much larger than what is drawn.
    roomy: Option<Instant>,
    up: bool,
    alpha: f32,
}

impl Board {
    fn new(overlay: &vr::Overlay, key: &str, name: &str, order: u32) -> anyhow::Result<Self> {
        let handle = overlay.create(key, name).map_err(|c| anyhow!("SteamVR overlay error {c}"))?; // i18n: not shown (the log)
        let _ = overlay.set_flag(handle, overlay_flag::SIDE_BY_SIDE_PARALLEL, true);
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, order);
        let _ = overlay.set_alpha(handle, 0.0);
        Ok(Self { handle, slots: vec![], shown: None, old: vec![], size: [0; 2], roomy: None, up: false, alpha: 0.0 })
    }

    /// How large each eye's picture is made, for one that needs `need`: as it was while that does, so that nothing is made anew with every breath.
    fn sized(&mut self, need: [u32; 2], now: Instant) -> [u32; 2] {
        let fits = need[0] <= self.size[0] && need[1] <= self.size[1];
        let much = u64::from(self.size[0]) * u64::from(self.size[1]) > 2 * u64::from(need[0]) * u64::from(need[1]);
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
            self.slots[k].left = Some((None, now));
        }
        self.old.append(&mut self.slots);
        size
    }

    /// One SteamVR is done with. None while it reads them all: it stands still, and so does what it shows.
    fn free(&mut self, device: &wgpu::Device, side: &RenderSide, frame: Option<u32>, now: Instant) -> anyhow::Result<Option<usize>> {
        let done = |s: &Slot| match (s.left, frame) {
            (None, _) => true,
            // (It may count none: the time says it then.)
            (Some((Some(then), at)), Some(frame)) => frame.wrapping_sub(then) >= FRAMES_KEPT || now.duration_since(at) > STANDS_STILL,
            (Some((_, at)), _) => now.duration_since(at) > KEPT_FOR,
        };
        self.old.retain(|s| !done(s));
        if let Some(k) = (0..self.slots.len()).find(|k| self.shown != Some(*k) && done(&self.slots[*k])) {
            return Ok(Some(k));
        }
        if self.slots.len() > FRAMES_KEPT as usize + 1 {
            return Ok(None);
        }
        let (picture, face) = side.fresh_of(device, [2 * self.size[0], self.size[1]])?;
        self.slots.push(Slot { picture, face, left: None });
        Ok(Some(self.slots.len() - 1))
    }

    fn show(&mut self, overlay: &vr::Overlay, k: usize, side: &mut OverlaySide, frame: Option<u32>, now: Instant) -> Result<(), i32> {
        side.give(overlay, self.handle, &self.slots[k].face)?;
        if let Some(before) = self.shown.replace(k) {
            self.slots[before].left = Some((frame, now));
        }
        self.slots[k].left = None;
        Ok(())
    }

    fn set(&mut self, overlay: &vr::Overlay, alpha: f32) {
        if alpha != self.alpha {
            self.alpha = alpha;
            let _ = overlay.set_alpha(self.handle, alpha);
        }
        let up = alpha > 0.0 && self.shown.is_some();
        if up != self.up {
            self.up = up;
            let _ = if up { overlay.show(self.handle) } else { overlay.hide(self.handle) };
        }
    }

    fn bytes(&self) -> u64 {
        (self.slots.len() + self.old.len()) as u64 * u64::from(self.size[0]) * 2 * u64::from(self.size[1]) * 4
    }
}

/// What it cost, for the log.
#[derive(Default)]
struct Cost {
    frames: u32,
    skipped: u32,
    /// Seconds: the pose; asking the card; until the card had it.
    pose: f64,
    record: f64,
    card: f64,
    worst: f64,
    most: [u32; 2],
    dropped: u32,
}

impl Cost {
    fn say(&self, fine: f32, held: u64) -> String {
        let ms = |s: f64| s * 1000.0 / f64::from(self.frames.max(1));
        format!(
            "worn avatar: {} pictures, {} passed over, {:.2} ms pose, {:.2} ms recording, {:.2} ms until the card had it, {:.1} ms at worst, an eye at most {} x {}, fineness {fine:.2}, {} of SteamVR's frames dropped, shared pictures {:.1} MB", // i18n: not shown (the log)
            self.frames, self.skipped, ms(self.pose), ms(self.record), ms(self.card), self.worst * 1000.0, self.most[0], self.most[1], self.dropped, held as f64 / 1e6
        )
    }
}

/// `ORBITERS_WORN_SHEET`: the other [`Fit`], to compare them.
fn fit() -> Fit {
    if std::env::var_os("ORBITERS_WORN_SHEET").is_some() { Fit::Sheet } else { Fit::Projection }
}

fn run(s: Start, shared: &Shared) -> anyhow::Result<()> {
    let Start { overlays, poses, luid, load, how, key } = s;
    let s = Link { overlays, poses };
    let Some(mut it) = Running::new(&s, luid, load, how, &key, shared)? else { return Ok(()) };
    let ended = it.go(&s, shared);
    log_info!("{it}", it = it.cost.say(it.thrift.fine(), it.boards.iter().map(Board::bytes).sum())); // i18n: not shown (the log)
    it.end(&s);
    ended
}

/// SteamVR, for the thread.
struct Link {
    overlays: vr::OverlaySource,
    poses: vr::HeadPoseSource,
}

struct Running {
    device: wgpu::Device,
    queue: wgpu::Queue,
    worn: Worn,
    wearer: Wearer,
    rig: Arc<Rig>,
    /// How large its hips' bone is where it was not made as large as the person.
    rest: f32,
    render: RenderSide,
    overlay_side: OverlaySide,
    /// The body's, the mirror's.
    boards: [Board; 2],
    fit: Fit,
    /// Where the mirror stands (Unity's space), while it is open or going.
    glass: Option<Pose>,
    thrift: Thrift,
    /// Seconds a picture takes from its poses to the card having it.
    ready: f64,
    alpha: f32,
    glass_alpha: f32,
    turn: u32,
    last: Option<Instant>,
    /// SteamVR's last frame, and since when.
    frame: Option<u32>,
    frame_at: Instant,
    poses: Box<[vr::Pose; vr::MAX_DEVICES]>,
    seen: Vec<Seen>,
    palettes: [Vec<orbiters_character::glam::Mat4>; 2],
    light: Light,
    cost: Cost,
}

/// A picture that is drawn: which slot of its board, and how SteamVR is to place it.
struct Placed {
    board: usize,
    slot: usize,
    how: Place,
}

enum Place {
    Eyes([(Pose, [f32; 4]); 2]),
    Sheet(Pose, f32),
}

impl Running {
    /// Reads the avatar and makes all it needs. None: not wanted any more.
    fn new(s: &Link, luid: Option<u64>, load: Load, how: How, key: &str, shared: &Shared) -> anyhow::Result<Option<Self>> {
        let began = Instant::now();
        let gone = || shared.drop.load(Ordering::Relaxed) || shared.ask.locked().end;
        // (The projects' reader has its own word for stopping.)
        let (character, hidden) = load(shared.drop.clone()).map_err(|e| anyhow!(e))?;
        if gone() {
            return Ok(None);
        }
        let read = began.elapsed();
        let (adapter, device, queue) = render::device(luid)?;
        let luid = render::adapter_luid(&adapter).context("the headset's adapter")?; // i18n: not shown (the log)
        let Some((stage, player)) = Stage::new(&device, &queue, Arc::new(Pipes::new(&device)), &character, &gone).map_err(|e| anyhow!("{e:?}"))? else { return Ok(None) };
        drop(character);
        let (rig, skel, chains, binds) = player.into_parts();
        let mut worn = Worn::new(&device, stage);
        worn.hide(hidden);
        // (The mirror's too: it opens at once.)
        worn.ready(&device, false);
        worn.ready(&device, true);
        let (render, overlay_side) = (RenderSide::new(&device)?, OverlaySide::new(luid)?);
        let made = |name: &str, order| s.overlays.with(|o| Board::new(o, &format!("{key}.worn-{name}"), "Orbiters", order)).context("SteamVR is gone")?; // i18n: not shown (the log)
        let boards = [made("body", BODY_ORDER)?, made("mirror", MIRROR_ORDER)?];
        log_info!("worn avatar: ready after {all} ms, {read} ms of them reading", all = began.elapsed().as_millis(), read = read.as_millis()); // i18n: not shown (the log)
        Ok(Some(Self {
            rest: skel.world[rig.hips].x_axis.length(),
            wearer: Wearer::new(rig.clone(), skel, chains, binds, how),
            device,
            queue,
            worn,
            rig,
            render,
            overlay_side,
            boards,
            fit: fit(),
            glass: None,
            thrift: Thrift::default(),
            ready: 0.004,
            alpha: 0.0,
            glass_alpha: 0.0,
            turn: 0,
            last: None,
            frame: None,
            frame_at: began,
            poses: Box::new([vr::Pose::default(); vr::MAX_DEVICES]),
            seen: vec![],
            palettes: Default::default(),
            light: Light::default(),
            cost: Cost::default(),
        }))
    }

    /// Its overlays are SteamVR's no more.
    fn end(self, s: &Link) {
        let _ = s.overlays.with(|o| {
            for b in &self.boards {
                let _ = o.destroy(b.handle);
            }
        });
        // SteamVR may be reading the last picture still.
        std::thread::sleep(KEPT_FOR);
    }

    fn go(&mut self, s: &Link, shared: &Shared) -> anyhow::Result<()> {
        let timer = HighResTimer::new();
        loop {
            let (devices, hands, headset, shows, mirror, calibrate, end) = {
                let mut a = shared.ask.locked();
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
            let mut told = shared.told.locked();
            told.stands = self.alpha > 0.0;
            if told.calibration != *self.wearer.calibration() {
                told.calibration = self.wearer.calibration().clone();
            }
        }
    }

    fn picture(&mut self, s: &Link, devices: &[Device], hands: [HandInput; 2], headset: &Headset, shows: bool, mirror: bool) -> anyhow::Result<()> {
        let began = Instant::now();
        let dt = self.last.replace(began).map_or(1.0 / headset.hz, |l| began.duration_since(l).as_secs_f32().min(0.25));
        // SteamVR's compositor stands still (it does while a game loads): so does what it shows.
        let timing = s.overlays.frame_timing();
        let frame = timing.map(|t| t.frame_index);
        let same = frame.is_some() && frame == self.frame;
        if !same {
            (self.frame, self.frame_at) = (frame, began);
        }
        let still = same && began.duration_since(self.frame_at) < STANDS_STILL;
        let dropped = timing.map_or(0, |t| if same { 0 } else { t.num_dropped_frames });
        self.cost.dropped += dropped;
        self.turn = self.turn.wrapping_add(1);
        let step = dt / FADE.as_secs_f32();
        let toward = |a: f32, on: bool| if on { (a + step).min(1.0) } else { (a - step).max(0.0) };

        let since = s.poses.time_since_vsync().unwrap_or(0.0);
        let ahead = prediction(self.ready, 0.0, headset.hz, since, headset.photons, 0.0);
        if !s.poses.poses_at(ahead, &mut self.poses) {
            anyhow::bail!("SteamVR is gone"); // i18n: not shown (the log)
        }
        seen::places(devices, &self.poses, &mut self.seen);
        let Some(head) = self.seen.iter().find(|s| s.what == orbiters_character::wear::What::Head).and_then(|s| s.pose) else {
            // It has no place without the headset's.
            self.alpha = toward(self.alpha, false);
            self.fade(s);
            return Ok(());
        };
        self.alpha = toward(self.alpha, shows);
        self.wearer.step(&Input { seen: &self.seen, hands, dt });
        if mirror && self.glass.is_none() {
            self.glass = Some(view::before(head.flipped(), MIRROR.y, MIRROR_AHEAD));
        }
        self.glass_alpha = toward(self.glass_alpha, mirror && shows);
        if !mirror && self.glass_alpha == 0.0 && self.glass.take().is_some() {
            self.worn.forget(Which::Mirror);
        }
        let posed = began.elapsed().as_secs_f64();
        if still || (self.thrift.halves() && self.turn % 2 == 1) {
            self.cost.skipped += 1;
            self.fade(s);
            return Ok(());
        }

        for (k, p) in self.palettes.iter_mut().enumerate() {
            self.wearer.palette(k == 1, p);
        }
        let skel = self.wearer.skeleton();
        let unit = self.rig.unit * skel.world[self.rig.hips].x_axis.length() / self.rest.max(1e-6);
        let mut enc = self.device.create_command_encoder(&Default::default());
        let stance = Stance { palettes: [&self.palettes[0], &self.palettes[1]], shaped: self.wearer.shaped(), hips: skel.world_pos(self.rig.hips), unit };
        self.worn.pose(&self.queue, &mut enc, &self.device, &stance, &self.light, dt);
        let fine = headset.fine * self.thrift.fine();
        let mut placed: Vec<Placed> = vec![];
        let eyes = headset.eyes.map(|e| (head.of(e.at).flipped(), e.sides));
        if let Some(p) = self.body(&mut enc, head.flipped(), eyes, fine, began)? {
            placed.push(p);
        }
        if self.turn % 2 == 0 && self.glass_alpha > 0.0 {
            placed.extend(self.mirror(&mut enc, [eyes[0].0.at, eyes[1].0.at], fine * MIRROR_FINE, began)?);
        }
        if placed.is_empty() {
            // (What was written for it is let go of with nothing.)
            drop(enc);
            self.queue.submit([]);
            self.fade(s);
            return Ok(());
        }
        self.queue.submit([enc.finish()]);
        let recorded = began.elapsed().as_secs_f64();
        self.device.poll(wgpu::PollType::wait_indefinitely()).context("the card")?; // i18n: not shown (the log)
        let all = began.elapsed().as_secs_f64();
        let fit = self.fit;
        let shown = s.overlays.with(|o| -> Result<(), i32> {
            for p in &placed {
                let b = &mut self.boards[p.board];
                b.show(o, p.slot, &mut self.overlay_side, frame, began)?;
                match &p.how {
                    Place::Eyes(eyes) => {
                        for ((at, sides), side) in eyes.iter().zip([Side::Left, Side::Right]) {
                            o.set_transform_projection(b.handle, &seen::matrix(at.flipped()), *sides, side)?;
                        }
                    }
                    Place::Sheet(at, wide) => {
                        o.set_width_in_meters(b.handle, *wide)?;
                        o.set_transform_absolute(b.handle, &seen::matrix(at.flipped()))?;
                    }
                }
            }
            Ok(())
        });
        match shown {
            None => anyhow::bail!("SteamVR is gone"), // i18n: not shown (the log)
            Some(Ok(())) => {}
            Some(Err(code)) if fit == Fit::Projection => {
                log_warn!("worn avatar: SteamVR does not take what each eye sees (overlay error {code}), it stands on a sheet", code = code); // i18n: not shown (the log)
                self.fit = Fit::Sheet;
            }
            Some(Err(code)) => anyhow::bail!("SteamVR overlay error {code}"), // i18n: not shown (the log)
        }
        self.fade(s);
        self.ready += (all - self.ready) * 0.1;
        self.thrift.took(all, 1.0 / f64::from(headset.hz.max(1.0)), dropped > 0, began);
        let c = &mut self.cost;
        c.frames += 1;
        c.pose += posed;
        c.record += recorded - posed;
        c.card += all - recorded;
        c.worst = c.worst.max(all);
        c.most = [c.most[0].max(self.boards[0].size[0]), c.most[1].max(self.boards[0].size[1])];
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
        let (looks, how, need) = match self.fit {
            Fit::Projection => {
                let looks = eyes.map(|(at, sides)| Look::eye(at, sides));
                let parts = [self.worn.seen(&looks[0]), self.worn.seen(&looks[1])];
                let Some((starts, need)) = view::alike(parts, [looks[0].sides, looks[1].sides], fine, STEP) else { return Ok(self.unseen(0, now)) };
                let size = self.boards[0].sized(need, now);
                let sides = starts.map(|[x, y]| view::reaching(x, y, size, fine));
                ([looks[0].within(sides[0]), looks[1].within(sides[1])], Place::Eyes([(eyes[0].0, sides[0]), (eyes[1].0, sides[1])]), size)
            }
            Fit::Sheet => {
                let pane = Pane { at: head.of(Pose { at: Vec3::Z * SHEET_AHEAD, ..Pose::HERE }) };
                let looks = eyes.map(|(at, sides)| Look::eye(Pose::new(at.at, head.turn), sides));
                let parts = [self.worn.seen(&looks[0]), self.worn.seen(&looks[1])];
                let at = [eyes[0].0.at, eyes[1].0.at];
                let Some((start, need)) = pane.takes(at, parts, fine / SHEET_AHEAD, STEP) else { return Ok(self.unseen(0, now)) };
                let size = self.boards[0].sized(need, now);
                let (sides, middle, wide) = pane.sides(at, start, size, fine / SHEET_AHEAD);
                ([looks[0].within(sides[0]), looks[1].within(sides[1])], Place::Sheet(middle, wide), size)
            }
        };
        self.draw(enc, Which::Eyes, 0, &looks, need, how, now)
    }

    fn mirror(&mut self, enc: &mut wgpu::CommandEncoder, eyes: [Vec3; 2], fine: f32, now: Instant) -> anyhow::Result<Option<Placed>> {
        let Some(glass) = self.glass else { return Ok(None) };
        let [Some(l), Some(r)] = eyes.map(|e| Look::mirror(e, glass, MIRROR)) else { return Ok(self.unseen(1, now)) };
        let parts = [self.worn.seen(&l), self.worn.seen(&r)];
        let pane = Pane { at: glass };
        let per_metre = fine / pane.far(eyes).max(0.3);
        let Some((start, need)) = pane.takes(eyes, parts, per_metre, STEP) else { return Ok(self.unseen(1, now)) };
        let size = self.boards[1].sized(need, now);
        let (sides, middle, wide) = pane.sides(eyes, start, size, per_metre);
        self.draw(enc, Which::Mirror, 2, &[l.within(sides[0]), r.within(sides[1])], size, Place::Sheet(middle, wide), now)
    }

    /// Nothing of it is in view: what its board showed is not seen again. (Not so where only every picture is SteamVR's still: the last one stays.)
    fn unseen(&mut self, board: usize, now: Instant) -> Option<Placed> {
        let b = &mut self.boards[board];
        if let Some(k) = b.shown.take() {
            b.slots[k].left = Some((self.frame, now));
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, enc: &mut wgpu::CommandEncoder, which: Which, first: usize, looks: &[Look; 2], size: [u32; 2], how: Place, now: Instant) -> anyhow::Result<Option<Placed>> {
        let board = which as usize;
        let Some(slot) = self.boards[board].free(&self.device, &self.render, self.frame, now)? else { return Ok(None) };
        let (picture, [w, h]) = self.worn.draw(&self.device, &self.queue, enc, which, first, looks, size);
        enc.copy_texture_to_texture(picture.as_image_copy(), self.boards[board].slots[slot].picture.as_image_copy(), wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
        Ok(Some(Placed { board, slot, how }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_character::made_up::{character, Build};
    use orbiters_openvr::stand_in;

    /// The stand-in of SteamVR is the process's own: one test at a time looks at it.
    static ONE: Mutex<()> = Mutex::new(());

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

    /// With `ORBITERS_CHARACTER_PICTURES` naming a folder, what SteamVR has is kept there to look at.
    fn keep(name: &str, pixels: &[u8], [w, h]: [u32; 2]) {
        let Some(folder) = std::env::var_os("ORBITERS_CHARACTER_PICTURES").map(std::path::PathBuf::from) else { return };
        let page: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [0, 1, 2].map(|k| p[k].saturating_add(((255 - u32::from(p[3])) * 90 / 255) as u8))).collect();
        image::save_buffer(folder.join(name), &page, w, h, image::ExtendedColorType::Rgb8).unwrap();
    }

    fn of(key: &str) -> Option<u64> {
        stand_in::controls().keys.locked().iter().find(|(_, k)| k.ends_with(key)).map(|(h, _)| *h)
    }

    /// Where a place of the room is in what SteamVR shows an eye of the body, by what it was told of the picture: covered or not.
    struct Shows {
        pixels: Vec<u8>,
        size: [u32; 2],
        told: [Option<(vr::Matrix34, [f32; 4])>; 2],
    }

    impl Shows {
        fn of(it: &Running) -> Option<Self> {
            let b = &it.boards[0];
            let pixels = it.overlay_side.read(&b.slots[b.shown?].face).unwrap();
            Some(Self { pixels, size: b.size, told: *stand_in::controls().projections.locked().get(&of("one.worn-body")?)? })
        }

        fn alpha(&self, eye: usize, place: Vec3) -> Option<u8> {
            let (from, [l, r, d, u]) = self.told[eye]?;
            let p = seen::pose(&from).inverse();
            let p = p.at + p.turn * place;
            let (x, y) = ((p.x / -p.z - l) / (r - l), (u - p.y / -p.z) / (u - d));
            if p.z > 0.0 || !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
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
        let _one = ONE.locked();
        let client = vr::Client::connect_stand_in().unwrap();
        let link = Link { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source() };
        let shared = Shared::default();
        stand(65.0);
        let Ok(it) = Running::new(&link, None, made_up(), How::default(), "test.one", &shared) else { return };
        let mut it = it.unwrap();
        let (devices, headset) = (seen::devices(&client), headset(&client));
        assert_eq!(devices.len(), 3);
        for _ in 0..60 {
            it.picture(&link, &devices, Default::default(), &headset, true, true).unwrap();
        }
        // (Far more often than SteamVR lets go of them: the last one stays.)
        let shows = Shows::of(&it).unwrap();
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
            it.picture(&link, &devices, Default::default(), &headset, true, false).unwrap();
            std::thread::sleep(Duration::from_millis(8));
        }
        assert!(!up("one.worn-body") && !up("one.worn-mirror") && it.glass.is_none());
        assert!(it.boards.iter().all(|b| b.slots.len() + b.old.len() <= 2 * (FRAMES_KEPT as usize + 2)));
        println!("{}", it.cost.say(it.thrift.fine(), it.boards.iter().map(Board::bytes).sum()));
        it.end(&link);
        assert!(!stand_in::controls().overlays().iter().any(|(k, up, _)| k.contains("test.one") && *up));
    }

    /// The thread: it comes, stands still while the headset lies on the desk, and is gone with all it holds once it is told to end.
    #[test]
    fn it_comes_and_goes() {
        let _one = ONE.locked();
        let client = vr::Client::connect_stand_in().unwrap();
        stand(65.0);
        let d = Drawn::start(Start { overlays: client.overlay_source().unwrap(), poses: client.head_pose_source(), luid: None, load: made_up(), how: How::default(), key: "test.two".into() });
        let (devices, headset) = (seen::devices(&client), headset(&client));
        d.ask(|a| (a.devices, a.headset, a.shows) = (devices, Some(headset), true));
        let wait = |what: &str, is: &dyn Fn() -> bool| {
            let since = Instant::now();
            while !is() && since.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(5));
            }
            is() || d.ended() || panic!("{what}")
        };
        wait("it never stood", &|| d.told().stands);
        if d.ended() {
            // (No graphics card here.)
            return;
        }
        d.ask(|a| a.shows = false);
        wait("it stayed", &|| !d.told().stands);
        assert!(!d.ended());
        d.ask(|a| a.shows = true);
        wait("it did not come back", &|| d.told().stands);
        d.ask(|a| a.end = true);
        wait("it did not end", &|| d.ended());
        assert!(!d.told().stands && !stand_in::controls().overlays().iter().any(|(k, up, _)| k.contains("test.two") && *up));
    }
}
