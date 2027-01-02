//! Controllers this version does not know (batch 1315): their binding is written from what their own driver says they have.
//!
//! SteamVR gives an application no controls on a controller it has no binding for, unless that headset's driver says which of the older ones it stands
//! for, and then only what both have: with the Steam Frame's, N4N0's menu had no button left. Every driver describes its controllers in a file of its own
//! (`resources/input/*.json`: SteamVR's own drivers and the ones installed beside them), so a headset that is new today has its buttons on its first day.
//!
//! The binding is Touch's ([`bindings`]), each of its controls put on what the other controller has of that kind, and left out where it has none. A
//! controller without a trigger, a grip and a stick of its own is left to its driver's own word when there is one (a hand without a controller); else it
//! gets what it has. What a person chose stays theirs, as with every other controller ([`saved`]).
use super::*;
use serde_json::{json, Map, Value};

/// A driver folder has a handful of these files; one that has more, or a larger one, is not read on.
const FILES_AT_MOST: usize = 64;
const BYTES_AT_MOST: u64 = 1 << 20;

/// The controllers the installed drivers describe and [`CONTROLLERS`] does not have: each one's type and binding.
pub(super) fn described_here() -> Vec<(String, String)> {
    // Tests never look for the real SteamVR's files.
    if cfg!(test) {
        return Vec::new();
    }
    let Some(files) = orbiters_core::vr_start::SteamFiles::for_user() else { return Vec::new() };
    let own = files.runtime.iter().filter_map(|r| std::fs::read_dir(r.join("drivers")).ok()).flatten().flatten().map(|d| d.path());
    described(own.chain(files.external_drivers.iter().cloned()))
}

pub(super) fn described(drivers: impl IntoIterator<Item = PathBuf>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for driver in drivers {
        let Ok(files) = std::fs::read_dir(driver.join("resources").join("input")) else { continue };
        for file in files.flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "json")).take(FILES_AT_MOST) {
            if std::fs::metadata(&file).map_or(true, |m| m.len() > BYTES_AT_MOST) {
                continue;
            }
            let Some(profile) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok()) else { continue };
            if let Some(made) = binding(&profile).filter(|(name, _)| out.iter().all(|(known, _)| known != name)) {
                out.push(made);
            }
        }
    }
    out.sort();
    out
}

/// The controllers `dir` holds a binding for beyond [`CONTROLLERS`]: those [`write_manifest`] wrote.
pub(super) fn written(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| Some(f.file_name().to_str()?.strip_prefix("bindings_")?.strip_suffix(".json")?.to_owned()))
        .filter(|name| a_name(name) && !known(name))
        .collect();
    out.sort();
    out
}

fn known(controller: &str) -> bool {
    CONTROLLERS.iter().any(|(c, _, _)| *c == controller)
}

/// It names a file and goes in the manifest.
fn a_name(controller: &str) -> bool {
    (1..=64).contains(&controller.len()) && controller.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// One hand's control: its name, and what the driver says of it.
type Control<'a> = (&'a str, &'a Value);

/// What the controller has of each kind, on each hand.
#[derive(Default)]
struct Kinds<'a> {
    trigger: Option<Control<'a>>,
    grip: Option<Control<'a>>,
    stick: Option<Control<'a>>,
    /// The lower button of the two under the thumb (A and X), and the upper one (B and Y), VRChat's menu.
    lower: Option<Control<'a>>,
    upper: Option<Control<'a>>,
}

/// Buttons that are the headset's, or no button to press without looking.
fn not_under_the_thumb(name: &str) -> bool {
    ["system", "menu", "view", "options", "create", "share", "home", "power", "rest", "bumper", "shoulder", "volume", "mute"].iter().any(|w| name.contains(w)) || name == "ps"
}

fn kinds<'a>(inputs: &'a Map<String, Value>, hand: &str) -> Kinds<'a> {
    let all: Vec<Control> = inputs
        .iter()
        .filter_map(|(path, what)| Some((path.strip_prefix("/input/")?, what)))
        .filter(|(name, what)| !name.contains('/') && what["side"].as_str().is_none_or(|side| side == hand))
        .collect();
    let of = |kind: &str| all.iter().copied().filter(|(_, w)| w["type"] == kind).collect::<Vec<_>>();
    let named = |list: &[Control<'a>], words: &[&str]| words.iter().find_map(|w| list.iter().copied().find(|(n, _)| n == w).or_else(|| list.iter().copied().find(|(n, _)| n.contains(w))));
    let (triggers, buttons) = (of("trigger"), of("button"));
    let grip = named(&triggers, &["grip", "squeeze"]).or_else(|| named(&buttons, &["grip", "squeeze"]));
    let trigger = named(&triggers, &["trigger", "index_pinch", "index"]).or_else(|| named(&buttons, &["trigger"]));
    let stick = named(&of("joystick"), &["stick", ""]).or_else(|| named(&of("trackpad"), &["pad", ""]));
    // The drivers' own order goes from the controller's top to its bottom.
    let mut thumb: Vec<Control> = buttons.iter().copied().filter(|(n, w)| w["click"] == true && !not_under_the_thumb(n) && Some(*n) != grip.map(|g| g.0) && Some(*n) != trigger.map(|t| t.0)).collect();
    thumb.sort_by_key(|(_, w)| std::cmp::Reverse(w["order"].as_i64().unwrap_or(0)));
    let exactly = |names: [&str; 2]| names.iter().find_map(|n| thumb.iter().copied().find(|(t, _)| t == n));
    let (low, up) = if hand == "left" { (["x", "a"], ["y", "b"]) } else { (["a", "x"], ["b", "y"]) };
    let lower = exactly(low).or_else(|| thumb.first().copied());
    let upper = exactly(up).or_else(|| thumb.iter().copied().find(|(n, _)| Some(*n) != lower.map(|l| l.0))).or_else(|| named(&buttons, &["application_menu", "menu"]));
    Kinds { trigger, grip, stick, lower, upper }
}

/// The binding of the controller `profile` describes: `None` for one that is known, is no hand's controller, or is better left to its driver's word.
pub(super) fn binding(profile: &Value) -> Option<(String, String)> {
    let controller = profile["controller_type"].as_str().filter(|c| a_name(c) && !known(c))?;
    if profile["device_class"] != "TrackedDeviceClass_Controller" {
        return None;
    }
    let inputs = profile["input_source"].as_object()?;
    // A gamepad is a controller to SteamVR too: nothing of it points anywhere.
    if !inputs.keys().any(|path| path.starts_with("/pose/")) {
        return None;
    }
    let hands = [("left", kinds(inputs, "left")), ("right", kinds(inputs, "right"))];
    let whole = hands.iter().all(|(_, k)| k.trigger.is_some() && k.grip.is_some() && k.stick.is_some());
    let answered_for = profile["remapping"].as_str().is_some_and(|r| !r.is_empty());
    if hands.iter().all(|(_, k)| k.trigger.is_none()) || (!whole && answered_for) {
        return None;
    }
    let mut out: Value = serde_json::from_str(&bindings("oculus_touch", "joystick", "joystick")).ok()?;
    out["controller_type"] = controller.into();
    let laser = ["/pose/tip", "/pose/openxr_aim", "/pose/raw"].into_iter().find(|p| inputs.contains_key(*p)).unwrap_or("/pose/raw");
    for set in out["bindings"].as_object_mut()?.values_mut() {
        if let Some(sources) = set["sources"].as_array_mut() {
            *sources = sources.iter().filter_map(|source| put_on(source, &hands)).collect();
        }
        // A hand's skeleton and its buzz, where that controller has them.
        for part in ["skeleton", "haptics"] {
            if let Some(all) = set.get_mut(part).and_then(Value::as_array_mut) {
                all.retain(|one| one["path"].as_str().and_then(|p| p.strip_prefix("/user/hand/")?.split_once('/')).is_some_and(|(_, path)| inputs.contains_key(&format!("/{path}"))));
            }
        }
        for pose in set.get_mut("poses").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(path) = pose["path"].as_str().map(|p| p.replace("/pose/tip", laser)) {
                pose["path"] = path.into();
            }
        }
    }
    Some((controller.to_owned(), serde_json::to_string_pretty(&out).ok()?))
}

/// A source of Touch's binding on the same kind of control of the other controller.
fn put_on(source: &Value, hands: &[(&str, Kinds); 2]) -> Option<Value> {
    let (hand, name) = source["path"].as_str()?.strip_prefix("/user/hand/")?.split_once("/input/")?;
    let kinds = &hands.iter().find(|(h, _)| *h == hand)?.1;
    let mut mode = source["mode"].as_str()?.to_owned();
    let mut inputs = source["inputs"].as_object()?.clone();
    let (to, what) = match name {
        "trigger" => kinds.trigger?,
        "grip" => kinds.grip?,
        "joystick" => kinds.stick?,
        "x" | "a" => kinds.lower?,
        "y" | "b" => kinds.upper?,
        _ => return None,
    };
    let has = |field: &str| what[field] == true;
    match name {
        // A button has no way down to it.
        "trigger" | "grip" if what["type"] == "button" => {
            mode = "button".into();
            inputs.retain(|input, _| input == "click");
        }
        // Squeezed, not pulled (an Index's): its grab, as this application binds that one.
        "grip" if has("force") && !has("value") && !has("click") => {
            let click = inputs.remove("click")?;
            mode = "grab".into();
            inputs = Map::from_iter([("grab".to_owned(), click)]);
        }
        "joystick" => {
            if mode == "joystick" && what["type"] == "trackpad" {
                mode = "trackpad".into();
            }
            inputs.retain(|input, _| input == "position" || has(input));
        }
        _ => {}
    }
    (!inputs.is_empty()).then(|| json!({ "path": format!("/user/hand/{hand}/input/{to}"), "mode": mode, "inputs": inputs }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, remapping: bool, inputs: Value) -> Value {
        let mut p = json!({ "jsonid": "input_profile", "controller_type": name, "device_class": "TrackedDeviceClass_Controller", "input_source": inputs });
        if remapping {
            p["remapping"] = "{made_up}/input/remapping.json".into();
        }
        p
    }

    /// A headset nobody has yet, with names of its own for everything.
    fn tomorrow() -> Value {
        json!({
            "/input/home": { "type": "button", "click": true, "order": 0 },
            "/input/stick": { "type": "joystick", "click": true, "touch": true, "order": 2 },
            "/input/trigger_sensor": { "type": "trigger", "value": true, "click": true, "touch": true, "order": 6 },
            "/input/squeeze": { "type": "trigger", "value": true, "click": true, "order": 8 },
            "/input/north": { "type": "button", "side": "left", "click": true, "order": 3 },
            "/input/south": { "type": "button", "side": "left", "click": true, "order": 4 },
            "/input/a": { "type": "button", "side": "right", "click": true, "order": 4 },
            "/input/b": { "type": "button", "side": "right", "click": true, "order": 3 },
            "/input/skeleton/left": { "type": "skeleton", "side": "left" },
            "/pose/raw": { "type": "pose" }, "/pose/tip": { "type": "pose" }
        })
    }

    /// Where `action` is bound: each source's path and input.
    fn bound(binding: &str, action: &str) -> Vec<(String, String)> {
        let b: Value = serde_json::from_str(binding).unwrap();
        let mut out = Vec::new();
        for set in b["bindings"].as_object().unwrap().values() {
            for source in set["sources"].as_array().into_iter().flatten() {
                for (input, to) in source["inputs"].as_object().unwrap() {
                    if to["output"] == action {
                        out.push((source["path"].as_str().unwrap().to_owned(), input.clone()));
                    }
                }
            }
            for pose in set["poses"].as_array().into_iter().flatten().filter(|p| p["output"] == action) {
                out.push((pose["path"].as_str().unwrap().to_owned(), "pose".into()));
            }
        }
        out
    }

    fn one(path: &str, input: &str) -> Vec<(String, String)> {
        vec![(path.into(), input.into())]
    }

    /// The next new headset: N4N0's menus are pointed at, pressed, scrolled and follow VRChat's on its first day, whether its driver answers for it or not.
    #[test]
    fn a_controller_nobody_knows_yet_has_its_buttons() {
        for remapping in [false, true] {
            let (name, b) = binding(&profile("tomorrow_controller", remapping, tomorrow())).unwrap();
            assert_eq!(name, "tomorrow_controller");
            assert_eq!(serde_json::from_str::<Value>(&b).unwrap()["controller_type"], "tomorrow_controller");
            assert_eq!(bound(&b, "/actions/panel/in/laser_left"), one("/user/hand/left/pose/tip", "pose"));
            assert_eq!(bound(&b, "/actions/menu/in/press_right"), one("/user/hand/right/input/trigger_sensor", "click"));
            assert_eq!(bound(&b, "/actions/panel/in/grab_left"), one("/user/hand/left/input/squeeze", "click"));
            assert_eq!(bound(&b, "/actions/walk/in/move_left"), one("/user/hand/left/input/stick", "position"));
            assert_eq!(bound(&b, "/actions/orbit/in/menu_left"), one("/user/hand/left/input/north", "click"));
            assert_eq!(bound(&b, "/actions/buttons/in/lower_left"), one("/user/hand/left/input/south", "click"));
            assert_eq!(bound(&b, "/actions/orbit/in/menu_right"), one("/user/hand/right/input/b", "click"));
            assert!(!b.contains("/input/home") && !b.contains("/input/x\"") && !b.contains("/input/joystick"), "nothing it does not have: {b}");
        }
    }

    /// The least a controller has, with no word from its driver: a trigger that presses and one pad that scrolls. Nothing is bound to what is not there.
    #[test]
    fn a_trigger_and_a_pad_are_enough() {
        let least = json!({ "/input/trigger": { "type": "button", "click": true }, "/input/pad": { "type": "trackpad", "click": true }, "/pose/raw": {} });
        let (_, b) = binding(&profile("least", false, least.clone())).unwrap();
        assert_eq!(bound(&b, "/actions/menu/in/press_left"), one("/user/hand/left/input/trigger", "click"));
        assert!(bound(&b, "/actions/menu/in/pull_left").is_empty());
        assert_eq!(bound(&b, "/actions/small_view/in/stick_left"), one("/user/hand/left/input/pad", "position"));
        assert_eq!(bound(&b, "/actions/panel/in/laser_right"), one("/user/hand/right/pose/raw", "pose"));
        assert!(bound(&b, "/actions/panel/in/grab_left").is_empty() && bound(&b, "/actions/orbit/in/menu_left").is_empty());
        // Its driver answers for it (a hand without a controller): that is better than half a binding.
        assert_eq!(binding(&profile("least", true, least)), None);
        // No hand's controller, one that is known, a name that is no file's.
        let mut tracker = profile("made_up_tracker", false, tomorrow());
        tracker["device_class"] = "TrackedDeviceClass_GenericTracker".into();
        assert_eq!(binding(&tracker), None);
        let mut gamepad = tomorrow();
        gamepad.as_object_mut().unwrap().retain(|path, _| !path.starts_with("/pose/"));
        assert_eq!(binding(&profile("made_up_gamepad", false, gamepad)), None);
        for name in ["frame_controller", "../../evil", ""] {
            assert_eq!(binding(&profile(name, false, tomorrow())), None, "{name}");
        }
    }

    #[test]
    fn a_squeezed_grip_grabs_as_an_index_s() {
        let mut inputs = tomorrow();
        inputs["/input/squeeze"] = json!({ "type": "trigger", "force": true });
        let (_, b) = binding(&profile("squeezed", false, inputs)).unwrap();
        assert_eq!(bound(&b, "/actions/panel/in/grab_left"), one("/user/hand/left/input/squeeze", "grab"));
    }

    /// From the driver's folder to the manifest SteamVR reads; gone from it with the driver.
    #[test]
    fn a_new_driver_s_controller_is_in_the_manifest_while_the_driver_is_there() {
        let dir = std::env::temp_dir().join(format!("n4n0-unknown-controller-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (driver, ours) = (dir.join("made_up"), dir.join("SteamVR"));
        std::fs::create_dir_all(driver.join("resources/input")).unwrap();
        std::fs::write(driver.join("resources/input/profile.json"), format!("\u{feff}{}", profile("tomorrow_controller", true, tomorrow()))).unwrap();
        std::fs::write(driver.join("resources/input/broken.json"), "{").unwrap();
        let named = |ours: &Path| {
            let manifest: Value = serde_json::from_str(&std::fs::read_to_string(ours.join("actions.json")).unwrap()).unwrap();
            manifest["default_bindings"].as_array().unwrap().iter().map(|b| (b["controller_type"].as_str().unwrap().to_owned(), b["binding_url"].as_str().unwrap().to_owned())).collect::<Vec<_>>()
        };
        let made = described([dir.join("not_there"), driver]);
        assert_eq!(made.len(), 1);
        write_manifest_with(&ours, &made).unwrap();
        let list = named(&ours);
        assert_eq!(list.len(), CONTROLLERS.len() + 1);
        let (_, file) = list.iter().find(|(c, _)| c == "tomorrow_controller").expect("SteamVR is told of it");
        assert_eq!(std::fs::read_to_string(ours.join(file)).unwrap(), made[0].1);
        write_manifest_with(&ours, &[]).unwrap();
        assert_eq!(named(&ours).len(), CONTROLLERS.len());
        assert!(!ours.join(file).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
