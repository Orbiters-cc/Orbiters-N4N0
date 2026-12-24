//! SteamVR snapshots belong to the process. Serialize every UpdateActionState, including
//! camera handovers, and sample the same active sets between draws. A menu-only update
//! would briefly return every protected trigger to the game.
use super::{ActiveSet, ActionHandle, Orbit, MOST_SETS};
use crate::overlay::orbit::vr::{ButtonRead, MenuButtons};
use crate::overlay::space_drag::{Buttons, Chosen, Pressed};
use orbiters_core::settings::{SpaceButton, SpaceHand, SpacePress};
use orbiters_openvr::input::{DigitalData, Input, InputSource};
use orbiters_openvr::{HeadPoseSource, Pose, MAX_DEVICES};
use orbiters_core::locks::Locked;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_millis(6);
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

/// While nothing of ours shows (`overlay::quiet`): this thread's pace, and the watch's controller (its device, and whether
/// it is the right hand) when the watch could show. It reads then only what opens something of ours, and wakes the loop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Quiet {
    pub period: Duration,
    pub watch: Option<(u32, bool)>,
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
    /// When either hand's menu button last went down or up, as SteamVR timed it (not drained with the edges).
    last_edge: Option<Instant>,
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
        if let Some(r) = self.latest {
            for h in (0..2).filter(|&h| r.hands[h].down != hands[h].down) {
                self.last_edge = Some(self.last_edge.map_or(hands[h].since, |e| e.max(hands[h].since)));
            }
        }
        let reading = Reading { hands, at, walking, started, sticks, button_edge, active: input.map(|v| v.is_some_and(|d| d.active)) };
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
        Self { edges: std::mem::take(&mut self.edges), latest: self.latest, last_edge: self.last_edge }
    }

    /// When either hand's menu button last went down or up.
    pub(crate) fn last_edge(&self) -> Option<Instant> {
        self.last_edge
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
    quiet: Option<Quiet>,
    /// The two-tap sensor as last read while quiet.
    tap_seen: Option<bool>,
    /// Each hand's press that drags the space and the one that turns it, while they are on: read here, as the moment between two
    /// presses is shorter than a drawn frame of a busy computer.
    space: Option<(Chosen, [[Pressed; 2]; 2])>,
    listen: Option<Listen>,
}

/// A press is waited for, to be the one that drags or turns.
#[derive(Default)]
struct Listen {
    /// What was up since the waiting began: a button held then is no choice.
    ready: [[bool; 4]; 2],
    down: [[bool; 4]; 2],
    first: Option<(usize, usize, Instant)>,
    heard: Option<SpacePress>,
}

/// How long a second press is waited for before the first is one that is held.
const SECOND_WITHIN: Duration = Duration::from_millis(550);

impl Listen {
    fn read(&mut self, down: [[Option<bool>; 4]; 2], at: Instant) {
        for h in 0..2 {
            for b in 0..4 {
                let is = down[h][b].unwrap_or(false);
                let pressed = is && !self.down[h][b] && self.ready[h][b];
                self.ready[h][b] |= down[h][b] == Some(false);
                self.down[h][b] = is;
                if !pressed || self.heard.is_some() {
                    continue;
                }
                match self.first {
                    Some((hand, button, _)) if (hand, button) == (h, b) => self.heard = Some(press(h, b, true)),
                    _ => self.first = Some((h, b, at)),
                }
            }
        }
        if let Some((h, b, _)) = self.first.filter(|(_, _, t)| self.heard.is_none() && at.saturating_duration_since(*t) > SECOND_WITHIN) {
            self.heard = Some(press(h, b, false));
        }
    }
}

fn press(hand: usize, button: usize, twice: bool) -> SpacePress {
    SpacePress::new(SpaceButton::ALL[button], twice, if hand == 0 { SpaceHand::Left } else { SpaceHand::Right })
}

#[derive(Clone, Copy)]
pub(super) struct Handles {
    pub orbit: Option<Orbit>,
    pub menu: Option<[ActionHandle; 2]>,
    pub free: Option<[ActionHandle; 2]>,
    pub open: Option<ActionHandle>,
    pub tap: Option<ActionHandle>,
    pub sticks: Option<[ActionHandle; 2]>,
    pub buttons: Option<[[ActionHandle; 4]; 2]>,
}

impl State {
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
        let open = self.edge(2, keys.open.and_then(&mut read));
        if let Some(((chosen, pressed), keys)) = self.space.as_mut().zip(keys.buttons) {
            for (h, pressed) in pressed.iter_mut().enumerate() {
                for (pressed, of) in pressed.iter_mut().zip([Some(chosen.grab), chosen.turn]) {
                    if let Some(of) = of.filter(|p| p.hand.has(h)) {
                        pressed.read(read(keys[h][of.button as usize]), of.twice, at);
                    }
                }
            }
        }
        if let Some((listen, keys)) = self.listen.as_mut().zip(keys.buttons) {
            listen.read(keys.map(|hand| hand.map(|key| read(key).filter(|d| d.active).map(|d| d.state))), at);
        }
        self.fault = fault;
        Frame { triggers, open }
    }

    /// A read while quiet: the menu buttons, `open` and the two-tap sensor; whether the loop is to turn now (a button or
    /// the sensor changed, `open` was pressed).
    fn sample_quiet(&mut self, input: &Input<'_>, keys: Handles, at: Instant) -> bool {
        let mut fault = None;
        let mut read = |action| input.digital(action).map_err(|code| {
            if matches!(code, 3 | 5 | 7) { fault = Some(("GetDigitalActionData", code)); }
        }).ok();
        let before = self.menu.levels();
        // No sticks: what they do to VRChat's menu (`MENU_WALK`) needs it open, and then the loop is not quiet.
        self.menu.observe(at, keys.menu.map_or([None; 2], |m| m.map(&mut read)), [None; 2]);
        let open = self.edge(2, keys.open.and_then(&mut read));
        let tap = keys.tap.and_then(&mut read).filter(|d| d.active).map(|d| d.state);
        self.fault = fault;
        let tapped = std::mem::replace(&mut self.tap_seen, tap) != tap;
        self.menu.levels() != before || open.is_some_and(|d| d.state || d.changed) || tapped
    }
}

/// The watch's wrist (`device`, and whether it is the right hand) is turned so that the watch is about to show.
fn watch_near(poses: &HeadPoseSource, (device, right): (u32, bool)) -> bool {
    let mut now = [Pose::default(); MAX_DEVICES];
    let (head, grip) = (0, device as usize);
    grip < MAX_DEVICES
        && poses.poses_at(0.0, &mut now)
        && now[head].pose_is_valid
        && now[grip].pose_is_valid
        && crate::overlay::floating::space::watch_near(&now[grip].device_to_absolute, &now[head].device_to_absolute, right)
}

impl Sampler {
    pub fn start(source: Option<(InputSource, HeadPoseSource)>, keys: Handles) -> Self {
        let mut out = Self::default();
        let Some((mut source, poses)) = source else { return out };
        let shared = out.shared.clone();
        let worker = std::thread::Builder::new().name("menu-input".into()).spawn(move || {
            let mut period = PERIOD;
            loop {
                match period {
                    // Quiet: a high-resolution sleep (`std::thread::sleep`), at its pace exactly; parking would round it up
                    // to the system's timer, 15.6 ms.
                    period if period != PERIOD => std::thread::sleep(period),
                    period => std::thread::park_timeout(period),
                }
                let mut state = shared.locked();
                if state.stop { break; }
                period = state.quiet.map_or(PERIOD, |q| q.period);
                if state.count == 0 || state.menu.latest.is_some_and(|r| r.at.elapsed() < PERIOD / 2) { continue; }
                let mut wake = false;
                let quiet = state.quiet;
                source.with_input(|input| {
                    let at = Instant::now();
                    match input.update_active(&state.active[..state.count]) {
                        Ok(()) => match quiet {
                            Some(_) => wake = state.sample_quiet(&input, keys, at),
                            None => { state.sample(&input, keys, at); }
                        },
                        Err(code) => state.fault = Some(("UpdateActionState", code)),
                    }
                    if state.fault.is_some() { state.count = 0; wake = true; }
                });
                drop(state);
                // Out of `with_input`: the poses take the same lock on the session.
                if !wake {
                    wake = quiet.and_then(|q| q.watch).is_some_and(|watch| watch_near(&poses, watch));
                }
                if wake {
                    crate::overlay::quiet::wake(crate::overlay::quiet::Why::Input);
                }
            }
        });
        match worker {
            Ok(worker) => out.worker = Some(worker),
            Err(e) => log_warn!("SteamVR menu sampler could not start: {e}", e = e), // i18n: not shown (diagnostics)
        }
        out
    }

    pub fn update(&self, input: &Input<'_>, keys: Handles, sets: &[ActiveSet], blocked: [bool; 2], sticks_taken: [bool; 2]) -> Result<Instant, (&'static str, i32)> {
        let mut state = self.shared.locked();
        let at = Instant::now();
        if let Some(e) = state.fault.take() { return Err(e); }
        if let Err(code) = input.update_active(sets) {
            state.count = 0;
            self.frame.set(Frame::default());
            return Err(("UpdateActionState", code));
        }
        state.active[..sets.len()].copy_from_slice(sets);
        state.count = sets.len();
        for h in 0..2 {
            if state.blocked[h] != blocked[h] { state.changed[h] = false; }
        }
        state.blocked = blocked;
        state.sticks_taken = sticks_taken;
        self.frame.set(state.sample(input, keys, at));
        state.changed = [false; 3];
        if let Some(e) = state.fault.take() { return Err(e); }
        Ok(at)
    }

    /// Read at the quiet pace, or (`None`) at the usual one from now on: whether this thread runs.
    pub fn set_quiet(&self, quiet: Option<Quiet>) -> bool {
        let was = std::mem::replace(&mut self.shared.locked().quiet, quiet);
        if was.is_some() && quiet.is_none() {
            if let Some(worker) = self.worker.as_ref() {
                worker.thread().unpark();
            }
        }
        self.worker.is_some()
    }

    /// A button read by the menu-input thread is held: a menu button, or `open`.
    pub fn held(&self) -> bool {
        let menu = self.shared.locked().menu.levels().is_some_and(|l| l.contains(&true));
        menu || self.frame.get().open.is_some_and(|d| d.active && d.state)
    }

    /// When either hand's menu button last went down or up (the menu sampler's own reads, between draws included).
    pub fn menu_button_changed(&self) -> Option<Instant> {
        self.shared.locked().menu.last_edge()
    }

    /// Each hand's `chosen` presses, held: read from now on, or no more.
    pub fn space(&self, chosen: Option<Chosen>) -> [Buttons; 2] {
        let mut state = self.shared.locked();
        if chosen != state.space.map(|(is, _)| is) {
            state.space = chosen.map(|chosen| (chosen, Default::default()));
        }
        state.space.map_or_else(Default::default, |(_, hands)| hands.map(|[drag, turn]| Buttons { drag: drag.held(), turn: turn.held() }))
    }

    /// Waits for a press while `on`, and gives it once.
    pub fn listen(&self, on: bool) -> Option<SpacePress> {
        let mut state = self.shared.locked();
        if on != state.listen.is_some() {
            state.listen = on.then(Default::default);
        }
        state.listen.as_mut().and_then(|l| l.heard.take())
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
    fn a_press_waited_for_is_heard_once_held_or_twice() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let none = [[Some(false); 4]; 2];
        let with = |h: usize, b: usize| { let mut d = none; d[h][b] = Some(true); d };
        // Held as the waiting begins (the press that asked for it): no choice until it is let go.
        let mut l = Listen::default();
        l.read(with(1, 1), at(0));
        l.read(with(1, 1), at(700));
        assert_eq!(l.heard, None);
        l.read(none, at(710));
        l.read(with(1, 1), at(800));
        l.read(none, at(860));
        assert_eq!(l.heard, None, "a second press may come");
        l.read(none, at(1400));
        assert_eq!(l.heard.take(), Some(SpacePress::new(SpaceButton::Stick, false, SpaceHand::Right)));
        let mut l = Listen::default();
        for (ms, d) in [(0, none), (20, with(0, 0)), (90, none), (240, with(0, 0))] {
            l.read(d, at(ms));
        }
        assert_eq!(l.heard, Some(SpacePress::new(SpaceButton::Grip, true, SpaceHand::Left)));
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
