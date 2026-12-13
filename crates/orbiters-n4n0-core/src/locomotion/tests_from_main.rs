//! The tests of the locomotion module as they stood on main before the kit-free rewrite (batch 1210), kept so
//! that what worked then (detection, neutral standing, exact round trips, rapid switches) is still proven.

use super::*;

impl PosePlan {
    fn last_value(&self, name: &str) -> Option<&OscValue> {
        self.messages.iter().rev().find(|m| m.param == name).map(|m| &m.value)
    }
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

// Real parameter lists taken verbatim from each extracted package / public repo.
fn gogo_186_beyond_params() -> BTreeSet<String> {
    set(&[
        "VRCEmote", "Go/Float", "Go/PoseRadial", "Go/Stationary", "Go/Locomotion", "Go/Jump&Fall",
        "Go/StandIdle", "Go/StandType", "Go/CrouchIdle", "Go/ProneIdle", "Go/Swimming",
        "Go/PuppetX", "Go/PuppetY", "Go/Height", "Go/StandIdleMirror", "Go/CrouchIdleMirror",
        "Go/ProneIdleMirror", "Go/Dash", "Go/DashDistance", "Go/Dash/Right/FistWeight", "Go/Station/Chair",
    ])
}

fn gogo_186_params() -> BTreeSet<String> {
    set(&[
        "VRCEmote", "Go/Float", "Go/PoseRadial", "Go/Stationary", "Go/Locomotion", "Go/Jump&Fall",
        "Go/StandIdle", "Go/StandType", "Go/CrouchIdle", "Go/ProneIdle", "Go/Swimming",
        "Go/PuppetX", "Go/PuppetY", "Go/Height", "Go/StandIdleMirror", "Go/CrouchIdleMirror",
        "Go/ProneIdleMirror",
    ])
}

fn gogo_183_lastation_params() -> BTreeSet<String> {
    set(&[
        "VRCEmote", "Go/Float", "Go/PoseRadial", "Go/Stationary", "Go/Locomotion", "Go/Jump&Fall",
        "Go/StandIdle", "Go/CrouchIdle", "Go/ProneIdle", "Go/Swimming", "Go/PuppetX", "Go/PuppetY", "Go/Height",
    ])
}

fn gogo_broke_params() -> BTreeSet<String> {
    set(&[
        "VRCEmote", "Go/Float", "Go/Stationary", "Go/Locomotion", "Go/Jump&Fall",
        "Go/CrouchIdle", "Go/ProneIdle", "Go/ScaleFloat",
    ])
}

fn locofix_v7_params() -> BTreeSet<String> {
    set(&[
        "LocoFix/Stationary", "LocoFix/LocoFloat", "LocoFix/DesktopStandPose", "LocoFix/DesktopCrouchPose",
        "LocoFix/DesktopPronePose", "LocoFix/VRStandPose", "LocoFix/VRCrouchPose", "LocoFix/VRPronePose",
        "LocoFix/KeepPose", "LocoFix/DesktopDisLocomotion", "LocoFix/VRDisLocomotion",
        "LocoFix/FBTDisLocomotion", "LocoFix/DesktopProneHeadlock", "LocoFix/LocoFloatReapply",
        "LocoFix/VRPoseMode", "LocoFix/LocoFloatReset",
    ])
}

fn locofix_v6_params() -> BTreeSet<String> {
    set(&["DisLoco", "LocoStationary", "LocoPoseFloat", "LocoFloat", "LocoFloatReapply"])
}

fn nirvash_v10_params() -> BTreeSet<String> {
    set(&["SittingAnim", "PlaySpace", "PoseSpace", "Locomotion", "ResetPose"])
}

#[test]
fn detects_every_supported_system_from_real_package_parameter_lists() {
    let cat = Catalog::shipped();
    assert_eq!(cat.detect(&gogo_186_beyond_params()).unwrap().id, "gogoloco_1_8_6_beyond");
    assert_eq!(cat.detect(&gogo_186_params()).unwrap().id, "gogoloco_1_8_6");
    assert_eq!(cat.detect(&gogo_183_lastation_params()).unwrap().id, "gogoloco_1_8_3");
    assert_eq!(cat.detect(&gogo_broke_params()).unwrap().id, "gogoloco_broke");
    assert_eq!(cat.detect(&locofix_v7_params()).unwrap().id, "locofix_v7");
    assert_eq!(cat.detect(&locofix_v6_params()).unwrap().id, "locofix_v6");
    assert_eq!(cat.detect(&nirvash_v10_params()).unwrap().id, "nirvash_laydown_v10");
    assert!(cat.detect(&set(&["Hoodie", "Hue", "VRMode"])).is_none());
}

#[test]
fn ambiguous_avatars_and_neutral_standing_do_not_trigger_a_pose() {
    let now = Instant::now();
    let mut m = PoseCarryMachine::shipped();
    let cat = Catalog::shipped();
    assert!(cat.detect(&set(&["VRCEmote", "Go/Clothing"])).is_none());
    assert!(cat.detect(&set(&["SittingAnim", "Locomotion"])).is_none());
    // Batch 1210 changed this on purpose: an avatar with two add-ons is recognised (the first is driven, the other named).
    let both = cat.detect(&gogo_186_params().union(&nirvash_v10_params()).cloned().collect()).unwrap();
    assert_eq!(both.id, "gogoloco_1_8_6");
    assert_eq!(both.secondary_systems.len(), 1);
    for (src, values) in [(gogo_186_params(), BTreeMap::from([("Go/Float".into(), OscValue::Float(0.25))])),
        (gogo_186_params(), BTreeMap::from([("Go/StandIdle".into(), OscValue::Int(1)), ("Go/Float".into(), OscValue::Float(0.25))])),
        (gogo_186_params(), BTreeMap::from([("Go/Float".into(), OscValue::Float(0.0)), ("Go/Height".into(), OscValue::Float(1.0))])),
        (nirvash_v10_params(), BTreeMap::from([("SittingAnim".into(), OscValue::Int(0)), ("PlaySpace".into(), OscValue::Float(1.0))]))] {
        m.on_avatar_switch("source", true, now);
        m.on_avatar_parameters(Some("source"), &src, &values, now);
        m.on_avatar_switch("target", true, now);
        assert_eq!(m.on_avatar_parameters(Some("target"), &gogo_186_params(), &BTreeMap::new(), now), CarryAction::None);
    }
    // Batch 1210 added Lastation's custom poses (210..226), so 212 is a pose now; 200 is still no pose at all.
    let vals = BTreeMap::from([("VRCEmote".into(), OscValue::Int(200))]);
    assert!(cat.read_pose("gogoloco_1_8_3", &vals, None, true).is_none());
}

#[test]
fn gogo_crouch_zero_kneels_on_desktop_only() {
    let cat = Catalog::shipped();
    let mut values = BTreeMap::from([("Upright".into(), OscValue::Float(0.55)), // i18n: not shown
        ("Go/CrouchIdle".into(), OscValue::Int(0))]);
    for system in ["gogoloco_1_8_6", "gogoloco_1_8_3"] {
        assert_eq!(cat.read_pose(system, &values, None, false).unwrap().kind, PoseKind::Kneel);
        assert!(cat.read_pose(system, &values, None, true).is_none());
    }
    values.insert("Go/CrouchIdle".into(), OscValue::Int(42));
    assert!(cat.read_pose("gogoloco_1_8_6", &values, None, false).is_none());
}

#[test]
fn wetcat_stationary_side_lie_and_empty_slots_follow_the_blend_tree() {
    let cat = Catalog::shipped();
    let mut vals = BTreeMap::from([("LocoFix/VRPoseMode".into(), OscValue::Int(3)),
        ("LocoFix/Stationary".into(), OscValue::Bool(true)), ("LocoFix/VRPronePose".into(), OscValue::Int(2))]);
    let pose = cat.read_pose("locofix_v7", &vals, None, true).unwrap();
    let mapped = cat.plan_pose("nirvash_laydown_v10", &nirvash_v10_params(), &pose, false).unwrap();
    assert_eq!(mapped.last_value("SittingAnim"), Some(&OscValue::Int(2)));
    vals.insert("LocoFix/VRPronePose".into(), OscValue::Int(6));
    assert!(cat.read_pose("locofix_v7", &vals, None, true).is_none());
}

#[test]
fn driver_baselines_dormant_high_float_and_non_pose_controls() {
    let cat = Catalog::shipped();
    for (system, floor) in [("gogoloco_1_8_6", 0.026), ("gogoloco_1_8_3", 0.025)] {
        let vals = BTreeMap::from([("Go/Float".into(), OscValue::Float(floor))]);
        assert!(!cat.read_pose(system, &vals, Some(243), true).unwrap().height_custom);
    }
    let vals = BTreeMap::from([("Go/Float".into(), OscValue::Float(0.17)), ("Go/Height".into(), OscValue::Float(1.0)),
        ("Go/Dash".into(), OscValue::Bool(true)), ("Go/Station/Chair".into(), OscValue::Bool(true))]);
    let pose = cat.read_pose("gogoloco_1_8_6_beyond", &vals, Some(243), true).unwrap();
    let plan = cat.plan_pose("gogoloco_1_8_6_beyond", &gogo_186_beyond_params(), &pose, true).unwrap();
    assert_eq!(plan.last_value("Go/Height"), Some(&OscValue::Float(0.0)));
    assert!(!plan.messages.iter().any(|m| matches!(m.param.as_str(), "Go/Dash" | "Go/Station/Chair")));
    assert!(cat.plan_pose("gogoloco_1_8_6", &BTreeSet::new(), &pose, true).is_none());
    let mut playback = PosePlayback::default();
    let now = Instant::now();
    playback.start(&plan, now);
    let late = now + Duration::from_secs(2);
    let sent = playback.step(late);
    assert!(sent.iter().any(|m| m.value == OscValue::Int(243)));
    assert!(!sent.iter().any(|m| m.param == "Go/Float"));
    let mut adjusted = playback.clone();
    adjusted.observe("Go/Float", &OscValue::Float(0.026));
    adjusted.observe("Go/Float", &OscValue::Float(0.55));
    assert!(adjusted.step(late + Duration::from_secs(1)).iter().all(|m| m.param == "VRCEmote" && m.value == OscValue::Int(0)));
    assert!(adjusted.next_due().is_none());
    let mut disabled = playback.clone();
    disabled.cancel(None);
    let release = disabled.step(late + Duration::from_secs(1));
    assert_eq!(release.len(), 1);
    assert_eq!((&release[0].param[..], &release[0].value), ("VRCEmote", &OscValue::Int(0)));
    assert!(disabled.next_due().is_none());
    playback.observe("VRCEmote", &OscValue::Int(255));
    assert!(playback.step(late + Duration::from_secs(1)).is_empty());
}

#[test]
fn same_system_round_trip_is_exact_for_every_system() {
    let cat = Catalog::shipped();

    // 1. GoGo Loco 1.8.6: active pose emote 246 (sit crossed legs) + custom vertical float 0.50 + stationary.
    let gogo_vals = BTreeMap::from([
        ("VRCEmote".into(), OscValue::Int(0)), // momentary already released
        ("Go/Float".into(), OscValue::Float(0.50)),
        ("Go/Stationary".into(), OscValue::Bool(true)),
        ("Go/Locomotion".into(), OscValue::Bool(false)),
        ("Go/StandIdle".into(), OscValue::Int(1)),
        ("Go/CrouchIdle".into(), OscValue::Int(2)),
        ("Go/ProneIdle".into(), OscValue::Int(4)),
        ("Go/StandIdleMirror".into(), OscValue::Bool(true)),
    ]);
    let neutral = cat.read_pose("gogoloco_1_8_6", &gogo_vals, Some(246), false).unwrap();
    assert_eq!(neutral.kind, PoseKind::Sit);
    assert_eq!(neutral.variant, "sit_crossed");
    assert!(neutral.height_custom);
    assert!(neutral.stationary);
    let plan = cat.plan_pose("gogoloco_1_8_6", &gogo_186_params(), &neutral, false).unwrap();
    assert!(plan.exact);
    // Batch 1210 replaced the fixed 150/300/450 ms timeline by steps that wait for VRChat: the same presses, in the
    // same order (the pose, its release, the height held with 125, its release).
    let emotes: Vec<(String, OscValue)> = plan
        .steps
        .iter()
        .flat_map(|s| s.sends.iter().cloned())
        .filter(|(p, _)| p == "VRCEmote" || p == "Go/Float")
        .collect();
    assert_eq!(
        emotes,
        vec![
            ("VRCEmote".into(), OscValue::Int(246)),
            ("VRCEmote".into(), OscValue::Int(0)),
            ("VRCEmote".into(), OscValue::Int(125)),
            ("Go/Float".into(), OscValue::Float(0.50)),
            ("VRCEmote".into(), OscValue::Int(0)),
        ]
    );
    assert_eq!(plan.last_value("Go/Stationary"), Some(&OscValue::Bool(true)));
    // Batch 1210: a saved preference of the idle poses is the target avatar's own while a pose is carried.
    assert_eq!(plan.last_value("Go/StandIdleMirror"), None);

    // 2. WetCat Locomotion 7.0: VR prone stationary lay-on-back + custom float 0.45.
    let v7_vals = BTreeMap::from([
        ("LocoFix/Stationary".into(), OscValue::Bool(true)),
        ("LocoFix/VRPoseMode".into(), OscValue::Int(3)),
        ("LocoFix/VRPronePose".into(), OscValue::Int(0)),
        ("LocoFix/LocoFloat".into(), OscValue::Float(0.45)),
    ]);
    let neutral_v7 = cat.read_pose("locofix_v7", &v7_vals, None, true).unwrap();
    assert_eq!(neutral_v7.kind, PoseKind::Lie);
    assert_eq!(neutral_v7.variant, "lie_back_relax");
    let plan_v7 = cat.plan_pose("locofix_v7", &locofix_v7_params(), &neutral_v7, true).unwrap();
    assert!(plan_v7.exact);
    assert_eq!(plan_v7.last_value("LocoFix/VRPoseMode"), Some(&OscValue::Int(3)));
    assert_eq!(plan_v7.last_value("LocoFix/VRPronePose"), Some(&OscValue::Int(0)));
    assert_eq!(plan_v7.last_value("LocoFix/LocoFloat"), Some(&OscValue::Float(0.45)));
    assert!(plan_v7.messages.iter().any(|m| m.param == "LocoFix/LocoFloatReapply" && m.value == OscValue::Bool(true)));
    // Batch 1210: steps that wait for VRChat, so the pulse's times are relative: released at least 150 ms after it was set.
    let on = plan_v7.messages.iter().find(|m| m.param == "LocoFix/LocoFloatReapply" && m.value == OscValue::Bool(true)).unwrap().delay_ms;
    assert!(plan_v7.messages.iter().any(|m| m.param == "LocoFix/LocoFloatReapply" && m.value == OscValue::Bool(false) && m.delay_ms >= on + 150));

    // 3. WetCat Locomotion 6.02: crouch meditate sit (0.375) + stationary + float 0.5.
    let v6_vals = BTreeMap::from([
        ("Upright".into(), OscValue::Float(0.5)),
        ("LocoStationary".into(), OscValue::Bool(true)),
        ("LocoPoseFloat".into(), OscValue::Float(0.375)),
        ("LocoFloat".into(), OscValue::Float(0.5)),
    ]);
    let neutral_v6 = cat.read_pose("locofix_v6", &v6_vals, None, false).unwrap();
    assert_eq!(neutral_v6.kind, PoseKind::Sit);
    let plan_v6 = cat.plan_pose("locofix_v6", &locofix_v6_params(), &neutral_v6, false).unwrap();
    assert!(plan_v6.exact);
    assert_eq!(plan_v6.last_value("LocoPoseFloat"), Some(&OscValue::Float(0.375)));
    assert_eq!(plan_v6.last_value("LocoFloat"), Some(&OscValue::Float(0.5)));

    // 4. Nirvash v10: SittingAnim = 52 (sit crossed legs) + PlaySpace = 0.5 + stationary (Locomotion = false).
    let nirv_vals = BTreeMap::from([
        ("SittingAnim".into(), OscValue::Int(52)),
        ("PlaySpace".into(), OscValue::Float(0.5)),
        ("PoseSpace".into(), OscValue::Bool(true)),
        ("Locomotion".into(), OscValue::Bool(false)),
    ]);
    let neutral_n = cat.read_pose("nirvash_laydown_v10", &nirv_vals, None, false).unwrap();
    assert_eq!(neutral_n.kind, PoseKind::Sit);
    assert!(neutral_n.stationary, "Nirvash Locomotion=false means stationary");
    let plan_n = cat.plan_pose("nirvash_laydown_v10", &nirvash_v10_params(), &neutral_n, false).unwrap();
    assert!(plan_n.exact);
    assert_eq!(plan_n.last_value("SittingAnim"), Some(&OscValue::Int(52)));
    assert_eq!(plan_n.last_value("PlaySpace"), Some(&OscValue::Float(0.5)));
    assert_eq!(plan_n.last_value("Locomotion"), Some(&OscValue::Bool(false)));
}

#[test]
fn cross_system_matrix_preserves_kind_wherever_target_supports_it() {
    let cat = Catalog::shipped();
    let all_systems: Vec<&SystemDef> = cat.systems.iter().collect();
    let mut pairs_checked = 0usize;

    for src in &all_systems {
        for src_pose in &src.poses {
            let neutral = NeutralPose {
                kind: src_pose.kind,
                variant: src_pose.variant.clone(),
                facing: src_pose.facing,
                mirrored: false,
                height_offset_m: 1.0,
                height_custom: true,
                stationary: src_pose.stationary_only,
                no_locomotion: false,
                pose_space: false,
                flying: false,
                fly_trigger_mode: false,
                pose_radial: None,
                source_eye_height_m: None,
                exact: None, // force cross-system path
            };
            for dst in &all_systems {
                for vr_mode in [false, true] {
                    let dst_params: BTreeSet<String> = dst.parameters.iter().map(|p| p.name.clone()).collect();
                    let plan = cat.plan_pose(&dst.id, &dst_params, &neutral, vr_mode);
                    if dst.id == "gogoloco_broke" && src_pose.kind == PoseKind::Stand {
                        // Broke exposes crouch and prone idle selectors only.
                        assert!(plan.is_none());
                        continue;
                    }
                    let plan = plan.unwrap_or_else(|| panic!("no plan for {}:{} -> {}", src.id, src_pose.id, dst.id));
                    let target_pose = dst
                        .poses
                        .iter()
                        .find(|p| p.id == plan.target_pose_id)
                        .unwrap_or_else(|| panic!("unknown target pose {}", plan.target_pose_id));
                    let target_has_kind = dst
                        .poses
                        .iter()
                        .any(|p| p.kind == src_pose.kind && (!p.vr_only || vr_mode) && (!p.desktop_only || !vr_mode));
                    if target_has_kind {
                        assert_eq!(
                            target_pose.kind, src_pose.kind,
                            "kind lost for {}:{} ({:?}) -> {}:{} ({:?}) vr={vr_mode}",
                            src.id, src_pose.id, src_pose.kind, dst.id, target_pose.id, target_pose.kind
                        );
                    }
                    assert!(!plan.messages.is_empty(), "plan must emit messages for {} -> {}", src.id, dst.id);
                    pairs_checked += 1;
                }
            }
        }
    }
    assert!(pairs_checked > 500, "checked {pairs_checked} pose pairs");
}

#[test]
fn cross_system_height_converts_between_controller_curves() {
    let cat = Catalog::shipped();
    // WetCat LocoFix v7 at LocoFloat = 0.50 is exactly +2.0 m.
    let v7_vals = BTreeMap::from([
        ("LocoFix/Stationary".into(), OscValue::Bool(false)),
        ("LocoFix/VRPoseMode".into(), OscValue::Int(2)),
        ("LocoFix/VRCrouchPose".into(), OscValue::Int(3)), // Meditate Sit
        ("LocoFix/LocoFloat".into(), OscValue::Float(0.50)),
    ]);
    let neutral = cat.read_pose("locofix_v7", &v7_vals, None, true).unwrap();
    assert!((neutral.height_offset_m - 2.0).abs() < 0.02, "expected +2.0 m, got {}", neutral.height_offset_m);

    // Convert to Nirvash (0..1 => 0..3.7 m): +2.0 m => ~0.5405, and Meditate Sit => Sitting Legs Crossed (52).
    let to_nirv = cat.plan_pose("nirvash_laydown_v10", &nirvash_v10_params(), &neutral, true).unwrap();
    assert_eq!(to_nirv.last_value("SittingAnim"), Some(&OscValue::Int(52)));
    let Some(OscValue::Float(ps)) = to_nirv.last_value("PlaySpace") else { panic!("missing PlaySpace") };
    assert!((ps - (2.0 / 3.71436593)).abs() < 0.02, "expected ~0.54, got {ps}");

    // Negative height (-0.8 m) into Nirvash clamps at 0.0 and notes BelowFloorUnsupported.
    let below = NeutralPose {
        kind: PoseKind::Sit,
        variant: "sit_crossed".into(),
        facing: Facing::Forward,
        mirrored: false,
        height_offset_m: -0.8,
        height_custom: true,
        stationary: true,
        no_locomotion: false,
        pose_space: false,
        flying: false,
        fly_trigger_mode: false,
        pose_radial: None,
        source_eye_height_m: None,
        exact: None,
    };
    let clamped = cat.plan_pose("nirvash_laydown_v10", &nirvash_v10_params(), &below, false).unwrap();
    assert_eq!(clamped.last_value("PlaySpace"), Some(&OscValue::Float(0.0)));
    assert!(clamped.limitations.contains(&Limitation::BelowFloorUnsupported));
}

#[test]
fn timing_state_machine_handles_late_params_vrchat_override_and_user_cancel() {
    let mut m = PoseCarryMachine::shipped();
    let t0 = Instant::now();

    // Avatar A has GoGo Loco 1.8.6, user sits crossed legs (246) and floats up.
    let a_vals = BTreeMap::from([
        ("Go/Float".into(), OscValue::Float(0.45)),
        ("Go/Stationary".into(), OscValue::Bool(true)),
    ]);
    assert_eq!(m.on_avatar_parameters(Some("avtr_a"), &gogo_186_params(), &a_vals, t0), CarryAction::None);
    assert_eq!(m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), t0 + Duration::from_millis(50)), CarryAction::None);
    assert_eq!(m.on_incoming_parameter("VRCEmote", &OscValue::Int(0), t0 + Duration::from_millis(200)), CarryAction::None);
    assert_eq!(m.last_pose_emote(), Some(246));

    // Switch to Avatar B (Nirvash v10) with keep_pose = true.
    let t1 = t0 + Duration::from_secs(1);
    m.on_avatar_switch("avtr_b", true, t1);
    assert!(m.is_active());

    // Late parameters: first empty parameter poll keeps waiting.
    assert_eq!(m.on_avatar_parameters(Some("avtr_b"), &BTreeSet::new(), &BTreeMap::new(), t1 + Duration::from_millis(500)), CarryAction::None);
    assert!(m.is_active());

    // Now Avatar B's parameters arrive!
    let t2 = t1 + Duration::from_secs(2);
    let action = m.on_avatar_parameters(Some("avtr_b"), &nirvash_v10_params(), &BTreeMap::new(), t2);
    let CarryAction::Apply(plan) = action else { panic!("expected Apply, got {action:?}") };
    assert_eq!(plan.last_value("SittingAnim"), Some(&OscValue::Int(52)));

    // An intentional return to the default is indistinguishable from a controller reset.
    for ms in [50, 800, 1700] {
        assert_eq!(m.on_incoming_parameter("SittingAnim", &OscValue::Int(0), t2 + Duration::from_millis(ms)), CarryAction::None);
        assert!(!m.is_active());
    }
}

#[test]
fn rapid_switch_preserves_original_pose_until_final_avatar_loads() {
    let mut m = PoseCarryMachine::shipped();
    let t0 = Instant::now();
    m.on_avatar_parameters(Some("avtr_a"), &nirvash_v10_params(), &BTreeMap::from([("SittingAnim".into(), OscValue::Int(1))]), t0);
    // Switch A -> B -> C before B's parameters ever arrive.
    m.on_avatar_switch("avtr_b", true, t0 + Duration::from_secs(1));
    m.on_avatar_switch("avtr_c", true, t0 + Duration::from_secs(2));
    let action = m.on_avatar_parameters(Some("avtr_c"), &gogo_186_params(), &BTreeMap::new(), t0 + Duration::from_secs(3));
    let CarryAction::Apply(plan) = action else { panic!("expected Apply on C, got {action:?}") };
    // Lay on back (SittingAnim=1) -> GoGo Loco lie_back (emote 241).
    assert!(plan.messages.iter().any(|msg| msg.param == "VRCEmote" && msg.value == OscValue::Int(241)));
}
