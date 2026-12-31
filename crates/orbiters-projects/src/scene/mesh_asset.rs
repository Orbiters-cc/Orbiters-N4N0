//! Meshes saved as Unity assets (`.asset`, class 43): what avatar tools write when they edit a mesh (a body with
//! parts deleted, merged clothing). Already in Unity's space and winding. Vertex data is one hex blob of streams, each
//! stream's channels interleaved (position, normal, UV0, bone weights and indices as Unity 2019 and newer lay them
//! out); indices another, 16 or 32 bits; bind poses and blend shapes as YAML.

use super::model::{BlendShape, ModelMesh, Skin};
use super::yaml::{self, Value};
use super::Limits;
use anyhow::{bail, ensure, Context as _};
use orbiters_i18n::tr;
use std::path::Path;

pub fn read(path: &Path, file_id: i64, limits: &Limits, meshes: &mut super::Meshes) -> anyhow::Result<ModelMesh> {
    let size = std::fs::metadata(path)?.len();
    ensure!(size <= limits.max_scene_bytes, "{} MB", size >> 20);
    if !limits.holds(size) {
        // One mesh of a scene can be all that is wanted of hundreds of megabytes. (None: in Unity's binary format, below.)
        if let Some((body, whole)) = meshes.text(path, file_id, limits)? {
            ensure!(whole, "{} MB", size >> 20);
            return parse(&yaml::Doc { class: 43, id: file_id, stripped: false, body: &body }.parse());
        }
    }
    ensure!(size <= limits.max_yaml_bytes, "{} MB", size >> 20);
    let bytes = std::fs::read(path)?;
    if super::serialized::is_serialized(&bytes) {
        // Saved in Unity's binary format (a tool's generated mesh).
        let (class, v) = super::serialized::object(&bytes, file_id, 43)?;
        ensure!(class == 43, "{}", tr("the object is not a mesh"));
        return parse(&v);
    }
    let text = String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("{}", tr("neither Unity text nor Unity's binary format")))?;
    ensure!(yaml::is_text(&text), "{}", tr("not a Unity asset"));
    let docs = yaml::documents(&text);
    let doc = docs.iter().find(|d| d.class == 43 && d.id == file_id).or_else(|| docs.iter().find(|d| d.class == 43)).with_context(|| tr("no mesh in it"))?;
    parse(&doc.parse())
}

fn hex(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let v = |c: u8| match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    };
    b.chunks_exact(2).map(|p| v(p[0]) << 4 | v(p[1])).collect()
}

/// Bytes of one component of Unity's `VertexAttributeFormat`.
fn format_size(format: i64) -> usize {
    match format {
        0 | 10 | 11 => 4,
        1 | 4 | 5 | 8 | 9 => 2,
        _ => 1,
    }
}

fn component(data: &[u8], at: usize, format: i64) -> f32 {
    let get = |n: usize| data.get(at..at + n);
    match format {
        0 => get(4).map_or(0.0, |b| f32::from_le_bytes(b.try_into().unwrap())),
        1 => get(2).map_or(0.0, |b| half(u16::from_le_bytes(b.try_into().unwrap()))),
        2 => get(1).map_or(0.0, |b| b[0] as f32 / 255.0),
        3 => get(1).map_or(0.0, |b| (b[0] as i8 as f32 / 127.0).max(-1.0)),
        4 => get(2).map_or(0.0, |b| u16::from_le_bytes(b.try_into().unwrap()) as f32 / 65535.0),
        5 => get(2).map_or(0.0, |b| (i16::from_le_bytes(b.try_into().unwrap()) as f32 / 32767.0).max(-1.0)),
        6 => get(1).map_or(0.0, |b| b[0] as f32),
        7 => get(1).map_or(0.0, |b| b[0] as i8 as f32),
        8 => get(2).map_or(0.0, |b| u16::from_le_bytes(b.try_into().unwrap()) as f32),
        9 => get(2).map_or(0.0, |b| i16::from_le_bytes(b.try_into().unwrap()) as f32),
        10 => get(4).map_or(0.0, |b| u32::from_le_bytes(b.try_into().unwrap()) as f32),
        11 => get(4).map_or(0.0, |b| i32::from_le_bytes(b.try_into().unwrap()) as f32),
        _ => 0.0,
    }
}

fn half(h: u16) -> f32 {
    let s = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = (h >> 10) & 0x1f;
    let m = (h & 0x3ff) as f32;
    s * match e {
        0 => m * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15),
    }
}

pub fn parse(m: &Value) -> anyhow::Result<ModelMesh> {
    let shapes = match m.get("m_Shapes").get("vertices") {
        Value::Bytes(b) => b.as_slice(),
        _ => &[],
    };
    parse_selected(m, &|at, len| shapes.get(at..at.checked_add(len)?).map(Into::into), |_, _| true)
}

/// Binary avatar meshes can carry hundreds of MB of face tracking deltas.
/// Only materialize the channels a figure actually uses, preserving their indices.
/// `corners`: so many bytes of the shapes' corners from there on, where they are plain bytes.
#[allow(clippy::type_complexity)]
pub(crate) fn parse_selected<'a>(m: &Value, corners: &dyn Fn(usize, usize) -> Option<std::borrow::Cow<'a, [u8]>>, keep: impl Fn(usize, &str) -> bool) -> anyhow::Result<ModelMesh> {
    let vd = m.get("m_VertexData");
    let count = vd.get("m_VertexCount").as_i64().unwrap_or(0).max(0) as usize;
    ensure!(count <= 4_000_000, "{}", tr!("{count} vertices", count = count));
    let data = match (vd.get("_typelessdata"), vd.get("m_DataSize")) {
        (Value::Str(h), _) => hex(h),
        (_, Value::Bytes(b)) => b.clone(),
        _ => Vec::new(),
    };
    // Unity's channels: a stream of 0 to 3, an offset in its vertex of under 256 bytes, a format of 0 to 11 and 0 to 4
    // components. A channel outside that (a damaged file) is left out: its stream once sized a list of that many
    // streams (an allocation that ended the app) and a negative one indexed past it.
    let channels: Vec<(i64, i64, i64, i64)> = vd
        .get("m_Channels")
        .items()
        .iter()
        .map(|c| {
            let field = |k: &str, range: std::ops::RangeInclusive<i64>| c.get(k).as_i64().filter(|v| range.contains(v));
            let dimension = c.get("dimension").as_i64().map(|d| d & 0xf);
            match (field("stream", 0..=3), field("offset", 0..=255), field("format", 0..=11), dimension) {
                (Some(s), Some(o), Some(f), Some(d)) => (s, o, f, d),
                _ => (0, 0, 0, 0),
            }
        })
        .collect();
    if channels.is_empty() || data.is_empty() {
        bail!("{}", tr("its vertices are not saved in it (an older Unity's format)"));
    }
    // Each stream's stride, and where it starts (after the previous, aligned to 16 bytes).
    let streams = channels.iter().map(|c| c.0).max().unwrap_or(0) as usize + 1;
    let mut stride = vec![0usize; streams];
    for &(s, off, fmt, dim) in &channels {
        if dim > 0 {
            stride[s as usize] = stride[s as usize].max(off as usize + format_size(fmt) * dim as usize);
        }
    }
    let mut start = vec![0usize; streams];
    let mut at = 0usize;
    for s in 0..streams {
        start[s] = at;
        at += stride[s] * count;
        at = at.div_ceil(16) * 16;
    }
    let read = |ch: usize, v: usize, k: usize| -> f32 {
        let Some(&(s, off, fmt, dim)) = channels.get(ch) else { return 0.0 };
        if k as i64 >= dim {
            return 0.0;
        }
        let s = s as usize;
        component(&data, start[s] + v * stride[s] + off as usize + k * format_size(fmt), fmt)
    };
    let has = |ch: usize| channels.get(ch).is_some_and(|c| c.3 > 0);
    ensure!(has(0), "{}", tr("no positions"));
    let positions: Vec<[f32; 3]> = (0..count).map(|v| [read(0, v, 0), read(0, v, 1), read(0, v, 2)]).collect();
    let normals: Vec<[f32; 3]> = if has(1) {
        (0..count).map(|v| super::model::normalize([read(1, v, 0), read(1, v, 1), read(1, v, 2)])).collect()
    } else {
        vec![[0.0, 1.0, 0.0]; count]
    };
    let uvs: Vec<[f32; 2]> = if has(4) { (0..count).map(|v| [read(4, v, 0), read(4, v, 1)]).collect() } else { vec![[0.0; 2]; count] };
    let uv2: Vec<[f32; 2]> = if has(5) { (0..count).map(|v| [read(5, v, 0), read(5, v, 1)]).collect() } else { Vec::new() };

    let index_bytes = match m.get("m_IndexBuffer") {
        Value::Bytes(b) => b.clone(),
        v => hex(v.str_or("")),
    };
    let wide = m.get("m_IndexFormat").as_i64() == Some(1);
    let index_size = if wide { 4 } else { 2 };
    let mut submeshes = Vec::new();
    for s in m.get("m_SubMeshes").items() {
        if s.get("topology").as_i64().unwrap_or(0) != 0 {
            submeshes.push(Vec::new());
            continue;
        }
        let first = s.get("firstByte").as_i64().unwrap_or(0).clamp(0, index_bytes.len() as i64) as usize;
        // No more indices than the buffer holds (a damaged count reserved terabytes).
        let n = (s.get("indexCount").as_i64().unwrap_or(0).max(0) as usize).min((index_bytes.len() - first) / index_size);
        let base = s.get("baseVertex").as_i64().unwrap_or(0).clamp(0, u32::MAX as i64) as u32;
        let mut idx = Vec::with_capacity(n);
        for k in 0..n - n % 3 {
            let at = first + k * index_size;
            let Some(b) = index_bytes.get(at..at + index_size) else { break };
            let i = (if wide { u32::from_le_bytes(b.try_into().unwrap()) } else { u16::from_le_bytes(b.try_into().unwrap()) as u32 }).saturating_add(base);
            idx.push(i.min(count.saturating_sub(1) as u32));
        }
        submeshes.push(idx);
    }

    let bind: Vec<[f32; 16]> = m
        .get("m_BindPose")
        .items()
        .iter()
        .map(|b| std::array::from_fn(|k| b.get(&format!("e{}{}", k % 4, k / 4)).f32_or(if k % 5 == 0 { 1.0 } else { 0.0 })))
        .collect();
    let skin = (has(12) && has(13) && !bind.is_empty()).then(|| {
        let weights = (0..count)
            .map(|v| {
                let mut w = [(0u16, 0.0f32); 4];
                let dims = channels[12].3.min(4) as usize;
                for (k, slot) in w.iter_mut().enumerate().take(dims.max(1)) {
                    let weight = if dims == 1 && k == 0 { 1.0 } else { read(12, v, k) };
                    *slot = (read(13, v, k) as u16, weight);
                }
                w
            })
            .collect();
        Skin { bones: (0..bind.len()).collect(), names: Vec::new(), bind_poses: bind.clone(), weights }
    });

    let shapes = m.get("m_Shapes");
    let deltas = |a: usize, k: usize| -> Option<Vec<(u32, [f32; 3])>> {
        let end = a.checked_add(k)?;
        Some(match shapes.get("vertices") {
            Value::Bytes(_) => corners(a.checked_mul(40)?, end.checked_mul(40)? - a * 40)?
                .chunks_exact(40)
                .filter_map(|r| {
                    let f = |k: usize| f32::from_le_bytes(r[k * 4..k * 4 + 4].try_into().unwrap());
                    let d = [f(0), f(1), f(2)];
                    (d != [0.;3]).then(|| (u32::from_le_bytes(r[36..40].try_into().unwrap()), d))
                }).collect(),
            v => v.items().get(a..end)?.iter().map(|v| (v.get("index").as_i64().unwrap_or(0) as u32, v.get("vertex").vec3().unwrap_or([0.0; 3]))).collect(),
        })
    };
    let frames_of: Vec<(usize, usize)> = shapes
        .get("shapes")
        .items()
        .iter()
        .map(|s| (s.get("firstVertex").as_i64().unwrap_or(0).max(0) as usize, s.get("vertexCount").as_i64().unwrap_or(0).max(0) as usize))
        .collect();
    let full: Vec<f32> = shapes.get("fullWeights").items().iter().map(|w| w.f32_or(100.0)).collect();
    let mut blend_shapes = Vec::new();
    for c in shapes.get("channels").items() {
        // Only the frames there are (a damaged count once ran this loop for ever).
        let first = (c.get("frameIndex").as_i64().unwrap_or(0).max(0) as usize).min(frames_of.len());
        let n = (c.get("frameCount").as_i64().unwrap_or(0).max(0) as usize).min(frames_of.len() - first);
        let n = if keep(blend_shapes.len(), c.get("name").str_or("")) { n } else { 0 };
        let frames = (first..first + n)
            .filter_map(|f| {
                let (a, k) = *frames_of.get(f)?;
                Some((full.get(f).copied().unwrap_or(100.0), deltas(a,k)?))
            })
            .collect();
        blend_shapes.push(BlendShape { name: c.get("name").str_or("").to_string(), frames, default_weight: 0.0 });
    }
    Ok(ModelMesh { name: m.get("m_Name").str_or("").to_string(), positions, normals, uvs, uv2, submeshes, skin, blend_shapes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_mesh_reads_its_streams_and_indices() {
        // One triangle: positions and normals in stream 0 (24 bytes a vertex), UV0 in stream 1.
        let mut v = Vec::new();
        for (p, n) in [([0.0f32, 0.0, 0.0], [0.0f32, 0.0, -1.0]), ([0.0, 1.0, 0.0], [0.0, 0.0, -1.0]), ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0])] {
            for c in p.iter().chain(&n) {
                v.extend_from_slice(&c.to_le_bytes());
            }
        }
        v.resize(80, 0);
        for uv in [[0.0f32, 0.0], [0.0, 1.0], [1.0, 0.0]] {
            for c in uv {
                v.extend_from_slice(&c.to_le_bytes());
            }
        }
        let hexed: String = v.iter().map(|b| format!("{b:02x}")).collect();
        let text = format!(
            "Mesh:\n  m_Name: Tri\n  m_SubMeshes:\n  - serializedVersion: 2\n    firstByte: 0\n    indexCount: 3\n    topology: 0\n    baseVertex: 0\n  m_IndexFormat: 0\n  m_IndexBuffer: 000001000200\n  m_VertexData:\n    serializedVersion: 3\n    m_VertexCount: 3\n    m_Channels:\n    - stream: 0\n      offset: 0\n      format: 0\n      dimension: 3\n    - stream: 0\n      offset: 12\n      format: 0\n      dimension: 3\n    - stream: 0\n      offset: 0\n      format: 0\n      dimension: 0\n    - stream: 0\n      offset: 0\n      format: 0\n      dimension: 0\n    - stream: 1\n      offset: 0\n      format: 0\n      dimension: 2\n    m_DataSize: {}\n    _typelessdata: {hexed}\n",
            v.len()
        );
        let m = parse(yaml::parse(&text).get("Mesh")).unwrap();
        assert_eq!(m.positions, [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]);
        assert_eq!(m.normals[2], [0.0, 0.0, -1.0]);
        assert_eq!(m.uvs[1], [0.0, 1.0]);
        assert_eq!(m.submeshes, [vec![0, 1, 2]]);
        assert!(m.skin.is_none());
        assert!(parse(yaml::parse("Mesh:\n  m_Name: Empty\n").get("Mesh")).is_err());
    }

    /// A mesh saved in a scene is looked for by its ID, and the first is taken where that is not there: in a large scene too.
    #[test]
    fn a_mesh_of_a_large_scene_is_found_as_in_a_small_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Scene.unity");
        let mesh = |id: i64, name: &str| {
            format!("--- !u!43 &{id}\nMesh:\n  m_Name: {name}\n  m_SubMeshes:\n  - firstByte: 0\n    indexCount: 3\n    topology: 0\n    baseVertex: 0\n  m_IndexFormat: 0\n  m_IndexBuffer: 000001000200\n  m_VertexData:\n    m_VertexCount: 3\n    m_Channels:\n    - stream: 0\n      offset: 0\n      format: 0\n      dimension: 3\n    m_DataSize: 36\n    _typelessdata: {}\n", "00".repeat(36))
        };
        let scene = |object: &str, meshes: [String; 2]| format!("%YAML 1.1\n--- !u!1 &1\nGameObject:\n  m_Name: {object}\n{}", meshes.concat());
        for limits in [Limits::default(), Limits { max_yaml_bytes: 600, ..Limits::default() }] {
            std::fs::write(&path, scene("A", [mesh(5, "First"), mesh(6, "Second")])).unwrap();
            let mut meshes = super::super::Meshes::default();
            let mut name = |id| read(&path, id, &limits, &mut meshes).unwrap().name;
            assert_eq!([name(6), name(5), name(7)], ["Second", "First", "First"]);
            // Saved anew, with each where the other one was.
            std::fs::write(&path, scene("A longer name", [mesh(6, "Second"), mesh(5, "First")])).unwrap();
            assert_eq!([name(6), name(5)], ["Second", "First"]);
        }
    }

    /// Unity writes a large file while its meshes are looked for: that none is in it yet is no answer, and what is not where it was a
    /// moment ago is not taken for the mesh.
    #[test]
    fn a_mesh_of_a_large_file_being_saved_is_looked_for_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Scene.unity");
        let object = |class: u32, id: i64| format!("--- !u!{class} &{id}\nMesh:\n  m_Name: {id}\n");
        let scene = |objects: &[String]| format!("%YAML 1.1\n{}", objects.concat());
        let (begun, whole) = (scene(&[object(23, 1)]), scene(&[object(23, 1), object(43, 5), object(43, 6)]));
        let limits = Limits { max_yaml_bytes: 60, ..Limits::default() };
        let mut meshes = super::super::Meshes::default();
        std::fs::write(&path, "%YAML 1.1\n").unwrap();
        let mut saves = vec![whole, begun];
        super::super::tests::SAVING.set(Some(Box::new(move |path| {
            if let Some(text) = saves.pop() {
                std::fs::write(path, text).unwrap();
            }
        })));
        let found = meshes.text(&path, 6, &limits);
        super::super::tests::SAVING.set(None);
        assert!(found.unwrap().unwrap().0.contains("m_Name: 6"));
        // As long as before, and of the same time.
        let time = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, scene(&[object(43, 6), object(43, 5), object(23, 1)])).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        assert!(super::super::not_now(&meshes.text(&path, 6, &limits).unwrap_err()));
        assert!(super::super::Meshes::default().text(&path, 6, &limits).unwrap().unwrap().0.contains("m_Name: 6"));
    }

    #[test]
    fn damaged_mesh_assets_never_panic_or_hang() {
        let text = "Mesh:\n  m_Name: Tri\n  m_SubMeshes:\n  - serializedVersion: 2\n    firstByte: 0\n    indexCount: 3\n    topology: 0\n    baseVertex: 0\n  m_IndexFormat: 0\n  m_IndexBuffer: 000001000200\n  m_BindPose:\n  - e00: 1\n    e11: 1\n  m_Shapes:\n    vertices:\n    - vertex: {x: 0, y: 1, z: 0}\n      index: 1\n    shapes:\n    - firstVertex: 0\n      vertexCount: 1\n    channels:\n    - name: s\n      frameIndex: 0\n      frameCount: 1\n    fullWeights: [100]\n  m_VertexData:\n    m_VertexCount: 3\n    m_Channels:\n    - stream: 0\n      offset: 0\n      format: 0\n      dimension: 3\n    m_DataSize: 36\n    _typelessdata: 000000000000000000000000000080400000000000000000000000000000803f00000000\n";
        let start = std::time::Instant::now();
        for b in crate::scene::damaged(text.as_bytes(), 400) {
            let t = String::from_utf8_lossy(&b);
            let _ = parse(yaml::parse(&t).get("Mesh"));
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());
    }

    #[test]
    fn a_damaged_mesh_asset_reads_what_it_can_without_huge_lists_or_endless_loops() {
        // A stream index of a trillion (once a list of a trillion strides), a negative one, an index count far past
        // the buffer, a blend shape channel of i64::MAX frames: read at once, nothing out of bounds.
        let text = "Mesh:\n  m_Name: Bad\n  m_SubMeshes:\n  - firstByte: 2\n    indexCount: 900000000000\n    topology: 0\n    baseVertex: -5\n  m_IndexFormat: 0\n  m_IndexBuffer: 00000100020003000400\n  m_Shapes:\n    vertices: []\n    shapes:\n    - firstVertex: -1\n      vertexCount: 99999999999\n    channels:\n    - name: x\n      frameIndex: 0\n      frameCount: 9223372036854775807\n  m_VertexData:\n    m_VertexCount: 3\n    m_Channels:\n    - stream: 0\n      offset: 0\n      format: 0\n      dimension: 3\n    - stream: 1000000000000\n      offset: 12\n      format: 0\n      dimension: 3\n    - stream: -1\n      offset: -7\n      format: 0\n      dimension: 2\n    m_DataSize: 36\n    _typelessdata: 000000000000000000000000000080400000000000000000000000000000803f00000000\n";
        let start = std::time::Instant::now();
        let m = parse(yaml::parse(text).get("Mesh")).unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(20));
        assert_eq!(m.positions.len(), 3);
        assert_eq!(m.submeshes[0], [1, 2, 2], "the indices the buffer holds, clamped to the vertices");
        assert_eq!(m.blend_shapes[0].frames.len(), 0, "a frame whose vertices are not there is left out");
    }
}
