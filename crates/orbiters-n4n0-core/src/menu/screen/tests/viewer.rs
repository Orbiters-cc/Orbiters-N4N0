//! What the owner sees of a results page, and when, on a stand-in for the avatar with both of the owner's channels: the
//! screen's memory (as `leftovers`) and the full pictures' textures, which decode one picture at a time (contracts
//! `Docs/n4n0-picture.md`, CRT A: 18 frames, 12 held, one idle).

use super::leftovers::{pages, Avatar, Random};
use super::*;
use crate::menu::pictures::{self as full, Full, Lane, OwnerPace};
use orbiters_contracts::n4n0::picture::{chunk, Header};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// CRT A and B, frame by frame.
#[derive(Default)]
struct Textures {
    /// Each slot's bytes there, and the frame they came in.
    bytes: Vec<Vec<Option<u64>>>,
    /// The job: slot, layers, the frame it began.
    job: Option<(usize, usize, u64)>,
    next: usize,
    /// Layers each slot shows.
    shown: [usize; 5],
}

impl Textures {
    fn frame(&mut self, n: u64, values: Option<&[u8]>, streams: &[Arc<Vec<u8>>]) {
        self.bytes.resize(5, vec![None; 2048]);
        if let Some((slot, start, payload)) = values.and_then(chunk::parse_local) {
            for i in start..start + payload.len() {
                self.bytes[slot][i].get_or_insert(n);
            }
        }
        // A byte counts in its layer's sum four frames after it was drawn.
        let whole = |slot: usize| {
            let there = |r: std::ops::Range<usize>| r.into_iter().all(|i| self.bytes[slot][i].is_some_and(|at| n >= at + 4));
            let h = Header::parse(&streams[slot]).unwrap();
            if there(0..32) { (0..3).take_while(|&j| { let (a, b) = h.layer(j).unwrap(); there(a..b) }).count() } else { 0 }
        };
        match self.job {
            Some((slot, layers, since)) => {
                if n == since + 18 {
                    self.shown[slot] = layers;
                } else if n >= since + 30 {
                    self.job = None;
                }
            }
            None => {
                if let Some(slot) = (0..5).map(|k| (self.next + k) % 5).find(|&s| whole(s) > self.shown[s]) {
                    self.job = Some((slot, whole(slot), n));
                    self.next = (slot + 1) % 5;
                }
            }
        }
    }
}

#[derive(Debug, Default, Clone)]
struct Seen {
    texts: f64,
    coarse: f64,
    sharp: [f64; 5],
    /// Bytes of the page wrong at the end.
    wrong: usize,
    sent: full::ChunkCounts,
}

/// A results page after Home. The frames wobble by a fifth, a grab in a hundred misses the chunk.
/// With `lossy` one burst in twenty never arrives, and a frame hitches for a quarter of a second every two seconds or so.
fn results(fps: f64, seed: u64, lossy: bool) -> Seen {
    let mut random = Random(seed * 6007 + 5);
    let all = pages();
    let (home, want) = (all[0].1.unwrap(), all[1].1.unwrap());
    let streams: Vec<Arc<Vec<u8>>> = (0..5u32)
        .map(|k| {
            // Pictures with something in them, at the size real thumbnails come to (about 640 bytes).
            let pixels = (0..320 * 180u32).flat_map(|i| { let (x, y) = (i % 320, i / 320); [(x * 3 + k * 40) as u8, ((y * 5) ^ (x / 7)) as u8, ((x + y) * 2) as u8] }).collect();
            Full::from_rgb(&crate::picture::Rgb { width: 320, height: 180, pixels }).stream(k as usize, &want[PICTURES_AT + k as usize * 72..][..72]).unwrap()
        })
        .collect();
    let wanted: Vec<_> = streams.iter().cloned().enumerate().collect();
    let (mut avatar, mut screen, mut textures) = (Avatar::owner(), Audience::owner(72), Textures::default());
    avatar.receive(vec![local_open(true)]);
    while !screen.whole(&home) {
        avatar.receive(local_messages(&screen.step(&home)));
        avatar.frame();
    }
    let base = Instant::now();
    let at = |s: f64| base + Duration::from_secs_f64(s);
    let (mut pace, mut lane, mut chunks) = (LocalPace::new(base), Lane::local(), OwnerPace::new(base));
    pace.frames(&[(1000.0 / fps) as f32; 30]);
    lane.want(&wanted);
    let mut values: Option<Vec<u8>> = None;
    let (mut now, mut frame_at, mut n) = (0.0, random.next() / fps, 0u64);
    let mut heard: std::collections::VecDeque<(f64, u32)> = Default::default();
    let mut repair = None;
    let mut seen = Seen { texts: f64::NAN, coarse: f64::NAN, sharp: [f64::NAN; 5], ..Default::default() };
    let mask = visible(want[PAGE], 72);
    // The app has heard of frames before.
    for i in 0..10u32 {
        pace.drew(i, base);
    }
    while now < 30.0 {
        let due = pace.due(at(now)).min(chunks.due(&pace, at(now))).min(repair.map_or(at(1e4), at));
        let next = due.saturating_duration_since(base).as_secs_f64() + 1e-6;
        // (Never twice at one instant: the thread sleeps at least a little.)
        now = frame_at.min(next.max(now + 5e-4)).min(heard.front().map_or(f64::MAX, |h| h.0));
        if now >= frame_at {
            avatar.frame();
            textures.frame(n, values.as_deref().filter(|_| random.next() > 0.01), &streams);
            let shows = |i: usize| avatar.shows(i) == want[i];
            if seen.texts.is_nan() && shows(PAGE) && (TEXT..PICTURES_AT).all(|i| !mask[i] || shows(i)) {
                seen.texts = now;
            }
            if seen.coarse.is_nan() && (0..5).all(|p| avatar.shows(LAYER_COUNTS + p) > 0) {
                seen.coarse = now;
            }
            for p in 0..5 {
                if seen.sharp[p].is_nan() && textures.shown[p] == 3 && avatar.shows(LAYER_COUNTS + p) > 0 {
                    seen.sharp[p] = now;
                }
            }
            n += 1;
            heard.push_back((now + (1.0 + 0.4 * (random.next() - 0.5)) / fps + 0.003 * random.next(), 10 + n as u32));
            frame_at = now + (0.8 + 0.4 * random.next()) / fps + if lossy && random.next() < 0.5 / fps { 0.25 } else { 0.0 };
            continue;
        }
        if let Some((_, index)) = heard.pop_front_if(|h| h.0 <= now) {
            pace.drew(index, at(now));
        }
        let sends = pace.turn(at(now), &mut screen, &want);
        let arrives = !lossy || random.next() > 0.05;
        for send in sends.iter().filter(|_| arrives) {
            if let Some(p) = send.pointer() {
                pace.echoed(p, at(now));
            }
            avatar.receive(local_messages(send));
        }
        if let Some(c) = chunks.turn(at(now), &pace, &mut lane) {
            if lossy && random.next() < 0.05 {
                continue;
            }
            for (i, &b) in c.bytes.iter().enumerate() {
                chunks.echoed(i, n4n0::sync_value(b), &pace, at(now));
            }
            values = Some(c.bytes);
        } else if !lane.wants() && repair.is_none() {
            repair = Some(now + 0.5);
        }
        if repair.is_some_and(|t| now >= t) {
            lane.again();
            repair = Some(1e4);
        }
    }
    seen.wrong = avatar.wrong(&want).len();
    seen.sent = chunks.counts;
    seen
}

/// Bursts lost and frames hitching: the page still ends right and every picture sharp.
#[test]
fn with_losses_a_results_page_ends_right_and_every_picture_sharp() {
    for fps in [20.0, 30.0, 72.0] {
        let runs: Vec<Seen> = (0..5).map(|seed| results(fps, seed, true)).collect();
        let last = runs.iter().flat_map(|s| s.sharp).fold(0.0, f64::max);
        eprintln!("{fps} fps, losses: every picture sharp after {last:.1} s at the slowest; chunks {:?}", runs[0].sent);
        for s in &runs {
            assert!(s.wrong == 0 && s.sharp.iter().all(|t| t.is_finite()), "{fps} fps: {s:?}");
        }
        assert!(runs.iter().any(|s| s.sent.lost > 0));
    }
}

/// Every frame rate twice: what differs from one seed to the next is the frames' wobble and the grabs that miss.
#[test]
fn a_results_page_loses_no_step_and_every_picture_ends_sharp() {
    for fps in [20.0, 27.0, 45.0, 72.0] {
        for s in (0..2).map(|seed| results(fps, seed, false)) {
            assert!(s.sharp.iter().all(|t| t.is_finite()), "{fps} fps: a picture stays coarse: {s:?}");
            assert_eq!(s.sent.lost, 0, "every value comes back here");
            // No step lost: the texts are there before the coarse pictures, not at the page's second writing.
            assert!(s.texts < s.coarse, "{fps} fps: {s:?}");
        }
    }
}
