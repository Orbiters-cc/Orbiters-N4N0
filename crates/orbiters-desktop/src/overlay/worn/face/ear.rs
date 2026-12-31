//! The person's voice while the avatar's mouth is seen: which microphone has it, and what a mouth does for it. No sound is kept, written or sent.
//!
//! VRChat says which microphone it uses only once it runs, and Windows' default is often another: the headset's own stood silent while the mouth
//! stayed shut (2026-12-30). So the likeliest is listened to first ([`likely`]), and where no voice comes from it the others are too, until one of them
//! has it ([`Hunt`]); from then on it is that one alone.
use crate::audio_devices::{self, AudioEndpoint, Flow};
use orbiters_audio::{capture_packets, AudioSource, Ended, Options};
use orbiters_character::speech::{Ear, Why, PP, RATE, RR, VISEMES};
use orbiters_core::app_log::Word;
use orbiters_core::locks::*;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// At most so many are listened to at once.
const MOST: usize = 5;

/// What is known of which one it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The one the person chose for N4N0, or none.
    pub chosen: String,
    /// VRChat's, by its name.
    pub vrchat: Option<String>,
    /// Whose driver the headset has ([`crate::calcheck::driver_code`]).
    pub driver: u8,
}

/// Why it is listened to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Chosen,
    VrChats,
    Headset,
    Calls,
    Windows,
    Another,
}
impl Which {
    fn word(self) -> &'static str {
        match self {
            Which::Chosen => "the one chosen for N4N0",       // i18n: not shown (the log)
            Which::VrChats => "VRChat's",                     // i18n: not shown (the log)
            Which::Headset => "the headset's own",            // i18n: not shown (the log)
            Which::Calls => "Windows' for calls",             // i18n: not shown (the log)
            Which::Windows => "Windows' default",             // i18n: not shown (the log)
            Which::Another => "none of the likely ones",      // i18n: not shown (the log)
        }
    }
}

/// How the microphone of a headset with this driver is called.
fn headset_s(driver: u8, name: &str) -> bool {
    let names: &[&str] = match driver {
        1 => &["valve", "index", "vive", "bigscreen", "beyond"], // i18n: not shown (as makers name them)
        2 => &["virtual desktop", "oculus virtual audio", "rift"],                   // i18n: not shown (as makers name them)
        3 => &["virtual desktop", "oculus virtual audio"],        // i18n: not shown (as makers name them)
        4 => &["steam streaming microphone"],                     // i18n: not shown (as makers name them)
        5 => &["alvr", "cable output"],                           // i18n: not shown (as makers name them)
        7 => &["pico", "streaming assistant"],                    // i18n: not shown (as makers name them)
        _ => &[],
    };
    let name = name.to_lowercase();
    names.iter().any(|n| name.contains(n))
}

/// What is played, or a program's mix, is no voice; and a headset on the radio plays worse for as long as its microphone is open.
fn no_voice(name: &str) -> bool {
    let name = name.to_lowercase();
    ["stereo mix", "mixage", "what u hear", "cable", "voicemeeter", "virtual", "stream mix", "loopback", "hands-free", "line in", "digital input"].iter().any(|n| name.contains(n)) // i18n: not shown (as makers name them)
}

/// Those to listen to, the likeliest first. `defaults`: Windows' for calls, and for all else. Never none: without any, Windows' own whatever that is.
fn likely(facts: &Facts, mics: &[AudioEndpoint], defaults: [Option<&str>; 2], radio: &dyn Fn(&str) -> bool) -> Vec<(Option<String>, Which)> {
    let named = |id: &str| mics.iter().any(|m| m.id == id).then(|| id.to_string());
    let mut all: Vec<(String, Which)> = vec![];
    let mut add = |id: Option<String>, which| {
        if let Some(id) = id.filter(|id| all.len() < MOST && all.iter().all(|a| a.0 != *id)) {
            all.push((id, which));
        }
    };
    add(named(&facts.chosen), Which::Chosen);
    add(facts.vrchat.as_ref().and_then(|v| mics.iter().find(|m| m.name == *v)).map(|m| m.id.clone()), Which::VrChats);
    mics.iter().filter(|m| headset_s(facts.driver, &m.name)).for_each(|m| add(Some(m.id.clone()), Which::Headset));
    add(defaults[0].and_then(named), Which::Calls);
    add(defaults[1].and_then(named), Which::Windows);
    mics.iter().filter(|m| !no_voice(&m.name) && !radio(&m.id)).for_each(|m| add(Some(m.id.clone()), Which::Another));
    if all.is_empty() {
        return vec![(None, Which::Windows)];
    }
    all.into_iter().map(|(id, which)| (Some(id), which)).collect()
}

/// What one of them has now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sound {
    /// A voice, and not a hum; and by how many decibels it is over the room's noise there.
    voice: bool,
    over: f32,
    /// Nothing at all comes: muted, or nobody feeds it.
    dead: bool,
    /// It cannot be opened, or went.
    gone: bool,
}

/// Which of them has the voice. The first, as long as it has it; and where nothing is said into it, all of them until somebody is heard. One that
/// was heard is the right one: a person who is quiet is not looked for elsewhere, only one whose microphone gives nothing at all any more.
#[derive(Clone, Debug)]
struct Hunt {
    on: usize,
    sure: bool,
    /// All of them are listened to.
    wide: bool,
    /// Seconds without a voice, and without any sound, of the one that is on.
    quiet: f32,
    dead: f32,
    /// How long each was heard since they are all listened to; and since the first was.
    heard: Vec<f32>,
    since: f32,
    /// How far over its room's noise the voice was at each, at its loudest.
    over: Vec<f32>,
}

impl Hunt {
    /// A word is at least this long, seconds; and the right one of two that hear it is waited for this long.
    const WORD: f32 = 0.2;
    const WAITS: f32 = 0.35;
    const QUIET: f32 = 3.0;
    const DEAD: f32 = 45.0;
    /// So many decibels clearer is another than the likeliest one: that one only hears them from across the room.
    const CLEARER: f32 = 15.0;

    fn new(of: usize, sure: bool) -> Self {
        Self { on: 0, sure, wide: false, quiet: 0.0, dead: 0.0, heard: vec![0.0; of], since: 0.0, over: vec![0.0; of] }
    }

    fn opens(&self, i: usize) -> bool {
        self.wide || i == self.on
    }

    /// Whether one was found now.
    fn step(&mut self, dt: f32, all: &[Sound]) -> bool {
        for (h, s) in self.heard.iter_mut().zip(all) {
            *h += if s.voice { dt } else { 0.0 };
        }
        for (o, s) in self.over.iter_mut().zip(all).filter(|(_, s)| s.voice) {
            *o = s.over.max(*o);
        }
        let on = all[self.on];
        self.quiet = if on.voice { 0.0 } else { self.quiet + dt };
        self.dead = if on.dead || on.gone { self.dead + dt } else { 0.0 };
        if !self.wide {
            if !self.sure && self.heard[self.on] >= Self::WORD {
                self.sure = true;
                return true;
            }
            if all.len() > 1 && (on.gone || if self.sure { self.dead > Self::DEAD } else { self.quiet > Self::QUIET }) {
                (self.wide, self.sure, self.since) = (true, false, 0.0);
                self.heard.fill(0.0);
                self.over.fill(0.0);
            }
            return false;
        }
        // Until one is found the mouth follows whichever speaks.
        if let Some(speaks) = all.iter().position(|s| s.voice).filter(|_| !on.voice) {
            self.on = speaks;
        }
        if self.heard.iter().any(|h| *h >= Self::WORD) {
            self.since += dt;
        }
        if self.since < Self::WAITS {
            return false;
        }
        // (The person is heard by a microphone across the room as well: the likeliest that has them. How loud one is says nothing, its gain is anything.)
        let clearest = self.heard.iter().zip(&self.over).filter(|(h, _)| **h >= Self::WORD).map(|(_, o)| *o).fold(0.0, f32::max);
        self.on = self.heard.iter().zip(&self.over).position(|(h, o)| *h >= Self::WORD && *o >= clearest - Self::CLEARER).unwrap_or(self.on);
        (self.wide, self.sure, self.quiet, self.dead) = (false, true, 0.0, 0.0);
        true
    }
}

/// What was heard last, for a thread that never waits.
struct Heard {
    began: Instant,
    /// Milliseconds after that, and one: when; 0 for never.
    at: AtomicU64,
    visemes: [AtomicU32; VISEMES],
    voice: AtomicBool,
    gone: AtomicBool,
    /// Decibels: now, and at its loudest since it was opened.
    level: AtomicU32,
    most: AtomicU32,
    /// How loud their voice usually is; 0 while that is not known.
    usual: AtomicU32,
    /// What the ear made of all it heard ([`Why`]).
    why: Mutex<Why>,
}

/// Under this many decibels nothing comes at all.
const NOTHING: f32 = -88.0;

impl Heard {
    fn new() -> Self {
        let none = || AtomicU32::new(f32::to_bits(-100.0));
        Self { began: Instant::now(), at: AtomicU64::new(0), visemes: Default::default(), voice: AtomicBool::new(false), gone: AtomicBool::new(false), level: none(), most: none(), usual: AtomicU32::new(0), why: Mutex::default() }
    }
    fn tell(&self, v: &[f32; VISEMES]) {
        self.visemes.iter().zip(v).for_each(|(a, v)| a.store(v.to_bits(), Ordering::Relaxed));
        self.at.store(self.began.elapsed().as_millis() as u64 + 1, Ordering::Release);
    }
    fn loud(&self, level: f32, voice: bool) {
        self.level.store(level.to_bits(), Ordering::Relaxed);
        self.most.store(level.max(self.most()).to_bits(), Ordering::Relaxed);
        self.voice.store(voice, Ordering::Relaxed);
    }
    fn most(&self) -> f32 {
        f32::from_bits(self.most.load(Ordering::Relaxed))
    }
    fn fresh(&self) -> bool {
        const LATE: u64 = 150;
        let at = self.at.load(Ordering::Acquire);
        at > 0 && (self.began.elapsed().as_millis() as u64 + 1).saturating_sub(at) < LATE
    }
    /// None: nothing of late, the microphone is gone or not open yet.
    fn now(&self) -> Option<[f32; VISEMES]> {
        self.fresh().then(|| std::array::from_fn(|i| f32::from_bits(self.visemes[i].load(Ordering::Relaxed))))
    }
    fn sound(&self) -> Sound {
        let fresh = self.fresh();
        Sound {
            voice: fresh && self.voice.load(Ordering::Relaxed),
            over: f32::from_bits(self.level.load(Ordering::Relaxed)) - self.why.locked().floor,
            dead: !fresh || f32::from_bits(self.level.load(Ordering::Relaxed)) < NOTHING,
            gone: self.gone.load(Ordering::Relaxed),
        }
    }
}

/// A voice goes up and down; a fan, a hum and a hiss do not.
struct Lively {
    low: f32,
    high: f32,
}
impl Lively {
    const NEW: Self = Self { low: 0.0, high: -100.0 };
    /// `dt`: seconds of sound since the last.
    fn step(&mut self, level: f32, dt: f32) -> bool {
        self.low = level.min(self.low + 12.0 * dt);
        self.high = level.max(self.high - 12.0 * dt);
        self.high - self.low.max(-75.0) > 9.0
    }
}

/// One microphone that is open. Nobody waits for its thread: it ends by itself.
struct Open {
    stop: Arc<AtomicBool>,
}
impl Open {
    fn new(microphone: Option<String>, heard: Arc<Heard>, found: Found) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let ends = stop.clone();
        // i18n: not shown (a thread's name)
        std::thread::Builder::new().name("worn-ear".into()).spawn(move || listen(&microphone, &ends, &heard, &found)).ok()?;
        Some(Self { stop })
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// What the avatar can show of it, for the log.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shows {
    pub shapes: usize,
    /// It opens by its jaw's bone.
    pub jaw: bool,
}

/// The one the voice came from, and what was known then: the next mirror begins with it. And how loud the person usually is at each one, decibels: a
/// microphone (none: Windows' own) that was open already is not learnt anew.
#[derive(Default)]
pub struct Remembers {
    which: Mutex<Option<(Facts, String)>>,
    usual: Mutex<Vec<(Option<String>, f32)>>,
}
pub type Found = Arc<Remembers>;
impl Remembers {
    fn usual(&self, microphone: &Option<String>) -> Option<f32> {
        self.usual.locked().iter().find(|u| u.0 == *microphone).map(|u| u.1)
    }
    fn learns(&self, microphone: &Option<String>, usual: f32) {
        let mut all = self.usual.locked();
        all.retain(|u| u.0 != *microphone);
        all.push((microphone.clone(), usual));
    }
}

/// What the avatar did since it was asked last, at its most: for the log. (A picture's that comes between is lost.)
#[derive(Default)]
struct Shown {
    /// How far the voice would have the mouth open, and how far it opened it beside the jaw a headset sees.
    wants: AtomicU32,
    open: AtomicU32,
    shapes: AtomicUsize,
    /// How far that jaw was open, and who tells it.
    jaw: AtomicU32,
    who: AtomicU8,
}
impl Shown {
    fn most(of: &AtomicU32, now: f32) {
        of.store(now.max(f32::from_bits(of.load(Ordering::Relaxed))).to_bits(), Ordering::Relaxed);
    }
    fn picture(&self, wants: f32, open: f32, shapes: usize, jaw: f32, who: u8) {
        Self::most(&self.wants, wants);
        Self::most(&self.open, open);
        Self::most(&self.jaw, jaw);
        self.shapes.fetch_max(shapes, Ordering::Relaxed);
        self.who.store(who, Ordering::Relaxed);
    }
}

/// What came of the microphone that is followed, since the log said so last.
struct Tally {
    seconds: f32,
    most: f32,
    voice: f32,
    usual: f32,
    visemes: [f32; VISEMES],
    /// What the ear had made of it at the beginning, and now.
    why: [Option<Why>; 2],
}
impl Tally {
    const NEW: Self = Self { seconds: 0.0, most: -100.0, voice: 0.0, usual: 0.0, visemes: [0.0; VISEMES], why: [None; 2] };
    /// Every so many seconds, and for a mirror that was there for less than that, from so many on.
    const EVERY: f32 = 10.0;
    const LEAST: f32 = 2.0;
    /// Under this many decibels nothing was heard at all.
    const SOUND: f32 = -74.0;

    fn step(&mut self, dt: f32, of: &Heard) {
        self.seconds += dt;
        let Some(visemes) = of.now() else { return };
        self.most = self.most.max(f32::from_bits(of.level.load(Ordering::Relaxed)));
        self.usual = f32::from_bits(of.usual.load(Ordering::Relaxed));
        self.voice += if of.voice.load(Ordering::Relaxed) { dt } else { 0.0 };
        self.visemes.iter_mut().zip(visemes).for_each(|(s, v)| *s += v * dt);
        let why = *of.why.locked();
        // (Another microphone's, or one opened anew, counts from nothing.)
        let from = self.why[0].filter(|w| [w.said, w.no_pitch, w.short, w.under].iter().zip([why.said, why.no_pitch, why.short, why.under]).all(|(a, b)| *a <= b));
        self.why = [Some(from.unwrap_or(why)), Some(why)];
    }
    /// What became of the sound since: seconds of a voice, without a pitch, with one too short, and far under how loud they are; and how much of it
    /// repeated itself.
    fn made(&self) -> [f32; 5] {
        let [Some(a), Some(b)] = self.why else { return [0.0; 5] };
        let of = [b.said - a.said, b.no_pitch - a.no_pitch, b.short - a.short, b.under - a.under].map(|n| n as f32 * 0.01);
        [of[0], of[1], of[2], of[3], (b.repeats - a.repeats) / (of.iter().sum::<f32>() * 100.0).max(1.0)]
    }
    /// Why the voice did not open it, or that it did.
    fn reason(made: &[f32; 5], wants: f32, open: f32, shapes: usize, jaw: f32) -> &'static str {
        const OPEN: f32 = 0.15;
        let [said, no_pitch, short, under, _] = *made;
        match () {
            _ if open > OPEN && shapes > 0 => "the voice opened it",                                       // i18n: not shown (the log)
            _ if open > OPEN => "the voice opened it, by the jaw's bone or by no shape the avatar has",    // i18n: not shown (the log)
            _ if wants > OPEN && jaw > OPEN => "the face had it as far open already",                      // i18n: not shown (the log)
            _ if wants > OPEN => "shut: a voice was heard and the mouth did not follow it",                // i18n: not shown (the log)
            _ if said > 0.3 => "shut: a voice, and no vowel in it",                                        // i18n: not shown (the log)
            _ if said + no_pitch + short + under < 0.3 => "shut: nothing was louder than the room",        // i18n: not shown (the log)
            _ if no_pitch >= short.max(under) => "shut: what was heard has no pitch, as a breath",         // i18n: not shown (the log)
            _ if short >= under => "shut: there was a pitch, never for long enough",                       // i18n: not shown (the log)
            _ => "shut: a voice far under how loud this person was before",                                // i18n: not shown (the log)
        }
    }
    /// The one there was most of, in VRChat's order; 0 where the mouth was closed all the time.
    fn viseme(&self) -> usize {
        let i = (1..VISEMES).max_by(|a, b| self.visemes[*a].total_cmp(&self.visemes[*b])).unwrap_or(0);
        if self.visemes[i] > 0.0 { i } else { 0 }
    }
    /// One line of numbers, by which a trial tells where a mouth stood still: no sound, no voice in it, or a voice and no shape.
    fn say(&mut self, on: usize, shown: &Shown) {
        let t = std::mem::replace(self, Self::NEW);
        let [wants, open, jaw] = [&shown.wants, &shown.open, &shown.jaw].map(|a| f32::from_bits(a.swap(0, Ordering::Relaxed)));
        let shapes = shown.shapes.swap(0, Ordering::Relaxed);
        let of = |v: std::ops::Range<usize>| t.visemes[v].iter().sum::<f32>();
        if t.seconds < Self::LEAST || t.most < Self::SOUND {
            return;
        }
        let made = t.made();
        let reason = Word(Self::reason(&made, wants, open, shapes, jaw));
        log_info!("worn avatar's mouth, {s:.0} s: {reason}; microphone {on} had {db:.0} dB at most over a room of {floor:.0} dB, the voice is usually {usual:.0} dB there (0: not known); louder than the room were {said:.1} s of a voice, {no_pitch:.1} s without a pitch, {short:.1} s with one too short, {under:.1} s far under their voice, and {repeats:.2} of it repeated itself; {vowels:.1} s vowels, {lips:.1} closed lips, {hisses:.1} between, most of all viseme {viseme}; the voice wanted it {wants:.2} open at most and opened it {open:.2} by {shapes} shapes at once; face told by {who}, its jaw was {jaw:.2} open at most", s = t.seconds, reason = reason, on = on + 1, db = t.most, floor = t.why[1].map_or(0.0, |w| w.floor), usual = t.usual, said = made[0], no_pitch = made[1], short = made[2], under = made[3], repeats = made[4], vowels = of(RR..VISEMES), lips = of(PP..PP + 1), hisses = of(PP + 1..RR), viseme = t.viseme(), wants = wants, open = open, shapes = shapes, who = shown.who.load(Ordering::Relaxed), jaw = jaw); // i18n: not shown (the log)
    }
}

/// Which one is followed, for the drawing's thread.
struct Follows {
    all: [Mutex<Arc<Heard>>; MOST],
    on: AtomicUsize,
    shown: Shown,
}

/// It listens for as long as there is this.
pub struct Listener {
    pub facts: Facts,
    stop: Arc<AtomicBool>,
    follows: Arc<Follows>,
}

impl Listener {
    pub fn new(facts: Facts, found: Found, shows: Shows) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let follows = Arc::new(Follows { all: std::array::from_fn(|_| Mutex::new(Arc::new(Heard::new()))), on: AtomicUsize::new(0), shown: Shown::default() });
        let (ends, to, of) = (stop.clone(), follows.clone(), facts.clone());
        // i18n: not shown (a thread's name)
        std::thread::Builder::new().name("worn-ears".into()).spawn(move || follow(&of, &found, shows, &ends, &to)).ok()?;
        Some(Self { facts, stop, follows })
    }

    pub fn heard(&self) -> Option<[f32; VISEMES]> {
        // (Held for the moment another is opened: the next picture, then.)
        self.follows.all[self.follows.on.load(Ordering::Relaxed)].try_lock().ok()?.now()
    }

    /// Once a picture, what became of it: how far the voice wanted the mouth open, how far it opened it and by how many shapes beside the jaw that
    /// `who` sees, and how far open that is.
    pub fn shown(&self, wants: f32, open: f32, shapes: usize, jaw: f32, who: u8) {
        self.follows.shown.picture(wants, open, shapes, jaw, who);
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        // (Not waited for: who lets go of it draws the headset's pictures.)
        self.stop.store(true, Ordering::Release);
    }
}

/// How often it is looked who speaks, and which microphones there are.
const LOOKS: Duration = Duration::from_millis(30);
const LISTS: Duration = Duration::from_secs(5);

/// Listens to the likeliest, and to the others where nobody speaks into it.
fn follow(facts: &Facts, found: &Found, shows: Shows, stop: &AtomicBool, to: &Follows) {
    let ended = || stop.load(Ordering::Acquire);
    let list = || {
        let mics = audio_devices::list(Flow::Input).unwrap_or_default();
        let [windows, _, calls] = audio_devices::defaults(Flow::Input).map(|d| d.map(|d| d.id));
        likely(facts, &mics, [calls.as_deref(), windows.as_deref()], &audio_devices::by_radio)
    };
    let (mut said, mut tally) = (false, Tally::NEW);
    while !ended() {
        let there = list();
        let mut all = there.clone();
        let known = found.which.locked().clone().filter(|f| f.0 == *facts).and_then(|f| all.iter().position(|a| a.0.as_ref() == Some(&f.1)));
        if let Some(k) = known {
            let it = all.remove(k);
            all.insert(0, it);
        }
        let mut hunt = Hunt::new(all.len(), known.is_some());
        let mut open: Vec<Option<Open>> = all.iter().map(|_| None).collect();
        let (began, mut last, mut listed) = (Instant::now(), Instant::now(), Instant::now());
        while !ended() {
            for (i, o) in open.iter_mut().enumerate() {
                if hunt.opens(i) && o.is_none() {
                    let heard = Arc::new(Heard::new());
                    *to.all[i].locked() = heard.clone();
                    *o = Open::new(all[i].0.clone(), heard, found.clone());
                } else if !hunt.opens(i) {
                    *o = None;
                }
            }
            to.on.store(hunt.on, Ordering::Relaxed);
            std::thread::sleep(LOOKS);
            let dt = last.elapsed().as_secs_f32().min(0.2);
            last = Instant::now();
            let heard: Vec<Arc<Heard>> = to.all[..all.len()].iter().map(|h| h.locked().clone()).collect();
            // (One that is not listened to says nothing.)
            let sounds: Vec<Sound> = heard.iter().zip(&open).map(|(h, o)| if o.is_some() { h.sound() } else { Sound { dead: true, ..Default::default() } }).collect();
            // (The one that was right the last time is not looked for: that it has them again is said all the same.)
            let now = hunt.step(dt, &sounds) || (!said && !hunt.wide && hunt.heard[hunt.on] >= Hunt::WORD);
            let (which, on) = (Word(all[hunt.on].1.word()), &heard[hunt.on]);
            tally.step(dt, on);
            if tally.seconds >= Tally::EVERY {
                tally.say(hunt.on, &to.shown);
            }
            if now {
                *found.which.locked() = all[hunt.on].0.clone().map(|id| (facts.clone(), id));
                said = true;
                log_info!("worn avatar: its mouth follows {which}, number {k} of {n} microphones, where a voice came from after {s} s, {db} dB at most; it speaks by {shapes} shapes, by its jaw's bone: {jaw}", which = which, k = hunt.on + 1, n = all.len(), s = began.elapsed().as_secs(), db = on.most().round(), shapes = shows.shapes, jaw = shows.jaw); // i18n: not shown (the log)
            } else if !said && began.elapsed() > Duration::from_secs(10) {
                said = true;
                let any = heard.iter().map(|h| h.most()).fold(-100.0, f32::max);
                let gone = sounds.iter().filter(|s| s.gone).count();
                log_info!("worn avatar: no voice for its mouth in ten seconds, of {n} microphones ({gone} could not be opened): {which} had {db} dB at most, the loudest {any} dB; it would speak by {shapes} shapes, by its jaw's bone: {jaw}", which = which, n = all.len(), gone = gone, db = on.most().round(), any = any.round(), shapes = shows.shapes, jaw = shows.jaw); // i18n: not shown (the log)
            }
            if listed.elapsed() > LISTS {
                listed = Instant::now();
                if list() != there {
                    break;
                }
            }
        }
        tally.say(to.on.load(Ordering::Relaxed), &to.shown);
    }
}

fn listen(microphone: &Option<String>, stop: &AtomicBool, heard: &Heard, found: &Remembers) {
    let (mut ear, mut lively) = (Ear::new(), Lively::NEW);
    if let Some(usual) = found.usual(microphone) {
        ear.knows(usual);
    }
    while !stop.load(Ordering::Acquire) {
        let options = Options { rate: Some(RATE), pro_audio: false, follow_default: true, ..Options::default() };
        let ended = capture_packets(
            &AudioSource::Mic(microphone.clone()),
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
                    heard.gone.store(false, Ordering::Relaxed);
                    let moves = lively.step(ear.loud(), p.frames.min(RATE) as f32 / RATE as f32);
                    heard.loud(ear.loud(), moves && ear.speaks());
                    heard.usual.store(ear.usual().unwrap_or(0.0).to_bits(), Ordering::Relaxed);
                    *heard.why.locked() = ear.why();
                    heard.tell(ear.visemes());
                }
                Ok(())
            },
        );
        if let Some(usual) = ear.usual() {
            found.learns(microphone, usual);
        }
        match ended {
            Ok((_, Ended::DefaultChanged)) => continue,
            Ok((_, Ended::Stopped)) => return,
            // It went, or cannot be opened: again in a moment.
            _ => heard.gone.store(true, Ordering::Relaxed),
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

    fn mics() -> Vec<AudioEndpoint> {
        let one = |id: &str, name: &str| AudioEndpoint { id: id.into(), name: name.into() };
        vec![one("desk", "Microphone (Some Desk Mic)"), one("mix", "Stereo Mix (Some Card)"), one("vd", "Headset Microphone (Virtual Desktop Audio)"), one("ear", "Earphones (Some Radio)"), one("cam", "Webcam (Some Camera)")]
    }

    /// The person's own choice, then what VRChat has, then the headset's: before what Windows is set to, which is the desk's as often.
    #[test]
    fn the_headset_s_own_goes_before_windows_default() {
        let ids = |f: &Facts| likely(f, &mics(), [Some("cam"), Some("desk")], &|id| id == "ear").into_iter().map(|a| (a.0.unwrap(), a.1)).collect::<Vec<_>>();
        let all = |of: &[(&str, Which)]| of.iter().map(|(id, w)| (id.to_string(), *w)).collect::<Vec<_>>();
        let mut f = Facts { driver: 3, ..Default::default() };
        // (Neither what is played nor what is on the radio is ever tried.)
        assert_eq!(ids(&f), all(&[("vd", Which::Headset), ("cam", Which::Calls), ("desk", Which::Windows)]));
        f.vrchat = Some("Microphone (Some Desk Mic)".into());
        assert_eq!(ids(&f), all(&[("desk", Which::VrChats), ("vd", Which::Headset), ("cam", Which::Calls)]));
        // (They chose the one on the radio themselves; one that was chosen and is not there is none.)
        f.chosen = "ear".into();
        assert_eq!(ids(&f)[0], ("ear".to_string(), Which::Chosen));
        f.chosen = "left at home".into();
        assert_eq!(ids(&f)[0].0, "desk");
        assert_eq!(likely(&f, &[], [None, None], &|_| false), [(None, Which::Windows)]);
    }

    fn run(h: &mut Hunt, seconds: f32, of: &dyn Fn(usize) -> Sound) -> bool {
        let mut found = false;
        for _ in 0..(seconds / 0.03).round() as usize {
            let n = h.heard.len();
            // (One that is closed says nothing.)
            let all: Vec<Sound> = (0..n).map(|i| if h.opens(i) { of(i) } else { Sound { dead: true, ..Default::default() } }).collect();
            found |= h.step(0.03, &all);
        }
        found
    }
    const VOICE: Sound = Sound { voice: true, over: 20.0, dead: false, gone: false };
    const ROOM: Sound = Sound { voice: false, over: 0.0, dead: false, gone: false };
    const DEAD: Sound = Sound { voice: false, over: 0.0, dead: true, gone: false };

    #[test]
    fn it_changes_over_to_the_one_that_hears_them_and_stays() {
        let mut h = Hunt::new(3, false);
        // The first is silent while they talk: one of the others has them.
        assert!(!run(&mut h, 2.9, &|_| DEAD) && !h.opens(1));
        assert!(run(&mut h, 1.0, &|i| if i == 1 { VOICE } else { DEAD }));
        assert!(h.on == 1 && !h.opens(0) && !h.opens(2), "{h:?}");
        // They say nothing for minutes: it stays with that one, and opens no other.
        assert!(!run(&mut h, 200.0, &|_| ROOM) && h.on == 1 && !h.opens(0));
        // It gives nothing at all any more, and another has them.
        assert!(run(&mut h, 60.0, &|i| if i == 2 { VOICE } else { DEAD }) && h.on == 2);
        // It is pulled out.
        assert!(run(&mut h, 1.0, &|i| if i == 2 { Sound { gone: true, ..DEAD } } else if i == 0 { VOICE } else { ROOM }) && h.on == 0);
    }

    #[test]
    fn the_likeliest_of_two_that_hear_them_is_the_one() {
        let mut h = Hunt::new(3, false);
        run(&mut h, 4.0, &|_| ROOM);
        assert!(h.wide && h.opens(2));
        // The one across the room is a moment earlier.
        run(&mut h, 0.12, &|i| if i == 2 { VOICE } else { ROOM });
        assert!(run(&mut h, 1.0, &|i| if i > 0 { VOICE } else { ROOM }) && h.on == 1, "{h:?}");
        // One that has them from the first word is never left.
        let mut h = Hunt::new(3, false);
        assert!(run(&mut h, 0.3, &|_| VOICE) && h.on == 0 && !h.wide);
        run(&mut h, 30.0, &|_| ROOM);
        assert!(h.on == 0 && !h.wide);
        // And one that was the right one the last time is taken as that, however quiet they are.
        let mut h = Hunt::new(3, true);
        run(&mut h, 40.0, &|_| ROOM);
        assert!(!h.wide);
    }

    /// The headset lies about and hears them from across the room: the one before them has them, however loud either is.
    #[test]
    fn the_one_that_hears_them_far_clearer_is_the_one() {
        let mut h = Hunt::new(3, false);
        run(&mut h, 4.0, &|_| ROOM);
        assert!(run(&mut h, 1.0, &|i| if i > 0 { Sound { over: [0.0, 8.0, 30.0][i], ..VOICE } } else { ROOM }) && h.on == 2, "{h:?}");
    }

    /// The log says why a mouth stayed shut, by what became of the sound.
    #[test]
    fn it_is_known_why_a_mouth_stayed_shut() {
        let says = |made: [f32; 4], wants: f32, open: f32, jaw: f32| Tally::reason(&[made[0], made[1], made[2], made[3], 0.5], wants, open, usize::from(open > 0.0), jaw);
        assert_eq!(says([2.0, 1.0, 0.0, 0.0], 0.6, 0.5, 0.0), "the voice opened it");
        assert_eq!(says([2.0, 1.0, 0.0, 0.0], 0.4, 0.0, 0.5), "the face had it as far open already");
        assert_eq!(says([2.0, 1.0, 0.0, 0.0], 0.6, 0.0, 0.0), "shut: a voice was heard and the mouth did not follow it");
        assert_eq!(says([0.0; 4], 0.0, 0.0, 0.3), "shut: nothing was louder than the room");
        assert_eq!(says([0.1, 3.0, 0.4, 0.0], 0.0, 0.0, 0.0), "shut: what was heard has no pitch, as a breath");
        assert_eq!(says([0.0, 0.1, 0.2, 2.0], 0.0, 0.0, 0.0), "shut: a voice far under how loud this person was before");
        // Counted from when the log said so last, and anew for another microphone.
        let (h, mut t) = (Heard::new(), Tally::NEW);
        h.tell(&[0.0; VISEMES]);
        let step = |t: &mut Tally, said: u32, no_pitch: u32| {
            *h.why.locked() = Why { said, no_pitch, ..Default::default() };
            t.step(0.03, &h);
        };
        step(&mut t, 500, 40);
        step(&mut t, 650, 90);
        assert!(t.made()[..2].iter().zip([1.5, 0.5]).all(|(a, b)| (a - b).abs() < 1e-4), "{:?}", t.made());
        step(&mut t, 10, 0);
        assert_eq!(t.made()[0], 0.0);
    }

    /// What the log says of a talk: how loud, for how long there was a voice, and of what most.
    #[test]
    fn a_talk_is_counted_for_the_log() {
        let (h, shown) = (Heard::new(), Shown::default());
        let mut t = Tally::NEW;
        t.step(1.0, &h);
        assert!(t.most == -100.0 && t.viseme() == 0, "nothing came yet");
        let mut v = [0.0; VISEMES];
        (v[0], v[10], v[13]) = (0.2, 0.5, 0.3);
        h.loud(-23.0, true);
        h.tell(&v);
        t.step(0.5, &h);
        h.loud(-60.0, false);
        h.tell(&std::array::from_fn(|i| if i == 0 { 1.0 } else { 0.0 }));
        t.step(3.0, &h);
        assert_eq!((t.seconds, t.most, t.voice, t.viseme()), (4.5, -23.0, 0.5, 10));
        shown.picture(0.6, 0.6, 3, 0.02, 1);
        shown.picture(0.2, 0.2, 1, 0.0, 1);
        assert_eq!((f32::from_bits(shown.open.load(Ordering::Relaxed)), shown.shapes.load(Ordering::Relaxed)), (0.6, 3));
        // (Said, and begun anew.)
        t.say(0, &shown);
        assert!(t.seconds == 0.0 && shown.shapes.load(Ordering::Relaxed) == 0 && shown.open.load(Ordering::Relaxed) == 0);
    }

    /// The next mirror knows how loud they are at this microphone, and at another nothing.
    #[test]
    fn how_loud_they_are_is_kept_for_each_microphone() {
        let r = Remembers::default();
        let desk = Some("desk".to_string());
        r.learns(&desk, -20.0);
        r.learns(&None, -31.0);
        r.learns(&desk, -14.0);
        assert_eq!((r.usual(&desk), r.usual(&None), r.usual(&Some("other".into()))), (Some(-14.0), Some(-31.0), None));
    }

    /// A fan is loud and says nothing.
    #[test]
    fn a_hum_is_no_voice() {
        let says = |of: &dyn Fn(usize) -> f32| {
            let mut l = Lively::NEW;
            (0..400).filter(|k| l.step(of(*k), 0.01) && *k > 100).count()
        };
        assert_eq!(says(&|k| -40.0 + (k % 3) as f32), 0);
        assert_eq!(says(&|_| -100.0), 0);
        assert!(says(&|k| if (k / 15) % 2 == 0 { -28.0 } else { -62.0 }) > 250);
    }
}
