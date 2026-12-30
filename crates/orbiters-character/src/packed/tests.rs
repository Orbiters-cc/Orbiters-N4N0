use super::columns::{In, Out, Span};
use super::model::{Head, MeshHead, PictureHead, ShapeHead, pack, unpack};
use super::*;
use crate::face::Faces;
use crate::format::*;
use crate::made_up::{Build, character};
use crate::mesh::Model;
use crate::rig::{Rig, Shaped};
use glam::{Quat, Vec3, vec3};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

/// What this thread holds, and the most it held: what a test's untrusted bytes make us set aside.
struct Watched;
thread_local! {
    static HELD: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
}
fn held(by: isize) {
    let _ = HELD.try_with(|h| {
        let now = h.get().0 + by;
        h.set((now, h.get().1.max(now)));
    });
}
// SAFETY: the system's own, counted.
unsafe impl GlobalAlloc for Watched {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        held(l.size() as isize);
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        held(l.size() as isize);
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        held(-(l.size() as isize));
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        // (Old and new are both there while it moves.)
        held(n as isize);
        held(-(l.size() as isize));
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static MEMORY: Watched = Watched;

/// Bytes set aside at most while `f` ran, above what was held before.
fn most<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = HELD.with(|h| {
        h.set((h.get().0, h.get().0));
        h.get().0
    });
    let out = f();
    (out, (HELD.with(|h| h.get().1) - before).max(0) as usize)
}

/// What is wrong, and how it is made so.
type Wrong<T> = (&'static str, fn(&mut T));

const GO: &(dyn Fn() -> bool + Sync) = &|| false;

/// One with everything a real one has, and shapes nobody moves.
fn rich(b: Build) -> Character {
    let mut c = character(b);
    let m = &mut c.meshes[0];
    let n = m.positions.len() as u32;
    let moved = |of: u32| (0..n).filter(|v| v % 7 == of).map(|v| (v, vec3(0.001 * v as f32, -0.02, 0.0), vec3(0.0, 0.3, -0.1))).collect::<Vec<_>>();
    let first = m.shapes.len();
    for (i, (name, weight)) in [
        ("Hat gone", 0.0),
        ("Smile", 0.0),
        ("Thin waist", 0.4),
        ("smile", 0.0),
        ("vrc.v_aa", 0.0),
        ("vrc.v_oh", 0.0),
        ("vrc.v_ss", 0.0),
        ("Look up", 0.0),
        ("Look down", 0.0),
    ]
    .into_iter()
    .enumerate()
    {
        m.shapes.push(Shape { name: name.into(), offsets: moved(i as u32 % 7), weight });
    }
    m.tangents = m.normals.iter().map(|n| n.any_orthonormal_vector().extend(-1.0)).collect();
    m.tangents[3] = glam::Vec4::ZERO;
    c.visemes = vec![None; 15];
    (c.visemes[10], c.visemes[13], c.visemes[7]) = (Some((0, first + 4)), Some((0, first + 5)), Some((0, first + 6)));
    (c.eyelids[1], c.eyelids[2]) = (Some((0, first + 7)), Some((0, first + 8)));
    // Another mesh, part of it far away and all of it small.
    let mut far = c.meshes[0].clone();
    far.name = "Far".into();
    far.shapes.clear();
    far.positions.iter_mut().for_each(|p| *p *= 0.01);
    far.positions[0] = Vec3::splat(400.0);
    far.uvs[0].x = 30.0;
    c.meshes.push(far);
    c
}

fn engine(c: &Character) -> Model {
    let (rig, s) = Rig::new(c).unwrap();
    Model::new(c, &s, &rig.faces, rig.floor).unwrap()
}
fn moved(m: &Model, by: &[Shaped]) -> Vec<[[f32; 4]; 2]> {
    let mut out = vec![];
    m.morphs.fill(by, &mut out);
    out
}
fn every_shape(c: &Character) -> Vec<ShapeAt> {
    c.meshes.iter().enumerate().flat_map(|(m, x)| (0..x.shapes.len()).map(move |i| (m, i))).collect()
}

#[test]
fn the_engine_makes_the_same_of_it() {
    for b in [Build::HUMAN, Build::SMALL, Build::DIGITIGRADE] {
        let c = rich(b);
        let (bytes, raw) = pack(&c, GO).unwrap();
        let back = unpack(&bytes, raw, GO).unwrap();
        assert_eq!((back.skeleton.world.clone(), &back.skeleton.names, &back.humanoid), (c.skeleton.world.clone(), &c.skeleton.names, &c.humanoid));
        assert_eq!(back.meshes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), c.meshes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>());
        assert_eq!((back.eyelids, &back.visemes, &back.materials, back.phys_bones.len()), (c.eyelids, &c.visemes, &c.materials, c.phys_bones.len()));
        for (a, b) in c.meshes.iter().zip(&back.meshes) {
            // Far below what is seen: a fiftieth of what the mesh's own triangles measure, whatever else is in it.
            let edge = a.indices.as_chunks::<3>().0.iter().map(|t| a.positions[t[0] as usize].distance(a.positions[t[1] as usize])).sum::<f32>()
                / (a.indices.len() / 3) as f32;
            let off = a.positions.iter().zip(&b.positions).fold(0f32, |m, (a, b)| m.max(a.distance(*b)));
            assert!(off < edge / 50.0, "{}: {off} of {edge}", a.name);
            assert!(a.normals.iter().zip(&b.normals).all(|(a, b)| a.normalize().dot(*b) > 0.999_99), "{}", a.name);
            assert!(a.uvs.iter().zip(&b.uvs).all(|(a, b)| (*a - *b).abs().max_element() < 1.0 / 16_384.0), "{}", a.name);
            assert!(a.weights.iter().flatten().zip(b.weights.iter().flatten()).all(|(a, b)| (a - b).abs() < 1.0 / 2000.0), "{}", a.name);
            assert_eq!((&a.indices, &a.joints, &a.submeshes, &a.bind_poses), (&b.indices, &b.joints, &b.submeshes, &b.bind_poses));
        }
        assert!(back.meshes[0].tangents[3] == glam::Vec4::ZERO && back.meshes[0].tangents[0].w == -1.0);
        let (one, other) = (engine(&c), engine(&back));
        assert_eq!(
            (&one.indices, &one.pieces, one.vertices.len(), one.morphs.slots),
            (&other.indices, &other.pieces, other.vertices.len(), other.morphs.slots)
        );
        assert!(one.vertices.iter().zip(&other.vertices).all(|(a, b)| a.slot == b.slot && a.joints == b.joints));
        for s in every_shape(&c) {
            let (a, b) = (moved(&one, &[(s, 1.0)]), moved(&other, &[(s, 1.0)]));
            assert!(a.as_flattened().as_flattened().iter().zip(b.as_flattened().as_flattened()).all(|(a, b)| (a - b).abs() < 1e-3), "{s:?}");
        }
    }
}

#[test]
fn what_is_needed_is_what_the_engine_moves_and_no_more() {
    let c = rich(Build::DIGITIGRADE);
    let (all, wants) = (every_shape(&c), Faces::find(&c).needed(&c));
    assert!(wants.len() < all.len() && !wants.is_empty());
    let whole = engine(&c);
    let without = |gone: &dyn Fn(&ShapeAt) -> bool| {
        let mut c = c.clone();
        for s in all.iter().filter(|s| gone(s)) {
            c.meshes[s.0].shapes[s.1].offsets.clear();
        }
        engine(&c)
    };
    let same = |other: &Model| {
        bytemuck::cast_slice::<_, u8>(&whole.vertices) == bytemuck::cast_slice::<_, u8>(&other.vertices)
            && all.iter().all(|s| moved(&whole, &[(*s, 1.0)]) == moved(other, &[(*s, 1.0)]))
    };
    assert!(same(&without(&|s| !wants.contains(s))));
    for one in &wants {
        assert!(!same(&without(&|s| s == one)), "{one:?} is sent for nothing");
    }
}

/// A head and its lists, all of them of the length the head says and nothing in them.
fn made(h: &Head) -> (Vec<u8>, u32) {
    let small = postcard::to_stdvec(h).unwrap();
    let mut out = Out::default();
    out.bytes.extend((small.len() as u32).to_le_bytes());
    out.put(&small).unwrap();
    for m in &h.meshes {
        let (n, offsets) = (m.corners as usize, m.shapes.iter().map(|s| s.offsets as usize).sum::<usize>());
        let mut long = vec![m.skin_bones.len() * 64, n * 3 * usize::from(m.place_bytes), n * 4];
        long.extend(m.tangents.then_some(n * 6));
        long.extend([n * 2 * usize::from(m.uv_bytes), n * 8, n * 8, m.indices as usize * 3, offsets * 3, offsets * 12]);
        long.iter().for_each(|n| out.put(&vec![0; *n]).unwrap());
    }
    (out.bytes, out.raw as u32)
}
/// The head of a small one that is taken.
fn plain() -> Head {
    let c = character(Build::HUMAN);
    let (bytes, _) = pack(&c, GO).unwrap();
    let mut b = In(&bytes);
    let n = b.number().unwrap();
    let mut h: Head = postcard::from_bytes(&b.get(n).unwrap()).unwrap();
    h.meshes = vec![mesh(3, 3)];
    h.eyelids = [None; 3];
    h.visemes.clear();
    h
}
fn mesh(corners: u32, indices: u32) -> MeshHead {
    let one = Span { lo: 0.0, hi: 1.0 };
    MeshHead {
        name: "One".into(),
        corners,
        indices,
        tangents: false,
        place: [one; 3],
        place_bytes: 2,
        uv: [one; 2],
        uv_bytes: 2,
        skin_bones: vec![0],
        submeshes: vec![Submesh { first: 0, count: indices.min(3), material: 0 }],
        shapes: vec![],
    }
}
fn shape(offsets: u32) -> ShapeHead {
    ShapeHead { name: "s".into(), weight: 0.0, offsets, place: 1.0, normal: 1.0 }
}

#[test]
fn each_count_at_its_limit_is_taken_and_one_more_is_not() {
    let (bytes, raw) = made(&plain());
    assert!(unpack(&bytes, raw, GO).is_ok());
    type Set = Box<dyn Fn(&mut Head, usize)>;
    let bone = |h: &Head| super::model::Bone { name: "b".into(), parent: 0, pos: Vec3::ZERO, rot: h.bones[0].rot, scale: Vec3::ONE };
    let table: Vec<(&str, usize, Set)> = vec![
        ("name", limits::NAME, Box::new(|h, n| h.name = "a".repeat(n))),
        ("mesh's name", limits::NAME, Box::new(|h, n| h.meshes[0].name = "a".repeat(n))),
        (
            "bones",
            limits::BONES,
            Box::new(move |h, n| {
                while h.bones.len() < n {
                    let b = bone(h);
                    h.bones.push(b);
                }
            }),
        ),
        ("meshes", limits::MESHES, Box::new(|h, n| h.meshes = (0..n).map(|_| mesh(3, 3)).collect())),
        ("materials", limits::MATERIALS, Box::new(|h, n| h.materials = vec![Material::default(); n])),
        ("pictures", limits::PICTURES, Box::new(|h, n| h.pictures = (0..n).map(|_| PictureHead { linear: false }).collect())),
        ("shapes", limits::SHAPES, Box::new(|h, n| h.meshes[0].shapes = (0..n).map(|_| shape(0)).collect())),
        (
            "all shapes",
            limits::ALL_SHAPES,
            Box::new(|h, n| {
                h.meshes = (0..17).map(|k| MeshHead { shapes: (0..n.saturating_sub(k * 4000).min(4000)).map(|_| shape(0)).collect(), ..mesh(3, 3) }).collect()
            }),
        ),
        ("submeshes", limits::SUBMESHES, Box::new(|h, n| h.meshes[0].submeshes = vec![Submesh { first: 0, count: 3, material: 0 }; n])),
        ("skin bones", limits::SKIN_BONES, Box::new(|h, n| h.meshes[0].skin_bones = vec![0; n])),
        ("PhysBones", limits::PHYS_BONES, Box::new(|h, n| h.phys_bones = vec![Default::default(); n])),
        ("colliders", limits::COLLIDERS, Box::new(|h, n| h.colliders = vec![Default::default(); n])),
        (
            "keys",
            limits::KEYS,
            Box::new(|h, n| {
                let key =
                    crate::physdata::Key { time: 0.0, value: 0.0, in_slope: f32::INFINITY, out_slope: 0.0, weighted_mode: 0, in_weight: 0.0, out_weight: 0.0 };
                let curve = crate::physdata::Curve { keys: vec![key; n] };
                h.phys_bones = vec![crate::physdata::PhysBoneSettings { pull_curve: curve, ..Default::default() }];
            }),
        ),
        (
            "depth",
            limits::DEEP,
            Box::new(move |h, n| {
                h.bones.truncate(1);
                h.humanoid.clear();
                h.phys_bones.clear();
                h.eye_look = None;
                for i in 1..n {
                    let b = bone(h);
                    h.bones.push(super::model::Bone { parent: i as i32 - 1, ..b });
                }
            }),
        ),
    ];
    for (what, most, set) in table {
        for (n, fits) in [(most, true), (most + 1, false)] {
            let mut h = plain();
            set(&mut h, n);
            let (bytes, raw) = made(&h);
            let got = unpack(&bytes, raw, GO);
            assert_eq!(got.is_ok(), fits, "{what} {n}: {:?}", got.err());
        }
    }
}

#[test]
fn numbers_that_are_none_and_orders_that_loop_are_refused() {
    let wrong: Vec<Wrong<Head>> = vec![
        ("", |_| ()),
        ("a bone nowhere", |h| h.bones[2].pos.y = f32::NAN),
        ("a bone too far", |h| h.bones[2].pos.y = 2e6),
        ("a bone not turned", |h| h.bones[2].rot = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0)),
        ("sizes that grow without end", |h| h.bones.iter_mut().for_each(|b| b.scale = Vec3::splat(9e5))),
        ("its own parent", |h| h.bones[2].parent = 2),
        ("a parent after it", |h| h.bones[2].parent = 3),
        ("two roots", |h| h.bones[2].parent = -1),
        ("a box without end", |h| h.meshes[0].place[1].hi = f32::INFINITY),
        ("a box inside out", |h| h.meshes[0].uv[0].lo = 2.0),
        ("a number of no bytes", |h| h.meshes[0].place_bytes = 0),
        ("a number of nine bytes", |h| h.meshes[0].uv_bytes = 9),
        ("a colour that is none", |h| h.materials[0].emission[1] = f32::NAN),
        ("a picture that is not there", |h| h.materials[0].picture = Some(400)),
        ("a material that is not there", |h| h.meshes[0].submeshes[0].material = 900),
        ("a skin bone that is not there", |h| h.meshes[0].skin_bones[0] = 4000),
        ("a viseme that is not there", |h| h.visemes = vec![Some((0, 9))]),
        ("a weight that is none", |h| h.meshes[0].shapes = vec![ShapeHead { weight: f32::NAN, ..shape(0) }]),
        ("a PhysBone that pulls with nothing", |h| h.phys_bones = vec![crate::physdata::PhysBoneSettings { pull: f32::NAN, ..Default::default() }]),
        ("a view from nowhere", |h| h.view_position.x = f32::NEG_INFINITY),
    ];
    for (what, set) in wrong {
        let mut h = plain();
        set(&mut h);
        // (As many bytes a number as there may be: it is not reached.)
        let mut lists = plain();
        lists.meshes.iter_mut().zip(&h.meshes).for_each(|(a, b)| a.shapes = b.shapes.iter().map(|_| shape(0)).collect());
        let small = postcard::to_stdvec(&h).unwrap();
        let (like, _) = made(&lists);
        let mut b = In(&like);
        let n = b.number().unwrap();
        b.get(n).unwrap();
        let mut out = Out::default();
        out.bytes.extend((small.len() as u32).to_le_bytes());
        out.put(&small).unwrap();
        out.bytes.extend(b.0);
        let raw = lists.meshes.iter().map(|_| 3 * (20 + 6 + 4) + 9 + 64).sum::<usize>() + small.len();
        // (Unchanged, the same way of making it is taken.)
        assert_eq!(unpack(&out.bytes, raw as u32, GO).is_ok(), what.is_empty(), "{what}");
    }
}

/// A few bytes that say they are a great deal.
#[test]
fn nothing_is_set_aside_for_what_is_only_said() {
    let mut h = plain();
    h.meshes = vec![MeshHead { shapes: (0..40).map(|_| shape(100_000)).collect(), ..mesh(0, 0) }];
    let small = postcard::to_stdvec(&h).unwrap();
    let mut out = Out::default();
    out.bytes.extend((small.len() as u32).to_le_bytes());
    out.put(&small).unwrap();
    // Lists of nothing at all, though they should be 60 MB.
    (0..10).for_each(|_| out.put(&[]).unwrap());
    let raw = small.len() as u32 + 64 + 4_000_000 * 15;
    let (got, used) = most(|| unpack(&out.bytes, raw, GO));
    assert!(got.is_err() && used < 1 << 20, "{used} bytes");
    // Counts over the limits, with their bytes there: refused by the head alone.
    h.meshes[0].shapes = vec![shape(4_000_001)];
    let small = postcard::to_stdvec(&h).unwrap();
    let mut out = Out::default();
    out.bytes.extend((small.len() as u32).to_le_bytes());
    out.put(&small).unwrap();
    let (got, used) = most(|| unpack(&out.bytes, limits::MODEL_RAW, GO));
    assert!(got.is_err() && used < 1 << 20, "{used} bytes");
}

#[test]
fn the_largest_there_may_be_stays_within_what_is_planned() {
    let mut h = plain();
    let (corners, indices) = (700_000, 6_000_000);
    h.meshes = vec![MeshHead { shapes: vec![shape(3_600_000)], ..mesh(corners, indices) }];
    // (All offsets on one corner.)
    let (bytes, raw) = made(&h);
    assert!(raw < limits::MODEL_RAW && raw > limits::MODEL_RAW * 7 / 8, "{raw}");
    let began = Instant::now();
    let (got, used) = most(|| unpack(&bytes, raw, GO).map(|c| c.meshes[0].positions.len()));
    eprintln!("the largest: {} bytes here, {} MB unpacked, {} MB at most, {:?}", bytes.len(), raw >> 20, used >> 20, began.elapsed());
    assert_eq!(got.unwrap(), corners as usize);
    assert!(used < 400 << 20, "{} MB", used >> 20);
}

/// Bytes changed inside the lists, and the lists packed again so that their sums are right: what somebody would send on purpose.
#[test]
fn changed_bytes_never_panic_and_what_is_taken_can_be_drawn() {
    let c = rich(Build::HUMAN);
    let (bytes, raw) = pack(&c, GO).unwrap();
    let mut b = In(&bytes);
    let head = b.number().unwrap();
    let mut long = vec![head];
    for m in &{
        let mut b = In(&bytes);
        let n = b.number().unwrap();
        postcard::from_bytes::<Head>(&b.get(n).unwrap()).unwrap()
    }
    .meshes
    {
        let (n, offsets) = (m.corners as usize, m.shapes.iter().map(|s| s.offsets as usize).sum::<usize>());
        long.extend([m.skin_bones.len() * 64, n * 3 * usize::from(m.place_bytes), n * 4]);
        long.extend(m.tangents.then_some(n * 6));
        long.extend([n * 2 * usize::from(m.uv_bytes), n * 8, n * 8, m.indices as usize * 3, offsets * 3, offsets * 12]);
    }
    let lists: Vec<Vec<u8>> = long.iter().map(|n| b.get(*n).unwrap()).collect();
    let whole = most(|| unpack(&bytes, raw, GO).unwrap()).1;
    // Each list as packed, so that only a changed one is packed again.
    let one = |raw: &[u8]| {
        let mut o = Out::default();
        o.put(raw).unwrap();
        o.bytes
    };
    let packed: Vec<Vec<u8>> = lists.iter().map(|l| one(l)).collect();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut dice = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    let (mut taken, mut most_used) = (0, 0);
    for round in 0..2000 {
        // The head half of the time: it is where every count is.
        let k = if round % 2 == 0 { 0 } else { dice(lists.len()) };
        if lists[k].is_empty() {
            continue;
        }
        let mut changed = lists[k].clone();
        for _ in 0..1 + dice(3) {
            let at = dice(changed.len());
            changed[at] = [dice(256) as u8, 0, 255, changed[at] ^ 1][dice(4)];
        }
        let mut out = (head as u32).to_le_bytes().to_vec();
        for (i, p) in packed.iter().enumerate() {
            if i == k { out.extend(one(&changed)) } else { out.extend(p) }
        }
        let (got, used) = most(|| unpack(&out, raw, GO));
        most_used = most_used.max(used);
        if let Ok(c) = got {
            taken += 1;
            // Whatever is taken, the engine can have it: it may say no, it may not fall.
            if taken % 8 == 0
                && let Ok((rig, s)) = Rig::new(&c)
            {
                let _ = Model::new(&c, &s, &rig.faces, rig.floor);
            }
        }
    }
    eprintln!("{taken} of 2000 taken; at most {most_used} bytes, {whole} for the good one");
    assert!(taken > 100 && most_used < whole * 2 + (1 << 20), "{taken} {most_used} {whole}");
    // And plainly cut or changed, as a bad line would leave it.
    for k in 0..200 {
        assert!(unpack(&bytes[..bytes.len() * k / 200], raw, GO).is_err());
    }
}

#[test]
fn unpacking_stops_when_it_is_told_to() {
    let (bytes, raw) = pack(&character(Build::HUMAN), GO).unwrap();
    assert!(unpack(&bytes, raw, &|| true).is_err() && pack(&character(Build::HUMAN), &|| true).is_err());
}

fn list() -> (List, [Vec<u8>; 4]) {
    let parts = [vec![1; 90], vec![2; 40], vec![3; 70], vec![]];
    let kinds = [Part::Model { raw: 200 }, Part::Small, Part::Sharp(5), Part::Sharp(0)];
    (List { avatar: "avtr_made-up".into(), packer: PACKER, sections: kinds.iter().zip(&parts).map(|(k, p)| Section::of(*k, p)).collect() }, parts)
}

#[test]
fn a_file_is_its_list_and_its_parts_where_it_says() {
    let (l, parts) = list();
    let file = l.file(&parts).unwrap();
    let back = List::of_file(&mut &file[..]).unwrap();
    assert_eq!((&back, back.version()), (&l, l.version()));
    for (i, p) in parts.iter().enumerate() {
        let at = l.at(i).unwrap() as usize;
        assert_eq!(&file[at..at + p.len()], p);
    }
    assert_eq!(l.at(4), Some(file.len() as u64));
    // Another format's, one cut short, and parts that are not the list's.
    let mut other = file.clone();
    other[8] += 1;
    assert!(List::of_file(&mut &other[..]).is_err() && List::of_file(&mut &file[..60]).is_err());
    let mut wrong = parts.clone();
    wrong[2][0] = 9;
    assert!(l.file(&wrong).is_err());
    // One byte of one picture is another version.
    let mut changed = l.clone();
    changed.sections[2] = Section::of(Part::Sharp(5), &wrong[2]);
    assert_ne!(changed.version(), l.version());
}

#[test]
fn a_list_that_says_too_much_is_refused() {
    let wrong: Vec<Wrong<List>> = vec![
        ("no model", |l| {
            l.sections.remove(0);
        }),
        ("only a model", |l| l.sections.truncate(1)),
        ("two models", |l| l.sections[1] = l.sections[0]),
        ("the small ones after", |l| l.sections.swap(1, 2)),
        ("a picture twice", |l| l.sections[3].part = Part::Sharp(5)),
        ("a picture too many", |l| l.sections[3].part = Part::Sharp(512)),
        ("a model too large", |l| l.sections[0].len = limits::MODEL_BYTES + 1),
        ("a model too large unpacked", |l| l.sections[0].part = Part::Model { raw: limits::MODEL_RAW + 1 }),
        ("small ones too large", |l| l.sections[1].len = limits::SMALL_BYTES + 1),
        ("a picture too large", |l| l.sections[2].len = limits::SHARP_BYTES + 1),
        ("too large in all", |l| l.sections.extend((10..30).map(|p| Section { part: Part::Sharp(p), len: limits::SHARP_BYTES, hash: [0; 32] }))),
        ("too many", |l| l.sections.extend((10..600).map(|p| Section { part: Part::Sharp(p), len: 0, hash: [0; 32] }))),
        ("a path", |l| l.avatar = "avtr_../../x".into()),
        ("no avatar", |l| l.avatar = "wrld_1".into()),
    ];
    for (what, set) in wrong {
        let mut l = list().0;
        set(&mut l);
        assert!(List::read(&postcard::to_stdvec(&l).unwrap()).is_err(), "{what}");
    }
    let mut more = list().0.bytes().unwrap();
    more.push(0);
    assert!(List::read(&more).is_err());
}

/// The types of [`crate::format`] and [`crate::physdata`] go into the head as they are. When this fails, a field was added, removed or
/// moved: raise [`FORMAT`], or two computers read each other's avatars wrong. Then write the new number here.
#[test]
fn a_changed_field_is_another_format() {
    let h = Head {
        name: "n".into(),
        avatar_id: "avtr_1".into(),
        bones: vec![super::model::Bone { name: "b".into(), parent: -1, pos: Vec3::X, rot: Quat::IDENTITY, scale: Vec3::ONE }],
        humanoid: vec![(HumanBone::Hips, 0), (HumanBone::FingerR(4, 2), 0)],
        meshes: vec![MeshHead { shapes: vec![shape(3)], ..mesh(3, 3) }],
        materials: vec![Material { picture: Some(1), alpha: Alpha::Blend, cull: Cull::Off, shading: Shading::Unlit, rims: vec![Rim { picture: Some(1), ..Default::default() }], ..Default::default() }],
        pictures: vec![PictureHead { linear: true }],
        phys_bones: vec![crate::physdata::PhysBoneSettings { parameter: "p".into(), ..Default::default() }],
        colliders: vec![Default::default()],
        view_position: Vec3::Y,
        eye_look: Some(EyeLook::default()),
        eyelids: [None, Some((0, 0)), None],
        visemes: vec![None, Some((0, 0))],
    };
    let of = blake3::hash(&postcard::to_stdvec(&h).unwrap()).to_hex();
    assert_eq!((FORMAT, &of[..16]), (2, "c5ecb85298b482b0"));
}

fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let i = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(f(x, y)));
    let mut out = vec![];
    i.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}
fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 60)
        .encode_image(&image::RgbImage::from_fn(w, h, |x, y| image::Rgb([x as u8, y as u8, 90])))
        .unwrap();
    out
}
/// One with a picture of every kind, one nobody shows and one that is none.
fn painted() -> Character {
    let mut c = character(Build::HUMAN);
    c.avatar_id = "avtr_made-up".into();
    let of = |data: Vec<u8>, linear| Picture { width: 0, height: 0, linear, data };
    // (Its edges run through the middle of a JPEG's squares.)
    let leaf = |x: u32, y: u32| if (x / 37 + y / 37).is_multiple_of(2) { [40, 170, 60, 255] } else { [255, 0, 255, 0] };
    c.pictures = vec![
        of(png(700, 500, leaf), false),
        of(png(512, 512, |x, y| [x as u8, y as u8, 7, (x ^ y) as u8]), true),
        of(jpeg(300, 200), false),
        of(png(1500, 1100, |x, _| [128, (x / 6) as u8, 255, 0]), true),
        of(jpeg(64, 64), false),
        of(b"no picture".to_vec(), false),
    ];
    c.materials.iter_mut().for_each(|m| m.picture = None);
    (c.materials[0].picture, c.materials[0].alpha) = (Some(0), Alpha::Cutout);
    c.materials[1].surface_picture = Some(1);
    c.materials[2].picture = Some(2);
    c.materials[2].normal_picture = Some(3);
    c.materials[3].picture = Some(5);
    c
}
fn seen(p: &Picture) -> image::RgbaImage {
    let i = match super::pictures::pixels(&p.data) {
        Some(both) => {
            let (pixels, (w, h)) = both.unwrap();
            image::RgbaImage::from_raw(w, h, pixels).unwrap()
        }
        None => image::load_from_memory(&p.data).unwrap().into_rgba8(),
    };
    assert_eq!(i.dimensions(), (p.width, p.height));
    i
}

#[test]
fn pictures_come_small_and_then_as_the_engine_would_have_them() {
    let c = painted();
    let (list, parts) = super::pack(&c, GO).unwrap();
    // What nobody shows is not sent, nor what is no picture; the one on most of it goes first.
    let mut sharp: Vec<u16> = list.sections.iter().filter_map(|s| if let Part::Sharp(p) = s.part { Some(p) } else { None }).collect();
    let covers = covers(&c);
    assert!(sharp.is_sorted_by(|a, b| covers[usize::from(*a)] >= covers[usize::from(*b)]), "{sharp:?} {covers:?}");
    sharp.sort_unstable();
    assert_eq!(sharp, [0, 1, 2, 3]);
    let first = open(&list, &|i| (i < 2).then(|| parts[i].clone()), GO).unwrap();
    let all = open(&list, &|i| Some(parts[i].clone()), GO).unwrap();
    assert_eq!(first.pictures.iter().map(|p| (p.width, p.height)).collect::<Vec<_>>(), [(175, 125), (256, 256), (150, 100), (187, 137), (0, 0), (0, 0)]);
    assert_eq!(all.pictures.iter().map(|p| (p.width, p.height)).collect::<Vec<_>>(), [(700, 500), (512, 512), (300, 200), (750, 550), (0, 0), (0, 0)]);
    assert!(all.pictures.iter().zip(&c.pictures).all(|(a, b)| a.linear == b.linear) && all.pictures[2].data == c.pictures[2].data);
    // See-through places are exactly where they were, and the pink nobody sees is not mixed into the green beside it.
    let (was, is) = (image::load_from_memory(&c.pictures[0].data).unwrap().into_rgba8(), seen(&all.pictures[0]));
    for (a, b) in was.pixels().zip(is.pixels()) {
        assert_eq!(a[3], b[3]);
        assert!(a[3] == 0 || (0..3).all(|k| a[k].abs_diff(b[k]) < 8), "{a:?} {b:?}");
    }
    // Where the fourth number is a number of its own, nothing of the colours is changed for it.
    let (was, is) = (image::load_from_memory(&c.pictures[1].data).unwrap().into_rgba8(), seen(&all.pictures[1]));
    let off: u64 =
        was.pixels().zip(is.pixels()).map(|(a, b)| (0..3).map(|k| u64::from(a[k].abs_diff(b[k]))).sum::<u64>() + 1000 * u64::from(a[3] != b[3])).sum();
    assert!(off < 3 * 512 * 512 * 4, "{off}");
    // Directions keep their colours though the picture says nothing is seen of them.
    assert!(seen(&all.pictures[3]).pixels().all(|p| p[2] > 240 && p[3] == 255));
}

#[test]
fn pictures_that_are_not_what_they_should_be_are_refused() {
    let c = painted();
    let (list, parts) = super::pack(&c, GO).unwrap();
    let at = |p: u16| list.sections.iter().position(|s| s.part == Part::Sharp(p)).unwrap();
    let with = |i: usize, bytes: Vec<u8>| {
        let (mut list, mut parts) = (list.clone(), parts.clone());
        list.sections[i] = Section::of(list.sections[i].part, &bytes);
        parts[i] = bytes;
        open(&list, &|i| Some(parts[i].clone()), GO)
    };
    assert!(with(at(2), jpeg(400, 300)).is_ok());
    let apart = |a: &[u8], b: &[u8]| [&b"N4AP"[..], &(a.len() as u32).to_le_bytes(), a, b].concat();
    let grey = |w, h| {
        let mut out = vec![];
        image::GrayImage::new(w, h).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    };
    assert!(with(at(2), apart(&jpeg(30, 20), &grey(30, 20))).is_ok());
    // One that says 60,000 each way: known by its first lines.
    let mut vast = jpeg(64, 64);
    let sof = vast.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    vast[sof + 5..sof + 9].copy_from_slice(&[0xea, 0x60, 0xea, 0x60]);
    let mut vast_grey = grey(30, 20);
    vast_grey[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
    for (what, bytes) in [
        ("too large", jpeg(1025, 4)),
        ("far too large", vast.clone()),
        ("a PNG", png(30, 20, |_, _| [1; 4])),
        ("nothing", vec![]),
        ("no picture", b"<svg/>".to_vec()),
        ("two sizes", apart(&jpeg(30, 20), &grey(20, 30))),
        ("two JPEGs", apart(&jpeg(30, 20), &jpeg(30, 20))),
        ("a part that is vast", apart(&jpeg(30, 20), &vast_grey)),
        ("a part cut short", b"N4AP\xff\xff\xff\xff123".to_vec()),
    ] {
        // (On this thread, where what is set aside is counted.)
        let (got, used) = most(|| super::pictures::whole(&bytes, false, super::pictures::SHARP));
        assert!(got.is_err() && with(at(2), bytes).is_err(), "{what}");
        assert!(used < 1 << 20, "{what}: {used}");
    }
    // Small ones may not be as large as sharp ones, nor more or fewer than it has.
    let one = |b: &[u8]| [&(b.len() as u32).to_le_bytes()[..], b].concat();
    let none = [0u8; 4];
    assert!(with(1, [&none[..]; 6].concat()).is_ok());
    assert!(with(1, [&none[..]; 7].concat()).is_err() && with(1, [&none[..]; 5].concat()).is_err());
    let six = |b: Vec<u8>| [&none[..], &none, &b, &none, &none, &none].concat();
    let small = |b: Vec<u8>| {
        let (mut list, bytes) = (list.clone(), six(one(&b)));
        list.sections[1] = Section::of(Part::Small, &bytes);
        open(
            &list,
            &|i| match i {
                0 => Some(parts[0].clone()),
                1 => Some(bytes.clone()),
                _ => None,
            },
            GO,
        )
    };
    assert!(small(jpeg(256, 256)).is_ok() && small(jpeg(257, 10)).is_err());
    // A section that is not the list's, an avatar that is not, and a picture it does not have.
    assert!(open(&list, &|i| Some(if i == 2 { jpeg(9, 9) } else { parts[i].clone() }), GO).is_err());
    let mut other = list.clone();
    other.avatar = "avtr_another".into();
    assert!(open(&other, &|i| Some(parts[i].clone()), GO).is_err());
    let mut more = list.clone();
    more.sections[2].part = Part::Sharp(6);
    assert!(open(&more, &|i| Some(parts[i].clone()), GO).is_err());
}

#[test]
fn n4n0s_own_parts_stay_behind() {
    let mut c = character(Build::HUMAN);
    c.avatar_id = "avtr_made-up".into();
    let mut card = c.meshes[0].clone();
    card.name = "N4N0 card".into();
    card.submeshes.iter_mut().for_each(|s| s.material = c.materials.len());
    c.materials.push(Material { name: "N4N0 card".into(), ..Default::default() });
    c.meshes.push(card);
    let (list, parts) = super::pack(&c, GO).unwrap();
    let back = open(&list, &|i| Some(parts[i].clone()), GO).unwrap();
    // Its place stays: what is switched off is known by place and name.
    assert!(back.meshes.len() == 2 && back.meshes[1].name == "N4N0 card" && back.meshes[1].positions.is_empty() && !back.meshes[0].positions.is_empty());
}
