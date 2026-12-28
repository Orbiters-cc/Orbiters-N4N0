//! The assistant's intents in the runtime (REQUEST20 6, `orbiters_n4n0_core::intents`): each runs through the same path
//! the menus and pages use (N4N0's menu effects and commands here, the app's own controller through
//! [`crate::Host::assistant_intent`] for what is the app's), is said where the person looks (the Ask page's conversation
//! and actions, a toast, the press sound, the avatar's panel), logged, and undoable where it has an opposite.
//!
//! The offline path ([`orbiters_n4n0_core::intents::quick`]) runs here too: the most common short commands, from the
//! person's own sentence alone, at once and with no network.

use crate::fence::{Fence, Permit, Ticket};
use crate::runtime::Shared;
use crate::status::{N4n0Who, NoticeKind};
use orbiters_core::slice::Slice;
use orbiters_i18n::{tr, tr_latin};
use orbiters_n4n0_core::context::{self, NAME_CHARS};
use orbiters_n4n0_core::intents::{self, About, Facts, Gate, Intent, Limiter, LogEntry, Outcome, Page, Risk, Via, Which};
use orbiters_n4n0_core::menu::{Effect, PhotoMode};
use orbiters_n4n0_core::tools::Action;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Instant;

/// Steps of undo kept.
const UNDO_KEPT: usize = 10;
/// Items of a list given to the model.
const LIST_ITEMS: usize = 12;

/// A page the assistant asked the interfaces to open (numbered: each interface opens each request once).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenAsk {
    pub id: u32,
    pub page: Page,
    /// For the Worlds sheet: the world to show (its id, and its name to show while it loads).
    #[serde(default)]
    pub world: Option<(String, String)>,
}

/// What the interfaces show of the assistant's actions (the Ask page).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AssistantView {
    /// The action log, the newest last.
    pub log: Vec<LogEntry>,
    /// What is being done now, in the person's language.
    #[serde(default)]
    pub doing: Option<String>,
    #[serde(default)]
    pub open: Option<OpenAsk>,
    /// The last turn when it failed (r23): its Retry button, under its line.
    #[serde(default)]
    pub failure: Option<TurnFailure>,
}

/// A turn that failed, as the chat and the Ask page show it: the line it goes under, and its Retry button.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnFailure {
    /// The failed turn's number: what Retry names ([`crate::Command::RetryTurn`]), a later one is refused.
    pub id: u64,
    /// The error line it goes with ([`crate::N4n0Line::at_ms`]).
    pub at_ms: u64,
    /// The message can be sent again (a busy or unreachable service; not a refusal of the request itself).
    pub retry: bool,
    /// Unix time in milliseconds before which it is too early to try again (the service said so); 0: now.
    pub retry_at_ms: u64,
    /// N4N0 sends it once by itself at that moment, unless something else is asked before.
    pub automatic: bool,
    /// What an administrator of Orbiters reads (the provider's failure), small; nobody else.
    #[serde(default)]
    pub admin_detail: Option<String>,
}

impl TurnFailure {
    /// Seconds until it may be sent again (0: now), at `now_ms` (Unix milliseconds).
    pub fn waits(&self, now_ms: u64) -> u64 {
        self.retry_at_ms.saturating_sub(now_ms).div_ceil(1000)
    }

    /// The Retry button's words at `now_ms`: the wait while it has one ("Retry in 25 s"), and that N4N0 sends it itself
    /// when it does.
    pub fn label(&self, now_ms: u64) -> String {
        let wait = match self.waits(now_ms) {
            0 => return tr("Retry").to_string(),
            s if s < 60 => tr!("{n} s", n = s),
            s if s < 3600 => tr!("{n} min", n = s.div_ceil(60)),
            s => tr!("{n} h", n = s.div_ceil(3600)),
        };
        if self.automatic {
            tr!("Trying again in {wait}", wait = wait)
        } else {
            tr!("Retry in {wait}", wait = wait)
        }
    }
}

/// A message whose turn failed, kept to be sent again ([`N4n0::retry_turn`]).
#[derive(Clone, Debug)]
pub(crate) struct Retrying {
    pub(crate) id: u64,
    pub(crate) text: String,
    pub(crate) via: &'static str,
    pub(crate) not_before: Instant,
    /// This message has had its one automatic retry.
    pub(crate) auto_used: bool,
}

/// What undoes an action.
#[derive(Clone, Debug)]
enum UndoStep {
    Action(Action),
    Effects(Vec<Effect>),
    /// The text the clipboard held.
    Clipboard(String),
}

/// What an intent is for, taken as the person is asked (or as it runs at once): done for that, or not at all.
#[derive(Clone, Debug, Default)]
pub(crate) struct Target {
    /// The item an index names.
    item: Option<Value>,
    video: Option<orbiters_n4n0_core::youtube::Video>,
    capture: Option<String>,
    recipients: Vec<orbiters_n4n0_core::captures::Friend>,
    /// The world the owner is in.
    world: Option<String>,
    /// The call under way, or ringing.
    call: Option<u64>,
    contact: Option<String>,
    state: Option<(String, String)>,
    /// The app's own ([`crate::Host::assistant_target`]).
    app: Value,
    /// What names it for the person, beside what is done: others' text, as data.
    pub(crate) says: Option<String>,
}

/// A share asked for the next capture ("take a 3D picture, then share it"): it goes once a newer capture is ready.
#[derive(Clone, Debug)]
struct ShareNext {
    /// The latest capture's key when it was asked (a newer one is the picture's).
    after: Option<String>,
    public: bool,
    recipients: Vec<orbiters_n4n0_core::captures::Friend>,
    asked: Instant,
    /// The identity it was asked for: nobody else's.
    epoch: u64,
}

/// The assistant's part of N4N0's state.
#[derive(Default)]
pub(crate) struct AssistantRuntime {
    pub(crate) limiter: Limiter,
    pub(crate) view: Slice<AssistantView>,
    /// What was done (English, for the model), and what undoes it.
    undo: Vec<(String, UndoStep)>,
    /// The last list of each kind a tool answered with, its items as given (`ref` names what an index acts on).
    pub(crate) lists: HashMap<&'static str, Vec<Value>>,
    youtube: Vec<orbiters_n4n0_core::youtube::Video>,
    /// The groups of the app's tools the last turn carried: the next one carries them too (r23).
    pub(crate) last_groups: std::collections::BTreeSet<orbiters_n4n0_core::intents::route::ToolGroup>,
    share_next: Option<ShareNext>,
    /// The last failed message, which Retry sends again once.
    pub(crate) retry: Option<Retrying>,
    /// What the app's tools gave the model with an id in this conversation's turns so far, newest last ([`crate::cited`]):
    /// an answer may name one of them again. Gone with the conversation and with the account.
    pub(crate) cited: Vec<crate::cited::Cited>,
    /// The opaque references the model has for things of this computer (their [`crate::cited::LOCAL`]): gone with the
    /// conversation and with the account.
    pub(crate) local_refs: LocalRefs,
    /// This conversation named something of the owner's alone (A01): its answers stay off the avatar's panel and screen
    /// until it is started over ([`crate::runtime::Audience`]). Gone with the conversation and with the account.
    pub(crate) private_said: bool,
}

/// Opaque references for things of this computer (a picture's file, a project's folder, a capture's session), one
/// conversation long: the model gets `local-<n>`, the same for the same thing, and nothing of the path; this computer
/// keeps the path beside it in the item ([`crate::cited::LOCAL`]).
#[derive(Default)]
pub(crate) struct LocalRefs {
    given: HashMap<String, String>,
}

impl LocalRefs {
    /// The reference of `local` in this conversation.
    pub(crate) fn of(&mut self, local: &str) -> String {
        let next = self.given.len() + 1;
        self.given.entry(local.to_string()).or_insert_with(|| format!("local-{next}")).clone()
    }

    /// Every item of `value` with a [`crate::cited::LOCAL`] gets its reference as its `ref` (whatever it had there).
    pub(crate) fn give(&mut self, value: &mut Value) {
        match value {
            Value::Object(map) => {
                if let Some(local) = map.get(crate::cited::LOCAL).and_then(Value::as_str).map(str::to_string) {
                    map.insert("ref".into(), Value::String(self.of(&local)));
                }
                map.values_mut().for_each(|v| self.give(v));
            }
            Value::Array(items) => items.iter_mut().for_each(|v| self.give(v)),
            _ => {}
        }
    }
}

/// What an item names on this computer when it has one ([`crate::cited::LOCAL`]), else its `ref`.
pub(crate) fn local_or_ref(item: &Value) -> Option<&str> {
    item.get(crate::cited::LOCAL).and_then(Value::as_str).or_else(|| item.get("ref").and_then(Value::as_str))
}

impl AssistantRuntime {
    /// Nothing is left to retry (something else was asked, or the conversation was started over).
    pub(crate) fn clear_failure(&mut self) {
        self.retry = None;
        self.view.failure = None;
    }

    /// The assistant is off: nothing it was to do later is done.
    pub(crate) fn disarm(&mut self) {
        self.share_next = None;
    }

    /// Forgets everything of the Orbiters account before (verify-r21 3): the log, what is being done, the page asked for,
    /// undo steps, the lists "the second one" points into, a share waiting for the next capture. The rate limits stay.
    /// The last page request's number stays (each interface opens a numbered request once: a new one must count on),
    /// without the world it named.
    pub(crate) fn forget(&mut self) {
        let limiter = std::mem::take(&mut self.limiter);
        let open = self.view.open.take().map(|o| OpenAsk { world: None, ..o });
        *self = Self { limiter, ..Self::default() };
        self.view.open = open;
    }
}

/// Which list an intent's results are, or its index counts in.
fn list_of(intent: &Intent) -> Option<&'static str> {
    Some(match intent {
        Intent::YoutubeSearch { .. } | Intent::YoutubeWatch { .. } | Intent::YoutubeCopy { .. } | Intent::YoutubeDrop { .. } => "youtube",
        Intent::VideoHistory | Intent::HistoryCopy { .. } | Intent::HistoryDrop { .. } => "video_history",
        Intent::WorldSearch { .. } | Intent::WorldsLike { .. } | Intent::WorldPage { index: Some(_) } | Intent::GoToWorld { .. } | Intent::CopyWorldName { index: Some(_) } => "worlds",
        Intent::Places | Intent::Play { index: Some(_), .. } => "places",
        // The last session's instances are a list of instances too ("go back to the second one").
        Intent::Instances | Intent::LastSession | Intent::InviteMe { .. } | Intent::GoToInstance { .. } => "instances",
        Intent::Invites | Intent::AcceptInvite { .. } => "invites",
        Intent::Captures | Intent::ShareCapture { which: Which::Index(_), .. } => "captures",
        _ => return None,
    })
}

fn index_of(intent: &Intent) -> Option<usize> {
    match intent {
        Intent::YoutubeWatch { index }
        | Intent::YoutubeCopy { index }
        | Intent::YoutubeDrop { index }
        | Intent::HistoryCopy { index }
        | Intent::HistoryDrop { index }
        | Intent::InviteMe { index }
        | Intent::GoToInstance { index }
        | Intent::AcceptInvite { index }
        | Intent::WorldPage { index: Some(index) }
        | Intent::WorldsLike { index: Some(index), .. }
        | Intent::GoToWorld { index }
        | Intent::CopyWorldName { index: Some(index) }
        | Intent::Play { index: Some(index), .. }
        | Intent::ShareCapture { which: Which::Index(index), .. } => Some(*index),
        _ => None,
    }
}

/// Text of `item`'s `key`, if any.
fn field<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    item.get(key).and_then(Value::as_str)
}

/// Names that say the same person, as the owner said them: case and accents aside, the whole name or its start.
fn name_matches(said: &str, name: &str) -> u8 {
    let fold = |t: &str| -> String {
        t.chars()
            .flat_map(|c| match orbiters_contracts::n4n0::unaccented(c) {
                Some(base) => base.to_lowercase().chars().collect::<Vec<_>>(),
                None => c.to_lowercase().collect(),
            })
            .filter(|c| c.is_alphanumeric())
            .collect()
    };
    let (said, name) = (fold(said), fold(name));
    if said.is_empty() {
        0
    } else if said == name {
        2
    } else if name.starts_with(&said) || name.contains(&said) {
        1
    } else {
        0
    }
}

/// The one of `candidates` (id, name) the owner named: the whole name first, then its start, then inside it, look-alike
/// letters and symbols aside; several alike is a question for the owner, a close spelling a "did you mean"
/// ([`orbiters_n4n0_core::names`], batch 1130 K).
pub(crate) fn pick_person<'a>(said: &str, candidates: impl Iterator<Item = (&'a str, &'a str)>) -> Result<(String, String), String> {
    orbiters_n4n0_core::names::pick(said, candidates, |n| context::quoted(n, NAME_CHARS))
}

impl crate::N4n0 {
    /// What the app can do now, for the intents' needs: the app's own ([`crate::Host::assistant_facts`]) and N4N0's.
    pub(crate) fn assistant_facts(&self) -> Facts {
        let mut facts = self.host.assistant_facts();
        let rt = self.n4n0.locked();
        facts.n4n0_prop |= rt.sender.is_some() || rt.screen_present;
        facts.can_drop |= rt.screen.card_ready();
        facts
    }

    /// A newer capture is ready: the share asked for "the next one" goes now (once), while the member who asked it is
    /// signed in.
    pub(crate) fn share_next_check(self: &Shared) {
        let Some(epoch) = self.n4n0.locked().assistant.share_next.as_ref().map(|n| n.epoch) else { return };
        let Some(fence) = self.fence(&Ticket::input(epoch)) else { return };
        // The switch, and the assistant, as they are now (verify4-r21 P11): off, it never goes.
        let share = Action::App(Intent::ShareCapture { which: Which::Next, public: true, friends: Vec::new() });
        if fence.permit_yes(&share).is_none() || !fence.with_settings(|s| s.n4n0.enabled && s.n4n0.assistant) {
            fence.cancel_share_next();
            return;
        }
        let ask = {
            let mut rt = fence.n4n0.locked();
            let Some(next) = rt.assistant.share_next.as_ref().filter(|n| n.epoch == epoch) else { return };
            if next.asked.elapsed() > std::time::Duration::from_secs(30 * 60) {
                rt.assistant.share_next = None;
                return;
            }
            let latest = rt.captures.latest.clone();
            match latest {
                Some(row) if Some(&row.key) != next.after.as_ref() && matches!(row.phase, orbiters_n4n0_core::captures::CapturePhase::Ready) => {
                    let next = rt.assistant.share_next.take().unwrap();
                    orbiters_n4n0_core::captures::ShareAsk { key: row.key, public: next.public, recipients: next.recipients, acknowledge_explicit: false }
                }
                _ => return,
            }
        };
        fence.share_capture(ask);
        fence.add_line(N4n0Who::Note, tr("N4N0 shares the 3D capture you just took, as you said."));
        fence.publish();
    }

    /// A share asked for the next capture is not made any more.
    pub(crate) fn cancel_share_next(&self) {
        if self.n4n0.locked().assistant.share_next.take().is_some() {
            self.add_line(N4n0Who::Note, tr("The next 3D capture is not shared after all: what N4N0 does from your account is off."));
            self.publish();
        }
    }

    /// What N4N0 may do from the account changed ([`crate::Host::assistant_facts`]): off, what was asked or armed of it goes at
    /// once.
    pub fn account_actions_changed(self: &Shared) {
        if self.assistant_facts().actions {
            return;
        }
        self.cancel_share_next();
        let dropped = {
            let mut rt = self.n4n0.locked();
            rt.drop_account_question()
        };
        if dropped {
            self.publish();
        }
    }
}

/// The assistant's actions: each is done for an input let in, and only a fence does one.
impl Fence<'_> {
    /// One line of the action log, published.
    pub(crate) fn intent_log(&self, intent: &Intent, outcome: Outcome, why: Option<String>, via: Via) {
        self.log_line(intent.name(), intent.says(), intent.risk(), outcome, why, via);
    }

    pub(crate) fn log_line(&self, name: &str, said: String, risk: Risk, outcome: Outcome, why: Option<String>, via: Via) {
        let mut rt = self.n4n0.locked();
        let view = &mut *rt.assistant.view;
        view.log.push(LogEntry { at_ms: crate::unix_ms(), intent: name.to_string(), said, risk, outcome, why, via });
        let excess = view.log.len().saturating_sub(intents::LOG_KEPT);
        view.log.drain(..excess);
    }

    /// What is being done now (the Ask page's line under the conversation), or nothing.
    pub(crate) fn intent_doing(&self, doing: Option<String>) {
        let mut rt = self.n4n0.locked();
        if rt.assistant.view.doing != doing {
            rt.assistant.view.doing = doing;
        }
    }

    /// Runs `intent` (its gate said so, or the owner said yes): counted against the rate limits, said, logged, its undo
    /// kept. The result is for the model.
    pub(crate) fn intent_run(&self, permit: &Permit, intent: Intent, via: Via) -> Result<Value, String> {
        let target = self.resolve(&intent)?;
        self.intent_run_for(permit, intent, via, &target)
    }

    /// [`Fence::intent_run`] for `target`, as it was asked about.
    pub(crate) fn intent_run_for(&self, permit: &Permit, intent: Intent, via: Via, target: &Target) -> Result<Value, String> {
        let risk = intent.risk();
        let limited = self.n4n0.locked().assistant.limiter.take(if risk == Risk::Confirm { Risk::Confirm } else { Risk::Act }, Instant::now());
        if let Err(why) = limited {
            self.intent_log(&intent, Outcome::Refused, Some(tr("Too many actions in a short time: wait a moment.").into()), via);
            self.publish();
            return Err(why);
        }
        self.intent_doing(Some(intent.says()));
        self.publish();
        let outcome = self.intent_do(permit, &intent, target);
        self.intent_doing(None);
        match outcome {
            Ok((value, undo)) => {
                if let Some(step) = undo {
                    self.keep_undo(intent.what(), step);
                }
                self.intent_log(&intent, Outcome::Done, None, via);
                // Every change shows and sounds where the person is (a toast on the desktop, the press in VR).
                if intent.spec().changes {
                    self.device.sounds.press();
                    self.notify(NoticeKind::Success, tr!("N4N0: {what}", what = intent.says()));
                }
                self.publish();
                Ok(value)
            }
            Err(e) => {
                self.intent_log(&intent, Outcome::Failed, Some(e.clone()), via);
                self.publish();
                Err(e)
            }
        }
    }

    fn keep_undo(&self, what: String, step: UndoStep) {
        let mut rt = self.n4n0.locked();
        rt.assistant.undo.push((what, step));
        let excess = rt.assistant.undo.len().saturating_sub(UNDO_KEPT);
        rt.assistant.undo.drain(..excess);
    }

    /// The clipboard's text as it is now is what Undo puts back after `what` (nothing readable: nothing to undo).
    pub(crate) fn keep_clipboard(&self, what: String) {
        if let Some(text) = self.device.clipboard.restorable() {
            self.keep_undo(what, UndoStep::Clipboard(text));
        }
    }

    /// Who and what `intent` is for, now (verify4-r21, binding what a yes acts on): its list's item, the newest capture, the
    /// friends its names mean, the world, the call, the VRChat account. An error says what is missing, for the model.
    pub(crate) fn resolve(&self, intent: &Intent) -> Result<Target, String> {
        let mut t = Target { item: self.item(intent)?, ..Target::default() };
        let name = |text: &str| Some(context::quoted(text, NAME_CHARS)).filter(|_| !text.trim().is_empty());
        t.says = t.item.as_ref().and_then(|i| ["name", "title", "world", "from"].into_iter().find_map(|k| field(i, k)).and_then(name));
        let call = || self.host.calls().call.ok_or_else(|| "No call now.".to_string()); // i18n: not shown
        match intent {
            Intent::YoutubeWatch { index } | Intent::YoutubeCopy { index } | Intent::YoutubeDrop { index } => {
                let video = self.n4n0.locked().assistant.youtube.get(index - 1).cloned().ok_or("No such result: search again.")?; // i18n: not shown
                t.says = name(&video.title);
                t.video = Some(video);
            }
            Intent::ShareCapture { which, friends, .. } => {
                t.recipients = if friends.is_empty() { Vec::new() } else { self.recipients(friends)? };
                let view = (*self.n4n0.locked().captures).clone();
                match which {
                    Which::Next => {}
                    Which::Latest => {
                        let row = view.latest.as_ref().or(view.history.first()).ok_or("No 3D capture yet.")?; // i18n: not shown
                        (t.capture, t.says) = (Some(row.key.clone()), name(&row.world));
                    }
                    Which::Index(_) => {
                        t.capture = Some(t.item.as_ref().and_then(local_or_ref).map(str::to_string).ok_or("No such capture in the last list.")?); // i18n: not shown
                    }
                }
                // The friends their names mean, in full.
                let to: Vec<String> = t.recipients.iter().filter_map(|f| name(&f.name)).collect();
                t.says = Some(t.says.into_iter().chain(to).collect::<Vec<_>>().join(", ")).filter(|s| !s.is_empty());
            }
            Intent::WorldLike { .. } | Intent::WorldComment { .. } | Intent::WorldLabel { .. } | Intent::WorldFeedback => {
                t.world = Some(self.here()?);
                t.says = self.host.world().world_name.as_deref().and_then(name);
            }
            // Sent from the VRChat account connected now, or not at all.
            Intent::InviteMe { .. } => t.app = json!({ "vrchat": self.host.invite_account() }),
            // Worlds like the one the owner is in, when no world of a list is named.
            Intent::WorldsLike { index: None, .. } => t.app = json!({ "world": self.host.world().world_id }),
            Intent::Call { friend } => {
                let calls = self.host.calls();
                let (id, full) = pick_person(friend, calls.contacts.iter().map(|c| (c.id.as_str(), c.name.as_str())))?;
                (t.contact, t.says) = (Some(id), name(&full));
            }
            Intent::AnswerCall | Intent::EndCall | Intent::MuteCall { .. } => {
                let call = call()?;
                (t.call, t.says) = (Some(call.number), name(&call.name));
            }
            Intent::ApplyState { name: said } => {
                let rt = self.n4n0.locked();
                let view = rt.states.view(rt.avatar_id.as_deref(), None, rt.pose_carry.current_system());
                let names: Vec<String> = view.states.iter().map(|s| s.name.clone()).collect();
                let state = pick_person(said, view.states.iter().map(|s| (s.id.as_str(), s.name.as_str())))
                    .map_err(|_| format!("No saved state called {} on this avatar; its states: {}.", context::quoted(said, NAME_CHARS), names.iter().map(|n| context::quoted(n, NAME_CHARS)).collect::<Vec<_>>().join(", ")))?; // i18n: not shown
                t.says = name(&state.1);
                t.state = Some(state);
            }
            _ => {
                t.app = self.host.assistant_target(intent, t.item.as_ref())?;
                if let Some(says) = t.app.get("says").and_then(Value::as_str) {
                    t.says = name(says);
                }
            }
        }
        Ok(t)
    }

    /// The item an index names in its list, as the last answer gave it.
    fn item(&self, intent: &Intent) -> Result<Option<Value>, String> {
        let (Some(kind), Some(i)) = (list_of(intent), index_of(intent)) else { return Ok(None) };
        let rt = self.n4n0.locked();
        let list = rt.assistant.lists.get(kind).ok_or_else(|| format!("No {kind} list yet: read it first (its query intent), then use its numbers."))?; // i18n: not shown
        list.get(i - 1).cloned().map(Some).ok_or_else(|| format!("The last {kind} list has {} items: ask the owner which one.", list.len())) // i18n: not shown
    }

    /// Keeps `items` as the last list of `intent`'s kind, numbered for the model.
    fn keep_list(&self, intent: &Intent, items: Vec<Value>) -> Vec<Value> {
        let items: Vec<Value> = items.into_iter().take(LIST_ITEMS).enumerate().map(|(i, mut v)| {
            if let Value::Object(map) = &mut v {
                map.insert("number".into(), json!(i + 1));
            }
            v
        }).collect();
        if let Some(kind) = list_of(intent) {
            self.n4n0.locked().assistant.lists.insert(kind, items.clone());
        }
        items
    }

    /// Does `intent`, by the same path its menu or page takes. Its result for the model, and what undoes it.
    fn intent_do(&self, permit: &Permit, intent: &Intent, target: &Target) -> Result<(Value, Option<UndoStep>), String> {
        let done = || json!({ "done": true });
        let settings = self.settings();
        let item = target.item.clone();
        Ok(match intent {
            Intent::FastWalk { on } => {
                let was = settings.walk_boost.enabled;
                self.screen_effects(vec![Effect::FastWalk(*on)]);
                let desktop = self.n4n0.locked().screen.menu.desktop_mode;
                let note = (desktop && *on).then_some("VRChat runs in desktop mode: Fast walk carries the owner in VR only."); // i18n: not shown
                (json!({ "done": true, "fast_walk": on, "note": note }), (was != *on).then(|| UndoStep::Effects(vec![Effect::FastWalk(was)])))
            }
            Intent::PictureLength { length } => {
                let timer = settings.photo_3d_timer;
                let mode = crate::screen::photo_mode(settings.photo_3d_mode);
                let before = crate::screen::photo_length(settings.photo_3d);
                self.screen_effects(vec![Effect::PhotoChoice { timer, length: *length, mode }]);
                (json!({ "done": true, "seconds": length.seconds() }), Some(UndoStep::Effects(vec![Effect::PhotoChoice { timer, length: before, mode }])))
            }
            Intent::Picture3d { of, seconds } => {
                if self.host.capturing() {
                    return Err("VRChat's camera is recording right now: stop the recording first.".into()); // i18n: not shown
                }
                let mode = of.unwrap_or_else(|| crate::screen::photo_mode(settings.photo_3d_mode));
                let length = crate::screen::photo_length(settings.photo_3d);
                // As the menus beside VRChat's: with the camera closed, the picture waits for it to be opened.
                if self.host.camera_open() == Some(false) {
                    self.screen_effects(vec![Effect::PhotoChoice { timer: *seconds, length, mode }]);
                    self.photo_3d_when_camera(*seconds);
                    (json!({ "waiting_for_camera": true, "note": "VRChat's camera is closed: the 3D picture is taken once the owner opens it (OSC cannot open it)." }), None) // i18n: not shown
                } else {
                    self.screen_effects(vec![Effect::Photo3d { timer: *seconds, length, mode }]);
                    (json!({ "started": true, "in_seconds": seconds, "of": if mode == PhotoMode::World { "world" } else { "people" } }), None)
                }
            }
            Intent::Captures => {
                let view = (*self.n4n0.locked().captures).clone();
                if !view.listed {
                    self.captures_list();
                }
                let mut rows: Vec<&orbiters_n4n0_core::captures::CaptureRow> = view.latest.iter().collect();
                rows.extend(view.history.iter().filter(|r| view.latest.as_ref().is_none_or(|l| l.key != r.key)));
                let items: Vec<Value> = rows
                    .iter()
                    // The key is the session's folder, a path of this computer: the model gets a reference for it.
                    .map(|r| json!({ (crate::cited::LOCAL): r.key, "world": context::data(&r.world, NAME_CHARS), "taken_unix": r.taken, "ready": matches!(r.phase, orbiters_n4n0_core::captures::CapturePhase::Ready), "public": r.public }))
                    .collect();
                let items = self.keep_list(intent, items);
                (intents::untrusted(json!({ "captures": items, "listed": view.listed })), None)
            }
            Intent::ShareCapture { which, public, .. } => {
                let recipients = target.recipients.clone();
                if *which == Which::Next {
                    let mut rt = self.n4n0.locked();
                    let after = rt.captures.latest.as_ref().map(|l| l.key.clone());
                    rt.assistant.share_next = Some(ShareNext { after, public: *public, recipients, asked: Instant::now(), epoch: self.epoch() });
                    return Ok((json!({ "done": true, "note": "It is shared once the next 3D capture is ready (its 3D view made)." }), None)); // i18n: not shown
                }
                let key = target.capture.clone().ok_or("No such capture in the last list.")?; // i18n: not shown
                self.share_capture(orbiters_n4n0_core::captures::ShareAsk { key, public: *public, recipients, acknowledge_explicit: false });
                (json!({ "done": true, "note": "Sharing: it may take a minute; Photos & captures shows how it goes." }), None) // i18n: not shown
            }
            Intent::YoutubeSearch { query } => {
                let language = self.device.locale.language();
                let results = orbiters_n4n0_core::youtube::search(query, &language).map_err(|e| format!("YouTube could not be searched: {e}"))?; // i18n: not shown
                let videos: Vec<_> = results.videos.into_iter().take(LIST_ITEMS).collect();
                let items: Vec<Value> = videos
                    .iter()
                    .map(|v| json!({ "ref": v.link(), "title": context::data(&v.title, NAME_CHARS), "channel": context::data(&v.channel, NAME_CHARS), "duration": v.duration, "live": v.live }))
                    .collect();
                self.n4n0.locked().assistant.youtube = videos;
                let items = self.keep_list(intent, items);
                (intents::untrusted(json!({ "results": items })), None)
            }
            Intent::YoutubeWatch { .. } | Intent::YoutubeCopy { .. } | Intent::YoutubeDrop { .. } => {
                let video = target.video.clone().ok_or("No such result: search again.")?; // i18n: not shown
                let (link, title) = (video.link(), video.title.clone());
                let effect = match intent {
                    Intent::YoutubeWatch { .. } => Effect::WatchVideo { link },
                    Intent::YoutubeCopy { .. } => Effect::Copy { link, title },
                    _ => Effect::Drop { link, title, video: Some(video.id.clone()) },
                };
                let undo = self.undo_copy(intent);
                self.screen_effects(vec![effect]);
                (done(), undo)
            }
            Intent::HistoryCopy { .. } | Intent::HistoryDrop { .. } => {
                let item = item.ok_or("No such video in the last list.")?; // i18n: not shown
                let link = local_or_ref(&item).ok_or("No link for that video.")?.to_string(); // i18n: not shown
                let title = field(&item, "title").unwrap_or_default().to_string();
                let video = orbiters_n4n0_core::videos::youtube_id(&link);
                let effect = if matches!(intent, Intent::HistoryCopy { .. }) { Effect::Copy { link, title } } else { Effect::Drop { link, title, video } };
                let undo = self.undo_copy(intent);
                self.screen_effects(vec![effect]);
                (done(), undo)
            }
            Intent::TakeBackCard => {
                self.screen_effects(vec![Effect::TakeBack]);
                (done(), None)
            }
            Intent::WhereAmI => {
                let world = self.host.world();
                let kind = world.instance.as_deref().map(|i| orbiters_n4n0_core::menu::InstanceRow { location: format!("w:{i}"), world: String::new(), at: 0 }.kind());
                let mut value = json!({
                    "in_world": world.in_world,
                    "world": world.world_name.as_deref().map(|n| context::data(n, NAME_CHARS)),
                    "instance_type": kind,
                    "people_besides_owner": world.others(),
                });
                // VRChat closed (batch 1130 K): the owner means where they just were. Their last session, as last_session
                // gives it (its instances kept as the list "the second one" counts in).
                if !self.host.scene().vrchat {
                    value["vrchat_running"] = json!(false);
                    match self.host.assistant_intent(&Intent::LastSession, None, &Value::Null) {
                        Ok(mut last) => {
                            if let Some(items) = last.get("items").and_then(Value::as_array).cloned() {
                                last["items"] = Value::Array(self.keep_list(&Intent::LastSession, items));
                            }
                            value["last_session"] = last;
                            value["note"] = json!("VRChat is closed: the owner means their last session, below (oldest first)."); // i18n: not shown
                        }
                        Err(e) => value["note"] = json!(format!("VRChat is closed, and the last session cannot be read here: {e}")), // i18n: not shown
                    }
                }
                (intents::untrusted(value), None)
            }
            Intent::WorldPage { index } => {
                let world = match index {
                    Some(_) => {
                        let item = item.ok_or("No such world in the last search.")?; // i18n: not shown
                        (field(&item, "ref").unwrap_or_default().to_string(), field(&item, "name").unwrap_or_default().to_string())
                    }
                    None => {
                        let w = self.host.world();
                        (w.world_id.ok_or("The owner is in no world now.")?, w.world_name.unwrap_or_default()) // i18n: not shown
                    }
                };
                self.open_page(Page::Worlds, Some(world));
                (done(), None)
            }
            // The worlds sheet's Copy name: the same clipboard as the menus' copies.
            Intent::CopyWorldName { index } => {
                let name = match index {
                    Some(_) => item.as_ref().and_then(|i| field(i, "name")).map(str::to_string),
                    None => self.host.world().world_name,
                };
                let name = name.filter(|n| !n.trim().is_empty()).ok_or("No world name to copy.")?; // i18n: not shown
                let undo = self.undo_copy(intent);
                self.screen_effects(vec![Effect::CopyText { text: name }]);
                (done(), undo)
            }
            Intent::WorldLike { on } => {
                let world = target.world.clone().ok_or("The owner is in no world now.")?; // i18n: not shown
                self.feedback_ask(orbiters_n4n0_core::feedback::FeedbackAsk::Like { world, on: *on });
                (done(), None)
            }
            Intent::WorldComment { text } => {
                let world = target.world.clone().ok_or("The owner is in no world now.")?; // i18n: not shown
                self.feedback_ask(orbiters_n4n0_core::feedback::FeedbackAsk::Comment { world, text: text.clone() });
                (done(), None)
            }
            Intent::WorldLabel { label, on } => {
                let world = target.world.clone().ok_or("The owner is in no world now.")?; // i18n: not shown
                let found = orbiters_contracts::world_feedback::labels()
                    .iter()
                    .find(|l| l.id.eq_ignore_ascii_case(label) || l.text.values().any(|t| name_matches(label, t) == 2))
                    .ok_or_else(|| {
                        let known: Vec<&str> = orbiters_contracts::world_feedback::labels().iter().map(|l| l.name("en")).collect();
                        format!("No label {}: the labels are {}.", context::quoted(label, NAME_CHARS), known.join(", ")) // i18n: not shown
                    })?;
                if *on && found.justify.is_some() {
                    return Err("That label needs a few words of why: the owner gives it on the world's feedback page (open_page worlds).".into()); // i18n: not shown
                }
                self.feedback_ask(orbiters_n4n0_core::feedback::FeedbackAsk::Label { world, label: found.id.clone(), on: *on, text: None });
                (done(), None)
            }
            Intent::WorldFeedback => {
                let world = target.world.clone().ok_or("The owner is in no world now.")?; // i18n: not shown
                self.feedback_ask(orbiters_n4n0_core::feedback::FeedbackAsk::Show { world: world.clone() });
                let rt = self.n4n0.locked();
                let f = rt.feedback.world(&world);
                let value = match f {
                    Some(f) if !f.loading => json!({
                        "likes": f.likes,
                        "liked_by_owner": f.liked,
                        "labels": f.top().iter().map(|l| json!({ "label": orbiters_contracts::world_feedback::label(&l.id).map(|x| x.name("en")).unwrap_or(&l.id), "count": l.count, "mine": l.mine })).collect::<Vec<_>>(),
                        "comments": f.comments.iter().take(5).map(|c| json!({ "text": context::data(&c.text, 200), "mine": c.mine })).collect::<Vec<_>>(),
                        "comment_count": f.comment_count,
                    }),
                    _ => json!({ "loading": true, "note": "Being read from Orbiters: ask again in a moment." }), // i18n: not shown
                };
                (intents::untrusted(value), None)
            }
            Intent::InviteMe { .. } => {
                let item = item.ok_or("No such instance in the last list.")?; // i18n: not shown
                let location = field(&item, "ref").ok_or("No location for that instance.")?.to_string(); // i18n: not shown
                if target.app.get("vrchat").and_then(Value::as_str) != self.host.invite_account().as_deref() {
                    return Err(tr("Your VRChat account changed meanwhile: nothing was sent.").into());
                }
                self.invite_send(location, false, true);
                (json!({ "done": true, "note": "The invite's answer shows on Previous instances." }), None) // i18n: not shown
            }
            Intent::Call { .. } => {
                self.host.call(crate::CallRequest::Contact(target.contact.clone().ok_or("Nobody to call.")?)); // i18n: not shown
                (done(), None)
            }
            // The call it was asked about, or none. (Nothing undoes them: unmuting sends what is said next.)
            Intent::AnswerCall | Intent::EndCall | Intent::MuteCall { .. } => {
                let call = target.call.ok_or("No call now.")?; // i18n: not shown
                self.host.call(match intent {
                    Intent::AnswerCall => crate::CallRequest::Answer(call),
                    Intent::MuteCall { on } => crate::CallRequest::Mute { call, on: *on },
                    _ => crate::CallRequest::End(call),
                });
                (done(), None)
            }
            Intent::ShowN4n0 { on } => {
                let (was, avatar) = {
                    let rt = self.n4n0.locked();
                    (rt.bot, rt.avatar_id.clone())
                };
                if was.is_none() {
                    return Err("This avatar's N4N0 has no Show N4N0 switch (or VRChat has not said yet).".into()); // i18n: not shown
                }
                self.command(crate::Command::ShowBot { on: *on, avatar });
                (done(), was.filter(|w| w != on).map(|w| UndoStep::Action(Action::App(Intent::ShowN4n0 { on: w }))))
            }
            Intent::N4n0Menu { open } => {
                let is_open = {
                    let rt = self.n4n0.locked();
                    rt.screen.menu.open
                };
                // Opened as touching N4N0 opens it; closed as its own toggle closes it.
                if *open || is_open {
                    self.menu_from(!*open, crate::status::MenuSource::Assistant);
                }
                (done(), None)
            }
            Intent::SaveState { name } => {
                self.screen_effects(vec![Effect::SaveState { name: name.clone(), size: true, pose: false, default: false }]);
                (done(), None)
            }
            Intent::ApplyState { .. } => {
                let state = target.state.clone().ok_or("No such saved state.")?; // i18n: not shown
                self.screen_effects(vec![Effect::ApplyState { id: state.0, name: state.1 }]);
                (done(), None)
            }
            Intent::Smoothing { on, strength } => {
                let (was_on, was_ms) = (settings.tracking.enabled, settings.tracking.ms);
                let ms = match strength {
                    Some(s) => [(s * orbiters_core::settings::TrackingSettings::MAX_MS as f32).round() as u16; 3],
                    None => was_ms,
                };
                let on = on.unwrap_or(true);
                self.screen_effects(vec![Effect::Tracking { on, ms }]);
                (json!({ "done": true, "on": on, "ms": ms }), Some(UndoStep::Effects(vec![Effect::Tracking { on: was_on, ms: was_ms }])))
            }
            Intent::StayHere { on } => {
                let was = self.n4n0.locked().screen.menu.pinned;
                self.screen_effects(vec![Effect::StayHere(*on)]);
                (done(), (was != *on).then(|| UndoStep::Effects(vec![Effect::StayHere(was)])))
            }
            Intent::AssistantOff => {
                // Off at once, whatever was under way, this answer too: only the owner turns it on again.
                let later = self.later();
                std::thread::spawn(move || {
                    if let Some(fence) = later.fence() {
                        fence.screen_effects(vec![Effect::Assistant(false)]);
                    }
                });
                (done(), None)
            }
            Intent::Suggest { text } => {
                self.suggestion_send(text.clone(), true, false);
                (done(), None)
            }
            Intent::OpenPage { page } => {
                self.open_page(*page, None);
                if page.on_window() {
                    // The window's pages through the app, which brings the window up on it.
                    self.host.assistant_intent(intent, None, &Value::Null)?;
                }
                (done(), None)
            }
            Intent::Restricted { what } => {
                // Never done: only its page opens, after the owner's yes.
                self.open_page(what.page(), None);
                if what.page().on_window() {
                    self.host.assistant_intent(&Intent::OpenPage { page: what.page() }, None, &Value::Null)?;
                }
                (json!({ "opened": what.page().key(), "note": "Only the page opened: the owner does this there." }), None) // i18n: not shown
            }
            Intent::State { about } => (intents::untrusted(self.state_answer(about)), None),
            Intent::Undo => {
                let last = self.n4n0.locked().assistant.undo.pop();
                let (undone, step) = last.ok_or("Nothing to undo.")?; // i18n: not shown
                match step {
                    UndoStep::Effects(effects) => self.screen_effects(effects),
                    UndoStep::Clipboard(text) => self.device.clipboard.copy(&text)?,
                    // What undoes is judged as itself: one that waits for a yes is not done as an undo.
                    UndoStep::Action(action) if action.effect().asks || action.effect().from_account => {
                        return Err("That is not undone by voice: the owner does it on its page.".into()); // i18n: not shown
                    }
                    UndoStep::Action(Action::App(i)) => {
                        let target = self.resolve(&i)?;
                        self.intent_do(permit, &i, &target)?;
                    }
                    UndoStep::Action(action) => {
                        self.run_action_for_assistant(permit, action)?;
                    }
                }
                (json!({ "undone": undone }), None)
            }
            // The app's own: through its controller, as its pages do. What it read is kept as the list of its kind.
            _ => {
                let undo = self.host_undo(intent, &settings);
                let value = self.host.assistant_intent(intent, item.as_ref(), &target.app)?;
                let value = match value.get("items").and_then(Value::as_array) {
                    Some(items) => {
                        let items = self.keep_list(intent, items.clone());
                        let mut v = value.clone();
                        v["items"] = Value::Array(items);
                        v
                    }
                    None => value,
                };
                (if intent.spec().reads_others { intents::untrusted(value) } else { value }, undo)
            }
        })
    }

    /// What undoes a copy: the text the clipboard holds before it.
    fn undo_copy(&self, intent: &Intent) -> Option<UndoStep> {
        intent.copies().then(|| self.device.clipboard.restorable()).flatten().map(UndoStep::Clipboard)
    }

    /// What undoes an app intent, from the settings before it.
    fn host_undo(&self, intent: &Intent, s: &orbiters_core::settings::Settings) -> Option<UndoStep> {
        let app = |i: Intent| Some(UndoStep::Action(Action::App(i)));
        match intent {
            Intent::WalkBoost { .. } => app(Intent::WalkBoost { strength: Some(s.walk_boost.strength), step: 0 }),
            Intent::Translation { on } if *on != s.translate.enabled => app(Intent::Translation { on: s.translate.enabled }),
            Intent::TranslateInto { .. } => s.translate.target.clone().and_then(|t| app(Intent::TranslateInto { language: t })),
            Intent::CameraQr { on } => app(Intent::CameraQr { on: !on }),
            Intent::Setting { key: intents::SettingKey::MenuTheme, .. } => {
                let was = if s.orbit.theme == orbiters_core::settings::MenuLook::Retro { "retro" } else { "modern" };
                app(Intent::Setting { key: intents::SettingKey::MenuTheme, value: was.into() })
            }
            Intent::Setting { key: intents::SettingKey::ReduceMotion, .. } => {
                app(Intent::Setting { key: intents::SettingKey::ReduceMotion, value: if s.reduce_motion { "on" } else { "off" }.into() })
            }
            _ => None,
        }
    }

    /// The world the owner is in, for its feedback.
    fn here(&self) -> Result<String, String> {
        let w = self.host.world();
        w.world_id.filter(|_| w.in_world).ok_or_else(|| "The owner is in no world now.".into()) // i18n: not shown
    }

    /// The VRChat friends the owner named, for a share.
    fn recipients(&self, said: &[String]) -> Result<Vec<orbiters_n4n0_core::captures::Friend>, String> {
        let friends = self.host.friends()?;
        said.iter()
            .map(|s| pick_person(s, friends.iter().map(|f| (f.id.as_str(), f.name.as_str()))).map(|(id, name)| orbiters_n4n0_core::captures::Friend { id, name }))
            .collect()
    }

    /// The page where the person does it themselves opens (the account's actions are off for them): an action like any
    /// other, with its leave, its line in the log and its count.
    pub(crate) fn open_instead(&self, page: Page, via: Via) {
        let open = Intent::OpenPage { page };
        if let Some(permit) = self.permit(&Action::App(open.clone()), false) {
            let _ = self.intent_run(&permit, open, via);
        }
    }

    /// Asks the interfaces to open `page` (each opens a request once); the window's pages through the app as well.
    pub(crate) fn open_page(&self, page: Page, world: Option<(String, String)>) {
        let mut rt = self.n4n0.locked();
        let id = rt.assistant.view.open.as_ref().map_or(1, |o| o.id.wrapping_add(1));
        rt.assistant.view.open = Some(OpenAsk { id, page, world });
        drop(rt);
        self.publish();
    }

    /// How things are, for a state question: N4N0's own and the app's ([`crate::Host::assistant_state`]).
    fn state_answer(&self, about: &[About]) -> Value {
        let all = about.contains(&About::Everything);
        let wants = |a: About| all || about.contains(&a);
        let app = self.host.assistant_state();
        let mut out = serde_json::Map::new();
        let s = self.settings();
        if wants(About::FastWalk) {
            out.insert("fast_walk".into(), json!({ "on": s.walk_boost.enabled, "strength": s.walk_boost.strength }));
        }
        if wants(About::Translation) {
            out.insert("translation".into(), json!({ "on": s.translate.enabled, "into": s.translate.target }));
        }
        if wants(About::Tracking) {
            out.insert("tracking_smoothing".into(), json!({ "on": s.tracking.enabled, "ms": s.tracking.ms }));
        }
        if wants(About::Pictures) {
            out.insert("pictures".into(), json!({ "timer_seconds": s.photo_3d_timer, "length_seconds": crate::screen::photo_length(s.photo_3d).seconds(), "of": if s.photo_3d_mode == orbiters_core::settings::PictureMode::World { "world" } else { "people" } }));
        }
        {
            let rt = self.n4n0.locked();
            if wants(About::Light) {
                out.insert("light".into(), rt.light.map_or(json!({ "available": false }), |l| json!({ "on": l.on, "color": orbiters_contracts::n4n0::LIGHT_COLORS.get(l.color as usize).map(|c| c.0.to_lowercase()), "brightness": l.level })));
            }
            if wants(About::N4n0) {
                out.insert("n4n0".into(), json!({ "on_avatar": rt.sender.is_some() || rt.screen_present, "shown": rt.bot, "menu_open": rt.screen.menu.open, "afk": rt.afk }));
            }
            if wants(About::Assistant) {
                out.insert("assistant".into(), json!({ "quota_used": rt.quota.as_ref().map(|q| q.used), "quota_limit": rt.quota.as_ref().map(|q| q.limit), "own_key": rt.quota.as_ref().map(|q| q.own_key) }));
            }
        }
        if wants(About::Music) {
            let (_, reading) = self.device.media.reading();
            out.insert(
                "music".into(),
                json!({
                    "playing": reading.media.as_ref().filter(|m| !m.title.is_empty()).map(|m| json!({ "title": context::data(&m.title, NAME_CHARS), "artist": context::data(&m.artist, NAME_CHARS), "playing": m.playing })),
                    "volume_percent": reading.volume.map(|v| v.percent),
                }),
            );
        }
        if wants(About::World) {
            let w = self.host.world();
            out.insert("world".into(), json!({ "in_world": w.in_world, "name": w.world_name.as_deref().map(|n| context::data(n, NAME_CHARS)), "people_besides_owner": w.others() }));
        }
        if wants(About::Calls) {
            let calls = self.host.calls();
            out.insert("calls".into(), json!({ "in_call": calls.call.as_ref().map(|c| context::data(&c.name, NAME_CHARS)), "can_call": calls.contacts.len() }));
        }
        if wants(About::Version) {
            out.insert("version".into(), json!(self.host.app_version()));
        }
        // The app's own (explorer points, friends, recording, fast walk's carrying…), as it gives them.
        if let Value::Object(map) = app {
            for (k, v) in map {
                let a = About::ALL.into_iter().find(|a| a.key() == k);
                if a.is_none_or(&wants) {
                    out.insert(k, v);
                }
            }
        }
        Value::Object(out)
    }

    /// Whether a copy could be undone, when `intent` is one (the clipboard is read for nothing else).
    pub(crate) fn see_clipboard(&self, intent: &Intent, facts: &mut Facts) {
        facts.clipboard = intent.copies() && self.device.clipboard.restorable().is_some();
    }

    /// A question the app answers by itself (batch 1201 A: "who's online" went through the model for dozens of seconds, and
    /// the model misread the list): from the very list Home shows and VRChat's log, at once, with no network. Said in the
    /// conversation with its cards, on the avatar's panel, and told to the model at its next turn.
    pub(crate) fn answer_locally(&self, text: &str, question: intents::quick::Question) {
        use intents::quick::Question;
        let started = Instant::now();
        self.add_line(N4n0Who::You, text.to_string());
        let quoted = context::quoted(text, 200);
        let (answer, panel, note, refs, taint) = match question {
            Question::WhoIsOnline => {
                let listed = self.host.assistant_intent(&Intent::FriendsOnline, None, &Value::Null);
                match listed {
                    Ok(value) => {
                        let (answer, panel, english) = who_is_online_words(&value);
                        let found = crate::cited::of_result(&Intent::FriendsOnline, &value);
                        let refs = crate::cited::cite(&answer, &found, &[]);
                        let note = format!("The owner asked {quoted}; Orbiters - N4N0 answered it itself from Home's friends list: {english}"); // i18n: not shown
                        (answer, panel, note, refs, context::Taint::Others)
                    }
                    Err(_) => {
                        let answer = tr("No friends list yet: connect your VRChat account in Orbiters - N4N0's Settings, or run VRCX or VRCNext.").to_string();
                        let panel = orbiters_n4n0_core::text::latin(|| tr("No friends list yet: connect VRChat in Settings.").to_string());
                        let note = format!("The owner asked {quoted}; Orbiters - N4N0 said itself that it has no friends list (no VRChat account connected, no VRCX or VRCNext)."); // i18n: not shown
                        (answer, panel, note, Vec::new(), context::Taint::None)
                    }
                }
            }
            // Who is here to join (batch 1260: asked it, N4N0 named two friends who might come later, with eleven in the game).
            Question::WhoToJoin => match self.host.assistant_intent(&Intent::FriendsOnline, None, &Value::Null) {
                Ok(value) => {
                    // The history only settles between two who are both here, and speaks alone when nobody is.
                    let history = |ask, days| self.host.assistant_intent(&Intent::MyHistory { ask, days, subject: None }, None, &Value::Null).unwrap_or(Value::Null);
                    let here = value.get("in_game_count").and_then(Value::as_u64).unwrap_or(0) > 0;
                    let known = if here { history(intents::HistoryAsk::TopPeople, Some(90)) } else { history(intents::HistoryAsk::OnlineSoon, None) };
                    let say = || who_to_join_words(&value, &known);
                    let answer = say();
                    let mut found = crate::cited::of_result(&Intent::FriendsOnline, &value);
                    if !here {
                        found.extend(crate::cited::of_result(&Intent::MyHistory { ask: intents::HistoryAsk::OnlineSoon, days: None, subject: None }, &known));
                    }
                    let refs = crate::cited::cite(&answer, &found, &[]);
                    let english = orbiters_i18n::in_language(orbiters_i18n::Language::En, say);
                    let note = format!("The owner asked {quoted}; Orbiters - N4N0 answered it itself from Home's friends list: {english}"); // i18n: not shown
                    (answer, String::new(), note, refs, context::Taint::Others)
                }
                Err(_) => {
                    let answer = tr("No friends list yet: connect your VRChat account in Orbiters - N4N0's Settings, or run VRCX or VRCNext.").to_string();
                    let note = format!("The owner asked {quoted}; Orbiters - N4N0 said itself that it has no friends list (no VRChat account connected, no VRCX or VRCNext)."); // i18n: not shown
                    (answer, String::new(), note, Vec::new(), context::Taint::None)
                }
            },
            Question::WhereAmI => {
                let running = self.host.scene().vrchat;
                let world = self.host.world();
                let name = world.world_name.as_deref().filter(|n| world.in_world && !n.trim().is_empty()).map(|n| context::data(n, NAME_CHARS));
                let others = world.others();
                // Only what VRChat's log confirmed (A02): a join under way has no roster yet, and a new world's name may come
                // only on arrival.
                let words = |latin: bool| -> String {
                    let say = || match (&name, running, world.in_world, world.arrived) {
                        (_, false, _, _) => tr("VRChat is not running.").to_string(),
                        (_, true, false, _) => tr("You're not in a world yet.").to_string(),
                        (Some(n), true, true, false) => tr!("You're joining {world}: VRChat has not said who is there yet.", world = n),
                        (None, true, true, false) => tr("You're joining a world: VRChat has not named it yet.").to_string(),
                        (None, true, true, true) => tr("You're in a world VRChat's log has not named.").to_string(),
                        (Some(n), true, true, true) if others == 0 => tr!("You're in {world}, with nobody else.", world = n),
                        (Some(n), true, true, true) if others == 1 => tr!("You're in {world}, with 1 other person.", world = n),
                        (Some(n), true, true, true) => tr!("You're in {world}, with {count} other people.", world = n, count = others),
                    };
                    if latin { orbiters_n4n0_core::text::latin(say) } else { say() }
                };
                let refs = match (&name, &world.world_id, &world.instance) {
                    (Some(n), Some(id), Some(instance)) if !instance.is_empty() => {
                        vec![crate::cited::Cited::Instance { location: format!("{id}:{instance}"), world: n.clone() }]
                    }
                    (Some(n), Some(id), _) => vec![crate::cited::Cited::World { id: id.clone(), name: n.clone(), author: None, people: None }],
                    _ => Vec::new(),
                };
                let refs: Vec<crate::cited::Cited> = refs.into_iter().filter(crate::cited::Cited::valid).collect();
                let english = orbiters_i18n::in_language(orbiters_i18n::Language::En, || words(false));
                let note = format!("The owner asked {quoted}; Orbiters - N4N0 answered it itself from VRChat's log: {english}"); // i18n: not shown
                (words(false), words(true), note, refs, if name.is_some() { context::Taint::Others } else { context::Taint::None })
            }
            // The owner's own history (batch 1201 A3), from this computer's records: what the data shows, and from when.
            Question::FavoriteWorld | Question::PlayedThisWeek | Question::TopPeople | Question::OnlineSoon => {
                let (ask, days) = match question {
                    Question::FavoriteWorld => (intents::HistoryAsk::TopWorlds, Some(90)),
                    Question::PlayedThisWeek => (intents::HistoryAsk::PlayTime, Some(7)),
                    Question::OnlineSoon => (intents::HistoryAsk::OnlineSoon, None),
                    _ => (intents::HistoryAsk::TopPeople, Some(90)),
                };
                let value = self.host.assistant_intent(&Intent::MyHistory { ask, days, subject: None }, None, &Value::Null).unwrap_or(Value::Null);
                let say = || history_words(question, &value);
                let answer = say();
                let english = orbiters_i18n::in_language(orbiters_i18n::Language::En, say);
                let note = format!("The owner asked {quoted}; Orbiters - N4N0 answered it itself from the history on this computer: {english}"); // i18n: not shown
                // The panel never shows it (owner-only below): its line is the neutral one.
                // The friends it names, as cards (batch 1260).
                let refs = match question {
                    Question::OnlineSoon => crate::cited::cite(&answer, &crate::cited::of_result(&Intent::MyHistory { ask, days, subject: None }, &value), &[]),
                    _ => Vec::new(),
                };
                (answer, String::new(), note, refs, context::Taint::Others)
            }
        };
        // Who may read it (A01): the friends list is the owner's alone, whatever the avatar's panel would show of it.
        let audience = match question {
            Question::WhereAmI => crate::runtime::Audience::Anyone,
            // Friends, places and time of the owner's own: theirs alone.
            Question::WhoIsOnline | Question::WhoToJoin | Question::FavoriteWorld | Question::PlayedThisWeek | Question::TopPeople | Question::OnlineSoon => crate::runtime::Audience::Owner,
        };
        let mut rt = self.n4n0.locked();
        // A conversation that already named something of the owner's keeps its answers off the avatar (A01).
        let audience = if rt.assistant.private_said { crate::runtime::Audience::Owner } else { audience };
        rt.answer_line(answer, refs);
        rt.show_answer(if panel.is_empty() { "-" } else { &panel }, audience);
        if audience == crate::runtime::Audience::Owner {
            rt.assistant.private_said = true;
        }
        rt.notes.push(context::Note::new(&note, taint));
        drop(rt);
        self.log_line(
            match question {
                Question::WhoIsOnline | Question::WhoToJoin => "friends_online",
                Question::WhereAmI => "where_am_i",
                _ => "my_history",
            },
            match question {
                Question::WhoIsOnline | Question::WhoToJoin => Intent::FriendsOnline.says(),
                Question::WhereAmI => Intent::WhereAmI.says(),
                Question::OnlineSoon => Intent::MyHistory { ask: intents::HistoryAsk::OnlineSoon, days: None, subject: None }.says(),
                _ => Intent::MyHistory { ask: intents::HistoryAsk::TopWorlds, days: None, subject: None }.says(),
            },
            Risk::Act,
            Outcome::Done,
            None,
            Via::Quick,
        );
        crate::timing::local_answer(started.elapsed());
        self.publish();
        self.keep_conversation();
    }

    /// The offline path: the person's sentence `text` was a known command; `actions` run now, in order. Said in the
    /// conversation, on the avatar's panel, logged, and told to the model at its next turn.
    pub(crate) fn quick(&self, text: &str, actions: Vec<Action>) {
        self.add_line(N4n0Who::You, text.to_string());
        let mut facts = self.assistant_facts();
        let (mut said, mut said_en, mut refused, mut panel) = (Vec::new(), Vec::new(), Vec::new(), Vec::<String>::new());
        let (mut asked, mut asked_en) = (Vec::new(), Vec::new());
        for action in actions {
            match action {
                Action::App(intent) => match {
                    self.see_clipboard(&intent, &mut facts);
                    intents::gate(&intent, &facts, false)
                } {
                    Gate::Run => match self.permit_said(&Action::App(intent.clone())).ok_or_else(String::new).and_then(|permit| self.intent_run(&permit, intent.clone(), Via::Quick)) {
                        Ok(_) => {
                            said.push(intent.says());
                            said_en.push(intent.what());
                        }
                        Err(e) => refused.push(format!("{} ({})", intent.says(), short(&e))),
                    },
                    Gate::Refuse(_) => {
                        let why = facts.lacks(&intent).map(|n| n.says().to_string()).unwrap_or_else(|| tr(intents::NOT_NOW).to_string());
                        self.intent_log(&intent, Outcome::Refused, Some(why.clone()), Via::Quick);
                        refused.push(format!("{} ({why})", intent.says()));
                    }
                    // The status and what else is the account's: asked about first, as the model's call would be (r23).
                    Gate::Confirm => {
                        self.intent_log(&intent, Outcome::Asked, None, Via::Quick);
                        asked_en.push(intent.what());
                        asked.push(Action::App(intent));
                    }
                    Gate::Offer(_) => refused.push(intent.says()),
                    Gate::Instead(page) => {
                        self.intent_log(&intent, Outcome::Refused, Some(tr("Not from your account yet: its page opened instead.").into()), Via::Quick);
                        self.open_instead(page, Via::Quick);
                        refused.push(format!("{} ({})", intent.says(), tr("not from your account yet")));
                    }
                },
                other => {
                    let words = crate::runtime::action_says(&other);
                    let english = orbiters_i18n::in_language(orbiters_i18n::Language::En, || crate::runtime::action_says(&other));
                    match self.permit_said(&other).ok_or_else(String::new).and_then(|permit| self.run_action_for_assistant(&permit, other)) {
                        Ok(_) => {
                            // The music and the light say what they did in the conversation themselves: the panel says it.
                            self.log_line("quick", words.clone(), Risk::Act, Outcome::Done, None, Via::Quick);
                            panel.push(words);
                            said_en.push(english);
                        }
                        Err(e) => {
                            self.log_line("quick", words.clone(), Risk::Act, Outcome::Failed, Some(short(&e)), Via::Quick);
                            refused.push(format!("{words} ({})", short(&e)));
                        }
                    }
                }
            }
        }
        let mut rt = self.n4n0.locked();
        if !said.is_empty() {
            rt.line(N4n0Who::N4n0, said.join(" · "));
        }
        panel.extend(said.iter().cloned());
        if !panel.is_empty() {
            let words = panel.join(", ");
            rt.show(&orbiters_n4n0_core::text::latin(|| format!("{words}.")));
        }
        if !refused.is_empty() {
            rt.line(N4n0Who::Error, tr!("Not done: {what}", what = refused.join("; ")));
            if panel.is_empty() {
                rt.show(tr_latin("I can't do that now."));
            }
        }
        let quoted = context::quoted(text, 200);
        let mut note = format!("The owner said {quoted} and Orbiters - N4N0 did it by itself, without you: {}.", if said_en.is_empty() { "nothing".to_string() } else { said_en.join(", ") }); // i18n: not shown
        if !asked_en.is_empty() {
            note.push_str(&format!(" It asked the owner first about: {}.", asked_en.join(", "))); // i18n: not shown
        }
        rt.notes.push(context::Note::new(&note, Default::default()));
        drop(rt);
        if !asked.is_empty() {
            self.ask_owner(asked);
        }
        self.publish();
        self.keep_conversation();
    }
}

/// A proper name of a history's source.
fn source_name(key: &str) -> &'static str {
    match key {
        "vrcx" => "VRCX",                     // i18n: not shown (a program's name)
        "vrcnext" => "VRCNext",               // i18n: not shown (a program's name)
        "vrchat" => "VRChat",                 // i18n: not shown (a program's name)
        _ => "Orbiters - N4N0",               // i18n: not shown (a program's name)
    }
}

/// From when the history knows, and from where (batch 1201 A3): "This history goes back to 2026-06-02 (VRCX, VRCNext)."
fn since_words(value: &Value) -> Option<String> {
    let sources = value.get("sources").and_then(Value::as_array)?;
    let from = sources.iter().filter_map(|s| s.get("from").and_then(Value::as_str)).min()?;
    let names: Vec<&str> = sources.iter().filter_map(|s| s.get("source").and_then(Value::as_str)).map(source_name).collect();
    Some(tr!("This history goes back to {date} ({sources}).", date = from, sources = names.join(", ")))
}

/// N4N0's own answer to a history question from `my_history`'s value (batch 1201 A3), in the person's language.
pub(crate) fn history_words(question: intents::quick::Question, value: &Value) -> String {
    use intents::quick::Question;
    let str_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let hours = |v: &Value| v.get("hours").and_then(Value::as_f64).map_or_else(String::new, |h| format!("{h}"));
    let mut parts: Vec<String> = Vec::new();
    match question {
        Question::FavoriteWorld => {
            let worlds = value.get("worlds").and_then(Value::as_array).cloned().unwrap_or_default();
            match worlds.first().filter(|w| w.get("hours").and_then(Value::as_f64).unwrap_or(0.0) > 0.0) {
                Some(w) => parts.push(tr!("Over the last 3 months, the world you spent the most time in is {world}: {hours} h over {visits} visits.", world = str_of(w, "world"), hours = hours(w), visits = w.get("visits").and_then(Value::as_u64).unwrap_or(0))),
                None => match worlds.first() {
                    Some(w) => parts.push(tr!("Over the last 3 months, the world you visited most is {world} ({visits} visits).", world = str_of(w, "world"), visits = w.get("visits").and_then(Value::as_u64).unwrap_or(0))),
                    None => parts.push(tr("Nothing is logged on this computer for the last 3 months yet.").to_string()),
                },
            }
            if let Some(v) = value.get("most_visited").filter(|v| v.is_object()) {
                parts.push(tr!("The one you visited most is {world} ({visits} visits).", world = str_of(v, "world"), visits = v.get("visits").and_then(Value::as_u64).unwrap_or(0)));
            }
            let mut favorites: Vec<String> = Vec::new();
            for key in ["vrchat_favorites", "local_favorites"] {
                for f in value.get(key).and_then(Value::as_array).into_iter().flatten() {
                    let name = str_of(f, "world");
                    if !name.is_empty() && !favorites.contains(&name) {
                        favorites.push(name);
                    }
                }
            }
            if !favorites.is_empty() {
                let more = favorites.len().saturating_sub(3);
                let mut shown: Vec<String> = favorites.into_iter().take(3).collect();
                if more > 0 {
                    shown.push(tr!("{count} more", count = more));
                }
                parts.push(tr!("In your favourites: {worlds}.", worlds = shown.join(", ")));
            }
        }
        Question::PlayedThisWeek => {
            let visits = value.get("visits").and_then(Value::as_u64).unwrap_or(0);
            if visits == 0 {
                parts.push(tr("No VRChat visit is logged on this computer for the last 7 days.").to_string());
            } else {
                parts.push(tr!("In the last 7 days you played {hours} h, over {visits} visits.", hours = hours(value), visits = visits));
                let unknown = value.get("visits_without_length").and_then(Value::as_u64).unwrap_or(0);
                if unknown > 0 {
                    parts.push(tr!("{count} of them have no known length and are not counted.", count = unknown));
                }
            }
        }
        // Batch 1214 step 4: a chance from habits, said as one, the friends seen little marked as a guess.
        Question::OnlineSoon => {
            let friends = value.get("friends").and_then(Value::as_array).cloned().unwrap_or_default();
            let percent = |v: &Value, k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
            let likely: Vec<&Value> = friends.iter().filter(|f| f.get("online_now").is_none() && percent(f, "chance_within_3_hours_percent") >= 1).take(3).collect();
            if friends.is_empty() {
                parts.push(tr("No friend's past presence is kept on this computer yet, so there is nothing to go on.").to_string());
            } else if likely.is_empty() {
                parts.push(tr("None of your friends who are offline usually comes online around this time.").to_string());
            } else {
                let listed: Vec<String> = likely
                    .iter()
                    .map(|f| {
                        let (name, hour, three) = (str_of(f, "name"), percent(f, "chance_within_1_hour_percent"), percent(f, "chance_within_3_hours_percent"));
                        if f.get("evidence").and_then(Value::as_str) == Some("little") {
                            tr!("{name}: {hour} % within the hour, {three} % within 3 hours (a guess: little seen of them)", name = name, hour = hour, three = three)
                        } else {
                            tr!("{name}: {hour} % within the hour, {three} % within 3 hours", name = name, hour = hour, three = three)
                        }
                    })
                    .collect();
                parts.push(tr!("Most likely to come online soon, from their past habits: {people}.", people = listed.join("; ")));
                parts.push(tr("A chance, never a promise.").to_string());
            }
            return parts.join(" ");
        }
        _ => {
            let people = value.get("people").and_then(Value::as_array).cloned().unwrap_or_default();
            if people.is_empty() {
                parts.push(tr("No time with other people is logged on this computer for the last 3 months.").to_string());
            } else {
                let listed: Vec<String> = people.iter().take(5).map(|p| tr!("{name} ({hours} h)", name = str_of(p, "name"), hours = hours(p))).collect();
                parts.push(tr!("Over the last 3 months you spent the most time with: {people}.", people = listed.join(", ")));
            }
        }
    }
    if let Some(since) = since_words(value) {
        parts.push(since);
    }
    parts.join(" ")
}

/// Names listed in a local "who is online" answer at most, per section; the rest is counted.
const LOCAL_NAMES: usize = 12;

/// N4N0's own answer to "who is online" from `friends_online`'s value (batch 1201 A): the window's words, the avatar panel's
/// (Latin letters, short), and the model's note (English).
pub(crate) fn who_is_online_words(value: &Value) -> (String, String, String) {
    let items: Vec<&Value> = value.get("friends").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default();
    let in_game: Vec<&Value> = items.iter().copied().filter(|f| f.get("_where").and_then(Value::as_str).is_some_and(|w| !matches!(w, "website" | "offline"))).collect();
    let website: Vec<&Value> = items.iter().copied().filter(|f| f.get("_where").and_then(Value::as_str) == Some("website")).collect();
    let count = |k: &str, listed: usize| value.get(k).and_then(Value::as_u64).map_or(listed, |n| n as usize);
    let (n_game, n_web) = (count("in_game_count", in_game.len()), count("on_website_count", website.len()));
    let behind = value.get("_behind").and_then(Value::as_bool).unwrap_or(false);
    let name = |f: &Value| f.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
    let one = |f: &Value| -> String {
        let n = name(f);
        match f.get("_where").and_then(Value::as_str) {
            Some("world") => match f.get("_world").and_then(Value::as_str).filter(|w| !w.is_empty()) {
                Some(w) => tr!("{name} in {world}", name = n, world = w),
                None => n,
            },
            Some("private") => tr!("{name} (private)", name = n),
            Some("traveling") => tr!("{name} (between worlds)", name = n),
            _ => n,
        }
    };
    let list = |people: &[&Value], total: usize, each: &dyn Fn(&Value) -> String| -> String {
        let mut shown: Vec<String> = people.iter().take(LOCAL_NAMES).map(|f| each(f)).collect();
        let more = total.saturating_sub(shown.len());
        if more > 0 {
            shown.push(tr!("{count} more", count = more));
        }
        shown.join(", ")
    };
    let say = |each: &dyn Fn(&Value) -> String| -> String {
        let mut parts = Vec::new();
        // What the list shows, and first whether it may be behind (A02).
        if behind {
            parts.push(tr("This list may be out of date.").to_string());
        }
        if n_game > 0 {
            parts.push(tr!("In the game ({count}): {names}.", count = n_game, names = list(&in_game, n_game, each)));
        } else {
            parts.push(tr("Your friends list shows nobody in the game.").to_string());
        }
        if n_web > 0 {
            parts.push(tr!("On the website ({count}): {names}.", count = n_web, names = list(&website, n_web, &|f: &Value| name(f))));
        }
        parts.join(" ")
    };
    let answer = say(&one);
    // The avatar's panel: short, names only.
    let panel = orbiters_n4n0_core::text::latin(|| {
        let names: Vec<String> = in_game.iter().take(5).map(|f| name(f)).collect();
        match n_game {
            0 => tr("Your friends list shows nobody in the game.").to_string(),
            _ => tr!("In the game ({count}): {names}", count = n_game, names = names.join(", ")),
        }
    });
    let english = orbiters_i18n::in_language(orbiters_i18n::Language::En, || say(&one));
    (answer, panel, english)
}

/// Instances named after the first in an answer to "who should I join", and people named in one sentence.
const JOIN_MORE: usize = 2;
const JOIN_NAMES: usize = 4;

/// N4N0's own answer to "who should I join?" (batch 1260), from `friends_online`'s value: who is in the game now, those one
/// can join first, each with the place and the friends there; then who can only be asked for an invite. `known`: with someone
/// in the game, who the owner spent the most time with (it settles between friends who are both here); with nobody, who may
/// come later. Nobody is named who is not in one of these lists.
pub(crate) fn who_to_join_words(value: &Value, known: &Value) -> String {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let yes = |v: &Value, k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
    let rows = |v: &Value, k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let listed = |mut names: Vec<String>| -> String {
        let more = names.len().saturating_sub(JOIN_NAMES);
        names.truncate(JOIN_NAMES);
        if more > 0 {
            names.push(tr!("{count} more", count = more));
        }
        names.join(", ")
    };
    let mut parts = Vec::new();
    if yes(value, "_behind") {
        parts.push(tr("This list may be out of date.").to_string());
    }
    let here = rows(value, "_to_join");
    if here.is_empty() {
        parts.push(tr("None of your friends is in the game right now.").to_string());
        if rows(known, "friends").iter().any(|f| f.get("chance_within_3_hours_percent").and_then(Value::as_i64).unwrap_or(0) >= 1) {
            parts.push(history_words(intents::quick::Question::OnlineSoon, known));
        }
        return parts.join(" ");
    }
    let (mut can, rest): (Vec<Value>, Vec<Value>) = here.into_iter().filter(|f| !yes(f, "with_the_owner_now")).partition(|f| yes(f, "can_join"));
    // Among those one can join and whose colour says the same, who the owner is with most.
    let people = rows(known, "people");
    let close = |f: &Value| people.iter().position(|p| p.get("ref") == f.get("ref")).unwrap_or(usize::MAX);
    can.sort_by_key(|f| (!text(f, "status").starts_with("blue"), close(f)));
    // One instance each, its people together.
    let mut places: Vec<(String, String, Vec<String>)> = Vec::new();
    for f in &can {
        let (at, name) = (text(f, "_at"), text(f, "name"));
        match places.iter_mut().find(|(there, ..)| *there == at) {
            Some((_, _, names)) => names.push(name),
            None => places.push((at, text(f, "_world"), vec![name])),
        }
    }
    let mut places = places.into_iter();
    if let Some((_, world, mut names)) = places.next() {
        let first = names.remove(0);
        parts.push(match (world.is_empty(), names.is_empty()) {
            (false, false) => tr!("Join {name} in {world}: {people} there too.", name = first, world = world, people = listed(names)),
            (false, true) => tr!("Join {name} in {world}.", name = first, world = world),
            (true, false) => tr!("Join {name}: {people} there too.", name = first, people = listed(names)),
            (true, true) => tr!("Join {name}.", name = first),
        });
        let others: Vec<String> = places
            .take(JOIN_MORE)
            .map(|(_, world, names)| if world.is_empty() { listed(names) } else { tr!("{name} in {world}", name = listed(names), world = world) })
            .collect();
        if !others.is_empty() {
            parts.push(tr!("You can also join {people}.", people = others.join("; ")));
        }
    }
    let ask: Vec<String> = rest.iter().filter(|f| matches!(text(f, "_where").as_str(), "private" | "world")).map(|f| text(f, "name")).collect();
    match (can.is_empty(), ask.is_empty()) {
        (true, false) => parts.push(tr!("Nobody can be joined without an invite right now. In the game: {people}.", people = listed(ask))),
        (false, false) => parts.push(tr!("By invite only: {people}.", people = listed(ask))),
        (true, true) => match rest.is_empty() {
            // Only where they are is not known, or everyone is here already.
            false => parts.push(tr!("In the game, but where is not known: {people}.", people = listed(rest.iter().map(|f| text(f, "name")).collect()))),
            true => parts.push(tr("Your friends in the game are already with you.").to_string()),
        },
        (false, true) => {}
    }
    parts.join(" ")
}

/// The start of an error, for a line.
fn short(e: &str) -> String {
    e.chars().take(120).collect()
}

#[cfg(test)]
mod local_answer_tests {
    use super::*;

    /// Batch 1201 A: "who's online" answered by the app itself from Home's list: those in the game named with where they
    /// are, those on the website after, a list not live said so; nobody in the game said plainly.
    #[test]
    fn who_is_online_is_said_from_the_list_home_shows() {
        let value = json!({
            "in_game_count": 3, "on_website_count": 1, "offline_count": 190, "_behind": true,
            "friends": [
                { "ref": "usr_a", "name": "Kira", "section": "in the game", "_where": "world", "_world": "Midnight Rooftop" },
                { "ref": "usr_b", "name": "Moth", "section": "in the game", "_where": "private", "_world": "" },
                { "ref": "usr_c", "name": "Juni", "section": "in the game", "_where": "unknown", "_world": "" },
                { "ref": "usr_d", "name": "Pebble", "section": "on the website", "_where": "website", "_world": "" },
            ],
        });
        let (answer, panel, english) = orbiters_i18n::in_language(orbiters_i18n::Language::En, || who_is_online_words(&value));
        assert_eq!(answer, "This list may be out of date. In the game (3): Kira in Midnight Rooftop, Moth (private), Juni. On the website (1): Pebble.");
        assert!(panel.starts_with("In the game (3): Kira, Moth, Juni"), "{panel}");
        assert_eq!(english, answer);
        let nobody = json!({ "in_game_count": 0, "on_website_count": 0, "offline_count": 193, "friends": [] });
        let (answer, _, _) = orbiters_i18n::in_language(orbiters_i18n::Language::En, || who_is_online_words(&nobody));
        assert_eq!(answer, "Your friends list shows nobody in the game.");
    }
}

#[cfg(test)]
mod who_to_join_tests {
    use super::*;

    fn friend(name: &str, at: &str, world: &str, extra: Value) -> Value {
        let mut v = json!({ "ref": format!("usr_{name}"), "name": name, "_where": if at.is_empty() { "private" } else { "world" }, "_world": world, "_at": at, "can_join": !at.is_empty() });
        for (k, x) in extra.as_object().cloned().unwrap_or_default() {
            v[k] = x;
        }
        v
    }

    fn said(value: &Value, known: &Value) -> String {
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || who_to_join_words(value, known))
    }

    /// Batch 1260, the owner's words: "I asked it to tell me who I should join and it only told me about friends that might
    /// get online in the future rather than those who are already here". Those here, where, with whom; who may come only
    /// when nobody is here.
    #[test]
    fn who_to_join_names_who_is_here_and_never_who_may_come() {
        let value = json!({ "in_game_count": 6, "_to_join": [
            friend("Kira", "wrld_a:1", "Midnight Rooftop", json!({ "status": "green (online)" })),
            friend("Moth", "wrld_a:1", "Midnight Rooftop", json!({ "status": "green (online)" })),
            friend("Wren", "wrld_b:2", "Sky Lounge", json!({ "status": "green (online)" })),
            friend("Juni", "", "", json!({ "status": "orange (ask me)" })),
            friend("Lark", "wrld_c:3", "Here", json!({ "with_the_owner_now": true })),
        ] });
        let later = json!({ "friends": [{ "ref": "usr_Nym", "name": "Nym", "chance_within_1_hour_percent": 40, "chance_within_3_hours_percent": 68, "evidence": "much" }] });
        assert_eq!(said(&value, &Value::Null), "Join Kira in Midnight Rooftop: Moth there too. You can also join Wren in Sky Lounge. By invite only: Juni.");
        assert!(!said(&value, &later).contains("Nym"), "who may come later is not here");
        // The one the owner is with most, of two who are both here.
        let people = json!({ "people": [{ "ref": "usr_Wren", "name": "Wren" }] });
        assert!(said(&value, &people).starts_with("Join Wren in Sky Lounge. You can also join Kira, Moth in Midnight Rooftop."), "{}", said(&value, &people));
        // Only private ones: said so. Nobody: said so, and only then who may come.
        let private = json!({ "in_game_count": 1, "_to_join": [friend("Juni", "", "", json!({}))] });
        assert_eq!(said(&private, &Value::Null), "Nobody can be joined without an invite right now. In the game: Juni.");
        let nobody = json!({ "in_game_count": 0, "_to_join": [] });
        assert_eq!(said(&nobody, &Value::Null), "None of your friends is in the game right now.");
        assert!(said(&nobody, &later).starts_with("None of your friends is in the game right now. Most likely to come online soon"), "{}", said(&nobody, &later));
        let with_me = json!({ "in_game_count": 1, "_to_join": [friend("Lark", "wrld_c:3", "Here", json!({ "with_the_owner_now": true }))] });
        assert_eq!(said(&with_me, &Value::Null), "Your friends in the game are already with you.");
    }
}

#[cfg(test)]
mod history_answer_tests {
    use super::*;
    use intents::quick::Question;

    /// Batch 1201 A3: "what's my favourite map?" answered from the history: the most time, the most visits, the favourites,
    /// and from when it knows; nothing logged said as such.
    #[test]
    fn the_favourite_map_is_said_from_what_the_history_shows() {
        let value = json!({
            "worlds": [{ "world": "Midnight Rooftop", "hours": 14.0, "visits": 9 }, { "world": "Moon Garden", "hours": 3.5, "visits": 12 }],
            "most_visited": { "world": "Moon Garden", "visits": 12 },
            "vrchat_favorites": [{ "world": "Sky Lounge", "list": "Chill" }],
            "local_favorites": [{ "world": "Midnight Rooftop", "list": "Best", "app": "vrcnext" }],
            "sources": [{ "source": "vrcx", "from": "2026-03-04", "to": "2026-12-01" }, { "source": "orbiters_n4n0", "from": "2026-10-20", "to": "2026-12-02" }],
        });
        let said = orbiters_i18n::in_language(orbiters_i18n::Language::En, || history_words(Question::FavoriteWorld, &value));
        assert_eq!(
            said,
            "Over the last 3 months, the world you spent the most time in is Midnight Rooftop: 14 h over 9 visits. The one you visited most is Moon Garden (12 visits). In your favourites: Sky Lounge, Midnight Rooftop. This history goes back to 2026-03-04 (VRCX, Orbiters - N4N0)."
        );
        let nothing = orbiters_i18n::in_language(orbiters_i18n::Language::En, || history_words(Question::FavoriteWorld, &json!({ "worlds": [], "sources": [] })));
        assert_eq!(nothing, "Nothing is logged on this computer for the last 3 months yet.");
        let week = json!({ "hours": 6.5, "visits": 11, "visits_without_length": 2, "sources": [{ "source": "orbiters_n4n0", "from": "2026-11-01" }] });
        let said = orbiters_i18n::in_language(orbiters_i18n::Language::En, || history_words(Question::PlayedThisWeek, &week));
        assert!(said.starts_with("In the last 7 days you played 6.5 h, over 11 visits. 2 of them have no known length"), "{said}");
        // Batch 1214 step 4: who might come online soon, as chances, a little-seen friend as a guess, the online ones left out.
        let soon = json!({ "friends": [
            { "name": "Kira", "chance_within_1_hour_percent": 32, "chance_within_3_hours_percent": 64, "evidence": "much" },
            { "name": "Lark", "online_now": true },
            { "name": "Moth", "chance_within_1_hour_percent": 2, "chance_within_3_hours_percent": 5, "evidence": "little" },
            { "name": "Wren", "chance_within_1_hour_percent": 0, "chance_within_3_hours_percent": 0, "evidence": "some" },
        ] });
        let said = orbiters_i18n::in_language(orbiters_i18n::Language::En, || history_words(Question::OnlineSoon, &soon));
        assert_eq!(
            said,
            "Most likely to come online soon, from their past habits: Kira: 32 % within the hour, 64 % within 3 hours; Moth: 2 % within the hour, 5 % within 3 hours (a guess: little seen of them). A chance, never a promise."
        );
        let quiet = json!({ "friends": [{ "name": "Wren", "chance_within_1_hour_percent": 0, "chance_within_3_hours_percent": 0, "evidence": "much" }] });
        let said = orbiters_i18n::in_language(orbiters_i18n::Language::En, || history_words(Question::OnlineSoon, &quiet));
        assert_eq!(said, "None of your friends who are offline usually comes online around this time.");
        for language in [orbiters_i18n::Language::Fr, orbiters_i18n::Language::Es, orbiters_i18n::Language::PtBr, orbiters_i18n::Language::Ja] {
            let said = orbiters_i18n::in_language(language, || history_words(Question::OnlineSoon, &soon));
            assert!(said.contains("Kira") && said.contains("64") && !said.starts_with("Most likely"), "{language:?}: {said}");
        }
        // In each language, a sentence of its own (the catalog has them all: orbiters-i18n's test).
        for language in [orbiters_i18n::Language::Fr, orbiters_i18n::Language::Es, orbiters_i18n::Language::Ja] {
            let said = orbiters_i18n::in_language(language, || history_words(Question::FavoriteWorld, &value));
            assert!(said.contains("Midnight Rooftop") && !said.starts_with("Over the last"), "{language:?}: {said}");
        }
    }
}
