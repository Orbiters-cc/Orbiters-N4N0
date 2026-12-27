//! The 3D captures of Orbiters whose 3D view is on this computer: opened once, its file stays in Documents › Orbiters ›
//! Shared captures, and its card is live as one made here is ([`super::live`]). Which are here is looked at on a worker
//! when the library changes, as it does when such a download ends.

use super::live::Source;
use super::Job;
use crate::controller::shares;
use orbiters_core::shares::{Item, Kind};
use orbiters_core::account::Server;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// By the capture's number on Orbiters: its newest file here, and when that came.
type Files = HashMap<u64, (PathBuf, SystemTime)>;

#[derive(Default)]
pub(super) struct Fetched {
    asked: Option<(u64, Server)>,
    job: Job<Files>,
    files: Files,
}

impl Fetched {
    pub(super) fn follow(&mut self, ctx: &egui::Context, library: u64, server: Server) {
        if let Some(files) = self.job.take() {
            self.files = files;
        }
        let want = Some((library, server));
        if self.asked != want && !self.job.running() {
            if self.asked.is_some_and(|a| a.1 != server) {
                self.files.clear();
            }
            self.asked = want;
            self.job = Job::spawn(ctx, move || files_in(&shares::fetched_dir(server)));
        }
    }

    /// What its card is drawn live from, and which file that is; none while it was not opened here, or when its owner put
    /// other files in its place since.
    pub(super) fn of(&self, item: &Item, shape: f32) -> Option<(Source, String)> {
        let capture = item.capture.as_ref().filter(|_| item.kind == Kind::Capture)?;
        let (file, came) = self.files.get(&item.id)?;
        let came = came.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        if capture.revised_at.as_deref().is_some_and(|at| shares::unix(at) > came.as_secs()) {
            return None;
        }
        let (eye, forward) = crate::pages::splats::shared_start(&capture.view);
        Some((Source::Fetched { file: file.clone(), eye, forward, shape }, format!("{} {}", came.as_nanos(), capture.revision())))
    }
}

/// The files of `dir` named as a download is (`capture-<number>-<its own word>.splat`), whole ones only: one still coming
/// has another ending.
fn files_in(dir: &Path) -> Files {
    let mut files = Files::new();
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name();
        let Some(rest) = name.to_str().and_then(|n| n.strip_suffix(".splat")?.strip_prefix(Kind::Capture.path())?.strip_prefix('-')) else { continue };
        let Some(id) = rest.split('-').next().and_then(|id| id.parse().ok()) else { continue };
        let Ok(came) = f.metadata().and_then(|m| m.modified()) else { continue };
        if files.get(&id).is_none_or(|(_, last)| *last < came) {
            files.insert(id, (f.path(), came));
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The newest whole file of a capture is its card's; not one still coming, a picture's, nor one of the files its owner
    /// replaced since.
    #[test]
    fn a_shared_capture_is_live_from_its_newest_whole_file() {
        let dir = std::env::temp_dir().join(format!("orbiters-fetched-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |name: &str, at: u64| {
            let p = dir.join(name);
            std::fs::write(&p, b"x").unwrap();
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(at)).unwrap();
            p
        };
        put("capture-7-aaa.splat", 1_000);
        let newest = put("capture-7-bbb.splat", 2_000);
        put("capture-7-ccc.download", 3_000);
        put("capture-8-ccc.download", 3_000);
        put("picture-9-ddd.webp", 3_000);
        let here = Fetched { files: files_in(&dir), ..Default::default() };
        let item = |id: u64, revised: Option<u64>| {
            let view = serde_json::json!({ "position": [1.0, 1.5, 2.0], "target": [1.0, 1.5, 0.0] });
            let capture = orbiters_core::shares::Capture { splat_count: 1, preview_url: String::new(), sky_url: None, picture_url: None, view, vrchat_slot: None, revision: 1, revised_at: revised.map(shares::iso) };
            Item { kind: Kind::Capture, id, capture: Some(capture), ..Default::default() }
        };
        let (source, _) = here.of(&item(7, Some(1_500)), 1.5).unwrap();
        // The website's coordinates, the other way round in depth than the app's.
        assert_eq!(source, Source::Fetched { file: newest, eye: [1.0, 1.5, -2.0], forward: [0.0, 0.0, 1.0], shape: 1.5 });
        assert!(here.of(&item(7, Some(2_500)), 1.5).is_none(), "its owner replaced it since");
        assert!(here.of(&item(8, None), 1.5).is_none() && here.of(&item(9, None), 1.5).is_none());
        std::fs::remove_dir_all(dir).ok();
    }
}
