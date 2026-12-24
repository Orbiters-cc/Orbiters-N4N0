//! A live map of a VRChat world, and the ways through it that show the most of what is still unseen.
//!
//! One map for everything that moves on its own in a world: a 3D picture's camera while it flies, and the avatar an agent walks.
//! It is filled from depth frames and the poses they were taken from, cheap enough for every frame while a picture is taken, and says of
//! every 20 cm of the place whether it is free, solid or unknown. Of files it knows a recording's ([`recording`]).
//!
//! **What depth is worth.** The capture kit's depth is what the world's shaders write into Unity's depth texture. A poster, a sign or a
//! screen may leave itself out: its samples say how far the wall behind it is, and every frame from every side agrees. Depth alone
//! cannot tell such a surface from air. So a depth ray says "free, as far as depth knows" ([`Kind::Free`]), never more, and
//! - what says otherwise wins over it: [`Map::solid`] (a surface photos show nearer than depth has it) stays whatever depth says after;
//! - "nothing there" opens no space past the surfaces around it (a door or a window without depth), and none at all below the horizon,
//!   where there is no sky;
//! - a surface counts as looked at only from several sides, so what a sign hides from one side is still worth a look from another;
//! - where a body stood or walked ([`Map::stood`]) is free, whatever depth says.
//!
//! **Inside and outside.** The player is always in the accessible part of a world. Only the free space joined to where they are counts as
//! reachable: the outside of a closed room is never a goal, wherever the camera was put.
//!
//! Frames: Unity's world (left-handed, metres, +Y up). A pose is VRChat's `/usercamera/Pose`: x, y, z, then pitch, yaw, roll in degrees
//! (a positive pitch looks down, yaw 0 looks along +Z and turns towards +X).

pub mod explore;
pub mod map;
pub mod recording;
#[cfg(any(test, feature = "test-support"))]
pub mod sim;

pub use explore::{Explorer, Limits};
pub use map::{DepthFrame, Kind, Map, VOXEL};

/// A place or a direction, metres.
pub type V = [f32; 3];
/// A camera's place and gaze.
pub type Pose = [f32; 6];

pub(crate) fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn length(a: V) -> f32 {
    dot(a, a).sqrt()
}

pub(crate) fn along(a: V, d: V, t: f32) -> V {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}

pub(crate) fn place(p: &Pose) -> V {
    [p[0], p[1], p[2]]
}

/// Right, up and forward of a pose.
pub fn axes(p: &Pose) -> [V; 3] {
    let (sp, cp) = p[3].to_radians().sin_cos();
    let (sy, cy) = p[4].to_radians().sin_cos();
    let (sr, cr) = p[5].to_radians().sin_cos();
    [
        [cr * cy + sr * sp * sy, sr * cp, -cr * sy + sr * sp * cy],
        [-sr * cy + cr * sp * sy, cr * cp, sr * sy + cr * sp * cy],
        [cp * sy, -sp, cp * cy],
    ]
}

#[cfg(test)]
mod tests;
