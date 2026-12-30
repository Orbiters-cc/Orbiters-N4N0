//! What a mouth does for what is said: from the sound of a voice to how much of each of VRChat's fifteen visemes shows, a hundred times a
//! second. Nothing of the sound outlives the thirty milliseconds one look at it takes.
//!
//! There is no learnt model in it. A vowel is known by where the mouth resonates: the published averages of the first three formants of
//! American English vowels (Peterson and Barney, 1952), for four lengths of a throat, make the spectra the sound is compared with
//! ([`Ear::new`]); a hiss is known by how high it is, and closed lips by how little is left of a voice between two vowels.
//!
//! Whether anybody speaks at all is known by the pitch: a voice repeats itself, eighty to four hundred times a second, and a breath, a fan and a key
//! that is pressed do not. A hiss is a part of speech only right beside that. How loud it has to be, and how far it opens the mouth, goes by how loud
//! this person usually is ([`Ear::usual`]), and never by what was loudest of late: that made a word of every breath in a quiet room (2026-12-30).
use crate::format::{Character, HumanBone, ShapeAt};
use crate::rig::Shaped;
use std::f32::consts::PI;

/// The sound it takes: one channel, so many samples a second.
pub const RATE: u32 = 16_000;
pub const VISEMES: usize = 15;
/// VRChat's order.
pub const SIL: usize = 0;
pub const PP: usize = 1;
const FF: usize = 2;
const DD: usize = 4;
const CH: usize = 6;
const SS: usize = 7;
const NN: usize = 8;
/// This one and those after it open the mouth: they are vowels, or nearly.
pub const RR: usize = 9;
pub const AA: usize = 10;
const E: usize = 11;
const IH: usize = 12;
const OH: usize = 13;
pub const OU: usize = 14;
/// How far each opens a mouth, for one with nothing else to show them by.
const OPENS: [f32; VISEMES] = [0.0, 0.0, 0.1, 0.2, 0.25, 0.3, 0.2, 0.1, 0.2, 0.3, 1.0, 0.6, 0.4, 0.7, 0.35];

/// Samples looked at at once, how often, and the transform they go through (twice as long: what repeats in them is read off it too).
const LOOK: usize = 512;
const HOP: usize = 160;
const LONG: usize = 1024;
const BANDS: usize = 26;
/// Bands a voice's shape is read from (above are hisses), and into how many numbers.
const VOICE: usize = 22;
const SHAPE: usize = 9;
const FORMANTS: &[(usize, [f32; 3])] = &[
    (AA, [730.0, 1090.0, 2440.0]),
    (AA, [660.0, 1720.0, 2410.0]),
    (AA, [640.0, 1190.0, 2390.0]),
    (E, [530.0, 1840.0, 2480.0]),
    (E, [450.0, 2050.0, 2600.0]),
    (IH, [270.0, 2290.0, 3010.0]),
    (IH, [390.0, 1990.0, 2550.0]),
    (OH, [570.0, 840.0, 2410.0]),
    (OH, [450.0, 800.0, 2500.0]),
    (OU, [300.0, 870.0, 2240.0]),
    (OU, [440.0, 1020.0, 2240.0]),
    (OU, [320.0, 1300.0, 2300.0]),
    (RR, [490.0, 1350.0, 1690.0]),
    (RR, [330.0, 1060.0, 1380.0]),
    // Through the nose.
    (NN, [260.0, 1100.0, 2300.0]),
    (NN, [260.0, 1500.0, 2500.0]),
];
/// Throats: a long one to a child's, as how much higher everything sounds.
const THROATS: [f32; 4] = [0.95, 1.07, 1.2, 1.35];

type Of = [f32; SHAPE];

/// A sound the voice is compared with.
struct Known {
    viseme: usize,
    throat: usize,
    of: Of,
}

/// Hears a voice.
pub struct Ear {
    /// The last [`LOOK`] samples, round and round, and how many came since the last look.
    last: [f32; LOOK],
    at: usize,
    since: usize,
    window: [f32; LOOK],
    /// What the window itself repeats, by the distance: taken out of what the sound does.
    own: Vec<f32>,
    turn: Vec<[f32; 2]>,
    /// (from bin, how much of each)
    bands: Vec<(usize, Vec<f32>)>,
    cosines: Vec<[f32; VOICE]>,
    known: Vec<Known>,
    work: Vec<[f32; 2]>,
    /// Decibels: the room's own noise, and this person's voice as it usually is; and in how many looks a voice was heard for that.
    floor: f32,
    usual: f32,
    seen: u32,
    /// How many looks in a row had a pitch, that pitch (samples from one to the next; 0 for none), and how many are left until the talk is over.
    voiced: u8,
    pitch: usize,
    left: u8,
    /// And now.
    level: f32,
    /// How well each throat fits this voice, and what the microphone adds to every sound.
    throats: [f32; 4],
    colour: Of,
    visemes: [f32; VISEMES],
}

impl Default for Ear {
    fn default() -> Self {
        Self::new()
    }
}

/// Under this many decibels there is no room at all.
const NOTHING: f32 = -90.0;
/// Under this many nobody speaks; nor so little over the room's own noise.
const NOBODY: f32 = -58.0;
const OVER: f32 = 5.0;
/// Before anybody was heard: how loud a voice may usually be. One is heard so far under what is usual: far while that is a guess, and less once it is
/// known, after [`KNOWN`] looks with a voice (a second).
const USUAL: f32 = -26.0;
const UNDER: [f32; 2] = [32.0, 18.0];
const KNOWN: u32 = 100;
/// So much of a sound repeats itself where it is a voice; and so many looks in a row have it before the mouth opens, and while a talk goes on. (With two
/// for the first, a breath had a pitch by chance now and then. A clear one needs no third.)
const VOICED: f32 = 0.75;
const CLEAR: f32 = 0.9;
const LOOKS: [u8; 2] = [3, 2];
/// Looks a talk goes on without a voice, for the hisses and the closed lips between two vowels; and the last of them, in which it goes out.
const GOES_ON: u8 = 20;
const ENDS: u8 = 8;

fn logistic(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}
fn db(x: f32) -> f32 {
    10.0 * x.log10()
}
const BIN: f32 = RATE as f32 / LONG as f32;
/// The first difference of a sound, by which a voice's highs come up to its lows.
fn rising(f: f32) -> f32 {
    let w = 2.0 * PI * f / RATE as f32;
    (1.0 + 0.95 * 0.95 - 2.0 * 0.95 * w.cos()).max(0.0)
}

impl Ear {
    pub fn new() -> Self {
        let mel = |f: f32| 1127.0 * (1.0 + f / 700.0).ln();
        let edge = |i: usize| 700.0 * (((mel(120.0) + (mel(7600.0) - mel(120.0)) * i as f32 / (BANDS + 1) as f32) / 1127.0).exp() - 1.0);
        let bands: Vec<(usize, Vec<f32>)> = (0..BANDS)
            .map(|i| {
                let (a, c, b) = (edge(i), edge(i + 1), edge(i + 2));
                let (from, to) = ((a / BIN).ceil() as usize, (b / BIN).floor() as usize);
                let of: Vec<f32> = (from..=to).map(|k| ((k as f32 * BIN - a) / (c - a)).min((b - k as f32 * BIN) / (b - c)).max(0.0)).collect();
                let all: f32 = of.iter().sum();
                (from, of.into_iter().map(|w| w / all).collect())
            })
            .collect();
        let cosines: Vec<[f32; VOICE]> =
            (1..=SHAPE).map(|c| std::array::from_fn(|j| (PI * c as f32 * (j as f32 + 0.5) / VOICE as f32).cos() * (2.0 / VOICE as f32).sqrt())).collect();
        let window = std::array::from_fn(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (LOOK - 1) as f32).cos());
        let mut ear = Self {
            last: [0.0; LOOK],
            at: 0,
            since: 0,
            window,
            own: vec![],
            turn: (0..LONG / 2).map(|i| (-2.0 * PI * i as f32 / LONG as f32).sin_cos()).map(|(s, c)| [c, s]).collect(),
            bands,
            cosines,
            known: vec![],
            work: vec![[0.0; 2]; LONG],
            floor: -60.0,
            usual: USUAL,
            seen: 0,
            voiced: 0,
            pitch: 0,
            left: 0,
            level: -100.0,
            throats: [0.0; 4],
            colour: [0.0; SHAPE],
            visemes: std::array::from_fn(|i| if i == SIL { 1.0 } else { 0.0 }),
        };
        for (throat, long) in THROATS.into_iter().enumerate() {
            for (viseme, f) in FORMANTS {
                let nose = *viseme == NN;
                let high = if nose { 3400.0 } else { 3500.0 };
                let at = [f[0] * long, f[1] * long, f[2] * long, high * long, 4500.0 * long];
                let wide = if nose { [80.0, 350.0, 350.0, 400.0, 400.0] } else { at.map(|f| 50.0 + 0.06 * f) };
                let power: Vec<f32> = (0..=LONG / 2).map(|k| throat_says(k as f32 * BIN, &at, &wide)).collect();
                let of = ear.shape(&ear.banded(&power, 1e-9));
                ear.known.push(Known { viseme: *viseme, throat, of });
            }
        }
        // (The window as if it were the sound.)
        for (w, s) in ear.work.iter_mut().zip(&window) {
            w[0] = *s;
        }
        ear.transform();
        ear.back(LONG / 2);
        ear.own = ear.work[..200].iter().map(|w| w[0] / ear.work[0][0]).collect();
        ear
    }

    /// The next of the sound. Answers whether what the mouth does was worked out anew.
    pub fn hear(&mut self, samples: impl IntoIterator<Item = f32>) -> bool {
        let mut anew = false;
        for s in samples {
            self.last[self.at] = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
            self.at = (self.at + 1) % LOOK;
            self.since += 1;
            if self.since >= HOP {
                self.since = 0;
                self.look();
                anew = true;
            }
        }
        anew
    }

    /// How loud this person's voice usually is here, decibels, once enough of it was heard: for the next ear at the same microphone.
    pub fn usual(&self) -> Option<f32> {
        (self.seen >= KNOWN).then_some(self.usual)
    }
    pub fn knows(&mut self, usual: f32) {
        (self.usual, self.seen) = (usual, KNOWN);
    }

    /// How much of each viseme there is now: together one, less where the voice is quiet.
    pub fn visemes(&self) -> &[f32; VISEMES] {
        &self.visemes
    }

    /// How loud it is now, decibels: 0 is the loudest there is, about -100 no sound at all.
    pub fn loud(&self) -> f32 {
        self.level
    }

    /// A voice is heard now.
    pub fn speaks(&self) -> bool {
        self.visemes[SIL] < 0.5
    }

    fn banded(&self, power: &[f32], least: f32) -> [f32; BANDS] {
        std::array::from_fn(|i| {
            let (from, of) = &self.bands[i];
            db(power[*from..].iter().zip(of).map(|(p, w)| p * w).sum::<f32>() + least)
        })
    }

    fn shape(&self, bands: &[f32; BANDS]) -> Of {
        std::array::from_fn(|c| self.cosines[c].iter().zip(bands).map(|(a, b)| a * b).sum())
    }

    fn look(&mut self) {
        let level = db((1..=320).map(|i| self.last[(self.at + LOOK - i) % LOOK].powi(2)).sum::<f32>() / 320.0 + 1e-10);
        // (Nothing at all is a microphone that is muted or has not begun, not a quiet room: the hum that comes after it is no voice.)
        if level > NOTHING {
            self.floor = if level > self.floor { level.min(self.floor + 0.02) } else { self.floor + (level - self.floor) * 0.3 }.max(-75.0);
        }
        self.level = level;
        let mut q = [0.0; VISEMES];
        q[SIL] = 1.0;
        let loud = level > NOBODY.max(self.floor + OVER);
        if loud || self.left > 0 {
            let (bands, voiced, pitch) = self.hears();
            let under = UNDER[0] + (UNDER[1] - UNDER[0]) * (self.seen as f32 / KNOWN as f32).min(1.0);
            let theirs = loud && level > self.usual - under;
            // (Somebody else, or they themselves much quieter from now on: that is believed only after a while.)
            if loud && !theirs && voiced > 0.8 {
                self.usual += (level - self.usual) * 0.0006;
            }
            // (The pitch of a voice glides, one that is found in a noise jumps.)
            let glides = self.pitch == 0 || (pitch as f32 / self.pitch as f32).ln().abs() < 0.25;
            self.pitch = pitch;
            self.voiced = match theirs {
                true if voiced > VOICED => if glides { self.voiced.saturating_add(1) } else { 1 },
                true if voiced > 0.5 => self.voiced.saturating_sub(1),
                _ => 0,
            };
            if self.voiced >= LOOKS[usize::from(self.left > 0 || voiced > CLEAR)] {
                self.left = GOES_ON;
                self.seen = self.seen.saturating_add(1);
                let quick = if level > self.usual { 0.02f32 } else { 0.0015 };
                self.usual += (level - self.usual) * quick.max(1.0 / (self.seen as f32 + 4.0));
            } else {
                self.left = self.left.saturating_sub(1);
            }
            if self.left > 0 {
                q = self.heard(&bands, voiced, theirs);
                // Loud speech opens it further than soft.
                let far = ((level - self.usual + 22.0) / 22.0).clamp(0.35, 1.0);
                q.iter_mut().skip(RR).for_each(|q| *q *= far);
                let goes = (f32::from(self.left) / f32::from(ENDS)).min(1.0);
                q.iter_mut().for_each(|q| *q *= goes);
                q[SIL] += 1.0 - goes;
            }
        } else {
            (self.voiced, self.pitch) = (0, 0);
        }
        self.visemes = q;
    }

    /// What the last samples are made of: how loud each band is, decibels, how much of it repeats itself, and after how many samples.
    fn hears(&mut self) -> ([f32; BANDS], f32, usize) {
        for i in 0..LONG {
            self.work[i] = [if i < LOOK { self.last[(self.at + i) % LOOK] * self.window[i] } else { 0.0 }, 0.0];
        }
        self.transform();
        let mut power = [0.0; LONG / 2 + 1];
        for (k, p) in power.iter_mut().enumerate() {
            let [re, im] = self.work[k];
            *p = (re * re + im * im) * rising(k as f32 * BIN);
        }
        let bands = self.banded(&power, 1e-7);
        // Below 1500 Hz a voice repeats itself, between 80 and 400 times a second. (Of what rises: a rumble is no voice.)
        let to = (1500.0 / BIN) as usize;
        for (w, p) in self.work.iter_mut().zip(&power[..to]) {
            *w = [p.sqrt(), 0.0];
        }
        self.back(to);
        let all = self.work[0][0].max(1e-6);
        let (much, pitch) = (40..200).map(|k| (self.work[k][0] / self.own[k], k)).fold((0.0, 40), |a, b| if b.0 > a.0 { b } else { a });
        (bands, much / all, pitch)
    }

    /// What a mouth does for it. `theirs`: as loud as the person speaks; what is quieter between their vowels is closed lips.
    fn heard(&mut self, bands: &[f32; BANDS], voiced: f32, theirs: bool) -> [f32; VISEMES] {
        // As loud as their vowels are.
        let (level, full) = (self.level, self.usual + 4.0);
        let mean = |b: &[f32]| db(b.iter().map(|b| 10f32.powf(b / 10.0)).sum::<f32>() / b.len() as f32);
        let (low, middle, high) = (mean(&bands[..10]), mean(&bands[13..18]), mean(&bands[20..]));
        let hiss = logistic((middle.max(high) - low - 3.0 - 24.0 * (voiced.clamp(0.0, 1.0) - 0.5)) / 1.5);

        let shape = self.shape(bands);
        let weight = |i: usize| if i == 0 { 0.1 } else { (-0.05 * i as f32).exp() };
        let mut best = [f32::NEG_INFINITY; VISEMES];
        let mut fits = [f32::NEG_INFINITY; 4];
        let mut nearest = (f32::NEG_INFINITY, 0);
        for (j, k) in self.known.iter().enumerate() {
            let far: f32 = (0..SHAPE).map(|i| ((shape[i] - self.colour[i] - k.of[i]) * weight(i)).powi(2)).sum::<f32>() / SHAPE as f32;
            // (What comes through the nose is quieter than a vowel.)
            let nose = if k.viseme == NN { -2.5 - 0.3 * (level - full + 8.0) } else { 0.0 };
            let like = -far / 50.0 + self.throats[k.throat] + nose;
            best[k.viseme] = best[k.viseme].max(like);
            fits[k.throat] = fits[k.throat].max(like);
            if like > nearest.0 {
                nearest = (like, j);
            }
        }
        let mut q = best.map(|b| (b - nearest.0).exp());
        let sum: f32 = q.iter().sum::<f32>().max(1e-9);
        q.iter_mut().for_each(|q| *q *= (1.0 - hiss) / sum);
        let (sharp, weak) = (logistic((high - middle) / 1.5), logistic((full - 22.0 - level) / 2.0));
        q[FF] += hiss * weak * 0.7;
        q[DD] += hiss * weak * 0.3;
        q[SS] += hiss * (1.0 - weak) * sharp;
        q[CH] += hiss * (1.0 - weak) * (1.0 - sharp);
        let lips = if theirs { logistic((full - 26.0 - level) / 1.5) * (1.0 - hiss) } else { 1.0 };
        q.iter_mut().for_each(|q| *q *= 1.0 - lips);
        q[PP] += lips;

        if self.voiced >= LOOKS[1] && hiss < 0.3 && lips < 0.3 {
            for (t, f) in self.throats.iter_mut().zip(fits) {
                *t += (f - nearest.0 - *t) * 0.02;
            }
            let of = &self.known[nearest.1].of;
            for i in 0..SHAPE {
                self.colour[i] += (shape[i] - of[i] - self.colour[i]) * 0.004;
            }
        }
        q
    }

    /// `work` into its spectrum.
    fn transform(&mut self) {
        let w = &mut self.work;
        let bits = LONG.trailing_zeros();
        for i in 0..LONG {
            let j = i.reverse_bits() >> (usize::BITS - bits);
            if j > i {
                w.swap(i, j);
            }
        }
        let mut half = 1;
        while half < LONG {
            let step = LONG / (2 * half);
            for start in (0..LONG).step_by(2 * half) {
                let (a, b) = w[start..start + 2 * half].split_at_mut(half);
                for (k, (a, b)) in a.iter_mut().zip(b).enumerate() {
                    let [c, s] = self.turn[k * step];
                    let t = [b[0] * c - b[1] * s, b[0] * s + b[1] * c];
                    *b = [a[0] - t[0], a[1] - t[1]];
                    *a = [a[0] + t[0], a[1] + t[1]];
                }
            }
            half *= 2;
        }
    }

    /// From a spectrum in `work` to how much the sound repeats itself after each number of samples, by what is below bin `to`.
    fn back(&mut self, to: usize) {
        for k in 0..=LONG / 2 {
            let [re, im] = self.work[k];
            let p = [if k < to { re * re + im * im } else { 0.0 }, 0.0];
            self.work[k] = p;
            if k > 0 {
                self.work[LONG - k] = p;
            }
        }
        // (Of an even spectrum the way there and the way back are one.)
        self.transform();
    }
}

/// How loud a throat with these resonances is at a frequency.
fn throat_says(f: f32, at: &[f32; 5], wide: &[f32; 5]) -> f32 {
    let rate = RATE as f32;
    let (zs, zc) = (-2.0 * PI * f / rate).sin_cos();
    let mut power = 1.0;
    for (at, wide) in at.iter().zip(wide) {
        let r = (-PI * wide / rate).exp();
        let b = 2.0 * r * (2.0 * PI * at / rate).cos();
        // 1 - b z + r² z²
        let (re, im) = (1.0 - b * zc + r * r * (zc * zc - zs * zs), -b * zs + r * r * 2.0 * zc * zs);
        power *= (1.0 - b + r * r).powi(2) / (re * re + im * im);
    }
    let voice = (f + 30.0) / 150.0 / (1.0 + (f / 150.0).powi(2));
    power * voice * voice * rising(f)
}

/// The mouth of an avatar for what is said.
#[derive(Clone, Debug, Default)]
pub struct Mouth {
    /// The shapes, each with what shows by it.
    shows: Vec<(ShapeAt, [f32; VISEMES])>,
    /// It has no shapes for it and opens by its jaw's bone.
    jaw: bool,
    now: [f32; VISEMES],
}

impl Mouth {
    /// How many shapes it speaks by.
    pub fn shapes(&self) -> usize {
        self.shows.len()
    }

    pub fn find(c: &Character) -> Self {
        let of = |i: usize| c.visemes.get(i).copied().flatten();
        let mut shows: Vec<(ShapeAt, [f32; VISEMES])> = vec![];
        // One shape for all that is open is a jaw that goes down.
        let flap = of(AA).filter(|a| of(OU) == Some(*a));
        if let Some(a) = flap {
            shows.push((a, OPENS));
        } else {
            for i in 0..VISEMES {
                let Some(s) = of(i) else { continue };
                let k = shows.iter().position(|x| x.0 == s).unwrap_or_else(|| {
                    shows.push((s, [0.0; VISEMES]));
                    shows.len() - 1
                });
                shows[k].1[i] = 1.0;
            }
        }
        let jaw = shows.is_empty() && c.humanoid.iter().any(|b| b.0 == HumanBone::Jaw);
        Self { shows, jaw, now: [0.0; VISEMES] }
    }

    /// How far it is open now, by whatever shapes: 0 to 1.
    pub fn open(&self) -> f32 {
        OPENS.iter().zip(&self.now).map(|(a, b)| a * b).sum::<f32>().min(1.0)
    }

    /// Whether anything on this avatar can show it.
    pub fn moves(&self) -> bool {
        self.jaw || !self.shows.is_empty()
    }

    /// Goes on to this moment, towards what is heard (nothing: a closed mouth). Answers how far the jaw's bone is open.
    pub fn go(&mut self, dt: f32, heard: Option<&[f32; VISEMES]>, out: &mut Vec<Shaped>) -> f32 {
        const OPENS_IN: f32 = 0.022;
        const CLOSES_IN: f32 = 0.045;
        let (up, down) = (1.0 - (-dt / OPENS_IN).exp(), 1.0 - (-dt / CLOSES_IN).exp());
        for (i, n) in self.now.iter_mut().enumerate() {
            let to = heard.map_or(0.0, |h| h[i]);
            *n += (to - *n) * if to > *n { up } else { down };
            if *n < 1e-3 {
                *n = 0.0;
            }
        }
        let much = |of: &[f32; VISEMES]| of.iter().zip(&self.now).map(|(a, b)| a * b).sum::<f32>().min(1.0);
        out.extend(self.shows.iter().map(|(s, of)| (*s, much(of))).filter(|s| s.1 > 1e-3));
        if self.jaw { much(&OPENS) } else { 0.0 }
    }
}

#[cfg(test)]
mod tests;
