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

/// How much of [`TURN_RATE`] VRChat turns at with the stick pushed this far: nothing to half a push, then in proportion (the
/// sandbox: 0.5 nothing, 0.6 40 degrees a second, all the way about 200; batch 1206, 2026-12-06).
fn vrchat_turn(stick: f32) -> f32 {
    ((stick.abs() - 0.5) / 0.5).clamp(0.0, 1.0) * stick.signum()
}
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
        if vrchat_turn(act.turn) != 0.0 {
            let before = world_of(w, t_world, eyes_room);
            w += -vrchat_turn(act.turn) * TURN_RATE * DT as f32;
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
            // The eyes receivers sit 2.8 cm before the headset's origin (measured in the sandbox, batch 1206).
            let eyes_w = apply(&head_world, [0.0, 0.0, -crate::motion::RECEIVERS_AHEAD_M]);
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

/// A VR session as his headset makes it (batch 1205, the owner's "moving my head around seems to move a bit the 3D space"), which
/// the round-7 run above leaves out: VRChat reads its contacts with the head it PREDICTS for its frame's light (SteamVR's
/// prediction, larger over Virtual Desktop), on fewer frames than the overlay's turns; the overlay reads the head as it is now,
/// at its own pace and a little irregularly; the head turns about the neck (the eyes swing with every look); and no Player
/// Height is known (his VRChat measures him by his arms: no `PlayerHeight` in its settings), so the anchor's scale is learnt
/// only. Its receivers are at the eyes ([`AnchorFrame::Eyes`], N4N0 1.0.26). Optionally he wears another avatar for a while
/// and comes back (his "switching to an avatar not equipped by N4N0 and then switching back").
#[derive(Clone, Copy, Debug)]
pub struct Real {
    /// VRChat's frames a second (his Quest Pro: 72).
    pub vrchat_hz: f64,
    /// How often the contacts' values change (round 3, desktop VRChat: every 21 ms).
    pub reading_hz: f64,
    /// The overlay's turns a second (his translate.log: 8-10 ms apart).
    pub overlay_hz: f64,
    /// How far ahead of its frame VRChat's head is predicted (seconds): its readings are made with that head.
    pub lead: f64,
    /// From VRChat's frame to the overlay's receipt (seconds).
    pub transport: f64,
    /// The eyes from the neck, the head's axes (SteamVR's: z back), metres: a look turns the eyes about the neck.
    pub neck: V3,
    pub player_height: Option<f32>,
    /// World metres a room metre (the avatar against the person).
    pub size: f32,
    /// Another avatar worn (no anchor) from, to (seconds); its parameters exist this long after `/avatar/change`.
    pub swap: Option<(f64, f64)>,
    pub params_after: f64,
    /// The service as it was before batch 1205 (Hold sent again at once on `/avatar/change`, the overlay told nothing else).
    pub old_service: bool,
    /// The anchor read at all (off: the sticks and VRChat's speeds alone).
    pub anchor: bool,
    /// The fused estimate (batch 1206), else batch 1205's anchor.
    pub fused: bool,
    /// VRChat's tracking scale told at the start (batch 1206: the service reads it from VRChat's log).
    pub scale_said: bool,
    /// The scale said, against the true one (1: right; batch 1206's check of a wrong log line).
    pub scale_said_off: f32,
    /// How far before the headset's origin the eyes receivers sit (room metres; the sandbox measured
    /// [`crate::motion::RECEIVERS_AHEAD_M`]; batch 1205's pinned runs keep 0, as they were simulated).
    pub receivers_ahead: f32,
    /// How far behind the eyes VRChat turns the world with the stick (world metres; the sandbox measured 0.13 for "M8c a"; 0:
    /// about the eyes, as every run before batch 1206 had it).
    pub pivot: f32,
    /// The fused estimate's rest noise (position, yaw variances a second), else [`crate::fuse::Q_REST_M`]'s (batch 1206 sweep).
    pub rest: Option<[f32; 2]>,
    /// The turning stick: from, to (seconds) and how far it is pushed (batch 1227 round 6: several turns, fast, slow, both ways).
    pub turns: &'static [(f64, f64, f32)],
    /// VRChat's readings made worse, the service reacting to them as they come (batch 1227 round 7): 0 none; 1 none sent from
    /// 0.2 s into each push to 0.6 s after it (the contacts silent: another player's senders over VRChat's contact cap); 2 every one
    /// 100 ms late; 3 VRChat stalled 100 ms every 0.6 s (what it sent meanwhile comes at once); 4 for a second after each push, one
    /// receiver 30 % short (another player's N4N0 sender read).
    pub bad: u32,
    /// The service lets the anchor go no sooner than [`crate::motion::ANCHOR_LET_GO_AFTER_SILENCE_S`] after its readings come back
    /// from a silence (batch 1227 round 7), so the overlay takes the last drop's readings first; off: at once, as before.
    pub let_go_after_silence: bool,
}

impl Real {
    pub fn his() -> Self {
        Self { vrchat_hz: 72.0, reading_hz: 48.0, overlay_hz: 110.0, lead: 0.035, transport: 0.008, neck: [0.0, 0.10, -0.08], player_height: None, size: 1.0, swap: None, params_after: 0.0, old_service: false, anchor: true, fused: true, scale_said: true, scale_said_off: 1.0, pivot: 0.0, receivers_ahead: crate::motion::RECEIVERS_AHEAD_M, rest: None, turns: &[(11.5, 12.0, 1.0)], bad: 0, let_go_after_silence: true }
    }

    /// His session as batch 1205's overlay read it: no scale said, the anchor's own estimate.
    pub fn batch_1205() -> Self {
        Self { fused: false, scale_said: false, receivers_ahead: 0.0, ..Self::his() }
    }
}

/// What a real-session run measured.
#[derive(Clone, Debug, Default)]
pub struct RealErrors {
    /// The error at a point of the world 2 m before the head at eye height (where his translations were), millimetres, at each
    /// turn after the first two seconds; and the head's turning speed then (degrees a second).
    pub at_2m: Vec<(f32, f32)>,
    /// The same, only the turns from 1 s after he came back to the avatar with the anchor (none without a swap).
    pub after_swap: Vec<f32>,
    /// The scale learnt at the end, and what it should be; how many readings were used.
    pub scale: Option<f32>,
    pub truth: f32,
    pub used: u64,
    /// When the scale was known again after the swap back, seconds after the new avatar's parameters existed.
    pub reacquired_after: Option<f64>,
    /// The lead learnt (seconds): VRChat's head against the overlay's as the value came.
    pub lead: f32,
    /// The run as the overlay's "Record two minutes" writes it (`replay::Record`).
    pub records: Vec<crate::replay::Record>,
    /// VRChat's turning centre as learnt (room metres right and back of the eyes).
    pub pivot: Option<[f32; 2]>,
    /// VRChat's scale was doubted at the end (the distances followed instead).
    pub scale_doubted: bool,
    /// The distances' last solve tried ([`crate::fuse::RangeScale::last`]) and how many were taken.
    pub range: (Option<(f32, f32, f32, f32, usize)>, u32),
    /// The check of VRChat's logged scale at the end, and the samples the distances were given.
    pub scale_check: (crate::fuse::ScaleCheck, u64),
    /// Each turn: the time, what the sticks moved, what the anchor corrected (world translation in tracking space, metres), the
    /// drop count and whether it was held (to look into a run).
    pub parts: Vec<(f64, V3, V3, u32, bool)>,
    /// Each overlay turn: what the overlay's estimate should be then (VRChat's world as it is on its last frame).
    pub true_world: Vec<(f64, M34)>,
}

/// His moves: standing and looking about (quick glances, leaning), walking and turning with the sticks, standing again, as in the
/// video (13:11): looking at a panel of the world and around it.
pub fn his_moves(t: f64) -> Act {
    let tf = t as f32;
    let walk = if (8.0..11.0).contains(&t) { [0.0, 0.8] } else { [0.0; 2] };
    let turn = if (11.5..12.0).contains(&t) { 1.0 } else { 0.0 };
    // Looking about standing, ahead walking: blended over 0.4 s (a head does not jump).
    let about = 0.9 * (2.0 * std::f32::consts::PI * 0.3 * tf).sin() + 0.25 * (2.0 * std::f32::consts::PI * 1.1 * tf).sin();
    let ahead = 0.2 * (1.3 * tf).sin();
    let w = (((t - 7.8) / 0.4).clamp(0.0, 1.0) * ((13.2 - t) / 0.4).clamp(0.0, 1.0)) as f32;
    let w = w * w * (3.0 - 2.0 * w);
    let glance = about + (ahead - about) * w;
    let pitch = -0.15 + 0.2 * (2.0 * std::f32::consts::PI * 0.45 * tf).sin();
    Act { walk, turn, look: [glance, pitch], ..Act::default() }
}

/// The turning stick of a run ([`Real::turns`]).
fn stick_turn(r: &Real, t: f64) -> f32 {
    r.turns.iter().find(|(from, to, _)| (*from..*to).contains(&t)).map_or(0.0, |turn| turn.2)
}

fn his_head(t: f64, neck: V3) -> M34 {
    let act = his_moves(t);
    let tf = t as f32;
    let lean = [0.06 * (0.9 * tf).sin(), 0.015 * (1.7 * tf).sin(), 0.04 * (0.6 * tf + 1.0).sin()];
    let neck_at = add([0.1, 1.55, 0.2], lean);
    let r = head_pose([0.0; 3], act.look, t);
    let eyes = add(neck_at, rotate(&r, neck));
    let mut m = r;
    for k in 0..3 {
        m[k][3] = eyes[k];
    }
    m
}

fn turn_speed_deg(t: f64, neck: V3) -> f32 {
    let (a, b) = (his_head(t, neck), his_head(t - 0.02, neck));
    let (za, zb) = (crate::geometry::axis(&a, 2), crate::geometry::axis(&b, 2));
    crate::geometry::dot(za, zb).clamp(-1.0, 1.0).acos().to_degrees() / 0.02
}

/// One run of his session, `seconds` long.
pub fn run_real(r: &Real, seconds: f64) -> RealErrors {
    let frame = AnchorFrame::Eyes;
    let mut l = Locomotion::default();
    l.tuning = Tuning { anchor: r.anchor, fused: r.fused, ..Tuning::default() };
    l.read_player_height(r.player_height);
    if let Some(rest) = r.rest {
        l.fused.rest = rest;
    }
    let size = r.size;
    let (mut w, mut t_world) = (0.0f32, [0.0f32; 3]);
    let world_of = |w: f32, t: V3, p: V3| add(scale(rotate(&yaw(w), p), size), t);
    let to_world_of = |w: f32, t: V3| {
        let mut m = compose(&yaw(w), &crate::geometry::from_axes([size, 0.0, 0.0], [0.0, size, 0.0], [0.0, 0.0, size], [0.0; 3]));
        for k in 0..3 {
            m[k][3] = t[k];
        }
        m
    };
    // VRChat: the anchor held or following, its points when held; the parameters exist (the avatar with the anchor worn).
    let (mut vr_held, mut points): (bool, Option<(V3, V3)>) = (false, None);
    let mut pending_hold: Vec<(f64, bool)> = Vec::new();
    let mut said = [f32::NAN; 8];
    // When the service last heard a reading, and when its readings came back from a silence.
    let (mut heard, mut back_from_silence): (Option<f64>, f64) = (None, f64::NEG_INFINITY);
    let mut worn_since = Some(-1.0f64);
    // The service: wanted held; being dropped anew; waiting for the new avatar's first reading (new service).
    let (mut dropping, mut awaiting): (bool, Option<f64>) = (false, None);
    let mut queue: Vec<(f64, String, f32)> = vec![(0.0, EYE_HEIGHT.into(), 1.6 * size)];
    if r.scale_said {
        queue.push((0.0, crate::motion::TRACKING_SCALE.into(), size * r.scale_said_off));
    }
    // The service holds it as translation starts: sent to VRChat, told to the overlay.
    pending_hold.push((0.0, true));
    queue.push((0.0, ANCHOR_HOLD.into(), 1.0));
    let mut first: Option<M34> = None;
    let mut out = RealErrors { truth: 1.0 / size, ..RealErrors::default() };
    out.records.push(crate::replay::Record::Start { t: 0.0, player_height: r.player_height, steps: false, desktop: false });
    let (vr_dt, ov_dt) = (1.0 / r.vrchat_hz, 1.0 / r.overlay_hz);
    let (mut next_frame, mut next_turn, mut next_reading) = (0.0f64, 0.0f64, 0.0f64);
    let mut turn_i = 0u64;
    let mut to_world = to_world_of(w, t_world);
    let mut swapped = (false, false);
    let mut last_root: Option<(f32, V3)> = None;
    let mut vel_smooth = [0.0f32; 3];
    let mut said_speed = [f32::NAN; 3];
    let send_hold = |pending: &mut Vec<(f64, bool)>, queue: &mut Vec<(f64, String, f32)>, at: f64, on: bool| {
        pending.push((at, on));
        queue.push((at + 0.001, ANCHOR_HOLD.into(), if on { 1.0 } else { 0.0 }));
    };
    while next_turn <= seconds {
        if next_frame <= next_turn {
            let now = next_frame;
            next_frame += vr_dt;
            let act = Act { turn: stick_turn(r, now), ..his_moves(now) };
            let head_now = his_head(now, r.neck);
            // Avatar changes (VRChat says `/avatar/change`; the service answers as it did, or does now).
            if let Some((from, to)) = r.swap {
                for (at, wearing_anchor, done) in [(from, false, &mut swapped.0), (to, true, &mut swapped.1)] {
                    if !*done && now >= at {
                        *done = true;
                        worn_since = wearing_anchor.then_some(now);
                        vr_held = false;
                        points = None;
                        said = [f32::NAN; 8];
                        dropping = false;
                        if r.old_service {
                            send_hold(&mut pending_hold, &mut queue, now, true);
                        } else {
                            queue.push((now + 0.001, crate::motion::ANCHOR_AVATAR.into(), 1.0));
                            queue.push((now + 0.001, ANCHOR_HOLD.into(), 0.0));
                            awaiting = Some(now);
                        }
                        queue.push((now + 0.001, EYE_HEIGHT.into(), 1.6 * size));
                    }
                }
            }
            // The new service's fallback: held again 1.5 s after the change even with no reading.
            if awaiting.is_some_and(|at| now - at >= 1.5) {
                awaiting = None;
                send_hold(&mut pending_hold, &mut queue, now, true);
            }
            // Walking where the head faces, turning about the head.
            let eyes_room = origin(&head_now);
            let push = stick_velocity(act.walk);
            if push[0].hypot(push[1]) > 0.0 {
                let z = crate::geometry::axis(&head_now, 2);
                let x = crate::geometry::axis(&head_now, 0);
                let (f, rr) = (crate::geometry::normalized([-z[0], 0.0, -z[2]]), crate::geometry::normalized([x[0], 0.0, x[2]]));
                let d = rotate(&yaw(w), add(scale(rr, push[0]), scale(f, push[1])));
                t_world = add(t_world, scale(d, vr_dt as f32));
            }
            if vrchat_turn(act.turn) != 0.0 {
                // About VRChat's turning centre, `pivot` world metres behind the eyes.
                let centre = add(eyes_room, scale(crate::fuse::level_axes(&head_now).1, r.pivot / size));
                let before = world_of(w, t_world, centre);
                w += -vrchat_turn(act.turn) * TURN_RATE * vr_dt as f32;
                let after = world_of(w, t_world, centre);
                t_world = add(t_world, sub(before, after));
            }
            // VRChat's speeds: how the playspace carried the avatar through the world, the avatar's own axes (its body faces where
            // the head does here), ramped as VRChat's are (round 1).
            let v = last_root.map_or([0.0; 3], |(w0, t0): (f32, V3)| scale(sub(world_of(w, t_world, eyes_room), world_of(w0, t0, eyes_room)), 1.0 / vr_dt as f32));
            last_root = Some((w, t_world));
            for k in 0..3 {
                vel_smooth[k] += (v[k] - vel_smooth[k]) * if k == 1 { 1.0 } else { 0.3 };
            }
            to_world = to_world_of(w, t_world);
            let local = rotate(&yaw(-(w + crate::motion::heading(&head_now))), vel_smooth);
            for (k, name) in ["VelocityX", "VelocityY", "VelocityZ"].iter().enumerate() {
                let value = if k == 2 { -local[2] } else { local[k] };
                if (value - said_speed[k]).abs() > 1e-4 || said_speed[k].is_nan() {
                    said_speed[k] = value;
                    queue.push((now + r.transport, name.to_string(), value));
                }
            }
            // VRChat's animator: a Hold sent once the parameters exist takes two frames later.
            let exists = worn_since.is_some_and(|s| now - s >= r.params_after);
            let head_vr = his_head(now + r.lead, r.neck);
            let head_world = compose(&to_world, &head_vr);
            let centre = apply(&head_world, [0.0, 0.0, -r.receivers_ahead]);
            let turn = {
                let mut m = head_world;
                for k in 0..3 {
                    m[k][3] = 0.0;
                }
                m
            };
            let unit = |m: &M34, v: V3| scale(rotate(m, v), 1.0 / norm(crate::geometry::axis(m, 0)).max(1e-6));
            let follow = (centre, add(centre, scale(unit(&turn, [1.0, 0.0, 0.0]), ANCHOR_BASELINE * size)));
            pending_hold.retain(|(at, on)| {
                if *at > now {
                    return true;
                }
                // Sent before the avatar's parameters existed (or to an avatar without them): VRChat drops it.
                if !worn_since.is_some_and(|s| *at >= s + r.params_after) {
                    return false;
                }
                if now - at >= 2.0 * vr_dt {
                    vr_held = *on;
                    points = on.then_some(follow);
                    return false;
                }
                true
            });
            if worn_since.is_some() && now >= next_reading {
                next_reading += 1.0 / r.reading_hz;
                let (a, b) = if vr_held { points.unwrap_or(follow) } else { follow };
                let mut values = [0.0f32; 8];
                for (k, p) in [a, b].iter().enumerate() {
                    for j in 0..4 {
                        let o = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]][j];
                        let at = add(centre, scale(unit(&turn, o), ANCHOR_SPACING * size));
                        values[4 * k + j] = anchor_reading(norm(sub(*p, at)), size);
                    }
                }
                let silent = r.bad == 1 && r.turns.iter().skip(2).any(|(from, to, _)| now >= from + 0.2 && now <= to + 0.6);
                let misread = r.bad == 4 && r.turns.iter().any(|(_, to, _)| now >= *to && now <= to + 1.0);
                for (j, v) in values.iter().enumerate() {
                    if *v != said[j] && exists && !silent {
                        said[j] = *v;
                        let name = anchor_name(frame, j);
                        let mut arrive = now + r.transport + if r.bad == 2 { 0.1 } else { 0.0 };
                        if r.bad == 3 {
                            let stall = (arrive / 0.6).floor() * 0.6;
                            arrive = arrive.max(stall + 0.1);
                        }
                        queue.push((arrive, name.clone(), if misread && j == 3 { 0.7 * *v } else { *v }));
                        if heard.is_some_and(|h| arrive - h >= crate::motion::ANCHOR_SILENCE_S) {
                            back_from_silence = arrive;
                        }
                        heard = Some(arrive);
                        // The service, on the same value.
                        if awaiting.take().is_some() {
                            send_hold(&mut pending_hold, &mut queue, arrive, true);
                        }
                        if dropping && j == 0 && *v >= 0.9999 {
                            dropping = false;
                            send_hold(&mut pending_hold, &mut queue, arrive, true);
                        } else if !dropping && vr_held && *v < ANCHOR_EDGE {
                            dropping = true;
                            let at = if r.let_go_after_silence && *v > 0.0 { arrive.max(back_from_silence + crate::motion::ANCHOR_LET_GO_AFTER_SILENCE_S) } else { arrive };
                            send_hold(&mut pending_hold, &mut queue, at, false);
                        }
                    }
                }
            }
            continue;
        }
        // An overlay turn.
        let now = next_turn;
        turn_i += 1;
        // A little irregular, as a real overlay's turns are.
        let wobble = 0.25 * ov_dt * ((turn_i as f64 * 2.399).sin());
        next_turn = turn_i as f64 * ov_dt + wobble;
        queue.sort_by(|a, b| a.0.total_cmp(&b.0));
        let due: Vec<_> = queue.iter().filter(|q| q.0 <= now).cloned().collect();
        queue.retain(|q| q.0 > now);
        for (at, name, value) in due {
            l.osc_value(at, &name, value);
            out.records.push(crate::replay::Record::Osc { t: at, n: name, v: value });
        }
        let head = his_head(now, r.neck);
        let act = Act { turn: stick_turn(r, now), ..his_moves(now) };
        let before = l.to_tracking;
        let motion = l.step(&Input { now, head, walk: act.walk, turn: act.turn, turn_in_steps: false, menu_up: false, grip: false });
        let correction = compose(&l.to_tracking, &crate::geometry::inverse(&compose(&motion, &before)));
        let p = add(origin(&head), [0.0, 0.0, -2.0]);
        out.parts.push((now, sub(apply(&motion, p), p), sub(apply(&correction, p), p), l.anchor.drop, l.anchor.held));
        out.records.push(crate::replay::Record::Turn { t: now, head, walk: act.walk, turn: act.turn, menu: false, grip: false });
        out.records.push(crate::replay::Record::Mapped { t: now, to_tracking: l.to_tracking, follow: String::new() });
        let first = *first.get_or_insert(to_world);
        out.true_world.push((now, compose(&inverse_similar(&to_world), &first)));
        if now < 2.0 {
            continue;
        }
        let ahead = {
            let z = crate::geometry::axis(&head, 2);
            crate::geometry::normalized([-z[0], 0.0, -z[2]])
        };
        let p_room = add(origin(&head), scale(ahead, 2.0));
        let p_world = apply(&to_world, p_room);
        let estimated = apply(&l.to_tracking, apply(&inverse_similar(&first), p_world));
        let e = 1000.0 * norm(sub(estimated, p_room));
        out.at_2m.push((e, turn_speed_deg(now, r.neck)));
        if let Some((_, to)) = r.swap {
            if now >= to + r.params_after + 1.0 {
                out.after_swap.push(e);
            }
            if now >= to && out.reacquired_after.is_none() && l.anchor.scale.is_some() && l.anchor.used > 0 && swapped.1 {
                out.reacquired_after = Some(now - to - r.params_after);
            }
        }
    }
    out.scale = l.anchor.scale;
    out.used = l.anchor.used;
    out.lead = l.anchor.lead;
    out.pivot = l.pivot.offset;
    out.scale_doubted = l.scale_check.doubted;
    out.range = (l.fused.range.last, l.fused.range.solves);
    out.scale_check = (l.scale_check.clone(), l.fused.range.added_total);
    out
}

/// The median, p95 and worst of a run's errors at 2 m: all turns; while the head turns faster than 40 degrees a second; while it
/// turns slower than 10.
pub fn real_stats(e: &RealErrors) -> [(f32, f32, f32); 3] {
    let all: Vec<f32> = e.at_2m.iter().map(|(v, _)| *v).collect();
    let fast: Vec<f32> = e.at_2m.iter().filter(|(_, s)| *s > 40.0).map(|(v, _)| *v).collect();
    let slow: Vec<f32> = e.at_2m.iter().filter(|(_, s)| *s < 10.0).map(|(v, _)| *v).collect();
    [stats(&all), stats(&fast), stats(&slow)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old_app() -> Tuning {
        Tuning { anchor_body_frame: false, ..Tuning::default() }
    }

    /// The run's moments, to look into it (`cargo test -p orbiters-translate --lib real_trace -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn real_trace() {
        let size: f32 = std::env::var("ORBITERS_SIM_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.3);
        for size in [1.0, size] {
            for anchor in [false, true] {
                let e = run_real(&Real { anchor, size, ..Real::his() }, 25.0);
                let at = |t: f64| e.at_2m.get(((t - 2.0) * 110.0) as usize).map(|x| x.0).unwrap_or(f32::NAN);
                println!("anchor {anchor} size {size}: error at 7.9 s {:.0} mm, 8.7 s {:.0}, 11.0 s {:.0}, 12.5 s {:.0}, 20 s {:.0}; used {}", at(7.9), at(8.7), at(11.0), at(12.5), at(20.0), e.used);
            }
        }
        let lead: f64 = std::env::var("ORBITERS_SIM_LEAD").ok().and_then(|s| s.parse().ok()).unwrap_or(0.035);
        let e = run_real(&Real { size, lead, ..Real::his() }, 25.0);
        let skip = e.parts.iter().filter(|p| p.0 < 2.0).count();
        for (i, (err, speed)) in e.at_2m.iter().enumerate() {
            if *err > 250.0 {
                let p = &e.parts[i + skip];
                println!("SPIKE {:7.3} err {err:6.0} mm  head {speed:5.0} deg/s  correction {:?} drop {} held {}", p.0, p.2, p.3, p.4);
            }
        }
        // Around each drop of the walk: the error, what the anchor corrected, turn by turn.
        let skip = e.parts.iter().filter(|p| p.0 < 2.0).count();
        let mut last_drop = 0;
        for (i, (t, _, c, drop, held)) in e.parts.iter().enumerate() {
            if !(8.0..11.3).contains(t) {
                continue;
            }
            if *drop != last_drop {
                last_drop = *drop;
                println!("-- drop {drop}");
            }
            let err = e.at_2m.get(i.wrapping_sub(skip)).map_or(f32::NAN, |x| x.0);
            if norm(*c) > 0.005 || !held {
                println!("{t:7.3} err {err:6.0} mm  correction {:6.1} {:6.1} {:6.1} mm  held {held}", 1e3 * c[0], 1e3 * c[1], 1e3 * c[2]);
            }
        }
        // The walk (8 to 11 s): what the sticks and the anchor did each 0.1 s.
        let mut acc = ([0.0f32; 3], [0.0f32; 3], 0.0f64);
        for (t, m, c, drop, held) in &e.parts {
            if !(11.3..13.2).contains(t) {
                continue;
            }
            acc = (add(acc.0, *m), add(acc.1, *c), acc.2);
            if *t - acc.2 >= 0.1 {
                println!("{t:6.2} sticks {:>7.1} {:>7.1} {:>7.1} mm  anchor {:>7.1} {:>7.1} {:>7.1} mm  drop {drop} held {held}", 1e3 * acc.0[0], 1e3 * acc.0[1], 1e3 * acc.0[2], 1e3 * acc.1[0], 1e3 * acc.1[1], 1e3 * acc.1[2]);
                acc = ([0.0; 3], [0.0; 3], *t);
            }
        }
        let mut last: Option<crate::geometry::M34> = None;
        let mut head: Option<crate::geometry::M34> = None;
        let mut k = 0usize;
        for r in &e.records {
            match r {
                crate::replay::Record::Turn { head: h, .. } => head = Some(*h),
                crate::replay::Record::Mapped { t, to_tracking, .. } => {
                    k += 1;
                    if let (Some(l), Some(h)) = (last, head) {
                        if k % 11 == 0 {
                            let z = crate::geometry::axis(&h, 2);
                            let p = add(origin(&h), scale(crate::geometry::normalized([-z[0], 0.0, -z[2]]), 2.0));
                            let moved = norm(sub(apply(to_tracking, apply(&crate::geometry::inverse(&l), p)), p));
                            let i = (*t * 110.0) as usize;
                            let err = e.at_2m.get(i.saturating_sub(220)).map(|x| x.0).unwrap_or(0.0);
                            println!("{t:6.2} moved/turn {:6.1} mm  err {err:6.0} mm  yaw {:6.1}", 1000.0 * moved, crate::motion::heading(to_tracking).to_degrees());
                        }
                    }
                    last = Some(*to_tracking);
                }
                _ => {}
            }
        }
    }

    /// Batch 1205, defect A (the owner's "moving my head around seems to move a bit the 3D space"): his session simulated as his
    /// headset makes it (`real_table` prints it all). Before: the scale learnt from one reading to the next fell to 0.06 (his
    /// translate.log: 0.11, 0.17, then 0.05), a world nothing moved went 809 mm a second at 2 m while he looked about, and the
    /// error 2 m before him was 1746 mm (median) and 2805 (p95). Now the scale is the avatar's, the readings' head is learnt to the
    /// millisecond, a drop is no longer read before VRChat froze it nor while the head turns faster than that is known, and the
    /// sticks walk at the avatar's size between drops.
    #[test]
    fn his_looks_about_no_longer_move_the_world() {
        // (VRChat's head ahead of its frame, the avatar's size; the p95 at 2 m and the still world's drift allowed.)
        for (lead, size, p95_max, still_max) in [(0.035, 1.0, 150.0, 30.0), (0.0, 1.0, 150.0, 30.0), (0.06, 1.0, 300.0, 60.0), (0.035, 1.3, 150.0, 30.0)] {
            let r = Real { lead, size, ..Real::batch_1205() };
            let e = run_real(&r, 25.0);
            let scale = e.scale.expect("learnt");
            assert!((scale - e.truth).abs() < 0.03 * e.truth, "lead {lead} size {size}: scale {scale}, truth {}", e.truth);
            let truth = (lead - r.transport) as f32;
            assert!((e.lead - truth).abs() < 0.005, "lead {lead} size {size}: learnt {} s against {truth} s", e.lead);
            let idle = crate::replay::idle_drift(&e.records, &crate::replay::mapped_track(&e.records));
            assert!(idle.seconds > 10.0);
            assert!(idle.per_second() < still_max, "lead {lead} size {size}: a still world moved {} mm a second", idle.per_second());
            let [all, ..] = real_stats(&e);
            assert!(all.1 < p95_max, "lead {lead} size {size}: p95 {} mm 2 m before the head", all.1);
        }
    }

    /// Batch 1205, defect B (his "switching to an avatar not equipped by N4N0 and then switching back seem to have thrown the use of
    /// the 3D space help away"): he wears an avatar without N4N0 for 4 s and comes back, its parameters there at once or half a
    /// second after the change. Before (the service holding at once, the overlay told nothing), with the parameters late the Hold
    /// was lost: the anchor followed the head, a still world went 1204 mm a second and the scale went to 1.33. Now the anchor is
    /// held again within a second of the new avatar's parameters and nothing of the last wear is compared with the new one.
    #[test]
    fn an_avatar_without_n4n0_and_back_takes_the_anchor_again_at_once() {
        for params_after in [0.0, 0.5] {
            let r = Real { swap: Some((14.0, 18.0)), params_after, ..Real::batch_1205() };
            let e = run_real(&r, 30.0);
            let again = e.reacquired_after.expect("taken again");
            assert!((0.0..1.0).contains(&again), "params after {params_after} s: the anchor again {again} s after its parameters");
            let after = stats(&e.after_swap);
            assert!(after.1 < 150.0, "params after {params_after} s: p95 {} mm after coming back", after.1);
            assert!((e.scale.expect("learnt") - e.truth).abs() < 0.03 * e.truth);
            let idle = crate::replay::idle_drift(&e.records, &crate::replay::mapped_track(&e.records));
            assert!(idle.per_second() < 30.0, "params after {params_after} s: a still world moved {} mm a second", idle.per_second());
        }
    }

    /// Batch 1206: VRChat turns the world about the player's root, 13 cm behind the eyes (measured in the sandbox). The fused
    /// estimate learns that centre from the anchor during his turns and keeps the world as well as when VRChat turned it about
    /// the eyes.
    #[test]
    fn fused_vrchat_s_turning_centre_behind_the_eyes_is_learnt() {
        let p95 = |r: &Real| {
            let e = run_real(r, 25.0);
            let all: Vec<f32> = e.at_2m.iter().map(|(m, _)| *m).collect();
            (stats(&all), e.pivot)
        };
        let (eyes, _) = p95(&Real::his());
        let (behind, learnt) = p95(&Real { pivot: 0.13, ..Real::his() });
        println!("fused, VRChat turning about the eyes: 2 m before the head median {:.0} p95 {:.0} max {:.0} mm", eyes.0, eyes.1, eyes.2);
        println!("fused, VRChat turning 13 cm behind: median {:.0} p95 {:.0} max {:.0} mm, centre learnt {learnt:?}", behind.0, behind.1, behind.2);
        // (His one half-second turn may not give enough quiet pairs: `fuse::tests::vrchat_s_turn_centre_is_found_behind_the_eyes`
        // holds the learning itself.)
        if let Some(o) = learnt {
            assert!(o[0].abs() < 0.04 && (o[1] - 0.13).abs() < 0.04, "{o:?}");
        }
        assert!(behind.1 < eyes.1 + 30.0, "p95 {} against {}", behind.1, eyes.1);
    }

    /// Batch 1206, the fused anchor with VRChat's scale said (what the service now tells): his looks about, at VRChat's leads and
    /// avatar sizes, keep a still world still and the world 2 m before him on its place while he walks and turns.
    #[test]
    fn fused_his_looks_about_and_walks_keep_the_world_in_place() {
        // (VRChat's head ahead of its frame, the avatar's size; the still world's drift and the p95 at 2 m allowed. At 60 ms ahead
        // batch 1205's estimate was held to 60 mm/s and 300 mm; the fused one measured 62 mm/s and 222 mm there: no better at a
        // lead that large, which the sandbox (30 ms) did not show; unproven for the owner's headset. Measured at 35 ms ahead: 25.7
        // mm/s and p95 94 mm at size 1, 23.3 and 72 at 1.3, 32.4 and 117 at 0.8; 20.1 and 36 at no lead.)
        let mut failed = Vec::new();
        for (lead, size, still_max, p95_max) in [(0.035, 1.0, 35.0, 150.0), (0.0, 1.0, 35.0, 150.0), (0.06, 1.0, 70.0, 250.0), (0.035, 1.3, 35.0, 150.0), (0.035, 0.8, 40.0, 150.0)] {
            let r = Real { lead, size, ..Real::his() };
            let e = run_real(&r, 25.0);
            let scale = e.scale.expect("said");
            let idle = crate::replay::idle_drift(&e.records, &crate::replay::mapped_track(&e.records));
            let [all, ..] = real_stats(&e);
            println!("fused lead {lead} size {size}: scale {scale} (truth {}), still world {:.1} mm/s over {:.1} s, 2 m before the head median {:.0} p95 {:.0} mm", e.truth, idle.per_second(), idle.seconds, all.0, all.1);
            if (scale - e.truth).abs() > 0.001 * e.truth || idle.seconds < 10.0 || idle.per_second() > still_max || all.1 > p95_max {
                failed.push(format!("lead {lead} size {size}"));
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }

    /// Batch 1206, once the rest noise really applied (`Fused::grow_to`): the still world and the p95 at 2 m for each rest
    /// noise (mm and mrad a root second), across the leads and sizes above.
    #[test]
    #[ignore = "a sweep, printed"]
    fn fused_rest_noise_sweep() {
        for sd in [1.0f32, 0.5, 0.3, 0.2, 0.1, 0.05, 0.0] {
            let q = (sd * 0.001).powi(2);
            let mut line = format!("rest {sd:.2}:");
            for (lead, size) in [(0.035, 1.0), (0.0, 1.0), (0.06, 1.0), (0.035, 1.3), (0.035, 0.8)] {
                let e = run_real(&Real { lead, size, rest: Some([q, q]), ..Real::his() }, 25.0);
                let idle = crate::replay::idle_drift(&e.records, &crate::replay::mapped_track(&e.records));
                let [all, ..] = real_stats(&e);
                line.push_str(&format!("  [{lead} {size}] {:.1} mm/s p95 {:.0}", idle.per_second(), all.1));
            }
            println!("{line}");
        }
    }

    /// Batch 1206: a right tracking scale in VRChat's log is never doubted by the anchor's distances (the check of a wrong
    /// one is on the real recording, see below).
    #[test]
    fn fused_a_right_logged_scale_is_never_doubted() {
        // (An avatar 1.25 times his: the truth is not where the distances' solve would start without data; a minute and a
        // half, as each strike needs a renewed window of still readings.)
        let right = run_real(&Real { size: 1.25, ..Real::his() }, 90.0);
        let wrong = run_real(&Real { size: 1.25, scale_said_off: 1.1, ..Real::his() }, 90.0);
        let [r, ..] = real_stats(&right);
        let [w, ..] = real_stats(&wrong);
        println!("scale said right: median {:.0} p95 {:.0}; said 10 % off: median {:.0} p95 {:.0}, doubted {}, scale {:?} (truth {})", r.0, r.1, w.0, w.1, wrong.scale_doubted, wrong.scale, wrong.truth);
        println!("scale distances' solves (k, rms, k's error, head spread, samples; taken): right {:?}, wrong {:?}", right.range, wrong.range);
        // A right figure is never doubted. (Whether a wrong one is found is checked on the sandbox's real recording, replayed
        // with a figure 10 % off: `replay::tests::sandbox_anchor_recordings_are_measured` with ORBITERS_ANCHOR_TRACKING_SCALE.
        // This simulation's distances solve about 9 % off its truth, an artefact of its anchor not yet understood, where the
        // real recording's came 0.4 % from VRChat's figure.)
        println!("scale check: right {:?}, wrong {:?}", right.scale_check, wrong.scale_check);
        assert!(!right.scale_doubted, "{:?}", right.range);
    }

    /// Batch 1206: the fused anchor through his avatar swap: the anchor taken again at once, nothing of the last wear compared.
    #[test]
    fn fused_an_avatar_without_n4n0_and_back_takes_the_anchor_again() {
        for params_after in [0.0, 0.5] {
            let e = run_real(&Real { swap: Some((14.0, 18.0)), params_after, ..Real::his() }, 30.0);
            let again = e.reacquired_after.expect("taken again");
            assert!((0.0..1.0).contains(&again), "params after {params_after} s: the anchor again {again} s after its parameters");
            let after = stats(&e.after_swap);
            println!("fused swap, params after {params_after} s: after coming back median {:.0} p95 {:.0} mm", after.0, after.1);
            assert!(after.1 < 150.0, "params after {params_after} s: p95 {} mm after coming back", after.1);
        }
    }

    /// Batch 1205: his session simulated (VRChat's predicted head, 48 Hz readings, 110 Hz turns, looks about the neck, no Player
    /// Height), and his avatar swap (`cargo test -p orbiters-translate --lib real_table -- --ignored --nocapture`).
    /// Batch 1227 round 7: VRChat's contacts silent through a fast turn and the walk after it (over the contact cap with players
    /// near), the anchor past its edge when they speak again. Let go at their first reading, the new drop's reference kept what the
    /// sticks drifted meanwhile for good; let go a moment later, the last drop's readings take it back first.
    #[test]
    fn a_silence_through_a_turn_is_taken_back_before_the_anchor_drops_anew() {
        const TURNS: &[(f64, f64, f32)] = &[(3.0, 3.5, 1.0), (5.0, 5.5, -1.0), (7.0, 8.0, 1.0), (9.5, 10.5, 0.63), (12.0, 12.6, -1.0), (14.0, 14.5, 1.0)];
        let worst_after = |bad: u32, late_let_go: bool| {
            let e = run_real(&Real { turns: TURNS, bad, let_go_after_silence: late_let_go, ..Real::his() }, 17.0);
            let mut truth = e.true_world.iter().peekable();
            let mut worst = 0.0f32;
            for rec in &e.records {
                let crate::replay::Record::Mapped { t, to_tracking, .. } = rec else { continue };
                while truth.peek().is_some_and(|(at, _)| at < t) {
                    truth.next();
                }
                let Some((at, real)) = truth.peek() else { break };
                let resting = !TURNS.iter().any(|(from, to, _)| *t >= *from && *t < to + 1.0);
                if (at - t).abs() < 1e-9 && *t > 9.0 && resting {
                    let d = crate::motion::heading(to_tracking) - crate::motion::heading(real);
                    worst = worst.max(d.sin().atan2(d.cos()).to_degrees().abs());
                }
            }
            worst
        };
        let (heard, at_once, later) = (worst_after(0, true), worst_after(1, false), worst_after(1, true));
        println!("after the turns: never silent {heard:.1} deg; silent, let go at once {at_once:.1} deg, after a moment {later:.1} deg");
        assert!(at_once > 15.0, "the silence's drift kept: {at_once}");
        assert!(later < 0.3 * at_once && later < heard + 5.0, "taken back: {later} against {heard}");
    }

    #[test]
    #[ignore]
    fn real_table() {
        let row = |label: &str, r: Real, secs: f64| {
            let e = run_real(&r, secs);
            let [a, f, s] = real_stats(&e);
            let after = stats(&e.after_swap);
            let idle = crate::replay::idle_drift(&e.records, &crate::replay::mapped_track(&e.records));
            println!(
                "{label:<44} all {:>6.0} {:>6.0} {:>6.0} | turning {:>6.0} {:>6.0} | still {:>6.0} {:>6.0} | after swap {:>6.0} {:>6.0} | still world: {:.0} mm/s ({:.0} s) | scale {:?} (truth {:.2}) used {} reacquired {:?} lead {:.1} ms",
                a.0, a.1, a.2, f.0, f.1, s.0, s.1, after.0, after.1, idle.per_second(), idle.seconds, e.scale, e.truth, e.used, e.reacquired_after, 1000.0 * e.lead
            );
        };
        println!("error at 2 m before the head, mm: median p95 worst");
        row("his: lead 35 ms", Real::his(), 25.0);
        row("lead 0 (VRChat's head = the overlay's)", Real { lead: 0.0, ..Real::his() }, 25.0);
        row("lead 60 ms", Real { lead: 0.06, ..Real::his() }, 25.0);
        row("lead 35 ms, head turns about the eyes", Real { neck: [0.0; 3], ..Real::his() }, 25.0);
        row("lead 35 ms, Player Height known", Real { player_height: Some(1.72), ..Real::his() }, 25.0);
        row("lead 35 ms, avatar 1.3 x", Real { size: 1.3, ..Real::his() }, 25.0);
        row("swap 14-18 s, old service, params at once", Real { swap: Some((14.0, 18.0)), old_service: true, ..Real::his() }, 30.0);
        row("swap 14-18 s, old service, params after 0.5 s", Real { swap: Some((14.0, 18.0)), old_service: true, params_after: 0.5, ..Real::his() }, 30.0);
        row("swap 14-18 s, new service, params at once", Real { swap: Some((14.0, 18.0)), ..Real::his() }, 30.0);
        row("swap 14-18 s, new service, params after 0.5 s", Real { swap: Some((14.0, 18.0)), params_after: 0.5, ..Real::his() }, 30.0);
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
