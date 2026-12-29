//! The towel's cost and how deep it gets into the body: `cloth <file|human|small|digitigrade> [--each] [--fps 60]`.
use orbiters_character::glam::Vec3;
use orbiters_character::acts::act;
use orbiters_character::cloth::{Skin, check::Flesh};
use orbiters_character::format::Character;
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::Rig;
use orbiters_character::touch::Spot;
use std::sync::Arc;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let value = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).and_then(|x| x.parse::<f32>().ok());
    let c = match a[0].as_str() {
        "human" => character(Build::HUMAN),
        "small" => character(Build::SMALL),
        "digitigrade" => character(Build::DIGITIGRADE),
        f => Character::read(&std::fs::read(f).unwrap()).unwrap(),
    };
    let (rig, skel) = Rig::new(&c).unwrap();
    let model = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
    let t = Instant::now();
    let skin = Skin::new(&model, &rig, &skel);
    println!("skin: {} places in {:.1} ms, of {} triangles", skin.as_ref().map_or(0, |s| s.len()), t.elapsed().as_secs_f32() * 1e3, model.indices.len() / 3);
    let mut flesh = Flesh::new(&model, &rig, &skel);
    let bare = a.iter().any(|x| x == "--bare");
    let mut p = Player::new(&c, Arc::new(rig), skel, model.binds.clone(), act("rainy-day").unwrap());
    p.has_body(if bare { None } else { skin });
    let fps = value("--fps").unwrap_or(60.0);
    let u = p.rig.unit;
    // (when, where, by, seconds, wish)
    type Do = (f32, Spot, Vec3, f32, &'static str);
    let v = Vec3::new;
    let does: Vec<Do> = vec![
        (9.0, Spot::ShoulderL, Vec3::ZERO, 0.09, ""),
        (10.6, Spot::Chest, Vec3::ZERO, 0.09, ""),
        (12.0, Spot::HandR, v(0.55, 0.15, 0.25), 1.2, ""),
        (15.0, Spot::HandL, v(-0.6, 0.1, 0.2), 1.2, ""),
        (18.0, Spot::Head, Vec3::ZERO, 0.09, "shakes-the-water-off"),
        (21.0, Spot::Head, v(0.1, -0.35, 0.35), 1.3, ""),
        (24.0, Spot::Chest, Vec3::ZERO, 0.09, "turns-its-back"),
        (32.5, Spot::Back, Vec3::ZERO, 0.09, "dries-its-neck"),
    ];
    if a.iter().any(|x| x == "--still") {
        // Every point's jerk from frame to frame while nobody touches it.
        p.seek(10.0);
        let get = |p: &Player| p.cloth().unwrap().points().iter().map(|p| Vec3::from(*p)).collect::<Vec<_>>();
        let (mut x, mut y) = (get(&p), get(&p));
        for _ in 0..60 {
            p.advance(1.0 / fps);
            let z = get(&p);
            let j: Vec<f32> = (0..z.len()).map(|k| (z[k] - 2.0 * y[k] + x[k]).length()).collect();
            let k = (0..j.len()).max_by(|a, b| j[*a].total_cmp(&j[*b])).unwrap();
            if j[k] > 0.004 {
                println!("{:.2} {:.4} (held {:.4} {:.4}) at {},{} {:.3}; {} over .002; {:.3?}", p.time, j[k], j[3 * 7 + 3], j[32 * 7 + 3], k / 7, k % 7, z[k], j.iter().filter(|j| **j > 0.002).count(), p.cloth().unwrap().on(k).map(|o| (o.0, o.1, o.2 as u8)));
            }
            (x, y) = (y, z);
        }
        return;
    }
    let mut t = Instant::now();
    p.advance(0.0);
    println!("first frame {:.1} ms", t.elapsed().as_secs_f32() * 1e3);
    let (mut time, mut next, mut from): (f32, usize, Option<(f32, Vec3)>) = (0.0, 0, None);
    let (mut cost, mut n) = (vec![], 0);
    let mut worst = [(0.0f32, 0.0f32); 3];
    let mut second = [0.0f32; 3];
    while time < 38.0 {
        let dt = 1.0 / fps;
        if let Some((start, at)) = from {
            let (_, _, by, secs, _) = does[next];
            let x = ((time - start) / (secs * 0.6)).min(1.0);
            if by != Vec3::ZERO {
                p.drag(at + by * u * x * x * (3.0 - 2.0 * x));
            }
            if time - start >= secs {
                p.let_go();
                from = None;
                next += 1;
            }
        } else if let Some(d) = does.get(next).filter(|d| time >= d.0) {
            let h = p.aim(d.1);
            p.press(h);
            if !d.4.is_empty() {
                p.touch.wish(d.4);
            }
            from = Some((time, h.at));
        }
        t = Instant::now();
        p.advance(dt);
        let took = t.elapsed().as_secs_f32() * 1e3;
        time += dt;
        n += 1;
        if time > 8.0 {
            cost.push(took);
        }
        if !a.iter().any(|x| x == "--cost") && n % ((fps / 10.0) as i32).max(1) == 0 && let Some(d) = flesh.look(&p) {
            if a.iter().any(|x| x == "--why") && d.deep > 0.012 && time > 5.0 {
                println!("{time:.2} {:.3}, {} places under", d.deep, flesh.under.len());
                flesh.under.sort_by(|a, b| b.1.total_cmp(&a.1));
                for (at, deep) in flesh.under.clone().into_iter().step_by(6).take(3) {
                    let (near, out, bone) = flesh.nearest(at);
                    println!("   {deep:.3} at {at:.2}, skin {:.2} {out:.1} of {}; places {:.2?}", near, p.skel.names.get(bone).cloned().unwrap_or_default(), p.cloth_mut().unwrap().round(near));
                }
            }
            for (k, v) in [d.deep, d.share, d.stretch].into_iter().enumerate() {
                if v > worst[k].0 {
                    worst[k] = (v, time);
                }
                second[k] = second[k].max(v);
            }
            if (time * 2.0) as i32 != ((time - 0.1) * 2.0) as i32 {
                if a.iter().any(|x| x == "--each") {
                    println!("{time:5.1}  deep {:.4} at {:.2}  share {:.3}  stretch {:.3} {:?} {}", second[0], d.at, second[1], second[2], p.cloth().map(|c| c.stretched()), p.touch.shown().reaction);
                }
                second = [0.0; 3];
            }
        }
    }
    if let Some(c) = p.cloth() {
        let n = c.sheet().across;
        let long = c.sheet().long / (c.sheet().rows - 1) as f32 * c.size();
        let rows: Vec<String> = c.points().chunks(n).zip(c.points().chunks(n).skip(1)).map(|(a, b)| format!("{:.0}", (0..n).map(|k| a[k].distance(b[k]) / long * 100.0 - 100.0).fold(f32::MIN, f32::max))).collect();
        println!("longest of each row, percent: {}", rows.join(" "));
    }
    cost.sort_by(f32::total_cmp);
    println!("size {:.3}; a frame of the player, ms: median {:.4}, 99 of 100 {:.4}", p.cloth().map_or(0.0, |c| c.size()), cost[cost.len() / 2], cost[cost.len() * 99 / 100]);
    println!("deepest {:.4} at {:.1}; share {:.3} at {:.1}; stretch {:.3} at {:.1}", worst[0].0, worst[0].1, worst[1].0, worst[1].1, worst[2].0, worst[2].1);
}
