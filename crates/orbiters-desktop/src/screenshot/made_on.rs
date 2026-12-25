//! `--only made-on` (batch 1236): where a 3D view is made, on a made-up library of three captures and made-up computers, nothing of this one: the
//! choice on its line, on its way to another computer and there, come back with why, made here with the others one press away, a details page
//! saying where a view was made, the Capture card (and the helping computer's, "For …"), a card's menu, and the two switches of Settings, My
//! devices. In the window at its usual size and at its smallest. `made-on-<state>-<size>-<lang>.png`.

use super::capture_actions::{close_window, open_window};
use super::*;
use crate::made_on::made_up;
use orbiters_core::reconstruction;
use orbiters_device_reconstruct::{Reason, State};

/// A capture's folder with what the pages read of one: its manifest and a picture.
fn capture(root: &Path, name: &str, taken: &str, world: &str, tint: [u8; 3]) -> anyhow::Result<PathBuf> {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir)?;
    let mut manifest = orbiters_contracts::manifest::SessionManifest { format: orbiters_contracts::manifest::MANIFEST_FORMAT.into(), id: name.into(), created_utc: taken.into(), ..Default::default() };
    manifest.world = Some(orbiters_contracts::manifest::WorldInfo { id: Some(format!("wrld_{}", uuid::Uuid::new_v4())), name: Some(world.into()), ..Default::default() });
    manifest.capture.width = 1920;
    manifest.capture.height = 1080;
    manifest.stats = orbiters_contracts::manifest::SessionStats { frames: 240, strip_ok: 240, keyframes: 40, depth_frames: 40, duration_s: 8.0, ..Default::default() };
    std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&manifest)?)?;
    let (w, h) = (640u32, 360u32);
    let pixels: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| {
        let k = 0.35 + 0.65 * (1.0 - y as f32 / h as f32) + if (x / 80 + y / 60) % 2 == 0 { 0.04 } else { 0.0 };
        [tint[0], tint[1], tint[2]].map(|c| (c as f32 * k).min(255.0) as u8).into_iter().chain([255])
    })).collect();
    std::fs::write(dir.join("thumbnail.qoi"), orbiters_core::contracts::qoi::encode(&pixels, w, h, 4))?;
    Ok(dir)
}

pub(super) fn walk(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    let root = std::env::temp_dir().join(format!("orbiters-made-on-{}", std::process::id()));
    let shot = walk_in(gpu, out, settings, scale, &root);
    let _ = std::fs::remove_dir_all(&root);
    shot
}

fn walk_in(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32, root: &Path) -> anyhow::Result<()> {
    let main = capture(root, "Palm Point 2026-12-20 20-15-00", "2026-12-20T20:15:00Z", "Palm Point", [90, 170, 190])?;
    let made = capture(root, "Sky Harbor 2026-12-19 21-02-00", "2026-12-19T21:02:00Z", "Sky Harbor", [200, 140, 110])?;
    capture(root, "Moss Library 2026-12-18 19-40-00", "2026-12-18T19:40:00Z", "Moss Library", [110, 160, 100])?;
    let report = reconstruction::Report { gaussians: 612_000, iterations: 3000, seconds: 38.0, psnr_held_out: Some(29.1), computer: Some("Studio PC".into()), made_on: Some(made_up::STUDIO.into()), ..Default::default() };
    std::fs::create_dir_all(reconstruction::dir(&made))?;
    std::fs::write(reconstruction::dir(&made).join(reconstruction::REPORT_FILE), serde_json::to_vec(&report)?)?;

    let mut settings = settings.clone();
    settings.sessions_dir = root.to_path_buf();
    settings.devices.sync = true;
    let (ctl, backend, _) = super::capture_actions::library(&settings, gpu);
    let mut run = Run::new(gpu, backend, scale);
    let lang = orbiters_i18n::language().tag();
    let base = {
        let mut s = (*ctl.view()).clone();
        s.reconstruction = None;
        s.reconstruct_queue.set(Vec::new());
        s.account.state = crate::state::AccountState::SignedIn { username: "SampleMember".into() };
        made_up::with_helpers(&mut s);
        made_up::measured(&mut s, &main, 300, 38);
        s.devices.this_name = "Bedroom Mac".into();
        s
    };
    let away = |state, progress| {
        let mut s = base.clone();
        made_up::job(&mut s, &main, false, state, progress);
        s
    };
    let mut home = away(State::Local(Some(Reason::Offline)), 0);
    // Lost, it is not offered again until it answers.
    for c in home.devices.reconstruction.as_mut().unwrap().computers.iter_mut().filter(|c| c.device == made_up::STUDIO) {
        c.refusal = Some(Reason::Offline);
    }
    home.reconstruct_queue.set(vec![main.clone()]);
    // Chosen elsewhere from VR: made here once they leave it.
    let mut home_later = home.clone();
    home_later.steamvr.running = true;
    home_later.reconstruct_when.set(vec![(main.clone(), crate::state::MakeWhen::AfterVr)]);
    home.vrchat.running = false;
    let mut alone = base.clone();
    alone.devices.reconstruction.as_mut().unwrap().computers.clear();
    let mut here = base.clone();
    made_up::measured(&mut here, &main, 40, 38);
    here.vrchat.running = false;
    let mut lent = base.clone();
    let private = PathBuf::from("in-0000");
    made_up::job(&mut lent, &private, true, State::Running, 420);
    let mut job = crate::state::ReconstructionJob::new(private, false);
    (job.stage, job.progress) = (reconstruction::Stage::Training, 0.4);
    lent.reconstruction = Some(job);

    let t = run.time();
    run.app.set_page(Page::Sessions, t);
    run.until("the captures", 30.0, |run| run.app.sessions_mut().loaded())?;
    for (size, name) in [(vec2(1280.0, 820.0), "usual"), (vec2(1040.0, 700.0), "smallest")] {
        run.size = size;
        let file = |state: &str| format!("made-on-{state}-{name}-{lang}");
        ctl.set_snapshot(base.clone());
        run.wait(0.6)?;
        // A capture's window in each state.
        open_window(&mut run, &main)?;
        for (state, snap) in [
            ("choice", base.clone()),
            ("choice-here", here.clone()),
            ("alone", alone.clone()),
            ("going", away(State::Sending, 0)),
            ("there", away(State::Running, 420)),
            ("waiting", away(State::Waiting(Reason::Offline), 420)),
            ("home", home.clone()),
            ("home-later", home_later.clone()),
            ("failed", away(State::Failed(Reason::NoSpace), 0)),
            ("failed-here", away(State::Failed(Reason::NoSpaceHere), 0)),
        ] {
            ctl.set_snapshot(snap);
            run.wait(0.9)?;
            run.shoot(out, &file(&format!("window-{state}")))?;
        }
        close_window(&mut run)?;
        ctl.set_snapshot(base.clone());
        open_window(&mut run, &made)?;
        run.shoot(out, &file("window-made"))?;
        close_window(&mut run)?;
        // The cards and the Capture card; the helping computer's; a card's menu.
        for (state, snap) in [("there", away(State::Running, 420)), ("home", home.clone()), ("lent", lent.clone())] {
            ctl.set_snapshot(snap);
            run.wait(0.9)?;
            run.shoot(out, &file(&format!("page-{state}")))?;
        }
        ctl.set_snapshot(base.clone());
        run.wait(0.5)?;
        let ctx = run.ctx.clone();
        let n = run.app.sessions_mut().gallery_mut().shown().iter().position(|e| e.local.as_ref().is_some_and(|l| l.path() == main)).context("its card")?;
        run.app.sessions_mut().gallery_mut().stage_menu(&ctx, n);
        run.wait(0.6)?;
        run.shoot(out, &file("menu"))?;
        super::capture_actions::key(&mut run, egui::Key::Escape)?;
        run.wait(0.4)?;
        // A session's details.
        for (state, dir, snap) in [("choice", &main, base.clone()), ("there", &main, away(State::Running, 420)), ("home", &main, home.clone()), ("home-later", &main, home_later.clone()), ("made", &made, base.clone())] {
            ctl.set_snapshot(snap);
            run.app.sessions_mut().open_session(&ctx, dir.clone(), Rect::from_min_size(pos2(264.0, 160.0), vec2(300.0, 265.0)));
            run.wait(1.4)?;
            run.shoot(out, &file(&format!("details-{state}")))?;
            close_window(&mut run)?;
        }
    }
    Ok(())
}

/// `devices-3d`: the two switches of Settings, My devices, and a computer that needs an update first.
pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let mut snapshot = scenarios[0].snapshot.clone();
    snapshot.account.state = crate::state::AccountState::SignedIn { username: "SampleMember".into() };
    made_up::with_helpers(&mut snapshot);
    snapshot.devices.this_id = "this".into();
    snapshot.devices.this_name = "Bedroom Mac".into();
    snapshot.devices.reconstruction.as_mut().unwrap().computers[0].refusal = Some(Reason::Update);
    scenarios.push(Scenario { name: "devices-3d", page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 420.0, world: None, home: None, library: None });
}
