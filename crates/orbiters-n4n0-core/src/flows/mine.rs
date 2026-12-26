//! Blocks of the person's own (the eighth kind of flow, batch 1239): some blocks under a name, one block in every flow that uses them.
//!
//! A flow holds what they are itself ([`Step::Group`]), so it runs as any other and an older program keeps it whole. What they are is
//! kept once more beside the flows ([`Mine`]); changed there, it is changed in every flow that holds them, by their id ([`put`]).

use super::{walk, Flow, Step, Wrong, NAME_MOST};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};

/// The most an account keeps.
pub const MINE_MOST: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mine {
    pub id: String,
    pub name: String,
    pub steps: Vec<Step>,
}

impl Mine {
    /// It, as a block of a flow.
    pub fn step(&self) -> Step {
        Step::Group { id: self.id.clone(), name: self.name.clone(), steps: self.steps.clone() }
    }

    /// Whether it may be kept as it is, as far as that can be said without the flow it will stand in.
    pub fn valid(&self) -> Result<(), Wrong> {
        if self.name.trim().is_empty() {
            return Err(tr("Give it a name"));
        }
        if self.name.chars().count() > NAME_MOST {
            return Err(tr("That name is too long"));
        }
        if self.steps.is_empty() {
            return Err(tr("Put a block inside it"));
        }
        if holds(&self.steps, &self.id) {
            return Err(tr("It cannot hold itself"));
        }
        if walk::all(&self.steps).len() >= walk::ALL_MOST {
            return Err(tr("A flow holds 60 blocks at most"));
        }
        if walk::all(&self.steps).iter().any(|s| matches!(s, Step::Later(_))) {
            return Err(tr("It has a block of a newer N4N0"));
        }
        // ("Stop repeating" may be meant for a repeat around it.)
        walk::valid(&self.steps, true, 1)
    }
}

/// Whether `steps`, or what they hold, hold the person's block `id`.
pub fn holds(steps: &[Step], id: &str) -> bool {
    walk::all(steps).iter().any(|s| matches!(s, Step::Group { id: own, .. } if own == id))
}

/// The person's blocks in `steps`, each once, one that is in another before that.
pub fn held(steps: &[Step]) -> Vec<Mine> {
    fn each(steps: &[Step], out: &mut Vec<Mine>) {
        for s in steps {
            s.held().iter().for_each(|l| each(l, out));
            if let Step::Group { id, name, steps } = s {
                if !out.iter().any(|m| m.id == *id) {
                    out.push(Mine { id: id.clone(), name: name.clone(), steps: steps.clone() });
                }
            }
        }
    }
    let mut out = Vec::new();
    each(steps, &mut out);
    out
}

/// Calls `f` with every one of the person's blocks in `steps`: its id, its name and its blocks. Those inside one come after it, as `f`
/// leaves them.
pub fn each(steps: &mut [Step], f: &mut impl FnMut(&mut String, &mut String, &mut Vec<Step>)) {
    for s in steps {
        if let Step::Group { id, name, steps } = s {
            f(id, name, steps);
        }
        s.held_mut().into_iter().flatten().for_each(|l| each(l, f));
    }
}

/// `mine` as it is now, wherever `steps` hold it. Whether that changed anything.
pub fn put(steps: &mut [Step], mine: &Mine) -> bool {
    let mut changed = false;
    each(steps, &mut |id, name, inner| {
        if *id == mine.id && (*name != mine.name || *inner != mine.steps) {
            (*name, *inner) = (mine.name.clone(), mine.steps.clone());
            changed = true;
        }
    });
    changed
}

/// The blocks of the person's `id` in its place, wherever `steps` hold it; every one of theirs, without an id.
pub fn apart(steps: &[Step], id: Option<&str>) -> Vec<Step> {
    let mut out = Vec::new();
    for s in steps {
        match s {
            Step::Group { id: own, steps, .. } if id.is_none_or(|id| id == own) => out.extend(apart(steps, id)),
            s => {
                let mut s = s.clone();
                s.held_mut().into_iter().flatten().for_each(|l| *l = apart(l, id));
                out.push(s);
            }
        }
    }
    out
}

/// `flow` with each of `all` as it is now. Whether that changed anything.
pub fn agree(flow: &mut Flow, all: &[Mine]) -> bool {
    all.iter().fold(false, |changed, m| put(&mut flow.steps, m) | put(&mut flow.otherwise, m) | changed)
}

/// Whether `flow` holds the person's block `id`.
pub fn uses(flow: &Flow, id: &str) -> bool {
    holds(&flow.steps, id) || holds(&flow.otherwise, id)
}

/// The blocks of their own that `flows` came with, as this person's: one they already have just so keeps the number it has here, each other
/// gets one from `make`.
pub fn taken_in(flows: &mut [Flow], all: &[Mine], make: &mut impl FnMut() -> String) {
    fn number(steps: &mut [Step], all: &[Mine], had: &mut Vec<Mine>, make: &mut impl FnMut() -> String) {
        for s in steps {
            // What is inside first: two are the same when that is.
            s.held_mut().into_iter().flatten().for_each(|l| number(l, all, had, make));
            if let Step::Group { id, name, steps } = s {
                let same = all.iter().chain(had.iter()).find(|m| m.name == *name && m.steps == *steps).map(|m| m.id.clone());
                *id = same.unwrap_or_else(|| {
                    let id = make();
                    had.push(Mine { id: id.clone(), name: name.clone(), steps: steps.clone() });
                    id
                });
            }
        }
    }
    let mut had = Vec::new();
    for f in flows {
        number(&mut f.steps, all, &mut had, make);
        number(&mut f.otherwise, all, &mut had, make);
    }
}

#[cfg(test)]
#[path = "mine_tests.rs"]
mod tests;
