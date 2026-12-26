//! VRChat's frames, a second at a time, for the flows that start by a low frame rate or a freeze (batch 1239, `controller/senses.rs`): in VR the
//! ones SteamVR recorded, read for the booster already. Nothing while no flow wants them.

use orbiters_booster::frames::Frame;
use orbiters_n4n0_core::senses::{Meter, Second};
use std::time::Instant;

#[derive(Default)]
pub struct Pace {
    meter: Meter,
    /// When the newest frame was read, and when it started by SteamVR's clock (seconds).
    newest: Option<(Instant, f64)>,
}

impl Pace {
    /// The frames read this turn, while VRChat has the scene (`wanted`); its last second once it is over.
    pub fn turn(&mut self, wanted: bool, fresh: &[Frame], now: Instant) -> Option<Second> {
        if !wanted {
            if self.newest.take().is_some() {
                self.meter.stop();
            }
            return None;
        }
        for f in fresh {
            // The count and the clock start over with another session of SteamVR.
            if self.newest.is_some_and(|(_, at)| f.time_s < at - 1.0) {
                self.meter.stop();
            }
            self.meter.frame(f.time_s);
            self.newest = Some((now, f.time_s));
        }
        let (read, at) = self.newest?;
        self.meter.take(at + now.saturating_duration_since(read).as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_seconds_come_only_while_wanted_and_a_freeze_shows_while_it_lasts() {
        let (mut pace, began) = (Pace::default(), Instant::now());
        let at = |ms: u64| began + Duration::from_millis(ms);
        let frame = |i: u32| Frame { index: i, time_s: 9_000.0 + f64::from(i) * 0.05, ..Frame::default() };
        assert_eq!(pace.turn(false, &[frame(0)], at(0)), None);
        // 20 frames a second, four read at each fifth of a second.
        let seconds: Vec<Second> = (0..20u32).filter_map(|r| pace.turn(true, &[0, 1, 2, 3].map(|i| frame(r * 4 + i)), at(u64::from(r) * 200))).collect();
        assert!(seconds.len() >= 3 && seconds.iter().all(|s| s.frames * 1_000 / s.span_ms == 20 && s.longest_ms == 50), "{seconds:?}");
        let frozen: Vec<Second> = (0..15u64).filter_map(|r| pace.turn(true, &[], at(4_000 + r * 200))).collect();
        assert!(frozen.last().is_some_and(|s| s.longest_ms > 1_900), "{frozen:?}");
        pace.turn(false, &[], at(8_000));
        assert_eq!(pace.turn(true, &[], at(20_000)), None, "a time nobody looked is no freeze");
    }
}
