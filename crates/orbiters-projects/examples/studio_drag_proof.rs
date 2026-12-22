//! The thumbnail studio's drags and ref sheet, proven on the real studio player (batch 1213): the same messages the window
//! sends, with the placement, lift and turn the window computes for a drag (`orbiters-desktop`'s `photoshoot/canvas.rs`:
//! `moved`, `lifted`, `turned`, repeated here as they are there), once with the fixed signs and once with the old ones.
//!
//! `cargo run -p orbiters-projects --example studio_drag_proof -- <out> <project> <scene> <path> <name> <player exe> <bundle>
//!  [--cache <dir>]`
//!
//! Every frame goes to `<out>/<name>.png`, what was asked and answered to `<out>/proof.json`. Writes nothing else.
use orbiters_projects::photoshoot::{
    AvatarTarget, CapturePayload, FrameMetaPayload, PhotoshootWorker, PlayerConfig, PlayerRoute, RenderPayload, StateDto, WorkerCommand, WorkerUpdate,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_PLACEMENT: f32 = 2.0;
/// The window's stages for a 1280×820 window (thumbnail 4:3, ref sheet 16:9), in points.
const THUMB_STAGE: [f32; 2] = [460.0, 345.0];
const SHEET_STAGE: [f32; 2] = [506.0, 284.0];

/// `canvas::moved`; `old` gives the signs N4N0 had before batch 1213.
fn moved(p: [f32; 2], d: [f32; 2], stage: [f32; 2], per_frame: [f32; 2], old: bool) -> [f32; 2] {
    let sx = if per_frame[0].abs() > 1e-4 { per_frame[0] } else { 1.0 };
    let sy = if per_frame[1].abs() > 1e-4 { per_frame[1] } else { 1.0 };
    let k = if old { -1.0 } else { 1.0 };
    [
        (p[0] + k * d[0] / stage[0] * sx).clamp(-MAX_PLACEMENT, MAX_PLACEMENT),
        (p[1] - k * d[1] / stage[1] * sy).clamp(-MAX_PLACEMENT, MAX_PLACEMENT),
    ]
}

/// `canvas::lifted`, `old` as above.
fn lifted(lift: f32, dy: f32, stage_h: f32, per_view: f32, old: bool) -> f32 {
    let scale = if per_view > 0.001 { per_view } else { 1.0 };
    let k = if old { -1.0 } else { 1.0 };
    (lift - k * dy / stage_h * scale).clamp(-MAX_PLACEMENT, MAX_PLACEMENT)
}

/// `canvas::turned` (unchanged by batch 1213).
fn turned(yaw: f32, tilt: f32, d: [f32; 2]) -> (f32, f32) {
    (yaw - d[0] * 0.5, (tilt + d[1] * 0.5).clamp(-80.0, 80.0))
}

fn save(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    if let Some(img) = image::RgbaImage::from_raw(width, height, rgba.to_vec()) {
        let _ = img.save(path);
    }
}

struct Lab {
    worker: PhotoshootWorker,
    out: PathBuf,
    seq: u64,
    log: Vec<serde_json::Value>,
}

impl Lab {
    fn wait(&self, until: Duration, mut take: impl FnMut(WorkerUpdate) -> bool) -> bool {
        let end = Instant::now() + until;
        while Instant::now() < end {
            for u in self.worker.drain() {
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
    }
    /// A settled frame of `state` at `width`×`height`, as the window asks it, saved as `name`.
    fn render(&mut self, name: &str, state: &StateDto, width: u32, height: u32, note: serde_json::Value) -> anyhow::Result<FrameMetaPayload> {
        self.seq += 1;
        let seq = self.seq;
        self.worker.send(WorkerCommand::Render(RenderPayload { seq, width, height, interactive: false, refit: false, force_blendshapes: true, pixels: String::new(), state: state.clone() }));
        let mut got = None;
        let path = self.out.join(format!("{name}.png"));
        self.wait(Duration::from_secs(60), |u| match u {
            WorkerUpdate::Frame { meta, image } if meta.seq == seq && !meta.unsettled => {
                save(&path, image.width, image.height, &image.rgba);
                got = Some(meta);
                true
            }
            _ => false,
        });
        let meta = got.ok_or_else(|| anyhow::anyhow!("{name}: no frame"))?;
        println!("{name}: {}x{} placement {:?} lift {:.3} yaw {:.1} tilt {:.1}", meta.width, meta.height, meta.state.placement, meta.state.ref_sheet_lift, meta.state.rotation_degrees, meta.state.tilt_degrees);
        self.log.push(serde_json::json!({
            "name": name, "asked": [width, height], "frame": [meta.width, meta.height], "placement": meta.state.placement,
            "lift": meta.state.ref_sheet_lift, "yaw": meta.state.rotation_degrees, "tilt": meta.state.tilt_degrees,
            "placementPerFrame": meta.placement_per_frame, "liftPerView": meta.ref_sheet_lift_per_view, "note": note,
        }));
        Ok(meta)
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(args.len() >= 7, "studio_drag_proof <out> <project> <scene> <path> <name> <player exe> <bundle> [--cache dir]");
    let out = PathBuf::from(&args[0]);
    std::fs::create_dir_all(&out)?;
    let project = PathBuf::from(&args[1]);
    let mut config = PlayerConfig::new(PathBuf::from(&args[5]));
    if let Some(at) = args.iter().position(|a| a == "--cache") {
        config.cache = PathBuf::from(&args[at + 1]);
    }
    let target = AvatarTarget {
        project_name: project.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        project,
        blueprint_id: String::new(),
        scene: args[2].clone(),
        path: args[3].clone(),
        name: args[4].clone(),
        player: Some(PlayerRoute { config, bundle: PathBuf::from(&args[6]), object_id: String::new() }),
        background_unity: false,
    };
    let worker = PhotoshootWorker::start(target, || {});
    let mut lab = Lab { worker, out: out.clone(), seq: 100, log: vec![] };
    let mut catalog = None;
    anyhow::ensure!(
        lab.wait(Duration::from_secs(300), |u| match u {
            WorkerUpdate::Catalog(c) => {
                catalog = Some(c);
                false
            }
            WorkerUpdate::Frame { .. } => true,
            _ => false,
        }),
        "the player showed no first picture"
    );
    let catalog = catalog.ok_or_else(|| anyhow::anyhow!("no catalog"))?;
    let mut s0 = catalog.initial_state.clone();
    s0.ref_sheet_open = false;
    // A plain ground, so the avatar can be told from it in the pictures.
    s0.background_index = 0;
    s0.background_color = [0.12, 0.13, 0.15, 1.0];

    // Thumbnail: the frame the window asks while still (512×384).
    let base = lab.render("t0-base", &s0, 512, 384, serde_json::json!("as opened"))?;
    let pf = base.placement_per_frame.unwrap_or([0.0, 0.0]);
    for (name, d, old) in [
        ("t1-drag-right-new", [100.0, 0.0], false),
        ("t1-drag-right-old", [100.0, 0.0], true),
        ("t2-drag-up-new", [0.0, -100.0], false),
        ("t2-drag-up-old", [0.0, -100.0], true),
    ] {
        let mut s = s0.clone();
        s.placement = moved(s0.placement, d, THUMB_STAGE, pf, old);
        lab.render(name, &s, 512, 384, serde_json::json!({ "dragPoints": d, "stage": THUMB_STAGE, "signs": if old { "before 1213" } else { "1213" } }))?;
    }
    for (name, d) in [("t3-turn-right", [60.0, 0.0]), ("t3-turn-left", [-60.0, 0.0])] {
        let mut s = s0.clone();
        (s.rotation_degrees, s.tilt_degrees) = turned(s0.rotation_degrees, s0.tilt_degrees, d);
        lab.render(name, &s, 512, 384, serde_json::json!({ "shiftDragPoints": d }))?;
    }

    // Ref sheet: what the window asks now (960×540, 16:9), and what it asked before (512×384, then shown on a 16:9 stage).
    let mut r0 = s0.clone();
    r0.ref_sheet_open = true;
    r0.ref_sheet_background = [0.12, 0.13, 0.15, 1.0];
    let sheet = lab.render("r0-base", &r0, 960, 540, serde_json::json!("ref sheet, 1213 size"))?;
    lab.render("r0-base-old-size", &r0, 512, 384, serde_json::json!("ref sheet, size before 1213"))?;
    let pv = sheet.ref_sheet_lift_per_view;
    for (name, dy, old) in [("r1-drag-up-new", -60.0, false), ("r1-drag-up-old", -60.0, true)] {
        let mut r = r0.clone();
        r.ref_sheet_lift = lifted(r0.ref_sheet_lift, dy, SHEET_STAGE[1], pv, old);
        lab.render(name, &r, 960, 540, serde_json::json!({ "dragPoints": [0.0, dy], "stageHeight": SHEET_STAGE[1], "signs": if old { "before 1213" } else { "1213" } }))?;
    }

    // Save PNG: the full sheet, captured as the window does (not into the project, arrangement kept).
    lab.seq += 1;
    let seq = lab.seq;
    lab.worker.send(WorkerCommand::Capture(CapturePayload { seq, kind: "refSheet".into(), save_to_project: false, keep_arrangement: true, state: r0.clone() }));
    let png_path = out.join("r2-save-png.png");
    let mut captured = None;
    lab.wait(Duration::from_secs(120), |u| match u {
        WorkerUpdate::Captured { meta, png, .. } if meta.seq == seq => {
            let _ = std::fs::write(&png_path, &png);
            captured = Some((meta.width, meta.height, png.len()));
            true
        }
        _ => false,
    });
    let (w, h, bytes) = captured.ok_or_else(|| anyhow::anyhow!("no capture"))?;
    println!("r2-save-png: {w}x{h} {bytes} bytes");
    lab.log.push(serde_json::json!({ "name": "r2-save-png", "captured": [w, h], "bytes": bytes }));
    std::fs::write(out.join("proof.json"), serde_json::to_string_pretty(&lab.log)?)?;
    lab.worker.request_close();
    Ok(())
}
