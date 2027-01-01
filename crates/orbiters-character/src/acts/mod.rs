//! The animations. Each is a pure function of time: the same moment gives the same frame, in any order.
//! What they are written with is open ([`kit`], [`things`], [`cloth`]): others can be written outside of this crate and played by it.
use crate::ctx::Ctx;
use crate::frame::Frame;

mod arcane_summon;
mod broom_ride;
mod common;
mod fresh_bread;
pub(crate) mod magic_hat;
mod sculpt;
mod way;
pub(crate) mod best_friend;
mod bit_crooked;
pub mod cloth;
mod cloud_nap;
pub(crate) mod eyes_on_phone;
mod first_sip;
mod five_more_minutes;
mod glitch_warp;
mod headphones_on;
pub(crate) mod hello_in_there;
pub mod kit;
mod nose_boop;
pub(crate) mod pond_angler;
mod rainy_day;
mod recycled;
mod red_dot;
mod shark;
mod snow_nose;
mod stroll_in;
pub mod things;
mod too_cool;
mod window_seat;

pub use best_friend::Plush;
pub use rainy_day::Towel;

/// What an animation has with it that takes longer to make than a frame: [`crate::extras::Ready`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brings {
    Nothing,
    /// The plush, or a person's own model.
    Friend,
    /// The towel, and the way it flies.
    Towel,
    /// Up to three of a person's own models, out of the hat.
    Things,
    /// The same, out of the water.
    Catch,
    /// A picture of the person's own, on the phone.
    Screen,
    /// Nothing to make: a light to chase, which is the person's pointer where there is one ([`crate::chase`]).
    Dot,
}

/// The moment that tells most of an animation, for a picture of it: when, and what of it to show. In hip heights, on the body the
/// animations were composed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Still {
    /// Seconds since the intro began.
    pub at: f32,
    /// The picture's middle, toward the character's own right.
    pub x: f32,
    /// From where to where it goes, from the ground up. 1.94 is the top of its head, without ears.
    pub low: f32,
    pub high: f32,
}
/// Counted up when the animations or the light on them change so that pictures kept of them are no longer right.
pub const STILLS: u32 = 8;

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
    pub brings: Brings,
    pub still: Still,
    pub intro: fn(f32, &Ctx) -> Frame,
    pub idle: fn(f32, &Ctx) -> Frame,
}

/// In the order of [`crate::ANIMATIONS`].
pub static ACTS: &[Act] = &[
    headphones_on::ACT,
    five_more_minutes::ACT,
    nose_boop::ACT,
    too_cool::ACT,
    window_seat::ACT,
    stroll_in::ACT,
    arcane_summon::ACT,
    glitch_warp::ACT,
    best_friend::ACT,
    hello_in_there::ACT,
    rainy_day::ACT,
    first_sip::ACT,
    eyes_on_phone::ACT,
    snow_nose::ACT,
    pond_angler::ACT,
    cloud_nap::ACT,
    magic_hat::ACT,
    broom_ride::ACT,
    fresh_bread::ACT,
    red_dot::ACT,
    bit_crooked::ACT,
];

pub fn act(id: &str) -> Option<&'static Act> {
    ACTS.iter().find(|a| a.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_what_is_played() {
        assert_eq!(crate::ANIMATIONS.len(), ACTS.len());
        for (i, a) in crate::ANIMATIONS.iter().zip(ACTS) {
            assert_eq!(i.id, a.id);
            assert!((i.intro - a.intro_len).abs() < 1e-3 && (i.idle - a.idle_len).abs() < 1e-3, "{}", i.id);
        }
    }
}
