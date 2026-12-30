//! Lining the trackers up, seen live (batch 1291; the owner: "I would like the playspace calibration progress to be seen live so we seen in
//! live the trackers getting closer to their real location (and to the controllers we're shaking)").
//!
//! While something is measured each tracker is drawn, as what it is, where it is thought to be: from where it was, nearer to its real place as
//! the measure gets surer. A ring stands round the controller that is held with one, a line from it to that tracker says what is still
//! between them, and the ring round the tracker fills as the measure does. The words are the card's before the person
//! ([`super::orbit`]'s `space_card`), or the sheet's.
//!
//! Only that is shown. The play space changes at the end, as it always did, but not before the marks have arrived ([`Live::arrived`]): what
//! SteamVR then shows is where they stand already. Moving everything along on the way would move what other applications have on the trackers
//! (a body in VRChat) through the room and at every correction.
//!
//! The way there is a function of time ([`Way`]) which the measuring thread sets and the overlay's loop asks at each of the headset's
//! frames: the marks go as evenly as the frames do, however often the estimate comes. Nothing of it is there while nothing is measured.

use super::floating::space::{self, compose, inverse, V3};
pub use super::space_mend::matrix;
use super::space_mend::rigid;
use super::{slots, Canvas, Presenter};
use crate::overlay::orbit::panels::look;
use egui::{pos2, vec2, Color32, Painter, Pos2, Shape, Stroke};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34, OverlayHandle};
use orbiters_smooth::calibrate::Rigid;
use orbiters_smooth::shake::apart;
use std::time::{Duration, Instant};

/// The marks reach a new estimate in this long (seconds).
pub const ARRIVES: f64 = 0.5;
/// They stay this long once everything is where it belongs, for that to be seen.
const STAYS: f64 = 1.6;
/// A line-up waits no longer than this for them.
const WAITS: f64 = 1.0;
/// SteamVR shows the trackers as they were this long after they were moved, at most.
const SHOWN_LATE: f64 = 0.3;

/// From one place of the second system to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub from: Rigid,
    pub to: Rigid,
    /// What goes there straight, in the second system.
    pub about: [f64; 3],
    pub began: f64,
}

impl Way {
    pub fn at(&self, now: f64) -> Rigid {
        let x = ((now - self.began) / ARRIVES).clamp(0.0, 1.0);
        // Fast first, then ever slower: from one correction to the next it goes on as it went.
        if x >= 1.0 { self.to } else { self.from.toward_about(&self.to, self.about, 1.0 - (1.0 - x).powi(3)) }
    }
}

/// What is shown, on the clock of the thread that measures.
#[derive(Clone, Debug)]
pub struct Live {
    pub way: Way,
    /// Where SteamVR has the second system now, and where it had it until when.
    pub given: Rigid,
    pub before: Option<(Rigid, f64)>,
    /// The controller and the tracker in one hand.
    pub held: Option<(u32, u32)>,
    pub done: f64,
    /// The trackers, one bit a device.
    pub trackers: u64,
    /// Since when nothing is measured any more.
    pub ended: Option<f64>,
    /// Since when a line-up waits for the marks.
    waits: Option<f64>,
}

impl Live {
    pub fn new(at: Rigid, given: Rigid, now: f64) -> Self {
        Self { way: Way { from: at, to: at, about: [0.0; 3], began: now - ARRIVES }, given, before: None, held: None, done: 0.0, trackers: 0, ended: None, waits: None }
    }

    /// The second system is thought to be at `to` now.
    pub fn goes(&mut self, to: Rigid, about: [f64; 3], now: f64) {
        if apart(&self.way.to, &to, about) > 5e-4 {
            self.way = Way { from: self.way.at(now), to, about, began: now };
        }
    }

    /// What is measured is over: a moment more, and there is nothing to show.
    pub fn over(&self, now: f64) -> bool {
        self.ended.is_some_and(|t| now - t > STAYS)
    }

    /// The marks are where they were to go: what SteamVR has may follow, and nothing jumps before the eyes.
    pub fn arrived(&mut self, now: f64) -> bool {
        let there = now - self.way.began >= ARRIVES || now - *self.waits.get_or_insert(now) > WAITS;
        if there {
            self.waits = None;
        }
        there
    }

    /// No line-up waits for them.
    pub fn nothing_waits(&mut self) {
        self.waits = None;
    }

    /// SteamVR is given another place for the second system.
    pub fn gave(&mut self, given: Rigid, now: f64) {
        if given != self.given {
            self.before = Some((self.given, now));
            self.given = given;
        }
    }

    /// Where a tracker is thought to be, in the headset's raw space, from where SteamVR has it (`is`). `last`: where it was drawn last. For a
    /// moment after it was moved SteamVR has it still where it was, or already where it goes: whichever is no leap from there.
    pub fn thought(&self, is: &Rigid, last: Option<[f64; 3]>, now: f64) -> Rigid {
        let shown = self.way.at(now);
        let by = |given: &Rigid| shown.then(&given.inverse()).then(is);
        let new = by(&self.given);
        let Some(((before, _), last)) = self.before.filter(|(_, t)| now - t < SHOWN_LATE).zip(last) else { return new };
        let old = by(&before);
        let far = |r: &Rigid| (0..3).map(|k| (r.t[k] - last[k]).powi(2)).sum::<f64>();
        if far(&old) < far(&new) { old } else { new }
    }
}

/// [`Live`] as the measuring thread told it, for the overlay's loop: its clock goes on from there.
#[derive(Clone, Debug)]
pub struct Told {
    pub live: Live,
    pub now: f64,
    pub at: Instant,
}

/// A mark's picture: this wide in the room, and so many pixels.
const WIDE: f32 = 0.16;
const PX: u32 = 176;
/// A tracker: its middle, how far its three feet go beyond, and half its height (metres).
const PUCK: f32 = 0.04;
const FEET: f32 = 0.008;
const HALF: f32 = 0.013;
/// The line's picture is this wide; nearer to each other than this the two have none.
const LINE: f32 = 0.03;
const NEAR: f32 = 0.13;
/// The line has one picture, drawn once: so many dashes, this far apart. A shorter line shows as much of it as it is long, a longer one all of
/// it, stretched. (Drawn anew for each length it asked for a texture of another size a few times a second, and for memory that was never given back.)
const DASHES: usize = 40;
const DASH: f32 = 0.04;
pub const LINE_PX: [u32; 2] = [21, 344];
/// A tracker turned this much from how it was drawn is drawn again (the sine of it), and no more often than this: the one in the hand, which is
/// looked at, and the others.
const TURNS: f32 = 0.05;
const AGAIN: [Duration; 2] = [Duration::from_millis(30), Duration::from_millis(60)];
const FADE: f32 = 0.2;
const ORDER: u32 = 24;

/// How a tracker is seen: how it is turned before the eyes, whether it is the one in the hand, and how much of its ring is full.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// Its three axes as they lie across, up and towards the eyes.
    pub turn: [[f32; 3]; 3],
    pub held: bool,
    pub done: f32,
}

impl Seen {
    pub fn new(tracker: &Matrix34, board: &Matrix34, held: bool, done: f32) -> Self {
        let turn = std::array::from_fn(|k| std::array::from_fn(|to| space::dot(space::axis(tracker, k), space::axis(board, to))));
        Self { turn, held, done: if held { done } else { 0.0 } }
    }
    fn like(&self, other: &Self) -> bool {
        self.held == other.held && (self.done - other.done).abs() < 0.015 && self.turn.iter().flatten().zip(other.turn.iter().flatten()).all(|(a, b)| (a - b).abs() < TURNS)
    }
}

/// The controller's ring is the same from everywhere.
const RING: Seen = Seen { turn: [[0.0; 3]; 3], held: true, done: -1.0 };

fn ring(p: &Painter, c: Pos2, r: f32, part: f32, stroke: Stroke) {
    const STEPS: usize = 72;
    let points: Vec<Pos2> = (0..=(STEPS as f32 * part.clamp(0.0, 1.0)) as usize)
        .map(|i| {
            let a = i as f32 / STEPS as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    if points.len() > 1 {
        p.add(Shape::line(points, stroke));
    }
}

/// A tracker as it is turned before the eyes, lit from over them; in the hand, with the measure's ring round it.
pub fn paint_mark(p: &Painter, seen: &Seen) {
    let (c, k) = (pos2(PX as f32, PX as f32) / 2.0, PX as f32 / WIDE);
    let edge = Color32::from_black_alpha(165);
    if seen.done < 0.0 {
        // Round the controller, open in the middle: SteamVR's own picture of it is there.
        ring(p, c, 0.055 * k, 1.0, Stroke::new(0.011 * k, edge));
        ring(p, c, 0.055 * k, 1.0, Stroke::new(0.006 * k, Color32::WHITE));
        return;
    }
    let ink = if seen.held { look::bright(look::accent()) } else { Color32::from_gray(205) };
    if seen.held {
        ring(p, c, 0.07 * k, 1.0, Stroke::new(0.012 * k, edge));
        ring(p, c, 0.07 * k, seen.done, Stroke::new(0.007 * k, ink));
    }
    let [x, y, z] = seen.turn;
    let at = |v: [f32; 3]| c + vec2(v[0] * x[0] + v[1] * y[0] + v[2] * z[0], -(v[0] * x[1] + v[1] * y[1] + v[2] * z[1])) * k;
    // Its axis towards the eyes or away from them: the face that is seen is the nearer one.
    let near = if z[2] >= 0.0 { HALF } else { -HALF };
    const SIDES: usize = 48;
    let rim = |high: f32, wider: f32| -> Vec<Pos2> {
        (0..SIDES)
            .map(|i| {
                let a = i as f32 / SIDES as f32 * std::f32::consts::TAU;
                let r = PUCK + FEET * (3.0 * a).cos() + wider;
                at([a.cos() * r, a.sin() * r, high])
            })
            .collect()
    };
    let shade = |light: f32| Color32::from_rgb((ink.r() as f32 * light) as u8, (ink.g() as f32 * light) as u8, (ink.b() as f32 * light) as u8);
    let face = |points: Vec<Pos2>, fill: Color32, stroke: Stroke| p.add(Shape::Path(egui::epaint::PathShape { points, closed: true, fill, stroke: stroke.into() }));
    let (far, top) = (rim(-near, 0.0), rim(near, 0.0));
    let dark = Stroke::new(0.007 * k, edge);
    face(far.clone(), shade(0.42), dark);
    face(top.clone(), shade(0.42), dark);
    for i in 0..SIDES {
        let j = (i + 1) % SIDES;
        face(vec![far[i], far[j], top[j], top[i]], shade(0.42), Stroke::NONE);
    }
    // Lit from above: a face that looks up is the brightest.
    let up = z[1] * near.signum();
    face(top, shade(0.82 + 0.18 * up), Stroke::NONE);
    let dot: Vec<Pos2> = (0..24).map(|i| { let a = i as f32 / 24.0 * std::f32::consts::TAU; at([a.cos() * 0.012, a.sin() * 0.012, near]) }).collect();
    face(dot, shade(0.3), Stroke::NONE);
}

/// How much of its picture a line this long shows, from the bottom, and how wide a texel of it is against its height
/// ([`vr::Overlay::set_texel_aspect`]): as high as the line is long, whatever that is.
fn line_shows(long: f32) -> (f32, f32) {
    let part = (long / (DASHES as f32 * DASH)).clamp(0.01, 1.0);
    (part, LINE * LINE_PX[1] as f32 / LINE_PX[0] as f32 * part / long.max(1e-3))
}

/// From the controller (at the bottom) to the tracker thought to be there.
pub fn paint_line(p: &Painter) {
    let (w, h) = (LINE_PX[0] as f32, LINE_PX[1] as f32);
    let step = h / DASHES as f32;
    let mut y = h - step * 0.4;
    while y > step * 0.3 {
        let dash = [pos2(w / 2.0, y), pos2(w / 2.0, (y - step * 0.5).max(0.0))];
        p.line_segment(dash, Stroke::new(w * 0.42, Color32::from_black_alpha(150)));
        p.line_segment(dash, Stroke::new(w * 0.22, look::bright(look::accent())));
        y -= step;
    }
}

/// All marks of one turn, laid out in the standing universe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    /// Each tracker by its device, where its picture stands, and how it is seen.
    pub trackers: Vec<(u32, Matrix34, Seen)>,
    pub ring: Option<Matrix34>,
    /// From the controller to its tracker, and how long.
    pub line: Option<(Matrix34, f32)>,
}

/// `raw`: each device where SteamVR has it in the raw space, with its index; `stands`: where the standing universe is in it; `last`: where
/// each tracker was drawn last, kept up here.
pub fn lay(live: &Live, now: f64, raw: &[(u32, Matrix34)], stands: &Matrix34, last: &mut Vec<(u32, [f64; 3])>) -> Laid {
    let mut out = Laid::default();
    let into = inverse(stands);
    let pose = |i: u32| raw.iter().find(|r| r.0 == i).map(|r| r.1);
    let Some(eyes) = pose(0).map(|head| space::position(&compose(&into, &head))) else { return out };
    let board = |at: V3| space::facing(at, eyes, [0.0, 1.0, 0.0]).unwrap_or_else(|| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], at));
    let mut drawn = Vec::new();
    for (i, is) in raw.iter().filter(|(i, _)| *i < 64 && live.trackers & 1 << *i != 0) {
        let Some(is) = rigid(is) else { continue };
        let thought = live.thought(&is, last.iter().find(|l| l.0 == *i).map(|l| l.1), now);
        drawn.push((*i, thought.t));
        let at = compose(&into, &matrix(&thought));
        let stands = board(space::position(&at));
        let held = live.held.is_some_and(|h| h.1 == *i);
        out.trackers.push((*i, stands, Seen::new(&at, &stands, held, live.done as f32)));
    }
    *last = drawn;
    if let Some((hand, tracker)) = live.held {
        if let Some(hand) = pose(hand).map(|h| space::position(&compose(&into, &h))) {
            out.ring = Some(board(hand));
            let there = out.trackers.iter().find(|t| t.0 == tracker).map(|t| space::position(&t.1));
            out.line = there.and_then(|there| {
                let way = space::sub(there, hand);
                let long = space::length(way);
                // From ring to ring.
                let (start, long) = (space::add(hand, space::scale(way, 0.055 / long.max(1e-3))), long - 0.055 - 0.07);
                (long >= NEAR - 0.125).then(|| (space::along(start, space::scale(way, 1.0 / (long + 0.125)), long, eyes), long))
            });
        }
    }
    out
}

struct Board {
    handle: OverlayHandle,
    /// What its picture shows, and when that was drawn.
    seen: Option<(Seen, Instant)>,
    /// The line's picture is there.
    drawn: bool,
    told: Option<(Matrix34, f32)>,
    visible: bool,
}

impl Board {
    fn new(overlay: &vr::Overlay, what: &str, wide: f32, order: u32, alpha: f32) -> Option<Self> {
        let handle = slots::create(overlay, &format!("{}.live-space.{what}", super::KEY), "Orbiters trackers").ok()?; // i18n: not shown (a name for SteamVR)
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_width_in_meters(handle, wide);
        let _ = overlay.set_sort_order(handle, order);
        let _ = overlay.set_alpha(handle, alpha);
        Some(Self { handle, seen: None, drawn: false, told: None, visible: false })
    }

    fn mark(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, canvas: &mut Canvas, at: &Matrix34, seen: &Seen) {
        let now = Instant::now();
        let again = |(was, at): &(Seen, Instant)| was.held != seen.held || !was.like(seen) && now.saturating_duration_since(*at) >= AGAIN[usize::from(!seen.held)];
        if self.seen.as_ref().is_none_or(again) {
            canvas.resize(PX, PX, 1.0);
            presenter.show(overlay, self.handle, canvas.paint(0.0, |p| paint_mark(p, seen)), PX, PX);
            self.seen = Some((*seen, now));
        }
        self.stand(overlay, at, 0.0);
    }

    fn line(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, canvas: &mut Canvas, at: &Matrix34, long: f32) {
        let [w, h] = LINE_PX;
        if !self.drawn {
            canvas.resize(w, h, 1.0);
            presenter.show(overlay, self.handle, canvas.paint(0.0, paint_line), w, h);
            self.drawn = true;
        }
        let was = self.told.map(|(_, l)| line_shows(l));
        let is = line_shows(long);
        if self.told.is_none_or(|(_, l)| (l - long).abs() > 0.001) {
            if was.is_none_or(|w| w.0 != is.0) {
                let _ = overlay.set_texture_bounds(self.handle, 0.0, 1.0 - is.0, 1.0, 1.0);
            }
            if was.is_none_or(|w| (w.1 / is.1 - 1.0).abs() > 1e-4) {
                let _ = overlay.set_texel_aspect(self.handle, is.1);
            }
        }
        self.stand(overlay, at, long);
    }

    fn stand(&mut self, overlay: &vr::Overlay, at: &Matrix34, long: f32) {
        if self.told.is_none_or(|(t, l)| !space::near(&t, at, 0.0005, 1e-5) || (l - long).abs() > 0.001) {
            self.told = overlay.set_transform_absolute(self.handle, at).is_ok().then_some((*at, long));
        }
        if !self.visible {
            self.visible = overlay.show(self.handle).is_ok();
        }
    }

    fn hide(&mut self, overlay: &vr::Overlay) {
        if self.visible {
            self.visible = overlay.hide(self.handle).is_err();
        }
    }
}

/// The marks, for the overlay's loop. Nothing while nothing is measured.
#[derive(Default)]
pub struct SpaceLive {
    marks: Vec<(u32, Board)>,
    ring: Option<Board>,
    line: Option<Board>,
    canvas: Option<Canvas>,
    last: Vec<(u32, [f64; 3])>,
    alpha: f32,
    /// From SteamVR's sync to the light, once it was asked.
    photons: Option<f32>,
}

impl SpaceLive {
    pub fn up(&self) -> bool {
        self.canvas.is_some()
    }

    /// Once a turn; `told`: what is measured, and where that has the trackers. `seen`: the headset is on.
    pub(super) fn update(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client, presenter: &mut Presenter, told: Option<Told>, seen: bool, dt: f32) {
        let told = told.filter(|_| seen);
        if told.is_none() && !self.up() {
            return;
        }
        let step = if told.is_some() { dt } else { -dt };
        if let Some(Told { live, now, at }) = told {
            // Where they are at the light of the next frame, as SteamVR draws the controllers.
            let ahead = *self.photons.get_or_insert_with(|| steamvr.float_property(0, vr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).filter(|s| (0.0..0.1).contains(s)).unwrap_or(0.011));
            let (mut raw, mut standing) = ([vr::Pose::default(); vr::MAX_DEVICES], [vr::Pose::default(); vr::MAX_DEVICES]);
            steamvr.poses(vr::Universe::Raw, &mut raw);
            steamvr.poses(vr::Universe::Standing, &mut standing);
            if !(raw[0].pose_is_valid && standing[0].pose_is_valid) {
                return;
            }
            let stands = compose(&raw[0].device_to_absolute, &inverse(&standing[0].device_to_absolute));
            steamvr.predicted_poses(vr::Universe::Raw, ahead, &mut raw);
            let raw: Vec<(u32, Matrix34)> = (0u32..).zip(&raw).filter(|(_, p)| p.pose_is_valid && p.device_is_connected).map(|(i, p)| (i, p.device_to_absolute)).collect();
            let laid = lay(&live, now + at.elapsed().as_secs_f64(), &raw, &stands, &mut self.last);
            self.show(overlay, presenter, &laid);
        }
        let was = self.alpha;
        self.alpha = (was + step / FADE).clamp(0.0, 1.0);
        if self.alpha != was {
            for h in self.handles() {
                let _ = overlay.set_alpha(h, self.alpha);
            }
        }
        if self.alpha == 0.0 && step < 0.0 {
            for h in self.handles() {
                let _ = overlay.destroy(h);
                presenter.forget(h);
            }
            *self = Self::default();
        }
    }

    fn handles(&self) -> Vec<OverlayHandle> {
        self.marks.iter().map(|m| &m.1).chain(&self.ring).chain(&self.line).map(|b| b.handle).collect()
    }

    fn show(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, laid: &Laid) {
        let alpha = self.alpha;
        let canvas = self.canvas.get_or_insert_with(|| Canvas::new(PX, PX));
        for (i, board) in &mut self.marks {
            if laid.trackers.iter().all(|t| t.0 != *i) {
                // Lost from sight: its mark comes back with it.
                board.hide(overlay);
            }
        }
        for (i, at, seen) in &laid.trackers {
            let known = self.marks.iter().position(|m| m.0 == *i).or_else(|| {
                // (SteamVR has no overlay left: the others show.)
                self.marks.push((*i, Board::new(overlay, &format!("tracker.{i}"), WIDE, ORDER + 2, alpha)?));
                Some(self.marks.len() - 1)
            });
            if let Some((_, board)) = known.and_then(|k| self.marks.get_mut(k)) {
                board.mark(overlay, presenter, canvas, at, seen);
            }
        }
        if laid.ring.is_some() && self.ring.is_none() {
            self.ring = Board::new(overlay, "controller", WIDE, ORDER + 1, alpha);
        }
        if let Some(ring) = &mut self.ring {
            match &laid.ring {
                Some(at) => ring.mark(overlay, presenter, canvas, at, &RING),
                None => ring.hide(overlay),
            }
        }
        if laid.line.is_some() && self.line.is_none() {
            self.line = Board::new(overlay, "line", LINE, ORDER, alpha);
        }
        if let Some(line) = &mut self.line {
            match &laid.line {
                Some((at, long)) => line.line(overlay, presenter, canvas, at, *long),
                None => line.hide(overlay),
            }
        }
    }

    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        for h in self.handles() {
            let _ = overlay.destroy(h);
        }
        *self = Self::default();
    }
}

/// The marks' pictures and where their corners are in the room, from the top left around: for the pictures of `--screenshot`.
pub fn pictures(laid: &Laid) -> Vec<(Vec<u8>, [u32; 2], [V3; 4])> {
    let corners = |at: &Matrix34, wide: f32, high: f32| [[-wide, high, 0.0], [wide, high, 0.0], [wide, -high, 0.0], [-wide, -high, 0.0]].map(|c| space::apply(at, c.map(|x| x / 2.0)));
    let mut out = Vec::new();
    if let Some((at, long)) = &laid.line {
        let [w, h] = LINE_PX;
        let rows = ((h as f32 * line_shows(*long).0).round() as u32).clamp(1, h);
        let whole = Canvas::new(w, h).paint(0.0, paint_line).to_vec();
        out.push((whole[(4 * w * (h - rows)) as usize..].to_vec(), [w, rows], corners(at, LINE, *long)));
    }
    for (at, seen) in laid.ring.iter().map(|at| (at, &RING)).chain(laid.trackers.iter().map(|t| (&t.1, &t.2))) {
        out.push((Canvas::new(PX, PX).paint(0.0, |p| paint_mark(p, seen)).to_vec(), [PX; 2], corners(at, WIDE, WIDE)));
    }
    out
}

/// How long after the last word of the measuring thread its marks are still believed.
pub const BELIEVED: Duration = Duration::from_secs(2);

#[cfg(test)]
mod tests;
