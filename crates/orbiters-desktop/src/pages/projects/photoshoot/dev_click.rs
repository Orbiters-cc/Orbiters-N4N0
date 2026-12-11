//! A developer's measure of the studio in a real window: `ORBITERS_STUDIO_CLICK=<project folder>|<avatar name>[|<seconds>]`
//! opens the studio for that avatar once the Projects page has shown it that long, through the same `open` a click on its
//! picture calls, so the log's "first picture" line times click to picture. Until then the page readies the studio as it
//! does for an avatar it shows and the pointer rests on, unless `ORBITERS_STUDIO_COLD` is set. Never set by the app.

use super::super::state::State;
use egui::Rect;
use orbiters_projects::avatars::Avatar;
use orbiters_projects::discovery::{Kind, Project};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const VARIABLE: &str = "ORBITERS_STUDIO_CLICK"; // i18n: not shown (a developer's variable)
const COLD: &str = "ORBITERS_STUDIO_COLD"; // i18n: not shown (a developer's variable)
/// Where the lines go too, with their time (the window's log keeps warnings only).
const NOTES: &str = "ORBITERS_STUDIO_CLICK_LOG"; // i18n: not shown (a developer's variable)

/// A line for the developer's file, when `ORBITERS_STUDIO_CLICK_LOG` names one.
pub(super) fn note(line: &str) {
    if let Some(file) = std::env::var_os(NOTES) {
        use std::io::Write as _;
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
            let _ = writeln!(f, "{at} {line}");
        }
    }
}

static DONE: AtomicBool = AtomicBool::new(false);

fn target() -> Option<&'static (Project, Avatar, Duration, Instant)> {
    static TARGET: OnceLock<Option<(Project, Avatar, Duration, Instant)>> = OnceLock::new();
    TARGET
        .get_or_init(|| {
            let spec = std::env::var(VARIABLE).ok()?;
            let mut parts = spec.split('|');
            let path = PathBuf::from(parts.next()?);
            let name = parts.next()?.to_string();
            let after = parts.next().and_then(|s| s.trim().parse::<f32>().ok()).unwrap_or(0.0);
            let avatar = orbiters_projects::avatars::in_project(&path, &mut Default::default()).into_iter().find(|a| a.name == name)?;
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
            Some((project, avatar, Duration::from_secs_f32(after.max(0.0)), Instant::now()))
        })
        .as_ref()
}

/// Whether the developer's click has opened the studio.
pub(super) fn clicked() -> bool {
    DONE.load(Ordering::Relaxed) && target().is_some()
}

/// Opens the studio again for the same avatar, as a second click does (`dev_script`'s `reopen`).
pub(super) fn reopen(ctx: &egui::Context, state: &mut State) -> bool {
    let Some((project, avatar, _, _)) = target() else { return false };
    if state.photoshoot.is_open() {
        return false;
    }
    note(&format!("studio: click on {} (again)", avatar.name)); // i18n: not shown (a developer's line)
    let origin = Rect::from_center_size(ctx.content_rect().center(), egui::vec2(64.0, 64.0));
    state.photoshoot.open(ctx, project.clone(), avatar.clone(), origin);
    true
}

/// Each frame of the Projects page, before the studio draws.
pub(super) fn tick(ctx: &egui::Context, state: &mut State) {
    if DONE.load(Ordering::Relaxed) {
        return;
    }
    let Some((project, avatar, after, since)) = target() else {
        if std::env::var_os(VARIABLE).is_some() {
            note("studio: the avatar of ORBITERS_STUDIO_CLICK was not found"); // i18n: not shown (a developer's line)
        }
        DONE.store(true, Ordering::Relaxed);
        return;
    };
    if std::env::var_os(COLD).is_none() {
        let target = super::route::target(project, avatar);
        crate::studio_player::shown(&target);
        crate::studio_player::hovered(&target);
    }
    if since.elapsed() < *after {
        ctx.request_repaint_after(Duration::from_millis(100));
        return;
    }
    DONE.store(true, Ordering::Relaxed);
    note(&format!("studio: click on {} ({})", avatar.name, if std::env::var_os(COLD).is_some() { "cold" } else { "readied" })); // i18n: not shown (a developer's line)
    let origin = Rect::from_center_size(ctx.content_rect().center(), egui::vec2(64.0, 64.0));
    state.photoshoot.open(ctx, project.clone(), avatar.clone(), origin);
}
