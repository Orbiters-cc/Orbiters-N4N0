//! `orbiters-desktop --vr-idle-bench [--modes lite,normal,best_look] [--states idle,quick_menu,unworn,dashboard,watch] [--seconds 20]
//! [--settle 8] [--presses 0] [--gap 900] [--out <file.json>]` (batch 1230, stream "idle"): what the SteamVR overlay costs in a headset with
//! nothing of ours shown, or one thing, without a headset, SteamVR or VRChat. For each mode and state it runs a private service
//! here (no watchers, no network) that says SteamVR and VRChat run with VRChat in its world, and starts the real overlay process
//! against it in an account sandbox, talking with the stand-in of SteamVR (`orbiters_openvr::stand_in`). The overlay measures
//! itself (`overlay::stand_in_bench`): each thread's processor time and wake-ups, every call into SteamVR by entry, its memory,
//! and with `--presses n` the time from n taps of VRChat's menu button to the first answer of ours (state `watch`: from n looks at
//! the watch, the left wrist turned to the eyes, to its first answer). Its table is printed here.
//!
//! What it does not have: SteamVR's own cost of each call (a call here is answered in this process: the counts are the measure,
//! the processor time is ours alone), the GPU's work of a real compositor, VRChat's frames (its frame timings are absent, so
//! nothing paced by them runs) and eye pictures. Those are read in a live session with `ORBITERS_STEAMVR_CALLS=1`.

use crate::controller::Controller;
use crate::ipc::Endpoint;
use crate::service::Service;
use orbiters_core::settings::{MenuRendering, Settings};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let list = |flag: &str, or: &str| value(flag).unwrap_or_else(|| or.into()).split(',').map(str::to_string).collect::<Vec<_>>();
    let modes = list("--modes", "lite,normal,best_look");
    let states = list("--states", "idle,quick_menu,unworn");
    let seconds: u64 = value("--seconds").and_then(|v| v.parse().ok()).unwrap_or(20);
    let settle: u64 = value("--settle").and_then(|v| v.parse().ok()).unwrap_or(8);
    let presses: u64 = value("--presses").and_then(|v| v.parse().ok()).unwrap_or(0);
    // Milliseconds from a closing tap to the next opening one (`--gap`): 900 by default, past two seconds the loop has gone quiet.
    let gap: u64 = value("--gap").and_then(|v| v.parse().ok()).unwrap_or(900);
    let out = value("--out");
    std::env::set_var("ORBITERS_NO_NETWORK_LISTENING", "1");
    crate::children::require_idle_host()?;
    let exe = std::env::current_exe()?;
    let root = orbiters_core::paths::local_data_root().join("vr-idle-bench");
    let mut all = Vec::new();
    for mode in &modes {
        let rendering: MenuRendering = serde_json::from_value(serde_json::Value::String(mode.clone()))?;
        for state in &states {
            let mut settings = Settings::default();
            settings.usage.enabled = false;
            settings.orbit.rendering = rendering;
            let ctl = Controller::new(settings);
            let scene = std::process::id();
            ctl.update(|s| {
                s.steamvr.running = true;
                s.vrchat.running = true;
                s.vrchat.pid = Some(scene);
                s.vrchat.world.in_world = true;
            });
            let listener = TcpListener::bind(("127.0.0.1", 0))?;
            let endpoint = Endpoint { port: listener.local_addr()?.port(), token: uuid::Uuid::new_v4().simple().to_string() };
            let service = Service::around(ctl.clone(), endpoint.clone(), exe.clone());
            service.accept(listener)?;
            let run = root.join(format!("{mode}-{state}"));
            std::fs::create_dir_all(&run)?;
            let report = run.join("report.json");
            let _ = std::fs::remove_file(&report);
            let mut child = Command::new(&exe)
                .arg("--overlay")
                .args(endpoint.args())
                .arg("--sandbox")
                .arg(&run)
                .env(crate::overlay::stand_in_bench::VARIABLE, "1")
                .env("ORBITERS_STANDIN_STATE", state)
                .env("ORBITERS_STANDIN_SCENE_PID", scene.to_string())
                .env("ORBITERS_STANDIN_SETTLE", settle.to_string())
                .env("ORBITERS_STANDIN_SECONDS", seconds.to_string())
                .env("ORBITERS_STANDIN_PRESSES", if state == "idle" || state == "watch" { presses } else { 0 }.to_string())
                .env("ORBITERS_STANDIN_GAP_MS", gap.to_string())
                .env("ORBITERS_STANDIN_REPORT", &report)
                .stdin(Stdio::null())
                .spawn()?;
            let deadline = Instant::now() + Duration::from_secs(settle + seconds + presses * (2 + gap / 1000 + 1) + 60);
            let status = loop {
                if let Some(status) = child.try_wait()? {
                    break Some(status);
                }
                if Instant::now() > deadline {
                    let _ = child.kill();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(200));
            };
            ctl.shutdown();
            let Ok(text) = std::fs::read_to_string(&report) else {
                println!("{mode} {state}: no report (the overlay ended {status:?}; its log: {})", run.display()); // i18n: not shown (a developer's harness)
                continue;
            };
            let report: serde_json::Value = serde_json::from_str(&text)?;
            say(mode, &report);
            all.push(serde_json::json!({ "mode": mode, "report": report }));
        }
    }
    if let Some(out) = out {
        std::fs::write(&out, serde_json::to_vec_pretty(&all)?)?;
        println!("written: {out}"); // i18n: not shown (a developer's harness)
    }
    crate::children::require_idle_host()
}

fn say(mode: &str, r: &serde_json::Value) {
    let f = |key: &str| r[key].as_f64().unwrap_or(0.0);
    // i18n: not shown (a developer's harness, these lines and the ones below)
    println!(
        "== {mode} {}: {:.0} SteamVR calls/s, {:.0} wake-ups/s, {:.2} ms CPU/s, private {:.1} MB, commit {:.1} MB",
        r["state"].as_str().unwrap_or(""),
        f("calls_per_s"),
        f("switches_per_s"),
        f("cpu_ms_per_s"),
        f("private_mb"),
        f("commit_mb")
    );
    for t in r["threads"].as_array().into_iter().flatten().filter(|t| t["switches_per_s"].as_f64().unwrap_or(0.0) >= 0.5) {
        println!("   thread {:<28} {:>8.1} wake-ups/s {:>8.3} ms/s", t["name"].as_str().unwrap_or(""), t["switches_per_s"].as_f64().unwrap_or(0.0), t["cpu_ms_per_s"].as_f64().unwrap_or(0.0));
    }
    for c in r["calls"].as_array().into_iter().flatten() {
        println!("   call {:<18} #{:<3} {:<42} {:>8.1}/s", c["interface"].as_str().unwrap_or(""), c["entry"], c["name"].as_str().unwrap_or(""), c["per_s"].as_f64().unwrap_or(0.0));
    }
    let reads: Vec<String> = r["action_reads"].as_array().into_iter().flatten().map(|a| format!("{} {:.0}", a[0].as_str().unwrap_or("").trim_start_matches("/actions/"), a[1].as_f64().unwrap_or(0.0))).collect();
    println!("   action reads/s: {}", reads.join(", "));
    println!("   answers of ours/s while measured: {:.1}", f("answers_per_s"));
    if r.get("turns_busy_per_s").is_some() {
        println!(
            "   loop turns/s: {:.1} busy, {:.1} quiet; quiet wakes/s: {:.1} input, {:.1} news; overlays seen {}",
            f("turns_busy_per_s"), f("turns_quiet_per_s"), f("wakes_input_per_s"), f("wakes_news_per_s"), r["seen"]
        );
    }
    if let Some(ms) = r["reaction_ms"].as_array().filter(|a| !a.is_empty()) {
        let mut ms: Vec<f64> = ms.iter().filter_map(|v| v.as_f64()).collect();
        ms.sort_by(f64::total_cmp);
        let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
        println!("   reaction: {} presses, median {:.1} ms, p90 {:.1} ms, max {:.1} ms, {} unanswered", ms.len(), at(0.5), at(0.9), at(1.0), r["unanswered"]);
    }
    if let Some(ms) = r["watch_ms"].as_array().filter(|a| !a.is_empty()) {
        let mut ms: Vec<f64> = ms.iter().filter_map(|v| v.as_f64()).collect();
        ms.sort_by(f64::total_cmp);
        let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
        println!("   watch: {} looks, median {:.1} ms, p90 {:.1} ms, max {:.1} ms, {} unanswered", ms.len(), at(0.5), at(0.9), at(1.0), r["unanswered"]);
    }
    println!("   GPU of ours: {:.2} ms/s", f("gpu_ms_per_s"));
}
