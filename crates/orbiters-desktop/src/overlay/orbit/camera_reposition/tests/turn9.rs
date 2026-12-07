//! Round 8: turn9's press records (b1207/camera-patterns-7's `logs/flight/<ms>-press-<n>.jsonl`, 26 presses) replayed through this head:
//! every look solved again from its recorded marks, eyes and projection, every VR turn fed as it was dated, the press decided as the app
//! decides it. Between presses the last turn repeats, as the app's own turns went on (a lying panel keeps the way up it was told; a pass is
//! a holder change in the next record). The grips are not recorded, so `gripped` is not replayed.
//! Ignored: it needs the records (`TURN9_FLIGHT`, the flight folder). Each press prints one `REPLAY9` line (scored by cp3-tools/replay9.py).
use super::*;
use serde_json::Value;

fn m34(v: &Value) -> Option<Matrix34> {
    serde_json::from_value(v.clone()).ok().map(|m| Matrix34 { m })
}

fn xy(v: &Value) -> [f32; 2] {
    [v[0].as_f64().unwrap_or(0.0) as f32, v[1].as_f64().unwrap_or(0.0) as f32]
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
        // The turns between the last record and this press, as the last one.
        if let Some((mut ns, l)) = last_turn.take() {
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
                    }
                    if outcome.is_none() {
                        outcome = r.decide(at(ns));
                    }
                }
                Some("look") if started && outcome.is_none() => {
                    let shot = |e: usize| EyeShot {
                        size: xy(&l["whole"][e]),
                        mirror: camera_track::Mirror { from: xy(&l["projection"][e]["from"]), spans: xy(&l["projection"][e]["spans"]) },
                        eye: m34(&l["eyes"][e]).unwrap(),
                        markers: [None; 4],
                        panel: None,
                        marks: std::array::from_fn(|k| l["marks"][e][k].as_array().map(|p| [p[0].as_f64().unwrap() as f32, p[1].as_f64().unwrap() as f32])),
                        frame: l["eye_frames"][e].as_u64().map(|v| v as u32),
                    };
                    let shots = [shot(0), shot(1)];
                    let eye_to_head = [0, 1].map(|e| m34(&l["eye_to_head"][e]).unwrap());
                    let believed = m34(&l["believed"][0]).zip(l["believed"][1].as_f64()).map(|(f, u)| (f, u as f32));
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

/// Round 8 (turn9's press 2): the fifth mark's centre pulled 1.5 px aside in both eyes by something drawn beside it, the four others exact: the
/// four measure the panel and the fifth, still where they put it, tells the way up. Pulled 40 px, it is no mark beside something: nothing.
#[test]
fn one_mark_pulled_aside_leaves_the_other_four_to_measure() {
    let real = with_rot(exp([0.25, 0.35, 0.1]), [0.02, -0.05, -0.45]);
    let known = Known { width: true, way_up: false };
    let mut shots = pair().map(|eye| shot5(eye, real, &[0, 1, 2, 3, 4], false, Some(7)));
    let exact = measure_known(&shots[0], Some(&shots[1]), None, pair(), width_m(U4), Some((real, U4)), known).expect("five exact marks");
    assert!(exact.marker_rms_px < 0.05);
    let pull = |shots: &mut [EyeShot; 2], by: f32| {
        for s in shots.iter_mut() {
            let p = s.marks[ODD_MARK].unwrap();
            s.marks[ODD_MARK] = Some([p[0] + by * 0.6, p[1] + by * 0.8]);
        }
    };
    pull(&mut shots, 1.5);
    let m = measure_known(&shots[0], Some(&shots[1]), None, pair(), width_m(U4), Some((real, U4)), known).expect("the other four");
    assert!(m.odd, "the fifth still tells the way up");
    assert!(m.marker_rms_px < 0.05, "measured without the pulled mark: {} px", m.marker_rms_px);
    assert!(apart_m(&m.frame, &real) < 0.001 && turned_deg(&m.frame, &real) < 0.2);
    pull(&mut shots, 40.0);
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
