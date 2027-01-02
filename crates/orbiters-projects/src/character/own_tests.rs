//! The avatar's own toggles and sliders, and what they make of it: VRCFury's, those of its controllers and menus, and Modular Avatar's;
//! and shapes that follow those of another mesh. Everything is made up.
use super::shapes_tests::project;
use super::*;
use std::fs;

const FILE: &str = "Assets/Model.prefab";

/// A made-up avatar: `Head` is its body, `Hidden` a coat that is off, and both have the same shapes.
struct Made {
    _d: tempfile::TempDir,
    s: Source,
}

impl Made {
    fn new() -> Self {
        let (d, s) = project();
        Self { _d: d, s }
    }
    /// Components on objects, as the files have them.
    fn with(self, more: &str) -> Self {
        let file = self.s.project.join(FILE);
        fs::write(&file, fs::read_to_string(&file).unwrap() + more).unwrap();
        self
    }
    fn says(self, from: &str, to: &str) -> Self {
        let file = self.s.project.join(FILE);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(from), "{from}");
        fs::write(&file, text.replace(from, to)).unwrap();
        self
    }
    fn file(self, name: &str, guid: char, text: &str) -> Self {
        let dir = self.s.project.join("Assets");
        fs::write(dir.join(name), text).unwrap();
        fs::write(dir.join(format!("{name}.meta")), format!("guid: {}\n", guid.to_string().repeat(32))).unwrap();
        self
    }
    fn menu(&self, set: &[(&str, f32)]) -> Menu {
        menu(&self.s, &wants(set), &Limits::default()).unwrap()
    }
    /// The meshes that are there and the shapes each has on, read anew and then from what was kept.
    fn is(&self, set: &[(&str, f32)]) -> Vec<(String, Vec<(String, f32)>)> {
        let now = load_as(&self.s, &wants(set), &Limits::default()).unwrap();
        let kept = load_as(&self.s, &wants(set), &Limits::default()).unwrap();
        assert!(kept.character.write().unwrap() == now.character.write().unwrap());
        let on = |m: &Mesh| m.shapes.iter().filter(|s| s.weight != 0.).map(|s| (s.name.clone(), (s.weight * 100.).round())).collect();
        now.character.meshes.iter().map(|m| (m.name.clone(), on(m))).collect()
    }
    fn color(&self, set: &[(&str, f32)]) -> [f32; 4] {
        let c = load_as(&self.s, &wants(set), &Limits::default()).unwrap().character;
        let m = c.meshes.iter().find(|m| m.name == "Head").unwrap();
        c.materials[m.submeshes[0].material].color
    }
}

fn wants(set: &[(&str, f32)]) -> Wearing {
    let mut w = Wearing::default();
    w.set = set.iter().map(|(n, v)| (n.to_string(), *v)).collect();
    w
}
fn control<'m>(m: &'m Menu, name: &str) -> &'m Control {
    m.controls.iter().find(|c| c.path.last().is_some_and(|n| n == name)).unwrap_or_else(|| panic!("no {name} in {:?}", m.controls))
}
/// What is on of a mesh beside what the avatar was saved with.
fn on<'a>(is: &'a [(String, Vec<(String, f32)>)], mesh: &str) -> Vec<(&'a str, f32)> {
    let shapes = &is.iter().find(|m| m.0 == mesh).unwrap_or_else(|| panic!("no {mesh}")).1;
    let mut on: Vec<_> = shapes.iter().map(|(n, w)| (n.as_str(), *w)).filter(|s| ![("Hips wide", 25.), ("Long nails", 100.)].contains(s)).collect();
    // (The made-up body has two of one name, as some have: both are that shape.)
    let mut seen = vec![];
    on.retain(|s| !seen.contains(s) && { seen.push(*s); true });
    on
}
fn names(is: &[(String, Vec<(String, f32)>)]) -> Vec<&str> {
    is.iter().map(|m| m.0.as_str()).collect()
}

/// One of VRCFury's components, on an object.
fn fury(key: i64, on: i64, class: &str, data: &str, actions: &[(&str, &str)]) -> String {
    let mut text = format!("--- !u!114 &{key}\nMonoBehaviour:\n  m_GameObject: {{fileID: {on}}}\n  m_Enabled: 1\n  content: {{rid: 1}}\n  references:\n    RefIds:\n    - rid: 1\n      type: {{class: {class}, asm: VRCFury}}\n      data:\n{data}");
    if !actions.is_empty() {
        text += "        state:\n          actions:\n";
        (0..actions.len()).for_each(|i| text += &format!("          - rid: {}\n", i + 2));
    }
    for (i, (class, data)) in actions.iter().enumerate() {
        text += &format!("    - rid: {}\n      type: {{class: {class}, asm: VRCFury}}\n      data:\n", i + 2);
        data.split(';').for_each(|line| text += &format!("        {}\n", line.trim()));
    }
    text
}

const COAT: (&str, &str) = ("ObjectToggleAction", "obj: {fileID: 111}; mode: 0");
const BELLY: (&str, &str) = ("BlendShapeAction", "blendShape: Belly; blendShapeValue: 60; allRenderers: 0; renderer: {fileID: 310}");

/// A toggle brings its coat, makes the body under it thinner and paints it, and of two that exclude each other one alone is on.
#[test]
fn a_toggle_changes_all_it_says() {
    let paint = ("MaterialAction", "renderer: {fileID: 310}; materialIndex: 0; mat: {fileID: 2100000, guid: cccccccccccccccccccccccccccccccc}");
    let tag = "        enableExclusiveTag: 1\n        exclusiveTag: outfit\n";
    let m = Made::new()
        .with(&fury(601, 100, "Toggle", &format!("        name: Outfits/Coat\n{tag}"), &[COAT, BELLY, paint]))
        .with(&fury(602, 100, "Toggle", &format!("        name: Outfits/Nails\n        defaultOn: 1\n{tag}"), &[("BlendShapeAction", "blendShape: Hips wide; blendShapeValue: 80; allRenderers: 1")]))
        .with(&fury(604, 100, "Toggle", "        name: Another body\n", &[("BlendShapeAction", "blendShape: Of another body; blendShapeValue: 80; allRenderers: 0; renderer: {fileID: 310}")]))
        .with(&fury(605, 100, "Toggle", "        name: Smile\n", &[("BlendShapeAction", "blendShape: Smile; blendShapeValue: 80; allRenderers: 0; renderer: {fileID: 310}")]))
        .with(&fury(603, 100, "Toggle", "        name: Sound\n", &[("WorldDropAction", "obj: {fileID: 111}")]))
        .file("Blue.mat", 'c', "--- !u!21 &2100000\nMaterial:\n  m_Name: Blue\n  m_SavedProperties:\n    m_Colors:\n    - _Color: {r: 0, g: 0, b: 1, a: 1}\n");
    let menu = m.menu(&[]);
    let (coat, nails) = (control(&menu, "Coat"), control(&menu, "Nails"));
    assert_eq!((coat.path.len(), coat.kind, coat.now, coat.reads), (2, Kind::Switch, 0., Reads::Whole));
    assert!(coat.shows.objects == 1 && coat.shows.shapes >= 1 && coat.shows.materials == 1, "{:?}", coat.shows);
    assert_eq!((nails.now, nails.reads), (1., Reads::Whole));
    assert_eq!(control(&menu, "Sound").reads, Reads::Not);
    // A shape the body has not, and one that N4N0's own animations move: they would be pressed and nothing would happen.
    assert_eq!((control(&menu, "Another body").reads, control(&menu, "Smile").reads), (Reads::Unseen, Reads::Unseen));
    // The one that goes is set as well, as the game does.
    let brought = |of: &[super::menu::Brought]| of.iter().map(|b| (b.param.clone(), b.to, b.own)).collect::<Vec<_>>();
    assert_eq!((brought(&coat.brings.on), brought(&coat.brings.off)), (vec![(nails.param.clone(), 0., 1.)], vec![]));
    assert_eq!((brought(&nails.brings.on), brought(&nails.brings.off)), (vec![(coat.param.clone(), 0., 0.)], vec![]));
    let before = m.is(&[]);
    assert_eq!((names(&before), on(&before, "Head")), (vec!["Head"], vec![("Hips wide", 80.)]));
    let after = m.is(&[(&coat.param, 1.), (&nails.param, 0.)]);
    assert_eq!((names(&after), on(&after, "Head")), (vec!["Head", "Hidden"], vec![("Belly", 60.)]));
    assert!(m.color(&[(&coat.param, 1.)])[2] > 0.9 && m.color(&[(&coat.param, 1.)])[0] < 0.1);
    let is_on = m.menu(&[(&coat.param, 1.)]);
    assert_eq!(control(&is_on, "Coat").now, 1.);
    // Which parts it puts on and takes off is known before anything is read for it.
    assert_eq!((&coat.parts[..], &control(&is_on, "Coat").parts[..]), (&[("Hidden".to_owned(), true)][..], &[("Hidden".to_owned(), false)][..]));
    let coat_s = |set: &[(&str, f32)]| load_as(&m.s, &wants(set), &Limits::default()).unwrap().parts.into_iter().find(|p| p.name == "Hidden").map(|p| (p.worn, p.told));
    assert_eq!((coat_s(&[]), coat_s(&[(&coat.param, 1.)])), (Some((false, false)), Some((true, true))));
}

fn clip(curves: &[(&str, i64, &str, &[(f32, f32)])]) -> String {
    let mut text = String::from("--- !u!74 &7400000\nAnimationClip:\n  m_AnimationClipSettings:\n    m_LoopTime: 0\n  m_FloatCurves:\n");
    for (path, class, attribute, keys) in curves {
        text += "  - curve:\n      m_Curve:\n";
        keys.iter().enumerate().for_each(|(i, (t, v))| {
            let slope = |a: &(f32, f32), b: &(f32, f32)| (b.1 - a.1) / (b.0 - a.0);
            let (a, b) = (keys.get(i.wrapping_sub(1)).map_or(0., |k| slope(k, &keys[i])), keys.get(i + 1).map_or(0., |k| slope(&keys[i], k)));
            text += &format!("      - time: {t}\n        value: {v}\n        inSlope: {a}\n        outSlope: {b}\n");
        });
        text += &format!("    path: {path}\n    classID: {class}\n    attribute: {attribute}\n");
    }
    text
}
fn menu_of(controls: &[(&str, i64, &str)]) -> String {
    let mut text = String::from("--- !u!114 &11400000\nMonoBehaviour:\n  controls:\n");
    for (name, kind, param) in controls {
        text += &format!("  - name: {name}\n    type: {kind}\n    value: 1\n");
        text += &if *kind > 200 { format!("    parameter: {{name: }}\n    subParameters:\n    - name: {param}\n") } else { format!("    parameter:\n      name: {param}\n    subParameters: []\n") };
    }
    text
}
/// A layer that is in its second state while a parameter is on, and one that is as far in a tree of two clips as another says.
fn controller(switch: &str, slider: &str, off: char, on: char, low: char, high: char) -> String {
    let guid = |c: char| c.to_string().repeat(32);
    format!(
        r#"--- !u!91 &9100000
AnimatorController:
  m_AnimatorParameters:
  - m_Name: {switch}
    m_Type: 4
    m_DefaultBool: 0
  - m_Name: {slider}
    m_Type: 1
    m_DefaultFloat: 0
  m_AnimatorLayers:
  - m_StateMachine: {{fileID: 1}}
  - m_StateMachine: {{fileID: 10}}
    m_DefaultWeight: 1
--- !u!1107 &1
AnimatorStateMachine:
  m_DefaultState: {{fileID: 2}}
  m_ChildStates:
  - m_State: {{fileID: 2}}
  m_ChildStateMachines:
  - m_StateMachine: {{fileID: 7}}
--- !u!1102 &2
AnimatorState:
  m_Motion: {{fileID: 7400000, guid: {}}}
  m_Transitions:
  - {{fileID: 3}}
--- !u!1101 &3
AnimatorStateTransition:
  m_Conditions:
  - m_ConditionMode: 1
    m_ConditionEvent: {switch}
  m_DstStateMachine: {{fileID: 7}}
--- !u!1107 &7
AnimatorStateMachine:
  m_DefaultState: {{fileID: 4}}
  m_ChildStates:
  - m_State: {{fileID: 4}}
--- !u!1102 &4
AnimatorState:
  m_Motion: {{fileID: 7400000, guid: {}}}
  m_Transitions:
  - {{fileID: 5}}
--- !u!1101 &5
AnimatorStateTransition:
  m_Conditions:
  - m_ConditionMode: 2
    m_ConditionEvent: {switch}
  m_DstState: {{fileID: 2}}
--- !u!1107 &10
AnimatorStateMachine:
  m_DefaultState: {{fileID: 11}}
--- !u!1102 &11
AnimatorState:
  m_Motion: {{fileID: 12}}
--- !u!206 &12
BlendTree:
  m_BlendType: 0
  m_BlendParameter: {slider}
  m_Childs:
  - m_Motion: {{fileID: 7400000, guid: {}}}
    m_Threshold: 0
  - m_Motion: {{fileID: 7400000, guid: {}}}
    m_Threshold: 1
"#,
        guid(off), guid(on), guid(low), guid(high)
    )
}
const HEAD: &str = "Coat/Hips/Head";

/// The avatar's own controller: a switch through a machine within another, a slider that mixes two clips, and a colour it turns.
#[test]
fn the_avatar_s_own_controller_and_menu() {
    let m = Made::new()
        .says("  customEyeLookSettings:\n", "  expressionsMenu: {fileID: 11400000, guid: 99999999999999999999999999999999}\n  baseAnimationLayers:\n  - type: 5\n    animatorController: {fileID: 9100000, guid: 33333333333333333333333333333333}\n  customEyeLookSettings:\n")
        .says("{fileID: 10303, guid: 0000000000000000f000000000000000, type: 0}", "{fileID: 2100000, guid: cccccccccccccccccccccccccccccccc, type: 2}")
        .file("Menu.asset", '9', &menu_of(&[("<b>Coat</b>", 102, "Show"), ("Tummy", 203, "Much"), ("Nobody asks", 102, "Other"), ("Voice", 102, "Viseme")]))
        .file("FX.controller", '3', &controller("Show", "Much", '4', '6', '7', '8'))
        .file("Off.anim", '4', &clip(&[("Hidden", 1, "m_IsActive", &[(0., 0.)])]))
        .file("On.anim", '6', &clip(&[("Hidden", 1, "m_IsActive", &[(0., 1.)]), (HEAD, 137, "material._Color.r", &[(0., 0.5)]), (HEAD, 137, "material._Unknown", &[(0., 1.)])]))
        .file("Low.anim", '7', &clip(&[(HEAD, 137, "blendShape.Belly", &[(0., 10.)])]))
        .file("High.anim", '8', &clip(&[(HEAD, 137, "blendShape.Belly", &[(0., 90.)])]))
        .file("Red.mat", 'c', "--- !u!21 &2100000\nMaterial:\n  m_Name: Red\n  m_SavedProperties:\n    m_Colors:\n    - _Color: {r: 1, g: 0, b: 0, a: 1}\n");
    let menu = m.menu(&[]);
    assert_eq!(menu.layers, (2, 0));
    let (coat, tummy) = (control(&menu, "Coat"), control(&menu, "Tummy"));
    assert_eq!((coat.reads, tummy.reads, tummy.kind), (Reads::Whole, Reads::Whole, Kind::Slider));
    assert!(coat.shows.objects == 1 && coat.shows.numbers >= 1 && tummy.shows.shapes == 1);
    assert_eq!((control(&menu, "Nobody asks").reads, control(&menu, "Voice").reads), (Reads::Unseen, Reads::Unseen));
    let before = m.is(&[]);
    assert_eq!((names(&before), on(&before, "Head")), (vec!["Head"], vec![("Belly", 10.)]));
    let after = m.is(&[("Show", 1.), ("Much", 0.5)]);
    assert_eq!((names(&after), on(&after, "Head")), (vec!["Head", "Hidden"], vec![("Belly", 50.)]));
    let (red, half) = (m.color(&[]), m.color(&[("Show", 1.)]));
    assert!(red[0] > 0.99 && (half[0] - 0.5).abs() < 0.02, "{red:?} {half:?}");
    // A number its material's shader has no use for: pressed, nothing would happen.
    let m = m.file("On.anim", '6', &clip(&[(HEAD, 137, "material._Unknown", &[(0., 1.)])])).file("Off.anim", '4', &clip(&[(HEAD, 137, "material._Unknown", &[(0., 0.)])]));
    assert_eq!(control(&m.menu(&[]), "Coat").reads, Reads::Unseen);
}

/// A state that sets a parameter once it is entered: what somebody sets by hand after that stays, and who presses the switch gets both.
#[test]
fn what_is_set_by_hand_stays_whatever_a_state_sets() {
    let sets = "  m_StateMachineBehaviours:\n  - {fileID: 40}\n";
    let states = controller("Show", "Much", '4', '6', '7', '8').replace("--- !u!1102 &4\nAnimatorState:\n", &format!("--- !u!1102 &4\nAnimatorState:\n{sets}"))
        + "--- !u!114 &40\nMonoBehaviour:\n  parameters:\n  - type: 0\n    name: Much\n    value: 0.75\n";
    let m = Made::new()
        .says("  customEyeLookSettings:\n", "  expressionsMenu: {fileID: 11400000, guid: 99999999999999999999999999999999}\n  baseAnimationLayers:\n  - type: 5\n    animatorController: {fileID: 9100000, guid: 33333333333333333333333333333333}\n  customEyeLookSettings:\n")
        .file("Menu.asset", '9', &menu_of(&[("Coat", 102, "Show"), ("Tummy", 203, "Much")]))
        .file("FX.controller", '3', &states)
        .file("Off.anim", '4', &clip(&[("Hidden", 1, "m_IsActive", &[(0., 0.)])]))
        .file("On.anim", '6', &clip(&[("Hidden", 1, "m_IsActive", &[(0., 1.)])]))
        .file("Low.anim", '7', &clip(&[(HEAD, 137, "blendShape.Belly", &[(0., 10.)])]))
        .file("High.anim", '8', &clip(&[(HEAD, 137, "blendShape.Belly", &[(0., 90.)])]));
    let belly = |set: &[(&str, f32)]| on(&m.is(set), "Head").first().map(|s| s.1);
    assert_eq!((belly(&[("Show", 1.), ("Much", 0.)]), belly(&[("Show", 1.), ("Much", 0.5)])), (Some(10.), Some(50.)));
    let menu = m.menu(&[]);
    let (coat, tummy) = (control(&menu, "Coat"), control(&menu, "Tummy"));
    assert_eq!((coat.reads, coat.shows.shapes, tummy.reads), (Reads::Whole, 1, Reads::Whole));
    let brought = coat.brings.on.iter().map(|b| (b.param.as_str(), b.to, b.own)).collect::<Vec<_>>();
    assert_eq!((brought, coat.brings.off.len()), (vec![("Much", 0.75, 0.)], 0));
    // And with the coat on as it is set there, its slider moves the same.
    let menu = m.menu(&[("Show", 1.), ("Much", 0.75)]);
    assert_eq!((control(&menu, "Tummy").reads, control(&menu, "Tummy").shows.shapes, belly(&[("Show", 1.), ("Much", 0.75)])), (Reads::Whole, 1, Some(70.)));
}

/// A state that is left only far below where it is entered: with a slider between the two it stays as it is in the game.
#[test]
fn a_slider_moves_on_from_the_state_of_the_game() {
    let at = |mode: u8, than: f32| format!("  - m_ConditionMode: {mode}\n    m_ConditionEvent: Much\n    m_EventTreshold: {than}\n");
    let states = controller("Show", "Much", '4', '6', '7', '7')
        .replace("m_DefaultFloat: 0", "m_DefaultFloat: 0.85")
        .replace("  - m_ConditionMode: 1\n    m_ConditionEvent: Show\n", &at(3, 0.7))
        .replace("  - m_ConditionMode: 2\n    m_ConditionEvent: Show\n", &at(4, 0.3));
    let m = Made::new()
        .says("  customEyeLookSettings:\n", "  expressionsMenu: {fileID: 11400000, guid: 99999999999999999999999999999999}\n  baseAnimationLayers:\n  - type: 5\n    animatorController: {fileID: 9100000, guid: 33333333333333333333333333333333}\n  customEyeLookSettings:\n")
        .file("Menu.asset", '9', &menu_of(&[("Tummy", 203, "Much")]))
        .file("FX.controller", '3', &states)
        .file("Off.anim", '4', &clip(&[(HEAD, 137, "blendShape.Belly", &[(0., 10.)])]))
        .file("On.anim", '6', &clip(&[(HEAD, 137, "blendShape.Belly", &[(0., 90.)])]))
        .file("Low.anim", '7', &clip(&[("Hips", 1, "m_IsActive", &[(0., 1.)])]));
    let belly = |set: &[(&str, f32)]| on(&m.is(set), "Head").first().map(|s| s.1);
    assert_eq!((belly(&[]), belly(&[("Much", 0.5)]), belly(&[("Much", 0.1)])), (Some(90.), Some(90.), Some(10.)));
    let menu = m.menu(&[]);
    assert_eq!((control(&menu, "Tummy").reads, control(&menu, "Tummy").shows.shapes), (Reads::Whole, 1));
}

/// A controller that VRCFury merges: its paths begin at the object it is on, its parameters are its own, and it brings its menu.
#[test]
fn a_controller_that_is_merged_brings_its_menu() {
    let data = r#"        controllers:
        - controller:
            id: 33333333333333333333333333333333:9100000|Assets/FX.controller|FX
          type: 5
        menus:
        - menu:
            id: 99999999999999999999999999999999:11400000
          prefix: Clothes/More
        prms:
        - parameters:
            id: 22222222222222222222222222222222:11400000
        globalParams:
        - Much
"#;
    let m = Made::new()
        .with(&fury(601, 108, "FullController", data, &[]))
        .file("Params.asset", '2', "--- !u!114 &11400000\nMonoBehaviour:\n  parameters:\n  - name: Show\n    defaultValue: 1\n  - name: Much\n    defaultValue: 0\n")
        .file("Menu.asset", '9', &menu_of(&[("Coat", 102, "Show"), ("Tummy", 203, "Much")]))
        .file("FX.controller", '3', &controller("Show", "Much", '4', '6', '7', '8'))
        .file("Off.anim", '4', &clip(&[("Hips/Head", 137, "blendShape.Long nails", &[(0., 0.)])]))
        // (From there, and else from the root.)
        .file("On.anim", '6', &clip(&[("Hidden", 1, "m_IsActive", &[(0., 1.)])]))
        .file("Low.anim", '7', &clip(&[("Hips/Head", 137, "blendShape.Belly", &[(0., 0.)])]))
        .file("High.anim", '8', &clip(&[("Hips/Head", 137, "blendShape.Belly", &[(0., 0.), (1., 40.)])]));
    let menu = m.menu(&[]);
    let (coat, tummy) = (control(&menu, "Coat"), control(&menu, "Tummy"));
    assert_eq!(coat.path, ["Clothes", "More", "Coat"]);
    assert_eq!((coat.param.as_str(), coat.now, coat.reads), ("Show~Coat", 1., Reads::Whole));
    assert_eq!((tummy.param.as_str(), tummy.reads), ("Much", Reads::Whole));
    assert_eq!(names(&m.is(&[])), ["Head", "Hidden"]);
    let without = m.is(&[("Show~Coat", 0.), ("Much", 1.)]);
    assert_eq!(names(&without), ["Head"]);
    assert_eq!(on(&without, "Head"), [("Belly", 40.)]);
    assert!(!without[0].1.iter().any(|s| s.0 == "Long nails"));
}

/// Modular Avatar's: a menu item that brings a coat and takes the body under it away, one that is so while the coat is not there, and an
/// animator whose paths begin at its object.
#[test]
fn modular_avatar_s_own_rules() {
    let of = |key: i64, on: i64, data: &str| format!("--- !u!114 &{key}\nMonoBehaviour:\n  m_GameObject: {{fileID: {on}}}\n  m_Enabled: 1\n{data}");
    let item = "  Control:\n    name: \n    type: 102\n    value: 1\n    parameter:\n      name: \n  MenuSource: 0\n  isDefault: 0\n  automaticValue: 1\n  label: Warm coat\n";
    let toggle = "  m_inverted: 0\n  m_objects:\n  - Object:\n      referencePath: Hidden\n      targetObject: {fileID: 111}\n    Active: 1\n";
    let shapes = |inverted: u8, shape: &str, more: &str| format!("  m_inverted: {inverted}\n  m_shapes:\n  - Object:\n      referencePath: {HEAD}\n      targetObject: {{fileID: 0}}\n    ShapeName: {shape}\n{more}");
    let m = Made::new()
        .with(&of(601, 113, item))
        .with(&of(602, 113, toggle))
        .with(&of(603, 111, &shapes(0, "Belly", "    ChangeType: 0\n    Value: 3\n")))
        .with(&of(604, 111, &shapes(1, "Hips wide", "    ChangeType: 1\n    Value: 70\n")))
        .with(&of(605, 108, "  animator: {fileID: 9100000, guid: 33333333333333333333333333333333}\n  layerType: 5\n  pathMode: 0\n"))
        .with(&of(606, 108, "  menuToAppend: {fileID: 11400000, guid: 99999999999999999999999999999999}\n  installTargetMenu: {fileID: 0}\n"))
        .file("Menu.asset", '9', &menu_of(&[("Tummy", 203, "Much")]))
        .file("FX.controller", '3', &controller("Show", "Much", '4', '4', '7', '8'))
        .file("Off.anim", '4', &clip(&[("Hips", 1, "m_IsActive", &[(0., 1.)])]))
        .file("Low.anim", '7', &clip(&[("Hips/Head", 137, "blendShape.Long nails", &[(0., 100.)])]))
        .file("High.anim", '8', &clip(&[("Hips/Head", 137, "blendShape.Long nails", &[(0., 20.)])]));
    let menu = m.menu(&[]);
    let (coat, tummy) = (control(&menu, "Warm coat"), control(&menu, "Tummy"));
    assert_eq!((coat.now, coat.reads, tummy.reads), (0., Reads::Whole, Reads::Whole));
    assert!(coat.shows.objects == 1 && coat.shows.shapes == 2, "{:?}", coat.shows);
    let before = m.is(&[]);
    assert_eq!((names(&before), on(&before, "Head")), (vec!["Head"], vec![("Hips wide", 70.)]));
    let after = m.is(&[(&coat.param, 1.), ("Much", 1.)]);
    assert_eq!((names(&after), on(&after, "Head")), (vec!["Head", "Hidden"], vec![("Belly", 100.), ("Long nails", 20.)]));
}

/// What the avatar's logic changes of its PhysBones, and what it does not understand, is said.
#[test]
fn physics_and_what_is_not_understood() {
    let m = Made::new()
        .with(&fury(601, 100, "Toggle", "        name: Stiff\n", &[("AnimationClipAction", "clip: {id: 66666666666666666666666666666666:7400000}")]))
        .with(&fury(602, 100, "Toggle", "        name: Half\n", &[COAT, ("NobodyKnowsAction", "x: 1")]))
        .file("Stiff.anim", '6', "--- !u!74 &7400000\nAnimationClip:\n  m_FloatCurves:\n  - curve:\n      m_Curve:\n      - time: 0\n        value: 0\n    path: Hips\n    classID: 114\n    attribute: m_Enabled\n    script: {fileID: 1661641543, guid: 2a2c05204084d904aa4945ccff20d8e5, type: 3}\n");
    let menu = m.menu(&[]);
    assert_eq!((control(&menu, "Stiff").reads, control(&menu, "Stiff").shows.swings), (Reads::Whole, 1));
    assert_eq!((control(&menu, "Half").reads, control(&menu, "Half").shows.objects), (Reads::Part, 1));
    let swings = |set: &[(&str, f32)]| load_as(&m.s, &wants(set), &Limits::default()).unwrap().character.phys_bones.iter().filter(|p| p.enabled).count();
    assert_eq!((swings(&[]), swings(&[("Stiff~~0", 1.)])), (1, 0));
}

/// A garment has the shapes of the body it follows, whatever it was saved with: by names that are nearly the same, by another name, and
/// what somebody wants of the body by hand as well.
#[test]
fn a_garment_follows_the_body() {
    let (d, s) = project();
    let made = || Made { _d: tempfile::tempdir().unwrap(), s: s.clone() };
    let dir = s.project.join("Assets");
    // The coat is on, has a mesh of its own, and nothing of it is set.
    let m = made()
        .says("m_Name: Hidden\n  m_IsActive: 0", "m_Name: Hidden\n  m_IsActive: 1")
        .says("m_GameObject: {fileID: 111}\n  m_Enabled: 1\n  m_Mesh: {fileID: 4300000, guid: 55555555555555555555555555555555, type: 0}\n  m_BlendShapeWeights:\n  - 0\n  - 0\n  - 25\n  - 0\n  - 0\n  - 100\n", "m_GameObject: {fileID: 111}\n  m_Enabled: 1\n  m_Mesh: {fileID: 4300000, guid: 77777777777777777777777777777777, type: 0}\n  m_BlendShapeWeights:\n  - 5\n  - 0\n  - 0\n")
        .file("Coat.asset", '7', &super::shapes_tests::asset(&["Belly", "hipsWIDE", "Nails"]));
    let plain = fs::read_to_string(dir.join("Model.prefab")).unwrap();
    let coat = |m: &Made, set: &[(&str, f32)]| on(&m.is(set), "Hidden").iter().map(|(n, w)| ((*n).to_owned(), *w)).collect::<Vec<_>>();
    let is = |of: &[(&str, f32)]| of.iter().map(|(n, w)| ((*n).to_owned(), *w)).collect::<Vec<_>>();
    assert_eq!(coat(&m, &[]), is(&[("Belly", 5.)]));
    let link = "        baseObj: Head\n        includeAll: 1\n        exactMatch: 0\n        linkSkins:\n        - renderer: {fileID: 311}\n        excludes:\n        - name: Belly\n        includes:\n        - nameOnBase: Long nails\n          nameOnLinked: Nails\n";
    let m = m.with(&fury(601, 100, "BlendShapeLink", link, &[])).with(&fury(602, 100, "Toggle", "        name: Wide\n", &[("BlendShapeAction", "blendShape: Hips wide; blendShapeValue: 90; allRenderers: 0; renderer: {fileID: 310}")]));
    assert_eq!(coat(&m, &[]), is(&[("Belly", 5.), ("hipsWIDE", 25.), ("Nails", 100.)]));
    assert_eq!(coat(&m, &[("Wide~~0", 1.)]), is(&[("Belly", 5.), ("hipsWIDE", 90.), ("Nails", 100.)]));
    let mut by_hand = Wearing::default();
    by_hand.shapes = [("Head".to_owned(), [("Long nails".to_owned(), 30)].into())].into();
    let c = load_as(&m.s, &by_hand, &Limits::default()).unwrap().character;
    let nails = |mesh: &str, shape: &str| c.meshes.iter().find(|m| m.name == mesh).unwrap().shapes.iter().find(|s| s.name == shape).map(|s| s.weight);
    assert_eq!((nails("Head", "Long nails"), nails("Hidden", "Nails")), (Some(0.3), Some(0.3)));
    // Modular Avatar's, measured another way.
    fs::write(dir.join("Model.prefab"), plain).unwrap();
    let sync = format!("--- !u!114 &603\nMonoBehaviour:\n  m_GameObject: {{fileID: 111}}\n  m_Enabled: 1\n  Bindings:\n  - ReferenceMesh:\n      referencePath: {HEAD}\n      targetObject: {{fileID: 0}}\n    Blendshape: Hips wide\n    LocalBlendshape: Belly\n    RemapCurveIsValid: 1\n    RemapCurve:\n      m_Curve:\n      - time: 0\n        value: 0\n      - time: 50\n        value: 100\n  - ReferenceMesh:\n      referencePath: {HEAD}\n    Blendshape: Long nails\n    LocalBlendshape: Nails\n    RemapCurveIsValid: 0\n");
    assert_eq!(coat(&made().with(&sync), &[]), is(&[("Belly", 50.), ("Nails", 100.)]));
    drop(d);
}
