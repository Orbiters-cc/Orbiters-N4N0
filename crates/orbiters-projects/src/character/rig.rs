use super::*;
use orbiters_character::skeleton::Skeleton;
use std::collections::{BTreeMap, HashSet};

pub(super) fn hierarchy(s: &Source, g: &Graph, loader: &Loader, prune: bool) -> Result<(Character, Rig)> {
    let limits = loader.limits;
    let mut children = HashMap::<i64, Vec<i64>>::new();
    let mut uploads = HashMap::new();
    let mut transforms = HashMap::new();
    for (&id, obj) in &g.objects {
        match obj {
            Obj::Transform(t) => {
                transforms.insert(t.game_object, id);
                children.entry(t.father).or_default().push(id);
            }
            Obj::Behaviour(b) => {
                if let Some(id) = b.properties.as_deref().and_then(|v| v.get("blueprintId").as_str()) {
                    uploads.insert(b.game_object, id);
                }
            }
            _ => {}
        }
    }
    let mut roots = vec![];
    for (&go, &t) in &transforms {
        let Some(Obj::GameObject(o)) = g.objects.get(&go) else { continue };
        let same = !s.avatar_id.is_empty() && uploads.get(&go) == Some(&s.avatar_id.as_str());
        if !s.avatar_id.is_empty() && !same {
            continue;
        }
        if !same && !s.object.ends_with(&o.name) {
            continue;
        }
        let mut path = o.name.clone();
        let mut at = t;
        for _ in 0..256 {
            let Some(Obj::Transform(node)) = g.objects.get(&at) else { break };
            at = node.father;
            let Some(Obj::Transform(parent)) = g.objects.get(&at) else { break };
            let Some(Obj::GameObject(obj)) = g.objects.get(&parent.game_object) else { break };
            path = format!("{}/{path}", obj.name);
        }
        if same || path == s.object || o.name == s.object {
            roots.push((path != s.object, !o.active, path, t, go));
        }
    }
    let (_, _, _, root, go) = roots.into_iter().min().context("The saved avatar is no longer in this file")?;
    // A standalone tool prefab with no visible mesh is not part of the figure.
    // Keep the entire armature of every visible renderer, including references
    // into other instances. A plain scene bone is never pruned by this pass.
    let mut used = HashSet::new();
    let mut mark = |mut t: i64| {
        while t != 0 && used.insert(t) {
            let Some(Obj::Transform(node)) = g.objects.get(&t) else { break };
            t = node.father;
        }
    };
    for obj in g.objects.values() {
        let Obj::Renderer(r) = obj else { continue };
        if !r.enabled {
            continue;
        }
        let Some(&t) = transforms.get(&r.game_object) else { continue };
        let mut at = t;
        for _ in 0..512 {
            if at == root {
                mark(t);
                for &b in &r.bones {
                    mark(b)
                }
                break;
            }
            let Some(Obj::Transform(node)) = g.objects.get(&at) else { break };
            if !matches!(g.objects.get(&node.game_object),Some(Obj::GameObject(o)) if o.active && !o.editor_only) {
                break;
            }
            at = node.father;
        }
    }
    let mut rig = Rig::default();
    let (mut names, mut parents, mut pos, mut rot, mut scale) = (vec![], vec![], vec![], vec![], vec![]);
    let mut stack = vec![(root, -1i32)];
    while let Some((id, parent)) = stack.pop() {
        let Some(Obj::Transform(t)) = g.objects.get(&id) else { continue };
        let Some(Obj::GameObject(o)) = g.objects.get(&t.game_object) else { continue };
        if prune && t.father == root && loader.instance_roots.contains(&id) && !used.contains(&id) {
            continue;
        }
        if o.editor_only || rig.transforms.contains_key(&id) {
            continue;
        }
        let i = names.len();
        ensure!(i < limits.max_nodes, "Too many bones in this avatar");
        rig.transforms.insert(id, i);
        rig.objects.insert(t.game_object, i);
        rig.active.push(i == 0 || (o.active && rig.active[parent as usize]));
        names.push(o.name.clone());
        parents.push(parent);
        pos.push(if i == 0 { Vec3::ZERO } else { t.position.into() });
        rot.push(if i == 0 { Quat::IDENTITY } else { rotation(t.rotation) });
        scale.push(Vec3::from(t.scale));
        if let Some(kids) = children.get_mut(&id) {
            kids.sort_unstable();
            stack.extend(kids.iter().rev().map(|&kid| (kid, i as i32)));
        }
    }
    ensure!(!names.is_empty(), "The avatar is marked EditorOnly");
    let c = Character {
        name: names[0].clone(),
        avatar_id: uploads.get(&go).copied().unwrap_or("").into(),
        skeleton: Skeleton::new(names, parents, pos, rot, scale),
        ..Default::default()
    };
    rig.target = (0..c.skeleton.len()).collect();
    Ok((c, rig))
}

// Unity's HumanBodyBones order. The upper chest was added after the fingers.
const BONES: &[HumanBone] = {
    use HumanBone::*;
    &[
        Hips, UpperLegL, UpperLegR, LowerLegL, LowerLegR, FootL, FootR, Spine, Chest, Neck, Head, ShoulderL, ShoulderR, UpperArmL, UpperArmR, LowerArmL,
        LowerArmR, HandL, HandR, ToesL, ToesR, EyeL, EyeR, Jaw,
    ]
};
fn human(index: usize) -> Option<HumanBone> {
    match index {
        24..=38 => Some(HumanBone::FingerL((index as u8 - 24) / 3, (index as u8 - 24) % 3)),
        39..=53 => Some(HumanBone::FingerR((index as u8 - 39) / 3, (index as u8 - 39) % 3)),
        54 => Some(HumanBone::UpperChest),
        _ => BONES.get(index).copied(),
    }
}
/// The same vocabulary as the Toolkit's BoneNames and ReFit. Match a whole
/// anatomical name, never a body-part substring in an accessory or end marker.
fn bone(name: &str) -> Option<HumanBone> {
    use HumanBone::*;
    let raw = name.rsplit(':').next()?;
    let mut n: String = raw.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    for prefix in ["jbip", "bip001", "bip01", "mixamorig", "def", "biped", "bip", "ccbase", "valvebipedbip01"] {
        if let Some(rest) = n.strip_prefix(prefix) {
            n = rest.into();
            break;
        }
    }
    let center = match n.as_str() {
        "hips" | "hip" | "pelvis" => Hips,
        "spine" | "waist" | "abdomen" | "spine01" => Spine,
        "chest" | "torso" | "ribcage" | "spine1" | "spine02" => Chest,
        "upperchest" | "chestup" | "upchest" | "chestupper" | "spine2" | "spine03" => UpperChest,
        "neck" | "neck1" | "neck01" => Neck,
        "head" => Head,
        "jaw" | "mandible" => Jaw,
        _ => return sided_bone(&n, name),
    };
    Some(center)
}

fn sided_bone(n: &str, raw: &str) -> Option<HumanBone> {
    for (word, left, prefix) in [
        ("left", true, true),
        ("right", false, true),
        ("left", true, false),
        ("right", false, false),
        ("l", true, false),
        ("r", false, false),
        ("l", true, true),
        ("r", false, true),
    ] {
        if let Some(rest) = if prefix { n.strip_prefix(word) } else { n.strip_suffix(word) } {
            if let Some(b) = limb(rest, raw, left) {
                return Some(b);
            }
        }
    }
    None
}

fn limb(k: &str, raw: &str, left: bool) -> Option<HumanBone> {
    use HumanBone::*;
    let (l, r) = match k {
        "upperarm" | "arm" | "uparm" | "armupper" => (UpperArmL, UpperArmR),
        "lowerarm" | "elbow" | "forearm" | "lowarm" | "armlower" => (LowerArmL, LowerArmR),
        "shoulder" | "clavicle" | "collarbone" => (ShoulderL, ShoulderR),
        "wrist" | "hand" => (HandL, HandR),
        "leg" if raw.to_ascii_lowercase().contains("mixamorig") => (LowerLegL, LowerLegR),
        "upperleg" | "leg" | "thigh" | "upleg" | "legupper" => (UpperLegL, UpperLegR),
        "lowerleg" | "knee" | "calf" | "lowleg" | "shin" | "leglower" => (LowerLegL, LowerLegR),
        "foot" | "ankle" => (FootL, FootR),
        "toe" | "toes" | "toebase" | "ball" => (ToesL, ToesR),
        "eye" | "faceeye" => (EyeL, EyeR),
        _ => {
            let k = k.strip_prefix("hand").unwrap_or(k);
            let k = k.strip_prefix("finger").unwrap_or(k);
            let (f, seg) = [("thumb", 0), ("index", 1), ("point", 1), ("middle", 2), ("ring", 3), ("little", 4), ("pinky", 4), ("pinkie", 4)]
                .into_iter()
                .find_map(|(name, f)| Some((f, k.strip_prefix(name)?)))?;
            let j = match seg {
                "proximal" | "1" | "01" => 0,
                "intermediate" | "2" | "02" => 1,
                "distal" | "3" | "03" => 2,
                _ => return None,
            };
            (FingerL(f, j), FingerR(f, j))
        }
    };
    Some(if left { l } else { r })
}

fn path(s: &Skeleton, mut at: usize, path: &str) -> Option<usize> {
    for part in path.split('/').filter(|x| !x.is_empty()) {
        at = s.children(at).find(|&x| s.names[x] == part)?;
    }
    Some(at)
}
fn links(v: &Value) -> impl Iterator<Item = &Value> {
    v.at(&["references", "RefIds"]).items().iter().filter(|x| x.at(&["type", "class"]).as_str() == Some("ArmatureLink")).map(|x| x.get("data"))
}

pub(super) fn humanoid(c: &mut Character, rig: &mut Rig, components: &[Component], graph: &Graph, descriptor: &Value, loader: &mut Loader) -> Result<()> {
    let s = &c.skeleton;
    let mut clothing = HashSet::new();
    for &(_, o, _, v) in components {
        if o != 0 && (!v.get("mergeTarget").is_null() || !v.get("boneReference").is_null()) {
            clothing.insert(o);
        }
        for link in links(v) {
            if let Some(&j) = rig.objects.get(&id(link.get("propBone"))) {
                if j != 0 {
                    clothing.insert(j);
                }
            }
        }
    }
    // Colliders, props and fitting rigs often repeat anatomical names, even
    // "Hips". Rank by the bones the face/body actually uses, not YAML file ID.
    let mut ranked = vec![0usize; s.len()];
    let mut models = vec![];
    let face = id(descriptor.get("VisemeSkinnedMesh"));
    for (&key, obj) in &graph.objects {
        let Obj::Renderer(r) = obj else { continue };
        if !r.enabled || !rig.objects.get(&r.game_object).is_some_and(|&o| rig.active[o]) {
            continue;
        }
        let score = if key == face { usize::MAX } else { r.bones.len() };
        for &t in &r.bones {
            if let Some(&i) = rig.transforms.get(&t) {
                ranked[i] = ranked[i].max(score);
            }
        }
        let guid = match &r.mesh {
            prefab::MeshSource::Model { guid, .. } => Some(guid),
            prefab::MeshSource::Asset(r) => r.guid.as_ref(),
            _ => None,
        };
        if let Some(guid) = guid {
            models.push((score, guid));
        }
    }
    let body = |i: usize| !clothing.iter().any(|&j| s.under(i, j));
    let mut candidates: Vec<_> = (1..s.len()).filter(|&i| body(i)).collect();
    candidates.sort_by_key(|&i| (std::cmp::Reverse(ranked[i]), !rig.active[i], i));
    let named = |name: &str| candidates.iter().copied().find(|&i| s.names[i] == name);
    let mut map = BTreeMap::new();
    // In a variant of an FBX the Animator is inherited from the import.
    // Its humanoid description lives beside the model, not in the scene.
    let animator = components.iter().find_map(|(_, i, _, v)| (*i == 0).then(|| v.get("m_Avatar").as_ref()?.guid).flatten());
    let inherited = models
        .into_iter()
        .filter(|(_, g)| loader.assets.path(g).is_some_and(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("fbx"))))
        .max()
        .map(|(_, g)| g.clone());
    if let Some(guid) = animator.clone().or(inherited) {
        if let Some(file) = loader.assets.path(&guid) {
            let meta = prefab::meta_path(&file);
            loader.files.push(meta.clone());
            if let Some(text) = meta.metadata().ok().filter(|m| m.len() <= loader.limits.max_yaml_bytes).and_then(|_| std::fs::read_to_string(meta).ok()) {
                let desc = yaml::parse(&text);
                let model = desc.get("ModelImporter");
                ensure!(animator.is_none() || !matches!(model.get("animationType").as_i64(), Some(0..=2)), "This model is not a humanoid avatar");
                let avatar = if file.extension().is_some_and(|x| x == "asset") && file.metadata().is_ok_and(|m| m.len() <= loader.limits.max_yaml_bytes) {
                    loader.files.push(file.clone());
                    std::fs::read_to_string(&file).ok().and_then(|text| yaml::documents(&text).iter().find(|doc| doc.class == 90).map(|d| d.parse()))
                } else if model.at(&["humanDescription", "human"]).items().is_empty() {
                    loader.artifact(&guid, &file, false).and_then(|a| a.object(9000000, 90).ok())
                } else {
                    None
                };
                for pair in avatar.as_ref().into_iter().flat_map(|v| v.at(&["m_HumanDescription", "m_Human"]).items()) {
                    let Some(b) = bone(pair.get("m_HumanName").str_or("")) else { continue };
                    let name = pair.get("m_BoneName").str_or("");
                    if let Some(i) = named(name) {
                        map.insert(b, i);
                    }
                }
                for pair in model.at(&["humanDescription", "human"]).items() {
                    let Some(b) = bone(pair.get("humanName").str_or("")) else { continue };
                    let name = pair.get("boneName").str_or("");
                    if let Some(i) = named(name) {
                        map.insert(b, i);
                    }
                }
            }
        }
    }
    if map.is_empty() {
        c.left_out.push("No humanoid definition found, matched bones by name".into())
    }
    for i in candidates {
        if let Some(b) = bone(&s.names[i]) {
            map.entry(b).or_insert(i);
        }
    }
    use HumanBone::*;
    // A twist or helper can sit between the two known ends of a limb.
    // Use only their common chain, preferring the joint nearest halfway.
    for (a, mid, b) in
        [(UpperArmL, LowerArmL, HandL), (UpperArmR, LowerArmR, HandR), (UpperLegL, LowerLegL, FootL), (UpperLegR, LowerLegR, FootR), (Hips, Spine, Chest)]
    {
        let (Some(&start), Some(&end)) = (map.get(&a), map.get(&b)) else { continue };
        if map.contains_key(&mid) || !s.under(end, start) || start == end {
            continue;
        }
        let mut i = s.parents[end] as usize;
        let mut best = None;
        let mut error = 0.45;
        while i != start {
            let from = s.world_pos(i).distance(s.world_pos(start));
            let to = s.world_pos(i).distance(s.world_pos(end));
            let diff = (from - to).abs() / (from + to);
            if diff < error && !map.values().any(|&v| v == i) {
                best = Some(i);
                error = diff;
            }
            i = s.parents[i] as usize;
        }
        if let Some(i) = best {
            map.insert(mid, i);
        }
    }
    ensure!(
        [Hips, Head, Spine, UpperArmL, UpperArmR, UpperLegL, UpperLegR].iter().all(|b| map.contains_key(b)),
        "This avatar has no readable humanoid skeleton"
    );
    c.humanoid = map.into_iter().collect();
    for &(_, o, enabled, v) in components {
        if !enabled {
            continue;
        }
        if let Some(b) = v.get("boneReference").as_i64() {
            let sub = v.get("subPath").str_or("");
            let target = match (b, sub) {
                (_, "$$AVATAR") => Some(0),
                (55, "") => None,
                (55, _) => path(&c.skeleton, 0, sub),
                _ => human(b as usize).and_then(|b| c.bone(b)).and_then(|base| path(&c.skeleton, base, sub)),
            };
            // MA keeps the proxy aligned in the editor. Its saved world
            // transform includes the chosen keep-position/rotation options.
            // (An older one, and one that says nothing, stays where it was saved.)
            let align = match v.get("attachmentMode").as_i64() {
                Some(0 | 1) => (true, true),
                Some(3) => (true, false),
                Some(4) => (false, true),
                _ => (false, false),
            };
            merge(c, rig, o, target, false, "", "", align);
        }
        if v.at(&["references", "RefIds"])
            .items()
            .iter()
            .any(|entry| entry.at(&["type", "asm"]).str_or("").contains("VRCFury") && entry.at(&["type", "class"]).as_str() != Some("ArmatureLink"))
        {
            c.left_out.push("VRCFury features other than Armature Link use their saved scene appearance".into());
        }
        let ma = v.get("mergeTarget");
        if !ma.is_null() {
            let dest = rig.objects.get(&id(ma.get("targetObject"))).copied().or_else(|| path(&c.skeleton, 0, ma.get("referencePath").as_str()?));
            merge(c, rig, o, dest, true, v.get("prefix").str_or(""), v.get("suffix").str_or(""), (false, false));
        }
        for link in links(v) {
            let Some(&src) = rig.objects.get(&id(link.get("propBone"))) else {
                c.left_out.push("VRCFury Armature Link without its source".into());
                continue;
            };
            let dst = link.get("linkTo").items().iter().find_map(|target| {
                let base = if target.get("useBone").as_bool() == Some(true) {
                    c.bone(human(target.get("bone").as_i64()? as usize)?)?
                } else if target.get("useObj").as_bool() == Some(true) {
                    *rig.objects.get(&id(target.get("obj")))?
                } else {
                    0
                };
                path(&c.skeleton, base, target.get("offset").str_or(""))
            });
            let on = |k: &str| link.get("version").as_i64().is_some_and(|v| v >= 7) && link.get(k).as_bool() == Some(true);
            let align = (on("alignPosition"), on("alignRotation"));
            merge(c, rig, src, dst, link.get("recursive").as_bool().unwrap_or(true), "", link.get("removeBoneSuffix").str_or(""), align);
        }
    }
    // A fitted garment can retain its own small skeleton without an
    // armature-link component. Require both a skinned pelvis and a matching
    // skinned leg or spine, outside the body and all explicit links.
    let hips = c.bone(Hips).unwrap();
    for i in 1..ranked.len() {
        let s = &c.skeleton;
        if ranked[i] == 0
            || rig.target[i] != i
            || s.under(i, hips)
            || s.under(hips, i)
            || bone(&s.names[i]) != Some(Hips)
            || clothing.iter().any(|&j| s.under(i, j))
        {
            continue;
        }
        let matches = (i + 1..s.len()).any(|j| {
            ranked[j] > 0
                && s.under(j, i)
                && matches!(bone(&s.names[j]), Some(UpperLegL | UpperLegR | Spine))
                && s.children(hips).any(|k| s.names[j] == s.names[k])
        });
        if matches {
            merge(c, rig, i, Some(hips), true, "", "", (false, false));
        }
    }
    // What is left with the name of a body part and lies on it goes with it: a sleeve no link names, or the leg one sees when
    // the leg that walks is another. The figure's own bones stay as they are.
    for i in 1..c.skeleton.len() {
        if rig.target[i] != i || c.humanoid.iter().any(|h| h.1 == i) {
            continue;
        }
        let Some(j) = bone(&c.skeleton.names[i]).and_then(|b| c.bone(b)).filter(|&j| together(c, i, j)) else { continue };
        if !rig.chain(&c.skeleton, i).contains(&j) && !rig.chain(&c.skeleton, j).contains(&i) {
            rig.target[i] = j;
        }
    }
    Ok(())
}

impl Rig {
    /// A bone and all it hangs from, once clothing is linked.
    pub(super) fn chain(&self, s: &Skeleton, i: usize) -> Vec<usize> {
        let above = |i: usize| if self.target[i] != i { Some(self.target[i]) } else { self.hung.get(&i).copied().or(s.parent(i)) };
        std::iter::successors(Some(i), |&i| above(i)).take(512).collect()
    }
}

/// Whether two bones lie at the same place at rest, to about a centimetre on a grown figure.
fn together(c: &Character, a: usize, b: usize) -> bool {
    let at = |i: usize| c.skeleton.world_pos(i);
    let (Some(hips), Some(head)) = (c.bone(HumanBone::Hips), c.bone(HumanBone::Head)) else { return false };
    at(a).distance(at(b)) <= at(hips).distance(at(head)) * 0.02
}

/// The figure's bone a piece of clothing `src` was made for, where the two hang from different parents: of that name, or that
/// body part, at the same place. Never one of two.
fn resting(c: &Character, name: &str, i: usize, src: usize) -> Option<usize> {
    let s = &c.skeleton;
    let on = |&x: &usize| !s.under(x, src) && together(c, i, x);
    if let Some(j) = bone(name).and_then(|b| c.bone(b)).filter(on) {
        return Some(j);
    }
    let figure = |x: usize| c.humanoid.iter().any(|h| s.under(x, h.1));
    let mut found = (1..s.len()).filter(|x| s.names[*x] == name && on(x) && figure(*x));
    let j = found.next()?;
    found.next().is_none().then_some(j)
}

fn merge(c: &mut Character, rig: &mut Rig, src: usize, dst: Option<usize>, recursive: bool, prefix: &str, suffix: &str, align: (bool, bool)) {
    let s = &c.skeleton;
    let Some(dst) = dst.filter(|&x| !s.under(x, src)) else {
        c.left_out.push(format!("Armature target missing for {}", s.names[src]));
        return;
    };
    rig.target[src] = dst;
    let mut on = |i: usize, bone: usize| {
        if align.0 || align.1 {
            rig.places.push((i, follow::Place::On { bone, position: align.0, rotation: align.1 }));
        }
    };
    on(src, dst);
    if !recursive {
        return;
    }
    let mut mapped = HashMap::from([(src, dst)]);
    for i in src + 1..s.len() {
        let Some(&p) = mapped.get(&(s.parents[i] as usize)) else { continue };
        let n = s.names[i].strip_prefix(prefix).unwrap_or(&s.names[i]);
        let name = n.strip_suffix(suffix).unwrap_or(n);
        // A garment may omit intermediate bones that carry no weights.
        // Never guess between two same-named descendants.
        let direct = s.children(p).find(|&x| s.names[x] == name && !s.under(x, src));
        let target = direct.or_else(|| {
            let mut candidates = (p + 1..s.len()).filter(|&x| s.names[x] == name && s.under(x, p) && !s.under(x, src));
            let x = candidates.next()?;
            candidates.next().is_none().then_some(x)
        });
        let target = target.or_else(|| resting(c, name, i, src));
        if let Some(j) = target {
            mapped.insert(i, j);
            rig.target[i] = j;
            on(i, j);
        }
    }
}

// Keep accessory children, cloth-only bones and their physics attached to
// the moving body even when they have no namesake on the body. The target
// can come after the garment in the source file, so reorder parents first.
pub(super) fn attach(c: &mut Character, rig: &mut Rig, components: &mut [Component]) -> Result<()> {
    let s = &c.skeleton;
    if rig.target.iter().enumerate().all(|(i, &t)| i == t) && rig.hung.is_empty() && rig.places.is_empty() {
        return Ok(());
    }
    let mut children = vec![vec![]; s.len()];
    let mut parents = s.parents.clone();
    let (mut pos, mut rot, mut scale) = (s.rest_pos.clone(), s.rest_rot.clone(), s.rest_scale.clone());
    let world = follow::placed(s, &rig.places);
    for i in 1..rig.target.len() {
        let j = rig.target[i];
        let j = if i != j { Some(j) } else { rig.hung.get(&i).copied() };
        // (What follows from where it hangs already has its place there too.)
        if let Some(j) = j.or_else(|| rig.places.iter().any(|p| p.0 == i).then(|| s.parents[i] as usize)) {
            let local = world[j].inverse() * world[i];
            if !local.is_finite() || local.determinant().abs() < 1e-12 {
                c.left_out.push(format!("Zero scale at clothing link {}", s.names[i]));
                rig.target[i] = i;
                continue;
            }
            (scale[i], rot[i], pos[i]) = local.to_scale_rotation_translation();
            rot[i] = rot[i].normalize();
            parents[i] = j as i32;
        }
    }
    for (i, &p) in parents.iter().enumerate().skip(1) {
        children[p as usize].push(i)
    }
    let mut order = vec![];
    let mut pending = vec![0];
    while let Some(i) = pending.pop() {
        order.push(i);
        pending.extend(children[i].iter().rev().copied());
    }
    ensure!(order.len() == s.len(), "A clothing link would create a loop in the skeleton");
    let mut idx = vec![0; order.len()];
    for (new, &old) in order.iter().enumerate() {
        idx[old] = new
    }
    c.skeleton = Skeleton::new(
        order.iter().map(|&i| s.names[i].clone()).collect(),
        order.iter().map(|&i| if i == 0 { -1 } else { idx[parents[i] as usize] as i32 }).collect(),
        order.iter().map(|&i| pos[i]).collect(),
        order.iter().map(|&i| rot[i]).collect(),
        order.iter().map(|&i| scale[i]).collect(),
    );
    for i in rig.transforms.values_mut().chain(rig.objects.values_mut()) {
        *i = idx[*i]
    }
    for (_, i) in &mut c.humanoid {
        *i = idx[*i]
    }
    for (_, i, _, _) in components {
        *i = idx[*i]
    }
    rig.active = order.iter().map(|&i| rig.active[i]).collect();
    rig.target = order.iter().map(|&i| idx[rig.target[i]]).collect();
    Ok(())
}
