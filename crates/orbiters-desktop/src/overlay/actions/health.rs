//! An existing saved binding may have no source for a new action. Ask about
//! active inputs only with the controller present, outside dashboard overrides.
use super::*;

#[derive(Default)]
pub(in crate::overlay) struct BindingWatch {
    next: Option<Instant>,
    pending: Option<(bool, Instant)>,
    pub warning: Option<bool>,
}

impl BindingWatch {
    fn observe(&mut self, now: Instant, missing: Option<bool>) -> bool {
        let Some(unavailable) = missing else {
            self.pending = None;
            self.warning = None;
            return false;
        };
        if self.pending.is_none_or(|(last, _)| last != unavailable) {
            self.pending = Some((unavailable, now));
        }
        if self.warning != missing && self.pending.is_some_and(|(_, since)| now.duration_since(since) >= Duration::from_secs(5)) {
            self.warning = missing;
            return true;
        }
        false
    }

    pub fn check(&mut self, client: &vr::Client, a: &Actions, dashboard: bool, button: bool, panels: bool) -> bool {
        let now = Instant::now();
        if self.next.is_some_and(|at| now < at) { return false; }
        self.next = Some(now + Duration::from_secs(1));
        if dashboard { self.pending = None; return false; }
        let connected = [vr::ControllerRole::LeftHand, vr::ControllerRole::RightHand]
            .map(|r| client.controller_index(r).is_some_and(|d| client.is_connected(d)));
        if !connected.contains(&true) || !(button || panels) { return self.observe(now, None); }
        if a.sets.is_empty() || a.menu.is_none() || a.presses.is_none() || a.panel.is_none() || (panels && a.menu_buttons.is_none()) {
            return self.observe(now, Some(true));
        }
        let Ok(input) = client.input() else { return self.observe(now, Some(true)) };
        let active = |h| input.digital(h).is_ok_and(|d| d.active);
        let open = a.menu.is_some_and(|(_, press, tap)| active(press) || active(tap));
        let menu = a.menu_buttons.map_or([false; 2], |m| m.map(active));
        let trigger = a.sampler.frame.get().triggers.map(|t| t.is_some_and(|d| d.active));
        let laser = a.panel.map_or([false; 2], |(poses, _)| poses.map(|h| input.pose(h, vr::Universe::Standing, 0.0).is_ok_and(|d| d.active)));
        let missing = missing_controls(connected, panels, menu, trigger, laser);
        let tell = self.observe(now, missing.then_some(false));
        if tell {
            crate::mismatch::menu_event(&format!("SteamVR bindings active L/R connected {connected:?} open {open} menu {menu:?} trigger {trigger:?} laser {laser:?}")); // i18n: not shown (diagnostics)
        }
        tell
    }
}

/// What opens N4N0's menu is none of them: nothing is bound to it unless the person chooses ([`super::OLD_OPENERS`]).
fn missing_controls(connected: [bool; 2], panels: bool, menu: [bool; 2], trigger: [bool; 2], laser: [bool; 2]) -> bool {
    (0..2).any(|h| connected[h] && ((panels && !menu[h]) || !trigger[h] || !laser[h]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnected_hands_and_disabled_actions_do_not_raise_binding_warnings() {
        let right = [false, true];
        assert!(!missing_controls(right, true, right, right, right));
        assert!(!missing_controls([true; 2], false, right, [true; 2], [true; 2]));
        assert!(missing_controls([true; 2], true, right, [true; 2], [true; 2]));
        assert!(missing_controls(right, true, right, right, [false; 2]));
        // Batch 1235: no button opens N4N0's menu by default, and that is nothing missing.
        assert!(!missing_controls([true; 2], true, [true; 2], [true; 2], [true; 2]));
    }

    #[test]
    fn warn_once_only_after_binding_load_and_clear_on_recovery() {
        let t = Instant::now();
        let mut w = BindingWatch::default();
        for (sec, issue, warn) in [(0, Some(false), false), (4, None, false), (8, Some(false), false),
            (13, Some(false), true), (15, Some(false), false), (16, None, false), (17, Some(true), false), (22, Some(true), true)] {
            assert_eq!(w.observe(t + Duration::from_secs(sec), issue), warn);
            if issue.is_none() { assert!(w.warning.is_none()); }
        }
    }
}
