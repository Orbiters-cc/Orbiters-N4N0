//! Round 8: turn9's press records (b1207/camera-patterns-7's `logs/flight/<ms>-press-<n>.jsonl`, 26 presses) replayed through this head:
//! every look solved again from its recorded marks, eyes and projection, every VR turn fed as it was dated, the press decided as the app
//! decides it. Records since round 8 carry the head and hands kept from before the press (`kept`), fed first. turn9's do not: a picture of a
//! moment before the press's first turn cannot be dated there, so such a vote is lost in the replay though the app had it. Between presses
//! the last turn repeats only while the camera lies (a lying panel keeps the way up it was told); a held one's hand moved between presses.
//! The grips are not recorded, so `gripped` is not replayed.
//! Ignored: it needs the records (`TURN9_FLIGHT`, the flight folder). Each press prints one `REPLAY9` line (scored by cp3-tools/replay9.py).
use super::*;
use serde_json::Value;

fn m34(v: &Value) -> Option<Matrix34> {
    serde_json::from_value(v.clone()).ok().map(|m| Matrix34 { m })
}

fn xy(v: &Value) -> [f32; 2] {
    [v[0].as_f64().unwrap_or(0.0) as f32, v[1].as_f64().unwrap_or(0.0) as f32]
}

/// A recorded look's pictures (both eyes of one frame, the marks found), the eyes on the head, and the copy it was aimed at.
fn look_inputs(l: &Value) -> ([EyeShot; 2], [Matrix34; 2], Option<(Matrix34, f32)>) {
    let shot = |e: usize| EyeShot {
        size: xy(&l["whole"][e]),
        mirror: camera_track::Mirror { from: xy(&l["projection"][e]["from"]), spans: xy(&l["projection"][e]["spans"]) },
        eye: m34(&l["eyes"][e]).unwrap(),
        markers: [None; 4],
        panel: None,
        marks: std::array::from_fn(|k| l["marks"][e][k].as_array().map(|p| [p[0].as_f64().unwrap() as f32, p[1].as_f64().unwrap() as f32])),
        frame: l["eye_frames"][e].as_u64().map(|v| v as u32),
    };
    let believed = m34(&l["believed"][0]).zip(l["believed"][1].as_f64()).map(|(f, u)| (f, u as f32));
    ([shot(0), shot(1)], [0, 1].map(|e| m34(&l["eye_to_head"][e]).unwrap()), believed)
}

#[test]
#[ignore]
fn replay_turn9_press_records() {
    let Ok(dir) = std::env::var("TURN9_FLIGHT") else { return };
    let mut files: Vec<(u32, std::path::PathBuf)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            let n = p.file_name()?.to_str()?.strip_suffix(".jsonl")?.rsplit_once("-press-")?.1.parse().ok()?;
            Some((n, p))
        })
        .collect();
    files.sort();
    let t0 = Instant::now();
    let mut first_ns = None;
    let mut r = Reposition::default();
    let mut last_turn: Option<(u64, Value)> = None;
    for (number, path) in files {
        let lines: Vec<Value> = std::fs::read_to_string(&path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let ns0 = *first_ns.get_or_insert(lines[0]["ns"].as_u64().unwrap().saturating_sub(1_000_000_000));
        let at = |ns: u64| t0 + Duration::from_nanos(ns.saturating_sub(ns0));
        let feed = |r: &mut Reposition, ns: u64, l: &Value| {
            let hands = [0, 1].map(|h| m34(&l["hands"][h]));
            let holder = l["holder"].as_u64().map(|h| h as usize);
            let ahead = Duration::from_secs_f64(l["prediction_s"].as_f64().unwrap_or(0.0).clamp(0.0, 0.1));
            r.turn(at(ns), m34(&l["head"]), hands, holder, l["frame_clock"][0].as_f64(), ahead);
            r.observe_frame(l["frame_clock"][1].as_u64().map(|v| v as u32));
        };
        let press = &lines[0];
        let press_ns = press["ns"].as_u64().unwrap();
        // The turns between the last record and this press, as the last one, only while the camera lay there and lies here.
        if let Some((mut ns, l)) = last_turn.take().filter(|(_, l)| l["holder"].is_null() && press["holder"].is_null()) {
            let mut frame_clock = l["frame_clock"][0].as_f64();
            while ns + 11_000_000 < press_ns {
                ns += 11_000_000;
                frame_clock = frame_clock.map(|s| s + 0.011);
                let mut l = l.clone();
                l["frame_clock"][0] = frame_clock.map_or(Value::Null, Value::from);
                l["frame_clock"][1] = Value::Null;
                feed(&mut r, ns, &l);
            }
        }
        // The head and hands the app kept from before the press (records since round 8).
        for k in press["kept"].as_array().into_iter().flatten() {
            let ns = k["ns"].as_u64().unwrap_or(0);
            let hands = [0, 1].map(|h| m34(&k["hands"][h]));
            r.turn(at(ns), m34(&k["head"]), hands, k["holder"].as_u64().map(|h| h as usize), None, Duration::ZERO);
        }
        let copy = m34(&press["copy"]).unwrap();
        let unit = press["unit"].as_f64().unwrap() as f32;
        let held = press["holder"].as_u64().map(|h| h as usize);
        let (mut started, mut outcome, mut end) = (false, None, press_ns);
        for l in &lines[1..] {
            let ns = l["ns"].as_u64().unwrap_or(end);
            end = end.max(ns);
            match l["kind"].as_str() {
                Some("turn") => {
                    feed(&mut r, ns, l);
                    last_turn = Some((ns, l.clone()));
                    if !started {
                        r.press(at(press_ns), copy, unit, held, true, false);
                        started = true;
                        // The overlay's turns between two records are not recorded: a gap over `ORIENTATION_GAP` drops what the app still knew.
                        if press["known"][1].as_bool() == Some(true) && !r.known().way_up {
                            println!("REPLAY9-GAP {number} the app knew the way up at the press; the replay lost it in the gap between records");
                        }
                    }
                    if outcome.is_none() {
                        outcome = r.decide(at(ns));
                    }
                }
                Some("look") if started && outcome.is_none() => {
                    let (shots, eye_to_head, believed) = look_inputs(l);
                    let width = r.width_or(believed.map_or(unit, |b| b.1));
                    r.looked(shots.each_ref().map(|s| s.marks.iter().flatten().count()), 0, false);
                    let measured = measure_known(&shots[0], Some(&shots[1]), None, eye_to_head, width, believed, r.known())
                        .map(|m| Measured { frame_time_s: l["frame_time_s"].as_f64(), frame_index: l["frame_index"].as_u64().map(|v| v as u32), generation: r.generation(), ..m });
                    let vote = measured.and_then(|m| r.measured(&m));
                    println!("REPLAY9-LOOK {number} {:?}", vote.err());
                    outcome = r.decide(at(ns));
                }
                _ => {}
            }
        }
        // The end of its window, when nothing was decided within the record.
        if started && outcome.is_none() {
            outcome = r.decide(at(end) + MEASURE_AT_MOST);
        }
        println!("REPLAY9 {number} {outcome:?}");
    }
}

/// Round 8, turn9's press 2 (its recorded look, all five marks on both eyes of one frame): our own tools, frozen 4 cm off, lay along the
/// camera's left edge by the fifth mark, and its centre came out 1.3 px off in both eyes alike. All five refused every look ("the marks
/// disagree with the measured width"); without the fifth the four fit, the fifth still lies where they put it and tells the way up, and the
/// panel is where turn9's lying presses agreed it was (the replay's press 1, they agreed within 0.3 mm).
#[test]
fn turn9_press_2_measures_from_the_four_marks_beside_the_pulled_one() {
    let l: Value = serde_json::from_str(include_str!("../../testdata_camera/sandbox/turn9-press2-look.json")).unwrap();
    let (shots, eye_to_head, believed) = look_inputs(&l);
    let width = l["width_m"].as_f64().unwrap() as f32;
    let m = measure_known(&shots[0], Some(&shots[1]), None, eye_to_head, width, believed, Known { width: true, way_up: true }).expect("the four beside the pulled one");
    assert!(m.odd, "the fifth still tells the way up");
    let lying = Matrix34 { m: [[0.92815274, -0.32169712, 0.18719864, -0.098851316], [-0.0013460896, 0.50004804, 0.86599666, 1.1904975], [-0.37219688, -0.8040293, 0.46368793, -0.2470678]] };
    let (mm, deg) = (apart_m(&m.frame, &lying) * 1000.0, turned_deg(&m.frame, &lying));
    assert!(mm < 1.0 && deg < 0.3, "{mm:.2} mm, {deg:.2} deg from where the lying presses agreed");
}

/// A mark pulled 40 px is no mark beside something: the four others never take its place as "near" (a misread, or the panel turned over).
#[test]
fn a_mark_pulled_far_is_not_left_out_and_taken() {
    let real = with_rot(exp([0.25, 0.35, 0.1]), [0.02, -0.05, -0.45]);
    let known = Known { width: true, way_up: false };
    let mut shots = pair().map(|eye| shot5(eye, real, &[0, 1, 2, 3, 4], false, Some(7)));
    for s in shots.iter_mut() {
        let p = s.marks[ODD_MARK].unwrap();
        s.marks[ODD_MARK] = Some([p[0] + 24.0, p[1] + 32.0]);
    }
    assert!(measure_known(&shots[0], Some(&shots[1]), None, pair(), width_m(U4), Some((real, U4)), known).is_err());
}

/// Round 8 (turn9's carried presses 23 and 25): votes strung out by a moving hand never place, however many lie near their median; the press
/// looks to the end of its window and asks for the camera held still. Once the newest three agree (the hand slowed), it places there.
#[test]
fn votes_strung_out_by_a_moving_hand_never_place() {
    let t = Instant::now();
    let unit = U4;
    let place = |mm: f32| then(&plane(), &pos(mm / 1000.0, 0.0, 0.0));
    let run = |offsets: &[f32]| {
        let mut r = Reposition::default();
        r.press(t, plane(), unit, None, true, false);
        let mut decided = None;
        for (i, mm) in offsets.iter().enumerate() {
            let ms = 40 + 60 * i as u64;
            let sys = 1000.0 + ms as f64 / 1000.0;
            r.turn(t + Duration::from_millis(ms), Some(identity()), [None; 2], None, Some(sys), Duration::ZERO);
            r.measured(&Measured { frame_index: Some(ms as u32), frame_time_s: Some(sys), ..marked_at(place(*mm), identity()) }).unwrap();
            decided = decided.or(r.decide(t + Duration::from_millis(ms + 1)));
        }
        decided.or_else(|| r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1)))
    };
    // Turn9's press 25, in millimetres along one line.
    assert_eq!(run(&[5.0, 0.4, 18.4, 28.5, 0.2, 17.5, 19.1]), Some(Outcome::Missed(Missed::Moving)));
    match run(&[5.0, 18.4, 0.3, 0.1, 0.4]) {
        Some(Outcome::Put { panel, pictures, .. }) => assert!(pictures == 3 && apart_m(&panel, &place(0.27)) < 0.001),
        other => panic!("the newest three agree: {other:?}"),
    }
}

/// Round 8 (turn9's carried press 23): votes of a carried panel can agree and all be wrong, dated alike at speed. Here they are dated
/// exactly and still never place while the hand moves at 0.7 m/s: what the sandbox's dating may be off by (40 ms) at that speed is 28 mm.
/// Once the hand has stopped, three steady votes place it in the hand.
#[test]
fn agreeing_votes_of_a_carried_panel_wait_for_the_hand_to_stop() {
    let t = Instant::now();
    let grip = pos(0.0, 0.05, -0.4);
    let run = |x: &dyn Fn(u64) -> f32| {
        let mut r = Reposition::default();
        r.press(t, then(&pos(x(0), 0.0, 0.0), &grip), U4, Some(0), true, false);
        let (mut decided, mut last) = (None, 0u64);
        for i in 0..8u64 {
            let ms = 100 + 60 * i;
            while last < ms {
                last += 10;
                r.turn(t + Duration::from_millis(last), Some(identity()), [Some(pos(x(last), 0.0, 0.0)), None], Some(0), Some(1000.0 + last as f64 / 1000.0), Duration::ZERO);
            }
            let room = then(&pos(x(ms), 0.0, 0.0), &grip);
            let vote = r.measured(&Measured { frame_index: Some(ms as u32), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(room, identity()) });
            println!("vote at {ms} ms: {:?}", vote.err());
            decided = decided.or(r.decide(t + Duration::from_millis(ms + 1)));
        }
        decided.or_else(|| r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1)))
    };
    assert_eq!(run(&|ms| 0.7 * ms as f32 / 1000.0), Some(Outcome::Missed(Missed::Moving)));
    match run(&|ms| 0.7 * ms.min(250) as f32 / 1000.0) {
        Some(Outcome::Put { panel, held: Some(0), pictures, .. }) => assert!(pictures >= 3 && apart_m(&panel, &grip) < 0.001, "{pictures} {:?}", panel),
        other => panic!("stopped, three steady votes: {other:?}"),
    }
}

/// Round 8: the speed rule reads the hand that holds the camera, so it never refuses a camera in no hand (left in the world, on a
/// tripod), however the hands move; a carried press that finds too few marks says "hold it still", not "not found".
#[test]
fn the_speed_rule_reads_only_a_holding_hand() {
    let t = Instant::now();
    let lying = then(&plane(), &pos(0.0, 0.0, 0.0));
    let mut r = Reposition::default();
    r.press(t, lying, U4, None, true, false);
    let mut decided = None;
    for ms in (10..=400u64).step_by(10) {
        let whirl = pos(1.5 * ms as f32 / 1000.0, 0.0, -0.3);
        r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(whirl), Some(then(&whirl, &pos(0.2, 0.0, 0.0)))], None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if ms % 60 == 40 {
            let _ = r.measured(&Measured { frame_index: Some(ms as u32), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(lying, identity()) });
            decided = decided.or(r.decide(t + Duration::from_millis(ms + 1)));
        }
    }
    assert!(matches!(decided, Some(Outcome::Put { held: None, .. })), "lying, both hands moving 1.5 m/s: {decided:?}");

    // Carried at 0.7 m/s, no picture found the marks.
    let grip = pos(0.0, 0.05, -0.4);
    let mut r = Reposition::default();
    r.press(t, grip, U4, Some(0), true, false);
    for ms in (10..=400u64).step_by(10) {
        r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(pos(0.7 * ms as f32 / 1000.0, 0.0, 0.0)), None], Some(0), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
    }
    assert_eq!(r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1)), Some(Outcome::Missed(Missed::Moving)));
    // Held still, none found: not found.
    let mut r = Reposition::default();
    r.press(t, grip, U4, Some(0), true, false);
    for ms in (10..=400u64).step_by(10) {
        r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(identity()), None], Some(0), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
    }
    assert_eq!(r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1)), Some(Outcome::Missed(Missed::NotFound)));
}
