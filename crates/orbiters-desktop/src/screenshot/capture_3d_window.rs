//! `--only capture-3d-window` (batch 1233, row 17): the window that opens on a 3D capture, which is its 3D view, on the real view. A
//! disposable library in `--sessions`; the capture is its first reconstructed one, or the one whose folder ends in `ORBITERS_SHOT_CAPTURE`.
//!
//! Shots: a strip of the frames of the opening (`-open-NN`, every fifth, from the press on the card until the splats have the picture's
//! place), the window at rest, moved through, how the far and the poorly seen show, over the whole window and back, Edit in 3D and back, Select
//! splats and back, a strip of the closing, and the window at the narrowest size the app takes. Printed: when the splats were there, and the
//! largest change between two frames of the opening once the window is at rest (a jump would show there).

use super::capture_actions::{close_window, drag, library, on};
use super::*;
use crate::controller::shares::{Entry, Local as OnThisComputer};

fn apart(a: &egui::ColorImage, b: &egui::ColorImage) -> f32 {
    let sum: u64 = a.pixels.iter().zip(&b.pixels).map(|(x, y)| (0..3).map(|c| u64::from(x[c].abs_diff(y[c]))).sum::<u64>()).sum();
    sum as f32 / (a.pixels.len() * 3).max(1) as f32
}

/// Painted frames for `seconds`: the splats are drawn in the frames painted only, as the app paints every one.
fn painted(run: &mut Run<'_>, seconds: f64) -> anyhow::Result<()> {
    let end = run.time() + seconds;
    while run.time() < end {
        run.frame(Vec::new(), true)?;
    }
    Ok(())
}

fn shows(run: &mut Run<'_>) -> bool {
    run.app.sessions_mut().gallery_mut().window().and_then(|d| d.view_mut()).is_some_and(|v| v.shows_inside())
}

/// The walks of 3D captures draw on the integrated GPU, as every one; on the graphics card, as most windows do, with `ORBITERS_SHOT_GPU=card`.
pub(super) fn offscreen() -> anyhow::Result<Offscreen> {
    if std::env::var("ORBITERS_SHOT_GPU").is_ok_and(|g| g == "card") { Offscreen::for_one_picture() } else { Offscreen::new() }
}

pub(super) fn walk(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    let wanted = std::env::var("ORBITERS_SHOT_CAPTURE").unwrap_or_default();
    let dir = controller::list_sessions(&settings.sessions_dir)
        .into_iter()
        .find(|s| s.reconstruction.is_some() && s.dir.to_string_lossy().ends_with(&wanted))
        .context("a reconstructed capture")?
        .dir;
    let lang = orbiters_i18n::language().tag();
    let shot = |name: &str| format!("capture-3d-window-{lang}-{name}");
    let (_ctl, backend, handles) = library(settings, gpu);
    let mut run = Run::new(gpu, backend, scale);
    run.app.set_gpu(handles);
    let t = run.time();
    run.app.set_page(Page::Sessions, t);
    run.until("the session list", 30.0, |run| run.app.sessions_mut().loaded())?;
    let mine = |e: &Entry| matches!(&e.local, Some(OnThisComputer::Session(d)) if *d == dir);
    run.until("the capture's card", 60.0, |run| {
        let g = run.app.sessions_mut().gallery_mut();
        !g.busy() && g.shown().iter().any(mine)
    })?;
    run.wait(1.5)?;
    let n = run.app.sessions_mut().gallery_mut().shown().iter().position(mine).context("its card")?;

    // The opening, frame by frame.
    let ctx = run.ctx.clone();
    let began = run.time();
    run.app.sessions_mut().gallery_mut().open_card(&ctx, n);
    let (mut last, mut there, mut largest) = (None::<egui::ColorImage>, None::<f64>, (0.0f32, 0.0f64));
    for i in 0.. {
        let image = run.frame(Vec::new(), true)?.context("a picture")?;
        let at = run.time() - began;
        if i % 5 == 0 {
            save_png(&out.join(format!("{}.png", shot(&format!("open-{i:03}-{:04.0}ms", at * 1e3)))), &image)?;
        }
        if there.is_none() && shows(&mut run) {
            there = Some(at);
        }
        if let (Some(last), true) = (&last, at > 1.2) {
            let d = apart(last, &image);
            if d > largest.0 {
                largest = (d, at);
            }
        }
        last = Some(image);
        if there.is_some_and(|t| at > t + 2.0) && at > 2.0 {
            break;
        }
        anyhow::ensure!(at < 60.0, "the splats never took the picture's place");
    }
    println!("splats there {:.2} s after the press; the largest change between two frames after 1.2 s: {:.2} of 255, at {:.2} s", there.unwrap_or_default(), largest.0, largest.1);
    for label in ["Edit", "Close", "Save this view", "Recorded view", "Over the whole window"] {
        anyhow::ensure!(on(&run, label) == Some(true), "{label} in the window");
    }
    run.shoot(out, &shot("rest"))?;

    let middle = pos2(run.size.x * 0.5, run.size.y * 0.4);
    drag(&mut run, middle, middle + vec2(-150.0, 30.0))?;
    painted(&mut run, 0.8)?;
    run.shoot(out, &shot("moved"))?;
    if on(&run, "What is far away or poorly seen") == Some(true) {
        run.click("What is far away or poorly seen", 10.0)?;
        painted(&mut run, 0.6)?;
        run.shoot(out, &shot("far"))?;
        run.click("What is far away or poorly seen", 10.0)?;
    }
    run.click("Over the whole window", 10.0)?;
    for i in 0..4 {
        painted(&mut run, 0.08)?;
        run.shoot(out, &shot(&format!("whole-going-{i}")))?;
    }
    painted(&mut run, 1.0)?;
    run.shoot(out, &shot("whole"))?;
    super::capture_actions::key(&mut run, egui::Key::Escape)?;
    painted(&mut run, 1.2)?;
    run.shoot(out, &shot("whole-back"))?;
    anyhow::ensure!(on(&run, "Edit") == Some(true), "the window is back");

    run.click("Edit", 10.0)?;
    run.until("Edit in 3D", 120.0, |run| on(run, "Save picture").is_some())?;
    painted(&mut run, 1.0)?;
    run.shoot(out, &shot("edit"))?;
    run.click("Close the editor", 10.0)?;
    painted(&mut run, 1.2)?;
    run.shoot(out, &shot("edit-left"))?;
    anyhow::ensure!(on(&run, "Edit") == Some(true), "Edit in 3D closed: the window is back");
    if on(&run, "Select splats") == Some(true) {
        run.click("Select splats", 10.0)?;
        run.until("the splats ready to select", 120.0, |run| on(run, "Pick").is_some())?;
        painted(&mut run, 1.0)?;
        run.shoot(out, &shot("select"))?;
        run.click("Done", 10.0)?;
        painted(&mut run, 1.2)?;
        anyhow::ensure!(on(&run, "Edit") == Some(true), "Select splats done: the window is back");
    }

    // The narrowest window the app takes.
    run.size = vec2(1040.0, 700.0);
    painted(&mut run, 1.2)?;
    run.shoot(out, &shot("narrow"))?;
    run.size = vec2(1280.0, 820.0);
    painted(&mut run, 1.2)?;
    run.click("Close", 10.0)?;
    for i in 0..6 {
        run.shoot(out, &shot(&format!("closing-{i}")))?;
        painted(&mut run, 0.05)?;
    }
    painted(&mut run, 1.0)?;
    anyhow::ensure!(!run.app.sessions_mut().gallery_mut().window_view(), "closed: its splats are given back");

    // Opened again and let go of unseen, as an idle page gives its 3D view back: it opens it again when it shows.
    super::capture_actions::open_window(&mut run, &dir)?;
    run.until("its 3D view again", 60.0, |run| run.app.sessions_mut().viewer_loaded() || run.app.sessions_mut().gallery_mut().window_view())?;
    close_window(&mut run)?;
    Ok(())
}
