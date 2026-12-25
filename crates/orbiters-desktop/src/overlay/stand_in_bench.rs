//! The overlay's side of the resource bench (`--vr-idle-bench`, batch 1230 stream "idle"): an overlay process started by the
//! bench in its own account sandbox talks with the in-process stand-in of SteamVR (`orbiters_openvr::stand_in`) instead of
//! SteamVR, and a thread of its own drives the state asked for, measures and writes what it saw to a file, then ends the
//! process. Never on outside the bench: [`on`] wants both the bench's variable and a sandboxed account.
//!
//! State `hands` (batch 1237) measures nothing: a test outside moves the headset and the hands, presses VRChat's menu button and reads what shows,
//! by two files ([`hands`]), so that a headset turn's steps are gone through with the real overlay before SteamVR is started for them.
//!
//! What it measures, over the seconds asked for after a settling time: each thread's processor time and how often it was switched
//! to (Windows' counts, as `--idle-service`), every call into SteamVR by interface and entry (`orbiters_openvr::calls`), and this
//! process's memory; then, when asked, the time from a press of VRChat's menu button to the first answer of ours SteamVR is given
//! (an overlay shown, placed, faded or given a picture), the way the side tiles answer VRChat's Quick Menu opening.

use orbiters_core::locks::*;
use orbiters_openvr::stand_in::{self, Answer};
use serde::Serialize;
use std::time::{Duration, Instant};

/// The bench's variable: the stand-in runtime instead of SteamVR.
pub const VARIABLE: &str = "ORBITERS_STANDIN_STEAMVR";

/// Whether this overlay talks with the stand-in: the bench's variable, in a sandboxed account only.
pub fn on() -> bool {
    std::env::var_os(VARIABLE).is_some_and(|v| v == "1") && orbiters_home::sandbox().is_some()
}

#[derive(Serialize, Default)]
pub struct Report {
    pub state: String,
    pub seconds: f64,
    pub threads: Vec<ThreadRow>,
    pub calls: Vec<CallRow>,
    pub calls_per_s: f64,
    pub switches_per_s: f64,
    pub cpu_ms_per_s: f64,
    pub private_mb: f32,
    pub commit_mb: f32,
    /// Milliseconds from each menu button's release to the first answer of ours (opening presses only).
    pub reaction_ms: Vec<f64>,
    /// Presses that brought no answer within a second.
    pub unanswered: usize,
    pub actions: Vec<String>,
    /// Reads of each action a second over the measure, by name.
    pub action_reads: Vec<(String, f64)>,
    /// Answers of ours (shows, hides, pictures, fades, placements) a second over the measure: nothing changes, so none.
    pub answers_per_s: f64,
    /// The loop's turns a second over the measure, busy and quiet (`overlay::quiet`), and its wakes while quiet, by the
    /// menu-input thread and by the service; overlays of ours seen at its end.
    pub turns_busy_per_s: f64,
    pub turns_quiet_per_s: f64,
    pub wakes_input_per_s: f64,
    pub wakes_news_per_s: f64,
    pub seen: usize,
    /// This process's GPU time over the measure (its busiest engine, in milliseconds a second), as Windows' counters say.
    pub gpu_ms_per_s: f64,
    /// Milliseconds from the left wrist turned to the eyes to the watch's first answer (state `watch`).
    pub watch_ms: Vec<f64>,
}

#[derive(Serialize)]
pub struct ThreadRow {
    pub name: String,
    pub switches_per_s: f64,
    pub cpu_ms_per_s: f64,
}

#[derive(Serialize)]
pub struct CallRow {
    pub interface: String,
    pub entry: usize,
    pub name: String,
    pub per_s: f64,
}

fn number(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or)
}

/// Starts the driving thread (the overlay's loop runs as always meanwhile).
pub fn start() {
    let state = std::env::var("ORBITERS_STANDIN_STATE").unwrap_or_else(|_| "idle".into());
    let out = std::env::var_os("ORBITERS_STANDIN_REPORT").map(std::path::PathBuf::from);
    let pid = number("ORBITERS_STANDIN_SCENE_PID", 0) as u32;
    stand_in::controls().scene_pid.store(pid, std::sync::atomic::Ordering::Relaxed);
    if state == "hands" {
        if let Some(file) = std::env::var_os("ORBITERS_STANDIN_HANDS").map(std::path::PathBuf::from) {
            let _ = std::thread::Builder::new().name("stand-in-hands".into()).spawn(move || hands(&file));
        }
        return;
    }
    let _ = std::thread::Builder::new().name("stand-in-bench".into()).spawn(move || {
        let report = drive(&state);
        if let Some(out) = out {
            let _ = std::fs::write(&out, serde_json::to_vec_pretty(&report).unwrap_or_default());
        }
        std::process::exit(0);
    });
}

/// `file`, written over by the test as often as it likes: the headset's, the left and the right hand's places (twelve `f32` each, as SteamVR's
/// matrices), then VRChat's left menu button and the right hand's grip (`f32`, down above a half), then the game's frames a second, then how fast each
/// hand goes, left and right (three `f32` each, metres a second: SteamVR foresees them by it). Beside it, `<file>.shown` says every overlay of ours as JSON: its key,
/// whether it shows, the device it is on, its place.
fn hands(file: &std::path::Path) {
    const WORDS: usize = 45;
    let c = stand_in::controls();
    let (shown, half) = (file.with_extension("shown"), file.with_extension("half"));
    c.lasers.store(true, std::sync::atomic::Ordering::Relaxed);
    let (mut down, mut said) = ([false; 2], Instant::now());
    loop {
        if let Some(words) = std::fs::read(file).ok().filter(|b| b.len() == WORDS * 4) {
            let word = |i: usize| f32::from_le_bytes([words[i * 4], words[i * 4 + 1], words[i * 4 + 2], words[i * 4 + 3]]);
            let place = |d: usize| orbiters_openvr::Matrix34 { m: std::array::from_fn(|r| std::array::from_fn(|k| word(d * 12 + r * 4 + k))) };
            *c.poses.locked() = std::array::from_fn(place);
            *c.speeds.locked() = [[0.0; 3], std::array::from_fn(|k| word(39 + k)), std::array::from_fn(|k| word(42 + k))];
            for (n, actions) in [&["/actions/orbit/in/menu_left"][..], &["/grip_right", "/grab_right"]].into_iter().enumerate() {
                let press = word(36 + n) > 0.5;
                if std::mem::replace(&mut down[n], press) != press {
                    actions.iter().for_each(|a| c.press(a, press));
                }
            }
            c.game_hz.store(word(38) as u32, std::sync::atomic::Ordering::Relaxed);
        }
        if said.elapsed() > Duration::from_millis(20) {
            said = Instant::now();
            let all: Vec<_> = c.overlays().into_iter().map(|(key, up, at)| serde_json::json!({ "key": key, "up": up, "on": at.and_then(|a| a.0), "at": at.map(|a| a.1.m) })).collect();
            // (Whole or not at all: the test reads it at any moment.)
            if std::fs::write(&half, serde_json::to_vec(&all).unwrap_or_default()).is_ok() {
                let _ = std::fs::rename(&half, &shown);
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn tap(action: &str, held: Duration) -> Instant {
    let c = stand_in::controls();
    c.press(action, true);
    std::thread::sleep(held);
    c.press(action, false);
    Instant::now()
}

/// The first answer of ours to any overlay after `since`, within `within`.
fn answer_after(since: Instant, within: Duration) -> Option<Duration> {
    let deadline = since + within;
    loop {
        let c = stand_in::controls();
        let first = [Answer::Shown, Answer::Picture, Answer::Alpha, Answer::Placed].into_iter().filter_map(|k| c.first_after(since, k)).map(|(at, _)| at).min();
        if let Some(at) = first {
            return Some(at.saturating_duration_since(since));
        }
        if Instant::now() > deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn drive(state: &str) -> Report {
    let settle = Duration::from_secs(number("ORBITERS_STANDIN_SETTLE", 8));
    let seconds = Duration::from_secs(number("ORBITERS_STANDIN_SECONDS", 20));
    let presses = number("ORBITERS_STANDIN_PRESSES", 0) as usize;
    let c = stand_in::controls();
    std::thread::sleep(Duration::from_secs(2));
    match state {
        // VRChat's Quick Menu opened by its button: the side tiles round it.
        "quick_menu" => {
            tap("/actions/orbit/in/menu_left", Duration::from_millis(80));
        }
        // The headset off the face.
        "unworn" => c.worn.store(false, std::sync::atomic::Ordering::Relaxed),
        // SteamVR's dashboard up.
        "dashboard" => c.dashboard.store(true, std::sync::atomic::Ordering::Relaxed),
        _ => {}
    }
    std::thread::sleep(settle);
    let mut gpu = crate::perf::gpu::Gpu::open();
    let _ = gpu.as_mut().and_then(|g| g.sample());
    let me = crate::threads::this_thread();
    let tsc_per_ms = tsc_per_ms();
    let cycles_before = thread_cycles(crate::threads::threads().keys().copied());
    let (before, calls_before, reads_before, quiet_before, at) = (crate::threads::threads(), orbiters_openvr::calls::entries(), c.action_reads(), super::quiet::counts(), Instant::now());
    std::thread::sleep(seconds);
    let (after, calls_after, reads_after, quiet_after, took) = (crate::threads::threads(), orbiters_openvr::calls::entries(), c.action_reads(), super::quiet::counts(), at.elapsed().as_secs_f64());
    let answers = c.answers_between(at, at + Duration::from_secs_f64(took));
    let gpu_ms_per_s = gpu.as_mut().and_then(|g| g.sample()).map_or(0.0, |g| f64::from(g.of(&[std::process::id()]).0) * 10.0);
    let own = crate::perf::own::now();
    let mut report = Report { state: state.to_string(), seconds: took, private_mb: own.private_working, commit_mb: own.commit, answers_per_s: answers as f64 / took, ..Default::default() };
    let per_s = |n: u64, was: u64| n.saturating_sub(was) as f64 / took;
    (report.turns_busy_per_s, report.turns_quiet_per_s) = (per_s(quiet_after.0[0], quiet_before.0[0]), per_s(quiet_after.0[1], quiet_before.0[1]));
    (report.wakes_input_per_s, report.wakes_news_per_s) = (per_s(quiet_after.1[0], quiet_before.1[0]), per_s(quiet_after.1[1], quiet_before.1[1]));
    report.seen = orbiters_openvr::seen::count();
    report.gpu_ms_per_s = gpu_ms_per_s;
    for (name, n) in reads_after {
        let was = reads_before.iter().find(|(m, _)| *m == name).map_or(0, |r| r.1);
        if n > was {
            report.action_reads.push((name, (n - was) as f64 / took));
        }
    }
    report.action_reads.sort_by(|a, b| b.1.total_cmp(&a.1));
    let cycles_after = thread_cycles(after.keys().copied());
    for (id, now) in after.iter().filter(|(id, _)| **id != me) {
        let was = before.get(id);
        let switches = (now.switches - was.map_or(0, |w| w.switches)) as f64 / took;
        // Windows charges a thread's time by the clock's tick: a thread that wakes for 50 µs is charged nothing, or 15.6 ms. Its
        // cycles are exact: in milliseconds at the time stamp counter's rate.
        let cycles = cycles_after.get(id).copied().unwrap_or(0).saturating_sub(cycles_before.get(id).copied().unwrap_or(0));
        let cpu = cycles as f64 / tsc_per_ms / took;
        report.switches_per_s += switches;
        report.cpu_ms_per_s += cpu;
        report.threads.push(ThreadRow { name: if now.name.is_empty() { format!("(no name) {id}") } else { now.name.clone() }, switches_per_s: switches, cpu_ms_per_s: cpu });
    }
    report.threads.sort_by(|a, b| b.switches_per_s.total_cmp(&a.switches_per_s));
    for (interface, entry, name, n) in calls_after {
        let was = calls_before.iter().find(|(i, e, _, _)| *i == interface && *e == entry).map_or(0, |r| r.3);
        if n > was {
            let per_s = (n - was) as f64 / took;
            report.calls_per_s += per_s;
            report.calls.push(CallRow { interface: interface.to_string(), entry, name: name.to_string(), per_s });
        }
    }
    report.calls.sort_by(|a, b| b.per_s.total_cmp(&a.per_s));
    // Reaction: taps of VRChat's menu button, opening then closing its Quick Menu; the opening ones are timed. Spaced by a
    // varying amount so that the releases fall at every phase of the overlay's turn; an opening tap `ORBITERS_STANDIN_GAP_MS`
    // after the closing one (900 ms: the loop still at its usual pace; past two seconds, it has gone quiet), a closing one
    // 900 ms after the opening one.
    let gap = number("ORBITERS_STANDIN_GAP_MS", 900);
    if state == "idle" {
        for i in 0..presses * 2 {
            std::thread::sleep(Duration::from_millis(if i % 2 == 0 { gap } else { 900 } + (i as u64 * 37) % 91));
            let released = tap("/actions/orbit/in/menu_left", Duration::from_millis(60 + (i as u64 * 13) % 40));
            if i % 2 == 0 {
                match answer_after(released, Duration::from_secs(1)) {
                    Some(took) => report.reaction_ms.push(took.as_secs_f64() * 1000.0),
                    None => report.unanswered += 1,
                }
            }
        }
    }
    // The watch: the left wrist turned to the eyes (and the eyes to it) as one looks at a watch, from hands at the sides, the
    // time to the watch's first answer (its fade starting); back to the side after 700 ms, the next look `gap` later.
    if state == "watch" {
        let rest = c.poses.locked()[1];
        let looking = watch_pose(&c.poses.locked()[0]);
        for i in 0..presses {
            std::thread::sleep(Duration::from_millis(gap + (i as u64 * 37) % 91));
            let turned = Instant::now();
            c.poses.locked()[1] = looking;
            match answer_after(turned, Duration::from_secs(1)) {
                Some(took) => report.watch_ms.push(took.as_secs_f64() * 1000.0),
                None => report.unanswered += 1,
            }
            std::thread::sleep(Duration::from_millis(700));
            c.poses.locked()[1] = rest;
        }
    }
    report.actions = c.action_names();
    report
}

/// A left controller's pose, before the eyes of `head`, that shows the watch in full ([`crate::overlay::floating::space::watch_shown`]).
fn watch_pose(head: &orbiters_openvr::Matrix34) -> orbiters_openvr::Matrix34 {
    use crate::overlay::floating::space::{compose, eyes_in, from_axes, watch_shown, watch_upright};
    let about = |m: &orbiters_openvr::Matrix34, axis: usize, angle: f32| {
        let (s, c) = angle.sin_cos();
        let r = match axis {
            0 => from_axes([1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c], [0.0; 3]),
            1 => from_axes([c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c], [0.0; 3]),
            _ => from_axes([c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0], [0.0; 3]),
        };
        compose(m, &r)
    };
    let base = from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [-0.1, 1.45, -0.3]);
    let steps = 24;
    let turn = |n: i32| n as f32 / steps as f32 * std::f32::consts::TAU;
    let mut best = (0.0, base);
    for i in 0..steps {
        for j in 0..steps {
            for k in 0..steps {
                let grip = about(&about(&about(&base, 1, turn(i)), 0, turn(j)), 2, turn(k));
                let shown = watch_shown(&compose(&grip, &watch_upright(false, eyes_in(&grip, head).1)), head);
                if shown > best.0 {
                    best = (shown, grip);
                }
            }
        }
    }
    best.1
}

/// Each thread's processor cycles so far (`QueryThreadCycleTime`), by its id.
#[cfg(windows)]
pub(crate) fn thread_cycles(ids: impl Iterator<Item = u32>) -> std::collections::BTreeMap<u32, u64> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    use windows::Win32::System::WindowsProgramming::QueryThreadCycleTime;
    ids.filter_map(|id| {
        // SAFETY: a handle opened and closed here, and a valid out-parameter.
        unsafe {
            let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id).ok()?;
            let mut cycles = 0u64;
            let read = QueryThreadCycleTime(thread, &mut cycles);
            let _ = CloseHandle(thread);
            read.ok().map(|()| (id, cycles))
        }
    })
    .collect()
}

#[cfg(not(windows))]
pub(crate) fn thread_cycles(_: impl Iterator<Item = u32>) -> std::collections::BTreeMap<u32, u64> {
    Default::default()
}

/// The time stamp counter's ticks a millisecond (the unit of the cycle counts), measured over a fifth of a second.
pub(crate) fn tsc_per_ms() -> f64 {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: reading the time stamp counter has no precondition on x86_64.
        let (t0, c0) = (Instant::now(), unsafe { std::arch::x86_64::_rdtsc() });
        std::thread::sleep(Duration::from_millis(200));
        // SAFETY: as above.
        let (t1, c1) = (Instant::now(), unsafe { std::arch::x86_64::_rdtsc() });
        (c1 - c0) as f64 / (t1 - t0).as_secs_f64() / 1000.0
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        1.0
    }
}
