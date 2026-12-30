//! What is said while the person lines their trackers up ([`super::WornHost::start_calibrating`]): what to do, how many trackers have a part of the
//! body, and why one has none; then what came of it, for a moment. The tracked points themselves are drawn with the avatar, in the room and in the
//! mirror (`orbiters_character::stage::worn::Worn::mark`). One overlay of SteamVR's, only while there is something to say and as that fades.
use crate::overlay::floating::space::{self, Quad, V3};
use crate::overlay::orbit::panels::before_draw;
use crate::overlay::{slots, Canvas, Presenter};
use egui::vec2;
use orbiters_character::wear::{Calibration, Known, Why};
use orbiters_i18n::{fill, mark, tr};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34, OverlayHandle};

/// Over the avatar and its mirror, under what a hand points with.
const ORDER: u32 = 20;
const FADE: f32 = 0.18;
/// What came of it is said this long, seconds; longer where a tracker was left out.
const SAYS: f32 = 4.0;
const SAYS_WHY: f32 = 8.0;
/// They are asked to walk no longer than this, whatever comes of it.
const WALKS: f32 = 45.0;
/// Its picture, how wide it is, how far before the eyes, and how far over them (over the mirror's edge).
pub const WORDS_PX: [u32; 2] = [1040, 300];
const WORDS_WIDE: f32 = 0.78;
const WORDS_AHEAD: f32 = 1.05;
const WORDS_OVER: f32 = 0.38;

const IN_PLACE: &str = mark("Trackers in place: {taken} of {all}");
const DONE: &str = mark("Calibrated. Trackers in place: {taken} of {all}");
/// Trackers of another tracking system than the headset: left and right are sure once they have walked.
const WALK: &str = mark("Walk in a small circle until this line goes away.");
const ENDED: &str = mark("Your trackers sit elsewhere than before. Calibrate them again when you are ready.");
/// Why one is left out, as its mark shows it.
const LOST: &str = mark("Dashed ring: SteamVR has lost this tracker. Wake it up, or bring it where it can be seen.");
const FAR: &str = mark("Orange ring: this tracker is too far from you.");
const NOWHERE: &str = mark("Orange ring: no part of your body is where this tracker is.");
const TAKEN: &str = mark("Orange ring: another tracker is on that part of your body already.");
const APART: &str = mark("Orange ring: this tracker is not lined up with your headset yet. Walk a few steps.");
const AWAY: &str = mark("Switched on, but not found by SteamVR yet: {count}");

/// What is said of these trackers: how many are in place, and the first thing that is wrong.
fn trackers(c: &Calibration, line: &'static str) -> Vec<String> {
    let taken = c.trackers.iter().filter(|t| t.role.is_some()).count();
    let mut out = vec![fill(tr(line), &[("taken", &taken), ("all", &(c.trackers.len() + c.away))])];
    // (One that is there and not taken first: that is what the person can put right where they stand.)
    let why = |w: Why| c.trackers.iter().any(|t| t.role.is_none() && t.why == Some(w));
    let all = [(Why::Taken, TAKEN), (Why::Nowhere, NOWHERE), (Why::Far, FAR), (Why::Apart, APART), (Why::Lost, LOST)];
    if let Some((_, words)) = all.into_iter().find(|(w, _)| why(*w)) {
        out.push(tr(words).to_string());
    } else if c.away > 0 {
        out.push(fill(tr(AWAY), &[("count", &c.away)]));
    }
    out
}

/// What to do, and how the trackers stand.
pub fn calibrating(c: &Calibration) -> Vec<String> {
    let mut lines = vec![tr(before_draw::STAND_STRAIGHT).to_string()];
    lines.extend(trackers(c, IN_PLACE));
    lines
}

/// What came of it.
pub fn calibrated(c: &Calibration) -> Vec<String> {
    let mut lines = trackers(c, DONE);
    if c.wants_steps {
        lines.push(tr(WALK).to_string());
    }
    lines
}

/// The words on their canvas: the first line large, the others under it.
pub fn words_canvas(lines: &[String]) -> Canvas {
    let mut canvas = Canvas::zoomed(WORDS_PX[0], WORDS_PX[1], 2.0).in_orbit_look();
    // Twice: the letters are measured with the fonts a first frame brings.
    for _ in 0..2 {
        canvas.paint(0.0, |p| before_draw::sentences(p, vec2(WORDS_PX[0] as f32, WORDS_PX[1] as f32) / 2.0, lines));
    }
    canvas
}

/// Where they hang for someone whose head is there.
pub fn words_at(head: &Matrix34) -> Matrix34 {
    space::before_eyes(head, WORDS_AHEAD, -WORDS_OVER)
}

/// What there is to say, turn by turn, from what the avatar says of its trackers.
#[derive(Default)]
struct Says {
    /// How often one was made and ended by the avatar worn, as it was last.
    counts: Option<(u32, u32)>,
    lines: Vec<String>,
    /// Said for so much longer; it stays while the person calibrates.
    left: f32,
    /// They are asked to walk for so much longer.
    walks: f32,
}

impl Says {
    /// Whether there is anything to say now.
    fn step(&mut self, known: Option<&Calibration>, dt: f32) -> bool {
        self.left = (self.left - dt).max(0.0);
        self.walks = (self.walks - dt).max(0.0);
        let Some(c) = known else {
            // (No avatar is worn: what it said goes with it.)
            (self.counts, self.left, self.walks) = (None, 0.0, 0.0);
            return false;
        };
        let counts = (c.finished, c.ended);
        let was = self.counts.replace(counts).unwrap_or(counts);
        if c.known == Known::Calibrating {
            (self.lines, self.left, self.walks) = (calibrating(c), 0.0, 0.0);
            return true;
        }
        // (Another avatar counts from the beginning.)
        if counts.0 > was.0 {
            self.lines = calibrated(c);
            // (To walk is said on its own once the rest has been.)
            self.left = if self.lines.len() > 1 + usize::from(c.wants_steps) { SAYS_WHY } else { SAYS };
            self.walks = if c.wants_steps { WALKS } else { 0.0 };
        } else if counts.1 > was.1 {
            self.walks = 0.0;
            (self.lines, self.left) = (vec![tr(ENDED).to_string()], SAYS_WHY);
        }
        if !c.wants_steps {
            // It has settled.
            if std::mem::take(&mut self.walks) > 0.0 {
                self.left = 0.0;
            }
        } else if self.walks > 0.0 && self.left == 0.0 {
            self.lines = vec![tr(WALK).to_string()];
        }
        self.left > 0.0 || self.walks > 0.0
    }
}

/// All of it, for the overlay's loop. Nothing while nobody lines anything up.
#[derive(Default)]
pub struct LiningUp {
    says: Says,
    words: Option<OverlayHandle>,
    /// Where they hang, and how large.
    at: Option<Quad>,
    /// What its picture says.
    drawn: Vec<String>,
    alpha: f32,
}

impl LiningUp {
    pub fn up(&self) -> bool {
        self.words.is_some()
    }

    /// Once a turn. `known`: what the avatar worn says of its trackers; `mirror`: where that stands, which hides none of it.
    pub(in crate::overlay) fn update(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client, presenter: &mut Presenter, known: Option<&Calibration>, mirror: Option<Quad>, dt: f32) {
        let says = self.says.step(known, dt);
        if !says && !self.up() {
            return;
        }
        let head = || {
            let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
            steamvr.predicted_poses(vr::Universe::Standing, 0.0, &mut poses);
            poses[0].pose_is_valid.then_some(poses[0].device_to_absolute)
        };
        if says && self.words.is_none() {
            let Some(head) = head() else { return };
            let at = words_at(&head);
            self.words = words(overlay, &at);
            self.at = Some(Quad { transform: at, width: WORDS_WIDE, height: WORDS_WIDE * WORDS_PX[1] as f32 / WORDS_PX[0] as f32 });
            self.drawn.clear();
        }
        let Some(handle) = self.words else { return };
        if let Some(at) = self.at.zip(mirror).and_then(|(at, mirror)| at.before(&mirror, space::position(&head()?))) {
            let _ = overlay.set_width_in_meters(handle, at.width);
            let _ = overlay.set_transform_absolute(handle, &at.transform);
            self.at = Some(at);
        }
        if says && self.drawn != self.says.lines {
            self.drawn = self.says.lines.clone();
            let canvas = words_canvas(&self.drawn);
            presenter.show(overlay, handle, canvas.pixels(), WORDS_PX[0], WORDS_PX[1]);
        }
        let was = self.alpha;
        self.alpha = (self.alpha + (if says { dt } else { -dt }) / FADE).clamp(0.0, 1.0);
        if self.alpha != was {
            let _ = overlay.set_alpha(handle, self.alpha);
        }
        if self.alpha == 0.0 && !says {
            presenter.forget(handle);
            self.destroy(overlay);
        }
    }

    /// Its overlay is SteamVR's again.
    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        if let Some(h) = self.words.take() {
            let _ = overlay.destroy(h);
        }
        (self.alpha, self.drawn) = (0.0, vec![]);
    }
}

fn words(overlay: &vr::Overlay, at: &Matrix34) -> Option<OverlayHandle> {
    let handle = slots::create(overlay, &format!("{}.lining-up.words", crate::overlay::KEY), "Orbiters trackers").ok()?; // i18n: not shown (a name for SteamVR)
    let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
    let _ = overlay.set_width_in_meters(handle, WORDS_WIDE);
    let _ = overlay.set_sort_order(handle, ORDER);
    let _ = overlay.set_transform_absolute(handle, at);
    let _ = overlay.set_alpha(handle, 0.0);
    let _ = overlay.show(handle);
    Some(handle)
}

/// For the pictures: the four corners of the words in the room, from the top left around.
pub fn words_corners(head: &Matrix34) -> [V3; 4] {
    let (x, y) = (WORDS_WIDE / 2.0, WORDS_WIDE / 2.0 * WORDS_PX[1] as f32 / WORDS_PX[0] as f32);
    [[-x, y, 0.0], [x, y, 0.0], [x, -y, 0.0], [-x, -y, 0.0]].map(|c| space::apply(&words_at(head), c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_character::wear::{Pose, Role, Tracked};

    fn tracked(id: u32, role: Option<Role>, why: Option<Why>) -> Tracked {
        Tracked { id, role, why, seen: why != Some(Why::Lost), at: Pose::HERE, part: None }
    }

    /// The owner's evening: a foot that is not taken says so and why, while it can still be put right and once it is done.
    #[test]
    fn a_tracker_that_is_not_taken_says_why() {
        let c = |known, why, finished| Calibration { known, trackers: vec![tracked(1, Some(Role::Waist), None), tracked(2, Some(Role::FootR), None), tracked(3, None, Some(why))], finished, ..Default::default() };
        let mut s = Says::default();
        assert!(!s.step(Some(&c(Known::None, Why::Lost, 0)), 0.1));
        assert!(s.step(Some(&c(Known::Calibrating, Why::Lost, 0)), 0.1));
        assert_eq!(s.lines, [before_draw::STAND_STRAIGHT, "Trackers in place: 2 of 3", LOST]);
        assert!(s.step(Some(&c(Known::Calibrating, Why::Far, 0)), 0.1));
        assert_eq!(s.lines[2], FAR);
        assert!(s.step(Some(&c(Known::Done, Why::Far, 1)), 0.1));
        assert_eq!(s.lines, ["Calibrated. Trackers in place: 2 of 3", FAR]);
        assert!(s.step(Some(&c(Known::Done, Why::Far, 1)), SAYS_WHY - 0.2));
        assert!(!s.step(Some(&c(Known::Done, Why::Far, 1)), 0.3));
        // Left as it was: nothing to say.
        assert!(s.step(Some(&c(Known::Calibrating, Why::Far, 1)), 0.1) && !s.step(Some(&c(Known::Done, Why::Far, 1)), 0.1));
    }

    /// Base stations' trackers beside a headset of its own tracking: they are asked to walk until that has put left, right and the feet in place.
    #[test]
    fn it_asks_them_to_walk_until_it_has_settled() {
        let c = |known, finished, wants_steps| Calibration { known, trackers: vec![tracked(1, Some(Role::Waist), None)], finished, wants_steps, ..Default::default() };
        let mut s = Says::default();
        // One that was taken up asks nothing.
        assert!(!s.step(Some(&c(Known::Done, 0, true)), 0.1));
        assert!(s.step(Some(&c(Known::Calibrating, 0, false)), 0.1));
        assert!(s.step(Some(&c(Known::Done, 1, true)), 0.1));
        assert_eq!(s.lines, ["Calibrated. Trackers in place: 1 of 1", WALK]);
        assert!(s.step(Some(&c(Known::Done, 1, true)), SAYS + 0.1));
        assert_eq!(s.lines, [WALK]);
        assert!(!s.step(Some(&c(Known::Done, 1, false)), 0.1), "it has settled");
        assert!(!s.step(Some(&c(Known::Done, 1, true)), 0.1), "said once");
        // Nobody walks: it does not hang there for good.
        assert!(s.step(Some(&c(Known::Done, 2, true)), 0.1) && s.step(Some(&c(Known::Done, 2, true)), WALKS - 0.2));
        assert!(!s.step(Some(&c(Known::Done, 2, true)), 0.3));
    }

    #[test]
    fn it_says_that_a_calibration_ended_and_nothing_of_one_that_was_taken_up() {
        let c = |finished, ended| Calibration { known: Known::Done, trackers: vec![tracked(1, Some(Role::Waist), None)], ended, finished, ..Default::default() };
        let mut s = Says::default();
        assert!(!s.step(Some(&c(0, 0)), 0.1));
        assert!(s.step(Some(&c(0, 1)), 0.1));
        assert_eq!(s.lines, [ENDED]);
        // Another avatar.
        assert!(!s.step(None, 0.1) && !s.step(Some(&c(0, 0)), 0.1));
    }

    #[test]
    fn the_words_hang_over_the_mirror_and_face_them() {
        const EYES: V3 = [0.0, 1.6, 0.0];
        let head = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], EYES);
        let at = words_at(&head);
        // The mirror ends a quarter of a metre over the eyes (`view::before`).
        assert!(words_corners(&head).iter().all(|c| c[1] > EYES[1] + 0.25), "{:?}", words_corners(&head));
        assert!(space::dot(space::axis(&at, 2), space::sub(EYES, space::position(&at))) > 0.99 * space::length(space::sub(EYES, space::position(&at))));
    }

    #[test]
    fn there_is_nothing_of_it_before_anyone_lines_up() {
        assert!(!LiningUp::default().up());
    }
}
