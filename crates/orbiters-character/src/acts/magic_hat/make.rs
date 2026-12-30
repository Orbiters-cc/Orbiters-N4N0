//! The magician's things, made once: a silk top hat that is open and lined, and a wand. The hat stands on its crown as it is
//! held here: its mouth is up, at [`MOUTH`].
use crate::acts::sculpt::*;
use crate::thing::{Material, Mesh};
use crate::acts::kit::*;
use std::f32::consts::TAU;
use std::sync::{Arc, OnceLock};

pub const MOUTH: f32 = 0.135;
pub const BRIM: f32 = 0.196;
/// How wide its mouth is inside, from the middle.
pub const WIDE: f32 = 0.104;

const GOLD: Vec3 = vec3(0.90, 0.62, 0.22);

/// The crown's side: a waist, wider where it is closed.
fn crown(y: f32) -> f32 {
    let k = (y + MOUTH) / (2.0 * MOUTH);
    0.108 + 0.020 * (1.0 - k).powi(2) + 0.006 * k * k
}
/// The brim: its sides rolled over toward the crown, front and back a little the other way.
fn brim(r: f32, a: f32) -> f32 {
    let k = ((r - 0.112) / (BRIM - 0.112)).clamp(0.0, 1.2);
    MOUTH - 0.046 * k.powf(1.7) * a.cos().powi(2) + 0.012 * k * a.sin().powi(2)
}

fn hat() -> Arc<Mesh> {
    let mut c = Clay::default();
    // Silk, brushed round: a long soft shine.
    c.of(Material { rough: 0.33, plush: 0.55, color: vec4(0.020, 0.022, 0.034, 1.0), ..Material::default() });
    let mut side = vec![(0.0, -MOUTH - 0.004), (0.070, -MOUTH - 0.004), (0.112, -MOUTH - 0.001), (0.1235, -MOUTH + 0.004)];
    side.extend((0..11).map(|i| -MOUTH + 0.011 + (2.0 * MOUTH - 0.011) * i as f32 / 10.0).map(|y| (crown(y), y)));
    c.lathe(&side, 40, |_, _, at| (at, Vec3::ONE));
    // The brim: over, round its edge, and back under to the crown.
    let ring = [0.112, 0.126, 0.146, 0.168, 0.186, BRIM];
    let n = ring.len();
    c.skin(2 * n + 1, 48, true, |i, j| {
        let a = j as f32 / 48.0 * TAU;
        let (r, y) = if i < n { (ring[i], 0.0050) } else if i == n { (BRIM + 0.0052, 0.0) } else { (ring[2 * n - i], -0.0050) };
        Point::new(vec3(r * a.cos(), brim(r, a) + y, r * 1.06 * a.sin()), Vec3::ONE)
    });
    // A bound edge.
    c.of(Material { rough: 0.45, plush: 0.2, color: vec4(0.045, 0.048, 0.070, 1.0), ..Material::default() });
    c.skin(49, 6, true, |i, j| {
        let (a, b) = (i as f32 / 48.0 * TAU, j as f32 / 6.0 * TAU);
        let r = BRIM + 0.0015 + 0.0082 * b.cos();
        Point::new(vec3(r * a.cos(), brim(BRIM, a) + 0.0082 * b.sin(), r * 1.06 * a.sin()), Vec3::ONE)
    });
    // Satin lining in pleats, darker and darker the deeper it is.
    c.of(Material { rough: 0.40, color: vec4(0.30, 0.020, 0.075, 1.0), ..Material::default() });
    let deep = [(0.1135, MOUTH + 0.004), (0.1075, MOUTH - 0.004), (WIDE + 0.0015, MOUTH - 0.030), (WIDE, 0.05), (WIDE, -0.02), (WIDE - 0.002, -0.08), (WIDE - 0.006, -0.120), (0.05, -0.127), (0.0, -0.127)];
    c.lathe(&deep, 48, |i, a, at| {
        let pleat = if (2..7).contains(&i) { 1.0 - 0.022 * (a * 16.0).sin().max(0.0) } else { 1.0 };
        (at * vec3(pleat, 1.0, pleat), Vec3::ONE * [1.0, 0.95, 0.70, 0.42, 0.22, 0.10, 0.05, 0.04, 0.03][i] * (0.85 + 0.15 * (a * 16.0).sin()))
    });
    // The ribbon round the crown, by the brim, with a flat bow at its side and a star pinned to that.
    c.of(Material { rough: 0.36, color: vec4(0.018, 0.235, 0.165, 1.0), ..Material::default() });
    let band = [(0.0, 0.062), (0.0040, 0.0625), (0.0048, 0.070), (0.0042, 0.090), (0.0048, 0.110), (0.0040, 0.1175), (0.0, 0.118)];
    c.lathe(&band.map(|(r, y)| (crown(y) + r, y)), 40, |i, _, at| (at, Vec3::ONE * if i == 3 { 0.88 } else { 1.0 }));
    let bow = |s: f32| {
        move |i: usize, j: usize| {
            let (u, v) = (i as f32 / 8.0, j as f32 / 4.0 * 2.0 - 1.0);
            let wide = 0.010 + 0.017 * (u * 1.25).min(1.0).powf(0.8);
            let a = s * u * 0.44;
            let r = crown(0.09) + 0.006 + 0.013 * (u * std::f32::consts::PI).sin() + 0.003 * (v * 4.0).cos() * u;
            Point::new(vec3(r * a.sin(), 0.090 + v * wide + 0.004 * u * s, r * a.cos()), Vec3::ONE * (0.72 + 0.28 * u + 0.12 * (v * 5.0).cos()))
        }
    };
    c.skin(9, 5, false, bow(1.0));
    c.skin(9, 5, false, bow(-1.0));
    c.of(metal(GOLD, 0.24));
    let from = c.mark();
    c.skin(3, 10, true, |i, j| {
        let a = j as f32 / 10.0 * TAU;
        let r = [0.0, if j % 2 == 0 { 0.0165 } else { 0.0072 }, if j % 2 == 0 { 0.0165 } else { 0.0072 }][i];
        Point::new(vec3(r * a.sin(), r * a.cos(), [0.0065, 0.0, -0.002][i]), Vec3::ONE)
    });
    c.moved_since(from, vec3(0.0, 0.090, crown(0.09) + 0.0135), Quat::IDENTITY);
    for y in [0.0595, 0.1205] {
        c.skin(41, 5, true, |i, j| {
            let (a, b) = (i as f32 / 40.0 * TAU, j as f32 / 5.0 * TAU);
            let r = crown(y) + 0.0018 + 0.0022 * b.cos();
            Point::new(vec3(r * a.cos(), y + 0.0022 * b.sin(), r * a.sin()), Vec3::ONE)
        });
    }
    c.done()
}

/// Along +z from the hand's middle: its handle behind, its tip ahead.
pub const TIP: f32 = 0.335;
fn wand() -> Arc<Mesh> {
    let mut c = Clay::default();
    let rod = |c: &mut Clay, side: &[(f32, f32)]| {
        let from = c.mark();
        c.lathe(side, 12, |_, _, at| (at, Vec3::ONE));
        c.moved_since(from, Vec3::ZERO, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
    };
    c.of(Material { rough: 0.22, color: vec4(0.018, 0.018, 0.026, 1.0), ..Material::default() });
    rod(&mut c, &[(0.0100, -0.045), (0.0098, 0.10), (0.0088, TIP - 0.075)]);
    c.of(Material { rough: 0.30, color: vec4(0.72, 0.68, 0.58, 1.0), ..Material::default() });
    rod(&mut c, &[(0.0, -0.092), (0.0085, -0.091), (0.0108, -0.086), (0.0108, -0.045)]);
    rod(&mut c, &[(0.0094, TIP - 0.075), (0.0090, TIP - 0.004), (0.0070, TIP), (0.0, TIP + 0.001)]);
    c.of(metal(GOLD, 0.22));
    for z in [-0.045, TIP - 0.077] {
        rod(&mut c, &[(0.0095, z - 0.005), (0.0128, z - 0.004), (0.0128, z + 0.004), (0.0095, z + 0.005)]);
    }
    c.done()
}

pub struct Made {
    pub hat: Arc<Mesh>,
    pub wand: Arc<Mesh>,
}
pub fn made() -> &'static Made {
    static MADE: OnceLock<Made> = OnceLock::new();
    MADE.get_or_init(|| Made { hat: hat(), wand: wand() })
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_light_and_whole() {
        let m = super::made();
        println!("hat {}, wand {}", m.hat.indices.len() / 3, m.wand.indices.len() / 3);
        assert!(m.hat.indices.len() / 3 < 8_000);
        assert!([&m.hat, &m.wand].iter().all(|m| m.positions.iter().chain(&m.normals).all(|p| p.is_finite())));
    }
}
