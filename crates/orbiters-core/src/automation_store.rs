//! An account's automations kept in its history store (`history_store`, version 7, b1215/auto): the rules as their owner
//! (`orbiters_n4n0_core::automations`) writes them, and what they did with each invite request, one row a request so that a
//! request is answered once whatever restarts; and, since version 9 (b1237/automation), its flows (`orbiters_n4n0_core::flows`) and their runs,
//! in tables of their own beside them. Nothing here reads a rule's meaning; nothing leaves the computer.

/// The store's connection and error, for the app's service (it has no SQLite of its own).
pub use rusqlite::{Connection, Error};
use rusqlite::{params, OptionalExtension};

/// How many history rows are kept (the newest).
pub const LOG_KEPT: i64 = 500;

/// Every rule kept, by number: `(id, its JSON)`.
pub fn rules(conn: &Connection) -> rusqlite::Result<Vec<(u64, String)>> {
    let mut q = conn.prepare_cached("SELECT id, rule FROM automations ORDER BY id")?; // i18n: not shown (SQL)
    let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?)))?;
    rows.collect()
}

/// Keeps rule `id` as `json` (a new one, or in place of the one it was).
pub fn put(conn: &Connection, id: u64, json: &str) -> rusqlite::Result<()> {
    conn.execute("INSERT INTO automations (id, rule) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET rule = excluded.rule", params![id as i64, json])?; // i18n: not shown (SQL)
    Ok(())
}

/// Removes rule `id` (its history stays).
pub fn remove(conn: &Connection, id: u64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM automations WHERE id = ?1", params![id as i64])?; // i18n: not shown (SQL)
    Ok(())
}

/// Writes what was done with the request `request` (`entry`: its JSON). Whether it is new: a request already written is
/// left as it was. The oldest rows past [`LOG_KEPT`] go.
pub fn log(conn: &Connection, request: &str, at: i64, rule: u64, entry: &str) -> rusqlite::Result<bool> {
    let added = conn.execute("INSERT OR IGNORE INTO automation_log (request, at, rule, entry) VALUES (?1, ?2, ?3, ?4)", params![request, at, rule as i64, entry])? > 0; // i18n: not shown (SQL)
    if added {
        conn.execute("DELETE FROM automation_log WHERE at < (SELECT at FROM automation_log ORDER BY at DESC LIMIT 1 OFFSET ?1)", params![LOG_KEPT - 1])?; // i18n: not shown (SQL)
    }
    Ok(added)
}

/// Whether the request `request` was dealt with already.
pub fn logged(conn: &Connection, request: &str) -> bool {
    conn.query_row("SELECT 1 FROM automation_log WHERE request = ?1", [request], |_| Ok(())).optional().ok().flatten().is_some() // i18n: not shown (SQL)
}

/// The newest `n` history rows' JSON, newest first.
pub fn recent(conn: &Connection, n: usize) -> rusqlite::Result<Vec<String>> {
    let mut q = conn.prepare_cached("SELECT entry FROM automation_log ORDER BY at DESC, request LIMIT ?1")?; // i18n: not shown (SQL)
    let rows = q.query_map([n as i64], |r| r.get::<_, String>(0))?;
    rows.collect()
}

/// Every flow kept, by number: `(id, its JSON)` (`orbiters_n4n0_core::flows` reads them, those of a newer program included).
pub fn flows(conn: &Connection) -> rusqlite::Result<Vec<(u64, String)>> {
    let mut q = conn.prepare_cached("SELECT id, flow FROM flows ORDER BY id")?; // i18n: not shown (SQL)
    let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?)))?;
    rows.collect()
}

/// Keeps flow `id` as `json` (a new one, or in place of the one it was).
pub fn put_flow(conn: &Connection, id: u64, json: &str) -> rusqlite::Result<()> {
    conn.execute("INSERT INTO flows (id, flow) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET flow = excluded.flow", params![id as i64, json])?; // i18n: not shown (SQL)
    Ok(())
}

/// Removes flow `id` (its history stays).
pub fn remove_flow(conn: &Connection, id: u64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM flows WHERE id = ?1", params![id as i64])?; // i18n: not shown (SQL)
    Ok(())
}

/// What a flow's move to or from another program changes, all of it or nothing, and on the disk when this returns: the other
/// program's file is changed next, and the computer may stop between the two. `put` and `gone`: flows kept and removed; `meta`:
/// what else is kept with them.
pub fn keep_flows(conn: &Connection, put: &[(u64, String)], gone: &[u64], meta: &[(&str, String)]) -> rusqlite::Result<()> {
    // The store's own way leaves the last changes to the system to write.
    conn.execute_batch("PRAGMA synchronous = FULL")?; // i18n: not shown (SQL)
    let kept = (|| {
        let all = conn.unchecked_transaction()?;
        gone.iter().try_for_each(|id| remove_flow(&all, *id))?;
        put.iter().try_for_each(|(id, json)| put_flow(&all, *id, json))?;
        meta.iter().try_for_each(|(key, val)| crate::history_store::set_meta(&all, key, val))?;
        all.commit()
    })();
    let _ = conn.execute_batch("PRAGMA synchronous = NORMAL"); // i18n: not shown (SQL)
    kept
}

/// Every flow, what they did and what is kept with them under `keys` taken away, all of it or nothing: it is in another store now.
pub fn forget_flows(conn: &Connection, keys: &[&str]) -> rusqlite::Result<()> {
    let all = conn.unchecked_transaction()?;
    all.execute_batch("DELETE FROM flows; DELETE FROM flow_log;")?; // i18n: not shown (SQL)
    for key in keys {
        all.execute("DELETE FROM meta WHERE key = ?1", [key])?; // i18n: not shown (SQL)
    }
    all.commit()
}

/// Writes how a run of flow `flow` went, once a `key`; the oldest rows past [`LOG_KEPT`] go. Whether it is new.
pub fn log_flow(conn: &Connection, key: &str, at: i64, flow: u64, entry: &str) -> rusqlite::Result<bool> {
    let added = conn.execute("INSERT OR IGNORE INTO flow_log (key, at, flow, entry) VALUES (?1, ?2, ?3, ?4)", params![key, at, flow as i64, entry])? > 0; // i18n: not shown (SQL)
    if added {
        conn.execute("DELETE FROM flow_log WHERE at < (SELECT at FROM flow_log ORDER BY at DESC LIMIT 1 OFFSET ?1)", params![LOG_KEPT - 1])?; // i18n: not shown (SQL)
    }
    Ok(added)
}

/// Whether a flow ran for `key` already.
pub fn flow_logged(conn: &Connection, key: &str) -> bool {
    conn.query_row("SELECT 1 FROM flow_log WHERE key = ?1", [key], |_| Ok(())).optional().ok().flatten().is_some() // i18n: not shown (SQL)
}

/// The newest `n` runs' JSON, newest first.
pub fn recent_flows(conn: &Connection, n: usize) -> rusqlite::Result<Vec<String>> {
    let mut q = conn.prepare_cached("SELECT entry FROM flow_log ORDER BY at DESC, key LIMIT ?1")?; // i18n: not shown (SQL)
    let rows = q.query_map([n as i64], |r| r.get::<_, String>(0))?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flows_and_their_runs_are_kept() {
        let dir = std::env::temp_dir().join(format!("orbiters-flow-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let conn = crate::history_store::open(&dir.join("history.sqlite3")).unwrap();
        put_flow(&conn, 2, "b").unwrap();
        put_flow(&conn, 1, "a").unwrap();
        put_flow(&conn, 2, "c").unwrap();
        assert_eq!(flows(&conn).unwrap(), [(1, "a".to_string()), (2, "c".to_string())]);
        remove_flow(&conn, 1).unwrap();
        assert_eq!(flows(&conn).unwrap().len(), 1);
        assert!(rules(&conn).unwrap().is_empty(), "the rules are others");
        assert!(log_flow(&conn, "not_1", 5, 2, "x").unwrap() && !log_flow(&conn, "not_1", 6, 2, "y").unwrap());
        assert!(flow_logged(&conn, "not_1") && !logged(&conn, "not_1"));
        for i in 0..LOG_KEPT + 3 {
            log_flow(&conn, &format!("run-{i}"), 100 + i, 2, &format!("e{i}")).unwrap();
        }
        assert_eq!(recent_flows(&conn, 1).unwrap(), [format!("e{}", LOG_KEPT + 2)]);
        assert_eq!(conn.query_row("SELECT count(*) FROM flow_log", [], |r| r.get::<_, i64>(0)).unwrap(), LOG_KEPT);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_move_is_kept_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("orbiters-flow-moves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let conn = crate::history_store::open(&dir.join("history.sqlite3")).unwrap();
        put_flow(&conn, 1, "a").unwrap();
        keep_flows(&conn, &[(2, "b".into())], &[1], &[("moves", "x".into())]).unwrap();
        assert_eq!(flows(&conn).unwrap(), [(2, "b".to_string())]);
        assert_eq!(crate::history_store::meta(&conn, "moves").as_deref(), Some("x"));
        // The last of it fails: the first is not there either.
        conn.execute_batch("CREATE TEMP TRIGGER no BEFORE UPDATE ON main.meta BEGIN SELECT RAISE(FAIL, 'full'); END;").unwrap();
        assert!(keep_flows(&conn, &[(3, "c".into())], &[2], &[("moves", "y".into())]).is_err());
        assert_eq!(flows(&conn).unwrap(), [(2, "b".to_string())]);
        assert_eq!(conn.query_row("PRAGMA synchronous", [], |r| r.get::<_, i64>(0)).unwrap(), 1, "as the store has it");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A store of 0.3.17 and of the nightlies (version 8: rules and what they did, no flows) gets the flows' tables and keeps every
    /// rule and every line as it was. Then back: a program of version 8 opens a store with flows (it only looks whether the version
    /// is older than its own), reads and changes its rules, and the flows are there, untouched, when this one opens it again.
    #[test]
    fn a_store_goes_to_flows_and_back_and_loses_nothing() {
        let dir = std::env::temp_dir().join(format!("orbiters-flow-upgrade-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("history.sqlite3");
        let rule = r#"{"id":3,"account":"usr_me","trigger":{"on":"invite_request","from":[{"id":"usr_a","name":"Kira"}]},"made_at":7}"#;
        {
            let conn = crate::history_store::open(&path).unwrap();
            put(&conn, 3, rule).unwrap();
            log(&conn, "not_1", 10, 3, "answered").unwrap();
            conn.execute_batch("DROP TABLE flows; DROP TABLE flow_log; PRAGMA user_version = 8;").unwrap();
        }
        {
            let conn = crate::history_store::open(&path).unwrap();
            assert_eq!(rules(&conn).unwrap(), [(3, rule.to_string())]);
            assert_eq!(recent(&conn, 9).unwrap(), ["answered"]);
            assert!(flows(&conn).unwrap().is_empty());
            put_flow(&conn, 1, "flow").unwrap();
        }
        {
            // The older program's own statements, on the store as it is now.
            let conn = Connection::open(&path).unwrap();
            assert!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap() >= 8, "it migrates nothing");
            assert_eq!(rules(&conn).unwrap().len(), 1);
            put(&conn, 4, "another").unwrap();
            remove(&conn, 3).unwrap();
            assert!(log(&conn, "not_2", 11, 4, "by the older one").unwrap());
        }
        let conn = crate::history_store::open(&path).unwrap();
        assert_eq!(rules(&conn).unwrap(), [(4, "another".to_string())]);
        assert_eq!(flows(&conn).unwrap(), [(1, "flow".to_string())]);
        assert_eq!(recent(&conn, 9).unwrap().len(), 2);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rules_and_their_history_are_kept_and_a_request_is_written_once() {
        let dir = std::env::temp_dir().join(format!("orbiters-automation-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("history.sqlite3");
        let conn = crate::history_store::open(&path).unwrap();
        assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), crate::history_store::VERSION);
        put(&conn, 1, "{\"a\":1}").unwrap();
        put(&conn, 2, "{\"b\":2}").unwrap();
        put(&conn, 1, "{\"a\":3}").unwrap();
        assert_eq!(rules(&conn).unwrap(), vec![(1, "{\"a\":3}".to_string()), (2, "{\"b\":2}".to_string())]);
        remove(&conn, 1).unwrap();
        assert_eq!(rules(&conn).unwrap().len(), 1);
        assert!(log(&conn, "not_1", 10, 2, "first").unwrap());
        assert!(!log(&conn, "not_1", 11, 2, "again").unwrap(), "a request is answered once");
        assert!(logged(&conn, "not_1") && !logged(&conn, "not_2"));
        for i in 0..(LOG_KEPT + 5) {
            log(&conn, &format!("not_x{i}"), 100 + i, 2, &format!("e{i}")).unwrap();
        }
        let newest = recent(&conn, 3).unwrap();
        assert_eq!(newest, vec![format!("e{}", LOG_KEPT + 4), format!("e{}", LOG_KEPT + 3), format!("e{}", LOG_KEPT + 2)]);
        let count: i64 = conn.query_row("SELECT count(*) FROM automation_log", [], |r| r.get(0)).unwrap();
        assert_eq!(count, LOG_KEPT, "the oldest go");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Batch 1215: a store at version 6 (b1215/misc's `seen_worlds`, no automations) gets the automations' tables at its
    /// next opening and keeps what it had; a store at version 5 (neither) gets both.
    #[test]
    fn a_store_of_version_6_or_5_gets_what_it_lacks() {
        let table = |c: &Connection, name: &str| c.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |r| r.get::<_, i64>(0)).unwrap() == 1;
        let version = |c: &Connection| c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap();
        for (from, drop_sql) in [(6, "DROP TABLE flows; DROP TABLE flow_log; DROP TABLE automations; DROP TABLE automation_log;"), (5, "DROP TABLE flows; DROP TABLE flow_log; DROP TABLE automations; DROP TABLE automation_log; DROP TABLE seen_worlds;")] {
            let dir = std::env::temp_dir().join(format!("orbiters-automation-upgrade-{from}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let path = dir.join("history.sqlite3");
            {
                let conn = crate::history_store::open(&path).unwrap();
                if from == 6 {
                    conn.execute("INSERT INTO seen_worlds (world, first_at, last_at, looks) VALUES ('wrld_kept', 1, 2, 3)", []).unwrap();
                }
                conn.execute_batch(&format!("{drop_sql} PRAGMA user_version = {from};")).unwrap();
                assert!(!table(&conn, "automations"), "{from}: made without them");
            }
            let conn = crate::history_store::open(&path).unwrap();
            assert_eq!(version(&conn), crate::history_store::VERSION, "{from}");
            assert_eq!(crate::history_store::VERSION, 10);
            for name in ["automations", "automation_log", "seen_worlds", "flows", "flow_log"] {
                assert!(table(&conn, name), "{from}: {name}");
            }
            if from == 6 {
                let looks: i64 = conn.query_row("SELECT looks FROM seen_worlds WHERE world = 'wrld_kept'", [], |r| r.get(0)).unwrap();
                assert_eq!(looks, 3, "the worlds seen stay");
            }
            put(&conn, 1, "{}").unwrap();
            assert!(log(&conn, "not_1", 10, 1, "e").unwrap());
            drop(conn);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
