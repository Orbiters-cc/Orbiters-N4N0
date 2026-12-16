//! A failure in a secondary action must not take working controls down with it.
use super::*;

impl Actions {
    pub(super) fn keys(&self) -> sampler::Handles {
        sampler::Handles {
            orbit: self.orbit,
            menu: self.menu_buttons,
            free: self.presses,
            open: self.menu.map(|m| m.1),
            sticks: self.pads.map(|pads| pads.map(|p| p.stick[0])),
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
                    else if path.contains("/in/") { "GetActionHandle" } else { "GetActionSetHandle" };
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
            out.menu = (|| Some((set, get("/actions/menu/in/open")?, get("/actions/menu/in/open_tap")?)))();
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
            else if name.contains("/in/") { input.action(name) }
            else { input.action_set(name) }
        })
    }

    pub fn load(steamvr: &vr::Client) -> Self {
        crate::vr_log::input("controls: starting, no sources requested"); // i18n: not shown (diagnostics)
        let mut out = Self::default();
        out.replace(steamvr.input_source().ok(), Self::acquire(steamvr, true));
        out
    }

    fn replace(&mut self, source: Option<vr::input::InputSource>, mut next: Self) {
        if let Some(e) = &next.failed {
            if self.failed != next.failed { log_warn!("SteamVR actions unavailable: {e}", e = e); }
            next.retry_at = Some(Instant::now() + Duration::from_secs(3));
        } else if self.failed.is_some() {
            crate::vr_log::input("controls: SteamVR controller input recovered"); // i18n: not shown (diagnostics)
            orbiters_core::app_log::event_line("SteamVR controller input recovered"); // i18n: not shown (diagnostics)
        }
        // Stop the previous sampler before starting another. Never replay a queued edge.
        self.sampler = sampler::Sampler::default();
        next.reset_buttons = true;
        if !next.sets.is_empty() {
            next.sampler = sampler::Sampler::start(source, next.keys());
        }
        *self = next;
    }

    pub(in crate::overlay) fn recover(&mut self, steamvr: &vr::Client) {
        if self.retry_at.is_some_and(|at| Instant::now() >= at) {
            let mut next = Self::acquire(steamvr, !self.manifest_set);
            next.manifest_set |= self.manifest_set;
            if !self.sets.is_empty() && (next.sets.is_empty() || self.failed == next.failed) {
                // A persistently missing optional control must not interrupt a working gesture.
                self.retry_at = Some(Instant::now() + Duration::from_secs(10));
            } else {
                self.replace(steamvr.input_source().ok(), next);
            }
        }
    }

    pub(super) fn lost(&mut self, e: Unavailable) -> bool {
        crate::vr_log::input(&format!("controls: SteamVR input lost, {}", orbiters_core::app_log::Plain::plain(&e))); // i18n: not shown (diagnostics)
        log_warn!("SteamVR action update failed: {e}", e = e);
        *self = Self { manifest_set: self.manifest_set, failed: Some(e), retry_at: Some(Instant::now() + Duration::from_secs(1)), reset_buttons: true, ..Self::default() };
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::app_log::Plain;

    #[test]
    fn every_lookup_can_fail_without_losing_independent_controls() {
        let mut paths = Vec::new();
        let healthy = Actions::resolve(Ok(()), |p| { paths.push(p.to_owned()); Ok(paths.len() as u64) });
        assert!(healthy.failed.is_none());
        assert_eq!(paths.len(), 38 + 9 + 2);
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
        assert!(a.walk.is_some() && a.menu.is_some() && a.sets.len() == 6);
        a.press_down = [true; 2];
        a.taps.step(true, Instant::now());
        assert!(!a.lost(failure));
        assert!(a.manifest_set && a.retry_at.is_some() && a.reset_buttons && !a.timing_taps(Instant::now()));
        assert_eq!(a.triggers(), [false; 2]);
    }
}
