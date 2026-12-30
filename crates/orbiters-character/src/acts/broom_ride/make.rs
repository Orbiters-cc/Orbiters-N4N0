//! What is in the sky with it, made once: the broom, its stirrups and its ribbon, a small winged ball, a candle, leaves.
//! The broom lies along x: its nose toward -x, its twigs toward +x, the seat about x = 0.
use crate::acts::sculpt::*;
use crate::thing::{Material, Mesh};
use crate::acts::kit::*;
use std::f32::consts::TAU;
use std::sync::{Arc, OnceLock};

/// Where the handle ends in its curl, where the twigs are tied, and where their tips are.
pub const NOSE: f32 = -0.60;
pub const TIED: f32 = 0.27;
pub const TIPS: f32 = 0.76;

/// The middle of the handle at `x`: grown, not turned; a shallow saddle in the middle, the nose rising.
pub fn shaft(x: f32) -> Vec3 {
    let up = ((-x - 0.12).max(0.0) / 0.48).powi(2) * 0.085;
    let y = up + 0.011 * (x * 9.0 + 0.6).sin() + 0.005 * (x * 23.0).sin() - 0.012 * (-(x * 5.0).powi(2)).exp();
    let z = 0.012 * (x * 7.5 + 1.9).sin() + 0.004 * (x * 19.0 + 0.4).sin();
    vec3(x, y, z)
}
/// And how thick it is.
pub fn thick(x: f32) -> f32 {
    let knots = [(-0.31, 0.0040, 26.0), (0.135, 0.0035, 30.0), (-0.47, 0.0035, 34.0)].iter().map(|(a, h, s)| h * (-((x - a) * s).powi(2)).exp()).sum::<f32>();
    let taper = 0.0215 - 0.0050 * span(-x, 0.10, 0.60) + 0.0030 * span(x, 0.10, 0.27);
    taper + knots + 0.0008 * (x * 71.0).sin()
}

const WOOD: Vec3 = vec3(0.30, 0.135, 0.060);
const BRASS: Vec3 = vec3(0.86, 0.58, 0.22);

fn handle() -> Arc<Mesh> {
    let mut c = Clay::default();
    c.of(Material { picture: Some(wood()), rough: 0.42, color: Vec4::ONE, ..Material::default() });
    // The handle, and at its nose a curl like a fern's.
    let mut path: Vec<Vec3> = (0..46).map(|i| shaft(0.30 + (NOSE - 0.30) * i as f32 / 45.0)).collect();
    let way = (path[45] - path[44]).normalize();
    let mut at = path[45];
    let (mut turn, long) = (0.0f32, 26);
    for i in 0..long {
        let k = i as f32 / (long - 1) as f32;
        turn += 0.075 + 0.36 * k * k;
        at += Quat::from_rotation_z(-turn) * way * (0.0145 - 0.0075 * k);
        path.push(at + Vec3::Z * 0.004 * k);
    }
    let p = path.clone();
    c.tube(&path, 12, |i, a| {
        let x = p[i].x;
        let k = i.saturating_sub(45) as f32 / long as f32;
        let r = if i < 46 { thick(x) } else { thick(NOSE) * (1.0 - 0.62 * k) + 0.004 * smooth((k - 0.8) / 0.2) };
        // Cut by hand: long flat facets, not a pipe.
        let cut = 1.0 + 0.045 * (a * 5.0 + x * 6.0).sin() + 0.025 * (a * 3.0 - x * 17.0).sin();
        // Darker where hands never rub it: under it and in the curl; worn light at the seat.
        let worn = 0.35 * (-(x * 4.2).powi(2)).exp() + 0.18 * (-((x + 0.36) * 9.0).powi(2)).exp();
        (r * cut * if i == 0 { 0.9 } else { 1.0 }, WOOD * (0.86 + worn - 0.30 * k))
    });
    // A few cuts filled with brass near the nose: a row of small stars' rays, nothing that means anything.
    c.of(metal(BRASS, 0.26));
    let band = |c: &mut Clay, x: f32, wide: f32, high: f32| {
        let from = c.mark();
        let r = thick(x);
        // Rounded at both edges, a groove in the middle, hammered.
        let side = [(0.0, -0.5), (0.9, -0.5), (1.0, -0.36), (0.94, -0.10), (0.94, 0.10), (1.0, 0.36), (0.9, 0.5), (0.0, 0.5)].map(|(k, y): (f32, f32)| (r * 0.9 + (high + r * 0.12) * k, y * wide));
        c.lathe(&side, 14, |i, a, at| (at * vec3(1.0, 1.0, 1.0) * (1.0 + 0.010 * (a * 7.0 + i as f32).sin()), Vec3::ONE * if i == 3 || i == 4 { 0.55 } else { 1.0 }));
        let way = (shaft(x + 0.01) - shaft(x - 0.01)).normalize();
        c.moved_since(from, shaft(x), Quat::from_rotation_arc(Vec3::Y, way));
    };
    band(&mut c, -0.535, 0.030, 0.0055);
    band(&mut c, -0.500, 0.010, 0.0040);
    band(&mut c, -0.115, 0.018, 0.0050);
    band(&mut c, 0.085, 0.018, 0.0050);
    band(&mut c, 0.222, 0.026, 0.0075);
    // The nails' heads on the wide ones.
    for (x, r) in [(-0.535, 0.0245), (0.222, 0.0335)] {
        for k in 0..5 {
            let a = k as f32 / 5.0 * TAU + 0.4;
            let from = c.mark();
            c.lathe(&[(0.0042, 0.0), (0.0036, 0.0026), (0.0, 0.0038)], 7, |_, _, at| (at, Vec3::ONE));
            let out = vec3(0.0, a.sin(), a.cos());
            c.moved_since(from, shaft(x) + out * (r - 0.002), Quat::from_rotation_arc(Vec3::Y, out));
        }
    }
    // Cord wound round for the front hand, and leather for the seat's end.
    c.of(matte(vec3(0.050, 0.120, 0.115), 0.78));
    let wound = |c: &mut Clay, from: f32, to: f32, turns: f32, r: f32| {
        let n = (turns * 8.0) as usize;
        let path: Vec<Vec3> = (0..n)
            .map(|i| {
                let k = i as f32 / (n - 1) as f32;
                let (x, a) = (from + (to - from) * k, k * turns * TAU);
                shaft(x) + vec3(0.0, a.cos(), a.sin()) * (thick(x) + r * 0.55)
            })
            .collect();
        c.tube(&path, 4, |i, a| (r, Vec3::ONE * (0.72 + 0.28 * a.cos() + 0.12 * chance(i as u32 / 3, 4, 1))));
    };
    wound(&mut c, -0.455, -0.295, 13.0, 0.0062);
    // Three leaves that still grow on it.
    c.of(Material { rough: 0.55, color: vec4(0.10, 0.30, 0.085, 1.0), ..Material::default() });
    for (x, a, s) in [(-0.225, 0.9, 1.0), (-0.205, 2.0, 0.72), (0.165, 0.35, 0.85)] {
        let (a, s): (f32, f32) = (a, s);
        let from = c.mark();
        leaf_into(&mut c, 0.058 * s, 0.024 * s, 0.35);
        let out = vec3(-0.75, a.sin(), a.cos() * 0.6).normalize();
        c.moved_since(from, shaft(x) + vec3(0.0, a.sin(), a.cos()) * thick(x) * 0.9, Quat::from_rotation_arc(Vec3::X, out));
    }
    c.done()
}

/// A leaf along +x from the origin, its middle rib a groove, curled by `curl`.
fn leaf_into(c: &mut Clay, long: f32, wide: f32, curl: f32) {
    c.skin(7, 5, false, |i, j| {
        let (u, v) = (i as f32 / 6.0, j as f32 / 2.0 - 1.0);
        let w = wide * (u * std::f32::consts::PI).sin().powf(0.75) * (1.0 - 0.35 * u);
        let y = curl * long * (u * u * 0.7 - 0.1) + v.abs() * w * 0.45;
        Point::new(vec3(u * long, y, v * w), Vec3::ONE * (0.72 + 0.4 * v.abs() - 0.15 * u))
    });
}

/// The twigs in three bundles, which move a little apart in the wind: the core, the upper and the lower ones.
const TWIGS: u32 = 124;
fn twigs(which: u32) -> Arc<Mesh> {
    let mut c = Clay::default();
    c.of(matte(Vec3::ONE, 0.70));
    let at = shaft(TIED - 0.02);
    // What is thick at the tie goes out and closes again: swept, as if the wind had combed it.
    let swell = |k: f32| 0.030 + 0.062 * (k * std::f32::consts::PI * 0.86).sin().powf(0.85) * (1.0 - 0.28 * k);
    if which == 0 {
        let side: Vec<(f32, f32)> = (0..9).map(|i| i as f32 / 8.0).map(|k| (swell(k) * 0.62 * (1.0 - k.powi(5)), k * (TIPS - TIED - 0.09))).collect();
        let from = c.mark();
        c.lathe(&side, 12, |i, a, p| (p * vec3(1.0 + 0.10 * (a * 6.0).sin(), 1.0, 1.0 + 0.10 * (a * 6.0).sin()), vec3(0.085, 0.045, 0.018) * (0.7 + 0.05 * i as f32)));
        c.moved_since(from, at, Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2));
    }
    for i in 0..TWIGS {
        // Even over the bundle's round, the outer ones first seen.
        let share = (i as f32 + 0.5) / TWIGS as f32;
        let (r, a) = (share.sqrt(), i as f32 * 2.399_963);
        let own = if r < 0.55 { 0 } else if a.sin() > 0.0 { 1 } else { 2 };
        if own != which {
            continue;
        }
        let h = |k: u32| either(i, k, 77);
        let long = (TIPS - TIED) * (0.80 + 0.20 * chance(i, 1, 3) - 0.10 * r);
        let n = 6;
        let loose = if chance(i, 9, 9) > 0.90 { 1.0 } else { 0.0 };
        let path: Vec<Vec3> = (0..n)
            .map(|j| {
                let k = j as f32 / (n - 1) as f32;
                let out = swell(k) * r * (1.0 + 0.10 * h(2) * k + 0.42 * loose * k * k);
                let a = a + 0.50 * h(3) * k + 0.16 * h(20 + j as u32);
                // It hangs a little, and its tips sweep up.
                let hang = -0.020 * (k * std::f32::consts::PI).sin() + 0.026 * k * k * k;
                let bent = vec3(0.0, h(30 + j as u32), h(40 + j as u32)) * 0.0045 * (0.3 + k);
                at + vec3(k * long, hang + out * a.sin(), out * a.cos()) + if j == 0 { Vec3::ZERO } else { bent }
            })
            .collect();
        let warm = vec3(0.42, 0.235, 0.085).lerp(vec3(0.62, 0.41, 0.17), chance(i, 5, 5)) * (0.62 + 0.50 * chance(i, 6, 6));
        let thin = 0.0046 + 0.0022 * chance(i, 7, 7);
        c.rod(&path, 4, |j, a| {
            let k = j as f32 / (n - 1) as f32;
            // Dark where the others shade it: at the tie and inside.
            let shade = (0.30 + 0.70 * smooth(k * 2.4)) * (0.45 + 0.55 * r) * (0.86 + 0.14 * a.sin());
            (thin * (1.0 - 0.62 * k), warm.lerp(vec3(0.72, 0.53, 0.27), 0.5 * k * k) * shade)
        });
        // Every few of them fork.
        if chance(i, 8, 8) > 0.62 && r > 0.4 {
            let (j, s) = (3, 0.09 + 0.05 * chance(i, 11, 1));
            let d = (path[4] - path[3]).normalize() + vec3(0.0, a.sin(), a.cos()) * 0.42;
            let fork: Vec<Vec3> = (0..3).map(|k| path[j] + d * s * (k as f32 / 2.0) - Vec3::Y * 0.006 * (k * k) as f32).collect();
            c.rod(&fork, 3, |k, _| (thin * (0.62 - 0.22 * k as f32), warm * (0.75 + 0.12 * k as f32)));
        }
    }
    if which == 1 {
        // What ties them: turns of cord between two rings.
        c.of(matte(vec3(0.050, 0.120, 0.115), 0.78));
        for (x, r) in [(0.272, 0.0375), (0.284, 0.0395), (0.296, 0.0410), (0.308, 0.0425)] {
            ring_into(&mut c, shaft(TIED) * vec3(0.0, 1.0, 1.0) + Vec3::X * x, r, 0.0066);
        }
        c.of(metal(BRASS, 0.28));
        ring_into(&mut c, shaft(TIED) * vec3(0.0, 1.0, 1.0) + Vec3::X * 0.257, 0.0385, 0.0072);
        ring_into(&mut c, shaft(TIED) * vec3(0.0, 1.0, 1.0) + Vec3::X * 0.324, 0.0470, 0.0072);
    }
    c.done()
}
/// A ring round the broom's length.
fn ring_into(c: &mut Clay, at: Vec3, r: f32, thick: f32) {
    c.skin(17, 6, true, |i, j| {
        let (a, b) = (i as f32 / 16.0 * TAU, j as f32 / 6.0 * TAU);
        let out = vec3(0.0, a.sin(), a.cos());
        Point::new(at + out * (r + thick * b.cos()) + Vec3::X * thick * b.sin(), Vec3::ONE)
    });
}

/// A stirrup under the origin: a loop with a flat tread, its strap's end at the top.
pub const LOOP: f32 = 0.150;
fn stirrup() -> Arc<Mesh> {
    let mut c = Clay::default();
    c.of(metal(BRASS, 0.30));
    let w = 0.082;
    let arch: Vec<Vec3> = line(&[vec3(-w, 0.0, 0.0), vec3(-w * 1.04, 0.045, 0.0), vec3(-w * 0.66, 0.112, 0.0), vec3(0.0, LOOP - 0.006, 0.0), vec3(w * 0.66, 0.112, 0.0), vec3(w * 1.04, 0.045, 0.0), vec3(w, 0.0, 0.0)], 25);
    c.tube(&arch, 7, |i, _| (0.0062 + 0.0016 * ((i as f32 / 24.0) * std::f32::consts::PI).cos().abs(), Vec3::ONE));
    // The tread, longer than wide, a little hollow.
    c.skin(9, 8, true, |i, j| {
        let (u, a) = (i as f32 / 8.0 * 2.0 - 1.0, j as f32 / 8.0 * TAU);
        let deep = 0.024 * (1.0 - 0.30 * u * u) * if i == 0 || i == 8 { 0.1 } else { 1.0 };
        Point::new(vec3(u * w * 1.03, -0.006 + a.sin() * 0.0060 - 0.004 * (1.0 - u * u), a.cos() * deep), Vec3::ONE * if a.sin() > 0.5 { 0.7 } else { 1.0 })
    });
    c.done()
}

/// The ball: a small sun of its own making, engraved rings round it, four long clear wings like a dragonfly's.
fn ball() -> Arc<Mesh> {
    let mut c = Clay::default();
    c.of(Material { glow: vec3(0.30, 0.17, 0.03), ..metal(vec3(1.0, 0.72, 0.24), 0.18) });
    let n = 17;
    let side: Vec<(f32, f32)> = (0..n).map(|i| (i as f32 / (n - 1) as f32 * std::f32::consts::PI).sin_cos()).map(|(r, y)| (r, -y)).collect();
    c.lathe(&side, 26, |i, a, p| {
        // Meridians and a belt cut in.
        let cut = (a * 4.0).sin().abs() < 0.16 && (3..14).contains(&i) || i == 8 || i == 5 || i == 11;
        (p * if cut { 0.955 } else { 1.0 }, Vec3::ONE * if cut { 0.45 } else { 1.0 })
    });
    c.done()
}
/// One wing along +x, a ball's radius being 1.
fn wing() -> Arc<Mesh> {
    let mut c = Clay::default();
    c.of(Material { glow: vec3(0.16, 0.13, 0.06), rough: 0.25, metal: 0.25, color: vec4(0.95, 0.86, 0.62, 1.0), ..Material::default() });
    c.skin(9, 5, false, |i, j| {
        let (u, v) = (i as f32 / 8.0, j as f32 / 2.0 - 1.0);
        let w = 0.62 * (u * 0.93 + 0.05).powf(0.65) * (1.0 - u.powi(4)).max(0.0).sqrt();
        let vein = if j == 2 || i % 2 == 0 { 0.62 } else { 1.0 };
        Point::new(vec3(0.8 + 2.7 * u, 0.22 * (u * 2.4).sin() + 0.05 * v * v, w * (v - 0.25 * u)), Vec3::ONE * vein)
    });
    c.done()
}

/// A candle that hangs in the air: its wick at y = 0, wax that has run down, 0.24 long.
fn candle(seed: u32) -> Arc<Mesh> {
    let mut c = Clay::default();
    // Light from its flame comes through at the top.
    c.of(Material { rough: 0.55, color: vec4(0.80, 0.68, 0.46, 1.0), glow: vec3(0.16, 0.075, 0.018), ..Material::default() });
    let long = 0.15 + 0.10 * chance(seed, 1, 1);
    let side = [(0.004, -0.016), (0.014, -0.017), (0.019, -0.010), (0.0225, -0.017), (0.0235, -0.034), (0.0225, -0.06), (0.0215, -0.10), (0.0215, -0.5), (0.0195, -1.0), (0.0, -1.0)];
    let side: Vec<(f32, f32)> = side.iter().map(|&(r, y)| (r, if y < -0.2 { y * long } else { y })).collect();
    c.lathe(&side, 16, |i, a, p| {
        // Runs of wax, each of its own length.
        let run = (0..5).map(|k| { let d = ((a / TAU - chance(seed, k, 2) + 1.5).rem_euclid(1.0) - 0.5) * 16.0; (-d * d).exp() * f32::from(u8::from(i as f32 <= 4.5 + 3.0 * chance(seed, k, 4))) }).sum::<f32>().min(1.0);
        let out = if (3..9).contains(&i) { 1.0 + 0.22 * run } else { 1.0 };
        (p * vec3(out, 1.0, out), vec3(1.0, 0.92, 0.80) * (1.0 - 0.62 * span(-p.y, 0.02, long)))
    });
    c.of(matte(vec3(0.03, 0.02, 0.015), 0.9));
    c.tube(&[vec3(0.0, -0.018, 0.0), vec3(0.001, -0.006, 0.0), vec3(0.004, 0.004, 0.001)], 4, |_, _| (0.0016, Vec3::ONE));
    c.done()
}

fn leaf(k: usize) -> Arc<Mesh> {
    let mut c = Clay::default();
    let color = [vec4(0.62, 0.24, 0.045, 1.0), vec4(0.70, 0.42, 0.08, 1.0), vec4(0.40, 0.10, 0.045, 1.0)][k % 3];
    c.of(Material { rough: 0.62, color, ..Material::default() });
    leaf_into(&mut c, 0.095, 0.034, 0.5);
    c.of(matte(vec3(0.20, 0.10, 0.04), 0.8));
    c.tube(&[vec3(-0.03, 0.004, 0.0), vec3(-0.012, 0.0, 0.0), vec3(0.03, 0.0, 0.0)], 3, |i, _| (0.0018 - 0.0004 * i as f32, Vec3::ONE));
    c.done()
}

pub struct Made {
    pub handle: Arc<Mesh>,
    pub twigs: [Arc<Mesh>; 3],
    pub stirrup: Arc<Mesh>,
    pub ball: Arc<Mesh>,
    pub wing: Arc<Mesh>,
    pub candles: [Arc<Mesh>; 3],
    pub leaves: [Arc<Mesh>; 3],
}
pub fn made() -> &'static Made {
    static MADE: OnceLock<Made> = OnceLock::new();
    MADE.get_or_init(|| Made {
        handle: handle(),
        twigs: [0, 1, 2].map(twigs),
        stirrup: stirrup(),
        ball: ball(),
        wing: wing(),
        candles: [1, 2, 3].map(candle),
        leaves: [0, 1, 2].map(leaf),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_light_and_whole() {
        let clock = std::time::Instant::now();
        let m = super::made();
        println!("made in {:?}", clock.elapsed());
        let broom: usize = [&m.handle, &m.stirrup].into_iter().chain(&m.twigs).map(|m| m.indices.len() / 3).sum();
        println!("broom {broom}, ball {}, wing {}, candle {}, leaf {}", m.ball.indices.len() / 3, m.wing.indices.len() / 3, m.candles[0].indices.len() / 3, m.leaves[0].indices.len() / 3);
        assert!(broom < 12_000);
        for m in [&m.handle, &m.stirrup, &m.ball, &m.wing].into_iter().chain(&m.twigs).chain(&m.candles).chain(&m.leaves) {
            assert!(m.positions.iter().chain(&m.normals).all(|p| p.is_finite()));
        }
    }
}
