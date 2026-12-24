//! VRChat's Quick Menu going away under a press of its own buttons (Enzo, 2026-11-13: "When I click on a menu button from the quick menu (opening the Avatar page
//! for instance on the big menu and making the quick menu go away), the overlay stays [...] could be with invisible buttons hitbox at the same place as the vrchat
//! quick menu buttons").
//!
//! VRChat says nothing of its menus; [`super::vr::MenuButtons`] follows the button that opens its Quick Menu, and nothing saw a button *inside* it take it away.
//!
//! **Hit areas on VRChat's buttons** are [`super::vr`]'s `ghost` since batch 1235, on a plane of their own. **Why not on the plane of our parts** (measured in the
//! SteamVR sandbox with real VRChat, `done4-shell.md`): VRChat draws its laser from the controller's raw pose with an offset of its own, not from the controller's tip that Orbiters' laser uses: pointed at one of Orbiters' tiles, VRChat's beam went
//! a long way past it. And the plane Orbiters lays its parts on was matched to VRChat's menu by eye, which leaves its depth free: VRChat's laser, coming from below,
//! landed one to two buttons away from where the same plane put it (aimed at Avatars, VRChat pressed Shop; aimed at the tabs, Groups). A button-by-button
//! map on that plane would close the parts on the wrong buttons and miss the right ones.
//!
//! **What is done here, for whatever the ghost does not know:** a click VRChat itself received (the pointing hand's trigger down and up off Orbiters' parts, read with no trigger taken:
//! nothing here is an overlay and no click is swallowed, [`ClickWatch`]) is the cue to look whether VRChat's Quick Menu is still there, in the headset's own
//! picture: its row of tabs (rocket, bell, pin, camera, sound, chat, gear, on every page of it and on nothing else) where the plane puts it **as seen from the eye**,
//! which is what was matched by eye. [`Sight`] reads only that small part of one eye, on its own thread, a few times after a click; the tabs' shapes are the
//! desktop detector's ([`super::detect`]), sampled through the eye's projection. [`QmCheck`] decides: seen there in this opening, then not seen twice after a click:
//! it went (its Main Menu, Home, a portal...), and Orbiters' parts go. The same looks after a press of the menu button put right any other way the two got out of
//! step (VRChat's Main Menu closes on that press without opening the Quick Menu). Out of view, unreadable, or never seen in this opening: nothing is decided, and
//! the parts behave as before.

use super::super::floating::space::{self, V3};
use super::detect::{ICON_HALF, ICON_PATCH};
use super::vr::Plane;
use super::zones::{QM_ICONS_X, QM_ICONS_Y};
use orbiters_openvr::Matrix34;
use std::time::{Duration, Instant};

/// Watches the trigger VRChat gets, per hand: a click is down and up, begun off Orbiters' parts (a press begun on them was blocked from VRChat).
#[derive(Clone, Copy, Debug)]
pub struct ClickWatch {
    was: [bool; 2],
    ours: [bool; 2],
    /// A press seen beginning, per hand: one held from before clicks nothing when let go.
    began: [bool; 2],
}

impl Default for ClickWatch {
    fn default() -> Self {
        // A trigger already held when this starts clicks nothing.
        Self { was: [true; 2], ours: [false; 2], began: [false; 2] }
    }
}

impl ClickWatch {
    /// One turn: whether each hand's press began on Orbiters' parts (blocked), each trigger, and which hand may point (not the one holding the menu). True when
    /// VRChat got a click.
    pub fn step(&mut self, on_ours: [bool; 2], trigger: [bool; 2], pointing: [bool; 2]) -> bool {
        let mut clicked = false;
        for hand in 0..2 {
            let (down, was) = (trigger[hand], self.was[hand]);
            if down && !was {
                self.ours[hand] = on_ours[hand];
                self.began[hand] = true;
            } else if !down && was {
                clicked |= pointing[hand] && !self.ours[hand] && self.began[hand];
                self.ours[hand] = false;
                self.began[hand] = false;
            }
            self.was[hand] = down;
        }
        clicked
    }

    /// A menu closed or another opened: a trigger held through it clicks nothing.
    pub fn reset(&mut self) {
        self.was = [true; 2];
        self.began = [false; 2];
    }
}

/// Where a point lies in an eye's picture: `eye` the eye's pose in the play space, `raw` its sides' tangents ([`orbiters_openvr::Client::projection_raw`]), `size`
/// the picture's pixels. `None` behind the eye.
pub fn in_eye(eye: &Matrix34, raw: [f32; 4], size: [u32; 2], p: V3) -> Option<[f32; 2]> {
    let c = space::apply(&space::inverse(eye), p);
    if c[2] > -0.01 {
        return None;
    }
    let [left, right, top, bottom] = super::camera_track::eye_sides(raw);
    let (x, y) = (c[0] / -c[2], -c[1] / -c[2]);
    Some([(x - left) / (right - left) * size[0] as f32, (y - top) / (bottom - top) * size[1] as f32])
}

/// A point of the Quick Menu, in its units (x right, y down from its middle), in the play space.
pub fn on_plane(plane: &Plane, x: f32, y: f32) -> V3 {
    space::apply(&plane.frame, [x * plane.unit, -y * plane.unit, 0.0])
}

/// How far each icon is looked for from where the plane puts it, in the menu's units, and in what steps. The plane was matched to VRChat's menu by eye, from
/// Enzo's eyes and hands: seen from elsewhere it is off by up to an icon's width and turned a little (measured in the SteamVR sandbox: 48 units at the row's
/// left end, 28 at its right, 8 to 16 up), so each icon is looked for on its own.
const SHIFT_X: f32 = 56.0;
const SHIFT_Y: f32 = 32.0;
const STEP: f32 = 4.0;
/// An icon is there at this likeness or better (sandbox, real VRChat: its tabs 0.62 to 0.77, pictures without its Quick Menu 0.56 at most).
pub const VR_ICON_MATCH: f32 = 0.6;
/// Icons found must agree on how far off the plane is, within this (units): elsewhere in a picture likenesses come at shifts all over.
const AGREE: f32 = 16.0;
/// At least this many found: its Quick Menu is there. Live in the sandbox, real VRChat: 4 on its Launch Pad, 3 on its other pages (the open tab is lit and
/// looks like no icon); pictures without it: 1.
pub const SEEN_AT_LEAST: usize = 3;
/// Weak evidence. One icon can also be the only visible part of a live menu.
pub const GONE_AT_MOST: usize = 1;

/// The Quick Menu's plane as the eye sees it: a point of it (units) to the eye's picture (pixels).
struct Seen {
    c0: V3,
    a: V3,
    b: V3,
    sides: [f32; 4],
    size: [f32; 2],
}

impl Seen {
    fn new(eye: &Matrix34, raw: [f32; 4], size: [u32; 2], plane: &Plane) -> Self {
        let inv = space::inverse(eye);
        let c0 = space::apply(&inv, space::position(&plane.frame));
        let a = space::rotate(&inv, space::scale(space::axis(&plane.frame, 0), plane.unit));
        let b = space::rotate(&inv, space::scale(space::axis(&plane.frame, 1), -plane.unit));
        Self { c0, a, b, sides: super::camera_track::eye_sides(raw), size: [size[0] as f32, size[1] as f32] }
    }

    fn at(&self, x: f32, y: f32) -> Option<[f32; 2]> {
        let c: V3 = std::array::from_fn(|i| self.c0[i] + self.a[i] * x + self.b[i] * y);
        if c[2] > -0.01 {
            return None;
        }
        let [left, right, top, bottom] = self.sides;
        Some([(c[0] / -c[2] - left) / (right - left) * self.size[0], (-c[1] / -c[2] - top) / (bottom - top) * self.size[1]])
    }

    /// The part of the picture the row and every shift tried lie in (x0, y0, x1, y1): `None` when any of it is behind the eye or off the picture.
    fn row_area(&self) -> Option<[f32; 4]> {
        let (x0, x1) = (QM_ICONS_X[0] - ICON_HALF - SHIFT_X, QM_ICONS_X[QM_ICONS_X.len() - 1] + ICON_HALF + SHIFT_X);
        let (y0, y1) = (QM_ICONS_Y - ICON_HALF - SHIFT_Y, QM_ICONS_Y + ICON_HALF + SHIFT_Y);
        self.area(x0, y0, x1, y1)
    }

    fn area(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<[f32; 4]> {
        let mut area = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let p = self.at(x, y)?;
            if !(0.0..self.size[0] - 1.0).contains(&p[0]) || !(0.0..self.size[1] - 1.0).contains(&p[1]) {
                return None;
            }
            area = [area[0].min(p[0]), area[1].min(p[1]), area[2].max(p[0]), area[3].max(p[1])];
        }
        Some(area)
    }
}

/// How many of the tabs' icons the picture shows (`grey` reads it at a pixel of the whole eye), each looked for on its own about where the plane puts it, those
/// found agreeing on how far off it is. `None` when the row is not in view.
fn count(seen: &Seen, grey: impl Fn(f32, f32) -> f32) -> Option<usize> {
    seen.row_area()?;
    let g = |v: usize| ((v as f32 + 0.5) / ICON_PATCH as f32 * 2.0 - 1.0) * ICON_HALF;
    let steps = |from: f32, to: f32, step: f32| (0..=(((to - from) / step) as usize)).map(move |k| from + k as f32 * step);
    let mut found: Vec<[f32; 2]> = Vec::new();
    for (icon, x) in QM_ICONS_X.iter().enumerate() {
        let likeness = |dx: f32, dy: f32| -> Option<f32> {
            let mut patch = [0.0f32; ICON_PATCH * ICON_PATCH];
            for (k, v) in patch.iter_mut().enumerate() {
                let p = seen.at(x + dx + g(k % ICON_PATCH), QM_ICONS_Y + dy + g(k / ICON_PATCH))?;
                *v = grey(p[0], p[1]);
            }
            Some(super::detect::icon_correlation(&patch, icon))
        };
        // Every second step first, then about the best of those.
        let mut best = (f32::MIN, [0.0f32; 2]);
        for dy in steps(-SHIFT_Y, SHIFT_Y, 2.0 * STEP) {
            for dx in steps(-SHIFT_X, SHIFT_X, 2.0 * STEP) {
                let score = likeness(dx, dy)?;
                if score > best.0 {
                    best = (score, [dx, dy]);
                }
            }
        }
        let [cx, cy] = best.1;
        for dy in steps(cy - STEP, cy + STEP, STEP / 2.0) {
            for dx in steps(cx - STEP, cx + STEP, STEP / 2.0) {
                let score = likeness(dx, dy)?;
                if score > best.0 {
                    best = (score, [dx, dy]);
                }
            }
        }
        if best.0 >= VR_ICON_MATCH {
            found.push(best.1);
        }
    }
    if found.is_empty() {
        return Some(0);
    }
    let median = |i: usize| {
        let mut v: Vec<f32> = found.iter().map(|f| f[i]).collect();
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let (mx, my) = (median(0), median(1));
    Some(found.iter().filter(|f| (f[0] - mx).abs() <= AGREE && (f[1] - my).abs() <= AGREE).count())
}

/// What [`Sight`] is asked to look at.
#[derive(Clone, Copy)]
pub struct Ask {
    /// The left eye's pose in the play space, now, and its sides' tangents.
    pub eye: Matrix34,
    pub raw: [f32; 4],
    pub plane: Plane,
    pub wheel: Option<Instant>,
}

/// The same reader and at most one outstanding copy for both menus. Echo the
/// wheel request time so an old hand or opening can never vote on the new one.
pub enum Look {
    Tabs(Option<usize>),
    Wheel(Instant, Option<bool>),
}

/// VRChat's wheel has a uniform central disc contrasting with
/// the slices on all sides. Look inside the disc and just outside its boundary
/// around the whole circle. Neither the outer Orbiters ring nor the scene
/// visible through an empty ring is evidence of a wheel. In hand-plane units
/// the disc radius is about 37. Allow for motion between pose and exposure,
/// different slider sizes, a highlighted slice and the stick cursor.
pub(super) fn wheel_hub(grey: impl Fn(f32, f32) -> f32) -> bool {
    const N: usize = 24;
    let rays: [_; N] = std::array::from_fn(|i| (i as f32 * std::f32::consts::TAU / N as f32).sin_cos());
    for r in [37.0, 32.0, 43.0, 27.0, 49.0] {
        for x in [0., -6., 6., -12., 12.] {
            for y in [0., -6., 6., -12., 12.] {
                let inner: [_; N] = std::array::from_fn(|i| {
                    let (dx, dy) = rays[i];
                    grey(x + dx * (r - 6.), y + dy * (r - 6.))
                });
                let mut values = inner;
                let median = *values.select_nth_unstable_by(N / 2, f32::total_cmp).1;
                let hits = rays.iter().zip(inner).filter(|&(&(dx, dy), a)| {
                    (a - median).abs() <= 5. && (grey(x + dx * (r + 6.), y + dy * (r + 6.)) - a).abs() >= 6.
                }).count();
                if hits >= 17 { return true; }
            }
        }
    }
    false
}

/// Whether VRChat's wheel is in the eye's picture around the hand that holds it. The picture only ever takes our ring *away*: the hold
/// that VRChat itself times opens it, at once, as before 2026-12-16 (batch 1228: a person whose headset never showed the wheel to this
/// look never got our ring, "the cover layer of the wheel couldn't be opened properly"). A look that finds no wheel is believed only from
/// a look that has proven it can see one: [`WHEEL_STEADY`] looks in a row that found it, in this opening or at [`TRUSTED_AFTER`] earlier
/// openings this session. One look that found it is no proof: in the sandbox (2026-12-19) a look found the wheel once in some thirty, and
/// the two misses after it took VRChat's wheel, still up, as gone. Believed blindly, two
/// such looks took the wheel as closed while VRChat still had it, so the tap that closed VRChat's wheel was taken as a tap over nothing
/// and opened our Quick Menu's parts with no Quick Menu of VRChat's up (the users' "n4n0 started again" and "floating menu despite the
/// mini menu not being up").
#[derive(Default)]
pub(super) struct WheelCheck {
    opened: Option<Instant>,
    asked: Option<Instant>,
    seen: Option<Instant>,
    misses: u8,
    searched: bool,
    /// Looks in a row that found the wheel, and whether this opening had [`WHEEL_STEADY`] of them.
    run: u8,
    steady: bool,
    /// Openings this session at which [`WHEEL_STEADY`] looks in a row found the wheel (kept from one opening to the next).
    trusted: u8,
}

/// Looks in a row that must find VRChat's wheel before a look that finds none is believed.
pub(super) const WHEEL_STEADY: u8 = 3;

impl WheelCheck {
    pub fn start(&mut self, now: Instant) {
        *self = Self { opened: Some(now), trusted: self.trusted, ..Default::default() };
    }

    pub fn due(&self, now: Instant) -> bool {
        self.asked.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(120))
    }

    pub fn ask(&mut self, now: Instant) {
        self.asked = Some(now);
    }

    /// The eye's picture showed the wheel within the last moment. A hand out of view is not a close. Keep probing so the same wheel can
    /// come back into view.
    pub fn visible(&self, now: Instant) -> bool {
        self.seen.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(480))
    }

    /// Openings this session at which [`WHEEL_STEADY`] looks in a row found the wheel.
    pub fn trusted(&self) -> u8 {
        self.trusted
    }

    /// The hand may drop out of view entirely when a slice is chosen.
    /// Search once for a camera even when there is no readable negative.
    pub fn lost(&mut self, now: Instant) -> bool {
        if self.searched || self.seen.or(self.opened).is_none_or(|t| now.saturating_duration_since(t) < Duration::from_millis(480)) {
            return false;
        }
        self.searched = true;
        true
    }

    /// One look's answer (`found`: a wheel there, none, or unreadable), asked at `at`: whether VRChat's wheel is now taken as gone.
    pub fn gone(&mut self, now: Instant, at: Instant, found: Option<bool>) -> bool {
        if self.asked != Some(at) || now.saturating_duration_since(at) >= Duration::from_millis(480) { return false; }
        // A look able to see a wheel: one that saw it steadily in this opening, or at enough earlier openings.
        let proven = self.steady || self.trusted >= TRUSTED_AFTER;
        match found {
            Some(true) => {
                self.run = self.run.saturating_add(1);
                if self.run >= WHEEL_STEADY && !self.steady {
                    self.steady = true;
                    self.trusted = self.trusted.saturating_add(1);
                }
                self.seen = Some(at);
                self.searched = false;
                self.misses = 0;
            }
            Some(false) => {
                self.run = 0;
                if proven && (self.seen.is_some() || self.opened.is_some_and(|t| at.saturating_duration_since(t) >= Duration::from_millis(300))) {
                    self.misses = self.misses.saturating_add(1);
                } else {
                    self.misses = 0;
                }
            }
            None => self.misses = 0,
        }
        self.misses >= 2
    }
}

pub struct Sight {
    asks: std::sync::mpsc::Sender<Ask>,
    told: std::sync::mpsc::Receiver<Look>,
    pub busy: bool,
    /// The looking thread, joined when the sight goes: its eye reader holds a mirror of SteamVR's and calls through SteamVR's
    /// client as it lets it go, which must happen before the client is cleaned up (light-vr B: it was detached).
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Sight {
    fn drop(&mut self) {
        // No more asks: the thread leaves its loop after the look under way, if any.
        let (none, _) = std::sync::mpsc::channel();
        drop(std::mem::replace(&mut self.asks, none));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Sight {
    /// Where the eye's picture cannot be read: a sight that is never told anything.
    #[cfg(not(windows))]
    pub fn start(_source: orbiters_openvr::compositor::MirrorSource, _adapter: Option<u32>) -> Self {
        let (asks, _) = std::sync::mpsc::channel::<Ask>();
        let (_, told) = std::sync::mpsc::channel();
        Self { asks, told, busy: false, thread: None }
    }

    #[cfg(windows)]
    pub fn start(source: orbiters_openvr::compositor::MirrorSource, adapter: Option<u32>) -> Self {
        let (asks, asked) = std::sync::mpsc::channel::<Ask>();
        let (tell, told) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new().name("orbit-qm-sight".into()).spawn(move || {
            let reader = orbiters_openvr::mirror::EyeReader::new(adapter).ok();
            let mut whole: Option<[u32; 2]> = None;
            while let Ok(ask) = asked.recv() {
                let found = reader.as_ref().and_then(|reader| {
                    let size = match whole {
                        Some(s) => s,
                        None => {
                            let all = reader.read_part(source, orbiters_openvr::compositor::Eye::Left, None).ok()?;
                            *whole.insert(all.whole)
                        }
                    };
                    let seen = Seen::new(&ask.eye, ask.raw, size, &ask.plane);
                    let [x0, y0, x1, y1] = if ask.wheel.is_some() {
                        seen.area(-67., -67., 67., 67.)?
                    } else { seen.row_area()? };
                    let area = [x0 as u32, y0 as u32, (x1 as u32 + 2 - x0 as u32).min(size[0] - x0 as u32), (y1 as u32 + 2 - y0 as u32).min(size[1] - y0 as u32)];
                    let part = reader.read_part(source, orbiters_openvr::compositor::Eye::Left, Some(area)).ok()?;
                    if part.whole != size {
                        whole = Some(part.whole);
                        return None;
                    }
                    let grey = |x: f32, y: f32| {
                        let (fx, fy) = ((x - part.from[0] as f32).clamp(0.0, part.width as f32 - 1.001), (y - part.from[1] as f32).clamp(0.0, part.height as f32 - 1.001));
                        let (ix, iy) = (fx as usize, fy as usize);
                        let (ax, ay) = (fx - ix as f32, fy - iy as f32);
                        let g = |x: usize, y: usize| {
                            let i = (y * part.width as usize + x) * 4;
                            part.rgba.get(i..i + 3).map_or(0.0, |p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0)
                        };
                        (g(ix, iy) * (1.0 - ax) + g(ix + 1, iy) * ax) * (1.0 - ay) + (g(ix, iy + 1) * (1.0 - ax) + g(ix + 1, iy + 1) * ax) * ay
                    };
                    if ask.wheel.is_some() {
                        return Some(usize::from(wheel_hub(|x, y| {
                            // The four corners of this entire patch are in view.
                            seen.at(x, y).map_or(0., |[u, v]| grey(u, v))
                        })));
                    }
                    count(&seen, grey)
                });
                let look = match ask.wheel {
                    Some(at) => Look::Wheel(at, found.map(|n| n != 0)),
                    None => Look::Tabs(found),
                };
                if tell.send(look).is_err() {
                    return;
                }
            }
        });
        Self { asks, told, busy: false, thread: thread.ok() }
    }

    /// Looks once, unless a look is under way.
    pub fn ask(&mut self, ask: Ask) {
        if !self.busy && self.asks.send(ask).is_ok() {
            self.busy = true;
        }
    }

    /// One answer per copy. Unreadable pictures contain no vote.
    pub fn take(&mut self) -> Option<Look> {
        let found = self.told.try_recv().ok()?;
        self.busy = false;
        Some(found)
    }
}

/// Why looks are due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Recheck a Quick Menu or its confirmation dialog on return.
    Resumed,
    /// The Quick Menu is taken as open: is it seen there, to trust a later "not seen".
    Opened,
    /// VRChat got a click while its Quick Menu was taken as open.
    Clicked,
    /// The menu button was pressed: is what the buttons say what shows.
    Pressed,
    /// Check whether an open menu is still there after inactivity, a hitch or possible movement.
    Idle,
}

/// What the looks say to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// VRChat's Quick Menu is not there: Orbiters' parts go.
    Gone,
    /// It is there though taken as closed: Orbiters' parts come.
    There,
    /// It was taken as opened by the menu button and no look found it, while looks found it at earlier openings this session (round 2 of batch 1130 L): VRChat
    /// did not open it, ours and VRChat's were out of step. Orbiters' parts go.
    NeverOpened,
    /// Looked at after a while with nothing touched, by looks that see it at other openings: VRChat's Quick Menu is not there any more. Orbiters' parts go.
    IdleGone,
}

/// Openings at which a look found VRChat's Quick Menu before a look that finds nothing after an opening is believed: on a headset where its row is never
/// found (Enzo's reports of 2026-11-22 to 11-29), nothing changes.
pub const TRUSTED_AFTER: u8 = 2;

/// After a click or a press, looks at these moments: VRChat's menus take about 0.2 to 0.3 s to come or go.
const LOOKS_AFTER: [u64; 4] = [300, 550, 850, 1300];
const LOOKS_AFTER_OPENING: [u64; 2] = [500, 900];
/// While nothing is touched: two looks in a row, so that one picture taken mid-blink of the menu does not decide.
const LOOKS_WHEN_IDLE: [u64; 2] = [0, 400];

/// Decides from looks whether VRChat's Quick Menu is there, against what the buttons say.
#[derive(Debug, Default)]
pub struct QmCheck {
    due: Vec<Instant>,
    why: Option<Why>,
    /// Seen there since it was taken as open: only then is "not seen" believed.
    seen: bool,
    /// Looks in a row that found it gone, or there.
    previous_low: Option<usize>,
    there: u8,
    /// Openings this session at which a look found it: the looks are believed when they find nothing ([`TRUSTED_AFTER`]).
    trusted: u8,
    /// Only one picture can be in flight. Any new plan invalidates the previous answer.
    awaiting: bool,
    retries: u8,
    last_probe: Option<Instant>,
    moving: bool,
}

impl QmCheck {
    fn plan(&mut self, why: Why, now: Instant, after: &[u64]) {
        self.awaiting = false;
        self.retries = 0;
        self.last_probe = Some(now);
        self.why = Some(why);
        self.due = after.iter().map(|ms| now + Duration::from_millis(*ms)).collect();
        (self.previous_low, self.there) = (None, 0);
    }

    /// No looks due, and nothing counted toward a verdict; what was learnt of the looks this session ([`QmCheck::trusted`]) stays.
    pub fn stop(&mut self) {
        *self = Self { trusted: self.trusted, ..Default::default() };
    }

    /// Openings at which a look found VRChat's Quick Menu this session.
    pub fn trusted(&self) -> u8 {
        self.trusted
    }

    /// Why the looks under way were asked for (for the log).
    pub fn why(&self) -> Option<Why> {
        self.why
    }

    pub fn resume(&mut self, now: Instant) {
        self.plan(Why::Resumed, now, &LOOKS_AFTER);
    }

    /// The buttons now take the Quick Menu as open (`true`) or not.
    pub fn taken(&mut self, open: bool, now: Instant) {
        self.seen = false;
        self.plan(if open { Why::Opened } else { Why::Pressed }, now, if open { &LOOKS_AFTER_OPENING } else { &LOOKS_AFTER });
    }

    /// The menu button was pressed and the buttons' answer is the same as before (a long press...): look as well.
    pub fn pressed(&mut self, now: Instant) {
        self.plan(Why::Pressed, now, &LOOKS_AFTER);
    }

    /// The animation delay already elapsed before we inferred a disappearance.
    /// Two fresh frames can disprove it before the ordinary second check at 550 ms.
    pub(super) fn recheck_loss(&mut self, now: Instant) {
        self.seen = false;
        self.plan(Why::Pressed, now, &[100, 300, 650, 1300]);
    }

    pub fn clicked(&mut self, now: Instant) {
        self.plan(Why::Clicked, now, &LOOKS_AFTER);
    }

    /// Nothing touched for a while with the Quick Menu taken as open: is it still there ([`Why::Idle`]).
    pub fn idle(&mut self, now: Instant) {
        self.plan(Why::Idle, now, &LOOKS_WHEN_IDLE);
    }

    /// A turn, jump or slight push is only a reason to look. A held input
    /// cannot keep rescheduling the looks or override a click already being checked.
    pub fn motion(&mut self, now: Instant, moving: bool) {
        let started = moving && !self.moving;
        self.moving = moving;
        if started && self.due.is_empty() && !self.awaiting {
            self.plan(Why::Idle, now, &[150, 350]);
        }
    }

    /// A frame long enough to lose input on either side gets a fresh check, even
    /// if neither button appears to have changed. Never interrupt a click check.
    pub fn after_hitch(&mut self, now: Instant, open: bool) {
        if !self.due.is_empty()
            || self.last_probe.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(3)) {
            return;
        }
        self.plan(if open { Why::Idle } else { Why::Pressed }, now, &[350, 750]);
    }

    /// Discard a delayed result if a different press, click or reset overtook it.
    /// When the headset couldn't see the row, retry twice, never count it as absent.
    pub fn accept(&mut self, now: Instant, found: Option<usize>) -> bool {
        if !std::mem::take(&mut self.awaiting) { return false; }
        if found.is_none() && self.retries < 2 {
            self.retries += 1;
            let after = self.due.last().copied().unwrap_or(now).max(now);
            self.due.push(after + Duration::from_millis(650));
        }
        true
    }

    /// Whether a look is due now.
    pub fn look_now(&mut self, now: Instant) -> bool {
        let due = self.due.first().is_some_and(|at| *at <= now);
        if due {
            self.due.remove(0);
            self.awaiting = true;
            // A backlog of looks after one hitch must not vote twice on one game frame.
            if let Some(next) = self.due.first().copied() {
                let shift = (now + Duration::from_millis(200)).saturating_duration_since(next);
                for at in &mut self.due { *at += shift; }
            }
        }
        due
    }

    /// A look found `found` icons of its tabs (`None`: could not see the row). `open`: what the buttons take it as.
    pub fn found(&mut self, found: Option<usize>, open: bool) -> Option<Verdict> {
        let Some(found) = found else {
            (self.previous_low, self.there) = (None, 0);
            return None;
        };
        if found >= SEEN_AT_LEAST {
            if open && !self.seen && self.why == Some(Why::Opened) {
                self.trusted = self.trusted.saturating_add(1);
            }
            self.seen = true;
            self.previous_low = None;
            self.there = self.there.saturating_add(1);
            if !open && self.there >= 2 {
                self.due.clear();
                return Some(Verdict::There);
            }
        } else if found <= GONE_AT_MOST {
            self.there = 0;
            // A live row can fall from three matches to one for several frames.
            // Require a completely blank row in the pair. A returning confirmation
            // dialog dims the row even further, so keep requiring two blanks there.
            let previous = self.previous_low.replace(found)?;
            if self.why == Some(Why::Resumed) && open {
                if previous == 0 && found == 0 && (self.seen || self.trusted >= TRUSTED_AFTER) {
                    self.due.clear();
                    self.seen = false;
                    return Some(Verdict::IdleGone);
                }
                return None;
            }
            if previous != 0 && found != 0 { return None; }
            // Idle: believed only from looks that have seen it at other openings (a headset where the row is never found keeps the parts until IDLE_UNSEEN).
            if open && self.why == Some(Why::Idle) && self.trusted >= TRUSTED_AFTER {
                self.due.clear();
                self.seen = false;
                return Some(Verdict::IdleGone);
            }
            if open && self.seen && self.why != Some(Why::Idle) {
                self.due.clear();
                self.seen = false;
                return Some(Verdict::Gone);
            }
            // Never seen since the menu button opened it, by looks that see it at other openings: VRChat did not open it (round 2: once ours and VRChat's
            // disagree, every press kept them opposite).
            if open && !self.seen && self.why == Some(Why::Opened) && self.trusted >= TRUSTED_AFTER {
                self.due.clear();
                return Some(Verdict::NeverOpened);
            }
            // Never seen in this opening: nothing is believed. Were the row never found in some light or headset, the parts would otherwise go each time
            // they open. (VRChat's Main Menu closing on the menu button is [`super::vr::MenuButtons::main_menu_opened`]'s.)
        } else {
            // Half there (mid-animation, partly hidden): neither, and the looks in a row start again.
            (self.previous_low, self.there) = (None, 0);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    /// light-vr B: dropping the sight waits for its thread, which ends once it has no more asks (after the look under way).
    #[test]
    fn the_sight_s_thread_ends_before_the_sight_is_gone() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let (asks, asked) = std::sync::mpsc::channel::<super::Ask>();
        let (_tell, told) = std::sync::mpsc::channel();
        let ended = Arc::new(AtomicBool::new(false));
        let flag = ended.clone();
        let thread = std::thread::spawn(move || {
            while asked.recv().is_ok() {}
            std::thread::sleep(std::time::Duration::from_millis(50)); // a release that takes a moment
            flag.store(true, Ordering::SeqCst);
        });
        drop(super::Sight { asks, told, busy: false, thread: Some(thread) });
        assert!(ended.load(Ordering::SeqCst));
    }

    use super::*;

    #[test]
    fn menu_input_stale_eye_answer_cannot_reopen_after_another_press() {
        let t = Instant::now();
        let mut check = QmCheck::default();
        check.taken(true, t);
        assert!(check.look_now(t + Duration::from_millis(500)));
        check.taken(false, t + Duration::from_millis(550));
        assert!(!check.accept(t + Duration::from_millis(570), Some(7)));
        let late = t + Duration::from_secs(2);
        assert!(check.look_now(late));
        assert!(check.accept(late, Some(5)));
        assert_eq!(check.found(Some(5), false), None);
        assert!(!check.look_now(late), "a stalled frame cannot vote twice");
        assert!(check.look_now(late + Duration::from_millis(250)));
        assert!(check.accept(late + Duration::from_millis(260), Some(5)));
        assert_eq!(check.found(Some(5), false), Some(Verdict::There));
    }

    #[test]
    fn movement_alone_does_not_close_a_menu_vrchat_kept_open() {
        let t = Instant::now();
        let mut check = QmCheck::default();
        for _ in 0..TRUSTED_AFTER {
            check.taken(true, t);
            check.found(Some(5), true);
        }
        check.stop();
        check.motion(t, true);
        for ms in [150, 350] {
            let at = t + Duration::from_millis(ms);
            check.motion(at, true);
            assert!(check.look_now(at));
            assert!(check.accept(at, Some(4)));
            assert_eq!(check.found(Some(4), true), None);
        }
        check.motion(t + Duration::from_secs(2), true);
        assert!(!check.look_now(t + Duration::from_secs(3)));
        check.motion(t + Duration::from_secs(4), false);
        check.motion(t + Duration::from_secs(5), true);
        for ms in [5150, 5350] {
            let at = t + Duration::from_millis(ms);
            assert!(check.look_now(at));
            assert!(check.accept(at, Some(0)));
            assert_eq!(check.found(Some(0), true), (ms == 5350).then_some(Verdict::IdleGone));
        }
    }

    #[test]
    fn menu_input_after_a_hitch_unreadable_rows_are_retried_but_never_count_as_absence() {
        let t = Instant::now();
        let mut check = QmCheck::default();
        for _ in 0..TRUSTED_AFTER {
            check.taken(true, t);
            check.found(Some(5), true);
        }
        check.stop();
        check.after_hitch(t, true);
        for ms in [350, 750] {
            let at = t + Duration::from_millis(ms);
            assert!(check.look_now(at));
            assert!(check.accept(at, None));
            assert_eq!(check.found(None, true), None);
        }
        for ms in [1400, 2050] {
            let at = t + Duration::from_millis(ms);
            assert!(check.look_now(at));
            assert!(check.accept(at, Some(0)));
            assert_eq!(check.found(Some(0), true), (ms == 2050).then_some(Verdict::IdleGone));
        }
    }

    /// Batch 1201 C (Enzo: "I've let the quick menu open for a while and suddenly the quick menu overlay disappeared"): looks asked because nothing was
    /// touched for a while decide only by looks that see VRChat's tabs at other openings; seen, nothing goes; not seen twice, the parts go; never trusted, nothing.
    #[test]
    fn idle_looks_let_the_parts_go_only_when_the_menu_is_seen_gone() {
        let t0 = Instant::now();
        let mut check = QmCheck::default();
        // Not trusted yet (no opening seen): nothing found decides nothing.
        check.idle(t0);
        assert!(check.look_now(t0));
        assert_eq!((check.found(Some(0), true), check.found(Some(0), true)), (None, None));
        // Two openings seen.
        for _ in 0..TRUSTED_AFTER {
            check.taken(true, t0);
            check.found(Some(4), true);
        }
        // Idle, and VRChat's tabs still there: nothing goes.
        check.idle(t0);
        assert_eq!((check.found(Some(5), true), check.found(Some(4), true)), (None, None));
        // Idle, out of view or half seen: nothing goes.
        check.idle(t0);
        assert_eq!((check.found(None, true), check.found(Some(2), true)), (None, None));
        // Idle, and gone in two looks in a row: the parts go.
        check.idle(t0);
        assert_eq!(check.found(Some(0), true), None);
        assert_eq!(check.found(Some(1), true), Some(Verdict::IdleGone));
    }

    /// Round 2 of batch 1130 L: once ours and VRChat's disagree (our app started while VRChat's wheel was open, a press VRChat did not see), every tap kept
    /// them opposite (the soak: 13 of 24 bursts ended out of step). Looks that found VRChat's tabs at two openings this session are believed when they find
    /// nothing after an opening: VRChat did not open it. Before they have, or on a headset where the row is never found, nothing changes.
    #[test]
    fn looks_that_see_the_menu_are_believed_when_it_never_opened() {
        let t0 = Instant::now();
        let mut check = QmCheck::default();
        let open_and_see = |check: &mut QmCheck, found: usize| {
            check.taken(true, t0);
            (check.found(Some(found), true), check.found(Some(found), true))
        };
        // Never seen at any opening yet: nothing found is not believed.
        assert_eq!(open_and_see(&mut check, 0), (None, None));
        assert_eq!(check.trusted(), 0);
        // Seen at two openings.
        open_and_see(&mut check, 4);
        open_and_see(&mut check, 3);
        assert_eq!(check.trusted(), TRUSTED_AFTER);
        // Stopping the looks (a wheel opened) keeps what was learnt.
        check.stop();
        assert_eq!(check.trusted(), TRUSTED_AFTER);
        // Now an opening where nothing is found twice: VRChat never opened it.
        assert_eq!(open_and_see(&mut check, 0), (None, Some(Verdict::NeverOpened)));
        // Half there (mid-animation) counts for neither.
        check.taken(true, t0);
        assert_eq!(check.found(Some(2), true), None);
        assert_eq!(check.found(Some(0), true), None);
        // After a press with ours closed, found there twice: VRChat's is there (as before).
        check.taken(false, t0);
        assert_eq!((check.found(Some(4), false), check.found(Some(4), false)), (None, Some(Verdict::There)));
    }

    /// Enzo: VRChat's Avatars button takes its Quick Menu away and Orbiters' parts stayed. Seen there, clicked, then not seen twice: gone.
    #[test]
    fn a_click_that_takes_the_quick_menu_away_takes_the_parts() {
        let t0 = Instant::now();
        let mut check = QmCheck::default();
        check.taken(true, t0);
        assert!(!check.look_now(t0));
        assert!(check.look_now(t0 + Duration::from_millis(500)));
        assert_eq!(check.found(Some(6), true), None, "seen there");
        check.clicked(t0 + Duration::from_secs(3));
        assert_eq!(check.found(Some(0), true), None, "one look is not enough");
        assert_eq!(check.found(Some(1), true), Some(Verdict::Gone));
    }

    /// A click on a tab, or anything that keeps it up, finds it still there: nothing goes. Neither does what could not be seen, nor a menu never seen there
    /// (another world's light, the row out of view): the parts then behave as before.
    #[test]
    fn what_keeps_it_up_or_cannot_be_seen_changes_nothing() {
        let t0 = Instant::now();
        let mut check = QmCheck::default();
        check.taken(true, t0);
        assert_eq!(check.found(Some(7), true), None);
        check.clicked(t0);
        for found in [Some(5), Some(4), None, None, Some(6)] {
            assert_eq!(check.found(found, true), None, "{found:?}");
        }
        // Half there (2 icons, mid-animation) is neither.
        assert_eq!(check.found(Some(2), true), None);
        assert_eq!(check.found(Some(0), true), None);
        assert_eq!(check.found(Some(3), true), None);
        assert_eq!(check.found(Some(0), true), None, "not two in a row");
        let mut never = QmCheck::default();
        never.taken(true, t0);
        never.clicked(t0);
        for _ in 0..4 {
            assert_eq!(never.found(Some(0), true), None, "never seen in this opening");
        }
    }

    /// A Quick Menu seen while taken as closed (the buttons out of step some other way) brings the parts back; one not seen while taken as open is believed
    /// gone only once it was seen in that opening.
    #[test]
    fn looks_after_the_menu_button_put_the_buttons_right() {
        let t0 = Instant::now();
        let mut check = QmCheck::default();
        check.taken(true, t0);
        for _ in 0..4 {
            assert_eq!(check.found(Some(0), true), None, "never seen in this opening: not believed");
        }
        let mut check = QmCheck::default();
        check.taken(false, t0);
        assert_eq!(check.found(Some(5), false), None);
        assert_eq!(check.found(Some(6), false), Some(Verdict::There));
    }

    /// Seen in the sandbox: once a Quick Menu button opened VRChat's Main Menu, the next short press of the menu button closes that Main Menu and opens nothing;
    /// the press after opens the Quick Menu, and its parts with it.
    #[test]
    fn the_press_after_the_main_menu_opens_nothing() {
        use super::super::vr::{MenuButtons, Open};
        let t0 = Instant::now();
        let mut buttons = MenuButtons::default();
        let mut at = t0;
        let mut press = |b: &mut MenuButtons| {
            b.step([false; 2], at);
            at += Duration::from_millis(50);
            b.step([true, false], at);
            at += Duration::from_millis(100);
            let open = b.step([false; 2], at);
            at += Duration::from_millis(50);
            open
        };
        assert_eq!(press(&mut buttons), Open::QuickMenu(0));
        buttons.main_menu_opened();
        assert_eq!(buttons.open(), Open::Closed);
        assert_eq!(press(&mut buttons), Open::Closed, "closes VRChat's Main Menu only");
        assert_eq!(press(&mut buttons), Open::QuickMenu(0));
        assert_eq!(buttons.last_hand(), Some(0));
        buttons.reset();
        buttons.seen_open(1);
        assert_eq!(buttons.open(), Open::QuickMenu(1));
    }

    /// Only VRChat's clicks: a press begun on Orbiters' parts was blocked from VRChat; the hand holding the menu points at nothing; a trigger held from before
    /// clicks nothing.
    #[test]
    fn only_a_click_vrchat_got_counts() {
        let mut watch = ClickWatch::default();
        assert!(!watch.step([false; 2], [false, true], [true; 2]), "held from before");
        assert!(!watch.step([false; 2], [false, false], [true; 2]), "held from before, let go");
        assert!(!watch.step([false; 2], [false, true], [true; 2]));
        assert!(watch.step([false; 2], [false, false], [true; 2]), "a click");
        assert!(!watch.step([false, true], [false, true], [true; 2]));
        assert!(!watch.step([false; 2], [false, false], [true; 2]), "begun on Orbiters' parts");
        assert!(!watch.step([false; 2], [true, false], [false, true]));
        assert!(!watch.step([false; 2], [false, false], [false, true]), "the menu's own hand");
    }

    /// The row sampled through the eye's projection lands where the eye sees the plane: a point straight ahead is the picture's middle sideways, and the tabs
    /// of a menu held before the eyes are all in view, those behind it are not.
    #[test]
    fn the_tabs_are_found_where_the_eye_sees_them() {
        let raw = [-1.376, 0.839, -1.376, 0.9];
        let eye = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.65, 0.0]);
        let p = in_eye(&eye, raw, [1620, 1800], [0.0, 1.65, -1.0]).unwrap();
        assert!((p[0] - 1620.0 * 1.376 / (1.376 + 0.839)).abs() < 0.5 && (p[1] - 1800.0 * 0.9 / (0.9 + 1.376)).abs() < 0.5, "{p:?}");
        assert!(in_eye(&eye, raw, [1620, 1800], [0.0, 1.65, 1.0]).is_none());
        let plane = Plane { frame: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.55, -0.4]), unit: 0.0009 };
        let seen = Seen::new(&eye, raw, [1620, 1800], &plane);
        let q = seen.at(30.0, -20.0).unwrap();
        let r = in_eye(&eye, raw, [1620, 1800], on_plane(&plane, 30.0, -20.0)).unwrap();
        assert!((q[0] - r[0]).abs() < 0.01 && (q[1] - r[1]).abs() < 0.01, "{q:?} {r:?}");
        assert!(seen.row_area().is_some());
        let behind = Plane { frame: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.55, 0.4]), unit: 0.0009 };
        assert!(Seen::new(&eye, raw, [1620, 1800], &behind).row_area().is_none());
        // The tabs drawn where VRChat would show them, off the plane as much as measured in the sandbox (40 units right, 12 up): back from a pixel to the plane
        // along the eye's ray, an icon's picture there.
        let [left, right, top, bottom] = super::super::camera_track::eye_sides(raw);
        let units = |x: f32, y: f32| -> [f32; 2] {
            let d = [left + x / 1620.0 * (right - left), -(top + y / 1800.0 * (bottom - top)), -1.0];
            let o = space::position(&eye);
            let n = space::axis(&plane.frame, 2);
            let t = space::dot(space::sub(space::position(&plane.frame), o), n) / space::dot(d, n);
            let h = space::sub(space::add(o, space::scale(d, t)), space::position(&plane.frame));
            [space::dot(h, space::axis(&plane.frame, 0)) / plane.unit, -space::dot(h, space::axis(&plane.frame, 1)) / plane.unit]
        };
        let tabs = |x: f32, y: f32| -> f32 {
            let [ux, uy] = units(x, y);
            for (i, ix) in QM_ICONS_X.iter().enumerate() {
                let (fx, fy) = ((ux - (ix + 40.0)) / ICON_HALF, (uy - (QM_ICONS_Y - 12.0)) / ICON_HALF);
                if fx.abs() < 1.0 && fy.abs() < 1.0 {
                    let (cx, cy) = (((fx + 1.0) / 2.0 * ICON_PATCH as f32) as usize, ((fy + 1.0) / 2.0 * ICON_PATCH as f32) as usize);
                    return super::super::detect::icon_template(i)[cy.min(ICON_PATCH - 1) * ICON_PATCH + cx.min(ICON_PATCH - 1)] as f32;
                }
            }
            40.0
        };
        // Drawn with the nearest pixel of each 24 x 24 picture, one icon loses its shape: 6 or 7 of them, where 4 say the Quick Menu is there.
        assert!(count(&seen, tabs).is_some_and(|n| n >= 6), "the tabs, off the plane: {:?}", count(&seen, tabs));
        assert_eq!(count(&seen, |_, _| 128.0), Some(0), "a blank picture");
        let noise = |x: f32, y: f32| ((x * 12.9898 + y * 78.233).sin() * 43758.547).fract().abs() * 255.0;
        assert!(count(&seen, noise).unwrap() <= GONE_AT_MOST, "noise");
    }
}
