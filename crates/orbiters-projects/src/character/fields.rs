//! Unity component properties travel through the same instance and alias maps as renderers.
use crate::scene::yaml::{Ref, Value};

pub(crate) fn remap(v: &mut Value, k: &impl Fn(i64) -> i64) {
    match v {
        Value::Map(fields) => {
            if !fields.iter().any(|(key, _)| key == "guid") {
                if let Some((_, id)) = fields.iter_mut().find(|(key, _)| key == "fileID") {
                    if let Some(x) = id.as_i64() {
                        *id = Value::Str(k(x).to_string())
                    }
                    return;
                }
            }
            for (_, v) in fields {
                remap(v, k)
            }
        }
        Value::Seq(items) => {
            for v in items {
                remap(v, k)
            }
        }
        _ => {}
    }
}

pub(crate) fn apply(mut field: &mut Value, path: &str, value: &Value, reference: Option<Ref>) {
    let mut parts = path.split('.');
    while let Some(part) = parts.next() {
        if part == "Array" {
            let Some(selector) = parts.next() else { return };
            let Value::Seq(seq) = field else { return };
            if selector == "size" {
                if let Some(n) = value.as_i64().filter(|n| (0..4096).contains(n)) {
                    seq.resize(n as usize, Value::Null)
                }
                return;
            }
            let Some(slot) =
                selector.strip_prefix("data[").and_then(|x| x.strip_suffix(']')).and_then(|x| x.parse::<usize>().ok()).and_then(|i| seq.get_mut(i))
            else {
                return;
            };
            field = slot;
        } else {
            let Value::Map(entries) = field else { return };
            let Some((_, slot)) = entries.iter_mut().find(|(key, _)| key == part) else { return };
            field = slot;
        }
    }
    if let Some(r) = reference.filter(|r| !r.is_null() || field.as_ref().is_some()) {
        let mut map = vec![("fileID".into(), Value::Str(r.file_id.to_string()))];
        if let Some(g) = r.guid {
            map.push(("guid".into(), Value::Str(g)))
        }
        *field = Value::Map(map);
    } else {
        *field = value.clone()
    }
}

/// On an unpacked avatar the parent chain of a sibling prefab is enough to
/// rule it out without opening it. When a parent is a stripped object, let
/// Unity's instance resolution decide. A variant may itself be the avatar.
pub(crate) fn restrict(source: &super::Source, graph: &super::Graph, instances: &mut Vec<(i64, Value)>) {
    use super::Obj;
    let mut roots = graph.objects.iter().filter_map(|(&id, obj)| {
        let Obj::Transform(t) = obj else { return None };
        if t.father != 0 {
            return None;
        }
        let Obj::GameObject(go) = graph.objects.get(&t.game_object)? else { return None };
        (go.name == source.object).then_some((id, t.game_object))
    });
    let Some((root, go)) = roots.next() else { return };
    if roots.next().is_some() {
        return;
    }
    if !graph.objects.values().any(|obj| {
        matches!(obj,Obj::Behaviour(b)
        if b.game_object==go && b.properties.as_deref().is_some_and(|p|
            if source.avatar_id.is_empty() {!p.get("ViewPosition").is_null()} else {p.get("blueprintId").as_str()==Some(source.avatar_id.as_str())}))
    }) {
        return;
    }
    instances.retain(|(_, pi)| {
        let Some(parent) = pi.at(&["m_Modification", "m_TransformParent"]).as_ref() else { return true };
        let mut at = parent.file_id;
        for _ in 0..512 {
            if at == root {
                return true;
            }
            if at == 0 {
                return false;
            }
            let Some(Obj::Transform(t)) = graph.objects.get(&at) else { return true };
            at = t.father;
        }
        true
    });
}

/// Keep components used by the reader. A tool's undo history can be larger
/// than the figure itself. Its generated meshes are normal renderers.
pub(crate) fn read(doc: &super::yaml::Doc<'_>) -> Option<Box<Value>> {
    for marker in ["mcbInstanceId:", "batchFolder:", "convertAtBuild:"] {
        if doc.mentions(marker) {
            return Some(Box::new(Value::Map(vec![("buildTool".into(), Value::Str(marker.into()))])));
        }
    }
    let relevant = doc.class == 95
        || [
            "blueprintId:",
            "ViewPosition:",
            "integrationType:",
            "bonesAsSpheres:",
            "ArmatureLink",
            "mergeTarget:",
            "boneReference:",
            "TargetTransform:",
            "GlobalWeight:",
            "FreezeToWorld:",
            "VRCFury",
            "bonePathOnAvatar:",
        ]
        .iter()
        .any(|key| doc.mentions(key));
    relevant.then(|| Box::new(doc.parse()))
}
