//! What is written into VRCNext's database (`VRCNData.db`, or the account's own).
//!
//! VRCNext does not read VRChat's old log lines and reads the friends as they are at its start: what happened while it was closed is
//! written by nobody else, except a friend whose status differs from the last one it kept (`user_tracking.last_status`), which it writes
//! itself; so a status written here moves that one too.
//!
//! Its rows have an id. Ours is made of what the row is (`n4n0_…`), so the same thing written again is the same row; the totals it keeps
//! beside them (`world_tracking`, `user_tracking`, `user_year_tracking`) are added to only with a row that is new, in the same transaction.

use super::{around, text, Job, Near, Plan, Stay, Wait, SETTLES_MS};
use crate::friend_journal::{self as journal, Event, Kind};
use rusqlite::{params, types::Value, OptionalExtension};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::Arc;

/// Someone back online within this never left (`FriendsController.PendingOfflineDelayMs`).
const FLAP_MS: i64 = 60_000;
/// VRCNext takes an invite in at its start while VRChat still has it, shows it and writes it: a day later it is over.
const NOTICE_WAITS_MS: i64 = 86_400_000;
/// The longest one visit adds to a total (`UnifiedTimeEngine`).
const LONGEST_S: i64 = 86_400;
/// The same address again within this is the same video.
const SAME_VIDEO_S: i64 = 30;

/// `2026-12-23T18:04:05.1230000Z`, as .NET writes a time ("o").
fn o(ms: i64) -> String {
    let t = super::iso(ms);
    format!("{}0000Z", &t[..t.len() - 1])
}

fn id(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    let hex: String = h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("n4n0_{hex}")
}

struct Sql {
    event: Arc<str>,
    friend: Arc<str>,
}

/// The picture VRCNext has of someone or of a world, for its rows.
const USER_IMAGE: &str = "coalesce((SELECT image FROM user_tracking WHERE user_id = ?), '')"; // i18n: not shown (SQL)
const WORLD_THUMB: &str = "coalesce((SELECT world_thumb FROM world_tracking WHERE world_id = ?), '')"; // i18n: not shown (SQL)

pub(super) fn plan(job: &Job) -> rusqlite::Result<Plan> {
    let sql = Sql {
        event: format!("INSERT OR IGNORE INTO events (id, type, timestamp, world_id, world_name, world_thumb, location, user_id, user_name, user_image, notif_id, notif_type, sender_name, sender_id, sender_image, message, left_at, tracked) VALUES (?, ?, ?, ?, ?, {WORLD_THUMB}, ?, ?, ?, {USER_IMAGE}, ?, ?, ?, ?, {USER_IMAGE}, ?, ?, ?)").into(), // i18n: not shown (SQL)
        friend: format!("INSERT OR IGNORE INTO friend_events (id, type, timestamp, friend_id, friend_name, friend_image, world_id, world_name, world_thumb, location, old_value, new_value, left_at, tracked) VALUES (?, ?, ?, ?, ?, {USER_IMAGE}, ?, ?, {WORLD_THUMB}, ?, ?, ?, ?, ?)").into(), // i18n: not shown (SQL)
    };
    let mut plan = Plan::default();
    friends(job, &sql, &mut plan)?;
    notices(job, &sql, &mut plan)?;
    visits(job, &sql, &mut plan)?;
    Ok(plan)
}

/// A row of `events`; what it has no use for stays empty, as VRCNext leaves it.
#[derive(Default)]
struct Row<'a> {
    kind: &'a str,
    at: i64,
    world: &'a str,
    world_name: &'a str,
    location: &'a str,
    user: &'a str,
    user_name: &'a str,
    notice: (&'a str, &'a str),
    sender: (&'a str, &'a str),
    message: &'a str,
    left_at: Option<i64>,
    tracked: i64,
}

fn event(sql: &Sql, plan: &mut Plan, id: &str, r: Row) {
    let at = o(r.at);
    let values = vec![
        text(id), text(r.kind), text(at.as_str()), text(r.world), text(r.world_name), text(r.world), text(r.location), text(r.user), text(r.user_name), text(r.user), text(r.notice.0), text(r.notice.1), text(r.sender.0), text(r.sender.1),
        text(r.sender.1), text(r.message), r.left_at.map_or(Value::Null, |t| text(o(t))), Value::Integer(r.tracked),
    ];
    plan.entry(&sql.event, values);
}

fn there(job: &Job, table: &str, id: &str) -> rusqlite::Result<bool> {
    job.db.prepare_cached(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"))?.query_row([id], |r| r.get(0)) // i18n: not shown (SQL)
}

/// The first and the last row VRCNext itself wrote, of the friends or of one's own, between `from` and `to` (Unix milliseconds).
pub(super) fn wrote(db: &rusqlite::Connection, from: i64, to: i64) -> rusqlite::Result<Option<(i64, i64)>> {
    let row: (Option<String>, Option<String>) = db.query_row("SELECT min(t), max(t) FROM (SELECT timestamp AS t FROM friend_events WHERE timestamp BETWEEN ?1 AND ?2 AND id NOT GLOB 'n4n0_*' UNION ALL SELECT timestamp FROM events WHERE timestamp BETWEEN ?1 AND ?2 AND id NOT GLOB 'n4n0_*')", [o(from), o(to)], |r| Ok((r.get(0)?, r.get(1)?)))?; // i18n: not shown (SQL)
    Ok(row.0.as_deref().and_then(super::parse).zip(row.1.as_deref().and_then(super::parse)))
}

const GPS: &str = "friend_gps"; // i18n: not shown (the tool's own value)

fn world_of(place: &str) -> &str {
    place.split(':').next().unwrap_or_default()
}

/// The world `e` brings its friend to that VRCNext writes a place for: one VRChat names, and another than before. Coming online in one it only
/// writes as coming online.
fn arrives(e: &Event) -> Option<&str> {
    (e.kind == Kind::Moved && e.a.starts_with("wrld_") && world_of(&e.a) != world_of(&e.was_a)).then(|| world_of(&e.a))
}

/// Whether the place a friend was at is over with `e`: elsewhere (another instance of the same world is the same place to VRCNext), offline, or
/// at a status that hides where they are.
fn leaves(e: &Event) -> bool {
    match e.kind {
        Kind::Moved => world_of(&e.a) != world_of(&e.was_a),
        Kind::Offline => true,
        Kind::Status => matches!(e.a.as_str(), "ask me" | "busy") && e.a != e.was_a, // i18n: not shown (VRChat's own values)
        _ => false,
    }
}

/// The id of the place `e` begins.
fn place_id(e: &Event) -> String {
    id(&[GPS, &e.user_id, &o(e.at), &e.a, ""])
}

/// When the place `e` begins was left, as the journal tells it, whatever order its rows came in (none: not that is sure yet).
fn left_at(job: &Job, e: &Event) -> rusqlite::Result<Option<i64>> {
    for next in journal::beside(job.store, &e.user_id, e.at, true)? {
        if leaves(&next) && !job.flapped(&next, FLAP_MS)? {
            return Ok((next.at <= job.now - SETTLES_MS).then_some(next.at));
        }
    }
    Ok(None)
}

/// The place `e` ends, when the journal has its beginning.
fn place_before(job: &Job, e: &Event) -> rusqlite::Result<Option<String>> {
    for was in journal::beside(job.store, &e.user_id, e.at, false)? {
        if arrives(&was).is_some() {
            return Ok(Some(place_id(&was)));
        }
        if leaves(&was) && !job.flapped(&was, FLAP_MS)? {
            break;
        }
    }
    Ok(None)
}

fn friends(job: &Job, sql: &Sql, plan: &mut Plan) -> rusqlite::Result<()> {
    let events = job.friend_events(FLAP_MS, plan)?;
    let Some((from, to)) = around(&events) else { return Ok(()) };
    const TYPES: [&str; 7] = ["friend_online", "friend_offline", "friend_gps", "friend_status", "friend_statusdesc", "friend_added", "friend_removed"]; // i18n: not shown (the tool's own values)
    let (online, offline, gps, status, desc, added, removed) = (0u8, 1u8, 2u8, 3u8, 4u8, 5u8, 6u8);
    let mut near = Near::default();
    {
        let mut q = job.db.prepare("SELECT type, friend_id, timestamp, location, new_value FROM friend_events WHERE timestamp BETWEEN ?1 AND ?2")?; // i18n: not shown (SQL)
        let mut rows = q.query([&from, &to])?;
        while let Some(r) = rows.next()? {
            let kind: String = r.get(0)?;
            let Some(kind) = TYPES.iter().position(|t| *t == kind) else { continue };
            let kind = kind as u8;
            let Some(at) = super::parse(&r.get::<_, String>(2)?) else { continue };
            let value: Option<String> = if kind == gps { r.get(3)? } else if kind == status || kind == desc { r.get(4)? } else { None };
            // Online and offline tell apart what is between two of the other.
            let (feed, value) = if kind == offline { (online, TYPES[1].to_string()) } else if kind == online { (online, TYPES[0].to_string()) } else { (kind, value.unwrap_or_default()) };
            near.has(feed, &r.get::<_, Option<String>>(1)?.unwrap_or_default(), at, &value);
        }
    }
    near.sort();
    // A place of ours ends when the friend is seen to leave it, also when VRCNext wrote where they went, or when it was thought to end later. Ours
    // alone: the id says so.
    let ends: Arc<str> = "UPDATE friend_events SET left_at = ?1 WHERE id = ?2 AND (left_at IS NULL OR left_at > ?1)".into(); // i18n: not shown (SQL)
    let last_status: Arc<str> = "INSERT INTO user_tracking (user_id, last_status, last_status_at) VALUES (?1, ?2, ?3) ON CONFLICT (user_id) DO UPDATE SET last_status = excluded.last_status, last_status_at = excluded.last_status_at WHERE excluded.last_status_at > last_status_at".into(); // i18n: not shown (SQL)
    for e in &events {
        let at = o(e.at);
        let put = |plan: &mut Plan, kind: u8, place: (&str, &str, &str), values: (&str, &str), left: Option<Option<i64>>| {
            let id = id(&[TYPES[kind as usize], &e.user_id, &at, place.2, values.1]);
            let left_at = left.flatten().map_or(Value::Null, |t| text(o(t)));
            let row = vec![text(id), text(TYPES[kind as usize]), text(at.as_str()), text(&*e.user_id), text(&*e.name), text(&*e.user_id), text(place.0), text(place.1), text(place.0), text(place.2), text(values.0), text(values.1), left_at, Value::Integer(left.is_some().into())];
            plan.entry(&sql.friend, row);
        };
        let nowhere = ("", "", "");
        if leaves(e) {
            if let Some(place) = place_before(job, e)? {
                plan.put(&ends, vec![text(at.as_str()), text(place)]);
            }
        }
        match e.kind {
            Kind::Online => {
                if near.take(online, &e.user_id, e.at, TYPES[online as usize], false) {
                    put(plan, online, nowhere, ("", ""), None);
                }
            }
            Kind::Offline => {
                if near.take(online, &e.user_id, e.at, TYPES[offline as usize], true) {
                    put(plan, offline, nowhere, ("", ""), None);
                }
            }
            Kind::Moved => {
                if let Some(world) = arrives(e).filter(|_| near.take(gps, &e.user_id, e.at, &e.a, false)) {
                    put(plan, gps, (world, &job.world_name(&e.b, &e.a), &e.a), ("", ""), Some(left_at(job, e)?));
                }
            }
            Kind::Status => {
                if e.a != e.was_a {
                    if near.take(status, &e.user_id, e.at, &e.a, false) {
                        put(plan, status, nowhere, (&e.was_a, &e.a), None);
                    }
                    plan.put(&last_status, vec![text(&*e.user_id), text(&*e.a), text(at.as_str())]);
                }
                let (was, is) = (e.was_b.trim(), e.b.trim());
                if was != is && !was.is_empty() && near.take(desc, &e.user_id, e.at, is, false) {
                    put(plan, desc, nowhere, (was, is), None);
                }
            }
            Kind::Added => {
                if near.take(added, &e.user_id, e.at, "", false) {
                    put(plan, added, nowhere, ("", ""), None);
                }
            }
            Kind::Removed => {
                if near.take(removed, &e.user_id, e.at, "", false) {
                    put(plan, removed, nowhere, ("", ""), None);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn notices(job: &Job, sql: &Sql, plan: &mut Plan) -> rusqlite::Result<()> {
    let events = job.notice_events(NOTICE_WAITS_MS, plan)?;
    let logged: Arc<str> = "INSERT OR IGNORE INTO logged_notifs (notif_id) VALUES (?)".into(); // i18n: not shown (SQL)
    for e in events {
        // Its own chat: VRCNext sends these as invites and keeps them elsewhere.
        if e.was_b.starts_with("msg ") { // i18n: not shown (the tool's own mark)
            continue;
        }
        let known: bool = job
            .db
            .query_row("SELECT EXISTS(SELECT 1 FROM logged_notifs WHERE notif_id = ?1) OR EXISTS(SELECT 1 FROM events WHERE type = 'notification' AND notif_id = ?1)", [&e.a], |r| r.get(0))?; // i18n: not shown (SQL)
        let word = match e.kind {
            Kind::Invite => "invite", // i18n: not shown (VRChat's own value)
            Kind::Request => "requestInvite", // i18n: not shown (VRChat's own value)
            _ => "boop", // i18n: not shown (VRChat's own value)
        };
        if known {
            continue;
        }
        let place = if e.kind == Kind::Invite && e.b.starts_with("wrld_") { e.b.as_str() } else { "" };
        plan.put(&logged, vec![text(&*e.a)]);
        event(sql, plan, &id(&["notification", &e.a]), Row { // i18n: not shown (the tool's own value)
            kind: "notification", // i18n: not shown (the tool's own value)
            at: e.at,
            world: place.split(':').next().unwrap_or_default(),
            world_name: &e.was_a,
            location: place,
            notice: (&e.a, word),
            sender: (&e.name, &e.user_id),
            message: &e.was_b,
            ..Default::default()
        });
    }
    Ok(())
}

/// Whether VRCNext has this visit under an event of its own: one in the same instance that lasted at the same time. Right after each other are two
/// visits, and what N4N0 wrote is no event of its own.
fn has(job: &Job, stay: &Stay) -> rusqlite::Result<bool> {
    let (from, to) = (stay.start * 1000, stay.end * 1000);
    let mut q = job.db.prepare_cached("SELECT timestamp, left_at FROM events WHERE type = 'instance_join' AND location = ?1 AND id NOT GLOB 'n4n0_*'")?; // i18n: not shown (SQL)
    let mut rows = q.query([&stay.location])?;
    while let Some(r) = rows.next()? {
        let Some(at) = super::parse(&r.get::<_, String>(0)?) else { continue };
        let left = r.get::<_, Option<String>>(1)?.as_deref().and_then(super::parse).unwrap_or(at);
        if (at >= from - 2_000 && at < to) || (at < from && left > from + 2_000) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether VRCNext was there during this visit, though it has no event of it: it wrote one then, which the person deleted, and its totals have it.
/// Said by a time it was seen running, by anything it wrote of its own then, or by the last visit it counted in that world, when no event tells
/// of that one.
fn counted(job: &Job, stay: &Stay) -> rusqlite::Result<bool> {
    let (from, to) = (stay.start * 1000, stay.end * 1000);
    if job.state.ran_in(from, to, false) || wrote(job.db, from, to)?.is_some() {
        return Ok(true);
    }
    let last: Option<String> = job.db.prepare_cached("SELECT last_visited FROM world_tracking WHERE world_id = ?1")?.query_row([&stay.world], |r| r.get(0)).optional()?; // i18n: not shown (SQL)
    let Some(last) = last.as_deref().and_then(super::parse).filter(|at| *at > from) else { return Ok(false) };
    // It ran while N4N0 was not there, and was in that world then or later.
    if job.state.ran_in(from, to, true) {
        return Ok(true);
    }
    if last > to + 5_000 {
        return Ok(false);
    }
    let told: bool = job
        .db
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM events WHERE type = 'instance_join' AND world_id = ?1 AND timestamp <= ?2 AND coalesce(left_at, timestamp) >= ?3)")? // i18n: not shown (SQL)
        .query_row([&stay.world, &o(last + 2_000), &o(last - 2_000)], |r| r.get(0))?;
    Ok(!told)
}

/// The seconds up to `end` in each year of this computer's time, as VRCNext splits them.
pub(super) fn years(end: i64, seconds: i64) -> Vec<(i32, i64)> {
    let offset = |t: i64| i64::from(crate::presence_history::local_utc_offset_secs(t));
    let year = |t: i64| time::OffsetDateTime::from_unix_timestamp(t + offset(t)).map_or(1970, |t| t.year());
    let (last, first) = (year(end), year(end - seconds));
    if first == last {
        return vec![(last, seconds)];
    }
    let new_year = time::Date::from_ordinal_date(last, 1).map_or(end, |d| d.midnight().assume_utc().unix_timestamp());
    let before = (new_year - offset(end) - (end - seconds)).clamp(0, seconds);
    vec![(last - 1, before), (last, seconds - before)]
}

fn visits(job: &Job, sql: &Sql, plan: &mut Plan) -> rusqlite::Result<()> {
    let stays = job.stays()?;
    if stays.is_empty() {
        return Ok(());
    }
    // VRCNext tells someone met for the first time from someone met again once it has filled its list of those it knows.
    let seeded: bool = job.db.query_row("SELECT EXISTS(SELECT 1 FROM known_users)", [], |r| r.get(0))?; // i18n: not shown (SQL)
    let mut known: HashSet<String> = HashSet::new();
    let open = job.open_stay();
    let player: Arc<str> = format!("INSERT OR IGNORE INTO event_players (event_id, user_id, display_name, image, joined_at, left_at) VALUES (?, ?, ?, {USER_IMAGE}, ?, ?)").into(); // i18n: not shown (SQL)
    let knows: Arc<str> = "INSERT OR IGNORE INTO known_users (user_id) VALUES (?)".into(); // i18n: not shown (SQL)
    let world_total: Arc<str> = "INSERT INTO world_tracking (world_id, total_seconds, visit_count, last_visited, world_name) VALUES (?, ?, 1, ?, ?) ON CONFLICT (world_id) DO UPDATE SET total_seconds = total_seconds + excluded.total_seconds, visit_count = visit_count + 1, last_visited = max(last_visited, excluded.last_visited), world_name = CASE WHEN world_name = '' THEN excluded.world_name ELSE world_name END".into(); // i18n: not shown (SQL)
    let user_total: Arc<str> = "INSERT INTO user_tracking (user_id, total_seconds, last_seen, last_seen_location, display_name) VALUES (?, ?, ?, ?, ?) ON CONFLICT (user_id) DO UPDATE SET total_seconds = total_seconds + excluded.total_seconds, last_seen_location = CASE WHEN excluded.last_seen > last_seen THEN excluded.last_seen_location ELSE last_seen_location END, last_seen = max(last_seen, excluded.last_seen), display_name = CASE WHEN display_name = '' THEN excluded.display_name ELSE display_name END".into(); // i18n: not shown (SQL)
    let year_total: Arc<str> = "INSERT INTO user_year_tracking (user_id, year, total_seconds, meets) VALUES (?, ?, ?, ?) ON CONFLICT (user_id, year) DO UPDATE SET total_seconds = total_seconds + excluded.total_seconds, meets = meets + excluded.meets".into(); // i18n: not shown (SQL)
    let first_date: Arc<str> = "UPDATE user_tracking SET first_meet_date = ?2 WHERE user_id = ?1 AND first_meet_date = ''".into(); // i18n: not shown (SQL)
    let met_again: Arc<str> = "UPDATE user_tracking SET meet_again_count = meet_again_count + 1 WHERE user_id = ?1".into(); // i18n: not shown (SQL)
    for (stay, over) in &stays {
        if plan.ops.len() >= job.most {
            plan.more = true;
            break;
        }
        if !*over {
            plan.wait(Wait::Visit);
            continue;
        }
        let visit = id(&["instance_join", &stay.start.to_string(), &stay.location]); // i18n: not shown (the tool's own value)
        if stay.location.is_empty() || stay.end * 1000 <= job.state.floor || there(job, "events", &visit)? || has(job, stay)? || counted(job, stay)? {
            plan.done.push(stay.what());
            continue;
        }
        // VRCNext started in the world one is in looks for a visit of that very instance, and takes a finished one for this one.
        if open.as_ref().is_some_and(|(_, at)| *at == stay.location) {
            plan.wait(Wait::Visit);
            continue;
        }
        let name = job.world_name(&stay.name, &stay.location);
        let (start, end) = (stay.start * 1000, stay.end * 1000);
        event(sql, plan, &visit, Row { kind: "instance_join", at: start, world: &stay.world, world_name: &name, location: &stay.location, left_at: Some(end), tracked: 1, ..Default::default() }); // i18n: not shown (the tool's own value)
        let seconds = |s: i64| if (1..=LONGEST_S).contains(&s) { s } else { 0 };
        plan.put(&world_total, vec![text(&*stay.world), Value::Integer(seconds(stay.end - stay.start)), text(o(end)), text(&*name)]);
        // Everyone there, with each time they came and went.
        let list = |times: &[i64]| serde_json::to_string(&times.iter().map(|t| o(t * 1000)).collect::<Vec<_>>()).unwrap_or_default();
        let mut people: Vec<(String, String, Vec<(i64, i64)>)> = Vec::new();
        for m in job.met(stay)? {
            let times = (m.start, (m.start + m.seconds).min(stay.end));
            match people.iter_mut().find(|(id, ..)| *id == m.user_id) {
                Some((_, _, all)) => all.push(times),
                None => people.push((m.user_id, m.name, vec![times])),
            }
        }
        if !job.me.is_empty() {
            plan.put(&player, vec![text(&*visit), text(job.account), text(job.me), text(job.account), text(list(&[stay.start])), text(list(&[stay.end]))]);
        }
        for (user, shown, times) in &people {
            let (came, left): (Vec<i64>, Vec<i64>) = times.iter().copied().unzip();
            plan.put(&player, vec![text(&*visit), text(&**user), text(&**shown), text(&**user), text(list(&came)), text(list(&left))]);
            for (from, to) in times {
                let spent = seconds(to - from);
                plan.put(&user_total, vec![text(&**user), Value::Integer(spent), text(o(to * 1000)), text(&*stay.location), text(&**shown)]);
                for (year, spent) in years(*to, spent).into_iter().filter(|(_, s)| *s > 0) {
                    plan.put(&year_total, vec![text(&**user), Value::Integer(year.into()), Value::Integer(spent), Value::Integer(0)]);
                }
            }
            if seeded {
                let again = !known.insert(user.clone())
                    || job.db.prepare_cached("SELECT 1 FROM known_users WHERE user_id = ?1")?.query_row(params![user], |_| Ok(())).optional()?.is_some(); // i18n: not shown (SQL)
                let kind = if again { "meet_again" } else { "first_meet" }; // i18n: not shown (the tool's own values)
                let at = came[0] * 1000;
                event(sql, plan, &id(&["meet", &visit, user]), Row { kind, at, world: &stay.world, world_name: &name, location: &stay.location, user, user_name: shown, ..Default::default() });
                let counts = if again {
                    plan.put(&met_again, vec![text(&**user)]);
                    true
                } else {
                    let dated: Option<String> = job.db.prepare_cached("SELECT first_meet_date FROM user_tracking WHERE user_id = ?1")?.query_row(params![user], |r| r.get(0)).optional()?; // i18n: not shown (SQL)
                    plan.put(&first_date, vec![text(&**user), text(o(at))]);
                    dated.is_none_or(|d| d.is_empty())
                };
                if counts {
                    let year = years(came[0], 0)[0].0;
                    plan.put(&year_total, vec![text(&**user), Value::Integer(year.into()), Value::Integer(0), Value::Integer(1)]);
                }
            }
            plan.put(&knows, vec![text(&**user)]);
        }
        let mut last: Option<(i64, String)> = None;
        for (at, url) in job.videos(stay)? {
            if last.as_ref().is_some_and(|(t, u)| *u == url && at - t < SAME_VIDEO_S) {
                continue;
            }
            event(sql, plan, &id(&["video_url", &at.to_string(), &url]), Row { kind: "video_url", at: at * 1000, world: &stay.world, world_name: &name, message: &url, ..Default::default() }); // i18n: not shown (the tool's own value)
            last = Some((at, url));
        }
        plan.done.push(stay.what());
    }
    if stays.len() == super::MOST_STAYS && !plan.done.is_empty() {
        plan.more = true;
    }
    Ok(())
}
