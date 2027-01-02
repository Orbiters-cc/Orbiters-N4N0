//! Taking a hand's trigger from VRChat while it points at one of the panels ("so we don't have interaction conflicts between the
//! two menus"), in VR. On the desktop nothing like it is needed: the panel's own window takes the click (measured with the real game: a
//! click on a topmost no-activate window over a Quick Menu button did not reach the button, and VRChat stayed in front).
//!
//! **SteamVR's means, as openvr.h has them:** an overlay application makes an action set active at a priority between
//! `k_nActionSetOverlayGlobalPriorityMin` and `Max`, "to cause any inputs bound to a source used by that action set to be disabled in
//! scene applications". So a set that binds each hand's trigger, made active for that hand (`ulRestrictedToDevice`) only while its
//! laser is on a panel: VRChat's trigger actions on that source read nothing, its own laser hovers on but cannot press, and the other hand
//! keeps its trigger. It is "experimental" in the header and needs SteamVR's developer setting "Experimental overlay input overrides"
//! (`steamvr.globalActionSetPriority`); it is on on Enzo's computer, the overlay turns it on where it is not and Settings says so. Reading the
//! trigger while blocked goes through that same set's own actions, since the block takes it from this application's lower sets too.
//!
//! **The rules** ([`Block::step`]):
//! - Blocked on hover, before any press: a press never reaches VRChat and us both.
//! - A trigger already held when the laser arrives stays VRChat's until let go: its press must not be cut in the middle.
//! - A press begun on a panel stays blocked until let go, wherever the hand has gone: VRChat must not see half of it.
//! - Off the panel with the trigger up, free at once. The panels gone: free at once, whatever is held.
//! - **Nothing can stay blocked.** What is active is said anew every frame, so a closing overlay frees it by not saying it, and SteamVR forgets
//!   it with the process. The one case left is this process hanging with a block on: [`Stuck`] ends it after [`STUCK_AFTER`].

use orbiters_core::app_log::OrLog as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One hand this turn: its laser on a panel, its trigger held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandNow {
    pub on_panel: bool,
    pub trigger: bool,
}

/// Which hands' triggers are blocked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Block {
    blocked: [bool; 2],
}

impl Block {
    pub fn blocked(&self) -> [bool; 2] {
        self.blocked
    }

    /// A turn: `shown` says the panels are up. Returns which hands' triggers VRChat must not get from now on.
    pub fn step(&mut self, hands: [HandNow; 2], shown: bool) -> [bool; 2] {
        for (blocked, hand) in self.blocked.iter_mut().zip(hands) {
            *blocked = shown && if *blocked { hand.on_panel || hand.trigger } else { hand.on_panel && !hand.trigger };
        }
        self.blocked
    }

    pub fn set(&mut self, hand: usize, blocked: bool) {
        self.blocked[hand] = blocked;
    }

    /// Everything free now (the panels closed, the overlay going).
    pub fn release(&mut self) {
        self.blocked = [false; 2];
    }
}

#[derive(Clone, Copy)]
pub struct TriggerSample {
    pub down: bool,
    pub since: Option<Instant>,
    pub changed_after_block: bool,
}

/// An up observed under this uninterrupted override, or a dated edge after
/// its acknowledgement, proves the scene could not already have seen the down.
#[derive(Clone, Copy, Default)]
pub struct CameraTrigger {
    armed: Option<Instant>,
    owner: Option<PressOwner>,
    unread: bool,
    scene_up: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PressOwner { Tools, Game }

impl CameraTrigger {
    pub fn held(&self) -> bool { self.owner.is_some() }
    pub fn reserved(&self) -> bool { self.armed.is_some() }
    pub fn leave(&mut self) {
        *self = Self { scene_up: self.scene_up, ..Self::default() };
    }
    pub fn captured(&self) -> bool { self.owner == Some(PressOwner::Tools) }

    /// The camera X can close only on a fresh scene-visible down. Record the
    /// free down's owner now, before camera motion and the later hit test. A
    /// blocked or missing read breaks the witnessed free up/down sequence.
    pub fn scene_press(&mut self, sample: Option<TriggerSample>) -> bool {
        let free_up = self.scene_up;
        self.scene_up = sample.is_some_and(|s| !s.down && s.since.is_none());
        let Some(s) = sample.filter(|s| s.since.is_none()) else { return false };
        let new_down = s.down && !self.held() && !self.unread;
        self.read(false, Some(s));
        free_up && new_down && self.owner == Some(PressOwner::Game)
    }

    pub fn reserve(&self, on: bool, sample: Option<TriggerSample>) -> bool {
        match sample {
            Some(s) if !s.down => on,
            Some(s) => self.owner.map_or(on && s.since.is_some(), |owner| owner == PressOwner::Tools),
            None => self.captured(),
        }
    }

    pub fn read(&mut self, on: bool, sample: Option<TriggerSample>) -> (bool, bool) {
        let Some(s) = sample else {
            self.armed = None;
            self.unread = true;
            return (self.held(), false);
        };
        if !s.down {
            self.owner = None;
            self.unread = false;
            self.armed = s.since;
            return (false, false);
        }
        let take = !self.unread && self.owner.is_none() && on && s.since.is_some() && (self.armed == s.since || s.changed_after_block);
        self.owner.get_or_insert(if take { PressOwner::Tools } else { PressOwner::Game });
        (true, take)
    }
}

/// Resolve an entry/exit against the current frame. The blocking action set is
/// updated synchronously on a handover, and only the resulting snapshot can
/// authorize dispatch. A down already read while free cannot change owners.
pub fn route_camera_triggers(
    routes: &mut [CameraTrigger; 2], camera: [bool; 2], aim: impl Fn(usize) -> (bool, bool), active: [bool; 2],
    blocked: &mut [bool; 2], mut readings: [Option<TriggerSample>; 2],
    mut update: impl FnMut([bool; 2]) -> [Option<TriggerSample>; 2],
) -> [(bool, bool); 2] {
    for h in 0..2 {
        if camera[h] {
            let (on, waiting) = aim(h);
            blocked[h] = routes[h].reserve(on || (waiting && readings[h].is_some_and(|s| !s.down)), readings[h]);
            if readings[h].is_some_and(|s| !s.down || s.since.is_none()) {
                routes[h].read(false, readings[h]);
            }
        }
    }
    if (0..2).any(|h| camera[h] && blocked[h] != active[h]) {
        readings = update(*blocked);
        // Activation can expose a held level which the scene has already seen.
        // On entry, observe a released trigger under the new override first.
        // A second snapshot can then deliver a down in this very turn.
        let entered: [bool; 2] = std::array::from_fn(|h| camera[h] && !active[h] && blocked[h]);
        let armed: [bool; 2] = std::array::from_fn(|h| {
            if !entered[h] { return false; }
            if let Some(s) = readings[h].as_mut() {
                s.changed_after_block = false;
                if !s.down && s.since.is_some() {
                    routes[h].read(aim(h).0, Some(*s));
                    return true;
                }
            }
            false
        });
        if armed.contains(&true) {
            let after = update(*blocked);
            for h in 0..2 {
                if armed[h] { readings[h] = after[h]; }
            }
        }
    }
    std::array::from_fn(|h| {
        if !camera[h] { return (false, false); }
        let (on, waiting) = aim(h);
        let edge = routes[h].read(on && blocked[h], readings[h]);
        blocked[h] = routes[h].reserve(on || (waiting && readings[h].is_some_and(|s| !s.down)), readings[h]);
        edge
    })
}

/// How long the overlay's loop may be silent with a block on before the process ends itself. Its turns take 11 ms, but a loop that goes on by
/// itself is never ended: at 1.5 s this ended the overlay six times in one session (2026-12-27), each time for a pause of under two seconds
/// that would have passed, and its start again cost the person ten. Past this it hangs. What holds it is in `overlay-exits.log` by then
/// (`stall.rs`).
pub const STUCK_AFTER: Duration = Duration::from_secs(10);

/// Whether a block has been left with nothing to end it: on, and the loop silent for too long.
pub fn stuck(blocked: bool, silent: Duration) -> bool {
    blocked && silent >= STUCK_AFTER
}

/// What the overlay's loop is doing now ([`step`]), for the line [`Stuck`] leaves when it ends the process.
static STEP: std::sync::Mutex<&'static str> = std::sync::Mutex::new("starting"); // i18n: not shown (a log's word)

/// The overlay's loop is at `now` (a part of its turn): never waits (a turn whose word could not be set keeps the last).
pub fn step(now: &'static str) {
    use orbiters_core::locks::Locked as _;
    if let Some(mut at) = STEP.try_locked() {
        *at = now;
    }
}

pub fn step_now() -> &'static str {
    use orbiters_core::locks::Locked as _;
    STEP.try_locked().map_or("unknown", |at| *at) // i18n: not shown (a log's word)
}

/// The line the watch leaves before it ends the process.
pub fn stuck_line(silent: Duration, at: &str) -> String {
    format!("the overlay's loop was silent {} ms in \"{at}\" with a trigger or grip taken from VRChat: ending the process gives it back", silent.as_millis()) // i18n: not shown (a log's line)
}

/// Watches the overlay's loop while a block is on: should it hang, the process ends, and SteamVR frees the trigger with it (the service starts a
/// new overlay). The rest of the time it costs a sleeping thread.
#[derive(Clone)]
pub struct Stuck {
    blocked: Arc<AtomicBool>,
    beat_ms: Arc<AtomicU64>,
    started: Instant,
}

impl Stuck {
    pub fn start() -> Self {
        let this = Self { blocked: Arc::new(AtomicBool::new(false)), beat_ms: Arc::new(AtomicU64::new(0)), started: Instant::now() };
        let watch = this.clone();
        std::thread::Builder::new().name("orbit-block-watch".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_millis(250));
            // (The menu it watched is gone, and what it had taken with it: nothing beats any more.)
            if Arc::strong_count(&watch.blocked) == 1 {
                return;
            }
            let silent = Duration::from_millis((watch.started.elapsed().as_millis() as u64).saturating_sub(watch.beat_ms.load(Ordering::Relaxed)));
            if stuck(watch.blocked.load(Ordering::Relaxed), silent) {
                // Said where the overlay's other lines are, and written before the end (batch 1205: `exit` dropped the line, and the
                // only mark left of Enzo's crash was the service's "ended (exit code 1)").
                let step = step_now();
                let line = stuck_line(silent, step);
                // (The step and the time by themselves: a line made while running is hidden in the log and the reports.)
                log_warn!("ending the overlay: its loop stood still {ms} ms in \"{step}\"", ms = silent.as_millis(), step = orbiters_core::app_log::Word(step)); // i18n: not shown (a log's line)
                crate::overlay::vr_log::append("vr-test.log", Some(crate::overlay::vr_log::ROTATE_AT), format!("{} {line}
", orbiters_core::now_utc_iso()));
                crate::overlay::vr_log::flush_queued(Duration::from_millis(500));
                orbiters_core::app_log::flush(Duration::from_millis(500));
                std::process::exit(1);
            }
        }).or_log("a thread could not be started");
        this
    }

    /// A turn of the loop, and whether a block is on now.
    pub fn beat(&self, blocked: bool) {
        self.beat_ms.store(self.started.elapsed().as_millis() as u64, Ordering::Relaxed);
        self.blocked.store(blocked, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AWAY: HandNow = HandNow { on_panel: false, trigger: false };
    const ON: HandNow = HandNow { on_panel: true, trigger: false };
    const ON_PRESSED: HandNow = HandNow { on_panel: true, trigger: true };
    const AWAY_PRESSED: HandNow = HandNow { on_panel: false, trigger: true };

    #[test]
    fn it_blocks_on_hover_and_frees_on_leaving() {
        let mut b = Block::default();
        assert_eq!(b.step([AWAY, AWAY], true), [false, false]);
        assert_eq!(b.step([AWAY, ON], true), [false, true], "only the hand pointing");
        assert_eq!(b.step([ON, ON], true), [true, true]);
        assert_eq!(b.step([AWAY, ON], true), [false, true]);
        assert_eq!(b.step([AWAY, AWAY], true), [false, false], "free at once");
    }

    #[test]
    fn a_press_begun_on_a_panel_stays_ours_until_let_go() {
        let mut b = Block::default();
        b.step([ON, AWAY], true);
        assert_eq!(b.step([ON_PRESSED, AWAY], true), [true, false]);
        assert_eq!(b.step([AWAY_PRESSED, AWAY], true), [true, false], "dragged off, still held: VRChat must not see half a press");
        assert_eq!(b.step([AWAY, AWAY], true), [false, false]);
    }

    #[test]
    fn a_press_begun_in_the_game_stays_the_game_s() {
        let mut b = Block::default();
        assert_eq!(b.step([AWAY_PRESSED, AWAY], true), [false, false]);
        assert_eq!(b.step([ON_PRESSED, AWAY], true), [false, false], "the laser arrives with the trigger held");
        assert_eq!(b.step([ON_PRESSED, AWAY], true), [false, false]);
        assert_eq!(b.step([ON, AWAY], true), [true, false], "let go on the panel: from now on ours");
    }

    #[test]
    fn panels_closing_or_the_overlay_going_free_it_whatever_is_held() {
        let mut b = Block::default();
        b.step([ON, ON], true);
        b.step([ON_PRESSED, ON], true);
        assert_eq!(b.step([ON_PRESSED, ON], false), [false, false], "the panels closed");
        assert_eq!(b.step([ON_PRESSED, ON], false), [false, false], "and they stay free while closed");
        b.step([ON, ON], true);
        assert_eq!(b.blocked(), [true, true]);
        b.release();
        assert_eq!(b.blocked(), [false, false], "the overlay going");
    }

    /// Batch 1205: the watch's line says how long the loop was silent and in which part of its turn (Enzo's crash left no such line).
    #[test]
    fn the_watch_says_where_the_loop_stopped() {
        step("live translation");
        let line = stuck_line(Duration::from_millis(1750), step_now());
        assert!(line.contains("1750 ms") && line.contains("\"live translation\""), "{line}");
    }

    #[test]
    fn a_hung_loop_with_a_block_ends_the_process_and_only_then() {
        assert!(!stuck(false, Duration::from_secs(600)), "no block: nothing to free, however long");
        assert!(!stuck(true, Duration::from_millis(200)), "a slow turn");
        assert!(!stuck(true, Duration::from_secs(5)), "a long pause that may pass: six of under 2 s ended the overlay on 2026-12-27");
        assert!(stuck(true, STUCK_AFTER));
    }
    #[test]
    fn camera_layout4_ownership_requires_the_acknowledged_block_before_the_down() {
        let epoch = Instant::now();
        let sample = |down, since, changed_after_block| Some(TriggerSample { down, since, changed_after_block });
        let free = |down| sample(down, None, false);
        let active = |down, dated| sample(down, Some(epoch), dated);
        let mut trigger = CameraTrigger::default();
        assert!(trigger.reserve(true, free(false)), "entry asks for the block before consuming the down");
        assert_eq!(trigger.read(true, active(true, true)), (true, true), "down after acknowledgement on the entry frame");
        assert!(trigger.reserve(false, active(true, false)), "leaving during the press keeps the block");
        assert_eq!(trigger.read(false, None), (true, false));
        assert_eq!(trigger.read(false, active(true, false)), (true, false));
        assert_eq!(trigger.read(false, active(false, false)), (false, false));
        assert!(!trigger.reserve(false, free(false)));

        for first in [free(true), active(true, false), None] {
            let mut trigger = CameraTrigger::default();
            assert!(!trigger.read(true, first).1, "free, failed or newly activated with an undated held level");
            assert!(!trigger.read(true, active(true, false)).1, "no handover midway");
            trigger.read(true, active(false, false));
            assert_eq!(trigger.read(true, active(true, false)), (true, true), "an up observed under the same override arms it");
        }
        let mut trigger = CameraTrigger::default();
        trigger.read(true, active(false, false));
        assert_eq!(trigger.read(false, active(true, false)), (true, false), "left on the edge");
        assert!(!trigger.reserve(true, active(true, false)), "re-entry held stays with the scene");
        let mut trigger = CameraTrigger::default();
        trigger.read(true, active(false, false));
        assert!(!trigger.read(true, sample(true, Some(epoch + Duration::from_millis(10)), false)).1);
    }

    #[test]
    fn camera_layout4_down_is_classified_after_the_block_update() {
        let epoch = Instant::now();
        for (down_before, first_blocked, succeeds, expected_updates, owns) in [
            (false, false, true, 2, true),  // up under the block, then down in the same turn
            (false, true, true, 1, false),  // ambiguous held level at activation
            (false, false, false, 1, false),
            (true, true, true, 0, false),   // already visible to the scene
        ] {
            let mut routes = [CameraTrigger::default(); 2];
            let mut blocked = [false; 2];
            let free = Some(TriggerSample { down: down_before, since: None, changed_after_block: false });
            let mut updates = 0;
            let edge = route_camera_triggers(&mut routes, [true, false], |h| (h == 0, false), [false; 2], &mut blocked, [free, None], |wanted| {
                assert_eq!(wanted, [true, false]);
                updates += 1;
                let down = updates > 1 || first_blocked;
                [succeeds.then_some(TriggerSample { down, since: Some(epoch), changed_after_block: down }), None]
            });
            assert_eq!(updates, expected_updates);
            assert_eq!(edge[0].1, owns);
            assert_eq!(routes[0].captured(), owns);
        }
    }

}
