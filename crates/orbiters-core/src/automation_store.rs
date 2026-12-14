//! An account's automations kept in its history store (`history_store`, version 6, b1215/auto): the rules as their owner
//! (`orbiters_n4n0_core::automations`) writes them, and what they did with each invite request, one row a request so that a
//! request is answered once whatever restarts. Nothing here reads a rule's meaning; nothing leaves the computer.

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

#[cfg(test)]
mod tests {
    use super::*;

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
        // A store of version 5 gets the tables when opened again.
        drop(conn);
        let old = Connection::open(&path).unwrap();
        old.execute_batch("DROP TABLE automations; DROP TABLE automation_log; PRAGMA user_version = 5;").unwrap();
        drop(old);
        let again = crate::history_store::open(&path).unwrap();
        assert!(rules(&again).unwrap().is_empty());
        drop(again);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
