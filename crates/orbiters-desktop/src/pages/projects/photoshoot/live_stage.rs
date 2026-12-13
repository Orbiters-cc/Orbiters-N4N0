//! A developer's check of the studio against a real Unity: `--screenshot` with `ORBITERS_PHOTOSHOOT_LIVE` set to
//! `<project folder>|<avatar name>` opens the `projects-thumbshoot-*` scenes on a real session (the open editor on that
//! project, or a hidden one) instead of the made-up pictures, waits until the preview and every card picture are in,
//! and notes the times on stderr. Never set by the app.

use super::style_pane::StyleTab;
use super::{drain_worker, Photoshoot};
use egui::Rect;
use orbiters_projects::discovery::{Kind, Project};
use orbiters_projects::photoshoot::{SwatchKey, WorkerPhase};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(super) const VARIABLE: &str = "ORBITERS_PHOTOSHOOT_LIVE"; // i18n: not shown (a developer's variable)

/// Every card picture the catalog asks for (the colour card draws itself), and how many of them are in.
pub(super) fn cards_in(s: &super::PhotoshootSession) -> (usize, usize) {
    let Some(cat) = s.catalog.as_ref() else { return (0, 0) };
    let mut keys: Vec<SwatchKey> = cat.poses.iter().map(SwatchKey::pose).collect();
    keys.extend(cat.lights.iter().enumerate().map(|(i, l)| SwatchKey::light(l, i)));
    keys.extend(cat.backgrounds.iter().enumerate().filter(|(_, b)| !b.solid_color).map(|(i, b)| SwatchKey::background(b, i)));
    let have = keys.iter().filter(|k| s.swatches.contains_key(k)).count();
    (keys.len(), have)
}

pub(super) fn stage(ctx: &egui::Context, name: &str) -> Option<Photoshoot> {
    let spec = std::env::var(VARIABLE).ok()?;
    let (folder, avatar_name) = spec.split_once('|')?;
    let tab = match name {
        "projects-thumbshoot-ready" | "projects-thumbshoot-refsheet" => StyleTab::Pose,
        "projects-thumbshoot-light" => StyleTab::Light,
        "projects-thumbshoot-signin" => StyleTab::Background,
        "projects-thumbshoot-expression" => StyleTab::Expression,
        "projects-thumbshoot-effects" => StyleTab::Effects,
        "projects-thumbshoot-text" => StyleTab::Text,
        _ => return None,
    };
    let path = PathBuf::from(folder);
    let avatars = orbiters_projects::avatars::in_project(&path, &mut Default::default());
    let avatar = avatars.into_iter().find(|a| a.name == avatar_name)?;
    let project = Project {
        name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        path,
        unity: String::new(),
        kind: Kind::Avatars,
        modified: 0,
        registered: true,
        shared: false,
        missing: false,
        avatars: vec![avatar.clone()],
        worlds: vec![],
    };
    let origin = Rect::from_center_size(ctx.content_rect().center(), egui::vec2(64.0, 64.0));
    let mut ps = Photoshoot::default();
    ps.open(ctx, project, avatar, origin);
    let s = ps.session.as_mut()?;
    s.style.tab = tab;

    let t0 = Instant::now();
    let (mut ready, mut frame, mut catalog, mut all) = (None, None, None, None);
    let (mut unity, mut local) = (0usize, 0usize);
    let mut half: Option<Duration> = None;
    let mut sent_sheet = false;
    while t0.elapsed() < Duration::from_secs(600) {
        super::poll_route(ctx, s);
        let (u, l) = drain_worker(ctx, s, &mut None);
        unity += u;
        local += l;
        if ready.is_none() && matches!(s.phase, WorkerPhase::Ready { .. }) { ready = Some(t0.elapsed()); }
        if frame.is_none() && s.preview.is_some() { frame = Some(t0.elapsed()); }
        if catalog.is_none() && s.catalog.is_some() { catalog = Some(t0.elapsed()); }
        if matches!(s.phase, WorkerPhase::Failed { .. }) { break; }
        if name == "projects-thumbshoot-refsheet" && s.catalog.is_some() && !sent_sheet {
            s.state.ref_sheet_open = true;
            s.send_render(false, true, false);
            sent_sheet = true;
        }
        let (want, have) = cards_in(s);
        if want > 0 && half.is_none() && have * 2 >= want { half = Some(t0.elapsed()); }
        if want > 0 && have == want && all.is_none() { all = Some(t0.elapsed()); }
        // The settled frame after the cards (a ref sheet's own frame comes after its request).
        if all.is_some() && frame.is_some() && (!sent_sheet || t0.elapsed() > all.unwrap() + Duration::from_secs(3)) { break; }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (want, have) = cards_in(s);
    let line = format!(
        "{name}: phase {:?}; ready {:?}, catalog {:?}, first frame {:?}, half the cards {:?}, all {have}/{want} cards {:?}; card pictures from Unity {unity}, from this computer (drawn here or kept on disk) {local}\n", // i18n: not shown (a developer's log line)
        s.phase, ready, catalog, frame, half, all
    );
    eprint!("{line}");
    Some(ps)
}
