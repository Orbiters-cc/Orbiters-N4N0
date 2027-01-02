//! The avatar's own menu, as VRChat shows it: each switch and slider, and what becomes of the avatar with it. Nothing of Unity runs and
//! nothing of the project is written.
use super::game::Values;
use super::logic::{Kind, Logic, Now, State, Thing, Val, What};
use super::*;
use crate::scene::build;
use prefab::MatSource;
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
    /// What is set with it: of clothes that exclude each other the one that goes, or what its state sets in the game.
    pub brings: Brings,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brings {
    /// Once it is switched on.
    pub on: Vec<Brought>,
    /// And once it is off.
    pub off: Vec<Brought>,
}

/// A parameter, what it is then, and what it is in the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Brought {
    pub param: String,
    pub to: f32,
    pub own: f32,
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

/// The materials of what has a mesh, and how each of them looked with some of its numbers set.
pub(super) struct Painted {
    pub of: HashMap<usize, Vec<MatSource>>,
    looks: HashMap<String, Option<String>>,
    shaders: HashMap<String, String>,
}

impl Painted {
    pub fn new(of: HashMap<usize, Vec<MatSource>>) -> Self {
        Self { of, looks: HashMap::new(), shaders: HashMap::new() }
    }
    /// Whether anything drawn here is another with the numbers of `b` than with those of `a`. A material has hundreds of numbers, and many
    /// do nothing: its shader reads them while another is on, or N4N0 does not draw what they are for.
    fn changes(&mut self, a: &HashMap<Thing, Val>, b: &HashMap<Thing, Val>, loader: &mut Loader) -> bool {
        let numbers = |all: &HashMap<Thing, Val>| {
            let mut by: BTreeMap<usize, Vec<(String, f32)>> = BTreeMap::new();
            for (t, v) in all {
                if let (What::Number(name), Val::Number(v) | Val::Mixed(v, _)) = (&t.what, v) {
                    by.entry(t.at).or_default().push((name.clone(), *v));
                }
            }
            by.values_mut().for_each(|n| n.sort_by(|a, b| a.0.cmp(&b.0)));
            by
        };
        let (a, b) = (numbers(a), numbers(b));
        let at: BTreeSet<usize> = a.keys().chain(b.keys()).copied().filter(|o| a.get(o) != b.get(o)).collect();
        at.into_iter().any(|o| {
            let of = self.of.get(&o).cloned().unwrap_or_default();
            of.iter().filter(|m| !matches!(m, MatSource::None)).any(|m| {
                let mut look = |n: Option<&Vec<(String, f32)>>| {
                    let m = n.map_or_else(|| m.clone(), |n| MatSource::Tuned(Box::new(m.clone()), n.clone()));
                    let key = format!("{m:?}");
                    self.looks.entry(key).or_insert_with(|| build::resolve_material(loader, &m, &mut self.shaders).ok().map(|l| format!("{l:?}"))).clone()
                };
                let (x, y) = (look(a.get(&o)), look(b.get(&o)));
                x.is_none() || x != y
            })
        })
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn made(logic: &Logic, game: &Values, wearing: &Wearing, seen: &dyn Fn(&Thing) -> bool, saved: &dyn Fn(&Thing) -> Option<f32>, missing: usize, worn: &Worn, painted: &mut Painted, loader: &mut Loader) -> Result<Menu> {
    let mut now = Now::new(game);
    let there = |o: usize| saved(&Thing { at: o, what: What::There }).unwrap_or(0.) > 0.5;
    let base = logic.now(&mut now, loader)?;
    let base = logic.set(base, &mut now, &wearing.set, loader)?;
    let things = |state: &State, now: &Now| {
        let (mut things, skipped) = logic.things(state, now, saved);
        logic.ruled(now, &mut things, &there);
        (things, skipped)
    };
    let (is, skipped) = things(&base, &now);
    let worn_now = worn.there(&is, saved);
    let mut menu = Menu { controls: vec![], missing, layers: (logic.len(), skipped), why: BTreeMap::new() };
    let (chosen, hand) = (now.chosen.clone(), now.hand.clone());
    for item in &logic.menu {
        loader.limits.check("reading the avatar's menu")?;
        let is_now = logic.value(&now, &item.param);
        let mut control = Control { path: item.path.clone(), kind: item.kind, param: item.param.clone(), value: item.value, now: is_now.unwrap_or(0.), reads: Reads::Unseen, shows: Shows::default(), parts: vec![], brings: Brings::default() };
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
            sure &= logic.sure(&state, &now, &item.param);
            why.extend(logic.why(&state, &item.param));
            let (then, _) = things(&state, &now);
            let mut s = differs(&is, &then, seen, saved);
            if s.numbers > 0 && !painted.changes(&is, &then, loader) {
                s.others += std::mem::take(&mut s.numbers);
            }
            let most = |a: &mut usize, b: usize| *a = (*a).max(b);
            for (a, b) in [(&mut control.shows.objects, s.objects), (&mut control.shows.shapes, s.shapes), (&mut control.shows.materials, s.materials), (&mut control.shows.numbers, s.numbers), (&mut control.shows.places, s.places), (&mut control.shows.swings, s.swings), (&mut control.shows.others, s.others)] {
                most(a, b);
            }
            if item.kind != Kind::Slider && s.objects > 0 {
                let then = worn.there(&then, saved);
                control.parts = (0..then.len()).filter(|i| then[*i] != worn_now[*i]).map(|i| (worn.all[i].2.clone(), then[i])).collect();
            }
            let with = std::mem::take(&mut now.hand);
            let mut back = BTreeMap::new();
            // (Pressed once more: what its state sets then is said as well.)
            let is_on = (control.now - item.value).abs() < 1e-3;
            if item.kind != Kind::Slider && (is_on || control.now == 0.) {
                logic.then(&state, &mut now, &item.param, control.now, loader)?;
                back = std::mem::take(&mut now.hand);
            }
            now.chosen.clone_from(&chosen);
            now.hand.clone_from(&hand);
            // (What a slider sets beside itself hangs from how far it is: not followed.)
            sure &= item.kind != Kind::Slider || with.keys().all(|p| *p == item.param || hand.contains_key(p));
            if item.kind != Kind::Slider {
                let all = |of: BTreeMap<String, f32>| of.into_iter().filter(|(p, v)| *p != item.param && hand.get(p) != Some(v)).filter_map(|(param, to)| Some(Brought { own: logic.value(&now, &param)?, param, to })).collect();
                let (then, back) = (all(with), all(back));
                control.brings = if is_on { Brings { on: back, off: then } } else { Brings { on: then, off: back } };
            }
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
