//! The reviews of 2026-12-24: names another recorder has, all that a tool makes in its database at its start, and another account's visits in it.

use super::*;

/// The worlds' names a tool's rows of the visits and of the friends' places have.
fn names(b: &Bench) -> Vec<String> {
    b.rows(&match b.found.tool {
        Tool::Vrcnext => "SELECT world_name FROM events WHERE type = 'instance_join' UNION SELECT world_name FROM friend_events WHERE type = 'friend_gps' UNION SELECT world_name FROM world_tracking".to_string(),
        _ => format!("SELECT world_name FROM gamelog_location UNION SELECT world_name FROM {U}_feed_gps"),
    })
}

/// A visit and a friend's place whose names VRChat had not said yet: a name another recorder has of the world stays out of the
/// tool's database, one N4N0 saw itself goes in.
#[test]
fn only_names_n4n0_saw_itself_go_into_another_tools_database() {
    for tool in TOOLS {
        for own in [false, true] {
            let mut b = Bench::new(tool);
            b.checked();
            let nameless = |mut e: Event| {
                e.b = String::new();
                e
            };
            b.stay(Tool::N4n0, T + MIN, 1200, "a", &[(1, 60, 600)]);
            b.store.execute("UPDATE stays SET name = ''", []).unwrap();
            for (source, at) in [(Tool::Vrcnext, T + 2 * MIN), (Tool::Vrcx0, T - 90 * 24 * HOUR), (Tool::Vrcx, T + 3 * MIN), (Tool::Vrcx0Nanashi, T + 3 * MIN)] {
                b.stay(source, at, 60, "a", &[(1, 0, 30)]);
            }
            b.store.execute("UPDATE stays SET name = 'Written by hand' WHERE source <> 0", []).unwrap();
            b.store.execute("UPDATE met SET name = 'Somebody else' WHERE source <> 0", []).unwrap();
            if own {
                b.stay(Tool::N4n0, T - 48 * HOUR, 60, "a", &[]);
            }
            b.journal(&[online(1, T + MIN, B), nameless(moved(1, T + 5 * MIN, B, A, 60))]);
            b.now = T + 24 * HOUR;
            b.wrote();
            assert_eq!(names(&b), [if own { "'World a'" } else { "''" }], "{tool:?}");
            let people = match tool {
                Tool::Vrcnext => "SELECT display_name FROM event_players UNION SELECT display_name FROM user_tracking WHERE display_name <> '' UNION SELECT friend_name FROM friend_events".to_string(),
                _ => format!("SELECT display_name FROM gamelog_join_leave UNION SELECT display_name FROM {U}_feed_gps UNION SELECT display_name FROM {U}_feed_online_offline"),
            };
            assert!(b.rows(&people).iter().all(|n| n == "'Friend 1'" || n == "'Me'"), "{tool:?}: {:?}", b.rows(&people));
        }
    }
}

/// VRCX-0-Nanashi's own statements for its settings, run at each of its starts (crates/persistence/src/config/repository.rs `ensure_config_table`
/// at bc1a4b5), as SQLite gets them.
fn nanashi_settings() -> String {
    let mut sql = String::from("CREATE TABLE IF NOT EXISTS config_local_changes (key TEXT PRIMARY KEY, changed_at INTEGER NOT NULL);");
    for (name, operation, row) in [("config_local_change_insert", "INSERT", "NEW"), ("config_local_change_update", "UPDATE OF value", "NEW"), ("config_local_change_delete", "DELETE", "OLD")] {
        let changed = if operation == "UPDATE OF value" { " AND OLD.value IS NOT NEW.value" } else { "" };
        sql += &format!("CREATE TRIGGER IF NOT EXISTS {name} AFTER {operation} ON configs WHEN substr(lower({row}.key), 1, 12) = 'config:vrcx_'{changed} BEGIN INSERT INTO config_local_changes (key, changed_at) VALUES ({row}.key, CAST(strftime('%s', 'now') AS INTEGER)) ON CONFLICT(key) DO UPDATE SET changed_at = excluded.changed_at; END;");
    }
    sql
}

/// The program made its database whole, wrote its settings, and N4N0 still knows it; a trigger of the same name that does something else is not known.
#[test]
fn what_nanashi_makes_at_its_start_is_known() {
    let mut b = Bench::new(Tool::Vrcx0Nanashi);
    b.db().execute_batch(&format!("{} INSERT INTO configs VALUES ('config:vrcx_theme', 'dark'); UPDATE configs SET value = 'light' WHERE key = 'config:vrcx_theme';", nanashi_settings())).unwrap();
    let was = b.rows("SELECT * FROM config_local_changes ORDER BY key");
    b.journal(&[online(1, T + MIN, A)]);
    b.now = T + HOUR;
    let done = b.pass();
    assert_eq!((done.standing, done.wrote), (Standing::UpToDate, 1));
    assert_eq!(b.rows("SELECT * FROM config_local_changes ORDER BY key"), was, "nothing of its settings is touched");
    b.db().execute_batch("DROP TRIGGER config_local_change_update; CREATE TRIGGER config_local_change_update AFTER UPDATE OF value ON configs BEGIN DELETE FROM gamelog_location; END;").unwrap();
    b.journal(&[online(2, T + HOUR, A)]);
    b.now += HOUR;
    assert_eq!(b.pass().standing, Standing::Cannot(Why::Layout));
}

const OF_VRCX0: [Tool; 2] = [Tool::Vrcx0, Tool::Vrcx0Nanashi];

/// A row of the tool's own for the account with the number `owner`.
fn their_visit(b: &Bench, at: i64, seconds: i64, owner: i64) {
    b.db()
        .execute("INSERT INTO gamelog_location (created_at, location, world_id, world_name, time, group_name, owner_id) VALUES (?1, ?2, 'wrld_a', 'World a', ?3, '', ?4)", params![b.moment(at), A, seconds * 1000, owner])
        .unwrap();
}

fn their_line(b: &Bench, at: i64, word: &str, name: &str, id: &str, owner: i64) {
    b.db()
        .execute("INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time, owner_id) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)", params![b.moment(at), word, name, A, id, owner])
        .unwrap();
}

/// The rows the account sees, as both programs ask for them (`owner_id IN (0, …)`).
fn sees(b: &Bench, account: &str, columns: &str, table: &str) -> Vec<String> {
    b.rows(&format!("SELECT {columns} FROM {table} WHERE owner_id IN (0, (SELECT id FROM owners WHERE user_id = '{account}')) ORDER BY created_at, {columns}"))
}

/// Another account was in the same instance at the time, by the tool's own rows: that says nothing of this account's visit.
#[test]
fn another_accounts_visit_is_not_this_accounts() {
    for tool in OF_VRCX0 {
        for known in [false, true] {
            let mut b = Bench::new(tool);
            b.checked();
            b.db().execute("INSERT INTO owners (user_id) VALUES (?1)", [who(9)]).unwrap();
            if known {
                b.db().execute("INSERT INTO owners (user_id) VALUES (?1)", [ME]).unwrap();
            }
            their_visit(&b, T + 2 * MIN, 600, 1);
            // Theirs too: who was there when they came in, and this account itself, seen by them.
            their_line(&b, T + 6 * MIN + 5_000, "OnPlayerJoined", "Friend 7", &who(7), 1);
            their_line(&b, T + 6 * MIN + 6_000, "OnPlayerJoined", "Me", ME, 1);
            b.stay(Tool::N4n0, T + 6 * MIN, 300, "a", &[(1, 0, 120)]);
            b.now = T + 25 * HOUR;
            assert_eq!(b.wrote(), 3, "{tool:?} {known}: the visit, and one person coming and going");
            assert_eq!(b.count("gamelog_location"), 2);
            assert_eq!(sees(&b, ME, "time", "gamelog_location"), ["300000"]);
            assert_eq!(sees(&b, &who(9), "time", "gamelog_location"), ["600000"]);
            b.keeper = Keeper::default();
            assert_eq!(b.wrote(), 0, "once");
        }
    }
}

/// Rows of nobody, from before the program kept whose they are, are shown to every account: a visit among them is there already.
#[test]
fn a_visit_of_nobody_is_there_already() {
    for tool in OF_VRCX0 {
        let mut b = Bench::new(tool);
        b.checked();
        their_visit(&b, T + 6 * MIN, 300, 0);
        b.stay(Tool::N4n0, T + 6 * MIN, 300, "a", &[(1, 0, 120)]);
        b.now = T + 25 * HOUR;
        assert_eq!(b.wrote(), 0, "{tool:?}");
        assert_eq!(sees(&b, ME, "time", "gamelog_location"), ["300000"]);
    }
}

/// Two accounts side by side: every row of the one has its fellow of the same second in the other's, which the tables take once. All of this
/// account's visit goes in all the same, each time within its second, and is told apart as the tool does it.
#[test]
fn two_accounts_in_the_same_second_both_have_their_visit() {
    for tool in OF_VRCX0 {
        // What of the other account's has the same key as a row of ours.
        for same in ["place", "person", "video"] {
            let mut b = Bench::new(tool);
            b.checked();
            b.db().execute("INSERT INTO owners (user_id) VALUES (?1)", [who(9)]).unwrap();
            their_visit(&b, T + if same == "place" { 0 } else { 30_000 }, 600, 1);
            if same == "person" {
                their_line(&b, T + 60_000, "OnPlayerJoined", "Friend 1", &who(1), 1);
                their_line(&b, T + 180_000, "OnPlayerLeft", "Friend 1", &who(1), 1);
            }
            b.db()
                .execute("INSERT INTO gamelog_video_play (created_at, video_url, video_name, video_id, location, display_name, user_id, owner_id) VALUES (?1, 'https://example.com/v', '', '', ?2, '', '', 1)", params![b.moment(T + if same == "video" { 90_000 } else { 91_000 }), A])
                .unwrap();
            b.stay(Tool::N4n0, T, 600, "a", &[(1, 60, 120)]);
            b.video(Tool::N4n0, T + 90_000, "https://example.com/v");
            b.now = T + 25 * HOUR;
            assert_eq!(b.wrote(), 4, "{tool:?} {same}");
            assert_eq!(sees(&b, ME, "time", "gamelog_location"), ["600000"], "{tool:?} {same}");
            assert_eq!(sees(&b, ME, "type, display_name, time", "gamelog_join_leave"), ["'OnPlayerJoined', 'Friend 1', 0", "'OnPlayerLeft', 'Friend 1', 120000"], "{tool:?} {same}");
            assert_eq!(sees(&b, ME, "video_url", "gamelog_video_play"), ["'https://example.com/v'"], "{tool:?} {same}");
            let second = sees(&b, ME, "substr(created_at, 1, 19)", "gamelog_location");
            assert_eq!(second, [format!("'{}'", &iso(T)[..19])], "{tool:?} {same}");
            if tool == Tool::Vrcx0Nanashi {
                assert_eq!(b.rows("SELECT DISTINCT length(event_discriminator) FROM gamelog_location ORDER BY 1"), ["0", "64"]);
            }
            b.keeper = Keeper::default();
            assert_eq!(b.wrote(), 0, "{tool:?} {same}: once");
        }
    }
}

/// N4N0 with two accounts of one person, side by side in an instance: each one's visit is written, whichever comes first.
#[test]
fn both_accounts_of_a_person_get_their_visits() {
    for tool in OF_VRCX0 {
        let mut b = Bench::new(tool);
        b.checked();
        b.db().execute("INSERT INTO owners (user_id) VALUES (?1)", [who(9)]).unwrap();
        b.stay(Tool::N4n0, T, 600, "a", &[(1, 60, 120)]);
        b.now = T + 25 * HOUR;
        assert_eq!(b.wrote(), 3);
        // The other account's own N4N0 history says the same of the same time.
        b.db().execute_batch("UPDATE gamelog_location SET owner_id = 1; UPDATE gamelog_join_leave SET owner_id = 1").unwrap();
        b.store.execute("DELETE FROM other_tools_done", []).unwrap();
        b.keeper = Keeper::default();
        assert_eq!(b.wrote(), 3, "{tool:?}");
        assert_eq!((b.count("gamelog_location"), b.count("gamelog_join_leave")), (2, 4));
    }
}

/// VRCX-0-Nanashi's tables as its own code made them (`vrcx-0-persistence` at bc1a4b5, run on an empty file), its settings changed and a visit of
/// its own added by its own statements between two passes.
#[test]
fn a_database_nanashi_made_itself_is_kept_up_to_date() {
    let mut b = Bench::new(Tool::Vrcx0Nanashi);
    b.found.path = b.dir.join("fresh.sqlite3");
    let db = b.db();
    db.execute_batch("PRAGMA journal_mode = WAL").unwrap();
    db.execute_batch(&include_str!("nanashi_made.sql").replace("{u}", U)).unwrap();
    assert_eq!(layout::differs(Tool::Vrcx0Nanashi, &db, ME).unwrap(), Vec::<String>::new());
    drop(db);
    b.journal(&[online(1, T + MIN, A)]);
    b.stay(Tool::N4n0, T + 6 * MIN, 300, "a", &[(1, 0, 120)]);
    b.now = T + 25 * HOUR;
    assert_eq!(b.wrote(), 4);
    let next = b.now;
    let db = b.db();
    db.execute_batch("INSERT INTO configs VALUES ('config:vrcx_theme', 'light'); UPDATE configs SET value = 'dark' WHERE key = 'config:vrcx_theme'; INSERT INTO configs VALUES ('config:vrcx_temp', 'one'); DELETE FROM configs WHERE key = 'config:vrcx_temp';").unwrap();
    db.execute(&format!("INSERT OR IGNORE INTO {U}_feed_online_offline (created_at, user_id, display_name, type, location, world_name, time, group_name) VALUES (?1, ?2, 'Friend 2', 'Online', ?3, 'World', 0, '')"), params![(next + MIN) / 1000, who(2), A]).unwrap();
    db.execute("INSERT OR IGNORE INTO gamelog_location (created_at, location, world_id, world_name, time, group_name, owner_id) VALUES (?1, ?2, 'wrld_b', 'Native', 60000, '', 1)", params![(next + MIN) / 1000, B]).unwrap();
    drop(db);
    let kept = |b: &Bench| (b.rows("SELECT * FROM config_local_changes ORDER BY key"), b.rows("SELECT * FROM gamelog_revision"));
    let was = kept(&b);
    b.journal(&[online(2, next + MIN, A), online(3, next + 2 * MIN, B)]);
    b.now += HOUR;
    b.keeper = Keeper::default();
    assert_eq!(b.wrote(), 1, "the tool has Friend 2 itself");
    assert_eq!((b.count(&format!("{U}_feed_online_offline")), b.count("gamelog_location")), (3, 2));
    assert_eq!(kept(&b), was, "its settings and its revision are as it left them");
    assert_eq!(b.wrote(), 0);
    assert_eq!(b.rows("PRAGMA quick_check"), ["'ok'"]);
}
