//! Backups of N4N0's local database (batch 1215): every VRChat account's history store (`history_store`, the friends'
//! presence, the visits, people met, videos, avatars worn, what Home imported from VRCX, VRCX-0 and VRCNext), copied
//! while the app runs by SQLite itself (`VACUUM INTO`: one read transaction, so the copy is the store as it was at one
//! moment, whatever the app writes meanwhile; never a copy of the live files). One folder a backup, named by its local
//! date and time, holding the stores under their own names: restoring is putting them back in `social` with N4N0 quit.
//! A backup is written under a hidden name and takes its own only once every store is in it and checked.

use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

/// The stores' folder, under the app's config.
pub fn social_dir() -> PathBuf {
    crate::paths::config_dir().join("social")
}

/// Where backups go when the person chose no folder: Documents › Orbiters › Database backups.
pub fn default_dir() -> PathBuf {
    crate::paths::documents_root().join("Database backups")
}

/// A backup's folder name: its local date and time.
const NAME: &[time::format_description::FormatItem<'static>] = time::macros::format_description!("[year]-[month]-[day] [hour].[minute].[second]");

/// The time now on this computer's clock, for [`create`].
pub fn now_local() -> time::OffsetDateTime {
    let now = time::OffsetDateTime::now_utc();
    let offset = crate::presence_history::local_utc_offset_secs(now.unix_timestamp());
    now.to_offset(time::UtcOffset::from_whole_seconds(offset).unwrap_or(time::UtcOffset::UTC))
}

/// A folder name's date as a moment, read in this computer's time zone.
fn parse_name(stamp: &str) -> Option<i64> {
    let local = time::PrimitiveDateTime::parse(stamp, NAME).ok()?;
    let guess = local.assume_utc().unix_timestamp();
    Some(guess - crate::presence_history::local_utc_offset_secs(guess) as i64)
}
/// Free space kept on the disk beyond what the copies take.
pub const KEEP_FREE: u64 = 64 << 20;

/// One backup on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Backup {
    pub dir: PathBuf,
    /// When it was made (Unix seconds).
    pub at: i64,
    pub bytes: u64,
    /// The stores in it.
    pub files: usize,
}

/// Why no backup was made.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// There is no store yet (N4N0 has recorded nothing).
    Nothing,
    /// The disk has `free` bytes, the backup needs `need`.
    Space { need: u64, free: u64 },
    /// The folder could not be written, or SQLite refused (its words).
    Failed(String),
}

/// The stores to back up: `history-*.sqlite3` in `social`.
pub fn stores(social: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(social)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("history-") && n.ends_with(".sqlite3"))) // i18n: not shown (file names)
        .collect();
    out.sort();
    out
}

/// What a backup of `stores` takes at most: each store with its write-ahead log (the copy is compacted, never larger).
pub fn needed(stores: &[PathBuf]) -> u64 {
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    stores.iter().map(|s| size(s) + size(&wal_of(s))).sum()
}

fn wal_of(store: &Path) -> PathBuf {
    let mut name = store.as_os_str().to_owned();
    name.push("-wal"); // i18n: not shown (a file name)
    PathBuf::from(name)
}

/// Backs `stores` up into a new folder of `root` named by `now` (local time). Checks the free space first, writes under a
/// hidden name, checks each copy (SQLite's quick check), then gives the folder its name.
pub fn create(stores: &[PathBuf], root: &Path, now: time::OffsetDateTime) -> Result<Backup, Refusal> {
    create_with(stores, root, now, &crate::disk::free_space)
}

fn create_with(stores: &[PathBuf], root: &Path, now: time::OffsetDateTime, free_space: &dyn Fn(&Path) -> Option<u64>) -> Result<Backup, Refusal> {
    if stores.is_empty() {
        return Err(Refusal::Nothing);
    }
    std::fs::create_dir_all(root).map_err(|e| Refusal::Failed(e.to_string()))?;
    let need = needed(stores) + KEEP_FREE;
    if let Some(free) = free_space(root) {
        if free < need {
            return Err(Refusal::Space { need, free });
        }
    }
    let name = now.format(NAME).map_err(|e| Refusal::Failed(e.to_string()))?;
    let mut dir = root.join(&name);
    // Two backups in one second: the second gets a number.
    let mut n = 2;
    while dir.exists() {
        dir = root.join(format!("{name} ({n})"));
        n += 1;
    }
    let partial = root.join(format!(".{}.partial", dir.file_name().and_then(|n| n.to_str()).unwrap_or("backup"))); // i18n: not shown (a file name)
    let _ = std::fs::remove_dir_all(&partial);
    std::fs::create_dir_all(&partial).map_err(|e| Refusal::Failed(e.to_string()))?;
    let made = (|| -> Result<(), String> {
        for store in stores {
            let file = store.file_name().ok_or("no file name")?; // i18n: not shown (never happens: stores are files)
            copy_one(store, &partial.join(file)).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&partial, &dir).map_err(|e| e.to_string())
    })();
    if let Err(e) = made {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(Refusal::Failed(e));
    }
    let bytes = folder_bytes(&dir);
    Ok(Backup { dir, at: now.unix_timestamp(), bytes, files: stores.len() })
}

/// One store into `to`: SQLite's own copy of it at one moment, then checked. Who was online at that moment ends there in the
/// copy, so that an earlier version, or any other reader of its tables, finds in it all that this one knows.
pub fn copy_one(store: &Path, to: &Path) -> rusqlite::Result<()> {
    let conn = Connection::open_with_flags(store, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    conn.execute("VACUUM INTO ?1", [to.to_string_lossy()])?; // i18n: not shown (SQL)
    drop(conn);
    let copy = Connection::open_with_flags(to, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    crate::history_store::end_open(&copy)?;
    let check: String = copy.query_row("PRAGMA quick_check", [], |r| r.get(0))?; // i18n: not shown (SQL)
    if check != "ok" {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(())
}

fn folder_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
}

/// The backups in `root`, the newest first: folders named by a date that hold at least one store.
pub fn list(root: &Path) -> Vec<Backup> {
    let mut out: Vec<Backup> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            let name = dir.file_name()?.to_str()?.to_string();
            let stamp = name.split(" (").next().unwrap_or(&name); // i18n: not shown (a file name)
            let at = parse_name(stamp)?;
            let files = stores(&dir).len();
            (files > 0).then(|| Backup { bytes: folder_bytes(&dir), dir, at, files })
        })
        .collect();
    out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.dir.cmp(&a.dir)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history_store as hs;

    fn temp(name: &str) -> PathBuf {
        let dir = crate::paths::test_roots().config.join(format!("backup-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn at(s: &str) -> time::OffsetDateTime {
        let at = parse_name(s).unwrap();
        let offset = crate::presence_history::local_utc_offset_secs(at);
        time::OffsetDateTime::from_unix_timestamp(at).unwrap().to_offset(time::UtcOffset::from_whole_seconds(offset).unwrap())
    }

    /// The copy is the store as it was while another connection keeps it open with rows only in its write-ahead log, it
    /// opens on its own, the live store is untouched, and the list finds it, the newest first.
    #[test]
    fn a_backup_of_an_open_store_holds_its_rows_and_is_listed_newest_first() {
        let social = temp("social");
        let root = temp("root");
        let store = social.join("history-abc.sqlite3");
        let live = hs::open(&store).unwrap();
        // Rows only in the write-ahead log: no checkpoint while this connection lives.
        live.execute_batch("PRAGMA wal_autocheckpoint = 0;").unwrap();
        for i in 0..50 {
            hs::mark_seen(&live, &format!("wrld_{i}"), i).unwrap();
        }
        assert!(std::fs::metadata(wal_of(&store)).unwrap().len() > 0, "the rows are in the log");
        std::fs::write(social.join("presence-old.sqlite3"), b"not a store").unwrap();
        let found = stores(&social);
        assert_eq!(found, vec![store.clone()]);
        let first = create(&found, &root, at("2026-12-14 10.00.00")).unwrap();
        let second = create(&found, &root, at("2026-12-14 11.30.05")).unwrap();
        let again = create(&found, &root, at("2026-12-14 11.30.05")).unwrap();
        assert_eq!(again.dir.file_name().unwrap().to_str().unwrap(), "2026-12-14 11.30.05 (2)");
        let copy = Connection::open(first.dir.join("history-abc.sqlite3")).unwrap();
        assert_eq!(hs::seen_worlds(&copy).unwrap().len(), 50);
        assert!(!first.dir.join("history-abc.sqlite3-wal").exists(), "a copy is one file");
        // The live store goes on.
        hs::mark_seen(&live, "wrld_after", 99).unwrap();
        assert_eq!(hs::seen_worlds(&live).unwrap().len(), 51);
        let listed = list(&root);
        assert_eq!(listed.iter().map(|b| b.dir.clone()).collect::<Vec<_>>(), vec![again.dir.clone(), second.dir.clone(), first.dir.clone()]);
        assert!(listed.iter().all(|b| b.files == 1 && b.bytes > 0));
        assert_eq!(listed[2].at, first.at);
        assert!(!std::fs::read_dir(&root).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".partial")));
    }

    #[test]
    fn nothing_to_back_up_and_a_full_disk_are_said_and_write_nothing() {
        let root = temp("empty-root");
        assert_eq!(create(&[], &root, at("2026-12-14 10.00.00")), Err(Refusal::Nothing));
        let social = temp("social2");
        let store = social.join("history-x.sqlite3");
        drop(hs::open(&store).unwrap());
        // A disk with less free than the copy and the margin: refused before anything is written.
        let need = needed(&[store.clone()]) + KEEP_FREE;
        assert_eq!(create_with(&[store.clone()], &root, at("2026-12-14 10.00.00"), &|_| Some(need - 1)), Err(Refusal::Space { need, free: need - 1 }));
        assert!(list(&root).is_empty());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }
}
