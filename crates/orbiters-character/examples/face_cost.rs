//! What a person's own face costs on the avatar worn: every tracked shape moving at every picture, each of as many corners as asked for (a face of
//! people's avatars: some thousands), and hearing a voice. `cargo run --release -p orbiters-character --example face_cost -- 3000`.
use orbiters_character::face::Faces;
use orbiters_character::format::Shape;
use orbiters_character::glam::Vec3;
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::morphed::Moved;
use orbiters_character::skeleton::Skeleton;
use orbiters_character::speech::{Ear, Mouth, RATE};
use orbiters_character::tracked::{KEYS, Told, Tracked};
use std::time::Instant;

fn main() {
    let corners: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(3000);
    let mut c = character(Build::HUMAN);
    let m = &mut c.meshes[0];
    // Corners of its own for a face that is finer than the made-up one's.
    let (last, more) = (m.positions.len(), 4 * corners);
    for _ in 0..more {
        m.positions.push(m.positions[0]);
        m.normals.push(m.normals[0]);
        m.uvs.push(m.uvs[0]);
        m.joints.push(m.joints[0]);
        m.weights.push(m.weights[0]);
        if !m.tangents.is_empty() {
            m.tangents.push(m.tangents[0]);
        }
    }
    let names: Vec<&str> = KEYS.iter().map(|k| k.1).filter(|n| !n.starts_with("EyeLook") && !n.ends_with("Morph") && !n.starts_with("TongueStep")).collect();
    m.shapes = names
        .iter()
        .enumerate()
        .map(|(k, n)| Shape {
            name: (*n).into(),
            weight: 0.0,
            offsets: (0..corners).map(|i| ((last + (k * 97 + i) % more) as u32, Vec3::splat(0.01), Vec3::splat(0.1))).collect(),
        })
        .collect();
    let (s, faces, tracked) = (Skeleton::new(&c.skeleton), Faces::find(&c), Tracked::find(&c));
    let morphs = Model::new(&c, &s, &faces, 0.0).unwrap().morphs;
    let (mut moved, mut whole, mut out) = (Moved::default(), vec![], vec![]);
    for (what, still) in [("all of it moves", 0.0), ("a face at rest", 1.0)] {
        let (mut now, mut before, mut sent) = (vec![], vec![], 0);
        for i in 0..2000 {
            let t = i as f32 / 90.0;
            let mut told = Told::default();
            told.0
                .iter_mut()
                .enumerate()
                .for_each(|(k, v)| *v = 0.3 + (1.0 - still) * 0.3 * (t * (3.0 + k as f32 * 0.1)).sin() + still * 0.0005 * (t * 40.0 + k as f32).sin());
            let began = Instant::now();
            out.clear();
            tracked.weights(&told, &mut out);
            sent += moved.go(&morphs, &out).len();
            now.push(began.elapsed().as_secs_f64() * 1e3);
            let began = Instant::now();
            morphs.fill(&out, &mut whole);
            before.push(began.elapsed().as_secs_f64() * 1e3);
        }
        now.sort_by(f64::total_cmp);
        before.sort_by(f64::total_cmp);
        println!(
            "{what}: {} shapes of {corners} corners, {:.3} ms a picture (99 of 100 under {:.3}); all of it anew {:.3}; {} KB of {} to the card",
            names.len(),
            now[1000],
            now[1980],
            before[1000],
            sent * 32 / 2000 / 1024,
            morphs.slots * 32 / 1024
        );
    }
    let mut ear = Ear::new();
    let sound: Vec<f32> = (0..RATE * 10).map(|i| (i as f32 * 0.05).sin() * 0.1 + (i as f32 * 0.4).sin() * 0.03).collect();
    let began = Instant::now();
    ear.hear(sound);
    println!("a voice heard: {:.2} % of a core", began.elapsed().as_secs_f64() * 10.0);
    let mut mouth = Mouth::find(&c);
    mouth.go(0.01, Some(ear.visemes()), &mut out);
    println!("the shapes in memory: {} KB, on the card {} KB", names.len() * corners * 28 / 1024, morphs.slots * 32 / 1024);
}
