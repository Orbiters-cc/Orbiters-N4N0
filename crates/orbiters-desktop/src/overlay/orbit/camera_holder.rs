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
//! - **[`Burst`]: N4N0's marks for a moment.** On every take, pass, correction or tilt the overlay asks Reposition for a silent measure
//!   (`OrbitVr::ask_camera_measure`: the avatar's marks flash for 0.1-0.9 s, nothing of ours shows), whose pictures are dated by SteamVR's
//!   frame clock with the hands' poses at that moment, so a moving hand is measured too. The panel in the holding hand at that moment is the
//!   grip, set on the copy at once. A miss asks again at once; a burst not applied within its time comes back after a gap, a few times.
//!
//! Nothing here moves the copy: the overlay does, from what [`Holder::check`] returns.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use orbiters_openvr::Matrix34;

use super::camera_reckon::{then, undone, Happened, GRAB_POINT, GRAB_REACH_M, OSC_POSE_LATE};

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
/// The farthest VRChat's panel can be from the hand that took it: its grab reach, beyond its pickup box's half diagonal (`GRAB_BOX`,
/// 0.17 m), from the grab point (0.085 m from the controller).
pub const GRIP_AT_MOST_M: f32 = GRAB_REACH_M + 0.17 + 0.085;
/// Tilt of VRChat's pose against the copy's above which the grip is taken to be wrong (the median of the last poses, the hands slow).
pub const TILT_OFF_DEG: f32 = 6.0;

/// How long a burst waits for a measure to be applied after a take (re-asking after each miss); a measure takes 0.9 s at most.
pub const BURST_FIRST: Duration = Duration::from_millis(2000);
/// How long a burst asked again waits.
pub const BURST_AGAIN: Duration = Duration::from_millis(1500);
/// A burst whose measure missed (or was left aside) asks again at most this often.
pub const BURST_ASK_AGAIN: Duration = Duration::from_millis(250);
pub const LAG_OBSERVATION: &str = "VRChat's lag"; // i18n: not shown (diagnostics)
/// At least this long between two bursts.
pub const BURST_GAP: Duration = Duration::from_millis(1500);
/// Bursts at most for one reason to measure (a take, a pass, a correction).
pub const BURST_TRIES: u32 = 5;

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
    /// VRChat's grips as `vrchat_grip` reads them: VRChat holds the panel in a hand only while its grip is down.
    grips: [bool; 2],
    copy: Option<Matrix34>,
    held: Option<usize>,
}

/// A pose of VRChat's, dated when its frame was (received less [`OSC_POSE_LATE`]), with its camera's Auto Level and Smooth Movement as
/// last said (none: not known).
#[derive(Clone, Copy, Debug)]
struct Heard {
    at: Instant,
    pose: Matrix34,
    level: Option<bool>,
    smooth: Option<bool>,
}

impl Heard {
    /// Its turn is the panel's: Auto Level off (it levels the pose's turn, never the panel's) and known off.
    fn turns_true(&self) -> bool {
        self.level == Some(false)
    }

    /// Its turn is the panel's now, not eased behind it (Smooth Movement known off too).
    fn exact(&self) -> bool {
        self.level == Some(false) && self.smooth == Some(false)
    }
}

/// The current hold: when it began, the copy just before, the hand it passed from and that hand then (if it did).
#[derive(Clone, Copy, Debug)]
struct Began {
    at: Instant,
    copy_before: Option<Matrix34>,
    passed_from: Option<usize>,
    from_hand: Option<Matrix34>,
}

/// A grip press: when, and the copy and that hand at the turn before it.
type Press = (Instant, Option<Matrix34>, Option<Matrix34>);

/// Who holds VRChat's panel, by the agreement of its turns with the hands' ([`Holder::check`]), and whether its tilt says the grip is wrong.
#[derive(Clone, Debug, Default)]
pub struct Holder {
    turns: VecDeque<Turn>,
    poses: VecDeque<Heard>,
    /// VRChat's turns agreed with the holding hand's during this hold ([`Holder::check`]).
    hold_agreed: bool,
    /// The latest press of each hand's grip (whatever our rules decided of it), and the copy and that hand at the turn before it.
    pressed: [Option<Press>; 2],
    /// The latest let-go of each hand: the copy and that hand at the turn before it.
    let_go: [Option<(Instant, Matrix34, Matrix34)>; 2],
    hold_began: Option<Began>,
    /// The switches of VRChat's camera as last heard with a pose.
    last_switches: (Option<bool>, Option<bool>),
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

    /// One overlay turn after the copy's step: the hands, VRChat's grips, the copy, who holds it, and what the step did.
    pub fn turn(&mut self, now: Instant, hands: [Option<Matrix34>; 2], grips: [bool; 2], copy: Option<Matrix34>, held: Option<usize>, happened: &Happened) {
        let before = self.turns.back().copied();
        for h in 0..2 {
            // Every press, taken by our rules or not (VRChat may have taken it): the copy and the hand at one instant, the turn before.
            if grips[h] && !before.is_some_and(|b| b.grips[h]) {
                self.pressed[h] = Some((now, before.and_then(|b| b.copy), before.and_then(|b| b.hands[h]).or(hands[h])));
            }
        }
        if let Some(h) = happened.let_go.filter(|&h| h < 2) {
            if let Some((copy, hand)) = before.and_then(|b| Some((b.copy?, b.hands[h]?))) {
                self.let_go[h] = Some((now, copy, hand));
            }
        }
        if happened.taken.is_some() || happened.let_go.is_some() {
            self.hold_agreed = false;
        }
        if happened.taken.is_some() {
            let from = happened.passed_from.filter(|&o| o < 2);
            self.hold_began = Some(Began { at: now, copy_before: before.and_then(|b| b.copy), passed_from: from, from_hand: from.and_then(|o| before.and_then(|b| b.hands[o])) });
        }
        if happened.let_go.is_some() && held.is_none() {
            self.hold_began = None;
        }
        if happened.closed {
            self.clear();
            return;
        }
        self.turns.push_back(Turn { at: now, hands, grips, copy, held });
        while self.turns.front().is_some_and(|t| now.saturating_duration_since(t.at) > Duration::from_millis(1500)) {
            self.turns.pop_front();
        }
    }

    /// A pose VRChat sent of its panel, `received` when it came, with its camera's Auto Level and Smooth Movement (none: not known).
    pub fn heard(&mut self, received: Instant, pose: Matrix34, level: Option<bool>, smooth: Option<bool>) {
        let at = received.checked_sub(OSC_POSE_LATE).unwrap_or(received);
        self.poses.push_back(Heard { at, pose, level, smooth });
        self.last_switches = (level, smooth);
        while self.poses.front().is_some_and(|p| at.saturating_duration_since(p.at) > Duration::from_millis(1500)) {
            self.poses.pop_front();
        }
    }

    /// Our turn nearest `at`.
    fn turn_at(&self, at: Instant) -> Option<&Turn> {
        let gap = |t: &Turn| if t.at > at { t.at - at } else { at - t.at };
        self.turns.iter().min_by_key(|t| gap(t)).filter(|t| gap(t) <= Duration::from_millis(25))
    }

    /// How far each hand turned between two instants (none: not tracked then).
    fn hand_turned(&self, a: Instant, b: Instant, h: usize) -> Option<f32> {
        Some(angle_deg(&self.turn_at(a)?.hands[h]?, &self.turn_at(b)?.hands[h]?))
    }

    /// How much hand `h` turned from `from` to `to` (summed over 50 ms pieces, so a turn there and back counts).
    fn hand_turned_along(&self, from: Instant, to: Instant, h: usize) -> f32 {
        let mut sum = 0.0;
        let mut last: Option<(Instant, Matrix34)> = None;
        let mut end: Option<Matrix34> = None;
        for t in self.turns.iter().filter(|t| t.at >= from && t.at <= to) {
            let Some(hand) = t.hands[h] else { continue };
            end = Some(hand);
            match last {
                Some((at, pose)) if t.at.saturating_duration_since(at) >= Duration::from_millis(50) => {
                    sum += angle_deg(&pose, &hand);
                    last = Some((t.at, hand));
                }
                None => last = Some((t.at, hand)),
                _ => {}
            }
        }
        if let (Some((_, pose)), Some(end)) = (last, end) {
            sum += angle_deg(&pose, &end);
        }
        sum
    }

    /// The grip a correction to `hand` gives: as VRChat made it, at that hand's latest let-go or press if recent, else as the copy and hand are now.
    /// A grip farther from the hand than VRChat can take is not one (round 1's flight replayed: grips of 0.5-2 m, taken from a copy that was
    /// itself wrong at the press), and the panel goes where the hand's grab point is instead, turned as the copy is now.
    fn grip_of(&self, now: Instant, hand: usize) -> Option<(Matrix34, Matrix34, &'static str)> {
        let recent = |t: Instant| now.saturating_duration_since(t) <= PRESS_RECENT;
        let let_go = self.let_go[hand].filter(|(t, ..)| recent(*t));
        let pressed = self.pressed[hand].filter(|(t, ..)| recent(*t));
        let reachable = |copy: &Matrix34, pose: &Matrix34| apart_m(copy, pose) <= GRIP_AT_MOST_M;
        let found = match (let_go, pressed) {
            (Some((tl, copy, pose)), p) if p.is_none_or(|(tp, ..)| tl >= tp) => Some((copy, pose, "its let-go was not VRChat's")),
            (_, Some((_, Some(copy), Some(pose)))) => Some((copy, pose, "its press took it in VRChat")),
            _ => {
                let now_turn = self.turns.back()?;
                Some((now_turn.copy?, now_turn.hands[hand]?, "no press seen: the grip as it is now"))
            }
        };
        if let Some(found) = found.filter(|(copy, pose, _)| reachable(copy, pose)) {
            return Some(found);
        }
        let now_turn = self.turns.back()?;
        let (copy, pose) = (now_turn.copy?, now_turn.hands[hand]?);
        let mut on_hand = then(&undone(&pose), &copy);
        let point = if hand == 0 { [-GRAB_POINT[0], GRAB_POINT[1], GRAB_POINT[2]] } else { GRAB_POINT };
        for (i, v) in point.iter().enumerate() {
            on_hand.m[i][3] = *v;
        }
        Some((then(&pose, &on_hand), pose, "no grip in VRChat's reach known: at the hand's grab point"))
    }

    /// Whether the copy is held by the wrong hand (or held while VRChat's panel lies), and what to put instead. At most one in [`AFTER_FIX`].
    /// `moving`: VRChat's world may be moving under the room (the sticks: its turns are then not the hand's); `measuring`: a Reposition press
    /// is measuring (its put decides).
    /// `confirmed`: the hold was confirmed otherwise (resync: VRChat's pose agreed, a settle, the marks): a silence never puts it down.
    pub fn check(&mut self, now: Instant, moving: bool, measuring: bool, confirmed: bool) -> Option<Fix> {
        if moving || measuring || self.last_fix.is_some_and(|t| now.saturating_duration_since(t) < AFTER_FIX) {
            return None;
        }
        let last = *self.turns.back()?;
        let held = last.held;
        let since = self.last_fix.map_or(now.checked_sub(AGREE_WINDOW)?, |f| f.max(now.checked_sub(AGREE_WINDOW).unwrap_or(f)));
        let poses: Vec<Heard> = self.poses.iter().filter(|p| p.at >= since).copied().collect();
        // Under Auto Level (or not knowing it) VRChat's pose does not turn as its panel does: nothing is decided from its turns.
        if poses.iter().any(|p| !p.turns_true()) {
            return None;
        }
        // VRChat's turns against each hand's, pose to pose (each hand's angle over the same instants: no tail of either is left out).
        let mut turned = 0.0;
        let mut off = [0.0f32; 2];
        let mut tracked = [true; 2];
        let mut pairs = 0;
        let mut i = 0;
        while i < poses.len() {
            let Some(j) = (i + 1..poses.len()).find(|&j| poses[j].at.saturating_duration_since(poses[i].at) >= AGREE_STEP) else { break };
            let v = angle_deg(&poses[i].pose, &poses[j].pose);
            turned += v;
            pairs += 1;
            for h in 0..2 {
                match self.hand_turned(poses[i].at, poses[j].at, h) {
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
                    // VRChat holds it in a hand only while that hand's grip is down: a hand whose grip is up agreeing is chance (and given the copy,
                    // the next step would let it go again).
                    if held == Some(h) || !last.grips[h] {
                        self.hold_agreed |= held == Some(h);
                        return None;
                    }
                    let (panel, hand_pose, why) = self.grip_of(now, h)?;
                    self.fixed(now);
                    return Some(Fix::Held { hand: h, panel, hand_pose, why });
                }
            }
            return None;
        }
        // Held by a hand that turned while VRChat's panel stayed: it is not in that hand. Judged over a span that ends far enough back for
        // every pose of it to have come (VRChat's frame, then OSC_POSE_LATE, then a pair's step), and only when VRChat's poses are exact.
        let h = held?;
        if !self.heard_held || !(self.last_switches.0 == Some(false) && self.last_switches.1 == Some(false)) || poses.iter().any(|p| !p.exact()) {
            return None;
        }
        let began = self.hold_began?;
        let end = now.checked_sub(OSC_POSE_LATE + AGREE_STEP)?;
        let start = end.checked_sub(AGREE_WINDOW)?;
        if began.at > start || self.hand_turned_along(start, end, h) < HAND_TURNED_DEG {
            return None;
        }
        // VRChat's panel over the same span and after it, up to now.
        let seen: Vec<&Heard> = self.poses.iter().filter(|p| p.at >= start).collect();
        let panel_turned: f32 = seen.windows(2).map(|w| angle_deg(&w[0].pose, &w[1].pose)).sum();
        if panel_turned > STILL_PANEL_DEG {
            return None;
        }
        // A hold VRChat agreed with (its turns, or resync's confirmation) is put down only on poses that show its panel still all along the
        // span, never on a silence: VRChat sends nothing of a still panel, and nothing either when its poses stop coming (Astra, round 4: they
        // stopped while the hand turned 300°/s, and a true hold was put back where it lay before the take). An unconfirmed take still is.
        if confirmed || self.hold_agreed {
            let inside: Vec<&&Heard> = seen.iter().filter(|p| p.at <= end).collect();
            let covers = inside.len() >= 3
                && inside.first().is_some_and(|p| p.at <= start + AGREE_STEP)
                && inside.last().is_some_and(|p| p.at + AGREE_STEP >= end)
                && inside.windows(2).all(|w| w[1].at.saturating_duration_since(w[0].at) <= AGREE_STEP);
            if !covers {
                return None;
            }
        }
        // The other hand still holds it (a pass VRChat did not make) when it passed from it, its grip is still down and it is as still as the panel.
        if let Some(o) = began.passed_from.filter(|&o| o != h) {
            if last.grips[o] && self.hand_turned_along(start, now, o) <= STILL_PANEL_DEG {
                if let (Some(copy), Some(pose)) = (began.copy_before, began.from_hand) {
                    self.fixed(now);
                    return Some(Fix::Held { hand: o, panel: copy, hand_pose: pose, why: "the pass was not VRChat's" });
                }
            }
            return None;
        }
        let panel = began.copy_before?;
        self.fixed(now);
        Some(Fix::Lying { panel, why: "the take was not VRChat's" })
    }

    /// VRChat's turns agreed with the holding hand's during this hold.
    pub fn hold_agreed(&self) -> bool {
        self.hold_agreed
    }

    fn fixed(&mut self, now: Instant) {
        self.hold_agreed = false;
        self.last_fix = Some(now);
        self.fixes += 1;
        self.hold_began = None;
        self.poses.retain(|p| p.at >= now);
    }

    /// VRChat's panel is tilted otherwise than the copy: the median over its last five exact poses dated after the copy last moved (`since`:
    /// a put, take or let-go), the hands slow then. The angle, when it is over [`TILT_OFF_DEG`].
    pub fn tilt_off(&self, now: Instant, since: Option<Instant>) -> Option<f32> {
        let mut offs: Vec<f32> = Vec::new();
        for p in self.poses.iter().rev().take(5) {
            if !p.exact() || now.saturating_duration_since(p.at) > Duration::from_secs(1) || since.is_some_and(|s| p.at <= s) {
                return None;
            }
            let turn = self.turn_at(p.at)?;
            let copy = turn.copy?;
            let slow = turn.held.and_then(|h| self.hand_turned(p.at.checked_sub(Duration::from_millis(50))?, p.at, h)).is_none_or(|deg| deg <= 4.5);
            if !slow {
                return None;
            }
            let (a, b) = (up_in(&p.pose), up_in(&copy));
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

/// Where a burst's measure puts the copy now, or why it is left aside: `ours` is our live holder, `changed` when the copy last changed
/// hands or place, and the measure saw the panel at `at` held by `held` (`panel` in that hand) or lying (`room`). Held: the panel rides
/// the hand as measured, so it goes where that hand is now (`hands`), whatever it did since the picture.
#[allow(clippy::too_many_arguments)]
pub fn burst_grip(ours: Option<usize>, changed: Option<Instant>, at: Instant, held: Option<usize>, hand: Option<Matrix34>, panel: Matrix34, room: Matrix34, hands: [Option<Matrix34>; 2]) -> Result<(Option<usize>, Matrix34, Option<Matrix34>), &'static str> {
    if changed.is_some_and(|c| c > at) {
        return Err("a measure from before the copy last changed hands or place");
    }
    match (ours, held, hand) {
        (Some(h), Some(seen), Some(_)) if h == seen => {
            let now = hands[h].ok_or("the holding hand is not tracked now")?;
            Ok((Some(h), then(&now, &panel), Some(now)))
        }
        (None, None, _) => Ok((None, room, None)),
        _ => Err("measured in another hand than ours"),
    }
}

/// Who holds the panel for a burst's measure: the holder `believed`, unless the measure's pictures contradict it (`held` differs and the
/// marks say what the panel rode, [`Rides`]): then theirs (patterns-2's turn 3: a hold taken for lying stayed so for minutes, and the next
/// pass was never seen).
pub fn burst_holder(believed: Option<usize>, held: Option<usize>, rides: super::camera_reposition::Rides) -> Option<usize> {
    if held != believed && rides != super::camera_reposition::Rides::Unknown { held } else { believed }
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

    /// A timing-only read gets the full first window when early pictures
    /// cannot calibrate the lag. Taking, passing and realigning still retry.
    pub fn timing_read_done(&self, now: Instant, measured: bool, holder: Option<usize>, outcome: Option<&super::camera_reposition::Outcome>) -> bool {
        let Some((since, LAG_OBSERVATION)) = self.due else { return false };
        match outcome {
            Some(super::camera_reposition::Outcome::Put { held, .. }) => *held == holder,
            Some(super::camera_reposition::Outcome::Missed(_)) => true,
            None => measured || now.saturating_duration_since(since) >= BURST_FIRST,
        }
    }

    /// Whether a burst runs this turn (its `Started` says to ask for a measure). `confirmed`: when a measure last set the grip.
    pub fn turn(&mut self, now: Instant, confirmed: Option<Instant>) -> (bool, Option<BurstSaid>) {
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
        if first || gap_over {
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
    #[test]
    fn camera_timing_read_can_measure_through_early_uncertain_pictures() {
        let start = Instant::now();
        let mut burst = Burst::default();
        burst.due(start, LAG_OBSERVATION);
        assert!(!burst.timing_read_done(start + BURST_ASK_AGAIN, false, Some(0), None));
        assert!(burst.timing_read_done(start + BURST_ASK_AGAIN, true, Some(0), None));
        assert!(burst.timing_read_done(start + BURST_FIRST, false, Some(0), None));
        use super::super::camera_reposition::{Method, Outcome, Rides};
        let marks = Outcome::Put { held: Some(0), panel: Matrix34::IDENTITY, unit: 0.00068434, pictures: 3,
            by: Method::Marks, stereo: 3, at: start, hand: Some(Matrix34::IDENTITY), burst: true, rides: Rides::Hand(0) };
        assert!(burst.timing_read_done(start, false, Some(0), Some(&marks)));
        assert!(!burst.timing_read_done(start + BURST_FIRST, true, Some(1), Some(&marks)));
        burst.due(start, "taken");
        assert!(!burst.timing_read_done(start + BURST_FIRST, true, Some(0), Some(&marks)));
    }

    /// The marks' word corrects the holder only when they could tell: a burst of a hold believed lying whose panel rode the right hand
    /// is in the right hand; pictures that could not tell leave the belief.
    #[test]
    fn a_burst_s_pictures_correct_the_holder_only_when_they_can_tell() {
        use super::super::camera_reposition::Rides;
        assert_eq!(burst_holder(None, Some(1), Rides::Hand(1)), Some(1));
        assert_eq!(burst_holder(Some(1), None, Rides::Still { moved: [false, true] }), None);
        assert_eq!(burst_holder(None, Some(1), Rides::Unknown), None);
        assert_eq!(burst_holder(Some(0), Some(0), Rides::Hand(0)), Some(0));
    }

    use super::*;

    const OFF: Option<bool> = Some(false);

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

    /// One scripted session: our turns every 11 ms, VRChat's poses of every other frame delivered OSC_POSE_LATE after their frame (when they
    /// would really come), the corrections applied to who holds the copy as the overlay applies them.
    struct Session {
        holder: Holder,
        start: Instant,
        pending: VecDeque<(Instant, Matrix34)>,
        level: Option<bool>,
    }

    impl Session {
        fn new() -> Self {
            Self { holder: Holder { heard_held: true, ..Default::default() }, start: Instant::now(), pending: VecDeque::new(), level: OFF }
        }

        fn at(&self, k: usize) -> Instant {
            self.start + Duration::from_millis(11 * k as u64)
        }

        /// Turn `k`: VRChat's panel `vrchat` (none: it sends nothing), the copy held by `held` (its grip on the hand), grips as VRChat reads them.
        fn turn(&mut self, k: usize, hands: [Option<Matrix34>; 2], grips: [bool; 2], copy: Matrix34, held: Option<usize>, happened: &Happened, vrchat: Option<Matrix34>) -> Option<Fix> {
            let now = self.at(k);
            self.holder.turn(now, hands, grips, Some(copy), held, happened);
            if let Some(panel) = vrchat.filter(|_| k % 2 == 0) {
                self.pending.push_back((now + OSC_POSE_LATE, then(&world(), &panel)));
            }
            while self.pending.front().is_some_and(|(at, _)| *at <= now) {
                let (at, pose) = self.pending.pop_front().unwrap();
                self.holder.heard(at, pose, self.level, OFF);
            }
            self.holder.check(now, false, false, false)
        }
    }

    /// The right hand turning 300°/s about a tilted axis and moving (`rest_s` still first), the left one still; VRChat's panel in `vrchat_in`
    /// (none: lying where it lay). `copy_held`: who holds our copy. Returns the corrections asked for.
    fn run(vrchat_in: Option<usize>, mut copy_held: Option<usize>, seconds: f32, rest_s: f32, spin: f32) -> Vec<Fix> {
        let mut s = Session::new();
        let left = rot_y(10.0, [-0.3, 1.1, -0.3]);
        let lying = rot_y(30.0, [0.0, 1.0, -0.5]);
        let grips = [vrchat_in == Some(0) || copy_held == Some(0), vrchat_in == Some(1) || copy_held == Some(1)];
        // The panel lay here when the hold began; VRChat said so once (its switches with it).
        s.turn(0, [Some(left), Some(rot_y(0.0, [0.3, 1.1, -0.3]))], [false; 2], lying, None, &Happened::default(), Some(lying));
        let taken = Happened { taken: copy_held, ..Default::default() };
        let none = Happened::default();
        let mut fixes = Vec::new();
        for k in 1..(seconds / 0.011) as usize {
            let t = (k as f32 * 0.011 - rest_s).max(0.0);
            let right = then(&rot_y(spin * t, [0.3 + 0.2 * (3.0 * t).sin(), 1.1, -0.3]), &rot_x(40.0 * (2.0 * t).sin(), [0.0; 3]));
            let hands = [Some(left), Some(right)];
            let copy = match copy_held { Some(h) => then(&hands[h].unwrap(), &grip()), None => lying };
            let vrchat = match vrchat_in { Some(h) => Some(then(&hands[h].unwrap(), &grip())), None => None };
            if let Some(fix) = s.turn(k, hands, grips, copy, copy_held, if k == 1 { &taken } else { &none }, vrchat) {
                copy_held = match fix { Fix::Held { hand, .. } => Some(hand), Fix::Lying { .. } => None };
                fixes.push(fix);
            }
        }
        fixes
    }

    /// Astra, round 4 (5): the hand carries the panel turning 300°/s; VRChat's poses agree for half a second, then stop coming (the panel
    /// still in the hand). Silence is no sign the panel stayed: a hold its poses agreed with, or resync confirmed, stays in the hand; an
    /// unconfirmed take the hand carries while VRChat says nothing is still put down (what the rule is for).
    #[test]
    fn a_silence_never_puts_down_a_hold_vrchat_agreed_with() {
        for by in ["its poses", "resync", "nothing"] {
            let t = Instant::now();
            let ms = |n: u64| t + Duration::from_millis(n);
            let mut holder = Holder { heard_held: true, ..Default::default() };
            let p = rot_y(0.0, [0.0, 1.1, -0.3]);
            holder.turn(t, [Some(p); 2], [false; 2], Some(p), None, &Happened::default());
            holder.heard(t, p, OFF, OFF);
            let mut fell = None;
            for n in (10..=1250u64).step_by(10) {
                let moving = rot_y(0.30 * n as f32, [0.0, 1.1, -0.3]);
                let event = Happened { taken: (n == 10).then_some(0), ..Default::default() };
                holder.turn(ms(n), [Some(moving), Some(p)], [true, false], Some(moving), Some(0), &event);
                if by == "its poses" && (30..=500).contains(&n) && n % 30 == 0 {
                    holder.heard(ms(n), rot_y(0.30 * (n - 30) as f32, [0.0, 1.1, -0.3]), OFF, OFF);
                }
                if let Some(f) = holder.check(ms(n), false, false, by == "resync") {
                    fell = Some((n, f));
                    break;
                }
            }
            match by {
                "nothing" => assert!(matches!(fell, Some((_, Fix::Lying { .. }))), "{by}: {fell:?}"),
                _ => assert!(fell.is_none(), "{by}: {fell:?}"),
            }
        }
    }

    #[test]
    fn the_hand_that_holds_it_agrees_and_nothing_is_corrected() {
        assert!(run(Some(1), Some(1), 2.0, 0.0, 300.0).is_empty());
    }

    /// Review r2 [1]: a flick from rest at 600°/s once left the last 30-110 ms of VRChat's panel unseen while the hand's turn was counted to
    /// now, and the copy was dropped out of the hand.
    #[test]
    fn a_flick_from_rest_of_the_hand_that_holds_it_is_not_a_let_go() {
        for rest in [0.6, 0.8, 1.0] {
            let fixes = run(Some(1), Some(1), 2.5, rest, 600.0);
            assert!(fixes.is_empty(), "rest {rest}: {fixes:?}");
        }
    }

    #[test]
    fn a_pass_vrchat_made_and_we_missed_is_corrected_to_the_turning_hand() {
        let fixes = run(Some(1), Some(0), 2.0, 0.0, 300.0);
        assert!(matches!(fixes.first(), Some(Fix::Held { hand: 1, .. })), "{fixes:?}");
        assert_eq!(fixes.len(), 1, "one correction, then the copy agrees: {fixes:?}");
    }

    #[test]
    fn a_let_go_vrchat_did_not_make_is_corrected_back_to_the_hand() {
        let fixes = run(Some(1), None, 2.0, 0.0, 300.0);
        assert!(matches!(fixes.first(), Some(Fix::Held { hand: 1, .. })), "{fixes:?}");
        assert_eq!(fixes.len(), 1, "{fixes:?}");
    }

    /// Review r2 [3]: given to a hand whose grip is up, the copy was let go at the next step and given back every 600 ms.
    #[test]
    fn a_hand_whose_grip_is_up_is_never_given_the_copy() {
        let mut s = Session::new();
        let lying = rot_y(30.0, [0.0, 1.0, -0.5]);
        s.turn(0, [None, Some(rot_y(0.0, [0.3, 1.1, -0.3]))], [false; 2], lying, None, &Happened::default(), Some(lying));
        for k in 1..200 {
            let t = k as f32 * 0.011;
            let right = rot_y(300.0 * t, [0.3, 1.1, -0.3]);
            // VRChat's panel turning as the right hand does (chance, or a grip read otherwise): our grip reading says it is up.
            assert_eq!(s.turn(k, [None, Some(right)], [false; 2], lying, None, &Happened::default(), Some(then(&right, &grip()))), None, "k {k}");
        }
    }

    #[test]
    fn a_take_vrchat_ignored_puts_it_back_where_it_lay() {
        // VRChat's panel lies (it sends nothing new), our copy turns with the right hand.
        let fixes = run(None, Some(1), 2.0, 0.0, 300.0);
        match fixes.first() {
            Some(Fix::Lying { panel, .. }) => assert!(apart_m(panel, &rot_y(30.0, [0.0, 1.0, -0.5])) < 1e-4),
            other => panic!("{other:?}"),
        }
        assert_eq!(fixes.len(), 1, "{fixes:?}");
    }

    /// Review r2 [2]: under Auto Level VRChat's pose does not turn as the panel: nothing is decided from its turns.
    #[test]
    fn under_auto_level_nothing_is_decided() {
        let mut s = Session::new();
        s.level = Some(true);
        let left = rot_y(10.0, [-0.3, 1.1, -0.3]);
        let lying = rot_y(30.0, [0.0, 1.0, -0.5]);
        s.turn(0, [Some(left), Some(rot_y(0.0, [0.3, 1.1, -0.3]))], [false; 2], lying, None, &Happened::default(), Some(lying));
        let (taken, none) = (Happened { taken: Some(0), ..Default::default() }, Happened::default());
        for k in 1..200 {
            let t = k as f32 * 0.011;
            let right = rot_y(300.0 * t, [0.3, 1.1, -0.3]);
            // Our copy in the left hand, VRChat's (levelled) pose turning with the right one: under Auto Level, no correction.
            let fix = s.turn(k, [Some(left), Some(right)], [true; 2], then(&left, &grip()), Some(0), if k == 1 { &taken } else { &none }, Some(then(&right, &grip())));
            assert_eq!(fix, None, "k {k}");
        }
    }

    #[test]
    fn without_osc_ever_heard_a_silent_panel_proves_nothing() {
        let mut holder = Holder::default();
        let start = Instant::now();
        holder.turn(start, [None, Some(rot_y(0.0, [0.0; 3]))], [false; 2], Some(rot_y(0.0, [0.0; 3])), None, &Happened::default());
        holder.turn(start + Duration::from_millis(11), [None, Some(rot_y(0.0, [0.0; 3]))], [false, true], Some(rot_y(0.0, [0.0; 3])), Some(1), &Happened { taken: Some(1), ..Default::default() });
        for k in 2..200u64 {
            let now = start + Duration::from_millis(11 * k);
            let hand = rot_y(300.0 * k as f32 * 0.011, [0.0; 3]);
            holder.turn(now, [None, Some(hand)], [false, true], Some(hand), Some(1), &Happened::default());
            assert_eq!(holder.check(now, false, false, false), None);
        }
    }

    #[test]
    fn the_sticks_turning_vrchats_world_decide_nothing() {
        // While VRChat's world moves the check stands aside; after it, the poses of then have run out of its window.
        let mut s = Session::new();
        let hand = rot_y(0.0, [0.3, 1.1, -0.3]);
        let mut fixes = Vec::new();
        for k in 0..300usize {
            let now = s.at(k);
            s.holder.turn(now, [Some(rot_y(0.0, [-0.3, 1.1, -0.3])), Some(hand)], [false, true], Some(then(&hand, &grip())), Some(1), &Happened::default());
            if k < 150 {
                // The world turns 200°/s under a still hand.
                s.holder.heard(now, then(&rot_y(200.0 * k as f32 * 0.011, [0.0; 3]), &then(&hand, &grip())), OFF, OFF);
            }
            let moving = k < 150 + 36;
            fixes.extend(s.holder.check(now, moving, false, false));
        }
        assert!(fixes.is_empty(), "{fixes:?}");
    }

    #[test]
    fn a_correction_carries_the_grip_from_the_press() {
        let mut holder = Holder::default();
        let start = Instant::now();
        let hand_then = rot_y(20.0, [0.1, 1.0, -0.2]);
        let panel_then = rot_y(5.0, [0.12, 1.05, -0.3]);
        holder.turn(start, [None, Some(hand_then)], [false; 2], Some(panel_then), None, &Happened::default());
        // A press our reach rule did not take (VRChat may have): recorded all the same, at the turn before it.
        holder.turn(start + Duration::from_millis(11), [None, Some(rot_y(25.0, [0.11, 1.0, -0.2]))], [false, true], Some(panel_then), None, &Happened::default());
        let (panel, pose, why) = holder.grip_of(start + Duration::from_millis(20), 1).unwrap();
        assert_eq!(why, "its press took it in VRChat");
        let hand_now = rot_y(80.0, [0.5, 1.2, -0.1]);
        let fix = Fix::Held { hand: 1, panel, hand_pose: pose, why: "" };
        let (held, room, _) = fixed_room(&fix, [None, Some(hand_now)]).unwrap();
        assert_eq!(held, Some(1));
        let expected = then(&hand_now, &then(&undone(&hand_then), &panel_then));
        assert!(apart_m(&room, &expected) < 1e-5 && angle_deg(&room, &expected) < 0.01);
    }

    #[test]
    fn a_grip_out_of_vrchat_s_reach_is_replaced_by_the_grab_point() {
        let mut holder = Holder::default();
        let start = Instant::now();
        let hand_then = rot_y(20.0, [0.1, 1.0, -0.2]);
        // Our copy was 1.5 m away when the right grip was pressed (it was itself wrong then).
        let far = rot_y(5.0, [1.6, 1.0, -0.3]);
        holder.turn(start, [None, Some(hand_then)], [false; 2], Some(far), None, &Happened::default());
        holder.turn(start + Duration::from_millis(11), [None, Some(hand_then)], [false, true], Some(far), None, &Happened::default());
        let (panel, pose, why) = holder.grip_of(start + Duration::from_millis(20), 1).unwrap();
        assert_eq!(why, "no grip in VRChat's reach known: at the hand's grab point");
        assert!(apart_m(&panel, &pose) <= GRIP_AT_MOST_M, "{}", apart_m(&panel, &pose));
        let on_hand = then(&undone(&pose), &panel);
        assert!((0..3).all(|i| (on_hand.m[i][3] - GRAB_POINT[i]).abs() < 1e-5));
    }

    #[test]
    fn a_tilt_unlike_vrchats_says_the_grip_is_wrong_whatever_its_world_yaw() {
        let mut holder = Holder::default();
        let start = Instant::now();
        let hand = rot_y(0.0, [0.3, 1.1, -0.3]);
        for k in 0..20u64 {
            let now = start + Duration::from_millis(11 * k);
            holder.turn(now, [None, Some(hand)], [false, true], Some(then(&hand, &grip())), Some(1), &Happened::default());
            // VRChat's panel: the same grip, its world turned 70°: no tilt between them.
            holder.heard(now + OSC_POSE_LATE, then(&world(), &then(&hand, &grip())), OFF, OFF);
        }
        let now = start + Duration::from_millis(220);
        assert_eq!(holder.tilt_off(now, None), None);
        let tilted = then(&grip(), &rot_x(12.0, [0.0; 3]));
        for k in 20..40u64 {
            let now = start + Duration::from_millis(11 * k);
            holder.turn(now, [None, Some(hand)], [false, true], Some(then(&hand, &grip())), Some(1), &Happened::default());
            holder.heard(now + OSC_POSE_LATE, then(&world(), &then(&hand, &tilted)), OFF, OFF);
        }
        let later = start + Duration::from_millis(440);
        let off = holder.tilt_off(later, None).expect("tilt seen");
        assert!((off - 12.0).abs() < 3.0, "{off}");
        // Poses from before the copy last moved say nothing of where it is now (review r2 [7]).
        assert_eq!(holder.tilt_off(later, Some(later)), None);
    }

    #[test]
    fn a_burst_ends_at_the_first_confirmation_and_comes_back_after_a_gap() {
        let mut burst = Burst::default();
        let t0 = Instant::now();
        burst.due(t0, "taken");
        assert_eq!(burst.turn(t0, None), (true, Some(BurstSaid::Started(1))));
        assert_eq!(burst.turn(t0 + Duration::from_millis(500), None), (true, None));
        // Over without a measure applied: off, then not again before the gap.
        assert_eq!(burst.turn(t0 + BURST_FIRST, None).1, Some(BurstSaid::TimedOut(1)));
        assert_eq!(burst.turn(t0 + BURST_FIRST + BURST_GAP - Duration::from_millis(10), None), (false, None));
        let later = t0 + BURST_FIRST + BURST_GAP + Duration::from_millis(100);
        assert_eq!(burst.turn(later, None), (true, Some(BurstSaid::Started(2))));
        // A confirmation from before the take does not count; one after it ends the burst.
        assert_eq!(burst.turn(later + Duration::from_millis(10), Some(t0 - Duration::from_millis(1))), (true, None));
        let (on, said) = burst.turn(later + Duration::from_millis(20), Some(later));
        assert!(!on && matches!(said, Some(BurstSaid::Confirmed(_))));
        assert_eq!(burst.turn(later + Duration::from_secs(5), None), (false, None));
    }

    #[test]
    fn a_burst_gives_up_after_its_tries() {
        let mut burst = Burst::default();
        let mut now = Instant::now();
        burst.due(now, "taken");
        let mut started = 0;
        for _ in 0..2000 {
            now += Duration::from_millis(11);
            if let (_, Some(BurstSaid::Started(_))) = burst.turn(now, None) {
                started += 1;
            }
        }
        assert_eq!(started, BURST_TRIES);
        assert_eq!(burst.why(), None);
    }

    #[test]
    fn a_burst_s_grip_rides_the_hand_that_held_it_at_the_picture() {
        let t0 = Instant::now();
        let at = t0 + Duration::from_millis(100);
        let grip = rot_x(20.0, [0.05, 0.02, -0.08]);
        let hand_then = rot_y(30.0, [0.1, 1.2, -0.3]);
        let hand_now = rot_y(75.0, [0.4, 1.3, -0.2]);
        let room = then(&hand_then, &grip);
        let hands = [None, Some(hand_now)];
        // Held by our holder: where that hand is now, by the grip measured.
        let (held, put, hand) = burst_grip(Some(1), Some(t0), at, Some(1), Some(hand_then), grip, room, hands).unwrap();
        assert_eq!((held, hand.map(|h| h.m)), (Some(1), Some(hand_now.m)));
        let want = then(&hand_now, &grip);
        assert!((0..3).all(|i| (0..4).all(|j| (put.m[i][j] - want.m[i][j]).abs() < 1e-5)));
        // Another hand, a stale measure, an untracked hand: left aside.
        assert!(burst_grip(Some(0), Some(t0), at, Some(1), Some(hand_then), grip, room, hands).is_err());
        assert!(burst_grip(Some(1), Some(at + Duration::from_millis(1)), at, Some(1), Some(hand_then), grip, room, hands).is_err());
        assert!(burst_grip(Some(1), Some(t0), at, Some(1), Some(hand_then), grip, room, [None, None]).is_err());
        assert!(burst_grip(Some(1), Some(t0), at, None, None, room, room, hands).is_err());
        // Lying for both: where it lay.
        let (held, put, hand) = burst_grip(None, None, at, None, None, room, room, hands).unwrap();
        assert_eq!((held, put.m, hand.map(|h| h.m)), (None, room.m, None));
    }
}
