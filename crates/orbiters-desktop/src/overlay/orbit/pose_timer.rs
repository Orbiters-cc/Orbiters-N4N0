//! A 3D picture's timer and the pose it is for (Enzo 2026-12-03: "add a timer to the camera overlay so the user can take a pose before the camera starts
//! to take the 3D capture", and "freezes the armature so the user doesn't move during the whole capture").
//!
//! - [`Beats`]: a soft tick each second the timer counts and a distinct last beat at zero, from the countdown the service says (`photo_countdown`):
//!   none when it is called off.
//! - [`CountdownSounds`]: those beats played on the overlay's own sound route, beside its click.
//! - [`Stillness`]: how far the head and hands went during the flight, from SteamVR's tracked poses (VRChat cannot hold an avatar still for a
//!   capture without changing its rank, `batch-1201/G.md` round 4): said after it, "you moved N cm", so that the person can take it again.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// What a countdown's change sounds like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beat {
    /// A second gone (and the first one shown).
    Tick,
    /// Zero: the picture starts.
    Last,
}

/// The last second must have been shown this long for its end to be zero rather than a press calling it off (ceil seconds: it lasts a second).
const LAST_SECOND_SHOWN: Duration = Duration::from_millis(750);

/// Which beat a change of the countdown makes.
#[derive(Default)]
pub struct Beats {
    shown: Option<u32>,
    /// When the countdown came to 1.
    one_at: Option<Instant>,
}

impl Beats {
    pub fn hear(&mut self, countdown: Option<u32>, now: Instant) -> Option<Beat> {
        let before = std::mem::replace(&mut self.shown, countdown);
        if countdown == Some(1) && before != Some(1) {
            self.one_at = Some(now);
        }
        match (before, countdown) {
            (a, Some(b)) if a != Some(b) => Some(Beat::Tick),
            (Some(1), None) => self.one_at.take().filter(|at| now.duration_since(*at) >= LAST_SECOND_SHOWN).map(|_| Beat::Last),
            _ => None,
        }
    }
}

/// The timer's beats on the overlay's sound route (`overlay::Sounds` in a headset, the desktop's `Clicks`): rendered on a thread at the start.
pub struct CountdownSounds {
    beats: Beats,
    sounds: Arc<OnceLock<(Arc<orbiters_sound::Sound>, Arc<orbiters_sound::Sound>)>>,
}

impl CountdownSounds {
    pub fn start() -> Self {
        let sounds = Arc::new(OnceLock::new());
        let slot = sounds.clone();
        let _ = std::thread::Builder::new().name("timer-sounds".into()).spawn(move || {
            use orbiters_sound::{render, sounds, RATE};
            let _ = slot.set((Arc::new(render(&sounds::TICK, RATE)), Arc::new(render(&sounds::BEAT, RATE))));
        });
        Self { beats: Beats::default(), sounds }
    }

    /// Each turn, with the service's countdown: plays its tick or its last beat on `output`.
    pub fn hear(&mut self, countdown: Option<u32>, output: &orbiters_sound::Output) {
        let Some(beat) = self.beats.hear(countdown, Instant::now()) else { return };
        if let Some((tick, last)) = self.sounds.get() {
            output.play(if beat == Beat::Tick { tick } else { last });
        }
    }
}

/// How far a person may go during a flight before it is said: about what shows as a blur on a face or a hand in a 3D picture.
pub const MOVED_SAID_M: f32 = 0.05;

/// What a flight saw of the person.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    /// The farthest the head or a hand went from where it was as the flight started, in metres.
    pub most_m: f32,
    /// VRChat said the avatar went through the world (the stick, a turn): no distance of the body's own.
    pub walked: bool,
}

impl Moved {
    /// Worth saying: a picture to take again.
    pub fn said(&self) -> bool {
        self.most_m >= MOVED_SAID_M || self.walked
    }

    /// In whole centimetres.
    pub fn cm(&self) -> u32 {
        (self.most_m * 100.0).round() as u32
    }
}

/// Measures the head and both hands during a 3D picture's flight.
#[derive(Default)]
pub struct Stillness {
    during: bool,
    start: [Option<[f32; 3]>; 3],
    most_m: f32,
    moved_ns: u64,
    walked: bool,
    /// The last flight's, until the end's note takes it.
    last: Option<Moved>,
}

impl Stillness {
    /// Each turn: whether a flight is on, where the head and the hands are (SteamVR's standing space; `None` untracked or with no headset) and VRChat's
    /// latest word of the avatar moving through the world (`vrchat_world_moved_ns`).
    pub fn see(&mut self, flying: bool, points: [Option<[f32; 3]>; 3], moved_ns: u64) {
        if flying && !self.during {
            *self = Self { during: true, start: points, moved_ns, ..Self::default() };
            return;
        }
        if !flying {
            if self.during {
                self.during = false;
                self.last = Some(Moved { most_m: self.most_m, walked: self.walked });
            }
            return;
        }
        for (start, now) in self.start.iter_mut().zip(points) {
            match (*start, now) {
                (Some(s), Some(p)) => self.most_m = self.most_m.max(((p[0] - s[0]).powi(2) + (p[1] - s[1]).powi(2) + (p[2] - s[2]).powi(2)).sqrt()),
                // Found again mid-flight: from there.
                (None, Some(p)) => *start = Some(p),
                _ => {}
            }
        }
        self.walked |= moved_ns > self.moved_ns;
    }

    /// Whether a flight is being measured.
    pub fn during(&self) -> bool {
        self.during
    }

    /// The last flight's measure, once.
    pub fn take(&mut self) -> Option<Moved> {
        self.last.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(steps: &[(Option<u32>, u64)]) -> Vec<Option<Beat>> {
        let t0 = Instant::now();
        let mut beats = Beats::default();
        steps.iter().map(|(c, ms)| beats.hear(*c, t0 + Duration::from_millis(*ms))).collect()
    }

    #[test]
    fn a_tick_each_second_and_a_last_beat_at_zero() {
        let heard = run(&[(None, 0), (Some(3), 10), (Some(3), 500), (Some(2), 1010), (Some(1), 2010), (Some(1), 2500), (None, 3010), (None, 3100)]);
        assert_eq!(heard, [None, Some(Beat::Tick), None, Some(Beat::Tick), Some(Beat::Tick), None, Some(Beat::Last), None]);
    }

    #[test]
    fn called_off_it_has_no_last_beat() {
        // Off at 2 left, and off a moment into the last second.
        assert_eq!(run(&[(Some(3), 0), (Some(2), 1000), (None, 1500)]), [Some(Beat::Tick), Some(Beat::Tick), None]);
        assert_eq!(run(&[(Some(1), 0), (None, 300)]), [Some(Beat::Tick), None]);
        // Taken again at once: a new count ticks.
        assert_eq!(run(&[(Some(3), 0), (None, 500), (Some(5), 900)]), [Some(Beat::Tick), None, Some(Beat::Tick)]);
    }

    #[test]
    fn stillness_says_the_farthest_part_and_only_for_the_flight() {
        let mut s = Stillness::default();
        let at = |x: f32| [Some([x, 1.6, 0.0]), Some([-0.3, 1.0, 0.0]), None];
        // Before the flight nothing counts: posing moves.
        s.see(false, at(0.5), 0);
        assert!(s.take().is_none());
        s.see(true, at(0.0), 7);
        s.see(true, at(0.02), 7);
        // A hand found mid-flight starts there.
        s.see(true, [Some([0.01, 1.6, 0.0]), Some([-0.3, 1.0, 0.0]), Some([0.3, 1.0, 0.0])], 7);
        s.see(true, [Some([0.0, 1.6, 0.0]), Some([-0.3, 1.0, 0.0]), Some([0.33, 1.0, 0.0])], 7);
        assert!(s.during());
        s.see(false, at(0.4), 7);
        let moved = s.take().expect("a flight's measure");
        assert!((moved.most_m - 0.03).abs() < 1e-4, "{moved:?}");
        assert!(!moved.walked && !moved.said());
        assert!(s.take().is_none(), "said once");
        // Walking with the stick: the body still, VRChat says it moved.
        s.see(true, at(0.0), 7);
        s.see(true, at(0.0), 9);
        s.see(false, at(0.0), 9);
        assert!(s.take().is_some_and(|m| m.walked && m.said() && m.cm() == 0));
        // A head that went 6 cm is said.
        s.see(true, at(0.0), 9);
        s.see(true, at(0.06), 9);
        s.see(false, at(0.06), 9);
        assert!(s.take().is_some_and(|m| m.said() && m.cm() == 6));
    }
}
