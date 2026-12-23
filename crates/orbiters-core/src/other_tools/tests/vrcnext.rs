use super::*;

fn events(b: &Bench) -> Vec<String> {
    b.rows("SELECT type, timestamp, friend_id, world_id, location, old_value, new_value, left_at, tracked FROM friend_events ORDER BY timestamp, type")
}

#[test]
fn a_friends_day_is_written_as_vrcnext_writes_it() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.db().execute("INSERT INTO user_tracking (user_id, image) VALUES (?1, 'https://example.com/i')", [who(1)]).unwrap();
    b.journal(&[
        online(1, T + MIN, A),
        moved(1, T + 10 * MIN, A, B, 540),
        status(1, T + 11 * MIN, ("active", "hi"), ("busy", "no")),
        Event::new(&who(2), "Friend 2", T + 12 * MIN, Kind::Added),
        Event::new(&who(3), "Friend 3", T + 13 * MIN, Kind::Removed),
        offline(1, T + 20 * MIN, B, 600),
    ]);
    b.now = T + 30 * MIN;
    assert_eq!(b.wrote(), 7);
    let w = |n| format!("'{}'", who(n));
    assert_eq!(events(&b), [
        // Coming online in a world is one row, as VRCNext writes it: where they are begins with the next world.
        format!("'friend_online', '2026-12-23T12:01:00.0000000Z', {}, '', '', '', '', NULL, 0", w(1)),
        // "Busy" hides where they are.
        format!("'friend_gps', '2026-12-23T12:10:00.0000000Z', {}, 'wrld_b', '{B}', '', '', '2026-12-23T12:11:00.0000000Z', 1", w(1)),
        format!("'friend_status', '2026-12-23T12:11:00.0000000Z', {}, '', '', 'active', 'busy', NULL, 0", w(1)),
        format!("'friend_statusdesc', '2026-12-23T12:11:00.0000000Z', {}, '', '', 'hi', 'no', NULL, 0", w(1)),
        format!("'friend_added', '2026-12-23T12:12:00.0000000Z', {}, '', '', '', '', NULL, 0", w(2)),
        format!("'friend_removed', '2026-12-23T12:13:00.0000000Z', {}, '', '', '', '', NULL, 0", w(3)),
        format!("'friend_offline', '2026-12-23T12:20:00.0000000Z', {}, '', '', '', '', NULL, 0", w(1)),
    ]);
    assert_eq!(b.rows("SELECT DISTINCT friend_image FROM friend_events WHERE friend_name = 'Friend 1'"), ["'https://example.com/i'"]);
    // VRCNext compares this at its start and writes a change of status itself: it finds none.
    assert_eq!(b.rows(&format!("SELECT last_status, last_status_at FROM user_tracking WHERE user_id = '{}'", who(1))), ["'busy', '2026-12-23T12:11:00.0000000Z'"]);
    b.keeper = Keeper::default();
    assert_eq!(b.wrote(), 0);
}

#[test]
fn a_status_older_than_vrcnexts_own_does_not_replace_it() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.db().execute("INSERT INTO user_tracking (user_id, last_status, last_status_at) VALUES (?1, 'join me', '2026-12-23T13:00:00.0000000Z')", [who(1)]).unwrap();
    b.journal(&[status(1, T + MIN, ("active", ""), ("busy", ""))]);
    b.now = T + 30 * MIN;
    b.wrote();
    assert_eq!(b.rows("SELECT last_status FROM user_tracking"), ["'join me'"]);
}

#[test]
fn a_place_still_open_is_closed_by_a_later_pass_and_only_ours() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.db().execute("INSERT INTO friend_events (id, type, timestamp, friend_id, location, tracked) VALUES ('theirs', 'friend_gps', '2026-12-20T12:00:00.0000000Z', ?1, 'wrld_z:1', 1)", [who(1)]).unwrap();
    b.journal(&[online(1, T, B), moved(1, T + MIN, B, A, 60)]);
    b.now = T + 10 * MIN;
    assert_eq!(b.wrote(), 2);
    b.journal(&[offline(1, T + 20 * MIN, A, 1140)]);
    b.now = T + 30 * MIN;
    assert_eq!(b.wrote(), 1);
    assert_eq!(b.rows("SELECT location, left_at FROM friend_events WHERE type = 'friend_gps' ORDER BY timestamp"), ["'wrld_z:1', NULL".to_string(), format!("'{A}', '2026-12-23T12:20:00.0000000Z'")]);
}

#[test]
fn a_visit_adds_to_the_totals_once() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.db().execute_batch(&format!("INSERT INTO known_users VALUES ('{}'); INSERT INTO world_tracking (world_id, total_seconds, visit_count, world_name) VALUES ('wrld_a', 100, 3, 'Kept'); INSERT INTO user_tracking (user_id, total_seconds, meet_again_count) VALUES ('{}', 50, 2)", who(1), who(1))).unwrap();
    // Friend 1 came twice.
    b.stay(Tool::N4n0, T + 10 * MIN, 1200, "a", &[(1, 60, 100), (1, 300, 200), (2, 60, 600)]);
    b.video(Tool::N4n0, T + 15 * MIN, "https://example.com/v");
    b.video(Tool::N4n0, T + 15 * MIN + 10_000, "https://example.com/v");
    b.read_log(T, T + 45 * MIN, None);
    b.now = T + 2 * HOUR;
    assert_eq!(b.wrote(), 4, "the visit, two people, one video");
    let check = |b: &Bench| {
        assert_eq!(b.rows("SELECT total_seconds, visit_count, last_visited, world_name FROM world_tracking"), ["1300, 4, '2026-12-23T12:30:00.0000000Z', 'Kept'"]);
        assert_eq!(b.rows("SELECT total_seconds, meet_again_count, first_meet_date, last_seen_location FROM user_tracking ORDER BY user_id"), [format!("350, 3, '', '{A}'"), format!("600, 0, '2026-12-23T12:11:00.0000000Z', '{A}'")]);
        assert_eq!(b.rows("SELECT year, total_seconds, meets FROM user_year_tracking ORDER BY user_id"), ["2026, 300, 1", "2026, 600, 1"]);
        assert_eq!(b.count("events"), 4);
    };
    check(&b);
    assert_eq!(b.rows("SELECT type, left_at, tracked, location FROM events WHERE type = 'instance_join'"), [format!("'instance_join', '2026-12-23T12:30:00.0000000Z', 1, '{A}'")]);
    assert_eq!(b.rows("SELECT type FROM events WHERE type <> 'instance_join' ORDER BY type"), ["'first_meet'", "'meet_again'", "'video_url'"]);
    assert_eq!(b.rows(&format!("SELECT joined_at, left_at FROM event_players WHERE user_id = '{}'", who(1))), [r#"'["2026-12-23T12:11:00.0000000Z","2026-12-23T12:15:00.0000000Z"]', '["2026-12-23T12:12:40.0000000Z","2026-12-23T12:18:20.0000000Z"]'"#]);
    assert_eq!(b.count("event_players"), 3, "with the account itself");
    assert_eq!(b.count("known_users"), 2);
    // N4N0 forgot that it was dealt with (an older copy of its own store): the visit is there, its totals stay.
    b.store.execute_batch("DELETE FROM other_tools_done").unwrap();
    b.keeper = Keeper::default();
    assert_eq!(b.wrote(), 0);
    check(&b);
}

#[test]
fn a_visit_vrcnext_has_is_left_with_its_totals() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.db().execute("INSERT INTO events (id, type, timestamp, world_id, location, left_at, tracked) VALUES ('x', 'instance_join', '2026-12-23T12:10:40.0000000Z', 'wrld_a', ?1, '2026-12-23T12:20:00.0000000Z', 1)", [A]).unwrap();
    b.stay(Tool::N4n0, T + 10 * MIN, 1200, "a", &[(1, 60, 100)]);
    b.now = T + 2 * HOUR;
    assert_eq!(b.wrote(), 0);
    assert_eq!((b.count("world_tracking"), b.count("user_tracking")), (0, 0));
}

#[test]
fn a_visit_to_the_instance_one_is_in_waits() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.stay(Tool::N4n0, T + 10 * MIN, 600, "a", &[]);
    b.read_log(T, T + 60 * MIN, Some((T + 25 * MIN, "a")));
    b.vrchat.set(true);
    b.now = T + 61 * MIN;
    assert_eq!(b.wrote(), 0);
    b.read_log(T, T + 70 * MIN, None);
    b.vrchat.set(false);
    b.now = T + 75 * MIN;
    assert_eq!(b.wrote(), 1);
}

#[test]
fn people_are_only_listed_until_vrcnext_knows_whom_one_has_met() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.stay(Tool::N4n0, T + 10 * MIN, 600, "a", &[(1, 0, 60)]);
    b.read_log(T, T + 45 * MIN, None);
    b.now = T + 2 * HOUR;
    assert_eq!(b.wrote(), 1);
    assert_eq!(b.rows("SELECT meet_again_count, first_meet_date FROM user_tracking"), ["0, ''"]);
}

#[test]
fn an_invite_is_written_once_it_is_over() {
    let mut b = Bench::new(Tool::Vrcnext);
    b.journal(&[invite(1, T + MIN, "not_1"), invite(2, T + MIN, "not_2")]);
    b.now = T + 3 * HOUR;
    assert_eq!(b.wrote(), 0);
    // VRCNext, opened while VRChat still had it, wrote the second itself.
    b.db().execute_batch("INSERT INTO logged_notifs VALUES ('not_2')").unwrap();
    b.now = T + 25 * HOUR;
    assert_eq!(b.wrote(), 1);
    assert_eq!(b.rows("SELECT type, notif_id, notif_type, sender_id, message, location FROM events"), [format!("'notification', 'not_1', 'invite', '{}', 'come', '{A}'", who(1))]);
    // VRCNext's own check before it writes one.
    assert_eq!(b.count("logged_notifs"), 2);
}

#[test]
fn seconds_go_to_the_year_they_were_spent_in() {
    // Around the new year of this computer's own time, whatever that is.
    let offset = i64::from(crate::presence_history::local_utc_offset_secs(1_798_761_600));
    let new_year = 1_798_761_600 - offset;
    assert_eq!(super::super::vrcnext::years(new_year + 100, 400), [(2026, 300), (2027, 100)]);
    assert_eq!(super::super::vrcnext::years(new_year - 100, 400), [(2026, 400)]);
}
