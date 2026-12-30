//! The air it flies through: streaks of wind, candles hanging in the night, leaves carried along, the dust behind the broom, a ribbon.
//! Everything goes by along the broom's own way, from its nose to its twigs.
use super::make::made;
use crate::acts::sculpt::{Clay, Point, chance, either, matte};
use crate::thing::{Bend, MeshProp};
use crate::acts::kit::*;
use std::f32::consts::TAU;

/// How the air goes by now.
#[derive(Clone, Copy)]
pub struct Air {
    /// Counts what has gone by, in passes of the slowest things. Over an idle it comes to a whole number.
    pub gone: f32,
    /// 0 still, 0.4 on its way, 1 a dive.
    pub wind: f32,
    /// How much there is of all this.
    pub there: f32,
    pub time: f32,
}

/// Thin streaks. `every` have to be whole passes in one of [`Air::gone`].
pub fn streaks(f: &mut Frame, broom: &Place, a: Air) {
    let back = (broom.turn * Vec3::X * vec3(1.0, 0.75, 0.55)).normalize();
    for i in 0..15u32 {
        let much = smooth((a.wind * 1.25 - i as f32 / 15.0) * 3.0 + 0.4) * a.there * (0.25 + 0.75 * a.wind);
        if much < 0.02 {
            continue;
        }
        let x = a.gone * (9 + i % 5) as f32 + chance(i, 3, 41);
        // (The pass itself is another one each time, and the same ones again every time round.)
        let (pass, u) = (x.floor() as i64 as u32 % (9 + i % 5) + 97 * i, x.fract());
        let y = 0.12 + 1.95 * chance(pass, 1, 7);
        let z = -0.75 + 1.25 * chance(pass, 2, 7);
        let long = 0.20 + 0.34 * chance(pass, 4, 7) + 0.45 * (a.wind - 0.4).max(0.0);
        let at = vec3(0.0, y, z) + back * (-1.15 + 2.3 * u);
        let out = smooth(u * 5.0) * smooth((1.0 - u) * 4.0);
        let color = vec3(0.62, 0.86, 0.95) * 0.55;
        let points = (0..=6)
            .map(|k| {
                let s = k as f32 / 6.0;
                let p = at + back * long * (s - 0.5) + Vec3::Y * 0.018 * ((s * 2.2 + chance(pass, 5, 7) * 6.0).sin());
                (p, 0.0035 + 0.0045 * (s * std::f32::consts::PI).sin(), color.extend(much * out * 0.55 * (s * std::f32::consts::PI).sin()))
            })
            .collect();
        f.fx.push(Fx::Ribbon(Ribbon { points, add: 1.0, weave: Weave::Soft, time: 0.0 }));
    }
}

/// Candles that hang behind it and drift by; the nearest one's light goes over it.
pub fn candles(f: &mut Frame, a: Air) {
    let m = made();
    let mut light = 0.0;
    let mut lamp = Vec3::ZERO;
    for i in 0..6u32 {
        let u = (a.gone * 2.0 + i as f32 / 6.0 + 0.04 * either(i, 1, 5)).rem_euclid(1.0);
        let far = [0.0, 0.55, 0.2, 0.8, 0.35, 0.65][i as usize];
        let z = -0.85 - 1.5 * far;
        let x = (-0.95 + 1.9 * u) * (1.0 + 0.22 * far);
        let y = [2.17, 0.66, 1.26, 2.10, 0.95, 1.50][i as usize] + 0.022 * (a.time * TAU * (2 + i % 2) as f32 + i as f32 * 1.7).sin();
        let k = smooth(u * 5.0) * smooth((1.0 - u) * 4.0) * a.there;
        if k < 0.02 {
            continue;
        }
        let at = vec3(x, y, z);
        // Its flame leans away from where the wind comes from, and trembles.
        let shake = 0.5 * noise(a.time, 1.0, 90, 200 + i) + 0.5 * noise(a.time, 1.0, 41, 230 + i);
        let mut p = MeshProp::new(&m.candles[i as usize % 3], at, Quat::from_rotation_z(-0.06 + 0.03 * shake)).keyed(40 + u64::from(i));
        (p.opacity, p.size) = (k, Vec3::splat(0.92));
        f.meshes.push(p);
        let flame = at + vec3(0.006 + 0.012 * a.wind, 0.026, 0.0);
        let bright = k * (0.88 + 0.16 * shake);
        for (size, color, add, dot) in [(0.055, vec4(3.0, 1.75, 0.55, 0.95 * bright), 1.0, Dot::Flame), (0.30, vec4(1.0, 0.50, 0.14, 0.20 * bright), 1.0, Dot::Soft)] {
            f.fx.push(Fx::Sprite(Sprite { at: Anchor::At(flame), size: size * (1.0 + 0.10 * shake), angle: -14.0 * a.wind - 6.0 * shake, color, add, dot, ..Sprite::default() }));
        }
        let near = k * (1.0 - far) * (-(x * 1.6).powi(2)).exp();
        light += near;
        lamp += vec3(x, y, 0.55) * near;
    }
    if light > 1e-3 {
        f.light.lamp = lamp / light;
        f.light.lamp_color = vec3(0.34, 0.18, 0.055) * light.min(1.0);
    }
}

/// Leaves the wind carries by, each turning its own way.
pub fn leaves(f: &mut Frame, broom: &Place, a: Air) {
    let m = made();
    let back = (broom.turn * Vec3::X * vec3(1.0, 0.6, 0.5)).normalize();
    for i in 0..5u32 {
        let x = a.gone * (4 + i % 3) as f32 + i as f32 / 5.0;
        let (pass, u) = (x.floor() as i64 as u32 % (4 + i % 3) + 31 * i, x.fract());
        // Not every time.
        let k = smooth(u * 5.0) * smooth((1.0 - u) * 5.0) * a.there * f32::from(u8::from(chance(pass, 8, 3) < 0.35 + 0.65 * a.wind));
        if k < 0.02 {
            continue;
        }
        let y = 0.28 + 1.5 * chance(pass, 1, 9);
        let s = u * 5.0 + chance(pass, 2, 9) * TAU;
        let at = vec3(0.0, y, -0.45 + 0.95 * chance(pass, 3, 9)) + back * (-1.05 + 2.1 * u) + vec3(0.0, 0.055 * s.sin() - 0.12 * u, 0.05 * s.cos());
        let turn = Quat::from_rotation_y(s * 0.8) * Quat::from_rotation_x(s * 1.7) * Quat::from_rotation_z(0.6 * (s * 0.9).sin());
        let mut p = MeshProp::new(&m.leaves[i as usize % 3], at, turn).keyed(50 + u64::from(i));
        p.opacity = k;
        f.meshes.push(p);
    }
}

/// Glitter that stays behind the twigs, each speck from where the broom was then: `ride` answers that, for any moment.
pub fn dust(f: &mut Frame, now: f32, rate: f32, from: f32, ride: impl Fn(f32) -> (Place, Air)) {
    let every = 1.0 / rate;
    let last = (now / every).floor() as i64;
    let first = ((now - 1.5) / every).ceil() as i64;
    for n in first..=last {
        let born = n as f32 * every;
        if born < from {
            continue;
        }
        let i = n.rem_euclid(4096) as u32;
        let (age, life) = (now - born, 0.55 + 0.95 * chance(i, 1, 60).powi(2));
        if age >= life {
            continue;
        }
        let (broom, a) = ride(born);
        let e = |k: u32| either(i, k, 60);
        let back = broom.turn * Vec3::X;
        // On its way the air takes it along, with less and less of the push it began with.
        let gone = (1.0 - (-1.6 * age).exp()) / 1.6;
        let at = broom.point(vec3(0.44 + 0.28 * chance(i, 2, 60), 0.050 * e(3), 0.050 * e(4)))
            + (back * (0.25 + 0.85 * a.wind) + vec3(e(5), e(6), e(7)) * 0.13) * gone
            + vec3(0.02 * (age * 5.0 + e(8) * 3.0).sin(), -0.075 * age * age, 0.0);
        let k = age / life;
        let out = smooth(k * 8.0) * (1.0 - k).powf(0.8) * a.there;
        // It glints: each turns to the light now and then.
        let glint = 0.35 + 0.65 * (0.5 + 0.5 * (age * (9.0 + 6.0 * chance(i, 9, 60)) + e(10) * 3.0).sin()).powi(3);
        let cool = chance(i, 11, 60) > 0.74;
        let c = if cool { vec3(0.55, 1.9, 1.75) } else { vec3(2.7, 1.55, 0.42) }.lerp(vec3(1.4, 0.62, 0.16), if cool { 0.0 } else { k * 0.7 });
        let large = chance(i, 12, 60);
        let (dot, size) = if large > 0.62 { (Dot::Spark, 0.026 + 0.040 * (large - 0.62) / 0.38) } else { (Dot::Soft, 0.010 + 0.008 * large) };
        f.fx.push(Fx::Sprite(Sprite { at: Anchor::At(at), size: size * (1.0 - 0.45 * k) * (1.0 + 0.6 * a.wind * a.wind), angle: 90.0 * e(13) + 60.0 * age, color: c.extend(out * glint), add: 1.0, dot, ..Sprite::default() }));
    }
}

/// A long ribbon tied to the broom where its twigs begin, on the wind.
pub fn ribbon(f: &mut Frame, broom: &Place, a: Air, seen: f32) {
    let mut c = Clay::default();
    c.of(matte(vec3(0.020, 0.170, 0.150), 0.55));
    let (n, w) = (24, 5);
    let t = a.time * TAU;
    let tied = vec3(super::make::TIED - 0.012, 0.030, 0.026);
    for side in 0..2u32 {
        let (long, own) = ([0.56, 0.43][side as usize], side as f32 * 2.1);
        let at = |k: f32| {
            let amp = (0.030 + 0.045 * k) * smooth(k * 3.0) * (1.2 - 0.5 * a.wind);
            let run = k * (7.5 - 1.8 * a.wind) - own;
            vec3(
                k * long * (0.90 + 0.10 * a.wind),
                0.045 * smooth(k * 6.0) + amp * (run - t * 11.0).sin() - (0.16 - 0.14 * a.wind) * k * k + 0.05 * side as f32 * k,
                0.030 * smooth(k * 4.0) + amp * 0.9 * (run * 0.8 - t * 8.0 + 1.0).sin() + 0.09 * k,
            )
        };
        c.skin(n, w, false, |i, j| {
            let (k, v) = (i as f32 / (n - 1) as f32, j as f32 / (w - 1) as f32 * 2.0 - 1.0);
            let half = 0.020 * (0.35 + 0.65 * smooth(k * 5.0));
            // Its end is cut like a swallow's tail, its plane turns along it.
            let k2 = k - 0.075 * smooth((k - 0.80) * 5.0) * (1.0 - v.abs());
            let turn = 0.9 * (k * 5.0 - t * 5.0 + own).sin() + 0.5;
            let edge = if j == 0 || j == w - 1 { vec3(5.5, 1.9, 0.55) } else { Vec3::ONE };
            Point::new(tied + at(k2) + vec3(0.0, turn.cos(), turn.sin()) * half * v, edge * (0.82 + 0.18 * turn.sin()))
        });
    }
    let mut p = MeshProp::new(&c.done(), broom.at, broom.turn).keyed(30);
    p.opacity = seen;
    f.meshes.push(p);
}

/// The broom itself, its twigs shaken by the wind.
pub fn broom(f: &mut Frame, b: &Place, a: Air, seen: f32) {
    let m = made();
    let mut h = MeshProp::new(&m.handle, b.at, b.turn).keyed(10);
    h.opacity = seen;
    f.meshes.push(h);
    let t = a.time * TAU;
    for (k, w) in m.twigs.iter().enumerate() {
        let own = k as f32 * 2.0;
        let mut p = MeshProp::new(w, b.at, b.turn).keyed(11 + k as u64);
        p.opacity = seen;
        let shake = 0.018 + 0.030 * a.wind;
        // Pressed together by speed, open when it slows down; and always a little unrest running out to the tips.
        let open = [0.0, 1.0, -1.0][k] * (0.10 - 0.17 * a.wind);
        p.bends[0] = Bend { at: vec3(0.30, 0.0, 0.0), out: Vec3::X, turn: vec3(0.0, shake * (t * 13.0 + own).sin(), open + shake * (t * 17.0 + own * 1.3).sin()), soft: 0.22 };
        p.bends[1] = Bend { at: vec3(0.48, 0.0, 0.0), out: Vec3::X, turn: vec3(0.0, shake * 1.5 * (t * 23.0 + own - 1.2).sin(), shake * 1.7 * (t * 29.0 + own * 0.7 - 1.0).sin()), soft: 0.24 };
        f.meshes.push(p);
    }
}

/// The small winged ball, about `size` in radius, looking along `way`.
pub fn ball(f: &mut Frame, at: Vec3, way: Vec3, size: f32, time: f32, folded: f32, seen: f32) {
    if seen < 0.01 {
        return;
    }
    let m = made();
    let turn = Quat::from_rotation_y(way.x.atan2(way.z)) * Quat::from_rotation_x((time * 1.3).sin() * 0.12);
    let mut b = MeshProp::new(&m.ball, at, turn * Quat::from_rotation_y(time * 1.2)).keyed(20);
    (b.size, b.opacity) = (Vec3::splat(size), seen);
    f.meshes.push(b);
    // Fast wings are seen where they turn round: at the top and at the bottom of their beat.
    let beat = (time * 21.0 * TAU).sin();
    for k in 0..4 {
        let (side, back) = (if k % 2 == 0 { 1.0 } else { -1.0 }, k / 2);
        let up = (0.25 + 0.62 * beat * if back == 0 { 1.0 } else { -0.8 }) * (1.0 - folded) + 1.15 * folded;
        let sweep = 0.30 + 0.45 * back as f32 + 0.75 * folded;
        let q = turn * Quat::from_rotation_y(if side > 0.0 { sweep } else { std::f32::consts::PI - sweep }) * Quat::from_rotation_z(up);
        let mut w = MeshProp::new(&m.wing, at + turn * Vec3::Y * size * 0.25, q).keyed(21 + k as u64);
        (w.size, w.opacity) = (vec3(size, size, size * if side > 0.0 { 1.0 } else { -1.0 }) * if back == 0 { 1.0 } else { 0.78 }, seen * 0.62);
        f.meshes.push(w);
    }
    f.fx.push(Fx::Sprite(Sprite { at: Anchor::At(at), size: size * 5.5, color: vec4(1.0, 0.62, 0.18, 0.26 * seen), add: 1.0, dot: Dot::Soft, ..Sprite::default() }));
}
