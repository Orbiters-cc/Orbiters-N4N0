//! The made-up figures as the person who wears them sees them, on the graphics card and off screen. With `ORBITERS_CHARACTER_PICTURES`
//! naming a folder it leaves the pictures there to look at.
use orbiters_character::glam::{Quat, Vec2, Vec3};
use orbiters_character::format::{Alpha, Character, Material, Picture, Rim, RimBlend, Shading};
use orbiters_character::light::{Around, Light};
use orbiters_character::made_up::armature::{SIGN_SHAPE, armature};
use orbiters_character::made_up::{Build, character};
use orbiters_character::rig::Part;
use orbiters_character::stage::worn::{Look, Stance, WORN, Worn, sized};
use orbiters_character::stage::{Pipes, Stage};
use orbiters_character::wear::{How, Point, Pose, Taken, Wearer};
use std::sync::Arc;

const EYE: [f32; 4] = [-1.0, 1.0, -1.1, 1.0];
const FINE: f32 = 320.0;

fn card() -> Option<(wgpu::Device, wgpu::Queue)> {
    let backends = if cfg!(windows) {
        wgpu::Backends::DX12
    } else if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        wgpu::Backends::VULKAN
    };
    let i = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::default().with_env(),
        backend_options: wgpu::BackendOptions::default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: None,
    });
    let a = pollster::block_on(i.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })).ok()?;
    pollster::block_on(a.request_device(&wgpu::DeviceDescriptor { required_limits: a.limits(), ..Default::default() })).ok()
}

struct Room {
    d: wgpu::Device,
    q: wgpu::Queue,
    worn: Worn,
    wearer: Wearer,
    hips: Vec3,
    unit: f32,
    eyes: Vec3,
    light: Light,
}

impl Room {
    fn new(d: wgpu::Device, q: wgpu::Queue, build: Build) -> Self {
        Self::with_stage(d, q, build, true)
    }

    fn with_stage(d: wgpu::Device, q: wgpu::Queue, build: Build, worn: bool) -> Self {
        Self::of(d, q, &character(build), worn)
    }

    fn of(d: wgpu::Device, q: wgpu::Queue, c: &Character, worn: bool) -> Self {
        let pipes = Arc::new(Pipes::new(&d));
        let make = if worn { Stage::told } else { Stage::new };
        let (stage, player) = make(&d, &q, pipes, c, &|| false).unwrap().unwrap();
        Self::ready(d, q, stage, player)
    }

    fn ready(d: wgpu::Device, q: wgpu::Queue, stage: Stage, player: orbiters_character::player::Player) -> Self {
        let (rig, skel, chains, binds) = player.into_parts();
        let eyes = [Part::EyeL, Part::EyeR].map(|p| rig.part(&skel, p).0);
        let (hips, unit) = (skel.world_pos(rig.hips), rig.unit);
        let worn = Worn::new(&d, stage);
        Self { d, q, worn, wearer: Wearer::new(rig, skel, chains, binds, How::default()), hips, unit, eyes: (eyes[0] + eyes[1]) * 0.5, light: Light::default() }
    }

    /// The pixels of what these see, rows from the top, and how large each is.
    fn draw(&mut self, looks: &[Look]) -> Option<(Vec<u8>, [u32; 2])> {
        let mut palettes = [vec![], vec![]];
        palettes.iter_mut().enumerate().for_each(|(head, p)| self.wearer.palette(head == 1, p));
        let mut enc = self.d.create_command_encoder(&Default::default());
        let stance = Stance { palettes: [&palettes[0], &palettes[1]], shaped: Some(self.wearer.shaped()), hips: self.hips, unit: self.unit };
        self.worn.pose(&self.q, &mut enc, &self.d, &stance, &self.light, 0.011);
        let parts: Vec<[f32; 4]> = looks.iter().filter_map(|l| self.worn.seen(l)).collect();
        if parts.len() < looks.len() {
            return None;
        }
        let each: Vec<_> = looks.iter().zip(parts).map(|(l, p)| sized(p, l.sides, FINE, 32)).collect();
        let size = each.iter().fold([0; 2], |a: [u32; 2], (_, s)| [a[0].max(s[0]), a[1].max(s[1])]);
        let looks: Vec<Look> = looks.iter().zip(&each).map(|(l, (s, _))| l.within([s[0], s[0] + size[0] as f32 / FINE, s[2], s[2] + size[1] as f32 / FINE])).collect();
        Some(self.picture(enc, 0, &looks, size))
    }

    /// Of these, just so.
    fn picture(&mut self, mut enc: wgpu::CommandEncoder, first: usize, looks: &[Look], size: [u32; 2]) -> (Vec<u8>, [u32; 2]) {
        let [w, h] = [size[0] * looks.len() as u32, size[1]];
        let texture = self.d.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: WORN,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.worn.draw(&self.d, &self.q, &mut enc, first, looks, size, &texture);
        let row = (w * 4).next_multiple_of(256);
        let b = self.d.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row * h), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &b, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.q.submit([enc.finish()]);
        b.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        self.d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let all = b.slice(..).get_mapped_range().unwrap();
        (all.chunks_exact(row as usize).flat_map(|r| r[..w as usize * 4].to_vec()).collect(), [w, h])
    }
}

fn keep(name: &str, (pixels, [w, h]): &(Vec<u8>, [u32; 2])) {
    let Some(folder) = std::env::var_os("ORBITERS_CHARACTER_PICTURES").map(std::path::PathBuf::from) else { return };
    let page: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [0, 1, 2].map(|k| p[k].saturating_add(((255 - u32::from(p[3])) * 90 / 255) as u8))).collect();
    std::fs::create_dir_all(&folder).unwrap();
    image::save_buffer(folder.join(name), &page, *w, *h, image::ExtendedColorType::Rgb8).unwrap();
}
fn covered(p: &(Vec<u8>, [u32; 2])) -> usize {
    p.0.chunks_exact(4).filter(|p| p[3] > 127).count()
}

fn eyes(at: Vec3, down: f32, yaw: f32) -> [Look; 2] {
    let turn = Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(down.to_radians());
    [-0.032, 0.032].map(|x| Look::eye(Pose::new(at + turn * Vec3::X * x, turn), EYE))
}

/// A full texture, down to mips with padded rows, and meshes cross the upload boundary.
/// A cancelled upload must never produce a wearable avatar.
#[test]
fn preparing_ahead_sends_small_batches_and_keeps_every_pixel() {
    let Some((d, q)) = card() else { return };
    let pipes = Arc::new(Pipes::new(&d));
    let mut c = character(Build::DIGITIGRADE);
    let shirt = &mut c.pictures[0];
    let enlarged = image::load_from_memory(&shirt.data).unwrap().resize_exact(1024, 1024, image::imageops::FilterType::Nearest);
    let mut png = std::io::Cursor::new(Vec::new());
    enlarged.write_to(&mut png, image::ImageFormat::Png).unwrap();
    (shirt.data, shirt.width, shirt.height) = (png.into_inner(), 1024, 1024);
    let mut batches = vec![];
    let (a, p) = Stage::ahead(&d, pipes.clone(), &c, &|| false, |commands, bytes| {
        batches.push(bytes);
        q.submit([commands]);
        true
    }).unwrap().unwrap();
    assert!(batches.len() >= 2 && batches[0] == 4 << 20 && batches.iter().all(|n| *n <= 4 << 20), "{batches:?}");
    let mut ahead = Room::ready(d.clone(), q.clone(), a, p);
    let (b, p) = Stage::told(&d, &q, pipes.clone(), &c, &|| false).unwrap().unwrap();
    let mut now = Room::ready(d.clone(), q.clone(), b, p);
    let at = now.eyes;
    let glass = Pose::new(Vec3::new(at.x, 0.95, at.z + 1.2), Quat::IDENTITY);
    let mirror = [-0.032, 0.032].map(|x| Look::mirror(at + Vec3::X * x, glass, Vec2::new(1.4, 1.6)).unwrap());
    for pair in [eyes(at, 62.0, 0.0), mirror] {
        let expected = now.draw(&pair).unwrap();
        assert!(covered(&expected) > 5000 && ahead.draw(&pair).unwrap() == expected, "{pair:?}");
    }
    let mut attempted = 0;
    let cancelled = Stage::ahead(&d, pipes, &c, &|| false, |_, _| {
        attempted += 1;
        false
    }).unwrap();
    assert!(cancelled.is_none() && attempted == 1);
}

/// The ordinary stage submits all triangles. Its head collapses in the eyes alone. Both eyes, the
/// full reflection and the light falling on the body must agree down to the last byte.
#[test]
fn omitting_the_head_changes_no_pixel() {
    let Some((d, q)) = card() else { return };
    let mut full = Room::with_stage(d.clone(), q.clone(), Build::DIGITIGRADE, false);
    let mut worn = Room::new(d, q, Build::DIGITIGRADE);
    let at = worn.eyes;
    let glass = Pose::new(Vec3::new(at.x, 0.95, at.z + 1.2), Quat::IDENTITY);
    let mirror = [-0.032, 0.032].map(|x| Look::mirror(at + Vec3::X * x, glass, Vec2::new(1.4, 1.6)).unwrap());
    for pair in [eyes(at, 62.0, 0.0), eyes(at, 77.0, 30.0), mirror] {
        let expected = full.draw(&pair).unwrap();
        let got = worn.draw(&pair).unwrap();
        assert!(covered(&expected) > 5000 && got == expected, "{pair:?}");
    }
}

/// Looking down there is a body and no head before the eyes; straight ahead nothing of one; and the mirror has it whole.
#[test]
fn what_its_wearer_sees_of_it() {
    let Some((d, q)) = card() else { return };
    // (For the overlay's own trial in the VR sandbox: `ORBITERS_SHOW_CHARACTER`.)
    if let Some(folder) = std::env::var_os("ORBITERS_CHARACTER_PICTURES").map(std::path::PathBuf::from) {
        std::fs::write(folder.join("made-up.character"), character(Build::DIGITIGRADE).write().unwrap()).unwrap();
    }
    let mut room = Room::new(d, q, Build::DIGITIGRADE);
    let at = room.eyes;
    for (name, down) in [("down", 62.0), ("ahead", 15.0)] {
        if let Some(p) = room.draw(&eyes(at, down, 0.0)) {
            keep(&format!("worn-{name}.png"), &p);
            assert!(down < 60.0 || covered(&p) > 5000, "{name}: {}", covered(&p));
        }
    }
    // The eyes stand in the head: with it, they would see little else.
    let with_head = eyes(at, 62.0, 0.0).map(|l| l.with_head(true));
    let seen = room.draw(&with_head).unwrap();
    keep("worn-down-with-head.png", &seen);

    // From behind the eyes, back to back with nothing: where the head was there is nothing.
    let from_ahead = |head| [Look::eye(Pose::new(at + Vec3::Z * 0.9, Quat::from_rotation_y(180f32.to_radians())), [-0.3, 0.3, -0.1, 0.4]).with_head(head)];
    let (without, with) = (room.draw(&from_ahead(false)), room.draw(&from_ahead(true)).unwrap());
    keep("worn-face.png", &with);
    let gone = without.as_ref().map_or(0, covered);
    if let Some(p) = &without {
        keep("worn-no-face.png", p);
    }
    assert!(covered(&with) > 2000 && gone * 4 < covered(&with), "{gone} of {}", covered(&with));

    let glass = Pose::new(Vec3::new(at.x, 0.95, at.z + 1.2), Quat::IDENTITY);
    let looks = [-0.032, 0.032].map(|x| Look::mirror(at + Vec3::X * x, glass, Vec2::new(1.4, 1.6)).unwrap());
    let p = room.draw(&looks).unwrap();
    keep("worn-mirror.png", &p);
    assert!(covered(&p) > 5000);
}

/// What some rooms look like, by where one looks: SteamVR's own grey one, purple curtains with a bluer light on one side, a bright day, a dark blue one with
/// a magenta glow low in one corner, a red one and a warm one.
fn rooms() -> [(&'static str, fn(Vec3) -> [u8; 3]); 6] {
    [
        ("default", |w| [(70.0 + 45.0 * w.y) as u8; 3].map(|c| c.max(30))),
        ("purple", |w| {
            let fold = 0.75 + 0.25 * (w.x.atan2(w.z) * 26.0).sin();
            let near = (w.dot(Vec3::new(-0.8, 0.3, 0.5).normalize()) * 0.5 + 0.5).powi(4);
            if w.y < -0.3 { [28, 16, 40] } else { [(60.0 + 130.0 * near) * fold, (14.0 + 40.0 * near) * fold, (80.0 + 165.0 * near) * fold].map(|c| c as u8) }
        }),
        ("bright", |w| {
            let sun = (w.dot(Vec3::new(0.75, 0.55, 0.35).normalize()).max(0.0)).powi(24);
            let sky = if w.y > 0.0 { [120.0, 170.0, 225.0] } else { [150.0, 135.0, 105.0] };
            sky.map(|c| (c + 220.0 * sun).min(255.0) as u8)
        }),
        ("blue", |w| {
            let up = (w.y * 0.5 + 0.5).clamp(0.0, 1.0);
            let glow = ((w.dot(Vec3::new(-0.75, -0.25, -0.6).normalize()) - 0.72) / 0.28).max(0.0);
            [170.0 * glow, 8.0 + 26.0 * up + 6.0 * glow, 25.0 + 60.0 * up + 120.0 * glow].map(|c| c as u8)
        }),
        ("red", |w| [(120.0 + 30.0 * w.y) as u8, 22, 20]),
        ("warm", |w| if w.y < -0.3 { [110, 88, 62] } else { [205, 175, 130] }),
    ]
}

/// The avatar has the light of the room it is in, and whoever wears a dark one sees it there as well as before. (With `ORBITERS_CHARACTER_PICTURES`:
/// before and after beside each other, in the mirror and from their eyes, each before its room.)
#[test]
fn the_light_of_the_room_is_on_it() {
    let Some((d, q)) = card() else { return };
    let bright = |p: &(Vec<u8>, [u32; 2])| {
        let all: Vec<f32> = p.0.chunks_exact(4).filter(|p| p[3] > 250).map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])).collect();
        all.iter().sum::<f32>() / all.len() as f32
    };
    let files = std::env::var("CHARACTERS").unwrap_or_default();
    let more = files.split(';').filter(|f| !f.is_empty()).map(|f| Character::read(&std::fs::read(f).unwrap()[..]).unwrap());
    let mut wrong = vec![];
    let mut dark = character(Build::HUMAN);
    dark.materials.iter_mut().for_each(|m| m.color = [0.03, 0.03, 0.035, 1.0]);
    for (who, c) in [character(Build::HUMAN), character(Build::DIGITIGRADE), dark].into_iter().chain(more).enumerate() {
        let (stage, player) = Stage::told(&d, &q, Arc::new(Pipes::new(&d)), &c, &|| false).unwrap().unwrap();
        let mut it = Room::ready(d.clone(), q.clone(), stage, player);
        let at = it.eyes;
        let tall = at.y * 1.25;
        let glass = Pose::new(Vec3::new(at.x, 0.5 * tall, at.z + 0.8 * tall), Quat::IDENTITY);
        for (name, room) in rooms() {
            let mut around = Around::default();
            around.look((0..128).flat_map(|y| (0..64).map(move |p| Quat::from_rotation_y(y as f32 / 128.0 * std::f32::consts::TAU) * Quat::from_rotation_x((p as f32 / 63.0 - 0.5) * 3.0) * Vec3::Z)).map(|w| (w, room(w))));
            let mirror = [Look::mirror(at, glass, Vec2::new(0.9 * tall, 1.05 * tall)).unwrap()];
            let down = [eyes(at, 58.0, 0.0)[0]];
            for (view, looks) in [("mirror", &mirror), ("own", &down)] {
                it.light = Light::default();
                let Some(before) = it.draw(looks) else { continue };
                it.light = around.light(0.0);
                let after = it.draw(looks).unwrap();
                beside(&format!("light-{who}-{name}-{view}.png"), &before, &after, room);
                let (b, a) = (bright(&before), bright(&after));
                println!("{who} {name} {view}: {b:.1} before, {a:.1} after");
                if !(a > 0.85 * b && a < 1.45 * b + 8.0) {
                    wrong.push(format!("{who} {name} {view}: {b} before, {a} after"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Two pictures beside each other, each before this room.
fn beside(name: &str, a: &(Vec<u8>, [u32; 2]), b: &(Vec<u8>, [u32; 2]), room: fn(Vec3) -> [u8; 3]) {
    let Some(folder) = std::env::var_os("ORBITERS_CHARACTER_PICTURES").map(std::path::PathBuf::from) else { return };
    let [w, h] = a.1;
    let mut page = vec![0u8; (2 * w * h * 3) as usize];
    for (k, p) in [a, b].into_iter().enumerate() {
        for (i, c) in p.0.chunks_exact(4).enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            // (In the mirror they see what is behind themselves.)
            let back = room(Vec3::new((x as f32 / w as f32 - 0.5) * 1.1, 0.5 - y as f32 / h as f32, -1.0).normalize());
            let to = 3 * (y * 2 * w + k as u32 * w + x) as usize;
            (0..3).for_each(|n| page[to + n] = c[n].saturating_add((u32::from(back[n]) * (255 - u32::from(c[3])) / 255) as u8));
        }
    }
    std::fs::create_dir_all(&folder).unwrap();
    image::save_buffer(folder.join(name), &page, 2 * w, h, image::ExtendedColorType::Rgb8).unwrap();
}

/// The figure that stands in for an avatar without files here has its sentence on its chest, which reads from left to right before it and in the mirror.
/// With `ORBITERS_SIGN` naming a picture, that is on it in the pictures kept.
#[test]
fn what_a_stand_in_says_reads_the_same_way_in_the_mirror() {
    let Some((d, q)) = card() else { return };
    let (w, h) = (200, (200.0 * SIGN_SHAPE) as u32);
    let png = |p: image::RgbaImage| {
        let mut data = std::io::Cursor::new(vec![]);
        p.write_to(&mut data, image::ImageFormat::Png).unwrap();
        Picture { width: p.width(), height: p.height(), linear: false, data: data.into_inner() }
    };
    // Red before green, and blue under both.
    let plain = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(if y > h * 3 / 4 { [0, 0, 255, 255] } else if x < w / 2 { [255, 0, 0, 255] } else { [0, 255, 0, 255] }));
    let theirs = std::env::var_os("ORBITERS_SIGN").map(|f| image::open(f).unwrap().into_rgba8());
    for (sign, checked) in [(Some(plain), true), (theirs, false)] {
        let Some(sign) = sign else { continue };
        let mut room = Room::of(d.clone(), q.clone(), &armature(png(sign)), true);
        let at = room.eyes;
        let ahead = [Look::eye(Pose::new(at + Vec3::new(0.0, -0.2, 1.3), Quat::from_rotation_y(180f32.to_radians())), [-0.5, 0.5, -1.2, 0.5]).with_head(true)];
        let glass = Pose::new(Vec3::new(at.x, 0.95, at.z + 0.7), Quat::IDENTITY);
        let mirror = [Look::mirror(at, glass, Vec2::new(1.4, 1.9)).unwrap()];
        for (name, looks) in [("ahead", ahead), ("mirror", mirror)] {
            let p = room.draw(&looks).unwrap();
            if !checked {
                keep(&format!("stand-in-{name}.png"), &p);
                continue;
            }
            // The middle of each colour.
            let middle = |k: usize| {
                let (mut n, mut sum) = (0.0f32, Vec2::ZERO);
                for (i, c) in p.0.chunks_exact(4).enumerate() {
                    if (0..3).all(|j| if j == k { c[j] > 120 } else { c[j] < 60 }) {
                        n += 1.0;
                        sum += Vec2::new((i as u32 % p.1[0]) as f32, (i as u32 / p.1[0]) as f32);
                    }
                }
                assert!(n > 100.0, "{name}: colour {k} is there: {n}");
                sum / n
            };
            let [red, green, blue] = [0, 1, 2].map(middle);
            assert!(red.x + 10.0 < green.x && blue.y > red.y + 5.0 && blue.y > green.y + 5.0, "{name}: {red} {green} {blue}");
        }
        if !checked {
            keep("stand-in-down.png", &room.draw(&eyes(at, 60.0, 0.0)).unwrap());
        }
    }
}

/// That figure is a little clear, and one body all the same: where its joints lie in its limbs, an arm before its chest, or its back behind its front,
/// as much of the room shows as anywhere else. The words on it are whole, and dark enough to be read in the light of every room, before nothing at all.
/// (With `ORBITERS_CHARACTER_PICTURES` and `ORBITERS_SIGN`: each before its room, in the studio's light and in the room's.)
#[test]
fn a_stand_in_is_one_clear_body_with_words_to_read() {
    let Some((d, q)) = card() else { return };
    let png = |p: image::RgbaImage| {
        let mut data = std::io::Cursor::new(vec![]);
        p.write_to(&mut data, image::ImageFormat::Png).unwrap();
        Picture { width: p.width(), height: p.height(), linear: false, data: data.into_inner() }
    };
    let ink = |a: u8| png(image::RgbaImage::from_pixel(64, (64.0 * SIGN_SHAPE) as u32, image::Rgba([0, 0, 0, a])));
    let theirs = std::env::var_os("ORBITERS_SIGN").map(|f| png(image::open(f).unwrap().into_rgba8()));
    let [mut plain, mut full] = [0, 255].map(|a| Room::of(d.clone(), q.clone(), &armature(ink(a)), true));
    // (`ORBITERS_CLEAR`: and so clear, to choose by.)
    let clear = std::env::var("ORBITERS_CLEAR").ok().and_then(|c| c.parse::<f32>().ok());
    let mut shown = theirs.map(|p| {
        let mut it = armature(p);
        it.materials.iter_mut().filter(|m| m.clear > 0.0).for_each(|m| m.clear = clear.unwrap_or(m.clear));
        Room::of(d.clone(), q.clone(), &it, true)
    });
    let at = plain.eyes;
    let tall = at.y * 1.1;
    let glass = Pose::new(Vec3::new(at.x, 0.52 * tall, at.z + 0.8), Quat::IDENTITY);
    let mirror = [Look::mirror(at, glass, Vec2::new(0.8 * tall, 1.1 * tall)).unwrap()];
    let ahead = [Look::eye(Pose::new(at + Vec3::new(0.35, -0.2, 0.8), Quat::from_rotation_y(200f32.to_radians())), [-0.6, 0.6, -1.0, 0.5]).with_head(true)];
    let down = [eyes(at, 58.0, 0.0)[0]];
    let light = |c: &[u8]| {
        let of = |c: u8| (f32::from(c) / 255.0 + 0.055).powf(2.4) / 1.055f32.powf(2.4);
        0.2126 * of(c[0]) + 0.7152 * of(c[1]) + 0.0722 * of(c[2])
    };
    for (name, looks) in [("mirror", &mirror), ("ahead", &ahead), ("own", &down)] {
        let p = plain.draw(looks).unwrap();
        // How much there is of it, wherever there is all of a pixel: everywhere the same.
        let whole = (0..p.0.len() / 4).filter(|i| {
            let (x, y) = (*i as u32 % p.1[0], *i as u32 / p.1[0]);
            x > 0 && y > 0 && x + 1 < p.1[0] && y + 1 < p.1[1] && [(0, 1), (2, 1), (1, 0), (1, 2)].iter().all(|(a, b)| p.0[(((y + b - 1) * p.1[0] + x + a - 1) * 4 + 3) as usize] > 120)
        });
        let much: Vec<u8> = whole.map(|i| p.0[4 * i + 3]).collect();
        let (least, most) = (much.iter().min().unwrap(), much.iter().max().unwrap());
        let usual = much.iter().filter(|a| (149..=157).contains(*a)).count();
        assert!(much.len() > 5000 && *most <= 157 && usual * 100 > much.len() * 97, "{name}: {least} to {most}, {usual} of {}", much.len());
    }
    let mut lights = vec![("studio", Light::default(), rooms()[0].1)];
    for (name, room) in rooms() {
        let mut around = Around::default();
        around.look((0..128).flat_map(|y| (0..64).map(move |p| Quat::from_rotation_y(y as f32 / 128.0 * std::f32::consts::TAU) * Quat::from_rotation_x((p as f32 / 63.0 - 0.5) * 3.0) * Vec3::Z)).map(|w| (w, room(w))));
        lights.push((name, around.light(0.0), room));
    }
    for (name, of, room) in lights {
        (plain.light, full.light) = (of, of);
        for (view, looks) in [("mirror", &mirror), ("ahead", &ahead)] {
            let (a, b) = (plain.draw(looks).unwrap(), full.draw(looks).unwrap());
            assert_eq!(a.1, b.1);
            // The words' colour and the chest's right there, over nothing: every other room only makes the chest lighter.
            let mut contrast: Vec<f32> = a.0.chunks_exact(4).zip(b.0.chunks_exact(4)).filter(|(_, b)| b[3] == 255).map(|(a, b)| (light(a) + 0.05) / (light(b) + 0.05)).collect();
            contrast.sort_by(f32::total_cmp);
            println!("{name} {view}: {:.1} to one at least, {:.1} in the middle", contrast[contrast.len() / 100], contrast[contrast.len() / 2]);
            assert!(contrast.len() > 500 && contrast[contrast.len() / 100] >= 4.5, "{name} {view}: {:?}", contrast.first());
        }
        if let Some(it) = &mut shown {
            it.light = of;
            let (m, a) = (it.draw(&mirror).unwrap(), it.draw(&ahead).unwrap());
            beside(&format!("stand-in-{name}-mirror.png"), &m, &m, room);
            beside(&format!("stand-in-{name}-ahead.png"), &a, &a, room);
            if let Some(o) = it.draw(&down) {
                beside(&format!("stand-in-{name}-own.png"), &o, &o, room);
            }
        }
    }
}

/// While they calibrate, a person's tracked points lie over the body, in the room and in the mirror; their own headset's in the mirror alone;
/// and nothing of them is left after.
#[test]
fn the_tracked_points_are_in_the_room_and_in_the_mirror() {
    let Some((d, q)) = card() else { return };
    let mut room = Room::new(d, q, Build::HUMAN);
    let at = room.eyes;
    let ink = Vec3::ONE;
    // Before the chest and beside the body, each with where its part is.
    let points = [(Taken::Yes, 0.0), (Taken::No, 0.2), (Taken::Lost, -0.2)].map(|(how, x)| Point {
        at: at + Vec3::new(x, -0.5, 0.35),
        part: (how == Taken::Yes).then_some(at + Vec3::new(0.0, -0.7, 0.1)),
        how,
        head: false,
        outline: false,
    });
    let glass = Pose::new(Vec3::new(at.x, 0.95, at.z + 1.2), Quat::IDENTITY);
    let mirror = [-0.032, 0.032].map(|x| Look::mirror(at + Vec3::X * x, glass, Vec2::new(1.4, 1.6)).unwrap());
    let differ = |a: &(Vec<u8>, [u32; 2]), b: &(Vec<u8>, [u32; 2])| a.1 != b.1 || a.0.chunks_exact(4).zip(b.0.chunks_exact(4)).filter(|(a, b)| a != b).count() > 60;
    for (name, looks) in [("room", eyes(at, 50.0, 0.0)), ("glass", mirror)] {
        let without = room.draw(&looks).unwrap();
        room.worn.mark(&room.d, &room.q, &points, ink, 1.0);
        let with = room.draw(&looks).unwrap();
        keep(&format!("points-{name}.png"), &with);
        assert!(differ(&with, &without), "{name}: the points are there");

        let own = [Point { at, part: None, how: Taken::Yes, head: true, outline: false }];
        room.worn.mark(&room.d, &room.q, &own, ink, 1.0);
        let own = room.draw(&looks).unwrap();
        assert_eq!(differ(&own, &without), name == "glass", "{name}: the person's own headset");

        // The avatar simply worn, no game running: a ring at the tracker, and nothing from there to its part.
        let ring = |part| [Point { part, outline: true, ..points[0] }];
        room.worn.mark(&room.d, &room.q, &ring(points[0].part), ink, 1.0);
        let outlined = room.draw(&looks).unwrap();
        keep(&format!("outlines-{name}.png"), &outlined);
        assert!(differ(&outlined, &without), "{name}: the outline is there");
        room.worn.mark(&room.d, &room.q, &ring(None), ink, 1.0);
        assert!(!differ(&room.draw(&looks).unwrap(), &outlined), "{name}: and no line to its part");

        room.worn.mark(&room.d, &room.q, &[], ink, 0.0);
        assert!(!differ(&room.draw(&looks).unwrap(), &without), "{name}: nothing of them is left");
    }
}

#[test]
fn a_small_mirror_resolves_its_own_pixels_and_keeps_both_eyes_identical() {
    let Some((d, q)) = card() else { return };
    let mut room = Room::new(d, q, Build::DIGITIGRADE);
    let at = room.eyes;
    let glass = Pose::new(Vec3::new(at.x, 0.95, at.z + 1.2), Quat::IDENTITY);
    let looks = [-0.032, 0.032].map(|x| Look::mirror(at + Vec3::X * x, glass, Vec2::new(1.0, 1.8)).unwrap());
    room.draw(&eyes(at, 62.0, 0.0)).unwrap();
    let device = room.d.clone();
    let enc = || device.create_command_encoder(&Default::default());
    room.picture(enc(), 0, &looks, [1344, 704]);
    let body = room.worn.sheet_bytes();
    for (size, rows) in [([256, 448], 448), ([512, 768], 384)] {
        let expected = room.picture(enc(), 0, &looks, size);
        let got = room.picture(enc(), 2, &looks, size);
        let off: Vec<u8> = got.0.iter().zip(&expected.0).map(|(a, b)| a.abs_diff(*b)).filter(|by| *by > 0).collect();
        // (In two parts the card rounds a value in millions the other way: one step, in a pixel or two. In one piece, none.)
        let most = if rows < size[1] as u64 { 16 } else { 0 };
        assert!(covered(&got) > 5000 && got.1 == expected.1 && off.len() <= most && off.iter().all(|by| *by == 1), "{size:?}: {} values differ, by {:?} at most", off.len(), off.iter().max());
        assert_eq!(room.worn.sheet_bytes() - body, 36 * u64::from(size[0]) * rows);
    }
    room.worn.rests();
    assert_eq!(room.worn.sheet_bytes(), 0);
}

/// A mirror shows nothing beyond its edges, however much larger the picture is that it has: from ahead, from the side, and small as it is.
#[test]
fn the_mirror_ends_at_its_edges() {
    let Some((d, q)) = card() else { return };
    let mut room = Room::new(d, q, Build::HUMAN);
    let size = Vec2::new(0.36, 0.45);
    let glass = Pose::new(Vec3::new(room.eyes.x, room.eyes.y - 0.25, room.eyes.z + 0.9), Quat::IDENTITY);
    for aside in [0.0, 0.8, -1.4] {
        let look = Look::mirror(room.eyes + Vec3::X * aside, glass, size).unwrap();
        // (The palettes and the light are what they were.)
        room.draw(&[look.with_head(true)]);
        let [l, r, b, t] = look.sides;
        // Half as large again to every side.
        let (w, h) = ((r - l) * 0.5, (t - b) * 0.5);
        let px = [512, 768];
        let (all, _) = room.picture(room.d.create_command_encoder(&Default::default()), 2, &[look.within([l - w, r + w, b - h, t + h])], px);
        let (mut inside, mut outside) = (0, 0);
        for y in 0..px[1] {
            for x in 0..px[0] {
                let there = all[((y * px[0] + x) * 4 + 3) as usize] > 0;
                let within = (px[0] / 4 - 1..=px[0] * 3 / 4).contains(&x) && (px[1] / 4 - 1..=px[1] * 3 / 4).contains(&y);
                *(if within { &mut inside } else { &mut outside }) += usize::from(there);
            }
        }
        assert!(outside == 0 && (aside != 0.0 || inside > 20_000), "{aside}: {inside} in it, {outside} beyond it");
    }
}

/// What it says the body takes has all of it.
#[test]
fn nothing_of_the_body_is_cut_off() {
    let Some((d, q)) = card() else { return };
    let mut room = Room::new(d, q, Build::DIGITIGRADE);
    let away = Look::eye(Pose::new(room.hips + Vec3::new(0.0, 0.2, 3.0), Quat::from_rotation_y(180f32.to_radians())), EYE).with_head(true);
    let part = room.draw(&[away]).unwrap();
    let n = covered(&part);
    let [w, h] = part.1;
    let at = |x: u32, y: u32| part.0[((y * w + x) * 4 + 3) as usize];
    let edge = (0..w).any(|x| at(x, 0) > 0 || at(x, h - 1) > 0) || (0..h).any(|y| at(0, y) > 0 || at(w - 1, y) > 0);
    assert!(n > 3000 && !edge, "{n} {edge}");
}

/// A rim lights the edges and leaves what faces one alone; and light laid over a body hides nothing where it is black.
#[test]
fn a_rim_is_at_the_edges_and_black_light_hides_nothing() {
    let Some((d, q)) = card() else { return };
    let face = |change: &dyn Fn(&mut Character)| {
        let mut c = character(Build::HUMAN);
        let dark = Material { color: [0.1, 0.05, 0.12, 1.0], shading: Shading::Toon, ..Material::default() };
        c.materials.iter_mut().for_each(|m| *m = dark.clone());
        change(&mut c);
        let (stage, player) = Stage::told(&d, &q, Arc::new(Pipes::new(&d)), &c, &|| false).unwrap().unwrap();
        let mut room = Room::ready(d.clone(), q.clone(), stage, player);
        let from = Pose::new(room.eyes + Vec3::Z * 0.9, Quat::from_rotation_y(180f32.to_radians()));
        room.draw(&[Look::eye(from, [-0.3, 0.3, -0.1, 0.4]).with_head(true)]).unwrap()
    };
    let plain = face(&|_| ());
    let rim = Rim { color: [2.0, 0.0, 2.0, 1.0], laid: 0.0, glow: 1.0, outward: true, power: 3.0, begins: 0.2, whole: 0.5, light: [0.0, 0.0, 1.0], ..Rim::default() };
    let lit = face(&|c| c.materials.iter_mut().for_each(|m| m.rims = vec![rim]));
    keep("worn-rim.png", &lit);
    let magenta = lit.0.chunks_exact(4).filter(|p| p[0] > 200 && p[2] > 200 && p[1] < 120).count();
    let same = lit.0.chunks_exact(4).zip(plain.0.chunks_exact(4)).filter(|(a, b)| a[3] > 127 && a == b).count();
    let all = covered(&plain);
    assert!(magenta * 50 > all && same * 3 > all, "{magenta} magenta and {same} untouched of {all}");
    let under = face(&|c| {
        let mut over = c.meshes[0].clone();
        let n = c.materials.len();
        over.positions.iter_mut().zip(&over.normals).for_each(|(p, n)| *p += *n * 0.002);
        over.submeshes.iter_mut().for_each(|s| s.material = n);
        c.meshes.push(over);
        c.materials.push(Material { color: [0.0, 0.0, 0.0, 1.0], shading: Shading::Flat, alpha: Alpha::Add, ..Material::default() });
    });
    assert!(under == plain, "black light changed the picture");
}

/// A matcap is the picture of a ball: a surface has the colour that ball has where it faces the same way, as one sees them.
#[test]
fn a_ball_colours_a_body_by_the_way_it_faces() {
    let Some((d, q)) = card() else { return };
    let face = |ball: bool| {
        let mut c = character(Build::HUMAN);
        // Its left half red and its right half blue, and green in both its upper half.
        let side = 64;
        let img = image::RgbaImage::from_fn(side, side, |x, y| {
            let green = if y < side / 2 { 255 } else { 0 };
            image::Rgba(if x < side / 2 { [255, green, 0, 255] } else { [0, green, 255, 255] })
        });
        let mut data = std::io::Cursor::new(vec![]);
        img.write_to(&mut data, image::ImageFormat::Png).unwrap();
        c.pictures.push(Picture { width: side, height: side, linear: false, data: data.into_inner() });
        let picture = Some(c.pictures.len() - 1);
        let all = Rim { color: [1.0; 4], laid: 1.0, power: 1.0, begins: -2.0, whole: -1.0, light: [0.0, 0.0, 1.0], blend: RimBlend::Replace, ..Rim::default() };
        let by = Rim { color: [1.0; 4], picture, blend: RimBlend::Ball, ..Rim::default() };
        let plain = Material { color: [0.2, 0.2, 0.2, 1.0], shading: Shading::Unlit, rims: if ball { vec![by, all] } else { vec![] }, ..Material::default() };
        c.materials.iter_mut().for_each(|m| *m = plain.clone());
        c.check().unwrap();
        let (stage, player) = Stage::told(&d, &q, Arc::new(Pipes::new(&d)), &c, &|| false).unwrap().unwrap();
        let mut room = Room::ready(d.clone(), q.clone(), stage, player);
        let from = Pose::new(room.eyes + Vec3::Z * 0.9, Quat::from_rotation_y(180f32.to_radians()));
        room.draw(&[Look::eye(from, [-0.3, 0.3, -0.1, 0.4]).with_head(true)]).unwrap()
    };
    let (plain, seen) = (face(false), face(true));
    keep("worn-ball.png", &seen);
    assert_eq!(covered(&plain), covered(&seen));
    let [w, h] = seen.1;
    let count = |of: &dyn Fn(u32, u32, &[u8]) -> bool| (0..w * h).filter(|i| of(i % w, i / w, &seen.0[*i as usize * 4..][..4])).count();
    let (red, blue) = (|p: &[u8]| p[3] > 200 && p[0] > 150 && p[2] < 90, |p: &[u8]| p[3] > 200 && p[2] > 150 && p[0] < 90);
    let right = count(&|x, _, p| x * 2 < w && red(p)) + count(&|x, _, p| x * 2 >= w && blue(p));
    let wrong = count(&|x, _, p| x * 2 < w && blue(p)) + count(&|x, _, p| x * 2 >= w && red(p));
    assert!(right * 2 > covered(&seen) && wrong * 4 < right, "{right} {wrong} of {}", covered(&seen));
    // The crown of the head faces up, and what is under the chin down.
    let green = |p: &[u8]| p[3] > 200 && p[1] > 150;
    let (up, down) = (count(&|_, y, p| y * 4 < h && green(p)), count(&|_, y, p| y * 4 < h && p[3] > 200 && p[1] < 90));
    assert!(up > down * 2, "{up} {down}");
}
