//! The live picture: how large it is asked, when it is asked again at full quality, and how long each one took.
//!
//! Batch 1233, the owner: every change is seen at once. A picture used to be asked at 320 × 240 while the avatar was dragged and
//! at 512 × 384 once it stopped, whatever its size on screen, and encoded on the way. It is asked at the size it is shown now,
//! moving or not, and only smaller while a slow renderer (a heavy avatar, an open editor at work) cannot follow.

use egui::Vec2;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The thumbnail's live picture is never asked smaller than this once still, nor larger than it is saved.
const THUMB: (u32, u32) = (384, 900);
/// The ref sheet's.
const SHEET: (u32, u32) = (540, 1080);
/// A moving picture's sides, as a share of the still one's.
const SCALES: [f32; 4] = [1.0, 0.75, 0.55, 0.4];
/// Slower than this (from asked to here), the next moving pictures are smaller; faster than the second, larger again.
const SLOW: Duration = Duration::from_millis(45);
const FAST: Duration = Duration::from_millis(18);
/// How long after the last change the picture is asked again at full quality.
const REST: Duration = Duration::from_millis(100);
/// A picture this late shows the spinner (quicker ones would only make it blink).
const LATE: Duration = Duration::from_millis(300);
const KEPT: usize = 240;

struct Asked {
    seq: u64,
    at: Instant,
    size: (u32, u32),
    moving: bool,
}

pub(super) struct Live {
    /// The stage on screen, in pixels.
    stage: Vec2,
    scale: usize,
    /// Pictures at this scale in a row that came slow or fast.
    slow: u32,
    fast: u32,
    asked: VecDeque<Asked>,
    /// The last picture asked: its size, and whether it was a moving one.
    last: Option<((u32, u32), bool, Instant)>,
    latest: u64,
    /// How long the last pictures took, from asked to in the window, and when they came (a developer's measurement).
    pub(super) took: VecDeque<(Instant, Duration)>,
}

impl Default for Live {
    fn default() -> Self {
        Self { stage: Vec2::ZERO, scale: 0, slow: 0, fast: 0, asked: VecDeque::new(), last: None, latest: 0, took: VecDeque::new() }
    }
}

impl Live {
    pub(super) fn shown_at(&mut self, pixels: Vec2) {
        self.stage = pixels;
    }

    /// The size to ask, at the shape of what it shows: the pixels it covers, or a share of them for a moving picture a slow
    /// renderer cannot follow at full size.
    pub(super) fn size(&self, ref_sheet: bool, moving: bool) -> (u32, u32) {
        let ((least, most), (across, down)) = if ref_sheet { (SHEET, (16, 9)) } else { (THUMB, (4, 3)) };
        let mut high = (self.stage.y.round().max(0.0) as u32).clamp(least, most) as f32;
        if moving {
            high *= SCALES[self.scale];
        }
        // Whole pixels both ways.
        let unit = (high / down as f32).ceil() as u32;
        (unit * across, unit * down)
    }

    pub(super) fn asked(&mut self, seq: u64, size: (u32, u32), moving: bool) {
        let at = Instant::now();
        self.asked.push_back(Asked { seq, at, size, moving });
        if self.asked.len() > KEPT {
            self.asked.pop_front();
        }
        self.last = Some((size, moving, at));
        self.latest = seq;
    }

    /// Whether the picture answering `seq` is the last one asked (0: one the renderer sent on its own).
    pub(super) fn arrived(&mut self, seq: u64) -> bool {
        let mut took = None;
        while self.asked.front().is_some_and(|a| a.seq <= seq) {
            took = self.asked.pop_front().filter(|a| a.seq == seq).or(took);
        }
        if let Some(a) = took {
            let time = a.at.elapsed();
            self.took.push_back((Instant::now(), time));
            if self.took.len() > KEPT {
                self.took.pop_front();
            }
            if a.moving {
                self.pace(a.size, time);
            }
        }
        seq == 0 && self.asked.is_empty() || seq != 0 && seq >= self.latest
    }

    fn pace(&mut self, size: (u32, u32), time: Duration) {
        // One asked before the scale last changed says nothing of the scale now.
        if self.last.is_some_and(|(now, moving, _)| moving && now != size) {
            return;
        }
        (self.slow, self.fast) = if time > SLOW { (self.slow + 1, 0) } else if time < FAST { (0, self.fast + 1) } else { (0, 0) };
        if self.slow >= 3 && self.scale + 1 < SCALES.len() {
            self.scale += 1;
            (self.slow, self.fast) = (0, 0);
        } else if self.fast >= 30 && self.scale > 0 {
            self.scale -= 1;
            (self.slow, self.fast) = (0, 0);
        }
    }

    /// How long until the picture is to be asked again at full quality (zero: now); none when what was asked last is that already.
    pub(super) fn rest(&self, ref_sheet: bool) -> Option<Duration> {
        let want = self.size(ref_sheet, false);
        match self.last {
            Some((size, false, _)) if size == want => None,
            Some((_, _, at)) => Some(REST.saturating_sub(at.elapsed())),
            None => Some(Duration::ZERO),
        }
    }

    /// Whether a picture is late enough to say so; else how long until it is.
    pub(super) fn late(&self) -> Result<bool, Duration> {
        match self.asked.front() {
            None => Ok(false),
            Some(a) if a.at.elapsed() >= LATE => Ok(true),
            Some(a) => Err(LATE - a.at.elapsed()),
        }
    }

    /// The renderer went away, or answered with an error: nothing asked will come.
    pub(super) fn forget(&mut self) {
        self.asked.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    fn at(stage: Vec2) -> Live {
        let mut l = Live::default();
        l.shown_at(stage);
        l
    }

    /// Batch 1213: the ref sheet, asked at the thumbnail's shape, looked stretched. Every size asked has the shape of what it
    /// shows, and covers the pixels it is shown on.
    #[test]
    fn a_picture_is_asked_at_its_shape_and_the_size_it_is_shown() {
        for (stage, high) in [(vec2(0.0, 0.0), 384), (vec2(520.0, 390.0), 390), (vec2(780.0, 585.0), 585), (vec2(3000.0, 2000.0), 900)] {
            let l = at(stage);
            for moving in [true, false] {
                let (w, h) = l.size(false, moving);
                assert_eq!(w * 3, h * 4, "{w} × {h}");
                assert!(h >= high && h < high + 3, "{stage:?}: {h}");
                let (w, h) = l.size(true, moving);
                assert_eq!(w * 9, h * 16, "the ref sheet {w} × {h}");
                assert!((540..=1080).contains(&h));
            }
        }
    }

    #[test]
    fn moving_pictures_shrink_only_while_the_renderer_cannot_follow_and_the_still_one_never_does() {
        let mut l = at(vec2(800.0, 600.0));
        let full = l.size(false, false);
        assert_eq!(l.size(false, true), full);
        let slow = |l: &mut Live| {
            let s = l.size(false, true);
            l.last = Some((s, true, Instant::now()));
            l.pace(s, Duration::from_millis(90));
        };
        slow(&mut l);
        slow(&mut l);
        assert_eq!(l.size(false, true), full, "two late pictures: a hiccup");
        slow(&mut l);
        assert!(l.size(false, true).1 < full.1);
        assert_eq!(l.size(false, false), full);
        for _ in 0..40 {
            slow(&mut l);
        }
        assert!(l.size(false, true).1 >= 240, "never coarser than before");
        for _ in 0..200 {
            let s = l.size(false, true);
            l.last = Some((s, true, Instant::now()));
            l.pace(s, Duration::from_millis(9));
        }
        assert_eq!(l.size(false, true), full, "back to full once it follows");
    }

    #[test]
    fn full_quality_is_asked_once_after_the_last_change() {
        let mut l = at(vec2(800.0, 600.0));
        assert_eq!(l.rest(false), Some(Duration::ZERO), "nothing asked at this size yet");
        l.asked(1, l.size(false, true), true);
        let wait = l.rest(false).expect("a moving picture is followed by a still one");
        assert!(wait > Duration::ZERO && wait <= REST);
        l.asked(2, l.size(false, false), false);
        assert_eq!(l.rest(false), None);
        assert!(!l.arrived(1), "an older picture");
        assert!(l.arrived(2));
        assert_eq!(l.took.len(), 2);
        // The window grew: asked again at the new size.
        l.shown_at(vec2(1000.0, 750.0));
        assert!(l.rest(false).is_some());
    }

    #[test]
    fn only_a_late_picture_shows_the_spinner() {
        let mut l = at(vec2(800.0, 600.0));
        assert_eq!(l.late(), Ok(false));
        l.asked(1, (4, 3), false);
        assert!(l.late().is_err());
        l.asked.front_mut().unwrap().at -= LATE;
        assert_eq!(l.late(), Ok(true));
        assert!(l.arrived(1));
        assert_eq!(l.late(), Ok(false));
    }
}
