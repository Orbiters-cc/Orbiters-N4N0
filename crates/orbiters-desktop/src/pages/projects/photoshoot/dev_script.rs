//! A developer's walk through a whole studio session in a real window, after `ORBITERS_STUDIO_CLICK` opened it:
//! `ORBITERS_STUDIO_SCRIPT=<step>;<step>;…`, each step done when the one before has finished, with a line for each in
//! `ORBITERS_STUDIO_CLICK_LOG` and window pictures in `ORBITERS_STUDIO_SHOTS`. It does what the studio's own buttons do
//! (the same session fields and worker commands), so the window is never sent input. Never set by the app.
//!
//! Steps: `ready` (the first picture is in), `tab:<pose|light|background|expression|effects|text>`, `pose:<n>`,
//! `light:<n>`, `background:<n>`, `refsheet:<on|off>`, `capture:<thumbnail|refsheet>` (saved to the project, waits for
//! it), `keep` (the arrangement kept, waits for it), `close` (waits for the studio to be gone), `reopen`, `sleep:<s>`,
//! `shot:<name>` (a picture of the window), `state` (a line with the studio's pose, light and background).

use super::super::state::State;
use super::PhotoshootSession;
use orbiters_projects::photoshoot::{KeepArrangementPayload, WorkerCommand, WorkerPhase};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const VARIABLE: &str = "ORBITERS_STUDIO_SCRIPT"; // i18n: not shown (a developer's variable)
const SHOTS: &str = "ORBITERS_STUDIO_SHOTS"; // i18n: not shown (a developer's variable)
const STEP_LIMIT: Duration = Duration::from_secs(180);
/// Whether the window picture asked for was saved, once it has come.
static SHOT_DONE: Mutex<Option<bool>> = Mutex::new(None);

struct Walk {
    steps: Vec<String>,
    next: usize,
    started: Option<Instant>,
    sent: bool,
    shot: Option<String>,
}

fn walk() -> &'static Mutex<Option<Walk>> {
    static WALK: Mutex<Option<Walk>> = Mutex::new(None);
    static READ: std::sync::Once = std::sync::Once::new();
    READ.call_once(|| {
        if let Ok(spec) = std::env::var(VARIABLE) {
            let steps = spec.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            *WALK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Walk { steps, next: 0, started: None, sent: false, shot: None });
        }
    });
    &WALK
}

fn note(line: &str) {
    super::dev_click::note(line);
}

/// Each frame of the Projects page, after the studio drew.
pub(super) fn tick(ctx: &egui::Context, state: &mut State) {
    let mut guard = walk().lock().unwrap_or_else(|e| e.into_inner());
    let Some(w) = guard.as_mut() else { return };
    // A picture of the window asked for comes back through its callback.
    if let Some(name) = w.shot.clone() {
        if let Some(saved) = SHOT_DONE.lock().unwrap_or_else(|e| e.into_inner()).take() {
            note(&format!("script: shot {name} {}", if saved { "saved" } else { "NOT saved" }));
            w.shot = None;
            w.next += 1;
            w.started = None;
            w.sent = false;
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        return;
    }
    if !super::dev_click::clicked() {
        return;
    }
    let Some(step) = w.steps.get(w.next).cloned() else { return };
    let since = *w.started.get_or_insert_with(Instant::now);
    ctx.request_repaint_after(Duration::from_millis(50));
    if since.elapsed() > STEP_LIMIT {
        note(&format!("script: step {step} gave up after {} s", STEP_LIMIT.as_secs()));
        w.steps.clear();
        return;
    }
    let (verb, arg) = step.split_once(':').unwrap_or((step.as_str(), ""));
    let first = !w.sent;
    w.sent = true;
    let done = match (verb, state.photoshoot.session.as_mut()) {
        ("sleep", _) => since.elapsed().as_secs_f32() >= arg.parse::<f32>().unwrap_or(1.0),
        ("shot", _) => {
            let folder = std::env::var_os(SHOTS).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
            let path = folder.join(format!("{arg}.png"));
            let wake = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
                let _ = std::fs::create_dir_all(&folder);
                let saved = image::RgbaImage::from_raw(image.size[0] as u32, image.size[1] as u32, image.as_raw().to_vec())
                    .is_some_and(|img| img.save(&path).is_ok());
                *SHOT_DONE.lock().unwrap_or_else(|e| e.into_inner()) = Some(saved);
                wake.request_repaint();
            })));
            w.shot = Some(arg.to_string());
            return;
        }
        ("reopen", _) => {
            if super::dev_click::reopen(ctx, state) {
                note("script: reopened");
                true
            } else {
                false
            }
        }
        ("close", None) => {
            note(&format!("script: closed in {} ms", since.elapsed().as_millis()));
            true
        }
        (_, None) => false,
        (verb, Some(s)) => step_in(s, verb, arg, first, since),
    };
    if done {
        w.next += 1;
        w.started = None;
        w.sent = false;
        if w.next == w.steps.len() {
            note("script: done");
        }
    }
}

fn step_in(s: &mut PhotoshootSession, verb: &str, arg: &str, first: bool, since: Instant) -> bool {
    use super::style_pane::StyleTab;
    let ready = matches!(s.phase, WorkerPhase::Ready { .. });
    match verb {
        "ready" => {
            if ready && s.preview.is_some() && !s.in_flight_render {
                note(&format!("script: ready {} ms after the step, {} card pictures", since.elapsed().as_millis(), s.swatches.len()));
                return true;
            }
            if let WorkerPhase::Failed { message } | WorkerPhase::Crashed { message, .. } | WorkerPhase::TimedOut { message, .. } = &s.phase {
                // Once, not each frame while the step waits.
                static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    note(&format!("script: the studio failed: {message}"));
                }
            }
            false
        }
        "tab" => {
            s.style.tab = match arg {
                "light" => StyleTab::Light,
                "background" => StyleTab::Background,
                "expression" => StyleTab::Expression,
                "effects" => StyleTab::Effects,
                "text" => StyleTab::Text,
                _ => StyleTab::Pose,
            };
            note(&format!("script: tab {arg}"));
            true
        }
        "pose" | "light" | "background" => {
            if first {
                let n = arg.parse::<usize>().unwrap_or(0);
                match verb {
                    "pose" => s.state.body_pose_index = n,
                    "light" => s.state.light_preset_index = n,
                    _ => s.state.background_index = n,
                }
                s.send_render(false, false, false);
                return false;
            }
            if !s.in_flight_render {
                note(&format!("script: {verb} {arg} rendered in {} ms", since.elapsed().as_millis()));
                return true;
            }
            false
        }
        "refsheet" => {
            if first {
                s.state.ref_sheet_open = arg == "on";
                s.send_render(false, true, false);
                return false;
            }
            if !s.in_flight_render {
                note(&format!("script: ref sheet {arg} in {} ms", since.elapsed().as_millis()));
                return true;
            }
            false
        }
        "capture" => {
            if first {
                if !ready {
                    return false;
                }
                let seq = s.next_seq();
                s.capturing = true;
                s.capture_for_vrchat = false;
                let kind = if arg == "refsheet" { "refSheet" } else { "thumbnail" };
                let state = s.state.clone();
                if let Some(worker) = &s.worker {
                    let _ = worker.send(WorkerCommand::Capture(orbiters_projects::photoshoot::CapturePayload {
                        seq,
                        kind: kind.into(),
                        save_to_project: true,
                        keep_arrangement: true,
                        state,
                    }));
                }
                return false;
            }
            if !s.capturing {
                let said = s.banner.as_ref().map(|(_, m)| m.clone()).unwrap_or_default();
                note(&format!("script: capture {arg} in {} ms; said: {said}", since.elapsed().as_millis()));
                return true;
            }
            false
        }
        "keep" => {
            if first {
                let seq = s.next_seq();
                let state = s.state.clone();
                if let Some(worker) = &s.worker {
                    let _ = worker.send(WorkerCommand::KeepArrangement(KeepArrangementPayload { seq, state }));
                }
                return false;
            }
            if since.elapsed() > Duration::from_secs(2) {
                note("script: arrangement kept");
                return true;
            }
            false
        }
        "state" => {
            note(&format!(
                "script: state pose {} light {} background {} ref sheet {}",
                s.state.body_pose_index, s.state.light_preset_index, s.state.background_index, s.state.ref_sheet_open
            ));
            true
        }
        "close" => {
            if first {
                if let Some(worker) = s.worker.as_ref() {
                    worker.request_close();
                }
                s.morph.close();
            }
            false
        }
        _ => {
            note(&format!("script: unknown step {verb}"));
            true
        }
    }
}
