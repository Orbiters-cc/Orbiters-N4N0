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
            // Where a record includes pre-press poses, those supply the end of the gap.
            // Repeating the previous pose right up to the button would overwrite that history.
            let resume_ns = press["kept"].as_array().and_then(|k| k.first()).and_then(|k| k["ns"].as_u64()).unwrap_or(press_ns);
            while ns + 11_000_000 < resume_ns {
                ns += 11_000_000;
                frame_clock = frame_clock.map(|s| s + 0.011);
                let mut l = l.clone();
                l["frame_clock"][0] = frame_clock.map_or(Value::Null, Value::from);
                l["frame_clock"][1] = Value::Null;
                feed(&mut r, ns, &l);
            }
        }
        // turn9's records start at the press, the app kept 1.2 s before it: a vote dated within 40 ms of the press cannot be judged on them.
        // Only when the holding hand did not move at all across the record, its first pose is taken as held 110 ms before the press.
        if let (Some(h), true) = (press["holder"].as_u64().map(|h| h as usize), press["kept"].is_null()) {
            let turns: Vec<&Value> = lines.iter().filter(|l| l["kind"] == "turn").collect();
            let hand_at = |l: &Value| m34(&l["hands"][h]).map(|m| [m.m[0][3], m.m[1][3], m.m[2][3]]);
            let first = turns.first().and_then(|l| hand_at(l));
            let still = first.is_some() && turns.iter().all(|l| hand_at(l).zip(first).is_some_and(|(a, b)| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt() < 0.0001));
            if let (true, Some(l)) = (still, turns.first()) {
                println!("REPLAY9-HEAD {number} the hand still throughout, its first pose 110 ms before the press");
                let first_ns = l["ns"].as_u64().unwrap_or(press_ns);
                for k in (1..=10u64).rev() {
                    let ns = first_ns.saturating_sub(11_000_000 * k);
                    let mut l = (*l).clone();
                    l["frame_clock"][0] = l["frame_clock"][0].as_f64().map_or(Value::Null, |s| Value::from(s - 0.011 * k as f64));
                    l["frame_clock"][1] = Value::Null;
                    feed(&mut r, ns, &l);
                }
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
        // Reader head polls are independent of overlay turns and carry no controllers or frame clock.
        // Consume them in time order; an eye cannot be certified by a poll still in the future.
        let mut heads = press["head_polls"].as_array().into_iter().flatten().peekable();
        for l in &lines[1..] {
            let ns = l["ns"].as_u64().unwrap_or(end);
            while let Some(p) = heads.next_if(|p| p["ns"].as_u64().is_some_and(|t| t <= ns)) {
                r.read_heads.push_back((at(p["ns"].as_u64().unwrap()), m34(&p["head"])));
            }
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
                        .map(|m| Measured { exposure: Some((if l["frame_time_s"].is_number() { Eyes::Frame } else { Eyes::Now }, at(ns), at(ns))), frame_time_s: l["frame_time_s"].as_f64(), frame_index: l["frame_index"].as_u64().map(|v| v as u32), generation: r.generation(), ..m });
                    let vote = measured.and_then(|m| r.measured(&m));
                    println!("REPLAY9-LOOK {number} {:?}", vote.err());
                    outcome = r.decide(at(ns));
                }
                _ => {}
            }
        }
        // The record ends at the app's decision: the newest vote's later moments (round 8: a held vote counts once its poses 40 ms after
        // are kept) are not in it. Only while the holding hand was still over the record's last 80 ms, it is taken still 66 ms more.
        if let (true, true, Some(h), Some((ns, l))) = (started, outcome.is_none(), held, last_turn.clone()) {
            let hand_at = |l: &Value| m34(&l["hands"][h]).map(|m| [m.m[0][3], m.m[1][3], m.m[2][3]]);
            let last = hand_at(&l);
            let still = last.is_some() && lines.iter().filter(|t| t["kind"] == "turn" && t["ns"].as_u64().unwrap_or(0) + 80_000_000 >= ns).all(|t| {
                hand_at(t).zip(last).is_some_and(|(a, b)| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt() < 0.0001)
            });
            if still {
                println!("REPLAY9-TAIL {number} the hand still, 66 ms more of its last pose");
                let mut frame_clock = l["frame_clock"][0].as_f64();
                for k in 1..=6u64 {
                    let ns = ns + 11_000_000 * k;
                    frame_clock = frame_clock.map(|s| s + 0.011);
                    let mut l = l.clone();
                    l["frame_clock"][0] = frame_clock.map_or(Value::Null, Value::from);
                    l["frame_clock"][1] = Value::Null;
                    feed(&mut r, ns, &l);
                    end = end.max(ns);
                    outcome = r.decide(at(ns));
                    if outcome.is_some() {
                        break;
                    }
                }
            }
        }
        // The end of its window, when nothing was decided within the record.
        if started && outcome.is_none() {
            outcome = r.decide(at(end) + MEASURE_AT_MOST);
        }
        println!("REPLAY9 {number} {outcome:?}");
        // As the app: a press's placement is applied at once (it was, live, wherever its holding hand was tracked), so its way up is kept.
        if matches!(outcome, Some(Outcome::Put { burst: false, .. })) {
            r.placement_applied();
        }
        // Each vote's moment against the press, and what the speed rule said of it then.
        let p0 = at(press_ns);
        let rel = |i: Instant| if i >= p0 { i.duration_since(p0).as_secs_f64() * 1000.0 } else { -(p0.duration_since(i).as_secs_f64() * 1000.0) };
        let gen: Vec<&Kept> = r.kept.iter().filter(|k| k.generation == r.generation).collect();
        println!("REPLAY9-KEPT {number} generation {} from {:.1} to {:.1} ms, {} poses", r.generation, gen.first().map_or(f64::NAN, |k| rel(k.at)), gen.last().map_or(f64::NAN, |k| rel(k.at)), gen.len());
        for s in r.samples.iter().filter(|s| s.method == Method::Marks) {
            println!("REPLAY9-VOTE {number} at {:.1} ms {:?} hand {}", rel(s.at), r.steadiness(s, held), s.hand.is_some());
        }
    }
}

/// Round 8, turn9's press 2 (its recorded look, all five marks on both eyes of one frame): our own tools, frozen 4 cm off, lay along the
/// camera's left edge by the fifth mark, and its centre came out 1.3 px off in both eyes alike. All five refused every look ("the marks
/// disagree with the measured width"); without the fifth the four fit, the fifth still lies where they put it, and the
/// panel is where turn9's lying presses agreed it was (the replay's press 1, they agreed within 0.3 mm), in the way up already known.
#[test]
fn turn9_press_2_measures_from_the_four_marks_beside_the_pulled_one() {
    let l: Value = serde_json::from_str(include_str!("../../testdata_camera/sandbox/turn9-press2-look.json")).unwrap();
    let (shots, eye_to_head, believed) = look_inputs(&l);
    let width = l["width_m"].as_f64().unwrap() as f32;
    // Astra round 8 (3): the same pixels are a panel turned over with its fifth covered and a blob where the fifth was: a refit never tells
    // the way up, so without one known it waits.
    assert!(measure_known(&shots[0], Some(&shots[1]), None, eye_to_head, width, believed, Known { width: true, way_up: false }).is_err());
    let m = measure_known(&shots[0], Some(&shots[1]), None, eye_to_head, width, believed, Known { width: true, way_up: true }).expect("the four beside the pulled one");
    assert!(!m.odd, "a mark left out never tells the way up");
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
/// looks to the end of its window. Once the newest three agree (the hand slowed), it places there. In a hand kept still here (the hand's
/// own motion is the speed rule's): the scatter alone, which says "not found", held or lying.
#[test]
fn votes_strung_out_by_a_moving_hand_never_place() {
    let t = Instant::now();
    let place = |mm: f32| then(&plane(), &pos(mm / 1000.0, 0.0, 0.0));
    let run = |held: Option<usize>, offsets: &[f32]| {
        let mut r = Reposition::default();
        r.press(t, plane(), U4, held, true, false);
        let hands = [held.map(|_| identity()), None];
        let (mut decided, mut last) = (None, 0u64);
        let mut turn_to = |r: &mut Reposition, ms: u64| {
            while last < ms {
                last += 10;
                r.turn(t + Duration::from_millis(last), Some(identity()), hands, held, Some(1000.0 + last as f64 / 1000.0), Duration::ZERO);
            }
        };
        // From 160 ms: a held picture's hand is taken 88 ms before its dating, a lying one's poses kept 130 ms before (round 9).
        for (i, mm) in offsets.iter().enumerate() {
            let ms = 160 + 60 * i as u64;
            turn_to(&mut r, ms);
            r.measured(&Measured { frame_index: Some(ms as u32), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(place(*mm), identity()) }).unwrap();
            decided = decided.or(r.decide(t + Duration::from_millis(ms + 1)));
        }
        let end = 160 + 60 * offsets.len() as u64 + 100;
        turn_to(&mut r, end);
        decided.or_else(|| r.decide(t + Duration::from_millis(end + 1))).or_else(|| r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1)))
    };
    // Turn9's press 25, in millimetres along one line.
    let press25 = [5.0, 0.4, 18.4, 28.5, 0.2, 17.5, 19.1];
    // In a hand that never moved, the scatter is the pictures', not motion (Astra's verify, d): "not found", never "hold it still".
    assert_eq!(run(Some(0), &press25), Some(Outcome::Missed(Missed::NotFound)));
    // Lying (a tripod), the same scatter is not motion.
    assert_eq!(run(None, &press25), Some(Outcome::Missed(Missed::NotFound)));
    for held in [Some(0), None] {
        match run(held, &[5.0, 18.4, 0.3, 0.1, 0.4]) {
            Some(Outcome::Put { panel, pictures, .. }) => assert!(pictures == 3 && apart_m(&panel, &place(0.27)) < 0.001),
            other => panic!("the newest three agree: {other:?}"),
        }
        // Astra round 8 (4): the newest two disagree by 6 mm (their median moved), the newest three agree within 3 mm of theirs.
        match run(held, &[-18.0, 18.0, 0.0, -3.0, 3.0]) {
            Some(Outcome::Put { panel, pictures, .. }) => assert!(pictures == 3 && apart_m(&panel, &place(0.0)) < 0.0005, "{held:?} {pictures}"),
            other => panic!("the newest three agree within 3 mm: {other:?}"),
        }
    }
}

/// Round 8 (turn9's carried press 23): votes of a carried panel can agree and all be wrong, dated alike at speed. Here they are dated
/// exactly and still never place while the hand moves at 0.7 m/s: a picture may show the panel drawn 130 ms before its dating to 10 ms
/// after (round 9), 98 mm at that speed. Once the hand has stopped (250 ms), the three votes whose windows it stood still over (400, 460,
/// 520 ms) place it in the hand.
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
        while last < 540 {
            last += 10;
            r.turn(t + Duration::from_millis(last), Some(identity()), [Some(pos(x(last), 0.0, 0.0)), None], Some(0), Some(1000.0 + last as f64 / 1000.0), Duration::ZERO);
        }
        decided.or_else(|| r.decide(t + Duration::from_millis(541))).or_else(|| r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1)))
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

/// Astra round 8 (1): votes of a moving hand pass no rule on missing pose history. Carried at 0.7 m/s, three pictures dated 0, 11 and 22 ms
/// into newly kept poses, exposed 40 ms later than dated: they agree 28 mm off. Their moments' poses are not all kept: they never count.
/// No vote judged, but the poses kept show the holding hand moving: "hold still" (the orchestrator's 1a, 2026-12-07).
#[test]
fn votes_without_the_poses_of_their_moments_never_place() {
    let t = Instant::now();
    let grip = pos(0.0, 0.05, -0.4);
    let hand = |ms: f32| pos(0.7 * ms / 1000.0, 0.0, 0.0);
    let mut r = Reposition::default();
    r.press(t, then(&hand(0.0), &grip), U4, Some(0), true, false);
    let mut decided = None;
    let mut ms = 0u64;
    while ms <= 400 {
        r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(hand(ms as f32)), None], Some(0), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if ms == 22 {
            for at in [0u64, 11, 22] {
                let seen = then(&hand(at as f32 + 40.0), &grip);
                let _ = r.measured(&Measured { frame_index: Some(at as u32 + 1), frame_time_s: Some(1000.0 + at as f64 / 1000.0), ..marked_at(seen, identity()) });
            }
        }
        decided = decided.or(r.decide(t + Duration::from_millis(ms)));
        ms += 11;
    }
    let decided = decided.or_else(|| r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1)));
    assert_eq!(decided, Some(Outcome::Missed(Missed::Moving)));
}

/// Astra round 8 (1): the rule reads the largest excursion over a picture's plausible moments, both ways, not the net move behind it. A hand
/// still, then 12 mm in 18 ms, then still: pictures dated before the reach but exposed after it agree 12 mm off; and 0.09 m/s steady
/// (3.6 mm in 40 ms) is not still either. Both refuse; the same pictures of a still hand place.
#[test]
fn a_reach_around_the_pictures_moments_is_not_still() {
    let t = Instant::now();
    let grip = pos(0.0, 0.05, -0.4);
    let run = |hand: &dyn Fn(f32) -> Matrix34, exposed_late_ms: f32| {
        let mut r = Reposition::default();
        r.press(t, then(&hand(0.0), &grip), U4, Some(0), true, false);
        let mut decided = None;
        let mut ms = 0u64;
        while ms <= 1000 {
            r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(hand(ms as f32)), None], Some(0), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
            if ms == 560 {
                for at in [500u64, 511, 522] {
                    let seen = then(&hand(at as f32 + exposed_late_ms), &grip);
                    let _ = r.measured(&Measured { frame_index: Some(at as u32), frame_time_s: Some(1000.0 + at as f64 / 1000.0), ..marked_at(seen, identity()) });
                }
            }
            decided = decided.or(r.decide(t + Duration::from_millis(ms)));
            ms += 2;
        }
        decided.or_else(|| r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1)))
    };
    let reach = |ms: f32| pos(0.012 * ((ms - 522.0) / 18.0).clamp(0.0, 1.0), 0.0, 0.0);
    assert_eq!(run(&reach, 40.0), Some(Outcome::Missed(Missed::Moving)));
    let slow = |ms: f32| pos(0.09 * ms / 1000.0, 0.0, 0.0);
    assert_eq!(run(&slow, 0.0), Some(Outcome::Missed(Missed::Moving)));
    match run(&|_| identity(), 0.0) {
        Some(Outcome::Put { panel, pictures: 3, .. }) => assert!(apart_m(&panel, &grip) < 0.001),
        other => panic!("a still hand: {other:?}"),
    }
}

/// Astra round 8 (2): a refit without one mark never measures with a width not measured. Left eye all five, right eye 0, 1 and the fifth,
/// the fifth pulled 3 px on both, the width believed 5 % high and never measured: without the fifth only two marks are on both eyes, so no
/// refit; nothing 22 mm off.
#[test]
fn a_mark_left_out_never_leaves_an_unmeasured_width() {
    let real = with_rot(exp([0.2, 0.3, 0.05]), [0.02, -0.03, -0.45]);
    let mut shots = [shot5(pair()[0], real, &[0, 1, 2, 3, 4], false, Some(3)), shot5(pair()[1], real, &[0, 1, 4], false, Some(3))];
    for s in shots.iter_mut() {
        let p = s.marks[ODD_MARK].unwrap();
        s.marks[ODD_MARK] = Some([p[0] + 3.0, p[1]]);
    }
    let believed = (then(&real, &pos(0.004, 0.0, 0.0)), U4 * 1.05);
    match measure_known(&shots[0], Some(&shots[1]), None, pair(), width_m(U4 * 1.05), Some(believed), Known { width: false, way_up: true }) {
        Err(_) => {}
        Ok(m) => assert!(m.stereo && apart_m(&m.frame, &real) < 0.002, "{:.1} mm off, stereo {}", apart_m(&m.frame, &real) * 1000.0, m.stereo),
    }
}

/// Astra round 8 (3): a press that places nothing leaves the way up as it was before it: the fifth one of its looks saw is never confirmed.
#[test]
fn a_press_that_places_nothing_seeds_no_way_up() {
    let t = Instant::now();
    let mut r = Reposition::default();
    r.press(t, plane(), U4, None, true, false);
    r.turn(t + Duration::from_millis(10), Some(identity()), [None; 2], None, Some(1000.010), Duration::ZERO);
    r.measured(&Measured { frame_index: Some(1), frame_time_s: Some(1000.010), ..marked_at(plane(), identity()) }).unwrap();
    assert!(r.known().way_up, "told by the look, for the press's own next looks");
    assert_eq!(r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1)), Some(Outcome::Missed(Missed::NotFound)));
    assert!(!r.known().way_up, "one look, nothing placed: not kept for later presses");
}

/// Astra's verify (B): the press has one deadline. Holders changing every 800 ms (no usable marks) start the evidence again each time, never
/// the person's wait: "Measuring" ends at the press and [`MEASURE_AT_MOST`].
#[test]
fn holder_changes_never_move_the_press_deadline() {
    let t = Instant::now();
    let mut r = Reposition::default();
    r.press(t, plane(), U4, Some(0), true, false);
    let end = MEASURE_AT_MOST.as_millis() as u64;
    let mut ms = 0u64;
    while ms + 10 < end {
        ms += 10;
        let holder = Some(((ms / 800) % 2) as usize);
        r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(identity()), Some(identity())], holder, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        assert_eq!(r.decide(t + Duration::from_millis(ms)), None, "{ms} ms");
    }
    assert!(matches!(r.decide(t + MEASURE_AT_MOST), Some(Outcome::Missed(_))));
}

/// Astra's verify (b): a picture exposed before the press, with the fifth mark, tells the press's own looks the way up; the press places
/// nothing: it is gone. Compared by what happened since the press, not by the picture's time.
#[test]
fn an_exposure_from_before_the_press_seeds_no_way_up() {
    let t = Instant::now();
    let mut r = Reposition::default();
    for ms in (0..=100u64).step_by(10) {
        r.turn(t + Duration::from_millis(ms), Some(identity()), [None; 2], None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
    }
    r.press(t + Duration::from_millis(100), plane(), U4, None, true, false);
    r.turn(t + Duration::from_millis(110), Some(identity()), [None; 2], None, Some(1000.110), Duration::ZERO);
    r.measured(&Measured { frame_index: Some(1), frame_time_s: Some(1000.090), ..marked_at(plane(), identity()) }).unwrap();
    assert!(r.known().way_up, "told by the look");
    assert_eq!(r.decide(t + Duration::from_millis(100) + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::NotFound)));
    assert!(!r.known().way_up, "exposed 10 ms before the press, nothing placed: not kept");
}

/// Astra's verify (b): a grip on the lying camera during a press clears the way up; a look after it tells one again; the press places
/// nothing: the way up from before the grip never comes back.
#[test]
fn a_grip_during_a_press_never_brings_back_the_way_up_from_before_it() {
    let t = Instant::now();
    let mut r = Reposition::default();
    let lying = |r: &mut Reposition, ms: u64| r.turn(t + Duration::from_millis(ms), Some(identity()), [None; 2], None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
    // Placed lying: the way up known and kept.
    r.press(t, plane(), U4, None, true, false);
    for (i, ms) in [10u64, 20, 30].into_iter().enumerate() {
        lying(&mut r, ms);
        r.measured(&Measured { frame_index: Some(i as u32 + 1), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(plane(), identity()) }).unwrap();
    }
    assert!(matches!(r.decide(t + Duration::from_millis(31)), Some(Outcome::Put { held: None, .. })));
    r.placement_applied();
    assert!(r.known().way_up);
    // The next press: a grip, then one look with the fifth mark, then nothing more.
    lying(&mut r, 100);
    r.press(t + Duration::from_millis(100), plane(), U4, None, true, false);
    r.gripped([true, false]);
    assert!(!r.known().way_up, "turned over in the grip, maybe");
    lying(&mut r, 110);
    r.measured(&Measured { frame_index: Some(9), frame_time_s: Some(1000.110), ..marked_at(plane(), identity()) }).unwrap();
    assert!(r.known().way_up);
    assert!(matches!(r.decide(t + Duration::from_millis(100) + MEASURE_AT_MOST), Some(Outcome::Missed(_))));
    assert!(!r.known().way_up, "the way up from before the grip came back");
}

/// Astra's verify (b): a placement the app does not apply (a burst, a hand not tracked) keeps no way up; applied, it does.
#[test]
fn a_way_up_is_kept_only_once_its_placement_is_applied() {
    let t = Instant::now();
    for applied in [false, true] {
        let mut r = Reposition::default();
        r.press(t, plane(), U4, None, true, false);
        for (i, ms) in [10u64, 20, 30].into_iter().enumerate() {
            r.turn(t + Duration::from_millis(ms), Some(identity()), [None; 2], None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
            r.measured(&Measured { frame_index: Some(i as u32 + 1), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(plane(), identity()) }).unwrap();
        }
        assert!(matches!(r.decide(t + Duration::from_millis(31)), Some(Outcome::Put { .. })));
        if applied { r.placement_applied() } else { r.placement_dropped() }
        assert_eq!(r.known().way_up, applied);
    }
}

/// Astra's verify (b): another opening or another avatar worn ([`Reposition::forget`]) forgets the way up, and a picture exposed before it
/// never counts.
#[test]
fn another_opening_or_avatar_forgets_the_way_up_and_older_pictures() {
    let t = Instant::now();
    let mut r = Reposition::default();
    for ms in (0..=50u64).step_by(10) {
        r.turn(t + Duration::from_millis(ms), Some(identity()), [None; 2], None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
    }
    r.press(t + Duration::from_millis(50), plane(), U4, None, true, false);
    r.measured(&Measured { frame_index: Some(1), frame_time_s: Some(1000.040), ..marked_at(plane(), identity()) }).unwrap();
    assert!(r.known().way_up);
    r.forget();
    assert_eq!(r.known(), Known::default());
    r.press(t + Duration::from_millis(60), plane(), U4, None, true, false);
    r.turn(t + Duration::from_millis(70), Some(identity()), [None; 2], None, Some(1000.070), Duration::ZERO);
    assert!(r.measured(&Measured { frame_index: Some(2), frame_time_s: Some(1000.045), ..marked_at(plane(), identity()) }).is_err(), "exposed before");
}

/// Astra's verify (c): the holder believed is the hand, which sets off at 1 m/s at 100 ms; three pictures dated 100, 111 and 122 ms were
/// drawn 40 ms earlier, the panel still where it was. In the hand they spread 22 mm, in the room they agree: the pictures say "lying". The
/// hand beside it moved and the votes never disprove it carried the panel: nothing is placed in the room, and the line asks to hold still.
/// The same with a pickup never seen (believed lying, carried at 0.27 m/s: the room votes 0, 3 and 6 mm).
#[test]
fn a_hand_that_may_carry_the_panel_keeps_it_out_of_the_room() {
    let t = Instant::now();
    let grip = pos(0.0, 0.05, -0.1);
    let run = |believed: Option<usize>, hand: &dyn Fn(f32) -> Matrix34, drawn: &[(u64, f32)]| {
        let mut r = Reposition::default();
        r.press(t, then(&hand(0.0), &grip), U4, believed, true, false);
        let mut decided = None;
        let mut ms = 0u64;
        while ms <= 400 {
            r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(hand(ms as f32)), None], believed, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
            if ms == 200 {
                for (i, &(dated, at)) in drawn.iter().enumerate() {
                    let seen = then(&hand(at), &grip);
                    let _ = r.measured(&Measured { frame_index: Some(i as u32 + 1), frame_time_s: Some(1000.0 + dated as f64 / 1000.0), ..marked_at(seen, identity()) });
                }
            }
            decided = decided.or(r.decide(t + Duration::from_millis(ms)));
            ms += 10;
        }
        decided.or_else(|| r.decide(t + MEASURE_AT_MOST))
    };
    let sets_off = |ms: f32| pos((ms - 100.0).max(0.0) / 1000.0, 0.0, 0.0);
    let early = run(Some(0), &sets_off, &[(100, 60.0), (111, 71.0), (122, 82.0)]);
    assert_eq!(early, Some(Outcome::Missed(Missed::Moving)), "dated late, in a hand setting off");
    let carried = |ms: f32| pos(0.27 * ms / 1000.0, 0.0, 0.0);
    let unseen = run(None, &carried, &[(150, 150.0), (161, 161.0), (172, 172.0)]);
    assert_eq!(unseen, Some(Outcome::Missed(Missed::Moving)), "a pickup never seen");
    // A hand that rests beside the lying camera, or presses and goes (0.3 m/s from 5 cm away): it never carried it. Placed. Going, two
    // pictures whose drawing windows (130 ms before their dating to 10 ms after) lie 20 ms apart disprove it carried the panel (6 mm).
    let lying = then(&pos(0.0, 0.0, 0.0), &grip);
    let rests = run(None, &|_| pos(0.03, 0.0, 0.0), &[(140, 140.0), (170, 170.0), (195, 195.0)]);
    assert!(matches!(rests, Some(Outcome::Put { held: None, panel, .. }) if apart_m(&panel, &then(&pos(0.03, 0.0, 0.0), &grip)) < 0.001), "{rests:?}");
    let mut r = Reposition::default();
    r.press(t, lying, U4, None, true, false);
    let mut decided = None;
    for ms in (0..=600u64).step_by(10) {
        let goes = pos(0.05 + 0.3 * ms as f32 / 1000.0, 0.0, 0.0);
        r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(then(&goes, &grip)), None], None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if [140, 300, 460].contains(&ms) {
            r.measured(&Measured { frame_index: Some(ms as u32), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(lying, identity()) }).unwrap();
        }
        decided = decided.or(r.decide(t + Duration::from_millis(ms)));
    }
    assert!(matches!(decided, Some(Outcome::Put { held: None, .. })), "the hand that pressed went: {decided:?}");
}

/// Astra's verify (e): the keeper (Translate, QR code, an open page) moves the copy only on measures a press could count: carried at 0.7 m/s
/// with pictures exposed 40 ms after their dating, three grips agree 28 mm off and never move the tools; the same pictures of a still hand do.
#[test]
fn the_keeper_never_moves_the_copy_on_a_moving_hand_s_measures() {
    let t = Instant::now();
    let grip = pos(0.0, 0.05, -0.1);
    let off = then(&grip, &pos(0.02, 0.0, 0.0));
    for speed in [0.7f32, 0.0] {
        let hand = |ms: f32| pos(speed * ms / 1000.0, 0.0, 0.0);
        let mut r = Reposition::default();
        let mut keeper = Keeper::default();
        let mut moved = None;
        for ms in (0..=600u64).step_by(10) {
            r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(hand(ms as f32)), None], Some(0), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
            if [300, 340, 380].contains(&ms) {
                let seen = then(&hand(ms as f32 + 40.0), &grip);
                let m = Measured { frame_index: Some(ms as u32), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(seen, identity()) };
                r.kept_measure(&mut keeper, t + Duration::from_millis(ms), &m, Some(0)).unwrap();
            }
            moved = moved.or(keeper.decide(&r, t + Duration::from_millis(ms), &off, U4, Some(0)));
        }
        match (speed > 0.0, moved) {
            (true, None) => {}
            (false, Some((to, ..))) => assert!(apart_m(&to, &grip) < 0.001),
            (_, other) => panic!("{speed} m/s: {other:?}"),
        }
    }
}

/// Astra's verify (D): the gate of a mark left out, with the way up known. The fifth pulled 1.3 px (turn9's press 2) is left out and the
/// four measure; pulled past the gate (4 px at most, 0.5 % of the panel's projected width below 800 px) it is not, and nothing is measured.
#[test]
fn a_mark_left_out_must_lie_within_the_gate() {
    let real = with_rot(exp([0.25, 0.35, 0.1]), [0.02, -0.05, -0.45]);
    let known = Known { width: true, way_up: true };
    let pulled = |px: f32| {
        let mut shots = pair().map(|eye| shot5(eye, real, &[0, 1, 2, 3, 4], false, Some(7)));
        for s in shots.iter_mut() {
            let p = s.marks[ODD_MARK].unwrap();
            s.marks[ODD_MARK] = Some([p[0] + px * 0.6, p[1] + px * 0.8]);
        }
        measure_known(&shots[0], Some(&shots[1]), None, pair(), width_m(U4), Some((real, U4)), known)
    };
    // The gate of this panel on these eyes.
    let shot = shot5(pair()[0], real, &[0, 1, 2, 3, 4], false, Some(7));
    let (q, ..) = marks_predicted(&shot.eye, &shot.mirror, shot.size, &real, U4).unwrap();
    let wide = (q[1][0] - q[0][0]).hypot(q[1][1] - q[0][1]).max((q[2][0] - q[3][0]).hypot(q[2][1] - q[3][1])) / (marks::CENTRES[1][0] - marks::CENTRES[0][0]);
    let gate = (DROPPED_MARK_NEAR_OF_WIDTH * wide).min(DROPPED_MARK_NEAR_PX);
    println!("panel {wide:.0} px wide: gate {gate:.2} px");
    for px in [40.0, gate * 1.5] {
        match pulled(px) {
            Err(_) => {}
            Ok(m) => assert!(m.odd && apart_m(&m.frame, &real) < 0.002, "pulled {px:.1} px: left out and taken, {:.1} mm", apart_m(&m.frame, &real) * 1000.0),
        }
    }
    match pulled(gate * 0.6) {
        Ok(m) => assert!(apart_m(&m.frame, &real) < 0.002, "{:.1} mm", apart_m(&m.frame, &real) * 1000.0),
        Err(e) => panic!("within the gate ({:.2} px): {e}", gate * 0.6),
    }
}

/// Round 9 (the orchestrator's bound): a held vote is put in the hand as it was 88 ms before its dating, and counts only while the hand's
/// poses from 130 ms before to 10 ms after keep the panel within 4 mm of that. A person's hold (2 cm/s drift, 1.2 mm tremor at 8 Hz),
/// pictures drawn 100 ms before their dating: placed, within the bound of the true panel. 6 cm/s: told to hold still. (At 3 cm/s with the
/// tremor about half the moments pass: eval_window.py's model, 67 % of 2-4 cm/s holds.)
#[test]
fn a_person_s_still_hold_places_within_the_bound_and_a_drifting_hand_waits() {
    let t = Instant::now();
    let grip = pos(0.0, 0.03, -0.12);
    for (speed, places) in [(0.02f32, true), (0.06, false)] {
        let hand = |ms: f32| {
            let u = ms / 1000.0;
            pos(speed * u + 0.0012 * (u * 50.0).sin(), 0.0009 * (u * 43.0).cos(), 0.0)
        };
        let mut r = Reposition::default();
        r.press(t, then(&hand(0.0), &grip), U4, Some(1), true, false);
        let mut decided = None;
        for ms in (0..=900u64).step_by(10) {
            r.turn(t + Duration::from_millis(ms), Some(identity()), [None, Some(hand(ms as f32))], Some(1), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
            if [350u64, 470, 600].contains(&ms) {
                let seen = then(&hand(ms as f32 - 100.0), &grip);
                r.measured(&Measured { frame_index: Some(ms as u32), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(seen, identity()) }).unwrap();
            }
            decided = decided.or(r.decide(t + Duration::from_millis(ms)));
        }
        let decided = decided.or_else(|| r.decide(t + MEASURE_AT_MOST));
        match (places, decided) {
            (true, Some(Outcome::Put { held: Some(1), panel, .. })) => assert!(apart_m(&panel, &grip) < AGREE_M, "{:.2} mm", apart_m(&panel, &grip) * 1000.0),
            (false, Some(Outcome::Missed(Missed::Moving))) => {}
            (_, other) => panic!("{speed} m/s: {other:?}"),
        }
    }
}

/// Round 9 (turn9's presses 13 and 14): pressed 90 ms after the camera was taken, held still. The first picture (dated 32 ms after the press)
/// may show the panel drawn before the grab: it never counts, and the press's record says why. Live, the next picture comes before the
/// release deadline ([`MEASURE_AT_MOST`] is 900 ms there) and places it; had none come, it ends one still vote short, said so.
#[test]
fn a_press_just_after_a_grab_waits_for_the_next_picture_and_says_when_one_vote_short() {
    let t = Instant::now();
    let hand = pos(0.1, 0.0, -0.3);
    let grip = pos(0.0, 0.03, -0.12);
    let (grab, press) = (310u64, 400u64);
    let run = |pictures: &[u64]| {
        let mut r = Reposition::default();
        let mut placed = None;
        for ms in (0..press + 900).step_by(10) {
            let holder = (ms >= grab).then_some(1);
            r.turn(t + Duration::from_millis(ms), Some(identity()), [None, Some(hand)], holder, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
            if ms == press {
                r.press(t + Duration::from_millis(press), then(&hand, &grip), U4, Some(1), true, false);
            }
            for &p in pictures.iter().filter(|&&p| p + 10 > ms && p <= ms) {
                r.measured(&Measured { frame_index: Some(p as u32), frame_time_s: Some(1000.0 + p as f64 / 1000.0), generation: r.generation(), ..marked_at(then(&hand, &grip), identity()) }).unwrap();
            }
            if ms > press && placed.is_none() {
                placed = r.decide(t + Duration::from_millis(ms)).map(|o| (o, ms - press));
            }
        }
        (placed, r)
    };
    // As turn9's press 13: pictures 32, 298 and 350 ms after the press, then the next one 400 ms after.
    let (placed, _) = run(&[press + 32, press + 298, press + 350, press + 400]);
    match placed {
        Some((Outcome::Put { held: Some(1), panel, pictures: 3, .. }, took)) => {
            assert!(apart_m(&panel, &grip) < 0.001);
            assert!(took <= 900, "placed {took} ms after the press, past the release deadline");
        }
        other => panic!("the next picture places it: {other:?}"),
    }
    // Had the next picture not come: one still vote short at the deadline, and why the first did not count.
    let (placed, mut r) = run(&[press + 32, press + 298, press + 350]);
    assert_eq!(placed, None);
    assert_eq!(r.decide(t + Duration::from_millis(press) + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::NotFound)));
    let short = r.tally().and_then(|t| t.short()).expect("one still vote short");
    assert!(short.contains("2 of 3 agree") && short.contains("1 its window reaches before the camera's last change of holding"), "{short}");
    assert!(r.tally_record().is_some_and(|v| v["short"].is_string()));
}

/// Round 9: a whole session's press records are kept, the newest first, never more than the cap together; nothing else in the folder.
#[test]
fn press_records_keep_the_newest_within_count_and_size() {
    let dir = std::env::temp_dir().join(format!("orbiters-press-prune-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    for i in 1..=6u64 {
        std::fs::write(dir.join(format!("{}-press-{i}.jsonl", 1_796_000_000_000u64 + i)), vec![b'x'; 100]).unwrap();
    }
    std::fs::write(dir.join("1796000000001-reposition-1.json"), "{}").unwrap();
    let left = |dir: &std::path::Path| {
        let mut n: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
        n.sort();
        n
    };
    prune_press_traces(&dir, 4, 10_000);
    assert_eq!(left(&dir).iter().filter(|n| n.contains("-press-")).count(), 4);
    assert!(left(&dir).contains(&"1796000000006-press-6.jsonl".to_string()) && !left(&dir).contains(&"1796000000002-press-2.jsonl".to_string()));
    prune_press_traces(&dir, 4, 250);
    assert_eq!(left(&dir), ["1796000000001-reposition-1.json", "1796000000005-press-5.jsonl", "1796000000006-press-6.jsonl"]);
    // The newest is kept even past the cap.
    prune_press_traces(&dir, 4, 10);
    assert_eq!(left(&dir), ["1796000000001-reposition-1.json", "1796000000006-press-6.jsonl"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn takeover_rechecks_the_squeeze_edge_when_three_pictures_place_the_released_camera() {
    use crate::overlay::orbit::camera_reckon::{Reckon, HELD_TAKE};
    let t = Instant::now();
    for mixed in [false, true] {
        let surface = HELD_TAKE.centre[2] + HELD_TAKE.half[2];
        let outside = if mixed { 0.040 } else { 0.100 };
        let right = pos(0.0, 0.0, surface + outside - HELD_TAKE.point[2]);
        let left = identity();
        let released = if mixed { pos(0.1, 0.0, 0.0) } else { pos(0.0, 0.0, 0.060) };
        let believed = if mixed { pos(0.0, 0.0, -0.07) } else { identity() };
        let mut reckon = Reckon::lying_at(believed);
        let hands = [Some(left), Some(right)];
        assert_eq!(reckon.tick(hands, [true, false], [false; 2]).1.taken, Some(0));
        assert_eq!(reckon.tick(hands, [true; 2], [false; 2]).1.ignored, Some(1));
        let hands = [Some(released), Some(right)];
        assert_eq!(reckon.tick(hands, [false, true], [false; 2]).1.let_go, Some(0));
        let mut rp = Reposition::default();
        rp.press(t, believed, U4, None, true, false);
        // In the mixed case the receiver took it at the edge, so its stationary grip kept it there.
        let actual = if mixed { identity() } else { released };
        for ms in (0..=300).step_by(10) {
            rp.turn(t + Duration::from_millis(ms), Some(identity()), hands, None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
            if [160, 200, 240].contains(&ms) {
                rp.measured(&Measured { frame_index: Some(ms as u32), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(actual, identity()) }).unwrap();
            }
        }
        let Some(Outcome::Put { held: None, panel, pictures: 3, .. }) = rp.decide(t + Duration::from_millis(300)) else { panic!("three room pictures") };
        let held = reckon.retake(&panel, hands);
        assert_eq!(held, mixed.then_some(1));
        reckon.put(held, panel, held.and_then(|h| hands[h]));
        assert!(reckon.retake(&panel, hands).is_none());
        let next = then(&right, &pos(0.020, 0.0, 0.0));
        let (shown, _) = reckon.tick([Some(released), Some(next)], [false, true], [false; 2]);
        let expected = if mixed { then(&actual, &pos(0.020, 0.0, 0.0)) } else { actual };
        assert!(apart_m(&shown.unwrap(), &expected) < 0.0001);
    }
}

#[test]
fn three_room_votes_with_a_common_grip_cannot_leave_tools_nine_mm_behind() {
    let t = Instant::now();
    let grip = pos(0.0, 0.05, -0.10);
    let mut rp = Reposition::default();
    rp.press(t, grip, U4, Some(0), true, false);
    let mut outcome = None;
    for ms in (0..=700).step_by(1) {
        let x = match ms {
            0..=200 => 0.0,
            201..=270 => 0.003,
            271..=307 => 0.003 + 0.017 * (ms - 270) as f32 / 37.0,
            308..=410 => 0.020,
            411..=530 => 0.006,
            _ => 0.012,
        };
        let hand = pos(x, 0.0, 0.0);
        let at = t + Duration::from_millis(ms);
        rp.turn(at, Some(identity()), [Some(hand), None], Some(0), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if let Some(px) = [(180, 0.0), (395, 0.003), (610, 0.006)].into_iter().find_map(|(date, px)| (date == ms).then_some(px)) {
            rp.measured(&Measured { frame_index: Some(ms as u32), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(then(&pos(px, 0.0, 0.0), &grip), identity()) }).unwrap();
        }
        if ms >= 621 && outcome.is_none() {
            outcome = rp.decide(at);
        }
    }
    assert_eq!(outcome.or_else(|| rp.decide(t + MEASURE_AT_MOST)), Some(Outcome::Missed(Missed::Moving)));
}

#[test]
fn an_outvoted_keeper_picture_cannot_disprove_the_carrier_of_the_agreeing_three() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let mut rp = Reposition::default();
    let mut keeper = Keeper::default();
    let grip = pos(0.0, 0.0, -0.10);
    for ms in (0..=700).step_by(10) {
        let travel = if ms >= 540 { 0.012 } else if ms >= 470 { 0.006 } else if ms >= 250 { 0.003 } else { 0.0 };
        rp.turn(at(ms), Some(identity()), [Some(pos(travel, 0.0, 0.0)), None], None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
    }
    for (ms, x) in [(160, 0.08), (180, 0.0), (390, 0.003), (600, 0.006)] {
        let m = Measured { method: Method::Outline, frame_time_s: Some(1000.0 + ms as f64 / 1000.0),
            frame_index: Some(ms), ..marked_at(then(&pos(x, 0.0, 0.0), &grip), identity()) };
        rp.kept_measure(&mut keeper, at(700), &m, None).unwrap();
    }
    assert!(keeper.decide(&rp, at(700), &pos(0.03, 0.0, -0.10), U4, None).is_none());
}
/// Read the retained press records chronologically. Replay both reader handoff rules on
/// identical recorded disc coordinates, solved with today's optical gates. Use real turns only, with the recorded picture-to-pose clock
/// offset supplied by the offline scorer. Missing historical fills and HMD polls stay missing.
#[test]
#[ignore = "requires an external headset or test-room press recording"]
fn replay_recorded_drawing_windows() {
    let dir = std::env::var("REPOSITION_RECORDS").expect("press record folder");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect();
    files.sort();
    assert!(!files.is_empty());
    for path in files {
        let rows: Vec<Value> = std::fs::read_to_string(&path).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let press = &rows[0];
        let number = path.file_stem().unwrap().to_string_lossy();
        let origin = press["ns"].as_u64().unwrap() - 2_000_000_000;
        let epoch = Instant::now();
        let time = |ns: u64| epoch + Duration::from_nanos(ns - origin);
        let start = time(press["ns"].as_u64().unwrap());
        let images: Vec<_> = rows.iter().filter(|l| l["kind"] == "look").map(|l| {
            let (mut shots, eye_to_head, believed) = look_inputs(l);
            for (i, shot) in shots.iter_mut().enumerate() {
                shot.markers = serde_json::from_value(l["markers"][i].clone()).unwrap();
            }
            let markers: Option<Vec<[f32; 3]>> = serde_json::from_value(l["markers_room"].clone()).unwrap();
            let known = Known { width: l["known"][0].as_bool().unwrap(), way_up: l["known"][1].as_bool().unwrap() };
            let measured = measure_known(&shots[0], Some(&shots[1]), markers.as_deref(), eye_to_head, l["width_m"].as_f64().unwrap() as f32, believed, known);
            (l, measured.ok())
        }).collect();
        // The independent head polls were not written on these versions. The kept
        // vote is evidence that this exact frame and date passed that test by this
        // turn. It says nothing about an earlier turn or a rejected frame.
        let mut certified = std::collections::HashMap::new();
        let mut observed_turn = start;
        for row in &rows {
            if row["kind"] == "turn" { observed_turn = time(row["ns"].as_u64().unwrap()); }
            if let Some(ns) = row["kept"]["at_ns"].as_u64() {
                if let Some(id) = row["frame_index"].as_u64() {
                    certified.insert(id as u32, (observed_turn, time(ns)));
                }
            }
        }
        // The room script supplies a constant controller and HMD for SF18.
        // This fourth run models historical queries of that fixed input only.
        let fixed_history = press["fixed_test_room_poses"].as_bool() == Some(true);
        let mut modes = vec![(true, false, false), (false, true, false), (true, true, false)];
        if fixed_history { modes.push((true, false, true)); }
        for (actual_window, use_certificates, recover) in modes {
            let mut r = Reposition::default();
            if recover { r.history[0].agreed = HISTORY_TRUSTED_AFTER; r.history[2].agreed = HISTORY_TRUSTED_AFTER; }
            let offset = press["replay_date_offset_s"].as_f64().unwrap() - origin as f64 * 1e-9;
            r.clock = Some((epoch, VecDeque::from([offset])));
            let fill_fixed_rig = |r: &mut Reposition, now, pose_time, row: &Value| {
                if recover {
                    let hands = [0,1].map(|i| m34(&row["hands"][i]));
                    for at in r.missing_moments(pose_time, now) {
                        r.historical_head(at, now, m34(&row["head"]));
                        r.fill(at, hands);
                    }
                }
            };
            for k in press["kept"].as_array().unwrap().iter().filter(|k| k["generation"] == press["generation"]) {
                // The live hand-history sampler is already active before the
                // button. The first marked frame can cover this earlier time.
                let at = time(k["ns"].as_u64().unwrap());
                fill_fixed_rig(&mut r, at, at, k);
                r.turn(at, m34(&k["head"]), [0,1].map(|i| m34(&k["hands"][i])), k["holder"].as_u64().map(|i| i as usize), None, Duration::ZERO);
            }
            r.press(start, m34(&press["copy"]).unwrap(), press["unit"].as_f64().unwrap() as f32, press["holder"].as_u64().map(|i| i as usize), true, false);
            let mut looks = images.iter().peekable();
            let mut votes = Vec::new();
            let mut result = None;
            let mut last = start;
            for turn in rows.iter().filter(|l| l["kind"] == "turn") {
                last = time(turn["ns"].as_u64().unwrap());
                let ahead = Duration::from_secs_f64(turn["prediction_s"].as_f64().unwrap());
                fill_fixed_rig(&mut r, last, last + ahead, turn);
                r.turn(last, m34(&turn["head"]), [0,1].map(|i| m34(&turn["hands"][i])), turn["holder"].as_u64().map(|i| i as usize), None, ahead);
                if recover { r.cover_head_gaps(last, |_| m34(&turn["head"])); }
                r.observe_frame(turn["frame_clock"][1].as_u64().map(|f| f as u32));
                while let Some(&&(l, measured)) = looks.peek() {
                    let done = time(l["ns"].as_u64().unwrap());
                    if done > last { break; }
                    let Some(measured) = measured.filter(|_| l["generation"] == turn["generation"]) else { looks.next(); continue };
                    let read_end = done - Duration::from_secs_f64((l["found_ms"].as_f64().unwrap()+l["solved_ms"].as_f64().unwrap()).max(0.0)*0.001);
                    let began = read_end - Duration::from_secs_f64(l["read_ms"].as_f64().unwrap()*0.001);
                    let m = Measured { frame_time_s: l["frame_time_s"].as_f64(), frame_index: l["frame_index"].as_u64().map(|i| i as u32),
                        generation: r.generation(), exposure: Some((if l["frame_time_s"].is_number() { Eyes::Frame } else { Eyes::Now }, began, read_end)), ..measured };
                    let ready = if actual_window { r.ready_for_poses(&m, last+ahead) } else { shifted(read_end, DRAWN_LATEST_S) <= last+ahead };
                    if !ready { break; }
                    r.lag.clear(); // the supplied clock offset already includes the live learnt lag
                    let mut vote = r.measured(&m);
                    if use_certificates && vote == Err(HEAD_UNCOVERED) {
                        if let Some(&(when, date)) = m.frame_index.and_then(|id| certified.get(&id)) {
                            if last < when { break; }
                            let mut candidate = r.clone();
                            // Only the missing HMD check was certified. Run the new fit,
                            // orientation, grip and subsequent stillness checks as usual.
                            if candidate.measured(&Measured { exposure: None, ..m }).is_ok() {
                                let at = candidate.samples.last().unwrap().at;
                                let delta = at.max(date).duration_since(at.min(date));
                                if delta < Duration::from_millis(2) { r = candidate; vote = Ok(()); }
                            }
                        }
                    }
                    looks.next();
                    if vote.is_ok() { votes.push((last-start).as_millis()); }
                }
                result = r.decide(last);
                if result.is_some() { break; }
            }
            if recover {
                assert!(matches!(result, Some(Outcome::Put { held: Some(1), .. })), "{number} on verified fixed history: {result:?}, votes {votes:?}, {:?}", r.tally);
            }
            let label = if recover { "HISTORY" } else if use_certificates { "WINDOW" } else { "SPARSE" };
            println!("{label} {number} {actual_window} {:?} {:?} {} {result:?}", votes.first(), votes.get(2), (last-start).as_millis());
        }
    }
}
