//! Opus both ways: the microphone in 20 ms frames to packets, RTP packets back to sound, with loss covered by the next
//! packet's inband FEC and by packet loss concealment.
//!
//! Silence is hardly sent: once nothing was heard for 200 ms (muted, or below what anyone hears), one byte says so three
//! times, then once a second, and [`Listener`] plays silence of that length meanwhile. The packets' timestamps keep the time
//! that went by. Only where the other side does the same (`protocol::leaves_silence_out`): earlier versions are sent every frame.

use audiopus::coder::{Decoder, Encoder};
use audiopus::{Application, Bitrate, Channels, SampleRate, Signal};

/// Samples a second (mono).
pub const RATE: usize = 48_000;
/// One 20 ms frame.
pub const FRAME: usize = RATE / 50;
/// The voice's bitrate on a good way (`rate` lowers it): measured, 32 kbit/s is close to it (ViSQOL 4.0 to 4.2) and 96 adds less than 0.1 more.
pub const BITRATE: i32 = 64_000;
/// The loss Opus prepares its FEC for (percent).
const EXPECTED_LOSS: u8 = 10;
/// Gaps up to this many frames are concealed; longer ones are left silent.
const MAX_CONCEALED: u16 = 10;
/// The largest packet a frame can make.
const MAX_PACKET: usize = 1500;
/// The encoder's effort (0 to 10): 6 sounds as good for a voice at this bitrate for about half of 10's CPU.
const COMPLEXITY: u8 = 6;

/// A frame whose peak is below this is silence (-60 dBFS: under any room's own noise once it is played).
const SILENCE: f32 = 0.001;
/// Frames of silence sent as they are before they are left out (the voice's end, and a pause between words).
const HOLD: u32 = 10;
/// How often silence is said again (frames), after the first [`SAID`] times.
const SAY_AGAIN: u32 = 50;
const SAID: u32 = 3;
/// What says it: an Opus packet of 20 ms with nothing in it (its first byte alone).
const SILENT_PACKET: [u8; 1] = [15 << 3];
/// Silence made up at most for one gap in the timestamps (frames).
const MOST_SILENCE: u32 = 50;

/// One packet to send.
pub struct Sent<'a> {
    pub data: &'a [u8],
    pub peak: f32,
    /// Frames of silence before it that are not sent.
    pub left_out: u32,
}

/// Cuts any sound into 20 ms frames and encodes them.
pub struct FrameEncoder {
    encoder: Encoder,
    pending: Vec<f32>,
    packet: Vec<u8>,
    /// Discontinuous transmission, on while muted: silence then costs a byte or two a frame.
    dtx: bool,
    /// Silence is left out.
    sparing: bool,
    /// Frames of silence in a row, and those of them left out since the last packet.
    quiet: u32,
    left_out: u32,
}

impl FrameEncoder {
    pub fn new(sparing: bool) -> anyhow::Result<Self> {
        let mut encoder = Encoder::new(SampleRate::Hz48000, Channels::Mono, Application::Voip)?;
        encoder.set_bitrate(Bitrate::BitsPerSecond(BITRATE))?;
        encoder.set_complexity(COMPLEXITY)?;
        // Always a voice: Opus need not guess (and never switches to its music mode on a laugh).
        encoder.set_signal(Signal::Voice)?;
        encoder.set_inband_fec(true)?;
        encoder.set_packet_loss_perc(EXPECTED_LOSS)?;
        Ok(Self { encoder, pending: Vec::with_capacity(FRAME * 2), packet: vec![0; MAX_PACKET], dtx: false, sparing, quiet: 0, left_out: 0 })
    }

    /// Bits a second from the next frame on.
    pub fn set_bitrate(&mut self, bitrate: i32) {
        let _ = self.encoder.set_bitrate(Bitrate::BitsPerSecond(bitrate));
    }

    /// Adds `samples`; `packet` gets each whole frame encoded, with the frame's peak (0 when `muted`: silence is sent).
    pub fn push(&mut self, samples: &[f32], muted: bool, mut packet: impl FnMut(Sent)) {
        self.pending.extend_from_slice(samples);
        if muted != self.dtx && self.encoder.set_dtx(muted).is_ok() {
            self.dtx = muted;
        }
        let mut start = 0;
        while self.pending.len() - start >= FRAME {
            let frame = &mut self.pending[start..start + FRAME];
            start += FRAME;
            let peak = if muted {
                frame.fill(0.0);
                0.0
            } else {
                frame.iter().fold(0.0f32, |m, v| m.max(v.abs())).min(1.0)
            };
            self.quiet = if peak < SILENCE { self.quiet.saturating_add(1) } else { 0 };
            if self.sparing && self.quiet > HOLD {
                // Not encoded either: the encoder goes on from the last frame the other side decoded.
                let n = self.quiet - HOLD;
                if n <= SAID || n % SAY_AGAIN == 0 {
                    packet(Sent { data: &SILENT_PACKET, peak: 0.0, left_out: std::mem::take(&mut self.left_out) });
                } else {
                    self.left_out += 1;
                }
                continue;
            }
            match self.encoder.encode_float(frame, &mut self.packet) {
                Ok(n) => packet(Sent { data: &self.packet[..n], peak, left_out: std::mem::take(&mut self.left_out) }),
                Err(e) => eprintln!("call: opus encode: {e}"),
            }
        }
        self.pending.drain(..start);
    }
}

/// Decodes the other side's packets in RTP order: late or repeated packets are dropped, a short gap is filled from
/// the next packet's FEC (its last frame) and by concealment (the frames before).
/// Packets this many numbers behind the next one are late (dropped); farther behind, the sender started again.
const LATE: i16 = 32;

pub struct FrameDecoder {
    decoder: Decoder,
    next: Option<u16>,
    frame: Vec<f32>,
    /// Frames rebuilt from FEC and concealed since the start (a check of the loopback).
    pub recovered: u32,
    pub concealed: u32,
}

impl FrameDecoder {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self { decoder: Decoder::new(SampleRate::Hz48000, Channels::Mono)?, next: None, frame: vec![0.0; FRAME * 6], recovered: 0, concealed: 0 })
    }

    /// The next packet is numbered `sequence`: nothing before it is missed.
    fn follow(&mut self, sequence: u16) {
        self.next = Some(sequence);
    }

    /// Decodes the packet numbered `sequence` into `out`.
    pub fn packet(&mut self, sequence: u16, payload: &[u8], out: &mut Vec<f32>) {
        let gap = match self.next {
            Some(next) => {
                let ahead = sequence.wrapping_sub(next) as i16;
                if (-LATE..0).contains(&ahead) {
                    // A packet that came late: its frame was concealed already.
                    return;
                }
                // Far behind: the other side started its numbers again (a restarted stream). Taken as a new start,
                // or every packet would be "late" until the numbers climbed back, up to 11 minutes (SWEEP-17).
                if ahead < 0 {
                    0
                } else {
                    ahead as u16
                }
            }
            None => 0,
        };
        self.next = Some(sequence.wrapping_add(1));
        if payload.is_empty() {
            // Padding only.
            return;
        }
        if (1..=MAX_CONCEALED).contains(&gap) {
            for _ in 1..gap {
                self.decode(None, false, FRAME, out);
                self.concealed += 1;
            }
            self.decode(Some(payload), true, FRAME, out);
            self.recovered += 1;
        }
        let len = self.frame.len();
        self.decode(Some(payload), false, len, out);
    }

    fn decode(&mut self, payload: Option<&[u8]>, fec: bool, samples: usize, out: &mut Vec<f32>) {
        let packet = match payload.map(audiopus::packet::Packet::try_from) {
            Some(Ok(p)) => Some(p),
            Some(Err(_)) => return,
            None => None,
        };
        let Ok(signals) = audiopus::MutSignals::try_from(&mut self.frame[..samples]) else { return };
        match self.decoder.decode_float(packet, signals, fec) {
            Ok(n) => out.extend_from_slice(&self.frame[..n]),
            Err(e) => eprintln!("call: opus decode: {e}"),
        }
    }
}

/// What the other side sends, as one unbroken sound: its packets decoded, and silence where it says there is none to hear. The
/// speaker's buffer never runs dry over a pause, so the first word after it is as steady as any.
pub struct Listener {
    pub decoder: FrameDecoder,
    /// The timestamp of the newest packet.
    newest: Option<u32>,
    /// The other side said it is silent.
    quiet: bool,
    /// Frames of silence played ahead of its packets.
    ahead: u32,
}

impl Listener {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self { decoder: FrameDecoder::new()?, newest: None, quiet: false, ahead: 0 })
    }

    pub fn quiet(&self) -> bool {
        self.quiet
    }

    /// One more frame of the silence said, when its time came and no packet did.
    pub fn silence(&mut self, out: &mut Vec<f32>) {
        if self.quiet {
            self.ahead += 1;
            out.resize(out.len() + FRAME, 0.0);
        }
    }

    /// Frames of silence given too many, once the voice is back: to be taken from the end of what waits to be played, or each pause
    /// would leave the voice a little later.
    #[must_use]
    pub fn packet(&mut self, sequence: u16, timestamp: u32, payload: &[u8], out: &mut Vec<f32>) -> u32 {
        let silent = payload.len() == 1;
        // Frames since the newest packet, this one's included (none: a late or repeated one).
        let steps = self.newest.map_or(1, |newest| timestamp.wrapping_sub(newest) as i32 / FRAME as i32);
        if steps <= 0 && steps > -i32::from(LATE) {
            if !silent {
                self.decoder.packet(sequence, payload, out);
            }
            return 0;
        }
        self.newest = Some(timestamp);
        if self.quiet {
            // Between the two: silence, less what was played of it already.
            let between = (steps.max(1) - 1) as u32;
            out.resize(out.len() + between.saturating_sub(self.ahead).min(MOST_SILENCE) as usize * FRAME, 0.0);
            self.ahead = self.ahead.saturating_sub(between);
        }
        if silent {
            if self.ahead > 0 {
                self.ahead -= 1;
            } else {
                out.resize(out.len() + FRAME, 0.0);
            }
            self.decoder.follow(sequence.wrapping_add(1));
            self.quiet = true;
            return 0;
        }
        if std::mem::take(&mut self.quiet) {
            // What was lost since was silence.
            self.decoder.follow(sequence);
        }
        let from = out.len();
        self.decoder.packet(sequence, payload, out);
        // An earlier version refreshes its silence now and then: played already too, if silence is ahead.
        if self.ahead > 0 && out.len() >= from + FRAME && out[from..].iter().all(|v| v.abs() < SILENCE) {
            out.truncate(out.len() - FRAME);
            self.ahead -= 1;
            return 0;
        }
        std::mem::take(&mut self.ahead)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, offset: usize) -> Vec<f32> {
        (offset..offset + n).map(|i| 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin()).collect()
    }

    fn packets(frames: usize) -> Vec<Vec<u8>> {
        let mut encoder = FrameEncoder::new(false).unwrap();
        let mut out = Vec::new();
        // Odd chunk sizes, as a microphone gives them.
        let sound = tone(frames * FRAME, 0);
        for chunk in sound.chunks(441) {
            encoder.push(chunk, false, |p| {
                assert!(p.peak <= 0.5 + 1e-6);
                out.push(p.data.to_vec());
            });
        }
        out
    }

    /// SWEEP-17: after the other side's numbers jump back (a restarted stream), what it sends is heard again at once; a
    /// packet a few numbers late is still dropped.
    #[test]
    fn a_stream_that_starts_its_numbers_again_is_heard() {
        let packets = packets(30);
        let mut decoder = FrameDecoder::new().unwrap();
        let mut out = Vec::new();
        for (i, p) in packets[..10].iter().enumerate() {
            decoder.packet(1000 + i as u16, p, &mut out);
        }
        let heard = out.len();
        decoder.packet(1005, &packets[5], &mut out);
        assert_eq!(out.len(), heard, "a late packet is dropped");
        for (i, p) in packets[10..20].iter().enumerate() {
            decoder.packet(5 + i as u16, p, &mut out);
        }
        assert!(out.len() >= heard + 10 * FRAME, "the restarted stream is heard: {} after {heard}", out.len());
    }

    #[test]
    fn frames_are_20_ms_at_about_64_kbit() {
        let packets = packets(50);
        assert_eq!(packets.len(), 50);
        let bits: usize = packets.iter().map(|p| p.len() * 8).sum();
        assert!((40_000..80_000).contains(&bits), "{bits} bit/s");
    }

    #[test]
    fn muted_frames_are_silent_and_small() {
        let mut encoder = FrameEncoder::new(false).unwrap();
        let mut sizes = Vec::new();
        encoder.push(&tone(FRAME * 50, 0), true, |p| {
            assert_eq!((p.peak, p.left_out), (0.0, 0));
            sizes.push(p.data.len());
        });
        assert_eq!(sizes.len(), 50);
        // Discontinuous transmission starts after 200 ms of silence: a byte a frame, a refresh every 400 ms.
        let after: usize = sizes[10..].iter().sum();
        assert!(after <= 40 * 3, "{sizes:?}");
    }

    #[test]
    fn losses_keep_the_timeline() {
        let packets = packets(30);
        let mut decoder = FrameDecoder::new().unwrap();
        let mut out = Vec::new();
        for (i, p) in packets.iter().enumerate() {
            // Lose 10, 20 and 21; deliver 5 twice and 25 late (after 26).
            if [10, 20, 21, 25].contains(&i) {
                continue;
            }
            // Numbered across the wrap.
            let number = |i: usize| (i as u16).wrapping_add(65_530);
            decoder.packet(number(i), p, &mut out);
            if i == 5 {
                decoder.packet(number(i), p, &mut out);
            }
            if i == 26 {
                decoder.packet(number(25), &packets[25], &mut out);
            }
        }
        // 30 frames sent, the late one played as lost: the timeline is whole.
        assert_eq!(out.len(), 30 * FRAME);
        assert_eq!((decoder.recovered, decoder.concealed), (3, 1));
        let rms = (out[FRAME * 2..].iter().map(|v| v * v).sum::<f32>() / (out.len() - FRAME * 2) as f32).sqrt();
        assert!((0.25..0.45).contains(&rms), "rms {rms}");
    }

    /// A second of voice, `pause` frames of silence and a second of voice, as `(sequence, timestamp, payload)`.
    fn with_a_pause(pause: usize) -> Vec<(u16, u32, Vec<u8>)> {
        let mut encoder = FrameEncoder::new(true).unwrap();
        let mut sound = tone(50 * FRAME, 0);
        sound.resize((50 + pause) * FRAME, 0.0004);
        sound.extend(tone(50 * FRAME, 0));
        let (mut out, mut at) = (Vec::new(), u32::MAX - 5000);
        encoder.push(&sound, false, |p| {
            at = at.wrapping_add((p.left_out + 1) * FRAME as u32);
            out.push((65_500u16.wrapping_add(out.len() as u16), at, p.data.to_vec()));
        });
        out
    }

    /// Batch 1237: ten seconds of silence cost a packet a second, and are heard as long as they were, whether silence was played
    /// meanwhile or only made up when the voice came back, and with packets lost.
    #[test]
    fn silence_is_left_out_and_heard_whole() {
        let packets = with_a_pause(500);
        assert!(packets.len() <= 100 + HOLD as usize + 13, "{} packets", packets.len());
        for (playing, lost) in [(true, None), (false, None), (true, Some(62)), (true, Some(66))] {
            let mut listener = Listener::new().unwrap();
            let (mut out, mut played) = (Vec::new(), packets[0].1);
            for (i, (sequence, timestamp, payload)) in packets.iter().enumerate() {
                // The speaker's clock: silence for each frame that passes without a packet, one of them too many.
                while playing && listener.quiet() && timestamp.wrapping_sub(played) as i32 >= 0 {
                    listener.silence(&mut out);
                    played = played.wrapping_add(FRAME as u32);
                }
                played = timestamp.wrapping_add(FRAME as u32);
                if lost != Some(i) {
                    let before = out.len();
                    let over = listener.packet(*sequence, *timestamp, payload, &mut out) as usize * FRAME;
                    assert!(out[before - over..before].iter().all(|&v| v == 0.0), "only silence is taken back");
                    out.drain(before - over..before);
                }
            }
            let frames = out.len() / FRAME;
            assert!((600..=600 + usize::from(lost.is_some())).contains(&frames), "{frames} frames, playing {playing}, lost {lost:?}");
            assert!(out[70 * FRAME..540 * FRAME].iter().all(|v| v.abs() < 0.001));
            let last = &out[out.len() - 40 * FRAME..];
            let rms = (last.iter().map(|v| v * v).sum::<f32>() / last.len() as f32).sqrt();
            assert!((0.3..0.4).contains(&rms), "the voice is back: {rms}");
        }
    }

    /// A pause between words is sent as it is, and so is anything a person could hear.
    #[test]
    fn what_can_be_heard_is_sent() {
        assert_eq!(with_a_pause(HOLD as usize).len(), 100 + HOLD as usize);
        let mut encoder = FrameEncoder::new(true).unwrap();
        let mut sent = 0;
        encoder.push(&tone(100 * FRAME, 0).iter().map(|v| v * 0.004).collect::<Vec<_>>(), false, |_| sent += 1);
        assert_eq!(sent, 100, "a sound at -54 dBFS");
    }

    /// An earlier version, muted, sends a byte every frame: heard as silence of the same length, whichever comes first, its packet or
    /// the time for it.
    #[test]
    fn an_earlier_versions_silence_is_heard_whole() {
        let mut encoder = FrameEncoder::new(false).unwrap();
        let mut packets = Vec::new();
        encoder.push(&tone(FRAME * 200, 0), true, |p| packets.push(p.data.to_vec()));
        let mut listener = Listener::new().unwrap();
        let mut out = Vec::new();
        for (i, p) in packets.iter().enumerate() {
            if i % 3 == 0 {
                listener.silence(&mut out);
            }
            assert_eq!(listener.packet(i as u16, i as u32 * FRAME as u32, p, &mut out), 0);
        }
        assert!((200..=201).contains(&(out.len() / FRAME)), "{}", out.len() / FRAME);
    }
}
