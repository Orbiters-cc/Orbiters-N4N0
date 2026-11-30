//! The friends list without a VRChat sign-in in N4N0: what VRCNext or VRCX already keep on this computer (read only, as
//! [`crate::vrchat_accounts`] does; nothing is written to their folders and no copy leaves this computer).
//!
//! - VRCNext (`%APPDATA%\VRCNext\Caches`): `friends_cache.json` (every friend as VRChat last described them, with
//!   `presence` game / web / offline, decorations, last seen) and `fav_friends_cache.json` (VRChat's favourite friend
//!   groups with their names, and who is in which). The richest: preferred.
//! - VRCX (`%APPDATA%\VRCX\VRCX.sqlite3`): the account's `friend_log_current` (names, trust), `notes`, the last
//!   avatar picture (`feed_avatar`), last seen (`feed_online_offline`), and VRCX's own local favourite groups
//!   (`favorite_friend`).
//!
//! Who is in game, where and with which status comes from each app's own event log ([`crate::launcher_seen`]), as fresh
//! as its files: VRCNext's `friends_cache.json` can say all are offline while its log has them in game. When both apps
//! keep a copy, the one that follows VRChat now (runs and writes) is shown, else the newer. Invites, boops and invite
//! requests still need N4N0's own sign-in ([`Possible`] says so).
use crate::launcher::*;
use crate::launcher_feed;
use serde_json::Value;
use std::path::Path;

fn modified(path: &Path) -> i64 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

/// A copy that exists but could not be read now (caught while its app rewrites it, its database busy): the list on
/// show stays, and the read is tried again soon, instead of the list emptying or switching to the other app's copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

/// The state from VRCNext's caches in `dir` (`…\VRCNext`), when there are friends in them.
pub fn vrcnext(dir: &Path) -> Option<LauncherState> {
    vrcnext_now(dir).ok().flatten()
}

/// [`vrcnext`], telling "no copy" (`Ok(None)`) from "a copy, not readable now" (`Err(Busy)`).
pub fn vrcnext_now(dir: &Path) -> Result<Option<LauncherState>, Busy> {
    let caches = dir.join("Caches");
    let file = caches.join("friends_cache.json");
    let bytes = match std::fs::read(&file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Busy),
    };
    // Half written (VRCNext rewriting it): not "no friends".
    let friends: Value = serde_json::from_slice(&bytes).map_err(|_| Busy)?;
    let favourites: Value = std::fs::read(caches.join("fav_friends_cache.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    // A friends list VRCNext wrote, even empty, is its account's list: a new account with no friends shows none, not
    // VRCX's older list. A file without that list says nothing.
    let listed = friends.get("friends").and_then(Value::as_array).is_some();
    let db_file = dir.join("VRCNData.db");
    let as_of = modified(&file).max(crate::launcher_seen::db_written(&db_file));
    let mut state = from_vrcnext(&friends, &favourites, as_of);
    let now = crate::launcher_seen::now();
    let following = crate::launcher_seen::following(crate::launcher_seen::app_runs("VRCNext.exe"), as_of, now);
    // The friends VRCNext looked at closely keep VRChat's own addresses of their picture and banner, and the note.
    if let Some(db) = crate::vrchat_accounts::open(&db_file) {
        if let Ok(mut q) = db.prepare("SELECT user_id, image, profile_banner_url, profile_note FROM user_tracking WHERE profile_is_friend = 1") { // i18n: not shown (SQL)
            // A NULL column (no banner) leaves that field empty, not the whole row out.
            let text = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
            let rows: Vec<[String; 4]> = q
                .query_map([], |r| Ok([text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?]))
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default();
            fill_from_tracking(&mut state, &rows);
        }
        // Owner feedback on 0.3.13-dev.12: VRCNext's cache names each picture by its own local server
        // (`http://localhost:…/imgcache/Users/<id>.png`), which is no VRChat address: 163 of 195 friends had none and
        // showed a letter. Its `image_versions` records the VRChat address each cached file came from (`Users/<id>`):
        // with it, the picture is found in VRCNext's own cache ([`crate::picture_sources`]) or N4N0's kept one.
        if let Ok(mut q) = db.prepare("SELECT key, url FROM image_versions WHERE key LIKE 'Users/usr_%'") { // i18n: not shown (SQL)
            let rows: Vec<(String, String)> = q
                .query_map([], |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, Option<String>>(1)?.unwrap_or_default())))
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default();
            fill_from_versions(&mut state, &rows);
        }
        if let Some(rows) = crate::launcher_seen::vrcnext_rows(&db, now) {
            crate::launcher_seen::apply(&mut state, &crate::launcher_seen::fold(rows), as_of, following, now);
        }
        // Round 2: the invites, requests and boops it recorded (its last two hours), and its worlds' names and pictures.
        if let Some(notes) = crate::launcher_seen::vrcnext_notes(&db, now) {
            crate::launcher_seen::apply_notes(&mut state, &notes, as_of, following, now);
        }
        let worlds = crate::launcher_seen::worlds_in(&db, true, &crate::launcher_seen::named_worlds(&state));
        crate::launcher_seen::fill_places(&mut state, &worlds);
    }
    let account = crate::vrchat_accounts::vrcnext_account(dir).unwrap_or_default();
    state.source = Source::Database { app: DatabaseApp::VrcNext, read_at: as_of, following, account };
    Ok((listed || !state.friends.is_empty()).then_some(state))
}

/// VRCNext's `image_versions` rows (`Users/<id>`, the VRChat address its cached picture came from) give the friends whose
/// picture is still not a VRChat address one.
pub fn fill_from_versions(state: &mut LauncherState, rows: &[(String, String)]) {
    let urls: std::collections::HashMap<&str, &str> = rows.iter().filter_map(|(k, u)| Some((k.strip_prefix("Users/")?, u.as_str()))).filter(|(_, u)| u.starts_with("https://")).collect();
    for f in &mut state.friends {
        if !f.look.icon.starts_with("https://") {
            if let Some(url) = urls.get(f.id.as_str()) {
                f.look.icon = url.to_string();
            }
        }
    }
}

/// VRCNext's `user_tracking` rows (id, picture, banner, note) fill what its friends cache left empty.
pub fn fill_from_tracking(state: &mut LauncherState, rows: &[[String; 4]]) {
    let at: std::collections::HashMap<String, usize> = state.friends.iter().enumerate().rev().map(|(i, f)| (f.id.clone(), i)).collect();
    for [id, picture, banner, note] in rows {
        if let Some(f) = at.get(id).map(|&i| &mut state.friends[i]) {
            if f.look.icon.is_empty() && picture.starts_with("https://") {
                f.look.icon = picture.clone();
            }
            if f.look.banner.is_empty() && banner.starts_with("https://") {
                f.look.banner = banner.clone();
            }
            if f.note.is_empty() {
                f.note = note.clone();
            }
        }
    }
}

/// [`vrcnext`] on the two files' contents.
pub fn from_vrcnext(friends: &Value, favourites: &Value, read_at: i64) -> LauncherState {
    let groups = launcher_feed::favourite_groups(favourites.get("groups").unwrap_or(&Value::Null));
    let mut members: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for f in favourites.get("friends").and_then(Value::as_array).into_iter().flatten() {
        let (user, group) = (f.get("favoriteId").and_then(Value::as_str), f.get("groupName").and_then(Value::as_str));
        if let (Some(user), Some(group)) = (user, group) {
            members.entry(user.to_string()).or_default().push(group.to_string());
        }
    }
    let mut state = LauncherState {
        source: Source::Database { app: DatabaseApp::VrcNext, read_at, following: false, account: String::new() },
        possible: Possible { play: true, ..Possible::default() },
        ..LauncherState::default()
    };
    for v in friends.get("friends").and_then(Value::as_array).into_iter().flatten() {
        // VRCNext's own names for VRChat's fields.
        let mut user = v.clone();
        for (theirs, vrchats) in [("lastLogin", "last_login"), ("lastActivity", "last_activity"), ("dateJoined", "date_joined")] {
            if let Some(x) = v.get(theirs) {
                user[vrchats] = x.clone();
            }
        }
        if let Some(image) = v.get("image") {
            user["currentAvatarThumbnailImageUrl"] = image.clone();
        }
        user["state"] = Value::String(match v.get("presence").and_then(Value::as_str) { Some("game") => "online", Some("web") => "active", _ => "offline" }.into());
        let Some(mut friend) = launcher_feed::friend(&user, false) else { continue };
        if let Some(seen) = v.get("lastSeen").and_then(Value::as_str).and_then(launcher_feed::seconds) {
            friend.last_seen = friend.last_seen.max(Some(seen));
        }
        // Decoration pictures VRCNext stores are addresses of its own local cache (`http://localhost…`): only VRChat's
        // own `https://` ones are kept (the controller resolves the ids otherwise).
        friend.look.nameplate = Some(v.get("nameplateUrl").and_then(Value::as_str).unwrap_or_default()).filter(|u| u.starts_with("https://")).unwrap_or_default().to_string();
        friend.look.icon_frame = Some(v.get("iconFrameUrl").and_then(Value::as_str).unwrap_or_default()).filter(|u| u.starts_with("https://")).unwrap_or_default().to_string();
        friend.favourite_groups = members.remove(&friend.id).unwrap_or_default();
        state.friends.push(friend);
    }
    launcher_feed::regroup(&mut state, &groups);
    state
}

/// The state from VRCX's database at `db` for the account it last signed in with.
pub fn vrcx(db: &Path) -> Option<LauncherState> {
    vrcx_now(db).ok().flatten()
}

/// [`vrcx`], telling "no database" (`Ok(None)`) from "a database, busy or failing now" (`Err(Busy)`): a query that fails
/// (SQLITE_BUSY while VRCX writes) no longer drops the notes, pictures or last seen of that round.
pub fn vrcx_now(db: &Path) -> Result<Option<LauncherState>, Busy> {
    if !db.is_file() {
        return Ok(None);
    }
    let connection = crate::vrchat_accounts::open(db).ok_or(Busy)?;
    let _ = connection.busy_timeout(std::time::Duration::from_millis(500));
    let Some(account) = crate::vrchat_accounts::vrcx_account(&connection) else { return Ok(None) };
    let prefix = crate::vrchat_accounts::vrcx_table_prefix(&account);
    let rows = |sql: String| -> Result<Vec<Vec<String>>, Busy> {
        let mut q = connection.prepare(&sql).map_err(|_| Busy)?;
        let n = q.column_count();
        let rows = q.query_map([], |r| (0..n).map(|i| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default)).collect::<Result<Vec<_>, _>>()).map_err(|_| Busy)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|_| Busy)
    };
    let friends = rows(format!("SELECT user_id, display_name, trust_level FROM \"{prefix}_friend_log_current\""))?; // i18n: not shown (SQL)
    let notes = rows(format!("SELECT user_id, note FROM \"{prefix}_notes\"")).unwrap_or_default(); // i18n: not shown (SQL)
    let pictures = crate::vrchat_accounts::vrcx_last_pictures_now(db, &connection, &account).ok_or(Busy)?;
    let seen = rows(format!("SELECT user_id, MAX(created_at) FROM \"{prefix}_feed_online_offline\" GROUP BY user_id"))?; // i18n: not shown (SQL)
    let favourites = rows("SELECT user_id, group_name FROM favorite_friend".into()).unwrap_or_default(); // i18n: not shown (SQL)
    let as_of = crate::launcher_seen::db_written(db);
    let mut state = from_vrcx(&friends, &notes, &pictures, &seen, &favourites, as_of);
    let now = crate::launcher_seen::now();
    let following = crate::launcher_seen::following(crate::launcher_seen::app_runs("VRCX.exe"), as_of, now);
    // Its feed (who came online, went where, with which status): a failing read is that round's, as for the rest.
    let log = crate::launcher_seen::vrcx_rows(&connection, &prefix).ok_or(Busy)?;
    crate::launcher_seen::apply(&mut state, &crate::launcher_seen::fold(log), as_of, following, now);
    // Round 2: the invites, requests and boops VRChat still listed for VRCX, and its worlds' names and pictures.
    let notes = crate::launcher_seen::vrcx_notes(&connection, &prefix, now).ok_or(Busy)?;
    crate::launcher_seen::apply_notes(&mut state, &notes, as_of, following, now);
    let worlds = crate::launcher_seen::worlds_in(&connection, false, &crate::launcher_seen::named_worlds(&state));
    crate::launcher_seen::fill_places(&mut state, &worlds);
    state.source = Source::Database { app: DatabaseApp::Vrcx, read_at: as_of, following, account: account.clone() };
    Ok((!state.friends.is_empty()).then_some(state))
}

/// [`vrcx`] on the rows read (`pictures`: each person's last avatar picture).
pub fn from_vrcx(
    friends: &[Vec<String>],
    notes: &[Vec<String>],
    pictures: &std::collections::HashMap<String, String>,
    seen: &[Vec<String>],
    favourites: &[Vec<String>],
    read_at: i64,
) -> LauncherState {
    // Each table looked up by id once (a person's first row, as a search from the top finds it), not searched for each friend.
    fn by_id(rows: &[Vec<String>]) -> std::collections::HashMap<&str, &str> {
        let mut map = std::collections::HashMap::new();
        for r in rows {
            if let Some(id) = r.first() {
                map.entry(id.as_str()).or_insert_with(|| r.get(1).map_or("", String::as_str));
            }
        }
        map
    }
    let (notes, seen) = (by_id(notes), by_id(seen));
    let mut groups_of: std::collections::HashMap<&str, Vec<String>> = std::collections::HashMap::new();
    for r in favourites {
        if let (Some(id), Some(group)) = (r.first(), r.get(1)) {
            groups_of.entry(id.as_str()).or_default().push(group.clone());
        }
    }
    let find = |map: &std::collections::HashMap<&str, &str>, id: &str| map.get(id).map(|s| s.to_string()).unwrap_or_default();
    let mut group_names: Vec<String> = favourites.iter().filter_map(|r| r.get(1)).filter(|g| !g.is_empty()).cloned().collect();
    group_names.sort();
    group_names.dedup();
    let groups: Vec<(String, String)> = group_names.into_iter().map(|g| (g.clone(), g)).collect();
    let mut state = LauncherState {
        source: Source::Database { app: DatabaseApp::Vrcx, read_at, following: false, account: String::new() },
        possible: Possible { play: true, ..Possible::default() },
        ..LauncherState::default()
    };
    for row in friends {
        let (Some(id), Some(name)) = (row.first(), row.get(1)) else { continue };
        if !crate::vrchat_accounts::is_user_id(id) {
            continue;
        }
        let trust = row.get(2).map(String::as_str).unwrap_or_default();
        let rank = match trust {
            "Trusted User" | "Veteran User" => Rank::TrustedUser,
            "Known User" => Rank::KnownUser,
            "User" => Rank::User,
            "New User" => Rank::NewUser,
            _ => Rank::Visitor,
        };
        let picture = pictures.get(id).cloned().unwrap_or_default();
        state.friends.push(Friend {
            id: id.clone(),
            name: if name.is_empty() { id.clone() } else { name.clone() },
            look: Look { icon: if picture.starts_with("https://") { picture } else { String::new() }, rank, ..Look::default() },
            whereabouts: Whereabouts::Unknown,
            last_seen: launcher_feed::seconds(&find(&seen, id)),
            note: find(&notes, id),
            favourite_groups: groups_of.get(id.as_str()).cloned().unwrap_or_default(),
            ..Friend::default()
        });
    }
    launcher_feed::regroup(&mut state, &groups);
    state
}

/// What there is without a sign-in: VRCNext's copy when it has friends, else VRCX's, else nothing.
pub fn read() -> LauncherState {
    read_now().unwrap_or_else(|Busy| nothing())
}

pub fn nothing() -> LauncherState {
    LauncherState { possible: Possible { play: true, ..Possible::default() }, ..LauncherState::default() }
}

/// [`read`], or `Err(Busy)` when the copy to show could not be read now: VRCNext's copy that is there but unreadable
/// does not fall to VRCX's (another list, other groups).
pub fn read_now() -> Result<LauncherState, Busy> {
    let mut state = choose(crate::vrchat_accounts::vrcnext_dir().map_or(Ok(None), |d| vrcnext_now(&d)), || crate::vrchat_accounts::vrcx_db().map_or(Ok(None), |d| vrcx_now(&d)))?;
    // VRCX's copy takes the worlds VRCNext knows too (VRCX keeps few: its `cache_world` is often empty).
    if matches!(state.source, Source::Database { app: DatabaseApp::Vrcx, .. }) {
        if let Some(db) = crate::vrchat_accounts::vrcnext_dir().and_then(|d| crate::vrchat_accounts::open(&d.join("VRCNData.db"))) {
            let worlds = crate::launcher_seen::worlds_in(&db, true, &crate::launcher_seen::named_worlds(&state));
            crate::launcher_seen::fill_places(&mut state, &worlds);
        }
    }
    Ok(state)
}

/// A friend's profile as `app` keeps it (stream V round 2): bio, its links, pronouns. VRCX: `<account>_user_profile`;
/// VRCNext: `user_tracking`. Read when the profile opens on a copy, one row.
pub fn profile_of(app: DatabaseApp, account: &str, id: &str) -> Option<(String, Vec<String>, String)> {
    let links = |text: String| serde_json::from_str::<Vec<String>>(&text).unwrap_or_default().into_iter().filter(|l| l.starts_with("https://")).take(8).collect::<Vec<_>>();
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
    match app {
        DatabaseApp::Vrcx => {
            let db = crate::vrchat_accounts::open(&crate::vrchat_accounts::vrcx_db()?)?;
            let prefix = crate::vrchat_accounts::vrcx_table_prefix(account);
            let sql = format!("SELECT bio, bio_links FROM \"{prefix}_user_profile\" WHERE user_id = ?1"); // i18n: not shown (SQL)
            let (bio, l) = db.query_row(&sql, [id], |r| Ok((text(r, 0)?, text(r, 1)?))).ok()?;
            Some((bio, links(l), String::new()))
        }
        DatabaseApp::VrcNext => {
            let db = crate::vrchat_accounts::open(&crate::vrchat_accounts::vrcnext_dir()?.join("VRCNData.db"))?;
            let sql = "SELECT profile_bio, profile_bio_links, profile_pronouns FROM user_tracking WHERE user_id = ?1"; // i18n: not shown (SQL)
            let (bio, l, pronouns) = db.query_row(sql, [id], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))).ok()?;
            Some((bio, links(l), pronouns))
        }
    }
}

/// What VRCX and VRCNext last wrote, as one number (their files' lengths and times, nothing opened): a change says a
/// read would find something new. Watching by this look on the list's own clock, no thread or handle on their folders.
pub fn stamp() -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut files = Vec::new();
    if let Some(db) = crate::vrchat_accounts::vrcx_db() {
        let mut wal = db.as_os_str().to_owned();
        wal.push("-wal");
        files.push(std::path::PathBuf::from(wal));
        files.push(db);
    }
    if let Some(dir) = crate::vrchat_accounts::vrcnext_dir() {
        files.push(dir.join("Caches").join("friends_cache.json"));
        files.push(dir.join("VRCNData.db-wal"));
        files.push(dir.join("VRCNData.db"));
    }
    for f in files {
        std::fs::metadata(&f).ok().map(|m| (m.len(), m.modified().ok())).hash(&mut h);
    }
    h.finish()
}

/// Of the two copies, the one that follows VRChat now (its app runs and writes), else the newer; VRCNext on a tie (it
/// keeps more of each friend). A copy caught busy is not swapped for the other app's list (another list, other groups)
/// unless that one follows VRChat now: the list on show stays and is read again soon.
pub fn choose(vrcnext: Result<Option<LauncherState>, Busy>, vrcx: impl FnOnce() -> Result<Option<LauncherState>, Busy>) -> Result<LauncherState, Busy> {
    fn rank(s: &LauncherState) -> (bool, i64) {
        match s.source {
            Source::Database { read_at, following, .. } => (following, read_at),
            _ => (false, i64::MIN),
        }
    }
    let following = |s: &Option<LauncherState>| s.as_ref().is_some_and(|s| rank(s).0);
    match (vrcnext, vrcx()) {
        (Ok(a), Ok(b)) => Ok(match (a, b) {
            (Some(a), Some(b)) => if rank(&b) > rank(&a) { b } else { a },
            (a, b) => a.or(b).unwrap_or_else(nothing),
        }),
        (Err(Busy), Ok(b)) if following(&b) => Ok(b.unwrap_or_else(nothing)),
        (Ok(a), Err(Busy)) if following(&a) => Ok(a.unwrap_or_else(nothing)),
        _ => Err(Busy),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const A: &str = "usr_00000000-0000-4000-8000-000000000001";
    const B: &str = "usr_00000000-0000-4000-8000-000000000002";

    #[test]
    fn vrcnexts_caches_give_the_sections_and_the_named_groups() {
        let friends = json!({"friends": [
            {"id": A, "displayName": "Nova", "image": "https://api.vrchat.cloud/a", "status": "join me", "statusDescription": "hi", "location": "wrld_00000000-0000-4000-8000-0000000000aa:1~region(eu)",
             "platform": "standalonewindows", "presence": "game", "tags": ["system_trust_veteran"], "lastLogin": "2026-11-18T08:00:00Z", "lastActivity": "", "nameplateUrl": "http://localhost:1/img", "nameplateEffect": "invt_1"},
            {"id": B, "displayName": "Kite", "image": "", "status": "offline", "location": "offline", "platform": "", "presence": "offline", "tags": [], "lastSeen": "2026-11-10T08:00:00Z"}
        ], "counts": {"game": 1, "web": 0, "offline": 1}});
        let favourites = json!({"friends": [{"favoriteId": A, "fvrtId": "fvrt_1", "groupName": "group_0"}],
            "groups": [{"name": "group_0", "displayName": "best", "type": "friend", "visibility": "private", "capacity": 150, "local": false}]});
        let s = from_vrcnext(&friends, &favourites, 5);
        assert_eq!(s.source, Source::Database { app: DatabaseApp::VrcNext, read_at: 5, following: false, account: String::new() });
        assert!(!s.possible.live_status && !s.possible.boop && !s.possible.invites && s.possible.play);
        let ids: Vec<(&str, &str, usize)> = s.groups.iter().map(|g| (g.id.as_str(), g.name.as_str(), g.members.len())).collect();
        assert_eq!(ids, [("group_0", "best", 1), ("in-game", "", 1), ("website", "", 0), ("offline", "", 1)]);
        let a = s.friend(A).unwrap();
        assert_eq!((a.status, a.look.rank, a.look.icon.as_str(), a.look.nameplate.as_str()), (Status::JoinMe, Rank::TrustedUser, "https://api.vrchat.cloud/a", ""));
        assert_eq!(s.friend(B).unwrap().last_seen, launcher_feed::seconds("2026-11-10T08:00:00Z"));
        let mut s = s;
        fill_from_tracking(&mut s, &[[B.into(), "https://api.vrchat.cloud/b".into(), "http://localhost/x".into(), "note".into()]]);
        let b = s.friend(B).unwrap();
        assert_eq!((b.look.icon.as_str(), b.look.banner.as_str(), b.note.as_str()), ("https://api.vrchat.cloud/b", "", "note"));
        // Owner feedback on dev.12: a friend whose picture VRCNext only names by its local server gets the VRChat address
        // its `image_versions` recorded; one with a VRChat address keeps it.
        let mut s = s;
        s.friends[0].look.icon = "http://localhost:57353/imgcache/Users/a.png?v=1".into();
        fill_from_versions(&mut s, &[(format!("Users/{A}"), "https://api.vrchat.cloud/api/1/image/file_a/2/256".into()), (format!("Users/{B}"), "https://api.vrchat.cloud/other".into()), ("Avatars/avtr_x".into(), "https://x".into())]);
        assert_eq!(s.friend(A).unwrap().look.icon, "https://api.vrchat.cloud/api/1/image/file_a/2/256");
        assert_eq!(s.friend(B).unwrap().look.icon, "https://api.vrchat.cloud/b");
    }

    #[test]
    fn vrcxs_rows_give_names_notes_and_its_own_groups() {
        let r = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let s = from_vrcx(
            &[r(&[A, "Nova", "Trusted User"]), r(&[B, "Kite", "User"]), r(&["bad", "x", ""])],
            &[r(&[A, "met at a meetup"])],
            &[(A.to_string(), "https://api.vrchat.cloud/a".to_string())].into_iter().collect(),
            &[r(&[B, "2026-11-10T08:00:00.000Z"])],
            &[r(&[A, "Close"])],
            9,
        );
        assert_eq!(s.friends.len(), 2);
        let a = s.friend(A).unwrap();
        assert_eq!((a.note.as_str(), a.look.rank, a.whereabouts.clone(), a.favourite_groups.clone()), ("met at a meetup", Rank::TrustedUser, Whereabouts::Unknown, vec!["Close".to_string()]));
        assert_eq!(s.groups[0].name, "Close");
        assert_eq!(s.friend(B).unwrap().last_seen, launcher_feed::seconds("2026-11-10T08:00:00Z"));
    }

    #[test]
    fn a_copy_caught_while_it_is_written_keeps_the_list_and_never_switches_app() {
        let dir = std::env::temp_dir().join(format!("n4n0-local-{}", std::process::id()));
        let caches = dir.join("Caches");
        std::fs::create_dir_all(&caches).unwrap();
        assert_eq!(vrcnext_now(&dir), Ok(None), "no copy: none");
        std::fs::write(caches.join("friends_cache.json"), b"{\"friends\": [{\"id\": \"usr_").unwrap();
        assert_eq!(vrcnext_now(&dir), Err(Busy), "half written: busy, not empty");
        let other = || Ok(Some(LauncherState { source: Source::Database { app: DatabaseApp::Vrcx, read_at: 1, following: false, account: String::new() }, ..LauncherState::default() }));
        assert_eq!(choose(Err(Busy), other), Err(Busy), "VRCNext busy: not VRCX's list instead");
        assert!(matches!(choose(Ok(None), other).unwrap().source, Source::Database { app: DatabaseApp::Vrcx, .. }));
        assert_eq!(choose(Ok(None), || Err(Busy)), Err(Busy));
        std::fs::write(caches.join("friends_cache.json"), b"{\"friends\": []}").unwrap();
        let empty = vrcnext_now(&dir).unwrap().expect("a valid empty list is VRCNext's list");
        assert!(empty.friends.is_empty());
        assert!(matches!(choose(Ok(Some(empty.clone())), other).unwrap().source, Source::Database { app: DatabaseApp::VrcNext, .. }), "not VRCX's older list");
        // VRCX runs and writes while VRCNext's copy is older or caught busy: VRCX's is the one that says who is in game now.
        let live = || Ok(Some(LauncherState { source: Source::Database { app: DatabaseApp::Vrcx, read_at: 1, following: true, account: String::new() }, ..LauncherState::default() }));
        assert!(matches!(choose(Ok(Some(empty)), live).unwrap().source, Source::Database { app: DatabaseApp::Vrcx, .. }));
        assert!(matches!(choose(Err(Busy), live).unwrap().source, Source::Database { app: DatabaseApp::Vrcx, .. }));
        assert_eq!(vrcx_now(&dir.join("none.sqlite3")), Ok(None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
