//! Backspace held on one of our keyboards, as Apple's iPhone keyboard does it (batch 1233, the owner: "EXACTLY the same behaviour as the
//! iOS keyboard").
//!
//! Apple documents none of it, so the numbers are measured ones: Dictus' record of Apple's own software keyboard on iOS 26.5, which logs every
//! deletion with a millisecond clock (`getdictus/dictus-ios`, `docs/research/419-backspace-cadence/findings.md` and its raw logs, and
//! `docs/research/431-backspace-offset-zero`):
//! - a letter goes at once, when the key goes down;
//! - 500 ms later letters start going one by one, every 100 ms, never faster: 20 of them;
//! - on the next 100 ms (2.5 s after the press) whole words go instead, two at a time, every 350 ms;
//! - it ends with the key let go, or with nothing left before the caret, and does not start in an empty field.
//!
//! An older count of the letters before the words agrees within one (22 in facebookarchive/draft-js issue 436, 21 here with the press's own).

use std::time::{Duration, Instant};

/// From the press to the first repeat.
pub const FIRST: Duration = Duration::from_millis(500);
/// From one letter to the next, and from the last letter to the first words.
pub const LETTER: Duration = Duration::from_millis(100);
/// How many letters go by repeating before whole words do.
pub const LETTERS: u32 = 20;
/// From one time words go to the next.
pub const WORDS: Duration = Duration::from_millis(350);
/// How many words go each time.
pub const WORDS_AT_ONCE: usize = 2;

/// What a held Backspace takes now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erase {
    Letter,
    /// [`WORDS_AT_ONCE`] words.
    Words,
}

/// Backspace held down since a press that already took its letter.
#[derive(Clone, Copy, Debug)]
pub struct HeldBackspace {
    next: Instant,
    letters: u32,
}

impl HeldBackspace {
    pub fn pressed(now: Instant) -> Self {
        Self { next: now + FIRST, letters: 0 }
    }

    /// What goes at `now`, if anything: once however late the turn is (a slow frame never takes several at once), and the ones after keep
    /// their own times, so a low frame rate does not slow the whole down.
    pub fn due(&mut self, now: Instant) -> Option<Erase> {
        if now < self.next {
            return None;
        }
        let what = if self.letters < LETTERS { Erase::Letter } else { Erase::Words };
        self.letters += u32::from(what == Erase::Letter);
        let every = if what == Erase::Letter { LETTER } else { WORDS };
        self.next += every;
        while self.next <= now {
            self.next += every;
        }
        Some(what)
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Space,
    Mark,
    Word,
    // Written without spaces: a run of one script is as near a word as can be told without a dictionary.
    Hiragana,
    Katakana,
    Han,
}

fn kind(c: char) -> Kind {
    match c {
        c if c.is_whitespace() => Kind::Space,
        '\u{3040}'..='\u{309F}' => Kind::Hiragana,
        '\u{30A0}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' => Kind::Katakana,
        '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '々' => Kind::Han,
        c if c.is_alphanumeric() || is_joined(c) => Kind::Word,
        _ => Kind::Mark,
    }
}

/// Marks put on the letter before them.
fn is_joined(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}')
}

/// Where the word before character `at` of `text` starts, in characters: the spaces before `at`, the marks attached to the word, the word.
/// A hyphen ends a word (`foxtrot-golf` goes as `golf`, then `foxtrot-`, as measured); an apostrophe between letters does not.
pub fn word_start(text: &str, at: usize) -> usize {
    let chars: Vec<char> = text.chars().take(at).collect();
    let mut i = chars.len();
    while i > 0 && kind(chars[i - 1]) == Kind::Space {
        i -= 1;
    }
    while i > 0 && kind(chars[i - 1]) == Kind::Mark {
        i -= 1;
    }
    let Some(word) = i.checked_sub(1).map(|last| kind(chars[last])).filter(|k| *k != Kind::Space) else { return i };
    while i > 0 {
        let apostrophe = matches!(chars[i - 1], '\'' | '’') && word == Kind::Word && i >= 2 && kind(chars[i - 2]) == Kind::Word;
        if kind(chars[i - 1]) != word && !apostrophe {
            break;
        }
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::super::{FieldCursor, KeyAction, KeyInput};
    use super::*;

    /// Holds for `hold` on a screen whose turns come every `turn`: when each deletion came (ms), and what it took.
    fn held(hold: Duration, turn: Duration) -> Vec<(u64, Erase)> {
        let t = Instant::now();
        let mut key = HeldBackspace::pressed(t);
        let mut at = Duration::ZERO;
        let mut out = Vec::new();
        while at <= hold {
            out.extend(key.due(t + at).map(|e| (at.as_millis() as u64, e)));
            at += turn;
        }
        out
    }

    /// The measured timeline, to the millisecond: 500 ms, 20 letters 100 ms apart, the first words 100 ms after the last, then every 350 ms.
    #[test]
    fn a_held_backspace_keeps_the_iphone_s_times() {
        let mut want: Vec<(u64, Erase)> = (0..20).map(|k| (500 + 100 * k, Erase::Letter)).collect();
        want.extend((0..4).map(|k| (2500 + 350 * k, Erase::Words)));
        assert_eq!(held(Duration::from_millis(3600), Duration::from_millis(1)), want);
        assert!(held(Duration::from_millis(499), Duration::from_millis(1)).is_empty(), "a short press is one letter: the press's own");
    }

    /// At the frame rates of a headset in a busy world the whole takes as long, each deletion a turn late at most.
    #[test]
    fn a_slow_frame_rate_neither_slows_nor_bunches_the_deletions() {
        let exact = held(Duration::from_millis(6000), Duration::from_millis(1));
        for turn in [11u64, 26, 59] {
            let slow = held(Duration::from_millis(6000 + turn), Duration::from_millis(turn));
            for ((at, what), (late, same)) in exact.iter().zip(&slow) {
                assert!(what == same && late >= at && late - at < turn, "{turn} ms a turn: {what:?} at {at} came at {late}");
            }
        }
        // A stall takes one, not all it missed.
        let t = Instant::now();
        let mut key = HeldBackspace::pressed(t);
        let stalled = t + Duration::from_millis(1530);
        assert_eq!((key.due(stalled), key.due(stalled)), (Some(Erase::Letter), None));
        assert_eq!(key.due(t + Duration::from_millis(1600)), Some(Erase::Letter));
    }

    /// The units Apple's keyboard took from the measured text, and those of our other languages.
    #[test]
    fn a_word_goes_with_its_spaces_and_its_marks() {
        let take = |text: &str| {
            let mut text = text.to_string();
            let mut cursor = FieldCursor::default();
            let mut took = Vec::new();
            while !text.is_empty() {
                let was = text.clone();
                assert_eq!(cursor.apply(&mut text, 400, false, &KeyInput::BackspaceWord, || None, |_| {}), KeyAction::Edited);
                took.push(was[text.len()..].to_string());
            }
            assert_eq!(cursor.apply(&mut text, 400, false, &KeyInput::BackspaceWord, || None, |_| {}), KeyAction::Ignored);
            took
        };
        assert_eq!(take("bravo charlie. delta  foxtrot-golf hotel "), ["hotel ", "golf ", "foxtrot-", "delta  ", "charlie. ", "bravo "]);
        assert_eq!(take("don't l’été ça..."), ["ça...", "l’été ", "don't "]);
        assert_eq!(take("hi ... "), ["... ", "hi "]);
        assert_eq!(take("今日はカメラ"), ["カメラ", "は", "今日"]);
        assert_eq!(take("  "), ["  "]);
    }

    /// In the middle of a text only what is before the caret goes; a whole selection goes at once.
    #[test]
    fn a_word_goes_before_the_caret() {
        let mut text = "one two three".to_string();
        let mut cursor = FieldCursor::default();
        for _ in 0..6 {
            cursor.apply(&mut text, 400, false, &KeyInput::Left, || None, |_| {});
        }
        cursor.apply(&mut text, 400, false, &KeyInput::BackspaceWord, || None, |_| {});
        assert_eq!((text.as_str(), cursor.index(&text)), ("one  three", 4));
        cursor.apply(&mut text, 400, false, &KeyInput::SelectAll, || None, |_| {});
        cursor.apply(&mut text, 400, false, &KeyInput::BackspaceWord, || None, |_| {});
        assert_eq!(text, "");
    }
}
