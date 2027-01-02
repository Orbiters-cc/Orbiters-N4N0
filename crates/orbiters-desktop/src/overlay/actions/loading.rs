//! A failure in a secondary action must not take working controls down with it.
use super::*;

/// OpenVR `EVRInputError_IPCError`: returned transiently while SteamVR's input server finishes initializing.
const IPC_ERROR: i32 = 7;
/// Startup retry grace attempts (30 s across 3 s intervals; 60686: 15 s were not enough right after the computer started) before emitting `WARN` on transient `IPCError`.
const IPC_GRACE_ATTEMPTS: u8 = 10;

fn is_transient_ipc_error(e: &Unavailable) -> bool {
    matches!(e, Unavailable::Input(_, IPC_ERROR))
}

/// OpenVR `EVRInputError_InvalidHandle`: SteamVR knows an action's handle no more.
const INVALID_HANDLE: i32 = 3;

/// How many readings in a row were lost up to the one at `now`, each within [`LOST_AGAIN`] of the one before: SteamVR loses one as it
/// starts or changes its bindings, and the actions are taken again a second later (production 12-18: one, 0.8 s after SteamVR started).
fn lost_in_a_row(last: &mut Option<(Instant, u32)>, now: Instant) -> u32 {
    let before = last.filter(|(at, _)| now.saturating_duration_since(*at) < LOST_AGAIN).map_or(0, |(_, n)| n);
    last.insert((now, before + 1)).1
}

/// What a reading lost for the `n`th time in a row asks for: whether SteamVR is given the action manifest again, and whether it is a
/// report. Handles taken again from a SteamVR that forgot the manifest are refused again (59230, 59237, 59243: "failed again", error 3):
/// they come back once it has it, and only what is lost after that lasts. (60414: as SteamVR starts that took three, a second apart.)
fn after_loss(e: &Unavailable, n: u32) -> (bool, bool) {
    let forgotten = matches!(e, Unavailable::Input(_, INVALID_HANDLE));
    (forgotten && n >= 2, n >= if forgotten { 5 } else { 2 })
}

/// Two readings lost within this are a failure that lasts.
const LOST_AGAIN: Duration = Duration::from_secs(60);

impl Actions {
    pub(super) fn keys(&self) -> sampler::Handles {
        sampler::Handles {
            orbit: self.orbit,
            menu: self.menu_buttons,
            free: self.presses,
            open: self.menu.map(|m| m.1),
            tap: self.menu.map(|m| m.2),
            sticks: self.pads.map(|pads| pads.map(|p| p.stick[0])),
            buttons: self.buttons.map(|(_, hands)| hands),
        }
    }

    fn resolve(manifest: Result<(), Unavailable>, mut lookup: impl FnMut(&str) -> Result<u64, i32>) -> Self {
        let mut out = Self::default();
        if let Err(e) = manifest {
            out.failed = Some(e);
            return out;
        }
        out.manifest_set = true;
        let mut get = |path: &str| {
            lookup(path).map_err(|code| {
                let operation = if path.starts_with("/user/") { "GetInputSourceHandle" }
                    else if path.contains("/in/") || path.contains("/out/") { "GetActionHandle" } else { "GetActionSetHandle" };
                out.failed.get_or_insert_with(|| Unavailable::Input(format!("{operation} {path}"), code));
            }).ok()
        };
        let mut always = |set| {
            if let Some(set) = set { out.sets.push(set); }
            set
        };
        out.walk = (|| Some(Walk {
            set: always(get("/actions/walk"))?,
            left: get("/actions/walk/in/move_left")?,
            right: get("/actions/walk/in/move_right")?,
        }))();
        if let Some(set) = always(get("/actions/menu")) {
            out.menu = (|| Some((set, get("/actions/menu/in/open")?, get("/actions/menu/in/open_two_taps")?)))();
            out.presses = (|| Some([get("/actions/menu/in/press_left")?, get("/actions/menu/in/press_right")?]))();
            out.shutter = (|| Some([get("/actions/menu/in/pull_left")?, get("/actions/menu/in/pull_right")?]))();
        }
        if always(get("/actions/avatar")).is_some() {
            let mut hand = |hand: &str| {
                let mut a = |name| get(&format!("/actions/avatar/in/{name}"));
                Some(HandPads {
                    touchpad: [a(format!("touchpad_{hand}"))?, a(format!("touchpad_{hand}_touch"))?, a(format!("touchpad_{hand}_click"))?, a(format!("touchpad_{hand}_force"))?],
                    stick: [a(format!("stick_{hand}"))?, a(format!("stick_{hand}_touch"))?, a(format!("stick_{hand}_click"))?],
                })
            };
            out.pads = (|| Some([hand("left")?, hand("right")?]))();
        }
        if always(get("/actions/panel")).is_some() {
            out.panel = (|| Some((
                [get("/actions/panel/in/laser_left")?, get("/actions/panel/in/laser_right")?],
                [get("/actions/panel/in/grab_left")?, get("/actions/panel/in/grab_right")?],
            )))();
        }
        if always(get("/actions/orbit")).is_some() {
            out.menu_buttons = (|| Some([get("/actions/orbit/in/menu_left")?, get("/actions/orbit/in/menu_right")?]))();
        }
        out.orbit = (|| Some(Orbit {
            block: get("/actions/orbit_block")?,
            hands: [get("/user/hand/left")?, get("/user/hand/right")?],
            triggers: [get("/actions/orbit_block/in/trigger_left")?, get("/actions/orbit_block/in/trigger_right")?],
            pulls: [get("/actions/orbit_block/in/pull_left")?, get("/actions/orbit_block/in/pull_right")?],
        }))();
        if always(get("/actions/grip")).is_some() {
            out.grip = (|| Some([get("/actions/grip/in/value_left")?, get("/actions/grip/in/value_right")?]))();
        }
        if always(get("/actions/space")).is_some() {
            let mut hand = |hand: &str| Some([get(&format!("/actions/space/in/drag_{hand}"))?, get(&format!("/actions/space/in/turn_{hand}"))?]);
            out.space = (|| Some([hand("left")?, hand("right")?]))();
        }
        if let Some(set) = always(get("/actions/buttons")) {
            let mut hand = |hand: &str| {
                let mut a = |name: &str| get(&format!("/actions/buttons/in/{name}_{hand}"));
                Some([a("grip")?, a("stick")?, a("lower")?, a("upper")?])
            };
            out.buttons = (|| Some((set, [hand("left")?, hand("right")?])))();
        }
        if always(get("/actions/fingers")).is_some() {
            let mut hand = |hand: &str| Some((get(&format!("/actions/fingers/in/skeleton_{hand}"))?, get(&format!("/actions/fingers/out/pulse_{hand}"))?));
            out.fingers = (|| Some([hand("left")?, hand("right")?]))();
        }
        out.small_view = (|| Some((get("/actions/small_view")?, [get("/actions/small_view/in/stick_left")?, get("/actions/small_view/in/stick_right")?])))();
        out.hold = (|| Some((get("/actions/orbit_hold")?, [get("/actions/orbit_hold/in/grip_left")?, get("/actions/orbit_hold/in/grip_right")?])))();
        out
    }

    fn acquire(steamvr: &vr::Client, manifest: bool) -> Self {
        let input = match steamvr.input() {
            Ok(input) => input,
            Err(e) => return Self { failed: Some(Unavailable::said("IVRInput", vr_kind(&e), e)), ..Self::default() },
        };
        let set_manifest = || {
            let path = write_manifest(&manifest_dir()).map_err(|e| Unavailable::said("writing the action manifest", orbiters_core::app_log::Plain::plain(&e), e))?; // i18n: not shown (diagnostics)
            keep_saved_bindings_whole(steamvr, &manifest_dir());
            input.set_action_manifest(&path).map_err(|code| Unavailable::Input("SetActionManifestPath".into(), code))
        };
        Self::resolve(if manifest { set_manifest() } else { Ok(()) }, |name| {
            if name.starts_with("/user/") { input.input_source(name) }
            else if name.contains("/in/") || name.contains("/out/") { input.action(name) }
            else { input.action_set(name) }
        })
    }

    pub fn load(steamvr: &vr::Client) -> Self {
        let mut out = Self::default();
        out.replace(steamvr.input_source().ok().map(|input| (input, steamvr.head_pose_source())), Self::acquire(steamvr, true));
        out
    }

    fn replace(&mut self, source: Option<(vr::input::InputSource, vr::HeadPoseSource)>, mut next: Self) {
        if let Some(e) = &next.failed {
            if !self.manifest_set && !next.manifest_set && is_transient_ipc_error(e) {
                let attempts = self.ipc_grace_attempts.saturating_add(1);
                next.ipc_grace_attempts = attempts;
                if attempts <= IPC_GRACE_ATTEMPTS {
                    log_info!("SteamVR actions not ready yet (attempt {attempt}): {e}", attempt = attempts, e = e); // i18n: not shown (diagnostics)
                } else if attempts == IPC_GRACE_ATTEMPTS + 1 || self.failed != next.failed {
                    log_warn!("SteamVR actions unavailable: {e}", e = e); // i18n: not shown (diagnostics)
                }
            } else {
                next.ipc_grace_attempts = 0;
                if self.failed != next.failed {
                    log_warn!("SteamVR actions unavailable: {e}", e = e); // i18n: not shown (diagnostics)
                }
            }
            next.retry_at = Some(Instant::now() + Duration::from_secs(3));
        } else {
            next.ipc_grace_attempts = 0;
            if self.failed.is_some() {
                orbiters_core::app_log::event_line("SteamVR controller input recovered"); // i18n: not shown (diagnostics)
            }
        }
        // Stop the previous sampler before starting another. Never replay a queued edge.
        self.sampler = sampler::Sampler::default();
        next.reset_buttons = true;
        if !next.sets.is_empty() {
            next.sampler = sampler::Sampler::start(source, next.keys());
        }
        *self = next;
    }

    /// Whether the last failed attempt has exhausted the startup `IPCError` grace window (used for tests).
    #[cfg(test)]
    fn warned_on_last_failure(&self) -> bool {
        let Some(e) = &self.failed else { return false };
        if !self.manifest_set && is_transient_ipc_error(e) {
            self.ipc_grace_attempts > IPC_GRACE_ATTEMPTS
        } else {
            true
        }
    }

    pub(in crate::overlay) fn recover(&mut self, steamvr: &vr::Client) {
        if self.retry_at.is_some_and(|at| Instant::now() >= at) {
            let mut next = Self::acquire(steamvr, !self.manifest_set);
            next.manifest_set |= self.manifest_set;
            if !self.sets.is_empty() && (next.sets.is_empty() || self.failed == next.failed) {
                // A persistently missing optional control must not interrupt a working gesture.
                self.retry_at = Some(Instant::now() + Duration::from_secs(10));
            } else {
                self.replace(steamvr.input_source().ok().map(|input| (input, steamvr.head_pose_source())), next);
            }
        }
    }

    pub(super) fn lost(&mut self, e: Unavailable) -> bool {
        static LOST: std::sync::Mutex<Option<(Instant, u32)>> = std::sync::Mutex::new(None);
        let in_a_row = lost_in_a_row(&mut LOST.locked(), Instant::now());
        let (manifest_again, report) = after_loss(&e, in_a_row);
        if report {
            log_warn!("SteamVR action update failed again: {e}", e = e); // i18n: not shown (diagnostics)
        } else {
            log_info!("SteamVR action update failed: {e}", e = e); // i18n: not shown (diagnostics)
        }
        *self = Self { manifest_set: self.manifest_set && !manifest_again, failed: Some(e), retry_at: Some(Instant::now() + Duration::from_secs(1)), reset_buttons: true, ..Self::default() };
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::app_log::Plain;

    #[test]
    fn one_reading_lost_is_not_a_failure_and_a_second_soon_after_is() {
        let (mut last, start) = (None, Instant::now());
        assert_eq!(lost_in_a_row(&mut last, start), 1);
        assert_eq!(lost_in_a_row(&mut last, start + Duration::from_secs(600)), 1, "ten minutes later");
        assert_eq!(lost_in_a_row(&mut last, start + Duration::from_secs(603)), 2);
        let other = Unavailable::Input("UpdateActionState".into(), IPC_ERROR);
        assert_eq!((after_loss(&other, 1), after_loss(&other, 2)), ((false, false), (false, true)));
    }

    /// 59230, 59237, 59243: handles SteamVR knows no more are asked for again, then with the manifest given to it again; a report comes
    /// only when that did not bring the controls back.
    #[test]
    fn forgotten_handles_bring_the_manifest_back_before_a_report() {
        let forgotten = Unavailable::Input("GetDigitalActionData".into(), INVALID_HANDLE);
        assert_eq!([1, 2, 4, 5].map(|n| after_loss(&forgotten, n)), [(false, false), (true, false), (true, false), (true, true)]);
    }

    #[test]
    fn every_lookup_can_fail_without_losing_independent_controls() {
        let mut paths = Vec::new();
        let healthy = Actions::resolve(Ok(()), |p| { paths.push(p.to_owned()); Ok(paths.len() as u64) });
        assert!(healthy.failed.is_none());
        assert_eq!(paths.len(), 38 + 9 + 2 + 5 + 9 + 5);
        for path in paths {
            let partial = Actions::resolve(Ok(()), |p| if p == path { Err(7) } else { Ok(1) });
            let detail = partial.failed.as_ref().unwrap().plain();
            assert!(detail.contains(&path) && detail.contains("error 7"), "{detail}");
            assert_eq!(partial.walk.is_some(), !path.starts_with("/actions/walk"));
            assert_eq!(partial.keys().open.is_some(), !(path == "/actions/menu" || path.starts_with("/actions/menu/in/open")));
            assert_eq!(partial.keys().menu.is_some(), !(path == "/actions/orbit" || path.starts_with("/actions/orbit/in/")));
        }
    }

    #[test]
    fn a_manifest_failure_preserves_its_code_and_a_fresh_attempt_has_no_held_edges() {
        let failure = Unavailable::Input("SetActionManifestPath".into(), 7);
        let mut a = Actions::default();
        a.replace(None, Actions::resolve(Err(failure.clone()), |_| panic!()));
        assert!(!a.manifest_set && a.retry_at.is_some());
        assert_eq!(a.failed, Some(failure.clone()));
        assert!(a.sets.is_empty());
        a.replace(None, Actions::resolve(Ok(()), |_| Ok(1)));
        assert!(a.manifest_set && a.failed.is_none() && a.retry_at.is_none());
        assert!(a.walk.is_some() && a.menu.is_some() && a.sets.len() == 9);
        a.press_down = [true; 2];
        a.taps.step(true, Instant::now(), None);
        assert!(!a.lost(failure));
        assert!(a.manifest_set && a.retry_at.is_some() && a.reset_buttons && !a.timing_taps(Instant::now()));
        assert_eq!(a.triggers(), [false; 2]);
    }

    /// N15-retry: transient `VRInputError_IPCError` (code 7) right after SteamVR startup stays at INFO during
    /// the grace window, recovers cleanly on attempt 2 without ever warning, and emits WARN only once retries
    /// exhaust the grace window (while permanent errors warn immediately).
    #[test]
    fn transient_ipc_error_7_does_not_warn_until_grace_window_exhausted() {
        let ipc = Unavailable::Input("SetActionManifestPath".into(), IPC_ERROR);
        let mut a = Actions::default();
        for attempt in 1..=IPC_GRACE_ATTEMPTS {
            a.replace(None, Actions::resolve(Err(ipc.clone()), |_| panic!()));
            assert_eq!(a.ipc_grace_attempts, attempt);
            assert!(!a.warned_on_last_failure(), "attempt {attempt} must stay INFO within startup grace");
            assert!(a.retry_at.is_some(), "retry must be scheduled");
        }
        // Recovery on the next attempt clears failure and grace counter and loads all action sets.
        a.replace(None, Actions::resolve(Ok(()), |_| Ok(1)));
        assert!(a.manifest_set && a.failed.is_none() && a.ipc_grace_attempts == 0 && a.sets.len() == 9);

        // Persistent IPCError past the grace window transitions to WARN once grace is exhausted.
        let mut b = Actions::default();
        for _ in 0..IPC_GRACE_ATTEMPTS {
            b.replace(None, Actions::resolve(Err(ipc.clone()), |_| panic!()));
            assert!(!b.warned_on_last_failure());
        }
        b.replace(None, Actions::resolve(Err(ipc.clone()), |_| panic!()));
        assert_eq!(b.ipc_grace_attempts, IPC_GRACE_ATTEMPTS + 1);
        assert!(b.warned_on_last_failure(), "persistent IPCError past grace window must warn");

        // Permanent manifest errors (e.g. code 4 InvalidParam) warn immediately on attempt 1.
        let permanent = Unavailable::Input("SetActionManifestPath".into(), 4);
        let mut c = Actions::default();
        c.replace(None, Actions::resolve(Err(permanent), |_| panic!()));
        assert!(c.warned_on_last_failure(), "permanent manifest errors must warn immediately");
    }
}
