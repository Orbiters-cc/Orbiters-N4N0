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
mod readonly_vfs;

/// Which VRCX family app an installation belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VrcxVariant {
    Vrcx0,
    Vrcx,
}

impl VrcxVariant {
    pub fn name(self) -> &'static str {
        match self {
            VrcxVariant::Vrcx0 => "VRCX-0",
            VrcxVariant::Vrcx => "VRCX",
        }
    }

    pub fn exe_name(self) -> &'static str {
        match self {
            VrcxVariant::Vrcx0 => "vrcx-0.exe",
            VrcxVariant::Vrcx => "VRCX.exe",
        }
    }

    pub fn db_file_name(self) -> &'static str {
        match self {
            VrcxVariant::Vrcx0 => "VRCX-0.sqlite3",
            VrcxVariant::Vrcx => "VRCX.sqlite3",
        }
    }

    pub fn database_app(self) -> crate::launcher::DatabaseApp {
        match self {
            VrcxVariant::Vrcx0 => crate::launcher::DatabaseApp::Vrcx0,
            VrcxVariant::Vrcx => crate::launcher::DatabaseApp::Vrcx,
        }
    }

    pub fn source(self) -> Source {
        match self {
            VrcxVariant::Vrcx0 => Source::Vrcx0,
            VrcxVariant::Vrcx => Source::Vrcx,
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
    Vrcnext,
    VrchatLog,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Vrcx => "VRCX",
            Source::Vrcx0 => "VRCX-0",
            Source::Vrcnext => "VRCNext",
            Source::VrchatLog => tr("VRChat's log"),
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

/// Keep the Windows file handles that make a live WAL readable without creating sidecars,
/// or keep a cleanly closed main file stable for an immutable read.
pub(crate) struct ReadOnlyDb {
    conn: Connection,
    #[cfg(windows)]
    _files: Vec<std::fs::File>,
}

impl Deref for ReadOnlyDb {
    type Target = Connection;
    fn deref(&self) -> &Connection { &self.conn }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

pub(crate) fn open(path: &Path) -> Option<ReadOnlyDb> {
    open_known(path).ok().flatten()
}

pub(crate) fn open_known(path: &Path) -> Result<Option<ReadOnlyDb>, crate::launcher_local::Busy> {
    let vrcx0 = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("VRCX-0.sqlite3"));
    let db = open_source(path, vrcx0).ok_or(crate::launcher_local::Busy)?;
    if vrcx0 && table_has_column(&db, "configs", "value") {
        use rusqlite::OptionalExtension;
        let version = db.query_row("SELECT value FROM configs WHERE key='config:vrcx_0_databaseversion'", [], |r| r.get::<_, String>(0)).optional(); // i18n: not shown (SQL)
        match version {
            Ok(None) => {} // Imported data: individual readers check their tables.
            Ok(Some(v)) if v.trim().parse::<u32>().is_ok_and(|n| n <= 18) => {}
            _ => return Ok(None),
        }
    }
    Ok(Some(db))
}

fn open_source(path: &Path, vrcx0: bool) -> Option<ReadOnlyDb> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    #[cfg(windows)]
    let mut files = Vec::new();
    let conn = if vrcx0 {
        let wal = sidecar(path, "-wal");
        let shm = sidecar(path, "-shm");
        #[cfg(not(windows))]
        let immutable = false;
        #[cfg(windows)]
        let immutable;
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let pin = |p: &Path, sharing| std::fs::OpenOptions::new().read(true).share_mode(sharing).open(p);
            // Existing WAL and index: allow concurrent writers, and prevent either name from
            // disappearing between our check and SQLite opening it (Windows uses OPEN_ALWAYS).
            if let (Ok(w), Ok(s)) = (pin(&wal, 3), pin(&shm, 3)) {
                files.extend([w, s]);
                immutable = false;
            } else {
                // A stopped WAL database can have neither sidecar. Only use immutable after
                // Windows proves no writer has the main file and prevents new ones for this read.
                files.push(pin(path, 1).ok()?);
                for companion in [wal, shm, sidecar(path, "-journal")] {
                    if companion.try_exists().ok()? { return None; }
                }
                immutable = true;
            }
        }
        #[cfg(not(windows))]
        {
            use std::io::Read;
            let mut header = [0; 20];
            std::fs::File::open(path).ok()?.read_exact(&mut header).ok()?;
            if header[19] == 2 && !(wal.is_file() && shm.is_file()) { return None; }
        }
        let raw = std::path::absolute(path).ok()?;
        let raw = raw.to_str()?.replace('\\', "/").replace('%', "%25").replace('?', "%3F").replace('#', "%23");
        let mode = if immutable { "immutable=1" } else { "readonly_shm=1" };
        let uri = format!("file:{raw}?mode=ro&{mode}");
        Connection::open_with_flags_and_vfs(uri, flags | OpenFlags::SQLITE_OPEN_URI, readonly_vfs::name()?).ok()?
    } else {
        Connection::open_with_flags(path, flags).ok()?
    };
    conn.busy_timeout(std::time::Duration::from_millis(100)).ok()?;
    conn.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;").ok()?; // i18n: not shown (SQL)
    conn.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(())).ok()?; // i18n: not shown (SQL)
    Some(ReadOnlyDb { conn, #[cfg(windows)] _files: files })
}

/// The folder these apps keep their own in: none of the person's where the app's folders were given (a test, a harness).
fn roaming() -> Option<PathBuf> {
    match crate::paths::others_folders_in_roots() {
        Some(r) => Some(r.config.clone()),
        None => orbiters_home::config_dir(),
    }
}

/// Resolves VRCX-0's active data folder from its default directory (`<roaming>/VRCX-0`), honouring
/// `VRCX-0.data-dir.json` (`{"dataDir": "..."}`) when present and pointing to an existing directory.
fn resolve_vrcx0_dir(default_dir: PathBuf) -> PathBuf {
    let pointer = default_dir.join("VRCX-0.data-dir.json");
    if let Ok(text) = std::fs::read_to_string(&pointer) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(custom) = v.get("dataDir").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                let path = PathBuf::from(custom);
                if path.is_dir() {
                    return path;
                }
            }
        }
    }
    default_dir
}

/// Discovers installed VRCX variants (`VRCX-0`, `VRCX`, or both) under `roaming`.
pub fn discover_vrcx_in(roaming: &Path) -> Vec<VrcxInstallation> {
    let mut found = Vec::new();
    let vrcx0 = VrcxInstallation::from_dir(VrcxVariant::Vrcx0, resolve_vrcx0_dir(roaming.join("VRCX-0")));
    if vrcx0.has_data() {
        found.push(vrcx0);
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
pub fn vrcx_session() -> Option<crate::vrchat_api::Borrowed> {
    classic_vrcx_session(&roaming()?)
}

fn classic_vrcx_session(roaming: &Path) -> Option<crate::vrchat_api::Borrowed> {
    let db = open(&roaming.join("VRCX").join("VRCX.sqlite3"))?;
    let value: String = db.query_row("SELECT value FROM cookies WHERE key = 'default'", [], |r| r.get(0)).ok()?; // i18n: not shown (SQL)
    vrcx_cookies(&value)
}

/// [`vrcx_session`] on the stored value.
pub fn vrcx_cookies(stored: &str) -> Option<crate::vrchat_api::Borrowed> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let bytes = STANDARD.decode(stored.trim()).ok()?;
    let list: Vec<serde_json::Value> = serde_json::from_slice(&bytes).ok()?;
    let mut auth = String::new();
    let mut two_factor = String::new();
    for cookie in &list {
        let text = |k: &str| cookie.get(k).and_then(serde_json::Value::as_str).unwrap_or_default();
        let domain = text("Domain").trim_start_matches('.'); // i18n: not shown (VRCX's JSON keys)
        if !(domain == "vrchat.cloud" || domain.ends_with(".vrchat.cloud") || domain == "vrchat.com" || domain.ends_with(".vrchat.com")) {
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

/// VRCX names its per-account tables after the account: `usr1339e525d75d…_friend_log_current`.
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
/// its one profile folder. Nothing else of that file is read.
pub(crate) fn vrcnext_account(dir: &Path) -> Option<String> {
    let bytes = std::fs::read(dir.join("settings.json")).ok();
    let settings: Option<serde_json::Value> = bytes.as_deref().map(|b| b.strip_prefix(&[0xEF_u8, 0xBB, 0xBF][..]).unwrap_or(b)).and_then(|b| serde_json::from_slice(b).ok());
    let active = settings.as_ref().and_then(|s| {
        let id = s.get("ActiveAccountId")?.as_str()?;
        s.get("Accounts")?.as_array()?.iter().find(|a| a.get("AccountId").and_then(serde_json::Value::as_str) == Some(id))?.get("UserId")?.as_str().map(str::to_string)
    });
    active.filter(|id| is_user_id(id)).or_else(|| match vrcnext_accounts(dir).as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    })
}

/// VRCNext keeps one profile folder per account it signed in with.
fn vrcnext_accounts(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir.join("Caches").join("Profiles"))
        .map(|entries| entries.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_user_id(n)).collect())
        .unwrap_or_default()
}

fn vrcnext_friends(dir: &Path) -> BTreeSet<String> {
    let Some(db) = open(&dir.join("VRCNData.db")) else { return BTreeSet::new() };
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
    out.sort_by_key(|f| f.name.to_lowercase());
    out
}

/// Reconstruct the roster at the picture's timestamp from VRCX's and VRCX-0's recorded joins/leaves, when retained locally.
pub fn instance_people(location: &str, taken: u64) -> Vec<String> {
    let mut roster = std::collections::BTreeMap::new();
    for (_, path) in vrcx_dbs() {
        if let Some(db) = open(&path) {
            collect_player_events(&db, location, taken, &mut roster);
        }
    }
    present_names(roster)
}

type LastPlayerEvents = std::collections::BTreeMap<String, (f64, Option<String>)>;

fn present_names(events: LastPlayerEvents) -> Vec<String> {
    events.into_values().filter_map(|(_, name)| name).collect::<BTreeSet<_>>().into_iter().collect()
}

/// Preserve leaves until both sources have been considered. An old imported join must
/// not put someone back in the picture after the other app recorded them leaving.
fn collect_player_events(db: &Connection, location: &str, taken: u64, roster: &mut LastPlayerEvents) {
    let Ok(mut q) = db.prepare(
        "SELECT type,display_name,user_id,julianday(created_at) FROM (SELECT type,display_name,user_id,created_at,ROW_NUMBER() OVER (PARTITION BY COALESCE(user_id,display_name) ORDER BY created_at DESC,id DESC) AS latest FROM gamelog_join_leave WHERE location=?1 AND type IN ('OnPlayerJoined','OnPlayerLeft') AND CAST(strftime('%s',created_at) AS INTEGER)<=?2) WHERE latest=1 LIMIT 20000", // i18n: not shown (SQL)
    ) else { return };
    let Ok(rows) = q.query_map(rusqlite::params![location, taken as i64], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, f64>(3)?))
    }) else { return };
    for (kind, name, id, at) in rows.flatten() {
        let id = id.unwrap_or_else(|| name.clone());
        if roster.get(&id).is_none_or(|(last, _)| at > *last) {
            roster.insert(id, (at, (kind == "OnPlayerJoined").then_some(name)));
        }
    }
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
                friends.extend(vrcnext_friends(dir));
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
    if log.is_none() && next.len() == 1 {
        return Some((next[0].clone(), Source::Vrcnext));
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
        // One profile VRCNext keeps is someone else's (favourites looked at): the log's own id stands.
        assert_eq!(choose(Some(me), None, &next(&[other])), Some((me.into(), Source::VrchatLog)));
        assert_eq!(choose(Some("usr_bad"), None, &[]), None);
    }

    #[test]
    fn ids_and_hashes() {
        assert!(is_user_id("usr_1339e525-d75d-4832-9104-98dd89287681"));
        assert!(!is_user_id("usr_1339E525-D75D-4832-9104-98DD89287681"), "VRChat writes them lowercase");
        assert!(!is_user_id("usr_1339e525"));
        assert!(!is_user_id("grp_1339e525-d75d-4832-9104-98dd89287681"));
        assert_eq!(vrcx_table_prefix("usr_1339e525-d75d-4832-9104-98dd89287681"), "usr1339e525d75d4832910498dd89287681");
        let h = friend_hash("usr_1339e525-d75d-4832-9104-98dd89287681");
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
        let tx = db.unchecked_transaction().unwrap();
        for i in 0..10_000u64 {
            event(&tx, base + 1 + i, "OnPlayerJoined", "Crowd", Some(&format!("usr_c{i}")), here);
            event(&tx, base + 1 + i, "OnPlayerLeft", "Crowd", Some(&format!("usr_c{i}")), here);
        }
        tx.commit().unwrap();
        let late = base + 20_000;
        event(&db, late, "OnPlayerLeft", "Kite", Some("usr_k"), here);
        // Nova joins late and stays; a name without an id joins; Lark joins after the picture; Moss joins elsewhere.
        event(&db, late, "OnPlayerJoined", "Nova", Some("usr_n"), here);
        event(&db, late, "OnPlayerJoined", "Wren", None, here);
        event(&db, late + 100, "OnPlayerJoined", "Lark", Some("usr_l"), here);
        event(&db, late, "OnPlayerJoined", "Moss", Some("usr_m"), "wrld_other:2");
        let mut roster = LastPlayerEvents::new();
        collect_player_events(&db, here, late - 1, &mut roster);
        assert!(present_names(roster.clone()).contains(&"Kite".to_string()));
        // A second source with newer rows removes Kite, even if an older source is read again afterwards.
        collect_player_events(&db, here, late + 10, &mut roster);
        collect_player_events(&db, here, late - 1, &mut roster);
        assert_eq!(present_names(roster), ["Nova", "Wren"]);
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

        let root = std::env::temp_dir().join(format!("orbiters-cookie-source-{}", uuid::Uuid::new_v4()));
        let dir = root.join("VRCX-0");
        std::fs::create_dir_all(&dir).unwrap();
        let db = Connection::open(dir.join("VRCX-0.sqlite3")).unwrap();
        db.execute_batch("CREATE TABLE cookies (key TEXT, value TEXT)").unwrap();
        let invented = STANDARD.encode(r#"[{"Domain":"api.vrchat.cloud","Name":"auth","Value":"fixture"}]"#);
        db.execute("INSERT INTO cookies VALUES ('default',?1)", [invented]).unwrap();
        drop(db);
        assert!(classic_vrcx_session(&root).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exclusive_writer_is_left_alone_and_a_later_read_recovers() {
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
        assert!(open(&path).is_none());
        writer.execute_batch("ROLLBACK;").unwrap();
        drop(writer);
        assert_eq!(vrcx_account(&open(&path).unwrap()).as_deref(), Some(me));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn future_schema_is_skipped_without_a_busy_error() {
        let dir = std::env::temp_dir().join(format!("orbiters-schema-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("VRCX-0.sqlite3");
        let writer = Connection::open(&path).unwrap();
        writer.execute_batch("CREATE TABLE configs(key TEXT, value TEXT); INSERT INTO configs VALUES ('config:vrcx_0_databaseversion','999')").unwrap();
        drop(writer);
        assert!(open_known(&path).unwrap().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_source_vfs_refuses_sqlites_create_and_write_requests() {
        let path = std::env::temp_dir().join(format!("vrcx-vfs-{}.sqlite3", uuid::Uuid::new_v4()));
        let native_writer = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE;
        let vfs = readonly_vfs::name().unwrap();
        assert!(Connection::open_with_flags_and_vfs(&path, native_writer, vfs).is_err());
        assert!(!path.exists());
        Connection::open(&path).unwrap().execute_batch("CREATE TABLE invented(id INTEGER)").unwrap();
        let reader = Connection::open_with_flags_and_vfs(&path, native_writer, vfs).unwrap();
        assert!(reader.execute("INSERT INTO invented VALUES (1)", []).is_err());
        drop(reader);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn reads_committed_wal_frames_while_the_writer_runs() {
        const READER: &str = "ORBITERS_TEST_VRCX0_WAL_READER";
        let child = std::env::var(READER).ok().and_then(|s| uuid::Uuid::parse_str(&s).ok());
        let id = child.unwrap_or_else(uuid::Uuid::new_v4);
        let dir = std::env::temp_dir().join(format!("orbiters-wal-{id}"));
        let path = dir.join("VRCX-0.sqlite3");
        if child.is_some() {
            let ro = open(&path).unwrap();
            assert_eq!(ro.query_row("SELECT count(*) FROM items", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
            return;
        }
        std::fs::create_dir(&dir).unwrap();
        let writer = Connection::open(&path).unwrap();
        writer.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE items (id INTEGER); INSERT INTO items VALUES (1); BEGIN; INSERT INTO items VALUES (2)").unwrap();
        let source_bytes = || {
            use std::io::{Read, Seek, SeekFrom};
            let mut index = std::fs::File::open(sidecar(&path, "-shm")).unwrap();
            // SQLite reserves bytes 120..=128 for OS locks, not data. Windows refuses a read
            // across a writer's lock. The WAL-index headers, read marks and all frames are tested.
            let mut bytes = vec![0; 120];
            index.read_exact(&mut bytes).unwrap();
            index.seek(SeekFrom::Start(129)).unwrap();
            index.read_to_end(&mut bytes).unwrap();
            [std::fs::read(&path).unwrap(), std::fs::read(sidecar(&path, "-wal")).unwrap(), bytes]
        };
        let before = source_bytes();
        let other_process = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "vrchat_accounts::tests::reads_committed_wal_frames_while_the_writer_runs", "--test-threads=6"])
            .env(READER, id.to_string()).status().unwrap();
        assert!(other_process.success());
        assert!(before == source_bytes(), "even the live WAL index must remain byte-for-byte unchanged");
        let ro = open(&path).unwrap();
        let count = || ro.query_row("SELECT count(*) FROM items", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count(), 1);
        assert!(ro.execute("INSERT INTO items VALUES (3)", []).is_err());
        writer.execute_batch("COMMIT").unwrap();
        assert_eq!(count(), 2);
        drop(ro);
        drop(writer);
        #[cfg(windows)]
        {
            let _closed = open(&path).unwrap();
            assert!(!sidecar(&path, "-wal").exists() && !sidecar(&path, "-shm").exists());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "reads this computer's VRCX and VRCNext"]
    fn reads_this_computer() {
        let local = read(None);
        println!("account found: {}, {} friends", local.account.is_some(), local.friends.len());
    }
}
