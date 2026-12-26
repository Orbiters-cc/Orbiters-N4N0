//! The words the Automation page's flows wait for (batch 1239): what is said into the person's own microphone, looked through for them.
//!
//! The same microphone, voice detector and recogniser as N4N0's own: one of each whatever listens. Nothing is recognised while nobody speaks.
//! A sentence is recognised as it ends, and a long one a piece at a time as it goes on ([`STEP`]), so a word at its start is not told half a
//! minute late; the pieces overlap by as much as the longest phrase takes to say, and a word cut by a piece's edge is left to the piece that
//! has it whole. A sentence that calls N4N0 is N4N0's, and so is one said while N4N0 listens or writes: neither is looked through.
//!
//! What was said stays here: only that a phrase was heard leaves ([`VoiceEvent::Said`]), and nothing of it is logged.

use super::{emit, RATE};
use orbiters_core::voice::VoiceEvent;
use orbiters_n4n0_core::senses::phrases::Phrases;
use sherpa_onnx::OfflineRecognizer;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A sentence that goes on is recognised every so much of it.
const STEP: usize = 3 * RATE;
/// Sound kept from before the voice detector noticed the first word.
const LEAD: usize = RATE * 6 / 10;
/// Pieces that wait for the recogniser (it loads, or the computer is busy): older ones go, what was said long ago is no news.
pub const WAITING_MOST: usize = 6;
/// The same phrase this close (seconds) in two pieces was said once.
const ONCE: f32 = 1.2;

/// What was heard of one sentence, by all of its pieces.
#[derive(Default)]
struct Heard {
    /// It calls N4N0 (known from its first piece).
    calls: bool,
    /// The phrases told, and when in the sentence each began.
    told: Vec<(String, f32)>,
}

struct Talk {
    samples: Vec<f32>,
    /// How much of the sentence was let go of, being recognised already.
    gone: usize,
    /// How much was handed over.
    done: usize,
    heard: Arc<Mutex<Heard>>,
}

/// A part of a sentence, to be recognised.
pub struct Piece {
    samples: Vec<f32>,
    /// Where it starts in its sentence (seconds).
    from: f32,
    first: bool,
    last: bool,
    /// The whole sentence, at its last piece, for N4N0 if it was called.
    whole: Option<Vec<f32>>,
    heard: Arc<Mutex<Heard>>,
    phrases: Arc<Phrases>,
}

#[derive(Default)]
pub struct Ear {
    phrases: Arc<Phrases>,
    lead: VecDeque<f32>,
    talk: Option<Talk>,
    pub waiting: VecDeque<Piece>,
}

impl Ear {
    pub fn listen_for(&mut self, phrases: Vec<String>) {
        self.phrases = Arc::new(Phrases::new(phrases));
        (self.talk, self.lead) = (None, VecDeque::new());
    }

    /// The sentence under way ends here: its last piece, if some of it was not handed over.
    pub fn finish(&mut self) -> Option<Piece> {
        let talk = self.talk.as_ref()?;
        if talk.gone + talk.samples.len() == talk.done {
            self.talk = None;
            return None;
        }
        self.sound(&[], false, false)
    }

    pub fn on(&self) -> bool {
        !self.phrases.is_empty()
    }

    /// The sentence under way is somebody else's, or the microphone closed.
    pub fn forget(&mut self) {
        (self.talk, self.lead, self.waiting) = (None, VecDeque::new(), VecDeque::new());
    }

    /// How much of a piece the next one has again: the longest phrase, said slowly.
    fn overlap(&self) -> usize {
        ((self.phrases.longest() as f32 / 11.0 + 0.7).clamp(1.5, 6.0) * RATE as f32) as usize
    }

    /// `samples` came, and somebody speaks (`speaking`) or not. A piece, once there is one. `whole`: N4N0 may be called by it.
    pub fn sound(&mut self, samples: &[f32], speaking: bool, whole: bool) -> Option<Piece> {
        let overlap = self.overlap();
        match self.talk.as_mut() {
            Some(talk) => talk.samples.extend_from_slice(samples),
            None => {
                self.lead.extend(samples);
                let excess = self.lead.len().saturating_sub(LEAD.max(samples.len()));
                self.lead.drain(..excess);
                if speaking {
                    self.talk = Some(Talk { samples: std::mem::take(&mut self.lead).into(), gone: 0, done: 0, heard: Default::default() });
                }
            }
        }
        let talk = self.talk.as_mut()?;
        let end = talk.gone + talk.samples.len();
        let last = !speaking;
        if !last && end - talk.done < STEP {
            return None;
        }
        let from = talk.done.saturating_sub(overlap).max(talk.gone);
        let piece = Piece {
            samples: talk.samples[from - talk.gone..].to_vec(),
            from: from as f32 / RATE as f32,
            first: talk.done == 0,
            last,
            whole: (last && whole && talk.done > 0).then(|| std::mem::take(&mut talk.samples)),
            heard: talk.heard.clone(),
            phrases: self.phrases.clone(),
        };
        talk.done = end;
        if last {
            self.talk = None;
        } else if !whole {
            let keep = end.saturating_sub(overlap);
            talk.samples.drain(..keep - talk.gone);
            talk.gone = keep;
        }
        Some(piece)
    }

    /// Kept until the recogniser is there.
    pub fn wait(&mut self, piece: Piece) {
        while self.waiting.len() >= WAITING_MOST {
            self.waiting.pop_front();
        }
        self.waiting.push_back(piece);
    }
}

/// A piece from the middle of a sentence begins in the middle of a word, which now and then leaves the recogniser with nothing to say of all
/// that follows (seen on read sentences, batch 1239): it comes in after this much silence, softly.
const HUSH: usize = RATE * 3 / 10;
const SOFTLY: usize = RATE / 20;
/// And when nothing was still all it heard, this much later.
const LATER: usize = RATE * 4 / 10;

/// `samples` as a sentence of their own, from `skip` on.
fn hushed(samples: &[f32], skip: usize) -> Vec<f32> {
    let rest = &samples[skip.min(samples.len())..];
    std::iter::repeat_n(0.0, HUSH).chain(rest.iter().enumerate().map(|(i, s)| s * (i as f32 / SOFTLY as f32).min(1.0))).collect()
}

/// The recogniser's words and when each began (seconds into the piece).
fn words(result: &sherpa_onnx::OfflineRecognizerResult) -> Vec<(String, f32)> {
    let times = result.timestamps.as_deref().unwrap_or_default();
    let mut words: Vec<(String, f32)> = Vec::new();
    for (i, token) in result.tokens.iter().enumerate() {
        let at = times.get(i).copied().unwrap_or(0.0);
        let letters = token.trim_start_matches(['▁', ' ']);
        if letters.len() < token.len() || words.is_empty() {
            words.push((letters.to_string(), at));
        } else if let Some(word) = words.last_mut() {
            word.0.push_str(letters);
        }
    }
    words
}

impl Piece {
    /// Recognises it and tells the phrases in it; `wake_words`: those that call N4N0, whose sentence is told as before.
    pub fn recognise(self, recognizer: &OfflineRecognizer, wake_words: Option<&[String]>) {
        let started = Instant::now();
        let decode = |samples: &[f32]| {
            let stream = recognizer.create_stream();
            stream.accept_waveform(RATE as i32, samples);
            recognizer.decode(&stream);
            stream.get_result()
        };
        let seconds = |samples: usize| samples as f32 / RATE as f32;
        let (result, begins) = if self.first {
            (decode(&self.samples), self.from)
        } else {
            let begins = self.from - seconds(HUSH);
            match decode(&hushed(&self.samples, 0)) {
                Some(r) if r.text.trim().is_empty() && self.samples.len() > RATE + LATER => (decode(&hushed(&self.samples, LATER)), begins + seconds(LATER)),
                r => (r, begins),
            }
        };
        let Some(result) = result else { return };
        let decode_ms = started.elapsed().as_millis() as u32;
        let mut heard = self.heard.lock().unwrap_or_else(|e| e.into_inner());
        if self.first {
            heard.calls = wake_words.is_some_and(|w| orbiters_n4n0_core::wake::command(&result.text, w).is_some());
        }
        if heard.calls {
            if let Some(whole) = &self.whole {
                let (text, decode_ms) = super::transcribe(recognizer, whole);
                emit(&VoiceEvent::Heard { text, for_n4n0: false, seconds: seconds(whole.len()), decode_ms, listen: 0 });
            } else if self.first && self.last {
                emit(&VoiceEvent::Heard { text: result.text.trim().into(), for_n4n0: false, seconds: seconds(self.samples.len()), decode_ms, listen: 0 });
            }
            return;
        }
        let words = words(&result);
        let found = found(&self.phrases, &words, begins, self.first, self.last, &mut heard.told);
        if let Some(at) = found.iter().map(|(_, at)| *at).reduce(f32::max) {
            let since = (self.from + seconds(self.samples.len()) - at).max(0.0);
            emit(&VoiceEvent::Said { phrases: found.into_iter().map(|(p, _)| p).collect(), after_ms: (since * 1_000.0) as u32 + decode_ms });
        }
    }
}

/// The phrases in a piece that were not told yet, and when in the sentence the last word of each began.
fn found(phrases: &Phrases, words: &[(String, f32)], from: f32, first: bool, last: bool, told: &mut Vec<(String, f32)>) -> Vec<(String, f32)> {
    let said: Vec<String> = words.iter().map(|(w, _)| w.clone()).collect();
    let mut found: Vec<(String, f32)> = Vec::new();
    for (phrase, begins, ends) in phrases.find(&said) {
        // The edge of a piece may cut a word: the piece before, or the next, has it whole.
        if (!first && begins == 0) || (!last && ends + 1 == words.len()) {
            continue;
        }
        let at = from + words[begins].1;
        let known = told.iter().any(|(p, t)| p == phrase && (at - t).abs() < ONCE);
        told.retain(|(p, t)| p != phrase || at - t > ONCE);
        told.push((phrase.to_string(), at));
        if !known && !found.iter().any(|(p, _)| p == phrase) {
            found.push((phrase.to_string(), from + words[ends].1));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str, from: f32) -> Vec<(String, f32)> {
        text.split_whitespace().enumerate().map(|(i, w)| (w.to_string(), from + i as f32 * 0.4)).collect()
    }

    #[test]
    fn a_long_sentence_comes_in_pieces_that_overlap_and_a_short_one_whole() {
        let mut ear = Ear::default();
        ear.listen_for(vec!["lights off".into()]);
        let tenth = vec![0.1; RATE / 10];
        let quiet = |ear: &mut Ear, n: usize| (0..n).filter_map(|_| ear.sound(&tenth, false, false)).count();
        assert_eq!(quiet(&mut ear, 50), 0);
        assert!(ear.lead.len() <= LEAD, "nothing is kept but what was just heard");
        assert!((0..10).all(|_| ear.sound(&tenth, true, false).is_none()));
        let short = ear.sound(&tenth, false, false).unwrap();
        assert!(short.first && short.last && short.whole.is_none());
        assert_eq!(short.samples.len(), LEAD + RATE);
        // Eight seconds of talk.
        let pieces: Vec<Piece> = (0..80).filter_map(|i| ear.sound(&tenth, i < 79, false)).collect();
        assert_eq!(pieces.iter().map(|p| (p.first, p.last)).collect::<Vec<_>>(), [(true, false), (false, false), (false, true)]);
        let ends: Vec<f32> = pieces.iter().map(|p| p.from + p.samples.len() as f32 / RATE as f32).collect();
        assert!(pieces.windows(2).zip(&ends).all(|(w, end)| (end - w[1].from) >= 1.5), "each has the end of the last again");
        assert!(ear.talk.is_none());
        // N4N0 may be called: the whole sentence is there at its end.
        let pieces: Vec<Piece> = (0..80).filter_map(|i| ear.sound(&tenth, i < 79, true)).collect();
        assert!(pieces.last().unwrap().whole.as_ref().is_some_and(|w| w.len() > 7 * RATE));
    }

    #[test]
    fn a_phrase_in_two_pieces_is_told_once_and_a_word_cut_by_an_edge_is_not_taken_for_one() {
        let phrases = Phrases::new(["star".to_string(), "stop".into()]);
        let mut told = Vec::new();
        // "start" cut at the end of the first piece.
        assert!(found(&phrases, &said("now we star", 0.0), 0.0, true, false, &mut told).is_empty());
        assert!(found(&phrases, &said("we start again and stop that", 0.0), 0.5, false, false, &mut told).iter().map(|(p, _)| p.as_str()).eq(["stop"]));
        // The next piece has "stop" again, a hair elsewhere.
        assert!(found(&phrases, &said("again and stop that thing", 0.0), 1.35, false, true, &mut told).is_empty());
        // Said again later, it is told again.
        assert_eq!(found(&phrases, &said("so stop it", 0.0), 6.0, false, true, &mut told).len(), 1);
    }

    #[test]
    fn what_waits_for_the_recogniser_is_the_latest() {
        let mut ear = Ear::default();
        ear.listen_for(vec!["x".into()]);
        for _ in 0..WAITING_MOST + 3 {
            ear.sound(&[0.1; 512], true, false);
            let piece = ear.sound(&[0.1; 512], false, false).unwrap();
            ear.wait(piece);
        }
        assert_eq!(ear.waiting.len(), WAITING_MOST);
        ear.forget();
        assert!(ear.waiting.is_empty() && ear.lead.is_empty());
    }

    #[test]
    fn a_piece_from_the_middle_of_a_sentence_comes_in_after_a_silence() {
        let piece = hushed(&vec![0.5; RATE], LATER);
        assert_eq!(piece.len(), HUSH + RATE - LATER);
        assert!(piece[..=HUSH].iter().all(|s| *s == 0.0) && piece[HUSH + SOFTLY / 2] == 0.25 && piece[HUSH + SOFTLY] == 0.5);
        assert_eq!(hushed(&[0.5; 10], LATER).len(), HUSH);
    }

    #[test]
    fn what_was_being_said_as_the_phrases_change_is_still_looked_through() {
        let mut ear = Ear::default();
        ear.listen_for(vec!["lights off".into()]);
        ear.sound(&vec![0.1; RATE], true, false);
        let piece = ear.finish().unwrap();
        assert!(piece.first && piece.last && piece.samples.len() == RATE);
        ear.listen_for(Vec::new());
        assert!(ear.finish().is_none() && !ear.on());
        assert!(!piece.phrases.is_empty(), "for the phrases it was said to");
    }
}
