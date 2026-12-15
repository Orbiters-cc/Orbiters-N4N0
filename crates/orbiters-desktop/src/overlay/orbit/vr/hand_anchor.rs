//! Keep a rigid anchor in room or controller coordinates. Vision is a check on that
//! anchor except while somebody else has the screen.
use super::hand_screen::Rest;
use crate::hand_player::screen_watch::apart;
use orbiters_openvr::Matrix34;
use std::time::{Duration, Instant};

const CHECK: Duration = Duration::from_millis(650);
const BURST: Duration = Duration::from_millis(550);
const CONFIRM: Duration = Duration::from_millis(320);
const MAX_AGE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct Anchor {
    pub rest: Option<Rest>,
    pending: Option<(Rest, Instant)>,
    changed: Option<Instant>,
    checked: Option<Instant>,
    burst_until: Option<Instant>,
    moving_until: Option<Instant>,
    pub friend: bool,
    pub carrier: Option<usize>,
    size: Option<u8>,
    height: Option<f32>,
    motion: u64,
}

impl Anchor {
    /// The standing universe does not move with VRChat locomotion. Check again
    /// immediately when the game reports movement or its eye height changes.
    pub fn environment(&mut self, now: Instant, height: Option<f32>, motion: u64, stick: bool) {
        let resized = height.zip(self.height).is_some_and(|(h, old)| (h - old).abs() > 0.005);
        if resized || self.height.is_none() {
            self.height = height;
        }
        if resized || (self.carrier.is_none() && (motion > self.motion || stick)) {
            self.burst_until = Some(now + BURST);
            if !resized {
                self.moving_until = self.burst_until;
            }
        }
        self.motion = motion;
    }

    pub fn fast(&self, now: Instant) -> bool {
        self.friend || self.rest.is_none() || self.pending.is_some() || self.burst_until.is_some_and(|until| now < until)
    }

    pub fn due(&self, now: Instant) -> bool {
        self.fast(now) || self.checked.is_none_or(|t| now.duration_since(t) >= CHECK)
    }

    /// Transfer the current picture without a jump. If a controller briefly disappears,
    /// keep the last shown pose until the same controller can be used again.
    pub fn update(&mut self, now: Instant, carrier: Option<usize>, friend: bool, size: u8,
                  hands: [Option<Matrix34>; 2], shown: Option<Matrix34>) {
        let carrying = carrier.and_then(|h| hands[h].map(|hand| (h, hand)));
        let retry = matches!(self.rest, Some(Rest::Room(_))) && carrying.is_some();
        if self.carrier != carrier || self.friend != friend || self.size != Some(size) || retry {
            self.moving_until = ((self.carrier.is_some() || self.friend) && carrier.is_none() && !friend)
                .then_some(now + BURST);
            self.rest = self.rest.and_then(|r| r.pose(hands)).or(shown).map(|p| Rest::at(&p, carrying));
            self.carrier = carrier;
            self.friend = friend;
            self.size = Some(size);
            self.pending = None;
            self.checked = None;
            self.changed = Some(now);
            self.burst_until = Some(now + BURST);
        }
    }

    pub fn observe(&mut self, now: Instant, at: Instant, seen: Rest, steady: bool) {
        if self.changed.is_some_and(|start| at < start) || now.saturating_duration_since(at) > MAX_AGE {
            return;
        }
        let Some(old) = self.rest else {
            if steady {
                self.rest = Some(seen);
                self.checked = Some(now);
            }
            return;
        };
        if !steady || !old.same_kind(&seen) {
            self.pending = None;
            return;
        }
        self.checked = Some(now);
        let (m, deg) = apart(old.local(), seen.local());
        if self.friend {
            // No local controller can predict another person's grab.
            if m > 0.002 || deg > 0.3 {
                self.rest = Some(seen);
            }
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
            if at - first <= CONFIRM && delta <= 0.008 && turn <= 1.25 {
                self.rest = Some(candidate.toward(&seen, 0.5));
                self.pending = None;
                return;
            }
            // After a throw or a stick move, a second sighting can be further along
            // the same path instead of stationary. Require forward travel at a
            // plausible speed. Two unrelated outliers cannot steer a resting screen.
            if self.moving_until.is_some_and(|until| now < until) && at - first <= CONFIRM {
                use crate::overlay::floating::space::{dot, position, sub, unit};
                let prev = position(candidate.local());
                let a = unit(sub(prev, position(old.local())));
                let b = unit(sub(position(seen.local()), prev));
                let dt = (at - first).as_secs_f32();
                if delta <= 4.0 * dt && turn <= 400.0 * dt && a.zip(b).is_some_and(|(a, b)| dot(a, b) > 0.85) {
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
                    pose(if ms % 200 == 0 { 0.006 } else { -0.006 }, 0.6)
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
        assert_eq!(a.rest, Some(Rest::Room(pose(0.8, 0.))));
    }
}
