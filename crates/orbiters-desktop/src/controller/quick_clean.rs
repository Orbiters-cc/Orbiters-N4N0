//! Quick clean (batch 1201 C round 4, Enzo: "a 'quick clean' that will clean the world and avatar caches from vrchat and all the 3D
//! capture data for those who have already been reconstructed in 3D").
//!
//! Two parts, both measured and shown before the one confirming press:
//! - VRChat's worlds and avatars cache, through `vrchat_cache` (its measured plan, identity-checked, never while VRChat runs);
//! - the recordings of 3D captures already reconstructed, through `orbiters_core::cleanup::drop_recording`: their keyframes, depth
//!   frames and leftover runs, what only reconstructing again reads. What viewing, sharing, re-sharing and editing read stays: the
//!   3D view (splats, report, preview, sky, recorded cameras, thumbnail), the avatar's streams (the skeleton band gives a share its
//!   ground and eye height) and the video. Such a capture can no longer be reconstructed again (the confirmation says it).
//!
//! A capture qualifies only when all of this holds, looked at when measured and again right before its turn: its folder is a
//! session of the library; its reconstruction is finished and whole (its last replacement settled, its report read, its splats read
//! back to the end); it still has a recording to free; it is not being recorded, reconstructed or waiting to be; no share of it is
//! under way or failed (a retry would want it as it is); and the person has not kept it ([`KEEP_FILE`], the details' Keep).

use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::cleanup::{self, Part};
use orbiters_core::reconstruction;
use orbiters_i18n::{mark, tr};
use std::path::{Path, PathBuf};

/// A capture whose recording the person keeps: Quick clean leaves it.
pub const KEEP_FILE: &str = "keep-recording";

/// What the state carries of it, and what a surface asks: below the service (`layers`), the same here.
pub use crate::parts::quick_clean::{Ask, Capture, State, Status};

pub const DONE: &str = mark("{size} freed.");
pub const DONE_SOME: &str = mark("{size} freed; {count} left as they were ({why}).");
pub const CHANGED: &str = mark("they changed since they were measured");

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
        .map(|(dir, title)| Capture { dir: dir.clone(), title: title.clone(), bytes: recording_bytes(dir), kept: dir.join(KEEP_FILE).is_file() })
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

impl Controller {
    /// The library's sessions, with their names.
    fn quick_clean_sessions(&self) -> Vec<(PathBuf, String)> {
        super::list_sessions(&self.settings().sessions_dir)
            .into_iter()
            .map(|s| {
                let title = s.manifest.world.as_ref().and_then(|w| w.name.clone()).unwrap_or_else(|| s.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                (s.dir, title)
            })
            .collect()
    }

    /// Whether a share of `dir` is under way or failed (a retry would want it as it is).
    fn share_pending(&self, dir: &Path) -> bool {
        let key = dir.to_string_lossy();
        self.view().capture_shares.iter().any(|j| j.key == key && matches!(j.outcome, None | Some(super::shares::Outcome::Failed { .. })))
    }

    /// Home's or All tools' Quick clean: measures, cleans what a measure showed (the person's second press), or keeps a capture.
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
                });
            }
            return;
        }
        if let Ask::EmptyPart { id } = &ask {
            let id = id.clone();
            let free = self.update(|s| match s.quick_clean.parts.iter_mut().find(|p| p.id == id) {
                Some(p) if !p.busy => {
                    p.busy = true;
                    p.said = None;
                    true
                }
                _ => false,
            });
            if !free {
                return;
            }
            let ctl = self.clone();
            let asked = id.clone();
            let spawned = std::thread::Builder::new().name("empty-cache".into()).spawn(move || {
                let row = super::cleanable::empty(super::cleanable::PARTS, &*ctl, &asked);
                ctl.update(|s| {
                    if let Some(p) = s.quick_clean.parts.iter_mut().find(|p| p.id == asked) {
                        match row {
                            Some(row) => *p = row,
                            None => p.busy = false,
                        }
                    }
                });
            });
            if let Err(e) = spawned {
                self.update(|s| s.quick_clean.parts.iter_mut().filter(|p| p.id == id).for_each(|p| p.busy = false));
                Err::<(), _>(e).or_log("a thread could not be started");
            }
            return;
        }
        let busy = self.update(|s| {
            let busy = matches!(s.quick_clean.state, State::Measuring | State::Cleaning);
            if !busy {
                s.quick_clean.state = if matches!(ask, Ask::Clean { .. }) { State::Cleaning } else { State::Measuring };
                s.quick_clean.said = None;
                s.quick_clean.cleaned = false;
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
            let mut said = None;
            let mut cleaned = false;
            if let Ask::Clean { plan } = ask {
                let shown = ctl.view().quick_clean.clone();
                let mut freed = 0;
                let mut left = 0;
                // VRChat's part: the measured plan, re-checked, never beside a running VRChat.
                if shown.cache_plan == plan {
                    if let Some(p) = Controller::vrchat_cache_plan(plan) {
                        let r = super::vrchat_cache::clean(&p, &mut super::vrchat_cache::vrchat_runs_now);
                        freed += r.freed;
                        left += r.failed + usize::from(r.changed || r.stopped);
                    }
                } else {
                    left += 1;
                }
                let (bytes, alone) = clean_captures(&shown.captures, &blocked, &shared);
                freed += bytes;
                left += alone;
                ctl.bump_library();
                cleaned = left == 0;
                said = Some(if left == 0 {
                    orbiters_i18n::fill(tr(DONE), &[("size", &super::vrchat_cache::bytes_said(freed))])
                } else {
                    orbiters_i18n::fill(tr(DONE_SOME), &[("size", &super::vrchat_cache::bytes_said(freed)), ("count", &left), ("why", &tr(CHANGED))])
                });
            }
            // Measured (again, after a clean): the cache, the captures.
            let (cache_bytes, cache_plan, running) = match orbiters_core::paths::vrchat_log_dir() {
                Some(data) => {
                    let (sizes, plan, _) = super::vrchat_cache::measure_into_plan(&data);
                    (sizes.iter().map(|s| s.1).sum(), plan, super::vrchat_cache::vrchat_runs_now())
                }
                None => (0, 0, false),
            };
            let captures = captures(&ctl.quick_clean_sessions(), &blocked, &shared);
            let parts = super::cleanable::measure(super::cleanable::PARTS, &*ctl);
            ctl.update(|s| {
                // A part being emptied keeps its row: its own press answers it.
                let parts = parts.into_iter().map(|p| s.quick_clean.parts.iter().find(|o| o.id == p.id && o.busy).cloned().unwrap_or(p)).collect();
                s.quick_clean = Status { state: State::Measured, cache_bytes, cache_plan, captures, vrchat_running: running, said, cleaned, parts };
            });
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
}
