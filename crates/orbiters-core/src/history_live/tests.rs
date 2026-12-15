//! N4N0's own recording, replayed from synthetic VRChat logs built here (never a real folder, account or network).

use super::*;
use crate::history_import::part;
use std::io::Write;

const ME: &str = "usr_00000000-1214-4b00-8000-00000000000f";
const ALT: &str = "usr_00000000-1214-4b00-8000-0000000000ee";
const KIRA: &str = "usr_00000000-1214-4b00-8000-00000000000a";
const MOTH: &str = "usr_00000000-1214-4b00-8000-00000000000b";
const W1: &str = "wrld_00000000-1214-4b00-8000-000000000001";
const W2: &str = "wrld_00000000-1214-4b00-8000-000000000002";
const AV1: &str = "avtr_00000000-1214-4b00-8000-000000000001";
const AV2: &str = "avtr_00000000-1214-4b00-8000-000000000002";

struct Fixture {
    dir: std::path::PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("orbiters-history-live-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        Self { dir }
    }
    fn logs(&self) -> std::path::PathBuf {
        self.dir.join("logs")
    }
    fn store(&self) -> Connection {
        hs::open(&self.dir.join("history.sqlite3")).unwrap()
    }
    fn append(&self, file: &str, text: &str) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.logs().join(file)).unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A line of VRChat's own shape at `hh:mm:ss` on 2026-12-10.
fn line(t: &str, message: &str) -> String {
    format!("2026.12.10 {t} Debug      -  {message}\r\n")
}

fn at(t: &str) -> i64 {
    crate::visited::log_time(&format!("2026.12.10 {t}")).unwrap() as i64
}

/// A world joined at `t` (hh:mm:ss) by `me` named `name`, as VRChat writes it: the local player's own `OnPlayerJoined`
/// comes before the line saying it is local (1 to 3 lines before in every log of the owner's looked at).
fn join(t: &str, world: &str, room: &str, instance: &str, me: &str, name: &str) -> String {
    [
        line(t, &format!("[Behaviour] Entering Room: {room}")),
        line(t, &format!("[Behaviour] Joining {world}:{instance}")),
        line(t, &format!("[Behaviour] Joining or Creating Room: {room}")),
        line(t, &format!("[Behaviour] OnPlayerJoined {name} ({me})")),
        line(t, &format!("[Behaviour] Initialized PlayerAPI \"{name}\" is local")),
    ]
    .concat()
}

/// A session of `me` (named `name`): a world with Kira and Moth and a video, then a second world it is still in; the
/// account is named only at the first world, after a long start.
fn session(me: &str, name: &str) -> String {
    [
        line("19:59:00", "[Behaviour] Starting"),
        line("19:59:10", "[Behaviour] Still starting"),
        line("19:59:20", "[Behaviour] Still starting"),
        line("19:59:30", "[Behaviour] Still starting"),
        line("19:59:40", "[Behaviour] Still starting"),
        join("20:00:02", W1, "Midnight Rooftop", "111~region(eu)", me, name),
        line("20:00:06", &format!("[Behaviour] OnPlayerJoined Kira ({KIRA})")),
        line("20:05:00", &format!("[Behaviour] OnPlayerJoined Moth ({MOTH})")),
        line("20:10:00", "[Video Playback] Attempting to resolve URL 'https://youtu.be/abc'"),
        line("20:20:06", &format!("[Behaviour] OnPlayerLeft Kira ({KIRA})")),
        line("20:30:02", "[Behaviour] OnLeftRoom"),
        join("20:30:12", W2, "Moon Garden", "222~region(eu)", me, name),
        line("20:31:00", &format!("[Behaviour] OnPlayerJoined Kira ({KIRA})")),
    ]
    .concat()
}

fn follow(fx: &Fixture, conn: &mut Connection, now: i64) -> Followed {
    follow_logs(conn, ME, &fx.logs(), now, &mut Vec::new(), &AtomicBool::new(false))
}

type Summary = (Vec<(String, String, String, i64, Option<i64>)>, Vec<(String, i64, i64)>, Vec<(String, i64, String)>, Vec<(String, i64, Option<i64>)>);

fn summary(conn: &Connection) -> Summary {
    let p = part(conn, Source::N4n0, 0);
    let mut stays: Vec<_> = p.stays.into_iter().map(|s| (s.world_id, s.world, s.instance, s.start, s.seconds)).collect();
    stays.sort_by_key(|s| s.3);
    let mut met: Vec<_> = p.met.into_iter().map(|m| (m.user_id, m.start, m.seconds)).collect();
    met.sort();
    let watched = p.watched.into_iter().map(|w| (w.url, w.at, w.world)).collect();
    let mut worn: Vec<_> = p.worn.into_iter().map(|w| (w.avatar_id, w.at, w.seconds)).collect();
    worn.sort_by_key(|w| w.1);
    (stays, met, watched, worn)
}

/// A live session is recorded with lengths as VRChat's log says them; what is still open is written with the length
/// known so far and corrected when it ends.
#[test]
fn a_replayed_session_is_recorded_with_its_stays_people_and_videos() {
    let fx = Fixture::new("session");
    let file = "output_log_2026-12-10_20-00-00.txt";
    fx.append(file, &session(ME, "Owner"));
    let mut conn = fx.store();
    let done = follow(&fx, &mut conn, at("20:32:00"));
    assert_eq!(done.logs, 1);
    let (stays, met, watched, _) = summary(&conn);
    assert_eq!(stays[0], (W1.to_string(), "Midnight Rooftop".to_string(), "111~region(eu)".to_string(), at("20:00:02"), Some(at("20:30:02") - at("20:00:02"))));
    assert_eq!(stays[1], (W2.to_string(), "Moon Garden".to_string(), "222~region(eu)".to_string(), at("20:30:12"), Some(at("20:31:00") - at("20:30:12"))), "open: as long as known");
    assert!(met.contains(&(KIRA.to_string(), at("20:00:06"), at("20:20:06") - at("20:00:06"))));
    assert!(met.contains(&(MOTH.to_string(), at("20:05:00"), at("20:30:02") - at("20:05:00"))));
    assert!(!met.iter().any(|m| m.0 == ME), "the own player is no one met");
    assert_eq!(watched, vec![("https://youtu.be/abc".to_string(), at("20:10:00"), "Midnight Rooftop".to_string())]);

    // The run goes on: the second world ends (its length corrected), and a line still being written waits for its end.
    fx.append(file, &[line("21:00:13", "[Behaviour] OnLeftRoom"), "2026.12.10 21:00:20 Debug      -  [Behaviour] Joi".to_string()].concat());
    follow(&fx, &mut conn, at("21:01:00"));
    let (stays, met, _, _) = summary(&conn);
    assert_eq!(stays.len(), 2);
    assert_eq!(stays[1].4, Some(at("21:00:13") - at("20:30:12")));
    assert!(met.contains(&(KIRA.to_string(), at("20:31:00"), at("21:00:13") - at("20:31:00"))));
    fx.append(file, &format!("ning {W1}:333~region(eu)\r\n"));
    follow(&fx, &mut conn, at("21:01:30"));
    let state: FileState = serde_json::from_str(&hs::meta(&conn, &state_key(file)).unwrap()).unwrap();
    assert_eq!(state.stay.map(|s| (s.world, s.start)), Some((W1.to_string(), at("21:00:20"))));

    // Read again from its start (as after a restart that lost nothing): each row is kept once.
    let before = summary(&conn);
    conn.execute("DELETE FROM meta WHERE key = ?1", [state_key(file)]).unwrap();
    follow(&fx, &mut conn, at("21:01:30"));
    assert_eq!(summary(&conn), before);
}

/// Astra W3: a log gone quiet, or followed by a newer one (another VRChat profile), is not closed for good: a leave
/// written later still gives the stay its real end.
#[test]
fn a_quiet_log_or_a_newer_one_never_cuts_a_stay_short() {
    let fx = Fixture::new("quiet");
    let file = "output_log_2026-12-10_20-00-00.txt";
    fx.append(file, &session(ME, "Owner"));
    let mut conn = fx.store();
    follow(&fx, &mut conn, at("20:32:00"));
    // Hours of quiet, and a second profile's newer log.
    fx.append("output_log_2026-12-10_21-00-00.txt", &[line("21:00:00", "[Behaviour] Starting"), join("21:00:05", W1, "Midnight Rooftop", "9~region(eu)", ALT, "Second")].concat());
    follow(&fx, &mut conn, at("23:40:00"));
    fx.append(file, &line("23:45:00", "[Behaviour] OnLeftRoom"));
    follow(&fx, &mut conn, at("23:46:00"));
    let (stays, met, _, _) = summary(&conn);
    assert_eq!(stays.iter().find(|s| s.0 == W2).map(|s| s.4), Some(Some(at("23:45:00") - at("20:30:12"))), "the late leave is the end");
    assert!(met.contains(&(KIRA.to_string(), at("20:31:00"), at("23:45:00") - at("20:31:00"))));
    assert_eq!(stays.len(), 2, "nothing of the second profile's log");
}

/// Only a log quiet for two days is finished: what was open ends at its last line, and it is not read again.
#[test]
fn a_log_quiet_for_two_days_is_finished_at_its_last_line() {
    let fx = Fixture::new("finished");
    fx.append("output_log_2026-12-10_20-00-00.txt", &session(ME, "Owner"));
    let mut conn = fx.store();
    let later = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + LONGEST + 60;
    let done = follow(&fx, &mut conn, later);
    assert_eq!(done.logs, 1);
    let (stays, _, _, _) = summary(&conn);
    assert_eq!(stays[1].4, Some(at("20:31:00") - at("20:30:12")), "closed at the log's last line");
    let state: FileState = serde_json::from_str(&hs::meta(&conn, &state_key("output_log_2026-12-10_20-00-00.txt")).unwrap()).unwrap();
    assert!(state.finished && state.stay.is_none() && state.present.is_empty());
    let again = follow(&fx, &mut conn, later + 60);
    assert_eq!((again.logs, again.rows), (0, 0));
}

/// Astra W3: another account's log (a second VRChat profile on this computer) writes nothing here, and of it this
/// history keeps only where it was read up to: no player, name or world of it.
#[test]
fn another_accounts_log_leaves_nothing_of_it_here() {
    let fx = Fixture::new("other");
    let file = "output_log_2026-12-10_20-00-00.txt";
    fx.append(file, &session(ALT, "Second"));
    let mut conn = fx.store();
    let done = follow(&fx, &mut conn, at("20:32:00"));
    assert_eq!(done.rows, 0);
    let (stays, met, watched, _) = summary(&conn);
    assert!(stays.is_empty() && met.is_empty() && watched.is_empty());
    let kept = hs::meta(&conn, &state_key(file)).unwrap();
    for word in [ALT, KIRA, W2, "Second", "Kira", "Moon Garden"] {
        assert!(!kept.contains(word), "{word} kept of another account's log: {kept}");
    }
    let state: FileState = serde_json::from_str(&kept).unwrap();
    assert!(state.theirs && state.offset > 0);
}

/// Astra W3: a sign-in to another account in the same run: the stays before are the first's, those after the second's,
/// and what came between the two before the log said whose it is goes to neither.
#[test]
fn a_sign_in_to_another_account_in_the_same_run_splits_the_log() {
    let fx = Fixture::new("switch");
    let file = "output_log_2026-12-10_20-00-00.txt";
    let text = [
        join("20:00:02", W1, "Midnight Rooftop", "111~region(eu)", ALT, "Second"),
        line("20:00:06", &format!("[Behaviour] OnPlayerJoined Kira ({KIRA})")),
        line("20:20:00", "[Behaviour] OnLeftRoom"),
        // Signed in as the owner: the next world names them.
        join("20:25:00", W2, "Moon Garden", "222~region(eu)", ME, "Owner"),
        line("20:26:00", &format!("[Behaviour] OnPlayerJoined Moth ({MOTH})")),
        line("20:40:00", &format!("[Behaviour] OnPlayerLeft Moth ({MOTH})")),
        line("20:50:00", "[Behaviour] OnLeftRoom"),
    ]
    .concat();
    fx.append(file, &text);
    let mut conn = fx.store();
    follow(&fx, &mut conn, at("20:51:00"));
    let (stays, met, _, _) = summary(&conn);
    assert_eq!(stays.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), vec![W2]);
    assert_eq!(met.iter().map(|m| m.0.as_str()).collect::<Vec<_>>(), vec![MOTH]);
    // The other account's own history gets the first world only.
    let mut alt = hs::open(&fx.dir.join("alt.sqlite3")).unwrap();
    follow_logs(&mut alt, ALT, &fx.logs(), at("20:51:00"), &mut Vec::new(), &AtomicBool::new(false));
    let p = part(&alt, Source::N4n0, 0);
    assert_eq!(p.stays.iter().map(|s| s.world_id.as_str()).collect::<Vec<_>>(), vec![W1]);
    assert_eq!(p.met.iter().map(|m| m.user_id.as_str()).collect::<Vec<_>>(), vec![KIRA]);
}

/// Astra W3: a log replaced under the same name (shorter) is read from its start, even once it was finished.
#[test]
fn a_shorter_file_under_a_finished_logs_name_is_read_from_its_start() {
    let fx = Fixture::new("replaced");
    let file = "output_log_2026-12-10_20-00-00.txt";
    fx.append(file, &session(ME, "Owner"));
    let mut conn = fx.store();
    let later = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + LONGEST + 60;
    follow(&fx, &mut conn, later);
    std::fs::write(fx.logs().join(file), [join("22:00:00", W2, "Moon Garden", "5~region(eu)", ME, "Owner"), line("22:10:00", "[Behaviour] OnLeftRoom")].concat()).unwrap();
    follow(&fx, &mut conn, at("22:11:00"));
    let (stays, _, _, _) = summary(&conn);
    assert!(stays.iter().any(|s| s.3 == at("22:00:00") && s.4 == Some(600)), "{stays:?}");
}

/// A log whose account is not named yet keeps its rows until it is: nothing is lost, nothing is given to the wrong account.
#[test]
fn rows_before_the_account_is_known_wait_for_it() {
    let fx = Fixture::new("waits");
    let file = "output_log_2026-12-10_20-00-00.txt";
    let all = session(ME, "Owner");
    let cut = all.find("[Behaviour] OnPlayerJoined Owner").unwrap();
    let cut = all[..cut].rfind("\r\n").unwrap() + 2;
    fx.append(file, &all[..cut]);
    let mut conn = fx.store();
    follow(&fx, &mut conn, at("20:00:04"));
    assert!(hs::meta(&conn, &state_key(file)).is_none(), "nothing written while the account is unknown");
    fx.append(file, &all[cut..]);
    follow(&fx, &mut conn, at("20:32:00"));
    let (stays, _, _, _) = summary(&conn);
    assert_eq!(stays.len(), 2);
}

/// Astra W2: an avatar worn goes to the account of the log it was worn in (never to the account on show when it is
/// kept), and is worn until the next one or the log's last line, never through the hours VRChat was closed.
#[test]
fn an_avatar_worn_is_the_logs_account_and_ends_when_the_game_does() {
    let fx = Fixture::new("worn");
    let first = "output_log_2026-12-10_20-00-00.txt";
    let second = "output_log_2026-12-10_23-00-00.txt";
    fx.append(first, &session(ME, "Owner"));
    let mut conn = fx.store();
    let mut worn = vec![
        Worn { log: first.into(), avatar: AV1.into(), at: at("20:00:30") },
        Worn { log: first.into(), avatar: AV1.into(), at: at("20:00:40") },
        Worn { log: first.into(), avatar: AV2.into(), at: at("20:15:00") },
        // The second profile's run: its avatar is not this account's.
        Worn { log: second.into(), avatar: AV1.into(), at: at("23:00:30") },
    ];
    fx.append(second, &join("23:00:05", W1, "Midnight Rooftop", "9~region(eu)", ALT, "Second"));
    follow_logs(&mut conn, ME, &fx.logs(), at("23:01:00"), &mut worn, &AtomicBool::new(false));
    assert!(worn.is_empty(), "every change given to its log's account: {worn:?}");
    let (_, _, _, kept) = summary(&conn);
    assert_eq!(
        kept,
        vec![(AV1.to_string(), at("20:00:30"), Some(at("20:15:00") - at("20:00:30"))), (AV2.to_string(), at("20:15:00"), Some(at("20:31:00") - at("20:15:00")))],
        "the last one worn to the log's last line"
    );
    // A change in a log that has named no one yet waits for it.
    let third = "output_log_2026-12-11_08-00-00.txt";
    fx.append(third, &line("08:00:00", "[Behaviour] Starting"));
    let mut worn = vec![Worn { log: third.into(), avatar: AV2.into(), at: at("08:00:10") }];
    follow_logs(&mut conn, ME, &fx.logs(), at("08:01:00"), &mut worn, &AtomicBool::new(false));
    assert_eq!(worn.len(), 1);
}

/// What VRChat's pipeline said of friends' places is kept beside the imports'.
#[test]
fn places_are_kept_as_n4n0s_rows() {
    let fx = Fixture::new("places");
    let mut conn = fx.store();
    let place = crate::launcher_feed::place(&format!("{W1}:111~region(eu)"), "Midnight Rooftop").unwrap();
    let visit = crate::social::Visit { at: 1_790_000_000, place, together: false, seen: crate::social::Seen::List };
    put_places(&mut conn, &[(KIRA.to_string(), visit.clone())]).unwrap();
    put_places(&mut conn, &[(KIRA.to_string(), visit.clone())]).unwrap();
    let kept = crate::history_import::places(&conn, Source::N4n0, KIRA, 10);
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].at, kept[0].place.world_id.as_str()), (visit.at, W1));
}

/// A stop between two logs leaves what was written, and the next pass goes on from there.
#[test]
fn a_stopped_pass_goes_on_where_it_was() {
    let fx = Fixture::new("stop");
    fx.append("output_log_2026-12-10_20-00-00.txt", &session(ME, "Owner"));
    let mut conn = fx.store();
    let stopped = follow_logs(&mut conn, ME, &fx.logs(), at("20:32:00"), &mut Vec::new(), &AtomicBool::new(true));
    assert_eq!((stopped.logs, stopped.rows), (0, 0));
    let done = follow(&fx, &mut conn, at("20:32:00"));
    assert!(done.rows > 0);
}

/// Astra W1: an account with no import at all reads what N4N0 recorded by itself.
#[test]
fn a_history_without_any_import_is_read() {
    let fx = Fixture::new("native");
    fx.append("output_log_2026-12-10_20-00-00.txt", &session(ME, "Owner"));
    let path = fx.dir.join("history.sqlite3");
    let mut conn = hs::open(&path).unwrap();
    follow(&fx, &mut conn, at("20:32:00"));
    drop(conn);
    let reader = crate::history_import::reader_at(&path).expect("a history with N4N0's own rows is read");
    assert_eq!(part(&reader, Source::N4n0, 0).stays.len(), 2);
}

#[test]
fn shared_profile_reads_backfilled_stays_after_a_restart() {
    let fx = Fixture::new("shared-modal");
    let file = "output_log_2026-12-10_20-00-00.txt";
    fx.append(file, &session(ME, "Owner"));
    fx.append(file, &line("21:00:13", "[Behaviour] OnLeftRoom"));
    fx.append("output_log_2026-12-10_19-00-00.txt", &session(ALT, "Other"));
    follow(&fx, &mut fx.store(), at("21:10:00"));
    let mut db = fx.store();
    follow(&fx, &mut db, at("21:11:00"));
    let rows = crate::social::shared::shared(&db, KIRA).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].place.world_name, "Moon Garden");
    assert_eq!(rows[0].start, at("20:30:12"));
    assert_eq!(rows[0].seconds, Some(29 * 60 + 13));
    assert_eq!(rows[1].place.instance_id, "111~region(eu)");
    assert_eq!(rows[1].seconds, Some(20 * 60));
    assert!(crate::social::shared::shared(&db, ME).unwrap().is_empty());
}
