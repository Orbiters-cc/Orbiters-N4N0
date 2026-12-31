//! The Automation tab's rules, run by the tray service (batch 1215: "The service, not the window, must run the rules"). The
//! rules and what they did live in the account's history store (`orbiters_core::automation_store`); the state carries them
//! to the window ([`Status`]). Each time Home's list or the account's place is published changed, the invite requests in it
//! are looked at ([`Controller::automations_observe`]): a request a rule answers is answered with the app's own Invite into
//! the instance the account is in, then put away as its cross would; one a rule does not answer is written down with why.
//! A request is dealt with once (its row in the store), and only while fresh ([`automations::FRESH_S`]).
//!
//! Nothing is asked of VRChat to judge a request: the account's status is the list's, the instance and who is in it the
//! game's log's ([`automations::room_of`]). What cannot be checked never invites.

use super::flows_moves::Press;
use super::{unix_ms, Controller, NoticeKind};
use crate::state::Snapshot;
use orbiters_core::launcher::{Action, InviteKind, Notice, Source, Status as Dot};
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use orbiters_n4n0_core::automations::{self, Acted, Here, Outcome, Person, Rule, SetBy, Verdict, Why};
use orbiters_core::automation_store::{Connection, Error as StoreError};
use std::collections::{HashMap, HashSet};

/// How many history rows the state carries to the window.
pub const HISTORY_SHOWN: usize = 60;

pub use crate::automations_view::{Command, Status};

#[derive(Default)]
pub(super) struct Runtime {
    /// The account whose rules are loaded, and its store (`automations_book.rs`): the one signed in, else the last one that was; empty: none
    /// ever was, and they are this computer's own.
    pub(super) account: Option<String>,
    pub(super) conn: Option<Connection>,
    /// The folder of the stores, or a test's own (`automations_book.rs`): only with it is anything open while nobody is signed in.
    pub(super) social: Option<std::path::PathBuf>,
    /// Requests dealt with in this run (also in the store).
    done: HashSet<String>,
    /// Requests whose rule could not check its conditions yet, since when (Unix seconds).
    waiting: HashMap<String, i64>,
    /// The rule deleted last, for Undo.
    gone: Option<Rule>,
    pub(super) unwritten: super::flows::Unwritten,
    /// The flows that move to and from VRCNext (`flows_moves.rs`).
    pub(super) moves: super::flows_moves::Runtime,
}

fn now_s() -> i64 {
    (unix_ms() / 1000) as i64
}

/// The account signed in here whose list is on show: rules act only with its session.
pub(crate) fn signed_in(s: &Snapshot) -> Option<&str> {
    // (With VRChat used through another of the member's computers its list is shown here, and rules and flows are that one's.)
    if s.launcher.elsewhere || s.vrchat_login.through.is_some() {
        return None;
    }
    match &s.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id),
        _ => None,
    }
}

/// What is known now to judge a request of `account`'s.
pub fn here(s: &Snapshot, account: &str, now: i64) -> Here {
    let my_status = s.launcher.me.as_ref().filter(|me| me.id == account).map(|me| if me.presence == orbiters_core::launcher::Presence::Offline { Dot::Offline } else { me.status });
    let room = match super::social::own_instance(s) {
        None => Err(Why::NoRoom),
        Some(_) => automations::room_of(&s.vrchat.world, s.vrchat.running, account),
    };
    Here { now, my_status, room }
}

/// The invite an automatic rule answers request `request` of `from` with, sent or about to be: a flow then leaves it to the rule.
pub(super) fn rule_answers(s: &Snapshot, account: &str, request: &str, from: &str, now: i64) -> bool {
    let st = &s.automations;
    st.history.iter().any(|a| a.request == request && a.outcome == Outcome::Invited)
        || matches!(automations::decide(&st.rules, account, from, &here(s, account, now)), Some((_, Verdict::Act)))
}

/// [`open_store`] before anyone signs in (an older program's store made up).
#[cfg(test)]
pub(super) fn open_store_for_tests(account: &str) -> Connection {
    open_store(account).unwrap()
}

/// The folder a test has for `account`: in the test program's own, which the next one removes.
pub(super) fn test_folder(account: &str) -> std::path::PathBuf {
    let own = orbiters_core::paths::roots().and_then(|r| r.local_data.parent()).map_or_else(std::env::temp_dir, std::path::Path::to_path_buf);
    own.join("automations").join(orbiters_core::vrchat_accounts::friend_hash(account))
}

/// The store the account's rules are kept in (a folder of its own in tests: never the person's).
pub(super) fn open_store(account: &str) -> Result<Connection, StoreError> {
    if cfg!(test) {
        return orbiters_core::history_store::open(&test_folder(account).join("history.sqlite3"));
    }
    orbiters_core::history_store::open_account(account)
}

fn read_rules(conn: &Connection) -> Result<Vec<Rule>, StoreError> {
    Ok(orbiters_core::automation_store::rules(conn)?.into_iter().filter_map(|(_, json)| serde_json::from_str(&json).ok()).collect())
}

fn read_history(conn: &Connection) -> Vec<Acted> {
    orbiters_core::automation_store::recent(conn, HISTORY_SHOWN).unwrap_or_default().iter().filter_map(|j| serde_json::from_str(j).ok()).collect()
}

impl Controller {
    /// Home's list or the account's place was published changed: the account's rules are loaded when it changed, and fresh
    /// invite requests are judged.
    pub(super) fn automations_observe(&self, s: &Snapshot) {
        self.automations_open(s, false);
        let account = signed_in(s).map(str::to_string);
        let Some(account) = account.filter(|a| self.automations.locked().account.as_ref() == Some(a)) else { return };
        let rules = self.view().automations.rules.clone();
        if !rules.iter().any(|r| r.account == account) {
            return;
        }
        let now = now_s();
        let here = here(s, &account, now);
        let mut acts = Vec::new();
        let mut written = Vec::new();
        let mut wait_again = false;
        {
            let mut rt = self.automations.locked();
            for req in s.launcher.invites.iter().filter(|i| i.kind == InviteKind::Request && !i.from_id.is_empty()) {
                if rt.done.contains(&req.id) {
                    continue;
                }
                let Some((rule, verdict)) = automations::decide(&rules, &account, &req.from_id, &here) else { continue };
                // Only what came while the rule stood and is still fresh: nothing from before, nothing hours old.
                let late = req.received_at > 0 && (now - req.received_at > automations::FRESH_S || req.received_at + 5 < rule.made_at);
                let seen = rt.conn.as_ref().is_some_and(|c| orbiters_core::automation_store::logged(c, &req.id));
                if late || seen {
                    rt.done.insert(req.id.clone());
                    continue;
                }
                let from = Person { id: req.from_id.clone(), name: req.from_name.clone() };
                match verdict {
                    Verdict::Act => {
                        rt.done.insert(req.id.clone());
                        rt.waiting.remove(&req.id);
                        acts.push((rule.id, req.id.clone(), from));
                    }
                    Verdict::No(why) if why != Why::NotFrom => {
                        rt.done.insert(req.id.clone());
                        rt.waiting.remove(&req.id);
                        written.push((Acted { request: req.id.clone(), at: now, rule: rule.id, from, outcome: Outcome::NotInvited { why } }, false));
                    }
                    Verdict::No(_) => {}
                    Verdict::Unknown(why) => {
                        let since = *rt.waiting.entry(req.id.clone()).or_insert_with(|| {
                            wait_again = true;
                            now
                        });
                        if now - since >= automations::WAIT_UNKNOWN_S {
                            rt.done.insert(req.id.clone());
                            rt.waiting.remove(&req.id);
                            written.push((Acted { request: req.id.clone(), at: now, rule: rule.id, from, outcome: Outcome::NotInvited { why } }, true));
                        }
                    }
                }
            }
        }
        for (acted, tell) in written {
            if tell {
                self.notify(NoticeKind::Warning, tr!("{name} asked for an invite; your automation did not answer: {why}", name = acted.from.name, why = match &acted.outcome { Outcome::NotInvited { why } => why.says(), Outcome::Invited => String::new() }));
            }
            self.automations_write(&acted, None);
        }
        let Some(ctl) = self.shared() else { return };
        if wait_again {
            // Looked at again once the wait is over, whatever else is published meanwhile.
            let ctl = ctl.clone();
            let _ = std::thread::Builder::new().name("automation-wait".into()).spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(automations::WAIT_UNKNOWN_S as u64 + 1));
                let s = ctl.view();
                ctl.automations_observe(&s);
            });
        }
        for (rule, request, from) in acts {
            let ctl = ctl.clone();
            let account = account.clone();
            let _ = std::thread::Builder::new().name("automation-invite".into()).spawn(move || ctl.automations_answer(rule, &account, &request, &from));
        }
    }

    /// Answers the request `request` from `from` that rule `rule` holds for: judged again right before it goes (a press on
    /// Pause, a status changed, someone left), then the app's own Invite into the account's instance, then the request put
    /// away as its cross would.
    fn automations_answer(self: &super::Shared, rule: u64, account: &str, request: &str, from: &Person) {
        let s = self.view();
        let now = now_s();
        let verdict = s.automations.rules.iter().find(|r| r.id == rule).map(|r| automations::judge(r, &from.id, &here(&s, account, now)));
        let outcome = match verdict {
            Some(Verdict::Act) => {
                let sent = self.launcher_do(Action::As { account: account.to_string(), action: Box::new(Action::Invite { to: from.id.clone(), message: None }) });
                match sent {
                    Some(Notice::Sent { .. }) => {
                        let _ = self.launcher_do(Action::As { account: account.to_string(), action: Box::new(Action::Dismiss { id: request.to_string() }) });
                        Outcome::Invited
                    }
                    Some(Notice::Failed { text, .. } | Notice::Error(text)) => Outcome::NotInvited { why: Why::Failed { text } },
                    _ => Outcome::NotInvited { why: Why::Failed { text: tr("VRChat did not take the invite").into() } },
                }
            }
            Some(Verdict::No(why) | Verdict::Unknown(why)) => Outcome::NotInvited { why },
            None => return,
        };
        let acted = Acted { request: request.to_string(), at: now, rule, from: from.clone(), outcome };
        match &acted.outcome {
            Outcome::Invited => self.notify(NoticeKind::Info, tr!("{name} asked for an invite: your automation invited them", name = from.name)),
            Outcome::NotInvited { why: why @ Why::Failed { .. } } => self.notify(NoticeKind::Warning, tr!("{name} asked for an invite; your automation could not answer: {why}", name = from.name, why = why.says())),
            Outcome::NotInvited { .. } => {}
        }
        let invited = matches!(acted.outcome, Outcome::Invited);
        self.automations_write(&acted, invited.then_some(now));
    }

    /// Writes `acted` down (once a request), and when it invited, the rule's last time and count.
    fn automations_write(&self, acted: &Acted, invited_at: Option<i64>) {
        let mut rules = None;
        // Read before the store is held: the state is never read under this lock.
        let mut all = self.view().automations.rules.clone();
        {
            let rt = self.automations.locked();
            if let Some(conn) = rt.conn.as_ref() {
                let json = serde_json::to_string(acted).unwrap_or_default();
                if let Err(e) = orbiters_core::automation_store::log(conn, &acted.request, acted.at, acted.rule, &json) {
                    orbiters_core::log_warn!("automations: not written ({e})", e = e); // i18n: not shown (the log)
                }
                if let Some(at) = invited_at {
                    if let Some(r) = all.iter_mut().find(|r| r.id == acted.rule) {
                        r.last_acted = Some(at);
                        r.acted = r.acted.saturating_add(1);
                        let _ = orbiters_core::automation_store::put(conn, r.id, &serde_json::to_string(r).unwrap_or_default());
                    }
                    rules = Some(std::mem::take(&mut all));
                }
            }
        }
        let acted = acted.clone();
        self.update(|s| {
            let st = &mut s.automations;
            if let Some(rules) = rules {
                st.rules = rules;
            }
            st.history.retain(|a| a.request != acted.request);
            st.history.insert(0, acted);
            st.history.truncate(HISTORY_SHOWN);
        });
    }

    /// The rules and history of `account` (none: none signed in) read from its store into the state.
    /// Pictures of the page: the rules and history the scene's state holds are `account`'s, none read from a store.
    pub(crate) fn automations_stand_in(&self, account: &str) {
        self.automations.locked().account = Some(account.to_string());
    }

    #[cfg(test)]
    pub(super) fn automations_load(&self, account: Option<&str>) {
        self.automations_load_with(account, self.flow_writes.locked());
    }

    /// `writes`: `flow_writes`, held until the account's flows are on show.
    pub(super) fn automations_load_with(&self, account: Option<&str>, writes: std::sync::MutexGuard<'_, ()>) {
        let (conn, rules, history, problem) = match account {
            None => (None, Vec::new(), Vec::new(), None),
            Some(a) => match self.automations_store(a).and_then(|c| read_rules(&c).map(|r| (c, r))) {
                Ok((conn, rules)) => {
                    let history = read_history(&conn);
                    (Some(conn), rules, history, None)
                }
                Err(e) => {
                    orbiters_core::log_warn!("automations: the store could not be read ({e})", e = e); // i18n: not shown (the log)
                    (None, Vec::new(), Vec::new(), Some(tr("Your automations could not be read on this computer.").to_string()))
                }
            },
        };
        {
            let mut rt = self.automations.locked();
            rt.account = account.map(str::to_string);
            rt.conn = conn;
            rt.done.clear();
            rt.waiting.clear();
            rt.gone = None;
            rt.moves = Default::default();
        }
        let others = account.map_or(0, |a| self.automations_others(a));
        let asks = account.map(|a| self.moves_load(a)).unwrap_or_default();
        let (vrcnext, moves, moves_lost) = account.map(|a| self.moves_shown(a)).unwrap_or_default();
        let account = account.map(str::to_string);
        let super::flows::Read { flows, newer, ran, switches, hooks, board, came, mine } = self.flows_read();
        let chatgpt = self.chatgpt_read();
        self.update(|s| s.automations = Status { account, others, rules, history, problem, flows, newer, ran, asks: Vec::new(), tried: None, saved: None, switches, hooks, away: Vec::new(), running: Vec::new(), board, came, mine, parameters: None, deaf: Vec::new(), vrcnext, moves, moves_lost, chatgpt: crate::automations_view::ChatGpt { on: chatgpt, connected: false, ..s.automations.chatgpt.clone() } });
        drop(writes);
        self.flows_were_running();
        self.messages_look_again();
        self.moves_ask(asks);
        self.moves_go_on();
    }

    /// The assistant's auto_accept (after the owner's yes): the names said found among the friends (and, for who must be
    /// there or away, whoever is in the instance now too), then kept as the tab's Save keeps a rule, set by the assistant.
    pub(super) fn automations_assistant_add(&self, intent: &orbiters_n4n0_core::intents::Intent) -> Result<serde_json::Value, String> {
        use orbiters_n4n0_core::automations::{Condition, Trigger};
        use orbiters_n4n0_core::context::{data, quoted, NAME_CHARS};
        let mut rule = intent.auto_accept_rule().ok_or("Not an auto_accept.")?; // i18n: not shown
        let s = self.view();
        let account = signed_in(&s).ok_or("Automations act for the VRChat account signed in in Orbiters - N4N0: none is (Settings, VRChat account).")?.to_string(); // i18n: not shown
        let friends: Vec<(&str, &str)> = s.launcher.friends.iter().filter(|f| automations::is_user_id(&f.id)).map(|f| (f.id.as_str(), f.name.as_str())).collect();
        let mut anyone = friends.clone();
        anyone.extend(s.vrchat.world.players.iter().filter(|(id, _)| automations::is_user_id(id) && **id != account && !friends.iter().any(|f| f.0 == id.as_str())).map(|(id, n)| (id.as_str(), n.as_str())));
        let find = |people: &[Person], among: &[(&str, &str)]| -> Result<Vec<Person>, String> {
            people.iter().map(|p| orbiters_n4n0_core::names::pick(&p.name, among.iter().copied(), |n| quoted(n, NAME_CHARS)).map(|(id, name)| Person { id, name })).collect()
        };
        let Trigger::InviteRequest { from } = &rule.trigger;
        rule.trigger = Trigger::InviteRequest { from: find(from, &friends)? };
        for c in &mut rule.conditions {
            if let Condition::Present { people } | Condition::Absent { people } = c {
                *people = find(people, &anyone)?;
            }
        }
        rule.until = intent.auto_accept_minutes().map(|m| now_s() + i64::from(m) * 60);
        let kept = self.automations_do(Command::Save { rule }, SetBy::Assistant)?.ok_or("Not kept.")?; // i18n: not shown
        Ok(serde_json::json!({ "kept": true, "does": data(&kept.title(), 200), "conditions": kept.conditions.iter().map(|c| data(&c.says(), 200)).collect::<Vec<_>>(), "until": kept.until, "listed_on": "the Automation tab, where it can be paused, edited or deleted" })) // i18n: not shown
    }

    /// The assistant's automations: the rules kept, numbered as stop_automation takes them.
    pub(super) fn automations_list(&self) -> serde_json::Value {
        use orbiters_n4n0_core::context::data;
        let s = self.view();
        let now = now_s();
        let items: Vec<serde_json::Value> = s
            .automations
            .rules
            .iter()
            .enumerate()
            .map(|(i, r)| {
                serde_json::json!({
                    "index": i + 1,
                    "does": data(&r.title(), 200),
                    "conditions": r.conditions.iter().map(|c| data(&c.says(), 200)).collect::<Vec<_>>(),
                    "on": r.live(now),
                    "paused": r.paused,
                    "ended": r.ended(now),
                    "set_by": match r.by { SetBy::Me => "owner", SetBy::Assistant => "assistant" }, // i18n: not shown
                    "until": r.until,
                    "invited": r.acted,
                })
            })
            .collect();
        serde_json::json!({ "automations": items, "friend_alerts": "listed by watches" }) // i18n: not shown
    }

    /// The assistant's stop_automation: the rule numbered `index` in the automations list removed.
    pub(super) fn automations_stop(&self, index: usize) -> Result<serde_json::Value, String> {
        let id = self.view().automations.rules.get(index.wrapping_sub(1)).map(|r| r.id).ok_or("No automation by that number: call automations first.")?; // i18n: not shown
        self.automations_do(Command::Remove { id }, SetBy::Assistant)?;
        Ok(serde_json::json!({ "removed": true }))
    }

    /// A press in the window.
    pub fn automations_command(&self, command: Command) {
        let flow = matches!(command, Command::SaveFlow { .. } | Command::FlowOn { .. } | Command::RemoveFlow { .. } | Command::RunFlow { .. } | Command::StopFlow { .. } | Command::Back { .. } | Command::BackFlow { .. } | Command::Bring { .. } | Command::Give { .. } | Command::MoveBack { .. } | Command::MoveStop { .. } | Command::MoveKeep { .. } | Command::ChatGptOn { .. } | Command::HookAdd { .. } | Command::HookRemove { .. } | Command::Mine { .. } | Command::MineGone { .. });
        if let (Err(why), true) = (self.automations_do(command, SetBy::Me), flow) {
            self.notify(NoticeKind::Error, why);
        }
    }

    /// Carries out `command` for the account signed in, made by `by` (a new rule only). The rule kept, or why not.
    pub(super) fn automations_do(&self, command: Command, by: SetBy) -> Result<Option<Rule>, String> {
        let s = self.view();
        self.automations_open(&s, true);
        let signed = signed_in(&s).map(str::to_string);
        // Whose they are; what is kept of flows needs nobody signed in.
        let account = self.automations.locked().account.clone().filter(|a| signed.as_ref().is_none_or(|s| s == a));
        let account = account.ok_or_else(|| tr("Sign in to VRChat in Settings first").to_string())?;
        let now = now_s();
        let mut rules = self.view().automations.rules.clone();
        let kept = match command {
            Command::Save { mut rule } => {
                // It answers with the account's own invites: a new one is made with it there.
                if signed.is_none() && !rules.iter().any(|r| r.id == rule.id) {
                    return Err(tr("Sign in to VRChat in Settings first").into());
                }
                rule.account = account.clone();
                match rules.iter().find(|r| r.id == rule.id && rule.id != 0) {
                    Some(old) => {
                        // Edited: who made it, when, and what it did stay.
                        (rule.by, rule.made_at, rule.last_acted, rule.acted) = (old.by, old.made_at, old.last_acted, old.acted);
                    }
                    None => {
                        if rules.len() >= automations::RULES_MOST {
                            return Err(tr("You have 100 automations: remove one first").into());
                        }
                        rule.id = rules.iter().map(|r| r.id).max().unwrap_or(0) + 1;
                        (rule.by, rule.made_at, rule.last_acted, rule.acted, rule.paused) = (by, now, None, 0, false);
                    }
                }
                rule.valid().map_err(str::to_string)?;
                rules.retain(|r| r.id != rule.id);
                rules.push(rule.clone());
                rules.sort_by_key(|r| r.id);
                Some(rule)
            }
            // The flows' (controller/flows.rs).
            Command::SaveFlow { flow, instead_of, token } => {
                let id = self.flows_save(*flow, instead_of, by)?;
                self.update(|s| s.automations.saved = Some(crate::automations_view::Saved { token, id }));
                return Ok(None);
            }
            Command::FlowOn { id, on } => return self.flows_switch(id, on).map(|()| None),
            Command::RemoveFlow { id } => return self.flows_remove(id).map(|()| None),
            Command::BackFlow { id } => return self.flows_back(id).map(|()| None),
            Command::RunFlow { id } => return self.flows_press(id).map(|()| None),
            Command::StopFlow { id } => return self.flows_stop(id).map(|()| None),
            Command::Board { board } => return self.flows_board(board).map(|()| None),
            Command::Came { came } => return self.came(came).map(|()| None),
            Command::Mine { mine } => return self.mine_keep(mine).map(|()| None),
            Command::MineGone { id } => return self.mine_gone(&id).map(|()| None),
            Command::Parameters => {
                self.flows_look();
                return Ok(None);
            }
            // ChatGPT (controller/chatgpt.rs).
            Command::ChatGpt | Command::Orbiters => {
                if let Some(ctl) = self.self_weak.upgrade() {
                    if command == Command::ChatGpt { ctl.chatgpt_look() } else { ctl.chatgpt_choices() }
                }
                return Ok(None);
            }
            Command::ChatGptOn { on } => return self.chatgpt_switch(on).map(|()| None),
            // Discord's channels (controller/flows_also.rs).
            Command::HookAdd { address, name } => return self.flows_hook_add(&address.0, &name).map(|()| None),
            Command::HookRemove { id } => return self.flows_hook_remove(&id).map(|()| None),
            // Those that move to and from VRCNext (controller/flows_moves.rs).
            Command::Vrcnext => {
                self.moves_look();
                return Ok(None);
            }
            Command::Bring { theirs } => return self.moves_press(Press::Bring(theirs)).map(|()| None),
            Command::Give { own } => return self.moves_press(Press::Give(own)).map(|()| None),
            Command::MoveBack { id } => return self.moves_press(Press::Back(id)).map(|()| None),
            Command::MoveStop { id } => return self.moves_press(Press::Stop(id)).map(|()| None),
            Command::MoveKeep { id, way } => return self.moves_press(Press::Keep(id, way)).map(|()| None),
            Command::Try { flow, token } => {
                self.flows_try(*flow, token);
                return Ok(None);
            }
            Command::Answer { ask, yes } => {
                self.flows_answer(ask, yes);
                return Ok(None);
            }
            Command::Pause { id, paused } => {
                let r = rules.iter_mut().find(|r| r.id == id).ok_or_else(|| tr("That automation is gone").to_string())?;
                r.paused = paused;
                Some(r.clone())
            }
            Command::Back { id } => {
                let gone = self.automations.locked().gone.take_if(|r| r.id == id && r.account == account);
                let mut rule = gone.ok_or_else(|| tr("That automation is gone").to_string())?;
                // Another one was made meanwhile and took its number.
                if rules.iter().any(|r| r.id == rule.id) {
                    rule.id = rules.iter().map(|r| r.id).max().unwrap_or(0) + 1;
                }
                rules.push(rule.clone());
                rules.sort_by_key(|r| r.id);
                Some(rule)
            }
            Command::Remove { id } => {
                let Some(at) = rules.iter().position(|r| r.id == id) else {
                    return Err(tr("That automation is gone").into());
                };
                let gone = rules.remove(at);
                let mut rt = self.automations.locked();
                if let Some(conn) = rt.conn.as_ref() {
                    orbiters_core::automation_store::remove(conn, id).map_err(|_| tr("Your automations could not be saved on this computer.").to_string())?;
                }
                rt.gone = Some(gone);
                drop(rt);
                self.update(|s| s.automations.rules = rules);
                return Ok(None);
            }
        };
        if let Some(rule) = &kept {
            let rt = self.automations.locked();
            let saved = rt.conn.as_ref().map(|c| orbiters_core::automation_store::put(c, rule.id, &serde_json::to_string(rule).unwrap_or_default()));
            if !matches!(saved, Some(Ok(()))) {
                drop(rt);
                self.notify(NoticeKind::Error, tr("Your automations could not be saved on this computer."));
                return Err(tr("Your automations could not be saved on this computer.").into());
            }
        }
        self.update(|s| s.automations.rules = rules);
        // A rule made while a request waits answers it at once.
        let s = self.view();
        self.automations_observe(&s);
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::{Friend, Invite, Presence};
    use orbiters_n4n0_core::automations::{Act, Condition, Trigger};

    const ME: &str = "usr_00000000-0000-4000-8000-00000000aa01";
    const KIRA: &str = "usr_00000000-0000-4000-8000-00000000bb01";

    fn rule(conditions: Vec<Condition>) -> Rule {
        Rule { id: 0, account: String::new(), trigger: Trigger::InviteRequest { from: vec![Person::new(KIRA, "Kira")] }, conditions, act: Act::InviteToMyInstance, until: None, by: SetBy::Me, made_at: 0, paused: false, last_acted: None, acted: 0 }
    }

    fn signed(s: &mut Snapshot) {
        signed_as(s, ME);
    }

    fn signed_as(s: &mut Snapshot, me: &str) {
        s.launcher.source = Source::SignedIn { user_id: me.into(), name: "Me".into() };
        s.launcher.me = Some(Friend { id: me.into(), name: "Me".into(), status: Dot::JoinMe, presence: Presence::InGame, ..Default::default() });
    }

    fn in_room(s: &mut Snapshot) {
        in_room_as(s, ME);
    }

    fn in_room_as(s: &mut Snapshot, me: &str) {
        let w = &mut s.vrchat.world;
        w.world_id = Some("wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b".into());
        w.instance = Some(format!("12345~private({me})~region(eu)"));
        (w.in_world, w.arrived, w.local_player) = (true, true, Some("Me".into()));
        w.players.insert(me.into(), "Me".into());
        s.vrchat.running = true;
    }

    /// What is known for a request comes from the list (status) and the game's log (the instance), for the account itself.
    #[test]
    fn what_is_known_comes_from_the_list_and_the_log() {
        let mut s = Snapshot::new(Default::default());
        signed(&mut s);
        assert_eq!(here(&s, ME, 5).room, Err(Why::NoRoom), "the game not running");
        assert_eq!(here(&s, ME, 5).my_status, Some(Dot::JoinMe));
        in_room(&mut s);
        let h = here(&s, ME, 5);
        assert!(h.room.as_ref().is_ok_and(|r| r.people.len() == 1), "{h:?}");
        s.launcher.me.as_mut().unwrap().presence = Presence::Offline;
        assert_eq!(here(&s, ME, 5).my_status, Some(Dot::Offline));
        s.launcher.me = None;
        assert_eq!(here(&s, ME, 5).my_status, None);
    }

    /// The window's Save keeps a rule for the account signed in, numbered, made by the person; a rule that cannot hold is
    /// refused; Pause and Remove change it; nothing is kept with nobody signed in.
    /// VRChat used through another of the member's computers: the friends show here too, and nothing acts for the account from here, or
    /// both would.
    #[test]
    fn nothing_acts_here_for_an_account_signed_in_elsewhere() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.update(|s| {
            signed(s);
            in_room(s);
        });
        assert_eq!(signed_in(&ctl.view()), Some(ME));
        ctl.update(|s| s.vrchat_login.through = Some(crate::controller::vrchat_login::Through { device: "d1".into(), name: "Desk".into(), live: true, acts: Default::default() }));
        assert_eq!(signed_in(&ctl.view()), None);
        assert!(ctl.automations_do(Command::Save { rule: rule(vec![]) }, SetBy::Me).is_err());
        ctl.update(|s| {
            s.vrchat_login.through = None;
            s.launcher.elsewhere = true;
        });
        assert_eq!(signed_in(&ctl.view()), None, "by the list alone, which may come first");
    }

    #[test]
    fn rules_are_kept_paused_and_removed() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        assert!(ctl.automations_do(Command::Save { rule: rule(vec![]) }, SetBy::Me).is_err(), "nobody signed in");
        ctl.update(|s| signed(s));
        let kept = ctl.automations_do(Command::Save { rule: rule(vec![Condition::FewerThan { players: 8 }]) }, SetBy::Assistant).unwrap().unwrap();
        assert_eq!((kept.id, kept.account.as_str(), kept.by), (1, ME, SetBy::Assistant));
        assert!(ctl.automations_do(Command::Save { rule: rule(vec![Condition::MyStatus { any_of: vec![] }]) }, SetBy::Me).is_err());
        ctl.automations_do(Command::Pause { id: 1, paused: true }, SetBy::Me).unwrap();
        assert!(ctl.view().automations.rules[0].paused);
        // Edited: who made it stays.
        let edited = Rule { id: 1, conditions: vec![], ..kept.clone() };
        ctl.automations_do(Command::Save { rule: edited }, SetBy::Me).unwrap();
        assert_eq!(ctl.view().automations.rules[0].by, SetBy::Assistant);
        // Kept in the store: read again from it.
        ctl.automations_load(None);
        assert!(ctl.view().automations.rules.is_empty());
        ctl.automations_load(Some(ME));
        assert_eq!(ctl.view().automations.rules.len(), 1);
        ctl.automations_do(Command::Remove { id: 1 }, SetBy::Me).unwrap();
        assert!(ctl.view().automations.rules.is_empty());
        ctl.automations_load(Some(ME));
        assert!(ctl.view().automations.rules.is_empty(), "removed from the store too");
        ctl.automations_load(None);
        let _ = std::fs::remove_dir_all(test_folder(ME));
    }

    /// A request a rule's conditions do not hold for is written down with why, once, and nobody is invited; an old request is
    /// left alone.
    #[test]
    fn a_request_the_rule_does_not_hold_for_is_written_down_once() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        const ME2: &str = "usr_00000000-0000-4000-8000-00000000aa02";
        ctl.update(|s| {
            signed_as(s, ME2);
            in_room_as(s, ME2);
        });
        ctl.automations_do(Command::Save { rule: rule(vec![Condition::MyStatus { any_of: vec![Dot::Busy] }]) }, SetBy::Me).unwrap();
        let made = ctl.view().automations.rules[0].made_at;
        let request = |id: &str, at: i64| Invite { id: id.into(), kind: InviteKind::Request, from_id: KIRA.into(), from_name: "Kira".into(), from_icon: String::new(), place: None, message: String::new(), received_at: at, photo: None };
        ctl.update(|s| s.launcher.invites = vec![request("not_new", made + 1), request("not_old", made - 3_600)]);
        let s = ctl.view();
        ctl.automations_observe(&s);
        let history = ctl.view().automations.history.clone();
        assert_eq!(history.len(), 1, "{history:?}");
        assert_eq!(history[0].outcome, Outcome::NotInvited { why: Why::Status { is: Dot::JoinMe } });
        ctl.automations_observe(&ctl.view());
        assert_eq!(ctl.view().automations.history.len(), 1, "once");
        ctl.automations_load(None);
        let _ = std::fs::remove_dir_all(test_folder(ME2));
    }

    /// The assistant's auto_accept keeps the tab's own kind of rule, said set by it, with the friend found by name; its list
    /// and its stop read and change the same rules; a name that is no friend keeps nothing.
    #[test]
    fn the_assistant_keeps_lists_and_stops_the_same_rules() {
        use orbiters_n4n0_core::intents::parse;
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        const ME3: &str = "usr_00000000-0000-4000-8000-00000000aa03";
        ctl.update(|s| {
            signed_as(s, ME3);
            s.launcher.friends = vec![Friend { id: KIRA.into(), name: "Kira".into(), ..Default::default() }].into();
        });
        let ask = |input: serde_json::Value| parse("orbiters_friends", &input).unwrap().unwrap();
        ctl.automations_assistant_add(&ask(serde_json::json!({ "intent": "auto_accept", "friends": ["kira"], "minutes": 30, "fewer_than": 10 }))).unwrap();
        let r = ctl.view().automations.rules[0].clone();
        assert_eq!((r.by, r.people()[0].id.as_str(), r.conditions.clone()), (SetBy::Assistant, KIRA, vec![Condition::FewerThan { players: 10 }]));
        assert!(r.until.is_some_and(|u| u > r.made_at), "for 30 minutes");
        let listed = ctl.automations_list();
        assert_eq!(listed["automations"][0]["set_by"], "assistant");
        assert!(ctl.automations_stop(2).is_err());
        ctl.automations_stop(1).unwrap();
        assert!(ctl.view().automations.rules.is_empty());
        assert!(ctl.automations_assistant_add(&ask(serde_json::json!({ "intent": "auto_accept", "friends": ["Nobody at all"] }))).is_err());
        assert!(ctl.view().automations.rules.is_empty(), "nothing kept");
        ctl.automations_load(None);
        let _ = std::fs::remove_dir_all(test_folder(ME3));
    }
}
