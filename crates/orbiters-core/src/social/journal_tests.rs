//! The journal against the log as it was kept before, the whole file each time ([`as_before`]): the same is kept, whatever
//! is cut, refused or changed in between.

use super::super::as_before::{self, Log as Before};
use super::super::{journal_file, load, save, Kind, Seen, Way, ENTRIES_KEPT, PEOPLE_KEPT, PLACES_KEPT};
use super::*;
use std::time::Instant;

const ME: &str = "usr_cccccccc-cccc-cccc-cccc-cccccccccccc";
const DAY: i64 = 86_400;

fn person(n: usize) -> String {
    format!("usr_{n:08x}-0000-4000-8000-{n:012x}")
}

fn visit(at: i64, world: usize, together: bool) -> Visit {
    let location = format!("wrld_{world:08x}-0000-4000-8000-{world:012x}:{}~region(eu)", 10_000 + world);
    let place = crate::launcher_feed::place(&location, if world % 7 == 3 { "" } else { "Made-up World" }).unwrap();
    Visit { at, place, together, seen: if together { Seen::Met } else { Seen::List } }
}

fn entry(id: String, at: i64, way: Way, kind: Kind) -> Entry {
    Entry { id, at, way, kind }
}

fn message(n: usize) -> Entry {
    entry(format!("orb-{n}"), n as i64, Way::In, Kind::Message { text: format!("Line {n}\nwith \"two\" of them, é") })
}

fn invite(n: usize, at: i64) -> Entry {
    let kind = Kind::Invite { world: "Made-up World".into(), location: visit(at, n % 900, false).place.instance_id, message: "Come over".into(), photo: None };
    entry(format!("not_{n:08x}-0000-4000-8000-{n:012x}"), at, Way::In, kind)
}

/// A folder of its own, taken away at the end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let dir = crate::paths::test_roots().config.join(format!("social-journal-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(format!("{name}.json"))
    }
    fn aside(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.0).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains("unreadable-")).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn length(path: &Path) -> u64 {
    path.metadata().map_or(0, |m| m.len())
}

/// What the app does for each change; the bytes written, and whether the whole log was.
fn keep(log: &mut Log, path: &Path) -> std::io::Result<(u64, bool)> {
    let before = length(&file_of(path));
    let writing = log.writing(path);
    let whole = writing.whole.is_some();
    let (result, written) = writing.write(path);
    log.written(written);
    result?;
    Ok((if whole { length(path) } else { length(&file_of(path)) - before }, whole))
}

fn assert_same(new: &Log, old: &Before, when: &str) {
    assert!(serde_json::to_vec(new).unwrap() == serde_json::to_vec(old).unwrap(), "not what was kept before, {when}");
}

/// The same numbers each run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % sides
    }
}

/// Fifty busy days with more people than are kept, every kind of change, late and repeated ones, restarts in between: what
/// is held and what is read back is what the old way holds and reads back, and the old build reads the file alone.
#[test]
fn long_days_are_kept_as_when_the_whole_file_was_written_each_time() {
    let dir = Folder::new();
    let (path, old_path, whole_path) = (dir.file("new"), dir.file("old"), dir.file("whole"));
    let (mut new, mut old) = (Log::new(ME), Before::new(ME));
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let start = 1_790_000_000i64;
    macro_rules! both {
        ($log:ident => $change:expr) => {{
            let a = { let $log = &mut new; $change };
            let b = { let $log = &mut old; $change };
            assert_eq!(a, b);
        }};
    }
    let first = PEOPLE_KEPT - 15;
    for n in 0..first {
        both!(log => log.saw(&person(1000 + n), visit(start - 90 * DAY + n as i64, n % 5, true)));
    }
    let (mut lines, mut wholes) = (0, 0);
    for step in 0..12_000usize {
        let now = start + step as i64 * 360;
        // Now and then something of before comes late, from another device.
        let at = if dice.roll(12) == 0 { now - dice.roll(5 * DAY as usize) as i64 } else { now };
        let who = if dice.roll(6) == 0 { person(1000 + dice.roll(PEOPLE_KEPT + 300)) } else { person(dice.roll(12)) };
        let some = dice.roll(4000);
        match dice.roll(14) {
            0 => both!(log => log.add(&who, entry(format!("not_{some}"), at, Way::In, Kind::Boop { emoji: None }))),
            1 | 2 => both!(log => log.add(&who, entry(format!("orb-{some}"), at, Way::In, Kind::Message { text: format!("\u{e9}t\u{e9} \"{some}\"\n") }))),
            3 => both!(log => log.add(&who, entry(format!("inv-{some}"), at, Way::In, Kind::Invite { world: String::new(), location: String::new(), message: "Come".into(), photo: None }))),
            4 => both!(log => log.add(&who, entry(format!("out-{step}"), at, Way::Out, Kind::Request { message: "Join?".into(), photo: Some("C:\\a picture.png".into()) }))),
            5 => both!(log => log.add(&who, entry(format!("alert-{step}"), at - (some % 400) as i64, Way::In, Kind::Alert { text: format!("Friend is {}", some % 3) }))),
            6 | 7 => both!(log => log.saw(&who, visit(at, some % 5, some % 2 == 0))),
            8 => {
                let batch: Vec<Visit> = (0..1 + dice.roll(6)).map(|_| visit(now - dice.roll(2 * DAY as usize) as i64, dice.roll(5), dice.roll(2) == 0)).collect();
                both!(log => log.merge_visits(&who, batch.clone()));
            }
            9 => both!(log => log.watched(&who, SeenVideo { at, url: format!("https://example.test/{}", some % 90), world: "Made-up World".into(), exact: true })),
            10 => {
                let name = format!("Invented Person {}", some % 3);
                assert_eq!(new.name(&who, &name), old.names.insert(who.clone(), name.clone()).as_ref() != Some(&name));
            }
            11 => {
                let before = old.requested.len();
                old.requested.retain(|p, sent| now - *sent < 3600 && *p != who);
                assert_eq!(new.settle_requests(|p, sent| now - sent < 3600 && p != who), before != old.requested.len());
            }
            12 => {
                let on = some % 2 == 0;
                assert_eq!(new.mute(&who, on), if on { old.muted.insert(who.clone()) } else { old.muted.remove(&who) });
            }
            _ => both!(log => log.mark_read(&who)),
        }
        both!(log => log.add("nobody", message(step)));
        if dice.roll(3) == 0 {
            if keep(&mut new, &path).unwrap().1 {
                wholes += 1;
                as_before::save(&whole_path, &old).unwrap();
            } else {
                lines += 1;
            }
        }
        if step % 401 == 400 {
            assert_same(&new, &old, "held");
            // Nightly.18 beside it: a log a little older, nothing set aside.
            let alone = dir.file("alone");
            std::fs::copy(&path, &alone).unwrap();
            assert!(as_before::load(&alone, ME) == as_before::load(&whole_path, ME), "what the older build reads at {step}");
            if keep(&mut new, &path).unwrap().1 {
                wholes += 1;
                as_before::save(&whole_path, &old).unwrap();
            }
            as_before::save(&old_path, &old).unwrap();
            (new, old) = (load(&path, ME), as_before::load(&old_path, ME));
            assert_same(&new, &old, "read back");
        }
    }
    assert!((0..first).any(|n| !old.places.contains_key(&person(1000 + n))), "people were dropped past the limit");
    assert!(old.entries.values().any(|l| l.len() == ENTRIES_KEPT) && old.places.values().any(|l| l.len() == PLACES_KEPT));
    assert!(lines > 20 * wholes && wholes > 2, "{lines} writes of lines, {wholes} whole ones");
    assert_eq!(dir.aside(), Vec::<PathBuf>::new());
}

/// A log with a line of each kind in its journal: what was held, and how long the journal was, after each.
fn a_few_lines(path: &Path) -> Vec<(u64, Log)> {
    let mut log = Log::new(ME);
    log.add(&person(1), entry("out-1".into(), 5, Way::Out, Kind::Request { message: String::new(), photo: None }));
    keep(&mut log, path).unwrap();
    let mut states = vec![(0, log.clone())];
    let changes: [&dyn Fn(&mut Log) -> bool; 8] = [
        &|l| l.add(&person(1), message(10)),
        &|l| l.saw(&person(2), visit(20, 1, true)),
        &|l| l.watched(&person(2), SeenVideo { at: 21, url: "https://example.test/1".into(), world: "W".into(), exact: true }),
        &|l| l.name(&person(2), "Pebble"),
        &|l| l.settle_requests(|_, _| false),
        &|l| l.mute(&person(3), true),
        &|l| l.mark_read(&person(1)),
        &|l| l.merge_visits(&person(2), vec![visit(90_000, 2, false), visit(200_000, 1, false)]),
    ];
    for change in changes {
        assert!(change(&mut log));
        assert!(!keep(&mut log, path).unwrap().1, "a line");
        states.push((length(&file_of(path)), log.clone()));
    }
    states
}

/// The power goes at any byte of the journal, the rest never written or left as zeros: every line before is there, the torn
/// one is dropped without a word, and what comes next is kept.
#[test]
fn a_cut_at_every_byte_loses_the_torn_line_only() {
    let dir = Folder::new();
    let path = dir.file("log");
    let states = a_few_lines(&path);
    let (main, journal) = (std::fs::read(&path).unwrap(), std::fs::read(file_of(&path)).unwrap());
    let cut_path = dir.file("cut");
    for cut in 0..=journal.len() {
        let whole = states.iter().rev().find(|(len, _)| *len <= cut as u64).unwrap();
        for zeros in [false, true] {
            let mut bytes = journal[..cut].to_vec();
            if zeros {
                bytes.resize(journal.len() + 512, 0);
            }
            std::fs::write(&cut_path, &main).unwrap();
            std::fs::write(file_of(&cut_path), &bytes).unwrap();
            let mut log = load(&cut_path, ME);
            assert_eq!(log, whole.1, "cut at {cut}, zeros after: {zeros}");
            if cut % 61 == 0 || whole.0 == cut as u64 {
                assert!(log.add(&person(4), message(99)));
                keep(&mut log, &cut_path).unwrap();
                assert!(log.name(&person(4), "Later"));
                keep(&mut log, &cut_path).unwrap();
                assert_eq!(load(&cut_path, ME), log, "after a cut at {cut}, zeros after: {zeros}");
            }
        }
    }
    assert_eq!(dir.aside(), Vec::<PathBuf>::new());
}

#[test]
fn a_damaged_line_costs_that_line_alone() {
    let dir = Folder::new();
    let path = dir.file("log");
    let states = a_few_lines(&path);
    let mut bytes = std::fs::read(file_of(&path)).unwrap();
    bytes[states[2].0 as usize + 30] ^= 1;
    std::fs::write(file_of(&path), &bytes).unwrap();
    let mut log = load(&path, ME);
    let all = &states[8].1;
    assert!(log.videos.is_empty() && log.entries == all.entries && log.places == all.places && log.names == all.names && log.muted == all.muted);
    assert!(log.mute(&person(5), true));
    assert!(keep(&mut log, &path).unwrap().1, "written whole, the damage with it gone");
    assert_eq!(load(&path, ME), log);
}

/// The journal is put into the file: a crash before, between and after its steps finds the whole log each time.
#[test]
fn a_crash_while_the_journal_is_put_into_the_file_loses_nothing() {
    let dir = Folder::new();
    let path = dir.file("log");
    let mut log = a_few_lines(&path).pop().unwrap().1;
    let journal = std::fs::read(file_of(&path)).unwrap();
    std::fs::write(path.with_extension("json.tmp"), b"{\"journal\":\"half a fi").unwrap();
    assert_eq!(load(&path, ME), log, "before the new file took the old one's place");
    save(&path, &log).unwrap();
    assert!(!journal_file(&path).exists());
    assert_eq!(load(&path, ME), log, "after");
    std::fs::write(file_of(&path), &journal).unwrap();
    let mut again = load(&path, ME);
    assert_eq!(again, log, "the old journal still there: not made a second time");
    for l in [&mut log, &mut again] {
        l.mute(&person(3), false);
    }
    assert!(!keep(&mut again, &path).unwrap().1, "it goes with the first line of the new one");
    assert_eq!(load(&path, ME), log);
}

#[test]
#[allow(clippy::permissions_set_readonly_false)]
fn what_the_disk_refuses_is_kept_with_the_next_write() {
    let dir = Folder::new();
    let path = dir.file("log");
    a_few_lines(&path);
    let mut log = load(&path, ME);
    let before = log.clone();
    let read_only = |on| {
        let mut p = file_of(&path).metadata().unwrap().permissions();
        p.set_readonly(on);
        std::fs::set_permissions(file_of(&path), p).unwrap();
    };
    read_only(true);
    for n in 30..33 {
        assert!(log.add(&person(1), message(n)));
        assert!(keep(&mut log, &path).is_err());
    }
    assert_eq!(load(&path, ME), before);
    read_only(false);
    assert!(log.add(&person(1), message(33)));
    assert!(!keep(&mut log, &path).unwrap().1);
    assert_eq!(load(&path, ME), log);

    // Room for lines, none for another whole file: the journal grows past its length until there is.
    let tmp = path.with_extension("json.tmp");
    std::fs::create_dir(&tmp).unwrap();
    for n in 0..400 {
        assert!(log.saw(&person(9), visit(n * DAY, n as usize, false)));
        keep(&mut log, &path).unwrap();
    }
    assert!(length(&file_of(&path)) > room(length(&path)));
    assert_eq!(load(&path, ME), log);
    std::fs::remove_dir(&tmp).unwrap();
    log.mute(&person(1), true);
    assert!(keep(&mut log, &path).unwrap().1 && !file_of(&path).exists(), "put into the file");
    assert_eq!(load(&path, ME), log);
}

/// Files taken away or written by another program while the log is held: what is held is written whole, as it always was.
#[test]
fn files_changed_behind_the_app_are_written_whole() {
    let dir = Folder::new();
    let path = dir.file("log");
    let mut log = a_few_lines(&path).pop().unwrap().1;
    log = { save(&path, &log).unwrap(); load(&path, ME) };
    let mut n = 40;
    let mut kept_whole = |log: &mut Log| {
        n += 1;
        assert!(log.add(&person(1), message(n)));
        let whole = keep(log, &path).unwrap().1;
        assert_eq!(load(&path, ME), *log);
        whole
    };
    assert!(!kept_whole(&mut log));
    std::fs::remove_file(file_of(&path)).unwrap();
    assert!(kept_whole(&mut log), "the journal gone");
    assert!(!kept_whole(&mut log));
    std::fs::remove_file(&path).unwrap();
    assert!(kept_whole(&mut log), "the file gone");
    assert!(!kept_whole(&mut log));
    // Nightly.18 ran in between and kept something of its own: its file counts, not the journal of the one before.
    let mut old = as_before::load(&path, ME);
    old.add(&person(7), message(1));
    as_before::save(&path, &old).unwrap();
    assert!(file_of(&path).exists());
    let mut after = load(&path, ME);
    assert_same(&after, &old, "written by the older build");
    assert!(kept_whole(&mut after), "the first write after an older build's");
    assert!(!kept_whole(&mut after));
}

#[test]
fn a_newer_build_s_line_is_set_aside_never_written_over() {
    let dir = Folder::new();
    let path = dir.file("log");
    let held = a_few_lines(&path).pop().unwrap().1;
    let json = br#"{"Postcard":["usr_x","hi"]}"#;
    let mut bytes = std::fs::read(file_of(&path)).unwrap();
    bytes.extend([sum(json).as_bytes(), b" ", json, b"\n"].concat());
    std::fs::write(file_of(&path), &bytes).unwrap();
    let mut log = load(&path, ME);
    assert_eq!(log, held, "the rest is read");
    log.mute(&person(8), true);
    assert!(keep(&mut log, &path).unwrap().1);
    assert_eq!(load(&path, ME), log);
    let aside = dir.aside();
    assert_eq!(aside.len(), 1);
    assert_eq!(std::fs::read(&aside[0]).unwrap(), bytes);

    // A file that cannot be read goes aside with its journal.
    log.mute(&person(8), false);
    keep(&mut log, &path).unwrap();
    std::fs::write(&path, b"{\"journal\":\"").unwrap();
    assert_eq!(load(&path, ME), Log::new(ME));
    assert!(!file_of(&path).exists() && !path.exists());
    assert_eq!(dir.aside().len(), 3);
}

/// What changes while a write is on its way is in the next one; a write that ends after the log was read again (another
/// account was held in between) says nothing about it.
#[test]
fn a_write_on_its_way_takes_nothing_from_what_comes_meanwhile() {
    let dir = Folder::new();
    let path = dir.file("log");
    a_few_lines(&path);
    let mut log = load(&path, ME);
    log.mute(&person(1), true);
    let writing = log.writing(&path);
    log.name(&person(1), "Meanwhile");
    let (result, written) = writing.write(&path);
    result.unwrap();
    log.written(written);
    assert!(!keep(&mut log, &path).unwrap().1);
    assert_eq!(load(&path, ME), log);

    log.mute(&person(2), true);
    let writing = log.writing(&path);
    let mut again = load(&path, ME);
    let (result, written) = writing.write(&path);
    result.unwrap();
    again.written(written);
    again.name(&person(2), "Again");
    assert!(keep(&mut again, &path).unwrap().1, "the files are not as it read them");
    assert_eq!(load(&path, ME), again);
    // Never told how a write went: whole.
    let _ = again.writing(&path);
    again.name(&person(2), "Once more");
    assert!(keep(&mut again, &path).unwrap().1);
    assert_eq!(load(&path, ME), again);
}

/// `friends` people with `places` places each, forty of them with sixty lines of conversation.
fn made_up(friends: usize, places: usize) -> Log {
    let now = 1_790_000_000;
    let mut log = Log::new(ME);
    for f in 0..friends {
        for n in 0..if f < 40 { 60 } else { 2 } {
            log.add(&person(f), invite(f * 100 + n, now - 30 * DAY + n as i64 * 40_000));
        }
        let visits = (0..places).map(|n| visit(now - (places - n) as i64 * 80_000 - f as i64, (n * 7 + f) % 900, false)).collect();
        log.merge_visits(&person(f), visits);
    }
    log
}

/// An hour of an invite every five seconds, the whole writes counted in.
#[test]
fn an_event_costs_about_its_own_size() {
    let dir = Folder::new();
    let path = dir.file("log");
    save(&path, &made_up(300, 20)).unwrap();
    let mut log = load(&path, ME);
    let (mut bytes, mut wholes) = (0, 0);
    const EVENTS: u64 = 720;
    for n in 0..EVENTS {
        assert!(log.add(&person(n as usize % 300), invite(1_000_000 + n as usize, 1_790_000_000 + n as i64 * 5)));
        let (b, whole) = keep(&mut log, &path).unwrap();
        bytes += b;
        wholes += whole as u64;
    }
    println!("{EVENTS} invites in a log of {} bytes: {bytes} bytes written, {} each, {wholes} whole writes", length(&path), bytes / EVENTS);
    assert!(wholes <= 1 && bytes / EVENTS < 4_000);
    assert_eq!(load(&path, ME), log);
}

/// What an invite costs before and after, in time and bytes. In a release build:
/// `cargo test --release -p orbiters-core --lib what_an_invite_costs -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn what_an_invite_costs() {
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        format!("{:.2} ms ({:.2}-{:.2})", v[v.len() / 2], v[0], v[v.len() - 1])
    };
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    for (what, friends, places) in [("300 friends", 300, 20), ("at the limits", PEOPLE_KEPT, PLACES_KEPT)] {
        let dir = Folder::new();
        let (path, old_path) = (dir.file("new"), dir.file("old"));
        save(&path, &made_up(friends, places)).unwrap();
        let mut log = load(&path, ME);
        let mut old: Before = serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap();
        let next = |n: usize| (person(n % 40), invite(2_000_000 + n, 1_790_000_000 + n as i64 * 5));
        let (mut held, mut wrote) = (Vec::new(), Vec::new());
        for n in 0..30 {
            let (who, e) = next(n);
            old.add(&who, e);
            // Copied twice with the lock held (what is written, what is shown), then written.
            let t = Instant::now();
            let (copy, _shown) = (old.clone(), old.clone());
            held.push(ms(t));
            let t = Instant::now();
            as_before::save(&old_path, &copy).unwrap();
            wrote.push(ms(t));
        }
        println!("{what}, before: lock held {}, write {}, {} bytes", median(held), median(wrote), length(&old_path));
        let (mut held, mut wrote, mut bytes) = (Vec::new(), Vec::new(), 0);
        for n in 0..300 {
            let (who, e) = next(n);
            log.add(&who, e);
            let from = length(&file_of(&path));
            let t = Instant::now();
            let writing = log.writing(&path);
            held.push(ms(t));
            assert!(writing.whole.is_none());
            let t = Instant::now();
            let (result, written) = writing.write(&path);
            wrote.push(ms(t));
            result.unwrap();
            log.written(written);
            bytes += length(&file_of(&path)) - from;
        }
        println!("{what}, after: lock held {}, write {}, {} bytes", median(held), median(wrote), bytes / 300);
        let (mut held, mut wrote) = (Vec::new(), Vec::new());
        for _ in 0..10 {
            log.unwritten = Default::default();
            let t = Instant::now();
            let writing = log.writing(&path);
            held.push(ms(t));
            let t = Instant::now();
            let (result, written) = writing.write(&path);
            wrote.push(ms(t));
            result.unwrap();
            log.written(written);
        }
        println!("{what}, after, a whole write: lock held {}, write {}", median(held), median(wrote));
        // As long a journal as it gets.
        for n in 1000.. {
            let (who, e) = next(n);
            log.add(&who, e);
            if length(&file_of(&path)) + 1000 > room(length(&path)) {
                break;
            }
            assert!(!keep(&mut log, &path).unwrap().1);
        }
        as_before::save(&old_path, &serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap()).unwrap();
        let read = |f: &dyn Fn()| median((0..10).map(|_| { let t = Instant::now(); f(); ms(t) }).collect());
        println!("{what}, read: before {}, after {} with a journal of {} bytes", read(&|| drop(as_before::load(&old_path, ME))), read(&|| drop(load(&path, ME))), length(&file_of(&path)));
    }
}
