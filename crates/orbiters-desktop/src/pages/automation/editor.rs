//! The Automation page's editor of one flow (batch 1237): a column of blocks, When, Only if, Do, Then, with the flow's own
//! sentence for title. A block opens into its choices and folds back holding the one pressed ([`Spring::EXPAND`]), the next one
//! slides out from under it ([`Spring::BOUNCY`]); one is open at a time. A block's values are pills: pressed, the block opens
//! into what changes that value.
//!
//! Three presses make one: New flow, Comes online, Tell me in VR. A flow made here that only tells the person turns itself on
//! once it is whole, and keeps every change from then on; one that others see something of waits for "Turn on". An auto-accept
//! rule or a friend alert opened here is saved as what it is while an edit still fits it, else as a flow in its place.

use super::draw::{self, Tint, TILE};
use super::learn::Ear;
use super::feel_fields;
use super::osc_fields;
use super::own_fields;
use crate::automations_view::{Address, Command, Old};
use crate::controller::friend_watch;
use crate::controller::vrchat_data::{Request, Response as Answer, Scope};
use crate::pages::auto_accept::{self, length_name, LENGTHS};
use crate::pages::Cx;
use egui::{pos2, vec2, Align2, Id, Rect, Response, Sense, Shape, Ui, UiBuilder};
use orbiters_core::locks::*;
use orbiters_core::launcher::{Status, BIO_MAX, STATUS_TEXT_MAX};
use orbiters_core::social::MESSAGE_MAX;
use orbiters_i18n::{tr, tr_ctx, tr_n};
use orbiters_n4n0_core::automations::{self, Condition, Person};
use orbiters_n4n0_core::flows::also::{self, Dial, Hook};
use orbiters_n4n0_core::flows::asked::{self, Event, Takes};
use orbiters_n4n0_core::flows::osc::{self, Heard};
use orbiters_n4n0_core::flows::{self, document, Check, Clock, Flow, Goes, More, Music, Sound, Start, Step, Turn, Went, Who};
use orbiters_n4n0_core::flows::walk::{self, How};
use orbiters_n4n0_core::routes::midi::What;
use orbiters_n4n0_core::watches::{self, Watch, When};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::popup::{self, Item};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Chip, IconButton, SegOption, Variant};
use orbiters_ui::icons;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A block closed.
const HEAD: f32 = 64.0;
const RADIUS: f32 = 18.0;
const INSET: f32 = 14.0;
/// Between two blocks, and between two with a "+" on the line that joins them.
const GAP: f32 = 20.0;
const GAP_ADD: f32 = 52.0;
/// The room of the labels on the left.
const LABELS: f32 = 104.0;
/// The body's least height, so the window keeps still while its first blocks open and close.
const LEAST: f32 = 440.0;
/// The block of what starts it, and the ones added after it.
const START: u64 = 0;

/// Which value of a block a pill changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Field {
    Who,
    /// The status a friend changes to, and words with it.
    State,
    Time,
    Every,
    /// A check's or a step's one value.
    Value,
    /// The worlds the person enters, and the kinds of instance.
    World,
    Access,
    /// Of a block that holds others: one of its checks, one more, how many rounds, how long at most.
    Check(usize),
    More,
    Times,
    Most,
}

/// What a block opened shows: every kind it can be, or what changes one of its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Panel {
    Kinds,
    Set(Field),
}

/// Where a new block goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Add {
    Check,
    Step,
    /// A step of what it does otherwise.
    Else,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Start,
    Check(usize),
    NewCheck,
    AddCheck,
    Step(usize),
    NewStep,
    AddStep,
    /// What it does when its checks do not hold.
    Else(usize),
    NewElse,
    AddElse,
}

/// What a press in the column asks for, done once it is drawn.
#[derive(Clone, Debug, PartialEq)]
enum Do {
    Open(u64, Panel),
    Close,
    Add(Add),
    Start(Start),
    Check(u64, Check),
    Step(u64, Step),
    Remove(u64),
    Move(usize, bool),
    MoveElse(usize, bool),
    /// The check of that place joined to the one before by "or", or by "and" again.
    Join(usize),
}

/// Room left by a block that went, closing.
#[derive(Clone, Copy, Debug)]
struct Hole {
    id: u64,
    /// Over the block with this key.
    over: u64,
    height: f32,
}

pub struct Editor {
    serial: u64,
    origin: Rect,
    pub flow: Flow,
    /// What starts it was chosen.
    started: bool,
    /// The keys of the checks' and the steps' blocks: a block keeps its own through every move.
    checks: Vec<u64>,
    steps: Vec<u64>,
    elses: Vec<u64>,
    /// The block of the first step until it is chosen.
    blank: u64,
    adding: Option<(Add, u64)>,
    keys: u64,
    open: Option<(u64, Panel)>,
    /// What each block opened last: it closes over that.
    shown: HashMap<u64, Panel>,
    /// To open once the block it is in has slid out.
    soon: Option<(u64, Panel, f64)>,
    holes: Vec<Hole>,
    /// Blocks that changed places, from how far each comes.
    moved: HashMap<u64, (u64, f32)>,
    /// Each block's top and height as last drawn.
    drawn: HashMap<u64, (f32, f32)>,
    /// What it edits, when that is no flow of its own yet.
    old: Option<Old>,
    alert: Option<Watch>,
    /// Whether it turns itself on once whole (made here from nothing), and whether it did: every change is then kept at once.
    by_itself: bool,
    live: bool,
    /// What was last sent to be kept, and that press's own number.
    sent: Option<Flow>,
    token: u64,
    /// Its end as chosen here, in minutes.
    lasts: Option<u32>,
    tried: Option<u64>,
    search: String,
    /// The worlds the person was in, the last one first, read from their history once a block asks.
    worlds: Option<Arc<Mutex<Vec<Person>>>>,
    /// The world of the link, or the avatar of the ID, that was pasted last: its id, and what VRChat says of it (none: nothing yet; none in
    /// it: no such one).
    linked: Option<(String, Arc<Mutex<Option<Option<Person>>>>)>,
    /// The account's favourite avatars, asked for once a block needs them.
    favourites: Option<crate::avatar_gun_picker::Store>,
    /// The parameters of the avatar worn were asked for.
    looked: bool,
    /// What Orbiters' steps can name was asked for.
    orbiters: bool,
    /// The times and numbers being written, by block and place.
    times: HashMap<(u64, u8), String>,
    /// Waits for the pad or the knob that starts it.
    ear: Ear,
    /// A Discord channel being added: its address and its name, and whether the address was refused.
    channel: Option<(String, String, bool)>,
    /// The channel added last: on its way to where it is kept.
    added: String,
    /// A sound of the person's own being chosen.
    sound: own_fields::Choosing,
    /// The next control drawn in what just opened takes the keyboard (it was opened by a key).
    by_key: bool,
}

/// A piece of a block's line.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Bit {
    Words(String),
    Value(Field, String),
}

/// The marks of a start's values in its line (control characters no text holds).
const WHO: &str = "\u{11}";
const STATE: &str = "\u{12}";
const WORDS: &str = "\u{13}";
const TIME: &str = "\u{14}";
const DAYS: &str = "\u{15}";
const NAME: &str = "\u{16}";
const NUMBER: &str = "\u{17}";

fn goes_line(is: Goes) -> String {
    match is {
        Goes::On => tr!("{parameter} turns on", parameter = NAME),
        Goes::Off => tr!("{parameter} turns off", parameter = NAME),
        Goes::Changes => tr!("{parameter} changes", parameter = NAME),
        Goes::Equal { .. } => tr!("{parameter} becomes {number}", parameter = NAME, number = NUMBER),
        Goes::Above { .. } => tr!("{parameter} goes above {number}", parameter = NAME, number = NUMBER),
        Goes::Below { .. } => tr!("{parameter} goes below {number}", parameter = NAME, number = NUMBER),
    }
}

fn start_line(start: &Start) -> String {
    match start {
        Start::Later(_) => tr("Needs a newer N4N0").into(),
        Start::Friend { when, contains, .. } => {
            let what = match when {
                When::Online => tr!("{name} comes online", name = WHO),
                When::Offline => tr!("{name} goes offline", name = WHO),
                When::InWorld => tr!("{name} enters a world I can join", name = WHO),
                When::Public => tr!("{name} enters a public instance", name = WHO),
                When::WithMe => tr!("{name} joins my instance", name = WHO),
                When::Any if contains.is_some() => return tr!("the status text of {name} says {words}", name = WHO, words = WORDS),
                When::Any | When::JoinMe | When::Active | When::AskMe | When::Busy => tr!("{name} changes status to {status}", name = WHO, status = STATE),
            };
            if contains.is_some() { tr!("{start} and their text says {words}", start = what, words = WORDS) } else { what }
        }
        Start::InviteRequest { .. } => tr!("{name} asks for an invite", name = WHO),
        Start::At { days, .. } if days.is_empty() || days.len() == 7 => tr!("every day at {time}", time = TIME),
        Start::At { .. } => tr!("{days} at {time}", days = DAYS, time = TIME),
        Start::Every { .. } => TIME.into(),
        // The same line whichever it is: its pills say "any" where nothing is chosen.
        Start::World | Start::Into { .. } => tr!("I enter {world}, {kind}", world = NAME, kind = NUMBER),
        Start::Someone { comes: true, .. } => tr!("{name} joins my instance", name = WHO),
        Start::Someone { comes: false, .. } => tr!("{name} leaves my instance", name = WHO),
        Start::MyStatus { .. } => tr!("my status changes to {status}", status = STATE),
        Start::Invited { .. } => tr!("{name} invites me", name = WHO),
        Start::Press => tr("I press Run").into(),
        Start::Parameter { is, .. } => goes_line(*is),
        Start::Asked { takes, .. } => match takes {
            None => tr!("ChatGPT asks for {name}", name = NAME),
            Some(Takes::Status) => tr!("ChatGPT asks for {name} and names a status", name = NAME),
            Some(Takes::Friend) => tr!("ChatGPT asks for {name} and names a friend", name = NAME),
        },
        Start::Midi { dial, is } => match (dial.what, is) {
            (What::Note(_), Goes::On) => tr!("I press {pad}", pad = NAME),
            (What::Note(_), Goes::Off) => tr!("I let go of {pad}", pad = NAME),
            (_, is) => goes_line(*is),
        },
        Start::Osc { is, .. } => match is {
            Heard::Any => tr!("a message comes at {address}", address = NAME),
            Heard::Number { is } => goes_line(*is),
            Heard::Text { .. } => tr!("{address} says {words}", address = NAME, words = WORDS),
        },
        Start::Frames(_) | Start::Ping(_) | Start::Freeze { .. } | Start::Silent { .. } | Start::Dropped | Start::Pose { .. } | Start::Said { .. } => start.feel().map(|f| flows::plain(&feel_fields::line(&f))).unwrap_or_default(),
    }
}

pub(super) fn start_bits(start: &Start) -> Vec<Bit> {
    if let Some(feel) = start.feel() {
        return marked_bits(&feel_fields::line(&feel));
    }
    let value = |mark: char| -> Option<(Field, String)> {
        Some(match (mark, start) {
            ('\u{11}', s) => (Field::Who, s.who()?.says()),
            ('\u{12}', Start::Friend { when, .. }) => (Field::State, state_name(*when).to_string()),
            ('\u{12}', Start::MyStatus { to }) => (Field::State, to.map_or(tr("any status"), automations::status_name).to_string()),
            ('\u{13}', Start::Friend { contains, .. }) => (Field::State, contains.as_deref().map(str::trim).filter(|w| !w.is_empty()).map_or_else(|| tr("these words").to_string(), |w| tr!("“{words}”", words = w))),
            ('\u{14}', Start::At { minute, .. }) => (Field::Time, flows::clock(*minute)),
            ('\u{14}', Start::Every { minutes }) => (Field::Every, flows::every_says(*minutes)),
            ('\u{15}', Start::At { days, .. }) => (Field::Time, flows::days_say(days)),
            ('\u{16}', Start::Parameter { name, .. }) => (Field::Value, if name.is_empty() { tr("a parameter").to_string() } else { name.clone() }),
            ('\u{16}', Start::Asked { name, .. }) => (Field::Value, if name.trim().is_empty() { tr("a name").to_string() } else { tr!("“{words}”", words = name.trim()) }),
            ('\u{16}', Start::World) => (Field::World, tr("any world").to_string()),
            ('\u{16}', Start::Into { worlds, .. }) => (Field::World, if worlds.is_empty() { tr("any world").to_string() } else { flows::any_of(worlds) }),
            ('\u{17}', Start::World) => (Field::Access, tr("any kind of instance").to_string()),
            ('\u{17}', Start::Into { access, .. }) => (Field::Access, if access.is_empty() { tr("any kind of instance").to_string() } else { flows::kinds_say(access) }),
            ('\u{16}', Start::Midi { dial, .. }) => (Field::Value, if dial.device.is_empty() { tr("a pad or knob").to_string() } else { dial.says() }),
            ('\u{16}', Start::Osc { address, .. }) => (Field::Value, if address.is_empty() { tr("an address").to_string() } else { address.clone() }),
            ('\u{13}', Start::Osc { is: Heard::Text { text }, .. }) => (Field::Value, if text.trim().is_empty() { tr("these words").to_string() } else { tr!("“{words}”", words = text.trim()) }),
            ('\u{17}', Start::Osc { is: Heard::Number { is: Goes::Equal { to: n } | Goes::Above { than: n } | Goes::Below { than: n } }, .. }) => (Field::Value, flows::number(*n)),
            ('\u{17}', Start::Midi { is: Goes::Equal { to: n } | Goes::Above { than: n } | Goes::Below { than: n }, .. } | Start::Parameter { is: Goes::Equal { to: n } | Goes::Above { than: n } | Goes::Below { than: n }, .. }) => (Field::Value, flows::number(*n)),
            _ => return None,
        })
    };
    let mut out: Vec<Bit> = Vec::new();
    for c in start_line(start).chars() {
        match (value(c), out.last_mut()) {
            (Some((field, text)), _) => out.push(Bit::Value(field, text)),
            (None, Some(Bit::Words(text))) => text.push(c),
            (None, _) => out.push(Bit::Words(c.to_string())),
        }
    }
    as_a_line(out)
}

/// A line of its own: a capital first; a name's quotes left out where it is a pill.
fn as_a_line(mut bits: Vec<Bit>) -> Vec<Bit> {
    for i in 0..bits.len() {
        if !matches!(bits.get(i + 1), Some(Bit::Value(..))) {
            continue;
        }
        let Bit::Words(text) = &mut bits[i] else { continue };
        let open = text.trim_end_matches(['\u{a0}', '\u{202f}']);
        let Some(open) = open.strip_suffix(['“', '„', '«', '「', '『', '‘', '"']) else { continue };
        *text = open.to_string();
        if let Some(Bit::Words(text)) = bits.get_mut(i + 2) {
            *text = text.trim_start_matches(['\u{a0}', '\u{202f}']).trim_start_matches(['”', '“', '»', '」', '』', '’', '"']).to_string();
        }
    }
    bits.retain(|b| !matches!(b, Bit::Words(text) if text.trim().is_empty()));
    match bits.as_mut_slice() {
        // All of it one value: it is the line.
        [Bit::Words(text), ..] | [Bit::Value(_, text)] => *text = capital(text),
        _ => {}
    }
    bits
}

pub(super) fn capital(text: &str) -> String {
    let mut all = text.trim_start().chars();
    all.next().map(|c| c.to_uppercase().chain(all).collect()).unwrap_or_default()
}

/// The status a friend changes to, as its pill names it.
fn state_name(when: When) -> &'static str {
    let status = match when {
        When::JoinMe => Status::JoinMe,
        When::Active => Status::Active,
        When::AskMe => Status::AskMe,
        When::Busy => Status::Busy,
        _ => return tr("any status"),
    };
    automations::status_name(status)
}

fn check_bits(check: &Check) -> Vec<Bit> {
    marked_bits(&check.says())
}

fn marked_bits(marked: &str) -> Vec<Bit> {
    as_a_line(flows::pieces(marked).into_iter().map(|(text, strong)| if strong { Bit::Value(Field::Value, text) } else { Bit::Words(text) }).collect())
}

pub(super) fn step_bits(step: &Step) -> Vec<Bit> {
    match step {
        Step::Later(_) => vec![Bit::Words(tr("Needs a newer N4N0").into())],
        Step::Tell { text } => {
            let words = text.trim();
            let said = if words.is_empty() { tr("what happened").to_string() } else { tr!("“{words}”", words = words) };
            vec![Bit::Words(draw::tell_name().into()), Bit::Value(Field::Value, said)]
        }
        Step::Sound { sound } => vec![Bit::Words(tr("Play a sound").into()), Bit::Value(Field::Value, sound.name().into())],
        Step::SoundFile { sound } => vec![Bit::Words(tr("Play a sound").into()), chosen(&sound.name)],
        Step::Status { status } => vec![Bit::Words(tr("Set my status to").into()), Bit::Value(Field::Value, automations::status_name(*status).into())],
        Step::Invite => vec![Bit::Words(tr("Invite them here").into())],
        Step::Picture => vec![Bit::Words(tr("Take a picture").into())],
        Step::Wait { seconds } => vec![Bit::Words(tr("Wait").into()), Bit::Value(Field::Value, flows::lasts(*seconds))],
        Step::Avatar { avatar } => vec![Bit::Words(tr("Change my avatar to").into()), chosen(&avatar.name)],
        Step::State { state } => vec![Bit::Words(tr("Put on my state").into()), chosen(&state.name)],
        Step::Music { music } => vec![Bit::Words(tr("Music").into()), Bit::Value(Field::Value, music_name(*music).into())],
        Step::Parameter { name, to, turn } => {
            if *turn {
                return vec![Bit::Words(turn_name(if *to == 0 { Turn::Off } else { Turn::On }).into()), chosen(name)];
            }
            let name = if name.is_empty() { tr("Choose") } else { name };
            let line = tr!("Set {parameter} to {number}", parameter = flows::marked(name), number = flows::marked(&flows::number(*to)));
            flows::pieces(&line).into_iter().map(|(text, strong)| if strong { Bit::Value(Field::Value, text) } else { Bit::Words(text) }).collect()
        }
        Step::Switch { name, turn } => vec![Bit::Words(match turn {
            Turn::On => tr("Turn on the switch"),
            Turn::Off => tr("Turn off the switch"),
            Turn::Flip => tr("Flip the switch"),
        }.into()), chosen(name)],
        Step::StatusAsked => vec![Bit::Words(tr("Set my status to the one it names").into())],
        Step::Event { event } => vec![Bit::Words(tr("Draft the event").into()), chosen(&event.title)],
        Step::Idea { board, title, .. } => {
            let or = |name: &str| if name.trim().is_empty() { tr("Choose").to_string() } else { name.trim().to_string() };
            let line = tr!("Add the idea {name} to {board}", name = flows::marked(&or(title)), board = flows::marked(&or(&board.name)));
            flows::pieces(&line).into_iter().map(|(text, strong)| if strong { Bit::Value(Field::Value, text) } else { Bit::Words(text) }).collect()
        }
        Step::Update { commission, .. } => vec![Bit::Words(tr("Post an update on").into()), chosen(&commission.name)],
        Step::Home { world: None } => vec![Bit::Words(tr("Set my home world to").into()), Bit::Value(Field::Value, tr("the world I am in").into())],
        Step::Home { world: Some(world) } => vec![Bit::Words(tr("Set my home world to").into()), chosen(&world.name)],
        Step::StatusText { text } => vec![Bit::Words(tr("Set my status text to").into()), written(text)],
        Step::Bio { text } => vec![Bit::Words(tr("Change my bio to").into()), written(text.lines().next().unwrap_or_default())],
        Step::AskInvite { to, text } => {
            let whom = match to { None => tr("them").to_string(), Some(p) if p.name.is_empty() => tr("Choose").to_string(), Some(p) => p.name.clone() };
            let line = if text.trim().is_empty() {
                tr!("Ask {name} for an invite", name = flows::marked(&whom))
            } else {
                tr!("Ask {name} for an invite, saying {words}", name = flows::marked(&whom), words = flows::marked(&tr!("“{words}”", words = text.trim())))
            };
            pills(&line)
        }
        Step::Answer { text } => vec![Bit::Words(tr("Answer them").into()), written(text)],
        Step::Bring { people } => pills(&tr!("Invite {names} here", names = flows::marked(&if people.is_empty() { tr("Choose").to_string() } else { flows::all_of(people) }))),
        Step::Discord { hook, .. } => pills(&tr!("Post to {channel} on Discord", channel = flows::marked(if hook.id.is_empty() { tr("Choose") } else { &hook.name }))),
        Step::Close => vec![Bit::Words(tr("Close VRChat").into())],
        Step::Until { check, minutes } => {
            let line = tr!("Wait until {check}, for {time} at most", check = flows::marked(&flows::plain(&check.says())), time = TIME);
            let mut bits = pills(&line);
            for i in 0..bits.len() {
                let Bit::Words(text) = &bits[i] else { continue };
                let Some((before, after)) = text.split_once(TIME) else { continue };
                let parts = [Bit::Words(before.to_string()), Bit::Value(Field::Every, flows::lasts(u32::from(*minutes) * 60)), Bit::Words(after.to_string())];
                bits.splice(i..=i, parts);
                break;
            }
            bits.retain(|b| !matches!(b, Bit::Words(text) if text.trim().is_empty()));
            bits
        }
        Step::Loop { how: How::Times { times }, .. } => {
            let said = tr_n("Repeat {count} time", "Repeat {count} times", u64::from(*times));
            // The number is what is pressed.
            match said.split_once(times.to_string().as_str()) {
                Some((before, after)) => spelled(vec![Bit::Words(before.into()), Bit::Value(Field::Times, times.to_string()), Bit::Words(after.into())]),
                None => vec![Bit::Words(said), Bit::Value(Field::Times, times.to_string())],
            }
        }
        Step::Loop { how: How::Until { checks, minutes }, .. } => held_bits(&tr!("Repeat until {checks}, for {time} at most", checks = CHECKS, time = TIME), checks, *minutes),
        Step::Loop { how: How::While { checks, minutes }, .. } => held_bits(&tr!("Repeat while {checks}, for {time} at most", checks = CHECKS, time = TIME), checks, *minutes),
        Step::If { only_if, .. } => held_bits(&tr!("Only if {checks}", checks = CHECKS), only_if, 0),
        Step::Stop => vec![Bit::Words(tr("Stop repeating").into())],
        Step::Group { name, steps, .. } => {
            // With what is still to be chosen in it: that is done where it is opened.
            let open = document::left_open(&Flow::new(Start::Press, steps.clone())).into_iter().next();
            std::iter::once(chosen(name)).chain(open.map(|b| Bit::Value(Field::Value, b.says().into()))).collect()
        }
        Step::Osc { to, address, values } => {
            let at = if address.is_empty() { tr("Choose").to_string() } else { std::iter::once(address.clone()).chain(values.iter().map(osc::Arg::says)).collect::<Vec<_>>().join(" ") };
            let place = match to { osc::Mouth::Program { program } if program.id.is_empty() && program.name.trim().is_empty() => tr("Choose").to_string(), to => to.says() };
            pills(&tr!("Send {message} to {place}", message = flows::marked(&at), place = flows::marked(&place)))
        }
    }
}

/// The mark of the checks of a block that holds others, in its line.
const CHECKS: &str = "\u{18}";

/// The line of a block that holds others: each of its checks a pill, then one more.
fn held_bits(line: &str, checks: &[Check], minutes: u16) -> Vec<Bit> {
    // Joined as a sentence joins them, each a character of its own until they are pills.
    let mark = |i: usize| char::from_u32(0xE000 + i as u32).unwrap_or('?').to_string();
    let joined = checks.iter().enumerate().skip(1).fold(mark(0), |all, (i, c)| {
        let with = if c.is_or() { tr_ctx("checks", "{first} or {second}") } else { tr_ctx("checks", "{first} and {second}") };
        orbiters_i18n::fill(with, &[("first", &all), ("second", &mark(i))])
    });
    let mut out: Vec<Bit> = Vec::new();
    for c in line.replace(CHECKS, &joined).chars() {
        let bit = match c {
            '\u{E000}'..='\u{E0FF}' => {
                let i = (c as u32 - 0xE000) as usize;
                Bit::Value(Field::Check(i), checks.get(i).map_or_else(|| tr("Choose").to_string(), |c| flows::plain(&c.says())))
            }
            '\u{14}' => Bit::Value(Field::Most, flows::lasts(u32::from(minutes) * 60)),
            c => match out.last_mut() {
                Some(Bit::Words(text)) => {
                    text.push(c);
                    continue;
                }
                _ => Bit::Words(c.to_string()),
            },
        };
        let last = matches!(bit, Bit::Value(Field::Check(i), _) if i + 1 == checks.len());
        out.push(bit);
        if last && checks.len() < flows::CHECKS_MOST {
            out.push(Bit::Value(Field::More, String::new()));
        }
    }
    spelled(out)
}

/// Without the pieces that say nothing.
fn spelled(mut bits: Vec<Bit>) -> Vec<Bit> {
    bits.retain(|b| !matches!(b, Bit::Words(text) if text.trim().is_empty()));
    bits
}

/// What a step does that the person should know before it runs: whether it asks them, who else sees it.
pub(super) fn step_note(flow: &Flow, step: &Step) -> Option<(&'static str, &'static str)> {
    match step {
        Step::Home { .. } | Step::Until { .. } => None,
        s if flow.asks(s) => Some((icons::LOCK_SIMPLE, tr("Asks you first, every time"))),
        Step::Invite => Some((icons::CHECK, tr("At once: they asked, and you named them"))),
        Step::Status { .. } | Step::StatusAsked => Some((icons::EYE, tr("Your friends see it"))),
        Step::Event { .. } => Some((icons::LOCK_SIMPLE, tr("Only you see it until you publish it there"))),
        Step::Idea { .. } => Some((icons::LOCK_SIMPLE, tr("You and the board’s editors see it"))),
        // Of all it holds, what matters most.
        Step::Group { steps, .. } => {
            let all: Vec<_> = flows::walk::all(steps).into_iter().filter_map(|s| step_note(flow, s)).collect();
            all.iter().find(|n| n.0 == icons::LOCK_SIMPLE).or(all.first()).copied()
        }
        s if s.held() == [&[] as &[Step], &[]] && s.seen() => Some((icons::EYE, tr("Others see it"))),
        _ => None,
    }
}

/// A line whose marked parts are pills ([`flows::marked`]).
fn pills(line: &str) -> Vec<Bit> {
    flows::pieces(line).into_iter().map(|(text, strong)| if strong { Bit::Value(Field::Value, text) } else { Bit::Words(text) }).collect()
}

/// The person's own words in a pill, or that there are none yet.
fn written(text: &str) -> Bit {
    Bit::Value(Field::Value, if text.trim().is_empty() { tr("Write it").to_string() } else { tr!("“{words}”", words = text.trim()) })
}

/// What was chosen, or that nothing was yet.
fn chosen(name: &str) -> Bit {
    Bit::Value(Field::Value, if name.trim().is_empty() { tr("Choose").to_string() } else { name.trim().to_string() })
}

fn music_name(music: Music) -> &'static str {
    match music {
        Music::Pause => tr_ctx("music", "Pause"),
        Music::Play => tr_ctx("music", "Play"),
        Music::Next => tr("Next song"),
        Music::Previous => tr("Previous song"),
    }
}

fn turn_name(turn: Turn) -> &'static str {
    match turn {
        Turn::On => tr_ctx("switch", "Turn on"),
        Turn::Off => tr("Turn off"),
        Turn::Flip => tr("Flip"),
    }
}

/// One of the choices a block opens into; those of one `group` stand together under its name.
pub(super) struct Choice {
    pub(super) group: &'static str,
    pub(super) glyph: &'static str,
    pub(super) label: &'static str,
}

pub(super) fn start_choices(who: &Who, chatgpt: bool) -> Vec<(Choice, Start)> {
    let named = || if *who == Who::Everyone { Who::Anyone } else { who.clone() };
    let friend = |when: When, contains: Option<&str>| Start::Friend { who: named(), when, contains: contains.map(str::to_string) };
    let c = |group: &'static str, start: Start, label: &'static str| (Choice { group, glyph: draw::start_glyph(&start), label }, start);
    let (people, me, avatar, time, hand) = (tr("People"), tr("Me and my world"), tr("My avatar and OSC"), tr("Time"), tr("By hand"));
    let mut all = vec![
        c(people, friend(When::Online, None), tr("Comes online")),
        c(people, friend(When::Offline, None), tr("Goes offline")),
        c(people, friend(When::Any, None), tr("Changes status")),
        c(people, friend(When::Any, Some("")), tr("Writes certain words in their status")),
        c(people, friend(When::InWorld, None), tr("Enters a world I can join")),
        c(people, Start::InviteRequest { who: named() }, tr("Asks for an invite")),
        c(people, Start::Invited { who: named() }, tr("Invites me")),
        c(people, Start::Someone { who: who.clone(), comes: true }, tr("Joins my instance")),
        c(people, Start::Someone { who: who.clone(), comes: false }, tr("Leaves my instance")),
        c(me, Start::World, tr("I enter another world")),
        c(me, Start::MyStatus { to: None }, tr("My status changes")),
        c(avatar, Start::Parameter { name: String::new(), is: Goes::On }, tr("My avatar changes")),
        c(avatar, Start::Osc { from: osc::Ear::Port { port: Person::default(), others: false }, address: String::new(), is: Heard::Any }, tr("An OSC message comes")),
        c(time, Start::At { minute: 20 * 60, days: Vec::new() }, tr("At a time")),
        c(time, Start::Every { minutes: 60 }, tr("Every so often")),
        c(hand, Start::Press, tr("I press Run")),
    ];
    let feels = feel_fields::starts().into_iter().map(|(place, start, label)| match place {
        feel_fields::Place::Game => c(tr("VRChat and my connection"), start, label),
        feel_fields::Place::Avatar => c(avatar, start, label),
        feel_fields::Place::Hand => c(hand, start, label),
    });
    all.extend(feels);
    if cfg!(any(windows, target_os = "macos")) {
        all.push(c(hand, Start::Midi { dial: Dial { device: String::new(), channel: 1, what: What::Note(0) }, is: Goes::On }, tr("A MIDI pad or knob")));
    }
    if chatgpt {
        all.push(c(hand, Start::Asked { name: String::new(), takes: None }, tr("ChatGPT asks")));
    }
    // Those of one group stand together, the groups as they first come.
    let mut groups: Vec<&str> = Vec::new();
    all.iter().for_each(|(c, _)| if !groups.contains(&c.group) { groups.push(c.group) });
    all.sort_by_key(|(c, _)| groups.iter().position(|g| *g == c.group));
    all
}

/// The checks a flow started by `start` may have.
pub(super) fn check_choices(start: &Start) -> Vec<(Choice, Check)> {
    let c = |group: &'static str, check: Check, label: &'static str| (Choice { group, glyph: draw::check_glyph(&check), label }, check);
    let (them, me, here, when) = (tr("Who starts it"), tr("Me"), tr("My instance"), tr("When"));
    let mut all = Vec::new();
    if start.of_someone() {
        all.push(c(them, Check::More(More::Friend { not: false }), tr("They are a friend")));
        all.push(c(them, Check::More(More::Favourite { group: None, not: false }), tr("They are a favourite")));
        all.push(c(them, Check::More(More::Theirs { any_of: vec![Status::JoinMe] }), tr("Their status is…")));
        all.push(c(them, Check::More(More::TheirText { contains: String::new(), whole: false }), tr("Their status text says…")));
        // Who joins or leaves it is there, or is not.
        if !matches!(start, Start::Someone { .. }) {
            all.push(c(them, Check::More(More::WithMe { not: false }), tr("They are in my instance")));
        }
    }
    all.extend([
        c(me, Check::There(Condition::MyStatus { any_of: vec![Status::JoinMe] }), tr("My status is…")),
        c(me, Check::More(More::MyText { contains: String::new(), whole: false }), tr("My status text says…")),
        c(me, Check::More(More::World { worlds: Vec::new(), not: false }), tr("I am in a certain world")),
        c(me, Check::More(More::Avatar { avatars: Vec::new(), not: false }), tr("I wear a certain avatar")),
        c(here, Check::There(Condition::MoreThan { players: 1 }), tr("More people here than…")),
        c(here, Check::There(Condition::FewerThan { players: 12 }), tr("Fewer people here than…")),
        c(here, Check::More(More::Access { any_of: Vec::new() }), tr("Its kind is…")),
        c(here, Check::There(Condition::Present { people: Vec::new() }), tr("Someone is here")),
        c(here, Check::There(Condition::Absent { people: Vec::new() }), tr("Someone is not here")),
        c(when, Check::Clock(Clock::Between { from: 18 * 60, to: 23 * 60 }), tr("Between two times")),
        c(when, Check::Clock(Clock::Days { days: vec![5, 6] }), tr("On certain days")),
        c(when, Check::Clock(today()), tr("On a day of the year")),
        c(when, Check::Clock(Clock::Playing), tr("VRChat is running")),
        c(when, Check::More(More::Switch { name: String::new(), on: true }), tr("A switch of mine is on")),
        c(when, Check::More(More::Osc { from: osc::Ear::Port { port: Person::default(), others: false }, address: String::new(), is: Heard::Number { is: Goes::On }, not: false }), tr("An OSC value is…")),
    ]);
    all.extend(feel_fields::checks().into_iter().map(|(more, label)| c(tr("VRChat and my connection"), Check::More(more), label)));
    let pose = c(me, Check::More(feel_fields::pose_check()), tr("My avatar is in a pose"));
    let after = all.iter().rposition(|(c, _)| c.group == me).map_or(0, |i| i + 1);
    all.insert(after, pose);
    all
}

pub(super) fn step_choices(start: &Start, chatgpt: bool) -> Vec<(Choice, Step)> {
    let c = |group: &'static str, step: Step, label: &'static str| (Choice { group, glyph: draw::step_glyph(&step), label }, step);
    let (me, account, others, game, flow) = (tr("For me"), tr("My VRChat account"), tr("Other people"), tr("In the game"), tr("The flow itself"));
    let mut all = vec![
        c(me, Step::Tell { text: String::new() }, draw::tell_name()),
        c(me, Step::Sound { sound: Sound::Notice }, tr("Play a sound")),
        c(me, Step::Music { music: Music::Pause }, tr("Pause or play the music")),
    ];
    if matches!(start, Start::Asked { takes: Some(Takes::Status), .. }) {
        all.push(c(account, Step::StatusAsked, tr("Set the status it names")));
    }
    all.extend([
        c(account, Step::Status { status: Status::AskMe }, tr("Set my status")),
        c(account, Step::StatusText { text: String::new() }, tr("Set my status text")),
        c(account, Step::Bio { text: String::new() }, tr("Change my bio")),
        c(account, Step::Home { world: None }, tr("Set my home world")),
    ]);
    if start.can_invite() {
        all.push(c(others, Step::Invite, tr("Invite them here")));
    }
    if matches!(start, Start::Invited { .. } | Start::InviteRequest { .. }) {
        all.push(c(others, Step::Answer { text: String::new() }, tr("Answer with a message")));
    }
    all.extend([
        c(others, Step::Bring { people: Vec::new() }, tr("Invite friends I choose")),
        c(others, Step::AskInvite { to: (!start.can_invite()).then(Person::default), text: String::new() }, tr("Ask for an invite")),
        c(others, Step::Discord { hook: Hook::default(), text: String::new(), card: false }, tr("Post to Discord")),
        c(game, Step::Avatar { avatar: Person::default() }, tr("Change my avatar")),
        c(game, Step::State { state: Person::default() }, tr("Put on a saved state")),
        c(game, Step::Parameter { name: String::new(), to: flows::ONE, turn: true }, tr("Set something on my avatar")),
        c(game, Step::Picture, tr("Take a picture")),
        c(game, Step::Osc { to: osc::Mouth::Program { program: Person::default() }, address: String::new(), values: Vec::new() }, tr("Send an OSC message")),
    ]);
    if cfg!(any(windows, target_os = "macos")) {
        all.push(c(game, Step::Close, tr("Close VRChat")));
    }
    if chatgpt {
        let mine = tr("On Orbiters");
        all.extend([
            c(mine, Step::Event { event: Event::new() }, tr("Draft an event")),
            c(mine, Step::Idea { board: Person::default(), title: String::new(), text: String::new() }, tr("Add an idea to a board")),
            c(mine, Step::Update { commission: Person::default(), text: String::new() }, tr("Post a commission update")),
        ]);
    }
    all.extend([
        c(flow, Step::Wait { seconds: 60 }, tr("Wait")),
        c(flow, Step::Until { check: Box::new(until(start)), minutes: also::UNTIL }, tr("Wait until…")),
        c(flow, Step::Switch { name: String::new(), turn: Turn::On }, tr("Turn a switch of mine")),
    ]);
    all
}

/// What a new "Wait until" waits for: the friend who starts it, when one does.
fn until(start: &Start) -> Check {
    if start.can_invite() { Check::More(More::WithMe { not: false }) } else { Check::Clock(Clock::Playing) }
}

/// Today, of every year.
fn today() -> Clock {
    let now = (crate::controller::unix_ms() / 1000) as i64;
    let (_, month, day) = also::date((now + i64::from(orbiters_core::presence_history::local_utc_offset_secs(now))).div_euclid(86_400));
    Clock::Date { month, day, year: None }
}

/// Whether two checks are of the same kind.
fn same_check(a: &Check, b: &Check) -> bool {
    match (a.bare(), b.bare()) {
        (Check::There(a), Check::There(b)) => same_kind(a, b),
        (Check::Clock(a), Check::Clock(b)) => same_kind(a, b),
        (Check::More(a), Check::More(b)) => same_kind(a, b),
        _ => false,
    }
}

/// Whether two are the same kind of block.
pub(super) fn same_kind<T>(a: &T, b: &T) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// A time of day as a person writes one: "23:00", "23.00", "2300", "23 h", "9", "9 pm".
fn read_time(text: &str) -> Option<u16> {
    let t = text.trim().to_lowercase();
    let (t, half) = match (t.strip_suffix("am"), t.strip_suffix("pm")) {
        (Some(t), _) => (t.trim_end().to_string(), Some(0)),
        (_, Some(t)) => (t.trim_end().to_string(), Some(12)),
        _ => (t.clone(), None),
    };
    let parts: Vec<&str> = t.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).collect();
    let (hour, minute): (u16, u16) = match parts.as_slice() {
        [one] if one.len() <= 2 => (one.parse().ok()?, 0),
        [one] if one.len() <= 4 => (one[..one.len() - 2].parse().ok()?, one[one.len() - 2..].parse().ok()?),
        [h, m] if h.len() <= 2 && m.len() <= 2 => (h.parse().ok()?, m.parse().ok()?),
        _ => return None,
    };
    let hour = match half {
        Some(half) if (1..=12).contains(&hour) => hour % 12 + half,
        Some(_) => return None,
        None => hour,
    };
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

/// What of a flow the person sets: what a change is told by.
fn same_flow(a: &Flow, b: &Flow) -> bool {
    (&a.start, &a.only_if, &a.steps, &a.otherwise, a.on, a.once, a.until, a.rest) == (&b.start, &b.only_if, &b.steps, &b.otherwise, b.on, b.once, b.until, b.rest)
}

impl Editor {
    fn new(serial: u64, origin: Rect, flow: Flow, started: bool) -> Self {
        let (checks, steps, elses) = (flow.only_if.len() as u64, flow.steps.len() as u64, flow.otherwise.len() as u64);
        Editor {
            serial,
            origin,
            started,
            checks: (2..2 + checks).collect(),
            steps: (2 + checks..2 + checks + steps).collect(),
            elses: (2 + checks + steps..2 + checks + steps + elses).collect(),
            blank: 1,
            adding: None,
            keys: 2 + checks + steps + elses,
            flow,
            open: None,
            shown: HashMap::new(),
            soon: None,
            holes: Vec::new(),
            moved: HashMap::new(),
            drawn: HashMap::new(),
            old: None,
            alert: None,
            by_itself: false,
            live: false,
            sent: None,
            token: 0,
            lasts: None,
            tried: None,
            search: String::new(),
            worlds: None,
            linked: None,
            favourites: None,
            looked: false,
            orbiters: false,
            times: HashMap::new(),
            ear: Ear::default(),
            channel: None,
            added: String::new(),
            sound: Default::default(),
            by_key: false,
        }
    }

    /// A flow from nothing, of `who`: its first block open.
    pub fn blank(serial: u64, origin: Rect, who: Who) -> Self {
        let mut e = Editor::new(serial, origin, Flow::new(Start::Friend { who, when: When::Online, contains: None }, Vec::new()), false);
        (e.open, e.by_itself) = (Some((START, Panel::Kinds)), true);
        e
    }

    /// One of the page's ready-made flows, open where it still needs the person's word.
    pub fn ready_made(serial: u64, origin: Rect, flow: Flow) -> Self {
        let field = match &flow.start {
            Start::At { .. } => Field::Time,
            Start::Every { .. } => Field::Every,
            _ => Field::Who,
        };
        let mut e = Editor::new(serial, origin, flow, true);
        if !matches!(e.flow.start.who(), Some(Who::Anyone | Who::Favourites)) {
            e.open = Some((START, Panel::Set(field)));
        }
        e
    }

    /// A flow ChatGPT starts, to be named first.
    pub fn asked(serial: u64, origin: Rect, flow: Flow) -> Self {
        let mut e = Editor::new(serial, origin, flow, true);
        (e.open, e.by_itself) = (Some((START, Panel::Set(Field::Value))), true);
        e
    }

    pub fn of(serial: u64, origin: Rect, flow: Flow, old: Option<Old>, alert: Option<Watch>) -> Self {
        let mut e = Editor::new(serial, origin, flow, true);
        (e.old, e.alert) = (old, alert);
        e
    }

    fn id(&self) -> Id {
        Id::unique(("flow-editor", self.serial))
    }

    fn key(&mut self) -> u64 {
        self.keys += 1;
        self.keys - 1
    }

    /// Opens a block as a press does (screenshots): the start's (`None`), the check's or the step's of that place.
    pub fn stage(&mut self, block: Option<(bool, usize)>, kinds: bool) {
        let key = match block {
            None => START,
            Some((true, i)) => self.checks[i],
            Some((false, i)) => self.steps.get(i).copied().unwrap_or(self.blank),
        };
        let field = match (key, &self.flow.start) {
            (START, Start::At { .. }) => Field::Time,
            (START, Start::Every { .. }) => Field::Every,
            (START, Start::MyStatus { .. }) => Field::State,
            (START, Start::Parameter { .. } | Start::Asked { .. } | Start::Midi { .. } | Start::Osc { .. }) => Field::Value,
            (START, start) if start.feel().is_some() => Field::Value,
            (START, _) => Field::Who,
            _ => Field::Value,
        };
        self.open = Some((key, if kinds { Panel::Kinds } else { Panel::Set(field) }));
    }

    /// "Only if…" pressed (screenshots).
    pub fn stage_add_check(&mut self) {
        self.act(Do::Add(Add::Check), 0.0);
    }

    /// A start or a step chosen as a press does (the film of its movements).
    pub fn stage_start(&mut self, start: Start, now: f64) {
        self.act(Do::Start(start), now);
    }

    pub fn stage_step(&mut self, step: Step, now: f64) {
        self.act(Do::Step(self.blank, step), now);
    }

    /// The worlds and avatars its blocks offer, read from nowhere (screenshots).
    pub fn stage_lists(&mut self, worlds: Vec<Person>, avatars: Vec<crate::avatar_gun_picker::Pick>) {
        self.worlds = Some(Arc::new(Mutex::new(worlds)));
        let mut store = crate::avatar_gun_picker::Store::default();
        store.stand_in(crate::avatar_gun_picker::Stage::Ready, vec![crate::avatar_gun_picker::Group { tag: "avatars1".into(), name: String::new(), avatars: Some(avatars), error: None }]);
        self.favourites = Some(store);
    }

    /// The try numbered `token` was this window's.
    pub fn stage_tried(&mut self, token: u64) {
        self.tried = Some(token);
    }

    /// The step of a block.
    /// `step` in the place of the one there.
    fn put(&mut self, slot: Slot, step: Step) {
        let there = match slot { Slot::Step(i) => self.flow.steps.get_mut(i), Slot::Else(i) => self.flow.otherwise.get_mut(i), _ => None };
        if let Some(there) = there {
            *there = step;
        }
    }

    fn step(&self, slot: Slot) -> Option<&Step> {
        match slot {
            Slot::Step(i) => self.flow.steps.get(i),
            Slot::Else(i) => self.flow.otherwise.get(i),
            _ => None,
        }
    }

    /// Whether every part of it is chosen; else what is missing.
    fn whole(&self) -> Result<(), &'static str> {
        if !self.started {
            return Err(tr("Choose what starts it"));
        }
        self.flow.valid()
    }

    /// Its sentence as far as it is made.
    fn sentence(&self) -> Vec<(String, bool)> {
        if !self.started {
            flows::pieces(tr("When… do…"))
        } else if self.flow.steps.is_empty() {
            flows::pieces(&tr!("{when}, do…", when = self.flow.start.says()))
        } else {
            flows::pieces(&self.flow.sentence())
        }
    }

    /// Carries out a press. `now`: the interface's clock.
    fn act(&mut self, d: Do, now: f64) {
        match d {
            Do::Open(key, panel) => {
                self.leave(Some(key));
                self.open = Some((key, panel));
                self.search.clear();
                self.times.clear();
                self.channel = None;
            }
            Do::Close => self.leave(None),
            Do::Add(add) => {
                self.leave(None);
                let key = self.key();
                self.adding = Some((add, key));
                self.open = Some((key, Panel::Kinds));
            }
            Do::Start(start) => {
                // Whom it is about stays, whatever they do now.
                let who = self.flow.start.who().cloned();
                self.flow.start = start;
                let everyone = matches!(self.flow.start, Start::Someone { .. });
                if let (Some(who), Some(mine)) = (who, self.flow.start.who_mut()) {
                    // Only who is in the instance can be someone who is no friend.
                    *mine = if who == Who::Everyone && !everyone { Who::Anyone } else { who };
                }
                // How long it runs and how often is said of what starts by itself, how often of what the clock does not start.
                if self.flow.start == Start::Press {
                    (self.flow.once, self.flow.until, self.lasts) = (false, None, None);
                }
                if self.flow.start == Start::Press || self.flow.start.by_clock() {
                    self.flow.rest = 0;
                }
                let first = !std::mem::replace(&mut self.started, true);
                self.open = None;
                // Words are asked for at once; a first start leads to what it does.
                let asks = match &self.flow.start {
                    Start::Friend { contains: Some(words), .. } if words.is_empty() => Some(Field::State),
                    Start::At { .. } => Some(Field::Time),
                    Start::Every { .. } => Some(Field::Every),
                    Start::MyStatus { .. } => Some(Field::State),
                    Start::Parameter { .. } | Start::Asked { .. } | Start::Midi { .. } | Start::Osc { .. } => Some(Field::Value),
                    Start::Frames(_) | Start::Ping(_) | Start::Freeze { .. } | Start::Silent { .. } | Start::Pose { .. } | Start::Said { .. } => Some(Field::Value),
                    _ => None,
                };
                self.soon = match asks {
                    Some(field) => Some((START, Panel::Set(field), now + 0.12)),
                    None if first && self.flow.steps.is_empty() => Some((self.blank, Panel::Kinds, now + 0.22)),
                    None => None,
                };
            }
            Do::Check(key, check) => {
                let sets = !matches!(check, Check::Clock(Clock::Playing));
                match self.checks.iter().position(|k| *k == key) {
                    Some(i) => self.flow.only_if[i] = check.joined(self.flow.only_if[i].is_or()),
                    None => {
                        self.flow.only_if.push(check);
                        self.checks.push(key);
                    }
                }
                (self.adding, self.open) = (None, None);
                self.soon = sets.then_some((key, Panel::Set(Field::Value), now + 0.12));
            }
            Do::Step(key, step) => {
                // What is told, and which sound, is well as it is; the rest is asked for.
                let asks = !matches!(step, Step::Tell { .. } | Step::Sound { .. } | Step::SoundFile { .. } | Step::Invite | Step::Picture | Step::StatusAsked | Step::Close);
                match (self.steps.iter().position(|k| *k == key), self.elses.iter().position(|k| *k == key)) {
                    (Some(i), _) => self.flow.steps[i] = step,
                    (None, Some(i)) => self.flow.otherwise[i] = step,
                    (None, None) if matches!(self.adding, Some((Add::Else, _))) => {
                        self.flow.otherwise.push(step);
                        self.elses.push(key);
                    }
                    (None, None) => {
                        self.flow.steps.push(step);
                        self.steps.push(key);
                        if key == self.blank {
                            self.blank = self.key();
                        }
                    }
                }
                (self.adding, self.open) = (None, None);
                self.soon = asks.then_some((key, Panel::Set(Field::Value), now + 0.12));
            }
            Do::Remove(key) => {
                let after = self.after(key);
                if let Some(i) = self.checks.iter().position(|k| *k == key) {
                    self.checks.remove(i);
                    self.flow.only_if.remove(i);
                    // The first is joined to nothing.
                    if let Some(first) = self.flow.only_if.first_mut() {
                        *first = first.clone().joined(false);
                    }
                } else if let Some(i) = self.elses.iter().position(|k| *k == key) {
                    self.elses.remove(i);
                    self.flow.otherwise.remove(i);
                } else if let Some(i) = self.steps.iter().position(|k| *k == key) {
                    self.steps.remove(i);
                    self.flow.steps.remove(i);
                }
                if let (Some(over), Some((_, height))) = (after, self.drawn.remove(&key)) {
                    let id = self.key();
                    self.holes.push(Hole { id, over, height: height + GAP });
                }
                self.open = self.open.filter(|(k, _)| *k != key);
            }
            Do::Move(i, down) | Do::MoveElse(i, down) => {
                let main = matches!(d, Do::Move(..));
                let keys = if main { &self.steps } else { &self.elses };
                let j = if down { i + 1 } else { i.wrapping_sub(1) };
                if let (Some(&ka), Some(&kb)) = (keys.get(i), keys.get(j)) {
                    let top = |k: u64| self.drawn.get(&k).copied().unwrap_or_default();
                    let (a, b) = (top(ka), top(kb));
                    // Each starts from where it was and springs to where it goes.
                    let to = |from: (f32, f32), other: (f32, f32)| if from.0 < other.0 { -(other.1 + GAP) } else { other.1 + GAP };
                    let (from_a, from_b) = (to(a, b), to(b, a));
                    let (na, nb) = (self.key(), self.key());
                    self.moved.insert(ka, (na, from_a));
                    self.moved.insert(kb, (nb, from_b));
                    let (keys, steps) = if main { (&mut self.steps, &mut self.flow.steps) } else { (&mut self.elses, &mut self.flow.otherwise) };
                    keys.swap(i, j);
                    steps.swap(i, j);
                }
            }
            Do::Join(i) => {
                if let Some(check) = self.flow.only_if.get_mut(i).filter(|_| i > 0) {
                    *check = check.clone().joined(!check.is_or());
                }
            }
        }
    }

    /// Leaves what is open: a block added and not chosen goes with it, unless `to` is that one.
    fn leave(&mut self, to: Option<u64>) {
        self.open = None;
        self.soon = None;
        if self.adding.is_some_and(|(_, key)| to != Some(key)) {
            self.adding = None;
        }
    }

    /// The block under `key`'s.
    fn after(&self, key: u64) -> Option<u64> {
        let slots = self.slots();
        let at = slots.iter().position(|(k, _)| *k == key)?;
        slots.get(at + 1).map(|(k, _)| *k)
    }

    /// The column, from the top.
    fn slots(&self) -> Vec<(u64, Slot)> {
        let mut out = vec![(START, Slot::Start)];
        if !self.started {
            return out;
        }
        out.extend(self.checks.iter().enumerate().map(|(i, k)| (*k, Slot::Check(i))));
        match self.adding {
            Some((Add::Check, key)) => out.push((key, Slot::NewCheck)),
            _ if self.checks.len() < flows::CHECKS_MOST => out.push((u64::MAX, Slot::AddCheck)),
            _ => {}
        }
        out.extend(self.steps.iter().enumerate().map(|(i, k)| (*k, Slot::Step(i))));
        match self.adding {
            _ if self.steps.is_empty() => out.push((self.blank, Slot::NewStep)),
            Some((Add::Step, key)) => out.push((key, Slot::NewStep)),
            _ if self.steps.len() < flows::STEPS_MOST => out.push((u64::MAX - 1, Slot::AddStep)),
            _ => {}
        }
        // With a check there is an otherwise.
        if self.steps.is_empty() || (self.checks.is_empty() && self.elses.is_empty()) {
            return out;
        }
        out.extend(self.elses.iter().enumerate().map(|(i, k)| (*k, Slot::Else(i))));
        match self.adding {
            Some((Add::Else, key)) => out.push((key, Slot::NewElse)),
            _ if self.elses.len() < flows::STEPS_MOST => out.push((u64::MAX - 2, Slot::AddElse)),
            _ => {}
        }
        out
    }

    /// Draws it. False once it is closed.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut crate::pages::launcher::State) -> bool {
        let ctx = ui.ctx().clone();
        let id = self.id();
        let now = anim::time(&ctx);
        // Escape folds an open block before it closes the window; with nothing chosen yet there is nothing to fold back to.
        if self.open.is_some() && self.started && !popup::any_open(&ctx) && !dialog::is_closing(&ctx, id) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.leave(None);
        }
        if let Some((key, panel, at)) = self.soon {
            if now >= at || !anim::is_live(&ctx) {
                (self.open, self.soon) = (Some((key, panel)), None);
                self.search.clear();
                self.times.clear();
            } else {
                crate::pages::frame_in(&ctx, at - now);
            }
        }
        self.follow(cx);
        let whole = self.whole();
        let sentence = self.sentence();
        let title = flows::plain(&sentence.iter().map(|(t, _)| t.as_str()).collect::<String>());
        let mut acts: Vec<Do> = Vec::new();
        let mut done = false;
        let response = Dialog::new(id, self.origin, &title).sentence(&sentence).width(840.0).least(LEAST).footer(true).show(&ctx, |ui, part| match part {
            Part::Body => self.column(ui, cx, launcher, &mut acts),
            Part::Footer => done |= self.footer(ui, cx, whole),
        });
        for d in acts {
            self.act(d, now);
        }
        self.keep(&ctx, cx);
        if done {
            dialog::close(&ctx, id);
        }
        !response.closed
    }

    /// What the service said of what was sent: the number of a flow it kept.
    fn follow(&mut self, cx: &Cx) {
        if let Some(saved) = cx.snap.automations.saved.as_ref().filter(|s| self.flow.id == 0 && self.token != 0 && s.token == self.token) {
            self.flow.id = saved.id;
        }
    }

    /// A flow made here that only tells the person turns itself on once whole; it, and one that did, keeps each change at once
    /// (a text once it is written).
    fn keep(&mut self, ctx: &egui::Context, cx: &Cx) {
        if self.by_itself && !self.live && self.old.is_none() && self.whole().is_ok() && !self.flow.by_press() {
            self.live = true;
            self.flow.on = true;
        }
        let waits = self.live && self.flow.id == 0 && self.sent.is_some();
        if !self.live || waits || self.flow.by_press() || self.whole().is_err() || ctx.memory(|m| m.focused()).is_some_and(|f| ctx.data(|d| d.get_temp::<bool>(f.with("flow-writes")).unwrap_or(false))) {
            return;
        }
        if self.sent.as_ref().is_none_or(|s| !same_flow(s, &self.flow)) {
            self.send(cx);
        }
    }

    fn send(&mut self, cx: &Cx) {
        self.token = crate::controller::unix_ms();
        cx.ctl.automations(Command::SaveFlow { flow: Box::new(self.flow.clone()), instead_of: None, token: self.token });
        self.sent = Some(self.flow.clone());
    }

    /// Save, or Turn on: a rule or an alert it still is goes back as that, anything more as a flow in its place.
    fn save(&mut self, cx: &Cx) {
        match self.old {
            Some(Old::Rule(_)) => {
                if let Some(rule) = self.flow.to_rule() {
                    cx.ctl.automations(Command::Save { rule });
                    return;
                }
            }
            Some(Old::Watch(id)) => {
                if let Some((friend, when, contains, every)) = self.flow.to_watch() {
                    let as_kept = self.alert.as_ref().is_some_and(|w| (w.friend.as_str(), w.when, w.contains.as_deref(), w.every) == (friend.as_str(), when, contains.as_deref(), every));
                    if !as_kept {
                        // The edited alert goes first: the new one may take its number.
                        cx.ctl.friend_watch(friend_watch::Command::Remove { id });
                        cx.ctl.friend_watch(friend_watch::Command::Watch { friend, when, contains, every });
                    }
                    return;
                }
            }
            None => {
                self.send(cx);
                return;
            }
        }
        self.token = crate::controller::unix_ms();
        let flow = Flow { id: 0, ..self.flow.clone() };
        cx.ctl.automations(Command::SaveFlow { flow: Box::new(flow), instead_of: self.old, token: self.token });
    }

    /// The column of blocks, how long it runs, how a try went, and what it did.
    fn column(&mut self, ui: &mut Ui, cx: &Cx, launcher: &mut crate::pages::launcher::State, acts: &mut Vec<Do>) {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let ctx = ui.ctx().clone();
        let area = ui.available_rect_before_wrap();
        let (left, width) = (area.left(), area.width());
        let labels = if width >= 560.0 { LABELS } else { 0.0 };
        let mut y = area.top();
        // The line that joins the blocks, under them.
        let line = ui.painter().add(Shape::Noop);
        let mut joined: Vec<egui::Rangef> = Vec::new();
        let mut last: Option<(f32, bool)> = None;
        let slots = self.slots();
        for (n, (key, slot)) in slots.iter().copied().enumerate() {
            let id = self.id().with(("block", key));
            let first = n == 0;
            // It comes from under the one over it, the ones below making room.
            let grow = if first { 1.0 } else { anim::spring_from(&ctx, id.with("room"), [0.0], [1.0], Spring::EXPAND)[0].clamp(0.0, 1.0) };
            let come = if first { 1.0 } else { anim::spring_from(&ctx, id.with("in"), [0.0], [1.0], Spring::BOUNCY)[0] };
            self.holes.retain(|h| {
                if h.over != key {
                    return true;
                }
                let left = anim::spring_from(&ctx, self_id(self.serial).with(("hole", h.id)), [h.height], [0.0], Spring::EXPAND)[0];
                y += left.max(0.0);
                left > 0.5
            });
            let shift = self.moved.get(&key).map_or(0.0, |(serial, from)| anim::spring_from(&ctx, self_id(self.serial).with(("moved", *serial)), [*from], [0.0], Spring::EXPAND)[0]);
            let add = matches!(slot, Slot::AddCheck | Slot::AddStep | Slot::AddElse);
            if let Some((_, was_add)) = last {
                y += grow * if add && was_add { 4.0 } else if add || was_add { (GAP_ADD - 28.0) * 0.5 } else { GAP };
            }
            let top = y + shift - 40.0 * (1.0 - come);
            let at = Rect::from_min_size(pos2(left + labels, top), vec2(width - labels, HEAD));
            let mut bu = ui.new_child(UiBuilder::new().max_rect(at).id_salt(id));
            bu.multiply_opacity((come * 1.4 - 0.2).clamp(0.0, 1.0));
            let h = if add {
                self.add_row(&mut bu, at, slot, acts);
                28.0
            } else {
                let h = self.block(&mut bu, cx, launcher, at, key, slot, first, acts);
                if labels > 0.0 {
                    let label = match slot {
                        Slot::Start => tr_ctx("flow", "When"),
                        Slot::Check(0) => tr("Only if"),
                        Slot::NewCheck if self.checks.is_empty() => tr("Only if"),
                        Slot::Check(i) if self.flow.only_if[i].is_or() => tr("Or if"),
                        Slot::Check(_) | Slot::NewCheck => tr("And if"),
                        Slot::Else(0) => tr("Otherwise"),
                        Slot::NewElse if self.elses.is_empty() => tr("Otherwise"),
                        Slot::Step(0) => tr("Do"),
                        Slot::NewStep if self.steps.is_empty() => tr("Do"),
                        _ => tr("Then"),
                    };
                    let words = Txt::new(label, 13.0).weight(weight::MEDIUM);
                    match slot {
                        // "And if" and "Or if" are a press apart.
                        Slot::Check(i) if i > 0 => {
                            let w = (widgets::text_size(&bu, &words).x + 36.0).min(labels - 2.0);
                            let r = Rect::from_min_size(pos2(left - 10.0, top + HEAD * 0.5 - 14.0), vec2(w, 28.0));
                            let lu = ui.new_child(UiBuilder::new().max_rect(r).id_salt((id, "joins")));
                            let resp = lu.interact(r, id.with("joins"), Sense::click());
                            widgets::note_control(&ctx, label, r, true);
                            let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
                            let p = lu.painter();
                            p.rect_filled(r, theme::radius(14.0), theme::mix(theme::white(0.05), theme::white(0.1), hover));
                            widgets::text_truncated(p, pos2(left, r.center().y), Align2::LEFT_CENTER, &words.color(theme::mix(theme::fg_2(), theme::fg(), hover)), r.width() - 34.0);
                            caret(p, pos2(r.right() - 14.0, r.center().y), 0.0);
                            if widgets::activated(&resp) {
                                acts.push(Do::Join(i));
                            }
                            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        }
                        _ => {
                            widgets::text_truncated(bu.painter(), pos2(left, top + HEAD * 0.5), Align2::LEFT_CENTER, &words.color(theme::fg_3()), labels - 12.0);
                        }
                    }
                }
                h
            };
            if let Some((bottom, _)) = last {
                joined.push(egui::Rangef::new(bottom.min(top), top));
            }
            self.drawn.insert(key, (y, h));
            last = Some((top + h, add));
            y += grow * h;
        }
        let x = left + labels + INSET + TILE * 0.5;
        let lines = joined.iter().filter(|r| r.span() > 0.5).map(|r| Shape::rect_filled(Rect::from_min_max(pos2(x - 1.0, r.min), pos2(x + 1.0, r.max)), 0.0, theme::white(0.14))).collect();
        ui.painter().set(line, Shape::Vec(lines));
        ui.allocate_rect(Rect::from_min_max(area.min, pos2(area.right(), y)), Sense::hover());
        if self.started && !self.flow.steps.is_empty() {
            self.runs(ui, left, labels, width);
            self.went(ui, cx, left, labels, width);
        }
    }

    /// The "+" on the line: "Only if…", "Then…".
    fn add_row(&mut self, ui: &mut Ui, at: Rect, slot: Slot, acts: &mut Vec<Do>) {
        let (add, label) = match slot {
            Slot::AddCheck if self.checks.is_empty() => (Add::Check, tr("Only if…")),
            Slot::AddCheck => (Add::Check, tr("And if…")),
            Slot::AddElse if self.elses.is_empty() => (Add::Else, tr("Otherwise…")),
            Slot::AddElse => (Add::Else, tr("Then…")),
            _ => (Add::Step, tr("Then…")),
        };
        let c = pos2(at.left() + INSET + TILE * 0.5, at.top() + 14.0);
        let txt = Txt::new(label, 13.0);
        let w = widgets::text_size(ui, &txt).x;
        let hit = Rect::from_min_max(pos2(c.x - 14.0, at.top()), pos2(c.x + 26.0 + w + 10.0, at.top() + 28.0));
        let resp = ui.interact(hit, ui.scope_id().with(("flow-add", add as u8)), Sense::click());
        widgets::note_control(ui.ctx(), label, hit, true);
        let hover = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
        let p = ui.painter();
        p.circle_filled(c, 14.0, theme::mix(theme::ink_750(), theme::ink_600(), hover));
        widgets::icon(p, c, icons::PLUS, 13.0, theme::mix(theme::fg_2(), theme::fg(), hover));
        widgets::text(p, pos2(c.x + 26.0, c.y), Align2::LEFT_CENTER, &txt.color(theme::mix(theme::fg_3(), theme::fg(), hover)));
        if self.press(&resp) {
            acts.push(Do::Add(add));
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    /// A press by pointer or key; by a key, what opens takes the keyboard.
    fn press(&mut self, resp: &Response) -> bool {
        let pressed = widgets::activated(resp);
        if pressed {
            self.by_key = resp.clicked() && !resp.clicked_by(egui::PointerButton::Primary);
        }
        pressed
    }

    /// One block, its height.
    #[allow(clippy::too_many_arguments)]
    fn block(&mut self, ui: &mut Ui, cx: &Cx, launcher: &mut crate::pages::launcher::State, at: Rect, key: u64, slot: Slot, first: bool, acts: &mut Vec<Do>) -> f32 {
        let ctx = ui.ctx().clone();
        let id = self.id().with(("block", key));
        let open = self.open.filter(|(k, _)| *k == key).map(|(_, p)| p);
        if let Some(panel) = open {
            self.shown.insert(key, panel);
        }
        let panel = self.shown.get(&key).copied();
        // A window that opens with a block open has it open from its first frame: the window itself is what grows.
        let from = if open.is_some() && first && !ctx.data(|d| d.get_temp::<bool>(id.with("seen")).unwrap_or(false)) { 1.0 } else { 0.0 };
        ctx.data_mut(|d| d.insert_temp(id.with("seen"), true));
        let t = anim::spring_from(&ctx, id.with("open"), [from], [if open.is_some() { 1.0 } else { 0.0 }], Spring::EXPAND)[0].max(0.0);
        let empty = matches!(slot, Slot::NewStep | Slot::NewCheck | Slot::NewElse) || (slot == Slot::Start && !self.started);
        let ground = ui.painter().add(Shape::Noop);
        let shadow = ui.painter().add(Shape::Noop);
        let mut hu = ui.new_child(UiBuilder::new().max_rect(at).id_salt("head"));
        let head = self.head(&mut hu, launcher, at, key, slot, empty, open, acts);
        // What it opens into, cut at the block's edge while that moves.
        let mut inner = 0.0;
        if let Some(panel) = panel.filter(|_| t > 0.01) {
            // Never drawn before and open at once (Reduce motion): nothing to cut yet, or its first picture would be empty.
            let known = ctx.data(|d| d.get_temp::<f32>(id.with(("panel-h", panel)))).unwrap_or(if t > 0.98 { 4000.0 } else { 0.0 });
            let body = Rect::from_min_size(pos2(at.left() + INSET, at.top() + head), vec2(at.width() - INSET * 2.0, 4000.0));
            let mut pu = ui.new_child(UiBuilder::new().max_rect(body.translate(vec2(0.0, 10.0 * (1.0 - t.min(1.0))))).id_salt(("panel", panel)));
            let cut = Rect::from_min_max(at.left_top(), pos2(at.right(), at.top() + head + known * t));
            pu.set_clip_rect(cut.intersect(ui.clip_rect()));
            pu.multiply_opacity(((t - 0.3) / 0.6).clamp(0.0, 1.0));
            pu.spacing_mut().item_spacing = vec2(0.0, 0.0);
            if open.is_none() {
                pu.disable();
            }
            match panel {
                Panel::Kinds => self.kinds(&mut pu, cx.snap.automations.chatgpt.allowed, key, slot, acts),
                Panel::Set(field) => self.set(&mut pu, cx, key, slot, field, acts),
            }
            let measured = pu.min_rect().height() + INSET;
            // More of it (a name found, a word more) grows as the rest does.
            inner = anim::spring(&ctx, id.with(("panel-spring", panel)), [measured], Spring::SNAPPY)[0];
            ctx.data_mut(|d| d.insert_temp(id.with(("panel-h", panel)), inner));
        }
        let h = head + inner * t;
        let r = Rect::from_min_size(at.min, vec2(at.width(), h));
        let radius = RADIUS + 4.0 * t.min(1.0);
        let k = t.min(1.0);
        // (One ground open or closed: the fields in it are of the next grey, and would sink into theirs.)
        let fill = if empty { theme::mix(theme::white(0.02), theme::ink_800(), k) } else { theme::ink_800() };
        let p = ui.painter();
        orbiters_ui::widgets::frame_at(&p, ground, r, radius, fill);
        if empty && k < 0.99 {
            p.set(shadow, Shape::rect_stroke(r, theme::radius(radius), egui::Stroke::new(1.0, theme::white(0.09 * (1.0 - k))), egui::StrokeKind::Inside));
        }
        if open.is_some() && t < 0.98 && !first {
            ui.scroll_to_rect(Rect::from_min_size(at.min, vec2(at.width(), head + inner)), None);
        }
        h
    }

    /// A block's own line: its tile, its words and its pills, wrapped where they do not fit. Its height.
    #[allow(clippy::too_many_arguments)]
    fn head(&mut self, ui: &mut Ui, launcher: &mut crate::pages::launcher::State, at: Rect, key: u64, slot: Slot, empty: bool, open: Option<Panel>, acts: &mut Vec<Do>) -> f32 {
        let ctx = ui.ctx().clone();
        let tile = Rect::from_min_size(at.min + vec2(INSET, (HEAD - TILE) * 0.5), vec2(TILE, TILE));
        let (glyph, bits, tint) = match slot {
            Slot::Start if empty => (icons::PLUS, vec![Bit::Words(tr("Choose what starts it").into())], Tint::Plain),
            Slot::Start => (draw::start_glyph(&self.flow.start), start_bits(&self.flow.start), Tint::Accent),
            Slot::Check(i) => (draw::check_glyph(&self.flow.only_if[i]), check_bits(&self.flow.only_if[i]), Tint::Plain),
            Slot::NewCheck => (icons::PLUS, vec![Bit::Words(tr("Choose what must be true").into())], Tint::Plain),
            Slot::Step(i) | Slot::Else(i) => {
                let main = matches!(slot, Slot::Step(_));
                let step = if main { &self.flow.steps[i] } else { &self.flow.otherwise[i] };
                let n = if main { i } else { flows::STEPS_MOST + i };
                let failed = matches!(&self.flow.last, Some(l) if matches!(l.went, Went::Failed { step, .. } if step == n));
                (draw::step_glyph(step), step_bits(step), if failed { Tint::Failed } else { Tint::Accent })
            }
            _ => (icons::PLUS, vec![Bit::Words(tr("Choose what it does").into())], Tint::Plain),
        };
        // The tile and the free part of the line open every kind it can be.
        let whole = Rect::from_min_size(at.min, vec2(at.width(), HEAD));
        let line = ui.interact(whole, ui.scope_id().with("line"), Sense::click());
        let hover = anim::toggle(&ctx, line.id.with("hover"), line.hovered() || line.has_focus(), Spring::SNAPPY);
        if hover > 0.01 && open.is_none() {
            widgets::frame(ui.painter(), whole, RADIUS, theme::white(0.03 * hover));
        }
        if self.press(&line) {
            acts.push(if open == Some(Panel::Kinds) && self.started { Do::Close } else { Do::Open(key, Panel::Kinds) });
        }
        // (One about to open by itself leaves the keyboard to what it opens.)
        let opens = self.soon.as_ref().is_some_and(|(k, ..)| *k == key);
        self.first_focus(&line, empty && open.is_none() && !opens);
        line.on_hover_cursor(egui::CursorIcon::PointingHand);
        draw::tile(ui.painter(), tile, glyph, tint);

        // The menu at the end of what can go or move.
        let mut right = at.right() - INSET;
        if !empty && slot != Slot::Start {
            let r = Rect::from_center_size(pos2(right - 16.0, at.top() + HEAD * 0.5), vec2(32.0, 32.0));
            right = r.left() - 8.0;
            let mut items = vec![Item::new(tr("Remove")).icon(icons::TRASH).danger()];
            let mut does = vec![Do::Remove(key)];
            if let Slot::Step(i) | Slot::Else(i) = slot {
                let main = matches!(slot, Slot::Step(_));
                let goes = |down| if main { Do::Move(i, down) } else { Do::MoveElse(i, down) };
                if i + 1 < if main { self.steps.len() } else { self.elses.len() } {
                    items.insert(0, Item::new(tr("Move down")).icon(icons::ARROW_DOWN));
                    does.insert(0, goes(true));
                }
                if i > 0 {
                    items.insert(0, Item::new(tr("Move up")).icon(icons::ARROW_UP));
                    does.insert(0, goes(false));
                }
            }
            if let Slot::Check(i) = slot {
                if i > 0 {
                    items.insert(0, Item::new(if self.flow.only_if[i].is_or() { tr("Change to “And if”") } else { tr("Change to “Or if”") }).icon(icons::LINK_SIMPLE));
                    does.insert(0, Do::Join(i));
                }
            }
            if let Some(i) = popup::menu_button(ui, ("flow-block", key), r, icons::DOTS_THREE, tr("More"), &items) {
                acts.push(does.swap_remove(i));
            }
        }
        let note = match slot {
            Slot::Step(_) | Slot::Else(_) => self.step(slot).and_then(|step| step_note(&self.flow, step)),
            _ => None,
        };

        let x = tile.right() + 14.0;
        let room = (right - x).max(80.0);
        let strong = |text: &str| Txt::new(text.trim(), 14.0).weight(weight::MEDIUM);
        let people: Vec<Person> = self.flow.start.who().map(|w| w.people().to_vec()).unwrap_or_default();
        let lead = |field: Field| match (field, slot) {
            (Field::Who, Slot::Start) => 26.0,
            _ => 0.0,
        };
        let widths: Vec<f32> = bits
            .iter()
            .map(|b| match b {
                Bit::Words(w) => widgets::text_size(ui, &strong(w)).x.min(room),
                Bit::Value(f, v) => (widgets::text_size(ui, &Txt::new(v, 13.0).weight(weight::SEMIBOLD)).x + 14.0 + 30.0 + lead(*f)).min(room),
            })
            .collect();
        let (offsets, tall) = widgets::flow(&widths, room, 32.0, 8.0);
        let mut head = HEAD.max(tall + (HEAD - 32.0));
        let top = at.top() + (HEAD - 32.0) * 0.5;
        for (i, bit) in bits.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x + offsets[i].x, top + offsets[i].y), vec2(widths[i], 32.0));
            match bit {
                Bit::Words(w) => {
                    let color = if empty { theme::fg_2() } else { theme::fg() };
                    // A comma stands against the value before it.
                    let back = if offsets[i].x > 0.0 && w.starts_with([',', '，', '、']) { 6.0 } else { 0.0 };
                    widgets::text_truncated(ui.painter(), pos2(r.left() - back, r.center().y), Align2::LEFT_CENTER, &strong(w).color(color), r.width() + 1.0);
                }
                Bit::Value(field, value) => {
                    let on = open == Some(Panel::Set(*field));
                    let resp = ui.interact(r, ui.scope_id().with(("pill", i)), Sense::click());
                    widgets::note_control(&ctx, value, r, true);
                    let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered() || resp.has_focus() || on, Spring::SNAPPY);
                    let turn = anim::toggle(&ctx, resp.id.with("turn"), on, Spring::BOUNCY);
                    let p = ui.painter().clone();
                    p.rect_filled(r, theme::radius(16.0), theme::mix(theme::ink_700(), theme::ink_600(), hover));
                    let mut tx = r.left() + 14.0;
                    if lead(*field) > 0.0 {
                        let pic = Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), vec2(22.0, 22.0));
                        match &self.flow.start.who() {
                            Some(Who::Favourites) => widgets::icon(&p, pic.center(), icons::STAR, 14.0, theme::fg_2()),
                            Some(Who::People { .. }) if !people.is_empty() => {
                                let one: Vec<(&str, &str)> = people.iter().take(1).map(|p| (p.id.as_str(), p.name.as_str())).collect();
                                crate::pages::launcher::people_picture(&p, pic, launcher, &one, icons::USERS, true);
                            }
                            _ => widgets::icon(&p, pic.center(), icons::USERS, 14.0, theme::fg_2()),
                        }
                        tx += lead(*field) - 6.0;
                    }
                    widgets::text_truncated(&p, pos2(tx, r.center().y), Align2::LEFT_CENTER, &Txt::new(value, 13.0).weight(weight::SEMIBOLD), r.right() - 28.0 - tx);
                    caret(&p, pos2(r.right() - 17.0, r.center().y), turn);
                    if self.press(&resp) {
                        acts.push(if on { Do::Close } else { Do::Open(key, Panel::Set(*field)) });
                    }
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
            }
        }
        if let Some((glyph, says)) = note {
            let txt = Txt::new(says, 12.5).color(theme::fg_3());
            let w = widgets::text_size(ui, &txt).x + 22.0;
            let used = offsets.last().map_or(0.0, |o| o.x) + widths.last().copied().unwrap_or(0.0);
            // Beside what it does where there is room, else under it.
            let (nx, ny) = if used + 24.0 + w <= room { (right - w, at.top() + HEAD * 0.5) } else { (x, at.top() + HEAD * 0.5 + 24.0) };
            if ny > at.top() + HEAD * 0.5 {
                head = head.max(HEAD + 20.0);
            }
            widgets::icon(ui.painter(), pos2(nx + 7.0, ny), glyph, 13.0, theme::fg_3());
            widgets::text_truncated(ui.painter(), pos2(nx + 22.0, ny), Align2::LEFT_CENTER, &txt, room - 22.0);
        }
        head
    }

    /// The first control drawn in what a key opened takes the keyboard.
    fn first_focus(&mut self, resp: &Response, wanted: bool) {
        if wanted && self.by_key {
            self.by_key = false;
            resp.request_focus();
        }
    }

    /// Every kind a block can be.
    fn kinds(&mut self, ui: &mut Ui, chatgpt: bool, key: u64, slot: Slot, acts: &mut Vec<Do>) {
        match slot {
            Slot::Start => {
                let who = self.flow.start.who().cloned().unwrap_or(Who::Anyone);
                let all = start_choices(&who, chatgpt);
                let now = |s: &Start| match (s, &self.flow.start) {
                    (Start::Friend { when, contains, .. }, Start::Friend { when: w, contains: c, .. }) => {
                        let status = |w: When| !matches!(w, When::Online | When::Offline | When::InWorld | When::Public | When::WithMe);
                        if status(*w) { *when == When::Any && contains.is_some() == (*w == When::Any && c.is_some()) } else { when == w }
                    }
                    // As the first version kept it.
                    (Start::Someone { comes, .. }, Start::Friend { when: When::WithMe, .. }) => *comes,
                    (Start::Someone { comes: a, .. }, Start::Someone { comes: b, .. }) => a == b,
                    (Start::World, Start::Into { .. }) => true,
                    (a, b) => same_kind(a, b),
                };
                let current = all.iter().position(|(_, s)| self.started && now(s));
                if let Some(i) = self.grid(ui, &all.iter().map(|(c, _)| c).collect::<Vec<_>>(), 3, current) {
                    acts.push(if current == Some(i) { Do::Close } else { Do::Start(all[i].1.clone()) });
                }
            }
            Slot::Check(_) | Slot::NewCheck => {
                let all = check_choices(&self.flow.start);
                let mine = if let Slot::Check(i) = slot { self.flow.only_if.get(i) } else { None };
                let current = mine.and_then(|m| all.iter().position(|(_, c)| same_check(c, m)));
                if let Some(i) = self.grid(ui, &all.iter().map(|(c, _)| c).collect::<Vec<_>>(), 3, current) {
                    acts.push(if current == Some(i) { Do::Close } else { Do::Check(key, all[i].1.clone()) });
                }
            }
            _ => {
                let all = step_choices(&self.flow.start, chatgpt);
                let mine = self.step(slot);
                let current = mine.and_then(|m| all.iter().position(|(_, s)| same_kind(s, m)));
                if let Some(i) = self.grid(ui, &all.iter().map(|(c, _)| c).collect::<Vec<_>>(), 3, current) {
                    acts.push(if current == Some(i) { Do::Close } else { Do::Step(key, all[i].1.clone()) });
                }
            }
        }
    }

    fn grid(&mut self, ui: &mut Ui, all: &[&Choice], columns: usize, current: Option<usize>) -> Option<usize> {
        choices(ui, all, columns, current, &mut self.by_key)
    }

    /// What changes one value of a block.
    fn set(&mut self, ui: &mut Ui, cx: &Cx, key: u64, slot: Slot, field: Field, acts: &mut Vec<Do>) {
        match (slot, field) {
            (Slot::Start, Field::Who) => {
                let mut start = self.flow.start.clone();
                let anyone = matches!(start, Start::Someone { .. });
                let Some(who) = start.who_mut() else { return };
                let kind = |w: &Who| match w {
                    Who::People { .. } => 0u8,
                    Who::Favourites => 1,
                    Who::Anyone => 2,
                    Who::Everyone => 3,
                };
                let mut chosen = kind(who);
                let mut options = vec![SegOption::new(0, tr("Friends I choose")), SegOption::new(1, tr("Favourites")), SegOption::new(2, tr("Any friend"))];
                if anyone {
                    options.push(SegOption::new(3, tr("Anyone")));
                }
                if widgets::segmented(ui, "flow-who", &mut chosen, &options, false) {
                    *who = match chosen {
                        0 => Who::People { people: Vec::new() },
                        1 => Who::Favourites,
                        2 => Who::Anyone,
                        _ => Who::Everyone,
                    };
                }
                match who {
                    Who::People { people } => {
                        ui.add_space(12.0);
                        auto_accept::people(ui, "flow-who-people", people, &mut self.search, &friends_of(cx), tr("Add a friend"), 0.0);
                    }
                    Who::Favourites => {
                        ui.add_space(10.0);
                        let n = cx.snap.launcher.friends.iter().filter(|f| !f.favourite_groups.is_empty()).count();
                        let says = if n == 0 { tr("You have no favourite friends in VRChat yet. Those you add to your favourites there count here at once.").to_string() } else { tr_n("{count} friend in your VRChat favourites today", "{count} friends in your VRChat favourites today", n as u64) };
                        auto_accept::para(ui, &says, 12.5, theme::fg_3());
                    }
                    Who::Anyone | Who::Everyone => {}
                }
                if start != self.flow.start {
                    self.flow.start = start;
                }
            }
            (Slot::Start, Field::State) if matches!(self.flow.start, Start::MyStatus { .. }) => {
                let Start::MyStatus { to } = &mut self.flow.start else { return };
                let mut chips = vec![Chip::new(tr("Any")).selected(to.is_none()).id_salt(("flow-my-new", "any"))];
                chips.extend(draw::statuses().iter().map(|(s, name, color)| Chip::new(name).icon(icons::CIRCLE).tone(*color).selected(*to == Some(*s)).id_salt(("flow-my-new", *name))));
                if let Some(at) = chips_row(ui, chips) {
                    *to = at.checked_sub(1).map(|i| automations::STATUSES[i]);
                    acts.push(Do::Close);
                    if self.flow.steps.is_empty() {
                        acts.push(Do::Open(self.blank, Panel::Kinds));
                    }
                }
            }
            (Slot::Start, Field::State) => {
                let Start::Friend { when, contains, .. } = &mut self.flow.start else { return };
                let words_alone = *when == When::Any && contains.is_some();
                let states = [When::Any, When::JoinMe, When::Active, When::AskMe, When::Busy];
                let colors = draw::statuses();
                let chips: Vec<Chip<'_>> = states
                    .iter()
                    .map(|w| {
                        let label = if *w == When::Any { tr("Any") } else { state_name(*w) };
                        let chip = Chip::new(label).selected(when == w).id_salt(("flow-state", w.key()));
                        match colors.iter().find(|c| c.1 == label).filter(|_| *w != When::Any) {
                            Some(c) => chip.icon(icons::CIRCLE).tone(c.2),
                            None => chip,
                        }
                    })
                    .collect();
                if let Some(i) = chips_row(ui, chips) {
                    *when = states[i];
                }
                ui.add_space(12.0);
                caption(ui, tr("Only when their status text says"));
                let mut words = contains.clone().unwrap_or_default();
                let width = ui.available_width();
                let hint = if words_alone { tr("Write the words to look for") } else { tr("Any words, or leave empty") };
                let resp = writes(ui, |ui| widgets::text_field(ui, "flow-words", &mut words, hint, width, false));
                if words.chars().count() > watches::CONTAINS_MOST {
                    words = words.chars().take(watches::CONTAINS_MOST).collect();
                }
                if resp.changed() {
                    // With no status chosen the words are what it waits for: they stay asked for, empty or not.
                    *contains = (!words.is_empty() || words_alone).then_some(words);
                }
            }
            (Slot::Start, Field::World | Field::Access) => {
                let (mut worlds, mut access) = match &self.flow.start { Start::Into { worlds, access } => (worlds.clone(), access.clone()), _ => Default::default() };
                if field == Field::World {
                    let (all, no_world) = (self.worlds(ui.ctx(), cx), self.no_world());
                    pick(ui, "flow-into", &mut worlds, &mut self.search, &all, icons::GLOBE_HEMISPHERE_WEST, tr("Find a world, or paste its link"), no_world);
                    ui.add_space(10.0);
                    auto_accept::para(ui, tr("With none chosen, any world starts it."), 12.5, theme::fg_3());
                } else {
                    let chips = flows::ACCESS.iter().map(|a| Chip::new(flows::access_name(*a)).selected(access.contains(a)).id_salt(("flow-into-kind", *a as u8))).collect();
                    if let Some(at) = chips_row(ui, chips) {
                        let had = access.contains(&flows::ACCESS[at]);
                        access = flows::ACCESS.iter().copied().enumerate().filter(|(i, a)| if *i == at { !had } else { access.contains(a) }).map(|(_, a)| a).collect();
                    }
                    ui.add_space(10.0);
                    auto_accept::para(ui, tr("With none chosen, any kind of instance starts it."), 12.5, theme::fg_3());
                }
                self.flow.start = if worlds.is_empty() && access.is_empty() { Start::World } else { Start::Into { worlds, access } };
            }
            (Slot::Start, Field::Value) if self.flow.start.asked() => self.asked_for(ui),
            (Slot::Start, Field::Value) if matches!(self.flow.start, Start::Midi { .. }) => self.pad(ui, cx, key),
            (Slot::Start, Field::Value) if matches!(self.flow.start, Start::Osc { .. }) => osc_fields::start(ui, cx, &mut self.times, key, &mut self.flow.start),
            (Slot::Start, Field::Value) if self.flow.start.feel().is_some() => feel_fields::start(ui, cx, &mut self.times, key, &mut self.flow.start),
            (Slot::Start, Field::Value) => {
                let all: Vec<flows::Parameter> = self.parameters(cx);
                let read = cx.snap.automations.parameters.is_some();
                let Start::Parameter { name, is } = &mut self.flow.start else { return };
                if parameter(ui, name, &mut self.search, &all, read) {
                    if let Some(p) = all.iter().find(|p| p.name == *name) {
                        *is = if p.kind == flows::Kind::Switch { Goes::On } else { Goes::Changes };
                    }
                }
                if name.is_empty() {
                    return;
                }
                ui.add_space(12.0);
                let n = match is { Goes::Equal { to: n } | Goes::Above { than: n } | Goes::Below { than: n } => *n, _ => flows::ONE / 2 };
                // What it can come to is by what it is: one that is on or off goes above nothing.
                let kind = all.iter().find(|p| p.name == *name).map(|p| p.kind);
                let mut ways = Vec::new();
                if kind != Some(flows::Kind::Number) {
                    ways.extend([(Goes::On, tr("Turns on")), (Goes::Off, tr("Turns off"))]);
                }
                if kind != Some(flows::Kind::Switch) {
                    ways.extend([(Goes::Equal { to: n }, tr("Becomes")), (Goes::Above { than: n }, tr("Goes above")), (Goes::Below { than: n }, tr("Goes below"))]);
                }
                ways.push((Goes::Changes, tr("Changes")));
                // One chosen for another avatar stays offered.
                let chips = ways.iter().map(|(w, l)| Chip::new(l).selected(same_kind(w, is)).id_salt(("flow-goes", *l))).collect();
                if let Some(at) = chips_row(ui, chips) {
                    *is = ways[at].0;
                }
                if let Goes::Equal { to: n } | Goes::Above { than: n } | Goes::Below { than: n } = is {
                    ui.add_space(10.0);
                    number_row(ui, &mut self.times, (key, 2), n, PARAMETER_MOST);
                }
            }
            (Slot::Start, Field::Time) => {
                let Start::At { minute, days } = &mut self.flow.start else { return };
                time_row(ui, &mut self.times, (key, 0), &[], minute);
                ui.add_space(12.0);
                days_row(ui, days, true);
            }
            (Slot::Start, Field::Every) => {
                let Start::Every { minutes } = &mut self.flow.start else { return };
                let mut lengths = vec![5u16, 10, 15, 30, 45, 60, 90, 120, 180, 240, 360];
                if !lengths.contains(minutes) {
                    lengths.push(*minutes);
                    lengths.sort_unstable();
                }
                let names: Vec<String> = lengths.iter().map(|m| length_name(u32::from(*m))).collect();
                let chips = lengths.iter().zip(&names).map(|(m, n)| Chip::new(n).selected(m == minutes).id_salt(("flow-every", *m))).collect();
                if let Some(i) = chips_row(ui, chips) {
                    *minutes = lengths[i];
                }
                ui.add_space(10.0);
                auto_accept::para(ui, tr("Counted from when you turn it on."), 12.5, theme::fg_3());
            }
            (Slot::Check(i), _) => {
                let Some(mut check) = self.flow.only_if.get(i).cloned() else { return };
                self.check(ui, cx, key, slot, check.bare_mut());
                self.flow.only_if[i] = check;
            }
            (Slot::Step(_) | Slot::Else(_), _) => {
                let (friend, came) = (self.flow.start.of_someone(), self.flow.start.brings());
                if self.step(slot).is_some_and(Step::on_orbiters) {
                    return self.on_orbiters(ui, cx, key, slot);
                }
                if self.step(slot).is_some_and(Step::is_new) {
                    return self.also(ui, cx, key, slot, field);
                }
                if let Some(mut step) = self.step(slot).filter(|s| matches!(s, Step::Osc { .. })).cloned() {
                    osc_fields::step(ui, cx, &mut self.times, key, &mut step, self.flow.start.brings());
                    return self.put(slot, step);
                }
                if let Some(mut step) = self.step(slot).filter(|s| matches!(s, Step::Sound { .. } | Step::SoundFile { .. })).cloned() {
                    own_fields::sounds(ui, &mut self.sound, key, &mut step);
                    return self.put(slot, step);
                }
                let worn = match self.step(slot) { Some(Step::Avatar { avatar }) => Some(avatar.clone()), _ => None };
                let avatars = worn.map(|a| self.avatars(ui.ctx(), cx, &[a])).unwrap_or_default();
                let no_avatar = own_fields::no_avatar(&self.search);
                let parameters = matches!(self.step(slot), Some(Step::Parameter { .. })).then(|| self.parameters(cx));
                let switches = self.switches(cx, slot);
                let step = match slot { Slot::Step(i) => self.flow.steps.get_mut(i), Slot::Else(i) => self.flow.otherwise.get_mut(i), _ => None };
                let Some(step) = step else { return };
                match step {
                    Step::Wait { seconds } => {
                        if own_fields::wait(ui, &mut self.times, key, seconds) {
                            acts.push(Do::Close);
                        }
                    }
                    Step::Avatar { avatar } => {
                        one(ui, "flow-avatar", avatar, &mut self.search, &avatars, icons::PERSON_ARMS_SPREAD, own_fields::find_avatar(), no_avatar);
                        own_fields::named(std::slice::from_mut(avatar), &avatars);
                    }
                    Step::State { state } => {
                        let all: Vec<Person> = cx.snap.n4n0.states.avatars.iter().flat_map(|a| a.states.iter().map(move |s| (a, s))).map(|(a, s)| Person::new(&s.id, &a.name.as_ref().filter(|_| !a.worn).map_or_else(|| s.name.clone(), |n| tr!("{state} · {avatar}", state = s.name, avatar = n)))).collect();
                        one(ui, "flow-state-of", state, &mut self.search, &all, icons::BOOKMARK_SIMPLE, tr("Find a state you saved"), tr("No state by that name"));
                        ui.add_space(10.0);
                        auto_accept::para(ui, tr("States are saved in N4N0, on its States page. One goes on only with its own avatar."), 12.5, theme::fg_3());
                    }
                    Step::Picture => {}
                    Step::Music { music } => {
                        let chips = Music::ALL.iter().map(|m| Chip::new(music_name(*m)).selected(m == music).id_salt(("flow-music", *m as u8))).collect();
                        if let Some(at) = chips_row(ui, chips) {
                            *music = Music::ALL[at];
                            acts.push(Do::Close);
                        }
                    }
                    Step::Parameter { name, to, turn } => {
                        let all: Vec<flows::Parameter> = parameters.unwrap_or_default().into_iter().filter(|p| p.sets).collect();
                        if parameter(ui, name, &mut self.search, &all, cx.snap.automations.parameters.is_some()) {
                            if let Some(p) = all.iter().find(|p| p.name == *name) {
                                (*turn, *to) = (p.kind == flows::Kind::Switch, flows::ONE);
                            }
                        }
                        if name.is_empty() {
                            return;
                        }
                        ui.add_space(12.0);
                        let kind = all.iter().find(|p| p.name == *name).map(|p| p.kind);
                        let mut way = if !*turn { 2u8 } else { u8::from(*to == 0) };
                        let mut ways = vec![SegOption::new(0, turn_name(Turn::On)), SegOption::new(1, turn_name(Turn::Off))];
                        if kind != Some(flows::Kind::Switch) || !*turn {
                            ways.push(SegOption::new(2, tr("Set to a number")));
                        }
                        if widgets::segmented(ui, "flow-sets", &mut way, &ways, false) {
                            (*turn, *to) = (way < 2, if way == 1 { 0 } else { flows::ONE });
                        }
                        if !*turn {
                            ui.add_space(10.0);
                            number_row(ui, &mut self.times, (key, 2), to, PARAMETER_MOST);
                        }
                    }
                    Step::Switch { name, turn } => {
                        widgets::segmented(ui, "flow-switch-turn", turn, &[SegOption::new(Turn::On, turn_name(Turn::On)), SegOption::new(Turn::Off, turn_name(Turn::Off)), SegOption::new(Turn::Flip, turn_name(Turn::Flip))], false);
                        ui.add_space(12.0);
                        switch(ui, name, &switches);
                    }
                    Step::Tell { text } => {
                        let width = ui.available_width();
                        writes(ui, |ui| widgets::text_field(ui, "flow-tell", text, tr("Your own words, or leave empty to hear what happened"), width, false));
                        if text.chars().count() > flows::TEXT_MOST {
                            *text = text.chars().take(flows::TEXT_MOST).collect();
                        }
                        ui.add_space(10.0);
                        blanks_row(ui, text, friend, came, flows::TEXT_MOST);
                    }
                    Step::Status { status } => {
                        let chips = draw::statuses().iter().map(|(s, name, color)| Chip::new(name).icon(icons::CIRCLE).tone(*color).selected(s == status).id_salt(("flow-set-status", *name))).collect();
                        if let Some(at) = chips_row(ui, chips) {
                            *status = automations::STATUSES[at];
                            acts.push(Do::Close);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// What changes a check, of "Only if" or one a step waits for.
    fn check(&mut self, ui: &mut Ui, cx: &Cx, key: u64, slot: Slot, check: &mut Check) {
        let friends = friends_of(cx);
        let me = cx.snap.launcher.me.as_ref().map(|m| m.id.clone()).unwrap_or_default();
        let worlds = matches!(check, Check::More(More::World { .. })).then(|| self.worlds(ui.ctx(), cx));
        let no_world = self.no_world();
        let avatars = match &*check { Check::More(More::Avatar { avatars, .. }) => self.avatars(ui.ctx(), cx, avatars), _ => Vec::new() };
        let no_avatar = own_fields::no_avatar(&self.search);
        let switches = self.switches(cx, slot);
        match check {
            Check::Later(_) => {}
            Check::More(More::Switch { name, on }) => {
                widgets::segmented(ui, "flow-switch-is", on, &[SegOption::new(true, tr("Is on")), SegOption::new(false, tr("Is off"))], false);
                ui.add_space(12.0);
                switch(ui, name, &switches);
            }
            Check::Or { .. } => {}
            Check::More(more @ More::Osc { .. }) => osc_fields::check(ui, cx, &mut self.times, key, more),
            Check::More(more @ (More::Frames(_) | More::Ping(_) | More::Silent { .. } | More::Pose { .. })) => feel_fields::check(ui, cx, &mut self.times, key, more),
            Check::More(More::Friend { not }) => {
                yes_or_not(ui, not, tr("A friend"), tr("Not a friend"));
            }
            Check::More(More::WithMe { not }) => {
                yes_or_not(ui, not, tr("In my instance"), tr("Not in my instance"));
            }
            Check::More(More::Favourite { group, not }) => {
                yes_or_not(ui, not, tr("In my favourites"), tr("Not in my favourites"));
                let groups: Vec<Person> = cx.snap.launcher.groups.iter().filter(|g| g.kind == orbiters_core::launcher::GroupKind::Favourite).map(|g| Person::new(&g.id, &g.name)).collect();
                // With one group there is nothing to choose, unless another was chosen when there were more.
                if groups.len() > 1 || group.is_some() {
                    ui.add_space(12.0);
                    let mut all = groups;
                    all.extend(group.iter().filter(|g| !all.iter().any(|a| a.id == g.id)).cloned().collect::<Vec<_>>());
                    let mut chips = vec![Chip::new(tr("Any group")).selected(group.is_none()).id_salt(("flow-group", ""))];
                    chips.extend(all.iter().map(|g| Chip::new(&g.name).icon(icons::STAR).selected(group.as_ref().is_some_and(|c| c.id == g.id)).id_salt(("flow-group", g.id.as_str()))));
                    if let Some(at) = chips_row(ui, chips) {
                        *group = at.checked_sub(1).map(|i| all[i].clone());
                    }
                }
            }
            Check::More(More::Theirs { any_of }) => some_statuses(ui, "flow-their-status", any_of),
            Check::More(More::TheirText { contains, whole } | More::MyText { contains, whole }) => {
                let width = ui.available_width();
                writes(ui, |ui| widgets::text_field(ui, "flow-their-words", contains, tr("Write the words to look for"), width, false));
                clip(contains, watches::CONTAINS_MOST);
                ui.add_space(10.0);
                widgets::segmented(ui, "flow-words-whole", whole, &[SegOption::new(false, tr("Somewhere in it")), SegOption::new(true, tr("Exactly this"))], false);
            }
            Check::More(More::World { worlds: chosen, not }) => {
                yes_or_not(ui, not, tr("In one of these"), tr("In none of these"));
                ui.add_space(12.0);
                pick(ui, "flow-worlds", chosen, &mut self.search, &worlds.unwrap_or_default(), icons::GLOBE_HEMISPHERE_WEST, tr("Find a world, or paste its link"), no_world);
            }
            Check::More(More::Avatar { avatars: chosen, not }) => {
                yes_or_not(ui, not, tr("One of these"), tr("None of these"));
                ui.add_space(12.0);
                pick(ui, "flow-avatars", chosen, &mut self.search, &avatars, icons::PERSON_ARMS_SPREAD, own_fields::find_avatar(), no_avatar);
                own_fields::named(chosen, &avatars);
            }
            Check::More(More::Access { any_of }) => {
                let chips = flows::ACCESS.iter().map(|a| Chip::new(flows::access_name(*a)).selected(any_of.contains(a)).id_salt(("flow-access", *a as u8))).collect();
                if let Some(at) = chips_row(ui, chips) {
                    let had = any_of.contains(&flows::ACCESS[at]);
                    *any_of = flows::ACCESS.iter().copied().enumerate().filter(|(i, a)| if *i == at { !had } else { any_of.contains(a) }).map(|(_, a)| a).collect();
                }
            }
            Check::There(Condition::MyStatus { any_of }) => some_statuses(ui, "flow-my-status", any_of),
            Check::There(Condition::MoreThan { players }) => count_row(ui, players, 0, automations::PLAYERS_MOST - 1, tr("in my instance, me included")),
            Check::There(Condition::FewerThan { players }) => count_row(ui, players, 1, automations::PLAYERS_MOST + 1, tr("in my instance, me included")),
            Check::There(Condition::Present { people } | Condition::Absent { people }) => {
                let mut all = friends;
                for (id, name) in &cx.snap.vrchat.world.players {
                    if automations::is_user_id(id) && *id != me && !all.iter().any(|p| p.id == *id) {
                        all.push(Person::new(id, name));
                    }
                }
                auto_accept::people(ui, "flow-check-people", people, &mut self.search, &all, tr("Add someone"), 0.0);
            }
            Check::Clock(Clock::Between { from, to }) => {
                time_row(ui, &mut self.times, (key, 0), &[tr_ctx("hours", "From")], from);
                ui.add_space(8.0);
                time_row(ui, &mut self.times, (key, 1), &[tr_ctx("hours", "To")], to);
            }
            Check::Clock(Clock::Days { days }) => days_row(ui, days, false),
            Check::Clock(Clock::Date { month, day, year }) => date_row(ui, month, day, year),
            Check::Clock(Clock::Playing) => {}
        }
    }

    /// The name ChatGPT knows it by, and the one thing it may say with it.
    fn asked_for(&mut self, ui: &mut Ui) {
        let Start::Asked { name, takes } = &mut self.flow.start else { return };
        let width = ui.available_width();
        caption(ui, tr("The name ChatGPT sees"));
        writes(ui, |ui| widgets::text_field(ui, "flow-asked-name", name, tr("Such as Good night"), width, false));
        clip(name, asked::NAME_MOST);
        ui.add_space(12.0);
        caption(ui, tr("What it may name with it"));
        let mut now = *takes;
        let options = [None, Some(Takes::Status), Some(Takes::Friend)].map(|t| SegOption::new(t, super::chatgpt::takes_name(t)));
        if widgets::segmented(ui, "flow-asked-takes", &mut now, &options, false) {
            let was = std::mem::replace(takes, now);
            // The status it names is set in place of the one that was, and the other way round.
            for step in self.flow.steps.iter_mut().chain(&mut self.flow.otherwise) {
                match step {
                    Step::Status { .. } if now == Some(Takes::Status) => *step = Step::StatusAsked,
                    Step::StatusAsked if was == Some(Takes::Status) => *step = Step::Status { status: Status::AskMe },
                    _ => {}
                }
            }
        }
        ui.add_space(10.0);
        let says = match now {
            None => tr("Whatever else it writes is not read."),
            Some(Takes::Status) => tr("One of the four statuses. Whatever else it writes is not read."),
            Some(Takes::Friend) => tr("A name, looked for among your friends on this computer. ChatGPT is never told whom it found."),
        };
        auto_accept::para(ui, says, 12.5, theme::fg_3());
    }

    /// The pad, key or knob that starts it: the one that moves while this is open, and what it comes to.
    fn pad(&mut self, ui: &mut Ui, cx: &Cx, key: u64) {
        let Start::Midi { dial, is } = &mut self.flow.start else { return };
        let says = (!dial.device.is_empty()).then(|| dial.says());
        if let Some((device, moved)) = self.ear.show(ui, cx, says.as_deref()) {
            let now = Dial { device, channel: moved.channel, what: moved.what };
            if now != *dial {
                if !same_kind(&now.what, &dial.what) || dial.device.is_empty() {
                    *is = match now.what {
                        What::Note(_) => Goes::On,
                        What::Program => Goes::Equal { to: i64::from(moved.value) * flows::ONE },
                        what => Goes::Above { than: i64::from(what.most() / 2) * flows::ONE },
                    };
                }
                *dial = now;
                self.times.clear();
            }
        }
        if dial.device.is_empty() {
            return;
        }
        ui.add_space(12.0);
        let half = i64::from(dial.what.most() / 2) * flows::ONE;
        let n = match is { Goes::Equal { to: n } | Goes::Above { than: n } | Goes::Below { than: n } => *n, _ => half };
        let mut ways = match dial.what {
            What::Note(_) => vec![(Goes::On, tr("I press it")), (Goes::Off, tr("I let go of it"))],
            What::Program => Vec::new(),
            _ => vec![(Goes::Above { than: n }, tr("Goes above")), (Goes::Below { than: n }, tr("Goes below"))],
        };
        if !matches!(dial.what, What::Note(_)) {
            ways.extend([(Goes::Equal { to: n }, tr("Becomes")), (Goes::Changes, tr("Changes"))]);
        }
        let chips = ways.iter().map(|(w, l)| Chip::new(l).selected(same_kind(w, is)).id_salt(("flow-pad-goes", *l))).collect();
        if let Some(at) = chips_row(ui, chips) {
            *is = ways[at].0;
        }
        if let Goes::Equal { to: n } | Goes::Above { than: n } | Goes::Below { than: n } = is {
            ui.add_space(10.0);
            number_row(ui, &mut self.times, (key, 4), n, f64::from(dial.what.most()));
            *n = (*n).clamp(0, i64::from(dial.what.most()) * flows::ONE);
            ui.add_space(8.0);
            auto_accept::para(ui, &tr!("It goes from 0 to {most}.", most = dial.what.most()), 12.5, theme::fg_3());
        }
    }

    /// Which check it is, and what changes that.
    fn any_check(&mut self, ui: &mut Ui, cx: &Cx, key: u64, slot: Slot, check: &mut Check) {
        let width = ui.available_width();
        let all = check_choices(&self.flow.start);
        let now = all.iter().position(|(_, c)| same_check(c, check));
        let names: Vec<String> = all.iter().map(|(c, _)| capital(c.label)).collect();
        let items: Vec<Item<'_>> = all.iter().zip(&names).map(|((c, _), n)| Item::new(n).icon(c.glyph)).collect();
        let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
        let w = popup::list_width(ui, &items).clamp(240.0, width);
        let shown = now.map_or("", |i| names[i].as_str());
        if let Some(i) = popup::dropdown(ui, "flow-until", Rect::from_min_size(r.min, vec2(w, 36.0)), shown, &items, now, true) {
            if now != Some(i) {
                *check = all[i].1.clone();
                self.search.clear();
                self.times.clear();
            }
        }
        if !matches!(*check, Check::Clock(Clock::Playing)) {
            ui.add_space(12.0);
            self.check(ui, cx, key, slot, check);
        }
    }

    /// One block's values in a card of its own, as the playground has them: `flow` is what starts it and that block alone.
    pub(super) fn card(serial: u64, flow: Flow, by_key: bool) -> Self {
        Editor { by_key, ..Editor::new(serial, Rect::NOTHING, flow, true) }
    }

    /// What changes `field` of the card's block, `starts`: of what starts it. True when the press was all there was to choose.
    pub(super) fn card_value(&mut self, ui: &mut Ui, cx: &Cx, starts: bool, field: Field) -> bool {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut acts = Vec::new();
        match (starts, field, self.steps.first().copied()) {
            (true, ..) => self.set(ui, cx, START, Slot::Start, field, &mut acts),
            (false, Field::Times | Field::Most, _) => self.rounds(ui, field),
            (false, Field::Check(i), Some(key)) => return self.held_check(ui, cx, key, i),
            (false, Field::More, _) => return self.held_more(ui),
            (false, _, Some(key)) => self.set(ui, cx, key, Slot::Step(0), field, &mut acts),
            (false, _, None) => {}
        }
        acts.contains(&Do::Close)
    }

    /// How many rounds, or how long at most, of the card's repeat.
    fn rounds(&mut self, ui: &mut Ui, field: Field) {
        let Some(Step::Loop { how, .. }) = self.flow.steps.first_mut() else { return };
        match how {
            How::Times { times } if field == Field::Times => {
                let mut n = u32::from(*times);
                count_row(ui, &mut n, 1, u32::from(walk::TIMES_MOST), "");
                *times = n as u16;
                ui.add_space(12.0);
                let some = [2u16, 3, 5, 10, 20, 50, 100];
                let names = some.map(|n| n.to_string());
                let chips = some.iter().zip(&names).map(|(n, name)| Chip::new(name).selected(n == times).id_salt(("flow-times", *n))).collect();
                if let Some(at) = chips_row(ui, chips) {
                    *times = some[at];
                }
                ui.add_space(10.0);
                auto_accept::para(ui, tr("A round begins a second after the one before at the soonest."), 12.5, theme::fg_3());
            }
            How::Until { minutes, .. } | How::While { minutes, .. } => {
                let mut all = vec![1u16, 5, 10, 15, 30, 60, 120, 240, 480, 1440];
                if !all.contains(minutes) {
                    all.push(*minutes);
                    all.sort_unstable();
                }
                let names: Vec<String> = all.iter().map(|m| flows::lasts(u32::from(*m) * 60)).collect();
                let chips = all.iter().zip(&names).map(|(m, n)| Chip::new(n).selected(m == minutes).id_salt(("flow-most", *m))).collect();
                if let Some(at) = chips_row(ui, chips) {
                    *minutes = all[at];
                }
                ui.add_space(10.0);
                auto_accept::para(ui, tr("After that it stops repeating, and what comes next goes on."), 12.5, theme::fg_3());
            }
            How::Times { .. } => {}
        }
    }

    /// The checks of the card's block that holds others.
    fn held_checks(&mut self) -> Option<&mut Vec<Check>> {
        match self.flow.steps.first_mut()? {
            Step::If { only_if, .. } => Some(only_if),
            Step::Loop { how: How::Until { checks, .. } | How::While { checks, .. }, .. } => Some(checks),
            _ => None,
        }
    }

    /// One of them: how it is joined to the one before, which it is, its values, and away with it. True once it is gone.
    fn held_check(&mut self, ui: &mut Ui, cx: &Cx, key: u64, i: usize) -> bool {
        let Some(mut check) = self.held_checks().and_then(|c| c.get(i).cloned()) else { return self.held_more(ui) };
        if i > 0 {
            let mut or = check.is_or();
            if widgets::segmented(ui, "flow-held-or", &mut or, &[SegOption::new(false, tr("And if")), SegOption::new(true, tr("Or if"))], false) {
                check = check.joined(or);
            }
            ui.add_space(12.0);
        }
        self.any_check(ui, cx, key, Slot::Step(0), check.bare_mut());
        ui.add_space(14.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let b = Button::new(tr("Remove")).icon(icons::TRASH).variant(Variant::Ghost).size(widgets::Size::Sm).id_salt("flow-held-remove");
        let w = b.desired_width(ui);
        let gone = widgets::activated(&b.show_at(ui, Rect::from_min_size(pos2(r.right() - w, r.top()), vec2(w, 32.0))));
        if let Some(checks) = self.held_checks() {
            if gone {
                checks.remove(i);
                // The first is joined to nothing.
                if let Some(first) = checks.first_mut() {
                    *first = first.clone().joined(false);
                }
            } else {
                checks[i] = check;
            }
        }
        gone
    }

    /// Every check there is; the one pressed is one more of the block's. True then.
    fn held_more(&mut self, ui: &mut Ui) -> bool {
        let all = check_choices(&self.flow.start);
        let Some(i) = self.grid(ui, &all.iter().map(|(c, _)| c).collect::<Vec<_>>(), 2, None) else { return false };
        if let Some(checks) = self.held_checks() {
            checks.push(all[i].1.clone());
        }
        true
    }

    /// How many checks the card's block has.
    pub(super) fn checks_held(&mut self) -> usize {
        self.held_checks().map_or(0, |c| c.len())
    }

    /// The flow itself in a card: its name, how long it runs, how a try went, what it did. `old`: the rule or the alert it is.
    pub(super) fn card_flow(&mut self, ui: &mut Ui, cx: &Cx, old: Option<Old>, tried: Option<u64>) {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        (self.old, self.tried) = (old, tried);
        let width = ui.available_width();
        let hint = flows::plain(&self.flow.sentence());
        let mut name = std::mem::take(&mut self.flow.name);
        writes(ui, |ui| widgets::text_field(ui, "flow-name", &mut name, &hint, width, false));
        clip(&mut name, flows::NAME_MOST);
        self.flow.name = name;
        let left = ui.max_rect().left();
        self.runs(ui, left, 0.0, width);
        self.went(ui, cx, left, 0.0, width);
    }

    /// One of the steps of `flows::also`.
    fn also(&mut self, ui: &mut Ui, cx: &Cx, key: u64, slot: Slot, field: Field) {
        let Some(mut step) = self.step(slot).cloned() else { return };
        let width = ui.available_width();
        let someone = self.flow.start.can_invite();
        let line = |ui: &mut Ui, salt: &str, text: &mut String, hint: &str, most: usize| {
            writes(ui, |ui| widgets::text_field(ui, ("flow-also", salt), text, hint, width, false));
            clip(text, most);
        };
        let saved = tr("VRChat keeps 12 such messages for you, and lets each change once an hour.");
        match &mut step {
            Step::Home { world } => {
                let mut chooses = world.is_some();
                if widgets::segmented(ui, "flow-home", &mut chooses, &[SegOption::new(false, tr("The world I am in")), SegOption::new(true, tr("A world I choose"))], false) {
                    *world = chooses.then(Person::default);
                }
                ui.add_space(12.0);
                match world {
                    Some(world) => {
                        let (worlds, no_world) = (self.worlds(ui.ctx(), cx), self.no_world());
                        one(ui, "flow-home-world", world, &mut self.search, &worlds, icons::GLOBE_HEMISPHERE_WEST, tr("Find a world, or paste its link"), no_world);
                    }
                    None => auto_accept::para(ui, tr("The one you are in when this step comes."), 12.5, theme::fg_3()),
                }
            }
            Step::StatusText { text } => {
                line(ui, "status-text", text, tr("Your status text"), STATUS_TEXT_MAX);
                let recent = cx.snap.launcher.mine.as_ref().map(|m| m.recent_texts.as_slice()).unwrap_or_default();
                let recent: Vec<&String> = recent.iter().filter(|t| !t.trim().is_empty() && *t != text).take(5).collect();
                if !recent.is_empty() {
                    ui.add_space(10.0);
                    let chips = recent.iter().map(|t| Chip::new(t).id_salt(("flow-recent-text", t.as_str()))).collect();
                    if let Some(at) = chips_row(ui, chips) {
                        *text = recent[at].clone();
                    }
                }
            }
            Step::Bio { text } => {
                several_lines(ui, "bio", text, tr("Your whole bio, in place of the one you have"), BIO_MAX);
                let mine = cx.snap.launcher.mine.as_ref().filter(|m| m.loaded && !m.bio.trim().is_empty() && m.bio != *text);
                if let Some(mine) = mine {
                    ui.add_space(10.0);
                    if chips_row(ui, vec![Chip::new(tr("Start from my bio now")).icon(icons::COPY_SIMPLE).id_salt("flow-bio-now")]).is_some() {
                        text.clone_from(&mine.bio);
                    }
                }
            }
            Step::AskInvite { to, text } => {
                if someone {
                    let mut chooses = to.is_some();
                    if widgets::segmented(ui, "flow-ask-whom", &mut chooses, &[SegOption::new(false, tr("Who starts it")), SegOption::new(true, tr("A friend I choose"))], false) {
                        *to = chooses.then(Person::default);
                    }
                    ui.add_space(12.0);
                }
                if let Some(to) = to {
                    one(ui, "flow-ask-friend", to, &mut self.search, &friends_of(cx), icons::USER, tr("Find a friend"), tr("No friend by that name"));
                    ui.add_space(12.0);
                }
                line(ui, "ask", text, tr("A message with it, or leave empty"), MESSAGE_MAX);
                if !text.trim().is_empty() {
                    ui.add_space(8.0);
                    auto_accept::para(ui, saved, 12.5, theme::fg_3());
                }
            }
            Step::Answer { text } => {
                line(ui, "answer", text, tr("Such as In a minute"), MESSAGE_MAX);
                ui.add_space(8.0);
                auto_accept::para(ui, saved, 12.5, theme::fg_3());
            }
            Step::Bring { people } => {
                auto_accept::people(ui, "flow-bring", people, &mut self.search, &friends_of(cx), tr("Add a friend"), 0.0);
                people.truncate(flows::INVITE_MOST);
                ui.add_space(8.0);
                auto_accept::para(ui, tr("Up to five, into the instance you are in when this step comes."), 12.5, theme::fg_3());
            }
            Step::Discord { hook, text, card } => self.discord(ui, cx, hook, text, card),
            Step::Until { minutes, .. } if field == Field::Every => {
                let mut all = vec![1u16, 2, 5, 10, 15, 30, 60];
                if !all.contains(minutes) {
                    all.push(*minutes);
                    all.sort_unstable();
                }
                let names: Vec<String> = all.iter().map(|m| flows::lasts(u32::from(*m) * 60)).collect();
                let chips = all.iter().zip(&names).map(|(m, n)| Chip::new(n).selected(m == minutes).id_salt(("flow-until-most", *m))).collect();
                if let Some(at) = chips_row(ui, chips) {
                    *minutes = all[at];
                }
                ui.add_space(10.0);
                auto_accept::para(ui, tr("Not so by then: what comes after is left out."), 12.5, theme::fg_3());
            }
            Step::Until { check, .. } => self.any_check(ui, cx, key, slot, check),
            _ => {}
        }
        match slot {
            Slot::Step(i) => self.flow.steps[i] = step,
            Slot::Else(i) => self.flow.otherwise[i] = step,
            _ => {}
        }
    }

    /// A post to Discord: the channel, added here once by its address, the words, and whether where the person is goes with them.
    fn discord(&mut self, ui: &mut Ui, cx: &Cx, hook: &mut Hook, text: &mut String, card: &mut bool) {
        let all = &cx.snap.automations.hooks;
        let width = ui.available_width();
        if self.channel.is_none() && all.is_empty() && hook.id.is_empty() {
            self.channel = Some(Default::default());
        }
        if !all.is_empty() {
            let mut chips: Vec<Chip<'_>> = all.iter().map(|h| Chip::new(&h.name).icon(icons::DISCORD_LOGO).selected(h.id == hook.id).id_salt(("flow-hook", h.id.as_str()))).collect();
            chips.push(Chip::new(tr("Add a channel")).icon(icons::PLUS).selected(self.channel.is_some()).id_salt(("flow-hook", "")));
            match chips_row(ui, chips) {
                Some(at) if at < all.len() => (*hook, self.channel) = (all[at].clone(), None),
                Some(_) => self.channel = if self.channel.is_some() { None } else { Some(Default::default()) },
                None => {}
            }
            ui.add_space(12.0);
        }
        // Renamed since, it goes by its name now; one that is gone is chosen again.
        match all.iter().find(|h| h.id == hook.id) {
            Some(now) if now.name != hook.name => hook.name.clone_from(&now.name),
            None if !hook.id.is_empty() && self.channel.is_none() && hook.id != self.added => {
                auto_accept::para(ui, &tr!("“{channel}” is not on this computer: add it again, or choose another.", channel = hook.name), 12.5, theme::WARN);
                ui.add_space(8.0);
                if all.is_empty() {
                    self.channel = Some(Default::default());
                }
            }
            _ => {}
        }
        if let Some((address, name, refused)) = &mut self.channel {
            caption(ui, tr("The address of the channel’s webhook"));
            let resp = writes(ui, |ui| widgets::text_field(ui, "flow-hook-address", address, "https://discord.com/api/webhooks/…", width, true)); // i18n: not shown (an address)
            *refused &= !resp.changed();
            ui.add_space(8.0);
            writes(ui, |ui| widgets::text_field(ui, "flow-hook-name", name, tr("Your name for it, such as Lounge"), width, false));
            clip(name, 40);
            ui.add_space(8.0);
            let read = also::webhook(address);
            let says = if *refused { tr("This is not the address of a Discord webhook") } else { tr("In Discord: the channel’s settings, Integrations, Webhooks, Copy Webhook URL. It stays on this computer, locked away, and is not shown again.") };
            auto_accept::para(ui, says, 12.5, if *refused { theme::WARN } else { theme::fg_3() });
            ui.add_space(10.0);
            let b = Button::new(tr("Add this channel")).icon(icons::PLUS).variant(Variant::Secondary).enabled(!address.trim().is_empty()).id_salt("flow-hook-add");
            let (r, _) = ui.allocate_exact_size(vec2(b.desired_width(ui).min(width), 36.0), Sense::hover());
            if widgets::activated_fresh(&b.show_at(ui, r)) {
                match read {
                    Some((id, _)) => {
                        let called = if name.trim().is_empty() { also::hook_name(&id) } else { name.trim().to_string() };
                        cx.ctl.automations(Command::HookAdd { address: Address(std::mem::take(address)), name: called.clone() });
                        self.added.clone_from(&id);
                        *hook = Hook { id, name: called };
                        self.channel = None;
                    }
                    None => *refused = true,
                }
            }
            return;
        }
        several_lines(ui, "discord", text, tr("What is posted"), also::POST_MOST);
        ui.add_space(10.0);
        blanks_row(ui, text, self.flow.start.of_someone(), self.flow.start.brings(), also::POST_MOST);
        ui.add_space(12.0);
        let (r, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
        let mut su = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.right() - 48.0, r.center().y - 14.0), vec2(48.0, 28.0))));
        widgets::toggle(&mut su, "flow-hook-card", card);
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y - 10.0), Align2::LEFT_CENTER, &Txt::new(tr("With where I am"), 13.5).weight(weight::MEDIUM), r.width() - 64.0);
        widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(tr("The world, the kind of instance, how many are there; the way in only if it is public"), 12.5).color(theme::fg_3()), r.width() - 64.0);
        if all.iter().any(|h| h.id == hook.id) {
            ui.add_space(10.0);
            if chips_row(ui, vec![Chip::new(tr("Forget this channel")).icon(icons::TRASH).id_salt("flow-hook-forget")]).is_some() {
                cx.ctl.automations(Command::HookRemove { id: std::mem::take(hook).id });
            }
        }
    }

    /// A step on the person's Orbiters account.
    fn on_orbiters(&mut self, ui: &mut Ui, cx: &Cx, key: u64, slot: Slot) {
        if !std::mem::replace(&mut self.orbiters, true) {
            cx.ctl.automations(Command::Orbiters);
        }
        let worlds = matches!(self.step(slot), Some(Step::Event { .. })).then(|| self.worlds(ui.ctx(), cx)).unwrap_or_default();
        let no_world = self.no_world();
        let step = match slot { Slot::Step(i) => self.flow.steps.get_mut(i), Slot::Else(i) => self.flow.otherwise.get_mut(i), _ => None };
        let Some(step) = step else { return };
        let st = &cx.snap.automations.chatgpt;
        let width = ui.available_width();
        let line = |ui: &mut Ui, salt: &str, text: &mut String, hint: &str| {
            writes(ui, |ui| widgets::text_field(ui, ("flow-orbiters", salt), text, hint, width, false));
            clip(text, asked::TITLE_MOST);
        };
        // One of Orbiters' lists, or why there is none.
        let from = |ui: &mut Ui, salt: &str, what: &mut Person, search: &mut String, all: Option<&Vec<Person>>, glyph: &str, hint: &str, none: &str| {
            match (all, &st.problem) {
                (Some(all), _) if !all.is_empty() || !what.id.is_empty() => one(ui, salt, what, search, all, glyph, hint, tr("Nothing by that name")),
                (Some(_), _) => auto_accept::para(ui, none, 13.0, theme::fg_2()),
                (None, Some(problem)) => auto_accept::para(ui, problem, 13.0, theme::fg_2()),
                (None, None) => auto_accept::para(ui, tr("Reading them from Orbiters…"), 13.0, theme::fg_3()),
            }
        };
        match step {
            Step::Event { event } => {
                line(ui, "title", &mut event.title, tr("The event’s name"));
                ui.add_space(8.0);
                several_lines(ui, "event", &mut event.text, tr("What it is, in a few words"), asked::TEXT_MOST);
                ui.add_space(12.0);
                caption(ui, tr_ctx("event", "Where"));
                one(ui, "flow-event-world", &mut event.world, &mut self.search, &worlds, icons::GLOBE_HEMISPHERE_WEST, tr("Find a world, or paste its link"), no_world);
                ui.add_space(12.0);
                caption(ui, tr("The next time it is"));
                let mut chips = vec![Chip::new(tr("Any day")).selected(event.day.is_none()).id_salt(("flow-event-day", 7u8))];
                chips.extend((0..7u8).map(|d| Chip::new(flows::day_name(d)).selected(event.day == Some(d)).id_salt(("flow-event-day", d))));
                if let Some(at) = chips_row(ui, chips) {
                    event.day = at.checked_sub(1).map(|d| d as u8);
                }
                ui.add_space(8.0);
                time_row(ui, &mut self.times, (key, 3), &[], &mut event.minute);
                ui.add_space(12.0);
                caption(ui, tr("How long"));
                let names = asked::LASTS.map(|m| length_name(u32::from(m)));
                let chips = asked::LASTS.iter().zip(&names).map(|(m, n)| Chip::new(n).selected(*m == event.lasts).id_salt(("flow-event-lasts", *m))).collect();
                if let Some(at) = chips_row(ui, chips) {
                    event.lasts = asked::LASTS[at];
                }
                // Asked of who plans for several places of a kind: with one, Orbiters takes that.
                let all = st.choices.as_ref().map(|c| c.communities.as_slice()).unwrap_or_default();
                for (kind, says) in [("discord/", tr("Its Discord server")), ("vrchat/", tr("Its VRChat group"))] {
                    let of: Vec<&Person> = all.iter().filter(|p| p.id.starts_with(kind)).collect();
                    if of.len() < 2 {
                        continue;
                    }
                    ui.add_space(12.0);
                    caption(ui, says);
                    let chips = of.iter().map(|p| Chip::new(&p.name).selected(event.places.iter().any(|q| q.id == p.id)).id_salt(("flow-event-place", p.id.as_str()))).collect();
                    if let Some(at) = chips_row(ui, chips) {
                        let had = event.places.iter().any(|q| q.id == of[at].id);
                        event.places.retain(|q| !q.id.starts_with(kind));
                        if !had {
                            event.places.push(of[at].clone());
                        }
                    }
                }
                ui.add_space(12.0);
                auto_accept::para(ui, tr("It is a draft: you look at it and publish it on Orbiters."), 12.5, theme::fg_3());
            }
            Step::Idea { board, title, text } => {
                line(ui, "idea", title, tr("The idea, in a line"));
                ui.add_space(8.0);
                several_lines(ui, "idea", text, tr("More about it, or leave empty"), asked::TEXT_MOST);
                ui.add_space(12.0);
                caption(ui, tr("On the board"));
                from(ui, "flow-idea-board", board, &mut self.search, st.choices.as_ref().map(|c| &c.boards), icons::LIGHTBULB, tr("Find a board"), tr("No board on Orbiters takes your ideas yet."));
            }
            Step::Update { commission, text } => {
                from(ui, "flow-update-of", commission, &mut self.search, st.choices.as_ref().map(|c| &c.commissions), icons::PALETTE, tr("Find a commission"), tr("You have no art or refit commission open on Orbiters."));
                ui.add_space(12.0);
                several_lines(ui, "update", text, tr("What you want to tell them"), asked::TEXT_MOST);
                ui.add_space(10.0);
                auto_accept::para(ui, tr("Whoever the commission is for is told, so it asks you first, every time."), 12.5, theme::fg_3());
            }
            _ => {}
        }
    }

    /// How long it runs: until turned off, once, or for a time.
    fn runs(&mut self, ui: &mut Ui, left: f32, labels: f32, width: f32) {
        // One the person starts runs when they press, each time.
        if self.flow.start == Start::Press {
            return;
        }
        ui.add_space(18.0);
        let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
        let label = tr("Runs");
        let mut x = left + labels;
        if labels > 0.0 {
            widgets::text_truncated(ui.painter(), pos2(left, r.center().y), Align2::LEFT_CENTER, &Txt::new(label, 13.0).weight(weight::MEDIUM).color(theme::fg_3()), labels - 12.0);
        } else {
            x += widgets::text(ui.painter(), pos2(left, r.center().y), Align2::LEFT_CENTER, &Txt::new(label, 13.0).weight(weight::MEDIUM).color(theme::fg_3())).width() + 12.0;
        }
        // Its own order: until turned off, once, the end it was kept with, the lengths.
        let kept = self.flow.until.filter(|_| self.lasts.is_none());
        let mut names = vec![tr("Until I turn it off").to_string(), tr("Once").to_string()];
        names.extend(kept.map(|at| tr!("Until {time}", time = crate::words::local_time_unix(at.max(0) as u64))));
        names.extend(LENGTHS.iter().map(|m| tr!("For {time}", time = length_name(*m))));
        let first = names.len() - LENGTHS.len();
        let chosen = match (self.lasts, kept) {
            (Some(m), _) => first + LENGTHS.iter().position(|l| *l == m).unwrap_or(0),
            (None, Some(_)) => 2,
            _ => usize::from(self.flow.once),
        };
        let items: Vec<Item<'_>> = names.iter().map(|n| Item::new(n)).collect();
        let w = popup::list_width(ui, &items).clamp(180.0, (width - (x - left)).max(180.0));
        let at = Rect::from_min_size(pos2(x, r.top()), vec2(w, 36.0));
        if let Some(i) = popup::dropdown(ui, "flow-runs", at, &names[chosen], &items, Some(chosen), true) {
            let now = (crate::controller::unix_ms() / 1000) as i64;
            match i {
                0 | 1 => (self.flow.once, self.flow.until, self.lasts) = (i == 1, None, None),
                i if i >= first => {
                    let m = LENGTHS[i - first];
                    (self.flow.once, self.flow.until, self.lasts) = (false, Some(now + i64::from(m) * 60), Some(m));
                }
                _ => {}
            }
        }
        if self.flow.start.by_clock() || self.flow.once {
            return;
        }
        // How often at most, beside it where there is room.
        let mut every: Vec<u32> = std::iter::once(0).chain(RESTS.iter().map(|m| m * 60)).collect();
        if !every.contains(&self.flow.rest) {
            every.push(self.flow.rest);
            every.sort_unstable();
        }
        let names: Vec<String> = every.iter().map(|s| if *s == 0 { tr("Every time").to_string() } else { super::rests(*s) }).collect();
        let items: Vec<Item<'_>> = names.iter().map(|n| Item::new(n)).collect();
        let w2 = popup::list_width(ui, &items).clamp(180.0, (width - labels).max(180.0));
        let at = if at.right() + 8.0 + w2 <= left + width {
            Rect::from_min_size(pos2(at.right() + 8.0, r.top()), vec2(w2, 36.0))
        } else {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
            Rect::from_min_size(pos2(x, r.top()), vec2(w2, 36.0))
        };
        if let Some(i) = popup::dropdown(ui, "flow-rests", at, &names[every.iter().position(|s| *s == self.flow.rest).unwrap_or(0)], &items, every.iter().position(|s| *s == self.flow.rest), true) {
            self.flow.rest = every[i];
        }
    }

    /// The parameters of the avatar worn, asked for once.
    fn parameters(&mut self, cx: &Cx) -> Vec<flows::Parameter> {
        if !std::mem::replace(&mut self.looked, true) {
            cx.ctl.automations(Command::Parameters);
        }
        cx.snap.automations.parameters.clone().unwrap_or_default()
    }

    /// The switches the person's flows know, this one's other blocks too, each with whether it is on. The name written in
    /// `slot` is no switch of theirs yet.
    fn switches(&self, cx: &Cx, slot: Slot) -> Vec<(String, bool)> {
        let st = &cx.snap.automations;
        let mut all: Vec<String> = Vec::new();
        let mut own = self.flow.clone();
        match slot {
            Slot::Check(i) if i < own.only_if.len() => drop(own.only_if.remove(i)),
            Slot::Step(i) if i < own.steps.len() => drop(own.steps.remove(i)),
            Slot::Else(i) if i < own.otherwise.len() => drop(own.otherwise.remove(i)),
            _ => {}
        }
        for flow in st.flows.iter().filter(|f| f.id != own.id).chain(std::iter::once(&own)) {
            let turned = flow.all_steps().filter_map(|s| match s { Step::Switch { name, .. } => Some(name), _ => None });
            let checked = flow.checks().filter_map(|c| match c { Check::More(More::Switch { name, .. }) => Some(name), _ => None });
            all.extend(turned.chain(checked).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()));
        }
        all.sort_unstable();
        all.dedup();
        all.into_iter().map(|n| (n.clone(), st.switches.contains(&n))).collect()
    }

    /// The avatars a block may name: the one worn, those with states in N4N0, the favourites, and the one whose ID was pasted, by its name
    /// once VRChat said it and by that ID until then. `chosen`: one of them that still goes by its ID is asked for too.
    fn avatars(&mut self, ctx: &egui::Context, cx: &Cx, chosen: &[Person]) -> Vec<Person> {
        let store = self.favourites.get_or_insert_with(Default::default);
        store.follow(Some(cx.ctl), cx.snap);
        if *store.stage() == crate::avatar_gun_picker::Stage::Loading || store.groups().iter().any(|g| g.avatars.is_none() && g.error.is_none()) {
            crate::pages::frame_in(ctx, 0.25);
        }
        let w = &cx.snap.vrchat.world;
        let mut all: Vec<Person> = Vec::new();
        let mut add = |id: &str, name: &str| {
            if !id.is_empty() && !name.is_empty() && !all.iter().any(|p| p.id == id) {
                all.push(Person::new(id, name));
            }
        };
        if let (Some(id), Some(name)) = (&w.local_avatar_id, &w.avatar_name) {
            add(id, name);
        }
        for a in &cx.snap.n4n0.states.avatars {
            add(&a.id, a.name.as_deref().unwrap_or_default());
        }
        for a in store.groups().iter().filter_map(|g| g.avatars.as_ref()).flatten() {
            add(&a.id, &a.name);
        }
        let pasted = own_fields::avatar_in(&self.search).or_else(|| chosen.iter().find(|p| own_fields::nameless(p)).and_then(|p| own_fields::avatar_in(&p.id)));
        if let Some(id) = pasted.filter(|id| !all.iter().any(|p| p.id == *id)).map(str::to_string) {
            all.push(self.linked(ctx, cx, &id).unwrap_or_else(|| Person::new(&id, &own_fields::by_id(&id))));
        }
        all
    }

    /// The worlds the person was in, the one they are in first: read once, away from the frame.
    fn worlds(&mut self, ctx: &egui::Context, cx: &Cx) -> Vec<Person> {
        let read = self.worlds.get_or_insert_with(|| {
            let read: Arc<Mutex<Vec<Person>>> = Arc::default();
            // Tests read nothing of this computer's (pictures hand theirs in).
            if !cfg!(test) {
                let (to, ctx) = (read.clone(), ctx.clone());
                let _ = std::thread::Builder::new().name("flow-worlds".into()).spawn(move || {
                    let history = orbiters_core::visited::History::load(&orbiters_core::visited::history_file());
                    let mut all: Vec<(u64, Person)> = history.worlds.iter().filter_map(|(id, w)| Some((w.last().unwrap_or(0), Person::new(id, w.name.as_deref().filter(|n| !n.is_empty())?)))).collect();
                    all.sort_by(|a, b| b.0.cmp(&a.0));
                    *to.locked() = all.into_iter().map(|(_, p)| p).collect();
                    ctx.request_repaint();
                });
            }
            read
        });
        let w = &cx.snap.vrchat.world;
        let here = w.world_id.as_deref().zip(w.world_name.as_deref()).filter(|(_, name)| w.in_world && !name.is_empty()).map(|(id, name)| Person::new(id, name));
        let mut all: Vec<Person> = here.into_iter().collect();
        for p in read.locked().iter() {
            if all.first().is_none_or(|h| h.id != p.id) {
                all.push(p.clone());
            }
        }
        if let Some(id) = world_in(&self.search).filter(|id| !all.iter().any(|p| p.id == *id)).map(str::to_string) {
            all.extend(self.linked(ctx, cx, &id));
        }
        all
    }

    /// The world a pasted link is of, or the avatar of an ID, by its name; none: not known yet, or there is none. VRChat is asked once.
    fn linked(&mut self, ctx: &egui::Context, cx: &Cx, id: &str) -> Option<Person> {
        if self.linked.as_ref().is_none_or(|l| l.0 != id) {
            let found: Arc<Mutex<Option<Option<Person>>>> = Arc::default();
            let scope = Scope::of(cx.snap);
            if scope.signed_in() {
                let (to, ctx, ctl, world) = (found.clone(), ctx.clone(), cx.ctl.clone(), id.to_string());
                let _ = std::thread::Builder::new().name("flow-linked".into()).spawn(move || {
                    let asked = if world.starts_with("avtr_") { Request::AvatarCard { id: world.clone() } } else { Request::WorldDetails { world: world.clone() } };
                    let named = match ctl.vrchat_data(scope, asked) {
                        Ok(Answer::WorldDetails(w)) if !w.name.trim().is_empty() => Some(Person::new(&world, w.name.trim())),
                        Ok(Answer::AvatarCard(Some(a))) if !a.name.trim().is_empty() => Some(Person::new(&world, a.name.trim())),
                        _ => None,
                    };
                    *to.locked() = Some(named);
                    ctx.request_repaint();
                });
            } else {
                *found.locked() = Some(None);
            }
            self.linked = Some((id.into(), found));
        }
        self.linked.as_ref().and_then(|l| l.1.locked().clone().flatten())
    }

    /// What is said when nothing of the list goes by what was written.
    fn no_world(&self) -> &'static str {
        match (world_in(&self.search), &self.linked) {
            (None, _) => tr("You were in no world by that name"),
            (Some(id), Some((of, found))) if of == id && found.locked().is_none() => tr("Looking for that world…"),
            _ => tr("No world was found at that link"),
        }
    }

    /// How the last try went, then what the flow did.
    fn went(&mut self, ui: &mut Ui, cx: &Cx, left: f32, labels: f32, width: f32) {
        let st = &cx.snap.automations;
        let ctx = ui.ctx().clone();
        if let Some(t) = st.tried.as_ref().filter(|t| Some(t.token) == self.tried) {
            let mut says = vec![tr!("Tried at {time}.", time = crate::words::local_clock(t.at.max(0) as u64))];
            if self.flow.seen() {
                says.push(tr("What others would see was not sent.").into());
            }
            if self.flow.all_steps().any(Step::on_orbiters) {
                says.push(tr("Nothing was done on Orbiters.").into());
            }
            if let Some(why) = &t.would_not {
                says.push(tr!("On its own it would not run now: {why}", why = why.says()));
            }
            let come = anim::spring_from(&ctx, self.id().with(("tried", t.token)), [0.0], [1.0], Spring::BOUNCY)[0];
            ui.add_space(16.0);
            let g = ui.painter().layout_job(Txt::new(says.join(" "), 13.0).color(theme::fg_2()).line_height(19.0).job(width - labels - 42.0));
            let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y.max(30.0)), Sense::hover());
            let mut p = ui.painter().clone();
            p.multiply_opacity(come.clamp(0.0, 1.0));
            let tile = Rect::from_min_size(pos2(left + labels, r.top()), vec2(30.0, 30.0));
            draw::tile(&p, Rect::from_center_size(tile.center(), tile.size() * (0.7 + 0.3 * come)), icons::CHECK, Tint::Accent);
            p.galley(pos2(tile.right() + 12.0, r.center().y - g.size().y * 0.5), g, theme::fg_2());
            // Under a long flow it is out of sight: the answer to a press comes into view.
            let now = anim::time(&ctx);
            let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(self.id().with(("tried-since", t.token)), || now));
            if now - since < 0.4 {
                ui.scroll_to_rect(r.expand(12.0), None);
                ctx.request_repaint();
            }
        }
        let now = crate::controller::unix_ms() / 1000;
        // Each line: whether it went well, what it says, when.
        let lines: Vec<(bool, String, u64)> = match self.old {
            Some(Old::Rule(id)) => st.history.iter().filter(|a| a.rule == id).take(HISTORY).map(|a| (a.outcome == automations::Outcome::Invited, a.says(), a.at.max(0) as u64)).collect(),
            Some(Old::Watch(_)) => Vec::new(),
            None if self.flow.id == 0 => Vec::new(),
            None => st
                .ran
                .iter()
                .filter(|r| r.flow == self.flow.id)
                .take(HISTORY)
                .map(|r| {
                    let went = crate::controller::flows::went_says(&r.went);
                    let says = if r.people.is_empty() { went } else { tr!("{name}: {what}", name = flows::all_of(&r.people), what = went) };
                    (r.went == Went::Done, says, r.at.max(0) as u64)
                })
                .collect(),
        };
        if lines.is_empty() {
            return;
        }
        ui.add_space(22.0);
        let (r, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
        widgets::text(ui.painter(), pos2(left + labels, r.center().y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("What it did")), 14.0).weight(weight::SEMIBOLD));
        for (well, says, at) in lines {
            let (r, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            let p = ui.painter();
            let (glyph, ink) = if well { (icons::CHECK, theme::accent()) } else { (icons::X, theme::fg_3()) };
            widgets::icon(p, pos2(left + labels + 8.0, r.center().y), glyph, 13.0, ink);
            let when = widgets::text(p, pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, &Txt::new(crate::pages::ago(&ctx, at, now), 12.0).color(theme::fg_3())).width();
            widgets::text_truncated(p, pos2(left + labels + 26.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(says, 13.0).color(theme::fg_2()), width - labels - 26.0 - when - 16.0);
        }
    }

    /// It as it is kept: the account's whose automations these are.
    fn theirs(&self, cx: &Cx) -> Flow {
        Flow { account: super::book(cx.snap).to_string(), ..self.flow.clone() }
    }

    /// Try it now on the left; on the right what keeps it, and what is still missing. Whether it is done with.
    fn footer(&mut self, ui: &mut Ui, cx: &mut Cx, whole: Result<(), &'static str>) -> bool {
        let area = ui.max_rect();
        let ready = whole.is_ok();
        let mut done = false;
        let label = if self.tried.is_some() { tr("Try it again") } else { tr("Try it now") };
        let b = Button::new(label).icon(icons::PLAY).variant(Variant::Secondary).enabled(ready).id_salt("flow-try");
        let try_w = b.desired_width(ui);
        if widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(area.min, vec2(try_w, 40.0)))) {
            let token = crate::controller::unix_ms();
            self.tried = Some(token);
            cx.ctl.automations(Command::Try { flow: Box::new(self.flow.clone()), token });
        }
        let press = self.flow.start == Start::Press;
        let right = if self.live && !self.flow.by_press() && press {
            // Kept as it is made; it runs from the list.
            area.right() + 16.0
        } else if self.live && !self.flow.by_press() {
            // It is on already, and every change is kept as it is made.
            let r = Rect::from_min_size(pos2(area.right() - 48.0, area.center().y - 14.0), vec2(48.0, 28.0));
            let mut su = ui.new_child(UiBuilder::new().max_rect(r));
            widgets::toggle(&mut su, "flow-on", &mut self.flow.on);
            r.left()
        } else {
            let new = self.old.is_none() && (self.flow.id == 0 || self.live);
            let b = Button::new(if new && !press { tr("Turn on") } else { tr("Save") }).variant(Variant::Primary).enabled(ready).id_salt("flow-save");
            let w = b.desired_width(ui);
            let r = Rect::from_min_size(pos2(area.right() - w, area.top()), vec2(w, 40.0));
            if widgets::activated_fresh(&b.show_at(ui, r)) && ready {
                self.flow.on |= new;
                self.save(cx);
                done = true;
            }
            r.left()
        };
        let (says, ink) = match whole {
            // What to choose next is on the block itself.
            Err(_) if !self.started || self.flow.steps.is_empty() => return done,
            Err(why) => (why.to_string(), theme::WARN),
            Ok(()) if super::needs_sign_in(cx.snap, &self.theirs(cx)) => (tr("It needs VRChat: it runs once you are signed in.").to_string(), theme::WARN),
            Ok(()) if self.live && !self.flow.by_press() && press => (tr("Saved. Press Run on the list to start it.").to_string(), theme::fg_3()),
            Ok(()) if self.flow.start.asked() && !cx.snap.automations.chatgpt.on => (tr("ChatGPT may press it once you let it, in the ChatGPT tab.").to_string(), theme::fg_3()),
            Ok(()) if self.flow.start.listens() => (self.flow.start.feel().map(|f| feel_fields::opens_says(cx.snap, &f)).unwrap_or_default(), theme::fg_3()),
            Ok(()) if self.live && !self.flow.by_press() => (on_says(&self.flow).to_string(), theme::fg_3()),
            Ok(()) if self.flow.all_steps().any(|s| matches!(s, Step::Status { .. } | Step::StatusAsked)) => (tr("Your friends see your new status.").to_string(), theme::fg_3()),
            Ok(()) => return done,
        };
        let from = area.left() + try_w + 16.0;
        let g = {
            let mut job = Txt::new(says, 12.5).color(ink).line_height(17.0).job(right - 16.0 - from);
            // What is said of the microphone is said whole.
            (job.wrap.max_rows, job.halign) = (if self.flow.start.listens() { 3 } else { 2 }, egui::Align::RIGHT);
            ui.painter().layout_job(job)
        };
        ui.painter().galley(pos2(right - 16.0, area.center().y - g.size().y * 0.5), g, ink);
        done
    }
}

/// Choices side by side, each group from a line of its own under its name; the one pressed.
pub(super) fn choices(ui: &mut Ui, choices: &[&Choice], columns: usize, current: Option<usize>, by_key: &mut bool) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let (gap, h) = (8.0, 50.0);
    let width = ui.available_width();
    let columns = if width / columns as f32 >= 180.0 { columns } else { 2 };
    let w = (width - gap * (columns as f32 - 1.0)) / columns as f32;
    // Where each stands, and each group's name over its first.
    let (mut places, mut names) = (Vec::new(), Vec::new());
    let (mut y, mut column) = (0.0, 0);
    for (i, c) in choices.iter().enumerate() {
        let new = !c.group.is_empty() && (i == 0 || choices[i - 1].group != c.group);
        if i > 0 && (new || column == columns) {
            (y, column) = (y + h + gap, 0);
        }
        if new {
            y += if i > 0 { 6.0 } else { 0.0 };
            names.push((y, c.group));
            y += 22.0;
        }
        places.push(vec2(column as f32 * (w + gap), y));
        column += 1;
    }
    let (area, _) = ui.allocate_exact_size(vec2(width, y + h), Sense::hover());
    for (y, name) in names {
        widgets::text_truncated(ui.painter(), pos2(area.left(), area.top() + y + 8.0), Align2::LEFT_CENTER, &Txt::new(name, 12.5).color(theme::fg_3()), width);
    }
    let mut picked = None;
    for (i, c) in choices.iter().enumerate() {
        let r = Rect::from_min_size(area.min + places[i], vec2(w, h));
        let resp = ui.interact(r, ui.scope_id().with(("choice", i)), Sense::click());
        widgets::note_control(&ctx, c.label, r, true);
        let on = current == Some(i);
        let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
        let press = anim::toggle(&ctx, resp.id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
        let r = Rect::from_center_size(r.center(), r.size() * (1.0 - 0.03 * press));
        let p = ui.painter();
        let ground = theme::mix(theme::ink_700(), theme::ink_600(), hover);
        widgets::frame(p, r, 14.0, orbiters_ui::retro::chosen(if on { theme::mix(ground, theme::accent(), 0.14) } else { ground }, f32::from(on)));
        let tile = Rect::from_center_size(pos2(r.left() + 12.0 + 16.0, r.center().y), vec2(32.0, 32.0));
        draw::tile(p, tile, c.glyph, if on { Tint::Accent } else { Tint::Plain });
        let x = tile.right() + 12.0;
        let room = r.right() - 10.0 - x;
        let words = capital(c.label);
        let label = Txt::new(&words, 13.0).weight(weight::SEMIBOLD).line_height(17.0);
        let mut job = label.job(room);
        job.wrap.max_rows = 2;
        let g = p.layout_job(job);
        p.galley(pos2(x, r.center().y - g.size().y * 0.5), g, theme::fg());
        // (The first alone: one pressed by key leaves the keyboard to what it opens, not to its neighbour in a panel that closes.)
        if i == 0 && ui.is_enabled() && std::mem::take(by_key) {
            resp.request_focus();
        }
        if widgets::activated(&resp) {
            *by_key = resp.clicked() && !resp.clicked_by(egui::PointerButton::Primary);
            picked = Some(i);
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    picked
}

/// What the footer says of a flow that keeps itself.
fn on_says(flow: &Flow) -> &'static str {
    if !flow.on {
        tr("Off")
    } else if flow.all_steps().all(|s| matches!(s, Step::Tell { .. } | Step::Sound { .. } | Step::SoundFile { .. })) {
        tr("On. It tells you, and does nothing else.")
    } else {
        tr("On. Only you notice what it does.")
    }
}

/// At most once in so many minutes.
const RESTS: [u32; 8] = [1, 5, 15, 30, 60, 180, 720, 1440];

/// The most lines of its history an editor shows.
const HISTORY: usize = 8;

fn self_id(serial: u64) -> Id {
    Id::unique(("flow-editor", serial))
}

/// The account's friends, by name.
fn friends_of(cx: &Cx) -> Vec<Person> {
    cx.snap.launcher.friends.iter().filter(|f| automations::is_user_id(&f.id) && !orbiters_core::service_accounts::is_service(&f.id)).map(|f| Person::new(&f.id, &f.name)).collect()
}

/// A small caret that turns over as `t` goes to 1.
pub(super) fn caret(p: &egui::Painter, c: egui::Pos2, t: f32) {
    let s = 3.6;
    let dy = s * 0.5 * (1.0 - 2.0 * t.clamp(-0.2, 1.2));
    p.line(vec![pos2(c.x - s, c.y - dy), pos2(c.x, c.y + dy), pos2(c.x + s, c.y - dy)], egui::Stroke::new(1.6, theme::fg_2()));
}

pub(super) fn caption(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    widgets::text_truncated(ui.painter(), pos2(r.left(), r.top() + 8.0), Align2::LEFT_CENTER, &Txt::new(text, 12.5).color(theme::fg_3()), r.width());
}

/// A field of the editor where something is written: what it changes is kept once the keyboard leaves it.
pub(super) fn writes(ui: &mut Ui, field: impl FnOnce(&mut Ui) -> Response) -> Response {
    let resp = field(ui);
    ui.ctx().data_mut(|d| d.insert_temp(resp.id.with("flow-writes"), true));
    resp
}

/// At most `most` characters.
pub(super) fn clip(text: &mut String, most: usize) {
    if text.chars().count() > most {
        *text = text.chars().take(most).collect();
    }
}

/// A field of several lines that grows with its text: the dialog's body is the one thing that scrolls.
fn several_lines(ui: &mut Ui, salt: &str, text: &mut String, hint: &str, most: usize) {
    let font = theme::font(13.5, weight::REGULAR);
    writes(ui, |ui| {
        egui::Frame::NONE.fill(theme::ink_750()).corner_radius(theme::radius(12.0)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            let id = ui.scope_id().with(("flow-lines", salt));
            let hint = egui::RichText::new(hint).color(theme::fg_4()).font(font.clone());
            ui.add(egui::TextEdit::multiline(text).id(id).frame(egui::Frame::NONE).char_limit(most).font(font.clone()).text_color(theme::fg()).hint_text(hint).desired_width(ui.available_width()).desired_rows(2))
        }).inner
    });
}

/// The blanks a text may have, each a press that writes it at the end.
fn blanks_row(ui: &mut Ui, text: &mut String, friend: bool, came: bool, most: usize) {
    let mut blanks = vec![(tr("World"), "{world}"), (tr("How many are here"), "{people}"), (tr("Friends here"), "{friends}"), (tr("Kind of instance"), "{instance}"), (tr("My avatar"), "{avatar}"), (tr("Time"), "{time}")];
    if friend {
        blanks.splice(0..0, [(tr("Friend's name"), "{friend}"), (tr("Their status"), "{status}"), (tr("Their status text"), "{text}")]);
    }
    if came {
        blanks.insert(0, (tr("What came"), osc::VALUE));
    }
    let chips = blanks.iter().map(|(l, _)| Chip::new(l).icon(icons::PLUS).id_salt(("flow-blank", *l))).collect();
    if let Some(b) = chips_row(ui, chips) {
        let gap = if text.is_empty() || text.ends_with([' ', '\n']) { "" } else { " " };
        if text.chars().count() + gap.len() + blanks[b].1.len() <= most {
            *text = format!("{text}{gap}{}", blanks[b].1);
        }
    }
}

/// A day of the year: the day and the month from lists, every year or one of the next.
fn date_row(ui: &mut Ui, month: &mut u8, day: &mut u8, year: &mut Option<u16>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let days: Vec<String> = (1..=31u8).filter(|d| also::day_ok(*month, *d)).map(|d| d.to_string()).collect();
    let items: Vec<Item<'_>> = days.iter().map(|d| Item::new(d)).collect();
    let at = Rect::from_min_size(r.min, vec2(84.0, 36.0));
    if let Some(i) = popup::dropdown(ui, "flow-date-day", at, &day.to_string(), &items, Some(usize::from(*day).saturating_sub(1)), true) {
        *day = i as u8 + 1;
    }
    let names: Vec<&str> = (1..=12).map(also::month_name).collect();
    let items: Vec<Item<'_>> = names.iter().map(|n| Item::new(n)).collect();
    let at = Rect::from_min_size(pos2(at.right() + 8.0, r.top()), vec2(170.0, 36.0));
    if let Some(i) = popup::dropdown(ui, "flow-date-month", at, also::month_name(*month), &items, Some(usize::from(*month).saturating_sub(1)), true) {
        *month = i as u8 + 1;
        while !also::day_ok(*month, *day) && *day > 1 {
            *day -= 1;
        }
    }
    ui.add_space(12.0);
    let now = (crate::controller::unix_ms() / 1000) as i64;
    let this = also::date(now.div_euclid(86_400)).0 as u16;
    let mut years = vec![None, Some(this), Some(this + 1)];
    if !years.contains(year) {
        years.push(*year);
    }
    let names: Vec<String> = years.iter().map(|y| y.map_or_else(|| tr("Every year").to_string(), |y| y.to_string())).collect();
    let chips = years.iter().zip(&names).map(|(y, n)| Chip::new(n).selected(y == year).id_salt(("flow-date-year", n.as_str()))).collect();
    if let Some(at) = chips_row(ui, chips) {
        *year = years[at];
    }
}

/// Chips, wrapped; the one pressed.
pub(super) fn chips_row(ui: &mut Ui, chips: Vec<Chip<'_>>) -> Option<usize> {
    let widths: Vec<f32> = chips.iter().map(|c| c.width(ui)).collect();
    let (offsets, h) = widgets::flow(&widths, ui.available_width(), 32.0, 8.0);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let mut pressed = None;
    for (i, chip) in chips.into_iter().enumerate() {
        if chip.show_at(ui, Rect::from_min_size(area.min + offsets[i], vec2(widths[i], 32.0))).pressed {
            pressed = Some(i);
        }
    }
    pressed
}

/// So, or not so.
fn yes_or_not(ui: &mut Ui, not: &mut bool, yes: &str, no: &str) {
    widgets::segmented(ui, "flow-not", not, &[SegOption::new(false, yes), SegOption::new(true, no)], false);
}

/// VRChat's statuses as chips, any number of them on.
fn some_statuses(ui: &mut Ui, salt: &str, any_of: &mut Vec<Status>) {
    let chips = draw::statuses().iter().map(|(s, name, color)| Chip::new(name).icon(icons::CIRCLE).tone(*color).selected(any_of.contains(s)).id_salt((salt, *name))).collect();
    if let Some(at) = chips_row(ui, chips) {
        let status = automations::STATUSES[at];
        let had = any_of.contains(&status);
        *any_of = automations::STATUSES.iter().copied().filter(|s| if *s == status { !had } else { any_of.contains(s) }).collect();
    }
}

/// How many of a list are offered at a time.
const OFFERED: usize = 5;

/// Things chosen from a list by name, each with its ×, and a field that finds more; with nothing written the first few are offered.
#[allow(clippy::too_many_arguments)]
fn pick(ui: &mut Ui, salt: &str, chosen: &mut Vec<Person>, search: &mut String, all: &[Person], glyph: &str, hint: &str, none: &str) {
    if !chosen.is_empty() {
        let chips: Vec<Chip<'_>> = chosen.iter().map(|p| Chip::new(&p.name).icon(glyph).removable(true).id_salt((salt, p.id.as_str()))).collect();
        let width = ui.available_width();
        let widths: Vec<f32> = chips.iter().map(|c| c.width(ui).min(width)).collect();
        let (offsets, h) = widgets::flow(&widths, width, 32.0, 8.0);
        let (area, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
        let mut removed = None;
        for (i, chip) in chips.into_iter().enumerate() {
            if chip.show_at(ui, Rect::from_min_size(area.min + offsets[i], vec2(widths[i], 32.0))).removed {
                removed = Some(i);
            }
        }
        if let Some(i) = removed {
            chosen.remove(i);
        }
        ui.add_space(8.0);
    }
    let width = ui.available_width();
    writes(ui, |ui| widgets::search_field(ui, (salt, "search"), search, hint, width));
    let q = search.trim().to_lowercase();
    let found: Vec<&Person> = all.iter().filter(|p| !chosen.iter().any(|c| c.id == p.id) && (q.is_empty() || p.name.to_lowercase().contains(&q) || (!p.id.is_empty() && q.contains(&p.id.to_lowercase())))).take(OFFERED).collect();
    ui.add_space(6.0);
    if found.is_empty() && !q.is_empty() {
        let (r, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
        widgets::text_truncated(ui.painter(), pos2(r.left() + 4.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(none, 12.5).color(theme::fg_3()), width - 8.0);
    }
    let mut picked = None;
    for p in found {
        let (r, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        let resp = ui.interact(r, ui.scope_id().with((salt, "offer", p.id.as_str())), Sense::click());
        widgets::note_control(ui.ctx(), &p.name, r, true);
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, theme::radius(10.0), theme::white(0.05));
        }
        widgets::icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), icons::PLUS, 13.0, theme::accent());
        widgets::text_truncated(ui.painter(), pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(&p.name, 13.5), r.width() - 40.0);
        if widgets::activated(&resp) {
            picked = Some(p.clone());
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if let Some(p) = picked.filter(|_| chosen.len() < automations::PEOPLE_MOST) {
        chosen.push(p);
        search.clear();
    }
}

/// The world's id in a link to it, or in what was copied with it.
fn world_in(words: &str) -> Option<&str> {
    let from = &words[words.find("wrld_")?..];
    let id = &from[..from.find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_').unwrap_or(from.len())];
    // The whole of one: 36 characters after `wrld_`.
    (id.len() == 41 && orbiters_core::vrchat_log::is_world_id(id)).then_some(id)
}

/// One thing of a list by name: what was chosen with its ×, or the list.
#[allow(clippy::too_many_arguments)]
fn one(ui: &mut Ui, salt: &str, what: &mut Person, search: &mut String, all: &[Person], glyph: &str, hint: &str, none: &str) {
    let mut chosen: Vec<Person> = if what.id.is_empty() { Vec::new() } else { vec![what.clone()] };
    pick(ui, salt, &mut chosen, search, all, glyph, hint, none);
    // One picked beside the one there takes its place.
    let now = chosen.pop().unwrap_or_default();
    if now != *what {
        *what = now;
    }
}

/// A parameter by its name: one of the avatar worn, or written as it is called. Whether another was chosen.
fn parameter(ui: &mut Ui, name: &mut String, search: &mut String, all: &[flows::Parameter], read: bool) -> bool {
    let was = name.clone();
    let mut list: Vec<Person> = all.iter().map(|p| Person::new(&p.name, &p.name)).collect();
    // One the avatar worn does not have can be named all the same.
    let typed = search.trim().to_string();
    if flows::parameter_ok(&typed) && !list.iter().any(|p| p.name == typed) {
        list.push(Person::new(&typed, &typed));
    }
    let mut what = Person::new(name, name);
    one(ui, "flow-parameter", &mut what, search, &list, icons::SLIDERS_HORIZONTAL, tr("Find or write a parameter"), "");
    *name = what.id;
    if all.is_empty() && name.is_empty() {
        ui.add_space(8.0);
        auto_accept::para(ui, if read { tr("Wear the avatar in VRChat on this computer, with OSC on, to choose from its parameters. Or write a name.") } else { tr("Reading your avatar’s parameters…") }, 12.5, theme::fg_3());
    }
    *name != was
}

/// The field of a name still to be written, as a card opens on it: it is written at once, with no press on the field first.
pub(super) const UNNAMED: &str = "flow-unnamed";

/// A switch by its name: one the person's flows know, or a new one.
fn switch(ui: &mut Ui, name: &mut String, all: &[(String, bool)]) {
    let width = ui.available_width();
    let resp = writes(ui, |ui| widgets::text_field(ui, "flow-switch", name, tr("Name it, such as Party"), width, false));
    if name.is_empty() {
        ui.ctx().data_mut(|d| d.insert_temp(Id::new(UNNAMED), resp.id));
    }
    if name.chars().count() > flows::NAME_MOST {
        *name = name.chars().take(flows::NAME_MOST).collect();
    }
    if all.is_empty() {
        ui.add_space(8.0);
        auto_accept::para(ui, tr("A switch is a note your flows leave each other: one turns it on, another looks at it."), 12.5, theme::fg_3());
        return;
    }
    ui.add_space(10.0);
    let names: Vec<String> = all.iter().map(|(n, on)| if *on { tr!("{name} (on)", name = n) } else { n.clone() }).collect();
    let chips = all.iter().zip(&names).map(|((n, _), l)| Chip::new(l).icon(icons::POWER).selected(n == name.trim()).id_salt(("flow-switch", n.as_str()))).collect();
    if let Some(at) = chips_row(ui, chips) {
        *name = all[at].0.clone();
    }
}

/// A number, in thousandths; what is no number leaves the one before.
pub(super) fn number_row(ui: &mut Ui, texts: &mut HashMap<(u64, u8), String>, at: (u64, u8), number: &mut i64, most: f64) {
    let text = texts.entry(at).or_insert_with(|| flows::number(*number));
    let resp = writes(ui, |ui| widgets::text_field(ui, ("flow-number", at.1), text, "", 120.0, false));
    if resp.changed() {
        if let Some(n) = read_number(text, most) {
            *number = n;
        }
    }
    if resp.lost_focus() {
        *text = flows::number(*number);
    }
}

/// The most a parameter goes to.
const PARAMETER_MOST: f64 = 255.0;

/// A number as a person writes one: "0.5", "0,5", "12"; none past `most`.
fn read_number(text: &str, most: f64) -> Option<i64> {
    let n: f64 = text.trim().replace(',', ".").parse().ok()?;
    n.is_finite().then(|| (n.clamp(-most, most) * flows::ONE as f64).round() as i64)
}

/// The days of the week as chips; `every`: none chosen is every day.
fn days_row(ui: &mut Ui, days: &mut Vec<u8>, every: bool) {
    let all = days.is_empty() && every;
    let chips = (0..7u8).map(|d| Chip::new(flows::day_name(d)).selected(all || days.contains(&d)).id_salt(("flow-day", d))).collect();
    if let Some(d) = chips_row(ui, chips) {
        let d = d as u8;
        let mut now: Vec<u8> = if all { (0..7).collect() } else { days.clone() };
        if let Some(at) = now.iter().position(|x| *x == d) {
            now.remove(at);
        } else {
            now.push(d);
        }
        now.sort_unstable();
        // Every day, or none left to take away: every day again.
        *days = if every && now.len() == 7 { Vec::new() } else { now };
    }
}

/// A number of people, with − and +.
fn count_row(ui: &mut Ui, value: &mut u32, low: u32, high: u32, of: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let minus = Rect::from_min_size(pos2(r.left(), r.top() + 2.0), vec2(32.0, 32.0));
    if widgets::activated(&IconButton::new(icons::MINUS, tr("Fewer")).size(32.0, 14.0).backdrop(theme::ink_700()).id_salt("flow-fewer").show_at(ui, minus)) && *value > low {
        *value -= 1;
    }
    widgets::text(ui.painter(), pos2(minus.right() + 26.0, r.center().y), Align2::CENTER_CENTER, &Txt::new(value.to_string(), 15.0).weight(weight::SEMIBOLD));
    let plus = minus.translate(vec2(84.0, 0.0));
    if widgets::activated(&IconButton::new(icons::PLUS, tr("More")).size(32.0, 14.0).backdrop(theme::ink_700()).id_salt("flow-more").show_at(ui, plus)) && *value < high {
        *value += 1;
    }
    widgets::text_truncated(ui.painter(), pos2(plus.right() + 14.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(of, 13.0).color(theme::fg_3()), r.right() - plus.right() - 14.0);
}

/// A time of day, written or a quarter of an hour at a time; after a word, when it has one.
fn time_row(ui: &mut Ui, texts: &mut HashMap<(u64, u8), String>, at: (u64, u8), label: &[&str], minute: &mut u16) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let mut x = r.left();
    if let Some(label) = label.first() {
        widgets::text_truncated(ui.painter(), pos2(x, r.center().y), Align2::LEFT_CENTER, &Txt::new(*label, 13.0).color(theme::fg_2()), 64.0);
        x += 72.0;
    }
    let step = |ui: &mut Ui, x: f32, glyph: &str, label: &str| {
        let b = Rect::from_min_size(pos2(x, r.top() + 2.0), vec2(32.0, 32.0));
        widgets::activated(&IconButton::new(glyph, label).size(32.0, 14.0).backdrop(theme::ink_700()).id_salt(("flow-time", at.1, glyph)).show_at(ui, b))
    };
    let less = step(ui, x, icons::MINUS, tr("Earlier"));
    let mut fu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(x + 42.0, r.top()), vec2(84.0, 36.0))));
    let text = texts.entry(at).or_insert_with(|| flows::clock(*minute));
    let resp = writes(&mut fu, |ui| widgets::text_field(ui, ("flow-time", at.1), text, "", 84.0, false));
    if resp.changed() {
        if let Some(m) = read_time(text) {
            *minute = m;
        }
    }
    let more = step(ui, x + 136.0, icons::PLUS, tr_ctx("hours", "Later"));
    if less || more {
        *minute = if more { (*minute / 15 * 15 + 15) % 1440 } else { (minute.saturating_sub(1) / 15 * 15 + if *minute == 0 { 1425 } else { 0 }) % 1440 };
    }
    if less || more || resp.lost_focus() {
        // As the app writes it, whatever was written: what is not a time leaves the one before.
        *text = flows::clock(*minute);
    }
}

#[cfg(test)]
#[path = "editor_tests.rs"]
mod tests;
