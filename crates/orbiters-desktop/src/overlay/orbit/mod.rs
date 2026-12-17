//! The Orbiters menu around VRChat's own menus: a second ring around the Action Menu's wheel and one wing docked to the Quick Menu, showing as they open and gone as they close, so that
//! world search, YouTube, previous instances, what plays and 3D pictures are right where the person already is (docs/orbit-overlays.md).
//!
//! The same parts are drawn for both modes: a borderless topmost window each in desktop mode ([`desktop`]), a SteamVR overlay each in VR ([`vr`]). What is common is here: [`Panels`] paints
//! them and does what they are pressed for; [`zones`] says where they go, [`panels`] what they hold, [`detect`] how a menu is known to be open on the desktop, [`block`] how the trigger
//! is taken from VRChat in VR.
//!
//! **Nothing here touches the game**: no injection, no reading of its memory, ordinary windows and overlays, its own window's picture through Windows Graphics Capture only while a menu is
//! showing or a key has just asked for one. Closed, nothing is painted, and no window or overlay shows.

pub mod block;
pub mod camera_frames;
pub mod camera_share;
pub mod camera_reckon;
pub mod camera_reposition;
pub mod camera_session;
pub mod camera_track;
pub mod camera_web;
pub mod vrchat_grip;
pub mod detect;
pub mod faces;
pub mod ground;
#[cfg(any(windows, target_os = "macos"))]
pub(crate) mod desk_shared;
#[cfg(windows)]
pub(crate) mod dcomp;
#[cfg(windows)]
pub mod desktop;
#[cfg(target_os = "macos")]
pub mod desktop_mac;
#[cfg(windows)]
pub(crate) mod gpu_sheet;
#[cfg(windows)]
mod gpu_sheet_dxbc;
#[cfg(windows)]
pub(crate) mod desk_mouse;
#[cfg(windows)]
pub mod desk_translate;
#[cfg(windows)]
pub mod desk_notice;
pub mod desk_stop;
#[cfg(windows)]
mod desk_dev_press;
#[cfg(windows)]
pub mod paint_bench;
// The scroll bench is a developer's tool: built with `--features scroll-bench` (and in tests), never in the app people get.
#[cfg(all(windows, any(test, feature = "scroll-bench")))]
pub mod scroll_bench;
// Overlay RAM attribution harness (batch 1213): built only with `--features ram-study`, never in the app people get. It drives the shipped code; it
// switches nothing in it.
#[cfg(all(windows, feature = "ram-study"))]
pub mod ram_study;
pub mod pacing;
pub mod panels;
pub mod pose_timer;
pub mod qm_buttons;
mod page_painter;
pub mod retro;
pub mod sheet_view;
mod clip;
pub mod standalone;
pub mod vr;
pub mod zones;

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::menu_ui::{self, Skin, View};
use super::menu_retro;
use super::elastic::{self, Dropped, Moved, Scroller, Span, Surface, Took};
use super::list_scroll::{self, step as scroll_step};
pub use super::elastic::Scrolled;
use super::worlds::Worlds;
use super::Canvas;
use crate::backend::Ctl;
use crate::ipc::N4n0Command;
use crate::menu_host::MenuHost;
use crate::state::{CaptureState, Snapshot};
use egui::{pos2, vec2, ColorImage, Pos2, TextureHandle, TextureId, TextureOptions, Vec2};
use orbiters_core::settings::MenuLook;
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_n4n0_core::menu::layout;
use orbiters_n4n0_core::menu::{Effect, Page, PlayingVolume, Target, TIMERS};
use panels::{Action, Facts, Item, Recent, Sheet};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use zones::{Around, Group, Placed, Zone};

/// What the Free space chip's amount is counted from ([`Panels::free_space_clean_key`]).
type FreeSpaceKey = (crate::parts::quick_clean::State, bool, u64, usize, Vec<u64>, bool);

fn free_space_key(status: &crate::parts::quick_clean::Status, kept: usize) -> FreeSpaceKey {
    (status.state, status.cleaned, status.cache_plan, kept, status.rows.iter().map(|r| r.bytes).collect(), status.vrchat_running)
}

/// How long a tile pressed once waits for the second press that confirms it (Clean VRChat cache, Quit everything).
pub(crate) const ARM_FOR: Duration = Duration::from_secs(6);
/// How many screens the way back keeps: older ones go first.
const TRAIL_MOST: usize = 64;
/// A second press of Fast walk's tile this soon after one is the same press counted twice, never a change of mind.
const FAST_WALK_AGAIN: Duration = Duration::from_millis(600);

/// Fixed navigation belongs to the displayed row, not every unrelated field in the menu.
/// Indexed actions retain whole-menu validation so replacement data cannot inherit a press.
fn menu_press_compatible(shown: &orbiters_n4n0_core::menu::Menu, live: &orbiters_n4n0_core::menu::Menu, element: usize) -> bool {
    let page = layout::shown(shown);
    let Some(row) = page.elements.get(element) else { return false; };
    if matches!(row.target, Target::Key(_) | Target::Space | Target::Backspace) {
        return shown.page == live.page && shown.layout == live.layout && shown.typing == live.typing && shown.friend_field() == live.friend_field()
            && shown.subject == live.subject && shown.feedback.subjects.get(shown.subject) == live.feedback.subjects.get(live.subject)
            && shown.sharing == live.sharing;
    }
    if !matches!(row.target, Target::Close | Target::Back | Target::YouTube | Target::Call | Target::Photo | Target::Music
        | Target::Light | Target::States | Target::Tracking | Target::Suggest | Target::More | Target::Instances | Target::History | Target::Microphones) {
        return shown == live;
    }
    if shown.page != live.page || shown.open != live.open || !live.open || shown.pages != live.pages
        || shown.back_on_the_sheet != live.back_on_the_sheet { return false; }
    // Back has a contextual destination on the keyboard and sharing pages.
    if row.target == Target::Back && ((shown.page == Page::Type && shown.typing != live.typing)
        || (matches!(shown.page, Page::ShareTo | Page::Explicit) && shown.share_from != live.share_from)) { return false; }
    let current = layout::shown(live);
    current.elements.get(element) == Some(row) && layout::state(shown, row).pointable()
        && layout::state(shown, row) == layout::state(live, row)
}

/// Whether a press acts when let go rather than when pressed: the share buttons and the friends' chooser (REQUEST13),
/// so that a part going away under a held trigger cancels it.
fn commits_on_release(action: Action) -> bool {
    matches!(
        action,
        Action::ShareTo(_) | Action::SharePublic(_) | Action::ShareConfirm(_) | Action::ShareCancelConfirm | Action::ShareDismiss(_) | Action::ShareWaitCancel(..)
            | Action::ShareHere(_) | Action::ShareHereYes(_) | Action::ShareHereNo | Action::ShareHereClose(_)
            | Action::ChooserPerson(_) | Action::ChooserPage(_) | Action::ChooserSend(_) | Action::ChooserClose | Action::ChooserRetry
            | Action::CameraLinkOpen(_)
    )
}

/// A press's name for the usage statistics: the action's own (`Capture(3)` is `Capture`, `Page(Key('a'))` is `Page.Key`).
fn usage_name(action: &Action) -> String {
    crate::usage::stable_name(&format!("{action:?}"))
}

// (Below the overlay since batch 1214, for the recorder's start: `layers`.)
pub use crate::panels_wanted::{desk_translate_reads, desktop_badge_wanted, wanted_on_desktop};

/// Whether the desktop's panels answer the service's request for N4N0's menu (All tools beside VRChat's menu, [`Panels::serve_menu`]): in
/// VRChat's desktop mode; in VR the SteamVR overlay's menu does ([`super::menu::serves_menu_request`]).
pub fn desktop_serves_menu_request(snap: &Snapshot) -> bool {
    snap.n4n0.desktop_mode
}

/// A part's appearing: a spring from nothing to its place, a little past it. Each turn moves the window or overlay and its alpha, no new picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Appear {
    position: f32,
    velocity: f32,
    /// Seconds before it starts.
    wait: f32,
    /// What it comes out of, where it is a sheet a press opened ([`Appear::out_of`]).
    morph: Option<Morph>,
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
const MORPH_SPRING: (f32, f32) = (1936.0, 88.0);
/// How small a sheet starts in a headset, about what opened it.
pub const MORPH_FROM: f32 = 0.86;
/// How long the lit tab's pill takes from one tab to another, in seconds.
pub const TAB_SLIDE: f32 = 0.18;

/// The spring's stiffness and damping: settled in about 300 ms, about 6% past its place on the way.
const SPRING: (f32, f32) = (320.0, 24.0);
/// How far a part comes from, toward the menu's centre, in units.
pub const APPEAR_FROM: f32 = 26.0;
/// Between one part's start and the next's: the bloom goes round the wheel.
const APPEAR_STAGGER: f32 = 0.022;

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
    token: u64,
    pointer: Option<Pos2>,
    displayed: Option<Facts>,
    pub zone: Zone,
    pub placed: Placed,
    /// Its picture's size in pixels.
    pub px: [u32; 2],
    /// Its size in the units its content is drawn in.
    pub logical: Vec2,
    canvas: Canvas,
    /// The picture as the platform takes it: the canvas's, cut to its shape.
    out: Vec<u8>,
    shown_pixels: Option<page_painter::Pixels>,
    /// The rows of them that are this part's, in bytes, where the picture is the whole sheet's (a page's, in its sheet). All of them otherwise.
    shown_rows: Option<std::ops::Range<usize>>,
    /// The number of the picture the platform was last handed for it, 0 where none or another: only what changed since is handed on.
    holds: u64,
    /// The last picture SteamVR took, with its controls, while a newer one is handed over: put back when that one is not
    /// shown, so what is hit-tested is always what shows (verify-vr on OVL2-20).
    acknowledged: Option<Shown>,
    /// When a picture SteamVR did not take is handed over again.
    retry_at: Option<Instant>,
    /// Its shape as a cell of the ring, one byte a pixel, multiplied into each picture.
    mask: Option<std::sync::Arc<Vec<u8>>>,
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
    pictures: HashMap<String, TextureHandle>,
    /// Kept from an earlier opening ([`Panels::rest`]) and not yet painted in this one: its first picture is handed over whole, as a new part's is, whatever of it changed.
    again: bool,
}

impl Panel {
    /// How many pixels a part placed at `placed` has, and its size in the units its content is drawn in.
    fn size_of(placed: &Placed, sharp: f32) -> ([u32; 2], Vec2) {
        let size = placed.rect.size() * sharp;
        let px = [size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32];
        let logical = if placed.zone == Zone::Takeover { vec2(layout::WIDTH as f32, layout::HEIGHT as f32) } else { placed.logical() };
        (px, logical)
    }

    /// Whether this part, made for an earlier opening, is the one `placed` asks for: the same part, of as many pixels, drawn in the same units.
    fn fits(&self, placed: &Placed, sharp: f32) -> bool {
        self.zone == placed.zone && (self.px, self.logical) == Self::size_of(placed, sharp)
    }

    /// For an opening after the one it was made for: all that a new part is to a person and to a pointer (nothing on it yet, nothing pointed at or pressed, no picture shown,
    /// coming in from the start), and its interface with its fonts and textures, its buffers and its shape as they were. What it paints first is handed over whole.
    fn wake(&mut self, placed: Placed, order: usize, live: bool, renew_shared: Option<Option<super::SharedCtx>>) {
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
    fn renew(&mut self) {
        self.renew_with(None);
    }

    fn renew_with(&mut self, shared: Option<super::SharedCtx>) {
        self.token = Canvas::next_id();
        self.canvas.renew_with(shared);
        self.pictures.clear();
    }

    /// Accounted pixel storage, in bytes: its two pictures, shape and owned font atlas copies. This estimate excludes egui bookkeeping and non-font textures; it is not process memory.
    fn bytes(&self) -> usize {
        self.px[0] as usize * self.px[1] as usize * 8 + self.mask.as_ref().map_or(0, |m| m.len()) + self.canvas.own_atlas_bytes()
    }

    /// `sharp` pixels of picture a pixel of the placed rectangle (1 on the desktop; more in the headset, whose overlays are looked at closely).
    fn new(placed: Placed, sharp: f32, order: usize, live: bool) -> Self {
        Self::new_with_shared(placed, sharp, order, live, None)
    }

    fn new_with_shared(placed: Placed, sharp: f32, order: usize, live: bool, shared: Option<super::SharedCtx>) -> Self {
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
    fn take_picture(&mut self) -> Option<[u32; 4]> {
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
            super::record_phase(3, phase.elapsed());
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
        super::record_phase(3, phase.elapsed());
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
struct Rested {
    panel: Panel,
    since: Instant,
}

/// How long a part of a menu that closed is kept, with Optimized: past this, the memory goes back and the next opening makes its parts as a first one does.
const RESTS_FOR: Duration = Duration::from_secs(20);
/// The same with Best look, which spends memory on looks.
const RESTS_FOR_BEST: Duration = Duration::from_secs(60);

/// [`RESTS_FOR`] or [`RESTS_FOR_BEST`], or for the ram study alone (`--features ram-study`) what `ORBITERS_STUDY_RESTS_FOR_S` says, to measure other keep-times.
fn rests_for() -> Duration {
    #[cfg(feature = "ram-study")]
    if let Some(s) = std::env::var("ORBITERS_STUDY_RESTS_FOR_S").ok().and_then(|v| v.parse::<f64>().ok()) {
        return Duration::from_secs_f64(s.max(0.0));
    }
    if ground::best() { RESTS_FOR_BEST } else { RESTS_FOR }
}
/// What an Invite me's answer said stays on its button this long after it came (A04: from the answer, not the press).
const INVITE_SAID_FOR: Duration = Duration::from_secs(12);
/// How much the pictures of pages lately seen may hold together, in bytes, kept for Back and for a tab pressed again to show at once: about nine pages in a headset, each one
/// picture of 5 MB. One further back is painted again, a frame or two later (the owner's answer, review 1124).
const PAGES_HOLD: usize = 48 << 20;
/// How much the parts kept may hold together, in bytes ([`Panel::bytes`]): past it the ones kept longest go first.
const RESTS_HOLD: usize = 32 << 20;

/// How often a colour held on the bar shows: every part is painted for it.
const HUE_EVERY: Duration = Duration::from_millis(60);
/// How often a held volume level is set while it moves (each setting is a call into every audio session of the app).
const VOLUME_EVERY: Duration = Duration::from_millis(100);

/// How long a second ring stays open after the pointer left it and its cell: a hand crossing the gap must not close it.
pub const BLOOM_GRACE: Duration = Duration::from_millis(350);

/// Which second ring is open: the pointer on a cell that blooms opens it at once; it stays while the pointer is on it or its cell, and a moment after.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bloom {
    open: Option<Group>,
    left: Option<Instant>,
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
struct Kept {
    scroll: f32,
    opened: Option<usize>,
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

/// Every capture, the newest first, listed off the folder on a thread of its own as listing takes a moment, once for each change of the library. Their pictures come one by one as the gallery
/// reaches them, and go again once it is far past them: it can hold any number of captures.
#[derive(Default)]
struct Recents {
    /// All there is, newest first.
    loaded: Vec<LoadedRecent>,
    /// What the gallery shows of it, in its filter, and that as tiles.
    shown_index: Vec<usize>,
    shown: panels::Gallery,
    arranged: Option<(panels::GalleryFilter, orbiters_core::settings::GalleryLayout, orbiters_i18n::Language, Option<String>, Option<crate::controller::invite_picture::PickRule>)>,
    /// The set open of one place's captures: one tile stood for them in the gallery. This is its place's name, for its heading, as the list has it now; what is in it is
    /// `set_members`.
    set: Option<String>,
    /// What that tile stood for, and nothing else of that place: a tile of "4 photos" opened to 6, the others taken another day (round 17's pre-check). By where each lies on
    /// the disk, which is its own; its place's name is not (the visit history learns it later, VRChat renames a world), and a set matched by it emptied when the list was read again.
    set_members: Vec<PathBuf>,
    seen: Option<(u64, u64)>,
    /// The folders the list is of (the sessions', the pictures', the videos').
    listed_for: Option<(PathBuf, Vec<PathBuf>, Option<PathBuf>)>,
    /// When it was last listed, and how long that listing took: a first scan of the pictures says it found more all the time.
    listed: Option<Instant>,
    took: Duration,
    rx: Option<mpsc::Receiver<Vec<LoadedRecent>>>,
    /// How long the listing under way took, once it is done.
    took_rx: Option<std::sync::Arc<std::sync::Mutex<Option<Duration>>>>,
    /// Those whose picture was asked for.
    asked: Vec<usize>,
    /// What reads pictures: what to read, newest last, and what it read.
    reader: Option<(PicturesAsked, mpsc::Receiver<(crate::worlds::Picture, Option<ColorImage>)>)>,
    /// The picture shown large, as it is asked for, and it when it came.
    big: Option<(crate::worlds::Picture, Option<std::sync::Arc<ColorImage>>)>,
    /// What lists them instead of [`list_pictures`]: the headless bench's own pictures ([`paint_bench`]), so that what it measures and compares is not this computer's library.
    lister: Option<fn(&std::path::Path, &[PathBuf]) -> Vec<LoadedRecent>>,
}

type PicturesAsked = std::sync::Arc<(std::sync::Mutex<Vec<crate::worlds::Picture>>, std::sync::Condvar)>;

/// How many threads read pictures. Reading VRChat's for the first time means decoding their PNGs.
const PICTURE_READERS: usize = 2;
/// How wide a picture is read to show large: what the app's own window reads.
const LARGE_PICTURE: u32 = 2048;
/// How soon the list is read again while there is news of it: at once, but never more than a quarter of the time when a listing takes long (batch
/// 1213: five seconds, and a picture just taken waited for them). A first scan of the pictures says it found more all the time.
const LIST_AGAIN: Duration = Duration::from_millis(400);

/// How long the folders stay quiet after the system told of a change before they are looked at: a picture is written in several steps, a video is
/// finished at once ([`orbiters_video::is_finished_video`] keeps one being written out).
const MEDIA_QUIET: Duration = Duration::from_millis(250);
/// How often the folders are looked at while the gallery shows where the system tells nothing of them (a Mac).
const MEDIA_POLL: Duration = Duration::from_secs(if cfg!(target_os = "macos") { 1 } else { 4 });

/// What tells the gallery that a picture or video was taken (batch 1213, the owner: "when taking 3D pics, pictures and videos, they immediately appear in
/// the Pictures page"). The captures of N4N0 say it themselves (the library's version); VRChat's pictures and the videos only the folders do: the system's
/// notices of them ([`crate::worlds::watch_media`]), or a look every few seconds where it gives none.
#[derive(Default)]
struct MediaNews {
    /// The notices so far; none before the first look at them (those before it are of before the page was made: it lists anyway).
    seen: Option<u64>,
    /// The last notice not yet acted on.
    pending: Option<Instant>,
    polled: Option<Instant>,
}

impl MediaNews {
    /// Whether to look at the folders now, from the notices so far (`None`: the system gives none): once their changes have gone quiet, while the
    /// gallery shows (out of it, the news waits for it).
    fn due(&mut self, notices: Option<u64>, in_gallery: bool, now: Instant) -> bool {
        match notices {
            Some(n) if self.seen.is_none() => self.seen = Some(n),
            Some(n) if self.seen != Some(n) => {
                self.seen = Some(n);
                self.pending = Some(now);
            }
            Some(_) => {}
            None if in_gallery && self.polled.is_none_or(|t| now.duration_since(t) >= MEDIA_POLL) => {
                self.polled = Some(now);
                self.pending = Some(now.checked_sub(MEDIA_QUIET).unwrap_or(now));
            }
            None => {}
        }
        #[cfg(target_os = "macos")]
        if in_gallery && notices.is_some() && now.duration_since(*self.polled.get_or_insert(now)) >= Duration::from_secs(10) {
            self.polled = Some(now);
            self.pending = Some(now.checked_sub(MEDIA_QUIET).unwrap_or(now));
        }
        in_gallery && self.pending.is_some_and(|t| now.duration_since(t) >= MEDIA_QUIET)
    }

    /// The folders were looked at.
    fn looked(&mut self) {
        self.pending = None;
    }
}

/// The videos N4N0 recorded in `dir` (batch 1213), newest first, as the gallery lists them: each with its thumbnail (made for the newest few that have none).
fn list_videos(dir: &std::path::Path) -> Vec<LoadedRecent> {
    if !orbiters_video::can_play() {
        return Vec::new();
    }
    let mut videos = crate::controller::video_rec::scan_videos(dir);
    videos.sort_by_key(|v| std::cmp::Reverse(v.taken));
    videos.into_iter().enumerate().map(|(i, v)| {
        let thumbnail = v.thumbnail.clone().filter(|t| t.is_file()).or_else(|| (i < 8).then(|| crate::controller::video_rec::ensure_thumbnail(&v.path)).flatten());
        video_recent(&v, thumbnail)
    }).collect()
}

/// A video as a tile of the gallery: its picture its thumbnail (none: its place's), its file its key.
fn video_recent(v: &crate::controller::video_rec::VideoMeta, thumbnail: Option<PathBuf>) -> LoadedRecent {
    use crate::worlds::Picture;
    let picture = thumbnail.unwrap_or_default();
    let size = std::fs::metadata(&picture).map_or(0, |m| m.len());
    LoadedRecent {
        key: v.path.clone(),
        world_id: v.world_id.clone(),
        // As Photos & captures names it.
        title: if v.world_name.trim().is_empty() { v.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() } else { v.world_name.clone() },
        image: None,
        asked: false,
        has_view: false,
        session: false,
        picture: false,
        video: Some(v.duration_s),
        taken: v.taken,
        modified: v.taken,
        source: Picture::Shot { path: picture, size, width: crate::worlds::THUMB_WIDTH },
        aspect: if v.width > 0 && v.height > 0 { v.width as f32 / v.height as f32 } else { 16.0 / 9.0 },
        at: None,
    }
}

const ALL_TOOLS_CHOOSES_FROM: usize = 16;

/// How bright a picture is, 0 to 1, by a sample of it.
/// A dark picture brought up to be told apart at a tile's size: a lift of its tones by how dark it is, the dark ones most. Bright ones as they are.
fn lifted(mut image: ColorImage) -> ColorImage {
    let (mut sum, mut n) = (0.0f32, 0u32);
    for pixel in image.pixels.iter().step_by(61) {
        sum += 0.2126 * pixel.r() as f32 + 0.7152 * pixel.g() as f32 + 0.0722 * pixel.b() as f32;
        n += 1;
    }
    let mean = sum / n.max(1) as f32 / 255.0;
    if mean >= 0.32 {
        return image;
    }
    // A gamma that brings the mean towards a third of full.
    let gamma = ((0.34f32).ln() / mean.max(0.02).ln()).clamp(0.45, 1.0);
    let table: Vec<u8> = (0..256).map(|v| ((v as f32 / 255.0).powf(gamma) * 255.0).round() as u8).collect();
    for pixel in image.pixels.iter_mut() {
        let [r, g, b, a] = pixel.to_array();
        *pixel = egui::Color32::from_rgba_premultiplied(table[r as usize], table[g as usize], table[b as usize], a);
    }
    image
}

/// How well a picture shows a place, 0 to 1: lit enough to be seen, and not one loud colour. The brightest alone chose a capture all orange, which read as a glitch.
fn shows_well(image: &ColorImage) -> f32 {
    let (mut light, mut colour, mut n) = (0.0f32, 0.0f32, 0u32);
    for pixel in image.pixels.iter().step_by(97) {
        let (r, g, b) = (pixel.r() as f32 / 255.0, pixel.g() as f32 / 255.0, pixel.b() as f32 / 255.0);
        light += 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let (high, low) = (r.max(g).max(b), r.min(g).min(b));
        colour += if high > 0.02 { (high - low) / high } else { 0.0 };
        n += 1;
    }
    let n = n.max(1) as f32;
    let (light, colour) = (light / n, colour / n);
    (1.0 - (light - 0.42).abs() * 1.8 - (colour - 0.45).max(0.0) * 1.6).max(0.0)
}

struct LoadedRecent {
    /// Its session's folder, or its file.
    key: PathBuf,
    /// Its world's id: its world's own picture stands in for a recording that kept no picture of its own.
    world_id: String,
    title: String,
    /// The one copy of its pixels: the page's texture, and what paints it, share it.
    image: Option<std::sync::Arc<ColorImage>>,
    asked: bool,
    has_view: bool,
    /// A capture, and of those a 3D picture, not one of VRChat's pictures.
    session: bool,
    picture: bool,
    /// A video N4N0 recorded (batch 1213), how long it lasts in seconds: its file is `key`, its picture its thumbnail.
    video: Option<f64>,
    taken: u64,
    modified: u64,
    source: crate::worlds::Picture,
    aspect: f32,
    /// Its place among the tiles; none when its filter hides it.
    at: Option<usize>,
}

impl LoadedRecent {
    fn kind(&self) -> panels::RecentKind {
        if self.video.is_some() {
            return panels::RecentKind::Video;
        }
        match (self.session, self.has_view) {
            (true, true) => panels::RecentKind::Capture,
            (true, false) => panels::RecentKind::NoView,
            (false, _) => panels::RecentKind::Picture,
        }
    }
}

/// All the pictures and captures on this computer, as the app's Photos & captures lists them, newest first.
fn list_pictures(sessions: &std::path::Path, folders: &[PathBuf]) -> Vec<LoadedRecent> {
    use crate::worlds::Picture;
    let mut list = Vec::new();
    for world in crate::worlds::load_gallery(sessions, folders) {
        // Kept as the English key, and put in the language where it is drawn (`shown_title`): the list is made once.
        let title = if world.name.is_empty() { mark("A VRChat world").to_string() } else { world.name.clone() };
        for s in &world.sessions {
            let aspect = crate::controller::shares::session_picture_size(s.manifest.capture.width, s.manifest.capture.height).map_or(16.0 / 9.0, |[w, h]| w as f32 / h.max(1) as f32);
            list.push(LoadedRecent {
                key: s.dir.clone(),
                world_id: world.id.clone(),
                title: title.clone(),
                image: None,
                asked: false,
                has_view: s.reconstruction.is_some(),
                session: true,
                picture: s.picture.is_some(),
                video: None,
                taken: crate::controller::shares::unix(&s.manifest.created_utc),
                modified: s.modified,
                source: Picture::Session(s.dir.clone()),
                aspect,
                at: None,
            });
        }
        for shot in &world.shots {
            let aspect = if shot.info.width > 0 && shot.info.height > 0 { shot.info.width as f32 / shot.info.height as f32 } else { 16.0 / 9.0 };
            list.push(LoadedRecent {
                key: shot.path.clone(),
                world_id: world.id.clone(),
                title: title.clone(),
                image: None,
                asked: false,
                has_view: false,
                session: false,
                picture: false,
                video: None,
                taken: shot.info.taken,
                modified: shot.info.taken,
                source: Picture::Shot { path: shot.path.clone(), size: shot.size, width: crate::worlds::THUMB_WIDTH },
                aspect,
                at: None,
            });
        }
    }
    list.sort_by_key(|r| std::cmp::Reverse(r.taken));
    list
}

impl Recents {
    /// The folders listed changed: a listing on its way is of the old ones (its answer is dropped), and the list is read again.
    fn folders_changed(&mut self) {
        self.rx = None;
        self.took_rx = None;
        self.seen = None;
        self.listed = None;
    }

    /// Takes a new list when one is ready, and asks for one when `version` says there is news. Says whether it changed.
    fn follow(&mut self, version: (u64, u64), sessions: PathBuf, folders: Vec<PathBuf>, videos: Option<PathBuf>) -> bool {
        // Other folders than those listed (Astra 1214 SOC-07): listed again at once, never the old ones' list kept.
        let these = (sessions.clone(), folders.clone(), videos.clone());
        if self.listed_for.as_ref() != Some(&these) {
            if self.listed_for.is_some() {
                self.folders_changed();
            }
            self.listed_for = Some(these);
        }
        let mut changed = false;
        if let Some(rx) = &self.rx {
            let fresh = rx.try_recv().ok();
            if fresh.is_some() {
                if let Some(took) = self.took_rx.take().and_then(|t| *t.locked()) {
                    self.took = took;
                }
            }
            if let Some(mut list) = fresh {
                // What was read already stays.
                let mut had: HashMap<crate::worlds::Picture, Option<std::sync::Arc<ColorImage>>> = HashMap::new();
                for i in &self.asked {
                    if let Some(old) = self.loaded.get_mut(*i) {
                        let image = old.image.take();
                        let kept = had.entry(old.source.clone()).or_default();
                        if image.is_some() {
                            *kept = image;
                        }
                    }
                }
                self.asked.clear();
                for (i, new) in list.iter_mut().enumerate() {
                    if let Some(image) = had.remove(&new.source) {
                        (new.image, new.asked) = (image, true);
                        self.asked.push(i);
                    }
                }
                self.loaded = list;
                // A set that is open keeps what it held, and says its place's name as the list has it now.
                if self.set.is_some() {
                    if let Some(named) = self.loaded.iter().find(|r| self.set_members.contains(&r.key)).map(|r| r.title.clone()) {
                        self.set = Some(named);
                    }
                }
                self.arranged = None;
                self.rx = None;
                changed = true;
            }
        }
        if self.rx.is_none() && self.seen != Some(version) && self.listed.is_none_or(|t| t.elapsed() >= LIST_AGAIN.max(self.took * 3)) {
            self.seen = Some(version);
            let began = Instant::now();
            self.listed = Some(began);
            let (tx, rx) = mpsc::channel();
            self.rx = Some(rx);
            // The headless bench lists its own pictures, and no video.
            let videos = videos.filter(|_| self.lister.is_none());
            let list = self.lister.unwrap_or(list_pictures);
            let took = std::sync::Arc::new(std::sync::Mutex::new(None));
            self.took_rx = Some(took.clone());
            // The list's scan brings its news to this overlay (`worlds::news`).
            let scope = crate::worlds::news::current();
            std::thread::Builder::new().name("orbit-recent".into()).spawn(move || {
                crate::worlds::news::enter(scope);
                let mut all = list(&sessions, &folders);
                if let Some(dir) = videos {
                    all.extend(list_videos(&dir));
                    all.sort_by_key(|r| std::cmp::Reverse(r.taken));
                }
                *took.locked() = Some(began.elapsed());
                let _ = tx.send(all);
            }).or_log("a thread could not be started");
        }
        changed
    }

    /// Makes the tiles again when the list, its filter, its layout or its Social-picking rule changed. Says whether they did.
    fn arrange(&mut self, filter: panels::GalleryFilter, layout: orbiters_core::settings::GalleryLayout, picking: Option<crate::controller::invite_picture::PickRule>) -> bool {
        // The language is part of what it was arranged for: a title the list makes up (a world with no name) is in it.
        let language = orbiters_i18n::language();
        if self.arranged == Some((filter, layout, language, self.set.clone(), picking)) {
            return false;
        }
        self.arranged = Some((filter, layout, language, self.set.clone(), picking));
        self.shown_index.clear();
        let mut items: Vec<Recent> = Vec::new();
        let mut last: Option<usize> = None;
        // What makes two captures one place's, of one kind.
        // A video is a tile of its own: never one place's photos (batch 1213).
        let keys: Vec<(bool, String, bool)> = self.loaded.iter().map(|l| (l.session, l.title.clone(), l.has_view)).collect();
        let videos: Vec<bool> = self.loaded.iter().map(|l| l.video.is_some()).collect();
        let taken: Vec<u64> = self.loaded.iter().map(|l| l.taken).collect();
        let set = self.set.clone();
        for (i, r) in self.loaded.iter_mut().enumerate() {
            r.at = None;
            if let Some(rule) = picking {
                use crate::controller::invite_picture::{can_send_item, ItemKind};
                let allowed = match &r.source {
                    // A video does not go with an invite.
                    _ if r.video.is_some() => false,
                    crate::worlds::Picture::Shot { path, .. } if !r.session => {
                        can_send_item(rule.send, rule.vrchat_plus, rule.friend_has_orbiters, ItemKind::FlatPhoto(path)).is_ok()
                    }
                    _ => can_send_item(rule.send, rule.vrchat_plus, rule.friend_has_orbiters, ItemKind::Capture3d).is_ok(),
                };
                if !allowed {
                    continue;
                }
            } else {
                // Only 3D is what shows in 3D (Enzo: "a filter to only show the 3D ones"): a recording with none made yet is not one.
                if !(filter == panels::GalleryFilter::All || (r.session && r.has_view)) {
                    continue;
                }
                if set.is_some() && !self.set_members.contains(&r.key) {
                    continue;
                }
            }
            // Captures of one place one after the other are one tile, with how many (round 11's judges: three alike in a row could not be told apart); it opens to them.
            // Photos of one place too, taken within the hour of the one before (round 13's judges: four alike, "Sky Dream, 1 h ago").
            // While picking for Social, keep every valid photo directly pickable without grouping into sets.
            let alike = |j: usize| keys[j] == keys[i] && !videos[i] && !videos[j] && (r.session || taken[j].abs_diff(taken[i]) <= 3_600);
            if picking.is_none() && set.is_none() && !r.title.is_empty() && last.is_some_and(alike) {
                let at = self.shown_index.len() - 1;
                r.at = Some(at);
                items[at].count += 1;
                continue;
            }
            last = Some(i);
            r.at = Some(self.shown_index.len());
            self.shown_index.push(i);
            items.push(Recent { dir: r.key.clone(), title: shown_title(&r.title), state: String::new(), progress: None, picture: None, aspect: r.aspect, kind: r.kind(), count: 1 });
        }
        // One place's captures, opened: as large as the app shows them, two or so a row (round 12's judges: three small ones on an empty sheet).
        self.shown = panels::Gallery::shaped(items, layout, self.set.is_some());
        true
    }

    /// Tile `n`.
    fn tile(&self, n: usize) -> Option<&LoadedRecent> {
        self.shown_index.get(n).and_then(|i| self.loaded.get(*i))
    }

    /// The pictures that came. Says whether any did.
    fn pictures_came(&mut self) -> bool {
        let Some((_, got)) = &self.reader else { return false };
        let mut any = false;
        for (picture, image) in got.try_iter().take(2) {
            if let Some(big) = self.big.as_mut().filter(|b| b.0 == picture) {
                big.1 = image.map(std::sync::Arc::new);
                any = true;
            } else if let Some(i) = self.asked.iter().copied().find(|i| self.loaded.get(*i).is_some_and(|r| r.session && r.source == picture)) {
                // A capture's thumbnail of a dark world, lifted for the tile only: most could not be told apart (round 13's judges).
                self.loaded[i].image = image.map(std::sync::Arc::new);
                any = true;
            } else if let Some(i) = self.asked.iter().copied().find(|i| self.loaded.get(*i).is_some_and(|r| r.source == picture)) {
                self.loaded[i].image = image.map(std::sync::Arc::new);
                any = true;
            }
        }
        any
    }

    /// What reads pictures, started the first time. It reads what was asked last first: what is on the page now.
    fn reader(&mut self) -> &PicturesAsked {
        &self
            .reader
            .get_or_insert_with(|| {
                let asked: PicturesAsked = Default::default();
                let (give, got) = mpsc::sync_channel(4);
                for _ in 0..PICTURE_READERS {
                    let (asked, give) = (asked.clone(), give.clone());
                    std::thread::Builder::new().name("orbit-pictures".into()).spawn(move || loop {
                        let picture = {
                            let mut queue = asked.0.locked();
                            loop {
                                if let Some(picture) = queue.pop() {
                                    break picture;
                                }
                                // Those here and the readers alone are left: this is over.
                                if std::sync::Arc::strong_count(&asked) <= PICTURE_READERS {
                                    return;
                                }
                                queue = asked.1.wait_timeout_locked(queue, Duration::from_secs(1)).0;
                            }
                        };
                        let image = crate::worlds::decode_local(&picture).map(|image| if matches!(picture, crate::worlds::Picture::Session(_)) { lifted(image) } else { image });
                        if give.send((picture, image)).is_err() {
                            return;
                        }
                    }).or_log("a thread could not be started");
                }
                (asked, got)
            })
            .0
    }

    /// Asks for the pictures of the tiles from `first` to `last` not here yet.
    fn ask(&mut self, first: usize, last: usize) {
        let new: Vec<usize> = self.shown_index.iter().skip(first).take(last.saturating_sub(first) + 1).copied().filter(|i| !self.loaded[*i].asked).collect();
        if new.is_empty() {
            return;
        }
        let pictures: Vec<_> = new.iter().rev().map(|i| self.loaded[*i].source.clone()).collect();
        for i in new {
            self.loaded[i].asked = true;
            self.asked.push(i);
        }
        let asked = self.reader().clone();
        asked.0.locked().extend(pictures);
        asked.1.notify_all();
    }

    /// The captures All tools may choose from, newest first.
    fn candidates(&self) -> Vec<usize> {
        self.loaded.iter().enumerate().filter(|(_, r)| r.has_view).map(|(i, _)| i).take(ALL_TOOLS_CHOOSES_FROM).collect()
    }

    /// What All tools holds: three captures of different worlds, those of them read so far that show their place best (the newest, until then): the largest feature must not hang on the last dark
    /// world someone visited. And the newest picture of VRChat's (of anything, if there is none).
    fn newest(&self) -> (Vec<usize>, Option<usize>) {
        let candidates = self.candidates();
        let mut read: Vec<(usize, f32)> = candidates.iter().filter_map(|i| self.loaded[*i].image.as_ref().map(|image| (*i, shows_well(image)))).collect();
        read.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut chosen: Vec<usize> = Vec::new();
        for (i, _) in read {
            if chosen.len() < 3 && !chosen.iter().any(|c| self.loaded[*c].title == self.loaded[i].title) {
                chosen.push(i);
            }
        }
        if chosen.is_empty() {
            chosen = candidates.into_iter().take(3).collect();
        }
        let picture = self.loaded.iter().position(|r| !r.session && r.video.is_none()).or_else(|| self.loaded.iter().position(|r| r.video.is_none()));
        (chosen, picture)
    }

    /// Holds and asks for those pictures alone: outside the gallery, nothing else stays in memory.
    fn keep_the_newest(&mut self) {
        // The newest capture is often the newest of all too: each once, or a new list would lose what was read of it.
        let mut wanted: Vec<usize> = self.candidates().into_iter().chain(self.newest().1).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let loaded = &mut self.loaded;
        self.asked.retain(|i| {
            let Some(recent) = loaded.get_mut(*i) else { return false };
            let stays = wanted.contains(i);
            if !stays {
                recent.image = None;
                recent.asked = false;
            }
            stays
        });
        let new: Vec<usize> = wanted.into_iter().filter(|i| self.loaded.get(*i).is_some_and(|r| !r.asked)).collect();
        if new.is_empty() {
            return;
        }
        let pictures: Vec<_> = new.iter().map(|i| self.loaded[*i].source.clone()).collect();
        for i in new {
            self.loaded[i].asked = true;
            self.asked.push(i);
        }
        let asked = self.reader().clone();
        asked.0.locked().extend(pictures);
        asked.1.notify_all();
    }

    /// Lets go of the pictures of the tiles outside `first` to `last`, and of asking for them.
    fn keep(&mut self, first: usize, last: usize) {
        let before = self.asked.len();
        let loaded = &mut self.loaded;
        self.asked.retain(|i| {
            let Some(recent) = loaded.get_mut(*i) else { return false };
            let stays = recent.at.is_some_and(|at| at >= first && at <= last);
            if !stays {
                recent.image = None;
                recent.asked = false;
            }
            stays
        });
        if self.asked.len() != before {
            let wanted: std::collections::HashSet<&crate::worlds::Picture> = self.asked.iter().filter_map(|i| self.loaded.get(*i)).map(|r| &r.source).chain(self.big.iter().map(|b| &b.0)).collect();
            if let Some((asked, _)) = &self.reader {
                asked.0.locked().retain(|p| wanted.contains(p));
            }
        }
    }

    /// Shows the picture of tile `n` large.
    fn open_big(&mut self, n: usize) {
        let Some(crate::worlds::Picture::Shot { path, size, .. }) = self.tile(n).map(|r| r.source.clone()) else { return };
        let picture = crate::worlds::Picture::Shot { path, size, width: LARGE_PICTURE };
        self.big = Some((picture.clone(), None));
        let asked = self.reader().clone();
        asked.0.locked().push(picture);
        asked.1.notify_all();
    }
}

/// A capture's title in the language now: the name of its world as it is, or the English stand-in kept for a world with none.
fn shown_title(title: &str) -> String {
    // Trimmed: a world name ending in a space put one before the colon of what says it (round 12's judges).
    if title == mark("A VRChat world") { tr(title).to_string() } else { title.trim().to_string() }
}

/// How long ago, in a word.
fn ago(seconds: u64) -> String {
    match seconds {
        0..=89 => tr("just now").into(),
        90..=3599 => tr!("{minutes} min ago", minutes = seconds / 60),
        3600..=86399 => tr!("{hours} h ago", hours = seconds / 3600),
        _ => tr!("{days} d ago", days = seconds / 86400),
    }
}

/// What a recent capture reads as.
fn recent_state(r: &LoadedRecent, snap: &Snapshot, now: u64) -> String {
    // A video: when, and how long it lasts.
    if let Some(seconds) = r.video {
        let seconds = seconds.max(0.0).round() as u64;
        return format!("{} \u{b7} {}:{:02}", taken_when(r.taken, now), seconds / 60, seconds % 60);
    }
    // A picture says when in the same form as a capture beside it.
    if !r.session {
        return taken_when(r.taken, now);
    }
    // Whole sentences for each kind: the word order of "3D picture, waiting" is not the same everywhere.
    if let Some(job) = snap.reconstruction.as_ref().filter(|j| j.session_dir == r.key) {
        return tr!("Making 3D {percent}%", percent = format!("{:.0}", job.progress.clamp(0.0, 1.0) * 100.0));
    }
    if snap.reconstruct_queue.contains(&r.key) {
        return if r.picture { tr("3D picture, waiting") } else { tr("Recording, waiting") }.to_string();
    }
    // Its badge says what it is now (3D, Recording); this, how it was made and when, in the same words everywhere (round 10's judges found a 3D tile called a Recording).
    // When, as exactly as tells two apart (round 11's judges: three alike said "3 d ago"): how long ago today, the day and time this week, the date and time before.
    let when = taken_when(r.taken, now);
    match (r.has_view, r.picture) {
        // When first: it is what tells two tiles apart, and what a narrow tile cut (round 14's judges).
        (true, true) => tr!("{when} · 3D picture", when = when),
        (true, false) => tr!("{when} · from a recording", when = when),
        (false, _) => tr!("{when} · no 3D yet", when = when),
    }
}

/// What the sheet's page is drawn on: its canvas, and what draws there, as their textures are that canvas's own. Made anew when the window's size changes the canvas's.
struct Stage {
    canvas: Canvas,
    host: MenuHost,
    worlds: Option<Worlds>,
    px: [u32; 2],
    retro: bool,
    /// What N4N0's pages on the sheet are drawn with: the accent chosen for these menus.
    skin: Skin,
    /// (the accent, the language, the window's look as [`orbiters_ui::theme::generation`] counts it)
    skin_for: ([u8; 3], orbiters_i18n::Language, u32),
    painter: page_painter::Painter,
    epoch: u64,
    cache: Vec<page_painter::Frame>,
    retired: Vec<page_painter::Frame>,
    sheet_picture: Option<page_painter::CompleteSheet>,
    restore: bool,
    /// The snapshot actually shown, including the head and the capture hole.
    presented: Option<(u64, Facts, f64)>,
    presented_scene: Option<page_painter::Scene>,
    navigation: Option<String>,
    /// The sheet still shows the page left while the next one's first picture is painted (Enzo, 2026-11-13: "when switching from page to page, there is 1 or a few
    /// frame where no page is visible"): seen, but nothing on it is pointable, as its targets are the old page's.
    stale: bool,
    async_pages: bool,
    remote_pictures: crate::worlds::Pictures,
    worker_phases: super::PaintPhases,
}

/// N4N0's pages inside a sheet are drawn here, so what is chosen reaches them with nothing to update on the avatar's screen, which is another drawing altogether. Where a page has a colour of its own (a tile's tint, a danger's red), that stays.
pub(crate) fn page_skin(accent: [u8; 3]) -> Skin {
    let standard = Skin::current();
    let mut colors = orbiters_n4n0_core::menu::theme::Theme::MODERN.colors;
    colors.accent = accent;
    // The window's look (Settings, Appearance), as every other page of a sheet has it: the sheets' ground for its card, a tile's depth for
    // its tiles and fields, the window's text. The steps between them follow, as a theme's own do.
    let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
    (colors.background, colors.surface, colors.text, colors.muted) = (rgb(panels::look::opaque()), rgb(panels::look::tile()), rgb(orbiters_ui::theme::fg()), rgb(orbiters_ui::theme::fg_3()));
    Skin { palette: menu_ui::Palette::new(&colors), retro: standard.retro.clone(), strings: standard.strings.clone() }
}

#[cfg(test)]
mod page_skin_tests {
    use super::*;

    /// The accent reaches what N4N0's pages draw with; its retro colours and its words stay as they are.
    #[test]
    fn an_accent_reaches_the_pages_in_a_sheet() {
        let pink = page_skin([255, 90, 170]);
        assert_eq!(pink.palette.accent, egui::Color32::from_rgb(255, 90, 170));
        let standard = Skin::english();
        assert_eq!(pink.retro, standard.retro);
        // In a sheet the page has the sheets' ground and the window's inks, where the avatar's screen keeps its theme's.
        assert_eq!((pink.palette.card, pink.palette.surface, pink.palette.text), (panels::look::opaque(), panels::look::tile(), orbiters_ui::theme::fg()));
        assert_eq!(page_skin(DEFAULT_PAGE_ACCENT).palette.accent, standard.palette.accent, "as it was until one is chosen");
        let french = orbiters_i18n::in_language(orbiters_i18n::Language::Fr, || page_skin([1, 2, 3]));
        assert_eq!(french.strings.language(), "fr", "N4N0's pages speak the language chosen");
    }
}

const DEFAULT_PAGE_ACCENT: [u8; 3] = orbiters_n4n0_core::menu::theme::Theme::MODERN.colors.accent;

impl Stage {
    fn new(px: [u32; 2], with_worlds: bool, media: &std::sync::Arc<crate::media::Watcher>) -> Self {
        let canvas = Canvas::zoomed(px[0], px[1], px[0] as f32 / layout::WIDTH as f32).in_orbit_look();
        let host = MenuHost::with_media(canvas.ctx().clone(), media.clone()).holding(orbiters_n4n0::MenuHolder::Panels);
        let worlds = with_worlds.then(|| Worlds::alone(canvas.ctx().clone()));
        Self { remote_pictures: crate::worlds::Pictures::new(&canvas.ctx()).within(super::PICTURES_HOLD), async_pages: false, worker_phases: Default::default(), painter: page_painter::Painter::with_context(px, canvas.ctx().clone()), epoch: 0, cache: Vec::new(), retired: Vec::new(), sheet_picture: None, restore: false, presented: None, presented_scene: None, navigation: None, stale: false, canvas, host, worlds, px, retro: false, skin: page_skin(DEFAULT_PAGE_ACCENT), skin_for: (DEFAULT_PAGE_ACCENT, orbiters_i18n::language(), u32::MAX) }
    }
}

/// How long a card asked of the avatar may take to come out before that is said ([`Panels::follow_drop`]).
const DROP_WAIT: Duration = Duration::from_secs(4);

/// A Drop in world followed to its outcome ([`Panels::follow_drop`]).
#[derive(Clone, Debug)]
struct DropSent {
    link: String,
    at: Instant,
    /// The card out when it was asked for (`CardView::serial`, 0 for none): only a later one is this drop's (CT5: a second Drop of the same link
    /// was confirmed at once by the first one's card, even refused).
    after: u32,
}
/// The caption's title for why Drop in world could not drop.
const DROP_TITLE: &str = mark("Drop in world");

/// What is hidden around each of VRChat's menus ([`Panels::hidden_for`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HiddenMenus {
    quick_menu: bool,
    wheel: bool,
}

/// The parts of whichever menu is open, and what they do. The platform says what is open, where the pointer is and when it presses; it takes the pictures.
pub struct Panels {
    backend: Ctl,
    /// Play on hand player in a headset (batch 1214): the video the VR overlay plays next, and a close asked of it.
    pub(crate) hand_asked: Option<(String, String)>,
    pub(crate) hand_close_asked: bool,
    /// The egui passes its parts and pages took (here or on the page worker), for the performance record and the idle tests.
    pub drawn: Drawn,
    /// What reads the computer's music for the menu on the sheet: this process's own ([`crate::media::watcher`]), but in a test, which says what plays.
    media: std::sync::Arc<crate::media::Watcher>,
    stage: Stage,
    list: Vec<Panel>,
    /// What stopped a 3D picture, said for a moment.
    note: PictureNote,
    /// A 3D picture is being taken: its end is said.
    was_flying: bool,
    /// How far the person went during a 3D picture's flight (in a headset, `vr.rs` tells it the tracked poses): said at its end.
    pub stillness: pose_timer::Stillness,
    /// Where the gallery is going to, as its wheel said.
    gallery_to: f32,
    /// What was last asked for YouTube's results' pictures, and how many there were.
    videos_asked: Option<std::ops::Range<usize>>,
    videos_had: usize,
    /// How many lines the conversation had.
    talk_had: usize,
    /// How far down its foot was then.
    talk_foot: f32,
    /// The place held along what plays; where it was let go; where it was moved to, and when.
    seeking: Option<f32>,
    /// The sound devices to choose from on the sheet of settings, and those on their way.
    audio_outputs: Vec<orbiters_core::settings::AudioEndpoint>,
    audio_outputs_coming: Option<mpsc::Receiver<Vec<orbiters_core::settings::AudioEndpoint>>>,
    /// What was last taken as how the parts look.
    style_seen: Option<(orbiters_core::settings::OrbitSettings, Option<String>, Option<orbiters_i18n::Language>, orbiters_i18n::Language, (u32, u32), u64)>,
    /// A capture turning on the sheet, on the desktop: its view, its newest picture not painted yet, what it has been painted with, and the hand on it.
    clip: Option<clip::Playback>,
    sheet_view: Option<sheet_view::SheetView>,
    view_frame: Option<sheet_view::Frame>,
    view_state: Option<sheet_view::ViewState>,
    view_texture: Option<TextureHandle>,
    view_plate: Vec<[f32; 2]>,
    turning: Option<Pos2>,
    /// A colour being chosen along the bar: seen at once, saved when let go, and when it last showed.
    hue_held: Option<([u8; 3], Instant)>,
    /// A 3D picture length chosen on the camera's tiles, and when: shown and used until the settings have it.
    length_held: Option<(orbiters_core::settings::Photo3dLength, Instant)>,
    /// The assistant switched on Ask N4N0's corner, and when: shown at once, until the settings say the same.
    assistant_held: Option<(bool, Instant)>,
    /// "Keep my pose" switched on Avatar state, until the settings say the same.
    keep_pose_held: Option<(bool, Instant)>,
    /// A smoothing slider held, where it is seen; saved when let go.
    smoothing_held: Option<(panels::Smoothed, u16)>,
    /// The FPS booster's sheet: its Details page, its one question, and the stop a press is held on.
    booster_details: bool,
    booster_asking: bool,
    booster_held: Option<orbiters_booster::Level>,
    /// The wheel's keys show.
    key_caps: bool,
    /// The sheet and all with it are away for a moment.
    peek: bool,
    /// A view is held out of the menu's (in a headset): it stays when the menu closes.
    pub view_taken: bool,
    /// The sheet left with such a view out: what the Quick Menu opens on when it comes back.
    resume: Option<(Sheet, String, f32)>,
    seek_late: Option<f32>,
    seek_asked: Option<(u32, Instant)>,
    /// The volume's level held (grabbed and dragged as the timeline is): where it is shown while held, the last level asked and when, and
    /// the level to ask at the next turn.
    volume_held: Option<u8>,
    volume_sent: Option<(u8, Instant)>,
    volume_late: Option<u8>,
    /// Captures of this computer's gallery asked to show in 3D, for the view that shows them.
    local_asked: Vec<super::worlds::Relayed>,
    /// Lists give at their ends and come back: not with Reduce motion.
    elastic: bool,
    /// How fast the list was thrown, in its units a second.
    throw: f32,
    /// What the wheel run into an end gives the list once it has glided there ([`list_scroll::glide`]).
    wheel_bounce: f32,
    /// What a trackpad does to the sheet's list ([`Panels::scroll_precise`], [`elastic::Scroller`]: the same as Worlds' own list's), and the sheet it is on. Each scroll
    /// is told in numbers to `vr-test.log`, where a person's own hands are to be read, when a Mac's overlay asks for it.
    scroller: Scroller,
    trackpad_sheet: Option<Sheet>,
    trace_scrolls: bool,
    /// The invite asked for last, and when; the result whose link was copied, and when.
    invited: Option<(String, Instant)>,
    /// All tools' Clean VRChat cache or Quit everything pressed once, and when: a second press within [`ARM_FOR`] does it (batch 1201 C).
    armed: Option<(Action, Instant)>,
    quit_selection: crate::parts::quit_all::Selection,
    deleting_state: Option<(String, String, Instant)>,
    /// The last press of Fast walk's tile ([`FAST_WALK_AGAIN`]).
    fast_walk_pressed: Option<Instant>,
    /// The measure Clean VRChat cache's first press confirmed: the second cleans exactly that (review 2, C01).
    copied: Option<(usize, Instant)>,
    /// YouTube's History (REQUEST19 2): the window's Videos tab's store, read while its page shows; the row whose link was
    /// copied, and when; the rows whose pictures were asked for last.
    pub(super) history: panels::history_sheet::Store,
    history_copied: Option<(usize, Instant)>,
    history_asked: Option<Vec<String>>,
    /// The avatar gun's picker (`crate::avatar_gun_picker`): its lists, read while its page shows; the avatar pressed here
    /// and when (ringed until the settings say it back); the pictures of its avatars; the `AvatarGun/Choose` press seen
    /// last, and one waiting for the panels to come up.
    gun_store: crate::avatar_gun_picker::Store,
    /// Social's window and the quick menu's row (batch 1201 D): the conversation open, the list's page, a send under way.
    social: panels::SocialState,
    /// Friends' faces for Social's surfaces (batch 1202), read on threads of their own, with the session of this scope.
    faces: Option<faces::Faces>,
    face_scope: Option<crate::controller::vrchat_data::Scope>,
    /// The computer's keys and N4N0's dictations last taken for Social's field; the conversation shown from its newest at the next
    /// turn; how far it went at the last turn (what keeps it at its newest as lines come); the Pictures sheet opened to pick a picture
    /// for the message.
    social_keys_seen: Option<u32>,
    social_dictation_seen: Option<u32>,
    social_to_end: bool,
    social_talk_max: f32,
    social_picking: bool,
    /// The service was told N4N0's conversation (the old Ask page) is open.
    ask_open: bool,
    /// When the service was last asked whether Orbiters takes reports (at most once a minute while Social shows), and the picture
    /// joined to the message as its chip shows it.
    reports_asked: Option<Instant>,
    social_thumb: Option<(String, std::sync::Arc<ColorImage>)>,
    gun_picked: Option<(String, Instant)>,
    gun_pictures: Option<crate::worlds::Pictures>,
    gun_choose_seen: Option<u64>,
    gun_choose_wait: Option<(u64, Instant)>,
    /// Public Avatars (`crate::public_avatars`): its lists, read while its page shows; the pictures of its avatars; its
    /// Public Avatars: the gallery's lists, their pictures, whether the search field has focus, its caret, and the last
    /// physical key seen for it.
    avatars: crate::public_avatars::Gallery,
    avatar_pictures: Option<crate::worlds::Pictures>,
    avatars_typing: bool,
    avatar_favorites_asked: Option<(String, Instant)>,
    avatar_favorite_page: Option<(String, usize)>,
    avatar_favorite_said: u64,
    avatars_cursor: orbiters_n4n0_core::menu::FieldCursor,
    avatars_keys_seen: Option<u32>,
    /// A press on a list, which may yet be a drag; where the pointer is on the sheet; and what it turned out to press.
    drag: Option<Drag>,
    sheet_pointer: Option<Pos2>,
    header_pointer: Option<Pos2>,
    pressed_late: Option<Action>,
    pressed_facts: Option<Facts>,
    /// Actions let-goes earned before an earlier one ran, oldest first, each with the facts it was pressed on (verify2: a second
    /// release, or a second press, before the turn that runs it replaced the first).
    earned: std::collections::VecDeque<(Action, Option<Facts>)>,
    /// Where the person is, as last told to the usage statistics: which menu is up, the sheet on it, N4N0's page on that.
    usage_here: Option<(Option<Around>, Option<Sheet>, Option<Page>)>,
    /// Each screen as it was left: by its sheet and its name. N4N0's pages keep their results in the menu itself, which goes on being there, and the page they were on here.
    kept: HashMap<(Sheet, String), Kept>,
    kept_pages: HashMap<String, Page>,
    /// The way back: what opened the screens before this one, and what opened this one; where N4N0's page opened, under which its own pages lie.
    trail: Vec<Action>,
    page_root: Option<Page>,
    going_back: bool,
    /// The press that ran put the way back right itself (Back, a picture picked for Social): [`Panels::note_the_way`] adds nothing for it.
    navigated: bool,
    worlds_opened: bool,
    /// The stick's up and down on a page that turns by whole pages: when it last did.
    stick_paged: Option<Instant>,
    /// The page of microphones: what reads them while it shows, and the one asked to be Windows' default until Windows says so.
    mic_meters: Option<crate::audio_devices::Meters>,
    mic_asked: Option<String>,
    /// The Instances sheet's worlds' pictures so far.
    visit_pictures: HashMap<String, egui::TextureId>,
    /// The last outcome of a world's star already said (batch 1129 D): a newer one is said on the Instances sheet.
    favorite_said: Option<u64>,
    /// The world whose star's list is up on the Instances sheet (batch 1206), by its id: it stays on that world as the rows come and go.
    favorite_choice: Option<String>,
    /// The tab that was lit when the sheet was last painted: when another is, with the sheet still up, the pill slides there ([`panels::TabSlide`]).
    tab_seen: Option<Action>,
    /// The parts are a screen's windows, each handed to it whole whatever part of it changed ([`Panels::in_windows`]): the lit tab's pill does not slide there,
    /// a tab switch is one paint of the head.
    tab_cut: bool,
    /// The middle of what the press under way is on, where the parts are placed: a sheet it opens comes out of it ([`Morph`]). Only during that press.
    pressed_at: Option<Pos2>,
    /// The worlds' own pictures, for the gallery's recordings that kept none (round 10's judges: half a screen of empty cards).
    gallery_world_pictures: HashMap<String, egui::TextureId>,
    /// The parts of menus that closed, one for a zone at most ([`Panels::rest`]).
    rested: Vec<Rested>,
    /// Shared lightweight egui context + font atlas for small shell parts (`Wing*`, `Wheel*`, `Camera*`, etc.),
    /// created lazily on first shell panel and dropped when menus stay closed.
    shell_ctx: Option<super::SharedCtx>,
    /// A part kept from an earlier opening has its interface made anew, fonts' atlas and all ([`Panel::renew`]). Off: it keeps them, which is most of what makes an opening
    /// quick. Kept, a letter can lie elsewhere in the part's atlas than in a new part's (the part drew other words before), and the edge of such a letter then comes out a
    /// level or two of 255 lighter or darker on some pixels; the sheet's page, whose interface was always kept, has always been so. On: every pixel as a new part's, and an
    /// opening saves only its buffers and its shapes. The report of the architecture review's `overlay-paint` stream has both measured.
    pub fonts_anew: bool,
    /// The page on the sheet (its back is in `list`).
    pub takeover: Option<Panel>,
    open: Option<Around>,
    recents: Recents,
    /// What tells the gallery a picture or video was just saved (batch 1213).
    media_news: MediaNews,
    /// The folders asked to be watched for it, by the settings they come from (VRChat's own settings are read once for them).
    media_watched: Option<(Vec<PathBuf>, Option<PathBuf>)>,
    /// The folders the gallery follows ([`crate::worlds::watch_media`]): only their notices make it look again.
    media_folders: Vec<PathBuf>,
    pub facts: Facts,
    /// Pixels of picture a placed pixel.
    sharp: f32,
    /// On a Mac's screen ([`Panels::on_a_mac`]).
    mac: bool,
    /// World search is the platform's in VR (where its 3D view lives), here on the desktop.
    worlds_here: bool,
    /// The capture shown "Small here", lying in its world's page (batch 1213): when that page goes (back to the list, another world, another page, the menu
    /// closed) it goes too, instead of standing on where the page was, behind the menu.
    small_here: Option<u64>,
    /// "Small here" asked from its world's page, the view not yet showing that it took it (CT4): from the request on, not only once docked.
    small_here_asked: Option<Instant>,
    /// A link card asked of the avatar's N4N0 (Drop in world), and when: its outcome is said in the caption, whatever it is (batch 1213).
    drop_sent: Option<DropSent>,
    /// The person's Hide: nothing shows for this opening. What is hidden around the menu open ([`Panels::hidden_for`]).
    hidden: bool,
    /// Hidden around each of VRChat's menus, on its own (batch 1213, Enzo: "Make the 'Hide tiles' of the radial wheel separated to the 'Hide tiles' of the quick
    /// menu"): the Quick Menu's (and the camera's, which open with it), and the wheel's. Each is saved: `orbit.hidden` and `orbit.hidden_wheel`.
    hidden_menus: HiddenMenus,
    /// Talk is held.
    talking: bool,
    /// The press this page holds, by its stamp's number.
    ask_press: Option<u64>,
    /// The question said to N4N0 as shown on the Ask page (and whose).
    asked_shown: Option<(u64, u64)>,
    started: Instant,
    /// The time its pictures are painted at, when not the clock's: the headless bench's ([`paint_bench`]), whose turns must paint the same from one run to the next.
    clock: Option<f64>,
    /// The time its turns are taken at, when not the clock's: a test's own clock, a turn a fixed step on, so that what waits on time in a turn (a gesture whose end
    /// never came, a list's spring home, the speed a list is thrown at) waits the same whatever else the machine is doing.
    turn_at: Option<Instant>,
    bloom: Bloom,
    /// Where the sheet's back and its page go.
    pub back_place: Option<Placed>,
    pub hint_place: Option<Placed>,
    pub takeover_place: Option<Placed>,
    /// Whether the search/typing field on `Sheet::Menu` has focus on desktop (Escape leaves it first).
    menu_typing: bool,
    /// What the service was last told of the sheet (open, dictation, keyboard).
    reported: Option<(bool, bool, bool)>,
    /// The service's last request for N4N0's menu (`N4n0Status::menu_request`) seen here, and whether All tools (or a page of the menu
    /// on the sheet) shows because of one: on the desktop it is N4N0's menu when the avatar's screen does not take it ([`Panels::serve_menu`]).
    request_seen: Option<u32>,
    serving: bool,
    /// The assistant's last page request opened here (`N4n0Status::assistant`'s `open`), and one waiting for these
    /// panels to be up, since when (REQUEST20 6).
    assistant_seen: Option<u32>,
    assistant_wait: Option<(u32, Instant)>,
    /// What plays's picture as last made, by its name: panels make their own textures of it.
    art: Option<(String, std::sync::Arc<ColorImage>)>,
    /// The camera's tiles lie on its right ([`super::vr`]): what they say lines up on that side.
    pub camera_right: bool,
    /// When Stop was pressed: it says Stopping at once, and another press does nothing.
    stop_asked: Option<Instant>,
    /// Where the camera's panel is not seen yet: its tools show where it most likely is ([`super::vr`]).
    pub camera_finding: bool,
    /// Lining the camera's tools up with VRChat's camera by hand, and whether Done was pressed since [`Panels::take_line_up_done`] (batch 1129 J).
    camera_line_up: panels::LineUp,
    line_up_result: Option<panels::LineUpResult>,
    line_up_done: bool,
    line_up_reset: bool,
    /// The headset's camera cluster (batch 1206): the timer's "…" open; where the tools float, as just chosen here until the settings say it
    /// back.
    camera_more: bool,
    camera_framing_open: bool,
    video_last_shown: Option<(u64, Instant)>,
    camera_tools_held: Option<(orbiters_core::settings::CameraToolsOn, Instant)>,
    /// Reposition, where it can be done, what it shows ([`super::vr`] says), and whether it was pressed since [`Panels::take_reposition`].
    camera_reposition: Option<camera_reposition::Shown>,
    reposition_asked: bool,
    dismiss_camera: bool,
    /// The page a code found beside the camera opened over it, and which of the camera's scans found it.
    web: Option<camera_web::CameraWeb>,
    /// The share buttons after a 3D picture: the first time's question, the friends' chooser (REQUEST13).
    share: camera_share::CameraShare,
    /// A share button pressed: it acts when let go on it, never when its part went away under the trigger.
    share_held: Option<Action>,
    /// "Share 3D capture" (REQUEST18 3): the first time's question up on its tile, for the capture it names; that capture's
    /// thumbnail (its folder, and the picture once read), and the read under way.
    share_asking: Option<u64>,
    share_thumb: Option<(String, Option<std::sync::Arc<ColorImage>>)>,
    share_thumb_coming: Option<mpsc::Receiver<(String, Option<ColorImage>)>>,
    web_for: Option<u64>,
    /// An engine started ahead while the camera looks for a code, and when one was last started (Request 18: a code's page opens without the engine's
    /// start, which took 9 to 30 s in Enzo's headset session).
    web_spare: Option<camera_web::Spare>,
    web_spare_at: Option<Instant>,
    /// The last pictures of pages closed lately, by the link their code held: the same code read again shows its page at once.
    web_remembered: Vec<(String, std::sync::Arc<egui::ColorImage>, Instant)>,
    /// Parts kept from menus that closed were let go of since the paint worker was told which there are ([`Panels::parts_went`]).
    some_went: bool,
    /// When the demo avatar was put on: said for a moment.
    demo_done: Option<Instant>,
    /// The links the desktop sent to the browser, in tests.
    #[cfg(test)]
    pub opened_in_browser: Vec<String>,
    /// Last persisted `orbit.hidden` and `orbit.hidden_wheel` seen in `Snapshot`, to sync on startup/reload without clobbering local toggles.
    hidden_from_snap: Option<HiddenMenus>,
    /// Desktop window client size when placing `Zone::SheetPeek` on screen (`None` in VR).
    peek_client: Option<egui::Vec2>,
    /// Overlay Free space sheet state (batch 1212).
    free_space_tab: panels::FreeSpaceTab,
    free_space_choice: Option<crate::parts::quick_clean::Choice>,
    free_space_choice_snap: Option<Option<crate::parts::quick_clean::Choice>>,
    free_space_captures_open: bool,
    free_space_move_choice: Option<usize>,
    /// Cached freeable bytes shown on the floating Free space chip: refreshed on page open,
    /// after a background measure/clean completes, or on user selection change (never per frame).
    free_space_bytes: u64,
    /// What the chip's amount was counted from: the state, the clean's end, the plan, the captures kept, and (batch 1214, the live
    /// estimate) the rows' sizes and whether VRChat ran, which a re-measure changes alone.
    free_space_clean_key: Option<FreeSpaceKey>,
    /// The saved choice `free_space_bytes` was counted with: one made in the window counts again here too.
    free_space_choice_seen: Option<Option<crate::parts::quick_clean::Choice>>,
    free_space_measure_asked: bool,
}

/// What the panels drew since it was last taken: each egui pass of a part or a page (asked of the page worker or run here). Nothing at rest:
/// a part at rest is not drawn again, and what is not drawn is not handed to SteamVR (`vr::tests`, `flows::an_idle_*`).
#[derive(Default)]
pub struct Drawn {
    passes: std::cell::Cell<u64>,
    /// When the facts that redraw every part were last named in the log (at most once a minute).
    noted: std::cell::Cell<Option<Instant>>,
}

/// A share in percent as the usage pill says it (`panels::usage_words`: whole percents, never below 0).
fn as_said(percent: f32) -> f32 {
    format!("{:.0}", percent.max(0.0)).parse().unwrap_or(0.0)
}

/// The names of `Facts`' own fields that differ between `old` and `new` (names only: values may hold friends' names).
fn changed_facts(old: &panels::Facts, new: &panels::Facts) -> Vec<String> {
    let (a, b) = (format!("{old:#?}"), format!("{new:#?}"));
    let field = |line: &str| line.strip_prefix("    ").filter(|l| !l.starts_with(' ')).and_then(|l| l.split_once(':')).map(|(name, _)| name.to_string());
    let (mut at_a, mut at_b) = (String::new(), String::new());
    let mut names: Vec<String> = Vec::new();
    for (la, lb) in a.lines().zip(b.lines()) {
        if let Some(n) = field(la) { at_a = n; }
        if let Some(n) = field(lb) { at_b = n; }
        if la != lb {
            let name = if at_a == at_b { at_a.clone() } else { format!("{at_a}/{at_b}") };
            if !names.contains(&name) { names.push(name); }
            if at_a != at_b { break; }
        }
    }
    if names.is_empty() && a != b { names.push("(length)".to_string()); }
    names
}

/// Test builds: why the panels drew at all, in order (each pass's site, and what woke it), for tests that say nothing at
/// rest to name the cause when they fail. Nothing is kept outside tests.
#[cfg(test)]
thread_local! {
    pub(crate) static WAKES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Notes `why` in [`WAKES`] (tests only; at most 400 notes are kept).
#[inline]
pub(crate) fn wake(why: impl FnOnce() -> String) {
    #[cfg(test)]
    WAKES.with(|w| {
        let mut w = w.borrow_mut();
        if w.len() < 400 {
            w.push(why());
        }
    });
    #[cfg(not(test))]
    let _ = why;
}

impl Drawn {
    #[track_caller]
    fn pass(&self) {
        self.passes.set(self.passes.get() + 1);
        let at = std::panic::Location::caller();
        wake(|| format!("pass at mod.rs:{}", at.line())); // i18n: not shown (a test's note of what woke the panels)
    }

    /// The passes since the last take.
    pub fn take(&self) -> u64 {
        self.passes.replace(0)
    }
}

/// How long Stop says Stopping after a press while the service has not said so yet; how long the camera says the demo avatar was put on.
const STOP_SAID_FOR: Duration = Duration::from_secs(4);
const DEMO_DONE_SAID_FOR: Duration = Duration::from_secs(20);
/// How long a 3D picture length chosen on the camera's tiles is shown before the settings say it back: a save reaches them in a few frames.
const LENGTH_HELD_FOR: Duration = Duration::from_secs(3);

/// Where on the page the keyboard starts (N4N0's search page: `layout::KEY_ROWS_Y`, a little over its first row).
const KEYS_TOP: f32 = 300.0;

impl Panels {
    /// Keeps CPU page painting away from the controller loop.
    pub fn with_page_worker(mut self) -> Self { self.stage.async_pages = true; if let Some(w) = self.stage.worlds.as_mut() { w.snapshot_mode(true); } self }
    pub fn new(backend: Ctl, sharp: f32, worlds_here: bool) -> Self {
        let _ = local_offset(); // Initialize before the controller loop; later reads are atomic.
        #[cfg(not(test))]
        let media = crate::media::watcher().clone();
        // In a test, a watcher of its own that reads nothing of this computer and that no other test stands in on. On the process's, the timeline on
        // All tools showed what the machine played, moving between two pictures of one test, and a song another test stood in at its own place (batch 1206:
        // a_size_change_paints_every_control_of_the_page failing in every full run). A test that wants music stands it in on `panels.media`.
        #[cfg(test)]
        let media = std::sync::Arc::new(crate::media::Watcher::new(|| Box::new(orbiters_n4n0::media::NoMedia)));
        Self {
            backend,
            hand_asked: None,
            hand_close_asked: false,
            drawn: Drawn::default(),
            stage: Stage::new([1, 1], false, &media),
            media,
            list: Vec::new(),
            rested: Vec::new(),
            shell_ctx: None,
            fonts_anew: false,
            takeover: None,
            note: PictureNote::default(),
            was_flying: false,
            stillness: pose_timer::Stillness::default(),
            gallery_to: 0.0,
            videos_asked: None,
            videos_had: 0,
            history: if cfg!(test) { panels::history_sheet::Store::default() } else { panels::history_sheet::Store::app() },
            history_copied: None,
            history_asked: None,
            gun_store: crate::avatar_gun_picker::Store::default(),
            social: Default::default(),
            faces: None,
            face_scope: None,
            social_keys_seen: None,
            social_dictation_seen: None,
            social_to_end: false,
            social_talk_max: 0.0,
            social_picking: false,
            ask_open: false,
            reports_asked: None,
            social_thumb: None,
            gun_picked: None,
            gun_pictures: None,
            gun_choose_seen: None,
            gun_choose_wait: None,
            avatars: crate::public_avatars::Gallery::default(),
            avatar_pictures: None,
            avatars_typing: false,
            avatar_favorites_asked: None,
            avatar_favorite_page: None,
            avatar_favorite_said: 0,
            avatars_cursor: Default::default(),
            avatars_keys_seen: None,
            talk_had: 0,
            talk_foot: 0.0,
            seeking: None,
            audio_outputs: Vec::new(),
            audio_outputs_coming: None,
            style_seen: None,
            clip: None,
            sheet_view: None,
            view_frame: None,
            view_state: None,
            view_texture: None,
            view_plate: Vec::new(),
            turning: None,
            hue_held: None,
            length_held: None,
            assistant_held: None,
            keep_pose_held: None,
            smoothing_held: None,
            booster_details: false,
            booster_asking: false,
            booster_held: None,
            key_caps: false,
            peek: false,
            view_taken: false,
            resume: None,
            seek_late: None,
            seek_asked: None,
            volume_held: None,
            volume_sent: None,
            volume_late: None,
            local_asked: Vec::new(),
            elastic: true,
            throw: 0.0,
            wheel_bounce: 0.0,
            scroller: Scroller::default(),
            trackpad_sheet: None,
            trace_scrolls: false,
            invited: None,
            armed: None,
            quit_selection: Default::default(),
            deleting_state: None,
            fast_walk_pressed: None,
            copied: None,
            drag: None,
            sheet_pointer: None,
            header_pointer: None,
            pressed_late: None,
            pressed_facts: None,
            earned: std::collections::VecDeque::new(),
            usage_here: None,
            kept: HashMap::new(),
            kept_pages: HashMap::new(),
            trail: Vec::new(),
            navigated: false,
            page_root: None,
            going_back: false,
            worlds_opened: false,
            stick_paged: None,
            mic_meters: None,
            mic_asked: None,
            visit_pictures: HashMap::new(),
            favorite_said: None,
            favorite_choice: None,
            pressed_at: None,
            tab_seen: None,
            tab_cut: false,
            gallery_world_pictures: HashMap::new(),
            open: None,
            recents: Recents::default(),
            media_news: MediaNews::default(),
            media_watched: None,
            media_folders: Vec::new(),
            facts: Facts::default(),
            sharp,
            mac: false,
            worlds_here,
            hidden: false,
            drop_sent: None,
            small_here: None,
            small_here_asked: None,
            hidden_menus: HiddenMenus::default(),
            talking: false,
            ask_press: None,
            asked_shown: None,
            started: Instant::now(),
            clock: None,
            turn_at: None,
            bloom: Bloom::default(),
            back_place: None,
            hint_place: None,
            takeover_place: None,
            menu_typing: true,
            reported: None,
            request_seen: None,
            assistant_seen: None,
            assistant_wait: None,
            serving: false,
            art: None,
            camera_right: false,
            stop_asked: None,
            camera_finding: false,
            camera_line_up: panels::LineUp::Hidden,
            line_up_result: None,
            line_up_done: false,
            line_up_reset: false,
            camera_more: false,
            camera_framing_open: false,
            video_last_shown: None,
            camera_tools_held: None,
            camera_reposition: None,
            reposition_asked: false,
            dismiss_camera: false,
            web: None,
            share: Default::default(),
            share_held: None,
            share_asking: None,
            share_thumb: None,
            share_thumb_coming: None,
            web_for: None,
            web_spare: None,
            web_spare_at: None,
            web_remembered: Vec::new(),
            some_went: false,
            demo_done: None,
            #[cfg(test)]
            opened_in_browser: Vec::new(),
            hidden_from_snap: None,
            peek_client: None,
            free_space_tab: panels::FreeSpaceTab::Clean,
            free_space_choice: None,
            free_space_choice_snap: None,
            free_space_captures_open: false,
            free_space_move_choice: None,
            free_space_bytes: 0,
            free_space_clean_key: None,
            free_space_choice_seen: None,
            free_space_measure_asked: false,
        }
    }

    /// These parts are a screen's windows (over VRChat in desktop mode). A layered window is given to Windows whole, and a Mac's panel copied whole, for
    /// any strip of it that changed: the 13 steps of the lit tab's pill were 13 whole windows a tab switch (review of 9fd6c694). So no slide here, a cut,
    /// until a window can be shown in part. A headset's texture takes its changed rows alone and keeps the slide.
    #[cfg_attr(not(any(test, windows)), allow(dead_code))]
    pub fn in_windows(mut self) -> Self {
        self.tab_cut = true;
        self
    }

    /// These parts are on a Mac's screen: nothing of a headset is offered, and a 3D picture only where its engine gives VRChat's stream camera (`LauncherState::camera`).
    #[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
    pub fn on_a_mac(mut self) -> Self {
        self.mac = true;
        self.tab_cut = true;
        self.facts.mac = true;
        // (a Mac's trackpad and pointer, read afterwards from a real hand's session)
        self.trace_scrolls = true;
        self
    }

    /// Single source of truth for whether any text input in the overlay currently has focus (desktop or VR).
    /// Controls physical keyboard capture, desktop shortcut suppression, and key routing.
    pub fn field_focused(&self) -> bool {
        if self.open.is_none() {
            return false;
        }
        match self.facts.sheet {
            Some(Sheet::Menu) => self.stage.host.menu.shows_keyboard() && (!self.facts.desktop || self.menu_typing),
            Some(Sheet::Worlds) => self.stage.worlds.as_ref().is_some_and(|w| w.typing()),
            Some(Sheet::Social) => self.social.typing,
            Some(Sheet::PublicAvatars) => self.avatars_typing,
            _ => false,
        }
    }

    /// Any text field of the overlay currently has focus and takes what is typed.
    pub fn typing(&self) -> bool {
        self.field_focused()
    }

    pub fn open_menu(&self) -> Option<Around> {
        self.open
    }

    /// Nothing shows.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.takeover.is_none()
    }

    #[cfg(target_os = "macos")]
    fn keeps_window(&self, zone: Zone) -> bool {
        self.all().any(|panel| panel.zone == zone)
            || !matches!(zone, Zone::SheetBack | Zone::Takeover | Zone::SheetHint | Zone::SheetCorner | Zone::SheetPeek)
                && self.rested.iter().any(|rest| rest.panel.zone == zone)
    }

    /// Every part, the sheet's last: its page in front.
    pub fn all(&self) -> impl Iterator<Item = &Panel> {
        self.list.iter().chain(self.takeover.iter())
    }

    /// The sheet is open.
    /// Where the person is, told to the usage statistics when it changed: `qm`, `wheel` or `camera` for the menu up, then the sheet on it and
    /// N4N0's page on that (`qm/Menu/Music`), `closed` with no menu up. A comparison a frame; a name only on a change.
    fn note_screen(&mut self) {
        let sheet = self.open.and(self.facts.sheet);
        let page = matches!(sheet, Some(Sheet::Menu | Sheet::Results)).then_some(self.stage.host.menu.page);
        let here = (self.open, sheet, page);
        if self.usage_here == Some(here) || !crate::usage::enabled() {
            return;
        }
        self.usage_here = Some(here);
        let menu = match self.open {
            None => "closed",
            Some(Around::QuickMenu) => "qm",
            Some(Around::Wheel) => "wheel",
            Some(Around::Camera) => "camera",
        };
        let sheet = sheet.map(|s| format!("{s:?}")).unwrap_or_default();
        let page = page.map(|p| crate::usage::stable_name(&format!("{p:?}"))).unwrap_or_default();
        crate::usage::enter(&crate::usage::screen_name([menu.into(), sheet.into(), page.into()]));
    }

    pub fn sheet_open(&self) -> bool {
        self.takeover.is_some()
    }

    /// What a stick does where a laser is on part `panel` (its index in [`Panels::all`]) at `uv`: on the 3D worlds' page, moves in the capture in its hole or flips its
    /// captures on the side panel (K-small-stick, K-carousel). Nothing anywhere else: the stick is VRChat's there.
    pub fn stick_spot(&self, panel: usize, uv: [f32; 2]) -> Option<super::worlds::panel::StickSpot> {
        let part = self.all().nth(panel)?;
        if part.zone != Zone::Takeover || self.facts.sheet != Some(Sheet::Worlds) {
            return None;
        }
        let at = part.to_logical(uv);
        self.stage.worlds.as_ref()?.stick_spot(at.x, at.y)
    }

    /// A stick taken on the carousel, side to side (-1 to 1; 0 when none is): flips the captures, once a push and on while held. Whether it flipped.
    pub fn flip_stick(&mut self, x: f32) -> bool {
        let Some(worlds) = self.stage.worlds.as_mut() else { return false };
        let flipped = worlds.flip_stick(x);
        if flipped {
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        flipped
    }

    /// Whether the captions show now: with a page up, only where the page would cover them. The Quick Menu's caption is one of its side tiles, which stay beside a page
    /// (OWNER DECISION, Enzo repeatedly, latest 2026-11-13; AGENTS.md, "Owner decisions"): it lies beside the page in every layout, and goes only if it would lie under it.
    fn caption_shown(&self, caption: &Placed) -> bool {
        if caption.zone == Zone::QmCaption && panels::quit_shown(&self.facts) && panels::quit_expand::expanded(&self.facts) {
            return false;
        }
        if self.takeover.is_none() {
            return true;
        }
        // The wheel's and the camera's captions lie behind a page as before: theirs is another plane.
        if caption.zone != Zone::QmCaption {
            return false;
        }
        let page = [self.back_place, self.takeover_place].into_iter().flatten().map(|p| p.rect);
        !page.into_iter().any(|r| r.intersects(caption.rect))
    }

    /// The mouse points at the parts rather than at VRChat's wheel: the veil comes over the wheel. Nothing changes for what is not on the wheel.
    pub fn set_pointing(&mut self, pointing: bool, live: bool) {
        let show = pointing && !self.hidden && !self.peek;
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::WheelVeil) {
            if panel.shown != show {
                panel.shown = show;
                if show {
                    panel.appear = Appear::new(0, live);
                }
            }
        }
    }

    /// A microphone made Windows' default, off this thread: it is COM, and may take a moment. It shows chosen at once, and Windows' next reading says if it took.
    fn mic_default(&mut self, i: usize) {
        let Some(id) = self.action_facts().mics.get(i).map(|m| m.id.clone()) else { return };
        self.mic_asked = Some(id.clone());
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
        }
        std::thread::Builder::new().name("orbit-mic-default".into()).spawn(move || { // i18n: not shown (a thread's name)
            use crate::audio_devices::{set_default, ROLES};
            if let Err(e) = ROLES.iter().try_for_each(|role| set_default(&id, *role)) {
                super::vr_log::line(&format!("mic: Windows did not take {id}: {e}")); // i18n: not shown (a log's line)
            }
        }).or_log("a thread could not be started");
    }

    /// The page of microphones, each turn it shows: what they hear now.
    fn follow_mics(&mut self, snap: &Snapshot, seconds: f32) {
        if self.facts.sheet != Some(Sheet::Mics) {
            // Nothing keeps them open with the page gone, and nothing they hear is kept.
            self.mic_meters = None;
            return;
        }
        let Some(meters) = self.mic_meters.as_ref() else { return };
        meters.looked_at();
        let levels = meters.levels();
        if self.mic_asked.as_deref() == levels.default_id.as_deref() {
            self.mic_asked = None;
        }
        let chosen = self.mic_asked.clone().or_else(|| levels.default_id.clone());
        let tiles: Vec<panels::MicTile> = levels
            .mics
            .iter()
            .map(|mic| {
                let was = self.facts.mics.iter().find(|m| m.id == mic.endpoint.id).map_or(0.0, |m| m.level);
                let level = mic.peak.map(|peak| crate::pages::mic_grid::settled(was, crate::pages::mic_grid::fill_of(peak), seconds));
                panels::MicTile { id: mic.endpoint.id.clone(), name: mic.endpoint.name.clone(), level: level.unwrap_or(0.0), can_hear: level.is_some(), default: chosen.as_deref() == Some(mic.endpoint.id.as_str()) }
            })
            .collect();
        let changed = tiles.len() != self.facts.mics.len() || tiles.iter().zip(&self.facts.mics).any(|(a, b)| a.default != b.default || (a.level - b.level).abs() > 0.01 || a.name != b.name);
        let voice = (snap.settings.performance.record_mic, snap.settings.performance.mic_device.clone(), snap.settings.n4n0.mic_device.clone());
        let choices: Vec<(String, String)> = snap.mics.iter().map(|m| (m.id.clone(), m.name.clone())).collect();
        let settings_changed = voice != (self.facts.voice_on, self.facts.voice_mic.clone(), self.facts.n4n0_mic.clone()) || choices != self.facts.mic_choices;
        if changed || settings_changed {
            self.facts.mics = tiles;
            (self.facts.voice_on, self.facts.voice_mic, self.facts.n4n0_mic) = voice;
            self.facts.mic_choices = choices;
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
    }

    /// What is on the sheet, for a note in the log.
    pub fn doing(&self) -> String {
        format!("sheet {:?}, page {:?}, parts {}", self.facts.sheet, self.stage.host.menu.page, self.list.len()) // i18n: not shown (a note in the log)
    }

    /// Sets the desktop window client size used to place the "Show Orbiters" pill (`None` in VR).
    pub fn set_peek_client(&mut self, client: Option<egui::Vec2>) {
        self.peek_client = client;
    }

    /// Syncs hidden mode from `snap.settings.orbit.hidden` (the Quick Menu's) and `hidden_wheel` on startup or external settings change.
    fn sync_hidden(&mut self, snap: &Snapshot) {
        let want = HiddenMenus { quick_menu: snap.settings.orbit.hidden, wheel: snap.settings.orbit.hidden_wheel };
        if self.hidden_from_snap != Some(want) {
            self.hidden_from_snap = Some(want);
            self.hidden_menus = want;
            let now = self.hidden_for(self.open);
            self.hidden = now;
            self.peek = now;
            self.facts.hidden = now;
            self.facts.peek = now;
        }
    }

    /// Whether what is ours around `menu` is hidden: the wheel's ring has its own Hide, the Quick Menu's (with the camera's, and with no menu up) another.
    fn hidden_for(&self, menu: Option<Around>) -> bool {
        match menu {
            Some(Around::Wheel) => self.hidden_menus.wheel,
            _ => self.hidden_menus.quick_menu,
        }
    }

    /// Where the "Show Orbiters" pill goes: above the top-right of VRChat's Quick Menu group, never over any VRChat UI.
    fn peek_placed(&self) -> Option<Placed> {
        let size = panels::show_pill_size(&self.facts);
        match self.peek_client {
            Some(client) => zones::show_pill_on_screen(client, size.x, size.y),
            None => Some(Placed { zone: Zone::SheetPeek, rect: zones::show_pill_units(size.x, size.y), center: egui::pos2(0.0, 0.0), unit: 1.0 }),
        }
    }

    /// Switches persistent hidden mode around the menu open and saves it: `settings.orbit.hidden_wheel` for the wheel's ring, `settings.orbit.hidden` for the rest.
    fn set_hidden(&mut self, hidden: bool) {
        let changed = self.hidden != hidden || self.peek != hidden || self.hidden_for(self.open) != hidden;
        let wheel = self.open == Some(Around::Wheel);
        if wheel { self.hidden_menus.wheel = hidden } else { self.hidden_menus.quick_menu = hidden }
        self.hidden = hidden;
        self.peek = hidden;
        self.facts.hidden = hidden;
        self.facts.peek = hidden;
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.shown = if hidden {
                matches!(panel.zone, Zone::SheetPeek | Zone::WheelHide)
            } else {
                panel.zone != Zone::SheetPeek
                    && panel.zone.group().is_none()
                    && panel.zone != Zone::WheelVeil
                    && panel.zone != Zone::SheetHint
            };
            if matches!(panel.zone, Zone::SheetPeek | Zone::SheetBack | Zone::WheelHide | Zone::WingName) {
                panel.dirty = true;
            }
        }
        if hidden && self.open == Some(Around::QuickMenu) && !self.list.iter().any(|p| p.zone == Zone::SheetPeek) {
            if let Some(placed) = self.peek_placed() {
                let mut part = self.part(placed, 0, false);
                part.shown = true;
                self.list.push(part);
            }
        }
        if changed {
            let key = if wheel { "hidden_wheel" } else { "hidden" }; // i18n: not shown (a setting's name)
            self.backend.patch_settings(serde_json::json!({ "orbit": { key: hidden } }));
        }
    }

    /// Leaves hidden mode (e.g. when an explicit request opens a standalone or overlay page).
    pub fn unhide(&mut self) {
        if self.hidden || self.peek {
            self.set_hidden(false);
        }
    }

    /// An explicit request opens `menu` (the standalone menu, by a shortcut or the service): only that menu's own Hide is undone, under its own
    /// saved key. Before (CT7), the menu still open was unhidden instead: All tools asked for while the wheel was hidden and up saved the wheel's
    /// Hide as off, and its ring was back at the next wheel. The other menu's Hide stays until the person shows it again.
    pub fn unhide_for(&mut self, menu: Option<Around>) {
        if menu == self.open {
            self.unhide();
            return;
        }
        if !self.hidden_for(menu) {
            return;
        }
        let wheel = menu == Some(Around::Wheel);
        if wheel { self.hidden_menus.wheel = false } else { self.hidden_menus.quick_menu = false }
        let key = if wheel { "hidden_wheel" } else { "hidden" }; // i18n: not shown (a setting's name)
        self.backend.patch_settings(serde_json::json!({ "orbit": { key: false } }));
    }

    /// Hidden, all that shows around VRChat's menu `menu`: the one button that brings the rest back. Only the person's own Hide does this, never a page opening: the side
    /// tiles stay while a page is up (OWNER DECISION, Enzo repeatedly, latest 2026-11-13; AGENTS.md, "Owner decisions").
    pub fn way_back(&self, menu: Option<Around>, places: &mut Vec<Placed>) {
        if !self.hidden_for(menu) {
            return;
        }
        match menu {
            Some(Around::Wheel) if self.takeover.is_none() => {
                places.clear();
                places.extend(zones::wheel_show(self.peek_client));
            }
            Some(Around::QuickMenu) if self.takeover.is_none() => {
                places.clear();
            }
            _ => {}
        }
    }

    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Keeps a part that leaves the menu, for the next opening. One for a zone: the platform has one overlay or window for a zone, which holds the picture of the part last
    /// shown there. Its pictures of the gallery go as they went (they are let go with the sheet); what plays's stays, so that the part need not paint for it again.
    fn rest(&mut self, mut panel: Panel) {
        let art = self.art.as_ref().map(|(key, _)| key.as_str());
        let thumb = self.share_thumb.as_ref().map(|(key, _)| key.as_str());
        panel.pictures.retain(|key, _| panel.zone != Zone::Takeover && (art == Some(key.as_str()) || thumb == Some(key.as_str())));
        self.rested.retain(|r| r.panel.zone != panel.zone);
        self.rested.push(Rested { panel, since: Instant::now() });
        self.hold_at_most(RESTS_HOLD);
    }

    /// Lets go of the parts kept longest until the accounted storage is at most `bytes`, including when the newest part alone exceeds the budget.
    fn hold_at_most(&mut self, bytes: usize) {
        let mut held: usize = self.rested.iter().map(|r| r.panel.bytes()).sum();
        while held > bytes && !self.rested.is_empty() {
            // In the order they were kept: the first is the one kept longest.
            held -= self.rested.remove(0).panel.bytes();
            // Told to the paint worker at the next turn, when every part is in its place again: one on its way from the menu to those kept is in neither now.
            self.some_went = true;
        }
    }

    /// A part for `placed`: the one kept from an earlier opening when it is the same part of the same size ([`Panel::wake`]), a new one otherwise. A part kept of another size
    /// goes: the platform's picture for its zone is replaced now.
    fn part(&mut self, placed: Placed, order: usize, live: bool) -> Panel {
        let uses_shell = !matches!(placed.zone, Zone::Takeover | Zone::SheetBack);
        if let Some(at) = self.rested.iter().position(|r| r.panel.zone == placed.zone) {
            let mut kept = self.rested.remove(at).panel;
            if kept.fits(&placed, self.sharp) {
                let renew_shared = if self.fonts_anew {
                    Some(uses_shell.then(|| self.shell_ctx.get_or_insert_with(super::SharedCtx::new).clone()))
                } else {
                    None
                };
                kept.wake(placed, order, live, renew_shared);
                return kept;
            }
        }
        if uses_shell {
            let shared = self.shell_ctx.get_or_insert_with(super::SharedCtx::new).clone();
            return Panel::new_with_shared(placed, self.sharp, order, live, Some(shared));
        }
        Panel::new(placed, self.sharp, order, live)
    }

    /// Evicts idle sheet/panel caches and font atlases once menus stay closed in VR so idle RAM and VRAM stay minimal.
    pub(crate) fn evict_idle_caches(&mut self, keep_worlds: bool) {
        self.rested.clear();
        self.stage.cache.clear();
        self.stage.retired.clear();
        self.stage.sheet_picture = None;
        if !keep_worlds {
            self.stage.worlds = None;
        }
        if let Some(f) = self.faces.as_mut() {
            f.trim_to(0);
        }
        for r in &mut self.recents.loaded {
            r.image = None;
            r.asked = false;
        }
        self.gun_pictures = None;
        self.avatar_pictures = None;
        self.visit_pictures.clear();
        self.gallery_world_pictures.clear();
        if self.stage.worlds.is_none() {
            self.stage.canvas.renew();
            self.stage.remote_pictures = crate::worlds::Pictures::new(self.stage.canvas.ctx()).within(super::PICTURES_HOLD);
            self.stage.host = MenuHost::with_media(self.stage.canvas.ctx().clone(), self.media.clone()).holding(orbiters_n4n0::MenuHolder::Panels);
            self.stage.painter = page_painter::Painter::with_context(self.stage.px, self.stage.canvas.ctx().clone());
        } else {
            self.stage.canvas.release_sw_buffers();
            self.stage.painter.keep_canvases(Vec::new());
        }
        self.shell_ctx = None;
    }

    /// Lets go of the parts kept for longer than [`RESTS_FOR`]. Every turn, menus up or not: with none kept it does nothing.
    pub fn let_go(&mut self, now: Instant) {
        let kept = self.rested.len();
        let keep = rests_for();
        self.rested.retain(|r| now.saturating_duration_since(r.since) < keep);
        if std::mem::take(&mut self.some_went) || self.rested.len() < kept {
            self.parts_went();
        }
    }

    /// Parts were let go of, and every other is in its place: what the paint worker kept for them goes too, and with the last of all, menus closed, the pictures of the pages seen.
    fn parts_went(&mut self) {
        let there = self.list.iter().chain(&self.takeover).chain(self.rested.iter().map(|r| &r.panel)).map(|p| p.canvas.id).collect();
        self.stage.painter.keep_canvases(there);
        if self.rested.is_empty() && self.is_empty() {
            self.stage.cache.clear();
            self.stage.retired.clear();
            self.stage.sheet_picture = None;
            self.shell_ctx = None;
        }
    }

    /// What its caches hold, in bytes ([`super::held_bytes`]): the pictures of pages lately seen, the parts kept from menus that closed, the parts up, and the textures pages are
    /// drawn with (pictures fetched, and the fonts' atlas).
    pub fn held_bytes(&self) -> Vec<(&'static str, u64)> {
        let pages: usize = self.stage.cache.iter().chain(&self.stage.retired).map(|f| f.bytes()).sum();
        let up: usize = self.list.iter().chain(&self.takeover).map(Panel::bytes).sum();
        vec![("pages", pages as u64), ("resting parts", self.resting().1 as u64), ("parts up", up as u64), ("page textures", super::texture_bytes(&self.stage.painter.ctx)), ("faces", self.faces.as_ref().map_or(0, |f| f.bytes()) as u64)] // i18n: not shown (names in a log)
    }

    /// How many parts are kept from menus that closed, and the bytes they hold.
    pub fn resting(&self) -> (usize, usize) {
        (self.rested.len(), self.rested.iter().map(|r| r.panel.bytes()).sum())
    }

    /// Every part of the menu up, and the sheet's page, leave it.
    fn rest_all(&mut self) {
        let leaving: Vec<Panel> = self.list.drain(..).chain(self.takeover.take()).collect();
        for panel in leaving {
            self.rest(panel);
        }
        if self.fonts_anew && self.list.is_empty() && self.takeover.is_none() {
            self.shell_ctx = None;
        }
    }

    #[cfg(windows)]
    fn video_visibility(&mut self, snap: &Snapshot, from_vr: bool, shown: bool) {
        let status = &snap.video_rec;
        // A first-person video is shown by the capsule at the top of the view (`floating::rec`), not by the camera's tile.
        if status.first_person || status.capsule || status.from_vr != from_vr || status.desktop_badge || !matches!(status.state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording) {
            if !status.desktop_badge && !status.first_person && !status.capsule {
                self.video_last_shown = None;
            }
            return;
        }
        // A visible window can still carry the previous texture while the painter runs
        // or after SteamVR refused its replacement. Only count the submitted indicator.
        let shown = shown && self.all().find(|p| p.zone == Zone::CameraVideo && p.painted)
            .and_then(|p| p.displayed.as_ref()).is_some_and(|facts| {
                facts.camera.video_session == status.session && facts.camera.video_mic == status.mic
                    && matches!(facts.camera.video_state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording)
            });
        if !shown {
            if self.video_last_shown.take().is_some() { self.backend.video_indicator(status.session, 0); }
        } else if self.video_last_shown.is_none_or(|(session, at)| session != status.session || at.elapsed() >= Duration::from_millis(350)) {
            self.video_last_shown = Some((status.session, Instant::now()));
            self.backend.video_indicator(status.session, orbiters_core::clock::now_ns());
        }
    }

    /// Heartbeat for the floating desktop recording badge while recording VRChat's desktop window (`window_mode`).
    #[cfg(any(windows, target_os = "macos"))]
    fn video_badge_visibility(&mut self, snap: &Snapshot, shown: bool) {
        let status = &snap.video_rec;
        if status.from_vr || !status.desktop_badge || !matches!(status.state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording) {
            if status.desktop_badge || status.state == crate::state::VideoRecState::Idle {
                self.video_last_shown = None;
            }
            return;
        }
        if !shown {
            if self.video_last_shown.take().is_some_and(|(session, _)| session == status.session) {
                self.backend.video_indicator(status.session, 0);
            }
        } else if self.video_last_shown.is_none_or(|(session, at)| session != status.session || at.elapsed() >= Duration::from_millis(350)) {
            self.video_last_shown = Some((status.session, Instant::now()));
            self.backend.video_indicator(status.session, orbiters_core::clock::now_ns());
        }
    }

    /// What is open: parts for it in the places `places` gives, or none. Whatever was held lets go.
    pub fn set_open(&mut self, around: Option<Around>, places: Vec<Placed>, snap: &Snapshot) {
        self.sync_hidden(snap);
        if around != self.open {
            self.armed = None;
            self.deleting_state = None;
            // Best look: the menu opens, the helper that plays the background's openings is started now, for the page opened next, and kept while it is up.
            if self.open.is_none() != around.is_none() {
                ground::menu_up(around.is_some());
            }
            // Enzo: a view held in a hand stays, and the menu comes back where it was, to go on through the worlds or the pictures.
            if self.open.is_some() && self.view_taken {
                if let Some(sheet) = self.facts.sheet.filter(|s| matches!(s, Sheet::Worlds | Sheet::Pictures)) {
                    self.resume = Some((sheet, self.facts.sheet_title.clone(), self.facts.gallery_scroll));
                }
            }
            // Persisted hidden mode survives across menu openings until "Show Orbiters" is pressed or a page is explicitly requested: the one of the menu opening.
            self.hidden = self.hidden_for(around);
            self.peek = self.hidden;
            self.facts.hidden = self.hidden;
            self.facts.peek = self.hidden;
            self.share_asking = None;
            self.stop_talking();
            self.facts.pointed = None;
            self.stop_clip();
            self.facts.sheet = None;
            // The menu went: nothing of Worlds' page turns or loads behind it (the desktop's loop no longer calls `follow` with no menu up).
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.set_shown(false);
            }
            // Whatever was held ends, done by nobody: a menu going away is no let-go (OVL2-17).
            self.cancel();
            self.stage.epoch = self.stage.epoch.wrapping_add(1);
            self.stage.painter.cancel_page(self.stage.epoch);
            self.stage.painter.retain_parts(&[]);
            self.stage.sheet_picture = None;
            self.stage.navigation = None;
            self.stage.stale = false;
            self.rest_all();
            self.open = around;
            self.bloom = Bloom::default();
            self.menu_typing = false;
            self.avatars_typing = false;
            self.social.typing = false;
        }
        if self.some_went || !self.rested.is_empty() {
            self.let_go(Instant::now());
        }
        if around.is_none() {
            self.rest_all();
            self.facts.sheet = None;
            return;
        }
        // What has nothing to do now is not there: a Stop with no recording, the camera's scanning corners, its page, its button.
        let mut places: Vec<Placed> = places.into_iter().filter(|p| !p.zone.only_while_needed() || self.needed(p.zone)).collect();
        // Quit everything pressed once (batch 1218 O10): its round button grows outwards into the chain of what closes, its spot kept for the second press.
        if self.armed.is_some_and(|(a, at)| a == Action::QuitAll && at.elapsed() < ARM_FOR) && !snap.quit_all.state.under_way() {
            for p in places.iter_mut().filter(|p| p.zone == Zone::QmQuit) {
                p.rect = panels::quit_expand::grown(p.rect, p.unit, snap.virtual_desktop_active);
            }
        }
        let live = !snap.settings.reduce_motion;
        // OWNER DECISION, DO NOT REMOVE: the Quick Menu's side tiles (the wing, or the strip in that layout, its caption and Stop) STAY while a page is open, on either
        // hand, to see and to point at. Enzo asked for this repeatedly (2026-11-09; again 2026-11-13: "I asked multiple time to make the side tiles on the quick menu stay
        // even when a page is open"); 2026-11-11's F8 had them go and is overruled. They stand off the page (`vr::clear_of_sheet`), and pressing the open tool's tile
        // closes its page. See AGENTS.md, "Owner decisions". Tests: `flows::the_side_tiles_stay_while_a_page_is_up`, `vr::tests::side_tiles_stay_beside_a_page`.
        // Opened from the wheel, the sheet is all that shows: the ring's cut-off cells would stick out from under it (those are not the Quick Menu's side tiles).
        // Around VRChat's camera its tiles stay: what it reads is beside them.
        if self.takeover.is_some() && around == Some(Around::Wheel) {
            places.clear();
        }
        // In hidden mode with no sheet open, only the "Show Orbiters" pill is drawn around VRChat's menu.
        if self.hidden && self.takeover.is_none() {
            match around {
                Some(Around::QuickMenu) => places.clear(),
                Some(Around::Wheel) => {
                    // Only its Show, bent along the top of VRChat's wheel (batch 1213).
                    places.retain(|p| p.zone == Zone::WheelHide && zones::is_wheel_show(p));
                    if places.is_empty() {
                        places.extend(zones::wheel_show(self.peek_client));
                    }
                }
                _ => {}
            }
        }
        let back = self.takeover.is_some().then_some(self.back_place).flatten();
        // The "Show Orbiters" pill sits above the top-right of VRChat's Quick Menu group (never over any VRChat surface),
        // present whenever a sheet is open (ready to show on Hide) or whenever the Quick Menu opens in hidden mode.
        let peek = if back.is_some() || (self.hidden && around == Some(Around::QuickMenu)) {
            self.peek_placed()
        } else {
            None
        };
        // In a headset All tools' status and usage pills float over its top edge, out of its head (batch 1205): placed from the head, as the way back is.
        let corner = back.and_then(|back| corner_placed(&self.facts, back));
        // On the desktop VRChat lights what lies under the pointer, sheet or no sheet. Where the wing leaves the row under its tabs free.
        let band = self.hint_place.filter(|_| back.is_some() && around == Some(Around::QuickMenu) && self.facts.desktop && !places.iter().any(|p| p.zone == Zone::QmStrip));
        let places: Vec<Placed> = places.into_iter().chain(back).chain(band).chain(corner).chain(peek).collect();
        // The page itself first: the head and the band below are placed from where it goes.
        self.follow_page_place();
        // Moved or another size: the parts of a size stay as they are, those changed are made anew.
        let unchanged = self.list.len() == places.len() && self.list.iter().zip(&places).all(|(a, b)| a.placed == *b);
        if !unchanged {
            let first = self.list.is_empty();
            // Best look: the background plays its opening as the menu opens with a sheet (not as a sheet is only moved or sized).
            if !self.list.iter().any(|p| p.zone == Zone::SheetBack) && places.iter().any(|p| p.zone == Zone::SheetBack) {
                ground::replay();
            }
            let mut old: Vec<Panel> = std::mem::take(&mut self.list);
            let mut list = Vec::with_capacity(places.len());
            for (i, placed) in places.into_iter().enumerate() {
                if let Some(at) = old.iter().position(|p| p.zone == placed.zone && p.placed.rect.size() == placed.rect.size()) {
                    let mut kept = old.swap_remove(at);
                    kept.placed = placed;
                    list.push(kept);
                } else {
                    // The first parts of an opening come in one after the other; one that joins them later is there at once.
                    let (order, live) = if first { (i, live) } else { (0, false) };
                    let mut part = self.part(placed, order, live);
                    // A sheet coming out of what was pressed: its own parts (its back and head, the pills over it) come with its page, on the page's spring: one
                    // thing, not a page landing on a back already there. A sheet nothing was pressed for comes as it did: these at once, its page on its spring.
                    if matches!(placed.zone, Zone::SheetBack | Zone::SheetHint | Zone::SheetCorner | Zone::SheetPeek) {
                        if let Some(page) = self.takeover.as_ref().filter(|page| page.appear.morph().is_some()) {
                            part.appear = page.appear;
                        }
                    }
                    list.push(part);
                }
            }
            self.list = list;
            // What this opening no longer shows may come back in it, or in the next.
            for panel in old {
                self.rest(panel);
            }
        }
        // In hidden mode only the "Show Orbiters" pill is shown; otherwise SheetPeek stays hidden.
        let hidden = self.hidden || self.peek;
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            if hidden {
                panel.shown = matches!(panel.zone, Zone::SheetPeek | Zone::WheelHide);
            } else if panel.zone == Zone::SheetPeek {
                panel.shown = false;
            }
        }
        // The Quick Menu again, with a view still in a hand: where it was.
        if around == Some(Around::QuickMenu) && self.takeover.is_none() {
            match self.resume.take().filter(|_| self.view_taken && !self.hidden) {
                Some((sheet, title, scroll)) => self.open_again(sheet, &title, scroll, snap),
                None => {}
            }
        }
    }

    /// A sheet as it was left.
    fn open_again(&mut self, sheet: Sheet, title: &str, scroll: f32, snap: &Snapshot) {
        self.open_sheet(sheet, title, snap);
        (self.facts.gallery_scroll, self.gallery_to) = (scroll, scroll);
        if sheet == Sheet::Worlds {
            let layout = self.stage.host.menu.layout;
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.open_panel(layout);
            }
        }
    }

    /// Enzo: the wheel's keys show only while Alt is held.
    pub fn set_key_caps(&mut self, on: bool) {
        if self.key_caps != on {
            self.key_caps = on;
            for panel in self.list.iter_mut().filter(|p| p.zone.ring().is_some()) {
                panel.dirty = true;
            }
        }
    }

    /// Opens `sheet` on the sheet, with `title`.
    /// Drop pressed where no card can be dropped (batch 1129 D): while the avatar worn is not known yet, it says so; on one
    /// known without N4N0 (or with one from before the link card), the way to add it opens: Unity projects in Orbiters' window,
    /// where Add N4N0 puts it on the avatar. Nothing is marked copied (F3).
    fn drop_refused(&mut self, snap: &Snapshot) {
        self.drop_sent = None;
        let why = panels::DropWhy::of_status(false, &snap.n4n0);
        let host = &mut self.stage.host;
        if why.greyed() {
            self.backend.show_page("projects");
            host.menu.notice = Some(mark("Opened on the computer").into());
        } else {
            host.menu.notice = Some(why.says().to_string());
        }
        // Said in the caption too, on every page that has a Drop (batch 1213: All tools' Drop link had no line of its own).
        self.drop_said(tr(DROP_TITLE), why.says());
    }

    /// Play on hand player (batch 1214, updated b1219): disabled when the worn avatar lacks N4N0's hand player (or is not yet
    /// confirmed); in VR (`self.worlds_here`) it plays strictly on the avatar's hand screen and NEVER falls back to the desktop window.
    fn play_on_hand_player(&mut self, snap: &Snapshot, video_id: &str, title: &str) {
        let why = crate::hand_player::PlayerWhy::of_status(snap.vrchat.running, &snap.n4n0);
        if why.greyed() {
            // Disabled: never route to the desktop window or Unity projects when the avatar cannot play on hand player.
            return;
        }
        if self.worlds_here {
            if snap.n4n0.player && crate::hand_player::SUPPORTED {
                // In a headset, on an avatar with the hand player: it plays over the avatar's screen. Pressed again on what plays, it closes.
                if snap.n4n0.hand.as_ref().is_some_and(|h| h.video == video_id) {
                    self.hand_close_asked = true;
                    self.drop_said(tr("Hand player"), tr("Closed."));
                } else {
                    self.hand_asked = Some((video_id.to_string(), title.to_string()));
                    self.drop_said(tr("Play on hand player"), tr("Playing on your avatar's screen."));
                }
            }
        } else if crate::hand_player::SUPPORTED {
            self.backend.show_page(&crate::hand_player::page_asking(video_id, title));
            self.drop_said(tr("Play on hand player"), tr("Playing in Orbiters' window."));
        }
    }

    /// What a Drop in world came to, in the caption for a while.
    fn drop_said(&mut self, title: &str, line: &str) {
        self.facts.note = Some((title.to_string(), line.to_string()));
        self.note.until = Some(Instant::now() + NOTE_FOR);
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
    }

    /// Before a card is asked of the avatar: Orbiters' own OSC off, or VRChat known to be stopped, nothing can reach it, and that is said instead.
    /// Whatever an earlier Drop was waiting for is no longer followed: this press is what the caption answers.
    fn drop_blocked(&mut self, snap: &Snapshot) -> bool {
        if snap.osc.enabled && snap.vrchat.running {
            return false;
        }
        self.drop_sent = None;
        if !snap.osc.enabled {
            self.drop_said(tr("OSC is off in Orbiters"), tr("Turn on OSC in Orbiters' Settings to drop cards in the world."));
        } else {
            self.drop_said(tr("No card came out"), tr("VRChat is not running."));
        }
        true
    }

    /// A card was asked of the avatar's N4N0 for `link`: what comes of it is said ([`Panels::follow_drop`]). Only a card put out after this press
    /// answers it, never the one already out.
    fn drop_asked(&mut self, link: String, snap: &Snapshot) {
        let after = snap.n4n0.card.as_ref().map_or(0, |card| card.serial);
        self.drop_sent = Some(DropSent { link, at: Instant::now(), after });
    }

    /// What became of the card asked for: out, out where VRChat may not see it (its OSC sends nothing), or none came out in time. Batch 1213 (Enzo: "I clicked the
    /// 'drop in world' button [...] and nothing happened"): Drop never ends in silence.
    /// Said only as far as it went (CT5): the card put out by this Drop (a later one than the card out at the press, with its link) and sent to
    /// VRChat; "in the world" only while VRChat is heard from now, else that VRChat sends nothing. VRChat does not answer an avatar parameter set
    /// over OSC, so nothing better than its recent traffic is known.
    fn follow_drop(&mut self, snap: &Snapshot, now: Instant) {
        let Some(DropSent { link, at, after }) = self.drop_sent.as_ref() else { return };
        if snap.n4n0.card.as_ref().is_some_and(|card| card.link == *link && card.serial > *after && card.out_sent) {
            self.drop_sent = None;
            if !snap.osc.heard_lately {
                self.drop_said(tr("The card is out, but VRChat sends nothing"), tr("If it does not show, turn on OSC in VRChat: Action Menu, Options, OSC."));
            } else {
                self.drop_said(tr("Dropped in the world"), tr("Grab the card to copy its link."));
            }
        } else if now.saturating_duration_since(*at) >= DROP_WAIT {
            self.drop_sent = None;
            self.drop_said(tr("No card came out"), tr("The avatar's N4N0 did not take it. Try again in a moment."));
        }
    }

    /// The sheet's page to be drawn again (something on it changed).
    fn dirty_takeover(&mut self) {
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
        }
    }

    /// Public Avatars' list back to its top (another search, another filter).
    fn avatars_to_top(&mut self) {
        self.facts.gallery_scroll = 0.0;
        self.gallery_to = 0.0;
        self.throw = 0.0;
        self.dirty_takeover();
    }

    fn open_sheet(&mut self, sheet: Sheet, title: &str, snap: &Snapshot) {
        let Some(place) = self.takeover_place else { return };
        // Any explicit request to open an Orbiters page leaves hidden mode and counts as Show.
        if self.hidden || self.peek {
            self.set_hidden(false);
        }
        // N4N0's conversation in Social is the old Ask page (batch 1202): the service hears it open and close.
        let ask_enter = sheet == Sheet::Social && self.social.open == panels::SocialKey::N4n0 && !self.ask_open;
        if self.ask_open && !(sheet == Sheet::Social && self.social.open == panels::SocialKey::N4n0) { self.stop_talking(); }
        self.stop_clip();
        self.keep_screen();
        // Choosing a picture for Social's message ends with any other screen (Back from it included): Pictures opened later is the gallery again.
        if sheet != Sheet::Pictures {
            self.social_picking = false;
        }
        // A star's list is of the page it was opened on.
        self.favorite_choice = None;
        self.size_stage(&place);
        if self.worlds_here && self.stage.worlds.is_none() {
            self.stage.worlds = Some(Worlds::alone_with_textures(self.stage.canvas.ctx().clone(), self.stage.canvas.textures.clone()));
            self.stage.worlds.as_mut().unwrap().snapshot_mode(self.stage.async_pages);
        }
        self.stage.epoch = self.stage.epoch.wrapping_add(1);
        self.stage.painter.cancel_page(self.stage.epoch);
        self.stage.sheet_picture = None;
        self.stage.navigation = None;
        self.stage.restore = true;
        let prev_sheet = self.facts.sheet;
        self.facts.sheet = Some(sheet);
        // Best look: the background plays its opening as a page opens.
        ground::replay();
        if crate::controller::vrchat_cache::HERE {
            if snap.quick_clean.state == crate::parts::quick_clean::State::Unknown && !self.free_space_measure_asked && !cfg!(test) {
                self.free_space_measure_asked = true;
                self.backend.quick_clean(crate::parts::quick_clean::Ask::Measure);
            }
            self.refresh_free_space_bytes(snap);
        }
        if (prev_sheet == Some(Sheet::FreeSpace)) != (sheet == Sheet::FreeSpace) {
            for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetCorner) {
                panel.dirty = true;
            }
        }
        if sheet == Sheet::Menu {
            self.menu_typing = true;
        }
        if sheet != Sheet::PublicAvatars {
            self.avatars_typing = false;
        }
        if ask_enter {
            self.backend.n4n0(N4n0Command::AskPage { open: true });
            self.ask_open = true;
        }
        self.facts.sheet_title = title.to_string();
        // As it was left, whichever way this comes back to it.
        let kept = self.kept.get(&(sheet, title.to_string())).copied().unwrap_or_default();
        self.facts.gallery_scroll = kept.scroll;
        self.gallery_to = kept.scroll;
        self.throw = 0.0;
        self.facts.opened = None;
        self.facts.view_full = false;
        self.recents.big = None;
        // What was taken since shows when it opens.
        if sheet == Sheet::Pictures {

            if let Some(n) = kept.opened {
                self.open_tile(n, snap);
            }
        }
        if self.takeover.is_none() {
            let live = !snap.settings.reduce_motion;
            let middle = self.back_place.map_or(place.rect.center(), |back| back.rect.center());
            let mut page = self.part(place, 0, live);
            // Opened by a press: the sheet comes out of the tile or the button pressed. Its own parts take the page's spring as they join it (`sync`).
            if let Some(from) = self.pressed_at.filter(|_| live) {
                page.appear = Appear::out_of(from, middle);
            }
            self.takeover = Some(page);
        }
        self.stage.host.dirty = true;
        // All tools says where you were lately, and shows what the world's player has.
        if sheet == Sheet::All {
            let host = &mut self.stage.host;
            let picture = host.menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url));
            host.effects(vec![Effect::Instances], snap, &self.backend);
            if let Some(id) = picture {
                host.effects(vec![Effect::Thumbnails(vec![id])], snap, &self.backend);
            }
        }
        if sheet == Sheet::Instances {
            let host = &mut self.stage.host;
            host.effects(vec![Effect::Instances], snap, &self.backend);
            // The worlds' stars: the VRChat account's favorites (read at most once a minute), and only what is pressed from now on is said.
            self.favorite_said = snap.world_favorites.said.as_ref().map(|s| s.id);
            self.backend.world_favorites_read();
        }
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
            panel.hover = None;
            if self.stage.async_pages { panel.items.clear(); } else { panel.items = panels::sheet_items(sheet, &self.facts); }
        }
        for panel in &mut self.list {
            panel.dirty = true;
        }
        self.stage.canvas.invalidate();
    }

    /// The sheet's page drawn at the size of `place`: its canvas of that many pixels from now on (its interface, the textures it already sent and all that its pages
    /// hold, kept), and what was painted at another size let go. A canvas made anew with the old interface lacked those textures, which an interface sends once: back
    /// at a size it had drawn at before (no new fonts to send), the page was painted with nothing on it (L-fullscreen-resize).
    fn size_stage(&mut self, place: &Placed) {
        let size = place.rect.size() * self.sharp;
        let px = [size.x.round() as u32, size.y.round() as u32];
        if self.stage.px != px {
            self.stage.canvas.resize(px[0], px[1], px[0] as f32 / layout::WIDTH as f32);
            self.stage.px = px; self.stage.cache.clear(); self.stage.presented = None; self.stage.presented_scene = None;
        }
    }

    /// The page up goes where the sheet goes now ([`Panels::takeover_place`]). On the desktop that place follows VRChat's window: in full screen, maximised, dragged
    /// to another size or onto another screen, the page's head (a part like the others) followed at once, and the page itself stayed at the size and place it was
    /// opened at, drawn small in a corner with the new head over an empty body (Enzo, 2026-11-15, L-fullscreen-resize). Moved, it only moves; of another size, it is
    /// drawn again at that size, from what it holds (the page, its scroll, the world chosen, what is open on it), and shows only once that picture is there, in the
    /// same turn as its new head: never at the old size over the new layout.
    fn follow_page_place(&mut self) {
        let (Some(place), Some(page)) = (self.takeover_place, self.takeover.as_mut()) else { return };
        if page.placed == place {
            return;
        }
        if page.fits(&place, self.sharp) {
            page.placed = place;
            return;
        }
        let mut fresh = Panel::new(place, self.sharp, 0, false);
        // Its pictures' textures are the stage's, which stays: nothing is loaded again.
        fresh.pictures = std::mem::take(&mut page.pictures);
        fresh.shown = page.shown;
        self.takeover = Some(fresh);
        self.size_stage(&place);
        // What was being painted, or kept, at the old size is not shown.
        self.stage.epoch = self.stage.epoch.wrapping_add(1);
        self.stage.painter.cancel_page(self.stage.epoch);
        self.stage.sheet_picture = None;
        self.stage.restore = true;
        self.stage.stale = false;
        self.stage.host.dirty = true;
        self.stage.canvas.invalidate();
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.repaint();
        }
        for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
            back.dirty = true;
        }
    }

    /// What is being said ends with its page: nobody should be listened to with no sign of it.
    fn stop_talking(&mut self) {
        if std::mem::take(&mut self.ask_open) { self.backend.n4n0(N4n0Command::AskPage { open: false }); }
        if std::mem::take(&mut self.talking) {
            // The press held as the person saw it: another one's sentence goes on (verify4-r21 P9).
            let press = self.ask_press.take().or(self.facts.talk_press);
            self.backend.n4n0(N4n0Command::Talk { down: false, stamp: None, press });
        }
    }

    /// What a press in a list turned out to press, now it was let go without moving: once, whether a menu is still up or not.
    pub fn run_pending(&mut self, snap: &Snapshot) {
        while let Some((action, facts)) = self.earned.pop_front() {
            let current = std::mem::replace(&mut self.pressed_facts, facts);
            crate::usage::press(&usage_name(&action));
            self.act(action, snap, &mut Pressed::default());
            self.pressed_facts = current;
        }
        if let Some(action) = self.pressed_late.take() {
            crate::usage::press(&usage_name(&action));
            self.act(action, snap, &mut Pressed::default());
            self.pressed_facts = None;
        }
    }

    /// The action a let-go earned and not yet run goes to the queue with its facts, before a new press or let-go takes their place.
    fn keep_earned(&mut self) {
        if let Some(action) = self.pressed_late.take() {
            self.earned.push_back((action, self.pressed_facts.take()));
        }
    }

    fn close_sheet(&mut self) {
        self.deleting_state = None;
        self.stop_clip();
        // A menu page on the sheet no longer shows: the scanner and the friends it held are let go (MENU-8).
        if matches!(self.facts.sheet, Some(Sheet::Menu | Sheet::Results)) {
            self.stage.host.let_go(&self.backend);
        }
        self.stage.epoch = self.stage.epoch.wrapping_add(1);
        self.stage.painter.cancel_page(self.stage.epoch);
        self.stage.sheet_picture = None;
        self.stage.navigation = None;
        self.stage.stale = false;
        // What a let-go already earned stays to run once (verify-vr); a hold not let go ends.
        self.drag = None;
        self.favorite_choice = None;
        self.stop_talking();
        self.keep_screen();
        self.trail.clear();
        if let Some(page) = self.takeover.take() {
            self.rest(page);
        }
        self.facts.sheet = None;
        self.facts.sheet_title.clear();
        let (stay, leave): (Vec<Panel>, Vec<Panel>) = std::mem::take(&mut self.list).into_iter().partition(|p| !matches!(p.zone, Zone::SheetBack | Zone::SheetHint | Zone::SheetCorner));
        self.list = stay;
        for panel in leave {
            self.rest(panel);
        }
        for panel in &mut self.list {
            panel.dirty = true;
        }
        self.menu_typing = false;
        self.avatars_typing = false;
        self.social.typing = false;
    }

    /// What opens a screen of the sheet, for the way back. What brought them there is what brings them back: everything else about it is kept by [`Panels::keep_screen`].
    fn opens_a_screen(action: Action) -> bool {
        matches!(action, Action::Worlds | Action::All | Action::Pictures | Action::Talk | Action::Settings | Action::Page(_) | Action::WorldInfo(_) | Action::SocialWorld(..) | Action::VideoHistory | Action::AvatarGun | Action::PublicAvatars | Action::Social | Action::SocialOpen(_))
    }

    /// Before leaving a screen, or showing another of the same name: what it has.
    fn keep_screen(&mut self) {
        let Some(sheet) = self.facts.sheet else { return };
        let page = matches!(sheet, Sheet::Menu | Sheet::Results).then_some(self.stage.host.menu.page);
        self.kept.insert((sheet, self.facts.sheet_title.clone()), Kept { scroll: self.gallery_to, opened: self.facts.opened });
        if let Some(page) = page {
            self.kept_pages.insert(self.facts.sheet_title.clone(), page);
        }
    }

    /// The head's Back: to the last screen, or within this one when it went further. Enzo: "a consistent back button on every page that will take us to the last screen".
    fn go_back(&mut self, snap: &Snapshot, out: &mut Pressed) {
        // Within what shows, first: a star's list over the page.
        if self.favorite_choice.take().is_some() {
            self.dirty_takeover();
            return;
        }
        if self.facts.opened.is_some() {
            self.act(Action::PictureBack, snap, out);
            return;
        }
        if self.facts.sheet == Some(Sheet::Pictures) && self.recents.set.is_some() {
            self.recents.set = None;
            self.facts.gallery_set = None;
            self.facts.gallery_scroll = 0.0;
            self.gallery_to = 0.0;
            self.gallery_dirty();
            return;
        }
        match self.facts.sheet {
            Some(Sheet::Menu | Sheet::Results) if self.page_root.is_some_and(|root| root != self.stage.host.menu.page) => {
                let host = &mut self.stage.host;
                let effects = host.press(Target::Back);
                host.effects(effects, snap, &self.backend);
                return;
            }
            Some(Sheet::Worlds) => {
                if self.stage.worlds.as_mut().is_some_and(|w| w.back_within()) {
                    return;
                }
            }
            _ => {}
        }
        // The screen before, as it was left; one that cannot show now (Worlds in 3D gone, Ask N4N0 switched off) or is this very one is passed over.
        // Only with none before does the page close.
        let here = self.screen();
        self.going_back = true;
        while let Some(screen) = self.trail.pop() {
            self.act(screen, snap, out);
            if self.screen().is_some_and(|now| Some(&now) != here.as_ref()) {
                break;
            }
        }
        self.going_back = false;
        if self.screen() == here {
            self.close_sheet();
        }
        self.navigated = true;
    }

    /// A page of N4N0's menu on the sheet, as it was left, or from its Home as the menu starts there.
    /// Share to … for the 3D picture of folder `dir`, from its tile (batch 1201 B): N4N0's History on the sheet, then its friends to
    /// choose as soon as History lists it ([`orbiters_n4n0_core::menu::Menu::share_folder`]). Nothing goes before the person's Share.
    fn share_capture(&mut self, dir: &std::path::Path, snap: &Snapshot) {
        self.open_page(Target::History, snap);
        let folder = dir.to_string_lossy().into_owned();
        let host = &mut self.stage.host;
        let effects = host.menu.share_folder(&folder);
        host.effects(effects, snap, &self.backend);
        host.dirty = true;
    }

    /// The VR sandbox's `type <words>` (batch 1213): a search on N4N0's YouTube page as its keyboard's letters then Search ask
    /// for it, only while a page of the menu is up. Whether a search was asked.
    pub(super) fn sandbox_search(&mut self, words: &str, snap: &Snapshot) -> bool {
        if self.facts.sheet != Some(Sheet::Menu) {
            return false;
        }
        let host = &mut self.stage.host;
        let effects = host.menu.search_for(words);
        let asked = !effects.is_empty();
        host.effects(effects, snap, &self.backend);
        host.dirty = true;
        asked
    }

    fn open_page(&mut self, target: Target, snap: &Snapshot) {
        let title = page_title(target);
        // Where the person was has a sheet of its own here, on the menu's own list and invites. Smoothing has too: its
        // page on the menu has the avatar screen's fixed choices, and here there is room for sliders in milliseconds.
        if target == Target::Instances {
            self.open_sheet(Sheet::Instances, mark("Instances"), snap);
        } else if target == Target::Microphones {
            self.open_sheet(Sheet::Mics, title, snap);
            self.mic_meters.get_or_insert_with(crate::audio_devices::Meters::start);
            return;
        } else if target == Target::Tracking {
            self.open_sheet(Sheet::Tracking, title, snap);
        } else {
            self.open_sheet(Sheet::Menu, title, snap);
            if target == Target::YouTube {
                self.history.look_now();
                self.history_asked = None;
            }
        }
        let kept = self.kept_pages.get(title).copied();
        let host = &mut self.stage.host;
        // What the page left held is let go (MENU-8: the scanner of a QR code sheet left for another page).
        let effects = host.menu.close();
        host.effects(effects, snap, &self.backend);
        host.open(snap);
        // Its own way back is the sheet's head.
        host.menu.back_on_the_sheet = true;
        // The scanner's camera starts with a press, and what shows of a home is no place to come back to.
        match kept.filter(|page| !matches!(page, Page::Home | Page::More | Page::Qr) && target != Target::Qr) {
            Some(page) => {
                let effects = host.press(target);
                host.effects(effects, snap, &self.backend);
                self.page_root = Some(host.menu.page);
                host.menu.page = page;
                host.dirty = true;
            }
            None => {
                let effects = host.press(target);
                host.effects(effects, snap, &self.backend);
                self.page_root = Some(host.menu.page);
            }
        }
    }

    /// Follows the service's state: the parts' facts, recent captures, what is on the sheet.
    /// What stopped a 3D picture: said whether a menu is up or not, as with the camera open none can be.
    pub fn follow_note(&mut self, snap: &Snapshot) {
        let now = Instant::now();
        self.follow_drop(snap, now);
        let mut said = self.note.follow(&snap.n4n0.photo_note, now);
        // Several VRChats on this computer: the camera to open is the one pictures are taken in, named.
        if let (Some(Some((title, _))), Some(target)) = (said.as_mut(), snap.vrchat.several_target()) {
            if title.as_str() == tr("Open VRChat's camera first") {
                *title = tr!("Open the camera in {who}'s VRChat first", who = crate::controller::vrchats::who(target));
            }
        }
        // The flight's end, which nothing else says: the camera just stops.
        let flying = snap.capture.photo_3d && !matches!(snap.capture.state, CaptureState::Idle);
        if self.was_flying && !flying {
            // Only a picture of people asks the person to stay still: one of the world is taken without them.
            let moved = self.stillness.take().filter(|_| self.facts.picture_mode == Some(orbiters_n4n0_core::menu::PhotoMode::People));
            said = Some(Some(flight_words(snap.capture.error.as_deref(), moved)));
            self.note.until = Some(now + NOTE_FOR);
        }
        self.was_flying = flying;
        if let Some(note) = said {
            self.facts.note = note;
            for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                panel.dirty = true;
            }
        }
    }

    /// The mouse's wheel, in notches, up positive: moves the sheet's list, when it has one. At its end it gives a little.
    pub fn wheel(&mut self, notches: f32) {
        if self.facts.sheet == Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.wheel_alone(notches);
            }
        }
        if let (Some(view), Some(_)) = (&self.sheet_view, self.facts.opened) {
            view.zoom(notches);
        }
        if let Some(sheet) = self.facts.sheet.filter(|_| self.facts.opened.is_none() && self.facts.sheet != Some(Sheet::Worlds)) {
            let max = panels::max_scroll(sheet, &self.facts);
            // A throw under way gives way: the wheel's place is from where the list is now (verification of b1208, W2).
            self.throw = 0.0;
            let (to, kick) = list_scroll::wheel(self.gallery_to, notches, max, self.elastic, |to| panels::snap_scroll(sheet, &self.facts, to));
            self.gallery_to = to;
            self.wheel_bounce = kick.unwrap_or(0.0);
        }
    }

    /// A trackpad's scroll, by `by` of the page's units (the fingers' own way: down shows what is above): the list goes with the fingers one to one, then with macOS's own
    /// momentum, and nothing of ours on top (no steps, no easing, no rows to come to rest on), as a page in Safari. Fingers laid on it again stop it where it is. Past its ends it
    /// gives as Apple's rubber band does, and let go there, or carried into an end by the momentum, it goes past in proportion to its speed and springs back, the rest of the
    /// momentum ignored ([`elastic`]). A mouse's wheel keeps [`Panels::wheel`]'s steps; this is what a Mac's trackpad gives (Windows gives notches). No part of a page scrolls
    /// sideways: what the fingers do across is nothing.
    /// What took it, or why nothing did ([`elastic::Intake`]).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn scroll_precise(&mut self, by: Vec2, how: Scrolled, now: Instant) -> Took {
        if self.trackpad_sheet != self.facts.sheet {
            self.scroller.forget();
            self.trackpad_sheet = self.facts.sheet;
        }
        let Some(sheet) = self.facts.sheet else { return Took::Dropped(Dropped::NoPage) };
        if sheet == Sheet::Worlds {
            return self.stage.worlds.as_mut().map_or(Took::Dropped(Dropped::PageDoesNotScroll), |worlds| Took::By(worlds.scroll_points(by.y, how, now)));
        }
        if self.facts.opened.is_some() {
            return match &self.sheet_view {
                Some(view) => {
                    if how != Scrolled::Over {
                        view.zoom(by.y / PRECISE_PER_NOTCH);
                    }
                    Took::By(Surface::Picture)
                }
                None => Took::Dropped(Dropped::PictureShown),
            };
        }
        let Some(surface) = list_surface(sheet) else {
            self.scroller.forget();
            return Took::Dropped(Dropped::PageDoesNotScroll);
        };
        self.scroller.on(surface);
        // The button pressed on the list has it: the trackpad's fingers (a thumb resting on a MacBook's while its button is pressed says MayBegin, and Cancelled when it
        // lifts) neither hold it, nor stop its throw, nor take it back afterwards.
        let span = Span { max: panels::max_scroll(sheet, &self.facts), length: panels::list_length(sheet, &self.facts), elastic: self.elastic };
        let (to, throw) = match self.scroller.event(self.facts.gallery_scroll, -by.y, how, span, self.drag.is_some(), now) {
            Moved::Nothing if self.drag.is_some() => return Took::Dropped(Dropped::ButtonHolds),
            Moved::Nothing => return Took::By(surface),
            Moved::To(to) => (to, 0.0),
            Moved::Bounce(to, speed) => (to, speed),
        };
        self.throw = throw;
        self.gallery_to = to.clamp(0.0, span.max);
        if to != self.facts.gallery_scroll {
            self.facts.gallery_scroll = to;
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        Took::By(surface)
    }

    /// A trackpad's end (its fingers lifted, or its momentum's end) read in a turn the mouse was not ours: handed on with nothing in it all the same, so that a list past its
    /// end is let go whatever window the gesture's last events went to. What took it, or why nothing did (anything but an end: the mouse was not ours).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn scroll_ended_away(&mut self, how: Scrolled, now: Instant) -> Took {
        if !matches!(how, Scrolled::Lifted | Scrolled::Over) {
            return Took::Dropped(Dropped::MouseNotOurs);
        }
        if self.facts.sheet == Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.scroll_ended_away();
            }
        } else {
            self.scroller.ended_away();
        }
        self.scroll_precise(Vec2::ZERO, how, now)
    }

    /// How many pixels of the game's picture one of the page's own units is: the page is [`layout::WIDTH`] of them across its place (704 of the menu's units), what a
    /// trackpad's points are turned into for its list to go one to one with the fingers. (The menu's unit, [`Placed::unit`], took a list 0.69 of the way.)
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn page_unit(&self) -> Option<f32> {
        self.takeover_place.map(|p| p.rect.width() / layout::WIDTH as f32)
    }

    /// The button holds a list of the page: it follows the pointer wherever it goes, off its page and over the other parts too, until let go ([`desk_shared::hit`]).
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub fn holds_list(&self) -> bool {
        self.drag.is_some()
    }

    /// The sheet's list (Worlds' own on Worlds) stretched `past` its start by fingers that hold it still and are heard of no more, as a test forces it: the trackpad
    /// still says it holds the list, nothing is thrown, nothing of the page is to paint; only the last guard can let it go.
    #[cfg(test)]
    pub fn held_stretched_for_test(&mut self, past: f32, now: Instant) {
        match (self.facts.sheet, self.stage.worlds.as_mut()) {
            (Some(Sheet::Worlds), Some(worlds)) => worlds.held_stretched_for_test(past, now),
            (Some(sheet), _) => {
                self.scroller.on(list_surface(sheet).expect("a list"));
                self.trackpad_sheet = self.facts.sheet;
                (self.facts.gallery_scroll, self.gallery_to, self.throw) = (-past, 0.0, 0.0);
                self.scroller.held_unheard_for_test(-past, now);
            }
            _ => panic!("no page"),
        }
    }

    /// The button holds a list, the sheet's or Worlds' own (a press on it that may be a drag): let go only by the button, so a button let go off our windows lets go of it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn button_holds_a_list(&self) -> bool {
        self.drag.is_some() || (self.facts.sheet == Some(Sheet::Worlds) && self.stage.worlds.as_ref().is_some_and(|w| w.holds_list()))
    }

    /// A list moves by itself or under a trackpad's fingers (a trackpad's scroll and its momentum, a throw, a wheel glide,
    /// a drag, or a bounce at its end): its page is drawn at each of the display's frames.
    pub fn gliding(&self) -> bool {
        let past = self.facts.sheet.is_some_and(|sheet| {
            let x = self.facts.gallery_scroll;
            x < 0.0 || x > panels::max_scroll(sheet, &self.facts)
        });
        let wheel_glide = self.facts.sheet.is_some() && (self.gallery_to - self.facts.gallery_scroll).abs() >= 0.5;
        self.scroller.holds()
            || self.throw != 0.0
            || self.drag.is_some()
            || wheel_glide
            || past
            || (self.facts.sheet == Some(Sheet::Worlds) && self.stage.worlds.as_ref().is_some_and(|w| w.gliding()))
    }

    /// True while any sheet list, tab pill slide, or panel appear spring is actively animating (drives adaptive display-rate pacing).
    pub fn animating(&self) -> bool {
        self.gliding()
            || self.wheel_bounce != 0.0
            || self.facts.tab_slide.is_some()
            || self.list.iter().chain(self.takeover.iter()).any(|p| p.shown && !p.appear.settled())
    }

    /// A 3D picture waits for VRChat's camera.
    pub fn picture_waiting(&self) -> bool {
        self.facts.picture_wait.is_some()
    }

    /// The gallery's page paints again.
    fn gallery_dirty(&mut self) {
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
            panel.hover = None;
        }
        for panel in &mut self.list {
            panel.dirty = true;
        }
    }

    /// VR: the panel on the sheet relays to the overlay's own 3D worlds, whose view `status` says what it does. What it asked since last time.
    pub(in crate::overlay) fn world_relay(&mut self, status: super::worlds::panel::Status) -> Vec<super::worlds::Relayed> {
        let showing = status.current.is_some();
        // Asked from the gallery, which has no page of the view's own to say it on.
        let said = match (&status.error, &status.stage) {
            (Some(why), _) => Some((tr("It cannot show in 3D").to_string(), why.clone())),
            (None, Some(stage)) => Some((tr("Getting it ready").to_string(), stage.clone())),
            (None, None) => None,
        };
        // What the view says goes to the page first: the back's hole is the page's, as of this status, or it came a turn after the page's.
        let mut asked = self.stage.worlds.as_mut().map_or_else(Vec::new, |worlds| worlds.relay_to(status.clone()));
        // The sheet's back has the same hole as the page on it: page units to its own, the page lying 52 under its top.
        let hole = self.stage.worlds.as_ref().filter(|_| self.facts.sheet == Some(Sheet::Worlds)).and_then(|w| w.small_hole());
        let hole = hole.map(|h| egui::Rect::from_min_max(pos2(h.min.x * 0.6875, h.min.y * 0.6875 + panels::SHEET_HEAD), pos2(h.max.x * 0.6875, h.max.y * 0.6875 + panels::SHEET_HEAD)));
        if showing != self.facts.view_showing || said != self.facts.view_said || status.small != self.facts.view_small || hole != self.facts.sheet_hole || status.current_local != self.facts.view_dir {
            self.facts.view_showing = showing;
            self.facts.view_dir = status.current_local.clone();
            self.facts.view_said = said;
            self.facts.view_small = status.small;
            self.facts.sheet_hole = hole;
            for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                panel.dirty = true;
            }
        }
        asked.append(&mut self.local_asked);
        let left = self.small_here_left(&status, &asked);
        asked.extend(left);
        asked
    }

    /// What shows "Small here" in its world's page goes with the page (batch 1213, Enzo: "going back to the list of world or elsewhere, the 3D capture appears
    /// behind the menu instead of just turning off"). Shown small and lying in the page's hole, it is remembered; when that world's page is no longer up (the list,
    /// another world, another sheet, the menu closed) and it is still small, in nobody's hand, it is hidden. Taken in a hand, set to stand in the room, or shown
    /// around the person, it is theirs and stays. Hidden, it does not come back by itself when that world is opened again.
    ///
    /// CT4 (review of the camera and overlay tools, batch 1214): it is the page's from the press of Small here, not only once it lies docked. Asked on an uncached
    /// world, it downloads first with nothing docked; Back to the list then left nothing to hide, and the download, done, stood it small behind the menu.
    fn small_here_left(&mut self, status: &super::worlds::panel::Status, asked: &[super::worlds::Relayed]) -> Option<super::worlds::Relayed> {
        use super::worlds::{panel::Action as ViewAction, Relayed};
        /// How long a request may go unseen in the view's status (it is relayed to the view and taken at its next turn).
        const TAKEN_WITHIN: Duration = Duration::from_secs(2);
        let on_sheet = self.open.is_some() && self.facts.sheet == Some(Sheet::Worlds);
        let worlds = self.stage.worlds.as_ref();
        let in_hand = status.small_taken || status.small_held;
        // Small here pressed now on a world's page: the capture shown with it (asked with it, else the one current) is that page's at once.
        if on_sheet && asked.iter().any(|a| matches!(a, Relayed::View(ViewAction::Small(true)))) {
            let id = asked.iter().find_map(|a| if let Relayed::Show(entry) = a { Some(entry.id) } else { None }).or(status.current);
            if id.is_some() {
                self.small_here = id;
                self.small_here_asked = Some(Instant::now());
                // This turn's status still describes the previous capture.
                return None;
            }
        }
        if asked.iter().any(|a| matches!(a, Relayed::View(ViewAction::Small(false) | ViewAction::Hide))) {
            self.small_here = None;
            self.small_here_asked = None;
            return None;
        }
        if self.small_here_asked.is_none() && status.small && status.small_docked && !in_hand && on_sheet && worlds.is_some_and(|w| w.small_place_on_panel().is_some()) {
            self.small_here = status.current;
            self.small_here_asked = None;
            return None;
        }
        let id = self.small_here?;
        if let Some(since) = self.small_here_asked {
            if status.current == Some(id) && status.small {
                // The view took it (downloading, or shown): followed as one lying there.
                self.small_here_asked = None;
            } else if since.elapsed() < TAKEN_WITHIN {
                // Not taken yet: nothing is judged on a status from before the request (it would hide what showed before it).
                return None;
            } else {
                self.small_here = None;
                self.small_here_asked = None;
                return None;
            }
        }
        if status.current != Some(id) || !status.small || in_hand {
            self.small_here = None;
            return None;
        }
        if on_sheet && worlds.is_some_and(|w| w.on_world(id)) {
            // The page can lose its opening for a frame. Only a real grab transfers ownership.
            return None;
        }
        self.small_here = None;
        Some(Relayed::View(ViewAction::Hide))
    }

    /// What is submitted at the hole a capture shows through, read back: how solid the sheet's page and its back are at its middle and just outside it. Both must be 0 at its middle.
    fn hole_alphas(&self) -> [Option<u8>; 4] {
        let sample = |panel: Option<&Panel>, at: Pos2| -> Option<u8> {
            let panel = panel?;
            let zoom = panel.px[0] as f32 / panel.logical.x;
            let (x, y) = ((at.x * zoom) as usize, (at.y * zoom) as usize);
            panel.pixels().get((y * panel.px[0] as usize + x) * 4 + 3).copied()
        };
        let page = self.takeover.as_ref();
        let back = self.list.iter().find(|p| p.zone == Zone::SheetBack);
        let hole = self.stage.worlds.as_ref().and_then(|w| w.small_hole());
        let back_hole = self.facts.sheet_hole;
        [
            hole.and_then(|h| sample(page, h.center())),
            hole.and_then(|h| sample(page, pos2(h.center().x, h.max.y + 8.0))),
            back_hole.and_then(|h| sample(back, h.center())),
            back_hole.and_then(|h| sample(back, pos2(h.center().x, h.max.y + 8.0))),
        ]
    }

    /// How solid the sheet's page and its back are across their holes, on a grid just inside each edge: all of a hole must be clear, not only its middle.
    #[cfg(test)]
    fn hole_alphas_across(&self) -> (Vec<Option<u8>>, Vec<Option<u8>>) {
        let sample = |panel: Option<&Panel>, at: Pos2| -> Option<u8> {
            let panel = panel?;
            let zoom = panel.px[0] as f32 / panel.logical.x;
            panel.pixels().get(((at.y * zoom) as usize * panel.px[0] as usize + (at.x * zoom) as usize) * 4 + 3).copied()
        };
        let grid = |hole: egui::Rect| -> Vec<Pos2> {
            let inner = hole.shrink(10.0);
            (0..5).flat_map(|i| (0..3).map(move |j| pos2(inner.left() + inner.width() * i as f32 / 4.0, inner.top() + inner.height() * j as f32 / 2.0))).collect()
        };
        let page = self.takeover.as_ref();
        let back = self.list.iter().find(|p| p.zone == Zone::SheetBack);
        let on_page = self.stage.worlds.as_ref().and_then(|w| w.small_hole()).map_or_else(Vec::new, |h| grid(h).into_iter().map(|at| sample(page, at)).collect());
        let on_back = self.facts.sheet_hole.map_or_else(Vec::new, |h| grid(h).into_iter().map(|at| sample(back, at)).collect());
        (on_page, on_back)
    }

    pub(in crate::overlay) fn hole_report(&self) -> String {
        let [page_middle, page_outside, back_middle, back_outside] = self.hole_alphas();
        let hole = self.stage.worlds.as_ref().and_then(|w| w.small_hole());
        format!("page hole {hole:?} alpha at its middle {page_middle:?} outside {page_outside:?}; back hole {:?} alpha at its middle {back_middle:?} outside {back_outside:?}; sheet {:?}", self.facts.sheet_hole, self.facts.sheet) // i18n: not shown (a log's line)
    }

    /// The stick's up and down, -1 to 1, for `seconds`: what is on the sheet scrolls, as a wheel does but as long as it is held. Enzo: "the up down joystick (same as the one for zoom in small 3D view) allow to scroll in scrollable pages".
    pub fn stick(&mut self, up: f32, seconds: f32, snap: &Snapshot) {
        const REST: f32 = 0.25;
        const UNITS_PER_S: f32 = 900.0;
        if up.abs() < REST {
            self.stick_paged = None;
            return;
        }
        let pace = (up.abs() - REST) / (1.0 - REST) * up.signum();
        // The page over the camera, while the laser is on it: pushed up, what is lower comes into view.
        if let Some(web) = self.web.as_mut().filter(|w| w.pointed()) {
            web.scroll(-pace * 1400.0 * seconds);
            return;
        }
        match self.facts.sheet {
            Some(Sheet::Worlds) => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    worlds.scroll_by(-pace * UNITS_PER_S * seconds);
                }
            }
            // N4N0's pages turn by whole pages, as they do on the avatar's screen.
            Some(Sheet::Menu) => {
                if self.stick_paged.is_none_or(|at| at.elapsed() >= STICK_PAGES_EVERY) && pace.abs() > 0.5 {
                    self.stick_paged = Some(Instant::now());
                    let host = &mut self.stage.host;
                    let target = if up > 0.0 { Target::Previous } else { Target::Next };
                    if !layout::target_state(&host.menu, target).hidden {
                        let effects = host.press(target);
                        host.effects(effects, snap, &self.backend);
                        host.dirty = true;
                    }
                }
            }
            Some(sheet) if self.facts.opened.is_none() => {
                let max = panels::max_scroll(sheet, &self.facts);
                self.throw = 0.0;
                self.gallery_to = (self.gallery_to - pace * UNITS_PER_S * seconds).clamp(0.0, max);
                self.facts.gallery_scroll = self.gallery_to;
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
            _ => {}
        }
    }

    /// Where on the sheet's page a capture standing small may lie.
    pub(in crate::overlay) fn small_place_on_sheet(&self) -> Option<egui::Rect> {
        self.stage.worlds.as_ref().filter(|_| self.facts.sheet == Some(Sheet::Worlds)).and_then(|w| w.small_place_on_panel())
    }

    /// Where a pointer on wheel cell `cell` (clockwise from the top) would be: its panel and a point in it, for [`Panels::hover`].
    pub fn cell_point(&self, cell: usize) -> Option<(usize, egui::Pos2)> {
        const CELLS: [Zone; 6] = [Zone::WheelWorlds, Zone::WheelYouTube, Zone::WheelPlaying, Zone::WheelAll, Zone::WheelInstances, Zone::WheelPictures];
        let zone = *CELLS.get(cell)?;
        self.all().enumerate().find(|(_, p)| p.zone == zone && p.shown).and_then(|(i, p)| p.items.first().map(|item| (i, item.rect.center())))
    }

    /// A second ring is out past a cell of the wheel's.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn second_ring(&self) -> bool {
        self.facts.bloomed.is_some()
    }

    /// A number key on the wheel: as a press on that cell, clockwise from the top.
    pub fn press_cell(&mut self, cell: usize, snap: &Snapshot) -> Pressed {
        const CELLS: [Zone; 8] = [Zone::WheelWorlds, Zone::WheelYouTube, Zone::WheelPlaying, Zone::WheelAll, Zone::WheelInstances, Zone::WheelPictures, Zone::BloomPeople, Zone::BloomWorld];
        let Some(zone) = CELLS.get(cell) else { return Pressed::default() };
        // The second ring's keys while it is out, and only then.
        if !self.list.iter().any(|p| p.zone == *zone && p.shown) {
            return Pressed::default();
        }
        for panel in self.list.iter_mut() {
            panel.hover = (panel.zone == *zone).then_some(0);
        }
        let pressed = self.press(snap);
        self.release();
        pressed
    }

    /// What to say with no menu up, in the pill over the game.
    pub fn away_words(&self, snap: &Snapshot) -> Option<(String, String)> {
        away_words(snap, &self.facts.note, self.facts.picture_mode)
    }

    /// The share row is up beside VRChat's camera in a headset: the caption goes under it ([`zones::caption_under_share`]).
    pub(super) fn share_row_up(&self) -> Option<f32> {
        self.needed(Zone::CameraShare).then(|| self.facts.camera.share.as_ref().map_or(0.0, panels::share_sheet::row_height))
    }

    /// Whether a part that shows only while it has something to do has it now ([`Zone::only_while_needed`]).
    fn needed(&self, zone: Zone) -> bool {
        panels::needed(zone, &self.facts)
    }

    /// What the parts beside VRChat's camera show, besides its tiles.
    fn camera_now(&self, snap: &Snapshot) -> panels::CameraNow {
        use crate::controller::camera_tools::{Demo, Qr};
        let tools = &snap.camera_tools;
        let qr = match &tools.qr {
            Qr::Looking => panels::CameraQr::Looking,
            Qr::NoStream => panels::CameraQr::NoPicture(orbiters_i18n::tr(&orbiters_n4n0_core::qr::no_camera_note(snap.camera_open_said)).to_string()),
            Qr::Error(why) => panels::CameraQr::NoPicture(orbiters_i18n::tr(why).to_string()),
            Qr::Seen(orbiters_n4n0::QrGlimpse::Cut(side)) => panels::CameraQr::Cut(*side),
            Qr::Seen(orbiters_n4n0::QrGlimpse::Unclear) => panels::CameraQr::Unclear,
            Qr::NotALink => panels::CameraQr::NotALink,
            // Found: its page opens over the camera, and the scan stops.
            Qr::Off | Qr::Found { .. } => panels::CameraQr::Off,
        };
        let links = {
            use crate::controller::camera_tools::Links;
            match &tools.links {
                Links::Off => panels::CameraLinks::Off,
                Links::Downloading { done, total } => panels::CameraLinks::Downloading(if *total > 0 { (*done as f32 / *total as f32).clamp(0.0, 1.0) } else { 0.0 }),
                Links::Reading => panels::CameraLinks::Reading,
                Links::Found(found) => panels::CameraLinks::Found(found.clone()),
                Links::NoLink { lines } => panels::CameraLinks::NoLink(*lines),
                Links::NoStream => panels::CameraLinks::NoPicture(orbiters_i18n::tr(&orbiters_n4n0_core::qr::no_camera_note(snap.camera_open_said)).to_string()),
                Links::Error(why) => panels::CameraLinks::Failed(orbiters_i18n::tr(why).to_string()),
            }
        };
        // Offered only where it can be done: an avatar to put on, signed in to VRChat as the one playing, nothing being recorded (camera-core's rules).
        let can = snap.can_switch_demo_avatar();
        let demo = match &tools.demo {
            _ if tools.demo_avatar.is_none() => None,
            Demo::Busy => Some(panels::DemoSwitch::Busy),
            Demo::Done => self.demo_done.filter(|at| at.elapsed() < DEMO_DONE_SAID_FOR).map(|_| panels::DemoSwitch::Done),
            Demo::Error(why) if can => Some(panels::DemoSwitch::Failed(orbiters_i18n::tr(why).to_string())),
            Demo::Idle if can => Some(panels::DemoSwitch::Offered),
            _ => None,
        };
        let web = self.web.as_ref().map(camera_web::CameraWeb::facts);
        let share = self.share.view(snap);
        let preferred = snap.video_rec.source.as_deref().unwrap_or(&snap.settings.spout_sender);
        let sender = orbiters_core::video::camera_sender(snap.sources.iter().map(|s| s.name.as_str()), preferred);
        let aspect = snap.sources.iter().find(|s| Some(s.name.as_str()) == sender && s.width > 0 && s.height > 0)
            .map(|s| s.width as f32 / s.height as f32).unwrap_or(16.0 / 9.0);
        panels::CameraNow {
            finding: self.camera_finding,
            kit: snap.worn_kit,
            demo,
            qr,
            links,
            web,
            on_the_right: self.camera_right,
            share,
            line_up: self.camera_line_up,
            line_up_result: self.line_up_result,
            reposition: self.camera_reposition,
            tools_on: self.camera_tools_on(snap),
            more: self.camera_more,
            engine_video: snap.video_recording() && orbiters_core::here::camera_frames(),
            video_session: snap.video_rec.session,
            video_state: snap.video_rec.state,
            video_seconds: snap.video_rec.seconds,
            video_mic: snap.video_rec.mic,
            video_window_mode: snap.video_rec.window_mode,
            video_switched_stream: snap.video_rec.switched_stream,
            video_audio_fallback: snap.video_rec.no_game_sound,
            framing: if snap.video_rec.state == crate::state::VideoRecState::Idle { snap.settings.video.framing } else { snap.video_rec.guide },
            crop_to_guide: snap.settings.video.crop_to_guide,
            framing_open: self.camera_framing_open,
            aspect,
        }
    }

    /// A code's page in the computer's own browser, off this thread (the shell may take a moment). Tests count it rather than open anything.
    fn open_in_browser(&mut self, url: &str) {
        #[cfg(test)]
        {
            self.opened_in_browser.push(url.to_string());
        }
        #[cfg(not(test))]
        {
            let url = url.to_string();
            std::thread::Builder::new().name("orbit-open-link".into()).spawn(move || {
                if let Err(e) = crate::controller::open_url(&url) {
                    log_warn!("orbit: the code's page did not open: {e}", e = e); // i18n: not shown (a log's line)
                }
            }).or_log("a thread could not be started");
        }
    }

    /// The page over the camera goes: its last picture is remembered a while for the same code read again ([`camera_web::REMEMBERED_FOR`]).
    fn close_web(&mut self) {
        self.camera_framing_open = false;
        if let Some((link, picture)) = self.web.take().and_then(|web| web.last_picture()) {
            self.web_remembered.retain(|(l, _, at)| *l != link && at.elapsed() < camera_web::REMEMBERED_FOR);
            self.web_remembered.push((link, picture, Instant::now()));
            // A few pages' pictures at most (3 MB each).
            if self.web_remembered.len() > 3 {
                self.web_remembered.remove(0);
            }
        }
    }

    /// While the camera looks for a code in a headset, an engine waits for its link (Request 18); it goes when the camera stops looking (an idle browser
    /// is not kept for nothing). One that failed is started again at most every [`camera_web::SPARE_AGAIN_AFTER`].
    fn keep_spare_web(&mut self, snap: &Snapshot) {
        use crate::controller::camera_tools::Qr;
        let looking = !self.facts.desktop && snap.camera_open_said == Some(true) && matches!(snap.camera_tools.qr, Qr::Looking | Qr::Seen(_) | Qr::NotALink);
        if !looking {
            self.web_spare = None;
            return;
        }
        if self.web_spare.as_mut().is_some_and(camera_web::Spare::failed) {
            self.web_spare = None;
        }
        if self.web_spare.is_none() && self.web_spare_at.is_none_or(|at| at.elapsed() >= camera_web::SPARE_AGAIN_AFTER) {
            self.web_spare_at = Some(Instant::now());
            self.web_spare = camera_web::Spare::start();
        }
    }

    /// Tracking state is part of the painted caption, independently of Facts.
    fn camera_tracking(&mut self,right:bool,finding:bool) {
        if (self.camera_right,self.camera_finding)!=(right,finding) {
            self.camera_right=right;self.camera_finding=finding;self.camera_dirty();
        }
    }

    /// Lining the camera's tools up by hand while they show ([`super::vr`]): offered in full while where they are is a guess, a small button
    /// once it is known (round 2: always in reach). Under way, it stays until Done or Reset.
    pub(super) fn camera_line_up_state(&mut self, guess: bool, shown: bool) {
        let next = match self.camera_line_up {
            panels::LineUp::On => panels::LineUp::On,
            _ if !shown => panels::LineUp::Hidden,
            _ if guess => panels::LineUp::Offered,
            _ => panels::LineUp::Again,
        };
        if next != self.camera_line_up {
            self.camera_line_up = next;
            self.camera_dirty();
        }
    }

    /// Reposition offered (`Some`, with what it shows) or not, as [`super::vr`] has it this turn.
    pub(super) fn camera_reposition_state(&mut self, shown: Option<camera_reposition::Shown>) {
        if shown != self.camera_reposition {
            self.camera_reposition = shown;
            self.camera_dirty();
        }
        if shown.is_none() {
            self.reposition_asked = false;
        }
    }

    /// Reposition was pressed since this was last asked.
    /// A QR code's page is open over VRChat's camera.
    pub(super) fn camera_page_up(&self) -> bool {
        self.web.is_some()
    }

    pub(super) fn take_camera_dismissal(&mut self) -> bool {
        std::mem::take(&mut self.dismiss_camera)
    }

    pub(super) fn take_reposition(&mut self) -> bool {
        std::mem::take(&mut self.reposition_asked)
    }

    /// Lining up is under way.
    pub(super) fn lining_up(&self) -> bool {
        self.camera_line_up == panels::LineUp::On
    }

    /// Lining up is under way, or what its Done did is still said: the caption stands where lining up put it (`zones::caption_over_cluster`),
    /// so that the eye finds the answer where it read what to do.
    pub(super) fn line_up_words_shown(&self) -> bool {
        self.lining_up() || self.line_up_result.is_some_and(|result| self.facts.note.as_ref() == Some(&panels::line_up_words(result)))
    }

    /// Done was pressed since this was last asked.
    /// Where the camera's tools float in a headset: as just chosen with their buttons, until the settings say it back (batch 1206).
    pub(super) fn camera_tools_on(&self, snap: &Snapshot) -> orbiters_core::settings::CameraToolsOn {
        self.camera_tools_held.filter(|(_, at)| at.elapsed() < LENGTH_HELD_FOR).map_or(snap.settings.orbit.camera_tools_on, |(on, _)| on)
    }

    /// Whether the camera's tools are among the parts up: around VRChat's camera alone, or beside its Quick Menu (batch 1206).
    pub(super) fn camera_tools_up(&self) -> bool {
        self.list.iter().any(|p| Zone::CAMERA.contains(&p.zone))
    }

    pub(super) fn take_line_up_done(&mut self) -> bool {
        std::mem::take(&mut self.line_up_done)
    }

    /// Reset was pressed since this was last asked.
    pub(super) fn take_line_up_reset(&mut self) -> bool {
        std::mem::take(&mut self.line_up_reset)
    }

    /// The window's Settings asked for a lining up: it begins where the camera's tools show.
    pub(super) fn start_line_up(&mut self) {
        if self.camera_line_up != panels::LineUp::On {
            self.line_up_result = None;
            self.camera_line_up = panels::LineUp::On;
            self.camera_dirty();
        }
    }

    /// A Done of a lining up, said over the camera for [`NOTE_FOR`] (batch 1207): what became of the place ([`panels::line_up_words`]).
    pub(super) fn line_up_said(&mut self, result: panels::LineUpResult) {
        self.line_up_result = Some(result);
        self.facts.note = Some(panels::line_up_words(result));
        self.note.until = Some(Instant::now() + NOTE_FOR);
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
        self.camera_dirty();
    }

    /// VRChat's camera closed: lining up ends, and nothing of it is kept.
    pub(super) fn end_line_up(&mut self) {
        self.line_up_result = None;
        self.line_up_done = false;
        self.line_up_reset = false;
        self.camera_line_up_state(false, false);
        if self.camera_line_up == panels::LineUp::On {
            self.camera_line_up = panels::LineUp::Hidden;
            self.camera_dirty();
        }
    }

    /// The camera's parts are painted again: what they show changed.
    fn camera_dirty(&mut self) {
        for panel in self.list.iter_mut().filter(|p| Zone::CAMERA.contains(&p.zone)) {
            panel.dirty = true;
        }
    }

    fn share_here_dirty(&mut self) {
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::QmShare) {
            panel.dirty = true;
        }
    }

    /// "Share 3D capture": its question goes with its capture; its capture's thumbnail read (off this thread) when another
    /// capture is offered, and painted again when it comes.
    fn follow_share_here(&mut self, snap: &Snapshot) {
        let key = snap.explorer.share_here.as_ref().map(|h| h.key.clone());
        if self.share_asking.is_some() && key.as_deref().map(crate::controller::explorer::offer_id) != self.share_asking {
            self.share_asking = None;
        }
        if self.share_thumb.as_ref().map(|t| &t.0) != key.as_ref() {
            self.share_thumb = key.clone().map(|k| (k, None));
            self.share_thumb_coming = key.map(|key| {
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new().name("share-here-picture".into()).spawn(move || {
                    let picture = orbiters_core::bundle::read_thumbnail(std::path::Path::new(&key))
                        .map(|(w, h, rgba)| ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba));
                    let _ = tx.send((key, picture));
                }).or_log("a thread could not be started");
                rx
            });
            self.share_here_dirty();
        }
        if let Some(Ok((key, picture))) = self.share_thumb_coming.as_ref().map(|rx| rx.try_recv()) {
            self.share_thumb_coming = None;
            if let Some(thumb) = self.share_thumb.as_mut().filter(|t| t.0 == key) {
                thumb.1 = picture.map(std::sync::Arc::new);
                self.share_here_dirty();
            }
        }
    }

    /// Whether the laser is on the page over the camera: the stick scrolls it then.
    pub fn web_pointed(&self) -> bool {
        self.web.as_ref().is_some_and(camera_web::CameraWeb::pointed)
    }

    pub fn follow(&mut self, snap: &Snapshot, library: u64) {
        self.note_screen();
        // Amortize invalidated cache destruction: one picture pair per input turn.
        drop(self.stage.retired.pop());
        // The share buttons: another picture closes the last one's question and chooser; friends arriving.
        if self.share.follow(snap) {
            self.camera_dirty();
        }
        self.follow_share_here(snap);
        // A code found beside the camera: its page opens over the camera, once for each scan, and the camera stops looking (Enzo, F17).
        if let crate::controller::camera_tools::Qr::Found { url } = &snap.camera_tools.qr {
            if self.web_for != Some(snap.camera_tools.qr_generation) {
                self.web_for = Some(snap.camera_tools.qr_generation);
                if self.facts.desktop {
                    // On the desktop there is no room over the camera, whose picture nothing may cover (L-desk-camera): the page opens in the person's browser,
                    // as any link does on a computer.
                    self.open_in_browser(url);
                } else if self.web.as_ref().is_some_and(|web| web.asked == *url && !web.failed()) {
                    // The same code read again while its page is open: that page stays as it is.
                    super::vr_log::line(&format!("camera page: {} read again, its page kept", panels::web_host(url))); // i18n: not shown (a log's line)
                } else {
                    self.close_web();
                    let remembered = self.web_remembered.iter().find(|(link, _, at)| link == url && at.elapsed() < camera_web::REMEMBERED_FOR).map(|(_, picture, _)| picture.clone());
                    let spare = self.web_spare.take();
                    // Used, not failed: the next scan may start another at once.
                    if spare.is_some() {
                        self.web_spare_at = None;
                    }
                    self.web = Some(camera_web::CameraWeb::open_with(url, spare, remembered));
                }
                self.backend.camera_qr(false);
                self.camera_dirty();
            }
        }
        // VRChat's camera closed: its page goes with it.
        if self.web.is_some() && snap.camera_open_said == Some(false) {
            self.close_web();
            self.camera_dirty();
        }
        self.keep_spare_web(snap);
        if self.web.as_mut().is_some_and(camera_web::CameraWeb::turn) {
            for panel in self.list.iter_mut().filter(|p| matches!(p.zone, Zone::CameraWeb | Zone::CameraWebBar)) {
                panel.dirty = true;
            }
        }
        // The demo avatar put on: said for a moment.
        if (snap.camera_tools.demo == crate::controller::camera_tools::Demo::Done) != self.demo_done.is_some() {
            self.demo_done = (snap.camera_tools.demo == crate::controller::camera_tools::Demo::Done).then(Instant::now);
        }
        // A recording that is no longer running needs its Stop no more.
        if self.stop_asked.is_some() && matches!(snap.capture.state, CaptureState::Idle) {
            self.stop_asked = None;
        }
        // The volume's level, held or let go: the app's volume (the computer's where apps have none), shown at once.
        if let Some(percent) = self.volume_late.take() {
            let host = &mut self.stage.host;
            if let Some(effect) = host.menu.set_playing_volume(percent) {
                self.volume_sent = Some((percent, Instant::now()));
                host.effects(vec![effect], snap, &self.backend);
            }
        }
        // Along what plays, now it was let go.
        if let Some(fraction) = self.seek_late.take() {
            let host = &mut self.stage.host;
            if let Some(of) = host.menu.media.as_ref().and_then(|m| m.duration) {
                let seconds = (fraction * of as f32) as u32;
                self.seek_asked = Some((seconds, Instant::now()));
                host.effects(vec![Effect::Media(orbiters_n4n0_core::menu::MediaCommand::Seek(seconds))], snap, &self.backend);
            }
        }
        // What is chosen in Settings: from now on, all of it painted again. A colour held on the bar is what shows until it is let go.
        crate::language::follow(&snap.settings);
        ground::follow_settings(&snap.settings);
        let generation = ground::generation();
        let style = (crate::appearance::orbit(&snap.settings), snap.settings.vr_audio.output.as_ref().map(|e| e.name.clone()), crate::language::chosen(&snap.settings), orbiters_i18n::language(), crate::appearance::drawn_in(), generation);
        if self.style_seen.as_ref() != Some(&style) && self.hue_held.is_none() {
            panels::set_style(&style.0);
            // A frame of the background's opening (Best look): only the sheets lie on it, they alone are painted again.
            let frame_only = ground::opening_frame(generation) && self.style_seen.as_ref().is_some_and(|seen| (&seen.0, &seen.1, &seen.2, &seen.3, &seen.4) == (&style.0, &style.1, &style.2, &style.3, &style.4));
            self.style_seen = Some(style);
            if frame_only {
                self.paint_sheets_again();
            } else {
                self.paint_all_again();
            }
        }
        if let Some(listed) = self.audio_outputs_coming.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.audio_outputs = listed;
            self.audio_outputs_coming = None;
        }
        // A world's capture turning on its side panel: the same.
        if self.open.is_none() || self.facts.sheet != Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.stop_live();
            }
        }
        self.run_pending(snap);
        if self.open.is_none() {
            return;
        }
        self.elastic = !snap.settings.reduce_motion;
        if let Some(clip) = &mut self.clip {
            if self.hidden || self.facts.sheet != Some(Sheet::Pictures) || self.facts.opened.is_none() {
                self.stop_clip();
            } else if clip.poll() {
                self.dirty_takeover();
            }
        }
        // A capture turning on a sheet: it goes when the sheet does, and all it holds goes with it.
        if self.sheet_view.is_some() && (self.open.is_none() || self.facts.opened.is_none() || self.facts.sheet != Some(Sheet::Pictures)) {
            self.sheet_view = None;
            self.view_texture = None;
            self.view_frame = None;
            self.turning = None;
        }
        if let Some(view) = &self.sheet_view {
            let state = view.state();
            let frame = view.take_frame();
            if frame.is_some() || self.view_state.as_ref() != Some(&state) {
                self.view_frame = frame.or(self.view_frame.take());
                self.view_state = Some(state);
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
        }
        // All tools shows the newest of them too.
        let in_gallery = matches!(self.facts.sheet, Some(Sheet::Pictures | Sheet::All));
        let pick_rule = (self.facts.sheet == Some(Sheet::Pictures) && self.social_picking).then(|| self.social_pick_rule(snap));
        let gallery_navigation_changed = self.recents.arranged.as_ref().is_some_and(|(filter, _, _, set, picking)| *filter != self.facts.gallery_filter || set != &self.recents.set || *picking != pick_rule);
        // A picture or video saved: the folders are looked at again and the list read again, once their changes have gone quiet (batch 1213).
        let videos = orbiters_video::can_play().then(|| snap.settings.video.dir.clone());
        let watch_key = (snap.settings.picture_folders.clone(), videos.clone());
        if in_gallery && self.recents.lister.is_none() && self.media_watched.as_ref() != Some(&watch_key) {
            // Other folders: what was listed of the old ones (or is being listed) goes, and the new ones are walked and listed
            // now, not at an unrelated change (Astra 1214 SOC-07).
            if self.media_watched.is_some() {
                crate::worlds::rescan_pictures_started(&snap.settings.picture_folders);
            }
            self.media_watched = Some(watch_key);
            let mut watched = orbiters_core::visited::screenshot_dirs_with(&snap.settings.picture_folders);
            watched.extend(videos.clone());
            crate::worlds::watch_media(watched.clone());
            self.media_folders = watched;
        }
        if self.media_news.due(crate::worlds::media_notices(&self.media_folders), in_gallery, Instant::now()) && (self.recents.lister.is_some() || crate::worlds::rescan_pictures_started(&snap.settings.picture_folders)) {
            wake(|| format!("media folders told of a change (notices {:?})", crate::worlds::media_notices(&self.media_folders))); // i18n: not shown (a test's note of what woke the panels)
            self.media_news.looked();
            self.recents.seen = None;
        }
        let listed = in_gallery && self.recents.follow((library, crate::worlds::picture_revision()), snap.settings.sessions_dir.clone(), snap.settings.picture_folders.clone(), videos);
        if listed {
            wake(|| format!("gallery list read again: {} items (library {library}, picture revision {})", self.recents.loaded.len(), crate::worlds::picture_revision())); // i18n: not shown (a test's note of what woke the panels)
        }
        // An open set's heading follows its place's name, when the list read again has another for it.
        if listed && self.facts.gallery_set.is_some() {
            if let Some(named) = self.recents.set.as_deref().map(shown_title) {
                self.facts.gallery_set = Some(named);
            }
        }
        let old_gallery = self.facts.recent.clone();
        let arranged = in_gallery && self.recents.arrange(self.facts.gallery_filter, snap.settings.photos_layout, pick_rule);
        if arranged {
            wake(|| "gallery arranged again".to_string()); // i18n: not shown (a test's note of what woke the panels)
        }
        if listed || arranged {
            if self.facts.sheet == Some(Sheet::Pictures) {
                let index = |n: usize| old_gallery.get(n).and_then(|old| self.recents.shown.iter().position(|new| new.dir == old.dir));
                let action = |action: Action| panels::remap_gallery_action(&old_gallery, &self.recents.shown, action);
                if let Some(panel) = self.takeover.as_mut() {
                    for item in &mut panel.items { item.action = action(item.action); }
                }
                self.pressed_late = self.pressed_late.map(action);
                if let Some(drag) = self.drag.as_mut() { drag.action = drag.action.map(action); }
                self.facts.opened = self.facts.opened.and_then(index);
            }
            if self.facts.sheet == Some(Sheet::Pictures) && !gallery_navigation_changed {
                let before = self.facts.gallery_scroll;
                if let Some(after) = panels::anchored_scroll(&old_gallery, &self.recents.shown, before) {
                    self.facts.gallery_scroll = after;
                    self.gallery_to += after - before;
                    if let Some(drag) = self.drag.as_mut() { drag.scroll += after - before; if let Some((_, scroll)) = drag.last.as_mut() { *scroll += after - before; } }
                }
            }
            for panel in &mut self.list {
                panel.dirty = true;
            }
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        self.follow_note(snap);
        // The gallery's pictures: those it shows and the next few, and it lets go of those far behind.
        if self.recents.pictures_came() {
            wake(|| "gallery pictures came".to_string()); // i18n: not shown (a test's note of what woke the panels)
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        if self.facts.sheet == Some(Sheet::All) {
            self.recents.keep_the_newest();
        } else if self.facts.sheet != Some(Sheet::Pictures) {
            // Its pictures do not stay in memory once it is left.
            if !self.recents.asked.is_empty() {
                self.recents.keep(1, 0);
                let art = self.art.as_ref().map(|a| a.0.clone());
                if let Some(panel) = self.takeover.as_mut() {
                    panel.pictures.retain(|k, _| art.as_ref() == Some(k));
                }
            }
        } else if let Some(panel) = self.takeover.as_mut() {
            let shown = || panel.items.iter().filter_map(|i| if let panels::Look::Capture(n) | panels::Look::BigPicture(n) = i.look { Some(n) } else { None });
            if let (Some(first), Some(last)) = (shown().min(), shown().max()) {
                self.recents.ask(first, last + 6);
                self.recents.keep(first.saturating_sub(36), last + 36);
                let here: std::collections::HashSet<String> = self.recents.asked.iter().filter_map(|i| self.recents.loaded.get(*i)).filter(|r| r.image.is_some()).map(|r| r.key.to_string_lossy().to_string()).collect();
                let art = self.art.as_ref().map(|a| a.0.clone());
                let large = self.recents.big.as_ref().and_then(|b| if let crate::worlds::Picture::Shot { path, .. } = &b.0 { Some(format!("large {}", path.display())) } else { None }); // i18n: not shown (a key of the picture cache)
                panel.pictures.retain(|k, _| here.contains(k) || art.as_ref() == Some(k) || large.as_ref() == Some(k));
            }
        }
        // N4N0's menu is what plays and its controls go through: open, drawn or not.
        if !self.stage.host.menu.open {
            self.stage.host.open(snap);
        }
        self.stage.host.follow(snap);
        self.stage.host.follow_media();
        // What plays's picture, for the panels' own textures.
        let key = self.stage.host.menu.media.as_ref().and_then(|m| m.art.clone());
        if self.art.as_ref().map(|(k, _)| k) != key.as_ref() {
            let had_art = self.art.is_some();
            self.art = key.and_then(|k| self.stage.host.image(&k).map(|i| (k, i)));
            // Removing a picture changes what is drawn too. While a new picture is unavailable,
            // both sides are empty: do not turn that wait into a repaint on every loop turn.
            if had_art || self.art.is_some() {
                // All tools shows it too: its page was only painted for it because every part was painted every turn (see `facts_of`'s gallery).
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
        }
        if self.keep_pose_held.is_some_and(|(on, at)| on == snap.settings.n4n0.keep_pose() || at.elapsed() >= ASSISTANT_HELD_FOR) {
            self.keep_pose_held = None;
        }
        // Refresh cached Free space chip bytes only when a background measure/clean completes (never per frame).
        if self.takeover.is_some() && crate::controller::vrchat_cache::HERE {
            // The chip and the Free space page show Quick clean's sizes: measured again while the menus show (batch 1215).
            static ASKED_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let now = crate::controller::unix_ms();
            if now.saturating_sub(ASKED_MS.load(std::sync::atomic::Ordering::Relaxed)) >= 2_000 {
                ASKED_MS.store(now, std::sync::atomic::Ordering::Relaxed);
                self.backend.watch_quick_clean();
            }
            let kept = if self.facts.sheet == Some(Sheet::FreeSpace) {
                snap.quick_clean.captures.iter().filter(|c| c.kept).count()
            } else {
                0
            };
            let key = free_space_key(&snap.quick_clean, kept);
            if self.free_space_clean_key != Some(key) || self.free_space_choice_seen.as_ref() != Some(&snap.settings.quick_clean_choice) {
                self.refresh_free_space_bytes(snap);
            }
        }
        let facts_at = Instant::now();
        let facts = self.facts_of(snap);
        super::record_phase(4, facts_at.elapsed());
        if facts != self.facts {
            if facts.sheet == Some(Sheet::Menu)
                && (facts.history != self.facts.history
                    || facts.states_locomotion != self.facts.states_locomotion
                    || facts.deleting_state != self.facts.deleting_state
                    || facts.video_cacher != self.facts.video_cacher
                    || facts.keep_pose != self.facts.keep_pose)
            {
                self.stage.host.dirty = true;
            }
            // Only dirty non-sheet parts (`self.list`: SheetBack, wings, strip, captions) when facts visible
            // outside `Zone::Takeover` changed. Scrolling `Pictures`, `VideoHistory`, `Social`, or editing `FreeSpace`
            // updates only Takeover-exclusive fields. `Zone::SheetCorner` repaints only when its own chips change.
            let (old_facts, list_dirty, corner_dirty) = {
                let mut old = std::mem::replace(&mut self.facts, facts);
                let corner_dirty = (old.sheet == Some(Sheet::FreeSpace)) != (self.facts.sheet == Some(Sheet::FreeSpace))
                    || old.corner.service != self.facts.corner.service
                    || old.corner.cpu_percent != self.facts.corner.cpu_percent
                    || old.corner.gpu_percent != self.facts.corner.gpu_percent
                    || old.corner.record != self.facts.corner.record
                    || panels::free_space_chip_words(old.free_space_bytes) != panels::free_space_chip_words(self.facts.free_space_bytes)
                    || old.desktop != self.facts.desktop;
                old.clip = self.facts.clip.clone();
                old.gallery_scroll = self.facts.gallery_scroll;
                old.recent_words = self.facts.recent_words.clone();
                old.history = self.facts.history.clone();
                old.social.rows = self.facts.social.rows.clone();
                old.social.list_scroll = self.facts.social.list_scroll;
                old.social.talk_from_end = self.facts.social.talk_from_end;
                old.free_space = self.facts.free_space.clone();
                // What Orbiters uses is said in the pills over a sheet alone (`panels::corner_floats`): with no sheet open, no part
                // shows it, and its readings (every second or so) painted every part up again, to the same pixels (b1212: 2-4
                // passes a second with the Quick Menu's side tiles up, nothing moving).
                if self.facts.sheet.is_none() {
                    old.corner.cpu_percent = self.facts.corner.cpu_percent;
                    old.corner.gpu_percent = self.facts.corner.gpu_percent;
                }
                let dirty = old != self.facts;
                (old, dirty, corner_dirty)
            };
            if list_dirty || corner_dirty {
                wake(|| format!("facts changed: {} (corner {corner_dirty})", changed_facts(&old_facts, &self.facts).join(", "))); // i18n: not shown (a test's note of what woke the panels)
            }
            if list_dirty && !self.list.is_empty() && self.drawn.noted.get().is_none_or(|at| at.elapsed() >= Duration::from_secs(60)) {
                self.drawn.noted.set(Some(Instant::now()));
                log_info!("orbit: facts changed under up parts: {names}", names = changed_facts(&old_facts, &self.facts).join(", ")); // i18n: not shown (a log's line)
            }
            if list_dirty || corner_dirty {
                for panel in &mut self.list {
                    if panel.zone == Zone::SheetCorner {
                        if corner_dirty {
                            panel.dirty = true;
                        }
                    } else if list_dirty {
                        panel.dirty = true;
                    }
                }
            }
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        self.social_turn(snap);
        // The menu going back to its Home, or to its own More, means back to All tools here: those two pages do not show.
        if self.facts.sheet == Some(Sheet::Menu) && matches!(self.stage.host.menu.page, Page::Home | Page::More) {
            self.open_sheet(Sheet::All, mark("All tools"), snap);
        }
        // YouTube's results are one list here, the rest of it the menu's own pages.
        if self.facts.sheet == Some(Sheet::Menu) && self.stage.host.menu.page == Page::Results {
            self.open_sheet(Sheet::Results, "YouTube", snap);
        } else if self.facts.sheet == Some(Sheet::Results) && self.stage.host.menu.page != Page::Results {
            self.open_sheet(Sheet::Menu, "YouTube", snap);
        }
        if self.facts.sheet == Some(Sheet::Results) {
            let shown = panels::videos_shown(self.facts.gallery_scroll);
            if self.videos_asked != Some(shown.clone()) || self.videos_had != self.stage.host.menu.results.len() {
                self.videos_asked = Some(shown.clone());
                self.videos_had = self.stage.host.menu.results.len();
                let host = &mut self.stage.host;
                let ids: Vec<String> = host.menu.results.iter().skip(shown.start).take(shown.len()).map(|v| v.id.clone()).collect();
                // A deliberate search on an avatar with a player gives the
                // address lookup a head start while the user reads the list.
                if self.worlds_here && snap.n4n0.player && !host.menu.results_for.is_empty() && shown.start == 0 {
                    crate::hand_player::resolve::prepare_results(&ids);
                }
                // Near the end, the next ones: the list has no end while YouTube has more.
                let mut effects = host.menu.results.len().saturating_sub(shown.end).lt(&6).then(|| host.menu.want_more_results()).unwrap_or_default();
                effects.push(orbiters_n4n0_core::menu::Effect::Thumbnails(ids));
                host.effects(effects, snap, &self.backend);
            }
            if let Some(panel) = self.takeover.as_mut() {
                // Their pictures arrive as they do.
                panel.dirty = panel.dirty || self.stage.host.dirty;
            }
        }
        // YouTube's History (REQUEST19 2) and YouTube search's empty-query recent suggestions: its store read while its
        // page shows, the pictures of the rows in view asked for (the menu's own cache, as YouTube's results' are).
        let on_video_history = self.facts.sheet == Some(Sheet::VideoHistory);
        let on_yt_search = self.facts.sheet == Some(Sheet::Menu) && panels::history_sheet::on_search(&self.stage.host.menu);
        if on_video_history || on_yt_search {
            let read = self.history.follow(Instant::now());
            let wanted = if on_video_history {
                self.history.pictures_wanted(self.facts.gallery_scroll)
            } else {
                self.history.recent_pictures_wanted(panels::history_sheet::RECENT_MAX)
            };
            if self.history_asked.as_ref() != Some(&wanted) {
                self.history_asked = Some(wanted.clone());
                let host = &mut self.stage.host;
                host.effects(vec![Effect::Thumbnails(wanted)], snap, &self.backend);
            }
            if read && on_yt_search {
                self.stage.host.dirty = true;
            }
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = panel.dirty || read || self.stage.host.dirty;
            }
        }
        // Public Avatars: its lists read while its page shows, as they come; the search once the typing paused.
        if self.facts.sheet == Some(Sheet::PublicAvatars) {
            let came = self.avatars.follow(Some(&self.backend), snap);
            let favorites = &snap.public_avatars.favorites;
            let user = snap.vrchat_login.user.as_ref().filter(|_| snap.vrchat_login.allowed).map(|u| u.id.as_str());
            if let Some(user) = user {
                if self.avatar_favorites_asked.as_ref().is_none_or(|(who, at)| who != user || at.elapsed() >= Duration::from_secs(300)) {
                    self.avatar_favorites_asked = Some((user.to_owned(), Instant::now()));
                    self.backend.public_avatars(crate::ipc::PublicAvatarsCommand::FavoritesRead { force: false });
                }
                if let Some(said) = favorites.said.as_ref().filter(|r| favorites.user.as_deref() == Some(user) && r.id != self.avatar_favorite_said) {
                    self.avatar_favorite_said = said.id;
                    if !said.failed {
                        self.avatars.favorites_again(&self.backend, snap);
                    }
                }
            } else {
                self.avatar_favorites_asked = None;
            }
            if self.avatars_typing || self.avatar_favorite_page.as_ref().is_some_and(|(id, _)| Some(id.as_str()) != self.avatars.selected_id()) {
                self.avatar_favorite_page = None;
            }
            let waiting = self.avatars.loading() || self.avatars.wake_at().is_some() || self.avatar_pictures.as_ref().is_some_and(|p| p.loading());
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = panel.dirty || came || waiting;
            }
        } else {
            self.avatars_typing = false;
            self.avatar_favorite_page = None;
        }
        // The avatar gun's picker: its lists read while its page shows, as they come.
        if self.facts.sheet == Some(Sheet::AvatarGun) {
            let came = self.gun_store.follow(Some(&self.backend), snap);
            // Pressed here and said back by the settings (or long ago): the settings ring it.
            if self.gun_picked.as_ref().is_some_and(|(id, at)| at.elapsed() > Duration::from_secs(5) || snap.settings.avatar_gun.loaded.as_ref().is_some_and(|l| l.id == *id)) {
                self.gun_picked = None;
            }
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = panel.dirty || came || self.gun_pictures.as_ref().is_some_and(|p| p.loading());
            }
        }
        // The conversation keeps its newest in view as it grows: at each new line, and as an answer arrives, unless the
        // person scrolled up to read.
        if self.n4n0_open() && self.social.scroll_on == panels::SocialList::Talk {
            let foot = panels::social_sheet::talk_max(&self.facts);
            let lines = self.facts.talk_lines.len();
            if self.talk_had != lines || (foot > self.talk_foot && self.gallery_to >= self.talk_foot - 1.0) {
                self.gallery_to = foot;
            }
            (self.talk_had, self.talk_foot) = (lines, foot);
        }
        // An invite that needs Orbiters as a friend first goes on the menu's own page.
        if self.facts.sheet == Some(Sheet::Instances) && self.stage.host.menu.page != Page::Instances {
            // Back from it is Instances again, as it was (batch 1206: it closed the page).
            if self.trail.last() != Some(&Action::Page(Target::Instances)) {
                self.trail.push(Action::Page(Target::Instances));
            }
            self.page_root = Some(self.stage.host.menu.page);
            self.open_sheet(Sheet::Menu, mark("Add Orbiters as a friend"), snap);
        }
        // What a world's star did, said where invites are said (the sheet's head).
        if let Some(said) = snap.world_favorites.said.as_ref().filter(|s| self.facts.sheet == Some(Sheet::Instances) && self.favorite_said.is_none_or(|seen| s.id > seen)) {
            self.favorite_said = Some(said.id);
            self.stage.host.menu.notice = Some(said.words.clone());
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        if let Some(worlds) = self.stage.worlds.as_mut() {
            // A recording with no picture of its own: its world's, once it has come.
            if self.facts.sheet == Some(Sheet::Pictures) {
                let mut came = false;
                for loaded in self.recents.loaded.iter().filter(|r| r.session && !r.has_view && r.asked && r.image.is_none() && !r.world_id.is_empty()) {
                    if !self.gallery_world_pictures.contains_key(&loaded.world_id) {
                        if let Some(picture) = worlds.world_thumbnail(&loaded.world_id) {
                            self.gallery_world_pictures.insert(loaded.world_id.clone(), picture);
                            came = true;
                        }
                    }
                }
                if came {
                    if let Some(panel) = self.takeover.as_mut() {
                        panel.dirty = true;
                    }
                }
            }
            if matches!(self.facts.sheet, Some(Sheet::Instances | Sheet::All)) {
                let shown = panels::visits_shown(self.facts.gallery_scroll);
                for visit in self.facts.worlds_visited.iter().skip(shown.start).take(shown.len()) {
                    if !self.visit_pictures.contains_key(&visit.world_id) {
                        if let Some(picture) = worlds.world_thumbnail(&visit.world_id) {
                            self.visit_pictures.insert(visit.world_id.clone(), picture);
                        }
                    }
                }
            }
            // Shown or not: another tab, the sheet or the menu closed, and what turned on its side panel stops at once, not started again (verify-r15 B2).
            worlds.set_shown(self.open.is_some() && self.facts.sheet == Some(Sheet::Worlds));
            worlds.update_alone(snap, &self.backend);
            if self.facts.sheet == Some(Sheet::Worlds) && !worlds.open {
                self.close_sheet();
            }
        }
    }

    fn facts_of(&self, snap: &Snapshot) -> Facts {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let progress = |dir: &PathBuf| snap.reconstruction.as_ref().filter(|j| j.session_dir == *dir).map(|j| j.progress.clamp(0.0, 1.0));
        let recording = matches!(snap.capture.state, CaptureState::Recording | CaptureState::Paused) && !snap.capture.photo_3d;
        let menu = &self.stage.host.menu;
        let visited = if matches!(self.facts.sheet, Some(Sheet::Instances | Sheet::All)) {
            let world = &snap.vrchat.world;
            let here = world.in_world.then(|| world.world_id.as_deref().zip(world.instance.as_deref()).map(|(w, i)| format!("{w}:{i}"))).flatten();
            let star = |world: &str| visit_star(snap, world);
            visited_worlds(&menu.instances, now, &self.visit_pictures, here.as_deref(), &star)
        } else { Vec::new() };
        let live = !snap.capture.photo_3d;
        // What N4N0 asks, where it shows whole; elsewhere it is answered (verify4-r21 P6).
        let asked = snap.n4n0.confirmations.iter().rev().find(|c| c.is_local()).filter(|_| self.n4n0_open());
        let (talk_question, talk_question_id) = match asked {
            Some(c) => {
                let words = c.summary.trim_end_matches(orbiters_i18n::tr("(or say yes or no)")).trim();
                if panels::talk_question_fits(words) {
                    (Some(words.to_string()), c.local_question())
                } else {
                    (Some(orbiters_i18n::tr("N4N0 asks about more than fits here: read and answer it in the chat of Orbiters' window.").to_string()), None)
                }
            }
            None => (None, None),
        };
        // While a page shows its usage pill (every page since batch 1206), the service measures the graphics card too.
        if self.facts.sheet.is_some() {
            panels::footprint_sheet::watch(&*self.backend);
        }
        Facts {
            corner: panels::Corner {
                service: snap.vrchat_service.health,
                incident: snap.vrchat_service.incidents.first().cloned(),
                // The first row is Orbiters - N4N0 as a whole (controller/n4n0.rs, `footprint`): its processor share is of one
                // core, the pill says it of the whole computer (each read averages the seconds since the last one).
                // As the pill says them (whole percents, `panels::usage_words`): a reading that changes no word changes no fact, and
                // so paints nothing again.
                cpu_percent: snap.n4n0.resources.first().filter(|r| !r.part && r.memory_mb > 0.0).map(|r| as_said(r.cpu_percent / crate::perf::cores())),
                gpu_percent: snap.n4n0.resources.first().filter(|r| !r.part).and_then(|r| r.gpu_percent).map(as_said),
                quit: snap.quit_all.state,
                quit_selection: self.quit_selection,
                virtual_desktop_active: snap.virtual_desktop_active,
                quit_said: snap.quit_all.said.clone(),
                armed: self.armed.filter(|(_, at)| at.elapsed() < ARM_FOR).map(|(a, _)| a),
                record: (snap.settings.video.overlay_record_button && snap.video_recording()).then(|| panels::RecordPill {
                    recording: snap.video_rec.state != crate::state::VideoRecState::Idle,
                    seconds: snap.video_rec.seconds,
                }),
            },
            recording,
            rec_starting: live && snap.capture.state == CaptureState::Starting,
            rec_stopping: live && (snap.capture.state == CaptureState::Stopping || (self.stop_asked.is_some_and(|at| at.elapsed() < STOP_SAID_FOR) && snap.capture.state != CaptureState::Idle)),
            camera: self.camera_now(snap),
            // Its picture is added per part, in `paint`, as what plays's is.
            share_here: panels::share_here::tile(&snap.explorer, self.share_asking),
            recording_seconds: recording.then(|| snap.capture.stats.as_ref().map_or(0, |s| s.elapsed_s as u32)),
            capture_busy: !matches!(snap.capture.state, CaptureState::Idle),
            countdown: snap.n4n0.photo_countdown,
            picture_flying: snap.capture.photo_3d && !matches!(snap.capture.state, CaptureState::Idle),
            // Their pictures are looked up per part, in `paint`.
            // Off the gallery, the one empty gallery: galleries are compared by being the same list, and a new empty one each turn made the facts differ each turn, so that
            // every part was painted again every turn a menu was up, to change no pixel (the paint bench counted them).
            recent: if self.facts.sheet == Some(Sheet::Pictures) { self.recents.shown.clone() } else { panels::Gallery::none() },
            gallery_filter: self.facts.gallery_filter,
            gallery_reading: self.recents.rx.is_some() && self.recents.loaded.is_empty(),
            social_picking: self.facts.sheet == Some(Sheet::Pictures) && self.social_picking,
            opened: self.facts.opened,
            view_full: self.facts.view_full,
            opened_picture: None,
            opened_view: None,
            clip: self.clip.as_ref().map(|c| c.info.clone()),
            world_video_picture: if self.facts.sheet == Some(Sheet::All) { menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url)).and_then(|id| self.stage.host.picture(&id, false)) } else { None },
            strip_caption: self.list.iter().any(|p| p.zone == Zone::QmStrip),
            // On the right hand the wing and Quit everything lie left of the menu (`vr::quick_menu_places`).
            wing_on_the_left: self.list.iter().any(|p| p.zone == Zone::QmQuit && p.placed.rect.center().x < 0.0),
            // While a colour is held on the bar, that one.
            orbit: {
                let mut orbit = crate::appearance::orbit(&snap.settings);
                if self.hue_held.is_some() {
                    (orbit.accent, orbit.retro_color) = (self.facts.orbit.accent, self.facts.orbit.retro_color);
                }
                orbit
            },
            vr_output: snap.settings.vr_audio.output.as_ref().map(|e| e.name.clone()),
            language_choice: crate::language::chosen(&snap.settings),
            // Only what is on the page: they change as it is made and as time goes, and there may be tens of thousands.
            recent_words: self
                .takeover
                .iter()
                .filter(|_| self.facts.sheet == Some(Sheet::Pictures))
                .flat_map(|panel| &panel.items)
                .filter_map(|i| if let panels::Look::Capture(n) | panels::Look::BigPicture(n) = i.look { Some(n) } else { None })
                .filter_map(|n| self.recents.tile(n).map(|r| (n, recent_state(r, snap, now), progress(&r.key))))
                .collect(),
            recent_pictures: Vec::new(),
            gallery_set: self.facts.gallery_set.clone(),
            view_said: self.facts.view_said.clone(),
            view_small: self.facts.view_small,
            sheet_hole: self.facts.sheet_hole,
            hint_band: self.list.iter().any(|p| p.zone == Zone::SheetHint),
            hero_captures: Vec::new(),
            hero_capture_names: Vec::new(),
            hero_picture: None,
            reconstructing: snap.reconstruction.as_ref().map(|j| j.progress.clamp(0.0, 1.0)),
            waiting: snap.reconstruct_queue.len(),
            desktop: snap.n4n0.desktop_mode || !snap.steamvr.running,
            // What the tile shows is what its press flips (the menu's switch, the setting with a press not yet saved): one value
            // (batch 1203: the tile was lit from the setting while its press flipped the menu's own copy).
            fast_walk: menu.fast_walk,
            fast_walk_lesser: snap.steamvr.walk_path.and_then(crate::state::WalkPath::lesser_short),
            n4n0: snap.settings.n4n0.enabled,
            assistant_off: !self.assistant_now(snap),
            music: menu.media.as_ref().map(|m| (m.title.clone(), m.playing)),
            music_by: menu.media.as_ref().map_or(String::new(), |m| m.artist.clone()),
            art: None,
            no_kit: snap.worn_kit == Some(false),
            // The menu's copy: a press shows at once, the setting following (`MenuHost`'s echoes).
            timer: menu.photo_timer,
            // The length just chosen here, until the settings say it back.
            length: self.length_held.filter(|(_, at)| at.elapsed() < LENGTH_HELD_FOR).map_or(snap.settings.photo_3d, |(length, _)| length),
            can_call: menu.calls_ready,
            calls_soon: menu.calls_soon,
            mics: self.facts.mics.clone(),
            mic_choices: self.facts.mic_choices.clone(),
            voice_on: self.facts.voice_on,
            voice_mic: self.facts.voice_mic.clone(),
            n4n0_mic: self.facts.n4n0_mic.clone(),
            // Always offered (batch 1216 [29]): its switch works whatever VRChat wears, and its page says when the avatar
            // is not known yet. Hidden until then, the owner could not find it.
            can_states: true,
            states_locomotion: (snap.n4n0.states.locomotion.is_some() || snap.n4n0.states.avatar_id.is_some()).then(|| {
                crate::states_view::states_line(&snap.n4n0.states)
            }),
            keep_pose: self.keep_pose_now(snap),
            video_cacher: snap.video_cacher,
            deleting_state: self.deleting_state.as_ref()
                .filter(|(avatar, _, at)| at.elapsed() < ARM_FOR && snap.n4n0.states.avatar_id.as_ref() == Some(avatar))
                .map(|(_, id, _)| id.clone()),
            can_copy_playing: !layout::target_state(menu, Target::CopyPlaying).hidden,
            // Where a card can be dropped at all: Drop link then does it in one press, copied or not.
            can_drop_playing: menu.can_drop,
            drop_why: panels::DropWhy::of_status(menu.can_drop, &snap.n4n0),
            player_why: crate::hand_player::PlayerWhy::of_status(snap.vrchat.running, &snap.n4n0),
            playing_link_copied: menu.media.as_ref().and_then(|m| m.video.as_deref()).is_some_and(|v| menu.copied.as_deref() == Some(v)),
            can_light: menu.light.is_some(),
            vr_close: self.sharp > 1.0,
            mac: self.mac,
            mac_camera: self.mac && snap.launcher.camera,
            picture_mode: self.facts.picture_mode,
            bloomed: self.facts.bloomed,
            hint: self.facts.hint,
            view_showing: self.facts.view_showing,
            view_dir: self.facts.view_dir.clone(),
            gallery_pointed: self.facts.gallery_pointed,
            // Busy until the answer comes, however long it takes; what it said a while after (batch 1201 A).
            invite_chip: self.invited.as_ref().filter(|_| menu.invite_waiting || menu.invite_answered_at.is_some_and(|at| at.elapsed() < INVITE_SAID_FOR)).map(|(place, _)| {
                let state = if menu.invite_waiting {
                    panels::InviteChip::Asking
                } else {
                    match menu.invite_went {
                        Some(true) => panels::InviteChip::Sent,
                        Some(false) => panels::InviteChip::Failed,
                        None => panels::InviteChip::Asking,
                    }
                };
                (place.clone(), state)
            }),
            invite_vrchat: menu.invite_vrchat.is_some() && !menu.invite_waiting,
            video_copied: self.copied.filter(|(_, at)| at.elapsed() < Duration::from_secs(2)).map(|(i, _)| i),
            videos: if self.facts.sheet == Some(Sheet::Results) {
                menu.results
                    .iter()
                    .map(|v| panels::VideoTile { id: v.id.clone(), title: v.title.clone(), channel: v.channel.clone(), duration: v.duration.clone(), picture: self.stage.host.picture(&v.id, false) })
                    .collect()
            } else {
                Vec::new()
            },
            videos_for: menu.results_for.clone(),
            history: if self.facts.sheet == Some(Sheet::VideoHistory) {
                let copied = self.history_copied.filter(|(_, at)| at.elapsed() < Duration::from_secs(2)).map(|(i, _)| i);
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                self.history.facts(self.facts.gallery_scroll, copied, snap.vrchat.log_found, now, |id| self.stage.host.picture(id, false))
            } else if self.facts.sheet == Some(Sheet::Menu) && panels::history_sheet::show_recent(&self.stage.host.menu) {
                let copied = self.history_copied.filter(|(_, at)| at.elapsed() < Duration::from_secs(2)).map(|(i, _)| i);
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                self.history.recent_facts(panels::history_sheet::RECENT_MAX, copied, snap.vrchat.log_found, now, |id| self.stage.host.picture(id, false))
            } else {
                Default::default()
            },
            // Switched off by the person: what Ask N4N0 shows is how to turn it on again, whatever else would stop it.
            talk: if self.assistant_now(snap) { talk_now(snap) } else { panels::TalkNow::AssistantOff },
            talk_auto: snap.n4n0.voice.automatic,
            talk_heard: snap.n4n0.voice.provisional.as_ref().filter(|_| self.n4n0_open()).map(|p| p.text.clone()),
            talk_signing_in: snap.account.state == crate::state::AccountState::SigningIn,
            tracking: snap.n4n0.tracking.as_ref().map(|t| (snap.settings.tracking.enabled, snap.settings.tracking.ms, t.note.clone())),
            tracking_note: snap.n4n0.tracking_note.clone(),
            smoothing_held: self.smoothing_held,
            social: if self.facts.sheet != Some(Sheet::Social) {
                panels::social_sheet::preview(snap, &self.social, orbiters_core::launcher_seen::now())
            } else {
                let mut s = panels::social_sheet::facts(snap, &self.social, orbiters_core::launcher_seen::now(), self.facts.desktop, self.stage.host.menu.layout, self.assistant_now(snap), self.social_list_at());
                if !snap.settings.reduce_motion
                    && (s.play_intent.as_ref().is_some_and(|p| p.brightness > 0.0) || !s.play_grid.is_empty())
                {
                    s.play_phase = ((orbiters_n4n0::unix_ms() / 125) % (crate::play_intent_ui::OVERLAY_PHASE_STEPS as u64)) as u8;
                }
                s
            },
            avatar_gun: if self.facts.sheet == Some(Sheet::AvatarGun) { panels::avatar_gun_sheet::facts(&self.gun_store, snap, self.gun_picked.as_ref().map(|(id, _)| id.as_str())) } else { Default::default() },
            can_avatar_gun: snap.avatar_gun.gun,
            public_avatars: if self.facts.sheet == Some(Sheet::PublicAvatars) {
                let mut facts = panels::public_avatars_sheet::facts_for(&self.avatars, snap, self.avatars_typing, self.facts.desktop, self.avatars_cursor, self.stage.host.menu.layout);
                facts.favorite_page = self.avatar_favorite_page.as_ref().map(|(_, page)| *page);
                facts
            } else { Default::default() },
            status: if self.facts.sheet == Some(Sheet::ServiceStatus) { snap.vrchat_service.clone() } else { Default::default() },
            footprint: if self.facts.sheet == Some(Sheet::Footprint) {
                // While the page shows, the service measures the graphics card (asked at most every two seconds).
                panels::footprint_sheet::watch(&*self.backend);
                panels::footprint_sheet::FootprintFacts::of(snap)
            } else {
                Default::default()
            },
            booster: if self.facts.sheet == Some(Sheet::Booster) { panels::BoosterFacts::of(snap, self.booster_details, self.booster_asking, self.booster_held) } else { Default::default() },
            free_space: if self.facts.sheet == Some(Sheet::FreeSpace) {
                let now_day_secs = (time::OffsetDateTime::now_utc().unix_timestamp() / 86_400) * 86_400;
                let choice = self.free_space_choice_now(snap);
                let move_choice = self.free_space_move_choice.filter(|i| *i < snap.settings.picture_folders.len())
                    .or_else(|| (!snap.settings.picture_folders.is_empty()).then_some(0));
                panels::FreeSpaceFacts {
                    tab: self.free_space_tab,
                    status: snap.quick_clean.clone(),
                    choice,
                    captures_open: self.free_space_captures_open,
                    now_day_secs,
                    picture_move: snap.picture_move.clone(),
                    picture_folders: snap.settings.picture_folders.clone(),
                    // What the service's look found when Move opened (review C9: no reading of the disk here, on every turn).
                    move_source: snap.picture_move.source.clone(),
                    move_ready: snap.picture_move.ready,
                    move_choice,
                    move_unfinished: snap.picture_move.unfinished,
                }
            } else {
                Default::default()
            },
            free_space_bytes: self.free_space_bytes,
            translate: panels::TranslateFacts {
                // On the desktop it is on once turned on there (verify2-r15 S3).
                enabled: snap.settings.translate.enabled && (!self.facts.desktop || snap.settings.translate.window_on),
                provider: snap.settings.translate.provider,
                target: crate::overlay::translate::target(&snap.settings),
                keep_english: snap.settings.translate.keep_english,
                // The desktop reads VRChat's window: its own agreement (verify-r15 B7).
                agreed: if self.facts.desktop { snap.settings.translate.orbiters_agreed_window } else { snap.settings.translate.orbiters_agreed },
                show: snap.settings.translate.show,
                camera: snap.settings.translate.camera,
                status: (*snap.translate).clone(),
                // While the page shows, its processes are measured every second for the model's memory line (batch 1203).
                usage: if self.facts.sheet == Some(Sheet::Translate) {
                    panels::watch_translation(&*self.backend);
                    (*snap.n4n0.resources).clone()
                } else {
                    Vec::new()
                },
            },
            talk_lines: if self.n4n0_open() {
                snap.n4n0.lines.iter().map(|l| (l.who == orbiters_n4n0::status::N4n0Who::You, l.text.clone())).collect()
            } else {
                Vec::new()
            },
            // What the answers name, under them as cards (batch 1129 I), with what their buttons go by.
            talk_refs: if self.n4n0_open() { snap.n4n0.lines.iter().map(|l| if l.streaming { Vec::new() } else { l.refs.clone() }).collect() } else { Vec::new() },
            talk_account: match &snap.launcher.source {
                orbiters_core::launcher::Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id.clone()),
                _ => None,
            },
            talk_worlds: self.worlds_here,
            // What N4N0 asks, does and did (REQUEST20 6), on its page.
            talk_question,
            // Its number goes with the Yes or No pressed on it: a late press answers nothing newer (verify-r21 1).
            talk_question_id,
            talk_epoch: snap.n4n0.account_epoch,
            talk_press: snap.n4n0.voice.press,
            talk_conversation: snap.n4n0.conversation,
            talk_retry: snap.n4n0.assistant.failure.as_ref().filter(|f| f.retry && !snap.n4n0.thinking && self.n4n0_open()).map(|f| {
                let now = orbiters_n4n0::unix_ms();
                (f.id, f.label(now), f.waits(now) == 0)
            }),
            talk_doing: snap.n4n0.assistant.doing.clone().filter(|_| self.n4n0_open()),
            talk_log: if self.n4n0_open() { talk_log_rows(&snap.n4n0.assistant.log, orbiters_n4n0::unix_ms()) } else { Vec::new() },
            talk_actions: self.facts.talk_actions,
            // On its own page it is all there already.
            n4n0_says: snap.n4n0.panel.clone().filter(|_| !self.n4n0_open()),
            wake_word: snap.settings.n4n0.wake_words.first().filter(|_| snap.settings.n4n0.wake_word).cloned(),
            gallery_scroll: self.facts.gallery_scroll,
            gallery_layout: snap.settings.photos_layout,
            // The playing app's own volume where Windows has one for it, the computer's where apps have none (Enzo, 2026-11-16).
            // Held, where it is held (a reading of the mixer in between never pulls it back).
            volume: match menu.playing_volume() {
                Some(PlayingVolume::App(v) | PlayingVolume::Computer(v)) => Some(self.volume_held.map_or((v.percent, v.muted), |held| (held, false))),
                Some(PlayingVolume::NotFound) | None => None,
            },
            volume_unfound: menu.playing_volume() == Some(PlayingVolume::NotFound),
            music_app: match (&menu.media, menu.playing_volume()) {
                (Some(m), Some(PlayingVolume::App(_))) => m.app.clone(),
                _ => String::new(),
            },
            music_times: menu.media.as_ref().and_then(|m| {
                let of = m.duration?;
                // Under the pointer it is where the pointer is; just moved, where it was moved to until the app says so too.
                let at = self
                    .seeking
                    .map(|f| (f * of as f32) as u32)
                    .or(self.seek_asked.filter(|(_, at)| at.elapsed() < MEDIA_CATCHES_UP).map(|(s, _)| s))
                    .or(m.position)?;
                Some((at, of))
            }),
            can_seek: menu.media.as_ref().is_some_and(|m| m.can_seek),
            world_video: menu.world_video.as_ref().map(|v| v.title.as_deref().map_or_else(|| v.url.clone(), panels::clean_title)),
            key_caps: self.key_caps,
            hidden: self.hidden,
            peek: self.peek,
            digits: self.open == Some(Around::Wheel) && self.takeover.is_none() && (snap.n4n0.desktop_mode || !snap.steamvr.running),
            beside_wing: self.open == Some(Around::QuickMenu) && self.list.iter().any(|p| Zone::WING.contains(&p.zone) || p.zone == Zone::QmStrip),
            favorite_choosing: self.favorite_choice.as_ref().and_then(|id| visited.iter().position(|v| v.world_id == *id && matches!(v.star, panels::VisitStar::On(_) | panels::VisitStar::Off))),
            favorite_lists: if self.favorite_choice.is_some() {
                snap.world_favorites.groups.iter().map(|(tag, name)| panels::FavoriteList { name: if name.trim().is_empty() { tag.clone() } else { name.clone() }, held: snap.world_favorites.held(tag) }).collect()
            } else {
                Vec::new()
            },
            worlds_visited: visited,
            // The invite's whole answer while it is the latest (batch 1201 A: what to do was cut off), else the menu's notice.
            invite_said: {
                let answer = menu.invite_said.clone().filter(|_| !menu.invite_waiting && self.invited.is_some() && menu.invite_answered_at.is_some_and(|at| at.elapsed() < INVITE_SAID_FOR));
                match self.facts.sheet {
                    Some(Sheet::Instances | Sheet::Results | Sheet::VideoHistory) => answer.or_else(|| menu.notice.as_deref().map(|said| tr(said).to_string())),
                    // The answers' cards' Invite me (N4N0's conversation in Social): its answer only.
                    Some(Sheet::Social) => answer,
                    _ => None,
                }
            },
            note: self.facts.note.clone(),
            picture_wait: snap.n4n0.photo_wait,
            pointed: self.facts.pointed,
            sheet: self.facts.sheet,
            sheet_title: self.facts.sheet_title.clone(),
            tab_slide: self.facts.tab_slide,
        }
    }

    /// What the caption says with nothing pointed at.
    pub fn set_hint(&mut self, hint: Option<(&'static str, &'static str)>) {
        if self.facts.hint != hint {
            self.facts.hint = hint;
            self.caption_dirty();
        }
    }

    fn caption_dirty(&mut self) {
        for panel in &mut self.list {
            // A sheet's head says it too.
            if panel.zone.passes_clicks() || panel.zone == Zone::SheetBack {
                panel.dirty = true;
            }
        }
    }

    /// Every part painted again, in a look that changed. Those kept from menus that closed are of the look before: they go, and are made anew when asked for.
    /// The sheets painted again, and nothing else: their ground changed under them (a frame of the background's opening, Best look). What the sheet
    /// painted keeps its text and its pictures; the frame's new picture repaints the tiles that read it ([`orbiters_ui::software::Software::set_textures`]).
    ///
    /// The page asked of the worker stays the one wanted: the sheet's opening (its epoch) is the same, and a picture the worker finishes over the frame
    /// before is shown while the next is painted. A new epoch at each frame (60 a second) threw away every page the worker finished during an opening,
    /// and in a headset whose pages the worker paints a page opened then showed nothing new until the opening was over (review of nightly.64, R3).
    fn paint_sheets_again(&mut self) {
        self.stage.sheet_picture = None;
        self.stage.retired.append(&mut self.stage.cache);
        if self.stage.retired.len() > 16 { self.stage.retired.drain(..self.stage.retired.len() - 16); }
        self.stage.restore = false;
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack).chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
        self.stage.host.dirty = true;
    }

    fn paint_all_again(&mut self) {
        self.stage.epoch = self.stage.epoch.wrapping_add(1);
        self.stage.painter.cancel_page(self.stage.epoch);
        self.stage.sheet_picture = None;
        self.stage.retired.append(&mut self.stage.cache);
        // Each paint accepts at most one new frame; each follow retires one. The cap also
        // bounds callers that invalidate repeatedly without taking normal input turns.
        if self.stage.retired.len() > 16 { self.stage.retired.drain(..self.stage.retired.len() - 16); }
        self.stage.restore = false;
        if !self.rested.is_empty() {
            self.rested.clear();
            self.some_went = true;
        }
        let renew_shell_ctx = self
            .list
            .iter()
            .filter(|p| !matches!(p.zone, Zone::Takeover | Zone::SheetBack))
            .any(|p| p.again)
            && self
                .list
                .iter()
                .filter(|p| !matches!(p.zone, Zone::Takeover | Zone::SheetBack))
                .all(|p| p.again);
        if renew_shell_ctx {
            self.shell_ctx = None;
        }
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            // One kept from an earlier opening and not painted in this one yet drew its text in the look before: its interface anew, as it was when every opening made
            // its parts (a look or a language chosen in the app's window while the menus were closed).
            if panel.again {
                if !matches!(panel.zone, Zone::Takeover | Zone::SheetBack) {
                    let shared = self.shell_ctx.get_or_insert_with(super::SharedCtx::new).clone();
                    panel.renew_with(Some(shared));
                } else {
                    panel.renew();
                }
            }
            panel.dirty = true;
            panel.canvas.invalidate();
        }
        self.stage.canvas.invalidate();
        self.stage.host.dirty = true;
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.repaint();
        }
    }

    /// `colour` from the bar, as the colour of the look chosen, for now.
    fn show_hue(&mut self, colour: [u8; 3]) {
        let mut orbit = self.facts.orbit;
        if orbit.theme == MenuLook::Retro {
            orbit.retro_color = colour;
        } else {
            orbit.accent = colour;
        }
        self.facts.orbit = orbit;
        panels::set_style(&orbit);
        self.hue_held = Some((colour, Instant::now()));
        self.paint_all_again();
    }

    /// A pointer on a part (`on`: its index in [`Panels::all`], and where in units), or on none.
    pub fn hover(&mut self, on: Option<(usize, Pos2)>) {
        let count = self.list.len();
        let (sheet, desktop, stale) = (self.facts.sheet, self.facts.desktop, self.stage.stale);
        let mut worlds_hover = None;
        let mut on_zone = None;
        self.header_pointer = on.filter(|(at, _)| self.list.get(*at).is_some_and(|p| p.zone == Zone::SheetBack)).map(|(_, p)| p);
        self.sheet_pointer = on.filter(|(at, _)| *at == count).map(|(_, p)| p);
        if sheet == Some(Sheet::Social) {
            self.social_follow_pointer();
        }
        // The gallery's tile a laser is on, in a headset: its 3D picture's buttons come on it (batch 1201 B).
        let tile = self
            .sheet_pointer
            .filter(|_| sheet == Some(Sheet::Pictures) && self.worlds_here && !desktop && self.facts.opened.is_none() && self.facts.gallery_set.is_none() && !stale)
            .and_then(|p| panels::gallery_tile_at(&self.facts, p));
        if tile != self.facts.gallery_pointed {
            self.facts.gallery_pointed = tile;
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
        if let (Some(clip), Some(p)) = (&mut self.clip, self.sheet_pointer) {
            if clip.drag(p.x) { self.dirty_takeover(); }
        }
        if let (Some(from), Some(p), Some(view)) = (self.turning, self.sheet_pointer, &self.sheet_view) {
            view.turn(p.x - from.x, p.y - from.y);
            self.turning = Some(p);
        }
        if let (Some(_), Some(p)) = (self.seeking, self.sheet_pointer) {
            self.seeking = panels::timeline_fraction(&self.facts, p.x).or(self.seeking);
        }
        // The volume's level follows the pointer while held, and is set as it goes, ten times a second at most.
        if let (Some(_), Some(p)) = (self.volume_held, self.sheet_pointer) {
            if let Some(percent) = panels::volume_at(&self.facts, p.x) {
                self.volume_held = Some(percent);
                if self.volume_sent.is_none_or(|(sent, at)| sent != percent && at.elapsed() >= VOLUME_EVERY) {
                    self.volume_late = Some(percent);
                }
            }
        }
        if let (Some((which, _)), Some(p)) = (self.smoothing_held, self.sheet_pointer) {
            self.smoothing_held = Some((which, panels::smoothing_at(p.x)));
        }
        if let (Some(_), Some(p)) = (self.booster_held, self.sheet_pointer) {
            self.booster_held = Some(panels::booster_level_at(p.x));
        }
        // All of it is painted for each colour: as fast as it can be seen to follow, and no faster.
        if let (Some((was, when)), Some(p)) = (self.hue_held, self.sheet_pointer) {
            let colour = panels::hue_at(p.x);
            if colour != was && when.elapsed() >= HUE_EVERY {
                self.show_hue(colour);
            }
        }
        if let (Some(drag), Some(p), Some(sheet)) = (self.drag.as_mut(), self.sheet_pointer, self.facts.sheet) {
            let now = self.turn_at.unwrap_or_else(Instant::now);
            let to = if drag.bar {
                let to = panels::scroll_from_bar(sheet, &self.facts, p.y);
                drag.measure(to, now);
                Some(to)
            } else {
                drag.follow(p.y, panels::max_scroll(sheet, &self.facts), panels::list_length(sheet, &self.facts), self.elastic, now)
            };
            if let Some(to) = to {
                if to != self.facts.gallery_scroll {
                    self.scroller.dragged(to - self.facts.gallery_scroll, now);
                }
                self.gallery_to = to;
                self.facts.gallery_scroll = to;
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
        }
        // On the page over the camera: where, on it.
        let on_web = on.and_then(|(i, p)| self.list.get(i).filter(|panel| panel.zone == Zone::CameraWeb).map(|panel| (p, panel.logical)));
        if let Some(web) = self.web.as_mut() {
            web.point(on_web);
        }
        for (i, panel) in self.list.iter_mut().chain(self.takeover.iter_mut()).enumerate() {
            panel.pointer = on.filter(|(at, _)| *at == i).map(|(_, p)| p);
            let hover = on.filter(|(at, _)| *at == i).and_then(|(_, p)| {
                on_zone = Some(panel.zone);
                // The page left, still seen while the next one is painted: its targets are not the next page's.
                if stale && matches!(panel.zone, Zone::Takeover | Zone::SheetBack) {
                    return None;
                }
                if i == count {
                    match sheet {
                        Some(Sheet::Menu) => {
                            let menu = self.stage.presented_scene.as_ref().and_then(|s| s.menu()).unwrap_or(&self.stage.host.menu);
                            let recent_count = self.history.videos().map_or(0, |v| v.len().min(panels::history_sheet::RECENT_MAX));
                            if panels::states_sheet::on_states(menu) {
                                panels::states_sheet::menu_hit(menu, self.facts.deleting_state.as_deref(), p)
                            } else if let Some(hit) = panels::history_sheet::menu_hit(menu, desktop, recent_count, self.facts.video_cacher, p) {
                                // YouTube's History button & empty-query recent videos (check before desktop KEYS_TOP filter).
                                Some(hit)
                            } else if desktop && menu.shows_keyboard() && p.y >= KEYS_TOP {
                                None
                            } else {
                                let page = layout::shown(menu);
                                layout::hit_pointable(page, menu, p.x, p.y).map(|(element, _)| element)
                            }
                        }
                        Some(Sheet::Worlds) => {
                            worlds_hover = Some((p.x, p.y));
                            None
                        }
                        _ => panels::hit(&panel.items, p),
                    }
                } else {
                    panels::hit(&panel.items, p)
                }
            });
            if hover != panel.hover {
                panel.hover = hover;
                panel.dirty = true;
                if i == count {
                    self.stage.host.dirty = true;
                }
            }
        }
        if sheet == Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                worlds.hover_alone(worlds_hover);
            }
        }
        // A second ring blooms from its cell.
        let was = self.bloom.open();
        let group = self.bloom.step(on_zone, Instant::now());
        let live = !self.facts.desktop || group.is_some();
        let self_peek = self.peek;
        for panel in &mut self.list {
            if let Some(of) = panel.zone.group() {
                let show = group == Some(of);
                if panel.shown != show {
                    panel.shown = show && !self_peek;
                    if show {
                        let order = of.cells().iter().position(|z| *z == panel.zone).unwrap_or(0);
                        panel.appear = Appear::new(order, live);
                    }
                }
            }
        }
        // Its cell stays lit while its ring is out.
        let bloomed = group.map(|g| g.parent());
        if bloomed != self.facts.bloomed {
            self.facts.bloomed = bloomed;
            for panel in self.list.iter_mut().filter(|p| Some(p.zone) == bloomed || Some(p.zone) == was.map(|g| g.parent())) {
                panel.dirty = true;
            }
        }
        // VRChat reacts to where the pointer is only while it is on what hides it.
        let on_parts = on.is_some();
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetHint) {
            panel.shown = on_parts && !self.peek;
        }
        // The caption says what is pointed at.
        let pointed = self.list.iter().find_map(|p| p.hover.and_then(|i| p.items.get(i)).map(|item| item.action)).or_else(|| self.takeover.as_ref().filter(|_| matches!(sheet, Some(Sheet::All | Sheet::Pictures))).and_then(|p| p.hover.and_then(|i| p.items.get(i)).map(|item| item.action)))
            // History on YouTube's search is an icon, and the 3 recently watched rows copy/play on one press.
            .or_else(|| {
                (sheet == Some(Sheet::Menu)).then(|| {
                    let h = self.takeover.as_ref().and_then(|p| p.hover)?;
                    if h == panels::history_sheet::ON_MENU {
                        Some(Action::VideoHistory)
                    } else if h == panels::states_sheet::KEEP_POSE_HIT {
                        Some(Action::KeepPoseToggle)
                    } else {
                        panels::history_sheet::recent_index(h).map(Action::HistoryCopy)
                    }
                }).flatten()
            });
        if pointed != self.facts.pointed {
            self.facts.pointed = pointed;
            self.caption_dirty();
        }
    }

    /// Whether the pointer is on something that can be pressed: where a click is heard, whatever the press then does.
    fn on_something(&self) -> bool {
        let is_something = |panel: &Panel| panel.hover.and_then(|i| panel.items.get(i)).is_some_and(|item| item.action != Action::Idle);
        if self.list.iter().any(is_something) {
            return true;
        }
        match self.facts.sheet {
            Some(Sheet::Worlds) => self.stage.worlds.as_ref().is_some_and(Worlds::points_at_something),
            Some(Sheet::Menu) => self.takeover.as_ref().is_some_and(|p| p.hover.is_some()),
            Some(_) => self.takeover.as_ref().is_some_and(is_something),
            None => false,
        }
    }

    /// The pointer's button went down on what it hovers. Every press on something clicks, here and only here, so that nothing new can forget it (Enzo): lists that wait to see if a press is a
    /// drag, sheets, N4N0's pages and the world's panel alike.
    pub fn press(&mut self, snap: &Snapshot) -> Pressed {
        let on_something = self.on_something();
        // An action already earned and not yet run keeps the facts it was pressed on.
        self.keep_earned();
        self.pressed_facts = self.list.iter().chain(self.takeover.iter()).find(|p| p.hover.is_some()).and_then(|p| p.displayed.clone()).or_else(|| self.stage.presented.as_ref().map(|(_, facts, _)| facts.clone()));
        self.pressed_at = None;
        let mut out = self.press_what(snap);
        // Only what this press opened comes out of it: a sheet opened later (a request of the service's, a view taken back) comes as it did.
        self.pressed_at = None;
        if self.drag.is_none() { self.pressed_facts = None; }
        // The button has the list now: whatever the trackpad was doing is over (a thumb resting on a MacBook's says so, and lifts seconds later).
        if self.drag.is_some() { self.scroller.taken(); }
        out.clicked |= on_something;
        out
    }

    fn web_picture_is_current(&self) -> bool {
        !self.stage.async_pages || self.action_facts().camera.web.as_ref().map(|w| &w.url) == self.web.as_ref().map(|w| &w.url)
    }

    fn action_facts(&self) -> &Facts {
        self.pressed_facts.as_ref().or_else(|| self.stage.presented.as_ref().map(|(_, f, _)| f)).unwrap_or(&self.facts)
    }

    /// The question on the Ask page's picture that shows, and whose it is.
    fn ask_presented(&self) -> Option<(u64, u64)> {
        let page = self.takeover.as_ref().filter(|p| p.shown && self.n4n0_open())?;
        let facts = page.displayed.as_ref().or_else(|| self.stage.presented.as_ref().map(|(_, f, _)| f))?;
        (facts.sheet == Some(Sheet::Social) && facts.social.open == panels::SocialKey::N4n0).then_some(facts.talk_question_id.map(|q| (facts.talk_epoch, q)))?
    }

    /// N4N0 is told, once, of a question whose card is on the picture the last turn showed: from here on what is said or
    /// pressed on the Ask page can answer it (verify3-r21 B3).
    fn say_presented(&mut self) {
        let shown = self.ask_presented();
        if shown.is_some() && shown != self.asked_shown {
            if let Some((epoch, question)) = shown {
                let stamp = orbiters_n4n0::Stamp { epoch, question: Some(question), surface: orbiters_n4n0::Surface::Overlay, seq: orbiters_n4n0::next_input() };
                self.backend.n4n0(N4n0Command::Presented { stamp: Some(stamp) });
            }
        }
        self.asked_shown = shown;
    }

    /// The stamp of a press on the Ask page: what the picture pressed showed.
    fn ask_stamp(&self) -> Option<orbiters_n4n0::Stamp> {
        let facts = self.action_facts();
        Some(orbiters_n4n0::Stamp { epoch: facts.talk_epoch, question: facts.talk_question_id, surface: orbiters_n4n0::Surface::Overlay, seq: orbiters_n4n0::next_input() })
    }

    fn press_what(&mut self, snap: &Snapshot) -> Pressed {
        let mut out = Pressed::default();
        // In front of everything, what the sheet shows takes it.
        match self.facts.sheet {
            Some(Sheet::Worlds) => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    if worlds.press_alone() {
                        out.clicked = true;
                        return out;
                    }
                }
            }
            // YouTube's History on its search (REQUEST19 2): not one of the menu's elements, the overlay's own.
            Some(Sheet::Menu) if self.takeover.as_ref().and_then(|p| p.hover) == Some(panels::history_sheet::ON_MENU) => {
                crate::usage::press(&usage_name(&Action::VideoHistory));
                out.clicked = true;
                self.act(Action::VideoHistory, snap, &mut out);
                return out;
            }
            Some(Sheet::Menu) if self.takeover.as_ref().and_then(|p| p.hover) == Some(panels::history_sheet::INSTALL_HIT) => {
                if panels::history_sheet::on_search(&self.stage.host.menu) && snap.video_cacher.can_install() {
                    self.backend.install_video_cacher();
                    out.clicked = true;
                }
                return out;
            }
            // "Keep my pose" on the Avatar state sheet.
            Some(Sheet::Menu) if self.takeover.as_ref().and_then(|p| p.hover) == Some(panels::states_sheet::KEEP_POSE_HIT) => {
                crate::usage::press(&usage_name(&Action::KeepPoseToggle));
                out.clicked = true;
                self.act(Action::KeepPoseToggle, snap, &mut out);
                return out;
            }
            // Recently watched video suggestion on empty YouTube search: one press plays (copies link).
            Some(Sheet::Menu) if self.takeover.as_ref().and_then(|p| p.hover).and_then(panels::history_sheet::recent_index).is_some() => {
                let i = self.takeover.as_ref().and_then(|p| p.hover).and_then(panels::history_sheet::recent_index).unwrap();
                crate::usage::press(&usage_name(&Action::HistoryCopy(i)));
                out.clicked = true;
                self.act(Action::HistoryCopy(i), snap, &mut out);
                self.stage.host.dirty = true;
                return out;
            }
            Some(Sheet::Menu) => {
                if let Some(panel) = self.takeover.as_mut() {
                    if let Some(element) = panel.hover {
                        let host = &mut self.stage.host;
                        let shown = self.stage.presented_scene.as_ref().and_then(|s| s.menu()).unwrap_or(&host.menu);
                        let target = if panels::states_sheet::on_states(shown) {
                            if shown.page != host.menu.page
                                || !host.menu.open
                                || shown.states != host.menu.states
                                || shown.state_page != host.menu.state_page
                                || shown.states_ready != host.menu.states_ready
                            {
                                return out;
                            }
                            if let Some(i) = panels::states_sheet::delete_index(element) {
                                let Some(state) = shown.page_states().get(i) else { return out };
                                let Some(avatar) = snap.n4n0.states.avatar_id.as_ref() else { return out };
                                if !snap.n4n0.states.states.iter().any(|s| s.id == state.id) { return out; }
                                let confirm = self.deleting_state.take().is_some_and(|(who, id, at)| {
                                    who == *avatar && id == state.id && at.elapsed() < ARM_FOR
                                });
                                if confirm {
                                    self.backend.n4n0(N4n0Command::States {
                                        action: crate::state::StateAction::Delete { id: state.id.clone() },
                                        avatar: Some(avatar.clone()),
                                    });
                                } else {
                                    self.deleting_state = Some((avatar.clone(), state.id.clone(), Instant::now()));
                                }
                                host.dirty = true;
                                out.clicked = true;
                                return out;
                            }
                            self.deleting_state = None;
                            panels::states_sheet::hit_target(shown, element)
                        } else {
                            let page = layout::shown(shown);
                            page.elements
                                .get(element)
                                .filter(|_| menu_press_compatible(shown, &host.menu, element))
                                .map(|e| e.target)
                        };
                        if let Some(target) = target {
                            panel.pressed = Some(element);
                            out.clicked = true;
                            crate::usage::press(&crate::usage::stable_name(&format!("Menu({target:?})")));
                            let was_keyboard = host.menu.shows_keyboard();
                            let effects = host.press(target);
                            let now_keyboard = host.menu.shows_keyboard();
                            let closing = host.effects(effects, snap, &self.backend) || !host.menu.open;
                            host.dirty = true;
                            if closing {
                                let _ = host;
                                self.close_sheet();
                            } else if target == Target::Field || (!was_keyboard && now_keyboard) {
                                let _ = host;
                                self.menu_typing = true;
                                self.report_menu();
                                self.dirty_takeover();
                            } else if !now_keyboard {
                                let _ = host;
                                self.menu_typing = false;
                                self.report_menu();
                            }
                        }
                        return out;
                    }
                }
            }
            _ => {}
        }
        let mut action = None;
        let mut look = None;
        let mut from = None;
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            if let Some(i) = panel.hover {
                panel.pressed = Some(i);
                panel.dirty = true;
                action = panel.items.get(i).map(|item| item.action);
                look = panel.items.get(i).map(|item| item.look);
                from = Some(panel.zone);
                self.pressed_at = panel.items.get(i).map(|item| panel.placed.rect.min + item.rect.center().to_vec2() * panel.placed.unit);
                break;
            }
        }
        // Counted where it is pressed, except a press in a list that may yet be a drag: that one when it is let go (`pressed_late`).
        if let Some(pressed) = action {
            let waits = matches!((self.facts.sheet, &look), (Some(sheet), Some(look)) if panels::scrolls_with_a_drag(sheet, look));
            if !waits && pressed != Action::Idle {
                crate::usage::press(&usage_name(&pressed));
            }
        }
        // A tool's tile or tab pressed while its page is open closes it, and VRChat's menu is there again under it (Enzo, 2026-11-11). Only a tool's own tile or tab:
        // what is pressed on the page goes on as it does.
        if let (Some(action), Some(zone)) = (action, from) {
            let a_tool = zone == Zone::SheetBack || zone == Zone::QmStrip || Zone::WING.contains(&zone) || zone.ring().is_some();
            if a_tool && panels::tool_is_open(&self.facts, action) {
                out.clicked = true;
                self.close_sheet();
                return out;
            }
        }
        if let Some(bar @ (Action::ClipSeek | Action::ClipVolume)) = action {
            if let (Some(clip), Some(p), Some(rect)) = (&mut self.clip, self.sheet_pointer,
                self.takeover.as_ref().and_then(|page| page.items.iter().find(|i| i.action == bar)).map(|i| i.rect)) {
                clip.begin(bar, rect, p.x);
                out.clicked = true;
            }
            return out;
        }
        // A capture turning on the sheet: dragged, it turns as the hand does.
        if matches!(look, Some(panels::Look::BigPicture(_))) {
            if let (Some(view), Some(p)) = (&self.sheet_view, self.sheet_pointer) {
                view.hold(true);
                self.turning = Some(p);
            }
            return out;
        }
        // A list's own empty space can be dragged too.
        if look.is_none() && self.facts.opened.is_none() && self.sheet_pointer.is_some() && matches!(self.facts.sheet, Some(Sheet::Pictures | Sheet::Instances | Sheet::Results | Sheet::VideoHistory | Sheet::Social)) {
            self.throw = 0.0;
            self.drag = Some(Drag::new(self.facts.gallery_scroll, None, false));
            return out;
        }
        // Along the bar of colours: seen as it moves, saved when let go.
        if action == Some(Action::Set(panels::Pick::Hue)) {
            if let Some(p) = self.sheet_pointer {
                self.show_hue(panels::hue_at(p.x));
            }
            return out;
        }
        // Along a smoothing slider: seen as it moves, saved when let go.
        if let Some(Action::Set(panels::Pick::SmoothingBar(which))) = action {
            if let Some(p) = self.sheet_pointer {
                // Only in a build the VR sandbox started: its press script reads it (camera-layout-9); a person's log does not get it.
                if self.smoothing_held.is_none() && crate::steamvr_start::sandbox_test_app() {
                    super::vr_log::line(&format!("sheet: smoothing {which:?} held at {} ms", panels::smoothing_at(p.x))); // i18n: not shown (a log's line)
                }
                self.smoothing_held = Some((which, panels::smoothing_at(p.x)));
            }
            return out;
        }
        // Across the FPS booster's stops: seen as it moves, chosen when let go.
        if let Some(Action::Set(panels::Pick::Booster(panels::BoosterPick::Level(level)))) = action {
            self.booster_held = Some(self.sheet_pointer.map_or(level, |p| panels::booster_level_at(p.x)));
            return out;
        }
        // The volume's level: grabbed where pressed, set as it is dragged and where it is let go (as the timeline is held).
        if action == Some(Action::VolumeBar) {
            if let Some(percent) = self.sheet_pointer.and_then(|p| panels::volume_at(&self.facts, p.x)) {
                self.volume_held = Some(percent);
                self.volume_late = Some(percent);
            }
            return out;
        }
        // Along what plays: where it is held, and moved there when let go.
        if action == Some(Action::Timeline) {
            if let Some(p) = self.sheet_pointer {
                self.seeking = panels::timeline_fraction(&self.facts, p.x);
            }
            return out;
        }
        // The scroll bar goes where the pointer is.
        if action == Some(Action::ScrollBar) {
            self.throw = 0.0;
            self.drag = Some(Drag::new(self.facts.gallery_scroll, None, true));
            return out;
        }
        // In a list a press waits: it may be a drag, of the list and not of what it began on.
        if let (Some(sheet), Some(look)) = (self.facts.sheet, look) {
            if panels::scrolls_with_a_drag(sheet, &look) {
                self.throw = 0.0;
                self.drag = Some(Drag::new(self.facts.gallery_scroll, action, false));
                return out;
            }
        }
        let Some(action) = action else { return out };
        // The share buttons and the chooser act when let go on what was pressed ([`Panels::release`]).
        if commits_on_release(action) {
            self.share_held = Some(action);
            return out;
        }
        self.act(action, snap, &mut out);
        out
    }

    fn stop_clip(&mut self) {
        if self.clip.take().is_some() {
            self.facts.opened = None;
            self.facts.clip = None;
            self.stage.cache.retain(|f| f.facts.clip.is_none());
            self.dirty_takeover();
        }
    }

    /// Shows tile `n` on the sheet, large: a capture turning in 3D, on the desktop too, as a press shows it in 3D; a picture as it is.
    fn open_tile(&mut self, n: usize, snap: &Snapshot) {
        let Some(recent) = self.recents.tile(n) else { return };
        self.clip = (recent.kind() == panels::RecentKind::Video).then(|| clip::Playback::open(recent.key.clone()));
        self.facts.clip = self.clip.as_ref().map(|c| c.info.clone());
        self.sheet_view = (recent.kind() == panels::RecentKind::Capture).then(|| sheet_view::SheetView::open(recent.key.clone(), !snap.settings.reduce_motion));
        self.view_texture = None;
        self.view_frame = None;
        self.view_state = None;
        self.view_plate.clear();
        self.facts.opened = Some(n);
        self.recents.big = None;
        if self.clip.is_none() { self.recents.open_big(n); }
        self.gallery_dirty();
    }

    /// Something pressed on the FPS booster's sheet. The level is a setting like any other, so that the window shows it too;
    /// the rest goes to the service, through which it reaches whatever does it.
    fn booster_pick(&mut self, pick: panels::BoosterPick, snap: &Snapshot) {
        use crate::booster::Command;
        use orbiters_booster::engine::Request;
        use orbiters_booster::Level;
        use panels::BoosterPick as P;
        let level_patch = |level: Level| serde_json::json!({ "booster": { "level": level } });
        match pick {
            P::Level(Level::Avatars) if !snap.settings.booster.avatars_told => self.booster_asking = true,
            P::Level(level) => {
                self.booster_asking = false;
                self.backend.patch_settings(level_patch(level));
            }
            P::Understood => {
                self.booster_asking = false;
                self.backend.patch_settings(serde_json::json!({ "booster": { "level": Level::Avatars, "avatars_told": true } }));
            }
            P::StayOnPicture => {
                self.booster_asking = false;
                self.backend.patch_settings(level_patch(Level::Picture));
            }
            P::Details(on) => self.booster_details = on,
            P::Test(kind) => self.backend.booster(Command::Overlay(Request::TestAnyway(kind))),
            P::PutBack => self.backend.booster(Command::PutBack),
            P::OpenLogs => self.backend.booster(Command::OpenLogs),
            P::Done => {
                if let Some(item) = snap.booster.overlay.report.guide.item() {
                    self.backend.booster(Command::GuidedDone(item));
                }
            }
            P::Next => self.backend.booster(Command::Overlay(Request::GuidedNext)),
            P::Previous => self.backend.booster(Command::Overlay(Request::GuidedBack)),
            P::PutBackDone => self.backend.booster(Command::PutBackDone),
            P::HoldTest(on) => self.backend.booster(Command::Overlay(Request::HoldTestChange(on))),
            P::Crash => self.backend.booster(Command::Overlay(Request::SimulateCrash)),
            P::TestLoad(on) => self.backend.booster(Command::TestLoad(on)),
            P::Report => self.backend.booster(Command::WriteTestReport),
            P::StopTest => self.backend.booster(Command::Overlay(Request::StopTest)),
        }
    }

    /// Something chosen on the sheet of settings: saved as any setting is, in a field or two of its own, and seen at once.
    fn set(&mut self, pick: panels::Pick, snap: &Snapshot) {
        use orbiters_core::settings::MenuLook;
        let retro = snap.settings.orbit.theme == MenuLook::Retro;
        let colour = |c: [u8; 3]| if retro { serde_json::json!({ "orbit": { "retro_color": c } }) } else { serde_json::json!({ "orbit": { "accent": c, "accent_own": true } }) };
        let patch = match pick {
            panels::Pick::Layout(layout) => serde_json::json!({ "orbit": { "layout": layout } }),
            // Where it shows: around VRChat's window, or in the headset (each kept apart).
            panels::Pick::PageSize(up) => {
                let size = snap.settings.orbit.page_size_step(self.facts.desktop, up);
                if self.facts.desktop { serde_json::json!({ "orbit": { "page_size_desktop": size } }) } else { serde_json::json!({ "orbit": { "page_size_vr": size } }) }
            }
            panels::Pick::Motion(motion) => serde_json::json!({ "orbit": { "vr_motion": motion } }),
            panels::Pick::Theme(theme) => serde_json::json!({ "orbit": { "theme": theme } }),
            panels::Pick::Rendering(rendering) => serde_json::json!({ "orbit": { "rendering": rendering } }),
            panels::Pick::Pictures(keep) => serde_json::json!({ "orbit": { "retro_pictures": keep } }),
            panels::Pick::Swatch(i) => colour(panels::SWATCHES[i]),
            // Pressed and dragged: see `press`, `hover` and `release`.
            panels::Pick::Hue | panels::Pick::SmoothingBar(_) | panels::Pick::Booster(panels::BoosterPick::Level(_)) => return,
            panels::Pick::VoiceOn(on) => serde_json::json!({ "performance": { "record_mic": on } }),
            panels::Pick::VoiceMic(after) => serde_json::json!({ "performance": { "mic_device": panels::mic_after(&self.facts.mic_choices, &snap.settings.performance.mic_device, after) } }),
            panels::Pick::N4n0Mic(after) => serde_json::json!({ "n4n0": { "mic_device": panels::mic_after(&self.facts.mic_choices, &snap.settings.n4n0.mic_device, after) } }),
            panels::Pick::Booster(pick) => {
                self.booster_pick(pick, snap);
                return;
            }
            panels::Pick::Smoothing(on) => serde_json::json!({ "tracking": { "enabled": on } }),
            panels::Pick::SmoothingReset => orbiters_core::settings::OrbitSettings::smoothing_reset_patch(),
            panels::Pick::Translate(pick) => {
                use panels::TranslatePick;
                match pick {
                    // On the desktop, On is also the desktop's own: VRChat's window is read from then on (verify2-r15 S3).
                    TranslatePick::On(on) if self.facts.desktop => serde_json::json!({ "translate": { "enabled": on, "window_on": on } }),
                    TranslatePick::On(on) => serde_json::json!({ "translate": { "enabled": on } }),
                    TranslatePick::Provider(p) => serde_json::json!({ "translate": { "provider": p } }),
                    TranslatePick::Into(after) => serde_json::json!({ "translate": { "target": panels::target_after(&crate::overlay::translate::target(&snap.settings), after) } }),
                    TranslatePick::KeepEnglish(keep) => serde_json::json!({ "translate": { "keep_english": keep } }),
                    TranslatePick::Show(show) => serde_json::json!({ "translate": { "show": show } }),
                    TranslatePick::Camera(on) => serde_json::json!({ "translate": { "camera": on } }),
                    TranslatePick::Agree if self.facts.desktop => serde_json::json!({ "translate": { "orbiters_agreed_window": true } }),
                    TranslatePick::Agree => serde_json::json!({ "translate": { "orbiters_agreed": true } }),
                }
            }
            panels::Pick::Language(after) => crate::language::patch(panels::language_after(crate::language::chosen(&snap.settings), after)),
            panels::Pick::Sound(after) => {
                let now = snap.settings.vr_audio.output.as_ref();
                let at = now.and_then(|e| self.audio_outputs.iter().position(|o| o.id == e.id || o.name == e.name));
                let count = self.audio_outputs.len() + 1;
                // Leaving it as it is, then each device, round.
                let place = at.map_or(0, |i| i + 1);
                let next = if after { (place + 1) % count } else { (place + count - 1) % count };
                let output = next.checked_sub(1).and_then(|i| self.audio_outputs.get(i));
                serde_json::json!({ "vr_audio": { "output": output } })
            }
        };
        self.backend.patch_settings(patch);
    }

    /// What a press on `action` does.
    fn act(&mut self, action: Action, snap: &Snapshot, out: &mut Pressed) {
        out.clicked = action != Action::Idle;
        // A tile pressed once waits for its own second press: anything else pressed lets it go.
        if !matches!(action, Action::QuitAll | Action::QuitStage(_) | Action::Idle) {
            self.armed = None;
        }
        // Whatever it sends is for the member the picture pressed showed.
        self.backend.shown(self.action_facts().talk_epoch, orbiters_n4n0::Surface::Overlay);
        // The way back (batch 1206, Enzo: "a lot of time it just closes the page and doesn't go back to the previous one"): whatever this press does, a
        // tile, a tab, a chip, a link on a page, if another screen shows after it, the one before is on the way back, by the press that shows it again
        // as it was. Until then only a list of openers counted, and a screen opened by any other press (All tools' Resources and Servers chips, the FPS
        // booster, Translation, a card's link) left nothing to come back to: Back closed the page.
        let before = self.screen();
        let back_to = self.reopens_now();
        self.act_on(action, snap, out);
        self.note_the_way(action, before, back_to);
    }

    /// The screen up: its sheet and name.
    fn screen(&self) -> Option<(Sheet, String)> {
        self.facts.sheet.map(|sheet| (sheet, self.facts.sheet_title.clone()))
    }

    /// The press that shows the screen up now again as it is: on the way back when another screen comes after it ([`Panels::act`]). What it held
    /// (its scroll, the picture or world open on it, N4N0's page) is kept by [`Panels::keep_screen`] and comes back with it.
    fn reopens_now(&self) -> Option<Action> {
        let sheet = self.facts.sheet?;
        Some(match sheet {
            Sheet::All => Action::All,
            Sheet::Pictures if self.social_picking => Action::SocialAttach,
            Sheet::Pictures => Action::Pictures,
            Sheet::Menu | Sheet::Results => Action::Page(page_target(&self.facts.sheet_title)?),
            Sheet::Worlds => Action::Worlds,
            Sheet::Instances => Action::Page(Target::Instances),
            Sheet::Settings => Action::Settings,
            Sheet::Tracking => Action::Page(Target::Tracking),
            Sheet::Mics => Action::Page(Target::Microphones),
            Sheet::Booster => Action::Booster,
            Sheet::Translate => Action::Translate,
            Sheet::VideoHistory => Action::VideoHistory,
            Sheet::AvatarGun => Action::AvatarGun,
            Sheet::PublicAvatars => Action::PublicAvatars,
            Sheet::Social => Action::SocialOpen(self.social.open),
            Sheet::ServiceStatus => Action::ServiceStatus,
            Sheet::Footprint => Action::Footprint,
            Sheet::FreeSpace => Action::FreeSpace,
        })
    }

    fn free_space_choice_now(&self, snap: &Snapshot) -> crate::parts::quick_clean::Choice {
        if self.free_space_choice_snap.as_ref() == Some(&snap.settings.quick_clean_choice) {
            if let Some(c) = &self.free_space_choice {
                return c.clone();
            }
        }
        snap.settings.quick_clean_choice.clone().unwrap_or_else(|| snap.quick_clean.default_choice())
    }

    fn refresh_free_space_bytes(&mut self, snap: &Snapshot) {
        let now_day_secs = (time::OffsetDateTime::now_utc().unix_timestamp() / 86_400) * 86_400;
        let choice = self.free_space_choice_now(snap);
        // The live estimate (batch 1214): VRChat's downloads counted while it runs, as in the window.
        let bytes = snap.quick_clean.estimate(&choice, now_day_secs);
        let kept = if self.facts.sheet == Some(Sheet::FreeSpace) {
            snap.quick_clean.captures.iter().filter(|c| c.kept).count()
        } else {
            0
        };
        self.free_space_clean_key = Some(free_space_key(&snap.quick_clean, kept));
        self.free_space_choice_seen = Some(snap.settings.quick_clean_choice.clone());
        let prev_text = panels::free_space_chip_words(self.free_space_bytes);
        let next_text = panels::free_space_chip_words(bytes);
        self.free_space_bytes = bytes;
        self.facts.free_space_bytes = bytes;
        if prev_text != next_text {
            for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetCorner) {
                panel.dirty = true;
            }
        }
    }

    fn set_free_space_choice(&mut self, snap: &Snapshot, choice: crate::parts::quick_clean::Choice) {
        self.free_space_choice_snap = Some(snap.settings.quick_clean_choice.clone());
        self.free_space_choice = Some(choice.clone());
        self.backend.patch_settings(serde_json::json!({ "quick_clean_choice": choice }));
        self.refresh_free_space_bytes(snap);
        self.dirty_takeover();
    }

    /// After a press: the screen that was goes on the way back when another one shows now (or the press opened another of the same sheet, as Social's
    /// conversation from the quick menu). Going back, or a press that put the way right itself, adds nothing; a closed sheet's way is gone with it.
    fn note_the_way(&mut self, action: Action, before: Option<(Sheet, String)>, back_to: Option<Action>) {
        if std::mem::take(&mut self.navigated) || self.going_back {
            return;
        }
        let after = self.screen();
        if after.is_none() || before.is_none() {
            return;
        }
        let now = self.reopens_now();
        let moved = after != before || (Self::opens_a_screen(action) && now != back_to);
        let Some(back_to) = back_to.filter(|_| moved && now != back_to) else { return };
        // Only a screen that can be shown again; the same one twice in a row is one step.
        if self.trail.last() != Some(&back_to) {
            self.trail.push(back_to);
        }
        if self.trail.len() > TRAIL_MOST {
            self.trail.remove(0);
        }
    }

    fn act_on(&mut self, action: Action, snap: &Snapshot, out: &mut Pressed) {
        match action {
            Action::Back => self.go_back(snap, out),
            // By the menu's own press, so it does here what it does on N4N0's page: that says so, and offers Drop once it was copied.
            // Greyed where the avatar cannot drop a card (F3): pointed at, it says why; pressed, it does nothing, and above all does not mark the link copied
            // when the clipboard never had it.
            Action::PlayingLink(Target::DropPlaying) if !self.stage.host.menu.can_drop => self.drop_refused(snap),
            Action::PlayingLink(Target::DropPlaying) if self.drop_blocked(snap) => {}
            Action::PlayingLink(target) => {
                let host = &mut self.stage.host;
                // Drop link is beside Copy link on All tools: it drops in one press, as the menu's own Drop does once copied (without touching the clipboard).
                if target == Target::DropPlaying {
                    if let Some(video) = host.menu.media.as_ref().and_then(|m| m.video.clone()) {
                        host.menu.copied = Some(video);
                    }
                }
                let effects = host.press(target);
                let dropped = effects.iter().find_map(|e| if let Effect::Drop { link, .. } = e { Some(link.clone()) } else { None });
                host.effects(effects, snap, &self.backend);
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
                if let Some(link) = dropped {
                    self.drop_asked(link, snap);
                } else if target == Target::DropPlaying {
                    self.drop_said(tr("No card came out"), tr("Nothing from YouTube plays now."));
                }
            }
            Action::MicDefault(i) => self.mic_default(i),
            Action::Worlds => {
                if self.worlds_here {
                    let kept = self.worlds_opened;
                    self.open_sheet(Sheet::Worlds, mark("Worlds in 3D"), snap);
                    self.worlds_opened = true;
                    if let Some(worlds) = self.stage.worlds.as_mut() {
                        worlds.set_moves(!snap.settings.reduce_motion);
                        // It keeps its search, its list and where it was. The first time it opens as ever.
                        if kept {
                            worlds.come_back(self.stage.host.menu.layout);
                        } else {
                            worlds.open_panel(self.stage.host.menu.layout);
                        }
                    }
                } else {
                    out.worlds = true;
                }
            }
            Action::All => self.open_sheet(Sheet::All, mark("All tools"), snap),
            Action::QuitCancel => {
                self.armed = None;
            }
            Action::QuitStage(stage) => {
                if self.armed.is_some_and(|(a, at)| a == Action::QuitAll && at.elapsed() < ARM_FOR)
                    && (stage != crate::parts::quit_all::Stage::VirtualDesktop || snap.virtual_desktop_active)
                {
                    self.quit_selection.toggle(stage);
                    self.armed = Some((Action::QuitAll, Instant::now()));
                }
            }
            Action::QuitAll => {
                let second = self.armed.take().is_some_and(|(a, at)| a == action && at.elapsed() < ARM_FOR);
                // Under way and still cancellable: this press cancels it (batch 1202).
                if snap.quit_all.state.can_cancel() {
                    self.backend.cancel_quit();
                } else if second {
                    self.quit_selection.virtual_desktop &= snap.virtual_desktop_active;
                    if self.quit_selection.any() {
                        self.backend.quit_everything(self.quit_selection);
                    }
                } else if !snap.quit_all.state.under_way() {
                    self.quit_selection = crate::parts::quit_all::Selection::all(snap.virtual_desktop_active);
                    self.armed = Some((action, Instant::now()));
                }
            }
            // Round 5: their sheets, laid out for a laser (the page itself is one press further).
            Action::ServiceStatus => {
                self.open_sheet(Sheet::ServiceStatus, mark("VRChat servers"), snap);
                self.backend.vrchat_status(false);
            }
            Action::Footprint => {
                self.open_sheet(Sheet::Footprint, mark("Footprint"), snap);
                panels::footprint_sheet::watch(&*self.backend);
            }
            // A first-person video starts, or the video recording stops (batch 1214); shown in a headset by the capsule at the top
            // of the view, on a screen by the floating badge.
            // Record starts one, Stop stops the very video it showed: a press never does the other (REC-05).
            Action::RecordView => match snap.video_rec.state {
                crate::state::VideoRecState::Idle => self.backend.view_video(!self.facts.desktop),
                crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording => self.backend.stop_video(snap.video_rec.session),
                crate::state::VideoRecState::Stopping => out.clicked = false,
            },
            Action::FreeSpace if self.facts.sheet == Some(Sheet::FreeSpace) => self.go_back(snap, out),
            Action::FreeSpace => {
                self.open_sheet(Sheet::FreeSpace, panels::free_space_sheet::TITLE, snap);
                if self.free_space_tab == panels::FreeSpaceTab::Move {
                    self.backend.look_pictures();
                }
                if snap.quick_clean.state == crate::parts::quick_clean::State::Unknown {
                    self.backend.quick_clean(crate::parts::quick_clean::Ask::Measure);
                }
            }
            Action::FreeSpaceTab(tab) => {
                if self.free_space_tab != tab {
                    if tab == panels::FreeSpaceTab::Move {
                        // Looked at once, in the background: where VRChat's pictures are and how many a press moves.
                        self.backend.look_pictures();
                    }
                    self.free_space_tab = tab;
                    self.facts.gallery_scroll = 0.0;
                    self.gallery_to = 0.0;
                    self.throw = 0.0;
                    self.dirty_takeover();
                }
            }
            Action::FreeSpaceSelectAll => {
                let mut choice = self.free_space_choice_now(snap);
                choice.ticked = snap.quick_clean.rows.iter().map(|r| r.id.clone()).collect();
                self.set_free_space_choice(snap, choice);
            }
            Action::FreeSpaceSelectNone => {
                let mut choice = self.free_space_choice_now(snap);
                choice.ticked.clear();
                self.set_free_space_choice(snap, choice);
            }
            Action::FreeSpaceToggleRow(i) => {
                if let Some(row) = snap.quick_clean.rows.get(i) {
                    let mut choice = self.free_space_choice_now(snap);
                    if choice.ticked.contains(&row.id) {
                        choice.ticked.retain(|id| id != &row.id);
                    } else {
                        choice.ticked.push(row.id.clone());
                    }
                    self.set_free_space_choice(snap, choice);
                }
            }
            Action::FreeSpaceToggleCaptures => {
                self.free_space_captures_open = !self.free_space_captures_open;
                self.dirty_takeover();
            }
            Action::FreeSpaceAge(days) => {
                let mut choice = self.free_space_choice_now(snap);
                choice.age_days = days;
                self.set_free_space_choice(snap, choice);
            }
            Action::FreeSpaceToggleCapture(i) => {
                if let Some(c) = snap.quick_clean.captures.get(i) {
                    self.backend.quick_clean(crate::parts::quick_clean::Ask::Keep { dir: c.dir.clone(), keep: !c.kept });
                }
            }
            Action::FreeSpaceClean => {
                // What the sheet showed: the rows that free now, the ages judged at the moment it drew them (review C1, C6).
                let choice = self.free_space_choice_now(snap);
                self.backend.quick_clean(snap.quick_clean.request(&choice, self.facts.free_space.now_day_secs));
            }
            Action::FreeSpaceMovePick(i) => {
                if i < snap.settings.picture_folders.len() {
                    self.free_space_move_choice = Some(i);
                    self.dirty_takeover();
                }
            }
            Action::FreeSpaceMoveGo => {
                let idx = self.free_space_move_choice.filter(|i| *i < snap.settings.picture_folders.len())
                    .or_else(|| (!snap.settings.picture_folders.is_empty()).then_some(0));
                if let Some(dest) = idx.and_then(|i| snap.settings.picture_folders.get(i)).cloned() {
                    self.backend.move_pictures(snap.picture_move.source.clone(), dest);
                }
            }
            Action::StatusPage => self.open_in_browser(crate::controller::vrchat_service::PAGE),
            Action::StatusRetry => self.backend.vrchat_status(true),
            // One press, the feature its row's reason names off (batch 1213): the same settings as its own switch.
            Action::FootprintOff(off) => {
                if let Some(patch) = off.patch() {
                    self.backend.patch_settings(patch);
                }
                if let Some(command) = off.command() {
                    self.backend.n4n0(command);
                }
            }
            Action::Pictures => {
                self.social_picking = false;
                self.open_sheet(Sheet::Pictures, panels::MEDIA, snap);
            }
            // Picking a picture for Social's message: the picture pressed goes on the message, and Social comes back.
            // Uses the same shared `invite_picture::can_send_item` rule that filtered the picker before showing.
            Action::Capture(n) if self.social_picking && self.recents.set.is_none() => {
                let rule = self.social_pick_rule(snap);
                self.social_picking = false;
                let picked = self.recents.tile(n).and_then(|recent| {
                    use crate::controller::invite_picture::{can_send_item, ItemKind};
                    match &recent.source {
                        crate::worlds::Picture::Shot { path, .. }
                            if !recent.session && can_send_item(rule.send, rule.vrchat_plus, rule.friend_has_orbiters, ItemKind::FlatPhoto(path)).is_ok() =>
                        {
                            Some((path.clone(), recent.title.clone(), recent.image.clone()))
                        }
                        _ => None,
                    }
                });
                match picked {
                    Some((path, title, image)) => {
                        self.social_thumb = image.map(|i| (format!("attached {}", path.display()), i)); // i18n: not shown (a key of the picture cache)
                        self.social.attached = Some((path, title));
                    }
                    None => {
                        if let Some(to) = self.social_person(snap) {
                            let why = crate::controller::invite_picture::can_send_item(
                                rule.send,
                                rule.vrchat_plus,
                                rule.friend_has_orbiters,
                                crate::controller::invite_picture::ItemKind::Capture3d,
                            )
                            .err()
                            .map(crate::controller::invite_picture::denied_text)
                            .unwrap_or_else(|| orbiters_i18n::tr("Only a picture can go with an invite: choose one of your pictures."));
                            self.social.said = Some((to, false, why.to_string(), Instant::now()));
                        }
                    }
                }
                self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
                // Back where the picture was asked for: the picker is not a step on the way back.
                if matches!(self.trail.last(), Some(Action::SocialOpen(_) | Action::Social)) {
                    self.trail.pop();
                }
                self.navigated = true;
            }
            Action::Capture(n) => {
                // A tile standing for several captures of one place opens to them; Back shows the whole gallery again.
                if self.recents.set.is_none() && self.facts.recent.get(n).is_some_and(|t| t.count > 1) {
                    if let Some(title) = self.recents.tile(n).map(|recent| recent.title.clone()) {
                        self.facts.gallery_set = Some(shown_title(&title));
                        self.recents.set_members = self.recents.loaded.iter().filter(|l| l.at == Some(n)).map(|l| l.key.clone()).collect();
                        self.recents.set = Some(title);
                        self.facts.gallery_scroll = 0.0;
                        self.gallery_to = 0.0;
                        self.throw = 0.0;
                        self.gallery_dirty();
                    }
                    return;
                }
                let Some(recent) = self.recents.tile(n) else { return };
                match recent.kind() {
                    panels::RecentKind::Capture if self.worlds_here && !self.facts.desktop => {
                        self.local_asked.push(super::worlds::Relayed::ShowLocal { dir: recent.key.clone(), name: shown_title(&recent.title), changed: recent.modified });
                    }
                    // Its caption says why not.
                    panels::RecentKind::NoView => out.clicked = false,
                    // A deferred press must not start sound after the menu went away.
                    panels::RecentKind::Video => {
                        if self.open.is_some() && self.facts.sheet == Some(Sheet::Pictures) && !self.hidden {
                            self.open_tile(n, snap);
                        }
                    }
                    // Nothing shows around the person with no headset: seen here first, as a picture is, with the app's window as what is next.
                    panels::RecentKind::Capture | panels::RecentKind::Picture => {
                        self.open_tile(n, snap);
                    }
                }
            }
            // A 3D picture's buttons on its tile (batch 1201 B): around the person or small, as the 3D worlds' page asks (the way first,
            // then the capture); Share to … on N4N0's History on the sheet; Hide.
            Action::Tile(n, act) => {
                let Some(recent) = self.recents.tile(n).filter(|r| r.kind() == panels::RecentKind::Capture && self.worlds_here && !self.facts.desktop) else { return };
                let (key, name, changed) = (recent.key.clone(), shown_title(&recent.title), recent.modified);
                let showing = panels::tile_showing(&self.facts, n);
                match act {
                    panels::TileAct::Around | panels::TileAct::Small => {
                        let small = act == panels::TileAct::Small;
                        self.local_asked.push(super::worlds::Relayed::View(super::worlds::panel::Action::Small(small)));
                        if !showing {
                            self.local_asked.push(super::worlds::Relayed::ShowLocal { dir: key, name, changed });
                        }
                    }
                    panels::TileAct::Share => self.share_capture(&key, snap),
                    panels::TileAct::Hide if showing => {
                        if let Some(worlds) = self.stage.worlds.as_mut() {
                            worlds.hide_view();
                        }
                    }
                    panels::TileAct::Hide => out.clicked = false,
                }
            }
            Action::Filter(filter) => {
                if self.facts.gallery_filter != filter {
                    self.facts.gallery_filter = filter;
                    self.facts.gallery_scroll = 0.0;
                    self.gallery_to = 0.0;
                    self.throw = 0.0;
                    self.gallery_dirty();
                }
            }
            Action::FullView => {
                self.facts.view_full = !self.facts.view_full;
                self.gallery_dirty();
            }
            Action::ClipToggle => {
                if let Some(clip) = &self.clip { clip.toggle(); }
            }
            Action::ClipSeek | Action::ClipVolume => {}
            Action::PictureBack => {
                self.stop_clip();
                self.facts.opened = None;
                self.facts.view_full = false;
                self.recents.big = None;
                self.gallery_dirty();
            }
            Action::PictureStep(after) => {
                if let Some(n) = self.facts.opened.and_then(|n| panels::picture_beside(&self.facts, n, after)) {
                    self.open_tile(n, snap);
                }
            }
            // It says why not, under the pointer.
            Action::Picture(_) if self.facts.no_kit => out.clicked = false,
            Action::Picture(mode) => {
                self.facts.picture_mode = Some(mode);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
                let host = &mut self.stage.host;
                // The length the tiles show, even one chosen a moment ago that the settings do not have yet.
                host.menu.photo_length = orbiters_n4n0::menu::photo_length(self.facts.length);
                let mut effects = host.press(Target::TakeOf(mode));
                // On the desktop the camera cannot be open under these menus, so the picture is asked for and waits for it.
                let mut waits = None;
                if self.facts.desktop {
                    for effect in &mut effects {
                        if let Effect::Photo3d { timer, length, mode } = *effect {
                            waits = Some(timer);
                            *effect = Effect::PhotoChoice { timer, length, mode };
                        }
                    }
                }
                host.effects(effects, snap, &self.backend);
                if let Some(seconds) = waits {
                    self.backend.n4n0(crate::ipc::N4n0Command::Photo3DWhenCamera { seconds });
                }
            }
            // Off, 3, 5, 10 s, then off again: the timer of N4N0's menu and of every 3D picture's button, kept (Enzo 2026-12-03).
            Action::PictureTimer => {
                let host = &mut self.stage.host;
                let next = (TIMERS.iter().position(|t| *t == host.menu.photo_timer).unwrap_or(0) + 1) % TIMERS.len();
                let effects = host.press(Target::Timer(next as u8));
                host.effects(effects, snap, &self.backend);
                self.facts.timer = TIMERS[next];
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            // The headset's cluster (batch 1206): a timer's chip sets that timer (the same one as every 3D picture's button, kept), and closes "…".
            Action::PictureTimerSet(seconds) => {
                let host = &mut self.stage.host;
                if let Some(at) = TIMERS.iter().position(|t| *t == seconds) {
                    let effects = host.press(Target::Timer(at as u8));
                    host.effects(effects, snap, &self.backend);
                    self.facts.timer = seconds;
                }
                self.camera_more = false;
                self.camera_dirty();
            }
            Action::PictureLengthSet(length) => {
                self.length_held = Some((length, Instant::now()));
                self.facts.length = length;
                let mut settings = snap.settings.clone();
                settings.photo_3d = length;
                self.backend.save_changes(&snap.settings, &settings);
                self.camera_dirty();
            }
            Action::CameraMore => {
                self.camera_more = !self.camera_more;
                self.camera_dirty();
            }
            // Over the camera, or above a hand: kept in the settings, so that they open where they were left.
            Action::CameraToolsOn(on) => {
                self.camera_tools_held = Some((on, Instant::now()));
                self.facts.camera.tools_on = on;
                let mut settings = snap.settings.clone();
                settings.orbit.camera_tools_on = on;
                self.backend.save_changes(&snap.settings, &settings);
                self.camera_dirty();
            }
            // 1, 4, 8 s, then 1 s again: the Capture page's setting, shown on both 3D tiles.
            Action::PictureLength => {
                let length = panels::next_length(self.facts.length);
                self.length_held = Some((length, Instant::now()));
                self.facts.length = length;
                let mut settings = snap.settings.clone();
                settings.photo_3d = length;
                self.backend.save_changes(&snap.settings, &settings);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            // Beside VRChat's camera alone, whose picture it records (Enzo, F14 and F15): no other part has Record, and this one does nothing elsewhere.
            Action::Record => {
                self.camera_more = false;
                if self.camera_tools_up() && !self.facts.capture_busy {
                    self.backend.start_camera_recording();
                } else {
                    out.clicked = false;
                }
            }
            // Stop only, never a start: pressed again while it stops, nothing.
            Action::StopRecording => {
                let live = !snap.capture.photo_3d && matches!(snap.capture.state, CaptureState::Starting | CaptureState::Recording | CaptureState::Paused);
                if live && self.stop_asked.is_none_or(|at| at.elapsed() >= STOP_SAID_FOR) {
                    self.stop_asked = Some(Instant::now());
                    self.backend.stop_capture();
                    for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                        panel.dirty = true;
                    }
                } else {
                    out.clicked = false;
                }
            }
            // Measured by `vr.rs` on its next turn; a press while it measures does nothing.
            Action::CameraDismiss => self.dismiss_camera = true,
            Action::CameraReposition => {
                // Greyed until the avatar's pattern lands ([`camera_reposition::MEASURES`]): a press does nothing; pointed, it says why.
                if !camera_reposition::MEASURES || self.camera_reposition == Some(camera_reposition::Shown::Measuring) {
                    out.clicked = false;
                } else {
                    self.reposition_asked = true;
                }
            }
            // Back to what was measured for the avatar worn (`vr.rs`), the person's lining up forgotten; lining up ends.
            Action::CameraLineUpReset => {
                self.camera_line_up = panels::LineUp::Hidden;
                self.line_up_result = None;
                self.line_up_reset = true;
                self.camera_dirty();
            }
            // Lining the tools up with VRChat's camera by hand: begun, or Done (kept by `vr.rs` for the avatar worn).
            Action::CameraLineUp => {
                if self.camera_line_up == panels::LineUp::On {
                    self.camera_line_up = panels::LineUp::Hidden;
                    self.line_up_done = true;
                } else {
                    self.line_up_result = None;
                    self.camera_line_up = panels::LineUp::On;
                }
                self.camera_dirty();
            }
            // The camera's own scan: around the camera, no page (Enzo, F17).
            Action::CameraQr => {
                self.backend.camera_qr(self.facts.camera.qr == panels::CameraQr::Off);
                self.camera_dirty();
            }
            // The camera's Links button (batch 1215): one read on a press; pressed again while it reads or its links show, they go.
            Action::CameraLinks => {
                let shown = self.facts.camera.links.busy() || matches!(self.facts.camera.links, panels::CameraLinks::Found(_));
                self.backend.camera_links(!shown);
                self.camera_dirty();
            }
            Action::CameraLinksClose => {
                self.backend.camera_links(false);
                self.camera_dirty();
            }
            // A link picked: the service opens it as a QR code's link (`Qr::Found`, which [`Panels::follow`] opens over the camera or in the browser).
            Action::CameraLinkOpen(i) => {
                if let Some(link) = panels::links_picker::links(&self.facts).get(i) {
                    self.backend.camera_link_open(link.url.clone());
                }
                self.camera_dirty();
            }
            // Quick MP4 video from VRChat's stream camera.
            Action::CameraVideo => {
                use crate::state::VideoRecState;
                match snap.video_rec.state {
                    VideoRecState::Idle => {
                        self.camera_framing_open = false;
                        self.backend.start_video(!self.facts.desktop, self.facts.sheet == Some(Sheet::All));
                        self.camera_dirty();
                    }
                    VideoRecState::Starting | VideoRecState::Recording => {
                        self.backend.stop_video(snap.video_rec.session);
                        self.camera_dirty();
                    }
                    VideoRecState::Stopping => {
                        out.clicked = false;
                    }
                }
            }
            Action::CameraFraming => {
                self.camera_framing_open = !self.camera_framing_open;
                self.camera_dirty();
            }
            Action::FramingSet(guide) => {
                let mut settings = snap.settings.clone();
                settings.video.framing = guide;
                self.facts.camera.framing = guide;
                self.backend.save_changes(&snap.settings, &settings);
                self.camera_dirty();
            }
            Action::FramingCropToggle => {
                let mut settings = snap.settings.clone();
                settings.video.crop_to_guide = !settings.video.crop_to_guide;
                self.facts.camera.crop_to_guide = settings.video.crop_to_guide;
                self.backend.save_changes(&snap.settings, &settings);
                self.camera_dirty();
            }
            // Call while calls are not open to this account: the caption's note says why for a few seconds, nothing opens.
            Action::Page(Target::Call) if self.facts.calls_soon => {
                self.facts.note = Some((tr!("{tool} · Coming soon", tool = tr_ctx("voice call", "Call")), tr(panels::CALLS_SOON_WHY).to_string()));
                self.note.until = Some(Instant::now() + NOTE_FOR);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            // Call in the conversation of a friend Orbiters cannot ring (greyed out): why, for a few seconds; nothing opens.
            Action::Page(Target::Call) if self.facts.sheet == Some(Sheet::Social) && self.facts.social.call_no.is_some() => {
                self.facts.note = Some((tr_ctx("voice call", "Call").to_string(), self.facts.social.call_no.clone().unwrap_or_default()));
                self.note.until = Some(Instant::now() + NOTE_FOR);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            Action::Page(target) => self.open_page(target, snap),
            // A previous instance's world: its page on the 3D worlds sheet (F10). Nothing is sent to VRChat: only the chips invite.
            Action::WorldInfo(_) | Action::SocialWorld(..) => {
                let (id, name) = match action {
                    Action::WorldInfo(group) => {
                        let Some(visit) = self.action_facts().worlds_visited.get(group) else { return };
                        (visit.world_id.clone(), visit.name.clone())
                    }
                    Action::SocialWorld(key, world) => {
                        let Some(place) = panels::social_sheet::world_of(snap, &self.social, key, world) else { return };
                        (place.world_id.clone(), place.world_name.clone())
                    }
                    _ => unreachable!(),
                };
                if !self.worlds_here {
                    return;
                }
                self.open_sheet(Sheet::Worlds, mark("Worlds in 3D"), snap);
                let first = !self.worlds_opened;
                self.worlds_opened = true;
                let layout = self.stage.host.menu.layout;
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    worlds.set_moves(!snap.settings.reduce_motion);
                    if first {
                        worlds.open_panel(layout);
                    } else {
                        worlds.come_back(layout);
                    }
                    worlds.open_world(&id, &name);
                }
            }
            // A world's star (batch 1129 D): put in the first VRChat favorite list with room, or taken out; what it did is said on the sheet.
            // Its list of the person's favorite lists to choose from, or, in one already, the way out (batch 1206): the star itself changes nothing.
            // Pressed again, the list goes.
            Action::Favorite(group) => {
                let Some(visit) = self.action_facts().worlds_visited.get(group).cloned() else { return };
                match visit.star {
                    panels::VisitStar::Off | panels::VisitStar::On(_) if self.favorite_choice.as_deref() == Some(visit.world_id.as_str()) => self.favorite_choice = None,
                    // No list to choose from: what VRChat says of it, as before.
                    panels::VisitStar::Off if snap.world_favorites.groups.is_empty() => self.backend.world_favorite(&visit.world_id, None, true),
                    panels::VisitStar::Off | panels::VisitStar::On(_) => self.favorite_choice = Some(visit.world_id.clone()),
                    _ => {}
                }
                self.dirty_takeover();
            }
            Action::FavoriteList(n) => {
                let Some(world) = self.favorite_choice.clone() else { return };
                let Some((tag, _)) = snap.world_favorites.groups.get(n).cloned() else { return };
                // A full one says so where it is pointed at; pressed, it does nothing and the list stays.
                if snap.world_favorites.held(&tag) >= orbiters_core::vrchat_api::WORLD_GROUP_MOST {
                    out.clicked = false;
                    return;
                }
                self.favorite_choice = None;
                self.backend.world_favorite(&world, Some(&tag), true);
                self.dirty_takeover();
            }
            Action::FavoriteRemove => {
                let Some(world) = self.favorite_choice.take() else { return };
                self.backend.world_favorite(&world, None, false);
                self.dirty_takeover();
            }
            Action::FavoriteAway => {
                self.favorite_choice = None;
                self.dirty_takeover();
            }
            Action::Invite(group, visit) => {
                let asked = self.action_facts().worlds_visited.get(group).and_then(|w| {
                    let location = if visit == 0 { Some(w.location.clone()) } else { w.earlier.get(visit - 1).map(|e| e.0.clone()) };
                    location.map(|l| (l, w.name.clone()))
                });
                if let Some((location, name)) = asked {
                    let host = &mut self.stage.host;
                    let effects = host.menu.invite_to(location.clone(), &name);
                    // Only a send the menu took is the chip's (A04: one refused while another waits keeps the first's).
                    if !effects.is_empty() {
                        self.invited = Some((location, Instant::now()));
                    }
                    host.effects(effects, snap, &self.backend);
                }
            }
            Action::Volume(up) => {
                let host = &mut self.stage.host;
                let effects = host.press(if up { Target::VolumeUp } else { Target::VolumeDown });
                host.effects(effects, snap, &self.backend);
            }
            Action::Mute => {
                let host = &mut self.stage.host;
                let effects = host.press(Target::Mute);
                host.effects(effects, snap, &self.backend);
            }
            Action::FastWalk => {
                // One press is one change: a press counted twice (a laser's click and its echo, a double trigger) within
                // [`FAST_WALK_AGAIN`] would turn it back (batch 1203: Fast walk left on after a press meant to turn it off).
                if self.fast_walk_pressed.is_some_and(|at| at.elapsed() < FAST_WALK_AGAIN) {
                    return;
                }
                self.fast_walk_pressed = Some(Instant::now());
                let host = &mut self.stage.host;
                host.follow(snap);
                let effects = host.press(Target::FastWalk);
                host.effects(effects, snap, &self.backend);
            }
            Action::PlayPause | Action::Previous | Action::Next => {
                let target = match action {
                    Action::Previous => Target::MediaPrevious,
                    Action::Next => Target::MediaNext,
                    _ => Target::MediaPlayPause,
                };
                let host = &mut self.stage.host;
                let effects = host.press(target);
                host.effects(effects, snap, &self.backend);
            }
            Action::Timeline | Action::VolumeBar => {}
            // Ask N4N0 (its tab, the quick menu's row): N4N0's conversation in Social, the one place to talk to it (batch 1202).
            Action::Talk => {
                if self.facts.n4n0 {
                    self.social_pick(panels::SocialKey::N4n0, snap);
                    self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
                }
            }
            Action::AssistantSwitch => {
                let on = self.facts.assistant_off;
                self.switch_assistant(on);
            }
            Action::TalkToggle => match self.facts.talk {
                panels::TalkNow::Off(_) => {}
                panels::TalkNow::AssistantOff => self.switch_assistant(true),
                // Signed out of Orbiters: the way to sign in, at once (F23).
                panels::TalkNow::SignIn => self.backend.sign_in(),
                panels::TalkNow::Failed => self.backend.n4n0(N4n0Command::AskRetry),
                // The person's own press: by the button from now on, for this visit of the page (F24).
                _ => {
                    let down = snap.n4n0.voice.automatic || !snap.n4n0.listening;
                    self.talking = down;
                    let stamp = self.ask_stamp().filter(|_| down);
                    // Let go: the press on the picture that was pressed (verify4-r21 P9).
                    let press = if down { None } else { self.action_facts().talk_press };
                    self.ask_press = stamp.map(|s| s.seq);
                    self.backend.n4n0(N4n0Command::AskTalk { down, stamp, press });
                }
            },
            // The conversation on the picture that was pressed, never one begun since.
            Action::NewConversation => {
                let conversation = Some(self.action_facts().talk_conversation);
                let stamp = self.ask_stamp();
                self.backend.n4n0(N4n0Command::NewConversation { conversation, stamp });
            }
            // The question's Yes or No, as saying it (REQUEST20 6).
            // For the question on the picture that was pressed, never the one that came since (verify2-r21 B1).
            Action::AskAnswer(yes) => {
                if let Some(stamp) = self.ask_stamp().filter(|s| s.question.is_some()) {
                    self.backend.n4n0(N4n0Command::AskAnswer { yes, stamp: Some(stamp) });
                }
            }
            // The failed message of the button as it was drawn: a late press of an older one is refused by its number.
            Action::RetryTurn => {
                if let Some((id, _, true)) = self.action_facts().talk_retry {
                    let stamp = self.ask_stamp();
                    self.backend.n4n0(N4n0Command::RetryTurn { id, stamp });
                }
            }
            // A card's button under an answer (batch 1129 I): the press goes by the path the overlay (or Home) has for that thing.
            Action::TalkCard(i, j) => {
                use orbiters_n4n0::cited::Cited;
                let facts = self.action_facts();
                let Some(cited) = facts.talk_refs.get(i).and_then(|r| r.get(j)).cloned() else { return };
                if !panels::talk_card_act(&cited, &facts).is_some_and(|(_, _, can)| can) {
                    return;
                }
                match cited {
                    // Its page on the 3D worlds sheet, where Go there lists its instances (as a previous instance's world opens).
                    Cited::World { id, name, .. } => {
                        self.open_sheet(Sheet::Worlds, mark("Worlds in 3D"), snap);
                        let first = !self.worlds_opened;
                        self.worlds_opened = true;
                        let layout = self.stage.host.menu.layout;
                        if let Some(worlds) = self.stage.worlds.as_mut() {
                            worlds.set_moves(!snap.settings.reduce_motion);
                            if first {
                                worlds.open_panel(layout);
                            } else {
                                worlds.come_back(layout);
                            }
                            worlds.open_world(&id, &name);
                        }
                    }
                    // An invite to it, as a previous instance's chip sends one.
                    Cited::Instance { location, world } => {
                        let host = &mut self.stage.host;
                        let effects = host.menu.invite_to(location.clone(), &world);
                        // Only a send the menu took is the card's (A04).
                        if !effects.is_empty() {
                            self.invited = Some((location, Instant::now()));
                        }
                        host.effects(effects, snap, &self.backend);
                    }
                    // Their profile over Home in the window, for the account on show (as the assistant opens it).
                    Cited::User { id, .. } => {
                        if let Some(me) = facts.talk_account.clone() {
                            let action = orbiters_core::launcher::Action::As { account: me, action: Box::new(orbiters_core::launcher::Action::OpenProfile { id }) };
                            if self.backend.launcher(action) {
                                self.backend.show_page("page:Home");
                            }
                        }
                    }
                    Cited::Avatar { id, .. } => {
                        if let Some(me) = facts.talk_account.clone() {
                            self.backend.wear_avatar(me, id);
                        }
                    }
                    _ => {}
                }
            }
            Action::TalkActions => {
                self.facts.talk_actions = !self.facts.talk_actions;
                self.facts.gallery_scroll = 0.0;
                self.gallery_to = 0.0;
                self.throw = 0.0;
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
            Action::Peek => {
                self.set_hidden(!self.hidden);
            }
            Action::SmallView(on) => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    worlds.view_small(on);
                }
            }
            Action::HideView => {
                if let Some(worlds) = self.stage.worlds.as_mut() {
                    worlds.hide_view();
                }
            }
            Action::ScrollBar => {}
            // Play on hand player (batch 1214), on a result or a History row.
            Action::VideoPlay(i) => {
                if let Some(video) = self.action_facts().videos.get(i).cloned() {
                    self.play_on_hand_player(snap, &video.id, &video.title);
                }
            }
            Action::HistoryPlay(i) => {
                let shown = self.action_facts().history.rows.iter().find(|r| r.index == i).map(|r| r.url.clone());
                let Some((link, title, _)) = self.history.video(i, shown.as_deref()) else { return };
                if let Some(id) = orbiters_core::video_history::youtube_id(&link) {
                    self.play_on_hand_player(snap, &id, &title);
                }
            }
            Action::VideoDrop(_) if !self.stage.host.menu.can_drop => self.drop_refused(snap),
            Action::VideoDrop(_) if self.drop_blocked(snap) => {}
            Action::Video(i) | Action::VideoDrop(i) => {
                // The row pressed, gone from the results before it was acted on (a refresh): a Drop says so rather than end in silence (CT6). Looked up by
                // its id, never by its place, where another video may stand now.
                let found = self.action_facts().videos.get(i).map(|v| v.id.clone()).and_then(|id| Some((self.stage.host.menu.results.iter().position(|v| v.id == id)?, id)));
                let Some((i, id)) = found else {
                    if matches!(action, Action::VideoDrop(_)) {
                        self.drop_sent = None;
                        self.drop_said(tr("No card came out"), tr("This video is no longer in the list. Search again."));
                    }
                    return;
                };
                // Drop in world is beside Copy link on every row: it drops in one press. N4N0's menu drops only the row copied before (on the avatar's screen
                // Drop shows once copied), so pressed first here it did nothing at all (batch 1213, Enzo: "nothing happened"). As All tools' Drop link does.
                if matches!(action, Action::VideoDrop(_)) {
                    self.stage.host.menu.copied = Some(id.clone());
                }

                if matches!(action, Action::Video(_)) {
                    self.copied = Some((i, Instant::now()));
                }
                // The menu's page of results is what its rows press on.
                let host = &mut self.stage.host;
                host.menu.result_page = i / orbiters_n4n0_core::menu::RESULTS_PER_PAGE;
                let row = (i % orbiters_n4n0_core::menu::RESULTS_PER_PAGE) as u8;
                let effects = host.press(if matches!(action, Action::Video(_)) { Target::Copy(row) } else { Target::Drop(row) });
                let dropped = effects.iter().find_map(|e| if let Effect::Drop { link, .. } = e { Some(link.clone()) } else { None });
                host.effects(effects, snap, &self.backend);
                if let Some(link) = dropped {
                    self.drop_asked(link, snap);
                } else if matches!(action, Action::VideoDrop(_)) {
                    self.drop_said(tr("No card came out"), tr("This video is no longer in the list. Search again."));
                }
            }
            Action::ResultsBack => {
                let host = &mut self.stage.host;
                let effects = host.press(Target::Back);
                host.effects(effects, snap, &self.backend);
            }
            Action::KeepPoseToggle => {
                let next = !self.keep_pose_now(snap);
                self.switch_keep_pose(next);
            }
            // YouTube's History (REQUEST19 2): its page from YouTube's; pressed there again, back to YouTube.
            Action::VideoHistory if self.facts.sheet == Some(Sheet::VideoHistory) => self.go_back(snap, out),
            Action::VideoHistory => {
                self.open_sheet(Sheet::VideoHistory, panels::history_sheet::TITLE, snap);
                self.history.look_now();
                self.history_asked = None;
            }
            // A video of History, as a result of YouTube's: its link to the clipboard (for the world's player), or a card of it in
            // the world, through N4N0's menu's own effects; said as the menu says them.
            Action::HistoryCopy(i) => {
                let shown = self.action_facts().history.rows.iter().find(|r| r.index == i).map(|r| r.url.clone());
                let Some((link, title, _)) = self.history.video(i, shown.as_deref()) else { return };
                self.history_copied = Some((i, Instant::now()));
                let host = &mut self.stage.host;
                let said = if host.menu.can_drop { mark("Link copied: paste it, or Drop it") } else { mark("Link copied: paste it in the video player") };
                host.menu.notice = Some(said.into());
                host.effects(vec![Effect::Copy { link, title }], snap, &self.backend);
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
            // Greyed where the avatar cannot drop a card: its caption says why, and nothing is sent.
            Action::HistoryDrop(_) if !self.stage.host.menu.can_drop => self.drop_refused(snap),
            Action::HistoryDrop(_) if self.drop_blocked(snap) => {}
            Action::HistoryDrop(i) => {
                let shown = self.action_facts().history.rows.iter().find(|r| r.index == i).map(|r| r.url.clone());
                let Some((link, title, video)) = self.history.video(i, shown.as_deref()) else {
                    // Gone from History since it was shown: said, nothing dropped (CT6).
                    self.drop_sent = None;
                    self.drop_said(tr("No card came out"), tr("This video is no longer in History."));
                    return;
                };
                let host = &mut self.stage.host;
                host.menu.notice = Some(mark("Dropped: grab the card to copy its link").into());
                host.effects(vec![Effect::Drop { link: link.clone(), title, video }], snap, &self.backend);
                self.drop_asked(link, snap);
            }
            // Orbiters' window on Unity projects, its dialog that adds N4N0 open on the avatar worn (or asking which), and said here: in a
            // headset the window is not in sight (batch 1209).
            Action::AddKit => {
                self.backend.show_page(&crate::backend::add_n4n0_page(snap.n4n0.avatar_id.as_deref()));
                self.facts.note = Some((tr(panels::OPENED_ON_DESKTOP).to_string(), tr(panels::OPENED_ON_DESKTOP_WHY).to_string()));
                self.note.until = Some(Instant::now() + NOTE_FOR);
                for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
                    panel.dirty = true;
                }
            }
            // The window, at Settings, VRChat account (REQUEST20 4).
            Action::ConnectVrchat => self.backend.show_page("vrchat-account"),
            Action::SeeInApp => {
                if let Some(loaded) = self.facts.opened.and_then(|n| self.recents.tile(n)) {
                    self.backend.show_page(&format!("session:{}", loaded.key.display())); // i18n: not shown (a page's name for the app)
                }
            }
            Action::AvatarGun => {
                self.open_sheet(Sheet::AvatarGun, panels::avatar_gun_sheet::TITLE, snap);
                // Its lists read again (VRChat's answers are kept a minute by the service).
                self.gun_store.again();
            }
            Action::AvatarGunRetry => self.gun_store.again(),
            Action::PublicAvatars => {
                self.avatars_typing = false;
                self.open_sheet(Sheet::PublicAvatars, crate::public_avatars::TITLE, snap);
            }
            Action::PublicAvatarPick(i) => {
                if self.avatars_typing {
                    self.avatars_typing = false;
                    self.report_menu();
                }
                let id = self.action_facts().public_avatars.tiles.get(i).map(|t| t.avatar.id.clone());
                if let Some(id) = id {
                    self.avatars.select(&id, Some(&self.backend), snap);
                    self.dirty_takeover();
                }
            }
            Action::PublicAvatarMore(kind) => {
                self.avatars.more(kind, Some(&self.backend), snap);
                self.dirty_takeover();
            }
            Action::PublicAvatarRetry => {
                self.avatars.again();
                self.dirty_takeover();
            }
            Action::PublicAvatarField => {
                if self.facts.desktop {
                    self.avatars_typing = true;
                } else {
                    self.avatars_typing = !self.avatars_typing;
                }
                if self.avatars_typing {
                    self.avatars_cursor.to_end();
                    self.avatars_keys_seen = snap.n4n0.keys.last().map(|(n, _)| *n).or(Some(0));
                } else {
                    self.avatars.search_now();
                }
                self.report_menu();
                self.dirty_takeover();
            }
            Action::PublicAvatarKey(c) => {
                let mut query = self.avatars.query().to_string();
                let _ = self.avatars_cursor.apply(&mut query, orbiters_core::avatar_search::QUERY_MAX, true, &orbiters_n4n0_core::menu::KeyInput::Text(c.to_string()), || None, |_| {});
                self.avatars.set_query(&query);
                self.dirty_takeover();
            }
            Action::PublicAvatarClear => {
                self.avatars.set_query("");
                self.avatars_cursor.to_end();
                self.dirty_takeover();
            }
            Action::PublicAvatarBackspace => {
                let mut query = self.avatars.query().to_string();
                let _ = self.avatars_cursor.apply(&mut query, orbiters_core::avatar_search::QUERY_MAX, true, &orbiters_n4n0_core::menu::KeyInput::Backspace, || None, |_| {});
                self.avatars.set_query(&query);
                self.dirty_takeover();
            }
            Action::PublicAvatarDone => {
                self.avatars_typing = false;
                self.avatars.search_now();
                self.report_menu();
                self.avatars_to_top();
            }
            Action::PublicAvatarPlatform => {
                self.avatars_typing = false;
                self.report_menu();
                let next = panels::public_avatars_sheet::next_platform(panels::public_avatars_sheet::single(self.avatars.filters.platforms));
                self.avatars.filters.platforms = panels::public_avatars_sheet::only(next);
                self.avatars_to_top();
            }
            Action::PublicAvatarWithin => {
                self.avatars_typing = false;
                self.report_menu();
                self.avatars.filters.updated_within = panels::public_avatars_sheet::next_within(self.avatars.filters.updated_within);
                self.avatars_to_top();
            }
            Action::PublicAvatarSort => {
                self.avatars_typing = false;
                self.report_menu();
                self.avatars.filters.sort = panels::public_avatars_sheet::next_sort(self.avatars.filters.sort);
                self.avatars_to_top();
            }
            Action::PublicAvatarMaker => {
                self.avatars_typing = false;
                self.report_menu();
                let maker = self.action_facts().public_avatars.selected.as_ref().map(|(a, _, _)| orbiters_core::avatar_search::Author { id: a.author_id.clone(), name: a.author.clone() });
                if let Some(maker) = maker.filter(|m| !m.name.is_empty()) {
                    self.avatars.set_author(Some(maker));
                    self.avatars_to_top();
                }
            }
            Action::PublicAvatarMakerClear => {
                self.avatars_typing = false;
                self.report_menu();
                self.avatars.set_author(None);
                self.avatars_to_top();
            }
            Action::PublicAvatarRank => {
                self.avatars_typing = false;
                self.report_menu();
                self.avatars.filters.at_least = panels::public_avatars_sheet::next_rank(self.avatars.filters.at_least);
                self.avatars_to_top();
            }
            Action::PublicAvatarEquip => {
                let picked = self.action_facts().public_avatars.selected.as_ref().map(|(a, _, _)| (a.id.clone(), a.name.clone()));
                let view = self.action_facts().public_avatars.equip.clone().filter(|v| v.enabled);
                match (picked, view.map(|v| v.press)) {
                    // Signed out: the button says it signs in, and does (batch 1216 [14]).
                    (_, Some(crate::public_avatars::EquipPress::SignIn)) => self.backend.show_page("vrchat-account"),
                    (Some((id, name)), Some(crate::public_avatars::EquipPress::Equip)) => self.backend.public_avatars(crate::controller::public_avatars::Command::Equip { id, name }),
                    _ => {}
                }
            }
            Action::PublicAvatarFavorites | Action::PublicAvatarFavoritePage(_) | Action::PublicAvatarFavorite(_) | Action::PublicAvatarFavoritesRefresh => {
                let shown = &self.action_facts().public_avatars;
                let Some((avatar, _, _)) = &shown.selected else { return };
                if shown.scope.as_ref() != Some(&crate::controller::vrchat_data::Scope::of(snap)) || self.avatars.selected_id() != Some(avatar.id.as_str()) {
                    return;
                }
                match action {
                    Action::PublicAvatarFavoritesRefresh if !shown.favorite_reading => {
                        self.backend.public_avatars(crate::ipc::PublicAvatarsCommand::FavoritesRead { force: true });
                    }
                    Action::PublicAvatarFavorites if shown.favorite.as_ref().is_some_and(|f| f.1) => {
                        self.avatar_favorite_page = shown.favorite_page.is_none().then(|| (avatar.id.clone(), 0));
                        self.avatars_typing = false;
                    }
                    Action::PublicAvatarFavoritePage(next) => {
                        if let Some(page) = shown.favorite_page {
                            self.avatar_favorite_page = Some((avatar.id.clone(), if next { page.saturating_add(1) } else { page.saturating_sub(1) }));
                        }
                    }
                    Action::PublicAvatarFavorite(i) if shown.favorite_page.is_some() => {
                        if let Some(command) = shown.favorite_rows.get(i).and_then(|row| row.command(avatar)) {
                            self.backend.public_avatars(command);
                            self.avatar_favorite_page = None;
                        }
                    }
                    _ => {}
                }
                self.dirty_takeover();
            }
            Action::PublicAvatarUndo => self.backend.public_avatars(crate::controller::public_avatars::Command::Undo),
            // Social (batch 1201 D).
            Action::Social => self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap),
            Action::SocialOpen(key) => {
                self.social_pick(key, snap);
                self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
            }
            Action::SocialPick(key) => self.social_pick(key, snap),
            Action::SocialWith(invite) => self.social.with_invite = invite,
            Action::SocialInstances(on) => {
                self.social.instances = on;
                if on {
                    self.social.heatmap_expanded = false;
                    self.social.heatmap_hover = None;
                }
                if let (true, Some(id)) = (on, self.social_person(snap)) {
                    self.backend.social(crate::controller::social::Command::History { person: id });
                }
            }
            Action::SocialHeatmapToggle => {
                self.social.heatmap_expanded = !self.social.heatmap_expanded;
                self.social.heatmap_hover = None;
                if self.social.heatmap_expanded {
                    self.social.instances = false;
                    if let Some(id) = self.social_person(snap) {
                        let period = self.social.heatmap_period;
                        if snap.social.overlay_period(&id, period).is_none() {
                            self.backend.social(crate::controller::social::Command::Presence {
                                surface: crate::ipc::PresenceSurface::Overlay,
                                person: id,
                                period,
                            });
                        }
                    }
                    self.social.scroll_on = panels::social_sheet::SocialList::Talk;
                    self.social.talk_from_end = f32::MAX;
                    (self.facts.gallery_scroll, self.gallery_to) = (0.0, 0.0);
                    self.social_to_end = false;
                } else {
                    self.social_to_end = true;
                }
                self.dirty_takeover();
            }
            Action::SocialHeatmapPeriod(period) => {
                if self.social.heatmap_period != period {
                    // What shows now holds its place while the new period is read.
                    self.social.heatmap_held = self.facts.social.heatmap.clone().filter(|h| h.session_count > 0);
                    self.social.heatmap_period = period;
                    self.social.heatmap_hover = None;
                    if let Some(id) = self.social_person(snap).filter(|id| snap.social.overlay_period(id, period).is_none_or(|h| h.loading)) {
                        self.backend.social(crate::controller::social::Command::Presence {
                            surface: crate::ipc::PresenceSurface::Overlay,
                            person: id,
                            period,
                        });
                    }
                    self.dirty_takeover();
                }
            }
            Action::SocialBoop | Action::SocialInvite | Action::SocialRequest => {
                if let Some(to) = self.social_person(snap) {
                    let action = match action {
                        Action::SocialBoop => orbiters_core::launcher::Action::Boop { to: to.clone(), emoji: None },
                        Action::SocialInvite => orbiters_core::launcher::Action::Invite { to: to.clone(), message: None },
                        _ => orbiters_core::launcher::Action::RequestInvite { to: to.clone() },
                    };
                    self.social_send(snap, to, action);
                }
            }
            Action::SocialPlayIntentSet => {
                if let Some(to) = self.social_person(snap) {
                    self.backend.social(crate::controller::social::Command::PlayIntentSet { to, epoch: snap.n4n0.account_epoch });
                }
            }
            Action::SocialPlayIntentStop => {
                if let Some(to) = self.social_person(snap) {
                    self.backend.social(crate::controller::social::Command::PlayIntentStop { to, epoch: snap.n4n0.account_epoch });
                }
            }
            Action::SocialPlayIntentDismiss(key) => {
                if let Some(from) = panels::social_sheet::person_of(snap, key) {
                    self.backend.social(crate::controller::social::Command::PlayIntentDismiss { from, epoch: snap.n4n0.account_epoch });
                }
            }
            // The field (batch 1202: no Write page any more): typing starts on this very screen, with the computer's keyboard (the service
            // hands its keys over while it is said to type) and, in a headset, the page's own keys. From the quick menu's row it opens Social.
            Action::SocialWrite => {
                if self.facts.sheet != Some(Sheet::Social) {
                    self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
                }
                self.social.typing = true;
                self.social.finding = false;
                self.social.draft_cursor.to_end();
                self.social_keys_seen = snap.n4n0.keys.last().map(|(n, _)| *n).or(Some(0));
                self.report_menu();
                self.dirty_takeover();
            }
            // The search over the people (batch 1202 round 5): the keys type in it, the computer's on the desktop and the page's in a headset,
            // until a person is opened, Esc, the keys put away or the composer's field pressed.
            Action::SocialFind => {
                self.social.typing = true;
                self.social.finding = true;
                self.social.search_cursor.to_end();
                (self.social.selected, self.social.report) = (None, None);
                self.social_keys_seen = snap.n4n0.keys.last().map(|(n, _)| *n).or(Some(0));
                self.report_menu();
                self.dirty_takeover();
            }
            Action::SocialWithN4n0 => {
                // Kept in the settings: the list opens as it was left.
                let on = !panels::social_sheet::only_with_n4n0(snap, &self.social);
                self.social.with_n4n0 = Some(on);
                let mut settings = snap.settings.clone();
                settings.orbit.friends_with_n4n0 = on;
                self.backend.save_changes(&snap.settings, &settings);
                self.social_list_to_top();
                self.dirty_takeover();
            }
            Action::SocialFindClear => {
                self.social.search.clear();
                self.social.search_cursor.to_end();
                self.social_list_to_top();
                self.dirty_takeover();
            }
            Action::SocialType(c) if self.social.finding => {
                let _ = self.social.search_cursor.apply(&mut self.social.search, panels::social_sheet::MESSAGE_MOST, true, &orbiters_n4n0_core::menu::KeyInput::Text(c.to_string()), || None, |_| {});
                self.social_list_to_top();
                self.dirty_takeover();
            }
            Action::SocialBackspace if self.social.finding => {
                let _ = self.social.search_cursor.apply(&mut self.social.search, panels::social_sheet::MESSAGE_MOST, true, &orbiters_n4n0_core::menu::KeyInput::Backspace, || None, |_| {});
                self.social_list_to_top();
                self.dirty_takeover();
            }
            Action::SocialType(c) => {
                let most = panels::social_sheet::most_typed(&self.action_facts().social);
                let typed = panels::social_sheet::typed(&self.social.draft, c);
                let _ = self.social.draft_cursor.apply(&mut self.social.draft, most, true, &orbiters_n4n0_core::menu::KeyInput::Text(typed), || None, |_| {});
                self.dirty_takeover();
            }
            Action::SocialBackspace => {
                let most = panels::social_sheet::most_typed(&self.action_facts().social);
                let _ = self.social.draft_cursor.apply(&mut self.social.draft, most, true, &orbiters_n4n0_core::menu::KeyInput::Backspace, || None, |_| {});
                self.dirty_takeover();
            }
            Action::SocialKeysAway => {
                self.social.typing = false;
                self.report_menu();
                self.dirty_takeover();
            }
            Action::SocialSend => self.social_send_draft(snap),
            // Listening for the field: N4N0 writes what it heard there (its dictation, as N4N0's menu's search has it).
            Action::SocialMic => {
                if self.social.dictating.take().is_none() {
                    self.social.dictating = Some(Instant::now());
                    self.social_dictation_seen = snap.n4n0.dictation.as_ref().map(|(n, _)| *n).or(Some(0));
                    self.report_menu();
                    self.backend.n4n0(N4n0Command::Dictate);
                } else {
                    self.report_menu();
                }
                self.dirty_takeover();
            }
            // A picture for the message (VRChat Plus): the Pictures sheet filtered to sendable photos only.
            Action::SocialAttach => {
                let rule = self.social_pick_rule(snap);
                if self.action_facts().social.can_attach {
                    self.social_picking = true;
                    self.recents.set = None;
                    self.recents.set_members.clear();
                    self.facts.gallery_set = None;
                    self.facts.gallery_scroll = 0.0;
                    self.gallery_to = 0.0;
                    self.open_sheet(Sheet::Pictures, mark("Choose a picture to send"), snap);
                } else if let Some(to) = self.social_person(snap) {
                    let why = crate::controller::invite_picture::can_attach_picture(rule.send, rule.vrchat_plus, rule.friend_has_orbiters)
                        .err()
                        .map(crate::controller::invite_picture::denied_text)
                        .unwrap_or_else(|| orbiters_i18n::tr("Sending a picture with an invite needs VRChat Plus."));
                    self.social.said = Some((to, false, why.to_string(), Instant::now()));
                    self.dirty_takeover();
                }
            }
            Action::SocialDetach => {
                self.social.attached = None;
                self.social_thumb = None;
                self.dirty_takeover();
            }
            // A message pressed (batch 1202 round 2): Copy and Report… over the composer, as the window's menu offers them.
            Action::SocialSelect(sel) => {
                self.social.selected = if self.social.selected == Some(sel) { None } else { Some(sel) };
                self.social.report = None;
                self.dirty_takeover();
            }
            Action::SocialDeselect => {
                (self.social.selected, self.social.report) = (None, None);
                self.dirty_takeover();
            }
            // Copied on the computer (the service's clipboard, as N4N0's chat does in VR): what the message says, or the bubble's words.
            Action::SocialCopy => {
                if let Some(sel) = self.social.selected {
                    let shown = match sel {
                        panels::SocialSel::Line(i) => self.facts.social.lines.get(i).map(|l| if l.quote.trim().is_empty() { l.words.clone() } else { l.quote.trim().to_string() }),
                        panels::SocialSel::Answer(i) => self.facts.talk_lines.get(i).map(|(_, t)| t.clone()),
                    };
                    let text = panels::social_sheet::message_of(snap, self.social.open, sel).map(|m| m.text).filter(|t| !t.is_empty()).or(shown);
                    if let Some(text) = text {
                        self.backend.n4n0(N4n0Command::CopyText { text });
                        self.social.copied_at = Some(Instant::now());
                    }
                }
                self.dirty_takeover();
            }
            Action::SocialReport => {
                self.social.report = Some((None, false));
                self.dirty_takeover();
            }
            Action::SocialReason(i) => {
                if let Some(report) = self.social.report.as_mut() {
                    report.0 = Some(i);
                }
                self.dirty_takeover();
            }
            Action::SocialInclude => {
                if let Some(report) = self.social.report.as_mut() {
                    report.1 = !report.1;
                }
                self.dirty_takeover();
            }
            Action::SocialReportCancel => {
                self.social.report = None;
                self.dirty_takeover();
            }
            // Exactly what the page showed goes (the window's `confirmed`), to Orbiters' pipeline through the service; no note from here.
            Action::SocialReportSend => {
                let message = self.social.selected.and_then(|sel| panels::social_sheet::message_of(snap, self.social.open, sel));
                if let (Some(m), Some((Some(reason), include))) = (message, self.social.report) {
                    let reasons = crate::parts::social::reasons(m.kind);
                    if let Some((code, _)) = reasons.get(reason) {
                        let report = crate::parts::social::confirmed(&m, code, "", include);
                        self.backend.social(crate::controller::social::Command::Report { report, epoch: snap.n4n0.account_epoch });
                        (self.social.selected, self.social.report) = (None, None);
                    }
                }
                self.dirty_takeover();
            }
            // Loaded at once: ringed here before the settings say it back, and the page stays.
            Action::AvatarGunPick(i) => {
                let id = self.action_facts().avatar_gun.tiles.get(i).map(|t| t.id.clone());
                if let Some(pick) = id.as_deref().and_then(|id| self.gun_store.find(id)) {
                    let mut changed = snap.settings.clone();
                    changed.avatar_gun.loaded = Some(pick.loaded());
                    self.backend.save_changes(&snap.settings, &changed);
                    self.gun_picked = Some((pick.id.clone(), Instant::now()));
                    if let Some(panel) = self.takeover.as_mut() {
                        panel.dirty = true;
                    }
                }
            }
            Action::Booster => {
                // Its Details page stays as it was left, as every sheet's state does; only its one question starts over.
                self.booster_asking = false;
                self.open_sheet(Sheet::Booster, mark("FPS booster"), snap);
            }
            Action::Settings => {
                self.open_sheet(Sheet::Settings, orbiters_i18n::tr("Settings"), snap);
                // The sound devices there are, read off this thread: it is COM, and may take a moment.
                let (tx, rx) = mpsc::channel();
                self.audio_outputs_coming = Some(rx);
                std::thread::Builder::new().name("orbit-sound-devices".into()).spawn(move || {
                    let _ = tx.send(crate::audio_devices::list(crate::audio_devices::Flow::Output).unwrap_or_default());
                }).or_log("a thread could not be started");
            }
            Action::Translate => self.open_sheet(Sheet::Translate, mark("Translation"), snap),
            Action::Set(pick) => self.set(pick, snap),
            Action::CloseSheet => self.close_sheet(),
            // Enzo: hidden across menu openings and restarts until "Show Orbiters" is pressed.
            Action::Hide => {
                self.set_hidden(!self.hidden);
                self.cancel();
            }
            // Asked for, never by itself: it waits for VRChat to have put it on and for the kit to be seen (camera-core).
            Action::ShareTo(id) | Action::SharePublic(id) | Action::ShareConfirm(id) | Action::ShareDismiss(id) | Action::ChooserSend(id) | Action::ShareWaitCancel(id, _)
                if snap.explorer.offer.as_ref().is_none_or(|o| o.id != id) => {}
            Action::ShareTo(id) => {
                if self.facts.desktop {
                    // On a screen, the window's own share dialog, on its friends (the camera's picture cannot be covered there).
                    if let Some(offer) = snap.explorer.offer.as_ref() {
                        self.backend.show_page(&format!("share-to:{}", offer.key)); // i18n: not shown (a page's name for the app)
                    }
                } else {
                    self.share.confirming = None;
                    // A code's page takes the same place: the chooser takes it.
                    self.close_web();
                    self.share.chooser = Some(camera_share::Chooser::open(id, &self.backend, snap));
                }
                self.camera_dirty();
            }
            Action::SharePublic(id) => {
                self.share.chooser = None;
                self.share.public(id, snap, &self.backend);
                self.camera_dirty();
            }
            Action::ShareConfirm(id) => {
                self.share.confirm(id, &self.backend);
                self.camera_dirty();
            }
            // "Share 3D capture" (REQUEST18 3): for the capture offered now only. Public and irreversible in practice: asked the
            // first time, as "Share publicly" is beside the camera, and shared through the same flow.
            Action::ShareHere(id) => {
                if let Some(here) = snap.explorer.share_here.as_ref().filter(|h| crate::controller::explorer::offer_id(&h.key) == id) {
                    if snap.settings.explorer.public_confirmed {
                        self.backend.explorer(crate::controller::explorer::Command::ShareCapture { key: here.key.clone(), confirmed: false });
                    } else {
                        self.share_asking = Some(id);
                    }
                }
                self.share_here_dirty();
            }
            Action::ShareHereYes(id) => {
                if self.share_asking.take() == Some(id) {
                    if let Some(here) = snap.explorer.share_here.as_ref().filter(|h| crate::controller::explorer::offer_id(&h.key) == id) {
                        self.backend.explorer(crate::controller::explorer::Command::ShareCapture { key: here.key.clone(), confirmed: true });
                    }
                }
                self.share_here_dirty();
            }
            Action::ShareHereClose(id) => {
                self.share_asking = None;
                if let Some(here) = snap.explorer.share_here.as_ref().filter(|h| crate::controller::explorer::offer_id(&h.key) == id) {
                    self.backend.explorer(crate::controller::explorer::Command::ShareHereDismiss { key: here.key.clone() });
                }
                self.share_here_dirty();
            }
            Action::ShareHereNo => {
                self.share_asking = None;
                self.share_here_dirty();
            }
            Action::ShareCancelConfirm => {
                self.share.confirming = None;
                self.camera_dirty();
            }
            Action::ShareWaitCancel(id, public) => {
                self.backend.explorer(crate::controller::explorer::Command::ShareCancel { offer: id, public });
                self.camera_dirty();
            }
            Action::ShareDismiss(id) => {
                self.share.confirming = None;
                self.share.chooser = None;
                self.backend.explorer(crate::controller::explorer::Command::OfferDismiss { offer: id });
                self.camera_dirty();
            }
            Action::ChooserPerson(key) => {
                if self.share.chooser.as_mut().is_some_and(|c| c.toggle(key)) {
                    self.camera_dirty();
                }
            }
            Action::ChooserPage(next) => {
                if let Some(c) = self.share.chooser.as_mut() {
                    c.step(next);
                    self.camera_dirty();
                }
            }
            Action::ChooserSend(id) => {
                self.share.send(id, &self.backend);
                self.camera_dirty();
            }
            Action::ChooserClose => {
                self.share.chooser = None;
                self.camera_dirty();
            }
            Action::ChooserRetry => {
                let backend = self.backend.clone();
                if let Some(c) = self.share.chooser.as_mut() {
                    c.load(&backend, snap);
                    self.camera_dirty();
                }
            }
            Action::DemoAvatar => {
                if snap.can_switch_demo_avatar() {
                    self.backend.switch_demo_avatar();
                } else {
                    out.clicked = false;
                }
            }
            // The page in the computer's browser: only when asked, here.
            Action::WebOpen => {
                if !self.web_picture_is_current() { return; }
                if let Some(url) = self.web.as_ref().map(|w| w.url.clone()) {
                    // On a thread of its own: the shell's open can take seconds (a browser starting) and runs COM and its own
                    // message loop, none of which may happen on the thread that draws VR (K-qr-page: Orbiters' overlay ended
                    // at this press on 2026-11-14).
                    super::vr_log::line(&format!("camera page: opening {} in the browser", panels::web_host(&url))); // i18n: not shown (a log's line)
                    let spawned = std::thread::Builder::new().name("open-in-browser".into()).spawn(move || {
                        let at = Instant::now();
                        match crate::controller::open_url(&url) {
                            Ok(()) => super::vr_log::line(&format!("camera page: the browser was asked in {} ms", at.elapsed().as_millis())), // i18n: not shown (a log's line)
                            Err(e) => super::vr_log::line(&format!("camera page: the browser did not open: {e:#}")), // i18n: not shown (a log's line)
                        }
                    });
                    if let Err(e) = spawned {
                        super::vr_log::line(&format!("camera page: the browser could not be asked: {e}")); // i18n: not shown (a log's line)
                    }
                }
            }
            Action::WebRetry => {
                if !self.web_picture_is_current() { return; }
                if let Some(web) = self.web.as_mut() {
                    web.retry();
                }
                self.camera_dirty();
            }
            Action::WebClose => {
                if !self.web_picture_is_current() { return; }
                self.close_web();
                self.camera_dirty();
            }
            Action::WebPage => {
                if !self.web_picture_is_current() { return; }
                if let Some(web) = self.web.as_mut() {
                    web.press();
                }
            }
            Action::Idle => {}
        }
    }

    /// The pointer's button went up.
    /// Whatever is held ends without being let go, because its menu went away (a lost headset pose, the walking stick, the
    /// dashboard): nothing is done, nothing is saved. A press in a list is not run later, a held slider is not saved where it
    /// was, a colour being chosen goes back to the saved one, the page under a hold is not clicked (OVL2-17: `release` ran
    /// all of these, so an invite could be sent by walking).
    pub fn cancel(&mut self) {
        if let Some(web) = self.web.as_mut() {
            web.cancel();
        }
        self.booster_held = None;
        self.smoothing_held = None;
        if self.hue_held.take().is_some() {
            let saved = crate::appearance::orbit(&self.backend.view().settings);
            self.facts.orbit = saved;
            panels::set_style(&saved);
            self.paint_all_again();
        }
        if self.turning.take().is_some() {
            if let Some(view) = &self.sheet_view {
                view.hold(false);
            }
        }
        if let Some(c) = &mut self.clip { c.finish(None, false); }
        self.seeking = None;
        self.volume_held = None;
        self.share_held = None;
        // An action a real let-go already earned (`pressed_late`, with the facts it was pressed on) is not cancelled: it runs once,
        // at the next turn, menu or not ([`Panels::run_pending`]; verify-vr: a menu closing before that turn erased it).
        if let Some(drag) = self.drag.take() {
            // A list being dragged comes to rest as when let go, with no throw.
            if drag.moved && !drag.bar {
                if let Some(sheet) = self.facts.sheet {
                    let (at, max) = (self.facts.gallery_scroll, panels::max_scroll(sheet, &self.facts));
                    if at >= 0.0 && at <= max {
                        self.gallery_to = panels::snap_scroll(sheet, &self.facts, at);
                    }
                }
            }
        }
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            if panel.pressed.take().is_some() {
                panel.dirty = true;
            }
        }
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.cancel_alone();
        }
        self.stage.host.dirty = true;
    }

    pub fn release(&mut self) {
        if let Some(web) = self.web.as_mut() {
            web.release();
        }
        // A share button let go: only on what was pressed, and only while it is still there (a part gone under the
        // trigger, or another picture's, commits nothing).
        if let Some(held) = self.share_held.take() {
            let on_it = self.list.iter().any(|p| p.hover.and_then(|i| p.items.get(i)).is_some_and(|item| item.action == held));
            if on_it {
                let snap = self.backend.view();
                self.act(held, &snap, &mut Pressed::default());
            }
        }
        if let Some(held) = self.booster_held.take() {
            let snap = self.backend.view();
            let level = self.sheet_pointer.map_or(held, |p| panels::booster_level_at(p.x));
            self.booster_pick(panels::BoosterPick::Level(level), &snap);
        }
        if let Some((which, held)) = self.smoothing_held.take() {
            // Where it was let go.
            let ms = self.sheet_pointer.map_or(held, |p| panels::smoothing_at(p.x));
            let patch = panels::Smoothed::patch(which, ms, Some(self.backend.view().settings.tracking.ms));
            // A headset's session says when a held slider was saved (camera-layout-9: never before its trigger is up).
            if crate::steamvr_start::sandbox_test_app() {
                super::vr_log::line(&format!("sheet: smoothing {which:?} let go at {ms} ms, {}", if patch.is_some() { "saved" } else { "nothing to save" })); // i18n: not shown (a log's line)
            }
            if let Some(patch) = patch {
                self.backend.patch_smoothing(patch);
            }
        }
        if let Some((held, _)) = self.hue_held.take() {
            // Where it was let go, not the last colour a slow frame showed.
            let colour = self.sheet_pointer.map_or(held, |p| panels::hue_at(p.x));
            if colour != held {
                self.show_hue(colour);
                self.hue_held = None;
            }
            let patch = if self.facts.orbit.theme == MenuLook::Retro { serde_json::json!({ "retro_color": colour }) } else { serde_json::json!({ "accent": colour, "accent_own": true }) };
            self.backend.patch_settings(serde_json::json!({ "orbit": patch }));
        }
        if self.turning.take().is_some() {
            if let Some(view) = &self.sheet_view {
                view.hold(false);
            }
        }
        if let Some(c) = &mut self.clip { c.finish(self.sheet_pointer.map(|p| p.x), true); }
        if let Some(fraction) = self.seeking.take() {
            self.seek_late = Some(fraction);
        }
        if let Some(held) = self.volume_held.take() {
            // Where it was let go.
            let percent = self.sheet_pointer.and_then(|p| panels::volume_at(&self.facts, p.x)).unwrap_or(held);
            if self.volume_sent.is_none_or(|(sent, _)| sent != percent) {
                self.volume_late = Some(percent);
            }
        }
        if let Some(drag) = self.drag.take() {
            if !drag.moved {
                if drag.action.is_some() {
                    self.keep_earned();
                }
                self.pressed_late = drag.action;
            }
            let now = self.turn_at.unwrap_or_else(Instant::now);
            self.throw = drag.throw(now);
            if drag.moved {
                let max = self.facts.sheet.map_or(0.0, |sheet| panels::max_scroll(sheet, &self.facts));
                let x = self.facts.gallery_scroll;
                self.scroller.thrown(x - x.clamp(0.0, max), self.throw, now);
            }
            // Let go with no throw: to rest as well. Past an end it comes back by itself.
            if drag.moved && !drag.bar && self.throw == 0.0 {
                if let Some(sheet) = self.facts.sheet {
                    let (at, max) = (self.facts.gallery_scroll, panels::max_scroll(sheet, &self.facts));
                    if at >= 0.0 && at <= max {
                        self.gallery_to = panels::snap_scroll(sheet, &self.facts, at);
                    }
                }
            }
        }
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            if panel.pressed.take().is_some() {
                panel.dirty = true;
            }
        }
        if let Some(worlds) = self.stage.worlds.as_mut() {
            worlds.release_alone();
        }
        self.stage.host.dirty = true;
    }

    /// Paints what changed and hands each new picture to `show`, with the part that changed. Nothing changed: nothing happens, at no cost.
    fn native_paint_facts(&mut self, sheet: Sheet, snap: &Snapshot) -> Facts {
        let now = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let stage = &mut self.stage;
        let panel = self.takeover.as_mut().expect("a native page");
        let art = &self.art;
                    let items_at = Instant::now();
                    let items = panels::sheet_items(sheet, &self.facts);
                    super::record_phase(4, items_at.elapsed());
                    let ctx = stage.canvas.textures.clone();
                    let mut facts = self.facts.clone();
                    if matches!(sheet, Sheet::Social | Sheet::All) {
                        let load = |name: String, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
                        social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, sheet == Sheet::Social, false, sheet == Sheet::All);
                    }
                    if let (Sheet::Social, Some((key, image))) = (sheet, &self.social_thumb) {
                        let id = panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture(key.clone(), image.clone(), TextureOptions::LINEAR)).id();
                        facts.social.attached_picture = Some((id, image.size));
                    }
                    if sheet == Sheet::All {
                        // What All tools' large tiles hold, for real.
                        let (captures, any) = self.recents.newest();
                        let ctx = &ctx;
                        let texture = |i: usize, panel: &mut Panel| -> Option<TextureId> {
                            let loaded = self.recents.loaded.get(i)?;
                            let image = loaded.image.as_ref()?;
                            let name = loaded.key.to_string_lossy().to_string();
                            Some(panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id())
                        };
                        let shown: Vec<(TextureId, String)> = captures.into_iter().filter_map(|i| Some((texture(i, panel)?, self.recents.loaded.get(i)?.title.clone()))).collect();
                        facts.hero_capture_names = shown.iter().map(|s| s.1.clone()).collect();
                        facts.hero_captures = shown.into_iter().map(|s| s.0).collect();
                        facts.hero_picture = any.and_then(|i| texture(i, panel));
                    }
                    if let Some(clip) = &mut self.clip { clip.paint(&mut facts, |img| ctx.load_texture("sheet-clip", img, TextureOptions::LINEAR)); }
                    if let Some(view) = &self.sheet_view {
                        if let Some(frame) = self.view_frame.take() {
                            let image = ColorImage::from_rgba_premultiplied(frame.size, &frame.rgba);
                            match &mut self.view_texture {
                                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                                None => self.view_texture = Some(ctx.load_texture("sheet-view", image, TextureOptions::LINEAR)),
                            }
                            self.view_plate = frame.plate;
                        }
                        facts.opened_view = Some(panels::OpenedView {
                            picture: self.view_texture.as_ref().map(|t| t.id()),
                            plate: self.view_plate.clone(),
                            failed: match view.state() {
                                sheet_view::ViewState::Failed(why) => Some(why),
                                _ => None,
                            },
                        });
                    }
                    if sheet == Sheet::Pictures {
                        let ctx = &ctx;
                        for item in &items {
                            let (panels::Look::Capture(n) | panels::Look::BigPicture(n)) = item.look else { continue };
                            let Some(loaded) = self.recents.tile(n) else { continue };
                            if let Some(image) = &loaded.image {
                                let name = loaded.key.to_string_lossy().to_string();
                                let id = panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id();
                                facts.recent_pictures.push((n, id));
                            } else if let Some(id) = self.gallery_world_pictures.get(&loaded.world_id).filter(|_| loaded.session && !loaded.has_view) {
                                facts.recent_pictures.push((n, *id));
                            }
                        }
                        if let Some((crate::worlds::Picture::Shot { path, .. }, Some(image))) = &self.recents.big {
                            let name = format!("large {}", path.display()); // i18n: not shown (a key of the picture cache)
                            facts.opened_picture = Some(panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("large", image.clone(), TextureOptions::LINEAR)).id());
                        }
                    }
                    if let (Some((key, image)), Sheet::All) = (art, sheet) {
                        let ctx = &ctx;
                        facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                    }

        // The avatar gun's and Public Avatars' avatars in view: their pictures, kept on this computer or read through the service, as on a
        // screen. Batch 1205 (Enzo: they "load instantly in the desktop window but slowly or not at all in the overlay"): this copy of the
        // screen's facts had not their two blocks, and the headset's pages never asked for one picture (`flows::public_avatars_kept_pictures_*`).
        avatar_pictures_into(&mut facts, sheet, &mut self.gun_pictures, &mut self.avatar_pictures, &self.backend, gun_chosen(snap), &stage.painter.ctx, &ctx, now);
        // Both native and shared pages use the stage's one texture context.
        if sheet == Sheet::All {
            if let Some(id) = stage.host.menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url)) {
                let key = format!("world-video {id}"); // i18n: not shown (texture cache key)
                if !panel.pictures.contains_key(&key) { if let Some(image) = stage.host.image(&id) { panel.pictures.insert(key.clone(), ctx.load_texture("world-video", image, TextureOptions::LINEAR)); } }
                facts.world_video_picture = panel.pictures.get(&key).map(|t| t.id());
            }
        }
        facts
    }

    /// What a part showing the rows from `top` on of the sheet's one picture lacks of it, in its own pixels: all of it; or, where it holds the picture this
    /// one was painted from (`holds`; None, nothing yet), only what changed since, and nothing where none of that is in its rows.
    fn rows_to_hand_on(sheet: Option<&page_painter::CompleteSheet>, holds: Option<u64>, px: [u32; 2], top: u32) -> Option<[u32; 4]> {
        let whole = [0, 0, px[0], px[1]];
        let (Some(sheet), Some(holds)) = (sheet, holds) else { return Some(whole) };
        let area = sheet.change.to_hand_on(holds, sheet.px)?;
        let (from, to) = (area[1].max(top), area[3].min(top + px[1]));
        (from < to && area[0] < area[2].min(px[0])).then(|| [area[0], from - top, area[2].min(px[0]), to - top])
    }

    fn paint_spec(panel: &Panel) -> page_painter::PartSpec {
        page_painter::PartSpec { zone: panel.zone, token: panel.token, canvas_id: panel.canvas.id, ctx: panel.canvas.ctx().clone(), shared: panel.canvas.shared_ctx(), px: panel.px, logical: panel.logical, pointer: panel.pointer, pressed: panel.pressed.and_then(|i| panel.items.get(i)).map(|i| i.action) }
    }
    fn publish_page(&mut self, frame: &page_painter::Frame, show: &mut impl FnMut(&Panel, [u32; 4])) -> bool {
        let Some(page) = self.takeover.as_ref() else { return false };
        if page.px != frame.px { return false; }
        // The sheet's picture last published here, of which this one says what it changed.
        let published = if page.painted { page.holds } else { 0 };
        let Some(back) = self.list.iter_mut().find(|p| p.zone == Zone::SheetBack) else { return false };
        let Some((header, spec)) = frame.header.as_ref().zip(frame.header_spec.as_ref()) else { return false };
        if back.px != spec.px { return false; }
        let at = Instant::now();
        let pressed = back.pressed.and_then(|i| back.items.get(i)).map(|i| i.action);
        // The sheet's one picture, which each of the two shows its rows of; or their own, where the page is not in its sheet yet.
        let sheet = frame.composed.as_ref();
        // This head may say it is as it was and the picture still hold another head than the one shown: the one painted before it was never read (the
        // pill's last step, with a picture of the page alone made in its place), and what that one changed is carried in this one's area
        // (`Change::after_untaken`). So where the area reaches the head's rows, those rows are compared with the ones shown: the pill stayed where its
        // step before last had left it until something else painted the head (review of 9fd6c694). A headset's texture takes the area itself.
        let head_owed = |back: &Panel| sheet.is_some_and(|c| {
            let Some(area) = c.change.to_hand_on(published, c.px) else { return false };
            let row = c.px[0] as usize * 4;
            area[1] < c.top && {
                let rows = area[1] as usize * row..area[3].min(c.top) as usize * row;
                back.pixels().get(rows.clone()) != c.pixels.get(rows)
            }
        });
        let changed = !back.painted || match &header.pixels { Some(pixels) => !same_picture(true, back.shown_pixels.as_ref(), pixels), None => header.changed || head_owed(back) };
        // Of that one picture each is handed only what it lacks: a step of the lit tab's pill is a strip of the head, and nothing of the page. Handed whole
        // at each step, a tab switch on a desktop was 15 megapixels to its two windows instead of 1.4 (review of 2b8b3f69).
        let back_part = Self::rows_to_hand_on(sheet, back.painted.then_some(back.holds), back.px, 0).filter(|_| changed);
        back.shown_pixels = sheet.map(|c| c.pixels.clone()).or_else(|| header.pixels.clone());
        back.shown_rows = None;
        // Not shown this time, it no longer follows the sheet's picture step by step: whole the next time.
        back.holds = sheet.filter(|_| back_part.is_some()).map_or(0, |c| c.change.number);
        back.items.clone_from(&header.items);
        back.hover = back.pointer.and_then(|p| panels::hit(&back.items, p)); back.pressed = pressed.and_then(|a| back.items.iter().position(|i| i.action == a));
        back.canvas.ran |= frame.header_spec.as_ref().is_some_and(|spec| spec.canvas_id == back.canvas.id);
        back.painted = true; back.again = false; back.dirty = header.hover != back.hover || header.pressed != back.pressed;
        back.displayed = Some(frame.facts.clone());
        super::record_phase(3, at.elapsed());
        if let Some(part) = back_part { show(back, part); }
        let at = Instant::now();
        let page = self.takeover.as_mut().unwrap();
        let first = !page.painted;
        // What changed is told in whole tiles of the painter, so a strip of the head's last tile reaches a few rows into the page, where nothing
        // changed. So few rows are compared with what the page shows (some thousand pixels, never the page): the same, it is handed nothing.
        let page_part = Self::rows_to_hand_on(sheet, page.painted.then_some(page.holds), page.px, sheet.map_or(0, |c| c.top)).filter(|part| {
            let Some(sheet) = sheet.filter(|_| part[3] - part[1] <= COMPARED_ROWS) else { return true };
            let (shown, row) = (page.pixels(), page.px[0] as usize * 4);
            let new = sheet.pixels.get(sheet.top as usize * row..);
            (part[1] as usize..part[3] as usize).any(|y| {
                let run = y * row + part[0] as usize * 4..y * row + part[2] as usize * 4;
                shown.get(run.clone()).is_none() || shown.get(run.clone()) != new.and_then(|new| new.get(run))
            })
        });
        page.holds = sheet.map_or(0, |c| c.change.number);
        page.shown_pixels = sheet.map(|c| c.pixels.clone()).or_else(|| frame.pixels.clone());
        page.shown_rows = sheet.map(|c| { let row = c.px[0] as usize * 4; c.top as usize * row..(c.top + frame.px[1]) as usize * row });
        page.items.clone_from(&frame.items);
        page.hover = match &frame.scene {
            page_painter::Scene::Native => self.sheet_pointer.and_then(|p| panels::hit(&frame.items, p)),
            page_painter::Scene::Menu { menu, hide_keyboard, .. } => self.sheet_pointer.and_then(|p| {
                if panels::states_sheet::on_states(menu) {
                    return panels::states_sheet::menu_hit(menu, frame.facts.deleting_state.as_deref(), p);
                }
                panels::history_sheet::menu_hit(menu, *hide_keyboard, frame.facts.history.rows.len(), frame.facts.video_cacher, p).or_else(|| {
                    if *hide_keyboard && menu.shows_keyboard() && p.y >= KEYS_TOP {
                        None
                    } else {
                        layout::hit_pointable(layout::shown(menu), menu, p.x, p.y).map(|(n, _)| n)
                    }
                })
            }),
            page_painter::Scene::Worlds(_) => None,
        };
        page.painted = true; page.again = false; page.dirty |= first || page.hover != frame.hover || page.pressed != frame.pressed;
        page.displayed = Some(frame.facts.clone());
        super::record_phase(3, at.elapsed());
        if let Some(part) = page_part { show(page, part); }
        if let (Some(worlds), page_painter::Scene::Worlds(scene)) = (&mut self.stage.worlds, &frame.scene) { worlds.present_paint(scene.clone()); }
        self.stage.canvas.ran = true;
        self.stage.presented = Some((self.stage.epoch, frame.facts.clone(), frame.time));
        self.stage.presented_scene = Some(frame.scene.clone());
        self.stage.sheet_picture = frame.composed.clone();
        self.stage.stale = false;
        true
    }
    fn paint_async_non_sheet_parts(&mut self, time: f64, show: &mut impl FnMut(&Panel, [u32; 4])) {
        let live: Vec<_> = self.list.iter().filter(|p| p.zone != Zone::SheetBack || self.takeover.is_none()).map(|p| (p.zone, p.token)).collect();
        self.stage.painter.retain_parts(&live);
        for frame in self.stage.painter.take_parts() {
            if let Some(panel) = self.list.iter_mut().find(|p| p.zone == frame.zone && p.token == frame.token) {
                if panel.px[0] as usize * panel.px[1] as usize * 4 != frame.pixels.len() { continue; }
                let first = !panel.painted;
                // The same picture as the one shown (the worker found no damage and handed back what it had): not uploaded
                // to SteamVR again (OVL2-20: every change of any fact re-uploaded every part's whole texture).
                let unchanged = same_picture(panel.painted, panel.shown_pixels.as_ref(), &frame.pixels);
                if !unchanged {
                    panel.acknowledged = Some(Shown { pixels: panel.shown_pixels.clone(), items: panel.items.clone(), mask: panel.mask.clone(), painted: panel.painted, displayed: panel.displayed.clone() });
                }
                let part = frame.change.to_hand_on(if panel.painted { panel.holds } else { 0 }, panel.px);
                panel.holds = frame.change.number;
                panel.shown_pixels = Some(frame.pixels); panel.shown_rows = None; panel.items = frame.items; panel.mask = frame.mask;
                panel.hover = panel.pointer.and_then(|p| panels::hit(&panel.items, p));
                panel.dirty |= first || panel.hover != frame.hover || panel.pressed != frame.pressed;
                panel.canvas.ran = true;
                panel.painted = true; panel.again = false; panel.displayed = Some(frame.facts);
                if !unchanged {
                    show(panel, part.unwrap_or([0, 0, panel.px[0], panel.px[1]]));
                }
            }
        }
        // What the painter could not paint is asked for again (verify2: a settled part stayed blank after a contained panic).
        let (failed, page_failed) = self.stage.painter.take_failed();
        for panel in self.list.iter_mut().filter(|p| failed.contains(&p.zone)) {
            panel.dirty = true;
        }
        if page_failed {
            if let Some(page) = self.takeover.as_mut() {
                page.dirty = true;
            }
        }
        let now = Instant::now();
        for panel in &mut self.list {
            if panel.retry_at.is_some_and(|at| now >= at) {
                panel.retry_at = None;
                panel.dirty = true;
            }
            if !panel.dirty || (panel.zone == Zone::SheetBack && self.takeover.is_some()) { continue; }
            let mut facts = self.facts.clone();
            if let (Zone::CameraWeb, Some(web)) = (panel.zone, self.web.as_mut()) {
                if let Some(image) = web.frame.as_ref() {
                    let texture = panel.pictures.entry("web".to_string()).or_insert_with(|| panel.canvas.textures.load_texture("web", image.clone(), TextureOptions::LINEAR));
                    if web.fresh { texture.set(image.clone(), TextureOptions::LINEAR); web.fresh = false; }
                    if let Some(page) = facts.camera.web.as_mut() { page.picture = Some(texture.id()); }
                }
            }
            if matches!(panel.zone, Zone::WheelPlaying | Zone::WingPlaying | Zone::QmStrip | Zone::WheelVeil | Zone::WheelCaption | Zone::QmCaption) {
                if let Some((key, image)) = &self.art {
                    facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| panel.canvas.textures.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                }
            }
            if let (Zone::QmShare, Some((key, Some(image))), Some(tile)) = (panel.zone, &self.share_thumb, facts.share_here.as_mut()) {
                tile.picture = Some(panel.pictures.entry(key.clone()).or_insert_with(|| panel.canvas.textures.load_texture("share-here", image.clone(), TextureOptions::LINEAR)).id());
            }
            if panel.zone == Zone::WingSocial {
                let textures = panel.canvas.textures.clone();
                let load = |name: String, image: ColorImage| textures.load_texture(name, image, TextureOptions::LINEAR);
                social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, false, true, false);
            }
            let spec = Self::paint_spec(panel);
            panel.dirty = false;
            self.drawn.pass();
            self.stage.painter.submit_part(page_painter::PartRequest { spec, facts, time, language: orbiters_i18n::language() });
        }
    }

    fn paint_async(&mut self, snap: &Snapshot, mut show: impl FnMut(&Panel, [u32; 4])) {
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        self.stage.worker_phases = Default::default();
        self.paint_async_non_sheet_parts(time, &mut show);
        let Some(sheet) = self.facts.sheet.filter(|_| self.takeover.is_some()) else { return };
        let key = match sheet {
            Sheet::Menu => page_painter::Scene::menu_key(&self.stage.host.menu),
            Sheet::Worlds => self.stage.worlds.as_ref().map(|w| w.paint_key()).unwrap_or_default(),
            _ => format!("{sheet:?}"),
        };
        if self.stage.navigation.as_ref().is_some_and(|was| was != &key) {
            self.stage.epoch = self.stage.epoch.wrapping_add(1);
            self.stage.painter.cancel_page(self.stage.epoch);
            self.stage.restore = true;
            self.takeover.as_mut().unwrap().dirty = true;
        }
        self.stage.navigation = Some(key.clone());
        if let Some(frame) = self.stage.painter.take() {
            if frame.matches(self.stage.epoch, Some(sheet), &self.facts.recent) && frame.key() == key && frame.facts.clip.is_some() == self.clip.is_some() {
                if self.publish_page(&frame, &mut show) {
                    self.stage.worker_phases = frame.phases;
                    self.stage.cache.retain(|f| f.key() != key);
                    if frame.facts.clip.is_none() { self.stage.cache.push(frame); }
                    while self.stage.cache.iter().map(|f| f.bytes()).sum::<usize>() > PAGES_HOLD && self.stage.cache.len() > 1 { self.stage.cache.remove(0); }
                } else { self.takeover.as_mut().unwrap().dirty = true; }
            }
        }
        if std::mem::take(&mut self.stage.restore) {
            if let Some(at) = self.stage.cache.iter().position(|f| f.key() == key && (sheet != Sheet::Pictures || f.facts.recent == self.facts.recent)) {
                let frame = self.stage.cache.remove(at);
                if !self.publish_page(&frame, &mut show) { self.stage.restore = true; }
                self.stage.cache.push(frame);
            } else if self.stage.presented_scene.as_ref().zip(self.stage.presented.as_ref()).is_none_or(|(scene, (_, facts, _))| scene.key(facts.sheet.unwrap_or(sheet)) != key) {
                // First visits have no stale targets and no A body under a B header. The page left stays SEEN (head and body together, one picture) until the
                // next one's first picture replaces it: marking them unpainted hid the sheet's overlay for the frames the worker took (I-pageflash). Nothing on it
                // answers a pointer meanwhile (`stale`).
                let page = self.takeover.as_mut().unwrap(); page.items.clear(); page.hover = None; page.pressed = None; page.dirty = true;
                self.stage.stale = page.painted;
                if let Some(back) = self.list.iter_mut().find(|p| p.zone == Zone::SheetBack) { back.items.clear(); back.hover = None; back.pressed = None; back.dirty = true; }
            }
        }
        let Some(back) = self.list.iter().find(|p| p.zone == Zone::SheetBack) else { return };
        let top = self.takeover.as_ref().and_then(|page| vr::page_row(back, page));
        let header = Self::paint_spec(back);
        // What the page itself has to paint, apart from its sheet's head.
        let page_needs = self.takeover.as_ref().is_some_and(|p| p.dirty || !p.painted)
            || match sheet { Sheet::Menu => self.stage.host.dirty || self.stage.host.menu.listening || self.stage.host.menu.popping().is_some(), Sheet::Worlds => self.stage.worlds.as_ref().is_some_and(|w| w.wants_paint()), _ => self.stage.remote_pictures.loading() };
        let needs = page_needs || self.list.iter().any(|p| p.zone == Zone::SheetBack && p.dirty);
        if !needs { return; }
        let mut facts = match sheet { Sheet::Menu | Sheet::Worlds => self.facts.clone(), _ => self.native_paint_facts(sheet, snap) };
        // A step of the lit tab's pill with nothing of the page to paint: the worker keeps the page's picture and paints the head alone.
        if let Some(slide) = facts.tab_slide.as_mut() { slide.alone = !page_needs; }
        let scene = match sheet {
            Sheet::Menu => {
                let chosen = self.facts.orbit;
                let retro_here = chosen.theme == MenuLook::Retro;
                let retro = retro_here || snap.settings.n4n0.menu.look == MenuLook::Retro;
                let skin_for = (chosen.accent, orbiters_i18n::language(), orbiters_ui::theme::generation());
                if self.stage.skin_for != skin_for { self.stage.skin_for = skin_for; self.stage.skin = page_skin(chosen.accent); }
                let pictures = self.stage.host.paint_pictures(retro && !retro_here);
                let hide_keyboard = self.facts.desktop;
                let field_focused = !self.facts.desktop || self.menu_typing;
                self.stage.host.dirty = false;
                page_painter::Scene::Menu { menu: std::sync::Arc::new(self.stage.host.menu.clone()), skin: self.stage.skin.clone(), retro, hide_keyboard, field_focused, pictures }
            }
            Sheet::Worlds => {
                let Some(worlds) = self.stage.worlds.as_mut() else { return };
                worlds.snapshot_mode(true);
                let scene = worlds.prepare_paint(&self.stage.painter.ctx);
                facts.sheet_hole = scene.hole().map(|r| egui::Rect::from_min_max(r.min * panels::PAGE_TO_SHEET + vec2(0.0, panels::SHEET_HEAD), r.max * panels::PAGE_TO_SHEET + vec2(0.0, panels::SHEET_HEAD)));
                page_painter::Scene::Worlds(scene)
            }
            _ => { if matches!(sheet, Sheet::Results | Sheet::VideoHistory) { self.stage.host.dirty = false; } page_painter::Scene::Native }
        };
        let page = self.takeover.as_mut().unwrap();
        let request = page_painter::Request { px: self.stage.px, epoch: self.stage.epoch, sheet, facts, hover: page.hover, pressed: page.pressed, pointer: self.sheet_pointer, scene, header: Some(header), top, time, language: orbiters_i18n::language() };
        page.dirty = false;
        if let Some(back) = self.list.iter_mut().find(|p| p.zone == Zone::SheetBack) { back.dirty = false; }
        self.drawn.pass();
        self.stage.painter.submit(request);
    }

    fn take_sheet_picture(&mut self) -> Option<page_painter::CompleteSheet> { self.stage.sheet_picture.take() }

    pub fn paint(&mut self, snap: &Snapshot, mut show: impl FnMut(&Panel, [u32; 4])) {
        // Of the picture handed over last turn, and shown.
        self.say_presented();
        // What may be put back ([`Panel::not_presented`]) is this turn's hand-over only.
        for panel in &mut self.list {
            panel.acknowledged = None;
        }
        self.follow_tab();
        if self.stage.async_pages { self.paint_async(snap, show); return; }
        let mut published = false;
        self.paint_serial(snap, |p, damage| { published |= p.zone == Zone::Takeover; show(p, damage); });
        if published {
            self.stage.presented = Some((self.stage.epoch, self.facts.clone(), self.clock.unwrap_or(0.0)));
        }
    }

    fn paint_list_serial(&mut self, time: f64, live: bool, skip_sheet_back: bool, show: &mut impl FnMut(&Panel, [u32; 4])) {
        // Borrowed: a copy of what plays's picture was made here every turn a menu was up, painting or not.
        let art = &self.art;
        for panel in &mut self.list {
            if !panel.dirty || (skip_sheet_back && panel.zone == Zone::SheetBack) {
                continue;
            }
            let first = !panel.painted;
            panel.dirty = false;
            let items_at = Instant::now();
            panel.items = panels::items(panel.zone, panel.logical, &self.facts);
            super::record_phase(4, items_at.elapsed());
            let mut facts = self.facts.clone();
            // The page over the camera: its texture made once, then given each new picture.
            if let (Zone::CameraWeb, Some(web)) = (panel.zone, self.web.as_mut()) {
                if let Some(image) = web.frame.as_ref() {
                    let ctx = panel.canvas.ctx();
                    let texture = panel.pictures.entry("web".to_string()).or_insert_with(|| ctx.load_texture("web", image.clone(), TextureOptions::LINEAR));
                    if web.fresh {
                        texture.set(image.clone(), TextureOptions::LINEAR);
                        web.fresh = false;
                    }
                    if let Some(page) = facts.camera.web.as_mut() {
                        page.picture = Some(texture.id());
                    }
                }
            }
            if matches!(panel.zone, Zone::WheelPlaying | Zone::WingPlaying | Zone::QmStrip | Zone::WheelVeil | Zone::WheelCaption | Zone::QmCaption) {
                if let Some((key, image)) = art {
                    let ctx = panel.canvas.ctx();
                    facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                }
            }
            if let (Zone::QmShare, Some((key, Some(image))), Some(tile)) = (panel.zone, &self.share_thumb, facts.share_here.as_mut()) {
                let ctx = panel.canvas.ctx();
                tile.picture = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture("share-here", image.clone(), TextureOptions::LINEAR)).id());
            }
            if panel.zone == Zone::WingSocial {
                let ctx = panel.canvas.ctx().clone();
                let load = |name: String, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
                social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, false, true, false);
            }
            orbiters_ui::anim::set_live(panel.canvas.ctx(), live);
            let (zone, size, hover, pressed) = (panel.zone, panel.logical, panel.hover, panel.pressed);
            self.drawn.pass();
            panel.canvas.paint(time, |p| panels::paint(p, zone, size, &facts, hover, pressed));
            if let Some(changed) = panel.take_picture() {
                if zone == Zone::CameraVideo { panel.displayed = Some(facts); }
                panel.painted = true;
                show(panel, changed);
            }
            // What loads on a first frame (the mark's pictures) shows on the second.
            panel.dirty = first;
        }
    }

    /// Tessellates the open `Takeover` sheet into egui meshes without running the CPU software rasterizer.
    /// Used by both the Windows Desktop DirectComposition path and the VR direct-D3D11 sheet path.
    #[cfg(windows)]
    fn tessellate_takeover_gpu(&mut self, snap: &Snapshot, time: f64, alpha: u8, force: bool) -> Option<(super::TessellatedFrame, gpu_sheet::PostSpec)> {
        self.takeover.as_ref()?;
        let sheet = self.facts.sheet?;
        let chosen = self.facts.orbit;
        let retro_here = chosen.theme == MenuLook::Retro;
        let retro_now = retro_here || snap.settings.n4n0.menu.look == MenuLook::Retro;
        {
            let stage = &mut self.stage;
            stage.worker_phases = Default::default();
            if retro_now != stage.retro {
                stage.retro = retro_now;
                stage.host.dirty = true;
            }
            let skin_for = (chosen.accent, orbiters_i18n::language(), orbiters_ui::theme::generation());
            if skin_for != stage.skin_for {
                stage.skin_for = skin_for;
                stage.skin = page_skin(chosen.accent);
                stage.host.dirty = true;
            }
            stage.canvas.set_restyle_off(sheet == Sheet::Menu && !panels::states_sheet::on_states(&stage.host.menu));
        }
        let zoom = self.stage.px[0] as f32 / layout::WIDTH as f32;
        match sheet {
            Sheet::Worlds => {
                let panel_needs = self.takeover.as_ref().is_some_and(|p| p.dirty || !p.painted);
                let wants = self.stage.worlds.as_ref().is_some_and(|w| w.wants_paint());
                if !(wants || panel_needs || force) {
                    return None;
                }
                let worlds = self.stage.worlds.as_mut()?;
                self.drawn.pass();
                let (frame, hole) = worlds.tessellate(&mut self.stage.canvas);
                let post = gpu_sheet::PostSpec::for_takeover(zoom, alpha, chosen.retro_color);
                if let Some(panel) = self.takeover.as_mut() {
                    let first = !panel.painted;
                    panel.painted = true;
                    panel.again = false;
                    panel.dirty = first;
                }
                let mapped_hole = hole.map(|r| {
                    egui::Rect::from_min_max(
                        r.min * panels::PAGE_TO_SHEET + vec2(0.0, panels::SHEET_HEAD),
                        r.max * panels::PAGE_TO_SHEET + vec2(0.0, panels::SHEET_HEAD),
                    )
                });
                if self.facts.sheet_hole != mapped_hole {
                    self.facts.sheet_hole = mapped_hole;
                    for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
                        back.dirty = true;
                    }
                }
                self.stage.presented = Some((self.stage.epoch, self.facts.clone(), time));
                self.stage.stale = false;
                self.stage.restore = false;
                Some((frame, post))
            }
            Sheet::Menu => {
                let animating = self.stage.host.menu.listening || self.stage.host.menu.popping().is_some();
                let panel_needs = self.takeover.as_ref().is_some_and(|p| p.dirty || !p.painted);
                if !(self.stage.host.dirty || animating || panel_needs || force) {
                    return None;
                }
                self.stage.host.dirty = false;
                let (hover, pressed) = {
                    let panel = self.takeover.as_ref().unwrap();
                    (panel.hover, panel.pressed)
                };
                let retro = self.stage.retro;
                let hide_keyboard = self.facts.desktop;
                let field_focused = !self.facts.desktop || self.menu_typing;
                let stage = &mut self.stage;
                let host = &stage.host;
                let picture = |id: &str| -> Option<TextureId> { host.picture(id, retro && !retro_here) };
                let view = View { menu: &host.menu, hover, pressed, picture: &picture, time, skin: &stage.skin };
                self.drawn.pass();
                let frame = stage.canvas.tessellate_frame(time, |p| {
                    draw_menu_sheet(p, &view, &self.facts, retro, hide_keyboard, field_focused);
                });
                let post = gpu_sheet::PostSpec::for_takeover(zoom, alpha, chosen.retro_color);
                if let Some(panel) = self.takeover.as_mut() {
                    let first = !panel.painted;
                    panel.painted = true;
                    panel.again = false;
                    panel.dirty = first;
                }
                self.stage.presented = Some((self.stage.epoch, self.facts.clone(), time));
                self.stage.stale = false;
                self.stage.restore = false;
                Some((frame, post))
            }
            sheet => {
                let panel_needs = self.takeover.as_ref().is_some_and(|p| p.dirty || !p.painted);
                if !(panel_needs || force) {
                    return None;
                }
                let panel = self.takeover.as_mut().unwrap();
                let first = !panel.painted;
                panel.dirty = false;
                let items_at = Instant::now();
                let items = panels::sheet_items(sheet, &self.facts);
                super::record_phase(4, items_at.elapsed());
                let ctx = self.stage.canvas.ctx().clone();
                let mut facts = self.facts.clone();
                if matches!(sheet, Sheet::Social | Sheet::All) {
                    let load = |name: String, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
                    social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, sheet == Sheet::Social, false, sheet == Sheet::All);
                }
                if let (Sheet::Social, Some((key, image))) = (sheet, &self.social_thumb) {
                    facts.social.attached_picture = Some((panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture(key.clone(), image.clone(), TextureOptions::LINEAR)).id(), image.size));
                }
                if sheet == Sheet::All {
                    let (captures, any) = self.recents.newest();
                    let ctx_ref = &ctx;
                    let texture = |i: usize, panel: &mut Panel| -> Option<TextureId> {
                        let loaded = self.recents.loaded.get(i)?;
                        let image = loaded.image.as_ref()?;
                        let name = loaded.key.to_string_lossy().to_string();
                        Some(panel.pictures.entry(name).or_insert_with(|| ctx_ref.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id())
                    };
                    let shown: Vec<(TextureId, String)> = captures.into_iter().filter_map(|i| Some((texture(i, panel)?, self.recents.loaded.get(i)?.title.clone()))).collect();
                    facts.hero_capture_names = shown.iter().map(|s| s.1.clone()).collect();
                    facts.hero_captures = shown.into_iter().map(|s| s.0).collect();
                    facts.hero_picture = any.and_then(|i| texture(i, panel));
                }
                if let Some(clip) = &mut self.clip { clip.paint(&mut facts, |img| ctx.load_texture("sheet-clip", img, TextureOptions::LINEAR)); }
                if let Some(view) = &self.sheet_view {
                    if let Some(frame) = self.view_frame.take() {
                        let image = ColorImage::from_rgba_premultiplied(frame.size, &frame.rgba);
                        match &mut self.view_texture {
                            Some(texture) => texture.set(image, TextureOptions::LINEAR),
                            None => self.view_texture = Some(ctx.load_texture("sheet-view", image, TextureOptions::LINEAR)),
                        }
                        self.view_plate = frame.plate;
                    }
                    facts.opened_view = Some(panels::OpenedView {
                        picture: self.view_texture.as_ref().map(|t| t.id()),
                        plate: self.view_plate.clone(),
                        failed: match view.state() {
                            sheet_view::ViewState::Failed(why) => Some(why),
                            _ => None,
                        },
                    });
                }
                if sheet == Sheet::Pictures {
                    let ctx_ref = &ctx;
                    for item in &items {
                        let (panels::Look::Capture(n) | panels::Look::BigPicture(n)) = item.look else { continue };
                        let Some(loaded) = self.recents.tile(n) else { continue };
                        if let Some(image) = &loaded.image {
                            let name = loaded.key.to_string_lossy().to_string();
                            let id = panel.pictures.entry(name).or_insert_with(|| ctx_ref.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id();
                            facts.recent_pictures.push((n, id));
                        } else if let Some(id) = self.gallery_world_pictures.get(&loaded.world_id).filter(|_| loaded.session && !loaded.has_view) {
                            facts.recent_pictures.push((n, *id));
                        }
                    }
                    if let Some((crate::worlds::Picture::Shot { path, .. }, Some(image))) = &self.recents.big {
                        let name = format!("large {}", path.display()); // i18n: not shown (a key of the picture cache)
                        facts.opened_picture = Some(panel.pictures.entry(name).or_insert_with(|| ctx_ref.load_texture("large", image.clone(), TextureOptions::LINEAR)).id());
                    }
                }
                if let (Some((key, image)), Sheet::All) = (&self.art, sheet) {
                    let ctx_ref = &ctx;
                    facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx_ref.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                }
                avatar_pictures_into(&mut facts, sheet, &mut self.gun_pictures, &mut self.avatar_pictures, &self.backend, gun_chosen(snap), &ctx, &crate::overlay::PaintTextures::of(&ctx), ctx.input(|i| i.time));
                // All tools' tile of the world's video: its picture, as the headset's worker pages have it (`native_paint_facts`).
                if sheet == Sheet::All {
                    if let Some(id) = self.stage.host.menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url)) {
                        let key = format!("world-video {id}"); // i18n: not shown (texture cache key)
                        if !panel.pictures.contains_key(&key) {
                            if let Some(image) = self.stage.host.image(&id) {
                                panel.pictures.insert(key.clone(), ctx.load_texture("world-video", image, TextureOptions::LINEAR));
                            }
                        }
                        facts.world_video_picture = panel.pictures.get(&key).map(|t| t.id());
                    }
                }
                let (hover, pressed) = (panel.hover, panel.pressed);
                if matches!(sheet, Sheet::Results | Sheet::VideoHistory) {
                    self.stage.host.dirty = false;
                }
                panel.items = items;
                panel.hover = self.sheet_pointer.and_then(|p| panels::hit(&panel.items, p)).or(hover);
                let hover = panel.hover;
                self.drawn.pass();
                let frame = self.stage.canvas.tessellate_frame(time, |p| panels::paint_sheet(p, sheet, &facts, hover, pressed));
                let post = gpu_sheet::PostSpec::for_takeover(zoom, alpha, chosen.retro_color);
                panel.painted = true;
                panel.again = false;
                panel.displayed = Some(facts);
                panel.dirty = first;
                self.stage.presented = Some((self.stage.epoch, self.facts.clone(), time));
                self.stage.stale = false;
                self.stage.restore = false;
                Some((frame, post))
            }
        }
    }

    /// Desktop GPU path: paints small layered panels via `show_layered`, and tessellates `Zone::Takeover`
    /// straight to the DirectComposition D3D11 renderer via `render_sheet` (skipping CPU rasterization).
    #[cfg(windows)]
    pub(crate) fn paint_desktop_gpu(
        &mut self,
        snap: &Snapshot,
        takeover_alpha: u8,
        force_takeover: bool,
        mut show_layered: impl FnMut(&Panel, [u32; 4]),
        mut render_sheet: impl FnMut(&Canvas, super::TessellatedFrame, &gpu_sheet::PostSpec) -> Result<bool, String>,
    ) -> Result<bool, String> {
        self.say_presented();
        for panel in &mut self.list {
            panel.acknowledged = None;
        }
        self.follow_tab();
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let live = !snap.settings.reduce_motion;
        self.paint_list_serial(time, live, false, &mut show_layered);
        let Some((frame, post)) = self.tessellate_takeover_gpu(snap, time, takeover_alpha, force_takeover) else {
            return Ok(false);
        };
        render_sheet(&self.stage.canvas, frame, &post)
    }

    /// VR GPU path: keeps non-sheet parts on the async worker (or serial fallback), and updates `SheetBack` + `Takeover`
    /// directly in `gpu`'s D3D11 render targets so SteamVR receives a GPU-composited texture with zero CPU pixel copies.
    /// Returns `Ok(Some((top, back_px)))` whenever either `SheetBack` or `Takeover` updated and needs composing to SteamVR.
    #[cfg(windows)]
    pub(crate) fn paint_vr_gpu(
        &mut self,
        snap: &Snapshot,
        top: u32,
        mut show_other: impl FnMut(&Panel, [u32; 4]),
        gpu: &mut gpu_sheet::GpuSheetRenderer,
    ) -> Result<Option<(u32, [u32; 2])>, String> {
        self.say_presented();
        for panel in &mut self.list {
            panel.acknowledged = None;
        }
        self.follow_tab();
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let live = !snap.settings.reduce_motion;
        if self.stage.async_pages {
            self.paint_async_non_sheet_parts(time, &mut show_other);
        } else {
            self.paint_list_serial(time, live, true, &mut show_other);
        }
        let Some(page_px) = self.takeover.as_ref().map(|p| p.px) else {
            return Ok(None);
        };
        let force_page = !gpu.has_page(page_px);
        let mut page_updated = false;
        if let Some((frame, post)) = self.tessellate_takeover_gpu(snap, time, 255, force_page) {
            page_updated = gpu.update_vr_page(&self.stage.canvas, frame, &post)?;
        }
        let mut back_updated = false;
        let mut back_px = None;
        if let Some(back) = self.list.iter_mut().find(|p| p.zone == Zone::SheetBack) {
            back_px = Some(back.px);
            let force_back = !gpu.has_back(back.px);
            if back.dirty || !back.painted || force_back {
                let first = !back.painted;
                back.dirty = false;
                let items_at = Instant::now();
                back.items = panels::items(back.zone, back.logical, &self.facts);
                super::record_phase(4, items_at.elapsed());
                let pressed_act = back.pressed.and_then(|n| back.items.get(n)).map(|i| i.action);
                back.hover = self.header_pointer.and_then(|p| panels::hit(&back.items, p));
                back.pressed = pressed_act.and_then(|a| back.items.iter().position(|i| i.action == a));
                orbiters_ui::anim::set_live(back.canvas.ctx(), live);
                let (zone, size, hover, pressed) = (back.zone, back.logical, back.hover, back.pressed);
                let facts = &self.facts;
                self.drawn.pass();
                let frame = back.canvas.tessellate_frame(time, |p| panels::paint(p, zone, size, facts, hover, pressed));
                let back_post = gpu_sheet::PostSpec::plain(back.px[0] as f32 / back.logical.x, 255, self.facts.orbit.retro_color);
                back_updated = gpu.update_vr_back(&back.canvas, frame, &back_post)?;
                back.painted = true;
                back.again = false;
                back.displayed = Some(self.facts.clone());
                back.dirty = first;
            }
        }
        let Some(back_px) = back_px else {
            return Ok(None);
        };
        if (page_updated || back_updated) && gpu.has_back(back_px) && gpu.has_page(page_px) {
            Ok(Some((top, back_px)))
        } else {
            Ok(None)
        }
    }

    fn paint_serial(&mut self, snap: &Snapshot, mut show: impl FnMut(&Panel, [u32; 4])) {
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let live = !snap.settings.reduce_motion;
        let threaded = self.stage.async_pages && self.takeover.is_some() && self.facts.sheet.is_some_and(|s| !matches!(s, Sheet::Worlds | Sheet::Menu));
        self.paint_list_serial(time, live, threaded, &mut show);
        let art = &self.art;
        if self.takeover.is_none() {
            return;
        }
        let sheet = self.facts.sheet;
        let stage = &mut self.stage;
        stage.worker_phases = Default::default();
        let panel = self.takeover.as_mut().expect("just looked");
        // The retro look chosen here draws N4N0's pages with N4N0's retro drawing, under its one colour: their pictures come plain, as the look draws them itself.
        let chosen = self.facts.orbit;
        let retro_here = chosen.theme == MenuLook::Retro;
        let retro_now = retro_here || snap.settings.n4n0.menu.look == MenuLook::Retro;
        if retro_now != stage.retro {
            stage.retro = retro_now;
            stage.host.dirty = true;
        }
        let skin_for = (chosen.accent, orbiters_i18n::language(), orbiters_ui::theme::generation());
        if skin_for != stage.skin_for {
            stage.skin_for = skin_for;
            stage.skin = page_skin(chosen.accent);
            stage.host.dirty = true;
        }
        stage.canvas.set_restyle_off(sheet == Some(Sheet::Menu) && !panels::states_sheet::on_states(&stage.host.menu));
        if let Some(frame) = stage.painter.take() {
            if frame.matches(stage.epoch, sheet, &self.facts.recent) {
                stage.presented = Some((stage.epoch, frame.facts.clone(), frame.time));
                for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) { back.dirty = true; }
                let copy_at = Instant::now();
                panel.shown_pixels = frame.pixels.clone();
                panel.items.clone_from(&frame.items);
                panel.hover = self.sheet_pointer.and_then(|p| panels::hit(&frame.items, p));
                let first = !panel.painted;
                panel.painted = true;
                panel.dirty |= first || frame.hover != panel.hover || frame.pressed != panel.pressed;
                super::record_phase(3, copy_at.elapsed());
                show(panel, [0, 0, panel.px[0], panel.px[1]]);
                stage.worker_phases = frame.phases;
                stage.cache.retain(|f| f.sheet != frame.sheet);
                stage.cache.push(frame);
                while stage.cache.iter().map(|f| f.bytes()).sum::<usize>() > PAGES_HOLD { stage.cache.remove(0); }
            }
        }
        if std::mem::take(&mut stage.restore) {
            if let Some(frame) = stage.cache.iter().find(|f| Some(f.sheet) == sheet && f.facts.recent == self.facts.recent) {
                stage.presented = Some((stage.epoch, frame.facts.clone(), frame.time));
                for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) { back.dirty = true; }
                let copy_at = Instant::now();
                panel.shown_pixels = frame.pixels.clone();
                panel.items.clone_from(&frame.items);
                panel.hover = self.sheet_pointer.and_then(|p| panels::hit(&frame.items, p));
                panel.painted = true;
                super::record_phase(3, copy_at.elapsed());
                show(panel, [0, 0, panel.px[0], panel.px[1]]);
            }
        }
        // A cold page has no hit targets until its first picture arrives. Never leave A's pixels
        // beneath B's header while the worker paints B. A visited page was restored above.
        if threaded && stage.presented.as_ref().is_none_or(|(epoch, _, _)| *epoch != stage.epoch) {
            let copy_at = Instant::now();
            panel.out.fill(0);
            panel.items.clear();
            panel.hover = None;
            panel.pressed = None;
            panel.painted = false;
            panel.dirty = true;
            stage.presented = Some((stage.epoch, self.facts.clone(), time));
            for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) { back.dirty = true; }
            super::record_phase(3, copy_at.elapsed());
            show(panel, [0, 0, panel.px[0], panel.px[1]]);
        }
        match sheet {
            Some(Sheet::Worlds) => {
                if let Some(worlds) = stage.worlds.as_mut() {
                    if worlds.wants_paint() || !panel.painted {
                        self.drawn.pass();
                        worlds.paint(&mut stage.canvas);
                        stage.canvas_to(panel, &mut show);
                    }
                }
            }
            Some(Sheet::Menu) => {
                let animating = stage.host.menu.listening || stage.host.menu.popping().is_some();
                if stage.host.dirty || animating || !panel.painted {
                    stage.host.dirty = false;
                    let (hover, pressed, retro) = (panel.hover, panel.pressed, stage.retro);
                    let host = &stage.host;
                    let picture = |id: &str| -> Option<TextureId> { host.picture(id, retro && !retro_here) };
                    let view = View { menu: &host.menu, hover, pressed, picture: &picture, time, skin: &stage.skin };
                    let hide_keyboard = self.facts.desktop;
                    let field_focused = !self.facts.desktop || self.menu_typing;
                    self.drawn.pass();
                    stage.canvas.paint(time, |p| {
                        draw_menu_sheet(p, &view, &self.facts, retro, hide_keyboard, field_focused);
                    });
                    stage.canvas_to(panel, &mut show);
                }
            }
            Some(sheet) => {
                if panel.dirty || (stage.async_pages && stage.remote_pictures.loading()) {
                    let first = !panel.painted;
                    panel.dirty = false;
                    let items_at = Instant::now();
                    let items = panels::sheet_items(sheet, &self.facts);
                    super::record_phase(4, items_at.elapsed());
                    let ctx = if stage.async_pages { stage.painter.ctx.clone() } else { stage.canvas.ctx().clone() };
                    let mut facts = self.facts.clone();
                    if matches!(sheet, Sheet::Social | Sheet::All) {
                        let load = |name: String, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
                        social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut panel.pictures, &load, &mut facts.social, sheet == Sheet::Social, false, sheet == Sheet::All);
                    }
                    if let (Sheet::Social, Some((key, image))) = (sheet, &self.social_thumb) {
                        let id = panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture(key.clone(), image.clone(), TextureOptions::LINEAR)).id();
                        facts.social.attached_picture = Some((id, image.size));
                    }
                    if sheet == Sheet::All {
                        // What All tools' large tiles hold, for real.
                        let (captures, any) = self.recents.newest();
                        let ctx = &ctx;
                        let texture = |i: usize, panel: &mut Panel| -> Option<TextureId> {
                            let loaded = self.recents.loaded.get(i)?;
                            let image = loaded.image.as_ref()?;
                            let name = loaded.key.to_string_lossy().to_string();
                            Some(panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id())
                        };
                        let shown: Vec<(TextureId, String)> = captures.into_iter().filter_map(|i| Some((texture(i, panel)?, self.recents.loaded.get(i)?.title.clone()))).collect();
                        facts.hero_capture_names = shown.iter().map(|s| s.1.clone()).collect();
                        facts.hero_captures = shown.into_iter().map(|s| s.0).collect();
                        facts.hero_picture = any.and_then(|i| texture(i, panel));
                    }
                    if let Some(clip) = &mut self.clip { clip.paint(&mut facts, |img| ctx.load_texture("sheet-clip", img, TextureOptions::LINEAR)); }
                    if let Some(view) = &self.sheet_view {
                        if let Some(frame) = self.view_frame.take() {
                            let image = ColorImage::from_rgba_premultiplied(frame.size, &frame.rgba);
                            match &mut self.view_texture {
                                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                                None => self.view_texture = Some(ctx.load_texture("sheet-view", image, TextureOptions::LINEAR)),
                            }
                            self.view_plate = frame.plate;
                        }
                        facts.opened_view = Some(panels::OpenedView {
                            picture: self.view_texture.as_ref().map(|t| t.id()),
                            plate: self.view_plate.clone(),
                            failed: match view.state() {
                                sheet_view::ViewState::Failed(why) => Some(why),
                                _ => None,
                            },
                        });
                    }
                    if sheet == Sheet::Pictures {
                        let ctx = &ctx;
                        for item in &items {
                            let (panels::Look::Capture(n) | panels::Look::BigPicture(n)) = item.look else { continue };
                            let Some(loaded) = self.recents.tile(n) else { continue };
                            if let Some(image) = &loaded.image {
                                let name = loaded.key.to_string_lossy().to_string();
                                let id = panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("recent", image.clone(), TextureOptions::LINEAR)).id();
                                facts.recent_pictures.push((n, id));
                            } else if let Some(id) = self.gallery_world_pictures.get(&loaded.world_id).filter(|_| loaded.session && !loaded.has_view) {
                                facts.recent_pictures.push((n, *id));
                            }
                        }
                        if let Some((crate::worlds::Picture::Shot { path, .. }, Some(image))) = &self.recents.big {
                            let name = format!("large {}", path.display()); // i18n: not shown (a key of the picture cache)
                            facts.opened_picture = Some(panel.pictures.entry(name).or_insert_with(|| ctx.load_texture("large", image.clone(), TextureOptions::LINEAR)).id());
                        }
                    }
                    if let (Some((key, image)), Sheet::All) = (art, sheet) {
                        let ctx = &ctx;
                        facts.art = Some(panel.pictures.entry(key.clone()).or_insert_with(|| ctx.load_texture("art", image.clone(), TextureOptions::LINEAR)).id());
                    }
                    // The avatar gun's and Public Avatars' avatars in view: their pictures (the headset's pages ask the same way, batch 1205).
                    avatar_pictures_into(&mut facts, sheet, &mut self.gun_pictures, &mut self.avatar_pictures, &self.backend, gun_chosen(snap), &ctx, &crate::overlay::PaintTextures::of(&ctx), ctx.input(|i| i.time));
                    let (hover, pressed) = (panel.hover, panel.pressed);
                    // Results and VideoHistory captured the current host data; later arrivals set this flag again.
                    if matches!(sheet, Sheet::Results | Sheet::VideoHistory) { stage.host.dirty = false; }
                    if stage.async_pages {
                        if let Some(worlds) = stage.worlds.as_mut() {
                            for visit in &mut facts.worlds_visited {
                                visit.picture = worlds.world_thumbnail_source(&visit.world_id).and_then(|p| stage.remote_pictures.get(&ctx, &p)).map(|t| t.id());
                            }
                            for (n, id) in &mut facts.recent_pictures {
                                if let Some(loaded) = self.recents.tile(*n).filter(|r| r.image.is_none()) {
                                    *id = egui::TextureId::User(u64::MAX);
                                    if let Some(source) = worlds.world_thumbnail_source(&loaded.world_id) {
                                        *id = stage.remote_pictures.get(&ctx, &source).map(|t| t.id()).unwrap_or(egui::TextureId::User(u64::MAX));
                                    }
                                }
                            }
                        }
                        let video = stage.host.menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url));
                        let video_key = video.as_ref().map(|id| format!("world-video {id}")); // i18n: not shown (texture cache key)
                        panel.pictures.retain(|key, _| !key.starts_with("world-video ") || video_key.as_ref() == Some(key));
                        facts.world_video_picture = None;
                        if sheet == Sheet::All {
                            facts.world_video_picture = video.zip(video_key).and_then(|(id, key)| {
                                if let Some(texture) = panel.pictures.get(&key) { return Some(texture.id()); }
                                let image = stage.host.image(&id)?;
                                let texture = ctx.load_texture("world-video", image, TextureOptions::LINEAR);
                                let id = texture.id();
                                panel.pictures.insert(key, texture);
                                Some(id)
                            });
                        }
                        facts.recent_pictures.retain(|(_, id)| *id != egui::TextureId::User(u64::MAX));
                        let visible = panels::videos_shown(facts.gallery_scroll);
                        let video_keys: std::collections::HashSet<String> = stage.host.menu.results.iter().skip(visible.start).take(visible.len()).map(|r| format!("video {}", r.id)).collect(); // i18n: not shown (texture cache keys)
                        panel.pictures.retain(|key, _| !key.starts_with("video ") || video_keys.contains(key));
                        for (i, (tile, result)) in facts.videos.iter_mut().zip(&stage.host.menu.results).enumerate() {
                            if !visible.contains(&i) { tile.picture = None; continue; }
                            tile.picture = stage.host.image(&result.id).map(|image| panel.pictures.entry(format!("video {}", result.id)).or_insert_with(|| ctx.load_texture("video", image, TextureOptions::LINEAR)).id()); // i18n: not shown (texture cache keys)
                        }
                        self.drawn.pass();
                        stage.painter.submit(page_painter::Request { px: stage.px, epoch: stage.epoch, sheet, facts, hover, pressed, time, language: orbiters_i18n::language(), scene: page_painter::Scene::Native, header: None, top: None, pointer: self.sheet_pointer });
                    } else {
                        panel.items = items;
                        self.drawn.pass();
                        stage.canvas.paint(time, |p| panels::paint_sheet(p, sheet, &facts, hover, pressed));
                        stage.canvas_to(panel, &mut show);
                        // What a press on the Ask page answers: the picture's, as the worker's pages have it.
                        panel.displayed = (sheet == Sheet::Social).then_some(facts);
                        panel.dirty = first;
                    }
                }
            }
            None => {}
        }
        if threaded {
            let (_, facts, shown_at) = stage.presented.as_ref().expect("a page snapshot");
            for back in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack && p.dirty) {
                let pressed = back.pressed.and_then(|n| back.items.get(n)).map(|i| i.action);
                let items_at = Instant::now();
                back.items = panels::items(back.zone, back.logical, facts);
                super::record_phase(4, items_at.elapsed());
                back.hover = self.header_pointer.and_then(|p| panels::hit(&back.items, p));
                back.pressed = pressed.and_then(|a| back.items.iter().position(|i| i.action == a));
                orbiters_ui::anim::set_live(back.canvas.ctx(), live);
                self.drawn.pass();
                back.canvas.paint(*shown_at, |p| panels::paint(p, back.zone, back.logical, facts, back.hover, back.pressed));
                if let Some(changed) = back.take_picture() { back.painted = true; show(back, changed); }
                back.dirty = false;
            }
        }
    }

    /// Takes the menu's own business for a turn while it is on the sheet: what it fetches, what comes back, and telling the service: only its keyboard needs it to know (keys go to the
    /// keyboard page). Opening a page does not start N4N0 listening: that is what Ask N4N0 is for.
    pub fn menu_turn(&mut self, snap: &Snapshot) {
        use orbiters_n4n0::Clipboard as _;
        use orbiters_n4n0_core::menu::KeyInput;
        self.follow_mics(snap, 0.011);
        let on_sheet = self.facts.sheet == Some(Sheet::Menu);
        self.report_menu();
        if let Some(worlds) = self.stage.worlds.as_mut().filter(|w| w.open) {
            worlds.keys(&snap.n4n0.keys);
        }
        self.avatars_turn(snap);
        let desktop = self.facts.desktop;
        let mut left_menu_field = false;
        let menu_focused = on_sheet && (!desktop || self.menu_typing);
        let host = &mut self.stage.host;
        let mut effects = if menu_focused {
            let on_search = host.menu.page == Page::Search;
            host.take_keys_with(
                &snap.n4n0,
                || crate::device::WindowsClipboard.paste(),
                |s| {
                    let _ = crate::device::WindowsClipboard.copy(s);
                },
                |key| {
                    if desktop && on_search && *key == KeyInput::Escape {
                        left_menu_field = true;
                        true
                    } else {
                        false
                    }
                },
            )
        } else {
            // Keep key sequence watermark up to date even while unfocused.
            let _ = host.take_keys_with(&snap.n4n0, || None, |_| {}, |_| true);
            Vec::new()
        };
        effects.extend(host.poll());
        if host.effects(effects, snap, &self.backend) && on_sheet {
            self.close_sheet();
        }
        if left_menu_field {
            self.menu_typing = false;
            self.dirty_takeover();
        }
        self.serve_social(snap);
        self.report_menu();
    }

    /// Physical keyboard input for Public Avatars' search field.
    fn avatars_turn(&mut self, snap: &Snapshot) {
        use orbiters_n4n0::Clipboard as _;
        use orbiters_n4n0_core::menu::KeyAction;
        let newest = snap.n4n0.keys.last().map_or(0, |(n, _)| *n);
        let seen = self.avatars_keys_seen.replace(newest);
        if self.facts.sheet != Some(Sheet::PublicAvatars) || !self.avatars_typing {
            return;
        }
        let Some(seen) = seen else { return };
        let mut query = self.avatars.query().to_string();
        let mut changed = false;
        let mut submitted = false;
        let mut left = false;
        for (n, key) in &snap.n4n0.keys {
            if n.wrapping_sub(seen) as i32 <= 0 {
                continue;
            }
            let action = self.avatars_cursor.apply(
                &mut query,
                orbiters_core::avatar_search::QUERY_MAX,
                true,
                key,
                || crate::device::WindowsClipboard.paste(),
                |s| {
                    let _ = crate::device::WindowsClipboard.copy(s);
                },
            );
            match action {
                KeyAction::Edited => changed = true,
                KeyAction::Ignored => {}
                KeyAction::Submit => submitted = true,
                KeyAction::Leave => left = true,
            }
        }
        if changed {
            self.avatars.set_query(&query);
            self.avatars_to_top();
            self.dirty_takeover();
        }
        if submitted {
            self.avatars.search_now();
            if !self.facts.desktop {
                self.avatars_typing = false;
            }
            self.avatars_to_top();
            self.dirty_takeover();
        }
        if left {
            self.avatars_typing = false;
            self.dirty_takeover();
        }
    }

    /// Social (batch 1201 D): the conversation `key` opened (the list's page stays; their instances asked again if shown).
    fn social_pick(&mut self, key: panels::SocialKey, snap: &Snapshot) {
        if self.social.open != key {
            self.social.instances = false;
            self.social.heatmap_expanded = false;
            self.social.heatmap_hover = None;
        }
        if std::mem::take(&mut self.social.finding) && self.social.typing {
            self.social.typing = false;
            self.report_menu();
        }
        let on_page = self.facts.sheet == Some(Sheet::Social);
        if self.social.open == panels::SocialKey::N4n0 && key != panels::SocialKey::N4n0 && self.ask_open {
            self.stop_talking();
        }
        self.social.open = key;
        if on_page && key == panels::SocialKey::N4n0 && !self.ask_open {
            self.backend.n4n0(N4n0Command::AskPage { open: true });
            self.ask_open = true;
        }
        // Someone met who is no friend: nothing to send them, their instances at once.
        if let Some(id) = self.social_person(snap) {
            if !snap.launcher.friends.iter().any(|f| f.id == id) {
                self.social.instances = true;
                self.backend.social(crate::controller::social::Command::ClosePresence {
                    surface: crate::ipc::PresenceSurface::Overlay,
                });
                self.backend.social(crate::controller::social::Command::History { person: id });
            } else {
                // Request presence heatmap off the UI thread so the compressed strip under the head fills in immediately.
                let period = self.social.heatmap_period;
                if snap
                    .social
                    .heatmap(crate::ipc::PresenceSurface::Overlay)
                    .is_none_or(|h| h.person != id || h.period != period)
                {
                    self.backend.social(crate::controller::social::Command::Presence {
                        surface: crate::ipc::PresenceSurface::Overlay,
                        person: id,
                        period,
                    });
                }
            }
        } else {
            self.backend.social(crate::controller::social::Command::ClosePresence {
                surface: crate::ipc::PresenceSurface::Overlay,
            });
        }
        self.social_to_end = true;
        self.social.dictating = None;
        (self.social.selected, self.social.report) = (None, None);
        if let Some(panel) = self.takeover.as_mut() {
            panel.dirty = true;
        }
    }

    /// Social's field sent (batch 1202): to N4N0, or with an invite or an invite request to the open friend. What was typed stays until
    /// VRChat took it ([`Self::serve_social`]), so that nothing typed is lost to a refusal.
    fn social_send_draft(&mut self, snap: &Snapshot) {
        let text = self.social.draft.trim().to_string();
        let picture = self.social.attached.as_ref().map(|(path, _)| path.clone()).filter(|_| matches!(self.social.open, panels::SocialKey::Person(_)));
        if text.is_empty() && picture.is_none() {
            return;
        }
        match self.social.open {
            panels::SocialKey::N4n0 => {
                let text: String = text.chars().take(panels::social_sheet::ASK_MOST).collect();
                self.backend.n4n0(N4n0Command::Ask { text, stamp: None });
                self.social.draft.clear();
            }
            panels::SocialKey::Person(_) => {
                let Some(to) = self.social_person(snap) else { return };
                // An Orbiters message (batch 1204) when they can get one and it goes with no invite and no picture.
                if picture.is_none() && !self.social.with_invite && panels::social_sheet::orbiters_to(snap, &to) {
                    let text: String = text.chars().take(crate::parts::social::ORBITERS_TEXT_MAX).collect();
                    self.backend.social(crate::controller::social::Command::Message { to, text, op: crate::controller::social_seal::new_op(), epoch: snap.n4n0.account_epoch });
                    self.social.draft.clear();
                    self.social.typing &= self.facts.desktop;
                    self.social_to_end = true;
                    self.report_menu();
                    self.dirty_takeover();
                    return;
                }
                let text: String = text.chars().take(panels::social_sheet::MESSAGE_MOST).collect();
                // A picture joined goes with it (VRChat Plus): made ready and sent on this press only, as the window's composer does.
                let action = if let Some(picture) = picture {
                    orbiters_core::launcher::Action::InviteWithPicture { to: to.clone(), invite: self.social.with_invite, message: (!text.is_empty()).then_some(text), picture }
                } else if self.social.with_invite {
                    orbiters_core::launcher::Action::Invite { to: to.clone(), message: Some(text) }
                } else {
                    orbiters_core::launcher::Action::RequestInviteSaying { to: to.clone(), message: text }
                };
                self.social_send(snap, to, action);
            }
            panels::SocialKey::Room => return,
        }
        // In a headset the keys go, to show the conversation; the computer's keyboard stays on.
        self.social.typing &= self.facts.desktop;
        self.social_to_end = true;
        self.report_menu();
        self.dirty_takeover();
    }

    /// Social's turn (batch 1202): the scope faces are read with, faces that came in, the computer's keys and N4N0's dictation for the
    /// field, the conversation kept at its newest as lines come, the field let go when the page is.
    fn social_turn(&mut self, snap: &Snapshot) {
        let scope = crate::controller::vrchat_data::Scope::of(snap);
        if self.face_scope.as_ref() != Some(&scope) {
            self.face_scope = Some(scope);
        }
        if self.faces.as_mut().is_some_and(|f| f.arrived()) {
            let sheet = matches!(self.facts.sheet, Some(Sheet::Social | Sheet::All));
            for panel in self.list.iter_mut().filter(|p| p.zone == Zone::WingSocial) {
                panel.dirty = true;
            }
            if sheet {
                self.dirty_takeover();
            }
        }
        let on_page = self.facts.sheet == Some(Sheet::Social) && self.open.is_some();
        if !on_page && (self.social.typing || self.social.dictating.is_some()) {
            self.social.typing = false;
            self.social.dictating = None;
            self.report_menu();
        }
        if self.facts.sheet != Some(Sheet::Pictures) {
            self.social_picking = false;
        }
        // "Only friends with N4N0" as pressed, until the settings say it back.
        if self.social.with_n4n0 == Some(snap.settings.orbit.friends_with_n4n0) {
            self.social.with_n4n0 = None;
        }
        if !on_page {
            return;
        }
        // Whether Orbiters takes reports from this member (Report… only then), asked at most once a minute while Social shows.
        if self.reports_asked.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            self.reports_asked = Some(Instant::now());
            self.backend.social(crate::controller::social::Command::ReportsOpen { epoch: snap.n4n0.account_epoch });
        }
        // The computer's keys, while the field takes them.
        let newest = snap.n4n0.keys.last().map_or(0, |(n, _)| *n);
        let seen = self.social_keys_seen.replace(newest);
        if let (true, Some(seen)) = (self.social.typing, seen) {
            use orbiters_n4n0::Clipboard as _;
            use orbiters_n4n0_core::menu::KeyAction;
            let finding = self.social.finding;
            let most = if finding { panels::social_sheet::MESSAGE_MOST } else { panels::social_sheet::most_typed(&self.facts.social) };
            let (mut send, mut found) = (false, false);
            for (n, key) in &snap.n4n0.keys {
                if n.wrapping_sub(seen) as i32 <= 0 {
                    continue;
                }
                let (into, cursor) = if finding { (&mut self.social.search, &mut self.social.search_cursor) } else { (&mut self.social.draft, &mut self.social.draft_cursor) };
                let action = cursor.apply(
                    into,
                    most,
                    false,
                    key,
                    || crate::device::WindowsClipboard.paste(),
                    |s| {
                        let _ = crate::device::WindowsClipboard.copy(s);
                    },
                );
                match action {
                    KeyAction::Edited => {
                        if finding {
                            self.social_list_to_top();
                        }
                        self.dirty_takeover();
                    }
                    KeyAction::Ignored => {}
                    KeyAction::Submit if finding => found = true,
                    KeyAction::Submit => send = true,
                    KeyAction::Leave => {
                        self.social.typing = false;
                        self.social.finding = false;
                        self.report_menu();
                        self.dirty_takeover();
                    }
                }
            }
            if send {
                self.social_send_draft(snap);
            }
            // Enter in the search: the first friend it finds, opened (the keys let go).
            if found {
                match Some(&self.social.search).filter(|s| !s.trim().is_empty()).and_then(|s| panels::social_sheet::first_found(snap, s)) {
                    Some(key) => self.social_pick(key, snap),
                    None => {
                        self.social.typing = false;
                        self.report_menu();
                    }
                }
            }
        }
        // What N4N0 heard for the field.
        if let Some(since) = self.social.dictating {
            match &snap.n4n0.dictation {
                Some((n, text)) if self.social_dictation_seen.is_some_and(|seen| seen != *n) => {
                    self.social_dictation_seen = Some(*n);
                    let most = panels::social_sheet::most_typed(&self.facts.social);
                    let joined = if self.social.draft.trim().is_empty() { text.trim().to_string() } else { format!("{} {}", self.social.draft.trim_end(), text.trim()) };
                    self.social.draft = joined.chars().take(most).collect();
                    self.social.dictating = None;
                    self.report_menu();
                    self.dirty_takeover();
                }
                _ if since.elapsed() > Duration::from_secs(20) => {
                    self.social.dictating = None;
                    self.report_menu();
                    self.dirty_takeover();
                }
                _ => {}
            }
        }
        // The conversation from its newest when opened, and kept there as lines come (unless scrolled up to read).
        let max = panels::social_sheet::talk_max(&self.facts);
        // A friend's activity opened in its place is no conversation: it stays where it is read, whatever its height does (batch 1213: a period changed
        // took it to its foot).
        let activity = panels::social_sheet::has_heatmap(&self.facts.social) && self.facts.social.heatmap_expanded;
        if self.facts.social.scroll_on == panels::social_sheet::SocialList::Talk && activity {
            std::mem::take(&mut self.social_to_end);
        } else if self.facts.social.scroll_on == panels::social_sheet::SocialList::Talk {
            if std::mem::take(&mut self.social_to_end) || (max != self.social_talk_max && self.facts.gallery_scroll >= self.social_talk_max - 2.0) {
                (self.facts.gallery_scroll, self.gallery_to, self.throw) = (max, max, 0.0);
                self.dirty_takeover();
            }
        } else if std::mem::take(&mut self.social_to_end) {
            self.social.talk_from_end = 0.0;
        }
        self.social_talk_max = max;
    }

    /// How far Social's people's list is scrolled: the sheet's scroll while the list has it, else its own place.
    fn social_list_at(&self) -> f32 {
        if self.facts.sheet == Some(Sheet::Social) && self.social.scroll_on == panels::social_sheet::SocialList::People {
            self.facts.gallery_scroll
        } else {
            self.social.list_scroll
        }
    }

    /// The people's list back at its top, its search changed: what it finds shows from the first.
    fn social_list_to_top(&mut self) {
        if self.facts.sheet == Some(Sheet::Social) && self.social.scroll_on == panels::social_sheet::SocialList::People {
            (self.facts.gallery_scroll, self.gallery_to, self.throw) = (0.0, 0.0, 0.0);
        }
        self.social.list_scroll = 0.0;
    }

    /// Social's two lists share the sheet's one scroll: the list under the pointer takes it, at rest, and the other keeps its place.
    fn social_follow_pointer(&mut self) {
        use panels::social_sheet::{heatmap_cell_at, list_at, list_max, talk_max, SocialList};
        let on_social = self.facts.sheet == Some(Sheet::Social);
        let hover = self.sheet_pointer.filter(|_| on_social).and_then(|p| heatmap_cell_at(&self.facts, p));
        if hover != self.social.heatmap_hover {
            self.social.heatmap_hover = hover;
            self.facts.social.heatmap_hover = hover;
            self.dirty_takeover();
        }
        let Some(p) = self.sheet_pointer.filter(|_| on_social) else { return };
        let to = list_at(p);
        if to == self.social.scroll_on || self.drag.is_some() || self.throw != 0.0 || (self.gallery_to - self.facts.gallery_scroll).abs() > 0.5 {
            return;
        }
        let (f, all) = (&self.facts.social, &self.facts);
        let now = self.facts.gallery_scroll;
        let next = match to {
            SocialList::Talk => {
                self.social.list_scroll = now.clamp(0.0, list_max(f));
                (talk_max(all) - self.social.talk_from_end).clamp(0.0, talk_max(all))
            }
            SocialList::People => {
                self.social.talk_from_end = (talk_max(all) - now).max(0.0);
                self.social.list_scroll.clamp(0.0, list_max(f))
            }
        };
        self.social.scroll_on = to;
        self.facts.social.scroll_on = to;
        self.facts.social.list_scroll = self.social.list_scroll;
        self.facts.social.talk_from_end = self.social.talk_from_end;
        (self.facts.gallery_scroll, self.gallery_to) = (next, next);
        self.social_talk_max = talk_max(&self.facts);
        self.dirty_takeover();
    }

    /// The standalone menu's first page (batch 1202 round 3): All tools, unless a page is up already.
    pub fn open_all_tools(&mut self, snap: &Snapshot) {
        if self.facts.sheet.is_none() {
            self.open_sheet(Sheet::All, mark("All tools"), snap);
        }
    }

    /// N4N0's conversation shows in Social: the old Ask page, merged into it (batch 1202).
    fn n4n0_open(&self) -> bool {
        self.facts.sheet == Some(Sheet::Social) && self.social.open == panels::SocialKey::N4n0
    }

    /// The VRChat id of the person whose conversation is open.
    fn social_person(&self, snap: &Snapshot) -> Option<String> {
        match self.social.open {
            panels::SocialKey::Person(key) => self.social.listing.person(snap, key),
            _ => None,
        }
    }

    /// The active picture-sending rule for the open Social conversation (shared by picker and send).
    fn social_pick_rule(&self, snap: &Snapshot) -> crate::controller::invite_picture::PickRule {
        use crate::controller::invite_picture::{PickRule, SendKind};
        let friend_has_orbiters = self.social_person(snap).is_some_and(|id| panels::social_sheet::orbiters_to(snap, &id));
        let send = if friend_has_orbiters && !self.social.with_invite {
            SendKind::OrbitersMessage
        } else if self.social.with_invite {
            SendKind::Invite
        } else {
            SendKind::Request
        };
        let vrchat_plus = snap.launcher.me.as_ref().is_some_and(|me| me.look.supporter);
        PickRule { send, vrchat_plus, friend_has_orbiters }
    }

    /// Sends a boop, an invite or a request through the friends list's own sends, bound to the VRChat account signed in.
    fn social_send(&mut self, snap: &Snapshot, to: String, action: orbiters_core::launcher::Action) {
        let orbiters_core::launcher::Source::SignedIn { user_id, .. } = &snap.launcher.source else { return };
        let before = snap.launcher.notice.clone();
        if self.backend.launcher(orbiters_core::launcher::Action::As { account: user_id.clone(), action: Box::new(action) }) {
            self.social.sending = Some((to, Instant::now(), orbiters_core::launcher_seen::now(), before));
            self.social.said = None;
        }
    }

    /// What Social's keyboard page gave (to N4N0, or a message to the open friend), and a send under way followed to its end:
    /// the conversation got it (VRChat took it), the list's notice says it failed, or no word after 25 s.
    fn serve_social(&mut self, snap: &Snapshot) {
        use orbiters_n4n0_core::menu::Typing;
        if let Some((typing, text)) = self.stage.host.menu.take_message() {
            match typing {
                Typing::Ask => {
                    self.backend.n4n0(N4n0Command::Ask { text, stamp: None });
                    self.social.open = panels::SocialKey::N4n0;
                }
                _ => {
                    if let Some(to) = self.social_person(snap).filter(|to| !self.social.with_invite && panels::social_sheet::orbiters_to(snap, to)) {
                        let text: String = text.chars().take(crate::parts::social::ORBITERS_TEXT_MAX).collect();
                        self.backend.social(crate::controller::social::Command::Message { to, text, op: crate::controller::social_seal::new_op(), epoch: snap.n4n0.account_epoch });
                    } else if let Some(to) = self.social_person(snap) {
                        let action = if self.social.with_invite {
                            orbiters_core::launcher::Action::Invite { to: to.clone(), message: Some(text) }
                        } else {
                            orbiters_core::launcher::Action::RequestInviteSaying { to: to.clone(), message: text }
                        };
                        self.social_send(snap, to, action);
                    }
                }
            }
            if self.open.is_some() && self.takeover_place.is_some() {
                self.open_sheet(Sheet::Social, panels::social_sheet::TITLE, snap);
            }
        }
        let Some((to, since, at, before)) = self.social.sending.clone() else { return };
        let took = snap.social.threads.get(&to).is_some_and(|t| t.iter().any(|e| e.way == orbiters_core::social::Way::Out && e.at >= at - 2));
        let notice = snap.launcher.notice.clone();
        let failed = match (&notice, notice != before) {
            (Some(orbiters_core::launcher::Notice::Failed { to: who, text, .. }), true) if *who == to => Some(text.clone()),
            (Some(orbiters_core::launcher::Notice::CoolingDown { to: who, .. }), true) if *who == to => Some(tr("You asked a moment ago: VRChat lets you ask again in a little while.").to_string()),
            (Some(orbiters_core::launcher::Notice::Error(text)), true) => Some(text.clone()),
            _ => None,
        };
        let outcome = if took {
            Some((true, tr("Sent").to_string()))
        } else if let Some(text) = failed {
            Some((false, text))
        } else if since.elapsed() > Duration::from_secs(25) {
            Some((false, tr("VRChat has not answered yet. Look again in a moment: what went shows in the conversation.").to_string()))
        } else {
            None
        };
        if let Some((ok, words)) = outcome {
            if ok {
                self.social.draft.clear();
                self.social.attached = None;
                self.social_thumb = None;
                self.social_to_end = true;
            }
            self.social.sending = None;
            self.social.said = Some((to, ok, words, Instant::now()));
            if let Some(panel) = self.takeover.as_mut() {
                panel.dirty = true;
            }
        }
    }

    /// The service asks for N4N0's menu (the Action Menu's Menu toggle, the wake word): in VRChat's desktop mode, when the avatar's
    /// screen does not take it (none, or one hidden with N4N0's bot), it is All tools here, the desktop's N4N0 menu, on the sheet
    /// beside VRChat's menu while one is open (the Action Menu that just asked, or the Quick Menu); a toggle closes it again. The
    /// service is told it shows, as the SteamVR overlay's menu tells it in VR, so the Menu toggle stays on, and told it closed when
    /// the sheet or VRChat's menu goes. Called every turn, with or without panels.
    pub fn serve_menu(&mut self, snap: &Snapshot) {
        let request = snap.n4n0.menu_request;
        let asked = self.request_seen.is_some_and(|seen| seen != request);
        self.request_seen = Some(request);
        // One host at a time: in VRChat's desktop mode this, in VR the SteamVR overlay's menu (`overlay::menu`).
        let desktop = desktop_serves_menu_request(snap);
        let menu_sheet = |sheet: Option<Sheet>| matches!(sheet, Some(Sheet::All | Sheet::Menu | Sheet::Results));
        if asked && desktop && !super::menu::on_avatar_screen(snap) {
            crate::mismatch::menu_event(&format!("desktop menu request source {:?} toggle {} prior_open {}", snap.n4n0.menu_source, snap.n4n0.menu_toggle, menu_sheet(self.facts.sheet))); // i18n: not shown (diagnostics)
            if menu_sheet(self.facts.sheet) && snap.n4n0.menu_toggle {
                self.close_sheet();
            } else if menu_sheet(self.facts.sheet) {
                self.unhide();
                self.serving = true;
            } else if self.open.is_some() && self.takeover_place.is_some() {
                self.open_sheet(Sheet::All, mark("All tools"), snap);
                self.serving = menu_sheet(self.facts.sheet);
            }
        }
        // The avatar's screen took N4N0's menu (its bot shown again with an older N4N0): the sheet that served it goes, the screen has it.
        if self.serving && super::menu::on_avatar_screen(snap) && menu_sheet(self.facts.sheet) {
            self.close_sheet();
        }
        if self.open.is_none() || !menu_sheet(self.facts.sheet) || !desktop || super::menu::on_avatar_screen(snap) {
            self.serving = false;
        }
        self.report_menu();
    }

    /// `AvatarGun/Choose` pressed on the avatar: the picker opens here, once. While these panels are not up (VRChat's menu
    /// closed) it waits for them a little, as a page the assistant asked for does.
    pub fn serve_avatar_gun(&mut self, snap: &Snapshot) {
        const WAITS: std::time::Duration = std::time::Duration::from_secs(45);
        let asked = snap.avatar_gun.choose;
        let Some(seen) = self.gun_choose_seen else {
            self.gun_choose_seen = Some(asked);
            return;
        };
        if seen == asked || !orbiters_core::osc::VRCHAT_RUNS_HERE {
            return;
        }
        if self.open.is_none() || self.takeover_place.is_none() {
            match self.gun_choose_wait {
                Some((n, since)) if n == asked && since.elapsed() > WAITS => self.gun_choose_seen = Some(asked),
                Some((n, _)) if n == asked => {}
                _ => self.gun_choose_wait = Some((asked, Instant::now())),
            }
            return;
        }
        self.gun_choose_seen = Some(asked);
        self.gun_choose_wait = None;
        if self.facts.sheet != Some(Sheet::AvatarGun) {
            let mut out = Pressed::default();
            self.act(Action::AvatarGun, snap, &mut out);
        } else {
            self.unhide();
        }
    }

    /// The assistant asked for a page (REQUEST20 6): it opens here as its own press opens it ([`Panels::act`]), once. While
    /// these panels are not up (VRChat's menu closed) it waits for them a little; the window's pages are the window's.
    pub fn serve_assistant(&mut self, snap: &Snapshot) {
        /// How long an asked page waits for the panels to come up.
        const WAITS: std::time::Duration = std::time::Duration::from_secs(45);
        use orbiters_n4n0_core::intents::Page as P;
        // The request standing when these panels started is an old one.
        let Some(seen) = self.assistant_seen else {
            self.assistant_seen = Some(snap.n4n0.assistant.open.as_ref().map_or(0, |o| o.id));
            return;
        };
        let Some(ask) = snap.n4n0.assistant.open.clone() else { return };
        if seen == ask.id || ask.page.on_window() {
            self.assistant_seen = Some(ask.id);
            return;
        }
        if self.open.is_none() || self.takeover_place.is_none() {
            match self.assistant_wait {
                Some((id, since)) if id == ask.id && since.elapsed() > WAITS => self.assistant_seen = Some(ask.id),
                Some((id, _)) if id == ask.id => {}
                _ => self.assistant_wait = Some((ask.id, Instant::now())),
            }
            return;
        }
        self.assistant_seen = Some(ask.id);
        self.assistant_wait = None;
        let action = match ask.page {
            P::AllTools => Action::All,
            P::Pictures => Action::Pictures,
            P::Worlds => Action::Worlds,
            P::Instances => Action::Page(Target::Instances),
            P::Youtube => Action::Page(Target::YouTube),
            P::VideoHistory => Action::VideoHistory,
            P::Ask => Action::Talk,
            P::MenuSettings => Action::Settings,
            P::Tracking => Action::Page(Target::Tracking),
            P::Microphones => Action::Page(Target::Microphones),
            P::FpsBooster => Action::Booster,
            P::Translation => Action::Translate,
            P::Music => Action::Page(Target::Music),
            P::Light => Action::Page(Target::Light),
            P::States => Action::Page(Target::States),
            P::Picture3d => Action::Page(Target::Photo),
            P::Calls => Action::Page(Target::Call),
            P::QrScanner => Action::Page(Target::Qr),
            P::Suggest => Action::Page(Target::Suggest),
            _ => return,
        };
        let mut out = Pressed::default();
        self.act(action, snap, &mut out);
        // A world's page: as a previous instance's row opens it (F10).
        if let (P::Worlds, Some((id, name)), Some(worlds)) = (ask.page, ask.world.as_ref(), self.stage.worlds.as_mut()) {
            worlds.open_world(id, name);
        }
    }

    /// Tells the service what N4N0's menu here is now (open, its keyboard), when that changed: open while it serves the service's request
    /// ([`Panels::serve_menu`]) or any text field of the overlay has focus ([`Panels::field_focused`]: physical keys then go to it).
    fn report_menu(&mut self) {
        let social = self.facts.sheet == Some(Sheet::Social) && self.open.is_some();
        let keyboard = self.field_focused();
        let dictation = social && self.social.dictating.is_some();
        let state = (keyboard || self.serving || dictation, dictation, keyboard);
        if self.reported.unwrap_or((false, false, false)) != state {
            self.reported = Some(state);
            self.backend.n4n0(N4n0Command::MenuState { open: state.0, dictation: state.1, keyboard: state.2 });
        }
    }

    /// Whether any picture is due or any part still moving.
    pub fn busy(&self) -> bool {
        self.all().any(|p| p.dirty || !p.appear.settled()) || self.stage.host.dirty || (!self.is_empty() && self.stage.painter.busy())
    }

    /// Before a paint: the tab lit now. Another than at the last paint, the sheet up at both: its pill starts from the old one's place, so that no
    /// picture ever shows it arrived before it left. A sheet opening or closing, Reduce motion, the retro look, a screen's windows ([`Panels::in_windows`]), or a tab with no place: a cut.
    fn follow_tab(&mut self) {
        let lit = panels::lit_tab(&self.facts).filter(|_| self.takeover.is_some());
        if lit == self.tab_seen {
            return;
        }
        let before = std::mem::replace(&mut self.tab_seen, lit);
        // Another tab pressed before the pill was home: it turns from where it is.
        let on_its_way = self.facts.tab_slide;
        let slide = match (before, lit, self.back_place) {
            (Some(before), Some(now), Some(back)) if self.elastic && !self.tab_cut && !panels::look::retro() => {
                panels::TabSlide::between(&self.facts, back.logical().x, before, now).map(|slide| on_its_way.map_or(slide, |rolling| slide.from_where(&rolling)))
            }
            _ => None,
        };
        if slide != self.facts.tab_slide {
            self.facts.tab_slide = slide;
            self.dirty_head();
        }
    }

    /// The pill's way along the head, a turn further: the head alone is painted for it.
    fn step_tab(&mut self, dt: f32) {
        let Some(slide) = self.facts.tab_slide.as_mut() else { return };
        slide.at += dt / TAB_SLIDE;
        if slide.at >= 1.0 {
            self.facts.tab_slide = None;
        }
        self.dirty_head();
    }

    fn dirty_head(&mut self) {
        for panel in self.list.iter_mut().filter(|p| p.zone == Zone::SheetBack) {
            panel.dirty = true;
        }
    }

    /// Moves each part's spring on.
    pub fn step_springs(&mut self, dt: f32) {
        self.step_tab(dt);
        let shown: Vec<bool> = self.list.iter().filter(|p| matches!(p.zone, Zone::QmCaption | Zone::WheelCaption | Zone::CameraCaption)).map(|p| self.caption_shown(&p.placed)).collect();
        for (panel, caption) in self.list.iter_mut().filter(|p| matches!(p.zone, Zone::QmCaption | Zone::WheelCaption | Zone::CameraCaption)).zip(shown) {
            panel.shown = caption && !self.peek;
        }
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.appear.step(dt);
        }
        self.step_lists(dt, self.turn_at.unwrap_or_else(Instant::now));
    }

    /// Each list's turn, whatever is painted ([`elastic::Scroller::frame`]): a trackpad's scroll ends when its momentum does, when the fingers left with none to follow,
    /// or when nothing more came of it; a list that nothing holds goes on by itself (thrown, to where its wheel sent it, or past an end home by its spring); and each
    /// scroll's line for `vr-test.log`. Worlds' own list too: its spring moved only when its page was painted for another reason, and a list let go past its end stood
    /// there until something else of the page changed (Enzo, on 0.3.13-dev.13: "the scroll getting stuck at the stretch position").
    fn step_lists(&mut self, dt: f32, now: Instant) {
        let mut lines = Vec::new();
        if self.facts.sheet == Some(Sheet::Worlds) {
            if let Some(worlds) = self.stage.worlds.as_mut() {
                lines.extend(worlds.step_list(now));
            }
        }
        // (a picture shown large leaves the list under it where it was: its own ends are not those of what shows)
        let max = match self.facts.sheet {
            Some(sheet) => {
                let opened = self.facts.opened.take();
                let max = panels::max_scroll(sheet, &self.facts);
                self.facts.opened = opened;
                max
            }
            None => 0.0,
        };
        let holder = if self.drag.is_some() {
            elastic::Holder::Button
        } else if self.facts.opened.is_some() {
            elastic::Holder::Picture
        } else {
            elastic::Holder::Nothing
        };
        let span = Span { max, length: self.facts.sheet.map_or(500.0, |sheet| panels::list_length(sheet, &self.facts)), elastic: self.elastic };
        let (free, line) = self.scroller.frame(self.facts.gallery_scroll, self.throw, span, holder, now);
        lines.extend(line);
        // A list thrown goes on, slowing, past its end and back; or it glides to where its wheel sent it. Only its page paints.
        // A picture shown large leaves the list where it was. Under the fingers, it is where they have it.
        if free {
            let was = self.facts.gallery_scroll;
            let moving = self.throw != 0.0;
            (self.facts.gallery_scroll, self.throw, self.gallery_to) = list_scroll::glide(was, self.throw, self.gallery_to, max, dt, self.elastic, &mut self.wheel_bounce);
            // Come to rest: with its first row whole.
            if moving && self.throw == 0.0 {
                if let Some(sheet) = self.facts.sheet {
                    self.gallery_to = panels::snap_scroll(sheet, &self.facts, self.facts.gallery_scroll);
                }
            }
            if self.facts.gallery_scroll != was {
                if let Some(panel) = self.takeover.as_mut() {
                    panel.dirty = true;
                }
            }
        }
        if self.trace_scrolls {
            for line in lines {
                super::vr_log::line(&line);
            }
        }
    }
}

impl Stage {
    /// What the canvas painted, to the page on the sheet.
    fn canvas_to(&mut self, panel: &mut Panel, show: &mut impl FnMut(&Panel, [u32; 4])) {
        let phase = Instant::now();
        // MenuHost and Worlds track their own next paint. This request was consumed even
        // when their canvas found no pixel damage; an outer dirty bit must not stay stuck.
        panel.dirty = false;
        // A page kept from an earlier opening is handed over whole the first time, as a new one is.
        let [w, h] = panel.px;
        let changed = if std::mem::take(&mut panel.again) { Some([0, 0, w, h]) } else { self.canvas.damage() };
        if changed.is_none() {
            panels::forget_pictures();
        }
        if let Some(changed) = changed {
            let pixels = self.canvas.pixels();
            panel.shown_pixels = None;
            panel.out.resize(w as usize * h as usize * 4, 0);
            for y in changed[1]..changed[3].min(h) {
                let (a, b) = ((y * w + changed[0]) as usize * 4, (y * w + changed[2].min(w)) as usize * 4);
                panel.out[a..b].copy_from_slice(&pixels[a..b]);
            }
            let zoom = panel.px[0] as f32 / panel.logical.x;
            panels::finish_picture(&mut panel.out, pixels, panel.px, zoom, changed);
            // Its corners are its sheet's, whatever drew it.
            panels::cut_page_corners(&mut panel.out, panel.px, changed);
            panel.painted = true;
            super::record_phase(3, phase.elapsed());
            show(panel, changed);
        }
    }
}

/// A part's picture and controls as SteamVR last took them.
struct Shown {
    pixels: Option<page_painter::Pixels>,
    items: Vec<Item>,
    mask: Option<std::sync::Arc<Vec<u8>>>,
    painted: bool,
    /// The facts its controls act on (indexed actions name what they press from these).
    displayed: Option<Facts>,
}

/// How long a part whose picture SteamVR did not take waits before it is handed over again.
const PRESENT_RETRY: Duration = Duration::from_secs(1);

impl Panel {
    /// The picture just handed over was not shown (no overlay for it yet, or SteamVR refused it): the last one taken and its
    /// controls are put back, and the new one is handed over again a moment later.
    fn not_presented(&mut self, now: Instant) {
        if let Some(shown) = self.acknowledged.take() {
            self.shown_pixels = shown.pixels;
            self.shown_rows = None;
            self.items = shown.items;
            self.mask = shown.mask;
            self.painted = shown.painted;
            self.displayed = shown.displayed;
            self.hover = self.pointer.and_then(|p| panels::hit(&self.items, p));
        }
        self.holds = 0;
        self.retry_at = Some(now + PRESENT_RETRY);
    }
}

impl Panels {
    /// The parts in `zones` were not shown by the turn's presenter ([`Panel::not_presented`]).
    pub fn not_presented(&mut self, zones: &[Zone]) {
        let now = Instant::now();
        for panel in self.list.iter_mut().filter(|p| zones.contains(&p.zone)) {
            panel.not_presented(now);
        }
    }
}

/// A strip of the sheet's picture no taller than this is compared with what a part shows before it is handed over ([`Panels::publish_page`]): two of
/// the painter's tiles.
const COMPARED_ROWS: u32 = 64;

/// Whether a part's new picture is the very one already shown on it (the same pixels, handed back unchanged).
fn same_picture(painted: bool, shown: Option<&page_painter::Pixels>, new: &page_painter::Pixels) -> bool {
    painted && shown.is_some_and(|p| std::sync::Arc::ptr_eq(p, new))
}

impl Drop for Panels {
    fn drop(&mut self) {
        if let Some((session, _)) = self.video_last_shown.take() { self.backend.video_indicator(session, 0); }
        self.stop_talking();
        self.cancel();
        if self.reported.is_some_and(|r| r.0) {
            self.backend.n4n0(N4n0Command::MenuState { open: false, dictation: false, keyboard: false });
        }
    }
}

impl Panels {
    /// N4N0's assistant on or off: as just switched here for a moment, else as the settings say.
    fn assistant_now(&self, snap: &Snapshot) -> bool {
        self.assistant_held.filter(|(on, at)| *on != snap.settings.n4n0.assistant && at.elapsed() < ASSISTANT_HELD_FOR).map_or(snap.settings.n4n0.assistant, |(on, _)| on)
    }

    /// Switches N4N0's assistant (the setting of Settings › N4N0) through N4N0, which stops at once what it was doing when it goes
    /// off: listening, the microphone, an answer under way.
    fn switch_assistant(&mut self, on: bool) {
        self.assistant_held = Some((on, Instant::now()));
        self.facts.assistant_off = !on;
        if !on {
            self.facts.talk = panels::TalkNow::AssistantOff;
        }
        self.backend.n4n0(N4n0Command::Assistant { on });
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
    }

    /// "Keep my pose" on or off: as just switched here, else as the settings say.
    fn keep_pose_now(&self, snap: &Snapshot) -> bool {
        self.keep_pose_held
            .filter(|(on, at)| *on != snap.settings.n4n0.keep_pose() && at.elapsed() < ASSISTANT_HELD_FOR)
            .map_or(snap.settings.n4n0.keep_pose(), |(on, _)| on)
    }

    /// Flips `n4n0.carry_pose` in settings, immediately updating the Avatar state sheet and syncing with Settings.
    fn switch_keep_pose(&mut self, on: bool) {
        self.keep_pose_held = Some((on, Instant::now()));
        self.facts.keep_pose = on;
        self.stage.host.dirty = true;
        self.backend.patch_settings(serde_json::json!({ "n4n0": { "carry_pose": on } }));
        for panel in self.list.iter_mut().chain(self.takeover.iter_mut()) {
            panel.dirty = true;
        }
    }
}

/// How long a switch of the assistant shows before the settings must say the same.
const ASSISTANT_HELD_FOR: Duration = Duration::from_secs(3);

/// Where talking with N4N0 stands, and why it cannot when it cannot.

/// [`talk_log_rows`], for the screenshot harness's made-up logs.
pub fn talk_log_rows_for_shots(log: &[orbiters_n4n0_core::intents::LogEntry], now_ms: u64) -> Vec<panels::TalkLogRow> {
    talk_log_rows(log, now_ms)
}

/// The action log as Ask N4N0's page lists it (REQUEST20 6): the newest first, each line's words ready.
fn talk_log_rows(log: &[orbiters_n4n0_core::intents::LogEntry], now_ms: u64) -> Vec<panels::TalkLogRow> {
    use orbiters_n4n0_core::intents::{outcome_says, Outcome, Risk, Via};
    log.iter()
        .rev()
        .map(|e| {
            let minutes = now_ms.saturating_sub(e.at_ms) / 60_000;
            let when = if minutes == 0 { tr("just now").to_string() } else { orbiters_i18n::tr!("{minutes} min ago", minutes = minutes) };
            let mut detail = vec![when];
            if e.via == Via::Quick {
                detail.push(tr("understood offline").to_string());
            }
            if matches!(e.risk, Risk::Confirm | Risk::Ask) {
                detail.push(tr("needs your yes each time").to_string());
            }
            if let Some(why) = &e.why {
                detail.push(why.clone());
            }
            let tone = match e.outcome {
                Outcome::Done => panels::TalkTone::Done,
                Outcome::Asked | Outcome::Offered => panels::TalkTone::Waiting,
                Outcome::Refused | Outcome::Failed => panels::TalkTone::Wrong,
                Outcome::Declined => panels::TalkTone::Declined,
            };
            panels::TalkLogRow { said: e.said.clone(), outcome: outcome_says(e.outcome).to_string(), detail: detail.join(" · "), tone }
        })
        .collect()
}

fn talk_now(snap: &Snapshot) -> panels::TalkNow {
    use orbiters_n4n0::status::VoiceReadiness;
    let voice = &snap.n4n0.voice;
    // What stops it is said first, before a word (F23): the runtime checks the same before it opens the microphone.
    match voice.readiness {
        VoiceReadiness::SignIn => return panels::TalkNow::SignIn,
        VoiceReadiness::SigningIn => return panels::TalkNow::Off(mark("Signing in to Orbiters…")),
        VoiceReadiness::AssistantOff => return panels::TalkNow::Off(mark("Turn on N4N0's assistant in Orbiters")),
        VoiceReadiness::ModelsDownloading => return panels::TalkNow::Off(mark("Its speech models are downloading")),
        VoiceReadiness::ModelsMissing => return panels::TalkNow::Off(mark("Install its speech in Orbiters, N4N0")),
        VoiceReadiness::MicrophoneProblem => return panels::TalkNow::Failed,
        VoiceReadiness::Ready => {}
    }
    let level = (voice.level * 20.0).round() / 20.0;
    if snap.n4n0.listening {
        // Hands-free and nobody talking yet: waiting for the person; else it hears them.
        return if voice.automatic && !voice.speech { panels::TalkNow::Waiting } else { panels::TalkNow::Listening(level) };
    }
    if voice.finalizing {
        return panels::TalkNow::Finalizing;
    }
    if snap.n4n0.thinking {
        return panels::TalkNow::Thinking;
    }
    if voice.automatic && voice.ask_open {
        // Hands-free holds its ears while N4N0 answers aloud or an approval waits, then listens again.
        if voice.output_playing || !snap.n4n0.confirmations.is_empty() {
            return panels::TalkNow::Paused;
        }
        return panels::TalkNow::Waiting;
    }
    panels::TalkNow::Ready
}

/// What must be said with no menu up: a 3D picture under way or waiting, or what stopped one. With VRChat's camera open on the desktop no menu can be.
fn away_words(snap: &Snapshot, note: &Option<(String, String)>, mode: Option<orbiters_n4n0_core::menu::PhotoMode>) -> Option<(String, String)> {
    if let Some(seconds) = snap.n4n0.photo_countdown {
        return Some(panels::countdown_words(seconds, mode));
    }
    if snap.capture.photo_3d && !matches!(snap.capture.state, CaptureState::Idle) {
        return Some(panels::flying_words(mode));
    }
    note.clone().or_else(|| snap.n4n0.photo_wait.map(|wait| panels::wait_words(wait, mode, tr("R, then 6, calls it off")))).or_else(|| snap.n4n0.panel.clone().map(|said| ("N4N0".to_string(), said)))
}

/// What the end of a flight says: with how far the person went during it, when that shows in a picture of people (Enzo 2026-12-03: "you moved N cm: retake?").
pub(crate) fn flight_words(error: Option<&str>, moved: Option<pose_timer::Moved>) -> (String, String) {
    match (error, moved.filter(pose_timer::Moved::said)) {
        (Some(error), _) => (tr("The 3D picture stopped").into(), error.to_string()),
        (None, Some(moved)) => (
            if moved.most_m >= pose_timer::MOVED_SAID_M { tr!("3D picture saved, but you moved {cm} cm", cm = moved.cm()) } else { tr("3D picture saved, but you moved").into() },
            tr("You may look blurred in it. To take it again, press 3D of people again.").into(),
        ),
        (None, None) => (tr("3D picture saved").into(), tr("It is in your captures. Orbiters makes it 3D next.").into()),
    }
}

/// Who may join an instance, in words that cannot be taken for the row's Invite me.
fn access_words(kind: &str) -> &str {
    match kind {
        "Invite" => tr("Invite only"), // i18n: not shown (the kind as the server names it, matched)
        other => tr_ctx("instance", other),
    }
}

/// When a capture was taken, as exactly as tells two of one place apart.
#[cfg(test)]
thread_local! { static OFFSET_QUERIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
fn query_local_offset() -> Option<time::UtcOffset> {
    #[cfg(test)] OFFSET_QUERIES.with(|n| n.set(n.get() + 1));
    time::UtcOffset::current_local_offset().ok()
}
fn local_offset() -> time::UtcOffset {
    use std::sync::{atomic::{AtomicI32, Ordering}, OnceLock};
    static OFFSET: OnceLock<std::sync::Arc<AtomicI32>> = OnceLock::new();
    let offset = OFFSET.get_or_init(|| {
        let value = std::sync::Arc::new(AtomicI32::new(query_local_offset().unwrap_or(time::UtcOffset::UTC).whole_seconds()));
        let sampled = value.clone();
        std::thread::Builder::new().name("orbit-local-time".into()).spawn(move || loop {
            #[cfg(target_os = "macos")]
            std::thread::park_timeout(Duration::from_secs(60));
            #[cfg(not(target_os = "macos"))]
            std::thread::park_timeout(Duration::from_secs(1));
            if let Some(offset) = query_local_offset() { sampled.store(offset.whole_seconds(), Ordering::Relaxed); }
        }).expect("local-time sampler");
        value
    });
    time::UtcOffset::from_whole_seconds(offset.load(Ordering::Relaxed)).unwrap_or(time::UtcOffset::UTC)
}

#[cfg(test)]
mod review_date_clock {
    use super::*;
    #[test]
    fn review_visible_date_formatting_does_not_query_the_operating_system() {
        let _ = local_offset();
        let before = OFFSET_QUERIES.with(|n| n.get());
        for n in 0..6000 { std::hint::black_box(taken_when(1_750_000_000 - n * 86_400, 1_800_000_000)); }
        assert_eq!(OFFSET_QUERIES.with(|n| n.get()), before, "per-picture formatting queried the OS on input");
        let _ = query_local_offset();
        assert_eq!(OFFSET_QUERIES.with(|n| n.get()), before + 1, "the query counter exercises the real OS path");
    }
}

fn taken_when(at: u64, now: u64) -> String {
    // One form beside another: within the hour how long ago, else the day and time (round 12's judges read "13 h ago" beside "Fri 23:03").
    if now.saturating_sub(at) < 3_600 {
        return ago(now.saturating_sub(at));
    }
    let day = day_and_time(at, now);
    if now.saturating_sub(at) < 6 * 86_400 {
        return day;
    }
    let offset = local_offset();
    let Ok(then) = time::OffsetDateTime::from_unix_timestamp(at as i64) else { return day };
    let then = then.to_offset(offset);
    format!("{day}, {:02}:{:02}", then.hour(), then.minute())
}

/// When a visit was, so that two are told apart: the day and time this week, the date before that.
fn day_and_time(at: u64, now: u64) -> String {
    let offset = local_offset();
    let Ok(then) = time::OffsetDateTime::from_unix_timestamp(at as i64) else { return String::new() };
    let then = then.to_offset(offset);
    if now.saturating_sub(at) >= 6 * 86_400 {
        const MONTHS: [&str; 12] = [mark("Jan"), mark("Feb"), mark("Mar"), mark("Apr"), mark("May"), mark("Jun"), mark("Jul"), mark("Aug"), mark("Sep"), mark("Oct"), mark("Nov"), mark("Dec")];
        return tr!("{day} {month}", day = then.day(), month = tr_ctx("month", MONTHS[then.month() as usize - 1]));
    }
    const WEEKDAYS: [&str; 7] = [mark("Mon"), mark("Tue"), mark("Wed"), mark("Thu"), mark("Fri"), mark("Sat"), mark("Sun")];
    tr!("{weekday} {time}", weekday = tr(WEEKDAYS[then.weekday().number_days_from_monday() as usize]), time = format!("{:02}:{:02}", then.hour(), then.minute()))
}

/// Where the person was, as the Instances sheet shows it: a row for each world, its last time first. `rows` come the newest first.
/// A world's star on the Instances sheet, as the VRChat account signed in here has its favorites (none without one).
/// Where the status and usage pills float over a page whose head is `back` ([`panels::corner_place`]): placed from the head, as the way back is, so they go
/// wherever it goes, moved or of another size.
pub(super) fn corner_placed(facts: &Facts, back: Placed) -> Option<Placed> {
    let at = panels::corner_place(facts, back.logical().x)?;
    let raw = egui::Rect::from_min_size(back.rect.min + at.min.to_vec2() * back.unit, at.size() * back.unit);
    let rect = if back.center != egui::pos2(0.0, 0.0) {
        // Whole pixels on screen (as `zones::place_in` does), so the layered window's integer origin and size
        // match `placed.rect` for hit testing even when SteamVR is also running.
        egui::Rect::from_min_max(raw.min.round(), raw.max.round())
    } else {
        raw
    };
    Some(Placed { zone: Zone::SheetCorner, rect, center: back.center, unit: back.unit })
}

/// The name a page of N4N0's menu has on the sheet, as [`Panels::open_page`] opens it.
fn page_title(target: Target) -> &'static str {
    match target {
        Target::YouTube => "YouTube",
        Target::Music => mark("Now playing"),
        Target::History => mark("Your captures"),
        Target::Call => mark("Call"),
        Target::States => mark("Avatar state"),
        Target::Light => mark("Light"),
        Target::Tracking => mark("Smooth tracking"),
        Target::Microphones => mark("Your microphones"),
        Target::WorldFeedback => mark("World feedback"),
        Target::Qr => mark("QR code"),
        Target::Suggest => mark("Suggest"),
        Target::Instances => mark("Instances"),
        _ => "",
    }
}

/// The page of N4N0's menu a sheet of that name shows, for the way back to it ([`Panels::reopens_now`]).
fn page_target(title: &str) -> Option<Target> {
    const PAGES: [Target; 12] = [
        Target::YouTube, Target::Music, Target::History, Target::Call, Target::States, Target::Light, Target::Tracking, Target::Microphones,
        Target::WorldFeedback, Target::Qr, Target::Suggest, Target::Instances,
    ];
    PAGES.into_iter().find(|t| page_title(*t) == title)
}

fn visit_star(snap: &Snapshot, world: &str) -> panels::VisitStar {
    use crate::controller::world_favorites::Star;
    let Some(user) = snap.vrchat_login.user.as_ref().map(|u| u.id.as_str()) else { return panels::VisitStar::None };
    let favorites = &snap.world_favorites;
    match favorites.star(Some(user), world) {
        Star::On { name, .. } => panels::VisitStar::On(name),
        Star::Off => panels::VisitStar::Off,
        Star::Busy => panels::VisitStar::Busy,
        Star::Unknown => panels::VisitStar::Unknown(favorites.failed.clone().filter(|_| favorites.user.as_deref() == Some(user))),
    }
}

fn visited_worlds(rows: &[orbiters_n4n0_core::menu::InstanceRow], now: u64, pictures: &HashMap<String, egui::TextureId>, here: Option<&str>, star: &dyn Fn(&str) -> panels::VisitStar) -> Vec<panels::WorldVisit> {
    let mut worlds: Vec<panels::WorldVisit> = Vec::new();
    for row in rows {
        let id = row.location.split(':').next().unwrap_or_default();
        let when = ago(now.saturating_sub(row.at));
        match worlds.iter_mut().find(|w| w.world_id == id) {
            Some(world) => world.earlier.push((row.location.clone(), day_and_time(row.at, now))),
            None => {
                let region = row.region().map_or(String::new(), |r| format!(" \u{b7} {r}"));
                worlds.push(panels::WorldVisit {
                    world_id: id.to_string(),
                    name: if row.world.is_empty() { tr("A world").to_string() } else { row.world.clone() },
                    line: format!("{when}{region} \u{b7} {}", access_words(row.kind())),
                    location: row.location.clone(),
                    here: here == Some(row.location.as_str()),
                    earlier: Vec::new(),
                    picture: pictures.get(id).copied(),
                    star: star(id),
                });
            }
        }
    }
    worlds
}

/// How long a place asked for in what plays is shown over what the app says, which is read once a second.
const MEDIA_CATCHES_UP: Duration = Duration::from_millis(2500);

/// How often the stick turns a page, held.
const STICK_PAGES_EVERY: Duration = Duration::from_millis(420);

/// What a trackpad's points count for a picture's zoom, as a notch of a wheel, in the page's units (40 of the menu's, as before they were the page's).
const PRECISE_PER_NOTCH: f32 = 40.0 * 1024.0 / 704.0;

/// A press on a sheet's list: every page's list's ([`list_scroll::Drag`]), Worlds' own too.
type Drag = list_scroll::Drag<Action>;

/// The list a sheet's trackpad scrolls, by its name for `vr-test.log`: none on a page with no list.
fn list_surface(sheet: Sheet) -> Option<Surface> {
    let surface = match sheet {
        Sheet::Pictures => Surface::Pictures,
        Sheet::Instances => Surface::Instances,
        Sheet::Results => Surface::Results,
        Sheet::VideoHistory => Surface::VideoHistory,
        Sheet::AvatarGun => Surface::AvatarGun,
        Sheet::PublicAvatars => Surface::PublicAvatars,
        Sheet::Social => Surface::Talk,
        _ => return None,
    };
    panels::scrolls(sheet).then_some(surface)
}

/// How long what stopped a 3D picture stays said.
const NOTE_FOR: Duration = Duration::from_secs(8);

/// Says what stopped a 3D picture when the service says so, which comes numbered: the press itself shows nothing happening, and this is why.
#[derive(Debug, Default)]
struct PictureNote {
    seen: Option<u32>,
    until: Option<Instant>,
}

impl PictureNote {
    /// What the note becomes now, when that changes. A note from before these panels came up is old news.
    fn follow(&mut self, said: &Option<(u32, String)>, now: Instant) -> Option<Option<(String, String)>> {
        let number = said.as_ref().map_or(0, |(n, _)| *n);
        let first = self.seen.is_none();
        if self.seen != Some(number) {
            self.seen = Some(number);
            if let (false, Some((_, text))) = (first, said) {
                self.until = Some(now + NOTE_FOR);
                return Some(Some(note_words(text)));
            }
        }
        if self.until.is_some_and(|until| now >= until) {
            self.until = None;
            return Some(None);
        }
        None
    }
}

/// The note in the caption's two lines. VRChat's camera closed is the common one, and has a way out.
fn note_words(text: &str) -> (String, String) {
    if text == orbiters_n4n0::platform::CAMERA_CLOSED {
        (tr("Open VRChat's camera first").into(), tr("Quick Menu, the camera icon, Stream Camera. Then press this again.").into())
    } else {
        (tr("3D picture").into(), tr(text).to_string())
    }
}

#[cfg(test)]
mod desktop_wanted_tests {
    /// On a Mac the panels are wanted for the person's own VRChat under the engine, and for nothing else: not one on the network, not with both menus off (their camera's
    /// tiles are not there), and no more once it ended.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_s_panels_follow_its_own_vrchat() {
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        assert!(!super::wanted_on_desktop(&snap), "no game");
        snap.vrchat.running = true;
        snap.vrchat.remote = true;
        assert!(!super::wanted_on_desktop(&snap), "a VRChat on the network");
        snap.launcher.desktop_game = Some(4242);
        assert!(super::wanted_on_desktop(&snap), "this Mac's, one on the network or none");
        (snap.vrchat.running, snap.vrchat.remote) = (false, false);
        assert!(super::wanted_on_desktop(&snap));
        snap.settings.orbit.wheel = false;
        assert!(super::wanted_on_desktop(&snap), "around the Quick Menu");
        snap.settings.orbit.quick_menu = false;
        assert!(!super::wanted_on_desktop(&snap), "both off, the camera's tiles still on");
        snap.launcher.home_features = Some(Default::default());
        snap.settings.orbit.mac_mouse_and_camera = true;
        assert!(super::wanted_on_desktop(&snap), "the camera notice for Home's game");
        assert!(!snap.video_recording());
        snap.settings.orbit.mac_mouse_and_camera = false;
        assert!(!super::wanted_on_desktop(&snap));
        snap.launcher.camera = true;
        assert!(super::wanted_on_desktop(&snap), "and its engine gives VRChat's camera");
        snap.settings.orbit.camera_tiles = false;
        assert!(!super::wanted_on_desktop(&snap));
        snap.settings.orbit.wheel = true;
        snap.launcher.desktop_game = None;
        assert!(!super::wanted_on_desktop(&snap), "it ended");
    }

    /// verify-r15: translation on keeps the desktop's process (which shows its translations) with every menu and the camera's tiles off; off, nothing does.
    #[test]
    fn translation_alone_keeps_the_desktop_s_process() {
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat.running = true;
        snap.settings.orbit.camera_tiles = false;
        snap.settings.orbit.wheel = false;
        snap.settings.orbit.quick_menu = false;
        let menus_off = !snap.settings.orbit.any();
        snap.settings.translate.enabled = true;
        snap.settings.translate.window_on = true;
        if menus_off {
            assert_eq!(super::wanted_on_desktop(&snap), orbiters_core::here::HERE.window_text, "translation on, menus off");
            snap.settings.translate.enabled = false;
            assert!(!super::wanted_on_desktop(&snap), "nothing wanted");
        }
    }

    /// REC-07: with every menu, the camera's tiles and translation off, a desktop video's badge still needs the desktop's process:
    /// it runs while that video starts or records, and not after.
    #[cfg(windows)]
    #[test]
    fn a_desktop_video_keeps_the_process_that_shows_its_badge() {
        if !orbiters_core::here::HERE.desktop_panels {
            return;
        }
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat.running = true;
        snap.settings.orbit.camera_tiles = false;
        snap.settings.orbit.wheel = false;
        snap.settings.orbit.quick_menu = false;
        snap.settings.translate.enabled = false;
        if snap.settings.orbit.any() {
            return;
        }
        assert!(!super::wanted_on_desktop(&snap), "nothing wanted");
        snap.video_rec.desktop_badge = true;
        for state in [crate::state::VideoRecState::Starting, crate::state::VideoRecState::Recording] {
            snap.video_rec.state = state;
            assert!(super::wanted_on_desktop(&snap), "{state:?}: its badge's process runs");
        }
        snap.video_rec.state = crate::state::VideoRecState::Idle;
        assert!(!super::wanted_on_desktop(&snap), "ended");
    }

    /// verify2-r15 S5: the service's request for N4N0's menu has exactly one host whatever runs: VRChat in VR (SteamVR running), the SteamVR
    /// overlay's menu; VRChat in desktop mode, with SteamVR running or not, the desktop's panels, whose process then runs.
    #[test]
    fn the_menu_request_has_one_host_by_vrchat_s_mode() {
        if !orbiters_core::here::HERE.desktop_panels {
            return;
        }
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat.running = true;
        // (a Mac's VRChat is known by the engine's launcher of it)
        snap.launcher.desktop_game = Some(1);
        assert!(snap.settings.orbit.any(), "menus around VRChat's are on by default");
        // (SteamVR running, VRChat's desktop mode); VRChat in VR needs SteamVR.
        for (steamvr, desktop) in [(false, true), (true, true), (true, false)] {
            snap.steamvr.running = steamvr;
            snap.n4n0.desktop_mode = desktop;
            // The SteamVR overlay's menu runs while SteamVR does; the desktop's process while it is wanted.
            let vr_host = steamvr && crate::overlay::menu::serves_menu_request(&snap);
            let desktop_host = super::wanted_on_desktop(&snap) && super::desktop_serves_menu_request(&snap);
            assert!(vr_host != desktop_host, "SteamVR {steamvr}, desktop mode {desktop}: the SteamVR menu {vr_host}, the desktop's {desktop_host}");
            assert_eq!(desktop_host, desktop, "the host follows VRChat's mode");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Enzo: "when I grab a tile to scroll down, it just opens it".
    #[test]
    fn a_press_that_moves_scrolls_and_one_that_stays_presses() {
        let t = Instant::now();
        let mut drag = Drag::new(100.0, Some(Action::Pictures), false);
        assert_eq!(drag.follow(300.0, 1000.0, 532.0, true, t), None, "where it starts");
        assert_eq!(drag.follow(305.0, 1000.0, 532.0, true, t), None, "a hand's shake is still a press");
        assert!(!drag.moved);
        assert_eq!(drag.follow(250.0, 1000.0, 532.0, true, t), Some(150.0), "up the page, on down the list");
        assert!(drag.moved);
        assert_eq!(drag.follow(305.0, 1000.0, 532.0, true, t), Some(95.0), "moved once, a drag for good");
        assert_eq!(drag.follow(900.0, 1000.0, 532.0, false, t), Some(0.0), "with no give, not past the top");
        assert!(drag.follow(900.0, 1000.0, 532.0, true, t).unwrap() < 0.0, "with it, a little past the top");
    }

    /// Round 6, seen in the game: the newest capture was asked for twice, as a capture and as the newest of all, and the list
    /// coming again then lost what had been read of it, for good: blank tiles, in the gallery too.
    #[test]
    fn the_newest_pictures_are_asked_for_once_and_stay_when_the_list_comes_again() {
        let list = || vec![listed("a", true, true), listed("b", true, true), listed("c", false, false)];
        let mut recents = Recents { loaded: list(), seen: Some((0, 0)), ..Default::default() };
        recents.keep_the_newest();
        let mut once = recents.asked.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(once.len(), recents.asked.len(), "{:?}", recents.asked);
        assert!(once.contains(&0) && once.contains(&1));
        recents.loaded[0].image = Some(ColorImage::from_rgb([1, 1], &[0, 0, 0]).into());
        // The same one twice, however it came: what was read stays.
        recents.asked.push(0);
        let (tx, rx) = mpsc::channel();
        recents.rx = Some(rx);
        tx.send(list()).unwrap();
        assert!(recents.follow((0, 0), PathBuf::new(), Vec::new(), None));
        assert!(recents.loaded[0].image.is_some());
        assert!(recents.loaded[0].asked);
    }

    /// A set of one place's captures, open, when the list is read again with another name for that place (the visit history learned it, VRChat renamed the world): what it held
    /// is still in it, and it goes by the new name. It emptied until Back and opening it again (the second review of `window-quick`, F2).
    #[test]
    fn an_open_set_keeps_its_captures_when_its_place_is_renamed() {
        use panels::GalleryFilter;
        fn renamed(_: &std::path::Path, _: &[PathBuf]) -> Vec<LoadedRecent> {
            let mut list = vec![listed("cap-1", true, true), listed("cap-2", true, true), listed("elsewhere", true, true)];
            list[0].title = "B".into();
            list[1].title = "B".into();
            list
        }
        let layout = Default::default();
        let mut first = vec![listed("cap-1", true, true), listed("cap-2", true, true), listed("elsewhere", true, true)];
        first[0].title = "A".into();
        first[1].title = "A".into();
        let mut recents = Recents { loaded: first, seen: Some((0, 0)), lister: Some(renamed), ..Default::default() };
        recents.arrange(GalleryFilter::All, layout, None);
        assert_eq!(recents.shown.iter().map(|r| r.count).collect::<Vec<_>>(), [2, 1], "one tile for the two of A");
        // Opened, as a press on that tile does.
        recents.set_members = recents.loaded.iter().filter(|l| l.at == Some(0)).map(|l| l.key.clone()).collect();
        recents.set = Some("A".into());
        recents.arrange(GalleryFilter::All, layout, None);
        assert_eq!(recents.shown.len(), 2, "the set, opened");
        // The library changed: the list is read again, and the place has another name in it.
        let began = Instant::now();
        while !recents.follow((1, 0), PathBuf::new(), Vec::new(), None) {
            assert!(began.elapsed() < Duration::from_secs(10), "the list never came");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(recents.arrange(GalleryFilter::All, layout, None));
        assert_eq!(recents.shown.iter().map(|r| r.dir.clone()).collect::<Vec<_>>(), [PathBuf::from("cap-1"), PathBuf::from("cap-2")], "both are still in it, and nothing else");
        assert_eq!(recents.set.as_deref(), Some("B"), "and it goes by the new name");
        assert_eq!(recents.shown.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["B", "B"]);
    }

    fn listed(key: &str, session: bool, has_view: bool) -> LoadedRecent {
        let path = PathBuf::from(key);
        LoadedRecent {
            source: if session { crate::worlds::Picture::Session(path.clone()) } else { crate::worlds::Picture::Shot { path: path.clone(), size: 1, width: 560 } },
            key: path,
            world_id: String::new(),
            title: key.into(),
            image: None,
            asked: false,
            has_view,
            session,
            picture: session,
            video: None,
            taken: 0,
            modified: 0,
            aspect: 16.0 / 9.0,
            at: None,
        }
    }

    /// Enzo: "a general gallery with all the vrchat pictures and 3D captures shown together (we can have a filter to only show the 3D ones)".
    #[test]
    fn the_gallery_shows_all_or_the_captures_and_tiles_keep_to_what_they_are() {
        use panels::{GalleryFilter, RecentKind};
        let layout = Default::default();
        let mut recents = Recents { loaded: vec![listed("a.png", false, false), listed("cap", true, true), listed("b.png", false, false), listed("raw", true, false)], ..Default::default() };
        assert!(recents.arrange(GalleryFilter::All, layout, None));
        assert!(!recents.arrange(GalleryFilter::All, layout, None), "nothing changed: the same tiles");
        assert_eq!(recents.shown.iter().map(|r| r.kind).collect::<Vec<_>>(), [RecentKind::Picture, RecentKind::Capture, RecentKind::Picture, RecentKind::NoView]);
        assert!(recents.arrange(GalleryFilter::Captures, layout, None));
        assert_eq!(recents.shown.iter().map(|r| r.kind).collect::<Vec<_>>(), [RecentKind::Capture], "a recording with no 3D yet is not in Only 3D");
        // A tile's number is its place among those shown.
        assert_eq!(recents.tile(0).unwrap().key, PathBuf::from("cap"));
        assert!(recents.tile(1).is_none());

        // Picking a picture for a VRChat invite filters out 3D captures and unsupported files BEFORE showing.
        let mut pick_list = Recents {
            loaded: vec![listed("photo1.png", false, false), listed("cap3d", true, true), listed("bad.gif", false, false), listed("photo2.jpg", false, false)],
            ..Default::default()
        };
        let invite_plus = crate::controller::invite_picture::PickRule { send: crate::controller::invite_picture::SendKind::Invite, vrchat_plus: true, friend_has_orbiters: false };
        assert!(pick_list.arrange(GalleryFilter::All, layout, Some(invite_plus)));
        assert_eq!(pick_list.shown.iter().map(|r| r.dir.clone()).collect::<Vec<_>>(), [PathBuf::from("photo1.png"), PathBuf::from("photo2.jpg")]);
        // Orbiters message or without VRChat Plus: picker shows nothing.
        let orb_msg = crate::controller::invite_picture::PickRule { send: crate::controller::invite_picture::SendKind::OrbitersMessage, vrchat_plus: true, friend_has_orbiters: true };
        assert!(pick_list.arrange(GalleryFilter::All, layout, Some(orb_msg)));
        assert!(pick_list.shown.is_empty());
    }

    #[test]
    fn pictures_far_from_the_page_are_let_go_and_no_longer_asked_for() {
        let mut recents = Recents { loaded: (0..10).map(|i| listed(&format!("{i}.png"), false, false)).collect(), ..Default::default() };
        recents.arrange(panels::GalleryFilter::All, Default::default(), None);
        // None is read here: the readers wait on an empty queue once they have taken what they could not read.
        recents.ask(0, 3);
        assert_eq!(recents.asked.len(), 4);
        recents.ask(0, 3);
        assert_eq!(recents.asked.len(), 4, "asked once");
        recents.keep(2, 9);
        assert_eq!(recents.asked.len(), 2);
        assert!(!recents.loaded[0].asked && recents.loaded[3].asked);
        // Left: all goes.
        recents.keep(1, 0);
        assert!(recents.asked.is_empty());
    }

    #[test]
    #[ignore = "reads a real session: ORBIT_SESSION=<its folder>"]
    fn a_real_session_reads_for_the_3d_view() {
        let dir = PathBuf::from(std::env::var("ORBIT_SESSION").unwrap());
        let progress = super::super::worlds::catalog::Progress::default();
        let t = Instant::now();
        let capture = super::super::worlds::catalog::read_local(&dir, &progress).unwrap();
        println!("{} splats in {:?}; eye {:?} ground {} sky {} farthest {}", capture.gaussians.len(), t.elapsed(), capture.view.eye(), capture.view.ground(), capture.sky.is_some(), capture.farthest());
        assert!(capture.gaussians.len() > 1000);
        // Its start eye is where there are splats, as the distance sort says.
        assert!(capture.within(30.0) > capture.gaussians.len() / 4);
    }

    /// Enzo: "a bouncing / elastic effect when reaching the limit (top or bottom) or trying to scroll up when we're already all the way up".
    #[test]
    fn a_list_gives_at_its_ends_and_comes_back() {
        // Under the hand: all of it within its ends, less and less past them, and never far.
        // (Apple's rubber band, in a view as long as the Instances sheet's list: Enzo, "the apple like scroll stretch / bounce")
        let rubber_band = |wanted: f32, max: f32| elastic::band(wanted, max, 532.0);
        assert_eq!(rubber_band(500.0, 1000.0), 500.0);
        assert!(rubber_band(-40.0, 1000.0) < 0.0 && rubber_band(-40.0, 1000.0) > -40.0);
        assert!(rubber_band(1040.0, 1000.0) > 1000.0 && rubber_band(1040.0, 1000.0) < 1040.0);
        assert!(rubber_band(-4000.0, 1000.0) > -532.0, "never as far as the list's view is long");
        assert!(rubber_band(-400.0, 1000.0) < rubber_band(-200.0, 1000.0), "the further, the further");
        // A list that does not scroll gives too.
        assert!(rubber_band(-40.0, 0.0) < 0.0 && rubber_band(40.0, 0.0) > 0.0);
        let run = |mut x: f32, mut v: f32, max: f32, elastic: bool| {
            let (mut to, mut furthest) = (x.clamp(0.0, max), x);
            for _ in 0..600 {
                (x, v, to) = scroll_step(x, v, to, max, 1.0 / 90.0, elastic);
                if (x - max / 2.0).abs() > (furthest - max / 2.0).abs() {
                    furthest = x;
                }
            }
            (x, v, furthest)
        };
        // Let go past the top, it comes back and rests at the very top, and not beyond it into the list.
        let (x, v, _) = run(-60.0, 0.0, 1000.0, true);
        assert_eq!((x, v), (0.0, 0.0));
        let (x, v, _) = run(1060.0, 0.0, 1000.0, true);
        assert_eq!((x, v), (1000.0, 0.0));
        // Thrown at its end, it runs past by something to see, and not by much, and comes to rest there.
        let (x, v, furthest) = run(900.0, 4000.0, 1000.0, true);
        assert_eq!((x, v), (1000.0, 0.0));
        assert!(furthest > 1015.0 && furthest < 1080.0, "{furthest}");
        let (x, _, furthest) = run(100.0, -4000.0, 1000.0, true);
        assert_eq!(x, 0.0);
        assert!(furthest < -15.0 && furthest > -80.0, "{furthest}");
        // Thrown with room, it slows and stops inside.
        let (x, v, furthest) = run(0.0, 900.0, 5000.0, true);
        assert_eq!(v, 0.0);
        assert!(x > 200.0 && x < 500.0 && furthest >= 0.0, "{x}");
        // With Reduce motion, no give at all.
        let (x, _, furthest) = run(900.0, 4000.0, 1000.0, false);
        assert_eq!(x, 1000.0);
        assert!(furthest <= 1000.0);
        // At rest nothing moves, and its wheel still glides.
        assert_eq!(scroll_step(300.0, 0.0, 300.0, 1000.0, 1.0 / 90.0, true), (300.0, 0.0, 300.0));
        let (x, _, to) = scroll_step(300.0, 0.0, 500.0, 1000.0, 1.0 / 90.0, true);
        assert!(x > 300.0 && x < 500.0 && to == 500.0);
        // A slow frame does not fling it.
        let (x, _, _) = scroll_step(1100.0, 0.0, 1000.0, 1000.0, 0.2, true);
        assert!((1000.0..1100.0).contains(&x));
    }

    /// Enzo: "be able to throw the scrolling so we can go faster".
    #[test]
    fn a_list_let_go_while_moving_is_thrown_and_one_let_go_at_rest_is_not() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut drag = Drag::new(0.0, None, false);
        drag.follow(500.0, 9000.0, 532.0, true, at(0));
        for (i, ms) in (10..=100).step_by(10).enumerate() {
            drag.follow(500.0 - 20.0 * (i as f32 + 1.0), 9000.0, 532.0, true, at(ms));
        }
        let thrown = drag.throw(at(105));
        assert!(thrown > 1000.0, "down the list, about 2000 a second: {thrown}");
        // Held still a moment before letting go: nothing.
        assert_eq!(drag.throw(at(400)), 0.0);
        // A press that never moved, or the bar: nothing.
        assert_eq!(Drag::new(0.0, None, false).throw(at(0)), 0.0);
        let mut bar = Drag::new(0.0, None, true);
        bar.measure(0.0, at(0));
        bar.measure(800.0, at(50));
        assert_eq!(bar.throw(at(60)), 0.0);
    }

    #[test]
    fn where_the_person_was_is_a_row_for_each_world_the_last_time_first() {
        use orbiters_n4n0_core::menu::InstanceRow;
        let row = |world: &str, id: &str, instance: &str, at: u64| InstanceRow { location: format!("wrld_{id}:{instance}~region(eu)"), world: world.into(), at };
        let now = 100_000;
        let rows = [row("Rain", "a", "1", now - 300), row("Sky", "b", "2", now - 600), row("Rain", "a", "3", now - 1320), row("", "c", "4", now - 7200)];
        let worlds = visited_worlds(&rows, now, &HashMap::new(), None, &|_| panels::VisitStar::None);
        assert_eq!(worlds.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["Rain", "Sky", "A world"]);
        assert!(worlds[0].location.contains(":1~"), "the invite goes to the last time");
        assert_eq!(worlds[0].earlier.len(), 1, "the time before is a choice of its own");
        assert!(worlds[0].earlier[0].0.contains(":3~"));
        assert!(worlds[0].line.contains("EU") || worlds[0].line.contains("eu"), "{}", worlds[0].line);
        // All of them: the sheet scrolls.
        let many: Vec<InstanceRow> = (0..120).map(|i| row("W", &i.to_string(), "1", now - i)).collect();
        assert_eq!(visited_worlds(&many, now, &HashMap::new(), None, &|_| panels::VisitStar::None).len(), 120);
    }

    #[test]
    fn the_end_of_a_flight_is_said_either_way() {
        assert_eq!(flight_words(None, None).0, "3D picture saved");
        let failed = flight_words(Some("no frames"), None);
        assert!(failed.0.contains("stopped") && failed.1 == "no frames");
        // How far the person went: said past 5 cm, or when VRChat saw the avatar go; a little sway is not.
        let moved = |m: f32, walked| Some(pose_timer::Moved { most_m: m, walked });
        assert_eq!(flight_words(None, moved(0.02, false)).0, "3D picture saved");
        assert_eq!(flight_words(None, moved(0.123, false)).0, "3D picture saved, but you moved 12 cm");
        assert!(flight_words(None, moved(0.123, false)).1.contains("press 3D of people again"));
        assert_eq!(flight_words(None, moved(0.0, true)).0, "3D picture saved, but you moved");
        assert!(flight_words(Some("no frames"), moved(0.3, true)).0.contains("stopped"), "what stopped it goes first");
    }

    #[test]
    fn with_no_menu_up_the_pill_says_what_a_picture_is_doing_and_otherwise_nothing() {
        use orbiters_n4n0::status::PhotoWait;
        let mut snap = Snapshot::new(Default::default());
        assert_eq!(away_words(&snap, &None, None), None, "nothing to say: nothing shows");
        snap.n4n0.photo_wait = Some(PhotoWait::Camera);
        assert!(away_words(&snap, &None, None).unwrap().1.contains("Stream Camera"));
        snap.n4n0.photo_wait = Some(PhotoWait::Move);
        assert!(away_words(&snap, &None, None).unwrap().0.contains("Move VRChat's camera"));
        // What stopped it goes before waiting; a countdown goes before anything.
        let note = Some(("a".to_string(), "b".to_string()));
        assert_eq!(away_words(&snap, &note, None).unwrap().0, "a");
        snap.n4n0.photo_countdown = Some(3);
        assert_eq!(away_words(&snap, &note, None).unwrap().0, "3D picture in 3");
    }

    #[test]
    fn a_picture_that_cannot_start_says_why_for_a_moment() {
        let t0 = Instant::now();
        let mut note = PictureNote::default();
        let closed = |n| Some((n, orbiters_n4n0::platform::CAMERA_CLOSED.to_string()));
        // What was said before these panels came up is not repeated.
        assert_eq!(note.follow(&closed(3), t0), None);
        assert_eq!(note.follow(&closed(3), t0 + Duration::from_secs(60)), None);
        // A press, the service refuses: said at once, with the way out.
        let said = note.follow(&closed(4), t0).expect("a change").expect("words");
        assert!(said.0.contains("camera") && said.1.contains("Stream Camera"), "{said:?}");
        assert_eq!(note.follow(&closed(4), t0 + Duration::from_secs(1)), None, "said once");
        // Then it goes by itself, and only once.
        assert_eq!(note.follow(&closed(4), t0 + NOTE_FOR), Some(None));
        assert_eq!(note.follow(&closed(4), t0 + NOTE_FOR + Duration::from_secs(1)), None);
        // Another reason says itself.
        let said = note.follow(&Some((5, "Your avatar is in it".into())), t0).expect("a change").expect("words");
        assert_eq!(said.1, "Your avatar is in it");
    }

    #[test]
    fn a_part_comes_on_a_spring_and_settles_home() {
        let mut a = Appear::new(0, true);
        assert_eq!(a.position(), 0.0);
        let (mut most, mut t) = (0.0f32, 0.0);
        while !a.settled() && t < 2.0 {
            a.step(1.0 / 60.0);
            most = most.max(a.position());
            t += 1.0 / 60.0;
        }
        assert!(a.settled() && t < 0.8, "settled in {t} s");
        assert!(most > 1.0 && most < 1.12, "a little past its place: {most}");
        assert_eq!(a.position(), 1.0);
    }

    /// A sheet out of what opened it: no bounce on what is read, small at first about the press, home within the budget of 22 frames at 72 Hz.
    #[test]
    fn a_sheet_comes_out_of_what_opened_it_without_a_bounce_within_the_budget() {
        for hz in [60.0, 72.0, 90.0, 120.0] {
            let mut a = Appear::out_of(pos2(-300.0, 40.0), pos2(0.0, 0.0));
            let (morph, size) = a.morph().expect("on its way");
            assert_eq!((morph.from, size), (pos2(-300.0, 40.0), MORPH_FROM));
            assert!((morph.way() - vec2(300.0, -40.0).normalized()).length() < 1e-5, "towards the sheet's middle");
            let (mut most, mut frames, mut last) = (0.0f32, 0, 0.0f32);
            while !a.settled() && frames < 200 {
                a.step(1.0 / hz);
                frames += 1;
                assert!(a.position >= last - 1e-6, "{hz} Hz: never back");
                (most, last) = (most.max(a.position), a.position);
            }
            assert!(frames as f32 / hz <= 22.0 / 72.0, "{hz} Hz: at rest after {frames} frames");
            assert!(most <= 1.0, "{hz} Hz: never past its place: {most}");
            assert_eq!((a.morph(), a.position(), a.alpha()), (None, 1.0, 1.0), "at rest it is a part as any other");
        }
        assert_eq!(Morph { from: pos2(3.0, 4.0), to: pos2(3.0, 4.0) }.way(), Vec2::ZERO, "pressed at the sheet's own middle: it only grows");
    }

    #[test]
    fn parts_start_one_after_another_and_at_once_with_less_motion() {
        let mut later = Appear::new(5, true);
        later.step(0.016);
        assert_eq!(later.position(), 0.0, "its turn has not come");
        assert!(Appear::new(3, false).settled());
        assert_eq!(Appear::new(3, false).alpha(), 1.0);
    }

    #[test]
    fn a_long_turn_does_not_blow_the_spring_up() {
        let mut a = Appear::new(0, true);
        for _ in 0..60 {
            a.step(1.0);
            assert!(a.position().is_finite() && a.position() < 1.3);
        }
        assert!(a.settled());
    }

    #[test]
    fn a_second_ring_blooms_stays_while_pointed_at_and_goes_a_moment_after() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut b = Bloom::default();
        assert_eq!(b.step(Some(Zone::WheelWorlds), at(0)), None, "a cell that does not bloom");
        assert_eq!(b.step(Some(Zone::WheelPictures), at(10)), Some(Group::Pictures), "at once");
        assert_eq!(b.step(Some(Zone::BloomWorld), at(100)), Some(Group::Pictures), "on its cells");
        // Crossing the gap between two cells does not close it.
        assert_eq!(b.step(None, at(200)), Some(Group::Pictures));
        assert_eq!(b.step(Some(Zone::BloomPeople), at(300)), Some(Group::Pictures));
        assert_eq!(b.step(None, at(400)), Some(Group::Pictures));
        assert_eq!(b.step(None, at(400) + BLOOM_GRACE), None, "gone");
        // Another cell that blooms takes over at once.
        assert_eq!(b.step(Some(Zone::WheelPictures), at(2000)), Some(Group::Pictures));
        assert_eq!(b.step(Some(Zone::WheelPlaying), at(2100)), Some(Group::Playing));
    }

    #[test]
    fn how_long_ago_reads_in_a_word() {
        assert_eq!(ago(10), "just now");
        assert_eq!(ago(600), "10 min ago");
        assert_eq!(ago(7200), "2 h ago");
        assert_eq!(ago(200_000), "2 d ago");
    }

}

/// The menus as a headset uses them, with nothing of SteamVR: what a person does, and what happens.
#[cfg(test)]
mod flows;

/// Runs the test `name` again alone in a test process of its own, and says whether the caller is that process (then it does
/// its work) or the one that started it (the child passed: nothing more to do). For what is one per process and that other
/// tests' code takes too, such as the mouse's raw-input registration (batch 1214).
#[cfg(test)]
pub(crate) fn alone_in_a_process(name: &str) -> bool {
    const CHILD: &str = "ORBITERS_ALONE_TEST";
    if std::env::var_os(CHILD).is_some_and(|v| v == name) {
        return true;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env(CHILD, name)
        .output()
        .unwrap();
    let said = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{name} alone in its process failed:\n{said}");
    assert!(said.contains("1 passed"), "{name} did not run in its process:\n{said}");
    false
}

/// Social's search (batch 1202 round 5) as the overlay takes presses and keys.
#[cfg(test)]
mod social_search {
    use super::*;
    use orbiters_core::launcher::{Friend, LauncherState, Presence, Source, Whereabouts};

    fn snapshot() -> Snapshot {
        let mut snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        let mut l = LauncherState { source: Source::SignedIn { user_id: "usr_cccccccc-cccc-cccc-cccc-cccccccccccc".into(), name: "Me".into() }, ..Default::default() };
        for (i, name) in ["Amber Sample", "Quiet Kite", "Nova Sample", "Kite Runner"].iter().enumerate() {
            let presence = if i % 2 == 0 { Presence::InGame } else { Presence::Offline };
            l.friends.push(Friend { id: format!("usr_00000000-0000-4000-8000-{i:012}"), name: (*name).into(), presence, whereabouts: if i % 2 == 0 { Whereabouts::Private } else { Whereabouts::Offline }, ..Default::default() });
        }
        orbiters_core::launcher_feed::regroup(&mut l, &[]);
        snap.launcher.set(l);
        snap
    }

    #[test]
    fn the_search_takes_the_keys_until_someone_is_opened() {
        let _one = super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, false);
        let mut snap = snapshot();
        panels.open = Some(Around::QuickMenu);
        panels.facts.sheet = Some(Sheet::Social);
        panels.facts.gallery_scroll = 300.0;
        let act = |panels: &mut Panels, action: Action, snap: &Snapshot| panels.act(action, snap, &mut Pressed::default());
        act(&mut panels, Action::SocialFind, &snap);
        assert!(panels.social.typing && panels.social.finding);
        for c in "kitx".chars() {
            act(&mut panels, Action::SocialType(c), &snap);
        }
        act(&mut panels, Action::SocialBackspace, &snap);
        assert_eq!(panels.social.search, "kit", "the page's keys type in the search, as they are");
        assert!(panels.social.draft.is_empty(), "not in the message");
        assert_eq!(panels.facts.gallery_scroll, 0.0, "what it finds shows from the first");
        let found: Vec<String> = panels.facts_of(&snap).social.rows.iter().filter(|r| r.header.is_none()).map(|r| r.name.clone()).collect();
        assert_eq!(found, vec!["Kite Runner".to_string(), "Quiet Kite".into()], "both found, in the window's sections (offline both)");
        // The composer's field pressed: the keys write the message again.
        act(&mut panels, Action::SocialWrite, &snap);
        act(&mut panels, Action::SocialType('h'), &snap);
        assert_eq!((panels.social.search.as_str(), panels.social.draft.as_str()), ("kit", "H"));
        // Back in the search, cleared, then the computer's keys: a name and Enter opens the first found, and lets the keys go.
        act(&mut panels, Action::SocialFind, &snap);
        act(&mut panels, Action::SocialFindClear, &snap);
        assert!(panels.social.search.is_empty() && panels.social.typing);
        let seen = panels.social_keys_seen.unwrap_or(0);
        snap.n4n0.keys = vec![(seen + 1, orbiters_n4n0_core::menu::KeyInput::Text("nova".into())), (seen + 2, orbiters_n4n0_core::menu::KeyInput::Enter)];
        panels.social_turn(&snap);
        assert_eq!(panels.social.search, "nova");
        assert_eq!(panels.social.open, panels::SocialKey::Person(panels::share_sheet::person_key("usr_00000000-0000-4000-8000-000000000002")));
        assert!(!panels.social.typing && !panels.social.finding, "the conversation shows, the keys let go");
        assert_eq!(panels.facts_of(&snap).social.head.0, "Nova Sample");
        // A person picked from what was found lets the keys go too, the search kept.
        act(&mut panels, Action::SocialFind, &snap);
        act(&mut panels, Action::SocialPick(panels::SocialKey::N4n0), &snap);
        assert!(!panels.social.typing && !panels.social.finding);
        assert_eq!(panels.social.search, "nova");
    }
}

#[cfg(test)]
mod review_gallery_follow {
    use super::*;
    fn entry(n: usize) -> LoadedRecent { let key = PathBuf::from(format!("anchor-{n}.png")); LoadedRecent { source: crate::worlds::Picture::Shot { path: key.clone(), size: 1, width: 64 }, key, world_id: String::new(), title: n.to_string(), image: None, asked: false, has_view: false, session: false, picture: false, video: None, taken: (1000-n) as u64, modified: 0, aspect: [0.75, 1.8, 1.0][n%3], at: None } }
    #[test]
    fn review_an_intentional_filter_reset_starts_at_the_top() {
        let _one = super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, false);
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        panels.open = Some(Around::QuickMenu); panels.facts.sheet = Some(Sheet::Pictures);
        panels.facts.gallery_filter = panels::GalleryFilter::Captures;
        panels.recents.loaded = (0..27).map(|n| { let mut e = entry(n); if n >= 9 { e.session = true; e.has_view = true; } e }).collect();
        panels.recents.arrange(panels::GalleryFilter::Captures, snap.settings.photos_layout, None);
        panels.recents.seen = Some((0, crate::worlds::picture_revision())); panels.recents.listed = Some(Instant::now());
        panels.facts.recent = panels.recents.shown.clone();
        assert_eq!(panels.facts.recent[0].dir, PathBuf::from("anchor-9.png"));
        panels.act(Action::Filter(panels::GalleryFilter::All), &snap, &mut Pressed::default());
        panels.follow(&snap, 0);
        assert_eq!(panels.facts.recent[0].dir, PathBuf::from("anchor-0.png"));
        assert_eq!((panels.facts.gallery_scroll, panels.gallery_to), (0.0, 0.0), "a deliberate filter change is not progressive insertion");
    }
    #[test]
    fn review_follow_preserves_the_top_source_during_insertion_and_an_active_drag() {
        let _one = super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, false);
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        panels.open = Some(Around::QuickMenu); panels.facts.sheet = Some(Sheet::Pictures);
        panels.recents.loaded = (3..21).map(entry).collect();
        panels.recents.arrange(panels::GalleryFilter::All, snap.settings.photos_layout, None);
        panels.recents.seen = Some((0, crate::worlds::picture_revision()));
        panels.facts.recent = panels.recents.shown.clone();
        let before = panels::sheet_items(Sheet::Pictures, &panels.facts).into_iter().find(|i| i.action == Action::Capture(0)).unwrap().rect.top();
        panels.drag = Some(Drag::new(0.0, Some(Action::Capture(0)), false));
        let (tx, rx) = mpsc::channel(); panels.recents.rx = Some(rx); tx.send((0..21).map(entry).collect()).unwrap();
        panels.follow(&snap, 0);
        let n = panels.facts.recent.iter().position(|r| r.dir == PathBuf::from("anchor-3.png")).unwrap();
        let after = panels::sheet_items(Sheet::Pictures, &panels.facts).into_iter().find(|i| i.action == Action::Capture(n)).unwrap().rect.top();
        assert_eq!(after, before, "incoming entries moved the top visible source");
        assert!(panels.facts.gallery_scroll > 0.0);
        assert_eq!(panels.drag.unwrap().scroll, panels.facts.gallery_scroll, "the held drag must inherit the anchor correction");
        let neighbor = panels.facts.recent.iter().position(|r| r.dir == PathBuf::from("anchor-4.png")).unwrap();
        let old_y = panels::sheet_items(Sheet::Pictures, &panels.facts).into_iter().find(|i| i.action == Action::Capture(neighbor)).unwrap().rect.top();
        let (tx, rx) = mpsc::channel(); panels.recents.rx = Some(rx); tx.send((0..21).filter(|n| *n != 3).map(entry).collect()).unwrap();
        panels.follow(&snap, 0);
        let neighbor = panels.facts.recent.iter().position(|r| r.dir == PathBuf::from("anchor-4.png")).unwrap();
        assert_eq!(panels::sheet_items(Sheet::Pictures, &panels.facts).into_iter().find(|i| i.action == Action::Capture(neighbor)).unwrap().rect.top(), old_y, "removing the anchor must preserve its nearest surviving neighbor");
        assert_eq!(panels.drag.unwrap().scroll, panels.facts.gallery_scroll);

    }
}

/// Social's faces for one part (batch 1202): each face it may show is asked of [`faces::Faces`] (read off this thread), and the ones ready are
/// made textures of the part's own (`load`), kept in its `pictures` by whose and which version, the versions before let go. The rest show
/// their initial meanwhile.
#[allow(clippy::too_many_arguments)]
/// The avatar the gun holds, as the settings say: its address and picture.
fn gun_chosen(snap: &Snapshot) -> Option<(String, String)> {
    snap.settings.avatar_gun.loaded.as_ref().map(|c| (c.id.clone(), c.thumbnail.clone()))
}

/// The avatar gun's avatars in view and the one loaded, or Public Avatars' in view and the one picked: their VRChat pictures into `facts`,
/// kept on this computer (the folder the window keeps them in) or read through the service, by the page's own set of pictures, on a
/// screen's page and a headset's alike. `textures` and `now` are the page's (egui's clock on a screen, the overlay's on the worker's pages).
#[allow(clippy::too_many_arguments)]
fn avatar_pictures_into(
    facts: &mut Facts,
    sheet: Sheet,
    gun_pictures: &mut Option<crate::worlds::Pictures>,
    avatar_pictures: &mut Option<crate::worlds::Pictures>,
    backend: &Ctl,
    // The avatar the gun holds as the settings say (its address and picture), for when its tile is not in view.
    gun_chosen: Option<(String, String)>,
    ctx: &egui::Context,
    textures: &crate::overlay::PaintTextures,
    now: f64,
) {
    let set = match sheet {
        Sheet::AvatarGun => gun_pictures,
        Sheet::PublicAvatars => avatar_pictures,
        _ => return,
    };
    let pictures = set.get_or_insert_with(|| crate::worlds::Pictures::with_backend(ctx, Some(backend.clone())).within(super::PICTURES_HOLD));
    let scroll = facts.gallery_scroll;
    if sheet == Sheet::AvatarGun {
        let gun = &mut facts.avatar_gun;
        let Some(scope) = gun.scope.clone() else { return };
        let mut picture = |id: &str, url: &str| (!url.is_empty()).then(|| pictures.get_at(textures, now, &crate::worlds::Picture::Avatar { scope: scope.clone(), avatar_id: id.to_string(), url: url.to_string() }).map(|t| t.id())).flatten();
        for i in panels::avatar_gun_sheet::shown(gun, scroll) {
            let (id, url) = (gun.tiles[i].id.clone(), gun.tiles[i].url.clone());
            gun.tiles[i].picture = picture(&id, &url);
        }
        if let (Some(loaded), Some(chosen)) = (gun.loaded.as_mut(), gun_chosen) {
            let shown = gun.tiles.iter().find(|t| t.loaded).map(|t| (t.id.clone(), t.url.clone())).unwrap_or(chosen);
            loaded.1 = picture(&shown.0, &shown.1);
        }
        return;
    }
    let f = &mut facts.public_avatars;
    let Some(scope) = f.scope.clone() else { return };
    let mut picture = |id: &str, url: &str| (!url.is_empty()).then(|| pictures.get_at(textures, now, &crate::worlds::Picture::Avatar { scope: scope.clone(), avatar_id: id.to_string(), url: url.to_string() }).map(|t| t.id())).flatten();
    if !f.keys {
        for i in panels::public_avatars_sheet::shown(f, scroll) {
            let (id, url) = (f.tiles[i].avatar.id.clone(), f.tiles[i].avatar.thumbnail.clone());
            f.tiles[i].picture = picture(&id, &url);
        }
    }
    if let Some((a, _, pic)) = f.selected.as_mut() {
        *pic = picture(&a.id, &a.thumbnail);
    }
}

fn social_faces(
    faces: &mut Option<faces::Faces>,
    backend: &Ctl,
    scope: Option<&crate::controller::vrchat_data::Scope>,
    pictures: &mut HashMap<String, TextureHandle>,
    load: &dyn Fn(String, ColorImage) -> TextureHandle,
    social: &mut panels::SocialFacts,
    sheet: bool,
    wing: bool,
    tile: bool,
) {
    let faces = faces.get_or_insert_with(|| faces::Faces::new(Some(backend.clone())));
    let mut ready = Vec::new();
    let mut shown: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (key, (url, user)) in panels::social_sheet::faces_wanted(social, sheet, wing, tile) {
        let Some((version, image)) = faces.want(scope, &user, &url) else { continue };
        let name = format!("face {user} {version}"); // i18n: not shown (a key of the picture cache)
        if !pictures.contains_key(&name) {
            let before = format!("face {user} "); // i18n: not shown (a key of the picture cache)
            pictures.retain(|k, _| !k.starts_with(&before));
            pictures.insert(name.clone(), load(name.clone(), (*image).clone()));
        }
        let size = image.size;
        if let Some(texture) = pictures.get(&name) {
            ready.push((key, texture.id(), size));
        }
        shown.insert(name);
    }
    // Only the faces near the view are asked for (round 5: the whole friends list scrolls by): the part's textures of the others go
    // once they far outnumber them, and come back from the loader's kept pictures if scrolled to again.
    if pictures.len() > shown.len() * 2 + 64 {
        pictures.retain(|k, _| !k.starts_with("face ") || shown.contains(k)); // i18n: not shown (a key of the picture cache)
    }
    social.pictures = ready;
}

#[cfg(test)]
mod desktop_typing_audit_tests {
    use super::*;
    use orbiters_n4n0_core::menu::KeyInput;
    use std::sync::Arc;

    fn desktop_panels() -> (Panels, Snapshot) {
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        let mut p = Panels::new(Arc::new(crate::screenshot::Still), 2.0, true);
        p.facts.desktop = true;
        p.worlds_here = true;
        p.takeover_place = Some(zones::Placed {
            zone: Zone::Takeover,
            rect: egui::Rect::from_min_size(pos2(0.0, 44.0), vec2(1024.0, 576.0)),
            center: pos2(512.0, 332.0),
            unit: 1.0,
        });
        p.back_place = Some(zones::Placed {
            zone: Zone::SheetBack,
            rect: egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 620.0)),
            center: pos2(512.0, 310.0),
            unit: 1.0,
        });
        p.set_open(Some(zones::Around::QuickMenu), Vec::new(), &snap);
        (p, snap)
    }

    fn send_keys(panels: &mut Panels, snap: &mut Snapshot, inputs: &[KeyInput]) {
        let base = snap.n4n0.keys.last().map_or(0, |(n, _)| *n);
        snap.n4n0.keys = inputs.iter().enumerate().map(|(i, k)| (base + 1 + i as u32, k.clone())).collect();
        panels.menu_turn(snap);
        panels.social_turn(snap);
    }

    /// Audit of every overlay text field kind on desktop:
    /// 1) Avatar search (Shift+L types "L" without closing; Escape leaves field first; no on-screen keyboard)
    /// 2) World search & World feedback compose
    /// 3) YouTube search & N4N0 menu typing
    /// 4) Social composer & Social search
    #[test]
    fn every_overlay_text_field_captures_keys_and_hides_on_screen_keyboard_on_desktop() {
        // 1. Public Avatars search
        let (mut p, mut snap) = desktop_panels();
        let mut out = Pressed::default();
        p.act(Action::PublicAvatars, &snap, &mut out);
        assert_eq!(p.facts.sheet, Some(Sheet::PublicAvatars));
        assert!(!p.typing(), "not focused until field clicked");
        p.act(Action::PublicAvatarField, &snap, &mut out);
        assert!(p.typing(), "field_focused reports true so keys::capture swallows Shift+L from VRChat");
        let facts = p.facts_of(&snap);
        assert!(!facts.public_avatars.keys, "no on-screen keyboard in desktop mode");
        assert!(!panels::sheet_items(Sheet::PublicAvatars, &facts).iter().any(|i| matches!(i.action, Action::PublicAvatarKey(_))));
        send_keys(&mut p, &mut snap, &[
            KeyInput::Text("L".into()),
            KeyInput::Text("axy".into()),
            KeyInput::Left,
            KeyInput::Text("é".into()),
            KeyInput::End,
            KeyInput::Backspace,
            KeyInput::Enter,
        ]);
        assert_eq!(p.avatars.query(), "Laxé");
        assert_eq!(p.facts.sheet, Some(Sheet::PublicAvatars), "Shift+L never closes the overlay");
        // Escape leaves the field first while keeping the sheet open.
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves avatar search focus");
        assert_eq!(p.facts.sheet, Some(Sheet::PublicAvatars), "first Escape keeps sheet open");

        // 2. World search
        p.act(Action::Worlds, &snap, &mut out);
        assert_eq!(p.facts.sheet, Some(Sheet::Worlds));
        p.menu_turn(&snap); // prime worlds' key watermark on open turn
        if let Some(w) = p.stage.worlds.as_mut() {
            w.panel.page = crate::overlay::worlds::panel::Page::Typing;
        }
        p.report_menu();
        assert!(p.typing(), "world search typing captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("L".into()), KeyInput::Text("oft".into()), KeyInput::Home, KeyInput::Delete, KeyInput::Text("L".into())]);
        assert_eq!(p.stage.worlds.as_ref().unwrap().panel.query, "Loft");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves world search typing");
        assert_eq!(p.facts.sheet, Some(Sheet::Worlds));

        // 3. World feedback compose
        if let Some(w) = p.stage.worlds.as_mut() {
            w.panel.page = crate::overlay::worlds::panel::Page::Compose(crate::overlay::worlds::panel::Compose::Comment);
        }
        p.report_menu();
        assert!(p.typing(), "world comment compose captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Nice!".into()), KeyInput::SelectAll, KeyInput::Cut, KeyInput::Text("Great".into())]);
        assert_eq!(p.stage.worlds.as_ref().unwrap().panel.draft, "Great");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves world compose");

        // 4. YouTube search (Sheet::Menu, Page::Search)
        p.act(Action::Page(Target::YouTube), &snap, &mut out);
        assert_eq!(p.facts.sheet, Some(Sheet::Menu));
        assert!(p.typing(), "YouTube search starts focused on desktop");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Lofi".into()), KeyInput::Left, KeyInput::Text(" ".into())]);
        assert_eq!(p.stage.host.menu.query, "Lof i");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "first Escape leaves YouTube search focus");
        assert_eq!(p.facts.sheet, Some(Sheet::Menu), "YouTube search page stays open after first Escape");

        // 5. N4N0 menu Page::Type (e.g. StateName / Suggestion)
        p.stage.host.menu.open();
        p.stage.host.menu.page = Page::Type;
        p.menu_typing = true;
        p.report_menu();
        assert!(p.typing(), "N4N0 Page::Type captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Cat".into()), KeyInput::Home, KeyInput::Text("My ".into())]);
        assert_eq!(p.stage.host.menu.typed, "My Cat");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves Page::Type");

        // 6. Social composer & 7. Social search
        p.act(Action::Social, &snap, &mut out);
        assert_eq!(p.facts.sheet, Some(Sheet::Social));
        p.act(Action::SocialWrite, &snap, &mut out);
        assert!(p.typing(), "Social composer captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Hello".into()), KeyInput::SelectAll, KeyInput::Text("Hi!".into())]);
        assert_eq!(p.social.draft, "Hi!");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves Social composer");
        assert_eq!(p.facts.sheet, Some(Sheet::Social));

        p.act(Action::SocialFind, &snap, &mut out);
        assert!(p.typing(), "Social search captures keyboard");
        send_keys(&mut p, &mut snap, &[KeyInput::Text("Laxy".into()), KeyInput::Left, KeyInput::Delete]);
        assert_eq!(p.social.search, "Lax");
        send_keys(&mut p, &mut snap, &[KeyInput::Escape]);
        assert!(!p.typing(), "Escape leaves Social search");
        assert_eq!(p.facts.sheet, Some(Sheet::Social));
    }

    /// Regression for batch 1210: `Sheet::VideoHistory` cleared `stage.host.dirty` nowhere, so once
    /// `stage.host.dirty` was set (on opening the sheet), every turn at rest repainted the full page.
    #[test]
    fn video_history_at_rest_does_not_repaint_continuously() {
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        let backend: Ctl = std::sync::Arc::new(crate::screenshot::Still);
        let mut p = Panels::new(backend, 1.0, true);
        let client = egui::vec2(1280.0, 720.0);
        p.takeover_place = zones::place(Zone::Takeover, client);
        p.back_place = zones::place(Zone::SheetBack, client);
        p.set_open(Some(Around::QuickMenu), zones::layout(Around::QuickMenu, client), &snap);
        p.history.stand_in(panels::history_sheet::sample(20, 1_800_000_000));
        p.open_sheet(Sheet::VideoHistory, panels::history_sheet::TITLE, &snap);
        // Settle the initial two paints (first paint + font atlas settle).
        for _ in 0..4 {
            p.follow(&snap, 0);
            p.step_springs(0.05);
            p.paint(&snap, |_, _| {});
        }
        // Now at rest with no input: zero Takeover paints across 20 turns.
        let mut takeover_paints = 0usize;
        for _ in 0..20 {
            p.follow(&snap, 0);
            p.step_springs(0.016);
            p.paint(&snap, |panel, _| {
                if panel.zone == Zone::Takeover {
                    takeover_paints += 1;
                }
            });
        }
        assert_eq!(takeover_paints, 0, "VideoHistory must not repaint at rest");
        assert!(!p.stage.host.dirty, "stage.host.dirty cleared once VideoHistory painted");
    }

    /// Regression for batch 1210: scrolling a gallery-scroll sheet (`VideoHistory`, `Social`, `Pictures`)
    /// must only dirty `Zone::Takeover`, never `Zone::SheetBack` or the side wing panels in `self.list`.
    #[test]
    fn scrolling_a_sheet_does_not_dirty_sheet_back_or_wings() {
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings::default(), &[]);
        let backend: Ctl = std::sync::Arc::new(crate::screenshot::Still);
        let mut p = Panels::new(backend, 1.0, true);
        let client = egui::vec2(1280.0, 720.0);
        p.takeover_place = zones::place(Zone::Takeover, client);
        p.back_place = zones::place(Zone::SheetBack, client);
        p.set_open(Some(Around::QuickMenu), zones::layout(Around::QuickMenu, client), &snap);
        p.history.stand_in(panels::history_sheet::sample(60, 1_800_000_000));
        p.open_sheet(Sheet::VideoHistory, panels::history_sheet::TITLE, &snap);
        for _ in 0..4 {
            p.follow(&snap, 0);
            p.step_springs(0.05);
            p.paint(&snap, |_, _| {});
        }
        let mut list_paints = 0usize;
        let mut takeover_paints = 0usize;
        for _ in 0..10 {
            p.wheel(-1.0);
            p.step_springs(0.016);
            p.follow(&snap, 0);
            p.paint(&snap, |panel, _| {
                if panel.zone == Zone::Takeover {
                    takeover_paints += 1;
                } else {
                    list_paints += 1;
                }
            });
        }
        assert!(takeover_paints >= 5, "Takeover must repaint while scrolling (got {takeover_paints})");
        assert_eq!(list_paints, 0, "SheetBack and wing panels must stay clean while scrolling Takeover");
    }
}

/// Batch 1213: the Media page shows a picture or video the moment it is saved.
#[cfg(test)]
mod b1213_media_tests {
    use super::*;

    fn video(key: &str, title: &str, taken: u64) -> LoadedRecent {
        let v = crate::controller::video_rec::VideoMeta {
            path: PathBuf::from(key),
            content_id: None,
            world_id: String::new(),
            world_name: title.into(),
            instance: None,
            taken,
            duration_s: 75.0,
            width: 1920,
            height: 1080,
            thumbnail: None,
            people: Vec::new(),
            notes: String::new(),
            favorite: false,
        };
        video_recent(&v, None)
    }

    /// A VRChat picture saved in a month folder while the page shows: at its top about a second later, by itself. It waited for something else to
    /// make the page look again (nothing watched VRChat's folders, and a list read again waited five seconds).
    #[test]
    fn a_picture_saved_while_the_page_shows_is_at_its_top_within_a_second_and_a_half() {
        let _one = super::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut panels = Panels::new(std::sync::Arc::new(crate::screenshot::Still), 2.0, false);
        // A picture folder of its own (an added one, as the settings name them): the test's shared Pictures\VRChat is other tests' (the devices'
        // pictures count what is in it).
        let vrchat = std::env::temp_dir().join(format!("orbiters-b1213-media-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&vrchat);
        std::fs::create_dir_all(&vrchat).unwrap();
        let snap = crate::screenshot::idle_snapshot(&orbiters_core::settings::Settings { picture_folders: vec![vrchat.clone()], ..Default::default() }, &[]);
        panels.open = Some(Around::QuickMenu);
        panels.facts.sheet = Some(Sheet::Pictures);
        // The page opens and lists what is there.
        let began = Instant::now();
        while panels.recents.seen.is_none() || panels.recents.rx.is_some() {
            panels.follow(&snap, 0);
            assert!(began.elapsed() < Duration::from_secs(20), "the first list never came");
            std::thread::sleep(Duration::from_millis(10));
        }
        // Whatever the first scan's own news, settled.
        std::thread::sleep(Duration::from_millis(600));
        for _ in 0..50 {
            panels.follow(&snap, 0);
            std::thread::sleep(Duration::from_millis(10));
        }
        let month = vrchat.join("2099-01");
        std::fs::create_dir_all(&month).unwrap();
        let path = month.join("VRChat_2099-01-01_12-00-00.000_96x64.png");
        let saved = Instant::now();
        image::RgbaImage::from_fn(96, 64, |x, y| image::Rgba([7, x as u8, y as u8, 255])).save(&path).unwrap();
        loop {
            panels.follow(&snap, 0);
            if panels.facts.recent.first().is_some_and(|r| r.dir == path) {
                break;
            }
            assert!(saved.elapsed() < Duration::from_millis(1500), "not at the top after {:?}: {:?}", saved.elapsed(), panels.facts.recent.iter().take(3).map(|r| &r.dir).collect::<Vec<_>>());
            std::thread::sleep(Duration::from_millis(10));
        }
        eprintln!("at the top after {:?}", saved.elapsed());
        let _ = std::fs::remove_file(&path);
        // Nothing of it left running for the tests after it (some count the process's handles).
        let began = Instant::now();
        while crate::worlds::picture_scan_running() || panels.recents.rx.is_some() {
            panels.follow(&snap, 0);
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(&vrchat);
    }

    /// The library said a capture ended: the list is read again at once, not five seconds after the last time.
    #[test]
    fn news_of_the_library_is_listed_again_within_a_second() {
        fn two(_: &std::path::Path, _: &[PathBuf]) -> Vec<LoadedRecent> {
            vec![video("a.mp4", "A", 2), video("b.mp4", "B", 1)]
        }
        let mut recents = Recents { lister: Some(two), ..Default::default() };
        let wait = |recents: &mut Recents, version: (u64, u64)| {
            let began = Instant::now();
            while !recents.follow(version, PathBuf::new(), Vec::new(), None) {
                assert!(began.elapsed() < Duration::from_secs(1), "version {version:?} was not listed within a second");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut recents, (0, 0));
        wait(&mut recents, (1, 0));
        wait(&mut recents, (1, 1));
    }

    /// The system's notices are acted on once they have gone quiet, only while the gallery shows (a notice out of it waits for it), and where the
    /// system gives none the folders are looked at every few seconds while it shows.
    #[test]
    fn media_news_waits_for_quiet_and_for_the_gallery() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let mut news = MediaNews::default();
        assert!(!news.due(Some(0), true, ms(0)), "nothing told");
        assert!(!news.due(Some(1), true, ms(10)), "told, not quiet yet");
        assert!(!news.due(Some(2), true, ms(200)), "told again: the quiet starts again");
        assert!(news.due(Some(2), true, ms(460)), "quiet");
        news.looked();
        assert!(!news.due(Some(2), true, ms(900)));
        assert!(!news.due(Some(3), false, ms(1000)), "out of the gallery");
        assert!(!news.due(Some(3), false, ms(5000)), "still out of it");
        assert!(news.due(Some(3), true, ms(5010)), "it waited for the gallery");
        news.looked();
        assert!(!news.due(Some(3), false, ms(10000)));
        assert_eq!(news.due(Some(3), true, ms(10001)), cfg!(target_os = "macos"));
        let mut polled = MediaNews::default();
        assert!(!polled.due(None, false, ms(0)), "no look out of the gallery");
        assert!(polled.due(None, true, ms(0)), "a look as the gallery shows");
        polled.looked();
        let period = if cfg!(target_os = "macos") { 1000 } else { 4000 };
        assert!(!polled.due(None, true, ms(period - 1)));
        assert!(polled.due(None, true, ms(period)), "when the next look is due");
    }

    /// A video is a tile of its own, never one place's photos with pictures of the same name; it plays in the window and goes with no invite.
    #[test]
    fn a_video_is_its_own_tile_and_never_a_picture_to_send() {
        use panels::{GalleryFilter, RecentKind};
        let mut picture = video("shot.png", "Lounge", 10);
        picture.video = None;
        let mut recents = Recents { loaded: vec![video("clip.mp4", "Lounge", 12), video("clip2.mp4", "Lounge", 11), picture], seen: Some((0, 0)), ..Default::default() };
        recents.arrange(GalleryFilter::All, Default::default(), None);
        assert_eq!(recents.shown.iter().map(|r| (r.dir.clone(), r.count)).collect::<Vec<_>>(), [(PathBuf::from("clip.mp4"), 1), (PathBuf::from("clip2.mp4"), 1), (PathBuf::from("shot.png"), 1)]);
        assert_eq!(recents.loaded[0].kind(), RecentKind::Video);
        assert!(recents.arrange(GalleryFilter::Captures, Default::default(), None) || recents.shown.is_empty());
        assert!(recents.shown.is_empty(), "videos are not 3D pictures");
    }

    /// Astra 1214 SOC-07: another picture folder chosen, nothing in either changed: the list is read again for the new folders
    /// at once (the version alone did not change), and a listing of the old ones still on its way is not taken.
    #[test]
    fn other_folders_are_listed_at_once_and_the_old_listing_is_dropped() {
        fn by_folder(_: &std::path::Path, folders: &[PathBuf]) -> Vec<LoadedRecent> {
            let name = folders.first().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            if name == "slow" {
                std::thread::sleep(Duration::from_millis(300));
            }
            vec![video(&format!("{name}.mp4"), &name, 1)]
        }
        let mut recents = Recents { lister: Some(by_folder), ..Default::default() };
        let keys = |r: &Recents| r.loaded.iter().map(|l| l.key.clone()).collect::<Vec<_>>();
        let until = |recents: &mut Recents, folder: &str| {
            let began = Instant::now();
            while !recents.follow((0, 0), PathBuf::new(), vec![PathBuf::from(folder)], None) {
                assert!(began.elapsed() < Duration::from_secs(5), "{folder} was not listed");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until(&mut recents, "first");
        assert_eq!(keys(&recents), [PathBuf::from("first.mp4")]);
        until(&mut recents, "second");
        assert_eq!(keys(&recents), [PathBuf::from("second.mp4")], "the new folder's, with the same version");
        // A slow listing of a folder left at once for another: only the last one's list is taken.
        recents.follow((0, 0), PathBuf::new(), vec![PathBuf::from("slow")], None);
        until(&mut recents, "third");
        std::thread::sleep(Duration::from_millis(500));
        recents.follow((0, 0), PathBuf::new(), vec![PathBuf::from("third")], None);
        assert_eq!(keys(&recents), [PathBuf::from("third.mp4")]);
    }
}

/// The Windows GPU sheet, software fallback and page worker must paint the same controls their hit tests use.
fn draw_menu_sheet(p: &egui::Painter, view: &View<'_>, facts: &panels::Facts, retro: bool, hide_keyboard: bool, field_focused: bool) {
    if panels::states_sheet::on_states(view.menu) {
        panels::states_sheet::draw(p, view.menu, facts.states_locomotion.as_ref(), facts.keep_pose, facts.deleting_state.as_deref(), view.hover, view.pressed);
        return;
    }
    if retro {
        menu_retro::draw_for(p, egui::Pos2::ZERO, view, hide_keyboard);
    } else {
        panels::menu_page_for(p, view, hide_keyboard, field_focused);
    }
    panels::history_sheet::draw_on_menu(p, view.menu, hide_keyboard, &facts.history.rows, facts.history.copied, facts.video_cacher, view.hover, view.pressed);
}
