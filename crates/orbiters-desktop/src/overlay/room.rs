//! The person's room, which Fast walk (and a drag or a turn of the play space) carries through SteamVR's standing space with everything in it.
//!
//! What is pinned to the standing space stays behind when the person is carried: N4N0's menu, 0.9 m before them, was out of reach after 0.2 s of
//! Fast walk and was then put before them anew, up to nine times a second (the owner, 2027-01-01: "it teleports"). Its place has to go along, and for
//! that there are two ways, as the person is carried in two:
//!
//! * **The play space moves** (Fast walk beside a second tracking system, a drag). The game draws a frame from the play space as it was when that frame
//!   began; an overlay is taken as it was told when the picture is put together, up to three steps of the walk later. Told for the newest play space,
//!   or on the headset, which SteamVR turns into the same, the menu is off by the difference: 5 to 50 cm, another one at every frame (filmed in the
//!   sandbox, 2027-01-02). SteamVR says which pose the game was given for the frame it draws ([`orbiters_openvr::compositor::Compositor::draws_from`]),
//!   so which play space: told for that one ([`On::Drawn`]), it is where it belongs in every frame.
//! * **The driver adds the walk to every device.** The headset's pose has it then, and what is told on the headset goes with the person at each of its
//!   frames. It is told so from the moment the stick is pushed, before the walk sets off (VRChat's own movement, which lets it, comes a frame of the
//!   game later), and in the standing space again once it has been still for a moment. A turn of the head meanwhile is seen up to a frame late.

use super::floating::space::{compose, dot, inverse, length, near, position, sub};
use orbiters_openvr::{self as vr, Matrix34, Universe};
use orbiters_smooth::WalkNow;
use std::time::{Duration, Instant};

/// Two readings of where the play space is this close are one (metres, and a tenth of a degree as `near` has it): they are read from the headset
/// in both spaces, a moment apart.
const SAME_M: f32 = 0.001;
const SAME_TURN: f32 = 2e-6;
/// How many of its last places the play space is kept in: more than it goes through in the longest frame of a game (a tenth of a second at 90 Hz).
const KEPT: usize = 16;
/// The room is being carried until it was still for this long: a walk that sets off again, the last frame drawn from where the play space was.
const STILL_FOR: Duration = Duration::from_millis(350);
/// How much of the driver's walk SteamVR foresees is measured this far ahead, and from this speed on (m/s): below it, the person's own movement
/// says as much.
const MEASURED_AHEAD: f32 = 0.03;
const MEASURED_FROM: f32 = 2.0;

fn moved(by: [f32; 3]) -> Matrix34 {
    let mut m = Matrix34::IDENTITY;
    (0..3).for_each(|i| m.m[i][3] = by[i]);
    m
}

/// Where the room is at this turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// From the raw tracking space to the standing one, the newest first, back to the one the game draws from; none until the headset was seen in both.
    plays: [Option<Matrix34>; KEPT],
    /// Which of them that is.
    drawn: usize,
    /// What Fast walk's driver adds to every device in the raw space.
    walk: WalkNow,
    /// How much of that walk is in a pose SteamVR foresees (1: all of it).
    foreseen: f32,
    /// When the driver's walk last went anywhere, or was about to, and whether the person is on it at this turn.
    went: Option<Instant>,
    carried: bool,
    /// When the play space last moved.
    play_went: Option<Instant>,
}

impl Default for Room {
    fn default() -> Self {
        Self { plays: [None; KEPT], drawn: 0, walk: WalkNow::default(), foreseen: 1.0, went: None, carried: false, play_went: None }
    }
}

impl Room {
    /// A turn, after whatever moves the play space had its own. `soon`: the driver is about to walk the person (the stick is pushed).
    pub fn turn(&mut self, steamvr: &vr::Client, walk: WalkNow, soon: bool) {
        let raw = Self::raw_head(steamvr, 0.0);
        let standing = {
            let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
            steamvr.predicted_poses(Universe::Standing, 0.0, &mut poses);
            poses[0].pose_is_valid.then_some(poses[0].device_to_absolute)
        };
        self.see(raw.zip(standing), walk, soon, Instant::now());
        // (Asked only while there is a choice: at rest it costs nothing.)
        if let Some(raw) = raw.filter(|_| self.plays[1].is_some()) {
            self.draws_from(steamvr.compositor().ok().and_then(|c| c.draws_from()).as_ref(), &raw);
        }
        if let Some((now, then)) = raw.filter(|_| length(walk.velocity) >= MEASURED_FROM).zip(Self::raw_head(steamvr, MEASURED_AHEAD)) {
            self.foresee(&now, &then, MEASURED_AHEAD);
        }
    }

    fn raw_head(steamvr: &vr::Client, ahead: f32) -> Option<Matrix34> {
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        steamvr.predicted_poses(Universe::Raw, ahead, &mut poses);
        poses[0].pose_is_valid.then_some(poses[0].device_to_absolute)
    }

    /// The headset in the raw space now and `ahead` seconds from now: how much of the walk that has in it.
    fn foresee(&mut self, now: &Matrix34, then: &Matrix34, ahead: f32) {
        let pace = self.walk.velocity;
        let along = dot(sub(position(then), position(now)), pace) / (dot(pace, pace) * ahead);
        self.foreseen += (along.clamp(0.0, 1.0) - self.foreseen) * 0.2;
    }

    /// The headset as seen in the raw and the standing space, and the driver's walk. Not seen: the play space is where it was.
    pub fn see(&mut self, head: Option<(Matrix34, Matrix34)>, walk: WalkNow, soon: bool, now: Instant) {
        let going = soon || walk.velocity != [0.0; 3] || walk.offset != self.walk.offset;
        self.walk = walk;
        if let Some((raw, standing)) = head {
            let play = compose(&standing, &inverse(&raw));
            if self.plays[0].is_none_or(|was| !near(&was, &play, SAME_M, SAME_TURN)) {
                if self.plays[0].is_some() {
                    self.play_went = Some(now);
                    self.plays.rotate_right(1);
                    self.drawn = (self.drawn + 1).min(KEPT - 1);
                }
                self.plays[0] = Some(play);
            } else if self.play_went.is_some_and(|at| now.saturating_duration_since(at) >= STILL_FOR) {
                // Still for longer than any frame is drawn: there is one again.
                self.play_went = None;
                self.plays[1..].fill(None);
                self.drawn = 0;
            }
        }
        if going {
            self.went = Some(now);
        }
        self.carried = self.went.is_some_and(|at| now.saturating_duration_since(at) < STILL_FOR);
    }

    /// Which play space the game draws its frame from: the one in which the headset it was given (`game`, in the standing space) is where the headset is
    /// (`raw`, now: a frame ago it was a centimetre or two from there, and a step of the walk is ten). Never an older one than before.
    fn draws_from(&mut self, game: Option<&Matrix34>, raw: &Matrix34) {
        let Some(game) = game else {
            self.drawn = 0;
            return;
        };
        let off = |play: &Matrix34| length(sub(position(&compose(&inverse(play), game)), position(raw)));
        let nearest = self.plays[..=self.drawn].iter().enumerate().filter_map(|(i, play)| Some((i, off(play.as_ref()?)))).min_by(|a, b| a.1.total_cmp(&b.1));
        self.drawn = nearest.map_or(0, |(i, _)| i);
    }

    /// From where something stands in the standing space now to where it stood when the room was where the game draws it from; none: they are one.
    fn to_drawn(&self) -> Option<Matrix34> {
        let (now, then) = (self.plays[0]?, self.plays[self.drawn].filter(|_| self.drawn > 0)?);
        Some(compose(&then, &inverse(&now)))
    }

    /// From the room to the standing space, `ahead` seconds from now: as SteamVR foresees the devices for then.
    pub fn standing(&self, ahead: f32) -> Option<Matrix34> {
        let play = self.plays[0]?;
        let (at, pace) = (self.walk.offset, self.walk.velocity);
        Some(if self.walk.is_zero() { play } else { compose(&play, &moved(std::array::from_fn(|i| at[i] + pace[i] * ahead * self.foreseen))) })
    }

    /// The driver walks the person, or is about to.
    pub fn carried(&self) -> bool {
        self.carried
    }

    /// The headset in the standing space `ahead` seconds from now, while the driver walks the person: made of the play space as it is known here, so that
    /// a step of it between two readings is not in one of them alone.
    pub fn head(&self, steamvr: &vr::Client, ahead: f32) -> Option<Matrix34> {
        let play = self.plays[0].filter(|_| self.carried)?;
        Some(compose(&play, &Self::raw_head(steamvr, ahead)?))
    }
}

/// What carries a pose of the standing space that stays in the room, from turn to turn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stays {
    /// The room when the pose was last set by something else, and that pose: all later ones are made from it, so no rounding adds up.
    since: Option<(Matrix34, Matrix34)>,
    /// The room at the last turn, and the pose made of it then.
    room: Option<Matrix34>,
    made: Option<Matrix34>,
}

impl Stays {
    /// Where `at` is now that the room is at `room`.
    pub fn now(&mut self, at: &Matrix34, room: &Matrix34) -> Matrix34 {
        let was = self.room.replace(*room).unwrap_or(*room);
        let since = match self.since {
            Some(since) if self.made == Some(*at) => since,
            _ => *self.since.insert((was, *at)),
        };
        let to = if since.0 == *room { since.1 } else { compose(&compose(room, &inverse(&since.0)), &since.1) };
        self.made = Some(to);
        to
    }

    /// Nothing stands there at this turn; what is put there in it stands in this room.
    pub fn empty(&mut self, room: &Matrix34) {
        *self = Self { room: Some(*room), ..Self::default() };
    }
}

/// What took the room from where it was to `now`, if it went anywhere.
pub fn carried(was: &mut Option<Matrix34>, now: Option<Matrix34>) -> Option<Matrix34> {
    let now = now?;
    let was = was.replace(now).filter(|was| *was != now)?;
    Some(compose(&now, &inverse(&was)))
}

/// In place of a device, for what goes by a device and its pose: the standing space as the game's frame has it ([`On::Drawn`]).
pub const DRAWN: u32 = u32::MAX;

/// What SteamVR is told an overlay stands in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum On {
    /// The standing play space.
    #[default]
    Standing,
    /// The standing play space as it was when the game's frame began, by what takes a place of now there.
    Drawn(Matrix34),
    /// A device, by its pose at the moment the overlay's place is meant for.
    Device(u32, Matrix34),
}

impl On {
    /// What stands in the person's room, with the headset at `head` ([`Room::head`]): the standing space, as the game's frame has it; the headset while the
    /// driver walks the person.
    pub fn of(room: &Room, head: Option<Matrix34>) -> Self {
        match (head.filter(|_| room.carried()), room.to_drawn()) {
            (Some(head), _) => Self::Device(0, head),
            (None, Some(to)) => Self::Drawn(to),
            (None, None) => Self::Standing,
        }
    }

    /// The device and its pose, where it is one.
    pub fn device(&self) -> Option<(u32, Matrix34)> {
        match self {
            Self::Standing | Self::Drawn(_) => None,
            Self::Device(device, pose) => Some((*device, *pose)),
        }
    }

    /// What carries it, by a device and its pose: one, or the game's frame ([`DRAWN`]).
    pub fn carries(&self) -> Option<(u32, Matrix34)> {
        match self {
            Self::Drawn(to) => Some((DRAWN, inverse(to))),
            _ => self.device(),
        }
    }

    /// `at` as it is told.
    pub fn told(&self, at: &Matrix34) -> Matrix34 {
        match self {
            Self::Standing => *at,
            Self::Drawn(to) => compose(to, at),
            Self::Device(_, pose) => compose(&inverse(pose), at),
        }
    }

    pub fn tell(&self, overlay: &vr::Overlay, handle: vr::OverlayHandle, told: &Matrix34) -> Result<(), i32> {
        match self {
            Self::Standing | Self::Drawn(_) => overlay.set_transform_absolute(handle, told),
            Self::Device(device, _) => overlay.set_transform_device_relative(handle, *device, told),
        }
    }

    /// The same kind of place: only then does a pose told before say anything about one told now.
    pub fn like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Device(a, _), Self::Device(b, _)) => a == b,
            (Self::Device(..), _) | (_, Self::Device(..)) => false,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests;
