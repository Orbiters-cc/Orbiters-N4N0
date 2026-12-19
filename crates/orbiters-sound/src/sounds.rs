//! The recipes: React Bits Sound Lab's "Reveal" (logo reveal: a swell into a warm chord) and "Rocker" (a sturdy
//! two-part click). Values as in React Bits' `reveal.ts` and `rocker.ts`, helpers (`blip`, `knock`, `chord`)
//! expanded. See NOTICE.md for React Bits' licence.
//!
//! Batch 1201 C round 8 (Enzo, 2026-12-03: "add new sounds to improve the feedbacks for the user"), the four
//! notification sounds he picked in Sound Lab, values as in React Bits' `glide.js`, `clasp.js`, `wink.js` and `notch.js`
//! (repository DavidHDev/react-bits, `src/sounds/js/`), the last with the controls his link set: [`SENT`] (request or
//! invite sent: "glide"), [`MESSAGE`] (a message received: "clasp"), [`BOOP`] (a boop received: "wink"), [`OTHER`] (any
//! other notification: "notch", pitch +6.5, tone −0.1, length 1.26×, space +0.53, variation 100 %, volume −2.5 dB, echo
//! 180 ms, feedback 11 %, mix 58 %, tone −100 %).

//! Batch 1211 (social): two more Sound Lab sounds — [`GROUP_PHOTO`] ("confetti") and [`WANT_TO_PLAY`] ("stardust",
//! pitch −3, tone +1, echo time 0.46 s, chorus mix 0.75 / rate 0.6 Hz / depth 0.87).

use crate::synth::{render_tuned, Chorus, Echo, Envelope, Filter, FilterKind, Layer, Ramp, Recipe, Reverb, Sound, Source, Tune, Wave};

const BELL: &[(f64, f64, f64)] = &[(1.0, 1.0, 1.0), (2.0, 0.08, 0.55), (3.0, 0.02, 0.35)];
const PLAIN: &[(f64, f64, f64)] = &[(1.0, 1.0, 1.0)];

const fn bell(freq: f64, at: f64, gain_db: f64, decay: f64) -> Layer {
    Layer {
        source: Source::Tone { freq: Ramp::Fixed(freq), wave: Wave::Sine, partials: BELL },
        at,
        gain_db,
        env: Envelope { attack: 0.004, rise: None, decay, curve: 6.0 },
        filters: &[],
        pan: None,
    }
}

/// Played when Orbiters appears in SteamVR.
pub const REVEAL: Recipe = Recipe {
    duration: 3.4,
    seed: 142,
    loudness_db: -15.0,
    lowpass: 8500.0,
    highpass: 30.0,
    drive: 0.08,
    reverb: Some(Reverb { mix: 0.3, decay: 2.6, predelay: 0.02, damp: 5000.0 }),
    layers: &[
        Layer {
            source: Source::PinkNoise,
            at: 0.0,
            gain_db: 0.0,
            env: Envelope { attack: 1.1, rise: Some(2.1), decay: 0.12, curve: 3.0 },
            filters: &[Filter { kind: FilterKind::Lowpass, freq: Ramp::Glide { from: 400.0, to: 3800.0, time: 1.1, curve: 0.7 }, q: 0.6 }],
            pan: None,
        },
        Layer {
            source: Source::Tone { freq: Ramp::Glide { from: 96.0, to: 58.0, time: 0.5, curve: 3.0 }, wave: Wave::Sine, partials: PLAIN },
            at: 1.12,
            gain_db: -6.0,
            env: Envelope { attack: 0.006, rise: None, decay: 1.2, curve: 5.0 },
            filters: &[],
            pan: None,
        },
        bell(293.66, 1.12, -4.0, 2.05),
        bell(440.0, 1.132, -5.5, 2.1),
        bell(587.33, 1.144, -7.0, 2.15),
        bell(739.99, 1.156, -8.5, 2.2),
    ],
};

/// A 3D picture's timer, each second it counts (Enzo 2026-12-03: "a soft tick per second"): one short, high, quiet sine, under a press's click.
pub const TICK: Recipe = Recipe {
    duration: 0.12,
    seed: 7,
    loudness_db: -27.0,
    lowpass: 7000.0,
    highpass: 200.0,
    drive: 0.0,
    reverb: Some(Reverb { mix: 0.08, decay: 0.25, predelay: 0.005, damp: 5000.0 }),
    layers: &[bell(1046.5, 0.0, 0.0, 0.05)],
};

/// The timer at zero, as the 3D picture starts: two notes a fifth apart, brighter and longer than [`TICK`], so the last beat is told from the others.
pub const BEAT: Recipe = Recipe {
    duration: 0.5,
    seed: 11,
    loudness_db: -21.0,
    lowpass: 8000.0,
    highpass: 200.0,
    drive: 0.0,
    reverb: Some(Reverb { mix: 0.15, decay: 0.5, predelay: 0.01, damp: 5000.0 }),
    layers: &[bell(1046.5, 0.0, -2.0, 0.22), bell(1567.98, 0.0, -4.0, 0.25)],
};

/// Played on a button press in the SteamVR overlay.
pub const ROCKER: Recipe = Recipe {
    duration: 0.1,
    seed: 36,
    loudness_db: -19.5,
    lowpass: 6000.0,
    highpass: 24.0,
    drive: 0.0,
    reverb: Some(Reverb { mix: 0.05, decay: 0.2, predelay: 0.01, damp: 5000.0 }),
    layers: &[
        Layer {
            source: Source::PinkNoise,
            at: 0.0,
            gain_db: -9.0,
            env: Envelope { attack: 0.0015, rise: None, decay: 0.012, curve: 6.0 },
            filters: &[
                Filter { kind: FilterKind::Bandpass, freq: Ramp::Fixed(700.0), q: 0.7 },
                Filter { kind: FilterKind::Lowpass, freq: Ramp::Fixed(1820.0), q: 0.5 },
            ],
            pan: None,
        },
        Layer {
            source: Source::Tone { freq: Ramp::Glide { from: 240.0, to: 190.0, time: 0.012, curve: 3.0 }, wave: Wave::Triangle, partials: PLAIN },
            at: 0.0,
            gain_db: -6.0,
            env: Envelope { attack: 0.002, rise: None, decay: 0.03, curve: 6.0 },
            filters: &[Filter { kind: FilterKind::Lowpass, freq: Ramp::Fixed(1200.0), q: 0.6 }],
            pan: None,
        },
        Layer {
            source: Source::PinkNoise,
            at: 0.032,
            gain_db: -12.0,
            env: Envelope { attack: 0.001, rise: None, decay: 0.006, curve: 6.0 },
            filters: &[
                Filter { kind: FilterKind::Bandpass, freq: Ramp::Fixed(1500.0), q: 0.9 },
                Filter { kind: FilterKind::Lowpass, freq: Ramp::Fixed(3900.0), q: 0.5 },
            ],
            pan: None,
        },
        Layer {
            source: Source::Tone { freq: Ramp::Glide { from: 820.0, to: 720.0, time: 0.01, curve: 3.0 }, wave: Wave::Sine, partials: PLAIN },
            at: 0.032,
            gain_db: -14.0,
            env: Envelope { attack: 0.0015, rise: None, decay: 0.02, curve: 6.0 },
            filters: &[],
            pan: None,
        },
    ],
};

const fn env(attack: f64, decay: f64, curve: f64) -> Envelope {
    Envelope { attack, rise: None, decay, curve }
}

const fn glide(from: f64, to: f64, time: f64, curve: f64) -> Ramp {
    Ramp::Glide { from, to, time, curve }
}

const fn tone(freq: Ramp, at: f64, gain_db: f64, env: Envelope) -> Layer {
    Layer { source: Source::Tone { freq, wave: Wave::Sine, partials: PLAIN }, at, gain_db, env, filters: &[], pan: None }
}

/// React Bits' `knock`: pink noise through a bandpass and a lowpass at 2.6 times it ("punch": no change at the default tune).
const fn knock(at: f64, gain_db: f64, env: Envelope, filters: &'static [Filter]) -> Layer {
    Layer { source: Source::PinkNoise, at, gain_db, env, filters, pan: None }
}

const fn pass(kind: FilterKind, freq: f64, q: f64) -> Filter {
    Filter { kind, freq: Ramp::Fixed(freq), q }
}

/// "glide": a short breath of noise rising through a bandpass, a soft tone gliding up under it.
pub const GLIDE: Recipe = Recipe {
    duration: 0.16,
    seed: 64,
    loudness_db: -20.0,
    lowpass: 7000.0,
    highpass: 200.0,
    drive: 0.0,
    reverb: Some(Reverb { mix: 0.06, decay: 0.25, predelay: 0.01, damp: 5000.0 }),
    layers: &[
        Layer {
            source: Source::PinkNoise,
            at: 0.0,
            gain_db: 0.0,
            env: Envelope { attack: 0.04, rise: Some(1.5), decay: 0.08, curve: 4.0 },
            filters: &[Filter { kind: FilterKind::Bandpass, freq: glide(1000.0, 1800.0, 0.1, 2.0), q: 0.9 }],
            pan: None,
        },
        tone(glide(600.0, 680.0, 0.03, 3.0), 0.03, -8.0, env(0.004, 0.06, 6.0)),
    ],
};

/// "clasp": two small clicks, low then higher, each a falling tone with a tap of noise.
pub const CLASP: Recipe = Recipe {
    duration: 0.12,
    seed: 31,
    loudness_db: -19.0,
    lowpass: 7000.0,
    highpass: 24.0,
    drive: 0.0,
    reverb: Some(Reverb { mix: 0.06, decay: 0.22, predelay: 0.01, damp: 5000.0 }),
    layers: &[
        tone(glide(500.0, 420.0, 0.012, 3.0), 0.0, 0.0, env(0.0015, 0.028, 6.0)),
        knock(0.0, -17.0, env(0.001, 0.006, 6.0), &[pass(FilterKind::Bandpass, 1100.0, 0.8), pass(FilterKind::Lowpass, 2860.0, 0.5)]),
        tone(glide(700.0, 610.0, 0.012, 3.0), 0.045, 0.0, env(0.0015, 0.035, 6.0)),
        knock(0.045, -19.0, env(0.001, 0.006, 6.0), &[pass(FilterKind::Bandpass, 1450.0, 0.8), pass(FilterKind::Lowpass, 3770.0, 0.5)]),
    ],
};

const WINK_BELL: &[(f64, f64, f64)] = &[(1.0, 1.0, 1.0), (2.0, 0.048, 0.55), (3.0, 0.012, 0.35)];

/// "wink": a quick upward chirp and a small bell on top.
pub const WINK: Recipe = Recipe {
    duration: 0.2,
    seed: 234,
    loudness_db: -20.0,
    lowpass: 8000.0,
    highpass: 24.0,
    drive: 0.0,
    reverb: Some(Reverb { mix: 0.1, decay: 0.35, predelay: 0.01, damp: 5000.0 }),
    layers: &[
        tone(glide(520.0, 1092.0, 0.045, 1.6), 0.0, 0.0, env(0.002, 0.05, 5.0)),
        Layer {
            source: Source::Tone { freq: Ramp::Fixed(1760.0), wave: Wave::Sine, partials: WINK_BELL },
            at: 0.035,
            gain_db: -10.0,
            env: env(0.004, 0.12, 6.0),
            filters: &[],
            pan: None,
        },
    ],
};

/// "notch": one short falling tick with a tap of noise and a low body.
pub const NOTCH: Recipe = Recipe {
    duration: 0.06,
    seed: 22,
    loudness_db: -21.0,
    lowpass: 7000.0,
    highpass: 24.0,
    drive: 0.0,
    reverb: Some(Reverb { mix: 0.04, decay: 0.14, predelay: 0.01, damp: 5000.0 }),
    layers: &[
        tone(glide(920.0, 780.0, 0.006, 3.0), 0.0, 0.0, env(0.0012, 0.022, 6.0)),
        knock(0.0, -14.0, env(0.0012, 0.006, 6.0), &[pass(FilterKind::Bandpass, 1350.0, 1.0), pass(FilterKind::Lowpass, 3510.0, 0.5)]),
        tone(glide(380.0, 360.0, 0.025, 3.0), 0.0, -17.0, env(0.0015, 0.02, 6.0)),
    ],
};

const CONFETTI_SPARK: &[(f64, f64, f64)] = &[(1.0, 1.0, 1.0), (2.76, 0.024, 0.4), (5.4, 0.006, 0.22)];
const STARDUST_CHIME: &[(f64, f64, f64)] = &[(1.0, 1.0, 1.0), (2.76, 0.05, 0.35)];

const fn spark(freq: f64, at: f64, gain_db: f64, pan: f64, decay: f64) -> Layer {
    Layer {
        source: Source::Tone { freq: Ramp::Fixed(freq), wave: Wave::Sine, partials: CONFETTI_SPARK },
        at,
        gain_db,
        env: env(0.0025, decay, 6.0),
        filters: &[],
        pan: Some(pan),
    }
}

const fn chime(freq: f64, at: f64, gain_db: f64, pan: f64, attack: f64, decay: f64) -> Layer {
    Layer {
        source: Source::Tone { freq: Ramp::Fixed(freq), wave: Wave::Sine, partials: STARDUST_CHIME },
        at,
        gain_db,
        env: env(attack, decay, 6.0),
        filters: &[],
        pan: Some(pan),
    }
}

/// "confetti": a crisp pop and a scatter of panned bell sparkles (`confetti.js` in React Bits Sound Lab).
pub const CONFETTI: Recipe = Recipe {
    duration: 1.1,
    seed: 254,
    loudness_db: -17.5,
    lowpass: 7000.0,
    highpass: 24.0,
    drive: 0.0,
    reverb: Some(Reverb { mix: 0.25, decay: 0.9, predelay: 0.01, damp: 7000.0 }),
    layers: &[
        tone(glide(900.0, 300.0, 0.015, 3.0), 0.0, -2.0, env(0.001, 0.03, 6.0)),
        knock(0.0, -8.0, env(0.001, 0.012, 6.0), &[pass(FilterKind::Bandpass, 1200.0, 0.6), pass(FilterKind::Lowpass, 3120.0, 0.5)]),
        spark(1760.0, 0.3618, -10.8031, 0.7314, 0.1255),
        spark(1318.51, 0.4546, -14.9015, -0.491, 0.09),
        spark(1174.66, 0.3749, -15.6516, 0.0775, 0.1615),
        spark(1318.51, 0.5967, -9.7022, 0.7824, 0.0885),
        spark(987.77, 0.2201, -12.6418, -0.7262, 0.1199),
        spark(1479.98, 0.5125, -15.4933, 0.4301, 0.1499),
        spark(1318.51, 0.533, -12.5702, -0.7265, 0.0703),
        spark(1760.0, 0.2519, -10.0146, -0.5129, 0.0633),
        spark(880.0, 0.1756, -12.8025, -0.2189, 0.1581),
    ],
};

/// "stardust": a warm shower of panned chimes (`stardust.js` in React Bits Sound Lab).
pub const STARDUST: Recipe = Recipe {
    duration: 1.8,
    seed: 141,
    loudness_db: -18.0,
    lowpass: 8000.0,
    highpass: 400.0,
    drive: 0.0,
    reverb: Some(Reverb { mix: 0.35, decay: 1.8, predelay: 0.01, damp: 6500.0 }),
    layers: &[
        chime(1046.5, 0.0219, -14.5874, 0.0101, 0.0174, 0.3864),
        chime(1174.66, 0.0798, -11.5649, 0.1228, 0.0178, 0.5263),
        chime(1760.0, 0.1838, -12.0228, 0.3517, 0.0189, 0.3602),
        chime(880.0, 0.2851, -11.6225, -0.3872, 0.013, 0.3631),
        chime(1046.5, 0.3713, -13.715, -0.0991, 0.0165, 0.4476),
        chime(1174.66, 0.5157, -12.2489, 0.4961, 0.0126, 0.498),
        chime(1046.5, 0.6233, -17.0964, -0.6669, 0.02, 0.3303),
        chime(1318.51, 0.7365, -17.1522, -0.0364, 0.0177, 0.4837),
        chime(1046.5, 0.8794, -18.5495, 0.6905, 0.0127, 0.41),
        chime(1046.5, 1.0, -19.0983, 0.2567, 0.0171, 0.3607),
    ],
};

/// A notification sound: a recipe, the tune it is rendered with, and what Sound Lab does at play (Volume, Variation: a
/// random detune of up to `variation` × 80 cents each time).
#[derive(Clone, Copy, Debug)]
pub struct Notification {
    pub recipe: &'static Recipe,
    pub tune: Tune,
    pub volume_db: f64,
    pub variation: f64,
}

impl Notification {
    /// Rendered once (the volume in it); see [`Notification::played`] for each play.
    pub fn render(&self, rate: u32) -> Sound {
        render_tuned(self.recipe, &self.tune, rate).louder(self.volume_db)
    }

    /// What one play sounds like: `rendered`, detuned by `random` (0 … 1) as Sound Lab's Variation does.
    pub fn played(&self, rendered: &Sound, random: f64) -> Sound {
        if self.variation <= 0.0 {
            return rendered.clone();
        }
        rendered.detuned((random.clamp(0.0, 1.0) * 2.0 - 1.0) * self.variation * 80.0)
    }
}

/// A request or invite sent: "glide".
pub const SENT: Notification = Notification { recipe: &GLIDE, tune: Tune::DEFAULT, volume_db: 0.0, variation: 0.0 };
/// A message received: "clasp".
pub const MESSAGE: Notification = Notification { recipe: &CLASP, tune: Tune::DEFAULT, volume_db: 0.0, variation: 0.0 };
/// A boop received: "wink".
pub const BOOP: Notification = Notification { recipe: &WINK, tune: Tune::DEFAULT, volume_db: 0.0, variation: 0.0 };
/// Any other notification: "notch" as Enzo tuned it.
pub const OTHER: Notification = Notification {
    recipe: &NOTCH,
    tune: Tune { pitch: 6.5, tone: -0.1, length: 1.26, space: 0.53, echo: Some(Echo { time: 0.18, feedback: 0.11, mix: 0.58, tone: -1.0 }), chorus: None },
    volume_db: -2.5,
    variation: 1.0,
};
/// N4N0's microphone opens (batch 1228 N3: "it's hard to tell when it's listening"): the timer's soft tick, a fifth up.
/// little louder.
pub const LISTEN_OPEN: Notification = Notification { recipe: &TICK, tune: Tune { pitch: 7.0, ..Tune::DEFAULT }, volume_db: 0.0, variation: 0.0 };
/// N4N0's microphone closes: the same tick, a fourth down.
pub const LISTEN_CLOSE: Notification = Notification { recipe: &TICK, tune: Tune { pitch: -5.0, ..Tune::DEFAULT }, volume_db: 0.0, variation: 0.0 };
/// A group photo announcement received: "confetti".
pub const GROUP_PHOTO: Notification = Notification { recipe: &CONFETTI, tune: Tune::DEFAULT, volume_db: 0.0, variation: 0.0 };
/// A "want to play with you" ping received: "stardust" with pitch −3, tone +1, echo time 0.46 s, chorus mix 0.75 / rate 0.6 Hz / depth 0.87.
pub const WANT_TO_PLAY: Notification = Notification {
    recipe: &STARDUST,
    tune: Tune {
        pitch: -3.0,
        tone: 1.0,
        length: 1.0,
        space: 0.0,
        echo: Some(Echo { time: 0.46, feedback: 0.35, mix: 0.25, tone: 0.0 }),
        chorus: Some(Chorus { mix: 0.75, rate: 0.6, depth: 0.87 }),
    },
    volume_db: 0.0,
    variation: 0.0,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::render;

    fn stats(s: &crate::synth::Sound) -> (f32, f32) {
        let peak = s.frames.iter().flat_map(|f| f.iter()).fold(0f32, |m, v| m.max(v.abs()));
        let rms = (s.frames.iter().flat_map(|f| f.iter()).map(|v| v * v).sum::<f32>() / (s.frames.len() * 2) as f32).sqrt();
        (peak, rms)
    }

    #[test]
    fn reveal_and_rocker_last_as_long_as_react_bits_renders() {
        // React Bits' exports at 48 kHz: reveal 4.644 s, rocker 0.203 s.
        let reveal = render(&REVEAL, 48_000);
        let rocker = render(&ROCKER, 48_000);
        assert!((reveal.seconds() - 4.644).abs() < 0.25, "reveal {}", reveal.seconds());
        assert!((rocker.seconds() - 0.203).abs() < 0.05, "rocker {}", rocker.seconds());
        for s in [&reveal, &rocker] {
            let (peak, rms) = stats(s);
            assert!(peak <= 0.892 && peak > 0.05 && rms > 0.005, "peak {peak} rms {rms}");
        }
        // Stereo comes from the reverb only: the channels differ, but not by much.
        let diff = reveal.frames.iter().map(|f| (f[0] - f[1]).abs()).fold(0f32, f32::max);
        assert!(diff > 1e-4, "{diff}");
    }

    /// FNV-1a of a sound's samples (the generator example prints it too): what the notification sounds' render must stay (a change is deliberate: update it here).
    fn fingerprint(s: &crate::synth::Sound) -> u64 {
        s.frames.iter().flat_map(|f| f.iter()).flat_map(|v| v.to_bits().to_le_bytes()).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
    }

    /// Batch 1201 C round 8: the four notification sounds render as Sound Lab does (its lengths at 48 kHz, peaks under
    /// −1 dBFS, not silent), and always the same samples.
    #[test]
    fn the_notification_sounds_are_what_they_were() {
        let all = [("sent", SENT), ("message", MESSAGE), ("boop", BOOP), ("other", OTHER)];
        let got: Vec<(&str, u64, f64)> = all.iter().map(|(name, n)| {
            let s = n.render(48_000);
            let (peak, rms) = stats(&s);
            assert!(peak <= 0.892 && peak > 0.05 && rms > 0.003, "{name}: peak {peak} rms {rms}");
            (*name, fingerprint(&s), s.seconds())
        }).collect();
        // Sound Lab's own renders (Chromium's Web Audio, 2026-12-03: see docs/notification-sounds.md) last this long.
        for ((name, _, seconds), expected) in got.iter().zip([0.2790, 0.2886, 0.4043, 0.7569]) {
            assert!((seconds - expected).abs() < 0.002, "{name}: {seconds} s");
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        const KNOWN: [u64; 4] = [1985919994445251687, 8500852090119355369, 3610528245900726900, 9957862039059815157];
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        const KNOWN: [u64; 4] = [1985919994445251687, 7832135946121135202, 12530306231391602070, 13758757452256635733];
        assert_eq!(got.iter().map(|g| g.1).collect::<Vec<_>>(), KNOWN, "{got:?}");
    }

    /// N4N0's microphone opening and closing: short, quiet, told apart by pitch (the opening higher).
    #[test]
    fn the_microphone_s_sounds_are_short_and_quiet() {
        for n in [LISTEN_OPEN, LISTEN_CLOSE] {
            let s = n.render(48_000);
            let (peak, rms) = stats(&s);
            assert!(s.seconds() < 0.3, "{}", s.seconds());
            assert!(peak > 0.005 && peak < 0.3, "peak {peak} rms {rms}");
        }
        assert_ne!(fingerprint(&LISTEN_OPEN.render(48_000)), fingerprint(&LISTEN_CLOSE.render(48_000)));
    }

    /// Variation detunes each play a little (up to 80 cents), the middle of the range not at all.
    #[test]
    fn variation_detunes_each_play() {
        let base = OTHER.render(48_000);
        assert_eq!(OTHER.played(&base, 0.5).frames.len(), base.frames.len());
        let up = OTHER.played(&base, 1.0);
        let down = OTHER.played(&base, 0.0);
        assert!(up.frames.len() < base.frames.len() && down.frames.len() > base.frames.len());
        let ratio = base.frames.len() as f64 / up.frames.len() as f64;
        assert!((ratio - 2f64.powf(80.0 / 1200.0)).abs() < 0.01, "{ratio}");
        assert_eq!(SENT.played(&SENT.render(48_000), 0.9).frames, SENT.render(48_000).frames, "no variation: as rendered");
    }

    #[test]
    fn the_timer_s_last_beat_is_told_from_its_ticks() {
        let (tick, beat) = (render(&TICK, 48_000), render(&BEAT, 48_000));
        let ((tp, _), (bp, _)) = (stats(&tick), stats(&beat));
        assert!(tp <= 0.892 && tp > 0.01 && bp <= 0.892, "tick {tp} beat {bp}");
        // Louder and longer: the beat is what says "now".
        assert!(bp > tp && beat.seconds() > tick.seconds() * 1.5, "tick {tp} {}s, beat {bp} {}s", tick.seconds(), beat.seconds());
    }

    #[test]
    fn rendering_is_deterministic() {
        assert_eq!(render(&ROCKER, 48_000).frames, render(&ROCKER, 48_000).frames);
    }

    #[test]
    fn group_photo_and_want_to_play_render_cleanly_in_stereo() {
        for (name, n, min_s, max_s) in [
            ("group_photo", GROUP_PHOTO, 0.8, 2.5),
            ("want_to_play", WANT_TO_PLAY, 1.5, 6.0),
        ] {
            let s = n.render(48_000);
            assert!(s.frames.iter().all(|f| f[0].is_finite() && f[1].is_finite()), "{name}: non-finite sample");
            let (peak, rms) = stats(&s);
            assert!(peak <= 0.90 && peak > 0.05 && rms > 0.002, "{name}: peak {peak} rms {rms}");
            assert!(s.seconds() >= min_s && s.seconds() <= max_s, "{name}: {} s", s.seconds());
            let stereo_diff = s.frames.iter().map(|f| (f[0] - f[1]).abs()).fold(0f32, f32::max);
            assert!(stereo_diff > 0.01, "{name}: expected genuine stereo spread, got {stereo_diff}");
            assert_eq!(s.frames, n.render(48_000).frames, "{name}: must be deterministic");
        }
    }
}
