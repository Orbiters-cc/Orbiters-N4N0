//! What the owner sees of a results page, and when, on a stand-in for the avatar with both of the owner's channels: the
//! screen's memory (as `leftovers`) and the full pictures' textures, which decode one picture at a time (contracts
//! `Docs/n4n0-picture.md`, CRT A: 18 frames, 12 held, one idle). The app as it was in 0.3.17-nightly.37, its steps 45 ms apart
//! as measured in VRChat on 2026-12-22 (110 picture chunks in five seconds), the first frame-paced one filmed beside it, and the app now.
//! The first two have to come out as they were filmed.

use super::leftovers::{pages, Avatar, Random};
use super::*;
use crate::menu::pictures::{self as full, Full, Lane, OwnerPace};
use orbiters_contracts::n4n0::picture::{chunk, Header};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WAS_STEP: f64 = 0.045;

#[derive(Clone, Copy, Debug, PartialEq)]
enum App {
    /// 0.3.17-nightly.37: three timed steps a block, chunks timed.
    Nightly37,
    /// Filmed beside it: two steps a block, two frames each, chunks timed.
    TwoSteps,
    Now,
}

/// CRT A and B, frame by frame.
#[derive(Default)]
struct Textures {
    /// Each slot's bytes there, and the frame they came in.
    bytes: Vec<Vec<Option<u64>>>,
    /// The job: slot, layers, the frame it began.
    job: Option<(usize, usize, u64)>,
    next: usize,
    /// Layers each slot shows, and the decodes done.
    shown: [usize; 5],
    decodes: u32,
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
                    self.decodes += 1;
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
    steps: u32,
    /// Steps until every text and every row's coarse picture were sent.
    steps_to_coarse: u32,
    texts: f64,
    coarse: f64,
    sharp: [f64; 5],
    decodes: u32,
    /// Bytes of the page wrong at the end.
    wrong: usize,
    sent: full::ChunkCounts,
}

/// A results page after Home. The frames wobble by a fifth, a grab in a hundred misses the chunk.
/// With `lossy` one burst in twenty never arrives, and a frame hitches for a quarter of a second every two seconds or so.
fn results(fps: f64, seed: u64, app: App, lossy: bool) -> Seen {
    let was = app != App::Now;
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
    let (mut pace, mut lane, mut chunks) = (LocalPace::new(base), if was { Lane::local_layers_first() } else { Lane::local() }, OwnerPace::new(base));
    pace.frames(&[(1000.0 / fps) as f32; 30]);
    lane.want(&wanted);
    let mut values: Option<Vec<u8>> = None;
    let (mut now, mut frame_at, mut n) = (0.0, random.next() / fps, 0u64);
    let mut heard: std::collections::VecDeque<(f64, u32)> = Default::default();
    let (mut step_at, mut chunk_at, mut repair, mut frames_told) = (0.0, 0.0, None, 2);
    let mut seen = Seen { texts: f64::NAN, coarse: f64::NAN, sharp: [f64::NAN; 5], ..Default::default() };
    let mask = visible(want[PAGE], 72);
    // The app has heard of frames before.
    for i in 0..10u32 {
        pace.drew(i, base);
    }
    while now < 30.0 {
        let next = if was { if app == App::TwoSteps { chunk_at } else { f64::min(step_at, chunk_at) } } else {
            let due = pace.due(at(now)).min(chunks.due(&pace, at(now))).min(repair.map_or(at(1e4), at));
            due.saturating_duration_since(base).as_secs_f64() + 1e-6
        };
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
            frames_told += 1;
            if !was {
                pace.drew(index, at(now));
            }
        }
        let sends = if !was {
            pace.turn(at(now), &mut screen, &want)
        } else if app == App::TwoSteps {
            let mut sends = Vec::new();
            if frames_told >= 2 {
                frames_told = 0;
                sends.push(screen.step(&want));
                if matches!(sends[0], Send::Values(..)) {
                    sends.push(screen.step(&want));
                }
            }
            sends
        } else if now >= step_at {
            step_at = now + WAS_STEP;
            vec![screen.step(&want)]
        } else {
            Vec::new()
        };
        if !sends.is_empty() && !screen.resending() {
            if (0..PICTURES).any(|p| screen.sent[LAYER_COUNTS + p] == 0) || screen.sent[PAGE] != want[PAGE] {
                seen.steps_to_coarse = seen.steps + 1;
            }
            seen.steps += 1;
        }
        let arrives = !lossy || random.next() > 0.05;
        for send in sends.iter().filter(|_| arrives) {
            if let Some(p) = send.pointer().filter(|_| !was) {
                pace.echoed(p, at(now));
            }
            avatar.receive(local_messages(send));
        }
        let went = if !was {
            chunks.turn(at(now), &pace, &mut lane)
        } else if now >= chunk_at {
            chunk_at = now + WAS_STEP;
            lane.next_chunk()
        } else {
            None
        };
        if let Some(c) = went {
            if lossy && random.next() < 0.05 {
                continue;
            }
            for (i, &b) in c.bytes.iter().enumerate() {
                chunks.echoed(i, n4n0::sync_value(b), &pace, at(now));
            }
            values = Some(c.bytes);
        } else if !lane.wants() && repair.is_none() {
            repair = Some(now + if was { 10.0 } else { 0.5 });
        }
        if repair.is_some_and(|t| now >= t) {
            lane.again();
            repair = Some(1e4);
        }
    }
    seen.wrong = avatar.wrong(&want).len();
    (seen.decodes, seen.sent) = (textures.decodes, chunks.counts);
    seen
}

/// Bursts lost and frames hitching: the page still ends right and every picture sharp.
#[test]
fn with_losses_a_results_page_ends_right_and_every_picture_sharp() {
    for fps in [20.0, 30.0, 72.0] {
        let runs: Vec<Seen> = (0..5).map(|seed| results(fps, seed, App::Now, true)).collect();
        let last = runs.iter().flat_map(|s| s.sharp).fold(0.0, f64::max);
        eprintln!("{fps} fps, losses: every picture sharp after {last:.1} s at the slowest; chunks {:?}", runs[0].sent);
        for s in &runs {
            assert!(s.wrong == 0 && s.sharp.iter().all(|t| t.is_finite()), "{fps} fps: {s:?}");
        }
        assert!(runs.iter().any(|s| s.sent.lost > 0));
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

#[test]
fn a_results_page_is_read_sooner_and_every_picture_ends_sharp() {
    for fps in [20.0, 27.0, 45.0, 72.0] {
        let [was, two, now] = [App::Nightly37, App::TwoSteps, App::Now].map(|app| (0..5).map(|seed| results(fps, seed, app, false)).collect::<Vec<_>>());
        let of = |runs: &[Seen], f: &dyn Fn(&Seen) -> f64| median(runs.iter().map(f).collect());
        for (name, runs) in [("nightly.37", &was), ("two steps", &two), ("now", &now)] {
            let sharp: Vec<String> = (0..5).map(|p| format!("{:.1}", of(runs, &|s| s.sharp[p]))).collect();
            eprintln!(
                "{fps} fps, {name}: steps {} (texts and coarse pictures {}), texts {:.2} s, coarse {:.2}, sharp {} s, all {:.2} (slowest {:.2}), {} decodes, chunks {:?}",
                runs[0].steps, runs[0].steps_to_coarse, of(runs, &|s| s.texts), of(runs, &|s| s.coarse), sharp.join(" "),
                of(runs, &|s| s.sharp.iter().copied().fold(0.0, f64::max)), runs.iter().flat_map(|s| s.sharp).fold(0.0, f64::max), runs[0].decodes, runs[0].sent
            );
        }
        let all_sharp = |s: &Seen| s.sharp.iter().copied().fold(0.0, f64::max);
        // As filmed, from the coarse pictures on (what came before includes the search's answer): nightly.37 at 27 fps showed a
        // sharp picture then and one more every 1.1 s, the last 4.4 s later; the two steps' app at 20 fps still had a
        // coarse one more than ten seconds later.
        if fps == 27.0 {
            for (k, filmed) in [0.0, 1.2, 2.2, 3.3, 4.4].into_iter().enumerate() {
                let stand_in = of(&was, &|s| { let mut t = s.sharp; t.sort_by(f64::total_cmp); t[k] - s.coarse });
                assert!((stand_in - filmed).abs() < 0.6, "sharp picture {k}: {stand_in:.1} s after the coarse ones, filmed {filmed}");
            }
        } else if fps == 20.0 {
            assert!(two.iter().filter(|s| !(all_sharp(s) - s.coarse < 9.0)).count() * 2 > two.len(), "{two:?}");
        }
        assert!(of(&now, &|s| s.texts) < 0.8 * of(&was, &|s| s.texts) && of(&now, &all_sharp) < 0.8 * of(&was, &all_sharp), "{fps} fps");
        for s in &now {
            assert!(s.sharp.iter().all(|t| t.is_finite()), "{fps} fps: a picture stays coarse: {s:?}");
            assert_eq!(s.sent.lost, 0, "every value comes back here");
            // No step lost: the texts are there before the coarse pictures, not at the page's second writing.
            assert!(s.texts < s.coarse, "{fps} fps: {s:?}");
        }
    }
}
