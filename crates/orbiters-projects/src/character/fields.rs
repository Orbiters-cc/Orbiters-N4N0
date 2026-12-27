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
