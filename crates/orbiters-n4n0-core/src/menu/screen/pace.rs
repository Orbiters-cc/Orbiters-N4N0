//! How the owner's steps are paced: by the frames VRChat really drew, as SteamVR's compositor counts them.

use super::{Audience, Send, BANK, LOCAL_CLEAR};
use std::time::{Duration, Instant};

/// Without news of VRChat's frames, the owner's screen steps at least this far apart, and at most: two of VRChat's frames by
/// the slowest tenth as the SteamVR overlay measures them, 40 ms without a measure (two frames at 50 fps).
pub const LOCAL_STEP_MIN: Duration = Duration::from_millis(28);
pub const LOCAL_STEP_MAX: Duration = Duration::from_millis(100);
pub const LOCAL_STEP_UNMEASURED: Duration = Duration::from_millis(40);
/// Once the owner's screen holds the whole page, blocks go again only this often (they repair one VRChat dropped).
pub const LOCAL_IDLE: Duration = Duration::from_millis(250);
/// A step stays for this many frames drawn after it, and this much of a usual frame. SteamVR says a frame was drawn once
/// VRChat handed it over, when its animator may already be a frame ahead: between two frames told it could read nothing,
/// or once. The frames cover a hitch, the time covers a step that arrived just before one was told.
const FRAMES: u64 = 2;
const FRAMES_LONG: f32 = 1.5;
/// The frames count from VRChat's echo of the step's pointer, which says it arrived. Where it echoes nothing, a step stays a
/// frame longer instead.
const FRAMES_UNHEARD: u64 = 3;
/// The page's second writing, which repairs what the first lost and shows nothing new, stays this much longer: a pointer
/// applied a frame after its echo is still read.
const FRAMES_AGAIN: u64 = 1;
/// A pointer not echoed after this many frames was lost: its step goes again, once.
const FRAMES_LOST: u64 = 4;
/// So many steps in a row without an echo: VRChat sends none.
pub(crate) const MISSES: u8 = 3;
/// No frame heard of for this long: the steps are timed (VRChat's desktop mode, the overlay gone, a long loading).
const SILENCE: Duration = Duration::from_secs(2);

/// VRChat's animator reads the parameters once a frame, so a step has to stay until it was read. What says so is SteamVR's
/// count of the frames VRChat drew, which the overlay hands over one by one while the menu shows on the avatar. Never
/// VRChat's OSC echoes: it sends those back outside its frames, up to nineteen steps' within one of them (2026-12-22). An echo
/// only says that the step arrived: the frames that count are those after it, so it never makes a step go sooner.
///
/// A block goes in one step: the pointer to rest, its values and the pointer to it, in that order. Wherever a frame falls
/// among them it reads new values under a pointer at rest or the block whole, and once they all arrived the block whole.
/// (The avatar takes the pointer and its values one update late together: contracts `Docs/n4n0.md`, Screen.) Only the page's second writing, which
/// repairs, takes the careful way: the rest a step of its own, so that even a pointer applied late writes no other block.
pub struct LocalPace {
    /// The slowest tenth of VRChat's frame intervals, in milliseconds, as the overlay measured them.
    frame_ms: Option<f32>,
    /// Frames drawn since the start, the last one's number at SteamVR and when it was heard of.
    drawn: u64,
    last: Option<(u32, Instant)>,
    /// `drawn` when the last step went.
    drawn_at_step: u64,
    step_at: Instant,
    /// The last frames' lengths, as they were heard of.
    lengths: [Duration; 8],
    /// The last step went by the frames: its sends, the pointer VRChat echoes, whether it did, whether it went again.
    sent: Option<Sent>,
    /// The last step is of a block nothing differed in: it goes the careful way ([`FRAMES_AGAIN`]).
    repair: bool,
    /// Steps in a row VRChat did not echo.
    misses: u8,
    /// Timed steps: the next one not before.
    next_local: Instant,
    /// The page is whole on the screen: a block goes again at `idle_until`.
    whole: bool,
    idle_until: Instant,
    pub counts: PaceCounts,
}

/// What the pacing did, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaceCounts {
    pub steps: u32,
    /// Steps that waited for VRChat's frames.
    pub framed: u32,
    /// Frames VRChat drew.
    pub drawn: u32,
    /// Steps sent again, VRChat not having echoed them.
    pub again: u32,
}

impl Send {
    /// The owner's pointer this moves VRChat's to.
    pub fn pointer(&self) -> Option<i32> {
        match self {
            Send::Rest => Some(0),
            Send::Pointer(b) => Some(*b as i32 + 1),
            Send::Clear => Some(LOCAL_CLEAR),
            Send::Values(..) => None,
        }
    }
}

/// When something the frames must read went, or arrived: the frames drawn by then, and the time.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    drawn: u64,
    at: Instant,
}

struct Sent {
    sends: Vec<Send>,
    pointer: i32,
    heard: bool,
    again: bool,
}

impl LocalPace {
    pub fn new(now: Instant) -> Self {
        Self { frame_ms: None, drawn: 0, last: None, drawn_at_step: 0, step_at: now, lengths: [Duration::ZERO; 8], sent: None, repair: false, misses: 0, next_local: now, whole: false, idle_until: now, counts: PaceCounts::default() }
    }

    /// How long VRChat's frames were, as the SteamVR overlay measured them (milliseconds from one's start to the next's, never
    /// SteamVR's own "client frame interval", which reads 15 ms at 33 fps): the slowest tenth paces
    /// the timed steps.
    pub fn frames(&mut self, lengths_ms: &[f32]) {
        let mut sorted: Vec<f32> = lengths_ms.iter().copied().filter(|v| v.is_finite() && *v > 0.0).collect();
        if sorted.len() < 10 {
            return;
        }
        sorted.sort_by(f32::total_cmp);
        self.frame_ms = Some(sorted[sorted.len() * 9 / 10].min(200.0));
    }

    /// VRChat drew frame `index` (SteamVR's number), heard of at `at`. Returns whether a step
    /// waited for it.
    pub fn drew(&mut self, index: u32, at: Instant) -> bool {
        let more = match self.last {
            Some((last, _)) if last == index => return false,
            // Frames not told one by one are counted; a jump is another count (SteamVR started again).
            Some((last, heard)) if at < heard + SILENCE => Some(index.wrapping_sub(last)).filter(|n| *n < 64).unwrap_or(1),
            _ => 1,
        };
        if let (Some((_, heard)), 1..) = (self.last.filter(|(_, heard)| at < *heard + SILENCE), more) {
            self.lengths[self.drawn as usize % self.lengths.len()] = at.saturating_duration_since(heard) / more;
        }
        self.drawn += u64::from(more);
        self.counts.drawn += more;
        self.last = Some((index, at));
        self.read(at) && (!self.whole || at >= self.idle_until)
    }

    /// VRChat echoed the owner's pointer at `value`: that step arrived, the frames from now on read it.
    pub fn echoed(&mut self, value: i32, at: Instant) {
        self.misses = 0;
        if let Some(sent) = self.sent.as_mut().filter(|s| !s.heard && s.pointer == value) {
            sent.heard = true;
            (self.drawn_at_step, self.step_at) = (self.drawn, at);
        }
    }

    /// The owner's timed step: two of VRChat's frames, as measured.
    pub fn local_step(&self) -> Duration {
        self.frame_ms.map_or(LOCAL_STEP_UNMEASURED, |ms| Duration::from_secs_f32(2.0 * ms / 1000.0)).clamp(LOCAL_STEP_MIN, LOCAL_STEP_MAX)
    }

    /// Whether VRChat's frames pace the steps at `now`.
    pub fn framed(&self, now: Instant) -> bool {
        self.last.is_some_and(|(_, heard)| now < heard + SILENCE)
    }

    /// The usual frame, `FRAMES_LONG` of it after the step.
    fn long_enough(&self) -> Instant {
        self.step_at + self.usual_frame().mul_f32(FRAMES_LONG)
    }

    fn usual_frame(&self) -> Duration {
        // Just after the menu opened only a few are known, or none: then as long as last measured.
        let mut known: Vec<Duration> = self.lengths.iter().copied().filter(|l| !l.is_zero()).collect();
        known.sort_unstable();
        known.get(known.len() / 2).copied().unwrap_or(self.local_step() / 2)
    }

    /// The frames drawn so far, for what else has to be read by them (the full pictures' chunks).
    pub fn mark(&self, now: Instant) -> Mark {
        Mark { drawn: self.drawn, at: now }
    }

    /// When what went (`heard`: arrived) at `mark` was surely read, given the frames drawn so far; `None` while too few were.
    pub fn read_since(&self, mark: Mark, heard: bool, echoes: bool) -> Option<Instant> {
        let frames = if heard { FRAMES } else if echoes { FRAMES_LOST } else { FRAMES_UNHEARD };
        (self.drawn >= mark.drawn + frames).then(|| mark.at + self.usual_frame().mul_f32(FRAMES_LONG))
    }

    /// Until when no frame heard of means that none will be.
    pub fn silent_at(&self) -> Option<Instant> {
        self.last.map(|(_, heard)| heard + SILENCE)
    }

    fn enough_frames(&self) -> bool {
        let frames = match &self.sent {
            Some(sent) if sent.heard => FRAMES + if self.repair { FRAMES_AGAIN } else { 0 },
            Some(_) if self.misses < MISSES => FRAMES_LOST,
            _ => FRAMES_UNHEARD,
        };
        self.drawn >= self.drawn_at_step + frames
    }

    fn read(&self, now: Instant) -> bool {
        self.enough_frames() && now >= self.long_enough()
    }

    /// The owner's next page goes from its first step (the menu closed or opened, an avatar loaded).
    pub fn forget(&mut self) {
        self.whole = false;
        self.sent = None;
    }

    /// The owner's step at `now` for `want` (none when it is not time): the sends, in order, as one burst.
    pub fn turn(&mut self, now: Instant, owner: &mut Audience, want: &[u8; BANK]) -> Vec<Send> {
        if !self.ready(now) {
            return Vec::new();
        }
        let framed = self.framed(now);
        if let Some(sent) = self.sent.as_mut().filter(|s| framed && !s.heard) {
            if self.misses < MISSES {
                self.misses += u8::from(sent.again);
                if !std::mem::replace(&mut sent.again, true) {
                    (self.drawn_at_step, self.step_at) = (self.drawn, now);
                    self.counts.again += 1;
                    return sent.sends.clone();
                }
            }
        }
        // The clear arrived and was read: what the memory drew is gone, no blank need say so.
        if self.sent.take().is_some_and(|sent| framed && sent.heard && sent.pointer == LOCAL_CLEAR) {
            owner.clear_read();
        }
        self.whole = owner.whole(want);
        if self.whole && now < self.idle_until {
            return Vec::new();
        }
        let mut sends = vec![owner.step(want)];
        if sends[0] == Send::Rest && !owner.resending() {
            sends.push(owner.step(want));
        }
        if matches!(sends.last(), Some(Send::Values(..))) && (framed || !owner.resending()) {
            sends.push(owner.step(want));
        }
        if sends.iter().any(Send::moves_to_block) && owner.resending() {
            self.idle_until = now + LOCAL_IDLE;
        }
        self.repair = owner.resending();
        self.next_local = now + self.local_step();
        (self.drawn_at_step, self.step_at) = (self.drawn, now);
        self.counts.steps += 1;
        self.sent = framed
            .then(|| sends.iter().rev().find_map(Send::pointer))
            .flatten()
            .map(|pointer| Sent { sends: sends.clone(), pointer, heard: false, again: false });
        self.counts.framed += u32::from(framed);
        sends
    }

    /// Whether the last step was read by `now`: a page that changed goes on at once, a whole one at its next resend.
    pub fn ready(&self, now: Instant) -> bool {
        if self.framed(now) { self.read(now) } else { now >= self.next_local }
    }

    /// When the next step is due (the N4N0 thread's sleep): a frame drawn wakes it sooner ([`Self::drew`]).
    pub fn due(&self, now: Instant) -> Instant {
        let step = match self.last {
            Some((_, heard)) if self.framed(now) => if self.enough_frames() { self.long_enough() } else { self.next_local.max(heard + SILENCE) },
            _ => self.next_local,
        };
        if self.whole { step.max(self.idle_until) } else { step }
    }

    /// For tests: the page whole on the screen, its next resend at `idle_until`, the next timed step at `next`.
    #[doc(hidden)]
    pub fn settle_for_test(&mut self, next: Instant, idle_until: Instant) {
        (self.whole, self.next_local, self.idle_until) = (true, next, idle_until);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_goes_two_frames_after_the_last_arrived_and_an_echo_alone_moves_nothing() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut want = [0u8; BANK];
        (want[super::super::PAGE], want[super::super::TEXT]) = (1, 7);
        let (mut owner, mut pace) = (Audience::owner(72), LocalPace::new(t0));
        for i in 0..10 {
            pace.drew(100 + i, ms(20 * u64::from(i)));
        }
        assert_eq!(pace.turn(ms(181), &mut owner, &want), vec![Send::Clear]);
        pace.echoed(LOCAL_CLEAR, ms(182));
        assert!(!pace.ready(ms(199)) && pace.turn(ms(199), &mut owner, &want).is_empty(), "echoed, no frame drawn since");
        assert!(!pace.drew(110, ms(200)), "one frame");
        assert!(!pace.drew(110, ms(201)), "the same one told twice");
        assert!(pace.drew(111, ms(220)), "two");
        let block = pace.turn(ms(220), &mut owner, &want);
        assert!(matches!(block.as_slice(), [Send::Values(0, _), Send::Pointer(0)]), "{block:?}");
        // Never echoed: the same again after four frames, once.
        for i in 0..3 {
            assert!(!pace.drew(112 + i, ms(240 + 20 * u64::from(i))));
        }
        assert!(pace.drew(115, ms(300)));
        assert_eq!(pace.turn(ms(300), &mut owner, &want), block);
        // Taken a frame late: the frames count from there.
        assert!(!pace.drew(116, ms(320)));
        pace.echoed(1, ms(321));
        assert!(!pace.drew(117, ms(340)) && pace.drew(118, ms(360)));
        // The next block: the rest, its values and its pointer in one go.
        let next = pace.turn(ms(360), &mut owner, &want);
        assert!(matches!(next.as_slice(), [Send::Rest, Send::Values(1, _), Send::Pointer(1)]), "{next:?}");
        pace.echoed(2, ms(361));
        assert!(!pace.drew(119, ms(380)) && pace.drew(120, ms(400)));
        // The page's second writing, the careful way: the rest is a step of its own.
        while owner.doubtful(1).is_some() || owner.mid_block() {
            owner.step(&want);
        }
        assert!(owner.settled(&want));
        assert_eq!(pace.turn(ms(400), &mut owner, &want), vec![Send::Rest]);
        assert_eq!((pace.counts.steps, pace.counts.framed, pace.counts.again), (4, 4, 1));
        // No frame heard of any more: timed steps, one send each.
        assert_eq!(pace.due(ms(401)), ms(400) + SILENCE);
        assert!(pace.ready(ms(400) + SILENCE));
        assert!(matches!(pace.turn(ms(400) + SILENCE, &mut owner, &want).as_slice(), [Send::Values(..)]));
    }

    #[test]
    fn a_vrchat_that_echoes_nothing_gets_each_step_a_frame_longer() {
        let t0 = Instant::now();
        let mut want = [9u8; BANK];
        want[super::super::PAGE] = 1;
        let (mut owner, mut pace) = (Audience::owner(72), LocalPace::new(t0));
        let mut sent = Vec::new();
        for i in 0..60u32 {
            let now = t0 + Duration::from_millis(20 * u64::from(i));
            pace.drew(i, now);
            if !pace.turn(now, &mut owner, &want).is_empty() {
                sent.push(i);
            }
        }
        let apart: Vec<u32> = sent.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(apart[2 * usize::from(MISSES)..].iter().all(|&n| n == FRAMES_UNHEARD as u32), "{apart:?}");
    }
}
