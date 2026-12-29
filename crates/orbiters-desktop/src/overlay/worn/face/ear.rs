//! The person's microphone while the avatar's mouth is seen: a thread of its own hears it and leaves only what a mouth does for it. No sound is
//! kept, written or sent.
use orbiters_audio::{capture_packets, AudioSource, Ended, Options};
use orbiters_character::speech::{Ear, RATE, VISEMES};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What was heard last, for a thread that never waits.
struct Heard {
    began: Instant,
    /// Milliseconds after that, and one: when; 0 for never.
    at: AtomicU64,
    visemes: [AtomicU32; VISEMES],
}

impl Heard {
    fn new() -> Self {
        Self { began: Instant::now(), at: AtomicU64::new(0), visemes: Default::default() }
    }
    fn tell(&self, v: &[f32; VISEMES]) {
        self.visemes.iter().zip(v).for_each(|(a, v)| a.store(v.to_bits(), Ordering::Relaxed));
        self.at.store(self.began.elapsed().as_millis() as u64 + 1, Ordering::Release);
    }
    /// None: nothing of late, the microphone is gone or not open yet.
    fn now(&self) -> Option<[f32; VISEMES]> {
        const LATE: u64 = 150;
        let at = self.at.load(Ordering::Acquire);
        let fresh = at > 0 && (self.began.elapsed().as_millis() as u64 + 1).saturating_sub(at) < LATE;
        fresh.then(|| std::array::from_fn(|i| f32::from_bits(self.visemes[i].load(Ordering::Relaxed))))
    }
}

/// It listens for as long as there is this.
pub struct Listener {
    /// Which one is listened to (none: the system's own).
    pub microphone: Option<String>,
    stop: Arc<AtomicBool>,
    heard: Arc<Heard>,
}

impl Listener {
    pub fn new(microphone: Option<String>) -> Option<Self> {
        let (stop, heard) = (Arc::new(AtomicBool::new(false)), Arc::new(Heard::new()));
        let (ends, to, chosen) = (stop.clone(), heard.clone(), microphone.clone());
        // i18n: not shown (a thread's name)
        std::thread::Builder::new().name("worn-ear".into()).spawn(move || listen(chosen, &ends, &to)).ok()?;
        Some(Self { microphone, stop, heard })
    }

    pub fn heard(&self) -> Option<[f32; VISEMES]> {
        self.heard.now()
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        // (Not waited for: who lets go of it draws the headset's pictures.)
        self.stop.store(true, Ordering::Release);
    }
}

fn listen(chosen: Option<String>, stop: &AtomicBool, heard: &Heard) {
    let mut ear = Ear::new();
    let mut source = chosen.clone();
    while !stop.load(Ordering::Acquire) {
        let options = Options { rate: Some(RATE), pro_audio: false, follow_default: true, ..Options::default() };
        let ended = capture_packets(
            &AudioSource::Mic(source.clone()),
            &options,
            stop,
            |_, _| Ok(()),
            |p| {
                let anew = match p.samples {
                    Some(s) => ear.hear(s.iter().copied()),
                    // Muted, or so quiet that its maker sends nothing.
                    None => ear.hear(std::iter::repeat_n(0.0, p.frames.min(RATE) as usize)),
                };
                if anew && !stop.load(Ordering::Relaxed) {
                    heard.tell(ear.visemes());
                }
                Ok(())
            },
        );
        match ended {
            Ok((_, Ended::DefaultChanged)) => continue,
            Ok((_, Ended::Stopped)) => return,
            // It is gone, or cannot be opened: the system's own, and the chosen one again after that.
            _ => source = if source.is_some() { None } else { chosen.clone() },
        }
        for _ in 0..20 {
            if stop.load(Ordering::Acquire) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_heard_long_ago_is_not_said_now() {
        let mut h = Heard::new();
        assert_eq!(h.now(), None);
        let mut v = [0.0; VISEMES];
        v[10] = 0.75;
        h.tell(&v);
        assert_eq!(h.now().unwrap()[10], 0.75);
        h.began -= Duration::from_millis(400);
        assert_eq!(h.now(), None);
    }
}
