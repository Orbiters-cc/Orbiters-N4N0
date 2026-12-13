//! Whether a game of the engine's shows on a Mac: its window, and the frames it draws. What the VRChat bridge sees an arrival by,
//! and what the app credits a visit by, are the same.

use crate::mac_windows::MacWindow;
use std::time::{Duration, Instant};

/// The title bar of the engine's windows, in points (measured: a 640 x 360 content in a 640 x 392 frame).
pub const TITLE_BAR_POINTS: f64 = 32.0;

/// The game's window among a window server's: the largest ordinary one (layer 0) at least 320 x 200 points, never the
/// engine's 400 x 225 splash (measured at every start), the crash box (195 x 138) or the 1470 x 33 strips it keeps off
/// screen. A window macOS does not show is not the game's yet.
pub fn game_window(windows: &[MacWindow], owner: u32) -> Option<MacWindow> {
    windows
        .iter()
        .filter(|w| w.owner == owner && w.layer == 0 && w.on_screen && w.height > TITLE_BAR_POINTS)
        .filter(|w| w.width >= 320.0 && w.height - TITLE_BAR_POINTS >= 200.0 && !(w.width == 400.0 && w.height == 225.0))
        .max_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
        .copied()
}

/// The game draws while the frames it presented or showed grew within this (the engine counts shown frames every 2 s; its
/// window server says its presents every 60 of them or so, about every 3 s at the game's usual rate).
pub const DRAWING_WITHIN: Duration = Duration::from_secs(15);

/// Whether the game draws: the frames its Game session's record says it has shown, as they grow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawing {
    /// No count yet, or one that lost its continuity: nothing proven either way.
    Unknown,
    /// The count grew within [`DRAWING_WITHIN`].
    Yes,
    /// The count stopped growing.
    Stalled,
}

/// What the frames say at `now`: the shown frames of the Game session's record (`continuous` while counted whole, last grown
/// at `shown_grew`) and the presents of this start's window server (last grown at `presents_grew`). Either growing is a game
/// that draws. A covered window or a locked screen shows nothing while the game still presents, so only both stalled is a
/// frozen game, and only when the presents are known.
pub fn drawing(continuous: Option<bool>, shown_grew: Option<Instant>, presents_grew: Option<Instant>, now: Instant) -> Drawing {
    let recent = |at: Option<Instant>| at.is_some_and(|at| now.duration_since(at) <= DRAWING_WITHIN);
    if (continuous == Some(true) && recent(shown_grew)) || recent(presents_grew) {
        Drawing::Yes
    } else if presents_grew.is_some() {
        Drawing::Stalled
    } else {
        Drawing::Unknown
    }
}

/// Whether a count grew: from one already read of this launch, never from none (a first count, even 0, proves nothing).
pub fn grown(before: Option<u64>, now: u64) -> bool {
    before.is_some_and(|before| now > before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_draws_while_its_frames_grow() {
        let now = Instant::now();
        let old = now.checked_sub(DRAWING_WITHIN * 2);
        assert_eq!(drawing(Some(true), Some(now), None, now), Drawing::Yes);
        assert_eq!(drawing(Some(true), old, None, now), Drawing::Unknown, "not lately");
        assert_eq!(drawing(Some(false), Some(now), None, now), Drawing::Unknown, "not counted whole");
        assert_eq!(drawing(None, None, None, now), Drawing::Unknown);
        assert!(!grown(None, 500) && grown(Some(1), 2) && !grown(Some(2), 2), "a first count is no growth");
    }
}
