//! The avatars this computer saw the person wear (Public Avatars' "You wore", and its search; batch 1201 E round 4), read
//! only, never sent anywhere:
//!
//! - **VRCX** (`%APPDATA%\VRCX\VRCX.sqlite3`): each account's `<prefix>_avatar_history` (`avatar_id`, `created_at`; the
//!   prefix is the account's `usr_…` id without `_` and `-`), joined to VRCX's `cache_avatar` (name, maker, pictures,
//!   release status, dates, description).
//! - **N4N0** itself: from this version on, every avatar VRChat says over OSC the person put on (`/avatar/change`), with
//!   when, in `avatars-worn-history.json` beside the app's other data ([`remember`]).
//! - **VRCNext** keeps no history of the avatars worn (its log watcher follows names only, checked in its source
//!   2026-12-02); its `avatar_tracking` cache (`VRCNData.db`) completes what is known of an avatar by its id: platforms,
//!   ranks, styles, impostor, tags.
//!
//! Only avatars VRChat lists as public, or whose status these apps did not keep, are listed: Equip asks VRChat again anyway.
//! Home's Wearing ([`worn_by`], batch 1252) lists the person's own private uploads too, and those not named yet, with what VRChat
//! said of each kept beside N4N0's record ([`learn`]).
//! Everything in them was written by other people: shown, never acted on.

use crate::avatar_search::{Platform, PublicAvatar, Rank};
use crate::contracts::avatar_gun::{is_avatar_id, vrchat_picture};
use crate::locks::*;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// The most avatars listed.
pub const MOST: usize = 500;
/// The most remembered by N4N0 itself (the oldest go first).
const REMEMBERED: usize = 1000;

/// N4N0's own record: each avatar's last time worn (Unix seconds) and its name when known.
#[derive(Default, Serialize, Deserialize)]
struct Record {
    avatars: BTreeMap<String, (u64, String)>,
    /// What VRChat said of them ([`learn`]).
    #[serde(default)]
    facts: BTreeMap<String, Fact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last: Option<Last>,
}

/// The avatar worn last as far as N4N0 was told: by which account, and since when (Unix seconds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    pub avatar: String,
    pub user: Option<String>,
    pub at: u64,
}

/// What VRChat said of an avatar worn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fact {
    pub name: String,
    pub author_id: String,
    pub picture: String,
    pub private: bool,
    /// VRChat said the person cannot wear it any more.
    pub gone: bool,
}

/// An avatar worn, for Home's Wearing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WornAvatar {
    pub id: String,
    /// Empty while nobody said it.
    pub name: String,
    /// Its picture's address on VRChat; empty when not known.
    pub picture: String,
    /// When it was last put on (Unix seconds, 0 when not said).
    pub at: i64,
    /// VRChat said of it all a card shows: nothing to ask.
    pub known: bool,
    /// The person uploaded it.
    pub own: bool,
    /// VRChat said the person cannot wear it any more.
    pub gone: bool,
}

/// N4N0's record is read, changed and written by one at a time.
static RECORD: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn record_at(path: &Path) -> Record {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_record(path: &Path, record: &Record) {
    if let Ok(bytes) = serde_json::to_vec(record) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = crate::write_atomic(path, &bytes);
    }
}

/// What VRChat said of these avatars, kept in `path` (nothing written when it is known already).
pub fn learn(path: &Path, said: &[(String, Fact)]) {
    let _one = RECORD.locked();
    let mut record = record_at(path);
    let before = record.facts.clone();
    for (id, fact) in said.iter().filter(|(id, _)| is_avatar_id(id)) {
        let kept = record.facts.entry(id.clone()).or_default();
        if fact.name.trim().is_empty() {
            // Only whether it can be worn was said.
            kept.gone = fact.gone;
        } else {
            *kept = Fact { name: fact.name.trim().chars().take(120).collect(), ..fact.clone() };
        }
    }
    // Those of avatars no longer remembered go once there are many.
    if record.facts.len() > REMEMBERED {
        let avatars = &record.avatars;
        record.facts.retain(|id, _| avatars.contains_key(id) || said.iter().any(|s| s.0 == *id));
    }
    if record.facts != before {
        write_record(path, &record);
    }
}

/// Where N4N0 keeps its own record.
pub fn record_path() -> PathBuf {
    crate::paths::local_data_root().join("avatars-worn-history.json")
}

/// The avatar `id` is worn now (VRChat said so over OSC): remembered in `path`, with `name` when known.
pub fn remember(path: &Path, id: &str, name: Option<&str>, now: u64) {
    if !is_avatar_id(id) {
        return;
    }
    let _one = RECORD.locked();
    let mut record = record_at(path);
    let name = name.map(str::to_string).filter(|n| !n.trim().is_empty()).or_else(|| record.avatars.get(id).map(|(_, n)| n.clone())).unwrap_or_default();
    record.avatars.insert(id.to_string(), (now, name.chars().take(120).collect()));
    while record.avatars.len() > REMEMBERED {
        let Some(oldest) = record.avatars.iter().min_by_key(|(_, (at, _))| *at).map(|(id, _)| id.clone()) else { break };
        record.avatars.remove(&oldest);
    }
    write_record(path, &record);
}

/// `last` is what is worn now: kept in `path`, so that the next start knows it before anybody is asked. The same one worn on keeps
/// its time.
pub fn keep_last(path: &Path, last: Last) {
    let _one = RECORD.locked();
    let mut record = record_at(path);
    if is_avatar_id(&last.avatar) && !record.last.as_ref().is_some_and(|l| (&l.avatar, &l.user) == (&last.avatar, &last.user)) {
        record.last = Some(last);
        write_record(path, &record);
    }
}

/// What [`keep_last`] kept, or the newest of the record where that is newer.
pub fn last(path: &Path) -> Option<Last> {
    let record = record_at(path);
    let newest = record.avatars.iter().max_by_key(|(_, (at, _))| *at).map(|(id, (at, _))| Last { avatar: id.clone(), user: None, at: *at });
    let kept = record.last.filter(|l| is_avatar_id(&l.avatar));
    match (kept, newest) {
        (Some(k), Some(n)) if n.at > k.at && n.avatar != k.avatar => Some(n),
        (k, n) => k.or(n),
    }
}

/// N4N0's own record as it is: each avatar's id, when it was last put on (Unix seconds) and its name (batch 1201 A3: the
/// assistant's history of the owner).
pub fn own_record(path: &Path) -> Vec<(String, u64, String)> {
    record_at(path).avatars.into_iter().map(|(id, (at, name))| (id, at, name)).collect()
}

/// An avatar worn, as read: when last (Unix seconds, 0 when not said), and what is known of it.
struct Seen {
    at: i64,
    avatar: PublicAvatar,
}

/// VRCX's prefix of an account's tables.
pub fn vrcx_prefix(user: &str) -> String {
    user.chars().filter(|c| *c != '_' && *c != '-').collect()
}

/// ISO 8601 time to Unix seconds (its date, then its time of day when it reads).
fn unix(iso: &str) -> i64 {
    let day = crate::avatar_search::days(iso).unwrap_or(0) * 86400;
    let t = iso.get(11..19).unwrap_or("");
    let mut parts = t.split(':').map(|p| p.parse::<i64>().unwrap_or(0));
    day + parts.next().unwrap_or(0) * 3600 + parts.next().unwrap_or(0) * 60 + parts.next().unwrap_or(0)
}

/// Text from a row's column, empty when NULL.
fn text(r: &rusqlite::Row, i: usize) -> String {
    r.get::<_, Option<String>>(i).ok().flatten().unwrap_or_default()
}

/// VRCX's or VRCX-0's history of the account `user` (every account's when none), newest first: public ones, and `own`'s
/// private uploads.
fn from_vrcx(db: &Connection, user: Option<&str>, own: Option<&str>, app_name: &'static str) -> Vec<Seen> {
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE '%\\_avatar\\_history' ESCAPE '\\'") // i18n: not shown (SQL)
        .and_then(|mut q| q.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect()))
        .unwrap_or_default();
    let wanted = user.map(|u| format!("{}_avatar_history", vrcx_prefix(u)));
    let mut out = Vec::new();
    for table in tables.into_iter().filter(|t| wanted.as_ref().is_none_or(|w| w == t)) {
        // The table's name comes from VRCX's own schema; it is checked to be a plain word before it goes in the query.
        if !table.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let sql = format!(
            "SELECT h.avatar_id, h.created_at, c.name, c.author_id, c.author_name, c.description, c.thumbnail_image_url, c.image_url, c.release_status, c.created_at, c.updated_at FROM \"{table}\" h LEFT JOIN cache_avatar c ON c.id = h.avatar_id ORDER BY h.created_at DESC LIMIT {MOST}" // i18n: not shown (SQL)
        );
        let Ok(mut q) = db.prepare(&sql) else { continue };
        let rows = q.query_map([], |r| Ok((0..11).map(|i| text(r, i)).collect::<Vec<String>>()));
        for row in rows.into_iter().flatten().flatten() {
            if !is_avatar_id(&row[0]) || !(row[8].is_empty() || row[8] == "public" || own.is_some_and(|own| own == row[3])) {
                continue;
            }
            let thumbnail = [&row[6], &row[7]].into_iter().find(|u| vrchat_picture(u)).cloned().unwrap_or_default();
            let avatar = PublicAvatar {
                id: row[0].clone(),
                name: row[2].trim().chars().take(120).collect(),
                author_id: Some(row[3].clone()).filter(|a| a.starts_with("usr_") && a.len() <= 64).unwrap_or_default(),
                author: row[4].trim().chars().take(80).collect(),
                description: row[5].trim().chars().take(600).collect(),
                thumbnail,
                created: row[9].clone(),
                updated: row[10].clone(),
                source: app_name.into(),
                ..PublicAvatar::default()
            };
            out.push(Seen { at: unix(&row[1]), avatar });
        }
    }
    out
}

/// What VRCNext's `avatar_tracking` knows of these avatars, by id.
fn from_vrcnext(db: &Connection, ids: &[String]) -> HashMap<String, PublicAvatar> {
    let mut out = HashMap::new();
    let Ok(mut q) = db.prepare(
        "SELECT avatar_id, name, author_name, author_id, thumbnail_image_url, image_url, release_status, created_at, updated_at, description, tags, has_pc, has_quest, has_ios, has_impostor, pc_perf, quest_perf, ios_perf, style_primary, style_secondary FROM avatar_tracking WHERE avatar_id = ?1", // i18n: not shown (SQL)
    ) else {
        return out;
    };
    for id in ids {
        let Ok(row) = q.query_row([id], |r| {
            let flag = |i: usize| r.get::<_, Option<i64>>(i).ok().flatten().unwrap_or(0) != 0;
            Ok(((0..11).map(|i| text(r, i)).collect::<Vec<String>>(), [flag(11), flag(12), flag(13), flag(14)], [text(r, 15), text(r, 16), text(r, 17)], [text(r, 18), text(r, 19)]))
        }) else {
            continue;
        };
        let (t, [pc, quest, ios, impostor], ranks, styles) = row;
        if !(t[6].is_empty() || t[6] == "public") {
            continue;
        }
        let mut a = PublicAvatar {
            id: id.clone(),
            name: t[1].trim().chars().take(120).collect(),
            author: t[2].trim().chars().take(80).collect(),
            author_id: Some(t[3].clone()).filter(|a| a.starts_with("usr_") && a.len() <= 64).unwrap_or_default(),
            thumbnail: [&t[4], &t[5]].into_iter().find(|u| vrchat_picture(u)).cloned().unwrap_or_default(),
            created: t[7].clone(),
            updated: t[8].clone(),
            description: t[9].trim().chars().take(600).collect(),
            tags: serde_json::from_str::<Vec<String>>(&t[10]).unwrap_or_default().into_iter().take(64).collect(),
            impostor,
            styles: styles.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            source: "VRCNext".into(), // i18n: not shown (an app's name)
            ..PublicAvatar::default()
        };
        a.platforms.pc = pc;
        a.platforms.android = quest;
        a.platforms.ios = ios;
        for (platform, rank) in Platform::ALL.into_iter().zip(ranks) {
            if let Some(rank) = Rank::parse(&rank) {
                match platform {
                    Platform::Pc => a.performance.pc = Some(rank),
                    Platform::Android => a.performance.android = Some(rank),
                    Platform::Ios => a.performance.ios = Some(rank),
                }
            }
        }
        out.insert(id.clone(), a);
    }
    out
}

/// What VRCX or VRCX-0 (`app_name`) says `user` wore, with when (Home's import, batch 1214): what [`read_all`] reads.
pub fn vrcx_all(db: &Connection, user: &str, app_name: &'static str) -> Vec<(i64, PublicAvatar)> {
    from_vrcx(db, Some(user), None, app_name).into_iter().map(|s| (s.at, s.avatar)).collect()
}

/// Everything VRCNext's `avatar_tracking` knows (Home's import): what [`read_all`] completes avatars with.
pub fn vrcnext_all(db: &Connection) -> Vec<PublicAvatar> {
    let ids: Vec<String> = db
        .prepare("SELECT avatar_id FROM avatar_tracking") // i18n: not shown (SQL)
        .and_then(|mut q| q.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect()))
        .unwrap_or_default();
    from_vrcnext(db, &ids).into_values().collect()
}

/// The avatars worn, newest first, each once: from VRCX's database `vrcx`, N4N0's record `own`, completed from VRCNext's
/// database `vrcnext` (each optional); `user` the signed-in VRChat account, when known (VRCX's history of that account
/// alone; else every account's on this computer).
pub fn read(vrcx: Option<&Path>, vrcnext: Option<&Path>, own: Option<&Path>, user: Option<&str>) -> Vec<PublicAvatar> {
    let dbs: Vec<(&'static str, &Path)> = vrcx.into_iter().map(|p| ("VRCX", p)).collect();
    read_all(&dbs, vrcnext, own, user)
}

/// [`read`] across any number of VRCX / VRCX-0 databases (`(app_name, db_path)`), merging without duplicates.
pub fn read_all(vrcx_dbs: &[(&'static str, &Path)], vrcnext: Option<&Path>, own: Option<&Path>, user: Option<&str>) -> Vec<PublicAvatar> {
    let mut seen: Vec<Seen> = Vec::new();
    for &(app_name, path) in vrcx_dbs {
        if let Some(db) = crate::vrchat_accounts::open(path) {
            seen.extend(from_vrcx(&db, user, None, app_name));
        }
    }
    finish(seen, own, |ids| vrcnext.and_then(crate::vrchat_accounts::open).map(|db| from_vrcnext(&db, ids)))
}

/// What was read, with N4N0's own record, newest first and each once, completed with `details` (VRCNext's knowledge).
fn finish(seen: Vec<Seen>, own: Option<&Path>, details: impl FnOnce(&[String]) -> Option<HashMap<String, PublicAvatar>>) -> Vec<PublicAvatar> {
    let mut out: Vec<PublicAvatar> = gathered(seen, own, details).into_iter().map(|s| s.avatar).collect();
    // Nothing to show of one whose name nobody kept.
    out.retain(|a| !a.name.trim().is_empty());
    out
}

/// [`finish`] with when each was worn, those nobody named included.
fn gathered(mut seen: Vec<Seen>, own: Option<&Path>, details: impl FnOnce(&[String]) -> Option<HashMap<String, PublicAvatar>>) -> Vec<Seen> {
    if let Some(record) = own.and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Record>(&b).ok()) {
        for (id, (at, name)) in record.avatars {
            if is_avatar_id(&id) {
                seen.push(Seen { at: at as i64, avatar: PublicAvatar { id, name, source: "Orbiters - N4N0".into(), ..PublicAvatar::default() } }); // i18n: not shown (an app's name)
            }
        }
    }
    // Newest first, each once: what one app knows completes what another kept.
    seen.sort_by_key(|s| std::cmp::Reverse(s.at));
    let mut out: Vec<Seen> = Vec::new();
    for s in seen {
        match out.iter_mut().find(|o| o.avatar.id == s.avatar.id) {
            Some(known) => complete(&mut known.avatar, &s.avatar),
            None => out.push(s),
        }
    }
    out.truncate(MOST);
    let ids: Vec<String> = out.iter().map(|s| s.avatar.id.clone()).collect();
    if let Some(known) = details(&ids) {
        for s in &mut out {
            if let Some(k) = known.get(&s.avatar.id) {
                complete(&mut s.avatar, k);
            }
        }
    }
    out
}

/// What was read as Home's Wearing lists it for the account `user`, with what VRChat said (`own`'s [`Fact`]s): newest first, a
/// private avatar only when `user` uploaded it.
fn as_worn(seen: Vec<Seen>, own: Option<&Path>, user: Option<&str>) -> Vec<WornAvatar> {
    let facts = own.map(|p| record_at(p).facts).unwrap_or_default();
    seen.into_iter()
        .filter_map(|s| {
            let fact = facts.get(&s.avatar.id);
            let pick = |said: Option<&String>, read: String| said.filter(|f| !f.is_empty()).cloned().unwrap_or(read);
            let author = pick(fact.map(|f| &f.author_id), s.avatar.author_id);
            let mine = user.is_some_and(|u| u == author);
            if fact.is_some_and(|f| f.private) && !mine {
                return None;
            }
            let (name, picture) = (pick(fact.map(|f| &f.name), s.avatar.name), pick(fact.map(|f| &f.picture), s.avatar.thumbnail));
            let gone = fact.is_some_and(|f| f.gone);
            Some(WornAvatar { known: gone || (!name.trim().is_empty() && !picture.is_empty()), own: mine, gone, at: s.at, name, picture, id: s.avatar.id })
        })
        .collect()
}

/// The avatars worn for Home's Wearing (batch 1252), on this computer: [`read_here`]'s sources, with `user`'s own private uploads and
/// those nobody named yet.
pub fn worn_by(user: Option<&str>) -> Vec<WornAvatar> {
    let own = record_path();
    as_worn(gather_here(user, true), Some(&own), user)
}

/// What VRChat said of the avatar `id`, kept here.
pub fn fact_of(id: &str) -> Option<Fact> {
    record_at(&record_path()).facts.remove(id)
}

/// What `more` says that `a` does not.
fn complete(a: &mut PublicAvatar, more: &PublicAvatar) {
    let fill = |s: &mut String, t: &String| {
        if s.trim().is_empty() {
            *s = t.clone();
        }
    };
    fill(&mut a.name, &more.name);
    fill(&mut a.author, &more.author);
    fill(&mut a.author_id, &more.author_id);
    fill(&mut a.description, &more.description);
    fill(&mut a.thumbnail, &more.thumbnail);
    fill(&mut a.created, &more.created);
    fill(&mut a.updated, &more.updated);
    if !a.platforms.known() {
        a.platforms = more.platforms;
        a.performance = more.performance;
    }
    if a.tags.is_empty() {
        a.tags = more.tags.clone();
    }
    if a.styles.is_empty() {
        a.styles = more.styles.clone();
    }
    a.impostor |= more.impostor;
}

/// [`read`] on the person's own computer: VRCX-0's, VRCX's and VRCNext's folders where they keep them (none where the
/// app's folders were given, a test or a harness), and N4N0's record.
///
/// A recorder imported into the account's own history (Home's "Import database", batch 1214) is read from there, never
/// from its database again.
pub fn read_here(user: Option<&str>) -> Vec<PublicAvatar> {
    let mut out: Vec<PublicAvatar> = gather_here(user, false).into_iter().map(|s| s.avatar).collect();
    out.retain(|a| !a.name.trim().is_empty());
    out
}

/// [`read_here`], with `user`'s own private uploads when `private`.
fn gather_here(user: Option<&str>, private: bool) -> Vec<Seen> {
    use crate::history_store::Source as Stored;
    let store = user.and_then(crate::history_import::reader);
    let imported = |s: Stored| store.as_ref().filter(|c| crate::history_import::imported(c, s).is_some());
    let mut seen = Vec::new();
    // An imported public catalog remains readable after uninstalling its
    // recorder. A synchronized wear event alone says nothing about publicity.
    if let Some(conn) = store.as_ref() {
        for src in [Stored::Vrcx0, Stored::Vrcx0Nanashi, Stored::Vrcx] {
            seen.extend(crate::history_import::avatars_worn(conn, src).into_iter().map(|(at, avatar)| Seen { at, avatar }));
        }
    }
    for (variant, path) in crate::vrchat_accounts::vrcx_dbs() {
        let stored = variant.stored();
        if imported(stored).is_some() {
            continue;
        }
        if let Some(db) = crate::vrchat_accounts::open(&path) {
            seen.extend(from_vrcx(&db, user, user.filter(|_| private), variant.name()));
        }
    }
    let vrcnext = crate::vrchat_accounts::vrcnext_dir().map(|d| d.join("VRCNData.db"));
    let from_store = imported(Stored::Vrcnext);
    gathered(seen, Some(&record_path()), |ids| match from_store {
        Some(conn) => Some(crate::history_import::avatar_details(conn, Stored::Vrcnext, ids)),
        None => vrcnext.as_deref().and_then(crate::vrchat_accounts::open).map(|db| from_vrcnext(&db, ids)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: usize) -> String {
        format!("avtr_00000000-0000-4000-8000-{n:012}")
    }
    const ME: &str = "usr_00000000-0000-4000-8000-0000000000aa";

    fn vrcx(dir: &Path) -> PathBuf {
        let path = dir.join("VRCX.sqlite3");
        let db = Connection::open(&path).unwrap();
        let mine = format!("{}_avatar_history", vrcx_prefix(ME));
        db.execute_batch(&format!(
            "CREATE TABLE cache_avatar (id TEXT PRIMARY KEY, added_at TEXT, author_id TEXT, author_name TEXT, created_at TEXT, description TEXT, image_url TEXT, name TEXT, release_status TEXT, thumbnail_image_url TEXT, updated_at TEXT, version INTEGER);
             CREATE TABLE \"{mine}\" (avatar_id TEXT PRIMARY KEY, created_at TEXT, time INTEGER);
             CREATE TABLE usrother_avatar_history (avatar_id TEXT PRIMARY KEY, created_at TEXT, time INTEGER);"
        ))
        .unwrap();
        let cache = |n: usize, name: &str, status: &str| {
            db.execute(
                "INSERT INTO cache_avatar VALUES (?1, '', 'usr_m', 'Maker Of Foxes', '2024-01-01T00:00:00Z', 'made up', '', ?2, ?3, 'https://api.vrchat.cloud/api/1/image/file_x/1/256', '2026-11-01T00:00:00Z', 3)",
                (id(n), name, status),
            )
            .unwrap();
        };
        cache(1, "Paper Fox", "public");
        cache(2, "Private One", "private");
        cache(3, "Glass Cat", "public");
        for (n, at) in [(1, "2026-11-01T10:00:00Z"), (2, "2026-11-02T10:00:00Z"), (4, "2026-10-01T10:00:00Z")] {
            db.execute(&format!("INSERT INTO \"{mine}\" VALUES (?1, ?2, 0)"), (id(n), at)).unwrap();
        }
        db.execute("INSERT INTO usrother_avatar_history VALUES (?1, '2026-11-20T10:00:00Z', 0)", [id(3)]).unwrap();
        path
    }

    fn vrcnext(dir: &Path) -> PathBuf {
        let path = dir.join("VRCNData.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE avatar_tracking (avatar_id TEXT PRIMARY KEY, name TEXT, author_name TEXT, author_id TEXT, thumbnail_image_url TEXT, image_url TEXT, release_status TEXT, version INTEGER, created_at TEXT, updated_at TEXT, description TEXT, tags TEXT, has_pc INTEGER, has_quest INTEGER, has_impostor INTEGER, pc_perf TEXT, quest_perf TEXT, detail_cached_at TEXT, has_ios INTEGER, ios_perf TEXT, style_primary TEXT, style_secondary TEXT, impostor_version TEXT);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO avatar_tracking (avatar_id, name, author_name, author_id, release_status, tags, has_pc, has_quest, has_impostor, pc_perf, quest_perf, has_ios, ios_perf, style_primary, style_secondary) VALUES (?1, 'Paper Fox', 'Maker Of Foxes', 'usr_m', 'public', '[\"author_tag_fox\"]', 1, 1, 1, 'Good', 'Poor', 0, NULL, 'Furry', NULL)",
            [id(1)],
        )
        .unwrap();
        db.execute("INSERT INTO avatar_tracking (avatar_id, name, author_name, release_status, has_pc) VALUES (?1, 'Moss Golem', 'Moss & Stone', 'public', 1)", [id(4)]).unwrap();
        path
    }

    /// VRCX's history of the account (another account's left out when the account is known), completed by VRCNext's
    /// cache, with N4N0's own record; newest first, each once; private ones and unnamed ones left out.
    #[test]
    fn the_avatars_worn_come_from_vrcx_n4n0_and_vrcnext() {
        let dir = std::env::temp_dir().join(format!("orbiters-worn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (x, n) = (vrcx(&dir), vrcnext(&dir));
        let own = dir.join("avatars-worn-history.json");
        remember(&own, &id(5), Some("Neon Jelly"), unix("2026-11-30T00:00:00Z") as u64);
        remember(&own, &id(1), None, unix("2026-11-25T00:00:00Z") as u64);
        remember(&own, "not an avatar", Some("x"), 1);
        let worn = read(Some(&x), Some(&n), Some(&own), Some(ME));
        let names: Vec<&str> = worn.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Neon Jelly", "Paper Fox", "Moss Golem"], "newest first, each once; the private one out; another account's out");
        let fox = &worn[1];
        assert!(fox.platforms.pc && fox.platforms.android && fox.impostor, "VRCNext completes it");
        assert_eq!((fox.performance.pc, fox.styles.as_slice(), fox.author.as_str()), (Some(Rank::Good), ["Furry".to_string()].as_slice(), "Maker Of Foxes"));
        assert_eq!(fox.thumbnail, "https://api.vrchat.cloud/api/1/image/file_x/1/256");
        assert_eq!(worn[2].author, "Moss & Stone", "an avatar VRCX's cache does not name, named by VRCNext");
        let everyone = read(Some(&x), None, None, None);
        assert!(everyone.iter().any(|a| a.name == "Glass Cat"), "no account known: every account's on this computer");
        assert!(read(Some(&dir.join("none.sqlite3")), None, None, Some(ME)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What was worn last is known at the next start: the last word on it, or what was put on since by the record.
    #[test]
    fn the_one_worn_last_is_kept() {
        let dir = std::env::temp_dir().join(format!("orbiters-worn-last-{}", uuid::Uuid::new_v4()));
        let own = dir.join("worn.json");
        assert_eq!(last(&own), None);
        remember(&own, &id(1), None, 10);
        assert_eq!(last(&own), Some(Last { avatar: id(1), user: None, at: 10 }), "a record of an older version");
        let of = |n: usize, at| Last { avatar: id(n), user: Some(ME.into()), at };
        keep_last(&own, of(2, 20));
        keep_last(&own, of(2, 30));
        assert_eq!(last(&own), Some(of(2, 20)));
        keep_last(&own, Last { avatar: "local:sdk_test".into(), ..of(2, 40) });
        assert_eq!(last(&own), Some(of(2, 20)));
        // The rest of the record stays, and what it learnt later is newer.
        remember(&own, &id(3), None, 50);
        assert_eq!((last(&own).unwrap().avatar, own_record(&own).len()), (id(3), 2));
        std::fs::write(&own, b"{").unwrap();
        assert_eq!(last(&own), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Home's Wearing: the account's own private upload is there, another's is not; one nobody named is to be asked about, and what
    /// VRChat says of it is kept, that it is gone included.
    #[test]
    fn wearing_has_the_persons_own_private_uploads() {
        let dir = std::env::temp_dir().join(format!("orbiters-wearing-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let x = vrcx(&dir);
        let own = dir.join("avatars-worn-history.json");
        {
            let db = Connection::open(&x).unwrap();
            db.execute("UPDATE cache_avatar SET author_id = ?1 WHERE id = ?2", (ME, id(2))).unwrap();
        }
        remember(&own, &id(8), None, unix("2026-12-20T00:00:00Z") as u64);
        remember(&own, &id(9), None, unix("2026-12-19T00:00:00Z") as u64);
        let list = |user: &str| {
            let db = crate::vrchat_accounts::open(&x).unwrap();
            as_worn(gathered(from_vrcx(&db, Some(ME), Some(user), "VRCX"), Some(&own), |_| None), Some(&own), Some(user))
        };
        let names = |l: &[WornAvatar]| l.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
        let first = list(ME);
        assert_eq!(names(&first), ["", "", "Private One", "Paper Fox", ""], "newest first, the private upload of the account's own with them");
        assert!(first[2].own && first[2].known && !first[0].known && !first[3].own);
        learn(&own, &[(id(8), Fact { name: " Shy Robot ".into(), author_id: ME.into(), picture: "https://api.vrchat.cloud/p".into(), private: true, gone: false }), (id(9), Fact { name: "Theirs".into(), author_id: "usr_other".into(), private: true, ..Fact::default() }), (id(1), Fact { gone: true, ..Fact::default() })]);
        let second = list(ME);
        assert_eq!(names(&second), ["Shy Robot", "Private One", "Paper Fox", ""], "someone else's private one is out");
        assert!(second[0].own && second[0].known && second[2].gone && second[2].name == "Paper Fox", "gone is said, its name stays");
        assert_eq!(names(&list("usr_someone")), ["Paper Fox", ""], "another account sees none of these private ones");
        // Put on again: VRChat's word replaces the older one.
        learn(&own, &[(id(1), Fact::default())]);
        assert!(!list(ME)[2].gone);
        remember(&own, &id(8), None, unix("2026-12-21T00:00:00Z") as u64);
        assert_eq!(list(ME)[0].name, "Shy Robot", "worn again, still named");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vrcx_names_an_accounts_tables_without_its_separators() {
        assert_eq!(vrcx_prefix("usr_12ab-34cd"), "usr12ab34cd");
        assert_eq!(unix("1970-01-02T01:00:05Z"), 86400 + 3605);
    }

    #[test]
    fn merges_vrcx0_and_vrcx_avatar_histories_without_duplicates() {
        let dir = std::env::temp_dir().join(format!("orbiters-worn-vrcx0-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let x = vrcx(&dir);
        let x0 = dir.join("VRCX-0.sqlite3");
        let db = Connection::open(&x0).unwrap();
        let mine = format!("{}_avatar_history", vrcx_prefix(ME));
        db.execute_batch(&format!(
            "CREATE TABLE cache_avatar (id TEXT PRIMARY KEY, added_at TEXT, author_id TEXT, author_name TEXT, created_at TEXT, description TEXT, image_url TEXT, name TEXT, release_status TEXT, thumbnail_image_url TEXT, updated_at TEXT, version INTEGER);
             CREATE TABLE \"{mine}\" (avatar_id TEXT PRIMARY KEY, created_at TEXT, time INTEGER);"
        ))
        .unwrap();
        db.execute("INSERT INTO cache_avatar VALUES (?1, '', 'usr_m', 'Maker', '', '', '', 'Paper Fox', 'public', '', '', 1)", [id(1)]).unwrap();
        db.execute("INSERT INTO cache_avatar VALUES (?1, '', 'usr_m', 'Maker', '', '', '', 'Star Owl', 'public', '', '', 1)", [id(6)]).unwrap();
        db.execute(&format!("INSERT INTO \"{mine}\" VALUES (?1, '2026-12-01T10:00:00Z', 0)"), [id(1)]).unwrap();
        db.execute(&format!("INSERT INTO \"{mine}\" VALUES (?1, '2026-12-02T10:00:00Z', 0)"), [id(6)]).unwrap();
        drop(db);
        let worn = read_all(&[("VRCX-0", &x0), ("VRCX", &x)], None, None, Some(ME));
        let names: Vec<&str> = worn.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Star Owl", "Paper Fox"], "deduped across VRCX-0 and VRCX, newest first");
        assert_eq!(worn[0].source, "VRCX-0");
        assert_eq!(worn[1].thumbnail, "https://api.vrchat.cloud/api/1/image/file_x/1/256", "completed from VRCX");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
