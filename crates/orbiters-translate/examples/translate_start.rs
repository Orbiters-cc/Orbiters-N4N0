//! Where the time goes between pressing On and the first translation, and whether Off gives the memory back (batch 1203):
//! `cargo run --example translate_start -- [--parallel] [--cycles n] [--off-within-mb m]`. Measures, in this process, each
//! stage as live translation runs them: the text reader read into memory, a first and a second look at a headset's eye
//! (Quest Pro size, 3168 x 3456, a sign of five lines, drawn before On), the built-in translator's model read into memory, its
//! first line and a batch of the sign's lines; then everything dropped, as Off drops it. With `--parallel` the model loads on
//! a thread of its own while the reader loads and looks, as the app does since batch 1203. With `--cycles n` it turns
//! translation On and Off `n` times. With `--off-within-mb`, it fails when the memory after an Off is more than `m` MB over
//! the memory before the first On, ONNX Runtime's one-time cost aside: its library and what it sets up once stay loaded once
//! used (measured below as the first Off's remainder); every later Off must come back within `m` MB of the first (the check:
//! `--cycles 3 --off-within-mb 8`), and the first Off within that one-time cost plus `m`.
//! Reads the models where the app keeps them (read only); needs `ORBITERS_ONNXRUNTIME` pointing at the app's `onnxruntime.dll`.

use orbiters_translate::geometry::{self, EyeView, Mirror};
use orbiters_translate::picture::{draw_text, plain_room, render_eye, Sign, Text};
use std::time::Instant;

#[cfg(windows)]
fn private_mb() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        faults: u32,
        peak_ws: usize,
        ws: usize,
        a: usize,
        b: usize,
        c: usize,
        d: usize,
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: the current process's pseudo handle and a structure of the size said.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    c.private as f64 / 1048576.0
}

/// The memory macOS counts for this process (Activity Monitor's "Memory").
#[cfg(target_os = "macos")]
fn private_mb() -> f64 {
    extern "C" {
        fn proc_pid_rusage(pid: i32, flavour: i32, into: *mut u64) -> i32;
    }
    // `rusage_info_v4` of <sys/resource.h>: a UUID, then 64-bit counts; the tenth is the footprint.
    let mut said = [0u64; 64];
    // SAFETY: this process's own counts, into more room than the structure takes.
    unsafe { proc_pid_rusage(std::process::id() as i32, 4, said.as_mut_ptr()) };
    said[9] as f64 / 1048576.0
}

#[cfg(not(any(windows, target_os = "macos")))]
fn private_mb() -> f64 {
    0.0
}

fn stage(what: &str, began: Instant) -> f64 {
    let ms = began.elapsed().as_secs_f64() * 1000.0;
    println!("{what:34} {ms:7.0} ms   private {:7.1} MB", private_mb());
    ms
}

/// Quest Pro's left eye as SteamVR gives it.
const QUEST_PRO: [f32; 4] = [-1.376, 0.839, -1.376, 0.900];

/// A headset's left eye seeing a sign of five lines 2.2 m ahead, drawn once before any On.
struct Scene {
    left: orbiters_translate::picture::Picture,
    view: EyeView,
    area: [u32; 4],
}

fn scene() -> Scene {
    let lines = ["Welcome to the club", "Bienvenue au club", "Willkommen im Klub", "出口はこちらです", "Добро пожаловать"];
    let texts: Vec<Text> = lines.iter().enumerate().map(|(i, t)| Text { text: t.to_string(), at: [40.0, 30.0 + i as f32 * 110.0], size: 72.0, colour: [20, 20, 20] }).collect();
    let picture = draw_text(900, 600, [235, 228, 210], &texts);
    let pose = geometry::compose(&geometry::rotation([0.0, 1.0, 0.0], 10f32.to_radians(), [-0.1, 1.55, -2.2]), &geometry::rotation([0.0, 0.0, 1.0], 0.0, [0.0; 3]));
    let size = [3168u32, 3456u32];
    let eye = [[1.0, 0.0, 0.0, -0.032], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]];
    let view = EyeView { eye, mirror: Mirror::whole_eye(QUEST_PRO), size: [size[0] as f32, size[1] as f32] };
    let left = render_eye(&view, size, &plain_room, &[Sign { picture, pose, width: 1.2 }]);
    let area = [size[0] * 15 / 100, size[1] * 15 / 100, size[0] * 70 / 100, size[1] * 70 / 100];
    Scene { left, view, area }
}

/// One On, a first translation, a batch, then Off.
fn cycle(scene: &Scene, parallel: bool) -> anyhow::Result<()> {
    let pressed = Instant::now();
    orbiters_translate::ocr::start_runtime()?;
    stage("runtime", pressed);
    let model = parallel.then(|| {
        std::thread::spawn(|| {
            let t = Instant::now();
            let m = orbiters_translate::builtin::Builtin::load(4);
            (m, t.elapsed().as_secs_f64() * 1000.0)
        })
    });
    let t = Instant::now();
    let mut engine = orbiters_translate::pipeline::Engine::load(2)?;
    stage("text reader loaded", t);
    let look = |engine: &mut orbiters_translate::pipeline::Engine| {
        let pair = orbiters_translate::place::Pair { pictures: [scene.left.view(), scene.left.view()], from: [[0, 0]; 2], views: [scene.view, scene.view] };
        engine.read(&orbiters_translate::pipeline::Look { pair, area: scene.area, shown: &[], zoom: None }).map(|r| r.0.complete)
    };
    let t = Instant::now();
    let found = look(&mut engine)?;
    let first_look = stage(&format!("first look ({} lines)", found.len()), t);
    let first_found = pressed.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    look(&mut engine)?;
    stage("second look", t);
    let (mut translator, model_ms) = match model {
        Some(thread) => {
            let (m, ms) = thread.join().map_err(|_| anyhow::anyhow!("the model's thread panicked"))?;
            println!("{:34} {ms:7.0} ms   (on its own thread)", "translator model loaded");
            (m?, ms)
        }
        None => {
            let t = Instant::now();
            let m = orbiters_translate::builtin::Builtin::load(4)?;
            (m, stage("translator model loaded", t))
        }
    };
    let t = Instant::now();
    let text = found.first().map_or("Welcome to the club".to_string(), |l| l.text.clone());
    translator.line(&text, "en", "fr")?;
    stage("first line translated", t);
    let first_translation = pressed.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let items: Vec<(&str, &str)> = found.iter().map(|l| (l.text.as_str(), "en")).collect();
    translator.lines(&items, "fr", &mut |_, _| {})?;
    stage(&format!("the look's {} lines translated", items.len()), t);
    println!("first line found {first_found:.0} ms after On, first translation {first_translation:.0} ms (first look {first_look:.0} ms, model {model_ms:.0} ms)");
    let t = Instant::now();
    drop(translator);
    stage("Off: translator dropped", t);
    let t = Instant::now();
    drop(engine);
    stage("Off: text reader dropped", t);
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let parallel = args.iter().any(|a| a == "--parallel");
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<f64>().ok());
    let cycles = value("--cycles").unwrap_or(1.0).max(1.0) as usize;
    let off_within = value("--off-within-mb");
    let scene = scene();
    let before_on = private_mb();
    println!("before On: private {before_on:.1} MB ({})", if parallel { "the model loads beside the reader" } else { "one after the other" });
    let mut first_off = None;
    for n in 1..=cycles {
        println!("--- On #{n}");
        cycle(&scene, parallel)?;
        let after_off = private_mb();
        let first = *first_off.get_or_insert(after_off);
        println!("after Off #{n}: {:.1} MB over before On, {:.1} MB over the first Off", after_off - before_on, after_off - first);
        if let Some(most) = off_within {
            anyhow::ensure!(after_off - first <= most, "Off #{n} left {:.1} MB more than the first Off (> {most} MB)", after_off - first);
        }
    }
    Ok(())
}
