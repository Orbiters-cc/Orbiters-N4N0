//! The VRChat account signed in on this computer and its friends, as VRCX, VRCX-0 and VRCNext keep them (read only;
//! their databases are opened read-only while they run). N4N0's calls use them (contracts `Docs/n4n0-calls.md`): the
//! account is offered for the verified link, the friends are matched on Orbiters as hashes. Nothing here signs in to VRChat.

use crate::locks::*;
use orbiters_i18n::tr;
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::ops::Deref;
use std::path::{Path, PathBuf};

/// Which VRCX family app an installation belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VrcxVariant {
    Vrcx0,
    /// A fork of VRCX-0 with a folder and a file of its own, and its times as whole seconds ([`readable_times`]).
    Vrcx0Nanashi,
    Vrcx,
}

impl VrcxVariant {
    pub fn name(self) -> &'static str {
        match self {
            VrcxVariant::Vrcx0 => "VRCX-0",
            VrcxVariant::Vrcx0Nanashi => "VRCX-0-Nanashi",
            VrcxVariant::Vrcx => "VRCX",
        }
    }

    pub fn exe_name(self) -> &'static str {
        match self {
            VrcxVariant::Vrcx0 => "vrcx-0.exe",
            VrcxVariant::Vrcx0Nanashi => "VRCX-0-Nanashi.exe",
            VrcxVariant::Vrcx => "VRCX.exe",
        }
    }

    pub fn db_file_name(self) -> &'static str {
        match self {
            VrcxVariant::Vrcx0 => "VRCX-0.sqlite3",
            VrcxVariant::Vrcx0Nanashi => "VRCX-0-Nanashi.sqlite3",
            VrcxVariant::Vrcx => "VRCX.sqlite3",
        }
    }

    pub fn database_app(self) -> crate::launcher::DatabaseApp {
        match self {
            VrcxVariant::Vrcx0 => crate::launcher::DatabaseApp::Vrcx0,
            VrcxVariant::Vrcx0Nanashi => crate::launcher::DatabaseApp::Vrcx0Nanashi,
            VrcxVariant::Vrcx => crate::launcher::DatabaseApp::Vrcx,
        }
    }

    pub fn source(self) -> Source {
        match self {
            VrcxVariant::Vrcx0 => Source::Vrcx0,
            VrcxVariant::Vrcx0Nanashi => Source::Vrcx0Nanashi,
            VrcxVariant::Vrcx => Source::Vrcx,
        }
    }

    /// The number of its rows in the account's history.
    pub fn stored(self) -> crate::history_store::Source {
        match self {
            VrcxVariant::Vrcx0 => crate::history_store::Source::Vrcx0,
            VrcxVariant::Vrcx0Nanashi => crate::history_store::Source::Vrcx0Nanashi,
            VrcxVariant::Vrcx => crate::history_store::Source::Vrcx,
        }
    }
}

/// Discovered data paths for a VRCX or VRCX-0 installation on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VrcxInstallation {
    pub variant: VrcxVariant,
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub config_path: PathBuf,
    pub image_cache: PathBuf,
    pub metadata_cache_db: PathBuf,
}

impl VrcxInstallation {
    fn from_dir(variant: VrcxVariant, data_dir: PathBuf) -> Self {
        let (db_name, cfg_name) = match variant {
            VrcxVariant::Vrcx0 => ("VRCX-0.sqlite3", "VRCX-0.json"),
            VrcxVariant::Vrcx0Nanashi => ("VRCX-0-Nanashi.sqlite3", "VRCX-0-Nanashi.json"),
            VrcxVariant::Vrcx => ("VRCX.sqlite3", "VRCX.json"),
        };
        Self {
            variant,
            db_path: data_dir.join(db_name),
            config_path: data_dir.join(cfg_name),
            image_cache: data_dir.join("ImageCache"),
            metadata_cache_db: data_dir.join("metadataCache.db"),
            data_dir,
        }
    }

    fn has_data(&self) -> bool {
        self.db_path.is_file() || self.image_cache.is_dir() || self.config_path.is_file() || self.metadata_cache_db.is_file()
    }
}

/// Where the VRChat account was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Vrcx,
    Vrcx0,
    Vrcx0Nanashi,
    Vrcnext,
    VrchatLog,
    #[cfg(target_os = "macos")]
    N4n0,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Vrcx => "VRCX",
            Source::Vrcx0 => "VRCX-0",
            Source::Vrcx0Nanashi => "VRCX-0-Nanashi",
            Source::Vrcnext => "VRCNext",
            Source::VrchatLog => tr("VRChat's log"),
            #[cfg(target_os = "macos")]
            Source::N4n0 => "N4N0",
        }
    }
}

/// `usr_` followed by a lowercase UUID.
pub fn is_user_id(id: &str) -> bool {
    crate::vrchat_log::is_vrchat_id(id, "usr_")
}

/// A friend's id as Orbiters matches it: lowercase hex `SHA-256("orbiters-calls:" + id)`.
pub fn friend_hash(id: &str) -> String {
    let digest = Sha256::digest(format!("orbiters-calls:{id}").as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// A strictly read-only SQLite connection; if the live database was locked by its running app, holds a temporary
/// snapshot copy that is deleted when dropped. Never writes to or blocks the source database.
pub(crate) struct ReadOnlyDb {
    conn: Connection,
    snapshot_dir: Option<PathBuf>,
}

impl Deref for ReadOnlyDb {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.conn
    }
}

impl Drop for ReadOnlyDb {
    fn drop(&mut self) {
        if let Some(dir) = self.snapshot_dir.take() {
            // Close connection before removing temp files on Windows.
            if let Ok(dummy) = Connection::open_in_memory() {
                let _ = std::mem::replace(&mut self.conn, dummy);
            }
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Whether the VRCX-0-shaped database `conn` keeps its times as whole Unix seconds: VRCX-0-Nanashi's. Its migration changes all tables
/// at once, so that one tells.
pub(crate) fn in_seconds(conn: &Connection) -> bool {
    conn.query_row("SELECT type FROM pragma_table_info('gamelog_location', 'main') WHERE name = 'created_at'", [], |r| r.get::<_, String>(0)).is_ok_and(|t| t.eq_ignore_ascii_case("INTEGER")) // i18n: not shown (SQL)
}

/// Such a database reads as VRCX-0's does: each of its tables with a time gets a view of the same name on this connection alone, with the times
/// as VRCX-0's text. Nothing is written to the file, and `main.` before a name still means the table itself.
pub(crate) fn readable_times(conn: &Connection) {
    if !in_seconds(conn) {
        return;
    }
    let made = || -> rusqlite::Result<()> {
        let mut q = conn.prepare("SELECT m.name, c.name, c.name GLOB '*_at' AND upper(c.type) = 'INTEGER' FROM main.sqlite_schema m, pragma_table_info(m.name, 'main') c WHERE m.type = 'table' AND m.name NOT GLOB 'sqlite_*' ORDER BY m.name, c.cid")?; // i18n: not shown (SQL)
        let mut tables: Vec<(String, Vec<(String, bool)>)> = Vec::new();
        for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))? {
            let (table, column, time) = row?;
            match tables.last_mut().filter(|(t, _)| *t == table) {
                Some((_, columns)) => columns.push((column, time)),
                None => tables.push((table, vec![(column, time)])),
            }
        }
        let quoted = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
        for (table, columns) in tables.iter().filter(|(_, c)| c.iter().any(|(_, time)| *time)) {
            let list: Vec<String> = columns
                .iter()
                .map(|(c, time)| if *time { format!("strftime('%Y-%m-%dT%H:%M:%S.000Z', {c}, 'unixepoch') AS {c}", c = quoted(c)) } else { quoted(c) }) // i18n: not shown (SQL)
                .collect();
            conn.execute_batch(&format!("CREATE TEMP VIEW {t} AS SELECT {} FROM main.{t}", list.join(", "), t = quoted(table)))?; // i18n: not shown (SQL)
        }
        Ok(())
    };
    // Without them its times would be read as nothing: the tables' own names then say so.
    if let Err(e) = made() {
        crate::log_warn!("VRCX-0-Nanashi's times could not be read ({e})", e = e); // i18n: not shown (the log)
    }
}

fn configure_readonly(conn: &Connection) {
    let _ = conn.busy_timeout(std::time::Duration::from_millis(500));
    readable_times(conn);
    let _ = conn.execute_batch("PRAGMA query_only = ON;"); // i18n: not shown (SQL)
}

fn readable_schema(conn: &Connection) -> bool {
    conn.query_row("SELECT 1 FROM sqlite_master LIMIT 1", [], |_| Ok(())).is_ok() // i18n: not shown (SQL)
        || conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_ok() // i18n: not shown (SQL)
}

fn sqlite_uri(path: &Path, immutable: bool) -> String {
    #[cfg(windows)]
    let raw = path.to_string_lossy().replace('\\', "/").into_bytes();
    // A backslash separates folders on Windows alone: elsewhere it is a sign of the name.
    #[cfg(not(windows))]
    let raw = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str());
    let mut encoded = String::with_capacity(raw.len() + 32);
    encoded.push_str("file:");
    for &b in raw.iter() {
        match b {
            b'?' | b'#' | b'%' | b' ' | b'\\' | 0x80.. => encoded.push_str(&format!("%{b:02X}")),
            _ => encoded.push(b as char),
        }
    }
    if immutable {
        encoded.push_str("?mode=ro&immutable=1");
    } else {
        encoded.push_str("?mode=ro");
    }
    encoded
}

/// A file's length and modification time (none: not there).
fn stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

/// Copies the database and its write-ahead log into `snap` as one state: retried while the app changes either during the
/// copy (a checkpoint between the two copies would lose rows), failed if a copy fails or they never hold still.
fn copy_still(path: &Path, snap: &Path) -> bool {
    let wal = with_suffix(path, "-wal");
    for _ in 0..4 {
        let before = (stamp(path), stamp(&wal));
        let mut ok = std::fs::copy(path, snap).is_ok();
        let _ = std::fs::remove_file(with_suffix(snap, "-wal"));
        let _ = std::fs::remove_file(with_suffix(snap, "-shm"));
        if ok && before.1.is_some() {
            ok = std::fs::copy(&wal, with_suffix(snap, "-wal")).is_ok();
        }
        if ok && (stamp(path), stamp(&wal)) == before {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    false
}

fn open_snapshot(path: &Path) -> Option<ReadOnlyDb> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let dir = std::env::temp_dir().join(format!("orbiters-vrcx-ro-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).ok()?;
    let snap = dir.join(&name);
    if !copy_still(path, &snap) {
        let _ = std::fs::remove_dir_all(&dir);
        return None;
    }
    let had_wal = with_suffix(&snap, "-wal").is_file();
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if let Ok(conn) = Connection::open_with_flags(&snap, flags) {
        configure_readonly(&conn);
        if readable_schema(&conn) {
            return Some(ReadOnlyDb { conn, snapshot_dir: Some(dir) });
        }
    }
    if had_wal {
        // Read without its log, the copy would lack the rows the log holds: no copy rather than a partial one.
        let _ = std::fs::remove_dir_all(&dir);
        return None;
    }
    let uri = sqlite_uri(&snap, true);
    match Connection::open_with_flags(&uri, flags | OpenFlags::SQLITE_OPEN_URI) {
        Ok(conn) => {
            configure_readonly(&conn);
            if readable_schema(&conn) {
                Some(ReadOnlyDb { conn, snapshot_dir: Some(dir) })
            } else {
                drop(conn);
                let _ = std::fs::remove_dir_all(&dir);
                None
            }
        }
        Err(_) => {
            let _ = std::fs::remove_dir_all(&dir);
            None
        }
    }
}

pub(crate) fn open(path: &Path) -> Option<ReadOnlyDb> {
    open_in_place(path).or_else(|| open_snapshot(path))
}

/// [`open`] without the copy: the database read where it is, or nothing when its app holds it so that it cannot be read.
pub(crate) fn open_in_place(path: &Path) -> Option<ReadOnlyDb> {
    if !path.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags).ok()?;
    configure_readonly(&conn);
    readable_schema(&conn).then_some(ReadOnlyDb { conn, snapshot_dir: None })
}

/// [`open`]'s copy, for a database its app holds: made only with room for it and 2 GB more on the drive of the
/// temporary folder (AGENTS.md's disk rule); `Err` says why not.
pub(crate) fn open_copy_with_room(path: &Path) -> Result<ReadOnlyDb, &'static str> {
    let size: u64 = ["", "-wal"]
        .iter()
        .map(|suffix| {
            let mut p = path.as_os_str().to_owned();
            p.push(suffix);
            std::fs::metadata(PathBuf::from(p)).map_or(0, |m| m.len())
        })
        .sum();
    let free = crate::disk::free_space(&std::env::temp_dir()).unwrap_or(0);
    if free < size + (2u64 << 30) {
        return Err("not enough free space for a copy"); // i18n: not shown (the log)
    }
    open_snapshot(path).ok_or("the copy could not be read") // i18n: not shown (the log)
}

/// The folder these apps keep their own in: none of the person's where the app's folders were given (a test, a harness).
fn roaming() -> Option<PathBuf> {
    match crate::paths::others_folders_in_roots() {
        Some(r) => Some(r.config.clone()),
        None => orbiters_home::config_dir(),
    }
}

/// Resolves VRCX-0's active data folder from its default directory (`<roaming>/VRCX-0`), honouring
/// `VRCX-0.data-dir.json` (`{"dataDir": "..."}`), whether the folder it names is there now or not: VRCX-0 and its fork do not start without it
/// (`crates/platform/src/app_paths.rs`), and what lies in the usual folder is from before the move.
fn resolve_vrcx0_dir(default_dir: PathBuf) -> PathBuf {
    let pointer = default_dir.join("VRCX-0.data-dir.json");
    if let Ok(text) = std::fs::read_to_string(&pointer) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(custom) = v.get("dataDir").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                return PathBuf::from(custom);
            }
        }
    }
    default_dir
}

/// The programs that keep VRCX's file, as Windows lists them and as their apps are called on a Mac.
const OF_VRCX: [&str; 5] = ["VRCX", "VRCXF", "VRCX-Jirai", "BetterVRCX", "VRCX-Pro"]; // i18n: not shown (apps' names)

/// What the program is called that VRCX's file on this computer is of: VRCX or one of its forks, several when several are installed. One file is
/// one tool here, whichever of them wrote it.
pub fn vrcx_called() -> String {
    #[cfg(target_os = "macos")]
    let names: Vec<String> = {
        let folders = if crate::paths::others_folders_in_roots().is_some() { Vec::new() } else { vec![Some(PathBuf::from("/Applications")), orbiters_home::home_dir().map(|h| h.join("Applications"))] };
        let apps = folders.into_iter().flatten().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten().map(|e| e.path());
        apps.filter(|p| p.extension().is_some_and(|e| e == "app")).filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect()
    };
    #[cfg(not(target_os = "macos"))]
    let names: Vec<String> = crate::tool_origin::installed_programs().into_iter().map(|p| p.name).collect();
    called_in(&names)
}

fn called_in(installed: &[String]) -> String {
    // The name alone, or with its version behind.
    let is = |name: &str, of: &str| name.get(..of.len()).is_some_and(|n| n.eq_ignore_ascii_case(of)) && matches!(name.as_bytes().get(of.len()), None | Some(b' '));
    let there: Vec<&str> = OF_VRCX.into_iter().filter(|of| installed.iter().any(|n| is(n.trim(), of))).collect();
    if there.is_empty() { OF_VRCX[0].into() } else { there.join(" / ") }
}

#[cfg(test)]
#[test]
fn vrcxs_file_is_called_by_the_program_installed() {
    let of = |names: &[&str]| called_in(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
    assert_eq!(of(&[]), "VRCX");
    assert_eq!(of(&["VRCX-0", "VRCX-0-Nanashi 2.1.0", "Steam", "VRCNext"]), "VRCX", "programs with files of their own");
    assert_eq!(of(&["VRCXF 2026.11.14"]), "VRCXF");
    assert_eq!(of(&["vrcx-jirai", "Déjà"]), "VRCX-Jirai");
    assert_eq!(of(&["BetterVRCX", "VRCX"]), "VRCX / BetterVRCX");
}

/// Discovers installed VRCX variants (`VRCX-0`, `VRCX`, or both) under `roaming`.
pub fn discover_vrcx_in(roaming: &Path) -> Vec<VrcxInstallation> {
    let mut found = Vec::new();
    let vrcx0 = VrcxInstallation::from_dir(VrcxVariant::Vrcx0, resolve_vrcx0_dir(roaming.join("VRCX-0")));
    if vrcx0.has_data() {
        found.push(vrcx0);
    }
    // Its own folder and file, but the pointer to a moved folder still has VRCX-0's name.
    let nanashi = VrcxInstallation::from_dir(VrcxVariant::Vrcx0Nanashi, resolve_vrcx0_dir(roaming.join("VRCX-0-Nanashi")));
    if nanashi.has_data() {
        found.push(nanashi);
    }
    let vrcx = VrcxInstallation::from_dir(VrcxVariant::Vrcx, roaming.join("VRCX"));
    if vrcx.has_data() {
        found.push(vrcx);
    }
    found
}

/// Discovers installed VRCX variants (`VRCX-0`, `VRCX`, or both) on this computer.
pub fn discover_vrcx() -> Vec<VrcxInstallation> {
    roaming().map(|d| discover_vrcx_in(&d)).unwrap_or_default()
}

pub(crate) fn vrcx_db() -> Option<PathBuf> {
    roaming().map(|d| d.join("VRCX").join("VRCX.sqlite3"))
}

pub(crate) fn vrcx0_db() -> Option<PathBuf> {
    roaming().map(|d| resolve_vrcx0_dir(d.join("VRCX-0")).join("VRCX-0.sqlite3"))
}

pub(crate) fn nanashi_db() -> Option<PathBuf> {
    roaming().map(|d| resolve_vrcx0_dir(d.join("VRCX-0-Nanashi")).join("VRCX-0-Nanashi.sqlite3"))
}

pub(crate) fn vrcx_dbs() -> Vec<(VrcxVariant, PathBuf)> {
    discover_vrcx()
        .into_iter()
        .filter(|inst| inst.db_path.is_file())
        .map(|inst| (inst.variant, inst.db_path))
        .collect()
}

pub(crate) fn vrcnext_dir() -> Option<PathBuf> {
    roaming().map(|d| d.join("VRCNext"))
}

/// Whether `table` in `db` has a column named `column`. Returns false if the table does not exist or cannot be inspected.
pub(crate) fn table_has_column(db: &Connection, table: &str, column: &str) -> bool {
    if !table.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    let Ok(mut q) = db.prepare(&format!("PRAGMA table_info(\"{table}\")")) else { return false }; // i18n: not shown (SQL)
    let Ok(rows) = q.query_map([], |r| r.get::<_, String>(1)) else { return false };
    let found = rows.flatten().any(|name| name.eq_ignore_ascii_case(column));
    found
}

/// In VRCX-0, `owners` maps `user_id` (`usr_…`) to an integer `owner_id` stored on `gamelog_*` and `vrcx0_favorite_group`.
/// Returns `None` if `owners` does not exist (original VRCX) or does not contain `account`.
pub(crate) fn vrcx_owner_row_id(db: &Connection, account: &str) -> Option<i64> {
    db.query_row("SELECT id FROM owners WHERE user_id = ?1 LIMIT 1", [account], |r| r.get::<_, i64>(0)).ok() // i18n: not shown (SQL)
}

/// The VRChat sign-in VRCX saved in its own database (`cookies`, key `default`: base64 of a JSON list of .NET cookies,
/// read only, never written): the `auth` and `twoFactorAuth` cookies of `api.vrchat.cloud` that have not expired. Read
/// only when the person presses "Use my VRCX sign-in"; the values go nowhere but [`crate::vrchat_api::Client::adopt`].
/// Note: VRCX-0 encrypts its `cookies` table at rest (`enc1:...`) with its own OS keystore key, which N4N0 never touches.
pub fn vrcx_session() -> Option<crate::vrchat_api::Borrowed> {
    for (_, path) in vrcx_dbs() {
        let Some(db) = open(&path) else { continue };
        let Ok(value) = db.query_row("SELECT value FROM cookies WHERE key = 'default'", [], |r| r.get::<_, String>(0)) else { continue }; // i18n: not shown (SQL)
        if let Some(borrowed) = vrcx_cookies(&value) {
            return Some(borrowed);
        }
    }
    None
}

fn is_vrchat_cookie_domain(domain: &str) -> bool {
    let domain = domain.trim().trim_start_matches('.').to_ascii_lowercase();
    domain == "vrchat.cloud" || domain.ends_with(".vrchat.cloud") || domain == "vrchat.com" || domain.ends_with(".vrchat.com")
}

/// [`vrcx_session`] on the stored value. Supports original VRCX's base64 JSON array and unencrypted VRCX-0 `cookie_store`
/// NDJSON; returns `None` for encrypted (`enc1:`) payloads.
pub fn vrcx_cookies(stored: &str) -> Option<crate::vrchat_api::Borrowed> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let trimmed = stored.trim();
    if trimmed.is_empty() || trimmed.starts_with("enc1:") {
        return None;
    }
    let bytes = STANDARD.decode(trimmed).ok()?;
    let mut auth = String::new();
    let mut two_factor = String::new();
    if let Ok(list) = serde_json::from_slice::<Vec<serde_json::Value>>(&bytes) {
        for cookie in &list {
            let text = |k: &str| cookie.get(k).and_then(serde_json::Value::as_str).unwrap_or_default();
            if !is_vrchat_cookie_domain(text("Domain")) { // i18n: not shown (VRCX's JSON keys)
                continue;
            }
            if cookie.get("Expired").and_then(serde_json::Value::as_bool) == Some(true) {
                continue;
            }
            match text("Name") { // i18n: not shown (VRCX's JSON keys)
                "auth" => auth = text("Value").to_string(), // i18n: not shown (VRCX's JSON keys)
                "twoFactorAuth" => two_factor = text("Value").to_string(), // i18n: not shown (VRCX's JSON keys)
                _ => {}
            }
        }
    } else if let Ok(text) = std::str::from_utf8(&bytes) {
        // VRCX-0 unencrypted cookie_store NDJSON (one JSON object per line with `raw_cookie`, `domain`, `expires`).
        let now = time::OffsetDateTime::now_utc();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            let domain = entry
                .get("domain")
                .and_then(|d| d.get("Suffix").or_else(|| d.get("HostOnly")).and_then(serde_json::Value::as_str))
                .unwrap_or_default();
            if !is_vrchat_cookie_domain(domain) {
                continue;
            }
            let expired = entry
                .get("expires")
                .and_then(|e| e.get("AtUtc"))
                .and_then(serde_json::Value::as_str)
                .and_then(|s| time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok())
                .is_some_and(|at| at <= now);
            if expired {
                continue;
            }
            let raw = entry.get("raw_cookie").and_then(serde_json::Value::as_str).unwrap_or_default();
            let Some((name, value)) = raw.split(';').next().and_then(|pair| pair.split_once('=')) else { continue };
            match name.trim() {
                "auth" => auth = value.trim().to_string(),
                "twoFactorAuth" => two_factor = value.trim().to_string(),
                _ => {}
            }
        }
    }
    (!auth.is_empty()).then(|| crate::vrchat_api::Borrowed::of(&auth, &two_factor))
}

/// The account VRCX or VRCX-0 last signed in with.
/// VRCX-0 writes `config:vrcx_lastuserloggedin` (falling back to `config:lastuserloggedin` from imported VRCX databases,
/// or a single row in `owners` if neither config key is present).
pub(crate) fn vrcx_account(db: &Connection) -> Option<String> {
    for key in ["config:vrcx_lastuserloggedin", "config:lastuserloggedin"] {
        if let Ok(id) = db.query_row("SELECT value FROM configs WHERE key = ?1", [key], |r| r.get::<_, String>(0)) { // i18n: not shown (SQL)
            if is_user_id(&id) {
                return Some(id);
            }
        }
    }
    // Single-owner VRCX-0 database fallback when configs has no last-user key.
    if let Ok(mut q) = db.prepare("SELECT user_id FROM owners LIMIT 2") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([], |r| r.get::<_, String>(0)) {
            let ids: Vec<String> = rows.flatten().filter(|id| is_user_id(id)).collect();
            if ids.len() == 1 {
                return Some(ids.into_iter().next().unwrap());
            }
        }
    }
    None
}

/// VRCX names its per-account tables after the account: `usra1c3e5f72b4d…_friend_log_current`.
pub(crate) fn vrcx_table_prefix(id: &str) -> String {
    id.replace(['_', '-'], "")
}

/// How long [`vrcx_last_pictures`] keeps what it read while VRCX's database files look unchanged.
const PICTURES_KEPT: std::time::Duration = std::time::Duration::from_secs(600);

/// Each person's last avatar picture in VRCX's feed for `account` (id → address, as VRCX wrote it), from the database
/// at `path`, open as `db`. VRCX's `feed_avatar` has no index for "the last of each": the query reads the whole
/// table (hundreds of thousands of rows, a third of a second), so what it found is kept while the database and its
/// write-ahead log keep their length and time, for [`PICTURES_KEPT`] at most.
pub(crate) fn vrcx_last_pictures(path: &Path, db: &Connection, account: &str) -> std::sync::Arc<std::collections::HashMap<String, String>> {
    vrcx_last_pictures_now(path, db, account).unwrap_or_default()
}

/// [`vrcx_last_pictures`], `None` when the query fails now (SQLITE_BUSY while VRCX writes): nothing is kept then, so the
/// next round reads again instead of keeping "no pictures" for ten minutes.
pub(crate) fn vrcx_last_pictures_now(path: &Path, db: &Connection, account: &str) -> Option<std::sync::Arc<std::collections::HashMap<String, String>>> {
    let stamp = |p: &Path| std::fs::metadata(p).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    last_pictures_stamped(path, db, account, vec![stamp(path), stamp(Path::new(&wal))])
}

/// [`vrcx_last_pictures_now`] with the files' (length, time) `stamps`. What was kept is used only while the stamps AND the
/// feed's newest row are unchanged: VRCX only adds rows to its feed, so a new one shows at once even when the files'
/// length and time happen to read the same.
fn last_pictures_stamped(
    path: &Path,
    db: &Connection,
    account: &str,
    stamps: Vec<Option<(u64, std::time::SystemTime)>>,
) -> Option<std::sync::Arc<std::collections::HashMap<String, String>>> {
    type Kept = (PathBuf, String, Vec<Option<(u64, std::time::SystemTime)>>, Option<i64>, std::time::Instant, std::sync::Arc<std::collections::HashMap<String, String>>);
    // A few databases at most (one in the app; tests have their own each).
    static KEPT: std::sync::Mutex<Vec<Kept>> = std::sync::Mutex::new(Vec::new());
    let table = format!("{}_feed_avatar", vrcx_table_prefix(account));
    // The primary key's largest value: one look at the index's end, not a scan. Missing table (unknown schema): empty, not busy.
    let newest: Option<i64> = match db.query_row(&format!("SELECT MAX(id) FROM \"{table}\""), [], |r| r.get(0)) { // i18n: not shown (SQL)
        Ok(v) => v,
        Err(e) if e.to_string().contains("no such") => return Some(std::sync::Arc::new(std::collections::HashMap::new())),
        Err(_) => return None,
    };
    if let Some((.., pictures)) = KEPT
        .locked()
        .iter()
        .find(|(p, a, s, n, at, _)| p == path && a == account && *s == stamps && *n == newest && at.elapsed() < PICTURES_KEPT)
    {
        return Some(pictures.clone());
    }
    let mut pictures = std::collections::HashMap::new();
    let sql = format!("SELECT a.user_id, a.current_avatar_thumbnail_image_url FROM \"{table}\" a JOIN (SELECT user_id, MAX(id) AS latest FROM \"{table}\" WHERE user_id IS NOT NULL GROUP BY user_id) b ON a.id = b.latest"); // i18n: not shown (SQL)
    let mut q = db.prepare(&sql).ok()?;
    // A row whose person or picture is not text (NULL, a number: VRCX's tables allow it) is that row's loss, never the
    // whole list's: only a failing query or read (VRCX writing, a lock) fails the round.
    let rows = q
        .query_map([], |r| {
            let text = |i: usize| r.get_ref(i).ok().and_then(|v| v.as_str().ok()).map(str::to_string);
            Ok((text(0), text(1)))
        })
        .ok()?;
    for row in rows {
        let (id, image) = row.ok()?;
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            pictures.entry(id).or_insert_with(|| image.unwrap_or_default());
        }
    }
    let pictures = std::sync::Arc::new(pictures);
    let mut kept = KEPT.locked();
    kept.retain(|(p, a, ..)| !(p == path && a == account));
    kept.push((path.to_path_buf(), account.to_string(), stamps, newest, std::time::Instant::now(), pictures.clone()));
    if kept.len() > 4 {
        kept.remove(0);
    }
    Some(pictures)
}

fn vrcx_friends(db: &Connection, account: &str) -> BTreeSet<String> {
    let table = format!("{}_friend_log_current", vrcx_table_prefix(account));
    let Ok(mut q) = db.prepare(&format!("SELECT user_id FROM \"{table}\"")) else { return BTreeSet::new() }; // i18n: not shown (SQL)
    q.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().filter(|id| is_user_id(id)).collect()).unwrap_or_default()
}

/// The account VRCNext uses now: its `settings.json`'s active account (`ActiveAccountId` → that account's `UserId`), else
/// the only one it knows ([`vrcnext_accounts`]).
pub(crate) fn vrcnext_account(dir: &Path) -> Option<String> {
    let active = vrcnext_settings(dir).as_ref().and_then(|s| {
        let id = s.get("ActiveAccountId")?.as_str()?;
        s.get("Accounts")?.as_array()?.iter().find(|a| a.get("AccountId").and_then(serde_json::Value::as_str) == Some(id))?.get("UserId")?.as_str().map(str::to_string)
    });
    active.filter(|id| is_user_id(id)).or_else(|| match vrcnext_accounts(dir).as_slice() {
        [one] if is_user_id(one) => Some(one.clone()),
        _ => None,
    })
}

/// VRCNext's `settings.json`. Only what names its accounts is ever looked at.
fn vrcnext_settings(dir: &Path) -> Option<serde_json::Value> {
    let bytes = std::fs::read(dir.join("settings.json")).ok()?;
    serde_json::from_slice(bytes.strip_prefix(&[0xEF_u8, 0xBB, 0xBF][..]).unwrap_or(&bytes)).ok()
}

/// Resolves the VRCNext SQLite database belonging to `account` with ownership proof
/// (upstream `Services/Tools/Database.cs`: primary account uses `VRCNData.db`, secondary accounts use
/// `{userId}_VRCNData.db`). Never opens `VRCNData.db` for an unknown or secondary account.
pub fn vrcnext_db_for_account(dir: &Path, account: &str) -> Option<PathBuf> {
    if !is_user_id(account) {
        return None;
    }
    let secondary = dir.join(format!("{account}_VRCNData.db"));
    let primary = dir.join("VRCNData.db");

    let settings = vrcnext_settings(dir);

    if let Some(accounts) = settings.as_ref().and_then(|s| s.get("Accounts")).and_then(serde_json::Value::as_array) {
        if let Some(entry) = accounts
            .iter()
            .find(|a| a.get("UserId").and_then(serde_json::Value::as_str) == Some(account))
        {
            match entry.get("IsPrimary").and_then(serde_json::Value::as_bool) {
                Some(true) => return primary.is_file().then_some(primary),
                Some(false) => return secondary.is_file().then_some(secondary),
                None => {
                    if secondary.is_file() {
                        return Some(secondary);
                    }
                    let active_id = settings.as_ref().and_then(|s| s.get("ActiveAccountId")).and_then(serde_json::Value::as_str);
                    let entry_id = entry.get("AccountId").and_then(serde_json::Value::as_str);
                    if accounts.len() == 1 && active_id.is_some() && active_id == entry_id && primary.is_file() {
                        return Some(primary);
                    }
                    return None;
                }
            }
        }
    }

    // Without settings.json confirming `account` as primary, only an explicitly account-named DB proves ownership.
    secondary.is_file().then_some(secondary)
}

/// The accounts VRCNext was signed in with, each once: those in its settings, and those taken off that list since, which leave their folder in
/// `Accounts` and their own database. One in the settings without an id is there as an empty text: an account, nobody knows whose.
/// (The folders in `Caches/Profiles` are of anybody whose profile was opened, `FriendsController.cs`, and say nothing about accounts.)
pub(crate) fn vrcnext_accounts(dir: &Path) -> Vec<String> {
    let names = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect::<Vec<_>>();
    let settings = vrcnext_settings(dir);
    let listed = settings.as_ref().and_then(|s| s.get("Accounts")?.as_array()).into_iter().flatten();
    let mut known: BTreeSet<String> = listed.map(|a| a.get("UserId").and_then(serde_json::Value::as_str).filter(|id| is_user_id(id)).unwrap_or_default().to_string()).collect();
    known.extend(names(&dir.join("Accounts")).into_iter().filter(|id| is_user_id(id)));
    known.extend(names(dir).into_iter().filter_map(|n| n.strip_suffix("_VRCNData.db").map(str::to_string)).filter(|id| is_user_id(id)));
    known.into_iter().collect()
}

/// The friends of `account`, one of `known` ([`vrcnext_accounts`]): from its own database, and from the first one's only when that is
/// its own or VRCNext knows no other account.
fn vrcnext_friends(dir: &Path, account: &str, known: &[String]) -> BTreeSet<String> {
    let path = vrcnext_db_for_account(dir, account).or_else(|| (known.len() == 1).then(|| dir.join("VRCNData.db")));
    let Some(db) = path.and_then(|p| open(&p)) else { return BTreeSet::new() };
    let Ok(mut q) = db.prepare("SELECT user_id FROM user_tracking WHERE profile_is_friend = 1") else { return BTreeSet::new() }; // i18n: not shown (SQL)
    q.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().filter(|id| is_user_id(id)).collect()).unwrap_or_default()
}

/// The VRChat account signed in on this computer and its friends.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalVrchat {
    pub account: Option<(String, Source)>,
    pub friends: BTreeSet<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Friend {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

/// The same account/friend selection as calls, with the display metadata already cached by the local apps.
pub fn friends(log_account: Option<&str>) -> Vec<Friend> {
    let local = read(log_account);
    let mut out: std::collections::BTreeMap<String, Friend> =
        local.friends.iter().map(|id| (id.clone(), Friend { id: id.clone(), name: id.clone(), image: None })).collect();
    if let Some((account, _)) = &local.account {
        // Read VRCX then VRCX-0 so VRCX-0's fresher metadata wins when both are installed.
        let mut dbs = vrcx_dbs();
        dbs.sort_by_key(|(v, _)| match v {
            VrcxVariant::Vrcx => 0,
            VrcxVariant::Vrcx0 => 1,
            VrcxVariant::Vrcx0Nanashi => 2,
        });
        for (_, path) in dbs {
            let Some(db) = open(&path) else { continue };
            if vrcx_account(&db).as_ref() == Some(account) {
                let table = format!("{}_friend_log_current", vrcx_table_prefix(account));
                if let Ok(mut q) = db.prepare(&format!("SELECT user_id,display_name FROM \"{table}\"")) { // i18n: not shown (SQL)
                    if let Ok(rows) = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                        for (id, name) in rows.flatten() {
                            if let Some(f) = out.get_mut(&id) {
                                if !name.is_empty() {
                                    f.name = name;
                                }
                            }
                        }
                    }
                }
                let pictures = vrcx_last_pictures(&path, &db, account);
                for f in out.values_mut() {
                    if let Some(image) = pictures.get(&f.id) {
                        if image.starts_with("https://") {
                            f.image = Some(image.clone());
                        }
                    }
                }
            }
        }
        if let Some(db) = vrcnext_dir().and_then(|d| open(&d.join("VRCNData.db"))) {
            if let Ok(mut q) = db.prepare("SELECT user_id,display_name,profile_avatar_img FROM user_tracking WHERE profile_is_friend=1") {
                if let Ok(rows) = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) {
                    for (id, name, image) in rows.flatten() {
                        if let Some(f) = out.get_mut(&id) {
                            if !name.is_empty() {
                                f.name = name;
                            }
                            if image.starts_with("https://") {
                                f.image = Some(image);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut out: Vec<_> = out.into_values().collect();
    out.sort_by_cached_key(|f| orbiters_i18n::sort_key(&f.name));
    out
}

/// Reconstruct the roster at the picture's timestamp from VRCX's and VRCX-0's recorded joins/leaves, when retained locally.
pub fn instance_people(location: &str, taken: u64) -> Vec<String> {
    let seen: BTreeSet<String> = instance_roster(location, taken).into_iter().map(|(_, name)| name).collect();
    seen.into_iter().collect()
}

/// [`instance_people`], keeping each person's VRChat `user_id` (`usr_…`) when the database recorded it.
pub fn instance_roster(location: &str, taken: u64) -> Vec<(Option<String>, String)> {
    RosterReader::new().roster(location, taken)
}

/// [`instance_roster`] for many pictures in a row (a picture scan): each recorder's database found and opened once, at the
/// first question, read where it is or copied as [`open`] does, and its query prepared once (batch 1215: every picture
/// found and opened each of them again, up to 300 times a scan, and copied each of them again when its app held it). One
/// that cannot be opened is not tried again by this reader; the next one (the next scan) tries again.
pub struct RosterReader {
    paths: Option<Vec<PathBuf>>,
    dbs: Option<Vec<ReadOnlyDb>>,
    /// The databases this reader opened (measurements, tests).
    pub opened: usize,
}

impl Default for RosterReader {
    fn default() -> Self {
        Self::new()
    }
}

impl RosterReader {
    /// The recorders installed here, found at the first question.
    pub fn new() -> Self {
        Self { paths: None, dbs: None, opened: 0 }
    }

    /// The recorders' databases at `paths` (tests).
    pub fn of(paths: Vec<PathBuf>) -> Self {
        Self { paths: Some(paths), dbs: None, opened: 0 }
    }

    /// Whether a recorder's database could be opened (none: nothing it says is an answer).
    pub fn any(&mut self) -> bool {
        self.open_all();
        self.dbs.as_ref().is_some_and(|d| !d.is_empty())
    }

    fn open_all(&mut self) {
        if self.dbs.is_none() {
            let paths = self.paths.take().unwrap_or_else(|| vrcx_dbs().into_iter().map(|(_, p)| p).collect());
            let dbs: Vec<ReadOnlyDb> = paths.iter().filter_map(|p| open(p)).collect();
            self.opened += dbs.len();
            self.dbs = Some(dbs);
        }
    }

    /// [`instance_people`] through this reader.
    pub fn people(&mut self, location: &str, taken: u64) -> Vec<String> {
        let seen: BTreeSet<String> = self.roster(location, taken).into_iter().map(|(_, name)| name).collect();
        seen.into_iter().collect()
    }

    /// [`instance_roster`] through this reader.
    pub fn roster(&mut self, location: &str, taken: u64) -> Vec<(Option<String>, String)> {
        self.open_all();
        let mut out: Vec<(Option<String>, String)> = Vec::new();
        for db in self.dbs.iter().flatten() {
            for (id, name) in instance_roster_in(db, location, taken) {
                let same = |o: &(Option<String>, String)| match (&o.0, &id) {
                    (Some(a), Some(b)) => a == b,
                    _ => o.1 == name,
                };
                match out.iter_mut().find(|o| same(o)) {
                    Some(existing) if existing.0.is_none() => existing.0 = id,
                    Some(_) => {}
                    None => out.push((id, name)),
                }
            }
        }
        out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then_with(|| a.1.cmp(&b.1)));
        out
    }
}

/// [`instance_people`] in VRCX's or VRCX-0's database `db`.
#[cfg(test)]
fn instance_people_in(db: &Connection, location: &str, taken: u64) -> Vec<String> {
    instance_roster_in(db, location, taken).into_iter().map(|(_, name)| name).collect()
}

/// [`instance_roster`] in VRCX's or VRCX-0's database `db`: each person's last join or leave there before `taken`
/// (however many events the instance had before it), those whose last one is a join.
fn instance_roster_in(db: &Connection, location: &str, taken: u64) -> Vec<(Option<String>, String)> {
    let Ok(mut q) = db.prepare_cached(
        "SELECT type,display_name,user_id FROM (SELECT type,display_name,user_id,ROW_NUMBER() OVER (PARTITION BY COALESCE(user_id,display_name) ORDER BY created_at DESC,id DESC) AS latest FROM gamelog_join_leave WHERE location=?1 AND type IN ('OnPlayerJoined','OnPlayerLeft') AND CAST(strftime('%s',created_at) AS INTEGER)<=?2) WHERE latest=1 LIMIT 20000", // i18n: not shown (SQL)
    ) else {
        return Vec::new();
    };
    let mut roster: std::collections::BTreeMap<String, (Option<String>, String)> = std::collections::BTreeMap::new();
    if let Ok(rows) =
        q.query_map(rusqlite::params![location, taken as i64], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))
    {
        for (kind, name, raw_id) in rows.flatten() {
            let key = raw_id.clone().unwrap_or_else(|| name.clone());
            let user_id = raw_id.filter(|s| is_user_id(s));
            if kind == "OnPlayerJoined" {
                roster.insert(key, (user_id, name));
            } else if kind == "OnPlayerLeft" {
                roster.remove(&key);
            }
        }
    }
    roster.into_values().collect()
}

/// Reads VRCX-0, VRCX and VRCNext. `log_account`: the local player's id from VRChat's log, used when none knows it and
/// to pick between them. Friends come from all apps that know the chosen account, merged without duplicates.
pub fn read(log_account: Option<&str>) -> LocalVrchat {
    let vrcx_opened: Vec<(VrcxVariant, ReadOnlyDb, Option<String>)> = vrcx_dbs()
        .into_iter()
        .filter_map(|(variant, path)| {
            let db = open(&path)?;
            let acct = vrcx_account(&db);
            Some((variant, db, acct))
        })
        .collect();
    let vrcx_accounts: Vec<(Source, &str)> = vrcx_opened
        .iter()
        .filter_map(|(v, _, a)| a.as_deref().map(|id| (v.source(), id)))
        .collect();
    let next_dir = vrcnext_dir();
    let next_accounts = next_dir.as_deref().map(vrcnext_accounts).unwrap_or_default();
    let account = choose_variants(log_account, &vrcx_accounts, &next_accounts);
    let mut friends = BTreeSet::new();
    if let Some((id, _)) = &account {
        for (_, db, acct) in &vrcx_opened {
            if acct.as_deref() == Some(id.as_str()) {
                friends.extend(vrcx_friends(db, id));
            }
        }
        if let Some(dir) = &next_dir {
            if next_accounts.contains(id) {
                friends.extend(vrcnext_friends(dir, id, &next_accounts));
            }
        }
        friends.remove(id);
    }
    LocalVrchat { account, friends }
}

/// Which account is this computer's. VRCX-0, VRCX and VRCNext signed in to VRChat with theirs, so an account one of them
/// knows wins; the log's id (the local player's, as VRChat's log names it) picks between them, and stands alone only
/// when none knows an account, or when VRCNext knows several and none is the log's.
fn choose_variants(log_account: Option<&str>, vrcx: &[(Source, &str)], next: &[String]) -> Option<(String, Source)> {
    let log = log_account.filter(|id| is_user_id(id));
    if let Some(log) = log {
        if let Some((src, id)) = vrcx.iter().find(|(_, id)| *id == log) {
            return Some(((*id).to_string(), *src));
        }
        if next.iter().any(|n| n == log) {
            return Some((log.to_string(), Source::Vrcnext));
        }
    }
    if let Some((src, id)) = vrcx.first() {
        return Some(((*id).to_string(), *src));
    }
    if let (None, [one]) = (log, next) {
        if is_user_id(one) {
            return Some((one.clone(), Source::Vrcnext));
        }
    }
    log.map(|id| (id.to_string(), Source::VrchatLog))
}

#[cfg(test)]
fn choose(log_account: Option<&str>, vrcx: Option<&str>, next: &[String]) -> Option<(String, Source)> {
    let list: Vec<(Source, &str)> = vrcx.into_iter().map(|id| (Source::Vrcx, id)).collect();
    choose_variants(log_account, &list, next)
}

#[cfg(test)]
mod tests {
    /// VRCX's stored cookies (invented values): the two of VRChat's API, not expired ones nor another site's.
    #[test]
    fn vrcxs_stored_sign_in_gives_its_two_cookies() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let list = serde_json::json!([
            {"Name": "auth", "Value": "authcookie_test", "Domain": "api.vrchat.cloud", "Expired": false},
            {"Name": "twoFactorAuth", "Value": "tfa_test", "Domain": "api.vrchat.cloud", "Expired": false},
            {"Name": "auth", "Value": "elsewhere", "Domain": "example.com", "Expired": false}
        ]);
        let b = vrcx_cookies(&STANDARD.encode(list.to_string())).unwrap();
        assert_eq!((b.auth.as_str(), b.two_factor_auth.as_str()), ("authcookie_test", "tfa_test"));
        assert_eq!(format!("{b:?}"), "Borrowed(hidden)");
        let expired = serde_json::json!([{"Name": "auth", "Value": "x", "Domain": "api.vrchat.cloud", "Expired": true}]);
        assert!(vrcx_cookies(&STANDARD.encode(expired.to_string())).is_none());
        assert!(vrcx_cookies("not base64 !").is_none());
    }

    use super::*;

    #[test]
    fn the_account_the_apps_know_wins() {
        let (me, other, third) =
            ("usr_11111111-1111-1111-1111-111111111111", "usr_22222222-2222-2222-2222-222222222222", "usr_33333333-3333-3333-3333-333333333333");
        let next = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(choose(Some(me), Some(me), &[]), Some((me.into(), Source::Vrcx)));
        // The log says another account (a name posing in it, or an old line): VRCX's stands.
        assert_eq!(choose(Some(other), Some(me), &[]), Some((me.into(), Source::Vrcx)));
        // The log picks between VRCX and VRCNext.
        assert_eq!(choose(Some(other), Some(me), &next(&[other])), Some((other.into(), Source::Vrcnext)));
        assert_eq!(choose(None, None, &next(&[other])), Some((other.into(), Source::Vrcnext)));
        assert_eq!(choose(Some(third), None, &next(&[me, other])), Some((third.into(), Source::VrchatLog)), "VRCNext cannot tell which");
        assert_eq!(choose(Some(me), None, &[]), Some((me.into(), Source::VrchatLog)));
        // VRCNext's one account is another than the log's: the log's own id stands.
        assert_eq!(choose(Some(me), None, &next(&[other])), Some((me.into(), Source::VrchatLog)));
        assert_eq!(choose(Some("usr_bad"), None, &[]), None);
    }

    /// Only VRCNext here, one account in its settings, somebody else's profile opened in it: the account is the settings' one, also while
    /// they name none as active; and a second account never gets the first one's friends.
    #[test]
    fn a_profile_opened_in_vrcnext_is_no_account() {
        let (me, other, friend) =
            ("usr_11111111-1111-1111-1111-111111111111", "usr_22222222-2222-2222-2222-222222222222", "usr_33333333-3333-3333-3333-333333333333");
        let dir = std::env::temp_dir().join(format!("orbiters-vrcnext-accounts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Caches").join("Profiles").join(other)).unwrap();
        let settings = |accounts: serde_json::Value| std::fs::write(dir.join("settings.json"), serde_json::json!({ "Accounts": accounts }).to_string()).unwrap();
        let db = Connection::open(dir.join("VRCNData.db")).unwrap();
        db.execute_batch(&format!("CREATE TABLE user_tracking (user_id TEXT, profile_is_friend INTEGER); INSERT INTO user_tracking VALUES ('{friend}', 1)")).unwrap();
        drop(db);
        assert_eq!(vrcnext_account(&dir), None, "the opened profile alone");
        settings(serde_json::json!([{ "UserId": me }]));
        let known = vrcnext_accounts(&dir);
        assert_eq!((vrcnext_account(&dir), choose(None, None, &known)), (Some(me.into()), Some((me.into(), Source::Vrcnext))));
        assert_eq!(vrcnext_friends(&dir, me, &known), BTreeSet::from([friend.to_string()]));
        settings(serde_json::json!([{ "UserId": me, "IsPrimary": true }, { "UserId": other, "IsPrimary": false }]));
        let known = vrcnext_accounts(&dir);
        assert_eq!((vrcnext_friends(&dir, me, &known).len(), vrcnext_friends(&dir, other, &known).len()), (1, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ids_and_hashes() {
        assert!(is_user_id("usr_a1c3e5f7-2b4d-4f6a-8c0e-1a2b3c4d5e6f"));
        assert!(!is_user_id("usr_A1C3E5F7-2B4D-4F6A-8C0E-1A2B3C4D5E6F"), "VRChat writes them lowercase");
        assert!(!is_user_id("usr_a1c3e5f7"));
        assert!(!is_user_id("grp_a1c3e5f7-2b4d-4f6a-8c0e-1a2b3c4d5e6f"));
        assert_eq!(vrcx_table_prefix("usr_a1c3e5f7-2b4d-4f6a-8c0e-1a2b3c4d5e6f"), "usra1c3e5f72b4d4f6a8c0e1a2b3c4d5e6f");
        let h = friend_hash("usr_a1c3e5f7-2b4d-4f6a-8c0e-1a2b3c4d5e6f");
        assert_eq!(h.len(), 64);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn reads_vrcx_like_tables() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE configs (key TEXT, value TEXT);
             INSERT INTO configs VALUES ('config:lastuserloggedin', 'usr_11111111-1111-1111-1111-111111111111');
             CREATE TABLE usr11111111111111111111111111111111_friend_log_current (user_id TEXT, display_name TEXT);
             INSERT INTO usr11111111111111111111111111111111_friend_log_current VALUES ('usr_22222222-2222-2222-2222-222222222222', 'Friend'), ('bad', 'x');",
        )
        .unwrap();
        let me = vrcx_account(&db).unwrap();
        assert_eq!(me, "usr_11111111-1111-1111-1111-111111111111");
        assert_eq!(vrcx_friends(&db, &me), ["usr_22222222-2222-2222-2222-222222222222".to_string()].into());
    }

    /// CORE-10: VRCX's avatar feed is scanned once while its database is unchanged, again when it changed.
    #[test]
    fn last_pictures_are_read_again_only_when_vrcx_wrote() {
        let dir = std::env::temp_dir().join(format!("orbiters-vrcx-pictures-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("VRCX.sqlite3");
        let me = "usr_11111111-1111-1111-1111-111111111111";
        let table = format!("{}_feed_avatar", vrcx_table_prefix(me));
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE \"{table}\" (id INTEGER PRIMARY KEY, user_id TEXT, current_avatar_thumbnail_image_url TEXT);
             INSERT INTO \"{table}\" (user_id, current_avatar_thumbnail_image_url) VALUES ('usr_a', 'https://old'), ('usr_a', 'https://new'), ('usr_b', NULL);"
        ))
        .unwrap();
        let first = vrcx_last_pictures(&path, &db, me);
        assert_eq!((first["usr_a"].as_str(), first["usr_b"].as_str()), ("https://new", ""), "each person's last");
        assert!(std::sync::Arc::ptr_eq(&first, &vrcx_last_pictures(&path, &db, me)), "unchanged: not read again");
        let rows: String = (0..200).map(|i| format!("('usr_c', 'https://{i}{}'),", "x".repeat(200))).collect();
        db.execute_batch(&format!("INSERT INTO \"{table}\" (user_id, current_avatar_thumbnail_image_url) VALUES {} ('usr_a', 'https://newest');", rows)).unwrap();
        let again = vrcx_last_pictures(&path, &db, me);
        assert_eq!(again["usr_a"], "https://newest", "VRCX wrote: read again");
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Verifier (integration): one feed row without a person (NULL, as VRCX's schema allows) or with a number in place of
    /// text costs that row, not the whole friends' pictures (which made the launcher retry for ever, "busy").
    #[test]
    fn a_feed_row_without_a_person_costs_only_itself() {
        let dir = std::env::temp_dir().join(format!("orbiters-vrcx-null-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("VRCX.sqlite3");
        let me = "usr_11111111-1111-1111-1111-111111111111";
        let p = vrcx_table_prefix(me);
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE configs (key TEXT, value TEXT);
             INSERT INTO configs VALUES ('config:lastuserloggedin', '{me}');
             CREATE TABLE \"{p}_friend_log_current\" (user_id TEXT, display_name TEXT, trust_level TEXT);
             INSERT INTO \"{p}_friend_log_current\" VALUES ('usr_22222222-2222-2222-2222-222222222222', 'Kite', 'User');
             CREATE TABLE \"{p}_feed_online_offline\" (id INTEGER PRIMARY KEY, user_id TEXT, created_at TEXT);
             CREATE TABLE \"{p}_feed_avatar\" (id INTEGER PRIMARY KEY, user_id TEXT, current_avatar_thumbnail_image_url TEXT);
             INSERT INTO \"{p}_feed_avatar\" (user_id, current_avatar_thumbnail_image_url) VALUES
               (NULL, 'https://nobody'), ('usr_22222222-2222-2222-2222-222222222222', 'https://api.vrchat.cloud/k'), (X'07', 'https://number'), ('usr_33333333-3333-3333-3333-333333333333', X'05');"
        ))
        .unwrap();
        let pictures = vrcx_last_pictures_now(&path, &db, me).expect("read, not busy");
        assert_eq!(pictures.get("usr_22222222-2222-2222-2222-222222222222").map(String::as_str), Some("https://api.vrchat.cloud/k"));
        assert_eq!(pictures.get("usr_33333333-3333-3333-3333-333333333333").map(String::as_str), Some(""), "a picture that is not text: none");
        drop(db);
        let state = crate::launcher_local::vrcx_now(&path).expect("the launcher's read is not busy").expect("friends");
        assert_eq!(state.friends[0].look.icon, "https://api.vrchat.cloud/k");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Verifier (CORE-10): a new feed row is seen at once even when the files' length and time read the same.
    #[test]
    fn a_new_feed_row_is_seen_whatever_the_files_say() {
        let dir = std::env::temp_dir().join(format!("orbiters-vrcx-newest-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("VRCX.sqlite3");
        let me = "usr_11111111-1111-1111-1111-111111111111";
        let table = format!("{}_feed_avatar", vrcx_table_prefix(me));
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&format!("CREATE TABLE \"{table}\" (id INTEGER PRIMARY KEY, user_id TEXT, current_avatar_thumbnail_image_url TEXT); INSERT INTO \"{table}\" (user_id, current_avatar_thumbnail_image_url) VALUES ('usr_a', 'https://old');")).unwrap();
        let same = vec![Some((1, std::time::UNIX_EPOCH)), None];
        assert_eq!(last_pictures_stamped(&path, &db, me, same.clone()).unwrap()["usr_a"], "https://old");
        db.execute_batch(&format!("INSERT INTO \"{table}\" (user_id, current_avatar_thumbnail_image_url) VALUES ('usr_a', 'https://new');")).unwrap();
        assert_eq!(last_pictures_stamped(&path, &db, me, same).unwrap()["usr_a"], "https://new");
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_roster_counts_each_persons_last_event_however_busy_the_instance() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER);",
        )
        .unwrap();
        let here = "wrld_00000000-0000-4000-8000-000000000001:1~region(eu)";
        let event = |db: &Connection, at: u64, kind: &str, name: &str, id: Option<&str>, location: &str| {
            let at = time::OffsetDateTime::from_unix_timestamp(at as i64).unwrap().format(&time::format_description::well_known::Rfc3339).unwrap();
            db.execute("INSERT INTO gamelog_join_leave (created_at,type,display_name,location,user_id,time) VALUES (?1,?2,?3,?4,?5,0)", rusqlite::params![at, kind, name, location, id]).unwrap();
        };
        let base = 1_790_000_000;
        // Kite joins first and leaves just before the picture, after 20 000 others came and went.
        event(&db, base, "OnPlayerJoined", "Kite", Some("usr_k"), here);
        db.execute(
            "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 9999)
             INSERT INTO gamelog_join_leave (created_at,type,display_name,location,user_id,time)
             SELECT strftime('%Y-%m-%dT%H:%M:%SZ', ?1 + 1 + i, 'unixepoch'), kind, 'Crowd', ?2, 'usr_c' || i, 0
             FROM n, (SELECT 'OnPlayerJoined' AS kind UNION ALL SELECT 'OnPlayerLeft') ORDER BY i, kind",
            rusqlite::params![base as i64, here],
        )
        .unwrap();
        let late = base + 20_000;
        event(&db, late, "OnPlayerLeft", "Kite", Some("usr_k"), here);
        // Nova joins late and stays; a name without an id joins; Lark joins after the picture; Moss joins elsewhere.
        let nova = "usr_11111111-1111-1111-1111-111111111111";
        event(&db, late, "OnPlayerJoined", "Nova", Some(nova), here);
        event(&db, late, "OnPlayerJoined", "Wren", None, here);
        event(&db, late + 100, "OnPlayerJoined", "Lark", Some("usr_l"), here);
        event(&db, late, "OnPlayerJoined", "Moss", Some("usr_m"), "wrld_other:2");
        let mut people = instance_roster_in(&db, here, late + 10);
        people.sort_by(|a, b| a.1.cmp(&b.1));
        assert_eq!(people, [(Some(nova.to_string()), "Nova".to_string()), (None, "Wren".to_string())], "each with the id the recorder wrote");
        // Before Kite left, Kite was there.
        assert!(instance_people_in(&db, here, late - 1).contains(&"Kite".to_string()));
    }

    /// Batch 1215: a picture scan's 300 questions open each recorder's database once (it opened every one for each
    /// picture), with the same answers as a reading of its own.
    #[test]
    fn a_roster_reader_opens_each_recorder_once_for_a_whole_scan() {
        let root = std::env::temp_dir().join(format!("orbiters-roster-reader-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("VRCX.sqlite3");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER);").unwrap();
            let tx = db.unchecked_transaction().unwrap();
            for i in 0..300u64 {
                let at = time::OffsetDateTime::from_unix_timestamp(1_790_000_000 + i as i64 * 60).unwrap().format(&time::format_description::well_known::Rfc3339).unwrap();
                let location = format!("wrld_00000000-0000-4000-8000-000000000001:{}", i % 7);
                let kind = if i % 5 == 4 { "OnPlayerLeft" } else { "OnPlayerJoined" };
                tx.execute("INSERT INTO gamelog_join_leave (created_at,type,display_name,location,user_id,time) VALUES (?1,?2,?3,?4,?5,0)", rusqlite::params![at, kind, format!("P{}", i % 40), location, format!("usr_{}", i % 40)]).unwrap();
            }
            tx.commit().unwrap();
        }
        let mut reader = RosterReader::of(vec![path.clone(), root.join("absent.sqlite3")]);
        let direct = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut answered = 0;
        for i in 0..300u64 {
            let location = format!("wrld_00000000-0000-4000-8000-000000000001:{}", i % 7);
            let taken = 1_790_000_000 + i * 60 + 30;
            let mut want = instance_people_in(&direct, &location, taken);
            want.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
            want.dedup();
            let got = reader.people(&location, taken);
            assert_eq!(got.iter().collect::<BTreeSet<_>>(), want.iter().collect::<BTreeSet<_>>(), "picture {i}");
            answered += usize::from(!got.is_empty());
        }
        assert!(answered > 250, "the fixture has people: {answered}");
        assert_eq!(reader.opened, 1, "one database opened for the 300 pictures, the absent one never");
        drop((reader, direct));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn discovers_vrcx_vrcx0_both_and_custom_data_dir_pointer() {
        let root = std::env::temp_dir().join(format!("orbiters-discover-vrcx-{}", uuid::Uuid::new_v4()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert!(discover_vrcx_in(&root).is_empty());

        // VRCX alone
        std::fs::create_dir_all(root.join("VRCX")).unwrap();
        std::fs::write(root.join("VRCX").join("VRCX.sqlite3"), b"x").unwrap();
        let found = discover_vrcx_in(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].variant, VrcxVariant::Vrcx);

        // VRCX-0 added alongside VRCX
        std::fs::create_dir_all(root.join("VRCX-0")).unwrap();
        std::fs::write(root.join("VRCX-0").join("VRCX-0.sqlite3"), b"y").unwrap();
        let found = discover_vrcx_in(&root);
        assert_eq!(found.iter().map(|i| i.variant).collect::<Vec<_>>(), [VrcxVariant::Vrcx0, VrcxVariant::Vrcx]);

        // VRCX-0 custom data-dir pointer redirects to another folder
        let custom = root.join("custom-vrcx0");
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::write(custom.join("VRCX-0.sqlite3"), b"z").unwrap();
        std::fs::write(
            root.join("VRCX-0").join("VRCX-0.data-dir.json"),
            serde_json::json!({ "dataDir": custom.to_string_lossy() }).to_string(),
        )
        .unwrap();
        let found = discover_vrcx_in(&root);
        assert_eq!(found[0].variant, VrcxVariant::Vrcx0);
        assert_eq!(found[0].db_path, custom.join("VRCX-0.sqlite3"));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Both programs refuse to start while the folder they were moved to is not there (`crates/platform/src/app_paths.rs`
    /// `resolve_app_data_dir_from_args`): what lies in the usual one is from before the move.
    #[test]
    fn a_moved_folder_that_is_not_there_is_not_the_usual_one() {
        let root = std::env::temp_dir().join(format!("orbiters-moved-vrcx0-{}", uuid::Uuid::new_v4()));
        for name in ["VRCX-0", "VRCX-0-Nanashi"] {
            let folder = root.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("{name}.sqlite3")), b"old").unwrap();
            assert_eq!(discover_vrcx_in(&root).len(), 1);
            let pointer = folder.join("VRCX-0.data-dir.json");
            std::fs::write(&pointer, serde_json::json!({ "dataDir": root.join("on a drive") }).to_string()).unwrap();
            assert_eq!(discover_vrcx_in(&root), [], "{name}");
            // One that cannot be read is as none, to the programs too.
            std::fs::write(&pointer, "{").unwrap();
            assert_eq!(discover_vrcx_in(&root)[0].data_dir, folder, "{name}");
            std::fs::remove_dir_all(&folder).unwrap();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A name may hold any sign the system allows: the address SQLite gets is of that very file.
    #[test]
    fn the_address_of_a_file_is_of_that_file() {
        let root = std::env::temp_dir().join(format!("orbiters-uri-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("a")).unwrap();
        let names: &[&str] = if cfg!(windows) { &["a b", "a#b", "a%41", "é", "a&b=c"] } else { &["a b", "a#b", "a%41", "é", "a&b=c", "a?mode=rwc", "a\\b", "a/b"] };
        for name in names {
            let db = Connection::open(root.join(name)).unwrap();
            db.execute_batch("CREATE TABLE t (name TEXT)").unwrap();
            db.execute("INSERT INTO t VALUES (?1)", [name]).unwrap();
        }
        for name in names {
            let db = Connection::open_with_flags(sqlite_uri(&root.join(name), true), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI).unwrap();
            assert_eq!(db.query_row("SELECT name FROM t", [], |r| r.get::<_, String>(0)).unwrap(), *name);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn vrcx0_account_keys_owners_fallback_and_encrypted_cookies() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let me = "usr_11111111-1111-1111-1111-111111111111";
        let old = "usr_22222222-2222-2222-2222-222222222222";
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE configs (key TEXT PRIMARY KEY, value TEXT);
             INSERT INTO configs VALUES ('config:lastuserloggedin', '{old}'), ('config:vrcx_lastuserloggedin', '{me}');"
        ))
        .unwrap();
        assert_eq!(vrcx_account(&db).as_deref(), Some(me), "VRCX-0's own key wins over imported VRCX key");

        // Owners fallback when configs has no last-user key
        let db2 = Connection::open_in_memory().unwrap();
        db2.execute_batch(&format!(
            "CREATE TABLE owners (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL UNIQUE);
             INSERT INTO owners (user_id) VALUES ('{me}');"
        ))
        .unwrap();
        assert_eq!(vrcx_account(&db2).as_deref(), Some(me));

        // Encrypted VRCX-0 cookies are refused cleanly
        assert!(vrcx_cookies("enc1:AAAA").is_none());

        // Unencrypted VRCX-0 cookie_store NDJSON is parsed
        let ndjson = concat!(
            r#"{"raw_cookie":"auth=authcookie_vrcx0; Domain=.vrchat.cloud; Path=/","domain":{"Suffix":"vrchat.cloud"},"expires":"SessionEnd"}"#,
            "\n",
            r#"{"raw_cookie":"twoFactorAuth=tfa_vrcx0; Domain=api.vrchat.cloud; Path=/","domain":{"HostOnly":"api.vrchat.cloud"},"expires":"SessionEnd"}"#,
            "\n",
            r#"{"raw_cookie":"auth=evil; Domain=example.com; Path=/","domain":{"HostOnly":"example.com"},"expires":"SessionEnd"}"#
        );
        let b = vrcx_cookies(&STANDARD.encode(ndjson)).unwrap();
        assert_eq!((b.auth.as_str(), b.two_factor_auth.as_str()), ("authcookie_vrcx0", "tfa_vrcx0"));
    }

    #[test]
    fn readonly_open_tolerates_an_exclusive_lock_via_snapshot() {
        let dir = std::env::temp_dir().join(format!("orbiters-vrcx0-locked-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("VRCX-0.sqlite3");
        let me = "usr_11111111-1111-1111-1111-111111111111";
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch(&format!(
                "CREATE TABLE configs (key TEXT PRIMARY KEY, value TEXT);
                 INSERT INTO configs VALUES ('config:vrcx_lastuserloggedin', '{me}');"
            ))
            .unwrap();
        // Hold an EXCLUSIVE lock while N4N0 opens read-only.
        writer.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        let ro = open(&path).expect("snapshot fallback reads a locked database without blocking");
        assert_eq!(vrcx_account(&ro).as_deref(), Some(me));
        drop(ro);
        writer.execute_batch("COMMIT;").unwrap();
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
