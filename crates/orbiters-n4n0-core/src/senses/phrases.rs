//! The words a flow waits to hear (batch 1239), looked for in what the speech recogniser wrote.
//!
//! Case, accents and punctuation say nothing, and words are whole: "art" is not in "start". The recogniser writes real words, so one it
//! misheard is often another real word. One letter more or less at the end of a long enough word is let through ("light" for "lights"). One
//! letter elsewhere is only when the rest of the phrase, as it was said, tells which it is: "la plaza" is not "la plata" nor "held me"
//! "help me" (both came out of recorded speech, or would). A short word alone is heard as it is written or not at all, for "light" is one letter
//! from "night": a flow that starts on its own is worse than a word said again.

use crate::controls::normalize;

/// The longest phrase, in letters: what is said in one breath.
pub const LETTERS_MOST: usize = 80;
/// The most ways to say it for one start.
pub const WAYS_MOST: usize = 10;

/// The words of `text` as they are compared.
pub fn words(text: &str) -> Vec<String> {
    normalize(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Whether the recogniser can write `phrase`: it knows the languages of Europe, and neither Japanese, Korean nor Chinese.
pub fn known_script(phrase: &str) -> bool {
    let cjk = |c: char| matches!(c as u32, 0x1100..=0x11FF | 0x3040..=0x30FF | 0x3130..=0x318F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF66..=0xFF9F);
    !phrase.chars().any(cjk)
}

/// A word as it sounds in writing: doubled letters are one.
fn plain(word: &str) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(word.len());
    for c in word.chars() {
        // Numbers are not doubled letters: 11 is not 1.
        if out.last() != Some(&c) || c.is_numeric() {
            out.push(c);
        }
    }
    out
}

/// Letters to add, leave out or change to make `b` of `a`; more than `most` is all the same.
fn apart(a: &[char], b: &[char], most: usize) -> usize {
    if a.len().abs_diff(b.len()) > most {
        return most + 1;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let changed = before + usize::from(x != y);
            before = row[j + 1];
            row[j + 1] = changed.min(before + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[derive(Clone, Copy, PartialEq)]
enum Heard {
    Same,
    /// Its end has one letter more or less.
    Ending,
    /// It has one other letter.
    Near,
    Other,
}

fn heard(said: &[char], wanted: &[char], alone: bool) -> Heard {
    if said == wanted {
        return Heard::Same;
    }
    let (short, long) = if said.len() < wanted.len() { (said, wanted) } else { (wanted, said) };
    if short.iter().chain(long).any(|c| c.is_numeric()) {
        return Heard::Other;
    }
    let (ending, inside) = if alone { (7, 9) } else { (4, 4) };
    if short.len() >= ending && long.len() == short.len() + 1 && long.starts_with(short) {
        return Heard::Ending;
    }
    if short.len() >= inside && short[0] == long[0] && apart(short, long, 1) <= 1 {
        return Heard::Near;
    }
    Heard::Other
}

/// The phrases to look for, ready to compare.
#[derive(Clone, Debug, Default)]
pub struct Phrases {
    list: Vec<(String, Vec<Vec<char>>)>,
}

impl Phrases {
    pub fn new(phrases: impl IntoIterator<Item = String>) -> Self {
        let list = phrases.into_iter().map(|p| {
            let words = words(&p).iter().map(|w| plain(w)).collect::<Vec<_>>();
            (p, words)
        });
        Self { list: list.filter(|(_, w)| !w.is_empty()).collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The most letters a phrase has: how long saying it takes at most.
    pub fn longest(&self) -> usize {
        self.list.iter().map(|(_, w)| w.iter().map(|w| w.len() + 1).sum()).max().unwrap_or(0)
    }

    /// The phrases said in `said` (words as the recogniser wrote them), and the words each begins and ends at.
    pub fn find(&self, said: &[String]) -> Vec<(&str, usize, usize)> {
        // A written word can be several: "l'heure", "don't".
        let said: Vec<(usize, Vec<char>)> = said.iter().enumerate().flat_map(|(i, w)| words(w).into_iter().map(move |w| (i, plain(&w)))).collect();
        let mut found = Vec::new();
        for (phrase, wanted) in &self.list {
            let mut from = 0;
            while from < said.len() {
                match begins(&said[from..], wanted) {
                    Some(took) => {
                        found.push((phrase.as_str(), said[from].0, said[from + took - 1].0));
                        from += took;
                    }
                    None => from += 1,
                }
            }
        }
        found
    }
}

/// Letters said as they are that tell a phrase of which another word was misheard: more than an article has.
const TELLING: usize = 4;

/// Whether `said` begins with `wanted`: the words it took.
fn begins(said: &[(usize, Vec<char>)], wanted: &[Vec<char>]) -> Option<usize> {
    if said.len() >= wanted.len() {
        let near_most = match wanted.len() { 1..=4 => 1, _ => 2 };
        // What tells the phrase: the letters of the words that were said as they are.
        let (mut near, mut inside, mut telling) = (0, false, if wanted.len() == 1 { TELLING } else { 0 });
        let all = wanted.iter().zip(said).all(|(w, (_, s))| match heard(s, w, wanted.len() == 1) {
            Heard::Same => {
                telling += w.len();
                true
            }
            Heard::Other => false,
            other => {
                inside |= other == Heard::Near;
                near += 1;
                near <= near_most
            }
        });
        if all && (!inside || telling >= TELLING) {
            return Some(wanted.len());
        }
    }
    // "Good night" and "goodnight": the same letters, cut elsewhere.
    let letters: Vec<char> = wanted.concat();
    let mut so_far: Vec<char> = Vec::new();
    for (i, (_, s)) in said.iter().enumerate().take(wanted.len() + 2) {
        so_far.extend(s);
        if so_far.len() >= letters.len() {
            return (plain(&String::from_iter(&so_far)) == plain(&String::from_iter(&letters))).then_some(i + 1);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finds(phrase: &str, said: &str) -> usize {
        let said: Vec<String> = said.split_whitespace().map(str::to_string).collect();
        Phrases::new([phrase.to_string()]).find(&said).len()
    }

    #[test]
    fn a_phrase_is_found_as_it_is_said_wherever_it_is_in_the_sentence() {
        for (phrase, said) in [
            ("Lights off", "Lights off."),
            ("lights off", "Okay, lights off please!"),
            ("bonne nuit", "Bonne nuit, tout le monde."),
            ("ca va", "Ça va ?"),
            ("Fenêtre", "Ouvre la fenetre"),
            ("quelle heure", "Quelle heure est-il ?"),
            ("l'heure", "C'est l’heure de partir"),
            ("dont stop", "Don't stop"),
            ("good night", "Goodnight everyone"),
            ("goodnight", "Good night"),
            ("Включи свет", "Ну, включи свет!"),
            ("dobranoc", "Dobranoc wszystkim."),
            ("gute nacht", "GUTE NACHT"),
            ("open the portal", "Open the portals"),
            ("lights off", "Light off"),
            ("turn the music off", "turn the musik off"),
            ("Orchestra", "orchestre"),
        ] {
            assert_eq!(finds(phrase, said), 1, "{phrase:?} in {said:?}");
        }
    }

    #[test]
    fn other_words_are_not_it() {
        for (phrase, said) in [
            ("art", "Let's start"),
            ("light", "Good night"),
            ("light", "the fight"),
            ("house", "a horse"),
            ("good night", "a good fight"),
            ("lights on", "lights off"),
            ("lights on", "lights and sounds"),
            ("stop", "nonstop"),
            ("stop", "stopped"),
            ("cat", "category"),
            ("level 1", "level 11"),
            ("turn it off", "turn it on"),
            ("la plata", "la plaza"),
            ("les planètes", "les plantes"),
            ("help me", "he held me"),
            ("salut", "absolu"),
            ("", "anything"),
            ("...", "anything"),
        ] {
            assert_eq!(finds(phrase, said), 0, "{phrase:?} in {said:?}");
        }
    }

    #[test]
    fn a_phrase_said_twice_is_found_twice_with_where_it_begins() {
        let said: Vec<String> = "stop it now , please stop".split_whitespace().map(str::to_string).collect();
        let phrases = Phrases::new(["stop".to_string(), "please stop".into()]);
        assert_eq!(phrases.find(&said), [("stop", 0, 0), ("stop", 5, 5), ("please stop", 4, 5)]);
    }

    #[test]
    fn a_script_the_recogniser_does_not_write_is_known() {
        assert!(known_script("Включи свет") && known_script("Żółć") && known_script("lights"));
        assert!(!known_script("おやすみ") && !known_script("잘 자") && !known_script("晚安"));
    }
}
