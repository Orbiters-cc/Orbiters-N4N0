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
