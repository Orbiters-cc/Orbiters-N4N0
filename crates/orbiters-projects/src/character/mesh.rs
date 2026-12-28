use super::*;
use prefab::{MatSource, MeshSource, Renderer};
use scene::model::ModelMesh;
use std::collections::HashSet;

pub(super) fn read(c: &mut Character, rig: &Rig, g: &Graph, d: &Value, loader: &mut Loader) -> Result<()> {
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
                    renderers.push((o, k, r));
                }
            }
            _ => {}
        }
    }
    renderers.sort_by_key(|&(o, k, _)| (o, k));
    let mut slots = Vec::new();
    let mut total = 0;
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
    c.visemes.resize(visemes.len(), None);
    for (o, k, r) in renderers {
        if lower.contains(&k) {
            continue;
        }
        loader.limits.check("reading avatar meshes")?;
        let source = if r.skinned { &r.mesh } else { filters.get(&r.game_object).copied().unwrap_or(&MeshSource::None) };
        if matches!(source, MeshSource::None) {
            continue;
        }
        let wanted = |i: usize, n: &str| {
            r.blend_weights.get(i).is_some_and(|&w| w != 0.)
                || expression(n)
                || (k == id(eye.get("eyelidsSkinnedMesh")) && lid_indices.contains(&Some(i)))
                || (k == id(d.get("VisemeSkinnedMesh")) && visemes.iter().any(|v| v.as_str() == Some(n)))
        };
        let found = match source {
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
                            let mut header=[0;5];
                            file.read_exact(&mut header).ok()?;
                            if &header==b"%YAML" {
                                loader.files.push(path);
                                return Some(large_mesh::read(file, reference.file_id, loader.limits, wanted).map(Arc::new));
                            }
                        }
                        // Native binary meshes have no YAML expansion. The serialized
                        // fields and file coexist briefly, within the model memory cap.
                        let cap = loader.limits.max_model_memory as u64 / 3;
                        let asset = scene::artifact::Artifact::open(&path, "", cap).ok()?;
                        loader.files.push(path);
                        Some(asset.character_mesh(reference.file_id, loader.limits, wanted).map(Arc::new))
                    })
            }
            _ => None,
        };
        let model = match found.unwrap_or_else(|| build::resolve_mesh(loader, source)) {
            Ok(m) => m,
            Err(e) => {
                if k == id(d.get("VisemeSkinnedMesh")) || k == id(eye.get("eyelidsSkinnedMesh")) {
                    return Err(e).context("Could not read the avatar's face mesh");
                }
                loader.missing.push(format!("{}: {e:#}", c.skeleton.names[o]));
                continue;
            }
        };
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
        skin(c, rig, r, o, &model, &mut m)?;
        for (i, indices) in model.submeshes.iter().enumerate() {
            let slot = r.materials.get(i).or_else(|| r.materials.last()).unwrap_or(&MatSource::None);
            let material = slots.iter().position(|s| s == slot).unwrap_or_else(|| {
                slots.push(slot.clone());
                slots.len() - 1
            });
            m.submeshes.push(Submesh { first: m.indices.len() as u32, count: indices.len() as u32, material });
            m.indices.extend(indices);
        }
        if m.indices.is_empty() {
            continue;
        }
        ensure!(m.indices.iter().all(|&x| (x as usize) < m.positions.len()), "A mesh has a missing vertex");
        let lid_mesh = k == id(eye.get("eyelidsSkinnedMesh"));
        let mouth = k == id(d.get("VisemeSkinnedMesh"));
        for (i, shape) in model.blend_shapes.iter().enumerate() {
            let weight = r.blend_weights.get(i).copied().unwrap_or(shape.default_weight) / 100.;
            let at = Some((c.meshes.len(), m.shapes.len()));
            let mut keep = weight != 0. || expression(&shape.name);
            if lid_mesh {
                for (j, &idx) in lid_indices.iter().enumerate() {
                    if idx == Some(i) {
                        c.eyelids[j] = at;
                        keep = true;
                    }
                }
            }
            if mouth {
                for (j, name) in visemes.iter().enumerate() {
                    if name.as_str() == Some(shape.name.as_str()) {
                        c.visemes[j] = at;
                        keep = true;
                    }
                }
            }
            if !keep {
                continue;
            }
            loader.limits.check("reading facial expressions")?;
            let offsets = offsets(shape, weight, &m);
            m.shapes.push(Shape { name: shape.name.clone(), weight, offsets });
        }
        shape_normals(&mut m, loader.limits)?;
        c.meshes.push(m);
    }
    pictures::read(c, loader, &slots)?;
    for m in &mut c.meshes {
        if m.submeshes.iter().any(|s| c.materials[s.material].normal_picture.is_some()) {
            m.tangents = tangents(&m.positions, &m.normals, &m.uvs, &m.indices);
        }
    }
    Ok(())
}

fn skin(c: &mut Character, rig: &Rig, r: &Renderer, o: usize, model: &ModelMesh, m: &mut Mesh) -> Result<()> {
    let s = &c.skeleton;
    let bind = |i: usize, pose: Mat4| {
        let dest = rig.target[i];
        if dest == i {
            pose
        } else {
            s.world[dest].inverse() * s.world[i] * pose
        }
    };
    let Some(skin) = model.skin.as_ref().filter(|x| r.skinned && !x.bind_poses.is_empty()) else {
        m.skin_bones.push(rig.target[o]);
        m.bind_poses.push(bind(o, Mat4::IDENTITY));
        m.joints.resize(m.positions.len(), [0; 4]);
        m.weights.resize(m.positions.len(), [1., 0., 0., 0.]);
        return Ok(());
    };
    let mut named = HashMap::new();
    for t in &r.bones {
        if let Some(&b) = rig.transforms.get(t) {
            named.insert(&s.names[b], b);
        }
    }
    let mut missing = HashSet::new();
    for (j, pose) in skin.bind_poses.iter().enumerate() {
        let index = r.bones.get(j).and_then(|t| rig.transforms.get(t)).copied();
        let bone = if let Some(n) = skin.names.get(j) {
            index
                .filter(|&b| &s.names[b] == n)
                .or_else(|| named.get(n).copied())
                .or_else(|| s.find(n))
                .or_else(|| index.filter(|_| skin.names.len() == r.bones.len()))
        } else {
            index
        };
        if let Some(b) = bone {
            m.skin_bones.push(rig.target[b]);
            m.bind_poses.push(bind(b, Mat4::from_cols_array(pose)));
        } else {
            missing.insert(j);
            m.skin_bones.push(rig.target[o]);
            m.bind_poses.push(bind(o, Mat4::IDENTITY));
        }
    }
    let mut lost = false;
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
                lost |= missing.contains(&(*j as usize));
            }
        }
        m.joints.push(w.map(|x| x.0));
        m.weights.push(w.map(|x| x.1));
    }
    if lost {
        c.left_out.push(format!("{} has weights on missing bones", m.name));
    }
    Ok(())
}

fn offsets(shape: &scene::model::BlendShape, weight: f32, m: &Mesh) -> Vec<(u32, Vec3, Vec3)> {
    // Interpolate the scene's saved weight between sparse frames. The engine
    // applies the weight itself, so store the equivalent delta at one.
    if shape.frames.is_empty() {
        return vec![];
    }
    let at = if weight == 0. { 100. } else { weight * 100. };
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
                    *delta.entry(v).or_insert(Vec3::ZERO) += Vec3::from(d) * (100. * k / at);
                }
            }
        }
    }
    let mut offsets: Vec<_> = delta.into_iter().map(|(i, d)| (i, d, Vec3::ZERO)).collect();
    offsets.sort_unstable_by_key(|x| x.0);
    offsets
}

// Accumulate face areas across UV seams. A vertex can turn even if it
// does not move, when the other corners of its triangle move.
fn shape_normals(m: &mut Mesh, limits: &Limits) -> Result<()> {
    if m.shapes.is_empty() {
        return Ok(());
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
    drop(groups);
    let normals = |pos: &[Vec3]| {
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
    };
    let base = normals(&m.positions);
    let mut moved = m.positions.clone();
    for shape in &mut m.shapes {
        if shape.offsets.is_empty() {
            continue;
        }
        limits.check("reading expression normals")?;
        moved.copy_from_slice(&m.positions);
        for &(i, d, _) in &shape.offsets {
            moved[i as usize] += d
        }
        let new = normals(&moved);
        let mut changed = Vec::with_capacity(shape.offsets.len());
        let mut offsets = shape.offsets.iter().peekable();
        for (i, &g) in group.iter().enumerate() {
            let dn = new[g] - base[g];
            if let Some(&(_, d, _)) = offsets.next_if(|item| item.0 == i as u32) {
                changed.push((i as u32, d, dn));
            } else if dn.length_squared() > 1e-5 {
                changed.push((i as u32, Vec3::ZERO, dn));
            }
        }
        shape.offsets = changed;
    }
    Ok(())
}

// Keep this vocabulary in step with orbiters-character's face bindings.
// The descriptor supplies its own visemes and eyelids independently.
fn expression(name: &str) -> bool {
    let key: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    matches!(
        key.as_str(),
        "blep"
            | "blink"
            | "blinkl"
            | "blinkleft"
            | "blinkr"
            | "blinkright"
            | "breathing"
            | "breathingbelly"
            | "browdownl"
            | "browdownleft"
            | "browdownr"
            | "browdownright"
            | "browouterupleft"
            | "browouterupright"
            | "browupl"
            | "browupleft"
            | "browupr"
            | "browupright"
            | "cheekpuff"
            | "cheekpuffleft"
            | "cheekpuffright"
            | "earbackl"
            | "earbackr"
            | "eardownl"
            | "eardownr"
            | "earupl"
            | "earupr"
            | "eyeangryboth"
            | "eyeblinkleft"
            | "eyeblinkright"
            | "eyeclose"
            | "eyeclosedleft"
            | "eyeclosedright"
            | "eyeclosel"
            | "eyecloser"
            | "eyesclosed"
            | "eyesqueezeboth"
            | "eyesquintleft"
            | "eyesquintright"
            | "eyeswide"
            | "eyewide"
            | "eyewidel"
            | "eyewideleft"
            | "eyewider"
            | "eyewideright"
            | "fclbrwsorrow"
            | "fcleyeclose"
            | "fcleyeclosel"
            | "fcleyecloser"
            | "fcleyesurprised"
            | "fclmthfun"
            | "frown"
            | "grinl"
            | "grinr"
            | "jawopen"
            | "lidlowl"
            | "lidlowr"
            | "lippucker"
            | "liptrackjawopen"
            | "liptrackpoutpucker"
            | "liptracktongueextend"
            | "mouthfrown"
            | "mouthfrownl"
            | "mouthfrownleft"
            | "mouthfrownr"
            | "mouthfrownright"
            | "mouthopen"
            | "mouthpucker"
            | "mouthsmile"
            | "mouthsmile1"
            | "mouthsmilel"
            | "mouthsmileleft"
            | "mouthsmiler"
            | "mouthsmileright"
            | "nosesnarl"
            | "nosesneer"
            | "nosesneerleft"
            | "nosesneerright"
            | "pupilsbigl"
            | "pupilsbigr"
            | "pupilssmalll"
            | "pupilssmallr"
            | "sad"
            | "smile"
            | "smilel"
            | "smiler"
            | "tongueout"
            | "vrcblink"
            | "vrcblinkleft"
            | "vrcblinkright"
            | "winkl"
            | "winkleft"
            | "winkr"
            | "winkright"
            | "にっこり"
            | "にやり"
            | "びっくり"
            | "ぺろっ"
            | "まばたき"
            | "ウィンク"
            | "ウィンク右"
            | "困る"
    )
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
