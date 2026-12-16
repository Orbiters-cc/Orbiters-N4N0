//! SteamVR snapshots belong to the process. Serialize every UpdateActionState, including
//! camera handovers, and sample the same active sets between draws. A menu-only update
//! would briefly return every protected trigger to the game.
use super::claims::{Claims, History};
use crate::overlay::orbit::block::Stuck;
use crate::vr_log;
use super::{ActiveSet, ActionHandle, Orbit, MOST_SETS};
use crate::overlay::orbit::vr::{ButtonRead, MenuButtons};
use orbiters_openvr::input::{DigitalData, Input, InputSource};
use orbiters_core::locks::Locked;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_millis(6);
// Shorter than the independent watchdog. Only a fresh foreground frame
// extends this deadline, never a successful background poll.
const LEASE: Duration = Duration::from_secs(1);
static WATCH: std::sync::OnceLock<Stuck> = std::sync::OnceLock::new();
const MAX_EDGES: usize = 256;
// In the stand-in client, (0.10, 0.10) kept the Quick Menu up, but
// 0.101 on either axis closed it. Avatar speed has a different dead zone.
const MENU_WALK: f32 = 0.10;
const MENU_REARM: f32 = 0.08;

#[derive(Default)]
pub(super) struct Sampler {
    shared: Arc<Mutex<State>>,
    worker: Option<std::thread::JoinHandle<()>>,
    pub frame: std::cell::Cell<Frame>,
}

#[derive(Default, Copy, Clone)]
pub(super) struct Frame {
    pub triggers: [Option<DigitalData>; 2],
    pub open: Option<DigitalData>,
}

#[derive(Clone, Copy)]
struct Reading {
    at: Instant,
    hands: [ButtonRead; 2],
    walking: [bool; 2],
    started: [bool; 2],
    sticks: [Option<[f32; 2]>; 2],
    button_edge: bool,
    active: [bool; 2],
}

#[derive(Default)]
pub(crate) struct MenuReads {
    edges: VecDeque<Reading>,
    latest: Option<Reading>,
}

impl MenuReads {
    fn observe(&mut self, at: Instant, input: [Option<DigitalData>; 2], sticks: [Option<[f32; 2]>; 2]) {
        let hands = std::array::from_fn(|h| match input[h].filter(|d| d.active) {
            Some(data) => ButtonRead::from_steamvr(data.state, data.update_time, at),
            // Tracking loss is not a release. On connection a button already held
            // must first go up before it can open anything.
            None => self.latest.map_or(ButtonRead { down: true, since: at }, |r| r.hands[h]),
        });
        // Keep even a short push between two draws. Re-arm near rest, so a held stick can't
        // repeatedly overrule a menu the eye confirmed VRChat kept open.
        let before = self.latest.map_or([false; 2], |r| r.walking);
        let walking = std::array::from_fn(|h| {
            let Some([x, y]) = sticks[h].filter(|[x, y]| x.is_finite() && y.is_finite()) else { return before[h] };
            x.abs().max(y.abs()) > if before[h] { MENU_REARM } else { MENU_WALK }
        });
        let started = std::array::from_fn(|h| walking[h] && !before[h]);
        let button_edge = self.latest.is_none_or(|r| (0..2).any(|h| r.hands[h].down != hands[h].down));
        let reading = Reading { hands, at, walking, started, sticks, button_edge, active: input.map(|v| v.is_some_and(|d| d.active)) };
        // Observe here as a dashboard, hidden panel or a loss before the
        // next draw may discard these edges before MenuButtons sees them.
        if !cfg!(test) && (button_edge || self.latest.is_some_and(|r| r.active != reading.active)) {
            let levels = input.map(|v| v.filter(|d| d.active).map(|d| d.state));
            vr_log::input(&format!("menu edge L/R {levels:?} age_ms {:?}", hands.map(|b| at.saturating_duration_since(b.since).as_millis()))); // i18n: not shown (diagnostics)
        }
        if walking != before || button_edge {
            if self.edges.len() == MAX_EDGES {
                self.edges.pop_front();
            }
            self.edges.push_back(reading);
        }
        self.latest = Some(reading);
    }

    pub(crate) fn levels(&self) -> Option<[bool; 2]> {
        self.latest.map(|r| r.hands.map(|b| b.down))
    }

    fn drain(&mut self) -> Self {
        Self { edges: std::mem::take(&mut self.edges), latest: self.latest }
    }

    /// Replay one frame through the ordinary sampler without a running SteamVR session.
    pub(in crate::overlay) fn replay(&mut self, at: Instant, down: [bool; 2], sticks: [[f32; 2]; 2]) -> Self {
        let hands = down.map(|state| Some(DigitalData { active: true, state, ..Default::default() }));
        self.observe(at, hands, sticks.map(Some));
        self.drain()
    }

    /// Keep the axes at the actual transition for the exit journal. A brief walk can
    /// start and end between draws, leaving the last sample of the frame at zero.
    pub(crate) fn apply(self, buttons: &mut MenuButtons, walk_hand: Option<usize>, mut note: impl FnMut([bool; 2])) -> [Option<[f32; 2]>; 2] {
        let Some(last) = self.latest else { return [None; 2] };
        let mut sticks = last.sticks;
        let latest_is_edge = self.edges.back().is_some_and(|r| r.at == last.at);
        if self.edges.len() >= 2 {
            crate::overlay::vr_log::line(&format!("menu input: {} transitions across {} ms between frames", self.edges.len(), last.at.saturating_duration_since(self.edges[0].at).as_millis())); // i18n: not shown (diagnostics)
        }
        for r in self.edges {
            let levels = r.hands.map(|b| b.down);
            if !cfg!(test) && r.button_edge {
                crate::mismatch::menu_event(&format!("menu sample L/R {levels:?} active {:?} age_ms {:?} prior {:?}", r.active, r.hands.map(|b| r.at.saturating_duration_since(b.since).as_millis()), buttons.open())); // i18n: not shown (diagnostics)
            }
            let before = buttons.open();
            note(levels);
            buttons.step_read(r.hands, r.at);
            if walk_hand.is_some_and(|h| r.started[h]) {
                buttons.walking();
            }
            if buttons.open() != before {
                sticks = r.sticks;
            }
        }
        if !latest_is_edge {
            buttons.step_read(last.hands, last.at);
        }
        sticks
    }
}

#[derive(Default)]
struct State {
    stop: bool,
    renewed: Option<Instant>,
    history: History,
    // At least one real default-priority set. An empty slice is a no-op in IVRInput.
    neutral: Option<ActiveSet>,
    active: [ActiveSet; MOST_SETS],
    count: usize,
    blocked: [bool; 2],
    sticks_taken: [bool; 2],
    menu: MenuReads,
    // Preserve bChanged across the extra updates for consumers that used to
    // read it once per frame. Never carry it across a trigger handover.
    changed: [bool; 3],
    ready: [bool; 3],
    fault: Option<(&'static str, i32)>,
}

#[derive(Clone, Copy)]
pub(super) struct Handles {
    pub orbit: Option<Orbit>,
    pub menu: Option<[ActionHandle; 2]>,
    pub free: Option<[ActionHandle; 2]>,
    pub open: Option<ActionHandle>,
    pub sticks: Option<[ActionHandle; 2]>,
}

impl State {
    fn expired(&self, at: Instant) -> bool {
        self.renewed.is_some_and(|last| at.saturating_duration_since(last) >= LEASE)
    }

    fn release(&mut self, reason: &str, mut send: impl FnMut(&[ActiveSet]) -> Result<(), i32>) {
        self.count = 0;
        self.ready = [false; 3];
        self.changed = [false; 3];
        self.menu = MenuReads::default();
        let Some(neutral) = self.neutral else { return };
        match send(&[neutral]) {
            Ok(()) => {
                if let Some(watch) = WATCH.get() { watch.beat(false); }
                self.neutral = None;
                self.renewed = None;
                self.history.record(Claims::default(), Instant::now(), reason);
            }
            Err(code) => {
                vr_log::input(&format!("controls: neutral update failed, SteamVR error {code}, {reason}")); // i18n: not shown (diagnostics)
            }
        }
    }

    fn expire(&mut self, at: Instant) {
        if self.expired(at) && self.fault.is_none() {
            self.fault = Some(("overlay input frame expired", -1)); // i18n: not shown (diagnostics)
            vr_log::input("controls: no fresh frame for one second, returning all controls"); // i18n: not shown (diagnostics)
        }
    }

    /// The worker must check for retirement before doing another replay,
    /// even if the foreground is never scheduled again.
    fn poll(&mut self, at: Instant, mut send: impl FnMut(&[ActiveSet]) -> Result<(), i32>, read: impl FnOnce(&mut Self, Instant)) {
        self.expire(at);
        if self.stop || self.fault.is_some() {
            let why = if self.stop { "sampler stopped" } else { "input lost" }; // i18n: not shown (diagnostics)
            self.release(why, send);
            return;
        }
        if self.count == 0 || self.menu.latest.is_some_and(|r| at.saturating_duration_since(r.at) < PERIOD / 2) { return; }
        match send(&self.active[..self.count]) {
            Ok(()) => read(self, at),
            Err(code) => self.fault = Some(("UpdateActionState", code)),
        }
        if let Some((op, code)) = self.fault {
            vr_log::input(&format!("controls: sampler lost SteamVR at {op}, error {code}")); // i18n: not shown (diagnostics)
            self.release("sampler fault", send); // i18n: not shown (diagnostics)
        }
    }

    // A held control on a new snapshot cannot be a new click. Only a real up arms it.
    fn edge(&mut self, i: usize, data: Option<DigitalData>) -> Option<DigitalData> {
        let Some(mut d) = data.filter(|d| d.active) else {
            self.changed[i] = false;
            self.ready[i] = false;
            return data;
        };
        self.ready[i] |= !d.state;
        if !self.ready[i] {
            d.state = false;
            d.changed = false;
        }
        self.changed[i] |= d.changed;
        d.changed = self.changed[i];
        Some(d)
    }

    fn sample(&mut self, input: &Input<'_>, keys: Handles, at: Instant) -> Frame {
        let sticks = std::array::from_fn(|h| {
            if self.sticks_taken[h] { return None; }
            let stick = input.analog(keys.sticks?[h]).ok()?;
            stick.active.then_some([stick.x, stick.y])
        });
        let mut fault = None;
        let mut read = |action| input.digital(action).map_err(|code| {
            // Stale handles, a lost SteamVR session or IPC require a fresh snapshot.
            // A wrong type on one control must not take the other groups down.
            if matches!(code, 3 | 5 | 7) { fault = Some(("GetDigitalActionData", code)); }
        }).ok();
        self.menu.observe(at, keys.menu.map_or([None; 2], |m| m.map(&mut read)), sticks);
        let triggers = std::array::from_fn(|h| {
            let action = if self.blocked[h] { keys.orbit.map(|o| o.triggers[h]) } else { keys.free.map(|f| f[h]) };
            self.edge(h, action.and_then(&mut read))
        });
        let open = self.edge(2, keys.open.and_then(read));
        self.fault = fault;
        Frame { triggers, open }
    }

}

impl Sampler {
    pub fn start(source: Option<InputSource>, keys: Handles) -> Self {
        let mut out = Self::default();
        let Some(mut source) = source else { return out };
        let shared = out.shared.clone();
        let worker = std::thread::Builder::new().name("menu-input".into()).spawn(move || loop {
            std::thread::park_timeout(PERIOD);
            let mut state = shared.locked();
            if state.count == 0 && state.neutral.is_none() && !state.stop { continue; }
            source.with_input(|input| {
                state.poll(Instant::now(), |sets| input.update_active(sets), |state, at| {
                    state.sample(&input, keys, at);
                });
            });
            if state.stop { break; }
        });
        match worker {
            Ok(worker) => out.worker = Some(worker),
            Err(e) => log_warn!("SteamVR menu sampler could not start: {e}", e = e), // i18n: not shown (diagnostics)
        }
        out
    }

    pub fn update(&self, input: &Input<'_>, keys: Handles, sets: &[ActiveSet], claims: Claims) -> Result<Instant, (&'static str, i32)> {
        let mut state = self.shared.locked();
        let at = Instant::now();
        state.expire(at);
        if let Some(e) = state.fault {
            state.release("input recovery", |sets| input.update_active(sets)); // i18n: not shown (diagnostics)
            return Err(e);
        }
        let taking = claims != Claims::default();
        if taking {
            if self.worker.as_ref().is_none_or(|w| w.is_finished()) {
                state.release("sampler unavailable", |sets| input.update_active(sets)); // i18n: not shown (diagnostics)
                return Err(("menu sampler unavailable", -1)); // i18n: not shown (diagnostics)
            }
            WATCH.get_or_init(Stuck::start).beat(true);
        }
        // Keep a valid fallback even if SteamVR rejects this very first take.
        state.neutral = sets.first().copied();
        if let Err(code) = input.update_active(sets) {
            state.release("UpdateActionState failed", |sets| input.update_active(sets)); // i18n: not shown (diagnostics)
            return Err(("UpdateActionState", code));
        }
        if !taking {
            if let Some(watch) = WATCH.get() { watch.beat(false); }
        }
        state.renewed = taking.then_some(at);
        state.history.record(claims, at, "frame");
        let blocked = claims.trigger.map(|b| b != 0);
        let sticks_taken = claims.stick.map(|b| b != 0);
        state.active[..sets.len()].copy_from_slice(sets);
        state.count = sets.len();
        for h in 0..2 {
            if state.blocked[h] != blocked[h] { state.changed[h] = false; }
        }
        state.blocked = blocked;
        state.sticks_taken = sticks_taken;
        self.frame.set(state.sample(input, keys, at));
        state.changed = [false; 3];
        if let Some(e) = state.fault {
            state.release("read failed", |sets| input.update_active(sets)); // i18n: not shown (diagnostics)
            return Err(e);
        }
        Ok(at)
    }

    pub fn releasing(&self, next: Claims) -> bool {
        self.shared.locked().history.current.releasing(next)
    }

    pub fn menu_reads(&self) -> MenuReads {
        self.shared.locked().menu.drain()
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.shared.locked().stop = true;
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::orbit::vr::Open;

    #[test]
    fn only_a_foreground_frame_can_extend_the_take_and_a_late_frame_cannot_replay_it() {
        let start = Instant::now();
        let mut state = State { renewed: Some(start), ..Default::default() };
        for ms in (0..1000).step_by(6) {
            state.expire(start + Duration::from_millis(ms));
            assert!(state.fault.is_none());
        }
        state.expire(start + LEASE);
        assert!(state.fault.is_some());
    }

    #[test]
    fn worker_returns_the_hand_on_shutdown_stall_driver_error_and_read_error() {
        let start = Instant::now();
        let neutral = ActiveSet { set: 9, ..Default::default() };
        let trigger = ActiveSet { set: 10, device: 12, priority: super::super::OVERLAY_GLOBAL_PRIORITY_MIN + 1 };
        for cause in ["stop", "stall", "driver", "read", "lost", "healthy"] {
            let mut state = State { renewed: Some(start), neutral: Some(neutral), count: 2, ..Default::default() };
            state.active[..2].copy_from_slice(&[neutral, trigger]);
            state.history.current = Claims { trigger: [8, 2], grip: [1, 4], stick: [16; 2] };
            state.stop = cause == "stop";
            if cause == "lost" { state.fault = Some(("IVRInput", 7)); }
            let at = if cause == "stall" { start + LEASE } else { start + PERIOD };
            let mut updates = Vec::new();
            state.poll(at, |sets| {
                updates.push(sets.to_vec());
                if cause == "driver" && sets.len() > 1 { Err(7) } else { Ok(()) }
            }, |state, _| {
                if cause == "read" { state.fault = Some(("GetDigitalActionData", 7)); }
            });
            if cause == "healthy" {
                assert_eq!(updates, [vec![neutral, trigger]], "a slow frame still shields the click");
                assert_eq!(state.renewed, Some(start), "background reads never renew the take");
                continue;
            }
            if matches!(cause, "stop" | "stall" | "lost") {
                assert_eq!(updates.len(), 1, "never replay on {cause}");
            }
            assert_eq!(updates.last().unwrap(), &[neutral], "{cause}");
            assert_eq!(state.count, 0);
            assert!(!state.history.current.releasing(Claims::default()));
            assert!(state.renewed.is_none());
        }
    }

    #[test]
    fn a_rejected_neutral_is_retried_without_replaying_the_take() {
        let neutral = ActiveSet { set: 9, ..Default::default() };
        let mut state = State { fault: Some(("input", 7)), neutral: Some(neutral), count: 7, ..Default::default() };
        state.history.current.stick = [16; 2];
        state.poll(Instant::now(), |_| Err(7), |_, _| unreachable!());
        assert_eq!(state.count, 0);
        assert!(state.history.current.releasing(Claims::default()));
        state.poll(Instant::now(), |sets| { assert_eq!(sets, &[neutral]); Ok(()) }, |_, _| unreachable!());
        assert!(!state.history.current.releasing(Claims::default()));
        assert!(state.neutral.is_none());
    }

    #[test]
    fn held_triggers_and_open_stay_quiet_after_input_reconnects() {
        let mut state = State::default();
        for i in 0..3 {
            let read = |down| Some(DigitalData { active: true, state: down, changed: true, ..Default::default() });
            let held = state.edge(i, read(true)).unwrap();
            assert!(!held.state && !held.changed);
            assert!(!state.edge(i, read(false)).unwrap().state);
            assert!(state.edge(i, read(true)).unwrap().state);
            assert!(state.edge(i, None).is_none());
            assert!(!state.edge(i, read(true)).unwrap().state);
        }
    }

    fn stick_sample(reads: &mut MenuReads, at: Instant, right_menu: bool, sticks: [[f32; 2]; 2]) {
        let hands = [false, right_menu].map(|state| Some(DigitalData { active: true, state, ..Default::default() }));
        reads.observe(at, hands, sticks.map(Some));
    }

    #[test]
    fn walking_closes_on_the_first_sample_even_between_frames() {
        let t = Instant::now();
        let mut reads = MenuReads::default();
        let mut buttons = MenuButtons::default();
        let at = |ms| t + Duration::from_millis(ms);
        for ms in [0, 10, 65] {
            stick_sample(&mut reads, at(ms), ms == 10, [[0.; 2]; 2]);
        }
        reads.drain().apply(&mut buttons, Some(0), |_| {});
        assert_eq!(buttons.open(), Open::QuickMenu(1));
        // A diagonal inside both axis limits and a full turn leave the menu open.
        for (i, stick) in [[0., 0.05], [0., 0.1], [0.08, 0.08], [0.1, 0.1], [-0.1, 0.]].into_iter().enumerate() {
            stick_sample(&mut reads, at(100 + i as u64 * 10), false, [stick, [1., 0.]]);
            reads.drain().apply(&mut buttons, Some(0), |_| {});
            assert_eq!(buttons.open(), Open::QuickMenu(1));
        }
        stick_sample(&mut reads, at(150), false, [[0.101, 0.], [0., 0.]]);
        reads.drain().apply(&mut buttons, Some(0), |_| {});
        assert_eq!(buttons.open(), Open::Closed, "first walking sample, no 200 ms hold");
        buttons.seen_open(1);
        for (ms, y) in [(160, 0.30), (180, 0.095), (200, 0.101)] {
            stick_sample(&mut reads, at(ms), false, [[0., y], [0., 0.]]);
            reads.drain().apply(&mut buttons, Some(0), |_| {});
            assert_eq!(buttons.open(), Open::QuickMenu(1), "VRChat kept its menu up, respect that correction");
        }
        for (ms, y) in [(210, 0.08), (250, -0.101), (262, 0.)] {
            stick_sample(&mut reads, at(ms), false, [[0., y], [0., 0.]]);
        }
        let axes = reads.drain().apply(&mut buttons, Some(0), |_| {});
        assert_eq!(buttons.open(), Open::Closed, "12 ms walk entirely inside a slow frame");
        assert_eq!(axes[0], Some([0., -0.101]), "record the closing push, not the later rest");
    }

    #[test]
    fn only_a_free_walking_hand_closes_the_quick_menu_and_never_the_main_menu() {
        let t = Instant::now();
        for hand in [None, Some(0), Some(1)] {
            let mut reads = MenuReads::default();
            let mut buttons = MenuButtons::default();
            for ms in [0, 10, 65, 110] {
                let right = if ms == 110 { 0.5 } else { 0.0 };
                stick_sample(&mut reads, t + Duration::from_millis(ms), ms == 10, [[0., 0.], [0., right]]);
            }
            reads.drain().apply(&mut buttons, hand, |_| {});
            assert_eq!(buttons.open(), if hand == Some(1) { Open::Closed } else { Open::QuickMenu(1) });
            buttons.main_menu_opened();
            stick_sample(&mut reads, t + Duration::from_millis(130), false, [[0.; 2]; 2]);
            stick_sample(&mut reads, t + Duration::from_millis(150), false, [[0., 1.]; 2]);
            reads.drain().apply(&mut buttons, hand, |_| {});
            assert!(buttons.main_menu());
        }
    }

    #[test]
    fn menu_input_taps_survive_slow_rendering_and_a_hitch() {
        let t = Instant::now();
        for frame_ms in [100, 200, 300] {
            let mut buttons = MenuButtons::default();
            let mut reads = MenuReads::default();
            let mut frame_only = MenuButtons::default();
            for ms in (0..=frame_ms * 4).step_by(5) {
                let at = t + Duration::from_millis(ms);
                let tap = (20..65).contains(&(ms % frame_ms));
                let down = [tap && ms < frame_ms * 2, tap && ms >= frame_ms * 2];
                reads.observe(at, down.map(|state| Some(DigitalData { active: true, state, ..Default::default() })), [None; 2]);
                if ms % frame_ms == 0 {
                    frame_only.step(down, at);
                    reads.drain().apply(&mut buttons, Some(0), |_| {});
                    let expected = match ms / frame_ms { 1 => Open::QuickMenu(0), 3 => Open::QuickMenu(1), _ => Open::Closed };
                    assert_eq!(buttons.open(), expected, "render interval {frame_ms} at {ms}");
                    assert_eq!(buttons.releases(), (ms / frame_ms) as u32, "exactly once");
                }
            }
            assert_eq!(frame_only.releases(), 0, "the previous once-per-render read misses every tap");
        }
    }

    #[test]
    fn menu_input_two_taps_and_tracking_loss_in_one_stall() {
        let t = Instant::now();
        let mut buttons = MenuButtons::default();
        let mut reads = MenuReads::default();
        let data = |state| Some(DigitalData { active: true, state, ..Default::default() });
        for (ms, left) in [(0, data(false)), (25, data(true)), (50, None), (70, data(true)), (90, data(false)), (170, data(true)), (210, data(false)), (300, data(false))] {
            reads.observe(t + Duration::from_millis(ms), [left, data(false)], [None; 2]);
        }
        reads.drain().apply(&mut buttons, Some(0), |_| {});
        assert_eq!(buttons.releases(), 2);
        assert_eq!(buttons.open(), Open::Closed);
        reads.drain().apply(&mut buttons, Some(0), |_| {});
        assert_eq!(buttons.releases(), 2);
    }
}
