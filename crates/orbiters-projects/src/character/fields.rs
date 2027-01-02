//! Unity component properties travel through the same instance and alias maps as renderers.
use crate::scene::yaml::{Instance, Ref, Value};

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

/// What a component refers to by a number (`[SerializeReference]`): its class' name and its fields, by that number. Before Unity 2021
/// each was under its own number, in hexadecimal.
pub(crate) fn referenced(v: &Value) -> impl Iterator<Item = (i64, &str, &Value)> {
    let all = v.get("references");
    let now = all.get("RefIds").items().iter().map(|r| (r.get("rid").as_i64().unwrap_or(0), r));
    let before = all.entries().iter().filter_map(|(k, r)| Some((i64::from_str_radix(k, 16).ok()?, r)));
    now.chain(before).map(|(id, r)| (id, r.at(&["type", "class"]).str_or(""), r.get("data")))
}

/// The fields of the one with this number.
fn data_of(v: &mut Value, id: i64) -> Option<&mut Value> {
    let Value::Map(all) = v else { return None };
    let Value::Map(all) = &mut all.iter_mut().find(|(k, _)| k == "references")?.1 else { return None };
    let at = all.iter().position(|(k, r)| k == "RefIds" || !r.get("data").is_null() && i64::from_str_radix(k, 16) == Ok(id))?;
    let mut found = &mut all[at].1;
    if let Value::Seq(list) = found {
        found = list.iter_mut().find(|r| r.get("rid").as_i64() == Some(id))?;
    }
    let Value::Map(found) = found else { return None };
    found.iter_mut().find(|(k, _)| k == "data").map(|(_, v)| v)
}

pub(crate) fn apply(mut field: &mut Value, mut path: &str, value: &Value, reference: Option<Ref>) {
    // A scene keeps what it changed of a prefab's reference under the reference's own number. What an older version wrote may lack the
    // field: a newer one wrote it there when it brought the component up to date.
    let mut grows = false;
    if let Some((number, rest)) = path.strip_prefix("managedReferences[").and_then(|p| p.split_once("].")) {
        let Some(data) = number.parse().ok().and_then(|id| data_of(field, id)) else { return };
        (field, path, grows) = (data, rest, true);
    }
    let mut parts = path.split('.');
    while let Some(part) = parts.next() {
        if part == "Array" {
            let Some(selector) = parts.next() else { return };
            if grows && matches!(field, Value::Null | Value::Str(_)) {
                *field = Value::Seq(vec![]);
            }
            let Value::Seq(seq) = field else { return };
            if selector == "size" {
                if let Some(n) = value.as_i64().filter(|n| (0..4096).contains(n)) {
                    seq.resize(n as usize, Value::Null)
                }
                return;
            }
            let Some(i) = selector.strip_prefix("data[").and_then(|x| x.strip_suffix(']')).and_then(|x| x.parse::<usize>().ok()) else { return };
            if grows && i < 64 && seq.len() <= i {
                seq.resize(i + 1, Value::Null);
            }
            let Some(slot) = seq.get_mut(i) else { return };
            field = slot;
        } else {
            if grows && field.is_null() {
                *field = Value::Map(vec![]);
            }
            let Value::Map(entries) = field else { return };
            let at = entries.iter().position(|(key, _)| key == part);
            if at.is_none() && grows {
                entries.push((part.into(), Value::Null));
            }
            let Some(at) = at.or(grows.then(|| entries.len() - 1)) else { return };
            field = &mut entries[at].1;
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
pub(crate) fn restrict(source: &super::Source, graph: &super::Graph, instances: &mut Vec<(i64, Instance)>) {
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
        let Some(parent) = pi.fields.at(&["m_Modification", "m_TransformParent"]).as_ref() else { return true };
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
    if let Some(marker) = build_tool(doc) {
        return Some(Box::new(Value::Map(vec![("buildTool".into(), Value::Str(marker.into()))])));
    }
    relevant(doc).then(|| Box::new(doc.parse()))
}

/// What says which components are kept, wherever it is in one.
pub(crate) const BUILD_TOOLS: [&str; 3] = ["mcbInstanceId:", "batchFolder:", "convertAtBuild:"];
pub(crate) const RELEVANT: [&str; 20] = [
    "blueprintId:",
    "ViewPosition:",
    "integrationType:",
    "bonesAsSpheres:",
    "ArmatureLink",
    "caleProxy:",
    "mergeTarget:",
    "boneReference:",
    "TargetTransform:",
    "GlobalWeight:",
    "FreezeToWorld:",
    "VRCFury",
    "bonePathOnAvatar:",
    "pathMode:",
    "menuToAppend:",
    "MenuSource:",
    "m_inverted:",
    "m_shapes:",
    "LocalBlendshape:",
    "ReferenceMesh:",
];

fn build_tool(doc: &super::yaml::Doc<'_>) -> Option<&'static str> {
    BUILD_TOOLS.into_iter().find(|marker| doc.mentions(marker))
}

/// Whether [`read`] keeps all of its fields.
pub(crate) fn kept_whole(doc: &super::yaml::Doc<'_>) -> bool {
    build_tool(doc).is_none() && relevant(doc)
}

fn relevant(doc: &super::yaml::Doc<'_>) -> bool {
    doc.class == 95 || RELEVANT.iter().any(|key| doc.mentions(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::yaml;

    /// A prefab's link was written by an older version; the scene has what the newer one made of it, fields the prefab has not among it.
    #[test]
    fn a_scene_changes_what_a_prefab_refers_to() {
        let mut v = yaml::parse("references:\n  version: 2\n  RefIds:\n  - rid: 7\n    type: {class: Other}\n    data:\n      version: 1\n  - rid: 42\n    type: {class: ArmatureLink}\n    data:\n      version: 5\n      propBone: {fileID: 1}\n");
        let to = |v: &mut Value, path: &str, value: &str| apply(v, &format!("managedReferences[42].{path}"), &Value::Str(value.into()), Some(Ref::default()));
        to(&mut v, "version", "7");
        to(&mut v, "linkTo.Array.size", "1");
        to(&mut v, "linkTo.Array.data[0].offset", "Hips/Ear");
        let all = v.at(&["references", "RefIds"]).items();
        let link = all[1].get("data");
        assert_eq!(link.get("version").as_i64(), Some(7));
        assert_eq!(link.get("linkTo").items().first().and_then(|t| t.get("offset").as_str()), Some("Hips/Ear"));
        assert_eq!(all[0].get("data").get("version").as_i64(), Some(1));
    }
}
