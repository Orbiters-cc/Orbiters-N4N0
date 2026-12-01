//! Social (batch 1201 D, Enzo: "the N4N0 tab will be replaced by a new tab 'Social' where the user will be able to chat with
//! people. The right pane of the 'Home' tab with all the friends will also be present here but clicking on a friend will
//! select the chat with them … The user will still be able to send messages using the invite / invite request feature of
//! vrchat (with the message we can attach to it). Also, all the requests, invites and boops will appear in the chat history
//! and the user will be able to send a boop easily").
//!
//! The page is a conversation beside Home's friends list (the same list, `super::launcher`, in its picking mode: a press on
//! a row picks that person's conversation). N4N0 is pinned first: its conversation is the assistant's own (the chat bar's,
//! `crate::chat_bar`), what is typed here goes to it as typed in the bar. With a friend: what passed between you, kept on
//! this computer (`controller/social.rs`), a boop, an invite into your instance and an invite request, each with the
//! message VRChat carries (one of its saved messages), through the friends list's own sends; and where they were (Instances).
//! People in your instance are pinned under N4N0: their instances history too.
//!
//! Exactly one scroll region per column: the conversation's, and the friends list's own.

use super::launcher::{self, Side};
use super::Cx;
use crate::controller::social::{Command, History};
use egui::{pos2, vec2, Align2, CursorIcon, Id, Key, Rect, Sense, Ui, UiBuilder};
use orbiters_core::launcher::{Action, Friend, Game, Notice, Presence, SentKind, Whereabouts};
use orbiters_core::social::{Entry, Kind, Seen, Visit, Way};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Size, Variant};
use orbiters_ui::{anim, icons};
use std::collections::HashMap;

/// The pinned rows over the friends list.
const PIN_H: f32 = 60.0;
/// The composer's height (its field, and the line under it).
const COMPOSER_H: f32 = 140.0;
/// Where the field starts in the composer's room: over it, the way a message goes.
const FIELD_FROM: f32 = 40.0;
/// How long a send waits for VRChat's answer before the page stops saying it is under way.
const SEND_WAIT: f64 = 25.0;

/// Whose conversation shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Conv {
    /// N4N0, the assistant: pinned first.
    #[default]
    N4n0,
    /// Someone, by their VRChat id: a friend, or someone met in an instance.
    Person(String),
    /// The people in your instance now.
    Room,
}

/// What the conversation area shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Chat,
    Instances,
    /// The instances you were in together, and the videos seen together (owner, batch 1201: "a button to easily see all
    /// the previous instances the friend was with the user in and the previous videos seen together").
    Together,
}

/// How a message to a friend goes: with an invite request, or with an invite into your instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SendAs {
    #[default]
    Request,
    Invite,
}

/// A send under way: to whom, which, since when (the page's clock), and the notice that was up at the press.
struct Sending {
    to: String,
    kind: SentKind,
    since: f64,
    at: i64,
    before: Option<Notice>,
}

#[derive(Default)]
pub struct State {
    pub conv: Conv,
    view: View,
    send_as: SendAs,
    /// What is typed, by conversation (N4N0's under the empty key).
    drafts: HashMap<String, String>,
    sending: Option<Sending>,
    /// The last send's outcome: to whom, sent or not, what to say, when.
    result: Option<(String, bool, String, f64)>,
    /// What was typed to N4N0 here: the window hands it to the chat bar ([`State::take_ask`]).
    ask: Option<String>,
    /// N4N0's whole chat was asked for (its questions are answered there).
    open_chat: bool,
    /// The history asked of the service, for whom.
    history_asked: Option<String>,
    /// "Tell them about N4N0" copied, when.
    copied: Option<f64>,
    /// Whose VRChat profile (their bio's links) was asked for.
    profile_asked: Option<String>,
}

impl State {
    /// What was typed to N4N0 on this page, for the chat bar to send.
    pub fn take_ask(&mut self) -> Option<String> {
        self.ask.take()
    }

    /// The chat bar's chat was asked to open.
    pub fn take_open_chat(&mut self) -> bool {
        std::mem::take(&mut self.open_chat)
    }

    /// Opens on someone's conversation (the overlay's Social window, a card, screenshots).
    pub fn pick(&mut self, conv: Conv) {
        if self.conv != conv {
            self.view = View::Chat;
        }
        self.conv = conv;
    }

    /// Screenshots: the conversation and what shows of it.
    pub fn stand_in(&mut self, conv: Conv, instances: bool, draft: &str) {
        self.pick(conv);
        self.view = if instances { View::Instances } else { View::Chat };
        let key = self.key();
        self.drafts.insert(key, draft.into());
    }

    /// Screenshots: what shows of the conversation.
    pub fn stand_in_view(&mut self, together: bool) {
        if together {
            self.view = View::Together;
        }
    }

    /// Screenshots: a send to `to` under way.
    pub fn stand_in_sending(&mut self, to: &str) {
        self.sending = Some(Sending { to: to.into(), kind: SentKind::RequestInvite, since: f64::MAX / 2.0, at: i64::MAX, before: None });
    }

    /// Leaving the page: an instances history asked for is put away.
    pub fn leave(&mut self, cx: &crate::backend::Ctl) {
        if self.history_asked.take().is_some() {
            cx.social(Command::CloseHistory);
        }
    }

    fn key(&self) -> String {
        match &self.conv {
            Conv::Person(id) => id.clone(),
            Conv::N4n0 => String::new(),
            Conv::Room => "room".into(),
        }
    }
}

/// The friend `id` of the list on show.
fn friend<'a>(data: &'a orbiters_core::launcher::LauncherState, id: &str) -> Option<&'a Friend> {
    data.friends.iter().find(|f| f.id == id)
}

/// A person's name: the friends list's, else the one their instance gave, else their id's start.
fn name_of(cx: &Cx, data: &orbiters_core::launcher::LauncherState, id: &str) -> String {
    if let Some(f) = friend(data, id) {
        return f.name.clone();
    }
    if let Some(n) = cx.snap.social.names.get(id).or_else(|| cx.snap.vrchat.world.players.get(id)) {
        return n.clone();
    }
    id.chars().take(12).collect()
}

/// Whether Orbiters sees N4N0 on that friend's side now: one of the friends who can be called (`CallLink::Linked`'s contacts,
/// opaque ids with the VRChat name of their verified link; VRChat's names are unique).
fn has_n4n0(cx: &Cx, name: &str) -> bool {
    cx.snap.n4n0.calls.contacts.iter().any(|c| c.name == name)
}

/// The people in your instance (VRChat's log), you left out.
fn room(cx: &Cx, me: Option<&str>) -> Vec<(String, String)> {
    let w = &cx.snap.vrchat.world;
    if !(cx.snap.vrchat.running && w.in_world) {
        return Vec::new();
    }
    // You by your account, or by the name VRChat's log gives you.
    let local = w.local_player.as_deref();
    w.players.iter().filter(|(id, n)| orbiters_core::vrchat_accounts::is_user_id(id) && Some(id.as_str()) != me && Some(n.as_str()) != local).map(|(id, n)| (id.clone(), n.clone())).collect()
}

fn me(data: &orbiters_core::launcher::LauncherState) -> Option<&str> {
    match &data.source {
        orbiters_core::launcher::Source::SignedIn { user_id, .. } => Some(user_id),
        orbiters_core::launcher::Source::Database { account, .. } if !account.is_empty() => Some(account),
        _ => None,
    }
}

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, launcher: &mut launcher::State) {
    let ctx = ui.ctx().clone();
    launcher.wire(&ctx, cx);
    let full = ui.max_rect();
    let clock = anim::time(&ctx);
    // The friends list picks conversations here.
    launcher.picking = true;
    if let Some(id) = launcher.picked.take() {
        state.pick(Conv::Person(id));
    }
    launcher.selected = match &state.conv {
        Conv::Person(id) => Some(id.clone()),
        _ => None,
    };
    follow_send(state, cx, launcher, clock);

    let side = launcher::side(full.width());
    let column = Rect::from_min_max(pos2(full.right() - launcher::GAP - side.width(), full.top() + cx.top + 8.0), pos2(full.right() - launcher::GAP, full.bottom() - launcher::GAP));
    let main = Rect::from_min_max(pos2(full.left() + 32.0, full.top() + cx.top + 8.0), pos2(column.left() - launcher::GAP - 8.0, full.bottom() - launcher::GAP));

    // The pinned rows, then the list.
    let people = room(cx, me(&launcher.data));
    let list_top = pinned(ui, cx, state, column, side, people.len());
    let list = Rect::from_min_max(pos2(column.left(), list_top), column.max);
    if launcher.shown() {
        let mut lu = ui.new_child(UiBuilder::new().max_rect(list).id_salt("social-friends"));
        launcher::side_panel(&mut lu, cx, launcher, list, side);
    } else {
        let p = ui.painter();
        widgets::frame(p, list, 18.0, launcher::column_fill());
        let words = Txt::new(tr("Sign in to VRChat in Settings, or open VRCX or VRCNext, to see your friends here."), 12.5).color(theme::fg_3());
        let g = p.layout_job(words.job(list.width() - 32.0));
        p.galley(list.min + vec2(16.0, 18.0), g, theme::fg_3());
    }

    let mut mu = ui.new_child(UiBuilder::new().max_rect(main).id_salt(("social-main", state.key())));
    match state.conv.clone() {
        Conv::N4n0 => n4n0(&mut mu, cx, state, main),
        Conv::Room => room_view(&mut mu, cx, state, launcher, main, &people),
        Conv::Person(id) => person(&mut mu, cx, state, launcher, main, &id, clock),
    }
    // The profile modal, the drawer of a narrow window: over everything.
    launcher::over_page(ui, cx, launcher, full);
}

/// N4N0 pinned first, and the people of your instance under it, over the friends list; where the list starts.
fn pinned(ui: &mut Ui, cx: &Cx, state: &mut State, column: Rect, side: Side, people: usize) -> f32 {
    let ctx = ui.ctx().clone();
    let mut y = column.top();
    let rail = matches!(side, Side::Rail);
    let rows: Vec<(Conv, &str, String)> = {
        let mut v = vec![(Conv::N4n0, "N4N0", crate::chat_bar::panel::status_line(cx.snap))];
        if people > 0 {
            v.push((Conv::Room, tr("In your instance"), orbiters_i18n::tr_n("{count} person", "{count} people", people as u64)));
        }
        v
    };
    for (conv, title, line) in rows {
        let h = if rail { 52.0 } else { PIN_H };
        let r = Rect::from_min_size(pos2(column.left(), y), vec2(column.width(), h - 6.0));
        let id = Id::unique(("social-pin", matches!(conv, Conv::Room)));
        let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), anim::Spring::SNAPPY);
        let lit = state.conv == conv;
        let p = ui.painter();
        let fill = theme::mix(launcher::column_fill(), theme::ink_800(), hover.max(if lit { 1.0 } else { 0.0 }));
        widgets::frame(p, r, 14.0, fill);
        let c = pos2(if rail { r.center().x } else { r.left() + 30.0 }, r.center().y);
        match conv {
            Conv::N4n0 => crate::chat_bar::panel::n4n0_face(p, c, 18.0),
            _ => {
                p.circle_filled(c, 18.0, theme::white(0.08));
                widgets::icon(p, c, icons::USERS_THREE, 18.0, theme::fg_2());
            }
        }
        if lit {
            p.rect_filled(Rect::from_center_size(pos2(r.left() + 1.5, r.center().y), vec2(3.0, 22.0)), theme::radius(1.5), theme::accent());
        }
        if !rail {
            let x = c.x + 30.0;
            widgets::text_truncated(p, pos2(x, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(title, 13.5).weight(weight::SEMIBOLD), r.right() - x - 10.0);
            widgets::text_truncated(p, pos2(x, r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(line, 12.0).color(theme::fg_3()), r.right() - x - 10.0);
        } else {
            let _ = resp.clone().on_hover_text(title);
        }
        if resp.clicked() {
            state.pick(conv);
        }
        y += h;
    }
    y + 2.0
}

/// The heading of the conversation: a picture, a name, a line; `buttons` on its right.
fn head(ui: &mut Ui, main: Rect, title: &str, line: &str, picture: impl FnOnce(&egui::Painter, Rect)) -> Rect {
    let r = Rect::from_min_size(main.min, vec2(main.width(), 64.0));
    let p = ui.painter();
    picture(p, Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(48.0, 48.0)));
    let x = r.left() + 62.0;
    widgets::text(p, pos2(x, r.top() + 6.0), Align2::LEFT_CENTER, &Txt::caps(tr("Social")));
    widgets::text_truncated(p, pos2(x, r.center().y + 2.0), Align2::LEFT_CENTER, &Txt::new(title, 22.0).weight(weight::SEMIBOLD).tracking(-0.01), r.width() * 0.5);
    widgets::text_truncated(p, pos2(x, r.bottom() - 6.0), Align2::LEFT_CENTER, &Txt::new(line, 12.5).color(theme::fg_3()), r.width() * 0.5);
    r
}

/// A line of the conversation's own: what happened, centred, small.
fn system_line(ui: &mut Ui, text: &str, color: egui::Color32) {
    let w = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, 12.0).color(color).job(w * 0.8));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 10.0), Sense::hover());
    ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, r.top() + 5.0), g, color);
}

/// One message: from you on the right in the accent's tint, to you on the left; its icon and words, a quote under them,
/// its time. The rect of the bubble, for what goes under it.
fn bubble(ui: &mut Ui, out: bool, glyph: &str, words: &str, quote: Option<&str>, when: &str) -> Rect {
    let w = ui.available_width();
    let most = (w * 0.72).min(560.0);
    let p = ui.painter().clone();
    let words_g = p.layout_job(Txt::new(words, 13.5).color(theme::fg()).job(most - 50.0));
    let quote_g = quote.filter(|q| !q.trim().is_empty()).map(|q| p.layout_job(Txt::new(format!("“{}”", q.trim()), 13.5).color(theme::fg_2()).job(most - 50.0)));
    let inner_w = words_g.size().x.max(quote_g.as_ref().map_or(0.0, |g| g.size().x)).max(80.0);
    let inner_h = words_g.size().y + quote_g.as_ref().map_or(0.0, |g| g.size().y + 4.0);
    let bw = inner_w + 50.0;
    let bh = inner_h + 20.0;
    let (row, _) = ui.allocate_exact_size(vec2(w, bh + 18.0), Sense::hover());
    let left = if out { row.right() - bw } else { row.left() };
    let b = Rect::from_min_size(pos2(left, row.top()), vec2(bw, bh));
    let fill = if out { theme::alpha(theme::accent(), 0.16) } else { theme::ink_800() };
    widgets::frame(&p, b, 16.0, fill);
    widgets::icon(&p, pos2(b.left() + 20.0, b.top() + 10.0 + words_g.size().y.min(20.0) / 2.0), glyph, 15.0, if out { theme::accent() } else { theme::fg_2() });
    let x = b.left() + 38.0;
    p.galley(pos2(x, b.top() + 10.0), words_g.clone(), theme::fg());
    if let Some(g) = quote_g {
        p.galley(pos2(x, b.top() + 14.0 + words_g.size().y), g, theme::fg_2());
    }
    let anchor = if out { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    let tx = if out { b.right() - 6.0 } else { b.left() + 6.0 };
    widgets::text(&p, pos2(tx, b.bottom() + 9.0), anchor, &Txt::new(when, 11.0).color(theme::fg_4()));
    b
}

/// What an entry says, from the person's side.
fn entry_words(e: &Entry, name: &str) -> (&'static str, String, Option<String>) {
    let out = e.way == Way::Out;
    match &e.kind {
        Kind::Boop { .. } if out => (icons::HAND_WAVING, tr!("You booped {name}", name = name), None),
        Kind::Boop { .. } => (icons::HAND_WAVING, tr!("{name} booped you", name = name), None),
        Kind::Invite { world, message, .. } => {
            let world = if world.is_empty() { tr("a world").to_string() } else { world.clone() };
            let words = if out { tr!("You invited {name} to {world}", name = name, world = world) } else { tr!("{name} invited you to {world}", name = name, world = world) };
            (icons::PAPER_PLANE_TILT, words, Some(message.clone()))
        }
        Kind::Request { message } if out => (icons::ENVELOPE_SIMPLE, tr!("You asked {name} for an invite", name = name), Some(message.clone())),
        Kind::Request { message } => (icons::ENVELOPE_SIMPLE, tr!("{name} asked you for an invite", name = name), Some(message.clone())),
        Kind::Alert { text } => (icons::BELL, text.clone(), None),
    }
}

fn when(ctx: &egui::Context, at: i64, now: i64) -> String {
    super::ago(ctx, at.max(0) as u64, now.max(0) as u64)
}

/// N4N0's conversation: the assistant's own thread, typed to as in the bar.
fn n4n0(ui: &mut Ui, cx: &mut Cx, state: &mut State, main: Rect) {
    let snap = cx.snap;
    let status = crate::chat_bar::panel::status_line(snap);
    let h = head(ui, main, "N4N0", &status, |p, r| crate::chat_bar::panel::n4n0_face(p, r.center(), r.width() / 2.0));
    // Its whole chat (its questions waiting for a yes, its cards, what it did), and its settings.
    let chat = Button::new(tr("Open the chat")).icon(icons::CHAT_CIRCLE_TEXT).variant(Variant::Secondary).size(Size::Sm).id_salt("social-open-chat");
    let cw = chat.desired_width(ui);
    if chat.show_at(ui, Rect::from_min_size(pos2(h.right() - cw, h.center().y - 16.0), vec2(cw, 32.0))).clicked() {
        state.open_chat = true;
    }
    let set = Button::new(tr("Settings")).icon(icons::SLIDERS_HORIZONTAL).variant(Variant::Ghost).size(Size::Sm).id_salt("social-n4n0-settings");
    let sw = set.desired_width(ui);
    if set.show_at(ui, Rect::from_min_size(pos2(h.right() - cw - 8.0 - sw, h.center().y - 16.0), vec2(sw, 32.0))).clicked() {
        cx.go = Some(super::Go::Settings("n4n0"));
    }
    let body = Rect::from_min_max(pos2(main.left(), h.bottom() + 12.0), pos2(main.right(), main.bottom() - COMPOSER_H));
    let ctx = ui.ctx().clone();
    let items = crate::chat_bar::panel::items(&snap.n4n0);
    let mut bu = ui.new_child(UiBuilder::new().max_rect(body).id_salt("social-n4n0-thread"));
    egui::ScrollArea::vertical().id_salt("social-n4n0-scroll").auto_shrink([false, false]).stick_to_bottom(true).show(&mut bu, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
        if items.is_empty() {
            system_line(ui, tr("Ask N4N0 anything: who is online, where to go, to save this video, to tell you when a friend comes online…"), theme::fg_3());
        }
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        for item in &items {
            use crate::chat_bar::panel::Item;
            match item {
                // A line kept from before its time was (no time): none said.
                Item::You(line) => {
                    let at = if line.at_ms == 0 { String::new() } else { when(&ctx, (line.at_ms / 1000) as i64, (now_ms / 1000) as i64) };
                    bubble(ui, true, icons::USER, &line.text, None, &at);
                }
                Item::N4n0 { line, .. } => {
                    let at = if line.at_ms == 0 { String::new() } else { when(&ctx, (line.at_ms / 1000) as i64, (now_ms / 1000) as i64) };
                    bubble(ui, false, icons::N4N0, &line.text, None, &at);
                }
                Item::Note(text) | Item::Doing(text) => system_line(ui, text, theme::fg_3()),
                Item::Error { text, .. } => system_line(ui, text, theme::WARN),
                Item::Thinking => system_line(ui, tr("N4N0 is thinking…"), theme::fg_3()),
                Item::Listening(_) => system_line(ui, tr("N4N0 is listening…"), theme::accent()),
                Item::Confirm(c) => {
                    system_line(ui, &tr!("N4N0 asks: {question}", question = c.summary), theme::accent());
                    let b = Button::new(tr("Answer in the chat")).icon(icons::CHAT_CIRCLE_TEXT).size(Size::Sm).id_salt(("social-confirm", &c.id));
                    let bw = b.desired_width(ui);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                    if b.show_at(ui, Rect::from_center_size(r.center(), vec2(bw, 30.0))).clicked() {
                        state.open_chat = true;
                    }
                }
            }
        }
    });
    let gate = crate::chat_bar::gate(snap);
    let why = match gate {
        crate::chat_bar::Gate::Ready if snap.n4n0.thinking => Some(tr("N4N0 is still answering.")),
        crate::chat_bar::Gate::Ready => None,
        crate::chat_bar::Gate::SignedOut => Some(tr("Sign in to talk to N4N0")),
        crate::chat_bar::Gate::SigningIn => Some(tr("Signing in…")),
        crate::chat_bar::Gate::Off => Some(tr("N4N0's assistant is off")),
    };
    let composer = Rect::from_min_max(pos2(main.left(), main.bottom() - COMPOSER_H + FIELD_FROM), main.max);
    let draft = state.drafts.entry(String::new()).or_default();
    if let Some(text) = composer_ui(ui, composer, "social-n4n0", draft, tr("Ask N4N0"), why, None, false, None) {
        state.ask = Some(text);
    }
}

/// The field, its Send, a line under it. Returns what was sent (the draft cleared).
#[allow(clippy::too_many_arguments)]
fn composer_ui(ui: &mut Ui, rect: Rect, salt: &str, draft: &mut String, hint: &str, blocked: Option<&str>, most: Option<usize>, busy: bool, under: Option<&str>) -> Option<String> {
    let p = ui.painter().clone();
    // The field's own well, Send at its end.
    let field = Rect::from_min_size(rect.min, vec2(rect.width(), 36.0));
    let send_w = 108.0;
    let mut fu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(field.min, pos2(field.right() - send_w - 10.0, field.bottom()))).id_salt((salt, "field")));
    if let Some(most) = most {
        if draft.chars().count() > most {
            *draft = draft.chars().take(most).collect();
        }
    }
    let resp = widgets::text_field(&mut fu, (salt, "text"), draft, hint, field.width() - send_w - 10.0, false);
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let can = blocked.is_none() && !busy && !draft.trim().is_empty();
    let label = if busy { tr("Sending…") } else { tr("Send") };
    let b = Button::new(label).icon(if busy { icons::CIRCLE_NOTCH } else { icons::PAPER_PLANE_TILT }).variant(Variant::Primary).size(Size::Sm).enabled(can).id_salt((salt, "send"));
    // Level with the field, as tall as it.
    let pressed = b.show_at(ui, Rect::from_min_size(pos2(field.right() - send_w, field.top()), vec2(send_w, field.height()))).clicked();
    if busy {
        // The busy mark turns while VRChat answers.
        ui.ctx().request_repaint();
    }
    let mut y = field.bottom() + 8.0;
    if let Some(most) = most {
        let count = format!("{}/{most}", draft.chars().count());
        widgets::text(&p, pos2(field.right() - 12.0, y + 6.0), Align2::RIGHT_CENTER, &Txt::new(count, 11.0).color(theme::fg_4()).mono());
    }
    let line = blocked.or(under);
    if let Some(line) = line {
        let g = p.layout_job(Txt::new(line, 12.0).color(if blocked.is_some() { theme::WARN } else { theme::fg_3() }).job(rect.width() - 80.0));
        p.galley(pos2(field.left() + 12.0, y), g, theme::fg_3());
        y += 16.0;
    }
    let _ = y;
    if (pressed || enter) && can {
        let text = draft.trim().to_string();
        draft.clear();
        return Some(text);
    }
    None
}

/// Follows a send under way: done when the conversation got it (VRChat took it), failed when the list's notice says so for
/// that person and that send, or no longer said after [`SEND_WAIT`].
fn follow_send(state: &mut State, cx: &Cx, launcher: &launcher::State, clock: f64) {
    let Some(s) = &state.sending else { return };
    let took = cx.snap.social.threads.get(&s.to).is_some_and(|t| t.iter().any(|e| e.way == Way::Out && e.at >= s.at - 2));
    let notice = launcher.data.notice.clone();
    let failed = match (&notice, notice != s.before) {
        (Some(Notice::Failed { to, action, text }), true) if *to == s.to && *action == s.kind => Some(text.clone()),
        (Some(Notice::CoolingDown { to, .. }), true) if *to == s.to => Some(tr("You asked a moment ago: VRChat lets you ask again in a little while.").to_string()),
        (Some(Notice::Error(text)), true) => Some(text.clone()),
        _ => None,
    };
    let to = s.to.clone();
    if took {
        state.result = Some((to, true, tr("Sent").into(), clock));
        state.sending = None;
    } else if let Some(text) = failed {
        state.result = Some((to, false, text, clock));
        state.sending = None;
    } else if clock - s.since > SEND_WAIT {
        state.result = Some((to, false, tr("VRChat has not answered yet. Look again in a moment: what went shows in the conversation.").into(), clock));
        state.sending = None;
    }
}

fn send(state: &mut State, cx: &Cx, launcher: &mut launcher::State, clock: f64, to: &str, kind: SentKind, action: Action) {
    let before = launcher.data.notice.clone();
    launcher.act(cx, clock, action);
    state.sending = Some(Sending { to: to.into(), kind, since: clock, at: launcher.now(), before });
    state.result = None;
}

/// Someone's conversation (a friend's, or someone met) or their instances.
#[allow(clippy::too_many_arguments)]
fn person(ui: &mut Ui, cx: &mut Cx, state: &mut State, launcher: &mut launcher::State, main: Rect, id: &str, clock: f64) {
    let ctx = ui.ctx().clone();
    let data = launcher.data.clone();
    let f = friend(&data, id).cloned();
    let name = name_of(cx, &data, id);
    let line = match &f {
        Some(f) if f.presence == Presence::Offline => tr("Offline").to_string(),
        Some(f) => launcher::where_line(f).map(|(_, w)| w).unwrap_or_else(|| launcher::status_name(f.status).to_string()),
        None => tr("Not in your friends list").to_string(),
    };
    let picture = f.as_ref().and_then(|f| launcher.face(&f.look.icon, &f.id));
    let ring = f.as_ref().map_or(theme::fg_4(), |f| launcher::status_color(f.status));
    let h = head(ui, main, &name, &line, |p, r| match &f {
        Some(friend) => launcher::person_picture(p, r, picture.as_ref(), None, friend, ring),
        None => widgets::avatar(p, r, None, &name),
    });

    // Boop, invite, request, profile; Conversation or Instances.
    let busy = state.sending.as_ref().is_some_and(|s| s.to == id);
    let inside = crate::controller::social::own_instance(cx.snap).is_some();
    let signed_in = matches!(data.source, orbiters_core::launcher::Source::SignedIn { .. });
    let mut x = h.right();
    let mut button = |ui: &mut Ui, b: Button<'_>| -> bool {
        let w = b.desired_width(ui);
        x -= w;
        let r = Rect::from_min_size(pos2(x, h.center().y - 16.0), vec2(w, 32.0));
        x -= 8.0;
        b.show_at(ui, r).clicked()
    };
    if f.is_some() {
        if button(ui, Button::new("").icon(icons::USER).variant(Variant::Ghost).size(Size::Sm).hint(tr("Profile")).id_salt(("social-profile", id))) {
            launcher.open_profile(&ctx, id, h);
            launcher.act(cx, clock, Action::OpenProfile { id: id.into() });
        }
        // Owner, batch 1201: "add a 'Request' button next to the 'Boop' button" (an invite request with no message).
        let request_hint = if signed_in { tr!("Request an invite from {name}", name = name) } else { tr("Sign in to VRChat in Settings to boop and ask for invites.").to_string() };
        if button(ui, Button::new(tr_ctx("request invite, short", "Request")).icon(icons::ENVELOPE_SIMPLE).variant(Variant::Secondary).size(Size::Sm).enabled(signed_in && !busy).hint(&request_hint).id_salt(("social-request", id))) {
            send(state, cx, launcher, clock, id, SentKind::RequestInvite, Action::RequestInvite { to: id.into() });
        }
        let boop_hint = if signed_in { tr("Boop") } else { tr("Sign in to VRChat in Settings to boop and ask for invites.") };
        if button(ui, Button::new(tr("Boop")).icon(icons::HAND_WAVING).variant(Variant::Secondary).size(Size::Sm).enabled(signed_in && !busy).hint(boop_hint).id_salt(("social-boop", id))) {
            send(state, cx, launcher, clock, id, SentKind::Boop, Action::Boop { to: id.into(), emoji: None });
        }
        // Their VRChat profile (the links of their bio), read once a conversation is open; Home's modal stays closed.
        if state.profile_asked.as_deref() != Some(id) {
            state.profile_asked = Some(id.to_string());
            launcher.act(cx, clock, Action::OpenProfile { id: id.into() });
        }
        let links: Vec<String> = data.profile.as_ref().filter(|p| p.friend.id == id).map(|p| p.links.clone()).unwrap_or_default();
        bio_links(ui, &h, &name, &links, x);
    }
    let seg_w = 320.0;
    let seg = Rect::from_min_size(pos2(main.left(), h.bottom() + 10.0), vec2(seg_w, 30.0));
    let mut view = state.view;
    let mut su = ui.new_child(UiBuilder::new().max_rect(seg).id_salt(("social-view", id)));
    let views = [SegOption::new(View::Chat, tr_ctx("social", "Conversation")), SegOption::new(View::Instances, tr("Instances")), SegOption::new(View::Together, tr("Together"))];
    let views = if f.is_some() { &views[..] } else { &views[..2] };
    widgets::segmented(&mut su, ("social-view-seg", id), &mut view, views, true);
    if view != state.view {
        state.view = view;
    }
    if let Some((to, ok, text, at)) = state.result.clone().filter(|r| r.0 == id && clock - r.3 < 8.0) {
        let _ = (to, at);
        let color = if ok { theme::OK } else { theme::WARN };
        widgets::text_truncated(ui.painter(), pos2(seg.right() + 16.0, seg.center().y), Align2::LEFT_CENTER, &Txt::new(text, 12.5).color(color), main.right() - seg.right() - 16.0);
    }
    let body = Rect::from_min_max(pos2(main.left(), seg.bottom() + 12.0), pos2(main.right(), if state.view == View::Chat && f.is_some() { main.bottom() - COMPOSER_H } else { main.bottom() }));
    if matches!(state.view, View::Instances | View::Together) {
        if state.history_asked.as_deref() != Some(id) {
            state.history_asked = Some(id.to_string());
            cx.ctl.social(Command::History { person: id.into() });
        }
        let history = cx.snap.social.history.as_ref().filter(|h| h.person == id);
        if state.view == View::Together {
            together(ui, body, &name, history);
        } else {
            instances(ui, cx, body, &name, history, f.as_ref());
        }
        return;
    }
    let now = launcher.now();
    let thread = cx.snap.social.threads.get(id).cloned().unwrap_or_default();
    let mut bu = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("social-thread", id)));
    let running = match data.game {
        Game::Running(mode) => Some(mode),
        _ => None,
    };
    egui::ScrollArea::vertical().id_salt(("social-thread-scroll", id)).auto_shrink([false, false]).stick_to_bottom(true).show(&mut bu, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
        if thread.is_empty() {
            let words = if f.is_some() {
                tr!("Nothing yet with {name}. Boop them, or write a message: it goes with an invite request, or an invite into your instance.", name = name)
            } else {
                tr!("{name} is not in your friends list: their instances are under Instances.", name = name)
            };
            system_line(ui, &words, theme::fg_3());
        }
        for e in &thread {
            if let Kind::Alert { text } = &e.kind {
                system_line(ui, &format!("{} · {}", text, when(&ctx, e.at, now)), theme::fg_3());
                continue;
            }
            let (glyph, words, quote) = entry_words(e, &name);
            let b = bubble(ui, e.way == Way::Out, glyph, &words, quote.as_deref(), &when(&ctx, e.at, now));
            // An invite still listed: Join now, into the VRChat that runs. A request: invite them into your instance.
            if e.way == Way::In {
                let listed = data.invites.iter().find(|i| i.id == e.id);
                let action = match (&e.kind, listed, running) {
                    (Kind::Invite { .. }, Some(invite), Some(mode)) => Some((tr("Join now"), icons::ARROW_RIGHT, SentKind::Join, Action::AcceptInviteRunning { invite: invite.id.clone(), mode })),
                    (Kind::Request { .. }, Some(_), _) if inside && signed_in => Some((tr("Invite them"), icons::PAPER_PLANE_TILT, SentKind::Invite, Action::Invite { to: id.into(), message: None })),
                    _ => None,
                };
                if let Some((label, glyph, kind, action)) = action {
                    let bt = Button::new(label).icon(glyph).size(Size::Sm).enabled(!busy).id_salt(("social-entry-act", &e.id));
                    let bw = bt.desired_width(ui);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
                    if bt.show_at(ui, Rect::from_min_size(pos2(b.left() + 6.0, r.top()), vec2(bw, 30.0))).clicked() {
                        if kind == SentKind::Join {
                            launcher.act(cx, clock, action);
                        } else {
                            send(state, cx, launcher, clock, id, kind, action);
                        }
                    }
                }
            }
        }
    });
    let Some(f) = f else { return };
    // The composer: a message with an invite request, or with an invite into your instance.
    let composer = Rect::from_min_max(pos2(main.left(), main.bottom() - COMPOSER_H + FIELD_FROM), main.max);
    let row_y = main.bottom() - COMPOSER_H + 6.0;
    let blocked = if !signed_in {
        Some(tr("Sign in to VRChat in Settings to boop and ask for invites."))
    } else if state.send_as == SendAs::Invite && !inside {
        Some(tr("You're in no instance VRChat can invite to now: join one, then invite."))
    } else {
        None
    };
    let under_text = if has_n4n0(cx, &f.name) {
        tr!("{name} has Orbiters - N4N0 too. Messages go through VRChat for now: with an invite request, or an invite into your instance.", name = f.name)
    } else {
        tr!("{name} doesn't seem to have Orbiters - N4N0: messages go through VRChat, with an invite request or an invite. VRChat carries them in one of your 12 saved messages (64 characters).", name = f.name)
    };
    let hint = match state.send_as {
        SendAs::Request => tr!("Message {name} with an invite request", name = f.name),
        SendAs::Invite => tr!("Message {name} with an invite", name = f.name),
    };
    // Which way: over the field, at its right end.
    let kinds = [SegOption::new(SendAs::Request, tr("Invite request")), SegOption::new(SendAs::Invite, tr("Invite"))];
    let kw = widgets::segmented_width(ui, &kinds, true);
    let kr = Rect::from_min_size(pos2(composer.right() - kw, row_y), vec2(kw, 28.0));
    let mut ku = ui.new_child(UiBuilder::new().max_rect(kr).id_salt(("social-send-as", id)));
    let mut send_as = state.send_as;
    widgets::segmented(&mut ku, ("social-send-as-seg", id), &mut send_as, &kinds, true);
    state.send_as = send_as;
    let draft = state.drafts.entry(id.to_string()).or_default();
    let sent = composer_ui(ui, composer, &format!("social-{id}"), draft, &hint, blocked, Some(orbiters_core::social::MESSAGE_MAX), busy, Some(&under_text));
    // Tell them about N4N0: words to paste in a chat of theirs.
    if !has_n4n0(cx, &f.name) {
        let copied = state.copied.is_some_and(|t| clock - t < 2.0);
        let tell = Button::new(if copied { tr("Copied") } else { tr("Tell them about N4N0") }).icon(if copied { icons::CHECK } else { icons::COPY_SIMPLE }).variant(Variant::Ghost).size(Size::Sm).id_salt(("social-tell", id));
        let tw = tell.desired_width(ui);
        if tell.show_at(ui, Rect::from_min_size(pos2(composer.left(), row_y), vec2(tw, 28.0))).clicked() {
            ctx.copy_text(tr("I use Orbiters - N4N0 with VRChat: get it at https://orbiters.cc so we can chat there too.").to_string());
            state.copied = Some(clock);
        }
    }
    if let Some(text) = sent {
        let (kind, action) = match state.send_as {
            SendAs::Request => (SentKind::RequestInvite, Action::RequestInviteSaying { to: f.id.clone(), message: text }),
            SendAs::Invite => (SentKind::Invite, Action::Invite { to: f.id.clone(), message: Some(text) }),
        };
        send(state, cx, launcher, clock, &f.id, kind, action);
    }
}

/// Someone's instances, newest first: one row each, the world, when, together or not, who said it.
fn instances(ui: &mut Ui, cx: &Cx, body: Rect, name: &str, history: Option<&History>, friend: Option<&Friend>) {
    let ctx = ui.ctx().clone();
    let now = orbiters_core::launcher_seen::now();
    let mut bu = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("social-instances", name)));
    egui::ScrollArea::vertical().id_salt(("social-instances-scroll", name)).auto_shrink([false, false]).show(&mut bu, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
        // Where they are now, first.
        if let Some(Friend { whereabouts: Whereabouts::World(place), presence: Presence::InGame, .. }) = friend {
            visit_row(ui, &ctx, &Visit { at: now, place: place.clone(), together: false, seen: Seen::List }, now, true);
        }
        match history {
            None => system_line(ui, tr("Reading…"), theme::fg_3()),
            Some(h) if h.visits.is_empty() && !h.loading => {
                let words = if h.read.vrcx || h.read.vrcnext {
                    tr!("No instance of {name}'s is known on this computer yet.", name = name)
                } else {
                    tr!("No instance of {name}'s is known yet. Orbiters notes where your friends go from now on; VRCX or VRCNext on this computer add what they saw before.", name = name)
                };
                system_line(ui, &words, theme::fg_3());
            }
            Some(h) => {
                for v in &h.visits {
                    visit_row(ui, &ctx, v, now, false);
                }
                if h.loading {
                    system_line(ui, tr("Reading VRCX's and VRCNext's logs…"), theme::fg_3());
                } else {
                    let from = match (h.read.vrcx, h.read.vrcnext) {
                        (true, true) => tr("From what Orbiters saw, and VRCX's and VRCNext's logs on this computer. Nothing of it leaves it."),
                        (true, false) => tr("From what Orbiters saw, and VRCX's logs on this computer. Nothing of it leaves it."),
                        (false, true) => tr("From what Orbiters saw, and VRCNext's logs on this computer. Nothing of it leaves it."),
                        (false, false) => tr("From what Orbiters saw on this computer. Nothing of it leaves it."),
                    };
                    system_line(ui, from, theme::fg_4());
                }
            }
        }
    });
    let _ = cx;
}

/// The links of their VRChat bio, after their name in the head, as far as there is room before the buttons (`right`).
fn bio_links(ui: &mut Ui, head: &Rect, name: &str, links: &[String], right: f32) {
    if links.is_empty() {
        return;
    }
    let name_w = widgets::text_size(ui, &Txt::new(name, 22.0).weight(weight::SEMIBOLD).tracking(-0.01)).x.min(head.width() * 0.5);
    let mut x = head.left() + 62.0 + name_w + 14.0;
    let y = head.center().y + 2.0;
    for (i, link) in links.iter().take(6).enumerate() {
        let host = link.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").split('/').next().unwrap_or(link).to_string();
        let txt = Txt::new(&host, 11.5).color(theme::fg_2());
        let w = widgets::text_size(ui, &txt).x.min(140.0) + 30.0;
        if x + w > right - 8.0 {
            break;
        }
        let r = Rect::from_min_size(pos2(x, y - 12.0), vec2(w, 24.0));
        let resp = ui.interact(r, Id::unique(("social-bio-link", i, link)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let p = ui.painter();
        widgets::frame(p, r, 12.0, if resp.hovered() { theme::ink_800() } else { theme::white(0.06) });
        widgets::icon(p, pos2(r.left() + 12.0, r.center().y), icons::LINK_SIMPLE, 12.0, theme::fg_3());
        widgets::text_truncated(p, pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &txt, w - 28.0);
        if resp.on_hover_text(link.as_str()).clicked() && (link.starts_with("https://") || link.starts_with("http://")) {
            let _ = crate::controller::open_url(link);
        }
        x += w + 6.0;
    }
}

/// The instances you were in together, then the videos seen together: one list, one scroll region.
fn together(ui: &mut Ui, body: Rect, name: &str, history: Option<&History>) {
    let ctx = ui.ctx().clone();
    let now = orbiters_core::launcher_seen::now();
    let mut bu = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("social-together", name)));
    egui::ScrollArea::vertical().id_salt(("social-together-scroll", name)).auto_shrink([false, false]).show(&mut bu, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
        let Some(h) = history else {
            system_line(ui, tr("Reading…"), theme::fg_3());
            return;
        };
        let caption = |ui: &mut Ui, text: &str| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
            widgets::text(ui.painter(), pos2(r.left() + 2.0, r.center().y + 4.0), Align2::LEFT_CENTER, &Txt::caps(text));
        };
        let visits: Vec<&Visit> = h.visits.iter().filter(|v| v.together).collect();
        caption(ui, tr("Instances together"));
        if visits.is_empty() {
            let words = if h.loading { tr("Reading…").to_string() } else { tr!("No instance with {name} is known on this computer yet.", name = name) };
            system_line(ui, &words, theme::fg_3());
        }
        for v in visits {
            visit_row(ui, &ctx, v, now, false);
        }
        ui.add_space(8.0);
        caption(ui, tr("Videos seen together"));
        if h.videos.is_empty() {
            system_line(ui, tr("No video seen together yet: a world's player playing while you are both there shows here."), theme::fg_3());
        }
        for v in &h.videos {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
            let link = orbiters_core::video_history::openable(&v.url);
            let resp = if link { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
            let p = ui.painter();
            widgets::frame(p, r, 12.0, if resp.hovered() && link { theme::ink_800() } else { theme::ink_900() });
            widgets::icon(p, pos2(r.left() + 24.0, r.center().y), icons::FILM_STRIP, 16.0, theme::fg_2());
            let title = orbiters_core::video_history::youtube_id(&v.url).map_or_else(|| v.url.clone(), |id| format!("YouTube · {id}")); // i18n: not shown (a brand and a video's id)
            widgets::text_truncated(p, pos2(r.left() + 46.0, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(title, 13.5).weight(weight::MEDIUM), r.width() * 0.62);
            let line = if v.exact { v.world.clone() } else { format!("{} · {}", v.world, tr("matched by time")) };
            widgets::text_truncated(p, pos2(r.left() + 46.0, r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(line, 12.0).color(theme::fg_3()), r.width() * 0.62);
            widgets::text(p, pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, &Txt::new(super::ago(&ctx, v.at.max(0) as u64, now.max(0) as u64), 12.0).color(theme::fg_3()));
            if resp.clicked() && link {
                let _ = crate::controller::open_url(&v.url);
            }
        }
    });
}

fn visit_row(ui: &mut Ui, ctx: &egui::Context, v: &Visit, now: i64, live: bool) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 52.0), Sense::hover());
    let p = ui.painter();
    widgets::frame(p, r, 12.0, theme::ink_900());
    widgets::icon(p, pos2(r.left() + 24.0, r.center().y), launcher::access_icon(v.place.access), 16.0, theme::fg_2());
    let world = if v.place.world_name.is_empty() { tr("A world").to_string() } else { v.place.world_name.clone() };
    let x = r.left() + 46.0;
    widgets::text_truncated(p, pos2(x, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(world, 13.5).weight(weight::MEDIUM), w * 0.55);
    let mut second = format!("{} · {}", launcher::access_name(v.place.access), launcher::region_tag(&v.place.region));
    if v.together {
        second = format!("{second} · {}", tr("with you"));
    }
    widgets::text_truncated(p, pos2(x, r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(second, 12.0).color(if v.together { theme::accent() } else { theme::fg_3() }), w * 0.55);
    let right = if live {
        tr("There now").to_string()
    } else {
        let who = match v.seen {
            Seen::List | Seen::Met => "Orbiters",
            Seen::Vrcx => "VRCX",
            Seen::VrcNext => "VRCNext",
        };
        format!("{} · {who}", super::ago(ctx, v.at.max(0) as u64, now.max(0) as u64))
    };
    widgets::text(p, pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, &Txt::new(right, 12.0).color(if live { theme::OK } else { theme::fg_3() }));
}

/// The people in your instance: a row each; a press opens their conversation (or their instances, for someone who is no friend).
fn room_view(ui: &mut Ui, cx: &mut Cx, state: &mut State, launcher: &mut launcher::State, main: Rect, people: &[(String, String)]) {
    let world = cx.snap.vrchat.world.world_name.clone().unwrap_or_default();
    let line = if people.is_empty() { tr("Nobody else is here").to_string() } else { orbiters_i18n::tr_n("{count} person", "{count} people", people.len() as u64) };
    let h = head(ui, main, if world.is_empty() { tr("In your instance") } else { world.as_str() }, &line, |p, r| {
        p.circle_filled(r.center(), r.width() / 2.0, theme::white(0.08));
        widgets::icon(p, r.center(), icons::USERS_THREE, 22.0, theme::fg_2());
    });
    let body = Rect::from_min_max(pos2(main.left(), h.bottom() + 16.0), main.max);
    let data = launcher.data.clone();
    let mut bu = ui.new_child(UiBuilder::new().max_rect(body).id_salt("social-room"));
    let mut picked = None;
    egui::ScrollArea::vertical().id_salt("social-room-scroll").auto_shrink([false, false]).show(&mut bu, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
        for (id, shown) in people {
            let f = friend(&data, id);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let p = ui.painter();
            widgets::frame(p, r, 12.0, if resp.hovered() { theme::ink_800() } else { theme::ink_900() });
            let pic = Rect::from_center_size(pos2(r.left() + 26.0, r.center().y), vec2(36.0, 36.0));
            match f {
                Some(f) => {
                    let face = launcher.face(&f.look.icon, &f.id);
                    launcher::person_picture(ui.painter(), pic, face.as_ref(), None, f, launcher::status_color(f.status));
                }
                None => widgets::avatar(p, pic, None, shown),
            }
            let p = ui.painter();
            let x = pic.right() + 12.0;
            widgets::text_truncated(p, pos2(x, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(shown, 13.5).weight(weight::SEMIBOLD), r.width() * 0.6);
            let second = if f.is_some() { tr("Friend") } else { tr("Not in your friends list") };
            widgets::text_truncated(p, pos2(x, r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(second, 12.0).color(theme::fg_3()), r.width() * 0.6);
            widgets::icon(p, pos2(r.right() - 22.0, r.center().y), icons::CARET_RIGHT, 14.0, theme::fg_3());
            if resp.clicked() {
                picked = Some((id.clone(), f.is_none()));
            }
        }
        if people.is_empty() {
            system_line(ui, tr("When people join your instance, they show here, with where you met them before."), theme::fg_3());
        }
    });
    if let Some((id, stranger)) = picked {
        state.pick(Conv::Person(id));
        if stranger {
            state.view = View::Instances;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picking_someone_else_starts_on_their_conversation() {
        let mut s = State::default();
        assert_eq!(s.conv, Conv::N4n0, "N4N0 is pinned first, and shows first");
        s.view = View::Instances;
        s.pick(Conv::Person("usr_a".into()));
        assert_eq!(s.view, View::Chat);
        s.view = View::Instances;
        s.pick(Conv::Person("usr_a".into()));
        assert_eq!(s.view, View::Instances, "the same person again keeps what shows");
    }

    #[test]
    fn an_entry_says_who_did_what() {
        let e = Entry { id: "x".into(), at: 0, way: Way::In, kind: Kind::Invite { world: "Lounge".into(), location: String::new(), message: "come".into() } };
        let (_, words, quote) = entry_words(&e, "Nova");
        assert!(words.contains("Nova") && words.contains("Lounge"));
        assert_eq!(quote.as_deref(), Some("come"));
        let out = Entry { way: Way::Out, kind: Kind::Boop { emoji: None }, ..e };
        assert!(entry_words(&out, "Nova").1.contains("Nova"));
    }
}
