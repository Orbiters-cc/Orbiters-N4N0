//! The parts of the avatar by name, those that are on and those that are off: what is off is not read, only named, until the person
//! wants to see it.
use super::*;
use orbiters_character::parts::{is_named_ours, key, Is, Part};
use prefab::{MatSource, MeshSource};
use std::collections::{BTreeSet, HashSet};

pub(super) struct Listed {
    pub renderer: i64,
    pub part: Part,
}

const BUILT_IN: &str = "0000000000000000e000000000000000";

/// What a tool put on an avatar calls itself, or what holds it: a camera, a pen, what shows where a thing goes. Nobody wears those.
const TOOLS: [&str; 7] = ["vrclens", "vrlabs", "marker", "gogoloco", "gogo loco", "placement reference", "ft_debug"];

/// Everything of the avatar that has a mesh, in the order of its hierarchy. `rig`: of all of it, tools too. `told`: the
/// objects that are there as the avatar's menu was set so.
pub(super) fn list(c: &Character, rig: &Rig, graph: &Graph, loader: &Loader, told: &HashSet<usize>) -> Vec<Listed> {
    let mut active = vec![true; c.skeleton.len()];
    let mut by_menu = vec![false; c.skeleton.len()];
    let mut objects: Vec<_> = rig.objects.iter().map(|(&go, &o)| (o, go)).collect();
    objects.sort_unstable();
    for (o, go) in objects.into_iter().filter(|x| x.0 > 0) {
        let on = matches!(graph.objects.get(&go), Some(Obj::GameObject(node)) if node.active);
        active[o] = on && c.skeleton.parent(o).is_none_or(|p| active[p]);
        by_menu[o] = told.contains(&o) || c.skeleton.parent(o).is_some_and(|p| by_menu[p]);
    }
    let (mut lower, mut filters, mut renderers) = (HashSet::new(), HashMap::new(), vec![]);
    for (&k, obj) in &graph.objects {
        match obj {
            Obj::Lod(l) => lower.extend(l.lower.iter().copied()),
            Obj::Filter(f) => drop(filters.insert(f.game_object, &f.mesh)),
            Obj::Renderer(r) => renderers.extend(rig.objects.get(&r.game_object).map(|&o| (o, k, r))),
            _ => {}
        }
    }
    renderers.sort_unstable_by_key(|&(o, k, _)| (o, k));
    let ours = c.n4n0_bones();
    let painted_ours = |r: &prefab::Renderer| {
        let named = |m: &MatSource| matches!(m, MatSource::Asset(m) if m.guid.as_deref().and_then(|g| loader.assets.path(g)).and_then(|p| Some(is_named_ours(&p.file_stem()?.to_string_lossy()))) == Some(true));
        !r.materials.is_empty() && r.materials.iter().all(named)
    };
    let of_a_tool = |o: usize| {
        std::iter::successors(Some(o), |&i| c.skeleton.parent(i)).take_while(|&i| i > 0).any(|i| {
            let name = c.skeleton.names[i].to_lowercase();
            TOOLS.iter().any(|t| name.contains(t))
        })
    };
    let mut same = HashMap::new();
    let mut listed = vec![];
    for (o, k, r) in renderers {
        let mesh = if r.skinned { Some(&r.mesh) } else { filters.get(&r.game_object).copied() };
        let Some(mesh) = mesh.filter(|m| !matches!(m, MeshSource::None) && !lower.contains(&k)) else { continue };
        let name = c.skeleton.names[o].clone();
        let n = same.entry(name.clone()).or_insert(0);
        let key = key(&name, *n);
        *n += 1;
        let worn = r.enabled && active[o];
        // (Of what is off, only what could be put on: no stand-in shapes, no tools, nothing N4N0 has in the game, nothing that is not
        // there.)
        let there = || match mesh {
            MeshSource::Model { guid, .. } => loader.assets.path(guid).is_some(),
            MeshSource::Asset(r) => r.guid.as_deref().is_none_or(|g| g != BUILT_IN && loader.assets.path(g).is_some()),
            MeshSource::None => false,
        };
        if worn || (there() && !ours[o] && !of_a_tool(o) && !painted_ours(r)) {
            listed.push(Listed { renderer: k, part: Part { name, key, worn, is: Is::Named, told: by_menu[o] } });
        }
    }
    listed
}

/// Puts these on, with all they hang from; what else was off in the same place stays off.
pub(super) fn put_on(graph: &mut Graph, listed: &[Listed], on: &BTreeSet<String>) {
    let wanted: HashSet<i64> = listed.iter().filter(|l| !l.part.worn && on.contains(&l.part.key)).map(|l| l.renderer).collect();
    if wanted.is_empty() {
        return;
    }
    let shown: HashSet<i64> = listed.iter().filter(|l| l.part.worn).map(|l| l.renderer).chain(wanted.iter().copied()).collect();
    let mut hangs = vec![];
    for (k, obj) in &mut graph.objects {
        let Obj::Renderer(r) = obj else { continue };
        if wanted.contains(k) {
            hangs.push((Some(r.game_object), 0));
            hangs.extend(r.bones.iter().map(|b| (None, *b)));
        }
        r.enabled = shown.contains(k);
    }
    let transforms: HashMap<i64, i64> = graph.objects.iter().filter_map(|(&k, o)| if let Obj::Transform(t) = o { Some((t.game_object, k)) } else { None }).collect();
    let mut seen = HashSet::new();
    for (object, bone) in hangs {
        let mut at = object.and_then(|o| transforms.get(&o).copied()).unwrap_or(bone);
        while at != 0 && seen.insert(at) {
            let Some(Obj::Transform(t)) = graph.objects.get(&at) else { break };
            let object = t.game_object;
            at = t.father;
            if let Some(Obj::GameObject(o)) = graph.objects.get_mut(&object) {
                o.active = true;
            }
        }
    }
}

/// What became of each: which mesh it is, or that it could not be read. What only covers the screen is no part.
pub(super) fn read(listed: &[Listed], owners: &[i64], unreadable: &HashSet<i64>) -> Vec<Part> {
    let at: HashMap<i64, usize> = owners.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let is = |l: &Listed| match at.get(&l.renderer) {
        Some(&mesh) => Some(Is::Read(mesh)),
        None if unreadable.contains(&l.renderer) => Some(Is::Unreadable),
        None => (!l.part.worn).then_some(Is::Named),
    };
    listed.iter().filter_map(|l| Some(Part { is: is(l)?, ..l.part.clone() })).collect()
}
