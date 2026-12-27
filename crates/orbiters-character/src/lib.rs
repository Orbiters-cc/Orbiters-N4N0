//! The worn avatar standing on Home, without Unity: what `orbiters-projects` reads of it from a Unity project's files
//! ([`format`]), its body ([`skeleton`]) and its PhysBones ([`physdata`]). No avatar is kept in this repository: they are
//! people's own, and tests make up theirs.

pub mod format;
pub mod physdata;
pub mod skeleton;

/// One of the animations the character has: how it comes in, then what it goes on with for as long as Home shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationInfo {
    /// Kept in the settings: it never changes. Its name in the person's language is Home's.
    pub id: &'static str,
    /// Seconds until it stands there.
    pub intro: f32,
    /// Seconds after which what it goes on with begins again.
    pub idle: f32,
}

/// All of them, in the order they are offered.
pub const ANIMATIONS: [AnimationInfo; 8] = [
    AnimationInfo { id: "headphones-on", intro: 6.0, idle: 16.8 },
    AnimationInfo { id: "five-more-minutes", intro: 6.0, idle: 18.0 },
    AnimationInfo { id: "nose-boop", intro: 4.9, idle: 12.0 },
    AnimationInfo { id: "too-cool", intro: 4.9, idle: 16.0 },
    AnimationInfo { id: "window-seat", intro: 5.7, idle: 16.0 },
    AnimationInfo { id: "stroll-in", intro: 3.4, idle: 12.0 },
    AnimationInfo { id: "arcane-summon", intro: 3.8, idle: 10.0 },
    AnimationInfo { id: "glitch-warp", intro: 3.4, idle: 10.0 },
];
