//! The avatar's own menu, as VRChat shows it: each switch and slider, and what becomes of the avatar with it. Nothing of Unity runs and
//! nothing of the project is written.
use super::game::Values;
use super::logic::{Kind, Logic, Now, State, Thing, Val, What};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// How much of what a control does is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reads {
    Whole,
    /// Something of it is shown, and something is not understood.
    Part,
    /// Nothing one would see here: a sound, a way to walk, a light.
    Unseen,
    Not,
}

/// How many things it changes, by what they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shows {
    pub objects: usize,
    pub shapes: usize,
    pub materials: usize,
    pub numbers: usize,
    pub places: usize,
    pub swings: usize,
    /// Of none of these.
    pub others: usize,
}

impl Shows {
    pub fn any(&self) -> bool {
        self.objects + self.shapes + self.materials + self.numbers + self.places + self.swings > 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// The menus it is in, and its own name last.
    pub path: Vec<String>,
    pub kind: Kind,
    pub param: String,
    /// What its parameter is while it is on.
    pub value: f32,
    /// What it is now.
    pub now: f32,
    pub reads: Reads,
    pub shows: Shows,
    /// The parts ([`Part::key`]) that are there, or are not, once it is pressed, where that is another than now.
    pub parts: Vec<(String, bool)>,
}

/// Everything of the avatar with a mesh: its object, whether a skinned one, and what it is called.
pub(super) struct Worn<'a> {
    pub parents: &'a dyn Fn(usize) -> Option<usize>,
    pub all: Vec<(usize, bool, String)>,
}

impl Worn<'_> {
    /// Whether each is there, as the avatar is then.
    fn there(&self, things: &HashMap<Thing, Val>, saved: &dyn Fn(&Thing) -> Option<f32>) -> Vec<bool> {
        let on = |at: usize, what: What| {
            let t = Thing { at, what };
            match things.get(&t) {
                Some(Val::Number(v)) => *v > 0.5,
                _ => saved(&t).is_none_or(|v| v > 0.5),
            }
        };
        let above = |o: usize| std::iter::successors(Some(o), |&i| (self.parents)(i)).take_while(|&i| i > 0);
        self.all.iter().map(|(o, skinned, _)| on(*o, What::Drawn(*skinned)) && above(*o).all(|i| on(i, What::There))).collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub controls: Vec<Control>,
    /// Controllers that are not there or cannot be read.
    pub missing: usize,
    /// How many layers there are, and how many of them are not understood as the avatar stands.
    pub layers: (usize, usize),
    /// What was not understood of those that are not read whole, and of how many: fixed words, for the log.
    pub why: BTreeMap<&'static str, usize>,
}

/// What differs between two of them: each thing one sees here.
fn differs(a: &HashMap<Thing, Val>, b: &HashMap<Thing, Val>, seen: &dyn Fn(&Thing) -> bool, saved: &dyn Fn(&Thing) -> Option<f32>) -> Shows {
    let mut s = Shows::default();
    let own = |t: &Thing| saved(t).map(Val::Number);
    for t in a.keys().chain(b.keys().filter(|t| !a.contains_key(t))) {
        let (x, y) = (a.get(t).cloned().or_else(|| own(t)), b.get(t).cloned().or_else(|| own(t)));
        let same = match (&x, &y) {
            (Some(Val::Number(x)), Some(Val::Number(y))) => (x - y).abs() < 1e-3,
            _ => x == y,
        };
        if same {
            continue;
        }
        let of = match t.what {
            _ if !seen(t) => &mut s.others,
            What::There | What::Drawn(_) => &mut s.objects,
            What::Shape(_) => &mut s.shapes,
            What::Slot(_) => &mut s.materials,
            What::Number(_) => &mut s.numbers,
            What::Place(_) | What::Turn(_) | What::Size(_) => &mut s.places,
            What::Swings => &mut s.swings,
            What::Else => &mut s.others,
        };
        *of += 1;
    }
    s
}

#[allow(clippy::too_many_arguments)]
pub(super) fn made(logic: &Logic, game: &Values, wearing: &Wearing, seen: &dyn Fn(&Thing) -> bool, saved: &dyn Fn(&Thing) -> Option<f32>, missing: usize, worn: &Worn, loader: &mut Loader) -> Result<Menu> {
    let mut now = Now { game, chosen: wearing.set.clone() };
    let there = |o: usize| saved(&Thing { at: o, what: What::There }).unwrap_or(0.) > 0.5;
    let base = logic.now(&mut now, loader)?;
    let things = |state: &State, now: &Now| {
        let (mut things, skipped) = logic.things(state, now, saved);
        logic.ruled(now, &mut things, &there);
        (things, skipped)
    };
    let (is, skipped) = things(&base, &now);
    let worn_now = worn.there(&is, saved);
    let mut menu = Menu { controls: vec![], missing, layers: (logic.len(), skipped), why: BTreeMap::new() };
    let chosen: BTreeMap<String, f32> = now.chosen.clone();
    for item in &logic.menu {
        loader.limits.check("reading the avatar's menu")?;
        let is_now = logic.value(&now, &item.param);
        let mut control = Control { path: item.path.clone(), kind: item.kind, param: item.param.clone(), value: item.value, now: is_now.unwrap_or(0.), reads: Reads::Unseen, shows: Shows::default(), parts: vec![] };
        if is_now.is_none() || Logic::is_the_game_s(&item.param) || !logic.asks(&base, &item.param) {
            menu.controls.push(control);
            continue;
        }
        let tries = match item.kind {
            Kind::Slider => vec![0., 0.5, 1.],
            _ if (control.now - item.value).abs() < 1e-3 => vec![0.],
            _ => vec![item.value],
        };
        let (mut sure, mut why) = (true, BTreeSet::new());
        for v in tries {
            let state = logic.then(&base, &mut now, &item.param, v, loader)?;
            sure &= logic.sure(&state, &item.param);
            why.extend(logic.why(&state, &item.param));
            let (then, _) = things(&state, &now);
            let s = differs(&is, &then, seen, saved);
            let most = |a: &mut usize, b: usize| *a = (*a).max(b);
            for (a, b) in [(&mut control.shows.objects, s.objects), (&mut control.shows.shapes, s.shapes), (&mut control.shows.materials, s.materials), (&mut control.shows.numbers, s.numbers), (&mut control.shows.places, s.places), (&mut control.shows.swings, s.swings), (&mut control.shows.others, s.others)] {
                most(a, b);
            }
            if item.kind != Kind::Slider && s.objects > 0 {
                let then = worn.there(&then, saved);
                control.parts = (0..then.len()).filter(|i| then[*i] != worn_now[*i]).map(|i| (worn.all[i].2.clone(), then[i])).collect();
            }
            now.chosen.clone_from(&chosen);
        }
        control.reads = match (sure, control.shows.any()) {
            (true, true) => Reads::Whole,
            (false, true) => Reads::Part,
            (true, false) => Reads::Unseen,
            (false, false) => Reads::Not,
        };
        why.into_iter().for_each(|w| *menu.why.entry(w).or_insert(0) += 1);
        menu.controls.push(control);
    }
    Ok(menu)
}
