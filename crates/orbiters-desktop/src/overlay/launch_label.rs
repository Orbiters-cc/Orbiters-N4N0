//! The framed label beside the launching show (Enzo, batch 1313: "a little frame in world space static with the map name, author and 3D capture
//! uploader"): whose world is around the person, and who took it. [`super::launching`] shows it, with what [`super::worlds::show`] names.
//!
//! **It stands in the room.** Its place is taken once, as the show starts, from where the person looks then ([`SPOT`]): right of the starting card, a
//! little lower and further off, turned to them. Walking and turning leave it where it is. A recentring of SteamVR's is the person saying where ahead is
//! now: then, and only then, it takes its place again. It is further off than the card, our menus and the avatar, which are therefore always
//! in front of it (SteamVR draws by distance).
//!
//! **It says what is known**: a world with no author in the list has no line for one. A night has no label.
//!
//! **Its words go with the wave** ([`Turns`]): a light runs over the frame as the wave passes its place, the next names behind it. With reduced motion it
//! fades out and in. Nothing of it is painted while nothing changes, and with the show it is gone.

use super::floating::space;
use super::worlds::light::{Light, Who};
use super::{presented::Presented, Canvas, Presenter, KEY};
use egui::{pos2, vec2, Color32, Galley, Mesh, Painter, Pos2, Rect, Stroke, Vec2};
use orbiters_i18n::tr;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::paint;
use orbiters_ui::theme::{self, weight, Txt};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Metres ahead, under the eyes' line and to the right, as [`space::before_eyes_aside`] takes them.
pub const SPOT: (f32, f32, f32) = (2.0, 0.53, 1.045);
/// So far off it is on the floor: the wave is there when it has come so far.
pub const AWAY_M: f32 = 2.26;
/// Its picture, in points of its own; a longest name in two lines, an author, and an uploader in two fill it.
const CANVAS: Vec2 = vec2(460.0, 251.0);
const PX: [u32; 2] = [920, 502];
pub const WIDTH_M: f32 = 0.84;
const ORDER: u32 = 2;

/// Around the frame: its shadow.
const OUT: f32 = 10.0;
/// From the frame's line to the plate in it: what is around the person is seen between the two.
const GAP: f32 = 7.0;
const LINE: f32 = 2.0;
const ROUND: f32 = 26.0;
const PAD: Vec2 = vec2(25.0, 19.0);
const LEAST_W: f32 = 200.0;
const TEXT_W: f32 = CANVAS.x - 2.0 * (OUT + GAP + PAD.x);
const PLATE: f32 = 0.95;

/// The wave's light takes this long over the frame; a fade out and in takes as long.
const TURNS: Duration = Duration::from_millis(600);
/// A frame that has to grow has grown by this part of it, before the light is at the words; one that shrinks begins to at that one, once it is past them.
const GROWN: f32 = 0.24;
const SHRINKS: f32 = 0.76;

/// What it says.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Words {
    pub world: String,
    pub who: Who,
}

impl Words {
    pub fn of(light: &Light) -> Option<Self> {
        let world = light.world.trim();
        (!world.is_empty()).then(|| Self { world: world.to_owned(), who: light.who.clone() })
    }
}

/// How one name gives way to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    Wave,
    Fade,
}

/// What it says now, and what it said a moment ago.
struct Turns {
    now: Option<Words>,
    before: Option<Words>,
    since: Option<Instant>,
    how: How,
}

/// One picture of it: how far the light is over the frame (1: past it), and how much of all shows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look<'a> {
    now: Option<&'a Words>,
    before: Option<&'a Words>,
    part: f32,
    alpha: f32,
}

impl Turns {
    fn says(&mut self, words: Option<Words>, how: How, at: Instant) {
        if words != self.now {
            self.before = std::mem::replace(&mut self.now, words);
            (self.since, self.how) = (Some(at), how);
        }
    }

    /// As it is at `at`; none: nothing of it is seen.
    fn look(&mut self, at: Instant) -> Option<Look<'_>> {
        let part = self.since.map_or(1.0, |s| (at.saturating_duration_since(s).as_secs_f32() / TURNS.as_secs_f32()).min(1.0));
        if part >= 1.0 {
            (self.before, self.since) = (None, None);
        }
        if self.now.is_none() && self.before.is_none() {
            return None;
        }
        let (now, before) = (self.now.as_ref(), self.before.as_ref());
        Some(match self.how {
            How::Wave => Look { now, before, part, alpha: 1.0 },
            How::Fade if part < 0.5 && before.is_some() => Look { now: before, before: None, part: 1.0, alpha: 1.0 - part * 2.0 },
            How::Fade => Look { now, before: None, part: 1.0, alpha: if now.is_none() { 0.0 } else if part >= 1.0 { 1.0 } else { (part * 2.0 - 1.0).max(0.0) } },
        })
    }
}

// --- Its drawing ---

struct Laid {
    lines: Vec<(Arc<Galley>, f32)>,
    size: Vec2,
}

fn laid(p: &Painter, w: &Words) -> Laid {
    let line = |txt: Txt, rows: usize| {
        let mut job = txt.job(TEXT_W);
        job.wrap.max_rows = rows;
        p.layout_job(job)
    };
    // (A name too long for its line is shortened itself: in some languages what it is said for comes after it.)
    let whole = |name: &str, rows: usize, says: &dyn Fn(&str) -> Txt| {
        let one = line(says(name), rows);
        if !one.elided {
            return one;
        }
        let ends: Vec<usize> = name.char_indices().map(|(i, _)| i).skip(1).collect();
        let short = |n: usize| line(says(&format!("{}…", name[..ends[n]].trim_end())), rows);
        let fits = (0..ends.len()).collect::<Vec<_>>().partition_point(|n| !short(*n).elided);
        if fits == 0 { one } else { short(fits - 1) }
    };
    let mut lines = vec![(line(Txt::new(&w.world, 31.0).weight(weight::BOLD).line_height(36.0), 2), 0.0)];
    if let Some(author) = &w.who.author {
        lines.push((whole(author, 1, &|a| Txt::new(tr!("by {author}", author = a), 20.0).weight(weight::MEDIUM).line_height(25.0).color(theme::fg_2())), 3.0));
    }
    if let Some(user) = &w.who.uploader {
        let says = |u: &str| Txt::new(tr!("3D capture shared by {user}", user = u), 19.5).weight(weight::SEMIBOLD).line_height(25.0).color(theme::fg_2());
        lines.push((whole(user, 2, &says), if w.who.author.is_some() { 8.0 } else { 3.0 }));
    }
    let wide = lines.iter().map(|(g, _)| g.size().x).fold(LEAST_W, f32::max).min(TEXT_W);
    let high = lines.iter().map(|(g, over)| g.size().y + over).sum::<f32>();
    Laid { lines, size: vec2(wide, high) + PAD * 2.0 + Vec2::splat(GAP * 2.0) }
}

/// The frame of `size`: its near side stays where it is, whatever is written in it.
fn frame_of(size: Vec2) -> Rect {
    Rect::from_min_size(Pos2::new(OUT, OUT), size)
}

fn soft(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// The frame between two names: no word is ever outside it, or cut by it.
fn between(from: Vec2, to: Vec2, part: f32) -> Vec2 {
    let axis = |a: f32, b: f32| a + (b - a) * soft(if b > a { (part / GROWN).min(1.0) } else { ((part - SHRINKS) / (1.0 - SHRINKS)).max(0.0) });
    vec2(axis(from.x, to.x), axis(from.y, to.y))
}

/// How far right of the frame's near side the light is, over a frame `wide`.
fn light_at(wide: f32, part: f32) -> f32 {
    (wide + 2.0 * LIGHT) * soft(part) - LIGHT
}

fn draw(p: &Painter, look: &Look) {
    let (now, before) = (look.now.map(|w| laid(p, w)), look.before.map(|w| laid(p, w)));
    let size = match (&before, &now) {
        (Some(a), Some(b)) => between(a.size, b.size, look.part),
        (a, b) => match b.as_ref().or(a.as_ref()) {
            Some(one) => one.size,
            None => return,
        },
    };
    let frame = frame_of(size);
    let wide = [&before, &now].into_iter().flatten().map(|l| l.size.x).fold(0.0, f32::max);
    let light = frame.left() + light_at(wide, look.part);
    let whole = Rect::from_min_size(Pos2::ZERO, CANVAS);
    // Left of the light is what comes, right of it what goes.
    let (comes, goes) = (Rect::from_min_max(whole.min, pos2(light, whole.bottom())), Rect::from_min_max(pos2(light, whole.top()), whole.max));
    let sides = [(now.is_some(), comes), (before.is_some(), goes)];
    if sides.iter().all(|s| s.0) || look.part >= 1.0 {
        plate(p, frame);
    } else {
        sides.iter().filter(|s| s.0).for_each(|(_, side)| plate(&p.with_clip_rect(*side), frame));
    }
    for (one, side) in [(&now, comes), (&before, goes)] {
        let Some(one) = one else { continue };
        let p = p.with_clip_rect(if look.part >= 1.0 { whole } else { side.intersect(frame) });
        let mut at = frame.min + Vec2::splat(GAP) + PAD;
        for (galley, over) in &one.lines {
            at.y += over;
            p.galley(at, galley.clone(), theme::fg());
            at.y += galley.size().y;
        }
    }
    if look.part < 1.0 {
        shine(p, frame, light, (look.part * std::f32::consts::PI).sin());
    }
}

fn plate(p: &Painter, frame: Rect) {
    for (out, a) in [(9.0, 0.05), (6.0, 0.08), (3.0, 0.12)] {
        paint::fill_squircle(p, frame.expand(out), ROUND + out, Color32::from_black_alpha((a * 255.0) as u8));
    }
    paint::fill_squircle(p, frame.shrink(GAP), ROUND - GAP, theme::alpha(theme::ink_950(), PLATE));
    paint::stroke_squircle(p, frame.shrink(LINE / 2.0), ROUND, Stroke::new(LINE, theme::alpha(theme::fg(), 0.86)));
}

/// How wide the light is to each side.
const LIGHT: f32 = 46.0;

/// The wave's light at `x`, in the colour it has around the person.
fn shine(p: &Painter, frame: Rect, x: f32, strength: f32) {
    let [r, g, b] = super::launching::wave_light().map(|c| (c * 255.0) as u8);
    let color = |a: f32| Color32::from_rgba_unmultiplied(r, g, b, (a * strength * 150.0) as u8);
    // (Within the plate's straight part above and below, so that it never shines past a corner.)
    let mut mesh = Mesh::default();
    for (dx, a) in [(-LIGHT, 0.0), (-LIGHT * 0.3, 0.35), (0.0, 1.0), (LIGHT * 0.18, 0.0)] {
        for y in [frame.top(), frame.bottom()] {
            mesh.colored_vertex(pos2(x + dx, y), color(a));
        }
    }
    for i in 0..3u32 {
        mesh.add_triangle(i * 2, i * 2 + 1, i * 2 + 2);
        mesh.add_triangle(i * 2 + 1, i * 2 + 2, i * 2 + 3);
    }
    p.with_clip_rect(frame.shrink2(vec2(GAP + 6.0, LINE))).add(mesh);
}

// --- In the headset ---

struct Made {
    handle: vr::OverlayHandle,
    canvas: Canvas,
    presented: Presented,
    drawn: Option<u64>,
    alpha: f32,
    visible: bool,
}

/// Where it stands: taken once, taken again after a recentring.
#[derive(Default)]
struct Place {
    at: Option<Matrix34>,
    told: bool,
}

impl Place {
    /// Its place, seen from `head` if it has none yet.
    fn take(&mut self, head: impl FnOnce() -> Matrix34) -> Matrix34 {
        *self.at.get_or_insert_with(|| {
            let (ahead, below, right) = SPOT;
            space::before_eyes_aside(&head(), ahead, below, right)
        })
    }
}

pub struct Label {
    turns: Turns,
    place: Place,
    made: Option<Made>,
    /// SteamVR has no room for it: the card names the world then.
    refused: bool,
}

impl Default for Label {
    fn default() -> Self {
        Self { turns: Turns { now: None, before: None, since: None, how: How::Fade }, place: Place::default(), made: None, refused: false }
    }
}

impl Label {
    /// Whether it names the pictures: nobody else has to.
    pub fn names(&self) -> bool {
        !self.refused
    }

    /// Something of it is seen.
    pub fn up(&self) -> bool {
        self.turns.now.is_some() || self.turns.before.is_some()
    }

    /// The show starts: here is where it stands from now on.
    pub fn stand(&mut self, steamvr: &vr::Client) {
        self.place.take(|| super::worlds::view::head_pose(steamvr, 0.0));
    }

    /// The person said where ahead is.
    pub fn recentred(&mut self) {
        self.place = Place::default();
    }

    /// One turn. `words`: what it says from now on; `calm`: with reduced motion; `over`: the show goes, and it with it.
    pub(super) fn update(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client, presenter: &mut Presenter, words: Option<Words>, calm: bool, over: bool, now: Instant) {
        if self.refused {
            return;
        }
        self.turns.says(words, if calm || over { How::Fade } else { How::Wave }, now);
        let Some(look) = self.turns.look(now) else {
            if let Some(made) = self.made.as_mut().filter(|m| m.visible) {
                let _ = overlay.hide(made.handle);
                made.visible = false;
            }
            return;
        };
        if self.made.is_none() {
            let Ok(handle) = super::slots::create(overlay, &format!("{KEY}.launching.label"), "Orbiters starting VRChat") else { // i18n: not shown (a name for SteamVR)
                self.refused = true;
                return;
            };
            let _ = overlay.set_width_in_meters(handle, WIDTH_M);
            let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
            let _ = overlay.set_sort_order(handle, ORDER);
            let mut canvas = Canvas::new(PX[0], PX[1]);
            canvas.resize(PX[0], PX[1], PX[0] as f32 / CANVAS.x);
            self.made = Some(Made { handle, canvas, presented: Default::default(), drawn: None, alpha: -1.0, visible: false });
        }
        let Some(made) = self.made.as_mut() else { return };
        if !self.place.told || self.place.at.is_none() {
            let at = self.place.take(|| super::worlds::view::head_pose(steamvr, 0.0));
            self.place.told = overlay.set_transform_absolute(made.handle, &at).is_ok();
        }
        // (In steps the eye takes for one movement at any rate.)
        let says = super::floating::prompt::look_of((look.now, look.before, (look.part * 120.0) as u32, orbiters_i18n::language()));
        if made.drawn != Some(says) {
            let first = made.drawn.is_none();
            // (Twice the first time: a letter used for the first time is in the picture from the second on.)
            for _ in 0..if first { 2 } else { 1 } {
                made.canvas.paint(0.0, |p| draw(p, &look));
            }
            let changed = if first { Some([0, 0, PX[0], PX[1]]) } else { made.canvas.damage() };
            if let Some(changed) = changed {
                let (canvas, handle) = (&made.canvas, made.handle);
                if !made.presented.hand_over(Some(changed), now, |r| presenter.show_part(overlay, handle, canvas.pixels(), PX[0], PX[1], r)) {
                    made.drawn = None;
                    return;
                }
            }
            made.drawn = Some(says);
        }
        if look.alpha != made.alpha && overlay.set_alpha(made.handle, look.alpha).is_ok() {
            made.alpha = look.alpha;
        }
        if !made.visible && self.place.told {
            made.visible = overlay.show(made.handle).is_ok();
        }
    }

    pub(super) fn destroy(&mut self, overlay: &vr::Overlay) {
        if let Some(made) = self.made.take() {
            let _ = overlay.destroy(made.handle);
        }
        *self = Self::default();
    }
}

/// The label and the starting card for a film of the show without a headset ([`super::worlds::waves`]): their pictures and where they stand.
pub struct OnFilm {
    turns: Turns,
    canvas: Canvas,
    pub label: Matrix34,
    pub card: Matrix34,
}

impl OnFilm {
    pub fn new(head: &Matrix34) -> Self {
        let mut canvas = Canvas::new(PX[0], PX[1]);
        canvas.resize(PX[0], PX[1], PX[0] as f32 / CANVAS.x);
        let (ahead, below, right) = crate::launching::VR_SPOT;
        Self { turns: Label::default().turns, canvas, label: Place::default().take(|| *head), card: space::before_eyes_aside(head, ahead, below, right) }
    }

    /// Its picture at `at` (premultiplied) and how much of it shows.
    pub fn frame(&mut self, words: Option<Words>, calm: bool, at: Instant) -> Option<([u32; 2], &[u8], f32)> {
        self.turns.says(words, if calm { How::Fade } else { How::Wave }, at);
        let look = self.turns.look(at)?;
        // (Twice: a letter used for the first time is in the picture from the second on.)
        for _ in 0..2 {
            self.canvas.paint(0.0, |p| draw(p, &look));
        }
        Some((PX, self.canvas.pixels(), look.alpha))
    }

    /// Its picture with the longest names it can have, in each language.
    pub fn longest(&mut self) -> Vec<(&'static str, [u32; 2], Vec<u8>)> {
        let words = Words { world: "The Observatory at the End of the Very Long Pier Where Everybody Waits for the Last Boat".into(), who: Who { author: Some("A Made-up Studio With a Rather Long Name".into()), uploader: Some("ThirtyLettersOfAMadeUpNameHere".into()) } }; // i18n: not shown (made-up names, for a developer's film)
        let look = Look { now: Some(&words), before: None, part: 1.0, alpha: 1.0 };
        let mut one = |language: orbiters_i18n::Language| {
            orbiters_i18n::in_language(language, || (0..2).for_each(|_| { self.canvas.paint(0.0, |p| draw(p, &look)); }));
            (language.tag(), PX, self.canvas.pixels().to_vec())
        };
        orbiters_i18n::Language::ALL.into_iter().map(&mut one).collect()
    }

    /// The card, as it stands beside the label.
    pub fn starting(&self) -> ([u32; 2], Vec<u8>) {
        use crate::launching::{paint, Card, Says, VR_PX, VR_S};
        let mut canvas = Canvas::new(VR_PX[0], VR_PX[1]);
        let card = Card { id: 1, says: Says::Loading, world: None };
        for _ in 0..2 {
            canvas.paint(0.0, |p| paint(p, Pos2::ZERO, VR_S, crate::world_notice::GROUND, &card, None));
        }
        (VR_PX, canvas.pixels().to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_i18n::{in_language, Language};

    fn words(world: &str, author: Option<&str>, uploader: Option<&str>) -> Words {
        Words { world: world.into(), who: Who { author: author.map(Into::into), uploader: uploader.map(Into::into) } }
    }

    /// A head at `at` facing `yaw` degrees from -Z, looking `down`.
    fn head(yaw: f32, down: f32, at: space::V3) -> Matrix34 {
        let ((s, c), (ds, dc)) = (yaw.to_radians().sin_cos(), down.to_radians().sin_cos());
        space::from_axes([c, 0.0, -s], [-s * ds, dc, -c * ds], [s * dc, ds, c * dc], at)
    }

    fn sized<R>(f: impl Fn(&Painter) -> R) -> R {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut out = None;
        for _ in 0..2 {
            let mut full = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, CANVAS)), ..Default::default() }, |ui| out = Some(f(ui.painter())));
            full.textures_delta.clear();
        }
        out.unwrap()
    }

    /// How far right of where `head` faces, and how far under its eyes, a point of the label's picture is seen (degrees), `(0, 0)` its top left.
    fn seen(label: &Matrix34, head: &Matrix34, at: [f32; 2]) -> (f32, f32) {
        let (x, y) = ((at[0] - 0.5) * WIDTH_M, (0.5 - at[1]) * WIDTH_M * CANVAS.y / CANVAS.x);
        let p: Vec<f32> = (0..3).map(|i| label.m[i][3] + label.m[i][0] * x + label.m[i][1] * y - head.m[i][3]).collect();
        let of = |axis: usize| (0..3).map(|i| p[i] * head.m[i][axis]).sum::<f32>();
        ((of(0) / -of(2)).atan().to_degrees(), (-of(1) / of(0).hypot(of(2))).atan().to_degrees())
    }

    /// Beside the starting card and a little lower, never over it, read with a glance, turned to who reads, out of the arms' reach.
    #[test]
    fn it_stands_beside_the_starting_card_and_never_over_it() {
        let (ahead, below, _) = crate::launching::VR_SPOT;
        let card = (crate::launching::VR_WIDTH_M / 2.0 / ahead).atan().to_degrees();
        let card_middle = (below / ahead).atan().to_degrees();
        for (yaw, at) in [(0.0, [0.0, 1.6, 0.0]), (130.0, [1.2, 1.1, -0.7])] {
            let h = head(yaw, 0.0, at);
            let label = Place::default().take(|| h);
            // (The frame at its largest, and its near side, which stays where it is.)
            let (left, right) = (OUT / CANVAS.x, 1.0 - OUT / CANVAS.x);
            assert!(seen(&label, &h, [left, 0.5]).0 > card + 2.0, "beside the card");
            assert!(seen(&label, &h, [right, 0.5]).0 < 42.0, "within a headset's view");
            let (top, middle, foot) = (seen(&label, &h, [0.5, OUT / CANVAS.y]).1, seen(&label, &h, [0.5, 0.5]).1, seen(&label, &h, [0.5, 1.0]).1);
            assert!(middle > card_middle && top > 4.0 && foot < 22.0, "a little lower: {top} {middle} {foot}");
            let to: Vec<f32> = (0..3).map(|i| h.m[i][3] - label.m[i][3]).collect();
            let far = to.iter().map(|d| d * d).sum::<f32>().sqrt();
            assert!(far > 2.0 && far < super::super::worlds::show::FAR_M, "beyond arm's reach and before the pictures: {far}");
            assert!((0..3).map(|i| label.m[i][2] * to[i] / far).sum::<f32>() > 0.999, "it faces the eyes");
            assert!((to[0].hypot(to[2]) - AWAY_M).abs() < 0.02);
        }
        // Play is pressed looking down at a menu: it stands where it would for who looks ahead.
        let (level, down) = (Place::default().take(|| head(40.0, 0.0, [0.0, 1.6, 0.0])), Place::default().take(|| head(40.0, 50.0, [0.0, 1.6, 0.0])));
        assert!((0..3).all(|i| (level.m[i][3] - down.m[i][3]).abs() < 1e-3));
    }

    /// Walking and turning leave it where it is; only a recentring of SteamVR's takes its place again.
    #[test]
    fn it_stays_where_it_is_until_the_person_recentres() {
        let mut label = Label::default();
        let first = label.place.take(|| head(0.0, 0.0, [0.0, 1.6, 0.0]));
        for (yaw, at) in [(80.0, [0.0, 1.6, 0.0]), (-170.0, [2.0, 1.2, 1.0])] {
            assert_eq!(label.place.take(|| head(yaw, 0.0, at)).m, first.m);
        }
        label.recentred();
        assert_ne!(label.place.take(|| head(80.0, 0.0, [0.0, 1.6, 0.0])).m, first.m);
    }

    /// What is not known has no line, and leaves no gap.
    #[test]
    fn a_world_without_an_author_has_no_line_for_one() {
        let of = |w: &Words| sized(|p| {
            let l = laid(p, w);
            (l.lines.iter().map(|(g, _)| g.text().to_owned()).collect::<Vec<_>>(), l.size.y)
        });
        let (all, tall) = of(&words("Sample Pines", Some("Mei"), Some("Kite")));
        assert_eq!(all, ["Sample Pines", "by Mei", "3D capture shared by Kite"]);
        let (none, low) = of(&words("Sample Pines", None, Some("Kite")));
        assert_eq!(none, ["Sample Pines", "3D capture shared by Kite"]);
        assert_eq!(of(&words("Sample Pines", Some("Mei"), None)).0, ["Sample Pines", "by Mei"]);
        let (alone, least) = of(&words("Sample Pines", None, None));
        assert_eq!(alone, ["Sample Pines"]);
        assert!(least + 20.0 < low && low + 20.0 < tall);
    }

    /// The longest names, and names in Japanese and Korean, stay in its picture in every language.
    #[test]
    fn long_names_fit_in_every_language() {
        let long = "The Observatory at the End of the Very Long Pier Where Everybody Waits for the Last Boat";
        for language in Language::ALL {
            in_language(language, || {
                for w in [words(long, Some(long), Some(long)), words(&"星見の丘と静かな海".repeat(6), Some("さくら"), Some("누리")), words(long, Some("Mei"), Some("ThirtyLettersOfAMadeUpNameHere")), words(&"W".repeat(90), Some(&"W".repeat(60)), None)] {
                    let (size, lines, wide) = sized(|p| {
                        let l = laid(p, &w);
                        (l.size, l.lines[0].0.rows.len(), l.lines.iter().map(|(g, _)| g.size().x).fold(0.0, f32::max))
                    });
                    assert!(size.x <= CANVAS.x - 2.0 * OUT + 0.5 && size.y <= CANVAS.y - 2.0 * OUT + 0.5, "{language:?}: {size:?}");
                    assert!(lines <= 2 && wide <= TEXT_W + 0.5, "{language:?}: {lines} lines, {wide}");
                    // Only a name is ever shortened, never what is said of it; and an everyday one is whole.
                    if let Some(user) = &w.who.uploader {
                        let around = |name: &str| tr!("3D capture shared by {user}", user = name);
                        let (before, after) = around("\u{1}").split_once('\u{1}').map(|(a, b)| (a.to_owned(), b.to_owned())).unwrap();
                        let (said, cut) = sized(|p| laid(p, &w).lines.last().map(|(g, _)| (g.text().to_owned(), g.elided)).unwrap());
                        assert!(!cut && said.starts_with(&before) && said.ends_with(&after), "{language:?}: {said}");
                        assert!(user.chars().count() > 30 || said == around(user), "{language:?}: {said}");
                    }
                }
            });
        }
    }

    /// Whichever name gives way to whichever: the frame has room for the new words from when the light is at them, and for the old ones until it is past them.
    #[test]
    fn no_word_is_cut_while_the_frame_grows_or_shrinks() {
        let all = [words("Pier", None, None), words("Sample Pines", Some("Mei"), Some("Kite")), words("The Observatory at the End of the Very Long Pier", Some("Studio Sample"), Some("ThirtyLettersOfAMadeUpNameHere"))];
        let sizes: Vec<Vec2> = all.iter().map(|w| sized(|p| laid(p, w).size)).collect();
        let near = GAP + PAD.x;
        for (a, b) in sizes.iter().flat_map(|a| sizes.iter().map(move |b| (*a, *b))) {
            assert_eq!((between(a, b, 0.0), between(a, b, 1.0)), (a, b));
            for part in (0..=200).map(|i| i as f32 / 200.0) {
                let (size, light) = (between(a, b, part), light_at(a.x.max(b.x), part));
                if light > near + 1.0 {
                    assert!(size.x >= b.x - 0.5 && size.y >= b.y - 0.5, "{a:?} to {b:?} at {part}: {size:?}");
                }
                if light < a.x - near - 1.0 {
                    assert!(size.x >= a.x - 0.5 && size.y >= a.y - 0.5, "{a:?} to {b:?} at {part}: {size:?}");
                }
            }
        }
    }

    /// One name gives way to the next behind the light; with reduced motion it fades out and in; a night has none; and nothing goes on after it.
    #[test]
    fn its_words_go_with_the_wave_and_plainly_fade_with_reduced_motion() {
        let (a, b) = (words("Sample Pines", None, None), words("Sample Pier", None, None));
        let at = Instant::now();
        let after = |ms: u64| at + Duration::from_millis(ms);
        for how in [How::Wave, How::Fade] {
            let mut t = Turns { now: None, before: None, since: None, how: How::Fade };
            assert!(t.look(at).is_none());
            t.says(Some(a.clone()), how, at);
            t.says(Some(a.clone()), how, after(300));
            assert_eq!(t.look(after(600)), Some(Look { now: Some(&a), before: None, part: 1.0, alpha: 1.0 }), "the same words begin nothing");
            t.says(Some(b.clone()), how, after(1000));
            let look = t.look(after(1150)).unwrap();
            match how {
                How::Wave => assert!(look.now == Some(&b) && look.before == Some(&a) && look.alpha == 1.0 && (look.part - 0.25).abs() < 0.01, "{look:?}"),
                How::Fade => assert!(look.now == Some(&a) && look.before.is_none() && look.part == 1.0 && (look.alpha - 0.5).abs() < 0.01, "{look:?}"),
            }
            assert!(t.look(after(1450)).is_some_and(|l| l.now == Some(&b)));
            assert_eq!(t.look(after(1600)), Some(Look { now: Some(&b), before: None, part: 1.0, alpha: 1.0 }));
            t.says(None, how, after(2000));
            assert!(t.look(after(2100)).is_some());
            assert!(t.look(after(2600)).is_none(), "a night has no label");
        }
        assert_eq!(Words::of(&super::super::worlds::show::night(1)), None);
    }
}
