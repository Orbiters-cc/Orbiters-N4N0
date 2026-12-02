//! A player in VR wearing N4N0's world anchor, simulated (batch 2026-11-30 M, round 7): what the app makes of the anchor's
//! readings on flat ground, slopes, stairs, jumps, falls, a teleport and a lift, against the truth the simulation knows.
//!
//! What is simulated is the geometry, as the SDK's contact simulation and VRChat measured it in rounds 2 and 3: a receiver reads
//! `1 - (distance - sender radius) / 3` world metres; VRChat's world lies over the room as `world = s * yaw * room + T` with
//! the room level (stream G, batch 1201, VRChat's camera: `vrchat-camera-measured-1201`); the playspace goes up and down with the
//! ground under the player; the avatar's root is upright and faces the body's heading; the head bone is below and behind the
//! eyes; values reach the app a frame late (round 3: 11-26 ms), the service drops the anchor anew near a receiver's edge and holds
//! it again when point A reads 1 (round 3's rule), VRChat's animator two frames after each Hold. What VRChat's body does in VR is
//! NOT measured (round 7): the body's heading either follows the head's within 30 degrees (`Body::Lags`, how VRChat's avatars
//! look in a mirror) or is the head's (`Body::Head`). Both are run.

use crate::geometry::{add, apply, compose, norm, origin, rotate, rotation, scale, sub, M34, V3};
use crate::motion::{
    anchor_name, anchor_reading, stick_velocity, AnchorFrame, Input, Locomotion, Tuning, ANCHOR_BASELINE, ANCHOR_EDGE, ANCHOR_HOLD, ANCHOR_SPACING, EYE_HEIGHT,
};

const DT: f64 = 1.0 / 90.0;
/// VRChat's smooth turn with the stick all the way (round 1-2: about 200 degrees a second), a little faster than the app's figure.
const TURN_RATE: f32 = 3.8;
const GRAVITY: f32 = 9.81;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ground {
    Flat,
    /// Rising this much a metre along the world's -Z (the first walk's way).
    Slope(f32),
    /// Steps of this rise and run along the world's -Z from z = -1 (down when the rise is negative).
    Stairs(f32, f32),
    /// A ledge at z = -2: beyond it the ground is this much lower.
    Ledge(f32),
    /// The player stands on a lift that rises this fast from 2 s to 5 s.
    Lift(f32),
}

impl Ground {
    fn height(&self, p: V3, t: f64) -> f32 {
        let along = -p[2];
        match *self {
            Ground::Flat => 0.0,
            Ground::Slope(rise) => rise * along.max(0.0),
            Ground::Stairs(rise, run) => rise * ((along - 1.0) / run).floor().clamp(0.0, 15.0),
            Ground::Ledge(drop) => {
                if along > 2.0 {
                    -drop
                } else {
                    0.0
                }
            }
            Ground::Lift(speed) => speed * (t.clamp(2.0, 5.0) - 2.0) as f32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Body {
    Lags,
    Head,
}

/// What the player does at a moment: the walking stick, the turning stick, the head's look (yaw from the body's start, pitch;
/// radians), a jump starts, a teleport (metres, radians).
#[derive(Clone, Copy, Debug, Default)]
pub struct Act {
    pub walk: [f32; 2],
    pub turn: f32,
    pub look: [f32; 2],
    pub jump: bool,
    pub teleport: Option<(V3, f32)>,
}

pub struct Scenario {
    pub name: &'static str,
    pub ground: Ground,
    pub seconds: f64,
    pub act: fn(f64) -> Act,
}

fn yaw(a: f32) -> M34 {
    rotation([0.0, 1.0, 0.0], a, [0.0; 3])
}

fn head_pose(at: V3, look: [f32; 2], t: f64) -> M34 {
    let roll = 0.05 * (1.3 * t as f32).sin();
    let r = compose(&yaw(look[0]), &compose(&rotation([1.0, 0.0, 0.0], look[1], [0.0; 3]), &rotation([0.0, 0.0, 1.0], roll, [0.0; 3])));
    let mut m = r;
    for k in 0..3 {
        m[k][3] = at[k];
    }
    m
}

/// The error of one run: at a point 1 m before the head at eye height (where a capture around the person is), millimetres, the
/// whole and the vertical, each turn after the first second.
#[derive(Clone, Debug, Default)]
pub struct Errors {
    pub whole: Vec<f32>,
    pub vertical: Vec<f32>,
}

pub fn stats(v: &[f32]) -> (f32, f32, f32) {
    let mut v = v.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    if v.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let at = |q: f32| v[((v.len() - 1) as f32 * q).round() as usize];
    (at(0.5), at(0.95), *v.last().unwrap())
}

/// One run. `frame`: which anchor the avatar has (None: none). `size`: the avatar against the person (world metres a room metre).
pub fn run(s: &Scenario, frame: Option<AnchorFrame>, body: Body, tuning: Tuning, size: f32) -> Errors {
    run_late(s, frame, body, tuning, size, 1)
}

/// The same, VRChat's values coming `late` frames after it made them (round 3 measured one to two).
pub fn run_late(s: &Scenario, frame: Option<AnchorFrame>, body: Body, tuning: Tuning, size: f32, late: u32) -> Errors {
    let late = late as f64 * DT;
    let mut l = Locomotion::default();
    l.tuning = tuning;
    l.read_player_height(Some(1.72));
    // The truth: world = size * yaw(w) * room + t.
    let (mut w, mut t_world) = (0.0f32, [0.0f32; 3]);
    let mut body_yaw = 0.0f32;
    let (mut vy, mut airborne) = (0.0f32, false);
    let mut first: Option<M34> = None;
    // The anchor in VRChat: held or following, frames to wait for the animator; its points in the world when held.
    let (mut vr_held, mut want_held, mut animator_in) = (false, true, 2u32);
    let mut points: Option<(V3, V3)> = None;
    let mut dropping = false;
    let mut said = [f32::NAN; 8];
    let mut queue: Vec<(f64, String, f32)> = vec![(0.0, EYE_HEIGHT.into(), 1.6 * size), (0.0, ANCHOR_HOLD.into(), 1.0)];
    let mut said_speed = [f32::NAN; 4];
    let mut last_root: Option<(f32, V3)> = None;
    let mut vel_smooth = [0.0f32; 3];
    let mut out = Errors::default();
    let n = (s.seconds / DT) as usize;
    // The head bone from the eyes on this avatar (not quite the app's default), world metres, the head's SteamVR axes.
    let bone_from_eyes = [0.0, -0.105, 0.055];
    for i in 0..=n {
        let now = i as f64 * DT;
        let act = (s.act)(now);
        // The person in the room: standing about the middle, swaying a little.
        // Leaning 15 cm aside and back in the first two seconds (the head's moves teach the anchor's scale).
        let lean = if now < 2.0 { 0.15 * (std::f32::consts::PI * now as f32).sin() } else { 0.0 };
        let sway = [lean + 0.03 * (0.7 * now as f32).sin(), 0.01 * (2.1 * now as f32).sin(), 0.02 * (0.5 * now as f32).cos()];
        let body_look = act.look[0];
        let head_room = head_pose(add([0.1, 1.6, 0.2], sway), [body_look, act.look[1]], now);
        // The body: the head's heading, or lagging it by up to 30 degrees (and facing where it walks).
        let head_yaw = crate::motion::heading(&head_room);
        match body {
            Body::Head => body_yaw = head_yaw,
            Body::Lags => {
                let off = wrap(head_yaw - body_yaw);
                let walking = act.walk[0].hypot(act.walk[1]) > 0.3;
                let limit = if walking { 0.0 } else { 0.52 };
                if off.abs() > limit {
                    let step = (off.abs() - limit).min(3.0 * DT as f32);
                    body_yaw = wrap(body_yaw + step * off.signum());
                }
            }
        }
        // Locomotion, in the world: walking where the head faces, turning about the head, jumps, teleports.
        let world_of = |w: f32, t: V3, p: V3| add(scale(rotate(&yaw(w), p), size), t);
        let eyes_room = origin(&head_room);
        let push = stick_velocity(act.walk);
        if push[0].hypot(push[1]) > 0.0 {
            let f = {
                let z = crate::geometry::axis(&head_room, 2);
                crate::geometry::normalized([-z[0], 0.0, -z[2]])
            };
            let r = {
                let x = crate::geometry::axis(&head_room, 0);
                crate::geometry::normalized([x[0], 0.0, x[2]])
            };
            let dir_room = add(scale(r, push[0]), scale(f, push[1]));
            let d = rotate(&yaw(w), dir_room);
            t_world = add(t_world, scale(d, DT as f32));
        }
        if act.turn.abs() >= 0.7 {
            let before = world_of(w, t_world, eyes_room);
            w += -act.turn.signum() * TURN_RATE * DT as f32;
            let after = world_of(w, t_world, eyes_room);
            t_world = add(t_world, sub(before, after));
        }
        if let Some((by, turn)) = act.teleport {
            let before = world_of(w, t_world, eyes_room);
            w += turn;
            let after = world_of(w, t_world, eyes_room);
            t_world = add(add(t_world, sub(before, after)), by);
        }
        // Up and down: the ground under the head, a jump's or a fall's flight.
        let head_world = world_of(w, t_world, eyes_room);
        let ground = s.ground.height(head_world, now);
        let floor = t_world[1];
        if act.jump && !airborne {
            airborne = true;
            vy = 3.5;
        }
        if airborne || floor > ground + 0.3 {
            airborne = true;
            vy -= GRAVITY * DT as f32;
            let next = floor + vy * DT as f32;
            if next <= ground {
                t_world[1] = ground;
                airborne = false;
                vy = 0.0;
            } else {
                t_world[1] = next;
            }
        } else {
            t_world[1] = ground;
        }
        let to_world = {
            let mut m = compose(&yaw(w), &crate::geometry::from_axes([size, 0.0, 0.0], [0.0, size, 0.0], [0.0, 0.0, size], [0.0; 3]));
            for k in 0..3 {
                m[k][3] = t_world[k];
            }
            m
        };
        // VRChat's speeds: how the playspace carried the avatar through the world (not the person's own steps in the room: VRChat
        // sends no speed for them), the avatar's own axes.
        let v = last_root.map_or([0.0; 3], |(w0, t0): (f32, V3)| scale(sub(world_of(w, t_world, eyes_room), world_of(w0, t0, eyes_room)), 1.0 / DT as f32));
        last_root = Some((w, t_world));
        // (Horizontally ramped; vertically as it is: round 3's jumps in VRChat said 2.84 m/s at once and fell by gravity.)
        for k in 0..3 {
            vel_smooth[k] += (v[k] - vel_smooth[k]) * if k == 1 { 1.0 } else { 0.3 };
        }
        let facing = w + body_yaw;
        let local = rotate(&yaw(-facing), vel_smooth);
        for (k, name) in ["VelocityX", "VelocityY", "VelocityZ"].iter().enumerate() {
            let value = if k == 2 { -local[2] } else { local[k] };
            if (value - said_speed[k]).abs() > 1e-4 || said_speed[k].is_nan() {
                said_speed[k] = value;
                queue.push((now + late, name.to_string(), value));
            }
        }
        let grounded = if airborne { 0.0 } else { 1.0 };
        if said_speed[3] != grounded {
            said_speed[3] = grounded;
            queue.push((now + late, "Grounded".into(), grounded));
        }
        // The anchor in VRChat this frame.
        if let Some(frame) = frame {
            let head_world = compose(&to_world, &head_room);
            let eyes_w = origin(&head_world);
            let (centre, turn) = match frame {
                AnchorFrame::Body => (apply(&head_world, scale(bone_from_eyes, 1.0)), yaw(w + body_yaw)),
                AnchorFrame::Eyes => (eyes_w, {
                    let mut r = head_world;
                    for k in 0..3 {
                        r[k][3] = 0.0;
                    }
                    r
                }),
            };
            // Contacts see the turn without the size (the receivers' spacing and B's baseline are the avatar's size already).
            let unit = |m: &M34, v: V3| {
                let r = rotate(m, v);
                scale(r, 1.0 / norm(crate::geometry::axis(m, 0)).max(1e-6))
            };
            if animator_in > 0 {
                animator_in -= 1;
                if animator_in == 0 {
                    vr_held = want_held;
                    if vr_held {
                        points = Some((centre, add(centre, scale(unit(&turn, [1.0, 0.0, 0.0]), ANCHOR_BASELINE * size))));
                    }
                }
            }
            let (a, b) = if vr_held { points.expect("held") } else { (centre, add(centre, scale(unit(&turn, [1.0, 0.0, 0.0]), ANCHOR_BASELINE * size))) };
            let mut values = [0.0f32; 8];
            for (k, p) in [a, b].iter().enumerate() {
                for j in 0..4 {
                    let o = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]][j];
                    let at = add(centre, scale(unit(&turn, o), ANCHOR_SPACING * size));
                    values[4 * k + j] = anchor_reading(norm(sub(*p, at)), size);
                }
            }
            for (j, v) in values.iter().enumerate() {
                if *v != said[j] {
                    said[j] = *v;
                    queue.push((now + late, anchor_name(frame, j), *v));
                }
            }
        }
        // The app: what came by now, then a turn of the overlay.
        queue.sort_by(|a, b| a.0.total_cmp(&b.0));
        let due: Vec<_> = queue.iter().filter(|q| q.0 <= now + 1e-9).cloned().collect();
        queue.retain(|q| q.0 > now + 1e-9);
        for (at, name, value) in due {
            l.osc_value(at, &name, value);
            // The service (`controller/world_anchor.rs`), on the same values.
            if name.starts_with(crate::motion::ANCHOR_PREFIX) && name != ANCHOR_HOLD {
                let a0 = frame.map(|f| anchor_name(f, 0));
                if dropping && Some(&name) == a0.as_ref() && value >= 0.9999 {
                    dropping = false;
                    want_held = true;
                    animator_in = 2;
                    l.osc_value(at, ANCHOR_HOLD, 1.0);
                } else if !dropping && vr_held && value < ANCHOR_EDGE {
                    dropping = true;
                    want_held = false;
                    animator_in = 2;
                    l.osc_value(at, ANCHOR_HOLD, 0.0);
                }
            }
        }
        l.step(&Input { now, head: head_room, walk: act.walk, turn: act.turn, turn_in_steps: false, menu_up: false, grip: false });
        // The error at a point 1 m before the head at eye height.
        let room_to_world = to_world;
        // A teleport is followed by nothing outside VRChat (by design the capture keeps its place against the player): from it on,
        // the error is measured against where the capture was carried, i.e. what the app made of the moment counts as right.
        if act.teleport.is_some() {
            first = Some(compose(&room_to_world, &l.to_tracking));
        }
        let first = *first.get_or_insert(room_to_world);
        if now < 1.0 {
            continue;
        }
        let ahead = {
            let z = crate::geometry::axis(&head_room, 2);
            crate::geometry::normalized([-z[0], 0.0, -z[2]])
        };
        let p_room = add(origin(&head_room), ahead);
        let p_world = apply(&room_to_world, p_room);
        let anchored = apply(&inverse_similar(&first), p_world);
        let estimated = apply(&l.to_tracking, anchored);
        let e = sub(estimated, p_room);
        out.whole.push(1000.0 * norm(e));
        out.vertical.push(1000.0 * e[1].abs());
    }
    out
}

/// The inverse of a rotation scaled evenly and moved (the world over the room, `size` times larger).
fn inverse_similar(m: &M34) -> M34 {
    let s2 = crate::geometry::dot(crate::geometry::axis(m, 0), crate::geometry::axis(m, 0));
    let mut r = [[0.0f32; 4]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = m[j][i] / s2;
        }
    }
    let t = rotate(&r, origin(m));
    for i in 0..3 {
        r[i][3] = -t[i];
    }
    r
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// The runs: a few seconds standing (looking about: the scale is learnt from the head's sway), then each one's motion. Looking
/// about is part of every run (yaw up to 40 degrees from the body's start, pitch down to 35 degrees on stairs).
pub fn scenarios() -> Vec<Scenario> {
    fn look(t: f64, down: f32) -> [f32; 2] {
        [0.7 * (0.45 * t as f32).sin(), -down + 0.15 * (0.8 * t as f32).sin()]
    }
    fn walk_turn_look(t: f64) -> Act {
        let walk = if (2.0..5.0).contains(&t) || (6.0..8.0).contains(&t) { [0.0, 0.8] } else { [0.0; 2] };
        let turn = if (5.2..5.6).contains(&t) { 1.0 } else { 0.0 };
        Act { walk, turn, look: look(t, 0.1), ..Act::default() }
    }
    fn stairs(t: f64) -> Act {
        let walk = if (2.0..6.0).contains(&t) { [0.0, 0.5] } else { [0.0; 2] };
        // Looking down at the steps from 1.5 s to 6.5 s (half a second to look down, and up again).
        let down = 0.1 + 0.45 * ((t - 1.0) / 0.5).clamp(0.0, 1.0) as f32 * (1.0 - ((t - 6.5) / 0.5).clamp(0.0, 1.0) as f32);
        Act { walk, look: look(t, down), ..Act::default() }
    }
    fn jumps(t: f64) -> Act {
        let walk = if (3.0..6.0).contains(&t) { [0.0, 0.6] } else { [0.0; 2] };
        let jump = [2.0, 3.5, 5.0, 7.0].iter().any(|at| (t - at).abs() < 0.006);
        Act { walk, jump, look: look(t, 0.1), ..Act::default() }
    }
    fn fall(t: f64) -> Act {
        let walk = if (2.0..3.2).contains(&t) { [0.0, 0.8] } else { [0.0; 2] };
        Act { walk, look: look(t, 0.3), ..Act::default() }
    }
    fn teleport(t: f64) -> Act {
        let mut a = walk_turn_look(t);
        if (t - 4.0).abs() < 0.006 {
            a.teleport = Some(([12.0, 0.0, -20.0], 1.2));
        }
        a
    }
    fn lift(t: f64) -> Act {
        Act { look: look(t, 0.2), ..Act::default() }
    }
    vec![
        Scenario { name: "flat", ground: Ground::Flat, seconds: 10.0, act: walk_turn_look },
        Scenario { name: "slope 15°", ground: Ground::Slope(0.27), seconds: 10.0, act: walk_turn_look },
        Scenario { name: "stairs up", ground: Ground::Stairs(0.18, 0.28), seconds: 8.0, act: stairs },
        Scenario { name: "stairs down", ground: Ground::Stairs(-0.18, 0.28), seconds: 8.0, act: stairs },
        Scenario { name: "jumping", ground: Ground::Flat, seconds: 9.0, act: jumps },
        Scenario { name: "falling 6 m", ground: Ground::Ledge(6.0), seconds: 6.0, act: fall },
        Scenario { name: "teleport", ground: Ground::Flat, seconds: 10.0, act: teleport },
        Scenario { name: "lift 1.5 m/s", ground: Ground::Lift(1.5), seconds: 7.0, act: lift },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old_app() -> Tuning {
        Tuning { anchor_body_frame: false, ..Tuning::default() }
    }

    /// The table of round 7 (`cargo test -p orbiters-translate anchor_sim -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn the_table() {
        for body in [Body::Lags, Body::Head] {
            println!("\nbody {body:?}: error at 1 m before the head, mm: median / p95 / worst (vertical: median / p95 / worst)");
            for s in scenarios() {
                let rows: [(&str, Option<AnchorFrame>, Tuning); 4] = [
                    ("no anchor", None, Tuning::default()),
                    ("old asset, old app", Some(AnchorFrame::Body), old_app()),
                    ("old asset, new app", Some(AnchorFrame::Body), Tuning::default()),
                    ("new asset, new app", Some(AnchorFrame::Eyes), Tuning::default()),
                ];
                for (label, frame, tuning) in rows {
                    let e = run(&s, frame, body, tuning, 1.0);
                    let (a, b, c) = stats(&e.whole);
                    let (d, f, g) = stats(&e.vertical);
                    println!("{:<12} {:<20} {:>7.0} {:>7.0} {:>7.0}   ({:>5.0} {:>5.0} {:>5.0})", s.name, label, a, b, c, d, f, g);
                }
            }
        }
        // How much it depends on what is not measured: values two frames late, an avatar 1.25 times the person.
        for (late, size, what) in [(2, 1.0, "values 2 frames late"), (1, 1.25, "avatar 1.25 x the person")] {
            println!(
                "
{what}, body Lags: old asset / new asset with the new app"
            );
            for s in scenarios() {
                for (label, frame) in [("old asset, new app", AnchorFrame::Body), ("new asset, new app", AnchorFrame::Eyes)] {
                    let e = run_late(&s, Some(frame), Body::Lags, Tuning::default(), size, late);
                    let (a, b, c) = stats(&e.whole);
                    let (d, f, g) = stats(&e.vertical);
                    println!("{:<12} {:<20} {:>7.0} {:>7.0} {:>7.0}   ({:>5.0} {:>5.0} {:>5.0})", s.name, label, a, b, c, d, f, g);
                }
            }
        }
    }

    /// Climbing stairs looking down at them, the first anchor read as before round 7: the capture went up and down with each look
    /// (metres); now it stays within a few centimetres, height included.
    #[test]
    fn stairs_looked_at_no_longer_move_the_capture() {
        let s = scenarios().into_iter().find(|s| s.name == "stairs up").unwrap();
        for body in [Body::Lags, Body::Head] {
            let before = run(&s, Some(AnchorFrame::Body), body, old_app(), 1.0);
            let now = run(&s, Some(AnchorFrame::Body), body, Tuning::default(), 1.0);
            let (median_before, _, _) = stats(&before.vertical);
            let (median, p95, _) = stats(&now.vertical);
            assert!(median_before > 500.0, "{body:?}: the old app was off by {median_before} mm");
            // (The worst is a step's height for a frame: a reading comes a frame after VRChat stepped up.)
            assert!(median < 15.0 && p95 < 40.0, "{body:?}: vertical median {median} mm, p95 {p95} mm");
            let (median, p95, _) = stats(&now.whole);
            assert!(median < 40.0 && p95 < 80.0, "{body:?}: median {median} mm, p95 {p95} mm");
        }
    }
}
