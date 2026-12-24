//! The review of 2026-12-24: names that came with a picked file, and all that a tool makes in its database at its start.

use super::*;

/// The worlds' names a tool's rows of the visits and of the friends' places have.
fn names(b: &Bench) -> Vec<String> {
    b.rows(&match b.found.tool {
        Tool::Vrcnext => "SELECT world_name FROM events WHERE type = 'instance_join' UNION SELECT world_name FROM friend_events WHERE type = 'friend_gps' UNION SELECT world_name FROM world_tracking".to_string(),
        _ => format!("SELECT world_name FROM gamelog_location UNION SELECT world_name FROM {U}_feed_gps"),
    })
}

/// A visit and a friend's place whose names VRChat had not said yet: a name another recorder or a picked file has of the world stays out of the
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
            for (source, at) in [(Tool::PhotoN, T + 2 * MIN), (Tool::Albums, T - 90 * 24 * HOUR), (Tool::Vrcx, T + 3 * MIN), (Tool::Vrcx0Nanashi, T + 3 * MIN)] {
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
