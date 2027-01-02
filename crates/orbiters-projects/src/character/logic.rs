//! What an avatar's logic makes of it: its FX controller, what VRCFury and Modular Avatar add to that at upload, and the values of its
//! parameters. Nothing is played: of each layer the state it comes to rest in is worked out, and what the clips of that state leave behind.
//! What is not certain is said to be so: a layer that could rest in two places, or that hangs from a value only the game knows.
use super::game::{test, Asked, Name, Values};
use super::*;
use prefab::MatSource;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Something of the avatar that its logic can change, and of which object (by its place in the hierarchy).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Thing {
    pub at: usize,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum What {
    /// The object itself is there.
    There,
    /// Its mesh is drawn; of a skinned one or of another.
    Drawn(bool),
    /// So much of a blend shape, in hundredths.
    Shape(String),
    /// The material of a slot.
    Slot(usize),
    /// A number of its materials, as the animation names it (`_Hue`, `_Color.r`).
    Number(String),
    /// Where it is, how it is turned and how large it is: x, y, z (w).
    Place(u8),
    Turn(u8),
    Size(u8),
    /// A PhysBone of it swings.
    Swings,
    /// Something that is not drawn here: a sound, particles, a light, a contact.
    Else,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Val {
    Number(f32),
    /// So much, and so much of what it was saved with.
    Mixed(f32, f32),
    Material(Option<yaml::Ref>),
}

/// A value and how much of it is this, where several are mixed: the rest is as the avatar was saved.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    sum: f32,
    share: f32,
    material: Option<Option<yaml::Ref>>,
}

pub(super) fn asset(loader: &mut Loader, guid: &str) -> Result<String> {
    loader.limits.check("reading the avatar's logic")?;
    let path = loader.assets.path(guid).context("missing FX asset")?;
    ensure!(path.metadata()?.len() <= loader.limits.max_yaml_bytes, "FX asset is too large");
    let text = std::fs::read_to_string(&path);
    loader.files.push(path);
    Ok(text?)
}

/// The documents of one asset, each parsed when it is wanted.
struct Docs<'t>(HashMap<i64, (yaml::Doc<'t>, OnceCell<Value>)>);

impl<'t> Docs<'t> {
    fn new(text: &'t str) -> Self {
        Self(yaml::documents(text).into_iter().map(|d| (d.id, (d, OnceCell::new()))).collect())
    }
    fn get(&self, id: i64) -> Option<&Value> {
        self.0.get(&id).map(|(d, v)| v.get_or_init(|| d.parse()))
    }
    fn of_class(&self, id: i64, class: u32) -> Option<&Value> {
        self.0.get(&id).filter(|d| d.0.class == class)?;
        self.get(id)
    }
}

// --- The parameters.

/// How the game has the avatar stand, whatever its controller begins with.
const STANDING: [(&str, f32); 3] = [("Grounded", 1.), ("Upright", 1.), ("ScaleFactor", 1.)];

/// What only the game says, and not as its controller begins with it: who looks, with which headset, for which kind of computer.
const UNKNOWN: [&str; 7] = ["IsLocal", "TrackingType", "VRMode", "AvatarVersion", "PreviewMode", "IsOnFriendsList", "IsAnimatorEnabled"];

/// What the game sets by itself: nobody's to choose.
const GAMES: [&str; 22] = [
    "Viseme", "Voice", "GestureLeft", "GestureRight", "GestureLeftWeight", "GestureRightWeight", "AngularY", "VelocityX", "VelocityY", "VelocityZ", "VelocityMagnitude", "Upright", "Grounded", "Seated",
    "AFK", "MuteSelf", "InStation", "Earmuffs", "ScaleModified", "ScaleFactor", "ScaleFactorInverse", "EyeHeightAsMeters",
];

struct Param {
    default: f32,
    /// What it is called in the game; none: that is not known.
    name: Option<Name>,
}

/// With the values of the game, or as the avatar is before anything was chosen.
#[derive(Clone, Copy, PartialEq)]
enum With {
    Game,
    Defaults,
}

#[derive(Default)]
struct Params {
    all: HashMap<String, Param>,
    /// What was asked of the game's values, and which parameters mattered, since each was last taken.
    asked: RefCell<Vec<Asked>>,
    used: RefCell<BTreeSet<String>>,
}

/// The game's values, and those somebody chose here over them.
pub(super) struct Now<'v> {
    pub game: &'v Values,
    pub chosen: BTreeMap<String, f32>,
    /// Of those, what somebody set, and what was set with it: it stays so, whatever a state of the avatar would set it to.
    pub hand: BTreeMap<String, f32>,
    /// Those nothing that is set with another changes.
    fixed: BTreeMap<String, f32>,
}

impl<'v> Now<'v> {
    pub fn new(game: &'v Values) -> Self {
        Self { game, chosen: BTreeMap::new(), hand: BTreeMap::new(), fixed: BTreeMap::new() }
    }
}

impl Params {
    fn add(&mut self, id: &str, default: f32, name: Option<Name>) {
        self.all.entry(id.into()).or_insert(Param { default, name });
    }

    /// None: there is no such parameter, or what is asked of it is not known.
    fn is(&self, now: &Now, with: With, id: &str, mode: i64, than: f32) -> Option<bool> {
        let p = self.all.get(id).filter(|_| !UNKNOWN.contains(&id))?;
        self.used.borrow_mut().insert(id.into());
        if let Some(v) = now.chosen.get(id) {
            return test(mode, if with == With::Game { *v } else { p.default }, than);
        }
        let Some(name) = &p.name else { return test(mode, p.default, than) };
        let asked = Asked::ask(now.game, name.clone(), p.default, mode, than)?;
        let yes = match with {
            With::Game => asked.yes,
            With::Defaults => test(mode, p.default, than)?,
        };
        self.ask(asked);
        Some(yes)
    }

    fn ask(&self, asked: Asked) {
        let mut all = self.asked.borrow_mut();
        if !all.contains(&asked) {
            all.push(asked);
        }
    }

    /// How much it is, where that is what matters.
    fn number(&self, now: &Now, id: &str) -> Option<f32> {
        let p = self.all.get(id).filter(|_| !UNKNOWN.contains(&id))?;
        self.used.borrow_mut().insert(id.into());
        if let Some(v) = now.chosen.get(id) {
            return Some(*v);
        }
        let Some(name) = &p.name else { return Some(p.default) };
        let v = now.game.of(name).unwrap_or(p.default);
        self.ask(Asked::ask(now.game, name.clone(), p.default, 6, v)?);
        Some(v)
    }

}

// --- What a clip does.

#[derive(Debug)]
struct Curve {
    path: String,
    way: Way,
    /// When, how much, and how steep before and after it.
    keys: Vec<[f32; 4]>,
    materials: Vec<(f32, Option<yaml::Ref>)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Way {
    To(What),
    /// It moves a parameter.
    Param(String),
    /// The body's own muscles.
    Body,
}

#[derive(Debug, Default)]
struct Clip {
    curves: Vec<Curve>,
    loops: bool,
    long: f32,
}

/// The game's own words in an animation for what a component has.
fn way(class: i64, attribute: &str, script: &Value, physbones: &RefCell<HashMap<String, bool>>, loader: &Loader) -> Way {
    let axis = |a: &str| a.rsplit('.').next().and_then(|x| ["x", "y", "z", "w"].iter().position(|k| *k == x)).unwrap_or(0) as u8;
    Way::To(match class {
        1 if attribute == "m_IsActive" => What::There,
        23 | 137 if attribute == "m_Enabled" => What::Drawn(class == 137),
        23 | 137 if attribute.starts_with("material.") => What::Number(attribute[9..].into()),
        137 if attribute.starts_with("blendShape.") => What::Shape(attribute[11..].into()),
        23 | 137 if attribute.starts_with("m_Materials.Array.data[") => What::Slot(attribute[23..].trim_end_matches(']').parse().unwrap_or(usize::MAX)),
        4 if attribute.starts_with("m_LocalScale") => What::Size(axis(attribute)),
        4 if attribute.starts_with("m_LocalPosition") => What::Place(axis(attribute)),
        4 if attribute.starts_with("m_LocalRotation") => What::Turn(axis(attribute)),
        95 => return Way::Param(attribute.into()),
        114 if attribute == "m_Enabled" => {
            let Some(guid) = script.as_ref().and_then(|r| r.guid) else { return Way::To(What::Else) };
            let is = *physbones.borrow_mut().entry(guid).or_insert_with_key(|g| {
                // (Both are names of VRChat's own: the script of its package, and the library it was in before.)
                g == PHYSBONE || loader.assets.path(g).and_then(|p| Some(p.file_stem()?.to_string_lossy().contains("PhysBone"))) == Some(true)
            });
            if is { What::Swings } else { What::Else }
        }
        _ => What::Else,
    })
}

/// The library VRChat's PhysBones are in (`VRC.SDK3.Dynamics.PhysBone.dll`).
const PHYSBONE: &str = "2a2c05204084d904aa4945ccff20d8e5";

impl Clip {
    fn read(v: &Value, physbones: &RefCell<HashMap<String, bool>>, loader: &Loader) -> Self {
        let mut curves = vec![];
        let key = |k: &Value, of: &dyn Fn(&Value) -> f32| [k.get("time").f32_or(0.), of(k.get("value")), of(k.get("inSlope")), of(k.get("outSlope"))];
        for b in v.get("m_FloatCurves").items() {
            let way = way(b.get("classID").as_i64().unwrap_or(0), b.get("attribute").str_or(""), b.get("script"), physbones, loader);
            // (A slope that is no number is a step.)
            let keys: Vec<_> = b.at(&["curve", "m_Curve"]).items().iter().filter(|k| k.get("value").as_f32().is_some()).map(|k| key(k, &|v| v.f32_or(f32::INFINITY))).collect();
            if !keys.is_empty() {
                curves.push(Curve { path: b.get("path").str_or("").into(), way, keys, materials: vec![] });
            }
        }
        for (list, of, axes) in [("m_PositionCurves", What::Place as fn(u8) -> What, 3), ("m_ScaleCurves", What::Size, 3), ("m_RotationCurves", What::Turn, 4)] {
            for b in v.get(list).items() {
                for axis in 0..axes {
                    let keys = b.at(&["curve", "m_Curve"]).items().iter().map(|k| key(k, &|v| v.get(["x", "y", "z", "w"][axis]).f32_or(0.))).collect();
                    curves.push(Curve { path: b.get("path").str_or("").into(), way: Way::To(of(axis as u8)), keys, materials: vec![] });
                }
            }
        }
        for b in v.get("m_EulerCurves").items() {
            curves.push(Curve { path: b.get("path").str_or("").into(), way: Way::To(What::Else), keys: vec![[0.; 4]], materials: vec![] });
        }
        for b in v.get("m_PPtrCurves").items() {
            let way = way(b.get("classID").as_i64().unwrap_or(0), b.get("attribute").str_or(""), b.get("script"), physbones, loader);
            let materials = b.get("curve").items().iter().map(|k| (k.get("time").f32_or(0.), k.get("value").as_ref().filter(|r| !r.is_null()))).collect();
            curves.push(Curve { path: b.get("path").str_or("").into(), way, keys: vec![], materials });
        }
        curves.retain(|c| !c.keys.is_empty() || !c.materials.is_empty());
        let muscles = |c: &Curve| matches!(&c.way, Way::Param(p) if MUSCLES.iter().any(|m| p.contains(m)));
        for c in &mut curves {
            if muscles(c) {
                c.way = Way::Body;
            }
        }
        let long = v.at(&["m_AnimationClipSettings", "m_StopTime"]).f32_or(0.);
        let last = curves.iter().filter_map(|c| c.keys.last().map(|k| k[0]).or(c.materials.last().map(|m| m.0))).fold(0., f32::max);
        Self { curves, loops: v.at(&["m_AnimationClipSettings", "m_LoopTime"]).as_bool() != Some(false), long: long.max(last) }
    }
}

/// In the names of the body's muscles, which an animator has beside its parameters.
const MUSCLES: [&str; 14] = ["Left-Right", "Front-Back", "In-Out", "Down-Up", "Nod ", "Stretch", "Stretched", "RootT.", "RootQ.", "MotionT.", "MotionQ.", "FootT.", "FootQ.", "Spread"];

impl Curve {
    fn steady(&self) -> bool {
        self.keys.windows(2).all(|k| (k[0][1] - k[1][1]).abs() < 1e-5) && self.materials.windows(2).all(|m| m[0].1 == m[1].1)
    }

    fn at(&self, t: f32) -> f32 {
        let (first, last) = (self.keys[0], self.keys[self.keys.len() - 1]);
        if t <= first[0] {
            return first[1];
        }
        if t >= last[0] {
            return last[1];
        }
        let i = self.keys.partition_point(|k| k[0] <= t);
        let (a, b) = (self.keys[i - 1], self.keys[i]);
        let d = b[0] - a[0];
        if !a[3].is_finite() || !b[2].is_finite() || d <= 0. {
            return a[1];
        }
        let x = (t - a[0]) / d;
        let (x2, x3) = (x * x, x * x * x);
        (2. * x3 - 3. * x2 + 1.) * a[1] + (x3 - 2. * x2 + x) * d * a[3] + (3. * x2 - 2. * x3) * b[1] + (x3 - x2) * d * b[2]
    }

    fn material_at(&self, t: f32) -> Option<yaml::Ref> {
        self.materials.iter().rev().find(|m| m.0 <= t + 1e-5).or(self.materials.first()).and_then(|m| m.1.clone())
    }
}

/// One that is played: how much of it, and where in it.
struct Play {
    clip: Rc<Clip>,
    share: f32,
    /// 0 to 1; none: to its end.
    at: Option<f32>,
}
use std::rc::Rc;

/// The clips already read, whichever asset they are in.
#[derive(Default)]
struct Clips {
    read: HashMap<(Option<String>, usize, i64), Option<Rc<Clip>>>,
    physbones: RefCell<HashMap<String, bool>>,
}

// --- The layers.

/// Where the objects of an animation are looked for: in this one and then in each it hangs from, by the path as it is or as it is written
/// anew.
#[derive(Clone, Debug, Default)]
struct Base {
    roots: Vec<usize>,
    rewrites: Vec<(String, String, bool)>,
}

/// A controller, and what its parameters are called here.
struct Controller<'t> {
    docs: Docs<'t>,
    base: Base,
    /// Those that are only this one's own, by the name they have in it.
    own: Own,
}

/// Which names of a piece that was added are only its own.
#[derive(Clone, Debug, Default)]
struct Own {
    /// None: all names are everybody's.
    mark: Option<String>,
    everybodys: Vec<String>,
    all: bool,
}

impl Own {
    fn id(&self, name: &str) -> String {
        let Some(mark) = &self.mark else { return name.into() };
        let mut everybodys = self.all || GAMES.contains(&name) || UNKNOWN.contains(&name);
        for rule in &self.everybodys {
            let (not, rule) = rule.strip_prefix('!').map_or((false, rule.as_str()), |r| (true, r));
            if rule.strip_suffix('*').map_or(name == rule, |start| name.starts_with(start)) {
                everybodys = !not;
                if not {
                    break;
                }
            }
        }
        if everybodys || name.is_empty() { name.into() } else { format!("{name}{mark}") }
    }
}

enum Layer {
    /// Of this controller, its machine.
    Machine { of: usize, machine: i64 },
    /// One of VRCFury's: on while its parameter is, or as far as that is.
    Toggle(Toggle),
    /// Nothing of it is known.
    Unknown,
}

#[derive(Debug, Default)]
struct Toggle {
    param: String,
    slider: bool,
    /// A slider that does nothing at its start.
    rests: bool,
    acts: Vec<Act>,
    /// Something of it is not understood.
    part: bool,
    tags: Vec<String>,
    /// On when none of the others of its tags is.
    otherwise: bool,
    drives: Vec<String>,
}

/// Something a toggle does.
#[derive(Debug)]
enum Act {
    Set(Thing, Val),
    Play(Rc<Clip>, Base),
}

/// What one layer makes of the avatar.
#[derive(Clone, Default)]
struct Found {
    state: Option<i64>,
    things: HashMap<Thing, Part>,
    asks: BTreeSet<String>,
    /// Parameters something of it sets to another value than they have; the value, where it is known.
    drives: Vec<(String, Option<f32>)>,
    /// Those an animation of it holds at a value.
    moves: Vec<(String, f32)>,
    /// All of it is known.
    whole: bool,
    /// And if not, why: for the log.
    why: BTreeSet<&'static str>,
}

impl Found {
    fn part(&mut self, why: &'static str) {
        self.whole = false;
        self.why.insert(why);
    }
}

/// Where a transition leads.
#[derive(Clone, Copy, PartialEq)]
enum To {
    State(i64),
    Machine(i64),
    Exit,
}

/// A layer's state machine.
struct Machine<'a, 't> {
    c: &'a Controller<'t>,
    machine: i64,
    params: &'a Params,
    now: &'a Now<'a>,
    /// What the states on the way set.
    drives: RefCell<Vec<(String, Option<f32>)>>,
    /// Only those that are entered from here on say so.
    hears: Cell<bool>,
    /// What was not known, the last time something was not.
    why: Cell<&'static str>,
}

impl<'a> Machine<'a, '_> {
    fn is(&self, with: With, name: &str, mode: i64, than: f32) -> Option<bool> {
        let id = self.c.own.id(name);
        let is = self.params.is(self.now, with, &id, mode, than);
        if is.is_none() {
            self.why.set(if UNKNOWN.contains(&id.as_str()) { "only the game knows" } else if self.params.all.contains_key(&id) { "an odd condition" } else { "a parameter nothing has" });
        }
        is
    }

    /// Where these transitions lead, when all that would be taken lead to one place. The outer None: that is not known.
    fn choose(&self, transitions: &Value, with: With, entry: bool) -> Option<Option<To>> {
        let mut found = None;
        for r in transitions.items() {
            let t = self.c.docs.get(id(r))?;
            if t.get("m_Mute").as_bool() == Some(true) {
                continue;
            }
            if t.get("m_Solo").as_bool() == Some(true) {
                self.why.set("a transition alone");
                return None;
            }
            let conditions = t.get("m_Conditions").items();
            // (One that waits for nothing is never taken; one that waits for the end of its state always is, in the end.)
            if conditions.is_empty() && !entry && t.get("m_HasExitTime").as_bool() != Some(true) {
                continue;
            }
            let mut yes = true;
            for c in conditions {
                yes &= self.is(with, c.get("m_ConditionEvent").as_str()?, c.get("m_ConditionMode").as_i64()?, c.get("m_EventTreshold").f32_or(0.))?;
                if !yes {
                    break;
                }
            }
            if !yes {
                continue;
            }
            let to = match (t.get("m_IsExit").as_bool(), id(t.get("m_DstStateMachine"))) {
                (Some(true), _) => To::Exit,
                (_, 0) => To::State(id(t.get("m_DstState"))),
                (_, m) => To::Machine(m),
            };
            if found.is_some_and(|f| f != to) {
                self.why.set("two ways to go");
                return None;
            }
            found = Some(to);
            // (The first is taken at once.)
            if entry {
                break;
            }
        }
        Some(found)
    }

    fn enter(&self, machine: i64, with: With, depth: usize) -> Option<i64> {
        let m = self.c.docs.get(machine).filter(|_| depth < 8)?;
        if depth > 0 {
            self.behaviours(m, with)?;
        }
        match self.choose(m.get("m_EntryTransitions"), with, true)? {
            Some(To::State(s)) => Some(s),
            Some(To::Machine(m)) => self.enter(m, with, depth + 1),
            Some(To::Exit) => None,
            None => Some(id(m.get("m_DefaultState"))),
        }
    }

    /// The machine a state is in, under this one.
    fn home(&self, state: i64, machine: i64, depth: usize) -> Option<i64> {
        let m = self.c.docs.get(machine).filter(|_| depth < 8)?;
        if m.get("m_ChildStates").items().iter().any(|s| id(s.get("m_State")) == state) {
            return Some(machine);
        }
        m.get("m_ChildStateMachines").items().iter().find_map(|s| self.home(state, id(s.get("m_StateMachine")), depth + 1))
    }

    /// The state it stays in, once it is in this one.
    fn rest(&self, mut at: i64, with: With) -> Option<i64> {
        let root = self.c.docs.get(self.machine)?;
        let mut seen = HashSet::new();
        while seen.insert(at) && seen.len() <= 64 {
            let state = self.c.docs.of_class(at, 1102)?;
            self.behaviours(state, with)?;
            self.hears.set(true);
            let any = self.choose(root.get("m_AnyStateTransitions"), with, false)?;
            if let Some(to) = any.filter(|to| *to != To::State(at)) {
                at = match to {
                    To::State(s) => s,
                    To::Machine(m) => self.enter(m, with, 1)?,
                    To::Exit => return None,
                };
                if seen.contains(&at) && any.is_some_and(|to| matches!(to, To::Machine(_))) {
                    return Some(at);
                }
                continue;
            }
            match self.choose(state.get("m_Transitions"), with, false)? {
                None => return Some(at),
                // (It would come back at once, again and again.)
                Some(_) if any.is_some() => {
                    self.why.set("goes round");
                    return None;
                }
                Some(To::State(s)) if s == at => return Some(at),
                Some(To::State(s)) => at = s,
                Some(To::Machine(m)) => at = self.enter(m, with, 1)?,
                Some(To::Exit) => {
                    let home = self.home(at, self.machine, 0).unwrap_or(self.machine);
                    // (Out of one within another: what follows is in the outer one, which is not followed.)
                    if home != self.machine {
                        self.why.set("out of a machine within another");
                        return None;
                    }
                    at = self.enter(self.machine, with, 0)?;
                }
            }
        }
        self.why.set("goes round");
        None
    }

    /// None: one of them does something that is not known here.
    fn behaviours(&self, of: &Value, with: With) -> Option<()> {
        for r in of.get("m_StateMachineBehaviours").items() {
            let b = self.c.docs.get(id(r))?;
            if let Some((_, drives)) = b.entries().iter().find(|(k, _)| k == "parameters") {
                for p in drives.items() {
                    let (name, set) = (self.c.own.id(p.get("name").as_str()?), p.get("type").as_i64() == Some(0));
                    let value = p.get("value").f32_or(0.);
                    if !self.hears.get() || set && self.params.is(self.now, with, &name, 6, value) == Some(true) {
                        continue;
                    }
                    let mut drives = self.drives.borrow_mut();
                    drives.retain(|d| d.0 != name);
                    drives.push((name, set.then_some(value)));
                }
            // What follows the body, how it walks, and sounds: nothing one sees come and go.
            } else if !["trackingHead", "disableLocomotion", "enterPoseSpace", "PlaybackOrder", "debugString"].iter().any(|k| !b.get(k).is_null()) {
                self.why.set("a behaviour that is not known");
                return None;
            }
        }
        Some(())
    }

    /// The state the layer is in, whichever way it came there.
    fn state(&self) -> Option<i64> {
        self.behaviours(self.c.docs.get(self.machine)?, With::Game)?;
        let at = self.rest(self.enter(self.machine, With::Game, 0)?, With::Game)?;
        if let Some(before) = self.enter(self.machine, With::Defaults, 0).and_then(|s| self.rest(s, With::Defaults)) {
            if self.rest(before, With::Game)? != at {
                self.why.set("hangs from what was before");
                return None;
            }
        }
        Some(at)
    }

    /// The clips that are played for good. False: not all of them are known.
    fn motion(&self, motion: &'a Value, share: f32, depth: usize, out: &mut Vec<(&'a Value, f32)>) -> bool {
        if id(motion) == 0 || share <= 1e-4 {
            return true;
        }
        let Some(tree) = self.c.docs.of_class(id(motion), 206).filter(|_| motion.get("guid").is_null() && depth < 24) else {
            out.push((motion, share));
            return !self.c.docs.0.contains_key(&id(motion)) || self.c.docs.of_class(id(motion), 74).is_some();
        };
        let children = tree.get("m_Childs").items();
        let is = |name: &Value, mode, than| self.is(With::Game, name.as_str().unwrap_or(""), mode, than);
        let number = |name: &Value| self.params.number(self.now, &self.c.own.id(name.as_str().unwrap_or("")));
        match tree.get("m_BlendType").as_i64() {
            _ if children.is_empty() => true,
            Some(0) => {
                let (name, at) = (tree.get("m_BlendParameter"), |c: &Value| c.get("m_Threshold").f32_or(0.));
                let last = children.len() - 1;
                // (Below the first and above the last one, that one alone is played; between two, both are.)
                let alone = children.iter().enumerate().find(|(i, c)| {
                    is(name, 6, at(c)) == Some(true) || (*i == 0 && is(name, 4, at(c)) == Some(true)) || (*i == last && is(name, 3, at(c)) == Some(true))
                });
                if let Some((_, c)) = alone {
                    return self.motion(c.get("m_Motion"), share, depth + 1, out);
                }
                let Some(x) = number(name) else { return false };
                let Some(k) = children.windows(2).position(|c| at(&c[0]) <= x && x <= at(&c[1])) else { return false };
                let (a, b) = (&children[k], &children[k + 1]);
                let much = (x - at(a)) / (at(b) - at(a)).max(1e-6);
                self.motion(a.get("m_Motion"), share * (1. - much), depth + 1, out) & self.motion(b.get("m_Motion"), share * much, depth + 1, out)
            }
            Some(4) => {
                let weights: Vec<Option<f32>> = children
                    .iter()
                    .map(|c| {
                        let name = c.get("m_DirectBlendParameter");
                        if is(name, 6, 0.) == Some(true) { Some(0.) } else if is(name, 6, 1.) == Some(true) { Some(1.) } else { number(name) }
                    })
                    .collect();
                let all: f32 = weights.iter().flatten().sum();
                let of = if tree.get("m_NormalizedBlendValues").as_bool() == Some(true) && all > 0. { all } else { 1. };
                let mut known = true;
                for (c, w) in children.iter().zip(weights) {
                    known &= w.is_some_and(|w| self.motion(c.get("m_Motion"), share * w.max(0.) / of, depth + 1, out));
                }
                known
            }
            Some(_) => {
                let names = [tree.get("m_BlendParameter"), tree.get("m_BlendParameterY")];
                let on = children.iter().find(|c| ["x", "y"].iter().zip(names).all(|(axis, name)| is(name, 6, c.at(&["m_Position", axis]).f32_or(0.)) == Some(true)));
                on.is_some_and(|c| self.motion(c.get("m_Motion"), share, depth + 1, out))
            }
            None => false,
        }
    }
}

// --- All of it.

/// The texts of all controllers an avatar has, before anything of them is read.
#[derive(Default)]
pub(super) struct Texts(Vec<(String, i64, Base, Own)>);

pub(super) struct Logic<'t> {
    params: Params,
    controllers: Vec<Controller<'t>>,
    layers: Vec<Layer>,
    clips: RefCell<Clips>,
    names: HashMap<usize, Vec<(String, usize)>>,
    pub menu: Vec<Item>,
    /// Modular Avatar's, in their order.
    rules: Vec<Rule>,
}

/// A control of the avatar's menu, as it is written down.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    /// The menus it is in, and its own name last.
    pub path: Vec<String>,
    pub kind: Kind,
    pub param: String,
    pub value: f32,
}

/// What sort of control it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Switch,
    /// On only as long as it is held.
    Button,
    Slider,
}
use serde::{Deserialize, Serialize};

/// Something of Modular Avatar's that is so while its object is there and its menu item is chosen.
struct Rule {
    /// The objects that must be there.
    on: Vec<usize>,
    when: Option<(String, f32)>,
    not: bool,
    does: Vec<(Thing, Val)>,
}

/// What the avatar is, by all it has: each thing and its value, where that is not as it was saved.
#[derive(Clone, Default)]
pub(super) struct State {
    of: Vec<Found>,
}

fn guid_of(v: &Value) -> Option<(String, i64)> {
    // (VRCFury keeps what it refers to twice: as Unity does, and by a text that outlives a reinstalled package.)
    let r = v.get("objRef").as_ref().filter(|r| r.guid.is_some()).or_else(|| v.as_ref());
    if let Some((g, id)) = r.and_then(|r| Some((r.guid?, r.file_id))) {
        return Some((g, id));
    }
    let (guid, id) = v.get("id").as_str()?.split('|').next()?.split_once(':')?;
    Some((guid.into(), id.parse().ok()?))
}

pub(super) fn on(v: &Value, k: &str) -> bool {
    v.get(k).as_bool() == Some(true)
}

/// VRCFury's pieces: each with the object it is on, and what its other parts are found by.
struct Piece<'g> {
    key: i64,
    at: usize,
    class: &'g str,
    data: &'g Value,
    whole: &'g Value,
    /// What the names that are only its own are marked with here: the object it is on, and which of several there.
    mark: String,
}

fn pieces<'g>(c: &Character, graph: &'g Graph, rig: &Rig) -> Vec<Piece<'g>> {
    let mut all = vec![];
    for (&key, obj) in &graph.objects {
        let Obj::Behaviour(b) = obj else { continue };
        let (Some(&at), Some(v)) = (rig.objects.get(&b.game_object), b.properties.as_deref()) else { continue };
        if !b.enabled || v.get("references").is_null() {
            continue;
        }
        let roots: Vec<i64> = v.at(&["content", "rid"]).as_i64().into_iter().chain(v.at(&["config", "features"]).items().iter().filter_map(|f| f.get("rid").as_i64())).collect();
        for (rid, class, data) in fields::referenced(v) {
            if roots.contains(&rid) {
                all.push(Piece { key, at, class, data, whole: v, mark: String::new() });
            }
        }
    }
    all.sort_by_key(|p| (p.at, p.key));
    let mut same: HashMap<&str, usize> = HashMap::new();
    for p in all.iter_mut().filter(|p| p.class == "FullController") {
        let n = same.entry(c.skeleton.names.get(p.at).map_or("", |n| n)).and_modify(|n| *n += 1).or_insert(0);
        p.mark = format!("~{}{}", c.skeleton.names[p.at], if *n == 0 { String::new() } else { format!("~{n}") });
    }
    all
}

/// Which of the avatar's objects one of Modular Avatar's references is.
pub(super) fn refers(v: &Value, c: &Character, rig: &Rig) -> Option<usize> {
    let direct = rig.objects.get(&id(v.get("targetObject"))).copied();
    direct.or_else(|| match v.get("referencePath").str_or("") {
        "" => None,
        "$$$AVATAR_ROOT$$$" => Some(0),
        path => path.split('/').try_fold(0, |at, name| c.skeleton.children(at).find(|&j| c.skeleton.names[j] == name)),
    })
}

fn upward(c: &Character, at: usize) -> Vec<usize> {
    std::iter::successors(Some(at), |&i| c.skeleton.parent(i)).collect()
}

/// The components that are not VRCFury's, in the order of the hierarchy.
pub(super) fn others<'g>(graph: &'g Graph, rig: &Rig) -> Vec<(usize, i64, &'g Value)> {
    let mut all: Vec<_> = graph
        .objects
        .iter()
        .filter_map(|(&k, obj)| {
            let Obj::Behaviour(b) = obj else { return None };
            Some((*rig.objects.get(&b.game_object)?, k, b.properties.as_deref().filter(|v| b.enabled && v.get("references").is_null())?))
        })
        .collect();
    all.sort_by_key(|x| (x.0, x.1));
    all
}

impl Texts {
    /// Those of the avatar itself and those that are merged into it. What is not there is left out, and said.
    pub(super) fn read(c: &Character, rig: &Rig, graph: &Graph, d: &Value, loader: &mut Loader) -> Result<(Self, usize)> {
        let (mut all, mut missing) = (vec![], 0);
        let mut put = |loader: &mut Loader, of: Option<(String, i64)>, base: Base, own: Own| -> Result<()> {
            let Some((guid, id)) = of else {
                missing += 1;
                return Ok(());
            };
            match asset(loader, &guid) {
                Ok(text) => all.push((text, id, base, own)),
                Err(_) => {
                    loader.limits.check("reading the avatar's logic")?;
                    missing += 1;
                }
            }
            Ok(())
        };
        let fx = |v: &Value| v.as_i64() == Some(5);
        for layer in d.get("baseAnimationLayers").items() {
            if fx(layer.get("type")) && id(layer.get("animatorController")) != 0 && !on(layer, "isDefault") {
                put(loader, guid_of(layer.get("animatorController")), Base { roots: vec![0], ..Base::default() }, Own::default())?;
            }
        }
        for p in pieces(c, graph, rig).iter().filter(|p| p.class == "FullController") {
            let at = rig.objects.get(&id(p.data.get("rootObjOverride"))).copied().unwrap_or(p.at);
            let rewrites = p.data.get("rewriteBindings").items().iter().map(|r| (r.get("from").str_or("").to_owned(), r.get("to").str_or("").to_owned(), on(r, "delete"))).collect();
            let base = Base { roots: upward(c, at), rewrites };
            for one in p.data.get("controllers").items().iter().filter(|one| fx(one.get("type"))) {
                put(loader, guid_of(one.get("controller")), base.clone(), own_of(p))?;
            }
        }
        for (at, _, v) in others(graph, rig).into_iter().filter(|x| !x.2.get("pathMode").is_null() && fx(x.2.get("layerType"))) {
            let roots = if v.get("pathMode").as_i64() == Some(1) { vec![0] } else { vec![refers(v.get("relativePathRoot"), c, rig).unwrap_or(at)] };
            put(loader, guid_of(v.get("animator")), Base { roots, ..Base::default() }, Own::default())?;
        }
        Ok((Self(all), missing))
    }
}

/// The names of one of VRCFury's controllers that are only its own, and the mark they have here.
fn own_of(p: &Piece) -> Own {
    let everybodys: Vec<String> = p.data.get("globalParams").items().iter().filter_map(|g| g.as_str()).map(Into::into).collect();
    Own { mark: Some(p.mark.clone()), everybodys, all: on(p.data, "allNonsyncedAreGlobal") }
}

impl<'t> Logic<'t> {
    pub(super) fn new(texts: &'t Texts, c: &Character, rig: &Rig, graph: &Graph, d: &Value, loader: &mut Loader) -> Result<Self> {
        let mut params = Params::default();
        // What the avatar's own list of them says counts before what its controller begins with.
        let mut lists = vec![(guid_of(d.get("expressionParameters")), Own::default())];
        let pieces = pieces(c, graph, rig);
        for p in pieces.iter().filter(|p| p.class == "FullController") {
            lists.extend(p.data.get("prms").items().iter().map(|one| (guid_of(one.get("parameters")), own_of(p))));
        }
        for (list, own) in lists {
            let Some((guid, id)) = list else { continue };
            let Ok(text) = asset(loader, &guid) else {
                loader.limits.check("reading the avatar's logic")?;
                continue;
            };
            let Some(doc) = yaml::documents(&text).into_iter().find(|doc| doc.id == id) else { continue };
            for p in doc.parse().get("parameters").items() {
                let (name, default) = (p.get("name").str_or(""), p.get("defaultValue").f32_or(0.));
                params.add(&own.id(name), default, Some(own.named(name)));
            }
        }
        let mut controllers = vec![];
        let mut layers = vec![];
        for (text, root, base, own) in &texts.0 {
            let docs = Docs::new(text);
            let of = controllers.len();
            let Some(controller) = docs.of_class(*root, 91) else {
                layers.push(Layer::Unknown);
                controllers.push(Controller { docs: Docs(HashMap::new()), base: base.clone(), own: own.clone() });
                continue;
            };
            for p in controller.get("m_AnimatorParameters").items() {
                let key = match p.get("m_Type").as_i64() {
                    Some(1) => "m_DefaultFloat",
                    Some(3) => "m_DefaultInt",
                    Some(4) => "m_DefaultBool",
                    _ => continue,
                };
                let name = p.get("m_Name").str_or("");
                let standing = STANDING.iter().find(|s| s.0 == name).map(|s| s.1);
                if let Some(value) = standing.or(p.get(key).as_f32()) {
                    // (What no list of the avatar's has is not kept by the game: it is as the controller begins.)
                    params.add(&own.id(name), value, Some(own.named(name)));
                }
            }
            for (i, layer) in controller.get("m_AnimatorLayers").items().iter().enumerate() {
                if i != 0 && layer.get("m_DefaultWeight").as_f32() == Some(0.) {
                    continue;
                }
                let synced = layer.get("m_SyncedLayerIndex").as_i64().is_some_and(|n| n >= 0);
                let plain = i <= 1024 && !synced && layer.get("m_BlendingMode").as_i64().unwrap_or(0) == 0;
                layers.push(if plain { Layer::Machine { of, machine: id(layer.get("m_StateMachine")) } } else { Layer::Unknown });
            }
            controllers.push(Controller { docs, base: base.clone(), own: own.clone() });
        }
        let mut names: HashMap<usize, Vec<(String, usize)>> = HashMap::new();
        for i in 1..c.skeleton.len() {
            names.entry(c.skeleton.parent(i).unwrap_or(0)).or_default().push((c.skeleton.names[i].clone(), i));
        }
        let mut all = Self { params, controllers, layers, clips: RefCell::default(), names, menu: vec![], rules: vec![] };
        all.toggles(&pieces, c, rig, graph, loader)?;
        all.modular(c, rig, graph, loader)?;
        all.menus(&pieces, rig, graph, d, loader)?;
        Ok(all)
    }

    /// The object at a path of an animation. None: there is none, or there are two of them.
    fn object(&self, base: &Base, path: &str) -> Option<usize> {
        let mut path = path.to_owned();
        for (from, to, delete) in &base.rewrites {
            let rest = if from.is_empty() { Some(path.as_str()) } else { path.strip_prefix(from.as_str()).filter(|r| r.is_empty() || r.starts_with('/')) };
            let Some(rest) = rest.map(|r| r.trim_start_matches('/')) else { continue };
            if *delete {
                return None;
            }
            path = [to.trim_end_matches('/'), rest].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join("/");
        }
        base.roots.iter().find_map(|&root| {
            path.split('/').filter(|n| !n.is_empty()).try_fold(root, |at, name| {
                let mut all = self.names.get(&at)?.iter().filter(|(n, _)| n == name);
                let found = all.next()?.1;
                all.next().is_none().then_some(found)
            })
        })
    }

    fn clip(&self, of: usize, reference: &Value, loader: &mut Loader) -> Result<Option<Rc<Clip>>> {
        let Some(r) = reference.as_ref() else { return Ok(None) };
        let key = (r.guid.clone(), if r.guid.is_some() { 0 } else { of }, r.file_id);
        if let Some(known) = self.clips.borrow().read.get(&key) {
            return Ok(known.clone());
        }
        let clip = match &r.guid {
            None => self.controllers.get(of).and_then(|c| c.docs.of_class(r.file_id, 74)).map(|v| Clip::read(v, &self.clips.borrow().physbones, loader)),
            Some(guid) => match asset(loader, guid) {
                Ok(text) => {
                    let found = yaml::documents(&text).into_iter().find(|doc| doc.id == r.file_id && doc.class == 74);
                    found.map(|doc| Clip::read(&doc.parse(), &self.clips.borrow().physbones, loader))
                }
                Err(_) => {
                    loader.limits.check("reading the avatar's logic")?;
                    None
                }
            },
        };
        let clip = clip.map(Rc::new);
        self.clips.borrow_mut().read.insert(key, clip.clone());
        Ok(clip)
    }

    /// What a clip leaves behind, added to what the others of its layer do.
    fn play(&self, play: &Play, base: &Base, found: &mut Found) {
        for curve in &play.clip.curves {
            let steady = curve.steady();
            let at = match &curve.way {
                Way::Body => continue,
                Way::Param(name) => {
                    // (A parameter that an animation moves: what hangs from it is as far as it gets.)
                    if self.params.all.contains_key(name) {
                        let value = curve.at(play.at.map_or(play.clip.long, |t| t * play.clip.long));
                        if steady && play.share > 0.999 { found.moves.push((name.clone(), value)) } else { found.drives.push((name.clone(), None)) }
                    }
                    continue;
                }
                Way::To(What::Else) => {
                    // (Whatever it is, it is none of what is drawn here.)
                    if let Some(at) = self.object(base, &curve.path) {
                        let part = found.things.entry(Thing { at, what: What::Else }).or_insert(Part { sum: 0., share: 0., material: None });
                        part.sum += curve.keys.last().map_or(0., |k| k[1]) * play.share;
                        part.share += play.share;
                    }
                    continue;
                }
                Way::To(_) => self.object(base, &curve.path),
            };
            // (An object that is not there any more is nobody's loss.)
            let (Some(at), Way::To(what)) = (at, &curve.way) else { continue };
            if !steady && play.at.is_none() && play.clip.loops {
                found.part("an animation that goes on");
                continue;
            }
            let t = play.at.map_or(play.clip.long, |t| t.clamp(0., 1.) * play.clip.long);
            let part = found.things.entry(Thing { at, what: what.clone() }).or_insert(Part { sum: 0., share: 0., material: None });
            if curve.keys.is_empty() {
                if play.share > 0.5 {
                    part.material = Some(curve.material_at(t));
                }
            } else {
                part.sum += curve.at(t) * play.share;
            }
            part.share += play.share;
        }
    }

    /// What a layer makes of the avatar with these values; `from`: the state it was in before.
    fn layer(&self, layer: &Layer, now: &Now, from: Option<i64>, loader: &mut Loader) -> Result<Found> {
        self.params.used.borrow_mut().clear();
        let mut found = Found { whole: true, ..Found::default() };
        match layer {
            Layer::Unknown => found.part("a layer of another kind"),
            Layer::Machine { of, machine } => {
                let c = &self.controllers[*of];
                let m = Machine { c, machine: *machine, params: &self.params, now, drives: RefCell::default(), hears: Cell::new(from.is_none()), why: Cell::new("something that is not there") };
                found.state = match from {
                    Some(at) => m.rest(at, With::Game),
                    None => m.state(),
                };
                let mut clips = vec![];
                let state = found.state.and_then(|s| c.docs.get(s));
                if state.is_none() {
                    found.part(m.why.get());
                } else if !state.is_some_and(|s| m.motion(s.get("m_Motion"), 1., 0, &mut clips)) {
                    found.part("a tree that is not followed");
                }
                if let Some(s) = state {
                    let held = s.get("m_Speed").f32_or(1.) <= 0.;
                    let by = s.get("m_TimeParameter").str_or("");
                    let mut at = held.then_some(0.);
                    if on(s, "m_TimeParameterActive") {
                        at = self.params.number(now, &c.own.id(by));
                        if at.is_none() {
                            found.part("a time nothing says");
                        }
                    }
                    for (clip, share) in clips {
                        match self.clip(*of, clip, loader)? {
                            Some(clip) => self.play(&Play { clip, share, at }, &c.base, &mut found),
                            None => found.part("an animation that is not there"),
                        }
                    }
                }
                found.drives.extend(m.drives.into_inner());
            }
            Layer::Toggle(t) => {
                if t.part {
                    found.part("an action that is not known");
                }
                found.state = Some(0);
                let much = if t.slider { self.params.number(now, &t.param) } else { self.params.is(now, With::Game, &t.param, 1, 0.).map(|on| f32::from(u8::from(on))) };
                let Some(much) = much else {
                    found.part("only the game knows");
                    return Ok(found);
                };
                if t.slider && !(t.rests && much <= 0.) || !t.slider && much > 0. {
                    found.state = Some(1);
                    for act in &t.acts {
                        match act {
                            Act::Set(thing, Val::Number(v) | Val::Mixed(v, _)) => {
                                found.things.insert(thing.clone(), Part { sum: *v, share: 1., material: None });
                            }
                            Act::Set(thing, Val::Material(m)) => {
                                found.things.insert(thing.clone(), Part { sum: 0., share: 1., material: Some(m.clone()) });
                            }
                            Act::Play(clip, base) => self.play(&Play { clip: clip.clone(), share: 1., at: t.slider.then_some(much) }, base, &mut found),
                        }
                    }
                    // (Only as it is switched on.)
                    if from != Some(1) {
                        found.drives.extend(t.drives.iter().map(|p| (p.clone(), Some(1.))));
                    }
                } else if from == Some(1) {
                    found.drives.extend(t.drives.iter().map(|p| (p.clone(), Some(0.))));
                }
            }
        }
        found.asks = self.params.used.take();
        Ok(found)
    }

    /// How the avatar is with these values, whatever was chosen before them.
    pub(super) fn now(&self, now: &mut Now, loader: &mut Loader) -> Result<State> {
        let mut of = vec![];
        for layer in &self.layers {
            of.push(self.layer(layer, now, None, loader)?);
        }
        let mut state = State { of };
        // (What an animation makes of a parameter is what those layers find that ask for it.)
        for _ in 0..4 {
            let moved: BTreeMap<String, f32> = state.of.iter().flat_map(|f| &f.moves).filter(|(name, v)| self.params.number(now, name) != Some(*v)).cloned().collect();
            if moved.is_empty() {
                break;
            }
            let names: BTreeSet<String> = moved.keys().cloned().collect();
            now.chosen.extend(moved);
            for (layer, found) in self.layers.iter().zip(&mut state.of).filter(|(_, f)| !f.asks.is_disjoint(&names)) {
                *found = self.layer(layer, now, None, loader)?;
            }
        }
        Ok(state)
    }

    /// And then with what somebody set, one after the other, as they are pressed in the game: a state may hang from the one before it.
    pub(super) fn set(&self, mut state: State, now: &mut Now, set: &BTreeMap<String, f32>, loader: &mut Loader) -> Result<State> {
        now.fixed.clone_from(set);
        for (param, value) in set {
            state = self.then(&state, now, param, *value, loader)?;
        }
        now.fixed.clear();
        Ok(state)
    }

    /// How it is once a parameter is changed, and all that changes with it: those others, too.
    pub(super) fn then(&self, before: &State, now: &mut Now, param: &str, value: f32, loader: &mut Loader) -> Result<State> {
        let mut state = before.clone();
        let mut changed = BTreeSet::from([param.to_owned()]);
        now.chosen.insert(param.into(), value);
        now.hand.insert(param.into(), value);
        self.exclude(now, param, value, &mut changed);
        for _ in 0..8 {
            let mut next: BTreeSet<String> = BTreeSet::new();
            for (layer, found) in self.layers.iter().zip(&mut state.of) {
                if found.asks.is_disjoint(&changed) {
                    continue;
                }
                let was = found.asks.clone();
                let from = found.state.filter(|_| !matches!(layer, Layer::Unknown));
                *found = self.layer(layer, now, from, loader)?;
                let moves = found.moves.iter().map(|(n, v)| (n.clone(), *v));
                let drives: Vec<(String, f32)> = found.drives.iter().filter_map(|(n, v)| Some((n.clone(), (*v)?))).filter(|d| d.0 != param && !now.fixed.contains_key(&d.0)).collect();
                now.hand.extend(drives.iter().cloned());
                for (name, v) in drives.into_iter().chain(moves).collect::<Vec<_>>() {
                    if name != param && self.params.number(now, &name) != Some(v) {
                        now.chosen.insert(name.clone(), v);
                        next.insert(name);
                    }
                }
                // (What it asked on the way here may matter on the way back.)
                found.asks.extend(was);
            }
            if next.is_empty() {
                break;
            }
            changed = next;
        }
        Ok(state)
    }

    /// Of VRCFury's toggles that exclude each other, one alone is on.
    fn exclude(&self, now: &mut Now, param: &str, value: f32, changed: &mut BTreeSet<String>) {
        let all: Vec<&Toggle> = self.layers.iter().filter_map(|l| if let Layer::Toggle(t) = l { Some(t) } else { None }).collect();
        let Some(this) = all.iter().find(|t| t.param == param) else { return };
        for other in all.iter().filter(|t| t.param != param && !now.fixed.contains_key(&t.param) && t.tags.iter().any(|tag| this.tags.contains(tag))) {
            let to = if value != 0. {
                0.
            } else if other.otherwise && all.iter().filter(|t| t.param != other.param && t.tags.iter().any(|tag| other.tags.contains(tag))).all(|t| self.params.number(now, &t.param) == Some(0.)) {
                1.
            } else {
                continue;
            };
            now.hand.insert(other.param.clone(), to);
            if self.params.number(now, &other.param) != Some(to) {
                now.chosen.insert(other.param.clone(), to);
                changed.insert(other.param.clone());
            }
        }
    }

    /// What one layer sets to another value than it has: what hangs from it is not known.
    fn moved<'s>(&self, state: &'s State, now: &Now) -> HashSet<&'s String> {
        let drives = state.of.iter().flat_map(|f| &f.drives).filter(|d| !now.hand.contains_key(&d.0));
        drives.filter(|d| d.1.is_none_or(|v| self.params.number(now, &d.0) != Some(v))).map(|d| &d.0).collect()
    }

    /// Each thing and what it is, where that is not as it was saved; and how many layers are not known. `saved`: how it was saved, where
    /// a part of it still counts.
    pub(super) fn things(&self, state: &State, now: &Now, saved: &dyn Fn(&Thing) -> Option<f32>) -> (HashMap<Thing, Val>, usize) {
        let moved = self.moved(state, now);
        let (mut all, mut skipped) = (HashMap::new(), 0);
        for found in &state.of {
            let sure = !found.asks.iter().any(|a| moved.contains(a));
            skipped += usize::from(!sure || !found.whole);
            if !sure {
                continue;
            }
            for (thing, part) in &found.things {
                let value = match &part.material {
                    Some(m) => Val::Material(m.clone()),
                    None if matches!(thing.what, What::Slot(_)) => continue,
                    None => {
                        let rest = (1. - part.share).max(0.);
                        match all.get(thing).filter(|_| rest > 1e-3) {
                            Some(Val::Number(v)) => Val::Number(part.sum + v * rest),
                            Some(Val::Mixed(v, own)) => Val::Mixed(part.sum + v * rest, own * rest),
                            _ if rest <= 1e-3 => Val::Number(part.sum),
                            _ => saved(thing).map_or(Val::Mixed(part.sum, rest), |v| Val::Number(part.sum + v * rest)),
                        }
                    }
                };
                all.insert(thing.clone(), value);
            }
        }
        (all, skipped)
    }

    /// Whether all layers that hang from it are known.
    pub(super) fn sure(&self, state: &State, now: &Now, param: &str) -> bool {
        let moved = self.moved(state, now);
        state.of.iter().filter(|f| f.asks.contains(param)).all(|f| f.whole && !f.asks.iter().any(|a| moved.contains(a)))
    }

    /// Why not, in a few words that are ours.
    pub(super) fn why<'s>(&self, state: &'s State, param: &'s str) -> impl Iterator<Item = &'static str> + 's {
        state.of.iter().filter(move |f| f.asks.contains(param)).flat_map(|f| f.why.iter().copied())
    }

    pub(super) fn asked(&self) -> Vec<Asked> {
        self.params.asked.take()
    }

    pub(super) fn value(&self, now: &Now, param: &str) -> Option<f32> {
        self.params.number(now, param)
    }

    /// The avatar as it is once Modular Avatar's own rules were followed: what they set comes last.
    pub(super) fn ruled(&self, now: &Now, things: &mut HashMap<Thing, Val>, active: &dyn Fn(usize) -> bool) {
        if self.rules.is_empty() {
            return;
        }
        let before = things.clone();
        // (One of them can put an object there that another one is on.)
        for _ in 0..8 {
            let mut all = before.clone();
            for r in &self.rules {
                let there = |at: usize| match things.get(&Thing { at, what: What::There }) {
                    Some(Val::Number(v)) => *v > 0.5,
                    _ => active(at),
                };
                let chosen = r.when.as_ref().is_none_or(|(p, v)| self.params.number(now, p).is_some_and(|x| (x - v).abs() < 0.005));
                if (chosen && r.on.iter().all(|&o| there(o))) != r.not {
                    all.extend(r.does.iter().cloned());
                }
            }
            if all == *things {
                break;
            }
            *things = all;
        }
    }
}

impl Own {
    fn named(&self, name: &str) -> Name {
        if self.mark.is_some() && self.id(name) != name { Name::Fury(name.into()) } else { Name::Whole(name.into()) }
    }
}

// --- What is written down in components.

impl Logic<'_> {
    /// VRCFury's toggles.
    fn toggles(&mut self, pieces: &[Piece], c: &Character, rig: &Rig, graph: &Graph, loader: &mut Loader) -> Result<()> {
        let mut same: HashMap<String, usize> = HashMap::new();
        let mut made = vec![];
        for p in pieces {
            if p.class == "FullController" {
                // (An older way to switch what it is on.)
                let name = p.data.get("toggleParam").str_or("");
                if !name.trim().is_empty() {
                    let at = rig.objects.get(&id(p.data.get("rootObjOverride"))).copied().unwrap_or(p.at);
                    let (own, acts) = (own_of(p), vec![Act::Set(Thing { at, what: What::There }, Val::Number(1.))]);
                    self.params.add(&own.id(name), 0., Some(own.named(name)));
                    made.push(Toggle { param: own.id(name), acts, ..Toggle::default() });
                }
            }
            if p.class != "Toggle" {
                continue;
            }
            let d = p.data;
            let (name, global) = (d.get("name").str_or(""), d.get("globalParam").str_or(""));
            let slider = on(d, "slider");
            let default = if slider { d.get("defaultSliderValue").f32_or(0.) } else { f32::from(u8::from(on(d, "defaultOn"))) };
            let is_global = on(d, "useGlobalParam") && !global.trim().is_empty();
            let param = if is_global {
                global.to_owned()
            } else {
                // (Two of one name are two parameters, and which is which the game does not say.)
                let k = same.entry(name.into()).and_modify(|k| *k += 1).or_insert(0);
                format!("{name}~~{k}")
            };
            self.params.add(&param, default, Some(if is_global { Name::Whole(global.into()) } else { Name::Fury(name.into()) }));
            let list = |k: &str, of: &str| if on(d, k) { d.get(of).str_or("").split(',').map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect() } else { vec![] };
            let mut t = Toggle {
                param: param.clone(),
                slider,
                rests: d.get("sliderInactiveAtZero").as_bool() == Some(true),
                tags: list("enableExclusiveTag", "exclusiveTag"),
                otherwise: on(d, "exclusiveOffState"),
                drives: list("enableDriveGlobalParam", "driveGlobalParam"),
                part: on(d, "securityEnabled"),
                ..Toggle::default()
            };
            for p in &t.drives {
                self.params.add(p, 0., Some(Name::Whole(p.clone())));
            }
            // (Who wears it sees the other one.)
            let state = d.get(if on(d, "separateLocal") { "localState" } else { "state" });
            self.acts(state, p, c, rig, graph, loader, &mut t, 0)?;
            made.push(t);
            if on(d, "addMenuItem") || d.get("addMenuItem").is_null() {
                let path: Vec<String> = name.split('/').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
                if !path.is_empty() {
                    let kind = if slider { Kind::Slider } else if on(d, "holdButton") { Kind::Button } else { Kind::Switch };
                    self.menu.push(Item { path, kind, param, value: 1. });
                }
            }
        }
        self.layers.extend(made.into_iter().map(Layer::Toggle));
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn acts(&mut self, state: &Value, p: &Piece, c: &Character, rig: &Rig, graph: &Graph, loader: &mut Loader, t: &mut Toggle, depth: usize) -> Result<()> {
        let object = |v: &Value| rig.objects.get(&id(v)).copied();
        // A renderer is named by its own number.
        let renderer = |v: &Value| if let Some(Obj::Renderer(r)) = graph.objects.get(&id(v)) { rig.objects.get(&r.game_object).copied() } else { None };
        let renderers = || graph.objects.values().filter_map(|o| if let Obj::Renderer(r) = o { Some((*rig.objects.get(&r.game_object)?, r.skinned)) } else { None });
        for action in state.get("actions").items() {
            let Some(rid) = action.get("rid").as_i64() else { continue };
            let Some((_, class, a)) = fields::referenced(p.whole).find(|x| x.0 == rid) else { continue };
            // (For another kind of computer, or only for those who look at it.)
            if on(a, "remoteOnly") || on(a, "androidActive") && !on(a, "desktopActive") {
                continue;
            }
            match class {
                "ObjectToggleAction" => {
                    let Some(at) = object(a.get("obj")).filter(|o| *o != 0) else { continue };
                    let Some(Obj::GameObject(node)) = graph.objects.get(&id(a.get("obj"))) else { continue };
                    let on = match a.get("mode").as_i64() {
                        Some(1) => false,
                        Some(2) => !node.active,
                        _ => true,
                    };
                    t.acts.push(Act::Set(Thing { at, what: What::There }, Val::Number(f32::from(u8::from(on)))));
                }
                "BlendShapeAction" => {
                    let shape = What::Shape(a.get("blendShape").str_or("").into());
                    let value = Val::Number(a.get("blendShapeValue").f32_or(100.));
                    let all: Vec<usize> = if a.get("allRenderers").as_bool() == Some(false) { renderer(a.get("renderer")).into_iter().collect() } else { renderers().filter(|r| r.1).map(|r| r.0).collect() };
                    t.acts.extend(all.into_iter().map(|at| Act::Set(Thing { at, what: shape.clone() }, value.clone())));
                }
                "MaterialAction" => {
                    let at = renderer(a.get("renderer")).or_else(|| object(a.get("obj")));
                    let (Some(at), Some((guid, file_id))) = (at, guid_of(a.get("mat"))) else { continue };
                    let slot = a.get("materialIndex").as_i64().unwrap_or(0).max(0) as usize;
                    t.acts.push(Act::Set(Thing { at, what: What::Slot(slot) }, Val::Material(Some(yaml::Ref { file_id, guid: Some(guid) }))));
                }
                "MaterialPropertyAction" => {
                    let name = a.get("propertyName").str_or("");
                    let all: Vec<usize> = if on(a, "affectAllMeshes") { renderers().map(|r| r.0).collect() } else { object(a.get("renderer2")).or_else(|| renderer(a.get("renderer"))).into_iter().collect() };
                    let (color, vector) = (a.get("valueColor"), a.get("valueVector"));
                    let values: Vec<(String, f32)> = match a.get("propertyType").as_i64() {
                        Some(1) => ["r", "g", "b", "a"].iter().map(|k| (format!("{name}.{k}"), color.get(k).f32_or(0.))).collect(),
                        Some(2 | 3) => ["x", "y", "z", "w"].iter().map(|k| (format!("{name}.{k}"), vector.get(k).f32_or(0.))).collect(),
                        // (An older one did not say, and was a number; by itself it asks the shader.)
                        _ => vec![(name.into(), a.get("value").f32_or(0.))],
                    };
                    for at in all {
                        t.acts.extend(values.iter().map(|(k, v)| Act::Set(Thing { at, what: What::Number(k.clone()) }, Val::Number(*v))));
                    }
                }
                "ScaleAction" => {
                    let Some(at) = object(a.get("obj")) else { continue };
                    let by = a.get("scale").f32_or(1.);
                    let scale = c.skeleton.rest_scale[at] * by;
                    t.acts.extend((0..3).map(|k| Act::Set(Thing { at, what: What::Size(k) }, Val::Number(scale[k as usize]))));
                }
                "AnimationClipAction" => {
                    let Some((guid, file_id)) = guid_of(a.get("clip")) else {
                        t.part |= !a.get("motion").is_null();
                        continue;
                    };
                    let reference = Value::Map(vec![("fileID".into(), Value::Str(file_id.to_string())), ("guid".into(), Value::Str(guid))]);
                    match self.clip(0, &reference, loader)? {
                        Some(clip) => t.acts.push(Act::Play(clip, Base { roots: upward(c, p.at), rewrites: vec![] })),
                        None => t.part = true,
                    }
                }
                "PoiyomiUVTileAction" => {
                    let Some(at) = renderer(a.get("renderer")) else { continue };
                    let row = if on(a, "dissolve") { "_UVTileDissolveAlpha_Row" } else { "_UDIMDiscardRow" };
                    let more = a.get("renamedMaterial").str_or("");
                    let name = format!("{row}{}_{}{}{more}", a.get("row").str_or("0"), a.get("column").str_or("0"), if more.is_empty() { "" } else { "_" });
                    t.acts.push(Act::Set(Thing { at, what: What::Number(name) }, Val::Number(0.)));
                }
                // (It goes to and fro between the two: as it is at first.)
                "SmoothLoopAction" if depth == 0 => {
                    self.acts(a.get("state1"), p, c, rig, graph, loader, t, 1)?;
                    t.part = true;
                }
                "FxFloatAction" => {
                    t.drives.push(a.get("name").str_or("").into());
                    t.part |= a.get("value").f32_or(1.) != 1.;
                }
                // What the body does, a mouth or an eye: nothing that comes and goes.
                "BlockBlinkingAction" | "BlockVisemesAction" | "DisableGesturesAction" | "ResetPhysboneAction" | "SpsOnAction" | "ChangeSpsChannelsAction" | "ChangeSpsTagAction" => {}
                _ => t.part = true,
            }
        }
        Ok(())
    }

    /// Modular Avatar's components that change something while they are there, and its menu items.
    fn modular(&mut self, c: &Character, rig: &Rig, graph: &Graph, loader: &mut Loader) -> Result<()> {
        loader.limits.check("reading the avatar's logic")?;
        let all = others(graph, rig);
        let items: HashMap<usize, &Value> = all.iter().filter(|x| !x.2.get("isDefault").is_null() && !x.2.get("MenuSource").is_null()).map(|x| (x.0, x.2)).collect();
        // What each is called, and which value is its own: where several have one parameter, they count up.
        let mut params: BTreeMap<usize, (String, f32)> = BTreeMap::new();
        let mut counts: HashMap<String, f32> = HashMap::new();
        let mut order: Vec<_> = items.keys().copied().collect();
        order.sort_unstable();
        let word = |item: &Value| item.at(&["Control", "parameter", "name"]).as_str().filter(|n| !n.trim().is_empty()).map(str::to_owned);
        for &o in &order {
            let item = items[&o];
            let kind = item.at(&["Control", "type"]).as_i64();
            let name = match word(item) {
                Some(name) => name,
                None if matches!(kind, Some(101 | 102)) => format!("__MA/AutoParam/{}", c.skeleton.names[o]),
                None => continue,
            };
            let more = counts.entry(name.clone()).and_modify(|n| *n += 1.).or_insert(1.);
            let value = if on(item, "automaticValue") { *more } else { item.at(&["Control", "value"]).f32_or(1.) };
            let default = if on(item, "isDefault") { value } else { 0. };
            if default != 0. {
                self.params.all.entry(name.clone()).and_modify(|p| p.default = default);
            }
            self.params.add(&name, default, Some(Name::Whole(name.clone())));
            params.insert(o, (name.clone(), value));
            let kind = match kind {
                Some(101) => Kind::Button,
                Some(102) => Kind::Switch,
                _ => continue,
            };
            let called = |o: usize| items[&o].get("label").as_str().filter(|l| !l.is_empty()).map_or_else(|| c.skeleton.names[o].clone(), str::to_owned);
            let mut path: Vec<String> = upward(c, o).into_iter().skip(1).filter(|o| items.contains_key(o)).map(called).collect();
            path.reverse();
            path.push(called(o));
            self.menu.push(Item { path, kind, param: name, value });
        }
        let number = |v: f32| Val::Number(v);
        for (at, _, v) in &all {
            let mut does = vec![];
            for t in v.get("m_objects").items() {
                let Some(to) = refers(t.get("Object"), c, rig) else { continue };
                if !t.get("Active").is_null() {
                    does.push((Thing { at: to, what: What::There }, number(t.get("Active").f32_or(0.))));
                } else if !t.get("MaterialIndex").is_null() {
                    let slot = t.get("MaterialIndex").as_i64().unwrap_or(0).max(0) as usize;
                    does.push((Thing { at: to, what: What::Slot(slot) }, Val::Material(t.get("Material").as_ref().filter(|r| !r.is_null()))));
                }
            }
            for s in v.get("m_shapes").items() {
                // (An older one had one renderer for all of them.)
                let Some(to) = refers(s.get("Object"), c, rig).or_else(|| refers(v.get("m_targetRenderer"), c, rig)) else { continue };
                // (A shape that takes a part of the body away: with all of it on, that part is as small as it gets.)
                let value = if s.get("ChangeType").as_i64() == Some(0) { 100. } else { s.get("Value").f32_or(0.) };
                does.push((Thing { at: to, what: What::Shape(s.get("ShapeName").str_or("").into()) }, number(value)));
            }
            if !v.get("m_swaps").items().is_empty() {
                let root = refers(v.get("m_root"), c, rig).unwrap_or(0);
                for r in graph.objects.values() {
                    let Obj::Renderer(r) = r else { continue };
                    let Some(&o) = rig.objects.get(&r.game_object).filter(|o| upward(c, **o).contains(&root)) else { continue };
                    for (slot, m) in r.materials.iter().enumerate() {
                        let to = v.get("m_swaps").items().iter().find(|s| matches!((m, s.get("From").as_ref()), (MatSource::Asset(a), Some(b)) if *a == b));
                        does.extend(to.map(|s| (Thing { at: o, what: What::Slot(slot) }, Val::Material(s.get("To").as_ref().filter(|r| !r.is_null())))));
                    }
                }
            }
            if does.is_empty() {
                continue;
            }
            let up = upward(c, *at);
            let when = up.iter().find_map(|o| params.get(o)).cloned();
            self.rules.push(Rule { on: up.into_iter().filter(|o| *o != 0).collect(), when, not: on(v, "m_inverted"), does });
        }
        Ok(())
    }

    /// The menus of files: the avatar's own, and what is hung into it.
    fn menus(&mut self, pieces: &[Piece], rig: &Rig, graph: &Graph, d: &Value, loader: &mut Loader) -> Result<()> {
        let mut files = HashMap::new();
        let mut found = vec![];
        walk(guid_of(d.get("expressionsMenu")), &[], &Own::default(), 0, &mut files, loader, &mut found)?;
        for p in pieces.iter().filter(|p| p.class == "FullController") {
            for m in p.data.get("menus").items() {
                let path: Vec<String> = m.get("prefix").str_or("").split('/').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
                walk(guid_of(m.get("menu")), &path, &own_of(p), 0, &mut files, loader, &mut found)?;
            }
        }
        for (_, _, v) in others(graph, rig).iter().filter(|x| !x.2.get("menuToAppend").is_null()) {
            walk(guid_of(v.get("menuToAppend")), &[], &Own::default(), 0, &mut files, loader, &mut found)?;
        }
        found.append(&mut self.menu);
        // (One that is in two menus is one.)
        let mut seen = HashSet::new();
        found.retain(|i| seen.insert((i.param.clone(), i.value.to_bits(), i.kind == Kind::Slider)));
        self.menu = found;
        Ok(())
    }

    pub(super) fn len(&self) -> usize {
        self.layers.len()
    }

    /// Whether anything of the avatar hangs from it.
    pub(super) fn asks(&self, state: &State, param: &str) -> bool {
        state.of.iter().any(|f| f.asks.contains(param)) || self.rules.iter().any(|r| r.when.as_ref().is_some_and(|w| w.0 == param))
    }

    /// A parameter the game sets by itself: nobody's to choose.
    pub(super) fn is_the_game_s(param: &str) -> bool {
        GAMES.contains(&param) || UNKNOWN.contains(&param)
    }
}

/// A menu and those it opens.
fn walk(of: Option<(String, i64)>, path: &[String], own: &Own, depth: usize, files: &mut HashMap<String, String>, loader: &mut Loader, found: &mut Vec<Item>) -> Result<()> {
    let Some((guid, file_id)) = of.filter(|_| depth < 12 && found.len() < 4096) else { return Ok(()) };
    if !files.contains_key(&guid) {
        let text = asset(loader, &guid);
        loader.limits.check("reading the avatar's menu")?;
        files.insert(guid.clone(), text.unwrap_or_default());
    }
    let Some(menu) = yaml::documents(&files[&guid]).into_iter().find(|doc| doc.id == file_id).map(|doc| doc.parse()) else { return Ok(()) };
    for control in menu.get("controls").items() {
        let mut path = path.to_vec();
        path.push(plain(control.get("name").str_or("")));
        let param = |v: &Value| v.get("name").as_str().filter(|n| !n.is_empty()).map(|n| own.id(n));
        let value = control.get("value").f32_or(1.);
        match control.get("type").as_i64() {
            Some(kind @ (101 | 102)) => {
                let kind = if kind == 101 { Kind::Button } else { Kind::Switch };
                found.extend(param(control.get("parameter")).map(|param| Item { path, kind, param, value }));
            }
            Some(103) => {
                let sub = control.get("subMenu").as_ref().filter(|r| !r.is_null()).map(|r| (r.guid.unwrap_or_else(|| guid.clone()), r.file_id));
                // (One that leads back to where it came from opens nothing new.)
                if sub.as_ref() != Some(&(guid.clone(), file_id)) {
                    walk(sub, &path, own, depth + 1, files, loader, found)?;
                }
            }
            Some(201..=203) => {
                for p in control.get("subParameters").items().iter().filter_map(param) {
                    found.push(Item { path: path.clone(), kind: Kind::Slider, param: p, value });
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A name without what only colours or sizes it.
fn plain(name: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for ch in name.chars() {
        match ch {
            '<' => inside = true,
            '>' if inside => inside = false,
            '\n' | '\r' => out.push(' '),
            _ if !inside => out.push(ch),
            _ => {}
        }
    }
    out.trim().to_owned()
}
