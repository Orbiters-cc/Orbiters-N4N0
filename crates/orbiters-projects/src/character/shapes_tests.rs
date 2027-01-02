//! The shapes of an avatar somebody can set by hand. Everything is made up.
use super::parts_tests::{aged, saved};
use super::tests::fixture;
use super::*;
use std::fs;

const NAMES: [&str; 9] = ["Belly", "Blink", "Hips wide", "vrc.v_aa", "Nothing", "Long nails", "Belly", "Lash", "===Bonus==="];
/// As the scene has them: the hips a little wide, and the nails long.
const OWN: [i32; 9] = [0, 0, 25, 0, 0, 100, 0, 0, 0];

/// A triangle with these shapes, of which each moves the same corner another way, the fifth none and a heading none to speak of.
pub(super) fn asset(names: &[&str]) -> String {
    let mut text = String::from("%YAML 1.1\n--- !u!43 &4300000\nMesh:\n  m_Name: Tri\n  m_SubMeshes:\n  - firstByte: 0\n    indexCount: 3\n  m_Shapes:\n    vertices:\n");
    for k in 0..names.len() {
        let far = if names[k].starts_with('=') { "e-9" } else { "" };
        text += &format!("    - vertex: {{x: 0.{k}{far}, y: {}{far}, z: {}{far}}}\n      normal: {{x: 0, y: 0, z: 0}}\n      tangent: {{x: 0, y: 0, z: 0}}\n      index: 1\n", k % 3 + 1, k % 2);
    }
    text += "    shapes:\n";
    names.iter().enumerate().for_each(|(k, n)| text += &format!("    - firstVertex: {k}\n      vertexCount: {}\n", usize::from(*n != "Nothing")));
    text += "    channels:\n";
    names.iter().enumerate().for_each(|(k, n)| text += &format!("    - name: {n}\n      frameIndex: {k}\n      frameCount: 1\n"));
    text + "  m_IndexBuffer: 000001000200\n  m_VertexData:\n    m_VertexCount: 3\n    m_Channels:\n    - stream: 0\n      offset: 0\n      format: 0\n      dimension: 3\n    m_DataSize: 36\n    _typelessdata: 000000000000000000000000000080400000000000000000000000000000803f00000000\n"
}

pub(super) fn project() -> (tempfile::TempDir, Source) {
    let (d, s) = fixture();
    let dir = s.project.join("Assets");
    let file = dir.join("Model.prefab");
    let weights: String = OWN.iter().map(|w| format!("  - {w}\n")).collect();
    let mesh = "  m_Mesh: {fileID: 4300000, guid: 55555555555555555555555555555555, type: 0}\n";
    let text = fs::read_to_string(&file)
        .unwrap()
        .replace("10202, guid: 0000000000000000e000000000000000", "4300000, guid: 55555555555555555555555555555555")
        .replace(mesh, &format!("{mesh}  m_BlendShapeWeights:\n{weights}"))
        .replace("  customEyeLookSettings: {}\n", "  customEyeLookSettings:\n    eyelidsSkinnedMesh: {fileID: 310}\n    eyelidsBlendshapes:\n    - 7\n    - -1\n    - -1\n");
    fs::write(&file, text).unwrap();
    fs::write(dir.join("Tri.asset.meta"), "guid: 55555555555555555555555555555555\n").unwrap();
    fs::write(dir.join("Tri.asset"), asset(&NAMES)).unwrap();
    for e in walkdir::WalkDir::new(&s.project).into_iter().flatten().filter(|e| e.file_type().is_file()) {
        aged(e.path(), 1000);
    }
    (d, s)
}

fn wants(of: &[(&str, u8)]) -> Wearing {
    let shapes = of.iter().map(|(n, w)| (n.to_string(), *w)).collect();
    let mut wearing = Wearing::default();
    wearing.shapes = [("Head".to_string(), shapes)].into();
    wearing
}

/// Read, and once more from what was kept: the same.
fn read(s: &Source, wearing: &Wearing) -> Arc<Character> {
    let now = load_as(s, wearing, &Limits::default()).unwrap();
    let kept = load_as(s, wearing, &Limits::default()).unwrap();
    assert!(kept.keep.is_none() && kept.character.write().unwrap() == now.character.write().unwrap());
    now.character
}
fn worn(c: &Character) -> Vec<(&str, f32)> {
    c.meshes[0].shapes.iter().filter(|x| x.weight != 0.).map(|x| (x.name.as_str(), x.weight)).collect()
}
/// Where its corners are, and which way they look.
fn stands(m: &Mesh) -> Vec<(Vec3, Vec3)> {
    let mut at: Vec<_> = m.positions.iter().copied().zip(m.normals.iter().copied()).collect();
    for s in &m.shapes {
        s.offsets.iter().for_each(|(v, p, n)| {
            at[*v as usize].0 += *p * s.weight;
            at[*v as usize].1 += *n * s.weight;
        });
    }
    at
}

/// Those a face, a voice or an eyelid moves, one that does nothing, a heading and a second one of a name are none a person can set; the kept avatar has
/// no more of them than it wears.
#[test]
fn what_a_face_moves_is_not_for_a_person_to_set() {
    let (_d, s) = project();
    let c = read(&s, &Wearing::default());
    assert_eq!(worn(&c), [("Hips wide", 0.25), ("Long nails", 1.)]);
    assert!(!c.meshes[0].shapes.iter().any(|x| x.name == "Belly"));
    let before = fs::read(cache::path(&s, &Wearing::default())).unwrap();
    let all = shapes(&s, &wants(&[("Belly", 60)]), &Limits::default()).unwrap();
    let list: Vec<_> = all.list.iter().map(|x| (x.part.as_str(), x.mesh, x.name.as_str(), x.own)).collect();
    // (As in the game, whatever is chosen here.)
    assert_eq!(list, [("Head", 0, "Belly", 0.), ("Head", 0, "Hips wide", 0.25), ("Head", 0, "Long nails", 1.)]);
    assert!(fs::read(cache::path(&s, &Wearing::default())).unwrap() == before && !cache::path(&s, &wants(&[("Belly", 60)])).exists());
}

/// A scene can have a shape at 445 or below nothing: it is drawn as VRChat's tools have Unity draw it, and not many times too large.
#[test]
fn a_shape_set_beyond_its_whole_is_whole() {
    let (_d, s) = project();
    let file = s.project.join("Assets/Model.prefab");
    let text = fs::read_to_string(&file).unwrap();
    let own = "  - 0\n  - 0\n  - 25\n";
    assert!(text.contains(own));
    saved(&file, text.replace(own, "  - -30\n  - 0\n  - 445\n").as_bytes());
    let whole = read(&s, &Wearing::default());
    assert_eq!(worn(&whole), [("Hips wide", 1.), ("Long nails", 1.)]);
    // One a tool made is whole at 2 already, and saved at 100: it moves the body as far as it was made to, by hand as well.
    let file = s.project.join("Assets/Tri.asset");
    let full: String = (0..NAMES.len()).map(|k| format!("    - {}\n", if k == 2 { 2 } else { 100 })).collect();
    let text = asset(&NAMES).replace("  m_IndexBuffer: ", &format!("    fullWeights:\n{full}  m_IndexBuffer: "));
    assert!(text.contains("fullWeights"));
    saved(&file, text.as_bytes());
    for wearing in [Wearing::default(), wants(&[("Hips wide", 100)])] {
        let c = read(&s, &wearing);
        let far = stands(&c.meshes[0]).iter().zip(stands(&whole.meshes[0])).map(|(a, b)| a.0.distance(b.0)).fold(0., f32::max);
        assert!(far < 1e-4, "{far} too far");
    }
}

/// What somebody chose is on the avatar as a worn one is, at the start too, beside what is kept of it without; one that has another name after
/// an update of the avatar is as in the game, and so is one a face moves.
#[test]
fn a_chosen_shape_is_worn_and_outlasts_an_update_of_the_avatar() {
    let (_d, s) = project();
    let plain = read(&s, &Wearing::default());
    let wearing = wants(&[("Belly", 60), ("Long nails", 0), ("Blink", 80), ("Not there", 50)]);
    let c = read(&s, &wearing);
    assert_eq!(worn(&c), [("Belly", 0.6), ("Hips wide", 0.25)]);
    assert!(read(&s, &Wearing::default()).write().unwrap() == plain.write().unwrap());
    // Another value: only that one is read again, and it is not what was kept before.
    assert_eq!(worn(&read(&s, &wants(&[("Belly", 61)]))), [("Belly", 0.61), ("Hips wide", 0.25), ("Long nails", 1.)]);
    // The avatar is saved again with one more shape before the others, and then with another name for it.
    let file = s.project.join("Assets/Tri.asset");
    let mut names = NAMES.to_vec();
    names[4] = "Tail";
    saved(&file, asset(&names).as_bytes());
    assert_eq!(worn(&read(&s, &wearing)), [("Belly", 0.6), ("Hips wide", 0.25)]);
    (names[0], names[6]) = ("Tummy", "Tummy");
    saved(&file, asset(&names).as_bytes());
    assert_eq!(worn(&read(&s, &wearing)), [("Hips wide", 0.25)]);
}

/// While a slider is moved the avatar looks as it will when it is read with that.
#[test]
fn a_shape_that_is_moved_ends_where_a_worn_one_is() {
    let (_d, s) = project();
    let limits = Limits::default();
    let all = shapes(&s, &Wearing::default(), &limits).unwrap();
    for (name, at, others) in [("Belly", 60, [0, 25, 100]), ("Hips wide", 100, [40, 0, 0]), ("Long nails", 5, [100, 100, 0])] {
        let i = all.list.iter().position(|x| x.name == name).unwrap();
        let chosen: Vec<_> = all.list.iter().enumerate().map(|(k, x)| (x.name.as_str(), if k == i { at } else { others[k] })).collect();
        let c = read(&s, &wants(&chosen));
        let moves = all.moves(i, &|k| f32::from(others[k]) / 100., f32::from(at) / 100., &limits).unwrap();
        let there = stands(&c.meshes[0]);
        assert!(!moves.is_empty());
        for m in &moves {
            let (p, n) = (m.at + m.by * (f32::from(at) / 100.), m.normal + m.turn * (f32::from(at) / 100.));
            let (q, o) = there[m.corner as usize];
            assert!((p - q).length() < 1e-4 && (n.normalize() - o.normalize()).length() < 1e-3, "{name}: {p} {n} is not {q} {o}");
        }
    }
}

/// Told to stop, it stops: nobody looks at them any more.
#[test]
fn reading_them_can_be_stopped() {
    let (_d, s) = project();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(true));
    assert!(shapes(&s, &Wearing::default(), &Limits { cancel: Some(stop), ..Limits::default() }).is_err());
}
