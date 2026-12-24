//! QR codes in view (the switch in Settings, "Around the camera"; `OrbitSettings::codes_in_view`, off at first): the QR codes of the
//! world the person looks at, each marked where it is ([`marks`]). A laser on a mark and one pull of its trigger open its page
//! ([`super::orbit`], as a code read beside VRChat's camera); nothing opens by itself.
//!
//! One thread below normal priority ([`look`]) reads the middle of the left eye's picture twice a second, half as often while
//! VRChat's frames are late, and not at all while a menu or SteamVR's dashboard covers the view, while VRChat shows no world or
//! while the head turns fast. Only when a code with a link is read are both eyes read, to place it as live translation places a
//! sign's text (`orbiters_translate::place`). The marks are kept in the world's anchor space of the one estimate 3D captures
//! follow ([`super::world_motion`]). Nothing of it runs or is held while the switch is off.
//!
//! This turn's share ([`CodesHost::update`]): the head for the thread, its findings into the marks, the marks on at most
//! [`marks::MOST`] overlays; it never waits for the thread.

use super::floating::space::{self, Quad};
use super::translate::{matrix, m34, FrameLoad, Retired, FADE};
use super::world_motion::WorldMotion;
use super::{Canvas, Presenter, SharedCtx};
use orbiters_core::locks::*;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_translate::geometry::{self, M34};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod look;
pub mod marks;
use marks::{Layout, Marks};

/// Whether codes are looked for: chosen, with the panels their pages open in, on a system whose headset picture can be read, while VRChat runs and
/// the headset is not known to be off the face.
pub fn wanted(orbit: &orbiters_core::settings::OrbitSettings, vrchat: bool, worn: Option<bool>) -> bool {
    orbit.codes_in_view && orbit.any() && orbiters_core::here::HERE.eye_picture && vrchat && worn != Some(false)
}

/// Below the menus (orbit's 15, N4N0's 10), with live translation's.
const SORT_ORDER: u32 = 6;
/// A mark at rest, and with a laser on it.
const REST_ALPHA: f32 = 0.92;
const POINTED_ALPHA: f32 = 1.0;

/// What this turn hands the thread, and what the thread found.
#[derive(Default)]
struct Shared {
    /// The head by time, the last second: in the world's anchor space, and in the standing space.
    heads: VecDeque<(Instant, M34, M34)>,
    /// SteamVR's eye-to-head transforms and projection tangents (left, right).
    eyes: Option<([M34; 2], [[f32; 4]; 2])>,
    /// No look now: the view covered, or the head turning.
    rest: bool,
    /// VRChat's frames are late.
    busy: bool,
    /// Which world the heads are in ([`WorldMotion::epoch`]).
    epoch: u64,
    looks: Vec<(u64, Instant, marks::Look)>,
}

pub struct Cx<'a, 'b> {
    pub overlay: &'a vr::Overlay<'b>,
    pub steamvr: &'a vr::Client,
    pub(in crate::overlay) presenter: &'a mut Presenter,
    pub on: bool,
    /// A menu of ours, VRChat's camera's tools or SteamVR's dashboard is up, or VRChat shows no world.
    pub covered: bool,
    pub frames: &'a [orbiters_booster::frames::Frame],
    pub world: &'a WorldMotion,
    pub live: bool,
}

/// One mark's overlay.
struct Slot {
    handle: vr::OverlayHandle,
    /// Which of the [`marks::MOST`] overlays it is.
    place: usize,
    /// The mark it shows, and what its picture was painted for.
    mark: u64,
    painted: Option<Painted>,
    layout: Layout,
    /// Where its code is (the anchor space), kept while it fades out; where SteamVR was last told it is, and what of it a laser meets.
    spot: Option<marks::Spot>,
    told: Option<(Matrix34, Quad)>,
    width: f32,
    alpha: f32,
    alpha_told: f32,
    visible: bool,
    /// SteamVR took its picture: it may be pressed.
    current: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Painted {
    host: String,
    tall: f32,
    pointed: bool,
    theme: u32,
}

/// Something to point at: the mark, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub mark: u64,
    pub quad: Quad,
}

pub struct CodesHost {
    thread: Option<std::thread::JoinHandle<()>>,
    retired: Retired,
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<Shared>>,
    clock: Instant,
    marks: Marks,
    epoch: u64,
    slots: Vec<Slot>,
    canvas: Option<Canvas>,
    ctx: Option<SharedCtx>,
    pointed: Option<u64>,
    frames: Vec<orbiters_booster::frames::Frame>,
    frames_since: Option<Instant>,
    busy: bool,
    last_turn: Option<Instant>,
}

impl Default for CodesHost {
    fn default() -> Self {
        Self {
            thread: None,
            retired: Retired::default(),
            stop: Default::default(),
            shared: Default::default(),
            clock: Instant::now(),
            marks: Marks::default(),
            epoch: 0,
            slots: Vec::new(),
            canvas: None,
            ctx: None,
            pointed: None,
            frames: Vec::new(),
            frames_since: None,
            busy: false,
            last_turn: None,
        }
    }
}

impl CodesHost {
    /// It looks for codes: the world is followed, the head read.
    pub fn running(&self) -> bool {
        self.thread.is_some()
    }

    /// Marks show.
    pub fn showing(&self) -> bool {
        self.slots.iter().any(|s| s.visible)
    }

    /// What the stall log says it was doing.
    pub fn doing(&self) -> String {
        format!("codes in view: {} marks", self.marks.all().len()) // i18n: not shown (a log's line)
    }

    /// What the lasers can point at: the marks that show, as SteamVR has them.
    pub fn targets(&self) -> [Option<Target>; marks::MOST] {
        let mut out = [None; marks::MOST];
        let shown = self.slots.iter().filter(|s| s.visible && s.current && s.alpha > 0.5 && self.marks.get(s.mark).is_some());
        for (to, slot) in out.iter_mut().zip(shown) {
            *to = slot.told.map(|(_, quad)| Target { mark: slot.mark, quad });
        }
        out
    }

    /// The mark a laser is on this turn.
    pub fn point(&mut self, mark: Option<u64>) {
        self.pointed = mark;
    }

    /// The link of a mark that was pressed.
    pub fn link(&self, mark: u64) -> Option<String> {
        self.marks.get(mark).map(|m| m.url.clone())
    }

    pub fn update(&mut self, mut cx: Cx) {
        if !cx.on {
            if self.thread.is_some() || !self.slots.is_empty() || !self.retired.none() {
                self.off(cx.overlay, cx.presenter);
            }
            return;
        }
        let now = Instant::now();
        let dt = self.last_turn.map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.last_turn = Some(now);
        if self.thread.is_none() {
            self.start(cx.steamvr);
        }
        let epoch = cx.world.epoch();
        if epoch != self.epoch {
            // The world they were placed in is followed no longer (a teleport, another instance): each is read and placed again.
            self.epoch = epoch;
            self.marks.clear();
            self.put_away(cx.overlay, cx.presenter);
        }
        self.watch_frames(cx.frames, now);
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        cx.steamvr.poses(vr::Universe::Standing, &mut poses);
        let head = poses[0].pose_is_valid.then(|| m34(&poses[0].device_to_absolute));
        let turning = geometry::norm(poses[0].angular_velocity).to_degrees() > super::translate::FAST_TURN;
        // Never waits on the thread: busy, this turn's exchange is skipped and the next one makes it.
        let looks = self.shared.try_locked().map(|mut s| {
            s.rest = cx.covered || head.is_none() || turning;
            s.busy = self.busy;
            if s.epoch != epoch {
                s.epoch = epoch;
                s.heads.clear();
                s.looks.clear();
            }
            if let Some(head) = head {
                s.heads.push_back((now, cx.world.anchor(&head), head));
                while s.heads.front().is_some_and(|(t, ..)| now.duration_since(*t) > Duration::from_secs(1)) {
                    s.heads.pop_front();
                }
            }
            if s.eyes.is_none() {
                let eyes = [vr::compositor::Eye::Left, vr::compositor::Eye::Right];
                s.eyes = Some((eyes.map(|e| m34(&cx.steamvr.eye_to_head(e))), eyes.map(|e| cx.steamvr.projection_raw(e))));
            }
            std::mem::take(&mut s.looks)
        });
        for (_, at, look) in looks.unwrap_or_default().into_iter().filter(|(of, ..)| *of == epoch) {
            self.marks.looked(at.saturating_duration_since(self.clock).as_secs_f64(), &look);
        }
        self.marks.expire(now.saturating_duration_since(self.clock).as_secs_f64());
        self.show(&mut cx, head, dt);
    }

    fn start(&mut self, steamvr: &vr::Client) {
        self.retired.reap();
        self.stop = Arc::new(AtomicBool::new(false));
        // Each thread its own: one still ending finds nobody reading.
        self.shared = Arc::default();
        self.clock = Instant::now();
        let (shared, stop) = (self.shared.clone(), self.stop.clone());
        #[cfg(windows)]
        let from = (steamvr.compositor().ok().map(|c| c.mirror_source()), steamvr.dxgi_adapter_index());
        #[cfg(not(windows))]
        let from = {
            let _ = steamvr;
        };
        super::vr_log::line("codes in view: on"); // i18n: not shown (a log's line)
        self.thread = std::thread::Builder::new().name("codes in view".into()).spawn(move || look::run(&shared, &stop, from)).ok(); // i18n: not shown (a thread's name)
    }

    fn off(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            super::vr_log::line("codes in view: off"); // i18n: not shown (a log's line)
            self.retired.push(t);
        }
        self.retired.reap();
        self.marks.clear();
        self.pointed = None;
        self.put_away(overlay, presenter);
        self.canvas = None;
        self.ctx = None;
        self.frames.clear();
        self.last_turn = None;
    }

    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.retired.join_all();
        for slot in self.slots.drain(..) {
            let _ = overlay.destroy(slot.handle);
        }
    }

    /// VRChat's frames over two seconds: late, and the thread looks half as often.
    fn watch_frames(&mut self, fresh: &[orbiters_booster::frames::Frame], now: Instant) {
        self.frames.extend_from_slice(fresh);
        if self.frames_since.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(2)) {
            self.busy = FrameLoad::of(&self.frames).busy();
            self.frames.clear();
            self.frames_since = Some(now);
        }
    }

    /// Every overlay away at once: what they showed is no longer there.
    fn put_away(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) {
        for slot in self.slots.drain(..) {
            let _ = overlay.destroy(slot.handle);
            presenter.forget(slot.handle);
        }
    }

    /// The marks on their overlays: placed where the world has them now, painted when what they say or how large it must be changed.
    fn show(&mut self, cx: &mut Cx, head: Option<M34>, dt: f32) {
        let eye = head.map(|h| geometry::origin(&h));
        for mark in self.marks.all() {
            if self.slots.iter().any(|s| s.mark == mark.id) {
                continue;
            }
            // (One fading out keeps its overlay until it is gone: the new mark waits for it.)
            let Some(place) = (0..marks::MOST).find(|k| !self.slots.iter().any(|s| s.place == *k)) else { break };
            let Some(slot) = Slot::new(cx.overlay, place, mark.id) else { break };
            self.slots.push(slot);
        }
        let step = if cx.live { dt / FADE.as_secs_f32() } else { 1.0 };
        for slot in &mut self.slots {
            let mark = self.marks.get(slot.mark);
            let pointed = self.pointed == Some(slot.mark);
            // Under a menu they are gone at once; else they fade.
            let to = if mark.is_none() || cx.covered { 0.0 } else if pointed { POINTED_ALPHA } else { REST_ALPHA };
            slot.alpha = if cx.covered { 0.0 } else if to > slot.alpha { (slot.alpha + step).min(to) } else { (slot.alpha - step).max(to) };
            if slot.alpha <= 0.0 {
                slot.hide(cx.overlay);
                continue;
            }
            if let Some(mark) = mark {
                slot.spot = Some(mark.spot);
            }
            let Some(spot) = slot.spot else { continue };
            let at = matrix(&cx.world.to_tracking(&spot.pose));
            if let Some(mark) = mark {
                let distance = eye.map_or(2.0, |eye| geometry::norm(geometry::sub(geometry::origin(&m34(&at)), eye)));
                let wanted = Painted { host: mark.host.clone(), tall: marks::tall(spot.side, distance), pointed, theme: orbiters_ui::theme::generation() };
                if slot.painted.as_ref() != Some(&wanted) {
                    let ctx = self.ctx.get_or_insert_with(SharedCtx::new).clone();
                    let [w, h] = marks::PX;
                    let canvas = self.canvas.get_or_insert_with(|| Canvas::with_shared(ctx, w, h, 1.0));
                    slot.layout = paint(canvas, &wanted);
                    // Refused, it is painted and handed over again next turn; until then it takes no press.
                    slot.current = cx.presenter.show_part(cx.overlay, slot.handle, canvas.pixels(), w, h, [0, 0, w, h]);
                    slot.painted = slot.current.then_some(wanted);
                }
            }
            slot.place(cx.overlay, &at, spot.side);
            if slot.current {
                slot.show(cx.overlay);
            }
        }
        // Gone and faded: their overlays are SteamVR's again.
        let marks = &self.marks;
        self.slots.retain(|slot| {
            let keep = slot.alpha > 0.0 || marks.get(slot.mark).is_some();
            if !keep {
                let _ = cx.overlay.destroy(slot.handle);
                cx.presenter.forget(slot.handle);
            }
            keep
        });
        if self.slots.is_empty() {
            self.canvas = None;
            self.ctx = None;
        }
    }
}

/// A mark's picture on `canvas`; where its parts are in it.
fn paint(canvas: &mut Canvas, of: &Painted) -> Layout {
    let mut layout = marks::layout(of.tall, 4.0);
    // Twice: the letters are measured with the fonts a first frame brings.
    for _ in 0..2 {
        canvas.paint(0.0, |p| {
            layout = marks::layout(of.tall, marks::long(p, &of.host));
            marks::paint(p, &layout, &of.host, of.pointed);
        });
    }
    layout
}

impl Slot {
    fn new(overlay: &vr::Overlay, place: usize, mark: u64) -> Option<Self> {
        // SteamVR's overlays all taken: no mark for now, asked again next turn.
        let handle = super::slots::create(overlay, &format!("{}.code.{place}", super::KEY), "Orbiters QR code in view").ok()?; // i18n: not shown (a name for SteamVR)
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, SORT_ORDER);
        Some(Self { handle, place, mark, painted: None, layout: marks::layout(1.0, 1.0), spot: None, told: None, width: 0.0, alpha: 0.0, alpha_told: -1.0, visible: false, current: false })
    }

    /// `at`: the code's own place (its middle), in the play space.
    fn place(&mut self, overlay: &vr::Overlay, at: &Matrix34, side: f32) {
        let (pose, width) = self.layout.overlay(at, side);
        if (width / self.width.max(1e-6) - 1.0).abs() > 1e-3 && overlay.set_width_in_meters(self.handle, width).is_ok() {
            self.width = width;
        }
        if !self.told.is_some_and(|(told, _)| space::near(&told, &pose, 0.0005, 1e-6)) && overlay.set_transform_absolute(self.handle, &pose).is_ok() {
            self.told = Some((pose, self.layout.target(at, side)));
        }
        if self.alpha != self.alpha_told && overlay.set_alpha(self.handle, self.alpha).is_ok() {
            self.alpha_told = self.alpha;
        }
    }

    fn show(&mut self, overlay: &vr::Overlay) {
        if !self.visible {
            self.visible = overlay.show(self.handle).is_ok();
        }
    }

    fn hide(&mut self, overlay: &vr::Overlay) {
        if self.visible && overlay.hide(self.handle).is_ok() {
            self.visible = false;
        }
    }
}
