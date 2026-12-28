//! The window shows what is behind it (Settings, Appearance, the See-through background; batch 1260): how whoever draws in it learns
//! that, and over what its words then lie.
//!
//! The window is cleared to nothing and [`Ground`] is laid over all of it once: the theme's own dark, translucent. What draws a surface
//! made of what is behind it ([`crate::surface`], [`crate::glass`]) has no picture of the desktop: there [`now`] says to tint with the
//! ground's colour instead, and to leave out what bends or blurs what is behind the window.

use crate::look::{self, Tokens, AA};
use crate::theme;
use egui::Color32;
use std::sync::RwLock;

/// What lies between the desktop and the pages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    /// The theme's own dark, opaque.
    pub color: Color32,
    /// How much of it covers the desktop, 0 to 1: never less than words need over a white one.
    pub opacity: f32,
}

impl Ground {
    /// The ground for pages in `tokens`, `darker` (0 to 1) of the way from the least words can be read on to the plain window's. The desktop
    /// may be of any colour and changes as it likes, so a white one is what is reckoned with; over anything darker words are read better.
    pub fn of(tokens: &Tokens, darker: f32) -> Ground {
        let color = tokens.ink_950.to_opaque();
        let enough = |opacity: f32| look::contrast(tokens.fg_2, theme::mix(Color32::WHITE, color, opacity)) >= AA + 0.05;
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..12 {
            let mid = (lo + hi) * 0.5;
            if enough(mid) { hi = mid } else { lo = mid }
        }
        Ground { color, opacity: hi + (1.0 - hi) * darker.clamp(0.0, 1.0) }
    }

    /// What it leaves of a white desktop: the brightest words lie on ([`Tokens::over`]).
    pub fn brightest(&self) -> Color32 {
        self.over(Color32::WHITE)
    }

    /// What is seen where `desktop` lies behind it.
    pub fn over(&self, desktop: Color32) -> Color32 {
        theme::mix(desktop, self.color, self.opacity)
    }

    /// The colour to lay over the cleared window.
    pub fn tint(&self) -> Color32 {
        theme::alpha(self.color, self.opacity)
    }
}

static NOW: RwLock<Option<Ground>> = RwLock::new(None);

/// The window's ground while it is see-through; `None` where the window is opaque, which is nearly always.
pub fn now() -> Option<Ground> {
    *NOW.read().unwrap_or_else(|e| e.into_inner())
}

/// Said by the window, each frame. What was kept of something drawn is out of date when it changes ([`theme::generation`]).
pub fn set(ground: Option<Ground>) {
    if now() != ground {
        *NOW.write().unwrap_or_else(|e| e.into_inner()) = ground;
        theme::changed();
    }
}
