//! The mirror before the person: where it stands and how large it is, taken by a hand as the other panels are ([`Interaction`]), and what hangs of it
//! in the room besides the avatar's picture ([`super::drawn`]'s): its handle beside it, and a quiet glass while no avatar stands in it.
//!
//! It is the overlay's, not the avatar's: another avatar, or a round of VRChat, leaves it open, where it is and as large as it is. A grip at it or at
//! its handle, or a trigger or grip with the laser on the handle, takes it; it stays upright and turns to the person. A fist made before it does
//! not (they look at their fingers in it), nor does a laser that passes over it. The stick pushes it away and sizes it as it does the computer's
//! screen, and so do two hands pulled apart.
use super::{seen, view};
use crate::overlay::floating::input::{HandIn, Interaction, Surface, Target, Targets, GRAB_REACH_M, HANDLE_REACH_M, PANEL};
use crate::overlay::floating::laser::{Laser, Lasers};
use crate::overlay::floating::screen::{pushed, sized, FARTHEST_M, NEAREST_M};
use crate::overlay::floating::space::{self, Quad};
use crate::overlay::{slots, Canvas, Presenter};
use egui::{pos2, vec2, Color32, Painter, Rect};
use orbiters_character::glam::{Quat, Vec2, Vec3};
use orbiters_character::wear::Pose;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34, OverlayHandle};
use orbiters_ui::theme;

/// As it opens the first time, metres, and how far before the person.
pub const SIZE: Vec2 = Vec2::new(1.4, 1.7);
pub const AHEAD: f32 = 1.1;
/// How tall it can be made.
const LEAST: f32 = 0.45;
const MOST: f32 = 2.6;
/// Left behind farther than this, it comes before the person again as it is seen next.
const GONE: f32 = 4.0;
/// Its handle, upright beside it: as it is seen, as a laser finds it, and how far from its edge.
const HANDLE: Vec2 = Vec2::new(0.022, 0.17);
const HANDLE_FOUND: Vec2 = Vec2::new(0.085, 0.24);
const BESIDE: f32 = 0.05;
/// How soon it faces the person again as it is held.
const FACES_IN_S: f32 = 0.3;
const FADE_S: f32 = 0.35;
/// The quiet glass under the avatar's picture; the handle over it.
const GLASS_ORDER: u32 = 0;
const HANDLE_ORDER: u32 = 3;
const HANDLE_PX: [u32; 2] = [44, 340];
const GLASS_PX: [u32; 2] = [280, 340];

/// What it may do this turn.
#[derive(Clone, Copy, Debug, Default)]
pub struct May {
    /// It is there to be seen: the avatar is worn here, or about to be.
    pub shown: bool,
    /// The avatar stands in it.
    pub stands: bool,
    /// A laser takes it from afar: nothing of ours is between.
    pub from_afar: bool,
    /// A trigger is a trigger's: not while both of them end the calibrating.
    pub triggers: bool,
}

#[derive(Default)]
pub struct Glass {
    open: bool,
    /// Its middle (Unity's space, +Z into it) and size.
    at: Option<(Pose, Vec2)>,
    size: Option<Vec2>,
    /// It was to be seen last turn.
    was: bool,
    input: Interaction,
    grabs: [bool; 2],
    /// Each hand's trigger and grip were open while it was on it: only what closes there takes it.
    open_on: [[bool; 2]; 2],
    /// How far apart the hands were as the second one closed, and its size then.
    apart: Option<(f32, Vec2)>,
    parts: Option<Parts>,
    /// SteamVR has no room for them: asked again as it opens next.
    refused: bool,
    glass: f32,
    handle: f32,
}

struct Parts {
    glass: OverlayHandle,
    handle: OverlayHandle,
    lasers: Lasers,
    /// What SteamVR was told: where and how large; the alphas; whether the handle is lit.
    at: Option<(Matrix34, Vec2)>,
    alphas: [f32; 2],
    lit: Option<bool>,
}

/// What a turn has of the hands.
#[derive(Default)]
struct Now {
    held: Option<usize>,
    lit: bool,
    lasers: [Option<space::Hit>; 2],
}

fn quad((at, size): (Pose, Vec2)) -> Quad {
    Quad { transform: seen::matrix(at.flipped()), width: size.x, height: size.y }
}

/// Where the handle is on it, as large as `size`.
fn beside(face: &Quad, size: Vec2) -> Quad {
    Quad { transform: space::offset(&face.transform, [face.width / 2.0 + BESIDE, 0.0, 0.01]), width: size.x, height: size.y }
}

/// Straight up, and turned to where the person is.
fn upright(at: Vec3, eyes: Vec3, was: Quat) -> Quat {
    let to = at - eyes;
    if to.x.hypot(to.z) < 0.05 { was } else { Quat::from_rotation_y(to.x.atan2(to.z)) }
}

impl Glass {
    pub fn open(&mut self, open: bool) {
        if open && !self.open {
            // Where they look as they open it, as large as they had it.
            (self.at, self.refused) = (None, false);
        }
        self.open = open;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn held(&self) -> bool {
        self.input.holding().is_some()
    }

    /// For the avatar's picture in it.
    pub fn at(&self) -> Option<(Pose, Vec2)> {
        self.at.filter(|_| self.open)
    }

    /// Nothing of it is left, nor to be done.
    pub fn idle(&self) -> bool {
        !self.open && self.parts.is_none()
    }

    /// Once a turn, with the hands as they are now.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::overlay) fn update(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, head: Option<Matrix34>, hands: [Option<HandIn>; 2], devices: [Option<u32>; 2], sticks: [[f32; 2]; 2], may: May, dt: f32) {
        let shown = self.open && may.shown;
        let now = match head {
            Some(head) => self.turn(&head, hands, sticks, May { shown, ..may }, dt),
            None => Now::default(),
        };
        let toward = |a: f32, to: f32| if a < to { (a + dt / FADE_S).min(to) } else { (a - dt / FADE_S).max(to) };
        self.glass = toward(self.glass, if !shown || self.at.is_none() { 0.0 } else if !may.stands { 1.0 } else if now.held.is_some() { 0.45 } else { 0.0 });
        self.handle = toward(self.handle, if !shown || self.at.is_none() { 0.0 } else if now.lit { 1.0 } else { 0.6 });
        let Some((at, head)) = self.at.zip(head) else { return };
        if !shown && self.glass == 0.0 && self.handle == 0.0 {
            self.let_go(overlay, Some(presenter));
            return;
        }
        if self.parts.is_none() && !self.refused {
            self.parts = Parts::new(overlay, presenter).map_err(|e| log_warn!("the mirror's handle: {e}", e = e)).ok(); // i18n: not shown (the log)
            self.refused = self.parts.is_none();
        }
        let Some(parts) = &mut self.parts else { return };
        parts.show(overlay, presenter, at, [self.glass, self.handle], now.lit);
        let handle = beside(&quad(at), HANDLE_FOUND);
        for hand in 0..2 {
            let laser = now.lasers[hand].zip(hands[hand]).zip(devices[hand]).map(|((hit, h), device)| Laser { device, grip: h.grip, tip: h.tip, eyes: space::position(&head), end: hit.point, surface: handle.transform, pressed: h.trigger });
            parts.lasers.update(overlay, presenter, hand, laser);
        }
    }

    /// The hands on it, without anything shown.
    fn turn(&mut self, head: &Matrix34, hands: [Option<HandIn>; 2], sticks: [[f32; 2]; 2], may: May, dt: f32) -> Now {
        let eyes = seen::pose(head).flipped();
        let was = std::mem::replace(&mut self.was, may.shown);
        let grabs = hands.map(|h| h.is_some_and(|h| h.grab));
        let closed: [bool; 2] = std::array::from_fn(|i| grabs[i] && !self.grabs[i]);
        self.grabs = grabs;
        if !may.shown {
            self.input.reset();
            (self.apart, self.open_on) = (None, [[false; 2]; 2]);
            return Now::default();
        }
        // (The play space was moved in the game, or they walked away from it.)
        if !was && self.at.is_some_and(|(p, _)| (p.at - eyes.at).length() > GONE) {
            self.at = None;
        }
        let (at, size) = *self.at.get_or_insert_with(|| {
            let size = self.size.unwrap_or(SIZE);
            (view::before(eyes, size.y, AHEAD), size)
        });
        let face = quad((at, size));
        let handle = beside(&face, HANDLE_FOUND);
        let middle = space::position(&handle.transform);
        let held = self.input.holding();
        let aims = |h: &HandIn| {
            let (o, d) = space::ray(&h.tip);
            may.from_afar && handle.hit(o, d, 0.0).is_some()
        };
        let near = |h: &HandIn| {
            let p = space::position(&h.grip);
            face.nearest(p).1 < GRAB_REACH_M || space::length(space::sub(p, middle)) < HANDLE_REACH_M
        };
        // A hand that comes closed holds something already: what it does is no new pull here before it has opened.
        let to_it: [Option<HandIn>; 2] = std::array::from_fn(|i| {
            let h = hands[i]?;
            if held == Some(i) {
                return Some(h);
            }
            let (by_laser, on) = (aims(&h), aims(&h) || near(&h));
            let open = &mut self.open_on[i];
            *open = [by_laser && may.triggers && (open[0] || !h.trigger), on && (open[1] || !h.grab)];
            (held.is_none() && on).then_some(HandIn { trigger: h.trigger && open[0], grab: h.grab && open[1], ..h })
        });
        let mut targets = Targets { bar: Some(handle), handle: Some(([0.0, 0.0, 1.0, 1.0], middle)), ..Targets::default() };
        targets.surfaces[PANEL] = Some(Surface { quad: face, carries: PANEL });
        if let Some(by) = held {
            self.input.push(pushed(sticks[by], dt), NEAREST_M, FARTHEST_M);
        }
        let out = self.input.step(head, to_it, &targets);
        let held = self.input.holding();
        if let Some(m) = out.moved[PANEL] {
            let to = seen::pose(&m).flipped().at;
            let k = 1.0 - (-dt.max(0.0) / FACES_IN_S).exp();
            self.at = Some((Pose::new(to, at.turn.slerp(upright(to, eyes.at, at.turn), k).normalize()), size));
        }
        self.resize(held, hands, closed, sticks, dt);
        let lasers = std::array::from_fn(|i| out.lasers[i].filter(|(on, _)| *on == Target::Bar && hands[i].is_some_and(|h| aims(&h))).map(|(_, hit)| hit));
        Now { held, lit: held.is_some() || lasers.iter().any(Option::is_some) || hands.iter().flatten().any(|h| space::length(space::sub(space::position(&h.grip), middle)) < HANDLE_REACH_M), lasers }
    }

    fn resize(&mut self, held: Option<usize>, hands: [Option<HandIn>; 2], closed: [bool; 2], sticks: [[f32; 2]; 2], dt: f32) {
        let (Some(by), Some((at, size))) = (held, self.at) else {
            self.apart = None;
            return;
        };
        let other = 1 - by;
        let mut to = size * sized(sticks[by], dt);
        match hands[0].zip(hands[1]).filter(|_| self.grabs[other]) {
            Some((l, r)) => {
                let long = space::length(space::sub(space::position(&l.grip), space::position(&r.grip))).max(0.05);
                if closed[other] {
                    self.apart = Some((long, size));
                }
                if let Some((then, was)) = self.apart {
                    to = was * (long / then);
                }
            }
            None => self.apart = None,
        }
        let to = to * ((to.y.clamp(LEAST, MOST)) / to.y);
        (self.at, self.size) = (Some((at, to)), Some(to));
    }

    pub(in crate::overlay) fn let_go(&mut self, overlay: &vr::Overlay, presenter: Option<&mut Presenter>) {
        let Some(parts) = self.parts.take() else { return };
        for h in [parts.glass, parts.handle] {
            let _ = overlay.destroy(h);
        }
        match presenter {
            Some(presenter) => {
                [parts.glass, parts.handle].map(|h| presenter.forget(h));
                parts.lasers.destroy_with(overlay, presenter);
            }
            None => parts.lasers.destroy(overlay),
        }
        (self.glass, self.handle) = (0.0, 0.0);
    }
}

impl Parts {
    fn new(overlay: &vr::Overlay, presenter: &mut Presenter) -> anyhow::Result<Self> {
        let key = |what: &str| format!("{}.worn-mirror.{what}", crate::overlay::KEY);
        let made = |what: &str, order: u32| -> anyhow::Result<OverlayHandle> {
            let h = slots::create(overlay, &key(what), "Orbiters mirror").map_err(|c| slots::failed("the mirror: SteamVR overlay error", c))?; // i18n: not shown (a name for SteamVR)
            let _ = overlay.set_flag(h, overlay_flag::IS_PREMULTIPLIED, true);
            let _ = overlay.set_sort_order(h, order);
            let _ = overlay.set_alpha(h, 0.0);
            Ok(h)
        };
        let glass = made("glass", GLASS_ORDER)?;
        let whole = made("handle", HANDLE_ORDER).and_then(|handle| {
            Lasers::new(overlay, &key("hand")).map(|lasers| (handle, lasers)).inspect_err(|_| {
                let _ = overlay.destroy(handle);
            })
        });
        let (handle, lasers) = whole.inspect_err(|_| {
            let _ = overlay.destroy(glass);
        })?;
        let mut canvas = Canvas::new(GLASS_PX[0], GLASS_PX[1]);
        presenter.show(overlay, glass, canvas.paint(0.0, paint_glass), GLASS_PX[0], GLASS_PX[1]);
        let _ = overlay.set_width_in_meters(handle, HANDLE.x);
        Ok(Self { glass, handle, lasers, at: None, alphas: [0.0; 2], lit: None })
    }

    fn show(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, at: (Pose, Vec2), alphas: [f32; 2], lit: bool) {
        let face = quad(at);
        if self.at.is_none_or(|(m, size)| size != at.1 || !space::near(&m, &face.transform, 0.0003, 1e-5)) {
            let _ = overlay.set_width_in_meters(self.glass, face.width);
            // (Its picture is stretched to the mirror's shape, which stays the same.)
            let _ = overlay.set_texel_aspect(self.glass, face.width / face.height * GLASS_PX[1] as f32 / GLASS_PX[0] as f32);
            let told = overlay.set_transform_absolute(self.glass, &face.transform).and(overlay.set_transform_absolute(self.handle, &beside(&face, HANDLE).transform));
            self.at = told.is_ok().then_some((face.transform, at.1));
        }
        if self.lit != Some(lit) {
            self.lit = Some(lit);
            let mut canvas = Canvas::new(HANDLE_PX[0], HANDLE_PX[1]);
            presenter.show(overlay, self.handle, canvas.paint(0.0, |p| paint_handle(p, lit)), HANDLE_PX[0], HANDLE_PX[1]);
        }
        for (k, h) in [self.glass, self.handle].into_iter().enumerate() {
            let (was, alpha) = (self.alphas[k], alphas[k]);
            if was != alpha {
                self.alphas[k] = alpha;
                let _ = overlay.set_alpha(h, view::eased(alpha));
                if (was > 0.0) != (alpha > 0.0) {
                    let _ = if alpha > 0.0 { overlay.show(h) } else { overlay.hide(h) };
                }
            }
        }
    }
}

/// A dark glass one sees through, lighter along the way the light falls on it. No edge round it.
pub fn paint_glass(p: &Painter) {
    let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(GLASS_PX[0] as f32, GLASS_PX[1] as f32));
    p.rect_filled(all, 22.0, theme::alpha(theme::ink_950(), 0.42));
    for (from, wide) in [(0.16, 0.13), (0.36, 0.05)] {
        let x = |t: f32, y: f32| pos2(all.width() * (t + 0.55 * (1.0 - y)), all.height() * y);
        let c = Color32::from_white_alpha(10);
        let points = vec![x(from, 0.06), x(from + wide, 0.06), x(from + wide - 0.12, 0.94), x(from - 0.12, 0.94)];
        p.with_clip_rect(all.shrink(4.0)).add(egui::Shape::convex_polygon(points, c, egui::Stroke::NONE));
    }
}

/// The bar every panel of Orbiters' is held by, upright.
pub fn paint_handle(p: &Painter, lit: bool) {
    let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(HANDLE_PX[0] as f32, HANDLE_PX[1] as f32)).shrink(4.0);
    let ground = if lit { theme::mix(theme::ink_950(), theme::fg(), 0.2) } else { theme::alpha(theme::ink_950(), 0.9) };
    p.rect_filled(r, r.width() / 2.0, ground);
    p.rect_filled(Rect::from_center_size(r.center(), vec2(9.0, r.height() * 0.5)), 4.5, if lit { theme::accent() } else { theme::fg_2() });
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.02;
    const MAY: May = May { shown: true, stands: true, from_afar: true, triggers: true };

    fn head() -> Matrix34 {
        space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0])
    }

    /// A hand there that points at `to`.
    fn hand(at: space::V3, to: space::V3, trigger: bool, grab: bool) -> Option<HandIn> {
        let tip = space::facing(at, space::add(at, space::sub(at, to)), [0.0, 1.0, 0.0]).unwrap();
        Some(HandIn { grip: tip, tip, trigger, grab })
    }

    struct Before {
        glass: Glass,
        face: Quad,
        handle: space::V3,
    }

    fn open() -> Before {
        let mut glass = Glass::default();
        glass.open(true);
        glass.turn(&head(), [None; 2], [[0.0; 2]; 2], MAY, DT);
        let face = quad(glass.at().unwrap());
        Before { glass, face, handle: space::position(&beside(&face, HANDLE).transform) }
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 0.003
    }

    #[test]
    fn it_opens_before_the_person_with_its_handle_at_hand() {
        let b = open();
        let (at, size) = b.glass.at().unwrap();
        assert!(size == SIZE && (at.at.z - AHEAD).abs() < 1e-3 && at.at.x.abs() < 1e-3, "{at:?}");
        assert!((0.6..1.4).contains(&b.handle[1]) && b.handle[0] > SIZE.x / 2.0, "{:?}", b.handle);
        assert!(space::dot(space::axis(&b.face.transform, 2), space::sub([0.0, 1.0, 0.0], b.handle)) > 0.0, "its face is to them");
    }

    /// By the laser on its handle: it goes with the hand, stays upright, turns to the person, and stays where it is let go.
    #[test]
    fn a_hand_takes_it_and_it_stays_where_it_is_put() {
        for by_trigger in [true, false] {
            let mut b = open();
            let from = [0.2, 1.1, -0.3];
            let mut go = |at: space::V3, to: space::V3, down: bool| b.glass.turn(&head(), [None, hand(at, to, down && by_trigger, down && !by_trigger)], [[0.0; 2]; 2], MAY, DT);
            let now = go(from, b.handle, false);
            assert!(now.lit && now.lasers[1].is_some() && now.held.is_none());
            assert_eq!(go(from, b.handle, true).held, Some(1));
            // 40 cm to the left, the same way round.
            let shift = [-0.4, 0.1, 0.0];
            for k in 1..=100 {
                let by = space::scale(shift, k as f32 / 100.0);
                go(space::add(from, by), space::add(b.handle, by), true);
            }
            // (Held still for a moment.)
            (0..50).for_each(|_| _ = go(space::add(from, shift), space::add(b.handle, shift), true));
            assert_eq!(go(space::add(from, shift), space::add(b.handle, shift), false).held, None);
            let (at, size) = b.glass.at().unwrap();
            let was = seen::pose(&b.face.transform).flipped().at;
            assert!(close(at.at, was + Vec3::new(-0.4, 0.1, 0.0)) && size == SIZE, "{:?} from {was:?}", at.at);
            assert!((at.turn * Vec3::Y - Vec3::Y).length() < 1e-3, "upright");
            let to = (at.at - Vec3::new(0.0, 1.6, 0.0)).with_y(0.0).normalize();
            assert!((at.turn * Vec3::Z).dot(to) > 0.999, "it faces the person");
        }
    }

    #[test]
    fn a_fist_before_it_or_a_laser_over_it_takes_nothing() {
        let mut b = open();
        let was = b.glass.at();
        // Pointing at its middle from half a metre off, both the grip and the trigger.
        for down in [false, true, true, false] {
            let now = b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], [0.0, 1.0, -AHEAD], down, down)], [[0.0; 2]; 2], MAY, DT);
            assert!(now.held.is_none() && !now.lit && now.lasers == [None; 2]);
        }
        // A fist that comes onto the handle closed holds nothing either.
        for _ in 0..3 {
            b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], [0.0, 1.0, -AHEAD], true, true)], [[0.0; 2]; 2], MAY, DT);
            assert!(b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], b.handle, true, true)], [[0.0; 2]; 2], MAY, DT).held.is_none());
        }
        assert_eq!(b.glass.at(), was);
        // Nor does a pulled trigger while the person calibrates, or a laser while something of ours is open.
        for may in [May { triggers: false, ..MAY }, May { from_afar: false, ..MAY }] {
            for down in [false, true] {
                assert!(b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], b.handle, down, false)], [[0.0; 2]; 2], may, DT).held.is_none());
            }
        }
    }

    #[test]
    fn a_grip_at_its_glass_takes_it_and_two_hands_or_the_stick_size_it() {
        let mut b = open();
        let at = [0.3, 1.0, -AHEAD + 0.05];
        let both = |x: f32, grab: bool| [hand([-0.3 - x, 1.0, -0.6], [-0.3 - x, 1.0, -3.0], false, grab), hand([0.3, 1.0, -AHEAD + 0.05], [0.3, 1.0, -3.0], false, true)];
        b.glass.turn(&head(), [None, hand(at, [0.3, 1.0, -3.0], false, false)], [[0.0; 2]; 2], MAY, DT);
        assert_eq!(b.glass.turn(&head(), both(0.0, false), [[0.0; 2]; 2], MAY, DT).held, Some(1));
        let apart = |x: f32| (0.6 + x).hypot(0.45);
        for k in 0..=20 {
            b.glass.turn(&head(), both(0.4 * k as f32 / 20.0, true), [[0.0; 2]; 2], MAY, DT);
        }
        let size = b.glass.at().unwrap().1;
        assert!((size.y / SIZE.y - apart(0.4) / apart(0.0)).abs() < 0.01 && (size.x / size.y - SIZE.x / SIZE.y).abs() < 1e-4, "{size}");
        // The other hand lets go: it stays as large, and the first one has it still.
        assert_eq!(b.glass.turn(&head(), both(0.0, false), [[0.0; 2]; 2], MAY, DT).held, Some(1));
        assert_eq!(b.glass.at().unwrap().1, size);
        for _ in 0..500 {
            b.glass.turn(&head(), both(0.0, false), [[0.0; 2], [-1.0, 0.0]], MAY, DT);
        }
        assert!((b.glass.at().unwrap().1.y - LEAST).abs() < 1e-4);
    }

    /// Another avatar, or a round of VRChat: open, where it was and as large. Closed and opened again: before them, as large as it was.
    #[test]
    fn it_outlives_the_avatar_and_a_round_of_vrchat() {
        let mut b = open();
        b.glass.at.as_mut().unwrap().0.at.x += 0.5;
        b.glass.at.as_mut().unwrap().1 *= 0.5;
        b.glass.size = b.glass.at.map(|a| a.1);
        let was = b.glass.at();
        let away = May { shown: false, ..MAY };
        for _ in 0..50 {
            b.glass.turn(&head(), [None; 2], [[0.0; 2]; 2], away, DT);
        }
        b.glass.turn(&head(), [None; 2], [[0.0; 2]; 2], MAY, DT);
        assert_eq!(b.glass.at(), was);
        // The room was moved from under it meanwhile.
        b.glass.turn(&head(), [None; 2], [[0.0; 2]; 2], away, DT);
        let mut far = head();
        far.m[0][3] = 9.0;
        b.glass.turn(&far, [None; 2], [[0.0; 2]; 2], MAY, DT);
        let (at, size) = b.glass.at().unwrap();
        assert!((at.at.x - 9.0).abs() < 1e-3 && size == SIZE * 0.5);
        b.glass.open(false);
        assert!(b.glass.at().is_none());
        b.glass.open(true);
        b.glass.turn(&head(), [None; 2], [[0.0; 2]; 2], MAY, DT);
        let (at, size) = b.glass.at().unwrap();
        assert!(at.at.x.abs() < 1e-3 && size == SIZE * 0.5);
    }

    #[test]
    fn its_pictures_paint() {
        let mut c = Canvas::new(GLASS_PX[0], GLASS_PX[1]);
        let alpha = |px: &[u8], w: u32, x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        let px = c.paint(0.0, paint_glass).to_vec();
        assert!((60..180).contains(&alpha(&px, GLASS_PX[0], 140, 300)) && alpha(&px, GLASS_PX[0], 0, 0) == 0, "one sees through it, and its corners are round");
        let mut c = Canvas::new(HANDLE_PX[0], HANDLE_PX[1]);
        let px = c.paint(0.0, |p| paint_handle(p, true)).to_vec();
        assert!(alpha(&px, HANDLE_PX[0], 22, 170) == 255);
    }
}
