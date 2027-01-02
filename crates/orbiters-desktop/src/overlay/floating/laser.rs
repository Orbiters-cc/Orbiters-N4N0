//! The controllers' own lasers for the floating panel and the watch. SteamVR's laser comes with its dashboard, or with
//! an overlay that turns its laser mouse on, and either takes the controllers from VRChat; these are drawn here
//! instead: a beam from a controller's tip to where it points and a dot there, only while it points at the panel, its
//! bar or the watch. The beam rides its controller (SteamVR moves it with the controller at the headset's rate); only
//! its length and its turn about itself (towards the eyes, never seen edge on) change from turn to turn.

use super::space::{self, V3};
use crate::overlay::room::On;
use crate::overlay::{Canvas, Presenter};
use egui::{pos2, vec2, Color32, Rect};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::theme;

/// The beam's width, and its picture (stretched to any length through the texel aspect).
pub const BEAM_WIDTH_M: f32 = 0.004;
const BEAM_PX: [u32; 2] = [8, 256];
/// The dot where it ends: its width, and its picture.
pub const DOT_WIDTH_M: f32 = 0.016;
const DOT_PX: u32 = 64;
/// Above the panel and the watch, under nothing of the overlay's.
const SORT_ORDER: u32 = 30;

/// A laser to show this turn.
#[derive(Clone, Copy, Debug)]
pub struct Laser {
    /// Its controller (the beam rides it) and that controller's pose.
    pub device: u32,
    pub grip: Matrix34,
    /// Its tip (where it starts, pointing along its −Z), the eyes, where it ends and the face it ends on.
    pub tip: Matrix34,
    pub eyes: V3,
    pub end: V3,
    pub surface: Matrix34,
    /// Its trigger is held (the dot shrinks a little).
    pub pressed: bool,
    /// A finger is there itself, this far in front of the face: no beam, and a dot that closes in on where it touches.
    pub finger: Option<f32>,
}

/// What a laser's overlays hold: what SteamVR took of what it was told. None where it refused all it was told (it is
/// told again at the next turn, even with nothing moved: review of nightly.64, R8, a refused pose was taken for sent, and a
/// still hand left the dot where it was until it moved again).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    device: u32,
    beam: Option<Matrix34>,
    /// The dot's pose where it is told (sent again only when it moved by more than a fifth of a millimetre or turned: a
    /// still hand pointing at a still panel tells SteamVR nothing).
    dot: Option<Matrix34>,
    aspect: Option<f32>,
    /// How wide the dot was told to be, and whether the beam shows.
    dot_width: f32,
    beam_shown: bool,
}

/// What an overlay holds after a turn: `wanted` if it was told and took it, what it held before otherwise.
fn held<T: Copy>(before: Option<T>, wanted: T, told: Option<Result<(), i32>>) -> Option<T> {
    match told {
        Some(Ok(())) => Some(wanted),
        _ => before,
    }
}

pub struct Lasers {
    beams: [vr::OverlayHandle; 2],
    dots: [vr::OverlayHandle; 2],
    shown: [Option<Shown>; 2],
    /// The accent colour last painted onto the SteamVR beam and dot overlays (repainted at once when Settings › Appearance changes).
    painted_accent: Option<Color32>,
    /// What the dots are told in: what they point at stands in it.
    dots_on: On,
}

impl Lasers {
    fn create_handles(slots: &dyn crate::overlay::slots::Slots, key: &str) -> Result<([vr::OverlayHandle; 2], [vr::OverlayHandle; 2]), (&'static str, i32)> {
        let mut beams = [0; 2];
        let mut dots = [0; 2];
        let mut created = Vec::with_capacity(4);
        let rollback = |created: Vec<vr::OverlayHandle>| {
            for h in created {
                let _ = slots.destroy(h);
            }
        };
        for (i, side) in ["left", "right"].into_iter().enumerate() {
            match crate::overlay::slots::create(slots, &format!("{key}.laser.{side}"), &format!("Orbiters laser ({side} hand)")) { // i18n: not shown (a name for SteamVR)
                Ok(h) => {
                    beams[i] = h;
                    created.push(h);
                }
                Err(code) => {
                    rollback(created);
                    return Err(("laser: SteamVR overlay error", code)); // i18n: not shown (diagnostics)
                }
            }
            match crate::overlay::slots::create(slots, &format!("{key}.laser-dot.{side}"), &format!("Orbiters laser's dot ({side} hand)")) { // i18n: not shown (a name for SteamVR)
                Ok(h) => {
                    dots[i] = h;
                    created.push(h);
                }
                Err(code) => {
                    rollback(created);
                    return Err(("laser dot: SteamVR overlay error", code)); // i18n: not shown (diagnostics)
                }
            }
        }
        Ok((beams, dots))
    }

    pub fn new(overlay: &vr::Overlay, key: &str) -> anyhow::Result<Self> {
        let (beams, dots) = Self::create_handles(overlay, key).map_err(|(what, code)| crate::overlay::slots::failed(what, code))?;
        for i in 0..2 {
            let _ = overlay.set_width_in_meters(beams[i], BEAM_WIDTH_M);
            let _ = overlay.set_width_in_meters(dots[i], DOT_WIDTH_M);
            for h in [beams[i], dots[i]] {
                let _ = overlay.set_flag(h, overlay_flag::IS_PREMULTIPLIED, true);
                let _ = overlay.set_sort_order(h, SORT_ORDER);
            }
        }
        Ok(Self { beams, dots, shown: [None; 2], painted_accent: None, dots_on: On::Standing })
    }

    /// What the lasers point at stands in the person's room (`overlay::room`), or wherever `on` says: the dots go with it.
    pub(in crate::overlay) fn dots_on(&mut self, on: On) {
        if !self.dots_on.like(&on) {
            self.shown.iter_mut().flatten().for_each(|s| s.dot = None);
        }
        self.dots_on = on;
    }

    pub fn destroy(&self, overlay: &vr::Overlay) {
        for h in self.beams.into_iter().chain(self.dots) {
            let _ = overlay.destroy(h);
        }
    }

    pub(in crate::overlay) fn destroy_with(&self, overlay: &vr::Overlay, presenter: &mut Presenter) {
        for h in self.beams.into_iter().chain(self.dots) {
            let _ = overlay.hide(h);
            let _ = overlay.destroy(h);
            presenter.forget(h);
        }
    }

    /// Shows hand `hand`'s laser as `laser` says, or hides it.
    pub(in crate::overlay) fn update(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, hand: usize, laser: Option<Laser>) {
        let Some(laser) = laser else {
            if self.shown[hand].take().is_some() {
                let _ = overlay.hide(self.beams[hand]);
                let _ = overlay.hide(self.dots[hand]);
            }
            return;
        };
        let accent = theme::accent();
        if self.painted_accent != Some(accent) {
            self.painted_accent = Some(accent);
            self.paint(overlay, presenter, accent);
        }
        // The beam in its controller's space, from the tip to the end.
        let to_controller = space::inverse(&laser.grip);
        let tip = space::compose(&to_controller, &laser.tip);
        let length = space::length(space::sub(laser.end, space::position(&laser.tip))).max(0.01);
        let beam = space::beam(&tip, length, space::apply(&to_controller, laser.eyes));
        let aspect = beam_aspect(length);
        let was = self.shown[hand];
        // Only what moved enough goes to SteamVR (the last sent is what the next is measured against).
        // The beam's pose is of its controller: of another controller, what it held is nothing.
        let beam_was = was.filter(|w| w.device == laser.device).and_then(|w| w.beam);
        let send_beam = beam_was.is_none_or(|w| !space::near(&beam, &w, 0.001, 0.0005));
        let beam_told = send_beam.then(|| overlay.set_transform_device_relative(self.beams[hand], laser.device, &beam));
        let aspect_was = was.and_then(|w| w.aspect);
        let send_aspect = aspect_was.is_none_or(|w| (w / aspect - 1.0).abs() > 0.01);
        let aspect_told = send_aspect.then(|| overlay.set_texel_aspect(self.beams[hand], aspect));
        let dot_width = match laser.finger {
            Some(gap) => crate::overlay::fingers::dot_width(gap),
            None if laser.pressed => DOT_WIDTH_M * 0.75,
            None => DOT_WIDTH_M,
        };
        // (By half a millimetre at least: a finger comes in over some ten turns.)
        let dot_width = was.map(|w| w.dot_width).filter(|w| (w - dot_width).abs() < 0.0005 && laser.finger.is_some()).unwrap_or(dot_width);
        if was.is_none_or(|w| w.dot_width != dot_width) {
            let _ = overlay.set_width_in_meters(self.dots[hand], dot_width);
        }
        // The dot flat on the face it ends on, a little in front of it (on the eyes' side).
        let normal = space::axis(&laser.surface, 2);
        let side = if space::dot(space::sub(laser.eyes, laser.end), normal) >= 0.0 { 1.0 } else { -1.0 };
        let mut dot = laser.surface;
        let at = space::add(laser.end, space::scale(normal, 0.002 * side));
        (0..3).for_each(|i| dot.m[i][3] = at[i]);
        let dot = self.dots_on.told(&dot);
        let dot_told = sends_dot(was.as_ref(), &dot).then(|| self.dots_on.tell(overlay, self.dots[hand], &dot));
        let beam_shown = laser.finger.is_none();
        if was.is_some_and(|w| w.beam_shown) != beam_shown {
            let _ = if beam_shown { overlay.show(self.beams[hand]) } else { overlay.hide(self.beams[hand]) };
        }
        if was.is_none() {
            let _ = overlay.show(self.dots[hand]);
        }
        let beam = held(beam_was, beam, beam_told);
        let aspect = held(aspect_was, aspect, aspect_told);
        let dot = held(was.and_then(|w| w.dot), dot, dot_told);
        self.shown[hand] = Some(Shown { device: laser.device, beam, dot, aspect, dot_width, beam_shown });
    }

    /// The beam's and the dot's pictures, the same for both hands, painted whenever the accent changes.
    fn paint(&self, overlay: &vr::Overlay, presenter: &mut Presenter, accent: Color32) {
        let mut beam = Canvas::new(BEAM_PX[0], BEAM_PX[1]);
        let pixels = beam.paint(0.0, |p| paint_beam_in(p, accent)).to_vec();
        let mut dot = Canvas::new(DOT_PX, DOT_PX);
        let dot_pixels = dot.paint(0.0, |p| paint_dot_in(p, accent)).to_vec();
        for hand in 0..2 {
            presenter.show(overlay, self.beams[hand], &pixels, BEAM_PX[0], BEAM_PX[1]);
            presenter.show(overlay, self.dots[hand], &dot_pixels, DOT_PX, DOT_PX);
        }
    }
}

/// Whether the dot's pose `dot` goes to SteamVR, given what it was last told.
fn sends_dot(was: Option<&Shown>, dot: &Matrix34) -> bool {
    was.and_then(|w| w.dot).is_none_or(|held| !space::near(dot, &held, 0.0002, 0.00001))
}

/// The texel aspect that stretches the beam's picture to `length` metres at its width.
pub fn beam_aspect(length: f32) -> f32 {
    BEAM_PX[1] as f32 * BEAM_WIDTH_M / (BEAM_PX[0] as f32 * length.max(0.01))
}

/// The beam: the accent, brightest at the hand (the picture's bottom) and fainter towards where it points, a soft
/// glow about a bright core.
pub fn paint_beam(p: &egui::Painter) {
    paint_beam_in(p, theme::accent());
}

/// [`paint_beam`] in an explicit `accent` colour.
pub fn paint_beam_in(p: &egui::Painter, accent: Color32) {
    let (w, h) = (BEAM_PX[0] as f32, BEAM_PX[1] as f32);
    let strip = |x0: f32, x1: f32, far: f32, near: f32| {
        let mut mesh = egui::Mesh::default();
        let (top, bottom) = (theme::alpha(accent, far), theme::alpha(accent, near));
        mesh.colored_vertex(pos2(x0, 0.0), top);
        mesh.colored_vertex(pos2(x1, 0.0), top);
        mesh.colored_vertex(pos2(x1, h), bottom);
        mesh.colored_vertex(pos2(x0, h), bottom);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(egui::Shape::mesh(mesh));
    };
    strip(0.0, w, 0.08, 0.3);
    strip(w * 0.25, w * 0.75, 0.35, 0.95);
}

/// The dot: filled with the accent colour, with a dark outline and soft shadow matching the desktop overlay cursor.
pub fn paint_dot(p: &egui::Painter) {
    paint_dot_in(p, theme::accent());
}

/// [`paint_dot`] in an explicit `accent` colour.
pub fn paint_dot_in(p: &egui::Painter, accent: Color32) {
    let c = DOT_PX as f32 / 2.0;
    let rect = Rect::from_center_size(pos2(c, c), vec2(DOT_PX as f32, DOT_PX as f32));
    // Soft dark outer shadow, bold dark outline, solid accent fill (matching VRChat's cursor style).
    p.circle_filled(rect.center(), c - 2.0, Color32::from_black_alpha(70));
    p.circle_filled(rect.center(), c - 5.0, Color32::from_rgba_unmultiplied(14, 18, 24, 235));
    p.circle_filled(rect.center(), c - 9.0, accent);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_dot_is_not_sent_again() {
        let mut dot = Matrix34 { m: [[1.0, 0.0, 0.0, 0.1], [0.0, 1.0, 0.0, 1.2], [0.0, 0.0, 1.0, -0.5]] };
        assert!(sends_dot(None, &dot), "the first pose is sent");
        let shown = Shown { device: 1, beam: Some(dot), dot: Some(dot), aspect: Some(1.0), dot_width: DOT_WIDTH_M, beam_shown: true };
        assert!(!sends_dot(Some(&shown), &dot), "the same pose is not sent again");
        dot.m[0][3] += 0.0001;
        assert!(!sends_dot(Some(&shown), &dot), "a tenth of a millimetre is not sent");
        dot.m[0][3] += 0.0005;
        assert!(sends_dot(Some(&shown), &dot), "a moved dot is sent");
    }

    /// Review of nightly.64, R8: SteamVR refuses the dot's new pose once, and the hand stays still: the same pose is told again at the next turn (it
    /// was taken for sent, and nothing went until the hand moved again); once taken, it is not told again.
    #[test]
    fn a_refused_dot_is_told_again_with_the_hand_still() {
        let old = Matrix34 { m: [[1.0, 0.0, 0.0, 0.1], [0.0, 1.0, 0.0, 1.2], [0.0, 0.0, 1.0, -0.5]] };
        let mut new = old;
        new.m[1][3] += 0.05;
        let mut shown = Shown { device: 1, beam: Some(old), dot: Some(old), aspect: Some(1.0), dot_width: DOT_WIDTH_M, beam_shown: true };
        assert!(sends_dot(Some(&shown), &new));
        shown.dot = held(shown.dot, new, Some(Err(10)));
        assert_eq!(shown.dot, Some(old), "refused: SteamVR still holds the old pose");
        assert!(sends_dot(Some(&shown), &new), "the same pose, told again");
        shown.dot = held(shown.dot, new, Some(Ok(())));
        assert!(!sends_dot(Some(&shown), &new), "taken: not told again");
        // Refused at its first placement: nothing is held, and it is told again.
        let first = Shown { dot: held(None, new, Some(Err(10))), ..shown };
        assert_eq!(first.dot, None);
        assert!(sends_dot(Some(&first), &new));
        // Not told this turn: what was held stays.
        assert_eq!(held(Some(old), new, None), Some(old));
    }

    #[test]
    fn the_beam_stretches_to_its_length() {
        // The overlay's height is its width × the picture's height / width / the texel aspect.
        for length in [0.05, 0.3, 1.0, 2.5] {
            let height = BEAM_WIDTH_M * BEAM_PX[1] as f32 / BEAM_PX[0] as f32 / beam_aspect(length);
            assert!((height - length).abs() < 1e-5, "{length}: {height}");
        }
        assert!(beam_aspect(0.0).is_finite());
    }

    #[test]
    fn its_pictures_paint() {
        let mut beam = Canvas::new(BEAM_PX[0], BEAM_PX[1]);
        let px = beam.paint(0.0, paint_beam).to_vec();
        let alpha = |x: u32, y: u32| px[((y * BEAM_PX[0] + x) * 4 + 3) as usize];
        assert!(alpha(4, BEAM_PX[1] - 2) > alpha(4, 1), "brighter at the hand");
        assert!(alpha(4, 128) > alpha(0, 128), "a core in a glow");
        let mut dot = Canvas::new(DOT_PX, DOT_PX);
        let px = dot.paint(0.0, paint_dot).to_vec();
        assert_eq!(px[((32 * DOT_PX + 32) * 4 + 3) as usize], 255, "opaque in its middle");
        assert_eq!(px[3], 0, "round: clear in its corner");

        // Changing accent updates dot pixels immediately.
        let pink = Color32::from_rgb(237, 145, 190);
        let blue = Color32::from_rgb(72, 200, 255);
        let p1 = dot.paint(0.0, |p| paint_dot_in(p, pink)).to_vec();
        let p2 = dot.paint(0.0, |p| paint_dot_in(p, blue)).to_vec();
        let mid = ((32 * DOT_PX + 32) * 4) as usize;
        assert_eq!(&p1[mid..mid + 4], &[237, 145, 190, 255]);
        assert_eq!(&p2[mid..mid + 4], &[72, 200, 255, 255]);
    }

    /// N27: partial creation failure (e.g. SteamVR overlay limit exceeded / error 13 on laser dot) must roll back
    /// every already-created handle so zero keys/slots leak, and stale `KeyInUse` keys in this process are reclaimed.
    #[test]
    fn laser_creation_rolls_back_partial_failure_and_reclaims_stale_keys() {
        use crate::overlay::slots::{fake, Slots, LIMIT_EXCEEDED};
        use std::cell::RefCell;

        let world = RefCell::new(fake::World::default());
        let other = fake::Process { world: &world, id: 1 };
        let ours = fake::Process { world: &world, id: 2 };
        // Leave only 1, 2, or 3 slots free (fewer than the 4 overlays Lasers needs).
        for free in [0, 1, 2, 3] {
            world.borrow_mut().overlays.clear();
            other.take(fake::ALL - free);
            let err = Lasers::create_handles(&ours, "cc.orbiters.desktop.translate.screen").unwrap_err();
            assert_eq!(err.1, LIMIT_EXCEEDED);
            assert!(ours.keys().is_empty(), "with {free} free slots, partial creation must leak zero overlays");
            assert_eq!(world.borrow().free(), free, "all temporary handles returned to SteamVR");
        }

        // With room available, stale keys left behind by this process are reclaimed cleanly without KeyInUse.
        world.borrow_mut().overlays.clear();
        let _ = ours.create("cc.orbiters.desktop.translate.screen.laser-dot.left", "stale");
        let (beams, dots) = Lasers::create_handles(&ours, "cc.orbiters.desktop.translate.screen").expect("reclaims stale key");
        assert_eq!(ours.keys().len(), 4);
        for h in beams.into_iter().chain(dots) {
            ours.destroy(h).unwrap();
        }
        assert!(ours.keys().is_empty());

        // Repeated open/close cycles never leak or collide.
        for _ in 0..5 {
            let (beams, dots) = Lasers::create_handles(&ours, "cc.orbiters.desktop.translate.screen").unwrap();
            assert_eq!(ours.keys().len(), 4);
            for h in beams.into_iter().chain(dots) {
                ours.destroy(h).unwrap();
            }
            assert!(ours.keys().is_empty());
        }
    }
}
