//! N4N0's chat at the top of the window (REQUEST21 3, Enzo: "The N4N0 chat input will be moved at the top center of
//! the tool window … visible whatever the page we are in. When Typing something, it will then transform in a fluid
//! motion … into a chat layout so the discussion can continue").
//!
//! A bar in the middle of the title strip ([`layout`]) takes what is typed to N4N0, on every page. Typing in it (or
//! returning to a conversation, or Ctrl+J / ⌘J with one under way) grows that same shape, in one spring ([`morph`]),
//! into the chat: anchored where the bar is, centred, over the page, which blurs and darkens behind it as it grows
//! ([`orbiters_ui::backdrop`]), more next to the chat than far from it. The text field rides from the bar down to the
//! chat's composer as it grows. Esc, a press beside the chat or its close button shrink it back into the bar the same
//! way (from wherever it is: a reversal half-way is one motion); the conversation stays, and the bar says there is one.
//!
//! The conversation is N4N0's own (the runtime's lines, its questions waiting for a yes, its action log: the same as the
//! Ask page beside VRChat's menu shows), sent with [`N4n0Command::Ask`], answered with [`N4n0Command::AskAnswer`]. Each
//! is stamped as it is captured with what the person was shown then, the last frame drawn ([`Shown`]): the member signed
//! in, and the question whose card was in view. The service takes it for that member and that question only. What
//! is being typed is kept here, across pages. While the bar or the chat has the keyboard, the page under it gets no keys
//! ([`ChatBar::before_page`]), and while the chat is open no presses or wheel either: one scroll region, the chat's.

mod cards;
pub mod layout;
pub mod morph;
pub(crate) mod panel;
#[cfg(test)]
mod tests;

use crate::backend::Ctl;
pub use cards::Handoff;
use crate::ipc::N4n0Command;
use crate::state::{AccountState, N4n0Who, Snapshot};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Event, Id, Key, KeyboardShortcut, LayerId, Modifiers, Order, Rect, Sense, Ui};
use layout::{Bar, Strip};
use morph::Morph;
use orbiters_i18n::tr;
use orbiters_n4n0::status::SignedAs;
use orbiters_n4n0::{Stamp, Surface};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{anim, glass, icons, looks, widgets};

/// Ctrl+J (⌘J on a Mac): to the bar from anywhere in the window. Nothing else of the window uses it (Ctrl+K is the
/// Settings page's search, REQUEST21 2).
pub const SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::J);

/// The text field's id: one field, in the bar or in the chat's composer.
pub fn field_id() -> Id {
    Id::unique("orbiters-chat-field")
}

/// The page's blur behind the chat (its GPU objects).
fn behind_id() -> Id {
    Id::unique("orbiters-chat-behind")
}

/// The layer behind the chat that blurs the page and takes the presses beside the chat.
fn backdrop_layer() -> LayerId {
    LayerId::new(Order::Middle, Id::unique("orbiters-chat-backdrop"))
}

/// How far the shape has grown when it is all glass.
const GLASS_AT: f32 = 0.08;

/// How much of the composer's own colour lies on a chat of glass.
const WELL_ON_GLASS: f32 = 0.6;

/// The page behind the open chat: blurred (gaussian sigma, points) next to the chat, 40 % of that far from it, and
/// darker.
fn behind() -> orbiters_ui::backdrop::Look {
    orbiters_ui::backdrop::Look {
        strength: 0.0,
        blur: 16.0,
        dim: 0.30,
        focus: Rect::NOTHING,
        radius: layout::PANEL_RADIUS,
        reach: 420.0,
        far: 0.4,
        base: orbiters_ui::see_through::base(),
    }
}

/// Whether N4N0 can answer here, and if not, why (what the bar and the chat say, quietly, and where they lead).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Ready,
    /// Not signed in to Orbiters (or its sign-in expired): Sign in.
    SignedOut,
    /// Signed in, but Orbiters has not said who yet: nobody's conversation, for a moment.
    SigningIn,
    /// The assistant (or N4N0 altogether) is off: Turn on.
    Off,
}

pub fn gate(snap: &Snapshot) -> Gate {
    if !snap.settings.n4n0.enabled || !snap.settings.n4n0.assistant {
        return Gate::Off;
    }
    match snap.account.state {
        AccountState::SignedIn { .. } | AccountState::Offline { .. } | AccountState::Checking { .. } if snap.n4n0.signed_as == SignedAs::Unknown => Gate::SigningIn,
        AccountState::SignedIn { .. } | AccountState::Offline { .. } | AccountState::Checking { .. } => Gate::Ready,
        _ => Gate::SignedOut,
    }
}

/// A conversation is under way: something was said, or N4N0 waits for a yes.
pub fn has_conversation(snap: &Snapshot) -> bool {
    !snap.n4n0.lines.is_empty() || !snap.n4n0.confirmations.is_empty() || snap.n4n0.thinking || snap.n4n0.listening
}

/// What is said while who is signed in is not known.
fn signing_in(snap: &Snapshot) -> &'static str {
    if snap.account.unreadable { snap.account.connecting() } else { tr("Signing in…") }
}

/// N4N0's latest whole answer (when it was said, and its words' hash): one that came while the chat was closed lights the
/// bar. Its identity, not a count: the conversation keeps its last lines only, so a full one does not grow (verify-r21
/// minor 5).
fn latest_answer(snap: &Snapshot) -> Option<(u64, u64)> {
    use std::hash::{Hash, Hasher};
    snap.n4n0.lines.iter().rev().find(|l| l.who == N4n0Who::N4n0 && !l.streaming).map(|l| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        l.text.hash(&mut h);
        (l.at_ms, h.finish())
    })
}

/// Whether an answer came that the chat has not shown.
fn unread(bar: &ChatBar, snap: &Snapshot) -> bool {
    !bar.morph.is_open() && latest_answer(snap).is_some_and(|latest| bar.seen != Some(latest))
}

/// What the last frame drawn showed: what the person could answer to as they pressed what this frame handles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Shown {
    /// The Orbiters identity's epoch the chat showed (0: none yet, which the service lets nothing in for).
    epoch: u64,
    /// The question whose card was in view in the open chat.
    question: Option<u64>,
    /// The conversation it showed (`N4n0Status::conversation`).
    conversation: u64,
}

fn dock_id() -> Id {
    Id::unique("orbiters-chat-dock-at")
}

fn dock_progress_id() -> Id {
    Id::unique("orbiters-chat-dock-progress")
}

fn handover_id() -> Id {
    Id::unique("orbiters-chat-handover")
}

fn draft_taken_id() -> Id {
    Id::unique("orbiters-chat-draft-taken")
}

fn row_drawn_id() -> Id {
    Id::unique("orbiters-chat-row-drawn")
}

/// Social's N4N0 row as it rests: where, its fill, whether it is the conversation shown (its accent mark).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockRow {
    pub rect: Rect,
    pub fill: egui::Color32,
    pub lit: bool,
}

fn dock_drawn_id() -> Id {
    Id::unique("orbiters-chat-dock-drawn")
}

fn bar_drawn_id() -> Id {
    Id::unique("orbiters-chat-bar-drawn")
}

/// How many N4N0s showed this frame: the bar in the top bar, the bar travelling, Social's row (tests: always exactly one).
#[cfg(test)]
pub fn n4n0_shown(ctx: &egui::Context) -> u32 {
    // (Read after the frame: egui has counted its pass by then, so the last pass drawn is the latest mark.)
    let marks = [row_drawn_id(), dock_drawn_id(), bar_drawn_id()].map(|id| ctx.data(|d| d.get_temp::<u64>(id)));
    let last = marks.iter().flatten().max().copied();
    marks.iter().filter(|m| m.is_some() && **m == last).count() as u32
}

/// Social drew its N4N0 row this frame (the bar is there): the bar's travelling shape is not drawn with it, so there is
/// never a frame with two N4N0s, nor one with none (Social draws before the bar).
pub fn row_drawn(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(row_drawn_id(), pass));
}

/// Social's N4N0 row is at `row` this frame (owner, 2026-12-03: "when switching to it, I would like the N4N0 text field from
/// the top bar to morph into becoming the N4N0 user selection button here. Then when switching out of the Socials tab, it
/// morphs back"). The bar travels there and becomes it; while it is on its way, Social leaves the row empty ([`docked`]).
/// `row` is where the row rests (the page's slide taken back).
pub fn dock_at(ctx: &egui::Context, row: DockRow) {
    ctx.data_mut(|d| d.insert_temp(dock_id(), row));
}

/// Whether the bar has become Social's N4N0 row (as of the last frame): Social draws the row then, and only then.
pub fn docked(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<f32>(dock_progress_id())).unwrap_or(0.0) >= 0.999
}

/// How far the bar has travelled to Social's row (0 the bar, 1 the row).
pub fn dock_progress(ctx: &egui::Context) -> f32 {
    ctx.data(|d| d.get_temp::<f32>(dock_progress_id())).unwrap_or(0.0)
}

/// The bar had the keyboard as it went to Social: what was typed in it, once (Social gives the keyboard to its composer and
/// takes the text when its conversation is N4N0's, [`draft_taken`]).
pub fn take_handover(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| {
        let got = d.get_temp::<String>(handover_id());
        d.remove::<String>(handover_id());
        got
    })
}

/// Social's N4N0 composer took the bar's text: the bar lets it go.
pub fn draft_taken(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(draft_taken_id(), true));
}

/// How long the keyboard rests on the bar, come there by Tab, before the chat opens (seconds).
const RESTS: f64 = 0.5;

/// The chat's state in the window.
#[derive(Default)]
pub struct ChatBar {
    /// What is being typed (kept across pages, and when the chat shrinks back).
    draft: String,
    /// Where Social's N4N0 row was last (the bar comes back from there), and whether the bar is to be there now.
    dock_row: Option<DockRow>,
    /// The bar's contents are drawn without N4N0's face (the travelling shape draws its own, one face).
    faceless: bool,
    dock_target: bool,
    /// Whether the field had the keyboard in the last two frames (a press on the sidebar takes it before the switch).
    had_focus: [bool; 2],
    morph: Morph,
    /// Talk is held (on the bar's or the composer's microphone).
    talking: bool,
    /// N4N0 listens now, whatever started it: the microphones show it lit.
    listening_elsewhere: bool,
    /// The press held, by its stamp's number: what letting go names.
    press: Option<u64>,
    /// How much of the question's card came into view, from its top down: its number, its height, and how far.
    read: Option<(u64, f32, f32)>,
    /// An input method is composing (Japanese): Enter is its own until it commits.
    composing: bool,
    /// The chat shows what N4N0 did instead of the conversation.
    log: bool,
    /// Keyboard events of this frame held back from the page (the bar or the chat has the keyboard).
    held: Vec<Event>,
    /// The field is to take the keyboard on the next frame it is drawn.
    focus: bool,
    /// The chat was opened by a press that is still held.
    pressed_open: bool,
    /// When the keyboard came to the closed bar's field by itself (Tab), while it rests there.
    arrived: Option<f64>,
    /// The streamed answer as far as it is shown: its line (by time) and how many characters of it.
    reveal: Option<(u64, f32)>,
    /// The latest of N4N0's answers seen with the chat open (when it was said, and its words' hash).
    seen: Option<(u64, u64)>,
    /// The thread stays at its end as it grows (until the person scrolls up).
    follow: bool,
    /// The thread's length last frame (a new message brings the end back into view).
    count: usize,
    /// Where the strip put the bar last frame.
    strip: Option<Strip>,
    /// What was typed after an Enter in the same frame: it is the next message's, and waits for the next frame.
    after_enter: Vec<Event>,
    shown: Shown,
    /// The question whose card the frame being drawn shows.
    drawing: Option<u64>,
    /// A sheet, dialog or menu of the page is up: nothing of the chat or the bar takes a press.
    modal: bool,
    /// How far a draft longer than the composer is moved up to show its caret.
    draft_offset: f32,
    /// The Orbiters identity's epoch (`N4n0Status::account_epoch`): when it moves, what was typed goes.
    epoch: Option<u64>,
    /// The question said to N4N0 as presented here: its card came into view (verify3-r21 B3).
    presented: Option<u64>,
    /// The question this window answered (its card says so until it is gone).
    answered: Option<u64>,
    /// The failed turn this window retried (its button does not answer twice).
    retried: Option<u64>,
    /// The page behind is blurred with the window's GPU objects (`orbiters_ui::backdrop`): they are given back when the
    /// chat has closed.
    blurred: Option<orbiters_ui::blur::Textures>,
    /// What a card under an answer asked of the window ([`cards`]): taken by it after the frame ([`ChatBar::take_handoff`]).
    handoff: Option<Handoff>,
    /// The worlds' pages the cards' pictures come from, and the pictures, made at the first card shown.
    infos: Option<crate::worlds::Infos>,
    pictures: Option<crate::worlds::Pictures>,
    /// The service, for the pictures read through it (a friend's, with the VRChat session).
    backend: Option<Ctl>,
    /// Pictures handed in instead of being read (screenshots: no network), by the id of what they show.
    staged: std::collections::HashMap<String, egui::TextureHandle>,
    /// A person's picture kept on this computer, looked for once a person (`None`: none kept): the cards' fallback, as the
    /// friends list's (owner feedback on 0.3.13-dev.12).
    kept_faces: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    /// A card's "…" menu was open in the last frame: the list in front is the chat's own, not a page's.
    own_menu: bool,
    /// The VRChat session the cards' pictures are read with (an avatar's), as the frame drawn shows it.
    scope: Option<crate::controller::vrchat_data::Scope>,
    /// The pictures' file sizes, which name their thumbnails, read once.
    sizes: std::collections::HashMap<std::path::PathBuf, u64>,
    /// Worlds' public instances, by world, as cards asked for them; and the world card whose list is open (its answer's line,
    /// the world).
    instances: std::collections::HashMap<String, cards::Instances>,
    expanded: Option<(u64, String)>,
    /// The answer whose cards are being drawn (its line's time).
    drawing_line: u64,
    /// The world favourites were asked to be read for the stars (once a run); a star was pressed, after the press's word
    /// of this number (said once a newer one comes).
    favorites_read: bool,
    favorite_pressed: Option<u64>,
    /// Friends a card's Request invite was pressed for, this run (batch 1130 K): its button says so.
    requested: std::collections::HashSet<String>,
}

/// Keyboard events: what the page does not get while the chat has the keyboard.
fn is_key_event(e: &Event) -> bool {
    matches!(e, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::Ime(_))
}

impl ChatBar {
    /// What a card under an answer asked of the window this frame (where to go, what to say).
    pub fn take_handoff(&mut self) -> Option<Handoff> {
        self.handoff.take()
    }

    /// Whether the chat is open or opening.
    pub fn is_open(&self) -> bool {
        self.morph.is_open()
    }

    /// Whether the chat shows at all (open, or still shrinking back).
    pub fn shows(&self) -> bool {
        !self.morph.closed()
    }

    pub fn draft(&self) -> &str {
        &self.draft
    }

    /// Shows what N4N0 did instead of the conversation (the chat's head does it; screenshots too).
    pub fn show_log(&mut self, on: bool) {
        self.log = on;
    }

    /// How far a draft longer than the composer is moved up to show its caret.
    pub fn draft_offset(&self) -> f32 {
        self.draft_offset
    }

    /// Whether the bar says N4N0 answered (an answer came that the chat has not shown).
    pub fn says_answered(&self, snap: &Snapshot) -> bool {
        unread(self, snap)
    }

    /// Where the title strip put the bar in the last frame.
    pub fn strip(&self) -> Option<Strip> {
        self.strip
    }

    /// Opens the chat (from the bar, the shortcut, the button of a narrow strip), the keyboard in its composer.
    pub fn open(&mut self) {
        self.morph.set_open(true);
        self.focus = true;
    }

    /// Shrinks the chat back into the bar; what was typed and the conversation stay.
    pub fn close(&mut self, ctx: &egui::Context) {
        self.morph.set_open(false);
        self.focus = false;
        ctx.memory_mut(|m| m.surrender_focus(field_id()));
    }

    /// Lets go of a held Talk (the window closes).
    pub fn leave(&mut self, ctl: &Ctl) {
        if self.talking {
            self.talking = false;
            ctl.n4n0(N4n0Command::Talk { down: false, stamp: None, press: self.press.take() });
        }
    }

    /// The stamp of what the person does now: what the last frame showed them.
    fn stamp(&self) -> Option<Stamp> {
        Some(Stamp { epoch: self.shown.epoch, question: self.shown.question, surface: Surface::Window, seq: orbiters_n4n0::next_input() })
    }

    /// What the chat holds that closing the window would lose: the chat itself up, something typed, Talk held. The
    /// window's automatic rest to the tray waits while it does (verify-r21 8).
    pub fn holds(&self) -> bool {
        self.shows() || !self.draft.trim().is_empty() || self.talking
    }

    /// Another Orbiters member (or nobody) is signed in now (`N4n0Status::account_epoch` moved, after N4N0 forgot the
    /// conversation): what was typed for the one before goes too, with the text field's undo steps (verify-r21 3) and what
    /// this frame brings (it was typed into what the last frame showed). The service refuses what the last member's
    /// stamps say in any case.
    fn follow_account(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let epoch = snap.n4n0.account_epoch;
        if self.epoch.is_some_and(|seen| seen != epoch) {
            self.draft.clear();
            self.draft_offset = 0.0;
            self.after_enter.clear();
            self.held.clear();
            if ctx.memory(|m| m.has_focus(field_id())) {
                ctx.input_mut(|i| i.events.retain(|e| !is_key_event(e)));
            }
            (self.reveal, self.seen, self.answered, self.retried) = (None, None, None, None);
            (self.presented, self.read) = (None, None);
            self.log = false;
            self.count = 0;
            if let Some(mut state) = egui::TextEdit::load_state(ctx, field_id()) {
                state.clear_undoer();
                state.store(ctx, field_id());
            }
            self.close(ctx);
        }
        self.epoch = Some(epoch);
    }

    /// Before the page is drawn: the shortcut, Esc, and the page's keys held back while the chat has the keyboard.
    /// `modal`: a sheet, dialog or menu of the page is up — the frontmost thing owns the keyboard and the pointer, so the
    /// chat stands aside: closed, its shortcut and Esc left to the modal (verify-r21 major 7).
    pub fn before_page(&mut self, ctx: &egui::Context, snap: &Snapshot, modal: bool) {
        self.follow_account(ctx, snap);
        // The list in front is a card's menu of the chat itself: nothing of the page's.
        let modal = modal && !(self.own_menu && self.morph.is_open());
        self.modal = modal;
        if modal {
            self.after_enter.clear();
            if self.morph.is_open() || ctx.memory(|m| m.has_focus(field_id())) {
                self.close(ctx);
            }
            self.focus = false;
            self.held.clear();
            return;
        }
        let focused = ctx.memory(|m| m.has_focus(field_id()));
        if ctx.input_mut(|i| i.consume_shortcut(&SHORTCUT)) {
            // The chat itself: the conversation, what can be asked, or why N4N0 cannot answer.
            self.open();
        }
        let has_keys = focused || self.morph.is_open() || self.focus;
        if has_keys && !self.composing && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.close(ctx);
        }
        if has_keys {
            self.held = ctx.input_mut(|i| {
                let (keys, rest): (Vec<Event>, Vec<Event>) = std::mem::take(&mut i.events).into_iter().partition(is_key_event);
                i.events = rest;
                keys
            });
        }
    }

    /// After the page and the title strip: the bar in the strip (placed by `strip`), the chat when it shows, and the
    /// page behind it blurred. `gpu` is the window's (none: the page is only darkened).
    pub fn show(&mut self, ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, strip: Strip, gpu: Option<&crate::gpu::Handles>) {
        let ctx = ui.ctx().clone();
        self.strip = Some(strip);
        self.own_menu = false;
        if self.backend.is_none() {
            self.backend = Some(ctl.clone());
        }
        if !self.held.is_empty() {
            let held = std::mem::take(&mut self.held);
            // Typing into the open chat after a press elsewhere in it (a copy, a Yes): the composer takes it.
            if self.morph.is_open() && held.iter().any(|e| matches!(e, Event::Text(_) | Event::Paste(_))) {
                ctx.memory_mut(|m| m.request_focus(field_id()));
            }
            ctx.input_mut(|i| i.events.extend(held));
        }
        if !self.after_enter.is_empty() {
            let after = std::mem::take(&mut self.after_enter);
            ctx.input_mut(|i| drop(i.events.splice(0..0, after)));
        }
        self.follow_input_method(&ctx);
        let now = anim::time(&ctx);
        if self.morph.step(now, snap.settings.reduce_motion) {
            ctx.request_repaint();
        }
        if self.morph.is_open() {
            self.seen = latest_answer(snap);
        }
        let panel = layout::panel(strip.window);
        let bar = strip.bar.rect();
        let mut behind = None;
        if self.morph.openness() > 0.0 {
            let (focus, radius) = if self.morph.reduced() { (panel, layout::PANEL_RADIUS) } else { layout::shape(bar, panel, self.morph.shape()) };
            behind = self.backdrop(&ctx, strip, focus, radius, gpu);
        } else if let Some(textures) = self.blurred.take() {
            // Closed and settled: the blur's targets and its hold on the page's textures go now, not at a next opening
            // (verify-r21 major 9).
            orbiters_ui::backdrop::release(&textures, behind_id());
        }
        // Social's N4N0 row: the bar becomes it (and back), unless the chat is up (it grows from the bar) or the strip has
        // only the round button, or motion is reduced (then it is simply there, or not).
        let asked = ctx.data_mut(|d| {
            let got = d.get_temp::<DockRow>(dock_id());
            d.remove::<DockRow>(dock_id());
            got
        });
        if let Some(row) = asked {
            self.dock_row = Some(row);
        }
        if ctx.data_mut(|d| d.remove_temp::<bool>(draft_taken_id())).unwrap_or(false) {
            self.draft.clear();
        }
        let chat_up = self.morph.openness() > 0.0 || self.morph.is_open();
        let target = asked.is_some() && !chat_up;
        if target && !self.dock_target && self.had_focus.iter().any(|f| *f) {
            ctx.data_mut(|d| d.insert_temp(handover_id(), self.draft.clone()));
        }
        self.dock_target = target;
        let glide = matches!(strip.bar, layout::Bar::Full(_)) && !snap.settings.reduce_motion;
        let k = match (chat_up, glide) {
            (true, _) => 0.0,
            (false, true) => anim::spring(&ctx, Id::unique("orbiters-chat-dock"), [if target { 1.0 } else { 0.0 }], anim::Spring::SOFT)[0].clamp(0.0, 1.0),
            (false, false) => f32::from(u8::from(target)),
        };
        ctx.data_mut(|d| d.insert_temp(dock_progress_id(), k));
        if !chat_up && k > 0.001 {
            // On its way (either way), or resting as the row: drawn whenever Social did not draw the row this frame, so that
            // there is always exactly one N4N0 (Social draws the row once the bar has arrived, a frame after).
            let row_drawn = ctx.data(|d| d.get_temp::<u64>(row_drawn_id())) == Some(ctx.cumulative_pass_nr());
            if let (Some(row), false) = (self.dock_row, row_drawn) {
                self.draw_dock(&ctx, ctl, snap, strip, row, k);
            }
        } else if self.morph.reduced() {
            let pass = ctx.cumulative_pass_nr();
            ctx.data_mut(|d| d.insert_temp(bar_drawn_id(), pass));
            // No morph: the bar stays, the chat fades in over it.
            self.draw(&ctx, ctl, snap, strip, (0.0, 1.0, None), !self.morph.is_open(), Id::unique("orbiters-chat-bar"));
            // Over the bar (only the chat is raised: egui raises what asks in no set order).
            if self.morph.alpha() > 0.0 {
                self.draw(&ctx, ctl, snap, strip, (1.0, self.morph.alpha(), behind), self.morph.is_open(), Id::unique("orbiters-chat"));
            }
        } else {
            let pass = ctx.cumulative_pass_nr();
            ctx.data_mut(|d| d.insert_temp(bar_drawn_id(), pass));
            self.draw(&ctx, ctl, snap, strip, (self.morph.shape(), 1.0, behind), true, Id::unique("orbiters-chat"));
        }
        self.had_focus = [self.had_focus[1], ctx.memory(|m| m.has_focus(field_id()))];
        // The press that opened the chat is let go where the field no longer is, which takes the keyboard from it.
        if self.pressed_open && !ctx.input(|i| i.pointer.primary_down()) {
            self.pressed_open = false;
            self.focus |= self.morph.is_open();
        }
        if self.focus {
            ctx.memory_mut(|m| m.request_focus(field_id()));
            self.focus = false;
        }
        // What the person answers to from here on.
        self.shown = Shown { epoch: snap.n4n0.account_epoch, question: self.drawing.take(), conversation: snap.n4n0.conversation };
        ctl.shown(self.shown.epoch, Surface::Window);
        // Said once per question, and after any answer of this frame: from here on this window's answers can name it.
        if self.shown.question.is_some() && self.shown.question != self.presented {
            self.presented = self.shown.question;
            ctl.n4n0(N4n0Command::Presented { stamp: self.stamp() });
        }
    }

    /// The bar on its way to Social's N4N0 row (`k` 1) or back (0): its frame travels and reshapes (place, size, corners,
    /// fill) while what it shows crosses over: the bar's face and words out, the row's face, name and line in. The tab's
    /// spring, so that it lands as the friends column below it settles (`pages::launcher::steady_column`).
    fn draw_dock(&mut self, ctx: &egui::Context, ctl: &Ctl, snap: &Snapshot, strip: Strip, row: DockRow, k: f32) {
        let bar = strip.bar.rect();
        let to = row.rect;
        let rect = Rect::from_min_max(bar.min.lerp(to.min, k), bar.max.lerp(to.max, k));
        let radius = egui::lerp(layout::BAR_RADIUS..=14.0, k);
        // What it shows crosses over in one overlapping fade (never a frame with neither): the bar's words out, the row's in.
        let c = smoothstep(0.35, 0.65, k);
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| d.insert_temp(dock_drawn_id(), pass));
        // In the bar's own area: an area that appears is laid out unseen for its first frame (and faded in), which left the
        // owner's video with frames of no N4N0 at the start and the end of the trip.
        orbiters_ui::front::area(ctx, Id::unique("orbiters-chat"), Order::Middle, false).fixed_pos(rect.min).fade_in(false).interactable(false).constrain(false).show(ctx, |ui| {
            // From the bar's glass to the row's own fill (opaque when it is the conversation shown): no pop on arrival.
            let fill = theme::mix(theme::white(0.055), row.fill, smoothstep(0.0, 1.0, k));
            let shape = ui.interact(rect, Id::unique("orbiters-chat-dock-shape"), Sense::hover());
            if k < 0.5 {
                ui.painter().rect_filled(rect, theme::radius(radius), fill);
            } else {
                widgets::frame(ui.painter(), rect, radius, fill);
            }
            // The bar's own contents (its words, the shortcut, the microphone) in the moving shape, without their face.
            if c < 1.0 {
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                inner.set_clip_rect(rect);
                self.faceless = true;
                self.bar_contents(&mut inner, ctl, snap, layout::Bar::Full(rect), 1.0 - c, &shape);
                self.faceless = false;
            }
            let p = ui.painter();
            // One face, growing from the bar's to the row's.
            let rail = to.width() < 120.0;
            // It grows as the words cross over (not before: it would cover the bar's words while they still show).
            let g = smoothstep(0.2, 0.8, k);
            let face = pos2(egui::lerp((rect.left() + 15.0)..=(if rail { rect.center().x } else { rect.left() + 30.0 }), g), rect.center().y);
            panel::n4n0_face(p, face, egui::lerp(8.0..=18.0, g));
            if c > 0.0 {
                let mut rp = p.clone();
                rp.multiply_opacity(c);
                if row.lit {
                    rp.rect_filled(Rect::from_center_size(pos2(rect.left() + 1.5, rect.center().y), vec2(3.0, 22.0)), theme::radius(1.5), theme::accent());
                }
                if !rail {
                    let x = face.x + 30.0;
                    let room = (rect.right() - x - 10.0).max(0.0);
                    widgets::text_truncated(&rp, pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new("N4N0", 13.5).weight(theme::weight::SEMIBOLD), room);
                    widgets::text_truncated(&rp, pos2(x, rect.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(panel::status_line(snap), 12.0).color(theme::fg_3()), room);
                }
            }
        });
    }

    /// The page behind the chat, blurred and darkened as far as it has opened; a press on it closes the chat. Where frames are of
    /// glass, or translucent, it is what the chat's surface is made of, from the first frame the chat leaves the bar.
    fn backdrop(&mut self, ctx: &egui::Context, strip: Strip, focus: Rect, radius: f32, gpu: Option<&crate::gpu::Handles>) -> Option<glass::Page> {
        let body = Rect::from_min_max(pos2(strip.window.left(), strip.window.top() + strip.title_h), strip.window.max);
        let strength = self.morph.openness();
        let mut close = false;
        let mut page = None;
        orbiters_ui::front::area(ctx, backdrop_layer().id, Order::Middle, false).fixed_pos(body.min).interactable(true).constrain(false).show(ctx, |ui| {
            let resp = ui.allocate_rect(body, Sense::click());
            close = resp.clicked() && self.morph.is_open();
            if matches!(looks::now().frames, looks::Fill::Glass | looks::Fill::Translucent) {
                // (The whole window: the chat grows out of its title bar, which is not darkened.)
                let of = glass::page(&ui.painter().with_clip_rect(body), Id::unique("orbiters-chat-glass"), strip.window, Color32::TRANSPARENT, strength);
                page = Some(of).filter(glass::Page::is_glass);
                if page.is_some() {
                    return;
                }
            }
            let look = orbiters_ui::backdrop::Look { strength, focus, radius, ..behind() };
            let blurred = gpu.is_some_and(|gpu| {
                orbiters_ui::backdrop::behind(ui.painter(), behind_id(), &gpu.textures, LayerId::background(), egui::layers::ShapeIdx(0), body, look)
            });
            if let Some(gpu) = gpu {
                self.blurred.get_or_insert_with(|| gpu.textures.clone());
            }
            // Without the window's GPU (a test), or for the one frame a new backdrop meets a changing font atlas, there
            // is nothing to blur with: the page only darkens.
            if !blurred {
                ui.painter().rect_filled(body, 0.0, theme::black(behind().dim * strength));
            }
        });
        if close {
            self.close(ctx);
        }
        page
    }

    /// The bar and the chat as one shape at `t` (0 the bar, 1 the chat), seen at `alpha`, on the page `behind` it where it is
    /// of glass; the text field in it when `field`.
    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, ctx: &egui::Context, ctl: &Ctl, snap: &Snapshot, strip: Strip, (t, alpha, behind): (f32, f32, Option<glass::Page>), field: bool, id: Id) {
        let panel = layout::panel(strip.window);
        let bar = strip.bar.rect();
        let (rect, radius) = layout::shape(bar, panel, t);
        // Not faded in when it shows again (after travelling back from Social's row, it is the same bar).
        orbiters_ui::front::area(ctx, id, Order::Middle, false).fixed_pos(rect.min).fade_in(false).interactable(true).constrain(false).show(ctx, |ui| {
            ui.set_clip_rect(rect.expand(64.0));
            ui.multiply_opacity(alpha);
            let shape = ui.allocate_rect(rect, if self.modal { Sense::hover() } else { Sense::click() });
            let open_k = t.clamp(0.0, 1.0);
            let pane = paint_surface(ui, rect, radius, open_k, ctx.memory(|m| m.has_focus(field_id())), shape.hovered() && open_k < 0.05, behind);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            inner.set_clip_rect(rect);
            // What the bar shows fades out as soon as the shape grows; the chat's comes in once it is mostly there.
            let bar_alpha = 1.0 - smoothstep(0.0, 0.3, open_k);
            let chat_alpha = smoothstep(0.35, 0.9, open_k);
            if bar_alpha > 0.0 {
                self.bar_contents(&mut inner, ctl, snap, strip.bar, bar_alpha, &shape);
            }
            let _words = theme::wear(&pane.tokens());
            // The composer is the bar's well travelling down to the chat's foot (the text in it all the way).
            let composer_end = panel::composer_rect(&inner, rect, &self.draft, snap);
            let k = smoothstep(0.0, 1.0, open_k);
            let composer = Rect::from_min_max(bar.min + (composer_end.min - bar.min) * k, bar.max + (composer_end.max - bar.max) * k);
            if open_k > 0.0 && !matches!(strip.bar, Bar::Icon(_)) || open_k > 0.3 {
                let well = theme::alpha(theme::ink_750(), smoothstep(0.0, 0.25, open_k) * if pane.is_glass() { WELL_ON_GLASS } else { 1.0 });
                inner.painter().rect_filled(composer, theme::radius(egui::lerp(layout::BAR_RADIUS..=20.0, k)), well);
            }
            if chat_alpha > 0.0 {
                let mut chat = inner.new_child(egui::UiBuilder::new().max_rect(panel));
                chat.set_clip_rect(rect);
                chat.multiply_opacity(chat_alpha);
                panel::show(self, &mut chat, ctl, snap, panel, rect, composer, now_ms());
                if chat_alpha * alpha < 0.5 {
                    // Not there yet to be read.
                    self.drawing = None;
                }
            }
            if field && !(matches!(strip.bar, Bar::Icon(_)) && open_k < 0.05) {
                let in_bar = bar_field(strip.bar, snap);
                let at = layout::field(in_bar, panel::field_rect(composer_end), open_k);
                self.field(&mut inner, ctl, snap, at, open_k, chat_alpha);
            }
            if widgets::pressed(&shape) && !self.morph.is_open() {
                self.open();
                self.pressed_open = true;
            }
        });
        // The chat over its backdrop (shown after it, the backdrop would be on top) and over the page's windows. Only
        // this one area asks: egui raises what asks in no set order.
        if id == Id::unique("orbiters-chat") {
            ctx.move_to_top(LayerId::new(Order::Middle, id));
        }
    }

    /// What the bar shows at rest: N4N0's face, what to do (or why not), the shortcut and the microphone.
    fn bar_contents(&mut self, ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, bar: Bar, alpha: f32, shape: &egui::Response) {
        let rect = bar.rect();
        let mut p = ui.painter().clone();
        p.multiply_opacity(alpha);
        let unread = unread(self, snap);
        if let Bar::Icon(_) = bar {
            panel::n4n0_face(&p, rect.center(), 9.0);
            if unread {
                // (In Retro the face is as bright as the dot: it is cut out of it, at its corner, clear of the eye.)
                let retro = orbiters_ui::retro::on();
                let at = rect.center() + if retro { vec2(10.0, -9.5) } else { vec2(8.0, -7.0) };
                if retro {
                    p.circle_filled(at, 5.0, theme::ink_900());
                }
                p.circle_filled(at, 3.5, theme::accent());
                p.circle_stroke(at, 3.5, egui::Stroke::new(1.5, theme::ink_900()));
            }
            let _ = shape.clone().on_hover_text(tr!("Talk to N4N0 ({shortcut})", shortcut = shortcut_text())).on_hover_cursor(CursorIcon::PointingHand);
            return;
        }
        if !self.faceless {
            panel::n4n0_face(&p, pos2(rect.left() + 15.0, rect.center().y), 8.0);
        }
        if unread {
            let retro = orbiters_ui::retro::on();
            let at = pos2(rect.left(), rect.center().y) + if retro { vec2(23.5, -8.0) } else { vec2(21.0, -6.5) };
            if retro {
                // (The face is as bright as the dot: it is cut out of it, at its corner, clear of the eye.)
                p.circle_filled(at, 4.5, theme::ink_900());
            }
            p.circle_filled(at, 3.0, theme::accent());
        }
        let mut right = rect.right() - 6.0;
        if gate(snap) == Gate::Ready && snap.n4n0.voice.installed {
            let mic = Rect::from_center_size(pos2(right - 11.0, rect.center().y), vec2(22.0, 22.0));
            // Held on the bar, N4N0 listens there; let go, the chat opens on what was heard. Lit whenever N4N0 listens,
            // whatever started it (the headset's too): the window says it at a glance (batch 1228 N3).
            self.listening_elsewhere = snap.n4n0.listening;
            if self.talk_button(ui, ctl, mic, 13.0, alpha, "chat-bar-talk") == Some(false) {
                self.open();
            }
            right = mic.left() - 4.0;
        }
        if rect.width() >= layout::BAR_MIN + 50.0 {
            let key = Txt::new(shortcut_text(), 10.5).weight(weight::MEDIUM).color(theme::fg_3());
            let size = widgets::text_size(ui, &key);
            let cap = Rect::from_min_size(pos2(right - size.x - 12.0, rect.center().y - 9.0), vec2(size.x + 12.0, 18.0));
            p.rect_filled(cap, theme::radius(6.0), theme::white(0.05));
            widgets::text(&p, cap.center(), Align2::CENTER_CENTER, &key);
        }
        // The hint, while nothing is typed (the field draws what is).
        if self.draft.is_empty() {
            // Never "listening" before its microphone is open, nor while nothing comes from it (batch 1235).
            use orbiters_n4n0::status::Hearing;
            let unheard = orbiters_i18n::tr!("N4N0 hears nothing from {microphone}", microphone = snap.n4n0.voice.silent.as_deref().unwrap_or_default());
            let hint = match gate(snap) {
                Gate::Ready if snap.n4n0.listening => match snap.n4n0.voice.hearing() {
                    Hearing::Starting | Hearing::Opening => tr("N4N0 is getting ready to listen"),
                    Hearing::Silent => unheard.as_str(),
                    Hearing::Open => tr("N4N0 is listening"),
                },
                Gate::Ready if snap.n4n0.thinking || snap.n4n0.voice.finalizing => tr("N4N0 is thinking"),
                Gate::SignedOut => tr("Sign in to talk to N4N0"),
                Gate::SigningIn => signing_in(snap),
                Gate::Off if !snap.settings.n4n0.enabled => tr("N4N0 is off"),
                Gate::Off => tr("N4N0's assistant is off"),
                Gate::Ready if unread => tr("N4N0 answered"),
                Gate::Ready if has_conversation(snap) => tr("Continue with N4N0"),
                Gate::Ready => tr("Talk to N4N0"),
            };
            let field = bar_field(bar, snap);
            let color = if snap.n4n0.listening { theme::accent() } else if unread { theme::fg_2() } else { theme::fg_3() };
            widgets::text_truncated(&p, pos2(field.left(), rect.center().y), Align2::LEFT_CENTER, &Txt::new(hint, 13.0).color(color), field.width());
        }
        if gate(snap) == Gate::Ready && self.morph.closed() {
            let _ = shape.clone().on_hover_cursor(CursorIcon::Text);
        } else {
            let _ = shape.clone().on_hover_cursor(CursorIcon::PointingHand);
        }
    }

    /// Hold to talk: N4N0 listens while it is held (as the menus' Talk does). Says when it was pressed or let go.
    fn talk_button(&mut self, ui: &mut Ui, ctl: &Ctl, rect: Rect, glyph: f32, alpha: f32, salt: &str) -> Option<bool> {
        let resp = ui.interact(rect, Id::unique(salt), if self.modal { Sense::hover() } else { Sense::click_and_drag() }).on_hover_text(tr("Hold to talk"));
        let held = resp.is_pointer_button_down_on();
        let ctx = ui.ctx().clone();
        let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered() || held, anim::Spring::SNAPPY);
        let mut p = ui.painter().clone();
        p.multiply_opacity(alpha);
        let live = self.talking || self.listening_elsewhere;
        p.circle_filled(rect.center(), rect.width() / 2.0, if live { theme::alpha(theme::accent(), 0.9) } else { theme::white(0.08 * hover) });
        widgets::icon(&p, rect.center(), icons::MICROPHONE, glyph, if live { theme::on_accent() } else { theme::mix(theme::fg_3(), theme::fg(), hover) });
        if held == self.talking {
            return None;
        }
        self.talking = held;
        // What is heard is taken as of this press, however late it is recognised.
        let stamp = self.stamp().filter(|_| held);
        // Let go: that press, and no other sentence (verify4-r21 P9).
        let press = if held { None } else { self.press.take() };
        if held {
            self.press = stamp.map(|s| s.seq);
        }
        ctl.n4n0(N4n0Command::Talk { down: held, stamp, press });
        Some(held)
    }

    /// Tracks an input method's composition: while it composes, Enter and Esc are its own.
    fn follow_input_method(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            for e in &i.events {
                if let Event::Ime(ime) = e {
                    self.composing = match ime {
                        egui::ImeEvent::Preedit { text, .. } => !text.is_empty(),
                        _ => false,
                    };
                }
            }
        });
    }

    /// The one text field: in the bar at `t` 0, in the composer at 1, riding between them as the shape grows.
    fn field(&mut self, ui: &mut Ui, ctl: &Ctl, snap: &Snapshot, at: Rect, t: f32, chat_alpha: f32) {
        let ready = gate(snap) == Gate::Ready;
        let focused = ui.memory(|m| m.has_focus(field_id()));
        // Enter sends (Shift+Enter is a new line); never while an input method composes, nor the Enter that commits it.
        let committed = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Ime(egui::ImeEvent::Commit(_)))));
        // Only a fresh press of Enter sends (never a held Enter's repeats), and never the Enter that comes with a paste:
        // what was pasted needs its own Enter. The letters that come with it, before it, are the message's (the field takes
        // them below, then it is sent, in this frame: what it answers is what was shown at the Enter); those after it are
        // the next one's.
        let mut enter = false;
        if focused && ready && !self.modal && !self.composing && !committed {
            enter = take_plain_enter(ui, &mut self.after_enter) && !ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Paste(_))));
            if !self.after_enter.is_empty() {
                ui.ctx().request_repaint();
            }
        }
        let font = theme::font(egui::lerp(13.0..=14.0, t), weight::REGULAR);
        let rows = if t < 0.5 { 1 } else { panel::draft_rows(ui, &self.draft, at.width()) };
        // The chat's one scroll region is its thread (owner rule): a draft longer than the composer shows the lines
        // around its caret, the composer following the caret as a single-line field follows it sideways.
        let offset = if rows > panel::MAX_ROWS { self.draft_offset } else { 0.0 };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(at.min - vec2(0.0, offset), vec2(at.width(), 4000.0))));
        child.set_clip_rect(at.expand2(vec2(2.0, 2.0)).intersect(ui.clip_rect()));
        let before = self.draft.clone();
        let edit = egui::TextEdit::multiline(&mut self.draft)
            .id(field_id())
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(font)
            .text_color(theme::fg())
            .desired_width(at.width())
            .desired_rows(rows)
            .interactive(ready && !self.modal)
            .return_key(Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)));
        let out = edit.show(&mut child);
        let resp = out.response.response.clone();
        if rows > panel::MAX_ROWS {
            if let Some(cursor) = out.cursor_range {
                let caret = out.galley.pos_from_cursor(cursor.primary);
                let visible = at.height();
                let most = (out.galley.rect.height() - visible).max(0.0);
                let next = self.draft_offset.clamp(caret.bottom() - visible, caret.top()).clamp(0.0, most);
                if (next - self.draft_offset).abs() > 0.5 {
                    self.draft_offset = next;
                    ui.ctx().request_repaint();
                }
            }
        } else {
            self.draft_offset = 0.0;
        }
        if t > 0.5 && self.draft.is_empty() {
            let hint = match gate(snap) {
                Gate::Ready => tr("Ask N4N0 anything…"),
                Gate::SignedOut => tr("Sign in to talk to N4N0"),
                Gate::SigningIn => signing_in(snap),
                Gate::Off => tr("N4N0's assistant is off"),
            };
            let hint = Txt::new(hint, 14.0).color(theme::fg_3());
            let mut p = ui.painter().clone();
            p.multiply_opacity(chat_alpha);
            widgets::text_truncated(&p, pos2(at.left(), at.top() + 9.5), Align2::LEFT_CENTER, &hint, at.width());
        }
        self.open_from_field(&resp);
        if self.draft != before && !self.draft.trim().is_empty() && !self.morph.is_open() {
            // Typing grows the bar into the chat.
            self.open();
        }
        if enter {
            self.send(ctl, snap);
        }
    }

    /// The bar's field opens the chat: at once when it is pressed; when the keyboard comes to it otherwise (Tab), once it has
    /// stayed there for [`RESTS`], so that Tab passes through the bar. A window left meanwhile takes that back: coming back to it
    /// opens nothing.
    fn open_from_field(&mut self, field: &egui::Response) {
        let ctx = &field.ctx;
        let now = anim::time(ctx);
        if self.morph.is_open() || !field.has_focus() || !ctx.input(|i| i.focused) {
            self.arrived = None;
        } else if field.gained_focus() {
            self.arrived = Some(now);
        }
        if self.morph.is_open() {
            return;
        }
        if widgets::pressed(field) {
            self.open();
            self.pressed_open = true;
        } else if let Some(arrived) = self.arrived {
            let left = arrived + RESTS - now;
            if left <= 0.0 {
                self.open();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            }
        }
    }

    /// Social's composer (batch 1201 D): `text` said to N4N0 as typed in the bar, the chat staying where it is (Social shows
    /// the conversation itself).
    pub fn ask(&mut self, ctl: &Ctl, snap: &Snapshot, text: &str) -> bool {
        let text = text.trim().to_string();
        if text.is_empty() || snap.n4n0.thinking || gate(snap) != Gate::Ready {
            return false;
        }
        self.follow = true;
        self.log = false;
        ctl.n4n0(N4n0Command::Ask { text, stamp: self.stamp() });
        true
    }

    /// Sends what is typed (not while N4N0 still answers the last one, as the runtime would refuse it).
    pub fn send(&mut self, ctl: &Ctl, snap: &Snapshot) -> bool {
        let text = self.draft.trim().to_string();
        if text.is_empty() || snap.n4n0.thinking || gate(snap) != Gate::Ready {
            return false;
        }
        self.draft.clear();
        self.draft_offset = 0.0;
        self.follow = true;
        self.log = false;
        self.open();
        // With the question whose card was in view: a typed yes or no answers that one only (verify-r21 1).
        ctl.n4n0(N4n0Command::Ask { text, stamp: self.stamp() });
        true
    }
}

/// Takes this frame's plain Enters out of its events (egui's `consume_key` would take Shift+Enter for one too); true
/// when one of them is a fresh press, not a held Enter's repeat (verify-r21 2). What was typed after it goes to `after`.
fn take_plain_enter(ui: &Ui, after: &mut Vec<Event>) -> bool {
    ui.input_mut(|i| {
        let plain = |e: &Event| matches!(e, Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if !modifiers.shift && !modifiers.ctrl && !modifiers.alt && !modifiers.command);
        let fresh = i.events.iter().position(|e| plain(e) && matches!(e, Event::Key { repeat: false, .. }));
        if let Some(at) = fresh {
            let (later, rest): (Vec<Event>, Vec<Event>) = i.events.drain(at..).skip(1).partition(is_key_event);
            after.extend(later);
            i.events.extend(rest);
        }
        i.events.retain(|e| !plain(e));
        fresh.is_some()
    })
}

/// Where the text is in the bar: after N4N0's face, before the shortcut and the microphone.
fn bar_field(bar: Bar, snap: &Snapshot) -> Rect {
    let rect = bar.rect();
    let mut right = rect.right() - 10.0;
    if gate(snap) == Gate::Ready && snap.n4n0.voice.installed {
        right -= 26.0;
    }
    if rect.width() >= layout::BAR_MIN + 50.0 {
        right -= 52.0;
    }
    match bar {
        Bar::Icon(r) => Rect::from_center_size(r.center(), vec2(0.0, 18.0)),
        Bar::Full(_) => Rect::from_min_max(pos2(rect.left() + 30.0, rect.center().y - 9.0), pos2(right.max(rect.left() + 60.0), rect.center().y + 9.0)),
    }
}

/// The bar's surface (a soft well in the strip, ringed while it has the keyboard) growing into the chat's glass (a
/// shade lighter, nearly opaque, with a deep shadow): one fill, its colour and shadow following the shape.
fn paint_surface(ui: &Ui, rect: Rect, radius: f32, k: f32, focused: bool, hovered: bool, behind: Option<glass::Page>) -> glass::Pane {
    let ctx = ui.ctx();
    let p = ui.painter();
    let hover = anim::toggle(ctx, Id::unique("orbiters-chat-hover"), hovered, anim::Spring::SNAPPY);
    let ring = anim::toggle(ctx, Id::unique("orbiters-chat-ring"), focused && k < 0.12, anim::Spring::SNAPPY);
    if k > 0.0 {
        let shadow = egui::epaint::Shadow { offset: [0, (22.0 * k) as i8], blur: (60.0 * k) as u8, spread: 0, color: theme::black(0.55 * k) };
        p.add(shadow.as_shape(rect, theme::radius(radius)));
    }
    let rest = theme::mix(theme::white(0.055), theme::white(0.085), hover.max(ring));
    let open = if looks::now().frames == looks::Fill::Transparent { theme::alpha(theme::ink_850(), 0.94) } else { theme::ink_850() };
    let pane = match behind {
        Some(page) => {
            // The bar's own surface gives way to the glass as the shape leaves the bar: there all the way in its first few frames.
            let here = smoothstep(0.0, GLASS_AT, k);
            p.rect_filled(rect, theme::radius(radius), rest.gamma_multiply(1.0 - here));
            let mut p = p.clone();
            p.multiply_opacity(here);
            let pane = page.panel(&p, rect, radius, open, 1.0);
            pane.outline(&p, rect, theme::squircle(radius));
            pane
        }
        None => {
            p.rect_filled(rect, theme::radius(radius), theme::mix(rest, open, smoothstep(0.0, 0.5, k)));
            glass::Pane::Plain { fill: open, lined: true }
        }
    };
    // A hairline of light along its edge.
    if k > 0.0 && !pane.is_glass() {
        p.rect_stroke(rect, theme::radius(radius), egui::Stroke::new(1.0, theme::white(0.06 * k)), egui::StrokeKind::Inside);
    }
    if ring > 0.01 {
        p.rect_stroke(rect, theme::radius(radius), egui::Stroke::new(1.5, theme::alpha(theme::accent(), 0.75 * ring)), egui::StrokeKind::Outside);
    }
    pane
}

/// The shortcut as the keyboard shows it.
pub fn shortcut_text() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘J"
    } else {
        "Ctrl J"
    }
}

pub(crate) fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let k = ((x - from) / (to - from)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
