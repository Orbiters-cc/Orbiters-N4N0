//! Flows (batch 1237, the Automation page): "When Kira comes online, tell me in VR". A flow is what starts it ([`Start`]),
//! what must hold then ([`Check`], all of them) and what it does ([`Step`], from the top). Its judging is the auto-accept
//! rules' ([`crate::automations`]) and what it waits for of a friend is the friend alerts' ([`crate::watches`]): those two
//! stay what they are, kept where they are and run as they always were; the page shows them as flows ([`Flow::of_rule`],
//! [`Flow::of_watch`]) and gives them back unchanged when an edit still fits them ([`Flow::to_rule`], [`Flow::to_watch`]).
//!
//! Nothing here talks to VRChat, to the disk or to a clock: the tray service hands it the friends list, the time and the
//! computer's offset from UTC, and does what it answers. [`Engine`] is what it keeps between two looks.
//!
//! What cannot be checked never acts. Nothing missed is made up later: a time passed by more than [`LATE_S`] is skipped,
//! and what changed among the friends while the list was not followed for longer than that is not told as news.

pub mod also;
pub mod asked;
pub mod document;
pub mod feels;
pub mod form;
pub mod mine;
pub mod moves;
pub mod osc;
pub mod signed;
pub mod vrcnext;
pub mod walk;

use also::{Dial, Hook};
use asked::{Event, Takes};
use crate::automations::{self, Condition, Here, Person, Rule, SetBy, Trigger, Verdict, Why};
use crate::routes::midi::Moved;
use crate::senses::poses::Pose;
use crate::senses::Feel;
use crate::watches::{self, Watch, When};
use orbiters_core::launcher::{Friend, InstanceAccess, Presence, Status, Whereabouts};
use orbiters_i18n::{fill, tr, tr_ctx, tr_n};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

/// The newest kind of flow this program knows; one of a later kind is kept and shown, never run or written over. A flow is
/// written with the first kind that holds all it uses ([`Flow::needs`]), so an older program goes on running the rest.
pub const KIND: u32 = 10;
/// The most flows an account keeps, steps and checks one holds.
pub const FLOWS_MOST: usize = 100;
pub const STEPS_MOST: usize = 8;
pub const CHECKS_MOST: usize = 8;
/// The most characters of what a flow tells.
pub const TEXT_MOST: usize = 120;
/// A time passed by more than this (the computer slept, its clock was set) is skipped, and a friends list not followed for
/// longer starts afresh (seconds).
pub const LATE_S: i64 = 10 * 60;
/// The same person starts the same flow once in this many seconds.
pub const AGAIN_S: i64 = 2;
/// The same person starting the same flow again within a minute counts as one of its runs; more than [`RUNS_MOST`] of those in
/// a minute and the flow stops itself.
pub const RUNS_MOST: usize = 30;
const RUNS_WITHIN_S: i64 = 60;
/// What every flow together may ask of VRChat: this many requests in this many seconds.
pub const REQUESTS_MOST: usize = 20;
pub const REQUESTS_WITHIN_S: i64 = 10 * 60;
/// How long a flow waits for a yes (seconds).
pub const ASK_S: i64 = 120;
/// Friends starting the same flow within this many seconds of each other are told in one message.
pub const TOGETHER_S: i64 = 10;
/// The most people one question invites.
pub const INVITE_MOST: usize = 5;
/// Who is there in the first seconds after arriving somewhere was there already: they do not "join" (seconds).
pub const SETTLE_S: i64 = 10;
/// Someone gone has left once they are gone this long, the person still being there: everyone is taken out of an instance the
/// person leaves themselves, a moment before the game says so (seconds).
pub const LEFT_S: i64 = 3;
/// In the first seconds of following an account, the instance the game's log comes to say is where the person was already.
pub const FIRST_S: i64 = 20;
/// A status a flow set starts others for this long after it (seconds), at most [`CHAIN_MOST`] flows one after another.
const MADE_S: i64 = 15;
pub const CHAIN_MOST: usize = 3;
/// The longest a flow may keep still between two runs (seconds).
pub const REST_MOST: u32 = 7 * 86_400;
/// The longest one step waits (seconds), and how late what follows it may still come (the computer slept).
pub const WAIT_MOST: u32 = 3_600;
/// The most characters of a parameter's or a switch's name.
pub const NAME_MOST: usize = 120;
/// What N4N0's own prop says to N4N0 is not the person's avatar: no flow starts by it or sets it.
const OWN_PARAMETERS: &str = "N4N0/"; // i18n: not shown (a parameter's name)
/// In the first seconds of an avatar, or of listening to it, what it says is how it is, not what changed (seconds).
pub const LOADS_S: i64 = 3;
/// A knob that says nothing for this long was let go (seconds).
const STILL_S: i64 = 2;
/// Numbers of an avatar's parameters are kept in thousandths: on is 1000.
pub const ONE: i64 = 1_000;
/// Two of them no further apart are one number.
const NEAR: i64 = 4;
/// After an avatar loaded, the first value of each of its parameters is how it is, however late it comes (seconds).
const FIRST_SAID_S: i64 = 20;

/// The computer's offset from UTC at a moment (seconds, east positive): its summer and winter time.
pub type Offset<'a> = &'a dyn Fn(i64) -> i64;

const DAY_S: i64 = 86_400;

/// Whose doing starts a flow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "who", rename_all = "snake_case")]
pub enum Who {
    /// Any friend.
    Anyone,
    /// Any friend in one of the account's favourite groups.
    Favourites,
    People { people: Vec<Person> },
    /// Anyone at all, a friend or not: who joins or leaves the person's instance ([`Start::Someone`]) and nothing else.
    Everyone,
}

impl Who {
    pub fn people(&self) -> &[Person] {
        match self {
            Who::People { people } => people,
            _ => &[],
        }
    }

    /// Whether it is `id`; `friend`: whether they are one of the favourites, when they are a friend.
    fn is(&self, id: &str, friend: Option<bool>) -> bool {
        match self {
            Who::Everyone => true,
            Who::Anyone => friend.is_some(),
            Who::Favourites => friend == Some(true),
            Who::People { people } => people.iter().any(|p| p.id == id),
        }
    }

    /// "any favourite friend", "Kira or Moss".
    pub fn says(&self) -> String {
        match self {
            Who::Anyone => tr("any friend").into(),
            Who::Favourites => tr("any favourite friend").into(),
            Who::People { people } => one_of(people),
            Who::Everyone => tr_ctx("flow", "anyone").into(),
        }
    }
}

/// What starts a flow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", tag = "on", rename_all = "snake_case")]
pub enum Start {
    /// A friend comes to be `when`; [`When::Any`] with no words: their status changes. `contains`: their status text comes to
    /// hold these words (with a state, both).
    Friend {
        who: Who,
        when: When,
        #[serde(default)]
        contains: Option<String>,
    },
    /// Someone asks for an invite.
    InviteRequest { who: Who },
    /// At `minute` of the day (0 to 1439), on `days` (0 = Monday; none: every day), by the computer's clock.
    At {
        minute: u16,
        #[serde(default)]
        days: Vec<u8>,
    },
    /// Every so many minutes since it was turned on.
    Every { minutes: u16 },
    /// The person arrives in another instance.
    World,
    /// The same, into one of these worlds (none: any) and an instance of one of these kinds (none: any).
    Into {
        #[serde(default)]
        worlds: Vec<Person>,
        #[serde(default)]
        access: Vec<InstanceAccess>,
    },
    /// Someone joins the instance the person is in, or leaves it, as the game's log says it.
    Someone { who: Who, comes: bool },
    /// The person's own status changes, to `to` or to any.
    MyStatus {
        #[serde(default)]
        to: Option<Status>,
    },
    /// Someone invites the person.
    Invited { who: Who },
    /// The person presses Run.
    Press,
    /// A parameter of the avatar the person wears comes to be so.
    Parameter { name: String, is: Goes },
    /// ChatGPT, that the person connected to Orbiters, asks for it by `name`: the person's own word for it, the only thing of the
    /// flow that ever leaves this computer. `takes`: the one thing it may say with it.
    Asked {
        name: String,
        #[serde(default)]
        takes: Option<Takes>,
    },
    /// A pad, key, knob or wheel of a MIDI device of this computer comes to be so; its numbers are the device's own (0 to 127).
    Midi { dial: Dial, is: Goes },
    /// An OSC message comes: at an address (`*` for anything), and what it must say.
    Osc { from: osc::Ear, address: String, is: osc::Heard },
    /// VRChat runs on that side of so many frames a second.
    Frames(feels::Level),
    /// The connection's ping is on that side of so many milliseconds.
    Ping(feels::Level),
    /// VRChat stands still for so long.
    Freeze { ms: u32 },
    /// The connection stops answering for so long.
    Silent { seconds: u16 },
    /// VRChat loses its connection to the instance.
    Dropped,
    /// The avatar worn takes a pose.
    Pose { pose: Pose },
    /// The person says one of these into their own microphone, which is open while such a flow is on; `while_muted`: while they are
    /// muted in VRChat too, `without_vrchat`: with VRChat closed too.
    Said { phrases: Vec<String>, while_muted: bool, without_vrchat: bool },
    /// Of a later version, as it came ([`form`]): it never starts anything here.
    #[serde(skip)]
    Later(serde_json::Value),
}

/// What a parameter comes to; numbers in thousandths ([`ONE`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "goes", rename_all = "snake_case")]
pub enum Goes {
    On,
    Off,
    Equal { to: i64 },
    Above { than: i64 },
    Below { than: i64 },
    Changes,
}

impl Goes {
    /// "When [name] turns on"; `name` marked already.
    fn says(self, name: &str) -> String {
        match self {
            Goes::On => tr!("When {parameter} turns on", parameter = name),
            Goes::Off => tr!("When {parameter} turns off", parameter = name),
            Goes::Equal { to } => tr!("When {parameter} becomes {number}", parameter = name, number = marked(&number(to))),
            Goes::Above { than } => tr!("When {parameter} goes above {number}", parameter = name, number = marked(&number(than))),
            Goes::Below { than } => tr!("When {parameter} goes below {number}", parameter = name, number = marked(&number(than))),
            Goes::Changes => tr!("When {parameter} changes", parameter = name),
        }
    }

    /// Whether going from `was` (none: not known) to `now` is coming to it. VRChat says a parameter when it changes, so one not
    /// known before did; but from which side of a limit it came is not known.
    fn came(self, was: Option<i64>, now: i64) -> bool {
        let held = |v: i64| self.held(v);
        match (self, was) {
            (Goes::Above { .. } | Goes::Below { .. }, None) => false,
            (Goes::Changes, Some(was)) => was != now,
            (_, was) => held(now) && !was.is_some_and(held),
        }
    }

    /// Whether a number is so; a decimal one is what it is near, as an avatar's dial has 255 steps.
    fn held(self, v: i64) -> bool {
        match self {
            Goes::On => v != 0,
            Goes::Off => v == 0,
            Goes::Equal { to } => (v - to).abs() <= NEAR,
            Goes::Above { than } => v > than,
            Goes::Below { than } => v < than,
            Goes::Changes => true,
        }
    }
}

/// A parameter's number as it is written: "0.5", "3".
pub fn number(thousandths: i64) -> String {
    let (whole, rest) = (thousandths / ONE, (thousandths % ONE).abs());
    let sign = if thousandths < 0 && whole == 0 { "-" } else { "" };
    if rest == 0 {
        return whole.to_string();
    }
    format!("{sign}{whole}.{}", format!("{rest:03}").trim_end_matches('0'))
}

/// A check of the clock or the game (the rules' own [`Condition`]s are the others).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "if", rename_all = "snake_case")]
pub enum Clock {
    /// Between two minutes of the day; from a later one to an earlier one goes over midnight.
    Between { from: u16, to: u16 },
    /// On these days (0 = Monday).
    Days { days: Vec<u8> },
    /// VRChat runs on this computer.
    Playing,
    /// On this day of the year (1 to 12, 1 to 31), of every year or of one.
    Date {
        month: u8,
        day: u8,
        #[serde(default)]
        year: Option<u16>,
    },
}

/// A check of the people who start it, or of where the person is and what they wear. A world or an avatar is kept as a
/// [`Person`] is: its id, and its name when it was chosen. `not`: it must not be so.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "if", rename_all = "snake_case")]
pub enum More {
    /// They are a friend.
    Friend {
        #[serde(default)]
        not: bool,
    },
    /// They are in one of the favourite groups, or in that one.
    Favourite {
        #[serde(default)]
        group: Option<Person>,
        #[serde(default)]
        not: bool,
    },
    /// Their status is one of these.
    Theirs { any_of: Vec<Status> },
    /// Their status text holds these words; `whole`: it is exactly them.
    TheirText {
        contains: String,
        #[serde(default)]
        whole: bool,
    },
    /// The person's own does.
    MyText {
        contains: String,
        #[serde(default)]
        whole: bool,
    },
    /// They are in the person's instance.
    WithMe {
        #[serde(default)]
        not: bool,
    },
    /// The person is in one of these worlds.
    World {
        worlds: Vec<Person>,
        #[serde(default)]
        not: bool,
    },
    /// The person wears one of these avatars.
    Avatar {
        avatars: Vec<Person>,
        #[serde(default)]
        not: bool,
    },
    /// The person's instance is of one of these kinds.
    Access { any_of: Vec<InstanceAccess> },
    /// A switch of the person's own ([`Step::Switch`]) is on, or off.
    Switch { name: String, on: bool },
    /// The last value heard at an OSC address is so.
    Osc { from: osc::Ear, address: String, is: osc::Heard, not: bool },
    /// VRChat runs on that side of so many frames a second; the other side is its "not".
    Frames(feels::Level),
    Ping(feels::Level),
    /// The connection has not answered for so long.
    Silent { seconds: u16, not: bool },
    /// The avatar worn is in a pose.
    Pose { pose: Pose, not: bool },
}

impl More {
    /// Whether it is about who starts the flow: it then says who of them it runs for.
    pub fn of_them(&self) -> bool {
        matches!(self, More::Friend { .. } | More::Favourite { .. } | More::Theirs { .. } | More::TheirText { .. } | More::WithMe { .. })
    }
}

/// What must hold for a flow to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", untagged)]
pub enum Check {
    There(Condition),
    Clock(Clock),
    More(More),
    /// Either it or the check before it: those joined so are one check, that holds when any of them does.
    Or { or: Box<Check> },
    /// Of a later version, as it came ([`form`]): it never holds here.
    #[serde(skip)]
    Later(serde_json::Value),
}

impl Check {
    pub fn of_them(&self) -> bool {
        matches!(self.bare(), Check::More(m) if m.of_them())
    }

    /// The check itself, however it is joined to the one before.
    pub fn bare(&self) -> &Check {
        match self {
            Check::Or { or } => or.bare(),
            c => c,
        }
    }

    pub fn bare_mut(&mut self) -> &mut Check {
        match self {
            Check::Or { or } => or.bare_mut(),
            c => c,
        }
    }

    pub fn is_or(&self) -> bool {
        matches!(self, Check::Or { .. })
    }

    /// Joined to the one before by "or", or not.
    pub fn joined(self, or: bool) -> Check {
        let bare = self.bare().clone();
        if or { Check::Or { or: Box::new(bare) } } else { bare }
    }
}

/// The checks in the groups that must each hold; one of a group is enough. The first is never joined to anything.
fn groups(checks: &[Check]) -> Vec<Vec<&Check>> {
    let mut out: Vec<Vec<&Check>> = Vec::new();
    for c in checks {
        match out.last_mut().filter(|_| c.is_or()) {
            Some(group) => group.push(c.bare()),
            None => out.push(vec![c.bare()]),
        }
    }
    out
}

/// The kinds of instance a check may name, from the most open to the least.
pub const ACCESS: [InstanceAccess; 8] = [
    InstanceAccess::Public,
    InstanceAccess::FriendsPlus,
    InstanceAccess::Friends,
    InstanceAccess::InvitePlus,
    InstanceAccess::Invite,
    InstanceAccess::GroupPublic,
    InstanceAccess::GroupPlus,
    InstanceAccess::Group,
];

/// A kind of instance, as VRChat names it.
pub fn access_name(access: InstanceAccess) -> &'static str {
    match access {
        InstanceAccess::Public => tr_ctx("instance", "Public"),
        InstanceAccess::FriendsPlus => tr("Friends+"),
        InstanceAccess::Friends => tr("Friends"),
        InstanceAccess::InvitePlus => tr("Invite+"),
        InstanceAccess::Invite => tr_ctx("instance", "Invite"),
        InstanceAccess::GroupPublic => tr_ctx("instance", "Group public"),
        InstanceAccess::GroupPlus => tr("Group+"),
        InstanceAccess::Group => tr("Group"),
        InstanceAccess::Unknown => tr("Another kind"),
    }
}

/// The sounds a flow may play: N4N0's own notification sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    #[default]
    Notice,
    Message,
    Boop,
    Play,
}

impl Sound {
    pub const ALL: [Sound; 4] = [Sound::Notice, Sound::Message, Sound::Boop, Sound::Play];

    pub fn name(self) -> &'static str {
        match self {
            Sound::Notice => tr("Notification"),
            Sound::Message => tr("Message"),
            Sound::Boop => tr("Boop"),
            Sound::Play => tr("Want to play"),
        }
    }
}

/// One thing a flow does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", tag = "do", rename_all = "snake_case")]
pub enum Step {
    /// Told in the headset and by this computer's notification; no words: what happened. `{friend}`, `{time}`, `{world}` and
    /// `{people}` are filled in.
    Tell {
        #[serde(default)]
        text: String,
    },
    Sound { sound: Sound },
    /// A sound of the person's own: the name it is kept by on their computer ([`own_sound_ok`]), and its file's name.
    SoundFile { sound: Person },
    /// The account's VRChat status.
    Status { status: Status },
    /// The people who started it invited into the account's instance.
    Invite,
    /// Nothing for so many seconds, then the steps after it.
    Wait { seconds: u32 },
    /// A state saved of the avatar worn ([`crate::states`]) put back: its number and its name when it was chosen.
    State { state: Person },
    /// Another avatar put on.
    Avatar { avatar: Person },
    /// A picture with VRChat's camera.
    Picture,
    Music { music: Music },
    /// A parameter of the avatar worn set, in thousandths ([`ONE`]); `turn`: said as turned on or off.
    Parameter {
        name: String,
        to: i64,
        #[serde(default)]
        turn: bool,
    },
    /// A switch of the person's own, that a check of any flow can look at ([`More::Switch`]).
    Switch { name: String, turn: Turn },
    /// The account's VRChat status, the one that was asked for ([`Takes::Status`]).
    StatusAsked,
    /// On the person's Orbiters account: an event drafted, seen by them alone until they publish it there.
    Event { event: Event },
    /// An idea put on one of their boards, unpublished.
    Idea { board: Person, title: String, text: String },
    /// A note on a commission they work on: whoever it is for is told.
    Update { commission: Person, text: String },
    /// The account's home world; none: the world the person is in then.
    Home {
        #[serde(default)]
        world: Option<Person>,
    },
    /// The account's status text, and its bio: these very words.
    StatusText { text: String },
    Bio { text: String },
    /// Someone asked for an invite, with a message or without; none: who started it.
    AskInvite {
        #[serde(default)]
        to: Option<Person>,
        #[serde(default)]
        text: String,
    },
    /// The invite or the invite request that started it answered with a message, and put away.
    Answer { text: String },
    /// These people invited into the account's instance, whoever started it.
    Bring { people: Vec<Person> },
    /// Posted to a channel of Discord; `card`: with the world, the kind of instance and how many are in it.
    Discord {
        hook: Hook,
        #[serde(default)]
        text: String,
        #[serde(default)]
        card: bool,
    },
    /// VRChat asked to close, as its window's own cross does.
    Close,
    /// Nothing until `check` holds, then the steps after it; not in `minutes`: they are left.
    Until { check: Box<Check>, minutes: u16 },
    /// Its steps again and again ([`walk`]).
    Loop { how: walk::How, steps: Vec<Step> },
    /// Its steps when its checks hold, else the others.
    If {
        only_if: Vec<Check>,
        steps: Vec<Step>,
        #[serde(default)]
        otherwise: Vec<Step>,
    },
    /// Out of the repeat it is in, on with what follows that.
    Stop,
    /// Blocks of the person's own under a name ([`mine`]), done as if they stood there themselves.
    Group { id: String, name: String, steps: Vec<Step> },
    /// An OSC message sent.
    Osc { to: osc::Mouth, address: String, values: Vec<osc::Arg> },
    /// Of a later version, as it came ([`form`]): never done here.
    #[serde(skip)]
    Later(serde_json::Value),
}

/// A parameter of the avatar worn, as the page offers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    pub kind: Kind,
    /// What it is now, in thousandths.
    pub now: i64,
    /// Whether it can be set; VRChat's own only say how things are.
    pub sets: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Switch,
    Number,
}

/// What is done to the music playing on this computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Music {
    #[default]
    Pause,
    Play,
    Next,
    Previous,
}

impl Music {
    pub const ALL: [Music; 4] = [Music::Pause, Music::Play, Music::Next, Music::Previous];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    #[default]
    On,
    Off,
    /// The other way than it is.
    Flip,
}

/// Whether `id` is a name a sound of the person's own is kept by: 32 digits made of the sound itself, and nothing that leads elsewhere.
pub fn own_sound_ok(id: &str) -> bool {
    id.strip_suffix(".wav").is_some_and(|n| n.len() == 32 && n.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

impl Step {
    /// Whether other people see it.
    pub fn seen(&self) -> bool {
        matches!(self, Step::Status { .. } | Step::StatusAsked | Step::Invite | Step::State { .. } | Step::Avatar { .. } | Step::Picture | Step::Parameter { .. } | Step::Update { .. } | Step::StatusText { .. } | Step::Bio { .. } | Step::AskInvite { .. } | Step::Answer { .. } | Step::Bring { .. } | Step::Discord { .. } | Step::Osc { to: osc::Mouth::Avatar, .. })
    }

    /// Whether it is done on the person's Orbiters account.
    pub fn on_orbiters(&self) -> bool {
        matches!(self, Step::Event { .. } | Step::Idea { .. } | Step::Update { .. })
    }

    /// Whether it takes VRChat running on this computer.
    pub fn in_game(&self) -> bool {
        matches!(self, Step::State { .. } | Step::Avatar { .. } | Step::Picture | Step::Parameter { .. } | Step::Close | Step::Osc { to: osc::Mouth::Avatar, .. })
    }

    /// Whether what follows it comes later.
    pub fn waits(&self) -> bool {
        matches!(self, Step::Wait { .. } | Step::Until { .. })
    }
}

/// One flow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    /// [`KIND`] of the program that wrote it.
    #[serde(default = "first_kind")]
    pub kind: u32,
    pub id: u64,
    /// The VRChat account it belongs to (`usr_…`): it runs only for that account, unless nothing of it needs one ([`Flow::needs_vrchat`]).
    /// Empty: made before any signed in.
    pub account: String,
    /// The person's name for it; empty: its sentence.
    #[serde(default)]
    pub name: String,
    pub start: Start,
    #[serde(default)]
    pub only_if: Vec<Check>,
    pub steps: Vec<Step>,
    /// What it does instead when its checks do not hold.
    #[serde(default)]
    pub otherwise: Vec<Step>,
    pub on: bool,
    /// Since when it is on (Unix seconds): [`Start::Every`] counts from here.
    #[serde(default)]
    pub since: i64,
    /// Unix seconds it runs until; none: until turned off.
    #[serde(default)]
    pub until: Option<i64>,
    /// Turns itself off once it ran.
    #[serde(default)]
    pub once: bool,
    /// It runs at most once in this many seconds; 0: each time it starts.
    #[serde(default)]
    pub rest: u32,
    #[serde(default)]
    pub by: SetBy,
    #[serde(default)]
    pub made_at: i64,
    /// It stopped itself (more than [`RUNS_MOST`] runs in a minute): off, and said.
    #[serde(default)]
    pub stopped: bool,
    #[serde(default)]
    pub ran: u32,
    /// How its last run went.
    #[serde(default)]
    pub last: Option<Last>,
}

fn first_kind() -> u32 {
    1
}

/// A flow's last run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    pub at: i64,
    pub went: Went,
}

/// How a run went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "went", rename_all = "snake_case")]
pub enum Went {
    Done,
    /// Its checks did not hold: it did what it does otherwise.
    Otherwise { why: Why },
    /// Its checks did not hold, or could not be checked.
    NotRun { why: Why },
    /// The step numbered `step` (from 0) failed; those after it did not run. What it does otherwise is numbered from
    /// [`Flow::others_from`] on ([`Flow::step_at`]).
    Failed { step: usize, text: String },
    /// A time it missed (Unix seconds): the computer slept or its clock was set.
    Missed { due: i64 },
    /// It asked; the answer was no, or none came.
    Refused,
    Unanswered,
    /// All of it ran, but a repeat went on for as long as it may, `minutes`; `why`: what it waited for had not come.
    TimeUp { minutes: u16, why: Option<Why> },
    /// Its repeats were ended before their time: by the person, or (`closed`) because the app closed or the account signed out.
    Stopped { closed: bool },
}

/// A line of the history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    /// What makes it one: the request it answered, or this run's own.
    pub key: String,
    pub at: i64,
    pub flow: u64,
    /// Who started it.
    #[serde(default)]
    pub people: Vec<Person>,
    pub went: Went,
}

/// What started a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    Friend { when: When, contains: Option<String> },
    /// The invite request's id.
    Request { id: String },
    Time { due: i64 },
    World,
    Room { comes: bool },
    Status { status: Status },
    /// An invite: its id, and the world it is to.
    Invited { id: String, world: String },
    Press,
    /// A parameter of the avatar: its name and what it came to.
    Parameter { name: String, to: i64 },
    /// A pad or a knob, and what it came to.
    Midi { dial: Dial, to: i64 },
    /// An OSC message: where it came, and what it said.
    Osc { address: String, values: Vec<osc::Arg> },
    /// What came to be so ([`crate::senses`]): `value`, frames a second or milliseconds.
    Feels { feel: Feel, value: Option<i64> },
    /// ChatGPT, over Orbiters: the request's id, the moment it is over (Unix seconds) and the status it named.
    Asked { request: String, until: i64, status: Option<Status> },
}

/// A flow started: by whom and by what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub flow: u64,
    pub at: i64,
    pub people: Vec<Person>,
    pub cause: Cause,
    /// The flows whose doing started it, the first one first.
    pub chain: Vec<u64>,
    /// Why its checks did not hold: its steps are then [`Flow::otherwise`].
    pub otherwise: Option<Why>,
    /// What the person said yes to, by the number of its step, exactly as it goes out.
    pub said: Vec<(usize, String)>,
}

impl Run {
    pub fn new(flow: u64, at: i64, people: Vec<Person>, cause: Cause) -> Self {
        Run { flow, at, people, cause, chain: Vec::new(), otherwise: None, said: Vec::new() }
    }

    /// What makes the answer to a request or to an invite one: it and the flow. Empty for what started otherwise.
    pub fn key(&self) -> String {
        match &self.cause {
            Cause::Request { id } | Cause::Invited { id, .. } => format!("{id}/{}", self.flow),
            _ => String::new(),
        }
    }

    /// Whether a run that did nothing is worth a line: what someone or the clock asked of this flow alone. Of everyone who moves,
    /// only what ran is.
    pub fn said_when_idle(&self) -> bool {
        matches!(self.cause, Cause::Request { .. } | Cause::Invited { .. } | Cause::Time { .. } | Cause::Press | Cause::Asked { .. })
    }

    /// The request ChatGPT made of it.
    pub fn request(&self) -> Option<&str> {
        match &self.cause {
            Cause::Asked { request, .. } => Some(request),
            _ => None,
        }
    }
}

/// Who started a flow, as far as it is known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct They {
    /// The favourite groups they are in; none: not a friend.
    pub groups: Option<Vec<String>>,
    pub status: Option<Status>,
    pub text: String,
    pub with_me: Option<bool>,
}

/// Where the person is, what they wear and who started the flow; what is not known is none.
#[derive(Clone, Debug, Default)]
pub struct Around {
    /// The world's id and name.
    pub world: Option<Person>,
    pub access: Option<InstanceAccess>,
    pub avatar: Option<Person>,
    /// By id; none: the friends list is not known now.
    pub them: Option<HashMap<String, They>>,
    /// The person's switches that are on.
    pub switches: HashSet<String>,
    /// The person's own status text.
    pub my_text: Option<String>,
    /// What was last heard at the OSC addresses it checks, by port (none: VRChat).
    pub osc: HashMap<(Option<u16>, String), osc::Arg>,
    /// Of what it feels: whether it is so; what is not known is not there.
    pub felt: HashMap<Feel, bool>,
}

/// What a text's blanks are filled with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub time: String,
    pub world: String,
    /// How many are in the person's instance.
    pub people: Option<usize>,
    /// The avatar the person wears, the kind of their instance and the friends in it; empty: not known, or none.
    pub avatar: String,
    pub access: String,
    pub friends: String,
    /// The status and the status text of who started it.
    pub status: String,
    pub text: String,
}

/// What is known when a flow is judged.
#[derive(Clone, Debug)]
pub struct Moment {
    pub here: Here,
    pub playing: bool,
    /// 0 = Monday.
    pub day: u8,
    pub minute: u16,
    /// The year, the month and the day of the month.
    pub date: (i64, u8, u8),
    pub around: Around,
}

impl Moment {
    pub fn new(here: Here, playing: bool, around: Around, offset: Offset<'_>) -> Self {
        let (day, minute) = local(here.now, offset);
        let date = also::date((here.now + offset(here.now)).div_euclid(DAY_S));
        Moment { here, playing, day, minute, date, around }
    }
}

/// The day of the week (0 = Monday) and the minute of the day at `at`.
pub fn local(at: i64, offset: Offset<'_>) -> (u8, u16) {
    let l = at + offset(at);
    (weekday(l.div_euclid(DAY_S)), (l.rem_euclid(DAY_S) / 60) as u16)
}

/// The weekday of a day counted from 1970-01-01, a Thursday.
fn weekday(day: i64) -> u8 {
    (day + 3).rem_euclid(7) as u8
}

/// The moment a clock of this computer shows `minute` of local day `day`: the first of two (the night the clock goes back);
/// in the hour the clock skips, the moment that hour would have been.
fn moment(day: i64, minute: u16, offset: Offset<'_>) -> i64 {
    let wall = day * DAY_S + i64::from(minute) * 60;
    // The offset before and after any change that night: the earlier moment that shows this time, else the one before the change.
    let (before, after) = (offset(wall - DAY_S), offset(wall + DAY_S));
    let mut found: Vec<i64> = [before, after].iter().map(|o| wall - o).filter(|t| t + offset(*t) == wall).collect();
    found.sort_unstable();
    found.first().copied().unwrap_or(wall - before)
}

impl Start {
    /// The last moment at or before `now` it was due, and the next one after; `None` for what does not go by the clock.
    pub fn due(&self, since: i64, now: i64, offset: Offset<'_>) -> Option<(i64, i64)> {
        match self {
            Start::Every { minutes } => {
                let every = i64::from((*minutes).max(1)) * 60;
                let last = since + (now - since).div_euclid(every) * every;
                Some((last, last + every))
            }
            Start::At { minute, days } => {
                let today = (now + offset(now)).div_euclid(DAY_S);
                let on = |day: i64| days.is_empty() || days.contains(&weekday(day));
                let at = |day: i64| moment(day, *minute, offset);
                let last = (0..=8).map(|back| today + 1 - back).filter(|d| on(*d)).map(at).find(|t| *t <= now)?;
                let next = (0..=9).map(|ahead| today - 1 + ahead).filter(|d| on(*d)).map(at).find(|t| *t > now)?;
                Some((last, next))
            }
            _ => None,
        }
    }

    pub fn by_clock(&self) -> bool {
        matches!(self, Start::At { .. } | Start::Every { .. })
    }

    /// Whether who starts it can be asked over: a friend who is elsewhere.
    pub fn can_invite(&self) -> bool {
        match self {
            Start::Friend { .. } | Start::InviteRequest { .. } | Start::Invited { .. } => true,
            Start::Someone { who, comes } => !comes && *who != Who::Everyone,
            Start::Asked { takes, .. } => *takes == Some(Takes::Friend),
            _ => false,
        }
    }

    /// Whether someone is of it: a friend who starts it, or the one it is asked for.
    pub fn of_someone(&self) -> bool {
        self.who().is_some() || matches!(self, Start::Asked { takes: Some(Takes::Friend), .. })
    }

    /// Whether the person's coming somewhere, or someone's coming to them, starts it: where the person is must be followed.
    pub fn of_a_place(&self) -> bool {
        matches!(self, Start::World | Start::Into { .. } | Start::Someone { .. })
    }

    /// Whether the person's arriving at `location` (`wrld_…:…`) starts it.
    pub fn enters(&self, location: &str) -> bool {
        match self {
            Start::World => true,
            Start::Into { worlds, access } => {
                let (world, instance) = location.split_once(':').unwrap_or((location, ""));
                (worlds.is_empty() || worlds.iter().any(|w| w.id == world)) && (access.is_empty() || access.contains(&orbiters_core::launcher_feed::access(instance).0))
            }
            _ => false,
        }
    }

    /// Whether it starts by ChatGPT's asking.
    pub fn asked(&self) -> bool {
        matches!(self, Start::Asked { .. })
    }

    pub fn who(&self) -> Option<&Who> {
        match self {
            Start::Friend { who, .. } | Start::InviteRequest { who } | Start::Someone { who, .. } | Start::Invited { who } => Some(who),
            _ => None,
        }
    }

    pub fn who_mut(&mut self) -> Option<&mut Who> {
        match self {
            Start::Friend { who, .. } | Start::InviteRequest { who } | Start::Someone { who, .. } | Start::Invited { who } => Some(who),
            _ => None,
        }
    }

    /// "When [Kira] comes online", its values marked ([`marked`]).
    pub fn says(&self) -> String {
        match self {
            Start::Later(_) => tr("When something only a newer N4N0 knows happens").into(),
            Start::Friend { who, when, contains } => {
                let name = marked(&who.says());
                match (when, contains) {
                    (When::Any, Some(words)) => tr!("When the status text of {name} says “{words}”", name = name, words = marked(words)),
                    (when, Some(words)) => tr!("{start} and their status text says “{words}”", start = friend_starts(*when, &name), words = marked(words)),
                    (when, None) => friend_starts(*when, &name),
                }
            }
            Start::InviteRequest { who } => tr!("When {name} asks for an invite", name = marked(&who.says())),
            Start::At { minute, days } => {
                let time = marked(&clock(*minute));
                if days.is_empty() || days.len() == 7 {
                    tr!("Every day at {time}", time = time)
                } else {
                    tr!("{days} at {time}", days = marked(&days_say(days)), time = time)
                }
            }
            Start::Every { minutes } => marked(&every_says(*minutes)),
            Start::World => tr("When I enter another world").into(),
            Start::Into { worlds, access } => {
                let kinds: Vec<&str> = access.iter().map(|a| access_name(*a)).collect();
                let (world, kinds) = (if worlds.is_empty() { "…".to_string() } else { listed(worlds) }, either(&kinds));
                let (world, kinds) = (marked(&world), marked(&kinds));
                match (worlds.is_empty(), access.is_empty()) {
                    (_, true) => tr!("When I enter {worlds}", worlds = world),
                    (true, false) => tr!("When I enter an instance of the kind {kinds}", kinds = kinds),
                    (false, false) => tr!("When I enter {worlds} in an instance of the kind {kinds}", worlds = world, kinds = kinds),
                }
            }
            Start::Someone { who, comes: true } => tr!("When {name} joins my instance", name = marked(&who.says())),
            Start::Someone { who, comes: false } => tr!("When {name} leaves my instance", name = marked(&who.says())),
            Start::MyStatus { to: None } => tr("When my status changes").into(),
            Start::MyStatus { to: Some(status) } => tr!("When my status changes to {status}", status = marked(automations::status_name(*status))),
            Start::Invited { who } => tr!("When {name} invites me", name = marked(&who.says())),
            Start::Press => tr("When I press Run").into(),
            Start::Parameter { name, is } => is.says(&marked(if name.is_empty() { "…" } else { name })),
            Start::Asked { name, .. } => tr!("When ChatGPT asks for “{name}”", name = marked(named(name))),
            Start::Midi { dial, is } => also::midi_says(dial, *is),
            Start::Osc { from, address, is } => osc::start_says(address, from, is),
            Start::Frames(_) | Start::Ping(_) | Start::Freeze { .. } | Start::Silent { .. } | Start::Dropped | Start::Pose { .. } | Start::Said { .. } => self.feel().map(|f| f.says()).unwrap_or_default(),
        }
    }
}

fn friend_starts(when: When, name: &str) -> String {
    use automations::status_name;
    match when {
        When::Online => tr!("When {name} comes online", name = name),
        When::Offline => tr!("When {name} goes offline", name = name),
        When::JoinMe => tr!("When {name} sets their status to {status}", name = name, status = marked(status_name(Status::JoinMe))),
        When::Active => tr!("When {name} sets their status to {status}", name = name, status = marked(status_name(Status::Active))),
        When::AskMe => tr!("When {name} sets their status to {status}", name = name, status = marked(status_name(Status::AskMe))),
        When::Busy => tr!("When {name} sets their status to {status}", name = name, status = marked(status_name(Status::Busy))),
        When::InWorld => tr!("When {name} enters a world I can join", name = name),
        When::Public => tr!("When {name} enters a public instance", name = name),
        When::WithMe => tr!("When {name} joins my instance", name = name),
        When::Any => tr!("When {name} changes status", name = name),
    }
}

/// "Every hour", "Every 45 minutes".
pub fn every_says(minutes: u16) -> String {
    if minutes > 0 && minutes % 60 == 0 {
        tr_n("Every hour", "Every {count} hours", u64::from(minutes / 60))
    } else {
        tr_n("Every minute", "Every {count} minutes", u64::from(minutes))
    }
}

/// "21:05", as the app writes a time of day.
pub fn clock(minute: u16) -> String {
    format!("{}:{:02}", minute / 60 % 24, minute % 60)
}

/// A day's name (0 = Monday).
pub fn day_name(day: u8) -> &'static str {
    match day {
        0 => tr("Monday"),
        1 => tr("Tuesday"),
        2 => tr("Wednesday"),
        3 => tr("Thursday"),
        4 => tr("Friday"),
        5 => tr("Saturday"),
        _ => tr("Sunday"),
    }
}

/// "Monday to Friday", "Friday, Sunday".
pub fn days_say(days: &[u8]) -> String {
    let mut days = days.to_vec();
    days.sort_unstable();
    match days.as_slice() {
        [0, 1, 2, 3, 4] => tr("Monday to Friday").into(),
        [5, 6] => tr("Saturday and Sunday").into(),
        all => all.iter().map(|d| day_name(*d)).collect::<Vec<_>>().join(", "),
    }
}

/// Marks a value inside a sentence, for the page to draw stronger ([`pieces`]): the marks are two control characters no text
/// of the app or of a person's holds.
pub fn marked(value: &str) -> String {
    format!("\u{2}{value}\u{3}")
}

/// A marked sentence in its pieces, each with whether it is drawn strong.
pub fn pieces(sentence: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut depth = 0i32;
    for c in sentence.chars() {
        match c {
            '\u{2}' => depth += 1,
            '\u{3}' => depth -= 1,
            c => match out.last_mut() {
                Some((text, strong)) if *strong == (depth > 0) => text.push(c),
                _ => out.push((c.to_string(), depth > 0)),
            },
        }
    }
    out
}

/// A marked sentence with its marks taken out.
pub fn plain(sentence: &str) -> String {
    sentence.chars().filter(|c| !matches!(c, '\u{2}' | '\u{3}')).collect()
}

/// "Kira", "Kira or Moss", "Kira, Moss or Pip"; past three, "Kira, Moss or 4 others".
/// "Midnight Rooftop or Moon Cafe", and the kinds of instance alike.
pub fn any_of(all: &[Person]) -> String {
    listed(all)
}

pub fn kinds_say(access: &[InstanceAccess]) -> String {
    either(&access.iter().map(|a| access_name(*a)).collect::<Vec<_>>())
}

fn one_of(people: &[Person]) -> String {
    match people {
        [] => tr("a friend").into(),
        [one] => one.name.clone(),
        _ => {
            let (first, last) = split(people);
            match last {
                Ok(name) => tr!("{names} or {name}", names = first, name = name),
                Err(more) => tr_n("{names} or {count} other", "{names} or {count} others", more).replace("{names}", &first),
            }
        }
    }
}

/// "Kira", "Kira and Moss", "Kira, Moss and 4 others".
pub fn all_of(people: &[Person]) -> String {
    match people {
        [] => String::new(),
        [one] => one.name.clone(),
        _ => {
            let (first, last) = split(people);
            match last {
                Ok(name) => tr!("{names} and {name}", names = first, name = name),
                Err(more) => tr_n("{names} and {count} other", "{names} and {count} others", more).replace("{names}", &first),
            }
        }
    }
}

/// "Public", "Public or Friends+", "Public, Friends+ or Friends".
fn either(all: &[&str]) -> String {
    match all {
        [] => String::new(),
        [one] => one.to_string(),
        [first @ .., last] => tr!("{names} or {name}", names = first.join(", "), name = last),
    }
}

/// The names before the last word of a list, and that last: a name, or how many more.
fn split(people: &[Person]) -> (String, Result<&str, u64>) {
    let shown = if people.len() <= 3 { people.len() - 1 } else { 2 };
    let first = automations::names(&people[..shown]);
    if people.len() <= 3 {
        (first, Ok(people[shown].name.as_str()))
    } else {
        (first, Err((people.len() - shown) as u64))
    }
}

impl Check {
    /// Its line on the page, values marked: "my status is [Join me]"; what is not chosen yet is "…".
    pub fn says(&self) -> String {
        let marked = |value: &str| marked(if value.is_empty() { "…" } else { value });
        match self {
            Check::Later(_) => tr("a check of a newer N4N0 holds").into(),
            Check::There(Condition::MyStatus { any_of }) => {
                let list: Vec<&str> = any_of.iter().map(|s| automations::status_name(*s)).collect();
                tr!("my status is {statuses}", statuses = marked(&either(&list)))
            }
            Check::There(Condition::MoreThan { players }) => tr!("more than {n} people are here", n = marked(&players.to_string())),
            Check::There(Condition::FewerThan { players }) => tr!("fewer than {n} people are here", n = marked(&players.to_string())),
            Check::There(Condition::Present { people }) if people.len() > 1 => tr!("{names} are here", names = marked(&all_of(people))),
            Check::There(Condition::Present { people }) => tr!("{name} is here", name = marked(&all_of(people))),
            Check::There(Condition::Absent { people }) if people.len() > 1 => tr!("{names} are not here", names = marked(&all_of(people))),
            Check::There(Condition::Absent { people }) => tr!("{name} is not here", name = marked(&all_of(people))),
            Check::Clock(Clock::Between { from, to }) => tr!("it is between {from} and {to}", from = marked(&clock(*from)), to = marked(&clock(*to))),
            Check::Clock(Clock::Days { days }) => tr!("it is {days}", days = marked(&days_say(days))),
            Check::Clock(Clock::Playing) => tr("VRChat is running").into(),
            Check::Clock(Clock::Date { month, day, year }) => tr!("it is {days}", days = marked(&also::date_says(*month, *day, *year))),
            Check::More(more) => match more {
                More::Friend { not: false } => marked(tr("they are a friend")),
                More::Friend { not: true } => marked(tr("they are not a friend")),
                More::Favourite { group: None, not: false } => marked(tr("they are in my favourites")),
                More::Favourite { group: None, not: true } => marked(tr("they are not in my favourites")),
                More::Favourite { group: Some(g), not: false } => tr!("they are in my favourites “{group}”", group = marked(&g.name)),
                More::Favourite { group: Some(g), not: true } => tr!("they are not in my favourites “{group}”", group = marked(&g.name)),
                More::Theirs { any_of } => {
                    let list: Vec<&str> = any_of.iter().map(|s| automations::status_name(*s)).collect();
                    tr!("their status is {statuses}", statuses = marked(&either(&list)))
                }
                More::TheirText { contains, whole: false } => tr!("their status text says {words}", words = marked(contains.trim())),
                More::TheirText { contains, whole: true } => tr!("their status text is exactly {words}", words = marked(contains.trim())),
                More::MyText { contains, whole: false } => tr!("my status text says {words}", words = marked(contains.trim())),
                More::MyText { contains, whole: true } => tr!("my status text is exactly {words}", words = marked(contains.trim())),
                More::WithMe { not: false } => marked(tr("they are in my instance")),
                More::WithMe { not: true } => marked(tr("they are not in my instance")),
                More::World { worlds, not: false } => tr!("I am in {worlds}", worlds = marked(&listed(worlds))),
                More::World { worlds, not: true } => tr!("I am not in {worlds}", worlds = marked(&listed(worlds))),
                More::Avatar { avatars, not: false } => tr!("I wear {avatars}", avatars = marked(&listed(avatars))),
                More::Avatar { avatars, not: true } => tr!("I do not wear {avatars}", avatars = marked(&listed(avatars))),
                More::Access { any_of } => {
                    let list: Vec<&str> = any_of.iter().map(|a| access_name(*a)).collect();
                    tr!("the instance is {kinds}", kinds = marked(&either(&list)))
                }
                More::Switch { name, on: true } => tr!("the switch {name} is on", name = marked(name)),
                More::Switch { name, on: false } => tr!("the switch {name} is off", name = marked(name)),
                More::Osc { address, is, not, .. } => osc::check_says(address, is, *not),
                More::Frames(_) | More::Ping(_) | More::Silent { .. } | More::Pose { .. } => more.feel().map(|(f, not)| feels::check_says(&f, not)).unwrap_or_default(),
            },
            Check::Or { or } => or.says(),
        }
    }

    fn clock_holds(clock: &Clock, m: &Moment) -> Result<(), Why> {
        match clock {
            Clock::Between { from, to } => {
                let inside = if from <= to { (*from..*to).contains(&m.minute) } else { m.minute >= *from || m.minute < *to };
                inside.then_some(()).ok_or(Why::Hours)
            }
            Clock::Days { days } => days.contains(&m.day).then_some(()).ok_or(Why::Day),
            Clock::Playing => m.playing.then_some(()).ok_or(Why::NotPlaying),
            Clock::Date { month, day, year } => (m.date.1 == *month && m.date.2 == *day && year.is_none_or(|y| m.date.0 == i64::from(y))).then_some(()).ok_or(Why::Day),
        }
    }
}

/// The worlds or avatars of a check, one of which it is; none chosen: nothing.
fn listed(all: &[Person]) -> String {
    if all.is_empty() { String::new() } else { one_of(all) }
}

impl More {
    /// Of the person: where they are and what they wear.
    fn holds(&self, m: &Moment) -> Result<(), Why> {
        let one = |here: &Option<Person>, of: &[Person], not: bool, unknown: Why, other: fn(String) -> Why| match here {
            None => Err(unknown),
            Some(p) if of.iter().any(|o| o.id == p.id) != not => Ok(()),
            Some(p) => Err(other(p.name.clone())),
        };
        match self {
            More::World { worlds, not } => one(&m.around.world, worlds, *not, Why::NoWorld, |name| Why::World { name }),
            More::Avatar { avatars, not } => one(&m.around.avatar, avatars, *not, Why::NoAvatar, |name| Why::Avatar { name }),
            More::Access { any_of } => match m.around.access {
                None => Err(Why::NoWorld),
                Some(a) => any_of.contains(&a).then_some(()).ok_or_else(|| Why::Access { is: a }),
            },
            More::Switch { name, on } => (m.around.switches.contains(name.trim()) == *on).then_some(()).ok_or_else(|| Why::Switch { name: name.trim().to_string(), on: !on }),
            More::MyText { contains, whole } => match &m.around.my_text {
                None => Err(Why::StatusUnknown),
                Some(text) => says(text, contains, *whole).then_some(()).ok_or(Why::MyText),
            },
            More::Osc { from, address, is, not } => osc::holds(&m.around.osc, from, address, is, *not),
            more => more.feel().map_or(Ok(()), |(feel, not)| feels::holds(&m.around.felt, feel, not)),
        }
    }

    /// Of one of those who start it.
    fn holds_for(&self, p: &Person, m: &Moment) -> Result<(), Why> {
        let Some(them) = m.around.them.as_ref() else { return Err(Why::FriendsUnknown) };
        let they = them.get(&p.id).filter(|_| !p.id.is_empty()).cloned().unwrap_or_default();
        let holds = |yes: bool, why: Why| yes.then_some(()).ok_or(why);
        match self {
            More::Friend { not } => holds(they.groups.is_some() != *not, if *not { Why::Friend } else { Why::NotFriend }),
            More::Favourite { group, not } => {
                let is = they.groups.as_ref().is_some_and(|all| group.as_ref().map_or(!all.is_empty(), |g| all.contains(&g.id)));
                holds(is != *not, if *not { Why::Favourite } else { Why::NotFavourite })
            }
            _ if they.groups.is_none() && !matches!(self, More::WithMe { .. }) => Err(Why::NotFriend),
            More::Theirs { any_of } => match they.status {
                None => Err(Why::FriendsUnknown),
                Some(s) => holds(any_of.contains(&s), Why::TheirStatus { is: s }),
            },
            More::TheirText { contains, whole } => holds(says(&they.text, contains, *whole), Why::TheirText),
            More::WithMe { not } => match they.with_me {
                None => Err(Why::PeopleUnknown),
                Some(with) => holds(with != *not, if with { Why::WithMe } else { Why::NotWithMe }),
            },
            _ => Ok(()),
        }
    }
}

/// Whether a status text holds `words`, or is exactly them.
fn says(text: &str, words: &str, whole: bool) -> bool {
    if whole { !words.trim().is_empty() && text.trim() == words.trim() } else { watches::status_contains(text, words) }
}

impl Step {
    /// Its words in a flow's sentence: "tell me in VR".
    pub fn says(&self) -> String {
        match self {
            Step::Later(_) => tr("a block of a newer N4N0").into(),
            // A Mac has no headset.
            Step::Tell { .. } if cfg!(target_os = "macos") => tr("tell me").into(),
            Step::Tell { .. } => tr("tell me in VR").into(),
            Step::Sound { .. } | Step::SoundFile { .. } => tr("play a sound").into(),
            Step::Status { status } => tr!("set my status to {status}", status = automations::status_name(*status)),
            Step::Invite => tr("invite them here").into(),
            Step::Wait { seconds } => tr!("wait {time}", time = lasts(*seconds)),
            Step::State { state } => tr!("put on my state {name}", name = named(&state.name)),
            Step::Avatar { avatar } => tr!("change to the avatar {name}", name = named(&avatar.name)),
            Step::Picture => tr("take a picture").into(),
            Step::Music { music: Music::Pause } => tr("pause the music").into(),
            Step::Music { music: Music::Play } => tr("play the music").into(),
            Step::Music { music: Music::Next } => tr("play the next song").into(),
            Step::Music { music: Music::Previous } => tr("play the previous song").into(),
            Step::Parameter { name, to: 0, turn: true } => tr!("turn off {parameter}", parameter = named(name)),
            Step::Parameter { name, turn: true, .. } => tr!("turn on {parameter}", parameter = named(name)),
            Step::Parameter { name, to, .. } => tr!("set {parameter} to {number}", parameter = named(name), number = number(*to)),
            Step::Switch { name, turn: Turn::On } => tr!("turn on the switch {name}", name = named(name)),
            Step::Switch { name, turn: Turn::Off } => tr!("turn off the switch {name}", name = named(name)),
            Step::Switch { name, turn: Turn::Flip } => tr!("flip the switch {name}", name = named(name)),
            Step::StatusAsked => tr("set my status to the one it names").into(),
            Step::Event { event } => tr!("draft the event {name}", name = named(&event.title)),
            Step::Idea { title, board, .. } => tr!("add the idea {name} to {board}", name = named(title), board = named(&board.name)),
            Step::Update { commission, .. } => tr!("post an update on {commission}", commission = named(&commission.name)),
            Step::Home { world: None } => tr("make the world I am in my home world").into(),
            Step::Home { world: Some(world) } => tr!("make {world} my home world", world = named(&world.name)),
            Step::StatusText { text } => tr!("set my status text to “{text}”", text = named(text)),
            Step::Bio { .. } => tr("change my bio").into(),
            Step::AskInvite { to: None, .. } => tr("ask them for an invite").into(),
            Step::AskInvite { to: Some(p), .. } => tr!("ask {name} for an invite", name = named(&p.name)),
            Step::Answer { text } => tr!("answer “{text}”", text = named(text)),
            Step::Bring { people } => tr!("invite {names} here", names = named(&all_of(people))),
            Step::Discord { hook, .. } => tr!("post to {channel} on Discord", channel = named(&hook.name)),
            Step::Close => tr("close VRChat").into(),
            Step::Until { check, .. } => tr!("wait until {check}", check = plain(&check.says())),
            Step::Loop { how, steps } => walk::loop_says(how, steps),
            Step::If { only_if, steps, otherwise } => walk::if_says(only_if, steps, otherwise),
            Step::Stop => tr("stop repeating").into(),
            Step::Group { name, .. } => tr!("do “{name}”", name = named(name)),
            Step::Osc { to, address, values } => osc::step_says(to, address, values),
        }
    }
}

fn named(name: &str) -> &str {
    if name.trim().is_empty() { "…" } else { name.trim() }
}

/// "45 s", "5 min", "1 h 30 min".
pub fn lasts(seconds: u32) -> String {
    match (seconds / 3_600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => tr!("{count} s", count = s),
        (0, m, 0) => tr!("{count} min", count = m),
        (0, m, s) => format!("{} {}", tr!("{count} min", count = m), tr!("{count} s", count = s)),
        (h, 0, _) => tr!("{count} h", count = h),
        (h, m, _) => format!("{} {}", tr!("{count} h", count = h), tr!("{count} min", count = m)),
    }
}

/// Whether `name` is a parameter a flow may start by or set.
pub fn parameter_ok(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= NAME_MOST && !name.starts_with(OWN_PARAMETERS)
}

/// Why a flow cannot be kept as it is.
pub type Wrong = &'static str;

impl Flow {
    /// A flow being made: off, with nothing done yet.
    pub fn new(start: Start, steps: Vec<Step>) -> Self {
        Flow { kind: 1, id: 0, account: String::new(), name: String::new(), start, only_if: Vec::new(), steps, otherwise: Vec::new(), on: false, since: 0, until: None, once: false, rest: 0, by: SetBy::Me, made_at: 0, stopped: false, ran: 0, last: None }
    }

    /// The switches it looks at or turns, each once.
    pub fn switches(&self) -> Vec<String> {
        let turned = self.all_steps().filter_map(|s| match s { Step::Switch { name, .. } => Some(name), _ => None });
        let asked = self.checks().filter_map(|c| match c { Check::More(More::Switch { name, .. }) => Some(name), _ => None });
        let mut out: Vec<String> = Vec::new();
        for name in turned.chain(asked).map(|n| n.trim()) {
            if !out.iter().any(|o| o == name) {
                out.push(name.to_string());
            }
        }
        out
    }

    /// Everything it may do, when its checks hold and when they do not, with what its steps hold.
    pub fn all_steps(&self) -> impl Iterator<Item = &Step> {
        walk::all(&self.steps).into_iter().chain(walk::all(&self.otherwise))
    }

    /// Every check it asks: what must hold, and what its steps look at.
    pub fn checks(&self) -> impl Iterator<Item = &Check> {
        self.only_if.iter().chain(self.all_steps().flat_map(Step::looks_at)).map(Check::bare)
    }

    /// What the first step of what it does otherwise is numbered: past those of what it does.
    pub fn others_from(&self) -> usize {
        if walk::holds_steps(self) { walk::ALL_MOST } else { STEPS_MOST }
    }

    /// The number the step `n` of `run` is failed under.
    pub fn numbered(&self, run: &Run, n: usize) -> usize {
        if run.otherwise.is_some() { self.others_from() + n } else { n }
    }

    /// The step a failure names.
    pub fn step_at(&self, n: usize) -> Option<&Step> {
        let (list, n) = n.checked_sub(self.others_from()).map_or((&self.steps, n), |n| (&self.otherwise, n));
        walk::all(list).get(n).copied()
    }

    /// The steps a run of it takes.
    pub fn steps_of(&self, run: &Run) -> &[Step] {
        if run.otherwise.is_some() { &self.otherwise } else { &self.steps }
    }

    /// The first kind of program that runs all of it: 1, the first page's flows; 2, with the world, the instance and who starts it;
    /// 3, with what is done to the avatar, switches, waits, "or" and "otherwise"; 4, asked for by ChatGPT, or with something done on
    /// Orbiters; 5, what [`also`] holds; 6, steps that hold others ([`walk`]); 7, OSC ([`osc`]); 8, the person's own blocks ([`mine`]);
    /// 9, what it feels ([`feels`]); 10, a sound of the person's own.
    pub fn needs(&self) -> u32 {
        if self.all_steps().any(|s| matches!(s, Step::SoundFile { .. })) {
            return 10;
        }
        if feels::uses(self) {
            return 9;
        }
        if self.all_steps().any(|s| matches!(s, Step::Group { .. })) {
            return 8;
        }
        if osc::uses(self) {
            return 7;
        }
        if walk::uses(self) {
            return 6;
        }
        if also::uses(self) {
            return 5;
        }
        if self.start.asked() || self.all_steps().any(|s| s.on_orbiters() || *s == Step::StatusAsked) {
            return 4;
        }
        let third = matches!(self.start, Start::Parameter { .. })
            || !self.otherwise.is_empty()
            || self.steps.iter().any(|s| !matches!(s, Step::Tell { .. } | Step::Sound { .. } | Step::Status { .. } | Step::Invite))
            || self.only_if.iter().any(|c| matches!(c, Check::Or { .. } | Check::More(More::Switch { .. })));
        if third {
            return 3;
        }
        let start = matches!(self.start, Start::World | Start::Someone { .. } | Start::MyStatus { .. } | Start::Invited { .. } | Start::Press);
        let blanks = self.steps.iter().any(|s| matches!(s, Step::Tell { text } if text.contains("{world}") || text.contains("{people}")));
        let new = start || blanks || self.rest > 0 || self.only_if.iter().any(|c| matches!(c, Check::More(_)));
        if new { 2 } else { 1 }
    }

    /// Whether this program can run it.
    pub fn known(&self) -> bool {
        self.kind <= KIND && !self.later()
    }

    pub fn live(&self, now: i64) -> bool {
        self.on && self.known() && self.until.is_none_or(|u| u > now)
    }

    /// Its sentence, values and steps marked: "When [Kira] comes online, [tell me in VR]".
    pub fn sentence(&self) -> String {
        match steps_say(&self.steps) {
            Some(what) => tr!("{when}, {what}", when = self.start.says(), what = what),
            None => self.start.says(),
        }
    }

    /// "Otherwise [tell me in VR]"; none when it then does nothing.
    pub fn otherwise_says(&self) -> Option<String> {
        steps_say(&self.otherwise).map(|what| tr!("Otherwise {what}", what = what))
    }

    /// "Only if my status is [Join me] and [Kira] is here"; none without checks.
    pub fn checks_say(&self) -> Option<String> {
        joined(&self.only_if).map(|checks| tr!("Only if {checks}", checks = checks))
    }

    /// Whether the step asks the person each time: an invite, but to someone they named who asked for it; and what someone else
    /// is told of.
    pub fn asks(&self, step: &Step) -> bool {
        match step {
            Step::Invite => !matches!(&self.start, Start::InviteRequest { who: Who::People { .. } }),
            Step::Update { .. } | Step::AskInvite { .. } | Step::Answer { .. } | Step::Bring { .. } | Step::Discord { .. } | Step::Close => true,
            _ => false,
        }
    }

    /// Whether it is turned on by a press alone, never by being finished: others see something of it, or something else than this
    /// computer starts it or takes what it makes, or it opens the microphone, changes the account or closes the game.
    pub fn by_press(&self) -> bool {
        self.seen() || self.start.asked() || self.start.listens() || self.all_steps().any(|s| s.on_orbiters() || matches!(s, Step::Home { .. } | Step::Close))
    }

    /// Whether other people see something of what it does.
    pub fn seen(&self) -> bool {
        self.all_steps().any(Step::seen)
    }

    /// Whether it can be kept, or what is missing.
    pub fn valid(&self) -> Result<(), Wrong> {
        if self.later() {
            return Err(tr("It has a block of a newer N4N0"));
        }
        if !document::left_open(self).is_empty() {
            return Err(tr("It still has something for you to choose"));
        }
        osc::valid(self)?;
        feels::valid(self)?;
        let people_ok = |p: &[Person]| !p.is_empty() && p.len() <= automations::PEOPLE_MOST && p.iter().all(|p| automations::is_user_id(&p.id));
        let days_ok = |d: &[u8]| d.iter().all(|d| *d < 7);
        match self.start.who() {
            Some(Who::People { people }) if !people_ok(people) => return Err(tr("Choose at least one friend")),
            Some(Who::Everyone) if !matches!(self.start, Start::Someone { .. }) => return Err(tr("Choose at least one friend")),
            _ => {}
        }
        match &self.start {
            Start::Friend { contains: Some(words), .. } if watches::cleaned_contains(words).is_none() => return Err(tr("Write the words to look for")),
            Start::At { minute, days } if *minute >= 1440 || !days_ok(days) => return Err(tr("Choose a time")),
            Start::Every { minutes } if *minutes == 0 || *minutes > 1440 => return Err(tr("Choose from 1 minute to 24 hours")),
            Start::Parameter { name, .. } if !parameter_ok(name) => return Err(tr("Choose a parameter")),
            Start::Asked { name, .. } if !asked::name_ok(name) => return Err(tr("Name it, as ChatGPT will see it")),
            Start::Into { worlds, access } if worlds.is_empty() && access.is_empty() => return Err(tr("Choose at least one world")),
            Start::Into { worlds, .. } if worlds.len() > automations::PEOPLE_MOST => return Err(tr("Choose at least one world")),
            Start::Midi { dial, .. } if !dial.ok() => return Err(tr("Press the pad or turn the knob you mean")),
            _ => {}
        }
        if self.steps.is_empty() {
            return Err(tr("Choose what it does"));
        }
        if self.only_if.len() > CHECKS_MOST {
            return Err(tr("A flow holds 8 of each at most"));
        }
        if walk::all(&self.steps).len() > walk::ALL_MOST || walk::all(&self.otherwise).len() > walk::ALL_MOST {
            return Err(tr("A flow holds 60 blocks at most"));
        }
        walk::valid(&self.steps, false, 0)?;
        walk::valid(&self.otherwise, false, 0)?;
        if !self.start.can_invite() && self.all_steps().any(|s| *s == Step::Invite) {
            return Err(tr("An invite needs a friend to start it"));
        }
        for s in self.all_steps() {
            match s {
                Step::Tell { text } if text.chars().count() > TEXT_MOST => return Err(tr("That text is too long")),
                Step::Wait { seconds } if *seconds == 0 || *seconds > WAIT_MOST => return Err(tr("Choose from 1 second to 1 hour")),
                Step::SoundFile { sound } if !own_sound_ok(&sound.id) => return Err(tr("Choose a sound")),
                Step::State { state } if state.id.is_empty() => return Err(tr("Choose a state")),
                Step::Avatar { avatar } if !orbiters_core::vrchat_log::is_vrchat_id(&avatar.id, "avtr_") => return Err(tr("Choose an avatar")),
                Step::Parameter { name, .. } if !parameter_ok(name) => return Err(tr("Choose a parameter")),
                Step::Switch { name, .. } if !switch_ok(name) => return Err(tr("Name the switch")),
                Step::StatusAsked if !matches!(self.start, Start::Asked { takes: Some(Takes::Status), .. }) => return Err(tr("Let ChatGPT name a status, or choose one")),
                Step::Event { event } => event.valid()?,
                Step::Idea { board, title, text } => asked::idea_ok(board, title, text)?,
                Step::Update { commission, text } => asked::update_ok(commission, text)?,
                _ => also::step_ok(&self.start, s)?,
            }
        }
        if matches!(self.start, Start::Asked { takes: Some(Takes::Status), .. }) && !self.all_steps().any(|s| *s == Step::StatusAsked) {
            return Err(tr("Choose “Set the status it names”, or let it name nothing"));
        }
        if [&self.steps, &self.otherwise].iter().any(|s| s.last().is_some_and(Step::waits)) {
            return Err(tr("Choose what comes after the wait"));
        }
        if !self.otherwise.is_empty() && self.only_if.is_empty() {
            return Err(tr("“Otherwise” needs a check"));
        }
        for c in self.checks() {
            if c.of_them() && !self.start.of_someone() {
                return Err(tr("One check is about a friend, and no friend starts this flow"));
            }
            match c {
                Check::More(More::Theirs { any_of }) if any_of.is_empty() => return Err(tr("Choose at least one status")),
                Check::More(More::TheirText { contains, .. } | More::MyText { contains, .. }) if watches::cleaned_contains(contains).is_none() => return Err(tr("Write the words to look for")),
                Check::More(More::World { worlds, .. }) if worlds.is_empty() || worlds.len() > automations::PEOPLE_MOST => return Err(tr("Choose at least one world")),
                Check::More(More::Avatar { avatars, .. }) if avatars.is_empty() || avatars.len() > automations::PEOPLE_MOST => return Err(tr("Choose at least one avatar")),
                Check::More(More::Switch { name, .. }) if !switch_ok(name) => return Err(tr("Name the switch")),
                Check::More(More::Access { any_of }) if any_of.is_empty() => return Err(tr("Choose at least one kind of instance")),
                Check::Clock(Clock::Between { from, to }) if from == to || *from >= 1440 || *to >= 1440 => return Err(tr("Choose two different times")),
                Check::Clock(Clock::Date { month, day, .. }) if !also::day_ok(*month, *day) => return Err(tr("Choose a day")),
                Check::Clock(Clock::Days { days }) if days.is_empty() || !days_ok(days) => return Err(tr("Choose at least one day")),
                _ => {}
            }
        }
        // The rules' own checks of their conditions, asked as a rule that answers someone.
        let conditions: Vec<Condition> = self.checks().filter_map(|c| match c { Check::There(c) => Some(c.clone()), _ => None }).collect();
        if !conditions.is_empty() {
            let from = vec![Person::new("usr_0", "")];
            Rule { id: 0, account: String::new(), trigger: Trigger::InviteRequest { from }, conditions, act: Default::default(), until: None, by: SetBy::Me, made_at: 0, paused: false, last_acted: None, acted: 0 }.valid()?;
        }
        Ok(())
    }

    /// Whether it runs now, with what is known, and for whom of `people`, who started it: those every check about them holds for.
    /// A check that does not hold is said before one that cannot be checked.
    pub fn judge(&self, people: &[Person], m: &Moment) -> (Verdict, Vec<Person>) {
        let mut people = people.to_vec();
        let mut unknown: Option<Why> = None;
        for group in groups(&self.only_if) {
            match held(&group, &mut people, m) {
                Ok(()) => {}
                Err(why) if why.unknown() => drop(unknown.get_or_insert(why)),
                Err(why) => return (Verdict::No(why), Vec::new()),
            }
        }
        let verdict = match (automations::judge_conditions(std::iter::empty(), self.steps.contains(&Step::Invite), &m.here), unknown) {
            (Verdict::Act, Some(why)) => Verdict::Unknown(why),
            (verdict, _) => verdict,
        };
        (verdict, people)
    }

    /// Whether what a run waits for holds now, and for whom of those who started it.
    pub fn come(check: &Check, people: &[Person], m: &Moment) -> Result<Vec<Person>, Why> {
        let mut people = people.to_vec();
        held(&[check.bare()], &mut people, m).map(|()| people)
    }

    /// What a [`Step::Tell`] says for this run: the person's own words with their blanks filled, or what happened.
    pub fn told(text: &str, run: &Run, facts: &Facts) -> String {
        let names = all_of(&run.people);
        let words = text.trim();
        let (time, world) = (facts.time.as_str(), if facts.world.is_empty() { tr("a private world") } else { facts.world.as_str() });
        if !words.is_empty() {
            return also::fill_in(words, run, facts);
        }
        match (&run.cause, run.people.len()) {
            (Cause::Friend { when, contains }, 0 | 1) => watches::says(*when, contains.as_deref(), &names),
            (Cause::Friend { when: When::Any, contains: Some(words) }, _) => tr!("The status text of {names} says “{words}”", names = names, words = words),
            (Cause::Friend { when, .. }, _) => when.says_of_several(&names),
            (Cause::Request { .. }, _) => tr!("{name} asks for an invite", name = names),
            (Cause::Time { .. }, _) => tr!("It is {time}", time = time),
            (Cause::World, _) => tr!("You are in {world}", world = world),
            (Cause::Room { comes: true }, 0 | 1) => When::WithMe.says(&names),
            (Cause::Room { comes: true }, _) => When::WithMe.says_of_several(&names),
            (Cause::Room { comes: false }, 0 | 1) => tr!("{name} left your instance", name = names),
            (Cause::Room { comes: false }, _) => tr!("{names} left your instance", names = names),
            (Cause::Status { status }, _) => tr!("Your status is now {status}", status = automations::status_name(*status)),
            (Cause::Invited { .. }, _) => tr!("{name} invites you to {world}", name = names, world = world),
            (Cause::Press, _) => tr("You pressed Run").into(),
            (Cause::Asked { .. }, _) => tr("ChatGPT asked for this").into(),
            (Cause::Midi { dial, to }, _) => tr!("{parameter} is now {number}", parameter = dial.says(), number = number(*to)),
            (Cause::Osc { address, values }, _) if values.is_empty() => address.clone(),
            (Cause::Osc { address, .. }, _) => tr!("{parameter} is now {number}", parameter = address, number = osc::value_of(run)),
            (Cause::Parameter { name, to }, _) => tr!("{parameter} is now {number}", parameter = name, number = number(*to)),
            (Cause::Feels { feel, value }, _) => feels::told(feel, *value),
        }
    }

    /// The flow an auto-accept rule is, on the page.
    pub fn of_rule(rule: &Rule) -> Flow {
        let last = rule.last_acted.map(|at| Last { at, went: Went::Done });
        Flow {
            id: rule.id,
            account: rule.account.clone(),
            only_if: rule.conditions.iter().cloned().map(Check::There).collect(),
            on: !rule.paused,
            until: rule.until,
            by: rule.by,
            made_at: rule.made_at,
            ran: rule.acted,
            last,
            ..Flow::new(Start::InviteRequest { who: Who::People { people: rule.people().to_vec() } }, vec![Step::Invite])
        }
    }

    /// The rule this flow still is: someone named asks, the rules' own checks, an invite, and nothing else.
    pub fn to_rule(&self) -> Option<Rule> {
        let Start::InviteRequest { who: Who::People { people } } = &self.start else { return None };
        if self.steps != [Step::Invite] || !self.otherwise.is_empty() || self.once || self.rest > 0 || !self.name.trim().is_empty() {
            return None;
        }
        let conditions = self.only_if.iter().map(|c| match c { Check::There(c) => Some(c.clone()), _ => None }).collect::<Option<Vec<_>>>()?;
        Some(Rule { id: self.id, account: self.account.clone(), trigger: Trigger::InviteRequest { from: people.clone() }, conditions, act: Default::default(), until: self.until, by: self.by, made_at: self.made_at, paused: !self.on, last_acted: None, acted: 0 })
    }

    /// The flow a friend alert is, on the page.
    pub fn of_watch(w: &Watch) -> Flow {
        let who = Who::People { people: vec![Person::new(&w.friend, &w.name)] };
        Flow {
            id: w.id,
            account: w.account.clone(),
            on: w.on,
            once: !w.every,
            by: w.by,
            made_at: w.made_at as i64,
            ran: w.fired,
            ..Flow::new(Start::Friend { who, when: w.when, contains: w.contains.clone() }, vec![Step::Tell { text: String::new() }])
        }
    }

    /// The friend alert this flow still is: `(friend, when, words, every time)`: one friend, told in the alert's own words, and
    /// nothing else.
    pub fn to_watch(&self) -> Option<(String, When, Option<String>, bool)> {
        let Start::Friend { who: Who::People { people }, when, contains } = &self.start else { return None };
        let [friend] = people.as_slice() else { return None };
        let told = matches!(self.steps.as_slice(), [Step::Tell { text }] if text.trim().is_empty());
        let contains = contains.as_deref().and_then(watches::cleaned_contains);
        let whole = told && self.only_if.is_empty() && self.until.is_none() && self.rest == 0 && self.name.trim().is_empty() && (*when != When::Any || contains.is_some());
        whole.then(|| (friend.id.clone(), *when, contains, !self.once))
    }
}

/// "my status is [Join me] and [Kira] is here"; none of no checks.
fn joined(checks: &[Check]) -> Option<String> {
    let all = groups(checks).into_iter().map(|group| {
        let mut either = group.into_iter().map(Check::says);
        let first = either.next().unwrap_or_default();
        either.fold(first, |a, b| fill(tr_ctx("checks", "{first} or {second}"), &[("first", &a), ("second", &b)]))
    });
    all.reduce(|a, b| fill(tr_ctx("checks", "{first} and {second}"), &[("first", &a), ("second", &b)]))
}

/// "[wait 5 min], then [tell me in VR]"; none of no steps.
fn steps_say(steps: &[Step]) -> Option<String> {
    steps.iter().map(|s| marked(&s.says())).reduce(|all, next| tr!("{steps}, then {step}", steps = all, step = next))
}

fn switch_ok(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= NAME_MOST
}

/// Whether one of `group` holds; `people` are then those it holds for. Of several that do not, one that cannot be checked is said
/// first: it might have held.
fn held(group: &[&Check], people: &mut Vec<Person>, m: &Moment) -> Result<(), Why> {
    let (mut no, mut cannot) = (None, None);
    for c in group {
        let one = match c {
            Check::There(c) => match automations::judge_conditions(std::iter::once(c), false, &m.here) {
                Verdict::Act => Ok(()),
                Verdict::No(why) | Verdict::Unknown(why) => Err(why),
            },
            Check::Clock(clock) => Check::clock_holds(clock, m),
            Check::More(more) if !more.of_them() => more.holds(m),
            _ => continue,
        };
        match one {
            Ok(()) => return Ok(()),
            Err(w) if w.unknown() => {
                cannot.get_or_insert(w);
            }
            Err(w) => {
                no.get_or_insert(w);
            }
        }
    }
    let of_them: Vec<&More> = group.iter().filter_map(|c| match c { Check::More(m) if m.of_them() => Some(m), _ => None }).collect();
    if of_them.is_empty() {
        return Err(if group.len() > 1 { cannot.or(no) } else { no.or(cannot) }.unwrap_or(Why::NotPlaying));
    }
    let all = std::mem::take(people);
    let mut left = Vec::new();
    for p in &all {
        let mut why = None;
        for more in &of_them {
            match more.holds_for(p, m) {
                Ok(()) => {
                    why = None;
                    break;
                }
                Err(w) => why = Some(w),
            }
        }
        match why {
            None => left.push(p.clone()),
            Some(w) if w.unknown() => {
                cannot.get_or_insert(w);
            }
            Some(w) => {
                no.get_or_insert(w);
            }
        }
    }
    if left.is_empty() {
        *people = all;
        return Err(if group.len() > 1 { cannot.or(no) } else { no.or(cannot) }.unwrap_or(Why::NotFriend));
    }
    *people = left;
    Ok(())
}

/// `words` with each blank that stands in them filled, once: what fills one is never looked at for another.
fn filled(words: &str, blanks: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(words.len());
    let mut rest = words;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match blanks.iter().find(|(blank, _)| rest.starts_with(blank)) {
            Some((blank, value)) => {
                out.push_str(value);
                rest = &rest[blank.len()..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The instance the person is in, as last looked at.
struct InRoom {
    /// `wrld_…:…`; empty: in none since the account is followed.
    place: String,
    /// Since when they are there; with no place yet, since when that is looked at.
    since: i64,
    /// They left it, or who is there is not known just now.
    away: bool,
    /// Everyone else there, by id (by name when the log gives none).
    people: HashMap<String, Person>,
}

/// Where the person is now, everyone there with them.
pub struct Spot<'a> {
    /// `wrld_…:…`.
    pub location: &'a str,
    pub people: &'a [Person],
}

/// Whether someone is a friend, and then whether a favourite.
pub type Known<'a> = &'a dyn Fn(&str) -> Option<bool>;

/// What the engine keeps of a friend between two looks.
struct Seen {
    presence: Presence,
    status: Status,
    whereabouts: Whereabouts,
    text: String,
}

impl Seen {
    fn of(f: &Friend) -> Self {
        Seen { presence: f.presence, status: f.status, whereabouts: f.whereabouts.clone(), text: f.status_text.clone() }
    }

    fn same(&self, f: &Friend) -> bool {
        self.presence == f.presence && self.status == f.status && self.whereabouts == f.whereabouts && self.text == f.status_text
    }
}

/// Whether `f`, who was `was`, just came to what a flow waits for. The person's own move into their friend's instance is not
/// their friend joining them.
fn came(when: When, contains: Option<&str>, was: &Seen, f: &Friend, mine_was: Option<&str>, mine: Option<&str>) -> bool {
    if when == When::Any && contains.is_none() {
        let on = was.presence != Presence::Offline && f.presence != Presence::Offline;
        return on && was.status != f.status;
    }
    if when == When::WithMe && mine_was != mine {
        return false;
    }
    let words = |text: &str| contains.is_none_or(|w| watches::status_contains(text, w));
    let held = when.holds_at(was.presence, was.status, &was.whereabouts, mine_was) && words(&was.text);
    !held && when.holds(f, mine) && words(&f.status_text)
}

/// Whether a run may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit {
    Go,
    /// Too many runs in a minute: the flow is to stop itself.
    Stop,
}

/// What a flow does that can start another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    Status(Status),
    Parameter(String),
    /// A message sent to this OSC address, wherever it went.
    Osc(String),
}

/// `name` without what VRCFury puts before it, another number at every upload.
pub fn plain_name(name: &str) -> &str {
    let rest = name.strip_prefix("VF").and_then(|r| r.split_once('_')); // i18n: not shown (a prefix)
    match rest {
        Some((n, rest)) if !n.is_empty() && !rest.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => name,
    }
}

/// What the flows of one account need between two looks; empty, and holding nothing, while no flow needs it.
#[derive(Default)]
pub struct Engine {
    /// The VRChat account signed in; empty: none.
    account: String,
    /// Since when it is, or none is: what a flow of its own would have run at before that is not made up.
    signed: i64,
    seen: HashMap<String, Seen>,
    mine: Option<String>,
    /// The friends list is not followed since then: longer than [`LATE_S`], and what it says next is where it starts afresh.
    away: Option<i64>,
    /// The clock was last looked at then.
    checked: Option<i64>,
    /// Who started which flow last, and when.
    last: HashMap<(u64, String), i64>,
    /// The runs that count against [`RUNS_MOST`].
    runs: HashMap<u64, VecDeque<i64>>,
    /// The requests sent to VRChat.
    requests: VecDeque<i64>,
    room: Option<InRoom>,
    /// Who is gone from the instance since when, not said yet ([`LEFT_S`]).
    leaving: Vec<(Person, i64)>,
    /// The person's own status as last seen.
    status: Option<Status>,
    /// What flows did that can start others: what, by whose doing, when.
    made: Vec<(Made, Vec<u64>, i64)>,
    /// The parameters flows start by, by their plain names, as the avatar last said them, and until when what it says is how it is
    /// (Unix seconds).
    parameters: HashMap<String, Option<i64>>,
    loads: i64,
    /// Whether [`Self::said`] was not asked yet of one listened to since.
    unsaid: bool,
    /// When an avatar was last seen to load.
    loaded: Option<i64>,
    sides: osc::Sides,
    osc: osc::Said,
    /// The pads and knobs flows start by, as they were last heard.
    dials: HashMap<Dial, Option<(i64, i64)>>,
    /// When the flows that keep still between two runs last ran.
    rests: HashMap<u64, i64>,
}

impl Engine {
    /// Other flows, with `account` signed in or none: nothing of those before is kept, but how much VRChat was asked.
    pub fn account(&mut self, account: Option<&str>) {
        let requests = std::mem::take(&mut self.requests);
        *self = Engine { account: account.unwrap_or_default().to_string(), requests, ..Engine::default() };
    }

    /// The same flows, and `account` signed in or none is now: what was seen of the account before is forgotten, what the flows that need none
    /// go by stays. Whether it is another.
    pub fn signed(&mut self, account: Option<&str>, now: i64) -> bool {
        let other = self.account != account.unwrap_or_default();
        if other {
            (self.account, self.signed) = (account.unwrap_or_default().to_string(), now);
            (self.seen, self.mine, self.away) = Default::default();
            (self.room, self.leaving, self.status) = Default::default();
        }
        other
    }

    /// The friends list stopped being followed at `at` (the connection is down, or the computer slept from then).
    pub fn away(&mut self, at: i64) {
        self.away = Some(self.away.map_or(at, |was| was.min(at)));
    }

    /// The friends list as it is now, followed: the flows it starts, in the flows' order; friends who come together start one
    /// run together. The first look only takes note.
    pub fn look(&mut self, flows: &[Flow], friends: &[Friend], mine: Option<&str>, now: i64) -> Vec<Run> {
        let wanted: Vec<&Flow> = flows.iter().filter(|f| f.live(now) && f.runs_for(&self.account) && matches!(f.start, Start::Friend { .. })).collect();
        if wanted.is_empty() {
            self.seen = HashMap::new();
            self.mine = None;
            return Vec::new();
        }
        let afresh = self.away.take().is_some_and(|since| now - since > LATE_S || now < since);
        // (Someone of whom only that they are a friend is known: as they were, until more is.)
        let friends = || friends.iter().filter(|f| !f.only_listed);
        let mine_was = std::mem::replace(&mut self.mine, mine.map(str::to_string));
        let mut out: Vec<Run> = Vec::new();
        if !afresh {
            // Only who changed, or everyone when the person moved themselves.
            let changed: Vec<(&Friend, &Seen)> = friends()
                .filter_map(|f| self.seen.get(&f.id).filter(|was| !was.same(f)).map(|was| (f, was)))
                .filter(|(f, _)| !orbiters_core::service_accounts::is_service(&f.id))
                .collect();
            for flow in wanted.iter().filter(|_| !changed.is_empty()) {
                let Start::Friend { who, when, contains } = &flow.start else { continue };
                let people: Vec<Person> = changed
                    .iter()
                    .filter(|(f, was)| who.is(&f.id, Some(!f.favourite_groups.is_empty())) && came(*when, contains.as_deref(), was, f, mine_was.as_deref(), mine))
                    .map(|(f, _)| Person::new(&f.id, &f.name))
                    .collect();
                if !people.is_empty() {
                    out.push(Run::new(flow.id, now, people, Cause::Friend { when: *when, contains: contains.clone() }));
                }
            }
        }
        for f in friends() {
            if self.seen.get(&f.id).is_none_or(|was| !was.same(f)) {
                self.seen.insert(f.id.clone(), Seen::of(f));
            }
        }
        self.steady(out, now)
    }

    /// The same person flickering starts a flow once.
    fn steady(&self, mut runs: Vec<Run>, now: i64) -> Vec<Run> {
        for run in &mut runs {
            let (last, id) = (&self.last, run.flow);
            run.people.retain(|p| last.get(&(id, p.id.clone())).is_none_or(|at| (now - at).abs() >= AGAIN_S));
        }
        runs.retain(|r| !r.people.is_empty());
        runs
    }

    /// The flows that are on and may run with the account there is.
    fn on<'f>(&self, flows: &'f [Flow], now: i64) -> Vec<&'f Flow> {
        flows.iter().filter(|f| f.live(now) && f.runs_for(&self.account)).collect()
    }

    /// Where the person is now (none: between two worlds, out of the game, or who is there is not known): the flows their arriving
    /// there, or someone joining them, starts. Who leaves is told by [`Self::left`]. The first look only takes note.
    pub fn room(&mut self, flows: &[Flow], place: Option<Spot<'_>>, known: Known<'_>, now: i64) -> Vec<Run> {
        let wanted: Vec<&Flow> = self.on(flows, now).into_iter().filter(|f| f.start.of_a_place()).collect();
        if wanted.is_empty() {
            (self.room, self.leaving) = (None, Vec::new());
            return Vec::new();
        }
        let Some(place) = place else {
            let room = self.room.get_or_insert_with(|| InRoom { place: String::new(), since: now, away: true, people: HashMap::new() });
            (room.away, room.people) = (true, HashMap::new());
            self.leaving.clear();
            return Vec::new();
        };
        let key = |p: &Person| if p.id.is_empty() { p.name.clone() } else { p.id.clone() };
        let people: HashMap<String, Person> = place.people.iter().filter(|p| p.id != self.account).map(|p| (key(p), p.clone())).collect();
        let there = InRoom { place: place.location.to_string(), since: now, away: false, people };
        let Some(was) = self.room.as_mut() else {
            self.room = Some(there);
            return Vec::new();
        };
        if was.away || was.place != there.place {
            let known_already = was.place.is_empty() && (now - was.since).abs() < FIRST_S;
            let another = was.place != there.place && !known_already;
            *was = there;
            self.leaving.clear();
            return wanted.iter().filter(|f| another && f.start.enters(place.location)).map(|f| Run::new(f.id, now, Vec::new(), Cause::World)).collect();
        }
        // Back before it was said that they left: nothing happened.
        let back: Vec<String> = self.leaving.iter().map(|(p, _)| key(p)).filter(|k| there.people.contains_key(k)).collect();
        self.leaving.retain(|(p, _)| !back.contains(&key(p)));
        self.leaving.extend(was.people.iter().filter(|(k, _)| !there.people.contains_key(*k)).map(|(_, p)| (p.clone(), now)));
        let mut came: Vec<Person> = there.people.iter().filter(|(k, _)| !was.people.contains_key(*k) && !back.contains(k)).map(|(_, p)| p.clone()).collect();
        came.sort_by(|a, b| a.name.cmp(&b.name));
        was.people = there.people;
        if (now - was.since).abs() < SETTLE_S {
            return Vec::new();
        }
        self.steady(someone(&wanted, &came, true, known, now), now)
    }

    /// Who is gone long enough to have left: the flows that starts.
    pub fn left(&mut self, flows: &[Flow], known: Known<'_>, now: i64) -> Vec<Run> {
        let (mut gone, still): (Vec<_>, Vec<_>) = std::mem::take(&mut self.leaving).into_iter().partition(|(_, at)| (now - at).abs() >= LEFT_S);
        self.leaving = still;
        gone.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        let gone: Vec<Person> = gone.into_iter().map(|(p, _)| p).collect();
        let wanted = self.on(flows, now);
        self.steady(someone(&wanted, &gone, false, known, now), now)
    }

    /// The person's own status now (none: not known, or offline): the flows its changing starts. What a flow set starts others, but
    /// never itself, and at most [`CHAIN_MOST`] in a row. The first look only takes note, and so does one after a long time away.
    pub fn status(&mut self, flows: &[Flow], status: Option<Status>, now: i64) -> Vec<Run> {
        let wanted: Vec<&Flow> = self.on(flows, now).into_iter().filter(|f| matches!(f.start, Start::MyStatus { .. })).collect();
        if wanted.is_empty() {
            self.status = None;
            self.made.retain(|(m, ..)| !matches!(m, Made::Status(_)));
            return Vec::new();
        }
        let Some(status) = status.filter(|s| *s != Status::Offline) else { return Vec::new() };
        let afresh = self.away.is_some_and(|since| now - since > LATE_S || now < since);
        let was = self.status.replace(status);
        if afresh || was.is_none_or(|was| was == status) {
            return Vec::new();
        }
        let runs = wanted
            .iter()
            .filter(|f| matches!(f.start, Start::MyStatus { to } if to.is_none_or(|to| to == status)))
            .map(|f| Run::new(f.id, now, Vec::new(), Cause::Status { status }))
            .collect();
        self.after(&Made::Status(status), runs, now)
    }

    /// `runs`, started by `made`: when a flow did it, those that go on from there, but never that flow itself.
    fn after(&mut self, made: &Made, runs: Vec<Run>, now: i64) -> Vec<Run> {
        self.after_any(|m| m == made, runs, now)
    }

    /// The same, started by whatever `made` says it may have been.
    fn after_any(&mut self, made: impl Fn(&Made) -> bool, mut runs: Vec<Run>, now: i64) -> Vec<Run> {
        self.made.retain(|(_, _, at)| (now - at).abs() < MADE_S);
        let chain = self.made.iter().rev().find(|(m, ..)| made(m)).map(|(_, chain, _)| chain.clone()).unwrap_or_default();
        runs.retain_mut(|r| {
            r.chain = chain.clone();
            chain.len() < CHAIN_MOST && !chain.contains(&r.flow)
        });
        runs
    }

    /// The parameters to listen to, for the flows as they are now. Whether there is any.
    pub fn listens(&mut self, flows: &[Flow], now: i64) -> bool {
        self.sides.keep(flows);
        let wanted: HashSet<&str> = self.on(flows, now).into_iter().filter_map(|f| match &f.start { Start::Parameter { name, .. } => Some(plain_name(name)), _ => None }).collect();
        if wanted.is_empty() {
            (self.parameters, self.unsaid) = (HashMap::new(), false);
            return false;
        }
        if self.parameters.is_empty() {
            self.loads = now + LOADS_S;
        }
        self.parameters.retain(|name, _| wanted.contains(name.as_str()));
        for name in wanted {
            if !self.parameters.contains_key(name) {
                self.parameters.insert(name.to_string(), None);
                self.unsaid = true;
            }
        }
        true
    }

    /// Whether how one of them is now is not known yet: [`Self::said`] tells it.
    pub fn asks_parameters(&self) -> bool {
        self.unsaid
    }

    /// How the avatar's parameters are: of those listened to and not heard yet, so that the first change is seen as one.
    pub fn said<'a>(&mut self, all: impl IntoIterator<Item = (&'a str, i64)>) {
        self.unsaid = false;
        for (name, to) in all {
            if let Some(kept @ None) = self.parameters.get_mut(plain_name(name)) {
                *kept = Some(to);
            }
        }
    }

    /// Another avatar, or the same one again: it says all of its parameters now.
    pub fn avatar_loads(&mut self, now: i64) {
        self.loads = now + LOADS_S;
        (self.loaded, self.unsaid) = (Some(now), false);
        self.parameters.values_mut().for_each(|v| *v = None);
        self.sides.forget();
        self.osc_avatar();
    }

    /// Whether a flow starts by the parameter `name`.
    pub fn listens_to(&self, name: &str) -> bool {
        self.parameters.contains_key(plain_name(name))
    }

    /// The avatar's parameter `name` is now `to`: the flows it starts.
    pub fn parameter(&mut self, flows: &[Flow], name: &str, to: i64, now: i64) -> Vec<Run> {
        let name = plain_name(name);
        let Some(kept) = self.parameters.get_mut(name) else { return Vec::new() };
        let was = kept.replace(to);
        let loads = now < self.loads && self.loads - now <= LOADS_S;
        let first = was.is_none() && self.loaded.is_some_and(|at| (0..FIRST_SAID_S).contains(&(now - at)));
        if loads || first {
            return Vec::new();
        }
        let mut runs = Vec::new();
        for f in self.on(flows, now) {
            if matches!(&f.start, Start::Parameter { name: n, is } if plain_name(n) == name && self.sides.came(f.id, name, *is, was, to)) {
                runs.push(Run::new(f.id, now, Vec::new(), Cause::Parameter { name: name.to_string(), to }));
            }
        }
        if runs.is_empty() { runs } else { self.after(&Made::Parameter(name.to_string()), runs, now) }
    }

    /// The MIDI devices to listen to, for the flows as they are now.
    pub fn devices(&mut self, flows: &[Flow], now: i64) -> std::collections::BTreeSet<String> {
        let wanted: HashSet<&Dial> = self.on(flows, now).into_iter().filter_map(|f| match &f.start { Start::Midi { dial, .. } => Some(dial), _ => None }).collect();
        self.dials.retain(|d, _| wanted.contains(d));
        for d in &wanted {
            if !self.dials.contains_key(*d) {
                self.dials.insert((*d).clone(), None);
            }
        }
        wanted.into_iter().map(|d| d.device.clone()).collect()
    }

    /// Something of the MIDI device `device` moved: the flows it starts.
    pub fn moved(&mut self, flows: &[Flow], device: &str, moved: Moved, now: i64) -> Vec<Run> {
        let dial = Dial { device: device.to_string(), channel: moved.channel, what: moved.what };
        let Some(kept) = self.dials.get_mut(&dial) else { return Vec::new() };
        let to = i64::from(moved.value) * ONE;
        let was = kept.replace((to, now));
        // A knob being turned changes many times a second: that is one change.
        let turning = was.is_some_and(|(_, at)| now - at < STILL_S);
        let was = was.map(|w| w.0);
        self.on(flows, now)
            .into_iter()
            .filter(|f| matches!(&f.start, Start::Midi { dial: d, is } if *d == dial && is.came(was, to) && !(turning && *is == Goes::Changes)))
            .map(|f| Run::new(f.id, now, Vec::new(), Cause::Midi { dial: dial.clone(), to }))
            .collect()
    }

    /// `run` is about to do `made`.
    pub fn makes(&mut self, run: &Run, made: Made, now: i64) {
        self.made.retain(|(_, _, at)| (now - at).abs() < MADE_S);
        let mut chain = run.chain.clone();
        chain.push(run.flow);
        self.made.push((made, chain, now));
    }

    /// Whether `flow` keeps still: it ran less than its [`Flow::rest`] ago.
    pub fn resting(&self, flow: &Flow, now: i64) -> bool {
        let last = self.rests.get(&flow.id).copied().or_else(|| flow.last.as_ref().filter(|l| matches!(l.went, Went::Done | Went::Otherwise { .. })).map(|l| l.at));
        flow.rest > 0 && last.is_some_and(|at| (0..i64::from(flow.rest)).contains(&(now - at)))
    }

    /// The flows an invite from `from` to `world` starts, in the flows' order.
    pub fn invited(&self, flows: &[Flow], id: &str, from: &Person, favourite: bool, world: &str, now: i64) -> Vec<Run> {
        self.on(flows, now)
            .into_iter()
            .filter(|f| matches!(&f.start, Start::Invited { who } if who.is(&from.id, Some(favourite))))
            .map(|f| Run::new(f.id, now, vec![from.clone()], Cause::Invited { id: id.to_string(), world: world.to_string() }))
            .collect()
    }

    /// The flows an invite request of `from` starts, in the flows' order.
    pub fn request(&self, flows: &[Flow], id: &str, from: &Person, favourite: bool, now: i64) -> Vec<Run> {
        self.on(flows, now)
            .into_iter()
            .filter(|f| matches!(&f.start, Start::InviteRequest { who } if who.is(&from.id, Some(favourite))))
            .map(|f| Run::new(f.id, now, vec![from.clone()], Cause::Request { id: id.to_string() }))
            .collect()
    }

    /// The flows whose time has come since the clock was last looked at, and those whose time passed too long ago (they are
    /// only written down): `(flow, when it was due)`. The first look only takes note, so does one after the clock was set back.
    pub fn clock(&mut self, flows: &[Flow], now: i64, offset: Offset<'_>) -> (Vec<Run>, Vec<(u64, i64)>) {
        let wanted: Vec<&Flow> = self.on(flows, now).into_iter().filter(|f| f.start.by_clock()).collect();
        if wanted.is_empty() {
            self.checked = None;
            return Default::default();
        }
        let Some(from) = self.checked.replace(now).filter(|c| *c <= now) else { return Default::default() };
        let (mut runs, mut missed) = (Vec::new(), Vec::new());
        for f in wanted {
            let Some((due, _)) = f.start.due(f.since, now, offset) else { continue };
            // Nothing from before it was turned on, or before its account signed in; nothing already looked at.
            if due <= from || due <= f.since || (due <= self.signed && f.needs_vrchat()) {
                continue;
            }
            if now - due > LATE_S {
                if matches!(f.start, Start::At { .. }) {
                    missed.push((f.id, due));
                }
            } else {
                runs.push(Run::new(f.id, now, Vec::new(), Cause::Time { due }));
            }
        }
        (runs, missed)
    }

    /// When the clock is next to be looked at; none: no flow that is on goes by it.
    pub fn next(&self, flows: &[Flow], now: i64, offset: Offset<'_>) -> Option<i64> {
        self.on(flows, now).into_iter().filter_map(|f| f.start.due(f.since, now, offset)).map(|(_, next)| next).min()
    }

    /// When who is gone is next to be looked at; none: nobody is.
    pub fn next_left(&self) -> Option<i64> {
        self.leaving.iter().map(|(_, at)| at + LEFT_S).min()
    }

    /// Counts a run that is about to go. Friends each starting it for the first time in a minute never stop a flow; the same
    /// ones over and over do.
    pub fn admit(&mut self, run: &Run) -> Admit {
        let now = run.at;
        self.rests.insert(run.flow, now);
        self.last.retain(|_, at| (now - *at).abs() < RUNS_WITHIN_S);
        let mut again = run.people.is_empty();
        for p in &run.people {
            again |= self.last.insert((run.flow, p.id.clone()), now).is_some();
        }
        if !again {
            return Admit::Go;
        }
        let runs = self.runs.entry(run.flow).or_default();
        runs.retain(|at| (now - at).abs() < RUNS_WITHIN_S);
        runs.push_back(now);
        if runs.len() > RUNS_MOST {
            self.runs.remove(&run.flow);
            return Admit::Stop;
        }
        Admit::Go
    }

    /// Whether VRChat may be asked something more now, for any flow; counted when it may.
    pub fn may_ask_vrchat(&mut self, now: i64) -> bool {
        self.requests.retain(|at| (now - at).abs() < REQUESTS_WITHIN_S);
        let may = self.requests.len() < REQUESTS_MOST;
        if may {
            self.requests.push_back(now);
        }
        may
    }

    /// As if where the person is, and their avatar, had been followed `seconds` longer (tests).
    #[doc(hidden)]
    pub fn earlier(&mut self, seconds: i64) {
        if let Some(room) = self.room.as_mut() {
            room.since -= seconds;
        }
        self.loads -= seconds;
    }

    /// Whether it keeps who is in the person's instance.
    pub fn follows_room(&self) -> bool {
        self.room.is_some()
    }

    /// Whether it holds anything at all (at rest it does not).
    pub fn at_rest(&self) -> bool {
        self.seen.is_empty() && self.checked.is_none() && self.mine.is_none() && self.room.is_none() && self.leaving.is_empty() && self.status.is_none() && self.parameters.is_empty() && self.dials.is_empty() && self.osc.is_empty()
    }
}

/// The flows `people` joining the instance (`comes`) or leaving it start.
fn someone(flows: &[&Flow], people: &[Person], comes: bool, known: Known<'_>, now: i64) -> Vec<Run> {
    if people.is_empty() {
        return Vec::new();
    }
    let known: Vec<Option<bool>> = people.iter().map(|p| known(&p.id).filter(|_| !p.id.is_empty())).collect();
    flows
        .iter()
        .filter_map(|f| match &f.start {
            Start::Someone { who, comes: c } if *c == comes => {
                let people: Vec<Person> = people.iter().zip(&known).filter(|(p, friend)| who.is(&p.id, **friend)).map(|(p, _)| p.clone()).collect();
                (!people.is_empty()).then(|| Run::new(f.id, now, people, Cause::Room { comes }))
            }
            _ => None,
        })
        .collect()
}

/// A store's rows read: the flows this program knows, and the names of those a newer one wrote.
pub fn read(rows: &[(u64, String)]) -> (Vec<Flow>, Vec<(u64, String)>) {
    let (mut known, mut newer) = (Vec::new(), Vec::new());
    for (id, json) in rows {
        match form::read(json) {
            Some(f) if f.known() => known.push(Flow { id: *id, ..f }),
            _ => {
                let name = serde_json::from_str::<serde_json::Value>(json).ok().and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string));
                newer.push((*id, name.unwrap_or_default()));
            }
        }
    }
    (known, newer)
}

/// Whether two people lists name the same people.
pub fn same_people(a: &[Person], b: &[Person]) -> bool {
    let ids = |p: &[Person]| p.iter().map(|p| p.id.clone()).collect::<HashSet<_>>();
    ids(a) == ids(b)
}

#[cfg(test)]
#[path = "flows_tests.rs"]
mod tests;
