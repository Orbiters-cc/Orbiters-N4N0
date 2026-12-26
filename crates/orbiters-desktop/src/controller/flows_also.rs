//! What flows do besides (batch 1237, slice 6; the blocks: `orbiters_n4n0_core::flows::also`): the account's texts and home world, answers,
//! Discord, closing VRChat, waiting until something holds, and the pads and knobs that start them.
//!
//! Discord: a channel's address is a secret. It is sealed in the account's store on this computer ([`HOOKS`]) and opened for the moment of a
//! post alone; a flow, the window and the log have the channel's number and the person's name for it. Every post is asked about, with the
//! very words that go out ([`Run::said`]), and is sent to Discord's own address and nowhere else.

use super::flows::{around, facts, now_s, offset, Later};
use super::midi::{self, No};
use super::{Controller, Shared};
use crate::automations_view::Device;
use crate::state::Snapshot;
use orbiters_core::history_store::{meta, set_meta};
use orbiters_core::launcher::{Action, InstanceAccess, Notice, ProfileEdit, Saving};
use orbiters_core::locks::*;
use orbiters_core::log_warn;
use orbiters_i18n::tr;
use orbiters_n4n0_core::automations::{Here, Person, Why};
use orbiters_n4n0_core::flows::also::{self, Hook};
use orbiters_n4n0_core::flows::feels;
use orbiters_n4n0_core::flows::osc::{self, Arg, Mouth};
use orbiters_n4n0_core::flows::{self, Cause, Check, Flow, Moment, Run, Start, Step, Went};
use orbiters_n4n0_core::routes;
use orbiters_n4n0_core::senses::{Feel, Felt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

/// The account's Discord channels, in its store beside its flows.
pub(super) const HOOKS: &str = "flow_hooks"; // i18n: not shown (a store's key)
const SEAL: &[u8] = b"orbiters-flow-hooks-v1"; // i18n: not shown (a seal's label)
/// The most channels an account keeps, and the longest name of one.
const HOOKS_MOST: usize = 30;
const HOOK_NAME_MOST: usize = 40;
/// How often it is looked whether what a run waits for holds (seconds).
pub(super) const LOOK_S: i64 = 5;
/// The most characters of a post Discord takes, and of one shown in a question.
const DISCORD_MOST: usize = 2_000;
const SHOWN_MOST: usize = 140;

/// A channel as it is kept.
#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    id: String,
    name: String,
    sealed: String,
}

/// What flows do outside VRChat's website and this program: this computer's, or a test's.
pub(super) trait Outside: Send + Sync {
    /// Posts `body` to a channel's address; Discord's status, none: it could not be reached.
    fn post(&self, address: &str, body: &str) -> Option<u16>;
    fn close(&self, ctl: &Controller, pid: Option<u32>) -> Result<(), String>;
}

#[cfg_attr(test, allow(dead_code))]
struct This;

impl Outside for This {
    fn post(&self, address: &str, body: &str) -> Option<u16> {
        // Nothing else than Discord is ever posted to, whatever the store says.
        let (_, address) = also::webhook(address)?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .middleware(orbiters_core::origin::guard)
            .tls_config(orbiters_core::http_tls())
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        // The error is not written down: it could name the address.
        agent.post(&address).header("Content-Type", "application/json").send(body.as_bytes()).ok().map(|r| r.status().as_u16()) // i18n: not shown (a header)
    }

    /// On a Mac the game Home started alone, by the engine's own Quit.
    #[cfg(target_os = "macos")]
    fn close(&self, ctl: &Controller, _: Option<u32>) -> Result<(), String> {
        ctl.close_home_vrchat()
    }

    #[cfg(not(target_os = "macos"))]
    fn close(&self, _: &Controller, pid: Option<u32>) -> Result<(), String> {
        if !cfg!(windows) || orbiters_home::sandbox().is_some() || crate::steamvr_start::sandbox_test_app() {
            return Err(tr("VRChat can only be closed from here on Windows").into());
        }
        super::quit_all::close_vrchat(pid)
    }
}

/// None is set in a test that wants none: nothing leaves it.
fn outside(set: &Option<Arc<dyn Outside>>) -> Option<Arc<dyn Outside>> {
    #[cfg(test)]
    return set.clone();
    #[cfg(not(test))]
    return Some(set.clone().unwrap_or_else(|| Arc::new(This)));
}

/// Someone else's words among the person's own: shown by Discord as they are, never as a mention, a link or a heading.
fn escaped(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    for c in words.chars() {
        match c {
            c if c.is_control() => out.push(' '),
            '\\' | '*' | '_' | '~' | '`' | '|' | '>' | '#' | '[' | ']' | '(' | ')' | '<' | '@' | ':' | '-' | '+' => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out
}

fn cut(words: &str, most: usize) -> String {
    if words.chars().count() <= most {
        return words.to_string();
    }
    format!("{}…", words.chars().take(most - 1).collect::<String>().trim_end())
}

/// What is posted to Discord: the person's words and, when they asked for it, where they are.
fn post_of(s: &Snapshot, run: &Run, text: &str, card: bool) -> Value {
    let facts = facts(s, run, now_s());
    let words = cut(&also::fill_with(text.trim(), run, &facts, escaped), DISCORD_MOST);
    // Nobody is pinged by a flow, whatever the text says.
    let mut body = json!({ "content": words, "allowed_mentions": { "parse": [] } }); // i18n: not shown (Discord's own words)
    if card {
        body["embeds"] = json!([card_of(s, &facts)]); // i18n: not shown (Discord's own words)
    }
    body
}

/// The world, the kind of instance and how many are in it; the way in only of an instance anyone may enter.
fn card_of(s: &Snapshot, facts: &flows::Facts) -> Value {
    let place = super::social::own_instance(s);
    let Some((world, instance)) = place.as_deref().and_then(|p| p.split_once(':')) else {
        return json!({ "title": tr("In no world") }); // i18n: not shown (the key)
    };
    let name = if facts.world.is_empty() { tr("a private world").to_string() } else { facts.world.clone() };
    let mut card = json!({ "title": cut(&escaped(&name), 250), "description": says_there(facts) }); // i18n: not shown (the keys)
    let open = matches!(orbiters_core::launcher_feed::access(instance).0, InstanceAccess::Public | InstanceAccess::GroupPublic);
    if open {
        card["url"] = json!(format!("https://vrchat.com/home/launch?worldId={world}&instanceId={instance}")); // i18n: not shown (an address)
    }
    card
}

/// "Friends+ · 12 people".
fn says_there(facts: &flows::Facts) -> String {
    let people = facts.people.map(|n| orbiters_i18n::tr_n("{count} person", "{count} people", n as u64));
    Some(facts.access.clone()).filter(|a| !a.is_empty()).into_iter().chain(people).collect::<Vec<_>>().join(" · ")
}

/// `step` with its words as they go out, for the question: a post's are written there and then.
pub(super) fn shown(s: &Snapshot, run: &Run, step: &Step) -> (Step, Option<String>) {
    match step {
        Step::Discord { hook, text, card } => {
            let read = cut(&flows::plain(&also::fill_in(text.trim(), run, &facts(s, run, now_s()))), SHOWN_MOST);
            (Step::Discord { hook: hook.clone(), text: read, card: *card }, Some(post_of(s, run, text, *card).to_string()))
        }
        step => (step.clone(), None),
    }
}

impl Controller {
    fn flows_outside(&self) -> Result<Arc<dyn Outside>, String> {
        outside(&self.flows.locked().outside).ok_or_else(|| "nothing leaves this test".into()) // i18n: not shown (a test's own)
    }

    /// Why `step` cannot be done now, known before anyone is asked about it.
    pub(super) fn flows_ready(&self, step: &Step) -> Result<(), String> {
        let s = self.view();
        match step {
            Step::Close if !s.vrchat.running => Err(tr("VRChat was not running").into()),
            Step::Discord { hook, .. } if !s.automations.hooks.iter().any(|h| h.id == hook.id) => Err(no_channel(&hook.name)),
            Step::Bring { .. } if super::social::own_instance(&s).is_none() => Err(tr("You were in no world").into()),
            _ => Ok(()),
        }
    }

    /// The steps of this module, but the one that waits.
    pub(super) fn flows_also(self: &Shared, account: &str, run: &Run, at: usize, step: &Step) -> Result<(), String> {
        match step {
            Step::StatusText { text } => self.flows_profile(account, ProfileEdit::StatusText(text.trim().to_string())),
            Step::Bio { text } => self.flows_profile(account, ProfileEdit::Bio(text.trim().to_string())),
            Step::Home { world } => {
                let here = || super::social::own_instance(&self.view()).and_then(|p| p.split_once(':').map(|(w, _)| w.to_string()));
                let id = world.as_ref().map(|w| w.id.clone()).or_else(here).ok_or_else(|| tr("You were in no world").to_string())?;
                self.flows_may_ask()?;
                self.launcher_home_world(&id, account)
            }
            Step::AskInvite { to, text } => {
                let to: Vec<Person> = to.clone().map_or_else(|| run.people.iter().take(flows::INVITE_MOST).cloned().collect(), |p| vec![p]);
                to.iter().try_for_each(|p| self.flows_asks_in(account, p, text.trim()))
            }
            Step::Answer { text } => {
                let (id, request) = match &run.cause {
                    Cause::Request { id } => (id, true),
                    Cause::Invited { id, .. } => (id, false),
                    _ => return Ok(()),
                };
                self.flows_may_ask()?;
                self.launcher_answer(id, request, text.trim(), account)?;
                let _ = self.launcher_do(Action::As { account: account.to_string(), action: Box::new(Action::Dismiss { id: id.clone() }) });
                Ok(())
            }
            Step::Bring { people } => people.iter().take(flows::INVITE_MOST).try_for_each(|p| self.flows_invites(account, &p.id)),
            Step::Discord { hook, text, card } => {
                let said = run.said.iter().find(|(i, _)| *i == at).map(|(_, body)| body.clone());
                self.flows_posts(account, hook, &said.unwrap_or_else(|| post_of(&self.view(), run, text, *card).to_string()))
            }
            Step::Close => {
                let pid = self.view().vrchat.pid;
                self.flows_outside()?.close(self, pid)
            }
            _ => Ok(()),
        }
    }

    /// `person` asked for an invite, with `text` when there is one.
    fn flows_asks_in(self: &Shared, account: &str, person: &Person, text: &str) -> Result<(), String> {
        self.flows_may_ask()?;
        let to = person.id.clone();
        let action = if text.is_empty() { Action::RequestInvite { to } } else { Action::RequestInviteSaying { to, message: text.to_string() } };
        match self.launcher_do(Action::As { account: account.to_string(), action: Box::new(action) }) {
            Some(Notice::Sent { .. }) => Ok(()),
            Some(Notice::Failed { text, .. } | Notice::Error(text)) => Err(text),
            Some(Notice::CoolingDown { .. }) => Err(tr("You asked a moment ago: VRChat lets you ask again in a little while.").into()),
            None => Err(tr("VRChat did not take the change. Try again in a moment.").into()),
        }
    }

    /// The account's status, its text or its bio set, unless it is so already; VRChat's own words when it would not.
    pub(super) fn flows_profile(self: &Shared, account: &str, edit: ProfileEdit) -> Result<(), String> {
        let act = |action: Action| drop(self.launcher_do(Action::As { account: account.to_string(), action: Box::new(action) }));
        let s = self.view();
        let me = s.launcher.me.as_ref().filter(|me| me.id == account);
        let bio = s.launcher.mine.as_ref().filter(|m| m.loaded).map(|m| m.bio.clone());
        let already = match &edit {
            ProfileEdit::Status(status) => me.is_some_and(|me| me.status == *status),
            ProfileEdit::StatusText(text) => me.is_some_and(|me| me.status_text == *text),
            ProfileEdit::Bio(text) => bio.as_ref() == Some(text),
            _ => false,
        };
        drop(s);
        if already {
            return Ok(());
        }
        self.flows_may_ask()?;
        // A bio is only ever changed from the one VRChat gave.
        if matches!(edit, ProfileEdit::Bio(_)) && bio.is_none() {
            act(Action::ReadMine);
        }
        // The app's own pace of changes to a profile: a few seconds after another one, waited out.
        let mine = self.view().launcher.mine.as_ref().map(|m| (m.next_change_at, m.answered));
        let (next, answered) = mine.unwrap_or_default();
        let wait = next.map_or(0, |at| (at - now_s()).clamp(0, 6));
        if wait > 0 {
            std::thread::sleep(Duration::from_secs(wait as u64));
        }
        act(Action::EditProfile(edit));
        let s = self.view();
        match s.launcher.mine.as_ref().filter(|m| m.answered != answered).and_then(|m| m.saving.as_ref()) {
            Some(Saving::Saved(_)) => Ok(()),
            Some(Saving::Failed(_, text)) => Err(text.clone()),
            _ => Err(tr("VRChat did not take the change. Try again in a moment.").into()),
        }
    }

    // ---- Waiting until something holds ------------------------------------------------------------------------------------------------

    /// [`around`], what was last heard where `flow` checks OSC, and whether what it feels is so.
    pub(super) fn flows_around(&self, s: &Snapshot, account: &str, flow: &Flow, people: &[Person]) -> flows::Around {
        // One after the other: the senses are never asked while the flows are held.
        let osc = self.flows.locked().engine.last_heard(flow);
        let felt = feels::feels_of(flow).filter(Feel::lasts).filter_map(|f| self.senses_now(&f).map(|is| (f, is))).collect();
        flows::Around { osc, felt, ..around(s, account, flow, people) }
    }

    /// What is known now, for the checks of `flow` about `people`.
    fn flows_moment(&self, account: &str, flow: &Flow, people: &[Person]) -> Moment {
        let (s, now) = (self.view(), now_s());
        let here: Here = super::automations::here(&s, account, now);
        Moment::new(here, s.vrchat.running, self.flows_around(&s, account, flow, people), &offset)
    }

    /// Whether what a run waits for holds now, and for whom of its people.
    pub(super) fn flows_come(&self, account: &str, flow: &Flow, check: &Check, people: &[Person]) -> Result<Vec<Person>, Why> {
        Flow::come(check, people, &self.flows_moment(account, flow, people))
    }

    /// Whether `checks` of a step of `flow` hold now, and for whom.
    pub(super) fn flows_hold(&self, account: &str, flow: &Flow, checks: &[Check], people: &[Person]) -> Result<Vec<Person>, Why> {
        Flow::holds(checks, people, &self.flows_moment(account, flow, people))
    }

    /// `later` waits for its step to hold: it goes on, waits on, or its time is over.
    pub(super) fn flows_until(self: &Shared, account: &str, flow: &Flow, mut later: Later, over: i64) {
        let Some(Step::Until { check, minutes }) = later.walk.step(&later.steps) else { return };
        let now = now_s();
        match self.flows_come(account, flow, check, &later.run.people) {
            Ok(people) => {
                later.run.people = people;
                later.walk.done();
                self.flows_steps(account, flow, later.run, later.walk, false);
            }
            Err(why) if now >= over => {
                let text = orbiters_i18n::tr!("It waited {time}: {why}", time = flows::lasts(u32::from(*minutes) * 60), why = why.says());
                let step = flow.numbered(&later.run, later.walk.number(&later.steps));
                self.flows_went(account, &later.run, Went::Failed { step, text });
            }
            Err(_) => {
                later.at = (now + LOOK_S).min(over);
                self.flows.locked().later.push(later);
            }
        }
    }

    // ---- Discord ----------------------------------------------------------------------------------------------------------------------

    /// `body` posted to `hook`, a channel of `account`'s.
    fn flows_posts(&self, account: &str, hook: &Hook, body: &str) -> Result<(), String> {
        let outside = self.flows_outside()?;
        let address = {
            let rt = self.automations.locked();
            let conn = rt.conn.as_ref().filter(|_| rt.account.as_deref() == Some(account)).ok_or_else(|| no_channel(&hook.name))?;
            let sealed = kept(conn).into_iter().find(|k| k.id == hook.id).ok_or_else(|| no_channel(&hook.name))?.sealed;
            orbiters_core::sealed::open_text(&sealed, SEAL).map_err(|_| no_channel(&hook.name))?
        };
        match outside.post(&address, body) {
            Some(200..=299) => Ok(()),
            None => Err(tr("Discord could not be reached").into()),
            Some(401 | 403 | 404) => Err(orbiters_i18n::tr!("Discord does not know “{channel}” any more: add the channel again", channel = hook.name)),
            Some(429) => Err(tr("Discord asked to wait: too much was posted there just now").into()),
            Some(status) => Err(orbiters_i18n::tr!("Discord did not take the post ({status})", status = status)),
        }
    }

    /// The person pasted a channel's address: kept sealed, and never shown again.
    pub(super) fn flows_hook_add(&self, address: &str, name: &str) -> Result<(), String> {
        let (id, address) = also::webhook(address).ok_or_else(|| tr("This is not the address of a Discord webhook").to_string())?;
        let name = Some(name.trim()).filter(|n| !n.is_empty()).map_or_else(|| also::hook_name(&id), |n| n.chars().take(HOOK_NAME_MOST).collect());
        self.flows_hooks(|all| {
            if !all.iter().any(|k| k.id == id) && all.len() >= HOOKS_MOST {
                return Err(tr("You have 30 Discord channels: remove one first").into());
            }
            put(all, &id, name, &address, true)
        })
    }

    pub(super) fn flows_hook_remove(&self, id: &str) -> Result<(), String> {
        self.flows_hooks(|all| {
            all.retain(|k| k.id != id);
            Ok(())
        })
    }

    fn flows_hooks(&self, change: impl FnOnce(&mut Vec<Kept>) -> Result<(), String>) -> Result<(), String> {
        let _one = self.flow_writes.locked();
        let (all, account) = {
            let rt = self.automations.locked();
            let conn = rt.conn.as_ref().ok_or_else(Self::not_saved)?;
            let mut all = kept(conn);
            change(&mut all)?;
            set_meta(conn, HOOKS, &serde_json::to_string(&all).unwrap_or_default()).map_err(|_| Self::not_saved())?;
            (names(&all), rt.account.clone())
        };
        self.update(|s| {
            if s.automations.account == account {
                s.automations.hooks = all;
            }
        });
        Ok(())
    }

    // ---- OSC --------------------------------------------------------------------------------------------------------------------------

    /// The ports and addresses the flows that are on ask for are heard, and no others. On the flows' own task alone.
    pub(super) fn flows_ears(self: &Shared, all: &[Flow], now: i64) {
        let wants = {
            let mut rt = self.flows.locked();
            let wants = rt.engine.hears(all, now).to_vec();
            if rt.ears == wants {
                return;
            }
            rt.ears.clone_from(&wants);
            wants
        };
        self.osc_routes_ears(&wants);
    }

    /// What came at `port` (none: VRChat said it), on the thread that heard it.
    pub(super) fn flows_heard(&self, port: Option<u16>, came: &[rosc::OscMessage]) {
        let runs = {
            let mut rt = self.flows.locked();
            let (view, now) = (self.view(), now_s());
            let before = rt.queue.len();
            for m in came {
                let runs = rt.engine.heard(&view.automations.flows, port, &m.addr, &m.args, now);
                rt.queue.extend(runs);
            }
            rt.queue.len() > before
        };
        if runs {
            self.flows_wake();
        }
    }

    // ---- What they feel ---------------------------------------------------------------------------------------------------------------

    /// What the flows that are on feel is measured and heard, and nothing else: the last one that waits for a phrase closes the
    /// microphone as it goes off. On the flows' own task alone.
    pub(super) fn flows_senses(&self, all: &[Flow], now: i64) {
        let feels = {
            let mut rt = self.flows.locked();
            let feels = rt.engine.feels(all, now);
            if rt.feels == feels {
                return;
            }
            rt.feels.clone_from(&feels);
            feels
        };
        self.senses_want(feels);
    }

    /// Something came to be so, on the thread that measured it.
    pub(super) fn flows_felt(&self, felt: &Felt) {
        let runs = {
            let mut rt = self.flows.locked();
            let runs = rt.engine.felt(&self.view().automations.flows, felt, now_s());
            rt.queue.extend(runs.iter().cloned());
            !runs.is_empty()
        };
        if runs {
            self.flows_wake();
        }
    }

    /// `values` sent to `address` of VRChat's here, or of a program.
    pub(super) fn flows_sends(&self, run: &flows::Run, to: &Mouth, address: &str, values: &[Arg]) -> Result<(), String> {
        let values = osc::sends(values, run).ok_or_else(|| tr("Nothing came with what started it").to_string())?;
        self.flows.locked().engine.makes(run, osc::made(address), now_s());
        match to {
            Mouth::Avatar => {
                let here = self.with_osc(|o| o.vrchat_target()).flatten().is_some_and(|a| a.ip().is_loopback());
                match here.then(|| self.with_osc(|o| o.send(address, values))).flatten() {
                    Some(sent) => sent.map_err(|e| e.to_string()),
                    None => Err(tr("VRChat's OSC was not found on this computer").into()),
                }
            }
            Mouth::Program { program } => {
                let at = osc::program_at(&program.id).ok_or_else(|| tr("Choose a port, or an address of your network").to_string())?;
                let packet = rosc::encoder::encode(&rosc::OscPacket::Message(rosc::OscMessage { addr: address.into(), args: values })).map_err(|e| e.to_string())?;
                let from = if at.ip().is_loopback() || orbiters_core::osc::no_network_listening() { std::net::Ipv4Addr::LOCALHOST } else { std::net::Ipv4Addr::UNSPECIFIED };
                let sent = std::net::UdpSocket::bind((from, 0)).and_then(|s| s.send_to(&packet, at));
                sent.map(drop).map_err(|e| tr!("{program} could not be reached: {error}", program = to.says(), error = e))
            }
        }
    }

    // ---- Pads and knobs ---------------------------------------------------------------------------------------------------------------

    /// The devices the flows that are on start by are heard, and no others. On the flows' own task alone.
    pub(super) fn flows_devices(self: &Shared, all: &[Flow], now: i64) {
        let wanted = {
            let mut rt = self.flows.locked();
            let wanted = rt.engine.devices(all, now);
            if rt.devices == wanted {
                return;
            }
            rt.devices.clone_from(&wanted);
            wanted
        };
        let which = (!wanted.is_empty()).then(|| {
            let ctl = Arc::downgrade(self);
            let tells: midi::Tells = Arc::new(move |name, message| {
                if let (Some(ctl), Some(moved)) = (ctl.upgrade(), routes::midi::read(message)) {
                    ctl.flows_moved(name, moved);
                }
            });
            (midi::Which::These(wanted.clone()), tells)
        });
        let not = self.midi.hear(midi::Who::Flows, which);
        self.flows_devices_said(&wanted, &not);
    }

    /// Every three seconds (`watchers`): a device that came back is heard again. Nothing without a flow that starts by one.
    pub(super) fn flows_devices_look(&self) {
        let wanted = self.flows.locked().devices.clone();
        if !wanted.is_empty() {
            let not = self.midi.look();
            self.flows_devices_said(&wanted, &not);
        }
    }

    fn flows_devices_said(&self, wanted: &BTreeSet<String>, not: &std::collections::HashMap<String, No>) {
        let away: Vec<Device> = wanted.iter().filter_map(|n| not.get(n).map(|no| Device { name: n.clone(), held: *no == No::Held })).collect();
        self.update_if(|s| {
            let changed = s.automations.away != away;
            s.automations.away = away;
            changed
        });
    }

    fn flows_moved(&self, device: &str, moved: routes::midi::Moved) {
        let runs = {
            let mut rt = self.flows.locked();
            let runs = rt.engine.moved(&self.view().automations.flows, device, moved, now_s());
            rt.queue.extend(runs.iter().cloned());
            !runs.is_empty()
        };
        if runs {
            self.flows_wake();
        }
    }

    /// Whether `all` start by a pad or a knob of a device not heard yet, or none does any more though one is.
    pub(super) fn flows_devices_differ(&self, all: &[Flow]) -> bool {
        let any = all.iter().any(|f| f.on && matches!(f.start, Start::Midi { .. }));
        any == self.flows.locked().devices.is_empty()
    }
}

fn no_channel(name: &str) -> String {
    orbiters_i18n::tr!("The Discord channel “{channel}” is not on this computer: add it again", channel = name)
}

fn kept(conn: &orbiters_core::automation_store::Connection) -> Vec<Kept> {
    meta(conn, HOOKS).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default()
}

fn put(all: &mut Vec<Kept>, id: &str, name: String, address: &str, rename: bool) -> Result<(), String> {
    let sealed = orbiters_core::sealed::seal_text(address, SEAL).map_err(|_| {
        log_warn!("flows: a Discord channel could not be sealed"); // i18n: not shown (the log)
        Controller::not_saved()
    })?;
    match all.iter_mut().find(|k| k.id == id) {
        Some(k) => {
            k.sealed = sealed;
            if rename {
                k.name = name;
            }
        }
        None => all.push(Kept { id: id.to_string(), name, sealed }),
    }
    Ok(())
}

fn names(all: &[Kept]) -> Vec<Hook> {
    all.iter().map(|k| Hook { id: k.id.clone(), name: k.name.clone() }).collect()
}

/// The account's channels, as the window may know them.
pub(super) fn hooks(conn: &orbiters_core::automation_store::Connection) -> Vec<Hook> {
    names(&kept(conn))
}

/// The channels kept once `came` (number and address) are among them, to be written with the flows that post to them.
pub(super) fn with_hooks(conn: &orbiters_core::automation_store::Connection, came: &[(String, String)]) -> Result<String, String> {
    let mut all = kept(conn);
    for (id, address) in came {
        put(&mut all, id, also::hook_name(id), address, false)?;
    }
    Ok(serde_json::to_string(&all).unwrap_or_default())
}

#[cfg(test)]
#[path = "flows_also_tests.rs"]
mod tests;
