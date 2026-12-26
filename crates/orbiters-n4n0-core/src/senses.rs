//! What a flow can feel (batch 1239): VRChat running slowly or standing still, a slow or silent connection, a pose of the avatar, a word
//! the person says. A [`Feel`] is what a flow waits for or checks; [`Senses`] is given what was measured and says when one comes to be so.
//!
//! Nothing here measures, listens or reads a clock: the tray service does, only while a flow wants it ([`Senses::needs`]), and hands over
//! each second. Times are milliseconds of a clock that only goes forward.
//!
//! One [`Feel`] is felt once as it comes to be so, and again only after it clearly ended ([`margin`]). What is not measured is not known, and
//! nothing is felt by it: a world loading and the moments after it, VRChat minimised, the headset taken off, a connection that never answered.
//!
//! Ping: VRChat's own number is the way to its room's server. Its log names neither that server nor its ping, and its anti-cheat is not to be
//! touched, so it is not to be had. What is measured is the way from this computer to VRChat's nearest address, and it is called "my connection".

use crate::flows::{lasts, marked, plain_name};
use orbiters_i18n::{tr, tr_n};
use phrases::{known_script, words, LETTERS_MOST, WAYS_MOST};
use poses::{Pose, Poses, Stance};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub mod phrases;
pub mod poses;
#[cfg(test)]
mod tests;

/// What is measured all along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// VRChat's frames a second: its own, never those the headset fills in.
    Frames,
    /// Milliseconds to VRChat's nearest address and back.
    Ping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Under,
    Over,
}

/// What a flow starts by, or checks.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "feel", rename_all = "snake_case")]
pub enum Feel {
    /// On that side of `limit` over `seconds` together: the frames of all of them, or the usual echo among them.
    Level { of: Measure, side: Side, limit: u32, seconds: u16 },
    /// VRChat showed no new frame for at least `ms`.
    Hitch { ms: u32 },
    /// The connection answered nothing for `seconds`, having answered before.
    Stall { seconds: u16 },
    /// VRChat lost its connection to the instance, as its log says.
    Dropped,
    /// The avatar is in this pose.
    Pose { pose: Pose },
    /// The person says one of these, into their own microphone.
    Said {
        phrases: Vec<String>,
        /// While they are muted in VRChat too.
        while_muted: bool,
        /// With VRChat closed too.
        #[serde(default)]
        without_vrchat: bool,
    },
}

/// What came to be so. `value`: frames a second or milliseconds, for a text's blank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Felt {
    pub feel: Feel,
    pub value: Option<i64>,
}

pub const FRAMES_MOST: u32 = 240;
pub const PING_MOST: u32 = 5_000;
pub const SECONDS_LEAST: u16 = 3;
pub const SECONDS_MOST: u16 = 300;
pub const HITCH_LEAST: u32 = 200;
pub const HITCH_MOST: u32 = 60_000;

/// How long after arriving in a world its frames are still those of the arrival: everyone's avatar comes then.
pub const SETTLE_MS: i64 = 10_000;
/// A standstill is told this much later: VRChat stands still as it leaves a world too, and its log says so just after.
pub const GRACE_MS: i64 = 1_500;
/// Two standstills closer than this are one.
const CALM_MS: i64 = 3_000;
/// A measure older than this says nothing of now.
const STALE_MS: i64 = 5_000;
/// Echoes further apart than this have a time between them that nobody followed (the computer slept).
const ASIDE_MS: i64 = 10_000;
/// How often an echo is sent, and how often while a flow waits for less than [`SOON_S`].
pub const ECHO_MS: u32 = 2_000;
pub const ECHO_SOON_MS: u32 = 1_000;
const SOON_S: u16 = 10;

impl Feel {
    /// What the page offers first. Under 15 for 10 s: many run at 20 to 40 all evening, in the headset above all, and that is no trouble.
    pub const LOW: Feel = Feel::Level { of: Measure::Frames, side: Side::Under, limit: 15, seconds: 10 };
    pub const SLOW: Feel = Feel::Level { of: Measure::Ping, side: Side::Over, limit: 150, seconds: 10 };
    /// At 15 frames a second one lasts 67 ms, and an avatar that comes in costs a few hundred: a second is felt at any rate.
    pub const LAG: Feel = Feel::Hitch { ms: 1_000 };
    pub const SILENT: Feel = Feel::Stall { seconds: 5 };

    /// Whether it lasts, so that it can be checked too. The others only happen.
    pub fn lasts(&self) -> bool {
        matches!(self, Feel::Level { .. } | Feel::Stall { .. } | Feel::Pose { .. })
    }

    /// Why it cannot be kept as it is.
    pub fn problem(&self) -> Option<&'static str> {
        match self {
            Feel::Level { of, limit, seconds, .. } => {
                let most = if *of == Measure::Frames { FRAMES_MOST } else { PING_MOST };
                if *limit == 0 || *limit > most {
                    return Some(tr("Choose a number"));
                }
                (!(SECONDS_LEAST..=SECONDS_MOST).contains(seconds)).then(|| tr("Choose for how long"))
            }
            Feel::Hitch { ms } => (!(HITCH_LEAST..=HITCH_MOST).contains(ms)).then(|| tr("Choose for how long")),
            Feel::Stall { seconds } => (!(SECONDS_LEAST..=SECONDS_MOST).contains(seconds)).then(|| tr("Choose for how long")),
            Feel::Dropped => None,
            Feel::Pose { pose } => pose.problem(),
            Feel::Said { phrases, .. } => {
                let said = || phrases.iter().filter(|p| !p.trim().is_empty());
                if said().next().is_none() || said().any(|p| known_script(p) && words(p).is_empty()) {
                    Some(tr("Write what you will say"))
                } else if said().any(|p| !known_script(p)) {
                    Some(tr("N4N0's ears do not know Japanese, Korean or Chinese yet"))
                } else if phrases.len() > WAYS_MOST || said().any(|p| p.chars().count() > LETTERS_MOST) {
                    Some(tr("Choose something shorter to say"))
                } else {
                    None
                }
            }
        }
    }

    /// "When VRChat runs under [15 frames a second] for [10 s]", its values marked.
    pub fn says(&self) -> String {
        match self {
            Feel::Level { of, side, limit, seconds } => {
                let (limit, time) = (marked(&of.number(*limit)), marked(&lasts(u32::from(*seconds))));
                match (of, side) {
                    (Measure::Frames, Side::Under) => tr!("When VRChat runs under {number} for {time}", number = limit, time = time),
                    (Measure::Frames, Side::Over) => tr!("When VRChat runs over {number} for {time}", number = limit, time = time),
                    (Measure::Ping, Side::Under) => tr!("When my connection's ping is under {number} for {time}", number = limit, time = time),
                    (Measure::Ping, Side::Over) => tr!("When my connection's ping is over {number} for {time}", number = limit, time = time),
                }
            }
            Feel::Hitch { ms } => tr!("When VRChat freezes for {time}", time = marked(&short(*ms))),
            Feel::Stall { seconds } => tr!("When my connection stops answering for {time}", time = marked(&lasts(u32::from(*seconds)))),
            Feel::Dropped => tr("When VRChat loses its connection").into(),
            Feel::Pose { pose } => pose.says(),
            Feel::Said { phrases, .. } => {
                let mut said = phrases.iter().map(|p| p.trim()).filter(|p| !p.is_empty());
                let first = marked(said.next().unwrap_or("…"));
                match said.count() {
                    0 => tr!("When I say “{phrase}”", phrase = first),
                    more => tr_n("When I say “{phrase}” or {count} other", "When I say “{phrase}” or {count} others", more as u64).replace("{phrase}", &first),
                }
            }
        }
    }

    /// "my connection's ping is over [150 ms]", as a check says it; empty for what only happens.
    pub fn checks(&self) -> String {
        match self {
            Feel::Level { of, side, limit, .. } => {
                let limit = marked(&of.number(*limit));
                match (of, side) {
                    (Measure::Frames, Side::Under) => tr!("VRChat runs under {number}", number = limit),
                    (Measure::Frames, Side::Over) => tr!("VRChat runs over {number}", number = limit),
                    (Measure::Ping, Side::Under) => tr!("my connection's ping is under {number}", number = limit),
                    (Measure::Ping, Side::Over) => tr!("my connection's ping is over {number}", number = limit),
                }
            }
            Feel::Stall { .. } => tr("my connection does not answer").into(),
            Feel::Pose { pose } => pose.checks(),
            _ => String::new(),
        }
    }

    /// The same said of its not being so; of a number, that is its other side.
    pub fn checks_not(&self) -> String {
        match self {
            Feel::Level { of, side, limit, seconds } => {
                let side = if *side == Side::Under { Side::Over } else { Side::Under };
                Feel::Level { of: *of, side, limit: *limit, seconds: *seconds }.checks()
            }
            Feel::Stall { .. } => tr("my connection answers").into(),
            Feel::Pose { pose } => pose.checks_not(),
            _ => String::new(),
        }
    }
}

impl Measure {
    /// "20 frames a second", "150 ms".
    pub fn number(self, n: u32) -> String {
        match self {
            Measure::Frames => tr_n("{count} frame a second", "{count} frames a second", u64::from(n)),
            Measure::Ping => tr!("{count} ms", count = n),
        }
    }
}

/// "0.5 s", "2 s".
pub fn short(ms: u32) -> String {
    if ms % 1_000 == 0 {
        return lasts(ms / 1_000);
    }
    let tenths = (ms + 50) / 100;
    tr!("{count} s", count = format!("{}.{}", tenths / 10, tenths % 10))
}


/// How far back over its limit something goes before it can be felt again.
pub fn margin(of: Measure, limit: u32) -> f64 {
    let least = if of == Measure::Frames { 1.0 } else { 5.0 };
    (f64::from(limit) / 10.0).max(least)
}

/// VRChat's frames over about a second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Second {
    pub span_ms: u32,
    pub frames: u32,
    /// The longest time without a new one that ended in it, or goes on.
    pub longest_ms: u32,
}

/// What must be measured for the flows that are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    pub frames: bool,
    /// An echo every so many milliseconds.
    pub echo_ms: Option<u32>,
    /// The avatar's pose, and the parameters that say it.
    pub pose: bool,
}

#[derive(Debug)]
struct Watch {
    feel: Feel,
    /// It is so now, and was felt.
    held: bool,
}

/// What was measured of late, and what of it was felt.
#[derive(Debug, Default)]
pub struct Senses {
    watches: Vec<Watch>,
    seconds: VecDeque<(i64, Second)>,
    /// Each echo: how long it took, none: it never came.
    echoes: VecDeque<(i64, Option<u32>)>,
    /// When the connection last answered; none: not yet, and its silence says nothing.
    answered: Option<i64>,
    /// VRChat's frames say nothing now: it loads a world, or nobody sees it.
    aside: bool,
    /// Nor before this moment.
    settles: i64,
    /// Standstills not told yet: since when, how long, and what they are for.
    frozen: Vec<(i64, u32, Feel)>,
    /// When each [`Feel::Hitch`] last was so.
    froze: Vec<(Feel, i64)>,
    poses: Poses,
}

impl Senses {
    /// What the flows that are on wait for and check. What is known of one that stays is kept.
    pub fn want(&mut self, feels: impl IntoIterator<Item = Feel>) {
        let mut was = std::mem::take(&mut self.watches);
        for feel in feels {
            if self.watches.iter().any(|w| w.feel == feel) {
                continue;
            }
            let kept = was.iter().position(|w| w.feel == feel).map(|i| was.swap_remove(i));
            self.watches.push(kept.unwrap_or(Watch { feel, held: false }));
        }
        self.poses.want(self.watches.iter().filter_map(|w| match &w.feel { Feel::Pose { pose } => Some(pose), _ => None }));
        let needs = self.needs();
        if !needs.frames {
            self.seconds = VecDeque::new();
        }
        if needs.echo_ms.is_none() {
            (self.echoes, self.answered) = (VecDeque::new(), None);
        }
        let watches = &self.watches;
        self.frozen.retain(|(.., f)| watches.iter().any(|w| w.feel == *f));
        self.froze.retain(|(f, _)| watches.iter().any(|w| w.feel == *f));
    }

    pub fn needs(&self) -> Needs {
        let feels = || self.watches.iter().map(|w| &w.feel);
        let echo = |f: &Feel| match f {
            Feel::Level { of: Measure::Ping, seconds, .. } => Some(if *seconds < SOON_S { ECHO_SOON_MS } else { ECHO_MS }),
            Feel::Stall { .. } => Some(ECHO_SOON_MS),
            _ => None,
        };
        Needs { frames: feels().any(|f| matches!(f, Feel::Level { of: Measure::Frames, .. } | Feel::Hitch { .. })), echo_ms: feels().filter_map(echo).min(), pose: self.poses.wanted() }
    }

    /// The longest a flow looks back at `of` (ms).
    fn back(&self, of: Measure) -> i64 {
        self.watches.iter().filter_map(|w| match w.feel { Feel::Level { of: o, seconds, .. } if o == of => Some(i64::from(seconds) * 1_000), _ => None }).max().unwrap_or(0) + STALE_MS
    }

    /// VRChat's frames say nothing while `aside`, nor for [`SETTLE_MS`] after: a world loads, the headset is off or VRChat is closed.
    pub fn aside(&mut self, now: i64, aside: bool) {
        if aside {
            self.forget_frames();
        } else if self.aside {
            self.settles = now + SETTLE_MS;
        }
        self.aside = aside;
    }

    fn forget_frames(&mut self) {
        self.seconds.clear();
        self.frozen.clear();
        self.watches.iter_mut().filter(|w| matches!(w.feel, Feel::Level { of: Measure::Frames, .. })).for_each(|w| w.held = false);
    }

    /// VRChat's last second.
    pub fn second(&mut self, now: i64, second: Second) -> Vec<Felt> {
        if self.aside || now < self.settles || second.span_ms == 0 {
            return Vec::new();
        }
        if self.seconds.back().is_some_and(|(at, _)| now - at > STALE_MS) {
            self.forget_frames();
        }
        self.seconds.push_back((now, second));
        let back = self.back(Measure::Frames);
        while self.seconds.front().is_some_and(|(at, _)| now - at > back) {
            self.seconds.pop_front();
        }
        for w in &self.watches {
            let Feel::Hitch { ms } = w.feel else { continue };
            if second.longest_ms < ms {
                continue;
            }
            match self.froze.iter_mut().find(|(f, _)| *f == w.feel) {
                Some((_, last)) if now - *last < CALM_MS => *last = now,
                Some((_, last)) => {
                    *last = now;
                    self.frozen.push((now, second.longest_ms, w.feel.clone()));
                }
                None => {
                    self.froze.push((w.feel.clone(), now));
                    self.frozen.push((now, second.longest_ms, w.feel.clone()));
                }
            }
            // One that goes on is as long as it became.
            if let Some(open) = self.frozen.iter_mut().find(|(.., f)| *f == w.feel) {
                open.1 = open.1.max(second.longest_ms);
            }
        }
        let mut felt = self.levels(now, Measure::Frames);
        felt.extend(self.due(now));
        felt
    }

    /// The standstills to tell now, and when to ask again for the next one.
    pub fn due(&mut self, now: i64) -> Vec<Felt> {
        let (due, still) = std::mem::take(&mut self.frozen).into_iter().partition::<Vec<_>, _>(|(at, ..)| now - at >= GRACE_MS);
        self.frozen = still;
        due.into_iter().map(|(_, ms, feel)| Felt { feel, value: Some(i64::from(ms)) }).collect()
    }

    /// An echo came back after `took` ms, or never.
    pub fn echo(&mut self, now: i64, took: Option<u32>) -> Vec<Felt> {
        if self.echoes.back().is_some_and(|(at, _)| now - at > ASIDE_MS) {
            self.echo_stopped();
        }
        if took.is_some() && self.answered.is_none() {
            // What went before the first answer was not slow: nobody knows what it was.
            self.echoes.clear();
        }
        self.echoes.push_back((now, took));
        let back = self.back(Measure::Ping);
        while self.echoes.front().is_some_and(|(at, _)| now - at > back) {
            self.echoes.pop_front();
        }
        if took.is_some() {
            self.answered = Some(now);
        }
        let mut felt = Vec::new();
        let Some(answered) = self.answered else { return felt };
        for w in self.watches.iter_mut() {
            let Feel::Stall { seconds } = w.feel else { continue };
            let silent = now - answered >= i64::from(seconds) * 1_000;
            if silent && !w.held {
                felt.push(Felt { feel: w.feel.clone(), value: Some(now - answered) });
            }
            w.held = silent;
        }
        felt.extend(self.levels(now, Measure::Ping));
        felt
    }

    /// No echo is sent any more (VRChat closed): what comes next starts afresh.
    pub fn echo_stopped(&mut self) {
        (self.echoes, self.answered) = (VecDeque::new(), None);
        self.watches.iter_mut().filter(|w| matches!(w.feel, Feel::Stall { .. } | Feel::Level { of: Measure::Ping, .. })).for_each(|w| w.held = false);
    }

    /// VRChat's log says that it lost its connection.
    pub fn dropped(&self) -> Vec<Felt> {
        self.watches.iter().filter(|w| w.feel == Feel::Dropped).map(|w| Felt { feel: w.feel.clone(), value: None }).collect()
    }

    /// The phrases to listen for now; none: the microphone is not to be open for them.
    pub fn phrases(&self, playing: bool, muted: bool) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for w in &self.watches {
            let Feel::Said { phrases, while_muted, without_vrchat } = &w.feel else { continue };
            if (playing || *without_vrchat) && (!(playing && muted) || *while_muted) {
                for p in phrases.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
                    if !all.iter().any(|a| a == p) {
                        all.push(p.to_string());
                    }
                }
            }
        }
        all
    }

    /// These were said in one breath: what waits for any of them, once each.
    pub fn heard(&self, said: &[String], playing: bool, muted: bool) -> Vec<Felt> {
        let waits = |feel: &Feel| match feel {
            Feel::Said { phrases, while_muted, without_vrchat } => {
                (playing || *without_vrchat) && (!(playing && muted) || *while_muted) && phrases.iter().any(|p| said.iter().any(|s| s == p.trim()))
            }
            _ => false,
        };
        self.watches.iter().filter(|w| waits(&w.feel)).map(|w| Felt { feel: w.feel.clone(), value: None }).collect()
    }

    /// Whether a pose N4N0 was shown is said by the avatar's parameter `name`.
    pub fn listens_to(&self, name: &str) -> bool {
        self.poses.listens_to(plain_name(name))
    }

    /// The avatar's parameter `name` is now `to` (thousandths).
    pub fn said(&mut self, now: i64, name: &str, to: i64) -> Vec<Felt> {
        self.poses.said(now, plain_name(name), to)
    }

    /// The pose of its menu the avatar is in now.
    pub fn stance(&mut self, now: i64, stance: Stance) -> Vec<Felt> {
        self.poses.stance(now, stance)
    }

    /// Another avatar, or the same one again.
    pub fn avatar_loads(&mut self, now: i64) {
        self.poses.loads(now);
    }

    /// The poses held long enough by now, and when to look again (ms from now).
    pub fn poses_due(&mut self, now: i64) -> (Vec<Felt>, Option<i64>) {
        (self.poses.look(now), self.poses.next(now))
    }

    /// `of` over the last `seconds`; none: not measured over all of them.
    fn over(&self, now: i64, of: Measure, seconds: u16) -> Option<f64> {
        let window = i64::from(seconds) * 1_000;
        match of {
            Measure::Frames => {
                let recent = || self.seconds.iter().rev().scan(0i64, |span, (at, s)| {
                    // As many whole seconds as fill the window, the newest first.
                    let take = *span < window && now - at <= window + STALE_MS;
                    *span += i64::from(s.span_ms);
                    take.then_some(s)
                });
                let (span, frames) = recent().fold((0u64, 0u64), |(span, frames), s| (span + u64::from(s.span_ms), frames + u64::from(s.frames)));
                (span as i64 >= window * 9 / 10).then(|| frames as f64 * 1_000.0 / span as f64)
            }
            Measure::Ping => {
                self.answered?;
                let since = self.echoes.front()?.0;
                if now - since < window * 9 / 10 {
                    return None;
                }
                // One that never came took longer than any other.
                let mut took: Vec<u32> = self.echoes.iter().filter(|(at, _)| now - at <= window).map(|(_, t)| t.unwrap_or(u32::MAX)).collect();
                took.sort_unstable();
                Some(f64::from(*took.get(took.len() / 2)?))
            }
        }
    }

    fn levels(&mut self, now: i64, measure: Measure) -> Vec<Felt> {
        let mut felt = Vec::new();
        for i in 0..self.watches.len() {
            let Feel::Level { of, side, limit, seconds } = self.watches[i].feel else { continue };
            if of != measure {
                continue;
            }
            let Some(value) = self.over(now, of, seconds) else { continue };
            let (limit, margin) = (f64::from(limit), margin(of, limit));
            let w = &mut self.watches[i];
            let is = match (side, w.held) {
                (Side::Under, false) => value < limit,
                (Side::Under, true) => value < limit + margin,
                (Side::Over, false) => value > limit,
                (Side::Over, true) => value > (limit - margin).max(0.0),
            };
            if is && !w.held {
                felt.push(Felt { feel: w.feel.clone(), value: (value < f64::from(u32::MAX)).then_some(value.round() as i64) });
            }
            w.held = is;
        }
        felt
    }

    /// Whether `feel`, one of those wanted, is so now; none: not known.
    pub fn now(&self, now: i64, feel: &Feel) -> Option<bool> {
        let fresh = |at: Option<i64>| at.is_some_and(|at| now - at <= STALE_MS);
        let held = self.watches.iter().find(|w| w.feel == *feel)?.held;
        match feel {
            Feel::Level { of: Measure::Frames, seconds, .. } => {
                (fresh(self.seconds.back().map(|s| s.0)) && !self.aside).then_some(())?;
                self.over(now, Measure::Frames, *seconds).map(|_| held)
            }
            Feel::Level { of: Measure::Ping, seconds, .. } => {
                fresh(self.echoes.back().map(|s| s.0)).then_some(())?;
                self.over(now, Measure::Ping, *seconds).map(|_| held)
            }
            Feel::Pose { pose } => self.poses.now(pose),
            Feel::Stall { .. } => (fresh(self.echoes.back().map(|s| s.0)) && self.answered.is_some()).then_some(held),
            _ => None,
        }
    }

    /// VRChat's frames a second and the ping now, for the page: over the last few seconds.
    pub fn shown(&self, now: i64) -> (Option<u32>, Option<u32>) {
        let frames = (!self.aside).then(|| self.over(now, Measure::Frames, SECONDS_LEAST)).flatten().map(|v| v.round() as u32);
        let ping = self.echoes.iter().rev().take(3).filter(|(at, _)| now - at <= STALE_MS).filter_map(|(_, t)| *t).min();
        (frames.filter(|_| self.seconds.back().is_some_and(|(at, _)| now - at <= STALE_MS)), ping)
    }
}

/// Makes [`Second`]s of the moments VRChat's frames came (seconds, any clock that goes forward), wherever they are read from.
#[derive(Debug, Default)]
pub struct Meter {
    since: Option<f64>,
    last: Option<f64>,
    frames: u32,
    longest: f64,
}

impl Meter {
    /// A frame came at `at`.
    pub fn frame(&mut self, at: f64) {
        match self.last {
            Some(last) if at <= last => return,
            Some(last) => {
                self.longest = self.longest.max(at - last);
                self.frames += 1;
            }
            None => self.since = Some(at),
        }
        self.last = Some(at);
    }

    /// `count` frames came since the last look, by `at`: where only their number can be read.
    pub fn frames(&mut self, at: f64, count: u32) {
        if count > 0 {
            let counting = self.last.is_some();
            self.frame(at);
            self.frames += if counting { count - 1 } else { 0 };
        }
    }

    /// Nothing is read any more, or what comes next has nothing to do with what came before.
    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// The second that ended, at `now` on the frames' clock; none before one is over.
    pub fn take(&mut self, now: f64) -> Option<Second> {
        let (since, last) = (self.since?, self.last?);
        // While it stands still the seconds go on: from the last one's end to now. Less than a second may only be how often frames are read.
        let open = Some(now - last).filter(|s| *s > 1.0);
        let end = if open.is_some() { now } else { last };
        if end - since < 1.0 {
            return None;
        }
        let ms = |s: f64| (s * 1_000.0).round().clamp(0.0, 1e9) as u32;
        let second = Second { span_ms: ms(end - since), frames: self.frames, longest_ms: ms(self.longest.max(open.unwrap_or(0.0))) };
        (self.since, self.frames, self.longest) = (Some(end), 0, 0.0);
        Some(second)
    }
}
