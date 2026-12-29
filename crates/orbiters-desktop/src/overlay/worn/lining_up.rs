//! The trackers while the person lines them up ([`super::WornHost::start_calibrating`]): a mark at each, a line from it to the part of the
//! avatar it is taken for, and the one sentence that says what to do. SteamVR's overlays only while that lasts and as it fades.
use crate::overlay::floating::space::{self, V3};
use crate::overlay::orbit::panels::{before_draw, look};
use crate::overlay::{slots, Canvas, Presenter};
use egui::{pos2, vec2, Color32, Painter, Stroke};
use orbiters_character::glam::Vec3;
use orbiters_character::wear::{Calibration, Known, Tracked};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34, OverlayHandle};
use orbiters_i18n::tr;
use orbiters_ui::theme;

/// Over the avatar and its mirror, under what a hand points with.
const ORDER: u32 = 20;
/// A mark's picture: this wide, and its middle this far from its end. Metres, at so many pixels each.
const WIDE: f32 = 0.07;
const PER_METRE: f32 = 1000.0;
/// The part nearer to its tracker than this has no line.
const NEAR: f32 = 0.03;
/// A line this much longer or shorter than it was drawn is drawn again; until then its picture stretches.
const STRETCHES: f32 = 0.08;
const FADE: f32 = 0.18;
/// The sentence: its picture, how wide it is, how far before the eyes, and how far over them (over the mirror's edge).
pub const WORDS_PX: [u32; 2] = [1040, 150];
const WORDS_WIDE: f32 = 0.78;
const WORDS_AHEAD: f32 = 1.05;
const WORDS_OVER: f32 = 0.35;

/// A mark, laid out: the tracker's own, which looks at the eyes from wherever it is, and the line from it to the part, turned to them about itself.
/// (One picture of both was seen edge on wherever a line points at the eyes, and the tracker with it.)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid {
    pub tracker: Matrix34,
    /// And how long it is; none where there is no part, or it is right there.
    pub line: Option<(Matrix34, f32)>,
    pub known: bool,
}

fn there(v: Vec3) -> V3 {
    [v.x, v.y, -v.z]
}

pub fn lay(t: &Tracked, eyes: V3) -> Laid {
    let from = there(t.at.at);
    let line = t.part.map(there).map(|p| (p, space::length(space::sub(p, from)))).filter(|(_, long)| *long >= NEAR);
    Laid {
        tracker: space::facing(from, eyes, [0.0, 1.0, 0.0]).unwrap_or_else(|| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], from)),
        line: line.map(|(p, long)| (space::along(from, space::scale(space::sub(p, from), 1.0 / long), long, eyes), long)),
        known: t.role.is_some(),
    }
}

/// How large the picture of a line this long is; of none, the tracker's own.
pub fn pixels(long: f32) -> [u32; 2] {
    [WIDE, WIDE + long].map(|m| (m * PER_METRE).round() as u32)
}

/// A line from the bottom, where the tracker is, to the part at the top; or, as high as it is wide, the tracker's own mark.
pub fn paint_mark(p: &Painter, size: [u32; 2], known: bool) {
    let (w, h) = (size[0] as f32, size[1] as f32);
    let (tracker, part) = (pos2(w / 2.0, h - w / 2.0), pos2(w / 2.0, w / 2.0));
    let (ink, edge) = (if known { look::bright(look::accent()) } else { Color32::from_gray(170) }, Color32::from_black_alpha(170));
    if size[1] > size[0] {
        let ring = w * 0.2;
        let line = [part + vec2(0.0, ring), tracker];
        p.line_segment(line, Stroke::new(w * 0.15, edge));
        p.line_segment(line, Stroke::new(w * 0.08, ink));
        p.circle_stroke(part, ring, Stroke::new(w * 0.15, edge));
        p.circle_stroke(part, ring, Stroke::new(w * 0.08, ink));
        return;
    }
    p.circle_filled(tracker, w * 0.32, edge);
    p.circle_filled(tracker, w * 0.27, ink);
    p.circle_filled(tracker, w * 0.12, Color32::WHITE);
}

/// The sentence, as `paint_words` has it on its canvas.
pub fn words_canvas() -> Canvas {
    let mut canvas = Canvas::zoomed(WORDS_PX[0], WORDS_PX[1], 2.0).in_orbit_look();
    // Twice: the letters are measured with the fonts a first frame brings.
    for _ in 0..2 {
        canvas.paint(0.0, |p| before_draw::sentence(p, vec2(WORDS_PX[0] as f32, WORDS_PX[1] as f32) / 2.0, tr(before_draw::STAND_STRAIGHT)));
    }
    canvas
}

/// Where the sentence hangs for someone whose head is there.
pub fn words_at(head: &Matrix34) -> Matrix34 {
    space::before_eyes(head, WORDS_AHEAD, -WORDS_OVER)
}

/// A tracker's mark or its line, as SteamVR has it.
struct Board {
    handle: OverlayHandle,
    /// What its picture was drawn for.
    drawn: Option<(f32, bool)>,
    told: Option<(Matrix34, f32)>,
    visible: bool,
}

struct Mark {
    id: u32,
    canvas: Canvas,
    tracker: Board,
    line: Option<Board>,
}

/// All of it, for the overlay's loop. Nothing while nobody lines anything up.
#[derive(Default)]
pub struct LiningUp {
    marks: Vec<Mark>,
    words: Option<OverlayHandle>,
    alpha: f32,
}

impl LiningUp {
    pub fn up(&self) -> bool {
        self.alpha > 0.0 || self.words.is_some() || !self.marks.is_empty()
    }

    /// Once a turn. `known`: what the avatar worn says of its trackers.
    pub(in crate::overlay) fn update(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client, presenter: &mut Presenter, known: Option<&Calibration>, dt: f32) {
        let now = known.filter(|c| c.known == Known::Calibrating);
        if now.is_none() && !self.up() {
            return;
        }
        let was = self.alpha;
        if let Some(now) = now {
            let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
            steamvr.predicted_poses(vr::Universe::Standing, 0.0, &mut poses);
            let Some(head) = poses[0].pose_is_valid.then_some(poses[0].device_to_absolute) else { return };
            if self.words.is_none() {
                self.words = words(overlay, presenter, &words_at(&head));
            }
            self.marks(overlay, presenter, now, space::position(&head));
        }
        let step = if now.is_some() { dt } else { -dt };
        self.alpha = (self.alpha + step / FADE).clamp(0.0, 1.0);
        if self.alpha != was {
            for h in self.handles() {
                let _ = overlay.set_alpha(h, self.alpha);
            }
        }
        if self.alpha == 0.0 && now.is_none() {
            self.let_go(overlay, presenter);
        }
    }

    fn handles(&self) -> impl Iterator<Item = OverlayHandle> + '_ {
        self.marks.iter().flat_map(|m| std::iter::once(&m.tracker).chain(&m.line)).map(|b| b.handle).chain(self.words)
    }

    fn marks(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, now: &Calibration, eyes: V3) {
        for m in self.marks.iter_mut().filter(|m| now.trackers.iter().all(|t| t.id != m.id)) {
            // Lost from sight: its mark comes back with it.
            m.tracker.hide(overlay);
            m.line.iter_mut().for_each(|l| l.hide(overlay));
        }
        for t in &now.trackers {
            let laid = lay(t, eyes);
            let i = self.marks.iter().position(|m| m.id == t.id).or_else(|| {
                // (SteamVR has no overlay left: the others show.)
                let tracker = Board::new(overlay, &format!("tracker.{}", t.id), ORDER + 1, self.alpha)?;
                self.marks.push(Mark { id: t.id, canvas: Canvas::new(8, 8), tracker, line: None });
                Some(self.marks.len() - 1)
            });
            let Some(mark) = i.map(|i| &mut self.marks[i]) else { continue };
            mark.tracker.put(overlay, presenter, &mut mark.canvas, laid.tracker, 0.0, laid.known);
            match laid.line {
                Some((at, long)) => {
                    if mark.line.is_none() {
                        mark.line = Board::new(overlay, &format!("line.{}", t.id), ORDER, self.alpha);
                    }
                    if let Some(line) = &mut mark.line {
                        line.put(overlay, presenter, &mut mark.canvas, at, long, laid.known);
                    }
                }
                None => mark.line.iter_mut().for_each(|l| l.hide(overlay)),
            }
        }
    }

    /// Its overlays are SteamVR's again.
    pub(in crate::overlay) fn let_go(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) {
        for h in self.handles() {
            let _ = overlay.destroy(h);
            presenter.forget(h);
        }
        *self = Self::default();
    }

    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        for h in self.handles() {
            let _ = overlay.destroy(h);
        }
        *self = Self::default();
    }
}

impl Board {
    fn new(overlay: &vr::Overlay, what: &str, order: u32, alpha: f32) -> Option<Self> {
        let handle = made(overlay, what, WIDE, order)?;
        let _ = overlay.set_alpha(handle, alpha);
        Some(Self { handle, drawn: None, told: None, visible: false })
    }

    fn put(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, canvas: &mut Canvas, at: Matrix34, long: f32, known: bool) {
        let anew = self.drawn.is_none_or(|(l, k)| k != known || (long - l).abs() > STRETCHES * (l + WIDE));
        if anew {
            let px = pixels(long);
            canvas.resize(px[0], px[1], 1.0);
            presenter.show(overlay, self.handle, canvas.paint(0.0, |p| paint_mark(p, px, known)), px[0], px[1]);
            self.drawn = Some((long, known));
        }
        let drawn = self.drawn.map_or(long, |d| d.0);
        let moved = self.told.is_none_or(|(t, l)| !space::near(&t, &at, 0.0005, 1e-5) || (l - long).abs() > 0.001);
        if anew || moved {
            let _ = overlay.set_texel_aspect(self.handle, (drawn + WIDE) / (long + WIDE));
            self.told = overlay.set_transform_absolute(self.handle, &at).is_ok().then_some((at, long));
        }
        if !self.visible {
            self.visible = overlay.show(self.handle).is_ok();
        }
    }

    fn hide(&mut self, overlay: &vr::Overlay) {
        if self.visible {
            self.visible = overlay.hide(self.handle).is_err();
        }
    }
}

fn made(overlay: &vr::Overlay, what: &str, wide: f32, order: u32) -> Option<OverlayHandle> {
    let handle = slots::create(overlay, &format!("{}.lining-up.{what}", crate::overlay::KEY), "Orbiters trackers").ok()?; // i18n: not shown (a name for SteamVR)
    let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
    let _ = overlay.set_width_in_meters(handle, wide);
    let _ = overlay.set_sort_order(handle, order);
    Some(handle)
}

fn words(overlay: &vr::Overlay, presenter: &mut Presenter, at: &Matrix34) -> Option<OverlayHandle> {
    let handle = made(overlay, "words", WORDS_WIDE, ORDER)?;
    let canvas = words_canvas();
    presenter.show(overlay, handle, canvas.pixels(), WORDS_PX[0], WORDS_PX[1]);
    let _ = overlay.set_transform_absolute(handle, at);
    let _ = overlay.set_alpha(handle, 0.0);
    let _ = overlay.show(handle);
    Some(handle)
}

/// For the pictures: the four corners of a mark's picture in the room, from its top left around. `long`: of its line, or none.
pub fn corners(at: &Matrix34, long: f32) -> [V3; 4] {
    let (x, y) = (WIDE / 2.0, (long + WIDE) / 2.0);
    [[-x, y, 0.0], [x, y, 0.0], [x, -y, 0.0], [-x, -y, 0.0]].map(|c| space::apply(at, c))
}

/// The same of the sentence.
pub fn words_corners(head: &Matrix34) -> [V3; 4] {
    let (x, y) = (WORDS_WIDE / 2.0, WORDS_WIDE / 2.0 * WORDS_PX[1] as f32 / WORDS_PX[0] as f32);
    [[-x, y, 0.0], [x, y, 0.0], [x, -y, 0.0], [-x, -y, 0.0]].map(|c| space::apply(&words_at(head), c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_character::wear::{Pose, Role};

    fn tracked(part: Option<Vec3>) -> Tracked {
        Tracked { id: 4, role: part.map(|_| Role::FootL), at: Pose::new(Vec3::new(-0.2, 0.12, 0.3), Default::default()), part }
    }

    const EYES: V3 = [0.0, 1.6, 0.0];

    fn close(a: V3, b: V3) {
        assert!(space::length(space::sub(a, b)) < 1e-4, "{a:?} {b:?}");
    }

    #[test]
    fn a_line_goes_from_the_tracker_to_the_part_it_is_taken_for() {
        let laid = lay(&tracked(Some(Vec3::new(-0.1, 0.08, 0.05))), EYES);
        let (at, long) = laid.line.unwrap();
        // (Unity's space, Z the other way.)
        close(space::position(&laid.tracker), [-0.2, 0.12, -0.3]);
        close(space::apply(&at, [0.0, -long / 2.0, 0.0]), [-0.2, 0.12, -0.3]);
        close(space::apply(&at, [0.0, long / 2.0, 0.0]), [-0.1, 0.08, -0.05]);
        assert!(space::dot(space::axis(&at, 2), space::sub(EYES, space::position(&at))) > 0.0, "it faces the eyes");
        assert_eq!(pixels(long)[0], pixels(0.0)[1], "as wide as the tracker's own mark, which is round");
    }

    /// Right under the eyes, a line that points at them: the tracker is seen whole all the same.
    #[test]
    fn the_trackers_own_mark_looks_at_the_eyes_wherever_its_line_points() {
        let mut t = tracked(Some(Vec3::new(0.0, 0.4, 0.0)));
        t.at.at = Vec3::new(0.0, 0.1, 0.0);
        let at = lay(&t, [0.05, 1.6, 0.0]).tracker;
        let to = space::unit(space::sub([0.05, 1.6, 0.0], space::position(&at))).unwrap();
        assert!(space::dot(space::axis(&at, 2), to) > 0.999);
    }

    #[test]
    fn a_tracker_on_nobody_or_right_there_has_no_line() {
        for t in [tracked(None), tracked(Some(Vec3::new(-0.2, 0.12, 0.31)))] {
            let laid = lay(&t, EYES);
            assert_eq!((laid.line, laid.known), (None, t.role.is_some()));
        }
    }

    #[test]
    fn the_sentence_hangs_over_the_mirror_and_faces_them() {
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
