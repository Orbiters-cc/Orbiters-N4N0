//! What the avatar's FX layers and VRCFury's toggles switch on and off, with the parameters as they are in the game ([`game`]) or else
//! as they begin. Only what is certain: a layer that could rest in two places, that blends two things, or that hangs from a value
//! something else changes stays as it was saved.
use super::game::{test, Asked, Name, Values};
use super::*;
use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;

fn asset(loader: &mut Loader, reference: &Value) -> Result<String> {
    loader.limits.check("reading expression defaults")?;
    let guid = reference.get("guid").as_str().context("missing FX asset")?;
    let path = loader.assets.path(guid).context("missing FX asset")?;
    ensure!(path.metadata()?.len() <= loader.limits.max_yaml_bytes, "FX asset is too large");
    loader.files.push(path.clone());
    Ok(std::fs::read_to_string(path)?)
}

/// The documents of one asset, each parsed when it is wanted.
struct Docs<'a>(HashMap<i64, (yaml::Doc<'a>, OnceCell<Value>)>);

impl<'a> Docs<'a> {
    fn new(text: &'a str) -> Self {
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

/// The parameters of the avatar, and what of them was asked for so far.
struct Params<'a> {
    defaults: HashMap<String, f32>,
    game: &'a Values,
    asked: RefCell<Vec<Asked>>,
}

/// With the values of the game, or as the avatar is before anything was chosen.
#[derive(Clone, Copy, PartialEq)]
enum With {
    Game,
    Defaults,
}

impl Params<'_> {
    /// None: there is no such parameter, or what is asked of it is not known.
    fn is(&self, with: With, name: &str, mode: i64, than: f32) -> Option<bool> {
        let default = *self.defaults.get(name).filter(|_| !UNKNOWN.contains(&name))?;
        let asked = Asked::ask(self.game, Name::Whole(name.into()), default, mode, than)?;
        let yes = match with {
            With::Game => asked.yes,
            With::Defaults => test(mode, default, than)?,
        };
        let mut all = self.asked.borrow_mut();
        if !all.contains(&asked) {
            all.push(asked);
        }
        Some(yes)
    }
}

/// Where a transition leads.
#[derive(Clone, Copy, PartialEq)]
enum To {
    State(i64),
    Exit,
}

/// A layer's state machine, and what else its states do.
struct Machine<'a> {
    docs: &'a Docs<'a>,
    machine: &'a Value,
    params: &'a Params<'a>,
    /// Parameters a state on the way sets to something else than they are: what depends on them is not known.
    drives: RefCell<HashSet<String>>,
}

impl<'a> Machine<'a> {
    /// Where these transitions lead, when all that would be taken lead to one place. The outer None: that is not known.
    fn choose(&self, transitions: &Value, with: With, entry: bool) -> Option<Option<To>> {
        let mut found = None;
        for r in transitions.items() {
            let t = self.docs.get(id(r))?;
            if t.get("m_Mute").as_bool() == Some(true) {
                continue;
            }
            if t.get("m_Solo").as_bool() == Some(true) || id(t.get("m_DstStateMachine")) != 0 {
                return None;
            }
            let conditions = t.get("m_Conditions").items();
            // (One that waits for nothing is never taken; one that waits for the end of its state always is, in the end.)
            if conditions.is_empty() && !entry && t.get("m_HasExitTime").as_bool() != Some(true) {
                continue;
            }
            let mut yes = true;
            for c in conditions {
                yes &= self.params.is(with, c.get("m_ConditionEvent").as_str()?, c.get("m_ConditionMode").as_i64()?, c.get("m_EventTreshold").f32_or(0.))?;
            }
            if !yes {
                continue;
            }
            let to = if t.get("m_IsExit").as_bool() == Some(true) { To::Exit } else { To::State(id(t.get("m_DstState"))) };
            if found.is_some_and(|f| f != to) {
                return None;
            }
            found = Some(to);
        }
        Some(found)
    }

    fn enter(&self, with: With) -> Option<i64> {
        match self.choose(self.machine.get("m_EntryTransitions"), with, true)? {
            Some(To::State(s)) => Some(s),
            Some(To::Exit) => None,
            None => Some(id(self.machine.get("m_DefaultState"))),
        }
    }

    /// The state it stays in, once it is in this one.
    fn rest(&self, mut at: i64, with: With) -> Option<i64> {
        let mut seen = HashSet::new();
        while seen.insert(at) && seen.len() <= 64 {
            let state = self.docs.of_class(at, 1102)?;
            self.behaviours(state, with)?;
            let any = self.choose(self.machine.get("m_AnyStateTransitions"), with, false)?;
            if let Some(to) = any.filter(|to| *to != To::State(at)) {
                let To::State(s) = to else { return None };
                at = s;
                continue;
            }
            match self.choose(state.get("m_Transitions"), with, false)? {
                None => return Some(at),
                // (It would come back at once, again and again.)
                Some(_) if any.is_some() => return None,
                Some(To::State(s)) if s == at => return Some(at),
                Some(To::State(s)) => at = s,
                Some(To::Exit) => at = self.enter(with)?,
            }
        }
        None
    }

    /// None: one of them does something that is not known here.
    fn behaviours(&self, of: &Value, with: With) -> Option<()> {
        for r in of.get("m_StateMachineBehaviours").items() {
            let b = self.docs.get(id(r))?;
            if let Some((_, drives)) = b.entries().iter().find(|(k, _)| k == "parameters") {
                for p in drives.items() {
                    let (name, set) = (p.get("name").as_str()?, p.get("type").as_i64() == Some(0));
                    if !set || self.params.is(with, name, 6, p.get("value").f32_or(0.)) != Some(true) {
                        self.drives.borrow_mut().insert(name.to_owned());
                    }
                }
            // What follows the body, how it walks, and sounds: nothing one sees come and go.
            } else if !["trackingHead", "disableLocomotion", "enterPoseSpace", "PlaybackOrder"].iter().any(|k| !b.get(k).is_null()) {
                return None;
            }
        }
        Some(())
    }

    /// The state the layer is in, whichever way it came there.
    fn state(&self) -> Option<&'a Value> {
        self.behaviours(self.machine, With::Game)?;
        let at = self.rest(self.enter(With::Game)?, With::Game)?;
        if let Some(before) = self.enter(With::Defaults).and_then(|s| self.rest(s, With::Defaults)) {
            if self.rest(before, With::Game)? != at {
                return None;
            }
        }
        self.docs.get(at)
    }

    /// The clips that are played for good, all of them whole. False: there are others beside them.
    fn clips(&self, motion: &'a Value, depth: usize, out: &mut Vec<&'a Value>) -> bool {
        if id(motion) == 0 {
            return true;
        }
        let Some(tree) = self.docs.of_class(id(motion), 206).filter(|_| motion.get("guid").is_null() && depth < 8) else {
            out.push(motion);
            return !self.docs.0.contains_key(&id(motion)) || self.docs.of_class(id(motion), 74).is_some();
        };
        let children = tree.get("m_Childs").items();
        let is = |name: &Value, mode, than| self.params.is(With::Game, name.as_str().unwrap_or(""), mode, than);
        match tree.get("m_BlendType").as_i64() {
            Some(0) => {
                let (name, at) = (tree.get("m_BlendParameter"), |c: &Value| c.get("m_Threshold").f32_or(0.));
                let last = children.len().saturating_sub(1);
                // (Below the first and above the last one, that one alone is played; between two, both are.)
                let alone = children.iter().enumerate().find(|(i, c)| {
                    is(name, 6, at(c)) == Some(true) || (*i == 0 && is(name, 4, at(c)) == Some(true)) || (*i == last && is(name, 3, at(c)) == Some(true))
                });
                alone.is_some_and(|(_, c)| self.clips(c.get("m_Motion"), depth + 1, out))
            }
            Some(4) if tree.get("m_NormalizedBlendValues").as_bool() != Some(true) => {
                let mut all = true;
                for c in children {
                    let name = c.get("m_DirectBlendParameter");
                    if is(name, 6, 1.) == Some(true) {
                        all &= self.clips(c.get("m_Motion"), depth + 1, out);
                    } else {
                        all &= is(name, 6, 0.) == Some(true);
                    }
                }
                all
            }
            _ => false,
        }
    }
}

/// What one layer switches.
struct Layer {
    asks: HashSet<String>,
    drives: HashSet<String>,
    on: Vec<((String, i64), bool)>,
    /// All of it is known.
    whole: bool,
}

/// What a clip switches once it was played, and the parameters it moves.
fn switches(clip: &Value, layer: &mut Layer, params: &Params, held: bool) {
    let once = !held && clip.at(&["m_AnimationClipSettings", "m_LoopTime"]).as_bool() == Some(false);
    for binding in clip.get("m_FloatCurves").items() {
        let (class, attribute) = (binding.get("classID").as_i64().unwrap_or(0), binding.get("attribute").str_or(""));
        if class == 95 && params.defaults.contains_key(attribute) {
            layer.drives.insert(attribute.to_owned());
        }
        if !matches!((class, attribute), (1, "m_IsActive") | (23 | 137, "m_Enabled")) {
            continue;
        }
        let keys = binding.at(&["curve", "m_Curve"]).items();
        let Some(last) = keys.last().and_then(|v| v.get("value").as_f32()) else { continue };
        if !once && !keys.iter().all(|v| v.get("value").as_f32() == Some(last)) {
            layer.whole = false;
            continue;
        }
        layer.on.push(((binding.get("path").str_or("").to_owned(), class), last > 0.5));
    }
}

/// How the game has the avatar stand, whatever its controller begins with.
const STANDING: [(&str, f32); 3] = [("Grounded", 1.), ("Upright", 1.), ("ScaleFactor", 1.)];

/// What only the game says, and not as its controller begins with it: who looks, with which headset, for which kind of computer.
const UNKNOWN: [&str; 7] = ["IsLocal", "TrackingType", "VRMode", "AvatarVersion", "PreviewMode", "IsOnFriendsList", "IsAnimatorEnabled"];

struct Evaluated {
    toggles: HashMap<(String, i64), bool>,
    skipped: usize,
    asked: Vec<Asked>,
}

fn evaluate(d: &Value, reference: &Value, loader: &mut Loader, game: &Values) -> Result<Evaluated> {
    let text = asset(loader, reference)?;
    let docs = Docs::new(&text);
    let controller = docs.get(id(reference)).context("missing FX controller")?;
    let mut defaults = HashMap::new();
    for p in controller.get("m_AnimatorParameters").items() {
        let key = match p.get("m_Type").as_i64() {
            Some(1) => "m_DefaultFloat",
            Some(3) => "m_DefaultInt",
            Some(4) => "m_DefaultBool",
            _ => continue,
        };
        if let Some(value) = p.get(key).as_f32() {
            defaults.insert(p.get("m_Name").str_or("").to_owned(), value);
        }
    }
    for (name, value) in STANDING {
        defaults.entry(name.into()).and_modify(|v| *v = value);
    }
    let expressions = d.get("expressionParameters");
    if id(expressions) != 0 {
        let data = asset(loader, expressions)?;
        let parameters = yaml::documents(&data).into_iter().find(|doc| doc.id == id(expressions)).context("missing expression parameters")?.parse();
        for p in parameters.get("parameters").items() {
            defaults.insert(p.get("name").str_or("").to_owned(), p.get("defaultValue").f32_or(0.));
        }
    }
    let mut params = Params { defaults, game, asked: RefCell::default() };
    let (mut layers, mut asked, mut skipped) = (vec![], vec![], 0);
    for (i, layer) in controller.get("m_AnimatorLayers").items().iter().enumerate() {
        loader.limits.check("reading FX layers")?;
        if i != 0 && layer.get("m_DefaultWeight").as_f32() == Some(0.) {
            continue;
        }
        let synced = layer.get("m_SyncedLayerIndex").as_i64().is_some_and(|n| n >= 0);
        if i > 1024 || synced || id(layer.get("m_Mask")) != 0 || layer.get("m_BlendingMode").as_i64().unwrap_or(0) != 0 {
            skipped += 1;
            continue;
        }
        let mut found = Layer { asks: HashSet::new(), drives: HashSet::new(), on: vec![], whole: true };
        let state = docs.get(id(layer.get("m_StateMachine"))).and_then(|machine| {
            let m = Machine { docs: &docs, machine, params: &params, drives: RefCell::default() };
            let state = m.state();
            let mut clips = vec![];
            found.whole = state.is_some_and(|s| m.clips(s.get("m_Motion"), 0, &mut clips));
            found.drives = m.drives.into_inner();
            Some((state?, clips))
        });
        if let Some((state, clips)) = state {
            let held = state.get("m_TimeParameterActive").as_bool() == Some(true) || state.get("m_Speed").f32_or(1.) <= 0.;
            for clip in clips {
                if clip.get("guid").is_null() {
                    match docs.of_class(id(clip), 74) {
                        Some(clip) => switches(clip, &mut found, &params, held),
                        None => found.whole = false,
                    }
                    continue;
                }
                let text = asset(loader, clip);
                let clip = text.as_ref().ok().and_then(|t| yaml::documents(t).into_iter().find(|doc| doc.id == id(clip) && doc.class == 74));
                match clip {
                    Some(clip) => switches(&clip.parse(), &mut found, &params, held),
                    None => found.whole = false,
                }
            }
        }
        let here = params.asked.take();
        found.asks.extend(here.iter().filter_map(|a| if let Name::Whole(n) = &a.name { Some(n.clone()) } else { None }));
        asked.extend(here);
        layers.push(found);
    }
    params.defaults.clear();
    let moved: HashSet<String> = layers.iter().flat_map(|l| l.drives.iter().cloned()).collect();
    let mut toggles = HashMap::new();
    for layer in layers {
        // (What it does hangs from a value another layer changes.)
        let sure = layer.asks.is_disjoint(&moved);
        skipped += usize::from(!sure || !layer.whole);
        toggles.extend(layer.on.into_iter().filter(|_| sure));
    }
    Ok(Evaluated { toggles, skipped, asked })
}

// An upload action changes the saved rest state before FX evaluates.
// Follow only action IDs owned by the active feature, not stale serialized
// entries or actions belonging to a different menu state.
fn upload_visibility(graph: &mut Graph, rig: &Rig, game: &Values) -> Vec<Asked> {
    let mut changes = vec![];
    let mut asked = vec![];
    let named = |v: &Value| (!v.get("name").str_or("").is_empty()).then(|| v.get("name").str_or("").to_owned());
    let mut names = HashMap::new();
    for obj in graph.objects.values() {
        let Obj::Behaviour(b) = obj else { continue };
        let Some(v) = b.properties.as_deref() else { continue };
        for r in v.at(&["references", "RefIds"]).items().iter().filter(|r| r.at(&["type", "class"]).as_str() == Some("Toggle")) {
            *names.entry(named(r.get("data"))).or_insert(0) += 1;
        }
    }
    for (&key, obj) in &graph.objects {
        let Obj::Behaviour(b) = obj else { continue };
        if !b.enabled || !rig.objects.contains_key(&b.game_object) {
            continue;
        }
        let Some(v) = b.properties.as_deref() else { continue };
        let Some(root) = v.at(&["content", "rid"]).as_i64() else { continue };
        let refs = v.at(&["references", "RefIds"]).items();
        let entry = |rid| refs.iter().find(|r| r.get("rid").as_i64() == Some(rid) && r.at(&["type", "asm"]).str_or("").contains("VRCFury"));
        let Some(feature) = entry(root) else { continue };
        let data = feature.get("data");
        let (state, on) = match feature.at(&["type", "class"]).str_or("") {
            "ApplyDuringUpload" => (data.get("action"), true),
            "Toggle" if !["slider", "securityEnabled", "separateLocal", "exclusiveOffState"].iter().any(|k| data.get(k).as_bool() == Some(true)) => {
                let on = data.get("defaultOn").as_bool().unwrap_or(false);
                let default = f32::from(u8::from(on));
                // The parameter it has in the game: one named by hand, or its own name where no other toggle has it.
                let global = data.get("globalParam").as_str().filter(|n| data.get("useGlobalParam").as_bool() == Some(true) && !n.trim().is_empty());
                let name = global.map(|n| Name::Whole(n.into())).or_else(|| named(data).filter(|n| names.get(&Some(n.clone())) == Some(&1)).map(Name::Fury));
                let now = name.and_then(|name| {
                    let known = game.has(&name);
                    let on = Asked::ask(game, name.clone(), default, 1, 0.)?;
                    // (Whether the game knows it at all: of several that exclude each other the project alone says nothing.)
                    let both = (on.yes, known);
                    asked.extend([on, Asked { name, default: f32::MIN, mode: 3, than: f32::MIN, yes: known }]);
                    Some(both)
                });
                let excludes = data.get("enableExclusiveTag").as_bool() == Some(true);
                match now {
                    Some((on, true)) => (data.get("state"), on),
                    _ if excludes => continue,
                    _ => (data.get("state"), on),
                }
            }
            _ => continue,
        };
        for action in state.get("actions").items() {
            let Some(item) = action.get("rid").as_i64().and_then(entry) else { continue };
            if item.at(&["type", "class"]).as_str() != Some("ObjectToggleAction") {
                continue;
            }
            let a = item.get("data");
            if ["desktopActive", "androidActive", "localOnly", "remoteOnly"].iter().any(|k| a.get(k).as_bool() == Some(true)) {
                continue;
            }
            let target = id(a.get("obj"));
            if !rig.objects.get(&target).is_some_and(|&o| o != 0) {
                continue;
            }
            let Some(Obj::GameObject(node)) = graph.objects.get(&target) else { continue };
            let active = match a.get("mode").as_i64() {
                Some(0) => true,
                Some(1) => false,
                Some(2) => !node.active,
                _ => continue,
            };
            // (What one has on is stronger than what another has off.)
            changes.push((on, key, target, active == on));
        }
    }
    changes.sort_by_key(|&(on, key, _, _)| (on, key));
    for (_, _, target, active) in changes {
        if let Some(Obj::GameObject(node)) = graph.objects.get_mut(&target) {
            node.active = active;
        }
    }
    asked
}

/// Says what was asked of the game's values.
pub(super) fn apply(c: &mut Character, rig: &Rig, graph: &mut Graph, d: &Value, loader: &mut Loader, game: &Values) -> Result<Vec<Asked>> {
    let mut asked = upload_visibility(graph, rig, game);
    let Some(layer) = d
        .get("baseAnimationLayers")
        .items()
        .iter()
        .find(|layer| layer.get("type").as_i64() == Some(5) && id(layer.get("animatorController")) != 0 && layer.get("isDefault").as_bool() != Some(true))
    else {
        return Ok(asked);
    };
    let Ok(Evaluated { toggles, skipped, asked: more }) = evaluate(d, layer.get("animatorController"), loader, game) else {
        loader.limits.check("reading FX defaults")?;
        c.left_out.push("FX controller unavailable, using saved scene visibility".into());
        return Ok(asked);
    };
    asked.extend(more);
    if skipped > 0 {
        c.left_out.push("Complex FX layers use saved scene visibility".into());
    }
    if toggles.is_empty() {
        return Ok(asked);
    }
    let mut values = HashMap::new();
    for ((path, class), active) in toggles {
        let mut at = Some(0);
        for name in path.split('/').filter(|x| !x.is_empty()) {
            at = at.and_then(|i| {
                let mut candidates = c.skeleton.children(i).filter(|&j| c.skeleton.names[j] == name);
                let found = candidates.next()?;
                candidates.next().is_none().then_some(found)
            });
        }
        if let Some(o) = at {
            values.insert((o, class), active);
        }
    }
    for obj in graph.objects.values_mut() {
        if let Obj::Renderer(r) = obj {
            if let Some(&o) = rig.objects.get(&r.game_object) {
                if let Some(&v) = values.get(&(o, if r.skinned { 137 } else { 23 })) {
                    r.enabled = v;
                }
            }
        }
    }
    for (go, &o) in &rig.objects {
        if let (Some(Obj::GameObject(node)), Some(&active)) = (graph.objects.get_mut(go), values.get(&(o, 1))) {
            node.active = active;
        }
    }
    Ok(asked)
}
