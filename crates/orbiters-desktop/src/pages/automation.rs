//! The Automation tab (batch 1215, owner: "Have a new tab "Automation" that will centralize / list all the pending and
//! automation actions / logic set by the user or the assistant. It will show stuff like: Auto Accept Invite Requests; Send
//! notification when a friend get online or have a certain status. The user will also be able to set new automations
//! himself").
//!
//! One list of what acts on its own, whoever set it: the auto-accept rules (`controller/automations.rs`, kept in the
//! account's history store), the friend alerts (`controller/friend_watch.rs`, the same list the friends column's bell and
//! the assistant keep: edited here through the same commands, never a copy), and the group photo's 15-minute auto-invite
//! while it runs (its own Stop). Under them, what the rules did and did not do. Everything runs in the tray service, with
//! this window closed too.

use super::{auto_accept, Cx};
use crate::controller::automations::Command;
use crate::controller::friend_watch;
use egui::{pos2, vec2, Align2, Id, Pos2, Rect, Sense, Ui, UiBuilder};
use orbiters_core::launcher::Source;
use orbiters_i18n::{tr, tr_n};
use orbiters_n4n0_core::automations::{self, Person, Rule};
use orbiters_n4n0_core::watches::{self, Watch, When};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Chip, IconButton, Variant};

/// The tab's own state (what the window keeps between frames).
#[derive(Default)]
pub struct State {
    notify: Option<NotifyEditor>,
    serial: u64,
}

/// "Notify me when a friend…" from the tab: several friends and several states at once, each pair one friend alert.
#[derive(Clone, Debug, PartialEq)]
pub struct NotifyEditor {
    serial: u64,
    origin: Rect,
    pub friends: Vec<Person>,
    pub states: Vec<When>,
    pub words: String,
    pub every: bool,
    search: String,
}

/// The states offered for a friend alert made here, in the friend menu's order (its "Any state" is the words alone).
pub const NOTIFY_STATES: [When; 7] = [When::Online, When::JoinMe, When::Active, When::AskMe, When::Busy, When::Offline, When::InWorld];

impl State {
    /// Opens "Notify me when a friend…" with these friends and states chosen (screenshots).
    pub fn stage_notify(&mut self, origin: Rect, friends: Vec<Person>, states: Vec<When>) {
        self.serial += 1;
        let mut e = NotifyEditor::new(self.serial, origin);
        (e.friends, e.states) = (friends, states);
        self.notify = Some(e);
    }
}

impl NotifyEditor {
    fn new(serial: u64, origin: Rect) -> Self {
        NotifyEditor { serial, origin, friends: Vec::new(), states: vec![When::Online], words: String::new(), every: true, search: String::new() }
    }

    /// The friend alerts Save keeps: one per friend and state, or per friend on the words alone; none when it asks nothing.
    pub fn commands(&self) -> Vec<friend_watch::Command> {
        let contains = watches::cleaned_contains(&self.words);
        let states: Vec<When> = if self.states.is_empty() {
            if contains.is_none() {
                return Vec::new();
            }
            vec![When::Any]
        } else {
            NOTIFY_STATES.iter().copied().filter(|w| self.states.contains(w)).collect()
        };
        self.friends
            .iter()
            .flat_map(|f| states.iter().map(|when| friend_watch::Command::Watch { friend: f.id.clone(), when: *when, contains: contains.clone(), every: self.every }))
            .collect()
    }
}

/// What a press in the tab asks for, done once the list is drawn.
enum Do {
    NewAccept(Rect),
    NewNotify(Rect),
    Pause(u64, bool),
    Edit(Rule, Rect),
    Delete(u64),
    AlertOn(u64, bool),
    AlertEdit(Watch, Pos2),
    AlertDelete(u64),
    SignIn,
}

/// What a row's controls did.
#[derive(Default)]
struct RowOut {
    switched: Option<bool>,
    edit: Option<Rect>,
    delete: bool,
}

const CONTROLS_W: f32 = 148.0;
/// The picture at the start of an entry, and the room it takes.
const PICTURE: f32 = 42.0;
const PICTURE_W: f32 = PICTURE + 14.0;

/// Who an entry is about: their picture, or the glyph of what it is when it is nobody's in particular.
struct Who<'a> {
    launcher: &'a mut super::launcher::State,
    people: &'a [(&'a str, &'a str)],
    glyph: &'a str,
}

/// An entry: who it is about, what it does, its conditions, then who set it, until when, and when it last acted; on the right, its switch
/// (on / paused), Edit and Delete.
fn entry(ui: &mut Ui, who: Who<'_>, salt: (&str, u64), title: &str, lines: &[String], meta: &str, on: bool) -> RowOut {
    let width = ui.available_width();
    let text_w = (width - CONTROLS_W - 12.0 - PICTURE_W).max(120.0);
    let ink = if on { theme::fg() } else { theme::fg_3() };
    let p = ui.painter().clone();
    let title_g = p.layout_job(Txt::new(title, 14.5).weight(weight::SEMIBOLD).color(ink).job(text_w));
    let line_gs: Vec<_> = lines.iter().map(|l| p.layout_job(Txt::new(l, 12.5).color(if on { theme::fg_2() } else { theme::fg_3() }).line_height(18.0).job(text_w))).collect();
    let meta_g = p.layout_job(Txt::new(meta, 12.0).color(theme::fg_3()).job(text_w));
    let h = 14.0 + title_g.size().y + 4.0 + line_gs.iter().map(|g| g.size().y + 2.0).sum::<f32>() + 4.0 + meta_g.size().y + 14.0;
    let (row, _) = ui.allocate_exact_size(vec2(width, h.max(64.0)), Sense::hover());
    let mut y = row.top() + 14.0;
    let left = row.left() + PICTURE_W;
    if ui.is_rect_visible(row) {
        super::launcher::people_picture(&p, Rect::from_min_size(pos2(row.left(), y), vec2(PICTURE, PICTURE)), who.launcher, who.people, who.glyph, on);
    }
    let title_h = title_g.size().y;
    p.galley(pos2(left, y), title_g, ink);
    y += title_h + 4.0;
    for g in line_gs {
        let gh = g.size().y;
        p.galley(pos2(left, y), g, theme::fg_2());
        y += gh + 2.0;
    }
    p.galley(pos2(left, y + 4.0), meta_g, theme::fg_3());
    let mut out = RowOut::default();
    let cy = row.top() + 32.0;
    let delete = Rect::from_center_size(pos2(row.right() - 18.0, cy), vec2(32.0, 32.0));
    if widgets::activated(&IconButton::new(icons::TRASH, orbiters_i18n::mark("Delete")).size(32.0, 15.0).id_salt(("automation-delete", salt)).show_at(ui, delete)) {
        out.delete = true;
    }
    let edit = Rect::from_center_size(pos2(delete.left() - 22.0, cy), vec2(32.0, 32.0));
    if widgets::activated(&IconButton::new(icons::PENCIL_SIMPLE, orbiters_i18n::mark("Edit")).size(32.0, 15.0).id_salt(("automation-edit", salt)).show_at(ui, edit)) {
        out.edit = Some(edit);
    }
    let mut switch = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(edit.left() - 66.0, cy - 14.0), vec2(52.0, 28.0))));
    let mut is_on = on;
    if widgets::toggle(&mut switch, ("automation-on", salt), &mut is_on) {
        out.switched = Some(is_on);
    }
    widgets::separator(ui);
    out
}

fn note(ui: &mut Ui, text: &str) {
    let width = ui.available_width();
    let g = ui.painter().layout_job(Txt::new(text, 13.0).color(theme::fg_3()).line_height(19.0).job(width));
    let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y + 16.0), Sense::hover());
    ui.painter().galley(pos2(r.left(), r.top() + 8.0), g, theme::fg_3());
}

/// "Set by you · Until 18:00 · Last acted 5 min ago".
fn rule_meta(ctx: &egui::Context, rule: &Rule, now: i64) -> String {
    let mut parts = vec![rule.by.says().to_string()];
    parts.push(match rule.until {
        _ if rule.ended(now) => tr("Ended").to_string(),
        Some(at) => tr!("Until {time}", time = crate::words::local_time_unix(at.max(0) as u64)),
        None => tr("Forever").to_string(),
    });
    parts.push(match rule.last_acted {
        Some(at) => tr!("Last acted {when}", when = super::ago(ctx, at.max(0) as u64, now.max(0) as u64)),
        None => tr("Has not acted yet").to_string(),
    });
    parts.join(" · ")
}

/// "Set by the assistant · Every time · Told 3 times".
fn alert_meta(w: &Watch) -> String {
    let told = if w.fired == 0 { tr("Not told yet").to_string() } else { tr_n("Told {count} time", "Told {count} times", u64::from(w.fired)) };
    [w.by.says().to_string(), if w.every { tr("Every time").to_string() } else { tr("Once").to_string() }, told].join(" · ")
}

/// Whether the tab has something to list (b1216/shell [5], owner: "Only display the automation tab when there are
/// automations"): an auto-accept rule or a friend alert of the VRChat account signed in, on or paused, the group photo's
/// auto-invite while it runs, or automations that could not be read. Read from each frame's snapshot: the tab appears with
/// the first one, wherever it was made (a friend's menu, the assistant, the Notifications list).
pub fn any(snap: &crate::state::Snapshot) -> bool {
    let Source::SignedIn { user_id, .. } = &snap.launcher.source else { return false };
    let now = crate::controller::unix_ms();
    snap.automations.problem.is_some()
        || snap.automations.rules.iter().any(|r| r.account == *user_id)
        || snap.friend_watch.watches.iter().any(|w| w.account == *user_id)
        || snap.social_notice.auto_invite.as_ref().is_some_and(|s| s.active(now))
}

/// `launcher`: the friends list's own state, whose pictures these are (nothing else is read for them).
pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, launcher: &mut super::launcher::State) {
    let ctx = ui.ctx().clone();
    launcher.wire(&ctx, cx);
    let page = ui.max_rect();
    let snap = cx.snap;
    let now = crate::controller::unix_ms() as i64 / 1000;
    let status = &snap.automations;
    let signed_in = matches!(snap.launcher.source, Source::SignedIn { .. });
    let account = match &snap.launcher.source {
        Source::SignedIn { user_id, .. } => Some(user_id.as_str()),
        _ => None,
    };
    let rules: Vec<&Rule> = status.rules.iter().filter(|r| Some(r.account.as_str()) == account).collect();
    let alerts: Vec<&Watch> = snap.friend_watch.watches.iter().filter(|w| Some(w.account.as_str()) == account).collect();
    let running = snap.social_notice.auto_invite.as_ref().filter(|s| s.active(now.max(0) as u64 * 1000));
    let on = rules.iter().filter(|r| r.live(now)).count() + alerts.iter().filter(|w| w.on).count() + usize::from(running.is_some());

    let actions = vec![
        super::header::Action::new("notify", tr("Notify me when…"), icons::BELL).enabled(signed_in),
        super::header::Action::new("accept", tr("Auto-Accept requests"), icons::PLUS).primary().enabled(signed_in),
    ];
    let sub = if !signed_in {
        tr("Sign in to VRChat to set automations").to_string()
    } else if on == 0 {
        tr("Nothing runs on its own yet").to_string()
    } else {
        tr_n("{count} on, also with this window closed", "{count} on, also with this window closed", on as u64)
    };
    let header = super::header::Header { title: tr("Automation"), sub: &sub, busy: false, search: None, actions };
    let placed = header.place(ui, page, cx);
    let top = placed.content_top;
    let mut todo: Vec<Do> = Vec::new();
    let from = orbiters_ui::blur::next_shape(ui);
    let mut gu = ui.new_child(UiBuilder::new().max_rect(page).id_salt("automation-page"));
    let scrolled = egui::ScrollArea::vertical().id_salt("automation").auto_shrink([false, false]).scroll_bar_rect(Rect::from_min_max(pos2(page.left(), top), page.max)).show(&mut gu, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 8, top: 0, bottom: 40 }).show(ui, |ui| {
            ui.add_space(top - page.top() - 20.0);
            let mut index = 1;
            if !signed_in {
                super::section(ui, cx, index, icons::SIGN_IN, tr("Sign in to VRChat first"), None, |ui| {
                    note(ui, tr("Automations answer and watch with the VRChat account signed in to N4N0, and only with it."));
                    let b = Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(Variant::Primary).id_salt("automation-sign-in");
                    let w = b.desired_width(ui);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                    if widgets::activated(&b.show_at(ui, Rect::from_min_size(r.min, vec2(w, 36.0)))) {
                        todo.push(Do::SignIn);
                    }
                });
                return;
            }
            if let Some(problem) = &status.problem {
                super::section(ui, cx, index, icons::MAGIC_WAND, tr("Automations could not be read"), Some(problem), |_| {});
                index += 1;
            }
            if let Some(running) = running {
                super::section(ui, cx, index, icons::CLOCK, tr("Running now"), Some(tr("Started with a group photo; it stops on its own.")), |ui| {
                    crate::social_notice_ui::auto_invite_banner(ui, cx.ctl, running);
                });
                index += 1;
            }
            let sub = tr("Invites the people chosen into your instance when they ask, while every condition holds.");
            super::section(ui, cx, index, icons::USER_PLUS, tr("Auto-accept invite requests"), Some(sub), |ui| {
                if rules.is_empty() {
                    note(ui, tr("None yet. Right-click a friend and choose Auto-Accept requests, or use the button above."));
                }
                for rule in &rules {
                    let mut lines: Vec<String> = vec![rule.act_says().to_string()];
                    lines.extend(rule.conditions.iter().map(|c| c.says()));
                    let people: Vec<(&str, &str)> = rule.people().iter().map(|p| (p.id.as_str(), p.name.as_str())).collect();
                    let who = Who { launcher: &mut *launcher, people: &people, glyph: icons::USER_PLUS };
                    let out = entry(ui, who, ("rule", rule.id), &rule.title(), &lines, &rule_meta(&ctx, rule, now), !rule.paused && !rule.ended(now));
                    if let Some(on) = out.switched {
                        todo.push(Do::Pause(rule.id, !on));
                    }
                    if let Some(at) = out.edit {
                        todo.push(Do::Edit((*rule).clone(), at));
                    }
                    if out.delete {
                        todo.push(Do::Delete(rule.id));
                    }
                }
            });
            index += 1;
            let sub = match crate::system_notice::reach() {
                crate::system_notice::Reach::Yes if cfg!(target_os = "macos") => tr("Told by a notification of this computer."),
                crate::system_notice::Reach::Yes => tr("Told by a notification of this computer, and in the headset."),
                _ => tr("Told in this window."),
            };
            super::section(ui, cx, index, icons::BELL, tr("Friend alerts"), Some(sub), |ui| {
                if alerts.is_empty() {
                    note(ui, tr("None yet. Right-click a friend and choose Notify when…, or use the button above."));
                }
                for w in &alerts {
                    let name = snap.launcher.friends.iter().find(|f| f.id == w.friend).map_or(w.name.as_str(), |f| f.name.as_str());
                    let title = tr!("Notify me about {name}", name = name);
                    let who = Who { launcher: &mut *launcher, people: &[(w.friend.as_str(), name)], glyph: icons::BELL };
                    let out = entry(ui, who, ("alert", w.id), &title, &[w.waits()], &alert_meta(w), w.on);
                    if let Some(on) = out.switched {
                        todo.push(Do::AlertOn(w.id, on));
                    }
                    if let Some(at) = out.edit {
                        todo.push(Do::AlertEdit((*w).clone(), at.left_bottom()));
                    }
                    if out.delete {
                        todo.push(Do::AlertDelete(w.id));
                    }
                }
            });
            index += 1;
            let sub = tr("Every invite request a rule answered or turned down, newest first.");
            super::section(ui, cx, index, icons::CLOCK_COUNTER_CLOCKWISE, tr("What they did"), Some(sub), |ui| {
                if status.history.is_empty() {
                    note(ui, tr("Nothing yet."));
                }
                let width = ui.available_width();
                for acted in &status.history {
                    let (r, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
                    let (glyph, tone) = match acted.outcome {
                        automations::Outcome::Invited => (icons::CHECK, theme::OK),
                        automations::Outcome::NotInvited { .. } => (icons::X, theme::fg_3()),
                    };
                    widgets::icon(ui.painter(), pos2(r.left() + 10.0, r.center().y), glyph, 14.0, tone);
                    if ui.is_rect_visible(r) {
                        let pic = Rect::from_center_size(pos2(r.left() + 44.0, r.center().y), vec2(28.0, 28.0));
                        super::launcher::people_picture(ui.painter(), pic, launcher, &[(acted.from.id.as_str(), acted.from.name.as_str())], icons::USER_PLUS, true);
                    }
                    let when = super::ago(&ctx, acted.at.max(0) as u64, now.max(0) as u64);
                    let ww = widgets::text(ui.painter(), pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, &Txt::new(&when, 12.0).color(theme::fg_3())).width();
                    widgets::text_truncated(ui.painter(), pos2(r.left() + 68.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(acted.says(), 13.0), width - 68.0 - ww - 16.0);
                }
            });
        });
    }).state.clamped_offset().y;
    super::under_top(&gu, cx, "automation", from, placed.band_bottom, scrolled);
    match header.show(ui, cx, &placed, None) {
        Some("accept") => todo.push(Do::NewAccept(placed.actions[1])),
        Some("notify") => todo.push(Do::NewNotify(placed.actions[0])),
        _ => {}
    }
    for d in todo {
        match d {
            Do::NewAccept(at) => auto_accept::open_new(&ctx, at),
            Do::NewNotify(at) => {
                state.serial += 1;
                state.notify = Some(NotifyEditor::new(state.serial, at));
            }
            Do::Pause(id, paused) => cx.ctl.automations(Command::Pause { id, paused }),
            Do::Edit(rule, at) => auto_accept::open_edit(&ctx, &rule, at),
            Do::Delete(id) => cx.ctl.automations(Command::Remove { id }),
            Do::AlertOn(id, on) => cx.ctl.friend_watch(friend_watch::Command::Switch { id, on }),
            Do::AlertEdit(w, at) => super::friend_alerts::open_edit(&ctx, &w, at),
            Do::AlertDelete(id) => cx.ctl.friend_watch(friend_watch::Command::Remove { id }),
            Do::SignIn => cx.go = Some(super::Go::VrchatAccount),
        }
    }
    // The friend alert editor (its Edit), which the friends column draws elsewhere.
    super::friend_alerts::show(ui, cx, launcher);
    notify_dialog(ui, cx, state);
}

fn notify_dialog(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    let Some(e) = state.notify.as_mut() else { return };
    let id = Id::unique(("automation-notify", e.serial));
    let friends: Vec<Person> = cx.snap.launcher.friends.iter().filter(|f| automations::is_user_id(&f.id) && !orbiters_core::service_accounts::is_service(&f.id)).map(|f| Person::new(&f.id, &f.name)).collect();
    let commands = e.commands();
    let ready = !commands.is_empty() && friend_watch::can_watch(cx.snap);
    let mut save = false;
    let mut cancel = false;
    let response = Dialog::new(id, e.origin, tr("Notify me when a friend…")).glyph(icons::BELL).subtitle(tr("Comes online, or changes status or status text")).width(540.0).footer(true).show(&ctx, |ui, part| match part {
        Part::Body => {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            auto_accept::heading(ui, tr("Friends"));
            auto_accept::people(ui, "notify-friends", &mut e.friends, &mut e.search, &friends, tr("Add a friend"), 0.0);
            auto_accept::heading(ui, tr("When they"));
            let names: Vec<String> = NOTIFY_STATES.iter().map(|w| super::friend_alerts::state_name(*w)).collect();
            let chips: Vec<Chip<'_>> = NOTIFY_STATES.iter().zip(&names).map(|(w, n)| Chip::new(n).selected(e.states.contains(w)).id_salt(("notify-state", w.key()))).collect();
            let widths: Vec<f32> = chips.iter().map(|c| c.width(ui)).collect();
            let (offsets, h) = widgets::flow(&widths, ui.available_width(), 32.0, 6.0);
            let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            for (i, chip) in chips.into_iter().enumerate() {
                if chip.show_at(ui, Rect::from_min_size(area.min + offsets[i], vec2(widths[i], 32.0))).pressed {
                    let w = NOTIFY_STATES[i];
                    if let Some(at) = e.states.iter().position(|x| *x == w) {
                        e.states.remove(at);
                    } else {
                        e.states.push(w);
                    }
                }
            }
            auto_accept::heading(ui, tr("Status text contains"));
            let width = ui.available_width();
            let (fr, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
            let mut field = ui.new_child(UiBuilder::new().max_rect(fr));
            widgets::text_field(&mut field, "automation-notify-words", &mut e.words, tr("Any words, or leave empty"), width, false);
            if e.words.chars().count() > watches::CONTAINS_MOST {
                e.words = e.words.chars().take(watches::CONTAINS_MOST).collect();
            }
            ui.add_space(6.0);
            auto_accept::para(ui, tr("With a status chosen too, both must be true."), 12.5, theme::fg_3());
            ui.add_space(10.0);
            let (row, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
            widgets::text(ui.painter(), pos2(row.left(), row.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Every time (else only once)"), 13.5));
            let mut toggle = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(row.right() - 52.0, row.top() + 4.0), row.max)));
            widgets::toggle(&mut toggle, "automation-notify-every", &mut e.every);
            ui.add_space(10.0);
            if !commands.is_empty() {
                auto_accept::para(ui, &tr_n("{count} alert will be kept", "{count} alerts will be kept", commands.len() as u64), 12.5, theme::fg_3());
            }
            ui.add_space(6.0);
        }
        Part::Footer => {
            let b = Button::new(tr("Save")).icon(icons::BELL).variant(Variant::Primary).enabled(ready).hint(tr("Choose friends, then a status or words")).id_salt("automation-notify-save").show(ui);
            if widgets::activated_fresh(&b) && ready {
                save = true;
            }
            ui.add_space(8.0);
            if Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("automation-notify-cancel").show(ui).clicked() {
                cancel = true;
            }
        }
    });
    if save {
        for c in commands {
            cx.ctl.friend_watch(c);
        }
        dialog::close(&ctx, id);
    } else if cancel {
        dialog::close(&ctx, id);
    }
    if response.closed {
        state.notify = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIRA: &str = "usr_00000000-0000-4000-8000-0000000000b1";
    const MOSS: &str = "usr_00000000-0000-4000-8000-0000000000b2";

    /// Two friends and two states are four alerts; words alone one per friend; nothing asked, none.
    #[test]
    fn a_friend_alert_made_here_is_one_per_friend_and_state() {
        let mut e = NotifyEditor::new(1, Rect::NOTHING);
        e.friends = vec![Person::new(KIRA, "Kira"), Person::new(MOSS, "Moss")];
        e.states = vec![When::JoinMe, When::Online];
        let c = e.commands();
        assert_eq!(c.len(), 4);
        assert_eq!(c[0], friend_watch::Command::Watch { friend: KIRA.into(), when: When::Online, contains: None, every: true }, "in the offered order");
        e.states.clear();
        e.words = "  gaming ".into();
        assert_eq!(e.commands(), vec![
            friend_watch::Command::Watch { friend: KIRA.into(), when: When::Any, contains: Some("gaming".into()), every: true },
            friend_watch::Command::Watch { friend: MOSS.into(), when: When::Any, contains: Some("gaming".into()), every: true },
        ]);
        e.words.clear();
        assert!(e.commands().is_empty());
    }

    /// b1216/shell [5]: the tab is there exactly when the page has something of the signed-in account to list: nothing,
    /// another account's alert and a signed-out list are no tab; an alert of the account, on or off, is.
    #[test]
    fn the_tab_shows_only_what_the_page_lists() {
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        *snap.launcher = orbiters_core::launcher::sample();
        let Source::SignedIn { user_id: me, .. } = snap.launcher.source.clone() else { panic!("the sample is signed in") };
        assert!(!any(&snap), "nothing yet: no tab");
        let watch = |account: &str, on: bool| Watch { id: 1, account: account.into(), friend: KIRA.into(), name: "Kira".into(), when: When::JoinMe, every: false, made_at: 0, armed: true, fired: 0, contains: None, on, by: Default::default() };
        snap.friend_watch.watches = vec![watch(MOSS, true)];
        assert!(!any(&snap), "another account's alert is not listed here");
        snap.friend_watch.watches = vec![watch(&me, false)];
        assert!(any(&snap), "the account's alert, even switched off, is listed: the tab shows");
        snap.launcher.source = Source::Nothing;
        assert!(!any(&snap), "signed out the page lists nothing");
    }
}
