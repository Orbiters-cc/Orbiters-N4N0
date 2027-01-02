//! The keyboard in the headset (batch 1253): its own SteamVR overlay under the page typed in, and both hands' lasers on it. What its keys are and
//! how they look is [`super::super::keyboard`]'s, where it stands [`place`]'s, whose text it goes in [`super::super::typing`]'s.
//!
//! Both hands type at once, which the menus' one pointer cannot do ([`super::present::route_pointer`]): a hand whose laser is on the keyboard is no
//! hand of theirs until it leaves it, and one whose trigger went down on a key stays the keyboard's until let go. The trigger is taken from VRChat
//! by the menus' own rules ([`super::super::block`]).

use super::super::keyboard::place::{self, Scene, Stand};
use super::super::keyboard::{self, Asked, Key, Keyboard, Look, PX, SIZE, ZOOM};
use super::super::typing::Field;
use super::super::{panels, Panels};
use super::layout::SORT_ORDER;
use super::present::REFUSED_WAITS;
use crate::overlay::floating::screen::Told;
use crate::overlay::floating::space::{self, Follow, Quad, V3};
use crate::overlay::room::On;
use crate::overlay::{presented::Presented, slots, Canvas, Presenter, SharedCtx};
use crate::state::Snapshot;
use egui::Rect;
use orbiters_n4n0_core::menu::{KeyInput, KeyboardLayout};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::anim::Spring;
use std::time::Instant;

/// Over the menus' parts and what goes of them, under the lasers.
const ORDER: u32 = SORT_ORDER + 3;
/// How far it has come up when it can be typed on.
const UP: f32 = 0.4;

/// The keyboard without its overlay: which field it is up for, where it stands, what each laser is on.
#[derive(Default)]
pub(in crate::overlay::orbit) struct Typed {
    pub(in crate::overlay::orbit) board: Keyboard,
    field: Option<Field>,
    stand: Option<Stand>,
    layout: KeyboardLayout,
    /// The keys as they lie, and what they were laid out for.
    keys: Vec<(Key, Rect)>,
    laid: Option<(KeyboardLayout, bool, orbiters_i18n::Language)>,
    hits: [Option<(Key, space::Hit)>; 2],
}

/// What each hand is at, for [`Typed::aim`].
#[derive(Clone, Copy, Default)]
pub(in crate::overlay::orbit) struct Hand {
    /// Its laser: where from, and which way.
    pub(in crate::overlay::orbit) ray: Option<(V3, V3)>,
    /// How far along it the menus' nearest part is.
    pub(in crate::overlay::orbit) part: Option<f32>,
    /// It holds something of the menus with its trigger: it is theirs until let go.
    pub(in crate::overlay::orbit) busy: bool,
}

impl Typed {
    /// A turn: up for `field`, in `scene`. `gone`: it had left altogether, so it comes up where it belongs now.
    pub(in crate::overlay::orbit) fn turn(&mut self, field: Option<Field>, layout: KeyboardLayout, scene: Option<&Scene>, mut now: place::Now, gone: bool, dt: f32) {
        self.layout = layout;
        let (Some(field), Some(scene)) = (field, scene) else {
            self.field = None;
            self.hits = [None; 2];
            return;
        };
        let was = self.field.replace(field);
        if was.map(|f| f.which) != Some(field.which) {
            self.board.begin();
        }
        now.typed_on |= self.hits.iter().any(Option::is_some) || (0..2).any(|h| self.board.holds(h));
        match self.stand.as_mut().filter(|_| was.is_some() || !gone) {
            Some(stand) => {
                stand.turn(scene, now, dt);
            }
            None => self.stand = Some(Stand::new(scene)),
        }
    }

    pub(in crate::overlay::orbit) fn carry(&mut self, by: &Matrix34) {
        if let Some(stand) = self.stand.as_mut() {
            stand.carry(by);
        }
    }

    /// Where it is.
    pub(in crate::overlay::orbit) fn at(&self) -> Option<Quad> {
        self.stand.map(|s| s.at)
    }

    /// Whose hands are the keyboard's now: a laser on it with nothing of the menus nearer, or a trigger that went down on one of its keys.
    /// `takes`: it is there to be typed on.
    pub(in crate::overlay::orbit) fn aim(&mut self, takes: bool, hands: [Hand; 2], in_view: impl Fn(V3) -> bool) -> [bool; 2] {
        let laid = (self.layout, self.board.signs, orbiters_i18n::language());
        if self.laid != Some(laid) {
            self.laid = Some(laid);
            self.keys = keyboard::keys(laid.0, laid.1, laid.2);
        }
        let at = self.at().filter(|_| takes && self.field.is_some());
        self.hits = [0, 1].map(|h| {
            let Hand { ray, part, busy } = hands[h];
            let (quad, (from, way)) = at.zip(ray.filter(|_| !busy))?;
            // From before it only: a laser from behind or below it goes through to what it means.
            if space::dot(way, space::axis(&quad.transform, 2)) >= 0.0 {
                return None;
            }
            let hit = quad.hit(from, way, 0.0).filter(|hit| in_view(hit.point))?;
            if !self.board.holds(h) && part.is_some_and(|d| d < hit.distance) {
                return None;
            }
            Some((keyboard::at(&self.keys, hit.uv)?, hit))
        });
        [0, 1].map(|h| self.hits[h].is_some() || self.board.holds(h))
    }

    /// Where `hand`'s laser meets it.
    pub(in crate::overlay::orbit) fn hit(&self, hand: usize) -> Option<space::Hit> {
        self.hits[hand].map(|(_, hit)| hit)
    }

    /// The hands' triggers, now and last turn (`fresh`: a press that began blocked, so none of VRChat's): the keys pressed go in the field, and those
    /// held go on. Returns whether something went.
    pub(in crate::overlay::orbit) fn triggers(&mut self, panels: &mut Panels, snap: &Snapshot, triggers: [bool; 2], was: [bool; 2], fresh: [bool; 2], now: Instant) -> bool {
        let mut went = false;
        for h in 0..2 {
            let over = self.hits[h].map(|(key, _)| key);
            if !triggers[h] {
                self.board.let_go(h);
                continue;
            }
            // The other hand's key may have ended the typing in this very turn.
            let Some(field) = panels.keyboard_for().filter(|f| self.field.is_some_and(|up| up.which == f.which)) else { continue };
            if !was[h] && fresh[h] {
                let Some(key) = over else { continue };
                went = true;
                match self.board.press(h, key, now, field.starts) {
                    Some(Asked::Type(key)) => panels.type_key(&key, snap),
                    Some(Asked::Away) => panels.stop_typing(),
                    None => {}
                }
            } else if let Some((key, times)) = self.board.hold(h, over, now) {
                for _ in 0..times {
                    if matches!(key, KeyInput::Backspace | KeyInput::BackspaceWord) && !panels.can_erase() {
                        break;
                    }
                    panels.type_key(&key, snap);
                    went = true;
                }
            }
        }
        went
    }

    /// What its picture shows now.
    pub(in crate::overlay::orbit) fn look(&self, snap: &Snapshot) -> Look {
        let field = self.field.unwrap_or(Field { which: super::super::typing::Which::Problem, enter: Default::default(), starts: false });
        let hover = self.hits.map(|hit| hit.map(|(key, _)| key));
        let down = self.board.down();
        Look {
            layout: self.layout,
            signs: self.board.signs,
            shift: self.board.shift(field.starts),
            enter: field.enter,
            hover,
            down: [0, 1].map(|h| hover[h].is_some() && down[h] == hover[h]),
            language: orbiters_i18n::language(),
            style: snap.settings.orbit,
            inks: Look::inks(),
        }
    }

    fn away(&mut self) {
        *self = Self::default();
    }
}

/// Its overlay.
#[derive(Default)]
pub(in crate::overlay::orbit) struct HeadsetKeyboard {
    pub(in crate::overlay::orbit) typed: Typed,
    handle: Option<vr::OverlayHandle>,
    refused: Option<Instant>,
    canvas: Option<Canvas>,
    /// The picture as SteamVR gets it, in the look's finish.
    out: Vec<u8>,
    presented: Presented,
    fade: Option<Follow>,
    alpha: f32,
    visible: bool,
    told: Told,
    drawn: Option<Look>,
}

impl HeadsetKeyboard {
    /// It can be typed on: it is up, and shows what its keys are.
    pub(in crate::overlay::orbit) fn takes(&self) -> bool {
        self.visible && self.alpha > UP && self.drawn.is_some() && self.presented.current()
    }

    pub(in crate::overlay::orbit) fn visible(&self) -> bool {
        self.visible
    }

    /// Its place told and its picture handed over, coming or going. Says whether SteamVR had no room for it.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::overlay::orbit) fn show(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>, key: &str, snap: &Snapshot, on: On, now: Instant, dt: f32) -> bool {
        let up = self.typed.field.is_some();
        if !up && !self.visible {
            return false;
        }
        let Some(at) = self.typed.at() else { return false };
        let handle = match self.handle {
            Some(handle) => handle,
            None if self.refused.is_some_and(|t| now.saturating_duration_since(t) < REFUSED_WAITS) => return false,
            None => match slots::create(overlay, &format!("{key}.keyboard"), "Orbiters keyboard") { // i18n: not shown (an overlay's name in SteamVR)
                Ok(made) => {
                    let _ = overlay.set_flag(made, overlay_flag::IS_PREMULTIPLIED, true);
                    let _ = overlay.set_sort_order(made, ORDER);
                    let _ = overlay.set_alpha(made, 0.0);
                    self.refused = None;
                    *self.handle.insert(made)
                }
                Err(code) => {
                    self.refused = Some(now);
                    crate::overlay::vr_log::line(&format!("keyboard: SteamVR refused its overlay (error {code}); asked again in a moment")); // i18n: not shown (a log's line)
                    return code == slots::LIMIT_EXCEEDED;
                }
            },
        };
        let to = if up { 1.0 } else { 0.0 };
        let fade = self.fade.get_or_insert(Follow::at(0.0));
        if snap.settings.reduce_motion {
            *fade = Follow::at(to);
        } else {
            fade.step(to, dt, Spring::SNAPPY);
        }
        let alpha = if fade.value < 0.01 { 0.0 } else { fade.value.min(1.0) };
        if up {
            self.paint(overlay, presenter, shared, handle, snap, now);
        }
        // Never seen before it has a picture.
        let alpha = if self.drawn.is_some() { alpha } else { 0.0 };
        self.told.tell_on(overlay, handle, &at, on);
        if (alpha - self.alpha).abs() >= 0.01 || (alpha == 0.0) != (self.alpha == 0.0) {
            let _ = overlay.set_alpha(handle, alpha);
            self.alpha = alpha;
        }
        if (alpha > 0.0) != self.visible {
            let _ = if alpha > 0.0 { overlay.show(handle) } else { overlay.hide(handle) };
            self.visible = alpha > 0.0;
        }
        false
    }

    fn paint(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>, handle: vr::OverlayHandle, snap: &Snapshot, now: Instant) {
        let look = self.typed.look(snap);
        let [w, h] = PX;
        let mut changed = None;
        if self.drawn.as_ref() != Some(&look) {
            // Another look, or a first picture: all of it, and on an interface of its own as every part of the menus has then.
            let whole = self.drawn.as_ref().is_none_or(|was| (was.style, was.inks) != (look.style, look.inks));
            if whole {
                self.canvas = None;
            }
            let ctx = shared.get_or_insert_with(SharedCtx::new).clone();
            let canvas = self.canvas.get_or_insert_with(|| Canvas::with_shared(ctx, w, h, ZOOM).in_orbit_look());
            for _ in 0..if whole { 2 } else { 1 } {
                canvas.paint(0.0, |p| keyboard::paint(p, &look));
            }
            changed = if whole { Some([0, 0, w, h]) } else { canvas.damage() };
            match changed {
                Some(part) => finish(&mut self.out, canvas.pixels(), part),
                None => panels::forget_pictures(),
            }
            self.drawn = Some(look);
        }
        let out = &self.out;
        self.presented.hand_over(changed, now, |part| presenter.show_part(overlay, handle, out, w, h, part));
    }

    /// Gone at once, with the menus.
    pub(in crate::overlay::orbit) fn close(&mut self, overlay: &vr::Overlay) {
        if let Some(handle) = self.handle.filter(|_| self.visible) {
            let _ = overlay.hide(handle);
        }
        self.typed.away();
        (self.visible, self.alpha, self.fade) = (false, 0.0, None);
    }

    /// Its overlay and its pictures given back while it is away. Says whether it had an overlay.
    pub(in crate::overlay::orbit) fn give_back(&mut self, overlay: &vr::Overlay, presenter: Option<&mut Presenter>) -> bool {
        let Some(handle) = self.handle.filter(|_| !self.visible && self.typed.field.is_none()) else { return false };
        let _ = overlay.destroy(handle);
        if let Some(presenter) = presenter {
            presenter.forget(handle);
        }
        *self = Self::default();
        true
    }

    pub(in crate::overlay::orbit) fn destroy(&mut self, overlay: &vr::Overlay) {
        self.close(overlay);
        self.give_back(overlay, None);
    }

    pub(in crate::overlay::orbit) fn held_bytes(&self) -> u64 {
        self.canvas.as_ref().map_or(0, |c| c.pixels().len() as u64) + self.out.capacity() as u64
    }
}

/// The part of the picture painted anew, in the look's finish.
fn finish(out: &mut Vec<u8>, painted: &[u8], part: [u32; 4]) {
    let [w, h] = PX;
    out.resize(w as usize * h as usize * 4, 0);
    for y in part[1]..part[3].min(h) {
        let (a, b) = ((y * w + part[0]) as usize * 4, (y * w + part[2].min(w)) as usize * 4);
        out[a..b].copy_from_slice(&painted[a..b]);
    }
    panels::finish_picture(out, painted, PX, w as f32 / SIZE[0], part);
}

#[cfg(test)]
mod tests;
