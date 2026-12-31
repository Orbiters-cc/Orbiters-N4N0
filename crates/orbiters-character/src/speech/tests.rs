use super::*;
use crate::made_up::{Build, character};

/// A voice with these resonances, `pitch` times a second, as long as said: made of sines, no recording.
fn voice(f: [f32; 3], pitch: f32, loud: f32, seconds: f32) -> Vec<f32> {
    let at = [f[0], f[1], f[2], 3500.0, 4500.0];
    let wide = at.map(|f| 60.0 + 0.05 * f);
    let tones: Vec<(f32, f32)> =
        (1..(7000.0 / pitch) as usize).map(|n| n as f32 * pitch).map(|f| (f, (throat_says(f, &at, &wide) / rising(f).max(1e-6)).sqrt())).collect();
    let all: f32 = tones.iter().map(|t| t.1 * t.1 * 0.5).sum::<f32>().sqrt();
    (0..(seconds * RATE as f32) as usize)
        .map(|i| tones.iter().map(|(f, a)| a * (2.0 * PI * f * i as f32 / RATE as f32 + f * 0.7).sin()).sum::<f32>() * loud / all)
        .collect()
}
/// Noise between two frequencies.
fn hiss(from: f32, to: f32, loud: f32, seconds: f32) -> Vec<f32> {
    let mut seed = 7u32;
    let mut some = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / 16_777_216.0
    };
    let tones: Vec<(f32, f32)> = (0..160).map(|_| (from + (to - from) * some(), some() * 6.3)).collect();
    let k = loud / (tones.len() as f32 * 0.5).sqrt();
    (0..(seconds * RATE as f32) as usize).map(|i| tones.iter().map(|(f, p)| (2.0 * PI * f * i as f32 / RATE as f32 + p).sin()).sum::<f32>() * k).collect()
}
/// What it says most of the second half of a sound, after a second of a quiet room.
fn says(sound: &[f32]) -> [f32; VISEMES] {
    let mut e = Ear::new();
    e.hear(std::iter::repeat_n(0.0, RATE as usize));
    e.hear(sound[..sound.len() / 2].iter().copied());
    let mut sum = [0.0; VISEMES];
    let mut n = 0.0;
    for part in sound[sound.len() / 2..].chunks_exact(HOP) {
        e.hear(part.iter().copied());
        sum.iter_mut().zip(e.visemes()).for_each(|(s, v)| *s += v);
        n += 1.0;
    }
    sum.map(|s| s / n)
}
/// How far a mouth is open for what the ear hears now.
fn opens(e: &Ear) -> f32 {
    e.visemes().iter().zip(OPENS).map(|(v, o)| v * o).sum()
}
/// How far the mouth goes for each hundredth of a second of it.
fn mouth(e: &mut Ear, sound: &[f32]) -> Vec<f32> {
    let mut m = Mouth { shows: vec![((0, 0), OPENS)], ..Default::default() };
    let mut out = vec![];
    sound
        .chunks_exact(HOP)
        .map(|part| {
            e.hear(part.iter().copied());
            out.clear();
            m.go(0.01, Some(e.visemes()), &mut out);
            m.open()
        })
        .collect()
}
/// It comes and goes, so many times a second.
fn waves(sound: Vec<f32>, often: f32) -> Vec<f32> {
    sound.into_iter().enumerate().map(|(i, s)| s * (PI * often * i as f32 / RATE as f32).sin().powi(2)).collect()
}
fn decibels(d: f32) -> f32 {
    10f32.powf(d / 20.0)
}
/// Three words of a vowel, each a quarter of a second.
fn words(d: f32) -> Vec<f32> {
    (0..3).flat_map(|_| [voice([730.0, 1090.0, 2440.0], 120.0, decibels(d), 0.25), vec![0.0; RATE as usize / 4]].concat()).collect()
}
fn most(v: &[f32; VISEMES]) -> usize {
    (0..VISEMES).max_by(|a, b| v[*a].total_cmp(&v[*b])).unwrap()
}

#[test]
fn vowels_are_heard_from_a_deep_and_from_a_high_voice() {
    for (f, is) in
        [([730.0, 1090.0, 2440.0], AA), ([270.0, 2290.0, 3010.0], IH), ([530.0, 1840.0, 2480.0], E), ([570.0, 840.0, 2410.0], OH), ([300.0, 870.0, 2240.0], OU)]
    {
        for (long, pitch) in [(1.0, 110.0), (1.17, 210.0)] {
            let v = says(&voice(f.map(|f| f * long), pitch, 0.1, 0.6));
            assert_eq!(most(&v), is, "{f:?} x{long}: {v:.2?}");
        }
    }
}

#[test]
fn hisses_are_told_from_vowels_and_from_each_other() {
    for (from, to, is) in [(4800.0, 7600.0, SS), (2000.0, 4000.0, CH)] {
        // Right after a vowel, as in a word.
        let mut e = Ear::new();
        e.hear(std::iter::repeat_n(0.0, RATE as usize));
        e.hear(voice([730.0, 1090.0, 2440.0], 120.0, 0.1, 0.3));
        e.hear(hiss(from, to, 0.05, 0.1));
        assert_eq!(most(e.visemes()), is, "{:.2?}", e.visemes());
        // By itself it is a breath.
        assert_eq!(most(&says(&hiss(from, to, 0.05, 0.5))), SIL);
    }
}

#[test]
fn a_quiet_room_and_a_muted_microphone_leave_the_mouth_closed() {
    let mut e = Ear::new();
    e.hear(std::iter::repeat_n(0.0, RATE as usize));
    assert_eq!((e.visemes()[SIL], e.visemes()[AA]), (1.0, 0.0));
    // The hum of a room for some seconds, then a voice, then muted.
    e.hear(hiss(100.0, 5000.0, 0.002, 3.0));
    assert!(e.visemes()[SIL] > 0.99, "{:?}", e.visemes());
    e.hear(voice([730.0, 1090.0, 2440.0], 120.0, 0.1, 0.4));
    assert!(e.visemes()[AA] > 0.5);
    // (Closed at once; that the talk is over is known a moment later.)
    e.hear(std::iter::repeat_n(0.0, LOOK));
    assert!(opens(&e) < 0.01, "{:.2?}", e.visemes());
    e.hear(std::iter::repeat_n(0.0, RATE as usize / 5));
    assert!(e.visemes()[SIL] > 0.99);
    e.hear([f32::NAN, f32::INFINITY, -9.0].into_iter().cycle().take(4 * LOOK));
    assert!(e.visemes().iter().all(|v| v.is_finite()));
}

/// What a microphone at a mouth has all the time and is no word: before anybody spoke, and right after somebody did. Two thirds of it opened the
/// mouth, as far as speech does.
#[test]
fn a_breath_a_fan_and_a_key_leave_the_mouth_shut() {
    let key = || [hiss(500.0, 6000.0, 0.1, 0.03), vec![0.0; RATE as usize / 8]].concat();
    let sounds: [(&str, Vec<f32>); 6] = [
        ("breath through the mouth", waves(hiss(300.0, 5500.0, decibels(-42.0), 6.0), 0.7)),
        ("breath through the nose", waves(hiss(150.0, 1800.0, decibels(-46.0), 6.0), 0.6)),
        ("breath onto the microphone", waves(hiss(40.0, 1200.0, decibels(-28.0), 6.0), 0.7)),
        ("a quiet one", waves(hiss(300.0, 5500.0, decibels(-54.0), 6.0), 0.7)),
        ("fan", hiss(60.0, 4000.0, decibels(-40.0), 6.0)),
        ("keys", (0..30).flat_map(|_| key()).collect()),
    ];
    for (name, sound) in &sounds {
        for talked in [false, true] {
            let mut e = Ear::new();
            e.hear(std::iter::repeat_n(0.0, RATE as usize));
            if talked {
                (0..3).for_each(|_| _ = e.hear(words(-14.0)));
                e.hear(std::iter::repeat_n(0.0, RATE as usize));
            }
            let m = mouth(&mut e, sound);
            let open = m.iter().filter(|m| **m > 0.08).count() as f32 / m.len() as f32;
            assert!(open < 0.02, "{name}, talked before: {talked}: open {:.0} % of the time, {:.2} at most", open * 100.0, m.iter().copied().fold(0.0, f32::max));
        }
    }
}

/// Speech opens the mouth clearly at a loud microphone and at a quiet one; and one person's loud words further than their soft ones.
#[test]
fn speech_opens_the_mouth_and_loud_speech_further_than_soft() {
    let far = |e: &mut Ear, d: f32| mouth(e, &words(d)).chunks_exact(50).map(|w| w.iter().copied().fold(0.0, f32::max)).fold(1.0, f32::min);
    for d in [-8.0, -26.0, -42.0] {
        let mut e = Ear::new();
        e.hear(std::iter::repeat_n(0.0, RATE as usize));
        let (first, then) = (far(&mut e, d), far(&mut e, d));
        assert!(first > 0.3 && then > 0.6, "{d} dB: {first:.2}, {then:.2}");
    }
    let mut e = Ear::new();
    (0..3).for_each(|_| _ = far(&mut e, -14.0));
    let (loud, soft) = (far(&mut e, -14.0), far(&mut e, -26.0));
    assert!(soft > 0.2 && loud > soft + 0.15, "{loud:.2}, {soft:.2}");
    // And what is known of them goes with them to the next ear.
    let usual = e.usual().unwrap();
    assert!((-18.0..-12.0).contains(&usual), "{usual}");
}

/// A room and what a microphone adds itself: noise that never repeats, each sample another, less of it the higher it is.
fn room(d: f32, seconds: f32) -> Vec<f32> {
    let (mut seed, mut low) = (99u32, 0.0);
    let sound: Vec<f32> = (0..(seconds * RATE as f32) as usize)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            low += ((seed >> 8) as f32 / 8_388_608.0 - 1.0 - low) * 0.5;
            low
        })
        .collect();
    let loud = (sound.iter().map(|s| s * s).sum::<f32>() / sound.len() as f32).sqrt();
    sound.into_iter().map(|s| s / loud * decibels(d)).collect()
}

/// The same words at a loud microphone and at one that gives next to nothing, each with a room under them: every word opens the mouth from the first on,
/// as far at the one as at the other, and it closes between them. (At -45 decibels it stayed shut for a whole talk, 2026-12-30.)
#[test]
fn how_loud_a_microphone_is_makes_no_difference_to_the_mouth() {
    for (d, noise) in [(-6.0, -45.0), (-30.0, -60.0), (-45.0, -65.0), (-45.0, -60.0), (-55.0, -72.0)] {
        for before in ["nothing", "a room", "loud words"] {
            let mut e = Ear::new();
            match before {
                "nothing" => {}
                "a room" => _ = e.hear(room(noise, 1.0)),
                _ => (0..4).for_each(|_| _ = e.hear(words(-6.0).into_iter().zip(room(noise, 1.5)).map(|(a, b)| a + b))),
            }
            let said: Vec<f32> = words(d).into_iter().chain(words(d)).zip(room(noise, 3.0)).map(|(a, b)| a + b).collect();
            let m = mouth(&mut e, &said);
            let far: Vec<f32> = m.chunks_exact(50).map(|w| w.iter().copied().fold(0.0, f32::max)).collect();
            // (Who was much louder a moment ago is heard again within a second of talk, and opens it as far a little later.)
            let quieter = before == "loud words" && d < -25.0;
            let from = if quieter { 2 } else { usize::from(before == "nothing") };
            assert!(far[from..].iter().all(|f| *f > if quieter { 0.35 } else { 0.5 }) && far[5] > 0.45, "{d} dB in {noise}, after {before}: {far:.2?}");
            assert!(m.chunks_exact(50).all(|w| w[45..].iter().all(|m| *m < 0.1)), "{d} dB in {noise}, after {before}: it closes between the words");
            assert!(quieter || e.usual().is_some_and(|u| (u - d).abs() < 4.0), "{d} dB, after {before}: {:?}", e.usual());
        }
    }
}

/// A room, a breath and a fan of that kind, however loud: shut, and it is known why.
#[test]
fn a_room_however_loud_is_no_voice() {
    for d in [-70.0, -50.0, -30.0] {
        for (name, sound) in [("room", room(d, 6.0)), ("breath", waves(room(d, 6.0), 0.7))] {
            let mut e = Ear::new();
            let m = mouth(&mut e, &sound);
            let open = m.iter().filter(|m| **m > 0.08).count() as f32 / m.len() as f32;
            assert!(open < 0.03, "{name} at {d} dB: open {:.0} % of the time", open * 100.0);
            let why = e.why();
            assert!(name == "room" || why.no_pitch > 40 && why.said < 20, "{name} at {d} dB: {why:?}");
        }
    }
}

/// Someone puts the headset on, which knocks at its microphone, and talks quietly: lips that are "closed" for seconds are no lips.
#[test]
fn a_knock_and_a_loud_room_do_not_shut_the_mouth() {
    let vowel = || voice([730.0, 1090.0, 2440.0], 120.0, 0.01, 0.3);
    let mut e = Ear::new();
    e.hear(std::iter::repeat_n(0.0, RATE as usize));
    e.hear(hiss(100.0, 7000.0, 0.6, 0.06));
    e.hear(std::iter::repeat_n(0.0, RATE as usize / 4));
    e.hear(vowel());
    assert!(opens(&e) > 0.6 && e.visemes()[PP] < 0.2, "{:.2?}", e.visemes());
    // A fan for half a minute, and a voice twelve decibels over it. (Which vowel that is the fan makes uncertain: it opens the mouth all the same.)
    let mut e = Ear::new();
    let fan = hiss(100.0, 7000.0, 0.0025, 1.0);
    (0..30).for_each(|_| _ = e.hear(fan.iter().copied()));
    assert!(!e.speaks() && opens(&e) < 0.05, "{:.2?}", e.visemes());
    e.hear(vowel().iter().zip(&fan).map(|(a, b)| a + b));
    assert!(e.speaks() && opens(&e) > 0.6, "{:.2?}", e.visemes());
}

#[test]
fn the_mouth_is_open_within_sixty_milliseconds_of_the_sound() {
    let c = character(Build::HUMAN);
    let mut e = Ear::new();
    e.hear(std::iter::repeat_n(0.0, RATE as usize));
    let mut m = Mouth { shows: vec![((0, 0), OPENS)], ..Mouth::find(&c) };
    let sound = voice([730.0, 1090.0, 2440.0], 120.0, 0.1, 0.5);
    // As it comes: ten milliseconds at a time, and a picture for each.
    let mut late = None;
    for (i, part) in sound.chunks_exact(HOP).enumerate() {
        e.hear(part.iter().copied());
        let mut out = vec![];
        m.go(0.01, Some(e.visemes()), &mut out);
        if late.is_none() && out.first().is_some_and(|s| s.1 > 0.5) {
            late = Some((i + 1) * 10);
        }
    }
    assert!(late.is_some_and(|l| l <= 60), "half open after {late:?} ms");
}

#[test]
fn a_mouth_speaks_by_what_it_has() {
    let mut c = character(Build::HUMAN);
    let mut heard = [0.0; VISEMES];
    (heard[OH], heard[E]) = (0.5, 0.5);
    let shown = |c: &Character| {
        let mut m = Mouth::find(c);
        let mut out = vec![];
        let jaw = (0..100).fold(0.0, |_, _| {
            out.clear();
            m.go(0.02, Some(&heard), &mut out)
        });
        (out, jaw, m.moves())
    };
    c.visemes = (0..15).map(|i| Some((0, i))).collect();
    let (out, jaw, _) = shown(&c);
    assert!(jaw == 0.0 && out.len() == 2 && out.iter().all(|s| (s.1 - 0.5).abs() < 0.01), "{out:?}");
    // One shape for two of them is as far as both.
    c.visemes[OH] = c.visemes[E];
    let (out, _, _) = shown(&c);
    assert!(out.len() == 1 && (out[0].1 - 1.0).abs() < 0.01, "{out:?}");
    c.visemes = (0..15).map(|i| (i >= AA).then_some((0, 3))).collect();
    let (out, _, _) = shown(&c);
    assert!(out.len() == 1 && (out[0].1 - 0.65).abs() < 0.01, "a jaw that goes down: {out:?}");
    c.visemes = vec![None; 15];
    c.humanoid.retain(|b| b.0 != HumanBone::Jaw);
    assert!(!shown(&c).2);
    c.humanoid.push((HumanBone::Jaw, 0));
    let (out, jaw, moves) = shown(&c);
    assert!(out.is_empty() && moves && (jaw - 0.65).abs() < 0.01);
}

/// `ORBITERS_SPEECH` names a folder of speech made into files by the system's own voices (16 kHz, one channel, 16 bits), each with a text
/// beside it: a line for every viseme, when it is, which of the system's and how long. How often the same is heard, and what it takes.
#[test]
#[ignore]
fn speech_from_files() {
    const SYSTEM: [i32; 22] = [0, 10, 10, 13, 11, 9, 12, 14, 13, 10, 13, 10, -1, 9, 8, 7, 6, 3, 2, 4, 5, 1];
    let Ok(dir) = std::env::var("ORBITERS_SPEECH") else { return };
    for f in std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "wav")) {
        let bytes = std::fs::read(&f).unwrap();
        let sound: Vec<f32> = bytes[44..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect();
        let mut wants = vec![0; sound.len() / HOP + 1];
        for line in std::fs::read_to_string(f.with_extension("txt")).unwrap().lines() {
            let n: Vec<f32> = line.split(' ').map(|n| n.parse().unwrap()).collect();
            let (a, b) = ((n[0] * 100.0) as usize, ((n[0] + n[2]) * 100.0) as usize + 1);
            wants.iter_mut().take(b).skip(a).for_each(|w| *w = SYSTEM[n[1] as usize]);
        }
        let mut e = Ear::new();
        let began = std::time::Instant::now();
        let got: Vec<[f32; VISEMES]> = sound.chunks_exact(HOP).map(|p| (e.hear(p.iter().copied()), *e.visemes()).1).collect();
        let took = began.elapsed().as_secs_f32() / (sound.len() as f32 / RATE as f32);
        let pairs: Vec<(usize, usize)> = got.iter().skip(2).zip(&wants).filter(|(_, w)| **w > 0).map(|(g, w)| (most(g), *w as usize)).collect();
        let same = pairs.iter().filter(|(a, b)| a == b).count() as f32 / pairs.len() as f32;
        let (mut a, mut b) = (0.0, 0.0);
        let (x, y): (Vec<f32>, Vec<f32>) = got
            .iter()
            .skip(4)
            .zip(&wants)
            .filter(|(_, w)| **w >= 0)
            .map(|(g, w)| {
                a += (g.iter().zip(OPENS).map(|(g, o)| g * o).sum::<f32>() - a) * 0.3;
                b += (OPENS[*w as usize] - b) * 0.3;
                (a, b)
            })
            .unzip();
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        let (mx, my) = (mean(&x), mean(&y));
        let with = |p: &[f32], mp: f32, q: &[f32], mq: f32| p.iter().zip(q).map(|(a, b)| (a - mp) * (b - mq)).sum::<f32>();
        let alike = with(&x, mx, &y, my) / (with(&x, mx, &x, mx) * with(&y, my, &y, my)).sqrt();
        println!("{:?}: the same viseme {:.0} %, the opening alike {alike:.2}, {:.3} % of a core", f.file_name().unwrap(), same * 100.0, took * 100.0);
    }
}
