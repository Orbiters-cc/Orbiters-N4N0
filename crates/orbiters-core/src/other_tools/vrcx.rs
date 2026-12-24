//! What is written into the databases of VRCX and VRCX-0, which share their tables, and of VRCX-0-Nanashi: VRCX-0's code, with its times as whole
//! seconds. They are read through views that make text of them (`vrchat_accounts::readable_times`), and written as numbers ([`when`]).
//!
//! **The friends** go into the feeds with the tool's own statements. The feeds have no constraint against a moment written twice: [`Near`]
//! looks for it.
//!
//! **The visits** are the delicate part: both tools read VRChat's log files at their start, on from the newest row they have, and write
//! the visits in them by themselves.
//! - VRCX takes the last row of each of its six game log tables (by number), the newest of them if it is less than 24 h old, and reads
//!   every log line after it; else it begins now, and what was before is lost to it. So while that row is recent and a log of this
//!   computer was written after it, the visits after it are VRCX's to write. Else whole visits are written, oldest first: the newest row is
//!   then the end of a finished visit, and VRCX reads on from there without a gap and without a line twice.
//! - VRCX-0 also keeps the place in the log file where it stopped, and goes on there whatever its rows say, however long ago that was. So
//!   a visit after its newest row that a log file of this computer tells is left to it. Its rows then say nothing about where it reads on, so ours
//!   get ordinary numbers: it deletes only those above 0.
//! - **A visit older than the newest row**, or one no log of this computer tells, is never read by either. As a new row it would be the last by
//!   number: VRCX would go back to it and read everything since again, what the person deleted with it. So its rows get numbers under
//!   those the tools give, which begin at 1: the last row stays what it was, and so does the place they read on from.

use super::{around, iso, parse, text, Job, Near, Plan, Stay, Tool, Wait};
use crate::friend_journal::Kind;
use rusqlite::{types::Value, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Someone back online within this never left, for both tools (`pendingOfflineDelay`).
const FLAP_MS: i64 = 170_000;
/// The age at which VRCX no longer reads on from its newest row (milliseconds), and the margin of the two clocks.
const FORGETS_MS: i64 = 86_400_000;
const MARGIN_MS: i64 = 600_000;
/// The log tells who is there already right after one comes in.
const COMES_IN_MS: i64 = 60_000;
/// The tables VRCX reads its newest row from.
const GAME_LOG: [&str; 6] = ["gamelog_location", "gamelog_join_leave", "gamelog_portal_spawn", "gamelog_event", "gamelog_video_play", "gamelog_resource_load"]; // i18n: not shown (SQL)

/// A line of a visit: when (Unix seconds), its place among those of the same second, and the row's values from the second key column on.
type Line = (i64, u8, Vec<Value>);
/// The place of a video, after who comes in and before who leaves.
const VIDEO: u8 = 1;

const ONLINE_OFFLINE: u8 = 0;
const GPS: u8 = 1;
const STATUS: u8 = 2;

/// VRCX's database: where its own settings say, when the person moved it, whether it is there now or not. The usual place is not a stand-in for
/// it: what is there then is an old one VRCX no longer opens.
pub(super) fn database(config: &Path, usual: PathBuf) -> Option<PathBuf> {
    moved(config).or_else(|| usual.is_file().then_some(usual))
}

fn moved(config: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(config).ok()?;
    let v: serde_json::Value = serde_json::from_slice(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes)).ok()?;
    let at = v.get("VRCX_DatabaseLocation")?.as_str()?.trim(); // i18n: not shown (a key)
    (!at.is_empty()).then(|| PathBuf::from(at))
}

/// The moment `ms` as the tool keeps it.
fn when(job: &Job, ms: i64) -> Value {
    if job.tool == Tool::Vrcx0Nanashi { Value::Integer(ms.div_euclid(1000)) } else { text(iso(ms)) }
}

/// A world's name as both tools keep it: VRChat's stand-ins for punctuation put back, one space at a time (VRCX `replaceBioSymbols`).
pub(super) fn plain_name(name: &str) -> String {
    const PAIRS: [(char, char); 26] = [
        ('＠', '@'), ('＃', '#'), ('＄', '$'), ('％', '%'), ('＆', '&'), ('＝', '='), ('＋', '+'), ('⁄', '/'), ('＼', '\\'), ('\u{37e}', ';'), ('˸', ':'), ('‚', ','), ('？', '?'),
        ('ǃ', '!'), ('＂', '"'), ('≺', '<'), ('≻', '>'), ('․', '.'), ('＾', '^'), ('｛', '{'), ('｝', '}'), ('［', '['), ('］', ']'), ('（', '('), ('）', ')'), ('｜', '|'),
    ];
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        let c = if c == '∗' { '*' } else { PAIRS.iter().find(|(is, _)| *is == c).map_or(c, |(_, plain)| *plain) };
        if !(c == ' ' && out.ends_with(' ')) {
            out.push(c);
        }
    }
    out.truncate(out.trim_end().len());
    out
}

fn setting(db: &Connection, key: &str) -> rusqlite::Result<String> {
    Ok(db.query_row("SELECT value FROM configs WHERE key = ?1", [key], |r| r.get::<_, Option<String>>(0)).optional()?.flatten().unwrap_or_default()) // i18n: not shown (SQL)
}

pub(super) fn plan(job: &Job) -> rusqlite::Result<Plan> {
    let mut plan = Plan::default();
    let u = crate::vrchat_accounts::vrcx_table_prefix(job.account);
    friends(job, &u, &mut plan)?;
    notices(job, &u, &mut plan)?;
    visits(job, &mut plan)?;
    Ok(plan)
}

/// The row of `table` to read on from for what is at `from` or later. VRCX has no index by time, and a feed can have a million rows: they
/// are in the order they were written, so whole blocks from the end are taken until one begins before `from`, and one more for rows
/// written late.
pub(super) fn first_near(db: &Connection, table: &str, from: &str) -> rusqlite::Result<i64> {
    const BLOCK: i64 = 20_000;
    let mut q = db.prepare(&format!("SELECT id, created_at FROM {table} WHERE id <= ?1 ORDER BY id DESC LIMIT 1"))?; // i18n: not shown (SQL)
    let mut at = i64::MAX;
    loop {
        let Some((id, when)) = q.query_row([at], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))).optional()? else { return Ok(i64::MIN) };
        if when.is_some_and(|w| w.as_str() < from) {
            return Ok(id.saturating_sub(BLOCK));
        }
        at = id.saturating_sub(BLOCK);
    }
}

/// The first and the last of the account's own rows the tool wrote in its feeds between `from` and `to` (Unix milliseconds).
pub(super) fn wrote(db: &Connection, account: &str, from: i64, to: i64) -> rusqlite::Result<Option<(i64, i64)>> {
    let u = crate::vrchat_accounts::vrcx_table_prefix(account);
    let (from, to) = (iso(from), iso(to));
    let mut out: Option<(i64, i64)> = None;
    for feed in ["feed_online_offline", "feed_gps", "feed_status"] { // i18n: not shown (SQL)
        let table = format!("{u}_{feed}");
        let first = first_near(db, &table, &from)?;
        let row: (Option<String>, Option<String>) = db.query_row(&format!("SELECT min(created_at), max(created_at) FROM {table} WHERE id >= ?3 AND +created_at BETWEEN ?1 AND ?2"), rusqlite::params![from, to, first], |r| Ok((r.get(0)?, r.get(1)?)))?; // i18n: not shown (SQL)
        if let (Some(a), Some(b)) = (row.0.as_deref().and_then(parse), row.1.as_deref().and_then(parse)) {
            out = Some(out.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
        }
    }
    Ok(out)
}

fn friends(job: &Job, u: &str, plan: &mut Plan) -> rusqlite::Result<()> {
    let events = job.friend_events(FLAP_MS, plan)?;
    let Some((from, to)) = around(&events) else { return Ok(()) };
    let mut near = Near::default();
    for (feed, table, value, kinds) in [
        (ONLINE_OFFLINE, "feed_online_offline", "type", &[Kind::Online, Kind::Offline][..]), // i18n: not shown (SQL)
        (GPS, "feed_gps", "location", &[Kind::Moved][..]), // i18n: not shown (SQL)
        (STATUS, "feed_status", "coalesce(status, '') || char(10) || coalesce(status_description, '')", &[Kind::Status][..]), // i18n: not shown (SQL)
    ] {
        if !events.iter().any(|e| kinds.contains(&e.kind)) {
            continue;
        }
        let first = first_near(job.db, &format!("{u}_{table}"), &from)?;
        let mut q = job.db.prepare(&format!("SELECT user_id, created_at, {value} FROM {u}_{table} WHERE id >= ?3 AND +created_at BETWEEN ?1 AND ?2"))?; // i18n: not shown (SQL)
        let mut rows = q.query(rusqlite::params![from, to, first])?;
        while let Some(r) = rows.next()? {
            if let (Some(user), Some(at), Some(value)) = (r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?.as_deref().and_then(parse), r.get::<_, Option<String>>(2)?) {
                near.has(feed, &user, at, &value);
            }
        }
    }
    near.sort();
    let sql = |table: &str, columns: &str, n: usize| -> Arc<str> {
        format!("INSERT OR IGNORE INTO main.{u}_{table} ({columns}) VALUES ({})", vec!["?"; n].join(", ")).into() // i18n: not shown (SQL)
    };
    let online = sql("feed_online_offline", "created_at, user_id, display_name, type, location, world_name, time, group_name", 8); // i18n: not shown (SQL)
    let gps = sql("feed_gps", "created_at, user_id, display_name, location, world_name, previous_location, time, group_name", 8); // i18n: not shown (SQL)
    let status = sql("feed_status", "created_at, user_id, display_name, status, status_description, previous_status, previous_status_description", 7); // i18n: not shown (SQL)
    for e in &events {
        let who = [when(job, e.at), text(&*e.user_id), text(&*e.name)];
        let world = || plain_name(&job.world_name(&e.b, &e.a));
        match e.kind {
            Kind::Online | Kind::Offline => {
                let word = if e.kind == Kind::Online { "Online" } else { "Offline" }; // i18n: not shown (the tool's own value)
                if near.take(ONLINE_OFFLINE, &e.user_id, e.at, word, e.kind == Kind::Offline) {
                    // VRCX leaves the time of someone coming online empty, VRCX-0 writes 0.
                    let time = match (e.kind, job.tool) {
                        (Kind::Offline, _) => Value::Integer(e.seconds * 1000),
                        (_, tool) if super::like_vrcx0(tool) => Value::Integer(0),
                        _ => text(""),
                    };
                    plan.entry(&online, who.into_iter().chain([text(word), text(&*e.a), text(world()), time, text("")]).collect());
                }
            }
            // The first place after coming online is said by the Online row.
            Kind::Moved if !e.was_a.is_empty() => {
                if near.take(GPS, &e.user_id, e.at, &e.a, false) {
                    plan.entry(&gps, who.into_iter().chain([text(&*e.a), text(world()), text(&*e.was_a), Value::Integer(e.seconds * 1000), text("")]).collect());
                }
            }
            Kind::Status => {
                if near.take(STATUS, &e.user_id, e.at, &format!("{}\n{}", e.a, e.b), false) {
                    plan.entry(&status, who.into_iter().chain([text(&*e.a), text(&*e.b), text(&*e.was_a), text(&*e.was_b)]).collect());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Invites and requests by VRChat's own id of them: one the tool has, or gets from VRChat later, is the same row. Written as over
/// (`expired`): what can still be answered, the tool shows from VRChat's list at its start.
fn notices(job: &Job, u: &str, plan: &mut Plan) -> rusqlite::Result<()> {
    let events = job.notice_events(0, plan)?;
    let table = format!("{u}_notifications"); // i18n: not shown (SQL)
    let (more, values) = if super::like_vrcx0(job.tool) { (", location, seen", ", '', 1") } else { ("", "") }; // i18n: not shown (SQL)
    let sql: Arc<str> = format!("INSERT OR IGNORE INTO main.{table} (id, created_at, type, sender_user_id, sender_username, receiver_user_id, message, world_id, world_name, image_url, invite_message, request_message, response_message, expired{more}) VALUES (?, ?, ?, ?, ?, ?, '', ?, ?, ?, ?, ?, '', 1{values})").into(); // i18n: not shown (SQL)
    for e in events {
        let (word, invite, request) = match e.kind {
            Kind::Invite => ("invite", &*e.was_b, ""), // i18n: not shown (VRChat's own value)
            Kind::Request => ("requestInvite", "", &*e.was_b), // i18n: not shown (VRChat's own value)
            _ => continue,
        };
        let there: bool = job.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"), [&e.a], |r| r.get(0))?; // i18n: not shown (SQL)
        if there {
            continue;
        }
        plan.entry(&sql, vec![text(&*e.a), when(job, e.at), text(word), text(&*e.user_id), text(&*e.name), text(job.account), text(&*e.b), text(&*e.was_a), text(&*e.more), text(invite), text(request)]);
    }
    Ok(())
}

/// The newest row of the game log as VRCX finds it at its start; rows with a number of ours do not count.
fn newest(db: &Connection) -> rusqlite::Result<Option<i64>> {
    let mut newest: Option<String> = None;
    for t in GAME_LOG {
        let at: Option<String> = db.query_row(&format!("SELECT created_at FROM {t} WHERE id > 0 ORDER BY id DESC LIMIT 1"), [], |r| r.get(0)).optional()?.flatten(); // i18n: not shown (SQL)
        newest = newest.max(at);
    }
    Ok(newest.as_deref().and_then(parse))
}

/// The newest row of the game log by its date, of the times this computer's logs tell of: what VRCX-0 wrote from them. Our rows have ordinary
/// numbers there, and a visit of another computer says nothing about how far it has read.
fn newest_logged(job: &Job) -> rusqlite::Result<Option<i64>> {
    if job.tool == Tool::Vrcx0Nanashi {
        // By its index: the view of the table has none.
        let mut newest: Option<i64> = None;
        for t in GAME_LOG {
            let mut q = job.db.prepare(&format!("SELECT max(created_at) FROM main.{t} WHERE created_at BETWEEN ?1 AND ?2 AND id > 0"))?; // i18n: not shown (SQL)
            for (from, to) in job.logs {
                newest = newest.max(q.query_row([from - 60, to + 60], |r| r.get(0))?);
            }
        }
        return Ok(newest.map(|s| s * 1000));
    }
    let mut newest: Option<String> = None;
    for t in GAME_LOG {
        let mut q = job.db.prepare(&format!("SELECT created_at FROM {t} WHERE created_at BETWEEN ?1 AND ?2 AND id > 0 ORDER BY created_at DESC LIMIT 1"))?; // i18n: not shown (SQL)
        for (from, to) in job.logs {
            newest = newest.max(q.query_row([iso((from - 60) * 1000), iso((to + 60) * 1000)], |r| r.get(0)).optional()?);
        }
    }
    Ok(newest.as_deref().and_then(parse))
}

/// Whether VRCX-0 has its place in the log saved. What it cannot read it does not go by (`GameLogProcessor::new`).
fn resumes(job: &Job) -> rusqlite::Result<bool> {
    let place = if super::like_vrcx0(job.tool) { setting(job.db, "config:vrcx_gamelogreplaycheckpoint")? } else { String::new() }; // i18n: not shown (a key)
    Ok(serde_json::from_str::<serde_json::Value>(&place).is_ok_and(|v| v["cursor"]["file_name"].is_string())) // i18n: not shown (keys)
}

/// Which rows of the game log are the account's own, as a condition. VRCX-0 and its fork keep whose each is (`owners`) and show an account its
/// own and those of nobody, from before they kept it (`owner_id IN (0, …)` in all their queries): another account's say nothing of this one's.
fn own_rows(job: &Job) -> String {
    if !super::like_vrcx0(job.tool) {
        return "1".into();
    }
    let id = crate::vrchat_accounts::vrcx_owner_row_id(job.db, job.account).unwrap_or(0);
    format!("owner_id IN (0, {id})") // i18n: not shown (SQL)
}

/// What the fork keeps in `event_discriminator` for a row that is not at a whole second (`legacy_event_discriminator` in its
/// `migrations/epoch_seconds.rs`); empty for one that is.
fn within_second(ms: i64) -> String {
    use sha2::{Digest, Sha256};
    if ms % 1000 == 0 { String::new() } else { Sha256::digest(iso(ms)).iter().map(|b| format!("{b:02x}")).collect() }
}

/// How many milliseconds after its seconds a visit is written, so that no row of it has the key of another account's: two accounts in one
/// instance see the same person come in the same second, and the tables take such a row once. N4N0 knows the second only, so this says nothing wrong.
fn beside_others(job: &Job, stay: &Stay, lines: &[Line]) -> rusqlite::Result<i64> {
    if !super::like_vrcx0(job.tool) {
        return Ok(0);
    }
    let fork = job.tool == Tool::Vrcx0Nanashi;
    let (own, more) = (own_rows(job), if fork { " AND event_discriminator = ?4" } else { " AND ?4 = ''" }); // i18n: not shown (SQL)
    let taken = |table: &str, first: &str, second: &str, ms: i64, values: [&Value; 2]| -> rusqlite::Result<bool> {
        let sql = format!("SELECT EXISTS(SELECT 1 FROM main.{table} WHERE created_at = ?1 AND {first} = ?2 AND {second} = ?3{more} AND NOT {own})"); // i18n: not shown (SQL)
        job.db.prepare_cached(&sql)?.query_row(rusqlite::params![when(job, ms), values[0], values[1], if fork { within_second(ms) } else { String::new() }], |r| r.get(0))
    };
    let location = text(&*stay.location);
    let mut aside = 0;
    'next: loop {
        if taken(GAME_LOG[0], "location", "location", stay.start * 1000 + aside, [&location, &location])? { // i18n: not shown (SQL)
            aside += 1;
            continue;
        }
        for (at, order, values) in lines {
            let there = if *order == VIDEO {
                taken(GAME_LOG[4], "video_url", "video_url", at * 1000 + aside, [&values[0], &values[0]])? // i18n: not shown (SQL)
            } else {
                taken(GAME_LOG[1], "type", "display_name", at * 1000 + aside, [&values[0], &values[1]])? // i18n: not shown (SQL)
            };
            if there {
                aside += 1;
                continue 'next;
            }
        }
        return Ok(aside);
    }
}

/// Whether the tool has this visit under a start of its own: one in the same instance that lasted at the same time. Right after each other are
/// two visits.
fn has(job: &Job, stay: &Stay) -> rusqlite::Result<bool> {
    let (from, to) = (stay.start * 1000, stay.end * 1000);
    let mut q = job.db.prepare_cached(&format!("SELECT created_at, time FROM gamelog_location WHERE world_id = ?1 AND location = ?2 AND {}", own_rows(job)))?; // i18n: not shown (SQL)
    let mut rows = q.query([&stay.world, &stay.location])?;
    while let Some(r) = rows.next()? {
        let Some(at) = r.get::<_, Option<String>>(0)?.as_deref().and_then(parse) else { continue };
        // A visit whose end the tool did not see has no time: its start alone counts.
        let time = r.get::<_, Option<i64>>(1).ok().flatten().unwrap_or(0).max(0);
        let same = (at >= from - 2_000 && at < to) || (at < from && at + time > from + 2_000);
        if same && !job.another_stay(stay, at)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the tool wrote the beginning of this visit once: the account's own coming in is there, or that of those who were there already. Its
/// place not being there then was the person's doing (they delete it by itself). Lines of later on alone say only that the tool was opened meanwhile.
fn had(job: &Job, stay: &Stay) -> rusqlite::Result<bool> {
    let mut q = job.db.prepare_cached(&format!("SELECT created_at, coalesce(user_id, '') = ?2 OR (?3 <> '' AND display_name = ?3) FROM gamelog_join_leave WHERE location = ?1 AND type = 'OnPlayerJoined' AND {}", own_rows(job)))?; // i18n: not shown (SQL)
    let mut rows = q.query([stay.location.as_str(), job.account, job.me])?;
    while let Some(r) = rows.next()? {
        let Some(at) = r.get::<_, Option<String>>(0)?.as_deref().and_then(parse) else { continue };
        let (after, own): (i64, bool) = (at - stay.start * 1000, r.get(1)?);
        if after >= 0 && at < stay.end * 1000 && (own || after <= COMES_IN_MS) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Numbers for rows that are not to be the last: under the tool's own, which SQLite counts from 1. In an empty table they end at 0, so that the
/// tool's first row there is 1 all the same.
struct Under(Option<i64>);

impl Under {
    /// The next `n` numbers of `table`, the first of them.
    fn take(&mut self, db: &Connection, table: &str, n: i64) -> rusqlite::Result<i64> {
        let least = match self.0 {
            Some(least) => least,
            None => db.query_row(&format!("SELECT min(coalesce(min(id), 1), 1) FROM {table}"), [], |r| r.get(0))?, // i18n: not shown (SQL)
        };
        self.0 = Some(least - n);
        Ok(least - n)
    }
}

fn visits(job: &Job, plan: &mut Plan) -> rusqlite::Result<()> {
    let stays = job.stays()?;
    if stays.is_empty() {
        return Ok(());
    }
    // The person told the tool to keep no game log.
    if setting(job.db, "config:vrcx_gamelogdisabled")? == "true" { // i18n: not shown (a key)
        plan.wait(Wait::GameLogOff);
        return Ok(());
    }
    let resumes = resumes(job)?;
    let newest = if resumes { newest_logged(job)? } else { newest(job.db)? };
    let reads_on = resumes || newest.is_some_and(|t| job.now - t < FORGETS_MS + MARGIN_MS && job.logs.iter().any(|(_, to)| to * 1000 > t));
    // Each with whether it gets the next ordinary numbers, and so becomes the row VRCX reads on from.
    let mut chosen: Vec<(&Stay, bool)> = Vec::new();
    // What the tool's reading on must not step over: the visit after the last one written so.
    let mut next = job.open_stay().map_or(i64::MAX, |(start, _)| start);
    for (stay, over) in &stays {
        if stay.location.is_empty() || (*over && (stay.end * 1000 <= job.state.floor || job.state.ran_in(stay.start * 1000, stay.start * 1000, false) || has(job, stay)? || had(job, stay)?)) {
            plan.done.push(stay.what());
            continue;
        }
        if !*over {
            plan.wait(Wait::Visit);
            next = next.min(stay.start);
            continue;
        }
        // The tool is past it, or never sees it.
        let passed = newest.is_some_and(|t| stay.end * 1000 <= t);
        if reads_on && !passed && job.logged_here(stay) {
            plan.wait(Wait::Reads);
            next = next.min(stay.start);
            continue;
        }
        chosen.push((stay, !reads_on && newest.is_none_or(|t| stay.start * 1000 > t)));
    }
    for (stay, last) in chosen.iter_mut() {
        *last = resumes || (*last && stay.end < next);
    }
    if stays.len() == super::MOST_STAYS && !plan.done.is_empty() {
        plan.more = true;
    }
    if chosen.is_empty() {
        return Ok(());
    }
    let mut under = [Under(None), Under(None), Under(None)];
    // VRCX-0 knows whose row it is: its number for the account, made as it makes it.
    let fork = job.tool == Tool::Vrcx0Nanashi;
    let (column, owner) = match job.tool {
        Tool::Vrcx0Nanashi => (", event_discriminator, owner_id", ", ?, (SELECT id FROM owners WHERE user_id = ?)"), // i18n: not shown (SQL)
        Tool::Vrcx0 => (", owner_id", ", (SELECT id FROM owners WHERE user_id = ?)"), // i18n: not shown (SQL)
        _ => ("", ""),
    };
    if super::like_vrcx0(job.tool) {
        plan.put(&"INSERT OR IGNORE INTO main.owners (user_id) VALUES (?)".into(), vec![text(job.account)]); // i18n: not shown (SQL)
    }
    // A row at `ms`, its number before it and whose it is behind it.
    let row = |number: Value, ms: i64, rest: Vec<Value>| {
        let mut v = vec![number, self::when(job, ms)];
        v.extend(rest);
        if fork {
            v.push(text(within_second(ms)));
        }
        if super::like_vrcx0(job.tool) {
            v.push(text(job.account));
        }
        v
    };
    let location: Arc<str> = format!("INSERT OR IGNORE INTO main.gamelog_location (id, created_at, location, world_id, world_name, time, group_name{column}) VALUES (?, ?, ?, ?, ?, ?, ''{owner})").into(); // i18n: not shown (SQL)
    let join: Arc<str> = format!("INSERT OR IGNORE INTO main.gamelog_join_leave (id, created_at, type, display_name, location, user_id, time{column}) VALUES (?, ?, ?, ?, ?, ?, ?{owner})").into(); // i18n: not shown (SQL)
    let video: Arc<str> = format!("INSERT OR IGNORE INTO main.gamelog_video_play (id, created_at, video_url, video_name, video_id, location, display_name, user_id{column}) VALUES (?, ?, ?, '', '', ?, '', ''{owner})").into(); // i18n: not shown (SQL)
    for (stay, last) in chosen {
        if plan.ops.len() >= job.most {
            // Whole visits, as many as one write takes; the others right after it.
            plan.more = true;
            break;
        }
        // In the order the log tells them, so that the last row of each table is the newest.
        let mut lines: Vec<Line> = Vec::new();
        for m in job.met(stay)? {
            let left = (m.start + m.seconds).min(stay.end);
            for (when, order, word, time) in [(m.start, 0, "OnPlayerJoined", 0), (left, 2, "OnPlayerLeft", (left - m.start) * 1000)] { // i18n: not shown (the tool's own value)
                lines.push((when, order, vec![text(word), text(&*m.name), text(&*stay.location), text(&*m.user_id), Value::Integer(time)]));
            }
        }
        for (when, url) in job.videos(stay)? {
            lines.push((when, VIDEO, vec![text(url), text(&*stay.location)]));
        }
        lines.sort_by_key(|(when, order, _)| (*when, *order));
        // In a table without a row of the tool's own, ours is the last whatever its number: newer than where the tool reads on from, it would
        // make it step over what is between. It waits until the tool is past it.
        if !last && reads_on {
            let of = |video: bool| lines.iter().filter(|(_, order, _)| (*order == VIDEO) == video).map(|(when, ..)| *when).max();
            let mut leads = false;
            for (table, when) in [(GAME_LOG[0], Some(stay.start)), (GAME_LOG[1], of(false)), (GAME_LOG[4], of(true))] {
                leads |= when.is_some_and(|when| newest.is_none_or(|t| when * 1000 > t)) && !job.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id > 0)"), [], |r| r.get(0))?; // i18n: not shown (SQL)
            }
            if leads {
                plan.wait(Wait::Reads);
                continue;
            }
        }
        let aside = beside_others(job, stay, &lines)?;
        let name = plain_name(&job.world_name(&stay.name, &stay.location));
        let number = if last { Value::Null } else { Value::Integer(under[0].take(job.db, GAME_LOG[0], 1)?) };
        plan.entry(&location, row(number, stay.start * 1000 + aside, vec![text(&*stay.location), text(&*stay.world), text(name), Value::Integer((stay.end - stay.start) * 1000)]));
        let count = |video: bool| lines.iter().filter(|(_, order, _)| (*order == VIDEO) == video).count() as i64;
        let of = [count(false), count(true)];
        let mut numbers: [Option<i64>; 2] = [None, None];
        if !last {
            for (i, table) in [GAME_LOG[1], GAME_LOG[4]].into_iter().enumerate() {
                numbers[i] = Some(under[i + 1].take(job.db, table, of[i])?);
            }
        }
        for (when, order, values) in lines {
            let video_line = order == VIDEO;
            let number = numbers[usize::from(video_line)].as_mut().map_or(Value::Null, |n| {
                *n += 1;
                Value::Integer(*n - 1)
            });
            plan.entry(if video_line { &video } else { &join }, row(number, when * 1000 + aside, values));
        }
        plan.done.push(stay.what());
    }
    Ok(())
}
