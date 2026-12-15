//! Avatar switches where the identity, the controller and OSC echoes arrive at different times.
use super::*;

fn switch(code: i32, floor: f32, now: Instant) -> PoseCarryMachine {
    let mut m = PoseCarryMachine::shipped();
    let start = now - Duration::from_secs(2);
    let _ = look(&mut m, "a", &gogo_183_config(), start);
    m.on_eye_height(1.6);
    for (name, value) in [
        ("VRCEmote", OscValue::Int(code)),
        ("Go/Pose", OscValue::Bool(true)),
        ("VRCEmote", OscValue::Int(0)),
        ("Go/Float", OscValue::Float(floor)),
        ("Go/Locomotion", OscValue::Bool(true)),
        ("Go/PoseRadial", OscValue::Float(0.75)),
    ] {
        let _ = m.on_incoming_parameter(name, &value, start);
    }
    m.on_avatar_switch("b", true, now);
    m
}

#[test]
fn discovery_never_commits_a_version_dependent_slot_from_a_partial_tree() {
    let start = Instant::now();
    let old = gogo_183_config();
    let mut new = old.clone();
    new.merge(&schema_typed(&[("Go/StandType", ParamType::Int, true)]), false);
    for code in [240, 241] {
        for first in [&old, &new] {
            let mut m = switch(code, 0.06, start);
            for (ms, cfg) in [(8, first), (25, &new), (75, &new)] {
                let action = look(&mut m, "b", cfg, start + Duration::from_millis(ms));
                assert!(!presses(&action, code), "pressed {code} at {ms} ms");
                if ms == 8 && std::ptr::eq(first, &old) {
                    assert!(m.wants_another_look());
                }
            }
            assert!(matches!(reports_of(&m.drain_traces()).as_slice(), [CarryReport::NoMatchingPose { .. }]));
        }
    }
}

#[test]
fn a_single_mirror_or_three_shared_controls_are_not_a_live_menu() {
    let now = Instant::now();
    for code in [240, 241, 246] {
        let mut m = switch(code, 0.06, now);
        let _ = m.on_local_osc_config("b", &gogo_183_config(), now);
        assert!(matches!(m.on_incoming_parameter("Go/Mirror", &OscValue::Bool(false), now + Duration::from_millis(3)), CarryAction::None));
        assert!(matches!(look(&mut m, "b", &AvatarSchema::new(), now + Duration::from_millis(8)), CarryAction::None));
    }
}

#[test]
fn progressive_osc_waits_for_a_live_selector_and_pose_controls() {
    let start = Instant::now();
    let mut m = switch(246, 0.107, start);
    for (name, v) in
        [("VRCEmote", OscValue::Int(0)), ("Go/Float", OscValue::Float(0.25)), ("Go/Stationary", OscValue::Bool(false)), ("Go/StandIdle", OscValue::Int(0))]
    {
        assert!(matches!(m.on_incoming_parameter(name, &v, start), CarryAction::None), "{name}");
    }
    assert!(presses(&m.on_incoming_parameter("Go/Pose", &OscValue::Bool(false), start), 246));
}

#[test]
fn discovery_survives_the_last_scheduled_tree_read() {
    let now = Instant::now();
    let mut m = switch(246, 0.107, now);
    assert!(presses(&look(&mut m, "b", &gogo_183_config(), now + Duration::from_millis(31500)), 246));
}

#[derive(Default, Debug)]
struct Playback {
    sent: Vec<(u64, String, OscValue)>,
    verified: Option<u64>,
    failed: bool,
}

impl Playback {
    fn selectors(&self) -> Vec<i32> {
        self.sent
            .iter()
            .filter_map(|(_, name, v)| match v {
                OscValue::Int(i) if name == "VRCEmote" => Some(*i),
                _ => None,
            })
            .collect()
    }
    fn height(&self) -> Option<f32> {
        self.sent.iter().find_map(|(_, name, v)| (name == "Go/Float").then(|| osc_as_f32(Some(v))).flatten())
    }
}

fn play(case: &str) -> Playback {
    let start = Instant::now();
    let interrupted = case.starts_with("interrupted");
    let mut m = match case {
        _ if interrupted => switch(246, 0.107, start),
        "radial" => switch(227, 0.13, start),
        "reset" | "late_reset" | "lost_echo" | "takeover" | "off" | "off_retry" | "station" | "station_exit" | "refused_retry" => switch(246, 0.107, start),
        _ => switch(246, 0.185, start),
    };
    let mut cfg = AvatarSchema::new();
    for (k, v) in gogo_183_config().iter() {
        if k != "Go/Pose" || !matches!(case, "late_false" | "unseen" | "late_true") {
            cfg.insert(v.clone());
        }
    }
    if case != "no_eye" && case != "late_eye" {
        m.on_eye_height(if case == "early_eye" { 0.8 } else { 1.6 });
    }
    let CarryAction::Apply(p) = look(&mut m, "b", &cfg, start) else { panic!("shared seat or radial") };
    let mut d = PosePlayback::default();
    d.start_with_values(&p, m.live_values(), start);
    let mut result = Playback::default();
    let mut presses = 0;
    for ms in 0..=5000 {
        let now = start + Duration::from_millis(ms);
        if interrupted && ms == 25 {
            // Live switch: VRChat echoed the selector, then cleared it during the hold
            // while publishing the initial floor. It never entered the pose.
            d.observe_at("VRCEmote", &OscValue::Int(0), now);
            d.observe_at("Go/Float", &OscValue::Float(0.107), now);
        }
        if ms == 50 && !interrupted && !matches!(case, "unseen" | "off_retry") {
            d.observe_at("Go/Pose", &OscValue::Bool(case != "late_false"), now);
        }
        match (case, ms) {
            ("late_false" | "loss", 410) | ("reset" | "takeover" | "station_exit" | "refused_retry", 100) | ("late_reset", 450) => {
                d.observe_at("Go/Pose", &OscValue::Bool(false), now)
            }
            ("takeover" | "interrupted_manual", 250) => d.observe_at("VRCEmote", &OscValue::Int(255), now),
            ("station_exit", 90) => d.observe_at("InStation", &OscValue::Bool(true), now),
            ("station", 55) => d.observe_at("Go/Stationary", &OscValue::Bool(true), now),
            ("off" | "interrupted_off", 90) | ("off_retry", 220) => d.cancel(None),
            ("late_eye", 70) => d.observe_at("EyeHeightAsMeters", &OscValue::Float(0.8), now),
            ("radial", 275) => d.observe_at("Go/PoseRadial", &OscValue::Float(0.32), now),
            _ => {}
        }
        let tick = d.step_with_events(now);
        for msg in tick.messages {
            let lost = (case == "lost_echo" && msg.value == OscValue::Int(0))
                || (case == "interrupted_no_echo" && msg.value == OscValue::Int(246));
            if !lost {
                d.observe_at(&msg.param, &msg.value, now);
            }
            if case == "interrupted" && ms == 160 {
                assert_eq!(d.next_due(), Some(start + Duration::from_millis(360)));
            }
            if msg.value == OscValue::Int(246) {
                presses += 1;
                if presses == 2 && matches!(case, "late_reset" | "reset" | "interrupted") {
                    d.observe_at("Go/Pose", &OscValue::Bool(true), now);
                }
            }
            result.sent.push((ms, msg.param, msg.value));
        }
        match tick.outcome {
            Some(DriverOutcome::Verified { .. }) => result.verified = Some(ms),
            Some(DriverOutcome::Failed { .. }) => result.failed = true,
            _ => {}
        }
    }
    eprintln!("{case}: {result:?}");
    result
}

#[test]
fn interrupted_selector_during_avatar_startup_needs_one_fresh_edge() {
    let ok = play("interrupted");
    assert_eq!(ok.selectors(), [246, 0, 246, 0]);
    assert!(ok.verified.is_some_and(|ms| (800..=850).contains(&ms)));
    let refused = play("interrupted_refused");
    assert_eq!(refused.selectors(), [246, 0, 246, 0]);
    assert!(refused.failed && refused.verified.is_none());
    assert!(refused.sent.iter().all(|(_, name, _)| name == "VRCEmote"));
    for case in ["interrupted_manual", "interrupted_off", "interrupted_no_echo"] {
        assert_eq!(play(case).selectors(), [246, 0]);
    }
}

#[test]
fn late_false_or_missing_flag_never_lowers_a_standing_avatar() {
    for case in ["late_false", "unseen"] {
        let r = play(case);
        assert!(r.failed && r.verified.is_none() && r.height().is_none());
        assert_eq!(r.selectors(), [246, 0]);
        assert!(r.sent.iter().all(|(_, n, _)| n == "VRCEmote"));
    }
    assert!(play("late_true").verified.is_some());
}

#[test]
fn loss_during_height_releases_and_leaves_saved_preferences_untouched() {
    let r = play("loss");
    assert!(r.failed && r.verified.is_none());
    assert!(r.sent.iter().all(|(_, n, _)| !matches!(n.as_str(), "Go/Locomotion" | "Go/Stationary")));
    assert_eq!(r.selectors().last(), Some(&0));
    assert!(r.sent.last().unwrap().0 <= 410);
}

#[test]
fn reset_after_release_is_watched_until_stable_and_retried_only_once() {
    for case in ["late_reset", "reset"] {
        let r = play(case);
        assert_eq!(r.selectors(), [246, 0, 246, 0]);
        assert!(r.verified.is_some_and(|t| t >= 800));
    }
    for case in ["takeover", "station", "station_exit", "off", "off_retry"] {
        assert_eq!(play(case).selectors(), [246, 0]);
    }
}

#[test]
fn reentry_needs_its_own_confirmation() {
    let r = play("refused_retry");
    assert_eq!(r.selectors(), [246, 0, 246, 0]);
    assert!(r.failed && r.verified.is_none());
}

#[test]
fn same_avatar_is_not_a_transfer_and_a_third_switch_keeps_the_original() {
    let now = Instant::now();
    let cfg = gogo_183_config();
    let mut m = seated_on_a(&cfg, now - Duration::from_secs(2));
    m.on_avatar_switch("avtr_a", true, now);
    assert!(matches!(look(&mut m, "avtr_a", &cfg, now), CarryAction::None));
    assert!(m.last_pose_emote().is_none());
    let mut m = switch(246, 0.107, now);
    m.on_avatar_switch("c", true, now + Duration::from_millis(90));
    assert!(presses(&look(&mut m, "c", &cfg, now + Duration::from_millis(110)), 246));
}

#[test]
fn lost_release_echo_retries_only_the_release_promptly() {
    let r = play("lost_echo");
    assert!(r.failed && r.verified.is_none());
    assert!(matches!(r.selectors().as_slice(), [246, 0, 0, ..]));
    assert!(r.sent.last().unwrap().0 < 800);
}

#[test]
fn manual_radial_after_release_wins() {
    let r = play("radial");
    assert!(!r.sent.iter().any(|(_, n, _)| n == "Go/PoseRadial"));
    assert!(r.verified.is_none());
}

#[test]
fn eye_order_preserves_metres_and_unknown_scale_is_partial() {
    let early = play("early_eye");
    let late = play("late_eye");
    assert!((early.height().unwrap() - 0.256694).abs() < 0.0001);
    assert_eq!(early.height(), late.height());
    let missing = play("no_eye");
    assert!(missing.failed && missing.height().is_none() && missing.verified.is_none());
}

/// The recorded 241 switch, relative to /avatar/change. The journal bounds availability of the
/// tree by the first plan (+1507), but doesn't timestamp the first possible read or either scale.
/// Move controller responses with the writes that elicited them, preserving the recorded delays.
#[test]
fn reported_back_lie_switch_survives_the_4875_ms_tick_gap() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let cfg = gogo_183_config();
    let mut m = PoseCarryMachine::shipped();
    let _ = look(&mut m, "a", &cfg, start);
    m.on_eye_height(1.6);
    for (name, value) in [
        ("VRCEmote", OscValue::Int(241)),
        ("Go/Pose", OscValue::Bool(true)),
        ("VRCEmote", OscValue::Int(0)),
        ("Go/Float", OscValue::Float(0.1337)),
        ("Go/Height", OscValue::Float(0.0)),
        ("Go/Stationary", OscValue::Bool(false)),
    ] {
        let _ = m.on_incoming_parameter(name, &value, start);
    }
    m.on_avatar_switch("b", true, start);
    let mut driver = PosePlayback::default();
    let mut writes = Vec::new();
    let mut heard = BTreeMap::<u64, Vec<(&str, OscValue)>>::new();
    let mut active = None;
    let mut verified = None;
    for ms in 1..=8000 {
        let now = at(ms);
        let action = match ms {
            1 => m.on_local_osc_config("b", &cfg, now),
            8 => m.on_incoming_parameter("TrackingType", &OscValue::Int(2), now),
            102 => m.on_incoming_parameter("TrackingType", &OscValue::Int(3), now),
            1507 | 1557 if !driver.is_active() => {
                m.on_eye_height(1.6);
                look(&mut m, "b", &cfg, now)
            }
            _ => CarryAction::None,
        };
        if let CarryAction::Apply(p) = action {
            driver.start_with_values(&p, m.live_values(), now);
        }
        for (name, value) in heard.remove(&ms).unwrap_or_default() {
            driver.observe_at(name, &value, now);
            if name == "Go/Pose" {
                active = Some(ms);
            }
        }
        // The general tick is unavailable between 1508 and 6383. Only the pose timer runs.
        let tick = driver.step_with_events(now);
        for msg in tick.messages {
            if msg.param == "Go/Float" {
                assert!(matches!(msg.value, OscValue::Float(v) if (v - 0.1337).abs() < 0.00001));
            }
            if msg.param != "VRCEmote" {
                continue;
            }
            let OscValue::Int(code) = msg.value else { panic!("integer selector required") };
            writes.push((ms, code));
            match code {
                241 => heard.entry(ms + 26).or_default().extend([
                    ("VRCEmote", OscValue::Int(241)),
                    ("VRCEmote", OscValue::Int(241)),
                    ("Go/Pose", OscValue::Bool(true)),
                    ("Go/Float", OscValue::Float(0.06)),
                ]),
                0 if writes.len() == 2 => {
                    heard.entry(ms + 6).or_default().push(("VRCEmote", OscValue::Int(0)));
                    heard.entry(ms + 120).or_default().push(("Go/Mirror", OscValue::Bool(true)));
                }
                125 => {
                    driver.observe_at("VRCEmote", &OscValue::Int(125), now);
                    heard.entry(ms + 1).or_default().extend([
                        ("Go/Float", OscValue::Float(0.1337)),
                        ("Go/Height", OscValue::Float(0.0)),
                        ("VRCEmote", OscValue::Int(125)),
                        ("Go/Float", OscValue::Float(0.1337)),
                    ]);
                    heard.entry(ms + 4).or_default().push(("Go/FloatEnd", OscValue::Bool(true)));
                    heard.entry(ms + 5).or_default().push(("Go/FloatFactor", OscValue::Float(0.7)));
                }
                0 => {
                    for dt in [1, 11] {
                        heard.entry(ms + dt).or_default().push(("VRCEmote", OscValue::Int(0)));
                    }
                }
                _ => panic!("unexpected selector {code}"),
            }
        }
        if matches!(tick.outcome, Some(DriverOutcome::Verified { .. })) {
            verified = Some(ms);
        }
    }
    eprintln!("241 switch: {writes:?}, active={active:?}, verified={verified:?}");
    assert_eq!(writes, [(1557, 241), (1717, 0), (1917, 125), (2237, 0)]);
    assert_eq!(active, Some(1583));
    assert!(verified.is_some_and(|t| t < 2700));
}
