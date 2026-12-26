//! A flow moved between N4N0 and VRCNext (batch 1237), whatever moment the computer or either program stops.
//!
//! **Never on in both.** VRCNext reads its file only when it starts and then writes it whole from what it read, so N4N0 changes the file
//! only while VRCNext is closed, looks again after the change, and does it again when VRCNext started meanwhile. The side that gets a flow
//! has it off, or not at all, until the other is seen to have let it go: ours comes on only once their file, read with VRCNext closed, has
//! it no more, and is off before their file gets it. What is under way is written down ([`Move`]) in the same breath as the flows
//! themselves ([`World::keep`]), so whatever stops, the next look goes on from there ([`carry`]).
//!
//! **Nothing of their file is lost.** It is copied before each change, and only the flow itself is taken out or put in ([`Book`]).
//! Nothing moves by itself: a move begins with a press, and what a move did can be undone ([`Move::undone`]).

use super::vrcnext::{self, here, there, Book};
use super::{Flow, FLOWS_MOST};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::io;

/// How many moves that are done stay to be undone.
pub const DONE_MOST: usize = 20;

/// To N4N0, or to VRCNext.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Here,
    There,
}

impl Way {
    fn back(self) -> Way {
        match self {
            Way::Here => Way::There,
            Way::There => Way::Here,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Nothing is changed yet: the flow runs where it is.
    Waiting,
    /// Ours is off; their file is being changed, or was.
    Going,
    Done,
    /// The flow is on in their file again though it was moved here (a copy put back): ours is off until the person says which one stays.
    Both,
}

/// What a move began with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Began {
    #[default]
    Press,
    /// One done before is taken back: both sides as they were.
    Undo,
    /// The person said ours stays, of one that was on in both.
    Both,
}

/// Why a move stands still.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// VRCNext is open, or whether it is cannot be told.
    Open,
    /// Their file cannot be read, or is not as it is known here.
    Unread,
}

/// A flow that moves, or moved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub id: u64,
    pub way: Way,
    pub stage: Stage,
    #[serde(default)]
    pub began: Began,
    /// The flow's name, to show.
    pub name: String,
    /// Unix seconds of its last step.
    pub at: i64,
    /// The flow's id in their file.
    pub theirs: String,
    /// The flow as their file had it, or is to have it.
    #[serde(default)]
    pub raw: String,
    /// The flow as ours, each on or off as it is to be here once it runs here.
    #[serde(default)]
    pub ours: Vec<Flow>,
    #[serde(default)]
    pub hold: Option<Hold>,
}

impl Move {
    /// Whether it is still to be carried on with.
    pub fn open(&self) -> bool {
        matches!(self.stage, Stage::Waiting | Stage::Going)
    }

    /// Whether flow `id` of ours is in it, and is not to be turned on, changed or removed meanwhile.
    pub fn holds(&self, id: u64) -> bool {
        matches!(self.stage, Stage::Going | Stage::Both) && self.ours.iter().any(|f| f.id == id)
    }
}

/// What is written down on our side, all of it or nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub put: Vec<Flow>,
    pub gone: Vec<u64>,
    /// The switches that are on; none: as they are.
    pub switches: Option<Vec<String>>,
    /// Discord channels that come along: number and address, to be sealed.
    pub hooks: Vec<(String, String)>,
    pub moves: Vec<Move>,
}

/// Our side as it is.
#[derive(Clone, Debug, Default)]
pub struct Ours {
    pub account: String,
    pub flows: Vec<Flow>,
    /// The switches that are on.
    pub switches: Vec<String>,
    /// A number no flow has or had.
    pub next: u64,
}

/// VRCNext, its file and our store.
pub trait World {
    /// Whether VRCNext runs; none: it cannot be told.
    fn runs(&self) -> Option<bool>;
    /// Its file; none: there is none.
    fn read(&self) -> io::Result<Option<Vec<u8>>>;
    /// Keeps a copy of the file as it was read.
    fn back_up(&self, bytes: &[u8]) -> io::Result<()>;
    /// Writes the new file beside theirs.
    fn write_beside(&self, bytes: &[u8]) -> io::Result<()>;
    /// Puts it in the place of theirs.
    fn swap(&self) -> io::Result<()>;
    fn ours(&self) -> Ours;
    fn keep(&self, change: &Change) -> Result<(), String>;
    /// The account's favourite groups.
    fn groups(&self) -> Vec<String>;
    /// What a person, a world, an avatar or a favourite group is called.
    fn name(&self, id: &str) -> Option<String>;
    /// Unix milliseconds.
    fn now_ms(&self) -> i64;
}

/// How a move ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Moved { name: String, way: Way },
    /// It stays where it was.
    Stays { name: String, why: String },
}

enum Stop {
    Hold(Hold),
    Stays(String),
}

type Goes<T> = Result<T, Stop>;

fn stays<T>(why: impl Into<String>) -> Goes<T> {
    Err(Stop::Stays(why.into()))
}

fn not_kept(why: String) -> Stop {
    Stop::Stays(why)
}

fn closed(w: &dyn World) -> Goes<()> {
    if w.runs() == Some(false) { Ok(()) } else { Err(Stop::Hold(Hold::Open)) }
}

/// Their file, with VRCNext closed when it was read.
fn read(w: &dyn World) -> Goes<(Option<Vec<u8>>, Book)> {
    closed(w)?;
    let bytes = w.read().map_err(|_| Stop::Hold(Hold::Unread))?;
    let book = Book::read(bytes.as_deref());
    if book.known { Ok((bytes, book)) } else { Err(Stop::Hold(Hold::Unread)) }
}

fn number(moves: &[Move]) -> u64 {
    moves.iter().map(|m| m.id).max().unwrap_or(0) + 1
}

/// A press: the flow `theirs` of VRCNext's is to run here. None: it moves already.
pub fn bring(moves: &[Move], theirs: &str, name: &str, now: i64) -> Option<Move> {
    let busy = moves.iter().any(|m| m.theirs == theirs && m.stage != Stage::Done);
    (!busy).then(|| Move { id: number(moves), way: Way::Here, stage: Stage::Waiting, began: Began::Press, name: name.into(), at: now, theirs: theirs.into(), raw: String::new(), ours: Vec::new(), hold: None })
}

/// A press: `flow` of ours is to run in VRCNext. None: it moves already.
pub fn give(moves: &[Move], flow: &Flow, name: &str, now: i64) -> Option<Move> {
    let busy = moves.iter().any(|m| m.stage != Stage::Done && m.ours.iter().any(|f| f.id == flow.id));
    (!busy).then(|| Move { id: number(moves), way: Way::There, stage: Stage::Waiting, began: Began::Press, name: name.into(), at: now, theirs: there::id(flow), raw: String::new(), ours: vec![flow.clone()], hold: None })
}

impl Move {
    /// A press on Undo, of a move that is done: the other way, both sides as they were.
    pub fn undone(&self, now: i64) -> Option<Move> {
        (self.stage == Stage::Done).then(|| Move { way: self.way.back(), stage: Stage::Waiting, began: Began::Undo, at: now, hold: None, ..self.clone() })
    }

    /// A press on Cancel, of one that waits: none is left of a new one; one that was to be undone is done again.
    pub fn cancelled(&self) -> Option<Option<Move>> {
        (self.stage == Stage::Waiting).then(|| (self.began == Began::Undo).then(|| Move { way: self.way.back(), stage: Stage::Done, began: Began::Press, hold: None, ..self.clone() }))
    }
}

/// Carries on with the move `id` as far as it goes now. None: it stands still, and [`Move::hold`] says why.
pub fn carry(moves: &mut Vec<Move>, id: u64, w: &dyn World) -> Option<Said> {
    let at = moves.iter().position(|m| m.id == id && m.open())?;
    let went = begin(moves, at, w).and_then(|()| go_on(moves, at, w));
    let name = moves[at].name.clone();
    match went {
        Ok(way) => Some(Said::Moved { name, way }),
        Err(Stop::Hold(hold)) => {
            moves[at].hold = Some(hold);
            None
        }
        Err(Stop::Stays(why)) => match give_up(moves, at, w) {
            Ok(()) => Some(Said::Stays { name, why }),
            // Not even that could be kept: what is written down still says what is to be done.
            Err(hold) => {
                moves[at].hold = Some(hold);
                None
            }
        },
    }
}

/// Ours off, and the move written down: from here on it is finished or taken back.
fn begin(moves: &mut Vec<Move>, at: usize, w: &dyn World) -> Goes<()> {
    if moves[at].stage == Stage::Going {
        return Ok(());
    }
    closed(w)?;
    let mut m = moves[at].clone();
    let bytes = w.read().map_err(|_| Stop::Hold(Hold::Unread))?;
    let book = Book::read(bytes.as_deref());
    if !book.known {
        return stays(tr("VRCNext’s file is not as N4N0 knows it, so it is left alone"));
    }
    let ours = w.ours();
    let (mut switches, mut hooks) = (None, Vec::new());
    match m.way {
        Way::Here => {
            let theirs = book.flow(&m.theirs);
            if let Some(theirs) = theirs {
                m.raw = theirs.raw.clone();
            }
            if m.began == Began::Press {
                let Some(theirs) = theirs else { return stays(tr("It is not in VRCNext any more")) };
                let fits = here::here(theirs, &book, &|id| w.name(id)).map_err(|no| Stop::Stays(does_not_fit(&no)))?;
                switches = switched(&ours, &fits.switches);
                hooks = fits.hooks;
                m.ours = numbered(fits.flows, &ours, w.now_ms() / 1000);
            } else {
                // Their numbers may have gone to others meanwhile.
                let taken = m.ours.iter().any(|f| ours.flows.iter().any(|o| o.id == f.id));
                if taken {
                    m.ours = m.ours.iter().zip(ours.next..).map(|(f, id)| Flow { id, ..f.clone() }).collect();
                }
            }
            // Deleted there since, one taken back is as it was here.
            if let Some(theirs) = theirs {
                m.ours.iter_mut().for_each(|f| f.on = theirs.on);
            }
            if ours.flows.len() + m.ours.len() > FLOWS_MOST {
                return stays(tr("You have 100 flows: remove one first"));
            }
        }
        Way::There => {
            let kept: Vec<Flow> = m.ours.iter().filter_map(|f| ours.flows.iter().find(|o| o.id == f.id)).cloned().collect();
            if m.began == Began::Press {
                let [flow] = kept.as_slice() else { return stays(tr("That automation is gone")) };
                let fits = there::there(flow, &book, &w.groups(), &ours.switches, w.now_ms()).map_err(|no| Stop::Stays(does_not_fit(&no)))?;
                there::room(&book, vrcnext::triggers(&fits.raw)).map_err(Stop::Stays)?;
                (m.theirs, m.raw) = (fits.id, fits.raw);
            } else if book.flow(&m.theirs).is_none() {
                there::room(&book, vrcnext::triggers(&m.raw)).map_err(Stop::Stays)?;
                m.raw = vrcnext::turned(&m.raw, kept.iter().any(|f| f.on));
            }
            m.ours = kept;
        }
    }
    (m.stage, m.at, m.hold) = (Stage::Going, w.now_ms() / 1000, None);
    keep(moves, at, m, w, |m| Change { put: off(&m.ours), switches, hooks, ..Default::default() })
}

/// `flows` as new ones of the account.
fn numbered(flows: Vec<Flow>, ours: &Ours, now: i64) -> Vec<Flow> {
    flows.into_iter().zip(ours.next..).map(|(f, id)| Flow { id, account: ours.account.clone(), made_at: now, since: now, ..f }).collect()
}

fn off(flows: &[Flow]) -> Vec<Flow> {
    flows.iter().map(|f| Flow { on: false, ..f.clone() }).collect()
}

/// The switches that are on once `theirs` came: one that a flow of ours uses already stays as it is.
fn switched(ours: &Ours, theirs: &[(String, bool)]) -> Option<Vec<String>> {
    let mut on = ours.switches.clone();
    for (name, is) in theirs.iter().filter(|(n, _)| !ours.flows.iter().any(|f| f.switches().contains(n))) {
        on.retain(|o| o != name);
        if *is {
            on.push(name.clone());
        }
    }
    (on != ours.switches).then_some(on)
}

/// Written down, then so in `moves`.
fn keep(moves: &mut Vec<Move>, at: usize, m: Move, w: &dyn World, change: impl FnOnce(&Move) -> Change) -> Goes<()> {
    let mut all = moves.clone();
    let mut change = change(&m);
    all[at] = m;
    change.moves = all;
    w.keep(&change).map_err(not_kept)?;
    *moves = change.moves;
    Ok(())
}

/// "It does not fit: Close VRChat, Wait until".
pub fn does_not_fit(no: &[String]) -> String {
    tr!("Does not fit: {blocks}", blocks = no.join(", "))
}

/// Their file changed, seen to be so, and then ours.
fn go_on(moves: &mut Vec<Move>, at: usize, w: &dyn World) -> Goes<Way> {
    // Each round looks at what is there, whoever did it: a round after a change made here sees that change.
    for _ in 0..4 {
        let (bytes, book) = read(w)?;
        let m = moves[at].clone();
        let new = match (m.way, book.flow(&m.theirs)) {
            (Way::Here, None) => {
                let now = w.now_ms() / 1000;
                let put = m.ours.iter().map(|f| Flow { since: now, ..f.clone() }).collect();
                return done(moves, at, w, Change { put, ..Default::default() });
            }
            (Way::There, Some(_)) => {
                let gone = m.ours.iter().map(|f| f.id).collect();
                return done(moves, at, w, Change { gone, ..Default::default() });
            }
            (Way::Here, Some(theirs)) => {
                if m.began == Began::Press && theirs.raw != m.raw {
                    // Changed in VRCNext since: what comes is the flow as it is now.
                    let fits = here::here(theirs, &book, &|id| w.name(id)).map_err(|no| Stop::Stays(does_not_fit(&no)))?;
                    let ours = w.ours();
                    let gone = m.ours.iter().map(|f| f.id).collect();
                    let mut flows = numbered(fits.flows, &ours, w.now_ms() / 1000);
                    flows.iter_mut().for_each(|f| f.on = theirs.on);
                    let next = Move { raw: theirs.raw.clone(), ours: flows, ..m };
                    keep(moves, at, next, w, |m| Change { put: off(&m.ours), gone, hooks: fits.hooks, ..Default::default() })?;
                }
                book.without(&moves[at].theirs)
            }
            (Way::There, None) => {
                there::room(&book, vrcnext::triggers(&m.raw)).map_err(Stop::Stays)?;
                let needs: Vec<(String, bool)> = m.ours.iter().flat_map(Flow::switches).map(|n| (n.clone(), w.ours().switches.contains(&n))).collect();
                book.with(&m.raw, &needs)
            }
        };
        let Some(new) = new else { return Err(Stop::Hold(Hold::Unread)) };
        let could_not = |e: io::Error| Stop::Stays(tr!("VRCNext’s file could not be changed: {error}", error = e));
        if let Some(bytes) = &bytes {
            w.back_up(bytes).map_err(|e| Stop::Stays(tr!("A copy of VRCNext’s file could not be made: {error}", error = e)))?;
        }
        w.write_beside(&new).map_err(could_not)?;
        // Again, right before: it may have been opened, or have written.
        closed(w)?;
        if w.read().ok() != Some(bytes) {
            continue;
        }
        w.swap().map_err(could_not)?;
    }
    Err(Stop::Hold(Hold::Unread))
}

fn done(moves: &mut Vec<Move>, at: usize, w: &dyn World, mut change: Change) -> Goes<Way> {
    let mut all = moves.clone();
    let m = &mut all[at];
    (m.stage, m.began, m.at, m.hold) = (Stage::Done, Began::Press, w.now_ms() / 1000, None);
    let (way, id) = (m.way, m.id);
    // The oldest go, but those whose flow could come back in their file while ours runs.
    let ours = w.ours();
    let runs = |m: &Move| m.way == Way::Here && m.ours.iter().any(|f| ours.flows.iter().any(|o| o.id == f.id));
    let mut old: Vec<(i64, u64)> = all.iter().filter(|m| m.stage == Stage::Done && m.id != id && !runs(m)).map(|m| (m.at, m.id)).collect();
    old.sort_unstable_by(|a, b| b.cmp(a));
    all.retain(|m| !old.iter().skip(DONE_MOST - 1).any(|(_, o)| *o == m.id));
    change.moves = all;
    // It is true already; written down at the next look when it cannot be now.
    w.keep(&change).map_err(|_| Stop::Hold(Hold::Unread))?;
    *moves = change.moves;
    Ok(way)
}

/// Back to what it was before the press: their file does not say otherwise, or it is not touched.
fn give_up(moves: &mut Vec<Move>, at: usize, w: &dyn World) -> Result<(), Hold> {
    let m = moves[at].clone();
    let mut change = Change::default();
    if m.stage == Stage::Going {
        // Which side has it is looked at, not remembered.
        let hold = |s: Stop| match s { Stop::Hold(h) => h, Stop::Stays(_) => Hold::Unread };
        let (_, book) = read(w).map_err(hold)?;
        match (m.way, book.flow(&m.theirs).is_some()) {
            (Way::Here, true) if m.began == Began::Both => {}
            (Way::Here, true) => change.gone = m.ours.iter().map(|f| f.id).collect(),
            (Way::There, false) => change.put = m.ours.clone(),
            // The change was made after all: the next look finishes it.
            _ => return Err(Hold::Unread),
        }
    }
    let mut all = moves.clone();
    match m.began {
        Began::Press => drop(all.remove(at)),
        Began::Undo => all[at] = Move { way: m.way.back(), stage: Stage::Done, began: Began::Press, hold: None, ..m },
        Began::Both => all[at] = Move { stage: Stage::Both, began: Began::Press, hold: None, ..m },
    }
    change.moves = all;
    w.keep(&change).map_err(|_| Hold::Unread)?;
    *moves = change.moves;
    Ok(())
}

/// Looks for flows that are on in both: one moved here that is in their file again. Ours is then off until the person chooses. One that
/// is no longer there, VRCNext being closed, runs here again. Whether anything changed.
pub fn look(moves: &mut Vec<Move>, book: &Book, w: &dyn World) -> Result<bool, String> {
    let ours = w.ours();
    let on_there = |id: &str| book.flow(id).filter(|f| f.on);
    let mut all = moves.clone();
    let mut put = Vec::new();
    for m in all.iter_mut() {
        match m.stage {
            Stage::Done if m.way == Way::Here => {
                let Some(theirs) = on_there(&m.theirs) else { continue };
                let kept: Vec<Flow> = m.ours.iter().filter_map(|f| ours.flows.iter().find(|o| o.id == f.id)).cloned().collect();
                if !kept.iter().any(|f| f.on) {
                    continue;
                }
                put.extend(off(&kept));
                (m.stage, m.ours, m.raw) = (Stage::Both, kept, theirs.raw.clone());
            }
            Stage::Both if book.known && book.flow(&m.theirs).is_none() && w.runs() == Some(false) => {
                put.extend(m.ours.iter().cloned());
                m.stage = Stage::Done;
            }
            _ => {}
        }
    }
    // One given to VRCNext that is ours again: an older copy of our own store was put back.
    let others: Vec<&Flow> = ours.flows.iter().filter(|f| f.on && !put.iter().any(|p| p.id == f.id)).collect();
    for flow in others {
        let id = there::id(flow);
        let Some(theirs) = on_there(&id).filter(|_| !all.iter().any(|m| m.stage != Stage::Done && m.theirs == id)) else { continue };
        put.extend(off(std::slice::from_ref(flow)));
        all.retain(|m| m.theirs != id);
        all.push(Move { id: number(&all), way: Way::Here, stage: Stage::Both, began: Began::Press, name: theirs.name.clone(), at: w.now_ms() / 1000, theirs: id, raw: theirs.raw.clone(), ours: vec![flow.clone()], hold: None });
    }
    if put.is_empty() {
        return Ok(false);
    }
    let change = Change { put, moves: all, ..Default::default() };
    w.keep(&change)?;
    *moves = change.moves;
    Ok(true)
}

/// The person says which one stays, of one that is on in both. Ours: their file lets it go as in any move. Theirs: ours goes, kept to undo.
pub fn choose(moves: &mut Vec<Move>, id: u64, way: Way, w: &dyn World) -> Result<(), String> {
    let Some(at) = moves.iter().position(|m| m.id == id && m.stage == Stage::Both) else { return Ok(()) };
    let mut all = moves.clone();
    let m = &mut all[at];
    m.at = w.now_ms() / 1000;
    let mut change = Change::default();
    match way {
        Way::Here => (m.stage, m.began, m.way) = (Stage::Going, Began::Both, Way::Here),
        Way::There => {
            change.gone = m.ours.iter().map(|f| f.id).collect();
            (m.stage, m.way) = (Stage::Done, Way::There);
        }
    }
    change.moves = all;
    w.keep(&change)?;
    *moves = change.moves;
    Ok(())
}

#[cfg(test)]
#[path = "moves_tests.rs"]
mod tests;
