//! Every animation drawn on the graphics card, off screen, on the made-up figures. With `ORBITERS_CHARACTER_PICTURES` naming a folder
//! it leaves a sheet for each there to look at: moments from left to right, the intro first. `ORBITERS_CHARACTER_ACTS` and
//! `ORBITERS_CHARACTER_TIMES` (`best-friend,first-sip` and `0.5,3.2`, seconds from the start) say which; `ORBITERS_CHARACTER_OWN` (a
//! model's file, or `1`) gives them things of a person's own, `ORBITERS_CHARACTER_REACTION=<id>` plays that from there on.
use orbiters_character::acts::{ACTS, Act};
use orbiters_character::extras::{Extras, Ready};
use orbiters_character::light::Light;
use orbiters_character::made_up::{Build, character};
use orbiters_character::player::Player;
use orbiters_character::stage::{Pipes, Shot, Stage};
use std::sync::Arc;

const W: u32 = 380;
const H: u32 = 520;
const BEHIND: [f32; 3] = [14.0, 16.0, 22.0];

struct Card {
    d: wgpu::Device,
    q: wgpu::Queue,
    pipes: Arc<Pipes>,
}
/// None where there is no graphics card (some of the machines these tests run on).
fn card() -> Option<Card> {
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
    let a =
        pollster::block_on(i.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() }))
            .ok()?;
    let (d, q) = pollster::block_on(a.request_device(&wgpu::DeviceDescriptor { required_limits: a.limits(), ..Default::default() })).ok()?;
    let pipes = Arc::new(Pipes::new(&d));
    Some(Card { d, q, pipes })
}

impl Card {
    /// The page with the character on it, and how many of its pixels are not the page's.
    fn draw(&self, stage: &mut Stage, player: &Player) -> (Vec<u8>, usize) {
        let shot = Shot { page: [W as f32, H as f32], x: W as f32 * 0.5, floor: H as f32 - 60.0, tall: 400.0 };
        let drawn = stage.taken(&self.d, &self.q, player, &Light::default(), &shot).unwrap();
        on_page(&drawn)
    }
}
fn on_page(drawn: &[u8]) -> (Vec<u8>, usize) {
    let mut n = 0;
    let page = drawn
        .chunks_exact(4)
        .flat_map(|p| {
            let clear = 1.0 - f32::from(p[3]) / 255.0;
            let to = [0, 1, 2].map(|k| (f32::from(p[k]) + BEHIND[k] * clear).min(255.0));
            n += usize::from((0..3).any(|k| (to[k] - BEHIND[k]).abs() > 6.0));
            [to[0] as u8, to[1] as u8, to[2] as u8, 255]
        })
        .collect();
    (page, n)
}

/// A sky over a field with an F in its upper left corner: which way up and round it is can be told.
fn screen() -> Arc<orbiters_character::thing::Mesh> {
    let (w, h) = orbiters_character::screen::PIXELS;
    let pixels = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| {
        let f = (40..80).contains(&x) && (60..300).contains(&y) || (40..200).contains(&x) && ((60..100).contains(&y) || (160..200).contains(&y));
        if f { [255, 255, 255, 255] } else if y > h / 2 { [40, 150, 50, 255] } else { [60, 120, 230, 255] }
    });
    orbiters_character::screen::with(pixels.collect()).unwrap()
}

fn times(a: &Act) -> Vec<f32> {
    if let Ok(t) = std::env::var("ORBITERS_CHARACTER_TIMES") {
        return t.split(',').filter_map(|x| x.parse().ok()).collect();
    }
    let share = |from: f32, long: f32, n: u32| (0..n).map(move |i| from + long * (i as f32 + 0.5) / n as f32);
    share(0.0, a.intro_len, 8).chain(share(a.intro_len, a.idle_len, 8)).collect()
}

#[test]
fn every_animation_is_drawn_on_the_made_up_figures() {
    let Some(card) = card() else { return };
    let folder = std::env::var_os("ORBITERS_CHARACTER_PICTURES").map(std::path::PathBuf::from);
    let only = std::env::var("ORBITERS_CHARACTER_ACTS").ok();
    let extras = Extras {
        drawing: std::env::var_os("ORBITERS_CHARACTER_OWN").and_then(|_| {
            let round = |x: f32, y: f32, r: f32| (0..24).map(|i| [x + r * (i as f32 * 0.28).cos(), y + r * (i as f32 * 0.28).sin()]).collect::<Vec<_>>();
            orbiters_character::extras::Drawing::new(&[
                round(0.5, 0.6, 0.3),
                round(0.2, 0.2, 0.12),
                round(0.8, 0.2, 0.12),
                vec![[0.4, 0.55]],
                vec![[0.6, 0.55]],
            ]).map(std::sync::Arc::new)
        }),
        plush: std::env::var_os("ORBITERS_CHARACTER_OWN")
            .filter(|p| p.len() > 2)
            .map(|p| Arc::new(orbiters_character::acts::Plush::new(&orbiters_character::model_file::read(p.as_ref()).unwrap())).into()),
        catch: std::array::from_fn(|i| {
            let p = std::env::var_os("ORBITERS_CHARACTER_OWN").filter(|p| p.len() > 2 && i < 2)?;
            Some(Arc::new(orbiters_character::hat::Thing::new(&*orbiters_character::model_file::read(p.as_ref()).unwrap())?).into())
        }),
        screen: std::env::var_os("ORBITERS_CHARACTER_OWN").map(|_| Arc::new(orbiters_character::screen::Screen::new(&screen()).unwrap()).into()),
        ..Extras::default()
    };
    let reacts = std::env::var("ORBITERS_CHARACTER_REACTION").ok();
    for (name, build) in [("human", Build::HUMAN), ("small", Build::SMALL), ("digitigrade", Build::DIGITIGRADE)] {
        if folder.is_none() && name == "small" {
            continue;
        }
        let (mut stage, mut player) = Stage::new(&card.d, &card.q, card.pipes.clone(), &character(build), &|| false).unwrap().unwrap();
        for a in ACTS.iter().filter(|a| only.as_ref().is_none_or(|o| o.split(',').any(|o| o == a.id))) {
            card.pipes.ready_for(&card.d, a);
            player.play_ready(a, Ready::new(a, &extras));
            let times = if folder.is_some() { times(a) } else { vec![a.intro_len * 0.75, a.intro_len + 1.0, a.intro_len + a.idle_len * 0.5] };
            let cols = times.len().min(8) as u32;
            let rows = (times.len() as u32).div_ceil(cols);
            let mut sheet = vec![0u8; (W * cols * H * rows * 4) as usize];
            for (i, t) in times.iter().enumerate() {
                if let Some(id) = &reacts {
                    if i == 0 {
                        player.seek(*t);
                        player.advance(0.0);
                        player.touch.wish(id);
                        let h = player.aim(orbiters_character::touch::Spot::Chest);
                        player.press(h);
                        player.let_go();
                    }
                    let from = if i == 0 { *t } else { times[i - 1] };
                    (0..((t - from) * 60.0).round() as u32).for_each(|_| player.advance(1.0 / 60.0));
                } else {
                    player.seek(*t);
                }
                let (page, n) = card.draw(&mut stage, &player);
                assert!(folder.is_some() || n > 9000, "{name}, {}: {n} pixels at {t} s", a.id);
                let (x, y) = (i as u32 % cols * W, i as u32 / cols * H);
                for r in 0..H {
                    let to = (((y + r) * W * cols + x) * 4) as usize;
                    sheet[to..][..(W * 4) as usize].copy_from_slice(&page[(r * W * 4) as usize..][..(W * 4) as usize]);
                }
            }
            if let Some(f) = &folder {
                image::save_buffer(f.join(format!("{}-{name}.png", a.id)), &sheet, W * cols, H * rows, image::ExtendedColorType::Rgba8).unwrap();
            }
        }
        // The pictures that stand for them, as a gallery has them.
        let (w, h) = (240, 300);
        let mut took = vec![];
        let (mut other, mut p) = (stage.again(&card.d, &card.q), player.again());
        let mut sheet = vec![0u8; (w * 8 * h * ACTS.len().div_ceil(8) as u32 * 4) as usize];
        for (i, a) in ACTS.iter().enumerate() {
            let began = std::time::Instant::now();
            card.pipes.ready_for(&card.d, a);
            p.play_ready(a, Ready::new(a, &extras));
            let made = began.elapsed();
            let pixels = other.still(&card.d, &card.q, &mut p, &Light::default(), [w, h]).unwrap();
            took.push(format!("{} {:.1}+{:.1}", a.id, made.as_secs_f32() * 1e3, (began.elapsed() - made).as_secs_f32() * 1e3));
            let (page, n) = on_page(&pixels);
            assert!(n > 5000, "{name}, {}: {n} pixels in its still", a.id);
            for r in 0..h {
                let to = ((i as u32 / 8 * h + r) * w * 8 + i as u32 % 8 * w) as usize * 4;
                sheet[to..][..(w * 4) as usize].copy_from_slice(&page[(r * w * 4) as usize..][..(w * 4) as usize]);
            }
        }
        if let Some(f) = &folder {
            println!("cost of the stills, {name}, ms (made + drawn): {}", took.join(", "));
            image::save_buffer(f.join(format!("stills-{name}.png")), &sheet, w * 8, h * ACTS.len().div_ceil(8) as u32, image::ExtendedColorType::Rgba8).unwrap();
        }
    }
}

/// What is taken off is not drawn and comes back as it was; what is pointed at is lit; a flame shines into the lens.
#[test]
fn what_it_wears_comes_off_and_a_flame_flares() {
    let Some(card) = card() else { return };
    let c = orbiters_character::made_up::dressed(character(Build::HUMAN));
    let (mut stage, mut player) = Stage::new(&card.d, &card.q, card.pipes.clone(), &c, &|| false).unwrap().unwrap();
    let act = orbiters_character::acts::act("arcane-summon").unwrap();
    card.pipes.ready_for(&card.d, act);
    player.play_ready(act, Ready::new(act, &Extras::default()));
    player.seek(act.intro_len + 2.0);
    let differs = |a: &[u8], b: &[u8]| a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 5)).count();
    let whole = card.draw(&mut stage, &player).0;
    let shirt = c.meshes.iter().position(|m| m.name == "Shirt").unwrap();
    stage.pointed = Some(shirt);
    assert!(differs(&whole, &card.draw(&mut stage, &player).0) > 1500);
    (stage.pointed, stage.hidden) = (None, (0..=shirt).map(|m| m == shirt).collect());
    assert!(differs(&whole, &card.draw(&mut stage, &player).0) > 3000);
    // Its pictures in the gallery wear what it wears.
    assert_eq!(stage.again(&card.d, &card.q).hidden, stage.hidden);
    stage.hidden = vec![];
    assert_eq!(differs(&whole, &card.draw(&mut stage, &player).0), 0);
    stage.rich.flares = false;
    assert!(differs(&whole, &card.draw(&mut stage, &player).0) > 1000);
}

/// Drawn by the pipelines for a body with nothing missing it is the picture those for one that dissolves make of it: with so little gone
/// that it shows nowhere, the others draw it.
#[test]
fn whole_and_dissolving_bodies_are_drawn_alike() {
    let Some(card) = card() else { return };
    let (mut stage, mut player) = Stage::new(&card.d, &card.q, card.pipes.clone(), &character(Build::DIGITIGRADE), &|| false).unwrap().unwrap();
    player.seek(ACTS[0].intro_len + 1.0);
    let shot = Shot { page: [W as f32, H as f32], x: W as f32 * 0.5, floor: H as f32 - 60.0, tall: 400.0 };
    let mut taken = |player: &Player| stage.taken(&card.d, &card.q, player, &Light::default(), &shot).unwrap();
    let whole = taken(&player);
    (player.frame.skin.dissolve, player.frame.skin.edge_width) = (1e-6, 0.0);
    let most = whole.iter().zip(taken(&player)).map(|(a, b)| a.abs_diff(b)).max().unwrap();
    assert!(most <= 1, "{most} of 255");
}
