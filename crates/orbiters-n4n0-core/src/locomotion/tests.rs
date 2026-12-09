//! Unit tests for kit-free locomotion detection, local VRChat OSC config parsing,
//! live-OSC schema learning, metres-based height mapping, sequence driver recovery,
//! and privacy-safe diagnostics tracing. Never touches real user folders or the network.

use super::*;
use orbiters_core::osc::OscValue;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| (*s).to_string()).collect()
}

fn schema_of(names: &[&str]) -> AvatarSchema {
    AvatarSchema::from_names(&set(names), Catalog::shipped())
}

fn schema_typed(entries: &[(&str, ParamType, bool)]) -> AvatarSchema {
    let mut s = AvatarSchema::new();
    for &(name, param_type, writable) in entries {
        s.insert(AvatarParamSchema {
            name: name.to_string(),
            param_type,
            writable,
            readable: true,
        });
    }
    s
}

#[test]
fn detects_gogoloco_variants_with_go_vrcemote_and_vrcfury_prefixes_and_dual_systems() {
    let cat = Catalog::shipped();

    // 1. GoGo Loco 1.8.6 Beyond with VRCFury `Go/VRCEmote` ONLY (no `VRCEmote`).
    let beyond_go = schema_of(&[
        "Go/VRCEmote",
        "Go/Float",
        "Go/Stationary",
        "Go/StandType",
        "Go/StandIdle",
        "Go/CrouchIdle",
        "Go/ProneIdle",
        "Go/StandIdleMirror",
        "Go/Station/Chair",
        "Go/Dash",
    ]);
    let det = cat.detect_all(&beyond_go);
    assert_eq!(det.len(), 1);
    assert_eq!(det[0].id, "gogoloco_1_8_6_beyond");
    assert_eq!(det[0].resolve("VRCEmote"), "Go/VRCEmote");

    // 2. Both `Go/VRCEmote` AND stock `VRCEmote` present -> prioritizes `Go/VRCEmote`!
    let mut both = beyond_go.clone();
    both.insert(AvatarParamSchema {
        name: "VRCEmote".into(),
        param_type: ParamType::Int,
        writable: true,
        readable: true,
    });
    let det_both = cat.detect_all(&both);
    assert_eq!(det_both[0].resolve("VRCEmote"), "Go/VRCEmote");

    // 3. VRCFury `VF3_VRCEmote` prefix fallback.
    let vf = schema_of(&[
        "VF3_VRCEmote",
        "Go/Float",
        "Go/Stationary",
        "Go/Locomotion",
        "Go/StandType",
        "Go/StandIdle",
        "Go/CrouchIdle",
        "Go/ProneIdle",
    ]);
    let det_vf = cat.detect_all(&vf);
    assert_eq!(det_vf.first().map(|d| d.id.as_str()), Some("gogoloco_1_8_6"));
    assert_eq!(det_vf[0].resolve("VRCEmote"), "VF3_VRCEmote");

    // 4. Wrong parameter type is rejected (VRCEmote as Bool instead of Int).
    let wrong_types = schema_typed(&[
        ("VRCEmote", ParamType::Bool, true),
        ("Go/Float", ParamType::Float, true),
        ("Go/Stationary", ParamType::Bool, true),
    ]);
    assert!(cat.detect_all(&wrong_types).is_empty(), "mismatched type must reject");

    // 5. Dual-system avatar (GoGo Loco 1.8.6 + Nirvash v10) detects BOTH instead of returning None.
    let dual = schema_of(&[
        "Go/VRCEmote",
        "Go/Float",
        "Go/Stationary",
        "Go/Locomotion",
        "Go/StandType",
        "Go/StandIdle",
        "Go/CrouchIdle",
        "Go/ProneIdle",
        "SittingAnim",
        "PlaySpace",
        "PoseSpace",
        "Locomotion",
    ]);
    let det_dual = cat.detect_all(&dual);
    assert_eq!(det_dual.len(), 2, "expected both GoGo and Nirvash: {det_dual:?}");
    assert_eq!(det_dual[0].id, "gogoloco_1_8_6");
    assert_eq!(det_dual[1].id, "nirvash_laydown_v10");
}

#[test]
fn param_def_accepts_floats_outside_unit_range_and_checks_types() {
    let cat = Catalog::shipped();
    // Float parameters like Go/Float or PlaySpace accept any finite float (including slightly outside 0..1).
    assert!(cat.matches_parameter_type("Go/Float", &OscValue::Float(1.5)));
    assert!(cat.matches_parameter_type("Go/Float", &OscValue::Float(-0.2)));
    assert!(cat.matches_parameter_type("Go/VRCEmote", &OscValue::Int(246)));
    assert!(cat.matches_parameter_type("VF12_VRCEmote", &OscValue::Int(253)));
    assert!(!cat.matches_parameter_type("Go/VRCEmote", &OscValue::Bool(true)));
    assert!(!cat.matches_parameter_type("Go/Stationary", &OscValue::Float(0.5)));
}

#[test]
fn reads_local_vrchat_osc_config_json_from_temp_dir_including_bom() {
    let tmp = std::env::temp_dir().join(format!(
        "orbiters-osc-cfg-test-{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    let avatars_dir = tmp.join("usr_fake_0000").join("Avatars");
    std::fs::create_dir_all(&avatars_dir).unwrap();
    let cfg_path = avatars_dir.join("avtr_test_gogo.json");
    // Include UTF-8 BOM just like VRChat's Newtonsoft.Json writer on Windows!
    let json = "\u{feff}{\
        \"id\":\"avtr_test_gogo\",\
        \"name\":\"Test Avatar\",\
        \"parameters\":[\
            {\"name\":\"Go/VRCEmote\",\"input\":{\"address\":\"/avatar/parameters/Go/VRCEmote\",\"type\":\"Int\"},\"output\":{\"address\":\"/avatar/parameters/Go/VRCEmote\",\"type\":\"Int\"}},\
            {\"name\":\"Go/Float\",\"input\":{\"address\":\"/avatar/parameters/Go/Float\",\"type\":\"Float\"},\"output\":{\"address\":\"/avatar/parameters/Go/Float\",\"type\":\"Float\"}},\
            {\"name\":\"Go/Stationary\",\"input\":{\"address\":\"/avatar/parameters/Go/Stationary\",\"type\":\"Bool\"},\"output\":{\"address\":\"/avatar/parameters/Go/Stationary\",\"type\":\"Bool\"}},\
            {\"name\":\"ReadOnlyFlag\",\"output\":{\"address\":\"/avatar/parameters/ReadOnlyFlag\",\"type\":\"Bool\"}}\
        ]\
    }";
    std::fs::write(&cfg_path, json).unwrap();

    let parsed = read_avatar_osc_config_in(&tmp, "avtr_test_gogo").expect("parsed config");
    assert!(parsed.is_writable("Go/VRCEmote"));
    assert!(parsed.is_writable("Go/Float"));
    assert!(parsed.is_writable("Go/Stationary"));
    assert!(!parsed.is_writable("ReadOnlyFlag"), "output-only param must not be writable");
    assert_eq!(parsed.get("Go/VRCEmote").map(|p| p.param_type), Some(ParamType::Int));
    assert_eq!(parsed.get("Go/Float").map(|p| p.param_type), Some(ParamType::Float));
    assert_eq!(parsed.get("Go/Stationary").map(|p| p.param_type), Some(ParamType::Bool));

    let det = Catalog::shipped().detect_all(&parsed);
    assert_eq!(det.first().map(|d| d.id.as_str()), Some("gogoloco_broke"));
    assert_eq!(det[0].resolve("VRCEmote"), "Go/VRCEmote");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn live_osc_learning_detects_system_and_tracks_values_before_schema_arrives() {
    let mut machine = PoseCarryMachine::default();
    let mut now = Instant::now();

    // No OSCQuery and no local JSON config yet: avatar sends live OSC parameters on startup.
    assert!(machine.current_system().is_none());
    let _ = machine.on_incoming_parameter("VRMode", &OscValue::Int(1), now);
    let _ = machine.on_incoming_parameter("EyeHeightAsMeters", &OscValue::Float(1.6), now);
    let _ = machine.on_incoming_parameter("Go/Stationary", &OscValue::Bool(true), now);
    let _ = machine.on_incoming_parameter("Go/Float", &OscValue::Float(0.50), now);
    let _ = machine.on_incoming_parameter("Go/VRCEmote", &OscValue::Int(246), now);
    let _ = machine.on_incoming_parameter("Go/VRCEmote", &OscValue::Int(0), now);

    // Live OSC learning recognized GoGo Loco without OSCQuery or JSON!
    assert_eq!(machine.current_system().map(|s| s.id.as_str()), Some("gogoloco_broke"));
    let pose = machine.current_pose().expect("captured pose from live OSC");
    assert_eq!(pose.exact.as_ref().and_then(|e| e.active_emote), Some(246));
    assert!(pose.stationary);
    assert!(pose.height_custom && pose.height_offset_m > 0.5, "eye-scaled metres computed: {}", pose.height_offset_m);

    // Switch to Avatar B with keep_pose = true -> vr_mode must be preserved across the switch!
    now += Duration::from_secs(1);
    machine.on_avatar_switch("avtr_b", true, now);
    // Feed target Nirvash parameters purely via live OSC (no JSON, no OSCQuery).
    let _ = machine.on_incoming_parameter("SittingAnim", &OscValue::Int(0), now);
    let _ = machine.on_incoming_parameter("PlaySpace", &OscValue::Float(0.0), now);
    let _ = machine.on_incoming_parameter("PoseSpace", &OscValue::Bool(false), now);
    let _ = machine.on_incoming_parameter("Locomotion", &OscValue::Bool(false), now);
    assert_eq!(machine.current_system().map(|s| s.id.as_str()), Some("nirvash_laydown_v10"));

    // After init_settle_ms, tick emits the carry plan!
    now += Duration::from_millis(350);
    let action = machine.tick(now);
    let CarryAction::Apply(plan) = action else {
        panic!("expected Apply after settle, got {action:?}");
    };
    assert_eq!(plan.target_system_id, "nirvash_laydown_v10");
    assert!(plan.steps.iter().any(|s| s.sends.iter().any(|(p, _)| p == "PlaySpace")), "height carried to Nirvash");
}

#[test]
fn cross_system_height_converts_in_meters_for_gogoloco_wetcat_and_nirvash() {
    let cat = Catalog::shipped();
    let gogo_sys = cat.system("gogoloco_1_8_6").unwrap();
    let wetcat_sys = cat.system("locofix_v7").unwrap();
    let nirvash_sys = cat.system("nirvash_laydown_v10").unwrap();
    let gogo = gogo_sys.height.as_ref().unwrap();
    let wetcat = wetcat_sys.height.as_ref().unwrap();
    let nirvash = nirvash_sys.height.as_ref().unwrap();
    let gogo_pose = &gogo_sys.poses[0];
    let wc_pose = &wetcat_sys.poses[0];
    let nv_pose = nirvash_sys.poses.iter().find(|p| p.id == "sit_52").unwrap();

    // Neutral raw values map to ~0m on every system.
    assert!(gogo.raw_to_meters(0.25, None, 0.25, Some(gogo_pose), 1.5).abs() < 0.05);
    assert!(wetcat.raw_to_meters(0.25, None, 0.25, Some(wc_pose), 1.5).abs() < 0.05);
    assert!(nirvash.raw_to_meters(0.0, None, 0.0, Some(nv_pose), 1.5).abs() < 0.05);

    // GoGo raw=1.0 is ~5.0m world height above floor regardless of eye height!
    for eye in [1.0f32, 1.5, 2.0] {
        let base_world = gogo.raw_to_meters(1.0, None, 0.0, Some(gogo_pose), eye);
        assert!((base_world - 5.0).abs() < 0.15, "GoGo top at eye={eye}m was {base_world:.2}m");
        // Round-trip metres -> raw -> metres on GoGo relative to neutral 0.25.
        let (raw, raw_h, _) = gogo.meters_to_raw(1.8, 0.25, gogo_pose, eye, false).unwrap();
        let back = gogo.raw_to_meters(raw, raw_h, 0.25, Some(gogo_pose), eye);
        assert!((back - 1.8).abs() < 0.08, "GoGo round-trip failed at eye={eye}: {back:.2}");
    }

    // Round-trip WetCat <-> Nirvash at +1.5m.
    let (wc_raw, _, _) = wetcat.meters_to_raw(1.5, 0.25, wc_pose, 1.5, false).unwrap();
    let wc_m = wetcat.raw_to_meters(wc_raw, None, 0.25, Some(wc_pose), 1.5);
    assert!((wc_m - 1.5).abs() < 0.05);
    let (nv_raw, _, _) = nirvash.meters_to_raw(wc_m, 0.0, nv_pose, 1.5, false).unwrap();
    let expected_nv = 1.5 / nv_pose.height_scale.unwrap_or(3.714366);
    assert!((nv_raw - expected_nv).abs() < 0.03, "1.5m on Nirvash sit_52 should be ~{expected_nv:.3}, got {nv_raw:.3}");
}

#[test]
fn driver_retries_then_rolls_back_to_neutral_on_readback_timeout() {
    let cat = Catalog::shipped();
    let schema = schema_of(&["SittingAnim", "PlaySpace", "PoseSpace", "Locomotion"]);
    let det = cat.detect_all(&schema).remove(0);
    let neutral = NeutralPose {
        kind: PoseKind::Sit,
        variant: "sit_crossed".into(),
        facing: Facing::Forward,
        mirrored: false,
        height_offset_m: 1.5,
        height_custom: true,
        stationary: true,
        no_locomotion: true,
        pose_space: false,
        flying: false,
        fly_trigger_mode: false,
        pose_radial: None,
        source_eye_height_m: Some(1.5),
        exact: Some(ExactOrigin {
            system_id: "nirvash_laydown_v10".into(),
            family: "nirvash".into(),
            pose_id: Some("sit_crossed".into()),
            active_emote: Some(52),
            fly_emote: None,
            raw_params: BTreeMap::from([
                ("SittingAnim".into(), OscValue::Int(52)),
                ("Locomotion".into(), OscValue::Bool(false)),
            ]),
            raw_float: Some(0.5),
            raw_height: None,
            pose_default_float: Some(0.0),
            pose_radial: None,
        }),
    };
    let plan = cat.plan_pose_for_detected(&det, &schema, &neutral, false, Some(1.5)).unwrap();
    let mut pb = PosePlayback::default();
    let mut now = Instant::now();
    pb.start(&plan, now);

    let mut sent = Vec::new();
    let mut failed_outcome = None;
    // Never feed any OSC read-back echo -> must retry, fail once, and send neutral rollback (SittingAnim=0, PlaySpace=0).
    for _ in 0..400 {
        let tick = pb.step_with_events(now);
        sent.extend(tick.messages);
        if let Some(o) = tick.outcome {
            failed_outcome = Some(o);
        }
        now += Duration::from_millis(50);
        if !pb.is_active() {
            break;
        }
    }
    assert!(
        matches!(failed_outcome, Some(DriverOutcome::Failed { .. })),
        "expected Failed outcome on missing read-back, got {failed_outcome:?}"
    );
    let sit_sends = sent.iter().filter(|m| m.param == "SittingAnim" && m.value == OscValue::Int(52)).count();
    assert!(sit_sends >= 2, "expected at least one retry before rollback, got {sit_sends}");
    assert!(
        sent.iter().any(|m| m.param == "SittingAnim" && m.value == OscValue::Int(0)),
        "rollback must reset SittingAnim to 0: {sent:?}"
    );
}

#[test]
fn driver_aborts_on_user_takeover_and_releases_held_button_cleanly() {
    let cat = Catalog::shipped();
    let schema = schema_of(&["Go/VRCEmote", "Go/Float", "Go/Stationary"]);
    let det = cat.detect_all(&schema).remove(0);
    let neutral = NeutralPose {
        kind: PoseKind::Sit,
        variant: "sit_crossed".into(),
        facing: Facing::Forward,
        mirrored: false,
        height_offset_m: 1.5,
        height_custom: true,
        stationary: true,
        no_locomotion: false,
        pose_space: false,
        flying: false,
        fly_trigger_mode: false,
        pose_radial: None,
        source_eye_height_m: Some(1.5),
        exact: Some(ExactOrigin {
            system_id: "gogoloco_broke".into(),
            family: "gogoloco".into(),
            pose_id: Some("emote_246".into()),
            active_emote: Some(246),
            fly_emote: None,
            raw_params: BTreeMap::from([("Go/Stationary".into(), OscValue::Bool(true))]),
            raw_float: Some(0.60),
            raw_height: None,
            pose_default_float: Some(0.19),
            pose_radial: None,
        }),
    };
    let plan = cat.plan_pose_for_detected(&det, &schema, &neutral, false, Some(1.5)).unwrap();
    let mut pb = PosePlayback::default();
    let mut now = Instant::now();
    pb.start(&plan, now);

    // Advance past persistent_prefs step if present so we reach the Go/VRCEmote=246 hold step.
    let mut held_sent = false;
    for _ in 0..10 {
        let tick = pb.step_with_events(now);
        if tick.messages.iter().any(|m| m.param == "Go/VRCEmote" && m.value == OscValue::Int(246)) {
            held_sent = true;
            break;
        }
        for m in &tick.messages {
            pb.observe_at(&m.param, &m.value, now);
        }
        now += Duration::from_millis(25);
    }
    assert!(held_sent, "expected Go/VRCEmote=246 hold step to fire");

    // User manually toggles Go/Stationary off while we hold Go/VRCEmote=246 -> abort AND release Go/VRCEmote=0!
    now += Duration::from_millis(40);
    pb.observe_at("Go/Stationary", &OscValue::Bool(false), now);
    let tick2 = pb.step_with_events(now);
    assert!(
        tick2.messages.iter().any(|m| m.param == "Go/VRCEmote" && m.value == OscValue::Int(0)),
        "aborting while holding button must release it: {:?}",
        tick2.messages
    );
    assert!(!pb.is_active());
}

#[test]
fn diagnostics_trace_writes_jsonl_to_temp_file_without_personal_data() {
    let tmp = std::env::temp_dir().join(format!(
        "orbiters-trace-test-{}.jsonl",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    let mut ev = TraceEvent::new(TraceKind::Verified);
    ev.source_system = Some("gogoloco_1_8_6_beyond".into());
    ev.target_system = Some("gogoloco_1_8_3".into());
    ev.pose_id = Some("emote_246".into());
    ev.exact = Some(true);
    ev.elapsed_ms = Some(840);
    ev.params.push(TraceParam::from_osc("Go/VRCEmote", &OscValue::Int(246)));
    append_trace_to(&tmp, &ev);

    let raw = std::fs::read_to_string(&tmp).unwrap();
    assert!(raw.contains("\"kind\":\"verified\""));
    assert!(raw.contains("\"target_system\":\"gogoloco_1_8_3\""));
    assert!(!raw.contains("avtr_"), "must never log avatar IDs");
    assert!(!raw.contains("usr_"), "must never log user IDs");
    let _ = std::fs::remove_file(&tmp);
}
