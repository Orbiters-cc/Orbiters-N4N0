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
];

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

pub(crate) fn setup(db: &mut Connection) -> Result<()> {
    if db.table_exists(None, "device_changes")? {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.table_exists(None, "device_changes")? {
        return Ok(());
    }
    tx.execute_batch(include_str!("schema.sql"))?;
    for t in TABLES {
        let table = t.name;
        let (key, value) = (array(t.keys, "src"), array(t.fields, "src"));
        tx.execute_batch(&format!(
            "INSERT INTO device_changes(kind,k,v,rev) SELECT '{table}',{key},{value},1 FROM {table} AS src WHERE json_type({key},'$[0]')!='null';" // i18n: not shown (SQL or diagnostic)
        ))?;
        for (op, prefix) in [("INSERT", "NEW"), ("UPDATE", "NEW"), ("DELETE", "OLD")] {
            let k = array(t.keys, prefix);
            let v = if op == "DELETE" { "NULL".into() } else { array(t.fields, prefix) };
            // Move a changed key to the end. Suppress updates with unchanged content.
            tx.execute_batch(&format!(
                "CREATE TRIGGER device_{table}_{op} AFTER {op} ON {table} -- i18n: not shown (SQL)
                WHEN (SELECT applying FROM device_stream)=0
                BEGIN
                INSERT INTO device_changes(kind,k,v,rev) VALUES('{table}',{k},{v},1)
                ON CONFLICT(kind,k) DO UPDATE SET seq=excluded.seq,rev=rev+1,v=excluded.v WHERE v IS NOT excluded.v;
                END;"
            ))?;
        }
    }
    tx.commit()?;
    Ok(())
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
    let generation: String = db.query_row("SELECT generation FROM device_stream", [], |row| row.get(0))?; // i18n: not shown (SQL or diagnostic)
    let after = if generation == q.generation { q.after } else { 0 };
    let mut stmt = db.prepare("SELECT seq,kind,k,v,rev FROM device_changes WHERE seq>?1 ORDER BY seq LIMIT 513")?; // i18n: not shown (SQL or diagnostic)
    let mut rows = Vec::new();
    let mut size = 0;
    let mut more = false;
    for row in stmt.query_map([after], |r| Ok(Change { seq: r.get(0)?, kind: r.get(1)?, k: r.get(2)?, v: r.get(3)?, rev: r.get(4)? }))? {
        let change = row?;
        size += serde_json::to_vec(&change)?.len() + 1;
        if size > 510 * 1024 || rows.len() == 512 {
            ensure!(!rows.is_empty(), "record too large"); // i18n: not shown (SQL or diagnostic)
            more = true;
            break;
        }
        rows.push(change);
    }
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
                    ensure!(name != "source" || (0..=3).contains(&n));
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
        format!("INSERT INTO {table}({},{}) VALUES({args}) ON CONFLICT({}) DO UPDATE SET {updates}", t.keys, t.fields, t.keys) // i18n: not shown (SQL or diagnostic)
    } else {
        let cond = t.keys.split(',').map(|f| format!("{f}=?")).collect::<Vec<_>>().join(" AND ");
        format!("DELETE FROM {table} WHERE {cond}") // i18n: not shown (SQL or diagnostic)
    };
    db.execute(&sql, params_from_iter(values))?;
    Ok(())
}

pub(crate) fn apply(db: &mut Connection, peer: &str, q: &Ask, page: Page) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let saved = cursor(&tx, peer, &q.account)?;
    ensure!(saved.generation == q.generation && saved.after == q.after);
    let mut after = if page.generation == q.generation { q.after } else { 0 };
    tx.execute("UPDATE device_stream SET applying=1", [])?; // i18n: not shown (SQL or diagnostic)
    for c in page.rows {
        ensure!(c.seq > after && c.rev > 0 && c.rev < i64::MAX - 1);
        after = c.seq;
        let prior: Option<(i64, Option<String>)> =
            tx.query_row("SELECT rev,v FROM device_changes WHERE kind=?1 AND k=?2", params![c.kind, c.k], |r| Ok((r.get(0)?, r.get(1)?))).optional()?; // i18n: not shown (SQL or diagnostic)
        if let Some((rev, v)) = prior {
            // Logical per-key versions, then a deletion wins a tie. Canonical
            // values give concurrent edits the same winner on every peer.
            if (rev, v.is_none(), &v) >= (c.rev, c.v.is_none(), &c.v) {
                continue;
            }
        }
        materialize(&tx, &c)?;
        tx.execute("INSERT OR REPLACE INTO device_changes(kind,k,v,rev) VALUES(?1,?2,?3,?4)", params![c.kind, c.k, c.v, c.rev])?; // i18n: not shown (SQL or diagnostic)
    }
    tx.execute("UPDATE device_stream SET applying=0", [])?; // i18n: not shown (SQL or diagnostic)
    tx.execute("INSERT OR REPLACE INTO device_cursor VALUES(?1,?2,?3)", params![peer, page.generation, after])?; // i18n: not shown (SQL or diagnostic)
    tx.commit()?;
    Ok(())
}
