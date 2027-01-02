//! The worn avatar, from the projects already listed by discovery. Call on a worker.
pub(crate) mod fields;
use crate::discovery::Project;
pub use crate::scene::Limits;
pub use cache::Keep;
pub use game::Wearing;
pub use orbiters_character::parts::Part;
pub use logic::Kind;
pub use menu::{Brings, Brought, Control, Menu, Reads, Shows};
pub use shapes::{shapes, Set, Settable, Shapes};
mod bc7;
mod cache;
mod components;
pub(crate) mod dark;
mod frames;
mod imported;
mod fx;
mod game;
mod expressions;
mod files;
pub(crate) mod eyes;
pub(crate) mod follow;
mod large_mesh;
mod linked;
mod listed;
mod logic;
mod menu;
mod mesh;
pub mod packed;
pub(crate) mod paint;
mod pictures;
mod quick;
mod rig;
mod shapes;
pub(crate) mod rims;
mod shop;
mod soft;
pub(crate) mod surface;
use crate::scene::{
    self, build,
    prefab::{self, Graph, Loader, Obj},
    yaml::{self, Value},
};
use anyhow::{ensure, Context, Result};
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use orbiters_character::clock::{takes, Takes};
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

/// The files the avatar was last read from (its scene, prefabs, materials, pictures) and what the game says of it, as they are now, in
/// one number: compared to the one after [`load`], it says whether to load again. `None` when nothing of it was kept. Reads no file but
/// the kept one's head and the game's small one; on a worker.
pub fn files_now(source: &Source, wearing: &Wearing) -> Option<u64> {
    cache::files_now(source, wearing)
}

/// Is given a character, and its parts.
pub type First<'a> = &'a mut dyn FnMut(Arc<Character>, Vec<Part>, Sooner);

/// What it is that is there before the character is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sooner {
    /// The same in all but its pictures, which are smaller.
    Small,
    /// As another version of this program read it: whole, and another character in any of its parts.
    Before,
}

/// On a dedicated worker. Set limits.cancel to stop an obsolete request. As the project alone has it.
pub fn load(source: &Source, limits: &Limits) -> Result<Arc<Character>> {
    Ok(load_as(source, &Wearing::default(), limits)?.character)
}

/// The same as it is worn, kept as it was read.
pub fn load_as(source: &Source, wearing: &Wearing, limits: &Limits) -> Result<Loaded> {
    let mut loaded = read(source, wearing, &hurried(limits), None, None)?;
    if let Some(Err(e)) = loaded.keep.take().map(Keep::write) {
        Arc::make_mut(&mut loaded.character).left_out.push(format!("Could not cache this avatar: {e}"));
    }
    limits.check("finishing the avatar")?;
    Ok(loaded)
}

/// A character to be shown at once, and what is to be written of it after that.
pub struct Loaded {
    pub character: Arc<Character>,
    /// Its parts, those too that are off.
    pub parts: Vec<Part>,
    /// [`files_now`] of the files it was read from.
    pub files: Option<u64>,
    pub keep: Option<Keep>,
}

/// Keeps the avatar for when it is wanted, with little of the computer and without haste; says whether it had to be read.
pub fn prepare(source: &Source, wearing: &Wearing, limits: &Limits) -> Result<bool> {
    if cache::is_current(source, wearing) {
        return Ok(false);
    }
    let limits = Limits { background: true, threads: 2, ..limits.clone() };
    if let Some(keep) = read(source, wearing, &limits, None, None)?.keep {
        keep.write()?;
    }
    Ok(true)
}

/// The same, with the writing left to the caller: someone waits for the character. `first` is given what can be shown before that
/// ([`Sooner`]), once at the most.
pub fn load_first(source: &Source, wearing: &Wearing, limits: &Limits, first: First) -> Result<Loaded> {
    read(source, wearing, &hurried(limits), Some(first), None)
}

fn hurried(limits: &Limits) -> Limits {
    Limits { background: true, threads: threads(), ..limits.clone() }
}

/// `sliders`: only what somebody can set of it is read, all of it from the project, and nothing is kept.
fn read(source: &Source, wearing: &Wearing, limits: &Limits, mut first: Option<First>, mut sliders: Option<&mut Shapes>) -> Result<Loaded> {
    limits.check("reading the avatar")?;
    if let Some((character, files, parts)) = sliders.is_none().then(|| cache::read(source, wearing, limits)).flatten() {
        limits.check("reading cached avatar")?;
        return Ok(Loaded { character: Arc::new(character), parts, files, keep: None });
    }
    // After an update nothing kept is of this version: what there is stands there while all of it is read again.
    if let Some((before, parts)) = first.as_ref().and_then(|_| cache::read_before(source, wearing, limits)) {
        if let Some(first) = first.take() {
            first(Arc::new(before), parts, Sooner::Before);
        }
    }
    // (What is kept is there in a moment. The rest is work, beside which the window and other programs go first.)
    limits.lower_priority();
    limits.check("reading avatar files")?;
    // It was kept, and something of it changed: what did not is used again.
    let mut parts = if sliders.is_some() { cache::Parts::default() } else { cache::Parts::before(source, wearing, limits) };
    let started = std::time::SystemTime::now();
    let imports = {
        let (project, limits) = (source.project.clone(), limits.clone());
        std::thread::Builder::new().name("home-character-imports".into()).spawn(move || {
            limits.lower_priority();
            let _t = takes("  Unity's imports found");
            scene::artifact::ArtifactDb::open(&project)
        })
    };
    let mut t = takes("read: index");
    let dir = scene::cache_dir(&source.project);
    let mut assets = scene::assets::index(&source.project, Some(&dir.join("guids.txt")), limits)?;
    assets.prefer_imported = true;
    t = after(t, "read: scene and prefabs");
    let mut loader = Loader::new(&assets, limits);
    loader.character = true;
    loader.artifact_db_coming = imports.ok();
    loader.character_source = Some(source);
    loader.scene = Some(source.scene_or_prefab.clone());
    let mut graph = loader.file(&source.scene_or_prefab)?;
    t = after(t, "read: hierarchy");
    let (mut c, mut rig) = rig::hierarchy(source, &graph, &loader, false)?;
    let descriptor = descriptor(&graph, &rig)?;
    ensure!(!descriptor.get("customEyeLookSettings").is_null(), "SDK2 avatars cannot be shown on Home");

    let descriptor = descriptor.clone();
    t = after(t, "read: FX");
    let (asked, told) = fx::apply(&mut c, &rig, &mut graph, &descriptor, &mut loader, wearing)?;
    let listed = listed::list(&c, &rig, &graph, &loader, &told);
    listed::put_on(&mut graph, &listed, &wearing.on);
    linked::follow(&c, &rig, &mut graph, &listed, wearing, &mut loader)?;
    let notes = std::mem::take(&mut c.left_out);
    t = after(t, "read: hierarchy again");
    (c, rig) = rig::hierarchy(source, &graph, &loader, true)?;
    c.left_out = notes;
    t = after(t, "read: body and components");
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
    t = after(t, "read: meshes and pictures");
    let listed = mesh::read(&mut c, &rig, &graph, &descriptor, &mut loader, &mut parts, &listed, &wearing.shapes, first, sliders.as_deref_mut())?;
    if let Some(sliders) = sliders {
        sliders.meshes = std::mem::take(&mut c.meshes);
        return Ok(Loaded { character: Arc::new(c), parts: listed, files: None, keep: None });
    }
    t = after(t, "read: checked");
    ensure!(
        !c.meshes.is_empty(),
        orbiters_core::app_log::fault("No visible meshes could be read for this avatar", None, format!("No visible meshes could be read for this avatar: {}", loader.missing.join(", ")))
    );
    if assets.missing_imports() {
        loader.files.push(source.project.join("Library/SourceAssetDB"));
        c.left_out.push("Some references are absent from Unity's project index".into());
    }
    c.left_out.extend(std::mem::take(&mut loader.missing));
    c.left_out.sort();
    c.left_out.dedup();
    c.check()?;
    limits.check("finishing the avatar")?;
    let _t = after(t, "read: kept");
    let character = Arc::new(c);
    let of = cache::Of { source: source.clone(), wearing: wearing.clone(), asked, listed: listed.clone() };
    let keep = cache::keep(of, character.clone(), loader.files, parts, started, limits)?;
    Ok(Loaded { character, parts: listed, files: keep.files(), keep: Some(keep) })
}

/// The avatar's menu, and what each of its controls does in the end. On a worker.
pub fn menu(source: &Source, wearing: &Wearing, limits: &Limits) -> Result<Menu> {
    let dir = scene::cache_dir(&source.project);
    let assets = scene::assets::index(&source.project, Some(&dir.join("guids.txt")), limits)?;
    let mut loader = Loader::new(&assets, limits);
    loader.character = true;
    loader.character_source = Some(source);
    loader.scene = Some(source.scene_or_prefab.clone());
    let mut graph = loader.file(&source.scene_or_prefab)?;
    let (c, rig) = rig::hierarchy(source, &graph, &loader, false)?;
    let descriptor = descriptor(&graph, &rig)?.clone();
    fx::menu(&c, &rig, &mut graph, &descriptor, &mut loader, wearing)
}

fn descriptor<'g>(graph: &'g Graph, rig: &Rig) -> Result<&'g Value> {
    let of = |obj: &'g Obj| {
        let Obj::Behaviour(b) = obj else { return None };
        let v = b.properties.as_deref()?;
        (rig.objects.get(&b.game_object) == Some(&0) && !v.get("ViewPosition").is_null()).then_some(v)
    };
    graph.objects.values().find_map(of).context("This avatar has no VRChat avatar descriptor")
}

/// How many threads read one: someone waits for it, and the window and what else runs need some too.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get() * 3 / 4).clamp(2, 12)
}

fn after(before: Takes, next: &'static str) -> Takes {
    drop(before);
    takes(next)
}

/// What could not be shown, by kind and with a count: for the log, where the person's own names (of a mesh, a bone, a file)
/// have no place. A line that names none stays as it is.
pub fn kinds(left_out: &[String]) -> Vec<String> {
    // i18n: not shown (the log)
    const COUNTED: [(&str, &str); 9] = [
        ("a mesh that is not in the project", "meshes that are not in the project"),
        ("has weights on missing bones", "meshes with weights on missing bones"),
        ("Armature target missing for", "links to an armature that is not there"),
        ("Zero scale at clothing link", "clothing links of no size"),
        ("Material: ", "materials that could not be read"),
        ("Screen overlay ", "overlays of the whole screen"),
        ("Picture ", "pictures that could not be read"),
        ("Mesh of ", "parts whose mesh could not be read"),
        ("", "files that could not be read"),
    ];
    const PLAIN: [&str; 12] = [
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
        "that hang from nothing are left where they rest",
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
    /// How much larger what is skinned to a bone is than the bone (Modular Avatar's Scale Adjuster).
    grown: HashMap<usize, Vec3>,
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

/// The scene or prefab an avatar was last seen in is there, and the avatar is no longer in it: taken out since, or another is uploaded from it.
#[derive(Debug)]
pub struct Gone;
impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The saved avatar is no longer in this file")
    }
}
impl std::error::Error for Gone {}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod look_tests;
#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod quick_tests;
#[cfg(test)]
mod worn_tests;
#[cfg(test)]
mod shapes_tests;
#[cfg(test)]
mod own_tests;
