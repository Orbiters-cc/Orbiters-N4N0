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
fn driver_retries_then_fails_without_standing_up_when_the_avatar_refuses_the_pose() {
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
    // The avatar answers every SittingAnim write with 0 (its own driver refuses the pose) -> must retry, fail once,
    // and never stand the player up itself (no SittingAnim=0 sent by N4N0).
    for _ in 0..400 {
        let tick = pb.step_with_events(now);
        let refused = tick.messages.iter().any(|m| m.param == "SittingAnim");
        sent.extend(tick.messages);
        if refused {
            pb.observe_at("SittingAnim", &OscValue::Int(0), now + Duration::from_millis(20));
        }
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
        !sent.iter().any(|m| m.param == "SittingAnim" && m.value == OscValue::Int(0)),
        "a failed carry must not reset the pose (it would stand the player up): {sent:?}"
    );
    assert!(
        !sent.iter().any(|m| m.param == "PlaySpace" && m.value == OscValue::Float(0.0)),
        "a failed carry must not reset the height: {sent:?}"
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

/// An OSC config as VRChat writes it (`OSC/<usr>/Avatars/<avtr>.json`), from `(name, type)`; every entry has an
/// input and an output, as VRChat writes them for expression parameters.
fn vrchat_config(params: &[(&str, &str)]) -> AvatarSchema {
    let entries: Vec<serde_json::Value> = params
        .iter()
        .map(|(n, t)| {
            let address = format!("/avatar/parameters/{n}");
            serde_json::json!({ "name": n, "input": { "address": address, "type": t }, "output": { "address": address, "type": t } })
        })
        .collect();
    let text = serde_json::json!({ "id": "avtr_test", "name": "Test", "parameters": entries }).to_string();
    osc_config::parse_avatar_osc_config(&text).expect("a config VRChat writes parses")
}

/// The GoGo Loco parameters of the owner's three most recent GoGo Loco avatars (names and types only, from VRChat's
/// configs on 2026-12-10): one newer GoGo Loco on stock `VRCEmote`, one Beyond through VRCFury (`Go/VRCEmote` and a
/// `VF68_` copy of a parameter). All three must be recognised as GoGo Loco, with the emote parameter they really have.
#[test]
fn the_owners_recent_gogo_loco_avatars_are_recognised_with_their_own_emote_parameter() {
    let newer_stock = vrchat_config(&[
        ("Go/JSRF/Timer", "Bool"), ("Go/FloatEnd", "Bool"), ("Go/Jump", "Bool"), ("Go/HipDriftX", "Float"),
        ("Go/FloatSave", "Float"), ("Go/Action", "Bool"), ("Go/Mirror", "Bool"), ("Go/FloatFactor", "Float"),
        ("Go/PosePlaySpace", "Bool"), ("Go/Pose", "Bool"), ("Go/Crouch", "Bool"), ("Go/Prone", "Bool"),
        ("Go/PuppetY", "Float"), ("Go/PuppetX", "Float"), ("Go/Swimming", "Bool"), ("Go/ProneIdle", "Int"),
        ("Go/CrouchIdle", "Int"), ("Go/StandIdle", "Int"), ("Go/Jump&Fall", "Bool"), ("Go/PoseRadial", "Float"),
        ("Go/Height", "Float"), ("Go/Locomotion", "Bool"), ("Go/Stationary", "Bool"), ("Go/Float", "Float"),
        ("VRCEmote", "Int"),
    ]);
    let beyond_vrcfury = vrchat_config(&[
        ("Go/VRModeProxy", "Float"), ("Go/FloatEnd", "Bool"), ("Go/FloatFactor", "Float"), ("Go/Action", "Bool"),
        ("Go/Mirror", "Bool"), ("Go/Pose", "Bool"), ("Go/DashDirection", "Bool"), ("VF68_Go/Station/Chair", "Bool"),
        ("Go/Station/Chair", "Bool"), ("Go/Dash/Right/FistWeight", "Bool"), ("Go/DashDistance", "Float"), ("Go/Dash", "Bool"),
        ("Go/ProneIdleMirror", "Bool"), ("Go/CrouchIdleMirror", "Bool"), ("Go/StandIdleMirror", "Bool"), ("Go/Height", "Float"),
        ("Go/PuppetY", "Float"), ("Go/PuppetX", "Float"), ("Go/Swimming", "Bool"), ("Go/ProneIdle", "Int"),
        ("Go/CrouchIdle", "Int"), ("Go/StandType", "Int"), ("Go/StandIdle", "Int"), ("Go/Jump&Fall", "Bool"),
        ("Go/Locomotion", "Bool"), ("Go/Stationary", "Bool"), ("Go/PoseRadial", "Float"), ("Go/Float", "Float"),
        ("Go/VRCEmote", "Int"),
    ]);
    let cat = Catalog::shipped();
    let a = cat.detect_schema(&newer_stock).expect("the newer GoGo Loco on stock VRCEmote is recognised");
    assert_eq!(a.family, "gogoloco");
    assert_eq!(a.resolve("VRCEmote"), "VRCEmote");
    assert_eq!(a.resolve("Go/Float"), "Go/Float");
    let b = cat.detect_schema(&beyond_vrcfury).expect("the VRCFury Beyond is recognised");
    assert_eq!(b.id, "gogoloco_1_8_6_beyond");
    assert_eq!(b.resolve("VRCEmote"), "Go/VRCEmote", "the emote goes where this avatar has it");
}

/// `VRCEmote` is VRChat's own emote parameter on avatars with no locomotion add-on at all; with it alone (or beside
/// an unrelated parameter that merely starts with `Go/`), nothing is recognised and nothing is ever written.
#[test]
fn plain_vrcemote_never_passes_for_gogo_loco() {
    let cat = Catalog::shipped();
    let plain = vrchat_config(&[("VRCEmote", "Int"), ("Hoodie", "Bool"), ("Size", "Float")]);
    assert!(cat.detect_all(&plain).is_empty());
    let chair_only = vrchat_config(&[("VRCEmote", "Int"), ("Go/Station/Chair", "Bool")]);
    assert!(cat.detect_all(&chair_only).is_empty());
    // A wrongly typed Go/Float (an Int someone named so) is not GoGo Loco's.
    let wrong_type = vrchat_config(&[("VRCEmote", "Int"), ("Go/Float", "Int"), ("Go/Stationary", "Bool")]);
    assert!(cat.detect_all(&wrong_type).is_empty());

    // Switching onto such an avatar while sitting sends nothing.
    let mut m = PoseCarryMachine::shipped();
    let t0 = Instant::now();
    let src = vrchat_config(&[("VRCEmote", "Int"), ("Go/Float", "Float"), ("Go/Stationary", "Bool"), ("Go/StandIdle", "Int")]);
    let _ = m.on_local_osc_config("avtr_a", &src, t0);
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), t0);
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(0), t0 + Duration::from_millis(200));
    m.on_avatar_switch("avtr_b", true, t0 + Duration::from_secs(2));
    assert!(m.is_active(), "a pose was in force and is waiting for the next avatar");
    let mut now = t0 + Duration::from_secs(2);
    let mut action = m.on_local_osc_config("avtr_b", &plain, now);
    for _ in 0..40 {
        now += Duration::from_millis(100);
        let a = m.on_incoming_parameter("Upright", &OscValue::Float(1.0), now);
        if !matches!(a, CarryAction::None) {
            action = a;
            break;
        }
        action = m.tick(now);
        if !matches!(action, CarryAction::None) {
            break;
        }
    }
    assert!(!matches!(action, CarryAction::Apply(_)), "nothing is planned for an avatar without an add-on: {action:?}");
}

/// VRChat sends a parameter's value only when it changes: a carried value the new avatar already has (here
/// `Go/Stationary = false`, its default) is never echoed. The carry must still finish as verified, and nothing may be
/// written after it (no "could not restore", no reset).
#[test]
fn a_carried_value_the_avatar_already_has_needs_no_echo() {
    use super::driver::{CarryStep, DriverOutcome, PosePlayback, ReadbackCond};
    let plan = PosePlan {
        steps: vec![
            CarryStep {
                label: "persistent_prefs".into(),
                sends: vec![("Go/Stationary".into(), OscValue::Bool(false))],
                holds_button: None,
                min_hold_ms: 40,
                expect: None,
                expect_timeout_ms: 0,
                max_retries: 0,
            },
            CarryStep {
                label: "emote_press_246".into(),
                sends: vec![("VRCEmote".into(), OscValue::Int(246))],
                holds_button: Some(("VRCEmote".into(), OscValue::Int(246))),
                min_hold_ms: 160,
                expect: Some(ReadbackCond::eq_int("VRCEmote", 246)),
                expect_timeout_ms: 800,
                max_retries: 2,
            },
            CarryStep {
                label: "emote_release_246".into(),
                sends: vec![("VRCEmote".into(), OscValue::Int(0))],
                holds_button: None,
                min_hold_ms: 200,
                expect: Some(ReadbackCond::eq_int("VRCEmote", 0)),
                expect_timeout_ms: 800,
                max_retries: 2,
            },
        ],
        verify: vec![ReadbackCond::eq_bool("Go/Stationary", false), ReadbackCond::eq_int("VRCEmote", 0)],
        target_system_id: "gogoloco_1_8_3".into(),
        target_system_name: "GoGo Loco 1.8.3".into(),
        target_pose_id: "emote_246".into(),
        exact: true,
        rollback: Vec::new(),
        messages: Vec::new(),
        limitations: Vec::new(),
        emote_param: Some("VRCEmote".into()),
        entry_float: None,
        entry_radial: None,
        stationary_target: false,
        pose_flag: None,
        height: None,
    };
    let mut pb = PosePlayback::default();
    let mut now = Instant::now();
    // Only what VRChat sent since the switch is known: nothing about Go/Stationary.
    pb.start_with_values(&plan, &BTreeMap::new(), now);
    let mut outcome = None;
    let mut sent = Vec::new();
    for _ in 0..200 {
        let tick = pb.step_with_events(now);
        for m in &tick.messages {
            // VRChat echoes only what changed: VRCEmote changes, Go/Stationary (already false) does not.
            if m.param == "VRCEmote" {
                pb.observe_at(&m.param, &m.value, now + Duration::from_millis(20));
            }
        }
        sent.extend(tick.messages);
        if tick.outcome.is_some() {
            outcome = tick.outcome;
            break;
        }
        now += Duration::from_millis(16);
    }
    assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })), "outcome {outcome:?}, sent {sent:?}");
    assert!(!sent.iter().any(|m| m.value == OscValue::Int(255)), "nothing reset: {sent:?}");
}

/// The GoGo Loco parameters of a stock GoGo Loco 1.8.3 avatar as VRChat's OSC config lists them (the owner's avatars of
/// 2026-12-14 have the same set: `Go/Pose` readable, no `Go/StandType`).
fn gogo_183_config() -> AvatarSchema {
    vrchat_config(&[
        ("Go/JSRF/Timer", "Bool"), ("Go/FloatEnd", "Bool"), ("Go/Jump", "Bool"), ("Go/Action", "Bool"), ("Go/Mirror", "Bool"),
        ("Go/PosePlaySpace", "Bool"), ("Go/Pose", "Bool"), ("Go/Crouch", "Bool"), ("Go/Prone", "Bool"), ("Go/Head", "Bool"),
        ("Go/Swimming", "Bool"), ("Go/ProneIdle", "Int"), ("Go/CrouchIdle", "Int"), ("Go/StandIdle", "Int"),
        ("Go/Jump&Fall", "Bool"), ("Go/PoseRadial", "Float"), ("Go/Height", "Float"), ("Go/Locomotion", "Bool"),
        ("Go/Stationary", "Bool"), ("Go/Float", "Float"), ("VRCEmote", "Int"),
    ])
}

/// What OSCQuery shows of an avatar whose parameters are `cfg`'s, at their resting values (as after a load).
fn tree_of(cfg: &AvatarSchema) -> (BTreeSet<String>, BTreeMap<String, OscValue>) {
    let names: BTreeSet<String> = cfg.writable_names();
    let values = cfg
        .iter()
        .map(|(name, entry)| {
            let value = match entry.param_type {
                ParamType::Bool => OscValue::Bool(false),
                ParamType::Int => OscValue::Int(0),
                ParamType::Float => OscValue::Float(if name == "Go/Float" { 0.25 } else { 0.0 }),
            };
            (name.clone(), value)
        })
        .collect();
    (names, values)
}

/// One OSCQuery read of `avatar` showing `cfg`'s parameters at `now`, as the app makes it.
fn look(m: &mut PoseCarryMachine, avatar: &str, cfg: &AvatarSchema, now: Instant) -> CarryAction {
    let (names, values) = tree_of(cfg);
    let a = m.on_avatar_parameters(Some(avatar), &names, &values, now);
    let b = m.confirm_avatar(avatar, now);
    if matches!(a, CarryAction::None) { b } else { a }
}

/// Switches `m` to `avatar` (its OSC config `cfg`) at `t`, feeds what a loading avatar says for up to 4 s (with `noise`
/// beside it, as a headset sends; the app's OSCQuery read of it at 1.5 s), and gives the first carry action.
fn switch_and_wait(m: &mut PoseCarryMachine, avatar: &str, cfg: &AvatarSchema, t: Instant, noise: &[(&str, OscValue)]) -> CarryAction {
    m.on_avatar_switch(avatar, true, t);
    let mut now = t;
    let action = m.on_local_osc_config(avatar, cfg, now);
    if !matches!(action, CarryAction::None) {
        return action;
    }
    for i in 0..40 {
        now += Duration::from_millis(100);
        if i == 14 {
            let a = look(m, avatar, cfg, now);
            if !matches!(a, CarryAction::None) {
                return a;
            }
        }
        for (name, value) in noise {
            let a = m.on_incoming_parameter(name, value, now);
            if !matches!(a, CarryAction::None) {
                return a;
            }
        }
        let a = m.on_incoming_parameter("Upright", &OscValue::Float(1.0), now);
        if !matches!(a, CarryAction::None) {
            return a;
        }
        let a = m.tick(now);
        if !matches!(a, CarryAction::None) {
            return a;
        }
    }
    CarryAction::None
}

fn presses(action: &CarryAction, code: i32) -> bool {
    matches!(action, CarryAction::Apply(plan) if plan.steps.iter().any(|s| s.sends.iter().any(|(_, v)| *v == OscValue::Int(code))))
}

/// A GoGo Loco pose as a headset wearer holds it: chosen from the menu, `Go/Pose` on, and the avatar moving under the
/// head the whole time (`VelocityMagnitude` well above a walk's start, `Go/Stationary` off). GoGo Loco never leaves a
/// pose for moving, so the next GoGo Loco avatar takes the same pose (batch 1216 [28]: the pose was dropped).
#[test]
fn a_gogo_pose_held_in_a_headset_is_kept_at_the_switch_whatever_the_avatar_moves() {
    let mut m = PoseCarryMachine::shipped();
    let t0 = Instant::now();
    let cfg = gogo_183_config();
    let _ = m.on_local_osc_config("avtr_a", &cfg, t0);
    let ms = |n| t0 + Duration::from_millis(n);
    let _ = m.on_incoming_parameter("VRMode", &OscValue::Int(1), ms(10));
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), ms(100));
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(true), ms(150));
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(0), ms(300));
    for i in 0..30 {
        let _ = m.on_incoming_parameter("VelocityMagnitude", &OscValue::Float(0.4 + (i % 5) as f32 * 0.3), ms(400 + i * 50));
    }
    assert_eq!(m.last_pose_emote(), Some(246), "moving never ends a GoGo Loco pose");
    // The swap itself: the loading avatar snaps to the head and moves fast.
    let noise = [("VelocityMagnitude", OscValue::Float(2.5)), ("Go/Pose", OscValue::Bool(false))];
    let action = switch_and_wait(&mut m, "avtr_b", &cfg, ms(3000), &noise);
    assert!(presses(&action, 246), "the next GoGo Loco avatar is asked for the same pose: {action:?}");
    let kinds: Vec<TraceKind> = m.drain_traces().iter().map(|t| t.kind).collect();
    assert!(kinds.contains(&TraceKind::PoseSeen) && kinds.contains(&TraceKind::SwitchSnapshot), "{kinds:?}");
}

/// GoGo Loco's own exit says the pose ended (`Go/Pose` off with no new press: the same button again, the play space
/// exit): nothing is carried, and the trace says why.
#[test]
fn go_pose_off_ends_the_pose_as_gogo_loco_does() {
    let mut m = PoseCarryMachine::shipped();
    let t0 = Instant::now();
    let cfg = gogo_183_config();
    let _ = m.on_local_osc_config("avtr_a", &cfg, t0);
    let ms = |n| t0 + Duration::from_millis(n);
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), ms(100));
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(true), ms(150));
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(0), ms(300));
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(false), ms(2000));
    assert_eq!(m.last_pose_emote(), None);
    let forgotten = m.drain_traces().into_iter().find(|t| t.kind == TraceKind::PoseForgotten).expect("the end is traced");
    assert_eq!(forgotten.reason.as_deref(), Some("go_pose_off"));
    m.on_avatar_switch("avtr_b", true, ms(3000));
    assert!(!m.is_active(), "standing: nothing to carry");
    // The reset ends it too; so does a station on 1.8.3, where the avatar does not say `Go/Pose` (where it does, its
    // own exit says it: batch 1216 M9).
    for (name, value, says_pose) in [("VRCEmote", OscValue::Int(255), true), ("InStation", OscValue::Bool(true), false)] {
        let mut m = PoseCarryMachine::shipped();
        let _ = m.on_local_osc_config("avtr_a", &cfg, t0);
        let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), ms(100));
        if says_pose {
            let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(true), ms(150));
        }
        let _ = m.on_incoming_parameter(name, &value, ms(500));
        assert_eq!(m.last_pose_emote(), None, "{name} ends the pose");
    }
}

/// Choosing another pose while in one: GoGo Loco leaves the old one (`Go/Pose` off) and takes the new one (`Go/Pose`
/// on). The new one is what is carried.
#[test]
fn a_pose_changed_through_go_pose_off_keeps_the_new_pose() {
    let mut m = PoseCarryMachine::shipped();
    let t0 = Instant::now();
    let cfg = gogo_183_config();
    let _ = m.on_local_osc_config("avtr_a", &cfg, t0);
    let ms = |n| t0 + Duration::from_millis(n);
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), ms(100));
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(true), ms(150));
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(0), ms(300));
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(250), ms(1000));
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(false), ms(1030));
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(0), ms(1030));
    assert_eq!(m.last_pose_emote(), None, "between the two poses none is in force");
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(true), ms(1060));
    assert_eq!(m.last_pose_emote(), Some(250));
    let action = switch_and_wait(&mut m, "avtr_b", &cfg, ms(3000), &[]);
    assert!(presses(&action, 250), "{action:?}");
}

/// In a pose N4N0 never saw chosen (taken before it watched): at the switch nothing is guessed, and the wearer is told
/// why it was not kept.
#[test]
fn a_pose_taken_before_n4n0_watched_is_said_not_kept() {
    let mut m = PoseCarryMachine::shipped();
    let t0 = Instant::now();
    let cfg = gogo_183_config();
    let _ = m.on_local_osc_config("avtr_a", &cfg, t0);
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(true), t0 + Duration::from_millis(100));
    assert!(m.pose_unknown());
    m.drain_traces();
    m.on_avatar_switch("avtr_b", true, t0 + Duration::from_secs(1));
    assert!(!m.is_active());
    let reports: Vec<CarryReport> = m.drain_traces().iter().filter_map(CarryReport::from_trace).collect();
    assert_eq!(reports, vec![CarryReport::UnknownPose]);
}

/// Every ending of a carry the wearer is told of maps to its report; a carry they took over says nothing.
#[test]
fn carry_reports_follow_the_carry_s_own_ending() {
    let with = |kind: TraceKind, target: Option<&str>| {
        let mut ev = TraceEvent::new(kind);
        ev.target_system = target.map(str::to_string);
        CarryReport::from_trace(&ev)
    };
    assert_eq!(with(TraceKind::Verified, Some("gogoloco_1_8_3")), Some(CarryReport::Kept { system_id: "gogoloco_1_8_3".into() }));
    assert_eq!(with(TraceKind::UnsupportedTarget, None), Some(CarryReport::NoAddon));
    assert_eq!(
        with(TraceKind::UnsupportedTarget, Some("nirvash_laydown_v10")),
        Some(CarryReport::NoMatchingPose { system_id: "nirvash_laydown_v10".into() })
    );
    assert_eq!(with(TraceKind::Timeout, None), Some(CarryReport::NoAnswer));
    assert_eq!(with(TraceKind::FailedRollback, Some("locofix_v7")), Some(CarryReport::NotFullyRestored { system_id: "locofix_v7".into() }));
    assert_eq!(with(TraceKind::Aborted, None), None);
    assert_eq!(with(TraceKind::PoseSeen, None), None);
    assert_eq!(addon_display_name("gogoloco_1_8_6_beyond"), "GoGo Loco");

    // Switching onto an avatar with no add-on N4N0 knows ends in "no add-on", and nothing is written to it.
    let mut m = PoseCarryMachine::shipped();
    let t0 = Instant::now();
    let _ = m.on_local_osc_config("avtr_a", &gogo_183_config(), t0);
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), t0);
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(true), t0);
    let plain = vrchat_config(&[("VRCEmote", "Int"), ("Hoodie", "Bool")]);
    m.on_avatar_switch("avtr_b", true, t0 + Duration::from_secs(1));
    let _ = m.on_local_osc_config("avtr_b", &plain, t0 + Duration::from_secs(1));
    // Read once (maybe while VRChat still listed it): read again before "no add-on" is said.
    assert!(matches!(look(&mut m, "avtr_b", &plain, t0 + Duration::from_millis(2500)), CarryAction::None));
    assert!(m.wants_another_look());
    assert!(matches!(look(&mut m, "avtr_b", &plain, t0 + Duration::from_millis(3500)), CarryAction::None));
    let action = m.tick(m.next_due().expect("said once it settled"));
    assert!(matches!(action, CarryAction::UnsupportedTarget), "{action:?}");
    let reports: Vec<CarryReport> = m.drain_traces().iter().filter_map(CarryReport::from_trace).collect();
    assert_eq!(reports, vec![CarryReport::NoAddon]);
}

/// When the wait runs out, an avatar OSCQuery read (once) with no add-on among its parameters is said to have none; one
/// known only from VRChat's OSC config file (maybe an older upload's), or not at all, did not answer (batch 1216 M5).
#[test]
fn the_wait_running_out_says_no_add_on_only_of_an_avatar_read() {
    let t0 = Instant::now();
    let plain = vrchat_config(&[("VRCEmote", "Int"), ("Hoodie", "Bool")]);
    for (file, read, expected) in [
        (Some(&plain), true, CarryReport::NoAddon),
        (Some(&plain), false, CarryReport::NoAnswer),
        (None, false, CarryReport::NoAnswer),
    ] {
        let mut m = PoseCarryMachine::shipped();
        let _ = m.on_local_osc_config("avtr_a", &gogo_183_config(), t0);
        let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), t0);
        m.on_avatar_switch("avtr_b", true, t0 + Duration::from_secs(1));
        if let Some(cfg) = file {
            let _ = m.on_local_osc_config("avtr_b", cfg, t0 + Duration::from_secs(1));
        }
        if read {
            let _ = look(&mut m, "avtr_b", &plain, t0 + Duration::from_millis(2500));
        }
        m.drain_traces();
        let _ = m.tick(t0 + Duration::from_secs(1) + PARAM_WAIT_TIMEOUT);
        let reports: Vec<CarryReport> = m.drain_traces().iter().filter_map(CarryReport::from_trace).collect();
        assert_eq!(reports, vec![expected]);
    }
}

// ---- Batch 1216, after the review (attack-pose.md): each finding's case, end to end where a press is involved. ----

/// The reports a list of traces comes to (what the wearer is told), in order.
fn reports_of(traces: &[TraceEvent]) -> Vec<CarryReport> {
    traces.iter().filter_map(CarryReport::from_trace).collect()
}

/// A GoGo avatar sitting in 246 (`Go/Pose` said), its pose chosen while N4N0 watched.
fn seated_on_a(cfg: &AvatarSchema, t0: Instant) -> PoseCarryMachine {
    let mut m = PoseCarryMachine::shipped();
    let _ = look(&mut m, "avtr_a", cfg, t0);
    let ms = |n| t0 + Duration::from_millis(n);
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), ms(100));
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(true), ms(150));
    let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(0), ms(300));
    let _ = m.on_incoming_parameter("Go/Float", &OscValue::Float(0.107), ms(320));
    assert_eq!(m.last_pose_emote(), Some(246));
    m
}

/// High 3: B was a GoGo avatar once and VRChat kept its OSC config file; B's upload now has no add-on. VRChat's built-ins
/// alone (a headset's `Upright`, `VRMode`, `VelocityMagnitude`) never let that file press anything: the avatar itself must
/// show the add-on. OSCQuery's read of B (plain, twice) ends it in "no add-on", with nothing written.
#[test]
fn a_stale_osc_config_file_never_has_a_plain_avatar_pressed() {
    let t0 = Instant::now();
    let cfg = gogo_183_config();
    let plain = vrchat_config(&[("VRCEmote", "Int"), ("Upright", "Float"), ("VRMode", "Int"), ("Hoodie", "Bool")]);
    let mut m = seated_on_a(&cfg, t0);
    let switch = t0 + Duration::from_secs(1);
    m.on_avatar_switch("avtr_b", true, switch);
    m.drain_traces();
    let mut actions = vec![m.on_local_osc_config("avtr_b", &cfg, switch)];
    for i in 1..=14u64 {
        let now = switch + Duration::from_millis(i * 100);
        actions.push(m.on_incoming_parameter("Upright", &OscValue::Float(0.98), now));
        actions.push(m.on_incoming_parameter("VRMode", &OscValue::Int(1), now));
        actions.push(m.on_incoming_parameter("VelocityMagnitude", &OscValue::Float(0.6), now));
        actions.push(m.tick(now));
    }
    assert!(actions.iter().all(|a| matches!(a, CarryAction::None)), "nothing pressed on the file's word: {actions:?}");
    actions.push(look(&mut m, "avtr_b", &plain, switch + Duration::from_millis(1500)));
    actions.push(look(&mut m, "avtr_b", &plain, switch + Duration::from_millis(2500)));
    let due = m.next_due().expect("said once it settled");
    actions.push(m.tick(due));
    assert!(!actions.iter().any(|a| matches!(a, CarryAction::Apply(_))), "{actions:?}");
    assert!(matches!(actions.last(), Some(CarryAction::UnsupportedTarget)), "{actions:?}");
    assert_eq!(reports_of(&m.drain_traces()), vec![CarryReport::NoAddon]);

    // Built-ins alone and no OSCQuery at all: the wait runs out ("did not answer"), still nothing pressed.
    let mut m = seated_on_a(&cfg, t0);
    m.on_avatar_switch("avtr_b", true, switch);
    m.drain_traces();
    let _ = m.on_local_osc_config("avtr_b", &cfg, switch);
    let mut now = switch;
    while now < switch + PARAM_WAIT_TIMEOUT + Duration::from_millis(200) {
        now += Duration::from_millis(200);
        let a = m.on_incoming_parameter("Upright", &OscValue::Float(0.97), now);
        let b = m.tick(now);
        assert!(!matches!(a, CarryAction::Apply(_)) && !matches!(b, CarryAction::Apply(_)), "{a:?} {b:?}");
    }
    assert_eq!(reports_of(&m.drain_traces()), vec![CarryReport::NoAnswer]);

    // The bounded live-only route stays: with no OSCQuery, B sending a GoGo parameter of its own is the evidence.
    let mut m = seated_on_a(&cfg, t0);
    m.on_avatar_switch("avtr_b", true, switch);
    let _ = m.on_local_osc_config("avtr_b", &cfg, switch);
    // A cached file can be stale. Corroborate the selector, flag and stationary
    // binding as well, then the first complete live frame must press immediately.
    for (name, value) in [("VRCEmote", OscValue::Int(0)), ("Go/Pose", OscValue::Bool(false)), ("Go/Stationary", OscValue::Bool(false))] {
        assert!(matches!(m.on_incoming_parameter(name, &value, switch + Duration::from_millis(199)), CarryAction::None));
    }
    let action = m.on_incoming_parameter("Go/Float", &OscValue::Float(0.25), switch + Duration::from_millis(200));
    assert!(presses(&action, 246), "{action:?}");
}

/// Medium 5: OSCQuery's first read of B lists only AFK (VRChat still listing it); B's GoGo values come 100 ms later.
/// The carry is not ended by the partial read: it goes on and presses the pose.
#[test]
fn a_first_partial_read_does_not_end_the_carry() {
    let t0 = Instant::now();
    let cfg = gogo_183_config();
    let mut m = seated_on_a(&cfg, t0);
    let switch = t0 + Duration::from_secs(1);
    m.on_avatar_switch("avtr_b", true, switch);
    m.drain_traces();
    let partial = vrchat_config(&[("AFK", "Bool")]);
    let at = |n| switch + Duration::from_millis(n);
    let mut actions = vec![look(&mut m, "avtr_b", &partial, at(1500))];
    assert!(m.wants_another_look(), "a first read with no add-on is read again");
    for (name, value) in [
        ("VRCEmote", OscValue::Int(0)),
        ("Go/Pose", OscValue::Bool(false)),
        ("Go/Stationary", OscValue::Bool(false)),
        ("Go/StandIdle", OscValue::Int(0)),
        ("Go/CrouchIdle", OscValue::Int(0)),
        ("Go/ProneIdle", OscValue::Int(0)),
        ("Go/Float", OscValue::Float(0.25)),
    ] {
        actions.push(m.on_incoming_parameter(name, &value, at(1600)));
    }
    let mut now = at(1600);
    while now < at(4000) && !actions.iter().any(|a| matches!(a, CarryAction::Apply(_))) {
        now += Duration::from_millis(50);
        actions.push(m.tick(now));
    }
    let plan = actions.iter().find_map(|a| match a {
        CarryAction::Apply(plan) => Some(plan.clone()),
        _ => None,
    });
    assert!(plan.is_some_and(|p| p.steps.iter().any(|s| s.label == "emote_press_246")), "{actions:?}");
    assert!(!m.drain_traces().iter().any(|t| t.kind == TraceKind::UnsupportedTarget), "never said 'no add-on'");
}

/// Medium 4: N4N0 started (or OSC came on) with the wearer already seated: what VRChat shows is the live tuple of the
/// 2026-12-14 sandbox session (both emotes 0, `Go/Pose` on, `Go/Float` at 246's floor 0.107, idles 0, upright). That is
/// a pose N4N0 never saw chosen: it says so, and sends nothing (no lowered stand, no saved idles) to the next avatar.
#[test]
fn starting_seated_with_the_press_unseen_says_unknown_and_sends_nothing() {
    let t0 = Instant::now();
    let mut cfg = gogo_183_config();
    for (name, ty) in [("Go/VRCEmote", ParamType::Int), ("Go/StandType", ParamType::Int), ("Go/Station/Chair", ParamType::Bool), ("Go/StandIdleMirror", ParamType::Bool)] {
        cfg.insert(AvatarParamSchema { name: name.into(), param_type: ty, writable: true, readable: true });
    }
    let names = cfg.writable_names();
    let values: BTreeMap<String, OscValue> = [
        ("VRCEmote", OscValue::Int(0)),
        ("Go/VRCEmote", OscValue::Int(0)),
        ("Go/Pose", OscValue::Bool(true)),
        ("InStation", OscValue::Bool(false)),
        ("Go/Float", OscValue::Float(0.107)),
        ("Go/Height", OscValue::Float(0.0)),
        ("Go/Stationary", OscValue::Bool(false)),
        ("Go/Locomotion", OscValue::Bool(false)),
        ("Go/StandIdle", OscValue::Int(0)),
        ("Go/CrouchIdle", OscValue::Int(0)),
        ("Go/ProneIdle", OscValue::Int(0)),
        ("Upright", OscValue::Float(1.0)),
        ("VRMode", OscValue::Int(1)),
        ("VelocityMagnitude", OscValue::Float(0.0)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    let mut m = PoseCarryMachine::shipped();
    let _ = m.on_avatar_parameters(Some("avtr_a"), &names, &values, t0);
    let _ = m.confirm_avatar("avtr_a", t0);
    assert!(m.current_system().is_some_and(|s| s.family == "gogoloco"));
    assert!(m.pose_unknown());
    m.drain_traces();
    let action = switch_and_wait(&mut m, "avtr_b", &gogo_183_config(), t0 + Duration::from_secs(1), &[]);
    assert!(matches!(action, CarryAction::None), "nothing sent: {action:?}");
    let traces = m.drain_traces();
    assert!(!traces.iter().any(|t| t.kind == TraceKind::SwitchSnapshot), "no guessed pose");
    assert_eq!(reports_of(&traces), vec![CarryReport::UnknownPose]);
}

/// Medium 9: GoGo Loco 1.8.6 leaves a held pose when VRChat seats the avatar (`Seated`), not for a station that does
/// not seat; 1.8.3 leaves it in any station (`InStation`). Where the avatar says `Go/Pose`, that alone says it.
#[test]
fn a_station_that_does_not_seat_keeps_a_1_8_6_pose() {
    let t0 = Instant::now();
    let ms = |n| t0 + Duration::from_millis(n);
    let gogo_186 = vrchat_config(&[
        ("VRCEmote", "Int"), ("Go/Float", "Float"), ("Go/StandType", "Int"), ("Go/StandIdleMirror", "Bool"),
        ("Go/Stationary", "Bool"), ("Go/Locomotion", "Bool"), ("Go/StandIdle", "Int"), ("Go/CrouchIdle", "Int"),
        ("Go/ProneIdle", "Int"), ("Go/Height", "Float"), ("Go/PoseRadial", "Float"),
    ]);
    let sat = |cfg: &AvatarSchema| {
        let mut m = PoseCarryMachine::shipped();
        let _ = look(&mut m, "avtr_a", cfg, t0);
        let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), ms(100));
        let _ = m.on_incoming_parameter("VRCEmote", &OscValue::Int(0), ms(300));
        m
    };
    let mut m = sat(&gogo_186);
    assert_eq!(m.current_system().map(|s| s.id.as_str()), Some("gogoloco_1_8_6"));
    let _ = m.on_incoming_parameter("InStation", &OscValue::Bool(true), ms(500));
    let _ = m.on_incoming_parameter("InStation", &OscValue::Bool(false), ms(900));
    assert_eq!(m.last_pose_emote(), Some(246), "a station that does not seat leaves a 1.8.6 pose held");
    let action = switch_and_wait(&mut m, "avtr_b", &gogo_186, ms(1500), &[]);
    assert!(presses(&action, 246), "{action:?}");
    let mut m = sat(&gogo_186);
    let _ = m.on_incoming_parameter("Seated", &OscValue::Bool(true), ms(500));
    assert_eq!(m.last_pose_emote(), None, "seated: 1.8.6 left the pose");

    let cfg_183 = vrchat_config(&[
        ("VRCEmote", "Int"), ("Go/Float", "Float"), ("Go/StandIdle", "Int"), ("Go/CrouchIdle", "Int"), ("Go/ProneIdle", "Int"),
        ("Go/Stationary", "Bool"), ("Go/Locomotion", "Bool"),
    ]);
    let mut m = sat(&cfg_183);
    assert!(m.current_system().is_some_and(|s| s.family == "gogoloco" && !s.id.starts_with("gogoloco_1_8_6")));
    let _ = m.on_incoming_parameter("InStation", &OscValue::Bool(true), ms(500));
    assert_eq!(m.last_pose_emote(), None, "1.8.3 leaves a pose in any station");
    // Saying `Go/Pose`, the avatar says itself whether the station ended the pose.
    let mut m = sat(&gogo_183_config());
    let _ = m.on_incoming_parameter("Go/Pose", &OscValue::Bool(true), ms(150));
    let _ = m.on_incoming_parameter("InStation", &OscValue::Bool(true), ms(500));
    assert_eq!(m.last_pose_emote(), Some(246), "Go/Pose still on: held");
}

/// Medium 7: a switch while the last avatar was still being given the pose (playing, not taken) carries the first pose
/// on; the same avatar's load said twice while waiting keeps the carry; once the playback ended, nothing goes on.
#[test]
fn a_third_switch_during_playback_carries_the_first_pose_on() {
    let t0 = Instant::now();
    let cfg = gogo_183_config();
    let mut m = seated_on_a(&cfg, t0);
    let b = switch_and_wait(&mut m, "avtr_b", &cfg, t0 + Duration::from_secs(1), &[]);
    assert!(presses(&b, 246), "{b:?}");
    // B is playing, not yet seated: the wearer switches on to C.
    let c = switch_and_wait(&mut m, "avtr_c", &cfg, t0 + Duration::from_millis(2700), &[]);
    assert!(presses(&c, 246), "C is given A's pose: {c:?}");
    assert!(m.drain_traces().iter().any(|t| t.reason.as_deref() == Some("carried_on_from_playback")));
    // The same avatar's load said twice while it waits: still waiting.
    let mut m = seated_on_a(&cfg, t0);
    m.on_avatar_switch("avtr_b", true, t0 + Duration::from_secs(1));
    m.on_avatar_switch("avtr_b", true, t0 + Duration::from_millis(1100));
    assert!(m.is_active(), "a duplicate load keeps the carry");
    // Played out (taken or refused): the next switch reads the avatar left, standing here, and carries nothing.
    let mut m = seated_on_a(&cfg, t0);
    let b = switch_and_wait(&mut m, "avtr_b", &cfg, t0 + Duration::from_secs(1), &[]);
    assert!(presses(&b, 246));
    m.playback_ended();
    m.on_avatar_switch("avtr_c", true, t0 + Duration::from_secs(4));
    assert!(!m.is_active());
}

/// Runs `plan` on a stand-in target that echoes what changes, `pose_after_press` saying what its `Go/Pose` does after
/// the press (`None`: never says it), and gives the outcome and every message sent.
fn play_with_pose_flag(plan: &PosePlan, pose_after_press: &[bool]) -> (Option<DriverOutcome>, Vec<ScheduledMessage>, Vec<TraceEvent>) {
    let mut pb = PosePlayback::default();
    let mut now = Instant::now();
    let mut target: BTreeMap<String, OscValue> =
        [("VRCEmote".to_string(), OscValue::Int(0)), ("Go/Pose".to_string(), OscValue::Bool(false)), ("Go/Stationary".to_string(), OscValue::Bool(false))].into();
    pb.start_with_values(plan, &target, now);
    let mut sent = Vec::new();
    let mut traces = Vec::new();
    let mut said = pose_after_press.iter();
    let mut pressed_at = None;
    for _ in 0..400 {
        let tick = pb.step_with_events(now);
        traces.extend(tick.traces.clone());
        for msg in &tick.messages {
            sent.push(msg.clone());
            if target.get(&msg.param) != Some(&msg.value) {
                target.insert(msg.param.clone(), msg.value.clone());
                pb.observe_at(&msg.param, &msg.value, now + Duration::from_millis(10));
            }
            if msg.param == "VRCEmote" && msg.value == OscValue::Int(246) {
                pressed_at = Some(now);
            }
        }
        if let Some(outcome) = tick.outcome {
            return (Some(outcome), sent, traces);
        }
        now += Duration::from_millis(10);
        if pressed_at.is_some_and(|t| now.duration_since(t) >= Duration::from_millis(60)) {
            if let Some(&on) = said.next() {
                if target.get("Go/Pose") != Some(&OscValue::Bool(on)) {
                    target.insert("Go/Pose".into(), OscValue::Bool(on));
                    pb.observe_at("Go/Pose", &OscValue::Bool(on), now);
                }
                pressed_at = Some(now);
            }
        }
        if !pb.is_active() {
            break;
        }
    }
    (None, sent, traces)
}

/// The plan a seated A gives a GoGo B whose OSCQuery read lists `Go/Pose` (and A's `Go/Locomotion` on, a saved
/// preference).
fn plan_for_b_with_pose_flag(no_locomotion: bool) -> PosePlan {
    let t0 = Instant::now();
    let cfg = gogo_183_config();
    let mut m = seated_on_a(&cfg, t0);
    if no_locomotion {
        let _ = m.on_incoming_parameter("Go/Locomotion", &OscValue::Bool(true), t0 + Duration::from_millis(400));
    }
    match switch_and_wait(&mut m, "avtr_b", &cfg, t0 + Duration::from_secs(1), &[]) {
        CarryAction::Apply(plan) => plan,
        other => panic!("no plan: {other:?}"),
    }
}

/// High 2: the button's echo alone is no pose. With `Go/Pose` readable on B, the carry is verified only once B says the
/// pose is in force after the press and still at the end; B saying it stands (or never saying it) fails it, with the two
/// told apart in the trace, and the wearer told it was not fully restored.
#[test]
fn kept_is_said_only_when_the_avatar_says_its_pose_is_in_force() {
    let plan = plan_for_b_with_pose_flag(false);
    assert_eq!(plan.pose_flag.as_deref(), Some("Go/Pose"));
    let (outcome, _, traces) = play_with_pose_flag(&plan, &[true]);
    assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })), "{outcome:?}");
    assert_eq!(reports_of(&traces), vec![CarryReport::Kept { system_id: "gogoloco_1_8_3".into() }]);
    for (said, reason) in [(&[][..], "pose_flag_unseen"), (&[true, false][..], "pose_refused")] {
        let (outcome, _, traces) = play_with_pose_flag(&plan, said);
        assert!(matches!(outcome, Some(DriverOutcome::Failed { .. })), "{said:?}: {outcome:?}");
        let failed = traces.iter().find(|t| t.kind == TraceKind::FailedRollback).expect("failure traced");
        assert_eq!(failed.reason.as_deref(), Some(reason), "{said:?}");
        assert_eq!(reports_of(&traces), vec![CarryReport::NotFullyRestored { system_id: "gogoloco_1_8_3".into() }]);
    }
    // A requested height above Go/Float's range is checked too.
    let catalog = Catalog::shipped();
    let sys = catalog.system("gogoloco_1_8_3").expect("1.8.3");
    let mut steps = Vec::new();
    let mut verify = Vec::new();
    push_gogo_float_steps(sys, Some("VRCEmote"), "Go/Float", Some("Go/Height"), 0.9, 0.4, &mut steps, &mut verify);
    assert!(verify.iter().any(|c| matches!(c, ReadbackCond::Equals { param, .. } if param == "Go/Height")), "{verify:?}");
}

/// Medium 6: B's saved `Go/Locomotion` is written only once the pose took. B refusing the press (never echoing it, never
/// saying `Go/Pose`) fails the carry with B's saved setting untouched.
#[test]
fn a_failed_carry_leaves_the_avatar_s_saved_locomotion_as_it_was() {
    let plan = plan_for_b_with_pose_flag(true);
    let labels: Vec<&str> = plan.steps.iter().map(|s| s.label.as_str()).collect();
    let press = labels.iter().position(|l| *l == "emote_release_246").expect("release");
    let saved = labels.iter().position(|l| *l == "saved_prefs").expect("Go/Locomotion carried");
    assert!(saved > press, "saved preferences after the pose: {labels:?}");
    // The target refuses: no echo of the press (VRChat ignored it), no Go/Pose.
    let mut pb = PosePlayback::default();
    let mut now = Instant::now();
    let initial: BTreeMap<String, OscValue> = [("VRCEmote".to_string(), OscValue::Int(0)), ("Go/Pose".to_string(), OscValue::Bool(false))].into();
    pb.start_with_values(&plan, &initial, now);
    let mut sent = Vec::new();
    let mut outcome = None;
    for _ in 0..800 {
        let tick = pb.step_with_events(now);
        sent.extend(tick.messages.iter().map(|m| m.param.clone()));
        if tick.outcome.is_some() {
            outcome = tick.outcome;
        }
        if !pb.is_active() {
            break;
        }
        now += Duration::from_millis(10);
    }
    assert!(matches!(outcome, Some(DriverOutcome::Failed { .. })), "{outcome:?}");
    assert!(!sent.iter().any(|p| p == "Go/Locomotion"), "B's saved setting untouched: {sent:?}");
    // Taken: it is written.
    let (outcome, sent, _) = play_with_pose_flag(&plan, &[true]);
    assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })), "{outcome:?}");
    assert!(sent.iter().any(|m| m.param == "Go/Locomotion" && m.value == OscValue::Bool(true)));
}

/// High 1 (driver part): moving during a GoGo Loco playback, from before its first step to its end, takes nothing over.
#[test]
fn moving_never_takes_over_a_gogo_playback() {
    let plan = plan_for_b_with_pose_flag(false);
    assert!(!plan.stationary_target, "the case of the review: Go/Stationary false");
    let mut pb = PosePlayback::default();
    let mut now = Instant::now();
    let initial: BTreeMap<String, OscValue> = [("VRCEmote".to_string(), OscValue::Int(0)), ("Go/Pose".to_string(), OscValue::Bool(false))].into();
    pb.start_with_values(&plan, &initial, now);
    pb.observe_at("VelocityMagnitude", &OscValue::Float(0.4), now);
    let mut outcome = None;
    let mut traces = Vec::new();
    for i in 0..400u32 {
        pb.observe_at("VelocityMagnitude", &OscValue::Float(0.4 + (i % 7) as f32 * 0.15), now);
        let tick = pb.step_with_events(now);
        traces.extend(tick.traces.clone());
        for msg in &tick.messages {
            pb.observe_at(&msg.param, &msg.value, now + Duration::from_millis(5));
            if msg.param == "VRCEmote" && msg.value == OscValue::Int(246) {
                pb.observe_at("Go/Pose", &OscValue::Bool(true), now + Duration::from_millis(30));
            }
        }
        if tick.outcome.is_some() {
            outcome = tick.outcome;
            break;
        }
        now += Duration::from_millis(10);
    }
    assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })), "{outcome:?}");
    assert!(!traces.iter().any(|t| t.kind == TraceKind::Aborted), "{traces:?}");
}

#[test]
fn records_traced_at_once_from_two_threads_each_keep_a_line_of_their_own() {
    let dir = std::env::temp_dir().join(format!("pose-trace-{}-{:?}", std::process::id(), std::thread::current().id()));
    let path = dir.join("pose-carry.jsonl");
    let _ = std::fs::remove_dir_all(&dir);
    let writers: Vec<_> = (0..4)
        .map(|w| {
            let path = path.clone();
            std::thread::spawn(move || {
                for i in 0..200 {
                    let mut ev = TraceEvent::new(TraceKind::Heard);
                    ev.params.push(TraceParam::from_osc(&format!("W{w}/P{i}"), &OscValue::Int(i)));
                    append_trace_to(&path, &ev);
                }
            })
        })
        .collect();
    for w in writers {
        w.join().unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 800, "one line per record");
    for line in lines {
        let ev: TraceEvent = serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"));
        assert_eq!(ev.kind, TraceKind::Heard);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keep_pose_presses_on_the_first_live_gogo_sample_and_recovers_one_loading_reset() {
    let now = Instant::now();
    let cfg = gogo_183_config();
    let mut machine = seated_on_a(&cfg, now);
    let at = |ms| now + Duration::from_secs(2) + Duration::from_millis(ms);
    machine.on_avatar_switch("avtr_b", true, at(0));
    let _ = machine.on_local_osc_config("avtr_b", &cfg, at(1));
    let mut driver = PosePlayback::default();
    let mut presses = Vec::new();
    let mut verified = 0;
    for ms in 0..=1800 {
        let t = at(ms);
        let action = match ms {
            8 => machine.on_incoming_parameter("TrackingType", &OscValue::Int(2), t),
            147 => machine.on_incoming_parameter("Go/Mirror", &OscValue::Bool(true), t),
            148 => look(&mut machine, "avtr_b", &cfg, t),
            _ => machine.tick(t),
        };
        if let CarryAction::Apply(plan) = action {
            driver.start_with_values(&plan, machine.live_values(), t);
        }
        // Local init clears the first pose. No second choice from the user.
        if ms == 250 {
            driver.observe_at("VRCEmote", &OscValue::Int(0), t);
            driver.observe_at("Go/Pose", &OscValue::Bool(false), t);
        }
        let tick = driver.step_with_events(t);
        for msg in tick.messages {
            driver.observe_at(&msg.param, &msg.value, t);
            if msg.param == "VRCEmote" && msg.value == OscValue::Int(246) {
                presses.push(ms);
                driver.observe_at("Go/Pose", &OscValue::Bool(true), t);
            }
        }
        verified += tick.traces.iter().filter(|e| e.kind == TraceKind::Verified).count();
    }
    assert_eq!(presses.first(), Some(&148), "press on the live sample, timeline {presses:?}");
    assert_eq!(presses.len(), 2, "one clean re-press after the reset");
    assert!(presses[1] < 800);
    assert_eq!(verified, 1);
}

#[test]
fn keep_pose_never_guesses_a_custom_or_changed_animation() {
    let a = gogo_183_config();
    let mut b = a.clone();
    b.merge(&schema_typed(&[("Go/StandType", ParamType::Int, true)]), false);
    let at = Instant::now();
    for (from, to, code) in [(&a, &a, 203), (&a, &a, 219), (&a, &b, 241), (&b, &a, 241), (&a, &b, 240)] {
        let mut m = PoseCarryMachine::shipped();
        let _ = look(&mut m, "avtr_a", from, at);
        for (name, val) in [
            ("VRCEmote", OscValue::Int(code)), ("Go/Pose", OscValue::Bool(true)),
            ("VRCEmote", OscValue::Int(0)), ("Go/Float", OscValue::Float(0.134)),
        ] {
            let _ = m.on_incoming_parameter(name, &val, at);
        }
        m.on_avatar_switch("avtr_b", true, at + Duration::from_secs(1));
        let first = look(&mut m, "avtr_b", to, at + Duration::from_secs(2));
        assert!(!matches!(first, CarryAction::Apply(_)), "no provisional writes for {code}");
        let action = look(&mut m, "avtr_b", to, at + Duration::from_millis(2050));
        assert!(!matches!(action, CarryAction::Apply(_)), "no partial writes for {code}: {action:?}");
        assert!(matches!(reports_of(&m.drain_traces()).as_slice(), [CarryReport::NoMatchingPose { .. }]), "{code}");
    }
    let mut m = seated_on_a(&a, at);
    m.on_avatar_switch("avtr_b", true, at + Duration::from_secs(1));
    let live = at + Duration::from_millis(1008);
    assert!(presses(&look(&mut m, "avtr_b", &b, live), 246), "both have a cross-legged seat");
}

#[test]
fn keep_pose_does_not_change_height_or_preferences_after_a_refused_press() {
    let cfg = gogo_183_config();
    let now = Instant::now();
    let mut m = seated_on_a(&cfg, now);
    let _ = m.on_incoming_parameter("Go/Float", &OscValue::Float(0.45), now + Duration::from_millis(500));
    let _ = m.on_incoming_parameter("Go/Stationary", &OscValue::Bool(true), now + Duration::from_millis(510));
    let CarryAction::Apply(plan) = switch_and_wait(&mut m, "avtr_b", &cfg, now + Duration::from_secs(1), &[]) else {
        panic!("same seat available");
    };
    let (outcome, sent, _) = play_with_pose_flag(&plan, &[]);
    assert!(matches!(outcome, Some(DriverOutcome::Failed { .. })));
    assert!(sent.iter().all(|m| m.param == "VRCEmote" && matches!(m.value, OscValue::Int(246 | 0))), "{sent:?}");
    assert_eq!(sent.last().unwrap().value, OscValue::Int(0));
}

#[test]
fn keep_pose_first_press_is_shared_between_receiver_and_tick() {
    let now = Instant::now();
    for receiver_first in [true, false] {
        let plan = plan_for_b_with_pose_flag(false);
        let mut driver = PosePlayback::default();
        driver.start(&plan, now);
        let first = if receiver_first {
            driver.start_ready(now).expect("receiver starts playback")
        } else {
            driver.step_with_events(now)
        };
        assert_eq!(first.messages.len(), 1);
        assert_eq!(first.messages[0].param, "VRCEmote");
        assert_eq!(first.messages[0].value, OscValue::Int(246));
        assert!(driver.start_ready(now).is_none());
        assert!(driver.step_with_events(now).messages.is_empty());
        driver.observe_at("VRCEmote", &OscValue::Int(249), now + Duration::from_millis(10));
        assert!(driver.step_with_events(now + Duration::from_millis(400)).messages.is_empty(), "never release a user's choice");
    }
}

#[test]
fn keep_pose_accepts_one_delayed_press_echo_only_until_the_release_echo() {
    for late in [true, false] {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut driver = PosePlayback::default();
        driver.start(&plan_for_b_with_pose_flag(false), start);
        assert_eq!(driver.step(start)[0].value, OscValue::Int(246));
        assert_eq!(driver.step(at(160))[0].value, OscValue::Int(0));
        if !late {
            driver.observe_at("VRCEmote", &OscValue::Int(0), at(162));
        }
        driver.observe_at("VRCEmote", &OscValue::Int(246), at(165));
        driver.observe_at("Go/Pose", &OscValue::Bool(true), at(166));
        driver.observe_at("VRCEmote", &OscValue::Int(0), at(167));
        assert_eq!(driver.is_active(), late, "a press after the release echo belongs to the wearer");
        if late {
            let mut verified = false;
            for ms in 350..=900 {
                let tick = driver.step_with_events(at(ms));
                verified |= matches!(tick.outcome, Some(DriverOutcome::Verified { .. }));
                if ms < 800 { assert!(!verified, "still watching for a loading reset"); }
                for m in tick.messages {
                    driver.observe_at(&m.param, &m.value, at(ms));
                }
            }
            assert!(verified);
        }
    }
}

#[test]
fn keep_pose_never_uses_a_cached_menu_when_the_live_tree_has_only_unrelated_parameters() {
    let now = Instant::now();
    let cfg = gogo_183_config();
    let mut m = seated_on_a(&cfg, now);
    let at = |ms| now + Duration::from_secs(2) + Duration::from_millis(ms);
    m.on_avatar_switch("avtr_b", true, at(0));
    let _ = m.on_local_osc_config("avtr_b", &cfg, at(1));
    // The target matches, but its only current parameter is a clothing switch. The runtime
    // filters out everything except pose and tracking values before passing the tree to us.
    let first = look(&mut m, "avtr_b", &AvatarSchema::new(), at(8));
    assert!(!matches!(first, CarryAction::Apply(_)), "a stale menu is not evidence the pose exists");
    assert!(m.current_system().is_none());
    assert!(presses(&look(&mut m, "avtr_b", &cfg, at(145)), 246), "a later complete tree is usable");
}

mod review;
