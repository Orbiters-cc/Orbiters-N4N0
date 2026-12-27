//! Automations (batch 1215, owner: "Have a new tab "Automation" that will centralize / list all the pending and automation
//! actions / logic set by the user or the assistant … The user will also be able to set new automations himself").
//!
//! A rule is one entry of three parts: what starts it ([`Trigger`]), what must hold then ([`Condition`], all of them), and
//! what it does ([`Act`]). A new kind of automation is one more variant of these, judged here and drawn by the same tab;
//! nothing here talks to VRChat or to the disk. The tray service runs the rules (the window may be closed), keeps them in
//! the account's history store (`orbiters_core::automation_store`) and writes what each did.
//!
//! The first kind, "Auto-Accept requests" (owner: "be able to right click on a friend a chose to auto accept his invite
//! request … forever / for a certain amount of time; when I have a certain status; when more than x / less than x players
//! are present in the instance; when a given list of players are present / absent in the instance I'm in"): a friend's
//! invite request answered with an invite into the instance the account is in. A rule never acts on what it cannot check:
//! an instance whose people are not known, a status not known, a game played on another account, all say why and invite
//! nobody ([`Verdict::Unknown`]).
//!
//! Friend alerts ("Notify me when a friend comes online or has a certain status") are N4N0's watches
//! ([`crate::watches`]): the tab lists and edits that same list, kept where it always was.

use crate::senses::Feel;
use orbiters_core::launcher::{InstanceAccess, Status};
use orbiters_core::vrchat_log::WorldState;
use orbiters_i18n::{tr, tr_ctx};
use serde::{Deserialize, Serialize};

/// Who made an automation: the person (the tab, a friend's menu) or N4N0's assistant (asked in a conversation).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetBy {
    #[default]
    Me,
    Assistant,
}

impl SetBy {
    pub fn says(self) -> &'static str {
        match self {
            SetBy::Me => tr("Set by you"),
            SetBy::Assistant => tr("Set by the assistant"),
        }
    }
}

/// A VRChat player named in a rule: their id (`usr_…`), and their name when the rule was made (shown when the list does not
/// know them any more).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
}

impl Person {
    pub fn new(id: &str, name: &str) -> Self {
        Person { id: id.into(), name: name.into() }
    }
}

/// The most people a rule's list holds, the most rules an account keeps.
pub const PEOPLE_MOST: usize = 40;
pub const RULES_MOST: usize = 100;
/// The most players VRChat lets into an instance: a count past it says nothing.
pub const PLAYERS_MOST: u32 = 80;
/// How long after it arrived an invite request is still answered (seconds): one older is history, never answered later
/// (an app started in the evening does not invite someone who asked in the morning).
pub const FRESH_S: i64 = 10 * 60;
/// How long a request whose conditions cannot be checked yet waits to be checked again (the game's log catching up after a
/// join) before it is written down as not answered.
pub const WAIT_UNKNOWN_S: i64 = 90;

/// What starts a rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Trigger {
    /// An invite request from one of these people.
    InviteRequest { from: Vec<Person> },
}

/// What a rule does when it holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// The sender invited into the instance the account is in now (the app's own Invite, as the Social page sends it).
    #[default]
    InviteToMyInstance,
}

/// What must hold for a rule to act; a rule's conditions all hold, or it does nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "if", rename_all = "snake_case")]
pub enum Condition {
    /// The account's own status is one of these.
    MyStatus { any_of: Vec<Status> },
    /// More than `players` people in the instance, the account included (VRChat's own count).
    MoreThan { players: u32 },
    /// Fewer than `players` people in the instance, the account included.
    FewerThan { players: u32 },
    /// Every one of them is in the instance.
    Present { people: Vec<Person> },
    /// None of them is in the instance.
    Absent { people: Vec<Person> },
}

/// One automation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub id: u64,
    /// The VRChat account it belongs to (`usr_…`): it acts only for that account.
    pub account: String,
    pub trigger: Trigger,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub act: Act,
    /// Unix seconds it acts until; none: until removed.
    #[serde(default)]
    pub until: Option<i64>,
    #[serde(default)]
    pub by: SetBy,
    /// Unix seconds.
    pub made_at: i64,
    /// Paused: kept, acting on nothing, until resumed.
    #[serde(default)]
    pub paused: bool,
    /// When it last acted (Unix seconds), and how many times.
    #[serde(default)]
    pub last_acted: Option<i64>,
    #[serde(default)]
    pub acted: u32,
}

impl Rule {
    /// Whether its time is over at `now`.
    pub fn ended(&self, now: i64) -> bool {
        self.until.is_some_and(|until| until <= now)
    }

    /// Whether it acts at `now`: not paused, not over.
    pub fn live(&self, now: i64) -> bool {
        !self.paused && !self.ended(now)
    }

    /// Whether a request from `from` starts it.
    pub fn starts_on_request_from(&self, from: &str) -> bool {
        match &self.trigger {
            Trigger::InviteRequest { from: people } => !from.is_empty() && people.iter().any(|p| p.id == from),
        }
    }

    /// The people its trigger names.
    pub fn people(&self) -> &[Person] {
        match &self.trigger {
            Trigger::InviteRequest { from } => from,
        }
    }

    /// What it does, in a line ("Accept invite requests from Kira").
    pub fn title(&self) -> String {
        match &self.trigger {
            Trigger::InviteRequest { from } => tr!("Accept invite requests from {names}", names = names(from)),
        }
    }

    /// What it does when it acts.
    pub fn act_says(&self) -> &'static str {
        match self.act {
            Act::InviteToMyInstance => tr("Invites them into your instance"),
        }
    }

    /// Whether it can be kept: someone to answer, numbers VRChat can reach, at most [`PEOPLE_MOST`] in a list, and conditions
    /// that can all hold together.
    pub fn valid(&self) -> Result<(), &'static str> {
        let people_ok = |p: &[Person]| p.len() <= PEOPLE_MOST && p.iter().all(|p| is_user_id(&p.id));
        if self.people().is_empty() || !people_ok(self.people()) {
            return Err(tr("Choose who it answers"));
        }
        let (mut more, mut fewer) = (None, None);
        for c in &self.conditions {
            match c {
                Condition::MyStatus { any_of } if any_of.is_empty() => return Err(tr("Choose at least one status")),
                Condition::MoreThan { players } if *players >= PLAYERS_MOST => return Err(tr("An instance holds 80 players at most")),
                Condition::FewerThan { players } if *players == 0 || *players > PLAYERS_MOST + 1 => return Err(tr("An instance holds 80 players at most")),
                Condition::Present { people } | Condition::Absent { people } if people.is_empty() || !people_ok(people) => return Err(tr("Choose who must be there or away")),
                Condition::MoreThan { players } => more = Some(*players),
                Condition::FewerThan { players } => fewer = Some(*players),
                _ => {}
            }
        }
        if let (Some(more), Some(fewer)) = (more, fewer) {
            if fewer <= more + 1 {
                return Err(tr("No number of players is both more and fewer than that"));
            }
        }
        let (present, absent) = (self.present_ids(), self.absent_ids());
        if present.iter().any(|p| absent.contains(p)) {
            return Err(tr("Someone cannot be both there and away"));
        }
        if self.until.is_some_and(|u| u <= self.made_at) {
            return Err(tr("Its end is already past"));
        }
        Ok(())
    }

    fn present_ids(&self) -> Vec<&str> {
        self.conditions.iter().flat_map(|c| match c {
            Condition::Present { people } => people.iter().map(|p| p.id.as_str()).collect(),
            _ => Vec::new(),
        }).collect()
    }

    fn absent_ids(&self) -> Vec<&str> {
        self.conditions.iter().flat_map(|c| match c {
            Condition::Absent { people } => people.iter().map(|p| p.id.as_str()).collect(),
            _ => Vec::new(),
        }).collect()
    }
}

/// A VRChat user id as VRChat writes them (`usr_` and a UUID), or an older account's short id (`usr_` and letters): never
/// a name, never empty.
pub fn is_user_id(id: &str) -> bool {
    id.strip_prefix("usr_").is_some_and(|rest| !rest.is_empty() && rest.len() <= 64 && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// People's names, in a line.
pub fn names(people: &[Person]) -> String {
    people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
}

/// A VRChat status's name, as VRChat says it.
pub fn status_name(status: Status) -> &'static str {
    match status {
        Status::JoinMe => tr_ctx("vrchat status", "Join me"),
        Status::Active => tr_ctx("vrchat status", "Online"),
        Status::AskMe => tr_ctx("vrchat status", "Ask me"),
        Status::Busy => tr_ctx("vrchat status", "Busy"),
        Status::Offline => tr_ctx("vrchat status", "Offline"),
    }
}

/// The statuses a rule may wait for, in VRChat's order.
pub const STATUSES: [Status; 4] = [Status::JoinMe, Status::Active, Status::AskMe, Status::Busy];

impl Condition {
    /// Its line in the person's language.
    pub fn says(&self) -> String {
        match self {
            Condition::MyStatus { any_of } => {
                let list: Vec<&str> = any_of.iter().map(|s| status_name(*s)).collect();
                tr!("When your status is {statuses}", statuses = list.join(", "))
            }
            Condition::MoreThan { players } => tr!("More than {n} players in your instance", n = players),
            Condition::FewerThan { players } => tr!("Fewer than {n} players in your instance", n = players),
            Condition::Present { people } => tr!("When {names} are in your instance", names = names(people)),
            Condition::Absent { people } => tr!("When {names} are not in your instance", names = names(people)),
        }
    }
}

/// The instance the account is in, as far as it is known: everyone in it, the account included (an id may be empty when
/// the game's log gave none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub people: Vec<Person>,
}

impl Room {
    fn has(&self, person: &Person) -> bool {
        self.people.iter().any(|p| if p.id.is_empty() { !person.name.is_empty() && p.name == person.name } else { p.id == person.id })
    }
}

/// What is known when a request is judged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Here {
    /// Unix seconds.
    pub now: i64,
    /// The account's own status, when known.
    pub my_status: Option<Status>,
    /// The instance the account is in, or why it is not known.
    pub room: Result<Room, Why>,
}

/// Why a rule did not act.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Why {
    Paused,
    Ended,
    /// The request was not from anyone it names.
    NotFrom,
    /// The account's status was another.
    Status { is: Status },
    TooFew { have: u32, more_than: u32 },
    TooMany { have: u32, fewer_than: u32 },
    /// Someone who must be there was not.
    Missing { names: String },
    /// Someone who must be away was there.
    There { names: String },
    /// The account's status was not known.
    StatusUnknown,
    /// The account was in no instance one can be invited to.
    NoRoom,
    /// Who is in the instance was not known (the game's log was not followed since the join).
    PeopleUnknown,
    /// The game runs on another account than the one the rule is for.
    OtherAccount,
    /// The request was older than [`FRESH_S`] when it was seen.
    Late,
    /// VRChat did not take the invite: its own words, in the person's language.
    Failed { text: String },
    /// A flow's own (crate::flows), never a rule's: outside the hours or days it runs in, or VRChat not running.
    Hours,
    Day,
    NotPlaying,
    /// Its checks of who started it: a friend, a favourite, in the instance, or not.
    Friend,
    NotFriend,
    Favourite,
    NotFavourite,
    TheirStatus { is: Status },
    TheirText,
    WithMe,
    NotWithMe,
    /// The person was elsewhere, or wore something else.
    World { name: String },
    Avatar { name: String },
    Access { is: InstanceAccess },
    NoWorld,
    NoAvatar,
    /// A switch of the person's own was on, or off.
    Switch { name: String, on: bool },
    /// The friends list was not known.
    FriendsUnknown,
    /// The person's own status text did not say it.
    MyText,
    /// What was last heard at an OSC address was this, or nothing was yet.
    Osc { address: String, is: String },
    OscUnknown { address: String },
    /// What it feels was not so (`not`: was so), or was not known.
    Feels { feel: Feel, not: bool },
    FeelsUnknown { feel: Feel },
    /// It needs a VRChat account and none is signed in here: said of a try, and written nowhere (an older version would not read it).
    SignedOut,
}

impl Why {
    pub fn says(&self) -> String {
        match self {
            Why::Paused => tr("It was paused").into(),
            Why::Ended => tr("Its time was over").into(),
            Why::NotFrom => tr("It does not answer them").into(),
            Why::Status { is } => tr!("Your status was {status}", status = status_name(*is)),
            Why::TooFew { have, more_than } => tr!("{have} players in your instance, not more than {n}", have = have, n = more_than),
            Why::TooMany { have, fewer_than } => tr!("{have} players in your instance, not fewer than {n}", have = have, n = fewer_than),
            Why::Missing { names } => tr!("{names} not in your instance", names = names),
            Why::There { names } => tr!("{names} in your instance", names = names),
            Why::StatusUnknown => tr("Your status was not known").into(),
            Why::NoRoom => tr("You were in no instance to invite to").into(),
            Why::PeopleUnknown => tr("Who is in your instance was not known yet").into(),
            Why::OtherAccount => tr("VRChat ran on another account than this rule's").into(),
            Why::Late => tr("The request was too old to answer").into(),
            Why::SignedOut => tr("You are not signed in to VRChat").into(),
            Why::Failed { text } => text.clone(),
            Why::Hours => tr("It was outside the hours it runs in").into(),
            Why::Day => tr("It does not run on this day").into(),
            Why::NotPlaying => tr("VRChat was not running").into(),
            Why::Friend => tr("They are your friend").into(),
            Why::NotFriend => tr("They are not your friend").into(),
            Why::Favourite => tr("They are in your favourites").into(),
            Why::NotFavourite => tr("They are not in your favourites").into(),
            Why::TheirStatus { is } => tr!("Their status was {status}", status = status_name(*is)),
            Why::TheirText => tr("Their status text did not say it").into(),
            Why::MyText => tr("Your status text did not say it").into(),
            Why::Osc { address, is } => tr!("{address} was {value}", address = address, value = is),
            Why::OscUnknown { address } => tr!("Nothing came at {address} yet", address = address),
            Why::Feels { feel, not } => crate::flows::feels::was_not(feel, *not),
            Why::FeelsUnknown { feel } => crate::flows::feels::not_known(feel).into(),
            Why::WithMe => tr("They were in your instance").into(),
            Why::NotWithMe => tr("They were not in your instance").into(),
            Why::World { name } if name.is_empty() => tr("You were in another world").into(),
            Why::World { name } => tr!("You were in {world}", world = name),
            Why::Avatar { name } if name.is_empty() => tr("You wore another avatar").into(),
            Why::Avatar { name } => tr!("You wore {avatar}", avatar = name),
            Why::Access { is } => tr!("The instance was {kind}", kind = crate::flows::access_name(*is)),
            Why::NoWorld => tr("Which world you were in was not known").into(),
            Why::NoAvatar => tr("Which avatar you wore was not known").into(),
            Why::Switch { name, on: true } => tr!("The switch {name} was on", name = name),
            Why::Switch { name, on: false } => tr!("The switch {name} was off", name = name),
            Why::FriendsUnknown => tr("Your friends list was not known").into(),
        }
    }

    /// Not a "no" but a "cannot say": nothing was checked that would let it act.
    pub fn unknown(&self) -> bool {
        matches!(self, Why::StatusUnknown | Why::NoRoom | Why::PeopleUnknown | Why::OtherAccount | Why::NoWorld | Why::NoAvatar | Why::FriendsUnknown | Why::FeelsUnknown { .. })
    }
}

/// How a rule judges a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Act,
    /// Its conditions did not hold.
    No(Why),
    /// They could not be checked: nothing is done.
    Unknown(Why),
}

/// Whether `rule` acts on a request from `from` with what `here` knows. Every condition is checked; a condition that does
/// not hold is said before one that cannot be checked, and with any that cannot be checked it never acts.
pub fn judge(rule: &Rule, from: &str, here: &Here) -> Verdict {
    if !rule.starts_on_request_from(from) {
        return Verdict::No(Why::NotFrom);
    }
    if rule.paused {
        return Verdict::No(Why::Paused);
    }
    if rule.ended(here.now) {
        return Verdict::No(Why::Ended);
    }
    // The invite goes into the instance: one must be known, whatever the conditions.
    judge_conditions(rule.conditions.iter(), true, here)
}

/// Whether every one of `conditions` holds with what `here` knows, and with `into_room` that the account is in an instance
/// someone can be invited to: as [`judge`] says.
pub fn judge_conditions<'a>(conditions: impl Iterator<Item = &'a Condition>, into_room: bool, here: &Here) -> Verdict {
    let mut unknown: Option<Why> = None;
    let room = match &here.room {
        Ok(room) => Some(room),
        Err(why) => {
            unknown = into_room.then(|| why.clone());
            None
        }
    };
    let count = room.map(|r| r.people.len() as u32);
    for c in conditions {
        let checked: Result<(), Why> = match c {
            Condition::MyStatus { any_of } => match here.my_status {
                None | Some(Status::Offline) => Err(Why::StatusUnknown),
                Some(s) if any_of.contains(&s) => Ok(()),
                Some(s) => return Verdict::No(Why::Status { is: s }),
            },
            Condition::MoreThan { players } => match count {
                None => Err(Why::PeopleUnknown),
                Some(have) if have > *players => Ok(()),
                Some(have) => return Verdict::No(Why::TooFew { have, more_than: *players }),
            },
            Condition::FewerThan { players } => match count {
                None => Err(Why::PeopleUnknown),
                Some(have) if have < *players => Ok(()),
                Some(have) => return Verdict::No(Why::TooMany { have, fewer_than: *players }),
            },
            Condition::Present { people } => match room {
                None => Err(Why::PeopleUnknown),
                Some(room) => {
                    let missing: Vec<Person> = people.iter().filter(|p| !room.has(p)).cloned().collect();
                    if missing.is_empty() {
                        Ok(())
                    } else {
                        return Verdict::No(Why::Missing { names: names(&missing) });
                    }
                }
            },
            Condition::Absent { people } => match room {
                None => Err(Why::PeopleUnknown),
                Some(room) => {
                    let there: Vec<Person> = people.iter().filter(|p| room.has(p)).cloned().collect();
                    if there.is_empty() {
                        Ok(())
                    } else {
                        return Verdict::No(Why::There { names: names(&there) });
                    }
                }
            },
        };
        if let Err(why) = checked {
            unknown.get_or_insert(why);
        }
    }
    match unknown {
        // The room's own reason says more than "who is there was not known".
        Some(why) => Verdict::Unknown(match (&here.room, why) {
            (Err(room_why), Why::PeopleUnknown) => room_why.clone(),
            (_, why) => why,
        }),
        None => Verdict::Act,
    }
}

/// What the account's rules make of a request from `from`: the first rule that acts; else the first "cannot say" (one
/// that might act once known); else the first "no"; `None` when no live rule names them.
pub fn decide<'a>(rules: &'a [Rule], account: &str, from: &str, here: &Here) -> Option<(&'a Rule, Verdict)> {
    let mut first_unknown = None;
    let mut first_no = None;
    for rule in rules.iter().filter(|r| r.account == account && r.starts_on_request_from(from)) {
        match judge(rule, from, here) {
            Verdict::Act => return Some((rule, Verdict::Act)),
            Verdict::Unknown(why) => {
                first_unknown.get_or_insert((rule, Verdict::Unknown(why)));
            }
            Verdict::No(why) => {
                first_no.get_or_insert((rule, Verdict::No(why)));
            }
        }
    }
    first_unknown.or(first_no)
}

/// The account that plays on this computer, by the game's log.
pub fn plays(world: &WorldState) -> Option<&str> {
    let local = world.local_player.as_deref()?;
    world.players.iter().find(|(id, name)| name.as_str() == local && id.starts_with("usr_")).map(|(id, _)| id.as_str())
}

/// The instance the game's log says `account` is in, with everyone in it; or why that is not known. Known only while the
/// game runs, in a world, arrived (the log said who is local), and the log named the local player's id among the people
/// it saw join: what it read since the join, for that very account.
pub fn room_of(world: &WorldState, running: bool, account: &str) -> Result<Room, Why> {
    if !running || !world.in_world || world.world_id.as_deref().is_none_or(str::is_empty) || world.instance.as_deref().is_none_or(str::is_empty) {
        return Err(Why::NoRoom);
    }
    if !world.arrived {
        return Err(Why::PeopleUnknown);
    }
    if world.local_player.is_none() {
        return Err(Why::PeopleUnknown);
    }
    match plays(world) {
        None => return Err(Why::PeopleUnknown),
        Some(id) if id != account => return Err(Why::OtherAccount),
        Some(_) => {}
    }
    let people = world
        .players
        .iter()
        .map(|(key, name)| Person { id: if key.starts_with("usr_") { key.clone() } else { String::new() }, name: name.clone() })
        .collect();
    Ok(Room { people })
}

/// What a rule did with one request: the tab's history and the notice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acted {
    /// VRChat's notification id of the request.
    pub request: String,
    /// Unix seconds.
    pub at: i64,
    pub rule: u64,
    pub from: Person,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    Invited,
    NotInvited { why: Why },
}

impl Acted {
    /// Its line in the history ("Invited Kira" / "Did not invite Kira: your status was Busy").
    pub fn says(&self) -> String {
        match &self.outcome {
            Outcome::Invited => tr!("Invited {name}, who asked", name = self.from.name),
            Outcome::NotInvited { why } => tr!("Did not invite {name}: {why}", name = self.from.name, why = why.says()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "usr_00000000-0000-4000-8000-0000000000aa";
    const KIRA: &str = "usr_00000000-0000-4000-8000-0000000000b1";
    const MOSS: &str = "usr_00000000-0000-4000-8000-0000000000b2";
    const PIP: &str = "usr_00000000-0000-4000-8000-0000000000b3";

    fn kira() -> Person {
        Person::new(KIRA, "Kira")
    }

    fn rule(conditions: Vec<Condition>) -> Rule {
        Rule { id: 1, account: ME.into(), trigger: Trigger::InviteRequest { from: vec![kira()] }, conditions, act: Act::InviteToMyInstance, until: None, by: SetBy::Me, made_at: 1_000, paused: false, last_acted: None, acted: 0 }
    }

    fn room(ids: &[(&str, &str)]) -> Room {
        Room { people: ids.iter().map(|(id, name)| Person::new(id, name)).collect() }
    }

    fn here(status: Option<Status>, people: Option<Room>) -> Here {
        Here { now: 2_000, my_status: status, room: people.ok_or(Why::PeopleUnknown) }
    }

    fn me_and(n: usize) -> Room {
        let mut r = room(&[(ME, "Me")]);
        for i in 0..n {
            r.people.push(Person::new(&format!("usr_00000000-0000-4000-8000-00000000{i:04}"), &format!("P{i}")));
        }
        r
    }

    #[test]
    fn forever_with_no_condition_acts_in_any_known_instance() {
        let r = rule(vec![]);
        assert_eq!(judge(&r, KIRA, &here(None, Some(me_and(0)))), Verdict::Act);
        assert_eq!(judge(&r, MOSS, &here(None, Some(me_and(0)))), Verdict::No(Why::NotFrom), "only the people it names");
        assert_eq!(judge(&r, "", &here(None, Some(me_and(0)))), Verdict::No(Why::NotFrom));
    }

    #[test]
    fn no_instance_known_never_acts() {
        let r = rule(vec![]);
        for why in [Why::NoRoom, Why::PeopleUnknown, Why::OtherAccount] {
            let h = Here { now: 2_000, my_status: Some(Status::JoinMe), room: Err(why.clone()) };
            assert_eq!(judge(&r, KIRA, &h), Verdict::Unknown(why));
        }
    }

    #[test]
    fn expiry_and_pause() {
        let mut r = rule(vec![]);
        r.until = Some(2_000);
        assert_eq!(judge(&r, KIRA, &here(None, Some(me_and(0)))), Verdict::No(Why::Ended), "ends at its time, not a second later");
        r.until = Some(2_001);
        assert_eq!(judge(&r, KIRA, &here(None, Some(me_and(0)))), Verdict::Act);
        r.paused = true;
        assert_eq!(judge(&r, KIRA, &here(None, Some(me_and(0)))), Verdict::No(Why::Paused));
        assert!(!r.live(1_500) && rule(vec![]).live(i64::MAX));
    }

    #[test]
    fn my_status() {
        let r = rule(vec![Condition::MyStatus { any_of: vec![Status::JoinMe, Status::AskMe] }]);
        assert_eq!(judge(&r, KIRA, &here(Some(Status::JoinMe), Some(me_and(0)))), Verdict::Act);
        assert_eq!(judge(&r, KIRA, &here(Some(Status::AskMe), Some(me_and(0)))), Verdict::Act);
        assert_eq!(judge(&r, KIRA, &here(Some(Status::Busy), Some(me_and(0)))), Verdict::No(Why::Status { is: Status::Busy }));
        assert_eq!(judge(&r, KIRA, &here(None, Some(me_and(0)))), Verdict::Unknown(Why::StatusUnknown), "not known: no");
        assert_eq!(judge(&r, KIRA, &here(Some(Status::Offline), Some(me_and(0)))), Verdict::Unknown(Why::StatusUnknown), "offline is no status of a player in game");
    }

    #[test]
    fn more_and_fewer_players_count_the_account_too() {
        let more = rule(vec![Condition::MoreThan { players: 3 }]);
        assert_eq!(judge(&more, KIRA, &here(None, Some(me_and(2)))), Verdict::No(Why::TooFew { have: 3, more_than: 3 }));
        assert_eq!(judge(&more, KIRA, &here(None, Some(me_and(3)))), Verdict::Act, "4 people is more than 3");
        let fewer = rule(vec![Condition::FewerThan { players: 3 }]);
        assert_eq!(judge(&fewer, KIRA, &here(None, Some(me_and(1)))), Verdict::Act);
        assert_eq!(judge(&fewer, KIRA, &here(None, Some(me_and(2)))), Verdict::No(Why::TooMany { have: 3, fewer_than: 3 }));
        assert_eq!(judge(&fewer, KIRA, &here(None, None)), Verdict::Unknown(Why::PeopleUnknown), "unknown population: no");
    }

    #[test]
    fn present_and_absent_people() {
        let with = rule(vec![Condition::Present { people: vec![Person::new(MOSS, "Moss"), Person::new(PIP, "Pip")] }]);
        assert_eq!(judge(&with, KIRA, &here(None, Some(room(&[(ME, "Me"), (MOSS, "Moss"), (PIP, "Pip")])))), Verdict::Act);
        assert_eq!(judge(&with, KIRA, &here(None, Some(room(&[(ME, "Me"), (MOSS, "Moss")])))), Verdict::No(Why::Missing { names: "Pip".into() }), "every one of them");
        let without = rule(vec![Condition::Absent { people: vec![Person::new(MOSS, "Moss")] }]);
        assert_eq!(judge(&without, KIRA, &here(None, Some(room(&[(ME, "Me"), (PIP, "Pip")])))), Verdict::Act);
        assert_eq!(judge(&without, KIRA, &here(None, Some(room(&[(ME, "Me"), (MOSS, "Moss Renamed")])))), Verdict::No(Why::There { names: "Moss".into() }), "by id, whatever their name now");
        // A player the log gave no id: recognised by name only, never mistaken for someone else.
        assert_eq!(judge(&without, KIRA, &here(None, Some(room(&[(ME, "Me"), ("", "Moss")])))), Verdict::No(Why::There { names: "Moss".into() }));
        assert_eq!(judge(&without, KIRA, &here(None, Some(room(&[(ME, "Me"), ("", "Someone")])))), Verdict::Act);
        assert_eq!(judge(&without, KIRA, &here(None, None)), Verdict::Unknown(Why::PeopleUnknown), "who is there not known: no");
    }

    #[test]
    fn conditions_combine_and_a_no_is_said_before_an_unknown() {
        let r = rule(vec![
            Condition::MyStatus { any_of: vec![Status::JoinMe] },
            Condition::MoreThan { players: 1 },
            Condition::FewerThan { players: 10 },
            Condition::Present { people: vec![Person::new(MOSS, "Moss")] },
            Condition::Absent { people: vec![Person::new(PIP, "Pip")] },
        ]);
        let full = room(&[(ME, "Me"), (MOSS, "Moss")]);
        assert_eq!(judge(&r, KIRA, &here(Some(Status::JoinMe), Some(full.clone()))), Verdict::Act, "all hold");
        assert_eq!(judge(&r, KIRA, &here(Some(Status::Busy), Some(full.clone()))), Verdict::No(Why::Status { is: Status::Busy }));
        let mut pip = full.clone();
        pip.people.push(Person::new(PIP, "Pip"));
        assert_eq!(judge(&r, KIRA, &here(Some(Status::JoinMe), Some(pip))), Verdict::No(Why::There { names: "Pip".into() }), "one fails: no");
        // Status not known and Pip there: the no is said.
        let mut pip2 = full.clone();
        pip2.people.push(Person::new(PIP, "Pip"));
        assert_eq!(judge(&r, KIRA, &here(None, Some(pip2))), Verdict::No(Why::There { names: "Pip".into() }));
        assert_eq!(judge(&r, KIRA, &here(None, Some(full))), Verdict::Unknown(Why::StatusUnknown));
        let h = Here { now: 2_000, my_status: Some(Status::JoinMe), room: Err(Why::OtherAccount) };
        assert_eq!(judge(&r, KIRA, &h), Verdict::Unknown(Why::OtherAccount), "the room's own reason");
    }

    #[test]
    fn decide_takes_the_rule_that_acts_and_only_the_account_s() {
        let busy_only = Rule { id: 1, ..rule(vec![Condition::MyStatus { any_of: vec![Status::Busy] }]) };
        let any = Rule { id: 2, ..rule(vec![]) };
        let other = Rule { id: 3, account: "usr_00000000-0000-4000-8000-0000000000ff".into(), ..rule(vec![]) };
        let h = here(Some(Status::JoinMe), Some(me_and(0)));
        assert_eq!(decide(&[busy_only.clone(), any.clone()], ME, KIRA, &h).map(|(r, v)| (r.id, v)), Some((2, Verdict::Act)));
        assert_eq!(decide(&[busy_only.clone()], ME, KIRA, &h).map(|(r, v)| (r.id, v)), Some((1, Verdict::No(Why::Status { is: Status::JoinMe }))));
        assert_eq!(decide(&[other], ME, KIRA, &h), None, "another account's rule");
        assert_eq!(decide(&[any], ME, MOSS, &h), None, "nobody's rule");
    }

    #[test]
    fn rules_are_checked_before_they_are_kept() {
        assert_eq!(rule(vec![]).valid(), Ok(()));
        let nobody = Rule { trigger: Trigger::InviteRequest { from: vec![] }, ..rule(vec![]) };
        assert!(nobody.valid().is_err());
        let name_only = Rule { trigger: Trigger::InviteRequest { from: vec![Person::new("Kira", "Kira")] }, ..rule(vec![]) };
        assert!(name_only.valid().is_err(), "an id, never a name");
        assert!(rule(vec![Condition::MyStatus { any_of: vec![] }]).valid().is_err());
        assert!(rule(vec![Condition::MoreThan { players: 80 }]).valid().is_err());
        assert!(rule(vec![Condition::FewerThan { players: 0 }]).valid().is_err());
        assert!(rule(vec![Condition::MoreThan { players: 3 }, Condition::FewerThan { players: 4 }]).valid().is_err(), "nothing between");
        assert!(rule(vec![Condition::MoreThan { players: 3 }, Condition::FewerThan { players: 5 }]).valid().is_ok());
        let both = rule(vec![Condition::Present { people: vec![Person::new(MOSS, "Moss")] }, Condition::Absent { people: vec![Person::new(MOSS, "Moss")] }]);
        assert!(both.valid().is_err());
        let past = Rule { until: Some(900), ..rule(vec![]) };
        assert!(past.valid().is_err());
    }

    #[test]
    fn the_room_comes_from_the_game_s_log_for_this_account_only() {
        let mut w = WorldState { world_id: Some("wrld_x".into()), instance: Some("1~private(usr_x)".into()), in_world: true, arrived: true, local_player: Some("Me".into()), ..Default::default() };
        w.players.insert(ME.into(), "Me".into());
        w.players.insert(KIRA.into(), "Kira".into());
        w.players.insert("name:Ghost".into(), "Ghost".into());
        let r = room_of(&w, true, ME).unwrap();
        assert_eq!(r.people.len(), 3);
        assert!(r.has(&Person::new("", "Ghost")) && r.has(&kira()));
        assert_eq!(room_of(&w, false, ME), Err(Why::NoRoom), "the game closed");
        assert_eq!(room_of(&w, true, MOSS), Err(Why::OtherAccount));
        let mut joining = w.clone();
        joining.arrived = false;
        assert_eq!(room_of(&joining, true, ME), Err(Why::PeopleUnknown));
        let mut late = w.clone();
        late.players.remove(ME);
        assert_eq!(room_of(&late, true, ME), Err(Why::PeopleUnknown), "the log was not read since the join");
        let mut out = w.clone();
        out.in_world = false;
        assert_eq!(room_of(&out, true, ME), Err(Why::NoRoom));
    }

    #[test]
    fn rules_and_history_keep_their_form() {
        let r = Rule { until: Some(5_000), by: SetBy::Assistant, ..rule(vec![Condition::MyStatus { any_of: vec![Status::JoinMe] }, Condition::FewerThan { players: 8 }]) };
        let text = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Rule>(&text).unwrap(), r);
        assert!(text.contains(r#""on":"invite_request""#) && text.contains(r#""if":"fewer_than""#), "{text}");
        let a = Acted { request: "not_1".into(), at: 2, rule: 1, from: kira(), outcome: Outcome::NotInvited { why: Why::TooMany { have: 9, fewer_than: 8 } } };
        assert_eq!(serde_json::from_str::<Acted>(&serde_json::to_string(&a).unwrap()).unwrap(), a);
    }

    #[test]
    fn every_line_is_said_in_every_language() {
        let lines = || {
            let r = rule(vec![]);
            vec![
                r.title(),
                r.act_says().to_string(),
                SetBy::Assistant.says().to_string(),
                Condition::MyStatus { any_of: vec![Status::JoinMe] }.says(),
                Condition::MoreThan { players: 2 }.says(),
                Condition::FewerThan { players: 2 }.says(),
                Condition::Present { people: vec![kira()] }.says(),
                Condition::Absent { people: vec![kira()] }.says(),
                Why::PeopleUnknown.says(),
                Why::NoRoom.says(),
                Why::TooFew { have: 1, more_than: 2 }.says(),
            ]
        };
        let english = lines();
        for language in orbiters_i18n::Language::TRANSLATED {
            let said = orbiters_i18n::in_language(language, lines);
            for (a, b) in english.iter().zip(&said) {
                assert_ne!(a, b, "{language:?}");
            }
        }
    }
}
