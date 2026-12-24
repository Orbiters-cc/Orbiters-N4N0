//! Which databases of other tools are known here. A tool's tables are compared, column by column and constraint by constraint, with those
//! its own source makes (`vrcx.sql`, `vrcx0.sql`, `vrcx0nanashi.sql`, `vrcnext.sql`); a version whose tables differ in anything is not written to until it was
//! looked at and added here.

use super::{Tool, Why};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

pub const VRCX: &str = include_str!("vrcx.sql"); // i18n: not shown (a file name)
pub const VRCX0: &str = include_str!("vrcx0.sql"); // i18n: not shown (a file name)
pub const NANASHI: &str = include_str!("vrcx0nanashi.sql"); // i18n: not shown (a file name)
pub const VRCNEXT: &str = include_str!("vrcnext.sql"); // i18n: not shown (a file name)

/// The tables read or written, `{u}` the account's prefix.
const VRCX_TABLES: &[&str] = &[
    "configs", "gamelog_location", "gamelog_join_leave", "gamelog_video_play", "gamelog_portal_spawn", "gamelog_event", "gamelog_resource_load", // i18n: not shown (SQL)
    "{u}_feed_gps", "{u}_feed_online_offline", "{u}_feed_status", "{u}_notifications", // i18n: not shown (SQL)
];
const VRCNEXT_TABLES: &[&str] = &["events", "event_players", "friend_events", "known_users", "logged_notifs", "user_tracking", "world_tracking", "user_year_tracking"]; // i18n: not shown (SQL)

/// `PRAGMA user_version` and the tool's own number of its tables' version (its key in `configs`, and those known). VRCX's file is also that of
/// its forks, whose number is behind while the tables written to are the same: 16 VRCX-Jirai, 17 BetterVRCX, 18 VRCX, VRCXF and VRCX-Pro.
fn versions(tool: Tool) -> (i64, Option<(&'static str, &'static [&'static str])>) {
    match tool {
        Tool::Vrcx => (0, Some(("config:vrcx_databaseversion", &["16", "17", "18"]))), // i18n: not shown (a key)
        Tool::Vrcx0 => (1, Some(("config:vrcx_0_databaseversion", &["18"]))), // i18n: not shown (a key)
        Tool::Vrcx0Nanashi => (2, Some(("config:vrcx_0_databaseversion", &["18"]))), // i18n: not shown (a key)
        _ => (0, None),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Shape {
    /// Name, type, NOT NULL, place in the primary key.
    columns: BTreeSet<(String, String, bool, i64)>,
    /// The columns of each UNIQUE constraint or index, the primary key's included, with whether it is partial.
    unique: BTreeSet<(Vec<String>, bool)>,
    /// CHECK and REFERENCES in its text: none of the tools' tables written to has one.
    rules: bool,
    /// What the tool has done by itself when a row changes. Only VRCX-0-Nanashi has any on these tables: they count the changes and deletions of its
    /// game log, and note when a setting changed. A row put into the game log sets none off, and N4N0 changes no setting.
    triggers: BTreeSet<String>,
}

fn shape(db: &Connection, table: &str) -> rusqlite::Result<Option<Shape>> {
    use rusqlite::OptionalExtension;
    let sql: Option<String> = db.query_row("SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1", [table], |r| r.get(0)).optional()?; // i18n: not shown (SQL)
    let Some(sql) = sql else { return Ok(None) };
    let sql = sql.to_ascii_uppercase();
    let columns = db
        .prepare("SELECT name, upper(type), \"notnull\", pk FROM pragma_table_xinfo(?1, 'main')")? // i18n: not shown (SQL)
        .query_map([table], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let lists: Vec<(String, bool)> = db
        .prepare("SELECT name, partial FROM pragma_index_list(?1, 'main') WHERE \"unique\"")? // i18n: not shown (SQL)
        .query_map([table], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut unique = BTreeSet::new();
    for (index, partial) in lists {
        let names: Vec<String> = db
            .prepare("SELECT coalesce(name, '()') FROM pragma_index_info(?1, 'main') ORDER BY seqno")? // i18n: not shown (SQL)
            .query_map([index], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        unique.insert((names, partial));
    }
    Ok(Some(Shape { columns, unique, rules: ["CHECK(", "CHECK (", "REFERENCES ", "GENERATED "].iter().any(|w| sql.contains(w)), triggers: triggers(db, table)? })) // i18n: not shown (SQL)
}

fn source(tool: Tool) -> (&'static str, &'static [&'static str]) {
    match tool {
        Tool::Vrcx => (VRCX, VRCX_TABLES),
        Tool::Vrcx0 => (VRCX0, VRCX_TABLES),
        Tool::Vrcx0Nanashi => (NANASHI, VRCX_TABLES),
        _ => (VRCNEXT, VRCNEXT_TABLES),
    }
}

/// The tables as the tool's own statements make them.
fn reference(tool: Tool) -> &'static BTreeMap<&'static str, Shape> {
    static KNOWN: [OnceLock<BTreeMap<&'static str, Shape>>; 4] = [const { OnceLock::new() }; 4];
    let place = match tool {
        Tool::Vrcx => 0,
        Tool::Vrcx0 => 1,
        Tool::Vrcx0Nanashi => 3,
        _ => 2,
    };
    KNOWN[place].get_or_init(|| {
        let (sql, tables) = source(tool);
        let made = || -> rusqlite::Result<BTreeMap<&'static str, Shape>> {
            let db = Connection::open_in_memory()?;
            db.execute_batch(&sql.replace("{u}", "u"))?;
            let mut out = BTreeMap::new();
            for t in tables.iter().chain(super::like_vrcx0(tool).then_some(&"owners")) {
                if let Some(s) = shape(&db, &t.replace("{u}", "u"))? {
                    out.insert(*t, s);
                }
            }
            Ok(out)
        };
        made().unwrap_or_default()
    })
}

/// A trigger's text without what may differ in it: how it is laid out.
fn plain(sql: &str) -> String {
    sql.replace("IF NOT EXISTS ", "").split_whitespace().collect::<Vec<_>>().join(" ") // i18n: not shown (SQL)
}

/// The triggers of `table`.
fn triggers(db: &Connection, table: &str) -> rusqlite::Result<BTreeSet<String>> {
    db.prepare("SELECT sql FROM sqlite_schema WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE")? // i18n: not shown (SQL)
        .query_map([table], |r| r.get::<_, String>(0).map(|sql| plain(&sql)))?
        .collect()
}

/// What of `db` is not as known, by table and column (for the check on a copy, `examples/other_tools_check.rs`): empty when all is.
pub fn differs(tool: Tool, db: &Connection, account: &str) -> rusqlite::Result<Vec<String>> {
    let mut out = Vec::new();
    let (version, own) = versions(tool);
    let found: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?; // i18n: not shown (SQL)
    if found != version {
        out.push(format!("user_version {found}, known {version}")); // i18n: not shown (a developer's check)
    }
    let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0))?; // i18n: not shown (SQL)
    if mode != "wal" {
        out.push(format!("journal_mode {mode}")); // i18n: not shown (a developer's check)
    }
    let prefix = crate::vrchat_accounts::vrcx_table_prefix(account);
    let known = reference(tool);
    if known.is_empty() {
        out.push("no reference".into()); // i18n: not shown (a developer's check)
    }
    for (table, want) in known {
        let name = table.replace("{u}", &prefix);
        match shape(db, &name)? {
            None => out.push(format!("{table}: missing")), // i18n: not shown (a developer's check)
            Some(is) => {
                let odd: Vec<&str> = is.columns.symmetric_difference(&want.columns).map(|c| c.0.as_str()).collect();
                if !odd.is_empty() || is.unique != want.unique || is.rules != want.rules {
                    out.push(format!("{table}: columns {odd:?}, constraints {}", if is.unique == want.unique && is.rules == want.rules { "as known" } else { "other" })); // i18n: not shown (a developer's check)
                }
                // One that is missing does nothing.
                if !is.triggers.is_subset(&want.triggers) {
                    out.push(format!("{table}: triggers")); // i18n: not shown (a developer's check)
                }
            }
        }
    }
    if let (Some((key, want)), true) = (own, out.is_empty()) {
        let is: String = db.query_row("SELECT value FROM configs WHERE key = ?1", [key], |r| r.get(0)).unwrap_or_default(); // i18n: not shown (SQL)
        if !want.contains(&is.as_str()) {
            out.push(format!("its own version {is:?}, known {want:?}")); // i18n: not shown (a developer's check)
        }
    }
    Ok(out)
}

/// Whether the tool's database is one known here and has `account` in it.
pub(super) fn known(tool: Tool, db: &Connection, account: &str) -> Result<(), Why> {
    if tool != Tool::Vrcnext {
        // VRCX makes an account's tables when it signs in there. VRCNext has a file for each account: the caller picked this account's.
        let feed = format!("{}_feed_gps", crate::vrchat_accounts::vrcx_table_prefix(account)); // i18n: not shown (SQL)
        let there: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)", [feed], |r| r.get(0)).map_err(|e| super::failed(&e))?; // i18n: not shown (SQL)
        if !there {
            return Err(Why::NoAccount);
        }
    }
    let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0)).map_err(|e| super::failed(&e))?; // i18n: not shown (SQL)
    if mode != "wal" {
        return Err(Why::Mode);
    }
    let odd = differs(tool, db, account).map_err(|e| super::failed(&e))?;
    if odd.is_empty() { Ok(()) } else { Err(Why::Layout) }
}
