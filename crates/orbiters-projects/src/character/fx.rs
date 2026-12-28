//! Read only stable, constant on/off bindings from ordinary FX layers.
//! Blend trees, timed transitions and behaviour-driven layers stay as saved.
use super::*;
use std::collections::HashSet;

fn asset(loader: &mut Loader, reference: &Value) -> Result<String> {
    loader.limits.check("reading expression defaults")?;
    let guid = reference.get("guid").as_str().context("missing FX asset")?;
    let path = loader.assets.path(guid).context("missing FX asset")?;
    ensure!(path.metadata()?.len() <= loader.limits.max_yaml_bytes, "FX asset is too large");
    loader.files.push(path.clone());
    Ok(std::fs::read_to_string(path)?)
}

fn condition(c: &Value, params: &HashMap<String, f32>) -> Option<bool> {
    let x = *params.get(c.get("m_ConditionEvent").as_str()?)?;
    let t = c.get("m_EventTreshold").f32_or(0.);
    Some(match c.get("m_ConditionMode").as_i64()? {
        1 => x != 0.,
        2 => x == 0.,
        3 => x > t,
        4 => x < t,
        6 => x == t,
        7 => x != t,
        _ => return None,
    })
}

fn motion<'a>(layer: &Value, docs: &'a HashMap<i64, Value>, params: &HashMap<String, f32>) -> Option<&'a Value> {
    let sm = docs.get(&id(layer.get("m_StateMachine")))?;
    if ["m_EntryTransitions", "m_AnyStateTransitions", "m_StateMachineBehaviours"].iter().any(|k| !sm.get(k).items().is_empty()) {
        return None;
    }
    let mut state = id(sm.get("m_DefaultState"));
    let mut seen = HashSet::new();
    while seen.insert(state) && seen.len() <= 16 {
        let v = docs.get(&state)?;
        if !v.get("m_StateMachineBehaviours").items().is_empty() {
            return None;
        }
        let mut next = None;
        for r in v.get("m_Transitions").items() {
            let tr = docs.get(&id(r))?;
            if tr.get("m_Mute").as_bool() == Some(true) {
                continue;
            }
            let conditions = tr.get("m_Conditions").items();
            if conditions.is_empty() || tr.get("m_HasExitTime").as_bool() == Some(true) {
                return None;
            }
            let mut yes = true;
            for x in conditions {
                yes &= condition(x, params)?
            }
            if yes {
                if next.is_some() {
                    return None;
                }
                next = Some(id(tr.get("m_DstState")));
            }
        }
        let Some(n) = next else { return Some(v.get("m_Motion")) };
        state = n;
    }
    None
}

fn evaluate(d: &Value, reference: &Value, loader: &mut Loader) -> Result<(HashMap<(String, i64), bool>, usize)> {
    let text = asset(loader, reference)?;
    let mut docs = HashMap::new();
    for doc in yaml::documents(&text) {
        loader.limits.check("reading FX layers")?;
        if matches!(doc.class, 91 | 1101 | 1102 | 1107) {
            docs.insert(doc.id, doc.parse());
        }
    }
    let controller = docs.get(&id(reference)).context("missing FX controller")?;
    let mut params = HashMap::new();
    for p in controller.get("m_AnimatorParameters").items() {
        let key = match p.get("m_Type").as_i64() {
            Some(1) => "m_DefaultFloat",
            Some(3) => "m_DefaultInt",
            Some(4) => "m_DefaultBool",
            _ => continue,
        };
        if let Some(value) = p.get(key).as_f32() {
            params.insert(p.get("m_Name").str_or("").to_owned(), value);
        }
    }
    let expressions = d.get("expressionParameters");
    if id(expressions) != 0 {
        let data = asset(loader, expressions)?;
        let parameters = yaml::documents(&data).into_iter().find(|doc| doc.id == id(expressions)).context("missing expression parameters")?.parse();
        for p in parameters.get("parameters").items() {
            params.insert(p.get("name").str_or("").to_owned(), p.get("defaultValue").f32_or(0.));
        }
    }
    let mut toggles = HashMap::new();
    let mut skipped = 0;
    for (i, layer) in controller.get("m_AnimatorLayers").items().iter().enumerate() {
        if i != 0 && layer.get("m_DefaultWeight").as_f32() == Some(0.) {
            continue;
        }
        if i > 128 || id(layer.get("m_Mask")) != 0 || layer.get("m_BlendingMode").as_i64().unwrap_or(0) != 0 {
            skipped += 1;
            continue;
        }
        let Some(clip) = motion(layer, &docs, &params) else {
            skipped += 1;
            continue;
        };
        if id(clip) == 0 {
            continue;
        }
        let Ok(text) = asset(loader, clip) else {
            skipped += 1;
            continue;
        };
        let Some(doc) = yaml::documents(&text).into_iter().find(|doc| doc.id == id(clip) && doc.class == 74) else {
            skipped += 1;
            continue;
        };
        let clip = doc.parse();
        for binding in clip.get("m_FloatCurves").items() {
            let class = binding.get("classID").as_i64().unwrap_or(0);
            if !matches!((class, binding.get("attribute").str_or("")), (1, "m_IsActive") | (23 | 137, "m_Enabled")) {
                continue;
            }
            let keys = binding.at(&["curve", "m_Curve"]).items();
            let Some(first) = keys.first().and_then(|v| v.get("value").as_f32()) else { continue };
            if !keys.iter().all(|v| v.get("value").as_f32() == Some(first)) {
                skipped += 1;
                continue;
            }
            toggles.insert((binding.get("path").str_or("").to_owned(), class), first > 0.5);
        }
    }
    Ok((toggles, skipped))
}

// An upload action changes the saved rest state before FX evaluates.
// Follow only action IDs owned by the active feature, not stale serialized
// entries or actions belonging to a different menu state.
fn upload_visibility(graph: &mut Graph, rig: &Rig) {
    let mut changes = vec![];
    for (&key, obj) in &graph.objects {
        let Obj::Behaviour(b) = obj else { continue };
        if !b.enabled || !rig.objects.contains_key(&b.game_object) {
            continue;
        }
        let Some(v) = b.properties.as_deref() else { continue };
        let Some(root) = v.at(&["content", "rid"]).as_i64() else { continue };
        let refs = v.at(&["references", "RefIds"]).items();
        let entry = |rid| refs.iter().find(|r| r.get("rid").as_i64() == Some(rid) && r.at(&["type", "asm"]).str_or("").contains("VRCFury"));
        let Some(feature) = entry(root) else { continue };
        let data = feature.get("data");
        let (state, on) = match feature.at(&["type", "class"]).str_or("") {
            "ApplyDuringUpload" => (data.get("action"), true),
            "Toggle"
                if !["slider", "securityEnabled", "separateLocal", "enableExclusiveTag", "exclusiveOffState"]
                    .iter()
                    .any(|k| data.get(k).as_bool() == Some(true)) =>
            {
                (data.get("state"), data.get("defaultOn").as_bool().unwrap_or(false))
            }
            _ => continue,
        };
        for action in state.get("actions").items() {
            let Some(item) = action.get("rid").as_i64().and_then(entry) else { continue };
            if item.at(&["type", "class"]).as_str() != Some("ObjectToggleAction") {
                continue;
            }
            let a = item.get("data");
            if ["desktopActive", "androidActive", "localOnly", "remoteOnly"].iter().any(|k| a.get(k).as_bool() == Some(true)) {
                continue;
            }
            let target = id(a.get("obj"));
            if !rig.objects.get(&target).is_some_and(|&o| o != 0) {
                continue;
            }
            let Some(Obj::GameObject(node)) = graph.objects.get(&target) else { continue };
            let active = match a.get("mode").as_i64() {
                Some(0) => true,
                Some(1) => false,
                Some(2) => !node.active,
                _ => continue,
            };
            changes.push((key, target, active == on));
        }
    }
    changes.sort_by_key(|&(key, _, _)| key);
    for (_, target, active) in changes {
        if let Some(Obj::GameObject(node)) = graph.objects.get_mut(&target) {
            node.active = active;
        }
    }
}

pub(super) fn apply(c: &mut Character, rig: &Rig, graph: &mut Graph, d: &Value, loader: &mut Loader) -> Result<()> {
    upload_visibility(graph, rig);
    let Some(layer) = d
        .get("baseAnimationLayers")
        .items()
        .iter()
        .find(|layer| layer.get("type").as_i64() == Some(5) && id(layer.get("animatorController")) != 0 && layer.get("isDefault").as_bool() != Some(true))
    else {
        return Ok(());
    };
    let Ok((toggles, skipped)) = evaluate(d, layer.get("animatorController"), loader) else {
        loader.limits.check("reading FX defaults")?;
        c.left_out.push("FX controller unavailable, using saved scene visibility".into());
        return Ok(());
    };
    if skipped > 0 {
        c.left_out.push("Complex FX layers use saved scene visibility".into());
    }
    if toggles.is_empty() {
        return Ok(());
    }
    let mut values = HashMap::new();
    for ((path, class), active) in toggles {
        let mut at = Some(0);
        for name in path.split('/').filter(|x| !x.is_empty()) {
            at = at.and_then(|i| {
                let mut candidates = c.skeleton.children(i).filter(|&j| c.skeleton.names[j] == name);
                let found = candidates.next()?;
                candidates.next().is_none().then_some(found)
            });
        }
        if let Some(o) = at {
            values.insert((o, class), active);
        }
    }
    for obj in graph.objects.values_mut() {
        if let Obj::Renderer(r) = obj {
            if let Some(&o) = rig.objects.get(&r.game_object) {
                if let Some(&v) = values.get(&(o, if r.skinned { 137 } else { 23 })) {
                    r.enabled = v;
                }
            }
        }
    }
    for (go, &o) in &rig.objects {
        if let (Some(Obj::GameObject(node)), Some(&active)) = (graph.objects.get_mut(go), values.get(&(o, 1))) {
            node.active = active;
        }
    }
    Ok(())
}
