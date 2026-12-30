//! Batch 1308: what is seen from the press on Play until VRChat shows its own picture ([`crate::launching`]). Everything in it is made up; the
//! pictures' cache is the run's own ([`super::sandbox_user_data`]).
//!
//! `--only b1308-cards`: the card, as the headset has it and as the window has it, in every language: `card-<vr|window>-<state>-<lang>.png`.
//!
//! `--only b1308-launching`: N4N0's window through a start, from the press itself, on the clock (on the graphics card with
//! `ORBITERS_SHOT_GPU=card`). `window-<way>-<n>-<ms>.png`, the milliseconds since the press. The ways:
//! - `places`: three light copies in the cache: the dark, the night, the first place growing out of it, one becoming the next, and VRChat there;
//! - `none`: nothing in the cache: the night alone;
//! - `calm`: the same three with reduced motion: no wave, a fade through the dark;
//! - `plain`: the interface on Optimized: the painted points, no graphics card;
//! - `fails`: the service says why it failed; - `given-up`: it was given up; - `waits`: Easy Anti-Cheat's wait takes its place on the page.
//!
//! Printed: how long after the press the first dark was there, and the longest frame. The headset's own view of the wave is filmed by
//! `--world-bench <out> --waves` ([`crate::overlay::worlds`]).

use super::*;
use crate::launching::{self, Card, Part, Says};
use crate::overlay::worlds::cache::{Disk, Validators};
use crate::overlay::worlds::light::{Light, SKY};
use crate::overlay::Canvas;
use orbiters_core::launcher::{Action, Game, LastStart, LaunchMode, StartHeld};
use orbiters_reconstruct::gaussians::Gaussians;
use orbiters_reconstruct::sky::SkyMap;

pub(super) fn cards(out: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    let long = "Made-up reason: another program on this computer holds what VRChat needs, and it has to be closed before VRChat can start."; // i18n: not shown (a made-up reason)
    let states = [
        ("starting", Says::Starting, None, None),
        ("loading", Says::Loading, Some("The Lighthouse at the End of a Rather Long Pier"), Some(Part::Hide)), // i18n: not shown (a made-up world)
        ("failed", Says::Failed(long.into()), None, Some(Part::Again)),
    ];
    for language in std::iter::once(orbiters_i18n::Language::En).chain(orbiters_i18n::Language::TRANSLATED) {
        orbiters_i18n::in_language(language, || -> anyhow::Result<()> {
            for (state, says, world, hover) in &states {
                let card = Card { id: 1, says: says.clone(), world: world.map(str::to_owned) };
                let tag = language.tag();
                let [w, h] = if card.failed() { launching::VR_FAILED_PX } else { launching::VR_PX };
                let size = card.size();
                let window = [(size.x + 60.0) as u32, (size.y + 40.0) as u32];
                for (place, [w, h], at, s, ground) in [("vr", [w, h], Pos2::ZERO, launching::VR_S, crate::world_notice::GROUND), ("window", window, pos2(30.0, 20.0), 1.0, 0.94)] {
                    let mut canvas = Canvas::new(w, h);
                    for _ in 0..2 {
                        canvas.paint(0.0, |p| launching::paint(p, at, s, ground, &card, *hover));
                    }
                    let path = out.join(format!("card-{place}-{state}-{tag}.png"));
                    save_png(&path, &over_ground(canvas.pixels(), w, h))?;
                    println!("{}", path.display());
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// A made-up place as a light copy has it: a floor of tiles, columns in rings, a ball of light, hills far off, a sky of its own colours.
fn place(name: &str, hue: usize) -> Light {
    let turn = |c: [f32; 3]| [c[hue % 3], c[(hue + 1) % 3], c[(hue + 2) % 3]];
    let own = |i: usize, salt: usize| {
        let h = (i as u32).wrapping_mul(0x9e37_79b9) ^ (salt as u32).wrapping_mul(0x85eb_ca6b);
        let h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
        (h ^ (h >> 16)) as f32 / u32::MAX as f32
    };
    let mut g = Gaussians::default();
    let mut put = |at: [f32; 3], size: [f32; 3], color: [f32; 3]| g.push(at, size.map(f32::ln), [1.0, 0.0, 0.0, 0.0], 3.0, turn(color));
    for x in -70..70_i32 {
        for z in -70..70_i32 {
            let (fx, fz) = (x as f32 * 0.25, z as f32 * 0.25);
            let light = if (x.div_euclid(4) + z.div_euclid(4)) % 2 == 0 { 0.34 } else { 0.22 };
            put([fx, 0.0, fz], [0.12, 0.006, 0.12], [light, light * 0.9, light * 0.8]);
        }
    }
    for ring in 0..3 {
        let (n, far) = (7 + ring * 4 + hue % 2, 5.0 + 4.5 * ring as f32);
        for k in 0..n {
            let round = (k as f32 + 0.5) / n as f32 * std::f32::consts::TAU;
            for i in 0..900 {
                let (a, up) = (own(i, k) * std::f32::consts::TAU, own(i, k + 50) * (2.6 + ring as f32));
                let lit = 0.45 + 0.4 * a.sin().max(0.0);
                put([round.sin() * far + a.cos() * 0.28, up, round.cos() * far + a.sin() * 0.28], [0.035; 3], [lit, lit * 0.62, lit * 0.45]);
            }
        }
    }
    for i in 0..4000 {
        let (up, round) = (own(i, 3) * 2.0 - 1.0, own(i, 4) * std::f32::consts::TAU);
        let flat = (1.0 - up * up).sqrt();
        put([round.cos() * flat * 0.9, 2.6 + up * 0.9, 6.5 + round.sin() * flat * 0.9], [0.05; 3], [0.95, 0.8, 0.5]);
    }
    for i in 0..9000 {
        let (round, high) = (own(i, 5) * std::f32::consts::TAU, own(i, 6));
        let far = 38.0 + 14.0 * own(i, 7);
        put([round.sin() * far, high * (4.0 + 3.0 * (round * 5.0).sin()), round.cos() * far], [0.55, 0.3, 0.55], [0.2 + 0.1 * high, 0.26, 0.34]);
    }
    let rgb = (0..SKY * SKY / 2).map(|i| {
        let down = (i / SKY) as f32 / (SKY / 2) as f32;
        let low = (1.0 - (down - 0.5).abs() * 2.0).powi(3);
        turn([0.10 + 0.62 * low, 0.13 + 0.38 * low, 0.28 + 0.22 * low])
    });
    Light { world: name.to_owned(), gaussians: g, sky: Some(SkyMap { width: SKY as u32, rgb: rgb.collect() }) }
}

const PLACES: [&str; 3] = ["Made-up Colonnade", "Made-up Garden", "Made-up Harbour"]; // i18n: not shown (made-up worlds)

fn copies(there: bool) -> anyhow::Result<()> {
    let disk = Disk::in_cache();
    for (n, name) in PLACES.iter().enumerate() {
        let file = format!("{n}-s{n}-00000000-0-light");
        disk.remove(&file);
        if there {
            anyhow::ensure!(disk.write(&file, &place(name, n).file(), &Validators { url: "light".into(), ..Default::default() }), "the run's own cache took no picture");
        }
    }
    Ok(())
}

/// What the service says next, so many milliseconds after the press.
type Then = (u64, fn(&mut Snapshot));

fn starting(s: &mut Snapshot, mode: LaunchMode) {
    s.launcher.last_start = Some(LastStart { at_ms: crate::controller::unix_ms() as i64, mode, profile: 0, failed: None });
    s.launcher.game = Game::Starting(mode);
}

fn failed(s: &mut Snapshot, why: &str) {
    s.launcher.game = Game::NotRunning;
    if let Some(start) = s.launcher.last_start.as_mut() {
        start.failed = Some(why.into());
    }
}

pub(super) fn window(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32, size: Vec2, scenarios: &[Scenario]) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    let sc = scenarios.iter().find(|s| s.name == "b1220-home-idle-no-close-all").context("Home with nothing running")?;
    let handles = crate::gpu::Handles::of_offscreen(gpu);
    let vr: Then = (120, |s| starting(s, LaunchMode::Vr));
    let runs: Then = (3_000, |s| s.launcher.game = Game::Running(LaunchMode::Vr));
    // (The headset has it from here: what is seen in the window is over.)
    let headset: Then = (17_000, |s| s.steamvr.overlay = true);
    let ways: [(&str, bool, &[u64], &[Then]); 7] = [
        ("places", true, &[30, 120, 300, 900, 1_800, 2_400, 3_000, 3_600, 4_200, 5_000, 6_500, 9_500, 10_500, 11_500, 12_500, 14_000, 17_300, 18_000], &[vr, runs, headset]),
        ("none", false, &[300, 1_500, 4_000, 8_000], &[vr, runs]),
        ("calm", true, &[300, 1_500, 4_000, 8_000, 8_600, 9_600], &[vr, runs]),
        ("plain", true, &[300, 1_500, 4_000], &[vr, runs]),
        ("fails", true, &[2_000, 2_700, 3_600], &[vr, (2_500, |s| failed(s, "Made-up reason: VRChat's files are being updated by Steam."))]), // i18n: not shown (a made-up reason)
        ("given-up", true, &[2_000, 2_700, 3_600], &[vr, (2_500, |s| failed(s, ""))]),
        ("waits", true, &[100, 1_500], &[(250, |s| s.launcher.start_held = Some(StartHeld { why: None, starts_at: Some(orbiters_core::visited::now() as i64 + 20) }))]),
    ];
    for (way, there, at, then) in ways {
        copies(there)?;
        let mut snapshot = sc.snapshot.clone();
        snapshot.settings.reduce_motion = way == "calm";
        snapshot.steamvr.overlay = false;
        if way == "plain" {
            snapshot.settings.orbit.rendering = orbiters_core::settings::MenuRendering::Optimized;
        }
        let ctl = Controller::new(Settings { reduce_motion: way == "calm", ..settings.clone() });
        ctl.set_snapshot(snapshot.clone());
        let mut run = Run::new(gpu, std::sync::Arc::new(crate::backend::Local::new(ctl.clone())), scale);
        run.size = size;
        run.app.set_gpu(handles.clone());
        super::launcher::stand_in(&run.ctx, &mut run.app, (*snapshot.launcher).clone());
        run.app.set_page(Page::Home, 0.0);
        run.wait(1.5)?;
        // The press as a button makes it; what the service then does with it is played here.
        launching::pressed(&Action::Play { mode: LaunchMode::Vr, destination: None });
        let since = Instant::now();
        let (mut at, mut then) = (at.iter().peekable(), then.iter().peekable());
        let (mut n, mut first, mut longest) = (0, None, Duration::ZERO);
        while at.peek().is_some() {
            let now = since.elapsed().as_millis() as u64;
            if let Some((_, change)) = then.next_if(|(ms, _)| now >= *ms) {
                change(&mut snapshot);
                ctl.set_snapshot(snapshot.clone());
            }
            let began = Instant::now();
            // (Painted, every one: the pictures are drawn in the frames painted only.)
            let image = run.frame(Vec::new(), true)?.context("a picture")?;
            longest = longest.max(began.elapsed());
            first.get_or_insert(since.elapsed());
            if at.next_if(|ms| now >= **ms).is_some() {
                n += 1;
                let path = out.join(format!("window-{way}-{n:02}-{now}.png"));
                save_png(&path, &image)?;
                println!("{}", path.display());
            }
        }
        println!("{way}: the first frame {} ms after the press, the longest {} ms (with its picture read back)", first.unwrap_or_default().as_millis(), longest.as_millis()); // i18n: not shown (a tool's message)
    }
    Ok(())
}
