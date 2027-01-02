//! Shapes of one mesh that follow those of another: a garment that is made larger with the body it is on. VRCFury ("Blendshape Link") and
//! Modular Avatar ("Blendshape Sync") give them the other's weight at upload, and in every animation. What is saved in the project is
//! the garment without that, and the body comes through it.
use super::listed::Listed;
use super::logic::{on, others, refers};
use super::*;
use std::collections::HashSet;
use std::rc::Rc;

enum Names<'g> {
    /// VRCFury's: all that both have but some, and some by name.
    Fury(&'g Value),
    /// One, and how the one is measured by the other where that is not as it is.
    One(&'g str, &'g str, Vec<[f32; 2]>),
}

/// The renderer that is followed, the one that follows, and by which names.
struct Link<'g>(i64, i64, Names<'g>);

/// As VRCFury compares them where they need not be the same to the letter.
fn loose(name: &str) -> String {
    name.to_lowercase().split_whitespace().collect()
}

/// The name itself, else the only one that is like it.
fn look<'n>(names: &'n [String], name: &str, exact: bool) -> Option<&'n String> {
    names.iter().find(|n| *n == name).or_else(|| {
        let name = loose(name);
        let mut like = names.iter().filter(|n| !exact && loose(n) == name);
        like.next().filter(|first| like.all(|n| n == *first))
    })
}

fn pairs(v: &Value, base: &[String], linked: &[String]) -> Vec<(String, String)> {
    let exact = on(v, "exactMatch");
    let mut all: Vec<(String, String)> = vec![];
    let mut add = |from: &str, to: &str, again: bool| {
        let Some(from) = look(base, from, exact) else { return };
        if again || !all.iter().any(|a| a.0 == *from) {
            all.extend(look(linked, to, exact).map(|to| (from.clone(), to.clone())));
        }
    };
    for i in v.get("includes").items() {
        let (a, b) = (i.get("nameOnBase").str_or(""), i.get("nameOnLinked").str_or(""));
        match (a.trim().is_empty(), b.trim().is_empty()) {
            (true, true) => {}
            (true, _) => add(b, b, true),
            (_, true) => add(a, a, true),
            _ => add(a, b, true),
        }
    }
    if v.get("includeAll").as_bool().unwrap_or(true) {
        let without: HashSet<&str> = v.get("excludes").items().iter().filter_map(|x| x.get("name").as_str()).collect();
        for name in base.iter().filter(|n| !without.contains(n.as_str())) {
            add(name, name, false);
        }
    }
    all
}

/// Along straight lines between these.
fn along(line: &[[f32; 2]], x: f32) -> f32 {
    let (Some(first), Some(last)) = (line.first(), line.last()) else { return x };
    if x <= first[0] {
        return first[1];
    }
    line.windows(2).find(|l| x <= l[1][0]).map_or(last[1], |l| l[0][1] + (l[1][1] - l[0][1]) * (x - l[0][0]) / (l[1][0] - l[0][0]).max(1e-6))
}

fn links<'g>(c: &Character, rig: &Rig, graph: &'g Graph) -> Vec<Link<'g>> {
    let skins: HashMap<usize, i64> = graph.objects.iter().filter_map(|(&k, o)| if let Obj::Renderer(r) = o { r.skinned.then_some((*rig.objects.get(&r.game_object)?, k)) } else { None }).collect();
    let deep = |o: usize| std::iter::successors(Some(o), |&i| c.skeleton.parent(i)).map(|i| c.skeleton.names[i].len() + 1).sum::<usize>();
    let (mut fury, mut all) = (vec![], vec![]);
    for (&key, obj) in &graph.objects {
        let Obj::Behaviour(b) = obj else { continue };
        let Some(v) = b.properties.as_deref().filter(|v| b.enabled && !v.get("references").is_null() && rig.objects.contains_key(&b.game_object)) else { continue };
        for (rid, _, data) in fields::referenced(v).filter(|x| x.1 == "BlendShapeLink") {
            // (It names the body; of several of that name the one nearest to the root is meant.)
            let named = skins.iter().filter(|(o, _)| c.skeleton.names[**o] == data.get("baseObj").str_or("")).min_by_key(|(o, _)| (deep(**o), **o));
            let Some((_, &base)) = named else { continue };
            fury.extend(data.get("linkSkins").items().iter().map(|l| ((key, rid), Link(base, id(l.get("renderer")), Names::Fury(data)))));
        }
    }
    fury.sort_by_key(|x| x.0);
    all.extend(fury.into_iter().map(|x| x.1));
    for (at, _, v) in others(graph, rig).into_iter().filter(|x| !x.2.get("Bindings").is_null()) {
        let Some(&to) = skins.get(&at) else { continue };
        for b in v.get("Bindings").items() {
            let Some(&base) = refers(b.get("ReferenceMesh"), c, rig).and_then(|o| skins.get(&o)) else { continue };
            let (from, own) = (b.get("Blendshape").str_or(""), b.get("LocalBlendshape").str_or(""));
            let line = if on(b, "RemapCurveIsValid") { b.at(&["RemapCurve", "m_Curve"]).items().iter().map(|k| [k.get("time").f32_or(0.), k.get("value").f32_or(0.)]).collect() } else { vec![] };
            all.push(Link(base, to, Names::One(from, if own.trim().is_empty() { from } else { own }, if line.len() > 1 { line } else { vec![] })));
        }
    }
    all.retain(|l| l.0 != l.1);
    all
}

/// Puts the weights of those that are followed on those that follow. What somebody wants of the body by hand, they follow as well.
pub(super) fn follow(c: &Character, rig: &Rig, graph: &mut Graph, listed: &[Listed], wearing: &Wearing, loader: &mut Loader) -> Result<()> {
    let mut puts = vec![];
    {
        let links = links(c, rig, graph);
        if links.is_empty() {
            return Ok(());
        }
        let mut names: HashMap<i64, Rc<Vec<String>>> = HashMap::new();
        let mut now: HashMap<(i64, String), f32> = HashMap::new();
        // (Nobody sees what one that is off would have been.)
        let shown: HashSet<i64> = listed.iter().filter(|l| l.part.worn || wearing.on.contains(&l.part.key)).map(|l| l.renderer).collect();
        for Link(base, to, by) in links.iter().filter(|l| shown.contains(&l.1)) {
            loader.limits.check("reading linked shapes")?;
            let (Some(Obj::Renderer(from)), Some(Obj::Renderer(r))) = (graph.objects.get(base), graph.objects.get(to)) else { continue };
            for (k, r) in [(base, from), (to, r)] {
                if !names.contains_key(k) {
                    names.insert(*k, Rc::new(shape_names(&r.mesh, loader)));
                }
            }
            let (of, own) = (names[base].clone(), names[to].clone());
            let by_hand = listed.iter().find(|l| l.renderer == *base).and_then(|l| wearing.shapes.get(&l.part.key));
            let weight = |r: &prefab::Renderer, names: &[String], n: &str| {
                let saved = names.iter().position(|x| x == n).and_then(|i| r.blend_weights.get(i).copied()).unwrap_or(0.);
                r.shapes.get(n).map_or(saved, |(v, rest)| v + rest * saved)
            };
            let pairs = match by {
                Names::Fury(v) => pairs(v, &of, &own).into_iter().map(|(a, b)| (a, b, &[][..])).collect(),
                Names::One(a, b, line) if of.iter().any(|n| n == a) && own.iter().any(|n| n == b) => vec![((*a).to_owned(), (*b).to_owned(), &line[..])],
                Names::One(..) => vec![],
            };
            for (a, b, line) in pairs {
                let has = by_hand.and_then(|s| s.get(&a)).map(|p| f32::from(*p)).or_else(|| now.get(&(*base, a.clone())).copied()).unwrap_or_else(|| weight(from, &of, &a));
                let has = along(line, has);
                let was = now.get(&(*to, b.clone())).copied().unwrap_or_else(|| weight(r, &own, &b));
                if (has - was).abs() > 1e-3 {
                    now.insert((*to, b.clone()), has);
                    puts.push((*to, b, has));
                }
            }
        }
    }
    for (k, name, much) in puts {
        if let Some(Obj::Renderer(r)) = graph.objects.get_mut(&k) {
            r.shapes.insert(name, (much, 0.));
        }
    }
    Ok(())
}

pub(super) fn shape_names(mesh: &prefab::MeshSource, loader: &mut Loader) -> Vec<String> {
    let quick = if let prefab::MeshSource::Asset(r) = mesh { mesh::native(loader, r).and_then(|(a, _)| a.shape_names(r.file_id).ok()) } else { None };
    quick.or_else(|| Some(build::resolve_mesh(loader, mesh).ok()?.blend_shapes.iter().map(|s| s.name.clone()).collect())).unwrap_or_default()
}
