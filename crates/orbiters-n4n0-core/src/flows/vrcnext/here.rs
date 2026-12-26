//! One of VRCNext's flows as flows of ours: whole, doing the same, or not at all, with the blocks that do not fit named.
//!
//! What starts a flow there is a block of its own with its steps under it, so a flow with several becomes several here. An "if" that
//! holds all the steps is what must hold here; one among other steps is not, and does not fit.

use super::{Block, Book, Theirs, TRIGGER};
use crate::automations::{is_user_id, Condition, Person};
use crate::flows::also::{self, Hook};
use crate::flows::{walk, Check, Clock, Flow, More, Start, Step, Turn, Who, ACCESS, NAME_MOST, ONE, REST_MOST, TEXT_MOST, WAIT_MOST};
use crate::watches::When;
use orbiters_core::launcher::{InstanceAccess, Status};
use orbiters_i18n::{tr, tr_ctx};
use std::cell::RefCell;

/// The names a flow is kept with, by id: people, worlds, avatars and favourite groups.
pub type Names<'a> = &'a dyn Fn(&str) -> Option<String>;

/// A flow of theirs that fits here.
#[derive(Clone, Debug, PartialEq)]
pub struct Fits {
    /// Off, without a number or an account.
    pub flows: Vec<Flow>,
    /// The named switches they look at or turn, as they are there.
    pub switches: Vec<(String, bool)>,
    /// The Discord channels they post to: number and address, for this computer's sealed store and nothing else.
    pub hooks: Vec<(String, String)>,
}

impl Fits {
    /// Whether N4N0 will ask before something VRCNext does by itself.
    pub fn asks(&self) -> bool {
        self.flows.iter().any(|f| f.all_steps().any(|s| f.asks(s)))
    }
}

/// What a status is called there.
pub(super) const STATUSES: [(Status, &str); 4] = [(Status::Active, "active"), (Status::JoinMe, "join me"), (Status::AskMe, "ask me"), (Status::Busy, "busy")]; // i18n: not shown (VRChat's own words)
/// What a kind of instance is called there, in the order of [`ACCESS`].
pub(super) const KINDS: [&str; 8] = ["public", "friends+", "friends", "invite_plus", "private", "group-public", "group-plus", "group"]; // i18n: not shown (another program's words)
/// The days there, Monday first.
pub(super) const DAYS: [&str; 7] = ["DAY_MO", "DAY_TU", "DAY_WE", "DAY_TH", "DAY_FR", "DAY_SA", "DAY_SU"]; // i18n: not shown (another program's words)
pub(super) const PARAMETERS: &str = "/avatar/parameters/"; // i18n: not shown (VRChat's address)

/// The blocks known here, with their fields and what goes into them: one with anything else is of a later VRCNext.
const KNOWN: &[(&str, &[&str], &[&str])] = &[
    // i18n: not shown (another program's words)
    ("af_trigger_interval_minutes", &["MIN"], &["DO"]),
    ("af_trigger_world_change", &[], &["DO"]),
    ("af_trigger_user_joins", &["FILTER", "USER_ID"], &["DO"]),
    ("af_trigger_user_leaves", &["FILTER", "USER_ID"], &["DO"]),
    ("af_trigger_user_joins_or_leaves", &["FILTER", "USER_ID"], &["DO"]),
    ("af_trigger_own_status_change", &[], &["DO"]),
    ("af_trigger_manual", &[], &["DO"]),
    ("af_trigger_time", &["HH", "MM", "AMPM"], &["DO"]),
    ("af_trigger_invite_received", &[], &["DO"]),
    ("af_trigger_invite_request_received", &[], &["DO"]),
    ("af_trigger_friend_joins_instance", &["FRIEND_ID"], &["DO"]),
    ("af_if", &[], &["IF0", "DO0"]),
    ("af_if_else", &[], &["IF0", "DO0", "ELSE"]),
    ("af_wait_for", &[], &["SECS", "DO"]),
    ("af_cooldown", &[], &["SECS", "DO"]),
    ("af_and", &[], &["A", "B"]),
    ("af_or", &[], &["A", "B"]),
    ("af_compare", &["OP"], &["A", "B"]),
    ("af_bool", &["BOOL"], &[]),
    ("af_number", &["VALUE"], &[]),
    ("af_get_condition", &["NAME"], &[]),
    ("af_set_condition", &["NAME", "VALUE"], &[]),
    ("af_is_time", &["HH", "MM", "AMPM"], &[]),
    ("af_between_time", &["HH1", "MM1", "AMPM1", "HH2", "MM2", "AMPM2"], &[]),
    ("af_on_days", &DAYS, &[]),
    ("af_is_game_running", &[], &[]),
    ("af_is_friend", &[], &["USER"]),
    ("af_is_favorite_friend", &["FAV_GROUP"], &["USER"]),
    ("af_invite_from_friend", &["FRIEND_ID"], &[]),
    ("af_invite_request_from_friend", &["FRIEND_ID"], &[]),
    ("af_has_status", &["STATUS"], &["USER"]),
    ("af_own_status", &["STATUS"], &[]),
    ("af_in_same_instance", &[], &["USER"]),
    ("af_is_my_avatar", &["AVATAR_ID"], &[]),
    ("af_get_current_world", &[], &["USER"]),
    ("af_world_obj", &["WORLD_ID"], &[]),
    ("af_get_my_avatar", &[], &[]),
    ("af_avatar_obj", &["AVATAR_ID"], &[]),
    ("af_get_user_count", &[], &[]),
    ("af_get_instance_type", &[], &[]),
    ("af_instance_type_obj", &["INSTANCE_TYPE"], &[]),
    ("af_friend_obj", &["FRIEND_ID"], &[]),
    ("af_user_obj", &["USER_ID"], &[]),
    ("af_own_user", &[], &[]),
    ("af_triggering_user", &[], &[]),
    ("af_set_status", &["STATUS", "TEXT"], &[]),
    ("af_invite_friend", &[], &["USER"]),
    ("af_send_notification", &["TEXT"], &[]),
    ("af_send_notification_value", &[], &["VALUE"]),
    ("af_send_advanced_notification", &["TEXT"], &["VALUE"]),
    ("af_switch_own_avatar", &["AVATAR_ID"], &[]),
    ("af_switch_favorite_avatar", &["AVATAR_ID"], &[]),
    ("af_switch_avatar_id", &["AVATAR_ID"], &[]),
    ("af_osc_set_bool", &["PARAM", "PICK"], &["VALUE"]),
    ("af_osc_set_float", &["PARAM", "PICK"], &["VALUE"]),
    ("af_osc_set_int", &["PARAM", "PICK"], &["VALUE"]),
    ("af_text", &["TEXT"], &[]),
    ("af_join_text", &[], &["A", "B"]),
    ("af_get_world_name", &[], &[]),
    ("af_get_time", &[], &[]),
    ("af_get_joined_player_name", &[], &[]),
    ("af_get_left_player_name", &[], &[]),
    ("af_friend_world", &["FRIEND_ID"], &[]),
    ("af_wait_until", &[], &["COND", "STATE", "DO"]),
    ("af_is_date", &["DD", "MM", "YYYY"], &[]),
    ("af_has_status_text", &["TEXT"], &["USER"]),
    ("af_own_status_text", &["TEXT"], &[]),
    ("af_set_bio_text", &["TEXT"], &[]),
    ("af_request_invite", &[], &["USER"]),
    ("af_answer_invite", &["TEXT"], &[]),
    ("af_answer_invite_request", &["TEXT"], &[]),
    ("af_set_home_world", &[], &[]),
    ("af_close_vrchat", &[], &[]),
    ("af_send_webhook", &["WEBHOOK", "TEXT"], &[]),
    ("af_send_webhook_value", &["WEBHOOK"], &["VALUE"]),
    ("af_send_advanced_webhook", &["WEBHOOK", "TEXT"], &["VALUE"]),
    ("af_friend_status", &["FRIEND_ID"], &[]),
    ("af_friend_status_text", &["FRIEND_ID"], &[]),
    ("af_get_avatar_name", &[], &[]),
    ("af_get_instance_type_label", &[], &[]),
];
/// What a block may have besides: where it lies, how it looks, a comment on it.
const BESIDE: [&str; 13] = ["type", "id", "x", "y", "fields", "inputs", "next", "extraState", "collapsed", "inline", "icons", "deletable", "movable"]; // i18n: not shown (another program's words)

/// Why a block does not fit, in the person's words.
type No = String;

/// `flow` as ours, or every block of it that does not fit, each once.
pub fn here(flow: &Theirs, book: &Book, names: Names<'_>) -> Result<Fits, Vec<No>> {
    let mut no: Vec<No> = Vec::new();
    let mut flows = Vec::new();
    let hooks = RefCell::new(Vec::new());
    if flow.roots.is_none() {
        return Err(vec![tr("Blocks of a newer VRCNext").into()]);
    }
    let triggers = flow.triggers();
    for trigger in &triggers {
        strange(*trigger, true, &mut no);
    }
    let any = triggers.iter().any(|t| t.input("DO").is_some());
    if no.is_empty() {
        for trigger in triggers.iter().filter(|t| t.input("DO").is_some()) {
            match (Reader { book, names, flow, hooks: &hooks }).trigger(*trigger) {
                Ok(some) => flows.extend(some),
                Err(why) => no.push(why),
            }
        }
    }
    if !any && no.is_empty() {
        no.push(if triggers.is_empty() { tr("Nothing starts it") } else { tr("It does nothing yet") }.into());
    }
    let mut once: Vec<No> = Vec::new();
    no.into_iter().for_each(|n| if !once.contains(&n) { once.push(n) });
    if !once.is_empty() {
        return Err(once);
    }
    let switches = flow.switches().into_iter().filter_map(|n| book.switch(&n).map(|on| (n, on))).collect();
    Ok(Fits { flows, switches, hooks: hooks.into_inner() })
}

/// Every block under `block` that is not known here, by its name. `next`: those that follow it too.
fn strange(block: Block<'_>, trigger: bool, no: &mut Vec<No>) {
    let words = |v: Option<&serde_json::Value>| v.and_then(|v| v.as_object()).map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    match KNOWN.iter().find(|(kind, ..)| *kind == block.kind()) {
        None => no.push(name(block)),
        Some((_, fields, inputs)) => {
            let is = |have: &[String], known: &[&str]| have.iter().all(|h| known.contains(&h.as_str()));
            let off = block.0.get("enabled").is_some() || block.0.get("disabledReasons").is_some();
            if off {
                no.push(tr("A block that is turned off").into());
            } else if !is(&words(block.0.get("fields")), fields) || !is(&words(block.0.get("inputs")), inputs) || block.0.keys().any(|k| !BESIDE.contains(&k.as_str())) {
                no.push(tr("Blocks of a newer VRCNext").into());
            }
        }
    }
    for input in block.0.get("inputs").and_then(|i| i.as_object()).into_iter().flat_map(|o| o.values()) {
        if let Some(b) = input.get("block").and_then(Block::of) {
            strange(b, false, no);
        }
    }
    if let Some(next) = block.next().filter(|_| !trigger) {
        strange(next, false, no);
    }
}

/// What a block that never fits is called.
fn name(block: Block<'_>) -> No {
    match block.kind() {
        "af_trigger_every_second" => tr("Every second"),
        "af_trigger_interval_30s" => tr("Every 30 seconds"),
        "af_trigger_websocket_any" | "af_trigger_websocket_friend" => tr("On any event"),
        "af_cooldown_else" => tr("A cooldown with “else”"),
        "af_has_bio_text" | "af_own_bio_text" => tr("A bio that is exactly this"),
        "af_set_feature" => tr("Turn a part of VRCNext on or off"),
        "af_get_heart_rate_int" => tr("Heart rate"),
        "af_bundle_list" => tr("A message of several lines"),
        "af_friend_icon" | "af_get_joined_player_image" | "af_get_left_player_image" => tr("A picture in a notification"),
        kind if kind.contains("webhook") || kind.contains("instance_info") => tr("Send an instance to Discord"), // i18n: not shown (another program's words)
        kind if kind.starts_with("af_get_") || kind.starts_with("af_friend_") => tr("Details of an instance or a friend in a text"), // i18n: not shown (another program's words)
        _ => tr("Blocks of a newer VRCNext"),
    }
    .into()
}

/// Whom a block means.
enum Whom {
    /// Who starts the flow.
    They,
    Me,
    One(Person),
}

/// One thing that must hold.
#[derive(Clone, PartialEq)]
enum Holds {
    Is(Check),
    /// They are this person.
    From(Person),
}

/// Those that must each hold, of each group one.
type All = Vec<Vec<Holds>>;

struct Reader<'a> {
    book: &'a Book,
    names: Names<'a>,
    flow: &'a Theirs,
    hooks: &'a RefCell<Vec<(String, String)>>,
}

/// What a trigger does, before it is a flow.
#[derive(Default)]
struct Body {
    checks: All,
    rest: u32,
    steps: Vec<Step>,
    otherwise: Vec<Step>,
}

impl Reader<'_> {
    fn person(&self, id: &str) -> Person {
        Person::new(id, &(self.names)(id).unwrap_or_else(|| tr("someone").into()))
    }

    /// A world or an avatar; unnamed, it goes by the start of its id.
    fn thing(&self, id: &str) -> Person {
        Person::new(id, &(self.names)(id).unwrap_or_else(|| format!("{}…", id.chars().take(13).collect::<String>())))
    }

    fn trigger(&self, block: Block<'_>) -> Result<Vec<Flow>, No> {
        let everyone = || -> Result<Who, No> {
            let id = block.text("USER_ID").trim();
            match block.ticked("FILTER") && !id.is_empty() {
                false => Ok(Who::Everyone),
                true if is_user_id(id) => Ok(Who::People { people: vec![self.person(id)] }),
                true => Err(tr("A person who is not one of VRChat").into()),
            }
        };
        let comes = |comes: bool| -> Result<Start, No> { Ok(Start::Someone { who: everyone()?, comes }) };
        let starts = match &block.kind()[TRIGGER.len()..] {
            "interval_minutes" => vec![Start::Every { minutes: whole(block.number("MIN"), 1, 1440).ok_or_else(|| tr("Every so many minutes").to_string())? as u16 }],
            "world_change" => vec![Start::World],
            "user_joins" => vec![comes(true)?],
            "user_leaves" => vec![comes(false)?],
            "user_joins_or_leaves" => vec![comes(true)?, comes(false)?],
            "own_status_change" => vec![Start::MyStatus { to: None }],
            "manual" => vec![Start::Press],
            "time" => vec![Start::At { minute: minute(block, "").ok_or_else(|| tr("A time of day").to_string())?, days: Vec::new() }],
            "invite_received" => vec![Start::Invited { who: Who::Anyone }],
            "invite_request_received" => vec![Start::InviteRequest { who: Who::Anyone }],
            _ => {
                let id = block.text("FRIEND_ID");
                let who = if id.is_empty() { Who::Anyone } else { Who::People { people: vec![self.person(id)] } };
                vec![Start::Friend { who, when: When::InWorld, contains: None }]
            }
        };
        let several = starts.len() > 1;
        starts
            .into_iter()
            .map(|start| {
                let body = self.body(&start, block.input("DO"))?;
                if several && body.rest > 0 {
                    // Its two halves would each keep still on their own.
                    return Err(tr("A cooldown over joining and leaving").into());
                }
                self.made(start, body)
            })
            .collect()
    }

    /// The flow that starts by `start` and does `body`.
    fn made(&self, mut start: Start, body: Body) -> Result<Flow, No> {
        let mut only_if: Vec<Check> = Vec::new();
        let mut from: Option<Vec<Person>> = None;
        for group in body.checks {
            let people: Vec<Person> = group.iter().filter_map(|h| match h { Holds::From(p) => Some(p.clone()), _ => None }).collect();
            if !people.is_empty() {
                // Who starts it, said where it starts; what it does otherwise it would then do for nobody else.
                if people.len() != group.len() || from.is_some() || !body.otherwise.is_empty() {
                    return Err(tr("Who invites, among other checks").into());
                }
                from = Some(people);
                continue;
            }
            only_if.extend(either(group));
        }
        if let (Some(people), Some(who)) = (from, start.who_mut()) {
            *who = Who::People { people };
        }
        let mut flow = Flow { name: self.flow.name.trim().to_string(), only_if, otherwise: body.otherwise, rest: body.rest, ..Flow::new(start, body.steps) };
        flow.valid().map_err(str::to_string)?;
        flow.kind = flow.needs();
        Ok(flow)
    }

    /// What stands under a trigger: checks around everything, then a cooldown around everything, then steps.
    fn body(&self, start: &Start, first: Option<Block<'_>>) -> Result<Body, No> {
        let all: Vec<Block<'_>> = first.map(Block::chain).unwrap_or_default();
        let [only] = all.as_slice() else {
            return Ok(Body { steps: self.steps(start, &all)?, ..Default::default() });
        };
        let other = only.input("ELSE").filter(|_| only.kind() == "af_if_else");
        match (only.kind(), other) {
            ("af_if_else", Some(other)) => Ok(Body {
                checks: self.holds(start, only.input("IF0"), false)?,
                steps: self.steps(start, &only.input("DO0").map(Block::chain).unwrap_or_default())?,
                otherwise: self.steps(start, &other.chain())?,
                rest: 0,
            }),
            ("af_if" | "af_if_else", _) => {
                let mut checks = self.holds(start, only.input("IF0"), false)?;
                let inner = self.body(start, only.input("DO0"))?;
                if !inner.otherwise.is_empty() {
                    // Its "else" is not for when this one does not hold: it stays a block of its own.
                    let steps = self.steps(start, &only.input("DO0").map(Block::chain).unwrap_or_default())?;
                    return Ok(Body { checks, steps, ..Default::default() });
                }
                checks.extend(inner.checks);
                Ok(Body { checks, ..inner })
            }
            ("af_cooldown", _) => {
                let rest = self.seconds(*only, REST_MOST)?;
                Ok(Body { rest, steps: self.steps(start, &only.input("DO").map(Block::chain).unwrap_or_default())?, ..Default::default() })
            }
            _ => Ok(Body { steps: self.steps(start, &all)?, ..Default::default() }),
        }
    }

    /// The whole seconds a wait or a cooldown lasts; both end after an hour there.
    fn seconds(&self, block: Block<'_>, most: u32) -> Result<u32, No> {
        let n = block.input("SECS").filter(|b| b.kind() == "af_number").and_then(|b| b.number("VALUE")).map(|n| n.min(3_600.0));
        whole(n, 1, i64::from(most)).map(|n| n as u32).ok_or_else(|| tr("A time that is not in whole seconds").into())
    }

    fn steps(&self, start: &Start, all: &[Block<'_>]) -> Result<Vec<Step>, No> {
        let mut out = Vec::new();
        // What follows a wait in the same row does not wait there: it is done first.
        let mut after: Option<(Step, Vec<Step>)> = None;
        for (i, block) in all.iter().enumerate() {
            if matches!(block.kind(), "af_wait_for" | "af_wait_until") {
                let Some(first) = block.input("DO") else { continue };
                if after.is_some() {
                    return Err(tr("Two waits at once").into());
                }
                let wait = if block.kind() == "af_wait_for" { Step::Wait { seconds: self.seconds(*block, WAIT_MOST)? } } else { self.until(start, *block)? };
                after = Some((wait, self.steps(start, &first.chain())?));
                continue;
            }
            let step = self.step(start, *block)?;
            if matches!(step, Step::If { .. }) && i + 1 < all.len() && walk::all(std::slice::from_ref(&step)).iter().any(|s| s.waits()) {
                return Err(tr("An “if” that waits, with more after it").into());
            }
            out.push(step);
            if block.kind() == "af_set_status" && !block.text("TEXT").is_empty() {
                out.push(Step::StatusText { text: block.text("TEXT").to_string() });
            }
        }
        if let Some((wait, then)) = after {
            out.push(wait);
            out.extend(then);
        }
        Ok(out)
    }

    /// Waited until something holds, for half an hour as there.
    fn until(&self, start: &Start, block: Block<'_>) -> Result<Step, No> {
        let other = || tr("“Wait until” with several checks").to_string();
        let not = match block.input("STATE") {
            None => false,
            Some(is) if is.kind() == "af_bool" => is.text("BOOL") != "TRUE",
            _ => return Err(other()),
        };
        let mut all = self.holds(start, block.input("COND"), not)?;
        match (all.pop(), all.is_empty()) {
            (Some(group), true) => match group.into_iter().filter_map(|h| match h { Holds::Is(c) => Some(c), Holds::From(_) => None }).fold(Vec::new(), joined).as_slice() {
                [one] => Ok(Step::Until { check: Box::new(one.clone()), minutes: also::UNTIL }),
                _ => Err(other()),
            },
            _ => Err(other()),
        }
    }

    /// A text posted to a channel of Discord.
    fn post(&self, block: Block<'_>, text: String) -> Result<Step, No> {
        let (id, address) = also::webhook(block.text("WEBHOOK")).ok_or_else(|| tr("An address that is not one of Discord").to_string())?;
        let mut hooks = self.hooks.borrow_mut();
        if !hooks.iter().any(|(i, _)| *i == id) {
            hooks.push((id.clone(), address));
        }
        Ok(Step::Discord { hook: Hook { name: also::hook_name(&id), id }, text: text.trim().to_string(), card: false })
    }

    fn step(&self, start: &Start, block: Block<'_>) -> Result<Step, No> {
        Ok(match block.kind() {
            "af_if" | "af_if_else" => {
                let all = self.holds(start, block.input("IF0"), false)?;
                if all.iter().flatten().any(|h| matches!(h, Holds::From(_))) {
                    return Err(tr("Who invites, among other checks").into());
                }
                let list = |what: &str| self.steps(start, &block.input(what).map(Block::chain).unwrap_or_default());
                Step::If { only_if: all.into_iter().flat_map(either).collect(), steps: list("DO0")?, otherwise: list("ELSE")? }
            }
            "af_cooldown" => return Err(tr("A cooldown among other steps").into()),
            "af_set_status" => Step::Status { status: status(if block.text("STATUS").is_empty() { "active" } else { block.text("STATUS") })? }, // i18n: not shown (VRChat's own word)
            "af_invite_friend" => match self.whom(start, block)? {
                Whom::They if start.can_invite() => Step::Invite,
                Whom::One(p) => Step::Bring { people: vec![p] },
                _ => return Err(tr("Invite someone who did not start it").into()),
            },
            "af_request_invite" => match self.whom(start, block)? {
                Whom::They => Step::AskInvite { to: None, text: String::new() },
                Whom::One(p) => Step::AskInvite { to: Some(p), text: String::new() },
                Whom::Me => return Err(tr("Ask myself for an invite").into()),
            },
            "af_answer_invite" | "af_answer_invite_request" => Step::Answer { text: block.text("TEXT").to_string() },
            "af_set_bio_text" => Step::Bio { text: block.text("TEXT").to_string() },
            "af_set_home_world" => Step::Home { world: None },
            "af_close_vrchat" => Step::Close,
            "af_send_webhook" => self.post(block, literal(block.text("TEXT"))?)?,
            "af_send_webhook_value" => self.post(block, self.words(start, block.input("VALUE"))?)?,
            "af_send_advanced_webhook" => {
                let (lead, value) = (literal(block.text("TEXT"))?, self.words(start, block.input("VALUE"))?);
                self.post(block, if lead.is_empty() { value } else { format!("{lead} {value}") })?
            }
            "af_send_notification" => self.tell(literal(block.text("TEXT"))?)?,
            "af_send_notification_value" => self.tell(self.words(start, block.input("VALUE"))?)?,
            "af_send_advanced_notification" => {
                let (lead, value) = (literal(block.text("TEXT"))?, self.words(start, block.input("VALUE"))?);
                self.tell(if lead.is_empty() { value } else { format!("{lead} {value}") })?
            }
            "af_switch_own_avatar" | "af_switch_favorite_avatar" | "af_switch_avatar_id" => Step::Avatar { avatar: self.thing(block.text("AVATAR_ID").trim()) },
            "af_set_condition" => Step::Switch { name: self.switch(block)?, turn: if block.text("VALUE") == "TRUE" { Turn::On } else { Turn::Off } },
            "af_osc_set_bool" | "af_osc_set_float" | "af_osc_set_int" => self.parameter(block)?,
            _ => return Err(name(block)),
        })
    }

    /// Told as VRCNext tells it: the text, or the flow's name alone when there is none.
    fn tell(&self, text: String) -> Result<Step, No> {
        let text = Some(text.trim()).filter(|t| !t.is_empty()).map_or_else(|| literal(self.flow.name.trim()), |t| Ok(t.to_string()))?;
        if text.is_empty() {
            return Err(tr("A notification that says nothing").into());
        }
        if text.chars().count() > TEXT_MOST {
            return Err(tr("A text of more than 120 characters").into());
        }
        Ok(Step::Tell { text })
    }

    /// A value in a text, its changing parts as our blanks.
    fn words(&self, start: &Start, block: Option<Block<'_>>) -> Result<String, No> {
        let Some(block) = block else { return Ok(String::new()) };
        let they = start.who().is_some();
        // Our own {world} is another place where a friend or an invite starts the flow.
        let mine = !matches!(start, Start::Friend { .. } | Start::Invited { .. });
        Ok(match block.kind() {
            "af_text" => literal(block.text("TEXT"))?,
            "af_number" => crate::flows::number(thousandths(block.number("VALUE")).ok_or_else(|| tr("A number").to_string())?),
            "af_join_text" => {
                let (a, b) = (self.words(start, block.input("A"))?, self.words(start, block.input("B"))?);
                match (a.is_empty(), b.is_empty()) {
                    (true, _) => b,
                    (_, true) => a,
                    _ if a.ends_with(char::is_whitespace) => a + &b,
                    _ => format!("{a} {b}"),
                }
            }
            "af_get_time" => "{time}".into(),
            "af_get_user_count" => "{people}".into(),
            "af_get_world_name" if mine => "{world}".into(),
            "af_friend_world" if matches!(start, Start::Friend { .. }) && block.text("FRIEND_ID").is_empty() => "{world}".into(),
            "af_get_joined_player_name" | "af_triggering_user" if they => "{friend}".into(),
            "af_get_avatar_name" => "{avatar}".into(),
            "af_get_instance_type_label" => "{instance}".into(),
            "af_friend_status" if they && block.text("FRIEND_ID").is_empty() => "{status}".into(),
            "af_friend_status_text" if they && block.text("FRIEND_ID").is_empty() => "{text}".into(),
            "af_get_left_player_name" => if matches!(start, Start::Someone { comes: false, .. }) { "{friend}".into() } else { String::new() },
            _ => return Err(tr("Details of an instance or a friend in a text").into()),
        })
    }

    fn parameter(&self, block: Block<'_>) -> Result<Step, No> {
        let said = block.text("PARAM").trim();
        let name = said.strip_prefix(PARAMETERS).unwrap_or(said);
        if name.starts_with('/') {
            return Err(tr("An OSC address that is not of your avatar").into());
        }
        let other = || tr("A parameter set to something that changes").to_string();
        let value = block.input("VALUE").ok_or_else(other)?;
        let number = |least: f64, most: f64| value.number("VALUE").filter(|_| value.kind() == "af_number").map(|n| n.clamp(least, most));
        let (to, turn) = match block.kind() {
            "af_osc_set_bool" if value.kind() == "af_bool" => (Some(if value.text("BOOL") == "TRUE" { ONE } else { 0 }), true),
            "af_osc_set_float" => (thousandths(number(-1.0, 1.0)), false),
            "af_osc_set_int" => (thousandths(number(0.0, 255.0).map(f64::trunc)), false),
            _ => (None, false),
        };
        if name.is_empty() || name.chars().count() > NAME_MOST {
            return Err(tr("A parameter without a name").into());
        }
        Ok(Step::Parameter { name: name.to_string(), to: to.ok_or_else(other)?, turn })
    }

    /// The named switch of a block, one VRCNext has: it passes over any other.
    fn switch(&self, block: Block<'_>) -> Result<String, No> {
        let name = block.text("NAME");
        let there = self.book.switch(name).is_some() && name.trim() == name && !name.is_empty();
        there.then(|| name.to_string()).ok_or_else(|| tr("A named switch that is gone").into())
    }

    fn whom(&self, start: &Start, block: Block<'_>) -> Result<Whom, No> {
        let one = |id: &str| if is_user_id(id.trim()) { Ok(Whom::One(self.person(id.trim()))) } else { Err(tr("A person who is not one of VRChat").to_string()) };
        match block.input("USER").map(|b| (b.kind(), b)) {
            Some(("af_triggering_user", _)) if start.who().is_some() => Ok(Whom::They),
            Some(("af_own_user", _)) => Ok(Whom::Me),
            Some(("af_friend_obj", b)) => one(b.text("FRIEND_ID")),
            Some(("af_user_obj", b)) => one(b.text("USER_ID")),
            _ => Err(tr("Who started it, where nobody does").into()),
        }
    }

    /// What `block` asks, as what must hold; `not`: it must not.
    fn holds(&self, start: &Start, block: Option<Block<'_>>, not: bool) -> Result<All, No> {
        let Some(block) = block else { return Err(tr("An “if” that asks nothing").into()) };
        let one = |c: Check| Ok(vec![vec![Holds::Is(c)]]);
        let more = |m: More| Ok(vec![vec![Holds::Is(Check::More(m))]]);
        let there = |c: Condition| Ok(vec![vec![Holds::Is(Check::There(c))]]);
        let cannot = |what: &str| Err(tr!("Not: {check}", check = what));
        let others = |s: Status| STATUSES.iter().map(|(o, _)| *o).filter(|o| (*o == s) != not).collect::<Vec<_>>();
        match block.kind() {
            kind @ ("af_and" | "af_or") => {
                let (mut a, b) = (self.holds(start, block.input("A"), not)?, self.holds(start, block.input("B"), not)?);
                if (kind == "af_and") != not {
                    a.extend(b);
                    return Ok(a);
                }
                match (a.len(), b.len()) {
                    (1, 1) => {
                        a[0].extend(b.into_iter().flatten());
                        Ok(a)
                    }
                    // One side always holds.
                    (0, _) | (_, 0) => Ok(Vec::new()),
                    _ => Err(tr("“And” inside “or”").into()),
                }
            }
            "af_compare" => self.compared(start, block, not),
            "af_get_condition" => more(More::Switch { name: self.switch(block)?, on: !not }),
            "af_is_time" => {
                let at = minute(block, "").ok_or_else(|| tr("A time of day").to_string())?;
                one(Check::Clock(between(at, at, not)))
            }
            "af_between_time" => {
                let (from, to) = minute(block, "1").zip(minute(block, "2")).ok_or_else(|| tr("A time of day").to_string())?;
                // Its last minute is in it there; one round the clock always holds.
                if (to + 1) % 1440 == from {
                    return if not { cannot(tr("a time of day")) } else { Ok(Vec::new()) };
                }
                one(Check::Clock(between(from, to, not)))
            }
            "af_on_days" => {
                let ticked: Vec<u8> = (0..7).filter(|d| block.ticked(DAYS[usize::from(*d)])).collect();
                let days: Vec<u8> = (0..7).filter(|d| ticked.contains(d) != not).collect();
                match (ticked.len(), not) {
                    (0 | 7, false) => Ok(Vec::new()),
                    (0 | 7, true) => cannot(tr("every day")),
                    _ => one(Check::Clock(Clock::Days { days })),
                }
            }
            "af_is_date" => {
                let part = |field: &str, least: i64, most: i64| whole(block.number(field), least, most).ok_or_else(|| tr("A day of the year").to_string());
                let date = Clock::Date { month: part("MM", 1, 12)? as u8, day: part("DD", 1, 31)? as u8, year: Some(part("YYYY", 2000, 2100)? as u16) };
                if not { cannot(tr("A day of the year")) } else { one(Check::Clock(date)) }
            }
            "af_own_status_text" if !not => more(More::MyText { contains: block.text("TEXT").to_string(), whole: true }),
            "af_has_status_text" if !not => match self.whom(start, block)? {
                Whom::They => more(More::TheirText { contains: block.text("TEXT").to_string(), whole: true }),
                Whom::Me => more(More::MyText { contains: block.text("TEXT").to_string(), whole: true }),
                Whom::One(_) => Err(tr("A check of someone who did not start it").into()),
            },
            "af_own_status_text" | "af_has_status_text" => cannot(tr("a status text")),
            "af_is_game_running" if !not => one(Check::Clock(Clock::Playing)),
            "af_is_game_running" => cannot(tr("VRChat is running")),
            "af_is_friend" => match self.whom(start, block)? {
                Whom::They => more(More::Friend { not }),
                _ => Err(tr("A check of someone who did not start it").into()),
            },
            "af_is_favorite_friend" => match (self.whom(start, block)?, block.text("FAV_GROUP")) {
                (Whom::They, group) if !group.is_empty() && !group.starts_with("local") => {
                    // A favourite group that is VRCNext's own is not one of VRChat's.
                    let name = (self.names)(group).ok_or_else(|| tr("A favourite group VRChat does not have").to_string())?;
                    more(More::Favourite { group: Some(Person::new(group, &name)), not })
                }
                (Whom::They, _) => Err(tr("A favourite group VRChat does not have").into()),
                _ => Err(tr("A check of someone who did not start it").into()),
            },
            kind @ ("af_invite_from_friend" | "af_invite_request_from_friend") => {
                let asked = matches!((kind, start), ("af_invite_from_friend", Start::Invited { .. }) | ("af_invite_request_from_friend", Start::InviteRequest { .. }));
                let id = block.text("FRIEND_ID");
                if !asked || not || !is_user_id(id) {
                    return Err(tr("Who invites, among other checks").into());
                }
                Ok(vec![vec![Holds::From(self.person(id))]])
            }
            "af_own_status" => there(Condition::MyStatus { any_of: others(status(block.text("STATUS"))?) }),
            "af_has_status" => match self.whom(start, block)? {
                Whom::They => more(More::Theirs { any_of: others(status(block.text("STATUS"))?) }),
                Whom::Me => there(Condition::MyStatus { any_of: others(status(block.text("STATUS"))?) }),
                Whom::One(_) => Err(tr("A check of someone who did not start it").into()),
            },
            "af_in_same_instance" => match self.whom(start, block)? {
                Whom::They => more(More::WithMe { not }),
                Whom::One(p) if not => there(Condition::Absent { people: vec![p] }),
                Whom::One(p) => there(Condition::Present { people: vec![p] }),
                Whom::Me => Err(tr("A check of myself").into()),
            },
            "af_is_my_avatar" => more(More::Avatar { avatars: vec![self.thing(block.text("AVATAR_ID").trim())], not }),
            _ => Err(name(block)),
        }
    }

    /// "This is, is more or is less than that".
    fn compared(&self, start: &Start, block: Block<'_>, not: bool) -> Result<All, No> {
        let no = || tr("A comparison N4N0 does not know").to_string();
        let (Some(a), Some(b)) = (block.input("A"), block.input("B")) else { return Err(no()) };
        let op = block.text("OP");
        let more = |m: More| Ok(vec![vec![Holds::Is(Check::More(m))]]);
        for (this, that) in [(a, b), (b, a)] {
            match (this.kind(), that.kind()) {
                // A yes or no that is to be yes, or no.
                (_, "af_bool") if op == "EQ" && this.kind() != "af_bool" => return self.holds(start, Some(this), not == (that.text("BOOL") == "TRUE")),
                ("af_get_current_world", "af_world_obj") if op == "EQ" => {
                    if !matches!(self.whom(start, this)?, Whom::Me) {
                        return Err(tr("A check of someone who did not start it").into());
                    }
                    return more(More::World { worlds: vec![self.thing(that.text("WORLD_ID"))], not });
                }
                ("af_get_my_avatar", "af_avatar_obj") if op == "EQ" => return more(More::Avatar { avatars: vec![self.thing(that.text("AVATAR_ID").trim())], not }),
                ("af_get_instance_type", "af_instance_type_obj") if op == "EQ" => {
                    let is = KINDS.iter().position(|k| *k == that.text("INSTANCE_TYPE")).ok_or_else(no)?;
                    let any_of: Vec<InstanceAccess> = ACCESS.iter().enumerate().filter(|(i, _)| (*i == is) != not).map(|(_, a)| *a).collect();
                    return more(More::Access { any_of });
                }
                ("af_get_user_count", "af_number") => {
                    let n = whole(that.number("VALUE"), 0, 80).ok_or_else(no)?;
                    // The number first turns the sign round.
                    let op = match op {
                        "GT" if this.0 == b.0 => "LT",
                        "LT" if this.0 == b.0 => "GT",
                        op => op,
                    };
                    let at_least = |n: i64| u32::try_from(n - 1).map(|players| Check::There(Condition::MoreThan { players })).map_err(|_| no());
                    let at_most = |n: i64| u32::try_from(n + 1).map(|players| Check::There(Condition::FewerThan { players })).map_err(|_| no());
                    let all = match (op, not) {
                        ("GT", false) => vec![at_least(n + 1)?],
                        ("LT", false) => vec![at_most(n - 1)?],
                        ("GT", true) => vec![at_most(n)?],
                        ("LT", true) => vec![at_least(n)?],
                        ("EQ", false) => vec![at_least(n)?, at_most(n)?],
                        _ => return Err(no()),
                    };
                    return Ok(all.into_iter().map(|c| vec![Holds::Is(c)]).collect());
                }
                _ => {}
            }
        }
        Err(no())
    }
}

/// `more` joined to the checks of a group: of the same kind, they are one with a choice.
/// The checks of `group`, one of which is enough, as a flow holds them.
fn either(group: Vec<Holds>) -> Vec<Check> {
    let all = group.into_iter().filter_map(|h| match h { Holds::Is(c) => Some(c), Holds::From(_) => None }).fold(Vec::new(), joined);
    all.into_iter().enumerate().map(|(i, c)| c.joined(i > 0)).collect()
}

fn joined(mut group: Vec<Check>, more: Check) -> Vec<Check> {
    for c in &mut group {
        match (c, &more) {
            (Check::There(Condition::MyStatus { any_of }), Check::There(Condition::MyStatus { any_of: more })) => add(any_of, more),
            (Check::More(More::Theirs { any_of }), Check::More(More::Theirs { any_of: more })) => add(any_of, more),
            (Check::More(More::Access { any_of }), Check::More(More::Access { any_of: more })) => add(any_of, more),
            (Check::More(More::World { worlds, not: false }), Check::More(More::World { worlds: more, not: false })) => add(worlds, more),
            (Check::More(More::Avatar { avatars, not: false }), Check::More(More::Avatar { avatars: more, not: false })) => add(avatars, more),
            _ => continue,
        }
        return group;
    }
    group.push(more);
    group
}

fn add<T: Clone + PartialEq>(all: &mut Vec<T>, more: &[T]) {
    for m in more {
        if !all.contains(m) {
            all.push(m.clone());
        }
    }
}

/// From one minute to the end of another, or the rest of the day.
fn between(from: u16, to: u16, not: bool) -> Clock {
    let after = (to + 1) % 1440;
    if not { Clock::Between { from: after, to: from } } else { Clock::Between { from, to: after } }
}

fn status(word: &str) -> Result<Status, No> {
    STATUSES.iter().find(|(_, w)| *w == word).map(|(s, _)| *s).ok_or_else(|| tr_ctx("flow", "A status VRChat does not have").into())
}

/// The minute of the day in a block's fields that end in `which`.
fn minute(block: Block<'_>, which: &str) -> Option<u16> {
    let hour = whole(block.number(&format!("HH{which}")), 0, 23)?;
    let hour = match block.text(&format!("AMPM{which}")) {
        "PM" if hour < 12 => hour + 12,
        "AM" if hour == 12 => 0,
        _ => hour,
    };
    Some((hour * 60 + whole(block.number(&format!("MM{which}")), 0, 59)?) as u16)
}

fn whole(n: Option<f64>, least: i64, most: i64) -> Option<i64> {
    n.filter(|n| n.fract() == 0.0 && (least as f64..=most as f64).contains(n)).map(|n| n as i64)
}

fn thousandths(n: Option<f64>) -> Option<i64> {
    n.filter(|n| n.abs() < 1e9).map(|n| (n * ONE as f64).round() as i64)
}

/// A text of the person's: one that has our own blanks in it would be filled in here.
fn literal(text: &str) -> Result<String, No> {
    if also::BLANKS.iter().any(|b| text.contains(b)) {
        return Err(tr("A text with a blank in braces").into());
    }
    Ok(text.to_string())
}

