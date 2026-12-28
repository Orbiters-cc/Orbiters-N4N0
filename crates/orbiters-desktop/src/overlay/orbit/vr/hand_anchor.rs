//! Keep a rigid anchor in room or controller coordinates. Vision is a check on that
//! anchor except while somebody else has the screen.
use super::hand_screen::Rest;
use crate::overlay::floating::space;
use crate::hand_player::screen_watch::apart;
use orbiters_openvr::Matrix34;
use std::time::{Duration, Instant};

#[path = "hand_insist.rs"]
mod insist;

const CHECK: Duration = Duration::from_millis(550);
/// Between two looks while VRChat's window shows the screen, which reads it far cheaper than the eye does.
const CHECK_WINDOW: Duration = Duration::from_millis(180);
const BURST: Duration = Duration::from_millis(550);
const CONFIRM: Duration = Duration::from_millis(320);
const MAX_AGE: Duration = Duration::from_millis(250);
// One nominal window exposure. Fresh optical ownership is required
// before this transition begins, never interpolate from the old plane.
const REVEAL: Duration = Duration::from_millis(45);
const HAND_DRAW: Duration = Duration::from_millis(90);
const UNSUPPORTED: Duration = Duration::from_millis(155);

struct GripTrial {
    hand: usize,
    origin: Matrix34,
    start: Matrix34,
    input: Instant,
    motion: Option<Instant>,
    followed: bool,
}

#[derive(Default)]
pub(super) struct Anchor {
    trial: Option<GripTrial>,
    grips: [bool; 2],
    pub rest: Option<Rest>,
    pending: Option<(Rest, Instant)>,
    changed: Option<Instant>,
    checked: Option<Instant>,
    burst_until: Option<Instant>,
    moving_until: Option<Instant>,
    last_stick: Option<Instant>,
    unsupported_since: Option<Instant>,
    lost: bool,
    unverified: Option<Instant>,
    // A verified, nearby room plane can be outside the window crop and
    // hidden in the eye by our own opaque movie indefinitely.
    trusted_room: bool,
    transported: bool,
    reacquire_after: Option<Instant>,
    fade_in: Option<Instant>,
    stalled: bool,
    last_hand_motion: Option<Instant>,
    held_poses: std::collections::VecDeque<(Instant, Matrix34)>,
    settling_until: Option<Instant>,
    // After leaving a hand, the carried pose is provisional even when
    // the error is inside the normal anti-jitter dead band.
    settle_release: bool,
    pub friend: bool,
    pub carrier: Option<usize>,
    size: Option<u8>,
    height: Option<f32>,
    motion: u64,
    history: std::collections::VecDeque<(Instant, Matrix34)>,
    last_seen: Option<Instant>,
    small: Option<(Rest, u8, Instant, bool)>,
    friend_moved: Option<Instant>,
    // Draw-time evidence, before transporting a delayed image to the display.
    last_image: Option<(Instant, Matrix34, Matrix34)>,
    veto: Option<Instant>,
    approach: Option<[f32; 3]>,
    // Three consecutive images may bridge change-only OSC on a moving
    // platform. Never coast beyond one observation age or across a turn.
    image_velocity: Option<[f32; 3]>,
    travel: Option<([f32; 3], Instant)>,
    /// Sightings that say it is elsewhere ([`insist`]).
    against: insist::Against,
    /// The last sighting that counted came from VRChat's window.
    by_window: bool,
    /// The last sighting moved the place because the screen itself moves (a platform, a walk the game does not say): followed, not eased to.
    follows: bool,
    /// Put up, let go or resized, and not seen in its place since: placed exactly, however little it is off.
    placing: bool,
    /// When the game's world last moved under it.
    carried_at: Option<Instant>,
}

/// Seen nearer to its place than this (meters, degrees: what a turn makes of it at the edge of a usual card), the video is left there
/// (the owner, batch 1263: "don't reposition the overlay when the recalculated position is less than 5cm away").
const STAYS: [f32; 2] = [0.05, 8.0];
/// For this long after it was taken, let go or resized, or the person walked or turned, it is still placed exactly: nobody sees a small
/// correction in a movement, and none is left to add up.
const SETTLES: Duration = Duration::from_secs(1);

fn moved(r: Rest, delta: &Matrix34) -> Rest {
    match r {
        Rest::Room(p) => Rest::Room(space::orthonormal(&space::compose(delta, &p)).unwrap_or(p)),
        hand => hand,
    }
}

impl Anchor {
    // A real grip edge at an optically placed handle starts a trial, not
    // ownership. Render from that offset immediately so waiting for the
    // avatar's mesh and then a window read doesn't cost two extra frames.
    // Revoke if the visible card remains behind or stops following.
    pub fn local_grip(&mut self, now: Instant, grips: [Option<bool>; 2], hands: [Option<Matrix34>; 2],
                      width: f32, read: Option<(Instant, Matrix34)>) -> Option<usize> {
        let edges = [0,1].map(|i| grips[i] == Some(true) && !self.grips[i]);
        for i in 0..2 {
            if let Some(value) = grips[i] { self.grips[i] = value; }
        }
        if let Some(mut g) = self.trial.take() {
            let h = g.hand;
            if grips[h].is_some() { g.input = now; }
            if !self.grips[h] || now.duration_since(g.input) > MAX_AGE || self.lost {
                return None;
            }
            if let Some(p) = hands[h] {
                let (d, angle) = apart(&p, &g.start);
                if d > 0.010 || angle > 1.6 { g.motion.get_or_insert(now); }
            }
            if let Some(motion) = g.motion {
                if let Some((at, observed)) = read.filter(|(at, _)| *at > motion && now.duration_since(*at) <= MAX_AGE) {
                    let (d, angle) = apart(&g.origin, &observed);
                    if let Some(predicted) = self.rest.and_then(|r| r.pose(hands)) {
                        let shift = space::sub(space::position(&observed), space::position(&g.origin));
                        let expected = space::sub(space::position(&predicted), space::position(&g.origin));
                        let agrees = space::unit(shift).zip(space::unit(expected))
                            .is_some_and(|(a,b)| space::dot(a,b) > 0.85);
                        if d > 0.010 && agrees || angle > 1.6 && apart(&predicted, &observed).1 < angle {
                            g.followed = true;
                        }
                    }
                    // Delay spans the controller-to-mesh lag measured on
                    // the lift. Exposures from before it are not a veto.
                    if at.duration_since(motion) > UNSUPPORTED && d < 0.005 && angle < 0.8 && !g.followed {
                        self.rest = Some(Rest::Room(observed));
                        return None;
                    }
                }
                if !g.followed && now.duration_since(motion) > CONFIRM + HAND_DRAW {
                    self.rest = Some(Rest::Room(g.origin));
                    return None;
                }
            }
            self.trial = Some(g);
            return Some(h);
        }
        let Rest::Room(origin) = self.placement()? else { return None };
        if self.friend || !self.last_seen.is_some_and(|t| now.duration_since(t) <= CHECK + MAX_AGE) { return None; }
        for hand in 0..2 {
            let Some(start) = hands[hand].filter(|_| edges[hand]) else { continue };
            let relative = space::position(&space::compose(&space::inverse(&origin), &start));
            // Handles are at the middle of the two short edges. Allow a
            // hand's breadth for the gap from the tracked grip to the palm.
            let delta = [relative[0].abs() - width * 0.5, relative[1], relative[2]];
            if space::length(delta) > 0.12 { continue; }
            self.trial = Some(GripTrial { hand, origin, start, input: now, motion: None, followed: false });
            return Some(hand);
        }
        None
    }

    pub fn reported_grip(&mut self, grips: [Option<bool>; 2]) {
        self.trial = None;
        for i in 0..2 {
            if let Some(value) = grips[i] { self.grips[i] = value; }
        }
    }

    // The movie is composited later than the avatar mesh. In the recorded
    // lift the controller led the grip by 120-150 ms and the *displayed*
    // picture led it by about 90 ms. Interpolate a rigid controller pose
    // on that clock. Do not low-pass the plane or integrate velocity.
    pub fn draw_hand(&mut self, now: Instant, hand: Matrix34) -> Matrix34 {
        let samples = &mut self.held_poses;
        if samples.back().is_some_and(|(t, _)| now.duration_since(*t) > MAX_AGE) {
            samples.clear();
        }
        let draw = now - HAND_DRAW;
        if samples.front().is_some_and(|(_, p)| {
            let (d, angle) = apart(p, &hand);
            d > 0.003 || angle > 0.5
        }) {
            self.last_hand_motion = Some(now);
        }
        samples.push_back((now, hand));
        while samples.len() > 2 && samples[1].0 <= draw {
            samples.pop_front();
        }
        let (t, first) = samples[0];
        let Some(&(next, second)) = samples.get(1) else { return first };
        if draw <= t || next == t { return first; }
        super::hand_screen::ease(&first, &second, (draw - t).as_secs_f32() / (next - t).as_secs_f32())
    }

    fn quiet_hand(&self, at: Instant) -> bool {
        let Some(&(now, _)) = self.held_poses.back() else { return true };
        // A steady exposure taken before a reach can arrive after it
        // began. Equally, a steady controller just after stopping does
        // not mean the hand mesh has caught up. Keep the learned offset.
        if now.duration_since(at) > MAX_AGE { return false; }
        self.last_hand_motion.is_none_or(|t| at > t)
    }

    // Motion without optical support can diverge even with continuous OSC.
    // Keep transporting the room anchor during the grace period. Fade
    // before retiring it and keep reading until a fresh fix agrees.
    pub fn opacity(&self, now: Instant) -> f32 {
        if self.lost { return 0.; }
        let incoming = self.fade_in.map_or(1., |start| {
            (now.saturating_duration_since(start).as_secs_f32() / REVEAL.as_secs_f32()).min(1.)
        });
        incoming * self.unverified.map_or(1., |since| {
            let fade = now.duration_since(since).saturating_sub(CONFIRM);
            (1. - fade.as_secs_f32() / UNSUPPORTED.as_secs_f32()).max(0.)
        })
    }

    pub fn distance_check(&mut self, now: Instant, head: &Matrix34, width: f32) {
        let Some(Rest::Room(p)) = self.rest else { return };
        let offset = space::sub(space::position(&p), space::position(head));
        // A 120 px frontal card was the smallest with all 16 successful
        // reads in the production sweep (~715 px focal length / 120).
        // A closer plane need not be visible in the narrower desktop image.
        let near = space::dot(offset, offset) <= (6. * width).powi(2);
        let fresh = self.last_seen.is_some_and(|t| now.duration_since(t) <= MAX_AGE);
        let trusted = near && !self.friend && !self.lost && self.reacquire_after.is_none()
            && (self.trusted_room || fresh || self.settle_release && self.last_seen.is_some());
        if trusted {
            self.unverified = None;
        } else if self.trusted_room || (!near && self.last_seen.is_some_and(|t| now.duration_since(t) > 2 * CHECK + MAX_AGE)) {
            self.unverified.get_or_insert(now);
        }
        self.trusted_room = trusted;
    }

    pub fn recenter(&mut self, now: Instant) {
        self.placing = true;
        self.trial = None;
        self.history.clear();
        self.held_poses.clear();
        self.last_hand_motion = None;
        self.unverified = Some(now);
        self.trusted_room = false;
        self.last_seen = None;
        self.transported = false;
        self.fade_in = None;
        self.stalled = false;
        self.settle_release = false;
        self.last_stick = None;
        self.unsupported_since = None;
        self.settling_until = None;
        self.last_image = None;
        self.veto = None;
        self.approach = None;
        self.image_velocity = None;
        self.travel = None;
        self.small = None;
        self.pending = None;
        self.against.clear();
        self.changed = Some(now);
        self.checked = None;
        self.burst_until = Some(now + BURST);
    }

    /// Keep a short record of the *fused* game-to-standing transform. A late
    /// image measures the card at draw time, not where to display it now.
    pub fn advance(&mut self, now: Instant, tracking: Matrix34) {
        // Inversion uses the transpose. Without re-orthogonalizing, even a
        // small scale error in a cumulative turn compounds at display rate.
        let Some(tracking) = space::orthonormal(&tracking) else { return };
        if let Some(&(time, last)) = self.history.back() {
            // A blocked render loop is different from 90 Hz of continuous
            // input with no supporting OSC. Keep a recently verified plane
            // for one confirmation interval across a missed display burst.
            if now.duration_since(time) > Duration::from_millis(50) && !self.lost
                && self.last_seen.is_some_and(|at| time.saturating_duration_since(at) <= MAX_AGE) {
                self.stalled = true;
            }
            if last != tracking {
                self.carried_at = Some(now);
                if self.carrier.is_none() && !self.trusted_room {
                    self.unverified.get_or_insert(now);
                }
                self.travel = None;
                if self.veto.is_none_or(|until| now >= until) {
                    self.unsupported_since = None;
                }
            }
            if let Some((v, until)) = self.travel.filter(|(_, until)| time < *until) {
                if let Some(Rest::Room(p)) = &mut self.rest {
                    let dt = (now.min(until) - time).as_secs_f32();
                    for (row, speed) in p.m.iter_mut().zip(v) { row[3] += speed * dt; }
                }
            }
            if last != tracking && self.veto.is_none_or(|until| now >= until) {
                self.transported = true;
                let delta = space::compose(&tracking, &space::inverse(&last));
                self.rest = self.rest.map(|r| moved(r, &delta));
                self.small = self.small.map(|(r, count, first, mirror)| (moved(r, &delta), count, first, mirror));
                self.pending = self.pending.map(|(r, at)| (moved(r, &delta), at));
                self.against.moved(|r| moved(r, &delta));
            }
        }
        self.history.push_back((now, tracking));
        while self.history.len() > 2 && now.duration_since(self.history[1].0) > MAX_AGE {
            self.history.pop_front();
        }
    }

    fn tracking_at(&self, at: Instant) -> Option<Matrix34> {
        let &(mut t, mut p) = self.history.back()?;
        for &(before, prior) in self.history.iter().rev().skip(1) {
            if before <= at {
                // Rebuilding identical axes in a different order can
                // change a float by one bit and falsely imply movement.
                if at == before { return Some(prior); }
                if at < t && prior != p {
                    let part = (at - before).as_secs_f32() / (t - before).as_secs_f32();
                    p = *Rest::Room(prior).toward(&Rest::Room(p), part).local();
                }
                break;
            }
            (t, p) = (before, prior);
        }
        Some(p)
    }

    fn current(&self, seen: Rest, at: Instant) -> Rest {
        let Some(&(now, latest)) = self.history.back() else { return seen };
        if self.veto.is_some_and(|until| now < until) { return seen; }
        let Some(p) = self.tracking_at(at) else { return seen };
        moved(seen, &space::compose(&latest, &space::inverse(&p)))
    }

    /// The standing universe does not move with VRChat locomotion. Check again
    /// immediately when the game reports movement or its eye height changes.
    pub fn environment(&mut self, now: Instant, height: Option<f32>, motion: u64, stick: bool) {
        let resized = height.zip(self.height).is_some_and(|(h, old)| (h - old).abs() > 0.005);
        if resized || self.height.is_none() {
            self.placing |= resized;
            self.height = height;
        }
        if resized || (self.carrier.is_none() && (motion > self.motion || stick)) {
            self.burst_until = Some(now + BURST);
            if !resized {
                self.moving_until = self.burst_until;
            }
        }
        if stick && self.carrier.is_none() {
            // Input requests fresh observations. It never advances the plane.
            self.last_stick = Some(now);
            // The input and OSC paths can report their final sample in
            // either order. Do not start a missing-motion timeout on a
            // turn that actually transported the trusted room anchor.
            if !self.trusted_room || !self.transported {
                self.unsupported_since.get_or_insert(now);
            }
        }
        self.transported = false;
        // One admissible window frame (95 ms), 45 ms draw offset and
        // one display turn. If neither source can explain sustained input,
        // hide the stale plane until a new sighting actually places it.
        if self.unverified.is_some_and(|t| now.duration_since(t) >= CONFIRM + UNSUPPORTED) {
            self.reacquire_after.get_or_insert(now);
            self.lost = true;
        }
        if self.unsupported_since.is_some_and(|t| now.duration_since(t) > self.input_grace()) {
            self.lost = true;
        }
        self.motion = motion;
    }

    fn input_grace(&self) -> Duration {
        if self.stalled { CONFIRM + UNSUPPORTED } else { UNSUPPORTED }
    }

    /// A place kept for this avatar's hand ([`super::hand_place`]): shown at once, the eye's sightings confirm or correct
    /// it from now on, as a place set by them would be.
    pub fn seed(&mut self, now: Instant, rest: Rest) {
        self.rest = Some(rest);
        self.placing = true;
        self.pending = None;
        self.small = None;
        self.lost = false;
        self.unverified = None;
        self.reacquire_after = None;
        self.fade_in = None;
        self.changed = Some(now);
        self.checked = None;
        self.burst_until = Some(now + BURST);
    }

    /// Its place is forgotten and looked for as at the start: what is seen next is where it is.
    pub fn search(&mut self, now: Instant) {
        self.rest = None;
        self.placing = true;
        self.trial = None;
        self.pending = None;
        self.small = None;
        self.against.clear();
        self.lost = false;
        self.unverified = None;
        self.reacquire_after = None;
        self.last_image = None;
        self.approach = None;
        self.changed = Some(now);
        self.checked = None;
        self.burst_until = Some(now + BURST);
    }

    /// When the eye's last sighting that counted was taken.
    pub fn seen_at(&self) -> Option<Instant> {
        self.last_seen
    }

    pub fn placement(&self) -> Option<Rest> {
        self.rest.filter(|_| !self.lost)
    }

    pub fn fast(&self, now: Instant) -> bool {
        self.lost || self.unverified.is_some() || self.rest.is_none() || self.pending.is_some() || self.against.any()
            || self.burst_until.is_some_and(|until| now < until)
            || self.small.is_some() && self.settling_until.is_some_and(|end| now < end)
            || self.friend && self.friend_moved.is_some_and(|t| now.duration_since(t) < BURST)
    }

    pub fn due(&self, now: Instant) -> bool {
        self.trial.is_some() || self.fast(now) || self.checked.is_none_or(|t| now.duration_since(t) >= if self.friend { Duration::from_millis(150) } else if self.by_window { CHECK_WINDOW } else { CHECK })
    }

    /// Sample controllers at the OSC edge, not its delivery. Express both
    /// hands in today's standing space so a simultaneous walk is counted once.
    pub fn transfer_hands(&self, now: Instant, carrier: Option<usize>, age: Duration, hands: [Option<Matrix34>; 2],
                          sample: impl FnOnce(f32) -> [Option<Matrix34>; 2]) -> (Instant, [Option<Matrix34>; 2]) {
        if self.carrier == carrier || age > MAX_AGE { return (now, hands); }
        let at = now - age;
        let taken = sample(-age.as_secs_f32()).map(|p| p.map(|p| *self.current(Rest::Room(p), at).local()));
        (at, taken)
    }

    /// Transfer the current picture without a jump. If a controller briefly disappears,
    /// keep the last shown pose until the same controller can be used again.
    pub fn update(&mut self, now: Instant, carrier: Option<usize>, friend: bool, size: u8,
                  hands: [Option<Matrix34>; 2], shown: Option<Matrix34>) {
        let carrying = carrier.and_then(|h| hands[h].map(|hand| (h, hand)));
        let retry = matches!(self.rest, Some(Rest::Room(_))) && carrying.is_some();
        if self.carrier != carrier || self.friend != friend || self.size != Some(size) || retry {
            self.held_poses.clear();
            self.last_hand_motion = None;
            self.stalled = false;
            self.trusted_room = false;
            if carrying.is_some() {
                self.unverified = None;
                self.reacquire_after = None;
            }
            self.placing |= carrier.is_none() || self.size != Some(size);
            self.settle_release = (self.carrier.is_some() || self.friend) && carrier.is_none() && !friend;
            self.moving_until = self.settle_release.then_some(now + BURST);
            self.rest = self.rest.and_then(|r| r.pose(hands)).or(shown).map(|p| Rest::at(&p, carrying));
            // A guest and a dropped screen are both observed in room space.
            // Switching between them does not invalidate an in-flight image.
            if self.carrier != carrier || self.size != Some(size) || retry {
                self.pending = None;
                self.changed = Some(now);
                self.small = None;
                self.against.clear();
            }
            self.last_image = None;
            self.veto = None;
            self.approach = None;
            self.image_velocity = None;
            self.travel = None;
            self.last_stick = None;
            self.unsupported_since = None;
            self.settling_until = None;
            self.carrier = carrier;
            self.friend = friend;
            self.size = Some(size);
            self.checked = None;
            self.burst_until = Some(now + BURST);
        }
    }

    #[cfg(test)]
    pub fn observe(&mut self, now: Instant, at: Instant, seen: Rest, steady: bool) {
        self.correct(now, at, seen, steady, false);
    }

    #[cfg(test)]
    fn correct(&mut self, now: Instant, at: Instant, seen: Rest, steady: bool, confirmed: bool) {
        self.correct_from(now, at, seen, steady, confirmed, false);
    }

    /// Whether the video stays where it is with its screen seen `m` meters and `deg` degrees from it: near enough, and no longer being
    /// put there. (A lost one is not shown: it comes back where it is seen. Another's hand moves it as it likes.)
    pub(super) fn stays(&self, now: Instant, m: f32, deg: f32) -> bool {
        let rests = |since: Option<Instant>| since.is_none_or(|t| now.saturating_duration_since(t) >= SETTLES);
        m < STAYS[0] && deg < STAYS[1] && !self.friend && !self.lost && !self.placing && self.reacquire_after.is_none()
            && rests(self.changed) && rests(self.last_stick) && rests(self.carried_at) && self.moving_until.is_none_or(|until| now >= until)
    }

    /// The place is following a screen that moves by itself.
    pub fn follows(&self) -> bool {
        self.follows
    }

    pub fn correct_from(&mut self, now: Instant, at: Instant, seen: Rest, steady: bool, confirmed: bool, mirror: bool) {
        self.follows = false;
        self.by_window = !mirror;
        if let Rest::Hand(h, _) = seen {
            if self.carrier != Some(h) || !self.quiet_hand(at) {
                crate::calcheck::refused(crate::calcheck::Corrector::HandPlayer, if self.carrier != Some(h) { crate::calcheck::Reason::Other } else { crate::calcheck::Reason::HandMoved });
                return;
            }
        }
        // The first distant tag may be perfectly decoded but already
        // out of date by display time. The room map has no stair height.
        // Require an exposure after loss and after the approach has ended.
        if let Some(lost) = self.reacquire_after {
            if at <= lost || self.last_stick.is_some_and(|t| t >= at) {
                crate::calcheck::refused(crate::calcheck::Corrector::HandPlayer, crate::calcheck::Reason::Stale);
                return;
            }
            if let Some((_, map)) = self.history.back() {
                // Check the whole recent path, including a reversal ending
                // at the same transform. Use the same agreement radius as
                // the optical settle filter, not element-wise equality.
                let from = at - MAX_AGE;
                let moved = |p: &Matrix34| {
                    let (d, angle) = apart(p, map);
                    d > 0.002 || angle > 0.3
                };
                if self.history.iter().rev().take_while(|(t, _)| *t >= from).any(|(_, p)| moved(p))
                    || self.tracking_at(at).is_some_and(|p| moved(&p)) {
                    crate::calcheck::refused(crate::calcheck::Corrector::HandPlayer, crate::calcheck::Reason::NotQuiet);
                    return;
                }
            }
        }
        let previous = self.last_seen;
        let old_plane = self.rest;
        self.measure(now, at, seen, steady, confirmed, mirror);
        if self.last_seen != previous && self.pending.is_none()
            && self.rest.is_some_and(|r| r.same_kind(&seen)) && self.changed.is_none_or(|start| at >= start) {
            // Receipt does not make an old observation new. Count from
            // exposure if the stick was still active after it was drawn and
            // there is no intervening mapped movement to transport it.
            let stationary_map = self.history.back().is_some_and(|(_, p)| self.tracking_at(at) == Some(*p));
            self.unsupported_since = (self.last_stick.is_some_and(|t| t > at) && stationary_map).then_some(at);
            self.unverified = (!self.trusted_room && !stationary_map && self.carrier.is_none() && !self.history.is_empty()).then_some(at);
            if now.duration_since(at) <= UNSUPPORTED { self.stalled = false; }
            self.lost = self.unsupported_since.is_some_and(|t| now.duration_since(t) > self.input_grace());
            if !self.lost && self.reacquire_after.take().is_some() {
                // A still plane confirmed in place needs no transition.
                if old_plane.zip(self.rest).is_some_and(|(before, after)| {
                    let (d, angle) = apart(before.local(), after.local());
                    d > 0.002 || angle > 0.3
                }) {
                    self.fade_in = Some(now);
                }
            }
        }
    }

    fn measure(&mut self, now: Instant, at: Instant, seen: Rest, steady: bool, confirmed: bool, mirror: bool) {
        if self.changed.is_some_and(|start| at < start) || now.saturating_duration_since(at) > MAX_AGE {
            return;
        }
        if !steady || self.last_seen.is_some_and(|t| at <= t) {
            return;
        }
        let mut following_picture = false;
        // Two independent still images contradicting integrated displacement
        // veto both the advance and the draw-to-now transform. Renew only on
        // fresh evidence; a real move or loss of the camera releases the veto.
        if let (Rest::Room(raw), Some(map), false) = (seen, self.tracking_at(at), self.friend) {
            if let Some((then, previous, prior)) = self.last_image.replace((at, raw, map)) {
                let elapsed = at - then;
                let (d, angle) = apart(&raw, &previous);
                let predicted = space::compose(&space::compose(&map, &space::inverse(&prior)), &previous);
                let (drift, turn) = apart(&predicted, &previous);
                // Distinct capture timestamps, including consecutive 90 Hz frames.
                let recent = elapsed <= CONFIRM;
                let dt = elapsed.as_secs_f32();
                let velocity = space::scale(space::sub(space::position(&raw), space::position(&previous)), dt.recip());
                // The map did not advance, but a newly identified plane moved.
                // Keep up with each picture during stick motion, including the
                // first still frame. Never project the stick through a wall.
                following_picture = !mirror && self.last_stick.is_some_and(|t| now.duration_since(t) < BURST)
                    && recent && prior == map && self.history.back().is_some_and(|(_, p)| *p == map)
                    && d <= 4.0 * dt && angle <= 400.0 * dt;
                let prior_velocity = self.image_velocity.take();
                self.travel = None;
                if recent && d > 0.008 && d <= 4. * dt && angle < 0.3 {
                    self.image_velocity = Some(velocity);
                    self.burst_until = Some(now + BURST);
                    self.moving_until = self.burst_until;
                    let smooth = prior_velocity.is_some_and(|v| {
                        let err = space::sub(v, velocity);
                        space::dot(err, err) * dt * dt <= 0.008f32.powi(2)
                    });
                    if smooth && drift < 0.002 && turn < 0.3 && self.history.back().is_some_and(|(_, p)| *p == map) {
                        let mut p = raw;
                        // Never extrapolate this speed for a quarter second past
                        // the last measurement. Allow its latency and one more frame.
                        let age = now.saturating_duration_since(at).as_secs_f32();
                        for (row, speed) in p.m.iter_mut().zip(velocity) { row[3] += speed * age; }
                        self.follows = true;
                        self.rest = Some(Rest::Room(p));
                        self.travel = Some((velocity, (now + elapsed).min(at + MAX_AGE)));
                        self.pending = None;
                        self.small = None;
                        self.last_seen = Some(at);
                        self.checked = Some(now);
                        return;
                    }
                }
                if recent && d <= 0.002 && angle <= 0.3
                    && (drift > 0.005 || turn > 0.8) {
                    self.veto = Some(now + MAX_AGE);
                    self.rest = Some(seen);
                    self.pending = None;
                    self.small = None;
                    self.last_seen = Some(at);
                    self.checked = Some(now);
                    return;
                }
                if d > 0.002 || angle > 0.3 || drift < 0.002 && turn < 0.3 {
                    self.veto = None;
                }
            }
        }
        let seen = self.current(seen, at);
        let interval = self.last_seen.replace(at).map(|t| (at - t).as_secs_f32());
        self.checked = Some(now);
        let Some(old) = self.rest else {
            if let Some((other, first)) = self.pending.filter(|(r, _)| r.same_kind(&seen)) {
                let (d, angle) = apart(other.local(), seen.local());
                // Keep the first candidate until there is enough separation.
                // Replacing it at 90 Hz would postpone acquisition forever.
                if at - first < Duration::from_millis(20) { return; }
                let elapsed = (at - first).as_secs_f32();
                // A moving cold start has no rest pose. Require two complete
                // optical solves or a third image supporting the same velocity.
                let v = std::array::from_fn(|i| (seen.local().m[i][3] - other.local().m[i][3]) / elapsed);
                let coherent = self.approach.replace(v).is_some_and(|old| {
                    (0..3).map(|i| ((old[i] - v[i]) * elapsed).powi(2)).sum::<f32>() <= 0.008f32.powi(2)
                });
                if d <= 0.008 && angle <= 1.25 ||
                    (self.friend || confirmed || coherent) && elapsed <= CONFIRM.as_secs_f32() && d <= 4.0 * elapsed && angle <= 400.0 * elapsed {
                    self.rest = Some(seen);
                    self.pending = None;
                    return;
                }
            }
            self.pending = Some((seen, at));
            return;
        };
        if !old.same_kind(&seen) { return; }
        let (m, deg) = apart(old.local(), seen.local());
        if deg < 0.8 && m < if self.settle_release { 0.002 } else { 0.004 } {
            self.placing = false;
        }
        if !following_picture && self.stays(now, m, deg) {
            (self.pending, self.small, self.settling_until) = (None, None, None);
            self.settle_release = false;
            return;
        }
        // Below the normal 10 mm trigger, require three precise checks
        // with displacement at least twice their agreement radius. A
        // 5 mm slip can quantize to 4.8 mm at 1.2 mm per eye pixel.
        const AGREEMENT: f32 = 0.002;
        // Resolve even a sub-4 mm release bias once, using three fresh
        // window measurements. At arm's length 3 mm can span 5-10 pixels.
        // Do not mix a partial mirror edge into this finer confirmation.
        let fine = self.settle_release && !mirror && matches!(seen, Rest::Room(_));
        if !self.friend && m < 0.010 && (m >= 2. * AGREEMENT || fine) && deg < 1.6 {
            // At least three reads fit in this burst even at 20 Hz. Do
            // not keep the worker spinning on a permanently noisy edge.
            if deg > 0.3 {
                self.settling_until = None;
            } else if self.small.is_none() || self.settling_until.is_none_or(|end| now >= end + CHECK) {
                self.settling_until = Some(now + Duration::from_millis(160));
            }
            let (count, first) = self.small.filter(|(r, _, _, from_mirror)| {
                if self.settle_release && *from_mirror != mirror { return false; }
                let (d, angle) = apart(r.local(), seen.local());
                d <= AGREEMENT && angle <= 0.3
            }).map_or((1, at), |(_, n, first, _)| (n.saturating_add(1), first));
            // A correlated angular wobble can also bias the fitted centre.
            // Only fast-settle a translation when the original plane agrees
            // within the same angular noise floor. Otherwise require evidence
            // beyond the burst instead of counting adjacent frames as votes.
            if count >= 3 && (deg <= 0.3 || at - first >= BURST) {
                self.rest = Some(seen);
                self.settle_release = false;
                self.small = None;
            } else {
                self.small = Some((seen, count, first, mirror));
            }
            self.pending = None;
            return;
        }
        self.small = None;
        if (confirmed || following_picture) && !self.friend && (m >= 0.010 || deg >= 1.6) {
            self.follows = following_picture;
            self.rest = Some(seen);
            self.pending = None;
            return;
        }
        // A still guest must establish motion before a fast swing can
        // bypass confirmation. At rest allow a normal 1 m/s reach only.
        let reaching = self.friend_moved.is_some_and(|t| now.duration_since(t) <= CONFIRM);
        let speed = if reaching { 4.0 } else { 1.0 };
        if self.friend && interval.is_some_and(|dt| m <= speed * dt.min(0.05) && deg <= 100.0 * speed * dt.min(0.05)) {
            if m > 0.002 || deg > 0.3 {
                self.friend_moved = Some(now);
                self.rest = Some(seen);
            }
            self.pending = None;
            return;
        }
        // One outlier never moves a resting screen. Enter at 10 mm / 1.6 degrees,
        // disarm below 5 mm / 0.8 degrees and require two agreeing independent looks.
        if m < 0.005 && deg < 0.8 {
            self.pending = None;
            return;
        }
        if let Some((candidate, first)) = self.pending {
            let (delta, turn) = apart(candidate.local(), seen.local());
            if at <= first || at - first < Duration::from_millis(20) {
                return;
            }
            // Only extrapolation depends on cadence. A fresh, stationary repeat is still evidence.
            if delta <= 0.008 && turn <= 1.25 {
                self.rest = Some(candidate.toward(&seen, 0.5));
                self.pending = None;
                return;
            }
            // After a throw or a stick move, a second sighting can be further along
            // the same path instead of stationary. Require forward travel at a
            // plausible speed. Two unrelated outliers cannot steer a resting screen.
            if (self.friend || self.moving_until.is_some_and(|until| now < until)) && at - first <= CONFIRM {
                use crate::overlay::floating::space::{dot, position, sub, unit};
                let prev = position(candidate.local());
                let a = unit(sub(prev, position(old.local())));
                let b = unit(sub(position(seen.local()), prev));
                let dt = (at - first).as_secs_f32();
                if delta <= 4.0 * dt && turn <= 400.0 * dt && a.zip(b).is_some_and(|(a, b)| dot(a, b) > 0.85) {
                    self.follows = true;
                    self.rest = Some(seen);
                    self.pending = None;
                    self.burst_until = Some(now + BURST);
                    self.moving_until = self.burst_until;
                    return;
                }
            }
        }
        self.pending = (m >= 0.010 || deg >= 1.6).then_some((seen, at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;


    // Real compositor timestamps, closest stand-in OSC sample and measured
    // exposed area. Replay the loss of the window without letting the video
    // make its own next observation by deliberately uncovering the tag.
    struct Sample {
        ms: u64,
        pushed: bool,
        vx: f32,
        vz: f32,
        yaw: f32,
        bare: bool,
        top: u32,
    }

    fn visibility(name: &str) -> Vec<Sample> {
        include_str!("../../../hand_player/fixtures/production/visibility.csv").lines().skip(1).filter_map(|line| {
            let f: Vec<_> = line.split(',').collect();
            (f[0] == name).then(|| Sample {
                ms: f[2].parse().unwrap(), pushed: f[3] == "1",
                vx: f[4].parse().unwrap(), vz: f[5].parse().unwrap(), yaw: f[6].parse().unwrap(),
                bare: f[7] == "1", top: f[8].parse().unwrap(),
            })
        }).collect()
    }

    fn replay_room(name: &str, card: Matrix34) {
        let samples = visibility(name);
        let start = Instant::now();
        let bare: u64 = samples.windows(2).filter(|pair| pair[0].bare).map(|p| p[1].ms - p[0].ms).sum();
        assert!(bare > 0);
        let mut worst = 0;
        for (mut yaw, lead) in [-25., -0.1, 0., 0.9, 37.].into_iter().flat_map(|angle| [(angle, 0), (angle, 1)]) {
            let mut a = Anchor { rest: Some(Rest::Room(card)), ..Default::default() };
            a.update(start, None, false, 0, [None; 2], None);
            let mut map = pose(0., yaw);
            a.advance(start, map);
            // The eye image was exposed between display samples. Re-easing
            // identical map endpoints must not turn a still room into motion.
            let origin = start + Duration::from_millis(150);
            a.advance(origin, map);
            a.correct_from(origin, start + Duration::from_millis(22), Rest::Room(card), true, false, true);
            let initial = space::orthonormal(&map).unwrap();
            let mut last = 0;
            let mut loss = 0;
            for (i, r) in samples.iter().enumerate() {
                let t = origin + Duration::from_millis(r.ms);
                let dt = r.ms - last;
                assert_eq!((r.vx, r.vz), (0., 0.));
                // Repeat with the angular rate delivered one display
                // sample earlier than the independently polled stick.
                yaw += samples.get(i + lead).unwrap_or(r).yaw * (dt as f32 * 0.001);
                map = pose(0., yaw);
                a.advance(t, map);
                a.distance_check(t, &Matrix34::IDENTITY, 0.6);
                a.environment(t, None, 0, r.pushed);
                if a.opacity(t) != 1. || a.placement().is_none() { loss += dt; }
                let delta = space::compose(&map, &space::inverse(&initial));
                let expected = space::compose(&delta, &card);
                assert!(apart(&expected, a.rest.unwrap().local()).0 < 0.001);
                last = r.ms;
            }
            worst = worst.max(loss);
        }
        println!("{name}: recorded bare {bare} ms, replay lost or fading {worst} ms");
        assert_eq!(worst, 0, "{name}");
    }

    #[test]
    fn production_peripheral_room_stays_opaque() {
        replay_room("nearflicker", crate::hand_player::screen_watch::production_frames::visibility_planes()[0]);
    }

    #[test]
    fn a_recentre_invalidates_even_a_recent_peripheral_fix() {
        let start = Instant::now();
        let card = crate::hand_player::screen_watch::production_frames::visibility_planes()[0];
        let mut a = Anchor { rest: Some(Rest::Room(card)), ..Default::default() };
        a.observe(start, start, Rest::Room(card), true);
        a.distance_check(start, &Matrix34::IDENTITY, 0.6);
        a.recenter(start + Duration::from_millis(10));
        for ms in [20, 200, 600] {
            let at = start + Duration::from_millis(ms);
            a.distance_check(at, &Matrix34::IDENTITY, 0.6);
            a.environment(at, None, 0, false);
        }
        assert!(a.placement().is_none());
    }

    #[test]
    fn production_loaded_reversals_keep_the_drop() {
        let card = crate::hand_player::screen_watch::production_frames::visibility_planes()[1];
        for name in ["retryreverse", "retryturn"] { replay_room(name, card); }
    }

    #[test]
    fn production_far_return_waits_for_a_fresh_fix() {
        let card = crate::hand_player::screen_watch::production_frames::visibility_planes()[2];
        for name in ["approach", "returnlong"] {
            let rows = visibility(name);
            let start = Instant::now();
            let mut a = Anchor::default();
            let mut far = card;
            far.m[2][3] -= 20.;
            a.rest = Some(Rest::Room(far));
            a.advance(start, Matrix34::IDENTITY);
            a.observe(start, start, Rest::Room(far), true);
            for ms in [1400, 2000] {
                let t = start + Duration::from_millis(ms);
                a.distance_check(t, &Matrix34::IDENTITY, 0.6);
                a.environment(t, None, 0, false);
            }
            assert!(a.placement().is_none());
            let mut map = Matrix34::IDENTITY;
            let mut previous = 0;
            let mut peak = 0;
            for (i, r) in rows.iter().enumerate() {
                let t = start + Duration::from_millis(2100 + r.ms);
                let dt = (r.ms - previous) as f32 * 0.001;
                map.m[0][3] -= r.vx * dt;
                map.m[2][3] += r.vz * dt;
                a.advance(t, map);
                a.distance_check(t, &Matrix34::IDENTITY, 0.6);
                a.environment(t, None, 0, r.pushed);
                if r.top > 0 {
                    // Give even a fully decoded but delayed picture the
                    // chance to relight the stale plane during the step.
                    assert!(r.vz > 1.);
                    let at = t - Duration::from_millis(78);
                    a.correct_from(t, at, Rest::Room(card), true, true, false);
                    if a.placement().is_some() || a.opacity(t) > 0. { peak = peak.max(r.top); }
                }
                if i == rows.len() - 1 {
                    for ms in [350, 400] {
                        let now = t + Duration::from_millis(ms);
                        a.advance(now, map);
                        a.environment(now, None, 0, false);
                        a.correct_from(now, now - Duration::from_millis(48), Rest::Room(card), true, true, false);
                        if ms == 350 {
                            assert!(a.placement().is_some());
                            assert_eq!(a.opacity(now), 0.);
                            let alpha = a.opacity(now + Duration::from_millis(22));
                            assert!(alpha > 0. && alpha < 1.);
                        }
                    }
                    assert!(apart(a.placement().unwrap().local(), &card).0 < 0.002);
                    assert_eq!(a.opacity(t + Duration::from_millis(650)), 1.);
                }
                previous = r.ms;
            }
            println!("{name}: exposed upper band permitted during return {peak} px");
            assert_eq!(peak, 0);
        }
    }

    #[test]
    fn production_delayed_hand_fix_cannot_drag_a_reach_backwards() {
        for h in [0, 1] {
            for hz in [72, 90, 120] {
                let t = Instant::now();
                let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
                a.update(t, Some(h), false, 0, [Some(pose(0., 0.)); 2], None);
                for i in 0..=hz {
                    let now = t + Duration::from_secs_f32(i as f32 / hz as f32);
                    let p = pose((now.duration_since(t).as_secs_f32() * 0.5).min(0.25), 0.);
                    let draw = a.draw_hand(now, p);
                    if (hz / 4..=hz * 2 / 3).contains(&i) {
                        // A delayed but apparently high quality solve from
                        // the moving mesh must not recalibrate the grip.
                        a.correct(now, now - Duration::from_millis(200), Rest::Hand(h, pose(-0.035, 0.)), true, true);
                    }
                    assert_eq!(*a.rest.unwrap().local(), Matrix34::IDENTITY);
                    if i == hz { assert_eq!(draw, p); }
                }
                let at = t + Duration::from_secs(1);
                a.correct(at, at, Rest::Hand(h, pose(0.017, 0.)), true, true);
                assert_eq!(*a.rest.unwrap().local(), pose(0.017, 0.));
            }
        }
    }

    #[test]
    fn production_small_unreadable_screen_fades_even_after_stopping() {
        let start = Instant::now();
        for width in orbiters_contracts::n4n0::player::WIDTHS {
            let p = pose(20. * width, 0.);
            let mut a = Anchor { rest: Some(Rest::Room(p)), ..Default::default() };
            a.observe(start, start, Rest::Room(p), true);
            for ms in [0, 1400, 1600, 1800, 1950, 30000] {
                let now = start + Duration::from_millis(ms);
                a.distance_check(now, &Matrix34::IDENTITY, width);
                a.environment(now, None, 0, false);
                let alpha = a.opacity(now);
                if ms <= 1600 { assert_eq!(alpha, 1.); }
                if ms == 1800 { assert!(alpha > 0. && alpha < 1.); }
                if ms >= 1950 { assert_eq!(alpha, 0.); }
            }
            let at = start + Duration::from_secs(31);
            a.observe(at, at, Rest::Room(p), true);
            assert_eq!(a.opacity(at), 1.);
        }
    }

    #[test]
    fn production_missing_osc_lift() {
        let start = Instant::now();
        let data = include_str!("../../../hand_player/fixtures/production/no-osc-grip.csv");
        let mut a = Anchor::default();
        let [screen, lifted] = crate::hand_player::screen_watch::production_frames::missing_osc_lift();
        assert!(lifted.m[1][3] > screen.m[1][3] + 0.020);
        a.update(start, None, false, 0, [None; 2], None);
        a.rest = Some(Rest::Room(screen));
        let mut peak = 0;
        let mut follows = false;
        for line in data.lines().skip(1) {
            let r: Vec<f32> = line.split(',').map(|s| s.parse().unwrap()).collect();
            let now = start + Duration::from_millis(r[0] as u64);
            let (s, c) = r[5].to_radians().sin_cos();
            let hand = Matrix34 { m: [[c, 0., s, r[2]], [0., 1., 0., r[3]], [-s, 0., c, r[4]]] };
            let hands = [None, Some(hand)];
            a.advance(now, Matrix34::IDENTITY);
            a.observe(now, now, Rest::Room(screen), r[0] < 1100.);
            let grip = r[1] > 0.;
            // Window frame 20 was copied +1270 ms and completed +1304 ms.
            let observed = (r[0] == 1322.).then_some((start + Duration::from_millis(1270), lifted));
            let carrier = a.local_grip(now, [None, Some(grip)], hands, 0.6, observed);
            if grip && r[0] >= 1322. { assert_eq!(carrier, Some(1)); }
            a.update(now, carrier, false, 0, hands, None);
            let mut draw = hands;
            if let Some(h) = carrier { draw[h] = Some(a.draw_hand(now, hand)); }
            let p = a.placement().unwrap().pose(draw).unwrap();
            if r[6] > peak as f32 {
                peak = r[6] as usize;
                follows = carrier == Some(1) && p.m[1][3] - screen.m[1][3] > 0.14;
            }
        }
        assert_eq!(peak, 307556);
        assert!(follows, "room anchor left {peak} native pixels exposed");
        assert!(matches!(a.rest, Some(Rest::Room(_))));
    }

    #[test]
    fn local_trial_requires_a_handle_and_a_moving_card() {
        let start = Instant::now();
        for h in 0..2 {
            for x in [0., 0.3, -0.3, 0.6] {
                let mut a = Anchor::default();
                let mut hands = [None; 2];
                hands[h] = Some(pose(x, 0.));
                let mut grips = [None; 2];
                grips[h] = Some(true);
                let screen = pose(0., 0.);
                a.update(start, None, false, 0, hands, None);
                a.rest = Some(Rest::Room(screen));
                a.last_seen = Some(start);
                let trial = a.local_grip(start, grips, hands, 0.6, None);
                assert_eq!(trial, (x.abs() == 0.3).then_some(h));
                a.update(start, trial, false, 0, hands, None);
                hands[h] = Some(pose(x+0.12, 0.));
                a.local_grip(start + HAND_DRAW, grips, hands, 0.6, None);
                let t = start + CONFIRM;
                assert_eq!(a.local_grip(t, grips, hands, 0.6, Some((t, screen))), None);
                assert_eq!(a.rest, Some(Rest::Room(screen)));
                assert_eq!(a.local_grip(t, grips, hands, 0.6, None), None);
            }
        }
    }

    #[test]
    fn production_carry_uses_game_draw_time() {
        // Recorded controller samples and two independent landmarks on the same
        // compositor image. Use only the stationary endpoints to map grip Y to
        // movie Y. The gap between pose sampling and presentation is already
        // in the recorded movie, so replay the *additional* delay on that trace.
        for clip in [include_str!("../../../hand_player/fixtures/production/carry-track.csv"),
                     include_str!("../../../hand_player/fixtures/production/carry-dev.csv")] {
            let rows: Vec<Vec<f32>> = clip.lines().skip(1).map(|s| s.split(',').map(|x| x.parse().unwrap()).collect()).collect();
            let start = Instant::now();
            let first = &rows[0];
            let end = rows.last().unwrap();
            let scale = (end[4] - first[4]) / (end[3] - first[3]);
            let mut a = Anchor::default();
            let hand = |y| { let mut p = Matrix34::IDENTITY; p.m[1][3] = y; p };
            a.rest = Some(Rest::Room(hand(first[2] + 0.02)));
            a.update(start, Some(1), false, 0, [None, Some(hand(first[2]))], None);
            let mut peak = 0f32;
            let mut peak_hand = 0f32;
            for r in &rows {
                let t = start + Duration::from_millis((r[1] - first[1]) as u64);
                let mut m = hand(r[2]);
                // A second linear channel carries the observed top of the
                // picture through the same interpolation as the hand.
                m.m[0][3] = (r[4] - first[4]) * 0.0004;
                let sample = a.draw_hand(t, m);
                let observed = sample.m[0][3] / 0.0004 + first[4];
                let expected = first[4] + (r[3] - first[3]) * scale;
                peak = peak.max((observed - expected).abs());
                let target = a.rest.unwrap().pose([None, Some(sample)]).unwrap();
                let progress = (target.m[1][3] - 0.02 - first[2]) / (end[2] - first[2]);
                let truth = (r[3] - first[3]) / (end[3] - first[3]);
                peak_hand = peak_hand.max((progress - truth).abs());
            }
            println!("carry eye top peak {peak:.1} px, hand phase error {peak_hand:.3}");
            // The original movie led the grip by 92/97 px. Require at least
            // a third less peak slip on each recording, including the stop.
            assert!(peak < 60. && peak_hand < 0.23);
        }
    }

    #[test]
    fn production_far_motion_needs_new_optical_evidence() {
        let start = Instant::now();
        for hz in [72, 90, 120] {
            let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
            a.advance(start, Matrix34::IDENTITY);
            a.observe(start, start, Rest::Room(pose(0., 0.)), true);
            for i in 1..=hz*3 {
                let t = start + Duration::from_secs_f32(i as f32 / hz as f32);
                a.advance(t, pose(i.min(hz) as f32 / hz as f32, 0.));
                a.environment(t, None, i, i <= hz);
                if i < hz / 4 { assert!(a.placement().is_some()); }
                if i >= hz { assert!(a.placement().is_none(), "continued integrating without a single read"); }
            }
            for ms in [3100, 3150] {
                let t = start + Duration::from_millis(ms);
                a.observe(t, t, Rest::Room(pose(0.7, 0.)), true);
            }
            assert!(a.placement().is_some());
        }
    }

    #[test]
    fn production_short_render_stall_retains_the_last_good_frame() {
        for gap in [161, 190, 250, 309] {
            let start = Instant::now();
            let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
            a.advance(start, Matrix34::IDENTITY);
            a.observe(start, start, Rest::Room(pose(0., 0.)), true);
            a.environment(start, None, 0, true);
            for ms in [gap, 700] {
                let t = start + Duration::from_millis(ms);
                a.advance(t, Matrix34::IDENTITY);
                a.environment(t, None, 0, false);
                assert_eq!(a.placement().is_some(), ms == gap);
            }
        }
    }

    #[test]
    fn production_release_rejects_the_in_flight_frame_and_settles_on_fresh_readings() {
        let [straddling, first, last] = crate::hand_player::screen_watch::production_frames::released();
        let now = Instant::now();
        let mut anchor = Anchor::default();
        let mut slipped = first;
        // Offset the starting overlay by the measured left and bottom gaps
        // in the released clip. Convert pixels using that eye's projection.
        slipped.m[0][3] += 33. * -first.m[2][3] * 2.215 / 1584.;
        slipped.m[1][3] += 47. * -first.m[2][3] * 2.276 / 1728.;
        let hands = [None, Some(Matrix34::IDENTITY)];
        anchor.update(now - Duration::from_secs(1), Some(1), false, 0, hands, Some(slipped));
        anchor.update(now, None, false, 0, hands, Some(slipped));
        anchor.correct_from(now, now - Duration::from_millis(29), Rest::Room(straddling), true, false, false);
        assert!(apart(anchor.placement().unwrap().local(), &first).0 > 0.01);
        for (ms, actual) in [(486, first), (1351, last)] {
            let exposure = now + Duration::from_millis(ms);
            anchor.correct_from(exposure + Duration::from_millis(75), exposure, Rest::Room(actual), true, false, false);
        }
        let (shift, angle) = apart(anchor.placement().unwrap().local(), &last);
        assert!(shift < 0.002 && angle < 0.3, "release error {shift} m, {angle} degrees");

        // Sweep the small residual left after a transfer. Replaying a
        // single stationary image here models stable, independent polls.
        // A repeated delivery and a compositor observation must not count.
        for mm in [1., 2., 3., 3.9, 5., 8.] {
            let mut a = Anchor::default();
            let mut offset = first;
            offset.m[0][3] += mm / 1000.;
            a.update(now - Duration::from_secs(1), Some(1), false, 0, hands, Some(offset));
            a.update(now, None, false, 0, hands, Some(offset));
            for (ms, mirror) in [(50, false), (50, false), (100, true), (150, false), (200, false), (250, false)] {
                let t = now + Duration::from_millis(ms);
                a.correct_from(t, t, Rest::Room(first), true, false, mirror);
                let error = apart(a.placement().unwrap().local(), &first).0;
                if ms < 250 { assert!(error > 0.0005, "premature correction at {ms} ms"); }
                else { assert!(error < 0.0001, "{mm} mm still off by {error} m"); }
            }
        }
    }

    // Identical scripted observations for both policies. This isolates anchoring
    // and refresh cadence, not image recognition or VRChat's rendering latency.
    #[test]
    fn replay_player_motion() {
        let start = Instant::now();
        for case in ["appearance", "grab", "release", "throw", "head turn", "stick turn", "walk", "size",
                     "avatar height", "friend", "cropped", "covered", "low fps", "recenter", "jitter"] {
            let initial = pose(0., 0.);
            let mut anchor = Anchor::default();
            let mut old = None::<Rest>;
            let mut last = None;
            let mut delay = [None; 2];
            let mut settle = [0; 2];
            let mut peak = [(0.0f32, 0.0f32); 2];
            let mut checks = 0;
            for ms in (0..=3000u64).step_by(10) {
                let t = start + Duration::from_millis(ms);
                let elapsed = ms.saturating_sub(1000);
                let active = ms >= 1000;
                let travel = (elapsed as f32 / 500.).min(1.);
                let (x, yaw) = match case {
                    "appearance" if !active => continue,
                    "grab" | "throw" | "friend" => (0.25 * travel, 25. * travel),
                    "release" => (0., 0.),
                    "stick turn" | "recenter" if active => (0.3, 35.),
                    "walk" | "low fps" | "cropped" | "covered" if active => (0.1, 0.),
                    "avatar height" | "size" if active => (0., 3.),
                    _ => (0., 0.),
                };
                let real = pose(x, yaw);
                let held = (case == "grab" && active) || (matches!(case, "release" | "throw") && !active);
                let hands = [Some(if case == "release" { pose(0.25 * travel, 0.) } else { real }), None];
                let carrier = held.then_some(0);
                let changing = case == "size" && active;
                anchor.environment(t, Some(if case == "avatar height" && active { 1.8 } else { 1.6 }),
                    u64::from(case == "walk" && active), case == "stick turn" && elapsed < 100 && active);
                anchor.update(t, carrier, case == "friend" && active, u8::from(changing), hands, last);
                if ms == 1000 {
                    old = old.and_then(|r| r.pose(hands)).map(|p| Rest::at(&p, carrier.map(|i| (i, hands[i].unwrap()))));
                }
                let visible = !matches!(case, "covered" | "cropped") || !active || elapsed >= 450;
                let steady = !(case == "head turn" && active && elapsed < 400);
                let reading = if case == "jitter" && active {
                    // Noise with no beat of its own at the pace of the looks (every 200 ms here since batch 1235: one that turned every 100 ms read as a place).
                    pose([0.006, -0.005, -0.006, 0.004, -0.006, 0.005, 0.006, -0.004][(ms / 50 % 8) as usize], 0.6)
                } else if !steady { pose(0.2, 20.) } else { real };
                let seen = Rest::at(&reading, carrier.map(|i| (i, hands[i].unwrap())));
                let period = if case == "low fps" { 200 } else { 50 };
                if visible && ms % period == 0 && anchor.due(t) {
                    checks += 1;
                    anchor.observe(t, t, seen, steady);
                }
                if visible && ms % period.max(100) == 0 && (steady || old.is_none()) {
                    old = Some(match old {
                        Some(r) if r.same_kind(&seen) => {
                            let (m, d) = apart(r.local(), seen.local());
                            if m > 0.08 || d > 12. { seen } else { r.toward(&seen, 0.6) }
                        }
                        _ => seen,
                    });
                }
                last = anchor.rest.and_then(|r| r.pose(hands));
                if !active { continue; }
                for (i, shown) in [old.and_then(|r| r.pose(hands)), last].into_iter().enumerate() {
                    let Some(shown) = shown else { settle[i] = elapsed + 10; continue };
                    let (m, deg) = apart(&shown, &real);
                    peak[i].0 = peak[i].0.max(m * 1000.);
                    peak[i].1 = peak[i].1.max(deg);
                    if delay[i].is_none() && (case == "appearance" || apart(&initial, &shown).0 > 0.001 || apart(&initial, &shown).1 > 0.1) {
                        delay[i] = Some(elapsed);
                    }
                    if m > 0.005 || deg > 1.0 { settle[i] = elapsed + 10; }
                }
            }
            println!("{case}: peak mm/deg {peak:.2?} first movement ms {delay:?} settled ms {settle:?} checks {checks}");
            assert!(last.is_some() && settle[1] < 1600, "{case}");
            if matches!(case, "grab" | "release" | "head turn" | "jitter") {
                assert!(peak[1].0 < 0.1 && peak[1].1 < 0.1, "{case}");
            }
            if matches!(case, "throw" | "friend") { assert!(peak[1].0 < peak[0].0); }
        }
    }

    fn pose(x: f32, yaw: f32) -> Matrix34 {
        let (s, c) = yaw.to_radians().sin_cos();
        Matrix34 { m: [[c, 0., s, x], [0., 1., 0., 1.4], [-s, 0., c, -0.75]] }
    }

    #[test]
    fn no_relock_on_jitter_a_single_outlier_or_a_stale_frame() {
        let t = Instant::now();
        let initial = Rest::Room(pose(0., 0.));
        let mut a = Anchor { rest: Some(initial), ..Default::default() };
        for i in 0..60 {
            let at = t + Duration::from_millis(i * 100);
            let d = if i == 30 { 0.25 } else if i % 2 == 0 { 0.006 } else { -0.003 };
            a.observe(at, at, Rest::Room(pose(d, 0.5)), true);
            assert_eq!(a.rest, Some(initial));
        }
        let at = t + Duration::from_secs(7);
        let moved = Rest::Room(pose(0.25, 30.));
        a.observe(at, at, moved, true);
        assert!(a.due(at));
        a.observe(at, at, moved, true);
        assert_eq!(a.rest, Some(initial));
        a.observe(at, at - Duration::from_millis(400), moved, true);
        assert_eq!(a.rest, Some(initial));
        let later = at + Duration::from_millis(50);
        a.observe(later, later, moved, true);
        assert!(apart(a.rest.unwrap().local(), moved.local()).0 < 0.001);
        // Seen in VRChat's window it is looked for five times a second, in the eye less often.
        assert!(!a.due(later + Duration::from_millis(150)));
        assert!(a.due(later + Duration::from_millis(200)));
        a.by_window = false;
        assert!(!a.due(later + Duration::from_millis(500)));
        assert!(a.due(later + Duration::from_millis(700)));
    }

    #[test]
    fn transfer_while_untracked_does_not_send_the_screen_to_the_other_hand() {
        let t = Instant::now();
        let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
        a.update(t, Some(1), false, 0, [None; 2], None);
        let hands = [None, Some(pose(0.1, 0.))];
        a.update(t, Some(1), false, 0, hands, None);
        let shown = a.rest.unwrap().pose([None, Some(pose(0.4, 0.))]).unwrap();
        assert!((shown.m[0][3] - 0.3).abs() < 1e-5);
        a.update(t, None, false, 0, [None; 2], Some(shown));
        assert_eq!(a.rest, Some(Rest::Room(shown)));
        a.update(t, None, true, 0, [None; 2], Some(shown));
        let later = t + Duration::from_secs(2);
        assert!(a.due(later));
        a.observe(later, later, Rest::Room(pose(0.8, 0.)), true);
        assert_eq!(a.rest, Some(Rest::Room(shown)));
        let again = later + Duration::from_millis(50);
        a.observe(again, again, Rest::Room(pose(0.8, 0.)), true);
        assert_eq!(a.rest, Some(Rest::Room(pose(0.8, 0.))));
    }

    #[test]
    fn cadence_and_friend_edges() {
        let t = Instant::now();
        for dt in [50, 200, 350, 400, 500] {
            let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
            for i in 1..=2 {
                let now = t + Duration::from_millis(dt * i);
                a.observe(now, now, Rest::Room(pose(0.1, 0.)), true);
                assert_eq!(a.rest.unwrap().local().m[0][3], if i == 1 { 0. } else { 0.1 });
            }
        }
        let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
        a.update(t, None, true, 0, [None; 2], None);
        a.observe(t, t, Rest::Room(pose(0.3, 0.)), true);
        assert_eq!(a.rest.unwrap().local().m[0][3], 0.);
        for i in 1..=20 {
            let now = t + Duration::from_millis(i * 100);
            a.update(now, None, i % 2 == 0, 0, [None; 2], None);
            a.observe(now, now - Duration::from_millis(45), Rest::Room(pose(0.25, 0.)), true);
        }
        assert_eq!(a.rest.unwrap().local().m[0][3], 0.25);
        assert!(!a.fast(t + Duration::from_secs(60)));
    }

    #[test]
    fn wall_platform_push_and_world_speed() {
        use orbiters_translate::motion::{Input, Locomotion};
        for (case, stick, speed, truth) in [
            ("blocked", 0.4, 0., 0.), ("blocked", 0.625, 0., 0.), ("blocked", 1., 0., 0.),
            ("platform", 0., 1., 1.), ("station", 0., 1.5, 1.5),
            ("push", 0., -2., -2.), ("custom", 0.625, 2., 2.), ("custom", 0.4, 3., 3.),
            ("false-report", 0.625, 1., 0.),
        ] {
            for period in [0, 50, 200] {
                let mut worst = [0f32; 3];
                for hz in [72u64, 90, 120] {
                    let t = Instant::now();
                    let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
                    a.update(t, None, false, 0, [None; 2], None);
                    let mut model = Locomotion::default();
                    let mut next = period;
                    for i in 0..=3 * hz {
                        let ms = i * 1000 / hz;
                        let now = t + Duration::from_millis(ms);
                        let seconds = ms as f64 / 1000.;
                        let active = ms < 2000;
                        let v = if active { speed } else { 0. };
                        model.osc_value(seconds, "InStation", if case == "station" { 1. } else { 0. });
                        model.osc_value(seconds, "VelocityX", -v);
                        model.osc_value(seconds, "AngularY", 0.);
                        crate::overlay::world_motion::player_step(&mut model, &Input {
                            now: seconds, head: Matrix34::IDENTITY.m, walk: [if active { -stick } else { 0. }, 0.],
                            turn: if case == "blocked" { 1. } else { 0. }, turn_in_steps: false, menu_up: false, grip: false,
                        });
                        a.advance(now, Matrix34 { m: model.to_tracking });
                        a.environment(now, None, i, active);
                        let at = |s: f32| pose(s.min(2.) * truth, 0.);
                        if period > 0 && ms >= next {
                            next += period;
                            if ms >= 65 && a.due(now) {
                                a.observe(now, now - Duration::from_millis(65), Rest::Room(at(seconds as f32 - 0.065)), true);
                            }
                        }
                        let error = apart(a.rest.unwrap().local(), &at(seconds as f32)).0 * 1000.;
                        worst[0] = worst[0].max(error);
                        if active { worst[1] = worst[1].max(error); }
                        if error > 5. { worst[2] = worst[2].max(ms as f32 + (1000. / hz as f32).ceil()); }
                    }
                }
                println!("{case} stick={stick} speed={speed} images={period} peak/moving/last_bad_plus_frame={worst:.3?}");
                if case == "false-report" {
                    if period > 0 { assert!(worst[2] < (period * 2 + 85) as f32); }
                } else {
                    assert!(worst[1] < 0.1);
                    assert!(worst[0] < 0.1, "integrate up to the actual stop timestamp");
                    assert_eq!(worst[2], 0.);
                }
            }
        }
    }

    #[test]
    fn delayed_and_change_only_platform_telemetry() {
        use orbiters_translate::motion::{Input, Locomotion};
        // A 1 m/s ride beginning and ending between display turns. The
        // engine may send only the transitions. The view arrives 65 ms late.
        for mode in ["delayed", "changes", "silent"] {
            let mut worst = [0f32; 3];
            for hz in [72u64, 90, 120] {
                let t = Instant::now();
                let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
                a.update(t, None, false, 0, [None; 2], None);
                let mut model = Locomotion::default();
                let mut next = 50;
                let truth = |ms: u64| pose(ms.saturating_sub(100).min(2000) as f32 * 0.001, 0.);
                let mut last = 0.;
                for i in 0..=3 * hz {
                    let ms = i * 1000 / hz;
                    let sec = ms as f64 * 0.001;
                    let now = t + Duration::from_millis(ms);
                    let speed = if (165..2165).contains(&ms) { -1. } else { 0. };
                    if mode == "delayed" || mode == "changes" && speed != last {
                        model.osc_value(sec, "VelocityX", speed);
                    }
                    last = speed;
                    crate::overlay::world_motion::player_step(&mut model, &Input { now: sec, head: Matrix34::IDENTITY.m,
                        walk: [0.; 2], turn: 0., turn_in_steps: false, menu_up: false, grip: false });
                    a.advance(now, Matrix34 { m: model.to_tracking });
                    a.environment(now, None, 0, false);
                    if ms >= next {
                        next += 50;
                        if ms >= 65 && a.due(now) {
                            a.observe(now, now - Duration::from_millis(65), Rest::Room(truth(ms - 65)), true);
                        }
                    }
                    let e = apart(a.rest.unwrap().local(), &truth(ms)).0 * 1000.;
                    worst[0] = worst[0].max(e);
                    if (800..2100).contains(&ms) { worst[1] = worst[1].max(e); }
                    if ms >= 2100 && e > 5. { worst[2] = worst[2].max((ms - 2100) as f32 + (1000. / hz as f32).ceil()); }
                }
            }
            println!("ride {mode} peak/cruise/recovery={worst:.3?}");
            assert!(worst[1] < 5. && worst[2] <= 250.);
        }
    }

    #[test]
    fn moving_acquisition_and_single_guest_outlier() {
        let start = Instant::now();
        for speed in [0., 0.15, 0.2, 1., 2.] {
            for dual in [false, true] {
                let mut a = Anchor::default();
                a.update(start, None, false, 0, [None; 2], None);
                for i in 1..=3 {
                    let t = start + Duration::from_millis(i * 50);
                    a.correct(t, t, Rest::Room(pose(i as f32 * 0.05 * speed, 0.)), true, dual);
                }
                assert!(a.rest.is_some());
            }
        }
        for jump in [0.08, 0.12, 0.17, 0.2, 0.3] {
            let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
            a.update(start, None, true, 0, [None; 2], None);
            for (ms, x) in [(50, 0.), (100, jump), (150, 0.)] {
                let t = start + Duration::from_millis(ms);
                a.observe(t, t, Rest::Room(pose(x, 0.)), true);
                assert_eq!(a.rest.unwrap().local().m[0][3], 0.);
            }
        }
    }

    #[test]
    fn walk_and_recentre() {
        use orbiters_translate::motion::{Input, Locomotion};
        let t = Instant::now();
        for hz in [72, 90, 120] {
            for speed in [1.0, 1.1] {
                let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
                let mut model = Locomotion::default();
                let mut next = 50;
                let mut peak = 0f32;
                for i in 0..=hz {
                    let ms = i * 1000 / hz;
                    let now = t + Duration::from_millis(ms);
                    let seconds = ms as f64 / 1000.;
                    let truth = seconds as f32 * speed;
                    model.osc_value(seconds, "VelocityX", -1.);
                    crate::overlay::world_motion::player_step(&mut model, &Input {
                        now: seconds,
                        head: Matrix34::IDENTITY.m,
                        walk: [-0.625, 0.],
                        turn: 0.,
                        turn_in_steps: false,
                        menu_up: false,
                        grip: false,
                    });
                    a.advance(now, Matrix34 { m: model.to_tracking });
                    a.environment(now, None, 0, true);
                    if ms >= next {
                        next += 50;
                        if ms >= 65 && a.due(now) {
                            a.observe(now, now - Duration::from_millis(65), Rest::Room(pose(truth - 0.065 * speed, 0.)), true);
                        }
                    }
                    peak = peak.max((truth - a.rest.unwrap().local().m[0][3]).abs());
                }
                println!("walk {hz}Hz {speed} m/s peak {:.3}mm", peak * 1000.);
                assert!(peak < if speed == 1. { 0.001 } else { 0.03 });
            }
        }
        let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), checked: Some(t), ..Default::default() };
        a.recenter(t);
        for ms in [50, 100] {
            let now = t + Duration::from_millis(ms);
            assert!(a.due(now));
            a.observe(now, now, Rest::Room(pose(0.3, 0.)), true);
        }
        assert_eq!(a.rest.unwrap().local().m[0][3], 0.3);
    }

    #[test]
    fn turn_about_the_avatar_with_delayed_images() {
        use crate::overlay::world_motion::player_step;
        use orbiters_translate::motion::{turn_about, Input, Locomotion};
        for hz in [72, 90, 120] {
            for push in [0.6, 1.0] {
                for pivot in [0.1, 0.13] {
                    let t = Instant::now();
                    let initial = Rest::Room(pose(0., 0.));
                    let mut a = Anchor { rest: Some(initial), ..Default::default() };
                    let mut model = Locomotion::default();
                    let truth = |sec: f32| moved(initial, &Matrix34 { m: turn_about([0., 0., pivot], sec * (push - 0.5) * 7.) });
                    let mut next = 100;
                    let mut peak = 0f32;
                    let mut degrees = 0f32;
                    for i in 0..=hz {
                        let ms = i * 1000 / hz;
                        let sec = ms as f32 * 0.001;
                        let now = t + Duration::from_millis(ms);
                        model.osc_value(sec as f64, "AngularY", 600.);
                        player_step(
                            &mut model,
                            &Input {
                                now: sec as f64,
                                head: Matrix34::IDENTITY.m,
                                walk: [0.; 2],
                                turn: push,
                                turn_in_steps: false,
                                menu_up: false,
                                grip: false,
                            },
                        );
                        a.advance(now, Matrix34 { m: model.to_tracking });
                        a.environment(now, None, 0, true);
                        if ms >= next {
                            next += 50;
                            a.observe(now, now - Duration::from_millis(65), truth(sec - 0.065), true);
                        }
                        let (d, angle) = apart(a.rest.unwrap().local(), truth(sec).local());
                        peak = peak.max(d);
                        degrees = degrees.max(angle);
                    }
                    println!("turn {hz}Hz stick={push} pivot={pivot} peak {:.2}mm {degrees:.3}deg", peak * 1000.);
                    assert!(peak < if pivot == 0.1 { 0.001 } else { 0.035 });
                    assert!(degrees < 0.25);
                }
            }
        }
    }

    #[test]
    fn delayed_and_lost_edges() {
        let t = Instant::now();
        let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
        let hands = |x| [Some(pose(x, 0.)), None];
        let late = Duration::from_millis(100);
        let notice = t + late;
        let (at, grab) = a.transfer_hands(notice, Some(0), late, hands(0.1), |s| hands(0.1 + s));
        assert_eq!(at, t);
        a.update(at, Some(0), false, 0, grab, None);
        let shown = a.rest.unwrap().pose(hands(0.3)).unwrap();
        assert!((shown.m[0][3] - 0.3).abs() < 1e-5);
        let (at, drop) = a.transfer_hands(t + Duration::from_millis(400), None, late, hands(0.4), |s| hands(0.4 + s));
        a.update(at, None, false, 0, drop, Some(shown));
        assert!((a.rest.unwrap().pose(hands(0.5)).unwrap().m[0][3] - 0.3).abs() < 1e-5);
    }

    #[test]
    fn abrupt_and_small_corrections() {
        let t = Instant::now();
        for ms in [50, 200] {
            let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
            for i in 0..=1000 / ms {
                let now = t + Duration::from_millis(i * ms);
                a.update(now, None, false, 0, [None; 2], None);
                a.environment(now, None, 0, i * ms == 1000);
                if a.due(now) {
                    let x = if i * ms < 1000 { 0. } else { 0.1 };
                    a.correct(now, now, Rest::Room(pose(x, 0.)), true, true);
                }
            }
            assert_eq!(a.rest.unwrap().local().m[0][3], 0.1);
        }
        let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), placing: true, ..Default::default() };
        for i in 1..=3 {
            let now = t + Duration::from_millis(i * 650);
            a.observe(now, now, Rest::Room(pose(0.009, 0.)), true);
        }
        assert_eq!(a.rest.unwrap().local().m[0][3], 0.009);
    }

    /// At rest and seen in its place once, a screen seen less than 5 cm from there moves nothing, on the hand or in the room; from 5 cm, or
    /// turned, it is put right. While the person walks it is placed exactly.
    #[test]
    fn at_rest_less_than_five_centimetres_moves_nothing() {
        let start = Instant::now();
        let hands = [None, Some(Matrix34::IDENTITY)];
        for held in [false, true] {
            let at = |x: f32, yaw: f32| if held { Rest::Hand(1, pose(x, yaw)) } else { Rest::Room(pose(x, yaw)) };
            for (off, yaw, moves) in [(0.012, 0., false), (0.03, 0., false), (0.048, 5., false), (0.055, 0., true), (0.0, 12., true)] {
                let mut a = Anchor::default();
                a.update(start, held.then_some(1), false, 0, hands, Some(pose(0., 0.)));
                let mut look = |a: &mut Anchor, ms: u64, seen: Rest| {
                    let now = start + Duration::from_millis(ms);
                    a.update(now, held.then_some(1), false, 0, hands, None);
                    if let Some(p) = hands[1].filter(|_| held) { a.draw_hand(now, p); }
                    let at = now - Duration::from_millis(5);
                    a.correct_from(now, at, seen, true, false, false);
                    a.insist(now, at, seen, Default::default());
                };
                (1..=20).for_each(|i| look(&mut a, i * 100, at(0., 0.)));
                let before = a.rest.unwrap();
                (21..=60).for_each(|i| look(&mut a, i * 100, at(off, yaw)));
                let (m, deg) = apart(before.local(), a.rest.unwrap().local());
                assert_eq!(m > 0.0001 || deg > 0.01, moves, "held {held}, {off} m, {yaw} degrees: moved {m} m, {deg} degrees");
                if moves { assert!((m - off).abs() < 0.002 && (deg - yaw).abs() < 0.5); }
                if !held && !moves && off > 0.02 {
                    a.environment(start + Duration::from_millis(6100), None, 0, true);
                    (62..=66).for_each(|i| look(&mut a, i * 100, at(off, yaw)));
                    assert!(apart(a.rest.unwrap().local(), at(off, yaw).local()).0 < 0.002, "walking");
                }
            }
        }
    }

    #[test]
    fn unannounced_recentre_during_quiet_checks() {
        let start = Instant::now();
        let mut a = Anchor { rest: Some(Rest::Room(pose(0., 0.))), ..Default::default() };
        a.update(start, None, false, 0, [None; 2], None);
        for i in 1..=40 {
            let at = start + Duration::from_millis(i * 50);
            if a.due(at) {
                a.observe(at, at, Rest::Room(pose(if i <= 13 { 0. } else { 0.3 }, 0.)), true);
            }
            if a.rest.unwrap().local().m[0][3] > 0.25 {
                println!("unannounced recenter delay {}ms", i * 50 - 650);
                assert!(i * 50 - 650 <= 450);
                return;
            }
        }
        panic!("no reacquisition");
    }

    #[test]
    fn opaque_shift_sweep() {
        use crate::hand_player::{quad5 as q, screen_watch::{mirror_cards, Aim}};
        use crate::overlay::orbit::camera_track::Mirror;
        use Matrix34 as M;
        let m = Mirror::whole_eye([-1.2, 1.2, -1.2, 1.2]);
        let unit = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        let mut prior = M::IDENTITY;
        prior.m[2][3] = -0.8;
        let aim = Aim { key: 42, width: 0.6, prior_width: Some(0.6), prior: Some(prior) };
        let mut failures = Vec::new();
        let mut im = q::Luma::new(1600, 1600);
        for mm in [5, 10, 25, 50, 100, 150, 200, 300, 350, 400] {
            for sign in [-1., 1.] {
                let dx = mm as f64 * sign / 1.2;
                im.pixels.fill(118);
                let pix = unit.map(|[u,v]| [800. + dx + (u - 0.5) * 500., 800. + (v - 0.5) * 281.25]);
                q::draw_card(&mut im, &q::Homography::from_points(&unit, &pix).unwrap(), Some(42), None);
                for row in 659..942 { im.pixels[row*1600+550..row*1600+1050].fill(42); }
                let hits = mirror_cards(&im, [1600.; 2], &m, &M::IDENTITY, &[aim]);
                let truth = dx as f32 * 1.2;
                let error = hits.first().map(|r| (r.1.m[0][3] * 1000. - truth).abs());
                let start = Instant::now();
                let mut anchor = Anchor::default();
                anchor.rest = Some(Rest::Room(prior));
                anchor.update(start, None, false, 0, [None; 2], None);
                if let Some(hit) = hits.first() {
                    for i in 1..=8 {
                        let now = start + Duration::from_millis(i * 200);
                        if anchor.due(now) {
                            anchor.correct(now, now - Duration::from_millis(88), Rest::Room(hit.1), true, hit.4);
                        }
                    }
                }
                let shown_error = (anchor.rest.unwrap().local().m[0][3] * 1000. - truth).abs();
                if shown_error > 2. || error.is_none_or(|e| e > 2.) { failures.push((truth, error)); }
            }
        }
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn no_window_recovers_without_exposing_the_movie_for_thirty_seconds() {
        use crate::hand_player::{quad5 as q, screen_watch::{mirror_cards, Aim}};
        use crate::overlay::orbit::camera_track::Mirror;
        let mirror = Mirror::whole_eye([-1.2, 1.2, -1.2, 1.2]);
        let mut im = q::Luma::new(1600, 1600);
        im.pixels.fill(118);
        let unit = [[0.,0.], [1.,0.], [1.,1.], [0.,1.]];
        let shifted = unit.map(|[u,v]| [850. + (u - 0.5) * 500., 800. + (v - 0.5) * 281.25]);
        q::draw_card(&mut im, &q::Homography::from_points(&unit, &shifted).unwrap(), Some(42), None);
        for row in 659..942 { im.pixels[row*1600+550..row*1600+1050].fill(42); }
        let mut initial = Matrix34::IDENTITY;
        initial.m[2][3] = -0.8;
        let mut a = Anchor { rest: Some(Rest::Room(initial)), ..Default::default() };
        let t = Instant::now();
        for i in 1..=600 {
            let at = t + Duration::from_millis(i*50);
            a.environment(at, None, i, true);
            if i % 4 == 0 && i <= 8 {
                let aim = Aim { key: 42, width: 0.6, prior_width: None, prior: a.rest.and_then(|r| r.pose([None;2])) };
                let (_, p, _, _, confirmed) = mirror_cards(&im, [1600.;2], &mirror, &Matrix34::IDENTITY, &[aim])[0];
                a.correct(at, at - Duration::from_millis(88), Rest::Room(p), true, confirmed);
            }
            // After recovery the movie covers every mark. No further image can help.
            if i >= 8 { assert!((a.rest.unwrap().local().m[0][3] - 0.06).abs() < 0.002); }
        }
        println!("30s opaque fallback error {:.3}mm", (a.rest.unwrap().local().m[0][3] - 0.06).abs()*1000.);
    }
}

// From 2026-12-15 profile-1 captures. The camera stayed put in each take.
// Replaying the measured handle in image coordinates avoids assuming that
// OSC speed is the card's speed (it was exactly zero in the wall take).
#[cfg(test)]
mod live_motion {
    use super::*;
    const CAPTURE: &str = include_str!("../../../hand_player/fixtures/live-motion.csv");

    fn frames(name: &str) -> Vec<(u64, f32, f32, f32)> {
        CAPTURE.lines().skip(1).filter_map(|line| {
            let mut fields = line.split(',');
            if fields.next()? != name { return None; }
            let _frame = fields.next()?;
            let ms = fields.next()?.parse().unwrap();
            let x = fields.next()?.parse().unwrap();
            let y = fields.next()?.parse().unwrap();
            let gap = fields.next()?.parse::<f32>().unwrap().max(fields.next()?.parse().unwrap());
            Some((ms, x, y, gap))
        }).collect()
    }

    #[test]
    fn recorded_card_motion_without_an_osc_feed() {
        let start = Instant::now();
        let mut worst = 0.0f32;
        for (name, px) in [("walk", 560.), ("return", 560.), ("oscwalk", 550.), ("oscreturn", 550.),
                           ("oscturn", 550.), ("oscturnback", 550.), ("wall", 710.), ("oscgrabmove", 730.)] {
            let rows = frames(name);
            assert!(rows.len() >= 15);
            let (_, x0, y0, _) = rows[0];
            let mut anchor = Anchor { rest: Some(Rest::Room(Matrix34::IDENTITY)), ..Default::default() };
            let mut peak = 0.0f32;
            for (ms, x, y, _) in rows {
                let t = start + Duration::from_millis(ms);
                anchor.advance(t, Matrix34::IDENTITY);
                anchor.environment(t, None, 0, true);
                let mut pose = Matrix34::IDENTITY;
                pose.m[0][3] = (x - x0) * 0.6 / px;
                pose.m[1][3] = (y0 - y) * 0.6 / px;
                // At each captured observation, before considering unknown
                // inter-frame motion or readback time. One clear identified
                // card is sufficient while the prior is moving.
                anchor.correct(t, t, Rest::Room(pose), true, false);
                peak = peak.max(apart(anchor.rest.unwrap().local(), &pose).0 * 1000.);
            }
            println!("live {name}: max residual after sample {peak:.1} mm");
            worst = worst.max(peak);
        }
        assert!(worst < 10., "post-observation slip {worst} mm");
    }

    #[test]
    fn recorded_small_slip_keeps_the_reader_awake_until_settled() {
        let start = Instant::now();
        for (name, width) in [("oscwalk", 550.), ("oscreturn", 550.), ("oscturnback", 550.)] {
            let mut cases = 0;
            for (_, _, _, strip) in frames(name) {
                let d = strip * 0.6 / width;
                if !(0.004..0.010).contains(&d) { continue; }
                cases += 1;
                let mut a = Anchor { rest: Some(Rest::Room(Matrix34::IDENTITY)), placing: true, ..Default::default() };
                let mut measured = Matrix34::IDENTITY;
                measured.m[0][3] = d;
                for i in 0..=6 {
                    let t = start + Duration::from_millis(i * 25);
                    if a.due(t) { a.observe(t, t, Rest::Room(measured), true); }
                }
                assert!(apart(&measured, a.rest.unwrap().local()).0 < 0.002, "{name} {strip} px");
            }
            assert!(cases > 0);
        }
    }

    #[test]
    fn picture_only_expiry_counts_from_exposure_and_requires_new_evidence() {
        for age in [65, 100, 150, 200] {
            let at = Instant::now();
            let mut a = Anchor { rest: Some(Rest::Room(Matrix34::IDENTITY)), ..Default::default() };
            for ms in 0..=220 {
                let now = at + Duration::from_millis(ms);
                a.advance(now, Matrix34::IDENTITY);
                a.environment(now, None, 0, true);
                if ms == age { a.observe(now, at, Rest::Room(Matrix34::IDENTITY), true); }
                assert_eq!(a.placement().is_some(), ms <= 155, "age {age} at {ms}");
            }
            let t = at + Duration::from_millis(221);
            a.observe(t, t, Rest::Room(Matrix34::IDENTITY), true);
            assert!(a.placement().is_some());
        }
    }

    #[test]
    fn delayed_recorded_motion_reports_visible_lag_and_settles() {
        // Use the QPC times and measured grip locations, not the commanded
        // speed. Linear interpolation is only for comparing to a later display.
        for delay in [65, 100, 150] {
            for (name, px) in [("walk", 560.), ("return", 560.), ("oscwalk", 550.),
                               ("oscreturn", 550.), ("oscturn", 550.), ("oscturnback", 550.), ("wall", 710.)] {
                let rows = frames(name);
                let start = Instant::now();
                let mut a = Anchor { rest: Some(Rest::Room(Matrix34::IDENTITY)), ..Default::default() };
                let point = |i: usize| {
                    let mut p = Matrix34::IDENTITY;
                    p.m[0][3] = (rows[i].1 - rows[0].1) * 0.6 / px;
                    p.m[1][3] = (rows[0].2 - rows[i].2) * 0.6 / px;
                    Rest::Room(p)
                };
                let mut peak = 0.0f32;
                let mut last = 0.0;
                let mut visible = 0;
                let mut next = 0;
                let mut hidden = 0;
                for ms in (0..=rows.last().unwrap().0).step_by(10) {
                    let now = start + Duration::from_millis(ms);
                    a.advance(now, Matrix34::IDENTITY);
                    a.environment(now, None, 0, true);
                    while next < rows.len() && rows[next].0 + delay <= ms {
                        let at = start + Duration::from_millis(rows[next].0);
                        a.observe(now, at, point(next), true);
                        next += 1;
                    }
                    let right = rows.partition_point(|r| r.0 < ms);
                    if right == 0 { continue; }
                    let left = right - 1;
                    let fraction = (ms - rows[left].0) as f32 / (rows[right].0 - rows[left].0) as f32;
                    let truth = point(left).toward(&point(right), fraction);
                    if let Some(draw) = a.placement() {
                        visible += 1;
                        peak = peak.max(apart(draw.local(), truth.local()).0 * 1000.);
                    } else {
                        hidden += 1;
                    }
                    last = apart(a.rest.unwrap().local(), truth.local()).0 * 1000.;
                }
                println!("delayed {delay} {name}: visible peak {peak:.1} mm, last {last:.1} mm, hidden {} ms", hidden * 10);
                assert!(visible > 0 && last < 5., "{name} last {last}");
            }
        }
    }
}
