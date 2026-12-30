//! What a mouth does for what is said: from the sound of a voice to how much of each of VRChat's fifteen visemes shows, a hundred times a
//! second. Nothing of the sound outlives the thirty milliseconds one look at it takes.
//!
//! There is no learnt model in it. A vowel is known by where the mouth resonates: the published averages of the first three formants of
//! American English vowels (Peterson and Barney, 1952), for four lengths of a throat, make the spectra the sound is compared with
//! ([`Ear::new`]); a hiss is known by how high it is, and closed lips by how little is left of a voice between two vowels.
//!
//! Whether anybody speaks at all is known by the pitch: a voice repeats itself, eighty to four hundred times a second, and a breath, a fan and a key
//! that is pressed do not. A hiss is a part of speech only right beside that. No loudness by itself is speech or none: one microphone gives a voice at
//! -6 decibels and another, or the same one an hour later, at -50, and a rule that said "under so much nobody speaks" kept a mouth shut for a whole
//! talk (2026-12-30). A voice only has to be over the room's own noise at this microphone, and how far it opens the mouth goes by how loud this person
//! usually is there ([`Ear::usual`]), which the first word already tells.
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
    /// Decibels: the room's own noise, as loud as it is and what there is of it where a voice repeats itself; none before anything came.
    floor: Option<f32>,
    noise: Option<f32>,
    /// The same for each band: what the room sounds like while nobody speaks.
    hum: Option<[f32; BANDS]>,
    /// This person's voice as it usually is, once there was one, and in how many looks it was heard for that.
    usual: Option<f32>,
    seen: u32,
    /// In how many looks there was a voice far under that.
    apart: u32,
    /// How many looks in a row had a pitch, how sure that makes it, that pitch (samples from one to the next; 0 for none), and how many are left until
    /// the talk is over.
    voiced: u8,
    sure: f32,
    pitch: usize,
    left: u8,
    /// How loud it was of late, and for how many looks it has been just that.
    mean: f32,
    still: u32,
    looks: u32,
    why: Why,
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

/// What became of the sound that was over the room's noise, in looks (hundredths of a second) since the ear was made; for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Why {
    /// A voice.
    pub said: u32,
    /// Nothing in it repeats itself: a breath, a key, a fan.
    pub no_pitch: u32,
    /// It does, and not for long enough or not at one pitch.
    pub short: u32,
    /// Far under how loud this person is.
    pub under: u32,
    /// How much of it all repeats itself, added up: by the number of looks, 1 is a voice in a silent room and under a half none.
    pub repeats: f32,
    /// Decibels: the room's own noise now.
    pub floor: f32,
}

/// Under this many decibels there is no sound at all: muted, or a link that sends nothing between two words.
const NOTHING: f32 = -90.0;
/// The room is never taken to be quieter than this; and a voice is over its noise by so much.
const QUIETEST: f32 = -75.0;
const OVER: f32 = 4.0;
/// A voice is heard so far under what is usual: far while little is known of it, and less after [`KNOWN`] looks with a voice (a second). One that is
/// further under for [`APART`] looks is how they speak now.
const UNDER: [f32; 2] = [32.0, 24.0];
const KNOWN: u32 = 100;
const APART: u32 = 40;
/// From how many looks with a voice on what is usual is told to the next ear.
const TELLS: u32 = 30;
/// So much of a sound repeats itself where it is a voice at all, and what is over half of it is added up from look to look, until it is so sure: a clear
/// voice is that in two looks, one in noise in some more, and what a breath has by chance is gone before. While a talk goes on less will do.
const VOICED: f32 = 0.6;
const SURE: [f32; 2] = [0.85, 0.9];
const GOING: f32 = 0.35;
/// Looks after which a sound that is as loud as it was, to a decibel, is a machine.
const STILL: u32 = 250;
/// Looks a talk goes on without a voice, for the hisses and the closed lips between two vowels; and the last of them, in which it goes out.
const GOES_ON: u8 = 20;
const ENDS: u8 = 8;

/// Down at once, up by no more than `rises`.
fn follows(now: f32, to: f32, rises: f32) -> f32 {
    if to > now { to.min(now + rises) } else { now + (to - now) * 0.3 }
}
/// How far these open a mouth.
pub fn opens(v: &[f32; VISEMES]) -> f32 {
    OPENS.iter().zip(v).map(|(a, b)| a * b).sum::<f32>().min(1.0)
}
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
            floor: None,
            noise: None,
            hum: None,
            usual: None,
            seen: 0,
            apart: 0,
            voiced: 0,
            sure: 0.0,
            mean: 0.0,
            still: 0,
            looks: 0,
            why: Why::default(),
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
        self.usual.filter(|_| self.seen >= TELLS)
    }
    pub fn knows(&mut self, usual: f32) {
        (self.usual, self.seen) = (Some(usual), KNOWN);
    }

    /// What it made of all it heard.
    pub fn why(&self) -> Why {
        Why { floor: self.floor.unwrap_or(QUIETEST), ..self.why }
    }

    /// How far a mouth is open for what is heard now: 0 to 1.
    pub fn opens(&self) -> f32 {
        opens(&self.visemes)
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

    /// The room's noise goes with what is quietest: down at once, and up slowly, slower still while somebody talks.
    fn room(&mut self, level: f32) {
        let near = (level - self.mean).abs();
        self.still = if near < 1.2 { self.still + 1 } else { 0 };
        self.mean = if near < 6.0 { self.mean + (level - self.mean) * 0.2 } else { level };
        let floor = self.floor.unwrap_or(level);
        self.floor = Some(follows(floor, level, self.rises()).max(QUIETEST));
    }
    fn rises(&self) -> f32 {
        match () {
            _ if self.still > STILL => 0.2,
            _ if self.left > 0 => 0.005,
            _ => 0.02,
        }
    }

    fn look(&mut self) {
        let level = db((1..=320).map(|i| self.last[(self.at + LOOK - i) % LOOK].powi(2)).sum::<f32>() / 320.0 + 1e-10);
        self.level = level;
        self.looks = self.looks.wrapping_add(1);
        if level > NOTHING {
            self.room(level);
        } else {
            let floor = self.floor.unwrap_or(QUIETEST);
            self.floor = Some(floor + (QUIETEST - floor) * 0.3);
        }
        let floor = self.floor.unwrap_or(QUIETEST);
        let mut q = [0.0; VISEMES];
        q[SIL] = 1.0;
        let loud = level > floor + OVER;
        // (The noise alone is looked at now and then: what of it repeats itself is taken off a voice.)
        if loud || self.left > 0 || level > NOTHING && self.looks % 4 == 0 {
            let (bands, repeats, all, pitch) = self.hears();
            let voiced = self.over_noise(repeats, db(all.max(1e-12)), level > NOTHING);
            let under = UNDER[0] + (UNDER[1] - UNDER[0]) * (self.seen as f32 / KNOWN as f32).min(1.0);
            let mut theirs = loud && self.usual.is_none_or(|u| level > u - under);
            if loud && !theirs && voiced > 0.8 {
                self.apart += 1;
                if self.apart > APART {
                    (self.usual, self.seen, self.apart, theirs) = (None, 0, 0, true);
                }
            }
            self.voices(theirs, voiced, pitch);
            let said = match self.voiced {
                0 | 1 => false,
                _ if self.left > 0 && self.sure >= GOING => true,
                n => self.sure >= SURE[usize::from(n > 2)],
            };
            if loud {
                let why = &mut self.why;
                why.repeats += voiced;
                *match () {
                    _ if said => &mut why.said,
                    _ if !theirs => &mut why.under,
                    _ if voiced <= VOICED => &mut why.no_pitch,
                    _ => &mut why.short,
                } += 1;
            }
            if said {
                self.left = GOES_ON;
                self.apart = 0;
                self.seen = self.seen.saturating_add(1);
                let seen = self.seen as f32;
                self.usual = Some(self.usual.map_or(level, |u| {
                    // (A soft word is no other person; twelve decibels under for a second is how they speak now.)
                    let quick = if level > u { 0.02f32.max(1.0 / (seen + 1.0)) } else { (if level > u - 12.0 { 0.0015f32 } else { 0.03 }).max(0.3 / (seen + 3.0)) };
                    u + (level - u) * quick
                }));
            } else {
                self.left = self.left.saturating_sub(1);
            }
            if self.left == 0 && level > NOTHING {
                // (What is quiet is looked at a quarter as often.)
                let up = if loud { 0.05 } else { 0.2 };
                let hum = self.hum.get_or_insert(bands);
                hum.iter_mut().zip(&bands).for_each(|(h, b)| *h += (b - *h) * if b < h { 0.3 } else { up });
            }
            if let Some(usual) = self.usual.filter(|_| self.left > 0) {
                q = self.heard(&self.without_hum(&bands), voiced, theirs, usual, floor);
                // Loud speech opens it further than soft.
                let far = ((level - usual + 22.0) / 22.0).clamp(0.45, 1.0);
                // (And a vowel goes with its voice: what comes after is a hiss, closed lips or the room.)
                let voice = (f32::from(self.left.saturating_sub(ENDS)) / 9.0).min(1.0);
                q.iter_mut().skip(RR).for_each(|q| *q *= far * voice);
                let goes = (f32::from(self.left) / f32::from(ENDS)).min(1.0);
                q.iter_mut().for_each(|q| *q *= goes);
                q[SIL] += 1.0 - goes;
            }
        } else {
            (self.voiced, self.sure, self.pitch) = (0, 0.0, 0);
        }
        self.visemes = q;
    }

    /// The bands without what the room adds to them, which makes one vowel of all of them where a voice is quiet.
    fn without_hum(&self, bands: &[f32; BANDS]) -> [f32; BANDS] {
        let of = |d: f32| 10f32.powf(d / 10.0);
        let Some(hum) = &self.hum else { return *bands };
        std::array::from_fn(|i| db((of(bands[i]) - 1.5 * of(hum[i])).max(0.06 * of(bands[i]))))
    }

    /// How much of a sound repeats itself without the room's noise, which never does: `all` is how loud it is in decibels where a voice does.
    fn over_noise(&mut self, repeats: f32, all: f32, sounds: bool) -> f32 {
        if sounds {
            let noise = self.noise.map_or(all, |n| n.max(all - 60.0));
            self.noise = Some(follows(noise, all, self.rises()));
        }
        let part = self.noise.map_or(0.0, |n| 10f32.powf((n - all) / 10.0));
        // (Where more of it is noise, what is left is chance.)
        if part < 0.2 { (repeats / (1.0 - 0.9 * part)).min(1.0) } else { repeats.min(1.0) }
    }

    /// One more look with a pitch or without: how sure it is a voice.
    fn voices(&mut self, theirs: bool, voiced: f32, pitch: usize) {
        // (The pitch of a voice glides, one that is found in a noise jumps.)
        let glides = self.pitch > 0 && (pitch as f32 / self.pitch as f32).ln().abs() < 0.25;
        self.pitch = pitch;
        (self.voiced, self.sure) = match theirs {
            true if voiced > VOICED && glides => (self.voiced.saturating_add(1), (self.sure + voiced - 0.5).min(2.0)),
            true if voiced > VOICED => (1, voiced - 0.5),
            true if voiced > 0.45 => (self.voiced.saturating_sub(1), (self.sure - 0.3).max(0.0)),
            _ => (0, 0.0),
        };
    }

    /// What the last samples are made of: how loud each band is, decibels, how much of it repeats itself, of how much, and after how many samples.
    fn hears(&mut self) -> ([f32; BANDS], f32, f32, usize) {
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
        (bands, much / all, all, pitch)
    }

    /// What a mouth does for it. `theirs`: as loud as the person speaks; what is quieter between their vowels is closed lips, and so is what is
    /// no louder than the room.
    fn heard(&mut self, bands: &[f32; BANDS], voiced: f32, theirs: bool, usual: f32, floor: f32) -> [f32; VISEMES] {
        // As loud as their vowels are.
        let (level, full) = (self.level, usual + 4.0);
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
        let lips = if theirs { logistic(((usual - 22.0).max(floor + 3.0) - level) / 1.5) * (1.0 - hiss) } else { 1.0 };
        q.iter_mut().for_each(|q| *q *= 1.0 - lips);
        q[PP] += lips;

        if self.voiced >= 2 && hiss < 0.3 && lips < 0.3 {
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
        opens(&self.now)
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
