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
//! Everything in them was written by other people: shown, never acted on.

use crate::avatar_search::{Platform, PublicAvatar, Rank};
use crate::contracts::avatar_gun::{is_avatar_id, vrchat_picture};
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
    let mut record: Record = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let name = name.map(str::to_string).filter(|n| !n.trim().is_empty()).or_else(|| record.avatars.get(id).map(|(_, n)| n.clone())).unwrap_or_default();
    record.avatars.insert(id.to_string(), (now, name.chars().take(120).collect()));
    while record.avatars.len() > REMEMBERED {
        let Some(oldest) = record.avatars.iter().min_by_key(|(_, (at, _))| *at).map(|(id, _)| id.clone()) else { break };
        record.avatars.remove(&oldest);
    }
    if let Ok(bytes) = serde_json::to_vec(&record) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = crate::write_atomic(path, &bytes);
    }
}

/// N4N0's own record as it is: each avatar's id, when it was last put on (Unix seconds) and its name (batch 1201 A3: the
/// assistant's history of the owner).
pub fn own_record(path: &Path) -> Vec<(String, u64, String)> {
    let record: Record = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    record.avatars.into_iter().map(|(id, (at, name))| (id, at, name)).collect()
}

/// An avatar worn, as read: when last (Unix seconds, 0 when not said), and what is known of it.
struct Seen {
    at: i64,
    avatar: PublicAvatar,
    from: &'static str,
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

/// VRCX's or VRCX-0's history of the account `user` (every account's when none), newest first.
fn from_vrcx(db: &Connection, user: Option<&str>, app_name: &'static str) -> Vec<Seen> {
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
            if !is_avatar_id(&row[0]) || !(row[8].is_empty() || row[8] == "public") {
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
            out.push(Seen { at: unix(&row[1]), avatar, from: app_name });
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
    from_vrcx(db, Some(user), app_name).into_iter().map(|s| (s.at, s.avatar)).collect()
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
            seen.extend(from_vrcx(&db, user, app_name));
        }
    }
    finish(seen, own, |ids| vrcnext.and_then(crate::vrchat_accounts::open).map(|db| from_vrcnext(&db, ids)))
}

/// What was read, with N4N0's own record, newest first and each once, completed with `details` (VRCNext's knowledge).
fn finish(mut seen: Vec<Seen>, own: Option<&Path>, details: impl FnOnce(&[String]) -> Option<HashMap<String, PublicAvatar>>) -> Vec<PublicAvatar> {
    if let Some(record) = own.and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Record>(&b).ok()) {
        for (id, (at, name)) in record.avatars {
            if is_avatar_id(&id) {
                seen.push(Seen { at: at as i64, avatar: PublicAvatar { id, name, source: "Orbiters - N4N0".into(), ..PublicAvatar::default() }, from: "N4N0" }); // i18n: not shown (an app's name)
            }
        }
    }
    // Newest first, each once: what one app knows completes what another kept.
    seen.sort_by_key(|s| std::cmp::Reverse(s.at));
    let mut out: Vec<PublicAvatar> = Vec::new();
    for s in seen {
        match out.iter_mut().find(|a| a.id == s.avatar.id) {
            Some(known) => complete(known, &s.avatar),
            None => out.push(s.avatar),
        }
        let _ = s.from;
    }
    out.truncate(MOST);
    let ids: Vec<String> = out.iter().map(|a| a.id.clone()).collect();
    if let Some(known) = details(&ids) {
        out.retain_mut(|a| match known.get(&a.id) {
            Some(k) => {
                complete(a, k);
                true
            }
            None => true,
        });
    }
    // Nothing to show of one whose name nobody kept.
    out.retain(|a| !a.name.trim().is_empty());
    out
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
    use crate::history_store::Source as Stored;
    let store = user.and_then(crate::history_import::reader);
    let imported = |s: Stored| store.as_ref().filter(|c| crate::history_import::imported(c, s).is_some());
    let mut seen = Vec::new();
    // An imported public catalog remains readable after uninstalling its
    // recorder. A synchronized wear event alone says nothing about publicity.
    if let Some(conn) = store.as_ref() {
        for src in [Stored::Vrcx0, Stored::Vrcx] {
            let from = crate::history_import::app_name(src);
            seen.extend(crate::history_import::avatars_worn(conn, src).into_iter().map(|(at, avatar)| Seen { at, avatar, from }));
        }
    }
    for (variant, path) in crate::vrchat_accounts::vrcx_dbs() {
        let stored = match variant {
            crate::vrchat_accounts::VrcxVariant::Vrcx0 => Stored::Vrcx0,
            crate::vrchat_accounts::VrcxVariant::Vrcx => Stored::Vrcx,
        };
        if imported(stored).is_some() {
            continue;
        }
        if let Some(db) = crate::vrchat_accounts::open(&path) {
            seen.extend(from_vrcx(&db, user, variant.name()));
        }
    }
    let vrcnext = crate::vrchat_accounts::vrcnext_dir().map(|d| d.join("VRCNData.db"));
    let from_store = imported(Stored::Vrcnext);
    finish(seen, Some(&record_path()), |ids| match from_store {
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
