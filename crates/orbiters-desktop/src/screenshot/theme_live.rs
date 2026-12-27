//! `--only theme-live`: the theme changed under a running window, through what really changes it (the settings the service holds, which each
//! frame follows). Every page is drawn in the usual look, in Retro, and in the usual look again: the last must be the first, pixel for
//! pixel. Some of a page may change by itself even with less motion (a clock), so each is drawn twice before the change, a while apart, and what
//! differs between those two is counted apart, as nothing can be said of it.
//!
//! Prints the counts and fails if a pixel that stood still came back another. Keeps the pictures of each page before, in Retro and after.

use super::*;
use orbiters_core::appearance::WindowTheme;

pub(super) fn walk(gpu: &mut Offscreen, out: &Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    let sessions = controller::list_sessions(&settings.sessions_dir);
    let mut snapshot = idle_snapshot(settings, &sessions);
    snapshot.settings.appearance.theme = Some(WindowTheme::Normal);
    // N4N0's face floats and a lit dot breathes, more or less far from where they were at each picture: held still, they are compared too.
    snapshot.settings.reduce_motion = true;
    let ctl = Controller::new(snapshot.settings.clone());
    ctl.set_snapshot(snapshot);
    let backend: Ctl = std::sync::Arc::new(Local::new(ctl.clone()));
    let mut run = Run::new(gpu, backend, scale);
    run.stepped = Some(0.0);
    let wear = |theme: WindowTheme| ctl.patch_settings(&serde_json::json!({ "appearance": { "theme": theme } }));
    let picture = |run: &mut Run<'_>, name: Option<String>| -> anyhow::Result<egui::ColorImage> {
        let image = run.frame(Vec::new(), true)?.context("the frame gave no picture")?;
        if let Some(name) = name {
            save_png(&out.join(format!("{name}.png")), &image)?;
        }
        Ok(image)
    };
    run.wait(2.0)?;
    let mut wrong = 0;
    for (page, name) in [
        (Page::Home, "home"),
        (Page::Social, "social"),
        (Page::Projects, "projects"),
        (Page::Sessions, "gallery"),
        (Page::History, "history"),
        (Page::Events, "events"),
        (Page::Automation, "automation"),
        (Page::Settings, "settings"),
    ] {
        let t = run.time();
        run.app.set_page(page, t);
        run.wait(2.5)?;
        let first = picture(&mut run, None)?;
        run.wait(1.0)?;
        let before = picture(&mut run, Some(format!("theme-live-{name}-1-before")))?;
        wear(WindowTheme::Retro);
        run.wait(1.0)?;
        let retro = picture(&mut run, Some(format!("theme-live-{name}-2-retro")))?;
        wear(WindowTheme::Normal);
        run.wait(1.0)?;
        let after = picture(&mut run, Some(format!("theme-live-{name}-3-after")))?;
        let all = before.pixels.len();
        anyhow::ensure!(first.size == before.size && before.size == retro.size && before.size == after.size, "{name}: the pictures are of different sizes");
        let changed = before.pixels.iter().zip(&retro.pixels).filter(|(a, b)| a != b).count();
        // A run in which the theme did not change proves nothing.
        anyhow::ensure!(changed * 2 > all, "{name}: only {changed} of {all} pixels changed in Retro");
        let still: Vec<usize> = (0..all).filter(|i| first.pixels[*i] == before.pixels[*i]).collect();
        let other: Vec<usize> = still.iter().copied().filter(|i| before.pixels[*i] != after.pixels[*i]).collect();
        println!("{name}: {changed} of {all} changed in Retro; {} moved by themselves; {} of the others came back another", all - still.len(), other.len());
        if let (Some(from), Some(to)) = (other.first(), other.last()) {
            let w = before.size[0];
            println!("  from row {} to row {}; the first, at column {}: {:?} became {:?}", from / w, to / w, from % w, before.pixels[*from], after.pixels[*from]);
        }
        wrong += other.len();
    }
    ctl.shutdown();
    anyhow::ensure!(wrong == 0, "{wrong} pixels are not what they were before Retro");
    Ok(())
}
