//! The buttons that drag and turn the space (batch 1235): what they are called on the controllers in the hands, what VRChat does
//! with them too, and the choices of both. Changed here and used at once: SteamVR only gives this application every button.

use orbiters_core::settings::{SpaceButton, SpaceHand, SpacePress, VrSpaceSettings};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    Drag,
    Turn,
}

/// Controllers by what their buttons are called.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pads {
    /// A and B on the right, X and Y on the left.
    #[default]
    Abxy,
    /// A and B on each.
    Index,
    /// A trackpad and a menu button.
    Wand,
    /// A stick and a menu button.
    Mixed,
    /// A and B on the right, a pad of directions on the left.
    Frame,
}

impl Pads {
    /// SteamVR's name of a controller's type.
    pub fn of(controller: &str) -> Self {
        match controller {
            "knuckles" => Pads::Index,
            "vive_controller" => Pads::Wand,
            "holographic_controller" => Pads::Mixed,
            "frame_controller" => Pads::Frame,
            _ => Pads::Abxy,
        }
    }

    pub fn has(self, button: SpaceButton) -> bool {
        button != SpaceButton::Lower || !matches!(self, Pads::Wand | Pads::Mixed)
    }

    /// What `button` is called, for the hands it is of.
    pub fn name(self, button: SpaceButton, hand: SpaceHand) -> &'static str {
        match (button, self) {
            (SpaceButton::Grip, _) => tr("Grip"),
            (SpaceButton::Stick, Pads::Wand) => tr("Trackpad press"),
            (SpaceButton::Stick, _) => tr("Stick press"),
            (SpaceButton::Lower, Pads::Index) => "A",
            (SpaceButton::Upper, Pads::Index) => "B",
            (SpaceButton::Upper, Pads::Wand | Pads::Mixed) => tr("Menu button"),
            (SpaceButton::Lower, Pads::Frame) => [tr("A or pad down"), tr("Pad down"), "A"][hand as usize],
            (SpaceButton::Upper, Pads::Frame) => [tr("B or pad up"), tr("Pad up"), "B"][hand as usize],
            (SpaceButton::Lower, _) => [tr("A or X"), "X", "A"][hand as usize],
            (SpaceButton::Upper, _) => [tr("B or Y"), "Y", "B"][hand as usize],
        }
    }
}

pub fn hand_words(hand: SpaceHand) -> &'static str {
    match hand {
        SpaceHand::Either => tr("Either hand"),
        SpaceHand::Left => tr("Left hand"),
        SpaceHand::Right => tr("Right hand"),
    }
}

/// How `press` is made, in a line.
pub fn how(press: SpacePress) -> String {
    format!("{} · {}", if press.twice { tr("Press twice, then hold") } else { tr("Hold") }, hand_words(press.hand))
}

/// What else `press` does, that the person should know of before choosing it.
pub fn clash(pads: Pads, press: SpacePress) -> Option<&'static str> {
    Some(match (press.button, press.hand) {
        (SpaceButton::Grip, _) if press.twice => super::grip_words(),
        (SpaceButton::Grip, _) => tr("Grip also grabs in VRChat: every grab would move your space."),
        (SpaceButton::Stick, _) if pads == Pads::Wand => tr("The trackpad also walks and turns you in VRChat."),
        (SpaceButton::Stick, _) => return None,
        (SpaceButton::Lower, SpaceHand::Either) => tr("In VRChat this also jumps on the right and switches your microphone on the left."),
        (SpaceButton::Lower, SpaceHand::Left) => tr("This also switches your microphone in VRChat."),
        (SpaceButton::Lower, SpaceHand::Right) => tr("This also jumps in VRChat."),
        (SpaceButton::Upper, _) => tr("This also opens VRChat's menu."),
    })
}

/// Both hands dragging turn it as well.
pub fn both_turn(settings: &VrSpaceSettings) -> bool {
    settings.grab.hand == SpaceHand::Either
}

/// What a card of the two says: the button, how, and what it clashes with.
pub struct Said {
    pub title: &'static str,
    pub button: &'static str,
    pub how: String,
    pub clash: Option<&'static str>,
}

pub fn said(which: Which, settings: &VrSpaceSettings, pads: Pads) -> Said {
    let title = title(which);
    let press = match which {
        Which::Drag => Some(settings.grab),
        Which::Turn => settings.turn,
    };
    match press {
        Some(press) => Said { title, button: pads.name(press.button, press.hand), how: how(press), clash: clash(pads, press) },
        None if both_turn(settings) => Said { title, button: tr("Both hands"), how: tr("Drag with both hands, then turn them like a wheel.").into(), clash: None },
        None => Said { title, button: tr("Nothing yet"), how: tr("The hand that drags can't turn it alone. Choose a button.").into(), clash: None },
    }
}

pub fn title(which: Which) -> &'static str {
    match which {
        Which::Drag => tr("Drags your space"),
        Which::Turn => tr("Turns your space"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Grips,
    GripAndStick,
    HandEach,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Grips, Self::GripAndStick, Self::HandEach];

    pub fn presses(self) -> (SpacePress, Option<SpacePress>) {
        let stick = |hand| SpacePress::new(SpaceButton::Stick, false, hand);
        match self {
            Preset::Grips => (SpacePress::default(), None),
            Preset::GripAndStick => (SpacePress::default(), Some(stick(SpaceHand::Either))),
            Preset::HandEach => (stick(SpaceHand::Left), Some(stick(SpaceHand::Right))),
        }
    }

    pub fn of(settings: &VrSpaceSettings) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.presses() == (settings.grab, settings.turn))
    }

    /// Its name, and what it does.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Preset::Grips => (tr("Both grips"), tr("Grip twice drags. Do it with both hands to turn.")),
            Preset::GripAndStick => (tr("Grip and stick"), tr("Grip twice drags. Hold the stick down and turn your hand to turn.")),
            Preset::HandEach => (tr("One hand each"), tr("Hold the left stick down to drag, the right one to turn.")),
        }
    }

    pub fn patch(self) -> serde_json::Value {
        let (grab, turn) = self.presses();
        patch(grab, turn)
    }
}

fn patch(grab: SpacePress, turn: Option<SpacePress>) -> serde_json::Value {
    serde_json::json!({ "vr_space": { "grab": grab, "turn": turn } })
}

/// The settings with `press` doing `which` (`None`: no button of its own turns it). A press that is the other's gives the other
/// this one's old one, or, where that would be the same again, leaves turning to both hands.
pub fn choose(settings: &VrSpaceSettings, which: Which, press: Option<SpacePress>) -> serde_json::Value {
    let (grab, turn) = (settings.grab, settings.turn);
    match (which, press) {
        (Which::Drag, None) => patch(grab, turn),
        (Which::Drag, Some(press)) => {
            let turn = if turn.is_some_and(|t| t.meets(&press)) { Some(grab) } else { turn };
            patch(press, turn.filter(|t| !t.meets(&press)))
        }
        (Which::Turn, None) => patch(grab, None),
        (Which::Turn, Some(press)) if !press.meets(&grab) => patch(grab, Some(press)),
        (Which::Turn, Some(press)) => match turn.filter(|was| !was.meets(&press)) {
            Some(was) => patch(was, Some(press)),
            // Nothing else to drag with: the grip, or the stick where the grip is what now turns.
            None => patch(if press.button == SpaceButton::Grip { SpacePress::new(SpaceButton::Stick, false, SpaceHand::Either) } else { SpacePress::default() }, Some(press)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(settings: &VrSpaceSettings, patch: serde_json::Value) -> VrSpaceSettings {
        let all = orbiters_core::settings::Settings { vr_space: settings.clone(), ..Default::default() };
        let (all, left_out) = all.patched(&patch);
        assert!(left_out.is_empty(), "{left_out:?}");
        all.vr_space
    }

    #[test]
    fn whatever_is_chosen_one_press_never_does_both() {
        let presses: Vec<SpacePress> = SpaceButton::ALL.into_iter().flat_map(|b| [false, true].into_iter().flat_map(move |t| SpaceHand::ALL.map(|h| SpacePress::new(b, t, h)))).collect();
        for preset in Preset::ALL {
            let from = after(&VrSpaceSettings::default(), preset.patch());
            assert_eq!(Preset::of(&from), Some(preset));
            for &press in &presses {
                for which in [Which::Drag, Which::Turn] {
                    let now = after(&from, choose(&from, which, Some(press)));
                    assert_eq!(if which == Which::Drag { Some(now.grab) } else { now.turn }, Some(press), "what was chosen is what it does");
                    assert!(now.turn.is_none_or(|t| !t.meets(&now.grab)), "{preset:?} {which:?} {press:?}: {now:?}");
                }
            }
        }
        // The two exchanged.
        let from = after(&VrSpaceSettings::default(), Preset::GripAndStick.patch());
        let now = after(&from, choose(&from, Which::Drag, from.turn));
        assert_eq!((now.grab, now.turn), (from.turn.unwrap(), Some(from.grab)));
        assert_eq!(after(&now, choose(&now, Which::Turn, None)).turn, None);
    }

    #[test]
    fn a_button_has_the_name_it_has_on_the_controller_and_what_it_does_in_vrchat_is_said() {
        let right = SpacePress::new(SpaceButton::Lower, false, SpaceHand::Right);
        assert_eq!((Pads::of("oculus_touch").name(right.button, right.hand), Pads::of("oculus_touch").name(right.button, SpaceHand::Left)), ("A", "X"));
        assert!(clash(Pads::Abxy, right).is_some() && clash(Pads::Abxy, SpacePress::new(SpaceButton::Stick, false, SpaceHand::Either)).is_none());
        assert!(!Pads::of("vive_controller").has(SpaceButton::Lower));
        // Held at once it is every grab; twice only what is held already.
        assert_ne!(clash(Pads::Abxy, SpacePress::default()), clash(Pads::Abxy, SpacePress { twice: false, ..SpacePress::default() }));
    }
}
