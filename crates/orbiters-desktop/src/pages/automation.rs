//! The Automation page (batch 1215, owner: "centralize / list all the pending and automation actions / logic set by the user
//! or the assistant"; batch 1237: one list of flows and their editor).
//!
//! One list of what acts on its own, whoever set it, each a sentence: the flows (`controller/flows.rs`), the auto-accept rules
//! (`controller/automations.rs`) and the friend alerts (`controller/friend_watch.rs`), shown and edited as flows, kept and run as
//! what they are. Over it, what waits for a yes, and the group photo's 15-minute auto-invite while it runs. With none, six
//! ready-made ones. Everything runs in the tray service, with this window closed too.

pub mod card;
mod chatgpt;
mod draw;
mod editor;
mod exchange;
mod feel_fields;
mod learn;
pub mod look;
pub mod osc;
mod osc_editor;
mod osc_fields;
mod own_fields;
pub mod play;
pub mod share;
pub mod store;
pub mod travel;
mod undo;
pub mod vrcnext;

use super::Cx;
use crate::automations_view::{Ask, Command, Moving, Old, Own};
use crate::controller::automations::signed_in;
use crate::controller::vrchat_login::Presence;
use crate::controller::friend_watch;
use draw::Tint;
use share::{Sharing, To};
use editor::Editor;
use egui::{pos2, vec2, Align2, Rect, Sense, Ui, UiBuilder};
use orbiters_core::launcher::Status;
use orbiters_i18n::{tr, tr_ctx, tr_n};
use orbiters_n4n0_core::automations::{Condition, Rule, SetBy};
use orbiters_n4n0_core::flows::moves::{Stage, Way};
use orbiters_n4n0_core::flows::{self, Check, Clock, Flow, Sound, Start, Step, Went, Who};
use orbiters_n4n0_core::watches::{Watch, When};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::{icons, shared};
use orbiters_ui::popup::{self, Item};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Variant};
use std::collections::HashMap;
use travel::Here;

/// The page's own state (what the window keeps between frames).
#[derive(Default)]
pub struct State {
    editor: Option<Editor>,
    pub play: play::Play,
    serial: u64,
    gone: Option<undo::Gone>,
    /// Which of its tabs is on show, where there is more than the flows.
    tab: Tab,
    pub files: travel::Files,
    /// The window that shares, writes to a file or publishes, while there is one.
    pub share: Option<Sharing>,
    pub shared: exchange::Lists,
    pub store: store::Tab,
    follow: super::AccountFollow,
    vrcnext: vrcnext::Tab,
    osc: osc::Tab,
    /// The OSC tab was asked for: it is there with no route too.
    osc_asked: bool,
    /// The visit of the page this member's ChatGPT tab was asked about in.
    chatgpt_asked: Option<u64>,
}

/// The page's tabs: the flows on the playground and as a list, and what else there is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Play,
    Flows,
    Store,
    ChatGpt,
    Osc,
    Vrcnext,
}

impl State {
    /// Opens the editor on a flow being made, or on `flow` (screenshots, tests).
    pub fn stage(&mut self, origin: Rect, flow: Option<Flow>) -> &mut Editor {
        self.show_list();
        self.serial += 1;
        let e = match flow {
            Some(flow) => Editor::of(self.serial, origin, flow, None, None),
            None => Editor::blank(self.serial, origin, Who::Favourites),
        };
        self.editor.insert(e)
    }

    /// The VRCNext tab on show (screenshots, tests).
    pub fn stage_vrcnext(&mut self) -> &mut vrcnext::Tab {
        self.tab = Tab::Vrcnext;
        &mut self.vrcnext
    }

    /// The list on show, where the playground was (screenshots, tests).
    pub fn show_list(&mut self) {
        if self.tab == Tab::Play {
            self.tab = Tab::Flows;
        }
    }

    /// The store on show (screenshots, tests).
    pub fn stage_store(&mut self) -> &mut store::Tab {
        self.tab = Tab::Store;
        &mut self.store
    }

    /// The ChatGPT tab on show (screenshots, tests).
    pub fn stage_chatgpt(&mut self) {
        self.tab = Tab::ChatGpt;
    }

    /// Shows the OSC tab, with a route or none.
    pub fn show_osc(&mut self) -> &mut osc::Tab {
        (self.tab, self.osc_asked) = (Tab::Osc, true);
        &mut self.osc
    }

    pub fn editor(&mut self) -> Option<&mut Editor> {
        self.editor.as_mut()
    }

    /// As a flow called `title` of `account` was just deleted (screenshots).
    pub fn stage_gone(&mut self, title: &str, account: &str) {
        self.serial += 1;
        self.gone = Some(undo::Gone::new(undo::What::Flow(0), title.into(), account.into(), self.serial, false));
    }
}

/// How many of the account's run now (Home's card, the page's head).
pub fn on(snap: &crate::state::Snapshot) -> usize {
    let user_id = signed_in(snap).unwrap_or_default();
    let ms = crate::controller::unix_ms();
    let now = (ms / 1000) as i64;
    let st = &snap.automations;
    let flows = st.flows.iter().filter(|f| f.account == book(snap) && f.runs_for(user_id) && f.live(now) && f.start != Start::Press && !f.start.asked()).count();
    if user_id.is_empty() {
        return flows;
    }
    flows
        + st.rules.iter().filter(|r| r.account == *user_id && r.live(now)).count()
        + snap.friend_watch.watches.iter().filter(|w| w.account == *user_id && w.on).count()
        + usize::from(snap.social_notice.auto_invite.as_ref().is_some_and(|s| s.active(ms)))
}

/// Whose automations the page has: the account's that is signed in, else those the service has open (`controller/automations_book.rs`).
fn book(snap: &crate::state::Snapshot) -> &str {
    signed_in(snap).or(snap.automations.account.as_deref()).unwrap_or_default()
}

/// Whether `flow` needs the VRChat account it is of, and that is not signed in here.
fn needs_sign_in(snap: &crate::state::Snapshot, flow: &Flow) -> bool {
    !flow.runs_for(signed_in(snap).unwrap_or_default())
}

/// What `flow` says of itself when it is on and does not run for want of its account.
fn waits_for(snap: &crate::state::Snapshot, flow: &Flow) -> Option<String> {
    (flow.on && !flow.stopped && needs_sign_in(snap, flow)).then(|| match &snap.vrchat_login.through {
        Some(through) => tr!("Waits: VRChat is used through {device}", device = through.name),
        None if snap.vrchat_login.presence() == Presence::Connecting => tr("Waits until VRChat is connected").into(),
        None => tr("Waits until you sign in to VRChat").into(),
    })
}

/// "3 on, also with this window closed", or that nothing is.
pub fn on_says(on: usize) -> String {
    if on == 0 {
        tr("Nothing runs on its own yet").into()
    } else {
        tr_n("{count} on, also with this window closed", "{count} on, also with this window closed", on as u64)
    }
}

/// What a row of the list is kept as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kept {
    Flow(u64),
    Rule(u64),
    Alert(u64),
}

struct Row {
    kept: Kept,
    flow: Flow,
}

/// What a press asks for, done once the list is drawn.
enum Do {
    New(Rect),
    Ready(usize, Rect),
    /// One of the ChatGPT tab's.
    ReadyAsked(usize, Rect),
    Edit(usize, Rect),
    On(usize, bool),
    Copy(usize),
    /// To friends, to a file or into the store, from where it was asked.
    ShareOf { flow: Box<Flow>, own: Option<Own>, at: Rect, to: To },
    /// One on Orbiters is looked at before anything of it is added.
    Look { document: String, at: Rect },
    LookAt { item: u64, grant: u64, at: Rect },
    NotNow(u64),
    /// One the member shares: who has it.
    Mine { document: String, at: Rect },
    Run(usize),
    Delete(usize),
    DeleteNewer(u64, String),
    Answer(u64, bool),
    SignIn,
    Tab(Tab),
    Ask(Command),
}

/// The account's own, in the order shown: what went wrong first, then flows, rules, alerts. People go by the names they have now.
fn rows(snap: &crate::state::Snapshot, account: &str) -> Vec<Row> {
    let st = &snap.automations;
    let mut out: Vec<Row> = st.flows.iter().filter(|f| f.account == account).map(|f| Row { kept: Kept::Flow(f.id), flow: f.clone() }).collect();
    let now = (crate::controller::unix_ms() / 1000) as i64;
    out.extend(st.rules.iter().filter(|r| r.account == account).map(|r| {
        let mut flow = Flow::of_rule(r);
        flow.on &= !r.ended(now);
        Row { kept: Kept::Rule(r.id), flow }
    }));
    out.extend(snap.friend_watch.watches.iter().filter(|w| w.account == account).map(|w| Row { kept: Kept::Alert(w.id), flow: Flow::of_watch(w) }));
    let names: HashMap<&str, &str> = snap.launcher.friends.iter().map(|f| (f.id.as_str(), f.name.as_str())).collect();
    for row in &mut out {
        if let Some(Who::People { people }) = row.flow.start.who_mut() {
            for p in people {
                if let Some(name) = names.get(p.id.as_str()).filter(|n| **n != p.name) {
                    p.name = name.to_string();
                }
            }
        }
    }
    out.sort_by_key(|r| !failed(&r.flow));
    out
}

/// Whether its last run went wrong, or it turned itself off: shown first, in red.
fn failed(flow: &Flow) -> bool {
    flow.stopped || (flow.on && matches!(&flow.last, Some(l) if matches!(l.went, Went::Failed { .. })))
}

/// The line under a flow's sentence: what must hold, how it last went or when it is next, until when, who set it.
/// `whole`: with what the playground shows as blocks.
fn meta(ctx: &egui::Context, row: &Row, snap: &crate::state::Snapshot, now: i64, whole: bool) -> String {
    let (st, feels) = (&snap.automations, feel_fields::of_row(snap, &row.flow));
    let (flow, moves, may) = (&row.flow, &st.moves, &st.chatgpt);
    let mut parts: Vec<String> = Vec::new();
    match moving(row, moves) {
        Some(m) if m.stage == Stage::Both => return tr("On in VRCNext too, so it is paused here. Press to choose which one stays.").into(),
        Some(m) if m.stage == Stage::Going => return tr("Finishes moving when you close VRCNext").into(),
        Some(_) => parts.push(tr("Moves to VRCNext when you close it").into()),
        None => {}
    }
    if flow.stopped {
        parts.push(tr("Turned itself off: it ran more than 30 times in a minute").into());
        return parts.remove(0);
    }
    if let Some(waits) = waits_for(snap, flow) {
        return waits;
    }
    if let Start::Midi { dial, .. } = &flow.start {
        if let Some(d) = st.away.iter().find(|d| flow.on && d.name == dial.device) {
            return osc::not_heard(&d.name, d.held);
        }
    }
    if let Some(why) = osc_fields::not_heard(flow, &st.deaf) {
        return why;
    }
    let ago = |at: i64| super::ago(ctx, at.max(0) as u64, now.max(0) as u64);
    // What went wrong stands alone: the rest is in the flow.
    if let Some(l) = flow.last.as_ref().filter(|_| failed(flow)) {
        return tr!("{what} ({when})", what = crate::controller::flows::went_says(&l.went), when = ago(l.at));
    }
    if flow.start.asked() {
        parts.extend(chatgpt::how(flow, may));
        if !flow.on {
            return parts.join(" · ");
        }
    }
    match feels {
        Some(line) if line.alone => return line.says,
        Some(line) => parts.push(line.says),
        None => {}
    }
    if whole {
        parts.extend(flow.checks_say().map(|c| flows::plain(&c)));
        parts.extend(flow.otherwise_says().map(|o| flows::plain(&o)));
    }
    if let Some(at) = flow.until {
        parts.push(if at <= now { tr("Ended").into() } else { tr!("Until {time}", time = crate::words::local_time_unix(at.max(0) as u64)) });
    }
    if flow.once {
        parts.push(tr("Once").into());
    }
    if flow.rest > 0 {
        parts.push(rests(flow.rest));
    }
    let next = flow.start.due(flow.since, now, &offset).filter(|_| flow.live(now)).map(|(_, next)| next);
    match (&flow.last, next) {
        (Some(l), _) if matches!(l.went, Went::Failed { .. } | Went::NotRun { .. } | Went::Missed { .. }) => {
            parts.push(tr!("{what} ({when})", what = crate::controller::flows::went_says(&l.went), when = ago(l.at)));
        }
        (_, Some(next)) => {
            super::frame_in(ctx, (next - now) as f64);
            let same_day = flows::local(next, &offset).0 == flows::local(now, &offset).0 && next - now < 86_400;
            parts.push(if same_day { tr!("Next at {time}", time = crate::words::local_clock(next.max(0) as u64)) } else { tr!("Next on {time}", time = crate::words::local_time_unix(next.max(0) as u64)) });
        }
        (Some(l), None) if matches!(l.went, Went::Stopped { .. }) => parts.push(tr!("{what} ({when})", what = crate::controller::flows::went_says(&l.went), when = ago(l.at))),
        (Some(l), None) => parts.push(tr!("Ran {when}", when = ago(l.at))),
        (None, None) if flow.ran > 0 => parts.push(tr_n("Ran {count} time", "Ran {count} times", u64::from(flow.ran))),
        (None, None) if flow.start == Start::Press => parts.push(tr("Not run yet").into()),
        (None, None) if flow.start.asked() => {}
        (None, None) => parts.push(if flow.on { tr("Has not run yet") } else { tr("Off") }.into()),
    }
    if flow.by == SetBy::Assistant {
        parts.push(flow.by.says().into());
    }
    parts.join(" · ")
}

/// The move `row` is in, if it is in one.
fn moving<'a>(row: &Row, moves: &'a [Moving]) -> Option<&'a Moving> {
    let Kept::Flow(id) = row.kept else { return None };
    moves.iter().find(|m| m.ours.contains(&id) && (m.stage != Stage::Done && (m.way == Way::There || m.stage != Stage::Waiting)))
}

/// "At most once in 5 minutes".
fn rests(seconds: u32) -> String {
    // One that came from VRCNext may be of seconds.
    let time = if seconds % 60 == 0 { super::auto_accept::length_name(seconds / 60) } else { flows::lasts(seconds) };
    tr!("At most once in {time}", time = time)
}

/// Its short parts ("Ran 5 min ago") go to the next line whole.
fn kept_together(line: &str) -> String {
    line.split(" · ").map(|part| if part.chars().count() <= 26 { part.replace(' ', "\u{a0}") } else { part.to_string() }).collect::<Vec<_>>().join(" · ")
}

fn offset(at: i64) -> i64 {
    i64::from(orbiters_core::presence_history::local_utc_offset_secs(at))
}

/// The six to start with, every one able to run as it is: `(what it says, its line, the flow)`.
fn ready_made(who: Who) -> Vec<(&'static str, String, Flow)> {
    let tell = || vec![Step::Tell { text: String::new() }];
    let friend = |when: When| Start::Friend { who: who.clone(), when, contains: None };
    let told = if cfg!(target_os = "macos") { tr("With a notification of this computer.") } else { tr("In the headset and on this computer.") }.to_string();
    let (join, ask) = (tr_ctx("vrchat status", "Join me"), tr_ctx("vrchat status", "Ask me"));
    let named = Start::InviteRequest { who: Who::People { people: Vec::new() } };
    vec![
        (tr("Tell me when a friend comes online"), told, Flow::new(friend(When::Online), tell())),
        (
            tr("Let my friends in when they ask"),
            tr!("Invites the friends you choose, while your status is {status}.", status = join),
            Flow { only_if: vec![Check::There(Condition::MyStatus { any_of: vec![Status::JoinMe] })], ..Flow::new(named, vec![Step::Invite]) },
        ),
        (tr("Change my status at night"), tr!("To {status}, every evening at {time}.", status = ask, time = flows::clock(23 * 60)), Flow::new(Start::At { minute: 23 * 60, days: Vec::new() }, vec![Step::Status { status: Status::AskMe }])),
        (tr("Know who wants company"), tr!("When a friend’s status turns to {status}.", status = join), Flow::new(friend(When::JoinMe), tell())),
        (tr("Hear a friend arrive"), tr("A sound when one joins your instance.").into(), Flow::new(Start::Someone { who: who.clone(), comes: true }, vec![Step::Sound { sound: Sound::Notice }])),
        (
            tr("Remind me to take a break"),
            tr("Every hour while VRChat is running.").into(),
            Flow { only_if: vec![Check::Clock(Clock::Playing)], ..Flow::new(Start::Every { minutes: 60 }, vec![Step::Tell { text: tr("Time for a break").into() }]) },
        ),
    ]
}

/// Whom a new flow is about until the person says: their favourites, or anyone when they have none.
fn default_who(snap: &crate::state::Snapshot) -> Who {
    if snap.launcher.friends.iter().any(|f| !f.favourite_groups.is_empty()) { Who::Favourites } else { Who::Anyone }
}

/// `launcher`: the friends list's own state, whose pictures these are (nothing else is read for them).
pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, launcher: &mut super::launcher::State) {
    let ctx = ui.ctx().clone();
    launcher.wire(&ctx, cx);
    let page = ui.max_rect();
    let snap = cx.snap;
    let now = crate::controller::unix_ms() as i64 / 1000;
    let status = &snap.automations;
    let account = book(snap);
    let list = rows(snap, account);
    if list.iter().any(|r| feel_fields::by_frames(&r.flow)) {
        feel_fields::look(&ctx, cx);
    }
    let newer: &[(u64, String)] = if status.account.as_deref() == Some(account) { &status.newer } else { &[] };
    let running = snap.social_notice.auto_invite.as_ref().filter(|s| signed_in(snap).is_some() && s.active(now.max(0) as u64 * 1000));

    let (has_osc, has_vrcnext) = (state.osc_asked || osc::any(snap), status.vrcnext.is_some());
    if (state.tab == Tab::Osc && !has_osc) || (state.tab == Tab::Vrcnext && !has_vrcnext) {
        state.tab = Tab::Flows;
    }
    let has_chatgpt = status.chatgpt.allowed;
    if state.tab == Tab::ChatGpt && !has_chatgpt {
        state.tab = Tab::Flows;
    }
    // The page opens on the view of the flows that was used last.
    if state.play.meet(status, account) && state.play.list && state.tab == Tab::Play {
        state.tab = Tab::Flows;
    }
    // Whether this member has it, once a visit.
    if state.chatgpt_asked != Some(cx.visit) {
        state.chatgpt_asked = Some(cx.visit);
        cx.ctl.automations(Command::ChatGpt);
        state.files.look();
    }
    let seen = state.follow.see(&snap.account, snap.settings.development);
    if seen.changed {
        state.share = None;
    }
    let owner = seen.owner;
    let has_store = state.store.allowed(&ctx, cx, &owner);
    state.play.store = has_store;
    if state.tab == Tab::Store && !has_store {
        state.tab = Tab::Flows;
    }
    let tab = state.tab;
    if tab != Tab::Vrcnext {
        state.vrcnext.left();
    }
    if tab != Tab::Osc {
        state.osc.left();
    }
    let sub = match tab {
        Tab::Osc => osc::says(snap),
        Tab::Vrcnext => tr("Each flow runs in one app only").to_string(),
        Tab::ChatGpt => chatgpt::says(&status.chatgpt, &list),
        Tab::Store => tr("Made by other members, for you to add").to_string(),
        Tab::Play | Tab::Flows => on_says(on(snap)),
    };
    let actions = match tab {
        Tab::Osc => osc::actions(snap),
        Tab::Vrcnext | Tab::Store => Vec::new(),
        Tab::ChatGpt => vec![super::header::Action::new("new", tr("New flow"), icons::PLUS).primary()],
        Tab::Play | Tab::Flows => vec![
            super::header::Action::new("open", tr("Open a file"), icons::FOLDER_OPEN).icon_only(),
            super::header::Action::new("new", tr("New flow"), icons::PLUS).primary(),
        ],
    };
    let header = super::header::Header { title: tr("Automation"), sub: &sub, busy: false, search: None, actions };
    let mut placed = header.place(ui, page, cx);
    let top = placed.content_top;
    let mut todo: Vec<Do> = Vec::new();
    let waits = status.moves.iter().filter(|m| m.stage == Stage::Both).count().to_string();
    let mut options = vec![widgets::SegOption::new(Tab::Play, tr("Playground")), widgets::SegOption::new(Tab::Flows, tr_ctx("automation tab", "List"))];
    if has_store {
        options.push(widgets::SegOption::new(Tab::Store, tr("Store")));
    }
    if has_chatgpt {
        options.push(widgets::SegOption::new(Tab::ChatGpt, chatgpt::NAME));
    }
    if has_osc {
        options.push(widgets::SegOption::new(Tab::Osc, "OSC")); // i18n: not shown (the protocol's name)
    }
    if has_vrcnext {
        let theirs = widgets::SegOption::new(Tab::Vrcnext, "VRCNext"); // i18n: not shown (another program's name)
        options.push(if waits != "0" { theirs.badge(&waits) } else { theirs });
    }
    // The tabs stand beside the page's title where there is room, else in a row under it.
    let tabs_w = widgets::segmented_width(ui, &options, false);
    let right = placed.actions.first().map_or(placed.head.right(), |a| a.left() - 10.0);
    let beside = placed.fit != orbiters_ui::layout::Fit::Below && right - tabs_w > placed.head.left() + header.title_width(ui) + 28.0;
    let tabs = match (options.len() > 1, beside) {
        (false, _) => None,
        (true, true) => Some(Rect::from_min_size(pos2(right - tabs_w, placed.head.bottom() - 40.0), vec2(tabs_w, 40.0))),
        (true, false) => Some(Rect::from_min_size(pos2(page.left() + 32.0, top - 6.0), vec2(tabs_w.min(page.width() - 64.0), 40.0))),
    };
    placed.search = tabs.filter(|_| beside);
    let under = if tabs.is_some() && !beside { 50.0 } else { 0.0 };
    let asks_to = SignIn::of(snap, &list);
    if let (Tab::Play, None) = (tab, &status.problem) {
        let mut area = Rect::from_min_max(pos2(page.left() + 8.0, top + under - 8.0), page.max - vec2(8.0, 12.0));
        if let Some(asks_to) = &asks_to {
            let h = asks_to.height(ui, area.width());
            asks_to.show(ui, Rect::from_min_size(area.min, vec2(area.width(), h)), &mut todo);
            area.min.y += h + 10.0;
        }
        state.play.show(ui, cx, launcher, area, &list, account, now, running, &mut todo);
        match header.show(ui, cx, &placed, None) {
            Some("new") => state.play.begin(),
            Some("open") => state.files.choose(&ctx, placed.actions[0], account),
            _ => {}
        }
        tab_row(ui, tabs, tab, &options, &mut todo);
        for d in todo {
            carry_out(&ctx, cx, state, &list, d, false);
        }
        over(ui, cx, launcher, state, &owner, &list, page, account);
        return;
    }
    let from = orbiters_ui::blur::next_shape(ui);
    let mut gu = ui.new_child(UiBuilder::new().max_rect(page).id_salt("automation-page"));
    let scrolled = egui::ScrollArea::vertical().id_salt("automation").auto_shrink([false, false]).scroll_bar_rect(Rect::from_min_max(pos2(page.left(), top), page.max)).show(&mut gu, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 8, top: 0, bottom: 40 }).show(ui, |ui| {
            ui.add_space(top - page.top() - 20.0);
            let mut index = 1;
            if let (Some(tabs), false) = (tabs, beside) {
                ui.add_space(14.0);
                // Under the page's title, which stands in from the cards.
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                tab_row(ui, Some(Rect::from_min_size(pos2(tabs.left(), r.top()), tabs.size())), tab, &options, &mut todo);
                ui.add_space(16.0);
            } else {
                // As far under the header as the playground stands.
                ui.add_space(12.0);
            }
            if tab == Tab::Osc {
                osc::show(ui, cx, index, &mut state.osc, &mut state.gone);
                return;
            }
            if tab == Tab::Vrcnext {
                vrcnext::show(ui, cx, launcher, index, &list, &mut state.vrcnext, now, &mut todo);
                return;
            }
            if let Some(problem) = &status.problem {
                super::section(ui, cx, index, icons::MAGIC_WAND, tr("Automations could not be read"), Some(problem), |_| {});
                index += 1;
            }
            if let Some(asks_to) = asks_to.as_ref().filter(|_| tab != Tab::Store) {
                let width = ui.available_width();
                let (r, _) = ui.allocate_exact_size(vec2(width, asks_to.height(ui, width)), Sense::hover());
                asks_to.show(ui, r, &mut todo);
                ui.add_space(12.0);
            }
            let asks: Vec<&Ask> = status.asks.iter().filter(|a| a.until > now).collect();
            if !asks.is_empty() {
                super::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
                    for (n, ask) in asks.iter().enumerate() {
                        waiting(ui, launcher, status, ask, n > 0, &mut todo);
                        super::frame_in(&ctx, (ask.until - now) as f64);
                    }
                });
                index += 1;
            }
            if tab == Tab::ChatGpt {
                chatgpt::show(ui, cx, launcher, index, &list, status, now, has_store, &mut todo);
                return;
            }
            if let Some(running) = running {
                super::section(ui, cx, index, icons::CLOCK, tr("Running now"), Some(tr("Started with a group photo; it stops on its own.")), |ui| {
                    crate::social_notice_ui::auto_invite_banner(ui, cx.ctl, running);
                });
                index += 1;
            }
            let here = Here { list: &list, came: &status.came, drafts: state.play.drafts(&list), lying: state.play.lying() };
            if tab == Tab::Store {
                state.store.show(ui, cx, launcher, &owner, &here);
                return;
            }
            if list.is_empty() && newer.is_empty() {
                if status.problem.is_none() {
                    starters(ui, cx, index, default_who(snap), &mut todo);
                    others(ui, status.others);
                }
                state.shared.show(ui, cx, &owner, index + 1, &here, &mut todo);
                return;
            }
            super::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
                ui.add_space(-12.0);
                for (i, row) in list.iter().enumerate() {
                    entry(ui, &ctx, launcher, i, row, snap, now, has_store, &mut todo);
                }
                for (n, (id, name)) in newer.iter().enumerate() {
                    let title = if name.is_empty() { tr("A flow made with a newer N4N0") } else { name };
                    if let Some(title) = kept_row(ui, ("automation-newer", *id), title, n > 0 || !list.is_empty()) {
                        todo.push(Do::DeleteNewer(*id, title));
                    }
                }
                ui.add_space(-8.0);
            });
            others(ui, status.others);
            state.shared.show(ui, cx, &owner, index + 1, &here, &mut todo);
        });
    }).state.clamped_offset().y;
    super::under_top(&gu, cx, "automation", from, placed.band_bottom, scrolled);
    match header.show(ui, cx, &placed, None) {
        Some("new") if tab == Tab::Osc => osc::new(&mut state.osc, placed.actions.last().copied().unwrap_or(page)),
        Some("new") => todo.push(Do::New(placed.actions.last().copied().unwrap_or(page))),
        Some("open") => state.files.choose(&ctx, placed.actions[0], account),
        Some("mute-all") => cx.ctl.osc_routes(crate::osc_routes_view::Command::MuteAll(!snap.osc_routes.all_muted)),
        _ => {}
    }
    tab_row(ui, tabs.filter(|_| beside), tab, &options, &mut todo);
    let by_key = !todo.is_empty() && ctx.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space));
    for d in todo {
        carry_out(&ctx, cx, state, &list, d, by_key);
    }
    if let Some(gone) = state.gone.as_mut() {
        if !gone.show(ui, cx, page, Some(account)) {
            state.gone = None;
        }
    }
    if let Some(e) = state.editor.as_mut() {
        if !e.show(ui, cx, launcher) {
            state.editor = None;
        }
    }
    osc::editor(ui, cx, &mut state.osc);
    if matches!(state.tab, Tab::Play | Tab::Flows | Tab::Store) {
        over(ui, cx, launcher, state, &owner, &list, page, account);
    }
}

/// The windows over the page: what is shared, what was opened, dropped on the page or found in the store. What is added lies on the
/// playground.
#[allow(clippy::too_many_arguments)]
fn over(ui: &mut Ui, cx: &mut Cx, launcher: &mut super::launcher::State, state: &mut State, owner: &super::Owner, list: &[Row], page: Rect, account: &str) {
    let ctx = ui.ctx().clone();
    let snap = cx.snap;
    if let Some(sharing) = state.share.as_mut() {
        if !sharing.show(ui, cx, launcher, owner) {
            state.share = None;
            state.shared.again();
        }
    }
    let dropped: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| travel::is_one(p)).collect());
    state.files.open(&ctx, Rect::from_center_size(ctx.input(|i| i.pointer.latest_pos()).unwrap_or(page.center()), vec2(40.0, 40.0)), dropped, account);
    state.files.opened(&ctx, page, account, share::server(cx));
    let here = Here { list, came: &snap.automations.came, drafts: state.play.drafts(list), lying: state.play.lying() };
    let mut added = state.files.show(ui, launcher, page, &here);
    // One of the store's that a link names: known once Orbiters said whether this member sees the store.
    if state.files.store.is_some() && (owner.account.is_empty() || !state.store.asking()) {
        if let Some(asset) = state.files.store.take() {
            if state.store.allowed(&ctx, cx, owner) {
                state.tab = Tab::Store;
                state.store.open(&ctx, cx, owner, Rect::from_center_size(page.center(), vec2(40.0, 40.0)), orbiters_core::automations_shared::Card { id: asset, ..Default::default() });
            } else {
                let why = if owner.account.is_empty() { tr("Sign in to Orbiters in Settings first.") } else { tr("The automation store is not open to you yet.") };
                cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Info, why);
            }
        }
    }
    added.extend(state.store.window(ui, cx, launcher, owner, &here, account));
    own_blocks(cx, &mut added);
    // A new version of one that was left as it came takes its place; the rest is laid down.
    for a in added.extract_if(.., |a| a.instead.is_some()) {
        let Some(id) = a.instead else { continue };
        cx.ctl.automations(Command::SaveFlow { flow: Box::new(a.flow), instead_of: None, token: 0 });
        if let Some(came) = a.came {
            cx.ctl.automations(Command::Came { came: crate::automations_view::Came { own: Own::Flow(id), ..*came } });
        }
        state.play.look_at(Kept::Flow(id));
        cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Info, tr("Updated, and turned off until you turn it on"));
    }
    if !added.is_empty() {
        state.play.take_in(added);
        if state.tab != Tab::Play {
            carry_out(&ctx, cx, state, &[], Do::Tab(Tab::Play), false);
        }
    }
}

/// The page's tabs in `at`.
fn tab_row(ui: &mut Ui, at: Option<Rect>, tab: Tab, options: &[widgets::SegOption<'_, Tab>], todo: &mut Vec<Do>) {
    let Some(at) = at else { return };
    let mut tu = ui.new_child(UiBuilder::new().max_rect(at).id_salt("automation-tabs"));
    let mut to = tab;
    if widgets::segmented(&mut tu, "automation-tab", &mut to, options, false) {
        todo.push(Do::Tab(to));
    }
}

/// Its Undo comes in place of the one before.
fn gone(state: &mut State, what: undo::What, title: String, cx: &Cx, by_key: bool) {
    state.gone = Some(undo::Gone::new(what, title, book(cx.snap).into(), state.serial, by_key));
}

fn carry_out(ctx: &egui::Context, cx: &mut Cx, state: &mut State, list: &[Row], d: Do, by_key: bool) {
    let old = |kept: Kept| match kept {
        Kept::Flow(_) => None,
        Kept::Rule(id) => Some(Old::Rule(id)),
        Kept::Alert(id) => Some(Old::Watch(id)),
    };
    state.serial += 1;
    match d {
        Do::New(at) if state.tab == Tab::ChatGpt => state.editor = Some(Editor::asked(state.serial, at, chatgpt::blank())),
        Do::New(at) => state.editor = Some(Editor::blank(state.serial, at, default_who(cx.snap))),
        Do::ReadyAsked(i, at) => state.editor = Some(Editor::of(state.serial, at, Flow { on: false, ..chatgpt::ready_made().swap_remove(i).2 }, None, None)),
        Do::Ready(i, at) => state.editor = Some(Editor::ready_made(state.serial, at, ready_made(default_who(cx.snap)).swap_remove(i).2)),
        // Blocks that hold others are changed where they are seen to.
        Do::Edit(i, _) if list[i].flow.steps.iter().any(|s| matches!(s, Step::Loop { .. } | Step::If { .. } | Step::Group { .. } | Step::Stop)) => {
            state.tab = Tab::Play;
            state.play.look_at(list[i].kept);
        }
        Do::Edit(i, at) => {
            let row = &list[i];
            let alert = match row.kept {
                Kept::Alert(id) => cx.snap.friend_watch.watches.iter().find(|w: &&Watch| w.id == id).cloned(),
                _ => None,
            };
            state.editor = Some(Editor::of(state.serial, at, row.flow.clone(), old(row.kept), alert));
        }
        Do::On(i, on) => match list[i].kept {
            Kept::Flow(id) => cx.ctl.automations(Command::FlowOn { id, on }),
            Kept::Alert(id) => cx.ctl.friend_watch(friend_watch::Command::Switch { id, on }),
            Kept::Rule(id) => {
                let now = (crate::controller::unix_ms() / 1000) as i64;
                match cx.snap.automations.rules.iter().find(|r: &&Rule| r.id == id) {
                    // Turned on again past its end: until turned off.
                    Some(r) if on && r.ended(now) => cx.ctl.automations(Command::Save { rule: Rule { until: None, paused: false, ..r.clone() } }),
                    _ => cx.ctl.automations(Command::Pause { id, paused: !on }),
                }
            }
        },
        // The copy waits, off, for what is to be different in it.
        Do::Copy(i) => {
            let flow = Flow { id: 0, on: false, stopped: false, ran: 0, last: None, ..list[i].flow.clone() };
            cx.ctl.automations(Command::SaveFlow { flow: Box::new(flow), instead_of: None, token: 0 });
        }
        Do::ShareOf { flow, own, at, to } => {
            let came = own.and_then(|o| cx.snap.automations.came.iter().find(|c| c.own == o).cloned());
            match Sharing::new(state.serial, at, &flow, own, came, to) {
                Ok(sharing) => state.share = Some(sharing),
                Err(why) => {
                    cx.toasts.push(ctx, orbiters_ui::toast::Kind::Error, why);
                }
            }
        }
        Do::Look { document, at } => look_there(ctx, cx, state, document, at),
        Do::LookAt { item, grant, at } => {
            state.play.pass(cx, grant);
            state.files.arrived(ctx, at, item, book(cx.snap), share::server(cx));
        }
        Do::NotNow(grant) => state.play.pass(cx, grant),
        Do::Mine { document, at } => {
            let own = cx.snap.automations.came.iter().find(|c| c.mine && c.document == document).map(|c| c.own);
            match own.and_then(|o| list.iter().find(|r| play::own(r.kept) == o)) {
                Some(row) => carry_out(ctx, cx, state, list, Do::ShareOf { flow: Box::new(row.flow.clone()), own, at, to: To::Friends }, by_key),
                // Not on this computer: looked at as whoever has it sees it.
                None => look_there(ctx, cx, state, document, at),
            }
        }
        Do::Run(i) => {
            if let Kept::Flow(id) = list[i].kept {
                cx.ctl.automations(Command::RunFlow { id });
            }
        }
        Do::Delete(i) => {
            let what = match list[i].kept {
                Kept::Flow(id) => {
                    cx.ctl.automations(Command::RemoveFlow { id });
                    undo::What::Flow(id)
                }
                Kept::Rule(id) => {
                    cx.ctl.automations(Command::Remove { id });
                    undo::What::Rule(id)
                }
                Kept::Alert(id) => {
                    cx.ctl.friend_watch(friend_watch::Command::Remove { id });
                    undo::What::Alert(id)
                }
            };
            gone(state, what, crate::controller::flows::title(&list[i].flow), cx, by_key);
        }
        Do::DeleteNewer(id, name) => {
            cx.ctl.automations(Command::RemoveFlow { id });
            gone(state, undo::What::Flow(id), name, cx, by_key);
        }
        Do::Answer(ask, yes) => cx.ctl.automations(Command::Answer { ask, yes }),
        Do::Tab(tab) => {
            if state.tab == Tab::Play {
                state.play.left(cx);
            }
            if let Tab::Play | Tab::Flows = tab {
                state.play.used(cx, tab == Tab::Flows);
            }
            state.tab = tab;
            state.vrcnext.left();
        }
        Do::Ask(command) => cx.ctl.automations(command),
        Do::SignIn => cx.go = Some(super::Go::VrchatAccount),
    }
}

/// The blocks of their own that what arrives came with, as this person's. In a new version of one that is here, a block it had already is that
/// one, changed, when no other flow uses it.
fn own_blocks(cx: &Cx, added: &mut [travel::Adding]) {
    use orbiters_n4n0_core::flows::mine;
    let st = &cx.snap.automations;
    let mut flows: Vec<Flow> = added.iter().map(|a| a.flow.clone()).collect();
    let mut new = Vec::new();
    mine::taken_in(&mut flows, &st.mine, &mut || {
        new.push(uuid::Uuid::new_v4().simple().to_string());
        new.last().cloned().unwrap_or_default()
    });
    for (a, flow) in added.iter_mut().zip(flows) {
        a.flow = flow;
        let Some(old) = a.instead.and_then(|id| st.flows.iter().find(|f| f.id == id)) else { continue };
        let had = [mine::held(&old.steps), mine::held(&old.otherwise)].concat();
        let has = [mine::held(&a.flow.steps), mine::held(&a.flow.otherwise)].concat();
        for one in has.iter().filter(|m| new.contains(&m.id)) {
            let alone = |id: &str| !st.flows.iter().any(|f| f.id != old.id && mine::uses(f, id)) && !st.mine.iter().any(|m| mine::holds(&m.steps, id));
            let Some(was) = had.iter().find(|h| h.name == one.name && alone(&h.id) && !has.iter().any(|m| m.id == h.id)) else { continue };
            for list in [&mut a.flow.steps, &mut a.flow.otherwise] {
                mine::each(list, &mut |id, _, _| if *id == one.id { id.clone_from(&was.id) });
            }
            cx.ctl.automations(Command::Mine { mine: mine::Mine { id: was.id.clone(), ..one.clone() } });
        }
    }
}

fn look_there(ctx: &egui::Context, cx: &Cx, state: &mut State, document: String, at: Rect) {
    state.files.link(ctx, at, document, book(cx.snap), share::server(cx));
}

/// Room at the end of a row: its switch and its menu.
const CONTROLS_W: f32 = 112.0;
const TEXT_X: f32 = draw::PAIR_W + 16.0;

fn run_button(kept: Kept) -> Button<'static> {
    Button::new(tr_ctx("flow", "Run")).icon(icons::PLAY).variant(Variant::Secondary).id_salt(("automation-run", kept))
}

/// A flow of the list: what starts it and what it does in two tiles, its sentence, the line under it, its switch and its menu. A
/// press elsewhere on it opens it.
#[allow(clippy::too_many_arguments)]
fn entry(ui: &mut Ui, ctx: &egui::Context, launcher: &mut super::launcher::State, i: usize, row: &Row, snap: &crate::state::Snapshot, now: i64, store: bool, todo: &mut Vec<Do>) {
    let moves = &snap.automations.moves;
    let waits = needs_sign_in(snap, &row.flow);
    let flow = &row.flow;
    let width = ui.available_width();
    let wrong = failed(flow);
    let controls = if flow.start == Start::Press { CONTROLS_W.max(run_button(row.kept).desired_width(ui) + 60.0) } else { CONTROLS_W };
    let text_w = (width - controls - TEXT_X).max(120.0);
    let colors = if flow.on || wrong { [theme::fg(), theme::fg_2()] } else { [theme::fg_3(), theme::fg_3()] };
    let sentence = ui.painter().layout_job(widgets::pieces_job(&flows::pieces(&flow.sentence()), 14.5, 21.0, colors, text_w, 3));
    let line = ui.painter().layout_job(Txt::new(kept_together(&meta(ctx, row, snap, now, true)), 12.5).color(if flow.on && waits && !flow.stopped { theme::WARN } else if wrong { theme::DANGER } else { theme::fg_3() }).line_height(18.0).job(text_w));
    let h = (sentence.size().y + 2.0 + line.size().y + 32.0).max(72.0);
    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    let id = ui.scope_id().with(("automation-row", row.kept));
    let resp = ui.interact(r, id, Sense::click());
    let title = flows::plain(&flow.sentence());
    widgets::note_control(ctx, &title, r, true);
    let hover = anim::toggle(ctx, id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
    let row_p = ui.painter().clone();
    let p = &row_p;
    // The editor grows out of the row, and its sentence is the editor's heading.
    let mut taking = shared::source(p, id, None, r);
    let ground = shared::Ground { rect: r.expand2(vec2(12.0, -2.0)), radius: 16.0, fill: theme::white(0.035 * hover), round: false };
    taking.ground(p, ground, |p| {
        if hover > 0.01 {
            widgets::frame(p, ground.rect, 16.0, ground.fill);
        }
    });
    if i > 0 {
        p.hline((r.left() + TEXT_X)..=r.right(), r.top(), egui::Stroke::new(1.0, theme::white(0.05 * (1.0 - hover))));
    }
    let step = match &flow.last {
        Some(l) => match l.went {
            Went::Failed { step, .. } => flow.step_at(step).or(flow.steps.first()),
            _ => flow.steps.first(),
        },
        None => flow.steps.first(),
    };
    let tints = if wrong { [Tint::Accent, Tint::Failed] } else if flow.on && !waits { [Tint::Accent, Tint::Plain] } else { [Tint::Off, Tint::Off] };
    let people: Vec<(&str, &str)> = flow.start.who().map(|w| w.people().iter().map(|p| (p.id.as_str(), p.name.as_str())).collect()).unwrap_or_default();
    let start_tile = |at: Rect| {
        // Who it is about, when it is someone in particular.
        if !people.is_empty() {
            super::launcher::people_picture(p, at, launcher, &people, icons::USERS, flow.on || wrong);
        }
        !people.is_empty()
    };
    draw::pair(p, pos2(r.left(), r.center().y), start_tile, draw::start_glyph(&flow.start), step.map_or(icons::MAGIC_WAND, draw::step_glyph), tints);
    let text_h = sentence.size().y + 2.0 + line.size().y;
    let at = pos2(r.left() + TEXT_X, r.center().y - text_h * 0.5);
    let below = at + vec2(0.0, sentence.size().y + 2.0);
    taking.part(shared::TITLE, p, |p| {
        let rect = Rect::from_min_size(at, sentence.size());
        p.galley(at, sentence, theme::fg());
        rect
    });
    p.galley(below, line, theme::fg_3());
    if widgets::activated(&resp) {
        // One that is held by its move is not changed before that is settled.
        let held = moving(row, moves).is_some_and(|m| m.stage != Stage::Waiting);
        todo.push(if held { Do::Tab(Tab::Vrcnext) } else { Do::Edit(i, r) });
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    let menu = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(32.0, 32.0));
    if flow.start == Start::Press {
        // It starts by this press alone: nothing to turn on or off.
        let b = run_button(row.kept).enabled(!waits);
        let w = b.desired_width(ui);
        if widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(pos2(menu.left() - 12.0 - w, r.center().y - 18.0), vec2(w, 36.0)))) {
            todo.push(Do::Run(i));
        }
    } else {
        let mut su = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(menu.left() - 60.0, r.center().y - 14.0), vec2(48.0, 28.0))));
        let mut is_on = flow.on;
        if widgets::toggle(&mut su, ("automation-on", row.kept), &mut is_on) {
            todo.push(Do::On(i, is_on));
        }
    }
    let to = |to: To| Do::ShareOf { flow: Box::new(flow.clone()), own: Some(play::own(row.kept)), at: menu, to };
    let mut items = vec![Item::new(tr("Edit")).icon(icons::PENCIL_SIMPLE), Item::new(tr("Duplicate")).icon(icons::COPY), Item::new(tr("Share…")).icon(icons::PAPER_PLANE_TILT)];
    if store {
        items.push(Item::new(tr("Publish in the store…")).icon(icons::STOREFRONT));
    }
    items.extend([Item::new(tr("Save to a file…")).icon(icons::FLOPPY_DISK), Item::new(tr("Delete")).icon(icons::TRASH).danger()]);
    let picked = popup::menu_button(ui, ("automation-menu", row.kept), menu, icons::DOTS_THREE, tr("More"), &items);
    taking.done(p);
    match picked.map(|n| if !store && n > 2 { n + 1 } else { n }) {
        Some(0) => todo.push(Do::Edit(i, r)),
        Some(1) => todo.push(Do::Copy(i)),
        Some(2) => todo.push(to(To::Friends)),
        Some(3) => todo.push(to(To::Store)),
        Some(4) => todo.push(to(To::File)),
        Some(_) => todo.push(Do::Delete(i)),
        None => {}
    }
}

/// What a newer version of the app made: kept, named, not run here. Its name, when Delete was pressed.
fn kept_row(ui: &mut Ui, salt: (&str, u64), title: &str, line: bool) -> Option<String> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
    let p = ui.painter();
    if line {
        p.hline((r.left() + TEXT_X)..=r.right(), r.top(), egui::Stroke::new(1.0, theme::white(0.05)));
    }
    draw::tile(p, Rect::from_min_size(pos2(r.left(), r.center().y - draw::TILE * 0.5), vec2(draw::TILE, draw::TILE)), icons::LOCK_SIMPLE, Tint::Off);
    let room = r.width() - TEXT_X - 48.0;
    widgets::text_truncated(p, pos2(r.left() + TEXT_X, r.center().y - 10.0), Align2::LEFT_CENTER, &Txt::new(title, 14.5).color(theme::fg_3()), room);
    widgets::text_truncated(p, pos2(r.left() + TEXT_X, r.center().y + 11.0), Align2::LEFT_CENTER, &Txt::new(tr("Kept as it is. Update N4N0 to run it on this computer."), 12.5).color(theme::fg_3()), room);
    let menu = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(32.0, 32.0));
    popup::menu_button(ui, salt, menu, icons::DOTS_THREE, tr("More"), &[Item::new(tr("Delete")).icon(icons::TRASH).danger()]).map(|_| title.to_string())
}

/// How many are kept for another account, under the list.
fn others(ui: &mut Ui, count: usize) {
    if count == 0 {
        return;
    }
    let says = tr_n("{count} automation of another VRChat account is kept here. It runs when you sign in to that account.", "{count} automations of another VRChat account are kept here. They run when you sign in to that account.", count as u64);
    ui.add_space(12.0);
    let g = ui.painter().layout_job(Txt::new(says, 12.5).color(theme::fg_3()).line_height(18.0).job(ui.available_width() - 48.0));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 8.0), Sense::hover());
    ui.painter().galley(r.min + vec2(24.0, 4.0), g, theme::fg_3());
}

/// The page's one notice that some of its automations wait for VRChat, and the way to sign in.
struct SignIn {
    says: String,
}

impl SignIn {
    /// None: none waits, or VRChat is on its way back by itself.
    fn of(snap: &crate::state::Snapshot, list: &[Row]) -> Option<SignIn> {
        let count = list.iter().filter(|r| waits_for(snap, &r.flow).is_some()).count() as u64;
        let through = snap.vrchat_login.through.as_ref();
        if count == 0 || (through.is_none() && snap.vrchat_login.presence() == Presence::Connecting) {
            return None;
        }
        Some(SignIn {
            says: match through {
                None => tr_n("{count} automation needs VRChat. It waits until you sign in.", "{count} automations need VRChat. They wait until you sign in.", count),
                Some(t) => {
                    let says = tr_n("{count} automation needs VRChat, which you use through {device}. It waits until you sign in here too.", "{count} automations need VRChat, which you use through {device}. They wait until you sign in here too.", count);
                    orbiters_i18n::fill(&says, &[("device", &t.name)])
                }
            },
        })
    }

    fn button() -> Button<'static> {
        Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(Variant::Primary).size(widgets::Size::Sm).id_salt("automation-sign-in")
    }

    fn words(&self, ui: &Ui, width: f32) -> std::sync::Arc<egui::Galley> {
        let room = width - 54.0 - Self::button().desired_width(ui) - 26.0;
        ui.painter().layout_job(Txt::new(&self.says, 13.5).weight(weight::MEDIUM).line_height(19.0).job(room.max(120.0)))
    }

    fn height(&self, ui: &Ui, width: f32) -> f32 {
        (self.words(ui, width).size().y + 20.0).max(52.0)
    }

    fn show(&self, ui: &mut Ui, at: Rect, todo: &mut Vec<Do>) {
        let g = self.words(ui, at.width());
        let b = Self::button();
        let w = b.desired_width(ui);
        let p = ui.painter();
        widgets::frame(p, at, theme::CARD_RADIUS, theme::alpha(theme::WARN, 0.1));
        widgets::icon(p, pos2(at.left() + 30.0, at.center().y), icons::SIGN_IN, 18.0, theme::WARN);
        p.galley(pos2(at.left() + 54.0, at.center().y - g.size().y * 0.5), g, theme::fg());
        let r = Rect::from_min_size(pos2(at.right() - 12.0 - w, at.center().y - 16.0), vec2(w, 32.0));
        if widgets::activated(&b.show_at(ui, r)) {
            todo.push(Do::SignIn);
        }
    }
}

/// A question that waits for a yes: who, and the two answers. Its words are shown whole, on as many lines as they take.
fn waiting(ui: &mut Ui, launcher: &mut super::launcher::State, st: &crate::automations_view::Status, ask: &Ask, more: bool, todo: &mut Vec<Do>) {
    if more {
        ui.add_space(10.0);
    }
    let yes = Button::new(&ask.yes).variant(Variant::Primary).id_salt(("automation-yes", ask.id));
    let no = Button::new(tr("No")).variant(Variant::Secondary).id_salt(("automation-no", ask.id));
    let (yes_w, no_w) = (yes.desired_width(ui), no.desired_width(ui));
    let room = ui.available_width() - yes_w - 8.0 - no_w - 16.0 - 54.0;
    let says = ui.painter().layout_job(Txt::new(&ask.says, 14.5).weight(weight::SEMIBOLD).line_height(20.0).job(room));
    let until = tr!("Waits for your answer until {time}", time = crate::words::local_clock(ask.until.max(0) as u64));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), (says.size().y + 24.0).max(44.0)), Sense::hover());
    // What it is about, where it is about nobody.
    let flow = st.flows.iter().find(|f| f.id == ask.flow);
    let glyph = flow.and_then(|f| f.all_steps().find(|s| f.asks(s))).map_or(icons::USER_PLUS, draw::step_glyph);
    let people: Vec<(&str, &str)> = ask.people.iter().map(|p| (p.id.as_str(), p.name.as_str())).collect();
    super::launcher::people_picture(ui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(40.0, 40.0)), launcher, &people, glyph, true);
    let yes_r = Rect::from_min_size(pos2(r.right() - yes_w, r.center().y - 20.0), vec2(yes_w, 40.0));
    let no_r = Rect::from_min_size(pos2(yes_r.left() - 8.0 - no_w, yes_r.top()), vec2(no_w, 40.0));
    let top = pos2(r.left() + 54.0, r.center().y - (says.size().y + 22.0) * 0.5);
    let under = top + vec2(0.0, says.size().y + 12.0);
    ui.painter().galley(top, says, theme::fg());
    widgets::text_truncated(ui.painter(), under, Align2::LEFT_CENTER, &Txt::new(until, 12.5).color(theme::fg_3()), room);
    if widgets::activated_fresh(&yes.show_at(ui, yes_r)) {
        todo.push(Do::Answer(ask.id, true));
    }
    if widgets::activated_fresh(&no.show_at(ui, no_r)) {
        todo.push(Do::Answer(ask.id, false));
    }
}

/// The page with nothing in it: ready-made flows, each opening in the editor.
fn starters(ui: &mut Ui, cx: &Cx, index: usize, who: Who, todo: &mut Vec<Do>) {
    // With nobody signed in, those that wait for it say so before they are chosen.
    let sub = |sub: String, flow: &Flow| if needs_sign_in(cx.snap, flow) { tr!("{what} Needs VRChat.", what = sub) } else { sub };
    let all: Vec<_> = ready_made(who).into_iter().map(|(title, says, flow)| (title.to_string(), sub(says, &flow), draw::start_glyph(&flow.start), draw::step_glyph(&flow.steps[0]))).collect();
    ready_cards(ui, cx, index, tr("Start with one of these"), tr("Press one, choose who or when, and turn it on."), &all, |i, at| todo.push(Do::Ready(i, at)));
}

/// Ready-made ones side by side, each `(what it says, its line, its two pictures)`; the one pressed and where goes to `pressed`.
#[allow(clippy::too_many_arguments)]
fn ready_cards(ui: &mut Ui, cx: &Cx, index: usize, title: &str, sub: &str, all: &[(String, String, &'static str, &'static str)], mut pressed: impl FnMut(usize, Rect)) {
    super::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
        let width = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(width, 50.0), Sense::hover());
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(title, 16.0).weight(weight::SEMIBOLD), width);
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.top() + 32.0), Align2::LEFT_CENTER, &Txt::new(sub, 13.0).color(theme::fg_3()), width);
        ui.add_space(8.0);
        let gap = 12.0;
        let columns = if width >= 760.0 { 3 } else { 2 };
        let w = (width - gap * (columns as f32 - 1.0)) / columns as f32;
        let texts: Vec<_> = all
            .iter()
            .map(|(title, sub, ..)| {
                let title = ui.painter().layout_job(Txt::new(title.as_str(), 14.5).weight(weight::SEMIBOLD).line_height(20.0).job(w - 36.0));
                let sub = ui.painter().layout_job(Txt::new(sub.as_str(), 12.5).color(theme::fg_3()).line_height(18.0).job(w - 36.0));
                (title, sub)
            })
            .collect();
        // One height for all: the longest words of this language.
        let h = 18.0 + draw::TILE + 16.0 + texts.iter().map(|(t, s)| t.size().y + 3.0 + s.size().y).fold(0.0, f32::max) + 20.0;
        let (area, _) = ui.allocate_exact_size(vec2(width, all.len().div_ceil(columns) as f32 * (h + gap) - gap), Sense::hover());
        for (i, ((title, _, from, to), (title_g, sub_g))) in all.iter().zip(texts).enumerate() {
            let r = Rect::from_min_size(area.min + vec2((i % columns) as f32 * (w + gap), (i / columns) as f32 * (h + gap)), vec2(w, h));
            let id = ui.scope_id().with(("automation-ready", i));
            let resp = ui.interact(r, id, Sense::click());
            widgets::note_control(ui.ctx(), title, r, true);
            let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
            let press = anim::toggle(ui.ctx(), id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
            let c = Rect::from_center_size(r.center(), r.size() * (1.0 - 0.02 * press));
            let p = ui.painter();
            let mut taking = shared::source(p, id, None, r);
            let fill = theme::mix(theme::surface_soft(), theme::ink_700(), hover * 0.8);
            taking.ground(p, shared::Ground { rect: c, radius: 18.0, fill, round: false }, |p| widgets::frame(p, c, 18.0, fill));
            draw::pair(p, pos2(c.left() + 18.0, c.top() + 18.0 + draw::TILE * 0.5), |_| false, from, to, [Tint::Accent, Tint::Plain]);
            let at = pos2(c.left() + 18.0, c.top() + 18.0 + draw::TILE + 16.0);
            let below = at + vec2(0.0, title_g.size().y + 3.0);
            taking.part(shared::TITLE, p, |p| {
                let rect = Rect::from_min_size(at, title_g.size());
                p.galley(at, title_g, theme::fg());
                rect
            });
            p.galley(below, sub_g, theme::fg_3());
            taking.done(p);
            if widgets::activated(&resp) {
                pressed(i, r);
            }
            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        ui.add_space(8.0);
    });
}

#[cfg(test)]
#[path = "automation/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "automation/window_tests.rs"]
mod window_tests;
