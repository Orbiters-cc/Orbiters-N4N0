//! An avatar as it is worn in the game: the hair chosen there, a toggle of VRCFury's, what is off and is put on here, and what cannot be
//! read. Everything is made up.
use super::parts_tests::saved;
use super::tests::fixture;
use super::*;
use orbiters_character::parts::Is;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const AVATAR: &str = "avtr_00000000-0000-4000-8000-000000000002";
const HATS: &str = r#"--- !u!114 &601
MonoBehaviour:
  m_GameObject: {fileID: 100}
  m_Enabled: 1
  content: {rid: 2}
  references:
    RefIds:
    - rid: 2
      type: {class: Toggle, asm: VRCFury}
      data:
        name: Clothes/Hat
        saved: 1
        defaultOn: 0
        state:
          actions:
          - rid: 3
    - rid: 3
      type: {class: ObjectToggleAction, asm: VRCFury}
      data:
        version: 1
        obj: {fileID: 124}
        mode: 0
"#;

/// A triangle, or a file that has none in it.
fn mesh(whole: bool) -> String {
    let class = if whole { 43 } else { 114 };
    format!("%YAML 1.1\n--- !u!{class} &4300000\nMesh:\n  m_Name: Tri\n  m_SubMeshes:\n  - firstByte: 0\n    indexCount: 3\n  m_IndexBuffer: 000001000200\n  m_VertexData:\n    m_VertexCount: 3\n    m_Channels:\n    - stream: 0\n      offset: 0\n      format: 0\n      dimension: 3\n    m_DataSize: 36\n    _typelessdata: 000000000000000000000000000080400000000000000000000000000000803f00000000\n")
}

/// Two hairs, of which the controller shows one by a number, and a hat with bones of its own that is off.
struct Worn {
    _d: tempfile::TempDir,
    s: Source,
    game: tempfile::TempDir,
}

impl Worn {
    fn new(layer: &str) -> Self {
        let (d, s) = fixture();
        let dir = s.project.join("Assets");
        let file = dir.join("Model.prefab");
        let mut text = fs::read_to_string(&file).unwrap().replace(
            "  customEyeLookSettings: {}",
            &format!("  customEyeLookSettings: {{}}\n  expressionParameters: {{fileID: 11400000, guid: {}}}\n  baseAnimationLayers:\n  - type: 5\n    animatorController: {{fileID: 9100000, guid: {}}}", "2".repeat(32), "3".repeat(32)),
        );
        // (The hat hangs from the root with a head of its own, which goes with the body's.)
        for (i, name, father, on) in [(120, "Short", 203, 1), (121, "Long", 203, 0), (122, "Marker_R", 203, 0), (123, "Tip", 222, 1), (124, "Hat", 200, 0), (125, "Head", 224, 1), (126, "Feather", 225, 1)] {
            text += &format!("--- !u!1 &{i}\nGameObject:\n  m_Name: {name}\n  m_IsActive: {on}\n--- !u!4 &{}\nTransform:\n  m_GameObject: {{fileID: {i}}}\n  m_Father: {{fileID: {father}}}\n", i + 100);
            if !["Hat", "Head", "Marker_R"].contains(&name) {
                text += &format!("--- !u!137 &{}\nSkinnedMeshRenderer:\n  m_GameObject: {{fileID: {i}}}\n  m_Enabled: 1\n  m_Mesh: {{fileID: 4300000, guid: {}, type: 2}}\n", i + 200, format!("{i}").repeat(11)[..32].to_owned());
                fs::write(dir.join(format!("{name}.asset")), mesh(true)).unwrap();
                fs::write(dir.join(format!("{name}.asset.meta")), format!("guid: {}\n", &format!("{i}").repeat(11)[..32])).unwrap();
            }
        }
        text += "--- !u!114 &505\nMonoBehaviour:\n  m_GameObject: {fileID: 125}\n  mergeTarget:\n    referencePath: Hips/Spine/Head\n  prefix:\n  suffix:\n";
        fs::write(file, text + HATS).unwrap();
        let hair = |shown: usize| {
            ["Short", "Long"].iter().enumerate().map(|(i, n)| format!("  - curve:\n      m_Curve:\n      - value: {}\n    path: Hips/Spine/Head/{n}\n    classID: 1\n    attribute: m_IsActive\n", usize::from(i == shown))).collect::<String>()
        };
        let clip = |shown| format!("--- !u!74 &7400000\nAnimationClip:\n  m_FloatCurves:\n{}", hair(shown));
        for (name, guid, text) in [
            ("Params.asset", "2", "--- !u!114 &11400000\nMonoBehaviour:\n  parameters:\n  - name: Hair\n    valueType: 0\n    saved: 1\n    defaultValue: 0\n".to_owned()),
            ("FX.controller", "3", format!("--- !u!91 &9100000\nAnimatorController:\n  m_AnimatorLayers:\n  - m_StateMachine: {{fileID: 1}}\n{layer}")),
            ("Short.anim", "4", clip(0)),
            ("Long.anim", "5", clip(1)),
        ] {
            fs::write(dir.join(name), text).unwrap();
            fs::write(dir.join(format!("{name}.meta")), format!("guid: {}\n", guid.repeat(32))).unwrap();
        }
        for e in walkdir::WalkDir::new(&s.project).into_iter().flatten().filter(|e| e.file_type().is_file()) {
            super::parts_tests::aged(e.path(), 1000);
        }
        Self { _d: d, s, game: tempfile::tempdir().unwrap() }
    }

    /// What the game wrote for an account.
    fn plays(&self, user: &str, values: &[(&str, f32)]) {
        let file = self.game.path().join(user).join(AVATAR);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let values: Vec<_> = values.iter().map(|(name, value)| serde_json::json!({ "name": name, "value": value })).collect();
        fs::write(file, serde_json::json!({ "eyeHeight": 0, "animationParameters": values }).to_string()).unwrap();
    }

    fn wearing(&self, on: &[&str]) -> Wearing {
        Wearing::at(Some(self.game.path().into()), AVATAR, Some("usr_a".into()), on.iter().map(|k| k.to_string()).collect::<BTreeSet<_>>())
    }

    /// Read with what is kept and once more with nothing kept: the same.
    fn read(&self, on: &[&str]) -> Loaded {
        let wearing = self.wearing(on);
        let with = load_as(&self.s, &wearing, &Limits::default()).unwrap();
        assert_eq!(files_now(&self.s, &wearing), with.files);
        let again = load_as(&self.s, &wearing, &Limits::default()).unwrap();
        assert!(again.keep.is_none() && again.parts == with.parts && again.files == with.files);
        fs::remove_file(cache::path(&self.s, &wearing)).unwrap();
        let without = load_as(&self.s, &wearing, &Limits::default()).unwrap();
        assert!(with.character.write().unwrap() == without.character.write().unwrap(), "what was kept is not what it is now");
        assert_eq!(with.parts, without.parts);
        with
    }
}

fn shown(l: &Loaded) -> Vec<&str> {
    l.character.meshes.iter().map(|m| m.name.as_str()).filter(|n| ["Short", "Long", "Feather"].contains(n)).collect()
}
fn part<'a>(l: &'a Loaded, name: &str) -> &'a Part {
    l.parts.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name} is not among {:?}", l.parts))
}

fn state(id: i64, clip: &str, more: &str) -> String {
    format!("--- !u!1102 &{id}\nAnimatorState:\n  m_Motion: {{fileID: 7400000, guid: {}}}\n{more}", clip.repeat(32))
}
fn when(id: i64, class: u32, to: i64, number: i64) -> String {
    format!("--- !u!{class} &{id}\nAnimatorStateTransition:\n  m_Conditions:\n  - m_ConditionMode: 6\n    m_ConditionEvent: Hair\n    m_EventTreshold: {number}\n  m_DstState: {{fileID: {to}}}\n")
}
/// One state for each hair, reached from anywhere by its number.
fn from_anywhere() -> String {
    "--- !u!1107 &1\nAnimatorStateMachine:\n  m_DefaultState: {fileID: 2}\n  m_AnyStateTransitions:\n  - {fileID: 4}\n  - {fileID: 5}\n".to_owned() + &state(2, "4", "") + &state(3, "5", "") + &when(4, 1101, 2, 0) + &when(5, 1101, 3, 1)
}
/// The same, entered by its number, and left for good once it is another.
fn from_the_entry() -> String {
    let leaves = |id: i64, number: i64| format!("--- !u!1101 &{id}\nAnimatorStateTransition:\n  m_Conditions:\n  - m_ConditionMode: 7\n    m_ConditionEvent: Hair\n    m_EventTreshold: {number}\n  m_IsExit: 1\n");
    let out = |id: i64| format!("  m_Transitions:\n  - {{fileID: {id}}}\n");
    "--- !u!1107 &1\nAnimatorStateMachine:\n  m_DefaultState: {fileID: 2}\n  m_EntryTransitions:\n  - {fileID: 4}\n  - {fileID: 5}\n".to_owned()
        + &state(2, "4", &out(6)) + &state(3, "5", &out(7)) + &when(4, 1109, 2, 0) + &when(5, 1109, 3, 1) + &leaves(6, 0) + &leaves(7, 1)
}

/// The hair chosen in the game is the one that shows, one alone each time, and chosen again there it is seen here.
#[test]
fn the_hair_is_the_one_chosen_in_the_game() {
    for layer in [from_anywhere(), from_the_entry()] {
        let w = Worn::new(&layer);
        assert_eq!(shown(&w.read(&[])), ["Short"]);
        w.plays("usr_a", &[("Hair", 1.), ("Hue", 0.2)]);
        assert_ne!(files_now(&w.s, &w.wearing(&[])), None);
        let long = w.read(&[]);
        assert_eq!(shown(&long), ["Long"]);
        assert!(!part(&long, "Short").worn && part(&long, "Short").is == Is::Named);
        // A colour turned in the game is no reason to read it again; the other hair is.
        w.plays("usr_a", &[("Hair", 1.), ("Hue", 0.9)]);
        assert_eq!(files_now(&w.s, &w.wearing(&[])), long.files);
        w.plays("usr_a", &[("Hair", 0.), ("Hue", 0.9)]);
        assert_ne!(files_now(&w.s, &w.wearing(&[])), long.files);
        assert_eq!(shown(&w.read(&[])), ["Short"]);
        // A number no hair has leaves each layer as it is found, and another account's says nothing.
        w.plays("usr_b", &[("Hair", 1.)]);
        assert_eq!(shown(&w.read(&[])), ["Short"]);
    }
}

/// Never worn in the game: the hair is the one the avatar begins with, though the project was saved with the other one on.
#[test]
fn the_hair_is_the_one_the_avatar_begins_with() {
    let w = Worn::new(&from_anywhere());
    let file = w.s.project.join("Assets/Params.asset");
    saved(&file, fs::read_to_string(&file).unwrap().replace("defaultValue: 0", "defaultValue: 1").as_bytes());
    let c = load(&w.s, &Limits::default()).unwrap();
    let hair: Vec<_> = c.meshes.iter().map(|m| m.name.as_str()).filter(|n| ["Short", "Long"].contains(n)).collect();
    assert_eq!(hair, ["Long"]);
}

/// Two hairs that would both be reached stay as they were saved.
#[test]
fn a_layer_that_could_rest_in_two_places_changes_nothing() {
    let w = Worn::new(&from_anywhere().replace("m_EventTreshold: 0", "m_EventTreshold: 1"));
    w.plays("usr_a", &[("Hair", 1.)]);
    let c = w.read(&[]);
    assert_eq!(shown(&c), ["Short"]);
    assert!(c.character.left_out.iter().any(|l| l.starts_with("Complex FX layers")));
}

/// Who looks at the avatar is not known: a layer that asks for it changes nothing, whatever its controller begins with.
#[test]
fn what_only_the_game_knows_is_not_guessed() {
    let w = Worn::new(&from_anywhere().replace("m_ConditionEvent: Hair", "m_ConditionEvent: IsLocal"));
    let controller = w.s.project.join("Assets/FX.controller");
    let text = fs::read_to_string(&controller).unwrap().replace("AnimatorController:\n", "AnimatorController:\n  m_AnimatorParameters:\n  - m_Name: IsLocal\n    m_Type: 4\n    m_DefaultBool: 1\n");
    saved(&controller, text.as_bytes());
    let c = w.read(&[]);
    assert_eq!(shown(&c), ["Short"]);
    assert!(c.character.left_out.iter().any(|l| l.starts_with("Complex FX layers")));
}

/// A toggle of VRCFury's: its parameter has another name in the game, and its hat goes with the head it is linked to.
#[test]
fn a_vrcfury_toggle_is_as_the_game_has_it() {
    let w = Worn::new(&from_anywhere());
    assert!(!part(&w.read(&[]), "Feather").worn);
    w.plays("usr_a", &[("VF7_Clothes/Hat", 1.)]);
    let c = w.read(&[]);
    assert_eq!(shown(&c), ["Short", "Feather"]);
    follows_the_head(&c.character);
    w.plays("usr_a", &[("VF7_Clothes/Hat", 1.), ("VF9_Clothes/Hat", 0.)]);
    assert_eq!(shown(&w.read(&[])), ["Short"], "one of two is not known");
}

fn follows_the_head(c: &Character) {
    let bone = c.meshes.iter().find(|m| m.name == "Feather").unwrap().skin_bones[0];
    let head = c.bone(HumanBone::Head).unwrap();
    assert!(std::iter::successors(Some(bone), |&i| c.skeleton.parent(i)).any(|i| i == head));
}

/// What is off is named, and read once it is wanted: as it would be worn. What else is off with it stays off, and the avatar without it
/// is still kept.
#[test]
fn what_is_off_is_read_when_it_is_switched_on() {
    let w = Worn::new(&from_anywhere());
    let plain = w.read(&[]);
    for name in ["Long", "Feather"] {
        assert_eq!((part(&plain, name).worn, part(&plain, name).is), (false, Is::Named));
    }
    // (Tools, and what is only there for the editor, are none of it.)
    assert!(plain.parts.iter().all(|p| p.name != "Tool" && p.name != "Tip"));
    let more = w.read(&["Feather"]);
    assert_eq!(shown(&more), ["Short", "Feather"]);
    assert!(matches!(part(&more, "Feather").is, Is::Read(i) if more.character.meshes[i].name == "Feather") && !part(&more, "Feather").worn);
    assert_eq!(part(&more, "Long").is, Is::Named);
    follows_the_head(&more.character);
    assert!(cache::is_current(&w.s, &w.wearing(&[])) && cache::is_current(&w.s, &w.wearing(&["Feather"])));
    // Both hairs are only there together when the person says so.
    assert_eq!(shown(&w.read(&["Feather", "Long"])), ["Short", "Long", "Feather"]);
}

/// A part whose mesh cannot be read is said to be one, and the log says how many without a name.
#[test]
fn a_part_that_cannot_be_read_is_said() {
    let w = Worn::new(&from_anywhere());
    saved(&w.s.project.join("Assets/Short.asset"), mesh(false).as_bytes());
    let c = w.read(&[]);
    assert!(shown(&c).is_empty());
    assert_eq!((part(&c, "Short").worn, part(&c, "Short").is), (true, Is::Unreadable));
    let said = kinds(&c.character.left_out);
    assert!(said.contains(&"1 parts whose mesh could not be read".to_owned()), "{said:?}");
    assert!(said.iter().all(|l| !l.contains("Short")));
    saved(&w.s.project.join("Assets/Short.asset"), mesh(true).as_bytes());
    assert_eq!(shown(&w.read(&[])), ["Short"]);
}

/// The game's folder is read and nothing in it is written.
#[test]
fn the_game_s_folder_stays_as_it_is() {
    let w = Worn::new(&from_anywhere());
    w.plays("usr_a", &[("Hair", 1.)]);
    let all = |d: &Path| walkdir::WalkDir::new(d).sort_by_file_name().into_iter().flatten().map(|e| (e.path().to_owned(), e.path().metadata().unwrap().modified().unwrap(), fs::read(e.path()).ok())).collect::<Vec<_>>();
    let before = all(w.game.path());
    w.read(&["Feather"]);
    assert_eq!(all(w.game.path()), before);
}
