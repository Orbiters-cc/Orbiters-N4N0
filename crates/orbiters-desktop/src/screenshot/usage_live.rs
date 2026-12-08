//! `usage-live-*` scenes (batch 1208): Settings › N4N0 companion's Footprint card with its Translation and AI assistant
//! switches (on, holding their memory; off, given back), and the Live card's three graphs over five made-up minutes (in VR,
//! on the desktop, before its first second). Made-up figures only.

use super::{Page, Scenario};
use crate::app::App;
use crate::pages::n4n0::LiveView;
use crate::perf::live::{LiveFrames, LivePoint};
use crate::state::{ModelHeld, TranslateModel, TranslateStatus, TranslateState};

/// The scenes' five minutes: N4N0 light beside a VRChat that works hard, a heavier world loaded at about two minutes ago,
/// and in VR the headset's 90 Hz refresh. Smooth made-up waves, the same on every run.
fn points(vr: bool, seconds: u64) -> Vec<LivePoint> {
    let start = 1_765_200_000_000u64;
    (0..seconds)
        .map(|i| {
            let t = i as f32;
            let wave = |period: f32, phase: f32| (t / period * std::f32::consts::TAU + phase).sin();
            let heavy = if i + 130 >= seconds { 1.0 } else { 0.0 };
            // Second-to-second jitter, the same on every run.
            let jitter = |k: u64| {
                // splitmix64's finish: neighbouring seconds get unrelated values (a plain multiply drew a sawtooth).
                let mut x = (i << 8 | k).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                (x ^ (x >> 31)) as f32 / u64::MAX as f32 - 0.5
            };
            let vrchat_cpu = 11.5 + 2.0 * wave(37.0, 0.0) + 3.0 * heavy + 1.4 * jitter(1);
            let ours_cpu = 1.6 + 0.4 * wave(23.0, 0.5) + 0.5 * jitter(2);
            let vrchat_gpu = 54.0 + 6.0 * wave(41.0, 2.0) + 14.0 * heavy + 3.0 * jitter(3);
            let ours_gpu = 3.0 + 0.8 * wave(29.0, 1.0) + 0.8 * jitter(4);
            let n4n0_ms = if vr { 1.1 + 0.25 * wave(19.0, 0.0) + 0.2 * jitter(5) } else { 2.4 + 0.5 * wave(19.0, 0.0) + 0.4 * jitter(5) };
            LivePoint {
                seq: i + 1,
                at_ms: start + i * 1000,
                cpu: [Some(ours_cpu), Some(vrchat_cpu), Some(vrchat_cpu + ours_cpu + 6.0 + wave(31.0, 0.3) + 1.5 * jitter(8))],
                gpu: [Some(ours_gpu), Some(vrchat_gpu), Some((vrchat_gpu + ours_gpu + 2.0).min(100.0))],
                n4n0_ms: Some(n4n0_ms),
                n4n0_max_ms: Some(n4n0_ms * 2.2),
                vrchat: vr.then(|| {
                    let gpu_ms = 7.4 + 0.9 * wave(41.0, 2.0) + 2.6 * heavy + 0.7 * jitter(6);
                    let cpu_ms = 5.2 + 0.7 * wave(37.0, 0.0) + 1.4 * heavy + 0.5 * jitter(7);
                    LiveFrames { frame_ms: gpu_ms.max(cpu_ms), cpu_ms, gpu_ms, fps: 90.0, budget_ms: 1000.0 / 90.0 }
                }),
            }
        })
        .collect()
}

/// A scene's graph, and how much of it there is (`None`: not a Live scene).
fn staged(name: &str) -> Option<(LiveView, bool, u64)> {
    Some(match name {
        "usage-live-vr" | "usage-live-vr-hover" => (LiveView::FrameTime, true, 300),
        "usage-live-desktop" => (LiveView::FrameTime, false, 300),
        "usage-live-processor" | "usage-live-processor-hover" => (LiveView::Processor, true, 300),
        "usage-live-graphics" => (LiveView::GraphicsCard, true, 300),
        "usage-live-young" => (LiveView::Processor, true, 40),
        "usage-live-empty" => (LiveView::FrameTime, true, 0),
        _ => return None,
    })
}

/// The scene's first frame: Settings opened at the Footprint card's switches, or at the Live card with its minutes.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str) {
    let t = orbiters_ui::anim::time(ctx);
    if name.starts_with("usage-live-footprint") {
        app.open_settings("n4n0.footprint-assistant", t);
        return;
    }
    let Some((view, vr, seconds)) = staged(name) else { return };
    app.open_settings("n4n0.live", t);
    let live = app.n4n0_mut().live_mut();
    live.view = view;
    live.series.clear();
    live.series.merge(&points(vr, seconds));
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(base) = scenarios.iter().find(|s| s.name == "n4n0-footprint-c5").map(|s| s.snapshot.clone()) else { return };
    let scene = |name: &'static str, snapshot: crate::state::Snapshot, pointer: Option<egui::Pos2>| Scenario {
        name,
        page: Page::Settings,
        snapshot,
        frames: 100,
        splash: false,
        open_detail: false,
        toasts: vec![],
        pointer,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    };
    // On: the speech worker holding its model, translation running in the overlay with its model in memory.
    let mut base = base;
    base.translate.set(TranslateStatus { state: TranslateState::Translating(2), model: Some(TranslateModel { role: "overlay".into(), before_mb: Some(212.0), held: ModelHeld::InMemory }), ..Default::default() });
    scenarios.push(scene("usage-live-footprint", base.clone(), None));
    // Off: no speech worker, no translation; what a program keeps of ONNX Runtime said.
    let mut off = base.clone();
    off.settings.translate.enabled = false;
    off.settings.n4n0.assistant = false;
    off.n4n0.voice.running = false;
    off.n4n0.resources.retain(|r| r.role != "voice worker");
    off.translate.set(TranslateStatus::default());
    scenarios.push(scene("usage-live-footprint-off", off, None));
    for name in ["usage-live-vr", "usage-live-desktop", "usage-live-processor", "usage-live-graphics", "usage-live-young", "usage-live-empty"] {
        scenarios.push(scene(name, base.clone(), None));
    }
    // The values under the pointer, a little over two minutes ago (the heavier world just loaded).
    scenarios.push(scene("usage-live-vr-hover", base.clone(), Some(egui::pos2(950.0, 470.0))));
    scenarios.push(scene("usage-live-processor-hover", base, Some(egui::pos2(1150.0, 450.0))));
}
