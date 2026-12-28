//! The surface itself: the stacks drawn and pressed, moved by the pointer, the view and the keys.

use super::super::draw::{self, Tint};
use super::super::editor::{start_bits, step_bits, step_note, Bit, Field};
use super::super::share::To;
use super::super::{Do, Row, Tab};
use super::layout::{self, Head, Laid, What, GAP, HEAD, TILE, TOP, W};
use super::*;
use crate::pages::launcher;
use crate::parts::social_notice::AutoInviteStatus;
use egui::{Align2, CursorIcon, Key as Code, Modifiers, Painter, PointerButton, Sense, Stroke, UiBuilder};
use orbiters_n4n0_core::flows::moves::Stage;
use orbiters_n4n0_core::flows::Went;
use orbiters_ui::popup::{self, Item};
use orbiters_ui::theme;
use orbiters_ui::{icons, paint};

/// The height of a value's pill, the size of a line's words and of its values.
const PILL: f32 = 26.0;
const WORDS: f32 = 13.5;
const VALUE: f32 = 12.5;
/// Room kept at the right of a block's line: for its mark, and for a repeat's round.
const MARK: f32 = 24.0;
const ROUND: f32 = 62.0;

/// A stack of nothing.
pub(super) fn empty() -> Laid<Piece> {
    let nothing = Stack { key: 0, at: [0.0, 0.0], start: None, blocks: Vec::new(), of: None, mine: None, name: String::new(), once: false, until: None, rest: 0 };
    layout::lay(&nothing, None, &mut |_, _| Head { h: HEAD, pieces: Vec::new() })
}

/// The line of a block so wide: its words and its values, wrapped word by word.
pub(super) fn line(ui: &Ui, of: &layout::Of<'_>, w: f32) -> Head<Piece> {
    let (bits, right) = match of {
        layout::Of::Start(s) => (start_bits(s), 12.0),
        layout::Of::Step(s @ Step::Loop { .. }) => (step_bits(s), ROUND),
        layout::Of::Step(s) => (step_bits(s), MARK),
    };
    let from = 8.0 + TILE + 11.0;
    let room = (w - from - right).max(60.0);
    let words = |t: &str| widgets::text_size(ui, &Txt::new(t, WORDS).weight(weight::MEDIUM)).x;
    // Words side by side are drawn as one text: between them is the font's own space, near twice as wide where every letter is.
    let space = (words("a a") - words("aa")).max(4.0);
    // (text, how wide, what it changes, the space before it)
    let mut all: Vec<(String, f32, Option<Field>, f32)> = Vec::new();
    for bit in bits {
        match bit {
            Bit::Value(Field::More, _) => all.push((String::new(), PILL, Some(Field::More), 5.0)),
            Bit::Value(field, text) => {
                let w = (widgets::text_size(ui, &Txt::new(&text, VALUE).weight(weight::SEMIBOLD)).x + 21.0).min(room);
                all.push((text, w, Some(field), 6.0));
            }
            Bit::Words(text) => {
                // Two values side by side need no comma between them.
                let text = if all.last().is_some_and(|a| a.2.is_some()) { text.trim_start_matches([',', '，', '、', ' ']) } else { text.as_str() };
                for (i, word) in text.split_whitespace().enumerate() {
                    let before = if i > 0 {
                        space
                    } else if word.starts_with([',', '，', '、', '.', '。', '-']) {
                        1.0
                    } else {
                        6.0
                    };
                    let wide = words(word);
                    if wide <= room {
                        all.push((word.to_string(), wide, None, before));
                        continue;
                    }
                    // Words written without spaces: as much as fits, then the rest.
                    let (mut part, mut space) = (String::new(), before);
                    for c in word.chars() {
                        part.push(c);
                        let wide = words(&part);
                        if wide > room && part.chars().count() > 1 {
                            part.pop();
                            let w = words(&part);
                            all.push((std::mem::take(&mut part), w, None, space));
                            space = 0.0;
                            part.push(c);
                        }
                    }
                    let w = words(&part);
                    all.push((part, w, None, space));
                }
            }
        }
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let (mut x, mut row) = (0.0, 0);
    let high = 29.0;
    for (text, w, field, before) in all {
        if x > 0.0 && x + before + w > room + 0.5 {
            (x, row) = (0.0, row + 1);
        }
        let at = if x > 0.0 { x + before } else { 0.0 };
        let r = Rect::from_min_size(pos2(from + at, 11.0 + row as f32 * high), vec2(w, PILL));
        x = at + w;
        // Words side by side are drawn as one.
        if let (None, Some(last)) = (field, pieces.last_mut().filter(|p| p.field.is_none() && p.rect.top() == r.top() && at > 0.0)) {
            if before >= 4.0 {
                last.text.push(' ');
            }
            last.text.push_str(&text);
            last.rect.max.x = r.right();
            continue;
        }
        pieces.push(Piece { rect: r, text, field });
    }
    Head { h: HEAD.max(22.0 + row as f32 * high + PILL), pieces }
}

/// A size of letters at this zoom: in halves, so that zooming makes few of them. In Retro the half below: its letters are wide
/// already, and a line larger than it was measured would run under what follows it.
pub(super) fn letters(size: f32, zoom: f32) -> f32 {
    let halves = size * zoom * 2.0;
    let halves = if orbiters_ui::retro::on() { (halves + 0.01).floor() } else { halves.round() };
    (halves * 0.5).max(3.0)
}

/// How a stack is drawn.
pub(super) struct Look<'a> {
    pub(super) cam: Cam,
    /// Its corner on the screen.
    pub(super) at: Pos2,
    /// Where the run is, on its blocks.
    pub(super) marks: HashMap<Key, Mark>,
    /// The flow as it runs.
    pub(super) flow: Option<&'a Flow>,
    /// It hangs on nothing, so it never runs.
    pub(super) loose: bool,
    /// It is in the hand.
    pub(super) ghost: bool,
    /// What its blanks are called: whoever adds it chooses those.
    pub(super) blanks: &'a [String],
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Mark {
    /// The run is at it now.
    Now,
    Failed,
    Round(String),
}

/// What was pressed on the surface.
pub(super) enum Act {
    Card(Key, Of, bool),
    Select(Key),
    Place(Spot),
    Remove(Key),
    Duplicate(Key),
    Split(Key),
    Run(Key),
    Stop(Key),
    Turn(Key, bool),
    Update(Key),
    AsKept(Key),
    Try(Key),
    Moves,
    /// To friends, to a file or into the store, from where it was asked.
    Leave { key: Key, at: Rect, to: To },
    Lift { key: Key, rest: bool },
    /// Shift and a press: from the block chosen to this one.
    Reach(Key),
    /// Several blocks become one of the person's own; one of those opened; one asked to go, from where; what its card or its menu asks.
    MakeOne(Key),
    OpenMine(String),
    LetGo { id: String, from: Rect },
    Does(Key, mine::Wants),
}

impl Play {
    /// The playground in `area`. What it asks of the page goes to `todo`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::pages::automation) fn show(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, area: Rect, list: &[Row], account: &str, now_s: i64, auto_invite: Option<&AutoInviteStatus>, todo: &mut Vec<Do>) {
        let ctx = ui.ctx().clone();
        let now = anim::time(&ctx);
        self.origin = area.min;
        let palette_w = self.palette_width(&ctx);
        let palette = Rect::from_min_size(area.min + vec2(10.0, 10.0), vec2(palette_w, area.height() - 20.0));
        let ready = self.account.as_deref() == Some(account);
        // What of the surface nothing lies over.
        let sight = Rect::from_min_max(pos2(palette.right() + 14.0, area.top() + 10.0), pos2(area.right() - 14.0, area.bottom() - 24.0 - around::BAR));
        if ready {
            self.follow(ui, cx, list, sight.shrink(8.0).size());
        }

        let ground = ui.interact(area, Id::unique("play-ground"), Sense::click_and_drag());
        widgets::frame(ui.painter(), area, 24.0, theme::mix(theme::ink_950(), theme::ink_900(), 0.7));
        let mut su = ui.new_child(UiBuilder::new().max_rect(area).id_salt("play"));
        su.set_clip_rect(area.shrink(1.0).intersect(ui.clip_rect()));
        su.spacing_mut().item_spacing = vec2(0.0, 0.0);

        if self.view.is_none() && ready {
            self.view = Some(self.opening(&su, sight.shrink(8.0)));
        }
        if let Some(key) = self.goto.and_then(|o| self.doc.stacks.iter().find(|s| s.of == Some(o))).map(Stack::head) {
            self.goto = None;
            (self.sel, self.focus) = (Some(key), Some(key));
            self.reveal(&su, key, sight);
        }
        if ready && !self.incoming.is_empty() {
            self.lay_in(&su, sight, now);
        }
        self.moves(&su, &ground, area, |p| area.contains(p) && !palette.contains(p));
        let view = self.seen(&ctx).unwrap_or(View { at: Vec2::ZERO, zoom: 1.0 });
        let cam = Cam { from: area.min, view };
        // The flows pass under the palette and keep clear of the frame's round corners: beside the palette's, and in the frame's own,
        // they were cut square.
        let whole = su.clip_rect();
        let within = Rect::from_min_max(pos2(palette.left() + 20.0, palette.top()), pos2(area.right() - 14.0, palette.bottom()));
        su.set_clip_rect(within.intersect(whole));
        dots(su.painter(), area, &cam);

        self.keys(&mut su, cx, sight, now);
        self.dragged(&su, cx, &cam, area, palette, now);

        let mut acts: Vec<Act> = Vec::new();
        let hole = self.hole(&su);
        let keys: Vec<Key> = self.doc.stacks.iter().map(|s| s.key).collect();
        for key in keys {
            self.stack(&mut su, cx, launcher, &cam, sight, key, hole, list, now_s, &mut acts);
        }
        su.set_clip_rect(whole);
        if ground.clicked() {
            (self.sel, self.place, self.begun) = (None, None, false);
            self.close();
        }
        self.ghost(&su, launcher, &cam);
        if self.doc.stacks.is_empty() && self.drag.is_none() && ready {
            self.nothing_yet(&mut su, cx, sight, now);
        }

        self.palette(&mut su, cx, palette, &cam, sight, now, &mut acts);
        self.bin(&su, palette);
        self.bar(&mut su, cx, area, sight, now);
        let arrived = Some(&cx.snap.shared_inbox.automations).filter(|a| a.latest != self.passed);
        around::asks(&mut su, launcher, cx, sight, now_s, auto_invite, arrived, todo);
        self.cards(ui, cx, &cam, area, sight, now, &mut acts);
        self.going(&ctx, cx, now);

        for act in acts {
            let flow = |s: &Self, key: Key| match s.doc.stack(key).and_then(|s| s.of) {
                Some(Own::Flow(id)) => Some(id),
                _ => None,
            };
            match act {
                Act::Card(key, of, by_key) => self.open(key, of, by_key),
                Act::Select(key) => (self.sel, self.place, self.begun) = (Some(key), None, false),
                Act::Place(spot) => {
                    self.close();
                    self.sel = None;
                    (self.place, self.find, self.starts) = (Some(spot), true, Some(false));
                }
                Act::Remove(key) => self.remove(cx, key, now),
                Act::Duplicate(key) => self.duplicate(ui, key, now),
                Act::Split(key) => self.split(ui, key, now),
                Act::Run(key) => {
                    if let Some(id) = flow(self, key) {
                        cx.ctl.automations(Command::RunFlow { id });
                    }
                }
                Act::Stop(key) => {
                    if let Some(id) = flow(self, key) {
                        cx.ctl.automations(Command::StopFlow { id });
                    }
                }
                Act::Turn(key, on) => self.turn(cx, key, on, now),
                Act::Update(key) if self.doc.stack(key).is_some_and(|s| s.mine.is_some()) => self.update_mine(cx, key, now),
                Act::Update(key) => self.save(cx, key, true, now),
                Act::AsKept(key) if self.doc.stack(key).is_some_and(|s| s.mine.is_some()) => self.mine_as_kept(key, now),
                Act::AsKept(key) => self.as_kept(key, now),
                Act::Reach(key) => self.reach(key),
                Act::MakeOne(key) => self.make_one(cx, key, now),
                Act::OpenMine(id) => self.open_mine(ui, &id, None, sight, now),
                Act::LetGo { id, from } => self.asks_to_go(id, from),
                Act::Does(key, wants) => self.does(ui, key, wants, sight, now),
                Act::Try(key) => self.try_it(cx, key),
                Act::Moves => todo.push(Do::Tab(Tab::Vrcnext)),
                Act::Leave { key, at, to } => {
                    // As it is drawn, also while something of it is missing.
                    if let Some(flow) = self.doc.stack(key).and_then(|s| s.drawn().onto(&Flow::new(Start::Press, Vec::new()))) {
                        let own = self.doc.stack(key).and_then(|s| s.of);
                        todo.push(Do::ShareOf { flow: Box::new(flow), own, at, to });
                    }
                }
                Act::Lift { key, rest } => self.lift(&cam, &ctx, key, rest),
            }
        }
        self.settle(&ctx, cx);
    }

    /// The view moved and zoomed by the pointer.
    fn moves(&mut self, ui: &Ui, ground: &egui::Response, area: Rect, over: impl Fn(Pos2) -> bool) {
        let ctx = ui.ctx();
        let Some(view) = self.view else { return };
        let (pointer, delta, middle) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.delta(), i.pointer.button_down(PointerButton::Middle)));
        let here = pointer.filter(|p| over(*p) && ui.rect_contains_pointer(area));
        let mut to = view;
        if ground.dragged_by(PointerButton::Primary) || (middle && here.is_some()) {
            to.at -= delta / view.zoom;
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
        if let Some(p) = here.filter(|_| !popup::any_open(ctx)) {
            let (scroll, pinch) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            to.at -= scroll / view.zoom;
            if pinch != 1.0 {
                to.zoom = (view.zoom * pinch).clamp(ZOOMS[0], ZOOMS[1]);
                // What the pointer is on stays under it.
                to.at += (p - area.min) * (1.0 / view.zoom - 1.0 / to.zoom);
            }
        }
        // Near an edge while something is held: the surface goes on under it.
        if let (true, Some(p)) = (self.drag.is_some(), pointer.filter(|p| over(*p))) {
            let edge = |lo: f32, hi: f32, v: f32| {
                if v < lo + 40.0 {
                    v - lo - 40.0
                } else if v > hi - 40.0 {
                    v - hi + 40.0
                } else {
                    0.0
                }
            };
            // (Not towards the palette: what is held there is let go to remove it.)
            let sideways = if p.x > area.center().x { edge(area.left(), area.right(), p.x) } else { 0.0 };
            let by = vec2(sideways, edge(area.top(), area.bottom(), p.y));
            if by != Vec2::ZERO {
                to.at += by * 14.0 * ctx.input(|i| i.stable_dt.min(0.05)) / view.zoom;
                ctx.request_repaint();
            }
        }
        if to != view {
            // It is the hand's from here, wherever a glide had come to.
            if self.glide.is_some() {
                if let Some(seen) = self.seen(ctx) {
                    to.at += seen.at - view.at;
                    if to.zoom == view.zoom {
                        to.zoom = seen.zoom;
                    }
                }
                self.glide = None;
            }
            (self.view, self.viewed) = (Some(to), true);
            self.changed = Some(anim::time(ctx));
        }
    }

    /// Larger or smaller around the middle of what is in sight; 0 goes back to 100 %.
    pub(super) fn zoom_by(&mut self, ctx: &egui::Context, by: f32, sight: Rect) {
        let Some(view) = self.view else { return };
        let zoom = if by == 0.0 { 1.0 } else { (view.zoom * by).clamp(ZOOMS[0], ZOOMS[1]) };
        let c = sight.center() - self.origin;
        self.viewed = true;
        self.glide_to(View { at: view.at + c * (1.0 / view.zoom - 1.0 / zoom), zoom }, ctx);
    }

    pub(super) fn fit(&mut self, ui: &Ui, sight: Rect) {
        if let Some(view) = self.fitting(ui, sight.shrink(8.0), ZOOMS[0]) {
            self.viewed = true;
            self.glide_to(view, ui.ctx());
        }
    }

    /// The keys, while nothing is being written and nothing lies over the surface.
    fn keys(&mut self, ui: &mut Ui, cx: &Cx, sight: Rect, now: f64) {
        let ctx = ui.ctx().clone();
        if popup::any_open(&ctx) || ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        let press = |m: Modifiers, k: Code| ctx.input_mut(|i| i.consume_key(m, k));
        if self.drag.is_some() {
            if press(Modifiers::NONE, Code::Escape) {
                if let Some(d) = self.drag.take() {
                    self.doc.stacks = d.before;
                    self.stamp += 1;
                }
            }
            return;
        }
        if self.card.is_some() {
            if press(Modifiers::NONE, Code::Escape) {
                self.focus = self.sel;
                self.close();
            }
            return;
        }
        if (self.place.is_some() || self.begun) && press(Modifiers::NONE, Code::Escape) {
            (self.place, self.begun) = (None, false);
            self.search.clear();
            return;
        }
        if ctx.memory(|m| m.focused()).is_some_and(|id| egui::TextEdit::load_state(&ctx, id).is_some()) {
            return;
        }
        let command = Modifiers::COMMAND;
        if press(command | Modifiers::SHIFT, Code::Z) || press(command, Code::Y) {
            self.step_back(cx, true, now);
        } else if press(command, Code::Z) {
            self.step_back(cx, false, now);
        } else if press(command, Code::Num0) {
            self.fit(ui, sight);
        } else if press(command, Code::Plus) || press(command, Code::Equals) {
            self.zoom_by(&ctx, 1.25, sight);
        } else if press(command, Code::Minus) {
            self.zoom_by(&ctx, 0.8, sight);
        } else if press(command, Code::F) {
            self.find = true;
        }
        let Some(sel) = self.sel.filter(|k| self.doc.stack_of(*k).is_some()) else { return };
        // Shift and an arrow: one more, or one less, of the blocks chosen together.
        for (key, by) in [(Code::ArrowDown, 1), (Code::ArrowUp, -1)] {
            if press(Modifiers::SHIFT, key) {
                let to = self.upto.filter(|(from, _)| *from == sel).map_or(sel, |(_, to)| to);
                let next = self.doc.spot_of(to).and_then(|s| self.doc.list(s.holder, s.other)?.get(s.at.checked_add_signed(by)?).map(|b| b.key));
                if let Some(next) = next {
                    self.upto = Some((sel, next));
                }
                return;
            }
        }
        if press(Modifiers::NONE, Code::Delete) || press(Modifiers::NONE, Code::Backspace) {
            self.remove(cx, sel, now);
        } else if press(command, Code::D) {
            self.duplicate(ui, sel, now);
        } else if press(Modifiers::NONE, Code::Escape) {
            self.sel = None;
        } else {
            let ways = [(Code::ArrowUp, vec2(0.0, -1.0)), (Code::ArrowDown, vec2(0.0, 1.0)), (Code::ArrowLeft, vec2(-1.0, 0.0)), (Code::ArrowRight, vec2(1.0, 0.0))];
            let Some((_, way)) = ways.into_iter().find(|(k, _)| press(Modifiers::ALT, *k)) else { return };
            let before = self.doc.stacks.clone();
            let moved = match self.doc.spot_of(sel) {
                Some(_) if way.y != 0.0 => self.doc.nudge(sel, way.y > 0.0),
                Some(_) => false,
                // What starts a flow takes the stack along.
                None => {
                    let key = self.doc.stack_of(sel).map(|s| s.key);
                    key.and_then(|k| self.doc.stack_mut(k)).map(|s| s.at = [s.at[0] + way.x * 24.0, s.at[1] + way.y * 24.0]).is_some()
                }
            };
            if moved {
                self.marked(before);
                self.touch(now);
                self.focus = Some(sel);
                self.reveal(ui, sel, sight);
            }
        }
    }

    /// Takes a block, the rest of its stack with it, or the whole stack, into the hand.
    fn lift(&mut self, cam: &Cam, ctx: &egui::Context, key: Key, rest: bool) {
        let Some(from) = ctx.input(|i| i.pointer.press_origin()).map(|p| cam.surface(p)) else { return };
        let Some(s) = self.doc.stack_of(key) else { return };
        let (stack, at) = (s.key, pos2(s.at[0], s.at[1]));
        let first = s.start.is_none() && s.of.is_none() && s.mine.is_none() && s.blocks.first().is_some_and(|b| b.key == key) && (rest || s.blocks.len() == 1);
        let whole = key == stack || s.start.as_ref().is_some_and(|b| b.0 == key) || first;
        self.sel = Some(if key == stack { s.head() } else { key });
        let before = self.doc.stacks.clone();
        self.close();
        (self.place, self.begun) = (None, false);
        if whole {
            self.drag = Some(Drag { blocks: Vec::new(), start: None, stack: Some(stack), grab: from - at, before, spot: None, onto: None });
            // On top of the others from now on.
            if let Some(i) = self.doc.stacks.iter().position(|s| s.key == stack) {
                let s = self.doc.stacks.remove(i);
                self.doc.stacks.push(s);
            }
            return;
        }
        let corner = self.laid.get(&stack).and_then(|(_, l)| l.of(key).map(|l| l.rect.min.to_vec2())).unwrap_or_default();
        let spot = self.doc.spot_of(key);
        let blocks = self.doc.take(key, rest);
        self.stamp += 1;
        self.drag = Some(Drag { blocks, start: None, stack: None, grab: from - (at + corner), before, spot, onto: None });
    }

    /// What is in the hand follows the pointer; let go, it lies where the mark was.
    fn dragged(&mut self, ui: &Ui, cx: &Cx, cam: &Cam, area: Rect, palette: Rect, now: f64) {
        let Some(mut d) = self.drag.take() else { return };
        let ctx = ui.ctx();
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        let (pointer, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let Some(pointer) = pointer else {
            self.drag = Some(d);
            return;
        };
        let p = cam.surface(pointer);
        let away = palette.contains(pointer) || !area.contains(pointer);
        if let Some(key) = d.stack {
            if let Some(s) = self.doc.stack_mut(key) {
                let at = p - d.grab;
                s.at = [at.x, at.y];
            }
        } else {
            // (The hole of a moment ago is still there: what the pointer is over is measured with it.)
            let hole = self.hole_of(ui, &d);
            (d.spot, d.onto) = (None, None);
            // The one on top first.
            let all: Vec<(Key, Pos2)> = self.doc.stacks.iter().rev().map(|s| (s.key, pos2(s.at[0], s.at[1]))).collect();
            for (key, at) in all {
                if away || self.locked(cx, key) {
                    continue;
                }
                let hole = hole.filter(|(s, _)| self.doc.stack_of(s.holder).is_some_and(|t| t.key == key));
                let laid = self.laid(ui, key, hole);
                let Some(spot) = laid.spot((p - at).to_pos2()) else { continue };
                // A block of the person's own starts nothing, and does not hold itself.
                if d.start.is_some() && self.doc.stack(key).is_some_and(|s| s.mine.is_some()) || self.holds_itself(key, &d.blocks) {
                    continue;
                }
                if d.start.is_some() {
                    d.onto = Some(key);
                } else {
                    d.spot = Some(spot);
                }
                break;
            }
        }
        if down {
            self.drag = Some(d);
            return;
        }
        let fresh = d.stack.is_none() && !lay_before(&d);
        if away {
            match d.stack {
                Some(key) => {
                    // It goes from where it lay, for Undo.
                    self.doc.stacks = d.before;
                    self.remove_stack(cx, key, now);
                }
                // Out of the palette and back: nothing happened.
                None if fresh => self.doc.stacks = d.before,
                None => {
                    self.marked(d.before);
                    self.touch(now);
                }
            }
            self.stamp += 1;
            return;
        }
        self.marked(d.before);
        if d.stack.is_some() {
            self.touch(now);
            return;
        }
        let corner = p - d.grab;
        let key = d.start.as_ref().map(|s| s.0).or(d.blocks.first().map(|b| b.key));
        // One just taken from the palette still needs its value.
        let asks = match (&d.start, d.blocks.as_slice()) {
            (Some((_, start)), _) => palette::start_asks(start).map(Of::Start),
            (None, [b]) => palette::step_asks(&b.step).map(Of::Step),
            _ => None,
        }
        .filter(|_| fresh);
        match (d.spot, d.onto) {
            (Some(spot), _) => {
                self.doc.put(spot, d.blocks);
            }
            (None, Some(stack)) => {
                if let Some(s) = self.doc.stack_mut(stack) {
                    s.start = d.start;
                }
            }
            (None, None) => {
                self.lay_down(d.blocks, d.start, corner);
            }
        }
        self.stamp += 1;
        if let Some(key) = key {
            if let Some((stack, at)) = self.doc.stack_of(key).map(|s| (s.key, pos2(s.at[0], s.at[1]))) {
                let laid = self.laid(ui, stack, None);
                if let Some(l) = laid.of(key) {
                    let n = self.number();
                    self.landed = Some((key, corner - (at + l.rect.min.to_vec2()), n));
                }
            }
            (self.sel, self.focus) = (Some(key), Some(key));
            if let Some(of) = asks {
                self.open(key, of, false);
            }
        }
        self.touch(now);
    }

    /// Whether a stack is not to be changed now: it moves to VRCNext, or is on in both.
    fn locked(&self, cx: &Cx, key: Key) -> bool {
        let Some(Own::Flow(id)) = self.doc.stack(key).and_then(|s| s.of) else { return false };
        cx.snap.automations.moves.iter().any(|m| m.ours.contains(&id) && matches!(m.stage, Stage::Going | Stage::Both))
    }

    /// The room made for what is in the hand, or for what "+" waits for.
    fn hole(&self, ui: &Ui) -> Option<(Spot, f32)> {
        match (&self.drag, self.place) {
            (Some(d), _) => self.hole_of(ui, d),
            (None, Some(spot)) => Some((spot, HEAD)),
            _ => None,
        }
    }

    fn hole_of(&self, ui: &Ui, d: &Drag) -> Option<(Spot, f32)> {
        let spot = d.spot?;
        let tall = held(d).map_or(HEAD, |s| layout::lay(&s, None, &mut |of, w| line(ui, &of, w)).size.y - layout::ADD - GAP);
        Some((spot, tall.clamp(HEAD, 260.0)))
    }

    /// What is in the hand, over everything on the surface.
    fn ghost(&self, ui: &Ui, launcher: &mut launcher::State, cam: &Cam) {
        let Some(d) = self.drag.as_ref().filter(|d| d.stack.is_none()) else { return };
        let (Some(pointer), Some(stack)) = (ui.input(|i| i.pointer.latest_pos()), held(d)) else { return };
        let laid = layout::lay(&stack, None, &mut |of, w| line(ui, &of, w));
        let z = cam.view.zoom;
        let at = pointer - d.grab * z;
        let mut p = ui.painter().clone();
        p.set_clip_rect(ui.ctx().content_rect());
        if let Some(first) = laid.lines.first() {
            paint::shadow(&p, Rect::from_min_size(at, first.rect.size() * z), 16.0 * z, vec2(0.0, 14.0), 34.0, -6.0, theme::black(0.55));
        }
        // The block under it shows through.
        p.multiply_opacity(0.86);
        let look = Look { cam: *cam, at, marks: HashMap::new(), flow: None, loose: false, ghost: true, blanks: &[] };
        for l in laid.lines.iter().filter(|l| !matches!(l.what, What::Add(_) | What::AddOtherwise)) {
            paint_line(&p, launcher, &stack, l, l.rect, &look, 0.0, false, false);
        }
    }

    /// While something is held, the palette is where it goes away.
    fn bin(&self, ui: &Ui, palette: Rect) {
        let ctx = ui.ctx();
        let holds = self.drag.as_ref().is_some_and(|d| d.stack.is_some() || lay_before(d));
        let over = holds && ctx.input(|i| i.pointer.latest_pos()).is_some_and(|p| palette.contains(p));
        let k = anim::toggle(ctx, Id::unique("play-bin"), over, Spring::SNAPPY).clamp(0.0, 1.0);
        if k < 0.01 {
            return;
        }
        let p = ui.painter();
        widgets::frame(p, palette, 20.0, theme::alpha(theme::mix(theme::ink_800(), theme::DANGER, 0.12), 0.92 * k));
        widgets::icon(p, palette.center() - vec2(0.0, 12.0), icons::TRASH, 24.0, theme::alpha(theme::DANGER, k));
        if palette.width() > 120.0 {
            let says = Txt::new(tr("Let go to remove"), 13.0).weight(weight::MEDIUM).color(theme::alpha(theme::fg(), k));
            widgets::text_truncated(p, palette.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, &says, palette.width() - 20.0);
        }
    }

    /// One stack: its name and how it is, its blocks, each pressed and taken by the pointer.
    #[allow(clippy::too_many_arguments)]
    fn stack(&mut self, ui: &mut Ui, cx: &Cx, launcher: &mut launcher::State, cam: &Cam, sight: Rect, key: Key, hole: Option<(Spot, f32)>, list: &[Row], now_s: i64, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let hole = hole.filter(|(s, _)| self.doc.stack_of(s.holder).is_some_and(|t| t.key == key));
        let laid = self.laid(ui, key, hole);
        let (focus, hint) = (self.focus, self.place.is_some() && self.drag.is_none());
        let Some(stack) = self.doc.stack(key) else { return };
        let z = cam.view.zoom;
        let row = stack.of.and_then(|o| list.iter().find(|r| own(r.kept) == o));
        let as_kept = self.drawn_as_kept(stack);
        let locked = self.locked(cx, key);
        let look = Look {
            cam: *cam,
            at: cam.screen(pos2(stack.at[0], stack.at[1])),
            marks: row.filter(|_| as_kept).map(|r| marks(stack, &r.flow, running(cx, stack.of))).unwrap_or_default(),
            flow: row.map(|r| &r.flow),
            loose: stack.start.is_none() && stack.mine.is_none(),
            ghost: false,
            blanks: &[],
        };
        let whole = Rect::from_min_size(look.at - vec2(0.0, TOP * z), vec2(W, laid.size.y + TOP) * z).expand(8.0);
        let visible = whole.intersects(ui.clip_rect());
        let p = ui.painter().clone();
        if self.drag.as_ref().is_some_and(|d| d.stack == Some(key)) {
            paint::shadow(&p, Rect::from_min_size(look.at, laid.size * z), 16.0 * z, vec2(0.0, 14.0), 34.0, -6.0, theme::black(0.5));
        }
        // Where each block is now: it springs to its place, so that room is made by moving.
        let shown: Vec<Rect> = laid
            .lines
            .iter()
            .map(|l| {
                if !visible {
                    return l.rect;
                }
                let [y, h] = anim::spring(&ctx, Id::unique(("play-line", key, l.key, l.what)), [l.rect.top(), l.rect.height()], Spring::SNAPPY);
                Rect::from_min_size(pos2(l.rect.left(), y), vec2(l.rect.width(), h.max(0.0)))
            })
            .collect();
        // What was just let go comes from the hand.
        let from = match self.landed {
            Some((landed, by, n)) if stack.has(landed) => by * anim::spring_from(&ctx, Id::unique(("play-landed", n)), [1.0], [0.0], Spring::BOUNCY)[0],
            _ => Vec2::ZERO,
        };
        let comes = |k: Key| from != Vec2::ZERO && self.landed.is_some_and(|(l, ..)| l == k || stack.block(l).is_some_and(|b| b.has(k)));

        for (l, r) in laid.lines.iter().zip(&shown) {
            let on = Rect::from_min_size(look.at + r.min.to_vec2() * z, r.size() * z);
            let head = Rect::from_min_size(on.min, vec2(on.width(), l.head * z));
            match l.what {
                What::Start | What::Block => {
                    let id = Id::unique(("play-block", l.key));
                    let resp = ui.interact(head, id, Sense::click_and_drag());
                    if visible {
                        let title = l.pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ");
                        widgets::note_control(&ctx, &title, head, true);
                    }
                    if focus == Some(l.key) {
                        resp.request_focus();
                    }
                    if resp.gained_focus() && !resp.clicked() {
                        acts.push(Act::Select(l.key));
                    }
                    let first = l.pieces.iter().find_map(|p| p.field);
                    let of = |f: Field| if l.what == What::Start { Of::Start(f) } else { Of::Step(f) };
                    if resp.drag_started_by(PointerButton::Primary) {
                        acts.push(Act::Lift { key: if locked { key } else { l.key }, rest: ctx.input(|i| i.modifiers.shift) });
                    } else if resp.clicked_by(PointerButton::Primary) {
                        resp.request_focus();
                        let shift = ctx.input(|i| i.modifiers.shift) && l.what == What::Block;
                        acts.push(if locked { Act::Moves } else if shift { Act::Reach(l.key) } else { Act::Select(l.key) });
                    } else if resp.clicked() {
                        // By key: what it holds opens.
                        acts.push(match first {
                            Some(f) if !locked => Act::Card(l.key, of(f), true),
                            _ => Act::Select(l.key),
                        });
                    }
                    let block = stack.block(l.key);
                    let splits = block.is_some() && self.doc.spot_of(l.key).is_some_and(|s| s.at > 0 || s.holder != key || stack.start.is_some());
                    let own = block.is_some_and(|b| matches!(b.step, Step::Group { .. }));
                    let together = self.chosen_together().is_some() && self.is_among(l.key);
                    let choices = || if locked { Vec::new() } else { menu(block.is_some(), splits, first.is_some(), own, together) };
                    let picked = popup::context_menu(ui, &resp, "play-menu", choices, |(_, name, glyph)| {
                        let item = Item::new(name).icon(glyph);
                        if *glyph == icons::TRASH { item.danger() } else { item }
                    });
                    match picked.map(|p| p.0) {
                        Some(0) => acts.extend(first.map(|f| Act::Card(l.key, of(f), false))),
                        Some(1) => acts.push(Act::Duplicate(l.key)),
                        Some(2) => acts.push(Act::Split(l.key)),
                        Some(4) => acts.push(Act::MakeOne(l.key)),
                        Some(5) => acts.push(Act::Does(l.key, mine::Wants::Open)),
                        Some(6) => acts.push(Act::Does(l.key, mine::Wants::Apart)),
                        Some(_) => acts.push(Act::Remove(l.key)),
                        None => {}
                    }
                    if !visible {
                        continue;
                    }
                    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() && self.drag.is_none(), Spring::SNAPPY).clamp(0.0, 1.0);
                    let r = if comes(l.key) { r.translate(from) } else { *r };
                    paint_line(&p, launcher, stack, l, r, &look, hover, locked, false);
                    // Its values.
                    for (i, piece) in l.pieces.iter().enumerate() {
                        let Some(field) = piece.field else { continue };
                        let at = Rect::from_min_size(head.min + piece.rect.min.to_vec2() * z, piece.rect.size() * z);
                        let resp = ui.interact(at, id.with(("pill", i)), Sense::click());
                        widgets::note_control(&ctx, if field == Field::More { tr("One more check") } else { &piece.text }, at, true);
                        let lit = anim::toggle(&ctx, resp.id.with("hover"), (resp.hovered() || resp.has_focus()) && self.drag.is_none(), Spring::SNAPPY).clamp(0.0, 1.0);
                        if lit > 0.01 {
                            p.rect_filled(at, theme::radius(at.height() * 0.5), theme::white(0.09 * lit));
                        }
                        if resp.clicked() {
                            acts.push(if locked { Act::Moves } else { Act::Card(l.key, of(field), !resp.clicked_by(PointerButton::Primary)) });
                        }
                        resp.on_hover_cursor(CursorIcon::PointingHand);
                    }
                    if let Some((_, says)) = block.zip(row).and_then(|(b, r)| step_note(&r.flow, &b.step)) {
                        let mark = Rect::from_center_size(pos2(head.right() - 15.0 * z, head.top() + HEAD * 0.5 * z), vec2(24.0, 24.0) * z);
                        ui.interact(mark, id.with("note"), Sense::hover()).on_hover_text(says);
                    }
                    let sel = anim::toggle(&ctx, id.with("sel"), self.sel == Some(l.key) || self.is_among(l.key), Spring::SNAPPY).clamp(0.0, 1.0);
                    if sel > 0.01 {
                        let ring = Rect::from_min_size(look.at + r.min.to_vec2() * z, r.size() * z);
                        p.rect_stroke(ring, theme::radius(16.0 * z), Stroke::new(1.5, theme::white(0.62 * sel)), egui::StrokeKind::Inside);
                    }
                }
                What::Add(_) | What::AddOtherwise => {
                    if locked || !visible {
                        continue;
                    }
                    let other = !matches!(l.what, What::Add(false));
                    let spot = Spot { holder: l.key, other, at: self.doc.list(l.key, other).map_or(0, Vec::len) };
                    if self.place == Some(spot) {
                        continue;
                    }
                    let text = match l.what {
                        What::AddOtherwise => tr("Otherwise…"),
                        _ if spot.at == 0 => tr("Put a block here"),
                        _ => "",
                    };
                    if add(ui, head, z, (l.key, other), text, self.drag.is_some()) {
                        acts.push(Act::Place(spot));
                    }
                }
                _ if visible => paint_line(&p, launcher, stack, l, *r, &look, 0.0, locked, hint),
                _ => {}
            }
        }
        if visible {
            // Room for what starts a flow is where that is.
            if self.drag.as_ref().is_some_and(|d| d.onto == Some(key)) {
                let above = Rect::from_min_size(pos2(0.0, -HEAD - GAP), vec2(W, HEAD));
                let r = laid.lines.first().filter(|l| l.what == What::Start).map_or(above, |l| l.rect);
                let on = Rect::from_min_size(look.at + r.min.to_vec2() * z, r.size() * z);
                p.rect_stroke(on, theme::radius(16.0 * z), Stroke::new(2.0, theme::accent()), egui::StrokeKind::Inside);
            }
            if stack.mine.is_some() {
                self.over_mine(ui, cam, sight, key, acts);
            } else {
                self.over_stack(ui, cx, cam, sight, key, row, as_kept, locked, now_s, acts);
            }
        }
        if focus.is_some_and(|k| laid.of(k).is_some()) {
            self.focus = None;
        }
    }
}

/// The ground, the tile and the words of one line of a stack, at `r` from its corner. `hint`: what to do with the place that is chosen is said in it.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_line(p: &Painter, launcher: &mut launcher::State, stack: &Stack, l: &layout::Line<Piece>, r: Rect, look: &Look<'_>, hover: f32, dim: bool, hint: bool) {
    let z = look.cam.view.zoom;
    let on = Rect::from_min_size(look.at + r.min.to_vec2() * z, r.size() * z);
    if !on.expand(4.0).intersects(p.clip_rect()) {
        return;
    }
    if l.joined && !look.ghost && matches!(l.what, What::Hole | What::Start | What::Block) {
        let x = on.left() + (8.0 + TILE * 0.5) * z;
        p.rect_filled(Rect::from_min_max(pos2(x - z.max(0.5), on.top() - (GAP + 1.0) * z), pos2(x + z.max(0.5), on.top() + 1.0)), 0.0, theme::white(0.16));
    }
    let radius = theme::radius(16.0 * z);
    match l.what {
        What::Ground(_) => {
            p.rect_filled(on, theme::radius(14.0 * z), theme::alpha(theme::ink_950(), 0.62));
        }
        What::Otherwise => {
            widgets::text(p, pos2(on.left() + 18.0 * z, on.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Otherwise"), letters(12.5, z)).weight(weight::MEDIUM).color(theme::fg_3()));
        }
        What::Hole => {
            p.rect_filled(on, radius, theme::alpha(theme::accent(), 0.09));
            p.rect_stroke(on, radius, Stroke::new(1.5, theme::alpha(theme::accent(), 0.7)), egui::StrokeKind::Inside);
            if hint {
                widgets::text_truncated(p, on.center(), Align2::CENTER_CENTER, &Txt::new(tr("Choose a block on the left"), letters(12.5, z)).color(theme::fg_2()), on.width() - 16.0);
            }
        }
        What::Start | What::Block => {
            let block = stack.block(l.key);
            let start = l.what == What::Start;
            let quiet = look.loose && !look.ghost || dim;
            let mark = look.marks.get(&l.key);
            let ground = match (start, quiet) {
                (true, _) => theme::mix(theme::ink_800(), theme::accent(), 0.085),
                (_, true) => theme::mix(theme::ink_800(), theme::ink_850(), 0.7),
                _ => theme::ink_800(),
            };
            p.rect_filled(on, radius, theme::mix(ground, theme::ink_700(), 0.45 * hover));
            if let Some(Mark::Now | Mark::Round(_)) = mark {
                let strong = if mark == Some(&Mark::Now) { 0.95 } else { 0.35 };
                p.rect_stroke(on, radius, Stroke::new(1.5, theme::alpha(theme::accent(), strong)), egui::StrokeKind::Inside);
            }
            let tile = Rect::from_min_size(on.min + vec2(8.0, 8.0) * z, vec2(TILE, TILE) * z);
            // Who it is about, when it is someone in particular: one who is still to be chosen has no face.
            let who = stack.start.as_ref().filter(|_| start).and_then(|s| s.1.who());
            let people: Vec<(&str, &str)> = who.map(|w| w.people().iter().filter(|p| !document::is_blank(&p.id)).map(|p| (p.id.as_str(), p.name.as_str())).collect()).unwrap_or_default();
            if !people.is_empty() {
                launcher::people_picture(p, tile, launcher, &people, icons::USERS, !quiet);
            } else {
                let (glyph, tint) = match (&stack.start, block) {
                    (Some((_, s)), _) if start => (draw::start_glyph(s), Tint::Accent),
                    (_, Some(b)) if mark == Some(&Mark::Failed) => (draw::step_glyph(&b.step), Tint::Failed),
                    (_, Some(b)) => (draw::step_glyph(&b.step), draw::step_tint(&b.step)),
                    _ => (icons::PLUS, Tint::Plain),
                };
                draw::tile(p, tile, glyph, tint);
            }
            let ink = if quiet { theme::fg_2() } else { theme::fg() };
            for piece in &l.pieces {
                let at = Rect::from_min_size(on.min + piece.rect.min.to_vec2() * z, piece.rect.size() * z);
                match piece.field {
                    None => {
                        widgets::text(p, pos2(at.left(), at.center().y), Align2::LEFT_CENTER, &Txt::new(&piece.text, letters(WORDS, z)).weight(weight::MEDIUM).color(ink));
                    }
                    Some(Field::More) => {
                        p.circle_filled(at.center(), at.height() * 0.42, theme::white(0.07));
                        widgets::icon(p, at.center(), icons::PLUS, 11.0 * z, theme::fg_2());
                    }
                    Some(_) => {
                        let blank = look.blanks.contains(&piece.text);
                        let ink = if blank { theme::accent() } else { ink };
                        p.rect_filled(at, theme::radius(at.height() * 0.5), if blank { theme::alpha(theme::accent(), 0.16) } else { theme::white(0.085) });
                        // (A little more room than was measured: letters come in halves at any zoom.)
                        widgets::text_truncated(p, at.center(), Align2::CENTER_CENTER, &Txt::new(&piece.text, letters(VALUE, z)).weight(weight::SEMIBOLD).color(ink), at.width() - 12.0 * z);
                    }
                }
            }
            let y = on.top() + HEAD * 0.5 * z;
            if let Some(Mark::Round(says)) = mark {
                widgets::text(p, pos2(on.right() - 14.0 * z, y), Align2::RIGHT_CENTER, &Txt::new(says, letters(12.0, z)).weight(weight::SEMIBOLD).color(theme::accent()));
            } else if let Some((glyph, _)) = block.zip(look.flow).and_then(|(b, f)| step_note(f, &b.step)) {
                widgets::icon(p, pos2(on.right() - 15.0 * z, y), glyph, 13.0 * z, theme::fg_3());
            }
        }
        What::Add(_) | What::AddOtherwise => {}
    }
}


/// Whether what is in the hand lay on the surface before, rather than in the palette.
fn lay_before(d: &Drag) -> bool {
    d.before.iter().any(|s| d.blocks.iter().any(|b| s.has(b.key)))
}

/// What is in the hand, as a stack of its own.
fn held(d: &Drag) -> Option<Stack> {
    d.stack.is_none().then(|| Stack { key: Key::MAX, at: [0.0, 0.0], start: d.start.clone(), blocks: d.blocks.clone(), of: None, mine: None, name: String::new(), once: false, until: None, rest: 0 })
}

/// Where a run is, on the blocks: the one it is at, the rounds, and the one that failed last.
fn marks(stack: &Stack, flow: &Flow, run: Option<&Running>) -> HashMap<Key, Mark> {
    let mut out = HashMap::new();
    let numbers = stack.numbers(flow);
    if let Some(run) = run {
        out.extend(run.step.and_then(|n| numbers.get(&n)).map(|k| (*k, Mark::Now)));
        for (n, round) in &run.rounds {
            let Some(key) = numbers.get(n) else { continue };
            let says = match stack.block(*key).map(|b| &b.step) {
                Some(Step::Loop { how: How::Times { times }, .. }) => tr!("{n} of {count}", n = round, count = times),
                _ => tr!("Round {n}", n = round),
            };
            out.insert(*key, Mark::Round(says));
        }
    } else if let Some(Went::Failed { step, .. }) = flow.last.as_ref().map(|l| &l.went) {
        out.extend(numbers.get(step).map(|k| (*k, Mark::Failed)));
    }
    out
}

/// The surface's dots, farther apart as it is zoomed out.
fn dots(p: &Painter, area: Rect, cam: &Cam) {
    let mut step = 24.0 * cam.view.zoom;
    while step < 17.0 {
        step *= 2.0;
    }
    let first = |from: f32, at: f32| from + step - (at * cam.view.zoom).rem_euclid(step);
    let mut mesh = egui::Mesh::default();
    let color = theme::white(0.055);
    let mut y = first(area.top(), cam.view.at.y);
    while y < area.bottom() - 2.0 {
        let mut x = first(area.left(), cam.view.at.x);
        while x < area.right() - 2.0 {
            mesh.add_colored_rect(Rect::from_center_size(pos2(x, y), vec2(1.6, 1.6)), color);
            x += step;
        }
        y += step;
    }
    p.add(egui::Shape::mesh(mesh));
}

/// The "+" of a list, its words beside it where the list is empty.
fn add(ui: &mut Ui, at: Rect, z: f32, salt: (Key, bool), text: &str, dragging: bool) -> bool {
    let id = Id::unique(("play-add", salt));
    let c = pos2(at.left() + (8.0 + TILE * 0.5) * z, at.center().y);
    let txt = Txt::new(text, letters(12.5, z));
    let w = if text.is_empty() { 0.0 } else { widgets::text_size(ui, &txt).x + 10.0 * z };
    let hit = Rect::from_min_max(pos2(c.x - 13.0 * z, c.y - 13.0 * z), pos2(c.x + 13.0 * z + w, c.y + 13.0 * z));
    let resp = ui.interact(hit, id, Sense::click());
    widgets::note_control(ui.ctx(), if text.is_empty() { tr("Add a block") } else { text }, hit, true);
    let hover = anim::toggle(ui.ctx(), id.with("hover"), (resp.hovered() || resp.has_focus()) && !dragging, Spring::SNAPPY).clamp(0.0, 1.0);
    let p = ui.painter();
    p.circle_filled(c, 11.0 * z, theme::mix(theme::ink_800(), theme::ink_600(), hover));
    widgets::icon(p, c, icons::PLUS, 11.0 * z, theme::mix(theme::fg_3(), theme::fg(), hover));
    if !text.is_empty() {
        widgets::text(p, pos2(c.x + 18.0 * z, c.y), Align2::LEFT_CENTER, &txt.color(theme::mix(theme::fg_3(), theme::fg(), hover)));
    }
    let pressed = resp.clicked();
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if text.is_empty() {
        resp.on_hover_text(tr("Add a block"));
    }
    pressed
}

fn menu(held: bool, splits: bool, values: bool, own: bool, together: bool) -> Vec<(u8, &'static str, &'static str)> {
    let mut all = Vec::new();
    if values {
        all.push((0, tr("Edit"), icons::PENCIL_SIMPLE));
    }
    all.push((1, tr("Duplicate"), icons::COPY));
    if splits {
        all.push((2, tr("Split from here"), icons::SCISSORS));
    }
    if own {
        all.extend([(5, tr("See its blocks"), icons::STACK), (6, tr("Put its blocks here"), icons::ROWS)]);
    }
    if held {
        all.push((4, if together { tr("Make one block of these") } else { tr("Make one block from here on") }, icons::STACK));
    }
    all.push((3, if held { tr("Remove") } else { tr("Delete the flow") }, icons::TRASH));
    all
}
