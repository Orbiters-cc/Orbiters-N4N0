//! The journal against the log as it was kept before, the whole file each time ([`as_before`]): the same is kept, whatever
//! is cut, refused or changed in between.

use super::super::as_before::{self, Log as Before};
use super::super::{journal_file, load, save, Kind, Seen, Way, ENTRIES_KEPT, PEOPLE_KEPT, PLACES_KEPT};
use super::*;
use std::time::{Duration, Instant};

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
    fn with(&self, what: &str) -> Vec<PathBuf> {
        std::fs::read_dir(&self.0).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().contains(what)).collect()
    }
    fn aside(&self) -> Vec<PathBuf> {
        self.with("unreadable-")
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

/// A write as the app does it, its fold left to the caller: the bytes written, and how.
fn keep_only(log: &mut Log, path: &Path) -> std::io::Result<(u64, How)> {
    let (journal, main) = (length(&file_of(path)), stamp(path));
    let writing = log.writing(path);
    let whole = writing.to.is_err();
    let (result, written) = writing.write(path);
    log.written(written);
    result?;
    let after = length(&file_of(path));
    let lines = if after < journal { after } else { after - journal };
    Ok(match (whole, main != stamp(path)) {
        (true, _) => (length(path), How::Whole),
        (_, true) => (length(path) + lines, How::Folded),
        _ => (lines, How::Lines),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    Lines,
    /// The new file made of the two took its place, then lines.
    Folded,
    /// From memory, at once.
    Whole,
}

/// [`keep_only`], the fold that is due made before the next.
fn keep(log: &mut Log, path: &Path) -> std::io::Result<(u64, How)> {
    let kept = keep_only(log, path)?;
    if let Some(fold) = log.fold_due(path) {
        fold.run();
    }
    Ok(kept)
}

/// A fold now, however short the journal.
fn fold_now(log: &mut Log, path: &Path) -> Fold {
    let Files::Known(base) = &mut log.unwritten.files else { panic!("the files are not known") };
    base.fold_at = 0;
    log.fold_due(path).unwrap()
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
    // It begins with the older build's own file.
    as_before::save(&path, &old).unwrap();
    as_before::save(&whole_path, &old).unwrap();
    new = load(&path, ME);
    let (mut lines, mut folds) = (0, 0);
    // A fold on its thread, for as long as the dice say, and what the file it makes will hold.
    let (mut folding, mut at_fold) = (None::<Fold>, old.clone());
    macro_rules! write_new {
        () => {
            match keep_only(&mut new, &path).unwrap().1 {
                How::Lines => lines += 1,
                How::Folded => {
                    folds += 1;
                    as_before::save(&whole_path, &at_fold).unwrap();
                }
                How::Whole => panic!("written whole while somebody waits"),
            }
            if let Some(fold) = new.fold_due(&path) {
                (folding, at_fold) = (Some(fold), old.clone());
            }
        };
    }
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
            write_new!();
        }
        if dice.roll(9) == 0 {
            if let Some(fold) = folding.take() {
                fold.run();
            }
        }
        if step % 401 == 400 {
            assert_same(&new, &old, "held");
            // Nightly.18 beside it: a log a little older, nothing set aside.
            let alone = dir.file("alone");
            std::fs::copy(&path, &alone).unwrap();
            assert!(as_before::load(&alone, ME) == as_before::load(&whole_path, ME), "what the older build reads at {step}");
            write_new!();
            as_before::save(&old_path, &old).unwrap();
            (new, old) = (load(&path, ME), as_before::load(&old_path, ME));
            assert_same(&new, &old, "read back");
            // One still on its way ends for nobody: its file goes with it.
            if let Some(fold) = folding.take() {
                fold.run();
            }
        }
    }
    assert!((0..first).any(|n| !old.places.contains_key(&person(1000 + n))), "people were dropped past the limit");
    assert!(old.entries.values().any(|l| l.len() == ENTRIES_KEPT) && old.places.values().any(|l| l.len() == PLACES_KEPT));
    assert!(lines > 20 * folds && folds > 4, "{lines} writes of lines, {folds} folds");
    drop(new);
    assert_eq!((dir.aside(), dir.with(".tmp")), (Vec::new(), Vec::new()));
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
        assert_eq!(keep(&mut log, path).unwrap().1, How::Lines);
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
    let cuts = |from: usize| {
        let cut_path = dir.file(&format!("cut-{from}"));
        std::fs::write(&cut_path, &main).unwrap();
        for cut in (from..=journal.len()).step_by(4) {
            let whole = states.iter().rev().find(|(len, _)| *len <= cut as u64).unwrap();
            for zeros in [false, true] {
                let mut bytes = journal[..cut].to_vec();
                if zeros {
                    bytes.resize(journal.len() + 512, 0);
                }
                std::fs::write(file_of(&cut_path), &bytes).unwrap();
                let mut log = load(&cut_path, ME);
                assert_eq!(log, whole.1, "cut at {cut}, zeros after: {zeros}");
                if cut % 61 == 0 || whole.0 == cut as u64 {
                    assert!(log.add(&person(4), message(99)));
                    keep(&mut log, &cut_path).unwrap();
                    assert!(log.name(&person(4), "Later"));
                    keep(&mut log, &cut_path).unwrap();
                    assert_eq!(load(&cut_path, ME), log, "after a cut at {cut}, zeros after: {zeros}");
                    std::fs::write(&cut_path, &main).unwrap();
                }
            }
        }
    };
    std::thread::scope(|s| (0..4).for_each(|from| drop(s.spawn({ let cuts = &cuts; move || cuts(from) }))));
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
    // The next lines come after it, and it goes when the journal is put into the file, at once.
    for (n, how) in [How::Lines, How::Folded].into_iter().enumerate() {
        assert!(log.mute(&person(5 + n), true));
        assert_eq!(keep(&mut log, &path).unwrap().1, how);
        assert_eq!(load(&path, ME), log);
    }
}

/// The journal is put into the file: a crash before, between and after its steps finds the whole log each time.
#[test]
fn a_crash_while_the_journal_is_put_into_the_file_loses_nothing() {
    let dir = Folder::new();
    let path = dir.file("log");
    a_few_lines(&path);
    let mut log = load(&path, ME);
    // Lines keep coming while the new file is made (or the thread is slow): with none, and with two.
    for (n, more) in [0, 2].into_iter().enumerate() {
        log.name(&person(20 + n), "Before");
        assert_eq!(keep_only(&mut log, &path).unwrap().1, How::Lines);
        let fold = fold_now(&mut log, &path);
        assert!(log.fold_due(&path).is_none(), "one at a time");
        let mut states = vec![(length(&file_of(&path)), log.clone())];
        for m in 0..more {
            log.add(&person(30), message(100 * n + m));
            assert_eq!(keep_only(&mut log, &path).unwrap().1, How::Lines);
            states.push((length(&file_of(&path)), log.clone()));
        }
        let before = std::fs::read(&path).unwrap();
        fold.run();
        let made = dir.with(".tmp");
        assert_eq!(made.len(), 1);
        let (made, journal) = (std::fs::read(&made[0]).unwrap(), std::fs::read(file_of(&path)).unwrap());
        assert_eq!(load(&path, ME), log, "the new file is made, not in its place: as if it were not");
        // In its place, and the power cut the journal anywhere after what it took in.
        let crash = dir.file("crash");
        for (main, cut) in std::iter::once((&before, journal.len())).chain((states[0].0 as usize..=journal.len()).map(|cut| (&made, cut))) {
            std::fs::write(&crash, main).unwrap();
            std::fs::write(file_of(&crash), &journal[..cut]).unwrap();
            let mut read = load(&crash, ME);
            assert_eq!(read, states.iter().rev().find(|(len, _)| *len <= cut as u64).unwrap().1, "cut at {cut}");
            if cut % 29 == 0 || cut == journal.len() {
                // It goes on from there, through a fold of its own.
                for step in 0..4 {
                    read.name(&person(40), &format!("Step {step}"));
                    assert_ne!(keep_only(&mut read, &crash).unwrap().1, How::Whole);
                    assert_eq!(load(&crash, ME), read, "cut at {cut}, step {step}");
                    if step == 1 {
                        fold_now(&mut read, &crash).run();
                    }
                }
            }
        }
        log.mute(&person(3), n == 0);
        log.name(&person(50), &format!("After {n}"));
        assert_eq!(keep_only(&mut log, &path).unwrap().1, How::Folded);
        assert_eq!(load(&path, ME), log, "in its place");
        assert_eq!(dir.with(".tmp"), Vec::<PathBuf>::new());
        let journal = std::fs::read(file_of(&path)).unwrap();
        assert_eq!(journal.len() as u64 > states[0].0, more > 0, "begun anew when nothing came meanwhile");
    }

    // A whole write from memory: a crash before it takes the old file's place, and one that leaves the old journal.
    let journal = std::fs::read(file_of(&path)).unwrap();
    std::fs::write(path.with_extension("json.tmp"), b"{\"journal\":\"half a fi").unwrap();
    assert_eq!(load(&path, ME), log);
    save(&path, &log).unwrap();
    assert!(!journal_file(&path).exists());
    assert_eq!(load(&path, ME), log);
    std::fs::write(file_of(&path), &journal).unwrap();
    let mut again = load(&path, ME);
    assert_eq!(again, log, "the old journal still there: not made a second time");
    again.name(&person(60), "Later");
    assert_eq!(keep(&mut again, &path).unwrap().1, How::Lines, "it goes with the first line of the new one");
    assert_eq!(load(&path, ME), again);
}

/// New files left by crashes go with a later fold; one that another fold may be making stays.
#[test]
fn new_files_left_by_a_crash_are_taken_away() {
    let dir = Folder::new();
    let path = dir.file("log");
    a_few_lines(&path);
    let (old, young) = (dir.0.join("log.aaaa.tmp"), dir.0.join("log.bbbb.tmp"));
    for f in [&old, &young] {
        std::fs::write(f, b"half").unwrap();
    }
    let ago = SystemTime::now() - Duration::from_secs(7200);
    std::fs::File::options().write(true).open(&old).unwrap().set_modified(ago).unwrap();
    let mut log = load(&path, ME);
    fold_now(&mut log, &path).run();
    assert!(!old.exists() && young.exists());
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
    assert_eq!(keep(&mut log, &path).unwrap().1, How::Lines);
    assert_eq!(load(&path, ME), log);

    // No new file can be made of the two: the journal grows until one can, asked again each time as much has come.
    let mut asked = 0;
    for n in 0..800 {
        assert!(log.saw(&person(9), visit(n * DAY, n as usize, false)));
        assert_eq!(keep_only(&mut log, &path).unwrap().1, How::Lines);
        asked += log.fold_due(&path).map_or(0, |_| 1);
    }
    assert!((2..8).contains(&asked), "{asked} times");
    assert!(length(&file_of(&path)) > 2 * room(length(&path)));
    assert_eq!(load(&path, ME), log);
    fold_now(&mut log, &path).run();
    log.mute(&person(1), true);
    assert_eq!(keep(&mut log, &path).unwrap().1, How::Folded);
    assert_eq!(load(&path, ME), log);

    // Nor a whole one from memory: said each time, and all of it there once it can be.
    std::fs::remove_file(&path).unwrap();
    let tmp = path.with_extension("json.tmp");
    std::fs::create_dir(&tmp).unwrap();
    for n in 40..43 {
        assert!(log.add(&person(1), message(n)));
        assert!(keep(&mut log, &path).is_err());
    }
    std::fs::remove_dir(&tmp).unwrap();
    assert_eq!(keep(&mut log, &path).unwrap().1, How::Whole);
    assert_eq!(load(&path, ME), log);
}

fn id_and_age(path: &Path) -> (String, bool) {
    let ids = Ids::of(&std::fs::read(path).unwrap());
    (ids.id, ids.older)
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
        let how = keep(log, &path).unwrap().1;
        assert_eq!(load(&path, ME), *log);
        how == How::Whole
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
    assert!(!kept_whole(&mut after), "a line, on the older build's own file");
    assert!(id_and_age(&path).1, "still its file");
    assert!(!kept_whole(&mut after));
    assert!(!id_and_age(&path).1, "put into a file of this build's at once, away from what waits");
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
    let aside = dir.aside();
    assert_eq!(aside.len(), 1);
    assert_eq!(std::fs::read(&aside[0]).unwrap(), bytes);
    for (n, how) in [How::Lines, How::Folded].into_iter().enumerate() {
        log.mute(&person(8 + n), true);
        assert_eq!(keep(&mut log, &path).unwrap().1, how);
        assert_eq!(load(&path, ME), log);
    }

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
    assert_eq!(keep(&mut log, &path).unwrap().1, How::Lines);
    assert_eq!(load(&path, ME), log);

    log.mute(&person(2), true);
    let writing = log.writing(&path);
    let mut again = load(&path, ME);
    let (result, written) = writing.write(&path);
    result.unwrap();
    again.written(written);
    again.name(&person(2), "Again");
    assert_eq!(keep(&mut again, &path).unwrap().1, How::Whole, "the files are not as it read them");
    assert_eq!(load(&path, ME), again);
    // Never told how a write went: whole.
    let _ = again.writing(&path);
    again.name(&person(2), "Once more");
    assert_eq!(keep(&mut again, &path).unwrap().1, How::Whole);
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

/// Bytes per event, the new files counted in, against the whole file each time: a new account's first fifty lines, an hour of
/// an invite every five seconds with 300 friends, and as long until the journal was put into the file.
#[test]
fn an_event_costs_about_its_own_size() {
    for (what, friends, events) in [("a new account", 0, 50), ("300 friends, an hour", 300, 720), ("300 friends, longer", 300, 4_000)] {
        let dir = Folder::new();
        let path = dir.file("log");
        let mut log = if friends == 0 {
            Log::new(ME)
        } else {
            save(&path, &made_up(friends, 20)).unwrap();
            load(&path, ME)
        };
        // The older build's file: this one's without the journal's id.
        let whole = |log: &Log| serde_json::to_vec(log).unwrap().len() as u64;
        let at_start = whole(&log);
        let (mut bytes, mut before, mut folds) = (0, 0, 0);
        for n in 0..events {
            assert!(log.add(&person(n % friends.max(5)), invite(1_000_000 + n, 1_790_000_000 + n as i64 * 5)));
            let (b, how) = keep(&mut log, &path).unwrap();
            bytes += b;
            folds += (how == How::Folded) as u64;
            // Told from the ends for the large ones: writing it out each time takes minutes here.
            before += if friends == 0 { whole(&log) } else { at_start };
        }
        let each = |b: u64| b / events as u64;
        println!("{what}: {events} events, a log of {at_start} to {} bytes. Before: {} bytes an event (at least). After: {}, {folds} new files counted in", whole(&log), each(before), each(bytes));
        assert!(each(bytes) < 4_000 && each(bytes) * 5 < each(before));
        assert_eq!(load(&path, ME), log);
    }
}

/// How long the thread that has an event waits for its write (the sound, the card and the conversation come after it), and how
/// long the lock is held: the older way, then this one with the journal put into the file on its thread, several times over.
/// Under 1 GB of writes a run, the older way's fifteen files of 40 MB counted in.
/// What both do alike (looking at the event, the pages' own copy) is left out. In a release build:
/// `cargo test --release -p orbiters-core --lib what_an_event_waits -- --ignored --nocapture --test-threads=1`
fn what_an_event_waits(what: &str, friends: usize, places: usize, befores: usize) {
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let say = |of: &str, mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let at = |part: f64| v[((v.len() - 1) as f64 * part).round() as usize];
        println!("{what} | {of} | {} times | median {:.3} | p99 {:.3} | worst {:.3} ms", v.len(), at(0.5), at(0.99), at(1.0));
    };
    let dir = Folder::new();
    let (path, old_path) = (dir.file("new"), dir.file("old"));
    save(&path, &if friends == 0 { Log::new(ME) } else { made_up(friends, places) }).unwrap();
    let mut log = load(&path, ME);
    let mut old: Before = serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap();
    let next = |n: usize| (person(n % 40), invite(2_000_000 + n, 1_790_000_000 + n as i64 * 5));

    let (mut waits, mut held) = (Vec::new(), Vec::new());
    for n in 0..befores {
        let (who, e) = next(n);
        old.add(&who, e);
        let t = Instant::now();
        // Copied twice with the lock held: what is written, what is shown.
        let (copy, shown) = (old.clone(), old.clone());
        held.push(ms(t));
        as_before::save(&old_path, &copy).unwrap();
        waits.push(ms(t));
        drop((copy, shown));
    }
    println!("{what}: a file of {} bytes", length(&old_path));
    say("before: the event waits", waits);
    say("before: the lock is held", held);

    let (mut waits, mut held, mut at_swap) = (Vec::new(), Vec::new(), Vec::new());
    let mut folding: Option<std::thread::JoinHandle<f64>> = None;
    let mut folds = Vec::new();
    for n in 0.. {
        if at_swap.len() >= 3 {
            break;
        }
        assert!(n < 100_000);
        let (who, e) = next(n);
        log.add(&who, e);
        let main = stamp(&path);
        let t = Instant::now();
        let writing = log.writing(&path);
        let mut lock = ms(t);
        assert!(writing.to.is_ok());
        let (result, written) = writing.write(&path);
        let u = Instant::now();
        log.written(written);
        let fold = log.fold_due(&path);
        lock += ms(u);
        if let Some(fold) = fold {
            folding = Some(std::thread::spawn(move || {
                let t = Instant::now();
                fold.run();
                t.elapsed().as_secs_f64() * 1000.0
            }));
        }
        let wait = ms(t);
        result.unwrap();
        waits.push(wait);
        held.push(lock);
        if main != stamp(&path) {
            at_swap.push(wait);
        }
        match folding.take_if(|f| f.is_finished()) {
            Some(done) => folds.push(done.join().unwrap()),
            // Events beside it, as they come, not a rush of thousands before it ends.
            None if folding.is_some() => std::thread::sleep(Duration::from_millis(5)),
            None => {}
        }
    }
    say("after: the event waits, all of them", waits);
    say("after: those that put the new file in its place", at_swap);
    say("after: the lock is held", held);
    say("after: a fold, on its own thread", folds);

    // The one case left that waits for a whole file: the files were not as left.
    let mut waits = Vec::new();
    for _ in 0..3 {
        log.unwritten = Default::default();
        let t = Instant::now();
        let (result, written) = log.writing(&path).write(&path);
        log.written(written);
        waits.push(ms(t));
        result.unwrap();
    }
    say("after: written whole from memory (files changed behind the app)", waits);

    // Reading, with as long a journal as it gets.
    for n in 200_000.. {
        let (who, e) = next(n);
        log.add(&who, e);
        assert_eq!(keep_only(&mut log, &path).unwrap().1, How::Lines);
        if length(&file_of(&path)) + 1000 > room(length(&path)) {
            break;
        }
    }
    as_before::save(&old_path, &serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap()).unwrap();
    let read = |f: &dyn Fn()| -> Vec<f64> { (0..10).map(|_| { let t = Instant::now(); f(); ms(t) }).collect() };
    say("before: read", read(&|| drop(as_before::load(&old_path, ME))));
    say("after: read, the journal at its longest", read(&|| drop(load(&path, ME))));
}

#[test]
#[ignore = "a measurement"]
fn what_an_event_waits_in_a_new_account() {
    what_an_event_waits("a new account", 0, 0, 500);
}

#[test]
#[ignore = "a measurement"]
fn what_an_event_waits_with_300_friends() {
    what_an_event_waits("300 friends", 300, 20, 500);
}

#[test]
#[ignore = "a measurement"]
fn what_an_event_waits_at_the_limits() {
    what_an_event_waits("at the limits", PEOPLE_KEPT, PLACES_KEPT, 15);
}
