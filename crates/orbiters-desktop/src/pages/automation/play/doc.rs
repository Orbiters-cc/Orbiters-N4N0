//! What lies on the playground, apart from how it is drawn: stacks of blocks, one for each flow, and those that hang on nothing yet.
//!
//! A stack is a flow drawn: what starts it, then its steps; "only if" is a block that holds others, so a flow's own checks are one
//! around all it does. Everything here has a key that it keeps through every move.

use crate::automations_view::Own;
use orbiters_n4n0_core::flows::mine::{self, Mine};
use orbiters_n4n0_core::flows::{walk, Flow, Start, Step};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type Key = u64;

/// A step, and what lies inside it: the lists of `step` itself are empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub key: Key,
    pub step: Step,
    pub lists: [Vec<Block>; 2],
}

/// Between two blocks: the place `at` of the list of a stack, or of one of the two a block holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Spot {
    pub holder: Key,
    pub other: bool,
    pub at: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub key: Key,
    pub at: [f32; 2],
    pub start: Option<(Key, Start)>,
    pub blocks: Vec<Block>,
    /// The flow, the rule or the alert it is; none: kept here alone.
    pub of: Option<Own>,
    /// The block of the person's own that is opened here: what it holds, under its name.
    pub mine: Option<String>,
    pub name: String,
    pub once: bool,
    pub until: Option<i64>,
    pub rest: u32,
}

/// What a flow holds that is drawn, without where it lies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawn {
    #[serde(default)]
    pub start: Option<Start>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub once: bool,
    #[serde(default)]
    pub until: Option<i64>,
    #[serde(default)]
    pub rest: u32,
}

impl Drawn {
    /// `flow` as it is drawn: its own checks are a block around what it does.
    pub fn of(flow: &Flow) -> Drawn {
        let steps = if flow.only_if.is_empty() && flow.otherwise.is_empty() {
            flow.steps.clone()
        } else {
            vec![Step::If { only_if: flow.only_if.clone(), steps: flow.steps.clone(), otherwise: flow.otherwise.clone() }]
        };
        Drawn { start: Some(flow.start.clone()), steps, name: flow.name.trim().into(), once: flow.once, until: flow.until, rest: flow.rest }
    }

    /// `base` with what is drawn; none while nothing starts it. One "only if" around everything is the flow's own checks.
    pub fn onto(self, base: &Flow) -> Option<Flow> {
        let start = self.start?;
        let (only_if, steps, otherwise) = match <[Step; 1]>::try_from(self.steps) {
            Ok([Step::If { only_if, steps, otherwise }]) if !only_if.is_empty() && !steps.is_empty() => (only_if, steps, otherwise),
            Ok(one) => (Vec::new(), one.into(), Vec::new()),
            Err(all) => (Vec::new(), all, Vec::new()),
        };
        Some(Flow { start, only_if, steps, otherwise, name: self.name, once: self.once, until: self.until, rest: self.rest, ..base.clone() })
    }
}

/// The lists of `step` that are drawn as blocks inside it. (One of the person's own is one line, whatever it holds.)
fn drawn_lists(step: &mut Step) -> [Option<&mut Vec<Step>>; 2] {
    if matches!(step, Step::Group { .. }) { [None, None] } else { step.held_mut() }
}

impl Block {
    /// The step with all it holds.
    pub fn whole(&self) -> Step {
        let mut step = self.step.clone();
        for (to, from) in drawn_lists(&mut step).into_iter().zip(&self.lists) {
            if let Some(to) = to {
                *to = from.iter().map(Block::whole).collect();
            }
        }
        step
    }

    /// How many lists it holds: none, one, or two with what it does otherwise.
    pub fn holds(&self) -> usize {
        match self.step {
            Step::Loop { .. } => 1,
            Step::If { .. } => 2,
            // Only where a flow is looked at whole ([`Doc::shown_whole`]).
            Step::Group { .. } => usize::from(!self.lists[0].is_empty()),
            _ => 0,
        }
    }

    pub fn has(&self, key: Key) -> bool {
        find(std::slice::from_ref(self), key).is_some()
    }
}

fn find(list: &[Block], key: Key) -> Option<&Block> {
    list.iter().find_map(|b| if b.key == key { Some(b) } else { b.lists.iter().find_map(|l| find(l, key)) })
}

fn find_mut(list: &mut [Block], key: Key) -> Option<&mut Block> {
    for b in list {
        if b.key == key {
            return Some(b);
        }
        for l in &mut b.lists {
            if let Some(found) = find_mut(l, key) {
                return Some(found);
            }
        }
    }
    None
}

fn spot(list: &[Block], holder: Key, other: bool, key: Key) -> Option<Spot> {
    list.iter().enumerate().find_map(|(at, b)| {
        if b.key == key {
            return Some(Spot { holder, other, at });
        }
        b.lists.iter().enumerate().find_map(|(i, l)| spot(l, b.key, i == 1, key))
    })
}

/// The keys of `list`, in the order its steps are numbered. What one of the person's own holds is at that one.
fn numbered(list: &[Block], out: &mut Vec<Key>) {
    for b in list {
        out.push(b.key);
        if let Step::Group { steps, .. } = &b.step {
            out.extend(walk::all(steps).iter().map(|_| b.key));
            continue;
        }
        b.lists.iter().for_each(|l| numbered(l, out));
    }
}

impl Stack {
    pub fn drawn(&self) -> Drawn {
        Drawn { start: self.start.as_ref().map(|s| s.1.clone()), steps: self.blocks.iter().map(Block::whole).collect(), name: self.name.trim().into(), once: self.once, until: self.until, rest: self.rest }
    }

    pub fn block(&self, key: Key) -> Option<&Block> {
        find(&self.blocks, key)
    }

    pub fn has(&self, key: Key) -> bool {
        self.key == key || self.start.as_ref().is_some_and(|s| s.0 == key) || self.block(key).is_some()
    }

    /// The key of the block it is known by: what starts it, else its first.
    pub fn head(&self) -> Key {
        self.start.as_ref().map(|s| s.0).or(self.blocks.first().map(|b| b.key)).unwrap_or(self.key)
    }

    /// The block of each of the flow's step numbers ([`Flow::step_at`]).
    pub fn numbers(&self, flow: &Flow) -> HashMap<usize, Key> {
        let (mut first, mut second) = (Vec::new(), Vec::new());
        match self.blocks.as_slice() {
            [one] if !flow.only_if.is_empty() || !flow.otherwise.is_empty() => {
                numbered(&one.lists[0], &mut first);
                numbered(&one.lists[1], &mut second);
            }
            all => numbered(all, &mut first),
        }
        first.into_iter().enumerate().chain(second.into_iter().enumerate().map(|(i, k)| (flow.others_from() + i, k))).collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub stacks: Vec<Stack>,
    keys: Key,
}

impl Doc {
    pub fn key(&mut self) -> Key {
        self.keys += 1;
        self.keys
    }

    pub fn made(&mut self, mut step: Step) -> Block {
        let key = self.key();
        let lists = drawn_lists(&mut step).map(|l| l.map(std::mem::take).unwrap_or_default());
        Block { key, step, lists: lists.map(|l| self.made_all(l)) }
    }

    pub fn made_all(&mut self, steps: Vec<Step>) -> Vec<Block> {
        steps.into_iter().map(|s| self.made(s)).collect()
    }

    /// A stack of what `drawn` holds, lying at `at`; its number in [`Self::stacks`] is the last.
    pub fn add(&mut self, of: Option<Own>, at: [f32; 2], drawn: Drawn) -> Key {
        let key = self.key();
        let start = drawn.start.map(|s| (self.key(), s));
        let blocks = self.made_all(drawn.steps);
        self.stacks.push(Stack { key, at, start, blocks, of, mine: None, name: drawn.name, once: drawn.once, until: drawn.until, rest: drawn.rest });
        key
    }

    /// `drawn` in place of what the stack holds. A block that is where it was and as it was keeps its key, and so its place on the screen.
    pub fn redraw(&mut self, stack: Key, drawn: Drawn) {
        let Some(i) = self.stacks.iter().position(|s| s.key == stack) else { return };
        let old = std::mem::take(&mut self.stacks[i].blocks);
        let blocks = self.kept_keys(old, drawn.steps);
        let start = drawn.start.map(|s| (self.stacks[i].start.as_ref().map_or_else(|| self.keys + 1, |o| o.0), s));
        self.keys += 1;
        let s = &mut self.stacks[i];
        (s.start, s.blocks) = (start, blocks);
        (s.name, s.once, s.until, s.rest) = (drawn.name, drawn.once, drawn.until, drawn.rest);
    }

    fn kept_keys(&mut self, old: Vec<Block>, steps: Vec<Step>) -> Vec<Block> {
        let mut old: Vec<Option<Block>> = old.into_iter().map(Some).collect();
        steps
            .into_iter()
            .enumerate()
            .map(|(i, mut step)| {
                let was = old.get_mut(i).and_then(|b| b.take_if(|b| std::mem::discriminant(&b.step) == std::mem::discriminant(&step)));
                let Some(was) = was else { return self.made(step) };
                let lists = drawn_lists(&mut step).map(|l| l.map(std::mem::take).unwrap_or_default());
                let mut kept = was.lists.into_iter();
                let lists = lists.map(|l| self.kept_keys(kept.next().unwrap_or_default(), l));
                Block { key: was.key, step, lists }
            })
            .collect()
    }

    pub fn stack(&self, key: Key) -> Option<&Stack> {
        self.stacks.iter().find(|s| s.key == key)
    }

    pub fn stack_mut(&mut self, key: Key) -> Option<&mut Stack> {
        self.stacks.iter_mut().find(|s| s.key == key)
    }

    /// The stack that holds `key`, or is it.
    pub fn stack_of(&self, key: Key) -> Option<&Stack> {
        self.stacks.iter().find(|s| s.has(key))
    }

    pub fn block(&self, key: Key) -> Option<&Block> {
        self.stacks.iter().find_map(|s| s.block(key))
    }

    pub fn block_mut(&mut self, key: Key) -> Option<&mut Block> {
        self.stacks.iter_mut().find_map(|s| find_mut(&mut s.blocks, key))
    }

    pub fn spot_of(&self, key: Key) -> Option<Spot> {
        self.stacks.iter().find_map(|s| spot(&s.blocks, s.key, false, key))
    }

    pub fn list(&self, holder: Key, other: bool) -> Option<&Vec<Block>> {
        match self.stack(holder) {
            Some(s) => Some(&s.blocks),
            None => self.block(holder).map(|b| &b.lists[usize::from(other)]),
        }
    }

    fn list_mut(&mut self, holder: Key, other: bool) -> Option<&mut Vec<Block>> {
        if self.stack(holder).is_some() {
            return self.stack_mut(holder).map(|s| &mut s.blocks);
        }
        self.block_mut(holder).map(|b| &mut b.lists[usize::from(other)])
    }

    /// Takes the block `key` out with all it holds; `rest`: and those after it in its list. A stack left with nothing goes, unless it
    /// is a flow's.
    pub fn take(&mut self, key: Key, rest: bool) -> Vec<Block> {
        let Some(spot) = self.spot_of(key) else { return Vec::new() };
        let Some(list) = self.list_mut(spot.holder, spot.other) else { return Vec::new() };
        let out = if rest { list.split_off(spot.at) } else { vec![list.remove(spot.at)] };
        self.tidy();
        out
    }

    /// A stack left with nothing goes, as in [`Self::take`].
    pub fn tidy(&mut self) {
        self.stacks.retain(|s| s.start.is_some() || !s.blocks.is_empty() || s.of.is_some() || s.mine.is_some());
    }

    /// Takes `n` blocks out from `spot` on; the stack stays, whatever is left of it.
    pub fn take_some(&mut self, spot: Spot, n: usize) -> Vec<Block> {
        let Some(list) = self.list_mut(spot.holder, spot.other) else { return Vec::new() };
        let from = spot.at.min(list.len());
        list.drain(from..(from + n).min(list.len())).collect()
    }

    /// The person's blocks as `all` has them, wherever they are drawn. Whether that changed anything.
    pub fn agree(&mut self, all: &[Mine]) -> bool {
        fn each(list: &mut [Block], all: &[Mine]) -> bool {
            list.iter_mut().fold(false, |changed, b| {
                let own = all.iter().fold(false, |c, m| mine::put(std::slice::from_mut(&mut b.step), m) | c);
                b.lists.iter_mut().fold(changed | own, |c, l| each(l, all) | c)
            })
        }
        self.stacks.iter_mut().fold(false, |changed, s| each(&mut s.blocks, all) | changed)
    }

    /// The person's block `id` as the blocks it holds, wherever it is drawn. Whether it was.
    pub fn apart(&mut self, id: &str) -> bool {
        let there: Vec<Key> = self.stacks.iter().filter(|s| mine::holds(&s.drawn().steps, id)).map(|s| s.key).collect();
        for key in &there {
            let Some(mut drawn) = self.stack(*key).map(Stack::drawn) else { continue };
            drawn.steps = mine::apart(&drawn.steps, Some(id));
            self.redraw(*key, drawn);
        }
        !there.is_empty()
    }

    /// What the person's own blocks hold is drawn inside them: whoever looks a flow over sees all it does.
    pub fn shown_whole(&mut self) {
        fn each(doc: &mut Doc, list: &mut [Block]) {
            for b in list {
                if let Step::Group { steps, .. } = &b.step {
                    b.lists[0] = doc.made_all(steps.clone());
                }
                b.lists.iter_mut().for_each(|l| each(doc, l));
            }
        }
        for i in 0..self.stacks.len() {
            let mut blocks = std::mem::take(&mut self.stacks[i].blocks);
            each(self, &mut blocks);
            self.stacks[i].blocks = blocks;
        }
    }

    /// Lays `blocks` down at `spot`; false when that is not there.
    pub fn put(&mut self, spot: Spot, blocks: Vec<Block>) -> bool {
        let Some(list) = self.list_mut(spot.holder, spot.other) else { return false };
        let at = spot.at.min(list.len());
        list.splice(at..at, blocks);
        true
    }

    /// Where a block chosen while `key` is goes: after it, or inside when it holds others and nothing is there yet; at the end of a
    /// stack chosen as a whole.
    pub fn after(&self, key: Key) -> Option<Spot> {
        if let Some(s) = self.stacks.iter().find(|s| s.key == key || s.start.as_ref().is_some_and(|b| b.0 == key)) {
            let at = if s.key == key { s.blocks.len() } else { 0 };
            return Some(Spot { holder: s.key, other: false, at });
        }
        let b = self.block(key)?;
        if b.holds() > 0 && b.lists[0].is_empty() {
            return Some(Spot { holder: key, other: false, at: 0 });
        }
        self.spot_of(key).map(|s| Spot { at: s.at + 1, ..s })
    }

    /// Moves a block one place up or down, into and out of the blocks that hold others. Whether it moved.
    pub fn nudge(&mut self, key: Key, down: bool) -> bool {
        let Some(from) = self.spot_of(key) else { return false };
        let Some(list) = self.list(from.holder, from.other) else { return false };
        let last_list = |b: &Block| b.holds().checked_sub(1).map(|i| i.min(usize::from(!b.lists[1].is_empty())));
        let to = if down {
            match list.get(from.at + 1) {
                // Into the first list of the next one, which stands one place up once this one is taken.
                Some(next) if next.holds() > 0 => Spot { holder: next.key, other: false, at: 0 },
                Some(_) => Spot { at: from.at + 1, ..from },
                None => match self.block(from.holder) {
                    Some(b) if !from.other && b.holds() == 2 => Spot { holder: b.key, other: true, at: 0 },
                    Some(b) => match self.spot_of(b.key) { Some(s) => Spot { at: s.at + 1, ..s }, None => return false },
                    None => return false,
                },
            }
        } else {
            match from.at.checked_sub(1).and_then(|i| list.get(i)) {
                Some(before) => match last_list(before) {
                    Some(i) => Spot { holder: before.key, other: i == 1, at: before.lists[i].len() },
                    None => Spot { at: from.at - 1, ..from },
                },
                None => match self.block(from.holder) {
                    Some(b) if from.other => Spot { holder: b.key, other: false, at: b.lists[0].len() },
                    Some(b) => match self.spot_of(b.key) { Some(s) => s, None => return false },
                    None => return false,
                },
            }
        };
        let moved = self.take(key, false);
        self.put(to, moved)
    }

    /// `drawn` of a stack or of the block `key`, with keys of their own, for a copy.
    pub fn copied(&mut self, key: Key) -> Option<Block> {
        let step = self.block(key)?.whole();
        Some(self.made(step))
    }
}

#[cfg(test)]
#[path = "doc_tests.rs"]
mod tests;
