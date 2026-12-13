//! Lockstep 48 kHz stereo PCM audio mixer for video recording.
//!
//! WASAPI loopback delivers packets only while audio is playing (nothing while VRChat is silent), and a microphone
//! arrives on an independent clock. [`AudioMixer`] maps every incoming packet onto a single timeline anchored at
//! `epoch_ns` (the first video frame's timestamp on [`orbiters_core::clock`]), fills silent gaps with zeros, mixes
//! game (stereo) and optional microphone (mono -> stereo) with soft clipping, and emits fixed 20 ms chunks (`960`
//! stereo `i16` frames) ready for Media Foundation's AAC encoder.

/// Fixed output sample rate (Hz) for AAC encoding.
pub const SAMPLE_RATE: u32 = 48_000;
/// Stereo output channels.
pub const CHANNELS: u16 = 2;
/// Frames per emitted 20 ms chunk (48000 / 50 = 960).
pub const CHUNK_FRAMES: usize = 960;
/// Duration of one emitted chunk in 100-ns Media Foundation units (20 ms = 200_000).
pub const CHUNK_DURATION_100NS: i64 = 200_000;

/// One incoming audio packet from a capture thread.
#[derive(Clone, Debug)]
pub struct AudioPacket {
    /// Timestamp of the first frame on `orbiters_core::clock` (ns).
    pub at_ns: u64,
    /// Interleaved `f32` samples (`channels * frames`). Empty means silence.
    pub samples: Vec<f32>,
    /// Number of channels (`1` for mic, `2` for game loopback).
    pub channels: u16,
    /// Number of frames in the packet.
    pub frames: u32,
}

/// One 20 ms chunk of interleaved stereo 16-bit signed LE PCM with its Media Foundation timestamp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcmChunk {
    pub pts_100ns: i64,
    pub duration_100ns: i64,
    pub bytes: Vec<u8>,
}

/// Mixes game and optional microphone packets onto a single continuous stereo timeline.
pub struct AudioMixer {
    epoch_ns: u64,
    /// Index of the next stereo frame to be emitted.
    emitted_frames: u64,
    /// Rolling stereo accumulator starting at `emitted_frames` (interleaved `[L, R, ...]`).
    buf: Vec<f32>,
    /// Maximum buffered horizon (2 s) to bound memory if a timestamp jumps wildly.
    max_ahead_frames: usize,
}

impl AudioMixer {
    pub fn new(epoch_ns: u64) -> Self {
        Self {
            epoch_ns,
            emitted_frames: 0,
            buf: Vec::with_capacity(SAMPLE_RATE as usize * 2),
            max_ahead_frames: SAMPLE_RATE as usize * 2,
        }
    }

    /// Adds a packet's samples at its timestamp relative to `epoch_ns`.
    /// `gain` scales the input (e.g. `1.0` for game, `0.9` for mic).
    pub fn push(&mut self, packet: &AudioPacket, gain: f32) {
        if packet.frames == 0 || packet.samples.is_empty() {
            return;
        }
        let rel_ns = packet.at_ns as i128 - self.epoch_ns as i128;
        let start_frame = (rel_ns * SAMPLE_RATE as i128) / 1_000_000_000;
        let frames = packet.frames as i128;
        let end_frame = start_frame + frames;
        if end_frame <= self.emitted_frames as i128 {
            return;
        }
        let skip = (self.emitted_frames as i128 - start_frame).max(0) as usize;
        let dst_offset = (start_frame + skip as i128 - self.emitted_frames as i128) as usize;
        let count = (packet.frames as usize).saturating_sub(skip);
        if count == 0 || dst_offset >= self.max_ahead_frames {
            return;
        }
        let count = count.min(self.max_ahead_frames - dst_offset);
        let needed_frames = dst_offset + count;
        if self.buf.len() < needed_frames * 2 {
            self.buf.resize(needed_frames * 2, 0.0);
        }
        let ch = packet.channels.max(1) as usize;
        for i in 0..count {
            let src_i = (skip + i) * ch;
            let dst_i = (dst_offset + i) * 2;
            if ch == 1 {
                if let Some(&s) = packet.samples.get(src_i) {
                    let v = s * gain;
                    self.buf[dst_i] += v;
                    self.buf[dst_i + 1] += v;
                }
            } else if let (Some(&l), Some(&r)) = (packet.samples.get(src_i), packet.samples.get(src_i + 1)) {
                self.buf[dst_i] += l * gain;
                self.buf[dst_i + 1] += r * gain;
            }
        }
    }

    /// Emits all complete 20 ms chunks up to `now_ns` (leaving a small `lead_ns` jitter margin so late-arriving
    /// packets can still be mixed before emission). Pass `lead_ns = 0` when flushing at recording end.
    pub fn drain_until(&mut self, now_ns: u64, lead_ns: u64) -> Vec<PcmChunk> {
        let target_ns = now_ns.saturating_sub(self.epoch_ns).saturating_sub(lead_ns);
        let target_frames = ((target_ns as u128 * SAMPLE_RATE as u128) / 1_000_000_000) as u64;
        // After suspend or an encoder stall, skip the missing interval on the shared
        // clock. Never materialize minutes of silence or delay Stop to replay them.
        let horizon = self.max_ahead_frames as u64;
        if target_frames.saturating_sub(self.emitted_frames) > horizon {
            self.emitted_frames = (target_frames - horizon) / CHUNK_FRAMES as u64 * CHUNK_FRAMES as u64;
            self.buf.clear();
        }
        let mut chunks = Vec::new();
        while self.emitted_frames + CHUNK_FRAMES as u64 <= target_frames {
            let pts_100ns = (self.emitted_frames as i128 * 10_000_000 / SAMPLE_RATE as i128) as i64;
            let mut bytes = Vec::with_capacity(CHUNK_FRAMES * 4);
            let available_floats = self.buf.len().min(CHUNK_FRAMES * 2);
            for s in &self.buf[..available_floats] {
                let sample = soft_clip(*s);
                let q = (sample * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
                bytes.extend_from_slice(&q.to_le_bytes());
            }
            if available_floats < CHUNK_FRAMES * 2 {
                bytes.resize(CHUNK_FRAMES * 4, 0);
            }
            if available_floats > 0 {
                self.buf.drain(..available_floats);
            }
            self.emitted_frames += CHUNK_FRAMES as u64;
            chunks.push(PcmChunk { pts_100ns, duration_100ns: CHUNK_DURATION_100NS, bytes });
        }
        chunks
    }

    pub fn emitted_frames(&self) -> u64 {
        self.emitted_frames
    }
}

/// Smooth soft limiter above 0.95 so mixing loud game + voice never wraps or hard-clips.
#[inline]
fn soft_clip(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    if x.abs() <= 0.95 {
        x
    } else {
        x.signum() * (0.95 + 0.05 * ((x.abs() - 0.95) / 0.05).tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waking_after_an_hour_keeps_both_memory_and_timestamps_bounded() {
        let mut mixer = AudioMixer::new(0);
        let chunks = mixer.drain_until(3_600_000_000_000, 0);
        assert!(chunks.len() <= 100);
        assert_eq!(chunks.last().unwrap().pts_100ns + CHUNK_DURATION_100NS, 36_000_000_000);
    }

    #[test]
    fn mixer_fills_silence_gaps_and_mixes_stereo_plus_mono_mic() {
        let epoch = 1_000_000_000u64;
        let mut mixer = AudioMixer::new(epoch);
        // 20 ms of game audio at t = 20 ms (after a 20 ms silent gap).
        mixer.push(
            &AudioPacket {
                at_ns: epoch + 20_000_000,
                samples: vec![0.25f32; CHUNK_FRAMES * 2],
                channels: 2,
                frames: CHUNK_FRAMES as u32,
            },
            1.0,
        );
        // 20 ms of mono mic at the same instant.
        mixer.push(
            &AudioPacket {
                at_ns: epoch + 20_000_000,
                samples: vec![0.25f32; CHUNK_FRAMES],
                channels: 1,
                frames: CHUNK_FRAMES as u32,
            },
            1.0,
        );
        let chunks = mixer.drain_until(epoch + 60_000_000, 0);
        assert_eq!(chunks.len(), 3, "60 ms -> 3 x 20 ms chunks");
        assert_eq!(chunks[0].pts_100ns, 0);
        assert_eq!(chunks[1].pts_100ns, 200_000);
        assert_eq!(chunks[2].pts_100ns, 400_000);
        // Chunk 0 (0..20ms): silence
        assert!(chunks[0].bytes.iter().all(|&b| b == 0));
        // Chunk 1 (20..40ms): 0.25 + 0.25 = 0.50 -> ~16384
        let sample = i16::from_le_bytes([chunks[1].bytes[0], chunks[1].bytes[1]]);
        assert!((sample - 16384).abs() <= 2, "got {sample}");
        // Chunk 2 (40..60ms): silence
        assert!(chunks[2].bytes.iter().all(|&b| b == 0));
    }
}
