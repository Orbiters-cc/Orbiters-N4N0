//! VR settings in the headset (batch 1233): the space calibration large at the left, tracking smoothing and the space drag beside
//! it, each with one thing to press first. Smoothing's sliders are a page of their own ([`super::tracking_sheet`]), the drag's
//! buttons another ([`super::space_buttons`]). Words and
//! pictures are `crate::vr_space`'s, the window's too.

use super::*;
use crate::state::Snapshot;
use crate::vr_space::buttons::{Preset, Which};
use crate::vr_space::{self, Art, Ask, Inks, SpaceStatus};
use orbiters_core::settings::{SpacePress, VrSpaceSettings};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpacePick {
    Ask(Ask),
    Page(SpacePage),
    Preset(Preset),
    /// What drags or turns the space.
    Press(Which, Option<SpacePress>),
    Drag(bool),
    Follow(bool),
    /// Walking in SteamVR outside an instance of VRChat's.
    Walk(bool),
    /// What is seen while VRChat starts (`crate::launching`).
    Launching(bool),
    /// Where N4N0 shows, one of the wheel's hands, the watch's wrist ([`super::where_sheet`]).
    Show(crate::where_shown::Where, bool),
    WheelHand(usize, bool),
    Wrist(usize),
}

/// The sheet's own pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpacePage {
    #[default]
    Cards,
    /// Smoothing's sliders.
    Strengths,
    /// What drags and turns the space.
    Buttons,
    /// What there is to calibrate ([`super::ways_sheet`]).
    Ways,
    /// Where N4N0 shows ([`super::where_sheet`]).
    Shows,
}

/// What the sheet draws beside the smoothing's own facts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpaceFacts {
    pub status: SpaceStatus,
    pub settings: VrSpaceSettings,
    pub page: SpacePage,
    pub shown: crate::where_shown::Shown,
}

impl SpaceFacts {
    pub fn of(snap: &Snapshot, page: SpacePage) -> Self {
        Self { status: snap.steamvr.space.clone(), settings: snap.settings.vr_space.clone(), page, shown: crate::where_shown::Shown::of(&snap.settings) }
    }
}

const TOP: f32 = 12.0;
const FOOT: f32 = 564.0;
pub(super) const PAD: f32 = 20.0;
pub(super) const HIGH: f32 = 58.0;
pub(super) const LEFT: Rect = Rect { min: Pos2 { x: 24.0, y: TOP }, max: Pos2 { x: 506.0, y: FOOT } };
pub(super) const RIGHT_X: f32 = 518.0;
pub(super) const RIGHT: f32 = 1000.0;

/// The walk's card: its switch, and its words beside it.
const WALK: f32 = 74.0;

struct Places {
    calibration: Option<Rect>,
    smoothing: Rect,
    /// The way to where N4N0 shows, and beside it what is seen while VRChat starts.
    shows: Rect,
    launching: Rect,
    walk: Rect,
    drag: Rect,
}

/// The low row of the right column: two parts beside each other.
fn halves(y: f32) -> [Rect; 2] {
    let wide = (RIGHT - RIGHT_X - 8.0) / 2.0;
    [0.0, 1.0].map(|k| r(RIGHT_X + k * (wide + 8.0), y, wide, HIGH))
}

fn places(facts: &Facts) -> Places {
    if facts.space.status.calibration == vr_space::Calibration::Absent {
        let under = TOP + WALK + 8.0;
        let [shows, launching] = halves(under);
        return Places {
            calibration: None,
            smoothing: LEFT,
            walk: r(RIGHT_X, TOP, RIGHT - RIGHT_X, WALK),
            shows,
            launching,
            drag: Rect::from_min_max(pos2(RIGHT_X, under + HIGH + 8.0), pos2(RIGHT, FOOT)),
        };
    }
    let [shows, launching] = halves(92.0);
    Places {
        calibration: Some(LEFT),
        smoothing: r(RIGHT_X, TOP, RIGHT - RIGHT_X, 72.0),
        shows,
        launching,
        walk: r(RIGHT_X, 158.0, RIGHT - RIGHT_X, WALK),
        drag: Rect::from_min_max(pos2(RIGHT_X, 168.0 + WALK), pos2(RIGHT, FOOT)),
    }
}

/// A row of buttons at a card's foot, `up` rows from it, sharing its width as `shares`.
pub(super) fn row(card: Rect, up: usize, shares: &[f32]) -> Vec<Rect> {
    let gap = 10.0;
    let wide = card.width() - 2.0 * PAD - gap * (shares.len() - 1) as f32;
    let sum: f32 = shares.iter().sum();
    let y = card.bottom() - PAD + 4.0 - HIGH - up as f32 * (HIGH + gap);
    let mut x = card.left() + PAD;
    shares
        .iter()
        .map(|share| {
            let w = wide * share / sum;
            let at = r(x, y, w, HIGH);
            x += w + gap;
            at
        })
        .collect()
}

pub(super) fn pick(p: SpacePick) -> Action {
    Action::Set(Pick::Space(p))
}

pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    let places = places(facts);
    let space = &facts.space;
    if let (Some(card), Some(view)) = (places.calibration, space.status.view()) {
        for (up, buttons) in foot(&view).into_iter().enumerate() {
            let shares: Vec<f32> = if buttons.len() == 2 { vec![1.5, 1.0] } else { vec![1.0] };
            for (rect, ((ask, icon, label), main)) in row(card, up, &shares).into_iter().zip(buttons) {
                out.push(Item { action: pick(SpacePick::Ask(ask)), rect, look: Look::SpaceButton { icon, label, main } });
            }
        }
        let stack = stack(card, &view);
        if let Some(rect) = stack.follow {
            out.push(Item { action: pick(SpacePick::Follow(!space.settings.follow)), rect, look: Look::SpaceSwitch(space.settings.follow) });
        }
        for (which, (rect, way)) in stack.ways.into_iter().flatten().zip(vr_space::ways()).enumerate() {
            out.push(Item { action: pick(SpacePick::Ask(way.ask)), rect, look: Look::SpaceWay(which) });
        }
    }
    if let Some((on, ..)) = &facts.tracking {
        out.push(Item { action: Action::Set(Pick::Smoothing(!on)), rect: switch_rect(places.smoothing), look: Look::SpaceSwitch(*on) });
    }
    // Without the driver the tiles' own smoothing is still there.
    let strengths = if places.calibration.is_some() { beside_its_words(places.smoothing) } else { row(places.smoothing, 0, &[1.0])[0] };
    out.push(Item { action: pick(SpacePick::Page(SpacePage::Strengths)), rect: strengths, look: Look::SpaceButton { icon: icons::SLIDERS_HORIZONTAL, label: tr("Strengths"), main: false } });
    out.push(Item { action: pick(SpacePick::Page(SpacePage::Shows)), rect: places.shows, look: Look::SpaceButton { icon: icons::EYE, label: tr(crate::where_shown::TITLE), main: false } });
    let launching = places.launching;
    out.push(Item { action: pick(SpacePick::Launching(!space.settings.launching)), rect: r(launching.right() - SWITCH, launching.top(), SWITCH, HIGH), look: Look::SpaceSwitch(space.settings.launching) });
    out.push(Item { action: pick(SpacePick::Walk(!space.settings.walk)), rect: switch_rect(places.walk), look: Look::SpaceSwitch(space.settings.walk) });
    out.push(Item { action: pick(SpacePick::Drag(!space.settings.drag)), rect: switch_rect(places.drag), look: Look::SpaceSwitch(space.settings.drag) });
    let moved = space.status.moved.is_some();
    let mut foot = vec![(SpacePick::Page(SpacePage::Buttons), icons::GAME_CONTROLLER, tr("Change the buttons"))];
    if moved {
        foot.push((SpacePick::Ask(Ask::PutBack), icons::ARROW_COUNTER_CLOCKWISE, tr("Put my space back")));
    }
    // What a jump asks for has a row of its own where there are two already: three in one leave no room for their words.
    let mut jump = jump_button(space);
    if let Some((ask, icon, label)) = jump.take_if(|_| !moved) {
        foot.push((SpacePick::Ask(ask), icon, label));
    }
    for (up, buttons) in [foot, jump.into_iter().map(|(ask, icon, label)| (SpacePick::Ask(ask), icon, label)).collect()].into_iter().enumerate().filter(|(_, b)| !b.is_empty()) {
        for (rect, (action, icon, label)) in row(places.drag, up, &vec![1.0; buttons.len()]).into_iter().zip(buttons) {
            out.push(Item { action: pick(action), rect, look: Look::SpaceButton { icon, label, main: false } });
        }
    }
    out
}

/// What there is to do about a play space that jumped.
fn jump_button(space: &SpaceFacts) -> Option<(Ask, &'static str, &'static str)> {
    match space.status.jumped?.can_undo() {
        true => Some((Ask::UndoJump, icons::ARROW_COUNTER_CLOCKWISE, tr("Undo"))),
        false => space.status.can_shake().then(|| (Ask::QuickShake, icons::CROSSHAIR, tr("Quick calibration"))),
    }
}

/// How wide the switch of a low part is, at its right end.
const SWITCH: f32 = 96.0;

/// The room for the name in the launch screen's part.
fn launching_room(card: Rect) -> f32 {
    card.width() - 16.0 - SWITCH
}

/// A card's switch, at its top right: the whole corner takes the press.
fn switch_rect(card: Rect) -> Rect {
    r(card.right() - 104.0, card.top() + 8.0, 96.0, 58.0)
}

/// Smoothing's button in the low card there is beside the calibration: between its words and its switch.
fn beside_its_words(card: Rect) -> Rect {
    r(card.right() - 112.0 - 152.0, card.top() + 7.0, 152.0, HIGH)
}

type Button = (Ask, &'static str, &'static str);

/// The calibration's rows of buttons, the lowest first: what is to be done or taken back, and Space Calibrator's own switch.
fn foot(view: &vr_space::View) -> Vec<Vec<(Button, bool)>> {
    let first = view.main.into_iter().map(|b| (b, view.calls())).chain(view.other.map(|b| (b, false))).collect();
    [first, view.tool.into_iter().map(|b| (b, false)).collect::<Vec<_>>()].into_iter().filter(|r| !r.is_empty()).collect()
}

/// What stands over those rows, from the foot up: "Keep them lined up", the two ways side by side; and where the words end.
struct Stack {
    follow: Option<Rect>,
    ways: Option<[Rect; 2]>,
    over: f32,
}

/// The sizes the card's title and its line are written in: the first that fits.
const TITLE_SIZES: [f32; 3] = [24.0, 21.0, 18.0];
const TITLE_HIGH: f32 = 60.0;
const LINE_SIZES: [f32; 3] = [17.0, 15.5, 14.0];
/// What a picture beside the words takes: its width with the gap, and its height.
const BESIDE: f32 = 88.0;
const BESIDE_HIGH: f32 = 76.0;

/// Something is told by a small picture beside the words, over the ways.
fn beside(view: &vr_space::View) -> bool {
    !matches!(view.art, Art::Resting)
}

/// Where the words over the ways end when they are as large as they get.
fn words_foot(card: Rect, view: &vr_space::View) -> f32 {
    let picture = beside(view);
    let width = card.width() - 2.0 * PAD - if picture { BESIDE } else { 0.0 };
    let title = TITLE_SIZES.map(|size| measure_wrapped(view.title, &look::font(size, weight::BOLD), width)).into_iter().reduce(|a, b| if a <= TITLE_HIGH { a } else { b }).unwrap_or(0.0);
    let words = title + 5.0 + measure_wrapped(&view.line, &look::font(LINE_SIZES[0], weight::MEDIUM), width);
    card.top() + 14.0 + words.max(if picture { BESIDE_HIGH } else { 0.0 })
}

fn stack(card: Rect, view: &vr_space::View) -> Stack {
    let rows = foot(view).len();
    let mut y = card.bottom() - PAD + 4.0 - rows as f32 * (HIGH + 10.0);
    let follow = view.follow.then(|| {
        y -= 70.0;
        r(card.right() - 104.0, y + 4.0, 96.0, 58.0)
    });
    // The ways have all the room there is under the words, and never less than this.
    let ways = view.ways.then(|| {
        let (least, wide) = (if rows > 1 { 156.0_f32 } else { 178.0 }, (card.width() - 2.0 * PAD - 10.0) / 2.0);
        let high = least.max(y - 6.0 - words_foot(card, view) - 12.0);
        y -= high + 6.0;
        [0.0, 1.0].map(|k| r(card.left() + PAD + k * (wide + 10.0), y, wide, high))
    });
    Stack { follow, ways, over: y - 8.0 }
}

pub(super) fn inks() -> Inks {
    Inks { ink: look::label(), quiet: look::muted(), accent: look::accent(), warn: theme::WARN, ground: look::tile() }
}

/// Text wrapped in a width, at most so many rows; where it ended.
#[allow(clippy::too_many_arguments)]
pub(super) fn lines(p: &Painter, at: Pos2, text: &str, size: f32, strength: f32, color: Color32, width: f32, rows: usize) -> f32 {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), look::font(size, strength), color, width);
    job.wrap.max_rows = rows;
    let galley = p.layout_job(job);
    let height = galley.size().y;
    p.galley(at, galley, color);
    at.y + height
}

/// Text wrapped in what room there is, in the first of these sizes that fits it; where it ended.
#[allow(clippy::too_many_arguments)]
pub(super) fn in_room(p: &Painter, at: Pos2, text: &str, sizes: [f32; 3], strength: f32, color: Color32, room: egui::Vec2) -> f32 {
    let made = |size: f32| p.layout_job(egui::text::LayoutJob::simple(text.to_string(), look::font(size, strength), color, room.x));
    let galley = sizes.into_iter().map(made).reduce(|a, b| if a.size().y <= room.y { a } else { b }).expect("three sizes");
    let height = galley.size().y;
    p.galley(at, galley, color);
    at.y + height
}

/// A card's title beside its switch, smaller where a language's words are longer.
fn title(p: &Painter, card: Rect, words: &str) -> f32 {
    draw_card_title(p, card, words, 112.0)
}

/// A card's title with `beside` of its width left at the right; where what is under it begins.
pub(super) fn draw_card_title(p: &Painter, card: Rect, words: &str, beside: f32) -> f32 {
    let (words, font) = fitted(p, words, 22.0, weight::BOLD, card.width() - PAD - beside, 16.0);
    p.text(pos2(card.left() + PAD, card.top() + 37.0), Align2::LEFT_CENTER, words, font, look::label());
    card.top() + 62.0
}

pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    let places = places(facts);
    for card in places.calibration.into_iter().chain([places.smoothing, places.launching, places.walk, places.drag]) {
        p.tile_filled(card, look::radius(18.0), look::tile());
    }
    if let (Some(card), Some(view)) = (places.calibration, facts.space.status.view()) {
        let (x, width) = (card.left() + PAD, card.width() - 2.0 * PAD);
        let stack = stack(card, &view);
        // The ways have pictures of their own: what stands is told by a small one beside the words, once there is something to show.
        let small = view.ways.then_some(beside(&view));
        let art = match small {
            None => Rect::from_center_size(pos2(card.center().x, card.top() + 18.0 + 102.0), vec2(204.0, 204.0)),
            Some(_) => r(card.right() - PAD - BESIDE_HIGH, card.top() + 14.0, BESIDE_HIGH, BESIDE_HIGH),
        };
        // Pictures here are made as things change: the pair goes along with what has been measured.
        let t = match view.art {
            Art::Moving { done, .. } | Art::Shaking { done, .. } => done as f64 * 14.0 + 0.6,
            _ => 0.0,
        };
        if small != Some(false) {
            vr_space::paint_art(p, art, view.art, t, inks());
        }
        match small {
            None => {
                let y = lines(p, pos2(x, art.bottom() + 14.0), view.title, 25.0, weight::BOLD, look::label(), width, 2);
                lines(p, pos2(x, y + 6.0), &view.line, 17.0, weight::MEDIUM, look::muted(), width, 6);
            }
            Some(beside) => {
                let width = if beside { width - BESIDE } else { width };
                let y = in_room(p, pos2(x, card.top() + 14.0), view.title, TITLE_SIZES, weight::BOLD, look::label(), vec2(width, TITLE_HIGH));
                in_room(p, pos2(x, y + 5.0), &view.line, LINE_SIZES, weight::MEDIUM, look::muted(), vec2(width, stack.over - y - 5.0));
            }
        }
        if let Some(at) = stack.follow {
            let (name, what) = vr_space::follow_words();
            let room = at.left() - 8.0 - x;
            let (name, font) = fitted(p, name, 19.0, weight::SEMIBOLD, room, 14.0);
            p.text(pos2(x, at.top() + 16.0), Align2::LEFT_CENTER, name, font, look::label());
            lines(p, pos2(x, at.top() + 29.0), what, 14.0, weight::MEDIUM, look::muted(), room, 2);
        }
    }
    smoothing(p, places.smoothing, facts, places.calibration.is_none());
    launching(p, places.launching);
    walk(p, places.walk);
    drag(p, places.drag, facts);
}

/// Its name alone, on two rows where it is long: what it is, its caption says.
fn launching(p: &Painter, card: Rect) {
    let made = |size: f32| p.layout_job(egui::text::LayoutJob::simple(crate::launching::switch_words().0.to_string(), look::font(size, weight::SEMIBOLD), look::label(), launching_room(card)));
    let galley = LAUNCHING_SIZES.into_iter().map(made).reduce(|a, b| if a.size().y <= card.height() - 8.0 { a } else { b }).expect("three sizes");
    p.galley(pos2(card.left() + 16.0, card.center().y - galley.size().y / 2.0), galley, look::label());
}

const LAUNCHING_SIZES: [f32; 3] = [19.0, 16.0, 13.5];

fn walk(p: &Painter, card: Rect) {
    let (name, what) = vr_space::walk_words();
    let (x, room) = (card.left() + PAD, card.width() - PAD - 112.0);
    let (name, font) = fitted(p, name, 19.0, weight::SEMIBOLD, room, 14.0);
    p.text(pos2(x, card.top() + 19.0), Align2::LEFT_CENTER, name, font, look::label());
    lines(p, pos2(x, card.top() + 33.0), what, 13.5, weight::MEDIUM, look::muted(), room, 2);
}

fn smoothing(p: &Painter, card: Rect, facts: &Facts, tall: bool) {
    let (x, width) = (card.left() + PAD, card.width() - 2.0 * PAD);
    let line = match &facts.tracking {
        Some((_, _, note)) if note.is_empty() => tr("Less jitter, a little more lag"),
        Some((_, _, note)) => tr(note),
        None => tr(&facts.tracking_note),
    };
    if !tall {
        // As the walk's under it.
        let room = beside_its_words(card).left() - 10.0 - x;
        let (name, font) = fitted(p, tr("Smooth tracking"), 19.0, weight::SEMIBOLD, room, 14.0);
        p.text(pos2(x, card.top() + 18.0), Align2::LEFT_CENTER, name, font, look::label());
        lines(p, pos2(x, card.top() + 32.0), line, 13.5, weight::MEDIUM, look::muted(), room, 2);
        return;
    }
    let y = title(p, card, tr("Smooth tracking"));
    let mut y = lines(p, pos2(x, y), line, 17.0, weight::MEDIUM, look::muted(), width, 2) + 34.0;
    // Room for what each kind is eased by: a glance says it, the button changes it.
    let Some((on, ms, _)) = facts.tracking.as_ref() else { return };
    for (kind, ms) in ms.iter().enumerate() {
        let name = orbiters_n4n0_core::menu::strings::Strings::builtin(orbiters_i18n::language()).get(orbiters_n4n0_core::menu::strings::TRACKING_KINDS[kind]);
        p.text(pos2(x, y), Align2::LEFT_CENTER, name, look::font(19.0, weight::SEMIBOLD), look::label());
        let words = if *ms == 0 { tr("Off").to_string() } else { orbiters_i18n::tr!("{ms} ms", ms = ms) };
        p.text(pos2(x + width, y), Align2::RIGHT_CENTER, words, look::font(19.0, weight::SEMIBOLD), look::label());
        let bar = r(x, y + 20.0, width, 10.0);
        p.rect_filled(bar, look::radius(5.0), look::tile_down());
        let share = *ms as f32 / orbiters_core::settings::TrackingSettings::MAX_MS as f32;
        if share > 0.0 {
            p.rect_filled(r(x, y + 20.0, (width * share).max(10.0), 10.0), look::radius(5.0), if *on { look::accent() } else { look::muted() });
        }
        y += 82.0;
    }
}

/// Under the drag's name: what it is, or what else its buttons do.
fn note(facts: &Facts) -> &'static str {
    let settings = &facts.space.settings;
    let clash = |press| vr_space::buttons::clash(facts.space.status.pads, press);
    match settings.drag {
        true => clash(settings.grab).or_else(|| settings.turn.and_then(clash)).unwrap_or(vr_space::drag_words().1),
        false => vr_space::drag_words().1,
    }
}

fn drag(p: &Painter, card: Rect, facts: &Facts) {
    let y = title(p, card, vr_space::drag_words().0);
    let (x, width) = (card.left() + PAD, card.width() - 2.0 * PAD);
    let moved = facts.space.status.moved_words();
    let status = &facts.space.status;
    let y = match (status.buttons, status.stuck.filter(|_| facts.space.settings.drag)) {
        (Some(buttons), _) => lines(p, pos2(x, y), buttons.words(), 17.0, weight::SEMIBOLD, look::label(), width, 2),
        (None, Some(stuck)) => {
            let (what, how) = stuck.words();
            let y = lines(p, pos2(x, y), what, 17.0, weight::SEMIBOLD, theme::WARN, width, 2);
            lines(p, pos2(x, y), how, 17.0, weight::MEDIUM, look::muted(), width, 2)
        }
        // A jump is told in full.
        (None, None) if status.jumped.is_some() => {
            let (what, how) = status.jumped.map(|j| j.words()).unwrap_or_default();
            let y = lines(p, pos2(x, y + 4.0), what, 21.0, weight::BOLD, look::label(), width, 2);
            lines(p, pos2(x, y + 6.0), &how, 17.0, weight::MEDIUM, look::muted(), width, if status.moved.is_some() { 3 } else { 4 })
        }
        (None, None) => {
            lines(p, pos2(x, y), moved.as_deref().unwrap_or(note(facts)), 17.0, weight::MEDIUM, if moved.is_some() { look::label() } else { look::muted() }, width, 2)
        }
    };
    // Its button has the gestures' place.
    if status.jumped.is_some() {
        return;
    }
    let foot = row(card, 0, &[1.0])[0].top();
    let half = (width - 12.0) / 2.0;
    let mut inks = inks();
    if !facts.space.settings.drag {
        inks.accent = look::muted();
    }
    // The gestures in the middle of what is left.
    let art = (foot - y - 90.0).clamp(40.0, 64.0);
    let high = art + 86.0;
    let top = y + ((foot - y - high) * 0.5).max(4.0);
    for (i, (gesture, name, how)) in vr_space::gestures(&facts.space.settings, facts.space.status.pads).into_iter().enumerate() {
        let left = x + i as f32 * (half + 12.0);
        vr_space::paint_gesture(p, r(left, top, half, art), gesture, inks);
        let (name, font) = fitted(p, name, 18.0, weight::SEMIBOLD, half, 13.0);
        p.text(pos2(left + half * 0.5, top + art + 20.0), Align2::CENTER_CENTER, name, font, look::label());
        let mut job = egui::text::LayoutJob::simple(how, look::font(14.5, weight::MEDIUM), look::muted(), half);
        job.wrap.max_rows = 3;
        job.halign = egui::Align::Center;
        p.galley(pos2(left + half * 0.5, top + art + 33.0), p.layout_job(job), look::muted());
    }
}

/// A button of these cards: a shade over its card, the main one in the accent.
pub(super) fn draw_button(p: &Painter, rect: Rect, icon: &str, label: &str, main: bool, hovered: bool, pressed: bool) {
    let radius = look::radius(14.0);
    let fill = if main { look::accent() } else if pressed { look::tile_down() } else { look::tile_hover() };
    p.tile_filled(rect, radius, fill);
    let ink = if main { look::on_accent() } else { look::label() };
    if hovered {
        p.tile_stroke(rect, radius, Stroke::new(2.0, theme::alpha(ink, 0.6)), egui::StrokeKind::Inside);
    }
    let (label, font) = fitted(p, label, 19.0, weight::SEMIBOLD, rect.width() - 34.0 - 24.0, 13.0);
    let wide = p.layout_no_wrap(label.clone(), font.clone(), ink).size().x;
    let left = rect.center().x - (wide + 34.0) / 2.0;
    widgets::icon(p, pos2(left + 12.0, rect.center().y), icon, 24.0, ink);
    p.text(pos2(left + 34.0, rect.center().y), Align2::LEFT_CENTER, label, font, ink);
}

/// A switch, told by where its knob is as well as by its colour.
pub(super) fn draw_switch(p: &Painter, rect: Rect, on: bool, hovered: bool, pressed: bool) {
    let track = Rect::from_center_size(rect.center(), vec2(72.0, 40.0));
    let fill = if on { look::accent() } else if pressed { look::tile_down() } else { look::tile_hover() };
    p.rect_filled(track, 20.0, fill);
    if hovered || !on {
        p.rect_stroke(track, 20.0, Stroke::new(2.0, if hovered { look::label() } else { look::muted() }), egui::StrokeKind::Inside);
    }
    let at = pos2(if on { track.right() - 20.0 } else { track.left() + 20.0 }, track.center().y);
    p.circle_filled(at, 14.0, if on { look::on_accent() } else { look::label() });
}

pub(super) fn caption(action: Action) -> Option<(String, String)> {
    let Action::Set(Pick::Space(pick)) = action else { return None };
    let (a, b) = match pick {
        SpacePick::Drag(_) => vr_space::drag_words(),
        SpacePick::Follow(_) => vr_space::follow_words(),
        SpacePick::Walk(_) => vr_space::walk_words(),
        SpacePick::Launching(_) => {
            let (name, what, _) = crate::launching::switch_words();
            (name, what)
        }
        SpacePick::Page(SpacePage::Strengths) => (tr("Strengths"), tr("How much each device and these tiles are eased, in milliseconds")),
        SpacePick::Page(SpacePage::Cards) => (tr(vr_space::TITLE), tr("Trackers, headset and space")),
        SpacePick::Page(SpacePage::Buttons) => (tr("Change the buttons"), tr("Which button drags your space, and which one turns it")),
        SpacePick::Ask(Ask::PutBack) => (tr("Put my space back"), tr("Everything returns to where it was before you moved it")),
        SpacePick::Page(SpacePage::Ways) => (tr(before_draw::CALIBRATE), tr("Your avatar, or your trackers' space")),
        SpacePick::Ask(ask @ (Ask::Calibrate | Ask::Shake)) => vr_space::ways().iter().find(|w| w.ask == ask).map(|w| (w.name, w.line))?,
        SpacePick::Ask(Ask::UndoJump) => (tr("Undo"), tr("Your space goes back to where the jump left it")),
        SpacePick::Ask(Ask::QuickShake) => (tr("Quick calibration"), tr("Shake one tracker")),
        SpacePick::Ask(Ask::DisableOther) => (tr("Disable Space Calibrator"), tr("Closes it, takes its correction off now, and keeps it off when SteamVR starts")),
        SpacePick::Ask(Ask::EnableOther) => (tr("Turn Space Calibrator on again"), tr("Everything about it is as it was before you disabled it")),
        SpacePick::Ask(Ask::Undo) => (tr("Undo"), tr("Takes the last line-up off at once")),
        other @ (SpacePick::Page(SpacePage::Shows) | SpacePick::Show(..) | SpacePick::WheelHand(..) | SpacePick::Wrist(_)) => where_sheet::caption(other)?,
        other => return space_buttons::caption(other).map(|(a, b)| (a.to_string(), b.to_string())),
    };
    Some((a.to_string(), b.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vr_space::{shaking::Jumped, Advice, Calibration, Follow, Other};

    fn all() -> Vec<Facts> {
        let states = [
            Calibration::Absent,
            Calibration::SteamVrOff,
            Calibration::Ready,
            Calibration::Looking,
            Calibration::Measuring { done: 0.5, within_mm: Some(4), advice: Advice::TurnMore },
            Calibration::Failed,
            Calibration::OtherCalibrator,
            Calibration::Settling,
            Calibration::OtherMoves,
            Calibration::Trying { within_mm: 3, kept: false },
            Calibration::Trying { within_mm: 3, kept: true },
            Calibration::Lined { within_mm: 3 },
            Calibration::Following(Follow::Slipped),
            Calibration::Following(Follow::NoneFixed),
            Calibration::Restart,
        ];
        states
            .into_iter()
            .flat_map(|calibration| [None, Some((1.4, 30.0))].map(|moved| (calibration.clone(), moved)))
            .flat_map(|(calibration, moved)| {
                let on = matches!(calibration, Calibration::OtherCalibrator | Calibration::Settling | Calibration::OtherMoves | Calibration::Trying { .. });
                (if on { vec![Other::On] } else { vec![Other::None, Other::Off] }).into_iter().map(move |other| (calibration.clone(), moved, other)).collect::<Vec<_>>()
            })
            .flat_map(|(calibration, moved, other)| [None, Some(Some(63)), Some(None)].map(|jumped| (calibration.clone(), moved, other, jumped.map(|cm| Jumped { n: 1, cm }))))
            .map(|(calibration, moved, other, jumped)| Facts {
                tracking: Some((true, [0, 35, 78], String::new())),
                space: SpaceFacts { status: SpaceStatus { calibration, undo: true, moved, other, jumped, ..Default::default() }, ..Default::default() },
                ..Facts::default()
            })
            .collect()
    }

    /// Aimed at with a laser from arm's length: as large as Settings' choices, none over another, all on the page.
    #[test]
    fn everything_is_large_enough_and_apart_in_every_state() {
        for facts in all() {
            let items = items(&facts);
            for (i, a) in items.iter().enumerate() {
                assert!(a.rect.height() >= 58.0 && a.rect.width() >= 96.0, "{a:?}");
                assert!(a.rect.top() >= 0.0 && a.rect.bottom() <= 576.0 && a.rect.right() <= 1024.0, "{a:?}");
                assert!(items[i + 1..].iter().all(|b| !a.rect.intersects(b.rect)), "{a:?}");
            }
        }
    }

    /// What walking outside VRChat does is said whole, in its two lines, in every language: five of them were cut.
    #[test]
    fn walking_outside_vrchat_is_said_whole_in_every_language() {
        let font = look::font(13.5, weight::MEDIUM);
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let room = places(&all()[0]).walk.width() - PAD - 112.0;
                let words = vr_space::walk_words().1;
                assert!(measure_wrapped(words, &font, room) <= 2.2 * measure_wrapped("Ag", &font, room), "{language:?}: {words}");
            });
        }
    }

    /// The launch screen's switch is on the page in every state, says what a press makes of it, and its name is whole beside it, as the way to where N4N0
    /// shows is, in every language.
    #[test]
    fn the_launch_screen_has_its_switch_beside_where_n4n0_shows() {
        for mut facts in all() {
            for on in [true, false] {
                facts.space.settings.launching = on;
                let items = items(&facts);
                assert!(items.iter().any(|i| i.action == pick(SpacePick::Launching(!on)) && i.look == Look::SpaceSwitch(on)));
                assert!(items.iter().any(|i| i.action == pick(SpacePick::Page(SpacePage::Shows))));
            }
        }
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let places = places(&all()[0]);
                let small = look::font(LAUNCHING_SIZES[2], weight::SEMIBOLD);
                let rows = |text: &str, room: f32| (measure_wrapped(text, &small, room) / measure_wrapped("Ag", &small, room)).round() as usize;
                let name = crate::launching::switch_words().0;
                assert!(rows(name, launching_room(places.launching)) <= 2, "{language:?}: {name}");
                for word in name.split(' ') {
                    assert_eq!(rows(word, launching_room(places.launching)), 1, "{language:?}: {word} is broken");
                }
                let title = tr(crate::where_shown::TITLE);
                assert_eq!(rows(title, places.shows.width() - 58.0), 1, "{language:?}: {title}");
            });
        }
    }

    /// The two ways stand side by side, each a large button of the same size, and nothing the card says runs into them, in every language.
    #[test]
    fn the_two_ways_stand_side_by_side_under_words_that_fit() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for facts in all() {
                    let items = items(&facts);
                    let at = |ask| items.iter().find(|i| i.action == pick(SpacePick::Ask(ask)) && matches!(i.look, Look::SpaceWay(_))).map(|i| i.rect);
                    let (eight, shake) = (at(Ask::Calibrate), at(Ask::Shake));
                    let offered = facts.space.status.can_shake();
                    assert_eq!((eight.is_some(), shake.is_some()), (offered, offered), "{:?}", facts.space.status.calibration);
                    let (Some(eight), Some(shake)) = (eight, shake) else { continue };
                    assert!(eight.size() == shake.size() && eight.top() == shake.top() && eight.right() < shake.left());
                    let view = facts.space.status.view().unwrap();
                    let width = LEFT.width() - 2.0 * PAD - if matches!(view.art, Art::Resting) { 0.0 } else { 88.0 };
                    let high = |text: &str, size: f32, strength: f32| measure_wrapped(text, &look::font(size, strength), width);
                    let words = high(view.title, 18.0, weight::BOLD).max(26.0) + 5.0 + high(&view.line, 14.0, weight::MEDIUM);
                    assert!(LEFT.top() + 14.0 + words <= eight.top(), "{language:?} {:?}: {words} over {eight:?}", facts.space.status.calibration);
                }
            });
        }
    }

    /// The ways fill the card under its words (they stood small at its foot, under a gap), with their words as large as the card's own: before a first
    /// calibration, after one that failed and after one that worked.
    #[test]
    fn the_two_ways_fill_the_card_with_words_as_large_as_its_own() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for (calibration, undo) in [(Calibration::Ready, false), (Calibration::Failed, false), (Calibration::Failed, true), (Calibration::Lined { within_mm: 4 }, true)] {
                    let view = SpaceStatus { calibration: calibration.clone(), undo, ..Default::default() }.view().unwrap();
                    let stack = stack(LEFT, &view);
                    let [rect, _] = stack.ways.unwrap();
                    assert!(rect.height() >= 250.0, "{language:?} {calibration:?}: {rect:?}");
                    let gap = rect.top() - words_foot(LEFT, &view);
                    assert!((0.0..=16.0).contains(&gap), "{language:?} {calibration:?}: {gap} of nothing over them");
                    for way in vr_space::ways() {
                        let laid = ways_sheet::Laid::of(rect.size(), &way);
                        assert!(laid.line >= 16.0 && laid.art >= 80.0, "{language:?} {calibration:?}: {} in {laid:?}", way.name);
                    }
                }
            });
        }
    }

    #[test]
    fn a_measure_can_always_be_stopped_and_a_moved_space_put_back() {
        for facts in all() {
            let has = |ask| items(&facts).iter().any(|i| i.action == pick(SpacePick::Ask(ask)));
            assert_eq!(has(Ask::Cancel), matches!(facts.space.status.calibration, Calibration::Looking | Calibration::Measuring { .. }));
            assert_eq!(has(Ask::PutBack), facts.space.status.moved.is_some());
            assert_eq!(has(Ask::UndoJump), facts.space.status.jumped.is_some_and(|j| j.can_undo()));
            assert_eq!(has(Ask::QuickShake), facts.space.status.jumped.is_some_and(|j| !j.can_undo()) && facts.space.status.can_shake());
            assert!(items(&facts).iter().any(|i| i.action == pick(SpacePick::Page(SpacePage::Buttons))));
        }
    }
}
