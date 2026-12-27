//! The playground (batch 1239, owner: "more of a playground layout style"): the flows as stacks of blocks on a surface that is moved and
//! zoomed, with every block there is beside it. Blocks are dragged in, moved, put inside each other and dropped back; all of it by
//! plain presses and by the keyboard too.
//!
//! What is drawn is kept at once ([`Command::Board`]). A flow that is on runs as it was until Update is pressed; one that is off is
//! kept as it is drawn as soon as it is whole. What hangs on nothing is kept here and never runs.

mod around;
pub mod doc;
mod kept;
pub mod layout;
mod mine;
mod palette;
pub mod still;
mod surface;

use super::editor::{Editor, Field};
use super::{Kept, Row};
use super::travel::Adding;
use crate::automations_view::{Came, Command, Old, Own, Running};
use crate::controller::friend_watch;
use crate::pages::Cx;
use doc::{Block, Doc, Drawn, Key, Spot, Stack};
use egui::{pos2, vec2, Id, Pos2, Rect, Ui, Vec2};
use layout::{Laid, What, W};
use palette::{start_asks, step_asks, Thing};
use orbiters_i18n::tr;
use orbiters_n4n0_core::flows::mine::Mine;
use orbiters_n4n0_core::flows::walk::How;
use orbiters_n4n0_core::flows::{document, Flow, Start, Step};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{weight, Txt};
use orbiters_ui::widgets;
use std::collections::HashMap;
use std::rc::Rc;

/// How long after the last change it is kept, and how long the service has to answer (seconds).
const SETTLES: f64 = 0.45;
const ANSWERS: f64 = 4.0;
const UNDOS: usize = 100;
/// The least and the most it is zoomed.
const ZOOMS: [f32; 2] = [0.3, 1.6];

/// A piece of a block's line, laid out: words, or a value that is pressed.
#[derive(Clone, Debug)]
pub struct Piece {
    pub rect: Rect,
    pub text: String,
    pub(super) field: Option<Field>,
}

/// Where the surface is looked at from: what is at its top left corner, and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub at: Vec2,
    pub zoom: f32,
}

/// The surface on the screen.
#[derive(Clone, Copy)]
struct Cam {
    from: Pos2,
    view: View,
}

impl Cam {
    fn screen(&self, p: Pos2) -> Pos2 {
        self.from + (p.to_vec2() - self.view.at) * self.view.zoom
    }

    fn surface(&self, p: Pos2) -> Pos2 {
        (self.view.at + (p - self.from) / self.view.zoom).to_pos2()
    }
}

/// What is being moved by the pointer.
struct Drag {
    blocks: Vec<Block>,
    start: Option<(Key, Start)>,
    /// A whole stack: it lies where it is all the while.
    stack: Option<Key>,
    /// From the corner of what is moved to the pointer, in the surface's points.
    grab: Vec2,
    /// As everything was, for Escape and for Undo.
    before: Vec<Stack>,
    spot: Option<Spot>,
    /// The stack what starts a flow would go on.
    onto: Option<Key>,
}

/// What a card beside a block changes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Of {
    Start(Field),
    Step(Field),
    Flow,
    /// A block of the person's own, in a flow or open as a stack.
    Mine,
}

struct Card {
    key: Key,
    of: Of,
    editor: Editor,
    was: Flow,
    serial: u64,
    closing: bool,
    /// A step back for Undo was already made for it.
    marked: bool,
    /// It was drawn once.
    shown: bool,
    /// What was pressed in it.
    wants: Option<mine::Wants>,
}

/// A flow on its way to be kept.
struct Sent {
    token: u64,
    at: f64,
}

#[derive(Default)]
pub struct Play {
    /// Whose it is; none: not read yet.
    account: Option<String>,
    doc: Doc,
    /// What of the board this version cannot read, kept as it is.
    strange: Vec<serde_json::Value>,
    /// Where each flow lies, also while it is not there.
    places: HashMap<Own, [f32; 2]>,
    /// Each flow as it is kept, by which what is drawn is told apart from it.
    based: HashMap<Own, Flow>,
    /// Which flow a stack became.
    owns: HashMap<Key, Own>,
    sent: HashMap<Key, Sent>,
    /// Removed here, and brought back here: what the service still says is older.
    leaving: HashMap<Own, f64>,
    back: HashMap<Own, f64>,
    gone: Option<Own>,
    token: u64,

    /// The surface's corner on the screen.
    origin: Pos2,
    view: Option<View>,
    /// The person moved or zoomed it: it is kept, and the playground opens on it. Else it opens at 100 %, on the first flows.
    viewed: bool,
    /// The view goes where it is told by a spring: the glide's number and from where.
    glide: Option<(u64, View)>,
    folded: bool,
    /// The list was used last, not this.
    pub list: bool,
    /// Whether the palette shows what starts a flow; none: as it suits what is there.
    starts: Option<bool>,
    /// A new flow is begun: what starts it is chosen next.
    begun: bool,
    /// The flow to be brought into sight.
    goto: Option<Own>,
    /// Flows that arrived, to be laid down.
    incoming: Vec<Adding>,
    /// Where each stack came from: told to the service with the flow it becomes.
    came: HashMap<Key, Came>,
    /// The share of a friend's that was looked at or that "Not now" was pressed on.
    passed: u64,
    /// This member sees the store: flows can be published there.
    pub(super) store: bool,
    /// The person's own blocks; those sent and not answered yet, and when (none: one that goes); those renamed since they were kept; those
    /// made since the page was opened; the one that is asked about before it goes.
    mine: Vec<Mine>,
    fresh: HashMap<String, (Option<Mine>, f64)>,
    named: Vec<String>,
    made: Vec<String>,
    going: Option<mine::Going>,
    /// Blocks chosen together: from the one chosen to this one, in the same list.
    upto: Option<(Key, Key)>,
    undo: Vec<Vec<Stack>>,
    redo: Vec<Vec<Stack>>,
    sel: Option<Key>,
    /// The block that takes the keyboard once it is drawn.
    focus: Option<Key>,
    drag: Option<Drag>,
    /// Where the next block chosen goes ("+" pressed).
    place: Option<Spot>,
    card: Option<Card>,
    /// The card that closes, drawn until it is back in its block.
    closing: Option<Card>,
    search: String,
    /// The search takes the keyboard once it is drawn.
    find: bool,
    /// Something changed, when; and as it was kept last.
    changed: Option<f64>,
    board: String,
    /// What was let go, and how far from where it lies: it springs there.
    landed: Option<(Key, Vec2, u64)>,
    serial: u64,
    tried: HashMap<Key, u64>,
    /// The blocks laid out, by what they were laid out from.
    laid: HashMap<Key, (u64, Rc<Laid<Piece>>)>,
    /// Counts the changes of what is drawn.
    stamp: u64,
}

pub(super) fn own(kept: Kept) -> Own {
    match kept {
        Kept::Flow(id) => Own::Flow(id),
        Kept::Rule(id) => Own::Rule(id),
        Kept::Alert(id) => Own::Watch(id),
    }
}

impl Play {
    fn number(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    /// Something of what is drawn is about to change: a step for Undo.
    fn mark(&mut self) {
        let before = self.doc.stacks.clone();
        self.marked(before);
    }

    fn marked(&mut self, before: Vec<Stack>) {
        self.undo.push(before);
        if self.undo.len() > UNDOS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// What is drawn has changed.
    fn touch(&mut self, now: f64) {
        self.changed = Some(now);
        self.stamp += 1;
    }

    /// Whether a stack is drawn as its flow is kept. A block of the person's own that was sent and not answered yet is already so in every
    /// flow: the service changes them all, and none waits for its own Update meanwhile.
    fn drawn_as_kept(&self, s: &Stack) -> bool {
        s.of.and_then(|o| self.based.get(&o)).is_some_and(|b| {
            let drawn = s.drawn();
            let on_its_way = || {
                let mut soon = b.clone();
                !self.fresh.is_empty() && orbiters_n4n0_core::flows::mine::agree(&mut soon, &self.mine) && drawn == Drawn::of(&soon)
            };
            drawn == Drawn::of(b) || on_its_way()
        })
    }

    /// Whether a stack is of a flow that is on, and drawn otherwise than it runs.
    fn waits_for_update(&self, s: &Stack) -> bool {
        s.of.and_then(|o| self.based.get(&o)).is_some_and(|b| b.on && b.start != Start::Press) && !self.drawn_as_kept(s) && !self.sent.contains_key(&s.key)
    }

    /// The flow a stack would be; what is missing, when it cannot be one.
    fn flow_of(&self, s: &Stack) -> Result<Flow, &'static str> {
        let base = s.of.and_then(|o| self.based.get(&o)).cloned().unwrap_or_else(|| Flow::new(Start::Press, Vec::new()));
        let flow = s.drawn().onto(&base).ok_or_else(|| tr("Choose what starts it"))?;
        flow.valid().map(|()| flow)
    }

    /// Reads what is kept of `account` when it is another than before. Whether it was read now.
    pub fn meet(&mut self, st: &crate::automations_view::Status, account: &str) -> bool {
        if st.account.as_deref() != Some(account) || self.account.as_deref() == Some(account) {
            return false;
        }
        let (goto, incoming) = (self.goto, std::mem::take(&mut self.incoming));
        *self = Play { account: Some(account.into()), serial: self.serial, goto, incoming, store: self.store, ..Default::default() };
        self.read(st.board.as_deref().unwrap_or_default());
        true
    }

    /// Which view of the flows was used last: the page opens on it.
    pub(super) fn used(&mut self, cx: &Cx, list: bool) {
        if self.list != list {
            self.list = list;
            self.keep_board(cx);
        }
    }

    /// Another tab is shown: what waits to be kept is kept now.
    pub(super) fn left(&mut self, cx: &Cx) {
        (self.card, self.closing, self.place, self.begun) = (None, None, None, false);
        if let Some(d) = self.drag.take() {
            self.doc.stacks = d.before;
            self.stamp += 1;
        }
        if let Some(changed) = self.changed.take().filter(|_| self.account.is_some()) {
            self.keep(cx, changed);
        }
    }

    /// A flow is brought into sight as the playground is shown.
    pub(super) fn look_at(&mut self, kept: Kept) {
        self.goto = Some(own(kept));
    }

    /// Flows that arrived: laid down as the playground is shown, off.
    pub fn take_in(&mut self, flows: Vec<Adding>) {
        self.incoming.extend(flows);
    }

    /// The documents, with their versions, of what lies here and is in no flow yet.
    pub(super) fn lying(&self) -> Vec<(String, u64)> {
        let loose = self.doc.stacks.iter().filter(|s| s.of.is_none()).filter_map(|s| self.came.get(&s.key));
        loose.chain(self.incoming.iter().filter_map(|a| a.came.as_deref())).map(|c| (c.document.clone(), c.release)).collect()
    }

    /// Those of `list` that are drawn here otherwise than they are kept.
    pub(super) fn drafts(&self, list: &[Row]) -> Vec<Own> {
        let kept = |o: Own| list.iter().find(|r| own(r.kept) == o);
        self.doc.stacks.iter().filter_map(|s| s.of.filter(|o| kept(*o).is_some_and(|r| s.drawn() != Drawn::of(&r.flow)))).collect()
    }

    /// What a friend shared as `grant` is not said over the playground again.
    pub(super) fn pass(&mut self, cx: &Cx, grant: u64) {
        self.passed = grant;
        self.keep_board(cx);
    }

    /// A stack is the flow `own` from now on; the service hears where it came from.
    fn becomes(&mut self, cx: &Cx, key: Key, own: Own) {
        if self.owns.insert(key, own) == Some(own) {
            return;
        }
        if let Some(came) = self.came.get(&key) {
            cx.ctl.automations(Command::Came { came: Came { own, ..came.clone() } });
        }
    }

    /// What arrived, side by side where nothing lies, the first in sight.
    fn lay_in(&mut self, ui: &Ui, sight: Rect, now: f64) {
        self.close();
        self.mark();
        let near = self.view.map_or(Pos2::ZERO, |v| (v.at + (sight.min - self.origin) / v.zoom).to_pos2() + vec2(28.0, 28.0 + layout::TOP));
        let mut first = None;
        for Adding { flow, came, .. } in std::mem::take(&mut self.incoming) {
            let key = self.doc.add(None, [near.x, near.y], Drawn::of(&flow));
            if let Some(came) = came {
                self.came.insert(key, *came);
            }
            let size = self.laid(ui, key, None).size;
            let others = self.others(ui, Some(key));
            let at = layout::beside(near, size, &others);
            if let Some(s) = self.doc.stack_mut(key) {
                s.at = [at.x, at.y];
            }
            first = first.or(Some(self.doc.stack(key).map_or(key, Stack::head)));
        }
        (self.sel, self.focus, self.place, self.begun) = (first, first, None, false);
        self.touch(now);
        // (Never smaller than it is for that.)
        let zoom = self.view.map_or(1.0, |v| v.zoom);
        if let Some(view) = self.fitting(ui, sight.shrink(8.0), ZOOMS[0]).filter(|v| v.zoom >= zoom) {
            self.glide_to(view, ui.ctx());
        } else if let Some(first) = first {
            self.reveal(ui, first, sight);
        }
    }

    /// The block `n` of the stack `stack` on the page; 0 of one that something starts is that (automated runs).
    pub fn block_id(&self, stack: usize, n: usize) -> Option<egui::Id> {
        let s = self.doc.stacks.get(stack)?;
        let keys: Vec<Key> = s.start.iter().map(|s| s.0).chain(s.blocks.iter().map(|b| b.key)).collect();
        keys.get(n).map(|key| egui::Id::unique(("play-block", *key)))
    }

    /// "New flow": the palette asks what starts it.
    pub(super) fn begin(&mut self) {
        self.close();
        (self.sel, self.place, self.begun, self.find, self.starts) = (None, None, true, true, Some(true));
        self.search.clear();
    }

    /// Follows what the service keeps, and is told: flows made, changed and removed elsewhere, and the answers to what was sent.
    fn follow(&mut self, ui: &Ui, cx: &Cx, list: &[Row], sight: Vec2) {
        let st = &cx.snap.automations;
        let now = anim::time(ui.ctx());
        self.sent.retain(|_, s| now - s.at < ANSWERS);
        self.leaving.retain(|_, t| now - *t < ANSWERS);
        self.back.retain(|_, t| now - *t < ANSWERS);
        self.follow_mine(&st.mine, now);
        let mut told = false;
        if let Some(saved) = &st.saved {
            if let Some(key) = self.sent.iter().find(|(_, s)| s.token == saved.token).map(|(k, _)| *k) {
                let own = Own::Flow(saved.id);
                self.sent.remove(&key);
                self.becomes(cx, key, own);
                // (The flow is in the list it came with.)
                if let Some(s) = self.doc.stack_mut(key) {
                    told = s.of != Some(own);
                    s.of = Some(own);
                }
                self.stamp += 1;
            }
        }
        let mut placeless = Vec::new();
        for row in list {
            let own = own(row.kept);
            if self.leaving.contains_key(&own) {
                continue;
            }
            let was = self.based.get(&own);
            let mine = self.doc.stacks.iter().find(|s| s.of == Some(own));
            if mine.is_some() && was == Some(&row.flow) {
                continue;
            }
            let drawn = Drawn::of(&row.flow);
            match mine {
                Some(s) => {
                    // What is drawn and not kept yet stays; else it follows.
                    let follows = was.is_some_and(|w| s.drawn() == Drawn::of(w)) && s.drawn() != drawn;
                    let key = s.key;
                    if follows {
                        self.doc.redraw(key, drawn);
                        self.stamp += 1;
                    }
                }
                None => {
                    // What was sent; or what the board still held as in no flow yet, the program closed before it was told which one it is.
                    let new = !self.places.contains_key(&own);
                    let sent = self.doc.stacks.iter().find(|s| s.of.is_none() && (new || self.sent.contains_key(&s.key)) && s.drawn() == drawn).map(|s| s.key);
                    match sent {
                        Some(key) => {
                            self.sent.remove(&key);
                            self.becomes(cx, key, own);
                            if let Some(s) = self.doc.stack_mut(key) {
                                s.of = Some(own);
                            }
                            told = true;
                        }
                        None => {
                            let place = self.places.get(&own).copied();
                            let at = place.unwrap_or_else(|| {
                                let others = self.others(ui, None);
                                let p = layout::free(&others, layout::beside_each_other(sight.x).min(4));
                                [p.x, p.y]
                            });
                            let key = self.doc.add(Some(own), at, drawn);
                            if place.is_none() {
                                placeless.push(key);
                            }
                            self.owns.insert(key, own);
                        }
                    }
                    self.stamp += 1;
                }
            }
            self.based.insert(own, row.flow.clone());
        }
        // The first time: all of them together, as large as they fit.
        if placeless.len() > 1 && placeless.len() == self.doc.stacks.len() {
            let sizes: Vec<Vec2> = placeless.iter().map(|k| self.laid(ui, *k, None).size).collect();
            for (key, at) in placeless.iter().zip(layout::arrange(&sizes, sight)) {
                if let Some(s) = self.doc.stack_mut(*key) {
                    s.at = [at.x, at.y];
                }
            }
            self.stamp += 1;
        }
        // Gone elsewhere; one that is being replaced by what was sent stays until that comes.
        let there: Vec<Own> = list.iter().map(|r| own(r.kept)).collect();
        for s in &mut self.doc.stacks {
            if s.of.is_some_and(|o| !there.contains(&o) && !self.back.contains_key(&o)) && self.sent.contains_key(&s.key) {
                s.of = None;
            }
        }
        let before = self.doc.stacks.len();
        let back = &self.back;
        self.doc.stacks.retain(|s| s.of.is_none_or(|o| there.contains(&o) || back.contains_key(&o)));
        if self.doc.stacks.len() != before {
            self.stamp += 1;
        }
        // The board says at once which flow a stack became: read again without that, it would lie there a second time.
        if told && self.drag.is_none() {
            self.keep_board(cx);
        }
        if let Some(until) = self.sent.values().map(|s| s.at + ANSWERS).min_by(f64::total_cmp) {
            crate::pages::frame_in(ui.ctx(), until - now);
        }
    }

    /// The corner and the size of every stack, but `not`.
    fn others(&mut self, ui: &Ui, not: Option<Key>) -> Vec<(Pos2, Vec2)> {
        let keys: Vec<(Key, [f32; 2])> = self.doc.stacks.iter().filter(|s| Some(s.key) != not).map(|s| (s.key, s.at)).collect();
        keys.into_iter().map(|(k, at)| (pos2(at[0], at[1]), self.laid(ui, k, None).size)).collect()
    }

    /// A stack laid out, with room for `hole`.
    fn laid(&mut self, ui: &Ui, key: Key, hole: Option<(Spot, f32)>) -> Rc<Laid<Piece>> {
        // (Its words were measured in the font of then.)
        let measured = self.stamp << 20 | u64::from(orbiters_ui::faces::generation());
        if let Some((stamp, laid)) = self.laid.get(&key).filter(|_| hole.is_none()) {
            if *stamp == measured {
                return laid.clone();
            }
        }
        let Some(stack) = self.doc.stack(key) else { return Rc::new(surface::empty()) };
        let laid = Rc::new(layout::lay(stack, hole, &mut |of, w| surface::line(ui, &of, w)));
        if hole.is_none() {
            self.laid.insert(key, (measured, laid.clone()));
            if self.laid.len() > 2 * self.doc.stacks.len() + 8 {
                let (now, stacks) = (measured, &self.doc.stacks);
                self.laid.retain(|k, (s, _)| *s == now && stacks.iter().any(|t| t.key == *k));
            }
        }
        laid
    }

    /// Keeps what is drawn once nothing changed for a moment: the board, and the flows that are off.
    fn settle(&mut self, ctx: &egui::Context, cx: &Cx) {
        let Some(changed) = self.changed.filter(|_| self.drag.is_none() && self.account.is_some()) else { return };
        let now = anim::time(ctx);
        if now < changed + SETTLES && anim::is_live(ctx) {
            crate::pages::frame_in(ctx, changed + SETTLES - now);
            return;
        }
        self.changed = None;
        self.keep(cx, now);
    }

    fn keep(&mut self, cx: &Cx, now: f64) {
        let held = |own: Own| matches!(own, Own::Flow(id) if cx.snap.automations.moves.iter().any(|m| m.ours.contains(&id) && m.stage != orbiters_n4n0_core::flows::moves::Stage::Done));
        let keep: Vec<(Key, bool)> = self
            .doc
            .stacks
            .iter()
            .filter_map(|s| match s.of {
                Some(own) => {
                    let base = self.based.get(&own)?;
                    let by_itself = !base.on || base.start == Start::Press;
                    (by_itself && !held(own) && !self.drawn_as_kept(s)).then_some((s.key, base.on))
                }
                None => Some((s.key, matches!(s.start, Some((_, Start::Press))))),
            })
            .collect();
        for (key, on) in keep {
            self.save(cx, key, on, now);
        }
        self.keep_mine(cx, now);
        self.keep_board(cx);
    }

    fn keep_board(&mut self, cx: &Cx) {
        if self.account.is_none() {
            return;
        }
        for s in &self.doc.stacks {
            if let Some(own) = s.of {
                self.places.insert(own, s.at);
            }
        }
        let board = self.written();
        if board != self.board {
            self.board.clone_from(&board);
            cx.ctl.automations(Command::Board { board });
        }
    }

    /// Sends a stack to be kept, on or off, when it is whole. A rule or an alert stays one while it still is.
    fn save(&mut self, cx: &Cx, key: Key, on: bool, now: f64) {
        let Some(s) = self.doc.stack(key) else { return };
        let Ok(mut flow) = self.flow_of(s) else { return };
        flow.on = on;
        flow.until = flow.until.filter(|u| !on || *u > (crate::controller::unix_ms() / 1000) as i64);
        let of = s.of;
        self.token = crate::controller::unix_ms().max(self.token + 1);
        let token = self.token;
        self.sent.insert(key, Sent { token, at: now });
        let old = match of {
            Some(Own::Rule(id)) => match flow.to_rule() {
                Some(rule) => return cx.ctl.automations(Command::Save { rule }),
                None => Some(Old::Rule(id)),
            },
            Some(Own::Watch(id)) => match flow.to_watch().filter(|_| on) {
                Some((friend, when, contains, every)) => {
                    // The edited alert goes first: the new one may take its number.
                    cx.ctl.friend_watch(friend_watch::Command::Remove { id });
                    return cx.ctl.friend_watch(friend_watch::Command::Watch { friend, when, contains, every });
                }
                None => Some(Old::Watch(id)),
            },
            _ => None,
        };
        if old.is_some() || of.is_none() {
            flow.id = 0;
        }
        cx.ctl.automations(Command::SaveFlow { flow: Box::new(flow), instead_of: old, token });
    }

    /// The switch over a stack.
    fn turn(&mut self, cx: &Cx, key: Key, on: bool, now: f64) {
        let Some(s) = self.doc.stack(key) else { return };
        match s.of {
            // One that is drawn as it is kept is only switched; so is one that goes off, and what is drawn is kept then.
            Some(own) if self.drawn_as_kept(s) || !on => {
                match own {
                    Own::Flow(id) => cx.ctl.automations(Command::FlowOn { id, on }),
                    Own::Rule(id) => match cx.snap.automations.rules.iter().find(|r| r.id == id) {
                        Some(r) if on && r.ended((crate::controller::unix_ms() / 1000) as i64) => cx.ctl.automations(Command::Save { rule: orbiters_n4n0_core::automations::Rule { until: None, paused: false, ..r.clone() } }),
                        _ => cx.ctl.automations(Command::Pause { id, paused: !on }),
                    },
                    Own::Watch(id) => cx.ctl.friend_watch(friend_watch::Command::Switch { id, on }),
                }
                self.changed = Some(now);
            }
            _ => self.save(cx, key, on, now),
        }
    }

    /// A stack as its flow is kept, again.
    fn as_kept(&mut self, key: Key, now: f64) {
        let Some(base) = self.doc.stack(key).and_then(|s| s.of).and_then(|o| self.based.get(&o)) else { return };
        let drawn = Drawn::of(base);
        self.mark();
        self.doc.redraw(key, drawn);
        self.close();
        self.touch(now);
    }

    /// Takes a stack away, with the flow it is. Undo brings both back.
    fn remove_stack(&mut self, cx: &Cx, key: Key, now: f64) {
        self.mark();
        self.doc.stacks.retain(|s| {
            if s.key == key {
                if let Some(own) = s.of {
                    self.places.insert(own, s.at);
                    self.leaving.insert(own, now);
                    self.gone = Some(own);
                    forget(cx, own);
                }
            }
            s.key != key
        });
        self.close();
        self.sel = None;
        self.touch(now);
    }

    /// Removes what is chosen: a block with what it holds, or with what starts it the whole flow.
    fn remove(&mut self, cx: &Cx, key: Key, now: f64) {
        let Some(s) = self.doc.stack_of(key) else { return };
        if s.key == key || s.head() == key && s.start.is_some() {
            let key = s.key;
            return self.remove_stack(cx, key, now);
        }
        let together = self.chosen_together().filter(|_| self.is_among(key));
        let spot = together.map(|t| t.0).or(self.doc.spot_of(key));
        self.mark();
        match together {
            Some((from, n)) => {
                self.doc.take_some(from, n);
                self.doc.tidy();
            }
            None => drop(self.doc.take(key, false)),
        }
        self.upto = None;
        // The keyboard goes on from the block that took its place.
        let next = spot.and_then(|s| self.doc.list(s.holder, s.other).and_then(|l| l.get(s.at).or(l.last())).map(|b| b.key).or(self.doc.stack_of(s.holder).map(|t| if t.key == s.holder { t.head() } else { s.holder })));
        (self.sel, self.focus) = (next, next);
        self.close();
        self.touch(now);
    }

    fn duplicate(&mut self, ui: &Ui, key: Key, now: f64) {
        let Some(s) = self.doc.stack_of(key).cloned() else { return };
        self.mark();
        if s.key == key || s.start.as_ref().is_some_and(|b| b.0 == key) {
            let size = self.laid(ui, s.key, None).size;
            let others = self.others(ui, None);
            let at = layout::beside(pos2(s.at[0] + W + 44.0, s.at[1]), size, &others);
            let copy = self.doc.add(None, [at.x, at.y], s.drawn());
            self.sel = self.doc.stack(copy).map(Stack::head);
        } else if let (Some(copy), Some(spot)) = (self.doc.copied(key), self.doc.spot_of(key)) {
            self.sel = Some(copy.key);
            self.doc.put(Spot { at: spot.at + 1, ..spot }, vec![copy]);
        }
        self.focus = self.sel;
        self.touch(now);
    }

    /// What follows `key`, and it, become a stack of their own beside.
    fn split(&mut self, ui: &Ui, key: Key, now: f64) {
        let Some(s) = self.doc.stack_of(key) else { return };
        let at = pos2(s.at[0] + W + 44.0, s.at[1] + 60.0);
        self.mark();
        let blocks = self.doc.take(key, true);
        let others = self.others(ui, None);
        let at = layout::beside(at, vec2(W, 200.0), &others);
        self.lay_down(blocks, None, at);
        self.touch(now);
    }

    /// Blocks on the bare surface: a stack of their own.
    fn lay_down(&mut self, blocks: Vec<Block>, start: Option<(Key, Start)>, at: Pos2) -> Key {
        let key = self.doc.key();
        self.doc.stacks.push(Stack { key, at: [at.x, at.y], start, blocks, of: None, mine: None, name: String::new(), once: false, until: None, rest: 0 });
        key
    }

    /// A press on a block of the palette: after what is chosen, where "+" was pressed, or on its own.
    fn choose(&mut self, ui: &Ui, thing: Thing, cam: &Cam, area: Rect, now: f64) {
        self.mark();
        let place = self.place.take();
        let fresh = std::mem::take(&mut self.begun);
        // Once it is known what starts it, what it does comes next.
        self.starts = Some(false);
        let key = match thing {
            Thing::Start(start) => {
                let loose = self.sel.and_then(|k| self.doc.stack_of(k)).filter(|s| s.start.is_none() && s.mine.is_none()).map(|s| s.key);
                let (key, field) = (self.doc.key(), start_asks(&start));
                match loose {
                    Some(stack) => {
                        if let Some(s) = self.doc.stack_mut(stack) {
                            s.start = Some((key, start));
                        }
                    }
                    None => {
                        let at = self.room(ui, cam, area);
                        self.lay_down(Vec::new(), Some((key, start)), at);
                    }
                }
                if let Some(field) = field {
                    self.open(key, Of::Start(field), false);
                }
                key
            }
            Thing::Step(step) => {
                let asks = step_asks(&step);
                let block = self.doc.made(step);
                let key = block.key;
                let only = match self.doc.stacks.as_slice() {
                    [one] if !fresh => Some(one.key),
                    _ => None,
                };
                let spot = place.or_else(|| self.sel.or(only).and_then(|k| self.doc.after(k))).filter(|s| !self.holds_itself(s.holder, std::slice::from_ref(&block)));
                match spot {
                    Some(spot) if self.doc.list(spot.holder, spot.other).is_some() => drop(self.doc.put(spot, vec![block])),
                    _ => {
                        let at = self.room(ui, cam, area);
                        self.lay_down(vec![block], None, at);
                    }
                }
                if let Some(field) = asks {
                    self.open(key, Of::Step(field), false);
                }
                key
            }
        };
        self.sel = Some(key);
        self.touch(now);
        self.reveal(ui, key, area);
    }

    /// A free place in sight.
    fn room(&mut self, ui: &Ui, cam: &Cam, area: Rect) -> Pos2 {
        let others = self.others(ui, None);
        layout::beside(cam.surface(area.min + vec2(28.0, 28.0 + layout::TOP * cam.view.zoom)), vec2(W, 260.0), &others)
    }

    /// Opens a card on a block.
    fn open(&mut self, key: Key, of: Of, by_key: bool) {
        let Some(s) = self.doc.stack_of(key) else { return };
        let start = s.start.as_ref().map_or(Start::Press, |s| s.1.clone());
        let head = s.head();
        let id = match s.of { Some(Own::Flow(id)) => id, _ => 0 };
        let flow = match of {
            Of::Flow => {
                let base = s.of.and_then(|o| self.based.get(&o)).cloned().unwrap_or_else(|| Flow::new(Start::Press, Vec::new()));
                match s.drawn().onto(&base) { Some(flow) => flow, None => return }
            }
            Of::Mine => match self.mine_at(key) { Some(step) => Flow { id, ..Flow::new(start, vec![step]) }, None => return },
            Of::Step(_) if matches!(self.doc.block(key), Some(Block { step: Step::Group { .. }, .. })) => return self.open(key, Of::Mine, by_key),
            Of::Start(_) => Flow { id, ..Flow::new(start, Vec::new()) },
            Of::Step(_) => match self.doc.block(key) { Some(b) => Flow { id, ..Flow::new(start, vec![b.step.clone()]) }, None => return },
        };
        self.close();
        let serial = self.number();
        self.card = Some(Card { key, of, was: flow.clone(), editor: Editor::card(serial, flow, by_key), serial, closing: false, marked: false, shown: false, wants: None });
        self.sel = Some(if of == Of::Flow { head } else { key });
        self.place = None;
    }

    fn close(&mut self) {
        if let Some(card) = self.card.take() {
            self.closing = Some(Card { closing: true, ..card });
        }
    }

    /// What a card changed goes where it belongs.
    fn write_back(&mut self, now: f64) {
        let Some(card) = self.card.as_mut() else { return };
        if card.editor.flow == card.was {
            return;
        }
        if card.of == Of::Mine {
            // (Its name alone is changed there.)
            let step = card.editor.flow.steps.first().cloned();
            card.was.clone_from(&card.editor.flow);
            if let Some(Step::Group { id, name, .. }) = step {
                self.call_mine(&id, &name, now);
                self.touch(now);
            }
            return;
        }
        // What is chosen for something left open is chosen wherever that stands in the flow.
        let found = document::chosen(&card.was, &mut card.editor.flow);
        document::fill_in(&mut card.editor.flow, &found);
        let flow = card.editor.flow.clone();
        card.was.clone_from(&flow);
        let (key, of, marked) = (card.key, card.of, std::mem::replace(&mut card.marked, true));
        if !marked {
            self.mark();
        }
        match of {
            Of::Start(_) => {
                if let Some(s) = self.doc.stacks.iter_mut().find_map(|s| s.start.as_mut().filter(|s| s.0 == key)) {
                    s.1 = flow.start;
                }
            }
            Of::Step(_) => {
                if let (Some(b), Some(step)) = (self.doc.block_mut(key), flow.steps.into_iter().next()) {
                    b.step = step;
                }
            }
            Of::Flow => {
                if let Some(s) = self.doc.stack_mut(key) {
                    (s.name, s.once, s.until, s.rest) = (flow.name, flow.once, flow.until, flow.rest);
                }
            }
            Of::Mine => {}
        }
        if let Some((stack, mut drawn)) = self.doc.stack_of(key).filter(|_| !found.is_empty()).map(|s| (s.key, s.drawn())) {
            let mut all = Flow::new(drawn.start.clone().unwrap_or(Start::Press), std::mem::take(&mut drawn.steps));
            document::fill_in(&mut all, &found);
            (drawn.start, drawn.steps) = (drawn.start.map(|_| all.start), all.steps);
            self.doc.redraw(stack, drawn);
        }
        self.touch(now);
    }

    /// Undo, or what was undone again.
    fn step_back(&mut self, cx: &Cx, again: bool, now: f64) {
        let from = if again { &mut self.redo } else { &mut self.undo };
        let Some(mut stacks) = from.pop() else { return };
        for s in &mut stacks {
            // What it became since.
            s.of = self.owns.get(&s.key).copied().or(s.of);
        }
        let here = std::mem::take(&mut self.doc.stacks);
        for s in &here {
            let Some(own) = s.of.filter(|o| !stacks.iter().any(|t| t.of == Some(*o))) else { continue };
            self.places.insert(own, s.at);
            self.leaving.insert(own, now);
            self.gone = Some(own);
            forget(cx, own);
        }
        for s in &mut stacks {
            let Some(own) = s.of.filter(|o| !here.iter().any(|t| t.of == Some(*o))) else { continue };
            self.leaving.remove(&own);
            if self.gone == Some(own) {
                self.gone = None;
                self.back.insert(own, now);
                match own {
                    Own::Flow(id) => cx.ctl.automations(Command::BackFlow { id }),
                    Own::Rule(id) => cx.ctl.automations(Command::Back { id }),
                    Own::Watch(id) => cx.ctl.friend_watch(friend_watch::Command::Back { id }),
                }
            } else {
                // Only the last one removed is still there to be brought back: this one is made anew, off.
                self.owns.remove(&s.key);
                s.of = None;
            }
        }
        self.doc.stacks = stacks;
        if again { self.undo.push(here) } else { self.redo.push(here) }
        self.close();
        self.place = None;
        self.sel = self.sel.filter(|k| self.doc.stack_of(*k).is_some());
        self.tie(cx, now);
        self.touch(now);
    }

    /// The view that shows everything (or `only`) in `area`.
    fn fitting(&mut self, ui: &Ui, area: Rect, least: f32) -> Option<View> {
        let mut all: Option<Rect> = None;
        for (at, size) in self.others(ui, None) {
            let r = Rect::from_min_max(at - vec2(0.0, layout::TOP), at + size);
            all = Some(all.map_or(r, |a| a.union(r)));
        }
        let all = all?;
        let zoom = (area.width() / all.width()).min(area.height() / all.height()).clamp(least, 1.0);
        // (The view is reckoned from the surface's corner, whatever lies over its edges.)
        Some(View { at: all.min.to_vec2() - (area.min - self.origin) / zoom, zoom })
    }

    /// The view the playground opens on: at 100 %, everything where that fits, else from the first flow on.
    fn opening(&mut self, ui: &Ui, area: Rect) -> View {
        let all: Vec<Rect> = self.others(ui, None).into_iter().map(|(at, size)| Rect::from_min_max(at - vec2(0.0, layout::TOP), at + size)).collect();
        let whole = all.iter().copied().reduce(Rect::union).filter(|r| r.width() <= area.width() && r.height() <= area.height());
        let first = all.into_iter().min_by(|a, b| (a.min.x + a.min.y).total_cmp(&(b.min.x + b.min.y)));
        let corner = whole.or(first).map_or(vec2(-16.0, -16.0), |r| r.min.to_vec2());
        View { at: corner - (area.min - self.origin), zoom: 1.0 }
    }

    /// Goes to `view` by a spring.
    fn glide_to(&mut self, view: View, ctx: &egui::Context) {
        let from = self.seen(ctx);
        let n = self.number();
        self.glide = from.filter(|f| *f != view).map(|f| (n, f));
        self.view = Some(view);
        self.changed = self.changed.or(Some(anim::time(ctx)));
    }

    /// The view as it is this frame, between two while it glides.
    fn seen(&mut self, ctx: &egui::Context) -> Option<View> {
        let view = self.view?;
        let Some((n, from)) = self.glide else { return Some(view) };
        let k = anim::spring_from(ctx, Id::unique(("play-glide", n)), [0.0], [1.0], Spring::EXPAND)[0];
        if (k - 1.0).abs() < 0.002 {
            self.glide = None;
            return Some(view);
        }
        let zoom = (from.zoom.ln() + (view.zoom.ln() - from.zoom.ln()) * k).exp();
        // The corner goes with the zoom, so that what is in sight does not swing.
        let t = if (view.zoom - from.zoom).abs() < 1e-4 { k } else { (1.0 / zoom - 1.0 / from.zoom) / (1.0 / view.zoom - 1.0 / from.zoom) };
        Some(View { at: from.at + (view.at - from.at) * t, zoom })
    }

    /// Brings a block into sight.
    fn reveal(&mut self, ui: &Ui, key: Key, area: Rect) {
        let Some((stack, at)) = self.doc.stack_of(key).map(|s| (s.key, s.at)) else { return };
        let laid = self.laid(ui, stack, None);
        let Some(line) = laid.of(key) else { return };
        let Some(view) = self.view else { return };
        let head = Rect::from_min_size(line.rect.min, vec2(line.rect.width(), line.head)).translate(vec2(at[0], at[1]));
        let head = if line.what == What::Start { Rect::from_min_max(head.min - vec2(0.0, layout::TOP), head.max) } else { head };
        let on = Rect::from_min_max(self.origin + (head.min.to_vec2() - view.at) * view.zoom, self.origin + (head.max.to_vec2() - view.at) * view.zoom);
        let area = area.shrink(12.0);
        let off = |lo: f32, hi: f32, from: f32, to: f32| if lo < from { lo - from } else if hi > to { (hi - to).min(lo - from) } else { 0.0 };
        let by = vec2(off(on.left(), on.right(), area.left(), area.right()), off(on.top(), on.bottom(), area.top(), area.bottom()));
        if by.length() > 1.0 {
            self.glide_to(View { at: view.at + by / view.zoom, ..view }, ui.ctx());
        }
    }
}

/// Away with a flow, a rule or an alert, as the list's Delete does it.
fn forget(cx: &Cx, own: Own) {
    match own {
        Own::Flow(id) => cx.ctl.automations(Command::RemoveFlow { id }),
        Own::Rule(id) => cx.ctl.automations(Command::Remove { id }),
        Own::Watch(id) => cx.ctl.friend_watch(friend_watch::Command::Remove { id }),
    }
}

/// What a flow does now, when it does something.
fn running<'a>(cx: &'a Cx, own: Option<Own>) -> Option<&'a Running> {
    let Some(Own::Flow(id)) = own else { return None };
    cx.snap.automations.running.iter().find(|r| r.flow == id)
}

#[cfg(test)]
#[path = "play/tests.rs"]
mod tests;
