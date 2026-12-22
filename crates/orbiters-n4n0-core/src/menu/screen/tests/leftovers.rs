//! What the screen draws after pages came and went, on a stand-in for the avatar: its animator reads the parameters once
//! a frame (the last value of each wins), keeps the memory while the screen is open and loses it when it closes, and writes
//! a material word only while the memory's word is, or was, not zero. That is what the built test avatar's own controller
//! does (played in Unity 2022.3.22f1, 2026-12-22), and what left "3D capture" out of Home and old titles in the results in
//! that night's films.

use super::*;
use crate::menu::{Menu, Pages, Results, Target, Video};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const WORDS: usize = BANK / 2;

pub(super) struct Avatar {
    /// The parameters as the last messages left them.
    parameters: HashMap<String, f32>,
    memory: [f32; WORDS],
    drawn: [f32; WORDS],
    /// Values a block, and the first pointer: the owner's or everyone else's.
    block: usize,
    first: usize,
    open: bool,
}

impl Avatar {
    pub(super) fn owner() -> Self {
        Self { parameters: HashMap::new(), memory: [0.0; WORDS], drawn: [0.0; WORDS], block: LOCAL_VALUES, first: 1, open: false }
    }

    fn everyone(sync: usize) -> Self {
        Self { block: sync, first: first_pointer(sync), ..Self::owner() }
    }

    fn of_owner(&self) -> bool {
        self.first == 1
    }

    pub(super) fn receive(&mut self, messages: Vec<Message>) {
        for (address, value) in messages {
            let value = match value {
                OscType::Float(f) if self.of_owner() => f,
                // Synced on 8 bits.
                OscType::Float(f) => (f * 127.0).round() / 127.0,
                OscType::Int(i) => i as f32,
                OscType::Bool(b) => f32::from(u8::from(b)),
                other => panic!("{other:?}"),
            };
            self.parameters.insert(address, value);
        }
    }

    fn value(&self, name: &str) -> f32 {
        self.parameters.get(&parameter(name)).copied().unwrap_or(0.0)
    }

    pub(super) fn frame(&mut self) {
        let pointer = self.value(if self.of_owner() { local::POINTER } else { params::TEXT_POINTER }) as usize;
        let blocks = BANK.div_ceil(self.block);
        let block = (self.first..self.first + blocks).contains(&pointer).then(|| pointer - self.first);
        self.open = if self.of_owner() { self.value(local::OPEN) != 0.0 } else { pointer != 254 && (self.open || block.is_some()) };
        if !self.open {
            self.memory = [0.0; WORDS];
            return;
        }
        let digit = |i: usize| {
            let v = self.value(&if self.of_owner() { local::value(i) } else { params::text_sync(i) });
            if v >= 0.0 { v * 127.0 } else { 256.0 + v * 127.0 }
        };
        let mut next = self.memory;
        if let Some(b) = block {
            for j in 0..self.block / 2 {
                next[b * self.block / 2 + j] = digit(2 * j) + 256.0 * digit(2 * j + 1);
            }
        } else if self.of_owner() && pointer == 255 {
            next = [0.0; WORDS];
        }
        for k in 0..WORDS {
            if self.memory[k] != 0.0 || next[k] != 0.0 {
                self.drawn[k] = next[k];
            }
        }
        self.memory = next;
    }

    /// Byte `i` as the shader reads it.
    pub(super) fn shows(&self, i: usize) -> u8 {
        let w = self.drawn[i / 2];
        let high = ((w + 0.5) / 256.0).floor();
        if i % 2 == 1 { high as u8 } else { (w - high * 256.0).round() as u8 }
    }

    /// The bytes page `want` reads that show something else.
    pub(super) fn wrong(&self, want: &[u8; BANK]) -> Vec<usize> {
        let mask = visible(want[PAGE], 72);
        (0..BANK).filter(|&i| mask[i] && self.shows(i) != want[i]).collect()
    }
}

pub(super) struct Random(pub(super) u64);

impl Random {
    pub(super) fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Pages a wearer goes through; `None` closes the menu.
pub(super) fn pages() -> Vec<(&'static str, Option<[u8; BANK]>)> {
    let picture = |seed: u8| {
        let pixels: Vec<[f32; 3]> = (0..thumbnail::WIDTH * thumbnail::HEIGHT).map(|i| [(i as f32 * 0.013 + f32::from(seed) * 0.1).fract(), (i as f32 * 0.0007).fract(), 0.4]).collect();
        Picture::new(&pixels)
    };
    let mut menu = Menu { pages: Pages::ALL, ..Default::default() };
    menu.open();
    let home = Frame::new(&menu, None, None, Flags::default(), 72, &|_| None).bank;
    let results = |menu: &mut Menu, number: u32, titles: [&str; 5], thumb: &Picture| {
        let _ = menu.search_for("retro");
        let videos = titles.iter().enumerate().map(|(i, t)| Video { id: format!("v{number}{i}"), title: (*t).into(), channel: "RetroRetro".into(), duration: Some(if number == 1 { "1:26:36" } else { "8:13" }.into()), live: false }).collect();
        let _ = menu.results_arrived(number.into(), Results { videos, continuation: None }, false);
        Frame::new(menu, None, None, Flags::default(), 72, &|_| Some(thumb.clone())).bank
    };
    assert_eq!(home[PAGE], ScreenPage::HomeQuietStay as u8, "the Home of the films");
    let capture = Frame::layout(&menu).elements.iter().position(|e| e.target == Target::Photo).expect("Home's 3D capture");
    let long = results(&mut menu, 1, ["SPECIAL RETRO MIX _ DJ_LE REQUIN and more of it", "Full Video: KANIMAA - RETRO | Suriya", "RETRO DISCO PARTY MEGAMIX | BEST OF ALL", "Christmas in a Future That Never Happened", "Best Retro Party Hits 80's 90's RETRO"], &picture(1));
    let short = results(&mut menu, 2, ["One", "Two", "Three", "Four", "Five"], &picture(4));
    // What the films showed missing: the results hide the element with 3D capture's number, and Home hides nothing there.
    assert!(long[HIDDEN + capture / 7] >> (capture % 7) & 1 == 1 && home[HIDDEN + capture / 7] >> (capture % 7) & 1 == 0, "element {capture}");
    assert!(long != short && long[PAGE] == short[PAGE] && home[PAGE] != long[PAGE]);
    vec![
        ("home", Some(home)),
        ("long results", Some(long)),
        ("closed", None),
        ("home after results", Some(home)),
        ("closed", None),
        ("short results", Some(short)),
        ("home from results", Some(home)),
        ("long results again", Some(long)),
        ("short results, same page", Some(short)),
        ("closed", None),
        ("short results again", Some(short)),
    ]
}

/// When the stand-in's VRChat echoes a pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Echoes {
    None,
    /// As a pointer is applied.
    Applied,
    /// As it arrives, even if it is applied a frame later.
    Arrived,
}

/// How its steps are paced: timed, two of VRChat's frames as measured, or by the frames it drew, each heard of `late` frames
/// after its animator read the parameters (SteamVR counts a frame once VRChat handed it over).
#[derive(Clone, Copy, Debug, PartialEq)]
enum News {
    Timed,
    Frames { late: f64, echoes: Echoes },
}

/// The owner's screen as the app drives it (`orbiters_n4n0::screen::tick`), paced by [`LocalPace`]. VRChat's frames
/// wobble, with `Echoes::Arrived` one pointer in four is taken a frame after the values sent with it (never seen of VRChat;
/// the second writing must put right what that spoils), and with `lossy` a frame hitches for a quarter of a
/// second every two seconds or so, always (one frame then takes only the last of a burst: blocks and clears are lost), and
/// one step in fifty never arrives while the page fills (a rest lost writes a block with the next one's bytes). Returns each
/// page's name, bytes wrong at the end, and seconds until it was sent whole and until it was right for good, and whether it ever was.
fn owner(fps: f64, seed: u64, lossy: bool, news: News) -> Vec<(&'static str, usize, f64, f64, bool)> {
    let mut random = Random(seed * 7919 + 1);
    let (mut avatar, mut screen) = (Avatar::owner(), Audience::owner(72));
    let base = Instant::now();
    let at = |s: f64| base + Duration::from_secs_f64(s);
    let mut pace = LocalPace::new(base);
    // Each page long enough for its slow resends to repair what was lost (a block's turn may be lost twice).
    let held = match (lossy, news) {
        (false, _) => 35.0,
        (true, News::Timed) => 120.0,
        (true, _) => 60.0,
    };
    pace.frames(&[(1000.0 / fps) as f32; 30]);
    let (mut now, mut frame_at, mut frame) = (0.0f64, 0.0f64, 0u32);
    // The frames drawn, not heard of yet; a pointer to apply a frame late.
    let mut heard: std::collections::VecDeque<(f64, u32)> = Default::default();
    let mut late: Vec<Message> = Vec::new();
    // VRChat takes messages, and echoes the pointer at once, whatever its frames do.
    let take = |now: f64, pace: &mut LocalPace, avatar: &mut Avatar, messages: Vec<Message>| {
        for (_, value) in &messages {
            // (`Arrived`: a late one echoes twice here, which changes nothing.)
            if let (OscType::Int(v), News::Frames { echoes: Echoes::Applied | Echoes::Arrived, .. }) = (value, news) {
                pace.echoed(*v, at(now));
            }
        }
        avatar.receive(messages);
    };
    let mut out = Vec::new();
    for (name, want) in pages() {
        avatar.receive(vec![local_open(want.is_some())]);
        let (start, mut right_at, mut sent_at, mut was_right) = (now, None, None, false);
        if want.is_none() {
            screen.closed();
        }
        pace.forget();
        while now < start + if want.is_some() { held } else { 0.5 } {
            let step_at = if want.is_some() { pace.due(at(now)).saturating_duration_since(base).as_secs_f64() + 1e-6 } else { f64::MAX };
            now = frame_at.min(step_at.max(now)).min(heard.front().map_or(f64::MAX, |h| h.0));
            if now >= frame_at {
                avatar.frame();
                take(now, &mut pace, &mut avatar, std::mem::take(&mut late));
                let hitch = if lossy && random.next() < 0.5 / fps { 0.25 } else { 0.0 };
                if let News::Frames { late, .. } = news {
                    // Up to 3 ms more for the overlay's look and its way to the service.
                    let told = now + (late + 0.4 * (random.next() - 0.5)).max(0.0) / fps + 0.003 * random.next();
                    heard.push_back((told.max(heard.back().map_or(0.0, |h| h.0)), frame));
                    frame += 1;
                }
                frame_at = now + (0.8 + 0.4 * random.next()) / fps + hitch;
                if let Some(want) = want {
                    right_at = if avatar.wrong(&want).is_empty() { right_at.or(Some(now - start)) } else { None };
                    was_right |= right_at.is_some();
                }
                continue;
            }
            if let Some((_, index)) = heard.pop_front_if(|h| h.0 <= now) {
                pace.drew(index, at(now));
            }
            let Some(want) = want else { continue };
            if screen.settled(&want) {
                sent_at = sent_at.or(Some(now - start));
            }
            let sends = pace.turn(at(now), &mut screen, &want);
            if sends.is_empty() || (lossy && !screen.resending() && random.next() < 0.02) {
                continue;
            }
            take(now, &mut pace, &mut avatar, std::mem::take(&mut late));
            for (address, value) in sends.iter().flat_map(local_messages) {
                if let (OscType::Int(v), News::Frames { echoes: Echoes::Arrived, .. }, true) = (&value, news, random.next() < 0.25) {
                    pace.echoed(*v, at(now));
                    late.push((address, value));
                } else {
                    take(now, &mut pace, &mut avatar, vec![(address, value)]);
                }
            }
        }
        if let Some(want) = want {
            out.push((name, avatar.wrong(&want).len(), sent_at.unwrap_or(f64::NAN), right_at.unwrap_or(f64::NAN), was_right));
        }
    }
    out
}

fn right_whatever_came_before(news: News) {
    for fps in [20.0, 30.0, 72.0] {
        for lossy in [false, true] {
            let runs: Vec<_> = (0..4).map(|seed| owner(fps, seed, lossy, news)).collect();
            for page in 0..runs[0].len() {
                let mut at: Vec<f64> = runs.iter().map(|r| r[page].3).collect();
                at.sort_by(f64::total_cmp);
                let wrong = runs.iter().map(|r| r[page].1).max().unwrap();
                eprintln!("{news:?}, {fps} fps{}: {}: sent whole after {:.2} s, right after {:.2} s (slowest {:.2}), {wrong} bytes wrong at worst", if lossy { ", losses" } else { "" }, runs[0][page].0, runs[0][page].2, at[at.len() / 2], at[at.len() - 1]);
            }
            for (seed, run) in runs.iter().enumerate() {
                for (name, wrong, _, _, was_right) in run {
                    // Timed, a hitch may lose a rest among the slow resends, which their next round repairs.
                    assert!(*wrong == 0 || news == News::Timed && lossy && *was_right, "{name} at {fps} fps, losses {lossy}, seed {seed}, {news:?}: {wrong}");
                }
            }
        }
    }
}

#[test]
fn the_owner_s_screen_never_keeps_an_earlier_page() {
    right_whatever_came_before(News::Timed);
}

/// Paced by VRChat's frames, heard of soon after its animator read them or two frames later.
#[test]
fn paced_by_vrchat_s_frames_the_owner_s_screen_never_keeps_an_earlier_page() {
    for late in [0.3, 1.0, 2.0] {
        right_whatever_came_before(News::Frames { late, echoes: Echoes::Applied });
    }
    for echoes in [Echoes::None, Echoes::Arrived] {
        right_whatever_came_before(News::Frames { late: 1.0, echoes });
    }
}

/// With steady frames no step is lost: a page is right once its first writing went, and that takes no more steps than it
/// has blocks (three a block until 0.3.17).
#[test]
fn paced_by_vrchat_s_frames_no_step_is_lost_and_pages_come_sooner() {
    for fps in [20.0, 30.0, 72.0] {
        for seed in 0..3 {
            for (name, _, sent, right, _) in owner(fps, seed, false, News::Frames { late: 1.0, echoes: Echoes::Applied }) {
                assert!(right <= sent + 4.0 / fps, "{name} at {fps} fps: sent whole after {sent:.2} s, right after {right:.2}");
            }
        }
    }
}

/// A page is drawn over whatever another run of the app left: the avatar stays worn while the app restarts.
#[test]
fn an_app_started_again_draws_over_what_the_last_one_left() {
    let pages = pages();
    let (long, home) = (pages[1].1.unwrap(), pages[0].1.unwrap());
    let mut avatar = Avatar::owner();
    for want in [long, home] {
        avatar.receive(vec![local_open(true)]);
        let mut screen = Audience::owner(72);
        let mut steps = 0;
        while !screen.whole(&want) {
            avatar.receive(local_messages(&screen.step(&want)));
            avatar.frame();
            steps += 1;
            assert!(steps < 400, "it ends");
        }
        assert_eq!(avatar.wrong(&want), Vec::<usize>::new());
        avatar.receive(vec![local_open(false)]);
        avatar.frame();
    }
}

/// Everyone else's screen, whose blanks are synced on 8 bits, and which closing clears.
#[test]
fn everyone_else_s_screen_never_keeps_an_earlier_page() {
    for sync in [8, 16] {
        let (mut avatar, mut screen) = (Avatar::everyone(sync), Audience::new(sync, 72));
        screen.cleared(false);
        for (name, want) in pages() {
            let Some(want) = want else {
                avatar.receive(synced_close());
                avatar.frame();
                screen.cleared(true);
                continue;
            };
            let (mut blocks, mut readable) = (0, 0);
            while !screen.settled(&want) {
                let send = screen.step(&want);
                blocks += usize::from(send.moves_to_block());
                avatar.receive(synced_messages(sync, &send));
                avatar.frame();
                if (HEADER..PICTURES_AT).any(|i| want[i] != 0 && avatar.shows(i) != want[i]) {
                    readable = blocks + 1;
                }
                assert!(blocks < 400, "it ends");
            }
            eprintln!("{sync} values: {name}: its texts after {readable} blocks, all of it after {blocks}");
            assert_eq!(avatar.wrong(&want), Vec::<usize>::new(), "{name}, {sync} values");
        }
    }
}

/// The owner's messages, frame by frame at 30 fps, for the built avatar's own controller (a Unity project that loads the
/// .vrca plays them and compares what its material holds): `ORBITERS_SCREEN_STEPS=<file> cargo test -p orbiters-n4n0-core
/// the_steps_for_the_built_avatar -- --ignored`.
#[test]
#[ignore = "writes a file for the avatar's own controller, run by hand"]
fn the_steps_for_the_built_avatar() {
    let mut out = String::new();
    let mut screen = Audience::owner(72);
    let mut say = |messages: Vec<Message>, frames: usize| {
        for (address, value) in messages {
            let value = match value {
                OscType::Float(f) => f64::from(f),
                OscType::Int(i) => f64::from(i),
                OscType::Bool(b) => f64::from(u8::from(b)),
                other => panic!("{other:?}"),
            };
            out += &format!("set {} {value}\n", address.trim_start_matches(orbiters_core::osc::PARAMETERS_PREFIX));
        }
        out += &format!("frames {frames}\n");
    };
    let mut wanted = Vec::new();
    for (name, want) in pages() {
        say(vec![local_open(want.is_some())], 6);
        let Some(want) = want else {
            screen.closed();
            continue;
        };
        // As `LocalPace` sends them by VRChat's frames, each step for two frames: a block's rest, values and pointer
        // together, but for the second writing's rests.
        let mask = visible(want[PAGE], 72);
        let bytes: Vec<String> = (0..bank_bytes(72)).map(|i| if mask[i] { want[i].to_string() } else { "-".into() }).collect();
        let (mut more, mut first) = (2 * 60, true);
        while more > 0 {
            more -= usize::from(screen.whole(&want));
            let send = screen.step(&want);
            let mut messages = local_messages(&send);
            let mut last = send;
            while last != Send::Clear && !last.moves_to_block() && (last != Send::Rest || !screen.resending()) {
                last = screen.step(&want);
                messages.extend(local_messages(&last));
            }
            if last == Send::Clear {
                screen.clear_read();
            }
            say(messages, 2);
            if first && screen.settled(&want) {
                // Right at its first writing already.
                first = false;
                wanted.push(format!("{name}, first writing|{}", bytes.join(" ")));
                say(vec![(format!("want{}", wanted.len() - 1), OscType::Int(0))], 0);
            }
        }
        wanted.push(format!("{}|{}", name, bytes.join(" ")));
        say(vec![(format!("want{}", wanted.len() - 1), OscType::Int(0))], 0);
    }
    std::fs::write(std::env::var("ORBITERS_SCREEN_STEPS").unwrap(), out + &wanted.join("\n")).unwrap();
}

/// How many steps each page takes until it was sent whole, whatever the frame rate.
#[test]
fn steps_per_page() {
    let mut screen = Audience::owner(72);
    for (name, want) in pages() {
        let Some(want) = want else { screen.closed(); continue };
        let mut steps = 0;
        while !screen.settled(&want) {
            let send = screen.step(&want);
            // As `LocalPace` does: a block in one step, a clear known to be read.
            match send {
                Send::Clear => screen.clear_read(),
                Send::Rest => { screen.step(&want); screen.step(&want); }
                Send::Values(..) => { screen.step(&want); }
                Send::Pointer(_) => unreachable!(),
            }
            steps += 1;
        }
        eprintln!("STEPS {name}: {steps}");
        while !screen.whole(&want) { screen.step(&want); }
    }
}
