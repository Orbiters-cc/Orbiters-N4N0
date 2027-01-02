use super::cache::{Binds, One};
use super::expressions::{binding, Binding};
use super::listed::Listed;
use super::*;
use orbiters_character::skeleton::Skeleton;
use orbiters_character::tracked;
use prefab::{MatSource, MeshSource, Renderer};
use scene::model::ModelMesh;
use std::collections::HashSet;

pub(super) fn read(c: &mut Character, rig: &Rig, g: &Graph, d: &Value, loader: &mut Loader, parts: &mut cache::Parts, listed: &[Listed], chosen: &shapes::Set, first: Option<First>, mut sliders: Option<&mut shapes::Shapes>) -> Result<Vec<Part>> {
    let mut lower = HashSet::new();
    let mut filters = HashMap::new();
    let mut renderers = vec![];
    for (&k, obj) in &g.objects {
        match obj {
            Obj::Lod(l) => lower.extend(l.lower.iter().copied()),
            Obj::Filter(f) => {
                filters.insert(f.game_object, &f.mesh);
            }
            Obj::Renderer(r) if r.enabled => {
                if let Some(&o) = rig.objects.get(&r.game_object).filter(|&&o| rig.active[o]) {
                    renderers.push((o, k, &**r));
                }
            }
            _ => {}
        }
    }
    renderers.sort_by_key(|&(o, k, _)| (o, k));
    let mut slots = Vec::new();
    let mut total = 0;
    // The materials do not wait for the meshes, and their pictures are decoded meanwhile.
    let seen = renderers.iter().filter(|(_, k, r)| !lower.contains(k) && (r.skinned || filters.contains_key(&r.game_object)));
    // (Somebody looks for what of it can be set, not at it: no picture of it is wanted.)
    let all = sliders.is_some();
    let looks = if all { None } else { Some(pictures::Looks::ahead(loader, seen.flat_map(|(_, _, r)| &r.materials), parts)?) };
    let eye = d.get("customEyeLookSettings");
    let lids = eye.get("eyelidsBlendshapes");
    let lid_indices: [Option<usize>; 3] = std::array::from_fn(|i| {
        if let Some(x) = lids.items().get(i) {
            return usize::try_from(x.as_i64()?).ok();
        }
        let h = lids.str_or("").get(8 * i..8 * i + 8)?;
        usize::try_from(u32::from_str_radix(h, 16).ok()?.swap_bytes() as i32).ok()
    });
    let visemes = d.get("VisemeBlendShapes").items();
    c.visemes.resize(visemes.len().max(15), None);
    let flap = flap(d);
    let mut inferred = [None; 15];
    let part_of = |k: i64| listed.iter().find(|l| l.renderer == k).map(|l| l.part.key.as_str());
    let chosen: Chosen = if all { HashMap::new() } else { listed.iter().filter_map(|l| Some((l.renderer, chosen.get(&l.part.key)?))).collect() };
    let keys = Keys::new(&renderers, &filters, &lower, d, loader.scene.as_deref(), &chosen);
    // What of the meshes kept before is read by the same.
    let (before, mut kept) = parts.meshes().unwrap_or_default();
    let mut again: HashMap<i64, usize> = HashMap::new();
    for (_, k, r) in renderers.iter().filter(|(_, k, _)| !lower.contains(k)) {
        let key = keys.of(*k, r);
        let at = (0..kept.len()).find(|i| key.is_some() && before.each[*i].key == key && !again.values().any(|x| x == i));
        again.extend(at.map(|at| (*k, at)));
    }
    if !again.is_empty() {
        loader.files.extend(before.files.iter().map(|f| f.0.clone()));
    }
    let mut now = cache::Meshes::default();
    let mut unreadable = HashSet::new();
    let mut fresh = vec![];
    // What a face, a voice or an eyelid moves is no person's to set.
    let moved = |k: i64, i: usize, n: &str| {
        binding(n) != Binding::Other
            || tracked::known(n)
            || (k == id(eye.get("eyelidsSkinnedMesh")) && lid_indices.contains(&Some(i)))
            || (k == id(d.get("VisemeSkinnedMesh")) && (flap == Some(n) || visemes.iter().any(|v| v.as_str() == Some(n))))
    };
    // How much of it somebody wants, where they said so.
    let set = |k: i64, i: usize, n: &str| chosen.get(&k)?.get(n).filter(|_| !moved(k, i, n)).map(|&percent| f32::from(percent) / 100.);
    let wanted = |k: i64, r: &Renderer, i: usize, n: &str| all || set(k, i, n).is_some() || r.blend_weights.get(i).is_some_and(|&w| w != 0.) || r.shapes.contains_key(n) || moved(k, i, n);
    // Those Unity keeps in files of its own are read side by side.
    let mut natives = vec![];
    let mut said = HashMap::new();
    for &(_, k, r) in renderers.iter().filter(|(_, k, _)| !again.contains_key(k) && !lower.contains(k)) {
        let source = if r.skinned { Some(&r.mesh) } else { filters.get(&r.game_object).copied() };
        if let Some(MeshSource::Asset(reference)) = source {
            let from = loader.missing.len();
            natives.extend(native(loader, reference).map(|n| (k, r, reference.file_id, n)));
            said.insert(k, loader.missing[from..].to_vec());
        }
    }
    let mut room = loader.limits.max_model_memory as u64 / 4;
    natives.retain(|(_, _, id, n)| {
        let size = n.0.size(*id);
        let fits = size <= room;
        room -= if fits { size } else { 0 };
        fits
    });
    natives.sort_by_key(|(_, _, id, n)| std::cmp::Reverse(n.0.size(*id)));
    let limits = loader.limits;
    let read = build::in_parallel(&natives, limits, |(k, r, id, (file, _))| {
        let _t = takes("  a mesh read");
        file.character_mesh(*id, limits, |i, n| wanted(*k, r, i, n)).map(Arc::new)
    });
    let mut natives: HashMap<i64, _> = natives.into_iter().zip(read).filter(|((_, _, _, n), read)| n.1 || read.is_ok()).map(|(n, read)| (n.0, read)).collect();
    for &(o, k, r) in &renderers {
        if lower.contains(&k) {
            continue;
        }
        if let Some((at, mut m)) = again.get(&k).and_then(|&at| Some((at, kept[at].take()?))) {
            total += m.indices.len() / 3;
            ensure!(total <= loader.limits.max_loaded_triangles, "Too many triangles in this avatar");
            (m.name, m.tangents) = (c.skeleton.names[o].clone(), vec![]);
            for (i, part) in m.submeshes.iter_mut().enumerate() {
                part.material = slot_of(&mut slots, r, i);
            }
            let (one, binds) = (before.each[at].clone(), before.binds[at].clone());
            hang(c, rig, r, o, &binds, &mut m);
            loader.missing.extend(one.missing.iter().cloned());
            for (slot, s) in inferred.iter_mut().zip(one.inferred) {
                *slot = slot.or(s.map(|s| (c.meshes.len(), s)));
            }
            c.meshes.push(m);
            now.each.push(one);
            now.binds.push(binds);
            parts.owners.push(k);
            continue;
        }
        let from = loader.missing.len();
        loader.limits.check("reading avatar meshes")?;
        let source = if r.skinned { &r.mesh } else { filters.get(&r.game_object).copied().unwrap_or(&MeshSource::None) };
        if matches!(source, MeshSource::None) {
            continue;
        }
        let wanted = |i: usize, n: &str| wanted(k, r, i, n);
        let t = takes("  a mesh waited for");
        let found = match source {
            _ if natives.contains_key(&k) => natives.remove(&k),
            MeshSource::Asset(reference) => {
                reference
                    .guid
                    .as_deref()
                    .filter(|g| *g != "0000000000000000e000000000000000")
                    .and_then(|g| loader.assets.path(g))
                    .filter(|path| path.extension().is_some_and(|ext| ext == "asset"))
                    .and_then(|path| {
                        if path.metadata().ok()?.len() > loader.limits.max_yaml_bytes {
                            use std::io::Read;
                            let mut file = std::fs::File::open(&path).ok()?;
                            let mut header = [0; 5];
                            file.read_exact(&mut header).ok()?;
                            if &header == b"%YAML" {
                                loader.files.push(path);
                                return Some(large_mesh::read(file, reference.file_id, loader.limits, wanted).map(Arc::new));
                            }
                        }
                        // (One there was no room for beside the others.)
                        let (asset, _) = native(loader, reference)?;
                        Some(asset.character_mesh(reference.file_id, loader.limits, wanted).map(Arc::new))
                    })
            }
            _ => None,
        };
        let model = match found.unwrap_or_else(|| build::resolve_mesh(loader, source)) {
            Ok(m) => m,
            Err(e) if scene::not_now(&e) => return Err(e),
            Err(e) => {
                if k == id(d.get("VisemeSkinnedMesh")) || k == id(eye.get("eyelidsSkinnedMesh")) {
                    return Err(e).context(no_face(loader, source));
                }
                loader.missing.push(format!("Mesh of {}: {e:#}", c.skeleton.names[o]));
                unreadable.insert(k);
                continue;
            }
        };
        drop(t);
        let _t = takes("  a mesh made");
        total += model.triangles();
        ensure!(model.triangles() <= loader.limits.max_model_triangles && total <= loader.limits.max_loaded_triangles, "Too many triangles in this avatar");
        ensure!(model.positions.len() <= loader.limits.max_model_memory / 80, "Avatar mesh is too large");
        let mut m = Mesh {
            name: c.skeleton.names[o].clone(),
            positions: model.positions.iter().copied().map(Vec3::from).collect(),
            normals: model.normals.iter().copied().map(Vec3::from).collect(),
            uvs: model.uvs.iter().copied().map(Vec2::from).collect(),
            ..Default::default()
        };
        m.normals.resize(m.positions.len(), Vec3::Y);
        m.uvs.resize(m.positions.len(), Vec2::ZERO);
        let binds = weigh(r, &model, &mut m);
        hang(c, rig, r, o, &binds, &mut m);
        for (i, indices) in model.submeshes.iter().enumerate() {
            let material = slot_of(&mut slots, r, i);
            m.submeshes.push(Submesh { first: m.indices.len() as u32, count: indices.len() as u32, material });
            m.indices.extend(indices);
        }
        if m.indices.is_empty() {
            continue;
        }
        ensure!(m.indices.iter().all(|&x| (x as usize) < m.positions.len()), "A mesh has a missing vertex");
        let lid_mesh = k == id(eye.get("eyelidsSkinnedMesh"));
        let mouth = k == id(d.get("VisemeSkinnedMesh"));
        let bindings: Vec<_> = model.blend_shapes.iter().map(|shape| binding(&shape.name)).collect();
        let mut one = One { key: keys.of(k, r), visemes: vec![None; visemes.len().max(15)], ..One::default() };
        // What a headset's sight of a face would move, one shape for each part of it ([`tracked`]).
        let names: Vec<_> = model.blend_shapes.iter().enumerate().map(|(i, s)| (i, s.name.as_str())).collect();
        let seen: HashSet<usize> = tracked::resolve(&names).into_iter().map(|s| s.1).collect();
        let mut selected = HashMap::new();
        // Prefer a tracking channel over a hand-made preset for the same
        // motion. Never stack a combined channel on top of its right half.
        for (i, &channel) in bindings.iter().enumerate() {
            if let Binding::Face(key) = channel {
                let score = expressions::priority(&model.blend_shapes[i].name, key);
                let choice = selected.entry(key).or_insert((score, i));
                if score > choice.0 {
                    *choice = (score, i);
                }
            }
        }
        for (both, left, right) in [
            ("EyesWide", "EyeWide_L", "EyeWide_R"),
            ("Frown", "MouthFrown_L", "MouthFrown_R"),
            ("CheekPuff", "CheekPuffLeft", "CheekPuffRight"),
            ("NoseSnarl", "NoseSneerLeft", "NoseSneerRight"),
            ("Eye_Squeeze_Both", "LidLow_L", "LidLow_R"),
        ] {
            if selected.contains_key(left) && selected.contains_key(right) {
                selected.remove(both);
            }
        }
        let (mut offered, mut given) = (vec![], HashSet::new());
        let least = (all || chosen.contains_key(&k)).then(|| shapes::least(&m));
        for (i, shape) in model.blend_shapes.iter().enumerate() {
            let weight = r.blend_weights.get(i).copied().unwrap_or(shape.default_weight);
            // (A face is moved here as it is in the game: what its own logic rests in is not in the way of that.)
            let weight = r.shapes.get(&shape.name).filter(|_| !moved(k, i, &shape.name)).map_or(weight, |(v, own)| v + own * weight);
            let weight = weight.clamp(0., shape.whole().max(100.)) / 100.;
            let weight = if weight.is_finite() { weight } else { 0. };
            let does = least.is_some_and(|least| shapes::does(shape, least));
            if all && !moved(k, i, &shape.name) {
                if does {
                    offered.push((i, weight));
                }
                continue;
            }
            // (Of two with one name the first is the one that is set, as its slider moves it.)
            let weight = set(k, i, &shape.name).filter(|_| does && given.insert(shape.name.as_str())).unwrap_or(weight);
            let at = Some(m.shapes.len());
            let mut keep = weight != 0. || seen.contains(&i);
            let mut name = shape.name.as_str();
            match bindings[i] {
                Binding::Face(key) if selected.get(key).is_some_and(|&(_, j)| i == j) => {
                    name = key;
                    keep = true;
                }
                Binding::Viseme(j) if (mouth || id(d.get("VisemeSkinnedMesh")) == 0) && inferred[j].is_none() => {
                    inferred[j] = Some((c.meshes.len(), m.shapes.len()));
                    one.inferred[j] = at;
                    keep = true;
                }
                _ => {}
            }
            if lid_mesh {
                for (j, &idx) in lid_indices.iter().enumerate() {
                    if idx == Some(i) {
                        one.eyelids[j] = at;
                        keep = true;
                    }
                }
            }
            if mouth {
                for (j, name) in visemes.iter().enumerate() {
                    if name.as_str() == Some(shape.name.as_str()) {
                        one.visemes[j] = at;
                        keep = true;
                    }
                }
                if flap == Some(shape.name.as_str()) {
                    one.visemes[OPEN].fill(at);
                    keep = true;
                }
            }
            if !keep {
                continue;
            }
            loader.limits.check("reading facial expressions")?;
            let offsets = offsets(shape, weight, &m);
            m.shapes.push(Shape { name: name.to_owned(), weight, offsets });
            if name != shape.name && seen.contains(&i) {
                m.shapes.push(Shape { name: format!("{}{}", tracked::OWN, shape.name), weight: 0., offsets: vec![] });
            }
        }
        if let (Some(sliders), Some(part)) = (sliders.as_deref_mut(), part_of(k)) {
            sliders.add(part, c.meshes.len(), &offered, model);
        }
        one.missing = said.remove(&k).unwrap_or_default();
        one.missing.extend_from_slice(&loader.missing[from..]);
        fresh.push(c.meshes.len());
        c.meshes.push(m);
        now.each.push(one);
        now.binds.push(binds);
        parts.owners.push(k);
    }
    drop(kept);
    // (How what a face wears turns the surface is worked out with each of them.)
    let Some(looks) = looks else { return Ok(vec![]) };
    // (For the log alone: where something should have held them, that is what to look for.)
    let human: HashSet<usize> = c.humanoid.iter().map(|h| h.1).collect();
    let loose = c.meshes.iter().filter(|m| m.skin_bones.iter().all(|&b| !held(&c.skeleton, &human, b))).count();
    if loose > 0 {
        c.left_out.push(format!("{loose} parts that hang from nothing are left where they rest"));
    }
    let _t = takes("  expression normals");
    shape_normals(&mut c.meshes, &fresh, loader.limits)?;
    drop(_t);
    for (i, one) in now.each.iter().enumerate() {
        let on = |shape: Option<usize>| shape.map(|s| (i, s));
        c.eyelids.iter_mut().zip(one.eyelids).for_each(|(slot, s)| *slot = on(s).or(*slot));
        c.visemes.iter_mut().zip(&one.visemes).for_each(|(slot, s)| *slot = on(*s).or(*slot));
    }
    for (slot, fallback) in c.visemes.iter_mut().zip(inferred) {
        *slot = slot.or(fallback);
    }
    now.files = cache::Meshes::files(&loader.files, loader.scene.as_deref().unwrap_or(std::path::Path::new("")));
    parts.meshes = Some(now);
    let t = takes("  materials and pictures");
    // (Most of its pictures were kept: it is there soon as it is.)
    let mut first = first.filter(|_| !parts.had_some).map(|first| |c: Arc<Character>, owners: &[i64]| first(c, listed::read(listed, owners, &unreadable), Sooner::Small));
    let first = first.as_mut().map(|f| f as &mut dyn FnMut(Arc<Character>, &[i64]));
    pictures::read(c, loader, &slots, &looks, parts, pictures::For::Good(first))?;
    drop(t);
    bumps(c, loader.limits);
    Ok(listed::read(listed, &parts.owners, &unreadable))
}

/// The visemes a mouth is open in.
const OPEN: std::ops::RangeInclusive<usize> = 10..=14;

/// The one shape that opens the mouth, of an avatar that has no more than that to speak with.
fn flap(d: &Value) -> Option<&str> {
    const JAW_FLAP_SHAPE: i64 = 2;
    (d.get("lipSync").as_i64() == Some(JAW_FLAP_SHAPE)).then(|| d.get("MouthOpenBlendShapeName").str_or("")).filter(|n| !n.is_empty())
}

/// Where the material of a mesh's part `i` is among all of them.
fn slot_of(slots: &mut Vec<MatSource>, r: &Renderer, i: usize) -> usize {
    let slot = r.materials.get(i).or_else(|| r.materials.last()).unwrap_or(&MatSource::None);
    slots.iter().position(|s| s == slot).unwrap_or_else(|| {
        slots.push(slot.clone());
        slots.len() - 1
    })
}

/// Which way the bumps of a mesh go, where it has any.
pub(super) fn bumps(c: &mut Character, limits: &Limits) {
    let _t = takes("  tangents");
    let bumpy: Vec<usize> = (0..c.meshes.len()).filter(|&i| c.meshes[i].submeshes.iter().any(|s| c.materials[s.material].normal_picture.is_some())).collect();
    let made = build::in_parallel(&bumpy, limits, |&i| {
        let m = &c.meshes[i];
        tangents(&m.positions, &m.normals, &m.uvs, &m.indices)
    });
    for (i, tangents) in bumpy.into_iter().zip(made) {
        c.meshes[i].tangents = tangents;
    }
}

/// Unity's own file with the mesh in it: a binary asset, whose word is the last, or what it made of a model at its import, which can be
/// read from its own file instead. Only the shapes that are wanted are taken out of it: there can be hundreds of megabytes of others.
pub(super) fn native(loader: &mut Loader, reference: &scene::yaml::Ref) -> Option<(Arc<scene::artifact::Artifact>, bool)> {
    let guid = reference.guid.as_deref().filter(|g| *g != "0000000000000000e000000000000000")?;
    let path = loader.assets.path(guid)?;
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    if ext == "asset" {
        // Native binary meshes have no YAML expansion. The serialized
        // fields and file coexist briefly, within the model memory cap.
        let cap = loader.limits.max_model_memory as u64 / 3;
        let asset = scene::artifact::Artifact::open(&path, "", cap).ok()?;
        loader.files.push(path);
        return Some((Arc::new(asset), true));
    }
    let imported = prefab::only_unity_reads(&ext);
    let asset = (imported || ext == "fbx" || ext == "obj").then(|| loader.artifact(guid, &path, imported)).flatten()?;
    loader.files.push(path);
    Some((asset, false))
}

/// How much of each shape somebody wants, by the renderer.
type Chosen<'a> = HashMap<i64, &'a std::collections::BTreeMap<String, u8>>;

/// What each mesh is read by, but for the files ([`cache::Meshes`]) and the bones it hangs from, which are looked for again.
struct Keys<'a> {
    chosen: &'a Chosen<'a>,
    filters: &'a HashMap<i64, &'a MeshSource>,
    d: &'a Value,
    /// What all of them are read by.
    all: String,
    /// The scene's own file as it is, for a mesh that is in it.
    scene: String,
}

impl<'a> Keys<'a> {
    fn new(renderers: &[(usize, i64, &Renderer)], filters: &'a HashMap<i64, &'a MeshSource>, lower: &HashSet<i64>, d: &'a Value, scene: Option<&std::path::Path>, chosen: &'a Chosen<'a>) -> Self {
        let mut all = format!("{:?} {:?}", d.at(&["customEyeLookSettings", "eyelidsBlendshapes"]), d.get("VisemeBlendShapes"));
        all += &flap(d).map(|f| format!(" {f}")).unwrap_or_default();
        // (Without a face of its own, a viseme is of the first mesh that has it: which there are counts.)
        if id(d.get("VisemeSkinnedMesh")) == 0 {
            let sources = renderers.iter().filter(|(_, k, _)| !lower.contains(k)).map(|(_, _, r)| (r.skinned, if r.skinned { Some(&r.mesh) } else { filters.get(&r.game_object).copied() }));
            all += &format!(" {:?}", sources.collect::<Vec<_>>());
        }
        let scene = scene.map(|p| format!("{p:?} {:?}", p.metadata().ok().and_then(|m| Some((m.len(), m.modified().ok()?))))).unwrap_or_default();
        Self { chosen, filters, d, all, scene }
    }

    fn of(&self, k: i64, r: &Renderer) -> Option<u64> {
        let source = if r.skinned { &r.mesh } else { *self.filters.get(&r.game_object)? };
        let scene = if matches!(source, MeshSource::Asset(a) if a.guid.is_none()) { self.scene.as_str() } else { "" };
        let is = |of: &Value| k == id(of);
        let (lids, mouth) = (is(self.d.at(&["customEyeLookSettings", "eyelidsSkinnedMesh"])), is(self.d.get("VisemeSkinnedMesh")));
        let mut what = format!("{source:?} {scene} {} {:?} {lids} {mouth} {}", r.skinned, r.blend_weights, self.all);
        what += &if r.shapes.is_empty() { String::new() } else { format!(" {:?}", r.shapes) };
        what += &self.chosen.get(&k).map(|shapes| format!(" {shapes:?}")).unwrap_or_default();
        Some(scene::model::xxh64(what.as_bytes(), 0))
    }
}

/// How its corners share its bones, and what it says of those.
fn weigh(r: &Renderer, model: &ModelMesh, m: &mut Mesh) -> Binds {
    let Some(skin) = model.skin.as_ref().filter(|x| r.skinned && !x.bind_poses.is_empty()) else {
        m.joints.resize(m.positions.len(), [0; 4]);
        m.weights.resize(m.positions.len(), [1., 0., 0., 0.]);
        return Binds::default();
    };
    for i in 0..m.positions.len() {
        let mut w = skin.weights.get(i).copied().unwrap_or_default();
        let sum: f32 = w.iter().map(|x| x.1).sum();
        if sum <= 1e-8 {
            w = [(0, 1.), (0, 0.), (0, 0.), (0, 0.)];
        } else {
            for (j, v) in &mut w {
                if *v == 0. {
                    *j = 0;
                    continue;
                }
                *v /= sum;
            }
        }
        m.joints.push(w.map(|x| x.0));
        m.weights.push(w.map(|x| x.1));
    }
    Binds { names: skin.names.clone(), poses: skin.bind_poses.clone() }
}

/// Hangs it from the bones of this skeleton.
fn hang(c: &mut Character, rig: &Rig, r: &Renderer, o: usize, binds: &Binds, m: &mut Mesh) {
    let s = &c.skeleton;
    let bind = |i: usize, pose: Mat4| {
        let dest = rig.target[i];
        if dest == i { pose } else { s.world[dest].inverse() * s.world[i] * pose }
    };
    m.skin_bones.clear();
    m.bind_poses.clear();
    if binds.poses.is_empty() {
        // (Unity draws a skinned one without bones where its root bone is.)
        let root = rig.transforms.get(&r.root_bone).filter(|_| r.skinned && r.bones.iter().all(|b| *b == 0));
        let o = root.copied().unwrap_or(o);
        m.skin_bones.push(rig.target[o]);
        m.bind_poses.push(bind(o, Mat4::IDENTITY));
        hold(c, rig.target[o], &HashSet::new(), binds, m);
        return;
    }
    let mut named = HashMap::new();
    for t in &r.bones {
        if let Some(&b) = rig.transforms.get(t) {
            named.insert(&s.names[b], b);
        }
    }
    let mut missing = HashSet::new();
    for (j, pose) in binds.poses.iter().enumerate() {
        let index = r.bones.get(j).and_then(|t| rig.transforms.get(t)).copied();
        let bone = if let Some(n) = binds.names.get(j) {
            index
                .filter(|&b| &s.names[b] == n)
                .or_else(|| named.get(n).copied())
                .or_else(|| s.find(n))
                .or_else(|| index.filter(|_| binds.names.len() == r.bones.len()))
        } else {
            index
        };
        if let Some(b) = bone {
            m.skin_bones.push(rig.target[b]);
            let pose = Mat4::from_cols_array(pose);
            m.bind_poses.push(bind(b, rig.grown.get(&b).map_or(pose, |g| Mat4::from_scale(*g) * pose)));
        } else {
            missing.insert(j);
            m.skin_bones.push(rig.target[o]);
            m.bind_poses.push(bind(o, Mat4::IDENTITY));
        }
    }
    let lost = !missing.is_empty() && m.joints.iter().flatten().zip(m.weights.iter().flatten()).any(|(j, w)| *w != 0. && missing.contains(&(*j as usize)));
    if lost {
        c.left_out.push(format!("{} has weights on missing bones", m.name));
    }
    hold(c, rig.target[o], &missing, binds, m);
}

/// It hangs from the figure.
fn held(s: &Skeleton, human: &HashSet<usize>, b: usize) -> bool {
    std::iter::successors(Some(b), |&b| s.parent(b)).any(|b| human.contains(&b))
}

/// Where the avatar looks from, and how high that is.
fn seen_from(c: &Character) -> (Vec3, f32) {
    let eyes = c.skeleton.world[0].transform_point3(c.view_position);
    (eyes, (eyes.y - c.skeleton.world_pos(0).y).abs())
}

/// What lies in the head, or on a bone that is not there, and hangs from nothing of the body goes with the head, or with the
/// nearest part of the body: an eye held by something this cannot read must not stay in the air when the head moves.
fn hold(c: &mut Character, object: usize, missing: &HashSet<usize>, binds: &Binds, m: &mut Mesh) {
    let s = &c.skeleton;
    let human: HashSet<usize> = c.humanoid.iter().map(|h| h.1).collect();
    let Some(head) = c.bone(HumanBone::Head) else { return };
    let held = |b: usize| held(s, &human, b);
    let (eyes, tall) = seen_from(c);
    let mut parts = 0;
    for j in 0..m.skin_bones.len() {
        let b = m.skin_bones[j];
        if tall < 1e-3 || held(b) {
            continue;
        }
        let rest = s.world[b] * m.bind_poses[j];
        let to = if missing.contains(&j) {
            let pose = binds.poses.get(j).map_or(Mat4::IDENTITY, Mat4::from_cols_array);
            let at = (s.world[object] * pose.inverse()).w_axis.truncate();
            let near = human.iter().map(|&h| (h, s.world_pos(h).distance(at))).min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            near.filter(|n| n.1 < tall * 0.15).map(|n| n.0)
        } else {
            let (mut middle, mut all) = (Vec3::ZERO, 0.);
            for ((p, joints), weights) in m.positions.iter().zip(&m.joints).zip(&m.weights) {
                for (&k, &w) in joints.iter().zip(weights) {
                    if k as usize == j && w > 0. {
                        middle += *p * w;
                        all += w;
                    }
                }
            }
            (all > 0. && rest.transform_point3(middle / all).distance(eyes) < tall * 0.12).then_some(head)
        };
        if let Some(to) = to {
            m.skin_bones[j] = to;
            m.bind_poses[j] = s.world[to].inverse() * rest;
            parts += 1;
        }
    }
    if parts > 0 {
        c.left_out.push(format!("{parts} parts that hang from nothing go with the body"));
    }
}

pub(super) fn offsets(shape: &scene::model::BlendShape, weight: f32, m: &Mesh) -> Vec<(u32, Vec3, Vec3)> {
    // Interpolate the scene's saved weight between sparse frames. The engine
    // applies the weight itself, so store the equivalent delta at one.
    if shape.frames.is_empty() {
        return vec![];
    }
    let wanted = if weight == 0. { 100. } else { weight * 100. };
    let at = shape.held(wanted);
    let upper = shape.frames.partition_point(|f| f.0 < at).min(shape.frames.len() - 1);
    let hi = &shape.frames[upper];
    let lo = upper.checked_sub(1).map(|i| &shape.frames[i]);
    let from = lo.map_or(0., |f| f.0);
    let t = if hi.0 == from { 1. } else { (at - from) / (hi.0 - from) };
    let mut delta = HashMap::new();
    for (frame, k) in [(lo, 1. - t), (Some(hi), t)] {
        if let Some(frame) = frame {
            for &(v, d) in &frame.1 {
                if (v as usize) < m.positions.len() {
                    *delta.entry(v).or_insert(Vec3::ZERO) += Vec3::from(d) * (100. * k / wanted);
                }
            }
        }
    }
    let mut offsets: Vec<_> = delta.into_iter().map(|(i, d)| (i, d, Vec3::ZERO)).collect();
    offsets.sort_unstable_by_key(|x| x.0);
    offsets
}

/// The shapes an avatar always wears that move a corner another of them moves, those that meet together: a wider hip and a thicker thigh.
/// How each alone would turn the surface does not add up to how both do: two thirds of a turn and once more as much is a normal that points
/// back into the body, and the skin shines there as an edge does. One that meets none is right alone, and in none of these.
fn meeting(m: &Mesh) -> Vec<Vec<usize>> {
    // (One that is hardly worn turns nothing, and what it does cannot be told from what it would do.)
    let worn: Vec<usize> = (0..m.shapes.len()).filter(|&j| m.shapes[j].weight.is_finite() && m.shapes[j].weight.abs() > 1e-3 && !m.shapes[j].offsets.is_empty()).collect();
    if worn.len() < 2 {
        return vec![];
    }
    fn first(of: &mut [usize], mut i: usize) -> usize {
        while of[i] != i {
            of[i] = of[of[i]];
            i = of[i];
        }
        i
    }
    let (mut by, mut of) = (vec![usize::MAX; m.positions.len()], (0..worn.len()).collect::<Vec<_>>());
    for (k, &j) in worn.iter().enumerate() {
        for (i, ..) in m.shapes[j].offsets.iter().filter(|o| o.1 != Vec3::ZERO) {
            match std::mem::replace(&mut by[*i as usize], k) {
                usize::MAX => {}
                other => {
                    let (a, b) = (first(&mut of, other), first(&mut of, k));
                    of[a.max(b)] = a.min(b);
                }
            }
        }
    }
    let mut all = vec![vec![]; worn.len()];
    for (k, &j) in worn.iter().enumerate() {
        all[first(&mut of, k)].push(j);
    }
    all.retain(|g| g.len() > 1);
    all
}

// Accumulate face areas across UV seams. A vertex can turn even if it
// does not move, when the other corners of its triangle move.
pub(super) fn shape_normals(meshes: &mut [Mesh], of: &[usize], limits: &Limits) -> Result<()> {
    /// The corners of one place, whichever triangle they are of, and how each place stands at rest.
    struct Places {
        group: Vec<usize>,
        count: usize,
        base: Vec<Vec3>,
    }
    fn normals(m: &Mesh, group: &[usize], count: usize, pos: &[Vec3]) -> Vec<Vec3> {
        let mut sums = vec![Vec3::ZERO; count];
        for tri in m.indices.chunks_exact(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| pos[i as usize]);
            let normal = (b - a).cross(c - a);
            for &i in tri {
                sums[group[i as usize]] += normal
            }
        }
        for n in &mut sums {
            *n = n.normalize_or_zero()
        }
        sums
    }
    let places = build::in_parallel(of, limits, |&i| {
        let m = &meshes[i];
        if m.shapes.is_empty() {
            return None;
        }
        let mut groups = HashMap::new();
        let group: Vec<_> = m
            .positions
            .iter()
            .map(|p| {
                let next = groups.len();
                *groups.entry(p.to_array().map(f32::to_bits)).or_insert(next)
            })
            .collect();
        let count = groups.len();
        let base = normals(m, &group, count, &m.positions);
        Some(Places { group, count, base })
    });
    // How the corners turn between two of its states; those that move are named whether they turn or not.
    let changed = |shape: &Shape, group: &[usize], base: &[Vec3], new: &[Vec3], all: f32| {
        let mut changed = Vec::with_capacity(shape.offsets.len());
        let mut offsets = shape.offsets.iter().peekable();
        for (i, &g) in group.iter().enumerate() {
            let dn = (new[g] - base[g]) / all;
            if let Some(&(_, d, _)) = offsets.next_if(|item| item.0 == i as u32) {
                changed.push((i as u32, d, dn));
            } else if dn.length_squared() > 1e-5 {
                changed.push((i as u32, Vec3::ZERO, dn));
            }
        }
        changed
    };
    // Those that meet are put on one after the other: each turns the surface from where the ones before it have left it, and all of them
    // together to where it is with all of them on. A few in a row at a time, so that no more is held than each thread needs.
    const ROW: usize = 8;
    let meet = build::in_parallel(of, limits, |&i| meeting(&meshes[i]));
    let mut rows: Vec<(usize, &[usize], std::ops::Range<usize>)> = vec![];
    for (at, &i) in of.iter().enumerate() {
        for g in &meet[at] {
            rows.extend((0..g.len()).step_by(ROW).map(|n| (at, g.as_slice(), n..(n + ROW).min(g.len()))));
        }
        let alone = |j: &usize| !meshes[i].shapes[*j].offsets.is_empty() && !meet[at].iter().any(|g| g.contains(j));
        rows.extend((0..meshes[i].shapes.len()).filter(alone).map(|j| (at, &[][..], j..j + 1)));
    }
    type Turned = Vec<(usize, Vec<(u32, Vec3, Vec3)>)>;
    let made = build::in_parallel(&rows, limits, |(at, together, some)| -> Result<Turned> {
        limits.check("reading expression normals")?;
        let (m, Some(Places { group, count, base })) = (&meshes[of[*at]], &places[*at]) else { return Ok(vec![]) };
        let mut moved = m.positions.clone();
        let put_on = |moved: &mut [Vec3], shape: &Shape, weight: f32| shape.offsets.iter().for_each(|&(i, d, _)| moved[i as usize] += d * weight);
        if together.is_empty() {
            let shape = &m.shapes[some.start];
            put_on(&mut moved, shape, 1.);
            return Ok(vec![(some.start, changed(shape, group, base, &normals(m, group, *count, &moved), 1.))]);
        }
        together[..some.start].iter().for_each(|&j| put_on(&mut moved, &m.shapes[j], m.shapes[j].weight));
        let mut before = (some.start > 0).then(|| normals(m, group, *count, &moved));
        let mut out = vec![];
        for &j in &together[some.clone()] {
            limits.check("reading expression normals")?;
            let shape = &m.shapes[j];
            put_on(&mut moved, shape, shape.weight);
            let new = normals(m, group, *count, &moved);
            out.push((j, changed(shape, group, before.as_deref().unwrap_or(base), &new, shape.weight)));
            before = Some(new);
        }
        Ok(out)
    });
    let made: Vec<(usize, Turned)> = rows.iter().map(|r| r.0).zip(made).map(|(at, turned)| Ok((at, turned?))).collect::<Result<_>>()?;
    for (at, turned) in made {
        for (j, offsets) in turned {
            meshes[of[at]].shapes[j].offsets = offsets;
        }
    }
    Ok(())
}

fn tangents(pos: &[Vec3], nrm: &[Vec3], uv: &[Vec2], idx: &[u32]) -> Vec<Vec4> {
    let mut t = vec![Vec3::ZERO; pos.len()];
    let mut bt = vec![Vec3::ZERO; pos.len()];
    for f in idx.chunks_exact(3) {
        let [a, b, c] = [f[0] as usize, f[1] as usize, f[2] as usize];
        let (e1, e2) = (pos[b] - pos[a], pos[c] - pos[a]);
        let (d1, d2) = (uv[b] - uv[a], uv[c] - uv[a]);
        let det = d1.x * d2.y - d2.x * d1.y;
        if det.abs() < 1e-12 {
            continue;
        }
        let (tt, bb) = ((e1 * d2.y - e2 * d1.y) / det, (e2 * d1.x - e1 * d2.x) / det);
        let area = e1.cross(e2).length();
        for i in [a, b, c] {
            t[i] += tt.normalize_or_zero() * area;
            bt[i] += bb.normalize_or_zero() * area;
        }
    }
    (0..pos.len())
        .map(|i| {
            let n = nrm[i];
            let x = (t[i] - n * n.dot(t[i])).normalize_or(n.try_normalize().unwrap_or(Vec3::Y).any_orthonormal_vector());
            let s = if n.cross(x).dot(bt[i]) < 0.0 { -1.0 } else { 1.0 };
            x.extend(s)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two shapes that both lift one side of a surface: with both on it stands as they leave it together, and does not look back into the
    /// body. One alone is as it always was.
    #[test]
    fn shapes_that_meet_turn_the_surface_once() {
        let lift = |y: f32| Shape { name: "Wide".into(), weight: 1., offsets: vec![(2, Vec3::new(0., y, 0.), Vec3::ZERO)] };
        let turned = |shapes: Vec<Shape>| {
            let mut m = [Mesh { positions: vec![Vec3::ZERO, Vec3::Z, Vec3::X], normals: vec![Vec3::Y; 3], indices: vec![0, 1, 2], shapes, ..Default::default() }];
            shape_normals(&mut m, &[0], &Limits::default()).unwrap();
            m[0].shapes.iter().flat_map(|s| s.offsets.iter().filter(|o| o.0 == 2).map(|o| o.2 * s.weight)).fold(Vec3::Y, |a, n| a + n).normalize()
        };
        let stands = |y: f32| Vec3::Z.cross(Vec3::new(1., y, 0.)).normalize();
        assert!(turned(vec![lift(2.)]).distance(stands(2.)) < 1e-5);
        let mut half = lift(2.);
        half.weight = 0.5;
        for (shapes, y) in [(vec![lift(2.), lift(2.)], 4.), (vec![lift(2.), lift(3.), half], 6.)] {
            let n = turned(shapes);
            assert!(n.distance(stands(y)) < 1e-4, "{n} for {}", stands(y));
        }
    }

    /// Hips and thighs meet: what the ears are worn like is no other for it.
    #[test]
    fn a_shape_that_meets_none_is_as_it_was() {
        let lift = |corner: u32, weight: f32| Shape { name: "Wide".into(), weight, offsets: vec![(corner, Vec3::new(0., 2., 0.), Vec3::ZERO)] };
        let ears = |mut shapes: Vec<Shape>| {
            shapes.push(lift(5, 0.5));
            let far = [Vec3::ZERO, Vec3::Z, Vec3::X].map(|p| p + Vec3::splat(9.));
            let positions = [vec![Vec3::ZERO, Vec3::Z, Vec3::X], far.to_vec()].concat();
            let mut m = [Mesh { positions, normals: vec![Vec3::Y; 6], indices: (0..6).collect(), shapes, ..Default::default() }];
            shape_normals(&mut m, &[0], &Limits::default()).unwrap();
            m[0].shapes.pop().unwrap().offsets
        };
        assert_eq!(ears(vec![lift(2, 1.), lift(2, 1.)]), ears(vec![]));
    }
}

/// Why the mesh its face is on could not be read, in words of the source alone: what the log can say (production 60669 said no more than that).
fn no_face(loader: &Loader, source: &MeshSource) -> &'static str {
    let guid = match source {
        MeshSource::Model { guid, .. } => Some(guid.as_str()),
        MeshSource::Asset(r) => r.guid.as_deref(),
        MeshSource::None => return "Could not read the avatar's face mesh: none is set",
    };
    let Some(guid) = guid else { return "Could not read the avatar's face mesh: it is saved in the scene" };
    let Some(path) = loader.assets.path(guid) else { return "Could not read the avatar's face mesh: its file is not in the project" };
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        _ if !path.is_file() => "Could not read the avatar's face mesh: its file is gone",
        "fbx" | "obj" => "Could not read the avatar's face mesh: its model file was not understood",
        "asset" | "mesh" => "Could not read the avatar's face mesh: its mesh file was not understood",
        "prefab" | "unity" => "Could not read the avatar's face mesh: it is saved in a prefab",
        e if prefab::only_unity_reads(e) => "Could not read the avatar's face mesh: only Unity reads its file",
        _ => "Could not read the avatar's face mesh: its file is of another kind",
    }
}
