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
    crate::library::publish(&mut db, &visits, &videos, None)?;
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
    input.names.insert(id.to_string(), "Player".into());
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
    crate::library::publish(&mut db, &Default::default(), &Default::default(), Some(&input))?;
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
        assert!(!cause(&e).contains("private details"));
    }
    let service = Exchange::default();
    *service.scope.lock().unwrap() = Some(Scope {
        path: Default::default(),
        account: "me".into(),
        until: std::time::Instant::now() + std::time::Duration::from_secs(30),
        current: std::sync::Arc::new(|| true),
    });
    service.report("me", "peer".into(), HistoryState::Synced(10));
    assert_eq!(service.state("peer"), HistoryState::Synced(10));
    assert_eq!(service.state("other"), HistoryState::Connecting);
    service.stop();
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
    crate::library::publish(&mut db, &Default::default(), &Default::default(), Some(&remote))?;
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
