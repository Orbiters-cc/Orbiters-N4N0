//! Which hand really holds VRChat's camera panel, and when to ask the worn avatar's marks where it sits on that hand (batch 1207, round 2).
//!
//! Round 1 of camera-follow found the copy wrong at a person's pace for two reasons that need no picture to see: a pass between hands decided
//! otherwise than VRChat decided it stayed wrong for minutes, and the grip of the panel on the hand was never measured (VRChat's world over the
//! room, which every correction needed, was learnt 0 times in 1517 held poses at 1-2 m/s). Two things here need no world at all:
//!
//! - **[`Holder`]: rotation agreement.** The angle VRChat's panel turned between two of its poses is the angle the hand holding it turned over
//!   the same interval, whatever VRChat's world, scale or the grip: R_panel = W·H·G, and the angle of (W·H₁·G)⁻¹(W·H₂·G) is the angle of
//!   H₁⁻¹H₂. So the hand whose turns agree with VRChat's is the one holding it, and a hand that turned while VRChat's panel did not is not
//!   holding it. The tilt of the panel against the vertical is the same with any yaw of VRChat's world: a tilt of VRChat's pose unlike the
//!   copy's says the grip is wrong ([`Holder::tilt_off`]).
//! - **[`Burst`]: N4N0's marks for a moment.** On every take, pass or correction the avatar is asked for its camera marks for a short burst, the
//!   keeper (`camera_reposition::Keeper`) measures the panel on the holding hand from them, and the copy's grip is set from that measure. The
//!   marks go off as soon as a measure confirmed the copy, or when the burst's time is over; while the copy stays unconfirmed they come back
//!   for another burst each time the holding hand rests, a few times at most.
//!
//! Nothing here moves the copy: the overlay does, from what [`Holder::check`] returns.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use orbiters_openvr::Matrix34;

use super::camera_reckon::{then, undone, Happened, OSC_POSE_LATE};

/// The span over which VRChat's turns and the hands' are compared.
pub const AGREE_WINDOW: Duration = Duration::from_millis(400);
/// Two of VRChat's poses at least this far apart make one compared turn (shorter: our turn's 11 ms in the hands' angle counts too much).
pub const AGREE_STEP: Duration = Duration::from_millis(80);
/// VRChat's panel turned at least this much in the window before anything is decided from its turns.
pub const AGREE_TURNED_DEG: f32 = 20.0;
/// A hand agrees when what its turns differ from VRChat's is at most this share of what VRChat's turned (plus [`AGREE_SLACK_DEG`] a pair) ...
pub const AGREE_SHARE: f32 = 0.2;
pub const AGREE_SLACK_DEG: f32 = 3.0;
/// ... and disagrees when it is over this share.
pub const DISAGREE_SHARE: f32 = 0.5;
/// A hand that turned this much in [`AGREE_WINDOW`] while VRChat's panel did not (nothing heard, or under [`STILL_PANEL_DEG`]) does not hold it.
pub const HAND_TURNED_DEG: f32 = 40.0;
pub const STILL_PANEL_DEG: f32 = 3.0;
/// After a correction, nothing more is decided for this long (the poses before it said what it corrected).
pub const AFTER_FIX: Duration = Duration::from_millis(600);
/// A press (taken or ignored) or a let-go of a hand this recent says where VRChat's grab of it was made.
pub const PRESS_RECENT: Duration = Duration::from_secs(3);
/// Tilt of VRChat's pose against the copy's above which the grip is taken to be wrong (the median of the last poses, the hands slow).
pub const TILT_OFF_DEG: f32 = 6.0;

/// How long the marks stay asked for after a take (or until a measure confirms the copy).
pub const BURST_FIRST: Duration = Duration::from_millis(3000);
/// How long they come back for when the holding hand rests and the copy is still not confirmed.
pub const BURST_AGAIN: Duration = Duration::from_millis(2000);
/// At least this long between two bursts.
pub const BURST_GAP: Duration = Duration::from_millis(1500);
/// Bursts at most for one reason to measure (a take, a pass, a correction).
pub const BURST_TRIES: u32 = 5;
/// The holding hand rests: within this long it moved at most [`REST_M`] and [`REST_DEG`].
pub const REST_FOR: Duration = Duration::from_millis(150);
pub const REST_M: f32 = 0.008;
pub const REST_DEG: f32 = 3.0;

fn angle_deg(a: &Matrix34, b: &Matrix34) -> f32 {
    let tr: f32 = (0..3).map(|c| (0..3).map(|i| a.m[i][c] * b.m[i][c]).sum::<f32>()).sum();
    ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
}

fn apart_m(a: &Matrix34, b: &Matrix34) -> f32 {
    (0..3).map(|i| (a.m[i][3] - b.m[i][3]).powi(2)).sum::<f32>().sqrt()
}

/// The room's up seen from a frame (yaw of VRChat's world leaves it as it is).
fn up_in(m: &Matrix34) -> [f32; 3] {
    [m.m[1][0], m.m[1][1], m.m[1][2]]
}

/// What a correction says: the copy is held by `hand` with the grip it had at a moment (the panel then, the hand then), or lies at `panel`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fix {
    Held { hand: usize, panel: Matrix34, hand_pose: Matrix34, why: &'static str },
    Lying { panel: Matrix34, why: &'static str },
}

#[derive(Clone, Copy, Debug)]
struct Turn {
    at: Instant,
    hands: [Option<Matrix34>; 2],
    copy: Option<Matrix34>,
    held: Option<usize>,
}

/// Who holds VRChat's panel, by the agreement of its turns with the hands' ([`Holder::check`]), and whether its tilt says the grip is wrong.
#[derive(Clone, Debug, Default)]
pub struct Holder {
    turns: VecDeque<Turn>,
    /// VRChat's poses, dated when its frame was (received less [`OSC_POSE_LATE`]); `level`: VRChat's Auto Level was on or not known.
    poses: VecDeque<(Instant, Matrix34, bool)>,
    /// The latest press of each hand that took the copy or was ignored, and the copy and that hand then.
    pressed: [Option<(Instant, Option<Matrix34>, Option<Matrix34>)>; 2],
    /// The latest let-go of each hand: the copy and that hand then.
    let_go: [Option<(Instant, Matrix34, Matrix34)>; 2],
    /// Where the copy was just before the current hold began, and the hand it passed from (if it did).
    hold_began: Option<(Instant, Option<Matrix34>, Option<usize>)>,
    /// VRChat's turns agreed with a hand's at least once since the camera opened: its poses come while the panel moves.
    pub heard_held: bool,
    last_fix: Option<Instant>,
    /// Corrections since the camera opened.
    pub fixes: u32,
}

impl Holder {
    /// The camera closed or opened: nothing of before counts.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// One overlay turn after the copy's step: the hands, the copy, who holds it, and what the step did.
    pub fn turn(&mut self, now: Instant, hands: [Option<Matrix34>; 2], copy: Option<Matrix34>, held: Option<usize>, happened: &Happened) {
        let before = self.turns.back().copied();
        for h in [happened.taken, happened.ignored].into_iter().flatten() {
            if h < 2 {
                self.pressed[h] = Some((now, before.and_then(|b| b.copy), hands[h]));
            }
        }
        if let Some(h) = happened.let_go.filter(|&h| h < 2) {
            if let (Some(b), Some(hand)) = (before, before.and_then(|b| b.hands[h])) {
                if let Some(copy) = b.copy {
                    self.let_go[h] = Some((now, copy, hand));
                }
            }
        }
        if happened.taken.is_some() {
            self.hold_began = Some((now, before.and_then(|b| b.copy), happened.passed_from));
        }
        if happened.let_go.is_some() && held.is_none() {
            self.hold_began = None;
        }
        if happened.closed {
            self.clear();
            return;
        }
        self.turns.push_back(Turn { at: now, hands, copy, held });
        while self.turns.front().is_some_and(|t| now.saturating_duration_since(t.at) > Duration::from_millis(1500)) {
            self.turns.pop_front();
        }
    }

    /// A pose VRChat sent of its panel, `received` when it came.
    pub fn heard(&mut self, received: Instant, pose: Matrix34, level: bool) {
        let at = received.checked_sub(OSC_POSE_LATE).unwrap_or(received);
        self.poses.push_back((at, pose, level));
        while self.poses.front().is_some_and(|(t, ..)| at.saturating_duration_since(*t) > Duration::from_millis(1500)) {
            self.poses.pop_front();
        }
    }

    /// Our turn nearest `at`.
    fn turn_at(&self, at: Instant) -> Option<&Turn> {
        self.turns.iter().min_by_key(|t| if t.at > at { t.at - at } else { at - t.at }).filter(|t| (if t.at > at { t.at - at } else { at - t.at }) <= Duration::from_millis(25))
    }

    /// How far each hand turned between two instants (none: not tracked then).
    fn hand_turned(&self, a: Instant, b: Instant, h: usize) -> Option<f32> {
        Some(angle_deg(&self.turn_at(a)?.hands[h]?, &self.turn_at(b)?.hands[h]?))
    }

    /// How much hand `h` turned along the last `over` (summed over 50 ms pieces, so a turn there and back counts).
    fn hand_turned_along(&self, now: Instant, over: Duration, h: usize) -> f32 {
        let mut sum = 0.0;
        let mut last: Option<(Instant, Matrix34)> = None;
        for t in self.turns.iter().filter(|t| now.saturating_duration_since(t.at) <= over) {
            let Some(hand) = t.hands[h] else { continue };
            match last {
                Some((at, pose)) if t.at.saturating_duration_since(at) >= Duration::from_millis(50) => {
                    sum += angle_deg(&pose, &hand);
                    last = Some((t.at, hand));
                }
                None => last = Some((t.at, hand)),
                _ => {}
            }
        }
        if let (Some((_, pose)), Some(end)) = (last, self.turns.back().and_then(|t| t.hands[h])) {
            sum += angle_deg(&pose, &end);
        }
        sum
    }

    /// The holding hand rests: over [`REST_FOR`] it moved at most [`REST_M`] and [`REST_DEG`].
    pub fn rests(&self, now: Instant, h: usize) -> bool {
        let Some(end) = self.turns.back().and_then(|t| t.hands[h]) else { return false };
        let within: Vec<_> = self.turns.iter().filter(|t| now.saturating_duration_since(t.at) <= REST_FOR).collect();
        let spans = within.first().is_some_and(|t| now.saturating_duration_since(t.at) + Duration::from_millis(25) >= REST_FOR);
        spans && within.iter().all(|t| t.hands[h].is_some_and(|p| apart_m(&p, &end) <= REST_M && angle_deg(&p, &end) <= REST_DEG))
    }

    /// The grip a correction to `hand` gives: as VRChat made it, at that hand's latest let-go or press if recent, else as the copy and hand are now.
    fn grip_of(&self, now: Instant, hand: usize) -> Option<(Matrix34, Matrix34, &'static str)> {
        let recent = |t: Instant| now.saturating_duration_since(t) <= PRESS_RECENT;
        let let_go = self.let_go[hand].filter(|(t, ..)| recent(*t));
        let pressed = self.pressed[hand].filter(|(t, ..)| recent(*t));
        match (let_go, pressed) {
            (Some((tl, copy, pose)), p) if p.is_none_or(|(tp, ..)| tl >= tp) => Some((copy, pose, "its let-go was not VRChat's")),
            (_, Some((_, Some(copy), Some(pose)))) => Some((copy, pose, "its press took it in VRChat")),
            _ => {
                let now_turn = self.turns.back()?;
                Some((now_turn.copy?, now_turn.hands[hand]?, "no press seen: the grip as it is now"))
            }
        }
    }

    /// Whether the copy is held by the wrong hand (or held while VRChat's panel lies), and what to put instead. At most one in [`AFTER_FIX`].
    /// `moving`: VRChat's world may be moving under the room (the sticks: its turns are then not the hand's).
    pub fn check(&mut self, now: Instant, moving: bool) -> Option<Fix> {
        if moving || self.last_fix.is_some_and(|t| now.saturating_duration_since(t) < AFTER_FIX) {
            return None;
        }
        let held = self.turns.back()?.held;
        let since = self.last_fix.map_or(now.checked_sub(AGREE_WINDOW)?, |f| f.max(now.checked_sub(AGREE_WINDOW).unwrap_or(f)));
        let poses: Vec<_> = self.poses.iter().filter(|(t, ..)| *t >= since).copied().collect();
        // VRChat's turns against each hand's.
        let mut turned = 0.0;
        let mut off = [0.0f32; 2];
        let mut tracked = [true; 2];
        let mut pairs = 0;
        let mut i = 0;
        while i < poses.len() {
            let Some(j) = (i + 1..poses.len()).find(|&j| poses[j].0.saturating_duration_since(poses[i].0) >= AGREE_STEP) else { break };
            let v = angle_deg(&poses[i].1, &poses[j].1);
            turned += v;
            pairs += 1;
            for h in 0..2 {
                match self.hand_turned(poses[i].0, poses[j].0, h) {
                    Some(a) => off[h] += (a - v).abs(),
                    None => tracked[h] = false,
                }
            }
            i = j;
        }
        if turned >= AGREE_TURNED_DEG && pairs >= 2 {
            let slack = AGREE_SLACK_DEG * pairs as f32;
            let agrees = |h: usize| tracked[h] && off[h] <= AGREE_SHARE * turned + slack;
            let disagrees = |h: usize| !tracked[h] || off[h] > DISAGREE_SHARE * turned + slack;
            for h in 0..2 {
                if agrees(h) && disagrees(1 - h) {
                    self.heard_held = true;
                    if held == Some(h) {
                        return None;
                    }
                    let (panel, hand_pose, why) = self.grip_of(now, h)?;
                    self.fixed(now);
                    return Some(Fix::Held { hand: h, panel, hand_pose, why });
                }
            }
            return None;
        }
        // Held by a hand that turned while VRChat's panel stayed (nothing heard, or not turning): it is not in that hand.
        let h = held?;
        if !self.heard_held {
            return None;
        }
        let (began, copy_before, passed_from) = self.hold_began?;
        if now.saturating_duration_since(began) < AGREE_WINDOW || self.hand_turned_along(now, AGREE_WINDOW, h) < HAND_TURNED_DEG || turned > STILL_PANEL_DEG {
            return None;
        }
        // The other hand still holds it (a pass VRChat did not make) when it passed from it and that hand is as still as the panel.
        if let Some(o) = passed_from.filter(|&o| o != h && o < 2) {
            if self.hand_turned_along(now, AGREE_WINDOW, o) <= STILL_PANEL_DEG {
                if let (Some(copy), Some(pose)) = (copy_before, self.turn_at(began).and_then(|t| t.hands[o])) {
                    self.fixed(now);
                    return Some(Fix::Held { hand: o, panel: copy, hand_pose: pose, why: "the pass was not VRChat's" });
                }
            }
            return None;
        }
        let panel = copy_before?;
        self.fixed(now);
        Some(Fix::Lying { panel, why: "the take was not VRChat's" })
    }

    fn fixed(&mut self, now: Instant) {
        self.last_fix = Some(now);
        self.fixes += 1;
        self.poses.retain(|(t, ..)| *t >= now);
    }

    /// VRChat's panel is tilted otherwise than the copy (the median over its last five unlevelled poses, the hands slow then): the grip is wrong.
    /// The angle, when it is over [`TILT_OFF_DEG`].
    pub fn tilt_off(&self, now: Instant) -> Option<f32> {
        let mut offs: Vec<f32> = Vec::new();
        for (at, pose, level) in self.poses.iter().rev().take(5) {
            if *level || now.saturating_duration_since(*at) > Duration::from_secs(1) {
                return None;
            }
            let turn = self.turn_at(*at)?;
            let copy = turn.copy?;
            let slow = turn.held.and_then(|h| Some((self.hand_turned(at.checked_sub(Duration::from_millis(50))?, *at, h)?, h))).is_none_or(|(deg, _)| deg <= 4.5);
            if !slow {
                return None;
            }
            let (a, b) = (up_in(pose), up_in(&copy));
            let cos = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
            offs.push(cos.acos().to_degrees());
        }
        if offs.len() < 5 {
            return None;
        }
        offs.sort_by(f32::total_cmp);
        Some(offs[2]).filter(|d| *d > TILT_OFF_DEG)
    }
}

/// Where a correction puts the copy now, in the room: held by a hand with the grip it gives (that hand's pose now), or lying.
pub fn fixed_room(fix: &Fix, hands: [Option<Matrix34>; 2]) -> Option<(Option<usize>, Matrix34, Option<Matrix34>)> {
    match *fix {
        Fix::Held { hand, panel, hand_pose, .. } => {
            let now = hands[hand]?;
            Some((Some(hand), then(&now, &then(&undone(&hand_pose), &panel)), Some(now)))
        }
        Fix::Lying { panel, .. } => Some((None, panel, None)),
    }
}

/// When the avatar's camera marks are asked for so the keeper measures the panel on the holding hand ([`Burst::turn`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Burst {
    /// A measure is due since (a take, a pass, a correction), and why.
    due: Option<(Instant, &'static str)>,
    /// The marks asked for since, until.
    on: Option<(Instant, Instant)>,
    off_since: Option<Instant>,
    tries: u32,
    /// Bursts asked for since the camera opened, and how many ended confirmed.
    pub bursts: u32,
    pub confirmed: u32,
}

/// What a burst's turn did, for the logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurstSaid {
    Started(u32),
    Confirmed(Duration),
    TimedOut(u32),
    GaveUp,
}

impl Burst {
    /// A measure is due (`why`): the marks come at once.
    pub fn due(&mut self, now: Instant, why: &'static str) {
        self.due = Some((now, why));
        self.tries = 0;
        self.off_since = None;
        self.on = None;
    }

    /// Nothing more to measure (let go, closed).
    pub fn cancel(&mut self) {
        self.due = None;
        self.on = None;
    }

    pub fn why(&self) -> Option<&'static str> {
        self.due.map(|(_, why)| why)
    }

    /// Whether the marks are asked for this turn. `confirmed`: when the keeper last found the copy on VRChat's panel; `rests`: the holding
    /// hand rests now.
    pub fn turn(&mut self, now: Instant, confirmed: Option<Instant>, rests: bool) -> (bool, Option<BurstSaid>) {
        let Some((since, _)) = self.due else { return (false, None) };
        if confirmed.is_some_and(|c| c > since) {
            self.due = None;
            self.on = None;
            self.confirmed += 1;
            return (false, Some(BurstSaid::Confirmed(now.saturating_duration_since(since))));
        }
        if let Some((_, until)) = self.on {
            if now < until {
                return (true, None);
            }
            self.on = None;
            self.off_since = Some(now);
            if self.tries >= BURST_TRIES {
                self.due = None;
                return (false, Some(BurstSaid::GaveUp));
            }
            return (false, Some(BurstSaid::TimedOut(self.tries)));
        }
        let first = self.tries == 0;
        let gap_over = self.off_since.is_none_or(|t| now.saturating_duration_since(t) >= BURST_GAP);
        if first || (gap_over && rests) {
            self.tries += 1;
            self.bursts += 1;
            self.on = Some((now, now + if first { BURST_FIRST } else { BURST_AGAIN }));
            return (true, Some(BurstSaid::Started(self.tries)));
        }
        (false, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rot_y(deg: f32, at: [f32; 3]) -> Matrix34 {
        let (s, c) = deg.to_radians().sin_cos();
        Matrix34 { m: [[c, 0.0, s, at[0]], [0.0, 1.0, 0.0, at[1]], [-s, 0.0, c, at[2]]] }
    }

    fn rot_x(deg: f32, at: [f32; 3]) -> Matrix34 {
        let (s, c) = deg.to_radians().sin_cos();
        Matrix34 { m: [[1.0, 0.0, 0.0, at[0]], [0.0, c, -s, at[1]], [0.0, s, c, at[2]]] }
    }

    /// A grip with some turn in it, and VRChat's world turned and moved against the room.
    fn grip() -> Matrix34 {
        then(&rot_x(25.0, [0.02, 0.05, -0.08]), &rot_y(-15.0, [0.0; 3]))
    }

    fn world() -> Matrix34 {
        rot_y(70.0, [3.0, 0.2, -5.0])
    }

    /// Hands at a person's pace: the right one turning 300°/s about a tilted axis and moving, the left one still; VRChat's panel in the right
    /// hand. `copy_held`: who holds our copy. Returns the corrections asked for.
    fn run(vrchat_in: Option<usize>, mut copy_held: Option<usize>, seconds: f32, poses: bool) -> Vec<Fix> {
        let mut holder = Holder { heard_held: true, ..Default::default() };
        let start = Instant::now();
        let left = rot_y(10.0, [-0.3, 1.1, -0.3]);
        let lying = rot_y(30.0, [0.0, 1.0, -0.5]);
        // Our copy was put down where it lay when the hold began.
        holder.turn(start, [Some(left), Some(rot_y(0.0, [0.3, 1.1, -0.3]))], Some(lying), None, &Happened::default());
        let taken = Happened { taken: copy_held, ..Default::default() };
        let none = Happened::default();
        let mut fixes = Vec::new();
        let frames = (seconds / 0.011) as usize;
        for k in 1..frames {
            let now = start + Duration::from_millis(11 * k as u64);
            let t = k as f32 * 0.011;
            let right = then(&rot_y(300.0 * t, [0.3 + 0.2 * (3.0 * t).sin(), 1.1, -0.3]), &rot_x(40.0 * (2.0 * t).sin(), [0.0; 3]));
            let hands = [Some(left), Some(right)];
            let copy = match copy_held { Some(h) => then(&hands[h].unwrap(), &grip()), None => lying };
            holder.turn(now, hands, Some(copy), copy_held, if k == 1 { &taken } else { &none });
            // VRChat's frame of this turn arrives OSC_POSE_LATE later; one in two of its frames (as our turns read the latest only).
            if poses && k % 2 == 0 {
                let panel = match vrchat_in { Some(h) => then(&hands[h].unwrap(), &grip()), None => lying };
                holder.heard(now + OSC_POSE_LATE, then(&world(), &panel), false);
            }
            if let Some(fix) = holder.check(now, false) {
                // As the overlay does: the copy put where the correction says.
                copy_held = match fix { Fix::Held { hand, .. } => Some(hand), Fix::Lying { .. } => None };
                fixes.push(fix);
            }
        }
        fixes
    }

    #[test]
    fn the_hand_that_holds_it_agrees_and_nothing_is_corrected() {
        assert!(run(Some(1), Some(1), 2.0, true).is_empty());
    }

    #[test]
    fn a_pass_vrchat_made_and_we_missed_is_corrected_to_the_turning_hand() {
        let fixes = run(Some(1), Some(0), 2.0, true);
        assert!(matches!(fixes.first(), Some(Fix::Held { hand: 1, .. })), "{fixes:?}");
        assert_eq!(fixes.len(), 1, "one correction, then the copy agrees: {fixes:?}");
    }

    #[test]
    fn a_let_go_vrchat_did_not_make_is_corrected_back_to_the_hand() {
        let fixes = run(Some(1), None, 2.0, true);
        assert!(matches!(fixes.first(), Some(Fix::Held { hand: 1, .. })), "{fixes:?}");
    }

    #[test]
    fn a_take_vrchat_ignored_puts_it_back_where_it_lay() {
        // VRChat's panel lies (it sends nothing new), our copy turns with the right hand.
        let fixes = run(None, Some(1), 2.0, false);
        match fixes.first() {
            Some(Fix::Lying { panel, .. }) => assert!(apart_m(panel, &rot_y(30.0, [0.0, 1.0, -0.5])) < 1e-4),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn without_osc_ever_heard_a_silent_panel_proves_nothing() {
        let mut holder = Holder::default();
        let start = Instant::now();
        holder.turn(start, [None, Some(rot_y(0.0, [0.0; 3]))], Some(rot_y(0.0, [0.0; 3])), None, &Happened::default());
        holder.turn(start + Duration::from_millis(11), [None, Some(rot_y(0.0, [0.0; 3]))], Some(rot_y(0.0, [0.0; 3])), Some(1), &Happened { taken: Some(1), ..Default::default() });
        for k in 2..200u64 {
            let now = start + Duration::from_millis(11 * k);
            let hand = rot_y(300.0 * k as f32 * 0.011, [0.0; 3]);
            holder.turn(now, [None, Some(hand)], Some(hand), Some(1), &Happened::default());
            assert_eq!(holder.check(now, false), None);
        }
    }

    #[test]
    fn the_sticks_turning_vrchats_world_decide_nothing() {
        let mut holder = Holder { heard_held: true, ..Default::default() };
        let start = Instant::now();
        for k in 0..200u64 {
            let now = start + Duration::from_millis(11 * k);
            let hand = rot_y(0.0, [0.3, 1.1, -0.3]);
            holder.turn(now, [None, Some(hand)], Some(then(&hand, &grip())), Some(1), &Happened::default());
            // The world turns 200°/s under a still hand.
            holder.heard(now + OSC_POSE_LATE, then(&rot_y(200.0 * k as f32 * 0.011, [0.0; 3]), &then(&hand, &grip())), false);
            assert_eq!(holder.check(now, true), None);
        }
    }

    #[test]
    fn a_correction_carries_the_grip_from_the_press() {
        let mut holder = Holder::default();
        let start = Instant::now();
        let hand_then = rot_y(20.0, [0.1, 1.0, -0.2]);
        let panel_then = rot_y(5.0, [0.12, 1.05, -0.3]);
        holder.turn(start, [None, Some(hand_then)], Some(panel_then), None, &Happened::default());
        holder.turn(start + Duration::from_millis(11), [None, Some(hand_then)], Some(panel_then), None, &Happened { ignored: Some(1), ..Default::default() });
        let (panel, pose, _) = holder.grip_of(start + Duration::from_millis(20), 1).unwrap();
        let hand_now = rot_y(80.0, [0.5, 1.2, -0.1]);
        let fix = Fix::Held { hand: 1, panel, hand_pose: pose, why: "" };
        let (held, room, _) = fixed_room(&fix, [None, Some(hand_now)]).unwrap();
        assert_eq!(held, Some(1));
        let expected = then(&hand_now, &then(&undone(&hand_then), &panel_then));
        assert!(apart_m(&room, &expected) < 1e-5 && angle_deg(&room, &expected) < 0.01);
    }

    #[test]
    fn a_tilt_unlike_vrchats_says_the_grip_is_wrong_whatever_its_world_yaw() {
        let mut holder = Holder::default();
        let start = Instant::now();
        let hand = rot_y(0.0, [0.3, 1.1, -0.3]);
        for k in 0..20u64 {
            let now = start + Duration::from_millis(11 * k);
            holder.turn(now, [None, Some(hand)], Some(then(&hand, &grip())), Some(1), &Happened::default());
            // VRChat's panel: the same grip, its world turned 70°: no tilt between them.
            holder.heard(now + OSC_POSE_LATE, then(&world(), &then(&hand, &grip())), false);
        }
        let now = start + Duration::from_millis(220);
        assert_eq!(holder.tilt_off(now), None);
        let tilted = then(&grip(), &rot_x(12.0, [0.0; 3]));
        for k in 20..40u64 {
            let now = start + Duration::from_millis(11 * k);
            holder.turn(now, [None, Some(hand)], Some(then(&hand, &grip())), Some(1), &Happened::default());
            holder.heard(now + OSC_POSE_LATE, then(&world(), &then(&hand, &tilted)), false);
        }
        let off = holder.tilt_off(start + Duration::from_millis(440)).expect("tilt seen");
        assert!((off - 12.0).abs() < 3.0, "{off}");
    }

    #[test]
    fn a_burst_ends_at_the_first_confirmation_and_comes_back_only_at_rest() {
        let mut burst = Burst::default();
        let t0 = Instant::now();
        burst.due(t0, "taken");
        assert_eq!(burst.turn(t0, None, false), (true, Some(BurstSaid::Started(1))));
        assert_eq!(burst.turn(t0 + Duration::from_millis(500), None, false), (true, None));
        // Over without a measure: off, then not again while the hand moves.
        assert_eq!(burst.turn(t0 + BURST_FIRST, None, false).1, Some(BurstSaid::TimedOut(1)));
        let later = t0 + BURST_FIRST + BURST_GAP + Duration::from_millis(100);
        assert_eq!(burst.turn(later, None, false), (false, None));
        assert_eq!(burst.turn(later, None, true), (true, Some(BurstSaid::Started(2))));
        // A confirmation from before the take does not count; one after it ends the burst.
        assert_eq!(burst.turn(later + Duration::from_millis(10), Some(t0 - Duration::from_millis(1)), true), (true, None));
        let (on, said) = burst.turn(later + Duration::from_millis(20), Some(later), true);
        assert!(!on && matches!(said, Some(BurstSaid::Confirmed(_))));
        assert_eq!(burst.turn(later + Duration::from_secs(5), None, true), (false, None));
    }

    #[test]
    fn a_burst_gives_up_after_its_tries() {
        let mut burst = Burst::default();
        let mut now = Instant::now();
        burst.due(now, "taken");
        let mut started = 0;
        for _ in 0..2000 {
            now += Duration::from_millis(11);
            if let (_, Some(BurstSaid::Started(_))) = burst.turn(now, None, true) {
                started += 1;
            }
        }
        assert_eq!(started, BURST_TRIES);
        assert_eq!(burst.why(), None);
    }

    #[test]
    fn rest_needs_the_whole_span_still() {
        let mut holder = Holder::default();
        let t0 = Instant::now();
        for k in 0..30u64 {
            let x = if k < 10 { k as f32 * 0.01 } else { 0.1 };
            holder.turn(t0 + Duration::from_millis(11 * k), [None, Some(rot_y(0.0, [x, 1.0, 0.0]))], None, Some(1), &Happened::default());
            let now = t0 + Duration::from_millis(11 * k);
            let rests = holder.rests(now, 1);
            assert_eq!(rests, k >= 9 + 14, "k {k}");
        }
    }
}
