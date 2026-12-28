//! The worn avatar, from the projects already listed by discovery. Call on a worker.
pub(crate) mod fields;
use crate::discovery::Project;
pub use crate::scene::Limits;
mod bc7;
mod cache;
mod components;
mod frames;
mod fx;
mod expressions;
pub(crate) mod eyes;
pub(crate) mod follow;
mod large_mesh;
mod mesh;
pub mod packed;
pub(crate) mod paint;
mod pictures;
mod rig;
pub(crate) mod surface;
use crate::scene::{
    self, build,
    prefab::{self, Graph, Loader, Obj},
    yaml::{self, Value},
};
use anyhow::{ensure, Context, Result};
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use orbiters_character::format::*;
use std::collections::HashMap;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug, Eq, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Source {
    pub project: PathBuf,
    /// Absolute path.
    pub scene_or_prefab: PathBuf,
    /// Hierarchy path, relative to the scene.
    pub object: String,
    pub avatar_id: String,
}

/// Uses the Projects tab's scan, including unregistered projects. Newest save wins,
/// then the lexicographically first file and hierarchy path for equal timestamps.
pub fn find(avatar_id: &str, projects: &[Project]) -> Option<Source> {
    if !avatar_id.starts_with("avtr_") {
        return None;
    }
    projects
        .iter()
        .filter(|p| !p.missing)
        .flat_map(|p| {
            p.avatars.iter().filter(move |a| a.id == avatar_id).filter_map(move |a| {
                let path = p.path.join(&a.scene);
                let modified = path.metadata().ok()?.modified().ok()?;
                Some((std::cmp::Reverse(modified), path, &a.path, &p.path))
            })
        })
        .min()
        .map(|(_, scene_or_prefab, object, project)| Source { project: project.clone(), scene_or_prefab, object: object.clone(), avatar_id: avatar_id.into() })
}

/// The files the avatar was last read from (its scene, prefabs, materials, pictures), as they are now, in one number: compared to
/// the one after [`load`], it says whether to load again. `None` when nothing of it was kept. Reads no file but the kept one's
/// head; on a worker.
pub fn files_now(source: &Source) -> Option<u64> {
    cache::files_now(source)
}

/// On a dedicated worker. Set limits.cancel to stop an obsolete request.
pub fn load(source: &Source, limits: &Limits) -> Result<Arc<Character>> {
    let limits = Limits { background: true, ..limits.clone() };
    limits.lower_priority();
    limits.check("reading the avatar")?;
    if let Some(c) = cache::read(source, &limits) {
        limits.check("reading cached avatar")?;
        return Ok(Arc::new(c));
    }
    limits.check("reading avatar files")?;
    let started = std::time::SystemTime::now();
    let dir = scene::cache_dir(&source.project);
    let mut assets = scene::assets::index(&source.project, Some(&dir.join("guids.txt")), &limits)?;
    assets.prefer_imported = true;
    let mut loader = Loader::new(&assets, &limits);
    loader.character = true;
    loader.character_source = Some(source);
    loader.scene = Some(source.scene_or_prefab.clone());
    let mut graph = loader.file(&source.scene_or_prefab)?;
    let (mut c, mut rig) = rig::hierarchy(source, &graph, &loader, false)?;
    let descriptor = graph
        .objects
        .values()
        .find_map(|obj| {
            let Obj::Behaviour(b) = obj else { return None };
            let v = b.properties.as_deref()?;
            (rig.objects.get(&b.game_object) == Some(&0) && !v.get("ViewPosition").is_null()).then_some(v)
        })
        .context("This avatar has no VRChat avatar descriptor")?;
    ensure!(!descriptor.get("customEyeLookSettings").is_null(), "SDK2 avatars cannot be shown on Home");

    let descriptor = descriptor.clone();
    fx::apply(&mut c, &rig, &mut graph, &descriptor, &mut loader)?;
    let notes = std::mem::take(&mut c.left_out);
    (c, rig) = rig::hierarchy(source, &graph, &loader, true)?;
    c.left_out = notes;
    let mut components: Vec<Component> = graph
        .objects
        .iter()
        .filter_map(|(&k, obj)| {
            let Obj::Behaviour(b) = obj else { return None };
            let &o = rig.objects.get(&b.game_object)?;
            Some((k, o, b.enabled && rig.active[o], b.properties.as_deref()?))
        })
        .collect();
    components.sort_by_key(|x| x.0);
    rig::humanoid(&mut c, &mut rig, &components, &graph, &descriptor, &mut loader)?;
    follow::read(&mut c, &mut rig, &components);
    rig::attach(&mut c, &mut rig, &mut components)?;
    components::read(&mut c, &rig, &components, &descriptor);
    mesh::read(&mut c, &rig, &graph, &descriptor, &mut loader)?;
    ensure!(!c.meshes.is_empty(), "No visible meshes could be read for this avatar: {}", loader.missing.join(", "));
    if assets.missing_imports() {
        loader.files.push(source.project.join("Library/SourceAssetDB"));
        c.left_out.push("Some references are absent from Unity's project index".into());
    }
    c.left_out.extend(std::mem::take(&mut loader.missing));
    c.left_out.sort();
    c.left_out.dedup();
    c.check()?;
    limits.check("finishing the avatar")?;
    if let Err(e) = cache::save(source, &c, loader.files, started, &limits) {
        c.left_out.push(format!("Could not cache this avatar: {e}"));
    }
    limits.check("finishing the avatar")?;
    Ok(Arc::new(c))
}

/// What could not be shown, by kind and with a count: for the log, where the person's own names (of a mesh, a bone, a file)
/// have no place. A line that names none stays as it is.
pub fn kinds(left_out: &[String]) -> Vec<String> {
    // i18n: not shown (the log)
    const COUNTED: [(&str, &str); 8] = [
        ("a mesh that is not in the project", "meshes that are not in the project"),
        ("has weights on missing bones", "meshes with weights on missing bones"),
        ("Armature target missing for", "links to an armature that is not there"),
        ("Zero scale at clothing link", "clothing links of no size"),
        ("Material: ", "materials that could not be read"),
        ("Screen overlay ", "overlays of the whole screen"),
        ("Picture ", "pictures that could not be read"),
        ("", "files that could not be read"),
    ];
    const PLAIN: [&str; 11] = [
        "Shader ",
        "Complex FX layers",
        "FX controller",
        "Some references are absent",
        "No humanoid definition",
        "VRCFury ",
        "MyCustomBase uses",
        "My Avatar uses",
        "Could not cache",
        "constraints are shown as they rest",
        "that hang from nothing go with the body",
    ];
    let (mut said, mut counts) = (vec![], [0; COUNTED.len()]);
    for line in left_out {
        if PLAIN.iter().any(|p| line.starts_with(p)) || PLAIN[9..].iter().any(|p| line.ends_with(p)) {
            said.push(if line.starts_with(PLAIN[8]) { "Could not cache this avatar".into() } else { line.clone() });
        } else if let Some(k) = COUNTED.iter().position(|c| if c.0.starts_with(|l: char| l.is_uppercase()) { line.starts_with(c.0) } else { line.contains(c.0) }) {
            counts[k] += 1;
        }
    }
    said.extend(COUNTED.iter().zip(counts).filter(|(_, n)| *n > 0).map(|(c, n)| format!("{n} {}", c.1)));
    said
}

#[derive(Default)]
struct Rig {
    transforms: HashMap<i64, usize>,
    objects: HashMap<i64, usize>,
    active: Vec<bool>,
    target: Vec<usize>,
    /// What hangs from something else than its parent, itself still a bone.
    hung: HashMap<usize, usize>,
    places: Vec<(usize, follow::Place)>,
}
type Component<'a> = (i64, usize, bool, &'a Value);
fn id(v: &Value) -> i64 {
    v.get("fileID").as_i64().unwrap_or_default()
}
fn rotation(q: [f32; 4]) -> Quat {
    let q = Quat::from_array(q);
    if q.length_squared() > 1e-10 && q.is_finite() {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod look_tests;
