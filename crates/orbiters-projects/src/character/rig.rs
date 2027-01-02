use super::*;
use follow::Align;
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
    let (_, _, _, root, go) = roots.into_iter().min().ok_or(Gone)?;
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
                for &b in r.bones.iter().chain([&r.root_bone]) {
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
/// Nearly the vocabulary of the Toolkit's BoneNames, which ReFit uses too; nothing keeps the two the same. Match a whole
/// anatomical name, never a body-part substring in an accessory or end marker.
fn bone(name: &str) -> Option<HumanBone> {
    use HumanBone::*;
    let raw = name.rsplit(':').next()?;
    // (VRoid says of each bone where it is: J_Bip_L_, J_Bip_R_, and J_Bip_C_ in the middle.)
    let raw = raw.strip_prefix("J_Bip_C_").unwrap_or(raw);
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

/// The bones of an MMD model but its hips, by the names those have: 左腕, or 腕.L as Blender's import of one writes it.
fn mmd_bone(name: &str) -> Option<HumanBone> {
    use HumanBone::*;
    let side = |word: char, end: &str| name.strip_prefix(word).or_else(|| name.strip_suffix(end));
    let (part, left) = match (side('左', ".L"), side('右', ".R")) {
        (Some(part), None) => (part, true),
        (None, Some(part)) => (part, false),
        _ => {
            return match name {
                "上半身" => Some(Spine),
                "首" => Some(Neck),
                "頭" => Some(Head),
                _ => None,
            };
        }
    };
    let (l, r) = match part {
        "腕" => (UpperArmL, UpperArmR),
        "ひじ" => (LowerArmL, LowerArmR),
        "手首" => (HandL, HandR),
        "足" => (UpperLegL, UpperLegR),
        "ひざ" => (LowerLegL, LowerLegR),
        "足首" => (FootL, FootR),
        _ => return None,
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
    fields::referenced(v).filter(|r| r.1 == "ArmatureLink").map(|r| r.2)
}

/// What a name has before or after `bone`, where that is a word of its own that says no side: `Tuft` of `TuftHead`, nothing of `EarL`.
fn beside<'a>(name: &'a str, bone: &str) -> Option<&'a str> {
    let more = [name.strip_suffix(bone), name.strip_prefix(bone)].into_iter().flatten().find(|m| without(name, m) == Some(bone))?;
    let mut words = vec![String::new()];
    let mut last = ' ';
    for c in more.chars() {
        if parted(last, c) {
            words.push(String::new());
        }
        if c.is_alphanumeric() {
            words.last_mut()?.extend(c.to_lowercase());
        }
        last = c;
    }
    let side = words.iter().any(|w| matches!(w.as_str(), "l" | "r" | "left" | "right"));
    // (A number alone is which of several it is.)
    (!side && more.chars().any(char::is_alphabetic)).then_some(more)
}

/// `name` without `more` at its start or its end, where that is a whole word of it.
fn without<'a>(name: &'a str, more: &str) -> Option<&'a str> {
    let meet = |a: &str, b: &str| a.chars().next_back().zip(b.chars().next()).is_some_and(|(a, b)| parted(a, b));
    let end = name.strip_suffix(more).filter(|n| meet(n, more));
    end.or_else(|| name.strip_prefix(more).filter(|n| meet(more, n)))
}

/// A word ends between these two.
fn parted(a: char, b: char) -> bool {
    !a.is_alphanumeric() || !b.is_alphanumeric() || (!a.is_uppercase() && b.is_uppercase())
}

/// The figure's bone for this part of the body, or the nearest it has to it.
fn nearest(c: &Character, mut b: HumanBone) -> Option<usize> {
    use HumanBone::*;
    loop {
        if let Some(i) = c.bone(b) {
            return Some(i);
        }
        b = match b {
            UpperChest => Chest,
            Chest => Spine,
            Spine => Hips,
            Neck | ShoulderL | ShoulderR => UpperChest,
            Jaw | EyeL | EyeR => Head,
            ToesL => FootL,
            ToesR => FootR,
            FingerL(..) => HandL,
            FingerR(..) => HandR,
            _ => return None,
        };
    }
}

/// An Armature Link as VRCFury builds it, whatever version of it wrote it: it brings an older one up to date by itself, and what is
/// saved in the project stays as it was.
struct Link {
    target: Option<usize>,
    recursive: bool,
    position: bool,
    rotation: bool,
    scale: bool,
    /// How much larger than its bone it is made; none: found from how large the two are.
    times: Option<f32>,
    tens: bool,
}

impl Link {
    /// `skins`: something elsewhere is skinned to what it moves.
    fn read(v: &Value, c: &Character, rig: &Rig, skins: impl Fn() -> bool) -> Self {
        let on = |k: &str| v.get(k).as_bool() == Some(true);
        let number = |k: &str| v.get(k).as_i64();
        let of = |i: i64| usize::try_from(i).ok().and_then(human);
        let version = number("version").filter(|v| *v >= 0);
        let target = if version.is_some_and(|v| v < 6) {
            let to = v.get("bonePathOnAvatar").str_or("").trim();
            // (Unity writes a list of numbers as one word.)
            let word = v.get("fallbackBones");
            let more = (0..).map_while(|i| i64::from_str_radix(word.str_or("").get(8 * i..8 * i + 8)?, 16).ok().map(|n| i64::from((n as u32).swap_bytes())));
            let mut bones = std::iter::once(number("boneOnAvatar").unwrap_or(0)).chain(more).chain(word.items().iter().filter_map(Value::as_i64)).filter_map(of);
            if to.is_empty() { bones.clone().find_map(|b| c.bone(b)).or_else(|| nearest(c, bones.next()?)) } else { path(&c.skeleton, 0, to) }
        } else {
            let to = v.get("linkTo").items();
            // (What it does not say is as a new one has it: a bone of the figure.)
            let bone = |t: &Value| if t.get("useBone").as_bool().unwrap_or(true) { of(t.get("bone").as_i64().unwrap_or(0)) } else { None };
            let found = to.iter().find_map(|t| {
                let base = if t.get("useBone").as_bool().unwrap_or(true) {
                    c.bone(bone(t)?)?
                } else if on_of(t, "useObj") {
                    *rig.objects.get(&id(t.get("obj")))?
                } else {
                    0
                };
                path(&c.skeleton, base, t.get("offset").str_or(""))
            });
            found.or_else(|| nearest(c, to.iter().filter(|t| t.get("offset").str_or("").trim().is_empty()).find_map(bone)?))
        };
        let factor = v.get("skinRewriteScalingFactor").f32_or(1.);
        let auto = |k: &str| v.get(k).as_bool().unwrap_or(true);
        let Some(version) = version.filter(|v| *v < 7) else {
            let now = version.is_some();
            let times = (!auto("autoScaleFactor")).then_some(factor);
            return Self {
                target,
                recursive: v.get("recursive").as_bool().unwrap_or(true),
                position: now && on("alignPosition"),
                rotation: now && on("alignRotation"),
                scale: now && on("alignScale"),
                times,
                tens: auto("scalingFactorPowersOf10Only"),
            };
        };
        // 0 the skin's own bones, 1 all of its bones, 3 it alone, 4 by itself.
        let mode = if version < 1 { i64::from(!on("useBoneMerging")) } else { number("linkMode").unwrap_or(4) };
        let recursive = match mode {
            3 => false,
            4 => skins(),
            _ => true,
        };
        // 0 by itself, 1 where it is, 2 where the bone is.
        let keep = if version < 3 { if on("keepBoneOffsets") { 1 } else { 2 } } else { number("keepBoneOffsets2").unwrap_or(0) };
        let align = if keep == 0 { recursive } else { keep == 2 };
        let factor = if version < 2 { 1. } else { factor };
        let own = factor > 0. && (version >= 4 || mode == 0);
        let times = if own { Some(factor) } else { (!recursive).then_some(1.) };
        Self { target, recursive, position: align, rotation: align, scale: align, times, tens: !(version < 5 && mode == 1) && auto("scalingFactorPowersOf10Only") }
    }

    fn align(&self, s: &Skeleton, src: usize) -> Align {
        let size = |i: usize| s.world[i].x_axis.length();
        let times = |dst: usize| {
            self.times.unwrap_or_else(|| {
                let times = if self.recursive { size(src) / size(dst) } else { 1. };
                let log = times.log10();
                // (One a little too small is meant to be as large.)
                if self.tens && log.is_finite() { 10f32.powf(if log.rem_euclid(1.) > 0.75 { log.ceil() } else { log.floor() }) } else { times }
            })
        };
        Align { position: self.position, rotation: self.rotation, scale: self.target.filter(|_| self.scale).map(times) }
    }
}

fn on_of(v: &Value, k: &str) -> bool {
    v.get(k).as_bool() == Some(true)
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
    // For the log, when there is no skeleton: where its description came from.
    let mut described = "no Animator and no FBX that could have a description"; // i18n: not shown (the log)
    if let Some(guid) = animator.clone().or(inherited) {
        described = "the model with the description is not in the project"; // i18n: not shown (the log)
        if let Some(file) = loader.assets.path(&guid) {
            described = "no description beside the model nor in Unity's import of it"; // i18n: not shown (the log)
            let meta = prefab::meta_path(&file);
            loader.files.push(meta.clone());
            if let Some(text) = meta.metadata().ok().filter(|m| m.len() <= loader.limits.max_yaml_bytes).and_then(|_| std::fs::read_to_string(meta).ok()) {
                let desc = yaml::parse(&text);
                let model = desc.get("ModelImporter");
                ensure!(animator.is_none() || !matches!(model.get("animationType").as_i64(), Some(0..=2)), "This model is not a humanoid avatar");
                let avatar = if file.extension().is_some_and(|x| x == "asset") && file.metadata().is_ok_and(|m| m.len() <= loader.limits.max_yaml_bytes) {
                    loader.files.push(file.clone());
                    described = "no description in the avatar asset"; // i18n: not shown (the log)
                    std::fs::read_to_string(&file).ok().and_then(|text| yaml::documents(&text).iter().find(|doc| doc.class == 90).map(|d| d.parse()))
                } else if model.at(&["humanDescription", "human"]).items().is_empty() {
                    loader.artifact(&guid, &file, false).and_then(|a| a.object(9000000, 90).ok())
                } else {
                    None
                };
                let human = avatar.as_ref().map_or(&[][..], |v| v.at(&["m_HumanDescription", "m_Human"]).items());
                if !human.is_empty() {
                    described = "described by Unity's import or an avatar asset"; // i18n: not shown (the log)
                } else if !model.at(&["humanDescription", "human"]).items().is_empty() {
                    described = "described beside the model"; // i18n: not shown (the log)
                }
                for pair in human {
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
    let by_name = map.is_empty();
    if by_name {
        c.left_out.push("No humanoid definition found, matched bones by name".into())
    }
    for &i in &candidates {
        if let Some(b) = bone(&s.names[i]) {
            map.entry(b).or_insert(i);
        }
    }
    use HumanBone::*;
    // Only where there are no hips: on another avatar an ornament can have such a name.
    if !map.contains_key(&Hips) {
        for &i in &candidates {
            if let Some(b) = mmd_bone(&s.names[i]) {
                map.entry(b).or_insert(i);
            }
        }
        // The lower half of the body (下半身) mostly hangs beside the upper one: hips are what the upper one hangs from.
        let above = map.get(&Spine).and_then(|&spine| std::iter::successors(s.parent(spine), |&i| s.parent(i)).find(|&i| matches!(s.names[i].as_str(), "センター" | "下半身")));
        if let Some(i) = above {
            map.insert(Hips, i);
        }
    }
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
    let needed = [
        (Hips, "no hips"), // i18n: not shown (the log)
        (Head, "no head"), // i18n: not shown (the log)
        (Spine, "no spine"), // i18n: not shown (the log)
        (UpperArmL, "no left upper arm"), // i18n: not shown (the log)
        (UpperArmR, "no right upper arm"), // i18n: not shown (the log)
        (UpperLegL, "no left upper leg"), // i18n: not shown (the log)
        (UpperLegR, "no right upper leg"), // i18n: not shown (the log)
    ];
    let missing: Vec<_> = needed.into_iter().filter(|(b, _)| !map.contains_key(b)).map(|(_, words)| words).collect();
    if !missing.is_empty() {
        // (60503: nobody could tell from the first words alone what the avatar lacks.)
        let how = if by_name { "bones matched by name only" } else { "bones matched by the description, then by name" }; // i18n: not shown (the log)
        let details = [vec![described, how], missing].concat();
        return Err(orbiters_core::app_log::fault_with("This avatar has no readable humanoid skeleton", details));
    }
    c.humanoid = map.into_iter().collect();
    // The builds take what is switched off as well: VRCFury and Modular Avatar ask for components on inactive objects too, and neither
    // looks at whether one is enabled (`VRCFuryBuilder.cs`, `VFGameObject.cs`; `MergeArmatureHook.cs`, `BoneProxyProcessor.cs`,
    // `ScaleAdjusterPass.cs`). One after another as they stand in the avatar, and what is on first: of two for one thing the first holds.
    let mut built: Vec<_> = components.iter().collect();
    built.sort_by_key(|c| (!c.2, c.1));
    for &&(_, o, enabled, v) in &built {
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
            let (position, rotation) = match v.get("attachmentMode").as_i64() {
                Some(0 | 1) => (true, true),
                Some(3) => (true, false),
                Some(4) => (false, true),
                _ => (false, false),
            };
            merge(c, rig, o, target, false, &str::to_owned, Align { position, rotation, scale: on_of(v, "matchScale").then_some(1.) });
        }
        if let Some(grown) = v.get("m_Scale").vec3().filter(|_| v.entries().iter().any(|(k, _)| k.ends_with("caleProxy"))) {
            rig.grown.entry(o).or_insert(grown.into());
        }
        if enabled && v.at(&["references", "RefIds"])
            .items()
            .iter()
            .any(|entry| entry.at(&["type", "asm"]).str_or("").contains("VRCFury") && entry.at(&["type", "class"]).as_str() != Some("ArmatureLink"))
        {
            c.left_out.push("VRCFury features other than Armature Link use their saved scene appearance".into());
        }
        let ma = v.get("mergeTarget");
        if !ma.is_null() {
            let dest = rig.objects.get(&id(ma.get("targetObject"))).copied().or_else(|| path(&c.skeleton, 0, ma.get("referencePath").as_str().map(|p| if p == "$$$AVATAR_ROOT$$$" { "" } else { p })?));
            let (prefix, suffix) = (v.get("prefix").str_or(""), v.get("suffix").str_or(""));
            let plain = |n: &str| {
                let n = n.strip_prefix(prefix).unwrap_or(n);
                n.strip_suffix(suffix).unwrap_or(n).to_owned()
            };
            merge(c, rig, o, dest, true, &plain, Align::default());
        }
        for link in links(v) {
            let Some(&src) = rig.objects.get(&id(link.get("propBone"))) else {
                c.left_out.push("VRCFury Armature Link without its source".into());
                continue;
            };
            let skins = || {
                let within = |t: &i64| rig.transforms.get(t).is_some_and(|&b| c.skeleton.under(b, src));
                graph.objects.values().any(|obj| {
                    let Obj::Renderer(r) = obj else { return false };
                    rig.objects.get(&r.game_object).is_some_and(|&o| !c.skeleton.under(o, src)) && r.bones.iter().chain([&r.root_bone]).any(within)
                })
            };
            let as_built = Link::read(link, c, rig, skins);
            // What its name has beside the bone's, those under it have too.
            let told = link.get("removeBoneSuffix").str_or("");
            let own = as_built.target.filter(|_| told.trim().is_empty()).and_then(|dst| beside(&c.skeleton.names[src], &c.skeleton.names[dst])).unwrap_or("").to_owned();
            let plain = |n: &str| {
                let less = if own.is_empty() { n.strip_suffix(told).or_else(|| n.strip_prefix(told)) } else { without(n, &own) };
                less.unwrap_or(n).to_owned()
            };
            let align = as_built.align(&c.skeleton, src);
            merge(c, rig, src, as_built.target, as_built.recursive, &plain, align);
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
            merge(c, rig, i, Some(hips), true, &str::to_owned, Align::default());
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

/// `plain`: a bone's name as the figure's has it.
fn merge(c: &mut Character, rig: &mut Rig, src: usize, dst: Option<usize>, recursive: bool, plain: &dyn Fn(&str) -> String, how: Align) {
    let s = &c.skeleton;
    // (Nor what hangs from it by another link already: two that name each other.)
    let Some(dst) = dst.filter(|&x| !s.under(x, src) && !rig.chain(s, x).contains(&src)) else {
        c.left_out.push(format!("Armature target missing for {}", s.names[src]));
        return;
    };
    if rig.target[src] != src {
        c.left_out.push(format!("Armature target missing for {}: it has one", s.names[src]));
        return;
    }
    rig.target[src] = dst;
    let on = |rig: &mut Rig, i: usize, bone: usize| {
        if how != Align::default() {
            rig.places.push((i, follow::Place::On { bone, how }));
        }
    };
    on(rig, src, dst);
    if !recursive {
        return;
    }
    let mut mapped = HashMap::from([(src, dst)]);
    for i in src + 1..s.len() {
        let Some(&p) = mapped.get(&(s.parents[i] as usize)) else { continue };
        // (Another link took it, and all under it.)
        if rig.target[i] != i {
            continue;
        }
        let name = &plain(&s.names[i]);
        // A garment may omit intermediate bones that carry no weights.
        // Never guess between two same-named descendants.
        let direct = s.children(p).find(|&x| s.names[x] == *name && !s.under(x, src));
        let target = direct.or_else(|| {
            let mut candidates = (p + 1..s.len()).filter(|&x| s.names[x] == *name && s.under(x, p) && !s.under(x, src));
            let x = candidates.next()?;
            candidates.next().is_none().then_some(x)
        });
        let target = target.or_else(|| resting(c, name, i, src));
        if let Some(j) = target.filter(|&j| !rig.chain(s, j).contains(&i)) {
            mapped.insert(i, j);
            rig.target[i] = j;
            on(rig, i, j);
        } else if ["ChestUp", "TopFut_L", "TopFut_R", "HeadGRP"].contains(&s.names[i].as_str()) {
            // One the clothing has between two of the figure's (VRCFury passes over the same ones).
            mapped.insert(i, p);
        }
    }
}

/// All that hangs from the first, each after its parent.
fn down(parents: &[i32]) -> Vec<usize> {
    let mut children = vec![vec![]; parents.len()];
    for (i, &p) in parents.iter().enumerate().skip(1) {
        children[p as usize].push(i)
    }
    let (mut order, mut pending) = (vec![], vec![0]);
    while let Some(i) = pending.pop() {
        order.push(i);
        pending.extend(children[i].iter().rev().copied());
    }
    order
}

// Keep accessory children, cloth-only bones and their physics attached to
// the moving body even when they have no namesake on the body. The target
// can come after the garment in the source file, so reorder parents first.
pub(super) fn attach(c: &mut Character, rig: &mut Rig, components: &mut [Component]) -> Result<()> {
    let s = &c.skeleton;
    if rig.target.iter().enumerate().all(|(i, &t)| i == t) && rig.hung.is_empty() && rig.places.is_empty() {
        return Ok(());
    }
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
    // Whatever is said of a link, a ring of them stops no avatar: what hangs in one hangs where its file has it.
    let mut order = down(&parents);
    if order.len() < s.len() {
        c.left_out.push("Armature target missing for some: they hang from each other".into());
        let mut there = vec![false; s.len()];
        order.iter().for_each(|&i| there[i] = true);
        for i in (0..s.len()).filter(|&i| !there[i]) {
            (parents[i], rig.target[i]) = (s.parents[i], i);
            (pos[i], rot[i], scale[i]) = (s.rest_pos[i], s.rest_rot[i], s.rest_scale[i]);
        }
        order = down(&parents);
    }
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
    rig.grown = rig.grown.iter().map(|(&i, &g)| (idx[i], g)).collect();
    rig.active = order.iter().map(|&i| rig.active[i]).collect();
    rig.target = order.iter().map(|&i| idx[rig.target[i]]).collect();
    Ok(())
}
