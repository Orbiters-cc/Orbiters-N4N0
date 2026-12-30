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

use orbiters_core::locks::Locked as _;
use super::launcher::{self, flying, Side};
use super::Cx;
use crate::controller::social::{Command, History};
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, Sense, Ui, UiBuilder};
use orbiters_core::launcher::{Action, Friend, Game, Notice, Presence, SentKind, Whereabouts};
use orbiters_core::social::{Entry, Kind, Seen, Visit, Way};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::shared::{self, Ground, Taking};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Size, Variant};
use orbiters_ui::{anim, icons};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The pinned rows over the friends list.
const PIN_H: f32 = 60.0;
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
    /// How a message to a friend goes (the composer's chip).
    way: super::social_composer::Way,
    /// The pictures waiting to go with a message, by conversation: paths on this computer, nothing read before Send.
    pictures: HashMap<String, Vec<std::path::PathBuf>>,
    /// The picker of the app's own pictures, while it is up.
    picker: Option<Picker>,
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
    /// The person chose how this conversation's messages go (else an Orbiters message when they can get one).
    way_chosen: bool,
    /// The conversation told read last, and how many it had unread then.
    read_told: Option<(String, usize)>,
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
            self.way_chosen = false;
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

    /// Screenshots: how a message goes.
    pub fn stand_in_composer(&mut self, way: super::social_composer::Way) {
        self.way = way;
        self.way_chosen = true;
    }

    /// Screenshots: a picture waiting to go to `to`.
    pub fn stand_in_picture(&mut self, to: &str, path: std::path::PathBuf) {
        self.pictures.entry(to.to_string()).or_default().push(path);
    }

    /// Screenshots: the picker up for `to`, listing `list`.
    pub fn stand_in_picker(&mut self, to: &str, list: Vec<(std::path::PathBuf, u64)>) {
        self.picker = Some(Picker { to: to.into(), origin: Rect::from_center_size(pos2(600.0, 700.0), vec2(40.0, 40.0)), list: Arc::new(Mutex::new(Some(list))) });
    }

    /// Screenshots: what the last send to `to` came to.
    pub fn stand_in_result(&mut self, to: &str, ok: bool, words: &str) {
        self.result = Some((to.into(), ok, words.into(), f64::MAX / 4.0));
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
    // Round 8: while this conversation is in front of the person (the window has the focus), its notifications make no
    // sound; said every two seconds.
    if let (Conv::Person(id), true) = (&state.conv, ctx.input(|i| i.focused)) {
        let asked = egui::Id::new("social-looking-said");
        let now = ctx.input(|i| i.time);
        if ctx.data(|d| d.get_temp::<f64>(asked)).is_none_or(|t| now - t >= 2.0 || now < t) {
            ctx.data_mut(|d| d.insert_temp(asked, now));
            cx.ctl.social_looking(Some(id.clone()));
        }
    }
    follow_send(state, cx, launcher, clock);
    // The top bar's field had the keyboard as Social opened: the composer here takes it, and the words typed when this is
    // N4N0's conversation too (the same one they were for); a friend's conversation leaves them in the top bar for later.
    if let Some(typed) = crate::chat_bar::take_handover(&ctx) {
        let salt = match &state.conv {
            Conv::N4n0 => {
                if !typed.trim().is_empty() {
                    state.drafts.insert(String::new(), typed);
                    crate::chat_bar::draft_taken(&ctx);
                }
                Some("social-n4n0".to_string())
            }
            Conv::Person(id) => Some(format!("social-{id}")),
            Conv::Room => None,
        };
        if let Some(salt) = salt {
            super::social_composer::focus(&ctx, &salt);
        }
    }

    let side = launcher::side(full.width());
    let column = Rect::from_min_max(pos2(full.right() - launcher::GAP - side.width(), full.top() + cx.top + 8.0), pos2(full.right() - launcher::GAP, full.bottom() - launcher::GAP));
    let main = Rect::from_min_max(pos2(full.left() + 32.0, full.top() + cx.top + 8.0), pos2(column.left() - launcher::GAP - 8.0, full.bottom() - launcher::GAP));

    // The pinned rows, then the list.
    let people = room(cx, me(&launcher.data));
    let list_top = pinned(ui, cx, state, column, side, people.len());
    let list = Rect::from_min_max(pos2(column.left(), list_top), column.max);
    if launcher.shown() {
        let (mut lu, list) = launcher::steady_column(ui, cx.visit, list);
        launcher::side_panel(&mut lu, cx, launcher, list, side);
    } else {
        let p = ui.painter();
        let _words = theme::wear(&orbiters_ui::surface::pane(p, list, 18.0, launcher::column_fill()).tokens());
        // VRCX, VRCX-0 and VRCNext run where VRChat runs as on Windows; a Mac has none of them (batch 1221 UI pass).
        let words = if orbiters_core::here::HERE.vrchat_runs {
            tr("Sign in to VRChat in Settings, or open VRCX, VRCX-0 or VRCNext, to see your friends here.")
        } else {
            tr("Sign in to VRChat in Settings to see your friends here.")
        };
        let words = Txt::new(words, 12.5).color(theme::fg_3());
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
        // N4N0's row is the top bar's field arrived here (owner, 2026-12-03): until it has, its place stays empty (the
        // travelling shape is drawn there instead, with this row's look).
        if conv == Conv::N4n0 {
            let lit = state.conv == conv;
            let fill = theme::mix(launcher::column_fill(), theme::ink_800(), if lit { 1.0 } else { 0.0 });
            crate::chat_bar::dock_at(&ctx, crate::chat_bar::DockRow { rect: r.translate(-super::page_motion(&ctx).shift), fill, lit });
            if !crate::chat_bar::docked(&ctx) {
                y += h;
                continue;
            }
            crate::chat_bar::row_drawn(&ctx);
        }
        let id = Id::unique(("social-pin", matches!(conv, Conv::Room)));
        let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), anim::Spring::SNAPPY);
        let lit = state.conv == conv;
        let p = ui.painter();
        let on = hover.max(if lit { 1.0 } else { 0.0 });
        let pane = orbiters_ui::surface::pane(p, r, 14.0, theme::mix(launcher::column_fill(), theme::ink_800(), on));
        if pane.is_glass() {
            widgets::frame(p, r, 14.0, pane.row(on));
        }
        let _words = theme::wear(&pane.tokens());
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
fn head(ui: &mut Ui, main: Rect, title: &str, line: &str, link: bool, whose: Option<&str>, picture: impl FnOnce(&mut Taking, &egui::Painter, Rect)) -> (Rect, Rect) {
    let r = Rect::from_min_size(main.min, vec2(main.width(), 56.0));
    let p = ui.painter();
    // (Their profile window opens from it.)
    let mut taking = whose.map_or_else(Taking::straight, |id| shared::source(p, Id::unique(("social-head", id)), Some(flying::who(id)), r));
    taking.ground(p, Ground { rect: r, radius: 14.0, fill: egui::Color32::TRANSPARENT, round: false }, |_| {});
    picture(&mut taking, p, Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(48.0, 48.0)));
    let x = r.left() + 62.0;
    taking.text(flying::NAME, p, pos2(x, r.center().y - 10.0), Align2::LEFT_CENTER, &Txt::new(title, 22.0).weight(weight::SEMIBOLD).tracking(-0.01), r.width() * 0.5);
    let ink = if link { theme::accent() } else { theme::fg_3() };
    let label = taking.text(flying::WHERE, p, pos2(x, r.center().y + 13.0), Align2::LEFT_CENTER, &Txt::new(line, 12.5).color(ink), r.width() * 0.5);
    taking.done(p);
    (r, label)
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
/// A picture a message carried, as its bubble shows it: its texture once read (`None` meanwhile: a quiet place for it).
pub struct Photo(pub Option<egui::TextureHandle>);

/// The room a bubble's picture takes, `most` wide at most.
fn photo_size(photo: &Photo, most: f32) -> egui::Vec2 {
    let w = most.min(240.0);
    match &photo.0 {
        Some(t) => {
            let s = t.size_vec2();
            let h = (w * s.y / s.x.max(1.0)).clamp(80.0, 240.0);
            vec2(w, h)
        }
        None => vec2(w, 135.0),
    }
}

/// [`bubble`] with what can be done with it: the copy button beside it while pointed at (the top bar's chat's), a right
/// press's menu (Copy, Report…), and its report's state under it.
#[allow(clippy::too_many_arguments)]
fn bubble_with(ui: &mut Ui, out: bool, glyph: &str, words: &str, quote: Option<&str>, when: &str, message: Option<&super::message_actions::Message>, snap: Option<&crate::state::Snapshot>, photo: Option<Photo>) -> Rect {
    let w = ui.available_width();
    let most = (w * 0.72).min(560.0);
    let p = ui.painter().clone();
    // An Orbiters message has no icon (batch 1204): its text alone, from the bubble's edge.
    let lead = if glyph.is_empty() { 16.0 } else { 38.0 };
    let pad = lead + 12.0;
    let words_g = p.layout_job(Txt::new(words, 13.5).color(theme::fg()).job(most - pad));
    let quote_g = quote.filter(|q| !q.trim().is_empty()).map(|q| p.layout_job(Txt::new(format!("“{}”", q.trim()), 13.5).color(theme::fg_2()).job(most - pad)));
    let shown = photo.as_ref().map(|ph| photo_size(ph, most - pad));
    let inner_w = words_g.size().x.max(quote_g.as_ref().map_or(0.0, |g| g.size().x)).max(shown.map_or(0.0, |s| s.x)).max(if glyph.is_empty() { 24.0 } else { 80.0 });
    let inner_h = words_g.size().y + quote_g.as_ref().map_or(0.0, |g| g.size().y + 4.0) + shown.map_or(0.0, |s| s.y + 8.0);
    let bw = inner_w + pad;
    let bh = inner_h + 20.0;
    let reported = message.zip(snap).is_some_and(|(m, s)| s.social.reports.contains_key(&m.key));
    let (row, row_resp) = ui.allocate_exact_size(vec2(w, bh + 18.0 + if reported { 16.0 } else { 0.0 }), Sense::hover());
    let left = if out { row.right() - bw } else { row.left() };
    let b = Rect::from_min_size(pos2(left, row.top()), vec2(bw, bh));
    let fill = if out { theme::alpha(theme::accent(), 0.16) } else { theme::ink_800() };
    widgets::frame(&p, b, 16.0, fill);
    if !glyph.is_empty() {
        widgets::icon(&p, pos2(b.left() + 20.0, b.top() + 10.0 + words_g.size().y.min(20.0) / 2.0), glyph, 15.0, if out { theme::accent() } else { theme::fg_2() });
    }
    let x = b.left() + lead;
    p.galley(pos2(x, b.top() + 10.0), words_g.clone(), theme::fg());
    let mut y = b.top() + 10.0 + words_g.size().y;
    if let Some(g) = quote_g {
        let gh = g.size().y;
        p.galley(pos2(x, y + 4.0), g, theme::fg_2());
        y += gh + 4.0;
    }
    // Its picture: someone else's is only shown, never opened or followed anywhere.
    if let (Some(ph), Some(s)) = (&photo, shown) {
        let r = Rect::from_min_size(pos2(x, y + 8.0), s);
        match &ph.0 {
            Some(t) => orbiters_ui::feedback::cover(&p, r, [10.0; 4], t, 1.0, 1.0),
            None => {
                p.rect_filled(r, theme::radius(10.0), theme::white(0.05));
                widgets::icon(&p, r.center(), icons::IMAGE, 20.0, theme::fg_4());
            }
        }
    }
    let anchor = if out { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    let tx = if out { b.right() - 6.0 } else { b.left() + 6.0 };
    widgets::text(&p, pos2(tx, b.bottom() + 9.0), anchor, &Txt::new(when, 11.0).color(theme::fg_4()));
    if let (Some(m), Some(snap)) = (message, snap) {
        // Copy beside it, on the side away from its edge, while pointed at: nothing moves when it shows.
        let at = if out { Rect::from_center_size(pos2(b.left() - 18.0, b.bottom() - 15.0), vec2(26.0, 26.0)) } else { Rect::from_center_size(pos2(b.right() + 18.0, b.bottom() - 15.0), vec2(26.0, 26.0)) };
        let near = ui.rect_contains_pointer(row);
        let copy_text = if m.text.is_empty() { words.to_string() } else { m.text.clone() };
        super::message_actions::copy_button(ui, super::message_actions::key_number(&m.key), &copy_text, at, near);
        let m2 = super::message_actions::Message { text: copy_text, ..m.clone() };
        super::message_actions::menu(ui, &row_resp, snap, &m2);
        super::message_actions::ack(ui, snap, &m.key, pos2(tx, b.bottom() + 24.0), anchor);
    }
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
        Kind::Request { message, .. } if out => (icons::ENVELOPE_SIMPLE, tr!("You asked {name} for an invite", name = name), Some(message.clone())),
        Kind::Request { message, .. } => (icons::ENVELOPE_SIMPLE, tr!("{name} asked you for an invite", name = name), Some(message.clone())),
        Kind::Alert { text } => (icons::BELL, text.clone(), None),
        // An Orbiters message (batch 1204): its text alone, without an icon: what VRChat carried has one and says how.
        Kind::Message { text } => ("", text.clone(), None),
    }
}

fn when(ctx: &egui::Context, at: i64, now: i64) -> String {
    super::ago(ctx, at.max(0) as u64, now.max(0) as u64)
}

/// N4N0's conversation: the assistant's own thread, typed to as in the bar.
fn n4n0(ui: &mut Ui, cx: &mut Cx, state: &mut State, main: Rect) {
    let snap = cx.snap;
    let status = crate::chat_bar::panel::status_line(snap);
    let (h, _) = head(ui, main, "N4N0", &status, false, None, |_, p, r| crate::chat_bar::panel::n4n0_face(p, r.center(), r.width() / 2.0));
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
    let body = Rect::from_min_max(pos2(main.left(), h.bottom() + 12.0), pos2(main.right(), main.bottom() - super::social_composer::height() - 6.0));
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
                    let m = n4n0_message(&items, line, true);
                    bubble_with(ui, true, icons::USER, &line.text, None, &at, Some(&m), Some(snap), None);
                }
                Item::N4n0 { line, .. } => {
                    let at = if line.at_ms == 0 { String::new() } else { when(&ctx, (line.at_ms / 1000) as i64, (now_ms / 1000) as i64) };
                    let m = n4n0_message(&items, line, false);
                    bubble_with(ui, false, icons::N4N0, &line.text, None, &at, Some(&m), Some(snap), None);
                }
                Item::Note(text) | Item::Doing(text) => system_line(ui, text, theme::fg_3()),
                Item::Error { text, .. } => system_line(ui, text, theme::WARN),
                Item::Thinking => system_line(ui, tr("N4N0 is thinking…"), theme::fg_3()),
                Item::Listening(hearing, _, silent) => {
                    use orbiters_n4n0::status::Hearing;
                    match hearing {
                        Hearing::Starting | Hearing::Opening => system_line(ui, tr("Getting ready to listen…"), theme::fg_3()),
                        Hearing::Silent => system_line(ui, &tr!("N4N0 hears nothing from {microphone}", microphone = silent.unwrap_or_default()), theme::WARN),
                        Hearing::Open => system_line(ui, tr("N4N0 is listening…"), theme::accent()),
                    }
                }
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
    let composer = Rect::from_min_max(pos2(main.left(), main.bottom() - super::social_composer::height()), main.max);
    let props = super::social_composer::Props {
        salt: "social-n4n0".into(),
        placeholder: tr("Ask N4N0 anything").into(),
        blocked: why.map(str::to_string),
        explain: Some(tr("N4N0 answers here and in the top bar's chat.").into()),
        ..Default::default()
    };
    let draft = state.drafts.entry(String::new()).or_default();
    let mut way = super::social_composer::Way::Request;
    if let Some((_, text)) = super::social_composer::show(ui, composer, &props, draft, &mut way, &mut Vec::new()).send {
        state.ask = Some(text);
    }
    super::message_actions::ask_open(ui.ctx(), cx.ctl, cx.snap.n4n0.account_epoch);
}

/// An N4N0 line as a message of its conversation (copied; an answer reported as feedback, with a few lines around it).
fn n4n0_message(items: &[crate::chat_bar::panel::Item<'_>], line: &orbiters_n4n0::status::N4n0Line, own: bool) -> super::message_actions::Message {
    use crate::chat_bar::panel::Item;
    use crate::parts::social::{Party, ReportKind, ReportLine};
    let lines: Vec<(&orbiters_n4n0::status::N4n0Line, Party)> = items
        .iter()
        .filter_map(|i| match i {
            Item::You(l) => Some((*l, Party::You)),
            Item::N4n0 { line, .. } => Some((*line, Party::N4n0)),
            _ => None,
        })
        .collect();
    let at = lines.iter().position(|(l, _)| l.at_ms == line.at_ms && l.text == line.text).unwrap_or(0);
    let around = lines.iter().enumerate().filter(|(i, _)| *i != at && i.abs_diff(at) <= 3).map(|(_, (l, who))| ReportLine { from: *who, text: l.text.clone(), at: (l.at_ms / 1000) as i64 }).collect();
    super::message_actions::Message {
        key: super::message_actions::answer_id(line.at_ms),
        kind: ReportKind::Answer,
        from: super::message_actions::answer_id(line.at_ms),
        from_name: "N4N0".into(),
        text: line.text.clone(),
        at: (line.at_ms / 1000) as i64,
        around,
        own,
    }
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
        None => launcher.not_listed(id).to_string(),
    };
    let picture = f.as_ref().and_then(|f| launcher.face(&f.look.icon, &f.id));
    let ring = f.as_ref().map_or(theme::fg_4(), |f| launcher::status_color(f.status));
    let (h, label) = head(ui, main, &name, &line, f.as_ref().and_then(crate::shared_marks::friend_world).is_some(), Some(id), |taking, p, r| match &f {
        Some(friend) => flying::person(taking, p, r, picture.as_ref(), None, friend, ring),
        None => {
            taking.part(flying::FACE, p, |p| {
                widgets::avatar(p, r, None, &name);
                r
            });
        }
    });

    if let Some(friend) = &f {
        launcher::world_link(ui, cx, friend, label, "conversation");
    }

    // Orbiters messages (batch 1204): whether this friend can get them now, and whether theirs are muted here.
    let orb = cx.snap.social.orbiters.clone();
    let reachable = f.is_some() && orb.open && orb.reachable.contains(id);
    let muted = orb.muted.contains(id);

    // Boop, invite, request, profile; Conversation or Instances.
    let busy = state.sending.as_ref().is_some_and(|s| s.to == id);
    let inside = crate::controller::social::own_instance(cx.snap).is_some();
    let signed_in = matches!(data.source, orbiters_core::launcher::Source::SignedIn { .. }) && !data.elsewhere;
    let no_sending = if data.elsewhere { data.elsewhere_why() } else { tr("Sign in to VRChat in Settings to boop and ask for invites.") };
    let mut x = h.right();
    // Their link, name and ID (batch 1205): the rightmost of the head's buttons.
    let copy_target = super::copy_menu::Target::user(id, &name);
    if !super::copy_menu::picks(&copy_target).is_empty() {
        x -= 32.0;
        super::copy_menu::button(ui, ("social-copy", id), Rect::from_min_size(pos2(x, h.center().y - 16.0), vec2(32.0, 32.0)), &copy_target);
        x -= 8.0;
    }
    let mut button = |ui: &mut Ui, b: Button<'_>| -> bool {
        let w = b.desired_width(ui);
        x -= w;
        let r = Rect::from_min_size(pos2(x, h.center().y - 16.0), vec2(w, 32.0));
        x -= 8.0;
        b.show_at(ui, r).clicked()
    };
    if button(ui, Button::new("").icon(icons::USER).variant(Variant::Ghost).size(Size::Sm).hint(tr("Profile")).id_salt(("social-profile", id))) {
        launcher.open_person(&ctx, cx, id, &name, h);
    }
    if f.is_some() {
        // Their Orbiters messages muted on this computer (they are dropped as they come), or not any more.
        if orb.open && (reachable || muted) {
            let hint = if muted { tr!("Show {name}'s Orbiters messages again", name = name) } else { tr!("Mute {name}'s Orbiters messages", name = name) };
            let variant = if muted { Variant::Secondary } else { Variant::Ghost };
            if button(ui, Button::new("").icon(icons::EYE_SLASH).variant(variant).size(Size::Sm).hint(&hint).id_salt(("social-mute", id))) {
                cx.ctl.social(Command::Mute { person: id.into(), on: !muted });
            }
        }
        // Owner, batch 1201: "add a 'Request' button next to the 'Boop' button" (an invite request with no message).
        let request_hint = if signed_in { tr!("Request an invite from {name}", name = name) } else { no_sending.to_string() };
        if button(ui, Button::new(tr_ctx("request invite, short", "Request")).icon(icons::ENVELOPE_SIMPLE).variant(Variant::Secondary).size(Size::Sm).enabled(signed_in && !busy).hint(&request_hint).id_salt(("social-request", id))) {
            send(state, cx, launcher, clock, id, SentKind::RequestInvite, Action::RequestInvite { to: id.into() });
        }
        let boop_hint = if signed_in { tr("Boop") } else { no_sending };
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
    // "Want to play with you" (batch 1211): shown on the right under the head buttons, ONLY when eligible.
    let play_intents = cx.snap.social.play_intents.clone();
    if f.is_some() && play_intents.is_eligible(id) {
        let now_ts = launcher.now();
        let brightness = play_intents.sent_to(id, now_ts).map_or(0.0, |(_, b)| b);
        let active = brightness > 0.0;
        let pi_busy = play_intents.busy.as_deref() == Some(id);
        let max_w = (main.right() - seg.right() - 12.0).max(0.0);
        let want_w = crate::play_intent_ui::desktop_button_width(ui, active).min(max_w);
        if want_w >= 140.0 {
            let btn_rect = Rect::from_min_size(pos2(main.right() - want_w, seg.top() - 2.0), vec2(want_w, 34.0));
            match crate::play_intent_ui::desktop_button(ui, btn_rect, ("social", id), brightness, pi_busy, clock, cx.snap.settings.reduce_motion) {
                crate::play_intent_ui::ButtonAction::SetOrRefresh => {
                    cx.ctl.social(Command::PlayIntentSet { to: id.into(), epoch: cx.snap.n4n0.account_epoch });
                }
                crate::play_intent_ui::ButtonAction::Stop => {
                    cx.ctl.social(Command::PlayIntentStop { to: id.into(), epoch: cx.snap.n4n0.account_epoch });
                }
                crate::play_intent_ui::ButtonAction::None => {}
            }
        }
    }
    // What the last send came to is said under the composer.
    let body = Rect::from_min_max(pos2(main.left(), seg.bottom() + 12.0), pos2(main.right(), if state.view == View::Chat && f.is_some() { main.bottom() - super::social_composer::height() - 6.0 } else { main.bottom() }));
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
    // What came in through Orbiters is read once its conversation shows.
    let unread = cx.snap.social.unread.get(id).copied().unwrap_or(0);
    if unread == 0 && state.read_told.as_ref().is_some_and(|(p, _)| p == id) {
        // Seen: the next one, even a single one again, is told read too (review 1204).
        state.read_told = None;
    }
    if unread > 0 && state.read_told.as_ref() != Some(&(id.to_string(), unread)) {
        state.read_told = Some((id.to_string(), unread));
        cx.ctl.social(Command::Read { person: id.into() });
    }
    let pending: Vec<crate::parts::social::Pending> = orb.pending.iter().filter(|p| p.to == id).cloned().collect();
    let mut bu = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("social-thread", id)));
    let running = match data.game {
        Game::Running(mode) => Some(mode),
        _ => None,
    };
    egui::ScrollArea::vertical().id_salt(("social-thread-scroll", id)).auto_shrink([false, false]).stick_to_bottom(true).show(&mut bu, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
        // (Nothing to say of a friend nobody here can name yet: they are no stranger.)
        if thread.is_empty() && pending.is_empty() && (f.is_some() || !data.is_friend(id)) {
            let words = if reachable {
                tr!("Nothing yet with {name}. What you write goes through Orbiters, end-to-end encrypted.", name = name)
            } else if f.is_some() {
                tr!("Nothing yet with {name}. Boop them, or write a message: it goes with an invite request, or an invite into your instance.", name = name)
            } else if launcher.coming() {
                launcher.not_listed(id).to_string()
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
            let m = entry_message(&thread, e, id, &name);
            // A picture it carried: theirs from VRChat's servers (as faces are read), yours from the copy kept here.
            let photo = photo_of(e).map(|at| Photo(if at.starts_with("https://") { launcher.picture(at) } else { launcher.local_picture(std::path::Path::new(at), 480) }));
            let b = bubble_with(ui, e.way == Way::Out, glyph, &words, quote.as_deref(), &when(&ctx, e.at, now), Some(&m), Some(cx.snap), photo);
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
        // Orbiters messages on their way, or not sent: why, Retry (the same message, never twice) and Discard.
        for pend in &pending {
            let state_word = if pend.failed.is_some() { tr("Not sent") } else { tr("Sending…") };
            let b = bubble_with(ui, true, "", &pend.text, None, state_word, None, None, None);
            if let Some(why) = &pend.failed {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                let mut right = b.right();
                let discard = Button::new(tr("Discard")).variant(Variant::Ghost).size(Size::Sm).id_salt(("orb-discard", &pend.op));
                let dw = discard.desired_width(ui);
                if discard.show_at(ui, Rect::from_min_size(pos2(right - dw, r.top()), vec2(dw, 30.0))).clicked() {
                    cx.ctl.social(Command::Discard { op: pend.op.clone() });
                }
                right -= dw + 6.0;
                let retry = Button::new(tr("Retry")).icon(icons::ARROW_CLOCKWISE).size(Size::Sm).id_salt(("orb-retry", &pend.op));
                let rw = retry.desired_width(ui);
                if retry.show_at(ui, Rect::from_min_size(pos2(right - rw, r.top()), vec2(rw, 30.0))).clicked() {
                    cx.ctl.social(Command::Retry { op: pend.op.clone() });
                }
                right -= rw + 12.0;
                let room = (right - r.left()).max(40.0);
                let txt = Txt::new(why.clone(), 12.0).color(theme::WARN);
                let whole = widgets::text_size(ui, &txt).x <= room;
                widgets::text_truncated(ui.painter(), pos2(right, r.top() + 15.0), Align2::RIGHT_CENTER, &txt, room);
                if !whole {
                    ui.interact(Rect::from_min_max(pos2(r.left(), r.top()), pos2(right, r.bottom())), Id::unique(("orb-why", &pend.op)), Sense::hover()).on_hover_text(why);
                }
            }
        }
    });
    let Some(f) = f else { return };
    // The composer (round 3): one bar, the way a message goes chosen inside it, a picture with it (VRChat Plus).
    let composer = Rect::from_min_max(pos2(main.left(), main.bottom() - super::social_composer::height()), main.max);
    let plus = data.me.as_ref().is_some_and(|me| me.look.supporter);
    let chosen_now = state.pictures.get(id).cloned().unwrap_or_default();
    let thumbs = chosen_now.iter().map(|p| launcher.local_picture(p, 160)).collect();
    let pictures = super::social_composer::Pictures { why_not: (!plus).then(|| tr("Sending a picture with an invite needs VRChat Plus.").to_string()), thumbs };
    // An Orbiters message when they can get one, unless the person chose otherwise here; never when they cannot.
    use super::social_composer::Way as CW;
    // A message being written stays one when they stop being reachable meanwhile: never cut to VRChat's 64 characters behind
    // the person's back (sent, it is not sent, with why, and their words stay); the person changes the way themself (review 1204).
    let writing = state.way == CW::Message && state.drafts.get(id).is_some_and(|d| !d.trim().is_empty());
    if !state.way_chosen && !writing {
        state.way = if reachable { CW::Message } else { CW::Request };
    }
    if state.way == CW::Message && !reachable && !writing {
        state.way = CW::Request;
    }
    let way = state.way;
    let failed = state.result.as_ref().filter(|r| r.0 == id && !r.1 && clock - r.3 < 8.0).map(|r| r.2.clone());
    let done = state.result.as_ref().filter(|r| r.0 == id && r.1 && clock - r.3 < 4.0).map(|r| r.2.clone());
    let world = cx.snap.vrchat.world.world_name.clone().unwrap_or_default();
    let props = super::social_composer::Props {
        salt: format!("social-{id}"),
        placeholder: match way {
            super::social_composer::Way::Boop => tr!("Send {name} a boop", name = f.name),
            _ => tr!("Message {name}", name = f.name),
        },
        ways: Some(super::social_composer::Ways { invite: inside, orbiters: orb.open.then_some(reachable) }),
        most: Some(if way == CW::Message { crate::parts::social::ORBITERS_TEXT_MAX } else { orbiters_core::social::MESSAGE_MAX }),
        blocked: (!signed_in && way != CW::Message).then(|| no_sending.to_string()),
        busy,
        done,
        failed,
        explain: Some(match way {
            super::social_composer::Way::Request => tr("Goes with an invite request. VRChat carries it in one of your 12 saved messages: 64 characters.").to_string(),
            super::social_composer::Way::Invite if world.is_empty() => tr("Goes with an invite into your instance. VRChat carries it in one of your 12 saved messages: 64 characters.").to_string(),
            super::social_composer::Way::Invite => tr!("Goes with an invite into {world}. VRChat carries it in one of your 12 saved messages: 64 characters.", world = world),
            super::social_composer::Way::Boop => tr!("{name} gets a boop in VRChat.", name = f.name),
            super::social_composer::Way::Message => tr("Goes through Orbiters to their N4N0, end-to-end encrypted. Text only.").to_string(),
        }),
        idle: Some(match (&orb.problem, orb.open, reachable, way) {
            (Some(problem), true, _, _) => problem.clone(),
            (_, true, true, CW::Message) => tr!("{name} has N4N0 too: messages go through Orbiters, end-to-end encrypted.", name = f.name),
            (_, true, false, _) => tr!("{name} can't get Orbiters messages yet: messages go through VRChat.", name = f.name),
            _ if has_n4n0(cx, &f.name) && !orb.open => tr!("{name} has Orbiters - N4N0 too. Messages go through VRChat for now.", name = f.name),
            _ => tr("Messages go through VRChat.").to_string(),
        }),
        // Not to an organisation's or a bot's account (batch 1205).
        aside: (!reachable && !has_n4n0(cx, &f.name) && !orbiters_core::service_accounts::is_service(id)).then(|| if state.copied.is_some_and(|t| clock - t < 2.0) { tr("Copied").to_string() } else { tr("Tell them about N4N0").to_string() }),
        pictures: Some(pictures),
    };
    let draft = state.drafts.entry(id.to_string()).or_default();
    let mut way = state.way;
    let mut chosen = state.pictures.remove(id).unwrap_or_default();
    let out = super::social_composer::show(ui, composer, &props, draft, &mut way, &mut chosen);
    if way != state.way {
        state.way_chosen = true;
    }
    state.way = way;
    let salt = props.salt.clone();
    let can_add = |chosen: &Vec<std::path::PathBuf>| super::social_composer::can_add(props.pictures.as_ref(), way, chosen.len());
    let pending = crate::controller::invite_picture::pending_dir();
    for gone in &out.removed {
        // Only a picture pasted here is deleted; a file of the person's is only let go of.
        if crate::controller::invite_picture::is_pending(&pending, gone) {
            let _ = std::fs::remove_file(gone);
        }
    }
    let add = |chosen: &mut Vec<std::path::PathBuf>, path: Option<std::path::PathBuf>| match (path, can_add(chosen)) {
        (Some(path), Ok(())) => chosen.push(path),
        (Some(_), Err(why)) if !why.is_empty() => super::social_composer::hint(&ctx, &salt, why),
        _ => {}
    };
    if let Some(image) = &out.pasted {
        let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
        let [w, h] = image.size;
        add(&mut chosen, crate::controller::invite_picture::save_pending(&pending, w as u32, h as u32, rgba));
    }
    // A picture file dropped on the window while this conversation shows.
    let rule = crate::controller::invite_picture::PickRule { send: super::social_composer::send_kind(way), vrchat_plus: plus, friend_has_orbiters: reachable };
    let dropped = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| is_picture_file(p)));
    if dropped.is_some() && props.blocked.is_none() {
        add(&mut chosen, dropped);
    }
    if state.picker.as_ref().is_some_and(|p| p.to == id)
        && crate::controller::invite_picture::can_attach_picture(rule.send, rule.vrchat_plus, rule.friend_has_orbiters).is_err()
    {
        state.picker = None;
    }
    match out.pick {
        Some(super::social_composer::Source::File) => {
            let picked = rfd::FileDialog::new().set_title(tr("Choose a picture")).add_filter(tr("Pictures"), &crate::controller::invite_picture::KINDS).pick_file();
            if let Some(path) = picked {
                match crate::controller::invite_picture::can_send_item(rule.send, rule.vrchat_plus, rule.friend_has_orbiters, crate::controller::invite_picture::ItemKind::FlatPhoto(&path)) {
                    Ok(()) => add(&mut chosen, Some(path)),
                    Err(d) => super::social_composer::hint(&ctx, &salt, crate::controller::invite_picture::denied_text(d)),
                }
            }
        }
        Some(super::social_composer::Source::Gallery) => state.picker = Some(Picker::open(&ctx, id, composer, cx.snap.settings.sessions_dir.clone(), cx.snap.settings.picture_folders.clone(), rule)),
        None => {}
    }
    if let Some(path) = picker(&ctx, state, launcher, id) {
        add(&mut chosen, Some(path));
    }
    if out.aside {
        ctx.copy_text(tr("I use Orbiters - N4N0 with VRChat: get it at https://orbiters.cc so we can chat there too.").to_string());
        state.copied = Some(clock);
    }
    // What goes with the message: the picture chosen (one, as VRChat takes it), unless it is a boop.
    let picture = (way.pictures() > 0).then(|| chosen.first().cloned()).flatten();
    let sending = out.send.is_some();
    if !(sending && picture.is_some()) {
        state.pictures.insert(id.to_string(), chosen);
    }
    if let Some((way, text)) = out.send {
        use super::social_composer::Way as W;
        if way == W::Message {
            // Through Orbiters (batch 1204): it shows at once as on its way; the service sends it.
            cx.ctl.social(Command::Message { to: f.id.clone(), text, op: crate::controller::social_seal::new_op(), epoch: cx.snap.n4n0.account_epoch });
            super::message_actions::ask_open(ui.ctx(), cx.ctl, cx.snap.n4n0.account_epoch);
            return;
        }
        let (kind, action) = match (way, picture) {
            (W::Request | W::Invite, Some(picture)) => {
                let invite = way == W::Invite;
                let kind = if invite { SentKind::Invite } else { SentKind::RequestInvite };
                (kind, Action::InviteWithPicture { to: f.id.clone(), invite, message: (!text.is_empty()).then_some(text), picture })
            }
            (W::Request, None) if text.is_empty() => (SentKind::RequestInvite, Action::RequestInvite { to: f.id.clone() }),
            (W::Request, None) => (SentKind::RequestInvite, Action::RequestInviteSaying { to: f.id.clone(), message: text }),
            (W::Invite, None) => (SentKind::Invite, Action::Invite { to: f.id.clone(), message: (!text.is_empty()).then_some(text) }),
            (W::Boop | W::Message, _) => (SentKind::Boop, Action::Boop { to: f.id.clone(), emoji: None }),
        };
        send(state, cx, launcher, clock, &f.id, kind, action);
    }
    super::message_actions::ask_open(ui.ctx(), cx.ctl, cx.snap.n4n0.account_epoch);
}

/// The picture an entry carried: VRChat's address of it, or the path of the copy sent.
fn photo_of(e: &Entry) -> Option<&str> {
    match &e.kind {
        Kind::Invite { photo, .. } | Kind::Request { photo, .. } => photo.as_deref().filter(|p| !p.is_empty()),
        _ => None,
    }
}

/// A file that can be sent as a picture, by its name.
fn is_picture_file(path: &std::path::Path) -> bool {
    crate::controller::invite_picture::is_supported_file(path)
}

/// Filters gallery worlds down to the newest sendable pictures under `rule` (one shared rule for picker & send).
fn pickable_shots(worlds: Vec<crate::worlds::VisitedWorld>, rule: crate::controller::invite_picture::PickRule) -> Vec<(std::path::PathBuf, u64)> {
    use crate::controller::invite_picture::{can_send_item, ItemKind};
    let mut shots: Vec<(std::path::PathBuf, u64, u64)> = worlds
        .into_iter()
        .flat_map(|w| w.shots)
        .filter(|s| can_send_item(rule.send, rule.vrchat_plus, rule.friend_has_orbiters, ItemKind::FlatPhoto(&s.path)).is_ok())
        .map(|s| (s.path, s.size, s.info.taken))
        .collect();
    shots.sort_by_key(|s| std::cmp::Reverse(s.2));
    shots.truncate(PICKER_MOST);
    shots.into_iter().map(|(p, size, _)| (p, size)).collect()
}

/// The picker of the app's own pictures: only pictures valid to send for the current recipient and send kind,
/// read on a thread when it opens.
pub struct Picker {
    to: String,
    origin: Rect,
    list: Arc<Mutex<Option<Vec<(std::path::PathBuf, u64)>>>>,
}

/// How many of the newest pictures the picker offers.
const PICKER_MOST: usize = 24;

impl Picker {
    /// Opens for `to`, reading the pictures of the folders the state says (the window never reads the settings file).
    fn open(ctx: &egui::Context, to: &str, origin: Rect, sessions: std::path::PathBuf, folders: Vec<std::path::PathBuf>, rule: crate::controller::invite_picture::PickRule) -> Self {
        let list = Arc::new(Mutex::new(None));
        let (fill, ctx) = (list.clone(), ctx.clone());
        // Counted as the window's work while it reads (`crate::window_rest`).
        let working = super::Working::begin();
        std::thread::Builder::new()
            .name("social-picker".into())
            .spawn(move || {
                let _working = working;
                let shots = pickable_shots(crate::worlds::load_gallery(&sessions, &folders), rule);
                *fill.locked() = Some(shots);
                ctx.request_repaint();
            })
            .ok();
        Picker { to: to.into(), origin, list }
    }
}

/// The picker, while it is up for `to`: the picture chosen in it, once.
fn picker(ctx: &egui::Context, state: &mut State, launcher: &mut launcher::State, to: &str) -> Option<std::path::PathBuf> {
    use orbiters_ui::dialog::{self, Dialog, Part};
    let p = state.picker.as_ref().filter(|p| p.to == to)?;
    let list = p.list.locked().clone();
    let id = Id::unique(("social-picker", to));
    let mut chosen = None;
    let response = Dialog::new(id, p.origin, tr("Choose a picture")).glyph(icons::IMAGES).subtitle(tr("Your newest VRChat pictures, from Photos & captures")).width(660.0).show(ctx, |ui, part| {
        if !matches!(part, Part::Body) {
            return;
        }
        match &list {
            None => system_line(ui, tr("Looking for your pictures…"), theme::fg_3()),
            Some(list) if list.is_empty() => system_line(ui, tr("No VRChat pictures here yet. Choose a file instead, or paste or drop one."), theme::fg_3()),
            Some(list) => {
                let cols = 4usize;
                let gap = 10.0;
                let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
                let h = (w * 9.0 / 16.0).round();
                for row in list.chunks(cols) {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                    for (i, (path, size)) in row.iter().enumerate() {
                        let cell = Rect::from_min_size(pos2(r.left() + i as f32 * (w + gap), r.top()), vec2(w, h));
                        let resp = ui.interact(cell, id.with(("cell", path)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                        let hover = anim::toggle(ui.ctx(), id.with(("hover", path)), resp.hovered(), anim::Spring::SNAPPY);
                        let tex = launcher.local_picture(path, 320).or_else(|| {
                            let _ = size;
                            None
                        });
                        match tex {
                            Some(t) => orbiters_ui::feedback::cover(ui.painter(), cell, [10.0; 4], &t, 1.0 + 0.04 * hover, 1.0),
                            None => {
                                ui.painter().rect_filled(cell, theme::radius(10.0), theme::white(0.05));
                                widgets::icon(ui.painter(), cell.center(), icons::IMAGE, 18.0, theme::fg_4());
                            }
                        }
                        if hover > 0.01 {
                            ui.painter().rect_stroke(cell, theme::radius(10.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), hover)), egui::StrokeKind::Inside);
                        }
                        if resp.clicked() {
                            chosen = Some(path.clone());
                        }
                    }
                    ui.add_space(gap - ui.spacing().item_spacing.y);
                }
            }
        }
    });
    if chosen.is_some() {
        dialog::close(ctx, id);
    }
    if response.closed {
        state.picker = None;
    }
    chosen
}

/// An entry of a friend's conversation as a message (copied, and reported when it came from them through VRChat), with the
/// entries around it.
fn entry_message(thread: &[Entry], e: &Entry, id: &str, name: &str) -> super::message_actions::Message {
    use crate::parts::social::{Party, ReportKind, ReportLine};
    let text_of = |e: &Entry| match &e.kind {
        Kind::Invite { message, .. } | Kind::Request { message, .. } => message.clone(),
        Kind::Message { text } => text.clone(),
        _ => String::new(),
    };
    let at = thread.iter().position(|x| x.id == e.id).unwrap_or(0);
    let around = thread
        .iter()
        .enumerate()
        .filter(|(i, x)| *i != at && i.abs_diff(at) <= 3 && !text_of(x).is_empty())
        .map(|(_, x)| ReportLine { from: if x.way == Way::Out { Party::You } else { Party::Them }, text: text_of(x), at: x.at })
        .collect();
    let kind = match &e.kind {
        Kind::Invite { .. } => ReportKind::Invite,
        Kind::Request { .. } => ReportKind::Request,
        Kind::Message { .. } => ReportKind::Orbiters,
        _ => ReportKind::Boop,
    };
    super::message_actions::Message {
        key: e.id.clone(),
        kind,
        from: id.to_string(),
        from_name: name.to_string(),
        text: text_of(e),
        at: e.at,
        around,
        // Yours (sent by you), and friend alerts, are copied, never reported.
        own: e.way == Way::Out,
    }
}

/// Someone's instances, newest first: one row each, the world, when, together or not, who said it.
fn instances(ui: &mut Ui, cx: &mut Cx, body: Rect, name: &str, history: Option<&History>, friend: Option<&Friend>) {
    let ctx = ui.ctx().clone();
    let now = orbiters_core::launcher_seen::now();
    let mut bu = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("social-instances", name)));
    egui::ScrollArea::vertical().id_salt(("social-instances-scroll", name)).auto_shrink([false, false]).show(&mut bu, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
        // Where they are now, first.
        if let Some(f @ Friend { whereabouts: Whereabouts::World(place), presence: Presence::InGame, .. }) = friend {
            let label = visit_row(ui, &ctx, &Visit { at: now, place: place.clone(), together: false, seen: Seen::List }, now, true);
            launcher::world_link(ui, cx, f, label, "current-instance");
        }
        match history {
            None => system_line(ui, tr("Reading…"), theme::fg_3()),
            Some(h) if h.visits.is_empty() && !h.loading => {
                let words = if h.read.vrcx || h.read.vrcx0 || h.read.vrcnext || h.read.others != 0 {
                    tr!("No instance of {name}'s is known on this computer yet.", name = name)
                } else if orbiters_core::here::HERE.vrchat_runs {
                    tr!("No instance of {name}'s is known yet. Orbiters notes where your friends go from now on; VRCX, VRCX-0 or VRCNext on this computer add what they saw before.", name = name)
                } else {
                    tr!("No instance of {name}'s is known yet. Orbiters notes where your friends go from now on.", name = name)
                };
                system_line(ui, &words, theme::fg_3());
            }
            Some(h) => {
                for v in &h.visits {
                    visit_row(ui, &ctx, v, now, false);
                }
                if h.loading {
                    system_line(ui, tr("Reading VRCX, VRCX-0 and VRCNext logs…"), theme::fg_3());
                } else {
                    let mut apps = vec!["Orbiters"]; // i18n: not shown (app name)
                    if h.read.vrcx0 {
                        apps.push("VRCX-0"); // i18n: not shown (app name)
                    }
                    if h.read.vrcx {
                        apps.push("VRCX"); // i18n: not shown (app name)
                    }
                    if h.read.vrcnext {
                        apps.push("VRCNext"); // i18n: not shown (app name)
                    }
                    apps.extend(orbiters_core::history_import::names_of(h.read.others));
                    let from = tr!("History from {apps}", apps = apps.join(", "));
                    system_line(ui, &from, theme::fg_4());
                }
            }
        }
    });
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

fn visit_row(ui: &mut Ui, ctx: &egui::Context, v: &Visit, now: i64, live: bool) -> Rect {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 52.0), Sense::hover());
    let p = ui.painter();
    widgets::frame(p, r, 12.0, theme::ink_900());
    widgets::icon(p, pos2(r.left() + 24.0, r.center().y), launcher::access_icon(v.place.access), 16.0, theme::fg_2());
    let world = if v.place.world_name.is_empty() { tr("A world").to_string() } else { v.place.world_name.clone() };
    let x = r.left() + 46.0;
    let title = Txt::new(world, 13.5).weight(weight::MEDIUM);
    let title = if live && !v.place.world_id.trim().is_empty() && !v.place.world_name.trim().is_empty() { title.color(theme::accent()) } else { title };
    let label = widgets::text_truncated(p, pos2(x, r.center().y - 9.0), Align2::LEFT_CENTER, &title, w * 0.55);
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
            Seen::Vrcx0 => "VRCX-0",
            Seen::VrcNext => "VRCNext",
            Seen::Other(of) => orbiters_core::history_import::app_name(of),
        };
        format!("{} · {who}", super::ago(ctx, v.at.max(0) as u64, now.max(0) as u64))
    };
    widgets::text(p, pos2(r.right() - 14.0, r.center().y), Align2::RIGHT_CENTER, &Txt::new(right, 12.0).color(if live { theme::OK } else { theme::fg_3() }));
    label
}

/// The people in your instance: a row each; a press opens their conversation (or their instances, for someone who is no friend).
fn room_view(ui: &mut Ui, cx: &mut Cx, state: &mut State, launcher: &mut launcher::State, main: Rect, people: &[(String, String)]) {
    let world = cx.snap.vrchat.world.world_name.clone().unwrap_or_default();
    let line = if people.is_empty() { tr("Nobody else is here").to_string() } else { orbiters_i18n::tr_n("{count} person", "{count} people", people.len() as u64) };
    let (h, _) = head(ui, main, if world.is_empty() { tr("In your instance") } else { world.as_str() }, &line, false, None, |_, p, r| {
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
            let second = if f.is_some() { tr("Friend") } else { launcher.not_listed(id) };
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
        let e = Entry { id: "x".into(), at: 0, way: Way::In, kind: Kind::Invite { world: "Lounge".into(), location: String::new(), message: "come".into(), photo: None } };
        let (_, words, quote) = entry_words(&e, "Nova");
        assert!(words.contains("Nova") && words.contains("Lounge"));
        assert_eq!(quote.as_deref(), Some("come"));
        let out = Entry { way: Way::Out, kind: Kind::Boop { emoji: None }, ..e };
        assert!(entry_words(&out, "Nova").1.contains("Nova"));
    }

    #[test]
    fn social_heading_draws_no_eyebrow() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 200.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let main = Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 120.0));
            let (r, _) = head(ui, main, "N4N0", "Ask anything", false, None, |_, _, _| {});
            assert_eq!(r.height(), 56.0);
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        fn visit(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, out)),
                _ => {}
            }
        }
        for cs in &out.shapes {
            visit(&cs.shape, &mut texts);
        }
        assert_eq!(texts, vec!["N4N0", "Ask anything"]);
    }

    #[test]
    fn desktop_picker_only_lists_valid_sendable_pictures() {
        use crate::controller::invite_picture::{PickRule, SendKind};
        let shot = |name: &str, taken: u64| orbiters_core::visited::Shot {
            path: std::path::PathBuf::from(name),
            size: 1024,
            info: orbiters_core::visited::ShotInfo { taken, ..Default::default() },
            sha256: None,
            clean_sha256: None,
        };
        let world = crate::worlds::VisitedWorld {
            id: "wrld_1".into(),
            name: "Sample".into(),
            last: 40,
            visits: 1,
            shots: vec![shot("a.png", 10), shot("b.gif", 20), shot("c.jpg", 30), shot("d.ply", 40)],
            layers: std::collections::HashMap::new(),
            sessions: Vec::new(),
        };
        // Invite with VRChat Plus: only flat png/jpg/webp survive, newest first.
        let rule = PickRule { send: SendKind::Invite, vrchat_plus: true, friend_has_orbiters: false };
        let got: Vec<String> = pickable_shots(vec![world.clone()], rule).into_iter().map(|(p, _)| p.to_string_lossy().into_owned()).collect();
        assert_eq!(got, vec!["c.jpg", "a.png"]);
        // Without VRChat Plus or for Orbiters message / Boop: nothing qualifies.
        assert!(pickable_shots(vec![world.clone()], PickRule { send: SendKind::Invite, vrchat_plus: false, friend_has_orbiters: false }).is_empty());
        assert!(pickable_shots(vec![world.clone()], PickRule { send: SendKind::OrbitersMessage, vrchat_plus: true, friend_has_orbiters: true }).is_empty());
        assert!(pickable_shots(vec![world], PickRule { send: SendKind::Boop, vrchat_plus: true, friend_has_orbiters: false }).is_empty());
    }
}
