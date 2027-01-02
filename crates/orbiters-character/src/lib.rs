//! The worn avatar standing on Home, without Unity: what `orbiters-projects` reads of it from a Unity project's files
//! ([`format`]), its body ([`skeleton`], [`measure`], [`rig`]), its PhysBones ([`physdata`], [`physbone`]), the animations
//! ([`acts`], with what a person may choose for them: [`extras`], [`model_file`]), what plays them ([`player`]) and what draws them ([`stage`], lit by [`light`]). No avatar is kept in this
//! repository: they are people's own, and tests make up theirs.
//!
//! Unity's space throughout: left-handed, +Y up, +Z forward; the character looks along +Z at the viewer, its own right is
//! +X and the picture's left. Animations count in hip heights: the hips stand at y = 1.

pub mod acts;
pub mod anim;
pub mod chase;
pub mod check;
mod bytes;
mod calm;
pub mod clock;
pub mod cloth;
pub mod ctx;
mod expand;
pub mod extras;
pub mod face;
mod feet;
pub mod format;
pub mod frame;
pub mod fx;
pub mod gait;
pub mod gaze;
pub mod hangs;
pub mod hat;
pub mod kept;
pub mod lap;
pub mod light;
pub mod linear;
pub mod made_up;
pub mod measure;
pub mod mesh;
pub mod model_file;
pub mod morphed;
pub mod packed;
pub mod parts;
pub mod physbone;
pub mod physdata;
pub mod pictures;
pub mod notice;
pub mod player;
pub mod pose;
pub mod props;
pub mod rig;
pub mod screen;
pub mod skeleton;
pub mod speech;
pub mod stage;
pub mod swings;
mod starts_off;
pub mod tail;
pub mod thing;
mod thing_stage;
pub mod touch;
pub mod tracked;
pub mod wear;

pub use glam;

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
pub const ANIMATIONS: &[AnimationInfo] = &[
    AnimationInfo { id: "headphones-on", intro: 6.0, idle: 16.8 },
    AnimationInfo { id: "five-more-minutes", intro: 6.0, idle: 18.0 },
    AnimationInfo { id: "nose-boop", intro: 4.9, idle: 12.0 },
    AnimationInfo { id: "too-cool", intro: 4.9, idle: 16.0 },
    AnimationInfo { id: "window-seat", intro: 5.7, idle: 16.0 },
    AnimationInfo { id: "stroll-in", intro: 3.4, idle: 12.0 },
    AnimationInfo { id: "arcane-summon", intro: 3.8, idle: 10.0 },
    AnimationInfo { id: "glitch-warp", intro: 3.4, idle: 10.0 },
    AnimationInfo { id: "best-friend", intro: 6.8, idle: 15.0 },
    AnimationInfo { id: "hello-in-there", intro: 8.0, idle: 16.0 },
    AnimationInfo { id: "rainy-day", intro: 8.0, idle: 15.0 },
    AnimationInfo { id: "first-sip", intro: 7.2, idle: 15.0 },
    AnimationInfo { id: "eyes-on-phone", intro: 6.0, idle: 15.0 },
    AnimationInfo { id: "snow-nose", intro: 4.0, idle: 14.0 },
    AnimationInfo { id: "pond-angler", intro: 3.8, idle: 36.0 },
    AnimationInfo { id: "cloud-nap", intro: 3.6, idle: 14.0 },
    AnimationInfo { id: "magic-hat", intro: 5.8, idle: 36.0 },
    AnimationInfo { id: "broom-ride", intro: 4.6, idle: 18.0 },
    AnimationInfo { id: "fresh-bread", intro: 10.6, idle: 18.0 },
    AnimationInfo { id: "red-dot", intro: 7.4, idle: 15.0 },
    AnimationInfo { id: "bit-crooked", intro: 11.3, idle: 18.0 },
];
