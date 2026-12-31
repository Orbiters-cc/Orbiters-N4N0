//! VR settings' part of an overlay turn: what was asked since the last one, the buttons that drag and turn the space, the drag
//! itself, and what they all say of themselves.

use super::*;
use crate::vr_space::buttons::{self, Pads, Which};
use crate::vr_space::shaking::Jumped;
use crate::vr_space::{Ask, Calibration, SpaceStatus};

/// N4N0's bindings asked for: shown in the headset, or else on the computer's screen, and the person is told where. SteamVR says
/// yes to showing them in the headset whether its dashboard opens or not.
#[derive(Default)]
struct BindingsAsked {
    since: Option<Instant>,
    said: Option<(crate::vr_space::Buttons, Instant)>,
}

impl BindingsAsked {
    /// SteamVR's dashboard opens well within this.
    const OPENS: Duration = Duration::from_millis(1500);
    const SAID: Duration = Duration::from_secs(20);

    fn turn(&mut self, asked: Option<bool>, dashboard: bool, now: Instant, mut open: impl FnMut(bool) -> bool) -> Option<crate::vr_space::Buttons> {
        use crate::vr_space::Buttons;
        let mut on_desktop = asked == Some(true);
        if let Some(desktop) = asked {
            (self.since, self.said) = (None, None);
            if !desktop && open(false) {
                self.since = Some(now);
            } else {
                on_desktop = true;
            }
        }
        if self.since.is_some() && dashboard {
            self.since = None;
        } else if self.since.is_some_and(|t| now.saturating_duration_since(t) >= Self::OPENS) {
            self.since = None;
            on_desktop = true;
        }
        if on_desktop {
            self.said = Some((if open(true) { Buttons::OnDesktop } else { Buttons::Refused }, now));
        }
        self.said = self.said.filter(|(_, t)| now.saturating_duration_since(*t) < Self::SAID);
        self.said.map(|(said, _)| said)
    }
}

#[cfg(test)]
mod bindings_tests {
    use super::*;
    use crate::vr_space::Buttons;

    #[test]
    fn a_press_for_the_bindings_always_ends_somewhere_visible() {
        let t = Instant::now();
        let later = |ms| t + Duration::from_millis(ms);
        let (mut b, mut calls) = (BindingsAsked::default(), Vec::new());
        // The dashboard opens: they are in front of the person.
        assert_eq!(b.turn(Some(false), false, t, |d| { calls.push(d); true }), None);
        assert_eq!(b.turn(None, true, later(400), |d| { calls.push(d); true }), None);
        assert_eq!(b.turn(None, false, later(9000), |d| { calls.push(d); true }), None);
        assert_eq!(calls, [false]);
        // It does not: on the computer's screen, once, and said for a while.
        calls.clear();
        b.turn(Some(false), false, t, |d| { calls.push(d); true });
        assert_eq!(b.turn(None, false, later(1600), |d| { calls.push(d); true }), Some(Buttons::OnDesktop));
        assert_eq!(b.turn(None, false, later(5000), |d| { calls.push(d); true }), Some(Buttons::OnDesktop));
        assert_eq!(calls, [false, true]);
        assert_eq!(b.turn(None, false, later(30_000), |_| true), None);
        // From the window, and where SteamVR refuses both.
        assert_eq!(b.turn(Some(true), false, t, |_| true), Some(Buttons::OnDesktop));
        assert_eq!(b.turn(Some(false), false, t, |_| false), Some(Buttons::Refused));
    }
}

/// A press of the buttons to choose from is waited for this long.
const LISTENS: Duration = Duration::from_secs(12);
/// A jump put right can be taken back this long, from the page.
const JUMP_KEPT: Duration = Duration::from_secs(15 * 60);

pub(super) struct SpaceTurn {
    /// The last ask that was done.
    asked: u64,
    said: SpaceStatus,
    bindings: BindingsAsked,
    listening: Option<(Which, Instant)>,
    /// The controllers' kind, by the devices it was read of.
    pads: ([Option<u32>; 2], Pads),
    /// The last jump put right, while it can still be taken back.
    jumped: Option<(Jumped, Instant)>,
    jumps: u64,
    other: space_other::OtherSpace,
    /// "Back to my place" was asked: Fast walk's, which takes it from here.
    pub walk_back: bool,
}

impl SpaceTurn {
    /// What was asked before this overlay is not done again.
    pub fn new(backend: &Ctl) -> Self {
        backend.vr_space_status(SpaceStatus::default());
        Self { asked: backend.view().steamvr.space_ask.map_or(0, |(n, _)| n), said: SpaceStatus::default(), bindings: BindingsAsked::default(), listening: None, pads: Default::default(), jumped: None, jumps: 0, other: space_other::OtherSpace::new(Some(orbiters_core::paths::config_dir().join("vr-space-other.json"))), walk_back: false }
    }

    /// One turn. Whether the room moved, which wants the next frame at once.
    #[allow(clippy::too_many_arguments)]
    pub fn turn(&mut self, steamvr: &vr::Client, backend: &Ctl, snap: &crate::state::Snapshot, actions: &mut actions::Actions, drag: &mut space_drag::SpaceDrag, lines: &mut space_lines::SpaceLines, dashboard: bool, controllers: [Option<u32>; 2], blocked: [bool; 2], input_read: bool) -> bool {
        let at = Instant::now();
        let ask = snap.steamvr.space_ask.filter(|(n, _)| *n > self.asked).map(|(n, ask)| {
            self.asked = n;
            ask
        });
        self.walk_back |= ask == Some(Ask::WalkBack);
        let opened = if let Some(Ask::Bindings { desktop }) = ask { Some(desktop) } else { None };
        let opened = self.bindings.turn(opened, dashboard, at, |desktop| {
            steamvr.input().map_err(|e| e.to_string()).and_then(|i| i.open_binding_ui(c"cc.orbiters.n4n0", desktop).map_err(|code| format!("SteamVR input error {code}"))) // i18n: not shown (the log)
                .map_err(|e| log_warn!("SteamVR's bindings did not open: {e}", e = e))
                .is_ok()
        });
        self.listen(ask, backend, snap, actions, at, input_read);
        let settings = &snap.settings.vr_space;
        let on = settings.drag;
        let mut moved = false;
        let jumps = lines.jumps();
        let undone = ask == Some(Ask::UndoJump);
        let look = lines.watching() && drag.mend.due(at);
        if on || drag.active() || drag.mend.active() || look || undone || !jumps.is_empty() {
            if let Ok(mut play) = steamvr.chaperone_setup() {
                if look {
                    drag.mend.look(&mut play, at);
                }
                for jump in jumps {
                    let mended = jump.home.is_some_and(|by| drag.jumped(&mut play, &by, at));
                    vr_log::line(&format!("play space jump: {jump}, room moved along {mended}")); // i18n: not shown (a log's line)
                    if mended || jump.carried {
                        self.jumps += 1;
                        self.jumped = Some((Jumped { n: self.jumps, cm: jump.cm }, at));
                        moved = true;
                    }
                }
                if undone {
                    drag.undo_jump(&mut play);
                }
                if ask == Some(Ask::PutBack) {
                    drag.walk_back(&mut play, at);
                    drag.put_back(&mut play);
                }
                // The poses are read only while a button of the drag is down.
                let chosen = on.then_some(space_drag::Chosen { grab: settings.grab, turn: settings.turn });
                let buttons = if input_read { actions.space(steamvr, chosen) } else { Default::default() };
                let (mut hands, mut head) = ([None; 2], None);
                if buttons != <[space_drag::Buttons; 2]>::default() {
                    let mut raw = [vr::Pose::default(); vr::MAX_DEVICES];
                    steamvr.poses(vr::Universe::Raw, &mut raw);
                    let pose = |i: u32| raw.get(i as usize).filter(|p| p.pose_is_valid && p.device_is_connected).map(|p| p.device_to_absolute);
                    hands = controllers.map(|c| c.and_then(pose));
                    head = pose(0);
                }
                // A press that is being chosen moves nothing.
                let blocked = blocked.map(|b| b || self.listening.is_some());
                moved |= drag.update(&mut play, &space_drag::Moment { on, blocked, buttons, hands, head }, at);
            }
        }
        let off = match ask {
            Some(Ask::DisableOther) => Some(true),
            Some(Ask::EnableOther) => Some(false),
            _ => None,
        };
        let other = self.other.turn(&mut space_other::Real(steamvr), off, at);
        if other != self.said.other {
            vr_log::line(&format!("space calibrator: {other:?}")); // i18n: not shown (a log's line)
        }
        lines.turn(steamvr, other, settings.follow, settings.mend, ask, at);
        // Taken back, mended by a line-up since, or long ago: nothing to take back any more.
        if undone || matches!(self.said.calibration, Calibration::Shaking(_)) || matches!(ask, Some(Ask::Undo | Ask::Calibrate)) {
            self.jumped = None;
        }
        self.jumped = self.jumped.filter(|(_, t)| at.saturating_duration_since(*t) < JUMP_KEPT);
        if self.pads.0 != controllers && controllers.iter().any(Option::is_some) {
            let of = controllers.iter().flatten().find_map(|&i| steamvr.string_property(i, vr::prop::CONTROLLER_TYPE).filter(|s| !s.is_empty()));
            self.pads = (controllers, of.map_or(self.pads.1, |of| Pads::of(&of)));
        }
        let mut now = self.said.clone();
        if let Some(moved) = drag.moved_changed() {
            now.moved = moved;
        }
        now.stuck = drag.stuck();
        now.buttons = opened;
        now.listening = self.listening.map(|(which, _)| which);
        now.pads = self.pads.1;
        now.other = other;
        now.jumped = self.jumped.map(|(jump, _)| jump);
        lines.say(&mut now);
        if now != self.said {
            backend.vr_space_status(now.clone());
            self.said = now;
        }
        moved
    }

    /// The button pressed on the controller becomes the one asked for.
    fn listen(&mut self, ask: Option<Ask>, backend: &Ctl, snap: &crate::state::Snapshot, actions: &mut actions::Actions, at: Instant, input_read: bool) {
        if let Some(Ask::Listen(which)) = ask {
            self.listening = (self.listening.map(|(w, _)| w) != Some(which)).then_some((which, at));
        }
        self.listening = self.listening.filter(|(_, since)| at.saturating_duration_since(*since) < LISTENS);
        let heard = actions.listen(self.listening.is_some());
        if let Some(((which, _), press)) = self.listening.zip(heard.filter(|_| input_read)) {
            self.listening = None;
            actions.listen(false);
            backend.patch_settings(buttons::choose(&snap.settings.vr_space, which, Some(press)));
        }
    }
}
