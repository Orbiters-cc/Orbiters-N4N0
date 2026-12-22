//! What the screen draws after pages came and went, on a stand-in for the avatar: its animator reads the parameters once
//! a frame (the last value of each wins), keeps the memory while the screen is open and loses it when it closes, and writes
//! a material word only while the memory's word is, or was, not zero. That is what the built test avatar's own controller
//! does (played in Unity 2022.3.22f1, 2026-12-22), and what left "3D capture" out of Home and old titles in the results in
//! that night's films.

use super::*;
use crate::menu::{Menu, Pages, Results, Target, Video};
use std::collections::HashMap;

const WORDS: usize = BANK / 2;

struct Avatar {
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
    fn owner() -> Self {
        Self { parameters: HashMap::new(), memory: [0.0; WORDS], drawn: [0.0; WORDS], block: LOCAL_VALUES, first: 1, open: false }
    }

    fn everyone(sync: usize) -> Self {
        Self { block: sync, first: first_pointer(sync), ..Self::owner() }
    }

    fn of_owner(&self) -> bool {
        self.first == 1
    }

    fn receive(&mut self, messages: Vec<Message>) {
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

    fn frame(&mut self) {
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
    fn shows(&self, i: usize) -> u8 {
        let w = self.drawn[i / 2];
        let high = ((w + 0.5) / 256.0).floor();
        if i % 2 == 1 { high as u8 } else { (w - high * 256.0).round() as u8 }
    }

    /// The bytes page `want` reads that show something else.
    fn wrong(&self, want: &[u8; BANK]) -> Vec<usize> {
        let mask = visible(want[PAGE], 72);
        (0..BANK).filter(|&i| mask[i] && self.shows(i) != want[i]).collect()
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Pages a wearer goes through; `None` closes the menu.
fn pages() -> Vec<(&'static str, Option<[u8; BANK]>)> {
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

/// The owner's screen as the app drives it (`orbiters_n4n0::screen::tick`): a step every two of VRChat's frames as
/// measured, a resend every 250 ms. VRChat's frames wobble, and with `lossy` one hitches for a quarter of a second every two seconds or so, always (one
/// frame then takes only the last of a burst: blocks and clears are lost), and one step in fifty never arrives while the
/// page fills (a rest lost writes a block with the next one's bytes). Returns each page's name, bytes wrong at the end, and
/// seconds until it was sent whole and until it was right for good.
fn owner(fps: f64, seed: u64, lossy: bool) -> Vec<(&'static str, usize, f64, f64)> {
    let mut random = Random(seed * 7919 + 1);
    let (mut avatar, mut screen) = (Avatar::owner(), Audience::owner(72));
    let step = (2.0 / fps).clamp(0.028, 0.1);
    let (mut now, mut frame_at, mut step_at, mut idle_until) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut out = Vec::new();
    for (name, want) in pages() {
        avatar.receive(vec![local_open(want.is_some())]);
        let (start, mut right_at, mut sent_at) = (now, None, None);
        if want.is_none() {
            screen.closed();
        }
        while now < start + if want.is_some() { 60.0 } else { 0.5 } {
            now = frame_at.min(step_at.max(now));
            if now >= frame_at {
                avatar.frame();
                let hitch = if lossy && random.next() < 0.5 / fps { 0.25 } else { 0.0 };
                frame_at = now + (0.8 + 0.4 * random.next()) / fps + hitch;
                if let Some(want) = want {
                    right_at = if avatar.wrong(&want).is_empty() { right_at.or(Some(now - start)) } else { None };
                }
                continue;
            }
            step_at = now + step;
            let Some(want) = want else { continue };
            if screen.settled(&want) {
                sent_at = sent_at.or(Some(now - start));
            }
            if !screen.whole(&want) || now >= idle_until {
                let send = screen.step(&want);
                if !(lossy && !screen.resending() && random.next() < 0.02) {
                    avatar.receive(local_messages(&send));
                }
                if send.moves_to_block() && screen.resending() {
                    idle_until = now + 0.25;
                }
            }
        }
        if let Some(want) = want {
            out.push((name, avatar.wrong(&want).len(), sent_at.unwrap_or(f64::NAN), right_at.unwrap_or(f64::NAN)));
        }
    }
    out
}

#[test]
fn the_owner_s_screen_never_keeps_an_earlier_page() {
    for fps in [20.0, 30.0, 72.0] {
        for lossy in [false, true] {
            let runs: Vec<_> = (0..6).map(|seed| owner(fps, seed, lossy)).collect();
            for page in 0..runs[0].len() {
                let mut at: Vec<f64> = runs.iter().map(|r| r[page].3).collect();
                at.sort_by(f64::total_cmp);
                let wrong = runs.iter().map(|r| r[page].1).max().unwrap();
                eprintln!("{fps} fps{}: {}: sent whole after {:.2} s, right after {:.2} s (slowest {:.2}), {wrong} bytes wrong at worst", if lossy { ", losses" } else { "" }, runs[0][page].0, runs[0][page].2, at[at.len() / 2], at[at.len() - 1]);
            }
            for (seed, run) in runs.iter().enumerate() {
                for (name, wrong, ..) in run {
                    assert_eq!(*wrong, 0, "{name} at {fps} fps, losses {lossy}, seed {seed}");
                }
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
        while !screen.whole(&want) {
            let send = screen.step(&want);
            say(local_messages(&send), 2);
        }
        for _ in 0..3 * 60 {
            let send = screen.step(&want);
            say(local_messages(&send), 2);
        }
        let mask = visible(want[PAGE], 72);
        let bytes: Vec<String> = (0..bank_bytes(72)).map(|i| if mask[i] { want[i].to_string() } else { "-".into() }).collect();
        wanted.push(format!("{}|{}", name, bytes.join(" ")));
        say(vec![(format!("want{}", wanted.len() - 1), OscType::Int(0))], 0);
    }
    std::fs::write(std::env::var("ORBITERS_SCREEN_STEPS").unwrap(), out + &wanted.join("\n")).unwrap();
}
