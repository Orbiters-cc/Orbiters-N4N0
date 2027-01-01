use super::*;
use crate::avatars::Avatar;
use std::fs;

pub(super) fn fixture() -> (tempfile::TempDir, Source) {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().to_owned();
    fs::create_dir(project.join("Assets")).unwrap();
    let scene_or_prefab = project.join("Assets/Stage.unity");
    let source = Source { project, scene_or_prefab, object: "Paper".into(), avatar_id: "avtr_paper".into() };
    let mut text = String::from("%YAML 1.1\n");
    for (i, name) in [
        "Paper",
        "Hips",
        "Spine",
        "Head",
        "LeftUpperArm",
        "RightUpperArm",
        "LeftUpperLeg",
        "RightUpperLeg",
        "Coat",
        "Hips",
        "Head",
        "Hidden",
        "Tool",
        "Disabled",
    ]
    .iter()
    .enumerate()
    {
        let go = 100 + i;
        let t = 200 + i;
        let parent = [0, 200, 201, 202, 202, 202, 201, 201, 200, 208, 209, 200, 200, 200][i];
        let active = usize::from(i != 11);
        let tag = if i == 12 { "EditorOnly" } else { "Untagged" };
        text += &format!(
            "--- !u!1 &{go}\nGameObject:\n  m_Name: {name}\n  m_IsActive: {active}\n  m_TagString: {tag}\n--- !u!4 &{t}\nTransform:\n  m_GameObject: {{fileID: {go}}}\n  m_Father: {{fileID: {parent}}}\n"
        );
        if i >= 10 {
            let enabled = usize::from(i != 13);
            text += &format!(
                "--- !u!137 &{}\nSkinnedMeshRenderer:\n  m_GameObject: {{fileID: {go}}}\n  m_Enabled: {enabled}\n  m_Mesh: {{fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}}\n  m_Materials:\n  - {{fileID: 10303, guid: 0000000000000000f000000000000000, type: 0}}\n",
                300 + i
            );
        }
    }
    text += r#"--- !u!114 &501
MonoBehaviour:
  m_GameObject: {fileID: 100}
  blueprintId: avtr_paper
--- !u!114 &502
MonoBehaviour:
  m_GameObject: {fileID: 100}
  ViewPosition: {x: 0, y: 1, z: 0}
  customEyeLookSettings: {}
--- !u!114 &503
MonoBehaviour:
  m_GameObject: {fileID: 109}
  mergeTarget:
    referencePath: Hips
  prefix:
  suffix:
--- !u!114 &504
MonoBehaviour:
  m_GameObject: {fileID: 101}
  integrationType: 1
  rootTransform: {fileID: 202}
  pull: 0.1
  ignoreTransforms:
  - {fileID: 203}
"#;
    let prefab = source.project.join("Assets/Model.prefab");
    fs::write(&prefab, text).unwrap();
    fs::write(prefab.with_extension("prefab.meta"), "fileFormatVersion: 2\nguid: 11111111111111111111111111111111\n").unwrap();
    fs::write(
        &source.scene_or_prefab,
        r#"%YAML 1.1
--- !u!1001 &1024
PrefabInstance:
  m_Modification:
    m_Modifications:
    - target: {fileID: 504, guid: 11111111111111111111111111111111, type: 3}
      propertyPath: pull
      value: 0.7
      objectReference: {fileID: 0}
    - target: {fileID: 203, guid: 11111111111111111111111111111111, type: 3}
      propertyPath: m_LocalPosition.y
      value: 1.75
      objectReference: {fileID: 0}
  m_SourcePrefab: {fileID: 100100000, guid: 11111111111111111111111111111111, type: 3}
"#,
    )
    .unwrap();
    (dir, source)
}

#[test]
fn prefab_overrides_and_merged_coat_only() {
    let (_d, s) = fixture();
    let c = load(&s, &Limits::default()).unwrap();
    assert_eq!(c.meshes.len(), 1);
    let head = c.bone(orbiters_character::format::HumanBone::Head).unwrap();
    assert_eq!(c.skeleton.local_pos[head].y, 1.75);
    assert_eq!(c.meshes[0].skin_bones, [head]);
    let mesh = &c.meshes[0];
    let mut moved = c.skeleton.clone();
    let coat = |s: &orbiters_character::skeleton::Skeleton| (s.world[mesh.skin_bones[0]] * mesh.bind_poses[0]).transform_point3(mesh.positions[0]);
    moved.local_pos[head].x += 0.5;
    moved.update_world();
    assert!((coat(&moved) - coat(&c.skeleton) - Vec3::X * 0.5).length() < 1e-5);
    assert_eq!(c.phys_bones[0].pull, 0.7);
    assert_eq!(c.phys_bones[0].ignore, [head]);
    assert_eq!(c.skeleton.names[c.phys_bones[0].root], "Spine");
}

#[test]
fn changed_prefab_and_broken_source() {
    let (_d, s) = fixture();
    let read = || load(&s, &Limits::default());
    assert_eq!(read().unwrap().view_position.y, 1.);
    let file = s.project.join("Assets/Model.prefab");
    fs::write(&file, fs::read_to_string(&file).unwrap().replace("y: 1,", "y: 2.5,")).unwrap();
    assert_eq!(read().unwrap().view_position.y, 2.5);
    fs::write(file, b"bad").unwrap();
    assert!(read().is_err());
}

#[test]
fn newest_save_wins_then_hierarchy_order() {
    let (_d, s) = fixture();
    let other = s.project.join("Assets/Old.unity");
    fs::File::create(&other).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(100)).unwrap();
    let avatars = [("Old", "A"), ("Stage", "Z"), ("Stage", "B")].map(|(scene, path)| Avatar {
        id: s.avatar_id.clone(),
        scene: format!("Assets/{scene}.unity"),
        path: path.into(),
        ..Default::default()
    });
    let p = Project { path: s.project, avatars: avatars.into(), ..Default::default() };
    assert_eq!(find(&s.avatar_id, &[p]).unwrap().object, "B");
}

#[test]
fn armature_link_refers_to_game_objects_and_not_transforms() {
    let (_d, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let source = fs::read_to_string(&file).unwrap().replace(
        "  mergeTarget:\n    referencePath: Hips",
        r#"  references:
    RefIds:
    - rid: 42
      type: {class: ArmatureLink, ns: VF.Model.Feature, asm: VRCFury}
      data:
        propBone: {fileID: 109}
        recursive: 1
        linkTo:
        - useBone: 1
          bone: 0"#,
    );
    fs::write(file, source).unwrap();
    let c = load(&s, &Limits::default()).unwrap();
    assert_eq!(c.meshes[0].skin_bones, [c.bone(HumanBone::Head).unwrap()]);
}

/// 60690: a scene without the avatar says so in a way the headset tells from a broken one.
#[test]
fn an_avatar_taken_out_of_its_scene_is_gone_not_broken() {
    let (_d, mut s) = fixture();
    s.avatar_id = "avtr_00000000-0000-0000-0000-000000000000".into();
    assert!(load(&s, &Limits::default()).unwrap_err().is::<Gone>());
}

#[test]
fn another_version_is_rebuilt_and_cancellation_also_stops_a_hit() {
    let (_d, s) = fixture();
    let limits = Limits::default();
    let c = load(&s, &limits).unwrap();
    let path = cache::path(&s, &Wearing::default());
    let mut bytes = fs::read(&path).unwrap();
    let offset = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize + 4;
    bytes[offset + 8] ^= 1;
    fs::write(&path, bytes).unwrap();
    assert!(cache::read(&s, &Wearing::default(), &limits).is_none());
    assert_eq!(load(&s, &limits).unwrap().name, c.name);
    assert!(cache::read(&s, &Wearing::default(), &limits).is_some());
    let strict = Limits { max_loaded_triangles: 0, ..limits.clone() };
    assert!(load(&s, &strict).is_err());
    fs::write(&path, [0xff; 8]).unwrap();
    assert_eq!(load(&s, &limits).unwrap().name, c.name);
    let cancelled = Limits { cancel: Some(Arc::new(std::sync::atomic::AtomicBool::new(true))), ..limits };
    assert!(load(&s, &cancelled).is_err());
}

#[test]
fn expression_defaults_drive_simple_toggles() {
    let (_d, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let source = fs::read_to_string(&file).unwrap().replace(
        "  customEyeLookSettings: {}",
        r#"  customEyeLookSettings: {}
  expressionParameters: {fileID: 11400000, guid: 22222222222222222222222222222222}
  baseAnimationLayers:
  - type: 5
    animatorController: {fileID: 9100000, guid: 33333333333333333333333333333333}"#,
    );
    fs::write(file, source).unwrap();
    for (name, guid, text) in [
        (
            "Params.asset",
            "2",
            r#"--- !u!114 &11400000
MonoBehaviour:
  parameters:
  - name: Show
    defaultValue: 1
"#,
        ),
        (
            "FX.controller",
            "3",
            r#"--- !u!91 &9100000
AnimatorController:
  m_AnimatorLayers:
  - m_StateMachine: {fileID: 1}
--- !u!1107 &1
AnimatorStateMachine:
  m_DefaultState: {fileID: 2}
--- !u!1102 &2
AnimatorState:
  m_Transitions:
  - {fileID: 3}
--- !u!1101 &3
AnimatorStateTransition:
  m_Conditions:
  - m_ConditionMode: 1
    m_ConditionEvent: Show
  m_DstState: {fileID: 4}
--- !u!1102 &4
AnimatorState:
  m_Motion: {fileID: 7400000, guid: 44444444444444444444444444444444}
"#,
        ),
        (
            "On.anim",
            "4",
            r#"--- !u!74 &7400000
AnimationClip:
  m_FloatCurves:
  - curve:
      m_Curve:
      - value: 1
    path: Hidden
    classID: 1
    attribute: m_IsActive
"#,
        ),
    ] {
        let dir = s.project.join("Assets");
        fs::write(dir.join(name), text).unwrap();
        fs::write(dir.join(format!("{name}.meta")), format!("guid: {}\n", guid.repeat(32))).unwrap();
    }
    let c = load(&s, &Limits::default()).unwrap();
    assert_eq!(c.meshes.len(), 2, "{:?}", c.left_out);
}

#[test]
fn bone_proxy_children_follow_their_target() {
    let (_d, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let text = fs::read_to_string(&file).unwrap().replace("  mergeTarget:\n    referencePath: Hips", "  boneReference: 10\n  subPath: ");
    fs::write(file, text).unwrap();
    let c = load(&s, &Limits::default()).unwrap();
    let head = c.bone(HumanBone::Head).unwrap();
    let coat = c.meshes[0].skin_bones[0];
    assert_ne!(coat, head);
    assert!(c.skeleton.under(coat, head));
}

#[test]
fn unrelated_prefab_is_not_opened_for_an_unpacked_avatar() {
    let (_d, s) = fixture();
    let mut stage = fs::read_to_string(s.project.join("Assets/Model.prefab")).unwrap();
    stage.push_str(
        r#"--- !u!1001 &900
PrefabInstance:
  m_Modification:
    m_TransformParent: {fileID: 0}
  m_SourcePrefab: {fileID: 100100000, guid: 55555555555555555555555555555555, type: 3}
"#,
    );
    fs::write(&s.scene_or_prefab, stage).unwrap();
    let c = load(&s, &Limits { max_prefab_instances: 0, ..Limits::default() }).unwrap();
    assert_eq!(c.meshes.len(), 1);
    assert!(!c.left_out.iter().any(|s| s.contains("55555555")));
}

pub(super) fn material_fixture(shader: &str, properties: &str) -> (tempfile::TempDir, Source) {
    let (d, s) = fixture();
    let dir = s.project.join("Assets");
    let file = dir.join("Model.prefab");
    fs::write(&file, fs::read_to_string(&file).unwrap().replace("0000000000000000f000000000000000", "22222222222222222222222222222222")).unwrap();
    for (name, guid) in [("Surface.asset", "2"), ("Style.shader", "3"), ("Masks.png", "4")] {
        fs::write(dir.join(format!("{name}.meta")), format!("guid: {}\n", guid.repeat(32))).unwrap();
    }
    fs::write(dir.join("Style.shader"), format!("Shader \"{shader}\" {{ }}")).unwrap();
    fs::write(dir.join("Surface.asset"),format!("--- !u!21 &10303\nMaterial:\n  m_Name: Surface\n  m_Shader: {{fileID: 4800000, guid: 33333333333333333333333333333333}}\n  m_SavedProperties:\n{properties}\n")).unwrap();
    image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 72, 255, 190])).save(dir.join("Masks.png")).unwrap();
    (d, s)
}

#[test]
fn packed_surface_uses_selected_channels_and_masks() {
    let (_dir, s) = material_fixture(
        "Hidden/Locked/.poiyomi/Poiyomi Toon/123",
        r#"    m_TexEnvs:
    - _MochieMetallicMaps:
        m_Texture: {fileID: 2800000, guid: 44444444444444444444444444444444}
    m_Floats:
    - _MochieBRDF: 1
    - _MochieMetallicMultiplier: 1
    - _MochieRoughnessMultiplier: 1
    - _MochieMetallicMapsMetallicChannel: 3
    - _MochieMetallicMapsSpecularMaskChannel: 0
    - _MochieRoughnessMapInvert: 1"#,
    );
    let c = load(&s, &Limits::default()).unwrap();
    let pic = &c.pictures[c.materials[0].surface_picture.expect("packed map")];
    assert!(pic.linear);
    assert_eq!(image::load_from_memory(&pic.data).unwrap().to_rgba8().get_pixel(0, 0).0, [190, 183, 255, 0]);
}
#[test]
fn no_surface_properties_means_matte() {
    let (_dir, s) = material_fixture("Custom/Plain", "    m_Floats: []");
    let c = load(&s, &Limits::default()).unwrap();
    assert_eq!(c.materials[0].smoothness, 0.);
}
#[test]
fn namespaces_sided_names_and_fingers() {
    let (_dir, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let text = fs::read_to_string(&file)
        .unwrap()
        .replace("LeftUpperArm", "J_Bip_L_UpperArm")
        .replace("RightUpperArm", "DEF-upper_arm.R")
        .replace("LeftUpperLeg", "mixamorig:LeftUpLeg")
        .replace("RightUpperLeg", "Bip001 R Thigh")
        .replace("Hidden", "LeftHandPinky2");
    fs::write(&file, &text).unwrap();
    let c = load(&s, &Limits::default()).unwrap();
    assert!(c.bone(HumanBone::FingerL(4, 1)).is_some());
    // One without two of them is refused: a person reads that alone, the log which they are and where they were looked for.
    fs::write(&file, text.replace("DEF-upper_arm.R", "Mira's arm").replace("Hips", "Mira")).unwrap();
    let e = load(&s, &Limits::default()).unwrap_err();
    assert_eq!(e.to_string(), "This avatar has no readable humanoid skeleton");
    let said = orbiters_core::app_log::Plain::plain(&e);
    assert!(said.ends_with("bones matched by name only, no hips, no right upper arm") && !said.contains("Mira"), "{said}");
}

#[test]
fn a_vroid_avatar_is_read_by_its_names() {
    use HumanBone::*;
    let (_dir, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let named = [
        ("Hips", "J_Bip_C_Hips", Hips),
        ("Spine", "J_Bip_C_Spine", Spine),
        ("Head", "J_Bip_C_Head", Head),
        ("LeftUpperArm", "J_Bip_L_UpperArm", UpperArmL),
        ("RightUpperArm", "J_Bip_R_UpperArm", UpperArmR),
        ("LeftUpperLeg", "J_Bip_L_UpperLeg", UpperLegL),
        ("RightUpperLeg", "J_Bip_R_UpperLeg", UpperLegR),
        ("Tool", "J_Bip_C_UpperChest", UpperChest),
    ];
    let text = named.iter().fold(fs::read_to_string(&file).unwrap(), |t, (was, is, _)| t.replace(&format!("m_Name: {was}\n"), &format!("m_Name: {is}\n")));
    fs::write(&file, text.replace("EditorOnly", "Untagged")).unwrap();
    let c = load(&s, &Limits::default()).unwrap();
    for (_, name, bone) in named {
        assert_eq!(c.bone(bone).map(|i| c.skeleton.names[i].as_str()), Some(name));
    }
}

/// As such a model is built: both halves of the body hang from its middle, the legs from the lower one. And as Unity writes the names.
#[test]
fn an_mmd_avatar_is_read_by_its_japanese_names() {
    use HumanBone::*;
    let (_dir, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let saved = |name: &str| format!("m_Name: \"{}\"\n", name.chars().map(|c| if c.is_ascii() { c.to_string() } else { format!("\\u{:04X}", c as u32) }).collect::<String>());
    let named = [
        ("Hips", "センター", Hips),
        ("Spine", "上半身", Spine),
        ("Head", "頭", Head),
        ("LeftUpperArm", "左腕", UpperArmL),
        ("RightUpperArm", "腕.R", UpperArmR),
        ("LeftUpperLeg", "左足", UpperLegL),
        ("RightUpperLeg", "右足", UpperLegR),
    ];
    let mut text = named.iter().fold(fs::read_to_string(&file).unwrap(), |t, (was, is, _)| t.replace(&format!("m_Name: {was}\n"), &saved(is)));
    for leg in [206, 207] {
        let of = |father: i32| format!("&{leg}\nTransform:\n  m_GameObject: {{fileID: {}}}\n  m_Father: {{fileID: {father}}}\n", leg - 100);
        assert!(text.contains(&of(201)));
        text = text.replace(&of(201), &of(220));
    }
    text += &format!("--- !u!1 &120\nGameObject:\n  {}  m_IsActive: 1\n--- !u!4 &220\nTransform:\n  m_GameObject: {{fileID: 120}}\n  m_Father: {{fileID: 201}}\n", saved("下半身"));
    fs::write(&file, text).unwrap();
    let c = load(&s, &Limits::default()).unwrap();
    for (_, name, bone) in named {
        assert_eq!(c.bone(bone).map(|i| c.skeleton.names[i].as_str()), Some(name));
    }
}

#[test]
fn a_large_text_mesh_reads_only_the_requested_deltas() {
    let (_dir, s) = fixture();
    let dir = s.project.join("Assets");
    let file = dir.join("Model.prefab");
    fs::write(
        &file,
        fs::read_to_string(&file).unwrap().replace("10202, guid: 0000000000000000e000000000000000", "4300000, guid: 55555555555555555555555555555555"),
    )
    .unwrap();
    fs::write(dir.join("Tri.asset.meta"), "guid: 55555555555555555555555555555555\n").unwrap();
    let deltas = "    - vertex: {x: 2, y: 1, z: -1}\n      normal: {x: 0, y: 0, z: 0}\n      tangent: {x: 0, y: 0, z: 0}\n      index: 1\n".repeat(300);
    let text = r#"%YAML 1.1
--- !u!43 &4300000
Mesh:
  m_Name: Tri
  m_SubMeshes:
  - firstByte: 0
    indexCount: 3
  m_Shapes:
    vertices:
DELTAS    shapes:
    - firstVertex: 0
      vertexCount: 299
    - firstVertex: 299
      vertexCount: 1
    channels:
    - name: Unused
      frameIndex: 0
      frameCount: 1
    - name: Blink
      frameIndex: 1
      frameCount: 1
  m_IndexBuffer: 000001000200
  m_VertexData:
    m_VertexCount: 3
    m_Channels:
    - stream: 0
      offset: 0
      format: 0
      dimension: 3
    m_DataSize: 36
    _typelessdata: 000000000000000000000000000080400000000000000000000000000000803f00000000
"#
    .replace("DELTAS", &deltas);
    fs::write(dir.join("Tri.asset"), text).unwrap();
    let c = load(&s, &Limits { max_yaml_bytes: 8192, ..Default::default() }).unwrap();
    assert_eq!(c.meshes[0].shapes.len(), 1);
    assert!(c.meshes[0].shapes[0].offsets.iter().any(|&(i, d, _)| i == 1 && d == Vec3::new(2., 1., -1.)));
}

#[test]
fn unlinked_garment_follows_matching_leg_and_hip_chain() {
    let (_dir, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let text = fs::read_to_string(&file).unwrap().replace("  mergeTarget:\n    referencePath: Hips", "  unused: 1").replace(
        "m_Name: Head\n  m_IsActive: 1\n  m_TagString: Untagged\n--- !u!4 &210",
        "m_Name: LeftUpperLeg\n  m_IsActive: 1\n  m_TagString: Untagged\n--- !u!4 &210",
    );
    let text =
        text.replace("m_GameObject: {fileID: 110}\n  m_Enabled", "m_GameObject: {fileID: 110}\n  m_Bones:\n  - {fileID: 209}\n  - {fileID: 210}\n  m_Enabled");
    let text = text
        + "--- !u!137 &399\nSkinnedMeshRenderer:\n  m_GameObject: {fileID: 100}\n  m_Enabled: 1\n  m_Bones:\n  - {fileID: 201}\n  - {fileID: 206}\n  - {fileID: 207}\n";
    fs::write(&file, text).unwrap();
    let c = load(&s, &Limits::default()).unwrap();
    assert_eq!(c.meshes[0].skin_bones, [c.bone(HumanBone::UpperLegL).unwrap()]);
}

#[test]
fn switched_off_reflections_ignore_saved_gloss_and_masks() {
    for (shader, toggle) in [("Hidden/Locked/.poiyomi/Poiyomi Toon/123", "_MochieBRDF"), ("lilToon", "_UseReflection")] {
        let (_dir, s) = material_fixture(
            shader,
            &format!(
                r#"    m_TexEnvs:
    - _MetallicGlossMap:
        m_Texture: {{fileID: 2800000, guid: 44444444444444444444444444444444}}
    m_Floats:
    - {toggle}: 0
    - _MochieMetallicMultiplier: 1
    - _MochieRoughnessMultiplier: 1
    - _Metallic: 1
    - _Smoothness: 1"#
            ),
        );
        let c = load(&s, &Limits::default()).unwrap();
        let m = &c.materials[0];
        assert_eq!((m.metallic, m.smoothness, m.surface_picture), (0., 0., None));
    }
}

#[test]
fn standard_uses_red_and_scaled_alpha_from_the_same_texture() {
    let (_dir, s) = material_fixture(
        "Standard",
        r#"    m_TexEnvs:
    - _MetallicGlossMap:
        m_Texture: {fileID: 2800000, guid: 44444444444444444444444444444444}
    m_Floats:
    - _GlossMapScale: 0.5
    - _Metallic: 1"#,
    );
    let c = load(&s, &Limits::default()).unwrap();
    let pic = &c.pictures[c.materials[0].surface_picture.unwrap()];
    assert_eq!(image::load_from_memory(&pic.data).unwrap().to_rgba8().get_pixel(0, 0).0, [0, 95, 255, 255]);
}

#[test]
fn a_skin_bone_beats_an_earlier_helper_with_the_same_name() {
    let (_dir, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let mut text = fs::read_to_string(&file)
        .unwrap()
        .replace("m_GameObject: {fileID: 110}\n  m_Enabled", "m_GameObject: {fileID: 110}\n  m_Bones:\n  - {fileID: 203}\n  m_Enabled");
    text += "--- !u!1 &99\nGameObject:\n  m_Name: Head\n  m_IsActive: 1\n--- !u!4 &199\nTransform:\n  m_GameObject: {fileID: 99}\n  m_Father: {fileID: 200}\n";
    fs::write(&file, text).unwrap();
    let c = load(&s, &Limits::default()).unwrap();
    let head = c.bone(HumanBone::Head).unwrap();
    assert_eq!(c.skeleton.local_pos[head].y, 1.75);
}

#[test]
fn upload_visibility_follows_referenced_actions_only() {
    let (_dir, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let mut text = fs::read_to_string(&file).unwrap();
    text += r#"--- !u!114 &601
MonoBehaviour:
  m_GameObject: {fileID: 100}
  m_Enabled: 1
  content: {rid: 2}
  references:
    RefIds:
    - rid: 2
      type: {class: ApplyDuringUpload, asm: VRCFury}
      data:
        action:
          actions:
          - rid: 3
          - rid: 4
    - rid: 3
      type: {class: ObjectToggleAction, asm: VRCFury}
      data:
        version: 1
        obj: {fileID: 110}
        mode: 1
    - rid: 4
      type: {class: ObjectToggleAction, asm: VRCFury}
      data:
        version: 1
        obj: {fileID: 111}
        mode: 0
    - rid: 5
      type: {class: ObjectToggleAction, asm: VRCFury}
      data:
        version: 1
        obj: {fileID: 110}
        mode: 0
"#;
    fs::write(&file, text).unwrap();
    let c = load(&s, &Limits::default()).unwrap();
    assert_eq!(c.meshes.len(), 1);
    assert_eq!(c.meshes[0].name, "Hidden");
}

/// A figure whose shoulders hang from the chest: each bone's name, the one it hangs from, and where it is.
const BODY: [(&str, usize, [f32; 3]); 14] = [
    ("Paper", 0, [0., 0., 0.]),
    ("Hips", 0, [0., 1., 0.]),
    ("Spine", 1, [0., 1.1, 0.]),
    ("Chest", 2, [0., 1.3, 0.]),
    ("ChestUp", 3, [0., 1.4, 0.]),
    ("Neck", 4, [0., 1.5, 0.]),
    ("Head", 5, [0., 1.6, 0.]),
    ("Left shoulder", 3, [-0.05, 1.45, 0.]),
    ("Left arm", 7, [-0.2, 1.45, 0.]),
    ("Right shoulder", 3, [0.05, 1.45, 0.]),
    ("Right arm", 9, [0.2, 1.45, 0.]),
    ("Left leg", 1, [-0.1, 0.9, 0.]),
    ("Right leg", 1, [0.1, 0.9, 0.]),
    ("Collar", 5, [0., 1.52, 0.05]),
];
/// The figure with more bones, counted on from `BODY`. The last of them carries a piece to look at.
fn dressed(more: &[(&str, usize, [f32; 3])], components: &str) -> Character {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Assets")).unwrap();
    let file = dir.path().join("Assets/Figure.prefab");
    let bones = [&BODY, more].concat();
    let mut text = String::from("%YAML 1.1\n");
    for (i, &(name, parent, at)) in bones.iter().enumerate() {
        let (father, from) = if i == 0 { (0, [0.; 3]) } else { (200 + parent, bones[parent].2) };
        let [x, y, z]: [f32; 3] = std::array::from_fn(|k| at[k] - from[k]);
        text += &format!(
            "--- !u!1 &{}\nGameObject:\n  m_Name: {name}\n  m_IsActive: 1\n--- !u!4 &{}\nTransform:\n  m_GameObject: {{fileID: {}}}\n  m_Father: {{fileID: {father}}}\n  m_LocalPosition: {{x: {x}, y: {y}, z: {z}}}\n",
            100 + i, 200 + i, 100 + i
        );
    }
    let mesh = |id: usize, on: usize| format!("--- !u!137 &{id}\nSkinnedMeshRenderer:\n  m_GameObject: {{fileID: {on}}}\n  m_Enabled: 1\n  m_Mesh: {{fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}}\n  m_Materials:\n  - {{fileID: 10303, guid: 0000000000000000f000000000000000, type: 0}}\n");
    text += &mesh(300, 100 + bones.len() - 1);
    text += "--- !u!137 &301\nSkinnedMeshRenderer:\n  m_GameObject: {fileID: 100}\n  m_Enabled: 1\n  m_Bones:\n";
    text.extend((1..BODY.len()).map(|i| format!("  - {{fileID: {}}}\n", 200 + i)));
    text += "--- !u!114 &501\nMonoBehaviour:\n  m_GameObject: {fileID: 100}\n  blueprintId: avtr_paper\n--- !u!114 &502\nMonoBehaviour:\n  m_GameObject: {fileID: 100}\n  ViewPosition: {x: 0, y: 1, z: 0}\n  customEyeLookSettings: {}\n";
    fs::write(&file, text + components).unwrap();
    let s = Source { project: dir.path().into(), scene_or_prefab: file, object: "Paper".into(), avatar_id: "avtr_paper".into() };
    Character::clone(&load(&s, &Limits::default()).unwrap())
}
/// The body's bone the piece to look at goes with, by its name; it lies where it was made.
fn goes_with(c: &Character, at: [f32; 3]) -> String {
    let s = &c.skeleton;
    let bone = c.meshes[0].skin_bones[0];
    assert!(s.world_pos(bone).distance(at.into()) < 1e-4, "{}", s.world_pos(bone));
    let own = std::iter::successors(Some(bone), |&i| s.parent(i)).find(|&i| i == 0 || c.humanoid.iter().any(|h| h.1 == i) || s.names[i] == "Collar" && s.names[s.parent(i).unwrap()] == "Neck");
    s.names[own.unwrap()].clone()
}
const COAT: [(&str, usize, [f32; 3]); 6] = [
    ("Coat", 0, [0., 0., 0.]),
    ("C_Hips", 14, [0., 1., 0.]),
    ("C_Spine", 15, [0., 1.1, 0.]),
    ("C_Chest", 16, [0., 1.3, 0.]),
    ("C_ChestUp", 17, [0., 1.4, 0.]),
    ("C_Left shoulder", 18, [-0.05, 1.45, 0.]),
];
const LINK: &str = "--- !u!114 &503\nMonoBehaviour:\n  m_GameObject: {fileID: 115}\n  mergeTarget:\n    referencePath: Hips\n  prefix: C_\n  suffix:\n";

/// A coat made for a body whose shoulders hung from another bone: its arms go with the arms all the same.
#[test]
fn a_linked_sleeve_finds_the_arm_that_hangs_elsewhere_on_the_body() {
    let sleeve = |at| dressed(&[&COAT[..], &[("C_Left arm", 19, at)]].concat(), LINK);
    assert_eq!(goes_with(&sleeve([-0.2, 1.45, 0.]), [-0.2, 1.45, 0.]), "Left arm");
    // What is no body part by name goes by its own name, where it lies on that bone.
    let collar = |at, more: &[_]| dressed(&[&COAT[..], more, &[("C_Collar", 19, at)]].concat(), LINK);
    assert_eq!(goes_with(&collar([0., 1.52, 0.05], &[]), [0., 1.52, 0.05]), "Collar");
    // Not from afar, and never one of two.
    assert_eq!(goes_with(&collar([0., 1.52, 0.3], &[]), [0., 1.52, 0.3]), "Left shoulder");
    assert_eq!(goes_with(&collar([0., 1.52, 0.05], &[("Collar", 1, [0., 1.52, 0.05])]), [0., 1.52, 0.05]), "Left shoulder");
}

/// A second leg, or a sleeve, that nothing links and that lies on the body's: it goes with the body's.
#[test]
fn a_piece_with_the_name_and_place_of_a_body_part_goes_with_it() {
    // Whether a second left leg goes with the one the figure moves.
    let goes = |at| {
        let c = dressed(&[("Left leg", 1, at)], "");
        let leg = c.bone(HumanBone::UpperLegL).unwrap();
        c.skeleton.under(c.meshes[0].skin_bones[0], leg)
    };
    assert!(goes([-0.1, 0.9, 0.]));
    assert!(!goes([-0.3, 0.9, 0.]));
    // The body's own arm stays where it hangs, and what hangs from a helper on it goes with it.
    let c = dressed(&[("Left arm", 7, [-0.2, 1.45, 0.]), ("Bag", 14, [-0.3, 1.45, 0.])], "");
    let s = &c.skeleton;
    let arm = c.bone(HumanBone::UpperArmL).unwrap();
    assert_eq!(s.names[s.parent(arm).unwrap()], "Left shoulder");
    assert_eq!(goes_with(&c, [-0.3, 1.45, 0.]), "Left arm");
}

/// What a headset's sight of a face moves is kept under the avatar's own names, once for each part of it, and a jaw that has one shape is every
/// open viseme (batch 1291).
#[test]
fn the_shapes_of_a_tracked_face_are_kept_by_their_own_names() {
    let (_dir, s) = fixture();
    let dir = s.project.join("Assets");
    let file = dir.join("Model.prefab");
    let text = fs::read_to_string(&file)
        .unwrap()
        .replace("10202, guid: 0000000000000000e000000000000000", "4300000, guid: 55555555555555555555555555555555")
        .replace("  customEyeLookSettings: {}\n", "  customEyeLookSettings: {}\n  lipSync: 2\n  VisemeSkinnedMesh: {fileID: 310}\n  MouthOpenBlendShapeName: Flap\n");
    fs::write(&file, text).unwrap();
    fs::write(dir.join("Tri.asset.meta"), "guid: 55555555555555555555555555555555\n").unwrap();
    let names = ["Unused", "JawForward", "MouthDimpleLeft", "Flap", "jawForward", "mouthSmileRight"];
    let mut asset = String::from("%YAML 1.1\n--- !u!43 &4300000\nMesh:\n  m_Name: Tri\n  m_SubMeshes:\n  - firstByte: 0\n    indexCount: 3\n  m_Shapes:\n    vertices:\n");
    for k in 0..names.len() {
        asset += &format!("    - vertex: {{x: {}, y: 0, z: 0}}\n      normal: {{x: 0, y: 0, z: 0}}\n      tangent: {{x: 0, y: 0, z: 0}}\n      index: 1\n", k + 1);
    }
    asset += "    shapes:\n";
    (0..names.len()).for_each(|k| asset += &format!("    - firstVertex: {k}\n      vertexCount: 1\n"));
    asset += "    channels:\n";
    names.iter().enumerate().for_each(|(k, n)| asset += &format!("    - name: {n}\n      frameIndex: {k}\n      frameCount: 1\n"));
    asset += "  m_IndexBuffer: 000001000200\n  m_VertexData:\n    m_VertexCount: 3\n    m_Channels:\n    - stream: 0\n      offset: 0\n      format: 0\n      dimension: 3\n    m_DataSize: 36\n    _typelessdata: 000000000000000000000000000080400000000000000000000000000000803f00000000\n";
    fs::write(dir.join("Tri.asset"), asset).unwrap();
    let c = load(&s, &Limits::default()).unwrap();
    let kept: Vec<&str> = c.meshes[0].shapes.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(kept, ["JawForward", "Grin_L", "own:MouthDimpleLeft", "Flap", "Smile_R", "own:mouthSmileRight"]);
    let (jaw, open) = (Some((0, 3)), &c.visemes[10..15]);
    assert!(open.iter().all(|v| *v == jaw) && c.visemes[..10].iter().all(Option::is_none), "{:?}", c.visemes);
    let faces = orbiters_character::face::Faces::find(&c);
    let used: std::collections::HashSet<_> = faces.used().collect();
    assert!([(0, 0), (0, 1), (0, 3), (0, 4)].iter().all(|s| used.contains(s)) && !used.contains(&(0, 2)));
    assert!(!faces.by_itself().used().any(|s| s == (0, 0)), "Home moves no jaw forward");
    // Its face's file gone wrong, then gone: the log can say which (60669).
    fs::write(dir.join("Tri.asset"), "%YAML 1.1\n").unwrap();
    let why = |s: &_| load(s, &Limits::default()).err().and_then(|e| e.downcast_ref::<&'static str>().copied());
    assert_eq!(why(&s), Some("Could not read the avatar's face mesh: its mesh file was not understood"));
    fs::remove_file(dir.join("Tri.asset.meta")).unwrap();
    assert_eq!(why(&s), Some("Could not read the avatar's face mesh: its file is not in the project"));
}
