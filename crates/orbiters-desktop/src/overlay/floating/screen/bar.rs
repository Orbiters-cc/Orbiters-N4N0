//! What the computer's screen is held and set with: round buttons hanging free under it, there only while a laser is on the screen or on
//! them. From the left: which monitor or window, the keyboard, the next click a right one; smaller, the handle (a pull or a grip on it takes the screen), larger; how
//! much it is bent, on a hand or in the room; and close. Under them, when asked for, the keyboard ([`super::keys`]) or what can be shown
//! ([`super::source`]). Each has the size of a laser's easy mark wherever the screen is ([`scale_at`]).

use super::keys::{self, Labels, Waiting};
use super::source::{Choice, Source};
use crate::overlay::floating::space::{self, Follow, Quad};
use crate::overlay::{presented::Presented, Canvas, Presenter, SharedCtx};
use egui::{pos2, vec2, Align2, Pos2, Rect};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::anim::Spring;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, paint::fill_squircle, widgets};
use std::time::Instant;

/// The buttons' row, in the picture's pixels.
pub const WIDE: u32 = 1064;
const ROW: f32 = 104.0;
/// A button's disc, the space between two, and the wider one between two groups.
const DISC: f32 = 88.0;
const GAP: f32 = 16.0;
const APART: f32 = 40.0;
const HANDLE_W: f32 = 160.0;
/// A key's side with its share of the space round it, and that space.
const KEY: f32 = WIDE as f32 / keys::WIDE;
const KEY_GAP: f32 = 6.0;
/// What can be shown, two in a row.
const CHOICE_H: f32 = 72.0;
/// The line that says why a press did nothing.
const SAID_H: f32 = 64.0;
/// The space over what is under the buttons.
const UNDER: f32 = 14.0;
/// Said when the program pointed at runs as administrator: Windows keeps every press of a program that does not from it.
pub const REFUSED: &str = orbiters_i18n::mark("This program runs as administrator: Windows keeps your clicks and keys from it");
/// Said while what was chosen cannot be captured.
const NO_PICTURE: &str = orbiters_i18n::mark("No picture yet");
/// Metres of the play space for a pixel, a metre away: a disc is then about 2.5 degrees wide.
const METRES: f32 = 0.044 / DISC;
/// Over the screen (5), under Orbiters' menus (10 to 16).
const SORT_ORDER: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Which,
    Keyboard,
    /// The next click is a right one.
    RightClick,
    Smaller,
    Handle,
    Larger,
    Bend,
    Hand,
    Close,
    /// A key, by [`keys::key`]'s number.
    Key(usize),
    /// Something to show, by its number among those offered.
    Choice(usize),
}

impl Part {
    /// The buttons, from the left; those after `true` begin a group.
    pub const ROW: [(Part, bool); 9] =
        [(Part::Which, false), (Part::Keyboard, false), (Part::RightClick, false), (Part::Smaller, true), (Part::Handle, false), (Part::Larger, false), (Part::Bend, true), (Part::Hand, false), (Part::Close, true)];

    fn wide(self) -> f32 {
        if self == Part::Handle { HANDLE_W } else { DISC }
    }

    /// Its place in the bar's picture.
    pub fn rect(self) -> Rect {
        let space = |i: usize, group: bool| if i == 0 { 0.0 } else if group { APART } else { GAP };
        match self {
            Part::Key(n) => {
                let (mut n, mut y) = (n, ROW + UNDER);
                for row in keys::ROWS {
                    if n < row.len() {
                        let x: f32 = row[..n].iter().map(|k| k.wide * KEY).sum();
                        return Rect::from_min_size(pos2(x, y), vec2(row[n].wide * KEY, KEY)).shrink(KEY_GAP / 2.0);
                    }
                    n -= row.len();
                    y += KEY;
                }
                Rect::NOTHING
            }
            Part::Choice(n) => {
                let half = WIDE as f32 / 2.0;
                Rect::from_min_size(pos2((n % 2) as f32 * half, ROW + UNDER + (n / 2) as f32 * CHOICE_H), vec2(half, CHOICE_H)).shrink(KEY_GAP)
            }
            _ => {
                let whole: f32 = Part::ROW.iter().enumerate().map(|(i, (p, group))| space(i, *group) + p.wide()).sum();
                let mut x = (WIDE as f32 - whole) / 2.0;
                for (i, (part, group)) in Part::ROW.into_iter().enumerate() {
                    x += space(i, group);
                    if part == self {
                        break;
                    }
                    x += part.wide();
                }
                Rect::from_min_size(pos2(x, (ROW - DISC) / 2.0), vec2(self.wide(), DISC))
            }
        }
    }

    /// What is at `uv` of the bar's picture with `under` open. The space between two belongs to the nearer, so that a laser never falls
    /// between them.
    pub fn at([u, v]: [f32; 2], under: &Under) -> Option<Part> {
        let p: Pos2 = pos2(u * WIDE as f32, v * under.px()[1] as f32);
        let more: Box<dyn Iterator<Item = Part>> = match under {
            Under::Nothing | Under::Failing | Under::Refused => Box::new(std::iter::empty()),
            Under::Keys { .. } => Box::new((0..keys::count()).map(Part::Key)),
            Under::Choices { all, .. } => Box::new((0..all.len()).map(Part::Choice)),
        };
        let margin = |part: Part| if matches!(part, Part::Key(_) | Part::Choice(_)) { KEY_GAP } else { GAP / 2.0 };
        Part::ROW.into_iter().map(|(p, _)| p).chain(more).filter(|part| part.rect().expand(margin(*part)).contains(p)).min_by(|a, b| a.rect().distance_to_pos(p).total_cmp(&b.rect().distance_to_pos(p)))
    }
}

/// What hangs under the buttons.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Under {
    #[default]
    Nothing,
    Keys { labels: Labels, waiting: Waiting },
    Choices { all: Vec<Choice>, now: Source },
    /// Nothing can be captured now ([`NO_PICTURE`]).
    Failing,
    /// Why a press did nothing ([`REFUSED`]).
    Refused,
}

impl Under {
    /// The bar's picture with it.
    pub fn px(&self) -> [u32; 2] {
        let more = match self {
            Under::Nothing => 0.0,
            Under::Keys { .. } => UNDER + keys::ROWS.len() as f32 * KEY,
            Under::Choices { all, .. } => UNDER + all.len().div_ceil(2) as f32 * CHOICE_H,
            Under::Failing | Under::Refused => UNDER + SAID_H,
        };
        [WIDE, (ROW + more).ceil() as u32]
    }
}

/// The handle as parts of the whole (u0, v0, u1, v1), and its middle on `bar`.
pub fn handle(bar: &Quad, under: &Under) -> ([f32; 4], space::V3) {
    let (r, [w, h]) = (Part::Handle.rect().expand(GAP / 2.0), under.px().map(|x| x as f32));
    let c = r.center();
    ([r.min.x / w, r.min.y / h, r.max.x / w, r.max.y / h], bar.point(0.0, [c.x / w, c.y / h]))
}

/// How large the bar is where the screen is `far` from the eyes: the same to them wherever it is, within reason.
pub fn scale_at(far: f32) -> f32 {
    far.clamp(0.35, 4.0)
}

/// The bar of `px` pixels under a screen `quad`, `far` from the eyes.
pub fn under(quad: &Quad, far: f32, px: [u32; 2]) -> Quad {
    let k = METRES * scale_at(far);
    let (width, height) = (px[0] as f32 * k, px[1] as f32 * k);
    // A little before the screen, so that it is over it for the eyes too when it is looked at from above.
    let below = quad.height / 2.0 + height / 2.0 + 14.0 * k;
    Quad { transform: space::offset(&quad.transform, [0.0, -below, 0.01]), width, height }
}

pub struct Bar {
    handle: vr::OverlayHandle,
    canvas: Option<Canvas>,
    px: [u32; 2],
    presented: Presented,
    fade: Follow,
    alpha: f32,
    visible: bool,
    told: super::Told,
    drawn: Option<Look>,
}

/// What its picture shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    /// What each hand's laser is on.
    pub hover: [Option<Part>; 2],
    /// The screen is held.
    pub held: bool,
    /// How much it is bent (a step of [`super::BENDS`]), and whether it is on a hand.
    pub bend: usize,
    pub on_hand: bool,
    /// The next click is a right one.
    pub next_right: bool,
    pub under: std::sync::Arc<Under>,
    pub language: orbiters_i18n::Language,
}

impl Bar {
    pub fn new(overlay: &vr::Overlay, key: &str) -> anyhow::Result<Self> {
        let handle = crate::overlay::slots::create(overlay, &format!("{key}.computer-screen.bar"), "Orbiters computer screen's buttons").map_err(|c| crate::overlay::slots::failed("the computer screen's buttons: SteamVR overlay error", c))?; // i18n: not shown (a name for SteamVR)
        let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
        let _ = overlay.set_sort_order(handle, SORT_ORDER);
        let _ = overlay.set_alpha(handle, 0.0);
        Ok(Self { handle, canvas: None, px: [WIDE, ROW as u32], presented: Default::default(), fade: Follow::at(0.0), alpha: 0.0, visible: false, told: Default::default(), drawn: None })
    }

    pub(in crate::overlay) fn destroy(&mut self, overlay: &vr::Overlay, presenter: Option<&mut Presenter>) {
        let _ = overlay.hide(self.handle);
        let _ = overlay.destroy(self.handle);
        if let Some(presenter) = presenter {
            presenter.forget(self.handle);
        }
    }

    /// Where it is this turn, with the controller it rides if any; `shown` fades it in or out (`live` false: at once). Returns it as a target once it can be read.
    pub fn place(&mut self, overlay: &vr::Overlay, at: Quad, on: Option<(u32, Matrix34)>, shown: bool, dt: f32, live: bool) -> Option<Quad> {
        let to = if shown { 1.0 } else { 0.0 };
        if live {
            self.fade.step(to, dt, Spring::SNAPPY);
        } else {
            self.fade = Follow::at(to);
        }
        let alpha = if self.fade.value < 0.01 { 0.0 } else { self.fade.value.min(1.0) };
        if alpha > 0.0 {
            self.told.tell(overlay, self.handle, &at, on);
        }
        if (alpha - self.alpha).abs() >= 0.01 || (alpha == 0.0) != (self.alpha == 0.0) {
            let _ = overlay.set_alpha(self.handle, alpha);
            self.alpha = alpha;
        }
        if (alpha > 0.0) != self.visible {
            let _ = if alpha > 0.0 { overlay.show(self.handle) } else { overlay.hide(self.handle) };
            self.visible = alpha > 0.0;
        }
        (shown && alpha > 0.4 && self.drawn.is_some() && self.presented.current()).then_some(at)
    }

    /// It as it closes with the screen, a `screen` that is `far` from the eyes and rides the controller `on`: none while it does not show.
    #[cfg(windows)]
    pub(super) fn leaves(&self, screen: &Quad, far: f32, on: Option<u32>) -> Option<crate::overlay::closing::Part> {
        let look = self.drawn.as_ref().filter(|_| self.visible && self.alpha > 0.4)?;
        let at = under(screen, far, self.px);
        Some(crate::overlay::closing::Part { handle: self.handle, at: at.transform, width_m: at.width, alpha: self.alpha, on, pieces: pieces(&look.under) })
    }

    /// It is gone at once.
    pub(super) fn went(&mut self, overlay: &vr::Overlay) {
        let _ = overlay.hide(self.handle);
        (self.fade, self.alpha, self.visible) = (Follow::at(0.0), 0.0, false);
    }

    /// Its picture, painted when what it shows changed.
    pub(in crate::overlay) fn paint(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<SharedCtx>, look: Look) {
        if !self.visible {
            return;
        }
        if let Some(canvas) = self.canvas.as_ref().filter(|c| !c.pixels().is_empty()) {
            self.presented.hand_over(None, Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), self.px[0], self.px[1], r));
        }
        if self.drawn.as_ref() == Some(&look) {
            return;
        }
        let px = look.under.px();
        if self.px != px {
            // Another size: a whole picture.
            self.px = px;
            self.drawn = None;
            if let Some(canvas) = self.canvas.as_mut() {
                canvas.resize(px[0], px[1], 1.0);
            }
        }
        let ctx = shared.get_or_insert_with(SharedCtx::new).clone();
        let canvas = self.canvas.get_or_insert_with(|| Canvas::with_shared(ctx, px[0], px[1], 1.0));
        for _ in 0..if self.drawn.is_none() { 2 } else { 1 } {
            canvas.paint(0.0, |p| paint(p, &look));
        }
        let changed = if self.drawn.is_none() { Some([0, 0, px[0], px[1]]) } else { canvas.damage() };
        self.presented.hand_over(changed, Instant::now(), |r| presenter.show_part(overlay, self.handle, canvas.pixels(), px[0], px[1], r));
        self.drawn = Some(look);
    }
}

/// Its buttons, and the keys or the choices under them, as parts of the whole.
#[cfg(windows)]
fn pieces(under: &Under) -> Vec<[f32; 4]> {
    let px = under.px().map(|v| v as f32);
    let more: Vec<Rect> = match under {
        Under::Nothing => Vec::new(),
        Under::Keys { .. } => (0..keys::count()).map(|n| Part::Key(n).rect()).collect(),
        Under::Choices { all, .. } => (0..all.len()).map(|n| Part::Choice(n).rect()).collect(),
        Under::Failing | Under::Refused => vec![Rect::from_min_size(pos2(0.0, ROW + UNDER), vec2(px[0], SAID_H))],
    };
    crate::overlay::closing::pieces(Part::ROW.into_iter().map(|(part, _)| part.rect()).chain(more), vec2(px[0], px[1]))
}

/// Its buttons, as every free one of Orbiters': discs of the theme's darkest ink, lighter under a laser. Nothing round them.
pub fn paint(p: &egui::Painter, look: &Look) {
    let lit = |part: Part| look.hover.contains(&Some(part));
    let ground = |on: bool| if on { theme::mix(theme::ink_950(), theme::fg(), 0.2) } else { theme::alpha(theme::ink_950(), 0.9) };
    for (part, _) in Part::ROW {
        let (r, on) = (part.rect(), lit(part));
        // What is open or set is in the accent, as every switch of Orbiters'.
        let set = match part {
            Part::Which => matches!(*look.under, Under::Choices { .. }),
            Part::Keyboard => matches!(*look.under, Under::Keys { .. }),
            Part::RightClick => look.next_right,
            Part::Hand => look.on_hand,
            Part::Bend => look.bend > 0,
            _ => false,
        };
        let ink = if set { theme::accent() } else if on { theme::fg() } else { theme::fg_2() };
        if part == Part::Handle {
            p.rect_filled(r, r.height() / 2.0, ground(on || look.held));
            p.rect_filled(Rect::from_center_size(r.center(), vec2(84.0, 10.0)), 5.0, if look.held { theme::accent() } else { ink });
            continue;
        }
        p.circle_filled(r.center(), DISC / 2.0, ground(on));
        let glyph = match part {
            Part::Bend => {
                bent(p, r.center(), look.bend, ink);
                continue;
            }
            Part::RightClick => {
                mouse(p, r.center(), ink);
                continue;
            }
            Part::Which => icons::DESKTOP,
            Part::Keyboard => icons::KEYBOARD,
            Part::Smaller => icons::MINUS,
            Part::Larger => icons::PLUS,
            Part::Hand => icons::HAND_PALM,
            _ => icons::X,
        };
        widgets::icon(p, r.center(), glyph, 40.0, ink);
    }
    match &*look.under {
        Under::Nothing => {}
        Under::Failing | Under::Refused => {
            let said = orbiters_i18n::tr(if *look.under == Under::Failing { NO_PICTURE } else { REFUSED });
            let all = Rect::from_min_size(pos2(0.0, ROW + UNDER), vec2(WIDE as f32, SAID_H));
            let size = crate::mismatch::fitting(p, said, &[26.0, 24.0, 22.0, 20.0, 18.0], all.width() - 56.0);
            // As wide as its words.
            let wide = p.layout_no_wrap(said.to_owned(), egui::FontId::proportional(size), theme::fg()).size().x * 1.08 + 56.0;
            let r = Rect::from_center_size(all.center(), vec2(wide.min(all.width()), SAID_H));
            p.rect_filled(r, r.height() / 2.0, ground(false));
            words(p, r.shrink2(vec2(26.0, 0.0)), said, &[size], theme::fg());
        }
        Under::Keys { labels, waiting } => {
            for n in 0..keys::count() {
                let (part, Some(key)) = (Part::Key(n), keys::key(n)) else { continue };
                let (r, waits) = (part.rect(), waiting.has(key));
                fill_squircle(p, r, 16.0, if waits { theme::accent() } else { ground(lit(part)) });
                let ink = if waits { theme::ink_950() } else { theme::fg() };
                match face(key) {
                    Face::Icon(glyph) => widgets::icon(p, r.center(), glyph, 26.0, ink),
                    Face::Said(said) => words(p, r.shrink(4.0), said, &[20.0, 18.0, 16.0], ink),
                    Face::Typed => words(p, r.shrink(4.0), labels.0.get(n).map_or("", String::as_str), &[28.0, 24.0, 20.0], ink),
                }
            }
        }
        Under::Choices { all, now } => {
            // The main monitor is shown until another is chosen: it is the one that is on then.
            for (n, choice) in all.iter().enumerate() {
                let (part, on) = (Part::Choice(n), choice.source == *now);
                let r = part.rect();
                fill_squircle(p, r, 20.0, ground(lit(part)));
                let ink = if on { theme::accent() } else { theme::fg() };
                let glyph = if matches!(choice.source, Source::Window(_)) { icons::FRAME_CORNERS } else { icons::DESKTOP };
                widgets::icon(p, pos2(r.min.x + 34.0, r.center().y), glyph, 28.0, ink);
                let text = Txt::new(&choice.name, 24.0).weight(weight::SEMIBOLD).color(ink);
                widgets::text_truncated(p, pos2(r.min.x + 62.0, r.center().y), Align2::LEFT_CENTER, &text, r.width() - 80.0);
            }
        }
    }
}

fn words(p: &egui::Painter, r: Rect, words: &str, sizes: &[f32], ink: egui::Color32) {
    if !words.is_empty() {
        let size = crate::mismatch::fitting(p, words, sizes, r.width());
        widgets::text_truncated(p, r.center(), Align2::CENTER_CENTER, &Txt::new(words, size).weight(weight::SEMIBOLD).color(ink), r.width());
    }
}

/// The screen, flat or bent as it is: its sides, nearer, are taller.
fn bent(p: &egui::Painter, c: Pos2, bend: usize, ink: egui::Color32) {
    let deep = [0.0, 6.0, 11.0][bend.min(2)];
    let edge = |up: f32| {
        (0..=16).map(move |i| {
            let t = up * (i as f32 / 8.0 - 1.0);
            c + vec2(t * 20.0, -up * (13.0 + deep * (t * t - 0.6)))
        })
    };
    p.add(egui::Shape::closed_line(edge(1.0).chain(edge(-1.0)).collect(), egui::Stroke::new(3.5, ink)));
}

/// A mouse with its right button filled.
fn mouse(p: &egui::Painter, c: Pos2, ink: egui::Color32) {
    let (body, line) = (Rect::from_center_size(c, vec2(24.0, 34.0)), egui::Stroke::new(3.0, ink));
    let buttons = body.min.y + 14.0;
    let right = Rect::from_min_max(pos2(c.x, body.min.y), pos2(body.max.x, buttons));
    p.rect_filled(right, egui::CornerRadius { ne: 12, ..Default::default() }, ink);
    p.rect_stroke(body, 12.0, line, egui::StrokeKind::Middle);
    p.hline(body.x_range(), buttons, line);
}

enum Face {
    Icon(&'static str),
    /// The words on a keyboard's own caps, the same in every language here.
    Said(&'static str),
    Typed,
}

fn face(key: keys::Key) -> Face {
    let all = [
        (keys::ESC, Face::Said("Esc")),       // i18n: not shown (a key's cap)
        (keys::TAB, Face::Said("Tab")),       // i18n: not shown (a key's cap)
        (keys::CAPS, Face::Said("Caps")),     // i18n: not shown (a key's cap)
        (keys::SHIFT, Face::Said("Shift")),   // i18n: not shown (a key's cap)
        (keys::CTRL, Face::Said("Ctrl")),     // i18n: not shown (a key's cap)
        (keys::WIN, Face::Said("Win")),       // i18n: not shown (a key's cap)
        (keys::ALT, Face::Said("Alt")),       // i18n: not shown (a key's cap)
        (keys::ALT_GR, Face::Said("Alt Gr")), // i18n: not shown (a key's cap)
        (keys::DELETE, Face::Said("Del")),    // i18n: not shown (a key's cap)
        (keys::BACK, Face::Icon(icons::BACKSPACE)),
        (keys::ENTER, Face::Said("Enter")),   // i18n: not shown (a key's cap)
        (keys::UP, Face::Icon(icons::ARROW_UP)),
        (keys::DOWN, Face::Icon(icons::ARROW_DOWN)),
        (keys::LEFT, Face::Icon(icons::ARROW_LEFT)),
        (keys::RIGHT, Face::Icon(icons::ARROW_RIGHT)),
        (keys::SPACE, Face::Said("")),
    ];
    all.into_iter().find(|(k, _)| *k == key).map_or(Face::Typed, |(_, f)| f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unders() -> [Under; 5] {
        let all = (0..super::super::source::MOST).map(|i| Choice { source: Source::Window(i as isize), name: i.to_string() }).collect();
        [Under::Nothing, Under::Keys { labels: keys::plain_labels(), waiting: Waiting::default() }, Under::Choices { all, now: Source::Main }, Under::Failing, Under::Refused]
    }

    #[test]
    fn every_part_is_whole_and_met_where_it_is_painted() {
        for under in unders() {
            let [w, h] = under.px().map(|x| x as f32);
            let all = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            let mut parts: Vec<Part> = Part::ROW.map(|(p, _)| p).to_vec();
            match &under {
                Under::Nothing | Under::Failing | Under::Refused => {}
                Under::Keys { .. } => parts.extend((0..keys::count()).map(Part::Key)),
                Under::Choices { all, .. } => parts.extend((0..all.len()).map(Part::Choice)),
            }
            for (i, a) in parts.iter().enumerate() {
                assert!(all.expand(0.01).contains_rect(a.rect()), "{a:?} {:?}", a.rect());
                let c = a.rect().center();
                assert_eq!(Part::at([c.x / w, c.y / h], &under), Some(*a));
                assert!(parts[i + 1..].iter().all(|b| !a.rect().intersects(b.rect())), "{a:?}");
            }
        }
        #[cfg(windows)]
        assert_eq!(pieces(&Under::Nothing).len(), Part::ROW.len(), "each its own as it closes");
        // Close stands apart: a laser that slips off its neighbour is on nothing before it is on it.
        let between = (Part::Hand.rect().max.x + Part::Close.rect().min.x) / 2.0;
        assert_eq!(Part::at([between / WIDE as f32, 0.5], &Under::Nothing), None);
    }

    #[test]
    fn the_buttons_stay_where_they_are_and_as_large_to_the_eyes_near_and_far() {
        let quad = |far: f32| Quad { transform: space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.5, -far]), width: 1.0, height: 0.56 };
        for far in [0.6, 1.3, 3.0] {
            let mut tops = Vec::new();
            for what in unders() {
                let bar = under(&quad(far), far, what.px());
                let degrees = (bar.width / WIDE as f32 * DISC / far).to_degrees();
                assert!((degrees - 2.52).abs() < 0.1, "{far} m: {degrees}");
                tops.push(space::position(&bar.transform)[1] + bar.height / 2.0);
                let (_, at) = handle(&bar, &what);
                assert!((at[0]).abs() < bar.width / 2.0 && at[1] < 1.5 - 0.28);
            }
            assert!(tops[0] < 1.5 - 0.28, "clear of the screen");
            assert!(tops.iter().all(|t| (t - tops[0]).abs() < 1e-4), "the keyboard opens under the buttons, which stay: {tops:?}");
        }
    }
}
