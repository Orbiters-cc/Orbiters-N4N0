//! When the New Year's thanks are said in the headset: once for a person on a computer. Whoever is in VRChat then has them ten minutes into the
//! year ([`crate::new_year::YEAR`]), by this computer's own clock; everybody else ten minutes into their next VRChat in VR, until [`LAST_DAY`]
//! January. They wait for a quiet moment, and whoever ended them before they could be read has them once more.
//!
//! Decided from what the overlay knows, with the caller's clocks alone. What was had is a small file ([`file`]), so that it holds when the app
//! starts again.

use crate::new_year::YEAR;
use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// In January, that day included.
pub const LAST_DAY: u32 = 15;
/// So long into the year, and so long into a VRChat that began after that.
const INTO: Duration = Duration::from_secs(600);
/// Nothing may have gone on for so long before they come.
const QUIET: Duration = Duration::from_secs(4);
/// What they are drawn with is made so long before they are due.
const AHEAD: Duration = Duration::from_secs(30);
/// Ended before they could be read, they come again, not sooner than this and once.
const AGAIN: Duration = Duration::from_secs(600);
const TRIES: u8 = 2;

/// What this person has had of them on this computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Had {
    /// Whose New Year that was: another year's are others.
    pub year: i32,
    /// The lines could be read.
    pub read: bool,
    /// So often they began.
    pub times: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// New Year's Day was not turned off.
    pub wanted: bool,
    /// VRChat runs.
    pub vrchat: bool,
    /// And has the headset's scene, in a world.
    pub in_world: bool,
    /// Nothing is in the way: the headset is worn, no menu is open, nobody calls, no world loads.
    pub quiet: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    Nothing,
    /// They come soon: what they are drawn with can be made.
    Soon,
    Now,
}

#[derive(Debug)]
pub struct Thanks {
    had: Had,
    /// When this VRChat was in VR first, by the calendar and by the clock that only goes on.
    since: Option<(NaiveDateTime, Instant)>,
    quiet: Option<Instant>,
    /// Not again before this.
    after: Option<Instant>,
}

fn day(d: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(YEAR, 1, d).and_then(|d| d.and_hms_opt(0, 0, 0)).unwrap_or_default()
}
/// From when on they may be said, and from when on no more.
fn window() -> (NaiveDateTime, NaiveDateTime) {
    (day(1) + INTO, day(LAST_DAY + 1))
}

impl Thanks {
    pub fn new(had: Had) -> Self {
        Self { had: if had.year == YEAR { had } else { Had { year: YEAR, ..Default::default() } }, since: None, quiet: None, after: None }
    }

    /// They were had, or their days are over: nothing need be asked again.
    pub fn over(&self, date: NaiveDateTime) -> bool {
        self.had.read || self.had.times >= TRIES || date >= window().1
    }

    /// `date`: this computer's local time.
    pub fn step(&mut self, f: &Facts, date: NaiveDateTime, now: Instant) -> Say {
        if !f.vrchat {
            self.since = None;
        } else if f.in_world {
            self.since.get_or_insert((date, now));
        }
        self.quiet = (f.quiet && f.in_world).then(|| self.quiet.unwrap_or(now));
        let (from, until) = window();
        let Some((began, clock)) = self.since.filter(|_| f.wanted && !self.over(date)) else { return Say::Nothing };
        // How long until they are due.
        let mut wait = (from - date).to_std().unwrap_or_default();
        if began > from {
            wait = wait.max(INTO.saturating_sub(now.saturating_duration_since(clock)));
        }
        if let Some(after) = self.after {
            wait = wait.max(after.saturating_duration_since(now));
        }
        if wait > AHEAD || date >= until {
            return Say::Nothing;
        }
        match self.quiet {
            Some(q) if wait.is_zero() && now.saturating_duration_since(q) >= QUIET => Say::Now,
            Some(_) => Say::Soon,
            None => Say::Nothing,
        }
    }

    /// [`Thanks::step`], by this computer's calendar.
    pub fn today(&mut self, f: &Facts, now: Instant) -> Say {
        self.step(f, chrono::Local::now().naive_local(), now)
    }

    /// They begin. What to keep of it.
    #[must_use]
    pub fn begins(&mut self) -> Had {
        self.had.times = self.had.times.saturating_add(1);
        self.had
    }

    /// Their lines can be read now: whatever ends them from here on, they were had. What to keep of it.
    #[must_use]
    pub fn read(&mut self) -> Had {
        self.had.read = true;
        self.had
    }

    /// They ended, or were ended.
    pub fn ended(&mut self, now: Instant) {
        self.quiet = None;
        self.after = Some(now + AGAIN);
    }
}

/// Where what was had is kept: with this person's settings on this computer.
pub fn file() -> PathBuf {
    crate::paths::config_dir().join("new-year-thanks.json")
}

pub fn load(file: &Path) -> Had {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Whether it is kept. Thanks that could not be kept are not said: they would be said at every start.
pub fn keep(file: &Path, had: Had) -> bool {
    if let Some(folder) = file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    serde_json::to_vec(&had).is_ok_and(|bytes| crate::write_atomic(file, &bytes).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYS: Facts = Facts { wanted: true, vrchat: true, in_world: true, quiet: true };
    const OUT: Facts = Facts { wanted: true, vrchat: false, in_world: false, quiet: false };

    /// A person at a made-up time: both clocks go on together, a second a step.
    struct Person {
        thanks: Thanks,
        date: NaiveDateTime,
        now: Instant,
    }
    impl Person {
        fn at(text: &str, had: Had) -> Self {
            Self { thanks: Thanks::new(had), date: NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect("a time"), now: Instant::now() }
        }
        /// The local time they came at within so many seconds of `f`.
        fn waits(&mut self, f: Facts, secs: u32) -> Option<String> {
            for _ in 0..secs {
                if self.thanks.step(&f, self.date, self.now) == Say::Now {
                    return Some(self.date.format("%m-%d %H:%M:%S").to_string());
                }
                self.date += Duration::from_secs(1);
                self.now += Duration::from_secs(1);
            }
            None
        }
    }

    #[test]
    fn whoever_plays_then_has_them_ten_minutes_into_the_year() {
        for began in ["2026-12-31 21:00:00", "2026-12-31 23:59:50", "2027-01-01 00:05:00", "2027-01-01 00:09:30"] {
            assert_eq!(Person::at(began, Had::default()).waits(PLAYS, 4 * 3600).as_deref(), Some("01-01 00:10:00"), "{began}");
        }
        // The new year is not far enough on.
        assert_eq!(Person::at("2026-12-31 20:00:00", Had::default()).waits(PLAYS, 4 * 3600 + 599), None);
    }

    #[test]
    fn everybody_else_ten_minutes_into_their_next_vrchat() {
        assert_eq!(Person::at("2027-01-01 00:10:01", Had::default()).waits(PLAYS, 3600).as_deref(), Some("01-01 00:20:01"));
        // Ended and begun again, the ten minutes begin again; a world that loads takes nothing from them.
        let mut p = Person::at("2027-01-03 18:00:00", Had::default());
        assert_eq!(p.waits(PLAYS, 500), None);
        assert_eq!(p.waits(OUT, 60), None);
        assert_eq!(p.waits(PLAYS, 300), None);
        assert_eq!(p.waits(Facts { in_world: false, quiet: false, ..PLAYS }, 100), None);
        assert_eq!(p.waits(PLAYS, 3600).as_deref(), Some("01-03 18:19:20"));
        // VRChat on the desktop is not VRChat in VR.
        assert_eq!(Person::at("2027-01-03 18:00:00", Had::default()).waits(Facts { in_world: false, quiet: false, ..PLAYS }, 7200), None);
    }

    #[test]
    fn the_fifteenth_is_the_last_day() {
        assert_eq!(Person::at("2027-01-15 23:40:00", Had::default()).waits(PLAYS, 7200).as_deref(), Some("01-15 23:50:00"));
        let mut late = Person::at("2027-01-15 23:50:30", Had::default());
        assert_eq!(late.waits(PLAYS, 7200), None);
        assert!(late.thanks.over(late.date));
        for never in ["2026-01-01 00:00:00", "2026-12-30 12:00:00", "2027-02-01 00:00:00", "2028-01-01 00:00:00"] {
            assert_eq!(Person::at(never, Had::default()).waits(PLAYS, 7200), None, "{never}");
        }
    }

    #[test]
    fn they_wait_for_a_quiet_moment() {
        let mut p = Person::at("2027-01-01 00:09:00", Had::default());
        let busy = Facts { quiet: false, ..PLAYS };
        assert_eq!(p.waits(busy, 600), None);
        assert_eq!(p.waits(PLAYS, 3), None, "not the moment a menu closes");
        assert_eq!(p.waits(busy, 1), None);
        assert_eq!(p.waits(PLAYS, 60).as_deref(), Some("01-01 00:19:08"));
        // Turned off, the day has none.
        assert_eq!(Person::at("2027-01-01 00:09:00", Had::default()).waits(Facts { wanted: false, ..PLAYS }, 7200), None);
    }

    /// What draws them is made just before, not for the whole evening.
    #[test]
    fn they_are_made_shortly_before() {
        let (mut t, now) = (Thanks::new(Had::default()), Instant::now());
        let date = day(1) + INTO;
        assert_eq!(t.step(&PLAYS, date - Duration::from_secs(60), now), Say::Nothing);
        assert_eq!(t.step(&PLAYS, date - Duration::from_secs(20), now + Duration::from_secs(40)), Say::Soon);
        assert_eq!(t.step(&Facts { quiet: false, ..PLAYS }, date - Duration::from_secs(19), now + Duration::from_secs(41)), Say::Nothing);
    }

    #[test]
    fn they_are_said_once() {
        let mut p = Person::at("2027-01-01 00:00:00", Had::default());
        assert!(p.waits(PLAYS, 3600).is_some());
        let _ = p.thanks.begins();
        let _ = p.thanks.read();
        p.thanks.ended(p.now);
        assert!(p.thanks.over(p.date));
        assert_eq!(p.waits(PLAYS, 24 * 3600), None);
        assert_eq!(p.waits(OUT, 60), None);
        assert_eq!(p.waits(PLAYS, 24 * 3600), None, "nor in the next VRChat");
    }

    #[test]
    fn ended_before_they_could_be_read_they_come_once_more() {
        let mut p = Person::at("2027-01-01 00:00:00", Had::default());
        assert_eq!(p.waits(PLAYS, 3600).as_deref(), Some("01-01 00:10:00"));
        let _ = p.thanks.begins();
        p.thanks.ended(p.now);
        assert_eq!(p.waits(PLAYS, 3600).as_deref(), Some("01-01 00:20:00"), "not at once after the press that ended them");
        let _ = p.thanks.begins();
        p.thanks.ended(p.now);
        assert_eq!(p.waits(PLAYS, 24 * 3600), None, "and then no more");
    }

    /// The app starts again, and what was had is had still, whatever ended it.
    #[test]
    fn a_second_start_does_not_say_them_again() {
        let folder = std::env::temp_dir().join(format!("orbiters-new-year-thanks-{}", std::process::id()));
        let file = folder.join("had.json");
        assert_eq!(load(&file), Had::default());
        let start = || Person::at("2027-01-01 12:00:00", load(&file));
        let mut p = start();
        assert!(p.waits(PLAYS, 3600).is_some());
        assert!(keep(&file, p.thanks.begins()));
        // Killed right then: once more.
        let mut p = start();
        assert!(p.waits(PLAYS, 3600).is_some());
        assert!(keep(&file, p.thanks.begins()) && keep(&file, p.thanks.read()));
        assert_eq!(start().waits(PLAYS, 7200), None);
        // Another year's are others; a file nobody can read is as none.
        assert!(keep(&file, Had { year: YEAR - 1, read: true, times: 2 }));
        assert!(start().waits(PLAYS, 7200).is_some());
        std::fs::write(&file, "gone wrong").unwrap();
        assert_eq!(load(&file), Had::default());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
