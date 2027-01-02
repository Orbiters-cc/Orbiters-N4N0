//! The translation screen (batch 1205, reworked in batch 1206), where translations show while Translation's "Where" is "In your hand": a
//! screen the person holds, as VRChat's camera is held. Enzo (1205): "I want it to be like a screen that I'm holding. Almost like the
//! vrchat camera and UI. You can reuse the common elements especially for how grabbing and moving it works."
//!
//! Batch 1206, Enzo after trying it in his headset: "the handed translation screen is horrendous to use": the translation did not align
//! with its text, moving the head made it disappear, and it needed "a bit of a frame around the handed screen and make it more noticeable
//! that we can grab it". So:
//!
//! - **A pane of glass.** Held still on text a moment, what is behind it is read with both eyes ([`super::translate_flat`],
//!   [`super::translate_glass`]) and the translated picture is shown *where the text is*, behind the screen, seen through the screen's
//!   frame: it stays on its lines from either eye and however the head moves. Moving the head never clears it nor reads again.
//! - **Moved by a hand, it blurs.** While a hand carries the screen (or the sticks walk the player along), what it showed is shown blurred
//!   on the screen; let go and still, it reads again where it is. A press of the trigger on the screen reads again where it stands.
//!   **Hold** keeps the picture sharp on the screen whatever moves.
//! - **A frame** (Enzo's request overrides the rule "nothing floating has a frame" for this object): a slim dark bezel round the glass, a
//!   handle tab on its top, grips on its sides. It lights when a hand comes near or a laser is on it, and the first times it opens its
//!   handle says how to take it. A grip pulled with the hand at the frame takes it, as does a grip pulled with the laser on it.
//!
//! **How it is held and moved: the standalone menu's own code** ([`super::orbit::standalone::Standalone`]): it goes with the controller
//! facing the eyes, the other hand's grip takes it over, it stays where it is let go, and opens there again (from the head as it is then).
//! That hand's grip, and the trigger of a hand whose laser is on it, are taken from VRChat by the panels' rules ([`super::orbit::block`]),
//! with the same watch should the loop stop with them taken.
//!
//! **Its strip**, under it and part of it: close (Translation off), what it says now, the language translated into, and Hold.

use super::actions::Actions;
use super::floating::laser::{Laser, Lasers};
use super::floating::space::{self, Quad};
use super::orbit::block::{Block, HandNow, Stuck};
use super::orbit::standalone::Standalone;
use super::translate::Flat;
use super::translate_glass as glass;
use super::{Canvas, Presenter};
use crate::state::TranslateStatus;
use egui::{pos2, vec2, Align2, Color32, Rect};
use orbiters_openvr::{self as vr, overlay_flag, ControllerRole, Matrix34};
use orbiters_translate::pane::Pane;
use orbiters_ui::theme::{self, weight, Txt};
use std::time::{Duration, Instant};

/// Its size in the room (a camera's screen held at arm's length, 16:10), and its picture's.
pub const SCREEN_M: [f32; 2] = [0.288, 0.18];
pub const SCREEN_PX: [u32; 2] = [960, 600];
/// The glass's tint: enough to see the glass inside its frame, little enough to read through (taken back out of what is read).
pub const SCREEN_TINT: f32 = 0.08;
/// Where it first opens: before the eyes and below them, nearer than the standalone menu (held as a camera's screen is).
pub const OPEN_DISTANCE_M: f32 = 0.55;
pub const OPEN_BELOW_M: f32 = 0.12;
/// Its strip, under it with a small gap, as wide as it.
pub const STRIP_M: [f32; 2] = [SCREEN_M[0], 0.04];
pub const STRIP_PX: [u32; 2] = [864, 120];
const STRIP_GAP_M: f32 = 0.014;
/// The same, for the screenshots' layout.
pub const STRIP_GAP_SHOWN_M: f32 = STRIP_GAP_M;
/// Its frame: a bezel this wide round the glass, and a handle tab standing this far above the bezel's top.
pub const BEZEL_M: f32 = 0.010;
pub const HANDLE_ABOVE_M: f32 = 0.012;
/// The frame's outer edge round the glass (the handle left out): what the picture is seen through.
pub const OUTER_M: [f32; 2] = [SCREEN_M[0] + 2.0 * BEZEL_M, SCREEN_M[1] + 2.0 * BEZEL_M];
/// The frame's overlay, the handle included, and its picture.
pub const FRAME_M: [f32; 2] = [OUTER_M[0], OUTER_M[1] + HANDLE_ABOVE_M];
pub const FRAME_PX: [u32; 2] = [800, 551];
/// A hand this near the frame lights it, and this near takes it with its grip.
pub const NEAR_M: f32 = 0.13;
pub const GRAB_NEAR_M: f32 = 0.08;
/// The read picture shows only while the screen is where it was read (standing space): a hand's tremor, no more.
pub const READ_HERE_M: f32 = 0.015;
pub const READ_HERE_DEG: f32 = 2.0;
/// The sticks walking the player this far or turning this much since a picture was read: the world behind it moved, it is read again.
pub const WALKED_M: f32 = 0.15;
pub const WALK_TURNED_DEG: f32 = 6.0;
/// Glass this long before it is read: the compositor's picture behind it no longer has the last picture on it.
pub const AIMED_FOR: Duration = Duration::from_millis(150);
/// The frame's handle says how to take it the first so many times the screen opens (until it is first taken).
pub const HINT_OPENINGS: u32 = 3;
/// Over VRChat's world and the translations in the room, under the menus (orbit's 15) and the lasers.
const SORT_ORDER: u32 = 8;
/// How round its corners are, as a share of its picture's width.
pub const CORNER: f32 = 0.035;

/// The strip's parts, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripButton {
    Close,
    Language,
    Hold,
}

/// The strip's parts in its picture's pixels.
pub fn strip_rects() -> [(StripButton, Rect); 3] {
    let (w, h) = (STRIP_PX[0] as f32, STRIP_PX[1] as f32);
    [
        (StripButton::Close, Rect::from_min_size(pos2(0.0, 0.0), vec2(h, h))),
        (StripButton::Language, Rect::from_min_max(pos2(w - h - 236.0, 14.0), pos2(w - h - 12.0, h - 14.0))),
        (StripButton::Hold, Rect::from_min_size(pos2(w - h, 0.0), vec2(h, h))),
    ]
}

/// What is at `uv` (0 to 1 from the strip's top left).
pub fn strip_button_at(uv: [f32; 2]) -> Option<StripButton> {
    let p = pos2(uv[0] * STRIP_PX[0] as f32, uv[1] * STRIP_PX[1] as f32);
    strip_rects().into_iter().find(|(_, r)| r.contains(p)).map(|(b, _)| b)
}

/// Where the strip lies for the screen at `screen`: under its frame.
pub fn strip_frame(screen: &Matrix34) -> Matrix34 {
    space::offset(screen, [0.0, -(SCREEN_M[1] / 2.0 + STRIP_GAP_M + STRIP_M[1] / 2.0), 0.0])
}

/// Where the frame's overlay lies for the screen at `screen`: round it, its handle above, a hair towards the eyes.
pub fn frame_frame(screen: &Matrix34) -> Matrix34 {
    space::offset(screen, [0.0, HANDLE_ABOVE_M / 2.0, 0.0005])
}

/// Whether the screen at `now` is where its picture was read (`then`, both standing space): only a hand's tremor apart. The head moving
/// changes nothing of it (batch 1206).
pub fn read_here(then: &orbiters_translate::geometry::M34, now: &orbiters_translate::geometry::M34) -> bool {
    use orbiters_translate::geometry::{axis, dot, norm, origin, sub};
    let moved = norm(sub(origin(then), origin(now)));
    let turned = dot(axis(then, 2), axis(now, 2)).clamp(-1.0, 1.0).acos().to_degrees();
    moved <= READ_HERE_M && turned <= READ_HERE_DEG
}

/// What it shows: glass since when (read once it has been long enough), a picture read through it (which look), or what it showed,
/// blurred, while a hand carries it or the sticks walk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Showing {
    Glass(Instant),
    Picture(u64),
    Moving,
}

/// What happens to what it shows this turn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Events {
    /// A hand carries it, or the sticks walk the player far enough since its picture was read.
    pub moving: bool,
    /// Hold is on.
    pub hold: bool,
    /// Its trigger pressed on the glass: read again here.
    pub reread: bool,
    /// The newest picture read through it, while it is where that was read: its look.
    pub fresh: Option<u64>,
}

/// What it shows next ([`Showing`]), and the looks put away for good. Head moves are no event: what shows stays.
pub fn next(showing: Showing, e: Events, now: Instant) -> (Showing, Option<u64>) {
    match showing {
        Showing::Picture(_) if e.moving && e.hold => (showing, None),
        Showing::Picture(look) if e.moving => (Showing::Moving, Some(look)),
        Showing::Picture(look) if e.reread => (Showing::Glass(now), Some(look)),
        Showing::Picture(look) => (Showing::Picture(e.fresh.filter(|f| *f > look).unwrap_or(look)), None),
        Showing::Moving if e.moving => (Showing::Moving, None),
        Showing::Moving => (Showing::Glass(now), None),
        Showing::Glass(_) if e.moving => (Showing::Glass(now), None),
        Showing::Glass(since) => match e.fresh {
            Some(look) => (Showing::Picture(look), None),
            None => (Showing::Glass(since), None),
        },
    }
}

/// What a turn hands the screen.
pub(super) struct ScreenCx<'a, 'o> {
    pub overlay: &'a vr::Overlay<'o>,
    pub steamvr: &'a vr::Client,
    pub presenter: &'a mut Presenter,
    pub actions: &'a mut Actions,
    pub input_read: bool,
    pub poses: &'a [vr::Pose],
    /// Translation looks through it now, and nothing of ours or VRChat's covers the view: it shows.
    pub open: bool,
    /// What the sticks walked and turned the player in all (metres, radians: [`orbiters_translate::motion::Locomotion::total`]).
    pub walked: [f32; 2],
    /// The last picture read through it.
    pub flat: Option<&'a Flat>,
    pub status: &'a TranslateStatus,
    /// The language translated into, a website tag.
    pub target: &'a str,
    /// The person's room (`overlay::room`): it stands in it.
    pub room: super::room::Room,
    /// Reduce motion is on.
    pub still: bool,
}

/// What a turn of the screen did.
#[derive(Clone, Debug, Default)]
pub(super) struct ScreenTurn {
    /// Where it is (standing space), while it shows.
    pub pane: Option<Pane>,
    /// It is glass, still and has been long enough: what is behind it may be read.
    pub ready: bool,
    /// The translations on its picture, while one shows.
    pub shown: Option<u32>,
    /// Settings to change: Translation off (close), another language.
    pub patch: Option<serde_json::Value>,
    pub clicked: bool,
}

/// Its overlays while it shows.
struct Overlays {
    screen: vr::OverlayHandle,
    strip: vr::OverlayHandle,
    frame: vr::OverlayHandle,
    /// The picture where its text is ([`Glass`]).
    picture: vr::OverlayHandle,
    lasers: Option<Lasers>,
    /// Next time to retry creating lasers after a slot-limit/overlay failure (avoids 90 Hz spam).
    lasers_retry_at: Option<Instant>,
    /// Warned once during this screen session about laser overlay creation failure.
    lasers_warned: bool,
    canvas: Canvas,
    frame_canvas: Canvas,
    /// What the screen's picture, the strip, the frame and the picture behind show now.
    drawn: Option<Drawn>,
    strip_drawn: Option<(String, String, bool, Option<StripButton>, orbiters_i18n::Language)>,
    frame_drawn: Option<(bool, bool, orbiters_i18n::Language)>,
    picture_drawn: Option<u64>,
    picture_visible: bool,
    picture_bounds: Option<[f32; 4]>,
    visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drawn {
    Glass,
    Picture(u64),
    Blurred(u64),
}

#[derive(Default)]
pub(super) struct ScreenHost {
    place: Standalone,
    /// When it last had a turn.
    turned: Option<Instant>,
    overlays: Option<Overlays>,
    showing: Option<Showing>,
    /// Pictures of this look or before are put away (it moved): never shown again.
    dropped: u64,
    hold: bool,
    block: Block,
    grip_block: Block,
    stuck: Option<Stuck>,
    trigger_was: [bool; 2],
    grip_was: [bool; 2],
    pointers: [Option<Matrix34>; 2],
    /// What the sticks had walked when the picture shown was read, and when they last walked.
    walked_then: Option<[f32; 2]>,
    walked_last: [f32; 2],
    walked_at: Option<Instant>,
    /// The handle's words this opening ([`HINT_OPENINGS`]), and the openings so far (kept in a file of the app's data).
    hint: bool,
    openings: Option<u32>,
    /// The last picture shown, for its blur while it moves.
    last_picture: Option<(u64, std::sync::Arc<Vec<u8>>, [u32; 2])>,
}

/// The file keeping how many times the screen opened (for its handle's words), in the app's data folder. Never in tests.
fn openings_file() -> Option<std::path::PathBuf> {
    (!cfg!(test)).then(|| orbiters_core::paths::local_data_root().join("translate-screen-openings.txt"))
}

impl ScreenHost {
    pub fn new() -> Self {
        Self { place: Standalone::opening_at(OPEN_DISTANCE_M, OPEN_BELOW_M), ..Default::default() }
    }

    /// One more opening: whether its handle says how to take it.
    fn opened(&mut self) -> bool {
        let file = openings_file();
        let seen = *self.openings.get_or_insert_with(|| file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse().ok()).unwrap_or(0));
        if seen >= HINT_OPENINGS {
            return false;
        }
        self.openings = Some(seen + 1);
        if let Some(f) = file {
            let _ = std::fs::write(f, (seen + 1).to_string());
        }
        true
    }

    /// Taken by a hand for the first time: its handle stops saying how, now and for good.
    fn taken(&mut self) {
        if self.hint {
            self.hint = false;
            self.openings = Some(HINT_OPENINGS);
            if let Some(f) = openings_file() {
                let _ = std::fs::write(f, HINT_OPENINGS.to_string());
            }
        }
    }

    /// A turn: placed, held, pressed, and its pictures.
    pub fn update(&mut self, cx: ScreenCx<'_, '_>) -> ScreenTurn {
        let head = cx.poses.first().filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
        let Some(head) = head.filter(|_| cx.open) else {
            self.close(cx.overlay, cx.presenter, cx.actions);
            return ScreenTurn::default();
        };
        let now = Instant::now();
        let mut turn = ScreenTurn::default();
        if !self.place.is_open() {
            self.place.ask(super::orbit::standalone::Ask::Open, &head);
            self.showing = Some(Showing::Glass(now));
            self.hold = false;
            self.hint = self.opened();
        }
        if self.overlays.is_none() {
            self.overlays = make(cx.overlay);
            if self.overlays.is_none() {
                self.close(cx.overlay, cx.presenter, cx.actions);
                return ScreenTurn::default();
            }
        }
        let room = cx.room.standing(0.0);
        if let Some(room) = room.as_ref() {
            self.place.in_room(room);
        }
        let dt = self.turned.replace(now).map_or(0.0, |was| now.saturating_duration_since(was).as_secs_f32());
        self.place.follow_in(&head, Some(dt).filter(|_| !cx.still));
        let on = super::room::On::of(&cx.room, cx.room.head(cx.steamvr, 0.0));

        // Who points at it, comes near it, presses its strip or its glass, takes it.
        let devices = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|r| cx.steamvr.controller_index(r).filter(|&d| cx.poses.get(d as usize).is_some_and(|p| p.pose_is_valid)));
        let hands: [Option<Matrix34>; 2] = std::array::from_fn(|i| devices[i].map(|d| cx.poses[d as usize].device_to_absolute));
        if cx.input_read {
            self.pointers = cx.actions.lasers(cx.steamvr, 0.0);
        }
        let frame = self.place.frame().unwrap_or(head);
        // The glass, the strip, the frame (its handle too).
        let quads = [
            Quad { transform: frame, width: SCREEN_M[0], height: SCREEN_M[1] },
            Quad { transform: strip_frame(&frame), width: STRIP_M[0], height: STRIP_M[1] },
            Quad { transform: frame_frame(&frame), width: FRAME_M[0], height: FRAME_M[1] },
        ];
        let held = self.place.held();
        let hits: [Option<(usize, space::Hit)>; 2] = std::array::from_fn(|i| {
            if held == Some(i) {
                return None;
            }
            let (o, d) = space::ray(&self.pointers[i]?);
            // The glass first, then the strip, then the frame round them (a hair nearer the eyes, it would take the glass's presses).
            quads.iter().enumerate().find_map(|(k, q)| q.hit(o, d, if k == 2 { 0.004 } else { 0.0 }).map(|h| (k, h)))
                .filter(|(_, h)| super::actions::hit_in_view(cx.steamvr, &head, h.point))
        });
        // A hand at the frame (its grip's pose): near enough to light it, nearer to take it.
        let gap: [Option<f32>; 2] = std::array::from_fn(|i| hands[i].map(|h| quads[2].nearest(space::position(&h)).1));
        let near_grab: [bool; 2] = std::array::from_fn(|i| held != Some(i) && gap[i].is_some_and(|g| g <= GRAB_NEAR_M));
        let lit = held.is_some() || hits.iter().any(Option::is_some) || gap.iter().any(|g| g.is_some_and(|g| g <= NEAR_M));
        let triggers = cx.actions.orbit_triggers(cx.steamvr, cx.actions.blocked_active());
        let blocked_before = self.block.blocked();
        let blocked = self.block.step(std::array::from_fn(|i| HandNow { on_panel: hits[i].is_some(), trigger: triggers[i] }), true);
        let grips = if cx.input_read { cx.actions.orbit_grips(cx.steamvr, self.grip_block.blocked()) } else { self.grip_was };
        let grip_before = self.grip_block.blocked();
        let grip_taken = self.grip_block.step(std::array::from_fn(|i| HandNow { on_panel: hits[i].is_some() || held == Some(i) || near_grab[i], trigger: grips[i] }), true);
        cx.actions.set_screen_block(blocked, grip_taken);
        let took: [bool; 2] = std::array::from_fn(|i| grips[i] && !self.grip_was[i] && grip_before[i] && (hits[i].is_some() || near_grab[i]));
        if let Some(grabbed) = self.place.grip(took, grips, hands, &head) {
            super::vr_log::line(&format!("translation screen: {grabbed:?}")); // i18n: not shown (a log's line)
            if matches!(grabbed, super::orbit::standalone::Grabbed::Taken(_)) {
                self.taken();
            }
        }
        self.place.carry(hands, &head);
        self.grip_was = grips;
        let taking = blocked != [false; 2] || grip_taken != [false; 2];
        if taking || self.stuck.is_some() {
            self.stuck.get_or_insert_with(Stuck::start).beat(taking);
        }
        // A press of the strip or the glass: on the trigger going down, the trigger already taken from VRChat (it never sees half of it).
        let mut hover = None;
        let mut reread = false;
        for i in 0..2 {
            let on_strip = hits[i].filter(|(k, _)| *k == 1).and_then(|(_, h)| strip_button_at(h.uv));
            hover = hover.or(on_strip);
            if triggers[i] && !self.trigger_was[i] && blocked_before[i] {
                match on_strip {
                    Some(StripButton::Close) => turn.patch = Some(serde_json::json!({ "translate": { "enabled": false } })),
                    Some(StripButton::Language) => turn.patch = Some(serde_json::json!({ "translate": { "target": crate::translate_words::target_after(cx.target, true) } })),
                    Some(StripButton::Hold) => self.hold = !self.hold,
                    None => reread |= hits[i].is_some_and(|(k, _)| k == 0),
                }
                turn.clicked |= on_strip.is_some() || reread;
            }
        }
        self.trigger_was = triggers;
        let frame = self.place.frame().unwrap_or(frame);

        // The sticks walking the player: the world behind it moves.
        if cx.walked != self.walked_last {
            self.walked_last = cx.walked;
            self.walked_at = Some(now);
        }
        let walking = self.walked_at.is_some_and(|t| now.duration_since(t) < Duration::from_millis(300));
        let walked_far = self.walked_then.is_some_and(|then| (cx.walked[0] - then[0]).abs() > WALKED_M || (cx.walked[1] - then[1]).abs().to_degrees() > WALK_TURNED_DEG);
        let carried = self.place.held().is_some();

        // What it shows ([`next`]).
        let fresh = cx.flat.filter(|f| f.look > self.dropped && f.pane.is_some_and(|p| read_here(&p.pose, &frame.m)));
        let was = self.showing.unwrap_or(Showing::Glass(now));
        let moving = carried || (walking && (walked_far || !matches!(was, Showing::Picture(_))));
        let (showing, dropped) = next(was, Events { moving, hold: self.hold, reread, fresh: fresh.map(|f| f.look) }, now);
        if let Some(look) = dropped {
            self.dropped = self.dropped.max(look);
            self.hold = false;
        }
        if moving {
            // A read on its way while it moves was of where it was: put away too.
            self.dropped = self.dropped.max(cx.flat.map_or(0, |f| f.look));
        }
        if matches!(showing, Showing::Picture(_)) && !matches!(was, Showing::Picture(_)) {
            self.walked_then = Some(cx.walked);
        }
        self.showing = Some(showing);
        let picture = match showing {
            Showing::Picture(look) => cx.flat.filter(|f| f.look == look),
            _ => None,
        };
        if let Some(f) = picture {
            if self.last_picture.as_ref().is_none_or(|(no, _, _)| *no != f.no) {
                self.last_picture = Some((f.no, f.rgba.clone(), f.size));
            }
        }
        turn.pane = Some(Pane { pose: frame.m, size: SCREEN_M });
        turn.ready = matches!(showing, Showing::Glass(since) if now.duration_since(since) >= AIMED_FOR) && !moving;
        turn.shown = picture.map(|f| f.labels as u32);
        let words = crate::translate_words::screen_words(cx.status, turn.shown, self.hold, matches!(showing, Showing::Moving));
        let language = crate::translate_words::target_name(cx.target).to_string();
        let hold = self.hold;
        let hint = self.hint;
        // Both eyes now, for the part of the picture seen through the frame.
        let eyes = [vr::compositor::Eye::Left, vr::compositor::Eye::Right].map(|e| space::position(&space::compose(&head, &cx.steamvr.eye_to_head(e))));
        let last_picture = self.last_picture.clone();
        let Some(o) = self.overlays.as_mut() else { return turn };
        for (handle, at) in [(o.screen, frame), (o.strip, strip_frame(&frame)), (o.frame, frame_frame(&frame))] {
            let _ = on.tell(cx.overlay, handle, &on.told(&at));
        }
        // The picture where its text is, while it shows there: only what both eyes see through the frame.
        let behind = picture.and_then(|f| Some((f, f.glass?))).filter(|(f, _)| !hold || f.pane.is_some_and(|p| read_here(&p.pose, &frame.m)));
        let bounds = behind.and_then(|(_, g)| glass::seen_through(&g, &frame.m, OUTER_M, eyes));
        // The screen's own face: glass, the picture on it (no depth known, or held), or the picture blurred while it moves.
        let face = match (showing, picture) {
            (Showing::Picture(_), Some(f)) if behind.is_none() => Drawn::Picture(f.no),
            (Showing::Moving, _) => last_picture.as_ref().map_or(Drawn::Glass, |(no, _, _)| Drawn::Blurred(*no)),
            _ => Drawn::Glass,
        };
        if o.drawn != Some(face) {
            match face {
                Drawn::Picture(_) => {
                    if let Some(f) = picture {
                        let mut rgba = f.rgba.as_ref().clone();
                        round_corners(&mut rgba, f.size, (f.size[0] as f32 * CORNER).round() as u32, 255);
                        cx.presenter.show(cx.overlay, o.screen, &rgba, f.size[0], f.size[1]);
                    }
                }
                Drawn::Blurred(_) => {
                    if let Some((_, rgba, size)) = &last_picture {
                        let (mut soft, small) = glass::blurred(rgba, *size);
                        round_corners(&mut soft, small, 1, 255);
                        cx.presenter.show(cx.overlay, o.screen, &soft, small[0], small[1]);
                    }
                }
                Drawn::Glass => {
                    let (w, h) = (SCREEN_PX[0] / 4, SCREEN_PX[1] / 4);
                    cx.presenter.show(cx.overlay, o.screen, &glass(w, h), w, h);
                }
            }
            o.drawn = Some(face);
        }
        match (behind, bounds) {
            (Some((f, g)), Some(b)) => {
                if o.picture_drawn != Some(f.no) {
                    cx.presenter.show(cx.overlay, o.picture, &f.rgba, f.size[0], f.size[1]);
                    o.picture_drawn = Some(f.no);
                }
                if o.picture_bounds != Some(b) {
                    let _ = cx.overlay.set_texture_bounds(o.picture, b[0], b[1], b[2], b[3]);
                    o.picture_bounds = Some(b);
                }
                let (pose, width) = glass::placed(&g, b);
                let _ = cx.overlay.set_width_in_meters(o.picture, width);
                let _ = on.tell(cx.overlay, o.picture, &on.told(&Matrix34 { m: pose }));
                if !o.picture_visible {
                    let _ = cx.overlay.show(o.picture);
                    o.picture_visible = true;
                }
            }
            _ if o.picture_visible => {
                let _ = cx.overlay.hide(o.picture);
                o.picture_visible = false;
            }
            _ => {}
        }
        // The frame: lit when a hand is near or a laser on it; its handle's words the first times.
        let frame_now = (lit, hint, orbiters_i18n::language());
        if o.frame_drawn != Some(frame_now) {
            let first = o.frame_drawn.is_none();
            for _ in 0..if first { 2 } else { 1 } {
                o.frame_canvas.paint(0.0, |p| paint_frame(p, lit, hint));
            }
            cx.presenter.show(cx.overlay, o.frame, o.frame_canvas.pixels(), FRAME_PX[0], FRAME_PX[1]);
            o.frame_drawn = Some(frame_now);
        }
        let strip_now = (words.0.clone(), language.clone(), hold, hover, orbiters_i18n::language());
        if o.strip_drawn.as_ref() != Some(&strip_now) {
            let first = o.strip_drawn.is_none();
            for _ in 0..if first { 2 } else { 1 } {
                o.canvas.paint(0.0, |p| paint_strip(p, &words.0, words.1, &language, hold, hover));
            }
            cx.presenter.show(cx.overlay, o.strip, o.canvas.pixels(), STRIP_PX[0], STRIP_PX[1]);
            o.strip_drawn = Some(strip_now);
        }
        if !o.visible {
            for h in [o.screen, o.strip, o.frame] {
                if cx.overlay.show(h).is_err() {
                    self.close(cx.overlay, cx.presenter, cx.actions);
                    return ScreenTurn::default();
                }
            }
            o.visible = true;
        }
        // The lasers on it: created lazily only when a hand actually points at the screen (saves 4 precious SteamVR
        // overlay slots while idle) and with bounded backoff so a temporary slot limit never spams at 90 Hz.
        if o.lasers.is_none() && hits.iter().any(Option::is_some) && o.lasers_retry_at.is_none_or(|at| now >= at) {
            match Lasers::new(cx.overlay, &format!("{}.translate.screen", super::KEY)) {
                Ok(lasers) => {
                    o.lasers = Some(lasers);
                    o.lasers_retry_at = None;
                    o.lasers_warned = false;
                }
                Err(e) => {
                    o.lasers_retry_at = Some(now + Duration::from_secs(5));
                    if !o.lasers_warned {
                        o.lasers_warned = true;
                        let is_limit = orbiters_core::app_log::fault_of(&e)
                            .and_then(|f| f.code)
                            == Some(i64::from(super::slots::LIMIT_EXCEEDED));
                        if is_limit {
                            log_info!("translation screen's lasers: {e}", e = e); // i18n: not shown (diagnostics)
                        } else {
                            log_warn!("translation screen's lasers: {e}", e = e); // i18n: not shown (diagnostics)
                        }
                    }
                }
            }
        }
        if let Some(lasers) = o.lasers.as_mut() {
            for hand in 0..2 {
                let laser = hits[hand].zip(self.pointers[hand]).zip(devices[hand]).map(|(((k, hit), tip), device)| Laser {
                    finger: None,
                    device,
                    grip: cx.poses[device as usize].device_to_absolute,
                    tip,
                    eyes: space::position(&head),
                    end: hit.point,
                    surface: quads[k].transform,
                    pressed: triggers[hand],
                });
                lasers.update(cx.overlay, cx.presenter, hand, laser);
            }
        }
        turn
    }

    /// Put away (Translation off, another "Where", a menu up): its overlays go back to SteamVR, nothing of the controllers stays taken.
    /// Where a hand left it is kept for its next opening.
    pub fn close(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, actions: &mut Actions) {
        if let Some(o) = self.overlays.take() {
            for h in [o.screen, o.strip, o.frame, o.picture] {
                let _ = overlay.hide(h);
                let _ = overlay.destroy(h);
                presenter.forget(h);
            }
            if let Some(l) = o.lasers {
                l.destroy_with(overlay, presenter);
            }
        }
        if self.place.is_open() {
            self.place.close();
        }
        self.showing = None;
        self.walked_then = None;
        self.block.release();
        self.grip_block.release();
        actions.set_screen_block([false; 2], [false; 2]);
        if let Some(stuck) = &self.stuck {
            stuck.beat(false);
        }
        self.trigger_was = [false; 2];
        self.grip_was = [false; 2];
    }

    /// At teardown.
    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        if let Some(o) = self.overlays.take() {
            for h in [o.screen, o.strip, o.frame, o.picture] {
                let _ = overlay.destroy(h);
            }
            if let Some(l) = o.lasers {
                l.destroy(overlay);
            }
        }
    }
}

/// Its four overlays, made when it opens (SteamVR's slots are shared by every overlay app: given back when it closes).
fn make(overlay: &vr::Overlay) -> Option<Overlays> {
    let names = [
        ("screen", "Orbiters translation screen"),            // i18n: not shown (a name for SteamVR)
        ("screen-strip", "Orbiters translation screen's strip"), // i18n: not shown (a name for SteamVR)
        ("screen-frame", "Orbiters translation screen's frame"), // i18n: not shown (a name for SteamVR)
        ("screen-picture", "Orbiters translation screen's picture"), // i18n: not shown (a name for SteamVR)
    ];
    let mut made = Vec::new();
    for (key, name) in names {
        match super::slots::create(overlay, &format!("{}.translate.{key}", super::KEY), name) {
            Ok(h) => made.push(h),
            Err(_) => {
                for h in made {
                    let _ = overlay.destroy(h);
                }
                return None;
            }
        }
    }
    let [screen, strip, frame, picture] = [made[0], made[1], made[2], made[3]];
    // The screen's pictures have straight alpha (as the translations'); the strip's and the frame's are painted premultiplied.
    let _ = overlay.set_flag(screen, overlay_flag::IS_PREMULTIPLIED, false);
    let _ = overlay.set_flag(picture, overlay_flag::IS_PREMULTIPLIED, false);
    let _ = overlay.set_flag(strip, overlay_flag::IS_PREMULTIPLIED, true);
    let _ = overlay.set_flag(frame, overlay_flag::IS_PREMULTIPLIED, true);
    let _ = overlay.set_width_in_meters(screen, SCREEN_M[0]);
    let _ = overlay.set_width_in_meters(strip, STRIP_M[0]);
    let _ = overlay.set_width_in_meters(frame, FRAME_M[0]);
    for h in [screen, strip, frame, picture] {
        let _ = overlay.set_sort_order(h, SORT_ORDER);
    }
    Some(Overlays {
        screen,
        strip,
        frame,
        picture,
        lasers: None,
        lasers_retry_at: None,
        lasers_warned: false,
        canvas: Canvas::new(STRIP_PX[0], STRIP_PX[1]),
        frame_canvas: Canvas::new(FRAME_PX[0], FRAME_PX[1]),
        drawn: None,
        strip_drawn: None,
        frame_drawn: None,
        picture_drawn: None,
        picture_visible: false,
        picture_bounds: None,
        visible: false,
    })
}

/// The frame's parts in its picture's pixels: the bezel's outer edge, the glass inside it, and the handle tab on top (wider while it
/// says how to take it).
pub fn frame_rects(hint_width: Option<f32>) -> (Rect, Rect, Rect) {
    let k = FRAME_PX[0] as f32 / FRAME_M[0];
    let (w, h) = (FRAME_PX[0] as f32, FRAME_PX[1] as f32);
    let outer = Rect::from_min_max(pos2(0.0, HANDLE_ABOVE_M * k), pos2(w, h));
    let glass = outer.shrink(BEZEL_M * k);
    let handle_w = hint_width.map_or(0.075 * k, |t| (t + 96.0).max(0.075 * k)).min(w * 0.8);
    let handle = Rect::from_center_size(pos2(w / 2.0, (HANDLE_ABOVE_M + BEZEL_M * 0.5) * k * 0.5 + 1.0), vec2(handle_w, (HANDLE_ABOVE_M + BEZEL_M * 0.5) * k - 2.0));
    (outer, glass, handle)
}

/// The frame's face: a slim dark bezel round the glass (clear inside), grips on its sides and a handle tab on top with a grip mark; lit
/// (the accent on its edge, the grips brighter) while a hand is near or a laser on it. `hint`: the handle says how to take it.
pub fn paint_frame(p: &egui::Painter, lit: bool, hint: bool) {
    let words = hint.then(|| orbiters_i18n::tr("Grip the frame to move it"));
    let font = theme::font(22.0, weight::SEMIBOLD);
    let text = words.map(|w| p.layout_no_wrap(w.to_string(), font.clone(), theme::fg()));
    let (outer, inner, handle) = frame_rects(text.as_ref().map(|t| t.size().x));
    let k = FRAME_PX[0] as f32 / FRAME_M[0];
    let bezel = BEZEL_M * k;
    let round = CORNER * SCREEN_M[0] * k;
    let body = theme::alpha(theme::ink_950(), 0.94);
    // The bezel: a ring (its middle line stroked as wide as it), its glass left clear.
    let mid = outer.shrink(bezel / 2.0);
    p.rect_stroke(mid, round + bezel / 2.0, egui::Stroke::new(bezel, body), egui::StrokeKind::Middle);
    // A fine edge outside and a fine light line inside, as a device's glass is set in its frame.
    let edge = if lit { theme::accent() } else { theme::white(0.14) };
    p.rect_stroke(outer, round + bezel, egui::Stroke::new(if lit { 3.0 } else { 1.5 }, edge), egui::StrokeKind::Inside);
    p.rect_stroke(inner, round, egui::Stroke::new(1.5, theme::white(0.10)), egui::StrokeKind::Outside);
    // Grips on the sides: three short ridges at mid height.
    let ridge = if lit { theme::white(0.55) } else { theme::white(0.22) };
    for x in [outer.left() + bezel / 2.0, outer.right() - bezel / 2.0] {
        for i in -1..=1 {
            let y = outer.center().y + i as f32 * 9.0;
            p.line_segment([pos2(x - 6.0, y), pos2(x + 6.0, y)], egui::Stroke::new(2.5, ridge));
        }
    }
    // The handle tab on top: the grip mark, and the words the first times.
    p.rect_filled(handle, handle.height() / 2.0, body);
    p.rect_stroke(handle, handle.height() / 2.0, egui::Stroke::new(if lit { 2.5 } else { 1.5 }, edge), egui::StrokeKind::Inside);
    let mark_x = if text.is_some() { handle.left() + 40.0 } else { handle.center().x };
    orbiters_ui::widgets::icon(p, pos2(mark_x, handle.center().y), orbiters_ui::icons::HAND_GRABBING, 24.0, if lit { theme::accent() } else { theme::fg_3() });
    if let Some(t) = text {
        let at = pos2(handle.left() + 64.0, handle.center().y - t.size().y / 2.0);
        p.galley(at, t, theme::fg());
    }
}

/// The glass: an even, faint tint with rounded corners, nothing on it (what is behind it is read through it). Straight alpha.
pub fn glass(w: u32, h: u32) -> Vec<u8> {
    let a = (SCREEN_TINT * 255.0).round() as u8;
    let mut rgba = [0, 0, 0, a].repeat((w * h) as usize);
    round_corners(&mut rgba, [w, h], (w as f32 * CORNER).round() as u32, a);
    rgba
}

/// The corners of a straight-alpha picture of `size` made round (radius `r` pixels): outside the round, clear; on its edge, soft. `full`: the
/// alpha inside.
pub fn round_corners(rgba: &mut [u8], size: [u32; 2], r: u32, full: u8) {
    let [w, h] = size;
    if r == 0 || w < 2 * r || h < 2 * r || rgba.len() < (w * h * 4) as usize {
        return;
    }
    let rf = r as f32;
    for cy in 0..r {
        for cx in 0..r {
            // Distance from the round's middle, for the pixel's middle, in the top left corner.
            let (dx, dy) = (rf - (cx as f32 + 0.5), rf - (cy as f32 + 0.5));
            let cover = (rf - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            if cover >= 1.0 {
                continue;
            }
            for (x, y) in [(cx, cy), (w - 1 - cx, cy), (cx, h - 1 - cy), (w - 1 - cx, h - 1 - cy)] {
                let i = ((y * w + x) * 4 + 3) as usize;
                rgba[i] = (rgba[i].min(full) as f32 * cover).round() as u8;
            }
        }
    }
}

/// The strip's face: close, what the screen does now, the language, Hold. Its own band, dark as our menus, its parts lighter under a laser.
pub fn paint_strip(p: &egui::Painter, words: &str, tone: crate::translate_words::OnTone, language: &str, hold: bool, hover: Option<StripButton>) {
    use crate::translate_words::OnTone;
    let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(STRIP_PX[0] as f32, STRIP_PX[1] as f32));
    p.rect_filled(all, all.height() / 2.0, theme::alpha(theme::ink_950(), 0.94));
    let lit = |b: StripButton| hover == Some(b);
    for (button, r) in strip_rects() {
        match button {
            StripButton::Close => {
                let c = r.shrink(14.0);
                p.circle_filled(c.center(), c.width() / 2.0, if lit(button) { theme::white(0.18) } else { theme::white(0.08) });
                orbiters_ui::widgets::icon(p, c.center(), orbiters_ui::icons::X, 40.0, theme::fg());
            }
            StripButton::Language => {
                p.rect_filled(r, r.height() / 2.0, if lit(button) { theme::white(0.18) } else { theme::white(0.08) });
                orbiters_ui::widgets::icon(p, pos2(r.left() + 34.0, r.center().y), orbiters_ui::icons::TRANSLATE, 34.0, theme::fg());
                let text = Txt::new(language, 28.0).weight(weight::SEMIBOLD).color(theme::fg());
                orbiters_ui::widgets::text_truncated(p, pos2(r.left() + 62.0, r.center().y), Align2::LEFT_CENTER, &text, r.width() - 74.0);
            }
            StripButton::Hold => {
                let c = r.shrink(14.0);
                let fill = if hold { theme::accent() } else if lit(button) { theme::white(0.18) } else { theme::white(0.08) };
                p.circle_filled(c.center(), c.width() / 2.0, fill);
                orbiters_ui::widgets::icon(p, c.center(), orbiters_ui::icons::PAUSE, 40.0, if hold { Color32::WHITE } else { theme::fg() });
            }
        }
    }
    // What it does now, between close and the language.
    let colour = match tone {
        OnTone::Problem => theme::WARN,
        OnTone::Busy => theme::fg_3(),
        OnTone::On | OnTone::Off => theme::fg(),
    };
    let from = STRIP_PX[1] as f32 + 8.0;
    let room = strip_rects()[1].1.left() - from - 12.0;
    // On one line where it holds; else on two, a little smaller (never cut short in the middle of what to do).
    let size = crate::mismatch::fitting(p, words, &[30.0, 28.0, 26.0], room);
    let one = p.layout_no_wrap(words.to_string(), theme::font(size, weight::MEDIUM), colour);
    if one.size().x <= room {
        p.galley(pos2(from, all.center().y - one.size().y / 2.0), one, colour);
        return;
    }
    let mut job = egui::text::LayoutJob::simple(words.to_string(), theme::font(25.0, weight::MEDIUM), colour, room);
    job.wrap.max_rows = 2;
    let two = p.layout_job(job);
    p.galley(pos2(from, all.center().y - two.size().y / 2.0), two, colour);
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_translate::geometry::IDENTITY;

    /// The strip's parts are where a laser finds them: close at its left, Hold at its right, the language beside Hold, nothing on the words.
    #[test]
    fn the_strip_s_parts_are_found_where_they_are_drawn() {
        let at = |x: f32| strip_button_at([x / STRIP_PX[0] as f32, 0.5]);
        assert_eq!(at(60.0), Some(StripButton::Close));
        assert_eq!(at(STRIP_PX[0] as f32 - 60.0), Some(StripButton::Hold));
        assert_eq!(at(strip_rects()[1].1.center().x), Some(StripButton::Language));
        assert_eq!(at(300.0), None, "the words say, they are not pressed");
        // No part covers another, and all are inside the strip.
        let rects = strip_rects();
        let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(STRIP_PX[0] as f32, STRIP_PX[1] as f32));
        for (i, (_, a)) in rects.iter().enumerate() {
            assert!(all.contains_rect(*a));
            for (_, b) in &rects[i + 1..] {
                assert!(!a.intersects(*b) || a.intersect(*b).area() == 0.0);
            }
        }
    }

    /// Its layout: the strip right under the screen, as wide, a small gap between, both facing the same way; the screen's shape is its
    /// picture's.
    #[test]
    fn the_strip_lies_under_the_screen_facing_the_same_way() {
        let screen = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.1, 1.3, -0.5]);
        let strip = strip_frame(&screen);
        let (a, b) = (space::position(&screen), space::position(&strip));
        let gap = (a[1] - SCREEN_M[1] / 2.0) - (b[1] + STRIP_M[1] / 2.0);
        assert!((gap - STRIP_GAP_M).abs() < 1e-5, "{gap}");
        assert!(STRIP_GAP_M > BEZEL_M, "the strip is under the frame, not over its bezel");
        assert_eq!((a[0], a[2]), (b[0], b[2]));
        assert_eq!(space::axis(&strip, 2), space::axis(&screen, 2));
        assert!((SCREEN_M[0] / SCREEN_M[1] - SCREEN_PX[0] as f32 / SCREEN_PX[1] as f32).abs() < 1e-3, "the picture is not stretched");
        assert!((STRIP_M[0] / STRIP_M[1] - STRIP_PX[0] as f32 / STRIP_PX[1] as f32).abs() < 0.2);
    }

    /// The picture is the screen's while it is where it was read: a hand's tremor keeps it, a hand moving it does not. The head is no
    /// part of it.
    #[test]
    fn the_picture_is_where_the_screen_was_read() {
        let then = IDENTITY;
        let mut near = IDENTITY;
        near[0][3] = 0.01;
        assert!(read_here(&then, &near), "1 cm: a hand's tremor");
        let mut moved = IDENTITY;
        moved[1][3] = 0.04;
        assert!(!read_here(&then, &moved), "4 cm away");
        let turned = orbiters_translate::geometry::rotation([0.0, 1.0, 0.0], 4f32.to_radians(), [0.0; 3]);
        assert!(!read_here(&then, &turned), "turned 4 degrees");
    }

    /// Batch 1206, Enzo: "When moving the head, it makes the translation disappear (should only disappear, or better become blur, when
    /// grabbing and moving the handed screen)". Turns with no event (the head moving) keep the picture; a hand carrying it blurs it; let go,
    /// it is glass and reads again; the trigger on the glass reads again; Hold keeps it sharp while carried.
    #[test]
    fn only_moving_the_screen_blurs_it_and_the_head_never_clears_it() {
        let t0 = Instant::now();
        let quiet = Events::default();
        // Glass, then a picture read through it.
        let (s, _) = next(Showing::Glass(t0), Events { fresh: Some(4), ..quiet }, t0);
        assert_eq!(s, Showing::Picture(4));
        // A hundred turns of the head moving: nothing happens to it.
        let mut now = s;
        for _ in 0..100 {
            now = next(now, quiet, t0).0;
        }
        assert_eq!(now, Showing::Picture(4), "the head moving is no event");
        // Translations arriving for the same look keep it; a later look of the same place replaces it.
        assert_eq!(next(now, Events { fresh: Some(5), ..quiet }, t0).0, Showing::Picture(5));
        // Carried: blurred, its look put away.
        let (carried, dropped) = next(now, Events { moving: true, ..quiet }, t0);
        assert_eq!((carried, dropped), (Showing::Moving, Some(4)));
        assert_eq!(next(carried, Events { moving: true, fresh: Some(9), ..quiet }, t0).0, Showing::Moving, "nothing read while it moves");
        // Let go: glass, read again once it has been a moment.
        let (let_go, _) = next(carried, quiet, t0);
        assert_eq!(let_go, Showing::Glass(t0));
        // The trigger on the glass: read again where it stands.
        assert_eq!(next(now, Events { reread: true, ..quiet }, t0), (Showing::Glass(t0), Some(4)));
        // Held: carried, it stays sharp.
        assert_eq!(next(now, Events { moving: true, hold: true, ..quiet }, t0), (Showing::Picture(4), None));
    }

    /// Batch 1206, Enzo: "There should be a bit of a frame around the handed screen and make it more noticeable that we can grab it". The
    /// frame is round the glass (as large as the screen inside it, a bezel round), its handle above; the glass stays clear inside it, the
    /// bezel is drawn, and lit it is brighter at its edge.
    #[test]
    fn the_frame_is_a_bezel_round_the_clear_glass_with_a_handle_on_top() {
        let (outer, inner, handle) = frame_rects(None);
        let k = FRAME_PX[0] as f32 / FRAME_M[0];
        assert!((inner.width() - SCREEN_M[0] * k).abs() < 1.0 && (inner.height() - SCREEN_M[1] * k).abs() < 1.5, "{inner:?}");
        assert!((FRAME_M[1] * k - FRAME_PX[1] as f32).abs() < 1.5, "the frame's picture is not stretched");
        assert!(handle.top() >= 0.0 && handle.bottom() <= inner.top() && handle.center().x == outer.center().x, "{handle:?}");
        assert!(frame_rects(Some(300.0)).2.width() > handle.width(), "its words widen the handle");
        let mut canvas = Canvas::new(FRAME_PX[0], FRAME_PX[1]);
        let alpha = |canvas: &Canvas, p: egui::Pos2| canvas.pixels()[((p.y as u32 * FRAME_PX[0] + p.x as u32) * 4 + 3) as usize];
        for _ in 0..2 {
            canvas.paint(0.0, |p| paint_frame(p, false, true));
        }
        assert_eq!(alpha(&canvas, inner.center()), 0, "the glass is clear");
        assert_eq!(alpha(&canvas, pos2(inner.left() + 40.0, inner.center().y)), 0);
        assert!(alpha(&canvas, pos2(outer.left() + 5.0, outer.center().y - 40.0)) > 200, "the bezel is drawn");
        assert!(alpha(&canvas, pos2(outer.center().x, handle.center().y)) > 200, "the handle is drawn");
        assert_eq!(alpha(&canvas, pos2(4.0, 4.0)), 0, "nothing past the handle at the top");
    }

    /// The glass: even and faint inside, clear at its very corners (rounded), nothing else drawn on it.
    #[test]
    fn the_glass_is_an_even_faint_tint_with_round_corners() {
        let (w, h) = (240, 150);
        let g = glass(w, h);
        let a = |x: u32, y: u32| g[((y * w + x) * 4 + 3) as usize];
        let inside = (SCREEN_TINT * 255.0).round() as u8;
        assert_eq!(a(w / 2, h / 2), inside);
        assert_eq!(a(20, h / 2), inside);
        assert_eq!(a(0, 0), 0, "round corner");
        assert_eq!(a(w - 1, h - 1), 0);
        assert!(g.chunks(4).all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0), "no line, no text: only the tint");
    }
}
