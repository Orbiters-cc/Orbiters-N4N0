//! `--only first-picture` (batch 1231): a capture's first 3D picture, opened while its run still sharpens it, and the final one taking its
//! place, on the real controller and the real worker beside the program. It takes a disposable library in `--sessions` whose first session
//! (one of a world) has no result yet (a copy; anything a run left there is removed first), and fails on any broken promise: no first
//! picture before the final one, a view that did not open it, a change that moved the camera or showed nothing, a first picture left once the
//! final one is there.
//!
//! Shots, in the language asked for: the capture's card sharpening, its session page, the 3D view sharpening, looked around, a strip of the
//! frames around the change, the final one, the card after; the desktop menu's Pictures sheet with its 3D (in its frame and whole) before and
//! after. Printed: seconds from the run's start to the first picture and to it shown, to the final one; the window's frames around the change.

use super::capture_actions::{library, open_window};
use super::*;
use crate::controller::Shared;
use orbiters_core::reconstruction;

fn job(ctl: &Shared) -> Option<crate::state::ReconstructionJob> {
    ctl.view().reconstruction.clone()
}

fn first_and_camera(run: &mut Run<'_>) -> (bool, Option<[f32; 7]>) {
    run.app.sessions_mut().viewer_mut().map_or((false, None), |v| v.first_and_camera())
}

/// Leaves `dir` as a capture never reconstructed: what an earlier walk left goes.
fn fresh(dir: &Path) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name.starts_with("reconstruction") {
            if path.is_dir() { std::fs::remove_dir_all(&path)? } else { std::fs::remove_file(&path)? }
        }
    }
    Ok(())
}

pub(super) fn walk(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    let sessions = controller::list_sessions(&settings.sessions_dir);
    let first = sessions.iter().find(|s| s.manifest.world.is_some()).context("a session of a world to reconstruct")?;
    let (main, world) = (first.dir.clone(), first.manifest.world.as_ref().and_then(|w| w.name.clone()).unwrap_or_default());
    fresh(&main)?;
    let lang = orbiters_i18n::language().tag();
    let shot = |name: &str| format!("first-picture-{lang}-{name}");
    let (ctl, backend, handles) = library(settings, gpu);
    let mut run = Run::new(gpu, backend, scale);
    run.app.set_gpu(handles.clone());
    let t = run.time();
    run.app.set_page(Page::Sessions, t);
    run.until("the session list", 30.0, |run| run.app.sessions_mut().loaded())?;
    run.app.sessions_mut().gallery_mut().stage_query(&world);
    run.wait(1.0)?;

    // The capture ends: its run starts.
    let began = Instant::now();
    ctl.reconstruct(main.clone())?;
    run.pace = Duration::from_millis(30);
    run.until("its first picture", 300.0, |_| job(&ctl).is_some_and(|j| j.first))?;
    let first_at = began.elapsed().as_secs_f32();
    anyhow::ensure!(reconstruction::read_first(&main).is_some() && reconstruction::read_report(&main).is_none(), "a first picture, and no final one yet");
    run.wait(0.3)?;
    run.shoot(out, &shot("01-card-sharpening"))?;

    // Its page, and its 3D: the first picture, said to sharpen.
    let ctx = run.ctx.clone();
    run.app.sessions_mut().open_session(&ctx, main.clone(), Rect::from_min_size(pos2(264.0, 160.0), vec2(300.0, 265.0)));
    run.wait(1.4)?;
    run.shoot(out, &shot("02-session-sharpening"))?;
    run.app.sessions_mut().open_viewer(&ctx, &handles, false);
    run.until("the first picture in 3D", 60.0, |run| run.app.sessions_mut().viewer_loaded())?;
    let shown_at = began.elapsed().as_secs_f32();
    anyhow::ensure!(first_and_camera(&mut run).0, "the 3D view shows the first picture");
    run.wait(0.4)?;
    run.shoot(out, &shot("03-view-sharpening"))?;
    // Looked around: dragged to one side.
    let middle = pos2(640.0, 450.0);
    run.frame(vec![Event::PointerMoved(middle)], false)?;
    run.frame(vec![Event::PointerButton { pos: middle, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }], false)?;
    for i in 1..=12 {
        run.frame(vec![Event::PointerMoved(middle + vec2(-14.0 * i as f32, 3.0 * i as f32))], false)?;
    }
    let to = middle + vec2(-168.0, 36.0);
    run.frame(vec![Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }], false)?;
    run.wait(0.4)?;
    run.shoot(out, &shot("04-view-looked-around"))?;
    let looked = first_and_camera(&mut run).1;

    // The desktop menu's Pictures sheet, its 3D the first picture.
    let title = main.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let percent = |ctl: &Shared| format!("{:.0}", job(ctl).map_or(0.0, |j| crate::pages::sessions::overall_progress(&j)) * 100.0);
    let words = orbiters_i18n::tr!("In 3D, sharpening {percent}%", percent = percent(&ctl));
    super::orbit::first_picture_sheet(out, &shot("07-menu-sheet-sharpening"), &main, &title, &words, true)?;

    // The change: frames shot one after another from near the end, the window's time for each kept.
    run.until("the run near its end", 600.0, |_| job(&ctl).is_none_or(|j| j.progress >= 0.97))?;
    let (mut strip, mut times, mut swapped_at) = (Vec::new(), Vec::new(), None::<usize>);
    let limit = Instant::now() + Duration::from_secs(300);
    loop {
        anyhow::ensure!(Instant::now() < limit, "the final picture never took the first one's place");
        let at = Instant::now();
        let image = run.frame(Vec::new(), true)?;
        times.push(at.elapsed().as_secs_f32() * 1e3 - run.pace.as_secs_f32() * 1e3);
        let (first, camera) = first_and_camera(&mut run);
        if let Some(image) = image {
            strip.push(image);
            if strip.len() > 8 && swapped_at.is_none() {
                strip.remove(0);
                times.remove(0);
            }
        }
        if !first && swapped_at.is_none() {
            swapped_at = Some(strip.len() - 1);
            anyhow::ensure!(camera == looked, "the camera stays where it was: {looked:?} then {camera:?}");
            println!("final picture in place {:.2} s after the run started", began.elapsed().as_secs_f32());
        }
        if swapped_at.is_some_and(|s| strip.len() >= s + 9) {
            break;
        }
    }
    let swapped = swapped_at.unwrap_or_default();
    for (i, image) in strip.iter().enumerate() {
        save_png(&out.join(format!("{}-{i:02}{}.png", shot("05-change"), if i == swapped { "-changed" } else { "" })), image)?;
    }
    println!("window frames around the change (ms, the first after it marked): {}", times.iter().enumerate().map(|(i, t)| if i == swapped { format!("[{t:.1}]") } else { format!("{t:.1}") }).collect::<Vec<_>>().join(" "));
    run.until("the run over", 120.0, |_| job(&ctl).is_none() && ctl.running_reconstruction().is_none())?;
    let done_at = began.elapsed().as_secs_f32();
    anyhow::ensure!(reconstruction::read_report(&main).is_some(), "finished");
    anyhow::ensure!(!reconstruction::first_dir(&main).exists() && reconstruction::read_first(&main).is_none(), "no first picture left beside the final one");
    run.wait(0.6)?;
    run.shoot(out, &shot("06-view-final"))?;
    run.app.sessions_mut().close_viewer();
    run.app.set_page(Page::Sessions, run.time());
    run.wait(1.2)?;
    run.shoot(out, &shot("08-card-final"))?;
    let words = orbiters_i18n::tr!("{when} · 3D picture", when = orbiters_i18n::tr("just now"));
    super::orbit::first_picture_sheet(out, &shot("09-menu-sheet-final"), &main, &title, &words, false)?;
    open_window(&mut run, &main)?;
    run.shoot(out, &shot("10-window-final"))?;
    println!("first picture {first_at:.2} s after the run started, shown in 3D at {shown_at:.2} s, run over at {done_at:.2} s");
    Ok(())
}
