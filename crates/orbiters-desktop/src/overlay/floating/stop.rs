//! "Stop translating" (batch 1213): while live translation reads the view and no menu is up (N4N0's, VRChat's, SteamVR's
//! dashboard), a small control at the top of the view, in its middle, over where the eyes look. It follows the head lazily
//! ([`Lazy`]): a turn of the head within a few degrees leaves it where it is, a larger one brings it back to the top centre
//! with a slow spring, so it neither swims with every small movement nor stays behind. No frame: a quiet capsule, faint
//! until a laser is on it, small enough to stay out of VRChat's HUD (its microphone and notifications are low on the left).
//! One pull of a trigger with a laser on it turns live translation off ([`crate::footprint_view::TurnOff::Translation`]);
//! it goes at once.

use super::space::{self, Follow, Quad, V3};
use crate::overlay::{Canvas, Presenter, SharedCtx};
use crate::state::VideoMic;
use egui::{pos2, vec2, Align2, Rect};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::anim::Spring;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};

/// What it says.
/// Where it is while it shows (tracking space), for live translation to keep out of what it reads: it is ours, not a sign of
/// the world, and its words read back would be translated over itself (seen in the VR sandbox, 2026-12-12).
pub static PLACED: std::sync::Mutex<Option<Quad>> = std::sync::Mutex::new(None);

pub const WORDS: &str = orbiters_i18n::mark("Stop translating");
/// Its size in the play space and its picture's: about 11° wide at its distance, a laser's easy mark.
pub const WIDTH_M: f32 = 0.22;
pub const PX: [u32; 2] = [440, 96];
/// With the line about the microphone under it ([`crate::overlay::mic_line`]).
const LINE_PX: [u32; 2] = [440, 232];
/// How far before the eyes, and how far over their line (radians): near the top of a headset's view, clear of its edge.
pub const DISTANCE_M: f32 = 1.1;
pub const ABOVE: f32 = 24.0 * std::f32::consts::PI / 180.0;
/// A turn of the head (left and right, or up and down) within this leaves it where it is (radians).
pub const SLACK: f32 = 10.0 * std::f32::consts::PI / 180.0;
/// Its slow spring back to the top centre: critically damped, settled in about a second and a half.
pub const LAZY: Spring = Spring { stiffness: 30.0, damping: 11.0, mass: 1.0 };
/// Its alpha at rest and with a laser on it: faint, then plain.
pub const REST_ALPHA: f32 = 0.55;
pub const POINTED_ALPHA: f32 = 1.0;
/// Over the world's translations, under the lasers, as the band before the eyes.
const SORT_ORDER: u32 = 12;
/// Moved less than this (metres, and 1 − cosine of a turn) since SteamVR was last told, it is not told again.
const STILL_M: f32 = 0.001;
const STILL_TURN: f32 = 0.0002;

pub fn height_m() -> f32 {
    Face::Translating.height_m()
}

/// The heading (0 looking down −Z, positive to the right) and the pitch (positive up) of where `head` looks.
pub fn heading_pitch(head: &Matrix34) -> (f32, f32) {
    let back = space::axis(head, 2);
    let ahead = [-back[0], -back[1], -back[2]];
    (ahead[0].atan2(-ahead[2]), ahead[1].clamp(-1.0, 1.0).asin())
}

/// The way of a heading and a pitch, as [`heading_pitch`] reads them.
pub fn way(heading: f32, pitch: f32) -> V3 {
    [heading.sin() * pitch.cos(), pitch.sin(), -heading.cos() * pitch.cos()]
}

/// `a − b` taken the short way round (radians).
fn turned(a: f32, b: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    (a - b + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI
}

/// The lazy follow: where it aims (a heading and a pitch it springs towards), held while the head stays within
/// [`SLACK`] of it, taken again from the head when it goes further.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lazy {
    heading: Follow,
    pitch: Follow,
    aim: Option<(f32, f32)>,
}

impl Lazy {
    /// `dt` seconds on, the eyes at `head` (`live`: not the reduced motion setting's, where it jumps): where it is.
    pub fn step(&mut self, head: &Matrix34, dt: f32, live: bool) -> Matrix34 {
        let (h, p) = heading_pitch(head);
        let p = p.clamp(-1.2, 1.0);
        let aim = match self.aim {
            None => {
                self.heading = Follow::at(h);
                self.pitch = Follow::at(p);
                (h, p)
            }
            // Further than the slack from where it aims (or the pitch): aim where the head looks now, unwrapped
            // beside where it is so that the spring takes the short way round.
            Some((ah, ap)) if turned(h, ah).abs() > SLACK || (p - ap).abs() > SLACK => (self.heading.value + turned(h, self.heading.value), p),
            Some(aim) => aim,
        };
        self.aim = Some(aim);
        if live {
            self.heading.step(aim.0, dt, LAZY);
            self.pitch.step(aim.1, dt, LAZY);
        } else {
            self.heading = Follow::at(aim.0);
            self.pitch = Follow::at(aim.1);
        }
        let eyes = space::position(head);
        let at = space::add(eyes, space::scale(way(self.heading.value, self.pitch.value + ABOVE), DISTANCE_M));
        space::facing(at, eyes, [0.0, 1.0, 0.0]).unwrap_or_else(|| space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], at))
    }

    /// Put away: it comes back straight at the top centre.
    pub fn reset(&mut self) {
        self.aim = None;
    }
}

/// What the capsule says: "Stop translating", or, while a first-person video records in the headset (batch 1214), its time;
/// a press stops that video. Only one at a time: the recording's, while there is one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Face {
    #[default]
    Translating,
    /// `no_sound`: the video has no game sound (no per-app sound on this Windows), said beside the time (REC-04).
    /// `hidden`: VRChat is not in view (the dashboard, another application): the video is black meanwhile (REC-03).
    /// `mic`: the video's microphone, at its right end: a pull there turns it on or off, the rest of it stops the video (batch 1246).
    /// `line`: the person is told under it that their microphone is recorded, with its Turn off.
    Recording { seconds: u64, no_sound: bool, hidden: bool, mic: Option<VideoMic>, line: bool },
    ViewRestored { seconds: u64, no_sound: bool, mic: Option<VideoMic> },
}

/// From where along the capsule (0 to 1) its microphone is.
const MIC_FROM: f32 = 0.79;

impl Face {
    fn mic(self) -> Option<VideoMic> {
        match self {
            Face::Translating => None,
            Face::Recording { mic, .. } | Face::ViewRestored { mic, .. } => mic,
        }
    }

    fn line(self) -> bool {
        matches!(self, Face::Recording { line: true, .. })
    }

    /// Its picture's size.
    pub fn px(self) -> [u32; 2] {
        if self.line() { LINE_PX } else { PX }
    }

    pub fn height_m(self) -> f32 {
        WIDTH_M * self.px()[1] as f32 / self.px()[0] as f32
    }

    /// What a pull at `uv` (0 to 1 from its picture's top left) does while it says a recording: the capsule stops the video but for its microphone's
    /// end, and beside the line's own button nothing happens.
    pub fn press(self, uv: [f32; 2]) -> Option<Press> {
        let [w, h] = self.px().map(|n| n as f32);
        let at = pos2(uv[0] * w, uv[1] * h);
        if at.y > PX[1] as f32 {
            return crate::overlay::mic_line::button(line_row(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)))).contains(at).then_some(Press::Mic(VideoMic::On));
        }
        Some(self.mic().filter(|_| uv[0] >= MIC_FROM).map_or(Press::Stop, Press::Mic))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Stop,
    Mic(VideoMic),
}

/// Where the line is in the capsule's picture `all`.
fn line_row(all: Rect) -> Rect {
    let k = all.width() / LINE_PX[0] as f32;
    Rect::from_min_max(pos2(all.left() + 6.0 * k, all.top() + (PX[1] as f32 - 6.0) * k), pos2(all.right() - 6.0 * k, all.bottom() - 12.0 * k))
}

pub struct Stop {
    face: Face,
    handle: vr::OverlayHandle,
    canvas: Option<Canvas>,
    presented: crate::overlay::presented::Presented,
    lazy: Lazy,
    /// Where SteamVR was last told it is.
    told: Option<Matrix34>,
    placed_published: Option<Quad>,
    visible: bool,
    alpha: f32,
    /// What its picture shows: a laser on it, the language, its face.
    drawn: Option<(bool, orbiters_i18n::Language, Face)>,
}

impl Stop {
    pub fn new(overlay: &vr::Overlay, key: &str) -> anyhow::Result<Self> {
        let handle = crate::overlay::slots::create(overlay, &format!("{key}.stop-translating"), "Orbiters stop translating").map_err(|c| crate::overlay::slots::failed("stop translating: SteamVR overlay error", c))?; // i18n: not shown (a name for SteamVR)
        let _ = overlay.set_width_in_meters(handle, WIDTH_M);
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, SORT_ORDER);
        Ok(Self { face: Face::Translating, handle, canvas: None, presented: Default::default(), lazy: Lazy::default(), told: None, placed_published: None, visible: false, alpha: 0.0, drawn: None })
    }

    pub fn destroy(&self, overlay: &vr::Overlay) {
        *orbiters_core::locks::Locked::locked(&PLACED) = None;
        let _ = overlay.destroy(self.handle);
    }

    pub(in crate::overlay) fn evict(&mut self, presenter: &mut Presenter) {
        if self.canvas.take().is_some() || self.drawn.is_some() {
            presenter.forget(self.handle);
            self.drawn = None;
            self.presented = Default::default();
        }
    }

    /// Where it is this turn, the eyes at `head` (`None`, or `shown` false, hides it), `dt` seconds after the last.
    /// Returns it as a target.
    pub fn place(&mut self, overlay: &vr::Overlay, shown: bool, head: Option<&Matrix34>, dt: f32, live: bool) -> Option<Quad> {
        let quad = self.place_quad(overlay, shown, head, dt, live);
        if self.placed_published != quad {
            self.placed_published = quad;
            *orbiters_core::locks::Locked::locked(&PLACED) = quad;
        }
        quad
    }

    fn place_quad(&mut self, overlay: &vr::Overlay, shown: bool, head: Option<&Matrix34>, dt: f32, live: bool) -> Option<Quad> {
        let Some(head) = head.filter(|_| shown) else {
            self.lazy.reset();
            self.told = None;
            if self.visible {
                let _ = overlay.hide(self.handle);
                self.visible = false;
            }
            return None;
        };
        let at = self.lazy.step(head, dt, live);
        if !self.told.is_some_and(|told| space::near(&told, &at, STILL_M, STILL_TURN)) && overlay.set_transform_absolute(self.handle, &at).is_ok() {
            self.told = Some(at);
        }
        if !self.visible {
            let _ = overlay.set_alpha(self.handle, REST_ALPHA);
            self.alpha = REST_ALPHA;
            self.visible = overlay.show(self.handle).is_ok();
        }
        Some(Quad { transform: at, width: WIDTH_M, height: self.face.height_m() })
    }

    /// Its picture with a laser on it or not (`pointed`), painted when that changed; its alpha with it.
    pub(in crate::overlay) fn paint(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>, pointed: bool) {
        if !self.visible {
            if self.canvas.is_some() {
                self.evict(presenter);
            }
            return;
        }
        let px = self.face.px();
        if self.drawn.is_some_and(|(_, _, face)| face.px() != px) {
            self.evict(presenter);
        }
        // (What is to be read is plain at once.)
        let alpha = if pointed || self.face.line() { POINTED_ALPHA } else { REST_ALPHA };
        if self.alpha != alpha && overlay.set_alpha(self.handle, alpha).is_ok() {
            self.alpha = alpha;
        }
        if let Some(canvas) = self.canvas.as_ref() {
            if !canvas.pixels().is_empty() {
                self.presented.hand_over(None, std::time::Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), px[0], px[1], r));
            }
        }
        let look = (pointed, orbiters_i18n::language(), self.face);
        if self.drawn == Some(look) {
            return;
        }
        let face = self.face;
        let ctx = shared.get_or_insert_with(SharedCtx::new).clone();
        let canvas = self.canvas.get_or_insert_with(|| Canvas::with_shared(ctx, px[0], px[1], 1.0));
        for _ in 0..if self.drawn.is_none() { 2 } else { 1 } {
            canvas.paint(0.0, |p| paint_face(p, Rect::from_min_size(pos2(0.0, 0.0), vec2(px[0] as f32, px[1] as f32)), pointed, face));
        }
        let changed = if self.drawn.is_none() { Some([0, 0, px[0], px[1]]) } else { canvas.damage() };
        self.presented.hand_over(changed, std::time::Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), px[0], px[1], r));
        self.drawn = Some(look);
    }

    /// The picture that shows is the current one (it may be pressed).
    pub fn current(&self) -> bool {
        self.presented.current()
    }

    /// What it says from now on (painted at its next [`Stop::paint`]).
    pub fn set_face(&mut self, face: Face) {
        self.face = face;
    }

    /// It shows now (placed, its picture handed to SteamVR).
    pub fn showing(&self) -> bool {
        self.visible && self.drawn.is_some()
    }
}

/// Its face, in a picture of [`PX`] (or the desktop's, scaled by its painter): a capsule of the theme's darkest ink, no
/// outline, the translate mark struck through and the words; a laser on it lights the capsule a little and the words fully.
pub fn paint(p: &egui::Painter, pointed: bool) {
    paint_in(p, Rect::from_min_size(pos2(0.0, 0.0), vec2(PX[0] as f32, PX[1] as f32)), pointed);
}

/// [`paint`] in `all` (the desktop's chip, at its own size): every measure in proportion to its height.
pub fn paint_in(p: &egui::Painter, all: Rect, pointed: bool) {
    paint_face(p, all, pointed, Face::Translating);
}

/// The capsule with `face`: "Stop translating", or a recording's Stop square and its time (batch 1214).
pub fn paint_face(p: &egui::Painter, all: Rect, pointed: bool, face: Face) {
    let (seconds, no_sound, hidden) = match face {
        Face::Translating => return paint_translating(p, all, pointed),
        Face::Recording { seconds, no_sound, hidden, .. } => (seconds, no_sound, hidden),
        Face::ViewRestored { seconds, no_sound, .. } => (seconds, no_sound, false),
    };
    let k = all.height() / face.px()[1] as f32;
    let whole = all.shrink(6.0 * k);
    let r = Rect::from_min_size(whole.min, vec2(whole.width(), (PX[1] as f32 - 12.0) * k));
    let fill = if pointed { theme::mix(theme::ink_950(), theme::fg(), 0.16) } else { theme::alpha(theme::ink_950(), if face.line() { 0.92 } else { 0.78 }) };
    p.rect_filled(whole, r.height() / 2.0, fill);
    if face.line() {
        crate::overlay::mic_line::paint(p, line_row(all), 27.0 * k, theme::fg());
    }
    let ink = if pointed || face.line() { theme::fg() } else { theme::fg_2() };
    let time = orbiters_ui::format::duration(seconds as f64);
    let mut words = if matches!(face, Face::ViewRestored { .. }) {
        orbiters_i18n::tr!("View restored · {time}", time = time)
    } else {
        orbiters_i18n::tr!("Recording · {time}", time = time)
    };
    if hidden {
        words = format!("{words} · {}", orbiters_i18n::tr("VRChat not in view"));
    } else if no_sound {
        words = format!("{words} · {}", orbiters_i18n::tr("No game sound"));
    }
    // The microphone's own part at the right end, as a second button.
    let mut r = r;
    if let Some(mic) = face.mic() {
        let from = all.left() + all.width() * MIC_FROM;
        let end = Rect::from_min_max(pos2(from, r.top() + 8.0 * k), pos2(r.right() - 8.0 * k, r.bottom() - 8.0 * k));
        let lit = match mic {
            VideoMic::On => theme::fg(),
            VideoMic::Off => theme::fg_3(),
            VideoMic::Missing => theme::WARN,
        };
        p.rect_filled(end, end.height() / 2.0, theme::alpha(theme::fg(), if mic == VideoMic::On { 0.2 } else { 0.08 }));
        widgets::icon(p, end.center(), mic.icon(), end.height() * 0.55, lit);
        r.max.x = from;
    }
    let mark = r.height() * 0.3;
    let room = r.width() - r.height() * 0.5 - mark - 30.0 * k;
    let size = crate::mismatch::fitting(p, &words, &[32.0 * k, 30.0 * k, 28.0 * k, 26.0 * k, 24.0 * k, 22.0 * k], room);
    let text = Txt::new(&words, size).weight(weight::SEMIBOLD).color(ink);
    let wide = p.layout_no_wrap(words.clone(), egui::FontId::proportional(size), ink).size().x.min(room);
    let start = r.center().x - (mark + 14.0 * k + wide) / 2.0;
    // Its Stop: the square a press does, in the recording's red.
    p.rect_filled(Rect::from_center_size(pos2(start + mark / 2.0, r.center().y), vec2(mark, mark)), 4.0 * k, theme::REC);
    widgets::text_truncated(p, pos2(start + mark + 14.0 * k, r.center().y), Align2::LEFT_CENTER, &text, room + 4.0);
}

fn paint_translating(p: &egui::Painter, all: Rect, pointed: bool) {
    let k = all.height() / PX[1] as f32;
    let r = all.shrink(6.0 * k);
    let fill = if pointed { theme::mix(theme::ink_950(), theme::fg(), 0.16) } else { theme::alpha(theme::ink_950(), 0.78) };
    p.rect_filled(r, r.height() / 2.0, fill);
    let ink = if pointed { theme::fg() } else { theme::fg_2() };
    let words = orbiters_i18n::tr(WORDS);
    let mark = r.height() * 0.42;
    let room = r.width() - r.height() * 0.5 - mark - 30.0 * k;
    let size = crate::mismatch::fitting(p, words, &[32.0 * k, 30.0 * k, 28.0 * k, 26.0 * k, 24.0 * k, 22.0 * k], room);
    let text = Txt::new(words, size).weight(weight::SEMIBOLD).color(ink);
    let wide = p.layout_no_wrap(words.to_string(), egui::FontId::proportional(size), ink).size().x.min(room);
    let start = r.center().x - (mark + 14.0 * k + wide) / 2.0;
    let at = pos2(start + mark / 2.0, r.center().y);
    widgets::icon(p, at, icons::TRANSLATE, mark, ink);
    // Struck through: what it does, translation off.
    let s = mark * 0.55;
    p.line_segment([at + vec2(-s, s), at + vec2(s, -s)], egui::Stroke::new(3.5 * k, fill.to_opaque()));
    p.line_segment([at + vec2(-s, s), at + vec2(s, -s)], egui::Stroke::new(2.0 * k, ink));
    widgets::text_truncated(p, pos2(start + mark + 14.0 * k, r.center().y), Align2::LEFT_CENTER, &text, room + 4.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looking(heading: f32, pitch: f32) -> Matrix34 {
        let eyes = [0.0, 1.6, 0.0];
        let ahead = way(heading, pitch);
        // A head pose whose −Z is `ahead`, level.
        let z = space::scale(ahead, -1.0);
        let x = space::unit(space::cross([0.0, 1.0, 0.0], z)).unwrap();
        space::from_axes(x, space::cross(z, x), z, eyes)
    }

    /// Where it is as seen from `head`: degrees right of where the eyes look, and up.
    fn seen(at: &Matrix34, head: &Matrix34) -> (f32, f32) {
        let local = space::apply(&space::inverse(head), space::position(at));
        ((local[0]).atan2(-local[2]).to_degrees(), local[1].atan2((local[0] * local[0] + local[2] * local[2]).sqrt()).to_degrees())
    }

    fn deg(d: f32) -> f32 {
        d.to_radians()
    }

    #[test]
    fn it_comes_at_the_top_centre_of_the_view_facing_the_eyes() {
        for (h, p) in [(0.0, 0.0), (deg(130.0), deg(-20.0)), (deg(-170.0), deg(15.0))] {
            let head = looking(h, p);
            let at = Lazy::default().step(&head, 0.011, true);
            let (right, up) = seen(&at, &head);
            assert!(right.abs() < 0.1, "centred: {right}");
            assert!((up - ABOVE.to_degrees()).abs() < 0.1, "over the eyes' line: {up}");
            let distance = space::length(space::sub(space::position(&at), space::position(&head)));
            assert!((distance - DISTANCE_M).abs() < 1e-3);
            let towards = space::unit(space::sub(space::position(&head), space::position(&at))).unwrap();
            assert!(space::dot(space::axis(&at, 2), towards) > 0.999, "its face to the eyes");
        }
    }

    #[test]
    fn small_turns_of_the_head_leave_it_where_it_is() {
        let mut lazy = Lazy::default();
        let first = lazy.step(&looking(0.0, 0.0), 0.011, true);
        // Glancing about within the slack, for two seconds: it stays put in the room.
        for i in 0..180 {
            let t = i as f32 / 90.0;
            let head = looking(deg(8.0) * (t * 3.0).sin(), deg(7.0) * (t * 2.0).cos());
            let at = lazy.step(&head, 1.0 / 90.0, true);
            assert!(space::near(&at, &first, 1e-4, 1e-6) || space::length(space::sub(space::position(&at), space::position(&first))) < 1e-4, "it moved at {t} s");
        }
    }

    #[test]
    fn a_large_turn_brings_it_back_to_the_top_centre_slowly() {
        let mut lazy = Lazy::default();
        lazy.step(&looking(0.0, 0.0), 0.011, true);
        let head = looking(deg(60.0), deg(-10.0));
        // At once it lags (lazy), never jumps there.
        let at = lazy.step(&head, 1.0 / 90.0, true);
        let (right, _) = seen(&at, &head);
        assert!(right < -55.0, "it lags behind the turn: {right}");
        // Within two seconds it is back at the top centre, without overshooting past the middle on the way.
        let mut most = f32::MIN;
        for _ in 0..180 {
            let at = lazy.step(&head, 1.0 / 90.0, true);
            most = most.max(seen(&at, &head).0);
        }
        let at = lazy.step(&head, 1.0 / 90.0, true);
        let (right, up) = seen(&at, &head);
        assert!(right.abs() < 0.5 && (up - ABOVE.to_degrees()).abs() < 0.5, "settled at the top centre: {right} {up}");
        assert!(most < 1.0, "no swing past the middle: {most}");
        // Through the back (from 170° to −170°): the short way round, 20° and not 340°.
        let mut lazy = Lazy::default();
        lazy.step(&looking(deg(170.0), 0.0), 0.011, true);
        let head = looking(deg(-170.0), 0.0);
        for _ in 0..30 {
            let at = lazy.step(&head, 1.0 / 90.0, true);
            assert!(seen(&at, &head).0.abs() <= 20.5, "the long way round");
        }
    }

    #[test]
    fn with_reduced_motion_it_jumps_and_after_a_rest_it_comes_back_centred() {
        let mut lazy = Lazy::default();
        lazy.step(&looking(0.0, 0.0), 0.011, false);
        let head = looking(deg(90.0), 0.0);
        let (right, _) = seen(&lazy.step(&head, 0.011, false), &head);
        assert!(right.abs() < 0.1, "reduced motion: there at once");
        lazy.reset();
        let head = looking(deg(-45.0), deg(5.0));
        let (right, up) = seen(&lazy.step(&head, 0.011, true), &head);
        assert!(right.abs() < 0.1 && (up - ABOVE.to_degrees()).abs() < 0.1);
    }

    #[test]
    fn beside_the_lines_button_a_pull_does_nothing() {
        let face = Face::Recording { seconds: 1, no_sound: false, hidden: false, mic: None, line: true };
        let [w, h] = face.px().map(|n| n as f32);
        let at = crate::overlay::mic_line::button(line_row(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)))).center();
        assert_eq!(face.press([at.x / w, at.y / h]), Some(Press::Mic(VideoMic::On)));
        assert_eq!(face.press([0.2, at.y / h]), None, "on its words");
        assert_eq!(face.press([0.9, 0.2]), Some(Press::Stop));
    }
}
