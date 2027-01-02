//! The overlay's SteamVR actions (`IVRInput`): one action manifest, as SteamVR takes one per process, with the walk
//! boost's sticks, what opens N4N0's menu (nothing by default, [`OLD_OPENERS`] says why; whatever the person binds, two taps
//! on a touch sensor included), each hand's trigger (it presses where that index finger points
//! on N4N0's screen, and where its laser points on the floating panel), each hand's touchpad and stick for the avatar
//! (contracts `Docs/n4n0-input.md`), each hand's laser (its controller's tip) and grip for the floating panel, and their
//! default bindings for each kind of controller (people change them in SteamVR's controller settings, under Orbiters).
//! SteamVR gives the same inputs to VRChat as well. The sampler continues the same sets while rendering stalls.
mod sampler;
pub(super) use sampler::MenuReads;
pub(crate) use sampler::Quiet as SamplerQuiet;
mod loading;
mod health;
mod saved;
mod unknown;
pub use saved::binding_in_use;
use saved::keep_saved_bindings_whole;
pub(super) use health::BindingWatch;

use orbiters_core::locks::*;
use orbiters_core::settings::SpacePress;
use orbiters_i18n::tr;
use orbiters_n4n0::input::{Pad, Pads};
use orbiters_openvr::input::{ActionHandle, ActionSetHandle, ActiveSet, OVERLAY_GLOBAL_PRIORITY_MIN};
use orbiters_openvr::{self as vr};
use super::floating::space;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Where the action manifest and its default bindings are written for SteamVR.
fn manifest_dir() -> PathBuf {
    orbiters_core::paths::local_data_root().join("SteamVR")
}

const ACTIONS: &str = r#"{
  "default_bindings": [
    { "controller_type": "knuckles", "binding_url": "bindings_knuckles.json" },
    { "controller_type": "oculus_touch", "binding_url": "bindings_oculus_touch.json" },
    { "controller_type": "vive_controller", "binding_url": "bindings_vive_controller.json" },
    { "controller_type": "holographic_controller", "binding_url": "bindings_holographic_controller.json" },
    { "controller_type": "hpmotioncontroller", "binding_url": "bindings_hpmotioncontroller.json" },
    { "controller_type": "vive_cosmos_controller", "binding_url": "bindings_vive_cosmos_controller.json" },
    { "controller_type": "vive_focus3_controller", "binding_url": "bindings_vive_focus3_controller.json" },
    { "controller_type": "pico_controller", "binding_url": "bindings_pico_controller.json" },
    { "controller_type": "frame_controller", "binding_url": "bindings_frame_controller.json" }
  ],
  "actions": [
    { "name": "/actions/walk/in/move_left", "type": "vector2" },
    { "name": "/actions/walk/in/move_right", "type": "vector2" },
    { "name": "/actions/menu/in/open", "type": "boolean", "requirement": "optional" },
    { "name": "/actions/menu/in/open_two_taps", "type": "boolean", "requirement": "optional" },
    { "name": "/actions/menu/in/pull_left", "type": "vector1" },
    { "name": "/actions/menu/in/pull_right", "type": "vector1" },
    { "name": "/actions/menu/in/press_left", "type": "boolean" },
    { "name": "/actions/menu/in/press_right", "type": "boolean" },
    { "name": "/actions/avatar/in/touchpad_left", "type": "vector2" },
    { "name": "/actions/avatar/in/touchpad_left_touch", "type": "boolean" },
    { "name": "/actions/avatar/in/touchpad_left_click", "type": "boolean" },
    { "name": "/actions/avatar/in/touchpad_left_force", "type": "vector1" },
    { "name": "/actions/avatar/in/touchpad_right", "type": "vector2" },
    { "name": "/actions/avatar/in/touchpad_right_touch", "type": "boolean" },
    { "name": "/actions/avatar/in/touchpad_right_click", "type": "boolean" },
    { "name": "/actions/avatar/in/touchpad_right_force", "type": "vector1" },
    { "name": "/actions/avatar/in/stick_left", "type": "vector2" },
    { "name": "/actions/avatar/in/stick_left_touch", "type": "boolean" },
    { "name": "/actions/avatar/in/stick_left_click", "type": "boolean" },
    { "name": "/actions/avatar/in/stick_right", "type": "vector2" },
    { "name": "/actions/avatar/in/stick_right_touch", "type": "boolean" },
    { "name": "/actions/avatar/in/stick_right_click", "type": "boolean" },
    { "name": "/actions/panel/in/laser_left", "type": "pose" },
    { "name": "/actions/panel/in/laser_right", "type": "pose" },
    { "name": "/actions/panel/in/grab_left", "type": "boolean" },
    { "name": "/actions/panel/in/grab_right", "type": "boolean" },
    { "name": "/actions/orbit/in/menu_left", "type": "boolean" },
    { "name": "/actions/orbit/in/menu_right", "type": "boolean" },
    { "name": "/actions/orbit_block/in/trigger_left", "type": "boolean" },
    { "name": "/actions/orbit_block/in/trigger_right", "type": "boolean" },
    { "name": "/actions/orbit_block/in/pull_left", "type": "vector1" },
    { "name": "/actions/orbit_block/in/pull_right", "type": "vector1" },
    { "name": "/actions/orbit_hold/in/grip_left", "type": "boolean" },
    { "name": "/actions/orbit_hold/in/grip_right", "type": "boolean" },
    { "name": "/actions/grip/in/value_left", "type": "vector1" },
    { "name": "/actions/grip/in/value_right", "type": "vector1" },
    { "name": "/actions/small_view/in/stick_left", "type": "vector2" },
    { "name": "/actions/small_view/in/stick_right", "type": "vector2" },
    { "name": "/actions/space/in/drag_left", "type": "boolean", "requirement": "optional" },
    { "name": "/actions/space/in/drag_right", "type": "boolean", "requirement": "optional" },
    { "name": "/actions/space/in/turn_left", "type": "boolean", "requirement": "optional" },
    { "name": "/actions/space/in/turn_right", "type": "boolean", "requirement": "optional" },
    { "name": "/actions/fingers/in/skeleton_left", "type": "skeleton", "skeleton": "/skeleton/hand/left", "requirement": "optional" },
    { "name": "/actions/fingers/in/skeleton_right", "type": "skeleton", "skeleton": "/skeleton/hand/right", "requirement": "optional" },
    { "name": "/actions/fingers/out/pulse_left", "type": "vibration", "requirement": "optional" },
    { "name": "/actions/fingers/out/pulse_right", "type": "vibration", "requirement": "optional" },
    { "name": "/actions/buttons/in/grip_left", "type": "boolean" },
    { "name": "/actions/buttons/in/grip_right", "type": "boolean" },
    { "name": "/actions/buttons/in/stick_left", "type": "boolean" },
    { "name": "/actions/buttons/in/stick_right", "type": "boolean" },
    { "name": "/actions/buttons/in/lower_left", "type": "boolean" },
    { "name": "/actions/buttons/in/lower_right", "type": "boolean" },
    { "name": "/actions/buttons/in/upper_left", "type": "boolean" },
    { "name": "/actions/buttons/in/upper_right", "type": "boolean" }
  ],
  "action_sets": [ { "name": "/actions/walk", "usage": "leftright" }, { "name": "/actions/menu", "usage": "leftright" }, { "name": "/actions/avatar", "usage": "leftright" },
    { "name": "/actions/panel", "usage": "leftright" }, { "name": "/actions/orbit", "usage": "leftright" }, { "name": "/actions/orbit_block", "usage": "leftright" },
    { "name": "/actions/grip", "usage": "leftright" }, { "name": "/actions/small_view", "usage": "leftright" }, { "name": "/actions/orbit_hold", "usage": "leftright" },
    { "name": "/actions/space", "usage": "leftright" }, { "name": "/actions/buttons", "usage": "leftright" },
    { "name": "/actions/fingers", "usage": "leftright" } ],
  "localization": [ { "language_tag": "en_US", "/actions/walk": "Fast walk",
    "/actions/walk/in/move_left": "Walking stick (left hand)", "/actions/walk/in/move_right": "Walking stick (right hand)",
    "/actions/menu": "N4N0's menu", "/actions/menu/in/open": "Open N4N0's menu (a press)",
    "/actions/menu/in/open_two_taps": "Open N4N0's menu (two quick taps on a touch sensor; a thumb passing over it can open it)",
    "/actions/menu/in/pull_left": "Camera shutter pull (left hand)", "/actions/menu/in/pull_right": "Camera shutter pull (right hand)",
    "/actions/menu/in/press_left": "Press on N4N0's screen (left hand)", "/actions/menu/in/press_right": "Press on N4N0's screen (right hand)",
    "/actions/avatar": "Avatar input",
    "/actions/avatar/in/touchpad_left": "Touchpad (left hand)", "/actions/avatar/in/touchpad_left_touch": "Touchpad touched (left hand)",
    "/actions/avatar/in/touchpad_left_click": "Touchpad pressed (left hand)", "/actions/avatar/in/touchpad_left_force": "Touchpad force (left hand)",
    "/actions/avatar/in/touchpad_right": "Touchpad (right hand)", "/actions/avatar/in/touchpad_right_touch": "Touchpad touched (right hand)",
    "/actions/avatar/in/touchpad_right_click": "Touchpad pressed (right hand)", "/actions/avatar/in/touchpad_right_force": "Touchpad force (right hand)",
    "/actions/avatar/in/stick_left": "Stick (left hand)", "/actions/avatar/in/stick_left_touch": "Stick touched (left hand)",
    "/actions/avatar/in/stick_left_click": "Stick pressed (left hand)",
    "/actions/avatar/in/stick_right": "Stick (right hand)", "/actions/avatar/in/stick_right_touch": "Stick touched (right hand)",
    "/actions/avatar/in/stick_right_click": "Stick pressed (right hand)",
    "/actions/panel": "Orbiters panel",
    "/actions/panel/in/laser_left": "Laser (left hand)", "/actions/panel/in/laser_right": "Laser (right hand)",
    "/actions/panel/in/grab_left": "Grab the Orbiters panel (left hand)", "/actions/panel/in/grab_right": "Grab the Orbiters panel (right hand)",
    "/actions/orbit": "Panels around VRChat's menus",
    "/actions/orbit/in/menu_left": "VRChat's menu button (left hand)", "/actions/orbit/in/menu_right": "VRChat's menu button (right hand)",
    "/actions/orbit_block": "Trigger on the panels (taken from VRChat while pointing at them)",
    "/actions/orbit_block/in/trigger_left": "Press on a panel (left hand)", "/actions/orbit_block/in/trigger_right": "Press on a panel (right hand)",
    "/actions/orbit_block/in/pull_left": "Trigger's pull (left hand)", "/actions/orbit_block/in/pull_right": "Trigger's pull (right hand)",
    "/actions/orbit_hold": "Grip on the standalone menu (taken from VRChat while pointing at it or holding it)",
    "/actions/orbit_hold/in/grip_left": "Hold the standalone menu (left hand)", "/actions/orbit_hold/in/grip_right": "Hold the standalone menu (right hand)",
    "/actions/grip": "How far each grip is pulled (to grip VRChat's camera as VRChat does)",
    "/actions/grip/in/value_left": "Grip's pull (left hand)", "/actions/grip/in/value_right": "Grip's pull (right hand)",
    "/actions/small_view": "Stick on a 3D capture or its panel (taken from VRChat while pointing at them)",
    "/actions/small_view/in/stick_left": "Move in a 3D capture, flip captures (left hand)", "/actions/small_view/in/stick_right": "Move in a 3D capture, flip captures (right hand)",
    "/actions/space": "Space drag and turn (turned on in N4N0's VR settings)",
    "/actions/space/in/drag_left": "Drag your space: hold (left hand)", "/actions/space/in/drag_right": "Drag your space: hold (right hand)",
    "/actions/space/in/turn_left": "Turn your space: hold (left hand)", "/actions/space/in/turn_right": "Turn your space: hold (right hand)",
    "/actions/fingers": "Touching N4N0's menus with your fingers",
    "/actions/fingers/in/skeleton_left": "Your hand (left)", "/actions/fingers/in/skeleton_right": "Your hand (right)",
    "/actions/fingers/out/pulse_left": "A touch felt (left hand)", "/actions/fingers/out/pulse_right": "A touch felt (right hand)",
    "/actions/buttons": "The buttons N4N0's VR settings let you choose from",
    "/actions/buttons/in/grip_left": "Grip (left hand)", "/actions/buttons/in/grip_right": "Grip (right hand)",
    "/actions/buttons/in/stick_left": "Stick pressed (left hand)", "/actions/buttons/in/stick_right": "Stick pressed (right hand)",
    "/actions/buttons/in/lower_left": "Lower button (left hand)", "/actions/buttons/in/lower_right": "Lower button (right hand)",
    "/actions/buttons/in/upper_left": "Upper button (left hand)", "/actions/buttons/in/upper_right": "Upper button (right hand)" } ]
}"#;

/// What opened N4N0's menu by default in versions before batch 1235, by controller (its left hand; SteamVR's "double" press to `open`). **Nothing does now,
/// on any controller**: the watch on the wrist, the wake word, a hand on N4N0 and what a person binds do.
///
/// Two quick taps on the left thumbrest (Touch) or trackpad (Index, WMR) were the default of most, [`OLD_TAPS`]. In Enzo's session of 2026-12-23 they opened
/// the menu 18 times in 25 minutes, none of them asked for ("just grabbing the controllers or putting them on my legs triggers it [...] It's extremely
/// annoying and must absolutely be fixed"), with touches 45 to 396 ms apart as a thumb moves about a controller: no timing tells them from a wanted
/// double tap. A button is no better: X and A are VRChat's microphone, which people press twice (muted? unmuted?), and a trackpad pressed twice is walking.
///
/// People bind whatever they like in SteamVR's settings: one press of anything bound to `open` opens it, and a touch sensor bound to `open_two_taps` opens it
/// with two taps ([`Taps`]). SteamVR keeps copies of these defaults as saved bindings: [`without_old_openers`].
const OLD_OPENERS: [(&str, &[&str]); 9] = [
    ("knuckles", &["thumbstick"]),
    ("oculus_touch", &["joystick"]),
    ("vive_controller", &["trackpad"]),
    ("holographic_controller", &["joystick"]),
    ("hpmotioncontroller", &["joystick", "x"]),
    ("vive_cosmos_controller", &["joystick", "x"]),
    ("vive_focus3_controller", &["joystick", "x"]),
    ("pico_controller", &["joystick", "x"]),
    ("frame_controller", &["thumbstick", "view"]),
];
/// The touch sensors that opened it by default, through an action since gone.
const OLD_TAPS: [&str; 2] = ["/user/hand/left/input/thumbrest", "/user/hand/left/input/trackpad"];
const OLD_TAP_ACTION: &str = "/actions/menu/in/open_tap";
const TWO_TAPS_ACTION: &str = "/actions/menu/in/open_two_taps";
const OPEN_ACTION: &str = "/actions/menu/in/open";

/// Default bindings: each hand's stick (a Vive wand's trackpad) to its move action, each
/// hand's trigger click to its press, each hand's touchpad and stick, where the controller has them, to the avatar's
/// input, and each hand's tip and grip to the floating panel's laser and grab.
fn bindings(controller: &str, input: &str, mode: &str) -> String {
    let source = |hand: &str| {
        format!(
            r#"{{ "path": "/user/hand/{hand}/input/{input}", "mode": "{mode}", "inputs": {{ "position": {{ "output": "/actions/walk/in/move_{hand}" }} }} }}"#
        )
    };
    let press = |hand: &str| {
        format!(r#"{{ "path": "/user/hand/{hand}/input/trigger", "mode": "trigger", "inputs": {{ "click": {{ "output": "/actions/menu/in/press_{hand}" }}, "pull": {{ "output": "/actions/menu/in/pull_{hand}" }} }} }}"#)
    };
    let avatar = avatar_sources(controller).join(", ");
    let panel = panel_bindings(controller);
    let orbit = orbit_bindings(controller);
    let orbit_block = orbit_block_bindings();
    let grip = grip_bindings();
    let small_view = small_view_bindings(input, mode);
    let orbit_hold = orbit_hold_bindings(controller);
    let buttons = button_bindings(controller, input);
    let fingers = finger_bindings(controller);
    format!(
        r#"{{ "controller_type": "{controller}", "name": "Orbiters", "description": "Fast walk's sticks; the triggers press on N4N0's screen and the Orbiters panel; the touchpads and sticks reach the avatar; the grips move the Orbiters panel",
  "bindings": {{ "/actions/walk": {{ "sources": [ {}, {} ] }}, "/actions/menu": {{ "sources": [ {}, {} ] }}, "/actions/avatar": {{ "sources": [ {avatar} ] }}, "/actions/panel": {panel}, "/actions/orbit": {orbit}, "/actions/orbit_block": {orbit_block}, "/actions/grip": {grip}, "/actions/small_view": {small_view}, "/actions/orbit_hold": {orbit_hold}, "/actions/space": {{ "sources": [] }}, "/actions/buttons": {buttons}, "/actions/fingers": {fingers} }} }}"#,
        source("left"),
        source("right"),
        press("left"),
        press("right")
    )
}

/// The floating panel's set: each hand's laser from its controller's tip (where SteamVR's own laser starts, pointing
/// as it points) and its grip as each kind of controller has one: an Index's squeezed (its grab), a wand's button, the
/// others' pulled past their click.
fn panel_bindings(controller: &str) -> String {
    let (mode, input) = match controller {
        "knuckles" => ("grab", "grab"),
        "vive_controller" => ("button", "click"),
        _ => ("trigger", "click"),
    };
    let laser = |hand: &str| format!(r#"{{ "output": "/actions/panel/in/laser_{hand}", "path": "/user/hand/{hand}/pose/tip" }}"#);
    let grab =
        |hand: &str| format!(r#"{{ "path": "/user/hand/{hand}/input/grip", "mode": "{mode}", "inputs": {{ "{input}": {{ "output": "/actions/panel/in/grab_{hand}" }} }} }}"#);
    format!(r#"{{ "poses": [ {}, {} ], "sources": [ {}, {} ] }}"#, laser("left"), laser("right"), grab("left"), grab("right"))
}

/// VRChat's menu button as its own default bindings have it (`VRChat_Data/StreamingAssets/SteamVR/bindings_*.json`, its `Menu` action): what the panels' guess at
/// its menus follows. Read alongside VRChat, taking nothing from it.
fn menu_button(controller: &str, hand: &str) -> &'static str {
    match controller {
        "knuckles" => "b",
        "frame_controller" if hand == "left" => "dpad_up",
        "vive_controller" | "holographic_controller" => "application_menu",
        _ => {
            if hand == "left" {
                "y"
            } else {
                "b"
            }
        }
    }
}

/// Each hand's menu button for the panels around VRChat's menus.
fn orbit_bindings(controller: &str) -> String {
    let source = |hand: &str, button: &str| {
        format!(r#"{{ "path": "/user/hand/{hand}/input/{button}", "mode": "button", "inputs": {{ "click": {{ "output": "/actions/orbit/in/menu_{hand}" }} }} }}"#)
    };
    // SteamVR maps VRChat's Touch Y/B to all three upper buttons per hand.
    // Our native Frame profile must follow the same buttons without taking them.
    let mut sources = vec![source("left", menu_button(controller, "left")), source("right", menu_button(controller, "right"))];
    if controller == "frame_controller" {
        sources.extend([source("left", "dpad_left"), source("left", "dpad_right"), source("right", "x"), source("right", "y")]);
    }
    format!(r#"{{ "sources": [ {} ] }}"#, sources.join(", "))
}

/// Each hand's trigger, whole: this set made active at SteamVR's overlay priority takes that source from VRChat (`overlay::orbit::block`).
fn orbit_block_bindings() -> String {
    let source = |hand: &str| {
        format!(r#"{{ "path": "/user/hand/{hand}/input/trigger", "mode": "trigger", "inputs": {{ "click": {{ "output": "/actions/orbit_block/in/trigger_{hand}" }}, "pull": {{ "output": "/actions/orbit_block/in/pull_{hand}" }} }} }}"#)
    };
    format!(r#"{{ "sources": [ {}, {} ] }}"#, source("left"), source("right"))
}

/// Each hand's grip, as the floating panel's grab has it on each kind of controller ([`panel_bindings`]): this set made active at SteamVR's overlay priority
/// takes that grip from VRChat for that hand while its laser is on the standalone menu and while it holds it (batch 1202 round 4), so a grip on the menu
/// never also grabs something of VRChat's. A set of its own: a saved binding that predates it gets it whole ([`keep_saved_bindings_whole`]).
fn orbit_hold_bindings(controller: &str) -> String {
    let (mode, input) = match controller {
        "knuckles" => ("grab", "grab"),
        "vive_controller" => ("button", "click"),
        _ => ("trigger", "click"),
    };
    let source =
        |hand: &str| format!(r#"{{ "path": "/user/hand/{hand}/input/grip", "mode": "{mode}", "inputs": {{ "{input}": {{ "output": "/actions/orbit_hold/in/grip_{hand}" }} }} }}"#);
    format!(r#"{{ "sources": [ {}, {} ] }}"#, source("left"), source("right"))
}

/// The buttons VR settings lets a person choose from (batch 1235), each hand's: all of them are read here, and which one drags
/// the space and which one turns it is this application's setting, changed without SteamVR. (What is bound to the space's own
/// actions on SteamVR's page moves it too: nothing is, by default.)
fn button_bindings(controller: &str, stick: &str) -> String {
    let (mode, input) = match controller {
        "knuckles" => ("grab", "grab"),
        "vive_controller" => ("button", "click"),
        _ => ("trigger", "click"),
    };
    let mut sources = Vec::new();
    for hand in ["left", "right"] {
        let mut add = |path: &str, mode: &str, input: &str, what: &str| {
            sources.push(format!(r#"{{ "path": "/user/hand/{hand}/input/{path}", "mode": "{mode}", "inputs": {{ "{input}": {{ "output": "/actions/buttons/in/{what}_{hand}" }} }} }}"#));
        };
        add("grip", mode, input, "grip");
        add(stick, "button", "click", "stick");
        let lower = match (controller, hand) {
            ("knuckles", _) | (_, "right") => Some("a"),
            ("frame_controller", _) => Some("dpad_down"),
            _ => Some("x"),
        };
        if let Some(lower) = lower.filter(|_| !matches!(controller, "vive_controller" | "holographic_controller")) {
            add(lower, "button", "click", "lower");
        }
        add(menu_button(controller, hand), "button", "click", "upper");
    }
    format!(r#"{{ "sources": [ {} ] }}"#, sources.join(", "))
}

/// Each hand's skeleton, whose index finger touches the menus ([`super::fingers`]), and the controller's buzz when it does. A set of its own: a saved
/// binding that predates it gets it whole. Mixed Reality's controllers have no skeleton: there the finger is where the controller's tip is.
fn finger_bindings(controller: &str) -> String {
    let each = |what: &dyn Fn(&str) -> String| format!("{}, {}", what("left"), what("right"));
    let skeletons = match controller {
        "holographic_controller" | "hpmotioncontroller" => String::new(),
        _ => each(&|hand| format!(r#"{{ "output": "/actions/fingers/in/skeleton_{hand}", "path": "/user/hand/{hand}/input/skeleton/{hand}" }}"#)),
    };
    let pulses = each(&|hand| format!(r#"{{ "output": "/actions/fingers/out/pulse_{hand}", "path": "/user/hand/{hand}/output/haptic" }}"#));
    format!(r#"{{ "haptics": [ {pulses} ], "skeleton": [ {skeletons} ], "sources": [] }}"#)
}

/// Each hand's stick (a wand's trackpad), whole: this set made active at SteamVR's overlay priority takes that stick from VRChat while it moves in a 3D
/// capture or flips captures ([`StickTake`]), so the person neither walks nor turns in VRChat meanwhile. A set of its own: a saved binding that predates it
/// gets it whole ([`keep_saved_bindings_whole`] adds sets, never actions to a set).
fn small_view_bindings(input: &str, mode: &str) -> String {
    let source = |hand: &str| {
        format!(r#"{{ "path": "/user/hand/{hand}/input/{input}", "mode": "{mode}", "inputs": {{ "position": {{ "output": "/actions/small_view/in/stick_{hand}" }} }} }}"#)
    };
    format!(r#"{{ "sources": [ {}, {} ] }}"#, source("left"), source("right"))
}

/// Each hand's grip, how far it is pulled (0 to 1): VRChat takes and lets go of its camera panel at its own thresholds of that pull
/// (`overlay::orbit::vrchat_grip`), which a click at SteamVR's thresholds does not follow. A grip with no pull (a wand's button) leaves it inactive.
fn grip_bindings() -> String {
    let source = |hand: &str| format!(r#"{{ "path": "/user/hand/{hand}/input/grip", "mode": "trigger", "inputs": {{ "pull": {{ "output": "/actions/grip/in/value_{hand}" }} }} }}"#);
    format!(r#"{{ "sources": [ {}, {} ] }}"#, source("left"), source("right"))
}

/// The controllers' touchpads (with a force sensor or not) and sticks (their input path) for the avatar's input; the
/// controllers [`CONTROLLERS`] lists, in its order.
const PADS: [(&str, Option<bool>, Option<&str>); 9] = [
    ("knuckles", Some(true), Some("thumbstick")),
    ("oculus_touch", None, Some("joystick")),
    ("vive_controller", Some(false), None),
    ("holographic_controller", Some(false), Some("joystick")),
    ("hpmotioncontroller", None, Some("joystick")),
    ("vive_cosmos_controller", None, Some("joystick")),
    ("vive_focus3_controller", None, Some("joystick")),
    ("pico_controller", None, Some("joystick")),
    ("frame_controller", None, Some("thumbstick")),
];

/// The avatar input's binding sources for `controller`: each hand's touchpad (position, touch, click, and its force
/// sensor) and stick (position, touch, click).
fn avatar_sources(controller: &str) -> Vec<String> {
    let Some(&(_, touchpad, stick)) = PADS.iter().find(|(c, _, _)| *c == controller) else { return Vec::new() };
    let mut out = Vec::new();
    for hand in ["left", "right"] {
        if let Some(force) = touchpad {
            let a = format!("/actions/avatar/in/touchpad_{hand}");
            out.push(format!(
                r#"{{ "path": "/user/hand/{hand}/input/trackpad", "mode": "trackpad", "inputs": {{ "position": {{ "output": "{a}" }}, "touch": {{ "output": "{a}_touch" }}, "click": {{ "output": "{a}_click" }} }} }}"#
            ));
            if force {
                out.push(format!(r#"{{ "path": "/user/hand/{hand}/input/trackpad", "mode": "force_sensor", "inputs": {{ "force": {{ "output": "{a}_force" }} }} }}"#));
            }
        }
        if let Some(input) = stick {
            let a = format!("/actions/avatar/in/stick_{hand}");
            out.push(format!(
                r#"{{ "path": "/user/hand/{hand}/input/{input}", "mode": "joystick", "inputs": {{ "position": {{ "output": "{a}" }}, "touch": {{ "output": "{a}_touch" }}, "click": {{ "output": "{a}_click" }} }} }}"#
            ));
        }
    }
    out
}

/// The controllers with default bindings, the stick's input path and its mode. VIVE Focus 3 and Pico controllers as
/// Steam Link and Pico's streaming drivers describe them, the Steam Frame's as its driver does.
const CONTROLLERS: [(&str, &str, &str); 9] = [
    ("knuckles", "thumbstick", "joystick"),
    ("oculus_touch", "joystick", "joystick"),
    ("vive_controller", "trackpad", "trackpad"),
    ("holographic_controller", "joystick", "joystick"),
    ("hpmotioncontroller", "joystick", "joystick"),
    ("vive_cosmos_controller", "joystick", "joystick"),
    ("vive_focus3_controller", "joystick", "joystick"),
    ("pico_controller", "joystick", "joystick"),
    ("frame_controller", "thumbstick", "joystick"),
];

/// What becomes of a saved binding that could not be read.
#[derive(Debug, PartialEq)]
enum Unreadable {
    /// A `file://` binding whose file is gone from a drive that is there: let go, its autosave too when it is the same address.
    Gone { autosave_too: bool },
    /// Anything else stays as it is, for this reason (no address in the log: it holds the person's folders).
    Kept(&'static str),
}

/// [`Unreadable`] for the saved binding at `url` (its `AutosaveURL` beside it), `exists` saying whether a path is there.
/// `exists`: whether a path is there, `None` when that cannot be told (access denied on a folder on the way, verify2: read as "gone").
fn unreadable_binding(url: &str, autosave: Option<&str>, exists: impl Fn(&Path) -> Option<bool>) -> Unreadable {
    if url.starts_with("vr-input-workshop://") {
        return Unreadable::Kept("a Workshop binding not downloaded or not readable"); // i18n: not shown (a log's line)
    }
    let Some(path) = local_file_path(url) else { return Unreadable::Kept("an address of another kind") }; // i18n: not shown (a log's line)
    let path = Path::new(&path);
    match exists(path) {
        Some(false) => {}
        Some(true) => return Unreadable::Kept("a file that is there but could not be read"), // i18n: not shown (a log's line)
        None => return Unreadable::Kept("a file that could not be looked at"), // i18n: not shown (a log's line)
    }
    let drive = path.ancestors().last().filter(|root| !root.as_os_str().is_empty());
    if !drive.is_some_and(|root| exists(root) == Some(true)) {
        return Unreadable::Kept("a file on a drive that is not there"); // i18n: not shown (a log's line)
    }
    Unreadable::Gone { autosave_too: autosave == Some(url) }
}

/// The path a `file://` address names, its `%XX` escapes decoded (a space is `%20` in SteamVR's addresses); `None` for another kind,
/// or for an escape that does not decode.
fn local_file_path(url: &str) -> Option<String> {
    let raw = url.strip_prefix("file:///").or_else(|| url.strip_prefix("file://"))?;
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The file a saved binding's address stands for: a Workshop item's (the one file in its folder, under SteamVR's own Steam library) or a file's.
pub(super) fn saved_binding_file(url: &str, runtime: Option<&Path>) -> Option<PathBuf> {
    if let Some(item) = url.strip_prefix("vr-input-workshop://") {
        let library = runtime?.parent()?.parent()?;
        let folder = library.join("workshop").join("content").join("250820").join(item);
        return std::fs::read_dir(folder).ok()?.filter_map(Result::ok).map(|e| e.path()).find(|p| p.is_file());
    }
    local_file_path(url).map(PathBuf::from)
}

/// A saved binding's menu set (`menu`) for `controller` without what opened N4N0's menu by default before batch 1235 ([`OLD_OPENERS`], [`OLD_TAPS`]): SteamVR's
/// autosave copied those defaults into bindings nobody chose, where they would go on opening it unasked. Nothing comes in their place. The same taps bound
/// anywhere else were chosen, and go on through the action's new name; a press bound anywhere else, or with anything of its own, is left as it is.
/// `presses`: the double presses go too, once for each saved binding, as one bound again after that is chosen (the taps' old action cannot be bound any
/// more). True when it changed.
fn without_old_openers(menu: &mut serde_json::Value, controller: &str, presses: bool) -> bool {
    let Some(sources) = menu.get_mut("sources").and_then(|s| s.as_array_mut()) else { return false };
    let old = OLD_OPENERS.iter().find(|(c, _)| *c == controller).map_or(&[][..], |(_, inputs)| inputs);
    let double = serde_json::json!({ "double": { "output": OPEN_ACTION } });
    let was = sources.len();
    sources.retain(|source| {
        let ours = source["path"].as_str().and_then(|path| path.strip_prefix("/user/hand/left/input/")).is_some_and(|input| old.contains(&input));
        !(presses && ours && source["mode"] == "button" && source["inputs"] == double && source.get("parameters").is_none())
    });
    let mut changed = sources.len() != was;
    for source in sources.iter_mut() {
        let default = source["path"].as_str().is_some_and(|path| OLD_TAPS.contains(&path));
        let Some(inputs) = source.get_mut("inputs").and_then(|i| i.as_object_mut()) else { continue };
        let before = inputs.len();
        if default {
            inputs.retain(|_, input| input["output"] != OLD_TAP_ACTION);
        }
        changed |= inputs.len() != before;
        for input in inputs.values_mut().filter(|input| input["output"] == OLD_TAP_ACTION) {
            input["output"] = TWO_TAPS_ACTION.into();
            changed = true;
        }
    }
    if changed {
        sources.retain(|source| source["inputs"].as_object().is_none_or(|inputs| !inputs.is_empty()));
    }
    changed
}

/// `saved` with the action sets of `ours` that it lacks and without what once opened the menu by default ([`without_old_openers`]), the
/// rest as it is: `None` when nothing changes, or when either is not a binding.
fn merged_binding(saved: &str, ours: &str, presses: bool) -> Option<String> {
    let mut saved: serde_json::Value = serde_json::from_str(saved).ok()?;
    let ours: serde_json::Value = serde_json::from_str(ours).ok()?;
    let controller = ours["controller_type"].as_str().unwrap_or_default();
    let theirs = saved.get_mut("bindings")?.as_object_mut()?;
    let mut added = false;
    for (set, binding) in ours.get("bindings")?.as_object()? {
        if !theirs.contains_key(set) {
            theirs.insert(set.clone(), binding.clone());
            added = true;
        } else if set == "/actions/menu" {
            added |= theirs.get_mut(set).is_some_and(|menu| without_old_openers(menu, controller, presses));
        }
    }
    added.then(|| serde_json::to_string_pretty(&saved).ok()).flatten()
}

pub(super) fn write_manifest(dir: &Path) -> std::io::Result<PathBuf> {
    write_manifest_with(dir, &unknown::described_here())
}

/// The manifest and its bindings, with those of controllers this version does not know (`others`: each one's type and binding, [`unknown`]).
fn write_manifest_with(dir: &Path, others: &[(String, String)]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for gone in unknown::written(dir).into_iter().filter(|name| others.iter().all(|(o, _)| o != name)) {
        let _ = std::fs::remove_file(dir.join(format!("bindings_{gone}.json")));
    }
    for (controller, binding) in others {
        std::fs::write(dir.join(format!("bindings_{controller}.json")), binding)?;
    }
    let files = CONTROLLERS;
    for (controller, input, mode) in files {
        std::fs::write(dir.join(format!("bindings_{controller}.json")), bindings(controller, input, mode))?;
    }
    let path = dir.join("actions.json");
    std::fs::write(&path, saved::manifest(dir))?;
    Ok(path)
}

/// One hand's touchpad (position, touch, click, force) and stick (position, touch, click) for the avatar's input.
#[derive(Clone, Copy, Debug)]
struct HandPads {
    touchpad: [ActionHandle; 4],
    stick: [ActionHandle; 3],
}

/// The walk boost's actions.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    pub set: ActionSetHandle,
    pub left: ActionHandle,
    pub right: ActionHandle,
}

/// A submitted overlay can be entirely out of sight. Only a hit in at least one
/// eye can begin a capture. Existing drags still follow their own release rules.
pub(super) fn hit_in_view(steamvr: &vr::Client, head: &vr::Matrix34, point: space::V3) -> bool {
    use vr::compositor::Eye;
    let local = space::apply(&space::inverse(head), point);
    [Eye::Left, Eye::Right].into_iter().any(|eye| {
        let at = space::apply(&space::inverse(&steamvr.eye_to_head(eye)), local);
        in_eye(at, steamvr.projection_raw(eye))
    })
}

fn in_eye([x, y, z]: space::V3, raw: [f32; 4]) -> bool {
    let [left, right, top, bottom] = super::orbit::camera_track::eye_sides(raw);
    z < 0. && (left..=right).contains(&(x / -z)) && (top..=bottom).contains(&(-y / -z))
}

#[derive(Default)]
pub struct Actions {
    menu_buttons: Option<[ActionHandle; 2]>,
    shutter: Option<[ActionHandle; 2]>,
    manifest_set: bool,
    retry_at: Option<Instant>,
    /// Consecutive startup `VRInputError_IPCError` (code 7) attempts before the action manifest is set.
    ipc_grace_attempts: u8,
    tap_ready: bool,
    pub(super) reset_buttons: bool,
    sampler: sampler::Sampler,
    pub walk: Option<Walk>,
    /// The menu's set, its press (`open`) and its taps (`open_two_taps`).
    menu: Option<(ActionSetHandle, ActionHandle, ActionHandle)>,
    taps: Taps,
    /// Each hand's trigger (left, right) and how it was at the last read.
    presses: Option<[ActionHandle; 2]>,
    press_down: [bool; 2],
    /// Each hand's blocked trigger as last read, and since when it could not be read ([`trigger_reading`]).
    trigger_known: std::cell::Cell<[(bool, Option<std::time::Instant>); 2]>,
    /// Each hand's touchpad and stick for the avatar's input (left, right).
    pads: Option<[HandPads; 2]>,
    /// Each hand's laser (its tip's pose) and grip for the floating panel (left, right).
    panel: Option<([ActionHandle; 2], [ActionHandle; 2])>,
    /// VRChat's menu button of each hand, the set that takes the trigger from VRChat, each hand's device and trigger in it.
    orbit: Option<Orbit>,
    /// Each hand's grip pull (left, right).
    grip: Option<[ActionHandle; 2]>,
    /// Hands whose trigger is taken from VRChat from the next read on: the panels' around VRChat's menus, and the pane beside a small 3D
    /// view's (batch 1201 B); and those taken at the last read (what a read now goes through).
    blocked: [bool; 2],
    pane_blocked: [bool; 2],
    /// The held translation screen's (batch 1205): the triggers and grips it takes from VRChat, by the panels' own rules.
    screen_blocked: [bool; 2],
    /// The hands whose trigger the hand player's controls take from VRChat (batch 1214), said anew every turn.
    player_blocked: [bool; 2],
    /// Those the play space's card takes, and whether it said so this turn.
    card_blocked: ([bool; 2], bool),
    /// The triggers and grips the computer's screen takes (batch 1237), and whether it said so this turn.
    desk_blocked: ([bool; 2], [bool; 2], bool),
    // These surfaces can leave the loop entirely. Never let a skipped update renew their override.
    player_reported: bool,
    screen_reported: bool,
    screen_grips: [bool; 2],
    input_snapshot: std::cell::Cell<Option<std::time::Instant>>,
    blocked_since: std::cell::Cell<[Option<std::time::Instant>; 2]>,
    blocked_active: std::cell::Cell<[bool; 2]>,
    /// The set that takes a stick from VRChat, and each hand's stick in it.
    small_view: Option<(ActionSetHandle, [ActionHandle; 2])>,
    /// Hands whose stick is taken from VRChat from the next read on.
    sticks_taken: [bool; 2],
    /// The set that takes a grip from VRChat on the standalone menu, and each hand's grip in it; the hands whose grip it takes from the next read on,
    /// and each one's as last read through it ([`trigger_reading`]).
    hold: Option<(ActionSetHandle, [ActionHandle; 2])>,
    grips_taken: [bool; 2],
    grip_known: std::cell::Cell<[(bool, Option<std::time::Instant>); 2]>,
    sets: Vec<ActionSetHandle>,
    /// Each hand's skeleton, and the buzz of its controller.
    fingers: Option<[(ActionHandle, ActionHandle); 2]>,
    /// The fingertips and the grips a test moves.
    #[cfg(test)]
    pub(in crate::overlay) tips_for_tests: Option<[Option<space::V3>; 2]>,
    #[cfg(test)]
    pub(in crate::overlay) grips_for_tests: [bool; 2],
    /// Each hand's space drag and turn as SteamVR's own page binds them: held.
    space: Option<[[ActionHandle; 2]; 2]>,
    /// The buttons VR settings lets a person choose from ([`SpaceButton::ALL`]'s order), and their set.
    buttons: Option<(ActionSetHandle, [[ActionHandle; 4]; 2])>,
    /// A press is waited for, and taken from VRChat meanwhile: it is no jump and no menu.
    listening: bool,
    /// The manifest could not be loaded: why (said once).
    pub failed: Option<Unavailable>,
    menu_down: bool,
    /// Each hand's controller (left, right), and whether VRChat's Touch laser is the one to point with on it ([`laser_follows_vrchat`]),
    /// as last asked of SteamVR: its controller type is read once per device, not every frame.
    laser_kinds: std::sync::Mutex<[Option<(u32, bool)>; 2]>,
}

/// Why SteamVR's input could not be set up. SteamVR's error stays a code and is put into words where it is drawn
/// ([`Unavailable::text`]), so that a change of language shows in the Walk boost card while the failure stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// An `EVRInputError` of SteamVR.
    Input(String, i32),
    /// Something else said why (a file that could not be written, SteamVR's interface missing), in its own words, after
    /// the step it failed at and what the log may say of it (batch 1214, production 576: "SteamVR actions unavailable: …").
    Said { step: &'static str, cause: String, words: String },
}

impl Unavailable {
    /// [`Unavailable::Said`] for `step`, with `e`'s kind for the log and its words for the person.
    fn said<E: std::fmt::Display>(step: &'static str, cause: String, e: E) -> Self {
        Unavailable::Said { step, cause, words: e.to_string() }
    }
}

/// The kind and code of a SteamVR client error, for the log (never its loading words, which may hold a path).
fn vr_kind(e: &vr::Error) -> String {
    match e {
        vr::Error::NotInstalled => "not installed".into(), // i18n: not shown (the log)
        vr::Error::Init(code) => format!("init error {code}"), // i18n: not shown (the log)
        vr::Error::Interface(name, code) => format!("no {name} ({code})"), // i18n: not shown (the log)
        vr::Error::Load(_) => "not loaded".into(), // i18n: not shown (the log)
    }
}

/// What the log says of it: SteamVR's code, or the step and the kind of what failed; never words made while running.
impl orbiters_core::app_log::Plain for Unavailable {
    fn plain(&self) -> String {
        match self {
            Unavailable::Input(step, code) => format!("{step}: SteamVR input error {code}"), // i18n: not shown (the log)
            Unavailable::Said { step, cause, .. } if cause.is_empty() => step.to_string(),
            Unavailable::Said { step, cause, .. } => format!("{step}: {cause}"),
        }
    }
}

impl Unavailable {
    /// What a person reads, in the language now.
    pub fn text(&self) -> String {
        match self {
            Unavailable::Input(_, code) => tr!("SteamVR input error {code}", code = code),
            Unavailable::Said { words, .. } => words.clone(),
        }
    }
}

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

/// The panels around VRChat's menus' actions.
#[derive(Clone, Copy, Debug)]
struct Orbit {
    block: ActionSetHandle,
    hands: [orbiters_openvr::input::InputSourceHandle; 2],
    triggers: [ActionHandle; 2],
    pulls: [ActionHandle; 2],
}

impl Actions {
    /// No SteamVR actions, as when SteamVR refuses them: what a live test of the panels gives the loop, so that it writes no action manifest and leaves
    /// SteamVR's saved bindings alone.
    #[cfg(test)]
    pub(crate) fn unavailable_for_tests() -> Self {
        Self::default()
    }

    /// Two taps are being timed ([`Taps::timing`]).
    pub fn timing_taps(&self, now: Instant) -> bool {
        self.taps.timing(now)
    }

    /// The menu-input thread reads at the quiet pace (`overlay::quiet`), or (`None`) at the usual one: whether it runs
    /// (without it, nothing would wake a quiet loop).
    pub(crate) fn set_quiet(&self, quiet: Option<SamplerQuiet>) -> bool {
        self.sampler.set_quiet(quiet)
    }

    /// A button of ours is held: a menu button, `open`, or a trigger as the last read had it.
    pub fn held(&self) -> bool {
        self.sampler.held() || self.press_down.contains(&true)
    }

    /// Reads every set for this frame (before reading any action).
    pub fn update(&mut self, steamvr: &vr::Client) -> bool {
        if self.sets.is_empty() { return false; }
        let input = match steamvr.input() {
            Ok(input) => input,
            Err(e) => return self.lost(Unavailable::said("IVRInput", vr_kind(&e), e)),
        };
        // Every turn of the overlay's loop (some ninety a second): on the stack, as SteamVR's own copy of them is.
        let mut active = [ActiveSet::default(); MOST_SETS];
        let mut count = 0;
        let buttons = self.buttons.map(|(set, _)| set);
        let own = self.sets.iter().filter(|&&set| !(self.listening && self.orbit.is_some() && Some(set) == buttons)).map(|&set| ActiveSet { set, ..Default::default() });
        let heard = self.orbit.zip(buttons).into_iter().flat_map(|(orbit, set)| blocked_sets(set, orbit.hands, [self.listening; 2]));
        let taken = self.trigger_requests();
        let grips_taken: [bool; 2] = std::array::from_fn(|h| self.grips_taken[h] || self.screen_grips[h] || self.desk_blocked.1[h]);
        let blocking = self.orbit.into_iter().flat_map(|orbit| blocked_sets(orbit.block, orbit.hands, taken));
        let sticks = self.orbit.zip(self.small_view).into_iter().flat_map(|(orbit, (set, _))| blocked_sets(set, orbit.hands, self.sticks_taken));
        let grips = self.orbit.zip(self.hold).into_iter().flat_map(|(orbit, (set, _))| blocked_sets(set, orbit.hands, grips_taken));
        for (slot, set) in active.iter_mut().zip(own.chain(blocking).chain(sticks).chain(grips).chain(heard)) {
            *slot = set;
            count += 1;
        }
        // The snapshot is frozen at UpdateActionState. Anchor an edge at the earliest
        // possible snapshot instant so wall time spent processing the frame cannot age it forward.
        let active_hands = if self.orbit.is_some() { taken } else { [false; 2] };
        let snapshot = match self.sampler.update(&input, self.keys(), &active[..count], active_hands, self.sticks_taken) {
            Ok(at) => at,
            Err((op, code)) => return self.lost(Unavailable::Input(op.into(), code)),
        };
        self.input_snapshot.set(Some(snapshot));
        let active = active_hands;
        let since = self.blocked_since.get();
        let now = std::time::Instant::now();
        self.blocked_since.set(std::array::from_fn(|h| active[h].then(|| since[h].unwrap_or(now))));
        self.blocked_active.set(active);
        true
    }

    /// Observe the start of a shutter pull without taking the trigger from VRChat.
    pub fn shutter_pulls(&self, steamvr: &vr::Client) -> [Option<f32>; 2] {
        let (Some(shutter), Ok(input)) = (self.shutter, steamvr.input()) else { return [None; 2] };
        std::array::from_fn(|h| {
            if self.blocked_active.get()[h] { return None; }
            let data = input.analog(shutter[h]).ok()?;
            (data.active && data.x.is_finite()).then_some(data.x)
        })
    }

    /// The existing high-priority trigger binding publishes both click and analog pull.
    pub fn camera_trigger_pulls(&self, steamvr: &vr::Client) -> [Option<f32>; 2] {
        let (Some(orbit), Ok(input)) = (self.orbit, steamvr.input()) else { return [None; 2] };
        std::array::from_fn(|h| {
            if !self.blocked_active.get()[h] { return None; }
            let data = input.analog(orbit.pulls[h]).ok()?;
            (data.active && data.x.is_finite()).then_some(data.x)
        })
    }

    /// Fresh level and the instant the current continuous override was acknowledged.
    /// A reported change after that instant can prove a down on the first blocking update.
    pub fn camera_trigger_samples(&self, _steamvr: &vr::Client) -> [Option<super::orbit::block::TriggerSample>; 2] {
        use super::orbit::block::TriggerSample;
        let frame = self.sampler.frame.get();
        let since = self.blocked_since.get();
        std::array::from_fn(|h| {
            let since = since[h];
            let data = frame.triggers[h].filter(|d| d.active)?;
            let changed_after_block = since.is_some_and(|start| data.changed && data.update_time.is_finite() && data.update_time < 0.
                && self.input_snapshot.get().is_some_and(|snapshot| -(data.update_time as f64) < snapshot.saturating_duration_since(start).as_secs_f64()));
            Some(TriggerSample { down: data.state, since, changed_after_block })
        })
    }

    /// Which hands' triggers VRChat does not get from the next read on (`overlay::orbit::block`). Said anew at each read: it ends by not being said.
    pub fn set_block(&mut self, blocked: [bool; 2]) {
        self.blocked = blocked;
    }

    /// Which hands' triggers the pane beside a small 3D view takes from VRChat from the next read on (batch 1201 B), beside the panels'
    /// ([`Actions::set_block`]). Said anew every turn, as that.
    pub fn set_pane_block(&mut self, blocked: [bool; 2]) {
        self.pane_blocked = blocked;
    }

    /// Which hands' triggers and grips the held translation screen takes from VRChat from the next read on (batch 1205), beside the panels' and
    /// the standalone menu's. Said anew every turn, as those.
    pub fn set_screen_block(&mut self, triggers: [bool; 2], grips: [bool; 2]) {
        self.screen_reported = true;
        self.screen_blocked = triggers;
        self.screen_grips = if self.hold.is_some() { grips } else { [false; 2] };
    }

    /// Which hands' triggers the hand player's controls take from VRChat from the next read on (batch 1214): a laser on them.
    pub fn set_player_block(&mut self, blocked: [bool; 2]) {
        self.player_reported = true;
        self.player_blocked = blocked;
    }

    /// The same for the play space's card (batch 1235).
    pub fn set_card_block(&mut self, blocked: [bool; 2]) {
        self.card_blocked = (blocked, true);
    }

    /// Which hands' triggers and grips the computer's screen takes from VRChat from the next read on (batch 1237). Said anew every turn.
    pub fn set_desk_block(&mut self, triggers: [bool; 2], grips: [bool; 2]) {
        self.desk_blocked = (triggers, if self.hold.is_some() { grips } else { [false; 2] }, true);
    }

    /// What [`Actions::set_desk_block`] has of each hand now: what a read of its trigger and grip goes through.
    pub fn desk_block(&self) -> ([bool; 2], [bool; 2]) {
        (self.desk_blocked.0, self.desk_blocked.1)
    }

    /// A stick can be taken from VRChat ([`Actions::set_sticks_taken`]).
    pub fn takes_sticks(&self) -> bool {
        self.orbit.is_some() && self.small_view.is_some()
    }

    pub fn player_hidden(&mut self, reason: &str) {
        if self.player_blocked.contains(&true) {
            super::vr_log::line(&format!("trigger release: {reason}, player hands {:?}", self.player_blocked)); // i18n: not shown (diagnostics)
        }
        self.set_player_block([false; 2]);
    }

    fn trigger_requests(&self) -> [bool; 2] {
        std::array::from_fn(|h| self.blocked[h] || self.pane_blocked[h] || self.screen_blocked[h] || self.player_blocked[h] || self.card_blocked.0[h] || self.desk_blocked.0[h])
    }

    /// Called after all potential owners, before waiting for another frame. Each owner gives up
    /// only its own hands. A different visible surface may still own the same trigger.
    fn check_visibility(&mut self, scene: bool, panels: bool) {
        if !scene || !self.player_reported {
            self.player_hidden(if scene { "player controls no longer drawing" } else { "dashboard or scene change" }); // i18n: not shown (diagnostics)
        }
        self.player_reported = false;
        self.card_blocked = (if scene && self.card_blocked.1 { self.card_blocked.0 } else { [false; 2] }, false);
        if !scene || !self.desk_blocked.2 {
            self.desk_blocked = Default::default();
        }
        self.desk_blocked.2 = false;
        if !scene || !self.screen_reported {
            if self.screen_blocked.contains(&true) || self.screen_grips.contains(&true) {
                super::vr_log::line(&format!("trigger release: translation screen not visible, hands {:?}", self.screen_blocked)); // i18n: not shown (diagnostics)
            }
            self.screen_blocked = [false; 2];
            self.screen_grips = [false; 2];
        }
        self.screen_reported = false;
        if !scene || !panels {
            if self.blocked.contains(&true) || self.grips_taken.contains(&true) {
                super::vr_log::line(&format!("trigger release: panels not visible, hands {:?}", self.blocked)); // i18n: not shown (diagnostics)
            }
            self.blocked = [false; 2];
            self.grips_taken = [false; 2];
        }
        if !scene {
            self.pane_blocked = [false; 2];
            self.sticks_taken = [false; 2];
        }
    }

    pub fn finish_frame(&mut self, steamvr: &vr::Client, scene: bool, panels: bool) {
        self.check_visibility(scene, panels);
        let wanted = self.trigger_requests();
        if (0..2).any(|h| self.blocked_active()[h] && !wanted[h]) && !self.update(steamvr) {
            super::vr_log::line("trigger release: SteamVR rejected the update, retrying next turn"); // i18n: not shown (diagnostics)
        }
    }

    /// The hands whose trigger was taken from VRChat at the last read, whoever took it: a read of the trigger now goes through those
    /// ([`Actions::orbit_triggers`]).
    pub fn blocked_active(&self) -> [bool; 2] {
        self.blocked_active.get()
    }

    /// Which hands' grips VRChat does not get from the next read on: on the standalone menu (`overlay::orbit::standalone`). Said anew every turn, as
    /// [`Actions::set_block`].
    pub fn set_grip_block(&mut self, taken: [bool; 2]) {
        self.grips_taken = if self.orbit.is_some() && self.hold.is_some() { taken } else { [false; 2] };
    }

    /// Each hand's grip held (left, right). A hand whose grip is taken from VRChat (`taken`, as told before this read) reads it from the set that takes it
    /// (it takes it from this application's lower sets too); a read that failed keeps the last state a moment, as a blocked trigger's.
    pub fn orbit_grips(&self, steamvr: &vr::Client, taken: [bool; 2]) -> [bool; 2] {
        let free = self.grabs(steamvr);
        let (Some((_, grips)), Ok(input)) = (self.hold, steamvr.input()) else { return free };
        let mut known = self.grip_known.get();
        let now = std::time::Instant::now();
        let out = std::array::from_fn(|hand| {
            if !taken[hand] {
                return free[hand];
            }
            let read = input.digital(grips[hand]).ok().filter(|d| d.active).map(|d| d.state);
            trigger_reading(read, &mut known[hand], now)
        });
        self.grip_known.set(known);
        out
    }

    /// Which hands' sticks VRChat does not get from the next read on ([`StickTake`]). Said anew at each read, as [`Actions::set_block`].
    pub fn set_sticks_taken(&mut self, taken: [bool; 2]) {
        self.sticks_taken = if self.orbit.is_some() && self.small_view.is_some() { taken } else { [false; 2] };
    }

    /// The hands whose stick is taken from VRChat now.
    pub fn sticks_taken(&self) -> [bool; 2] {
        self.sticks_taken
    }

    pub(crate) fn menu_reads(&self) -> MenuReads {
        self.sampler.menu_reads()
    }

    /// VRChat's menu button of each hand: held, and SteamVR's time of its last change relative to now (seconds, negative: before).
    pub fn orbit_menu_buttons(&self, steamvr: &vr::Client) -> [(bool, f32); 2] {
        let (Some(menu), Ok(input)) = (self.menu_buttons, steamvr.input()) else { return [(false, 0.0); 2] };
        menu.map(|action| input.digital(action).ok().filter(|d| d.active).map_or((false, 0.0), |d| (d.state, d.update_time)))
    }

    /// Each hand's trigger held. A hand blocked reads it from the set that takes it (it takes it from this application's lower sets too).
    pub fn orbit_triggers(&self, _steamvr: &vr::Client, blocked: [bool; 2]) -> [bool; 2] {
        let frame = self.sampler.frame.get();
        let mut known = self.trigger_known.get();
        let now = std::time::Instant::now();
        let out = std::array::from_fn(|hand| {
            if !blocked[hand] {
                return self.press_down[hand];
            }
            // A read that failed, or an action not active this frame, says nothing: not a let-go (verify2: a held slider was saved
            // at a tracking blink, and the next good read looked like a new press).
            let read = frame.triggers[hand].filter(|d| d.active).map(|d| d.state);
            trigger_reading(read, &mut known[hand], now)
        });
        self.trigger_known.set(known);
        out
    }

    /// What opens N4N0's menu was done since the last read: `open` pressed (its rising edge; `changed` also catches a
    /// press that went up and down again between two reads), or two quick taps on what `open_two_taps` is bound to.
    pub fn menu_pressed(&mut self, steamvr: &vr::Client) -> bool {
        let Some((_, open, tap)) = self.menu else { return false };
        let tap_handle = tap;
        let Ok(input) = steamvr.input() else { return false };
        let tap = input.digital(tap).ok().filter(|d| d.active);
        let gap = self.taps.tapped.or(self.taps.off.map(|o| o.0));
        let tapped = match tap {
            Some(data) => {
                self.tap_ready |= !data.state;
                self.tap_ready && self.taps.step(data.state, Instant::now(), self.sampler.menu_button_changed())
            }
            None => {
                self.tap_ready = false;
                self.taps = Taps::default();
                false
            }
        };
        let data = self.sampler.frame.get().open.unwrap_or_default();
        let down = data.active && data.state;
        let pressed = down && (!self.menu_down || data.changed);
        if pressed || tapped {
            let action = if pressed { open } else { tap_handle };
            let hands = self.orbit.map(|o| o.hands.map(|h| input.digital_for(action, h).is_ok_and(|d| d.active && d.state)));
            crate::mismatch::menu_event(&format!(
                "menu binding open {pressed} prior {} changed {} tap {tapped} gap_ms {:?} down(L,R) {hands:?} age_s {:.3}", // i18n: not shown (diagnostics)
                self.menu_down, data.changed, gap.map(|t| t.elapsed().as_millis()), if pressed { data.update_time } else { tap.unwrap_or_default().update_time }
            ));
        }
        self.menu_down = down;
        pressed || tapped
    }

    /// Each hand's touchpad and stick as this frame's read says (contracts `Docs/n4n0-input.md`): nothing when an action
    /// could not be read. A position is 0 while untouched; a touchpad without a force sensor presses with 1 while
    /// clicked; a stick without a touch sensor counts as touched off centre or clicked.
    pub fn pads(&self, steamvr: &vr::Client) -> Option<Pads> {
        let (actions, input) = (self.pads?, steamvr.input().ok()?);
        let mut pads = Pads::default();
        for (hand, a) in actions.iter().enumerate() {
            let analog = |h: ActionHandle| input.analog(h).ok().filter(|d| d.active);
            let digital = |h: ActionHandle| input.digital(h).ok().map(|d| d.active && d.state);
            let position = analog(a.touchpad[0]);
            let (touch, click) = (digital(a.touchpad[1])?, digital(a.touchpad[2])?);
            let force = input.analog(a.touchpad[3]).ok()?;
            pads.touchpads[hand] = pad(position.map(|d| (d.x, d.y)), touch, click, force.active.then_some(force.x), false);
            // A stick taken from VRChat is taken from this application's lower sets too: it is read from the set that took it.
            let taken = self.sticks_taken[hand].then_some(self.small_view).flatten().and_then(|(_, sticks)| analog(sticks[hand]));
            let position = taken.or_else(|| analog(a.stick[0]));
            let (touch, click) = (digital(a.stick[1])?, digital(a.stick[2])?);
            pads.sticks[hand] = pad(position.map(|d| (d.x, d.y)), touch, click, None, true);
        }
        Some(pads)
    }

    /// The sticks alone, as [`Actions::pads`] reads them (two actions asked of SteamVR, not fourteen): what the menus, the 3D
    /// view, the hand screen and live translation read of the pads. The touchpads lie at rest, the sticks' sensors unread
    /// (a stick off centre counts as touched).
    pub fn sticks(&self, steamvr: &vr::Client) -> Option<Pads> {
        let (actions, input) = (self.pads?, steamvr.input().ok()?);
        let mut pads = Pads::default();
        for (hand, a) in actions.iter().enumerate() {
            let analog = |h: ActionHandle| input.analog(h).ok().filter(|d| d.active);
            let taken = self.sticks_taken[hand].then_some(self.small_view).flatten().and_then(|(_, sticks)| analog(sticks[hand]));
            let position = taken.or_else(|| analog(a.stick[0]));
            pads.sticks[hand] = pad(position.map(|d| (d.x, d.y)), false, false, None, true);
        }
        Some(pads)
    }

    /// Each hand's trigger that changed since the last read (left, right): `Some(down)`.
    pub fn presses(&mut self, _steamvr: &vr::Client) -> [Option<bool>; 2] {
        let mut changed = [None; 2];
        for (hand, data) in self.sampler.frame.get().triggers.into_iter().enumerate() {
            let Some(data) = data else { continue };
            let down = !self.blocked_active()[hand] && data.active && data.state;
            if down != self.press_down[hand] {
                self.press_down[hand] = down;
                changed[hand] = Some(down);
            }
        }
        changed
    }

    /// Each hand's trigger held (left, right), as [`Actions::presses`] last read it.
    pub fn triggers(&self) -> [bool; 2] {
        self.press_down
    }

    /// Each hand's laser (left, right) in the standing play space, its −Z the way it points, as SteamVR predicts it `seconds` from now.
    /// `None` for a hand whose tip is not bound or not tracked.
    ///
    /// On Touch controllers it is VRChat's own laser ([`space::vrchat_touch_laser`] from the controller's pose), so that ours lands where
    /// VRChat's does (Enzo, 2026-11-16, picture D: our laser ended 4-5 cm left of and above VRChat's, on our "3D of people" beside VRChat's
    /// close X). On other controllers VRChat's laser was not measured: the tip SteamVR gives (`/pose/tip`) stays.
    pub fn lasers(&self, steamvr: &vr::Client, seconds: f32) -> [Option<vr::Matrix34>; 2] {
        let (Some((lasers, _)), Ok(input)) = (self.panel, steamvr.input()) else { return [None; 2] };
        let mut devices: Option<Box<[vr::Pose; vr::MAX_DEVICES]>> = None;
        let roles = [vr::ControllerRole::LeftHand, vr::ControllerRole::RightHand];
        let mut out = [None; 2];
        for hand in 0..2 {
            let Ok(data) = input.pose(lasers[hand], vr::Universe::Standing, seconds) else { continue };
            if !(data.active && data.pose.pose_is_valid) {
                continue;
            }
            let tip = data.pose.device_to_absolute;
            let raw = steamvr.controller_index(roles[hand]).filter(|&d| (d as usize) < vr::MAX_DEVICES && self.follows_vrchat(steamvr, hand, d)).and_then(|d| {
                let poses = devices.get_or_insert_with(|| {
                    let mut poses = Box::new([vr::Pose::default(); vr::MAX_DEVICES]);
                    steamvr.predicted_poses(vr::Universe::Standing, seconds, &mut poses);
                    poses
                });
                let pose = poses[d as usize];
                pose.pose_is_valid.then_some(pose.device_to_absolute)
            });
            out[hand] = Some(raw.map_or(tip, |raw| space::vrchat_touch_laser(&raw)));
        }
        out
    }

    /// Where the tip of each hand's index finger is in the standing play space, as SteamVR predicts it `seconds` from now: by the hand's skeleton, as its
    /// driver has it on the controller or sees it bare; where there is none, a little before the controller's tip (`lasers`), where a finger laid along it ends.
    pub fn index_tips(&self, steamvr: &vr::Client, seconds: f32, lasers: [Option<vr::Matrix34>; 2]) -> [Option<space::V3>; 2] {
        #[cfg(test)]
        if let Some(tips) = self.tips_for_tests {
            return tips;
        }
        const BEFORE_THE_TIP_M: f32 = 0.02;
        let input = steamvr.input().ok();
        std::array::from_fn(|hand| {
            let seen = self.fingers.zip(input.as_ref()).and_then(|(fingers, input)| input.index_tip(fingers[hand].0, vr::Universe::Standing, seconds));
            seen.or_else(|| lasers[hand].map(|tip| space::apply(&tip, [0.0, 0.0, -BEFORE_THE_TIP_M])))
        })
    }

    /// One short pulse in that hand: a finger touched something.
    pub fn pulse(&self, steamvr: &vr::Client, hand: usize) {
        if let (Some(fingers), Ok(input)) = (self.fingers, steamvr.input()) {
            let _ = input.buzz(fingers[hand].1, 0.02, 160.0, 0.55);
        }
    }

    /// Whether this hand's controller (`device`) points with VRChat's Touch laser, read once per device.
    pub(crate) fn follows_vrchat(&self, steamvr: &vr::Client, hand: usize, device: u32) -> bool {
        let mut kinds = self.laser_kinds.locked();
        match kinds[hand] {
            Some((known, follows)) if known == device => follows,
            _ => {
                let kind = steamvr.string_property(device, vr::prop::CONTROLLER_TYPE);
                let follows = laser_follows_vrchat(kind.as_deref());
                kinds[hand] = Some((device, follows));
                follows
            }
        }
    }

    /// Missing/inactive action data is unknown, distinct from a released grip.
    pub fn grab_states(&self,steamvr:&vr::Client) -> [Option<bool>;2] {
        let (Some((_,grabs)),Ok(input))=(self.panel,steamvr.input()) else{return [None;2];};
        grabs.map(|action|input.digital(action).ok().filter(|d|d.active).map(|d|d.state))
    }

    /// When each hand's grab click last changed, in seconds from now (SteamVR's `fUpdateTime`, at or below zero), where it changed since the
    /// last read: a take dated by the press, not by our poll (batch 1227 B).
    pub fn grab_changed_s(&self, steamvr: &vr::Client) -> [Option<f32>; 2] {
        let (Some((_, grabs)), Ok(input)) = (self.panel, steamvr.input()) else { return [None; 2] };
        grabs.map(|action| input.digital(action).ok().filter(|d| d.active && d.changed && d.update_time.is_finite() && d.update_time <= 0.0).map(|d| d.update_time))
    }

    /// How far each hand's grip is pulled, 0 to 1 (left, right): `None` where SteamVR gives no pull (unbound, a grip with only a click).
    pub fn grip_pulls(&self, steamvr: &vr::Client) -> [Option<f32>; 2] {
        let (Some(grip), Ok(input)) = (self.grip, steamvr.input()) else { return [None; 2] };
        grip.map(|action| input.analog(action).ok().filter(|d| d.active).map(|d| d.x))
    }

    /// The space drag's buttons of each hand (`overlay::space_drag`): as VR settings has them, or as SteamVR's page does.
    pub fn space(&self, steamvr: &vr::Client, chosen: Option<super::space_drag::Chosen>) -> [super::space_drag::Buttons; 2] {
        let own = self.sampler.space(chosen.filter(|_| self.buttons.is_some()));
        let (Some(_), Some(space), Ok(input)) = (chosen, self.space, steamvr.input()) else { return own };
        std::array::from_fn(|h| {
            let [drag, turn] = space[h].map(|action| input.digital(action).is_ok_and(|d| d.active && d.state));
            super::space_drag::Buttons { drag: own[h].drag || drag, turn: own[h].turn || turn }
        })
    }

    /// Waits for a press of one of the buttons to choose from, or stops waiting: the press, once there is one.
    pub fn listen(&mut self, on: bool) -> Option<SpacePress> {
        self.listening = on && self.buttons.is_some();
        self.sampler.listen(self.listening)
    }

    /// Each hand's grip held (left, right).
    pub fn grabs(&self, steamvr: &vr::Client) -> [bool; 2] {
        #[cfg(test)]
        if self.grips_for_tests != [false; 2] {
            return self.grips_for_tests;
        }
        let (Some((_, grabs)), Ok(input)) = (self.panel, steamvr.input()) else { return [false; 2] };
        grabs.map(|action| input.digital(action).is_ok_and(|d| d.active && d.state))
    }
}

/// How long a trigger that cannot be read keeps its last state before it counts as let go (a read lost for good must not hold
/// VRChat's trigger blocked).
const TRIGGER_UNKNOWN_HOLDS: std::time::Duration = std::time::Duration::from_millis(250);

/// A blocked trigger now from this read (`None`: unknown) and the last known state, kept in `last`.
pub(crate) fn trigger_reading(read: Option<bool>, last: &mut (bool, Option<std::time::Instant>), now: std::time::Instant) -> bool {
    match read {
        Some(state) => {
            *last = (state, None);
            state
        }
        None => {
            let since = *last.1.get_or_insert(now);
            last.0 && now.saturating_duration_since(since) < TRIGGER_UNKNOWN_HOLDS
        }
    }
}

/// Whether a controller of this SteamVR type points with VRChat's laser as measured on Touch controllers ([`space::VRCHAT_TOUCH_LASER_DOWN_DEG`]).
/// Measured: `oculus_touch` (the type Quest, Quest Pro and Rift controllers have in SteamVR, through Virtual Desktop, Steam Link or Oculus
/// Link alike). Not measured, so they keep SteamVR's tip: Index (`knuckles`), Vive wands (`vive_controller`), WMR, Cosmos, Focus 3 and the rest.
pub fn laser_follows_vrchat(controller_type: Option<&str>) -> bool {
    controller_type == Some("oculus_touch")
}

/// The set that takes a trigger from VRChat, for each hand blocked and that hand only: the other keeps its trigger.
fn blocked_sets(set: ActionSetHandle, hands: [orbiters_openvr::input::InputSourceHandle; 2], blocked: [bool; 2]) -> impl Iterator<Item = ActiveSet> {
    (0..2).filter(move |&hand| blocked[hand]).map(move |hand| ActiveSet { set, device: hands[hand], priority: OVERLAY_GLOBAL_PRIORITY_MIN + 1 })
}

/// The sets made active in a turn at most: those of [`Actions`], the one that takes a trigger from VRChat for
/// each hand, and the one that takes a stick from it for each hand.
const MOST_SETS: usize = 18;

/// Which hands' sticks are taken from VRChat, while a stick moves in a 3D capture or flips captures (Enzo, 2026-11-15: moving in the small capture "doesn't work
/// at all" on his Touch controllers, whose sticks also walk and turn in VRChat). The same means and rules as a trigger's ([`super::orbit::block`]):
/// - taken only while the hand wants it (its laser on the capture or its panel, or the capture held) and its stick at rest when that begins: a push already under way
///   stays VRChat's until the thumb lets go, so VRChat never sees half of one;
/// - kept while the stick is pushed, wherever the laser went: VRChat must not get the end of a push;
/// - free at once with the stick at rest and nothing wanting it, and when nothing shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StickTake {
    taken: [bool; 2],
}

/// How far from its middle a stick is pushed before it counts as pushed (a thumb resting on it reads a little).
pub const STICK_PUSHED: f32 = 0.2;

impl StickTake {
    /// A turn: each hand wants its stick, and how far it is pushed (0 to 1). Returns which hands' sticks VRChat must not get from now on.
    pub fn step(&mut self, wants: [bool; 2], pushed: [f32; 2], shown: bool) -> [bool; 2] {
        for hand in 0..2 {
            let off = pushed[hand] >= STICK_PUSHED;
            self.taken[hand] = shown && if self.taken[hand] { wants[hand] || off } else { wants[hand] && !off };
        }
        self.taken
    }

    pub fn taken(&self) -> [bool; 2] {
        self.taken
    }
}

/// Two quick taps on a touch sensor (a thumbrest, a trackpad touched without pressing it): what opens N4N0's menu for
/// those who bind it so in SteamVR (the default until batch 1235, [`OLD_OPENERS`] says why no more). A tap is a touch from [`TAP_SHORTEST`] to [`TAP_LONGEST`] long; the second must start within
/// [`TAP_GAP`] of the first's end, and opens the menu as it starts. A thumb resting on the sensor (a longer touch)
/// is no tap, and a sensor flickering at the edge of a touch (off for less than [`TAP_FLICKER`]) is one touch.
///
/// The sensor sits beside VRChat's menu button (a Touch thumbrest by Y, an Index trackpad under B): a thumb going to that button and back
/// touches it in passing. Two such touches are no taps when the menu button went down or up from [`MENU_BUTTON_NEAR`] before the first
/// began (batch 1228, a user: holding the button for VRChat's wheel, then pressing it again to leave the wheel, opened N4N0's menu).
#[derive(Clone, Copy, Debug, Default)]
pub struct Taps {
    /// The touch under way, since when.
    touch: Option<Instant>,
    /// The touch just let go (when, and what it lasted): a tap once it stays off past a flicker.
    off: Option<(Instant, Duration)>,
    /// When the last tap ended (the first of two).
    tapped: Option<Instant>,
    /// When that tap began.
    tap_began: Option<Instant>,
    /// The touch under way opened the menu: its end is no tap.
    fired: bool,
}

pub const TAP_SHORTEST: Duration = Duration::from_millis(25);
pub const TAP_LONGEST: Duration = Duration::from_millis(350);
pub const TAP_GAP: Duration = Duration::from_millis(400);
pub const TAP_FLICKER: Duration = Duration::from_millis(40);
/// From a press or a release of VRChat's menu button to a touch of the sensor beside it: a thumb's way between the two, and a margin.
pub const MENU_BUTTON_NEAR: Duration = Duration::from_millis(500);

impl Taps {
    /// A touch or the gap after one is being timed: the sensor is read at every short turn meanwhile.
    pub fn timing(&self, now: Instant) -> bool {
        self.touch.is_some() || self.off.is_some() || self.tapped.is_some_and(|t| now.duration_since(t) <= TAP_GAP)
    }

    /// The sensor `touched` at `now` (read once a turn), VRChat's menu button last pressed or let go at `menu_button` (either hand); true as the
    /// second tap starts.
    pub fn step(&mut self, touched: bool, now: Instant, menu_button: Option<Instant>) -> bool {
        if let Some((off, lasted)) = self.off {
            if now.duration_since(off) < TAP_FLICKER {
                if touched {
                    // Back after a flicker: the same touch goes on.
                    self.off = None;
                    self.touch = Some(off.checked_sub(lasted).unwrap_or(off));
                }
                return false;
            }
            self.off = None;
            self.tapped = (TAP_SHORTEST..=TAP_LONGEST).contains(&lasted).then_some(off);
            self.tap_began = self.tapped.map(|_| off.checked_sub(lasted).unwrap_or(off));
        }
        match (touched, self.touch) {
            (true, None) => {
                self.touch = Some(now);
                // The second tap, within the gap after a first one, with the menu button left alone meanwhile (the thumb was not on its way to it).
                let began = self.tap_began.take();
                let button_quiet = menu_button.is_none_or(|pressed| began.is_none_or(|b| pressed + MENU_BUTTON_NEAR < b));
                self.fired = self.tapped.take().is_some_and(|t| now.duration_since(t) <= TAP_GAP) && button_quiet;
                self.fired
            }
            (false, Some(since)) => {
                self.touch = None;
                if !std::mem::take(&mut self.fired) {
                    self.off = Some((now, now.duration_since(since)));
                }
                false
            }
            _ => false,
        }
    }
}

/// A touchpad or stick from its actions: `position` when bound, `force` when a force sensor is; a stick (`stick`)
/// without a touch sensor counts as touched off centre.
fn pad(position: Option<(f32, f32)>, touch: bool, click: bool, force: Option<f32>, stick: bool) -> Pad {
    use orbiters_contracts::n4n0::input::STICK_TOUCHED;
    let (x, y) = position.unwrap_or_default();
    let (x, y) = (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0));
    let touch = touch || click || (stick && x.hypot(y) >= STICK_TOUCHED);
    // A touchpad untouched lies at its centre (SteamVR keeps the last position of some).
    let (x, y) = if touch || stick { (x, y) } else { (0.0, 0.0) };
    let force = if stick { 0.0 } else { force.map_or(if click { 1.0 } else { 0.0 }, |f| f.clamp(0.0, 1.0)) };
    Pad { x, y, touch, click, force }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_laser_on_a_panel_outside_the_view_does_not_take_a_trigger() {
        // Unequal up/down limits, like the measured Touch headset.
        let eye = [-1.0, 1.1, -1.376, 0.9];
        assert!(super::in_eye([0., 0., -0.5], eye));
        assert!(super::in_eye([0., -0.60, -0.5], eye));
        assert!(!super::in_eye([0., 0.60, -0.5], eye));
        assert!(!super::in_eye([0.60, 0., -0.5], eye));
        assert!(!super::in_eye([0., 0., 0.5], eye));
    }

    #[test]
    fn closing_hand_player_returns_right_trigger_even_without_another_player_turn() {
        let mut a = super::Actions::unavailable_for_tests();
        a.set_player_block([false, true]);
        a.check_visibility(true, false);
        assert_eq!(a.trigger_requests(), [false, true], "visible player works without a menu");
        a.set_player_block([false, true]);
        a.player_hidden("hand player closed");
        assert_eq!(a.trigger_requests(), [false; 2], "Close is itself pressed on the bar");
        a.set_player_block([false, true]);
        a.set_screen_block([true, false], [false; 2]);
        a.check_visibility(true, false);
        a.set_screen_block([true, false], [false; 2]);
        a.check_visibility(true, false);
        assert_eq!(a.trigger_requests(), [true, false], "a vanished player cannot steal the other hand");
        a.set_block([false, true]);
        a.check_visibility(true, false);
        assert_eq!(a.trigger_requests(), [false; 2], "no panel or screen visible, even after a missing up");
        a.set_pane_block([true; 2]);
        a.set_player_block([true; 2]);
        a.check_visibility(false, true);
        assert_eq!(a.trigger_requests(), [false; 2], "the dashboard takes precedence");
        // The computer's screen (batch 1237): said each turn, or its hands are VRChat's again.
        a.set_desk_block([false, true], [false; 2]);
        a.check_visibility(true, false);
        assert_eq!((a.trigger_requests(), a.desk_block().0), ([false, true], [false, true]));
        a.check_visibility(true, false);
        assert_eq!(a.trigger_requests(), [false; 2]);
        a.set_desk_block([true; 2], [false; 2]);
        a.check_visibility(false, true);
        assert_eq!((a.trigger_requests(), a.desk_block().0), ([false; 2], [false; 2]), "nor in the dashboard");
    }

    /// verify2 (OVERLAY-25): a held trigger that cannot be read for a moment stays held (no let-go, no new press after it), and counts
    /// as let go only when it stays unreadable.
    #[test]
    fn an_unreadable_trigger_is_not_a_let_go() {
        use std::time::{Duration, Instant};
        let t = Instant::now();
        let mut last = (false, None);
        assert!(super::trigger_reading(Some(true), &mut last, t));
        assert!(super::trigger_reading(None, &mut last, t + Duration::from_millis(10)), "a blink: still held");
        assert!(super::trigger_reading(None, &mut last, t + Duration::from_millis(200)));
        assert!(super::trigger_reading(Some(true), &mut last, t + Duration::from_millis(220)), "back: the same press, no new edge");
        assert!(super::trigger_reading(None, &mut last, t + Duration::from_millis(300)));
        assert!(!super::trigger_reading(None, &mut last, t + Duration::from_millis(560)), "unreadable for good: let go");
        let mut up = (false, None);
        assert!(!super::trigger_reading(None, &mut up, t), "unknown while up stays up");
    }

    use super::*;

    #[test]
    fn a_steamvr_input_error_is_put_into_the_language_it_is_drawn_in() {
        use orbiters_i18n::{in_language, Language};
        let failed = Unavailable::Input("SetActionManifestPath".into(), 5);
        assert_eq!(failed.text(), "SteamVR input error 5");
        assert_eq!(in_language(Language::Fr, || failed.text()), "erreur d’entrée SteamVR 5");
        assert_eq!(in_language(Language::Ja, || failed.to_string()), "SteamVRの入力エラー 5");
        // What something else said is its own words.
        let full = Unavailable::said("writing the action manifest", "StorageFull (os 112)".into(), "disk full");
        assert_eq!(in_language(Language::Es, || full.text()), "disk full");
    }

    /// Production 576: "SteamVR actions unavailable: …" said nothing. The log has SteamVR's code, or the step and its kind.
    #[test]
    fn why_actions_are_unavailable_is_said_in_the_log() {
        use orbiters_core::app_log::Plain as _;
        assert_eq!(Unavailable::Input("GetActionHandle".into(), 3).plain(), "GetActionHandle: SteamVR input error 3");
        let code = if cfg!(windows) { 112 } else { 28 };
        let full = Unavailable::said("writing the action manifest", std::io::Error::from_raw_os_error(code).plain(), "disk full");
        assert_eq!(full.plain(), format!("writing the action manifest: StorageFull (os {code})"));
        // And an overlay SteamVR would not make (production 512, "an error of words alone").
        assert_eq!(crate::overlay::slots::failed("the small view's pane: SteamVR overlay error", 7).plain(), "the small view's pane: SteamVR overlay error 7");
    }

    #[test]
    fn a_saved_binding_gets_what_it_lacks_and_keeps_what_the_person_chose() {
        let saved = r#"{ "app_key": "cc.orbiters.n4n0", "name": "mine", "controller_type": "oculus_touch",
            "bindings": { "/actions/menu": { "sources": ["chosen"] } } }"#;
        let ours = r#"{ "bindings": { "/actions/menu": { "sources": ["default"] }, "/actions/orbit": { "sources": ["new"] }, "/actions/orbit_block": { "sources": [] } } }"#;
        let merged: serde_json::Value = serde_json::from_str(&merged_binding(saved, ours, true).expect("two sets lacking")).unwrap();
        assert_eq!(merged["bindings"]["/actions/menu"]["sources"][0], "chosen", "what was chosen stays");
        assert_eq!(merged["bindings"]["/actions/orbit"]["sources"][0], "new");
        assert!(merged["bindings"]["/actions/orbit_block"].is_object());
        assert_eq!((&merged["name"], &merged["app_key"]), (&serde_json::json!("mine"), &serde_json::json!("cc.orbiters.n4n0")));
        // Complete: left alone, and so nothing is written. Not a binding: left alone too.
        assert_eq!(merged_binding(ours, ours, true), None);
        assert_eq!(merged_binding("not json", ours, true), None);
        assert_eq!(merged_binding("{}", ours, true), None);
    }

    #[test]
    fn a_saved_binding_s_address_is_found_as_steamvr_keeps_it() {
        let root = std::env::temp_dir().join(format!("orbit-saved-binding-{}", std::process::id()));
        let item = root.join("steamapps/workshop/content/250820/3830136132");
        std::fs::create_dir_all(&item).unwrap();
        std::fs::write(item.join("9429_legacy.bin"), "{}").unwrap();
        let runtime = root.join("steamapps/common/SteamVR");
        let found = saved_binding_file("vr-input-workshop://3830136132", Some(&runtime)).unwrap();
        assert_eq!(found.file_name().unwrap(), "9429_legacy.bin");
        assert_eq!(saved_binding_file("vr-input-workshop://1", Some(&runtime)), None, "no such item");
        assert_eq!(saved_binding_file("file:///C:/x/y.json", None), Some(PathBuf::from("C:/x/y.json")));
        assert_eq!(saved_binding_file("something else", Some(&runtime)), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// OVERLAY-3: only a file:// binding whose file is gone from a drive that is there is let go (its autosave only when the
    /// same); a Workshop item not downloaded, a missing drive, a file in use and an unknown address stay.
    #[cfg(windows)]
    #[test]
    fn an_unreadable_saved_binding_is_let_go_only_when_its_file_is_gone() {
        use std::path::Path;
        let there = |p: &Path| Some(matches!(p.to_str(), Some("C:/") | Some("C:/in-use.json") | Some("C:/My Bindings/x.json")));
        let url = "file:///C:/gone.json";
        assert_eq!(unreadable_binding(url, Some(url), there), Unreadable::Gone { autosave_too: true });
        assert_eq!(unreadable_binding(url, Some("file:///C:/other.json"), there), Unreadable::Gone { autosave_too: false }, "another autosave stays");
        assert_eq!(unreadable_binding(url, None, there), Unreadable::Gone { autosave_too: false });
        assert!(matches!(unreadable_binding("file:///C:/in-use.json", None, there), Unreadable::Kept(_)), "there but unreadable");
        assert!(matches!(unreadable_binding("file:///E:/binding.json", None, there), Unreadable::Kept(_)), "a drive not there");
        assert!(matches!(unreadable_binding("vr-input-workshop://3830136132", None, there), Unreadable::Kept(_)));
        assert!(matches!(unreadable_binding("steam://something", None, there), Unreadable::Kept(_)));
        // verify2: what cannot be looked at (access denied on a folder) is not "gone"; an escaped address is the file it names.
        let denied = |p: &Path| if p.to_str() == Some("C:/") { Some(true) } else { None };
        assert!(matches!(unreadable_binding(url, Some(url), denied), Unreadable::Kept(_)), "unknown: kept");
        assert!(matches!(unreadable_binding("file:///C:/My%20Bindings/x.json", None, there), Unreadable::Kept(_)), "the escaped file is there");
        assert_eq!(super::local_file_path("file:///C:/My%20Bindings/x.json").as_deref(), Some("C:/My Bindings/x.json"));
        assert_eq!(super::local_file_path("file:///C:/bad%2"), None);
    }

    /// A Mac's headset has no SteamVR to read the bindings: they are read from the same files, and every control the panels live by has to come out of them.
    #[test]
    #[cfg(target_os = "macos")]
    fn a_mac_s_headset_reads_these_bindings() {
        use orbiters_openvr::headset::{bindings::{Actions, Active}, file};
        let dir = std::env::temp_dir().join(format!("orbit-headset-bindings-{}", std::process::id()));
        let mut a = Actions::default();
        assert!(a.load(&write_manifest(&dir).unwrap()));
        let _ = std::fs::remove_dir_all(&dir);
        let set = |a: &mut Actions, name: &str, priority| Active { set: a.handle(name), device: 0, priority };
        let hand = file::Hand { active: 1, held: 1 << file::TRIGGER | 1 << file::GRIP | 1 << file::SECONDARY, trigger: 0.9, grip: 0.8, stick: [0.5, -0.5], on: file::NO_QUAD, ..Default::default() };
        let mut sets: Vec<_> = ["menu", "orbit", "panel", "grip"].map(|name| set(&mut a, &format!("/actions/{name}"), 0)).into();
        // (No event came of what is held: it counts as lost, and as it is now.)
        a.update(&sets, None, Some([hand; 2]), 1);
        assert_eq!(a.taken(), [0; 2], "read alongside the game");
        for (i, side) in ["left", "right"].into_iter().enumerate() {
            for name in ["orbit/in/menu", "menu/in/press", "panel/in/grab"] {
                let action = a.handle(&format!("/actions/{name}_{side}"));
                assert!(a.digital(action, 0).is_some_and(|(down, ..)| down), "{name}_{side}");
            }
            let [pull, grip, laser] = ["menu/in/pull", "grip/in/value", "panel/in/laser"].map(|name| a.handle(&format!("/actions/{name}_{side}")));
            assert_eq!((a.analog(pull, 0), a.analog(grip, 0), a.pose(laser, 0).map(|(hand, _)| hand)), (Some([0.9, 0.0]), Some([0.8, 0.0]), Some(i)), "{side}");
        }
        for (name, control, action) in [("orbit_block", 1 << file::TRIGGER, "trigger"), ("orbit_hold", 1 << file::GRIP, "grip"), ("small_view", 1 << file::STICK | 1 << file::STICK_MOVE, "stick")] {
            sets.push(set(&mut a, &format!("/actions/{name}"), orbiters_openvr::input::OVERLAY_GLOBAL_PRIORITY_MIN));
            a.update(&sets, None, Some([hand; 2]), 2);
            assert_eq!(a.taken(), [control; 2], "{name}");
            let action = a.handle(&format!("/actions/{name}/in/{action}_left"));
            assert!(a.digital(action, 0).is_some_and(|(down, ..)| down) || a.analog(action, 0) == Some([0.5, -0.5]), "{name}");
            sets.pop();
        }
    }

    /// With this application's real bindings: the very case that hid the panels in VR.
    #[test]
    fn enzos_saved_touch_binding_would_now_have_the_menu_button() {
        let dir = std::env::temp_dir().join(format!("orbit-real-bindings-{}", std::process::id()));
        write_manifest(&dir).unwrap();
        let ours = std::fs::read_to_string(dir.join("bindings_oculus_touch.json")).unwrap();
        let saved = r#"{ "app_key": "cc.orbiters.n4n0", "bindings": { "/actions/avatar": {}, "/actions/menu": {}, "/actions/panel": {}, "/actions/walk": {} } }"#;
        let merged: serde_json::Value = serde_json::from_str(&merged_binding(saved, &ours, true).unwrap()).unwrap();
        let sources = merged["bindings"]["/actions/orbit"]["sources"].as_array().unwrap();
        assert!(sources.iter().any(|s| s["inputs"]["click"]["output"] == "/actions/orbit/in/menu_left"));
        assert!(sources.iter().any(|s| s["inputs"]["click"]["output"] == "/actions/orbit/in/menu_right"));
        assert!(merged["bindings"]["/actions/orbit_block"]["sources"].as_array().is_some_and(|s| !s.is_empty()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// K-small-stick (2026-11-15): the binding SteamVR keeps for Enzo's Touch controllers (dev.56's merged copy, every set of then and no `/actions/small_view`)
    /// gets the new set whole, each hand's joystick position to its stick, and what he had stays.
    #[test]
    fn enzos_saved_binding_from_before_gets_the_stick_that_moves_in_a_capture() {
        let dir = std::env::temp_dir().join(format!("orbit-small-view-bindings-{}", std::process::id()));
        write_manifest(&dir).unwrap();
        let ours = std::fs::read_to_string(dir.join("bindings_oculus_touch.json")).unwrap();
        let saved = r#"{ "app_key": "cc.orbiters.n4n0", "controller_type": "oculus_touch", "bindings": {
            "/actions/avatar": { "sources": [ { "path": "/user/hand/left/input/joystick", "mode": "joystick", "inputs": { "position": { "output": "/actions/avatar/in/stick_left" } } } ] },
            "/actions/menu": { "sources": [] }, "/actions/panel": { "sources": [] }, "/actions/walk": { "sources": [] }, "/actions/orbit": { "sources": [] },
            "/actions/orbit_block": { "sources": [] }, "/actions/grip": { "sources": [] } } }"#;
        let merged: serde_json::Value = serde_json::from_str(&merged_binding(saved, &ours, true).expect("the new set lacks")).unwrap();
        let sources = merged["bindings"]["/actions/small_view"]["sources"].as_array().unwrap();
        for hand in ["left", "right"] {
            let source = sources.iter().find(|s| s["path"] == format!("/user/hand/{hand}/input/joystick")).expect("each hand's joystick");
            assert_eq!(source["mode"], "joystick");
            assert_eq!(source["inputs"]["position"]["output"], format!("/actions/small_view/in/stick_{hand}"));
        }
        assert_eq!(merged["bindings"]["/actions/avatar"]["sources"].as_array().map(Vec::len), Some(1), "what was saved stays as it was");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Every controller's stick (a wand's trackpad) can be taken from VRChat, by the set the manifest names.
    #[test]
    fn every_controller_s_stick_can_be_taken_for_a_capture() {
        let dir = std::env::temp_dir().join(format!("orbit-small-view-every-{}", std::process::id()));
        let path = write_manifest(&dir).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(manifest["action_sets"].as_array().unwrap().iter().any(|s| s["name"] == "/actions/small_view"));
        for (controller, input, mode) in CONTROLLERS {
            let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("bindings_{controller}.json"))).unwrap()).unwrap();
            let sources = value["bindings"]["/actions/small_view"]["sources"].as_array().unwrap_or_else(|| panic!("{controller}"));
            assert_eq!(sources.len(), 2, "{controller}");
            assert_eq!(sources[1]["path"], format!("/user/hand/right/input/{input}"));
            assert_eq!(sources[1]["mode"], mode);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Batch 1202 round 4: every controller's grip can be taken from VRChat for the standalone menu, by the set the manifest names, bound as the floating
    /// panel's grab is; a saved binding from before gets that set whole, and what it had stays.
    #[test]
    fn every_controller_s_grip_can_be_taken_for_the_standalone_menu() {
        let dir = std::env::temp_dir().join(format!("orbit-hold-every-{}", std::process::id()));
        let path = write_manifest(&dir).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(manifest["action_sets"].as_array().unwrap().iter().any(|s| s["name"] == "/actions/orbit_hold"));
        for hand in ["left", "right"] {
            assert!(manifest["actions"].as_array().unwrap().iter().any(|a| a["name"] == format!("/actions/orbit_hold/in/grip_{hand}") && a["type"] == "boolean"));
        }
        for (controller, _, _) in CONTROLLERS {
            let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("bindings_{controller}.json"))).unwrap()).unwrap();
            let sources = value["bindings"]["/actions/orbit_hold"]["sources"].as_array().unwrap_or_else(|| panic!("{controller}"));
            let grabs = value["bindings"]["/actions/panel"]["sources"].as_array().unwrap();
            assert_eq!(sources.len(), 2, "{controller}");
            for (n, hand) in ["left", "right"].into_iter().enumerate() {
                assert_eq!(sources[n]["path"], format!("/user/hand/{hand}/input/grip"), "{controller}");
                assert_eq!(sources[n]["mode"], grabs[n]["mode"], "{controller}: as the panel's grab");
                let output = sources[n]["inputs"].as_object().unwrap().values().next().unwrap()["output"].clone();
                assert_eq!(output, format!("/actions/orbit_hold/in/grip_{hand}"), "{controller}");
            }
        }
        let ours = std::fs::read_to_string(dir.join("bindings_oculus_touch.json")).unwrap();
        let saved = r#"{ "app_key": "cc.orbiters.n4n0", "controller_type": "oculus_touch", "bindings": {
            "/actions/avatar": { "sources": [ { "path": "/user/hand/left/input/joystick", "mode": "joystick", "inputs": { "position": { "output": "/actions/avatar/in/stick_left" } } } ] },
            "/actions/menu": { "sources": [] }, "/actions/panel": { "sources": [] }, "/actions/walk": { "sources": [] }, "/actions/orbit": { "sources": [] },
            "/actions/orbit_block": { "sources": [] }, "/actions/grip": { "sources": [] }, "/actions/small_view": { "sources": [] } } }"#;
        let merged: serde_json::Value = serde_json::from_str(&merged_binding(saved, &ours, true).expect("the new set lacks")).unwrap();
        assert_eq!(merged["bindings"]["/actions/orbit_hold"]["sources"].as_array().map(Vec::len), Some(2));
        assert_eq!(merged["bindings"]["/actions/avatar"]["sources"].as_array().map(Vec::len), Some(1), "what was saved stays as it was");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The stick's rules, as the trigger's: taken at rest only, kept while pushed, free once let go with nothing wanting it, and free when nothing shows.
    #[test]
    fn a_stick_is_taken_at_rest_kept_while_pushed_and_given_back() {
        let mut take = StickTake::default();
        assert_eq!(take.step([false, true], [0.0, 0.9], true), [false, false], "a walk or a turn already under way stays VRChat's");
        assert_eq!(take.step([false, true], [0.0, 0.05], true), [false, true], "the thumb let go: taken");
        assert_eq!(take.step([false, false], [0.0, 0.8], true), [false, true], "pushed when the laser left: kept, VRChat gets no half push");
        assert_eq!(take.step([false, false], [0.0, 0.0], true), [false, false], "let go: free");
        take.step([true, true], [0.0, 0.0], true);
        assert_eq!(take.step([true, true], [0.6, 0.6], false), [false, false], "nothing shows: free at once");
        let sets: Vec<ActiveSet> = blocked_sets(9, [11, 22], [true, false]).collect();
        assert_eq!(sets, vec![ActiveSet { set: 9, device: 11, priority: OVERLAY_GLOBAL_PRIORITY_MIN + 1 }], "only that hand's stick, at the overlay's priority");
        assert!(MOST_SETS >= 9 + 2 + 2 + 2 + 2, "room for the trigger, stick and grip blocks");
    }

    #[test]
    fn bindings_are_json() {
        let dir = std::env::temp_dir().join(format!("orbiters-actions-{}", std::process::id()));
        let path = write_manifest(&dir).unwrap();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            if let Some(bindings) = value.get("bindings") {
                assert!(bindings.get("/actions/menu").is_some(), "every controller has the menu's set");
            }
        }
        let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        // The two free shutter pulls are separate from the two pulls that block VRChat.
        let declared = manifest["actions"].as_array().unwrap();
        let actions: std::collections::BTreeMap<_, _> = declared.iter().map(|a| (a["name"].as_str().unwrap(), a["type"].as_str().unwrap())).collect();
        assert_eq!(actions.len(), declared.len(), "action names must be unique");
        assert_eq!(actions.len(), 54);
        for hand in ["left", "right"] {
            for (set, click) in [("menu", "press"), ("orbit_block", "trigger")] {
                assert_eq!(actions[format!("/actions/{set}/in/{click}_{hand}").as_str()], "boolean");
                assert_eq!(actions[format!("/actions/{set}/in/pull_{hand}").as_str()], "vector1");
            }
        }
        // Every controller gives each grip's pull, for VRChat's own grab thresholds (`orbit::vrchat_grip`).
        for (controller, _, _) in CONTROLLERS {
            let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("bindings_{controller}.json"))).unwrap()).unwrap();
            let sources = value["bindings"]["/actions/grip"]["sources"].as_array().unwrap();
            assert_eq!(sources[1]["path"], "/user/hand/right/input/grip");
            assert_eq!(sources[1]["inputs"]["pull"]["output"], "/actions/grip/in/value_right");
        }
        // Every controller gives the buttons to choose from; SteamVR's own page has the space's holds and turns, bound to nothing.
        for (controller, stick, _) in CONTROLLERS {
            let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("bindings_{controller}.json"))).unwrap()).unwrap();
            assert_eq!(value["bindings"]["/actions/space"]["sources"], serde_json::json!([]), "{controller}");
            let sources = value["bindings"]["/actions/buttons"]["sources"].as_array().unwrap();
            let each = if matches!(controller, "vive_controller" | "holographic_controller") { 3 } else { 4 };
            assert_eq!(sources.len(), 2 * each, "{controller}");
            let paths: std::collections::BTreeSet<_> = sources.iter().map(|s| s["path"].as_str().unwrap()).collect();
            assert_eq!(paths.len(), sources.len(), "{controller}: no button twice");
            for hand in ["left", "right"] {
                assert!(paths.contains(format!("/user/hand/{hand}/input/grip").as_str()) && paths.contains(format!("/user/hand/{hand}/input/{stick}").as_str()));
            }
        }
        // Every controller has the floating panel's lasers (each hand's tip) and grips.
        for (controller, _, _) in CONTROLLERS {
            let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("bindings_{controller}.json"))).unwrap()).unwrap();
            let panel = &value["bindings"]["/actions/panel"];
            assert_eq!(panel["poses"].as_array().map(Vec::len), Some(2), "{controller}");
            assert_eq!(panel["poses"][1]["path"], "/user/hand/right/pose/tip");
            assert_eq!(panel["sources"].as_array().map(Vec::len), Some(2), "{controller}");
            assert_eq!(panel["sources"][0]["path"], "/user/hand/left/input/grip");
        }
        // Every avatar input action is bound on the controllers that have its input, and only those.
        let index: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("bindings_knuckles.json")).unwrap()).unwrap();
        assert_eq!(index["bindings"]["/actions/avatar"]["sources"].as_array().unwrap().len(), 6, "trackpad, its force, stick, both hands");
        let wand: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("bindings_vive_controller.json")).unwrap()).unwrap();
        assert_eq!(wand["bindings"]["/actions/avatar"]["sources"].as_array().unwrap().len(), 2);
        let touch: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("bindings_oculus_touch.json")).unwrap()).unwrap();
        assert!(touch.to_string().contains("/actions/avatar/in/stick_right_click") && !touch.to_string().contains("/actions/avatar/in/touchpad"));
        assert_eq!(PADS.map(|(c, _, _)| c), CONTROLLERS.map(|(c, _, _)| c));
        // Every controller listed has its file, and every file is listed.
        let listed: Vec<&str> = manifest["default_bindings"].as_array().unwrap().iter().map(|b| b["controller_type"].as_str().unwrap()).collect();
        assert_eq!(listed, CONTROLLERS.map(|(c, _, _)| c));
        let sets: std::collections::BTreeSet<_> = manifest["action_sets"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
        let mut bound = std::collections::BTreeSet::new();
        for b in manifest["default_bindings"].as_array().unwrap() {
            let controller = b["controller_type"].as_str().unwrap();
            let path = dir.join(b["binding_url"].as_str().unwrap());
            let file: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            assert_eq!(file["controller_type"], controller, "wrong binding file for {controller}");
            let bindings = file["bindings"].as_object().unwrap();
            assert_eq!(bindings.keys().map(String::as_str).collect::<std::collections::BTreeSet<_>>(), sets, "{controller}");
            for (set, binding) in bindings {
                for (kind, way) in [("skeleton", "in"), ("haptics", "out")] {
                    for output in binding[kind].as_array().into_iter().flatten() {
                        let name = output["output"].as_str().unwrap();
                        assert!(actions.contains_key(name) && name.starts_with(&format!("{set}/{way}/")), "{controller} binds {name} in {set}");
                    }
                }
                let poses = binding["poses"].as_array().into_iter().flatten();
                let inputs = binding["sources"].as_array().into_iter().flatten().flat_map(|s| s["inputs"].as_object().unwrap().values());
                for output in poses.chain(inputs) {
                    let name = output["output"].as_str().unwrap();
                    assert!(actions.contains_key(name) && name.starts_with(&format!("{set}/in/")), "{controller} binds {name} in {set}");
                    bound.insert(name.to_owned());
                }
            }
        }
        for action in actions.keys() {
            // Offered in SteamVR's settings and bound to nothing, on purpose: said to be optional there, or SteamVR warns of them.
            let optional = declared.iter().any(|a| a["name"] == *action && a["requirement"] == "optional");
            assert_eq!(bound.contains(*action), !optional, "{action}: a default binding on some controller, or said to be optional");
        }
        let optional = declared.iter().filter(|a| a["requirement"] == "optional").count();
        assert_eq!(optional, 6 + 4, "only the space's holds and turns, what opens N4N0's menu (nothing does until the person binds it), and the hands' skeletons and buzz");
        for hand in ["left", "right"] {
            assert!(!bound.contains(&format!("/actions/space/in/drag_{hand}")) && !bound.contains(&format!("/actions/space/in/turn_{hand}")));
        }
        std::fs::remove_dir_all(dir).ok();
    }

    /// Batch 1235: the touches that opened N4N0's menu unasked in Enzo's session of 2026-12-23 (his "Menu should be off" and "Wrong menu showing"
    /// reports; each: the time from the first touch's end to the second's start, in ms).
    const UNASKED: [u64; 8] = [45, 396, 135, 101, 194, 56, 147, 200];

    /// Whether N4N0's menu opens under `binding` when each of `inputs` (its path and what it feels, "touch" or a press) is touched twice, `gap` ms apart.
    fn opens(binding: &serde_json::Value, inputs: &[(String, &str)], gap: u64) -> bool {
        let t0 = Instant::now();
        binding["bindings"]["/actions/menu"]["sources"].as_array().into_iter().flatten().any(|source| {
            inputs.iter().filter(|(path, _)| source["path"] == *path).any(|(_, felt)| {
                let output = source["inputs"][felt]["output"].as_str().unwrap_or_default();
                let mut taps = Taps::default();
                match output {
                    "/actions/menu/in/open" => true,
                    "/actions/menu/in/open_tap" | "/actions/menu/in/open_two_taps" => (0..1000u64)
                        .any(|ms| taps.step(ms < 100 || (100 + gap..200 + gap).contains(&ms), t0 + Duration::from_millis(ms), None)),
                    _ => false,
                }
            })
        })
    }

    /// With the bindings N4N0 ships, nothing on any controller opens its menu: no touch, press, hold or double press of either hand.
    #[test]
    fn nothing_on_a_controller_opens_the_menu_by_default() {
        for (controller, input, mode) in CONTROLLERS {
            let text = bindings(controller, input, mode);
            let binding: serde_json::Value = serde_json::from_str(&text).unwrap();
            let felt: Vec<(String, &str)> = ["left", "right"].iter()
                .flat_map(|hand| ["thumbrest", "trackpad", "x", "y", "a", "b", "joystick", "thumbstick", "trigger", "grip", "view", "application_menu"].map(|i| format!("/user/hand/{hand}/input/{i}")))
                .flat_map(|path| ["touch", "click", "double", "long", "held"].map(|felt| (path.clone(), felt)))
                .collect();
            for gap in UNASKED {
                assert!(!opens(&binding, &felt, gap), "{controller}: two touches {gap} ms apart, or a press, open the menu");
            }
            assert!(!text.contains("/actions/menu/in/open"), "{controller}: bound nowhere, whatever feels it");
            assert!(!text.contains("N4N0's menu"), "{controller}: its description promises none");
        }
        // Not missing to SteamVR's settings, which show what must be bound.
        let manifest: serde_json::Value = serde_json::from_str(ACTIONS).unwrap();
        for open in [OPEN_ACTION, TWO_TAPS_ACTION] {
            let action = manifest["actions"].as_array().unwrap().iter().find(|a| a["name"] == open).unwrap();
            assert_eq!(action["requirement"], "optional");
        }
    }

    /// SteamVR's saved copies of the old defaults stop opening the menu, and get nothing in their place; what someone bound elsewhere, or in another way,
    /// stays theirs.
    #[test]
    fn a_saved_copy_of_an_old_default_no_longer_opens_the_menu() {
        let source = |path: &str, felt: &str, output: &str| serde_json::json!({ "path": path, "mode": "button", "inputs": { felt: { "output": output } } });
        let trigger = || serde_json::json!({ "path": "/user/hand/left/input/trigger", "mode": "trigger", "inputs": { "click": { "output": "/actions/menu/in/press_left" } } });
        let ours_of = |controller: &str| {
            let (c, input, mode) = CONTROLLERS.into_iter().find(|(c, _, _)| *c == controller).unwrap();
            bindings(c, input, mode)
        };
        let saved = |ours: &str, menu: serde_json::Value| {
            let mut all: serde_json::Value = serde_json::from_str(ours).unwrap();
            all["bindings"]["/actions/menu"]["sources"] = menu;
            all.to_string()
        };
        let read = |text: &str| -> serde_json::Value { serde_json::from_str(text).unwrap() };
        let (thumb, left_x, right_a) = ("/user/hand/left/input/thumbrest", "/user/hand/left/input/x", "/user/hand/right/input/a");

        // The taps, on the sensors they were on.
        for (controller, path) in [("oculus_touch", thumb), ("knuckles", OLD_TAPS[1]), ("holographic_controller", OLD_TAPS[1])] {
            let ours = ours_of(controller);
            let copy = saved(&ours, serde_json::json!([source(path, "touch", OLD_TAP_ACTION), trigger()]));
            assert!(opens(&read(&copy), &[(path.to_string(), "touch")], 100), "what it did");
            let merged = merged_binding(&copy, &ours, true).expect("the old default goes");
            assert!(!merged.contains("/actions/menu/in/open"), "{controller}: and nothing comes in its place");
            assert!(merged.contains("/actions/menu/in/press_left"), "the rest stays");
            assert_eq!(merged_binding(&merged, &ours, true), None, "nothing more to do");
        }
        // The double presses, on the inputs they were on for that controller.
        for (controller, inputs) in OLD_OPENERS {
            let ours = ours_of(controller);
            for input in inputs {
                let copy = saved(&ours, serde_json::json!([source(&format!("/user/hand/left/input/{input}"), "double", OPEN_ACTION), trigger()]));
                let merged = merged_binding(&copy, &ours, true).expect("the old default goes");
                assert!(!merged.contains("/actions/menu/in/open") && merged.contains("/actions/menu/in/press_left"), "{controller} {input}");
                assert_eq!(merged_binding(&copy, &ours, false), None, "{controller} {input}: bound again after that, it is chosen");
            }
        }

        // What a person chose stays: another input, another hand, another way to press, one of their own timing.
        let ours = ours_of("oculus_touch");
        let mut timed = source("/user/hand/left/input/joystick", "double", OPEN_ACTION);
        timed["parameters"] = serde_json::json!({ "double_tap_timing": "0.2" });
        for theirs in [source(left_x, "double", OPEN_ACTION), source("/user/hand/right/input/joystick", "double", OPEN_ACTION), source("/user/hand/left/input/joystick", "long", OPEN_ACTION),
            source(thumb, "touch", TWO_TAPS_ACTION), timed] {
            assert_eq!(merged_binding(&saved(&ours, serde_json::json!([theirs, trigger()])), &ours, true), None, "{theirs}");
        }
        let merged = merged_binding(&saved(&ours, serde_json::json!([source(right_a, "touch", OLD_TAP_ACTION)])), &ours, true).unwrap();
        assert!(opens(&read(&merged), &[(right_a.to_string(), "touch")], 100) && !merged.contains("open_tap\""), "taps bound elsewhere were chosen: they go on");
        let both = saved(&ours, serde_json::json!([source(thumb, "touch", OLD_TAP_ACTION), source("/user/hand/right/input/b", "long", OPEN_ACTION)]));
        let merged = read(&merged_binding(&both, &ours, true).unwrap());
        assert_eq!(merged["bindings"]["/actions/menu"]["sources"].as_array().unwrap().len(), 1, "their own way to open it stays the only one");
    }

    #[test]
    fn the_trigger_is_taken_from_vrchat_only_for_the_hand_pointing_and_above_scene_priority() {
        let sets: Vec<ActiveSet> = blocked_sets(7, [11, 22], [false, true]).collect();
        assert_eq!(sets, vec![ActiveSet { set: 7, device: 22, priority: OVERLAY_GLOBAL_PRIORITY_MIN + 1 }]);
        assert!(sets[0].priority >= 0x0100_0000 && sets[0].priority < 0x0200_0000, "openvr.h's overlay global range");
        assert_eq!(blocked_sets(7, [11, 22], [false, false]).count(), 0, "free: nothing said");
        assert_eq!(blocked_sets(7, [11, 22], [true, true]).count(), 2);
    }

    #[test]
    fn frame_uses_public_buttons_and_follows_the_touch_remap_on_both_hands() {
        let binding: serde_json::Value = serde_json::from_str(&bindings("frame_controller", "thumbstick", "joystick")).unwrap();
        let sets = &binding["bindings"];
        let follows = sets["/actions/orbit"]["sources"].as_array().unwrap();
        for (hand, buttons) in [("left", ["dpad_left", "dpad_up", "dpad_right"]), ("right", ["x", "y", "b"])] {
            for button in buttons {
                assert!(follows.iter().any(|s| s["path"] == format!("/user/hand/{hand}/input/{button}")
                    && s["inputs"]["click"]["output"] == format!("/actions/orbit/in/menu_{hand}")));
            }
        }
        let text = sets.to_string();
        assert!(!text.contains("left/input/y") && !text.contains("thumbrest") && !text.contains("input/system"));
    }

    #[test]
    fn every_controller_binds_vrchat_s_menu_button_and_its_whole_trigger() {
        let dir = std::env::temp_dir().join(format!("orbiters-actions-orbit-{}", std::process::id()));
        write_manifest(&dir).unwrap();
        for (controller, _, _) in CONTROLLERS {
            let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("bindings_{controller}.json"))).unwrap()).unwrap();
            let menu = value["bindings"]["/actions/orbit"]["sources"].as_array().unwrap();
            assert_eq!(menu.len(), if controller == "frame_controller" { 6 } else { 2 }, "{controller}");
            assert!(menu[0]["path"].as_str().unwrap().starts_with("/user/hand/left/input/"));
            for hand in ["left", "right"] {
                let path = format!("/user/hand/{hand}/input/trigger");
                for (set, click) in [("/actions/menu", "press"), ("/actions/orbit_block", "trigger")] {
                    let sources = value["bindings"][set]["sources"].as_array().unwrap();
                    let mut triggers = sources.iter().filter(|s| s["path"] == path);
                    let trigger = triggers.next().unwrap_or_else(|| panic!("{controller} lacks {path} in {set}"));
                    assert!(triggers.next().is_none(), "{controller} duplicates {path} in {set}");
                    assert_eq!(trigger["mode"], "trigger", "{controller} {path} in {set}");
                    assert_eq!(trigger["inputs"]["click"]["output"], format!("{set}/in/{click}_{hand}"), "{controller}");
                    assert_eq!(trigger["inputs"]["pull"]["output"], format!("{set}/in/pull_{hand}"), "{controller}");
                }
            }
        }
        // As VRChat's own bindings have them.
        assert_eq!((menu_button("knuckles", "left"), menu_button("oculus_touch", "left"), menu_button("oculus_touch", "right"), menu_button("vive_controller", "right")), ("b", "y", "b", "application_menu"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn two_quick_taps_open_the_menu_and_a_resting_thumb_does_not() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        // Sampled every 11 ms, as the overlay's turns read it: `touches` are (from, to) in ms.
        let run = |touches: &[(u64, u64)], until: u64| -> Vec<u64> {
            let mut taps = Taps::default();
            (0..=until / 11).map(|i| i * 11).filter(|&t| taps.step(touches.iter().any(|&(a, b)| (a..b).contains(&t)), ms(t), None)).collect()
        };
        assert_eq!(run(&[(0, 120), (300, 420)], 800), vec![308], "two taps: open as the second starts");
        assert!(run(&[(0, 2000)], 2500).is_empty(), "a thumb resting");
        assert!(run(&[(0, 900), (1000, 1100)], 1500).is_empty(), "a rest, then a tap");
        assert!(run(&[(0, 100), (900, 1000)], 1500).is_empty(), "two taps too far apart");
        assert!(run(&[(0, 100), (300, 1500)], 1600).len() == 1, "a tap, then resting there: opens once");
        // The sensor flickering off for a moment mid-rest is one touch, so no taps.
        assert!(run(&[(0, 600), (620, 1500)], 1600).is_empty());
        // Three taps open once (the third starts no new pair); four open twice.
        assert_eq!(run(&[(0, 100), (250, 350), (500, 600)], 900).len(), 1);
        assert_eq!(run(&[(0, 100), (250, 350), (500, 600), (750, 850)], 1100).len(), 2);
    }

    /// Batch 1228, a user: "holding down the button for the action wheel, then clicking the same button regularly to exit it will pull up the
    /// floating orbiters menu". On Touch controllers the default opener then was two taps of the left thumbrest, beside Y (VRChat's left menu button):
    /// the thumb lands on the thumbrest after the hold, leaves it for Y, and lands again: two taps to the old rule.
    #[test]
    fn a_thumb_going_to_the_menu_button_and_back_opens_nothing() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        // `buttons`: (down, up) of VRChat's menu button, in ms; the thumb is off the thumbrest while it is on the button.
        let run = |touches: &[(u64, u64)], buttons: &[(u64, u64)], until: u64| -> Vec<u64> {
            let mut taps = Taps::default();
            (0..=until / 11)
                .map(|i| i * 11)
                .filter(|&t| {
                    let last = buttons.iter().flat_map(|&(a, b)| [a, b]).filter(|&edge| edge <= t).max().map(ms);
                    taps.step(touches.iter().any(|&(a, b)| (a..b).contains(&t)), ms(t), last)
                })
                .collect()
        };
        // Resting, Y held 1 s for the wheel, back on the rest for 180 ms, Y tapped to leave the wheel, back on the rest.
        let hold_then_tap = [(0, 980), (2100, 2280), (2440, 4000)];
        let y = [(1000, 2000), (2300, 2400)];
        assert_eq!(run(&hold_then_tap, &[], 4000).len(), 1, "what the old rule did: the menu opened");
        assert!(run(&hold_then_tap, &y, 4000).is_empty(), "the thumb's way to Y and back is no double tap");
        // Two quick taps on Y from the rest (closing VRChat's Quick Menu and opening it again): nothing either.
        assert!(run(&[(0, 990), (1180, 1300), (1460, 2500)], &[(1000, 1100), (1320, 1420)], 2500).is_empty());
        // A real double tap of the thumbrest a moment after using the menu button still opens the menu.
        assert_eq!(run(&[(0, 900), (2000, 2100), (2250, 2400)], &[(1000, 1100)], 2600), vec![2255]);
        // And with the menu button never used.
        assert_eq!(run(&[(0, 120), (300, 420)], &[], 800), vec![308]);
    }

    #[test]
    fn pads_rest_at_their_centre_and_fill_in_missing_sensors() {
        // A touchpad let go keeps no position; one without force presses with 1 while clicked.
        assert_eq!(pad(Some((0.4, -0.2)), false, false, None, false), Pad::default());
        assert_eq!(pad(Some((0.4, -0.2)), false, true, None, false), Pad { x: 0.4, y: -0.2, touch: true, click: true, force: 1.0 });
        assert_eq!(pad(Some((0.4, 0.0)), true, false, Some(0.3), false).force, 0.3);
        // A stick without a touch sensor: touched off centre.
        assert!(pad(Some((0.0, 0.5)), false, false, None, true).touch);
        assert!(!pad(Some((0.05, 0.0)), false, false, None, true).touch);
        assert_eq!(pad(None, false, false, None, true), Pad::default());
        assert_eq!(pad(Some((2.0, -3.0)), true, false, None, true).x, 1.0);
    }
}
