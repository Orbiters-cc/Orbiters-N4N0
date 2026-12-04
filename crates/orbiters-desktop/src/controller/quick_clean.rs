//! Quick clean (batch 1201 C round 4, Enzo: "a 'quick clean' that will clean the world and avatar caches from vrchat and all the 3D
//! capture data for those who have already been reconstructed in 3D"; round 6: "make it possible to choose what we clean in a more
//! granular way").
//!
//! A checklist of rows, each measured and shown with what removing it costs before the one confirming press:
//! - VRChat's own caches, through `vrchat_cache` (its measured plan, identity-checked, never while VRChat runs): the worlds and
//!   avatars it downloaded (one cache for both: VRChat files them by download, not by kind, so they cannot be told apart from
//!   outside the game), the images it downloaded, its web cache. Never VRChat's pictures, settings, logs or `OSC` folder;
//! - the recordings of 3D captures already reconstructed, through `orbiters_core::cleanup::drop_recording`: their keyframes, depth
//!   frames and leftover runs, what only reconstructing again reads. What viewing, sharing, re-sharing and editing read stays: the
//!   3D view (splats, report, preview, sky, recorded cameras, thumbnail), the avatar's streams (the skeleton band gives a share its
//!   ground and eye height) and the video. Such a capture can no longer be reconstructed again (the row says it). Chosen one by
//!   one (a capture unticked is kept: [`KEEP_FILE`]) or by age;
//! - Orbiters' own caches, each registered in `cleanable::PARTS`.
//!
//! Ticked before the person chooses: what Quick clean did before the checklist (VRChat's downloads and the recordings); the
//! person's choice is kept in the settings. After a clean, each row says what it freed, or what it left and why.
//!
//! A capture qualifies only when all of this holds, looked at when measured and again right before its turn: its folder is a
//! session of the library; its reconstruction is finished and whole (its last replacement settled, its report read, its splats read
//! back to the end); it still has a recording to free; it is not being recorded, reconstructed or waiting to be; no share of it is
//! under way or failed (a retry would want it as it is); and the person has not kept it.

use super::vrchat_cache::{Cleaned, Kind};
use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::cleanup::{self, Part};
use orbiters_core::reconstruction;
use orbiters_i18n::{mark, tr};
use std::path::{Path, PathBuf};

/// A capture whose recording the person keeps: Quick clean leaves it.
pub const KEEP_FILE: &str = "keep-recording";

/// What the state carries of it, and what a surface asks: below the service (`layers`), the same here.
pub use crate::parts::quick_clean::{Ask, Capture, Choice, Outcome, Row, State, Status, RECORDINGS};

pub const DONE: &str = mark("{size} freed.");
pub const DONE_SOME: &str = mark("{size} freed; {count} left as they were ({why}).");
pub const CHANGED: &str = mark("they changed since they were measured");
pub const RUNNING: &str = mark("Left: VRChat is running. Close it, then clean again.");
pub const NOTHING_CHOSEN: &str = mark("Nothing was chosen.");
pub const NO_CAPTURE: &str = mark("No capture to free with this choice.");
pub const ALL_FREED: &str = mark("{size} freed in all.");
pub const SOME_LEFT: &str = mark("{size} freed in all; some rows left things as they were.");

/// VRChat's rows: their ids, the part of VRChat's folder each is, their names and costs, ticked before the person chooses.
pub const VRCHAT_ROWS: [(&str, Kind, &str, &str, bool); 3] = [
    (
        "vrchat-downloads",
        Kind::WorldsAndAvatars,
        mark("VRChat's downloaded worlds and avatars"),
        mark("VRChat downloads them again when you visit a world or meet an avatar. VRChat keeps both in one cache: they go together."),
        true,
    ),
    (
        "vrchat-images",
        Kind::Pictures,
        mark("Images VRChat downloaded"),
        mark("Thumbnails, prints and images worlds showed: fetched again when shown. Never your own pictures."),
        false,
    ),
    ("vrchat-web", Kind::Web, mark("VRChat's web cache"), mark("What VRChat's video players and web panels downloaded: fetched again when needed."), false),
];

/// The recordings' row.
pub const RECORDINGS_TITLE: &str = mark("Recordings of reconstructed 3D captures");
pub const RECORDINGS_COST: &str = mark("They stay viewable, shareable and editable, but can no longer be reconstructed again: a better reconstruction later would need their recordings.");

/// What blocks a capture now (the controller's own rules: recorded, reconstructed, waiting).
pub type Blocked<'a> = &'a dyn Fn(&Path) -> Option<&'static str>;

/// Whether `dir`'s reconstruction is finished and whole: its last replacement settled, its report read, its splats read back to
/// the end. Only then may its recording go.
pub fn result_opens(dir: &Path) -> bool {
    if !cleanup::has_view(dir) || !reconstruction::settle_replacing(&reconstruction::result_dir(dir)) {
        return false;
    }
    if reconstruction::read_report(dir).is_none() {
        return false;
    }
    orbiters_reconstruct::ply::read(&reconstruction::result_dir(dir).join(reconstruction::PLY_FILE)).is_ok_and(|g| g.len() > 0)
}

/// What [`cleanup::drop_recording`] frees of `dir` (its keyframes, depth frames and leftover runs).
pub fn recording_bytes(dir: &Path) -> u64 {
    cleanup::capture_files(dir).iter().filter(|e| matches!(e.part, Part::Keyframes | Part::Depth | Part::Leftovers)).map(|e| e.bytes).sum()
}

/// Whether the capture `dir` qualifies (see the module's rules); `shared_pending`: a share of it is under way or failed.
pub fn qualifies(dir: &Path, blocked: Blocked<'_>, shared_pending: bool) -> bool {
    !shared_pending && blocked(dir).is_none() && !cleanup::trimmed(dir) && recording_bytes(dir) > 0 && result_opens(dir)
}

/// The captures of `sessions` (folders of the library) that qualify, with what each frees.
pub fn captures(sessions: &[(PathBuf, String)], blocked: Blocked<'_>, shared_pending: &dyn Fn(&Path) -> bool) -> Vec<Capture> {
    sessions
        .iter()
        .filter(|(dir, _)| qualifies(dir, blocked, shared_pending(dir)))
        .map(|(dir, title)| Capture { dir: dir.clone(), title: title.clone(), bytes: recording_bytes(dir), kept: dir.join(KEEP_FILE).is_file(), made_at: 0 })
        .collect()
}

/// Frees the recordings of `list` that still qualify and are not kept, one after the other: (freed, left alone).
pub fn clean_captures(list: &[Capture], blocked: Blocked<'_>, shared_pending: &dyn Fn(&Path) -> bool) -> (u64, usize) {
    let (mut freed, mut left) = (0, 0);
    for c in list {
        if c.kept || c.dir.join(KEEP_FILE).is_file() {
            continue;
        }
        if !qualifies(&c.dir, blocked, shared_pending(&c.dir)) {
            left += 1;
            continue;
        }
        match cleanup::drop_recording(&c.dir, &mut |_| {}) {
            Ok(bytes) => freed += bytes,
            Err(_) => left += 1,
        }
    }
    (freed, left)
}


/// The checklist's rows as measured: VRChat's parts found in its folder (`vrchat`: their sizes; none without VRChat's folder),
/// the recordings (what the captures not kept free), and Orbiters' own parts (`parts`: id, name, cost, size).
pub fn rows_of(vrchat: Option<&[(Kind, u64)]>, captures: &[Capture], parts: &[(&str, &str, &str, u64)]) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(sizes) = vrchat {
        for (id, kind, title, cost, default_on) in VRCHAT_ROWS {
            // A part VRChat's folder does not have is not offered (its downloads always are).
            let found: Vec<u64> = sizes.iter().filter(|(k, _)| *k == kind).map(|(_, b)| *b).collect();
            if found.is_empty() && kind != Kind::WorldsAndAvatars {
                continue;
            }
            rows.push(Row { id: id.into(), title: title.into(), cost: cost.into(), bytes: found.iter().sum(), default_on, vrchat: true, outcome: None });
        }
    }
    let recordings = captures.iter().filter(|c| !c.kept).map(|c| c.bytes).sum();
    rows.push(Row { id: RECORDINGS.into(), title: RECORDINGS_TITLE.into(), cost: RECORDINGS_COST.into(), bytes: recordings, default_on: true, vrchat: false, outcome: None });
    for (id, title, cost, bytes) in parts {
        rows.push(Row { id: (*id).into(), title: (*title).into(), cost: (*cost).into(), bytes: *bytes, default_on: false, vrchat: false, outcome: None });
    }
    rows
}

/// What cleaning the rows needs of the service (fakes in tests).
pub trait Doers {
    /// VRChat runs now.
    fn vrchat_runs(&mut self) -> bool;
    /// Cleans VRChat's part `kind` as the measure shown planned it; none when that plan is no longer the one shown.
    fn vrchat(&mut self, kind: Kind) -> Option<Cleaned>;
    /// Frees the recordings of `chosen` that still qualify: (freed, left alone).
    fn recordings(&mut self, chosen: &[Capture]) -> (u64, usize);
    /// Empties Orbiters' part `id`: (freed, could not go); none for a part not registered.
    fn part(&mut self, id: &str) -> Option<(u64, u64)>;
}

fn freed_said(freed: u64) -> String {
    orbiters_i18n::fill(tr(DONE), &[("size", &super::vrchat_cache::bytes_said(freed))])
}

/// Cleans what `choice` ticks of the rows `shown` measured, at `now`, in their order: each row's outcome, by its id.
pub fn clean_choice(shown: &Status, choice: &Choice, now: i64, d: &mut dyn Doers) -> Vec<(String, Outcome)> {
    let mut out = Vec::new();
    for row in shown.rows.iter().filter(|r| choice.ticked.contains(&r.id)) {
        let outcome = if let Some((_, kind, ..)) = VRCHAT_ROWS.iter().find(|r| r.0 == row.id) {
            if d.vrchat_runs() {
                Outcome { freed: 0, said: tr(RUNNING).into(), whole: false }
            } else {
                match d.vrchat(*kind) {
                    None => Outcome { freed: 0, said: tr(super::vrchat_cache::CHANGED).into(), whole: false },
                    Some(c) if c.stopped => Outcome { freed: c.freed, said: orbiters_i18n::fill(tr(super::vrchat_cache::STOPPED), &[("size", &super::vrchat_cache::bytes_said(c.freed))]), whole: false },
                    Some(c) if c.changed => Outcome { freed: c.freed, said: tr(super::vrchat_cache::CHANGED).into(), whole: false },
                    Some(c) if c.failed > 0 => Outcome {
                        freed: c.freed,
                        said: orbiters_i18n::fill(tr(super::vrchat_cache::PARTLY), &[("size", &super::vrchat_cache::bytes_said(c.freed)), ("count", &c.failed)]),
                        whole: false,
                    },
                    Some(c) => Outcome { freed: c.freed, said: freed_said(c.freed), whole: true },
                }
            }
        } else if row.id == RECORDINGS {
            let chosen: Vec<Capture> = shown.chosen_captures(choice, now).cloned().collect();
            if chosen.is_empty() {
                Outcome { freed: 0, said: tr(NO_CAPTURE).into(), whole: true }
            } else {
                let (freed, left) = d.recordings(&chosen);
                let said = if left == 0 {
                    freed_said(freed)
                } else {
                    orbiters_i18n::fill(tr(DONE_SOME), &[("size", &super::vrchat_cache::bytes_said(freed)), ("count", &left), ("why", &tr(CHANGED))])
                };
                Outcome { freed, said, whole: left == 0 }
            }
        } else {
            match d.part(&row.id) {
                Some((freed, failed)) => Outcome { freed, said: super::cleanable::said(freed, failed), whole: failed == 0 },
                None => continue,
            }
        };
        out.push((row.id.clone(), outcome));
    }
    out
}

/// The whole clean in one line.
pub fn summary(outcomes: &[(String, Outcome)]) -> String {
    if outcomes.is_empty() {
        return tr(NOTHING_CHOSEN).into();
    }
    let freed = super::vrchat_cache::bytes_said(outcomes.iter().map(|(_, o)| o.freed).sum());
    let text = if outcomes.iter().all(|(_, o)| o.whole) { tr(ALL_FREED) } else { tr(SOME_LEFT) };
    orbiters_i18n::fill(text, &[("size", &freed)])
}

/// The service's own [`Doers`].
struct Service<'a> {
    ctl: &'a Shared,
    plan: Option<super::vrchat_cache::Plan>,
}

impl Doers for Service<'_> {
    fn vrchat_runs(&mut self) -> bool {
        super::vrchat_cache::vrchat_runs_now()
    }

    fn vrchat(&mut self, kind: Kind) -> Option<Cleaned> {
        let plan = self.plan.as_ref()?;
        let part = super::vrchat_cache::Plan { id: plan.id, roots: plan.roots.iter().filter(|r| r.kind == kind).cloned().collect() };
        Some(super::vrchat_cache::clean(&part, &mut super::vrchat_cache::vrchat_runs_now))
    }

    fn recordings(&mut self, chosen: &[Capture]) -> (u64, usize) {
        let ctl = self.ctl;
        let out = clean_captures(chosen, &|d: &Path| ctl.cleanup_blocked(d), &|d: &Path| ctl.share_pending(d));
        ctl.bump_library();
        out
    }

    fn part(&mut self, id: &str) -> Option<(u64, u64)> {
        let part = super::cleanable::PARTS.iter().find(|p| p.id() == id)?;
        Some(part.empty(self.ctl))
    }
}

/// When a session was made (its manifest's `created_utc`), in Unix seconds; 0 when it does not say.
fn made_at(created_utc: &str) -> i64 {
    time::OffsetDateTime::parse(created_utc, &time::format_description::well_known::Rfc3339).map_or(0, |t| t.unix_timestamp())
}

impl Controller {
    /// The library's sessions: their folders, names and when they were made.
    fn quick_clean_sessions(&self) -> Vec<(PathBuf, String, i64)> {
        super::list_sessions(&self.settings().sessions_dir)
            .into_iter()
            .map(|s| {
                let title = s.manifest.world.as_ref().and_then(|w| w.name.clone()).unwrap_or_else(|| s.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                (s.dir, title, made_at(&s.manifest.created_utc))
            })
            .collect()
    }

    /// Whether a share of `dir` is under way or failed (a retry would want it as it is).
    fn share_pending(&self, dir: &Path) -> bool {
        let key = dir.to_string_lossy();
        self.view().capture_shares.iter().any(|j| j.key == key && matches!(j.outcome, None | Some(super::shares::Outcome::Failed { .. })))
    }

    /// Home's Quick clean: measures, cleans what the person ticked of a measure (its confirming press), or keeps a capture.
    pub fn quick_clean(self: &Shared, ask: Ask) {
        if let Ask::Keep { dir, keep } = &ask {
            let marker = dir.join(KEEP_FILE);
            let root = self.settings().sessions_dir;
            if dir.parent() == Some(root.as_path()) && dir.is_dir() {
                let _ = if *keep { std::fs::write(&marker, b"") } else { std::fs::remove_file(&marker) };
                self.update(|s| {
                    if let Some(c) = s.quick_clean.captures.iter_mut().find(|c| &c.dir == dir) {
                        c.kept = *keep;
                    }
                    let recordings: u64 = s.quick_clean.captures.iter().filter(|c| !c.kept).map(|c| c.bytes).sum();
                    if let Some(r) = s.quick_clean.rows.iter_mut().find(|r| r.id == RECORDINGS) {
                        r.bytes = recordings;
                    }
                });
            }
            return;
        }
        let busy = self.update(|s| {
            let busy = matches!(s.quick_clean.state, State::Measuring | State::Cleaning);
            if !busy {
                s.quick_clean.state = if matches!(ask, Ask::Clean { .. }) { State::Cleaning } else { State::Measuring };
                s.quick_clean.said = None;
                s.quick_clean.cleaned = false;
                for r in &mut s.quick_clean.rows {
                    r.outcome = None;
                }
            }
            busy
        });
        if busy {
            return;
        }
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("quick-clean".into()).spawn(move || {
            let blocked = |d: &Path| ctl.cleanup_blocked(d);
            let shared = |d: &Path| ctl.share_pending(d);
            let mut outcomes: Vec<(String, Outcome)> = Vec::new();
            let mut said = None;
            if let Ask::Clean { plan, choice } = ask {
                let shown = ctl.view().quick_clean.clone();
                let plan = (shown.cache_plan == plan).then(|| Controller::vrchat_cache_plan(plan)).flatten();
                let now = time::OffsetDateTime::now_utc().unix_timestamp();
                outcomes = clean_choice(&shown, &choice, now, &mut Service { ctl: &ctl, plan });
                said = Some(summary(&outcomes));
            }
            // Measured (again, after a clean): VRChat's parts, the captures, Orbiters' own.
            let (vrchat, cache_plan, running) = match orbiters_core::paths::vrchat_log_dir() {
                Some(data) => {
                    let (sizes, plan, _) = super::vrchat_cache::measure_every_into_plan(&data);
                    (Some(sizes), plan, super::vrchat_cache::vrchat_runs_now())
                }
                None => (None, 0, false),
            };
            let listed = ctl.quick_clean_sessions();
            let sessions: Vec<(PathBuf, String)> = listed.iter().map(|(d, t, _)| (d.clone(), t.clone())).collect();
            let made: std::collections::HashMap<&PathBuf, i64> = listed.iter().map(|(d, _, m)| (d, *m)).collect();
            let mut captures = captures(&sessions, &blocked, &shared);
            for c in &mut captures {
                c.made_at = made.get(&c.dir).copied().unwrap_or(0);
            }
            let parts: Vec<(&str, &str, &str, u64)> = super::cleanable::PARTS.iter().map(|p| (p.id(), p.title(), p.cost(), p.measure(&*ctl))).collect();
            let mut rows = rows_of(vrchat.as_deref(), &captures, &parts);
            for row in &mut rows {
                row.outcome = outcomes.iter().find(|(id, _)| *id == row.id).map(|(_, o)| o.clone());
            }
            let cleaned = !outcomes.is_empty() && outcomes.iter().all(|(_, o)| o.whole);
            ctl.update(|s| s.quick_clean = Status { state: State::Measured, cache_plan, rows, captures, vrchat_running: running, said, cleaned });
        });
        if let Err(e) = spawned {
            self.update(|s| s.quick_clean.state = State::Unknown);
            Err::<(), _>(e).or_log("a thread could not be started");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::contracts::manifest::{KEYFRAMES_DIR, MANIFEST_FILE};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch() -> Scratch {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("orbiters-quick-clean-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// A session: a manifest, keyframes (its recording), and, when `result`, a finished reconstruction (splats that read back,
    /// a report), else none; `broken`: splats cut short.
    fn session(root: &Path, name: &str, result: bool, broken: bool) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join(KEYFRAMES_DIR)).unwrap();
        std::fs::write(dir.join(MANIFEST_FILE), b"{}").unwrap();
        std::fs::write(dir.join(KEYFRAMES_DIR).join("000001.png"), vec![1u8; 5000]).unwrap();
        std::fs::write(dir.join(orbiters_core::contracts::performance::SKELETON_FILE), b"skeleton").unwrap();
        if result {
            let out = reconstruction::result_dir(&dir);
            std::fs::create_dir_all(&out).unwrap();
            let mut g = orbiters_reconstruct::gaussians::Gaussians::default();
            g.push([0.0, 0.0, 1.0], [-3.0; 3], [1.0, 0.0, 0.0, 0.0], 1.0, [0.5; 3]);
            orbiters_reconstruct::ply::write(&out.join(reconstruction::PLY_FILE), &g).unwrap();
            if broken {
                let ply = out.join(reconstruction::PLY_FILE);
                let bytes = std::fs::read(&ply).unwrap();
                std::fs::write(&ply, &bytes[..bytes.len() - 10]).unwrap();
            }
            std::fs::write(out.join(reconstruction::REPORT_FILE), serde_json::to_vec(&reconstruction::Report::default()).unwrap()).unwrap();
        }
        dir
    }

    fn never(_: &Path) -> Option<&'static str> {
        None
    }

    fn no_share(_: &Path) -> bool {
        false
    }

    /// Only a capture reconstructed whole, idle, not shared-in-progress and not kept qualifies; its recording goes and its 3D view,
    /// its skeleton band and its manifest stay; every other state is left as it was.
    #[test]
    fn only_reconstructed_idle_captures_lose_their_recording() {
        let s = scratch();
        let done = session(&s.0, "done", true, false);
        let none = session(&s.0, "not-reconstructed", false, false);
        let broken = session(&s.0, "broken-result", true, true);
        let queued = session(&s.0, "queued", true, false);
        let sharing = session(&s.0, "sharing", true, false);
        let kept = session(&s.0, "kept", true, false);
        std::fs::write(kept.join(KEEP_FILE), b"").unwrap();
        let all: Vec<(PathBuf, String)> = [&done, &none, &broken, &queued, &sharing, &kept].iter().map(|d| ((*d).clone(), d.file_name().unwrap().to_string_lossy().into_owned())).collect();
        let blocked = |d: &Path| (d == queued.as_path()).then_some("it waits to be reconstructed");
        let shared = |d: &Path| d == sharing.as_path();
        let list = captures(&all, &blocked, &shared);
        let names: Vec<(&str, bool)> = list.iter().map(|c| (c.title.as_str(), c.kept)).collect();
        assert_eq!(names, [("done", false), ("kept", true)], "only reconstructed, whole and idle captures; kept ones listed as kept");
        assert!(list[0].bytes >= 5000);
        let (freed, left) = clean_captures(&list, &blocked, &shared);
        assert!(freed >= 5000 && left == 0, "{freed} {left}");
        assert!(!done.join(KEYFRAMES_DIR).exists(), "its recording went");
        assert!(cleanup::has_view(&done) && done.join(orbiters_core::contracts::performance::SKELETON_FILE).is_file() && done.join(MANIFEST_FILE).is_file(), "its view and its streams stay");
        for untouched in [&none, &broken, &queued, &sharing, &kept] {
            assert!(untouched.join(KEYFRAMES_DIR).join("000001.png").is_file(), "{} left alone", untouched.display());
        }
    }

    /// A capture that came to be reconstructed again, shared or kept between the measure and the press is left alone then.
    #[test]
    fn what_changed_since_the_measure_is_left_alone() {
        let s = scratch();
        let a = session(&s.0, "a", true, false);
        let b = session(&s.0, "b", true, false);
        let list = captures(&[(a.clone(), "a".into()), (b.clone(), "b".into())], &never, &no_share);
        assert_eq!(list.len(), 2);
        std::fs::write(b.join(KEEP_FILE), b"").unwrap();
        let blocked = |d: &Path| (d == a.as_path()).then_some("it is being reconstructed");
        let (_, left) = clean_captures(&list, &blocked, &no_share);
        assert_eq!(left, 1);
        assert!(a.join(KEYFRAMES_DIR).join("000001.png").is_file() && b.join(KEYFRAMES_DIR).join("000001.png").is_file());
    }

    #[test]
    fn a_result_cut_short_does_not_open() {
        let s = scratch();
        assert!(result_opens(&session(&s.0, "ok", true, false)));
        assert!(!result_opens(&session(&s.0, "cut", true, true)));
        assert!(!result_opens(&session(&s.0, "none", false, false)));
    }

    /// A fake service: VRChat running or not, each VRChat part's result, recordings removed for real (temp folders), parts that
    /// free or fail; it notes what it was asked.
    #[derive(Default)]
    struct Fake {
        running: bool,
        plan_gone: bool,
        vrchat_failed: usize,
        asked: Vec<String>,
        part_fails: bool,
    }

    impl Doers for Fake {
        fn vrchat_runs(&mut self) -> bool {
            self.running
        }
        fn vrchat(&mut self, kind: Kind) -> Option<Cleaned> {
            self.asked.push(format!("vrchat {kind:?}"));
            (!self.plan_gone).then(|| Cleaned { freed: 1_000, failed: self.vrchat_failed, ..Default::default() })
        }
        fn recordings(&mut self, chosen: &[Capture]) -> (u64, usize) {
            self.asked.push(format!("recordings {}", chosen.len()));
            clean_captures(chosen, &never, &no_share)
        }
        fn part(&mut self, id: &str) -> Option<(u64, u64)> {
            self.asked.push(format!("part {id}"));
            Some(if self.part_fails { (10, 2) } else { (10, 0) })
        }
    }

    fn rows(captures: &[Capture]) -> Vec<Row> {
        let sizes = [(Kind::WorldsAndAvatars, 1_000), (Kind::Pictures, 300), (Kind::Web, 200)];
        rows_of(Some(&sizes), captures, &[("old-logs", "Logs", "Notes", 10)])
    }

    /// The rows: VRChat's three parts, the recordings, Orbiters' own; VRChat's downloads and the recordings ticked by default;
    /// without VRChat's folder its rows are not offered, and a part its folder lacks neither (its downloads always are).
    #[test]
    fn the_checklist_has_a_row_for_each_part() {
        let ids = |rows: Vec<Row>| rows.into_iter().map(|r| (r.id, r.default_on)).collect::<Vec<_>>();
        assert_eq!(
            ids(rows(&[])),
            [("vrchat-downloads".to_string(), true), ("vrchat-images".into(), false), ("vrchat-web".into(), false), (RECORDINGS.into(), true), ("old-logs".into(), false)]
        );
        assert_eq!(ids(rows_of(None, &[], &[])), [(RECORDINGS.to_string(), true)]);
        assert_eq!(ids(rows_of(Some(&[]), &[], &[])).len(), 2, "VRChat's downloads row even when empty, not its other parts");
        for r in rows(&[]) {
            assert!(!r.title.is_empty() && !r.cost.is_empty(), "{}", r.id);
        }
    }

    /// Nothing ticked: nothing is asked of anything, and it says so.
    #[test]
    fn nothing_ticked_cleans_nothing() {
        let shown = Status { rows: rows(&[]), ..Default::default() };
        let mut fake = Fake::default();
        let out = clean_choice(&shown, &Choice::default(), 0, &mut fake);
        assert!(out.is_empty() && fake.asked.is_empty());
        assert_eq!(summary(&out), "Nothing was chosen.");
    }

    /// While VRChat runs its rows are left, each saying why; the others still go.
    #[test]
    fn vrchat_running_leaves_its_rows_and_cleans_the_rest() {
        let shown = Status { rows: rows(&[]), ..Default::default() };
        let mut fake = Fake { running: true, ..Default::default() };
        let choice = Choice { ticked: vec!["vrchat-downloads".into(), "vrchat-web".into(), "old-logs".into()], age_days: 0 };
        let out = clean_choice(&shown, &choice, 0, &mut fake);
        assert_eq!(fake.asked, ["part old-logs"]);
        assert_eq!(out.len(), 3);
        for (id, o) in &out[..2] {
            assert!(!o.whole && o.freed == 0 && o.said.contains("VRChat is running"), "{id}: {o:?}");
        }
        assert!(out[2].1.whole && out[2].1.freed == 10);
        assert!(summary(&out).contains("some rows left"));
    }

    /// Only the VRChat parts ticked are cleaned, each on its own; a part that fails mid-way says what it freed and what it left,
    /// and a plan no longer the one shown cleans nothing.
    #[test]
    fn each_vrchat_part_is_cleaned_on_its_own() {
        let shown = Status { rows: rows(&[]), ..Default::default() };
        let choice = Choice { ticked: vec!["vrchat-images".into(), "old-logs".into()], age_days: 0 };
        let mut fake = Fake { vrchat_failed: 3, part_fails: true, ..Default::default() };
        let out = clean_choice(&shown, &choice, 0, &mut fake);
        assert_eq!(fake.asked, ["vrchat Pictures", "part old-logs"]);
        assert!(!out[0].1.whole && out[0].1.said.contains("3 files could not be removed"), "{:?}", out[0]);
        assert!(!out[1].1.whole && out[1].1.said.contains("2 could not be removed"), "{:?}", out[1]);
        let mut gone = Fake { plan_gone: true, ..Default::default() };
        let out = clean_choice(&shown, &Choice { ticked: vec!["vrchat-downloads".into()], age_days: 0 }, 0, &mut gone);
        assert!(out[0].1.freed == 0 && !out[0].1.whole);
        let mut fine = Fake::default();
        let out = clean_choice(&shown, &Choice { ticked: vec!["vrchat-downloads".into()], age_days: 0 }, 0, &mut fine);
        assert!(out[0].1.whole && out[0].1.freed == 1_000 && summary(&out) == "1 KB freed in all.", "{out:?}");
    }

    /// The recordings: only the captures ticked (not kept) and old enough go, for real, on temp folders.
    #[test]
    fn the_recordings_go_by_choice_and_age() {
        let s = scratch();
        let now = 100 * 86_400;
        let old = session(&s.0, "old", true, false);
        let recent = session(&s.0, "recent", true, false);
        let kept = session(&s.0, "kept", true, false);
        std::fs::write(kept.join(KEEP_FILE), b"").unwrap();
        let mut list = captures(&[(old.clone(), "old".into()), (recent.clone(), "recent".into()), (kept.clone(), "kept".into())], &never, &no_share);
        for c in &mut list {
            c.made_at = now - if c.title == "recent" { 2 } else { 40 } * 86_400;
        }
        let shown = Status { rows: rows(&list), captures: list, ..Default::default() };
        let mut fake = Fake::default();
        let out = clean_choice(&shown, &Choice { ticked: vec![RECORDINGS.into()], age_days: 30 }, now, &mut fake);
        assert_eq!(fake.asked, ["recordings 1"]);
        assert!(out[0].1.whole && out[0].1.freed >= 5_000, "{out:?}");
        assert!(!old.join(orbiters_core::contracts::manifest::KEYFRAMES_DIR).exists(), "the old one's recording went");
        for left in [&recent, &kept] {
            assert!(left.join(orbiters_core::contracts::manifest::KEYFRAMES_DIR).join("000001.png").is_file(), "{} stays", left.display());
        }
        // Nothing old enough: said, nothing removed.
        let mut none = Fake::default();
        let out = clean_choice(&shown, &Choice { ticked: vec![RECORDINGS.into()], age_days: 90 }, now, &mut none);
        assert!(none.asked.is_empty() && out[0].1.said == "No capture to free with this choice.");
    }

    #[test]
    fn a_session_s_date_is_read() {
        assert_eq!(made_at("2026-12-01T10:00:00Z"), 1_796_119_200);
        assert_eq!(made_at("not a date"), 0);
    }
}
