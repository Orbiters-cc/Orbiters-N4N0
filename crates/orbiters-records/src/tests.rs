use super::store::*;
use orbiters_core::history_store;
use rusqlite::Connection;
#[test]
fn players_are_remapped_and_deletes_survive_disconnect() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("device-records-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let mut a = history_store::open(&dir.join("a"))?;
    let mut b = history_store::open(&dir.join("b"))?;
    a.execute_batch("INSERT INTO users(vrc_id,name) VALUES ('usr_player','Moon'); INSERT INTO met VALUES(1,10,0,45,'Moon'); INSERT INTO watched VALUES(5,'https://example.test',0,'Test','World'); INSERT INTO stays VALUES(10,'world',0,400,'World','42'); INSERT INTO sessions VALUES(1,0,10,20);")?;
    b.execute_batch("INSERT INTO users(vrc_id) VALUES('usr_else'); INSERT INTO stays VALUES(10,'world',0,400,'World','42');")?;
    setup(&mut a)?;
    setup(&mut b)?;
    let copy = |from: &Connection, to: &mut Connection| -> anyhow::Result<()> {
        let q = cursor(to, "peer", "usr_me")?;
        let p = page(from, &q)?;
        apply(to, "peer", &q, p)?;
        Ok(())
    };
    copy(&a, &mut b)?;
    copy(&b, &mut a)?;
    copy(&a, &mut b)?;
    assert_eq!(b.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?, 1);
    assert_eq!(b.query_row("SELECT name FROM users WHERE id=(SELECT user_idx FROM met)", [], |r| r.get::<_, String>(0))?, "Moon");
    assert_eq!(b.query_row("SELECT user_idx FROM sessions", [], |r| r.get::<_, i64>(0))?, 2);
    a.execute_batch("DELETE FROM watched; UPDATE users SET note='friend' WHERE vrc_id='usr_player'")?;
    drop(a);
    let mut a = history_store::open(&dir.join("a"))?;
    copy(&a, &mut b)?;
    copy(&b, &mut a)?;
    assert_eq!(b.query_row("SELECT count(*) FROM watched", [], |r| r.get::<_, i64>(0))?, 0);
    assert_eq!(b.query_row("SELECT note FROM users WHERE id=2", [], |r| r.get::<_, String>(0))?, "friend");
    drop((a, b));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// Both copies of a visit begin at the same second, which is one row: the shorter one counts on both computers, whichever tells first, with its meetings
/// and videos and without those of the hour the longer one goes on.
#[test]
fn of_two_copies_that_begin_together_the_shorter_counts_on_both() -> anyhow::Result<()> {
    use orbiters_core::history_store::{Reader, Source};
    use orbiters_core::{group_explore, history_import};
    const T: i64 = 1_790_000_000;
    let (me, ann, ben) = ("usr_00000000-0000-4000-8000-0000000000aa", "usr_00000000-0000-4000-8000-0000000000bb", "usr_00000000-0000-4000-8000-0000000000cc");
    let world = "wrld_00000000-0000-4000-8000-000000000001";
    let dir = std::env::temp_dir().join(format!("device-same-second-{}", std::process::id()));
    // VRCTimeline's rows of one visit, as an import writes them. Another tool's of the same second go by the rule of all others.
    let visit = |db: &Connection, secs: i64, people: &[(&str, i64, i64)], video: i64| -> anyhow::Result<()> {
        db.execute_batch(&format!("INSERT INTO stays VALUES ({T}, '{world}', 8, {secs}, 'One', '1'), ({T}, '{world}', 1, {secs}, 'One', '1'); INSERT INTO watched VALUES ({T} + {video}, 'https://example.com/{video}', 8, '', 'One'); INSERT INTO observed VALUES (8, 1, {T}, {T} + {secs})"))?;
        for (who, from, secs) in people.iter().copied().chain([(me, 0, secs)]) {
            let u = history_store::user_idx(db, who)?;
            db.execute_batch(&format!("INSERT INTO sessions VALUES ({u}, 8, {T} + {from}, {T} + {from} + {secs})"))?;
            if who != me {
                db.execute_batch(&format!("INSERT INTO met VALUES ({u}, {T} + {from}, 8, {secs}, ''); INSERT INTO places VALUES ({u}, {T} + {from}, 1, '{world}:1', 8, 'One')"))?;
            }
        }
        Ok(())
    };
    for a_first in [true, false] {
        let _ = std::fs::remove_dir_all(&dir);
        let open = |name: &str| -> anyhow::Result<(std::path::PathBuf, history_store::Store)> {
            std::fs::create_dir_all(dir.join(name))?;
            let path = dir.join(name).join("history.sqlite3");
            let mut db = history_store::open(&path)?;
            setup(&mut db)?;
            Ok((path, db))
        };
        let ((at_a, mut a), (at_b, mut b)) = (open("a")?, open("b")?);
        // As text "900" is more than "3600", and "3600" more than "1800".
        for (long, short) in [(3600, 1800), (3600, 900)] {
            for db in [&a, &b] {
                db.execute_batch("DELETE FROM stays; DELETE FROM met; DELETE FROM places; DELETE FROM sessions; DELETE FROM observed; DELETE FROM watched; DELETE FROM device_changes")?;
            }
            visit(&a, long, &[(ann, 60, long - 60), (ben, 3000, 600)], 3100)?;
            visit(&b, short, &[(ann, 60, 600)], 120)?;
            for a_tells in [a_first, !a_first, a_first] {
                if a_tells { pull_all(&a, &mut b, "a")? } else { pull_all(&b, &mut a, "b")? }
            }
            let text = |n: i64| if n.to_string() > "3600".to_string() { n } else { 3600 };
            for (path, db) in [(&at_a, &a), (&at_b, &b)] {
                assert_eq!(db.query_row("SELECT group_concat(seconds) FROM (SELECT seconds FROM stays ORDER BY source)", [], |r| r.get::<_, String>(0))?, format!("{},{short}", text(short)));
                let shown = history_import::timeline(db);
                assert_eq!(shown.videos.iter().map(|v| v.first as i64 - T).collect::<Vec<_>>(), [120]);
                let mut together: Vec<(String, i64)> = group_explore::read_history(db).0.into_iter().collect();
                together.retain(|t| t.1 > 0);
                assert_eq!(together, [(ann.to_string(), 600)]);
                assert!(history_import::places(db, Source::Timeline, ben, 9).is_empty());
                let mut reader = Reader::open(path, me).unwrap();
                let mut times = |who| -> anyhow::Result<_> { Ok(reader.raw(who, T + 90_000)?.friend_sessions.iter().map(|i| (i.start - T, i.end - T)).collect::<Vec<_>>()) };
                assert_eq!((times(ann)?, times(ben)?), (vec![(60, 660)], vec![]));
                let raw = reader.raw(ann, T + 90_000)?;
                assert_eq!([raw.owner_sessions, raw.owner_observed].map(|v| v.iter().map(|i| i.end - T).collect::<Vec<_>>()), [[short], [short]]);
            }
        }
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn json_histories_keep_local_progress_and_merge_one_play_once() -> anyhow::Result<()> {
    use orbiters_core::{video_history, visited};
    let mut visits = visited::History::default();
    let mut videos = video_history::History::default();
    visits.record("world", 20);
    videos.record("https://example.test/1", 20, None, None);
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(include_str!("../../orbiters-core/src/history_store/schema.sql"))?;
    setup(&mut db)?;
    crate::library::publish(&mut db, &visits, &videos, None, None)?;
    let delta = crate::library::read(&db, 0)?;
    let mut local = visited::History::default();
    let mut local_videos = video_history::History::default();
    delta.merge(&mut local, &mut local_videos);
    delta.merge(&mut local, &mut local_videos);
    assert_eq!(local.worlds["world"].visits, [20]);
    assert_eq!(local_videos.videos[0].plays, 1);
    Ok(())
}

#[test]
fn reconnect_continues_after_one_page_and_forwards_deletes() -> anyhow::Result<()> {
    fn new_store() -> anyhow::Result<Connection> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../../orbiters-core/src/history_store/schema.sql"))?;
        setup(&mut db)?;
        Ok(db)
    }
    let mut a = new_store()?;
    let mut b = new_store()?;
    let mut c = new_store()?;
    a.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<1200)
        INSERT INTO stays SELECT i,'world',0,10,'Room','45' FROM n",
    )?;
    let transfer = |from: &Connection, to: &mut Connection, peer: &str| -> anyhow::Result<bool> {
        let q = cursor(to, peer, "usr_fixture")?;
        let p = page(from, &q)?;
        let more = p.more;
        apply(to, peer, &q, p)?;
        Ok(more)
    };
    assert!(transfer(&a, &mut b, "a")?);
    assert_eq!(b.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?, 512);
    a.execute_batch("DELETE FROM stays WHERE start_at=1; UPDATE stays SET seconds=140 WHERE start_at=3")?;
    while transfer(&a, &mut b, "a")? {}
    while transfer(&b, &mut c, "b")? {}
    while transfer(&c, &mut a, "c")? {}
    for db in [&a, &b, &c] {
        assert_eq!(db.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?, 1199);
        assert_eq!(db.query_row("SELECT seconds FROM stays WHERE start_at=3", [], |r| r.get::<_, i64>(0))?, 140);
    }
    Ok(())
}

#[test]
fn social_activity_survives_replay_without_messages_or_pending_actions() -> anyhow::Result<()> {
    use orbiters_core::social::*;
    let id = "usr_00000000-0000-0000-0000-000000000123";
    let mut input = Log::new("usr_me");
    input.name(id, "Player");
    input.add(id, Entry { id: "notification".into(), at: 7, way: Way::In, kind: Kind::Boop { emoji: None } });
    input.add(id, Entry { id: "message".into(), at: 8, way: Way::In, kind: Kind::Message { text: "private".into() } });
    input.watched(id, SeenVideo { at: 4, url: "https://example.test/1".into(), world: "Space".into(), exact: true });
    input.saw(
        id,
        Visit {
            at: 3,
            together: true,
            seen: Seen::Met,
            place: orbiters_core::launcher_feed::place("wrld_00000000-0000-0000-0000-000000000123:42", "Space").unwrap(),
        },
    );
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(include_str!("../../orbiters-core/src/history_store/schema.sql"))?;
    setup(&mut db)?;
    crate::library::publish(&mut db, &Default::default(), &Default::default(), Some(&input), None)?;
    let delta = crate::library::read(&db, 0)?;
    let mut out = Log::new("usr_me");
    assert!(delta.merge_activity(&mut out));
    assert!(!delta.merge_activity(&mut out));
    assert_eq!(out.entries[id].len(), 1);
    assert_eq!(out.names[id], "Player");
    assert_eq!(out.videos[id].len(), 1);
    assert_eq!(out.places[id].len(), 1);
    assert!(out.requested.is_empty());
    assert_eq!(db.query_row("SELECT count(*) FROM device_changes WHERE v LIKE '%private%'", [], |r| r.get::<_, i64>(0))?, 0);
    Ok(())
}

fn review_db() -> anyhow::Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(include_str!("../../orbiters-core/src/history_store/schema.sql"))?;
    setup(&mut db)?;
    Ok(db)
}

fn pull_all(from: &Connection, to: &mut Connection, peer: &str) -> anyhow::Result<()> {
    loop {
        let q = cursor(to, peer, "usr_me")?;
        let p = page(from, &q)?;
        let more = p.more;
        apply(to, peer, &q, p)?;
        if !more {
            return Ok(());
        }
    }
}

#[test]
fn recorder_mirror_never_erases_other_computers_intervals() -> anyhow::Result<()> {
    use orbiters_core::presence_history::{ExternalAll, Interval};
    for src in [history_store::Source::Vrcx, history_store::Source::Vrcnext] {
        let (mut a, mut b) = (review_db()?, review_db()?);
        a.execute_batch("INSERT INTO users(vrc_id) VALUES('usr_one')")?;
        for table in ["sessions", "unknown", "members"] {
            a.execute_batch(&format!(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<500)
                INSERT INTO {table} SELECT 1,{},i,i+5 FROM n",
                src as i64
            ))?;
        }
        a.execute("INSERT INTO observed VALUES(?,0,3,7)", [src as i64])?;
        pull_all(&a, &mut b, "a")?;
        b.execute("INSERT INTO sessions VALUES(1,?,800,900)", [src as i64])?;
        let local = ExternalAll { uptime: vec![Interval::new(0, 1000)], ..Default::default() };
        history_store::apply_external(&mut b, "usr_me", src, &local, 1001)?;
        let shorter = ExternalAll { uptime: vec![Interval::new(3, 5)], ..Default::default() };
        history_store::apply_external(&mut b, "usr_me", src, &shorter, 1002)?;
        pull_all(&b, &mut a, "b")?;
        for db in [&a, &b] {
            for table in ["sessions", "members", "unknown"] {
                assert_eq!(db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0))?, 500, "{table}");
            }
            assert_eq!(db.query_row("SELECT count(*) FROM observed WHERE start_at=3 AND end_at=7", [], |r| r.get::<_, i64>(0))?, 1);
        }
        b.execute("DELETE FROM sessions WHERE start_at=1", [])?;
        pull_all(&b, &mut a, "b")?;
        assert_eq!(a.query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0))?, 499);
    }
    Ok(())
}

#[test]
fn restarting_checks_missing_and_replaced_triggers_and_recovers_missed_changes() -> anyhow::Result<()> {
    let (mut a, mut b) = (review_db()?, review_db()?);
    a.execute_batch("INSERT INTO stays VALUES(1,'w',0,1,'W','1')")?;
    pull_all(&a, &mut b, "a")?;
    a.execute_batch(
        "DROP TRIGGER device_stays_INSERT; DROP TRIGGER device_stays_DELETE;
        CREATE TRIGGER device_stays_DELETE AFTER DELETE ON stays BEGIN SELECT 1; END;
        DELETE FROM stays; INSERT INTO stays VALUES(2,'w',0,2,'W','2');",
    )?;
    setup(&mut a)?;
    pull_all(&a, &mut b, "a")?;
    assert_eq!(b.query_row("SELECT start_at FROM stays", [], |r| r.get::<_, i64>(0))?, 2);
    a.execute_batch("DELETE FROM stays; INSERT INTO stays VALUES(3,'w',0,2,'W','3');")?;
    pull_all(&a, &mut b, "a")?;
    assert_eq!(b.query_row("SELECT group_concat(start_at) FROM stays", [], |r| r.get::<_, String>(0))?, "3");
    Ok(())
}

#[test]
fn a_cursor_beyond_a_restored_database_restarts_at_the_first_page() -> anyhow::Result<()> {
    let (a, mut b) = (review_db()?, review_db()?);
    a.execute_batch("INSERT INTO stays VALUES(1,'w',0,1,'W','1')")?;
    pull_all(&a, &mut b, "a")?;
    b.execute("UPDATE device_cursor SET pos=500", [])?;
    a.execute_batch("INSERT INTO stays VALUES(2,'w',0,1,'W','1')")?;
    pull_all(&a, &mut b, "a")?;
    assert_eq!(b.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?, 2);
    Ok(())
}

#[test]
fn a_restored_database_changes_generation_even_if_new_writes_overtake_the_old_cursor() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("device-restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("history.sqlite3");
    let mut a = history_store::open(&path)?;
    a.execute_batch("INSERT INTO stays VALUES(1,'w',0,1,'W','1')")?;
    setup(&mut a)?;
    let snapshot = dir.join("restore.sqlite3");
    a.execute("VACUUM INTO ?", [snapshot.to_string_lossy()])?;
    a.execute_batch("INSERT INTO stays VALUES(2,'w',0,2,'W','2')")?;
    let mut b = review_db()?;
    pull_all(&a, &mut b, "a")?;
    drop(a);
    std::fs::copy(&snapshot, &path)?;
    let mut a = history_store::open(&path)?;
    for n in 3..8 {
        a.execute("INSERT INTO stays VALUES(?,'w',0,1,'W','1')", [n])?;
    }
    setup(&mut a)?;
    pull_all(&a, &mut b, "a")?;
    assert_eq!(b.query_row("SELECT count(*) FROM stays WHERE start_at>=3", [], |r| r.get::<_, i64>(0))?, 5);
    drop(a);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn a_single_checked_backup_precedes_the_first_trigger() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("device-backup-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let mut a = history_store::open(&dir.join("history.sqlite3"))?;
    a.execute_batch("INSERT INTO stays VALUES(1,'w',0,1,'W','1')")?;
    let original = dir.join("history.sqlite3");
    assert!(backup(&original, |_| None).is_err());
    assert!(backup(&original, |_| Some(1)).is_err());
    assert!(!dir.join("history.before-device-sync").exists());
    setup(&mut a)?;
    a.execute_batch("DELETE FROM stays")?;
    setup(&mut a)?;
    let path = dir.join("history.before-device-sync");
    assert!(path.is_file());
    let saved = Connection::open(path)?;
    assert!(!saved.table_exists(None, "device_changes")?);
    assert_eq!(saved.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?, 1);
    drop((saved, a));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn refused_pages_are_never_success_and_status_resets_with_the_account() {
    use super::{cause, failure, reply_data, Exchange, HistoryState, Scope};
    use orbiters_link::Reply;
    for (reply, expected) in [
        (Reply::Busy, HistoryState::Remote),
        (Reply::Failed("account".into()), HistoryState::Account),
        (Reply::Failed("private details".into()), HistoryState::Remote),
        (Reply::NotApproved, HistoryState::Link),
        (Reply::Ignored, HistoryState::Update),
        (Reply::Version(1), HistoryState::Update),
    ] {
        let e = reply_data(reply).unwrap_err();
        assert_eq!(failure(&e), expected);
        assert!(!cause(&e).0.contains("private details"));
    }
    let service = Exchange::default();
    *service.scope.lock().unwrap() = Some(Scope {
        path: Default::default(),
        account: "me".into(),
        until: std::time::Instant::now() + std::time::Duration::from_secs(30),
        current: std::sync::Arc::new(|| true),
        playing: std::sync::Arc::new(|| false),
    });
    service.report("me", "peer".into(), HistoryState::Synced(10));
    assert_eq!(service.state("peer"), HistoryState::Synced(10));
    assert_eq!(service.state("other"), HistoryState::Connecting);
    *service.busy.lock().unwrap() = Some((std::time::Instant::now(), std::time::Instant::now()));
    service.stop();
    assert!(service.busy.lock().unwrap().is_none(), "a stop starts the busy hour anew");
    service.report("me", "peer".into(), HistoryState::Synced(20));
    assert_eq!(service.state("peer"), HistoryState::Account);
}

#[test]
fn an_older_activity_batch_preserves_a_return_already_seen_here() -> anyhow::Result<()> {
    use orbiters_core::social::*;
    let id = "usr_00000000-0000-0000-0000-000000000123";
    let at = |time, room| Visit {
        at: time, together: false, seen: Seen::List,
        place: orbiters_core::launcher_feed::place(&format!("wrld_00000000-0000-0000-0000-000000000123:{room}"), "Space").unwrap()
    };
    let mut local = Log::new("usr_me");
    local.saw(id, at(20,1));
    let mut remote = Log::new("usr_me");
    remote.saw(id, at(1,1));
    remote.saw(id, at(10,2));
    let mut db=review_db()?;
    crate::library::publish(&mut db, &Default::default(), &Default::default(), Some(&remote), None)?;
    let delta = crate::library::read(&db, 0)?;
    assert!(delta.merge_activity(&mut local));
    assert_eq!(local.places[id].iter().map(|v| v.at).collect::<Vec<_>>(),[1,10,20]);
    assert!(!delta.merge_activity(&mut local));
    Ok(())
}

#[test]
fn two_connections_opened_before_the_first_sync_both_serve_history() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("device-concurrent-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("history.sqlite3");
    let mut serve = history_store::open(&path)?;
    let mut pull = history_store::open(&path)?;
    setup(&mut pull)?;
    setup(&mut serve)?;
    let q = cursor(&pull, "other", "me")?;
    let p = page(&serve, &q)?;
    assert!(!p.more);
    drop((pull, serve));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

// Windows deletes no open file: a test closes its databases before it removes this folder.
fn tmp(name:&str)->std::path::PathBuf{let d=std::env::temp_dir().join(format!("rev2-{name}-{}",std::process::id()));let _=std::fs::remove_dir_all(&d);std::fs::create_dir_all(&d).unwrap();d}

// After one round trip, are A's own mirror rows still correctable by A's own mirror?
#[test]
fn r2_own_mirror_rows_can_still_be_corrected_after_an_echo() -> anyhow::Result<()> {
    use orbiters_core::presence_history::{ExternalAll, Interval, PersonDerived};
    let (mut a, mut b) = (review_db()?, review_db()?);
    let p=|start,end| PersonDerived{user_id:"usr_00000000-0000-0000-0000-000000000001".into(),online:vec![Interval::new(start,end)],..Default::default()};
    let one = ExternalAll { uptime: vec![Interval::new(0, 1000)], people: vec![p(100,900)], ..Default::default() };
    history_store::apply_external(&mut a, "usr_me", history_store::Source::Vrcx, &one, 1001)?;
    pull_all(&a, &mut b, "a")?;
    pull_all(&b, &mut a, "b")?;
    println!("peer-marked on A: {}", a.query_row("SELECT count(*) FROM device_peer_intervals",[],|r|r.get::<_,i64>(0))?);
    let two = ExternalAll { uptime: vec![Interval::new(0, 1000)], people: vec![p(100,500)], ..Default::default() };
    history_store::apply_external(&mut a, "usr_me", history_store::Source::Vrcx, &two, 1002)?;
    assert_eq!(a.query_row("SELECT end_at FROM sessions", [], |r| r.get::<_, i64>(0))?, 500);
    Ok(())
}

// Restore the pre-sync copy: deletions made since stay deleted, own rows come back.
#[test]
fn r2_restoring_the_first_backup_does_not_resurrect_deletions() -> anyhow::Result<()> {
    let dir=tmp("restore"); let path=dir.join("history.sqlite3");
    let mut a=history_store::open(&path)?;
    a.execute_batch("INSERT INTO stays VALUES(1,'w',0,1,'W','1'),(2,'w',0,1,'W','1')")?;
    setup(&mut a)?;
    let mut b=review_db()?;
    pull_all(&a,&mut b,"a")?; pull_all(&b,&mut a,"b")?;
    a.execute_batch("DELETE FROM stays WHERE start_at=1; INSERT INTO stays VALUES(3,'w',0,1,'W','1')")?;
    pull_all(&a,&mut b,"a")?;
    drop(a);
    for x in ["sqlite3","sqlite3-wal","sqlite3-shm"] {let _=std::fs::remove_file(dir.join(format!("history.{x}")));}
    std::fs::copy(dir.join("history.before-device-sync"),&path)?;
    let mut a=history_store::open(&path)?; setup(&mut a)?;
    pull_all(&a,&mut b,"a")?; pull_all(&b,&mut a,"b")?; pull_all(&a,&mut b,"a")?;
    for d in [&a,&b]{assert_eq!(d.query_row("SELECT group_concat(start_at) FROM (SELECT start_at FROM stays ORDER BY 1)",[],|r|r.get::<_,String>(0))?,"2,3");}
    drop(a); std::fs::remove_dir_all(dir)?; Ok(())
}

// Backup made, first setup did not commit (disk full, quit). Days later setup works: is the copy of that day?
#[test]
fn r2_the_backup_is_of_the_moment_before_the_first_trigger() -> anyhow::Result<()> {
    let dir=tmp("stale"); let path=dir.join("history.sqlite3");
    let mut a=history_store::open(&path)?;
    backup(&path, |_| Some(1<<40))?;
    a.execute_batch("INSERT INTO stays VALUES(5,'w',0,1,'W','1')")?;
    setup(&mut a)?;
    let n:i64=Connection::open(dir.join("history.before-device-sync"))?.query_row("SELECT count(*) FROM stays",[],|r|r.get(0))?;
    drop(a); std::fs::remove_dir_all(dir)?; assert_eq!(n,1,"the copy misses what was recorded since"); Ok(())
}

// A crash between the checkpoint file and the commit: harmless replay?
#[test]
fn r2_crash_between_watermark_and_commit_loses_nothing() -> anyhow::Result<()> {
    let dir=tmp("crash"); let path=dir.join("history.sqlite3");
    let mut a=history_store::open(&path)?; setup(&mut a)?;
    let mut b=review_db()?;
    a.execute_batch("INSERT INTO stays VALUES(1,'w',0,1,'W','1')")?;
    pull_all(&a,&mut b,"a")?;
    b.execute_batch("DELETE FROM stays")?;
    std::fs::write(dir.join("history.device-watermark"),"other 9 9")?;
    setup(&mut a)?;
    pull_all(&a,&mut b,"a")?; pull_all(&b,&mut a,"b")?;
    assert_eq!(a.query_row("SELECT count(*) FROM stays",[],|r|r.get::<_,i64>(0))?,0);
    drop(a); std::fs::remove_dir_all(dir)?; Ok(())
}

// REPLACE from the older app (triggers fire there too), and an older version's DELETE.
#[test]
fn r2_an_older_app_writing_the_same_file_is_followed() -> anyhow::Result<()> {
    let (a,mut b)=(review_db()?,review_db()?);
    a.execute_batch("INSERT INTO users(vrc_id) VALUES('usr_x'); INSERT INTO sessions VALUES(1,0,10,20); INSERT OR REPLACE INTO sessions VALUES(1,0,10,30); INSERT OR IGNORE INTO sessions VALUES(1,0,10,40);")?;
    pull_all(&a,&mut b,"a")?;
    assert_eq!(b.query_row("SELECT end_at FROM sessions",[],|r|r.get::<_,i64>(0))?,30);
    Ok(())
}

#[test]
fn a_new_reader_replays_deferred_rows_and_their_deletions() -> anyhow::Result<()> {
    let (a, mut b) = (review_db()?, review_db()?);
    a.execute_batch(
        r#"INSERT INTO device_changes(kind,k,v,rev) VALUES
        ('future','[1,"w",1]','[30,"W","1"]',1),
        ('future','[2,"w",1]','[90,"W","1"]',1)"#,
    )?;
    pull_all(&a, &mut b, "a")?;
    a.execute_batch(r#"INSERT OR REPLACE INTO device_changes(kind,k,v,rev) VALUES('future','[2,"w",1]',NULL,2)"#)?;
    pull_all(&a, &mut b, "a")?;
    setup(&mut b)?;
    assert_eq!(b.query_row("SELECT count(*) FROM device_deferred", [], |r| r.get::<_, i64>(0))?, 2);
    b.execute_batch("INSERT INTO stays VALUES(2,'w',1,90,'W','1'); UPDATE device_deferred SET kind='stays'")?;
    setup(&mut b)?;
    assert_eq!(b.query_row("SELECT group_concat(start_at) FROM stays", [], |r| r.get::<_, String>(0))?, "1");
    assert_eq!(b.query_row("SELECT count(*) FROM device_deferred", [], |r| r.get::<_, i64>(0))?, 0);
    Ok(())
}

#[test]
fn room_for_a_copy_alone_is_not_room_for_the_change_log() -> anyhow::Result<()> {
    let dir = tmp("space");
    let path = dir.join("history.sqlite3");
    let db = history_store::open(&path)?;
    let free = orbiters_core::history_backup::KEEP_FREE + 7 * orbiters_core::history_backup::needed(&[path.clone()]);
    assert_eq!(super::failure(&backup(&path, |_| Some(free)).unwrap_err()), super::HistoryState::Space);
    drop(db);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn only_the_rolling_place_cache_is_bounded_on_both_sides() -> anyhow::Result<()> {
    use orbiters_core::social::*;
    let (mut a, mut b) = (review_db()?, review_db()?);
    let id = "usr_00000000-0000-0000-0000-000000000123";
    a.execute("INSERT INTO users(vrc_id) VALUES(?)", [id])?;
    let mut log = Log::new("usr_me");
    for i in 1..=90 {
        let loc = format!("wrld_00000000-0000-0000-0000-000000000123:{i}");
        a.execute("INSERT INTO places VALUES(1,?,0,?,1,'World')", rusqlite::params![i, loc])?;
        log.saw(id, Visit { at: i, together: false, seen: Seen::List, place: orbiters_core::launcher_feed::place(&loc, "World").unwrap() });
        if i % 30 == 0 {
            crate::library::publish(&mut a, &Default::default(), &Default::default(), Some(&log), None)?;
            pull_all(&a, &mut b, "a")?;
        }
    }
    for db in [&a, &b] {
        assert_eq!(db.query_row("SELECT count(*) FROM device_changes WHERE kind='device_social'", [], |r| r.get::<_, i64>(0))?, PLACES_KEPT as i64);
        assert_eq!(db.query_row("SELECT min(CAST(substr(event,3) AS INTEGER)) FROM device_social", [], |r| r.get::<_, i64>(0))?, 31);
        assert_eq!(db.query_row("SELECT count(*) FROM places", [], |r| r.get::<_, i64>(0))?, 90);
    }
    Ok(())
}

#[test]
fn an_initial_copy_continues_between_turns_except_during_play() {
    use super::{continue_copy, HistoryState::*};
    assert!(continue_copy(More, false));
    assert!(!continue_copy(More, true));
    assert!(!continue_copy(Link, false));
    assert!(!continue_copy(Synced(42), false));
}

#[test]
fn cleanup_only_takes_interrupted_backups_for_this_database() -> anyhow::Result<()> {
    let dir = tmp("cleanup");
    let path = dir.join("history.sqlite3");
    let mut db = history_store::open(&path)?;
    for name in ["history.sync-42.partial", "other.sync-42.partial", "history.sync-notes.partial"] {
        std::fs::write(dir.join(name), b"leftover")?;
    }
    setup(&mut db)?;
    assert!(!dir.join("history.sync-42.partial").exists());
    assert!(dir.join("other.sync-42.partial").exists());
    assert!(dir.join("history.sync-notes.partial").exists());
    drop(db);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn one_turn_crosses_the_old_64_page_limit_over_a_direct_link() -> anyhow::Result<()> {
    use super::{Exchange, HistoryState};
    use orbiters_link::{
        device_id_of,
        memory::{FixedCost, MemoryBoard, MemoryPeers, NoBlobs},
        Background, Bind, Config, Handlers, PeerPath,
    };
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    let dir = tmp("large-turn");
    let (a, b) = (Exchange::default(), Exchange::default());
    let board = MemoryBoard::new();
    let start = |seed: u8, peer: u8, service: &Exchange| {
        let mut config = Config::new([seed; 32], dir.join(seed.to_string()));
        config.bind = Bind::Loopback;
        config.lan_discovery = false;
        config.port_mapping = false;
        Background::start(
            config,
            MemoryPeers::new([device_id_of(&[peer; 32])]),
            board.device(device_id_of(&[seed; 32])),
            Arc::new(NoBlobs),
            Arc::new(FixedCost::default()),
            service.handlers(Handlers::new()),
        )
        .map(Arc::new)
    };
    let path = dir.join("from.sqlite3");
    let dest = dir.join("to.sqlite3");
    let mut db = history_store::open(&path)?;
    // A page takes half a megabyte: with names this long, one row each.
    db.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<70) INSERT INTO stays SELECT i,'world',1,20,hex(zeroblob(132000)),'42' FROM n",
    )?;
    setup(&mut db)?;
    let first = serde_json::to_value(page(&db, &cursor(&db, "peer", "usr_test")?)?)?;
    assert_eq!(first["rows"].as_array().map(Vec::len), Some(1));
    drop(db);
    let source = start(1, 2, &a)?;
    let until = Instant::now() + Duration::from_secs(90);
    a.turn(&source, "usr_test".into(), path, until, Arc::new(|| true));
    let target = start(2, 1, &b)?;
    while !matches!(target.status().borrow().peers.get(&source.id()), Some(PeerPath::Direct { .. })) {
        assert!(Instant::now() < until, "missing direct path");
        target.signalling_changed();
        target.reach_all(Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(100));
    }
    b.turn(&target, "usr_test".into(), dest.clone(), until, Arc::new(|| true));
    while b.working.load(std::sync::atomic::Ordering::Acquire) {
        assert!(Instant::now() < until, "copy stalled");
        std::thread::sleep(Duration::from_millis(50));
    }
    let count = history_store::open(&dest)?.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?;
    let state = b.state(&source.id().to_string());
    drop((source, target));
    std::fs::remove_dir_all(dir)?;
    assert_eq!(count, 70, "one turn ended at {state:?}");
    assert!(matches!(state, HistoryState::Synced(_)));
    Ok(())
}

/// A real history, by hand: `N4N0_HISTORY_COPY` names a COPY of a history database. Its setup and a first copy to an empty
/// computer and back, with their times and sizes; every row there before is there after, on both. Prints counts only.
#[test]
#[ignore = "needs a copy of a real history"]
fn a_real_history_is_set_up_and_copied_whole() -> anyhow::Result<()> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::time::Instant;
    let path = std::path::PathBuf::from(std::env::var("N4N0_HISTORY_COPY")?);
    anyhow::ensure!(path.to_string_lossy().contains("history-trial"), "only a copy in a history-trial folder");
    let mb = |p: &std::path::Path| std::fs::metadata(p).map_or(0, |m| m.len() >> 20);
    let wal = |p: &std::path::Path| std::path::PathBuf::from(format!("{}-wal", p.display()));
    // Every person's row number is this computer's own: compared by their VRChat id.
    const TABLES: [(&str, &str); 10] = [
        ("users", "vrc_id"), ("sessions", "user_idx"), ("observed", ""), ("members", "user_idx"), ("unknown", "user_idx"),
        ("stays", ""), ("met", "user_idx"), ("watched", ""), ("worn", ""), ("places", "user_idx"),
    ];
    // Rows of a table as an order-free sum of hashes, with how many.
    let print = |db: &Connection, table: &str, person: &str| -> anyhow::Result<(u64, u64)> {
        let cols: Vec<String> = db.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let list = cols.iter().filter(|c| !(table == "users" && *c == "id"))
            .map(|c| if c == person && person == "user_idx" { "(SELECT vrc_id FROM users u WHERE u.id=t.user_idx)".into() } else { format!("t.{c}") })
            .collect::<Vec<_>>();
        let mut q = db.prepare(&format!("SELECT {} FROM {table} t", list.join(",")))?;
        let mut rows = q.query([])?;
        let (mut sum, mut n) = (0u64, 0u64);
        while let Some(r) = rows.next()? {
            let mut h = DefaultHasher::new();
            for i in 0..list.len() {
                format!("{:?}", r.get_ref(i)?).hash(&mut h);
            }
            sum = sum.wrapping_add(h.finish());
            n += 1;
        }
        Ok((n, sum))
    };
    let all = |db: &Connection| -> anyhow::Result<Vec<(u64, u64)>> { TABLES.iter().map(|(t, p)| print(db, t, p)).collect() };
    let mut a = history_store::open(&path)?;
    let before = all(&a)?;
    let size = mb(&path);
    let t = Instant::now();
    setup(&mut a)?;
    println!("setup {:.1} s; {size} -> {} MB, log {} MB", t.elapsed().as_secs_f32(), mb(&path), mb(&wal(&path)));
    let after = all(&a)?;
    for (i, (table, _)) in TABLES.iter().enumerate() {
        println!("{table}: {} rows before, {} after the setup, same content: {}", before[i].0, after[i].0, before[i] == after[i]);
    }
    let other = path.with_file_name("second.sqlite3");
    let mut b = history_store::open(&other)?;
    setup(&mut b)?;
    let copy = |from: &Connection, to: &mut Connection, peer: &str| -> anyhow::Result<(u32, u64, f32)> {
        let (t, mut pages, mut bytes) = (Instant::now(), 0, 0u64);
        loop {
            let q = cursor(to, peer, "usr_trial")?;
            let data = serde_json::to_vec(&page(from, &q)?)?;
            bytes += data.len() as u64;
            pages += 1;
            let p: Page = serde_json::from_slice(&data)?;
            let more = p.more;
            apply(to, peer, &q, p)?;
            if !more {
                return Ok((pages, bytes >> 20, t.elapsed().as_secs_f32()));
            }
        }
    };
    println!("to an empty computer (pages, MB, s): {:?}; {} MB there", copy(&a, &mut b, "a")?, mb(&other));
    println!("back (pages, MB, s): {:?}", copy(&b, &mut a, "b")?);
    let (here, there) = (all(&a)?, all(&b)?);
    for (i, (table, _)) in TABLES.iter().enumerate() {
        println!("{table}: here {} ({}), there {} ({})", here[i].0, here[i] == before[i], there[i].0, there[i] == before[i]);
    }
    println!("quick_check: {}", a.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))?);
    let lost: Vec<_> = TABLES.iter().enumerate().filter(|(i, _)| here[*i].0 < before[*i].0 || there[*i].0 < before[*i].0).map(|(_, t)| t.0).collect();
    anyhow::ensure!(before == after && lost.is_empty(), "rows lost: {lost:?}");
    Ok(())
}

/// Issue 58883: the Mac's app closed while the PC read its history, and the PC reported a fault.
#[test]
fn a_computer_that_goes_away_is_no_fault_to_report() {
    use super::{went_away, HistoryState, Problem};
    use orbiters_link::LinkError as E;
    for gone in [E::Closed("x".into()), E::Unreachable, E::Timeout, E::Stopped, E::NotDirect, E::OutboundOnly, E::BothOutboundOnly] {
        assert!(went_away(&gone.into()));
    }
    assert!(went_away(&Problem(HistoryState::Link, "history disconnected").into()));
    for fault in [E::Protocol("x".into()), E::TooLarge, E::NotApproved] {
        assert!(!went_away(&fault.into()));
    }
    assert!(went_away(&Problem(HistoryState::Remote, "remote history unavailable").into()));
    assert!(!went_away(&Problem(HistoryState::Account, "x").into()));
    assert!(!went_away(&rusqlite::Error::InvalidQuery.into()));
}

/// Production 60291: a pull that found the database busy was reported at once, though the next one went through.
#[test]
fn a_busy_database_is_reported_after_an_hour_of_it_and_not_before() {
    use std::time::{Duration, Instant};
    let (began, mut busy) = (Instant::now(), None);
    let mut at = |minutes: u64| super::busy_for_long(&mut busy, began + Duration::from_secs(60 * minutes));
    let told: Vec<u64> = (0..=130).step_by(2).filter(|m| at(*m)).collect();
    assert_eq!(told, [60, 120]);
    assert!(!at(500), "nothing was asked for hours: no hour of it");
}

/// The same report said only "history pull interrupted (…)": the log masks a cause that is a text.
#[test]
fn the_log_says_the_cause_and_never_a_free_text() {
    use super::{cause, HistoryState, Problem};
    use orbiters_core::app_log::Plain as _;
    use orbiters_link::LinkError as E;
    for (e, said) in [
        (E::Closed("10.0.0.7 secret".into()).into(), "connection closed"),
        (E::Protocol("secret".into()).into(), "link protocol error"),
        (E::Unreachable.into(), "the device could not be reached"),
        (Problem(HistoryState::Link, "history disconnected").into(), "history disconnected"),
        (std::io::Error::new(std::io::ErrorKind::NotFound, "/Users/secret").into(), "I/O NotFound"),
        (anyhow::anyhow!("/Users/secret"), "an error of words alone"),
    ] as [(anyhow::Error, &str); 6]
    {
        assert_eq!(cause(&e).plain(), said);
    }
}

/// What one computer saw of the friends is there for the tools closed on the other, and a peer of before that table keeps it until it is
/// updated.
#[test]
fn the_friends_journal_goes_to_the_other_computers_and_waits_in_one_not_updated_yet() -> anyhow::Result<()> {
    use orbiters_core::friend_journal::{self as journal, Event, Kind};
    const FRIEND: &str = "usr_00000000-0000-4000-8000-000000000001";
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
    let (mut a, mut b) = (review_db()?, review_db()?);
    // The numbers of people differ from a computer to the other.
    b.execute_batch("INSERT INTO users(vrc_id) VALUES('usr_else')")?;
    let event = Event { a: "wrld_a:1".into(), b: "World".into(), seconds: 5, was_a: "private".into(), ..Event::new(FRIEND, "Moon", now, Kind::Moved) };
    journal::keep(&mut a, std::slice::from_ref(&event), now)?;
    pull_all(&a, &mut b, "a")?;
    assert_eq!(journal::after(&b, 0, 9)?, [(1, Some(event.clone()))]);
    // The same row back is no new one.
    pull_all(&b, &mut a, "b")?;
    assert_eq!(journal::last(&a), 1);
    // As a computer of today's version has it: set aside under its kind, taken in by the version that knows it.
    let mut c = review_db()?;
    let (k, v): (String, String) = a.query_row("SELECT k,v FROM device_changes WHERE kind='friend_events'", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    c.execute("INSERT INTO device_deferred VALUES('friend_events',?,?,1)", [k, v])?;
    setup(&mut c)?;
    assert_eq!(journal::after(&c, 0, 9)?, [(1, Some(event))]);
    Ok(())
}

#[test]
fn an_old_journal_row_goes_here_without_a_deletion_for_the_others() -> anyhow::Result<()> {
    use orbiters_core::friend_journal::{self as journal, Event, Kind};
    const FRIEND: &str = "usr_00000000-0000-4000-8000-000000000001";
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
    let mut a = review_db()?;
    let old = now - journal::KEPT_MS - 1000;
    journal::keep(&mut a, &[Event::new(FRIEND, "Moon", old, Kind::Online)], old)?;
    journal::keep(&mut a, &[Event::new(FRIEND, "Moon", now, Kind::Offline)], now)?;
    let generation: String = a.query_row("SELECT generation FROM device_stream", [], |r| r.get(0))?;
    setup(&mut a)?;
    assert_eq!(journal::after(&a, 0, 9)?.len(), 1);
    assert_eq!(a.query_row("SELECT count(*),count(v) FROM device_changes WHERE kind='friend_events'", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?, (1, 1));
    assert_eq!(a.query_row("SELECT generation FROM device_stream", [], |r| r.get::<_, String>(0))?, generation);
    Ok(())
}

/// The tools known since 2026-12-24 (numbers above VRCNext's) go to a computer of today's version, and to one of before that is not stopped
/// by them: it refuses a whole page with a number it does not know under a table's name, and keeps rows of a kind it does not know.
#[test]
fn rows_of_the_newer_tools_go_under_a_kind_an_older_version_sets_aside() -> anyhow::Result<()> {
    let (mut a, mut b) = (review_db()?, review_db()?);
    a.execute_batch("INSERT INTO users(vrc_id) VALUES('usr_x'); INSERT INTO stays VALUES(1,'w',1,30,'W','1'),(1,'w',4,30,'W','1'),(2,'w',4,60,'W','1'); INSERT INTO sessions VALUES(1,4,10,20); INSERT INTO met VALUES(1,10,4,45,'X')")?;
    let sent = serde_json::to_value(page(&a, &cursor(&b, "a", "usr_me")?)?)?;
    let kinds: Vec<(&str, &str)> = sent["rows"].as_array().unwrap().iter().map(|c| (c["kind"].as_str().unwrap(), c["k"].as_str().unwrap())).filter(|(k, _)| *k != "users").collect();
    for (kind, k) in &kinds {
        let source: i64 = serde_json::from_str::<Vec<serde_json::Value>>(k)?.iter().rev().find_map(|v| v.as_i64()).unwrap();
        if kind.ends_with("stays") {
            assert_eq!(kind.starts_with("other:"), source > 3, "{kind} {k}");
        }
    }
    assert_eq!(kinds.iter().filter(|(k, _)| k.starts_with("other:")).count(), 4, "{kinds:?}");
    pull_all(&a, &mut b, "a")?;
    let count = |db: &Connection, sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0));
    assert_eq!(count(&b, "SELECT count(*) FROM stays")?, 3);
    assert_eq!(count(&b, "SELECT count(*) FROM sessions WHERE source = 4")? + count(&b, "SELECT count(*) FROM met WHERE source = 4")?, 2);
    assert_eq!(count(&b, "SELECT count(*) FROM device_deferred")?, 0);
    // There and back is nothing new, and a deletion goes the same way.
    pull_all(&b, &mut a, "b")?;
    assert_eq!(count(&a, "SELECT count(*) FROM stays")?, 3);
    b.execute_batch("DELETE FROM stays WHERE source = 4 AND start_at = 2")?;
    pull_all(&b, &mut a, "b")?;
    assert_eq!(count(&a, "SELECT count(*) FROM stays")?, 2);
    Ok(())
}

/// What an older version set aside is taken in once it is updated; a tool newer still waits on, and stops nothing.
#[test]
fn rows_of_a_tool_not_known_yet_wait_for_the_update() -> anyhow::Result<()> {
    let mut c = review_db()?;
    let mut add = c.prepare("INSERT INTO device_deferred VALUES(?1,?2,?3,1)")?;
    for i in 0..700 {
        add.execute(["other:stays", &format!("[{i},\"w\",99]"), "[30,\"W\",\"1\"]"])?;
    }
    add.execute(["other:stays", "[1,\"w\",4]", "[30,\"W\",\"1\"]"])?;
    add.execute(["other:stays", "[999,\"w\",4]", "[30,\"W\",\"1\"]"])?;
    add.execute(["other:nothing", "[1]", "[1]"])?;
    drop(add);
    setup(&mut c)?;
    assert_eq!(c.query_row("SELECT group_concat(start_at) FROM (SELECT start_at FROM stays WHERE source = 4 ORDER BY 1)", [], |r| r.get::<_, String>(0))?, "1,999");
    assert_eq!(c.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?, 2);
    assert_eq!(c.query_row("SELECT count(*) FROM device_deferred", [], |r| r.get::<_, i64>(0))?, 701);
    // One that comes now is set aside too, and the page goes on.
    let a = review_db()?;
    a.execute_batch(r#"INSERT INTO device_changes(kind,k,v,rev) VALUES('stays','[5,"w",99]','[30,"W","1"]',1),('stays','[6,"w",1]','[30,"W","1"]',1)"#)?;
    pull_all(&a, &mut c, "a")?;
    assert_eq!(c.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?, 3);
    assert_eq!(c.query_row("SELECT count(*) FROM device_deferred", [], |r| r.get::<_, i64>(0))?, 701, "of the same key as one there");
    Ok(())
}

/// How often serving was noted as a fault, in this process.
pub(super) static SERVE_FAULTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Batch 1239: a computer signed out of VRChat noted "could not serve history" at every request of the other, for hours.
#[test]
fn a_computer_with_no_vrchat_account_says_so_to_the_other_and_notes_no_fault() {
    use super::{Exchange, HISTORY};
    use orbiters_link::memory::{FixedCost, MemoryBoard, MemoryPeers, NoBlobs};
    use orbiters_link::{device_id_of, Background, Bind, Config, Handlers, PeerPath, Reply};
    use std::sync::{atomic::Ordering, Arc};
    use std::time::{Duration, Instant};
    let dir = tmp("signed-out");
    let board = MemoryBoard::new();
    let id = |seed: u8| device_id_of(&[seed; 32]);
    let start = |seed: u8, peer: u8, handlers: Handlers| {
        let mut config = Config::new([seed; 32], dir.join(seed.to_string()));
        config.bind = Bind::Loopback;
        config.lan_discovery = false;
        config.port_mapping = false;
        config.publish_interval = Duration::from_millis(200);
        Background::start(config, MemoryPeers::new([id(peer)]), board.device(id(seed)), Arc::new(NoBlobs), Arc::new(FixedCost::default()), handlers).unwrap()
    };
    let signed_out = Exchange::default();
    let a = start(51, 52, signed_out.handlers(Handlers::new()));
    let b = start(52, 51, Handlers::new());
    a.maintain_peers(&[], &[]);
    b.maintain_peers(&[], &[]);
    let until = Instant::now() + Duration::from_secs(20);
    while !matches!(b.status().borrow().peers.get(&id(51)), Some(PeerPath::Direct { .. })) {
        assert!(Instant::now() < until, "not linked");
        std::thread::sleep(Duration::from_millis(20));
    }
    let faults = SERVE_FAULTS.load(Ordering::SeqCst);
    let body = serde_json::to_vec(&serde_json::json!({ "account": "usr_me", "generation": "", "after": 0 })).unwrap();
    for _ in 0..3 {
        assert_eq!(b.block_on(|l| l.call(id(51), HISTORY, &body)).unwrap(), Reply::Failed("account".into()));
    }
    assert_eq!(SERVE_FAULTS.load(Ordering::SeqCst), faults, "no fault noted");
}

/// Batch 1236: a computer imports one copy of a tool's file and another a later one before they meet; whichever tells the other first, both end with the same
/// and count the visit that is in both once, the shorter. A third import on one of them takes the place of both, and what is taken out there stays
/// out on both.
#[test]
fn two_imports_of_one_tool_a_third_and_the_removal_end_the_same_on_both() -> anyhow::Result<()> {
    use orbiters_core::{foreign, history_import};
    use std::sync::atomic::AtomicBool;
    const ME: &str = "usr_00000000-0000-4000-8000-0000000000aa";
    const ANN: &str = "usr_00000000-0000-4000-8000-0000000000bb";
    const AT: i64 = 1_790_000_000;
    let stop = AtomicBool::new(false);
    let dir = std::env::temp_dir().join(format!("device-imports-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // VRC PhotoN's own tables; each visit: when, how long, how long Ann was there.
    let file = |name: &str, visits: &[(i64, i64, i64)]| -> anyhow::Result<std::path::PathBuf> {
        let path = dir.join(name);
        let db = Connection::open(&path)?;
        db.execute_batch(
            "CREATE TABLE worlds (id INTEGER PRIMARY KEY AUTOINCREMENT, world_id TEXT NOT NULL UNIQUE, name TEXT, name_source TEXT, alias TEXT, first_seen TEXT NOT NULL, last_seen TEXT NOT NULL);
             CREATE TABLE sessions (id INTEGER PRIMARY KEY AUTOINCREMENT, log_file TEXT NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER, world_id INTEGER NOT NULL REFERENCES worlds(id), instance_id TEXT);
             CREATE TABLE session_players (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, user_id TEXT NOT NULL, display_name TEXT NOT NULL, joined_at INTEGER NOT NULL, left_at INTEGER, UNIQUE(session_id, user_id));
             INSERT INTO worlds VALUES (1, 'wrld_00000000-0000-4000-8000-000000000001', 'One', NULL, NULL, '', '');",
        )?;
        for (i, (at, secs, ann)) in visits.iter().enumerate() {
            let id = i as i64 + 1;
            db.execute("INSERT INTO sessions VALUES (?1, 'a', ?2, ?3, 1, '1')", [id, *at, at + secs])?;
            for (who, name, secs) in [(ME, "Me", secs), (ANN, "Ann", ann)] {
                db.execute("INSERT INTO session_players (session_id, user_id, display_name, joined_at, left_at) VALUES (?1, ?2, ?3, ?4, ?5)", rusqlite::params![id, who, name, at, at + secs])?;
            }
        }
        Ok(path)
    };
    // What there is, of every table with a tool's number, by what does not differ between computers.
    let all = |db: &Connection| -> anyhow::Result<String> {
        let mut said = String::new();
        for sql in [
            "SELECT start_at || ' ' || seconds || ' ' || world FROM stays ORDER BY 1",
            "SELECT u.vrc_id || ' ' || start_at || ' ' || seconds FROM met JOIN users u ON u.id = user_idx ORDER BY 1",
            "SELECT u.vrc_id || ' ' || at || ' ' || location FROM places JOIN users u ON u.id = user_idx ORDER BY 1",
            "SELECT u.vrc_id || ' ' || start_at || ' ' || end_at FROM sessions JOIN users u ON u.id = user_idx ORDER BY 1",
            "SELECT kind || ' ' || start_at || ' ' || end_at FROM observed ORDER BY 1",
        ] {
            let mut q = db.prepare(sql)?;
            let rows = q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            said += &format!("{rows:#?}");
        }
        Ok(said)
    };
    let shown = |db: &Connection| history_import::timeline(db).stays.iter().map(|s| (s.start - AT, s.seconds)).collect::<Vec<_>>();
    for a_first in [true, false] {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let open = |name: &str| -> anyhow::Result<history_store::Store> {
            std::fs::create_dir_all(dir.join(name))?;
            let mut db = history_store::open(&dir.join(name).join("history.sqlite3"))?;
            setup(&mut db)?;
            Ok(db)
        };
        let (mut a, mut b) = (open("a")?, open("b")?);
        // The numbers of people differ from a computer to the other.
        b.execute_batch("INSERT INTO users(vrc_id) VALUES('usr_else')")?;
        let import = |db: &Connection, path: &std::path::Path| {
            let held = foreign::take(db, ME, path, None, AT + 900_000, &stop).unwrap();
            foreign::import(db, ME, &held, true, false, AT + 900_000, &stop, &mut |_, _| {}).unwrap();
        };
        let meet = |a: &mut Connection, b: &mut Connection| -> anyhow::Result<()> {
            for a_tells in [a_first, !a_first, a_first] {
                if a_tells { pull_all(a, b, "a")? } else { pull_all(b, a, "b")? }
            }
            Ok(())
        };
        import(&a, &file("first", &[(AT, 3600, 600), (AT + 10_000, 60, 60)])?);
        import(&b, &file("second", &[(AT + 5, 1800, 300), (AT + 20_000, 60, 60)])?);
        meet(&mut a, &mut b)?;
        assert_eq!(all(&a)?, all(&b)?);
        for db in [&a, &b] {
            assert_eq!(shown(db), [(5, Some(1800)), (10_000, Some(60)), (20_000, Some(60))], "the shorter one, and what only one of them had");
            assert_eq!(foreign::came_from(db, ME, history_store::Source::PhotoN).visits, 4);
        }
        // A third copy, on one of them, takes the place of both.
        import(&b, &file("third", &[(AT + 2, 2400, 900)])?);
        meet(&mut a, &mut b)?;
        assert_eq!(all(&a)?, all(&b)?);
        assert_eq!(a.query_row("SELECT group_concat(start_at - 1790000000) FROM (SELECT start_at FROM stays ORDER BY 1)", [], |r| r.get::<_, String>(0))?, "2,10000,20000");
        // Another recorder's visit of the same time is nobody's to take out with it.
        a.execute_batch("INSERT INTO stays VALUES (1790000002, 'wrld_x', 1, 30, 'X', '1')")?;
        foreign::remove(&a, history_store::Source::PhotoN).unwrap();
        meet(&mut a, &mut b)?;
        meet(&mut a, &mut b)?;
        for db in [&a, &b] {
            assert!(!foreign::came_from(db, ME, history_store::Source::PhotoN).any, "it came back");
            assert_eq!(db.query_row("SELECT count(*) FROM stays", [], |r| r.get::<_, i64>(0))?, 1);
        }
        assert_eq!(all(&a)?, all(&b)?);
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// What nightly.18 wrote of a look at the live list: the end of everyone online, at every save.
fn as_nightly_18(db: &mut Connection, mut look: history_store::LiveBatch) -> anyhow::Result<()> {
    for (id, start, end) in std::mem::take(&mut look.online) {
        let u = history_store::user_idx(db, &id)?;
        db.execute("INSERT INTO sessions VALUES (?1, 0, ?2, ?3) ON CONFLICT (user_idx, source, start_at) DO UPDATE SET end_at = max(end_at, excluded.end_at)", [u, start, end])?;
        db.execute("UPDATE users SET last_online_at = max(last_online_at, ?2) WHERE id = ?1", [u, end])?;
    }
    let mut rest = history_store::Pending::default();
    rest.add(look);
    history_store::apply_live(db, rest)?;
    Ok(())
}

/// Two computers of one person record the same friends, each on and off at its own times, and exchange what they have every minute they are both on:
/// both this version, and one of them nightly.18. In the end both say the same, which is what the two saw between them, but for the seconds of one
/// save where the two wrote one and the same session. Which sessions are open never leaves a computer, and a save queues a handful of rows.
#[test]
fn two_computers_that_record_at_once_end_with_what_both_saw() -> anyhow::Result<()> {
    use history_store::{apply_live, LiveRecorder, Pending, Reader};
    use orbiters_core::presence_history::{merge_intervals, subtract_intervals, Interval};
    const ME: &str = "usr_00000000-0000-4000-8000-0000000000ff";
    const T: i64 = 1_790_000_000;
    let who = |n: usize| format!("usr_{n:08x}-0000-4000-8000-000000000000");
    for earlier in [false, true] {
        let dir = tmp(&format!("two-live-{earlier}"));
        let path = |n: usize| dir.join(format!("{n}.sqlite3"));
        // Two that meet, and what each saw by itself.
        let mut met = [history_store::open(&path(0))?, history_store::open(&path(1))?];
        let mut alone = [history_store::open(&path(2))?, history_store::open(&path(3))?];
        for db in &mut met {
            setup(db)?;
        }
        let mut recorders = [LiveRecorder::default(), LiveRecorder::default()];
        let mut on = [true, true];
        let mut friends = [false; 70];
        let mut dice = 0x2545_f491_4f6c_dd1du64;
        let mut roll = |n: u64| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            dice % n
        };
        let (mut queued, mut saves) = (0i64, 0i64);
        for k in 0..600i64 {
            let t = T + k * 30;
            for _ in 0..roll(4) {
                friends[roll(70) as usize] ^= true;
            }
            for c in 0..2 {
                if roll(90) == 0 {
                    on[c] ^= true;
                    if !on[c] && roll(2) == 0 {
                        // A quit; otherwise it is killed.
                        recorders[c].terminate();
                        let mut last = Pending::default();
                        last.end_run();
                        apply_live(&mut met[c], last)?;
                    }
                    recorders[c] = LiveRecorder::default();
                }
                if !on[c] {
                    continue;
                }
                let list: Vec<(String, bool)> = friends.iter().enumerate().map(|(n, f)| (who(n), *f)).collect();
                let look = recorders[c].observe(ME, t, &list, true, true);
                as_nightly_18(&mut alone[c], look.clone())?;
                let high = |db: &Connection| db.query_row("SELECT coalesce(max(seq), 0) FROM device_changes", [], |r| r.get::<_, i64>(0));
                let before = high(&met[c])?;
                if earlier && c == 1 {
                    as_nightly_18(&mut met[c], look)?;
                } else {
                    let first = look.run_roster.is_some();
                    let mut pending = Pending::default();
                    pending.add(look);
                    apply_live(&mut met[c], pending)?;
                    if !first {
                        queued += high(&met[c])? - before;
                        saves += 1;
                    }
                }
            }
            if on == [true, true] && k % 2 == 0 {
                let (a, b) = met.split_at_mut(1);
                pull_all(&a[0], &mut b[0], "a")?;
                pull_all(&b[0], &mut a[0], "b")?;
            }
        }
        for c in 0..2 {
            let mut last = Pending::default();
            last.end_run();
            apply_live(&mut met[c], last)?;
        }
        let (a, b) = met.split_at_mut(1);
        for _ in 0..2 {
            pull_all(&a[0], &mut b[0], "a")?;
            pull_all(&b[0], &mut a[0], "b")?;
        }
        let mut readers: Vec<Reader> = (0..4).map(|n| Reader::open(&path(n), ME).unwrap()).collect();
        let now = T + 100_000;
        for n in 0..70 {
            let mut raw = readers.iter_mut().map(|r| r.raw(&who(n), now)).collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(raw[0].friend_sessions, raw[1].friend_sessions, "{n}");
            assert_eq!(raw[0].friend_observed, raw[1].friend_observed, "{n}");
            assert_eq!(raw[0].owner_sessions, raw[1].owner_sessions);
            let saw: Vec<Interval> = merge_intervals([std::mem::take(&mut raw[2].friend_sessions), std::mem::take(&mut raw[3].friend_sessions)].concat(), 0);
            for (more, less) in [(&raw[0].friend_sessions, &saw), (&saw, &raw[0].friend_sessions)] {
                for part in subtract_intervals(more, less) {
                    assert!(part.end - part.start <= 60, "{n} (earlier {earlier}): {} seconds from {}", part.end - part.start, part.start - T);
                }
            }
        }
        for db in &met {
            assert_eq!(db.query_row("SELECT count(*) FROM device_changes WHERE kind LIKE '%open_now%'", [], |r| r.get::<_, i64>(0))?, 0);
            assert_eq!(db.query_row("SELECT count(*) FROM device_deferred", [], |r| r.get::<_, i64>(0))?, 0);
        }
        println!("earlier {earlier}: {} rows queued a save", queued as f64 / saves as f64);
        assert!(queued / saves < 20, "{queued} rows in {saves} saves");
        drop((readers, met, alone));
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// Between two whole writes of the social log only its journal changes: the watcher must see that, and read what is in it.
#[test]
fn a_line_in_the_social_journal_is_a_change_for_the_watcher() -> anyhow::Result<()> {
    use orbiters_core::social::{self, Entry, Kind, Log, Way};
    let dir = tmp("journal");
    let me = "usr_00000000-0000-0000-0000-000000000001";
    let friend = "usr_00000000-0000-0000-0000-000000000123";
    let path = social::file_in(&dir, me);
    let files = [dir.join("worlds.json"), dir.join("videos.json"), social::journal_file(&path), path.clone()];
    social::save(&path, &Log::new(me))?;
    let mut log = social::load(&path, me);
    for n in 0..3 {
        let before = crate::library::stamps(&files);
        assert!(before == crate::library::stamps(&files));
        log.add(friend, Entry { id: format!("not_{n}"), at: n, way: Way::In, kind: Kind::Boop { emoji: None } });
        let (result, written) = log.writing(&path).write(&path);
        result?;
        log.written(written);
        let after = crate::library::stamps(&files);
        assert!(before != after && before[3] == after[3], "only the journal changed");
        assert_eq!(social::load(&path, me).entries[friend].len() as i64, n + 1);
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// The look for old journal rows goes on from what the last one saw: rows that come later and are old (from another computer), and rows that
/// grow old here, go at the next set-up all the same.
#[test]
fn an_old_journal_row_that_comes_after_the_last_look_goes_too() -> anyhow::Result<()> {
    use orbiters_core::friend_journal::KEPT_MS;
    let dir = std::env::temp_dir().join(format!("device-records-journal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let mut db = history_store::open(&dir.join("a.sqlite3"))?;
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let put = |db: &Connection, person: i64, at: i64| db.execute("INSERT INTO friend_events(user_idx,at,kind) VALUES(?,?,1)", [person, at]);
    let left = |db: &Connection| db.query_row("SELECT coalesce(group_concat(user_idx),'') FROM (SELECT user_idx FROM friend_events ORDER BY seq)", [], |r| r.get::<_, String>(0));
    db.execute_batch("INSERT INTO users(vrc_id) VALUES('usr_1'),('usr_2'),('usr_3'),('usr_4'),('usr_5')")?;
    put(&db, 1, now())?;
    put(&db, 2, now() - KEPT_MS / 2)?;
    setup(&mut db)?;
    assert_eq!(left(&db)?, "1,2");
    // One already old comes in after a new one: with a higher number, not a later time.
    put(&db, 3, now())?;
    put(&db, 4, now() - KEPT_MS - 60_000)?;
    setup(&mut db)?;
    assert_eq!(left(&db)?, "1,2,3");
    // Nothing new since the last look, and the days go by: the oldest one is past them.
    let seen = trim_friend_events(&db, now() - KEPT_MS, None)?;
    let seen = trim_friend_events(&db, now() - KEPT_MS, Some(&seen))?;
    assert_eq!(left(&db)?, "1,2,3");
    trim_friend_events(&db, now() - KEPT_MS / 3, Some(&seen))?;
    assert_eq!(left(&db)?, "1,3");
    // A store emptied and filled again.
    db.execute("DELETE FROM friend_events", [])?;
    setup(&mut db)?;
    put(&db, 5, now() - KEPT_MS - 60_000)?;
    setup(&mut db)?;
    assert_eq!(left(&db)?, "");
    drop(db);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

/// 10WH: what a page of a first sync pays before it is read, on a store of made-up events (`EVENTS`, 240,000 if not said):
/// `cargo test -p orbiters-records --lib set_up_before_each_page -- --ignored --nocapture`
#[test]
#[ignore]
fn set_up_before_each_page() -> anyhow::Result<()> {
    let events: i64 = std::env::var("EVENTS").ok().and_then(|n| n.parse().ok()).unwrap_or(240_000);
    let dir = std::env::temp_dir().join(format!("device-records-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let mut db = history_store::open(&dir.join("a.sqlite3"))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
    // Over 29 days: none of them is old, as on every page but a few.
    db.execute_batch(&format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<1000) INSERT INTO users(id,vrc_id) SELECT i,'usr_'||i FROM n;
        WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i<{events}-1)
        INSERT INTO friend_events(user_idx,at,kind,name,a,b) SELECT 1+i%1000,{now}-29*86400000+i*(29*86400000/{events}),1+i%4,'Friend','wrld_made_up:1~region(eu)','World' FROM n;"
    ))?;
    setup(&mut db)?;
    let mut took: Vec<f64> = (0..101)
        .map(|_| {
            let t = std::time::Instant::now();
            setup(&mut db).map(|()| t.elapsed().as_secs_f64() * 1e3)
        })
        .collect::<anyhow::Result<_>>()?;
    took.sort_by(f64::total_cmp);
    println!("{events} events: set-up of a page, median {:.3} ms, worst {:.3} ms of {}", took[50], took[100], took.len());
    drop(db);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

/// What the watcher hands over since its last pass leaves the store as a whole pass does, whatever changed in between: here, in what the log
/// let go, on another computer (deletions too), or the store itself put back. And one friend who moves costs a few rows, also with two
/// computers that saw the same visits: each whole pass put the places let go for newer ones back, and let them go again.
#[test]
fn what_is_new_since_the_last_pass_ends_as_a_whole_pass() -> anyhow::Result<()> {
    use orbiters_core::{launcher_feed::place, social::*, video_history as video, visited};
    let person = |p: u64| format!("usr_{p:08x}-0000-4000-8000-000000000000");
    let world = |w: u64| format!("wrld_{w:08x}-0000-4000-8000-000000000000");
    let saw = |log: &mut Log, (p, n, late): (u64, u64, i64)| {
        log.saw(&person(p), Visit { at: 1_000_000 + n as i64 * 20_000 + late, together: false, seen: Seen::List, place: place(&format!("{}:{n}", world(n % 7)), "World").unwrap() })
    };
    let play = |n: u64, last: u64, plays: u64| -> video::Played {
        serde_json::from_value(serde_json::json!({"url": format!("https://example.test/{n}"), "first": 1, "last": last, "plays": plays})).unwrap()
    };
    let rows = |db: &Connection| -> anyhow::Result<Vec<String>> {
        let sql = "SELECT 'log '||json_array(kind,k,v,rev) FROM device_changes UNION ALL SELECT json_array(person,event,activity) FROM device_social \
            UNION ALL SELECT json_array(world,at,name,instance) FROM device_visits UNION ALL SELECT json_array(canonical,played) FROM device_plays ORDER BY 1";
        Ok(db.prepare(sql)?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
    };
    let mut seed = 7u64;
    let mut dice = move |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    let (mut whole, mut since, mut other) = (review_db()?, review_db()?, review_db()?);
    let (mut worlds, mut videos, mut given) = (visited::History::default(), video::History::default(), None);
    let (mut log, mut theirs) = (Log::new("usr_me"), Log::new("usr_me"));
    // Both computers saw the same visits, three seconds apart: more than a friend's places hold.
    for (p, n) in (0..3).flat_map(|p| (0..70).map(move |n| (p, n))) {
        saw(&mut log, (p, n, 0));
        saw(&mut theirs, (p, n, 3));
    }
    for step in 0..400u64 {
        for _ in 0..dice(4) {
            let (p, n) = (dice(4), dice(70 + step / 4));
            let of_theirs = dice(3) == 0;
            let to = if of_theirs { &mut theirs } else { &mut log };
            match dice(6) {
                0 => _ = saw(to, (p, 70 + step, dice(9) as i64)),
                1 => _ = saw(to, (p, n, dice(9) as i64)),
                2 => _ = to.name(&person(p), &format!("Name {n}")),
                3 => _ = to.watched(&person(p), SeenVideo { at: n as i64 * 20_000, url: format!("https://example.test/{n}"), world: "World".into(), exact: true }),
                4 => _ = to.add(&person(p), Entry { id: format!("not_{n}"), at: n as i64, way: Way::In, kind: Kind::Boop { emoji: None } }),
                _ => {
                    worlds.merge_visit(&world(n), n, if dice(2) == 0 { "" } else { "World" }, if dice(2) == 0 { "" } else { "1~region(eu)" });
                    videos.merge_plays(&[play(n % 9, step / 40, dice(9))]);
                }
            }
        }
        match dice(12) {
            // The log lets a friend go.
            0 => {
                let (gone, before) = (person(dice(4)), std::mem::replace(&mut log, Log::new("usr_me")));
                before.places.iter().filter(|(p, _)| **p != gone).for_each(|(p, v)| _ = log.merge_visits(p, v.clone()));
                before.names.iter().filter(|(p, _)| **p != gone).for_each(|(p, n)| _ = log.name(p, n));
            }
            1 => _ = other.execute("DELETE FROM device_social WHERE rowid%11=?", [dice(11) as i64])?,
            2 => _ = other.execute("DELETE FROM device_visits WHERE rowid%11=?", [dice(11) as i64])?,
            3..=5 => {
                let mut played = video::History::default();
                played.merge_plays(&[play(dice(9), step / 40, dice(9))]);
                crate::library::publish(&mut other, &Default::default(), &played, Some(&theirs), None)?;
            }
            // Put back from a backup of before: what was given is not there.
            6 => for db in [&whole, &since] {
                db.execute_batch("DELETE FROM device_social WHERE CAST(substr(event,3) AS INTEGER)/20000%5=0; UPDATE device_given SET mark='before'")?;
            },
            _ => {}
        }
        if dice(3) == 0 {
            pull_all(&other, &mut whole, "other")?;
            pull_all(&other, &mut since, "other")?;
        }
        crate::library::publish(&mut whole, &worlds, &videos, Some(&log), None)?;
        given = Some(crate::library::publish(&mut since, &worlds, &videos, Some(&log), given.take())?);
        let (a, b) = (rows(&whole)?, rows(&since)?);
        assert!(a == b, "step {step}, whole {:?}, since {:?}", a.iter().find(|r| !b.contains(r)), b.iter().find(|r| !a.contains(r)));
    }
    // Again a night both saw, and then one visit.
    for (p, n) in (0..3).flat_map(|p| (800..870).map(move |n| (p, n))) {
        saw(&mut log, (p, n, 0));
        saw(&mut theirs, (p, n, 3));
    }
    crate::library::publish(&mut other, &Default::default(), &Default::default(), Some(&theirs), None)?;
    for db in [&mut whole, &mut since] {
        pull_all(&other, db, "other")?;
    }
    crate::library::publish(&mut whole, &worlds, &videos, Some(&log), None)?;
    given = Some(crate::library::publish(&mut since, &worlds, &videos, Some(&log), given.take())?);
    let changed = |db: &Connection| db.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0));
    let (all, new) = (changed(&whole)?, changed(&since)?);
    assert!(saw(&mut log, (0, 900, 0)));
    crate::library::publish(&mut whole, &worlds, &videos, Some(&log), None)?;
    crate::library::publish(&mut since, &worlds, &videos, Some(&log), given)?;
    assert!(rows(&whole)? == rows(&since)?);
    let (all, new) = (changed(&whole)? - all, changed(&since)? - new);
    assert!(new <= 12 && all > 100, "{new} rows changed for one visit, {all} by a whole pass");
    Ok(())
}

/// A store put back to before the last pass gets again what that pass gave it, once another table has brought its numbers up to where they
/// were: put back before the watermark's next turn, after it, or with the watermark's file.
#[test]
fn a_store_put_back_to_before_the_last_pass_is_given_it_again() -> anyhow::Result<()> {
    use orbiters_core::social::Log;
    let friend = "usr_00000000-0000-0000-0000-000000000123";
    for (turn, watermark) in [(false, false), (true, false), (true, true)] {
        let dir = tmp(&format!("put-back-{turn}-{watermark}"));
        let (path, mark, saved) = (dir.join("history.sqlite3"), dir.join("history.device-watermark"), dir.join("saved.sqlite3"));
        let mut db = history_store::open(&path)?;
        setup(&mut db)?;
        let mut log = Log::new("usr_me");
        let given = crate::library::publish(&mut db, &Default::default(), &Default::default(), Some(&log), None)?;
        setup(&mut db)?;
        db.execute("VACUUM INTO ?", [saved.to_string_lossy()])?;
        let old = std::fs::read(&mark)?;
        log.name(friend, "Moon");
        let given = crate::library::publish(&mut db, &Default::default(), &Default::default(), Some(&log), Some(given))?;
        if turn {
            setup(&mut db)?;
        }
        drop(db);
        for x in ["sqlite3-wal", "sqlite3-shm"] {
            let _ = std::fs::remove_file(dir.join(format!("history.{x}")));
        }
        std::fs::copy(&saved, &path)?;
        if watermark {
            std::fs::write(&mark, old)?;
        }
        let mut db = history_store::open(&path)?;
        db.execute_batch("INSERT INTO stays VALUES(1,'w',0,1,'W','1'),(2,'w',0,1,'W','1')")?;
        setup(&mut db)?;
        crate::library::publish(&mut db, &Default::default(), &Default::default(), Some(&log), Some(given))?;
        let n: i64 = db.query_row("SELECT count(*) FROM device_social", [], |r| r.get(0))?;
        assert_eq!(n, 1, "the watermark had its turn {turn}, was put back {watermark}");
        drop(db);
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// The watcher's own beat: a row taken from the store unseen comes back with a whole pass alone. A longer file is none; the setting off and on,
/// another account and back, and a shorter file are.
#[test]
fn the_watcher_gives_everything_again_after_a_doubt_and_not_for_a_longer_file() -> anyhow::Result<()> {
    use orbiters_core::{paths, social, visited};
    let dir = tmp("watcher");
    // This crate's one test that asks for the app's own folders.
    paths::set_roots(paths::Roots { config: dir.join("config"), local_data: dir.join("local"), cache: dir.join("cache"), documents: dir.join("documents") })?;
    let [a, b] = [1, 2].map(|n| format!("usr_00000000-0000-0000-0000-00000000000{n}"));
    let mut log = social::Log::new(&a);
    log.name("usr_00000000-0000-0000-0000-000000000123", "Moon");
    social::save(&social::file(&a), &log)?;
    let worlds = |visits: u64| {
        let mut worlds = visited::History::default();
        (0..visits).for_each(|at| _ = worlds.merge_visit("wrld_00000000-0000-0000-0000-000000000001", at, "World", ""));
        worlds.save(&visited::history_file())
    };
    worlds(20)?;
    let mut watcher = crate::library::Watcher::default();
    // Two answers: the first may be of a pass that began before what the test changed.
    let mut beat = |account: &str, single: bool| {
        let mut answers = 0;
        for _ in 0..6000 {
            answers += watcher.poll(account, single).is_some() as u32;
            if answers == 2 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("no pass ended");
    };
    let there = || -> anyhow::Result<bool> { Ok(history_store::open_account(&a)?.query_row("SELECT EXISTS(SELECT 1 FROM device_social)", [], |r| r.get(0))?) };
    let take = || -> anyhow::Result<()> {
        history_store::open_account(&a)?.execute_batch("BEGIN IMMEDIATE; UPDATE device_stream SET applying=1; DELETE FROM device_social; UPDATE device_stream SET applying=0; COMMIT")?;
        Ok(())
    };
    beat(&a, true);
    assert!(there()?);
    take()?;
    worlds(30)?;
    beat(&a, true);
    assert!(!there()?, "a longer file gave everything again");
    beat(&a, false);
    assert!(there()?, "the setting off");
    take()?;
    beat(&a, true);
    assert!(there()?, "the setting on");
    take()?;
    beat(&b, true);
    beat(&a, true);
    assert!(there()?, "another account and back");
    take()?;
    worlds(10)?;
    beat(&a, true);
    assert!(there()?, "a shorter file");
    // (A pass may still run in its thread.)
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// 10WH: a pass of the watcher after one friend moved, on made-up logs in a folder of its own: its time by part, the rows it changed and what
/// it wrote to the disk. `both`: a second computer saw the same visits three seconds later, and the two have copied each other.
/// `cargo test --release -p orbiters-records --lib a_pass_after_one_friend_moved -- --ignored --nocapture`
#[test]
#[ignore]
fn a_pass_after_one_friend_moved() -> anyhow::Result<()> {
    use orbiters_core::{launcher_feed::place, social::{self, *}, video_history as video, visited};
    use std::time::Instant;
    let me = "usr_00000000-0000-0000-0000-000000000001";
    let person = |p: usize| format!("usr_{p:08x}-0000-4000-8000-000000000000");
    let at = |p: usize, v: usize| 1_790_000_000 + (p * 7 + v * 5400) as i64;
    let visit = |p: usize, v: usize, late: i64| {
        let loc = format!("wrld_{:08x}-0000-4000-8000-000000000000:{:05}~hidden({})~region(eu)", (p * 31 + v) % 5000, v, person(p));
        Visit { at: at(p, v) + late, together: false, seen: Seen::List, place: place(&loc, "A made-up world to meet in").unwrap() }
    };
    let changes = |db: &Connection| db.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0));
    for (people, both) in [(300, false), (300, true), (1000, false), (1000, true), (3000, false)] {
        let dir = tmp(&format!("pass-{people}-{both}"));
        let path = social::file_in(&dir, me);
        std::fs::create_dir_all(path.parent().unwrap())?;
        let files = [dir.join("worlds.json"), dir.join("videos.json"), social::journal_file(&path), path.clone()];
        // The person's own two libraries: 1,500 worlds of 4 visits and 1,000 videos.
        let (mut worlds, mut videos) = (visited::History::default(), video::History::default());
        for w in 0..6000u64 {
            worlds.merge_visit(&format!("wrld_{:08x}-0000-4000-8000-000000000000", w % 1500), 1_780_000_000 + w * 3000, "A made-up world", &format!("{w}~region(eu)"));
        }
        let plays: Vec<video::Played> = (0..1000u64)
            .map(|n| serde_json::from_value(serde_json::json!({"url": format!("https://example.test/watch/{n}"), "title": "A made-up video", "first": 1_780_000_000 + n, "last": 1_780_000_000 + n * 60, "world": "A made-up world"})))
            .collect::<Result<_, _>>()?;
        videos.merge_plays(&plays);
        worlds.save(&files[0])?;
        videos.save(&files[1])?;
        let fill = |late: i64| {
            let mut log = Log::new(me);
            for p in 0..people {
                log.name(&person(p), &format!("Made up {p}"));
                log.merge_visits(&person(p), (0..PLACES_KEPT).map(|v| visit(p, v, late)).collect());
                for n in 0..5 {
                    log.watched(&person(p), SeenVideo { at: at(p, n * 9), url: format!("https://example.test/watch/{}", p + n), world: "A made-up world".into(), exact: true });
                    log.add(&person(p), Entry { id: format!("not_{p}_{n}"), at: at(p, n), way: Way::In, kind: Kind::Boop { emoji: None } });
                }
            }
            log
        };
        let mut log = fill(0);
        let mut given = None;
        let mut db = history_store::open(&dir.join("a.sqlite3"))?;
        setup(&mut db)?;
        let mut after = 0;
        if both {
            let mut other = history_store::open(&dir.join("b.sqlite3"))?;
            setup(&mut other)?;
            crate::library::publish(&mut other, &Default::default(), &Default::default(), Some(&fill(3)), None)?;
            crate::library::publish(&mut db, &worlds, &videos, Some(&log), None)?;
            pull_all(&other, &mut db, "b")?;
        }
        // Until the log and the store have nothing new for each other, as the app's turns go.
        for _ in 0..5 {
            given = Some(crate::library::publish(&mut db, &worlds, &videos, Some(&log), given.take())?);
            let mut learnt = false;
            loop {
                let delta = crate::library::read(&db, after)?;
                if delta.next == after {
                    break;
                }
                after = delta.next;
                learnt |= delta.merge_activity(&mut log);
            }
            if !learnt {
                break;
            }
        }
        social::save(&path, &log)?;
        let mut log = social::load(&path, me);
        for moved in [true, false] {
            let mut parts: [Vec<f64>; 4] = Default::default();
            let (mut rows, mut bytes) = (Vec::new(), Vec::new());
            for n in 0..11 {
                if moved {
                    assert!(log.saw(&person(n), visit(n, PLACES_KEPT + n, 0)));
                    let (result, written) = log.writing(&path).write(&path);
                    result?;
                    log.written(written);
                }
                db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
                let had = changes(&db)?;
                let mut t = Instant::now();
                let mut lap = |i: usize| parts[i].push(std::mem::replace(&mut t, Instant::now()).elapsed().as_secs_f64() * 1e3);
                setup(&mut db)?;
                lap(0);
                let (w, v, friends) = (visited::History::load(&files[0]), video::History::load(&files[1]), social::load(&path, me));
                lap(1);
                given = Some(crate::library::publish(&mut db, &w, &v, Some(&friends), given.take())?);
                lap(2);
                after = crate::library::read(&db, after)?.next;
                lap(3);
                rows.push(changes(&db)? - had);
                bytes.push(std::fs::metadata(dir.join("a.sqlite3-wal")).map_or(0, |m| m.len()) / 1024);
            }
            let mid = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); (v[5], v[10]) };
            let mut whole: Vec<f64> = (0..11).map(|i| parts.iter().map(|p| p[i]).sum()).collect();
            let held = 6000 + 1000 + friends_rows(&log);
            let ((all, worst), [s, l, p, r]) = (mid(&mut whole), parts.each_mut().map(|v| mid(v).0));
            rows.sort();
            bytes.sort();
            println!("{people} friends, two computers {both}, one moved {moved}: {held} rows held, {} changed; pass median {all:.1} ms, worst {worst:.1} (set-up {s:.1}, files {l:.1}, store {p:.1}, read {r:.1}); written {} kB, worst {}", rows[5], bytes[5], bytes[10]);
        }
        drop(db);
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

fn friends_rows(log: &orbiters_core::social::Log) -> usize {
    log.names.len() + log.places.values().map(Vec::len).sum::<usize>() + log.videos.values().map(Vec::len).sum::<usize>() + log.entries.values().map(Vec::len).sum::<usize>()
}
