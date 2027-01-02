//! What the avatar's logic ([`super::logic`]) makes of it, put where the rest of the reader finds it: what is on and off, how much of a
//! shape, which material and which of its numbers, and where a thing is. The avatar's own files say how it was saved; this is how it is.
use super::game::Asked;
use super::logic::{Logic, Now, State, Texts, Thing, Val, What};
use super::*;
use prefab::MatSource;
use std::collections::{BTreeMap, HashSet};

/// How the avatar was saved, of what one thing of it is where only a part of it is said anew. None: that is not known here.
fn saved<'a>(c: &'a Character, rig: &Rig, graph: &'a Graph) -> impl Fn(&Thing) -> Option<f32> + 'a {
    let (mut there, mut drawn) = (HashMap::new(), HashMap::new());
    for (go, &o) in &rig.objects {
        if let Some(Obj::GameObject(node)) = graph.objects.get(go) {
            there.insert(o, node.active);
        }
    }
    for obj in graph.objects.values() {
        if let Obj::Renderer(r) = obj {
            drawn.extend(rig.objects.get(&r.game_object).map(|&o| ((o, r.skinned), r.enabled)));
        }
    }
    let number = |on: bool| f32::from(u8::from(on));
    move |t: &Thing| {
        let s = &c.skeleton;
        match &t.what {
            What::There => there.get(&t.at).copied().map(number),
            What::Drawn(skinned) => drawn.get(&(t.at, *skinned)).copied().map(number),
            What::Place(k) => s.rest_pos.get(t.at).map(|p| p[usize::from(*k)]),
            What::Size(k) => s.rest_scale.get(t.at).map(|p| p[usize::from(*k)]),
            What::Turn(k) => s.rest_rot.get(t.at).map(|q| q.to_array()[usize::from(*k)]),
            _ => None,
        }
    }
}

/// Puts these into the files' objects.
pub(super) fn put(things: &HashMap<Thing, Val>, rig: &Rig, graph: &mut Graph, loader: &mut Loader) {
    let on = |at: usize, what: What| match things.get(&Thing { at, what }) {
        Some(Val::Number(v)) => Some(*v > 0.5),
        _ => None,
    };
    let (mut shapes, mut numbers, mut slots, mut moved) = (HashMap::new(), HashMap::new(), HashMap::new(), HashSet::new());
    for (t, v) in things {
        let part = match v {
            Val::Number(v) => Some((*v, 0.)),
            Val::Mixed(v, rest) => Some((*v, *rest)),
            Val::Material(_) => None,
        };
        match (&t.what, part, v) {
            (What::Shape(name), Some(part), _) => drop(shapes.entry(t.at).or_insert_with(BTreeMap::new).insert(name.clone(), part)),
            (What::Number(name), Some(part), _) => drop(numbers.entry(t.at).or_insert_with(BTreeMap::new).insert(name.clone(), part)),
            (What::Slot(slot), _, Val::Material(m)) => drop(slots.insert((t.at, *slot), m.clone())),
            (What::Place(_) | What::Turn(_) | What::Size(_), Some((_, 0.)), _) => drop(moved.insert(t.at)),
            _ => {}
        }
    }
    let mut known = HashMap::new();
    for obj in graph.objects.values_mut() {
        match obj {
            Obj::Renderer(r) => {
                let Some(&o) = rig.objects.get(&r.game_object) else { continue };
                if let Some(v) = on(o, What::Drawn(r.skinned)) {
                    r.enabled = v;
                }
                r.shapes = shapes.get(&o).cloned().unwrap_or_default();
                for (i, m) in r.materials.iter_mut().enumerate() {
                    if let Some(Some(other)) = slots.get(&(o, i)) {
                        *m = MatSource::Asset(other.clone());
                    }
                    let Some(numbers) = numbers.get(&o).filter(|_| !matches!(m, MatSource::None)) else { continue };
                    let key = format!("{m:?}");
                    let has = known.entry(key).or_insert_with(|| build::numbers_of(loader, m));
                    // (Most of them only say again what the material has.)
                    let other: Vec<(String, f32)> = numbers.iter().filter_map(|(k, (v, rest))| has.as_ref()?.number_at(k).map(|own| (k, own, v + own * rest))).filter(|(_, own, v)| (own - v).abs() > 1e-4).map(|(k, _, v)| (k.clone(), v)).collect();
                    if !other.is_empty() {
                        *m = MatSource::Tuned(Box::new(m.clone()), other);
                    }
                }
            }
            Obj::Behaviour(b) => {
                let Some(&o) = rig.objects.get(&b.game_object) else { continue };
                if let Some(v) = on(o, What::Swings).filter(|_| b.properties.as_deref().is_some_and(|v| !v.get("integrationType").is_null())) {
                    b.enabled = v;
                }
            }
            _ => {}
        }
    }
    for (go, &o) in &rig.objects {
        if let (Some(Obj::GameObject(node)), Some(active)) = (graph.objects.get_mut(go), on(o, What::There)) {
            node.active = active;
        }
    }
    for (t, &o) in rig.transforms.iter().filter(|(_, o)| **o != 0 && moved.contains(o)) {
        let Some(Obj::Transform(t)) = graph.objects.get_mut(t) else { continue };
        let set = |to: &mut [f32], what: fn(u8) -> What| {
            for (k, to) in to.iter_mut().enumerate() {
                if let Some(Val::Number(v)) = things.get(&Thing { at: o, what: what(k as u8) }) {
                    *to = *v;
                }
            }
        };
        set(&mut t.position, What::Place);
        set(&mut t.scale, What::Size);
        set(&mut t.rotation, What::Turn);
    }
}

/// What the upload makes of the avatar before its logic runs: what is only there while a toggle is on begins off, and what VRCFury was told
/// to apply for good is applied.
fn uploaded(rig: &Rig, graph: &mut Graph) {
    let mut changes = vec![];
    for (&key, obj) in &graph.objects {
        let Obj::Behaviour(b) = obj else { continue };
        let Some(v) = b.properties.as_deref().filter(|v| b.enabled && !v.get("references").is_null() && rig.objects.contains_key(&b.game_object)) else { continue };
        let roots: Vec<i64> = v.at(&["content", "rid"]).as_i64().into_iter().chain(v.at(&["config", "features"]).items().iter().filter_map(|f| f.get("rid").as_i64())).collect();
        for (_, class, data) in fields::referenced(v).filter(|x| roots.contains(&x.0)) {
            let (state, good) = match class {
                "ApplyDuringUpload" => (data.get("action"), true),
                "Toggle" => (data.get("state"), false),
                _ => continue,
            };
            for action in state.get("actions").items() {
                let Some((_, class, a)) = action.get("rid").as_i64().and_then(|rid| fields::referenced(v).find(|x| x.0 == rid)) else { continue };
                if class != "ObjectToggleAction" || ["desktopActive", "androidActive", "localOnly", "remoteOnly"].iter().any(|k| a.get(k).as_bool() == Some(true)) {
                    continue;
                }
                let target = id(a.get("obj"));
                let Some(Obj::GameObject(node)) = graph.objects.get(&target).filter(|_| rig.objects.get(&target).is_some_and(|&o| o != 0)) else { continue };
                let on = match a.get("mode").as_i64() {
                    Some(0) => true,
                    Some(1) => false,
                    Some(2) => !node.active,
                    _ => continue,
                };
                changes.push((good, key, target, on == good));
            }
        }
    }
    changes.sort_by_key(|&(good, key, _, _)| (good, key));
    for (_, _, target, active) in changes {
        if let Some(Obj::GameObject(node)) = graph.objects.get_mut(&target) {
            node.active = active;
        }
    }
}

/// Says what was asked of the game's values, and which objects are there only as the menu was set by hand.
pub(super) fn apply(c: &mut Character, rig: &Rig, graph: &mut Graph, d: &Value, loader: &mut Loader, wearing: &Wearing) -> Result<(Vec<Asked>, HashSet<usize>)> {
    uploaded(rig, graph);
    let game = wearing.values();
    let (mut notes, mut told) = (vec![], HashSet::new());
    let (things, asked) = {
        let (texts, missing) = Texts::read(c, rig, graph, d, loader)?;
        let logic = Logic::new(&texts, c, rig, graph, d, loader)?;
        let mut now = Now::new(&game);
        let mut state = logic.now(&mut now, loader)?;
        let saved = saved(c, rig, graph);
        let there = |o: usize| saved(&Thing { at: o, what: What::There }).unwrap_or(0.) > 0.5;
        let things = |state: &State, now: &Now| {
            let (mut things, skipped) = logic.things(state, now, &saved);
            logic.ruled(now, &mut things, &there);
            (things, skipped)
        };
        let (mut is, mut skipped) = things(&state, &now);
        if !wearing.set.is_empty() {
            let own = is;
            state = logic.set(state, &mut now, &wearing.set, loader)?;
            (is, skipped) = things(&state, &now);
            let on = |all: &HashMap<Thing, Val>, t: &Thing| match all.get(t) {
                Some(Val::Number(v)) => *v > 0.5,
                _ => saved(t).unwrap_or(0.) > 0.5,
            };
            told.extend(is.keys().filter(|t| matches!(t.what, What::There | What::Drawn(_)) && on(&is, t) && !on(&own, t)).map(|t| t.at));
        }
        if missing > 0 {
            notes.push("FX controller unavailable, using saved scene visibility".to_owned());
        }
        if skipped > 0 {
            notes.push("Complex FX layers use saved scene visibility".to_owned());
        }
        (is, logic.asked())
    };
    c.left_out.extend(notes);
    put(&things, rig, graph, loader);
    Ok((asked, told))
}

/// What of an avatar's menu can be followed, and what each of its controls does in the end.
pub(super) fn menu(c: &Character, rig: &Rig, graph: &mut Graph, d: &Value, loader: &mut Loader, wearing: &Wearing) -> Result<super::menu::Menu> {
    uploaded(rig, graph);
    let game = wearing.values();
    let (texts, missing) = Texts::read(c, rig, graph, d, loader)?;
    let logic = Logic::new(&texts, c, rig, graph, d, loader)?;
    let saved = saved(c, rig, graph);
    // What has a mesh, and what it hangs from.
    let mut meshes = vec![false; c.skeleton.len()];
    for obj in graph.objects.values() {
        let Obj::Renderer(r) = obj else { continue };
        let mut at = rig.objects.get(&r.game_object).copied();
        while let Some(o) = at.filter(|o| !std::mem::replace(&mut meshes[*o], true)) {
            at = c.skeleton.parent(o);
        }
    }
    // A shape its mesh has not (left over from another body) shows nothing, and what a face moves is moved here as its animations say.
    let skins: Vec<(usize, prefab::MeshSource)> = graph.objects.values().filter_map(|o| if let Obj::Renderer(r) = o { r.skinned.then_some((*rig.objects.get(&r.game_object)?, r.mesh.clone())) } else { None }).collect();
    let mut shapes: HashMap<usize, HashSet<String>> = HashMap::new();
    for (at, mesh) in &skins {
        loader.limits.check("reading the names of the shapes")?;
        shapes.entry(*at).or_default().extend(super::linked::shape_names(mesh, loader));
    }
    let moves = |at: usize, name: &str| shapes.get(&at).is_some_and(|all| all.contains(name)) && super::expressions::binding(name) == super::expressions::Binding::Other && !orbiters_character::tracked::known(name);
    let seen = |t: &Thing| match &t.what {
        What::Swings => true,
        What::Else => false,
        What::Shape(name) => meshes[t.at] && moves(t.at, name),
        _ => meshes[t.at],
    };
    let objects: HashMap<i64, (usize, bool)> = graph.objects.iter().filter_map(|(k, o)| if let Obj::Renderer(r) = o { Some((*k, (*rig.objects.get(&r.game_object)?, r.skinned))) } else { None }).collect();
    let all = listed::list(c, rig, graph, loader, &HashSet::new()).into_iter().filter_map(|l| objects.get(&l.renderer).map(|o| (o.0, o.1, l.part.key))).collect();
    let worn = super::menu::Worn { parents: &|o| c.skeleton.parent(o), all };
    let of = graph.objects.values().filter_map(|o| if let Obj::Renderer(r) = o { Some((*rig.objects.get(&r.game_object)?, r.materials.clone())) } else { None });
    super::menu::made(&logic, &game, wearing, &seen, &saved, missing, &worn, &mut super::menu::Painted::new(of.collect()), loader)
}
