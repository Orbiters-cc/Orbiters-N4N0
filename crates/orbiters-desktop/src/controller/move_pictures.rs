//! Moving VRChat's pictures (batch 1201 C round 4, Enzo: "a button 'move vrc pics..' where the user will be able to move it either
//! to one of the folders selected in the photo & captures tab picture folders or another folder. I don't want it to be possible to
//! delete vrchat pictures from this feature").
//!
//! A move that can never lose a picture: on the same disk, one rename that refuses to replace anything; elsewhere, a copy to a
//! temporary name, flushed, its size and SHA-256 compared with the original's, then given its name (again never replacing), and
//! only then the original removed. A name already taken keeps both ("name (2).png"); VRChat's year-month folders stay. A picture
//! written in the last [`SETTLE`] (VRChat may be saving it) waits for the next move. Before each copy the destination's free
//! space is looked at: a full disk stops the move with every original still in place. A journal beside the settings names the
//! picture in flight: after a crash, a half-made copy is removed (its original never went) and the move goes on from there.
//! Nothing here deletes a picture that is not already safe at its new place.

use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How recent a picture must not be to move (VRChat writing it).
pub const SETTLE: Duration = Duration::from_secs(15);
/// What stays free on the destination after a copy.
const MARGIN: u64 = 64 << 20;
const TEMP_SUFFIX: &str = ".orbiters-moving";

/// What the state carries of it: below the service (`layers`), the same here.
pub use crate::parts::move_pictures::{State, Status};

pub const MOVED: &str = mark("{count} pictures moved to {folder}.");
pub const MOVED_SOME: &str = mark("{count} pictures moved to {folder}; {left} stay where they were ({why}).");
pub const FULL: &str = mark("the destination is full");
pub const RECENT: &str = mark("VRChat may still be saving them: move again in a moment");
pub const FAILED: &str = mark("some could not be copied");
pub const INSIDE: &str = mark("The destination is inside VRChat's picture folder: choose another folder.");
pub const NO_SOURCE: &str = mark("VRChat's picture folder was not found on this computer.");

/// The journal: the move under way, and the picture in flight.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    pub source: PathBuf,
    pub destination: PathBuf,
    /// The original, its temporary copy, its final name.
    pub current: Option<(PathBuf, PathBuf, PathBuf)>,
}

/// What a move came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub moved: u64,
    pub recent: u64,
    pub failed: u64,
    pub full: bool,
}

/// What the computer does for a move (a test stands in for the free space).
pub struct Disk<'a> {
    pub free: &'a dyn Fn(&Path) -> Option<u64>,
    pub now: SystemTime,
    /// A rename is tried first (false: as across disks, the copy path; tests).
    pub rename_first: bool,
}

/// The journal's file.
pub fn journal_file() -> PathBuf {
    orbiters_core::paths::config_dir().join("picture-move.json")
}

/// VRChat's own picture folder: its `picture_output_folder` setting, else `Pictures/VRChat`.
pub fn vrchat_pictures() -> Option<PathBuf> {
    orbiters_core::visited::screenshot_dirs_with(&[]).into_iter().find(|p| p.is_dir())
}

/// Every file under `root` (no link followed), with its path below `root`.
fn files(root: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            let Ok(meta) = path.symlink_metadata() else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() && !path.to_string_lossy().ends_with(TEMP_SUFFIX) {
                if let Ok(rel) = path.strip_prefix(root) {
                    out.push((path.clone(), rel.to_path_buf()));
                }
            }
        }
    }
    out.sort();
    out
}

/// A name under `dir` like `name` that nothing has yet: `name`, else `stem (2).ext`, `stem (3).ext`…
pub fn free_name(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let first = dir.join(name);
    if std::fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let path = Path::new(name);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| std::fs::symlink_metadata(p).is_err()).expect("a free name")
}

/// Renames `from` to `to`, never replacing what `to` holds; fails when it would (or across disks).
fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
        // No MOVEFILE_REPLACE_EXISTING, no MOVEFILE_COPY_ALLOWED: an existing name or another disk fails.
        // SAFETY: two path strings of ours.
        unsafe { MoveFileExW(&HSTRING::from(from.as_os_str()), &HSTRING::from(to.as_os_str()), MOVE_FILE_FLAGS(0)) }.map_err(std::io::Error::other)
    }
    #[cfg(not(windows))]
    {
        // A second name (fails when taken or across disks), then the first goes: never a moment without the file.
        std::fs::hard_link(from, to)?;
        std::fs::remove_file(from)
    }
}

fn sha256(path: &Path) -> std::io::Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().into())
}

fn write_journal(path: &Path, journal: &Journal) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(journal).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, path)
}

/// Finishes what a crash left of `journal`'s picture in flight: a copy not given its name yet goes (its original is still there);
/// a copy given its name whose original is still there is the same file (compared) and the original goes; else nothing.
pub fn settle(journal: &Journal) {
    let Some((original, temp, final_name)) = &journal.current else { return };
    if temp.exists() {
        let _ = std::fs::remove_file(temp);
    }
    if original.exists() && final_name.exists() {
        let same = std::fs::metadata(original).ok().map(|m| m.len()) == std::fs::metadata(final_name).ok().map(|m| m.len()) && sha256(original).ok().is_some() && sha256(original).ok() == sha256(final_name).ok();
        if same {
            let _ = std::fs::remove_file(original);
        }
    }
}

/// Moves every picture of `source` to `destination` (their folders below kept), the journal at `journal_path`; `progress` hears
/// (done, total) after each.
pub fn move_all(source: &Path, destination: &Path, journal_path: &Path, disk: &Disk<'_>, progress: &mut dyn FnMut(u64, u64)) -> Moved {
    let mut out = Moved::default();
    // A crash before: its picture in flight first.
    if let Some(left) = std::fs::read_to_string(journal_path).ok().and_then(|t| serde_json::from_str::<Journal>(&t).ok()) {
        settle(&left);
    }
    let all = files(source);
    let total = all.len() as u64;
    let mut journal = Journal { source: source.to_path_buf(), destination: destination.to_path_buf(), current: None };
    for (i, (original, rel)) in all.into_iter().enumerate() {
        let Ok(meta) = std::fs::metadata(&original) else { continue };
        // Being written now, or just: next time.
        if meta.modified().ok().and_then(|m| disk.now.duration_since(m).ok()).is_none_or(|age| age < SETTLE) {
            out.recent += 1;
            continue;
        }
        let dir = destination.join(rel.parent().unwrap_or(Path::new("")));
        if std::fs::create_dir_all(&dir).is_err() {
            out.failed += 1;
            continue;
        }
        let Some(name) = original.file_name() else { continue };
        let final_name = free_name(&dir, name);
        // The same disk: one rename, nothing copied, nothing replaced.
        if disk.rename_first && rename_no_replace(&original, &final_name).is_ok() {
            out.moved += 1;
            progress(i as u64 + 1, total);
            continue;
        }
        // Another disk: room first.
        if (disk.free)(&dir).is_none_or(|free| free < meta.len() + MARGIN) {
            out.full = true;
            break;
        }
        let temp = dir.join(format!(".{}{TEMP_SUFFIX}", name.to_string_lossy()));
        journal.current = Some((original.clone(), temp.clone(), final_name.clone()));
        if write_journal(journal_path, &journal).is_err() {
            out.failed += 1;
            continue;
        }
        let copied = (|| -> std::io::Result<bool> {
            std::fs::copy(&original, &temp)?;
            std::fs::OpenOptions::new().write(true).open(&temp)?.sync_all()?;
            let same = std::fs::metadata(&temp)?.len() == std::fs::metadata(&original)?.len() && sha256(&temp)? == sha256(&original)?;
            if !same {
                return Ok(false);
            }
            rename_no_replace(&temp, &final_name)?;
            Ok(std::fs::metadata(&final_name)?.len() == meta.len())
        })();
        match copied {
            Ok(true) => {
                // Safe at its new place: only now does the original go.
                if std::fs::remove_file(&original).is_ok() {
                    out.moved += 1;
                } else {
                    out.failed += 1;
                }
            }
            _ => {
                let _ = std::fs::remove_file(&temp);
                out.failed += 1;
            }
        }
        journal.current = None;
        let _ = write_journal(journal_path, &journal);
        progress(i as u64 + 1, total);
    }
    let _ = std::fs::remove_file(journal_path);
    out
}

/// What a move came to, in words.
pub fn said(m: &Moved, folder: &Path) -> String {
    let folder = folder.display().to_string();
    let left = m.recent + m.failed;
    if left == 0 && !m.full {
        return orbiters_i18n::fill(tr(MOVED), &[("count", &m.moved), ("folder", &folder)]);
    }
    let why = if m.full { tr(FULL) } else if m.failed > 0 { tr(FAILED) } else { tr(RECENT) };
    orbiters_i18n::fill(tr(MOVED_SOME), &[("count", &m.moved), ("folder", &folder), ("left", &(if m.full { left.max(1) } else { left })), ("why", &why)])
}

impl Controller {
    /// Whether a move stopped before it finished (its journal is there).
    pub fn pictures_move_unfinished(&self) -> bool {
        journal_file().is_file()
    }

    /// Moves VRChat's pictures to `destination` (a folder of Photos & captures, or one the person picked); a destination not among
    /// the picture folders yet joins them, so the galleries find the pictures at their new place.
    pub fn move_pictures(self: &Shared, destination: PathBuf) {
        let Some(source) = vrchat_pictures() else {
            self.update(|s| s.picture_move = Status { state: State::Over, said: Some(tr(NO_SOURCE).to_string()), ..Default::default() });
            return;
        };
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if canon(&destination).starts_with(canon(&source)) {
            self.update(|s| s.picture_move = Status { state: State::Over, said: Some(tr(INSIDE).to_string()), ..Default::default() });
            return;
        }
        let started = self.update(|s| {
            if s.picture_move.state == State::Moving {
                return false;
            }
            s.picture_move = Status { state: State::Moving, ..Default::default() };
            true
        });
        if !started {
            return;
        }
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("move-pictures".into()).spawn(move || {
            let free = |p: &Path| orbiters_core::disk::free_space(p);
            let disk = Disk { free: &free, now: SystemTime::now(), rename_first: true };
            let mut progress = |done: u64, total: u64| {
                ctl.update(|s| {
                    s.picture_move.done = done;
                    s.picture_move.total = total;
                });
            };
            let moved = move_all(&source, &destination, &journal_file(), &disk, &mut progress);
            let folders = ctl.settings().picture_folders;
            if moved.moved > 0 && !folders.iter().any(|f| canon(f) == canon(&destination)) {
                let mut folders = folders;
                folders.push(destination.clone());
                ctl.patch_settings(&serde_json::json!({ "picture_folders": folders }));
            }
            orbiters_core::log_info!("pictures moved: {:?}", moved); // i18n: not shown (a log's line)
            ctl.update(|s| s.picture_move = Status { state: State::Over, said: Some(said(&moved, &destination)), unfinished: false, ..s.picture_move.clone() });
        });
        if let Err(e) = spawned {
            self.update(|s| s.picture_move.state = State::Idle);
            Err::<(), _>(e).or_log("a thread could not be started");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch() -> Scratch {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("orbiters-move-pictures-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn picture(root: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// A clock an hour on: every picture is settled.
    fn later() -> SystemTime {
        SystemTime::now() + Duration::from_secs(3600)
    }

    fn plenty(_: &Path) -> Option<u64> {
        Some(u64::MAX / 2)
    }

    /// Pictures and their year-month folders move; a name already taken keeps both; nothing replaced; the journal goes.
    #[test]
    fn pictures_move_with_their_folders_and_never_replace() {
        let s = scratch();
        let (src, dst, journal) = (s.0.join("VRChat"), s.0.join("Archive"), s.0.join("picture-move.json"));
        picture(&src, "2026-11/VRChat_a.png", b"aaa");
        picture(&src, "2026-12/VRChat_b.png", b"bbbb");
        picture(&dst, "2026-12/VRChat_b.png", b"older picture of that name");
        let disk = Disk { free: &plenty, now: later(), rename_first: true };
        let m = move_all(&src, &dst, &journal, &disk, &mut |_, _| {});
        assert_eq!((m.moved, m.failed, m.recent, m.full), (2, 0, 0, false));
        assert_eq!(std::fs::read(dst.join("2026-11/VRChat_a.png")).unwrap(), b"aaa");
        assert_eq!(std::fs::read(dst.join("2026-12/VRChat_b.png")).unwrap(), b"older picture of that name", "never replaced");
        assert_eq!(std::fs::read(dst.join("2026-12/VRChat_b (2).png")).unwrap(), b"bbbb", "both kept");
        assert!(files(&src).is_empty() && !journal.exists());
    }

    /// A picture written just now (VRChat saving it) stays for the next move.
    #[test]
    fn a_picture_being_saved_stays() {
        let s = scratch();
        let (src, dst, journal) = (s.0.join("VRChat"), s.0.join("Archive"), s.0.join("j.json"));
        picture(&src, "2026-12/VRChat_new.png", b"just taken");
        let disk = Disk { free: &plenty, now: SystemTime::now(), rename_first: true };
        let m = move_all(&src, &dst, &journal, &disk, &mut |_, _| {});
        assert_eq!((m.moved, m.recent), (0, 1));
        assert!(src.join("2026-12/VRChat_new.png").is_file());
        assert!(said(&m, &dst).contains('1'));
    }

    /// A crash between the copy and the original's removal, or in the middle of the copy: the next move finishes it with
    /// the picture once, never lost.
    #[test]
    fn a_move_cut_short_is_finished_without_losing_a_picture() {
        let s = scratch();
        let (src, dst, journal) = (s.0.join("VRChat"), s.0.join("Archive"), s.0.join("j.json"));
        // Cut during the copy: a half copy under its temporary name, the original still there.
        let original = picture(&src, "2026-12/VRChat_c.png", b"complete picture");
        let temp = picture(&dst, &format!("2026-12/.VRChat_c.png{TEMP_SUFFIX}"), b"compl");
        let final_name = dst.join("2026-12/VRChat_c.png");
        write_journal(&journal, &Journal { source: src.clone(), destination: dst.clone(), current: Some((original.clone(), temp.clone(), final_name.clone())) }).unwrap();
        let disk = Disk { free: &plenty, now: later(), rename_first: true };
        let m = move_all(&src, &dst, &journal, &disk, &mut |_, _| {});
        assert_eq!(m.moved, 1);
        assert_eq!(std::fs::read(&final_name).unwrap(), b"complete picture");
        assert!(!temp.exists() && !original.exists() && !journal.exists());
        // Cut after its new name, before the original went: the same file, the original goes, one picture left.
        let original = picture(&src, "2026-12/VRChat_d.png", b"dddd");
        let placed = picture(&dst, "2026-12/VRChat_d.png", b"dddd");
        write_journal(&journal, &Journal { source: src.clone(), destination: dst.clone(), current: Some((original.clone(), dst.join("2026-12/.x"), placed.clone())) }).unwrap();
        move_all(&src, &dst, &journal, &disk, &mut |_, _| {});
        assert!(!original.exists() && placed.is_file() && !dst.join("2026-12/VRChat_d (2).png").exists());
    }

    /// Across disks: copied, compared, named, then the original goes; a name taken keeps both. A destination without room stops the
    /// move before any copy, every original where it was.
    #[test]
    fn across_disks_a_copy_is_verified_and_a_full_destination_stops() {
        let s = scratch();
        let (src, dst, journal) = (s.0.join("VRChat"), s.0.join("Archive"), s.0.join("j.json"));
        picture(&src, "2026-12/VRChat_f.png", b"ffff");
        picture(&dst, "2026-12/VRChat_f.png", b"someone else's");
        let other_disk = Disk { free: &plenty, now: later(), rename_first: false };
        let m = move_all(&src, &dst, &journal, &other_disk, &mut |_, _| {});
        assert_eq!((m.moved, m.failed), (1, 0));
        assert_eq!(std::fs::read(dst.join("2026-12/VRChat_f (2).png")).unwrap(), b"ffff");
        assert_eq!(std::fs::read(dst.join("2026-12/VRChat_f.png")).unwrap(), b"someone else's");
        assert!(!src.join("2026-12/VRChat_f.png").exists() && !journal.exists());
        assert!(files(&dst).iter().all(|(p, _)| !p.to_string_lossy().ends_with(TEMP_SUFFIX)), "no copy left half made");
        // Full: nothing copied, the originals stay.
        let a = picture(&src, "2026-12/VRChat_g.png", b"gggg");
        let b = picture(&src, "2026-11/VRChat_h.png", b"hhhh");
        let full = |_: &Path| Some(10);
        let full_disk = Disk { free: &full, now: later(), rename_first: false };
        let m = move_all(&src, &dst, &journal, &full_disk, &mut |_, _| {});
        assert!(m.full && m.moved == 0, "{m:?}");
        assert!(a.is_file() && b.is_file());
        assert!(said(&m, &dst).contains(tr(FULL)));
    }

    #[test]
    fn a_free_name_keeps_both() {
        let s = scratch();
        picture(&s.0, "a.png", b"1");
        picture(&s.0, "a (2).png", b"2");
        assert_eq!(free_name(&s.0, std::ffi::OsStr::new("a.png")), s.0.join("a (3).png"));
        assert_eq!(free_name(&s.0, std::ffi::OsStr::new("b.png")), s.0.join("b.png"));
    }
}
