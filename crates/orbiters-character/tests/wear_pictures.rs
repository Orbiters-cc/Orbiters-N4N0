//! The worn avatar drawn beside the person who wears it. With `ORBITERS_WEAR_PICTURES` naming a folder it leaves sheets there to look
//! at: a row for each pose, the person from the front and from their left, then the avatar solved from what the devices say.
mod people;
use orbiters_character::frame::{Frame, Root};
use orbiters_character::glam::{Quat, Vec3};
use orbiters_character::light::Light;
use orbiters_character::format::Character;
use orbiters_character::made_up::{Build, character};
use orbiters_character::player::Player;
use orbiters_character::skeleton::Skeleton;
use orbiters_character::stage::{Pipes, Shot, Stage};
use orbiters_character::wear::{HandInput, How, Role};
use people::*;
use std::sync::Arc;

const W: u32 = 300;
const H: u32 = 330;

struct Eye {
    d: wgpu::Device,
    q: wgpu::Queue,
    stage: Stage,
    player: Player,
}
impl Eye {
    fn new(b: Build) -> Option<Self> {
        Self::of(&character(b))
    }
    fn of(c: &Character) -> Option<Self> {
        let backends = if cfg!(windows) { wgpu::Backends::DX12 } else if cfg!(target_os = "macos") { wgpu::Backends::METAL } else { wgpu::Backends::VULKAN };
        let i = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: wgpu::InstanceFlags::default().with_env(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        let o = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
        let a = pollster::block_on(i.request_adapter(&o)).ok()?;
        let (d, q) = pollster::block_on(a.request_device(&wgpu::DeviceDescriptor { required_limits: a.limits(), ..Default::default() })).ok()?;
        let pipes = Arc::new(Pipes::new(&d));
        let (stage, player) = Stage::new(&d, &q, pipes, c, &|| false).unwrap().unwrap();
        Some(Self { d, q, stage, player })
    }

    fn see(&mut self, s: Skeleton, yaw: f32) -> Vec<u8> {
        self.near(s, yaw, Shot { page: [W as f32, H as f32], x: W as f32 * 0.5, floor: H as f32 - 28.0, tall: 225.0 })
    }
    fn near(&mut self, s: Skeleton, yaw: f32, shot: Shot) -> Vec<u8> {
        self.player.skel = s;
        let mut f = Frame::new(&self.player.ctx);
        f.camera.yaw = yaw;
        self.player.frame = f;
        let drawn = self.stage.taken(&self.d, &self.q, &self.player, &Light::default(), &shot).unwrap();
        drawn.chunks_exact(4).flat_map(|p| [0, 1, 2].map(|k| (f32::from(p[k]) + 46.0 * (1.0 - f32::from(p[3]) / 255.0)).min(255.0) as u8)).collect()
    }
}

fn sheet(cells: &[Vec<Vec<u8>>], to: &std::path::Path) {
    let cols = cells.iter().map(Vec::len).max().unwrap() as u32;
    let mut out = vec![30u8; (cols * W * cells.len() as u32 * H * 3) as usize];
    for (y, row) in cells.iter().enumerate() {
        for (x, c) in row.iter().enumerate() {
            for r in 0..H {
                let at = (((y as u32 * H + r) * cols * W + x as u32 * W) * 3) as usize;
                out[at..][..(W * 3) as usize].copy_from_slice(&c[(r * W * 3) as usize..][..(W * 3) as usize]);
            }
        }
    }
    image::save_buffer(to, &out, cols * W, cells.len() as u32 * H, image::ExtendedColorType::Rgb8).unwrap();
}

fn folder() -> Option<std::path::PathBuf> {
    std::env::var_os("ORBITERS_WEAR_PICTURES").map(Into::into)
}

/// Walking through the room, turning on the spot, stepping aside: moments a tenth of a second apart, from the left and from ahead.
#[test]
fn steps_from_head_and_hands() {
    let Some(to) = folder() else { return };
    let Some(mut eye) = Eye::new(Build::HUMAN) else { return };
    let hips = eye.player.rig.hips;
    let ways: [(&str, fn(f32) -> (Vec3, f32)); 4] = [
        ("walk", |t| (Vec3::Z * 1.1 * (t - 0.5).max(0.0), 0.0)),
        ("turn", |t| (Vec3::ZERO, 200.0 * (t - 0.5).clamp(0.0, 1.0))),
        ("aside", |t| (Vec3::X * 0.7 * (t - 0.5).clamp(0.0, 1.2), 0.0)),
        ("back", |t| (Vec3::Z * -0.7 * (t - 0.5).clamp(0.0, 1.2), 0.0)),
    ];
    for (name, way) in ways {
        let mut p = Person::new(Build::HUMAN, 1.75);
        let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
        let mut rows = [vec![], vec![]];
        for i in 0..180 {
            let (at, yaw) = way(i as f32 / 90.0);
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed();
            let u = p.rig.unit * p.size;
            f.root = Root::at(at / u, yaw);
            f.feet = p.ctx.stand(&f.root);
            p.step(&mut w, &f, 1.0 / 90.0);
            if i >= 54 && i % 9 == 0 && rows[0].len() < 8 {
                let s = on_stage(w.skeleton(), hips, p.size);
                rows[0].push(eye.see(s.clone(), 90.0));
                rows[1].push(eye.see(s, 0.0));
            }
        }
        sheet(&rows, &to.join(format!("steps-{name}.png")));
    }
}

/// From standing into each pose in a second, held for another.
#[test]
fn poses_from_head_and_hands() {
    poses_drawn("three", Build::HUMAN, 0);
}
#[test]
fn poses_with_waist_and_feet() {
    poses_drawn("six", Build::HUMAN, 3);
}
/// Avatars that are not built as the person is.
#[test]
fn poses_of_a_small_avatar() {
    poses_drawn("small-three", Build::SMALL, 0);
    poses_drawn("small-six", Build::SMALL, 3);
}
#[test]
fn poses_of_a_digitigrade_avatar() {
    poses_drawn("paws-three", Build::DIGITIGRADE, 0);
    poses_drawn("paws-six", Build::DIGITIGRADE, 3);
}

fn poses_drawn(kind: &str, build: Build, trackers: usize) {
    let Some(to) = folder() else { return };
    let (Some(mut real_eye), Some(mut eye)) = (Eye::new(Build::HUMAN), Eye::new(build)) else { return };
    let (real_hips, hips) = (real_eye.player.rig.hips, eye.player.rig.hips);
    let mut rows = vec![];
    for (name, pose) in poses() {
        let mut p = Person::new(Build::HUMAN, 1.75);
        for (i, r) in [Role::Waist, Role::FootL, Role::FootR].into_iter().take(trackers).enumerate() {
            p.wear(10 + i as u32, r, Quat::from_scaled_axis(Vec3::new(1.0, 2.0, i as f32)), 1, (0.0, Vec3::ZERO));
        }
        let mut w = wearer(build, How { height: Some(1.75), ..How::default() });
        // (Whoever stays low sits after a while.)
        for i in 0..if name.starts_with("sit") { 720 } else { 390 } {
            let k = ((i as f32 / 90.0) - 2.0).clamp(0.0, 1.0);
            let f = pose(&p, k * k * (3.0 - 2.0 * k));
            p.step(&mut w, &f, 1.0 / 90.0);
        }
        let size = w.skeleton().local_scale[0].x / w.skeleton().rest_scale[0].x;
        let (real, worn) = (on_stage(&p.skel, real_hips, p.size), on_stage(w.skeleton(), hips, size));
        rows.push(vec![real_eye.see(real.clone(), 0.0), real_eye.see(real, 90.0), eye.see(worn.clone(), 0.0), eye.see(worn, 90.0)]);
        if rows.len() == 3 {
            sheet(&rows, &to.join(format!("{kind}-{}.png", name.replace(' ', "-"))));
            rows.clear();
        }
    }
}

/// The trackers on waist, chest, feet, knees and elbows, and the same while they calibrate, whatever they do.
#[test]
fn poses_with_eight_trackers_and_calibrating() {
    let Some(to) = folder() else { return };
    let Some(mut eye) = Eye::new(Build::HUMAN) else { return };
    let hips = eye.player.rig.hips;
    let roles = [Role::Waist, Role::FootL, Role::FootR, Role::Chest, Role::KneeL, Role::KneeR, Role::ElbowL, Role::ElbowR];
    let mut rows = vec![];
    for (name, pose) in poses().into_iter().filter(|p| ["reach up", "a leg raised", "sit on a chair"].contains(&p.0)) {
        let mut row = vec![];
        for calibrating in [false, true] {
            let mut p = Person::new(Build::HUMAN, 1.75);
            for (i, r) in roles.into_iter().enumerate() {
                p.wear(10 + i as u32, r, Quat::from_scaled_axis(Vec3::new(1.0, 2.0, i as f32)), 1, (0.0, Vec3::ZERO));
            }
            let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
            for i in 0..390 {
                if i == 350 && calibrating {
                    w.start_calibrating();
                }
                let k = ((i as f32 / 90.0) - 2.0).clamp(0.0, 1.0);
                let f = pose(&p, k * k * (3.0 - 2.0 * k));
                p.step(&mut w, &f, 1.0 / 90.0);
            }
            if !calibrating {
                let real = on_stage(&p.skel, hips, p.size);
                row.extend([eye.see(real.clone(), 0.0), eye.see(real, 90.0)]);
            }
            let worn = on_stage(w.skeleton(), hips, p.size);
            row.extend([eye.see(worn.clone(), 0.0), eye.see(worn, 90.0)]);
        }
        rows.push(row);
        println!("{name}");
    }
    sheet(&rows, &to.join("eleven.png"));
}

/// What the fingers make of a controller: held loosely, the trigger, a finger off it, a fist, the thumb up, open; and felt fingers.
#[test]
fn fingers() {
    let Some(to) = folder() else { return };
    let Some(mut eye) = Eye::new(Build::HUMAN) else { return };
    let hips = eye.player.rig.hips;
    let h = |trigger, grip, trigger_touched, thumb_touched, curls| HandInput { trigger, grip, trigger_touched, thumb_touched, curls, wrist: None };
    let hands = [
        h(0.0, 0.2, true, true, None),
        h(1.0, 0.2, true, true, None),
        h(0.0, 1.0, false, true, None),
        h(1.0, 1.0, true, true, None),
        h(1.0, 1.0, true, false, None),
        h(0.0, 0.0, false, false, None),
        h(0.0, 0.0, false, false, Some([0.2, 0.0, 0.0, 1.0, 1.0])),
    ];
    let mut rows = [vec![], vec![]];
    for hand in hands {
        let mut p = Person::new(Build::HUMAN, 1.75);
        p.hands = [hand; 2];
        let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
        for i in 0..120 {
            let f = poses()[1].1(&p, (i as f32 / 60.0).min(1.0));
            p.step(&mut w, &f, 1.0 / 90.0);
        }
        let s = on_stage(w.skeleton(), hips, p.size);
        let (wrist, tall) = (s.world_pos(s.find("Right wrist").unwrap()), 2200.0);
        let of = tall / 1.75;
        let shot = |x: f32| Shot { page: [W as f32, H as f32], x: W as f32 * 0.5 + x * of, floor: H as f32 * 0.5 + wrist.y * of, tall };
        rows[0].push(eye.near(s.clone(), 0.0, shot(wrist.x)));
        rows[1].push(eye.near(s, -90.0, shot(wrist.z)));
    }
    sheet(&rows, &to.join("fingers.png"));
}

/// The back from the side: the person, then the avatar by head and hands, by a waist's tracker in its place, and by one that is off. `CHARACTERS`:
/// files of other avatars, each on a sheet of its own.
#[test]
fn backs_from_the_side() {
    let Some(to) = folder() else { return };
    for (body, avatar) in bodies() {
        let (Some(mut real_eye), Some(mut eye)) = (Eye::new(Build::HUMAN), Eye::of(&avatar)) else { return };
        let (real_hips, hips) = (real_eye.player.rig.hips, eye.player.rig.hips);
        let mut rows = vec![];
        for (_, pose) in poses().into_iter().filter(|p| ["stand", "look down", "lean", "crouch", "sit on a chair"].contains(&p.0)).chain([("reach down", reaches_down as fn(&Person, f32) -> Frame)]) {
            let mut row = vec![];
            for off in [None, Some(Vec3::ZERO), Some(Vec3::new(0.0, 0.0, 0.15)), Some(Vec3::new(0.0, 0.0, -0.15)), Some(Vec3::new(0.0, 0.10, 0.0))] {
                let (p, w) = worn_in(&avatar, off, pose);
                if row.is_empty() {
                    row.push(real_eye.see(on_stage(&p.skel, real_hips, p.size), 90.0));
                }
                let size = w.skeleton().local_scale[0].x / w.skeleton().rest_scale[0].x;
                row.push(eye.see(on_stage(w.skeleton(), hips, size), 90.0));
            }
            rows.push(row);
        }
        sheet(&rows, &to.join(format!("backs-{body}.png")));
    }
}
