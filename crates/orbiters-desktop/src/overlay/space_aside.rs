//! What another calibrator's driver adds to the trackers, held aside while N4N0's line-up is on (batch 1235).
//!
//! Its driver moves each pose after ours did, so what SteamVR shows is `theirs · ours · seen`. Both ends are known: what our
//! driver saw and where SteamVR has the device now. At moments a device is still, however late one of the two is, what is
//! between is theirs alone, and its inverse goes over ours. Nothing of the other program is asked or changed.

use orbiters_smooth::calibrate::{angle, length, Rigid};
use std::collections::VecDeque;

/// A device by both ends, at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Both {
    /// Where SteamVR has it, without the headset's walk.
    pub shown: Rigid,
    /// Where our driver sent it.
    pub sent: Rigid,
    /// Metres and radians a second.
    pub speed: f64,
    pub spin: f64,
}

const WINDOW: f64 = 1.5;
const LEAST: usize = 8;
const MOST: usize = 48;
/// Slower than this, the two ends' few hundredths of a second apart are millimetres.
const STILL: (f64, f64) = (0.06, 0.12);
/// Moments that say different things say nothing.
const AGREE: f64 = 0.012;
/// Less than this apart is the measure's own noise.
const SAME: f64 = 0.01;
/// Another one this often: it is being measured anew all the time.
const CHANGES: (usize, f64) = (3, 40.0);

#[derive(Default)]
pub struct Aside {
    lately: VecDeque<(f64, Rigid, [f64; 3])>,
    is: Option<Rigid>,
    /// Since when it is that, and when it was last measured to be.
    since: f64,
    seen: f64,
    changed: VecDeque<f64>,
    /// What we send changed: what is shown follows a moment later.
    settle: f64,
}

/// How far apart two are, there where a device is.
fn apart(a: &Rigid, b: &Rigid, at: [f64; 3]) -> f64 {
    let (p, q) = (a.apply(at), b.apply(at));
    // A turn shows on what is around the device, half a metre from it.
    length(std::array::from_fn(|k| p[k] - q[k])).max(0.5 * angle(a.q, b.q))
}

impl Aside {
    /// Theirs as last measured.
    pub fn is(&self) -> Option<&Rigid> {
        self.is.as_ref()
    }

    /// The same, and how long it has been that.
    pub fn adds(&self) -> Option<super::space_beside::Adds> {
        self.is.map(|is| super::space_beside::Adds { is, since: self.since, seen: self.seen })
    }

    /// The other one was calibrated anew: it is measured from the start, once that is on.
    pub fn anew(&mut self, now: f64) {
        self.sent_anew(now);
        self.settle = now + 1.5;
        (self.is, self.changed) = (None, VecDeque::new());
    }

    /// It is another one again and again.
    pub fn changes(&self, now: f64) -> bool {
        self.changed.iter().filter(|t| now - **t < CHANGES.1).count() >= CHANGES.0
    }

    /// Our own part changed at `now`.
    pub fn sent_anew(&mut self, now: f64) {
        self.lately.clear();
        self.settle = self.settle.max(now + 0.3);
    }

    pub fn look(&mut self, now: f64, devices: impl IntoIterator<Item = Both>) {
        if now < self.settle {
            return;
        }
        self.lately.retain(|(t, ..)| now - t < WINDOW);
        for d in devices {
            if d.speed < STILL.0 && d.spin < STILL.1 && d.shown.finite() && d.sent.finite() {
                self.lately.push_back((now, d.shown.then(&d.sent.inverse()), d.sent.t));
            }
        }
        while self.lately.len() > MOST {
            self.lately.pop_front();
        }
        if self.lately.len() < LEAST {
            return;
        }
        // The one the others are nearest to: a device that was off for a moment does not pull it along.
        let far = |i: usize| {
            let (_, a, _) = &self.lately[i];
            let mut each: Vec<f64> = self.lately.iter().map(|(_, b, at)| apart(a, b, *at)).collect();
            each.sort_by(f64::total_cmp);
            (each.iter().sum::<f64>(), each[each.len() * 3 / 4])
        };
        let Some((best, (_, most))) = (0..self.lately.len()).map(|i| (i, far(i))).min_by(|a, b| a.1 .0.total_cmp(&b.1 .0)) else { return };
        if most > AGREE {
            return;
        }
        let (_, theirs, at) = self.lately[best];
        let theirs = if apart(&theirs, &Rigid::IDENTITY, at) < SAME { Rigid::IDENTITY } else { theirs };
        self.seen = now;
        match &self.is {
            Some(is) if apart(is, &theirs, at) < SAME => {}
            was => {
                // (Taken off for a calibration and put on again, it is one other.)
                if was.is_some_and(|was| was != Rigid::IDENTITY) && theirs != Rigid::IDENTITY {
                    self.changed.push_back(now);
                    self.changed.retain(|t| now - t < CHANGES.1);
                }
                (self.is, self.since) = (Some(theirs), now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_smooth::calibrate::exp;

    /// The same numbers each run.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % 20001) as f64 / 10000.0 - 1.0
        }
    }

    fn theirs(turn: f64) -> Rigid {
        Rigid { q: exp([0.01, turn, -0.02]), t: [0.8, -0.1, 1.9] }
    }

    fn sent(t: f64, k: usize) -> Rigid {
        // A person who stands, and steps about now and then.
        let step = if (t * 0.25).fract() < 0.4 { (t * 6.0).sin() * 0.2 } else { 0.0 };
        Rigid { q: exp([0.1 * k as f64, 0.4 + step, 0.2]), t: [0.3 * k as f64 + step, 0.1 + 0.5 * k as f64, -0.7] }
    }

    /// `shown` is what was sent `late` seconds before, moved by `them`, with a millimetre of noise.
    fn play(a: &mut Aside, from: f64, to: f64, rate: f64, dice: &mut Dice, them: impl Fn(f64) -> Rigid) {
        let late = 0.03;
        for i in 0..((to - from) * rate) as usize {
            let t = from + i as f64 / rate;
            let both = (0..3).map(|k| {
                let (now, was) = (sent(t, k), sent(t - late, k));
                let mut shown = them(t).then(&was);
                (0..3).for_each(|n| shown.t[n] += 0.001 * dice.roll());
                Both { shown, sent: now, speed: length(std::array::from_fn(|n| now.t[n] - was.t[n])) / late, spin: angle(now.q, was.q) / late }
            });
            a.look(t, both.collect::<Vec<_>>());
        }
    }

    #[test]
    fn theirs_is_told_from_what_is_shown_at_any_frame_rate() {
        for rate in [17.0, 36.0, 90.0] {
            let (mut a, mut dice) = (Aside::default(), Dice(7));
            play(&mut a, 0.0, 6.0, rate, &mut dice, |_| theirs(1.3));
            let is = a.is().expect("measured");
            assert!(apart(is, &theirs(1.3), [0.3, 1.0, -0.7]) < 0.006, "{rate}: {is:?}");
            assert!(!a.changes(6.0));
        }
    }

    #[test]
    fn none_is_none_and_a_quit_program_s_is_let_go() {
        let (mut a, mut dice) = (Aside::default(), Dice(9));
        play(&mut a, 0.0, 6.0, 36.0, &mut dice, |_| Rigid::IDENTITY);
        assert_eq!(a.is(), Some(&Rigid::IDENTITY), "noise is never held aside");
        play(&mut a, 6.0, 12.0, 36.0, &mut dice, |_| theirs(0.5));
        assert!(apart(a.is().unwrap(), &theirs(0.5), [0.0, 1.0, 0.0]) < 0.006);
        play(&mut a, 12.0, 18.0, 36.0, &mut dice, |_| Rigid::IDENTITY);
        assert_eq!(a.is(), Some(&Rigid::IDENTITY));
    }

    #[test]
    fn one_measured_anew_all_the_time_is_noticed() {
        let (mut a, mut dice) = (Aside::default(), Dice(11));
        play(&mut a, 0.0, 30.0, 36.0, &mut dice, |t| theirs(1.0 + 0.05 * (t / 5.0).floor()));
        assert!(a.changes(30.0) && !a.changes(120.0));
    }

    #[test]
    fn nobody_still_is_nothing_measured() {
        let mut a = Aside::default();
        for i in 0..200 {
            a.look(i as f64 * 0.03, [Both { shown: theirs(1.0), sent: sent(0.0, 1), speed: 0.4, spin: 0.0 }]);
        }
        assert!(a.is().is_none());
    }
}
