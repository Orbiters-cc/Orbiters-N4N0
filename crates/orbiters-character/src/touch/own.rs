//! What an animation says of being touched, beside itself: `f.touched = TOUCHED;` in its intro and its idle (or another one in each: it
//! may sleep in the one and be awake in the other).
//!
//! ```ignore
//! const TOUCHED: Touched = Touched {
//!     hangs: &[Hang::floats(Part::HandR, 0.7)],            // the flame over the right palm goes with it
//!     temper: Temper::Proud,                               // which of the common reactions suit it
//!     reactions: &[                                        // its own, played more often than those
//!         Reaction::click("flame-flares", &[], Arms::Right, 2.0, flares).with(sparks),
//!         Reaction::pulled("catches-the-flame", &[], Arms::None, 2.2, catches),
//!     ],
//! };
//! ```
pub use super::hangs::{Hang, How};
pub use super::hit::Spot;
pub use super::react::{Arms, Does, Moment, Mood, Reaction, on, own, sg, wag};

/// How it takes things while this animation goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Temper {
    #[default]
    Easy,
    /// A puppy.
    Playful,
    /// It knows who it is.
    Proud,
    /// Nothing impresses it.
    Cool,
    /// Slow, and little of it.
    Sleepy,
    /// It has something to do.
    Busy,
    Gentle,
}

#[derive(Clone, Copy, Debug)]
pub struct Touched {
    /// What is loose and goes with a part of the body. (What is worn on a part does by itself, and so does a thing in a hand, a cup
    /// or a phone; light, sparks and flames have to be named.)
    pub hangs: &'static [Hang],
    pub temper: Temper,
    pub reactions: &'static [Reaction],
}
impl Touched {
    pub const PLAIN: Self = Self { hangs: &[], temper: Temper::Easy, reactions: &[] };
}

impl Temper {
    /// Whether one of the common reactions is like it.
    pub(super) fn suits(self, id: &str) -> bool {
        let none: &[&str] = match self {
            Self::Easy => &[],
            Self::Playful => &["raises-a-brow", "a-hand-on-its-hip", "crosses-its-arms", "smooths-itself", "me", "looks-away", "is-dizzy", "wipes-its-brow"],
            Self::Proud => &["blep", "covers-its-head", "on-its-toes", "tail-wags", "giggles", "wipes-its-brow", "shakes-its-hand", "wonders"],
            Self::Cool => &["blep", "covers-its-head", "tail-wags", "giggles", "on-its-toes", "puffs-its-cheeks", "nuzzles", "laughs-at-it"],
            Self::Sleepy => &["high-five", "waves", "on-its-toes", "bumps-back", "puffs-up", "boops-back", "tail-wags", "me", "giggles", "laughs-at-it", "wags-a-finger", "hands-on-hips"],
            Self::Busy => &["boops-back", "high-five", "puffs-up", "waves", "tail-wags", "bumps-back"],
            Self::Gentle => &["shoos", "puffs-up", "bumps-back", "wags-a-finger", "crosses-its-arms"],
        };
        !none.contains(&id)
    }
}
