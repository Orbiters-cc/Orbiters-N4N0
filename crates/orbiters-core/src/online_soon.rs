//! Who might come online soon (batch 1214, owner: "the assistant knows which friend might get online soon: live
//! probability from past presence"). From a friend's own history in the account's store ([`crate::history_store`]): when
//! they began playing while they were seen offline, by hour of the week (local time), recent weeks counting more.
//!
//! The chance is that of a start within the next hours, given the friend is offline now: a rate of starts per offline hour
//! for each hour of the week (an hour's neighbours share a fifth each: habits drift by an hour), drawn toward the friend's
//! own overall rate where little was seen, then `1 - exp(-sum of the rates over the horizon)`. Its calibration on real
//! history held out from it is measured by `examples/online_soon_eval.rs` (numbers in the batch notes). It is a likelihood
//! from habits, never a promise; it says how much was seen to judge from.

use crate::presence_history::Interval;

/// A start this long after a watched stretch began may have begun before it was watched: not counted as a start.
const CENSORED: i64 = 120;
/// Recent weeks count more: a start or an hour seen this long ago counts half.
pub const HALF_LIFE_DAYS: f64 = 45.0;
/// The overall rate's own prior: half a start in 25 offline hours.
const FRIEND_PRIOR: (f64, f64) = (0.5, 25.0);
/// Slots of a week (hours).
const SLOTS: usize = 168;

/// How a habit turns what was seen into a rate. [`Params::DEFAULT`] is what the app says; [`Params::OLD`] the first model,
/// kept to be measured against (`examples/online_soon_eval.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Offline hours an hour of the week needs before its own rate counts as much as its prior.
    pub slot_prior_hours: f64,
    /// The prior of an hour of the week: `Some(h)`, the same hour of every day of the week (a daily habit is seen seven
    /// times a week), itself drawn toward the friend's overall rate with `h` hours; `None`, the overall rate (the first
    /// model: a friend who starts at 19:00 every day had each weekday's 19:00 learnt alone, from ten weeks, and said 21 %
    /// where 85 % came).
    pub hour_prior_hours: Option<f64>,
    /// What each neighbouring hour shares (habits drift by an hour).
    pub neighbour: f64,
    /// Neighbours share their rates (`true`) or their counts (the first model: the many offline hours just before a
    /// habitual start diluted the start's hour).
    pub smooth_rates: bool,
}

impl Params {
    /// The first model (batch 1214 Part C before its recalibration).
    pub const OLD: Params = Params { slot_prior_hours: 4.0, hour_prior_hours: None, neighbour: 0.2, smooth_rates: false };
    /// Chosen on the last 60 days of three tools' real history held out from it (277 friends, 174,000 cases a horizon,
    /// `examples/online_soon_eval.rs`): within 1 h skill +0.130 (first model +0.118), AUROC 0.902, calibration error 0.29
    /// points (0.52), its top hundredth said 39 % where 40 % came (first model: 28 % for 39 %); within 3 h skill +0.271,
    /// error 0.70 points (1.51), top hundredth 76 % for 78 % (60 % for 76 %). Nearly all of it is the hour-of-day prior.
    pub const DEFAULT: Params = Params { slot_prior_hours: 4.0, hour_prior_hours: Some(4.0), neighbour: 0.1, smooth_rates: true };
}

/// What a friend's history says of when they begin playing.
#[derive(Clone, Debug, PartialEq)]
pub struct Habit {
    params: Params,
    /// The rate of each hour of the day (all days of the week together), drawn toward [`Habit::base`].
    hour_rate: Vec<f64>,
    /// Weighted starts and weighted offline hours seen, by local hour of the week (Monday 00:00 is 0).
    starts: Vec<f64>,
    offline_hours: Vec<f64>,
    /// The friend's overall rate of starts per offline hour.
    pub base: f64,
    /// Starts seen (unweighted) and in the last 90 days.
    pub starts_seen: u32,
    pub starts_90d: u32,
    /// Days with some watched time.
    pub days_seen: u32,
    /// When their last session ended (none: online now or never seen).
    pub last_end: Option<i64>,
    /// Online now (their last session runs to the end of what is known).
    pub online_now: bool,
}

fn slot(t: i64, offset: &dyn Fn(i64) -> i32) -> usize {
    let local = t + offset(t) as i64;
    // 1970-01-01 was a Thursday: day 0 is Thursday, Monday is day 4.
    let day = (local.div_euclid(86_400) + 3).rem_euclid(7);
    (day * 24 + local.rem_euclid(86_400) / 3600) as usize
}

fn weight(age_secs: i64) -> f64 {
    (-(age_secs.max(0) as f64 / 86_400.0) * std::f64::consts::LN_2 / HALF_LIFE_DAYS).exp()
}

/// Learns a friend's habit from their `online` sessions and the time they were `observed` (online or seen offline), both
/// merged and sorted, as of `now`; `offset` gives the computer's UTC offset at a time (seconds).
pub fn learn(online: &[Interval], observed: &[Interval], now: i64, offset: &dyn Fn(i64) -> i32) -> Habit {
    learn_with(online, observed, now, offset, Params::DEFAULT)
}

/// [`learn`] with other [`Params`].
pub fn learn_with(online: &[Interval], observed: &[Interval], now: i64, offset: &dyn Fn(i64) -> i32, params: Params) -> Habit {
    let mut h = Habit { params, hour_rate: Vec::new(), starts: vec![0.0; SLOTS], offline_hours: vec![0.0; SLOTS], base: 0.0, starts_seen: 0, starts_90d: 0, days_seen: 0, last_end: None, online_now: false };
    // Offline seen: observed minus online, before now, cut at local hour boundaries.
    let offline = crate::presence_history::subtract_intervals(&crate::presence_history::clip_intervals(observed, 0, now), online);
    let mut days = std::collections::HashSet::new();
    for iv in observed.iter().filter(|iv| iv.start < now) {
        let mut d = iv.start.div_euclid(86_400);
        while d * 86_400 < iv.end.min(now) {
            days.insert(d);
            d += 1;
        }
    }
    h.days_seen = days.len() as u32;
    let (mut f_start, mut f_off) = (0.0, 0.0);
    for iv in &offline {
        let mut t = iv.start;
        while t < iv.end {
            let local = t + offset(t) as i64;
            let next = (t - local.rem_euclid(3600) + 3600).min(iv.end);
            let w = weight(now - t);
            let hours = (next - t) as f64 / 3600.0 * w;
            h.offline_hours[slot(t, offset)] += hours;
            f_off += hours;
            t = next;
        }
    }
    for s in online.iter().filter(|s| s.start < now) {
        // A start counts when the time just before it was watched (they were seen offline, then online).
        let watched_before = observed.iter().any(|o| o.start + CENSORED <= s.start && s.start <= o.end);
        if !watched_before {
            continue;
        }
        let w = weight(now - s.start);
        h.starts[slot(s.start, offset)] += w;
        f_start += w;
        h.starts_seen += 1;
        if now - s.start <= 90 * 86_400 {
            h.starts_90d += 1;
        }
    }
    h.base = (f_start + FRIEND_PRIOR.0) / (f_off + FRIEND_PRIOR.1);
    h.hour_rate = h.hour_rates();
    if let Some(last) = online.iter().filter(|s| s.start < now).last() {
        let known_to = observed.iter().map(|o| o.end).max().unwrap_or(last.end).min(now);
        if last.end >= known_to {
            h.online_now = true;
        } else {
            h.last_end = Some(last.end);
        }
    }
    h
}

impl Habit {
    /// The same habit seen through other [`Params`] (what was learnt is kept: an evaluation learns once).
    pub fn with_params(&self, params: Params) -> Habit {
        let mut h = Habit { params, ..self.clone() };
        h.hour_rate = h.hour_rates();
        h
    }

    fn hour_rates(&self) -> Vec<f64> {
        (0..24)
            .map(|k| match self.params.hour_prior_hours {
                Some(prior) => {
                    let (starts, hours) = (0..7).fold((0.0, 0.0), |(s, o), d| (s + self.starts[d * 24 + k], o + self.offline_hours[d * 24 + k]));
                    (starts + prior * self.base) / (hours + prior)
                }
                None => self.base,
            })
            .collect()
    }

    /// The rate of starts per offline hour in local hour-of-week `s` alone, drawn toward its prior where little was seen.
    fn own_rate(&self, s: usize) -> f64 {
        let p = self.params.slot_prior_hours;
        (self.starts[s] + p * self.hour_rate[s % 24]) / (self.offline_hours[s] + p)
    }

    /// The rate of starts per offline hour in local hour-of-week `s`, its neighbours sharing [`Params::neighbour`] each.
    fn rate(&self, s: usize) -> f64 {
        let at = |k: isize| ((s as isize + k).rem_euclid(SLOTS as isize)) as usize;
        let n = self.params.neighbour;
        if self.params.smooth_rates {
            n * self.own_rate(at(-1)) + (1.0 - 2.0 * n) * self.own_rate(s) + n * self.own_rate(at(1))
        } else {
            let starts = n * self.starts[at(-1)] + (1.0 - 2.0 * n) * self.starts[s] + n * self.starts[at(1)];
            let hours = n * self.offline_hours[at(-1)] + (1.0 - 2.0 * n) * self.offline_hours[s] + n * self.offline_hours[at(1)];
            let p = self.params.slot_prior_hours;
            (starts + p * self.hour_rate[s % 24]) / (hours + p)
        }
    }

    /// The chance they begin playing within `horizon` seconds after `now`, if offline now.
    pub fn chance(&self, now: i64, horizon: i64, offset: &dyn Fn(i64) -> i32) -> f64 {
        let mut sum = 0.0;
        let step = 900;
        let mut t = now;
        while t < now + horizon {
            let len = step.min(now + horizon - t);
            sum += self.rate(slot(t, offset)) * len as f64 / 3600.0;
            t += len;
        }
        1.0 - (-sum).exp()
    }

    /// The hour of the week (local) when they most often begin, and its share of their weighted starts.
    pub fn usual_start(&self) -> Option<(usize, f64)> {
        let total: f64 = self.starts.iter().sum();
        if total <= 0.0 {
            return None;
        }
        let (s, v) = self.starts.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        Some((s, v / total))
    }
}

/// How sure an answer can be, from what was seen of the friend: "little" under 14 days or 5 starts, "some" under 60 days or
/// 20 starts, else "much".
pub fn evidence(h: &Habit) -> &'static str {
    if h.days_seen < 14 || h.starts_seen < 5 {
        "little" // i18n: not shown (a key for the assistant)
    } else if h.days_seen < 60 || h.starts_seen < 20 {
        "some" // i18n: not shown (a key for the assistant)
    } else {
        "much" // i18n: not shown (a key for the assistant)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UTC: fn(i64) -> i32 = |_| 0;
    // A Monday 00:00 UTC (2026-12-07).
    const MONDAY: i64 = 1_795_996_800;

    fn iv(a: i64, b: i64) -> Interval {
        Interval::new(a, b)
    }

    /// Eight weeks of a friend who starts at 20:00 every evening, watched all the time.
    fn evenings(weeks: i64) -> (Vec<Interval>, Vec<Interval>, i64) {
        let start = MONDAY;
        let now = start + weeks * 7 * 86_400;
        let online: Vec<Interval> = (0..weeks * 7).map(|d| iv(start + d * 86_400 + 20 * 3600, start + d * 86_400 + 23 * 3600)).collect();
        (online, vec![iv(start, now)], now)
    }

    #[test]
    fn the_hour_of_the_week_is_local_and_starts_on_monday() {
        assert_eq!(slot(MONDAY, &UTC), 0);
        assert_eq!(slot(MONDAY + 86_400 * 6 + 23 * 3600, &UTC), 167);
        // Two hours ahead of UTC: Sunday 23:00 UTC is Monday 01:00 there.
        assert_eq!(slot(MONDAY - 3600, &|_| 7200), 1);
    }

    #[test]
    fn an_evening_habit_makes_the_evening_likely_and_the_morning_not() {
        let (online, observed, now) = evenings(8);
        let h = learn(&online, &observed, now, &UTC);
        assert_eq!(h.starts_seen, 56, "every evening began while watched");
        let evening = h.chance(now + 19 * 3600, 2 * 3600, &UTC);
        let morning = h.chance(now + 8 * 3600, 2 * 3600, &UTC);
        // Starts on the hour they begin: that hour has hardly any offline time, so its rate is drawn toward its prior
        // ([`Params::slot_prior_hours`]); the chance stays a likelihood, measured for calibration on real history.
        assert!(evening > 0.5, "{evening}");
        assert!(morning < 0.1, "{morning}");
        assert_eq!(evidence(&h), "some", "56 days seen: \"much\" takes 60");
        assert_eq!(h.usual_start().map(|u| u.0 % 24), Some(20));
    }

    #[test]
    fn nothing_seen_gives_a_small_chance_and_says_so() {
        let h = learn(&[], &[iv(MONDAY, MONDAY + 3 * 86_400)], MONDAY + 3 * 86_400, &UTC);
        let p = h.chance(MONDAY + 3 * 86_400, 2 * 3600, &UTC);
        assert!(p < 0.05, "{p}");
        assert_eq!(evidence(&h), "little");
        assert_eq!(h.usual_start(), None);
    }

    #[test]
    fn a_session_running_now_is_online_and_one_that_ended_is_the_last() {
        let (mut online, observed, now) = evenings(2);
        online.push(iv(now - 600, now));
        let h = learn(&online, &observed, now, &UTC);
        assert!(h.online_now);
        let (online, observed, now) = evenings(2);
        let h = learn(&online, &observed, now, &UTC);
        assert!(!h.online_now);
        assert_eq!(h.last_end, Some(now - 86_400 + 23 * 3600));
    }

    /// Batch 1214 review: a friend who starts at 19:10 on six days out of seven, asked at 18:52, came online within the
    /// hour six times out of seven; the first model said 21 % for such a friend (each weekday's 19:00 learnt alone, drawn
    /// toward the friend's overall rate, the offline hour before the start diluting it).
    #[test]
    fn a_friend_who_starts_at_the_same_hour_nearly_every_day_is_said_likely_then() {
        let start = MONDAY;
        let weeks = 10;
        let online: Vec<Interval> = (0..weeks * 7)
            .filter(|d| d % 7 != 3)
            .map(|d| iv(start + d * 86_400 + 19 * 3600 + 600, start + d * 86_400 + 21 * 3600 + 1800))
            .collect();
        let now = start + weeks * 7 * 86_400 + 18 * 3600 + 52 * 60;
        let observed = [iv(start, now)];
        let new = learn(&online, &observed, now, &UTC).chance(now, 3600, &UTC);
        let old = learn_with(&online, &observed, now, &UTC, Params::OLD).chance(now, 3600, &UTC);
        assert!(new >= 0.6, "said {new:.2} where 6 in 7 came");
        assert!(old < 0.4, "the first model: {old:.2}");
        // And not at another hour of the same days.
        let noon = learn(&online, &observed, now, &UTC).chance(now - 7 * 3600, 3600, &UTC);
        assert!(noon < 0.05, "{noon}");
    }

    #[test]
    fn older_weeks_count_less_than_recent_ones() {
        // Four weeks of mornings long ago, four weeks of evenings lately.
        let start = MONDAY;
        let mut online: Vec<Interval> = (0..28).map(|d| iv(start + d * 86_400 + 8 * 3600, start + d * 86_400 + 9 * 3600)).collect();
        online.extend((56..84).map(|d| iv(start + d * 86_400 + 20 * 3600, start + d * 86_400 + 21 * 3600)));
        let now = start + 84 * 86_400;
        let h = learn(&online, &[iv(start, now)], now, &UTC);
        let evening = h.chance(now + 19 * 3600, 2 * 3600, &UTC);
        let morning = h.chance(now + 7 * 3600, 2 * 3600, &UTC);
        assert!(evening > morning, "{evening} > {morning}");
    }
}
