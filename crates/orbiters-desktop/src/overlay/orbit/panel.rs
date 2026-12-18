//! Individual overlay panel state, spring animation, resting cache, bloom, and press result types.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::backend::Ctl;
#[allow(unused_imports)]
use crate::menu_host::MenuHost;
#[allow(unused_imports)]
use crate::overlay::menu_retro;
#[allow(unused_imports)]
use crate::overlay::menu_ui::View;
#[allow(unused_imports)]
use crate::overlay::Canvas;
#[allow(unused_imports)]
use crate::state::{CaptureState, Snapshot};
#[allow(unused_imports)]
use egui::{pos2, vec2, ColorImage, Pos2, TextureHandle, TextureId, TextureOptions, Vec2};
#[allow(unused_imports)]
use orbiters_core::locks::*;
#[allow(unused_imports)]
use orbiters_core::settings::MenuLook;
#[allow(unused_imports)]
use orbiters_i18n::{mark, tr, tr_ctx};
#[allow(unused_imports)]
use orbiters_n4n0_core::menu::layout;
#[allow(unused_imports)]
use orbiters_n4n0_core::menu::{Effect, Page, PlayingVolume, Target, TIMERS};
#[allow(unused_imports)]
use panels::{Action, Facts, Item, Recent, Sheet};
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use std::path::PathBuf;
#[allow(unused_imports)]
use std::time::{Duration, Instant};
#[allow(unused_imports)]
use zones::{Around, Group, Placed, Zone};

/// A part's appearing: a spring from nothing to its place, a little past it. Each turn moves the window or overlay and its alpha, no new picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Appear {
    pub(super) position: f32,
    pub(super) velocity: f32,
    /// Seconds before it starts.
    pub(super) wait: f32,
    /// What it comes out of, where it is a sheet a press opened ([`Appear::out_of`]).
    pub(super) morph: Option<Morph>,
}

/// A sheet coming out of what opened it (docs/overlay-design.md, Motion): the middle of the tile or button pressed and the sheet's own, both
/// where the parts are placed. Every part of the sheet has the same, so the sheet moves as one thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Morph {
    pub from: Pos2,
    pub to: Pos2,
}

impl Morph {
    /// The way the sheet comes: from what opened it towards its own middle. Nowhere where they are one point.
    pub fn way(&self) -> Vec2 {
        let way = self.to - self.from;
        if way.length() < 1e-3 { Vec2::ZERO } else { way.normalized() }
    }
}

/// A morph's spring: critically damped, since a sheet is read and nothing to read bounces. All but there in 170 ms, at rest within 19 frames
/// at 72 Hz (the budget is 22).
pub(super) const MORPH_SPRING: (f32, f32) = (1936.0, 88.0);
/// How small a sheet starts in a headset, about what opened it.
pub const MORPH_FROM: f32 = 0.86;
/// How long the lit tab's pill takes from one tab to another, in seconds.
pub const TAB_SLIDE: f32 = 0.18;

/// The spring's stiffness and damping: settled in about 300 ms, about 6% past its place on the way.
pub(super) const SPRING: (f32, f32) = (320.0, 24.0);
/// How far a part comes from, toward the menu's centre, in units.
pub const APPEAR_FROM: f32 = 26.0;
/// Between one part's start and the next's: the bloom goes round the wheel.
pub(super) const APPEAR_STAGGER: f32 = 0.022;

impl Appear {
    pub fn new(order: usize, live: bool) -> Self {
        if live {
            Self { position: 0.0, velocity: 0.0, wait: order as f32 * APPEAR_STAGGER, morph: None }
        } else {
            Self { position: 1.0, velocity: 0.0, wait: 0.0, morph: None }
        }
    }

    /// A sheet's part coming out of what was pressed at `from`, the sheet's middle at `to`. Never with Reduce motion: that is [`Appear::new`], not live.
    pub fn out_of(from: Pos2, to: Pos2) -> Self {
        Self { position: 0.0, velocity: 0.0, wait: 0.0, morph: Some(Morph { from, to }) }
    }

    /// While it is on its way out of what opened it: that, and its size now against its own (from [`MORPH_FROM`] to 1).
    pub fn morph(&self) -> Option<(Morph, f32)> {
        let morph = self.morph.filter(|_| !self.settled())?;
        Some((morph, MORPH_FROM + (1.0 - MORPH_FROM) * self.position.clamp(0.0, 1.0)))
    }

    pub fn step(&mut self, dt: f32) {
        let mut dt = dt.min(0.05);
        if self.wait > 0.0 {
            let used = self.wait.min(dt);
            self.wait -= used;
            dt -= used;
        }
        // Small steps: a turn can be long, and the spring must not blow up.
        while dt > 0.0 {
            let h = dt.min(0.004);
            let (stiffness, damping) = if self.morph.is_some() { MORPH_SPRING } else { SPRING };
            self.velocity += (stiffness * (1.0 - self.position) - damping * self.velocity) * h;
            self.position += self.velocity * h;
            dt -= h;
        }
    }

    pub fn settled(&self) -> bool {
        self.wait <= 0.0 && (self.position - 1.0).abs() < 0.002 && self.velocity.abs() < 0.02
    }

    /// Its place along the way: 0 far, 1 home, a little over in between.
    pub fn position(&self) -> f32 {
        if self.settled() {
            1.0
        } else {
            self.position
        }
    }

    pub fn alpha(&self) -> f32 {
        (self.position() * 1.6).clamp(0.0, 1.0)
    }
}


/// One part: where it is and its picture.
pub struct Panel {
    pub(super) token: u64,
    pub(super) pointer: Option<Pos2>,
    pub(super) displayed: Option<std::sync::Arc<Facts>>,
    pub zone: Zone,
    pub placed: Placed,
    /// Its picture's size in pixels.
    pub px: [u32; 2],
    /// Its size in the units its content is drawn in.
    pub logical: Vec2,
    pub(super) canvas: Canvas,
    /// The picture as the platform takes it: the canvas's, cut to its shape.
    pub(super) out: Vec<u8>,
    pub(super) shown_pixels: Option<page_painter::Pixels>,
    /// The rows of them that are this part's, in bytes, where the picture is the whole sheet's (a page's, in its sheet). All of them otherwise.
    pub(super) shown_rows: Option<std::ops::Range<usize>>,
    /// The number of the picture the platform was last handed for it, 0 where none or another: only what changed since is handed on.
    pub(super) holds: u64,
    /// The last picture SteamVR took, with its controls, while a newer one is handed over: put back when that one is not
    /// shown, so what is hit-tested is always what shows (verify-vr on OVL2-20).
    pub(super) acknowledged: Option<Shown>,
    /// When a picture SteamVR did not take is handed over again.
    pub(super) retry_at: Option<Instant>,
    /// Its shape as a cell of the ring, one byte a pixel, multiplied into each picture.
    pub(super) mask: Option<std::sync::Arc<Vec<u8>>>,
    pub items: Vec<Item>,
    pub hover: Option<usize>,
    pub pressed: Option<usize>,
    /// The next paint must draw.
    pub dirty: bool,
    pub appear: Appear,
    /// A shown picture: the platform has it.
    pub painted: bool,
    /// It shows now (a second ring's cell only while it is bloomed, the veil only while the mouse points here).
    pub shown: bool,
    /// Textures of pictures, by name.
    pub(super) pictures: HashMap<String, TextureHandle>,
    /// Kept from an earlier opening ([`Panels::rest`]) and not yet painted in this one: its first picture is handed over whole, as a new part's is, whatever of it changed.
    pub(super) again: bool,
}

impl Panel {
    /// How many pixels a part placed at `placed` has, and its size in the units its content is drawn in.
    pub(super) fn size_of(placed: &Placed, sharp: f32) -> ([u32; 2], Vec2) {
        let size = placed.rect.size() * sharp;
        let px = [size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32];
        let logical = if placed.zone == Zone::Takeover { vec2(layout::WIDTH as f32, layout::HEIGHT as f32) } else { placed.logical() };
        (px, logical)
    }

    /// Whether this part, made for an earlier opening, is the one `placed` asks for: the same part, of as many pixels, drawn in the same units.
    pub(super) fn fits(&self, placed: &Placed, sharp: f32) -> bool {
        self.zone == placed.zone && (self.px, self.logical) == Self::size_of(placed, sharp)
    }

    /// For an opening after the one it was made for: all that a new part is to a person and to a pointer (nothing on it yet, nothing pointed at or pressed, no picture shown,
    /// coming in from the start), and its interface with its fonts and textures, its buffers and its shape as they were. What it paints first is handed over whole.
    pub(super) fn wake(&mut self, placed: Placed, order: usize, live: bool, renew_shared: Option<Option<crate::overlay::SharedCtx>>) {
        if let Some(shared) = renew_shared {
            self.renew_with(shared);
        }
        self.token = Canvas::next_id();
        self.pointer = None;
        self.placed = placed;
        self.items = Vec::new();
        self.hover = None;
        self.pressed = None;
        self.dirty = true;
        self.appear = Appear::new(order, live);
        self.painted = false;
        self.shown = placed.zone.group().is_none() && placed.zone != Zone::WheelVeil;
        self.again = true;
    }

    /// Its interface made anew, as a new part's: its fonts' atlas from nothing, so that its text is drawn from the same places in it as a new part's, to the last level of
    /// grey. Its textures were the old interface's.
    pub(super) fn renew(&mut self) {
        self.renew_with(None);
    }

    pub(super) fn renew_with(&mut self, shared: Option<crate::overlay::SharedCtx>) {
        self.token = Canvas::next_id();
        self.canvas.renew_with(shared);
        self.pictures.clear();
    }

    /// Accounted pixel storage, in bytes: its two pictures, shape and owned font atlas copies. This estimate excludes egui bookkeeping and non-font textures; it is not process memory.
    pub(super) fn bytes(&self) -> usize {
        self.px[0] as usize * self.px[1] as usize * 8 + self.mask.as_ref().map_or(0, |m| m.len()) + self.canvas.own_atlas_bytes()
    }

    /// `sharp` pixels of picture a pixel of the placed rectangle (1 on the desktop; more in the headset, whose overlays are looked at closely).
    pub(super) fn new(placed: Placed, sharp: f32, order: usize, live: bool) -> Self {
        Self::new_with_shared(placed, sharp, order, live, None)
    }

    pub(super) fn new_with_shared(placed: Placed, sharp: f32, order: usize, live: bool, shared: Option<crate::overlay::SharedCtx>) -> Self {
        let (px, logical) = Self::size_of(&placed, sharp);
        let zoom = px[0] as f32 / logical.x;
        let mask = None; // The raster owner builds a ring mask on its first paint.
        let shown = placed.zone.group().is_none() && placed.zone != Zone::WheelVeil;
        let canvas = match shared {
            Some(s) => Canvas::with_shared(s, px[0], px[1], zoom).in_orbit_look(),
            None => Canvas::zoomed(px[0], px[1], zoom).in_orbit_look(),
        };
        Self {
            token: Canvas::next_id(), pointer: None, displayed: None,
            zone: placed.zone,
            placed,
            px,
            logical,
            canvas,
            out: Vec::new(), shown_pixels: None, shown_rows: None, holds: 0, acknowledged: None, retry_at: None,
            mask,
            items: Vec::new(),
            hover: None,
            pressed: None,
            dirty: true,
            appear: Appear::new(order, live),
            painted: false,
            shown,
            pictures: HashMap::new(),
            again: false,
        }
    }

    /// The picture (RGBA, premultiplied), as painted last.
    pub fn pixels(&self) -> &[u8] {
        self.shown_pixels.as_ref().map_or(self.out.as_slice(), |p| self.shown_rows.clone().and_then(|rows| p.get(rows)).unwrap_or(p))
    }

    /// Takes what the canvas painted: the changed part, cut to the panel's shape. Returns it (x0, y0, x1, y1). A part kept from an earlier opening takes all of it the first
    /// time, changed or not: what it hands over is then made from what was just painted and from the look as it is now, and owes nothing to the opening before.
    pub(super) fn take_picture(&mut self) -> Option<[u32; 4]> {
        let phase = Instant::now();
        if self.mask.is_none() { self.mask = self.zone.ring().map(|ring| std::sync::Arc::new(panels::cell_mask(ring, self.px, self.px[0] as f32 / self.logical.x))); }
        let [w, h] = self.px;
        let was_again = std::mem::take(&mut self.again);
        let changed = if was_again { Some([0, 0, w, h]) } else { self.canvas.damage() };
        let Some(changed) = changed else {
            panels::forget_pictures();
            return None;
        };
        let pixels = self.canvas.pixels();
        self.shown_pixels = None;
        let expected_len = w as usize * h as usize * 4;
        if !was_again && self.painted && self.mask.is_none() && !panels::style_has_finish() && self.out.len() == expected_len {
            let mut any_diff = false;
            for y in changed[1]..changed[3].min(h) {
                let (a, b) = ((y * w + changed[0]) as usize * 4, (y * w + changed[2].min(w)) as usize * 4);
                if self.out[a..b] != pixels[a..b] {
                    self.out[a..b].copy_from_slice(&pixels[a..b]);
                    any_diff = true;
                }
            }
            if !any_diff {
                panels::forget_pictures();
                return None;
            }
            panels::forget_pictures();
            crate::overlay::record_phase(3, phase.elapsed());
            return Some(changed);
        }
        self.out.resize(expected_len, 0);
        for y in changed[1]..changed[3].min(h) {
            let (a, b) = ((y * w + changed[0]) as usize * 4, (y * w + changed[2].min(w)) as usize * 4);
            self.out[a..b].copy_from_slice(&pixels[a..b]);
        }
        let zoom = self.px[0] as f32 / self.logical.x;
        panels::finish_picture(&mut self.out, pixels, self.px, zoom, changed);
        if let Some(mask) = &self.mask {
            panels::apply_mask(&mut self.out, mask, self.px, changed);
        }
        crate::overlay::record_phase(3, phase.elapsed());
        Some(changed)
    }

    /// How far from its place it is now, in units along the way out from the menu's centre: its spring coming, and the pointer's pop.
    pub fn outward(&self) -> f32 {
        -(1.0 - self.appear.position()) * APPEAR_FROM
    }

    /// `uv` over the panel (0 to 1 from its top left) in the units its content is drawn in.
    pub fn to_logical(&self, uv: [f32; 2]) -> Pos2 {
        pos2(uv[0] * self.logical.x, uv[1] * self.logical.y)
    }
}

/// A part of a menu that closed, kept for the next opening with all that made it slow to make: its interface with its fonts' atlas, its buffers, its shape, and what it painted
/// last, so that a part which says the same again paints nothing. Every opening made each part from nothing (the architecture review's DRT-23).
pub(super) struct Rested {
    pub(super) panel: Panel,
    pub(super) since: Instant,
}

/// How long a part of a menu that closed is kept, with Optimized: released right away so idle RAM drops immediately.
pub(super) const RESTS_FOR_OPT: Duration = Duration::ZERO;
/// How long a part of a menu that closed is kept, with Normal: past this, the memory goes back and the next opening makes its parts as a first one does.
pub(super) const RESTS_FOR: Duration = Duration::from_secs(20);
/// The same with Best look, which spends memory on looks.
pub(super) const RESTS_FOR_BEST: Duration = Duration::from_secs(60);

/// [`RESTS_FOR_OPT`], [`RESTS_FOR`], or [`RESTS_FOR_BEST`], or for the ram study alone (`--features ram-study`) what `ORBITERS_STUDY_RESTS_FOR_S` says, to measure other keep-times.
pub(super) fn rests_for() -> Duration {
    #[cfg(feature = "ram-study")]
    if let Some(s) = std::env::var("ORBITERS_STUDY_RESTS_FOR_S").ok().and_then(|v| v.parse::<f64>().ok()) {
        return Duration::from_secs_f64(s.max(0.0));
    }
    if ground::optimized() {
        RESTS_FOR_OPT
    } else if ground::best() {
        RESTS_FOR_BEST
    } else {
        RESTS_FOR
    }
}
/// What an Invite me's answer said stays on its button this long after it came (A04: from the answer, not the press).
pub(super) const INVITE_SAID_FOR: Duration = Duration::from_secs(12);
/// How much the pictures of pages lately seen may hold together, in bytes, kept for Back and for a tab pressed again to show at once: about nine pages in a headset, each one
/// picture of 5 MB. One further back is painted again, a frame or two later (the owner's answer, review 1124).
pub(super) const PAGES_HOLD: usize = 48 << 20;
/// Optimized mode page cache budget: keeps only the active page (4 MB, 12× smaller than Normal).
pub(super) const PAGES_HOLD_OPT: usize = 4 << 20;
/// How much the parts kept may hold together, in bytes ([`Panel::bytes`]): past it the ones kept longest go first.
pub(super) const RESTS_HOLD: usize = 32 << 20;
/// Optimized mode rested-parts budget: closed menus drop their panel buffers immediately.
pub(super) const RESTS_HOLD_OPT: usize = 0;

pub(super) fn pages_hold() -> usize {
    if ground::optimized() { PAGES_HOLD_OPT } else { PAGES_HOLD }
}

pub(super) fn rests_hold() -> usize {
    if ground::optimized() { RESTS_HOLD_OPT } else { RESTS_HOLD }
}

/// How often a colour held on the bar shows: every part is painted for it.
pub(super) const HUE_EVERY: Duration = Duration::from_millis(60);
/// How often a held volume level is set while it moves (each setting is a call into every audio session of the app).
pub(super) const VOLUME_EVERY: Duration = Duration::from_millis(100);

/// How long a second ring stays open after the pointer left it and its cell: a hand crossing the gap must not close it.
pub const BLOOM_GRACE: Duration = Duration::from_millis(350);

/// Which second ring is open: the pointer on a cell that blooms opens it at once; it stays while the pointer is on it or its cell, and a moment after.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bloom {
    pub(super) open: Option<Group>,
    pub(super) left: Option<Instant>,
}

impl Bloom {
    pub fn open(&self) -> Option<Group> {
        self.open
    }

    /// The pointer is on `on` now.
    pub fn step(&mut self, on: Option<Zone>, now: Instant) -> Option<Group> {
        let wanted = on.and_then(|z| z.blooms().or(z.group()));
        if let Some(group) = wanted {
            self.open = Some(group);
            self.left = None;
        } else if self.open.is_some() {
            match self.left {
                Some(at) if now.duration_since(at) >= BLOOM_GRACE => {
                    self.open = None;
                    self.left = None;
                }
                None => self.left = Some(now),
                _ => {}
            }
        }
        self.open
    }
}

/// What a screen of the sheet had when it was left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Kept {
    pub(super) scroll: f32,
    pub(super) opened: Option<usize>,
}

/// What a press asks of the platform beyond the service.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pressed {
    /// A press happened (the click's sound).
    pub clicked: bool,
    /// The parts go for this opening.
    pub hide: bool,
    /// In VR: the 3D worlds panel, which lives with N4N0's menu there.
    pub worlds: bool,
}
