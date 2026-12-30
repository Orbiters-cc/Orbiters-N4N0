//! Which stick walks and which one turns, and how, as VRChat has them (batch 1295; the owner: turning with the right stick outside VRChat "like in
//! VRChat"). All of it is only read: the binding SteamVR keeps as chosen for VRChat, and VRChat's own comfort turning.
//!
//! A hand is only another one than it was when the binding really names it. Without one to read, the stick that walks is fast walk's setting, as
//! ever, and the other one turns, which is what VRChat ships for every controller with two sticks (its own `StreamingAssets/SteamVR`: left moves,
//! right rotates). How fast it turns smoothly and by how much a step turns are in none of its settings: they are VRChat's own as measured
//! ([`PER_S`], [`FULL_FROM`], [`orbiters_translate::motion::TURN_STEP`]).

use crate::overlay::orbit::vrchat_grip::{binding_text, VRCHAT_APP_KEY};
use orbiters_core::settings::Hand;
use orbiters_openvr as vr;
use std::time::{Duration, Instant};

/// VRChat's smooth turning, the stick pushed all the way (radians a second), and the push from which it turns at all (measured in the sandbox,
/// batch 1206: nothing at half a push, 40 degrees a second at 0.6, about 200 at the end).
pub const PER_S: f32 = 3.5;
pub const FULL_FROM: f32 = 0.5;
/// The controllers may only be awake a moment after the walk may begin.
const ASKS_AGAIN: Duration = Duration::from_secs(2);

/// The hands (0 left, 1 right) by VRChat's binding: the one that moves and the one that rotates. `None` unless each is on one hand, not the same.
pub fn from_binding(text: &str) -> Option<[usize; 2]> {
    let binding: serde_json::Value = serde_json::from_str(text).ok()?;
    let sets = binding.get("bindings")?.as_object()?;
    let global = sets.iter().find(|(name, _)| name.eq_ignore_ascii_case("/actions/global")).map(|(_, set)| set)?;
    let sources = global.get("sources")?.as_array()?;
    let hand = |action: &str| {
        let mut on = [false; 2];
        for source in sources {
            let Some(path) = source.get("path").and_then(|p| p.as_str()).map(str::to_ascii_lowercase) else { continue };
            let Some(hand) = ["/user/hand/left/input/", "/user/hand/right/input/"].iter().position(|h| path.starts_with(h)) else { continue };
            let inputs = source.get("inputs").and_then(|i| i.as_object());
            on[hand] |= inputs.is_some_and(|i| i.values().any(|v| v.get("output").and_then(|o| o.as_str()).is_some_and(|o| o.eq_ignore_ascii_case(action))));
        }
        match on {
            [true, false] => Some(0),
            [false, true] => Some(1),
            _ => None,
        }
    };
    let hands = [hand("/actions/global/in/move")?, hand("/actions/global/in/rotate")?];
    (hands[0] != hands[1]).then_some(hands)
}

#[derive(Debug, Default)]
pub struct Sticks {
    /// As the binding has them; `None` where there is none to read.
    bound: Option<[usize; 2]>,
    /// VRChat turns in steps.
    pub steps: bool,
    /// Its controllers have a pad and no stick. VRChat turns by a click on it; here only the touch is read, and a thumb that rests on a pad must
    /// not turn anybody.
    pub pads: bool,
    /// The controllers it was read for were there.
    known: bool,
    asked: Option<Instant>,
}

impl Sticks {
    /// The hand that walks and the one that turns.
    pub fn hands(&self, walks: Hand) -> [usize; 2] {
        let walk = if walks == Hand::Left { 0 } else { 1 };
        self.bound.unwrap_or([walk, 1 - walk])
    }

    /// Read anew: the person may be back from VRChat, where they changed it.
    pub fn again(&mut self) {
        (self.known, self.asked) = (false, None);
    }

    /// Reads what is to be read, once, and again only until the controllers are there. Two settings of SteamVR's, a file and a value of VRChat's.
    pub fn read(&mut self, steamvr: &vr::Client, now: Instant) {
        if self.known || self.asked.is_some_and(|t| now.saturating_duration_since(t) < ASKS_AGAIN) {
            return;
        }
        let first = self.asked.replace(now).is_none();
        if first {
            self.steps = crate::overlay::worlds::view::vrchat_turns_in_steps().unwrap_or(false);
        }
        let controller = [vr::ControllerRole::RightHand, vr::ControllerRole::LeftHand].into_iter().find_map(|role| steamvr.string_property(steamvr.controller_index(role)?, vr::prop::CONTROLLER_TYPE));
        self.known = controller.is_some();
        self.pads = controller.as_deref() == Some("vive_controller");
        self.bound = controller
            .and_then(|c| std::ffi::CString::new(format!("{c}_250820_CurrentURL_steamvrinput")).ok())
            .and_then(|key| steamvr.setting_string(VRCHAT_APP_KEY, &key))
            .and_then(|url| binding_text(&url, vr::runtime_dir().as_deref()))
            .and_then(|text| from_binding(&text));
        if self.known {
            let from = if self.bound.is_some() { "VRChat's binding" } else { "no binding of VRChat's to read" }; // i18n: not shown (a log's words)
            crate::overlay::vr_log::line(&format!("walking outside VRChat: the hands that walk and turn are {:?} from {from}, in steps {}", self.bound, self.steps)); // i18n: not shown (a log's line)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(left: &str, right: &str) -> String {
        format!(
            r#"{{ "controller_type": "oculus_touch", "bindings": {{ "/actions/Global": {{ "sources": [
            {{ "path": "/user/hand/left/input/joystick", "mode": "joystick", "inputs": {{ "position": {{ "output": "/actions/global/in/{left}" }} }} }},
            {{ "path": "/user/hand/left/input/joystick", "mode": "button", "inputs": {{ "click": {{ "output": "/actions/global/in/run" }} }} }},
            {{ "path": "/user/hand/right/input/joystick", "mode": "joystick", "inputs": {{ "position": {{ "output": "/actions/global/in/{right}" }} }} }} ] }} }} }}"#
        )
    }

    /// The owner: the same keys as in VRChat. A binding that has them the other way round is followed; one that tells nothing changes nothing.
    #[test]
    fn the_hands_are_vrchats_where_its_binding_names_them_and_as_they_were_where_not() {
        let hands = |text: &str, set| Sticks { bound: from_binding(text), ..Default::default() }.hands(set);
        assert_eq!(hands(&binding("move", "rotate"), Hand::Left), [0, 1]);
        assert_eq!(hands(&binding("Rotate", "Move"), Hand::Left), [1, 0], "swapped in VRChat's binding");
        for tells_nothing in ["", "{}", "not json", &binding("move", "move"), &binding("move", "gesture"), &binding("gesture", "rotate")] {
            assert_eq!(from_binding(tells_nothing), None, "{tells_nothing}");
            assert_eq!(hands(tells_nothing, Hand::Left), [0, 1]);
            assert_eq!(hands(tells_nothing, Hand::Right), [1, 0], "fast walk's setting, as ever");
        }
    }
}
