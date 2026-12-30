//! "When ChatGPT asks" (the Automation page, batch 1237 slice 5; the model: `orbiters_n4n0_core::flows::asked`).
//!
//! ChatGPT, that the person connected to their Orbiters account, may press the flows they switched on for it, on this computer. The
//! request comes over the event stream the app keeps open anyway (`controller/social_messages.rs`): with the switch on the stream
//! says `computer=1`, and only then does Orbiters ever send one. With it off nothing is asked of Orbiters and nothing comes.
//!
//! A request holds a flow's number and, for a flow that takes it, one word: a status, or a friend's name looked for here. It is
//! over 60 seconds after ChatGPT asked. This computer says it has the flow (`take`), judges it as any other run, asks the person when
//! it asks, and only then tells Orbiters it begins (`begin`), which is let through once: an answer lost on the way means that
//! the flow is not run, never that it is run twice. Orbiters learns "done", or why not in a word of a fixed list; whom it was about,
//! where and what was said stay here, in the page's history.
//!
//! What a flow does on the person's Orbiters account (an event drafted, an idea, an update) goes the ordinary way, as the member.

use super::social_messages::{get, op_ok, rfc3339, with_body};
use super::{unix_ms, Controller, Shared};
use crate::automations_view::Choices;
use orbiters_core::account::Api;
use orbiters_core::features::FeatureCache;
use orbiters_core::history_store::{meta, set_meta};
use orbiters_core::locks::*;
use orbiters_core::service_accounts::is_service;
use orbiters_core::{log_info, log_warn};
use orbiters_i18n::{tr, tr_n};
use orbiters_n4n0_core::automations::{is_user_id, Person};
use orbiters_n4n0_core::flows::asked::{self, Key, Said, Takes};
use orbiters_n4n0_core::flows::{Cause, Flow, Run, Start, Step, Went};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// The feature Orbiters lets a member have (the owner's account alone at first).
const FEATURE: &str = "n4n0-chatgpt"; // i18n: not shown (a feature's name)
/// The switch and this computer's key in the account's store: a computer's own, never carried to another.
pub(super) const KEPT: &str = "chatgpt"; // i18n: not shown (a store's key)
/// After a no, or no answer: asked again this much later at the earliest, by the page and by the stream's own turns.
const AGAIN_PAGE: Duration = Duration::from_secs(30);
const AGAIN: Duration = Duration::from_secs(600);
/// The requests remembered, so that one told twice is looked at once.
const SEEN_MOST: usize = 200;
/// The longest a request can last, whatever the server says.
const LEFT_MOST_MS: i64 = 60_000;

/// What the account's store keeps of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    on: bool,
    key: String,
}

/// A request this computer took, until it says how it went.
struct Open {
    api: Api,
    token: String,
    device: String,
    /// Unix ms.
    until: u64,
    begun: bool,
}

#[derive(Default)]
pub(super) struct Runtime {
    /// The server and credential `allowed` was answered for.
    member: Option<(String, String)>,
    allowed: FeatureCache,
    tried: Option<Instant>,
    kept: Kept,
    open: HashMap<String, Open>,
    seen: VecDeque<String>,
    loading: bool,
    /// What the page shows was given with the state (pictures): nothing here changes it.
    given: bool,
}

impl Runtime {
    fn on(&self) -> bool {
        self.kept.on && self.allowed.allowed()
    }
}

/// What the model is told of how a run went; `begun`: Orbiters let it through.
fn told(went: &Went, begun: bool) -> &'static str {
    // i18n: not shown (Orbiters' own words for it)
    match went {
        Went::Done | Went::Otherwise { .. } | Went::TimeUp { .. } if begun => "done",
        Went::NotRun { .. } if begun => "not_held",
        _ if begun => "failed",
        Went::Refused => "declined",
        Went::Unanswered => "unanswered",
        _ => "not_possible",
    }
}

impl Controller {
    /// The switch and the key of the account just loaded (its store is open already).
    pub(super) fn chatgpt_read(&self) -> bool {
        let kept: Kept = self.automations.locked().conn.as_ref().and_then(|c| meta(c, KEPT)).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
        let on = kept.on;
        self.chatgpt.locked().kept = kept;
        on
    }

    /// Asks Orbiters whether this member has it, when that is not known or is old. On the caller's thread.
    fn chatgpt_ask(&self, api: &Api, token: &str, again: Duration) {
        let member = (api.url(""), token.to_string());
        {
            let mut rt = self.chatgpt.locked();
            if rt.member.as_ref() != Some(&member) {
                (rt.member, rt.allowed, rt.tried) = (Some(member.clone()), FeatureCache::default(), None);
            }
            if (rt.allowed.allowed() && !rt.allowed.due()) || rt.tried.is_some_and(|t| t.elapsed() < again) {
                return;
            }
            rt.tried = Some(Instant::now());
        }
        let answer = api.member_feature(token, FEATURE);
        let mut rt = self.chatgpt.locked();
        if rt.member.as_ref() == Some(&member) {
            // No answer is no yes: the page shows nothing it could not keep.
            rt.allowed.set(matches!(answer, Ok(true)));
        }
    }

    /// Whether the stream about to be open for this member says that this computer can be asked. Orbiters is asked for the feature
    /// only with the person's own switch on.
    pub(super) fn chatgpt_wanted(&self, api: &Api, token: &str) -> bool {
        if !self.chatgpt.locked().kept.on {
            return false;
        }
        self.chatgpt_ask(api, token, AGAIN);
        self.chatgpt.locked().on()
    }

    /// The person's own switch, whatever Orbiters says.
    pub(super) fn chatgpt_switched_on(&self) -> bool {
        self.chatgpt.locked().kept.on
    }

    /// The state's own word on it stays (pictures).
    pub(crate) fn chatgpt_stand_in(&self) {
        self.chatgpt.locked().given = true;
    }

    /// What the page shows of it, when that changed. `connected`: the stream open now says that this computer can be asked.
    pub(super) fn chatgpt_publish(&self, connected: Option<bool>) {
        let (allowed, on) = {
            let rt = self.chatgpt.locked();
            if rt.given {
                return;
            }
            (rt.allowed.allowed(), rt.kept.on)
        };
        let shown = self.view().automations.chatgpt.clone();
        let mut next = crate::automations_view::ChatGpt { allowed, on, connected: allowed && on && connected.unwrap_or(shown.connected), ..shown.clone() };
        if !allowed {
            (next.choices, next.problem) = (None, None);
        }
        if next != shown {
            self.update(|s| s.automations.chatgpt = next);
        }
    }

    /// The page is on show: whether this member has it.
    pub(super) fn chatgpt_look(self: &Shared) {
        let Some((api, token)) = self.messages_signed() else {
            let mut rt = self.chatgpt.locked();
            (rt.member, rt.allowed, rt.tried) = (None, FeatureCache::default(), None);
            drop(rt);
            return self.chatgpt_publish(Some(false));
        };
        self.chatgpt_thread(move |ctl| {
            ctl.chatgpt_ask(&api, &token, AGAIN_PAGE);
            ctl.chatgpt_publish(None);
        });
    }

    fn chatgpt_thread(self: &Shared, work: impl FnOnce(&Shared) + Send + 'static) {
        use orbiters_core::app_log::OrLog as _;
        let ctl = self.clone();
        std::thread::Builder::new().name("chatgpt".into()).spawn(move || work(&ctl)).or_log("a thread could not be started"); // i18n: not shown (the log)
    }

    /// The person's switch on the page. The stream is opened again with it, or without.
    pub(super) fn chatgpt_switch(&self, on: bool) -> Result<(), String> {
        let mut kept = self.chatgpt.locked().kept.clone();
        kept.on = on;
        if kept.key.is_empty() {
            kept.key = super::vrchat_devices::random_hex();
        }
        let saved = self.automations.locked().conn.as_ref().is_some_and(|c| set_meta(c, KEPT, &serde_json::to_string(&kept).unwrap_or_default()).is_ok());
        if !saved {
            return Err(Self::not_saved());
        }
        self.chatgpt.locked().kept = kept;
        self.chatgpt_publish(None);
        self.messages_look_again();
        Ok(())
    }

    /// The flows ChatGPT may press now, by the number Orbiters knows each by.
    fn chatgpt_flows(&self) -> Vec<(u64, Flow)> {
        let key = {
            let rt = self.chatgpt.locked();
            if !rt.on() {
                return Vec::new();
            }
            Key(rt.kept.key.clone())
        };
        let s = self.view();
        let signed = super::automations::signed_in(&s);
        let Some(account) = s.automations.account.as_deref().filter(|a| signed.is_none_or(|s| s == *a)) else { return Vec::new() };
        let now = (unix_ms() / 1000) as i64;
        let mine = s.automations.flows.iter().filter(|f| f.runs_for(signed.unwrap_or_default()) && f.live(now) && f.start.asked());
        mine.map(|f| (key.number(account, f.id, f.made_at), f.clone())).collect()
    }

    /// A `computer` event of the stream, opened with `token` for `device`.
    pub(super) fn chatgpt_event(self: &Shared, api: &Api, token: &str, device: &str, data: &str) {
        let Ok(v) = serde_json::from_str::<Value>(data) else { return };
        let Some(id) = v["id"].as_str().filter(|id| op_ok(id)).map(str::to_string) else { return };
        {
            let mut rt = self.chatgpt.locked();
            let now = unix_ms();
            rt.open.retain(|_, o| now < o.until + 600_000);
            if rt.seen.contains(&id) {
                return;
            }
            rt.seen.push_back(id.clone());
            if rt.seen.len() > SEEN_MOST {
                rt.seen.pop_front();
            }
        }
        let (api, token, device) = (api.clone(), token.to_string(), device.to_string());
        let flow = v["flow"].as_str().map(str::to_string);
        match v["kind"].as_str() {
            Some("list") => self.chatgpt_thread(move |ctl| {
                let name = |f: &Flow| match &f.start {
                    Start::Asked { name, takes } => (name.trim().to_string(), takes.map(Takes::key)),
                    _ => Default::default(),
                };
                let flows: Vec<Value> = ctl.chatgpt_flows().iter().map(|(n, f)| { let (name, takes) = name(f); json!({ "id": n.to_string(), "name": name, "takes": takes }) }).collect();
                let _ = with_body(&api, &token, false, &format!("n4n0/computer/requests/{id}"), &json!({ "device": device, "step": "end", "flows": flows }));
            }),
            Some("run") => self.chatgpt_thread(move |ctl| ctl.chatgpt_asked(api, token, device, id, flow.unwrap_or_default())),
            _ => {}
        }
    }

    /// A flow is asked for: taken when it is one of this computer's, and left to the flows' own task.
    fn chatgpt_asked(self: &Shared, api: Api, token: String, device: String, id: String, number: String) {
        let path = format!("n4n0/computer/requests/{id}");
        let say = |body: Value| with_body(&api, &token, false, &path, &body);
        let Some((_, flow)) = self.chatgpt_flows().into_iter().find(|(n, _)| n.to_string() == number) else {
            let result = if self.chatgpt.locked().on() { "unknown_flow" } else { "off" }; // i18n: not shown (Orbiters' own words)
            let _ = say(json!({ "device": device, "step": "pass", "result": result }));
            return;
        };
        let taken = match say(json!({ "device": device, "step": "take" })) {
            Ok(taken) => taken,
            Err(r) => return log_info!("chatgpt: a request was over before it was taken ({status})", status = r.status), // i18n: not shown (the log)
        };
        let left = taken["left_ms"].as_i64().unwrap_or(0).clamp(0, LEFT_MOST_MS);
        let until = unix_ms() + left as u64;
        self.chatgpt.locked().open.insert(id.clone(), Open { api, token, device, until, begun: false });
        let takes = match &flow.start { Start::Asked { takes, .. } => *takes, _ => None };
        let value = taken["value"].as_str().map(|v| v.chars().take(100).collect::<String>());
        let said = {
            let s = self.view();
            let friends = s.launcher.friends.iter().filter(|f| is_user_id(&f.id) && !is_service(&f.id)).map(|f| (f.id.as_str(), f.name.as_str()));
            asked::said(takes, value.as_deref(), friends)
        };
        let (people, status) = match &said {
            Said::Friend(friend) => (vec![friend.clone()], None),
            Said::Status(status) => (Vec::new(), Some(*status)),
            _ => (Vec::new(), None),
        };
        let run = Run::new(flow.id, (unix_ms() / 1000) as i64, people, Cause::Asked { request: id.clone(), until: (until / 1000) as i64, status });
        match said {
            Said::Missing => self.chatgpt_end(&id, "needs_value"), // i18n: not shown (Orbiters' own words)
            Said::NoFriend => {
                let said = super::social_messages::clean(&value.unwrap_or_default()).replace('\n', " ");
                self.flows_went(&flow.account, &run, Went::Failed { step: 0, text: orbiters_i18n::tr!("ChatGPT asked for “{name}”, and that is not the name of one friend of yours", name = said) });
            }
            _ => self.flows_push(run),
        }
    }

    /// Whether the request of `run` can still be done.
    pub(super) fn chatgpt_waits(&self, request: &str) -> bool {
        let rt = self.chatgpt.locked();
        rt.on() && rt.open.get(request).is_some_and(|o| !o.begun && unix_ms() < o.until)
    }

    /// `run` is about to do something: Orbiters lets it through once, while ChatGPT still waits. Anything but its yes: nothing is
    /// done. A run nobody asked for over Orbiters begins at once.
    pub(super) fn chatgpt_begin(&self, run: &Run) -> Result<(), String> {
        let Some(request) = run.request() else { return Ok(()) };
        let late = || tr("ChatGPT was no longer waiting, so nothing was done").to_string();
        if !self.chatgpt_waits(request) {
            self.chatgpt_end(request, "not_possible"); // i18n: not shown (Orbiters' own words)
            return Err(late());
        }
        let Some((api, token, device)) = self.chatgpt.locked().open.get(request).map(|o| (o.api.clone(), o.token.clone(), o.device.clone())) else { return Err(late()) };
        let let_through = with_body(&api, &token, false, &format!("n4n0/computer/requests/{request}"), &json!({ "device": device, "step": "begin" }));
        let mut rt = self.chatgpt.locked();
        match let_through {
            Ok(_) => {
                if let Some(open) = rt.open.get_mut(request) {
                    open.begun = true;
                }
                Ok(())
            }
            Err(r) => {
                rt.open.remove(request);
                drop(rt);
                log_info!("chatgpt: a run was not let through ({status})", status = r.status); // i18n: not shown (the log)
                Err(late())
            }
        }
    }

    /// How `run` went, told to Orbiters when ChatGPT asked for it and nothing was said yet.
    pub(super) fn chatgpt_went(&self, run: &Run, went: &Went) {
        let Some(request) = run.request() else { return };
        let Some(begun) = self.chatgpt.locked().open.get(request).map(|o| o.begun) else { return };
        self.chatgpt_end(request, told(went, begun));
    }

    /// The end of `request`, once.
    pub(super) fn chatgpt_end(&self, request: &str, result: &'static str) {
        let Some(open) = self.chatgpt.locked().open.remove(request) else { return };
        let path = format!("n4n0/computer/requests/{request}");
        let Some(ctl) = self.self_weak.upgrade() else { return };
        ctl.chatgpt_thread(move |_| {
            let body = json!({ "device": open.device, "step": "end", "result": result });
            for wait in [0, 1_000, 3_000] {
                std::thread::sleep(Duration::from_millis(wait));
                match with_body(&open.api, &open.token, false, &path, &body) {
                    Err(r) if r.status == 0 || r.status >= 500 => {}
                    _ => return,
                }
            }
        });
    }

    /// A step on the person's Orbiters account. Sent again once when no answer came: Orbiters knows it by `op`.
    pub(super) fn flows_on_orbiters(&self, step: &Step, now: i64, offset: orbiters_n4n0_core::flows::Offset<'_>) -> Result<(), String> {
        let (api, token) = self.messages_signed().ok_or_else(|| tr("Sign in to Orbiters first").to_string())?;
        // i18n: not shown (Orbiters' own words, to the end of the body)
        let mut body = match step {
            Step::Event { event } => {
                let (starts, ends) = event.when(now, offset);
                let mut body = json!({ "action": "event", "title": event.title.trim(), "description": event.text.trim(), "startsAt": rfc3339(starts), "endsAt": rfc3339(ends), "worldId": event.world.id });
                for place in &event.places {
                    match place.id.split_once('/') {
                        Some(("discord", id)) => body["discordCommunityId"] = json!(id),
                        Some(("vrchat", id)) => body["vrchatCommunityId"] = json!(id),
                        _ => {}
                    }
                }
                body
            }
            Step::Idea { board, title, text } => json!({ "action": "idea", "boardId": board.id.parse::<u64>().unwrap_or(0), "title": title.trim(), "summary": text.trim() }),
            Step::Update { commission, text } => {
                let (kind, id) = commission.id.split_once('/').unwrap_or_default();
                json!({ "action": "commission", "kind": kind, "id": id.parse::<u64>().map(|n| json!(n)).unwrap_or_else(|_| json!(id)), "note": text.trim() })
            }
            _ => return Ok(()),
        };
        body["op"] = json!(uuid::Uuid::new_v4().to_string());
        let send = || with_body(&api, &token, false, "n4n0/computer/orbiters", &body);
        match send() {
            Err(r) if r.status == 0 && !r.offline => send(),
            answer => answer,
        }
        .map(drop)
        .map_err(|r| r.words())
    }

    /// The editor offers the boards, the commissions and the communities the steps can name.
    pub(super) fn chatgpt_choices(self: &Shared) {
        let Some((api, token)) = self.messages_signed() else {
            return self.update(|s| s.automations.chatgpt.problem = Some(tr("Sign in to Orbiters first").into()));
        };
        if std::mem::replace(&mut self.chatgpt.locked().loading, true) {
            return;
        }
        self.chatgpt_thread(move |ctl| {
            let answer = get(&api, &token, "n4n0/computer/orbiters");
            let same = ctl.messages_signed().is_some_and(|(a, t)| a.url("") == api.url("") && t == token);
            ctl.chatgpt.locked().loading = false;
            if !same {
                return;
            }
            let (choices, problem) = match answer {
                Ok(v) => (Some(choices(&v)), None),
                Err(r) => {
                    log_warn!("chatgpt: what Orbiters has for the steps could not be read ({status})", status = r.status); // i18n: not shown (the log)
                    (None, Some(r.words()))
                }
            };
            ctl.update(|s| {
                let shown = &mut s.automations.chatgpt;
                (shown.choices, shown.problem) = (choices.or(shown.choices.take()), problem);
            });
        });
    }
}

/// What Orbiters answered, as the editor's lists: each by the number the steps keep.
fn choices(v: &Value) -> Choices {
    let id = |v: &Value| v.as_str().map(str::to_string).or_else(|| v.as_u64().map(|n| n.to_string())).unwrap_or_default();
    let text = |v: &Value| super::social_messages::clean(v.as_str().unwrap_or_default()).chars().take(120).collect::<String>();
    let all = |key: &str, one: &dyn Fn(&Value) -> Person| v[key].as_array().into_iter().flatten().take(200).map(one).filter(|p| !p.id.is_empty() && !p.name.is_empty()).collect::<Vec<_>>();
    // i18n: not shown (Orbiters' own words)
    Choices {
        boards: all("boards", &|b| Person { id: id(&b["id"]), name: text(&b["name"]) }),
        commissions: all("commissions", &|c| {
            let (name, with) = (text(&c["name"]), text(&c["with"]));
            Person { id: format!("{}/{}", c["kind"].as_str().unwrap_or_default(), id(&c["id"])), name: if with.is_empty() { name } else { format!("{name} · {with}") } }
        }),
        communities: all("communities", &|c| Person { id: asked::place(c["provider"].as_str().unwrap_or_default(), &id(&c["id"])), name: text(&c["name"]) }),
    }
}

/// "ChatGPT may press 3 flows"
pub fn says(flows: usize) -> String {
    tr_n("ChatGPT may press {count} flow", "ChatGPT may press {count} flows", flows as u64)
}

#[cfg(test)]
#[path = "chatgpt_tests.rs"]
mod tests;
