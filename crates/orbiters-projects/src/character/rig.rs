use super::*;
use orbiters_character::skeleton::Skeleton;
use std::collections::{BTreeMap, HashSet};

pub(super) fn hierarchy(s: &Source, g: &Graph, loader: &Loader) -> Result<(Character, Rig)> {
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
        if t.father == root && loader.instance_roots.contains(&id) && !used.contains(&id) {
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
fn bone(name: &str) -> Option<HumanBone> {
    use HumanBone::*;
    let n = name.to_ascii_lowercase().replace([' ', '.', '_', '-'], "");
    let n = n.strip_prefix("mixamorig:").unwrap_or(&n);
    let (left, k) = if let Some(x) = n.strip_prefix("left").or_else(|| n.strip_suffix('l')) {
        (true, x)
    } else if let Some(x) = n.strip_prefix("right").or_else(|| n.strip_suffix('r')) {
        (false, x)
    } else {
        return Some(match n {
            "hips" | "pelvis" => Hips,
            "spine" => Spine,
            "chest" => Chest,
            "upperchest" => UpperChest,
            "head" => Head,
            "neck" => Neck,
            "jaw" => Jaw,
            _ => return None,
        });
    };
    let (l, r) = match k {
        "upperarm" | "arm" => (UpperArmL, UpperArmR),
        "lowerarm" | "elbow" | "forearm" => (LowerArmL, LowerArmR),
        "shoulder" | "clavicle" => (ShoulderL, ShoulderR),
        "wrist" | "hand" => (HandL, HandR),
        "upperleg" | "leg" | "thigh" => (UpperLegL, UpperLegR),
        "lowerleg" | "knee" | "calf" => (LowerLegL, LowerLegR),
        "foot" | "ankle" => (FootL, FootR),
        "toe" | "toes" => (ToesL, ToesR),
        "eye" => (EyeL, EyeR),
        _ => {
            let digit = ["thumb", "index", "middle", "ring", "little"].iter().position(|x| k.starts_with(x))? as u8;
            let joint = ["proximal", "intermediate", "distal"].iter().position(|x| k.ends_with(x))? as u8;
            (FingerL(digit, joint), FingerR(digit, joint))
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

pub(super) fn humanoid(c: &mut Character, rig: &mut Rig, components: &[Component], loader: &mut Loader) -> Result<()> {
    let s = &c.skeleton;
    let mut clothing = HashSet::new();
    for &(_, o, _, v) in components {
        if o != 0 && !v.get("mergeTarget").is_null() {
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
    let body = |i: usize| !clothing.iter().any(|&j| s.under(i, j));
    let mut map = BTreeMap::new();
    if let Some(guid) = components.iter().find_map(|(_, i, _, v)| (*i == 0).then(|| v.get("m_Avatar").as_ref()?.guid).flatten()) {
        if let Some(file) = loader.assets.path(&guid) {
            let meta = prefab::meta_path(&file);
            loader.files.push(meta.clone());
            if let Ok(text) = std::fs::read_to_string(meta) {
                let desc = yaml::parse(&text);
                let model = desc.get("ModelImporter");
                ensure!(!matches!(model.get("animationType").as_i64(), Some(0..=2)), "This model is not a humanoid avatar");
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
                    if let Some(i) = s.names.iter().enumerate().find_map(|(i, n)| (n == name && body(i)).then_some(i)) {
                        map.insert(b, i);
                    }
                }
                for pair in model.at(&["humanDescription", "human"]).items() {
                    let Some(b) = bone(pair.get("humanName").str_or("")) else { continue };
                    let name = pair.get("boneName").str_or("");
                    if let Some(i) = s.names.iter().enumerate().find_map(|(i, n)| (n == name && body(i)).then_some(i)) {
                        map.insert(b, i);
                    }
                }
            }
        }
    }
    if map.is_empty() {
        c.left_out.push("No humanoid definition found, matched bones by name".into())
    }
    for (i, n) in s.names.iter().enumerate() {
        if let Some(b) = bone(n).filter(|_| body(i)) {
            map.entry(b).or_insert(i);
        }
    }
    use HumanBone::*;
    ensure!(
        [Hips, Head, Spine, UpperArmL, UpperArmR, UpperLegL, UpperLegR].iter().all(|b| map.contains_key(b)),
        "This avatar has no readable humanoid skeleton"
    );
    c.humanoid = map.into_iter().collect();
    for &(_, o, enabled, v) in components {
        if !enabled {
            continue;
        }
        let ma = v.get("mergeTarget");
        if !ma.is_null() {
            let dest = rig.objects.get(&id(ma.get("targetObject"))).copied().or_else(|| path(&c.skeleton, 0, ma.get("referencePath").as_str()?));
            merge(c, rig, o, dest, true, v.get("prefix").str_or(""), v.get("suffix").str_or(""));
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
            merge(c, rig, src, dst, link.get("recursive").as_bool().unwrap_or(true), "", link.get("removeBoneSuffix").str_or(""));
        }
    }
    Ok(())
}

fn merge(c: &mut Character, rig: &mut Rig, src: usize, dst: Option<usize>, recursive: bool, prefix: &str, suffix: &str) {
    let s = &c.skeleton;
    let Some(dst) = dst.filter(|&x| !s.under(x, src)) else {
        c.left_out.push(format!("Armature target missing for {}", s.names[src]));
        return;
    };
    rig.target[src] = dst;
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
        if let Some(j) = target {
            mapped.insert(i, j);
            rig.target[i] = j;
        }
    }
}
