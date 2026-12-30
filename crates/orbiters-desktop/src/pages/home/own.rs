//! The small panels where a person makes an animation of their avatar theirs (batch 1254): a pad on which they draw what it draws
//! on the glass ("Hello in there"), the model it holds ("Best friend"), and up to three that come out of its hat ("Magic hat"). A second button beside "Change animation"
//! (`figure::controls`) opens the one of the animation that plays; what comes of it shows on the avatar beside it at once, and is
//! kept on this computer (`crate::home_character::own`).

use super::super::{Cx, Job};
use crate::home_character::own::{Strokes, Whose};
use crate::home_character::view::Lane;
use crate::home_character::Host;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Event, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Ui};
use orbiters_character::extras::Drawing;
use orbiters_character::hat::PLACES;
use orbiters_character::model_file::{Unreadable, KINDS, LARGEST, MOST_TRIANGLES};
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size};
use orbiters_ui::{icons, paint};
use std::path::PathBuf;

const PAD: f32 = 20.0;
const HEAD: f32 = 40.0;
/// The pad's side, and the least it gets on a low page.
const SIDE: f32 = 300.0;
const SIDE_MIN: f32 = 220.0;
/// Under the pad: its buttons, and a line where there is something to say.
const TOOLS: f32 = 44.0;
const LINE: f32 = 26.0;
/// The hand rests this long before the avatar draws it: another stroke may follow.
const RESTS: f64 = 0.8;
/// A stroke is as wide on the pad as on the glass (hip heights there: 0.014 of 0.19).
const WIDE: f32 = 0.074;
/// Steps that can be undone.
const STEPS: usize = 64;
/// Points of one stroke; [`Drawing`] thins them out.
const LONGEST: usize = 4000;
/// A breath on the glass, and where a finger went through it.
const FOG: Color32 = Color32::from_rgb(174, 188, 193);
const INK: Color32 = Color32::from_rgb(27, 35, 38);
/// Shares of the pad a second, under the arrow keys.
const KEYS_GO: f32 = 0.4;

pub const DRAW: &str = mark("Draw something for your avatar");
pub const MODEL: &str = mark("Choose who your avatar holds");
const DRAWN: &str = mark("What it draws on the glass");
const HELD: &str = mark("Who it holds");
pub const BUILT_IN: &str = mark("Back to its own drawing");
pub const SHARK: &str = mark("Back to the shark");
pub const YOURS: &str = mark("Your own 3D model");
pub const HAT: &str = mark("Choose what comes out of the hat");
const OUT_OF_IT: &str = mark("What comes out of the hat");
pub const ADD: &str = mark("Add a 3D model");
pub const TAKE_OUT: &str = mark("Take it out of the hat");
const UNSAVED: &str = mark("It shows now, but it could not be saved on this computer.");

/// What a person can make theirs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Drawing,
    Friend,
    Hat,
}

impl Kind {
    /// In the animation that plays.
    pub fn of(playing: &str) -> Option<Self> {
        match playing {
            "hello-in-there" => Some(Self::Drawing),
            "best-friend" => Some(Self::Friend),
            "magic-hat" => Some(Self::Hat),
            _ => None,
        }
    }
    /// On its button: in a word, and in full.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Drawing => (tr_ctx("home", "Draw"), tr(DRAW)),
            Self::Friend => (tr_ctx("home", "Model"), tr(MODEL)),
            Self::Hat => (tr_ctx("home", "Models"), tr(HAT)),
        }
    }
    /// Over its panel.
    fn title(self) -> &'static str {
        match self {
            Self::Drawing => tr(DRAWN),
            Self::Friend => tr(HELD),
            Self::Hat => tr(OUT_OF_IT),
        }
    }
    /// These files are for it: as many as there is room for.
    fn give(self, ctx: &egui::Context, host: &mut Host, paths: Vec<PathBuf>) {
        let places: Vec<Whose> = match self {
            Self::Drawing => vec![],
            Self::Friend => [Whose::Friend].into_iter().filter(|w| host.own().coming(*w).is_none()).collect(),
            Self::Hat => free(host),
        };
        for (whose, path) in places.into_iter().zip(paths) {
            host.bring(ctx, whose, path);
        }
    }
    pub fn glyph(self) -> &'static str {
        match self {
            Self::Drawing => icons::PENCIL_SIMPLE,
            Self::Friend | Self::Hat => icons::CUBE,
        }
    }
}

/// The places in the hat nothing is in or on its way to.
fn free(host: &Host) -> Vec<Whose> {
    (0..PLACES).map(Whose::Hat).filter(|w| host.own().name(*w).is_none() && host.own().coming(*w).is_none()).collect()
}

/// What is on the pad.
#[derive(Default)]
struct Pad {
    strokes: Strokes,
    /// As it was before each step.
    before: Vec<Strokes>,
    /// The last stroke is still being drawn, by the pointer (a mouse, a pen, a finger) or with the keys.
    drawing: Option<By>,
    /// When it last changed and the avatar does not draw it yet.
    changed: Option<f64>,
    /// Where the keys' pen is.
    pen: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Pointer,
    Keys,
}

impl Pad {
    fn of(strokes: Strokes) -> Self {
        Self { strokes, ..Self::default() }
    }
    fn step(&mut self) {
        if self.before.len() == STEPS {
            self.before.remove(0);
        }
        self.before.push(self.strokes.clone());
    }
    fn full(&self) -> bool {
        self.strokes.len() >= Drawing::STROKES
    }
    fn begin(&mut self, by: By, at: [f32; 2]) {
        if self.drawing.is_none() && !self.full() {
            self.step();
            self.strokes.push(vec![at]);
            (self.drawing, self.changed) = (Some(by), None);
        }
    }
    fn go_on(&mut self, at: [f32; 2]) {
        if let Some(s) = self.strokes.last_mut().filter(|s| s.len() < LONGEST) {
            if s.last().is_none_or(|l| (l[0] - at[0]).hypot(l[1] - at[1]) > 0.003) {
                s.push(at);
            }
        }
    }
    fn end(&mut self, now: f64) {
        if self.drawing.take().is_some() {
            self.changed = Some(now);
        }
    }
    fn undo(&mut self, now: f64) {
        self.end(now);
        if let Some(before) = self.before.pop() {
            (self.strokes, self.changed) = (before, Some(now));
        }
    }
    /// A blank pad to begin again on: the avatar goes on with what it has until there is something new.
    fn clear(&mut self) {
        if !self.strokes.is_empty() {
            self.step();
            self.strokes.clear();
        }
        (self.drawing, self.changed) = (None, None);
    }
    /// What the avatar draws from now on, once the hand rests (or `at_once`).
    fn new_for_it(&mut self, now: f64, at_once: bool) -> Option<Strokes> {
        let due = self.changed.is_some_and(|c| at_once || now - c >= RESTS) && (at_once || self.drawing.is_none());
        due.then(|| {
            self.changed = None;
            self.strokes.clone()
        })
    }
}

/// The panel that is open, in one window.
#[derive(Default)]
pub struct State {
    open: Option<Kind>,
    /// Closed, on its way back to its button.
    closing: Option<Kind>,
    pad: Pad,
    /// The file dialog is up, and for which of them.
    picking: Job<Option<Vec<PathBuf>>>,
    picking_for: Option<Kind>,
    /// How tall what is in the models' panel was.
    tall: f32,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn open(&mut self, kind: Kind, host: &Host) {
        if self.open.or(self.closing) != Some(kind) {
            self.tall = 0.0;
        }
        (self.open, self.closing) = (Some(kind), None);
        if kind == Kind::Drawing {
            self.pad = Pad::of(host.own().strokes().clone());
        }
    }

    /// What is on the pad goes to the avatar as it is.
    pub fn close(&mut self, host: &mut Host) {
        let Some(kind) = self.open.take() else { return };
        self.closing = Some(kind);
        self.pad.end(0.0);
        if let Some(strokes) = self.pad.new_for_it(0.0, true) {
            host.draw(strokes);
        }
    }

    /// Strokes on the pad (the screenshot review).
    pub fn drawn(&mut self, strokes: Strokes) {
        for s in strokes {
            self.pad.begin(By::Pointer, s[0]);
            s.into_iter().for_each(|p| self.pad.go_on(p));
            self.pad.end(0.0);
        }
    }
}

pub fn pad_id() -> Id {
    Id::unique("home-drawing-pad")
}

/// The open panel, over the content beside the character. `anchor`: its button, where the animation that plays has one.
pub fn panel(ui: &Ui, cx: &Cx, host: &mut Host, state: &mut State, page: Rect, lane: Lane, anchor: Option<(Kind, Rect)>) {
    let ctx = ui.ctx().clone();
    host.take_own();
    if let Some((kind, paths)) = state.picking_for.zip(state.picking.take().flatten()) {
        kind.give(&ctx, host, paths);
    }
    if state.open.is_some() && state.open != anchor.map(|a| a.0) {
        // Another animation was chosen: its button is gone.
        state.close(host);
        state.closing = None;
    }
    let (Some(kind), Some((_, anchor))) = (state.open.or(state.closing), anchor) else { return };
    let on = state.open.is_some();
    let area = Rect::from_min_max(pos2(lane.right, page.top() + cx.top), page.max);
    let most = area.height() - 24.0;
    let own = host.own();
    let says = match kind {
        Kind::Drawing => {
            if own.drawing_unsaved() {
                Some((tr(UNSAVED), theme::WARN))
            } else if state.pad.full() && state.pad.drawing.is_none() {
                Some((tr("That's as many lines as it can draw."), theme::fg_2()))
            } else {
                None
            }
        }
        Kind::Friend | Kind::Hat => None,
    };
    let around = 2.0 * PAD + HEAD;
    let side = (most - around - TOOLS - LINE).clamp(SIDE_MIN, SIDE);
    let size = match kind {
        Kind::Drawing => vec2(side + 2.0 * PAD, around + side + TOOLS + if says.is_some() { LINE } else { 0.0 }),
        Kind::Friend | Kind::Hat => vec2(SIDE + 2.0 * PAD, around + if state.tall > 0.0 { state.tall } else { 150.0 }),
    };
    let base = Rect::from_min_size(pos2(area.left() + 6.0, (area.bottom() - 12.0 - size.y).max(area.top() + 8.0).round()), size);
    let id = Id::unique(("home-own", kind));
    let pop = orbiters_ui::popup::popover(&ctx, id, anchor, base, on);
    if !on && (pop.gone || pop.opacity < 0.02) {
        state.closing = None;
        return;
    }
    let now = ctx.input(|i| i.time);
    let mut close = false;
    let shown = orbiters_ui::front::area(&ctx, id.with("panel"), Order::Foreground, on).fixed_pos(pop.rect.min).show(&ctx, |ui| {
        ui.set_min_size(pop.rect.size());
        ui.multiply_opacity(pop.opacity);
        ui.interact(pop.rect, id.with("ground"), Sense::click());
        // The same surface as every other window's.
        orbiters_ui::paint::shadow(ui.painter(), pop.rect, 22.0, vec2(0.0, 14.0), 34.0, -8.0, theme::black(0.45 * pop.opacity));
        let pane = orbiters_ui::glass::pane_over(ui.painter(), id.with("glass"), pop.rect, 22.0, theme::surface_strong());
        pane.outline(ui.painter(), pop.rect, theme::squircle(22.0));
        let _words = theme::wear(&pane.tokens());
        let inner = pop.rect.shrink(PAD);
        let title = Txt::new(kind.title(), 17.0).weight(weight::SEMIBOLD).tracking(-0.01);
        widgets::text_truncated(ui.painter(), pos2(inner.left() + 2.0, inner.top() + 12.0), Align2::LEFT_CENTER, &title, inner.width() - 44.0);
        let corner = Rect::from_center_size(pos2(inner.right() - 13.0, inner.top() + 12.0), vec2(30.0, 30.0));
        close = widgets::activated(&IconButton::new(icons::X, mark("Close")).size(30.0, 13.0).id_salt("home-own-close").show_at(ui, corner));
        let rest = Rect::from_min_max(pos2(inner.left(), inner.top() + HEAD), inner.max);
        match kind {
            Kind::Drawing => {
                let paper = Rect::from_min_size(rest.min, vec2(inner.width(), side * inner.width() / (size.x - 2.0 * PAD)));
                pad(ui, &mut state.pad, paper, now, on);
                tools(ui, host, &mut state.pad, Rect::from_min_size(pos2(rest.left(), paper.bottom() + 12.0), vec2(rest.width(), 32.0)), now);
                if let Some((words, color)) = says {
                    widgets::text_truncated(ui.painter(), pos2(rest.left(), paper.bottom() + TOOLS + LINE * 0.5 + 6.0), Align2::LEFT_CENTER, &Txt::new(words, 12.5).color(color), rest.width());
                }
            }
            Kind::Friend | Kind::Hat => {
                let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(rest.min, vec2(rest.width(), 600.0))).id_salt("home-models"));
                inside.spacing_mut().item_spacing = egui::Vec2::ZERO;
                if kind == Kind::Friend {
                    friend(&mut inside, host, state);
                } else {
                    out_of_the_hat(&mut inside, host, state);
                }
                let tall = inside.min_rect().height().ceil();
                if tall != state.tall {
                    state.tall = tall;
                    ctx.request_repaint();
                }
            }
        }
    });
    if on {
        if kind == Kind::Drawing {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
                state.pad.undo(now);
            }
            if let Some(strokes) = state.pad.new_for_it(now, false) {
                host.draw(strokes);
                ctx.request_repaint();
            } else if let Some(at) = state.pad.changed {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64((at + RESTS - now).clamp(0.0, RESTS)));
            }
        } else {
            // Files dropped on the window, while this is what it is for.
            let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
            kind.give(&ctx, host, dropped);
        }
        close |= ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        close |= state.pad.drawing.is_none() && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !shown.response.rect.contains(p) && !anchor.contains(p)));
    }
    if close {
        state.close(host);
        ctx.request_repaint();
    }
}

/// The glass one draws on.
fn pad(ui: &mut Ui, pad: &mut Pad, rect: Rect, now: f64, on: bool) {
    let ctx = ui.ctx().clone();
    let resp = ui.interact(rect, pad_id(), if on { Sense::drag() } else { Sense::hover() });
    widgets::note_control(&ctx, tr(DRAWN), rect, on);
    let share = |p: Pos2| [((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0), ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0)];
    let held = resp.is_pointer_button_down_on();
    if held && pad.drawing != Some(By::Pointer) {
        pad.end(now);
        if let Some(p) = ctx.input(|i| i.pointer.press_origin().or(i.pointer.interact_pos())) {
            (pad.pen, _) = (None, pad.begin(By::Pointer, share(p)));
        }
    }
    if pad.drawing == Some(By::Pointer) {
        // Every place it was at since the last frame: a quick stroke stays round.
        let moves: Vec<Pos2> = ctx.input(|i| i.events.iter().filter_map(|e| if let Event::PointerMoved(p) = e { Some(*p) } else { None }).collect());
        moves.into_iter().for_each(|p| pad.go_on(share(p)));
        if !held {
            pad.end(now);
        }
    }
    if on && resp.has_focus() {
        keys(ui, pad, now);
    } else if pad.drawing == Some(By::Keys) {
        pad.end(now);
    }
    let p = ui.painter().clone();
    let shape = paint::squircle_points(rect, theme::squircle(14.0));
    paint::fill_convex(&p, &shape, |_| FOG);
    let wide = WIDE * rect.width();
    let on_it = p.with_clip_rect(rect.intersect(p.clip_rect()));
    let place = |s: &[f32; 2]| rect.min + vec2(s[0] * rect.width(), s[1] * rect.height());
    // (Drawn as a shape of its own: Retro's circles are squares, and a finger is round there too.)
    let dot: Vec<egui::Vec2> = (0..16).map(|i| egui::Vec2::angled(std::f32::consts::TAU * i as f32 / 16.0) * wide * 0.5).collect();
    for s in &pad.strokes {
        for w in s.windows(2) {
            on_it.line_segment([place(&w[0]), place(&w[1])], egui::Stroke::new(wide, INK));
        }
        for at in s {
            on_it.add(egui::Shape::convex_polygon(dot.iter().map(|d| place(at) + *d).collect(), INK, egui::Stroke::NONE));
        }
    }
    if pad.strokes.is_empty() && pad.pen.is_none() {
        let quiet = theme::alpha(INK, 0.6);
        widgets::icon(&p, rect.center() - vec2(0.0, 16.0), icons::PENCIL_SIMPLE, 24.0, quiet);
        widgets::text_truncated(&p, rect.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, &Txt::new(tr("Draw here"), 14.0).weight(weight::MEDIUM).color(quiet), rect.width() - 24.0);
    }
    if resp.has_focus() {
        if let Some(at) = &pad.pen {
            on_it.circle_stroke(place(at), wide * 0.5 + 3.0, egui::Stroke::new(2.0, theme::accent()));
        }
        paint::stroke_squircle(&p, rect.expand(3.0), theme::squircle(17.0), egui::Stroke::new(2.0, theme::accent()));
    }
    if on && !pad.full() {
        resp.on_hover_cursor(CursorIcon::Crosshair);
    }
}

/// With the keyboard: the arrow keys move the pen, Space sets it down and lifts it.
fn keys(ui: &mut Ui, pad: &mut Pad, now: f64) {
    let ctx = ui.ctx().clone();
    ctx.memory_mut(|m| m.set_focus_lock_filter(pad_id(), egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    let at = *pad.pen.get_or_insert([0.5, 0.5]);
    let (way, dt, space) = ctx.input_mut(|i| {
        let held = |k| f32::from(i.key_down(k));
        let way = vec2(held(Key::ArrowRight) - held(Key::ArrowLeft), held(Key::ArrowDown) - held(Key::ArrowUp));
        let space = i.consume_key(Modifiers::NONE, Key::Space);
        if space {
            i.events.retain(|e| !matches!(e, Event::Text(t) if t == " "));
        }
        (way, i.stable_dt.min(0.05), space)
    });
    if way != egui::Vec2::ZERO {
        let by = way.normalized() * KEYS_GO * dt;
        let to = [(at[0] + by.x).clamp(0.0, 1.0), (at[1] + by.y).clamp(0.0, 1.0)];
        pad.pen = Some(to);
        if pad.drawing == Some(By::Keys) {
            pad.go_on(to);
        }
        ctx.request_repaint();
    }
    match (space, pad.drawing) {
        (true, None) => pad.begin(By::Keys, pad.pen.unwrap_or(at)),
        (true, Some(By::Keys)) => pad.end(now),
        _ => {}
    }
}

/// Undo, clear, and back to what it draws by itself.
fn tools(ui: &mut Ui, host: &mut Host, pad: &mut Pad, row: Rect, now: f64) {
    let at = |x: f32| Rect::from_min_size(pos2(row.left() + x, row.top()), vec2(32.0, 32.0));
    if widgets::activated(&IconButton::new(icons::ARROW_COUNTER_CLOCKWISE, mark("Undo")).size(32.0, 15.0).backdrop(theme::control()).blocked(pad.before.is_empty().then(|| tr("Nothing to undo"))).id_salt("home-pad-undo").show_at(ui, at(0.0))) {
        pad.undo(now);
    }
    if widgets::activated(&IconButton::new(icons::BROOM, mark("Clear")).size(32.0, 15.0).backdrop(theme::control()).blocked(pad.strokes.is_empty().then(|| tr("Nothing is drawn yet"))).id_salt("home-pad-clear").show_at(ui, at(40.0))) {
        pad.clear();
    }
    let back = Button::new(tr(BUILT_IN)).size(Size::Sm).id_salt("home-pad-back").enabled(!host.own().strokes().is_empty() || !pad.strokes.is_empty());
    let wide = back.desired_width(ui).min(row.width() - 84.0);
    if back.width(wide).show_at(ui, Rect::from_min_max(pos2(row.right() - wide, row.top()), row.max)).clicked() {
        pad.clear();
        host.draw(vec![]);
    }
}

fn line(ui: &mut Ui, text: &str, color: Color32) {
    let lines = ui.painter().layout_job(Txt::new(text, 12.5).color(color).line_height(18.0).job(ui.available_width()));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines.size().y), Sense::hover());
    ui.painter().galley(r.min, lines, color);
}

fn dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().set_title(tr("Choose a 3D model")).add_filter(tr("3D models"), &KINDS)
}

/// A model of the person's own, the one being read in its place, or `without`: what there is without any. `end`: what stays free at
/// its right end. Where it is.
fn model_row(ui: &mut Ui, coming: Option<&str>, name: Option<&str>, without: (&str, &str), end: f32) -> Rect {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(row, theme::radius(14.0), theme::control());
    let coming = coming.map(|name| orbiters_i18n::tr!("Reading {name}…", name = name));
    let mid = pos2(row.left() + 22.0, row.center().y);
    if coming.is_some() {
        orbiters_ui::feedback::spinner(p, mid, 7.0, 2.0, theme::fg_2());
    } else {
        widgets::icon(p, mid, if name.is_some() { icons::CUBE } else { without.0 }, 16.0, theme::fg_2());
    }
    let words = coming.as_deref().or(name).unwrap_or(without.1);
    widgets::text_truncated(p, pos2(row.left() + 42.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(words, 13.5).weight(weight::MEDIUM), row.width() - 42.0 - end);
    row
}

/// Why a file is not there, or not kept: once, however many it is so with.
fn warnings(ui: &mut Ui, host: &Host, of: &[Whose]) {
    let own = host.own();
    let mut said: Vec<String> = vec![];
    for w in of {
        let one = match own.why_not(*w) {
            Some(why) => why_not(why),
            None if own.unsaved(*w) => tr(UNSAVED).to_string(),
            None => continue,
        };
        if !said.contains(&one) {
            ui.add_space(10.0);
            line(ui, &one, theme::WARN);
            said.push(one);
        }
    }
}

/// What comes out of its hat: up to three models, and the way to put one in.
fn out_of_the_hat(ui: &mut Ui, host: &mut Host, state: &mut State) {
    let all: [Whose; PLACES] = std::array::from_fn(Whose::Hat);
    let there: Vec<Whose> = all.into_iter().filter(|w| host.own().name(*w).is_some() || host.own().coming(*w).is_some()).collect();
    let mut out = None;
    if there.is_empty() {
        model_row(ui, None, None, (icons::SPARKLE, tr("Stars, a bow and a heart")), 14.0);
    }
    for (i, w) in there.iter().enumerate() {
        if i > 0 {
            ui.add_space(6.0);
        }
        let row = model_row(ui, host.own().coming(*w), host.own().name(*w), (icons::CUBE, ""), 48.0);
        let end = Rect::from_center_size(pos2(row.right() - 22.0, row.center().y), vec2(30.0, 30.0));
        if widgets::activated(&IconButton::new(icons::X, TAKE_OUT).size(30.0, 12.0).id_salt(("home-hat-out", *w)).show_at(ui, end)) {
            out = Some(*w);
        }
    }
    warnings(ui, host, &all);
    ui.add_space(12.0);
    let full = there.len() == PLACES;
    let wide = ui.available_width();
    if Button::new(if full { tr("The hat is full") } else { tr(ADD) }).icon(icons::FOLDER_OPEN).size(Size::Sm).width(wide).enabled(!full && !state.picking.running()).id_salt("home-hat-add").show(ui).clicked() {
        state.picking_for = Some(Kind::Hat);
        state.picking = Job::spawn(&ui.ctx().clone(), || dialog().pick_files());
    }
    ui.add_space(10.0);
    line(ui, &orbiters_i18n::tr!("Up to {count}, which come out in turn.", count = PLACES), theme::fg_2());
    kinds(ui);
    if let Some(w) = out {
        host.take_out(w);
    }
}

/// Who it holds, and the way to another.
fn friend(ui: &mut Ui, host: &mut Host, state: &mut State) {
    let own = host.own();
    let wide = ui.available_width();
    model_row(ui, own.coming(Whose::Friend), own.name(Whose::Friend), (icons::HEART, tr("A plush shark")), 14.0);
    let (busy, theirs) = (state.picking.running() || own.coming(Whose::Friend).is_some(), own.name(Whose::Friend).is_some());
    warnings(ui, host, &[Whose::Friend]);
    ui.add_space(12.0);
    if Button::new(tr(YOURS)).icon(icons::FOLDER_OPEN).size(Size::Sm).width(wide).enabled(!busy).id_salt("home-friend-yours").show(ui).clicked() {
        state.picking_for = Some(Kind::Friend);
        state.picking = Job::spawn(&ui.ctx().clone(), || dialog().pick_file().map(|p| vec![p]));
    }
    if theirs {
        ui.add_space(8.0);
        if Button::new(tr(SHARK)).icon(icons::ARROW_COUNTER_CLOCKWISE).size(Size::Sm).width(wide).enabled(!busy).id_salt("home-friend-shark").show(ui).clicked() {
            host.take_out(Whose::Friend);
        }
    }
    ui.add_space(10.0);
    kinds(ui);
}

fn kinds(ui: &mut Ui) {
    line(ui, &orbiters_i18n::tr!("{kinds}, up to {mb} MB. It stays on this computer.", kinds = KINDS.map(|k| format!(".{k}")).join(", "), mb = LARGEST >> 20), theme::fg_2());
}

/// Why a file is not what it holds now, in a line.
fn why_not(why: Unreadable) -> String {
    match why {
        Unreadable::Kind => tr("That kind of file can't be read here.").into(),
        Unreadable::Gone => tr("That file, or one that belongs to it, could not be opened.").into(),
        Unreadable::TooLarge => orbiters_i18n::tr!("That model is too large: {mb} MB at most.", mb = LARGEST >> 20),
        Unreadable::TooDetailed => orbiters_i18n::tr!("That model is too detailed: {count} triangles at most.", count = orbiters_i18n::grouped(MOST_TRIANGLES as u64)),
        Unreadable::Packed => tr("That model is compressed in a way that can't be read here. Export it again without compression.").into(),
        Unreadable::Empty => tr("There is nothing to see in that file.").into(),
        Unreadable::Broken => tr("That file could not be read. It may be damaged.").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stroke goes to the avatar once the hand rests, never in the middle of the next; undo goes back step by step; a cleared pad
    /// leaves the avatar what it has.
    #[test]
    fn the_pad_gives_the_avatar_what_is_drawn_once_the_hand_rests() {
        let mut pad = Pad::default();
        pad.begin(By::Pointer, [0.1, 0.1]);
        pad.go_on([0.1, 0.1005]);
        pad.go_on([0.9, 0.9]);
        assert_eq!(pad.new_for_it(9.0, false), None, "still drawing");
        pad.end(10.0);
        assert_eq!((pad.new_for_it(10.3, false), pad.strokes[0].len()), (None, 2));
        pad.begin(By::Keys, [0.5, 0.5]);
        assert_eq!(pad.new_for_it(12.0, false), None, "another one began");
        pad.end(12.0);
        let both = pad.new_for_it(12.0 + RESTS, false).unwrap();
        assert_eq!((both.len(), pad.new_for_it(20.0, false)), (2, None), "once");
        pad.undo(21.0);
        assert_eq!(pad.new_for_it(22.0, false).map(|s| s.len()), Some(1));
        pad.clear();
        assert_eq!((pad.strokes.len(), pad.new_for_it(30.0, true)), (0, None));
        pad.undo(31.0);
        assert_eq!(pad.new_for_it(31.0, true).map(|s| s.len()), Some(1), "closed at once: what is on it goes");
        for _ in 0..40 {
            pad.begin(By::Pointer, [0.2, 0.2]);
            pad.end(40.0);
        }
        assert!(pad.full() && Drawing::new(&pad.strokes).is_some());
        for _ in 0..90 {
            pad.undo(41.0);
        }
        assert!(pad.strokes.is_empty() && pad.before.is_empty());
    }

    #[test]
    fn the_button_is_there_for_the_three_animations_alone() {
        let of: Vec<_> = orbiters_character::ANIMATIONS.iter().filter_map(|a| Kind::of(a.id)).collect();
        assert_eq!(of.len(), 3);
        assert!([Kind::Drawing, Kind::Friend, Kind::Hat].iter().all(|k| of.contains(k)));
    }
}
