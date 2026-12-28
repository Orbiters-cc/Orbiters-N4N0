//! The window shows what is behind it (Settings, Appearance, the See-through background; batch 1260): how whoever draws in it learns
//! that, and over what its words then lie.
//!
//! The window is cleared to nothing and [`Ground`] is laid over all of it once: the theme's own dark, translucent. What draws a surface
//! made of what is behind it ([`crate::surface`], [`crate::glass`]) has no picture of the desktop: there [`now`] says to tint with the
//! ground's colour instead, and to leave out what bends or blurs what is behind the window.

use crate::look::{self, Tokens, AA};
use crate::theme;
use egui::Color32;
use std::sync::atomic::{AtomicBool, Ordering};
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

    /// `color` for words that stand straight on it: as light as they must be to be read over any desktop, its hue kept.
    pub fn words(&self, color: Color32) -> Color32 {
        look::lightened(color, self.brightest(), AA)
    }

    /// The colour to lay over the cleared window.
    pub fn tint(&self) -> Color32 {
        theme::alpha(self.color, self.opacity)
    }
}

static NOW: RwLock<Option<Ground>> = RwLock::new(None);
/// This window was made for the desktop to be seen through it: what draws there is compiled with the rest.
static MADE: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    /// The ground of a test, on its thread alone.
    pub(crate) static OF_A_TEST: std::cell::Cell<Option<Ground>> = const { std::cell::Cell::new(None) };
}

/// Said once, before the window draws.
pub fn made() {
    MADE.store(true, Ordering::Relaxed);
}

pub(crate) fn can_be() -> bool {
    MADE.load(Ordering::Relaxed) || now().is_some()
}

/// What a copy of the page begins with: nothing where the desktop is behind it, the theme's dark in an opaque window.
pub fn base() -> Color32 {
    if now().is_some() { Color32::TRANSPARENT } else { theme::ink_950() }
}

/// The window's ground while it is see-through; `None` where the window is opaque, which is nearly always.
pub fn now() -> Option<Ground> {
    #[cfg(test)]
    if let Some(ground) = OF_A_TEST.get() {
        return Some(ground);
    }
    *NOW.read().unwrap_or_else(|e| e.into_inner())
}

/// The colour of words that stand straight on the window, with no card under them, in a step the theme does not lift itself
/// ([`Tokens::over`]): `color` as it is in an opaque window.
pub fn words(color: Color32) -> Color32 {
    now().map_or(color, |ground| ground.words(color))
}

/// Said by the window, each frame. What was kept of something drawn is out of date when it changes ([`theme::generation`]).
pub fn set(ground: Option<Ground>) {
    if now() != ground {
        *NOW.write().unwrap_or_else(|e| e.into_inner()) = ground;
        theme::changed();
    }
}
