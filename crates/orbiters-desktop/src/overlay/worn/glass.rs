//! The mirror before the person: where it stands and how large it is, taken by a hand as the other panels are, and what hangs of it
//! in the room besides the avatar's picture ([`super::drawn`]'s): its handle beside it, and the glass itself with its edge.
//!
//! It is the overlay's, not the avatar's: another avatar, or a round of VRChat, leaves it open, where it is and as large as it is. A grip takes it
//! anywhere on it, by a hand at it or by the laser from afar, and on its handle a trigger does as well. It goes and turns with the hand as if it were
//! in it, upright once it is nearly so, and stays where it is let go. A fist made before it takes it too, and moves nothing until the hand goes
//! somewhere (they look at their fingers in it). The stick pushes it away and sizes it as it does the computer's screen, and so do two hands pulled
//! apart. Its glass and its edge are faint and always there: seen from the side a mirror shows something else, and without them the avatar was cut
//! off in the air, or gone (2026-12-30).
//!
//! It is never before a menu: SteamVR draws overlays by their distance, whatever their sort order says, so where it would be nearer than a menu of ours it
//! stands back behind that for as long as the menu is there, and behind SteamVR's own ([`DASHBOARD_M`]). And it hides no screen of the computer's behind
//! it: its glass is clear before one, and the avatar in it half so.
use super::{seen, view};
use crate::overlay::floating::input::{HandIn, HANDLE_REACH_M};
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
/// A hand this near its glass has it, before it or behind.
const REACH: f32 = 0.15;
/// Opened again it is where they put it, if that is before their eyes: this far aside at most, radians.
const IN_VIEW: f32 = 0.8;
/// A hand that has taken it goes this far, or turns this much (radians), before it comes along; what it did until then is made up for in this time.
const RESTS: f32 = 0.03;
const RESTS_TURNED: f32 = 0.12;
const COMES_IN_S: f32 = 0.2;
/// Leaning or tilted by less than this it stands straight, by more than that not at all; radians.
const STRAIGHT: f32 = 0.10;
const LEANS: f32 = 0.24;
const FADE_S: f32 = 0.35;
/// The quiet glass under the avatar's picture; the handle over it.
const GLASS_ORDER: u32 = 0;
const HANDLE_ORDER: u32 = 3;
const HANDLE_PX: [u32; 2] = [44, 340];
const GLASS_PX: [u32; 2] = [420, 510];
/// It stands back so far behind the farthest corner of a menu; and this far from the eyes behind SteamVR's, which says nobody where it is. How quickly
/// it goes there and comes back, seconds.
const BEHIND_MENU: f32 = 0.12;
pub const DASHBOARD_M: f32 = 3.2;
const STEPS_BACK_S: f32 = 0.06;
const COMES_BACK_S: f32 = 0.2;
/// The glass is this far behind the avatar's picture in it, metres: of two in one plane SteamVR shows now this and now that before the other.
const BEHIND: f32 = 0.006;

/// What it may do this turn.
#[derive(Clone, Copy, Debug, Default)]
pub struct May<'a> {
    /// It is there to be seen: the avatar is worn here, or about to be.
    pub shown: bool,
    /// A laser takes it from afar: nothing of ours is between.
    pub from_afar: bool,
    /// A trigger is a trigger's: not while both of them end the calibrating.
    pub triggers: bool,
    /// The menus of ours that are up: it is behind each; and it is this far away at least.
    pub menus: &'a [Quad],
    pub least: f32,
    /// The computer's screen in the room, while it is seen.
    pub screen: Option<Quad>,
    /// Its glass goes with the avatar's picture in it ([`Hung`]), and is placed by whoever places that.
    pub carried: bool,
}

/// What hangs in the room with the avatar's picture in the mirror: its glass right behind that, and its handle.
///
/// They are placed by the thread that draws the picture, where that was drawn for and in the same moment. SteamVR shows an overlay before another by
/// which is nearer, however faint it is: the glass that went with the hand at once was before a picture that came some frames later, and hid what of
/// the avatar was behind it, up to a straight line (2026-12-30, whenever the mirror was moved).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hung {
    glass: OverlayHandle,
    handle: OverlayHandle,
}

impl Hung {
    #[cfg(test)]
    pub(in crate::overlay) fn of(glass: OverlayHandle, handle: OverlayHandle) -> Self {
        Self { glass, handle }
    }
    #[cfg(test)]
    pub(in crate::overlay) fn both(&self) -> [OverlayHandle; 2] {
        [self.glass, self.handle]
    }

    /// `sized`: its size is not what it was told last.
    pub(in crate::overlay) fn place(&self, overlay: &vr::Overlay, at: (Pose, Vec2), sized: bool) -> Result<(), i32> {
        let face = quad(at);
        if sized {
            let _ = overlay.set_width_in_meters(self.glass, face.width);
            // (Its picture is stretched to the mirror's shape, which stays the same.)
            let _ = overlay.set_texel_aspect(self.glass, face.width / face.height * GLASS_PX[1] as f32 / GLASS_PX[0] as f32);
        }
        let glass = overlay.set_transform_absolute(self.glass, &space::offset(&face.transform, [0.0, 0.0, -BEHIND]));
        glass.and(overlay.set_transform_absolute(self.handle, &beside(&face, HANDLE).transform))
    }
}

#[derive(Default)]
pub struct Glass {
    open: bool,
    /// Its middle (Unity's space, +Z into it) and size.
    at: Option<(Pose, Vec2)>,
    size: Option<Vec2>,
    /// How far a menu has it stand back from there (Unity's space).
    back: Vec3,
    /// A screen stands behind it, 0 to 1.
    clear: f32,
    /// They put it there by hand; and it has just been opened again.
    put: bool,
    again: bool,
    /// It was to be seen last turn.
    was: bool,
    hold: Option<Hold>,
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

/// A hand has it.
#[derive(Clone, Copy, Debug)]
struct Hold {
    by: usize,
    /// By the trigger, not the grip.
    trigger: bool,
    /// The hand's laser as it closed, and the mirror from there.
    from: Pose,
    glass: Pose,
    /// The hand has gone somewhere since: how much of the way the mirror has come along, 0 to 1.
    comes: Option<f32>,
}

struct Parts {
    hung: Hung,
    lasers: Lasers,
    /// What SteamVR was told: where and how large; the alphas; whether the handle is lit.
    at: Option<(Matrix34, Vec2)>,
    alphas: [f32; 2],
    lit: Option<bool>,
    framed: Option<(bool, bool)>,
}

/// What a turn has of the hands.
#[derive(Default)]
struct Now {
    held: Option<usize>,
    /// A hand could take it by its handle, or anywhere.
    lit: bool,
    near: bool,
    lasers: [Option<space::Hit>; 2],
}

fn quad((at, size): (Pose, Vec2)) -> Quad {
    Quad { transform: seen::matrix(at.flipped()), width: size.x, height: size.y }
}

/// Where the handle is on it, as large as `size`.
fn beside(face: &Quad, size: Vec2) -> Quad {
    Quad { transform: space::offset(&face.transform, [face.width / 2.0 + BESIDE, 0.0, 0.01]), width: size.x, height: size.y }
}

/// Turned as it is held, but straight where it nearly is: nobody holds a hand level.
fn levelled(turn: Quat) -> Quat {
    let into = turn * Vec3::Z;
    // Lying flat it has no upright.
    if into.y.abs() > 0.94 {
        return turn;
    }
    let yaw = into.x.atan2(into.z);
    let leans = into.y.clamp(-1.0, 1.0).asin();
    let plain = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-leans);
    let rolls = (plain.inverse() * turn).to_scaled_axis().z;
    // (And the less it stands the less there is to straighten.)
    let flat = (into.y.abs() - 0.7) / 0.24;
    let keep = |a: f32| {
        let t = ((a.abs() - STRAIGHT) / (LEANS - STRAIGHT)).max(flat).clamp(0.0, 1.0);
        a * view::eased(t)
    };
    (Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-keep(leans)) * Quat::from_rotation_z(keep(rolls))).normalize()
}

impl Glass {
    pub fn open(&mut self, open: bool) {
        if open && !self.open {
            // Where they look as they open it, as large as they had it; or where they had put it, if they see it there.
            (self.again, self.refused) = (true, false);
        }
        self.open = open;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn held(&self) -> bool {
        self.hold.is_some()
    }

    /// For the avatar's picture in it.
    pub fn at(&self) -> Option<(Pose, Vec2)> {
        self.seen_at().filter(|_| self.open)
    }

    /// How much of the screen behind it shows through the avatar in it, 0 to 1.
    pub fn clear(&self) -> f32 {
        view::eased(self.clear)
    }

    /// Where it is seen: where they have it, or behind a menu.
    fn seen_at(&self) -> Option<(Pose, Vec2)> {
        self.at.map(|(p, size)| (Pose::new(p.at + self.back, p.turn), size))
    }

    /// It stands back behind what it would be before, and is clear before a screen.
    fn gives_way(&mut self, head: &Matrix34, may: &May, dt: f32) {
        let Some(there) = self.at.map(quad) else { return };
        let eyes = Vec3::from_array(space::position(head));
        let point = |q: &Quad, i: usize| Vec3::from_array(q.point(0.0, [(i % 5) as f32 / 4.0, (i / 5) as f32 / 4.0]));
        let through = |from: &Quad, to: &Quad| (0..25).any(|i| (point(from, i) - eyes).try_normalize().is_some_and(|d| to.hit(eyes.to_array(), d.to_array(), 0.03).is_some()));
        let covers = |a: &Quad, b: &Quad| through(a, b) || through(b, a);
        let farthest = |q: &Quad| (0..25).map(|i| point(q, i).distance(eyes)).fold(0.0, f32::max);
        let middle = |q: &Quad| Vec3::from_array(space::position(&q.transform));
        // (By where they have it, not by where it stands back: else it would go to and fro.)
        let least = may.menus.iter().filter(|m| covers(m, &there)).map(|m| farthest(m) + BEHIND_MENU).fold(may.least, f32::max);
        let away = middle(&there) - eyes;
        let to = if least > away.length() {
            // Level, so that it neither sinks into the floor nor rises.
            let level = away.with_y(0.0);
            let way = level.try_normalize().unwrap_or_else(|| (-Vec3::from_array(space::axis(head, 2)).with_y(0.0)).normalize_or(-Vec3::Z));
            way * ((least * least - away.y * away.y).max(0.0).sqrt() - level.length()).max(0.0)
        } else {
            Vec3::ZERO
        };
        let to = Vec3::new(to.x, to.y, -to.z);
        let takes = if to.length() > self.back.length() { STEPS_BACK_S } else { COMES_BACK_S };
        self.back += (to - self.back) * (1.0 - (-dt / takes).exp());
        if self.back.distance(to) < 0.002 {
            self.back = to;
        }
        let now = self.seen_at().map(quad).unwrap_or(there);
        let behind = may.screen.is_some_and(|s| middle(&s).distance(eyes) > middle(&now).distance(eyes) && covers(&s, &now));
        self.clear = if behind { (self.clear + dt / FADE_S).min(1.0) } else { (self.clear - dt / FADE_S).max(0.0) };
    }

    /// For whoever places that picture.
    pub fn hung(&self) -> Option<Hung> {
        self.parts.as_ref().map(|p| p.hung)
    }

    pub(in crate::overlay) fn face(&self) -> Option<Quad> {
        self.at().filter(|_| self.was).map(quad)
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
        if let Some(head) = &head {
            self.gives_way(head, &may, dt);
        }
        let toward = |a: f32, to: f32| if a < to { (a + dt / FADE_S).min(to) } else { (a - dt / FADE_S).max(to) };
        self.glass = toward(self.glass, if shown && self.at.is_some() { 1.0 } else { 0.0 });
        self.handle = toward(self.handle, if !shown || self.at.is_none() { 0.0 } else if now.lit { 1.0 } else { 0.6 });
        let Some((at, head)) = self.seen_at().zip(head) else { return };
        if !shown && self.glass == 0.0 && self.handle == 0.0 {
            self.let_go(overlay, Some(presenter));
            return;
        }
        if self.parts.is_none() && !self.refused {
            self.parts = match Parts::new(overlay) {
                Ok(parts) => Some(parts),
                Err(e) => {
                    // (Full, it is no fault: other programs hold most of SteamVR's room.)
                    if !crate::overlay::slots::is_full(&e) {
                        log_warn!("the mirror's handle: {e}", e = e); // i18n: not shown (the log)
                    }
                    None
                }
            };
            self.refused = self.parts.is_none();
        }
        let Some(parts) = &mut self.parts else { return };
        parts.show(overlay, presenter, at, [self.glass, self.handle], now.lit, (now.held.is_some() || now.near, self.clear > 0.5), may.carried);
        let face = quad(at);
        for hand in 0..2 {
            let laser = now.lasers[hand].zip(hands[hand]).zip(devices[hand]).map(|((hit, h), device)| Laser { device, finger: None, grip: h.grip, tip: h.tip, eyes: space::position(&head), end: hit.point, surface: face.transform, pressed: h.trigger || h.grab });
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
            self.hold = None;
            (self.apart, self.open_on) = (None, [[false; 2]; 2]);
            return Now::default();
        }
        // (The play space was moved in the game, or they walked away from it.)
        let out_of_sight = |p: Vec3| (p - eyes.at).normalize_or_zero().dot(eyes.turn * Vec3::Z) < IN_VIEW.cos();
        let again = std::mem::take(&mut self.again);
        if self.at.is_some_and(|(p, _)| (!was && (p.at - eyes.at).length() > GONE) || (again && (!self.put || out_of_sight(p.at)))) {
            self.at = None;
        }
        let (at, size) = *self.at.get_or_insert_with(|| {
            let size = self.size.unwrap_or(SIZE);
            self.put = false;
            (view::before(eyes, size.y, AHEAD), size)
        });
        let face = quad((Pose::new(at.at + self.back, at.turn), size));
        let handle = beside(&face, HANDLE_FOUND);
        let middle = space::position(&handle.transform);
        let was_held = self.hold.map(|h| h.by);
        let ray = |h: &HandIn| {
            let (o, d) = space::ray(&h.tip);
            [handle.hit(o, d, 0.0), face.hit(o, d, 0.0)]
        };
        let at_handle = |h: &HandIn| space::length(space::sub(space::position(&h.grip), middle)) < HANDLE_REACH_M;
        // Who could take it: by the handle, or anywhere on it.
        let could: [[bool; 2]; 2] = std::array::from_fn(|i| {
            let Some(h) = &hands[i] else { return [false; 2] };
            let [on_handle, on_face] = ray(h).map(|hit| may.from_afar && hit.is_some());
            [on_handle || at_handle(h), on_handle || on_face || at_handle(h) || face.nearest(space::position(&h.grip)).1 < REACH]
        });
        let mut take = None;
        for i in 0..2 {
            let Some(h) = &hands[i] else {
                self.open_on[i] = [false; 2];
                continue;
            };
            // A hand that comes closed holds something already: what it does is no new pull here before it has opened.
            let was = self.open_on[i];
            self.open_on[i] = [could[i][0] && may.triggers && (was[0] || !h.trigger), could[i][1] && (was[1] || !h.grab)];
            let [by_trigger, by_grip] = [was[0] && self.open_on[i][0] && h.trigger, was[1] && self.open_on[i][1] && h.grab];
            if by_trigger || by_grip {
                take.get_or_insert((i, !by_grip));
                self.open_on[i] = [self.open_on[i][0] && !h.trigger, self.open_on[i][1] && !h.grab];
            }
        }
        // It lets go, or is gone.
        self.hold = self.hold.filter(|hold| hands[hold.by].is_some_and(|h| if hold.trigger { h.trigger } else { h.grab }));
        if let Some((i, trigger)) = take.filter(|_| self.hold.is_none()) {
            let from = seen::pose(&hands[i].unwrap_or(HandIn { grip: *head, tip: *head, trigger: false, grab: false }).tip).flipped();
            self.hold = Some(Hold { by: i, trigger, from, glass: from.inverse().of(at), comes: None });
        }
        if let Some((hold, h)) = self.hold.as_mut().and_then(|hold| hands[hold.by].map(|h| (hold, h))) {
            let hand = seen::pose(&h.tip).flipped();
            let by = pushed(sticks[hold.by], dt);
            if by != 0.0 {
                // Along the laser, or from the hand where it is in it.
                let far = hold.glass.at.length();
                let to = (far + by).clamp(NEAREST_M.min(far), FARTHEST_M.max(far));
                hold.glass.at *= to / far.max(1e-3);
                hold.comes.get_or_insert(0.0);
            }
            if hand.at.distance(hold.from.at) > RESTS || hand.turn.angle_between(hold.from.turn) > RESTS_TURNED {
                hold.comes.get_or_insert(0.0);
            }
            if let Some(comes) = &mut hold.comes {
                // (Not by a leap as the hand sets off.)
                *comes = (*comes + dt / COMES_IN_S).min(1.0);
                let to = hand.of(hold.glass);
                let to = Pose::new(to.at, levelled(to.turn));
                let k = if *comes >= 1.0 { 1.0 } else { 1.0 - (1.0 - *comes).powf(dt / COMES_IN_S * 4.0) };
                self.put = true;
                self.at = Some((Pose::new(at.at.lerp(to.at, k), at.turn.slerp(to.turn, k).normalize()), size));
            }
        }
        let held = self.hold.map(|h| h.by);
        self.resize(held, hands, closed, sticks, dt);
        // The laser shows on the handle, and on the glass while it holds that: whoever only looks at themselves has none on them.
        let lasers = std::array::from_fn(|i| {
            let [on_handle, on_face] = ray(hands[i].as_ref()?);
            if held == Some(i) { on_handle.or(on_face) } else { on_handle.filter(|_| may.from_afar && held.is_none() && was_held.is_none()) }
        });
        Now { held, lit: held.is_some() || could.iter().any(|c| c[0]), near: could.iter().any(|c| c[1]), lasers }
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
        for h in [parts.hung.glass, parts.hung.handle] {
            let _ = overlay.destroy(h);
        }
        match presenter {
            Some(presenter) => {
                [parts.hung.glass, parts.hung.handle].into_iter().for_each(|h| presenter.forget(h));
                parts.lasers.destroy_with(overlay, presenter);
            }
            None => parts.lasers.destroy(overlay),
        }
        (self.glass, self.handle) = (0.0, 0.0);
    }
}

impl Parts {
    fn new(overlay: &vr::Overlay) -> anyhow::Result<Self> {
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
        let _ = overlay.set_width_in_meters(handle, HANDLE.x);
        Ok(Self { hung: Hung { glass, handle }, lasers, at: None, alphas: [0.0; 2], lit: None, framed: None })
    }

    fn show(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, at: (Pose, Vec2), alphas: [f32; 2], lit: bool, framed: (bool, bool), carried: bool) {
        let to = quad(at).transform;
        if carried {
            self.at = None;
        } else if self.at.is_none_or(|(m, size)| size != at.1 || !space::near(&m, &to, 0.0003, 1e-5)) {
            self.at = self.hung.place(overlay, at, true).is_ok().then_some((to, at.1));
        }
        if self.lit != Some(lit) {
            self.lit = Some(lit);
            let mut canvas = Canvas::new(HANDLE_PX[0], HANDLE_PX[1]);
            presenter.show(overlay, self.hung.handle, canvas.paint(0.0, |p| paint_handle(p, lit)), HANDLE_PX[0], HANDLE_PX[1]);
        }
        if self.framed != Some(framed) {
            self.framed = Some(framed);
            let mut canvas = Canvas::new(GLASS_PX[0], GLASS_PX[1]);
            presenter.show(overlay, self.hung.glass, canvas.paint(0.0, |p| paint_glass(p, framed.0, framed.1)), GLASS_PX[0], GLASS_PX[1]);
        }
        for (k, h) in [self.hung.glass, self.hung.handle].into_iter().enumerate() {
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

/// A dark glass one sees through, lighter along the way the light falls on it, and a fine edge: where the mirror ends. `near`: a hand could take it.
/// `clear`: a screen stands behind it, and there is its edge alone.
pub fn paint_glass(p: &Painter, near: bool, clear: bool) {
    let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(GLASS_PX[0] as f32, GLASS_PX[1] as f32));
    if !clear {
        p.rect_filled(all, 10.0, theme::alpha(theme::ink_950(), 0.28));
    }
    let edge = if near { theme::alpha(theme::accent(), 0.8) } else { Color32::from_white_alpha(64) };
    p.rect_stroke(all.shrink(1.5), 8.5, egui::Stroke::new(if near { 3.0 } else { 1.5 }, edge), egui::StrokeKind::Middle);
    if clear {
        return;
    }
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
    const MAY: May = May { shown: true, from_afar: true, triggers: true, menus: &[], least: 0.0, screen: None, carried: false };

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

    /// By the laser on its handle: it goes with the hand, stays upright, and stays where it is let go.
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
            assert!((at.turn * Vec3::Z).dot(Vec3::Z) > 0.999, "no other way round than the hand");
        }
    }

    /// A hand that is turned so, there.
    fn turned(at: Vec3, turn: Quat, grab: bool) -> Option<HandIn> {
        let tip = seen::matrix(Pose::new(at, turn).flipped());
        Some(HandIn { grip: tip, tip, trigger: false, grab })
    }

    /// A grip anywhere on it takes it: from across the room by the laser, or by a hand at the glass, at its edge and behind it too. Whoever only makes a
    /// fist there moves nothing.
    #[test]
    fn a_grip_anywhere_on_it_takes_it_and_a_fist_that_rests_moves_nothing() {
        let half = SIZE * 0.5;
        for on in [Vec2::ZERO, Vec2::new(-0.9, 0.9), Vec2::new(0.9, -0.9), Vec2::new(-0.95, -0.95)] {
            for (from, laser) in [(-2.6, true), (-0.4, true), (-0.10, false), (0.10, false)] {
                let mut b = open();
                let was = b.glass.at().unwrap();
                let there = was.0.of(Pose { at: Vec3::new(on.x * half.x, on.y * half.y, from), ..Pose::HERE }).at;
                // (At the glass it points past it.)
                let way = if laser { Quat::IDENTITY } else { Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) };
                let mut go = |by: Vec3, grab: bool| b.glass.turn(&head(), [None, turned(there + by, way, grab)], [[0.0; 2]; 2], MAY, DT);
                let near = go(Vec3::ZERO, false);
                assert!(near.near && near.held.is_none() && near.lasers[1].is_none(), "{on} {from}");
                (0..40).for_each(|k| assert_eq!(go(Vec3::new(0.004 * (k as f32).sin(), 0.0, 0.0), true).held, Some(1), "{on} {from}"));
                assert_eq!(b.glass.at().unwrap(), was);
                for k in 0..60 {
                    b.glass.turn(&head(), [None, turned(there + Vec3::Y * 0.3 * (k as f32 / 30.0).min(1.0), way, true)], [[0.0; 2]; 2], MAY, DT);
                }
                let at = b.glass.at().unwrap().0;
                assert!(close(at.at, was.0.at + Vec3::Y * 0.3) && at.turn.angle_between(was.0.turn) < 1e-3, "{on} {from}: {at:?}");
            }
        }
    }

    /// It turns as the hand does, every way, and never by a leap; nearly upright it stands straight.
    #[test]
    fn it_turns_with_the_hand_every_way() {
        for (turn, straight) in [
            (Quat::from_rotation_y(1.2), None),
            (Quat::from_rotation_y(-2.8), None),
            (Quat::from_rotation_x(0.9), None),
            (Quat::from_rotation_z(1.5), None),
            (Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.5) * Quat::from_rotation_z(0.8), None),
            (Quat::from_rotation_x(1.5), None),
            (Quat::from_rotation_y(0.5) * Quat::from_rotation_x(0.07) * Quat::from_rotation_z(-0.08), Some(Quat::from_rotation_y(0.5))),
        ] {
            let mut b = open();
            let (was, _) = b.glass.at().unwrap();
            // At its left edge.
            let hand = was.at + Vec3::new(-0.7, 0.0, 0.0);
            let mut last = was;
            for k in -1..=150 {
                let to = Quat::IDENTITY.slerp(turn, (k.max(0) as f32 / 100.0).min(1.0));
                b.glass.turn(&head(), [turned(hand, to, k >= 0), None], [[0.0; 2]; 2], MAY, DT);
                let now = b.glass.at().unwrap().0;
                assert!(now.turn.angle_between(last.turn) < 0.12 && now.at.distance(last.at) < 0.09, "{turn:?}, {k}: from {last:?} to {now:?}");
                last = now;
            }
            let is = straight.unwrap_or(turn);
            assert!(last.turn.angle_between(is) < 0.01, "{turn:?}: {last:?}");
            assert!(close(last.at, hand + turn * Vec3::new(0.7, 0.0, 0.0)), "{turn:?}: {last:?}");
            // Let go of, it stays.
            for _ in 0..20 {
                b.glass.turn(&head(), [None; 2], [[0.0; 2]; 2], MAY, DT);
            }
            assert_eq!(b.glass.at().unwrap().0, last);
        }
    }

    #[test]
    fn a_trigger_on_its_glass_and_a_hand_that_comes_closed_take_nothing() {
        let mut b = open();
        let was = b.glass.at();
        // Pointing at its middle from half a metre off. (No laser is on their picture for that.)
        for down in [false, true, true, false] {
            let now = b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], [0.0, 1.0, -AHEAD], down, false)], [[0.0; 2]; 2], MAY, DT);
            assert!(now.held.is_none() && !now.lit && now.lasers == [None; 2]);
        }
        // One that comes onto it closed, or onto its handle, holds nothing either.
        for _ in 0..3 {
            b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], [3.0, 1.0, -AHEAD], true, true)], [[0.0; 2]; 2], MAY, DT);
            assert!(b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], [0.0, 1.0, -AHEAD], true, true)], [[0.0; 2]; 2], MAY, DT).held.is_none());
            assert!(b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], b.handle, true, true)], [[0.0; 2]; 2], MAY, DT).held.is_none());
        }
        assert_eq!(b.glass.at(), was);
        // Nor does a pulled trigger while the person calibrates, or a laser while something of ours is open.
        for may in [May { triggers: false, ..MAY }, May { from_afar: false, ..MAY }] {
            for down in [false, true] {
                assert!(b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], b.handle, down, false)], [[0.0; 2]; 2], may, DT).held.is_none());
            }
        }
        for down in [false, true] {
            assert!(b.glass.turn(&head(), [None, hand([0.1, 1.2, -0.5], [0.0, 1.0, -AHEAD], false, down)], [[0.0; 2]; 2], May { from_afar: false, ..MAY }, DT).held.is_none());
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

    /// Put somewhere by hand it is there again as it is opened again, where they see it there; and before them where they do not.
    #[test]
    fn it_opens_where_they_put_it() {
        for (away, stays) in [(0.0, true), (2.5, false)] {
            let mut b = open();
            for k in -1..60 {
                let by = Vec3::new(-0.3, 0.1, 0.2) * (k.max(0) as f32 / 30.0).min(1.0);
                b.glass.turn(&head(), [None, turned(Vec3::new(0.0, 1.2, 0.5) + by, Quat::IDENTITY, k >= 0)], [[0.0; 2]; 2], MAY, DT);
            }
            b.glass.turn(&head(), [None; 2], [[0.0; 2]; 2], MAY, DT);
            let put = b.glass.at().unwrap();
            assert!(put.0.at.x < -0.29, "{put:?}");
            b.glass.open(false);
            b.glass.turn(&head(), [None; 2], [[0.0; 2]; 2], May { shown: false, ..MAY }, DT);
            b.glass.open(true);
            let looks = seen::matrix(Pose::new(Vec3::new(0.0, 1.6, 0.0), Quat::from_rotation_y(away)).flipped());
            b.glass.turn(&looks, [None; 2], [[0.0; 2]; 2], MAY, DT);
            assert_eq!(b.glass.at().unwrap() == put, stays, "{away}");
        }
    }

    /// It stands before a menu, as near as a hand can pull it: it is seen behind that for as long as the menu is there, level, and is back where they had
    /// it after. One beside it, or one that is nearer already, moves it not at all.
    #[test]
    fn it_is_never_before_a_menu() {
        let menu = |x: f32, z: f32| Quad { transform: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.4, z]), width: 0.7, height: 0.5 };
        let eyes = Vec3::new(0.0, 1.6, 0.0);
        let far = |g: &Glass| Vec3::from_array(space::position(&quad(g.at().unwrap()).transform)).distance(eyes);
        for (near, menus, least, stands) in [(0.4, vec![menu(0.0, -0.9)], 0.0, 1.0), (0.4, vec![], DASHBOARD_M, DASHBOARD_M), (0.4, vec![menu(0.1, -0.7), menu(0.2, -1.5)], 0.0, 1.55), (1.1, vec![menu(0.0, -0.4)], 0.0, 0.0), (1.1, vec![menu(3.0, 0.3)], 0.0, 0.0)] {
            let mut b = open();
            b.glass.at.as_mut().unwrap().0.at = Vec3::new(0.0, 1.0, near);
            let was = b.glass.at().unwrap();
            let may = May { menus: &menus, least, ..MAY };
            for k in 0..60 {
                b.glass.turn(&head(), [None; 2], [[0.0; 2]; 2], may, DT);
                b.glass.gives_way(&head(), &may, DT);
                assert!(k < 15 || far(&b.glass) >= stands - 0.05, "{menus:?}: at {} after {k}", far(&b.glass));
            }
            let (at, size) = b.glass.at().unwrap();
            assert!(size == was.1 && at.at.y == was.0.at.y && (stands > 0.0 || at == was.0), "{menus:?} {at:?}");
            assert!(far(&b.glass) < stands.max(1.3) + 0.4, "and no farther than it has to");
            for _ in 0..100 {
                b.glass.gives_way(&head(), &MAY, DT);
            }
            assert_eq!(b.glass.at().unwrap(), was);
        }
    }

    /// The computer's screen behind it is seen through it; before it, or beside it, that changes nothing.
    #[test]
    fn a_screen_behind_it_is_seen_through_it() {
        for (x, z, clear) in [(0.2, -1.4, 1.0), (0.2, -0.8, 0.0), (6.0, -1.4, 0.0)] {
            let mut b = open();
            let screen = Quad { transform: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 1.5, z]), width: 1.2, height: 0.68 };
            for _ in 0..40 {
                b.glass.gives_way(&head(), &May { screen: Some(screen), ..MAY }, DT);
            }
            assert_eq!(b.glass.clear(), clear, "{x} {z}");
            for _ in 0..40 {
                b.glass.gives_way(&head(), &MAY, DT);
            }
            assert_eq!(b.glass.clear(), 0.0);
        }
    }

    #[test]
    fn its_pictures_paint() {
        let mut c = Canvas::new(GLASS_PX[0], GLASS_PX[1]);
        let alpha = |px: &[u8], w: u32, x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        for near in [false, true] {
            let px = c.paint(0.0, |p| paint_glass(p, near, true)).to_vec();
            let [middle, edge] = [(210, 480), (2, 255)].map(|(x, y)| alpha(&px, GLASS_PX[0], x, y));
            assert!(middle == 0 && edge > 10, "{near}: before a screen there is its edge alone: {middle} {edge}");
            let px = c.paint(0.0, |p| paint_glass(p, near, false)).to_vec();
            let [middle, edge] = [(210, 480), (2, 255)].map(|(x, y)| alpha(&px, GLASS_PX[0], x, y));
            assert!((50..120).contains(&middle) && edge > middle + if near { 60 } else { 15 } && alpha(&px, GLASS_PX[0], 0, 0) == 0, "{near}: one sees through it and where it ends: {middle} {edge}");
        }
        let mut c = Canvas::new(HANDLE_PX[0], HANDLE_PX[1]);
        let px = c.paint(0.0, |p| paint_handle(p, true)).to_vec();
        assert!(alpha(&px, HANDLE_PX[0], 22, 170) == 255);
    }
}
