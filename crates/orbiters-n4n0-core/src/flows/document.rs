//! An automation that travels: the document a `.automation` file is, and what is shared and what the store holds (batch 1239;
//! docs/automation-format.md).
//!
//! What is the person's own (a friend, an avatar, the address of a Discord channel…) never goes into one: each is a blank there, that
//! whoever adds it fills in. What comes out of one is a flow that is off; as long as a blank is left it cannot be turned on.

use super::osc::{Arg, Ear, Heard, Mouth};
use super::{form, mine, Check, Flow, More, Start, Step, Who, Wrong, NAME_MOST};
use crate::automations::{Condition, Person};
use crate::senses::poses::{Held, Pose};
use orbiters_i18n::{tr, tr_ctx};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The number of the envelope; it rises only when the envelope itself changes, never for a block.
pub const FORMAT: u64 = 1;
/// The end of a file's name.
pub const EXTENSION: &str = "automation";
pub const LONG_MOST: usize = 512 * 1024;
pub const FLOWS_MOST: usize = 20;
pub const GROUPS_MOST: usize = 20;
pub const BLANKS_MOST: usize = 40;
pub const USES_MOST: usize = 200;
pub const LIST_MOST: usize = 60;
pub const TITLE_MOST: usize = 80;
pub const DESCRIPTION_MOST: usize = 4_000;
const NESTED_MOST: usize = 64;
/// What a blank's id starts with.
const BLANK: &str = "blank:";

/// What of a flow is the person's own. A new kind of block that holds one names it in [`parts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Of {
    Friend,
    Favourites,
    Avatar,
    State,
    Community,
    Board,
    Commission,
    Discord,
    Midi,
    /// A port of this computer something sends to.
    Port,
    /// A program, here or on another device, that is sent to.
    Program,
    /// A sound of their own, kept on their computer and never in the file.
    Sound,
}

impl Of {
    pub const ALL: [Of; 12] = [Of::Friend, Of::Favourites, Of::Avatar, Of::State, Of::Community, Of::Board, Of::Commission, Of::Discord, Of::Midi, Of::Port, Of::Program, Of::Sound];

    /// As a document writes it. Never changed.
    pub fn key(self) -> &'static str {
        match self {
            Of::Friend => "friend", // i18n: not shown (a key)
            Of::Favourites => "favourites", // i18n: not shown (a key)
            Of::Avatar => "avatar", // i18n: not shown (a key)
            Of::State => "state", // i18n: not shown (a key)
            Of::Community => "community", // i18n: not shown (a key)
            Of::Board => "board", // i18n: not shown (a key)
            Of::Commission => "commission", // i18n: not shown (a key)
            Of::Discord => "discord", // i18n: not shown (a key)
            Of::Midi => "midi", // i18n: not shown (a key)
            Of::Port => "port", // i18n: not shown (a key)
            Of::Program => "program", // i18n: not shown (a key)
            Of::Sound => "sound", // i18n: not shown (a key)
        }
    }

    /// What a blank of it is called, as it stands in a sentence, when its maker gave it no name.
    pub fn name(self) -> &'static str {
        match self {
            Of::Friend => tr_ctx("blank", "the friend you choose"),
            Of::Favourites => tr_ctx("blank", "the favourites you choose"),
            Of::Avatar => tr_ctx("blank", "the avatar you choose"),
            Of::State => tr_ctx("blank", "the saved state you choose"),
            Of::Community => tr_ctx("blank", "the community you choose"),
            Of::Board => tr_ctx("blank", "the board you choose"),
            Of::Commission => tr_ctx("blank", "the commission you choose"),
            Of::Discord => tr_ctx("blank", "the Discord channel you choose"),
            Of::Midi => tr_ctx("blank", "the MIDI device you choose"),
            Of::Port => tr_ctx("blank", "the port you choose"),
            Of::Program => tr_ctx("blank", "the program you choose"),
            Of::Sound => tr_ctx("blank", "the sound you choose"),
        }
    }
}

/// Something a flow holds, as [`parts`] finds it.
pub enum Part<'a> {
    /// The person's own: its id, and its name when it was chosen.
    Own(Of, &'a mut String, &'a mut String),
    /// All that is chosen in one place, before each of them.
    Many(Of, &'a mut Vec<Person>),
    /// The same as [`Part::Own`], known by its name alone.
    Named(Of, &'a mut String),
    /// A world: everyone's, and shown before it leaves.
    World(&'a mut Person),
    /// Words the person wrote.
    Words(&'a mut String),
    /// A parameter of an avatar.
    Parameter(&'a mut String),
}

/// Everything in `flow` that names someone or something, or that the person wrote. Every block is named here, so that one added later
/// cannot be forgotten: what it holds must be said before it compiles.
pub fn parts(flow: &mut Flow, f: &mut dyn FnMut(Part<'_>)) {
    fn own(of: Of, p: &mut Person, f: &mut dyn FnMut(Part<'_>)) {
        f(Part::Own(of, &mut p.id, &mut p.name));
    }
    fn all(of: Of, people: &mut Vec<Person>, f: &mut dyn FnMut(Part<'_>)) {
        f(Part::Many(of, &mut *people));
        people.iter_mut().for_each(|p| own(of, p, f));
    }
    fn who(who: &mut Who, f: &mut dyn FnMut(Part<'_>)) {
        match who {
            Who::People { people } => all(Of::Friend, people, f),
            Who::Anyone | Who::Favourites | Who::Everyone => {}
        }
    }
    fn ear(ear: &mut Ear, address: &mut String, is: &mut Heard, f: &mut dyn FnMut(Part<'_>)) {
        if let Ear::Port { port, .. } = ear {
            own(Of::Port, port, f);
        }
        f(Part::Parameter(address));
        if let Heard::Text { text } = is {
            f(Part::Words(text));
        }
    }
    fn held(pose: &mut Pose, f: &mut dyn FnMut(Part<'_>)) {
        match pose {
            Pose::Learnt { name, held } => {
                f(Part::Words(name));
                match held {
                    Held::Parts { parts } => parts.iter_mut().for_each(|p| f(Part::Parameter(&mut p.parameter))),
                    Held::Slot { .. } => {}
                }
            }
            Pose::Any { .. } | Pose::One { .. } => {}
        }
    }
    fn check(c: &mut Check, f: &mut dyn FnMut(Part<'_>)) {
        match c {
            Check::There(Condition::Present { people } | Condition::Absent { people }) => all(Of::Friend, people, f),
            Check::There(Condition::MyStatus { .. } | Condition::MoreThan { .. } | Condition::FewerThan { .. }) | Check::Clock(_) | Check::Later(_) => {}
            Check::Or { or } => check(or, f),
            Check::More(more) => match more {
                More::Favourite { group: Some(group), .. } => own(Of::Favourites, group, f),
                More::Avatar { avatars, .. } => all(Of::Avatar, avatars, f),
                More::World { worlds, .. } => worlds.iter_mut().for_each(|w| f(Part::World(w))),
                More::TheirText { contains, .. } | More::MyText { contains, .. } | More::Switch { name: contains, .. } => f(Part::Words(contains)),
                More::Osc { from, address, is, .. } => ear(from, address, is, f),
                More::Pose { pose, .. } => held(pose, f),
                More::Friend { .. } | More::Favourite { group: None, .. } | More::Theirs { .. } | More::WithMe { .. } | More::Access { .. } | More::Frames(_) | More::Ping(_) | More::Silent { .. } => {}
            },
        }
    }
    fn step(s: &mut Step, f: &mut dyn FnMut(Part<'_>)) {
        match s {
            Step::Tell { text } | Step::StatusText { text } | Step::Bio { text } | Step::Answer { text } | Step::Switch { name: text, .. } => f(Part::Words(text)),
            Step::State { state } => own(Of::State, state, f),
            Step::Avatar { avatar } => own(Of::Avatar, avatar, f),
            Step::SoundFile { sound } => own(Of::Sound, sound, f),
            Step::Parameter { name, .. } => f(Part::Parameter(name)),
            Step::Event { event } => {
                f(Part::Words(&mut event.title));
                f(Part::Words(&mut event.text));
                f(Part::World(&mut event.world));
                all(Of::Community, &mut event.places, f);
            }
            Step::Idea { board, title, text } => {
                own(Of::Board, board, f);
                f(Part::Words(title));
                f(Part::Words(text));
            }
            Step::Update { commission, text } => {
                own(Of::Commission, commission, f);
                f(Part::Words(text));
            }
            Step::Home { world: Some(world) } => f(Part::World(world)),
            Step::AskInvite { to, text } => {
                to.iter_mut().for_each(|p| own(Of::Friend, p, f));
                f(Part::Words(text));
            }
            Step::Bring { people } => all(Of::Friend, people, f),
            Step::Discord { hook, text, .. } => {
                f(Part::Own(Of::Discord, &mut hook.id, &mut hook.name));
                f(Part::Words(text));
            }
            Step::Osc { to, address, values } => {
                if let Mouth::Program { program } = to {
                    own(Of::Program, program, f);
                }
                f(Part::Parameter(address));
                values.iter_mut().for_each(|v| if let Arg::Text { to } = v { f(Part::Words(to)) });
            }
            Step::Until { check: c, .. } => check(c, f),
            Step::Loop { how, steps } => {
                match how {
                    super::walk::How::Until { checks, .. } | super::walk::How::While { checks, .. } => checks.iter_mut().for_each(|c| check(c, f)),
                    super::walk::How::Times { .. } => {}
                }
                steps.iter_mut().for_each(|s| step(s, f));
            }
            Step::Group { name, steps, .. } => {
                f(Part::Words(name));
                steps.iter_mut().for_each(|s| step(s, f));
            }
            Step::If { only_if, steps, otherwise } => {
                only_if.iter_mut().for_each(|c| check(c, f));
                steps.iter_mut().chain(otherwise).for_each(|s| step(s, f));
            }
            Step::Sound { .. } | Step::Status { .. } | Step::Invite | Step::Wait { .. } | Step::Picture | Step::Music { .. } | Step::StatusAsked | Step::Home { world: None } | Step::Close | Step::Stop | Step::Later(_) => {}
        }
    }
    f(Part::Words(&mut flow.name));
    match &mut flow.start {
        Start::Friend { who: w, contains, .. } => {
            who(w, f);
            contains.iter_mut().for_each(|c| f(Part::Words(c)));
        }
        Start::InviteRequest { who: w } | Start::Someone { who: w, .. } | Start::Invited { who: w } => who(w, f),
        Start::Into { worlds, .. } => worlds.iter_mut().for_each(|w| f(Part::World(w))),
        Start::Parameter { name, .. } => f(Part::Parameter(name)),
        Start::Asked { name, .. } => f(Part::Words(name)),
        Start::Midi { dial, .. } => f(Part::Named(Of::Midi, &mut dial.device)),
        Start::Osc { from, address, is } => ear(from, address, is, f),
        Start::Pose { pose } => held(pose, f),
        Start::Said { phrases, .. } => phrases.iter_mut().for_each(|p| f(Part::Words(p))),
        Start::At { .. } | Start::Every { .. } | Start::World | Start::MyStatus { .. } | Start::Press | Start::Later(_) => {}
        Start::Frames(_) | Start::Ping(_) | Start::Freeze { .. } | Start::Silent { .. } | Start::Dropped => {}
    }
    flow.only_if.iter_mut().for_each(|c| check(c, f));
    flow.steps.iter_mut().chain(&mut flow.otherwise).for_each(|s| step(s, f));
}

/// Whether `id` is that of a blank.
pub fn is_blank(id: &str) -> bool {
    id.starts_with(BLANK)
}

/// Leaves open whatever would be the person's own in what a document says. An id there that is no blank of its is what a file written by hand
/// (or to do harm) says is theirs, under a name it chose: each such id is a blank of our own, called what it is. What [`Document::of`] writes
/// has none of these: it leaves out even an empty one.
struct Opens {
    /// The ids that are blanks, never given again.
    taken: BTreeSet<String>,
    made: HashMap<(Of, String), String>,
    last: usize,
}

impl Opens {
    fn new(taken: BTreeSet<String>) -> Self {
        Opens { taken, made: HashMap::new(), last: 0 }
    }

    /// `is_open`: whether an id is a blank of that kind already.
    fn open(&mut self, flow: &mut Flow, is_open: impl Fn(Of, &str) -> bool) {
        parts(flow, &mut |part| {
            let (of, id, name) = match part {
                Part::Own(of, id, name) => (of, id, Some(name)),
                Part::Named(of, id) => (of, id, None),
                Part::Many(..) | Part::World(_) | Part::Words(_) | Part::Parameter(_) => return,
            };
            if is_open(of, id) {
                return;
            }
            let (taken, last) = (&self.taken, &mut self.last);
            let blank = self.made.entry((of, std::mem::take(id))).or_insert_with(|| loop {
                *last += 1;
                let next = format!("{BLANK}{last}");
                if !taken.contains(&next) {
                    break next;
                }
            });
            id.clone_from(blank);
            if let Some(name) = name {
                *name = of.name().into();
            }
        });
    }
}

/// Something left open for whoever adds the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blank {
    /// `blank:1`.
    pub id: String,
    /// What kind of thing; none: a kind of a later version, that cannot be chosen here.
    pub of: Option<Of>,
    /// That kind as it is written.
    pub key: String,
    /// What its maker called it; empty: [`Of::name`], in the reader's own language.
    pub name: String,
}

impl Blank {
    pub fn says(&self) -> &str {
        if self.name.is_empty() { self.of.map_or("…", Of::name) } else { &self.name }
    }
}

/// What the blanks `flow` still has are, each once.
pub fn left_open(flow: &Flow) -> Vec<Blank> {
    let mut out: Vec<Blank> = Vec::new();
    parts(&mut flow.clone(), &mut |part| {
        let (of, id, name) = match part {
            Part::Own(of, id, name) => (of, &*id, name.clone()),
            Part::Named(of, id) => (of, &*id, String::new()),
            _ => return,
        };
        if id.starts_with(BLANK) && !out.iter().any(|b| b.id == *id) {
            out.push(Blank { id: id.clone(), of: Some(of), key: of.key().into(), name });
        }
    });
    out
}

/// `flow` with what was chosen for its blanks, by their id; one of the wrong kind stays open.
pub fn fill_in(flow: &mut Flow, chosen: &BTreeMap<String, (Of, Person)>) {
    parts(flow, &mut |part| match part {
        Part::Own(of, id, name) => {
            if let Some((_, to)) = chosen.get(id.as_str()).filter(|c| c.0 == of) {
                (*id, *name) = (to.id.clone(), to.name.clone());
            }
        }
        Part::Named(of, id) => {
            if let Some((_, to)) = chosen.get(id.as_str()).filter(|c| c.0 == of) {
                *id = to.name.clone();
            }
        }
        _ => {}
    });
}

/// What was chosen for a blank in `now`, a part of a flow that was `was`: by the blank's id. The blank is taken out where what was chosen
/// stands beside it, as in a list of people.
pub fn chosen(was: &Flow, now: &mut Flow) -> BTreeMap<String, (Of, Person)> {
    fn owns(flow: &Flow) -> Vec<(Of, Person)> {
        let mut out = Vec::new();
        parts(&mut flow.clone(), &mut |part| match part {
            Part::Own(of, id, name) => out.push((of, Person::new(id, name))),
            Part::Named(of, id) => out.push((of, Person::new(id, id))),
            _ => {}
        });
        out
    }
    let before = owns(was);
    let mut open = left_open(was);
    let mut out = BTreeMap::new();
    if open.is_empty() {
        return out;
    }
    for (of, p) in owns(now) {
        if p.id.is_empty() || p.id.starts_with(BLANK) || before.iter().any(|b| b.0 == of && b.1.id == p.id) || out.values().any(|o: &(Of, Person)| o.0 == of && o.1.id == p.id) {
            continue;
        }
        if let Some(at) = open.iter().position(|b| b.of == Some(of)) {
            out.insert(open.remove(at).id, (of, p));
        }
    }
    parts(now, &mut |part| {
        if let Part::Many(of, all) = part {
            for (blank, (kind, p)) in out.iter().filter(|o| o.1.0 == of) {
                debug_assert!(*kind == of);
                if all.iter().any(|a| a.id == p.id) {
                    all.retain(|a| a.id != *blank);
                }
            }
        }
    });
    out
}

/// What the person looks over before a document leaves: the worlds in it, the parameters, and every text they wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub worlds: Vec<Person>,
    pub parameters: Vec<String>,
    pub texts: Vec<Text>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub text: String,
    /// The name in it of someone or something that was itself left out.
    pub names: Option<String>,
    /// It holds an id of VRChat's or a Discord address: Orbiters takes no document with one.
    pub personal: bool,
}

impl Text {
    /// `own`: the names of what is left out, in small letters.
    fn of(text: String, own: &[String]) -> Text {
        let low = text.to_lowercase();
        // (A name of one or two letters is in too many words to say anything.)
        let names = own.iter().find(|n| n.chars().count() > 2 && !n.starts_with(BLANK) && low.contains(n.as_str())).cloned();
        Text { names, personal: personal(&text), text }
    }
}

/// Whether `text` holds the id of someone or of an avatar of VRChat's, or the address of a Discord channel, as the server looks for them.
fn personal(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    let uuid = |s: &str| {
        let b = s.as_bytes();
        b.len() >= 36 && b[..36].iter().enumerate().all(|(at, c)| if matches!(at, 8 | 13 | 18 | 23) { *c == b'-' } else { c.is_ascii_hexdigit() })
    };
    low.contains("/api/webhooks/") || ["usr_", "avtr_"].iter().any(|kind| low.match_indices(kind).any(|(at, _)| uuid(&low[at + kind.len()..])))
}

/// What `flow` does, apart from what is the person's own in it, its name and how it is doing: the same for everyone who added it and
/// changed nothing but what they were asked to choose.
pub fn shape(flow: &Flow) -> String {
    let mut flow = flow.clone();
    flow.name.clear();
    parts(&mut flow, &mut |part| match part {
        Part::Many(_, all) => all.truncate(1),
        Part::Own(_, id, name) => {
            id.clear();
            name.clear();
        }
        Part::Named(_, id) => id.clear(),
        Part::World(w) => w.name.clear(),
        Part::Words(_) | Part::Parameter(_) => {}
    });
    for list in [&mut flow.steps, &mut flow.otherwise] {
        mine::each(list, &mut |id, _, _| id.clear());
    }
    let mut value = serde_json::to_value(&flow).unwrap_or_default();
    if let Some(fields) = value.as_object_mut() {
        OWN.iter().chain(&["kind"]).for_each(|f| drop(fields.remove(*f)));
    }
    let mut out = String::new();
    canonical(&value, &mut out);
    Sha256::digest(out.as_bytes()).iter().map(|b| format!("{b:02x}")).collect() // i18n: not shown (a key)
}

/// Fills in `next`, a newer version of `was`, with what was chosen for `was` in `now`: where a blank of the new one is surely the same. That
/// is when its maker calls it the same, or when each has one of that kind alone. The others stay open.
pub fn carry(was: &Flow, now: &Flow, next: &mut Flow) {
    let (old, new) = (left_open(was), left_open(next));
    let had = chosen(was, &mut now.clone());
    let alone = |all: &[Blank], b: &Blank| all.iter().filter(|o| o.of == b.of).count() == 1;
    let own_name = |b: &Blank| !b.name.is_empty() && b.of.is_none_or(|of| of.name() != b.name);
    let mut out = BTreeMap::new();
    for b in &new {
        let named = || { let mut same = old.iter().filter(|o| own_name(o) && o.of == b.of && o.name == b.name); same.next().filter(|_| same.next().is_none()) };
        let only = || old.iter().find(|o| o.of == b.of && alone(&old, o) && alone(&new, b));
        if let Some(value) = named().or_else(only).and_then(|o| had.get(&o.id)) {
            out.insert(b.id.clone(), value.clone());
        }
    }
    fill_in(next, &out);
}

/// A document, read or made.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub title: String,
    pub description: String,
    /// The language those are in (`en`).
    pub language: String,
    /// The version of N4N0 that made it.
    pub made_with: String,
    /// Its own, when it was shared or published; none: a file.
    pub id: Option<String>,
    pub release: u64,
    pub blanks: Vec<Blank>,
    /// Its flows as they are written, and the groups they use.
    flows: Vec<Value>,
    groups: Vec<Value>,
    /// The first version of N4N0 that runs each block, by the block's name.
    uses: BTreeMap<String, String>,
    needs: u64,
    /// What else the envelope said, of a later version: kept.
    more: Map<String, Value>,
}

/// Why a file is not opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    TooLong,
    /// Not an automation, or a broken one.
    NotOne,
    /// Its contents are not the ones its number was given for.
    Changed,
    /// Of a later envelope: what it is called is all that can be said.
    Newer { title: String, made_with: String },
}

impl Refused {
    pub fn says(&self) -> String {
        match self {
            Refused::TooLong => tr("This file is too large to be an automation").into(),
            Refused::NotOne => tr("This file is not an automation, or it is damaged").into(),
            Refused::Changed => tr("This automation was changed after it was shared, or it is damaged").into(),
            Refused::Newer { .. } => tr("This automation needs a newer N4N0").into(),
        }
    }
}

/// What a flow says of itself on this computer and never in a document.
const OWN: [&str; 10] = ["id", "account", "on", "since", "until", "by", "made_at", "stopped", "ran", "last"];
/// What no document may say: one that does was made to do harm, or by mistake holds what is someone's own.
const NEVER: [&str; 3] = ["account", "on", "last"];

impl Document {
    /// A document of `flows`, without anything of the person's own; and what each of its blanks stands for here, which is not in it.
    pub fn of(flows: &[Flow], title: &str, language: &str, made_with: &str) -> Result<(Document, Vec<String>), Wrong> {
        if flows.is_empty() || flows.len() > FLOWS_MOST {
            return Err(tr("Choose from 1 to 20 automations"));
        }
        if flows.iter().any(Flow::later) {
            return Err(tr("It has a block of a newer N4N0"));
        }
        let mut blanks: Vec<(Of, String, Blank)> = Vec::new();
        let mut own: Vec<String> = Vec::new();
        let mut blank = |of: Of, id: &str, name: Option<&str>| {
            if let Some(b) = blanks.iter().find(|b| b.0 == of && b.1 == id) {
                return b.2.clone();
            }
            let name_here = name.unwrap_or(id);
            // One that came with a name for a blank keeps it: it is no one's.
            let name = name.filter(|n| id.starts_with(BLANK) && !Of::ALL.iter().any(|o| o.name() == *n)).unwrap_or_default();
            let made = Blank { id: format!("{BLANK}{}", blanks.len() + 1), of: Some(of), key: of.key().into(), name: name.into() };
            own.push(name_here.into());
            blanks.push((of, id.into(), made.clone()));
            made
        };
        let (mut out, mut groups) = (Vec::new(), Vec::new());
        let (mut needs, mut uses) = (1, BTreeMap::new());
        for flow in flows {
            let mut flow = flow.clone();
            parts(&mut flow, &mut |part| match part {
                Part::Own(of, id, name) => {
                    let b = blank(of, id, Some(name));
                    (*id, *name) = (b.id, b.name);
                }
                Part::Named(of, id) => *id = blank(of, id, None).id,
                Part::Many(..) | Part::World(_) | Part::Words(_) | Part::Parameter(_) => {}
            });
            flow.kind = flow.needs();
            needs = needs.max(u64::from(flow.kind));
            uses.extend(form::uses(&flow).into_iter().map(|(name, first)| (name, first.unwrap_or_default().to_string())));
            let mut value = serde_json::to_value(&flow).unwrap_or_default();
            if let Some(fields) = value.as_object_mut() {
                OWN.iter().for_each(|f| drop(fields.remove(*f)));
                fields.values_mut().for_each(|v| grouped(v, &mut groups));
            }
            out.push(value);
        }
        let blanks: Vec<Blank> = blanks.into_iter().map(|b| b.2).collect();
        let made = Document {
            title: title.trim().chars().take(TITLE_MOST).collect(),
            description: String::new(),
            language: language.into(),
            made_with: made_with.into(),
            id: None,
            release: 0,
            blanks,
            flows: out,
            groups,
            uses,
            needs,
            more: Map::new(),
        };
        if made.groups.len() > GROUPS_MOST || made.blanks.len() > BLANKS_MOST || made.uses.len() > USES_MOST || made.write().len() > LONG_MOST {
            return Err(tr("This is too much for one file"));
        }
        Ok((made, own))
    }

    /// Calls the blank `id` so, wherever it stands.
    pub fn call(&mut self, id: &str, name: &str) {
        fn each(value: &mut Value, id: &str, name: &str) {
            match value {
                Value::Array(all) => all.iter_mut().for_each(|v| each(v, id, name)),
                Value::Object(fields) => {
                    if fields.get("id").and_then(Value::as_str) == Some(id) {
                        fields.insert("name".into(), name.into());
                    }
                    fields.values_mut().for_each(|v| each(v, id, name));
                }
                _ => {}
            }
        }
        let name: String = name.trim().chars().take(NAME_MOST).collect();
        self.blanks.iter_mut().filter(|b| b.id == id).for_each(|b| b.name.clone_from(&name));
        self.flows.iter_mut().chain(&mut self.groups).for_each(|f| each(f, id, &name));
    }

    /// What to look over before it leaves; `flows`: those it was made of.
    pub fn look(flows: &[Flow]) -> Look {
        let mut out = Look::default();
        let mut own: Vec<String> = Vec::new();
        let mut texts: Vec<String> = Vec::new();
        for flow in flows {
            parts(&mut flow.clone(), &mut |part| match part {
                Part::Own(_, _, name) | Part::Named(_, name) => own.push(name.trim().to_lowercase()),
                Part::World(w) if !out.worlds.iter().any(|o| o.id == w.id) => out.worlds.push(w.clone()),
                Part::Words(t) if !t.trim().is_empty() && !texts.contains(t) => texts.push(t.clone()),
                Part::Parameter(p) if !out.parameters.contains(p) => out.parameters.push(p.clone()),
                Part::Many(..) | Part::World(_) | Part::Words(_) | Part::Parameter(_) => {}
            });
        }
        out.texts = texts.into_iter().map(|text| Text::of(text, &own)).collect();
        out
    }

    /// The same of one text more that goes with `flow`: what it is called there, the words about it.
    pub fn look_at(flow: &Flow, text: &str) -> Text {
        let mut own: Vec<String> = Vec::new();
        parts(&mut flow.clone(), &mut |part| {
            if let Part::Own(_, _, name) | Part::Named(_, name) = part {
                own.push(name.trim().to_lowercase());
            }
        });
        Text::of(text.into(), &own)
    }

    /// The document as it is written.
    pub fn write(&self) -> String {
        let blanks = self.blanks_written();
        let hash = hash(&blanks, &self.flows, &self.groups).unwrap_or_default();
        let mut out = self.more.clone();
        let known = json!({
            "format": FORMAT,
            "needs": self.needs,
            "uses": self.uses,
            "made_with": self.made_with,
            "id": self.id,
            "release": self.release,
            "hash": hash,
            "title": self.title,
            "description": self.description,
            "language": self.language,
            "blanks": blanks,
            "flows": self.flows,
            "groups": self.groups,
        });
        if let Value::Object(known) = known {
            out.extend(known);
        }
        serde_json::to_string_pretty(&out).unwrap_or_default()
    }

    fn blanks_written(&self) -> Vec<Value> {
        self.blanks.iter().map(|b| json!({ "id": b.id, "of": b.key, "name": b.name })).collect()
    }

    /// The document `bytes` are.
    pub fn read(bytes: &[u8]) -> Result<Document, Refused> {
        if bytes.len() > LONG_MOST {
            return Err(Refused::TooLong);
        }
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let value: Value = serde_json::from_slice(bytes).map_err(|_| Refused::NotOne)?;
        let Value::Object(mut all) = value else { return Err(Refused::NotOne) };
        let text = |all: &Map<String, Value>, field: &str, most: usize| all.get(field).and_then(Value::as_str).unwrap_or_default().chars().filter(|c| !c.is_control() || *c == '\n').take(most).collect::<String>();
        let format = all.get("format").and_then(Value::as_u64).filter(|f| *f > 0).ok_or(Refused::NotOne)?;
        if format > FORMAT {
            return Err(Refused::Newer { title: text(&all, "title", TITLE_MOST), made_with: text(&all, "made_with", 40) });
        }
        // (No fraction, no number and no key that is not written the same everywhere: the server takes none either.)
        if all.values().any(|v| form::nested(v) >= NESTED_MOST || canonical(v, &mut String::new()).is_none()) {
            return Err(Refused::NotOne);
        }
        let list = |all: &mut Map<String, Value>, field: &str, most: usize| match all.remove(field) {
            Some(Value::Array(list)) if list.len() <= most => Ok(list),
            None => Ok(Vec::new()),
            _ => Err(Refused::NotOne),
        };
        let said = all.get("hash").and_then(Value::as_str).map(str::to_string);
        let blanks = list(&mut all, "blanks", BLANKS_MOST)?;
        let flows = list(&mut all, "flows", FLOWS_MOST)?;
        let groups = list(&mut all, "groups", GROUPS_MOST)?;
        let flows_ok = !flows.is_empty() && flows.iter().all(|f| f.is_object() && !NEVER.iter().any(|n| f.get(n).is_some()) && lists_ok(f));
        if !flows_ok || !groups.iter().all(|g| g.is_object() && lists_ok(g)) {
            return Err(Refused::NotOne);
        }
        // Every block of its own that it uses is in it, and none holds itself.
        let mut left = GROUPED_MOST;
        if !flows.iter().all(|f| whole(f, &groups, &mut Vec::new(), &mut left).is_some()) {
            return Err(Refused::NotOne);
        }
        let id = all.get("id").and_then(Value::as_str).map(str::to_string);
        // (A file that was never shared may be written by hand: then there is nothing its contents must agree with.)
        if id.is_some() && (said.is_none() || said != hash(&blanks, &flows, &groups)) {
            return Err(Refused::Changed);
        }
        let mut read = Vec::new();
        for b in &blanks {
            let field = |f: &str| b.get(f).and_then(Value::as_str).map(str::to_string);
            let (Some(id), Some(key)) = (field("id").filter(|i| i.starts_with(BLANK) && i.len() <= 20), field("of")) else { return Err(Refused::NotOne) };
            read.push(Blank { id, of: Of::ALL.into_iter().find(|o| o.key() == key), key, name: field("name").unwrap_or_default().chars().take(NAME_MOST).collect() });
        }
        let uses = match all.get("uses") {
            Some(Value::Object(uses)) if uses.len() <= USES_MOST => uses.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect(),
            None => BTreeMap::new(),
            _ => return Err(Refused::NotOne),
        };
        let made = Document {
            title: text(&all, "title", TITLE_MOST),
            description: text(&all, "description", DESCRIPTION_MOST),
            language: text(&all, "language", 20),
            made_with: text(&all, "made_with", 40),
            id,
            release: all.get("release").and_then(Value::as_u64).unwrap_or(0),
            blanks: read,
            flows,
            groups,
            uses,
            needs: all.get("needs").and_then(Value::as_u64).unwrap_or(1),
            more: Map::new(),
        };
        for known in ["format", "needs", "uses", "made_with", "id", "release", "hash", "title", "description", "language"] {
            all.remove(known);
        }
        Ok(Document { more: all, ..made })
    }

    /// Its flows for `account`, off, their blanks still open and called what they are here; nothing that is the person's own comes filled in,
    /// whatever the document says. None: one that says something of itself this N4N0 does not know.
    pub fn flows(&self, account: &str) -> Vec<Option<Flow>> {
        let mut opens = Opens::new(self.blanks.iter().map(|b| b.id.clone()).collect());
        self.flows.iter().map(|value| {
            let value = whole(value, &self.groups, &mut Vec::new(), &mut GROUPED_MOST.clone())?;
            let mut fields = value.as_object()?.clone();
            fields.insert("id".into(), 0.into());
            fields.insert("account".into(), account.into());
            fields.insert("on".into(), false.into());
            let mut flow = form::read(&Value::Object(fields).to_string())?;
            // Whatever it says of its own past here is not so.
            (flow.since, flow.until, flow.made_at, flow.stopped, flow.ran, flow.last) = (0, None, 0, false, 0, None);
            opens.open(&mut flow, |of, id| self.blanks.iter().any(|b| b.id == id && b.of == Some(of)));
            parts(&mut flow, &mut |part| {
                if let Part::Own(of, id, name) = part {
                    if let Some(b) = self.blanks.iter().find(|b| b.id == *id) {
                        *name = if b.name.is_empty() { of.name().into() } else { b.name.clone() };
                    }
                }
            });
            Some(flow)
        }).collect()
    }

    /// How a document's first flow begins, as the store says it on a card: what starts it and its first blocks, one of the second level
    /// without what it holds. None: not to be drawn by this N4N0.
    pub fn opening(start: &Value, steps: &[Value]) -> Option<Flow> {
        fn whole(step: &Value) -> Value {
            let mut step = step.clone();
            if let Some(fields) = step.as_object_mut() {
                let holds: &[&str] = match fields.get("do").and_then(Value::as_str) {
                    Some("loop" | "group") => &["steps"],
                    Some("if") => &["steps", "otherwise"],
                    _ => &[],
                };
                for list in holds {
                    let inner: Vec<Value> = fields.get(*list).and_then(Value::as_array).map(|l| l.iter().map(whole).collect()).unwrap_or_default();
                    fields.insert((*list).into(), inner.into());
                }
            }
            step
        }
        let flow = json!({ "id": 0, "account": "", "on": false, "start": start, "steps": steps.iter().map(whole).collect::<Vec<_>>() });
        let mut flow = form::read(&flow.to_string())?;
        // (Which blanks the document declares is not known here: what calls itself one is open, and drawn as one.)
        let blanks = left_open(&flow).into_iter().map(|b| b.id).collect();
        Opens::new(blanks).open(&mut flow, |_, id| is_blank(id));
        parts(&mut flow, &mut |part| {
            if let Part::Own(of, id, name) = part {
                if is_blank(id) && name.is_empty() {
                    *name = of.name().into();
                }
            }
        });
        Some(flow)
    }

    /// The version of N4N0 it needs, when something in it is not known to this one.
    pub fn newer(&self) -> Option<String> {
        let unknown = self.flows("").iter().any(|f| f.as_ref().is_none_or(Flow::later));
        let number = |v: &str| v.split(['.', '-']).map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
        unknown.then(|| self.uses.iter().filter(|(name, _)| !form::has(name)).map(|(_, first)| first.as_str()).chain([self.made_with.as_str()].into_iter().filter(|_| self.uses.keys().all(|n| form::has(n)))).max_by_key(|v| number(v)).unwrap_or_default().to_string())
    }
}

/// The most values a document's flows are with the blocks of its own in their places: a few that hold each other many times are more than
/// any computer holds.
const GROUPED_MOST: usize = 60_000;

fn is_group(value: &Value) -> bool {
    value.get("do").and_then(Value::as_str) == Some("group") && value.get("v").and_then(Value::as_u64) == Some(1)
}

/// Takes what each of the person's own blocks in `value` holds out into `groups`, once however often it stands there: the block itself says
/// which one it is, and its name.
fn grouped(value: &mut Value, groups: &mut Vec<Value>) {
    let group = is_group(value);
    match value {
        Value::Array(all) => all.iter_mut().for_each(|v| grouped(v, groups)),
        Value::Object(fields) => {
            fields.values_mut().for_each(|v| grouped(v, groups));
            if !group {
                return;
            }
            let (name, steps) = (fields.get("name").cloned().unwrap_or_default(), fields.remove("steps").unwrap_or_default());
            let same = groups.iter().find(|g| g["name"] == name && g["steps"] == steps).map(|g| g["id"].clone());
            let id = same.unwrap_or_else(|| {
                let id = Value::from(format!("g{}", groups.len() + 1));
                groups.push(json!({ "id": id, "name": name, "blanks": [], "steps": steps }));
                id
            });
            fields.insert("id".into(), id);
        }
        _ => {}
    }
}

/// `value` with what its own blocks hold in them again. One that says more than this N4N0 knows stays as it is, and is then a block of a newer
/// one. None: one that is nowhere, that holds itself, or more than `left` values in all.
fn whole<'a>(value: &Value, groups: &'a [Value], inside: &mut Vec<&'a str>, left: &mut usize) -> Option<Value> {
    *left = left.checked_sub(1)?;
    Some(match value {
        Value::Array(all) => Value::Array(all.iter().map(|v| whole(v, groups, inside, left)).collect::<Option<_>>()?),
        Value::Object(fields) => {
            let mut out = fields.iter().map(|(k, v)| Some((k.clone(), whole(v, groups, inside, left)?))).collect::<Option<Map<_, _>>>()?;
            if is_group(value) && !fields.contains_key("steps") {
                let id = fields.get("id").and_then(Value::as_str)?;
                let group = groups.iter().find(|g| g.get("id").and_then(Value::as_str) == Some(id))?.as_object()?;
                let known = group.iter().all(|(k, v)| matches!(k.as_str(), "id" | "name" | "steps") || k == "blanks" && v.as_array().is_some_and(Vec::is_empty));
                if inside.contains(&id) || inside.len() >= super::walk::DEEP_MOST {
                    return None;
                }
                if known {
                    inside.push(group.get("id").and_then(Value::as_str)?);
                    let steps = whole(group.get("steps")?, groups, inside, left)?;
                    inside.pop();
                    out.insert("steps".into(), steps);
                    out.insert("name".into(), group.get("name").and_then(Value::as_str)?.chars().take(NAME_MOST).collect::<String>().into());
                }
            }
            Value::Object(out)
        }
        plain => plain.clone(),
    })
}

/// Whether every list of blocks in `value` is of a length a flow may have.
fn lists_ok(value: &Value) -> bool {
    match value {
        Value::Array(all) => all.len() <= LIST_MOST && all.iter().all(lists_ok),
        Value::Object(fields) => fields.values().all(lists_ok),
        _ => true,
    }
}

/// `sha256:…` of what a document holds, the same in every language it is worked out in: keys sorted, no spaces, whole numbers alone.
/// None: it holds a number or a key that is not written the same everywhere.
fn hash(blanks: &[Value], flows: &[Value], groups: &[Value]) -> Option<String> {
    let mut out = String::new();
    canonical(&json!({ "format": FORMAT, "blanks": blanks, "flows": flows, "groups": groups }), &mut out)?;
    Some(format!("sha256:{}", Sha256::digest(out.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>())) // i18n: not shown (a key)
}

/// `value` written the one way.
fn canonical(value: &Value, out: &mut String) -> Option<()> {
    match value {
        Value::Number(n) => {
            let whole = n.as_i64().filter(|n| n.unsigned_abs() < 1 << 53)?;
            out.push_str(&whole.to_string());
        }
        Value::Array(all) => {
            out.push('[');
            for (at, v) in all.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                canonical(v, out)?;
            }
            out.push(']');
        }
        Value::Object(fields) => {
            let mut keys: Vec<&String> = fields.keys().collect();
            keys.sort();
            out.push('{');
            for (at, key) in keys.into_iter().enumerate() {
                if !key.is_ascii() {
                    return None;
                }
                if at > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).ok()?);
                out.push(':');
                canonical(&fields[key], out)?;
            }
            out.push('}');
        }
        // (The server takes no null character in a text.)
        Value::String(text) if text.contains('\0') => return None,
        plain => out.push_str(&serde_json::to_string(plain).ok()?),
    }
    Some(())
}

#[cfg(test)]
#[path = "document_tests.rs"]
mod tests;
