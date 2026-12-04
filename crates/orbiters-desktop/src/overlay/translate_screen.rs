//! The translation screen (batch 1205), where translations show while Translation's "Where" is "In your hand": a screen the person holds,
//! as VRChat's camera is held. Enzo: "I want it to be like a screen that I'm holding. Almost like the vrchat camera and UI. You can reuse
//! the common elements especially for how grabbing and moving it works." It replaces the four corner brackets in the free hand, which
//! showed the room's translations through them, stray words over each other ("horrible and unusable").
//!
//! **What it shows.** Aimed, it is glass: a faint, even tint with rounded corners, nothing drawn on it (what is behind it is read through
//! it, the tint taken back out). Held still on text a moment, the part of the eye behind it is read, laid flat and translated
//! ([`super::translate_flat`]): the screen turns opaque and shows that picture with each translation over its line, none over another.
//! Moved away from where it was read ([`MOVED_M`], [`TURNED_DEG`]), it is glass again and reads anew; Hold keeps the picture whatever moves.
//! Nothing floating has a frame: the picture's own rounded edge is all.
//!
//! **How it is held and moved: the standalone menu's own code** ([`super::orbit::standalone::Standalone`]): the grip pulled while that hand's
//! laser is on it takes it, it goes with the controller facing the eyes, the other hand's grip takes it over, it stays where it is let go,
//! and opens there again (from the head as it is then). That hand's grip, and the trigger of a hand whose laser is on it, are taken from
//! VRChat by the panels' rules ([`super::orbit::block`]), with the same watch should the loop stop with them taken.
//!
//! **Its strip**, under it and part of it: close (Translation off), what it says now, the language translated into, and Hold.

use super::actions::Actions;
use super::floating::laser::{Laser, Lasers};
use super::floating::space::{self, Quad};
use super::orbit::block::{Block, HandNow, Stuck};
use super::orbit::standalone::Standalone;
use super::translate::Flat;
use super::{Canvas, Presenter};
use crate::state::TranslateStatus;
use egui::{pos2, vec2, Align2, Color32, Rect};
use orbiters_openvr::{self as vr, overlay_flag, ControllerRole, Matrix34};
use orbiters_translate::geometry::M34;
use orbiters_translate::pane::Pane;
use orbiters_ui::theme::{self, weight, Txt};
use std::time::{Duration, Instant};

/// Its size in the room (a camera's screen held at arm's length, 16:10), and its picture's.
pub const SCREEN_M: [f32; 2] = [0.288, 0.18];
pub const SCREEN_PX: [u32; 2] = [960, 600];
/// The glass's tint while it is aimed: enough to see where the screen is, little enough to read through (taken back out of what is read).
pub const SCREEN_TINT: f32 = 0.12;
/// Where it first opens: before the eyes and below them, nearer than the standalone menu (held as a camera's screen is).
pub const OPEN_DISTANCE_M: f32 = 0.55;
pub const OPEN_BELOW_M: f32 = 0.12;
/// Its strip, under it with a small gap, as wide as it.
pub const STRIP_M: [f32; 2] = [SCREEN_M[0], 0.04];
pub const STRIP_PX: [u32; 2] = [864, 120];
const STRIP_GAP_M: f32 = 0.008;
/// Moved this far or turned this much (anchor space: walking with the sticks moves it too) from where its picture was read, the picture goes.
pub const MOVED_M: f32 = 0.04;
pub const TURNED_DEG: f32 = 5.0;
/// Glass this long before it is read: the compositor's picture behind it no longer has the last picture on it.
pub const AIMED_FOR: Duration = Duration::from_millis(150);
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

/// Where the strip lies for the screen at `screen`.
pub fn strip_frame(screen: &Matrix34) -> Matrix34 {
    space::offset(screen, [0.0, -(SCREEN_M[1] / 2.0 + STRIP_GAP_M + STRIP_M[1] / 2.0), 0.0])
}

/// Whether the screen at `now` (anchor space) is still where its picture was read (`then`).
pub fn still_there(then: &M34, now: &M34) -> bool {
    use orbiters_translate::geometry::{axis, dot, norm, origin, sub};
    let moved = norm(sub(origin(then), origin(now)));
    let turned = dot(axis(then, 2), axis(now, 2)).clamp(-1.0, 1.0).acos().to_degrees();
    moved <= MOVED_M && turned <= TURNED_DEG
}

/// What it shows: glass since when, or a picture read (which look).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Showing {
    Glass(Instant),
    Picture(u64),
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
    /// Standing space to the translations' anchor space ([`orbiters_translate::motion::Locomotion::anchor`]).
    pub anchor: &'a dyn Fn(&M34) -> M34,
    /// The last picture read through it.
    pub flat: Option<&'a Flat>,
    pub status: &'a TranslateStatus,
    /// The language translated into, a website tag.
    pub target: &'a str,
}

/// What a turn of the screen did.
#[derive(Clone, Debug, Default)]
pub(super) struct ScreenTurn {
    /// Where it is (standing space), while it shows.
    pub pane: Option<Pane>,
    /// It is glass and has been long enough: what is behind it may be read.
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
    lasers: Option<Lasers>,
    canvas: Canvas,
    /// What the screen's picture and the strip's show now.
    drawn: Option<Drawn>,
    strip_drawn: Option<(String, String, bool, Option<StripButton>, orbiters_i18n::Language)>,
    visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drawn {
    Glass,
    Picture(u64),
}

#[derive(Default)]
pub(super) struct ScreenHost {
    place: Standalone,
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
}

impl ScreenHost {
    pub fn new() -> Self {
        Self { place: Standalone::opening_at(OPEN_DISTANCE_M, OPEN_BELOW_M), ..Default::default() }
    }

    /// A turn: placed, held, pressed, and its pictures.
    pub fn update(&mut self, cx: ScreenCx<'_, '_>) -> ScreenTurn {
        let head = cx.poses.first().filter(|p| p.pose_is_valid).map(|p| p.device_to_absolute);
        let Some(head) = head.filter(|_| cx.open) else {
            self.close(cx.overlay, cx.presenter, cx.actions);
            return ScreenTurn::default();
        };
        let mut turn = ScreenTurn::default();
        if !self.place.is_open() {
            self.place.ask(super::orbit::standalone::Ask::Open, &head);
            self.showing = Some(Showing::Glass(Instant::now()));
            self.hold = false;
        }
        if self.overlays.is_none() {
            self.overlays = make(cx.overlay);
        }
        self.place.follow(&head);

        // Who points at it, presses its strip, takes it.
        let devices = [ControllerRole::LeftHand, ControllerRole::RightHand].map(|r| cx.steamvr.controller_index(r).filter(|&d| cx.poses.get(d as usize).is_some_and(|p| p.pose_is_valid)));
        let hands: [Option<Matrix34>; 2] = std::array::from_fn(|i| devices[i].map(|d| cx.poses[d as usize].device_to_absolute));
        if cx.input_read {
            self.pointers = cx.actions.lasers(cx.steamvr, 0.0);
        }
        let frame = self.place.frame().unwrap_or(head);
        let quads = [Quad { transform: frame, width: SCREEN_M[0], height: SCREEN_M[1] }, Quad { transform: strip_frame(&frame), width: STRIP_M[0], height: STRIP_M[1] }];
        let held = self.place.held();
        let hits: [Option<(usize, space::Hit)>; 2] = std::array::from_fn(|i| {
            if held == Some(i) {
                return None;
            }
            let (o, d) = space::ray(&self.pointers[i]?);
            quads.iter().enumerate().filter_map(|(k, q)| q.hit(o, d, 0.004).map(|h| (k, h))).min_by(|a, b| a.1.distance.total_cmp(&b.1.distance))
        });
        let triggers = cx.actions.orbit_triggers(cx.steamvr, cx.actions.blocked_active());
        let blocked_before = self.block.blocked();
        let blocked = self.block.step(std::array::from_fn(|i| HandNow { on_panel: hits[i].is_some(), trigger: triggers[i] }), true);
        let grips = if cx.input_read { cx.actions.orbit_grips(cx.steamvr, self.grip_block.blocked()) } else { self.grip_was };
        let grip_before = self.grip_block.blocked();
        let grip_taken = self.grip_block.step(std::array::from_fn(|i| HandNow { on_panel: hits[i].is_some() || held == Some(i), trigger: grips[i] }), true);
        cx.actions.set_screen_block(blocked, grip_taken);
        let took: [bool; 2] = std::array::from_fn(|i| grips[i] && !self.grip_was[i] && grip_before[i] && hits[i].is_some());
        if let Some(grabbed) = self.place.grip(took, grips, hands, &head) {
            super::vr_log::line(&format!("translation screen: {grabbed:?}")); // i18n: not shown (a log's line)
        }
        self.place.carry(hands, &head);
        self.grip_was = grips;
        let taking = blocked != [false; 2] || grip_taken != [false; 2];
        if taking || self.stuck.is_some() {
            self.stuck.get_or_insert_with(Stuck::start).beat(taking);
        }
        // A press of the strip: on the trigger going down, the trigger already taken from VRChat (it never sees half of it).
        let mut hover = None;
        for i in 0..2 {
            let on_strip = hits[i].filter(|(k, _)| *k == 1).and_then(|(_, h)| strip_button_at(h.uv));
            hover = hover.or(on_strip);
            if triggers[i] && !self.trigger_was[i] && blocked_before[i] {
                match on_strip {
                    Some(StripButton::Close) => turn.patch = Some(serde_json::json!({ "translate": { "enabled": false } })),
                    Some(StripButton::Language) => turn.patch = Some(serde_json::json!({ "translate": { "target": crate::translate_words::target_after(cx.target, true) } })),
                    Some(StripButton::Hold) => self.hold = !self.hold,
                    None => {}
                }
                turn.clicked |= on_strip.is_some();
            }
        }
        self.trigger_was = triggers;
        let frame = self.place.frame().unwrap_or(frame);

        // What it shows: a picture read through it while it is still where it was read (or held), else glass.
        let now_anchor = (cx.anchor)(&frame.m);
        let picture = cx.flat.filter(|f| f.look > self.dropped && f.pane.is_some());
        let showing = match (picture, self.showing) {
            (Some(f), _) if self.hold || f.pane.is_some_and(|p| still_there(&p.pose, &now_anchor)) => Showing::Picture(f.look),
            (Some(f), _) => {
                self.dropped = f.look;
                self.hold = false;
                Showing::Glass(Instant::now())
            }
            (None, Some(Showing::Glass(since))) => Showing::Glass(since),
            (None, _) => Showing::Glass(Instant::now()),
        };
        self.showing = Some(showing);
        turn.pane = Some(Pane { pose: frame.m, size: SCREEN_M });
        turn.ready = matches!(showing, Showing::Glass(since) if since.elapsed() >= AIMED_FOR);
        turn.shown = picture.filter(|_| matches!(showing, Showing::Picture(_))).map(|f| f.labels as u32);
        let words = crate::translate_words::screen_words(cx.status, turn.shown, self.hold);
        let language = crate::translate_words::target_name(cx.target).to_string();
        let hold = self.hold;
        let Some(o) = self.overlays.as_mut() else { return turn };
        let _ = cx.overlay.set_transform_absolute(o.screen, &frame);
        let _ = cx.overlay.set_transform_absolute(o.strip, &strip_frame(&frame));
        match (showing, picture) {
            (Showing::Picture(look), Some(f)) if o.drawn != Some(Drawn::Picture(f.no)) => {
                let mut rgba = f.rgba.as_ref().clone();
                round_corners(&mut rgba, f.size, (f.size[0] as f32 * CORNER).round() as u32, 255);
                cx.presenter.show(cx.overlay, o.screen, &rgba, f.size[0], f.size[1]);
                o.drawn = Some(Drawn::Picture(f.no));
                let _ = look;
            }
            (Showing::Glass(_), _) if o.drawn != Some(Drawn::Glass) => {
                let (w, h) = (SCREEN_PX[0] / 4, SCREEN_PX[1] / 4);
                cx.presenter.show(cx.overlay, o.screen, &glass(w, h), w, h);
                o.drawn = Some(Drawn::Glass);
            }
            _ => {}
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
            let _ = cx.overlay.show(o.screen);
            let _ = cx.overlay.show(o.strip);
            o.visible = true;
        }
        // The lasers on it.
        if o.lasers.is_none() {
            o.lasers = Lasers::new(cx.overlay, &format!("{}.translate.screen", super::KEY)).map_err(|e| log_warn!("translation screen's lasers: {e}", e = e)).ok(); // i18n: not shown (a name for SteamVR)
        }
        if let Some(lasers) = o.lasers.as_mut() {
            for hand in 0..2 {
                let laser = hits[hand].zip(self.pointers[hand]).zip(devices[hand]).map(|(((k, hit), tip), device)| Laser {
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
            for h in [o.screen, o.strip] {
                let _ = overlay.hide(h);
                let _ = overlay.destroy(h);
                presenter.forget(h);
            }
            if let Some(l) = o.lasers {
                l.destroy(overlay);
            }
        }
        if self.place.is_open() {
            self.place.close();
        }
        self.showing = None;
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
            let _ = overlay.destroy(o.screen);
            let _ = overlay.destroy(o.strip);
            if let Some(l) = o.lasers {
                l.destroy(overlay);
            }
        }
    }
}

/// Its two overlays, made when it opens (SteamVR's slots are shared by every overlay app: given back when it closes).
fn make(overlay: &vr::Overlay) -> Option<Overlays> {
    let screen = super::slots::create(overlay, &format!("{}.translate.screen", super::KEY), "Orbiters translation screen").ok()?; // i18n: not shown (a name for SteamVR)
    let Ok(strip) = super::slots::create(overlay, &format!("{}.translate.screen-strip", super::KEY), "Orbiters translation screen's strip") else { // i18n: not shown (a name for SteamVR)
        let _ = overlay.destroy(screen);
        return None;
    };
    // The screen's pictures have straight alpha (as the translations'); the strip's are painted premultiplied.
    let _ = overlay.set_flag(screen, overlay_flag::IS_PREMULTIPLIED, false);
    let _ = overlay.set_flag(strip, overlay_flag::IS_PREMULTIPLIED, true);
    let _ = overlay.set_width_in_meters(screen, SCREEN_M[0]);
    let _ = overlay.set_width_in_meters(strip, STRIP_M[0]);
    for h in [screen, strip] {
        let _ = overlay.set_sort_order(h, SORT_ORDER);
    }
    Some(Overlays { screen, strip, lasers: None, canvas: Canvas::new(STRIP_PX[0], STRIP_PX[1]), drawn: None, strip_drawn: None, visible: false })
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
        assert_eq!((a[0], a[2]), (b[0], b[2]));
        assert_eq!(space::axis(&strip, 2), space::axis(&screen, 2));
        assert!((SCREEN_M[0] / SCREEN_M[1] - SCREEN_PX[0] as f32 / SCREEN_PX[1] as f32).abs() < 1e-3, "the picture is not stretched");
        assert!((STRIP_M[0] / STRIP_M[1] - STRIP_PX[0] as f32 / STRIP_PX[1] as f32).abs() < 0.2);
    }

    /// The picture stays while the screen is where it was read (a hand's tremor), and goes once it was moved or turned away.
    #[test]
    fn the_picture_goes_once_the_screen_moved() {
        let then = IDENTITY;
        let mut near = IDENTITY;
        near[0][3] = 0.02;
        assert!(still_there(&then, &near), "2 cm: a hand's tremor");
        let mut moved = IDENTITY;
        moved[1][3] = 0.06;
        assert!(!still_there(&then, &moved), "6 cm away");
        let turned = orbiters_translate::geometry::rotation([0.0, 1.0, 0.0], 8f32.to_radians(), [0.0; 3]);
        assert!(!still_there(&then, &turned), "turned 8 degrees");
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
