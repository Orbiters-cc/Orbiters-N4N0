//! How many bits the voice takes: the most while the way is good, fewer when the other side reports losses or the way grows slow
//! (a line too narrow holds packets back before it drops them), and more again after a calm while.

use std::time::Duration;

/// From the best down (bits a second). The last is what every call took before.
const STEPS: [i32; 3] = [crate::opus::BITRATE, 48_000, 32_000];
/// How often it is looked at (reports come about once a second).
pub const EVERY: Duration = Duration::from_secs(2);
/// Packets sent since the last look for one to count.
pub const ENOUGH: u32 = 40;
/// Lost packets (a share) from which it goes down a step, and below which a look counts as calm.
const LOSSY: f64 = 0.04;
const CLEAN: f64 = 0.02;
/// How much longer than its best the way there and back may take.
const SLOWER: Duration = Duration::from_millis(200);
/// Calm looks before it goes up a step (10 s).
const CALM: u32 = 5;
/// The most of them (2 min), where going up went wrong before: a narrow line is not filled again and again.
const MOST_CALM: u32 = 60;

pub struct Rate {
    step: usize,
    calm: u32,
    /// Calm looks it waits for now, and whether it went up since it last came down.
    patience: u32,
    rose: bool,
    best: Option<Duration>,
    /// The last time there and back, if it was slow.
    slow: Option<Duration>,
}

impl Default for Rate {
    fn default() -> Self {
        Self { step: 0, calm: 0, patience: CALM, rose: false, best: None, slow: None }
    }
}

impl Rate {
    /// A look at what the other side reported: the share lost lately and the time there and back, once
    /// measured. What to send at now.
    pub fn look(&mut self, lost: f64, there_and_back: Option<Duration>) -> i32 {
        self.best = self.best.into_iter().chain(there_and_back).min();
        // One slow answer is chance (a busy computer); a line that fills up gives another, and never the same twice.
        let now = there_and_back.filter(|&t| self.best.is_some_and(|best| t > best + SLOWER));
        let before = std::mem::replace(&mut self.slow, now);
        let slow = now.is_some() && before.is_some() && now != before;
        if lost >= LOSSY || slow {
            self.step = (self.step + 1).min(STEPS.len() - 1);
            self.calm = 0;
            if std::mem::take(&mut self.rose) {
                self.patience = (self.patience * 2).min(MOST_CALM);
            }
        } else if lost < CLEAN {
            self.calm += 1;
            if self.calm >= self.patience && self.step > 0 {
                self.step -= 1;
                self.rose = true;
                self.calm = 0;
            }
        } else {
            self.calm = 0;
        }
        STEPS[self.step]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEAR: Option<Duration> = Some(Duration::from_millis(40));

    #[test]
    fn a_bad_way_takes_fewer_bits_and_a_good_one_more_again() {
        let mut rate = Rate::default();
        assert_eq!(rate.look(0.0, NEAR), 64_000);
        assert_eq!(rate.look(0.1, NEAR), 48_000);
        assert_eq!((rate.look(0.1, NEAR), rate.look(0.1, NEAR)), (32_000, 32_000), "never below what calls had");
        // In between: neither worse nor calm.
        assert!((0..20).all(|_| rate.look(0.03, NEAR) == 32_000));
        let up: Vec<i32> = (0..10).map(|_| rate.look(0.0, NEAR)).collect();
        assert_eq!(up, [32_000, 32_000, 32_000, 32_000, 48_000, 48_000, 48_000, 48_000, 48_000, 64_000]);
    }

    /// Up to 64 kbit/s and down again for each try: ever fewer tries.
    #[test]
    fn a_line_that_cannot_take_more_is_asked_less_and_less() {
        let mut rate = Rate::default();
        rate.look(0.1, NEAR);
        let tries: Vec<usize> = (0..6)
            .map(|_| {
                let calm = (1..).find(|_| rate.look(0.0, NEAR) == 64_000).unwrap();
                rate.look(0.1, NEAR);
                calm
            })
            .collect();
        assert_eq!(tries, [5, 10, 20, 40, 60, 60]);
    }

    #[test]
    fn a_line_that_fills_up_takes_fewer_bits() {
        let mut rate = Rate::default();
        rate.look(0.0, NEAR);
        assert_eq!(rate.look(0.0, Some(Duration::from_millis(190))), 64_000, "a wireless network's own swing");
        let slow = |ms| Some(Duration::from_millis(ms));
        assert_eq!((rate.look(0.0, slow(400)), rate.look(0.0, slow(400)), rate.look(0.0, NEAR)), (64_000, 64_000, 64_000), "one slow answer, seen twice");
        assert_eq!((rate.look(0.0, slow(400)), rate.look(0.0, slow(600))), (64_000, 48_000));
        assert_eq!(rate.look(0.0, slow(500)), 32_000);
        assert_eq!(rate.look(0.0, None), 32_000, "not measured is not slow");
        // Far away is not slow.
        let mut far = Rate::default();
        assert!((0..5).all(|_| far.look(0.0, Some(Duration::from_millis(350))) == 64_000));
    }
}
