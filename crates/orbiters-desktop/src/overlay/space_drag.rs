//! Space drag and turn (batch 1233): the room grabbed with a hand and pulled, or with both and turned like a wheel, so that a
//! person reaches a shelf, climbs, or lies down where their avatar should be.
//!
//! It moves the play space as Fast walk's lesser way does ([`PlaySpace`]): the working copy of SteamVR's chaperone setup,
//! previewed and never saved, the walls staying on the room's walls. So nothing of it outlives this process, and SteamVR's own
//! setup is always there to go back to: **Put my space back**, the switch turned off, a recenter or the overlay's end all do.
//!
//! What the hand holds stays in the hand: a grab keeps the point of the world the hand was at under the hand, worked out from
//! where the grab began, never added up from frame to frame, so nothing drifts. Both hands keep the two points under them as
//! far as a level room can: the room is moved and turned about the vertical, never tilted.
//!
//! Another application that shows a play space of its own meanwhile (OVR Advanced Settings' drag, a recenter) wins: the grab
//! is let go. A room that does not follow the hands is said so ([`Stuck`]): a gesture that does nothing without a word is not
//! told from a wrong one. Fast walk, for which a drag is such an application, waits and goes on from where the drag left the room.
//!
//! **Walking and turning** before VRChat has an instance (batches 1291 and 1295, [`super::home_walk`]) is the same preview with the same owner:
//! everyone sees one play space, and two hands on it would each undo the other's. It is counted apart ([`SpaceDrag::go`]), so that arriving in an
//! instance takes the walking back alone ([`SpaceDrag::walk_back`]) and leaves the room where the hands put it. What comes back is never worked
//! out from the steps: the room as it would be had nobody walked is kept beside the one that is shown ([`Stayed`]).

use super::floating::space::{compose, inverse};
use super::orbit::vr::ButtonRead;
use super::space_mend::SpaceMend;
use super::walk::{same_place, PlaySpace, PlaySpaceEvent, Setup};
use crate::vr_space::Stuck;
use orbiters_core::settings::SpacePress;
use orbiters_openvr::input::DigitalData;
use orbiters_openvr::Matrix34;
use orbiters_smooth::calibrate::Rigid;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Two presses this close are one gesture: as Windows has it for a mouse. A squeeze is no quicker than a click, and one held
/// longer than this (an object kept in VRChat) is never the first of two.
const TWICE: Duration = Duration::from_millis(500);
/// A hand moves this far before the room follows: a grip pressed twice by mistake moves nothing.
const BEGINS_AT: f32 = 0.03;
/// The same for a turn, in radians.
const TURNS_AT: f32 = 0.05;
/// The room goes no further than this from where it was: past it something is wrong, or the person is lost.
const FURTHEST: f32 = 30.0;
/// Nor walks anyone further than this: SteamVR's own places are smaller, and in an empty one there is nothing to walk to.
const WALKS_AT_MOST: f32 = 200.0;
/// A preview shown this long after another was hidden is seen.
const SHOWN_AGAIN: Duration = Duration::from_millis(100);
/// Hands closer than this, seen from above, say nothing of which way they turn.
const HANDS_APART: f32 = 0.12;
/// What was shown may be what everyone sees this late.
const SHOWN_LATE: Duration = Duration::from_secs(1);
/// The hands went this far (metres, radians) for this long and the room did not: it is not going to.
const PULLED: f32 = 0.12;
const PULLED_TURN: f32 = 0.25;
const PULLED_FOR: Duration = Duration::from_millis(400);
/// How long the headset says so.
const SAID_FOR: Duration = Duration::from_secs(6);

/// What one hand holds now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Buttons {
    pub drag: bool,
    pub turn: bool,
}

/// The presses that do it, as VR settings has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chosen {
    pub grab: SpacePress,
    pub turn: Option<SpacePress>,
}

/// Everything a turn needs to know.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub on: bool,
    /// Our menus or the dashboard have the hands.
    pub blocked: [bool; 2],
    pub buttons: [Buttons; 2],
    /// The hands and the headset in the raw tracking space.
    pub hands: [Option<Matrix34>; 2],
    pub head: Option<Matrix34>,
}

/// A press, let go, and a press held.
#[derive(Clone, Copy, Debug, Default)]
pub struct Twice {
    down: bool,
    first: Option<Instant>,
    held: bool,
}

impl Twice {
    fn step(&mut self, down: bool, now: Instant) -> bool {
        if down && !self.down {
            self.held = self.first.is_some_and(|t| now.saturating_duration_since(t) <= TWICE);
            self.first = if self.held { None } else { Some(now) };
        }
        self.down = down;
        self.held &= down;
        self.held
    }

    /// A read by SteamVR's own time of the press, however late it is read.
    pub fn read(&mut self, data: Option<DigitalData>, at: Instant) {
        let read = data.filter(|d| d.active).map(|d| ButtonRead::from_steamvr(d.state, d.update_time, at));
        self.step(read.is_some_and(|r| r.down), read.map_or(at, |r| r.since));
    }
}

/// A press as it was chosen: held at once, or twice and held.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pressed {
    twice: Twice,
    held: bool,
    /// Seen up: only then is down a press.
    up: bool,
}

impl Pressed {
    pub fn read(&mut self, data: Option<DigitalData>, twice: bool, at: Instant) {
        self.twice.read(data, at);
        self.held = if twice { self.twice.held } else { self.twice.down && self.up };
        self.up |= !self.twice.down;
    }

    pub fn held(&self) -> bool {
        self.held
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    One(usize),
    Both,
    Turn(usize),
}

struct Grab {
    how: How,
    /// The play space as the grab began.
    from: Setup,
    /// The hands then, in that standing universe.
    hands: [Option<Matrix34>; 2],
    head: [f32; 3],
    moving: bool,
}

/// Hands that pull, and the room everyone saw as they began.
struct Pull {
    grab: Grab,
    far: Option<Instant>,
    /// The room followed, or was said not to.
    settled: bool,
}

pub struct SpaceDrag {
    grab: Option<Grab>,
    /// The hands must let go before they grab again.
    let_go: bool,
    /// The room moved along when the headset's own space jumps.
    pub mend: SpaceMend,
    /// The play space before any drag, while one is in effect.
    home: Option<Setup>,
    /// Where everyone had it before anything of ours, a drag or a jump put right, was shown; none while nothing of ours is.
    own: Option<Matrix34>,
    /// The play space as last shown.
    at: Option<Setup>,
    shown: VecDeque<(Instant, Matrix34)>,
    /// What everyone sees was seen to follow what is shown here: only then does a difference mean another application.
    follows: bool,
    moved: Option<(f32, f32)>,
    said: Option<Option<(f32, f32)>>,
    looked: Option<Instant>,
    pull: Option<Pull>,
    /// The last pull moved nothing, and since when that is said.
    stuck: Option<(Stuck, Instant)>,
    /// While the room everyone sees is moved by walking or turning, which is part of `home` and `at` alike.
    walked: Option<Stayed>,
    /// To be shown again, and since when.
    again: Option<(Instant, Setup)>,
}

/// The play space as it would be had nobody walked or turned: with the hands' part, and as it was before that.
#[derive(Clone)]
struct Stayed {
    at: Setup,
    home: Option<Setup>,
}

/// What a step of walking came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walked {
    Went,
    /// Nothing moved: the headset is not tracked, a hand holds the room, or it goes no further.
    Stood,
    /// Another application shows a play space of its own: nothing of ours is left, and none of it is to be shown for a moment.
    Taken,
}

impl Default for SpaceDrag {
    fn default() -> Self {
        Self { grab: None, let_go: false, mend: SpaceMend::default(), home: None, own: None, at: None, shown: VecDeque::new(), follows: false, moved: None, said: None, looked: None, pull: None, stuck: None, walked: None, again: None }
    }
}

fn at(m: &Matrix34) -> [f32; 3] {
    [m.m[0][3], m.m[1][3], m.m[2][3]]
}

fn apply(m: &Matrix34, p: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m.m[r][0] * p[0] + m.m[r][1] * p[1] + m.m[r][2] * p[2] + m.m[r][3])
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

/// A turn of `angle` about the vertical that brings `from` to `to`.
fn level(angle: f32, from: [f32; 3], to: [f32; 3]) -> Matrix34 {
    let (s, c) = angle.sin_cos();
    let turned = [c * from[0] + s * from[2], from[1], -s * from[0] + c * from[2]];
    Matrix34 { m: [[c, 0.0, s, to[0] - turned[0]], [0.0, 1.0, 0.0, to[1] - turned[1]], [-s, 0.0, c, to[2] - turned[2]]] }
}

/// `m` with its turn made a pure one again: thousands of steps, each worked out from the one before, wear it.
fn tidy(m: Matrix34) -> Matrix34 {
    let [a, b, _] = m.m;
    let dot = |u: [f32; 4], v: [f32; 4]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let one = |v: [f32; 4]| {
        let long = dot(v, v).sqrt();
        [v[0] / long, v[1] / long, v[2] / long, v[3]]
    };
    let a = one(a);
    let along = dot(a, b);
    let b = one([b[0] - along * a[0], b[1] - along * a[1], b[2] - along * a[2], b[3]]);
    Matrix34 { m: [a, b, [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0], m.m[2][3]]] }
}

/// The turn about the vertical from one horizontal direction to another; `None` where either is too short to tell.
fn turn_between(a: [f32; 3], b: [f32; 3], least: f32) -> Option<f32> {
    let long = |v: [f32; 3]| (v[0] * v[0] + v[2] * v[2]).sqrt();
    (long(a) >= least && long(b) >= least).then(|| (a[2] * b[0] - a[0] * b[2]).atan2(a[0] * b[0] + a[2] * b[2]))
}

impl Grab {
    /// Where the standing universe goes for the hands as they are now; `None` where they cannot tell.
    fn target(&self, hands: [Option<Matrix34>; 2]) -> Option<(Matrix34, bool)> {
        let (to, metres, radians) = self.goes(hands)?;
        Some((to, metres >= BEGINS_AT || radians >= TURNS_AT))
    }

    /// The same, with how far the hands ask it to go: metres and radians.
    fn goes(&self, hands: [Option<Matrix34>; 2]) -> Option<(Matrix34, f32, f32)> {
        let back = inverse(&self.from.standing);
        let now = hands.map(|h| h.map(|h| compose(&back, &h)));
        let (step, metres, radians) = match self.how {
            How::One(h) => {
                let (was, is) = (at(&self.hands[h]?), at(&now[h]?));
                (level(0.0, was, is), apart(was, is), 0.0)
            }
            How::Both => {
                let (was, is) = ([at(&self.hands[0]?), at(&self.hands[1]?)], [at(&now[0]?), at(&now[1]?)]);
                let across = |p: [[f32; 3]; 2]| [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
                let middle = |p: [[f32; 3]; 2]| [0, 1, 2].map(|i| (p[0][i] + p[1][i]) * 0.5);
                let angle = turn_between(across(was), across(is), HANDS_APART)?;
                (level(angle, middle(was), middle(is)), apart(middle(was), middle(is)), angle.abs())
            }
            How::Turn(h) => {
                let ahead = |m: &Matrix34| [-m.m[0][2], -m.m[1][2], -m.m[2][2]];
                // A hand that points nearly up or down has no heading.
                let angle = turn_between(ahead(&self.hands[h]?), ahead(&now[h]?), 0.3)?;
                (level(angle, self.head, self.head), 0.0, angle.abs())
            }
        };
        Some((compose(&self.from.standing, &step), metres, radians))
    }
}

impl SpaceDrag {
    /// One turn. Returns whether the room moved (the next frame is wanted at once).
    pub fn update(&mut self, play: &mut dyn PlaySpace, m: &Moment, now: Instant) -> bool {
        if !m.on {
            self.grab = None;
            self.pull = None;
            self.stuck = None;
            if self.home.is_some() {
                self.put_back(play);
            }
            return false;
        }
        let wants: [(bool, bool); 2] = std::array::from_fn(|h| {
            let free = !m.blocked[h] && m.hands[h].is_some();
            (free && m.buttons[h].drag, free && m.buttons[h].turn)
        });
        let how = match wants {
            [(true, _), (true, _)] => Some(How::Both),
            [(true, _), _] => Some(How::One(0)),
            [_, (true, _)] => Some(How::One(1)),
            [(_, true), _] => Some(How::Turn(0)),
            [_, (_, true)] => Some(How::Turn(1)),
            _ => None,
        };
        let Some(how) = how else {
            self.let_go = false;
            self.grab = None;
            self.pull = None;
            self.look_after(play, now);
            return false;
        };
        if self.let_go && self.pull.is_none() {
            return false;
        }
        let live = play.live_standing();
        if let Some(live) = &live {
            self.watch(how, m, live, now);
        }
        if self.let_go {
            return false;
        }
        let Some(live) = live else {
            // The headset is not tracked: nothing here can be right.
            self.drop_grab();
            return false;
        };
        if self.taken(&live) {
            self.forget();
            self.drop_grab();
            return false;
        }
        if self.grab.as_ref().is_none_or(|g| g.how != how) {
            self.grab = self.begin(play, how, m, &live, now);
            if self.grab.is_none() {
                self.drop_grab();
            }
            return false;
        }
        let grab = self.grab.as_mut().expect("just checked");
        let Some((target, enough)) = grab.target(m.hands) else { return false };
        if !grab.moving {
            if !enough {
                return false;
            }
            // From here, without a jump of the distance it took to begin.
            let from = grab.from.clone();
            let head = grab.head;
            let back = inverse(&from.standing);
            *grab = Grab { how, hands: m.hands.map(|h| h.map(|h| compose(&back, &h))), from, head, moving: true };
            return true;
        }
        let next = grab.from.at_live(&target);
        self.own.get_or_insert(grab.from.standing);
        if self.home.is_none() {
            if let Some(stayed) = &mut self.walked {
                stayed.home = Some(stayed.at.clone());
            }
        }
        let home = self.home.get_or_insert_with(|| grab.from.clone());
        if !next.standing.m.as_flattened().iter().all(|x| x.is_finite()) {
            return false;
        }
        // Where the hands put the room is where they put the one nobody walked in, whatever way was walked and turned since.
        let stayed = self.walked.as_ref().map(|stayed| {
            let was = self.at.as_ref().map_or(grab.from.standing, |at| at.standing);
            let by = compose(&next.standing, &inverse(&was));
            Stayed { at: stayed.at.placed(&tidy(compose(&by, &stayed.at.standing))), home: stayed.home.clone() }
        });
        let (was, is) = match &stayed {
            Some(Stayed { at, home }) => (home.as_ref().unwrap_or(at), at),
            None => (&*home, &next),
        };
        if apart(at(&was.standing), at(&is.standing)) > FURTHEST {
            // It followed the hand up to here, and stops.
            if self.stuck.is_none() {
                self.stuck = Some((Stuck::Far, now));
            }
            return false;
        }
        play.write(&next);
        play.show();
        self.show_lately(next.standing, now);
        self.at = Some(next);
        self.walked = stayed;
        self.measure(m.head);
        true
    }

    /// Once a second while the room is moved and no hand holds it: SteamVR's own setup shown again by someone else means that
    /// there is nothing left to put back.
    fn look_after(&mut self, play: &mut dyn PlaySpace, now: Instant) {
        let (Some(home), Some(at)) = (&self.home, &self.at) else { return };
        if !self.follows || self.looked.is_some_and(|t| now.saturating_duration_since(t) < SHOWN_LATE) {
            return;
        }
        self.looked = Some(now);
        if !same_place(&home.standing, &at.standing) && play.live_standing().is_some_and(|live| same_place(&live, &home.standing)) {
            self.forget();
        }
    }

    fn drop_grab(&mut self) {
        self.grab = None;
        self.let_go = true;
    }

    fn begin(&mut self, play: &mut dyn PlaySpace, how: How, m: &Moment, live: &Matrix34, now: Instant) -> Option<Grab> {
        let from = self.as_seen(play, live, now)?;
        let back = inverse(&from.standing);
        self.shown.clear();
        self.shown.push_back((now, from.standing));
        Some(Grab { how, hands: m.hands.map(|h| h.map(|h| compose(&back, &h))), head: apply(&back, at(&m.head?)), from, moving: false })
    }

    /// The play space as everyone sees it now, a preview of whoever's included; what was just shown here, where that is a frame late.
    fn as_seen(&self, play: &mut dyn PlaySpace, live: &Matrix34, now: Instant) -> Option<Setup> {
        play.revert();
        // Without a room set up for this headset SteamVR has no setup to give: the one everyone sees now does as well.
        let from = play.read().filter(Setup::valid).unwrap_or_else(|| Setup { standing: *live, seated: None, bounds: Vec::new() });
        if !from.valid() {
            return None;
        }
        let last = self.shown.back().filter(|(t, _)| now.saturating_duration_since(*t) <= SHOWN_LATE && self.near_shown(live)).map(|(_, s)| *s);
        Some(from.at_live(&last.unwrap_or(*live)))
    }

    /// The person at `head` walks by `by` (metres, both in the raw tracking space) and turns by `turn` to the right (radians), on the spot: the
    /// play space goes the other way under them and about them, the walls staying on the room's.
    pub fn go(&mut self, play: &mut dyn PlaySpace, by: [f32; 3], turn: f32, head: [f32; 3], now: Instant) -> Walked {
        if self.grab.is_some() || self.again.is_some() || !by.iter().chain(&head).chain([&turn]).all(|x| x.is_finite()) {
            return Walked::Stood;
        }
        let Some(live) = play.live_standing() else { return Walked::Stood };
        let known = !self.shown.is_empty() && self.at.is_some();
        if known && self.near_shown(&live) {
            // (Where it was before anything of ours says nothing of whether it follows.)
            self.follows |= self.own.is_some_and(|own| !same_place(&own, &live));
        } else if known && self.follows {
            self.forget();
            return Walked::Taken;
        }
        let from = match self.at.as_ref().filter(|_| known) {
            Some(at) => at.clone(),
            None => {
                let Some(from) = self.as_seen(play, &live, now) else { return Walked::Stood };
                self.shown.clear();
                self.shown.push_back((now, from.standing));
                from
            }
        };
        let room = inverse(&from.standing);
        let (here, there) = (apply(&room, head), apply(&room, std::array::from_fn(|i| head[i] - by[i])));
        // About the room's own vertical: its floor stays where it is.
        let next = tidy(compose(&from.standing, &level(turn, here, there)));
        let had = self.walked.is_some();
        let stayed = self.walked.take().unwrap_or_else(|| Stayed { at: from.clone(), home: self.home.clone() });
        let far = |standing: &Matrix34| apart(at(standing), at(&stayed.at.standing));
        // (Back towards where they were is always a way to go.)
        if far(&next) > WALKS_AT_MOST && far(&next) > far(&from.standing) {
            self.walked = had.then_some(stayed);
            return Walked::Stood;
        }
        self.own.get_or_insert(from.standing);
        let to = stayed.at.placed(&next);
        // Where the drag is to put the room back to goes along: that is the drag's alone.
        let step = compose(&next, &room);
        if let (Some(home), Some(was)) = (&mut self.home, &stayed.home) {
            *home = was.placed(&tidy(compose(&step, &home.standing)));
        }
        play.write(&to);
        play.show();
        self.show_lately(to.standing, now);
        self.at = Some(to);
        self.walked = Some(stayed);
        Walked::Went
    }

    #[cfg(test)]
    pub fn walk(&mut self, play: &mut dyn PlaySpace, by: [f32; 3], now: Instant) -> Walked {
        self.go(play, by, 0.0, [0.0; 3], now)
    }

    /// The room where it would be had nobody walked, at once: a drag and a jump put right stay.
    pub fn walk_back(&mut self, play: &mut dyn PlaySpace, now: Instant) {
        let Some(stayed) = self.walked.take() else { return };
        self.drop_grab();
        self.pull = None;
        // Someone else's play space is there by now: it lacks the walk as it is.
        if self.follows && !self.shown.is_empty() && play.live_standing().is_some_and(|live| !self.near_shown(&live)) {
            self.forget();
            return;
        }
        self.home = self.home.take().map(|home| stayed.home.unwrap_or(home));
        if self.at.take().is_none() {
            return;
        }
        let at = stayed.at;
        // Something else of ours is under it: SteamVR goes from the one preview to the other.
        if self.home.is_some() || self.own.is_some_and(|own| !same_place(&own, &at.standing)) {
            play.write(&at);
            play.show();
            self.shown.clear();
            self.show_lately(at.standing, now);
            if self.home.is_none() {
                // A jump put right on the way: undone from here, the room is SteamVR's own again, without the walk.
                self.mend.put_back(&at.standing);
            }
            self.at = Some(at);
            return;
        }
        self.forget();
        // SteamVR's own setup, as nothing here was ever saved; and what another application showed over it, if that is what was there.
        play.hide();
        play.revert();
        if play.read().is_some_and(|saved| !same_place(&saved.standing, &at.standing)) {
            self.again = Some((now, at));
        }
    }

    /// What another application had shown before anyone walked, shown again a moment after ours was hidden: at once, SteamVR shows neither.
    pub fn show_again(&mut self, play: &mut dyn PlaySpace, now: Instant) {
        if self.again.as_ref().is_none_or(|(t, _)| now.saturating_duration_since(*t) < SHOWN_AGAIN) {
            return;
        }
        let Some((_, theirs)) = self.again.take() else { return };
        play.revert();
        // (Not over what it has shown by itself since.)
        if play.read().zip(play.live_standing()).is_some_and(|(saved, live)| same_place(&saved.standing, &live)) && !self.active() {
            play.write(&theirs);
            play.show();
        }
    }

    /// The room is moved by walking, or is about to be as it was.
    pub fn walks(&self) -> bool {
        self.walked.is_some() || self.again.is_some()
    }

    fn show_lately(&mut self, standing: Matrix34, now: Instant) {
        self.shown.push_back((now, standing));
        while self.shown.len() > 2 && self.shown.front().is_some_and(|(t, _)| now.saturating_duration_since(*t) > SHOWN_LATE) {
            self.shown.pop_front();
        }
    }

    /// Whether the room goes along with hands that pull.
    fn watch(&mut self, how: How, m: &Moment, live: &Matrix34, now: Instant) {
        if self.pull.as_ref().is_none_or(|p| p.grab.how != how) {
            let back = inverse(live);
            let from = Setup { standing: *live, seated: None, bounds: Vec::new() };
            let head = m.head.map_or([0.0; 3], |h| apply(&back, at(&h)));
            self.pull = Some(Pull { grab: Grab { how, from, hands: m.hands.map(|h| h.map(|h| compose(&back, &h))), head, moving: false }, far: None, settled: false });
            return;
        }
        let pull = self.pull.as_mut().expect("just made");
        if pull.settled {
            return;
        }
        if !same_place(live, &pull.grab.from.standing) {
            pull.settled = true;
            self.stuck = None;
            return;
        }
        if !pull.grab.goes(m.hands).is_some_and(|(_, metres, radians)| metres >= PULLED || radians >= PULLED_TURN) {
            pull.far = None;
        } else if now.saturating_duration_since(*pull.far.get_or_insert(now)) >= PULLED_FOR {
            pull.settled = true;
            let (home, is) = match &self.walked {
                Some(stayed) => (stayed.home.as_ref(), &stayed.at.standing),
                None => (self.home.as_ref(), live),
            };
            let edge = home.is_some_and(|home| apart(at(&home.standing), at(is)) > FURTHEST - 1.0);
            self.stuck = Some((if edge { Stuck::Far } else { Stuck::Refused }, now));
        }
    }

    /// The last pull moved nothing, and why.
    pub fn stuck(&self) -> Option<Stuck> {
        self.stuck.map(|(stuck, _)| stuck)
    }

    /// The same, while the headset is to say it.
    pub fn says(&self, now: Instant) -> Option<Stuck> {
        self.stuck.filter(|(_, at)| now.saturating_duration_since(*at) < SAID_FOR).map(|(stuck, _)| stuck)
    }

    /// Another application's play space is the one everyone sees.
    fn taken(&mut self, live: &Matrix34) -> bool {
        let Some(grab) = self.grab.as_ref().filter(|g| g.moving) else { return false };
        if self.shown.is_empty() || (same_place(live, &grab.from.standing) && !self.follows) {
            return false;
        }
        if self.near_shown(live) {
            self.follows = true;
            return false;
        }
        self.follows
    }

    /// What everyone sees is one of the places shown lately, or between two of them.
    fn near_shown(&self, live: &Matrix34) -> bool {
        self.shown.iter().any(|(_, s)| same_place(live, s))
            || self.shown.iter().zip(self.shown.iter().skip(1)).any(|((_, a), (_, b))| {
                let (a, b, l) = (at(a), at(b), at(live));
                apart(a, l) + apart(l, b) <= apart(a, b) + 0.03
            })
    }

    fn measure(&mut self, head: Option<Matrix34>) {
        let (Some(home), Some(at_now), Some(head)) = (&self.home, &self.at, head) else { return };
        // Where the headset is in the room everyone sees, and where it would be had nothing moved.
        let here = apply(&inverse(&at_now.standing), at(&head));
        let there = apply(&inverse(&home.standing), at(&head));
        let turn = compose(&inverse(&home.standing), &at_now.standing);
        self.moved = Some((apart(here, there), turn.m[0][2].atan2(turn.m[0][0]).to_degrees()));
    }

    /// The headset's own space jumped by `by` and the room was moved along ([`SpaceMend::jumped`]): whether it had to be. Where the
    /// drag is to put it back to goes along too.
    pub fn jumped(&mut self, play: &mut dyn PlaySpace, by: &Rigid, now: Instant) -> bool {
        let own = self.own.or_else(|| play.live_standing());
        let mended = self.mend.jumped(play, by, now);
        if mended {
            self.own = own;
            self.carry(&super::space_mend::matrix(by));
        }
        mended
    }

    /// The last of those corrections taken back.
    pub fn undo_jump(&mut self, play: &mut dyn PlaySpace) {
        match self.mend.undo(play, self.at.as_ref().map(|at| at.standing), self.own) {
            Some(by) => self.carry(&inverse(&by)),
            // Not read (the headset is asleep), or someone else's by now.
            None => return,
        }
        if self.home.is_none() && !self.mend.shows() && self.walked.is_none() {
            self.own = None;
        }
    }

    fn carry(&mut self, by: &Matrix34) {
        self.drop_grab();
        self.shown.clear();
        // The way walked turns with the space it was walked in: the room nobody walked in goes along as the one everyone sees does.
        let (stayed, before) = self.walked.as_mut().map_or((None, None), |stayed| (Some(&mut stayed.at), stayed.home.as_mut()));
        for setup in [self.home.as_mut(), self.at.as_mut(), stayed, before].into_iter().flatten() {
            setup.standing = compose(by, &setup.standing);
            setup.seated = setup.seated.map(|seated| compose(by, &seated));
        }
    }

    /// The room where it was before any drag, at once.
    pub fn put_back(&mut self, play: &mut dyn PlaySpace) {
        self.drop_grab();
        self.pull = None;
        self.stuck = None;
        let Some(home) = self.home.take() else { return };
        let (own, walked) = (self.own, self.walked.take());
        self.forget();
        self.mend.put_back(&home.standing);
        // The hands' part alone goes: whoever walked stays where they walked to.
        if let Some(stayed) = walked {
            self.own = own;
            self.walked = Some(Stayed { at: stayed.home.unwrap_or(stayed.at), home: None });
            play.write(&home);
            play.show();
            self.show_lately(home.standing, Instant::now());
            self.at = Some(home);
            return;
        }
        // With a jump put right under it that stays shown: SteamVR keeps a preview hidden that is shown again in the same moment
        // (sandbox turn of 2026-12-23), so it goes from one to the other.
        if own.is_some_and(|own| !same_place(&own, &home.standing)) {
            self.own = own;
            play.write(&home);
            play.show();
            return;
        }
        // SteamVR's own setup, as nothing here was ever saved; and what another application showed over it, if that is what was there.
        play.hide();
        play.revert();
        // (No setup to read is how it was: hiding ours is all there is to do.)
        if play.read().is_some_and(|saved| !same_place(&saved.standing, &home.standing)) {
            play.write(&home);
            play.show();
        }
    }

    fn forget(&mut self) {
        self.home = None;
        self.own = None;
        self.at = None;
        self.moved = None;
        self.walked = None;
        self.shown.clear();
    }

    /// A recenter, a room setup or another room: the person's new play space is the one to have.
    pub fn play_space_event(&mut self, play: &mut dyn PlaySpace, event: PlaySpaceEvent) {
        let theirs = match event {
            PlaySpaceEvent::StandingReset | PlaySpaceEvent::RoomSetupStarting | PlaySpaceEvent::SetupCommitted => true,
            PlaySpaceEvent::UniverseChanged { from, to } => from != to,
            PlaySpaceEvent::SeatedReset | PlaySpaceEvent::FlushCache => false,
        };
        if theirs {
            self.stuck = None;
        }
        if theirs && (self.home.is_some() || self.mend.active() || self.own.is_some()) {
            self.forget();
            self.drop_grab();
            play.hide();
        }
        if theirs {
            self.mend.forget();
        }
    }

    /// The overlay goes: nothing of the drag stays.
    pub fn end(&mut self, play: &mut dyn PlaySpace) {
        self.walk_back(play, Instant::now());
        self.put_back(play);
        if self.mend.active() || self.own.take().is_some() {
            self.mend.forget();
            play.hide();
        }
    }

    /// How far the room is from where it was, when that changed enough to be said again.
    pub fn moved_changed(&mut self) -> Option<Option<(f32, f32)>> {
        // Not while it is being pulled: a surface that shows it would be made again at every frame.
        if self.grab.as_ref().is_some_and(|g| g.moving) && self.said.is_some() {
            return None;
        }
        let now = self.moved.filter(|(m, d)| *m >= 0.05 || d.abs() >= 1.0).map(|(m, d)| ((m * 10.0).round() / 10.0, d.round()));
        // Dragged back by hand to where it was is still a play space of ours: Put back stays, saying nothing moved.
        let now = now.or(self.home.is_some().then_some((0.0, 0.0)));
        (self.said != Some(now)).then(|| {
            self.said = Some(now);
            now
        })
    }

    /// Something of it is in effect, or was asked for.
    pub fn active(&self) -> bool {
        self.home.is_some() || self.grab.is_some() || self.stuck.is_some() || self.walked.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_openvr::chaperone::Quad;

    /// SteamVR's chaperone as one application sees it, the headset still in the room.
    #[derive(Default)]
    struct Room {
        saved: Setup,
        working: Setup,
        preview: Option<Setup>,
        lost: bool,
        /// Never set up: SteamVR has no setup to give.
        bare: bool,
        /// SteamVR shows no preview.
        deaf: bool,
        /// Hidden in this turn: what is shown in the same one is not seen.
        hid: bool,
    }

    impl Room {
        fn new() -> Self {
            let mut saved = Setup { standing: level(0.4, [0.0; 3], [1.0, 0.2, -2.0]), seated: None, bounds: vec![Quad { corners: [[1.0, 0.0, 1.0], [1.0, 2.0, 1.0], [1.0, 2.0, -1.0], [1.0, 0.0, -1.0]] }] };
            saved.seated = Some(saved.standing);
            Self { working: saved.clone(), saved, ..Default::default() }
        }
        fn live(&self) -> &Setup {
            self.preview.as_ref().unwrap_or(&self.saved)
        }
        /// A wall's first corner in the raw space.
        fn wall(&self) -> [f32; 3] {
            apply(&self.live().standing, self.live().bounds[0].corners[0])
        }
    }

    impl PlaySpace for Room {
        fn revert(&mut self) {
            self.working = self.live().clone();
        }
        fn read(&mut self) -> Option<Setup> {
            (!self.bare || self.preview.is_some()).then(|| self.working.clone())
        }
        fn write(&mut self, setup: &Setup) {
            self.working = setup.clone();
        }
        fn show(&mut self) {
            if !self.deaf && !self.hid {
                self.preview = Some(self.working.clone());
            }
        }
        fn hide(&mut self) {
            self.preview = None;
            self.hid = true;
        }
        fn live_standing(&mut self) -> Option<Matrix34> {
            (!self.lost).then_some(self.live().standing)
        }
    }

    struct Person {
        room: Room,
        drag: SpaceDrag,
        now: Instant,
        m: Moment,
        twice: [Twice; 2],
        /// Pressed twice and held as people do; `m`'s own buttons are held at once.
        grips: [bool; 2],
    }

    impl Person {
        fn new() -> Self {
            let hand = |x: f32| Some(level(0.3, [0.0; 3], [x, 1.2, -0.4]));
            let m = Moment { on: true, blocked: [false; 2], buttons: Default::default(), hands: [hand(-0.3), hand(0.3)], head: Some(level(0.0, [0.0; 3], [0.0, 1.7, 0.0])) };
            Self { room: Room::new(), drag: SpaceDrag::default(), now: Instant::now(), m, twice: Default::default(), grips: [false; 2] }
        }
        fn turn(&mut self) -> bool {
            self.now += Duration::from_millis(11);
            self.room.hid = false;
            let mut m = self.m;
            for h in 0..2 {
                m.buttons[h].drag |= self.twice[h].step(self.grips[h], self.now);
            }
            self.drag.update(&mut self.room, &m, self.now)
        }
        fn turns(&mut self, n: usize) {
            (0..n).for_each(|_| {
                self.turn();
            });
        }
        fn twice(&mut self, h: usize) {
            for down in [true, false, true] {
                self.grips[h] = down;
                self.turns(6);
            }
        }
        fn pull(&mut self, h: usize, by: [f32; 3]) {
            for _ in 0..40 {
                let hand = self.m.hands[h].as_mut().unwrap();
                (0..3).for_each(|i| hand.m[i][3] += by[i] / 40.0);
                self.turn();
            }
        }
        /// Where a hand is in the world everyone sees.
        fn seen(&self, h: usize) -> [f32; 3] {
            apply(&inverse(&self.room.live().standing), at(&self.m.hands[h].unwrap()))
        }
    }

    #[test]
    fn the_point_held_stays_in_the_hand_and_the_walls_in_the_room() {
        let mut p = Person::new();
        p.twice(0);
        let (held, wall) = (p.seen(0), p.room.wall());
        p.pull(0, [0.5, 0.3, -0.2]);
        // All but the three centimetres it takes to begin, and never the height of a jump.
        assert!(apart(held, p.seen(0)) < 0.05, "{held:?} {:?}", p.seen(0));
        assert!(apart(wall, p.room.wall()) < 1e-3);
        assert!(apart(at(&p.room.saved.standing), at(&p.room.live().standing)) > 0.5);
        assert_eq!(p.room.saved, Room::new().saved, "nothing is ever saved");
        // Let go, it stays; grabbed again, it goes on from there.
        p.grips[0] = false;
        p.turns(40);
        let left = p.room.live().standing;
        p.pull(0, [0.4, 0.0, 0.0]);
        assert_eq!(left, p.room.live().standing);
        p.twice(0);
        let held = p.seen(0);
        p.pull(0, [0.0, -0.5, 0.0]);
        assert!(apart(held, p.seen(0)) < 0.05);
        assert_eq!(p.drag.moved_changed().map(|_| ()), Some(()));
    }

    /// The reads between two drawn frames: both presses in one slow frame count, and a late read does not make them slower.
    #[test]
    fn two_presses_count_however_late_they_are_read() {
        let t = Instant::now();
        let read = |state, ago: f32| Some(DigitalData { active: true, state, update_time: -ago, ..Default::default() });
        for (reads, held) in [
            (vec![(0, true, 0.0), (90, false, 0.0), (200, true, 0.0)], true),
            // 0.45 s apart, the second read 0.12 s late.
            (vec![(5, true, 0.005), (230, false, 0.0), (570, true, 0.12)], true),
            (vec![(0, true, 0.0), (300, false, 0.0), (700, true, 0.0)], false),
        ] {
            let mut twice = Twice::default();
            for (ms, state, ago) in reads {
                twice.read(read(state, ago), t + Duration::from_millis(ms));
            }
            assert_eq!(twice.held, held);
            twice.read(None, t + Duration::from_millis(900));
            assert!(!twice.held, "a hand no longer seen holds nothing");
        }
    }

    #[test]
    fn a_press_as_chosen_holds_at_once_or_the_second_time() {
        let t = Instant::now();
        let read = |state| Some(DigitalData { active: true, state, ..Default::default() });
        let held = |twice, reads: &[bool]| {
            let mut p = Pressed::default();
            reads.iter().enumerate().map(|(i, down)| { p.read(read(*down), twice, t + Duration::from_millis(100 * i as u64)); p.held() }).collect::<Vec<_>>()
        };
        assert_eq!(held(false, &[false, true, true, false]), [false, true, true, false]);
        assert_eq!(held(true, &[false, true, false, true, false]), [false, false, false, true, false]);
        // The press that chose the button moves nothing until it is let go.
        assert_eq!(held(false, &[true, true, false, true]), [false, false, false, true]);
    }

    #[test]
    fn a_single_press_and_a_still_double_press_move_nothing() {
        let mut p = Person::new();
        p.grips[0] = true;
        p.turns(4);
        p.pull(0, [0.5, 0.0, 0.0]);
        assert!(p.room.preview.is_none(), "a grip held as VRChat's own grab");
        p.grips[0] = false;
        p.turns(60);
        p.twice(0);
        p.turns(200);
        assert!(p.room.preview.is_none(), "nothing pulled");
    }

    /// VRChat holds an object while grip is held: keeping it, letting it go and taking it again never move the room, whatever the
    /// hand does meanwhile.
    #[test]
    fn a_grip_that_holds_an_object_never_drags() {
        let mut p = Person::new();
        for _ in 0..3 {
            // Held for most of a second, let go for a moment, taken again.
            p.grips[0] = true;
            p.turns(50);
            p.pull(0, [0.3, 0.2, 0.0]);
            p.grips[0] = false;
            p.turns(4);
        }
        p.grips[0] = true;
        p.pull(0, [0.3, 0.0, 0.3]);
        assert!(p.room.preview.is_none(), "nothing was moved");
    }

    #[test]
    fn both_hands_turn_the_room_about_them_and_never_tilt_it() {
        let mut p = Person::new();
        p.twice(0);
        p.twice(1);
        let (was, wall) = ([p.seen(0), p.seen(1)], p.room.wall());
        let start = p.m.hands.map(Option::unwrap);
        for i in 1..=60 {
            // As hands move, a little each frame: what it takes to begin is not followed.
            let gone = 0.1 * i as f32 / 60.0;
            let step = level(i as f32 * 0.02, [0.0, 0.0, -0.4], [gone, gone, -0.4]);
            p.m.hands = start.map(|h| Some(compose(&step, &h)));
            // The right hand a little higher than a level turn has it.
            p.m.hands[1].as_mut().unwrap().m[1][3] += 0.03 * i as f32 / 60.0;
            p.turn();
        }
        for (h, was) in was.into_iter().enumerate() {
            assert!(apart(was, p.seen(h)) < 0.08, "{was:?} {:?}", p.seen(h));
        }
        let up = [0, 1, 2].map(|r| p.room.live().standing.m[r][1]);
        assert!((up[1] - 1.0).abs() < 1e-5, "level: {up:?}");
        assert!(apart(wall, p.room.wall()) < 1e-3);
        p.grips = [false; 2];
        p.turn();
        let (_, degrees) = p.drag.moved_changed().unwrap().unwrap();
        assert!((degrees.abs() - 1.15f32.to_degrees()).abs() < 4.0, "{degrees}");
    }

    #[test]
    fn put_back_the_switch_and_the_end_all_bring_the_room_back() {
        for way in 0..3 {
            let mut p = Person::new();
            p.twice(0);
            p.pull(0, [0.5, 0.0, 0.0]);
            assert!(p.room.preview.is_some());
            match way {
                0 => p.drag.put_back(&mut p.room),
                1 => {
                    p.m.on = false;
                    p.turn();
                }
                _ => p.drag.end(&mut p.room),
            }
            assert_eq!(*p.room.live(), p.room.saved);
            // The hand that still holds takes nothing until it lets go.
            p.m.on = true;
            p.pull(0, [0.5, 0.0, 0.0]);
            assert_eq!(*p.room.live(), p.room.saved);
            assert_eq!(p.drag.moved_changed(), Some(None));
        }
    }

    #[test]
    fn a_recenter_keeps_the_persons_new_place() {
        let mut p = Person::new();
        p.twice(0);
        p.pull(0, [0.5, 0.0, 0.0]);
        p.room.saved.standing = level(1.0, [0.0; 3], [0.0; 3]);
        p.drag.play_space_event(&mut p.room, PlaySpaceEvent::StandingReset);
        assert_eq!(p.room.live().standing, p.room.saved.standing);
        p.turns(3);
        assert_eq!(p.room.live().standing, p.room.saved.standing);
    }

    #[test]
    fn another_applications_show_ends_the_grab_and_is_left_alone() {
        let mut p = Person::new();
        p.twice(0);
        p.pull(0, [0.5, 0.0, 0.0]);
        let theirs = Setup { standing: level(0.0, [0.0; 3], [4.0, 0.0, 4.0]), ..p.room.saved.clone() };
        p.room.preview = Some(theirs.clone());
        p.pull(0, [0.5, 0.0, 0.0]);
        assert_eq!(*p.room.live(), theirs);
    }

    #[test]
    fn a_lost_headset_or_hand_and_our_own_menus_let_go() {
        for way in 0..3 {
            let mut p = Person::new();
            p.twice(0);
            p.pull(0, [0.3, 0.0, 0.0]);
            let left = p.room.live().standing;
            match way {
                0 => p.room.lost = true,
                1 => p.m.blocked[0] = true,
                _ => p.m.hands[0] = None,
            }
            p.turns(3);
            p.room.lost = false;
            p.m.blocked[0] = false;
            p.m.hands[0] = Some(level(0.0, [0.0; 3], [3.0, 1.0, 3.0]));
            p.turns(3);
            assert!(apart(at(&left), at(&p.room.live().standing)) < 0.05, "no jump to where the hand came back ({way})");
        }
    }

    #[test]
    fn one_hand_bound_to_turn_turns_about_the_head() {
        let mut p = Person::new();
        let head = apply(&inverse(&p.room.live().standing), at(&p.m.head.unwrap()));
        p.m.buttons[1].turn = true;
        p.turn();
        let start = p.m.hands[1].unwrap();
        for i in 1..=50 {
            p.m.hands[1] = Some(compose(&level(i as f32 * 0.02, [0.3, 1.2, -0.4], [0.3, 1.2, -0.4]), &start));
            p.turn();
        }
        let after = apply(&inverse(&p.room.live().standing), at(&p.m.head.unwrap()));
        assert!(apart(head, after) < 1e-3, "{head:?} {after:?}");
        assert!((p.drag.moved.unwrap().1.abs() - (1.0f32 - TURNS_AT).to_degrees()).abs() < 3.0);
    }

    #[test]
    fn a_room_someone_else_put_back_has_nothing_left_to_put_back() {
        let mut p = Person::new();
        p.twice(0);
        p.pull(0, [0.5, 0.0, 0.0]);
        p.grips = [false; 2];
        p.room.preview = None;
        p.turns(200);
        assert_eq!(p.drag.moved_changed(), Some(None));
    }

    #[test]
    fn a_headset_without_a_room_drags_all_the_same() {
        let mut p = Person::new();
        p.room.bare = true;
        p.twice(0);
        let held = p.seen(0);
        p.pull(0, [0.5, 0.0, 0.0]);
        assert!(p.room.preview.is_some() && apart(held, p.seen(0)) < 0.05);
        assert_eq!(p.drag.stuck(), None);
        p.drag.put_back(&mut p.room);
        assert!(p.room.preview.is_none(), "nothing of it stays");
    }

    /// Pressed twice, held and pulled, and nothing moves: it is said, once per pull, until a pull moves the room.
    #[test]
    fn a_room_that_does_not_follow_is_said_so() {
        for both in [false, true] {
            let mut p = Person::new();
            p.room.deaf = true;
            p.twice(0);
            if both {
                p.twice(1);
            }
            p.turns(200);
            assert_eq!(p.drag.stuck(), None, "held still: nothing was asked");
            p.pull(0, [0.4, 0.0, 0.0]);
            p.turns(40);
            assert_eq!(p.drag.stuck(), Some(Stuck::Refused));
            assert_eq!(p.drag.says(p.now), Some(Stuck::Refused));
            p.turns(700);
            assert_eq!(p.drag.says(p.now), None, "the view is free again");
            assert_eq!(p.drag.stuck(), Some(Stuck::Refused), "the page still says it");
            // Set up: the next pull moves the room and nothing is left to say.
            p.grips = [false; 2];
            p.turns(40);
            p.room.deaf = false;
            p.twice(0);
            p.pull(0, [0.4, 0.0, 0.0]);
            assert_eq!(p.drag.stuck(), None);
        }
    }

    impl Person {
        /// So many steps of walking, `by` each (raw), a frame apart.
        fn walk(&mut self, by: [f32; 3], steps: usize) -> Walked {
            (0..steps).fold(Walked::Stood, |_, _| {
                self.turn();
                self.drag.walk(&mut self.room, by, self.now)
            })
        }
        fn walked_back(&mut self) {
            self.turn();
            self.room.hid = false;
            self.drag.walk_back(&mut self.room, self.now);
        }
        /// Where the headset is in the world everyone sees.
        fn head(&self) -> [f32; 3] {
            apply(&inverse(&self.room.live().standing), at(&self.m.head.unwrap()))
        }
    }

    /// Batch 1291: walked through SteamVR's space, the walls stay on the room's and nothing is saved; arriving, the room is exactly SteamVR's own.
    #[test]
    fn who_walked_is_back_where_they_were_and_nothing_is_saved() {
        for end in [false, true] {
            let mut p = Person::new();
            let (head, wall) = (p.head(), p.room.wall());
            assert_eq!(p.walk([0.05, 0.0, 0.0], 60), Walked::Went);
            assert!((apart(head, p.head()) - 3.0).abs() < 1e-2, "{head:?} {:?}", p.head());
            assert!(apart(wall, p.room.wall()) < 1e-2, "the walls stay in the room");
            assert_eq!(p.room.saved, Room::new().saved, "nothing is ever saved");
            assert_eq!(p.drag.moved_changed(), Some(None), "a walk is no drag to put back");
            // Stopped for a while, then on from there.
            p.turns(300);
            assert_eq!(p.walk([0.0, 0.0, -0.05], 20), Walked::Went);
            assert!((apart(head, p.head()) - 10f32.sqrt()).abs() < 1e-2);
            if end { p.drag.end(&mut p.room) } else { p.walked_back() }
            assert_eq!(*p.room.live(), p.room.saved);
            assert!(p.room.preview.is_none() && !p.drag.walks() && !p.drag.active());
        }
    }

    /// Dragged before, between and after walking: arriving takes the walking alone, "Put my space back" the dragging alone, in either order.
    #[test]
    fn a_walk_and_a_drag_are_put_back_each_on_its_own() {
        for walk_first in [false, true] {
            let mut p = Person::new();
            let head = p.head();
            let drag = |p: &mut Person| {
                p.twice(0);
                p.pull(0, [0.5, 0.0, 0.0]);
                p.grips = [false; 2];
                p.turns(40);
            };
            if !walk_first {
                drag(&mut p);
            }
            let dragged = p.head();
            p.walk([0.0, 0.0, -0.05], 40);
            let walked = p.head();
            if walk_first {
                drag(&mut p);
                p.drag.put_back(&mut p.room);
                assert!(apart(walked, p.head()) < 0.01, "still where they walked to: {walked:?} {:?}", p.head());
                p.walked_back();
            } else {
                p.walked_back();
                assert!(apart(dragged, p.head()) < 0.01, "the drag stays: {dragged:?} {:?}", p.head());
                assert!(matches!(p.drag.moved_changed(), Some(Some(_))), "and can be put back");
                p.turn();
                p.drag.put_back(&mut p.room);
            }
            assert!(apart(head, p.head()) < 1e-3 && p.room.preview.is_none(), "{:?}", p.head());
        }
    }

    /// The headset's space jumps after a walk: arriving still ends where the person belongs, and the jump stays put right.
    #[test]
    fn a_walk_through_a_jump_is_put_back_all_the_same() {
        let mut p = Person::new();
        let own = p.head();
        p.walk([0.05, 0.0, 0.0], 40);
        for _ in 0..200 {
            p.turn();
            p.drag.mend.look(&mut p.room, p.now);
        }
        let by = Rigid { q: orbiters_smooth::calibrate::exp([0.0, 0.9, 0.0]), t: [1.0, 0.0, -0.4] };
        p.m.head = p.m.head.map(|head| compose(&super::super::space_mend::matrix(&by), &head));
        assert!(p.drag.jumped(&mut p.room, &by, p.now));
        p.walked_back();
        assert!(apart(own, p.head()) < 0.01, "{own:?} {:?}", p.head());
        p.turn();
        p.drag.undo_jump(&mut p.room);
        assert!(p.room.preview.is_none(), "and nothing of ours is left");
    }

    /// Turned as well as walked, the hands' part and the walked part still go each on their own, and each exactly: the room as it was dragged
    /// when nobody had walked, and where they walked to when nobody had dragged.
    #[test]
    fn a_turn_and_a_drag_are_put_back_each_on_its_own() {
        for (drag_first, turned_by_hand) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut p = Person::new();
            let go = |p: &mut Person| {
                for _ in 0..45 {
                    p.turn();
                    let head = at(&p.m.head.unwrap());
                    assert_eq!(p.drag.go(&mut p.room, [0.04, 0.0, -0.03], 0.04, head, p.now), Walked::Went);
                }
            };
            let drag = |p: &mut Person| {
                p.twice(0);
                if turned_by_hand {
                    p.twice(1);
                    let across = p.m.hands[1].unwrap();
                    p.pull(1, [0.0, 0.0, 0.3]);
                    assert!(p.m.hands[1] != Some(across));
                } else {
                    p.pull(0, [0.5, 0.3, 0.0]);
                }
                p.grips = [false; 2];
                p.turns(40);
            };
            // The same drag where nobody walks is what is to be left once the walk is taken back.
            let mut still = Person::new();
            drag(&mut still);
            if drag_first {
                drag(&mut p);
                go(&mut p);
            } else {
                go(&mut p);
                drag(&mut p);
            }
            let wall = p.room.wall();
            assert!(apart(wall, still.room.wall()) < 0.02, "the walls stay in the room however one walks: {wall:?} {:?}", still.room.wall());
            p.walked_back();
            assert!(same_place(&p.room.live().standing, &still.room.live().standing), "{:?} {:?}", p.room.live().standing, still.room.live().standing);
            p.turn();
            p.drag.put_back(&mut p.room);
            assert!(p.room.preview.is_none() && *p.room.live() == p.room.saved);
            // And the drag alone, first.
            let mut p = Person::new();
            go(&mut p);
            let (walked, head) = (p.room.live().standing, p.head());
            drag(&mut p);
            p.drag.put_back(&mut p.room);
            assert!(same_place(&p.room.live().standing, &walked) && apart(p.head(), head) < 0.01);
            p.walked_back();
            assert!(p.room.preview.is_none() && *p.room.live() == p.room.saved && !p.drag.active());
        }
    }

    /// The headset's space jumps after a walk with turns in it: arriving, only the jump put right is left.
    #[test]
    fn a_turn_through_a_jump_is_put_back_all_the_same() {
        let mut p = Person::new();
        let own = p.head();
        for _ in 0..40 {
            p.turn();
            let head = at(&p.m.head.unwrap());
            p.drag.go(&mut p.room, [0.05, 0.0, 0.0], 0.05, head, p.now);
        }
        for _ in 0..200 {
            p.turn();
            p.drag.mend.look(&mut p.room, p.now);
        }
        let by = Rigid { q: orbiters_smooth::calibrate::exp([0.0, 0.9, 0.0]), t: [1.0, 0.0, -0.4] };
        p.m.head = p.m.head.map(|head| compose(&super::super::space_mend::matrix(&by), &head));
        assert!(p.drag.jumped(&mut p.room, &by, p.now));
        p.walked_back();
        assert!(apart(own, p.head()) < 0.01, "{own:?} {:?}", p.head());
        p.turn();
        p.drag.undo_jump(&mut p.room);
        assert!(p.room.preview.is_none(), "and nothing of ours is left");
    }

    /// OVR Advanced Settings shows its own play space while one walks: it is theirs from then on, and arriving leaves it alone.
    #[test]
    fn another_applications_space_ends_the_walk_and_is_left_alone() {
        let mut p = Person::new();
        p.walk([0.05, 0.0, 0.0], 60);
        let theirs = Setup { standing: level(0.0, [0.0; 3], [4.0, 0.0, 4.0]), ..p.room.saved.clone() };
        p.room.preview = Some(theirs.clone());
        assert_eq!(p.walk([0.05, 0.0, 0.0], 1), Walked::Taken);
        assert_eq!(*p.room.live(), theirs);
        assert!(!p.drag.walks());
        p.walked_back();
        assert_eq!(*p.room.live(), theirs);
        // Walked on from there, it is theirs that comes back.
        assert_eq!(p.walk([0.05, 0.0, 0.0], 30), Walked::Went);
        p.walked_back();
        p.turns(20);
        p.drag.show_again(&mut p.room, p.now);
        assert!(same_place(&p.room.live().standing, &theirs.standing) && !p.drag.walks());
        // Shown while nobody pushes the stick: not seen until arriving, and left alone then too.
        let mut p = Person::new();
        p.walk([0.05, 0.0, 0.0], 60);
        p.room.preview = Some(theirs.clone());
        p.walked_back();
        assert_eq!(*p.room.live(), theirs);
    }

    #[test]
    fn a_hand_that_holds_the_room_and_a_lost_headset_stop_the_walk() {
        let mut p = Person::new();
        p.twice(0);
        p.pull(0, [0.5, 0.0, 0.0]);
        assert_eq!(p.drag.walk(&mut p.room, [0.05, 0.0, 0.0], p.now), Walked::Stood);
        let mut p = Person::new();
        p.walk([0.05, 0.0, 0.0], 10);
        p.room.lost = true;
        let live = p.room.live().clone();
        assert_eq!(p.drag.walk(&mut p.room, [0.05, 0.0, 0.0], p.now), Walked::Stood);
        assert_eq!(*p.room.live(), live);
        assert_eq!(p.drag.walk(&mut p.room, [f32::NAN, 0.0, 0.0], p.now), Walked::Stood);
    }

    /// A jump while the room is dragged: the drag stays, and putting it back still ends where the person belongs.
    #[test]
    fn a_dragged_room_survives_a_jump_and_its_undo() {
        for undone_first in [false, true] {
            jump_while_dragged(undone_first);
        }
    }

    fn jump_while_dragged(undone_first: bool) {
        let mut p = Person::new();
        p.twice(0);
        p.pull(0, [0.5, 0.0, 0.0]);
        p.grips = [false; 2];
        for _ in 0..200 {
            p.turn();
            p.drag.mend.look(&mut p.room, p.now);
        }
        let head = p.m.head.unwrap();
        let seen = |p: &Person, head: &Matrix34| apply(&inverse(&p.room.live().standing), at(head));
        let (dragged, own) = (seen(&p, &head), apply(&inverse(&p.room.saved.standing), at(&head)));
        let by = Rigid { q: orbiters_smooth::calibrate::exp([0.0, 0.9, 0.0]), t: [1.0, 0.0, -0.4] };
        let jumped = compose(&super::super::space_mend::matrix(&by), &head);
        assert!(p.drag.jumped(&mut p.room, &by, p.now));
        assert!(apart(dragged, seen(&p, &jumped)) < 0.01);
        p.turn();
        if undone_first {
            p.drag.undo_jump(&mut p.room);
            assert!(p.room.preview.is_some(), "the drag stays");
            p.turn();
            p.drag.put_back(&mut p.room);
        } else {
            p.drag.put_back(&mut p.room);
            assert!(apart(own, seen(&p, &jumped)) < 0.01, "{own:?} {:?}", seen(&p, &jumped));
            p.turn();
            p.drag.undo_jump(&mut p.room);
        }
        assert!(p.room.preview.is_none(), "and nothing of ours is left");
    }

    /// Jumped, and back again: two corrections, each put over the other; the drag after them goes back to the last.
    #[test]
    fn a_drag_after_jumps_is_put_back_to_what_they_left() {
        let mut p = Person::new();
        let look = |p: &mut Person| (0..200).for_each(|_| {
            p.turn();
            p.drag.mend.look(&mut p.room, p.now);
        });
        look(&mut p);
        let by = Rigid { q: orbiters_smooth::calibrate::exp([0.0, 0.6, 0.0]), t: [0.6, 0.0, 0.0] };
        assert!(p.drag.jumped(&mut p.room, &by, p.now));
        look(&mut p);
        let mended = p.room.live().standing;
        p.twice(0);
        p.pull(0, [0.5, 0.0, 0.0]);
        p.grips = [false; 2];
        p.turns(4);
        assert!(!same_place(&mended, &p.room.live().standing));
        p.drag.put_back(&mut p.room);
        assert!(same_place(&mended, &p.room.live().standing));
        look(&mut p);
        assert!(p.drag.jumped(&mut p.room, &Rigid { t: [0.0, 0.0, 0.8], ..by }, p.now));
        p.turn();
        p.drag.undo_jump(&mut p.room);
        assert!(same_place(&mended, &p.room.live().standing), "the first correction stays");
        p.turn();
        p.drag.end(&mut p.room);
        assert!(p.room.preview.is_none());
    }

    #[test]
    fn nothing_is_said_of_a_drag_that_works_or_was_stopped() {
        let mut p = Person::new();
        p.twice(0);
        p.pull(0, [0.5, 0.0, 0.0]);
        p.turns(100);
        p.drag.put_back(&mut p.room);
        // The hand still holds and goes on: it was put back on purpose.
        p.pull(0, [0.5, 0.0, 0.0]);
        p.turns(100);
        assert_eq!(p.drag.stuck(), None);
    }

    #[test]
    fn it_never_goes_out_of_reach() {
        let mut p = Person::new();
        p.m.buttons[0].drag = true;
        p.turn();
        for _ in 0..20 {
            p.pull(0, [4.0, 0.0, 0.0]);
        }
        assert!(apart(at(&p.room.saved.standing), at(&p.room.live().standing)) <= FURTHEST);
        assert_eq!(p.drag.stuck(), Some(Stuck::Far), "said by the pull that got there");
        p.m.buttons[0].drag = false;
        p.turns(2);
        p.m.buttons[0].drag = true;
        p.turns(2);
        p.pull(0, [4.0, 0.0, 0.0]);
        p.turns(60);
        assert_eq!(p.drag.stuck(), Some(Stuck::Far));
    }
}
