//! Some generated text meshes have millions of vertex deltas before their
//! channel directory. Read the directory first, then stream the deltas in
//! order. Only the ordinary mesh fields go through the general YAML reader.
use super::*;
use scene::model::ModelMesh;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};

pub(super) fn read(mut file: File, id: i64, limits: &Limits, keep: impl Fn(usize, &str) -> bool) -> Result<ModelMesh> {
    let len = file.metadata()?.len();
    ensure!(len <= limits.max_model_memory as u64, "Avatar mesh is too large");
    let cap = limits.max_yaml_bytes.min(64 << 20);
    file.rewind()?;
    let mut head = vec![0; len.min(cap).min(1 << 20) as usize];
    file.read_exact(&mut head)?;
    let prefix = "\n    vertices:";
    let pos = String::from_utf8_lossy(&head).find(prefix).context("No shape vertices")? + prefix.len();
    head.truncate(pos);
    let at = len.saturating_sub(cap).max(pos as u64);
    file.seek(SeekFrom::Start(at))?;
    let mut tail = Vec::new();
    file.by_ref().take(len - at).read_to_end(&mut tail)?;
    let offset = std::str::from_utf8(&tail)?.find("\n    shapes:").context("No shape directory")?;
    let end = at + offset as u64;
    ensure!(pos as u64 + len - end + 3 <= limits.max_yaml_bytes, "Mesh fields too large");
    head.extend_from_slice(b" []");
    head.extend_from_slice(&tail[offset..]);
    drop(tail);
    let text = String::from_utf8(head)?;
    let docs = yaml::documents(&text);
    let doc = docs.iter().find(|d| d.class == 43 && d.id == id).context("Missing mesh")?;
    let fields = doc.parse();
    drop(text);
    let mut model = scene::mesh_asset::parse_selected(&fields, &|_, _| None, |_, _| false)?;
    let shapes = fields.get("m_Shapes");
    let frames = shapes.get("shapes").items();
    let weights = shapes.get("fullWeights").items();
    let mut ranges = vec![];
    let number = |v: &Value, key: &str| -> Result<usize> { Ok(usize::try_from(v.get(key).as_i64().context("Missing shape index")?)?) };
    for (i, ch) in shapes.get("channels").items().iter().enumerate() {
        if !keep(i, &model.blend_shapes[i].name) {
            continue;
        }
        let a = number(ch, "frameIndex")?;
        let b = a.saturating_add(number(ch, "frameCount")?);
        ensure!(b <= frames.len() && ranges.len() + b - a <= frames.len(), "Invalid shape frames");
        for (f, frame) in frames.iter().enumerate().take(b).skip(a) {
            let from = number(frame, "firstVertex")?;
            let to = from.saturating_add(number(frame, "vertexCount")?);
            ensure!(to as u64 <= len / 16, "Invalid shape size");
            let list = &mut model.blend_shapes[i].frames;
            ranges.push((from, to, i, list.len()));
            list.push((weights.get(f).map_or(100., |v| v.f32_or(100.)), vec![]));
        }
    }
    drop(fields);
    ranges.sort_unstable();
    file.seek(SeekFrom::Start(pos as u64))?;
    let mut data = BufReader::with_capacity(1 << 20, file.take(end - pos as u64));
    let mut row = Vec::new();
    let mut count = 0;
    for (from, to, i, f) in ranges {
        ensure!(count <= from, "Overlapping shape frames");
        let out = &mut model.blend_shapes[i].frames[f].1;
        let mut delta = None;
        while count < to {
            row.clear();
            ensure!(data.by_ref().take(4096).read_until(b'\n', &mut row)? > 0 && row.len() < 4096, "Truncated mesh delta");
            if let Some(index) = row.strip_prefix(b"      index: ") {
                if count >= from {
                    let idx = std::str::from_utf8(index)?.trim().parse::<u32>()?;
                    ensure!((idx as usize) < model.positions.len(), "Invalid shape vertex");
                    out.push((idx, delta.take().context("Missing mesh delta")?));
                }
                count += 1;
                if count % 8192 == 0 {
                    limits.check("reading mesh deltas")?;
                }
            } else if count >= from {
                if let Some(v) = row.strip_prefix(b"    - vertex: ") {
                    let mut xyz = [0.; 3];
                    let mut items = std::str::from_utf8(v)?.trim().trim_matches(['{', '}']).split(',');
                    for x in &mut xyz {
                        *x = items.next().and_then(|v| v.split_once(':')).context("Invalid mesh delta")?.1.trim().parse::<f32>()?;
                    }
                    delta = Some(xyz);
                }
            }
        }
    }
    Ok(model)
}
