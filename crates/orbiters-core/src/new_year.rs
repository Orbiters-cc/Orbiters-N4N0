//! New Year's Day: for that one day, by this computer's own calendar, fireworks rise over the background the person chose and the menus in
//! the headset close into them, whatever else is chosen. Nothing of the person's settings changes: the next day all is as it was.
//!
//! The day can be turned off (Settings, Appearance), and Orbiters' owners can have it before its date ([`NewYearSettings::trial`]).

use crate::settings::Settings;
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The year that begins that day. For another one, this line.
pub const YEAR: i32 = 2027;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewYearSettings {
    /// The year whose day was turned off: the next year's is a new one.
    pub off_in: i32,
    /// An owner of Orbiters has it now. It counts for nobody else, whatever this file says ([`State::of`]).
    pub trial: bool,
    /// The one of the closings an owner who has it now wants every menu to close with, from 1; 0 is all of them in turn, as everybody has them.
    pub only: u8,
    /// How often an owner asked to see the thanks (`crate::new_year_thanks`) at once: the headset shows them when this changes.
    pub thanks_asked: u32,
}

impl NewYearSettings {
    /// The day was not turned off.
    pub fn wanted(&self) -> bool {
        self.off_in != YEAR
    }

    pub fn want(&mut self, wanted: bool) {
        self.off_in = if wanted { 0 } else { YEAR };
    }
}

/// What there is of it now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// It is the day, or an owner has it before.
    pub here: bool,
    /// And it was not turned off: the fireworks are to be seen.
    pub on: bool,
    /// Menus close with this one of the fireworks alone: [`NewYearSettings::only`], an owner's.
    pub only: Option<u8>,
}

impl State {
    /// `owner`: Orbiters says the member signed in may have it before the day.
    pub fn of(settings: &Settings, owner: bool, now: NaiveDateTime) -> Self {
        let tries = owner && settings.new_year.trial;
        let here = is_day(now) || tries;
        Self { here, on: here && settings.new_year.wanted(), only: settings.new_year.only.checked_sub(1).filter(|_| tries) }
    }

    pub fn now(settings: &Settings, owner: bool) -> Self {
        Self::of(settings, owner, Local::now().naive_local())
    }
}

/// `now` is a local time of that day, from midnight to midnight.
pub fn is_day(now: NaiveDateTime) -> bool {
    let day = now.date();
    (day.year(), day.month(), day.day()) == (YEAR, 1, 1)
}

/// How long until it begins or, during it, until it ends; none once it is over.
pub fn changes_in(now: NaiveDateTime) -> Option<Duration> {
    [1, 2].into_iter().filter_map(|day| NaiveDate::from_ymd_opt(YEAR, 1, day)?.and_hms_opt(0, 0, 0)).find(|at| *at > now).and_then(|at| (at - now).to_std().ok())
}

/// [`changes_in`], from now.
pub fn next_change() -> Option<Duration> {
    changes_in(Local::now().naive_local())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone, Utc};

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect("a time")
    }

    #[test]
    fn it_lasts_from_midnight_to_midnight() {
        for (time, is) in [
            ("2026-12-31 23:59:59", false),
            ("2027-01-01 00:00:00", true),
            ("2027-01-01 12:00:00", true),
            ("2027-01-01 23:59:59", true),
            ("2027-01-02 00:00:00", false),
            ("2026-01-01 12:00:00", false),
            ("2028-01-01 12:00:00", false),
            ("2027-02-01 12:00:00", false),
        ] {
            assert_eq!(is_day(at(time)), is, "{time}");
        }
    }

    /// The same moment is the day in one place and not yet, or no longer, in another: each computer's own clock decides.
    #[test]
    fn it_is_the_day_of_the_place() {
        let hours = |h: i32| FixedOffset::east_opt(h * 3600).expect("a time zone");
        let moment = Utc.with_ymd_and_hms(2026, 12, 31, 11, 0, 0).unwrap();
        assert!(is_day(moment.with_timezone(&hours(14)).naive_local()), "Kiritimati");
        assert!(!is_day(moment.with_timezone(&hours(1)).naive_local()), "Paris");
        let moment = Utc.with_ymd_and_hms(2027, 1, 2, 9, 0, 0).unwrap();
        assert!(is_day(moment.with_timezone(&hours(-10)).naive_local()), "Honolulu");
        assert!(!is_day(moment.with_timezone(&hours(1)).naive_local()), "Paris");
    }

    /// Midnight passes while the app runs: it is told how long until then, and after the second one nothing is left to wait for.
    #[test]
    fn the_wait_ends_at_each_midnight() {
        assert_eq!(changes_in(at("2026-12-31 23:59:00")), Some(Duration::from_secs(60)));
        assert_eq!(changes_in(at("2027-01-01 00:00:00")), Some(Duration::from_secs(24 * 3600)));
        assert_eq!(changes_in(at("2027-01-01 23:59:59")), Some(Duration::from_secs(1)));
        assert_eq!(changes_in(at("2027-01-02 00:00:00")), None);
    }

    #[test]
    fn only_an_owner_has_it_before_and_anybody_can_turn_it_off() {
        let (before, day) = (at("2026-12-30 20:00:00"), at("2027-01-01 20:00:00"));
        let mut s = Settings::default();
        assert_eq!(State::of(&s, true, before), State::default(), "not asked for");
        assert_eq!(State::of(&s, false, day), State { here: true, on: true, only: None });
        s.new_year.trial = true;
        assert_eq!(State::of(&s, false, before), State::default(), "a file that says so gives it to nobody");
        assert_eq!(State::of(&s, true, before), State { here: true, on: true, only: None });
        s.new_year.want(false);
        assert_eq!(State::of(&s, true, before), State { here: true, on: false, only: None });
        assert_eq!(State::of(&s, false, day), State { here: true, on: false, only: None });
        // One closing alone is an owner's to try, too.
        s.new_year.only = 3;
        assert_eq!((State::of(&s, true, before).only, State::of(&s, false, day).only), (Some(2), None));
        // Another year's day was turned off: not this one's.
        s.new_year.off_in = YEAR - 1;
        assert!(State::of(&s, false, day).on);
    }
}
