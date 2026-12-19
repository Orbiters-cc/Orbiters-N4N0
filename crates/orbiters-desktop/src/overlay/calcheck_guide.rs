//! The calibration check's guide in the headset (batch 1227): while a recording runs, a card under the view says which of the seven
//! motions to do now, how fast, and for how long ([`crate::calcheck::motions`]); each change of step is written to the recording, so
//! the scorer judges each motion apart. Gone when the recording ends.

use crate::calcheck::motions::{self, Motion};
use crate::overlay::{Canvas, Presenter};
use orbiters_i18n::tr;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};

/// The card's pixels and size: 45 cm wide a metre from the eyes (about 25 degrees of the view), small enough to read at a glance and
/// to leave the camera's panel and its tools in view.
const PX: [u32; 2] = [960, 300];
const CARD_M: f32 = 0.45;
const CARD_AT_M: f32 = 1.0;
/// Above our menus, under the quit veil.
const ORDER: u32 = 900;

pub use place::{keep_clear_points, Placing};

/// Where the card lies (round 5 of batch 1227: a card in the middle of the view lay over the held panel and hid VRChat's marks).
/// It rides the head without its roll, at one of a few places of the view, and never where the camera's panel and our tools are seen
/// from the eyes: low in the middle first, then low or level on the side away from the panel, then above; a place stays while it is
/// still clear, and the card glides to a new one (snapping when the glide would cross the panel).
pub mod place {
    use orbiters_openvr::Matrix34;

    type V3 = [f32; 3];

    /// The camera tools' reach from the panel's middle, in its units: our tiles' far edge on either side (`TILES_REACH`, with room for
    /// their sheets' shadow) and the fiducials' rings above and below.
    pub const KEEP_CLEAR_UNITS: [f32; 2] = [crate::overlay::orbit::camera_track::TILES_REACH + 24.0, 170.0];
    /// The clear angle kept between the card and the panel's region, in degrees; a place already taken stays down to half of it.
    pub const MARGIN_DEG: f32 = 4.0;
    /// How fast the card glides to a new place (seconds to cover about two thirds of the way).
    pub const GLIDE_S: f32 = 0.2;
    /// The places, as degrees right and up in a level head frame, the side away from the panel first (`away` turns them).
    const SPOTS: [[f32; 2]; 8] = [[0.0, -24.0], [32.0, -16.0], [36.0, 6.0], [0.0, 24.0], [52.0, -22.0], [-32.0, -16.0], [-36.0, 6.0], [-52.0, -22.0]];

    fn sub(a: V3, b: V3) -> V3 {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }
    fn dot(a: V3, b: V3) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    fn cross(a: V3, b: V3) -> V3 {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    }
    fn unit(a: V3) -> V3 {
        let n = dot(a, a).sqrt().max(1e-9);
        a.map(|c| c / n)
    }
    fn column(m: &Matrix34, k: usize) -> V3 {
        [m.m[0][k], m.m[1][k], m.m[2][k]]
    }

    /// The eyes and a level head frame: the head's forward, its right kept level (no roll), and its up.
    #[derive(Clone, Copy, Debug)]
    pub struct Look {
        eye: V3,
        forward: V3,
        right: V3,
        up: V3,
    }

    impl Look {
        pub fn of(head: &Matrix34) -> Self {
            let forward = unit(column(head, 2).map(|c| -c));
            let level = cross(forward, [0.0, 1.0, 0.0]);
            let right = if dot(level, level) > 1e-4 { unit(level) } else { unit(column(head, 0)) };
            Self { eye: column(head, 3), forward, right, up: cross(right, forward) }
        }

        /// Where a point of the room is seen: degrees right and up.
        pub fn angles(&self, p: V3) -> [f32; 2] {
            let v = sub(p, self.eye);
            let (x, y, z) = (dot(v, self.right), dot(v, self.up), dot(v, self.forward));
            [x.atan2(z).to_degrees(), y.atan2(x.hypot(z)).to_degrees()]
        }

        fn toward(&self, at: [f32; 2]) -> V3 {
            let (sa, ca) = at[0].to_radians().sin_cos();
            let (se, ce) = at[1].to_radians().sin_cos();
            (0..3).map(|i| ce * (ca * self.forward[i] + sa * self.right[i]) + se * self.up[i]).collect::<Vec<_>>().try_into().unwrap_or([0.0; 3])
        }
    }

    /// The card's half extent as seen, in degrees across and up.
    pub fn card_half_deg() -> [f32; 2] {
        let high = super::CARD_M * super::PX[1] as f32 / super::PX[0] as f32;
        [(super::CARD_M / 2.0).atan2(super::CARD_AT_M).to_degrees(), (high / 2.0).atan2(super::CARD_AT_M).to_degrees()]
    }

    /// The panel and our tools round it in the room: the corners and the edges' middles of the region they take, for the camera tools'
    /// plane (`frame`, `unit` metres a panel unit).
    pub fn keep_clear_points(frame: &Matrix34, unit: f32) -> [V3; 8] {
        let [w, h] = KEEP_CLEAR_UNITS;
        [[-w, -h], [0.0, -h], [w, -h], [w, 0.0], [w, h], [0.0, h], [-w, h], [-w, 0.0]].map(|at| crate::overlay::orbit::camera_reposition::on_panel(frame, unit, at))
    }

    /// The region as seen: least and most degrees across, then up. A point behind the eyes widens it to the whole width (nothing
    /// can be placed round a panel the eyes are inside of).
    pub fn region(look: &Look, points: &[V3]) -> Option<[f32; 4]> {
        let mut out = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
        for p in points {
            let a = look.angles(*p);
            let behind = dot(sub(*p, look.eye), look.forward) <= 0.02;
            out = [out[0].min(if behind { -180.0 } else { a[0] }), out[1].max(if behind { 180.0 } else { a[0] }), out[2].min(a[1]), out[3].max(a[1])];
        }
        (!points.is_empty()).then_some(out)
    }

    /// How far apart the card at `at` and the region are, in degrees: the larger of the gaps across and up (below 0: they overlap).
    pub fn gap(at: [f32; 2], region: Option<[f32; 4]>) -> f32 {
        let Some(r) = region else { return f32::MAX };
        let h = card_half_deg();
        let across = (r[0] - (at[0] + h[0])).max((at[0] - h[0]) - r[1]);
        let up = (r[2] - (at[1] + h[1])).max((at[1] - h[1]) - r[3]);
        across.max(up)
    }

    /// The place to lie at: the one taken while it stays clear, else the first clear one (the side away from the panel first), else
    /// the least covered.
    pub fn choose(region: Option<[f32; 4]>, was: Option<[f32; 2]>) -> [f32; 2] {
        if let Some(was) = was.filter(|w| gap(*w, region) >= MARGIN_DEG / 2.0) {
            return was;
        }
        let away = match region {
            Some(r) if (r[0] + r[1]) / 2.0 > 0.0 => -1.0,
            _ => 1.0,
        };
        let spots = SPOTS.map(|s| [s[0] * away, s[1]]);
        spots.iter().copied().find(|s| gap(*s, region) >= MARGIN_DEG).unwrap_or_else(|| spots.iter().copied().fold(spots[0], |best, s| if gap(s, region) > gap(best, region) { s } else { best }))
    }

    /// The card's pose at `at` of the view: [`super::CARD_AT_M`] from the eyes, facing them, upright.
    pub fn pose(look: &Look, at: [f32; 2]) -> Matrix34 {
        let d = look.toward(at);
        let p = [0, 1, 2].map(|i| look.eye[i] + d[i] * super::CARD_AT_M);
        let z = d.map(|c| -c);
        let side = cross(look.up, z);
        let x = if dot(side, side) > 1e-6 { unit(side) } else { look.right };
        let y = cross(z, x);
        Matrix34 { m: [[x[0], y[0], z[0], p[0]], [x[1], y[1], z[1], p[1]], [x[2], y[2], z[2], p[2]]] }
    }

    /// The card's place over the turns: where it is aimed, and where it shows while gliding there.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct Placing {
        pub aimed: Option<[f32; 2]>,
        pub shown: Option<[f32; 2]>,
    }

    impl Placing {
        /// One turn, `dt` seconds after the last: the place chosen for the region seen now, and where the card shows.
        pub fn step(&mut self, region: Option<[f32; 4]>, dt: f32) -> [f32; 2] {
            let aimed = choose(region, self.aimed);
            self.aimed = Some(aimed);
            let k = 1.0 - (-dt.max(0.0) / GLIDE_S).exp();
            let shown = match self.shown {
                Some(s) => [s[0] + (aimed[0] - s[0]) * k, s[1] + (aimed[1] - s[1]) * k],
                None => aimed,
            };
            // A glide never crosses the panel: where the way would cover it, the card is at its new place at once.
            let shown = if gap(shown, region) < 0.0 { aimed } else { shown };
            self.shown = Some(shown);
            shown
        }
    }
}

/// What the card says: the step's motion and speed, its number of the seven, the seconds left in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Said {
    pub motion: Motion,
    pub fast: bool,
    pub seconds_left: u32,
}

impl Said {
    pub fn at(elapsed: f32) -> Self {
        let (motion, fast, left) = motions::step_at(elapsed);
        Self { motion, fast, seconds_left: left.ceil().max(0.0) as u32 }
    }
}

/// The card painted.
pub fn paint(ui: &mut egui::Ui, rect: egui::Rect, said: &Said) {
    use egui::{pos2, Align2};
    use orbiters_ui::theme::{self, Txt};
    use orbiters_ui::widgets;
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 32.0, theme::ink_950());
    let left = rect.left() + 44.0;
    let right = rect.right() - 44.0;
    // The step and the seconds left on one line, small; then the motion and its speed; then what to do.
    let step = if said.motion == Motion::Ready {
        tr("Calibration check").to_string()
    } else {
        orbiters_i18n::tr!("Calibration check · {n} of 7", n = said.motion as u8)
    };
    widgets::text(&p, pos2(left, rect.top() + 46.0), Align2::LEFT_CENTER, &Txt::new(step, 24.0).color(theme::fg_3()));
    widgets::text(&p, pos2(right, rect.top() + 46.0), Align2::RIGHT_CENTER, &Txt::new(orbiters_i18n::tr!("{s} s", s = said.seconds_left), 24.0).color(theme::fg_3()));
    let title = if said.motion == Motion::Ready {
        said.motion.name().to_string()
    } else {
        let speed = if said.fast { tr("Fast") } else { tr("Slowly") };
        format!("{} · {speed}", said.motion.name())
    };
    let font = egui::FontId::proportional(40.0);
    let title = p.layout(title, font, if said.fast { theme::accent() } else { theme::fg() }, right - left);
    p.galley(pos2(left, rect.top() + 78.0), title.clone(), theme::fg());
    let y = rect.top() + 78.0 + title.size().y + 14.0;
    let galley = p.layout(said.motion.line().to_string(), egui::FontId::proportional(28.0), theme::fg_2(), right - left);
    p.galley(pos2(left, y), galley, theme::fg_2());
    // Where the two minutes are: each motion slowly then fast, the ones done dim, the one now in the accent.
    let steps = Motion::SEVEN.len() * 2;
    let now = (said.motion != Motion::Ready).then(|| (said.motion as usize - 1) * 2 + usize::from(said.fast));
    let gap = 6.0;
    let width = (right - left - gap * (steps - 1) as f32) / steps as f32;
    for k in 0..steps {
        let x = left + k as f32 * (width + gap);
        let bar = egui::Rect::from_min_size(pos2(x, rect.bottom() - 36.0), egui::vec2(width, 6.0));
        let colour = match now {
            Some(n) if k == n => theme::accent(),
            Some(n) if k < n => theme::alpha(theme::fg(), 0.45),
            _ => theme::alpha(theme::fg(), 0.12),
        };
        p.rect_filled(bar, 3.0, colour);
    }
}

/// The card's picture for a step, premultiplied, and its half width and height in metres (the screenshots' view of it).
#[cfg_attr(not(test), allow(dead_code))]
pub fn card_picture(said: &Said) -> (Vec<u8>, [u32; 2], [f32; 2]) {
    let mut canvas = Canvas::new(PX[0], PX[1]);
    let size = egui::vec2(PX[0] as f32, PX[1] as f32);
    canvas.paint_ui(0.0, |ui| paint(ui, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), size), said));
    (canvas.pixels().to_vec(), PX, [CARD_M / 2.0, CARD_M * PX[1] as f32 / PX[0] as f32 / 2.0])
}

struct Made {
    card: vr::OverlayHandle,
    canvas: Canvas,
    presented: crate::overlay::presented::Presented,
    said: Option<Said>,
    placing: Placing,
    /// The last turn placed, and the card's pose then (what the differential looks count as covering).
    placed: Option<(std::time::Instant, Matrix34)>,
    shown: bool,
}

/// The guide's card, made at a recording's start and given back at its end.
#[derive(Default)]
pub struct Guide {
    made: Option<Made>,
    refused: bool,
}

impl Guide {
    /// Where the card lies now, and its half width and height in metres: what our own parts cover of VRChat's picture.
    pub fn cover(&self) -> Option<(Matrix34, [f32; 2])> {
        let made = self.made.as_ref().filter(|m| m.shown)?;
        let (_, pose) = made.placed?;
        Some((pose, [CARD_M / 2.0, CARD_M * PX[1] as f32 / PX[0] as f32 / 2.0]))
    }

    /// Each turn: `elapsed` seconds into the recording that runs (none: no recording, nothing shown), the head now, and the camera
    /// tools' region in the room (none: not shown), which the card keeps clear of.
    pub(in crate::overlay) fn turn(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, elapsed: Option<f32>, head: Option<Matrix34>, clear: Option<&[[f32; 3]]>, time: f64) {
        let Some(elapsed) = elapsed else {
            self.refused = false;
            if let Some(made) = self.made.take() {
                let _ = overlay.destroy(made.card);
                presenter.forget(made.card);
            }
            return;
        };
        if self.made.is_none() && !self.refused {
            match crate::overlay::slots::create(overlay, &format!("{}.calibration-guide", crate::overlay::KEY), "Orbiters calibration check") { // i18n: not shown (a name for SteamVR)
                Ok(card) => {
                    let _ = overlay.set_width_in_meters(card, CARD_M);
                    let _ = overlay.set_sort_order(card, ORDER);
                    let _ = overlay.set_flag(card, overlay_flag::IS_PREMULTIPLIED, true);
                    self.made = Some(Made { card, canvas: Canvas::new(PX[0], PX[1]), presented: Default::default(), said: None, placing: Placing::default(), placed: None, shown: false });
                }
                Err(code) => {
                    self.refused = true;
                    crate::overlay::vr_log::line(&format!("calibration check: SteamVR would not make the guide's card ({code})")); // i18n: not shown (a log's line)
                }
            }
        }
        let Some(made) = self.made.as_mut() else { return };
        // Placed each turn the head is known: in the room, clear of the panel and our tools as the eyes see them.
        if let Some(head) = head {
            let now = std::time::Instant::now();
            let dt = made.placed.map_or(0.0, |(at, _)| now.duration_since(at).as_secs_f32().min(0.2));
            let look = place::Look::of(&head);
            let at = made.placing.step(clear.and_then(|c| place::region(&look, c)), dt);
            let pose = place::pose(&look, at);
            let _ = overlay.set_transform_absolute(made.card, &pose);
            made.placed = Some((now, pose));
        }
        let said = Said::at(elapsed);
        if made.said == Some(said) || made.placed.is_none() {
            return;
        }
        let step_changed = made.said.is_none_or(|s| (s.motion, s.fast) != (said.motion, said.fast));
        if step_changed {
            crate::calcheck::push(crate::calcheck::Rec::Step { t: crate::calcheck::now(), motion: said.motion as u8, fast: said.fast });
        }
        let first = made.said.is_none();
        made.said = Some(said);
        let size = egui::vec2(PX[0] as f32, PX[1] as f32);
        made.canvas.paint_ui(time, |ui| paint(ui, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), size), &said));
        let damage = made.canvas.damage();
        let card = made.card;
        made.presented.hand_over(damage, std::time::Instant::now(), |r| presenter.show_part(overlay, card, made.canvas.pixels(), PX[0], PX[1], r));
        if first {
            let _ = overlay.show(card);
            made.shown = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_i18n::{in_language, Language};

    /// Every motion's name and line, the speeds and the card's own words are said in each language (nothing left in English).
    #[test]
    fn the_guide_says_everything_in_each_language() {
        let english: Vec<String> = [Motion::Ready].into_iter().chain(Motion::SEVEN).flat_map(|m| [m.name().to_string(), m.line().to_string()]).chain([tr("Fast").to_string(), tr("Slowly").to_string(), tr("Calibration check").to_string()]).collect();
        for language in Language::TRANSLATED {
            in_language(language, || {
                let said: Vec<String> = [Motion::Ready].into_iter().chain(Motion::SEVEN).flat_map(|m| [m.name().to_string(), m.line().to_string()]).chain([tr("Fast").to_string(), tr("Slowly").to_string(), tr("Calibration check").to_string()]).collect();
                for (e, s) in english.iter().zip(&said) {
                    assert_ne!(e, s, "{e} in {language:?}");
                }
                assert!(!orbiters_i18n::tr!("Calibration check · {n} of 7", n = 3).contains("Calibration check"));
            });
        }
    }

    /// The card changes only when its step or its seconds do: one paint a second at most.
    #[test]
    fn the_card_repaints_once_a_second() {
        assert_eq!(Said::at(10.2), Said::at(10.9));
        assert_ne!(Said::at(10.2), Said::at(11.2));
        assert_eq!(Said::at(0.5).motion, Motion::Ready);
        assert_eq!(Said::at(8.5), Said { motion: Motion::WristRoll, fast: false, seconds_left: 8 });
        assert_eq!(Said::at(16.5).fast, true);
    }

    fn unit_m() -> f32 {
        crate::overlay::orbit::camera_track::PANEL_M / crate::overlay::orbit::camera_track::PANEL_SIZE[0]
    }

    fn half_m() -> [f32; 2] {
        [CARD_M / 2.0, CARD_M * PX[1] as f32 / PX[0] as f32 / 2.0]
    }

    /// An eye of the head, 32 mm to its side.
    fn eye(head: &Matrix34, side: f32) -> Matrix34 {
        crate::overlay::orbit::camera_reckon::then(head, &Matrix34 { m: [[1.0, 0.0, 0.0, side * 0.032], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] })
    }

    /// The card as it lay before (head-locked, 60 cm wide in the middle 25 cm under the eyes at 1.05 m).
    fn card_before(head: &Matrix34) -> (Matrix34, [f32; 2]) {
        let (s, c) = 13f32.to_radians().sin_cos();
        let under = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, -0.25], [0.0, s, c, -1.05]] };
        (crate::overlay::orbit::camera_reckon::then(head, &under), [0.3, 0.3 * PX[1] as f32 / PX[0] as f32])
    }

    /// The placement rule at the seven motions' poses, slowly and fast, every 90th of a second as the overlay turns: the card's
    /// region as seen never overlaps the camera panel's and our tools' (glides included), and from either eye no mark of VRChat's
    /// panel lies under it. The card stays readable: a metre away, at most 52 degrees aside.
    #[test]
    fn the_card_never_covers_the_camera_panel_or_its_tools() {
        let dt = 1.0 / 90.0;
        for motion in Motion::SEVEN {
            for fast in [false, true] {
                let mut placing = Placing::default();
                let mut least = f32::MAX;
                let mut places = std::collections::BTreeSet::new();
                for k in 0..(motions::EACH_S / dt) as usize {
                    let m = motions::at(motion, fast, k as f32 * dt);
                    let (head, frame) = (m.head.matrix(), m.panel.matrix());
                    let look = place::Look::of(&head);
                    let region = place::region(&look, &keep_clear_points(&frame, unit_m()));
                    let shown = placing.step(region, dt);
                    let gap = place::gap(shown, region);
                    assert!(gap > 0.0, "{motion:?} fast {fast} at {:.2} s: the card at {shown:?} overlaps {region:?}", k as f32 * dt);
                    assert!(shown[0].abs() <= 52.0 && shown[1].abs() <= 24.0, "{shown:?}");
                    least = least.min(gap);
                    places.insert((shown[0] as i32, shown[1] as i32));
                    let card = place::pose(&look, shown);
                    for side in [-1.0, 1.0] {
                        assert_eq!(crate::calcheck::diff::marks_covered(&eye(&head, side), &frame, unit_m(), Some(&(card, half_m()))), 0, "{motion:?} fast {fast}");
                    }
                }
                println!("{:>12} {:5}: least gap {least:5.1} deg, {} places shown", motion.key(), if fast { "fast" } else { "slow" }, places.len()); // i18n: not shown (a test's output)
            }
        }
    }

    /// Where the panel is held as the motions start, the card lies low in the middle of the view, facing the eyes and upright.
    #[test]
    fn the_card_lies_low_in_the_middle_when_that_is_clear() {
        let m = motions::at(Motion::WristRoll, false, 0.0);
        let look = place::Look::of(&m.head.matrix());
        let region = place::region(&look, &keep_clear_points(&m.panel.matrix(), unit_m()));
        let mut placing = Placing::default();
        assert_eq!(placing.step(region, 0.0), [0.0, -24.0]);
        let pose = place::pose(&look, [0.0, -24.0]);
        // Upright: its right stays level; it faces the eyes from a metre.
        assert!(pose.m[1][0].abs() < 1e-4, "{pose:?}");
        let to_eye = [0, 1, 2].map(|i| m.head.p[i] - pose.m[i][3]);
        let d = to_eye.iter().map(|c| c * c).sum::<f32>().sqrt();
        assert!((d - CARD_AT_M).abs() < 1e-3);
        let facing = (0..3).map(|i| pose.m[i][2] * to_eye[i] / d).sum::<f32>();
        assert!(facing > 0.999, "{facing}");
        // Without the tools shown it lies there too.
        assert_eq!(Placing::default().step(None, 0.0), [0.0, -24.0]);
    }

    /// When the panel comes under the card, the card moves away from it (and does not come back while the panel stays).
    #[test]
    fn the_card_moves_away_when_the_panel_comes_under_it() {
        let low = place::card_half_deg();
        let region_low = Some([-20.0, 20.0, -40.0, -10.0]);
        let mut placing = Placing::default();
        assert_eq!(placing.step(None, 0.0), [0.0, -24.0]);
        let moved = placing.step(region_low, 0.011);
        assert!(place::gap(moved, region_low) >= place::MARGIN_DEG, "{moved:?} {low:?}");
        for _ in 0..20 {
            assert_eq!(placing.step(region_low, 0.011), moved);
        }
        // On the right of the view, the card goes to the left, away from it.
        let right = Some([5.0, 40.0, -40.0, 10.0]);
        let away = Placing::default().step(right, 0.0);
        assert!(away[0] < 0.0 && place::gap(away, right) >= place::MARGIN_DEG, "{away:?}");
    }

    /// The looks' reason codes: a card between the eye and VRChat's panel covers its marks and a card beside it none; fewer than four
    /// left uncovered is `UnderOurCard`; tools not placed for half a second (the overlay paused) is `NotPlaced`, whatever covers.
    #[test]
    fn a_look_says_what_of_ours_hid_the_marks() {
        use crate::calcheck::diff::{marks_covered, Why, STALE};
        use std::time::Duration;
        let m = motions::at(Motion::WristFlicks, true, 0.0);
        let head = m.head.matrix();
        // VRChat's panel 2 m ahead: the card, a metre away, is wider than it as seen.
        let frame = crate::overlay::orbit::camera_reckon::then(&head, &Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, -2.0]] });
        let look = place::Look::of(&head);
        let middle = look.angles(crate::overlay::orbit::camera_reposition::on_panel(&frame, unit_m(), [0.0, 0.0]));
        let over = place::pose(&look, middle);
        assert_eq!(marks_covered(&head, &frame, unit_m(), Some(&(over, half_m()))), crate::overlay::orbit::camera_reposition::MARKS as u8);
        let beside = place::pose(&look, [middle[0] + 60.0, middle[1]]);
        assert_eq!(marks_covered(&head, &frame, unit_m(), Some(&(beside, half_m()))), 0);
        assert_eq!(marks_covered(&head, &frame, unit_m(), None), 0);
        assert_eq!(Why::of(0, Duration::ZERO), Why::Clear);
        assert_eq!(Why::of(1, Duration::ZERO), Why::Clear, "one of five covered leaves four");
        assert_eq!(Why::of(2, Duration::ZERO), Why::UnderOurCard);
        assert_eq!(Why::of(0, STALE), Why::NotPlaced);
        // The card as it lay before, in the middle under the eyes, covered marks of a panel held low in the view.
        let low = crate::overlay::orbit::camera_reckon::then(&head, &Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, -0.214], [0.0, 0.0, 1.0, -0.9]] });
        assert!(marks_covered(&eye(&head, -1.0), &low, unit_m(), Some(&card_before(&head))) >= 2);
    }

    /// The card as the headset shows it, over a mid grey, in English, French and Japanese: `CALCHECK_SHOTS=<folder>`.
    #[test]
    #[ignore]
    fn guide_card_pictures() {
        let dir = std::path::PathBuf::from(std::env::var("CALCHECK_SHOTS").expect("CALCHECK_SHOTS"));
        std::fs::create_dir_all(&dir).unwrap();
        for (language, tag) in [(Language::En, "en"), (Language::Fr, "fr"), (Language::Ja, "ja")] {
            in_language(language, || {
                for (name, elapsed) in [("ready", 3.0), ("roll-slow", 9.0), ("orbit-fast", 50.0), ("stick-slow", 74.0)] {
                    let said = Said::at(elapsed);
                    let mut canvas = Canvas::new(PX[0], PX[1]);
                    let size = egui::vec2(PX[0] as f32, PX[1] as f32);
                    canvas.paint_ui(0.0, |ui| paint(ui, egui::Rect::from_min_size(egui::pos2(0.0, 0.0), size), &said));
                    // Premultiplied over a mid grey, as over a world.
                    let out: Vec<u8> = canvas.pixels().chunks(4).flat_map(|p| {
                        let a = p[3] as f32 / 255.0;
                        [0, 1, 2].map(|k| (p[k] as f32 + [90.0, 100.0, 112.0][k] * (1.0 - a)).min(255.0) as u8).into_iter().chain([255])
                    }).collect();
                    image::save_buffer(dir.join(format!("guide-{name}-{tag}.png")), &out, PX[0], PX[1], image::ColorType::Rgba8).unwrap();
                }
            });
        }
    }
}
