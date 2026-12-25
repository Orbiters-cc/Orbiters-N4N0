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

use crate::automations::{self, Condition, Here, Person, Rule, SetBy, Trigger, Verdict, Why};
use crate::watches::{self, Watch, When};
use orbiters_core::launcher::{Friend, Presence, Status, Whereabouts};
use orbiters_i18n::{fill, tr, tr_ctx, tr_n};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

/// The newest kind of flow this program knows; one of a later kind is kept and shown, never run or written over.
pub const KIND: u32 = 1;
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
}

impl Who {
    pub fn people(&self) -> &[Person] {
        match self {
            Who::People { people } => people,
            _ => &[],
        }
    }

    fn is(&self, id: &str, favourite: bool) -> bool {
        match self {
            Who::Anyone => true,
            Who::Favourites => favourite,
            Who::People { people } => people.iter().any(|p| p.id == id),
        }
    }

    /// "any favourite friend", "Kira or Moss".
    pub fn says(&self) -> String {
        match self {
            Who::Anyone => tr("any friend").into(),
            Who::Favourites => tr("any favourite friend").into(),
            Who::People { people } => one_of(people),
        }
    }
}

/// What starts a flow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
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
}

/// What must hold for a flow to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Check {
    There(Condition),
    Clock(Clock),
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
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Step {
    /// Told in the headset and by this computer's notification; no words: what happened. `{friend}` and `{time}` are filled in.
    Tell {
        #[serde(default)]
        text: String,
    },
    Sound { sound: Sound },
    /// The account's VRChat status.
    Status { status: Status },
    /// The people who started it invited into the account's instance.
    Invite,
}

impl Step {
    /// Whether other people see it.
    pub fn seen(&self) -> bool {
        matches!(self, Step::Status { .. } | Step::Invite)
    }
}

/// One flow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    /// [`KIND`] of the program that wrote it.
    #[serde(default = "first_kind")]
    pub kind: u32,
    pub id: u64,
    /// The VRChat account it belongs to (`usr_…`): it runs only for that account.
    pub account: String,
    /// The person's name for it; empty: its sentence.
    #[serde(default)]
    pub name: String,
    pub start: Start,
    #[serde(default)]
    pub only_if: Vec<Check>,
    pub steps: Vec<Step>,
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
    /// Its checks did not hold, or could not be checked.
    NotRun { why: Why },
    /// The step numbered `step` (from 0) failed; those after it did not run.
    Failed { step: usize, text: String },
    /// A time it missed (Unix seconds): the computer slept or its clock was set.
    Missed { due: i64 },
    /// It asked; the answer was no, or none came.
    Refused,
    Unanswered,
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
}

/// A flow started: by whom and by what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub flow: u64,
    pub at: i64,
    pub people: Vec<Person>,
    pub cause: Cause,
}

impl Run {
    /// What makes the answer to an invite request one: the request and the flow. Empty for what started otherwise.
    pub fn key(&self) -> String {
        match &self.cause {
            Cause::Request { id } => format!("{id}/{}", self.flow),
            _ => String::new(),
        }
    }
}

/// What is known when a flow is judged.
#[derive(Clone, Debug)]
pub struct Moment {
    pub here: Here,
    pub playing: bool,
    /// 0 = Monday.
    pub day: u8,
    pub minute: u16,
}

impl Moment {
    pub fn new(here: Here, playing: bool, offset: Offset<'_>) -> Self {
        let (day, minute) = local(here.now, offset);
        Moment { here, playing, day, minute }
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

    pub fn who(&self) -> Option<&Who> {
        match self {
            Start::Friend { who, .. } | Start::InviteRequest { who } => Some(who),
            _ => None,
        }
    }

    pub fn who_mut(&mut self) -> Option<&mut Who> {
        match self {
            Start::Friend { who, .. } | Start::InviteRequest { who } => Some(who),
            _ => None,
        }
    }

    /// "When [Kira] comes online", its values marked ([`marked`]).
    pub fn says(&self) -> String {
        match self {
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
            Check::There(Condition::MyStatus { any_of }) => {
                let list: Vec<&str> = any_of.iter().map(|s| automations::status_name(*s)).collect();
                tr!("my status is {statuses}", statuses = marked(&list.join(", ")))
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
        }
    }
}

impl Step {
    /// Its words in a flow's sentence: "tell me in VR".
    pub fn says(&self) -> String {
        match self {
            // A Mac has no headset.
            Step::Tell { .. } if cfg!(target_os = "macos") => tr("tell me").into(),
            Step::Tell { .. } => tr("tell me in VR").into(),
            Step::Sound { .. } => tr("play a sound").into(),
            Step::Status { status } => tr!("set my status to {status}", status = automations::status_name(*status)),
            Step::Invite => tr("invite them here").into(),
        }
    }
}

/// Why a flow cannot be kept as it is.
pub type Wrong = &'static str;

impl Flow {
    /// A flow being made: off, with nothing done yet.
    pub fn new(start: Start, steps: Vec<Step>) -> Self {
        Flow { kind: KIND, id: 0, account: String::new(), name: String::new(), start, only_if: Vec::new(), steps, on: false, since: 0, until: None, once: false, by: SetBy::Me, made_at: 0, stopped: false, ran: 0, last: None }
    }

    /// Whether this program can run it.
    pub fn known(&self) -> bool {
        self.kind <= KIND
    }

    pub fn live(&self, now: i64) -> bool {
        self.on && self.known() && self.until.is_none_or(|u| u > now)
    }

    /// Its sentence, values and steps marked: "When [Kira] comes online, [tell me in VR]".
    pub fn sentence(&self) -> String {
        let mut steps = self.steps.iter().map(|s| marked(&s.says()));
        let Some(first) = steps.next() else { return self.start.says() };
        let what = steps.fold(first, |all, next| tr!("{steps}, then {step}", steps = all, step = next));
        tr!("{when}, {what}", when = self.start.says(), what = what)
    }

    /// "Only if my status is [Join me] and [Kira] is here"; none without checks.
    pub fn checks_say(&self) -> Option<String> {
        let mut all = self.only_if.iter().map(Check::says);
        let first = all.next()?;
        Some(tr!("Only if {checks}", checks = all.fold(first, |a, b| fill(tr_ctx("checks", "{first} and {second}"), &[("first", &a), ("second", &b)]))))
    }

    /// Whether the step asks the person each time: an invite, but to someone they named who asked for it.
    pub fn asks(&self, step: &Step) -> bool {
        matches!(step, Step::Invite) && !matches!(&self.start, Start::InviteRequest { who: Who::People { .. } })
    }

    /// Whether other people see something of what it does: it is then turned on by a press, never by being finished.
    pub fn seen(&self) -> bool {
        self.steps.iter().any(Step::seen)
    }

    /// Whether it can be kept, or what is missing.
    pub fn valid(&self) -> Result<(), Wrong> {
        let people_ok = |p: &[Person]| !p.is_empty() && p.len() <= automations::PEOPLE_MOST && p.iter().all(|p| automations::is_user_id(&p.id));
        let days_ok = |d: &[u8]| d.iter().all(|d| *d < 7);
        if let Some(Who::People { people }) = self.start.who() {
            if !people_ok(people) {
                return Err(tr("Choose at least one friend"));
            }
        }
        match &self.start {
            Start::Friend { contains: Some(words), .. } if watches::cleaned_contains(words).is_none() => return Err(tr("Write the words to look for")),
            Start::At { minute, days } if *minute >= 1440 || !days_ok(days) => return Err(tr("Choose a time")),
            Start::Every { minutes } if *minutes == 0 || *minutes > 1440 => return Err(tr("Choose from 1 minute to 24 hours")),
            _ => {}
        }
        if self.steps.is_empty() {
            return Err(tr("Choose what it does"));
        }
        if self.steps.len() > STEPS_MOST || self.only_if.len() > CHECKS_MOST {
            return Err(tr("A flow holds 8 of each at most"));
        }
        if self.start.who().is_none() && self.steps.contains(&Step::Invite) {
            return Err(tr("An invite needs a friend to start it"));
        }
        if self.steps.iter().any(|s| matches!(s, Step::Tell { text } if text.chars().count() > TEXT_MOST)) {
            return Err(tr("That text is too long"));
        }
        for c in &self.only_if {
            match c {
                Check::Clock(Clock::Between { from, to }) if from == to || *from >= 1440 || *to >= 1440 => return Err(tr("Choose two different times")),
                Check::Clock(Clock::Days { days }) if days.is_empty() || !days_ok(days) => return Err(tr("Choose at least one day")),
                _ => {}
            }
        }
        // The rules' own checks of their conditions, asked as a rule that answers someone.
        let conditions: Vec<Condition> = self.only_if.iter().filter_map(|c| match c { Check::There(c) => Some(c.clone()), Check::Clock(_) => None }).collect();
        if !conditions.is_empty() {
            let from = vec![Person::new("usr_0", "")];
            Rule { id: 0, account: String::new(), trigger: Trigger::InviteRequest { from }, conditions, act: Default::default(), until: None, by: SetBy::Me, made_at: 0, paused: false, last_acted: None, acted: 0 }.valid()?;
        }
        Ok(())
    }

    /// Whether it runs now, with what is known. A check that does not hold is said before one that cannot be checked.
    pub fn judge(&self, m: &Moment) -> Verdict {
        for c in &self.only_if {
            if let Check::Clock(clock) = c {
                if let Err(why) = Check::clock_holds(clock, m) {
                    return Verdict::No(why);
                }
            }
        }
        let conditions = self.only_if.iter().filter_map(|c| match c { Check::There(c) => Some(c), Check::Clock(_) => None });
        automations::judge_conditions(conditions, self.steps.contains(&Step::Invite), &m.here)
    }

    /// What a [`Step::Tell`] says for this run: the person's own words with their blanks filled, or what happened.
    pub fn told(text: &str, run: &Run, time: &str) -> String {
        let names = all_of(&run.people);
        let words = text.trim();
        if !words.is_empty() {
            return words.replace("{friend}", &names).replace("{time}", time);
        }
        match (&run.cause, run.people.len()) {
            (Cause::Friend { when, contains }, 0 | 1) => watches::says(*when, contains.as_deref(), &names),
            (Cause::Friend { when: When::Any, contains: Some(words) }, _) => tr!("The status text of {names} says “{words}”", names = names, words = words),
            (Cause::Friend { when, .. }, _) => when.says_of_several(&names),
            (Cause::Request { .. }, _) => tr!("{name} asks for an invite", name = names),
            (Cause::Time { .. }, _) => tr!("It is {time}", time = time),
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
        if self.steps != [Step::Invite] || self.once || !self.name.trim().is_empty() {
            return None;
        }
        let conditions = self.only_if.iter().map(|c| match c { Check::There(c) => Some(c.clone()), Check::Clock(_) => None }).collect::<Option<Vec<_>>>()?;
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
        let whole = told && self.only_if.is_empty() && self.until.is_none() && self.name.trim().is_empty() && (*when != When::Any || contains.is_some());
        whole.then(|| (friend.id.clone(), *when, contains, !self.once))
    }
}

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

/// What the flows of one account need between two looks; empty, and holding nothing, while no flow needs it.
#[derive(Default)]
pub struct Engine {
    account: String,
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
}

impl Engine {
    /// Another account, or none: nothing of the one before is kept, but how much VRChat was asked. Whether
    /// it is another.
    pub fn account(&mut self, account: Option<&str>) -> bool {
        let other = self.account != account.unwrap_or_default();
        if other {
            let requests = std::mem::take(&mut self.requests);
            *self = Engine { account: account.unwrap_or_default().to_string(), requests, ..Engine::default() };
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
        let wanted: Vec<&Flow> = flows.iter().filter(|f| f.live(now) && f.account == self.account && matches!(f.start, Start::Friend { .. })).collect();
        if wanted.is_empty() {
            self.seen = HashMap::new();
            self.mine = None;
            return Vec::new();
        }
        let afresh = self.away.take().is_some_and(|since| now - since > LATE_S || now < since);
        let mine_was = std::mem::replace(&mut self.mine, mine.map(str::to_string));
        let mut out: Vec<Run> = Vec::new();
        if !afresh {
            // Only who changed, or everyone when the person moved themselves.
            let changed: Vec<(&Friend, &Seen)> = friends
                .iter()
                .filter_map(|f| self.seen.get(&f.id).filter(|was| !was.same(f)).map(|was| (f, was)))
                .filter(|(f, _)| !orbiters_core::service_accounts::is_service(&f.id))
                .collect();
            for flow in wanted.iter().filter(|_| !changed.is_empty()) {
                let Start::Friend { who, when, contains } = &flow.start else { continue };
                let people: Vec<Person> = changed
                    .iter()
                    .filter(|(f, was)| who.is(&f.id, !f.favourite_groups.is_empty()) && came(*when, contains.as_deref(), was, f, mine_was.as_deref(), mine))
                    .map(|(f, _)| Person::new(&f.id, &f.name))
                    .collect();
                if !people.is_empty() {
                    out.push(Run { flow: flow.id, at: now, people, cause: Cause::Friend { when: *when, contains: contains.clone() } });
                }
            }
        }
        for f in friends {
            if self.seen.get(&f.id).is_none_or(|was| !was.same(f)) {
                self.seen.insert(f.id.clone(), Seen::of(f));
            }
        }
        // The same person flickering starts a flow once.
        for run in &mut out {
            let (last, id) = (&self.last, run.flow);
            run.people.retain(|p| last.get(&(id, p.id.clone())).is_none_or(|at| (now - at).abs() >= AGAIN_S));
        }
        out.retain(|r| !r.people.is_empty());
        out
    }

    /// The flows an invite request of `from` starts, in the flows' order.
    pub fn request(&self, flows: &[Flow], id: &str, from: &Person, favourite: bool, now: i64) -> Vec<Run> {
        flows
            .iter()
            .filter(|f| f.live(now) && f.account == self.account)
            .filter(|f| matches!(&f.start, Start::InviteRequest { who } if who.is(&from.id, favourite)))
            .map(|f| Run { flow: f.id, at: now, people: vec![from.clone()], cause: Cause::Request { id: id.to_string() } })
            .collect()
    }

    /// The flows whose time has come since the clock was last looked at, and those whose time passed too long ago (they are
    /// only written down): `(flow, when it was due)`. The first look only takes note, so does one after the clock was set back.
    pub fn clock(&mut self, flows: &[Flow], now: i64, offset: Offset<'_>) -> (Vec<Run>, Vec<(u64, i64)>) {
        let wanted: Vec<&Flow> = flows.iter().filter(|f| f.live(now) && f.account == self.account && f.start.by_clock()).collect();
        if wanted.is_empty() {
            self.checked = None;
            return Default::default();
        }
        let Some(from) = self.checked.replace(now).filter(|c| *c <= now) else { return Default::default() };
        let (mut runs, mut missed) = (Vec::new(), Vec::new());
        for f in wanted {
            let Some((due, _)) = f.start.due(f.since, now, offset) else { continue };
            // Nothing from before it was turned on; nothing already looked at.
            if due <= from || due <= f.since {
                continue;
            }
            if now - due > LATE_S {
                if matches!(f.start, Start::At { .. }) {
                    missed.push((f.id, due));
                }
            } else {
                runs.push(Run { flow: f.id, at: now, people: Vec::new(), cause: Cause::Time { due } });
            }
        }
        (runs, missed)
    }

    /// When the clock is next to be looked at; none: no flow that is on goes by it.
    pub fn next(&self, flows: &[Flow], now: i64, offset: Offset<'_>) -> Option<i64> {
        flows.iter().filter(|f| f.live(now) && f.account == self.account).filter_map(|f| f.start.due(f.since, now, offset)).map(|(_, next)| next).min()
    }

    /// Counts a run that is about to go. Friends each starting it for the first time in a minute never stop a flow; the same
    /// ones over and over do.
    pub fn admit(&mut self, run: &Run) -> Admit {
        let now = run.at;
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

    /// Whether it holds anything at all (at rest it does not).
    pub fn at_rest(&self) -> bool {
        self.seen.is_empty() && self.checked.is_none() && self.mine.is_none()
    }
}

/// A store's rows read: the flows this program knows, and the names of those a newer one wrote.
pub fn read(rows: &[(u64, String)]) -> (Vec<Flow>, Vec<(u64, String)>) {
    let (mut known, mut newer) = (Vec::new(), Vec::new());
    for (id, json) in rows {
        match serde_json::from_str::<Flow>(json) {
            Ok(f) if f.known() => known.push(Flow { id: *id, ..f }),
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
