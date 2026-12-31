//! A materialized change log beside the history tables. Trigger writes participate in
//! the original transaction, including deletes while all peers are offline.
use anyhow::{ensure, Result};
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

struct Table {
    name: &'static str,
    keys: &'static str,
    fields: &'static str,
}

const TABLES: &[Table] = &[
    Table { name: "users", keys: "vrc_id", fields: "name,note,bio,last_online_at,updated_at" },
    Table { name: "stays", keys: "start_at,world,source", fields: "seconds,name,instance" },
    Table { name: "met", keys: "user_idx,start_at,source", fields: "seconds,name" },
    Table { name: "watched", keys: "at,url,source", fields: "title,world" },
    Table { name: "places", keys: "user_idx,at,together,location,source", fields: "world_name" },
    Table { name: "sessions", keys: "user_idx,source,start_at", fields: "end_at" },
    Table { name: "members", keys: "user_idx,source,start_at", fields: "end_at" },
    Table { name: "unknown", keys: "user_idx,source,start_at", fields: "end_at" },
    Table { name: "observed", keys: "source,kind,start_at", fields: "end_at" },
    Table { name: "worn", keys: "avatar,at,source", fields: "seconds,name" },
    Table { name: "device_social", keys: "person,event", fields: "activity" },
    Table { name: "device_visits", keys: "world,at", fields: "name,instance" },
    Table { name: "device_plays", keys: "canonical", fields: "played" },
    // What another of the person's computers saw of the friends, for the tools closed here (orbiters_core::other_tools). A peer of an
    // earlier version keeps these rows as they are until it is updated (device_deferred).
    Table { name: "friend_events", keys: "user_idx,at,kind", fields: "seconds,name,a,b,was_a,was_b,more" },
];

/// Rows of the recorders numbered above [`FIRST`] travel under a kind of their own. A peer of a version that knows only those up to it
/// refuses a whole page with such a number under the table's name, and its history would stop there; under a kind it does not know, it keeps
/// the row aside (device_deferred) until it is updated.
const OTHER: &str = "other:"; // i18n: not shown (a kind)
/// The last recorder every version with device sync knows: VRCNext.
const FIRST: i64 = 3;

/// The number of the recorder in a row's key, for a table that has one.
fn recorder(t: &Table, k: &str) -> Option<i64> {
    let at = t.keys.split(',').position(|c| c == "source")?;
    serde_json::from_str::<Vec<serde_json::Value>>(k).ok()?.get(at)?.as_i64()
}

/// The kind a change goes under to another computer.
fn sent_as(c: &Change) -> Option<String> {
    let t = TABLES.iter().find(|t| t.name == c.kind)?;
    recorder(t, &c.k).filter(|n| *n > FIRST).map(|_| format!("{OTHER}{}", c.kind))
}

/// The table a change of another computer is for: none when this version does not know it, or its recorder.
fn table_of(c: &Change) -> Option<&'static Table> {
    let (name, other) = c.kind.strip_prefix(OTHER).map_or((c.kind.as_str(), false), |n| (n, true));
    let t = TABLES.iter().find(|t| t.name == name)?;
    (!other || recorder(t, &c.k).is_none_or(|n| orbiters_core::history_store::Source::from_i64(n).is_some())).then_some(t)
}

fn array(cols: &str, prefix: &str) -> String {
    let names = cols
        .split(',')
        .map(|col| match col {
            "user_idx" => format!("(SELECT vrc_id FROM users WHERE id={prefix}.user_idx)"), // i18n: not shown (SQL or diagnostic)
            _ => format!("{prefix}.{col}"),
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("json_array({names})")
}

fn disk_path(db: &Connection) -> Option<std::path::PathBuf> {
    db.path().filter(|s| !s.is_empty()).map(Into::into)
}

fn clean_backups(path: &std::path::Path) -> Result<()> {
    // Under the install lock and SQLite's writer lock. Only this store's
    // interrupted backups are ours, even if a different process made them.
    let prefix = path.with_extension("sync-");
    if let (Some(dir), Some(prefix)) = (path.parent(), prefix.file_name().and_then(|n| n.to_str())) {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if name
                .to_str()
                .and_then(|n| n.strip_prefix(prefix)) // i18n: not shown (file name)
                .and_then(|s| s.strip_suffix(".partial"))
                .is_some_and(|pid| pid.parse::<u32>().is_ok())
                && entry.file_type()?.is_file()
            {
                std::fs::remove_file(entry.path())?;
            }
        }
    }
    Ok(())
}

pub(crate) fn backup(path: &std::path::Path, free: impl Fn(&std::path::Path) -> Option<u64>) -> Result<()> {
    use orbiters_core::history_backup::{copy_one, needed, KEEP_FREE};
    let saved = path.with_extension("before-device-sync");
    // Includes the compact copy, change rows, indexes and temporary WAL growth.
    let need = needed(&[path.to_owned()]).saturating_mul(8).saturating_add(KEEP_FREE);
    let available = path.parent().and_then(free).ok_or_else(|| std::io::Error::other("unknown free space"))?; // i18n: not shown (diagnostic)
    if available < need {
        return Err(std::io::Error::from(std::io::ErrorKind::StorageFull).into());
    }
    let tmp = path.with_extension(format!("sync-{}.partial", std::process::id())); // i18n: not shown (file name)
    let result = (|| -> Result<()> {
        copy_one(path, &tmp)?;
        std::fs::OpenOptions::new().write(true).open(&tmp)?.sync_all()?;
        std::fs::rename(&tmp, &saved)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn interval_key(table: &str) -> Option<&'static str> {
    match table {
        "sessions" | "members" | "unknown" => Some("user_idx"),
        "observed" => Some("kind"),
        _ => None,
    }
}

fn trigger(t: &Table, op: &str) -> (String, String) {
    let table = t.name;
    let name = format!("device_{table}_{op}");
    let deleting = op == "DELETE";
    let k = array(t.keys, if deleting { "OLD" } else { "NEW" });
    let v = if deleting { "NULL".into() } else { array(t.fields, "NEW") };
    let forget = interval_key(table)
        .filter(|_| deleting)
        .map(|key| {
            format!(
                "DELETE FROM device_peer_intervals WHERE kind='{table}' AND subject=OLD.{key} AND source=OLD.source AND start_at=OLD.start_at;" // i18n: not shown (SQL)
            )
        })
        .unwrap_or_default();
    let sql = format!(
        "CREATE TRIGGER {name} AFTER {op} ON {table} -- i18n: not shown (SQL)
        WHEN (SELECT applying FROM device_stream)=0
        BEGIN
        {forget}
        INSERT INTO device_changes(kind,k,v,rev) VALUES('{table}',{k},{v},1)
        ON CONFLICT(kind,k) DO UPDATE SET seq=excluded.seq,rev=rev+1,v=excluded.v WHERE v IS NOT excluded.v;
        END"
    );
    (name, sql)
}

// Rebuild only tables with missing or altered triggers. Compare the old snapshots in
// one pass, so a missed update, insert or genuine deletion is replayed exactly once.
fn reconcile(db: &Connection, t: &Table) -> Result<()> {
    let table = t.name;
    let (key, value) = (array(t.keys, "src"), array(t.fields, "src"));
    db.execute_batch(&format!(
        "CREATE TEMP TABLE device_actual(k TEXT PRIMARY KEY, v TEXT) WITHOUT ROWID; -- i18n: not shown (SQL)
        INSERT INTO device_actual SELECT {key},{value} FROM {table} AS src WHERE json_type({key},'$[0]')!='null';
        INSERT INTO device_changes(kind,k,v,rev)
            SELECT '{table}',k,v,1 FROM device_actual WHERE true
            ON CONFLICT(kind,k) DO UPDATE SET seq=excluded.seq,rev=rev+1,v=excluded.v WHERE v IS NOT excluded.v;
        INSERT INTO device_changes(kind,k,v,rev)
            SELECT '{table}',k,NULL,1 FROM device_changes WHERE kind='{table}' AND v IS NOT NULL AND k NOT IN (SELECT k FROM device_actual)
            ON CONFLICT(kind,k) DO UPDATE SET seq=excluded.seq,rev=rev+1,v=NULL;
        DROP TABLE device_actual;"
    ))?;
    Ok(())
}

pub(crate) fn setup(db: &mut Connection) -> Result<()> {
    use orbiters_core::locks::*;
    static INSTALL: std::sync::Mutex<std::collections::BTreeMap<std::path::PathBuf, Option<Oldest>>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
    let mut cleaned = INSTALL.locked();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // SQLite's metadata API can still see the schema cached before another
    // connection finished setup. Read the live catalog inside the write lock.
    let exists = |name: &str| {
        tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)", [name], |r| r.get::<_, bool>(0)) // i18n: not shown (SQL)
    };
    let new = !exists("device_changes")?;
    if let Some(path) = disk_path(&tx) {
        if new || !cleaned.contains_key(&path) {
            clean_backups(&path)?;
            cleaned.insert(path.clone(), None);
        }
        // A backup file is not proof the first installation committed.
        if new {
            backup(&path, orbiters_core::disk::free_space)?;
        }
    }
    if new {
        tx.execute_batch(include_str!("schema.sql"))?;
    }
    let migrating = !exists("device_peer_intervals")?;
    if migrating {
        tx.execute_batch("CREATE TABLE device_peer_intervals(kind TEXT,subject INTEGER,source INTEGER,start_at INTEGER,PRIMARY KEY(kind,subject,source,start_at)) WITHOUT ROWID; -- i18n: not shown (SQL)
            CREATE TABLE device_checkpoint(seq INTEGER NOT NULL, stamp TEXT NOT NULL);
            INSERT INTO device_checkpoint VALUES(0,lower(hex(randomblob(16))));")?;
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS device_deferred(kind TEXT,k TEXT,v TEXT,rev INTEGER NOT NULL,PRIMARY KEY(kind,k)) WITHOUT ROWID; -- i18n: not shown (SQL)
        CREATE TABLE IF NOT EXISTS device_place_dirty(person TEXT PRIMARY KEY) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS device_given(seq INTEGER NOT NULL, mark TEXT NOT NULL);
        INSERT INTO device_given SELECT -1,lower(hex(randomblob(16))) WHERE NOT EXISTS(SELECT 1 FROM device_given);",
    )?;
    let actual = tx
        .prepare("SELECT name,sql FROM sqlite_schema WHERE type='trigger' AND name GLOB 'device_*'")? // i18n: not shown (SQL)
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    const DIRTY: &str = "CREATE TRIGGER device_place_added AFTER INSERT ON device_social WHEN NEW.event GLOB 'p:*' -- i18n: not shown (SQL)
        BEGIN INSERT OR IGNORE INTO device_place_dirty VALUES(NEW.person); END";
    if actual.get("device_place_added").map(String::as_str) != Some(DIRTY) {
        tx.execute_batch("DROP TRIGGER IF EXISTS device_place_added; -- i18n: not shown (SQL)
            INSERT OR IGNORE INTO device_place_dirty SELECT person FROM device_social WHERE event GLOB 'p:*';")?;
        tx.execute_batch(DIRTY)?;
    }
    for t in TABLES {
        let table = t.name;
        if migrating && !new {
            // Previous builds kept no provenance. Protect the existing intervals
            // conservatively, as any one of them may have come from another peer.
            if let Some(key) = interval_key(table) {
                tx.execute_batch(&format!("INSERT OR IGNORE INTO device_peer_intervals SELECT '{table}',{key},source,start_at FROM {table}"))?; // i18n: not shown (SQL)
            }
        }
        let mut repair = false;
        for op in ["INSERT", "UPDATE", "DELETE"] {
            let (name, sql) = trigger(t, op);
            if actual.get(&name) != Some(&sql) {
                tx.execute_batch(&format!("DROP TRIGGER IF EXISTS {name}; {sql};"))?; // i18n: not shown (SQL)
                repair = true;
            }
        }
        if new {
            // The first pass has no old snapshots to compare. Stream the rows
            // directly, without a second in-memory copy of a large history.
            let (key, value) = (array(t.keys, "src"), array(t.fields, "src"));
            tx.execute_batch(&format!(
                "INSERT INTO device_changes(kind,k,v,rev) SELECT '{table}',{key},{value},1 FROM {table} AS src WHERE json_type({key},'$[0]')!='null';" // i18n: not shown (SQL)
            ))?;
        } else if repair {
            reconcile(&tx, t)?;
        }
    }
    replay_deferred(&tx)?;
    trim_places(&tx)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let path = disk_path(&tx);
    let known = match &path {
        Some(p) => cleaned.get_mut(p),
        None => None,
    };
    let oldest = trim_friend_events(&tx, now - orbiters_core::friend_journal::KEPT_MS, known.as_deref().and_then(Option::as_ref))?;
    checkpoint(&tx, None)?;
    tx.commit()?;
    // Only what is in the file: the numbers of rows rolled back are given again.
    if let Some(known) = known {
        *known = Some(oldest);
    }
    Ok(())
}

// The random checkpoint is also stored beside the live database. Restoring an
// earlier snapshot cannot hide a rollback by reusing the same sequence numbers.
fn checkpoint(db: &Connection, request: Option<&Ask>) -> Result<String> {
    let (mut generation, high, seq, stamp): (String, i64, i64, String) = db.query_row(
        "SELECT generation,coalesce((SELECT max(seq) FROM device_changes),0),seq,stamp FROM device_stream,device_checkpoint", // i18n: not shown (SQL)
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let file = disk_path(db).map(|p| p.with_extension("device-watermark"));
    let previous = match &file {
        Some(p) if p.try_exists()? => Some(std::fs::read_to_string(p)?),
        _ => None,
    };
    let expected = format!("{generation} {seq} {stamp}");
    let restored = previous.as_ref().is_some_and(|s| s != &expected) || high < seq || request.is_some_and(|q| q.generation == generation && q.after > high);
    if restored {
        generation = db.query_row("UPDATE device_stream SET generation=lower(hex(randomblob(16))) RETURNING generation", [], |r| r.get(0))?; // i18n: not shown (SQL)
        db.execute("DELETE FROM device_cursor", [])?; // i18n: not shown (SQL)
    }
    if restored || seq != high || (file.is_some() && previous.is_none()) {
        let token: String = db.query_row("UPDATE device_checkpoint SET seq=?,stamp=lower(hex(randomblob(16))) RETURNING stamp", [high], |r| r.get(0))?; // i18n: not shown (SQL)
        if let Some(file) = file {
            orbiters_core::write_atomic_private(&file, format!("{generation} {high} {token}").as_bytes())?;
        }
    }
    Ok(generation)
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Ask {
    pub account: String,
    generation: String,
    after: i64,
}
#[derive(Serialize, Deserialize)]
struct Change {
    seq: i64,
    kind: String,
    k: String,
    v: Option<String>,
    rev: i64,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Page {
    generation: String,
    rows: Vec<Change>,
    pub more: bool,
}

pub(crate) fn cursor(db: &Connection, peer: &str, account: &str) -> Result<Ask> {
    let (generation, after) =
        db.query_row("SELECT generation,pos FROM device_cursor WHERE peer=?1", [peer], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.unwrap_or_default(); // i18n: not shown (SQL or diagnostic)
    Ok(Ask { account: account.to_string(), generation, after })
}

pub(crate) fn page(db: &Connection, q: &Ask) -> Result<Page> {
    let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    let generation = checkpoint(&tx, Some(q))?;
    let db = &tx;
    let after = if generation == q.generation { q.after } else { 0 };
    let mut stmt = db.prepare("SELECT seq,kind,k,v,rev FROM device_changes WHERE seq>?1 ORDER BY seq LIMIT 513")?; // i18n: not shown (SQL or diagnostic)
    let mut rows = Vec::new();
    let mut size = 0;
    let mut more = false;
    for row in stmt.query_map([after], |r| Ok(Change { seq: r.get(0)?, kind: r.get(1)?, k: r.get(2)?, v: r.get(3)?, rev: r.get(4)? }))? {
        let mut change = row?;
        if let Some(kind) = sent_as(&change) {
            change.kind = kind;
        }
        size += serde_json::to_vec(&change)?.len() + 1;
        if size > 510 * 1024 || rows.len() == 512 {
            ensure!(!rows.is_empty(), "record too large"); // i18n: not shown (SQL or diagnostic)
            more = true;
            break;
        }
        rows.push(change);
    }
    drop(stmt);
    tx.commit()?;
    Ok(Page { generation, rows, more })
}

fn decode(cols: &str, raw: &str) -> Result<Vec<Value>> {
    let data: Vec<serde_json::Value> = serde_json::from_str(raw)?;
    ensure!(data.len() == cols.split(',').count());
    cols.split(',')
        .zip(data)
        .map(|(name, v)| {
            Ok(match name {
                "at" | "start_at" | "end_at" | "source" | "kind" | "together" | "seconds" | "last_online_at" | "updated_at" => {
                    let n = v.as_i64().ok_or_else(|| anyhow::anyhow!("expected integer"))?; // i18n: not shown (SQL or diagnostic)
                    ensure!(name != "source" || orbiters_core::history_store::Source::from_i64(n).is_some());
                    Value::Integer(n)
                }
                _ => Value::Text(v.as_str().ok_or_else(|| anyhow::anyhow!("expected text"))?.to_string()), // i18n: not shown (SQL or diagnostic)
            })
        })
        .collect()
}

fn materialize(db: &Connection, c: &Change) -> Result<()> {
    let t = TABLES.iter().find(|t| t.name == c.kind).ok_or_else(|| anyhow::anyhow!("unknown table"))?; // i18n: not shown (SQL or diagnostic)
    let mut values = decode(t.keys, &c.k)?;
    if t.keys.starts_with("user_idx,") {
        let Value::Text(id) = &values[0] else { anyhow::bail!("missing player") }; // i18n: not shown (SQL or diagnostic)
        let idx = if c.v.is_some() {
            orbiters_core::history_store::user_idx(db, id)?
        } else {
            let Some(idx) = orbiters_core::history_store::find_user(db, id) else { return Ok(()) };
            idx
        };
        values[0] = Value::Integer(idx);
    }
    let table = t.name;
    let sql = if let Some(v) = &c.v {
        values.extend(decode(t.fields, v)?);
        let updates = t.fields.split(',').map(|f| format!("{f}=excluded.{f}")).collect::<Vec<_>>().join(",");
        let args = vec!["?"; values.len()].join(",");
        format!("INSERT INTO {table}({},{}) VALUES({args}) ON CONFLICT({}) DO UPDATE SET {updates}", t.keys, t.fields, t.keys) // i18n: not shown (SQL)
    } else {
        let cond = t.keys.split(',').map(|f| format!("{f}=?")).collect::<Vec<_>>().join(" AND ");
        format!("DELETE FROM {table} WHERE {cond}") // i18n: not shown (SQL or diagnostic)
    };
    db.execute(&sql, params_from_iter(values))?;
    Ok(())
}

// Provenance follows the winning write. Echoes do not change ownership.
// Never manufacture a player index for a stale change or a tombstone.
fn mark_interval(db: &Connection, c: &Change) -> Result<()> {
    if interval_key(&c.kind).is_none() {
        return Ok(());
    }
    let table = TABLES.iter().find(|t| t.name == c.kind).ok_or_else(|| anyhow::anyhow!("unknown interval"))?; // i18n: not shown (diagnostic)
    let keys = decode(table.keys, &c.k)?;
    let (subject, source, start) = match &keys[..] {
        [Value::Text(person), Value::Integer(src), Value::Integer(at)] => {
            let Some(idx) = orbiters_core::history_store::find_user(db, person) else { return Ok(()) };
            (idx, *src, *at)
        }
        [Value::Integer(src), Value::Integer(kind), Value::Integer(at)] => (*kind, *src, *at),
        _ => anyhow::bail!("invalid interval"), // i18n: not shown (diagnostic)
    };
    let sql = if c.v.is_some() {
        "INSERT OR IGNORE INTO device_peer_intervals VALUES(?,?,?,?)" // i18n: not shown (SQL)
    } else {
        "DELETE FROM device_peer_intervals WHERE kind=? AND subject=? AND source=? AND start_at=?" // i18n: not shown (SQL)
    };
    db.execute(sql, params![c.kind, subject, source, start])?;
    Ok(())
}

pub(crate) fn apply(db: &mut Connection, peer: &str, q: &Ask, page: Page) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let saved = cursor(&tx, peer, &q.account)?;
    ensure!(saved.generation == q.generation && saved.after == q.after);
    ensure!(!page.more || !page.rows.is_empty());
    let mut after = if page.generation == q.generation { q.after } else { 0 };
    tx.execute("UPDATE device_stream SET applying=1", [])?; // i18n: not shown (SQL or diagnostic)
    for c in page.rows {
        ensure!(c.seq > after && c.rev > 0 && c.rev < i64::MAX - 1);
        after = c.seq;
        accept(&tx, &c)?;
    }
    tx.execute("UPDATE device_stream SET applying=0", [])?; // i18n: not shown (SQL or diagnostic)
    trim_places(&tx)?;
    tx.execute("INSERT OR REPLACE INTO device_cursor VALUES(?1,?2,?3)", params![peer, page.generation, after])?; // i18n: not shown (SQL or diagnostic)
    tx.commit()?;
    Ok(())
}

/// How long the visit, meeting or time in VRChat lasted that a change is of, for the rows a tool that is only imported (orbiters_core::foreign)
/// brings with its visits; first those whose length is known. Two computers may have imported different copies of its file, and what begins at the
/// same second is one row: the shorter counts, as between two that begin apart (`foreign::choice`). Nothing is said of other rows, nor of the friends'
/// times such a tool keeps: there the longer one was read later.
fn length(kind: &str, k: &str, v: &str) -> Option<(bool, i64)> {
    let t = TABLES.iter().find(|t| t.name == kind)?;
    let tool = recorder(t, k).and_then(orbiters_core::history_store::Source::from_i64).filter(|s| s.import_only())?;
    let of_visits = match kind {
        "stays" | "met" => true,
        "sessions" | "observed" => !tool.keeps_friends(),
        _ => false,
    };
    // The first field is the length, or the end of what begins at the same second.
    let n = serde_json::from_str::<Vec<serde_json::Value>>(v).ok()?.first()?.as_i64().filter(|_| of_visits)?;
    Some((n < 0, n))
}

/// Whether what is there stays, and not `c`. The same on every computer, whichever of the two came first.
fn outlasts(rev: i64, v: Option<&String>, c: &Change) -> bool {
    if let (true, Some(a), Some(b)) = (rev == c.rev, v, &c.v) {
        if let (Some(a), Some(b)) = (length(&c.kind, &c.k, a), length(&c.kind, &c.k, b)) {
            if a != b {
                return a < b;
            }
        }
    }
    // Logical per-key versions, then a deletion wins a tie. Canonical
    // values give concurrent edits the same winner on every peer.
    (rev, v.is_none(), v) >= (c.rev, c.v.is_none(), c.v.as_ref())
}

// Unknown kinds advance the peer cursor atomically with a durable copy. Never
// interpret peer-supplied names as SQL or forward an unvalidated record.
fn accept(tx: &Connection, c: &Change) -> Result<()> {
    let Some(table) = table_of(c) else {
        tx.execute(
            "INSERT INTO device_deferred(kind,k,v,rev) VALUES(?,?,?,?) -- i18n: not shown (SQL)
            ON CONFLICT(kind,k) DO UPDATE SET v=excluded.v,rev=excluded.rev
            WHERE excluded.rev>rev OR (excluded.rev=rev AND (excluded.v IS NULL OR excluded.v>v))",
            params![c.kind, c.k, c.v, c.rev],
        )?;
        return Ok(());
    };
    // Kept here under the table's own name, whatever it came under.
    let c = &Change { seq: c.seq, kind: table.name.to_string(), k: c.k.clone(), v: c.v.clone(), rev: c.rev };
    let prior: Option<(i64, Option<String>)> =
        tx.query_row("SELECT rev,v FROM device_changes WHERE kind=?1 AND k=?2", params![c.kind, c.k], |r| Ok((r.get(0)?, r.get(1)?))).optional()?; // i18n: not shown (SQL or diagnostic)
    if let Some((rev, v)) = prior {
        if outlasts(rev, v.as_ref(), c) {
            return Ok(());
        }
        if v == c.v {
            // Advance the clock without reclassifying a row we authored.
            tx.execute("INSERT OR REPLACE INTO device_changes(kind,k,v,rev) VALUES(?1,?2,?3,?4)", params![c.kind, c.k, c.v, c.rev])?; // i18n: not shown (SQL)
            return Ok(());
        }
    }
    materialize(tx, c)?;
    mark_interval(tx, c)?;
    tx.execute("INSERT OR REPLACE INTO device_changes(kind,k,v,rev) VALUES(?1,?2,?3,?4)", params![c.kind, c.k, c.v, c.rev])?; // i18n: not shown (SQL)
    Ok(())
}

fn replay_deferred(tx: &Connection) -> Result<()> {
    if !tx.query_row("SELECT EXISTS(SELECT 1 FROM device_deferred)", [], |r| r.get::<_, bool>(0))? { // i18n: not shown (SQL)
        return Ok(());
    }
    tx.execute("UPDATE device_stream SET applying=1", [])?; // i18n: not shown (SQL)
    let mut again = false;
    let mut stmt = tx.prepare("SELECT kind,k,v,rev FROM device_deferred WHERE kind=?1 AND k>?2 ORDER BY k LIMIT 512")?; // i18n: not shown (SQL)
    for kind in TABLES.iter().flat_map(|t| [t.name.to_string(), format!("{OTHER}{}", t.name)]) {
        let mut after = String::new();
        loop {
            let rows = stmt
                .query_map([&kind, &after], |r| Ok(Change { seq: 0, kind: r.get(0)?, k: r.get(1)?, v: r.get(2)?, rev: r.get(3)? }))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if rows.is_empty() {
                break;
            }
            for c in rows {
                after.clone_from(&c.k);
                // A recorder of a version still newer than this one waits on.
                if table_of(&c).is_none() {
                    continue;
                }
                accept(tx, &c)?;
                again |= table_of(&c).zip(c.v.as_ref()).is_some_and(|(t, v)| length(t.name, &c.k, v).is_some());
                tx.execute("DELETE FROM device_deferred WHERE kind=? AND k=?", params![c.kind, c.k])?; // i18n: not shown (SQL)
            }
        }
    }
    if again {
        // The version that set them aside did not know which of two copies counts ([`length`]) and may have kept the other: once more from the
        // peers' beginning, which changes nothing that is right.
        tx.execute("DELETE FROM device_cursor", [])?; // i18n: not shown (SQL)
    }
    tx.execute("UPDATE device_stream SET applying=0", [])?; // i18n: not shown (SQL)
    Ok(())
}

/// How old the friends' journal of a store goes, as the last [`setup`] of this process left it: no row up to `seq` is of before `at`. A row's
/// time never changes and a new one has a higher number, whoever wrote it, so the next look is at the new rows alone and not at the whole
/// journal for each page of a first sync.
pub(crate) struct Oldest {
    /// The store it was seen in: one put back from a backup is another ([`checkpoint`]).
    generation: String,
    seq: i64,
    at: i64,
}

// The friends' journal is read within days: what is older goes on each computer by itself, without a network deletion. The newest change
// stays, as the watermark is its number.
pub(crate) fn trim_friend_events(tx: &Connection, before: i64, known: Option<&Oldest>) -> Result<Oldest> {
    let oldest = |generation: String, after: i64, at: i64| {
        tx.query_row("SELECT coalesce(max(seq),?1),coalesce(min(at),?2) FROM friend_events WHERE seq>?1", [after, i64::MAX], |r| { // i18n: not shown (SQL)
            Ok(Oldest { generation, seq: r.get(0)?, at: at.min(r.get(1)?) })
        })
    };
    let (generation, last): (String, i64) =
        tx.query_row("SELECT generation,(SELECT coalesce(max(seq),0) FROM friend_events) FROM device_stream", [], |r| Ok((r.get(0)?, r.get(1)?)))?; // i18n: not shown (SQL)
    let found = match known.filter(|k| k.generation == generation && k.seq <= last) {
        Some(k) => oldest(generation, k.seq, k.at)?,
        None => oldest(generation, 0, i64::MAX)?,
    };
    if found.at >= before {
        return Ok(found);
    }
    tx.execute("UPDATE device_stream SET applying=1", [])?; // i18n: not shown (SQL)
    tx.execute(
        "DELETE FROM device_changes WHERE kind='friend_events' AND v IS NOT NULL AND seq<(SELECT max(seq) FROM device_changes) -- i18n: not shown (SQL)
        AND k IN (SELECT json_array(u.vrc_id,e.at,e.kind) FROM friend_events e JOIN users u ON u.id=e.user_idx WHERE e.at<?)",
        [before],
    )?;
    tx.execute("DELETE FROM friend_events WHERE at<?", [before])?; // i18n: not shown (SQL)
    tx.execute("UPDATE device_stream SET applying=0", [])?; // i18n: not shown (SQL)
    Ok(oldest(found.generation, 0, i64::MAX)?)
}

// The social log is a rolling display cache. Evict its oldest additive
// observations without issuing network deletions. The account's full places
// table and durable tombstones are separate and must never be trimmed here.
pub(crate) fn trim_places(tx: &Connection) -> Result<()> {
    let people = tx
        .prepare("SELECT person FROM device_place_dirty")? // i18n: not shown (SQL)
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if people.is_empty() {
        return Ok(());
    }
    tx.execute("UPDATE device_stream SET applying=1", [])?; // i18n: not shown (SQL)
    let mut old = tx.prepare(
        "SELECT event FROM device_social WHERE person=? AND event GLOB 'p:*' -- i18n: not shown (SQL)
        ORDER BY CAST(substr(event,3) AS INTEGER) DESC,event DESC LIMIT -1 OFFSET ?",
    )?;
    let mut forget = tx.prepare("DELETE FROM device_changes WHERE kind='device_social' AND k=json_array(?,?) AND v IS NOT NULL")?; // i18n: not shown (SQL)
    let mut remove = tx.prepare("DELETE FROM device_social WHERE person=? AND event=?")?; // i18n: not shown (SQL)
    for id in people {
        let events = old.query_map(params![id, orbiters_core::social::PLACES_KEPT as i64], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for key in events {
            forget.execute(params![id, key])?;
            remove.execute(params![id, key])?;
        }
    }
    tx.execute_batch("DELETE FROM device_place_dirty; UPDATE device_stream SET applying=0;")?; // i18n: not shown (SQL)
    Ok(())
}
