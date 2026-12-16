//! Owners of the six physical controls. The sampler sees the same record as
//! the foreground update, but only the foreground can renew it.
use super::{Actions, Duration, Instant};
use crate::overlay::vr_log;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Claims {
    pub trigger: [u8; 2],
    pub grip: [u8; 2],
    pub stick: [u8; 2],
}

impl Actions {
    pub(super) fn claims(&self) -> Claims {
        if self.orbit.is_none() { return Claims::default(); }
        Claims {
            trigger: std::array::from_fn(|h| self.blocked[h] as u8 | (self.pane_blocked[h] as u8) << 1
                | (self.screen_blocked[h] as u8) << 2 | (self.player_blocked[h] as u8) << 3),
            grip: std::array::from_fn(|h| self.grips_taken[h] as u8 | (self.screen_grips[h] as u8) << 2),
            stick: self.sticks_taken.map(|yes| if yes { 16 } else { 0 }),
        }
    }
}

impl Claims {
    fn owners(self) -> [u8; 6] {
        let [l, r] = self.trigger;
        let [lg, rg] = self.grip;
        let [ls, rs] = self.stick;
        [l, r, lg, rg, ls, rs]
    }

    pub fn releasing(self, next: Self) -> bool {
        self.owners().into_iter().zip(next.owners()).any(|(old, new)| old != 0 && new == 0)
    }
}

#[derive(Default)]
pub(super) struct History {
    pub current: Claims,
    since: [Option<Instant>; 6],
    warned: [bool; 6],
}

impl History {
    pub fn record(&mut self, next: Claims, at: Instant, why: &str) {
        const LABEL: [&str; 6] = ["left trigger", "right trigger", "left grip", "right grip", "left stick", "right stick"]; // i18n: not shown (diagnostics)
        const OWNER: [&str; 5] = ["panels", "capture pane", "translation", "hand player", "capture/carousel"]; // i18n: not shown (diagnostics)
        for (i, (old, new)) in self.current.owners().into_iter().zip(next.owners()).enumerate() {
            if old == 0 && new == 0 { continue; }
            let age = at.saturating_duration_since(self.since[i].unwrap_or(at));
            let warn = new != 0 && !self.warned[i] && age >= Duration::from_secs(30);
            if old == new && !warn { continue; }
            let owners = |bits: u8| OWNER.iter().enumerate().filter_map(|(j, &s)| (bits & (1 << j) != 0).then_some(s)).collect::<Vec<_>>().join("+");
            let what = if new == 0 { "release" } else if old == 0 { "take" } else if warn { "WARNING prolonged" } else { "handover" }; // i18n: not shown (diagnostics)
            vr_log::input(&format!("controls: {what} {} after {} ms, owners [{}] -> [{}], {why}", LABEL[i], age.as_millis(), owners(old), owners(new))); // i18n: not shown (diagnostics)
            self.warned[i] = new != 0 && (self.warned[i] || warn);
            self.since[i] = (new != 0).then(|| self.since[i].unwrap_or(at));
        }
        self.current = next;
    }
}
use orbiters_openvr::input::Input;

fn allowed(path: &str, expected: &[&str]) -> bool {
    let source = path.split("/input/").last().unwrap_or(path).trim_start_matches('/').split('/').next().unwrap_or_default();
    expected.contains(&source)
}

impl Actions {
    pub(in crate::overlay) fn bindings_changed(&mut self) {
        self.checked_bindings = None;
    }

    /// Check every action of a requested set, including the analog trigger.
    /// SteamVR may reload the binding in place while the overlay is running.
    pub(super) fn check_overrides(&mut self, input: &Input<'_>, claims: Claims) -> Result<(), (&'static str, i32)> {
        let Some(orbit) = self.orbit else { return Ok(()) };
        let now = Instant::now();
        if self.checked_bindings.is_some_and(|(when, last)| last == claims && when.elapsed() < Duration::from_millis(250)) {
            return Ok(());
        }
        let first = self.checked_bindings.is_none();
        let mut verified = 0;
        let mut check = |actions: [u64; 2], expected: &[&str], taking: bool| {
            if !first && !taking { return Ok(()); }
            for action in actions {
                match input.binding_sources(action) {
                    Ok(rows) => {
                        for (_, source) in rows {
                            if !allowed(&source, expected) {
                                crate::vr_log::input(&format!("controls: unexpected binding for {}, refusing override when requested", expected[0])); // i18n: not shown (diagnostics)
                                if taking { return Err(("unexpected override binding", -1)); } // i18n: not shown (diagnostics)
                            } else {
                                verified += 1;
                            }
                        }
                    }
                    Err(code) if taking => return Err(("GetActionBindingInfo", code)),
                    Err(_) => {}
                }
            }
            Ok(())
        };
        let trigger = claims.trigger != [0; 2];
        check(orbit.triggers, &["trigger"], trigger)?;
        check(orbit.pulls, &["trigger"], trigger)?;
        if let Some((_, grips)) = self.hold {
            check(grips, &["grip"], claims.grip != [0; 2])?;
        }
        if let Some((_, sticks)) = self.small_view {
            check(sticks, &["joystick", "thumbstick", "trackpad"], claims.stick != [0; 2])?;
        }
        if first || self.checked_bindings.is_some_and(|(_, last)| last != claims && claims != Claims::default()) {
            crate::vr_log::input(&format!("controls: SteamVR returned {verified} matching override sources")); // i18n: not shown (diagnostics)
        }
        self.checked_bindings = Some((now, claims));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reloaded_binding_cannot_hide_a_menu_button_among_trigger_inputs() {
        for path in ["/input/y", "/user/hand/right/input/b/click", "/input/application_menu", "/input/trigger_other"] {
            assert!(!allowed(path, &["trigger"]));
        }
        assert!(allowed("/input/trigger", &["trigger"]));
        assert!(allowed("/user/hand/left/input/trigger/click", &["trigger"]));
    }
}
