//! The overlay's sheets as SteamVR overlays, in the VR sandbox's SteamVR with its emulated headset (batch 1211, live test of the GPU sheet),
//! `#[ignore]`d: [`OrbitVr`] turned as the overlay's loop turns it ([`crate::overlay`]'s `session`, from its `Cx` down, with its pacing: one
//! turn a refresh just after SteamVR's vsync while something moves), the standalone menu opened in front of the headset, its sheets opened
//! and scrolled, the headset's eyes captured by the sandbox's probe. The presenter has no device for its first seconds
//! (`ORBITERS_LIVE_DEVICE_LATE_S`), as when the headset's GPU is not ready yet: raw pixels first, then the GPU.
//!
//! Nothing of the person's is reached: `ORBITERS_SETUP_SANDBOX=<folder>` must be set. No SteamVR actions are loaded (no manifest written, saved
//! bindings untouched), and the overlays have a key of their own. `ORBITERS_LIVE_OUT` is the folder written to; `ORBITERS_VR_SANDBOX_PY` the
//! sandbox's `sandbox.py` and `ORBITERS_VR_SANDBOX_OWNER` the turn's owner, for its eye captures and overlay reads.

use super::*;
use super::super::panels::Sheet;
use std::io::Write as _;
use std::path::PathBuf;

const LIVE_KEY: &str = "cc.orbiters.livetest";

struct Out {
    dir: PathBuf,
    events: std::fs::File,
    t0: Instant,
    sandbox: Option<(String, String)>,
    captures: Vec<std::process::Child>,
}

impl Out {
    fn t(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    fn ev(&mut self, kind: &str, mut fields: serde_json::Value) {
        if let Some(o) = fields.as_object_mut() {
            o.insert("k".into(), kind.into());
            o.insert("t".into(), serde_json::json!((self.t() * 1000.0).round() / 1000.0));
        }
        let line = fields.to_string();
        eprintln!("{line}"); // i18n: not shown (a developer's harness)
        let _ = writeln!(self.events, "{line}");
        let _ = self.events.flush();
    }

    /// The sandbox asked, on its own process while the loop goes on: `capture` (both eyes, as `name`-left/right.png) or `overlays`.
    fn sandbox_call(&mut self, name: &str, call: serde_json::Value) {
        let Some((py, owner)) = self.sandbox.clone() else { return };
        let file = std::fs::File::create(self.dir.join(format!("{name}.json"))).unwrap();
        let child = std::process::Command::new("python").arg(py).arg("call").arg(call.to_string()).arg("--owner").arg(owner).stdout(file).spawn();
        match child {
            Ok(child) => self.captures.push(child),
            Err(e) => eprintln!("sandbox call {name}: {e}"), // i18n: not shown (a developer's harness)
        }
        let t = self.t();
        self.ev("sandbox_call", serde_json::json!({"name": name, "at": t}));
    }

    fn capture(&mut self, name: &str) {
        let prefix = self.dir.join("eyes").join(name);
        self.sandbox_call(&format!("eyes-{name}"), serde_json::json!({"action": "capture", "output_prefix": prefix.to_string_lossy()}));
    }

    fn overlays(&mut self, name: &str) {
        let keys: Vec<String> = [Zone::Takeover, Zone::SheetBack].iter().map(|z| format!("{LIVE_KEY}.orbit.{z:?}")).collect();
        self.sandbox_call(&format!("overlays-{name}"), serde_json::json!({"action": "overlays", "overlay_keys": keys}));
    }
}

struct Rig<'a, 'o> {
    steamvr: &'a vr::Client,
    overlay: &'a vr::Overlay<'o>,
    orbit: OrbitVr,
    presenter: Presenter,
    actions: Actions,
    snap: Arc<Snapshot>,
    backend: Ctl,
    hz: f32,
    pacer: super::super::pacing::ScrollPacer,
    timer: super::super::pacing::HighResTimer,
    /// Each sheet frame handed to SteamVR: run time (s), paint-to-present (ms), SteamVR's time since vsync just after (s), on the GPU.
    presents: Vec<(f64, f64, Option<f32>, bool)>,
    /// Each turn's end measured against the vsync: what the loop waited for.
    aligned: bool,
}

impl Rig<'_, '_> {
    /// A turn of the overlay loop's panel part, then its wait: just after the next vsync while something moves ([`super::super::pacing::until_after_vsync`]),
    /// or (`aligned` off) the paced interval alone, as before the vsync lock.
    fn turn(&mut self, out: &Out) {
        let turn = Instant::now();
        let mut pads = None;
        let since = self.steamvr.time_since_vsync();
        let read = Instant::now();
        let cx = Cx {
            overlay: self.overlay,
            steamvr: self.steamvr,
            presenter: &mut self.presenter,
            snap: &self.snap,
            backend: &self.backend,
            actions: &mut self.actions,
            input_read: false,
            pads: &mut pads,
            dashboard: false,
            in_game: true,
            frame: 1.0 / self.hz,
            game_frame: None,
            world_status: Default::default(),
            prediction: since.map_or(0.0, |s| (1.0 / self.hz - s).clamp(0.0, 0.05)),
            vsync: since.filter(|s| s.is_finite() && (0.0..0.1).contains(s)).and_then(|s| read.checked_sub(std::time::Duration::from_secs_f32(s))),
        };
        let said = self.orbit.update(cx);
        if let Some(paint) = said.sheet_presented {
            let gpu = self.orbit.gpu_sheet_used;
            self.presents.push((out.t(), paint.as_secs_f64() * 1000.0, self.steamvr.time_since_vsync(), gpu));
        }
        let pace = self.pacer.step(self.orbit.animating(), false, Instant::now());
        // The overlay loop's turn with something of ours up ([`super::super::super::TURN`]).
        let base = super::super::super::TURN;
        let target = if pace.high_res { base.min(pace.interval) } else { base };
        let since = (pace.high_res && self.aligned).then(|| self.steamvr.time_since_vsync()).flatten();
        let end = match since {
            Some(since) => Instant::now() + super::super::pacing::until_after_vsync(self.hz, since, super::super::pacing::AFTER_VSYNC),
            None => turn + target,
        };
        let left = end.saturating_duration_since(Instant::now());
        self.timer.sleep(left, pace.high_res);
    }

    fn turns_for(&mut self, out: &mut Out, d: Duration) {
        let until = Instant::now() + d;
        while Instant::now() < until {
            self.turn(out);
        }
    }

    /// The wheel turned at a person's pace (`gap` between notches) while the loop turns: what a stick's scroll does to the list.
    fn scroll(&mut self, out: &mut Out, notches: &[f32], gap: Duration) {
        for n in notches {
            self.orbit.panels.wheel(*n);
            self.turns_for(out, gap);
        }
        self.turns_for(out, Duration::from_millis(800));
    }

    fn shown(&self) -> serde_json::Value {
        let take = self.orbit.panels.takeover.as_ref();
        serde_json::json!({
            "sheet": format!("{:?}", self.orbit.panels.facts.sheet), "takeover": take.is_some(), "painted": take.is_some_and(|p| p.painted),
            "settled": take.is_some_and(|p| p.appear.settled()), "gpu": self.orbit.gpu_sheet_used, "device": self.presenter.gpu.is_some(),
            "standalone": self.orbit.standalone_open(), "scroll": self.orbit.panels.facts.gallery_scroll,
        })
    }

    /// Frame times between `from` and `to`, and where each present fell against the headset's vsync: how many presents each refresh got
    /// (one each is the aim; none then two is the beat the vsync lock is for).
    fn frame_times(&self, from: f64, to: f64) -> serde_json::Value {
        let shown: Vec<_> = self.presents.iter().filter(|p| p.0 >= from && p.0 <= to).collect();
        let mut gaps: Vec<f64> = shown.windows(2).map(|p| (p[1].0 - p[0].0) * 1000.0).collect();
        let mut paints: Vec<f64> = shown.iter().map(|p| p.1).collect();
        let mut phase: Vec<f64> = shown.iter().filter_map(|p| p.2).map(|s| s as f64 * 1000.0).collect();
        gaps.sort_by(f64::total_cmp);
        paints.sort_by(f64::total_cmp);
        phase.sort_by(f64::total_cmp);
        let period = 1.0 / self.hz as f64;
        // Which refresh each present landed in: its time less SteamVR's time since that refresh's vsync, counted in periods from the first.
        let slots: Vec<i64> = shown.iter().filter_map(|p| p.2.map(|s| p.0 - s as f64)).map(|v| (v / period).round() as i64).collect();
        let (mut twice, mut skipped) = (0, 0);
        for w in slots.windows(2) {
            match w[1] - w[0] {
                0 => twice += 1,
                d if d >= 2 => skipped += (d - 1) as usize,
                _ => {}
            }
        }
        let q = |v: &[f64], p: f64| if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f64 * p).round() as usize] };
        serde_json::json!({
            "frames": shown.len(), "fps": shown.len() as f64 / (to - from).max(0.001), "gpu_frames": shown.iter().filter(|p| p.3).count(),
            "interval_ms": {"p50": q(&gaps, 0.5), "p95": q(&gaps, 0.95), "max": q(&gaps, 1.0), "min": q(&gaps, 0.0)},
            "paint_ms": {"p50": q(&paints, 0.5), "p95": q(&paints, 0.95), "max": q(&paints, 1.0)},
            "after_vsync_ms": {"p5": q(&phase, 0.05), "p50": q(&phase, 0.5), "p95": q(&phase, 0.95)},
            "refreshes": {"span": slots.last().zip(slots.first()).map(|(l, f)| l - f + 1), "two_in_one": twice, "none": skipped},
        })
    }
}

#[test]
#[ignore = "drives the VR sandbox's SteamVR: see the module's comment"]
fn live_vr_sheets_in_the_sandbox() {
    assert!(orbiters_home::sandbox().is_some(), "ORBITERS_SETUP_SANDBOX must be set: nothing of the person's is touched");
    let dir = PathBuf::from(std::env::var("ORBITERS_LIVE_OUT").expect("ORBITERS_LIVE_OUT"));
    std::fs::create_dir_all(dir.join("eyes")).unwrap();
    let sandbox = std::env::var("ORBITERS_VR_SANDBOX_PY").ok().zip(std::env::var("ORBITERS_VR_SANDBOX_OWNER").ok());
    let mut out = Out { events: std::fs::File::create(dir.join("events.jsonl")).unwrap(), dir, t0: Instant::now(), sandbox, captures: Vec::new() };
    let scratch = orbiters_home::sandbox().unwrap().join("live-vr-scratch");
    std::fs::create_dir_all(&scratch).unwrap();

    let steamvr = vr::Client::connect_overlay_without_launch().expect("SteamVR (the sandbox's) answers");
    let overlay = steamvr.overlay().expect("SteamVR's overlays");
    let hz = steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY).filter(|hz| *hz > 1.0).unwrap_or(90.0);
    let late: f32 = std::env::var("ORBITERS_LIVE_DEVICE_LATE_S").ok().and_then(|s| s.parse().ok()).unwrap_or(6.0);
    let presenter = Presenter { gpu: None, adapter: steamvr.dxgi_adapter_index(), retry: Some(Instant::now() + Duration::from_secs_f32(late)), refusals: 0 };
    let backend: Ctl = Arc::new(crate::screenshot::Still);
    let mut orbit = OrbitVr::new(&overlay, LIVE_KEY, backend.clone()).expect("the panels' overlays");
    let settings = orbiters_core::settings::Settings { sessions_dir: scratch.join("sessions"), picture_folders: Vec::new(), ..Default::default() };
    let mut snap = crate::screenshot::idle_snapshot(&settings, &[]);
    snap.steamvr.running = true;
    snap.steamvr.overlay = true;
    snap.vrchat.running = true;
    snap.vrchat.world.in_world = true;
    super::super::scroll_bench::live_fixtures(&mut orbit.panels, &mut snap, &scratch).expect("the bench's made-up friends, pictures and videos");
    let mut rig = Rig {
        steamvr: &steamvr,
        overlay: &overlay,
        orbit,
        presenter,
        actions: Actions::unavailable_for_tests(),
        snap: Arc::new(snap),
        backend,
        hz,
        pacer: super::super::pacing::ScrollPacer::new(hz),
        timer: super::super::pacing::HighResTimer::new(),
        presents: Vec::new(),
        aligned: true,
    };
    out.ev("rig", serde_json::json!({"hz": hz, "device_late_s": late, "adapter": steamvr.dxgi_adapter_index(), "software_switch": super::super::gpu_sheet::switched_off()}));

    // The menu, before the headset's device is ready: All tools comes with it. Then the video history, scrolled, still without a device.
    rig.orbit.ask_standalone(super::super::standalone::Ask::Open);
    rig.turns_for(&mut out, Duration::from_millis(2500));
    out.ev("shown", serde_json::json!({"step": "menu, no device", "state": rig.shown()}));
    out.capture("menu-no-device");
    rig.orbit.panels.open_sheet(Sheet::VideoHistory, "Video history", &rig.snap.clone());
    rig.turns_for(&mut out, Duration::from_millis(1500));
    let from = out.t();
    rig.scroll(&mut out, &[-1.0; 6], Duration::from_millis(150));
    out.ev("frame_times", serde_json::json!({"sheet": "VideoHistory", "how": "no device", "times": rig.frame_times(from, out.t())}));
    out.ev("shown", serde_json::json!({"step": "history, no device", "state": rig.shown()}));
    out.capture("history-no-device");
    // The device comes: the same sheet, scrolled on, on the GPU.
    while out.t() < late as f64 + 0.5 {
        rig.turn(&out);
    }
    let from = out.t();
    rig.scroll(&mut out, &[-1.0; 6], Duration::from_millis(150));
    out.ev("frame_times", serde_json::json!({"sheet": "VideoHistory", "how": "device came", "times": rig.frame_times(from, out.t())}));
    out.ev("shown", serde_json::json!({"step": "history, device came", "state": rig.shown()}));
    out.capture("history-device-came");
    rig.turns_for(&mut out, Duration::from_millis(1500));

    for (sheet, title) in [(Sheet::Social, "Social"), (Sheet::All, "All tools"), (Sheet::Pictures, "Media"), (Sheet::Settings, "Settings"), (Sheet::VideoHistory, "Video history")] {
        let name = format!("{sheet:?}");
        out.ev("open", serde_json::json!({"sheet": name}));
        rig.orbit.panels.open_sheet(sheet, title, &rig.snap.clone());
        rig.turns_for(&mut out, Duration::from_millis(2000));
        out.ev("shown", serde_json::json!({"step": format!("{name} open"), "state": rig.shown()}));
        out.capture(&format!("{name}-top"));
        out.overlays(&format!("{name}-open"));
        rig.turns_for(&mut out, Duration::from_millis(800));
        let from = out.t();
        rig.scroll(&mut out, &[-1.0; 10], Duration::from_millis(250));
        out.ev("frame_times", serde_json::json!({"sheet": name, "how": "slow", "times": rig.frame_times(from, out.t())}));
        out.capture(&format!("{name}-middle"));
        rig.turns_for(&mut out, Duration::from_millis(800));
        let from = out.t();
        rig.scroll(&mut out, &[-1.0; 30], Duration::from_millis(15));
        out.ev("frame_times", serde_json::json!({"sheet": name, "how": "fast", "times": rig.frame_times(from, out.t())}));
        out.ev("shown", serde_json::json!({"step": format!("{name} scrolled"), "state": rig.shown()}));
        out.capture(&format!("{name}-bottom"));
        rig.turns_for(&mut out, Duration::from_millis(800));
        rig.scroll(&mut out, &[1.0; 50], Duration::from_millis(15));
    }

    // The vsync lock: the same continuous scroll with each moving turn ending just after the vsync, then with the paced interval alone.
    let seconds: u64 = std::env::var("ORBITERS_LIVE_VSYNC_S").ok().and_then(|s| s.parse().ok()).unwrap_or(15);
    for aligned in [true, false, true] {
        rig.aligned = aligned;
        let from = out.t();
        let until = Instant::now() + Duration::from_secs(seconds);
        let mut down = true;
        let mut n = 0;
        while Instant::now() < until {
            rig.orbit.panels.wheel(if down { -1.0 } else { 1.0 });
            n += 1;
            if n % 30 == 0 {
                down = !down;
            }
            rig.turns_for(&mut out, Duration::from_millis(30));
        }
        out.ev("frame_times", serde_json::json!({"sheet": "VideoHistory", "how": if aligned { "vsync-locked" } else { "interval only" }, "times": rig.frame_times(from, out.t())}));
    }
    rig.aligned = true;
    let from = out.t();
    rig.turns_for(&mut out, Duration::from_secs(5));
    out.ev("frame_times", serde_json::json!({"sheet": "VideoHistory", "how": "at rest", "times": rig.frame_times(from, out.t())}));

    // Closed: the sheet, then the menu; nothing of ours is left in the headset.
    rig.orbit.panels.close_sheet();
    rig.turns_for(&mut out, Duration::from_millis(1500));
    out.ev("shown", serde_json::json!({"step": "sheet closed", "state": rig.shown()}));
    rig.orbit.standalone.close();
    rig.turns_for(&mut out, Duration::from_secs(2));
    let visible: Vec<String> = rig.orbit.panels.all().filter(|p| p.shown).map(|p| format!("{:?}", p.zone)).collect();
    out.ev("shown", serde_json::json!({"step": "menu closed", "state": rig.shown(), "panels_shown": visible}));
    out.capture("closed");
    out.overlays("closed");
    rig.turns_for(&mut out, Duration::from_secs(3));
    rig.orbit.destroy(&overlay);
    for mut child in std::mem::take(&mut out.captures) {
        let _ = child.wait();
    }
    out.ev("end", serde_json::json!({"presents": rig.presents.len(), "gpu_presents": rig.presents.iter().filter(|p| p.3).count()}));
}
