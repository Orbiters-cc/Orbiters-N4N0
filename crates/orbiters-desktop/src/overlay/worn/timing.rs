//! Where the time of the avatar's pictures goes, for the log: how each part of a turn is spread, of the whole session and of its worst ten seconds.
//! No line a picture: a few additions, and one line at the end and every ten minutes. Numbers alone.
use super::wardrobe;
use crate::overlay::worlds::render;
use orbiters_core::app_log::Plain;
use orbiters_openvr::session::{For, Took};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// A part of a turn, or what it is measured by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Of {
    /// All of it, from its poses to SteamVR having the picture.
    Turn,
    /// How long the thread asked to sleep, and how much later it was woken.
    Asleep,
    Woken,
    /// How long after the headset's vsync it began.
    Phase,
    /// From one turn's end until the thread sleeps for the next: what is asked of it, another avatar put on.
    Between,
    Pose,
    Record,
    /// From its commands being sent to the card beginning with them; what the card was at them; and from being sent to done as this thread had it.
    Queued,
    Drew,
    Card,
    Hand,
    /// In SteamVR's calls, all of a turn's together.
    Steam,
}
const PARTS: usize = 12;

const STEPS: usize = 64;
/// The first step ends there, seconds, and each is a quarter of a doubling: up to half a second.
const LEAST: f64 = 1e-5;
const WINDOW: Duration = Duration::from_secs(10);
/// A line for what goes on for longer than this.
const SAID_EVERY: Duration = Duration::from_secs(600);

/// How one thing is spread, seconds: by steps, so that it takes nothing to keep.
#[derive(Clone, Debug)]
pub struct Spread {
    steps: [u32; STEPS],
    count: u32,
    most: f64,
}

impl Default for Spread {
    fn default() -> Self {
        Self { steps: [0; STEPS], count: 0, most: 0.0 }
    }
}

impl Spread {
    pub fn add(&mut self, seconds: f64) {
        let k = if seconds > LEAST { ((seconds / LEAST).log2() * 4.0) as usize + 1 } else { 0 };
        self.steps[k.min(STEPS - 1)] += 1;
        self.count += 1;
        self.most = self.most.max(seconds);
    }

    fn join(&mut self, other: &Self) {
        self.steps.iter_mut().zip(other.steps).for_each(|(a, b)| *a += b);
        self.count += other.count;
        self.most = self.most.max(other.most);
    }

    /// What `part` (0 to 1) of them are no longer than, to a tenth of itself.
    pub fn within(&self, part: f64) -> f64 {
        let (mut left, want) = (f64::from(self.count) * part, |k: usize| LEAST * 2f64.powf((k as f64 - 0.5) / 4.0));
        for (k, n) in self.steps.iter().enumerate() {
            left -= f64::from(*n);
            if left <= 0.0 && *n > 0 {
                return if k == 0 { 0.0 } else { want(k).min(self.most) };
            }
        }
        self.most
    }

    fn said(&self) -> Said {
        Said([self.within(0.5), self.within(0.95), self.most].map(|s| (s * 1e5).round() / 100.0))
    }
}

/// Milliseconds: usually, 19 of 20 within, at most.
struct Said([f64; 3]);

impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [usual, most, worst] = self.0;
        write!(f, "{usual}/{most}/{worst}")
    }
}
impl Plain for Said {
    fn plain(&self) -> String {
        self.to_string()
    }
}

#[derive(Clone, Debug, Default)]
struct Set {
    parts: [Spread; PARTS],
    pictures: u32,
    /// The headset's frames that had no picture for being too late; how many of them while an avatar was made ready, and while this process's work
    /// was behind everyone's on the card ([`render::behind`]).
    late: u32,
    beside: u32,
    behind: u32,
    /// How often the last picture was taken along while the card was busy, and how many pictures were given up.
    along: u32,
    given_up: u32,
    /// Long calls into SteamVR by who else was in it, and waiting for its session, seconds.
    calls: [f64; For::ALL.len()],
    waited: f64,
}

impl Set {
    fn join(&mut self, o: &Self) {
        self.parts.iter_mut().zip(&o.parts).for_each(|(a, b)| a.join(b));
        self.calls.iter_mut().zip(o.calls).for_each(|(a, b)| *a += b);
        self.waited += o.waited;
        for (a, b) in [(&mut self.pictures, o.pictures), (&mut self.late, o.late), (&mut self.beside, o.beside), (&mut self.behind, o.behind), (&mut self.along, o.along), (&mut self.given_up, o.given_up)] {
            *a += b;
        }
    }
}

#[derive(Default)]
pub struct Timing {
    /// Since it was said last, but for the ten seconds going on.
    all: Set,
    now: Set,
    /// The ten seconds with the most late ones, and when they began.
    worst: Option<(Instant, Set)>,
    first: Option<Instant>,
    said: Option<Instant>,
    window: Option<Instant>,
}

impl Timing {
    pub fn add(&mut self, what: Of, seconds: f64) {
        self.now.parts[what as usize].add(seconds);
    }

    pub fn late(&mut self, frames: u32) {
        self.now.late += frames;
        self.now.beside += if wardrobe::AT_WORK.load(Ordering::Relaxed) { frames } else { 0 };
        self.now.behind += if render::behind() { frames } else { 0 };
    }

    pub fn steam(&mut self, took: &Took) {
        self.add(Of::Steam, took.inside);
        self.now.waited += took.waited;
        self.now.calls.iter_mut().zip(took.beside).for_each(|(a, b)| *a += b);
    }

    pub fn along(&mut self) {
        self.now.along += 1;
    }

    pub fn gave_up(&mut self) {
        self.now.given_up += 1;
    }

    /// One more is SteamVR's.
    pub fn picture(&mut self, now: Instant) {
        self.now.pictures += 1;
        let (first, window) = (*self.first.get_or_insert(now), *self.window.get_or_insert(now));
        if now.duration_since(window) >= WINDOW {
            self.close(now);
        }
        if now.duration_since(self.said.unwrap_or(first)) >= SAID_EVERY {
            self.log(now);
        }
    }

    fn close(&mut self, now: Instant) {
        let (set, from) = (std::mem::take(&mut self.now), self.window.replace(now).unwrap_or(now));
        self.all.join(&set);
        if self.worst.as_ref().is_none_or(|(_, w)| set.late > w.late) {
            self.worst = Some((from, set));
        }
    }

    /// Since it was said last.
    pub fn log(&mut self, now: Instant) {
        self.close(now);
        let (all, worst) = (std::mem::take(&mut self.all), self.worst.take());
        let first = self.first.unwrap_or(now);
        let since = self.said.replace(now).unwrap_or(first);
        if all.pictures == 0 {
            return;
        }
        let ms = |s: f64| (s * 1000.0).round();
        let of = |set: &Set, what: Of| set.parts[what as usize].said();
        log_info!(
            "worn avatar, its time over {seconds} s, ms (usual/19 of 20/most): turn {turn}; asked to sleep {asleep}, woken later {woken}, begun after the vsync {phase}, between turns {between}; pose {pose}, recording {record}; sent until the card began {queued}, the card at it {drew}, sent until done {card}; handing over {hand}; in SteamVR {steam}, {waited} waiting for its session, long calls beside another's for poses {in_poses}, overlays {in_overlays}, buttons {in_buttons}; {late} frames late, {beside} while an avatar was made ready, {behind} while this process was last on the card; {along} times the last picture was taken along, {given_up} given up", // i18n: not shown (the log)
            seconds = now.duration_since(since).as_secs(),
            turn = of(&all, Of::Turn),
            asleep = of(&all, Of::Asleep),
            woken = of(&all, Of::Woken),
            phase = of(&all, Of::Phase),
            between = of(&all, Of::Between),
            pose = of(&all, Of::Pose),
            record = of(&all, Of::Record),
            queued = of(&all, Of::Queued),
            drew = of(&all, Of::Drew),
            card = of(&all, Of::Card),
            hand = of(&all, Of::Hand),
            steam = of(&all, Of::Steam),
            waited = ms(all.waited),
            in_poses = ms(all.calls[For::Poses as usize]),
            in_overlays = ms(all.calls[For::Overlays as usize]),
            in_buttons = ms(all.calls[For::Buttons as usize]),
            late = all.late,
            beside = all.beside,
            behind = all.behind,
            along = all.along,
            given_up = all.given_up
        );
        let Some((from, w)) = worst.filter(|(_, w)| w.late > 0) else { return };
        log_info!(
            "worn avatar, its worst ten seconds, {at} s after the first: {pictures} pictures, {late} frames late; turn {turn}, woken later {woken}, begun after the vsync {phase}, between turns {between}, pose {pose}, recording {record}, sent until the card began {queued}, the card at it {drew}, sent until done {card}, handing over {hand}, in SteamVR {steam}", // i18n: not shown (the log)
            at = from.duration_since(first).as_secs(),
            pictures = w.pictures,
            late = w.late,
            turn = of(&w, Of::Turn),
            woken = of(&w, Of::Woken),
            phase = of(&w, Of::Phase),
            between = of(&w, Of::Between),
            pose = of(&w, Of::Pose),
            record = of(&w, Of::Record),
            queued = of(&w, Of::Queued),
            drew = of(&w, Of::Drew),
            card = of(&w, Of::Card),
            hand = of(&w, Of::Hand),
            steam = of(&w, Of::Steam)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spread_says_the_usual_the_nearly_all_and_the_most() {
        let mut s = Spread::default();
        assert_eq!(s.within(0.5), 0.0);
        for k in 0..1000 {
            s.add(if k % 10 == 0 { 0.030 } else { 0.004 });
        }
        s.add(0.345);
        let near = |a: f64, b: f64| (a / b - 1.0).abs() < 0.1;
        assert!(near(s.within(0.5), 0.004) && near(s.within(0.95), 0.030) && s.most == 0.345, "{} {}", s.within(0.5), s.within(0.95));
        // Nothing, and more than there are steps for.
        let mut s = Spread::default();
        s.add(0.0);
        assert_eq!((s.within(0.95), s.most), (0.0, 0.0));
        s.add(3.0);
        assert!(s.within(1.0) <= 3.0 && s.most == 3.0);
    }

    /// The worst ten seconds are the ones with the most late, and what was said is not said again.
    #[test]
    fn the_worst_ten_seconds_are_kept() {
        let (mut t, start) = (Timing::default(), Instant::now());
        let at = |s: f64| start + Duration::from_secs_f64(s);
        for k in 0..400 {
            let s = f64::from(k) * 0.1;
            t.add(Of::Card, if (15.0..18.0).contains(&s) { 0.05 } else { 0.002 });
            t.late(u32::from((15.0..18.0).contains(&s)));
            t.picture(at(s));
        }
        let (from, w) = t.worst.as_ref().unwrap();
        assert!(from.duration_since(start).as_secs() == 10 && w.late == 30 && w.parts[Of::Card as usize].most == 0.05);
        t.log(at(40.0));
        assert!(t.all.pictures == 0 && t.now.pictures == 0 && t.worst.is_none());
    }
}
