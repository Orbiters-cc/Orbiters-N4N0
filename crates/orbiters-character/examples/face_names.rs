//! What an avatar's face can do and what the engine makes of it: every blend shape that moves something, how far each side of the head
//! goes with it, which shape shows which part of a face, and how far a wink and a blink go with all shapes together. A lid that is shut
//! twice shows there, not in the names. Reads one file (`Character::write`'s, one Home keeps, or a packed `.n4a`), writes none, and says
//! neither the avatar's name nor where it is from:
//! `cargo run -p orbiters-character --example face_names -- <file>`, with `--bones` behind it for the bones and the body's measures.
use glam::Vec3;
use orbiters_character::face::Faces;
use orbiters_character::format::{Character, ShapeAt};
use orbiters_character::packed::{List, open};
use orbiters_character::pose::Face;
use orbiters_character::rig::Rig;
use std::collections::BTreeMap;

fn read(bytes: &[u8]) -> anyhow::Result<Character> {
    if let Ok(list) = List::of_file(&mut &bytes[..]) {
        let part = |i: usize| {
            let from = list.at(i)? as usize;
            bytes.get(from..from + list.sections.get(i)?.len as usize).map(<[u8]>::to_vec)
        };
        return open(&list, &part, &|| false);
    }
    // (Home keeps a list of files in front of the character.)
    let from = bytes.windows(8).position(|b| b == b"ORBCHAR\0").unwrap_or(0);
    Character::read(&bytes[from..])
}

/// How far these shapes together move what is on its left and on its right, millimetres: (the furthest any corner goes, and how much
/// of that is down).
fn moves(c: &Character, shapes: &[(ShapeAt, f32)]) -> [(f32, f32); 2] {
    let mut corners: BTreeMap<(usize, u32), Vec3> = BTreeMap::new();
    for ((m, i), w) in shapes {
        for (v, by, _) in &c.meshes[*m].shapes[*i].offsets {
            *corners.entry((*m, *v)).or_default() += *by * *w;
        }
    }
    let mut out = [(0.0, 0.0); 2];
    for ((m, v), by) in corners {
        let (mesh, v) = (&c.meshes[m], v as usize);
        // Where the avatar has it as it stands, by the bone that holds most of it.
        let most = (0..4).max_by(|a, b| mesh.weights[v][*a].total_cmp(&mesh.weights[v][*b])).unwrap_or(0);
        let j = mesh.joints[v][most] as usize;
        let Some((b, bind)) = mesh.skin_bones.get(j).zip(mesh.bind_poses.get(j)) else { continue };
        let at = c.skeleton.world[*b] * *bind;
        let (x, by) = (at.transform_point3(mesh.positions[v]).x, at.transform_vector3(by) * 1000.0);
        let side = &mut out[usize::from(x > 0.0)];
        if by.length() > side.0 {
            *side = (by.length(), -by.y);
        }
    }
    out
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let c = read(&std::fs::read(args.first().expect("a file"))?)?;
    let far = |shapes: &[(ShapeAt, f32)]| {
        let [l, r] = moves(&c, shapes);
        format!("left {:5.1} (down {:5.1})  right {:5.1} (down {:5.1})", l.0, l.1, r.0, r.1)
    };
    let name = |s: ShapeAt| format!("{} {}", s.0, c.meshes[s.0].shapes[s.1].name);
    println!("shapes, and how far each side goes at 1, mm (no movement: a packed file has it for those only that were picked)");
    for (m, mesh) in c.meshes.iter().enumerate() {
        for (i, s) in mesh.shapes.iter().enumerate() {
            println!("  {:<42} worn {:.2}  {}", name((m, i)), s.weight, far(&[((m, i), 1.0)]));
        }
    }
    println!("lids (blink, up, down): {:?}", c.eyelids.map(|l| l.map(name)));
    let faces = Faces::find(&c);
    println!("picked");
    for (what, shape, how) in faces.picks() {
        println!("  {what:<12} {how:.2}  {}", name(shape));
    }
    println!("all shapes of it together, beside what is worn");
    let shut = |l: f32, r: f32| Face { blink_l: l, blink_r: r, ..Face::default() };
    for (what, face) in [("left wink", shut(1.0, 0.0)), ("right wink", shut(0.0, 1.0)), ("blink", shut(1.0, 1.0)), ("smile", Face::default().smile(1.0))] {
        let mut out = vec![];
        faces.weights(&face, &mut out);
        let of: Vec<String> = out.iter().map(|(s, w)| format!("{} {w:.2}", name(*s))).collect();
        println!("  {what:<11} {}  {}", far(&out), of.join(", "));
    }
    if args.iter().any(|a| a == "--bones") {
        println!("bones: {}", c.skeleton.names.join(", "));
        println!("body: {:?}", Rig::new(&c).map(|r| r.0.body).ok());
    }
    Ok(())
}
