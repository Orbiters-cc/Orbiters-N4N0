//! A view that stands still is not read again for what moves beside its words. A world is never quite still: stars twinkle, a picture plays, somebody passes by a mirror.
//! Until 2026-12-23 the desktop's reading rested only while seven patches of the whole view stayed as they were, so that in a real world (the first session of the Mac's,
//! "JP Tutorial", under a sky of stars) it read all of it again without end, at more than two processors' cores for a person who stood before a sign.
//!
//! [`Rest`] tells whether a still view is worth another look: where words were read, something changed; or something new stands where nothing kept moving; or it has been
//! a while. [`same_lines`] tells the follower that a frame shows the lines where the last one did.

use crate::follow::Gray;

/// A place's side, in pixels of the small picture (a quarter of the window's each way).
const PLACE: u32 = 8;
/// A place changed when its pixels are this far from what they were, grey levels: on average, or one eighth of them so far that they are something else (a star, a letter).
const CHANGED: f32 = 5.0;
const STANDS_OUT: u8 = 40;
/// Words changed when their pixels did by this much on average: letters are half ink, half surface, and other letters change most of it.
const WORDS_CHANGED: f32 = 6.0;
/// A place that changed this often of late never stops moving: only a line read there, or a look now and then, is worth reading it for.
const RESTLESS: f32 = 3.0;
/// What a check takes off that: forgotten after a minute or so without a change.
const CALMS: f32 = 0.02;
/// Checks in a row that show something new as it is, before it is read: it stopped coming in.
const STANDS: u8 = 2;
/// Places side by side that show something new, at least: one alone is no line of text.
const NEW_PLACES: usize = 2;
/// Looks of a view come to rest, at most, before its unsure readings are left at that (a line shows once it was read twice).
const LOOKS_AT_FIRST: u32 = 3;
/// Between two looks at a still view (seconds), when the first found nothing the one before had not: this, then twice, then four times it.
const AGAIN_S: f64 = 5.0;
/// Between looks at words that keep changing (a line under somebody's hand, a video's): longer when nothing comes of it.
const CHANGING_S: f64 = 0.7;
/// Where words were read stays a place for words this long: a video's next line comes where its last one was.
const WORDS_STAY_S: f64 = 60.0;
/// How often a still view is compared.
pub const CHECK_S: f64 = 0.25;

/// What is known of a view that stands still. Emptied when it moves ([`Rest::moved`]).
#[derive(Default)]
pub struct Rest {
    /// The small picture as the last look had it, and as the last check had it.
    looked: Option<Gray>,
    before: Option<Gray>,
    looked_at: f64,
    checked_at: Option<f64>,
    /// Each place: how restless, and for how many checks something new stands there.
    restless: Vec<f32>,
    stands: Vec<u8>,
    /// Where words are or were lately: left, top, right, bottom in the small picture, and when last read there.
    words: Vec<([f32; 4], f64)>,
    looks: u32,
    fruitless: u32,
    unsure: bool,
}

impl Rest {
    /// The view turned, walked, or is another: looks as they come.
    pub fn moved(&mut self) {
        if self.looked.is_some() {
            *self = Self::default();
        }
    }

    /// Whether a check is due at `now` (seconds).
    pub fn check_due(&self, now: f64) -> bool {
        self.checked_at.is_none_or(|at| now - at >= CHECK_S)
    }

    /// Whether the still view, `small` now, is worth a look.
    pub fn worth_a_look(&mut self, now: f64, small: &Gray) -> bool {
        self.checked_at = Some(now);
        let (Some(looked), before) = (self.looked.as_ref().filter(|l| (l.w, l.h) == (small.w, small.h)), self.before.take()) else { return true };
        let (cols, rows) = (small.w / PLACE, small.h / PLACE);
        let places = (cols * rows) as usize;
        if self.restless.len() != places {
            (self.restless, self.stands) = (vec![0.0; places], vec![0; places]);
        }
        let before = before.filter(|b| (b.w, b.h) == (small.w, small.h));
        for (i, (restless, stands)) in self.restless.iter_mut().zip(&mut self.stands).enumerate() {
            let at = [i as u32 % cols * PLACE, i as u32 / cols * PLACE];
            if before.as_ref().is_some_and(|b| changed(b, small, at)) {
                (*restless, *stands) = ((*restless + 1.0).min(3.0 * RESTLESS), 0);
            } else {
                *restless = (*restless - CALMS).max(0.0);
                *stands = if changed(looked, small, at) { stands.saturating_add(1) } else { 0 };
            }
        }
        let since = now - self.looked_at;
        self.words.retain(|(_, at)| now - at < WORDS_STAY_S);
        let words_changed = self.words.iter().any(|(r, _)| far(looked, small, *r) > WORDS_CHANGED);
        let new = |x: u32, y: u32| { let i = (y * cols + x) as usize; self.stands[i] >= STANDS && self.restless[i] < RESTLESS };
        let something_new = (0..rows).any(|y| (0..cols).any(|x| new(x, y) && (1..NEW_PLACES as u32).all(|k| x + k < cols && new(x + k, y))));
        self.before = Some(small.clone());
        (self.unsure && self.looks < LOOKS_AT_FIRST)
            || something_new
            || words_changed && since >= CHANGING_S * f64::from(1 + self.fruitless.min(3))
            || since >= AGAIN_S * f64::from(1u32 << self.fruitless.min(2))
    }

    /// A look was read, of the view as `small` has it: `lines`, where words were read more than once (left, top, right, bottom in the small picture); `found`, whether
    /// there were lines the look before did not have; `unsure`, whether some were read for the first time.
    pub fn looked(&mut self, now: f64, small: Gray, lines: &[[f32; 4]], found: bool, unsure: bool) {
        self.fruitless = if found || self.looked.is_none() { 0 } else { self.fruitless + 1 };
        self.looks += 1;
        self.unsure = unsure;
        self.looked_at = now;
        for line in lines {
            let shared = |r: &[f32; 4]| r[0] < line[2] && line[0] < r[2] && r[1] < line[3] && line[1] < r[3];
            self.words.retain(|(r, _)| !shared(r));
            self.words.push((*line, now));
        }
        self.stands.fill(0);
        self.looked = Some(small);
    }
}

fn changed(a: &Gray, b: &Gray, [x0, y0]: [u32; 2]) -> bool {
    let (mut sum, mut out) = (0u32, 0u32);
    for y in y0..y0 + PLACE {
        let row = (y * a.w + x0) as usize;
        for (p, q) in a.px[row..row + PLACE as usize].iter().zip(&b.px[row..row + PLACE as usize]) {
            let d = p.abs_diff(*q);
            sum += u32::from(d);
            out += u32::from(d > STANDS_OUT);
        }
    }
    sum as f32 > CHANGED * (PLACE * PLACE) as f32 || out * 8 >= PLACE * PLACE
}

/// How far the pixels of `part` are from what they were, on average.
fn far(a: &Gray, b: &Gray, part: [f32; 4]) -> f32 {
    let [x0, y0] = [part[0], part[1]].map(|v| v.max(0.0) as u32);
    let (x1, y1) = ((part[2].ceil().max(0.0) as u32).min(a.w), (part[3].ceil().max(0.0) as u32).min(a.h));
    if x1 <= x0 || y1 <= y0 {
        return 0.0;
    }
    let sum: u32 = (y0..y1)
        .map(|y| {
            let row = |g: &Gray| (y * g.w + x0) as usize..(y * g.w + x1) as usize;
            a.px[row(a)].iter().zip(&b.px[row(b)]).map(|(p, q)| u32::from(p.abs_diff(*q))).sum::<u32>()
        })
        .sum();
    sum as f32 / ((x1 - x0) * (y1 - y0)) as f32
}

/// Whether each line's own pixels are as they were in the frame followed last: nothing of the view moved, whatever goes on beside the lines. A tenth of a pixel's move
/// changes the letters' edges by more.
pub fn same_lines(before: &[Option<Gray>], now: &[Option<Gray>]) -> bool {
    const SAME: f32 = 1.2;
    !before.is_empty()
        && before.len() == now.len()
        && before.iter().zip(now).all(|(a, b)| match (a, b) {
            (Some(a), Some(b)) => (a.w, a.h) == (b.w, b.h) && far(a, b, [0.0, 0.0, a.w as f32, a.h as f32]) < SAME,
            (None, None) => true,
            _ => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A room at a quarter of its size: a wall, a sign with a line of letters `words` on it, stars above that twinkle with `t`, and a video beside.
    fn room(t: f64, words: Option<u32>, notice: bool) -> Gray {
        let (w, h) = (360u32, 240u32);
        let letters = |x: u32, y: u32, seed: u32| if (x / 2 * 7 + y / 2 * 5 + seed * 13) % 3 == 0 { 235 } else { 40 };
        let px = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                match (x, y) {
                    (100..=219, 120..=131) => words.map_or(40, |s| letters(x, y, s)),
                    (90..=229, 110..=141) => 40,
                    (20..=99, 170..=179) if notice => letters(x, y, 5),
                    (260..=339, 100..=149) => ((x * 3 + y + (t * 130.0) as u32) % 200) as u8,
                    (_, 0..=79) if (x / 2 * 31 + y / 2 * 17) % 97 == 0 => (130.0 + 120.0 * (t * f64::from(2 + x % 5) + f64::from(x)).sin()) as u8,
                    _ => 60 + (x * 3 + y * 7) as u8 % 9,
                }
            })
            .collect();
        Gray { w, h, px }
    }

    const LINE: [f32; 4] = [100.0, 120.0, 220.0, 132.0];

    /// The reading thread at a view that stands still for `seconds`: when it looked. What each look finds is the words there are.
    fn looks(rest: &mut Rest, from: f64, seconds: f64, room: impl Fn(f64) -> (Gray, bool)) -> Vec<f64> {
        let (mut at, mut looked) = (from, Vec::new());
        while at < from + seconds {
            let (small, new) = room(at);
            if rest.check_due(at) && rest.worth_a_look(at, &small) {
                looked.push(at);
                rest.looked(at, small, &[LINE], new, looked.len() < 2);
                // (a look takes a while)
                at += 0.5;
            }
            at += 0.04;
        }
        looked
    }

    /// Stars twinkle and a video plays beside a sign: read twice when come to, then now and then, not without end.
    #[test]
    fn what_moves_beside_the_words_is_not_read_again() {
        let mut rest = Rest::default();
        let at = looks(&mut rest, 0.0, 60.0, |t| (room(t, Some(1), false), false));
        assert!(at.len() >= 2 && at[1] < 1.5, "twice when come to: {at:?}");
        assert!(at.len() <= 8, "then rarely: {at:?}");
        assert!(at.windows(2).all(|w| w[1] - w[0] < 21.0), "but not never: {at:?}");
    }

    /// The words change, others come where nothing moved: read within a second. The view moved: at once.
    #[test]
    fn words_that_change_and_words_that_come_are_read_at_once() {
        let mut rest = Rest::default();
        looks(&mut rest, 0.0, 30.0, |t| (room(t, Some(1), false), false));
        let at = looks(&mut rest, 30.0, 2.0, |t| (room(t, Some(2), false), true));
        assert!(at.first().is_some_and(|a| a - 30.0 < 0.8), "other words on the sign: {at:?}");
        looks(&mut rest, 32.0, 20.0, |t| (room(t, Some(2), false), false));
        let at = looks(&mut rest, 52.0, 2.0, |t| (room(t, Some(2), true), true));
        assert!(at.first().is_some_and(|a| a - 52.0 < 1.0), "a notice comes: {at:?}");
        // Gone, and back: its place is known for words.
        looks(&mut rest, 54.0, 6.0, |t| (room(t, None, true), false));
        let at = looks(&mut rest, 60.0, 2.0, |t| (room(t, Some(3), true), true));
        assert!(at.first().is_some_and(|a| a - 60.0 < 2.0), "words where words were: {at:?}");
        rest.moved();
        assert!(rest.worth_a_look(70.0, &room(70.0, Some(3), true)), "another view");
    }

    #[test]
    fn a_line_that_moved_a_fraction_of_a_pixel_is_not_the_same() {
        let line = |by: f32| {
            let ink = |x: f32| if (x / 5.0).floor() as i32 % 2 == 0 { 220.0 } else { 40.0 };
            Some(Gray { w: 120, h: 16, px: (0..120 * 16).map(|i| { let x = (i % 120) as f32 + by; (ink(x) * (1.0 - x.fract()) + ink(x + 1.0) * x.fract()) as u8 }).collect() })
        };
        assert!(same_lines(&[line(0.0), None], &[line(0.0), None]));
        assert!(!same_lines(&[line(0.0)], &[line(0.12)]));
        assert!(!same_lines(&[line(0.0)], &[None]) && !same_lines(&[], &[]), "nothing to tell by");
    }
}
