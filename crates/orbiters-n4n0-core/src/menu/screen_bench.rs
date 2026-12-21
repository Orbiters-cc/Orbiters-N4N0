//! A bench of the owner's screen (batch 1230, hand screen): a simulated VRChat reads `N4N0/Screen/Pointer` and the 16
//! values as its animator does, once per frame, at 17 to 90 frames a second with the jitter VRChat's frames have, while
//! the sender's own pacing runs against it. Measures, per page and rate, the time from the press to the page's text and to
//! the whole page on the simulated screen, the blocks that never landed (lost) and the steps sent again.
//!
//! Run by hand: `cargo test -p orbiters-n4n0-core screen_bench -- --ignored --nocapture` (`BENCH_OUT=<file>` also writes
//! the tables there, `BENCH_RUNS` seeds per cell, 20 by default). Nothing of VRChat runs: the model's assumptions are
//! written at [`Vrchat`].

use super::*;
use crate::menu::{Contact, Page, Target};
use crate::youtube::{Results, Video};
use std::time::{Duration, Instant};

/// A small deterministic generator (xorshift64*), so every run of the bench is the same.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in [0, 1).
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Normal, mean 0, deviation 1.
    fn normal(&mut self) -> f64 {
        let (u, v) = (self.unit().max(1e-12), self.unit());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

/// How VRChat's frames come: `fps` on average, each interval varying (log-normal, 10 %), now and then one twice as long (a
/// hitch, 2 % of frames). `drop_to`: from the press on, the rate falls to this (a heavy avatar appears, a loading) while
/// the sender's measure is still the old rate's.
#[derive(Clone, Copy)]
pub(super) struct Rate {
    pub fps: f64,
    pub drop_to: Option<f64>,
}

/// How the simulated VRChat applies and echoes.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Model {
    /// Everything that arrived before a frame applies in it, in order; changed parameters are echoed once a frame.
    InOrder,
    /// The documented reorder ("VRChat applied the values before their pointer", 2026-10-21): an Int is applied one frame
    /// late with a 25 % chance (order among Ints kept); echoes as in-order.
    IntsLate,
    /// In order, and VRChat sends nothing back.
    NoEcho,
}

/// The simulated VRChat (assumptions, from the sender's own comments, contracts `Docs/n4n0.md`, Screen, and the OSC
/// capture of 2026-11-30: "VRChat sends a parameter only when it changes, every frame while it changes"):
/// - a message arrives 0.3 ms after it is sent (localhost UDP), the 17 messages of a step 0.02 ms apart;
/// - at each frame VRChat applies what arrived since the last ([`Model`]), then the animator writes the 16 values into
///   the block the pointer names (255 clears the memory, 0 writes nothing), then the parameters that changed in the frame
///   are sent back, arriving 0.3 ms later.
pub(super) struct Vrchat {
    frames: Vec<f64>,
    next_frame: usize,
    /// (applies at frame index, is int, value index, pointer, byte)
    queue: Vec<(usize, bool, usize, i32, u8)>,
    last_int_frame: usize,
    model: Model,
    rng: Rng,
    pointer: i32,
    values: [u8; LOCAL_VALUES],
    pub memory: [u8; BANK],
    blocks: usize,
    /// Echoes on their way: (arrives at, pointer or value index, value).
    pub echoes: Vec<(f64, Option<usize>, i32)>,
}

impl Vrchat {
    fn new(rate: Rate, seed: u64, model: Model, start: f64, horizon: f64, blocks: usize) -> Self {
        let mut rng = Rng::new(seed);
        let mut frames = Vec::new();
        let mut t = start - rng.unit() * 1000.0 / rate.fps;
        while t < horizon {
            frames.push(t);
            let fps = if t >= 0.0 { rate.drop_to.unwrap_or(rate.fps) } else { rate.fps };
            let mut interval = 1000.0 / fps * (0.10 * rng.normal()).exp();
            if rng.unit() < 0.02 {
                interval *= 2.0;
            }
            t += interval;
        }
        Self {
            frames,
            next_frame: 0,
            queue: Vec::new(),
            last_int_frame: 0,
            model,
            rng,
            pointer: 0,
            values: [0; LOCAL_VALUES],
            memory: [0; BANK],
            blocks,
            echoes: Vec::new(),
        }
    }

    /// The frame index applying something that arrives at `at`.
    fn frame_after(&self, at: f64) -> usize {
        self.frames.partition_point(|&f| f < at)
    }

    fn next_frame_at(&self) -> f64 {
        self.frames.get(self.next_frame).copied().unwrap_or(f64::INFINITY)
    }

    /// The steps of one turn, sent at `at` as one burst, in order.
    fn send(&mut self, at: f64, sends: &[Send]) {
        let mut arrive = at + 0.3;
        for send in sends {
            let mut push = |me: &mut Self, int: bool, index: usize, pointer: i32, byte: u8| {
                let mut frame = me.frame_after(arrive);
                if int {
                    if me.model == Model::IntsLate && me.rng.unit() < 0.25 {
                        frame += 1;
                    }
                    frame = frame.max(me.last_int_frame);
                    me.last_int_frame = frame;
                }
                me.queue.push((frame, int, index, pointer, byte));
                arrive += 0.02;
            };
            match send {
                Send::Rest => push(self, true, 0, 0, 0),
                Send::Pointer(b) => push(self, true, 0, *b as i32 + 1, 0),
                Send::Clear => push(self, true, 0, LOCAL_CLEAR, 0),
                Send::Values(_, bytes) => {
                    for (i, &b) in bytes.iter().enumerate() {
                        push(self, false, i, 0, b);
                    }
                }
            }
        }
    }

    /// Runs VRChat's next frame; returns its time.
    fn frame(&mut self) -> f64 {
        let k = self.next_frame;
        let now = self.frames[k];
        let (pointer, values) = (self.pointer, self.values);
        let mut i = 0;
        while i < self.queue.len() {
            if self.queue[i].0 <= k {
                let (_, int, index, p, byte) = self.queue.remove(i);
                if int {
                    self.pointer = p;
                } else {
                    self.values[index] = byte;
                }
            } else {
                i += 1;
            }
        }
        if self.pointer == LOCAL_CLEAR {
            self.memory = [0; BANK];
        } else if self.pointer >= 1 && (self.pointer as usize) <= self.blocks {
            let b = self.pointer as usize - 1;
            for (j, &v) in self.values.iter().enumerate() {
                if let Some(m) = self.memory.get_mut(b * LOCAL_VALUES + j) {
                    *m = v;
                }
            }
        }
        if self.model != Model::NoEcho {
            for j in 0..LOCAL_VALUES {
                if self.values[j] != values[j] {
                    self.echoes.push((now + 0.3, Some(j), self.values[j] as i32));
                }
            }
            if self.pointer != pointer {
                self.echoes.push((now + 0.3, None, self.pointer));
            }
        }
        self.next_frame += 1;
        now
    }

    /// The frame intervals before the press, as the overlay would hand them.
    pub fn intervals_before(&self) -> Vec<f32> {
        self.frames.windows(2).filter(|w| w[1] < 0.0).map(|w| (w[1] - w[0]) as f32).collect()
    }
}

/// A sender's pacing of the owner's steps.
pub(super) trait Pacer {
    /// The steps to send at `now` (ms), as one burst.
    fn turn(&mut self, now: f64, owner: &mut Audience, want: &[u8; BANK]) -> Vec<Send>;
    /// When to be called again (an echo may call it sooner).
    fn due(&self) -> f64;
    /// Told of the frame intervals the overlay measured (before the press).
    fn frames(&mut self, intervals_ms: &[f32]);
    /// VRChat's echo arrived (`index`: a value's, else the pointer's); whether it answers the step waiting.
    fn echo(&mut self, _at: f64, _index: Option<usize>, _value: i32) -> bool {
        false
    }
}

/// Main's pacing, copied from `orbiters-n4n0/src/screen.rs` (`local_step`, `tick`, `next_due`) at 0.3.17-nightly.24:
/// a step every two of VRChat's frames by the slowest tenth (28 to 100 ms, 40 ms unmeasured), three steps a block, once
/// settled a block again every 250 ms. Echoes are not read.
#[derive(Default)]
pub(super) struct MainPacer {
    frame_ms: Option<f32>,
    next_local: f64,
    idle_until: f64,
    settled: bool,
}

impl Pacer for MainPacer {
    fn turn(&mut self, now: f64, owner: &mut Audience, want: &[u8; BANK]) -> Vec<Send> {
        let step = self.frame_ms.map_or(40.0, |ms| 2.0 * ms as f64).clamp(28.0, 100.0);
        let mut out = Vec::new();
        if now >= self.next_local {
            let settled = owner.settled(want);
            if !settled || now >= self.idle_until {
                let send = owner.step(want);
                self.next_local = now + step;
                if send.moves_to_block() && owner.resending() {
                    self.idle_until = now + 250.0;
                }
                out.push(send);
            }
            self.settled = settled;
        }
        out
    }

    fn due(&self) -> f64 {
        if self.settled {
            self.next_local.max(self.idle_until)
        } else {
            self.next_local
        }
    }

    fn frames(&mut self, intervals_ms: &[f32]) {
        let mut sorted: Vec<f32> = intervals_ms.iter().copied().filter(|v| v.is_finite() && *v > 0.0).collect();
        if sorted.len() < 10 {
            return;
        }
        sorted.sort_by(f32::total_cmp);
        self.frame_ms = Some(sorted[sorted.len() * 9 / 10].min(200.0));
    }
}

/// The branch's pacing: [`LocalPace`] itself, on a clock of its own.
pub(super) struct BranchPacer {
    pace: LocalPace,
    base: Instant,
}

impl Default for BranchPacer {
    fn default() -> Self {
        let base = Instant::now();
        Self { pace: LocalPace::new(base), base }
    }
}

impl BranchPacer {
    fn at(&self, ms: f64) -> Instant {
        self.base + Duration::from_secs_f64(ms.max(0.0) / 1000.0)
    }
}

impl Pacer for BranchPacer {
    fn turn(&mut self, now: f64, owner: &mut Audience, want: &[u8; BANK]) -> Vec<Send> {
        let at = self.at(now);
        self.pace.turn(at, owner, want)
    }

    fn due(&self) -> f64 {
        self.pace.due().saturating_duration_since(self.base).as_secs_f64() * 1000.0
    }

    fn frames(&mut self, intervals_ms: &[f32]) {
        self.pace.frames(intervals_ms);
    }

    fn echo(&mut self, at: f64, index: Option<usize>, value: i32) -> bool {
        let at = self.at(at);
        match index {
            None => self.pace.echo_pointer(value, at),
            Some(i) => self.pace.echo_value(i, n4n0::sync_value(value as u8), at),
        }
    }
}

/// A page of the bench: its name and the menu before and after the press.
pub(super) struct BenchPage {
    pub name: &'static str,
    pub before: Menu,
    pub after: Menu,
    pub pictures: bool,
    /// The element pressed after (a press shown on the page before's place).
    pub pressed: Option<usize>,
}

fn thumb(seed: u8) -> Picture {
    let pixels: Vec<[f32; 3]> = (0..thumbnail::WIDTH * thumbnail::HEIGHT)
        .map(|i| {
            let (x, y) = ((i % thumbnail::WIDTH) as f32 / 64.0, (i / thumbnail::WIDTH) as f32 / 36.0);
            [(x + seed as f32 * 0.1).fract(), y, ((x * 3.0 + y) * 0.5 + seed as f32 * 0.07).fract()]
        })
        .collect();
    Picture::new(&pixels)
}

/// The main pages: Home as the menu opens (from a closed screen), a YouTube search's results with their five
/// thumbnails, More, Call with four friends, 3D picture.
pub(super) fn pages() -> Vec<BenchPage> {
    let base = || {
        let mut menu = Menu::default();
        menu.pages = super::super::Pages::ALL;
        menu
    };
    let mut out = Vec::new();
    let closed = base();
    let mut home = base();
    home.open();
    out.push(BenchPage { name: "Home (menu opens)", before: closed, after: home.clone(), pictures: false, pressed: None });
    out.push(BenchPage { name: "a press on Home shown", before: home.clone(), after: home.clone(), pictures: false, pressed: Some(2) });
    let mut results = home.clone();
    let _ = results.search_for("lofi");
    let videos = (0..7).map(|i| Video { id: format!("video{i:06}"), title: format!("Lofi beats to study {i}"), channel: "Lofi Girl".into(), duration: Some("1:00:00".into()), live: false });
    let _ = results.results_arrived(1, Results { videos: videos.collect(), continuation: None }, false);
    out.push(BenchPage { name: "YouTube results", before: home.clone(), after: results, pictures: true, pressed: None });
    let mut more = home.clone();
    let _ = more.press(Target::More);
    out.push(BenchPage { name: "More", before: home.clone(), after: more, pictures: false, pressed: None });
    let mut call = home.clone();
    let contacts = (0..4).map(|i| Contact { id: format!("u{i}"), name: format!("Friend number {i}") }).collect();
    call.set_contacts(contacts, true, "");
    let mut call_before = call.clone();
    call_before.page = Page::Home;
    let _ = call.press(Target::Call);
    out.push(BenchPage { name: "Call (4 friends)", before: call_before, after: call, pictures: false, pressed: None });
    let mut photo = home.clone();
    let _ = photo.press(Target::Photo);
    out.push(BenchPage { name: "3D picture", before: home, after: photo, pictures: false, pressed: None });
    out
}

pub(super) fn want_of(menu: &Menu, pictures: bool, size: usize) -> [u8; BANK] {
    want_pressed(menu, pictures, size, None)
}

fn want_pressed(menu: &Menu, pictures: bool, size: usize, pressed: Option<usize>) -> [u8; BANK] {
    let thumbs: Vec<Picture> = (0..7).map(thumb).collect();
    Frame::new(menu, None, pressed, Flags::default(), size, &|id: &str| {
        pictures.then(|| id.strip_prefix("video").and_then(|n| n.parse::<usize>().ok()).and_then(|n| thumbs.get(n).cloned())).flatten()
    })
    .bank
}

/// One run's outcome, in ms from the press.
#[derive(Clone, Copy, Debug)]
pub(super) struct Outcome {
    pub text: Option<f64>,
    pub whole: Option<f64>,
    /// Blocks wrong on the screen when the sender first held the page whole (they wait for the slow resends).
    pub lost: usize,
    /// Pointer steps sent until the screen held the whole page, beyond the blocks the page needed.
    pub repeated: usize,
    /// Steps sent per second once the page is whole (the resends' rate).
    pub idle_steps: f64,
    /// The screen's memory when it first held the whole page, and once the run ended.
    pub memory: [u8; BANK],
    pub last: [u8; BANK],
}

/// The bytes of `want` the page reads; `text`: the header and texts only (layer counts aside).
fn mask(want: &[u8; BANK], size: usize, text: bool) -> Vec<usize> {
    let m = visible(want[PAGE], size);
    (0..BANK).filter(|&i| m[i] && (!text || (i < PICTURES_AT && !(LAYER_COUNTS..LAYER_COUNTS + PICTURES).contains(&i)))).collect()
}

/// Runs a page at a rate with a pacer from `make`. `freeze`: once the sender first holds the page whole, it sends
/// nothing for 400 ms and the blocks still wrong on the screen then are counted as lost (else they wait for the slow
/// resends); the outcome's times are then not used.
pub(super) fn run_page(page: &BenchPage, rate: Rate, seed: u64, model: Model, desktop: bool, freeze: bool, make: &dyn Fn() -> Box<dyn Pacer>) -> Outcome {
    let size = thumbnail::SIZES[0];
    let before = want_of(&page.before, page.pictures, size);
    let want = want_pressed(&page.after, page.pictures, size, page.pressed);
    let horizon = 30_000.0;
    let mut owner = Audience::new(LOCAL_VALUES, size);
    let mut vrchat = Vrchat::new(rate, seed, model, -12_000.0, horizon, bank_bytes(size).div_ceil(LOCAL_VALUES));
    let mut pacer = make();
    if !desktop {
        pacer.frames(&vrchat.intervals_before());
    }
    // Before the press: the page before held whole (or the screen closed and clear), the sender settled on it.
    if before[PAGE] != 0 {
        owner.cleared(true);
        while owner.next(&before).is_some() {}
        vrchat.memory = before;
        for b in 0..BANK {
            if !visible(before[PAGE], size)[b] {
                vrchat.memory[b] = 0;
            }
        }
    } else {
        owner.forget();
    }
    vrchat.next_frame = vrchat.frame_after(0.0);
    let text_mask = mask(&want, size, true);
    let whole_mask = mask(&want, size, false);
    let mut out = Outcome { text: None, whole: None, lost: 0, repeated: 0, idle_steps: 0.0, memory: [0; BANK], last: [0; BANK] };
    let mut rng = Rng::new(seed ^ 0xABCD);
    let mut pointers = 0usize;
    let mut settled_at: Option<f64> = None;
    let mut whole_steps: Option<(f64, usize)> = None;
    let mut steps = 0usize;
    // The sender's next turn: its due time, its thread waking up to a millisecond late.
    let mut sender_at = 0.0;
    let mut now = 0.0;
    while now < horizon {
        let frame_at = vrchat.next_frame_at();
        let echo_at = vrchat.echoes.iter().map(|e| e.0).fold(f64::INFINITY, f64::min);
        let frozen = freeze && settled_at.is_some();
        let turn_at = if frozen { f64::INFINITY } else { sender_at };
        now = frame_at.min(echo_at).min(turn_at);
        if frozen && now > settled_at.unwrap_or(0.0) + 400.0 {
            let wrong: std::collections::BTreeSet<usize> = whole_mask.iter().filter(|&&i| vrchat.memory[i] != want[i]).map(|&i| i / LOCAL_VALUES).collect();
            out.lost = wrong.len();
            return out;
        }
        if now == frame_at {
            let t = vrchat.frame();
            if out.text.is_none() && text_mask.iter().all(|&i| vrchat.memory[i] == want[i]) {
                out.text = Some(t);
            }
            if out.whole.is_none() && whole_mask.iter().all(|&i| vrchat.memory[i] == want[i]) {
                out.whole = Some(t);
                out.memory = vrchat.memory;
                whole_steps = Some((t, steps));
            }
        } else if now == echo_at {
            let arrived: Vec<_> = vrchat.echoes.iter().copied().filter(|e| e.0 <= now).collect();
            vrchat.echoes.retain(|e| e.0 > now);
            let mut answered = false;
            for (at, index, value) in arrived {
                answered |= pacer.echo(at, index, value);
            }
            if answered {
                // The OSC thread wakes the sender's.
                sender_at = sender_at.min(now + 0.2 + 0.8 * rng.unit());
            }
        } else {
            let sends = pacer.turn(now, &mut owner, &want);
            if !sends.is_empty() {
                steps += 1;
                if out.whole.is_none() {
                    pointers += sends.iter().filter(|s| s.moves_to_block()).count();
                }
                vrchat.send(now, &sends);
            }
            if settled_at.is_none() && owner.settled(&want) {
                settled_at = Some(now);
            }
            sender_at = pacer.due().max(now + 0.05) + rng.unit();
        }
        if whole_steps.is_some_and(|(t, _)| now - t > 3_000.0) {
            break;
        }
    }
    if let Some((t, s)) = whole_steps {
        out.idle_steps = (steps - s) as f64 / ((now - t) / 1000.0).max(1e-3);
    }
    let needed = {
        let mut a = Audience::new(LOCAL_VALUES, size);
        a.cleared(true);
        let mut n = 0;
        while a.next(&want).is_some() {
            n += 1;
        }
        n
    };
    out.repeated = pointers.saturating_sub(needed);
    out.last = vrchat.memory;
    out
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        f64::NAN
    } else {
        v[v.len() / 2]
    }
}

fn p90(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        f64::NAN
    } else {
        v[(v.len() * 9 / 10).min(v.len() - 1)]
    }
}

pub(super) fn rates() -> Vec<(String, Rate, bool)> {
    [17.0, 20.0, 30.0, 38.0, 72.0, 90.0]
        .iter()
        .map(|&fps| (format!("{fps} fps"), Rate { fps, drop_to: None }, false))
        .chain([
            ("72 -> 20 fps at the press".to_string(), Rate { fps: 72.0, drop_to: Some(20.0) }, false),
            ("90 -> 17 fps at the press".to_string(), Rate { fps: 90.0, drop_to: Some(17.0) }, false),
            ("desktop 20 fps (no frame times)".to_string(), Rate { fps: 20.0, drop_to: None }, true),
            ("desktop 60 fps (no frame times)".to_string(), Rate { fps: 60.0, drop_to: None }, true),
        ])
        .collect()
}

/// The table for one pacer: per rate and page, text and whole page (median / p90 ms over `runs` seeds) under `model`,
/// lost blocks under each model, repeated blocks (sums over the runs).
pub(super) fn table(title: &str, make: &dyn Fn() -> Box<dyn Pacer>, model: Model, runs: u64) -> String {
    let mut s = format!("\n### {title}\n\n");
    s += "| VRChat | page | text ms (median / p90) | whole page ms (median / p90) | lost blocks (in order / ints late / no echo) | repeated | never whole | resend steps/s |\n|---|---|---|---|---|---|---|---|\n";
    for (label, rate, desktop) in rates() {
        for page in pages() {
            let (mut text, mut whole, mut lost, mut repeated, mut never, mut idle) = (Vec::new(), Vec::new(), [0; 3], 0, 0, Vec::new());
            for seed in 0..runs {
                let o = run_page(&page, rate, seed + 1, model, desktop, false, make);
                for (k, m) in [Model::InOrder, Model::IntsLate, Model::NoEcho].into_iter().enumerate() {
                    lost[k] += run_page(&page, rate, seed + 1, m, desktop, true, make).lost;
                }
                text.extend(o.text);
                match o.whole {
                    Some(w) => whole.push(w),
                    None => never += 1,
                }
                repeated += o.repeated;
                idle.push(o.idle_steps);
            }
            s += &format!(
                "| {label} | {} | {:.0} / {:.0} | {:.0} / {:.0} | {} / {} / {} | {repeated} | {never} | {:.1} |\n",
                page.name,
                median(&mut text.clone()),
                p90(&mut text),
                median(&mut whole.clone()),
                p90(&mut whole),
                lost[0],
                lost[1],
                lost[2],
                median(&mut idle)
            );
        }
    }
    s
}

/// Main against the branch, the medians side by side (in-order VRChat with echoes; Ints late in brackets).
fn comparison(runs: u64) -> String {
    let mut s = String::from("\n### Main against this branch (median ms, in-order VRChat that echoes; Ints late in brackets)\n\n");
    s += "| VRChat | page | text main | text branch | whole main | whole branch | whole: main / branch |\n|---|---|---|---|---|---|---|\n";
    for (label, rate, desktop) in rates() {
        for page in pages() {
            let cell = |make: &dyn Fn() -> Box<dyn Pacer>, model: Model| {
                let (mut text, mut whole) = (Vec::new(), Vec::new());
                for seed in 0..runs {
                    let o = run_page(&page, rate, seed + 1, model, desktop, false, make);
                    text.extend(o.text);
                    whole.extend(o.whole);
                }
                (median(&mut text), median(&mut whole))
            };
            let main: &dyn Fn() -> Box<dyn Pacer> = &|| Box::new(MainPacer::default());
            let branch: &dyn Fn() -> Box<dyn Pacer> = &|| Box::new(BranchPacer::default());
            let (mt, mw) = cell(main, Model::InOrder);
            let (bt, bw) = cell(branch, Model::InOrder);
            let (lt, lw) = cell(branch, Model::IntsLate);
            s += &format!("| {label} | {} | {mt:.0} | {bt:.0} ({lt:.0}) | {mw:.0} | {bw:.0} ({lw:.0}) | {:.2} ({:.2}) |\n", page.name, mw / bw, mw / lw);
        }
    }
    s
}

#[test]
#[ignore = "a bench, run by hand: cargo test -p orbiters-n4n0-core screen_bench -- --ignored --nocapture"]
fn screen_bench() {
    let runs = std::env::var("BENCH_RUNS").ok().and_then(|r| r.parse().ok()).unwrap_or(20);
    let mut out = String::from("## Owner's screen, simulated VRChat\n");
    out += &table("main's pacing (in-order VRChat)", &|| Box::new(MainPacer::default()), Model::InOrder, runs);
    out += &table("this branch's pacing (in-order VRChat that echoes)", &|| Box::new(BranchPacer::default()), Model::InOrder, runs);
    out += &table("this branch's pacing, VRChat applying Ints late (echoes)", &|| Box::new(BranchPacer::default()), Model::IntsLate, runs);
    out += &table("this branch's pacing, VRChat sending no echo", &|| Box::new(BranchPacer::default()), Model::NoEcho, runs);
    out += &comparison(runs);
    println!("{out}");
    if let Ok(path) = std::env::var("BENCH_OUT") {
        std::fs::write(path, &out).expect("bench output written");
    }
}

/// What the screen shows once filled is the same with either pacing: the page's bytes on the simulated screen, compared
/// whole, at every rate and page (the memory is what the screen's shader draws, so the same memory is the same pixels).
#[test]
fn the_branch_s_pacing_fills_the_same_screen_as_main_s() {
    for (_, rate, desktop) in rates().into_iter().filter(|(l, ..)| l.starts_with("20") || l.starts_with("90") || l.starts_with("72 ->") || l.starts_with("desktop 20")) {
        for page in pages() {
            for model in [Model::InOrder, Model::IntsLate, Model::NoEcho] {
                let main = run_page(&page, rate, 7, model, desktop, false, &|| Box::new(MainPacer::default()));
                let branch = run_page(&page, rate, 7, model, desktop, false, &|| Box::new(BranchPacer::default()));
                let want = want_pressed(&page.after, page.pictures, thumbnail::SIZES[0], page.pressed);
                let shown = mask(&want, thumbnail::SIZES[0], false);
                assert!(branch.whole.is_some(), "{}: whole", page.name);
                assert!(shown.iter().all(|&i| branch.memory[i] == want[i]), "{}: the page", page.name);
                assert!(shown.iter().all(|&i| branch.last[i] == want[i]), "{}: the page stays", page.name);
                if main.whole.is_some() {
                    assert!(shown.iter().all(|&i| branch.memory[i] == main.memory[i]), "{}: as main's", page.name);
                }
            }
        }
    }
}

/// Blocks lost over the main pages, three seeds each, VRChat (in order, then Ints late) falling from 90 to 17 frames a
/// second at the press, the sender's measure still 90's.
pub(super) fn lost_when_slowing(make: &dyn Fn() -> Box<dyn Pacer>) -> usize {
    let rate = Rate { fps: 90.0, drop_to: Some(17.0) };
    let mut lost = 0;
    for page in pages() {
        for seed in 1..=3 {
            for model in [Model::InOrder, Model::IntsLate] {
                lost += run_page(&page, rate, seed, model, false, true, make).lost;
            }
        }
    }
    lost
}

/// The sandbox turn's presses on the owner's screen (batch 1230): the right index finger's tip and aim senders' proximities
/// (`N4N0/Screen/Touch/R0..3`, `N4N0/Screen/Aim/R0..3`), frame by frame, for a press at the middle of each target in turn:
/// YouTube on Home, then l, o, f, i and Search. Each frame is read back here by the app's own [`touch::Pointer`]: it must
/// say the point pressed, within 3 pixels. What VRChat does with these values sent over OSC is not proven.
/// `RECIPE_OUT=<file> RECIPE_SIZE=<screen size> RECIPE_EYE=<eye height m> cargo test -p orbiters-n4n0-core press_recipe -- --ignored`
#[test]
#[ignore = "writes the sandbox turn's press recipe"]
fn press_recipe() {
    use crate::menu::layout::{cached, ScreenPage, HEIGHT, WIDTH};
    use crate::menu::touch::{self, Geometry, Pointer, PRESS_DEPTH, RECEIVERS};
    let size = std::env::var("RECIPE_SIZE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let eye = std::env::var("RECIPE_EYE").ok().and_then(|v| v.parse().ok());
    let geometry = Geometry::of(size, eye);
    let proximity = |at: [f64; 3]| -> [f32; 4] {
        RECEIVERS.map(|r| {
            let d = ((at[0] - r[0]).powi(2) + (at[1] - r[1]).powi(2) + (at[2] - r[2]).powi(2)).sqrt();
            (1.0 - (d - geometry.sender) / geometry.reach).clamp(0.0, 1.0) as f32
        })
    };
    let mut menu = Menu::default();
    menu.pages = super::super::Pages::ALL;
    menu.open();
    let mut steps = Vec::new();
    let now = Instant::now();
    for target in [Target::YouTube, Target::Key('l'), Target::Key('o'), Target::Key('f'), Target::Key('i'), Target::Search] {
        let layout = cached(ScreenPage::of(&menu));
        let rect = layout.elements.iter().find(|e| e.target == target).unwrap_or_else(|| panic!("{target:?} not on {:?}", layout.page)).rect;
        let (px, py) = (rect.x as f64 + rect.w as f64 / 2.0, rect.y as f64 + rect.h as f64 / 2.0);
        let x = px / WIDTH as f64 * touch::WIDTH - touch::WIDTH / 2.0;
        let y = touch::HEIGHT / 2.0 - py / HEIGHT as f64 * touch::HEIGHT;
        // In from 6 cm in front to 4 mm in front, held, back out: 12 frames each way at 30 a second.
        let depths: Vec<f64> = (0..12).map(|i| -0.06 + (0.056 * i as f64 / 11.0)).chain([-0.004; 6]).chain((0..12).map(|i| -0.004 - 0.056 * i as f64 / 11.0)).collect();
        let mut pointer = Pointer::default();
        let mut pressed = false;
        let frames: Vec<String> = depths.iter().map(|z| {
            let tip = [x, y, *z];
            let aim = [x, y, *z - geometry.aim];
            let (t, a) = (proximity(tip), proximity(aim));
            let reading = pointer.read(t, a, &geometry, now);
            if let Ok((rx, ry)) = reading.point {
                assert!((rx as f64 - px).abs() <= 3.0 && (ry as f64 - py).abs() <= 3.0, "{target:?}: read at ({rx}, {ry}), not ({px}, {py})");
            }
            pressed |= *z > PRESS_DEPTH;
            format!("{{\"tip\":{t:?},\"aim\":{a:?}}}")
        }).collect();
        assert!(pressed);
        steps.push(format!("{{\"target\":\"{target:?}\",\"x\":{px},\"y\":{py},\"frames\":[{}]}}", frames.join(",")));
        let _ = menu.press(target);
    }
    let json = format!("{{\"size\":{size},\"eye\":{},\"steps\":[{}]}}", eye.map_or("null".into(), |e: f64| e.to_string()), steps.join(","));
    if let Ok(out) = std::env::var("RECIPE_OUT") { std::fs::write(out, &json).unwrap(); }
    println!("{json}");
}
