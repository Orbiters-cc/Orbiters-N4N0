//! Drives one photoshoot route through the real worker with a list of shots and keeps every picture: the instant studio's
//! fidelity and timing proof (batch 1211). The same shots through the editor route and the player route give pictures to
//! compare, request for request.
//!
//! `cargo run -p orbiters-projects --example studio_lab -- <out> <shots.json> <project> <scene> <path> <name>
//!  [--blueprint avtr_…] [--player <exe> <bundle>] [--cache <dir>]`
//!
//! Without `--player` the route is the project's own Unity (an editor that has it open, else a hidden one: started on
//! purpose here). `shots.json` is a list of `{ "name", "patch": {state fields}, "capture": "thumbnail" | "refSheet" }`;
//! each patch is laid over the state the studio opened with. Every frame is written as `<out>/<name>.png`, the timings to
//! `<out>/timings.json`. Writes nothing but `<out>` (and, on the editor route, the project's own thumbnail folder).
use orbiters_projects::photoshoot::{
    ApplyPresetPayload, AvatarTarget, CapturePayload, PhotoshootWorker, PlayerConfig, PlayerRoute, RenderPayload, StateDto, WorkerCommand, WorkerUpdate,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn arg_after(args: &[String], flag: &str, n: usize) -> Option<Vec<String>> {
    let at = args.iter().position(|a| a == flag)?;
    Some(args.get(at + 1..at + 1 + n)?.to_vec())
}

fn save(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    if let Some(img) = image::RgbaImage::from_raw(width, height, rgba.to_vec()) {
        let _ = img.save(path);
    }
}

fn merged(base: &StateDto, patch: &serde_json::Value) -> StateDto {
    fn lay(into: &mut serde_json::Value, over: &serde_json::Value) {
        match (into, over) {
            (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
                for (k, v) in b {
                    lay(a.entry(k.clone()).or_insert(serde_json::Value::Null), v);
                }
            }
            (slot, v) => *slot = v.clone(),
        }
    }
    let mut v = serde_json::to_value(base).expect("state");
    lay(&mut v, patch);
    serde_json::from_value(v).expect("patched state")
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len() >= 6, "studio_lab <out> <shots.json> <project> <scene> <path> <name> [--blueprint id] [--player exe bundle] [--cache dir]");
    let out = PathBuf::from(&args[0]);
    std::fs::create_dir_all(&out)?;
    let shots: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&args[1])?)?;
    let project = PathBuf::from(&args[2]);
    let blueprint = arg_after(&args, "--blueprint", 1).map(|v| v[0].clone()).unwrap_or_default();
    let player = arg_after(&args, "--player", 2).map(|v| {
        let mut config = PlayerConfig::new(PathBuf::from(&v[0]));
        if let Some(c) = arg_after(&args, "--cache", 1) {
            config.cache = PathBuf::from(&c[0]);
        }
        PlayerRoute { config, bundle: PathBuf::from(&v[1]), object_id: String::new() }
    });
    let route = if player.is_some() { "player" } else { "editor" };
    let target = AvatarTarget {
        project_name: project.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        project,
        blueprint_id: blueprint,
        scene: args[3].clone(),
        path: args[4].clone(),
        name: args[5].clone(),
        player,
        background_unity: true,
    };
    let opened = Instant::now();
    let worker = PhotoshootWorker::start(target, || {});
    let mut timings = serde_json::Map::new();
    timings.insert("route".into(), route.into());
    let wait = |worker: &PhotoshootWorker, until: Duration, mut take: Box<dyn FnMut(WorkerUpdate) -> bool + '_>| -> bool {
        let end = Instant::now() + until;
        while Instant::now() < end {
            for u in worker.drain() {
                if let WorkerUpdate::Error(ref e) = u {
                    eprintln!("error: {} {}", e.code, e.message);
                }
                if take(u) {
                    return true;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    };
    // Opened: the catalog, then the first picture the studio shows by itself.
    let mut catalog = None;
    let mut first = None;
    let mut swatches = 0;
    let got = wait(&worker, Duration::from_secs(900), Box::new(|u| {
        match u {
            WorkerUpdate::Catalog(c) => catalog = Some((c, opened.elapsed())),
            WorkerUpdate::Frame { meta, image } => {
                save(&out.join("opened.png"), image.width, image.height, &image.rgba);
                first = Some((meta.width, meta.height, opened.elapsed()));
                return true;
            }
            WorkerUpdate::Swatch { meta, image } => {
                swatches += 1;
                save(&out.join(format!("swatch-{}.png", meta.key.replace(['/', '\\', ':'], "_"))), image.width, image.height, &image.rgba);
            }
            WorkerUpdate::Phase(p) => eprintln!("{:>7} ms {p:?}", opened.elapsed().as_millis()),
            _ => {}
        }
        false
    }));
    anyhow::ensure!(got, "no first picture");
    // `--swatches`: every card picture the route sends, until none came for ten seconds (compared between routes).
    if args.iter().any(|a| a == "--swatches") {
        let mut last = Instant::now();
        while last.elapsed() < Duration::from_secs(10) && opened.elapsed() < Duration::from_secs(600) {
            for u in worker.drain() {
                if let WorkerUpdate::Swatch { meta, image } = u {
                    swatches += 1;
                    last = Instant::now();
                    save(&out.join(format!("swatch-{}.png", meta.key.replace(['/', '\\', ':'], "_"))), image.width, image.height, &image.rgba);
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("{route}: {swatches} card pictures in {} ms", opened.elapsed().as_millis());
    }
    let (catalog, catalog_at) = catalog.ok_or_else(|| anyhow::anyhow!("no catalog"))?;
    let (w, h, first_at) = first.unwrap();
    println!("{route}: catalog {} ms, first picture {w}x{h} {} ms", catalog_at.as_millis(), first_at.as_millis());
    timings.insert("catalogMs".into(), (catalog_at.as_millis() as u64).into());
    timings.insert("firstMs".into(), (first_at.as_millis() as u64).into());
    std::fs::write(out.join("catalog.json"), serde_json::to_string_pretty(&serde_json::json!({
        "avatar": catalog.avatar_name, "poses": catalog.poses.iter().map(|p| &p.display_name).collect::<Vec<_>>(),
        "lights": catalog.lights.len(), "backgrounds": catalog.backgrounds.len(), "blendshapes": catalog.blendshapes.len(),
        "fonts": catalog.fonts.iter().map(|f| serde_json::to_value(f).unwrap_or_default()).collect::<Vec<_>>(),
        "initial": catalog.initial_state,
    }))?)?;
    let mut seq = 100u64;
    let mut shot_times = serde_json::Map::new();
    for shot in &shots {
        let name = shot["name"].as_str().unwrap_or("shot").to_string();
        let mut state = merged(&catalog.initial_state, &shot["patch"]);
        // By name, as the catalog of this route lists them: "pose" (part of a pose's name), "font" (an index into the fonts).
        if let Some(pose) = shot["pose"].as_str() {
            match catalog.poses.iter().position(|p| p.display_name.to_lowercase().contains(pose)) {
                Some(i) => state.body_pose_index = i,
                None => eprintln!("{}: no pose like {pose}", shot["name"]),
            }
        }
        if let Some(i) = shot["font"].as_u64() {
            match catalog.fonts.get(i as usize) {
                Some(f) => state.text.font = f.asset_path.clone(),
                None => eprintln!("{}: no font {i}", shot["name"]),
            }
        }
        seq += 1;
        let asked = Instant::now();
        let capture = shot["capture"].as_str().map(str::to_string);
        let preset = shot["preset"].as_str().map(str::to_string);
        if let Some(preset) = preset.clone() {
            // A framing preset is asked of the route, which frames the avatar itself.
            let at = state.clone();
            worker.send(WorkerCommand::Render(RenderPayload { seq, width: 1200, height: 900, interactive: false, refit: false, force_blendshapes: true, pixels: String::new(), state: at }));
            let _ = wait(&worker, Duration::from_secs(60), Box::new(|u| matches!(u, WorkerUpdate::Frame { ref meta, .. } if meta.seq == seq && !meta.unsettled)));
            seq += 1;
            worker.send(WorkerCommand::ApplyPreset(ApplyPresetPayload { seq, preset, width: 1200, height: 900, pixels: String::new() }));
        } else if let Some(kind) = capture.clone() {
            worker.send(WorkerCommand::Capture(CapturePayload { seq, kind, save_to_project: false, keep_arrangement: false, state }));
        } else {
            let (width, height) = if state.ref_sheet_open { (1800, 900) } else { (1200, 900) };
            worker.send(WorkerCommand::Render(RenderPayload { seq, width, height, interactive: false, refit: false, force_blendshapes: true, pixels: String::new(), state }));
        }
        let path = out.join(format!("{name}.png"));
        let got = wait(&worker, Duration::from_secs(120), Box::new(|u| match u {
            WorkerUpdate::Frame { meta, image } if capture.is_none() && meta.seq == seq && !meta.unsettled => {
                save(&path, image.width, image.height, &image.rgba);
                if preset.is_some() {
                    println!("{name}: zoom {:.3} placement {:.3}/{:.3}", meta.state.zoom, meta.state.placement[0], meta.state.placement[1]);
                }
                true
            }
            WorkerUpdate::Captured { meta, png, .. } if capture.is_some() => {
                let _ = std::fs::write(&path, &png);
                if let Some(w) = meta.warning {
                    eprintln!("{name}: {w}");
                }
                true
            }
            _ => false,
        }));
        let ms = asked.elapsed().as_millis() as u64;
        println!("{name}: {} {ms} ms", if got { "ok" } else { "NO PICTURE" });
        shot_times.insert(name, if got { ms.into() } else { serde_json::Value::Null });
    }
    timings.insert("shots".into(), shot_times.into());
    timings.insert("swatches".into(), swatches.into());
    std::fs::write(out.join("timings.json"), serde_json::to_string_pretty(&timings)?)?;
    worker.request_close();
    drop(worker);
    Ok(())
}
