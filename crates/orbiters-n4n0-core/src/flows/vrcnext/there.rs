//! One of our flows as one of VRCNext's: whole, doing the same, or not at all, with what does not fit named in the flow's own words.

use super::here::{DAYS, KINDS, PARAMETERS, STATUSES};
use super::{Book, ACTIONS_MOST, FLOWS_MOST, TRIGGERS_MOST};
use crate::automations::{Condition, Person};
use crate::flows::also::{BLANKS, UNTIL};
use crate::flows::{mine, plain, walk, Cause, Check, Clock, Facts, Flow, More, Run, Start, Step, Turn, Who, ACCESS, ONE};
use crate::watches::When;
use orbiters_core::launcher::Status;
use orbiters_i18n::tr;
use serde_json::{json, Map, Value};

/// A flow of ours that fits there.
#[derive(Clone, Debug, PartialEq)]
pub struct Fits {
    pub id: String,
    /// It, as VRCNext's file is to have it.
    pub raw: String,
    /// The named switches it needs there, as they are here.
    pub switches: Vec<(String, bool)>,
}

/// The number `flow` has there: always the same for the same flow, so that one that is in both is known to be.
pub fn id(flow: &Flow) -> String {
    let mut n = format!("{}/{}/{}", flow.account, flow.id, flow.made_at).bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = String::from("flow_"); // i18n: not shown (another program's word)
    for _ in 0..8 {
        out.push(char::from(digits[(n % 36) as usize]));
        n /= 36;
    }
    out
}

/// Whether there is room in `book` for one flow more with `triggers`; else why not.
pub fn room(book: &Book, triggers: usize) -> Result<(), String> {
    if book.flows.len() >= FLOWS_MOST {
        return Err(tr("VRCNext holds 4 flows: move or delete one there first").into());
    }
    if book.triggers() + triggers > TRIGGERS_MOST {
        return Err(tr("VRCNext runs flows with 16 triggers in all: move or delete one there first").into());
    }
    Ok(())
}

/// `flow` as theirs, or all of it that does not fit; whether there is [`room`] for it is another matter. `groups`: the account's favourite groups; `on`: the switches that are on here;
/// `now_ms`: when it is made.
pub fn there(flow: &Flow, book: &Book, groups: &[String], on: &[String], now_ms: i64) -> Result<Fits, Vec<String>> {
    // The person's own blocks are what they hold there.
    let flow = &any_world(&Flow { steps: mine::apart(&flow.steps, None), otherwise: mine::apart(&flow.otherwise, None), ..flow.clone() });
    let mut w = Writer { flow, groups, no: Vec::new(), made: 0, id: id(flow) };
    let roots = w.roots();
    if flow.until.is_some() || flow.once {
        w.no.push(tr("It ends by itself").into());
    }
    let actions = roots.iter().map(actions).sum::<usize>();
    if actions > ACTIONS_MOST {
        w.no.push(tr("More than 20 steps, which VRCNext does not run").into());
    }
    let mut no: Vec<String> = Vec::new();
    w.no.into_iter().for_each(|n| if !no.contains(&n) { no.push(n) });
    if !no.is_empty() {
        return Err(no);
    }
    let switches = flow.switches().into_iter().map(|n| (n.clone(), on.contains(&n))).collect();
    let name = if flow.name.trim().is_empty() { plain(&flow.sentence()) } else { flow.name.trim().to_string() };
    let whole = json!({ "Id": w.id, "Name": name, "Enabled": flow.on, "Workspace": { "blocks": { "languageVersion": 0, "blocks": roots } }, "CreatedAt": now_ms, "UpdatedAt": now_ms }); // i18n: not shown (another program's fields)
    let line = if book.text.contains("\r\n") || !book.text.contains('\n') { "\r\n    " } else { "\n    " };
    let raw = serde_json::to_string_pretty(&whole).unwrap_or_default().replace('\n', line);
    Ok(Fits { id: w.id, raw, switches })
}

/// How many of the blocks do something.
fn actions(v: &Value) -> usize {
    match v {
        Value::Object(o) => {
            let kind = o.get("type").and_then(Value::as_str).unwrap_or_default();
            let does = ["af_set_status", "af_invite_friend", "af_send_", "af_switch_", "af_osc_", "af_set_bio_text", "af_set_home_world"].iter().any(|k| kind.starts_with(k)); // i18n: not shown (another program's words)
            usize::from(does) + o.values().map(actions).sum::<usize>()
        }
        Value::Array(a) => a.iter().map(actions).sum(),
        _ => 0,
    }
}

struct Writer<'a> {
    flow: &'a Flow,
    groups: &'a [String],
    no: Vec<String>,
    made: u32,
    id: String,
}

impl Writer<'_> {
    fn no(&mut self, what: impl Into<String>) -> Value {
        self.no.push(what.into());
        Value::Null
    }

    fn block(&mut self, kind: &str, fields: Value, inputs: Vec<(&str, Value)>) -> Value {
        self.made += 1;
        let mut b = Map::new();
        b.insert("type".into(), kind.into());
        b.insert("id".into(), format!("{}{:07}", self.id, self.made).into());
        if fields.as_object().is_some_and(|f| !f.is_empty()) {
            b.insert("fields".into(), fields);
        }
        let inputs: Map<String, Value> = inputs.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.to_string(), json!({ "block": v }))).collect();
        if !inputs.is_empty() {
            b.insert("inputs".into(), Value::Object(inputs));
        }
        Value::Object(b)
    }

    fn plain(&mut self, kind: &str) -> Value {
        self.block(kind, json!({}), Vec::new())
    }

    fn they(&mut self) -> Value {
        self.plain("af_triggering_user")
    }

    fn chain(all: Vec<Value>) -> Value {
        all.into_iter().rev().fold(Value::Null, |next, mut b| {
            if let Some(o) = b.as_object_mut().filter(|_| !next.is_null()) {
                o.insert("next".into(), json!({ "block": next }));
            }
            b
        })
    }

    /// `all` joined two by two by `kind` (and, or); none of none.
    fn all(&mut self, kind: &str, all: Vec<Value>) -> Value {
        all.into_iter().reduce(|a, b| self.block(kind, json!({}), vec![("A", a), ("B", b)])).unwrap_or(Value::Null)
    }

    fn not(&mut self, what: Value) -> Value {
        let no = self.block("af_bool", json!({ "BOOL": "FALSE" }), Vec::new());
        self.is(what, no)
    }

    fn is(&mut self, a: Value, b: Value) -> Value {
        self.block("af_compare", json!({ "OP": "EQ" }), vec![("A", a), ("B", b)])
    }

    fn turned(&mut self, what: Value, not: bool) -> Value {
        if not { self.not(what) } else { what }
    }

    fn if_(&mut self, asks: Value, then: Value, other: Value) -> Value {
        let kind = if other.is_null() { "af_if" } else { "af_if_else" };
        self.block(kind, json!({}), vec![("IF0", asks), ("DO0", then), ("ELSE", other)])
    }

    /// The blocks that start it, each with everything it does.
    fn roots(&mut self) -> Vec<Value> {
        let flow = self.flow;
        // Each person of a list has a trigger of their own, where VRCNext's names one.
        let people = |who: &Who| -> Vec<Option<Person>> {
            match who {
                Who::People { people } => people.iter().cloned().map(Some).collect(),
                _ => vec![None],
            }
        };
        let id = |p: &Option<Person>| p.as_ref().map(|p| p.id.clone()).unwrap_or_default();
        let hats: Vec<(&str, Value)> = match &flow.start {
            Start::Friend { who, when: When::InWorld, contains: None } => people(who).iter().map(|p| ("af_trigger_friend_joins_instance", json!({ "FRIEND_ID": id(p) }))).collect(),
            Start::Someone { who, comes } => {
                let kind = if *comes { "af_trigger_user_joins" } else { "af_trigger_user_leaves" };
                let fields = |p: &Option<Person>| if p.is_some() { json!({ "FILTER": true, "USER_ID": id(p) }) } else { json!({ "FILTER": false }) };
                people(who).iter().map(|p| (kind, fields(p))).collect()
            }
            Start::InviteRequest { .. } => vec![("af_trigger_invite_request_received", json!({}))],
            Start::Invited { .. } => vec![("af_trigger_invite_received", json!({}))],
            Start::At { minute, .. } => vec![("af_trigger_time", json!({ "HH": minute / 60, "MM": minute % 60, "AMPM": "24" }))],
            Start::Every { minutes } => vec![("af_trigger_interval_minutes", json!({ "MIN": minutes }))],
            Start::World => vec![("af_trigger_world_change", json!({}))],
            Start::MyStatus { .. } => vec![("af_trigger_own_status_change", json!({}))],
            Start::Press => vec![("af_trigger_manual", json!({}))],
            other => {
                self.no.push(plain(&other.says()));
                Vec::new()
            }
        };
        if hats.len() > 1 && flow.rest > 0 {
            // Each would keep still on its own.
            self.no.push(tr("A pause between runs, with several people").into());
        }
        if hats.is_empty() {
            self.does();
        }
        let mut out = Vec::new();
        for (i, (kind, fields)) in hats.into_iter().enumerate() {
            let does = self.does();
            let filter = fields.get("FILTER").cloned();
            let mut hat = self.block(kind, fields, vec![("DO", does)]);
            if let Some(o) = hat.as_object_mut() {
                if let Some(on) = filter {
                    o.insert("extraState".into(), json!({ "filterEnabled": on }));
                }
                o.insert("x".into(), 40.into());
                o.insert("y".into(), (40 + 420 * i).into());
            }
            out.push(hat);
        }
        out
    }

    /// Everything under a trigger: whom it starts for, what must hold, the pause, the steps.
    fn does(&mut self) -> Value {
        let flow = self.flow;
        let mut then = self.steps(&flow.steps);
        let other = self.steps(&flow.otherwise);
        if flow.rest > 0 {
            if !other.is_null() {
                self.no.push(tr("A pause between runs, with “otherwise”").into());
            }
            // VRCNext's own ends after an hour.
            if flow.rest > 3_600 {
                self.no.push(tr("A pause of more than an hour").into());
            }
            let secs = self.block("af_number", json!({ "VALUE": flow.rest }), Vec::new());
            then = self.block("af_cooldown", json!({}), vec![("SECS", secs), ("DO", then)]);
        }
        let must = self.must(&flow.only_if);
        let for_whom = self.for_whom();
        if other.is_null() {
            let mut all = for_whom;
            all.extend(must);
            let asks = self.all("af_and", all);
            return if asks.is_null() { then } else { self.if_(asks, then, Value::Null) };
        }
        // "Otherwise" is for those who start it, and nobody else.
        let asks = self.all("af_and", must);
        let inner = self.if_(asks, then, other);
        let outer = self.all("af_and", for_whom);
        if outer.is_null() { inner } else { self.if_(outer, inner, Value::Null) }
    }

    /// `checks`, those joined by "or" as one: all of them must hold.
    fn must(&mut self, checks: &[Check]) -> Vec<Value> {
        let mut must: Vec<Value> = Vec::new();
        for c in checks {
            let one = self.check(c.bare());
            match must.pop() {
                Some(before) if c.is_or() => {
                    let either = self.all("af_or", vec![before, one]);
                    must.push(either);
                }
                before => {
                    must.extend(before);
                    must.push(one);
                }
            }
        }
        must
    }

    /// Whom or when it starts for, where VRCNext's trigger does not say.
    fn for_whom(&mut self) -> Vec<Value> {
        let flow = self.flow;
        let asks = match &flow.start {
            Start::InviteRequest { who } => Some((who, "af_invite_request_from_friend")),
            Start::Invited { who } => Some((who, "af_invite_from_friend")),
            Start::Friend { who, .. } | Start::Someone { who, .. } => Some((who, "")),
            Start::At { days, .. } if !days.is_empty() && days.len() < 7 => return vec![self.days(days)],
            Start::MyStatus { to: Some(to) } => return vec![self.my_status(*to)],
            _ => None,
        };
        match asks {
            Some((Who::People { people }, from)) if !from.is_empty() => {
                let all = people.iter().map(|p| self.block(from, json!({ "FRIEND_ID": p.id }), Vec::new())).collect();
                vec![self.all("af_or", all)]
            }
            Some((Who::Favourites, _)) => vec![self.favourite()],
            Some((Who::Anyone, _)) if matches!(flow.start, Start::Someone { .. }) => {
                let they = self.they();
                vec![self.block("af_is_friend", json!({}), vec![("USER", they)])]
            }
            _ => Vec::new(),
        }
    }

    /// They are in one of the favourite groups: VRCNext asks of one at a time.
    fn favourite(&mut self) -> Value {
        if self.groups.is_empty() {
            return self.no(tr("any favourite friend"));
        }
        let groups = self.groups;
        let all = groups.iter().map(|g| self.group(g)).collect();
        self.all("af_or", all)
    }

    fn group(&mut self, id: &str) -> Value {
        let they = self.they();
        self.block("af_is_favorite_friend", json!({ "FAV_GROUP": id }), vec![("USER", they)])
    }

    fn days(&mut self, days: &[u8]) -> Value {
        let ticks: Map<String, Value> = DAYS.iter().enumerate().map(|(i, d)| (d.to_string(), days.contains(&(i as u8)).into())).collect();
        self.block("af_on_days", Value::Object(ticks), Vec::new())
    }

    fn status(&mut self, status: Status) -> &'static str {
        STATUSES.iter().find(|(s, _)| *s == status).map_or_else(
            || {
                self.no.push(crate::automations::status_name(status).into());
                ""
            },
            |(_, word)| word,
        )
    }

    fn my_status(&mut self, status: Status) -> Value {
        let word = self.status(status);
        self.block("af_own_status", json!({ "STATUS": word }), Vec::new())
    }

    fn count(&mut self, op: &str, n: u32) -> Value {
        let (count, n) = (self.plain("af_get_user_count"), self.block("af_number", json!({ "VALUE": n }), Vec::new()));
        self.block("af_compare", json!({ "OP": op }), vec![("A", count), ("B", n)])
    }

    fn here(&mut self, p: &Person) -> Value {
        let user = self.block("af_friend_obj", json!({ "FRIEND_ID": p.id }), Vec::new());
        self.block("af_in_same_instance", json!({}), vec![("USER", user)])
    }

    fn check(&mut self, check: &Check) -> Value {
        match check {
            Check::Later(_) => {
                self.no.push(tr("A block of a newer N4N0").into());
                Value::Null
            }
            Check::There(Condition::MyStatus { any_of }) => {
                let all = any_of.iter().map(|s| self.my_status(*s)).collect();
                self.all("af_or", all)
            }
            Check::There(Condition::MoreThan { players }) => self.count("GT", *players),
            Check::There(Condition::FewerThan { players }) => self.count("LT", *players),
            Check::There(Condition::Present { people }) => {
                let all = people.iter().map(|p| self.here(p)).collect();
                self.all("af_and", all)
            }
            Check::There(Condition::Absent { people }) => {
                let all: Vec<Value> = people.iter().map(|p| self.here(p)).collect();
                let all = all.into_iter().map(|h| self.not(h)).collect();
                self.all("af_and", all)
            }
            Check::Clock(Clock::Between { from, to }) => {
                // The last minute is in it there.
                let last = (to + 1439) % 1440;
                self.block("af_between_time", json!({ "HH1": from / 60, "MM1": from % 60, "AMPM1": "24", "HH2": last / 60, "MM2": last % 60, "AMPM2": "24" }), Vec::new())
            }
            Check::Clock(Clock::Days { days }) => self.days(days),
            Check::Clock(Clock::Playing) => self.plain("af_is_game_running"),
            Check::More(More::Friend { not }) => {
                let they = self.they();
                let is = self.block("af_is_friend", json!({}), vec![("USER", they)]);
                self.turned(is, *not)
            }
            Check::More(More::Favourite { group, not }) => {
                let is = match group {
                    Some(g) => self.group(&g.id),
                    None => self.favourite(),
                };
                self.turned(is, *not)
            }
            Check::More(More::Theirs { any_of }) => {
                let mut all = Vec::new();
                for s in any_of {
                    let (they, word) = (self.they(), self.status(*s));
                    all.push(self.block("af_has_status", json!({ "STATUS": word }), vec![("USER", they)]));
                }
                self.all("af_or", all)
            }
            Check::More(More::WithMe { not }) => {
                let they = self.they();
                let is = self.block("af_in_same_instance", json!({}), vec![("USER", they)]);
                self.turned(is, *not)
            }
            Check::More(More::World { worlds, not }) => {
                let mut all = Vec::new();
                for w in worlds {
                    let me = self.plain("af_own_user");
                    let (here, there) = (self.block("af_get_current_world", json!({}), vec![("USER", me)]), self.block("af_world_obj", json!({ "WORLD_ID": w.id }), Vec::new()));
                    all.push(self.is(here, there));
                }
                let is = self.all("af_or", all);
                self.turned(is, *not)
            }
            Check::More(More::Avatar { avatars, not }) => {
                let all = avatars.iter().map(|a| self.block("af_is_my_avatar", json!({ "AVATAR_ID": a.id }), Vec::new())).collect();
                let is = self.all("af_or", all);
                self.turned(is, *not)
            }
            Check::More(More::Access { any_of }) => {
                let mut all = Vec::new();
                for a in any_of {
                    let Some(at) = ACCESS.iter().position(|x| x == a) else { return self.no(plain(&check.says())) };
                    let (mine, kind) = (self.plain("af_get_instance_type"), self.block("af_instance_type_obj", json!({ "INSTANCE_TYPE": KINDS[at] }), Vec::new()));
                    all.push(self.is(mine, kind));
                }
                self.all("af_or", all)
            }
            Check::More(More::Switch { name, on }) => {
                let is = self.switch(name);
                self.turned(is, !on)
            }
            Check::More(More::TheirText { contains, whole: true }) => {
                let they = self.they();
                self.block("af_has_status_text", json!({ "TEXT": contains.trim() }), vec![("USER", they)])
            }
            Check::More(More::MyText { contains, whole: true }) => self.block("af_own_status_text", json!({ "TEXT": contains.trim() }), Vec::new()),
            Check::Clock(Clock::Date { month, day, year: Some(year) }) => self.block("af_is_date", json!({ "DD": day, "MM": month, "YYYY": year }), Vec::new()),
            Check::More(More::TheirText { .. } | More::MyText { .. } | More::Osc { .. } | More::Frames(_) | More::Ping(_) | More::Silent { .. } | More::Pose { .. }) | Check::Clock(Clock::Date { .. }) => self.no(plain(&check.says())),
            Check::Or { or } => self.check(or),
        }
    }

    fn switch(&mut self, name: &str) -> Value {
        self.block("af_get_condition", json!({ "NAME": name.trim() }), Vec::new())
    }

    fn turn(&mut self, name: &str, on: bool) -> Value {
        self.block("af_set_condition", json!({ "NAME": name.trim(), "VALUE": if on { "TRUE" } else { "FALSE" } }), Vec::new())
    }

    fn steps(&mut self, steps: &[Step]) -> Value {
        let mut all = Vec::new();
        for (i, step) in steps.iter().enumerate() {
            if let Step::Wait { seconds } = step {
                let then = self.steps(&steps[i + 1..]);
                let secs = self.block("af_number", json!({ "VALUE": seconds }), Vec::new());
                all.push(self.block("af_wait_for", json!({}), vec![("SECS", secs), ("DO", then)]));
                break;
            }
            if let Step::Until { check, minutes: UNTIL } = step {
                let then = self.steps(&steps[i + 1..]);
                let (asks, yes) = (self.check(check.bare()), self.block("af_bool", json!({ "BOOL": "TRUE" }), Vec::new()));
                all.push(self.block("af_wait_until", json!({}), vec![("COND", asks), ("STATE", yes), ("DO", then)]));
                break;
            }
            // There the row goes on at once when a wait stands inside a block of it.
            if matches!(step, Step::If { .. }) && i + 1 < steps.len() && walk::all(std::slice::from_ref(step)).iter().any(|s| s.waits()) {
                self.no.push(tr("An “only if” that waits, with more after it").into());
            }
            all.push(self.step(step));
        }
        Self::chain(all)
    }

    fn step(&mut self, step: &Step) -> Value {
        match step {
            Step::Tell { text } => self.tell(step, text),
            Step::Status { status } => {
                let word = self.status(*status);
                self.block("af_set_status", json!({ "STATUS": word, "TEXT": "" }), Vec::new())
            }
            Step::Invite if self.flow.asks(step) => self.no(tr("Ask me before inviting")),
            Step::Invite => {
                let they = self.they();
                self.block("af_invite_friend", json!({}), vec![("USER", they)])
            }
            Step::Avatar { avatar } => self.block("af_switch_avatar_id", json!({ "AVATAR_ID": avatar.id }), Vec::new()),
            Step::Parameter { name, to, turn } => {
                let address = if name.starts_with('/') { format!("{PARAMETERS}{name}") } else { name.clone() };
                let (kind, value) = match *to {
                    to if *turn => ("af_osc_set_bool", self.block("af_bool", json!({ "BOOL": if to == 0 { "FALSE" } else { "TRUE" } }), Vec::new())),
                    to if to.abs() <= ONE => ("af_osc_set_float", self.block("af_number", json!({ "VALUE": to as f64 / ONE as f64 }), Vec::new())),
                    to if to % ONE == 0 && (0..=255 * ONE).contains(&to) => ("af_osc_set_int", self.block("af_number", json!({ "VALUE": to / ONE }), Vec::new())),
                    _ => return self.no(step.says()),
                };
                self.block(kind, json!({ "PARAM": address, "PICK": "" }), vec![("VALUE", value)])
            }
            Step::Switch { name, turn: Turn::Flip } => {
                let (is, off, on) = (self.switch(name), self.turn(name, false), self.turn(name, true));
                self.if_(is, off, on)
            }
            Step::Switch { name, turn } => self.turn(name, *turn == Turn::On),
            // What asks each time here would be done there without.
            Step::AskInvite { .. } | Step::Answer { .. } | Step::Bring { .. } => self.no(tr!("Ask me before: {step}", step = step.says())),
            Step::If { only_if, steps, otherwise } => {
                let (then, other) = (self.steps(steps), self.steps(otherwise));
                let must = self.must(only_if);
                let asks = self.all("af_and", must);
                self.if_(asks, then, other)
            }
            Step::Loop { .. } => self.no(tr("A repeat: VRCNext has no block for it")),
            Step::Home { world: None } => self.plain("af_set_home_world"),
            Step::Bio { text } => self.block("af_set_bio_text", json!({ "TEXT": text.trim() }), Vec::new()),
            _ => self.no(step.says()),
        }
    }

    /// Our words with their blanks, as VRCNext's own changing parts between them; without words, what happened.
    fn tell(&mut self, step: &Step, text: &str) -> Value {
        let text = if text.trim().is_empty() { self.happened() } else { Some(text.trim().to_string()) };
        let Some(text) = text else { return self.no(step.says()) };
        let mut parts: Vec<Value> = Vec::new();
        let mut words = String::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let blank = BLANKS.into_iter().find(|b| rest.starts_with(b));
            let Some(blank) = blank else {
                let c = rest.chars().next().unwrap_or_default();
                words.push(c);
                rest = &rest[c.len_utf8()..];
                continue;
            };
            self.words(&mut parts, &mut words);
            rest = &rest[blank.len()..];
            let part = match (blank, &self.flow.start) {
                ("{friend}", start) if start.who().is_some() => self.plain("af_get_joined_player_name"),
                ("{time}", _) => self.plain("af_get_time"),
                ("{people}", _) => self.plain("af_get_user_count"),
                ("{avatar}", _) => self.plain("af_get_avatar_name"),
                ("{instance}", _) => self.plain("af_get_instance_type_label"),
                ("{status}", start) if start.who().is_some() => self.block("af_friend_status", json!({ "FRIEND_ID": "" }), Vec::new()),
                ("{text}", start) if start.who().is_some() => self.block("af_friend_status_text", json!({ "FRIEND_ID": "" }), Vec::new()),
                ("{world}", Start::Friend { .. }) => self.block("af_friend_world", json!({ "FRIEND_ID": "" }), Vec::new()),
                ("{world}", start) if !matches!(start, Start::Invited { .. }) => self.plain("af_get_world_name"),
                _ => return self.no(tr!("{step}: “{text}”", step = step.says(), text = text)),
            };
            parts.push(part);
        }
        if parts.is_empty() {
            return self.block("af_send_notification", json!({ "TEXT": text }), Vec::new());
        }
        self.words(&mut parts, &mut words);
        let value = self.all("af_join_text", parts);
        self.block("af_send_notification_value", json!({}), vec![("VALUE", value)])
    }

    /// The words gathered so far as a part of their own. VRCNext puts the space between two parts itself.
    fn words(&mut self, parts: &mut Vec<Value>, words: &mut String) {
        let said = std::mem::take(words);
        if !said.trim().is_empty() {
            let said = said.trim();
            parts.push(self.block("af_text", json!({ "TEXT": said }), Vec::new()));
        }
    }

    /// What a flow without words tells ([`Flow::told`]), its changing parts as blanks.
    fn happened(&self) -> Option<String> {
        let cause = match &self.flow.start {
            Start::Friend { when, contains, .. } => Cause::Friend { when: *when, contains: contains.clone() },
            Start::InviteRequest { .. } => Cause::Request { id: String::new() },
            Start::At { .. } | Start::Every { .. } => Cause::Time { due: 0 },
            Start::World => Cause::World,
            Start::Someone { comes, .. } => Cause::Room { comes: *comes },
            Start::MyStatus { to: Some(status) } => Cause::Status { status: *status },
            Start::Press => Cause::Press,
            _ => return None,
        };
        let run = Run::new(0, 0, vec![Person::new("", "{friend}")], cause);
        Some(Flow::told("", &run, &Facts { time: "{time}".into(), world: "{world}".into(), ..Facts::default() }))
    }
}

/// VRCNext's start by a world names none: which world, and which kind of instance, are checks there. What it does otherwise is not for
/// any other world.
fn any_world(flow: &Flow) -> Flow {
    let Start::Into { worlds, access } = &flow.start else { return flow.clone() };
    let mut checks = Vec::new();
    if !worlds.is_empty() {
        checks.push(Check::More(More::World { worlds: worlds.clone(), not: false }));
    }
    if !access.is_empty() {
        checks.push(Check::More(More::Access { any_of: access.clone() }));
    }
    if flow.otherwise.is_empty() {
        checks.extend(flow.only_if.iter().cloned());
        return Flow { start: Start::World, only_if: checks, ..flow.clone() };
    }
    let inner = Step::If { only_if: flow.only_if.clone(), steps: flow.steps.clone(), otherwise: flow.otherwise.clone() };
    Flow { start: Start::World, only_if: checks, steps: vec![inner], otherwise: Vec::new(), ..flow.clone() }
}
