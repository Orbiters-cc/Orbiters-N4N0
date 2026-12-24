//! How many bits the voice takes: what it always took at first, more once the way proves good, and fewer again when the other side
//! reports losses or the way grows slow (a line too narrow holds packets back before it drops them).

use std::time::Duration;

/// From the best down (bits a second). The last is what every call took before.
const STEPS: [i32; 3] = [crate::opus::BITRATE, 48_000, 32_000];
/// What a call starts at: a narrow line filled in its first seconds takes long to empty.
pub const FIRST: i32 = STEPS[STEPS.len() - 1];
/// How often it is looked at (reports come about once a second).
pub const EVERY: Duration = Duration::from_secs(2);
/// Packets sent since the last look for one to count.
pub const ENOUGH: u32 = 40;
/// Lost packets (a share) from which it goes down a step, and below which a look counts as calm.
const LOSSY: f64 = 0.04;
const CLEAN: f64 = 0.02;
/// How much longer than its best the way there and back may take.
const SLOWER: Duration = Duration::from_millis(200);
/// And how much for a look to count as calm: a line that begins to fill is not given more.
const NEARLY: Duration = Duration::from_millis(80);
/// Calm looks before it goes up a step: at a call's start (4 s), and once it came down (10 s).
const CALM_FIRST: u32 = 2;
const CALM: u32 = 5;
/// The same once going up went wrong (a minute), and how often it may in a row: then it stays down, as each try on a narrow line is
/// a gap that is heard.
const CALM_WRONG: u32 = 30;
const TRIES: u32 = 2;
/// Calm looks after which going up went well (a minute).
const WELL: u32 = 30;

pub struct Rate {
    step: usize,
    calm: u32,
    /// Calm looks it waits for now, and whether it lately went up.
    patience: u32,
    rose: bool,
    /// How often in a row going up went wrong.
    wrong: u32,
    /// The step it came down from for one slow answer after going up: it goes back there if the next one is not. Once for each time up.
    doubt: Option<usize>,
    doubted: bool,
    best: Option<Duration>,
    /// The last time there and back, if it was slow; and the last one measured in a pause.
    slow: Option<Duration>,
    unsure: Option<Duration>,
}

impl Default for Rate {
    fn default() -> Self {
        Self { step: STEPS.len() - 1, calm: 0, patience: CALM_FIRST, rose: false, wrong: 0, doubt: None, doubted: false, best: None, slow: None, unsure: None }
    }
}

impl Rate {
    /// A look at what the other side reported: the share lost lately and the time there and back, once
    /// measured. `paused`: for a moment neither side sent. What to send at now.
    pub fn look(&mut self, lost: f64, there_and_back: Option<Duration>, paused: bool) -> i32 {
        self.best = self.best.into_iter().chain(there_and_back).min();
        let slower = |by| there_and_back.filter(|&t| self.best.is_some_and(|best| t > best + by));
        let filling = slower(NEARLY).is_some();
        if filling && lost < LOSSY && (paused || there_and_back == self.unsure) {
            // WebRTC sends what goes through a relay when it next has something to do, which in a pause takes a while: measured then,
            // the best line looks slow. It says nothing, nor when the next look finds it again.
            self.unsure = there_and_back;
            return STEPS[self.step];
        }
        // One slow answer is chance (a busy computer); a line that fills up gives another, and never the same twice. Just after it
        // went up, one is enough to come down until the next.
        let now = slower(SLOWER);
        let before = std::mem::replace(&mut self.slow, now);
        if self.doubt.is_some() && now.is_some() && now == before {
            return STEPS[self.step];
        }
        let doubt = self.doubt.take();
        if let Some(step) = doubt.filter(|_| lost < CLEAN && !filling) {
            self.step = step;
            return STEPS[step];
        }
        if now.is_some() && self.rose && !std::mem::replace(&mut self.doubted, true) && lost < LOSSY {
            self.doubt = Some(std::mem::replace(&mut self.step, STEPS.len() - 1));
            self.calm = 0;
            return STEPS[self.step];
        }
        let full = doubt.is_some() || now.is_some() && (self.rose || before.is_some() && now != before);
        if lost >= LOSSY || full {
            // What waits in a full line goes soonest at the least.
            self.step = if full { STEPS.len() - 1 } else { (self.step + 1).min(STEPS.len() - 1) };
            self.calm = 0;
            self.doubted = false;
            self.patience = if std::mem::take(&mut self.rose) {
                self.wrong += 1;
                CALM_WRONG
            } else {
                self.patience.max(CALM)
            };
        } else if lost < CLEAN && !filling {
            self.calm += 1;
            if self.step > 0 && self.wrong < TRIES && self.calm >= self.patience {
                self.step -= 1;
                self.calm = 0;
                self.rose = true;
                self.doubted = false;
            } else if self.rose && self.calm >= WELL {
                self.rose = false;
                self.wrong = 0;
                self.patience = CALM;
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

    fn looks(rate: &mut Rate, n: usize, lost: f64) -> Vec<i32> {
        (0..n).map(|_| rate.look(lost, NEAR, false) / 1000).collect()
    }

    #[test]
    fn a_good_way_takes_more_bits_and_a_bad_one_fewer_again() {
        let mut rate = Rate::default();
        assert_eq!(FIRST, 32_000, "never below what calls had");
        assert_eq!(looks(&mut rate, 5, 0.0), [32, 48, 48, 64, 64]);
        // A minute of it, then losses.
        looks(&mut rate, 30, 0.0);
        assert_eq!(looks(&mut rate, 3, 0.1), [48, 32, 32]);
        // In between: neither worse nor calm.
        assert!(looks(&mut rate, 20, 0.03).iter().all(|&k| k == 32));
        assert_eq!(looks(&mut rate, 10, 0.0), [32, 32, 32, 32, 48, 48, 48, 48, 48, 64]);
    }

    /// Up and down again for each try: two, and no more.
    #[test]
    fn a_line_that_cannot_take_more_is_left_alone() {
        let mut rate = Rate::default();
        for calm in [2, 30] {
            assert_eq!(looks(&mut rate, calm, 0.0).last(), Some(&48));
            looks(&mut rate, 1, 0.1);
        }
        assert!(looks(&mut rate, 1000, 0.0).iter().all(|&k| k == 32));
        // Where the second try goes well for a minute, a loss later is a loss like any.
        let mut rate = Rate::default();
        looks(&mut rate, 2, 0.0);
        looks(&mut rate, 1, 0.1);
        looks(&mut rate, 30 + 30 + 30, 0.0);
        assert_eq!(looks(&mut rate, 1, 0.1), [48]);
        assert_eq!(looks(&mut rate, 5, 0.0), [48, 48, 48, 48, 64]);
    }

    #[test]
    fn a_line_that_fills_up_takes_fewer_bits() {
        let slow = |ms| Some(Duration::from_millis(ms));
        // A pause makes any line look slow.
        let mut rate = Rate::default();
        looks(&mut rate, 4, 0.0);
        assert!((400..420).all(|ms| rate.look(0.0, Some(Duration::from_millis(ms)), true) == 64_000));
        assert_eq!(rate.look(0.0, slow(419), false), 64_000, "the same answer, looked at again");
        assert_eq!(rate.look(0.1, slow(400), true), 32_000, "but not one that loses");
        let mut rate = Rate::default();
        looks(&mut rate, 4 + 30, 0.0);
        assert_eq!(rate.look(0.0, slow(190), false), 64_000, "a wireless network's own swing");
        assert_eq!(
            (rate.look(0.0, slow(400), false), rate.look(0.0, slow(400), false), rate.look(0.0, NEAR, false)),
            (64_000, 64_000, 64_000),
            "one slow answer, seen twice"
        );
        assert_eq!((rate.look(0.0, slow(400), false), rate.look(0.0, slow(600), false)), (64_000, 32_000));
        assert_eq!(rate.look(0.0, None, false), 32_000, "not measured is not slow");
        // Beginning to fill, it is not asked for more; and just after it was, one slow answer is enough.
        let mut rate = Rate::default();
        looks(&mut rate, 2, 0.0);
        assert!((0..5).all(|_| rate.look(0.0, slow(190), false) == 48_000));
        assert_eq!(rate.look(0.0, slow(300), false), 32_000);
        // It was chance: back at once. The next time it is not.
        assert_eq!((rate.look(0.0, slow(300), false), rate.look(0.0, NEAR, false)), (32_000, 48_000));
        assert_eq!((rate.look(0.0, slow(300), false), rate.wrong), (32_000, 1));
        assert_eq!(looks(&mut rate, 30, 0.0).iter().filter(|&&k| k == 48).count(), 1);
        // Slow twice in a row: the line is full, and that try went wrong.
        assert_eq!((rate.look(0.0, slow(500), false), rate.look(0.0, slow(600), false), rate.wrong), (32_000, 32_000, 2));
        // Far away is not slow.
        let mut far = Rate::default();
        assert_eq!((0..4).map(|_| far.look(0.0, slow(350), false)).last(), Some(64_000));
    }
}
