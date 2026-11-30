//! Who is in game, where, with which status: what VRCX's and VRCNext's own event logs last wrote (stream V, 2026-11-30).
//!
//! Both keep VRChat's friend events as rows while they run (VRCX: `<account>_feed_online_offline`, `_feed_gps`,
//! `_feed_status`; VRCNext: `friend_events` of type `friend_online` / `friend_offline` / `friend_gps` / `friend_status` /
//! `friend_statusdesc`). VRCNext's `friends_cache.json`, which the list read before, can say every friend is offline while
//! its own event log has two dozen in game (seen on 2026-11-30 on the owner's computer): the presence comes from the logs.
//! A friend's newest row of each kind wins; the log is replayed on the list read from the same app ([`apply`]).
//!
//! How fresh: `as_of` is when the app last wrote (its files' time), and `following` whether it runs and still writes
//! ([`following`]). A copy that is not followed any more stops claiming anyone is in game after [`STALE_AFTER`]: a friend
//! who came online two days ago says nothing of now (batch 1129 B's lesson: a stale list must not look live).
use crate::launcher::*;
use crate::launcher_feed;
use std::collections::HashMap;
use std::path::Path;

/// A copy whose app stopped writing this long ago no longer says who is in game.
pub const STALE_AFTER: i64 = 30 * 60;
/// An app that runs but wrote nothing for this long is not taken as following VRChat (its own session may have ended).
pub const QUIET_AFTER: i64 = 30 * 60;
/// Where it cannot be known whether the app runs (not Windows), a write this recent counts as following.
pub const RECENT: i64 = 5 * 60;
/// How far back VRCNext's log is read (its index on time makes this a few milliseconds); older rows say nothing of now.
pub const WINDOW: i64 = 7 * 24 * 3600;

/// One row of an event log.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Came online in game. VRCX writes where (`private`, `wrld_…:…`); VRCNext the status of that moment.
    Online { location: String, world: String, status: String },
    Offline,
    /// Went to a place (VRChat's location text), with its world's name and picture when the row has them.
    Place { location: String, world: String, picture: String },
    Status(String),
    StatusText(String),
}

/// What the log last said of one friend: each newest of its kind, with its time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// In game (`true`) or gone offline, and when.
    pub online: Option<(bool, i64)>,
    /// (when, location, world name, world picture).
    pub place: Option<(i64, String, String, String)>,
    pub status: Option<(i64, String)>,
    pub status_text: Option<(i64, String)>,
}

fn newer<T>(slot: &mut Option<(i64, T)>, at: i64, value: T) {
    if slot.as_ref().is_none_or(|(t, _)| at >= *t) {
        *slot = Some((at, value));
    }
}

fn set_place(seen: &mut Seen, at: i64, location: String, world: String, picture: String) {
    if seen.place.as_ref().is_none_or(|(t, ..)| at >= *t) {
        seen.place = Some((at, location, world, picture));
    }
}

/// Each friend's newest rows, in whatever order the rows come.
pub fn fold(rows: impl IntoIterator<Item = (String, i64, Event)>) -> HashMap<String, Seen> {
    let mut out: HashMap<String, Seen> = HashMap::new();
    for (id, at, event) in rows {
        if !crate::vrchat_accounts::is_user_id(&id) {
            continue;
        }
        let seen = out.entry(id).or_default();
        match event {
            Event::Online { location, world, status } => {
                if seen.online.is_none_or(|(_, t)| at >= t) {
                    seen.online = Some((true, at));
                }
                if !location.is_empty() {
                    set_place(seen, at, location, world, String::new());
                }
                if !status.is_empty() {
                    newer(&mut seen.status, at, status);
                }
            }
            Event::Offline => {
                if seen.online.is_none_or(|(_, t)| at >= t) {
                    seen.online = Some((false, at));
                }
            }
            Event::Place { location, world, picture } => set_place(seen, at, location, world, picture),
            Event::Status(s) => newer(&mut seen.status, at, s),
            Event::StatusText(s) => newer(&mut seen.status_text, at, s),
        }
    }
    out
}

/// Whether a copy written at `as_of` follows VRChat at `now`: its app runs (`runs`, `None` where it cannot be known) and
/// wrote lately.
pub fn following(runs: Option<bool>, as_of: i64, now: i64) -> bool {
    match runs {
        Some(true) => now - as_of < QUIET_AFTER,
        Some(false) => false,
        None => now - as_of < RECENT,
    }
}

/// The log replayed on a list read from the same app: presence, place and status of each friend it knows, then the
/// sections again. A copy neither followed nor recent ([`STALE_AFTER`]) only adds when people were last seen.
pub fn apply(state: &mut LauncherState, seen: &HashMap<String, Seen>, as_of: i64, following: bool, now: i64) {
    let live = following || now - as_of < STALE_AFTER;
    for friend in &mut state.friends {
        let Some(s) = seen.get(&friend.id) else { continue };
        match s.online {
            Some((false, at)) => {
                friend.last_seen = friend.last_seen.max(Some(at));
                if live {
                    friend.presence = Presence::Offline;
                    friend.whereabouts = Whereabouts::Offline;
                    friend.status = Status::Offline;
                }
            }
            Some((true, at)) if live => {
                friend.presence = Presence::InGame;
                friend.last_seen = friend.last_seen.max(Some(at));
                // A place from before this coming online is the last session's.
                friend.whereabouts = match s.place.as_ref().filter(|(t, ..)| *t >= at) {
                    Some((_, location, world, picture)) => match launcher_feed::whereabouts(location) {
                        Whereabouts::World(mut place) => {
                            place.world_name = world.clone();
                            if picture.starts_with("https://") {
                                place.world_picture = picture.clone();
                            }
                            Whereabouts::World(place)
                        }
                        Whereabouts::Private => Whereabouts::Private,
                        Whereabouts::Traveling => Whereabouts::Traveling,
                        _ => Whereabouts::Unknown,
                    },
                    None => Whereabouts::Unknown,
                };
                // A status said before is still theirs (it does not change by going offline and back).
                let status = s.status.as_ref().map(|(_, s)| launcher_feed::status(s)).filter(|s| *s != Status::Offline);
                friend.status = status.unwrap_or(match friend.status {
                    Status::Offline => Status::Active,
                    kept => kept,
                });
                if let Some((_, text)) = &s.status_text {
                    friend.status_text = text.clone();
                }
            }
            Some((true, at)) => friend.last_seen = friend.last_seen.max(Some(at)),
            None => {}
        }
    }
    let groups: Vec<(String, String)> = state.groups.iter().filter(|g| g.kind == GroupKind::Favourite).map(|g| (g.id.clone(), g.name.clone())).collect();
    launcher_feed::regroup(state, &groups);
}

/// Unix seconds now.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// A file's last write, Unix seconds (0: none).
pub fn written(path: &Path) -> i64 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

/// The newest write of a SQLite database: itself or its write-ahead log.
pub fn db_written(db: &Path) -> i64 {
    let mut wal = db.as_os_str().to_owned();
    wal.push("-wal");
    written(db).max(written(Path::new(&wal)))
}

/// [`runs`] for the readers; in unit tests never the computer's own programs (the owner's VRCX runs on this one).
pub fn app_runs(exe: &str) -> Option<bool> {
    if cfg!(test) { Some(false) } else { runs(exe) }
}

/// Whether a program of this name runs for anyone on this computer (`None`: cannot be known here). Only names are read,
/// nothing of the process is opened.
pub fn runs(exe: &str) -> Option<bool> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
        // SAFETY: a snapshot closed below, read with an entry of the size it says.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            let mut found = false;
            while more && !found {
                let length = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
                found = String::from_utf16_lossy(&entry.szExeFile[..length]).eq_ignore_ascii_case(exe);
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = windows::Win32::Foundation::CloseHandle(snapshot);
            Some(found)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        None
    }
}

/// A query of an app's table, `None` when the table or a column is not there (an older version of that app: nothing to
/// read, not "busy"); `Err` when the database could not be read now.
fn prepared<'a>(db: &'a rusqlite::Connection, sql: &str) -> Result<Option<rusqlite::Statement<'a>>, ()> {
    match db.prepare(sql) {
        Ok(q) => Ok(Some(q)),
        Err(e) if e.to_string().contains("no such") => Ok(None), // i18n: not shown (SQLite's error text)
        Err(_) => Err(()),
    }
}

/// VRCX's rows for `prefix` (its per-account table names): each friend's newest coming online or going offline, newest
/// place (the last 20 000 place rows: older ones are another session's) and newest status.
pub fn vrcx_rows(db: &rusqlite::Connection, prefix: &str) -> Option<Vec<(String, i64, Event)>> {
    let mut out = Vec::new();
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
    if let Some(mut q) = prepared(db, &format!("SELECT o.user_id, o.created_at, o.type, o.location, o.world_name FROM \"{prefix}_feed_online_offline\" o JOIN (SELECT user_id, MAX(id) AS m FROM \"{prefix}_feed_online_offline\" GROUP BY user_id) l ON o.id = l.m")).ok()? { // i18n: not shown (SQL)
        let rows = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?, text(r, 4)?))).ok()?;
        for row in rows {
            let (id, at, kind, location, world) = row.ok()?;
            let Some(at) = launcher_feed::seconds(&at) else { continue };
            let online = kind == "Online"; // i18n: not shown (VRCX's event type)
            out.push((id, at, if online { Event::Online { location, world, status: String::new() } } else { Event::Offline }));
        }
    }
    if let Some(mut q) = prepared(db, &format!("SELECT g.user_id, g.created_at, g.location, g.world_name FROM \"{prefix}_feed_gps\" g JOIN (SELECT user_id, MAX(id) AS m FROM \"{prefix}_feed_gps\" WHERE id > (SELECT MAX(id) FROM \"{prefix}_feed_gps\") - 20000 GROUP BY user_id) l ON g.id = l.m")).ok()? { // i18n: not shown (SQL)
        let rows = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?))).ok()?;
        for row in rows {
            let (id, at, location, world) = row.ok()?;
            let Some(at) = launcher_feed::seconds(&at) else { continue };
            out.push((id, at, Event::Place { location, world, picture: String::new() }));
        }
    }
    if let Some(mut q) = prepared(db, &format!("SELECT s.user_id, s.created_at, s.status, s.status_description FROM \"{prefix}_feed_status\" s JOIN (SELECT user_id, MAX(id) AS m FROM \"{prefix}_feed_status\" GROUP BY user_id) l ON s.id = l.m")).ok()? { // i18n: not shown (SQL)
        let rows = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?))).ok()?;
        for row in rows {
            let (id, at, status, description) = row.ok()?;
            let Some(at) = launcher_feed::seconds(&at) else { continue };
            out.push((id.clone(), at, Event::Status(status)));
            out.push((id, at, Event::StatusText(description)));
        }
    }
    Some(out)
}

/// VRCNext's `friend_events` of the last [`WINDOW`] before `now`.
pub fn vrcnext_rows(db: &rusqlite::Connection, now: i64) -> Option<Vec<(String, i64, Event)>> {
    let since = time::OffsetDateTime::from_unix_timestamp(now - WINDOW).ok()?;
    let since = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", since.year(), since.month() as u8, since.day(), since.hour(), since.minute(), since.second());
    let mut q = db
        .prepare("SELECT friend_id, timestamp, type, location, world_name, world_thumb, new_value FROM friend_events WHERE timestamp >= ?1 AND type IN ('friend_online', 'friend_offline', 'friend_gps', 'friend_status', 'friend_statusdesc')") // i18n: not shown (SQL)
        .ok()?;
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
    let rows = q.query_map([since], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?, text(r, 4)?, text(r, 5)?, text(r, 6)?))).ok()?;
    let mut out = Vec::new();
    for row in rows {
        let (id, at, kind, location, world, picture, value) = row.ok()?;
        let Some(at) = launcher_feed::seconds(&at) else { continue };
        let event = match kind.as_str() {
            "friend_online" => Event::Online { location, world, status: value },
            "friend_offline" => Event::Offline,
            "friend_gps" => Event::Place { location, world, picture },
            "friend_status" => Event::Status(value),
            "friend_statusdesc" => Event::StatusText(value),
            _ => continue,
        };
        out.push((id, at, event));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "usr_00000000-0000-4000-8000-000000000001";
    const B: &str = "usr_00000000-0000-4000-8000-000000000002";
    const C: &str = "usr_00000000-0000-4000-8000-000000000003";
    const W: &str = "wrld_00000000-0000-4000-8000-0000000000aa";
    const NOW: i64 = 1_795_000_000;

    fn list() -> LauncherState {
        let mut s = LauncherState::default();
        for (id, name) in [(A, "Nova"), (B, "Kite"), (C, "Lumen")] {
            s.friends.push(Friend { id: id.into(), name: name.into(), whereabouts: Whereabouts::Unknown, ..Friend::default() });
        }
        launcher_feed::regroup(&mut s, &[]);
        s
    }

    fn rows() -> Vec<(String, i64, Event)> {
        let place = |l: &str, w: &str| Event::Place { location: l.into(), world: w.into(), picture: "https://api.vrchat.cloud/w".into() };
        vec![
            // Nova: online, then a world (after), and an old place from the session before.
            (A.into(), NOW - 600, Event::Online { location: "private".into(), world: String::new(), status: String::new() }),
            (A.into(), NOW - 300, place(&format!("{W}:123~region(eu)"), "Sky Garden")),
            (A.into(), NOW - 9000, place(&format!("{W}:9~region(us)"), "Old")),
            (A.into(), NOW - 9000, Event::Status("ask me".into())),
            (A.into(), NOW - 9000, Event::StatusText("busy building".into())),
            // Kite: online two days ago, then offline an hour ago.
            (B.into(), NOW - 2 * 86400, Event::Online { location: String::new(), world: String::new(), status: "join me".into() }),
            (B.into(), NOW - 3600, Event::Offline),
            // Lumen: online, its only place from before.
            (C.into(), NOW - 60, Event::Online { location: String::new(), world: String::new(), status: "join me".into() }),
            (C.into(), NOW - 7200, place(&format!("{W}:1"), "Before")),
            ("not-an-id".into(), NOW, Event::Offline),
        ]
    }

    #[test]
    fn the_log_says_who_is_in_game_where_and_with_which_status() {
        let mut s = list();
        apply(&mut s, &fold(rows()), NOW - 30, true, NOW);
        let a = s.friend(A).unwrap();
        assert_eq!((a.presence, a.status, a.status_text.as_str()), (Presence::InGame, Status::AskMe, "busy building"));
        match &a.whereabouts {
            Whereabouts::World(p) => assert_eq!((p.world_id.as_str(), p.instance_id.as_str(), p.world_name.as_str(), p.world_picture.as_str()), (W, "123~region(eu)", "Sky Garden", "https://api.vrchat.cloud/w")),
            other => panic!("{other:?}"),
        }
        let b = s.friend(B).unwrap();
        assert_eq!((b.presence, b.whereabouts.clone(), b.status, b.last_seen), (Presence::Offline, Whereabouts::Offline, Status::Offline, Some(NOW - 3600)));
        let c = s.friend(C).unwrap();
        assert_eq!((c.presence, c.whereabouts.clone(), c.status), (Presence::InGame, Whereabouts::Unknown, Status::JoinMe), "a place from before coming online is not where they are");
        let in_game = s.groups.iter().find(|g| g.kind == GroupKind::InGame).unwrap();
        assert_eq!(in_game.members, [C.to_string(), A.to_string()], "join me before ask me");
    }

    #[test]
    fn a_copy_nobody_writes_any_more_claims_nobody_is_in_game() {
        let mut s = list();
        apply(&mut s, &fold(rows()), NOW - STALE_AFTER - 1, false, NOW);
        assert!(s.friends.iter().all(|f| f.presence == Presence::Offline), "VRCX closed long ago: no one shown in game from its last rows");
        assert_eq!(s.friend(B).unwrap().last_seen, Some(NOW - 3600), "when they were last seen still counts");
        assert_eq!(s.friend(C).unwrap().last_seen, Some(NOW - 60));
        // Closed a moment ago: still what it last said.
        let mut s = list();
        apply(&mut s, &fold(rows()), NOW - 120, false, NOW);
        assert_eq!(s.friend(A).unwrap().presence, Presence::InGame);
    }

    #[test]
    fn following_needs_the_app_running_and_writing() {
        assert!(following(Some(true), NOW - 60, NOW));
        assert!(!following(Some(true), NOW - QUIET_AFTER - 1, NOW), "running but silent for long: its own session may be over");
        assert!(!following(Some(false), NOW, NOW), "closed: a copy, whatever its time");
        assert!(following(None, NOW - 60, NOW) && !following(None, NOW - RECENT - 1, NOW));
    }

    #[test]
    fn rows_in_any_order_keep_the_newest_of_each_kind() {
        let seen = fold(vec![
            (A.into(), 10, Event::Offline),
            (A.into(), 30, Event::Online { location: "private".into(), world: String::new(), status: String::new() }),
            (A.into(), 20, Event::Offline),
            (A.into(), 5, Event::Status("busy".into())),
            (A.into(), 25, Event::Status("join me".into())),
        ]);
        let a = &seen[A];
        assert_eq!((a.online, a.status.clone(), a.place.as_ref().map(|p| p.1.as_str())), (Some((true, 30)), Some((25, "join me".into())), Some("private")));
    }

    /// The real queries on databases of the apps' own shapes (invented rows): VRCX's per-account tables and VRCNext's
    /// `friend_events`.
    #[test]
    fn the_queries_read_both_apps_tables() {
        let dir = std::env::temp_dir().join(format!("n4n0-seen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let x = rusqlite::Connection::open(dir.join("vrcx.sqlite3")).unwrap();
        let p = "usr00000000000040008000000000000099";
        x.execute_batch(&format!(
            "CREATE TABLE {p}_feed_online_offline (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, type TEXT, location TEXT, world_name TEXT, time INTEGER, group_name TEXT);
             CREATE TABLE {p}_feed_gps (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, location TEXT, world_name TEXT, previous_location TEXT, time INTEGER, group_name TEXT);
             CREATE TABLE {p}_feed_status (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, status TEXT, status_description TEXT, previous_status TEXT, previous_status_description TEXT);
             INSERT INTO {p}_feed_online_offline (created_at, user_id, type, location) VALUES ('2026-11-30T10:00:00.000Z', '{A}', 'Online', 'private'), ('2026-11-30T09:00:00.000Z', '{B}', 'Online', 'private'), ('2026-11-30T11:00:00.000Z', '{B}', 'Offline', 'private');
             INSERT INTO {p}_feed_gps (created_at, user_id, location, world_name) VALUES ('2026-11-30T10:05:00.000Z', '{A}', '{W}:5~region(eu)', 'Sky');
             INSERT INTO {p}_feed_status (created_at, user_id, status, status_description) VALUES ('2026-11-29T10:00:00.000Z', '{A}', 'busy', 'later');"
        ))
        .unwrap();
        let seen = fold(vrcx_rows(&x, p).unwrap());
        assert_eq!(seen[A].online.map(|o| o.0), Some(true));
        assert_eq!(seen[A].place.as_ref().map(|p| p.2.as_str()), Some("Sky"));
        assert_eq!(seen[A].status_text.as_ref().map(|s| s.1.as_str()), Some("later"));
        assert_eq!(seen[B].online.map(|o| o.0), Some(false));
        let n = rusqlite::Connection::open(dir.join("vrcn.db")).unwrap();
        n.execute_batch(&format!(
            "CREATE TABLE friend_events ( id TEXT PRIMARY KEY, type TEXT NOT NULL DEFAULT '', timestamp TEXT NOT NULL DEFAULT '', friend_id TEXT DEFAULT '', friend_name TEXT DEFAULT '', friend_image TEXT DEFAULT '', world_id TEXT DEFAULT '', world_name TEXT DEFAULT '', world_thumb TEXT DEFAULT '', location TEXT DEFAULT '', old_value TEXT DEFAULT '', new_value TEXT DEFAULT '' , left_at TEXT DEFAULT NULL, tracked INTEGER NOT NULL DEFAULT 0);
             INSERT INTO friend_events (id, type, timestamp, friend_id, new_value) VALUES ('1', 'friend_online', '2026-11-30T10:00:00.1234567Z', '{A}', 'ask me');
             INSERT INTO friend_events (id, type, timestamp, friend_id, location, world_name, world_thumb) VALUES ('2', 'friend_gps', '2026-11-30T10:01:00.0000000Z', '{A}', '{W}:7', 'Sky', 'https://api.vrchat.cloud/t');
             INSERT INTO friend_events (id, type, timestamp, friend_id) VALUES ('3', 'friend_offline', '2026-11-01T10:00:00.0000000Z', '{B}');"
        ))
        .unwrap();
        let now = launcher_feed::seconds("2026-11-30T12:00:00Z").unwrap();
        let seen = fold(vrcnext_rows(&n, now).unwrap());
        assert_eq!((seen[A].online.map(|o| o.0), seen[A].status.as_ref().map(|s| s.1.as_str())), (Some(true), Some("ask me")));
        assert_eq!(seen[A].place.as_ref().map(|p| p.3.as_str()), Some("https://api.vrchat.cloud/t"));
        assert!(!seen.contains_key(B), "a row older than the window says nothing");
        drop((x, n));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
