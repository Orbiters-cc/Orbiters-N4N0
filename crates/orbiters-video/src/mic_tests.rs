//! A made-up microphone: no test listens to the computer's own.

use super::*;
use crate::mixer::PcmChunk;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::time::Instant;

const PACKET_NS: u64 = 20_000_000;

/// Hums 440 Hz for as long as it is open, on the test's own clock.
#[derive(Clone, Default)]
pub(crate) struct StandIn {
    /// How many packets there were to hear since the start, and up to where the open one gave them.
    clock: Arc<AtomicU64>,
    given: Arc<AtomicU64>,
    /// How many have it open now, and how often it refuses first.
    pub(crate) open: Arc<AtomicUsize>,
    pub(crate) refuses: Arc<AtomicUsize>,
    /// Pulled out: it is gone for good.
    pub(crate) unplugged: Arc<AtomicBool>,
}

fn until(what: &str, mut met: impl FnMut() -> bool) {
    let started = Instant::now();
    while !met() {
        assert!(started.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

impl StandIn {
    pub(crate) fn listen(&self) -> Arc<Listen> {
        let me = self.clone();
        Arc::new(move |stop, packet, opened| {
            if me.refuses.load(Ordering::SeqCst) > 0 {
                me.refuses.fetch_sub(1, Ordering::SeqCst);
                anyhow::bail!("no microphone here"); // i18n: not shown
            }
            anyhow::ensure!(!me.unplugged.load(Ordering::SeqCst), "no microphone here"); // i18n: not shown
            let mut next = me.given.load(Ordering::SeqCst).max(me.clock.load(Ordering::SeqCst));
            me.given.store(next, Ordering::SeqCst);
            opened();
            me.open.fetch_add(1, Ordering::SeqCst);
            while !stop.load(Ordering::Acquire) {
                if me.unplugged.load(Ordering::SeqCst) {
                    me.open.fetch_sub(1, Ordering::SeqCst);
                    return Ok(Ended::Lost("unplugged".into()));
                }
                if next == me.clock.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_micros(200));
                    continue;
                }
                let samples: Vec<f32> = (0..960).map(|i| ((next * 960 + i) as f32 * 440.0 / 48_000.0 * std::f32::consts::TAU).sin() * 0.3).collect();
                packet(&orbiters_audio::Packet { at_ns: next * PACKET_NS, frames: 960, samples: Some(&samples), discontinuity: false, timestamp_error: false });
                next += 1;
                me.given.store(next, Ordering::SeqCst);
            }
            me.open.fetch_sub(1, Ordering::SeqCst);
            Ok(Ended::Stopped)
        })
    }

    /// The time is `at` now; what is open heard all up to there.
    pub(crate) fn at(&self, at: u64) {
        let now = at / PACKET_NS;
        self.clock.store(now, Ordering::SeqCst);
        until("the stand-in never spoke", || self.open.load(Ordering::SeqCst) == 0 || self.given.load(Ordering::SeqCst) >= now); // i18n: not shown
    }

    pub(crate) fn opens(&self, times: usize) {
        until("the stand-in never opened or never let go", || self.open.load(Ordering::SeqCst) == times); // i18n: not shown
    }
}

fn loud(chunks: &[PcmChunk], from_ms: i64, to_ms: i64) -> bool {
    let part: Vec<_> = chunks.iter().filter(|c| (from_ms..to_ms).contains(&(c.pts_100ns / 10_000))).collect();
    assert_eq!(part.len() as i64, (to_ms - from_ms) / 20, "the track has no hole");
    let heard = part.iter().filter(|c| c.bytes.iter().any(|b| *b != 0)).count();
    assert!(heard == 0 || heard == part.len(), "{heard} of {}", part.len());
    heard > 0
}

#[test]
fn turned_off_it_is_let_go_and_its_track_goes_on_in_silence() {
    let (stand_in, control) = (StandIn::default(), Arc::new(RecordingControl::default()));
    let mut mic = Mic::new(0, control.clone(), stand_in.listen());
    let mut chunks = Vec::new();
    let mut now = 0;
    for (on, for_ms) in [(true, 400), (false, 400), (true, 400)] {
        control.mic(on);
        chunks.extend(mic.chunks(now, 0));
        stand_in.opens(usize::from(on));
        for _ in 0..for_ms / 20 {
            now += PACKET_NS;
            stand_in.at(now);
            chunks.extend(mic.chunks(now, 0));
        }
    }
    mic.stop();
    assert_eq!(stand_in.open.load(Ordering::SeqCst), 0, "let go at the end");
    assert_eq!([loud(&chunks, 0, 400), loud(&chunks, 400, 800), loud(&chunks, 800, 1200)], [true, false, true]);
}

#[test]
fn a_microphone_that_cannot_be_heard_is_said_and_tried_again() {
    let (stand_in, control) = (StandIn::default(), Arc::new(RecordingControl::default()));
    stand_in.refuses.store(1, Ordering::SeqCst);
    let mut mic = Mic::new(0, control.clone(), stand_in.listen());
    until("never said", || control.mic_missing().is_some_and(|why| why.contains("no microphone here"))); // i18n: not shown
    assert!(!loud(&mic.chunks(400_000_000, 0), 0, 400), "silence meanwhile");
    stand_in.at(400_000_000);
    stand_in.opens(1);
    assert_eq!(control.mic_missing(), None, "heard again");
    stand_in.at(800_000_000);
    assert!(loud(&mic.chunks(800_000_000, 0), 400, 800));
}
