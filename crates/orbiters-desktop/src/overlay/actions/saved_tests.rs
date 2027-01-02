use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Default)]
struct Kept(RefCell<BTreeMap<(String, String), String>>);

impl Settings for Kept {
    fn text(&self, section: &str, key: &str) -> Option<String> {
        self.0.borrow().get(&(section.into(), key.into())).cloned()
    }
    fn set_text(&self, section: &str, key: &str, value: &str) {
        self.0.borrow_mut().insert((section.into(), key.into()), value.into());
    }
    fn remove(&self, section: &str, key: &str) {
        self.0.borrow_mut().remove(&(section.into(), key.into()));
    }
}

const TOUCH: &str = "oculus_touch";

/// A folder with what N4N0 writes for SteamVR, and SteamVR's settings, empty.
struct Case {
    dir: PathBuf,
    kept: Kept,
}

impl Case {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("n4n0-saved-bindings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_manifest(&dir).unwrap();
        Self { dir, kept: Kept::default() }
    }
    fn ours(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.dir.join("bindings_oculus_touch.json")).unwrap()).unwrap()
    }
    /// The person's settings name `file`, holding `binding`.
    fn saves(&self, file: &Path, binding: &Value) -> String {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, binding.to_string()).unwrap();
        let url = format!("file:///{}", file.to_string_lossy().replace('\\', "/"));
        for what in ["CurrentURL", "AutosaveURL"] {
            self.kept.set_text(APP_KEY, &setting(TOUCH, what), &url);
        }
        url
    }
    fn starts(&self) {
        write_manifest(&self.dir).unwrap();
        keep_whole(&self.kept, &self.dir, None, &[APP_KEY.to_owned()]);
    }
    fn address(&self, what: &str) -> Option<String> {
        self.kept.text(APP_KEY, &setting(TOUCH, what))
    }
    /// What SteamVR's page shows as current: the address in use (the manifest's default with none saved) when it is one the page lists.
    fn shown_as_current(&self) -> Option<PathBuf> {
        let manifest: Value = serde_json::from_str(&std::fs::read_to_string(self.dir.join("actions.json")).unwrap()).unwrap();
        let default = manifest["default_bindings"].as_array().unwrap().iter().find(|b| b["controller_type"] == TOUCH).unwrap();
        let listed = self.dir.join(default["binding_url"].as_str().unwrap());
        match self.address("CurrentURL") {
            None => Some(listed),
            Some(url) => local_file_path(&url).map(PathBuf::from).filter(|file| *file == listed),
        }
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// SteamVR's autosave of our defaults as it was on Enzo's computer: sources with empty parameters, the sets of early November, triggers without their pull
/// and the joystick's old double press, completed since in our folder.
fn an_old_copy(case: &Case) -> Value {
    let mut copy = case.ours();
    copy["app_key"] = "cc.orbiters.n4n0".into();
    copy["options"] = serde_json::json!({});
    copy["simulated_actions"] = serde_json::json!([]);
    let sets = copy["bindings"].as_object_mut().unwrap();
    sets.retain(|set, _| set != "/actions/space" && set != "/actions/orbit_hold");
    for (_, set) in sets.iter_mut() {
        set["skeleton"] = serde_json::json!([]);
        for source in set["sources"].as_array_mut().unwrap() {
            source["parameters"] = serde_json::json!({});
        }
    }
    for source in sets["/actions/menu"]["sources"].as_array_mut().unwrap() {
        source["inputs"].as_object_mut().unwrap().remove("pull");
    }
    sets["/actions/menu"]["sources"].as_array_mut().unwrap().push(serde_json::json!({ "path": "/user/hand/left/input/joystick", "mode": "button",
        "inputs": { "double": { "output": OPEN_ACTION } } }));
    copy
}

/// Row 42: SteamVR's page showed no current binding, because the one in use was a copy of our defaults at an address the page does not list.
#[test]
fn a_saved_copy_of_our_defaults_is_let_go_and_ours_is_current() {
    let case = Case::new("copy");
    let merged = case.dir.join("merged_bindings_oculus_touch.json");
    let url = case.saves(&merged, &an_old_copy(&case));
    case.kept.set_text(APP_KEY, &setting(TOUCH, "PreviousURL"), &url);
    assert_eq!(case.shown_as_current(), None, "what Enzo saw");
    case.starts();
    assert_eq!(case.shown_as_current(), Some(case.dir.join("bindings_oculus_touch.json")));
    assert_eq!(KEPT.map(|what| case.address(what)), [None, None, None], "no address of ours is left");
    assert!(!merged.exists() && !yours(&case.dir, TOUCH).exists());
    assert_eq!(in_use(&case.kept, &case.dir, TOUCH), "N4N0's own: bindings_oculus_touch.json");
    case.starts();
    assert_eq!(case.shown_as_current(), Some(case.dir.join("bindings_oculus_touch.json")), "and the next start changes nothing");
}

/// After "Activate" on that page: SteamVR takes the address in use away and keeps ours as the one before.
#[test]
fn addresses_left_after_activate_go_too() {
    let case = Case::new("activated");
    let url = case.saves(&case.dir.join("merged_bindings_oculus_touch.json"), &an_old_copy(&case));
    case.kept.set_text(APP_KEY, &setting(TOUCH, "PreviousURL"), &url);
    case.kept.remove(APP_KEY, &setting(TOUCH, "CurrentURL"));
    case.starts();
    assert_eq!(KEPT.map(|what| case.address(what)), [None, None, None]);
}

#[test]
fn a_binding_someone_made_stays_theirs_and_is_current() {
    let case = Case::new("theirs");
    let mut theirs = an_old_copy(&case);
    // They moved the space: the stick of the left hand grabs the Orbiters panel, the grip no longer does.
    theirs["bindings"]["/actions/panel"]["sources"][0] = serde_json::json!({ "path": "/user/hand/left/input/joystick", "mode": "button",
        "inputs": { "click": { "output": "/actions/panel/in/grab_left" } } });
    let theirs_file = case.dir.join("elsewhere/theirs.json");
    case.saves(&theirs_file, &theirs);
    case.starts();
    assert_eq!(case.shown_as_current(), Some(yours(&case.dir, TOUCH)), "listed by the page, and in use");
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(yours(&case.dir, TOUCH)).unwrap()).unwrap();
    assert_eq!(kept["bindings"]["/actions/panel"]["sources"][0]["path"], "/user/hand/left/input/joystick", "what they chose");
    assert!(kept["bindings"]["/actions/space"].is_object(), "completed");
    let trigger = &kept["bindings"]["/actions/menu"]["sources"][0];
    assert_eq!((&trigger["inputs"]["click"]["output"], &trigger["inputs"]["pull"]["output"]), (&"/actions/menu/in/press_left".into(), &"/actions/menu/in/pull_left".into()));
    assert!(theirs_file.exists(), "their file is not touched");
    assert!(in_use(&case.kept, &case.dir, TOUCH).contains("yours_oculus_touch.json"));

    // A later version's new set reaches it too.
    let mut older = kept.clone();
    older["bindings"].as_object_mut().unwrap().remove("/actions/grip");
    std::fs::write(yours(&case.dir, TOUCH), older.to_string()).unwrap();
    case.starts();
    let again: Value = serde_json::from_str(&std::fs::read_to_string(yours(&case.dir, TOUCH)).unwrap()).unwrap();
    assert!(again["bindings"]["/actions/grip"].is_object());
    assert_eq!(again["bindings"]["/actions/panel"], kept["bindings"]["/actions/panel"]);
}

/// The merged copies of someone's own binding, from the versions before: the same, from our folder.
#[test]
fn an_earlier_completed_copy_of_someones_binding_stays_theirs() {
    let case = Case::new("merged-theirs");
    let mut theirs = case.ours();
    theirs["bindings"]["/actions/panel"]["sources"].as_array_mut().unwrap().remove(0);
    case.saves(&case.dir.join("merged_bindings_oculus_touch.json"), &theirs);
    case.starts();
    assert_eq!(case.shown_as_current(), Some(yours(&case.dir, TOUCH)), "a grip taken away is a choice");
    assert_eq!(case.address("CurrentURL"), None);
}

#[test]
fn a_whole_binding_kept_elsewhere_is_left_alone() {
    let case = Case::new("whole");
    let mut theirs = case.ours();
    theirs["bindings"]["/actions/walk"]["sources"][0]["parameters"] = serde_json::json!({ "deadzone_pct": "20" });
    let url = case.saves(&case.dir.join("elsewhere/whole.json"), &theirs);
    case.starts();
    assert_eq!(case.address("CurrentURL"), Some(url));
    assert!(!yours(&case.dir, TOUCH).exists());
}

#[test]
fn every_controller_s_own_defaults_hold_nothing_chosen() {
    for (controller, input, mode) in CONTROLLERS {
        let ours = bindings(controller, input, mode);
        assert!(nothing_chosen(&ours, &ours), "{controller}");
        assert_eq!(whole_binding(&ours, &ours, true), None, "{controller}: whole as it is");
    }
}

/// Batch 1233 bound two presses of each grip to an action of the space's own; they are a setting since batch 1235.
#[test]
fn the_grips_let_go_of_the_old_space_drag_and_another_button_keeps_it() {
    let ours = bindings(TOUCH, "joystick", "joystick");
    let mut old: Value = serde_json::from_str(&ours).unwrap();
    old["bindings"].as_object_mut().unwrap().remove("/actions/buttons");
    let twice = |path: &str, hand: &str| serde_json::json!({ "path": format!("/user/hand/{hand}/input/{path}"), "mode": "button", "inputs": { "click": { "output": format!("/actions/space/in/drag_twice_{hand}") } } });
    old["bindings"]["/actions/space"] = serde_json::json!({ "sources": [twice("grip", "left"), twice("grip", "right")] });
    assert!(nothing_chosen(&old.to_string(), &ours), "a copy of the old defaults is no choice");
    let whole: Value = serde_json::from_str(&whole_binding(&old.to_string(), &ours, true).unwrap()).unwrap();
    assert_eq!(whole["bindings"]["/actions/space"]["sources"], serde_json::json!([]));
    assert!(!whole["bindings"]["/actions/buttons"]["sources"].as_array().unwrap().is_empty(), "the buttons to choose from come whole");

    old["bindings"]["/actions/space"] = serde_json::json!({ "sources": [twice("grip", "left"), twice("a", "right")] });
    let whole: Value = serde_json::from_str(&whole_binding(&old.to_string(), &ours, true).unwrap()).unwrap();
    let left = whole["bindings"]["/actions/space"]["sources"].as_array().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["inputs"]["click"]["output"], "/actions/space/in/drag_right", "held, it drags");
}

/// Batch 1332: a binding someone made before fingers touched the menus gets the hands' skeletons and their buzz whole, with nothing to do, and keeps its own.
#[test]
fn a_binding_from_before_the_fingers_gets_them_whole() {
    for (controller, input, mode) in CONTROLLERS {
        let ours = bindings(controller, input, mode);
        let mut theirs: Value = serde_json::from_str(&ours).unwrap();
        theirs["bindings"].as_object_mut().unwrap().remove("/actions/fingers");
        theirs["bindings"]["/actions/walk"]["sources"][0]["parameters"] = serde_json::json!({ "deadzone_pct": "20" });
        let whole: Value = serde_json::from_str(&whole_binding(&theirs.to_string(), &ours, false).unwrap()).unwrap();
        let defaults: Value = serde_json::from_str(&ours).unwrap();
        assert_eq!(whole["bindings"]["/actions/fingers"], defaults["bindings"]["/actions/fingers"], "{controller}");
        assert_eq!(whole["bindings"]["/actions/walk"], theirs["bindings"]["/actions/walk"], "{controller}: theirs stays");
        assert!(!whole["bindings"]["/actions/fingers"]["haptics"].as_array().unwrap().is_empty());
    }
}
