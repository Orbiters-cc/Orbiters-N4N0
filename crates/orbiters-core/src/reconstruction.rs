//! Reconstruction of a session (`orbiters-reconstruct`): where its result lives in the session folder, the report
//! it leaves there, and the JSON lines it prints for the app while it works.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The result's folder inside a session folder (replaced as a whole when a run finishes).
pub const DIR: &str = "reconstruction";
/// Where a run writes before it replaces [`DIR`].
pub const PARTIAL_DIR: &str = "reconstruction.partial";
/// Where the previous result waits while a finished run's moves into [`DIR`]; a swap stopped halfway (the worker
/// killed) leaves the previous result here, put back by the next run.
pub const OLD_DIR: &str = "reconstruction.old";
pub const PLY_FILE: &str = "splats.ply";
/// The sky behind the splats, where training learnt it as a map (orbiters_reconstruct::sky::SkyMap): an
/// equirectangular 8-bit sRGB PNG twice as wide as high, longitude `atan2(x, z)` from −180° at the left edge, elevation
/// from +90° at the top row, by directions in the Unity world (the PLY's right-handed world with Z negated). Viewers
/// draw it wherever the splats leave the view open (contracts Docs/session-bundle.md).
pub const SKY_FILE: &str = "sky.png";
pub const REPORT_FILE: &str = "report.json";
/// In the result folder while its files are being replaced one by one (the folder could not move as a whole: a program
/// held one of its files): its parts may come from two runs until the marker goes. Nothing is shared from it meanwhile
/// (night2, the verifier); the next reconstruction replaces the folder.
pub const REPLACING_FILE: &str = "replacing";
/// A render of the first keyframe ([`Report::preview_keyframe`]; QOI, RGB). With splat edits ([`EDIT_FILE`]) it is drawn again without the
/// splats they remove, and with lamps in their light, so that every picture of the capture (its card, its uploads, a drag out of the app) matches its
/// shared files; the worker's own render waits aside ([`trained_preview_file`]) until the edits are undone.
pub const PREVIEW_FILE: &str = "preview.qoi";

/// Where the worker's preview of the PLY whose hash (orbiters_reconstruct::edit::Identity) is `ply_hash` waits while
/// [`PREVIEW_FILE`] shows the edited splats: `preview.trained-<hash>.qoi`, so that one kept for an earlier
/// reconstruction is never put back over a newer one's.
pub fn trained_preview_file(ply_hash: u64) -> String {
    format!("preview.trained-{ply_hash:016x}.qoi")
}

/// Whether `name` is a file [`trained_preview_file`] names.
pub fn is_trained_preview_file(name: &str) -> bool {
    name.strip_prefix("preview.trained-").and_then(|r| r.strip_suffix(".qoi")).is_some_and(|h| h.len() == 16 && h.chars().all(|c| c.is_ascii_hexdigit()))
}
/// Which lamps [`PREVIEW_FILE`] was drawn again with (orbiters_reconstruct::lights::Lights::tag): there only while it shows some, so that
/// a picture that shows others than the capture has is drawn again.
pub const PREVIEW_LIGHTS_FILE: &str = "preview.lights";
/// The capture's card in its lamps (QOI, RGB): the frame of the session's own picture drawn from the splats, there only while the capture
/// has lamps ([`crate::bundle::read_thumbnail`] gives it instead of the recorded one, which stays as it is).
pub const CARD_FILE: &str = "card.qoi";
/// The splats hidden or deleted in the 3D view (orbiters_reconstruct::edit): beside [`PLY_FILE`], which is never
/// rewritten, and applied wherever the splats leave the app (the VRChat trees, the web preview, the pictures). A new
/// reconstruction replaces the folder and its edits with it: they name splats of the PLY they were made on.
pub const EDIT_FILE: &str = "splat-edits.bin";
/// Where a paused run stands (orbiters_reconstruct::checkpoint): one file beside the result, in the session folder,
/// deleted when the run ends or is stopped. What is written to replace it goes beside it, under this name and more.
pub const CHECKPOINT_FILE: &str = "reconstruction.checkpoint";
/// In the result folder: more training was tried for this result while nobody used the computer, and was not better
/// ([`Improved`]): not tried again until another result replaces it.
pub const TRIED_FILE: &str = "more-training.json";
/// Renders of every held-out keyframe, named after the keyframe (`000004.qoi`).
pub const HELD_OUT_DIR: &str = "held-out";

/// A first, softer picture of a capture whose first reconstruction is still training (batch 1231): its splats (PLY) and
/// sky map as training had them a few seconds in, in their own folder beside [`DIR`], with [`FIRST_FILE`]. Only the 3D
/// views read it ([`read_first`]), and only while the session has no finished result: everything that reads a finished
/// capture (its card's picture, shares, uploads, exports, Quick clean, the VRChat trees) reads [`result_dir`] and never
/// sees it. The worker deletes it once the final result is in place, and with the checkpoint when a run is stopped or
/// starts over (orbiters_reconstruct::checkpoint::discard).
pub const FIRST_DIR: &str = "reconstruction.first";
/// Where the worker writes the first picture before it moves into [`FIRST_DIR`] whole.
pub const FIRST_PARTIAL_DIR: &str = "reconstruction.first.partial";
/// In [`FIRST_DIR`]: which step of how many it shows ([`First`]).
pub const FIRST_FILE: &str = "first.json";

/// What a first picture is: the step it was taken at, of the run's steps, and when.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct First {
    pub iteration: u32,
    pub iterations: u32,
    pub created_utc: String,
}

/// Where a session's first picture is ([`FIRST_DIR`]).
pub fn first_dir(session: &Path) -> PathBuf {
    session.join(FIRST_DIR)
}

/// The first picture a 3D view may show for `session`: only while it has no finished result (a finished one always wins,
/// whatever is left beside it), and only one whose splats and description are both there.
pub fn read_first(session: &Path) -> Option<First> {
    if result_dir(session).join(REPORT_FILE).is_file() {
        return None;
    }
    let dir = first_dir(session);
    if !dir.join(PLY_FILE).is_file() {
        return None;
    }
    serde_json::from_slice(&std::fs::read(dir.join(FIRST_FILE)).ok()?).ok()
}

/// `report.json`: what a finished run produced. A field missing (a report from another version) is left at its
/// default rather than the report being unread.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub gaussians: usize,
    pub iterations: u32,
    pub seconds: f32,
    /// Mean PSNR (dB) of the renders of keyframes the training never saw.
    pub psnr_held_out: Option<f32>,
    /// Mean PSNR (dB) over a sample of the training keyframes.
    pub psnr_train: f32,
    pub held_out_keyframes: Vec<i32>,
    /// The keyframe [`PREVIEW_FILE`] is a render of. `None` in an older result: the first one, or before 2026-11-06 the first held out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_keyframe: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub adapter: String,
    pub created_utc: String,
    /// Keyframes and depth frames the session holds, and how many of them trained.
    pub keyframes_total: usize,
    pub keyframes_used: usize,
    pub depth_frames_total: usize,
    pub depth_frames_used: usize,
    /// The world's chromatic aberration undone in the keyframes (PPv2 intensity), if any.
    pub chromatic_aberration: Option<f32>,
    /// Depth samples the frames carry, and of those unknown after validation (the decoder's included).
    pub depth_samples: Option<usize>,
    pub depth_unknown: Option<usize>,
    /// The wearer of the capture kit, taken out of this result because they should not be in it and their avatar could not
    /// hide itself. `None`: nothing of the kind was done.
    #[serde(default)]
    pub wearer: Option<WearerOut>,
    /// They should have gone and nothing of them was found to take out.
    #[serde(default)]
    pub wearer_not_found: bool,
    /// The world drew what the camera saw without depth (orbiters-reconstruct's depthfix, rule "blind world"): every
    /// "nothing there" was taken as unknown, and the result comes from colour alone.
    #[serde(default)]
    pub depth_blind: bool,
    /// What waiting for VRChat's frames cost the run since its worker last started (a run resumed after a pause counts
    /// from there); `None` when nothing paced it. Kept so that a slow run explains itself (RECONSTRUCT-10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pacing: Option<Pacing>,
    /// Graphics memory when the run sized itself (RECONSTRUCT-17); `None` where it was not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemorySeen>,
    /// Made on another of the person's computers: its name then, and its id. `None`: here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_on: Option<String>,
    /// It replaced a result with fewer steps because it measured better (`--improve`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub improved: Option<Improved>,
}

/// More training measured against the result it was to replace: the mean PSNR (dB) and SSIM of both on the same keyframes,
/// which neither run trained on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Improved {
    pub before: f32,
    pub after: f32,
    pub ssim_before: f32,
    pub ssim_after: f32,
    /// The view that lost most: the share of its places whose fine detail fell to less than half.
    pub softer: f32,
}

impl Improved {
    /// Two runs of the same steps differ by about this much, dB: less is no gain.
    pub const LEAST: f32 = 0.1;
    /// Good runs lose 0 to 0.03 of a view's places to one another, the one with a blurred floor 0.25.
    pub const SOFTER: f32 = 0.05;

    /// By all three: a dark floor whose planks went soft costs PSNR next to nothing (VRChat Home, twice the steps: +0.19 dB with
    /// the whole floor blurred, SSIM 0.967 to 0.959), and SSIM little enough for gains elsewhere to hide it.
    pub fn better(&self) -> bool {
        self.after >= self.before + Self::LEAST && self.ssim_after >= self.ssim_before && self.softer <= Self::SOFTER
    }
}

/// More training needs this many held-out keyframes (29 keyframes in all, one in eight being held out). Of few views it learns those by
/// heart: with one held out, twice the steps ended 1.8 to 3.9 dB below the result there was (a Mac, six runs), and one picture is little to
/// judge by; with seven to nineteen they ended level with it to 3.3 dB above (four captures). In between (an RTX 4080, 2026-12-25: 48 captures
/// of 12 to 40 keyframes cut from eight recordings, scored on as many keyframes between them that neither run saw): with four or five held
/// out it was better every time (16 of 16, +0.6 dB in the mean) and none of the 13 that [`Improved::better`] kept was worse; with three, one of
/// the 9 kept was (0.15 dB), with one, one of 7 (0.6 dB).
pub const LEAST_TO_IMPROVE: usize = 4;

/// Whether more training can still be tried for a session's result: finished, whole, of enough views, not the product of it already, not
/// tried in vain, and nothing of the person's own on it that a new result would take (splats hidden or deleted).
pub fn may_improve(session: &Path) -> bool {
    let result = dir(session);
    read_report(session).is_some_and(|r| r.improved.is_none() && r.psnr_held_out.is_some() && r.held_out_keyframes.len() >= LEAST_TO_IMPROVE)
        && result.join(PLY_FILE).is_file()
        && marked(&result) == Some(false)
        && !result.join(EDIT_FILE).exists()
        && !result.join(TRIED_FILE).exists()
}

/// Graphics memory as a run saw it when it sized itself, MB: what the driver let this process still take (the figure
/// the budget and the keyframes were decided from), what every process together held on the adapter (Windows' own
/// count), and the adapter's largest device-local heap. Each `None` where it could not be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemorySeen {
    pub headroom_mb: Option<u64>,
    pub adapter_used_mb: Option<u64>,
    pub heap_mb: Option<u64>,
}

/// How training was paced beside VRChat (orbiters_reconstruct::governor), for whoever reads a slow run's report.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pacing {
    /// Paced by SteamVR's frame timing ("vr"), resting beside VRChat on the desktop ("desktop"), or both in turn.
    pub mode: String,
    /// Seconds spent waiting or resting, and the longest single wait.
    pub waited_s: f32,
    pub longest_wait_s: f32,
    /// Looks at the headset's frames that found too little idle time, back-offs after a late frame, and waits a pause
    /// cut short.
    pub waits: u32,
    pub backoffs: u32,
    pub cut_by_pause: u32,
}

/// What taking the wearer out did: numbers for the gallery's line and for whoever checks it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WearerOut {
    /// Share of the views' pixels that showed them.
    pub pixel_share: f32,
    /// Views (keyframes and rig faces) they were in, of all.
    pub views: usize,
    pub views_total: usize,
    /// Depth samples on them, of those that hit something.
    pub depth_samples: usize,
    pub depth_hits: usize,
    /// Gaussians that still lay where they stood at the end of training, and floor patched under their feet (a guess, from
    /// the floor's colour around).
    pub gaussians_left: usize,
    pub floor_patched: usize,
}

/// Where a run puts its result (the worker writes here). Readers take [`result_dir`].
pub fn dir(session: &Path) -> PathBuf {
    session.join(DIR)
}

/// Where a session's latest result is: [`DIR`], or [`OLD_DIR`] while a swap stopped halfway left it there (until the
/// next run puts it back).
pub fn result_dir(session: &Path) -> PathBuf {
    let current = dir(session);
    if current.is_dir() {
        return current;
    }
    let old = session.join(OLD_DIR);
    if old.is_dir() {
        old
    } else {
        current
    }
}

/// The latest finished run's report: what fits of it ([`crate::json_lenient`]), a number written as `null` (NaN)
/// costing that field only; `None` without one, or when it is not JSON.
pub fn read_report(session: &Path) -> Option<Report> {
    let text = crate::read_text(&result_dir(session).join(REPORT_FILE)).ok()??;
    let (report, dropped) = crate::json_lenient::<Report>(&text);
    dropped.iter().all(|d| d != "(not JSON)").then_some(report)
}

/// A preview read without a report to give its size is at most this large (4K).
const PREVIEW_PIXELS: u64 = 3840 * 2160;

/// The preview render as top-down RGBA: (width, height, pixels). It is rendered at the training's size, which the
/// report gives: a file of another size is not the preview, and gets no memory.
pub fn read_preview(session: &Path) -> Option<(u32, u32, Vec<u8>)> {
    use crate::contracts::qoi;
    let data = std::fs::read(result_dir(session).join(PREVIEW_FILE)).ok()?;
    let decoded = match read_report(session).filter(|r| r.width > 0 && r.height > 0) {
        Some(report) => qoi::decode_rgba_sized(&data, report.width, report.height),
        None => qoi::decode_rgba_max(&data, PREVIEW_PIXELS),
    };
    let (h, rgba) = decoded.ok()?;
    Some((h.width, h.height, rgba))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Decoding keyframes and depth frames (`progress` 0..1).
    Loading,
    /// Seeding Gaussians from the depth samples.
    Seeding,
    Training,
    /// Writing the result.
    Saving,
}

/// One line of the worker's stdout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Stage {
        stage: Stage,
        #[serde(default)]
        progress: f32,
    },
    Progress {
        iteration: u32,
        iterations: u32,
        gaussians: usize,
        /// Tile entries of the last step (what a step costs).
        intersections: u32,
        /// Held-out PSNR, measured every thousand steps.
        psnr: Option<f32>,
        seconds: f32,
    },
    /// Asked to pause, it goes on from where the checkpoint of an earlier pause left it (or, if that checkpoint cannot
    /// be read after all, starts over: [`Stage::Seeding`] follows).
    Resumed {
        iteration: u32,
        iterations: u32,
        gaussians: usize,
        psnr: Option<f32>,
        seconds: f32,
    },
    /// It saw the pause between two steps (or at a cut render): what is left is reading back where it stands, giving
    /// the GPU back and writing the checkpoint. The app then waits longer, bounded, before it takes it for stuck.
    PauseSeen,
    /// A pause has taken it off the GPU: its memory is free, what is left is writing the checkpoint.
    Pausing,
    /// A first, softer picture is in [`FIRST_DIR`] (taken after step `iteration` of `iterations`): the capture can be
    /// looked at while training goes on to the final one.
    FirstPicture {
        iteration: u32,
        iterations: u32,
    },
    /// It stopped for a pause, and exits. `kept`: a checkpoint stands to go on from (else it starts over, which costs
    /// little before its steps have begun); `message` says why not when that loses progress.
    Paused {
        kept: bool,
        #[serde(default)]
        message: Option<String>,
    },
    Done {
        report: Report,
    },
    /// More training was not better than the result there is, which stays as it was.
    Kept {
        measured: Improved,
    },
    Error {
        message: String,
    },
}

impl Event {
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads one line of the worker's output: a `Done` whose report holds a number written as `null` (NaN) keeps the
    /// rest of it, rather than the run's end being lost.
    pub fn from_line(line: &str) -> Option<Event> {
        if let Ok(event) = serde_json::from_str(line) {
            return Some(event);
        }
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        (value["event"] == "done").then(|| Event::Done { report: crate::json_lenient::<Report>(&value["report"].to_string()).0 })
    }
}

/// What a result folder replaced file by file must hold once every part has moved: the content of [`REPLACING_FILE`]
/// (night4). Each part named relative to the result folder (`/` between folders), with its length and SHA-256, or
/// `None` for one that must be gone. Written before the first file changes; the mark goes only once every part verifies
/// ([`settle_replacing`]), also later (a crash between the last move and the unmarking).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replacing {
    pub parts: Vec<ReplacedPart>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplacedPart {
    pub path: String,
    /// `(length, sha256)`, or `None`: the part must not be there.
    pub file: Option<(u64, String)>,
}

/// Whether `result` is marked as being replaced file by file. `None`: the mark could not be looked at (an access
/// error is not the mark's absence).
pub fn marked(result: &Path) -> Option<bool> {
    match std::fs::symlink_metadata(result.join(REPLACING_FILE)) {
        Ok(_) => Some(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

/// What `out` must hold once the files of `partial` replaced its own: every file of `partial` as it is now, and gone
/// the parts that go with the previous splats (`gone`: names relative to `out`).
pub fn replacing_plan(partial: &Path, gone: &[String]) -> std::io::Result<Replacing> {
    fn walk(dir: &Path, rel: &str, parts: &mut Vec<ReplacedPart>) -> std::io::Result<()> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if e.file_type()?.is_dir() {
                walk(&e.path(), &path, parts)?;
            } else {
                parts.push(ReplacedPart { path, file: Some((e.metadata()?.len(), crate::visited::sha256_file(&e.path())?)) });
            }
        }
        Ok(())
    }
    let mut parts = Vec::new();
    walk(partial, "", &mut parts)?;
    let absent: Vec<ReplacedPart> = gone.iter().filter(|g| !parts.iter().any(|p| &p.path == *g)).map(|g| ReplacedPart { path: g.clone(), file: None }).collect();
    parts.extend(absent);
    Ok(Replacing { parts })
}

/// Unmarks `result` when every part its mark lists verifies (the result is then one run's, whatever stopped the
/// replacement before it unmarked it); true when it is not marked afterwards. A mark that lists nothing (written by
/// 0.3.6-dev.25), cannot be read, or whose parts differ stays: the result is not shared until it is reconstructed again.
pub fn settle_replacing(result: &Path) -> bool {
    match marked(result) {
        Some(false) => return true,
        None => return false,
        Some(true) => {}
    }
    let marker = result.join(REPLACING_FILE);
    let Some(plan) = std::fs::read(&marker).ok().and_then(|b| serde_json::from_slice::<Replacing>(&b).ok()) else { return false };
    if plan.parts.is_empty() {
        return false;
    }
    let verified = plan.parts.iter().all(|p| {
        let path = result.join(&p.path);
        match &p.file {
            None => std::fs::symlink_metadata(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
            Some((len, hash)) => std::fs::metadata(&path).is_ok_and(|m| m.len() == *len) && crate::visited::sha256_file(&path).is_ok_and(|h| h == *hash),
        }
    });
    verified && std::fs::remove_file(&marker).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// More training is for a finished result as training left it, once.
    #[test]
    fn more_training_is_for_a_finished_result_nobody_changed() {
        let measured = |after, ssim_after| Improved { before: 25.0, after, ssim_before: 0.96, ssim_after, softer: 0.01 };
        assert!(measured(25.2, 0.961).better() && !measured(25.05, 0.961).better());
        assert!(!measured(25.2, 0.955).better(), "sharper on the whole, soft where it is dark");
        assert!(!Improved { softer: 0.2, ..measured(25.2, 0.961) }.better(), "one part of a view went soft");
        let session = std::env::temp_dir().join(format!("orbiters-improve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&session);
        let result = dir(&session);
        std::fs::create_dir_all(&result).unwrap();
        assert!(!may_improve(&session), "nothing finished");
        let of = |held: i32, improved| serde_json::to_vec(&Report { psnr_held_out: Some(25.0), held_out_keyframes: (0..held).collect(), improved, ..Default::default() }).unwrap();
        let report = |improved| of(4, improved);
        std::fs::write(result.join(PLY_FILE), b"ply").unwrap();
        std::fs::write(result.join(REPORT_FILE), of(3, None)).unwrap();
        assert!(!may_improve(&session), "too few views: it would learn them by heart");
        std::fs::write(result.join(REPORT_FILE), report(None)).unwrap();
        assert!(may_improve(&session));
        for file in [EDIT_FILE, TRIED_FILE, REPLACING_FILE] {
            std::fs::write(result.join(file), b"{}").unwrap();
            assert!(!may_improve(&session), "{file}");
            std::fs::remove_file(result.join(file)).unwrap();
        }
        std::fs::write(result.join(REPORT_FILE), report(Some(Improved { before: 24.0, after: 25.0, ..Default::default() }))).unwrap();
        assert!(!may_improve(&session), "it is the product of more training already");
        std::fs::remove_dir_all(&session).unwrap();
    }

    /// night4 (the second verifier): a result marked as being replaced is unmarked once its parts verify as the run that
    /// marked it (a crash after the last move); one whose parts differ, or whose mark lists nothing (older), stays marked.
    #[test]
    fn a_marked_result_is_unmarked_only_when_its_parts_verify() {
        let root = std::env::temp_dir().join(format!("orbiters-settle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (partial, out) = (root.join(PARTIAL_DIR), root.join(DIR));
        for d in [&partial, &out] {
            std::fs::create_dir_all(d.join(HELD_OUT_DIR)).unwrap();
            std::fs::write(d.join(PLY_FILE), b"splats B").unwrap();
            std::fs::write(d.join(PREVIEW_FILE), b"preview B").unwrap();
            std::fs::write(d.join(HELD_OUT_DIR).join("000004.qoi"), b"render B").unwrap();
        }
        let plan = replacing_plan(&partial, &[EDIT_FILE.to_string()]).unwrap();
        assert_eq!(plan.parts.len(), 4, "{plan:?}");
        assert!(plan.parts.iter().any(|p| p.path == "held-out/000004.qoi") && plan.parts.iter().any(|p| p.path == EDIT_FILE && p.file.is_none()));
        let mark = |plan: &Replacing| std::fs::write(out.join(REPLACING_FILE), serde_json::to_vec(plan).unwrap()).unwrap();
        // Not marked: nothing to settle.
        assert_eq!(marked(&out), Some(false));
        assert!(settle_replacing(&out));
        // The previous preview stayed (it was held): still mixed, still marked.
        std::fs::write(out.join(PREVIEW_FILE), b"preview A").unwrap();
        mark(&plan);
        assert!(!settle_replacing(&out) && marked(&out) == Some(true));
        // An edit file of the previous splats left: still marked.
        std::fs::write(out.join(PREVIEW_FILE), b"preview B").unwrap();
        std::fs::write(out.join(EDIT_FILE), b"edits of A").unwrap();
        assert!(!settle_replacing(&out));
        // Every part as the run left it (it stopped before unmarking): unmarked.
        std::fs::remove_file(out.join(EDIT_FILE)).unwrap();
        assert!(settle_replacing(&out) && marked(&out) == Some(false));
        // A mark that lists nothing never verifies.
        std::fs::write(out.join(REPLACING_FILE), b"").unwrap();
        assert!(!settle_replacing(&out));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn events_round_trip_as_tagged_lines() {
        let e = Event::Progress { iteration: 50, iterations: 9000, gaussians: 97_448, intersections: 567_127, psnr: None, seconds: 1.5 };
        let line = e.to_line();
        assert!(line.starts_with("{\"event\":\"progress\""), "{line}");
        assert_eq!(serde_json::from_str::<Event>(&line).unwrap(), e);
        let s: Event = serde_json::from_str(r#"{"event":"stage","stage":"seeding"}"#).unwrap();
        for e in [Event::PauseSeen, Event::Pausing, Event::Paused { kept: true, message: None }, Event::Resumed { iteration: 5, iterations: 9, gaussians: 7, psnr: None, seconds: 1.0 }, Event::FirstPicture { iteration: 2000, iterations: 11700 }] {
            assert_eq!(Event::from_line(&e.to_line()), Some(e));
        }
        assert_eq!(s, Event::Stage { stage: Stage::Seeding, progress: 0.0 });
        // A report with a number written as null (NaN) still ends the run.
        let done = Event::Done { report: Report { gaussians: 5, psnr_train: f32::NAN, ..Default::default() } }.to_line();
        assert!(matches!(Event::from_line(&done), Some(Event::Done { report }) if report.gaussians == 5 && report.psnr_train == 0.0));
    }

    /// batch 1231: a first picture is offered only while there is no finished result, and only whole. Whatever reads a
    /// finished capture reads `result_dir`, which never names it.
    #[test]
    fn a_first_picture_is_offered_only_before_the_final_one() {
        let session = std::env::temp_dir().join(format!("orbiters-first-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&session);
        let first = first_dir(&session);
        std::fs::create_dir_all(&first).unwrap();
        std::fs::write(first.join(PLY_FILE), b"soft splats").unwrap();
        assert_eq!(read_first(&session), None, "no description: not offered");
        let said = First { iteration: 2000, iterations: 11700, created_utc: "2026-12-21T12:00:00Z".into() };
        std::fs::write(first.join(FIRST_FILE), serde_json::to_vec(&said).unwrap()).unwrap();
        assert_eq!(read_first(&session), Some(said.clone()));
        // Nothing that reads a finished capture sees it.
        assert_eq!(result_dir(&session), dir(&session));
        assert!(read_report(&session).is_none() && read_preview(&session).is_none() && !result_dir(&session).join(PLY_FILE).exists());
        std::fs::remove_file(first.join(PLY_FILE)).unwrap();
        assert_eq!(read_first(&session), None, "no splats: not offered");
        std::fs::write(first.join(PLY_FILE), b"soft splats").unwrap();
        // The final result is there: it wins, even with the first one left beside it.
        std::fs::create_dir_all(dir(&session)).unwrap();
        std::fs::write(dir(&session).join(REPORT_FILE), serde_json::to_vec(&Report::default()).unwrap()).unwrap();
        assert_eq!(read_first(&session), None);
        std::fs::remove_dir_all(&session).ok();
    }

    #[test]
    fn a_preview_is_read_at_the_trainings_size_only() {
        use crate::contracts::qoi;
        let session = std::env::temp_dir().join(format!("orbiters-preview-{}", std::process::id()));
        let out = dir(&session);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join(PREVIEW_FILE), qoi::encode(&[9u8; 8 * 8 * 3], 8, 8, 3)).unwrap();
        assert_eq!(read_preview(&session).map(|(w, h, _)| (w, h)), Some((8, 8)), "no report: any size up to 4K");
        let report = Report { width: 4, height: 2, ..Default::default() };
        std::fs::write(out.join(REPORT_FILE), serde_json::to_vec(&report).unwrap()).unwrap();
        assert!(read_preview(&session).is_none(), "another size than the training's");
        std::fs::write(out.join(PREVIEW_FILE), qoi::encode(&[9u8; 4 * 2 * 3], 4, 2, 3)).unwrap();
        assert_eq!(read_preview(&session).map(|(w, h, p)| (w, h, p.len())), Some((4, 2, 32)));
        std::fs::remove_dir_all(&session).ok();
    }

    #[test]
    fn a_result_left_aside_by_a_swap_stopped_halfway_is_read() {
        let session = std::env::temp_dir().join(format!("orbiters-result-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&session);
        let old = session.join(OLD_DIR);
        std::fs::create_dir_all(&old).unwrap();
        // A report from a worker of this version: its counts are read too.
        let written = r#"{"gaussians":7,"keyframes_total":40,"keyframes_used":38,"chromatic_aberration":0.4,"depth_samples":900,"depth_unknown":12}"#;
        std::fs::write(old.join(REPORT_FILE), written).unwrap();
        assert_eq!(result_dir(&session), old);
        let report = read_report(&session).unwrap();
        assert_eq!((report.gaussians, report.keyframes_used, report.chromatic_aberration, report.depth_unknown), (7, 38, Some(0.4), Some(12)));
        // Once the result is in place again, that is the one.
        std::fs::create_dir_all(dir(&session)).unwrap();
        std::fs::write(dir(&session).join(REPORT_FILE), r#"{"gaussians":9}"#).unwrap();
        assert_eq!(read_report(&session).map(|r| (r.gaussians, r.keyframes_total)), Some((9, 0)));
        std::fs::remove_dir_all(&session).ok();
    }
}
