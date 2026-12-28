//! Backspace held on the headset's keyboard that stands apart, in each field it types in, turn by turn on the person's own clock (batch 1233): the iPhone's times and words
//! ([`orbiters_n4n0_core::menu::erase`]), the same on every one.
use super::keyboard::{Written, Written::*, Typist};
use super::*;
use crate::overlay::orbit::keyboard::Key;

/// 37 letters: the press takes one, 20 go by one, what is left is "bravo charlie de".
const TEXT: &str = "bravo charlie delta echo foxtrot golf"; // i18n: not shown (a test)

/// A hand at Backspace.
fn pointing() -> Typist {
    Typist { at: [None, Some(Key::Backspace)], ..Default::default() }
}

/// Pulls the trigger where the laser is; when the text next changed, in ms since the press, and how long it was then. The press's own is at 0.
fn hold(into: Written, p: &mut Person, typist: &mut Typist, ms: u64, mut each: impl FnMut(&mut Typist, u64)) -> Vec<(u64, usize)> {
    let mut was = into.text(p).chars().count();
    let mut out = Vec::new();
    typist.down[1] = true;
    let pressed = p.now();
    loop {
        let at = p.now().duration_since(pressed).as_millis() as u64;
        each(typist, at);
        let clicked = typist.turn(p);
        let len = into.text(p).chars().count();
        assert!(at == 0 || clicked == (len != was), "{into:?} at {at} ms: what goes clicks, and only that");
        if len != was {
            out.push((at, len));
            was = len;
        }
        if at >= ms {
            return out;
        }
        into.turn(p);
    }
}

/// The whole of it on each keyboard: a letter at the press, 20 more from 500 ms every 100, then two words every 350 until nothing is left.
#[test]
fn it_goes_as_an_iphone_s_on_every_keyboard() {
    for keyboard in Written::ALL {
        let mut p = keyboard.open(TEXT);
        let went = hold(keyboard, &mut p, &mut pointing(), 4000, |_, _| {});
        let mut want = vec![(0, 36)];
        want.extend((0..20).map(|k| (500 + 100 * k, 35 - k as usize)));
        want.extend([(2500, "bravo ".len()), (2850, 0)]);
        assert_eq!(went.len(), want.len(), "{keyboard:?}: {went:?}");
        for (got, want) in went.iter().zip(&want) {
            assert_eq!(got.1, want.1, "{keyboard:?}: {went:?}");
            assert!(got.0 >= want.0 && got.0 < want.0 + 8, "{keyboard:?}: within a turn of {} ms: {went:?}", want.0);
        }
    }
}

/// Let go, off the key, or with nothing typed, nothing more goes: on the menu's own keyboard, on the worlds', and on one of the text fields, which share
/// one way ([`it_goes_as_an_iphone_s_on_every_keyboard`] holds the key on each).
#[test]
fn it_stops_with_the_trigger_off_the_key_and_when_nothing_is_left() {
    for keyboard in [YouTube, WorldComment, SocialMessage] {
        let mut p = keyboard.open(TEXT);
        let mut hand = pointing();
        let went = hold(keyboard, &mut p, &mut hand, 2000, |hand, at| {
            if at == 720 {
                hand.down[1] = false;
            }
        });
        assert_eq!(went.last().map(|w| w.1), Some(33), "{keyboard:?}, let go after 0, 500, 600 and 700 ms: {went:?}");
        // A new press starts from the beginning: no words, no letter before 500 ms.
        let went = hold(keyboard, &mut p, &mut hand, 480, |_, _| {});
        assert_eq!(went, [(0, 32)], "{keyboard:?}");
        hand.let_go(&mut p);
        // The laser slips off the key, the trigger still down: over, also when it comes back.
        let went = hold(keyboard, &mut p, &mut hand, 2000, |hand, at| {
            if at == 560 {
                hand.at[1] = None;
            }
            if at == 800 {
                hand.at[1] = Some(Key::Backspace);
            }
        });
        assert_eq!(went.last().map(|w| w.1), Some(30), "{keyboard:?}, off the key after 0 and 500 ms: {went:?}");
        hand.let_go(&mut p);
        // (one person at a time: this one goes before the next comes)
        drop(p);
        let mut p = keyboard.open("");
        assert!(hold(keyboard, &mut p, &mut pointing(), 1500, |_, _| {}).is_empty(), "{keyboard:?}, nothing typed");
    }
}
