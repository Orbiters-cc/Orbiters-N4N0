//! The eight animations. Each is a pure function of time: the same moment gives the same frame, in any order.
use crate::ctx::Ctx;
use crate::frame::Frame;

mod arcane_summon;
mod five_more_minutes;
mod glitch_warp;
mod headphones_on;
mod kit;
mod nose_boop;
mod stroll_in;
mod too_cool;
mod window_seat;

pub struct Act {
    pub id: &'static str,
    /// Seconds.
    pub intro_len: f32,
    /// Seconds; its last frame flows into its first.
    pub idle_len: f32,
    /// How long ago the oldest echo of the body it draws is.
    pub echo: f32,
    /// Seconds at the start of the first idle during which the intro, asked beyond its length, fades into it.
    pub crossfade: f32,
    pub intro: fn(f32, &Ctx) -> Frame,
    pub idle: fn(f32, &Ctx) -> Frame,
}

/// In the order of [`crate::ANIMATIONS`].
pub static ACTS: [Act; 8] =
    [headphones_on::ACT, five_more_minutes::ACT, nose_boop::ACT, too_cool::ACT, window_seat::ACT, stroll_in::ACT, arcane_summon::ACT, glitch_warp::ACT];

pub fn act(id: &str) -> Option<&'static Act> {
    ACTS.iter().find(|a| a.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_what_is_played() {
        for (i, a) in crate::ANIMATIONS.iter().zip(&ACTS) {
            assert_eq!(i.id, a.id);
            assert!((i.intro - a.intro_len).abs() < 1e-3 && (i.idle - a.idle_len).abs() < 1e-3, "{}", i.id);
        }
    }
}
