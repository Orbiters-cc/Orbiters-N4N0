//! The two sounds of a call that is not answered yet: what the caller hears while it rings at the friend's, and what the
//! friend hears. Unlike the interface's sounds they are recordings (credited in `THIRD_PARTY_NOTICES.md`): one period of
//! each, trimmed and levelled, 16-bit at 16 kHz (nothing in them lies above 4.2 kHz).

use crate::{PcmStream, RATE};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    /// Our call rings at the friend's.
    Calling,
    /// A friend is calling.
    Called,
}

const STORED_RATE: usize = 16_000;
const UP: usize = RATE as usize / STORED_RATE;
/// How much is handed to the player ahead of what plays.
const AHEAD: usize = RATE as usize / 4;
const PIECE: usize = RATE as usize / 20;

impl Ring {
    /// Its file, and how many samples from one start to the next (the rest is silence).
    fn stored(self) -> (&'static [u8], usize) {
        match self {
            Self::Calling => (include_bytes!("../assets/call-out.wav"), 33_390),
            Self::Called => (include_bytes!("../assets/call-in.wav"), 103_206),
        }
    }

    /// One period, interleaved stereo at [`RATE`].
    pub fn render(self) -> Vec<f32> {
        let (file, period) = self.stored();
        let channels = file[22] as usize;
        let data = file.windows(4).position(|w| w == b"data").map_or(file.len(), |at| at + 8);
        let stored: Vec<f32> = file[data..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let mut out = vec![0.0; period * UP * 2];
        for side in 0..2 {
            let one: Vec<f32> = stored.iter().skip(side % channels).step_by(channels).copied().collect();
            // The silence after it is not computed.
            for (i, v) in raised(&one).into_iter().enumerate().take(period * UP) {
                out[i * 2 + side] = v;
            }
        }
        out
    }
}

/// `sound` at [`UP`] times its rate: a windowed sinc, 16 stored samples wide.
fn raised(sound: &[f32]) -> Vec<f32> {
    const HALF: isize = 8;
    let taps: Vec<[f32; 2 * HALF as usize]> = (0..UP)
        .map(|phase| {
            let mut taps: [f32; 2 * HALF as usize] = std::array::from_fn(|i| {
                let x = (i as isize - HALF + 1) as f32 - phase as f32 / UP as f32;
                let window = 0.5 + 0.5 * (std::f32::consts::PI * x / HALF as f32).cos();
                let turn = std::f32::consts::PI * x;
                window * if x.abs() < 1e-6 { 1.0 } else { turn.sin() / turn }
            });
            let sum: f32 = taps.iter().sum();
            taps.iter_mut().for_each(|t| *t /= sum);
            taps
        })
        .collect();
    (0..sound.len() * UP)
        .map(|n| {
            let (at, phase) = ((n / UP) as isize, n % UP);
            taps[phase].iter().enumerate().map(|(i, t)| usize::try_from(at + i as isize - HALF + 1).ok().and_then(|j| sound.get(j)).unwrap_or(&0.0) * t).sum()
        })
        .collect()
}

/// A ring that plays on the default output, over and over, until dropped: it stops there and then.
#[derive(Debug)]
pub struct Ringing {
    stop: Arc<AtomicBool>,
}

impl Ringing {
    /// `times`: how many periods at most (`None`: until dropped).
    pub fn start(ring: Ring, volume: f32, times: Option<usize>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        // On a thread of its own: opening the output may take a moment, and whoever rings holds the call's state.
        let _ = std::thread::Builder::new().name("call-ring".into()).spawn(move || {
            let sound = ring.render();
            if stopped.load(Ordering::Relaxed) {
                return;
            }
            let stream = PcmStream::start();
            stream.set_volume(volume.clamp(0.0, 1.0));
            let mut left = times;
            'periods: while left != Some(0) {
                for piece in sound.chunks(PIECE * 2) {
                    while stream.buffered_frames() >= AHEAD {
                        if stopped.load(Ordering::Relaxed) {
                            break 'periods;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    stream.push(piece);
                }
                left = left.map(|n| n - 1);
            }
            while stream.buffered_frames() > 0 && !stopped.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
            }
            // Dropped here: what waits to be played goes with it.
        });
        Self { stop }
    }
}

impl Drop for Ringing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loudest(sound: &[f32]) -> f32 {
        sound.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    /// Each loops without a click: it begins and ends in silence, at a level that leaves room, in both ears.
    #[test]
    fn the_rings_loop_cleanly() {
        for ring in [Ring::Calling, Ring::Called] {
            let sound = ring.render();
            let seconds = sound.len() as f32 / 2.0 / RATE as f32;
            assert!((2.0..7.0).contains(&seconds), "{ring:?}: {seconds} s");
            assert!((0.15..0.95).contains(&loudest(&sound)), "{ring:?}: {}", loudest(&sound));
            assert!(loudest(&sound[..8]) < 0.01 && loudest(&sound[sound.len() - 8..]) < 0.01, "{ring:?}");
            for side in 0..2 {
                let ear: Vec<f32> = sound.iter().skip(side).step_by(2).copied().collect();
                assert!(loudest(&ear) > 0.1, "{ring:?}, ear {side}");
                // No jump between two samples: these are smooth sounds.
                assert!(ear.windows(2).all(|w| (w[1] - w[0]).abs() < 0.2), "{ring:?}, ear {side}");
            }
        }
    }

    /// Raising the rate keeps a tone and adds nothing above it.
    #[test]
    fn the_rate_is_raised_cleanly() {
        let tone = |n: usize, rate: f32| -> Vec<f32> { (0..n).map(|i| 0.5 * (std::f32::consts::TAU * 1500.0 * i as f32 / rate).sin()).collect() };
        let (raised, wanted) = (raised(&tone(1600, STORED_RATE as f32)), tone(4800, RATE as f32));
        let worst = raised[100..4700].iter().zip(&wanted[100..4700]).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst < 0.005, "{worst}");
    }
}
