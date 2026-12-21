use super::*;
use std::sync::Mutex as StdMutex;

/// The recording is one per process: its tests take turns.
static TURNS: StdMutex<()> = StdMutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    TURNS.lock().unwrap_or_else(|e| e.into_inner())
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("orbiters-calcheck-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn finished_now() -> Finished {
    for _ in 0..200 {
        if let Some(f) = take_finished() {
            return f;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the writer never said it ended");
}

/// Privacy: every kind of record, every field set, writes numbers only; the one text is each line's kind. A string field added to a
/// record (a name, an id, a world, a text read or translated) fails here.
#[test]
fn a_recording_holds_numbers_only() {
    fn walk(v: &serde_json::Value, key: &str, line: &str) {
        match v {
            serde_json::Value::String(s) => {
                assert_eq!(key, "k", "text in {key:?} ({s:?}): {line}");
                assert!(["h", "f", "p", "r", "d", "c", "s", "o", "e", "a", "m"].contains(&s.as_str()), "{line}");
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, key, line)),
            serde_json::Value::Object(o) => o.iter().for_each(|(k, x)| walk(x, k, line)),
            _ => {}
        }
    }
    let mut lines = vec![header(1, 2, &Chain { display_hz: 72.0, driver: 3, model: 5, smoothing: 1, resolution_scale: 1.0, vsync_to_photons_ms: 11.0 }), "{\"k\":\"e\",\"t\":1,\"why\":0,\"rec\":1,\"bytes\":1,\"drop\":0,\"cpu_ms\":0.00}".to_string()];
    let mut tally = Tally::default();
    for rec in Rec::examples() {
        tally.see(&rec);
        let mut s = String::new();
        line(&rec, &mut s);
        lines.push(s);
    }
    lines.extend(tally.lines());
    for l in &lines {
        let v: serde_json::Value = serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}"));
        assert!(v.get("k").is_some(), "{l}");
        walk(&v, "", l);
    }
}

#[test]
fn numbers_are_short_and_none_is_null() {
    let mut s = String::new();
    num(&mut s, 1.5, 4);
    s.push(' ');
    num(&mut s, -0.00001, 3);
    s.push(' ');
    num(&mut s, 12.0, 2);
    s.push(' ');
    num(&mut s, f32::NAN, 2);
    assert_eq!(s, "1.5 0 12 null");
    let mut place = String::new();
    line(&Rec::Place { t: 5, element: Element::HandPlayer, index: 0, path: CodePath::Hidden, hidden: Hidden::MenusUp, transform: None, size: 0.0 }, &mut place);
    assert_eq!(place, "{\"k\":\"p\",\"t\":5,\"e\":1,\"n\":0,\"c\":6,\"w\":4,\"m\":null,\"u\":0}");
}

fn frame_rec(i: u32) -> Rec {
    let d = Device { p: [0.1, 1.5, -0.4], q: [0.9, 0.1, 0.3, 0.2], v: [0.3, 0.0, 0.1], w: [1.0, 3.0, 0.2] };
    let s = Sample { offset_s: -0.0139, devices: [Some(d); 3] };
    Rec::Frame(Box::new(Frame { t: 1, index: i, system_time_s: 10.0, presents: 2, hmd: Some(d), horizon_s: 0.03, display_hz: 72.0, predicted: s, samples: [s; 3], ..Default::default() }))
}

/// The file never grows past its bound: the recording ends first, says so, and nothing is pushed after.
#[test]
fn a_recording_is_bounded_in_size() {
    let _t = turn();
    let dir = temp("size");
    let bound = 64 << 10;
    let path = begin_in(&dir, Duration::from_secs(60), bound, Chain { display_hz: 72.0, ..Default::default() }).unwrap();
    assert!(on());
    let mut i = 0;
    while on() && i < 100_000 {
        push(frame_rec(i));
        i += 1;
        if i % 64 == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let _ = tick();
    let f = finished_now();
    assert_eq!(f.why, Ended::Size);
    assert!(!on());
    let size = std::fs::metadata(&path).unwrap().len();
    assert!(size <= bound, "{size} > {bound}");
    assert_eq!(size, f.bytes);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.lines().last().unwrap().starts_with("{\"k\":\"e\""), "it says it ended");
    push(frame_rec(1));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), size, "nothing after the end");
    let _ = std::fs::remove_dir_all(&dir);
}

/// It stops by itself when its time is up, and says where its file is.
#[test]
fn a_recording_stops_by_itself() {
    let _t = turn();
    let dir = temp("time");
    let path = begin_in(&dir, Duration::from_millis(150), MOST_BYTES, Chain { display_hz: 72.0, ..Default::default() }).unwrap();
    push(frame_rec(1));
    assert!(tick().is_some_and(|left| left > 0.0 && left <= 0.15));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(tick(), None);
    assert!(!on());
    let f = finished_now();
    assert_eq!((f.why, f.path.clone()), (Ended::Time, path.clone()));
    assert_eq!(f.records, 1);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), 3, "head, the frame, the end");
    // A second recording begins anew.
    let again = begin_in(&dir, Duration::from_millis(150), MOST_BYTES, Chain { display_hz: 72.0, ..Default::default() }).unwrap();
    assert_ne!(again, path);
    end(Ended::SwitchedOff);
    assert_eq!(finished_now().why, Ended::SwitchedOff);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A counting stand-in for SteamVR.
#[derive(Default)]
struct Counting {
    calls: u32,
    index: u32,
}

impl Source for Counting {
    fn frames(&mut self, out: &mut [orbiters_openvr::compositor::FrameTiming]) -> usize {
        self.calls += 1;
        // The last two frames, as SteamVR keeps a few.
        for (k, t) in out.iter_mut().take(2).enumerate() {
            t.frame_index = self.index.saturating_sub(1 - k as u32);
            t.num_frame_presents = 2;
            t.hmd_pose.pose_is_valid = true;
            t.hmd_pose.device_to_absolute = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
        }
        2
    }
    fn poses(&mut self, _: f32, out: &mut [orbiters_openvr::Pose; orbiters_openvr::MAX_DEVICES]) {
        self.calls += 1;
        out[0].pose_is_valid = true;
        out[0].device_to_absolute = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
    }
    fn hands(&mut self) -> [Option<u32>; 2] {
        self.calls += 1;
        [Some(1), Some(2)]
    }
}

/// Cost: not recording, the sampler asks SteamVR nothing at all; recording, each compositor frame is written once, however many turns
/// see it, with five asks a turn that sees a new one and one a turn that does not.
#[test]
fn the_sampler_costs_nothing_while_off_and_records_each_frame_once() {
    let _t = turn();
    let mut source = Counting { index: 10, ..Default::default() };
    let mut sampler = Sampler::default();
    for _ in 0..100 {
        sampler.turn(&mut source, 0.004, 0.03, 72.0);
        placed(Element::CameraTools, 0, CodePath::DeviceCarry, Hidden::No, None, 0.0);
        refused(Corrector::EyeWindow, Reason::HeadMoved);
    }
    assert_eq!(source.calls, 0, "off: nothing asked");
    assert_eq!(sampler.frames_recorded, 0);
    let dir = temp("sampler");
    let path = begin_in(&dir, Duration::from_secs(60), MOST_BYTES, Chain { display_hz: 72.0, ..Default::default() }).unwrap();
    sampler.turn(&mut source, 0.004, 0.03, 72.0);
    assert_eq!(sampler.frames_recorded, 2, "the frames SteamVR kept, at the first turn");
    let first = source.calls;
    assert_eq!(first, 1 + 1 + 1 + SAMPLE_OFFSETS_S.len() as u32);
    sampler.turn(&mut source, 0.004, 0.03, 72.0);
    assert_eq!(sampler.frames_recorded, 2, "no new frame: nothing written");
    assert_eq!(source.calls, first + 1, "one ask");
    source.index = 11;
    sampler.turn(&mut source, 0.004, 0.03, 72.0);
    assert_eq!(sampler.frames_recorded, 3);
    end(Ended::SwitchedOff);
    let f = finished_now();
    assert_eq!(f.records, 3);
    let text = std::fs::read_to_string(&path).unwrap();
    let indices: Vec<u64> = text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|v| v["k"] == "f").map(|v| v["i"].as_u64().unwrap()).collect();
    assert_eq!(indices, vec![9, 10, 11]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_the_newest_recordings_are_kept_and_nothing_else_is_touched() {
    let dir = temp("prune");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..20u64 {
        std::fs::write(dir.join(format!("{:015}.jsonl", 1_000 + i)), "x").unwrap();
    }
    std::fs::write(dir.join("notes.txt"), "mine").unwrap();
    prune(&dir, MOST_FILES - 1);
    let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left.len(), MOST_FILES);
    assert!(left.contains(&"notes.txt".to_string()));
    assert!(left.contains(&format!("{:015}.jsonl", 1_019)));
    assert!(!left.contains(&format!("{:015}.jsonl", 1_000)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quaternions_go_and_come_back() {
    for q in [[1.0, 0.0, 0.0, 0.0], [0.7071, 0.7071, 0.0, 0.0], [0.5, 0.5, 0.5, 0.5], [0.0, 0.0, 1.0, 0.0], [0.1, -0.7, 0.2, 0.68]] {
        let n = (q.iter().map(|v: &f32| v * v).sum::<f32>()).sqrt();
        let mut q: [f32; 4] = q.map(|v| v / n);
        if q[0] < 0.0 {
            q = q.map(|v| -v);
        }
        let back = quaternion(&matrix_of([0.0; 3], q));
        let same = (q.iter().zip(back).map(|(a, b)| a * b).sum::<f32>()).abs();
        assert!(same > 0.9999, "{q:?} {back:?}");
    }
}

#[test]
fn refusal_words_map_to_closed_reasons() {
    assert_eq!(reason_of("the head moved over the picture's drawing window"), Reason::HeadMoved);
    assert_eq!(reason_of("the holding hand moved"), Reason::HandMoved);
    assert_eq!(reason_of("fewer than three of N4N0's marks"), Reason::TooFewMarks);
    assert_eq!(reason_of("its width does not fit"), Reason::WidthMismatch);
    assert_eq!(reason_of("anything else"), Reason::Other);
}

/// The recorder's cost, on: a recording of 72 frames a second with three placements a turn at 89 turns a second and five looks a
/// second, for 5 s. Run in a release build: `cargo test --release -p orbiters-desktop calcheck::tests::cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn cost() {
    let _t = turn();
    // Off: what every hook costs while nothing records (the overlay's turn calls each once or a few times a turn).
    let m0 = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
    let mut sampler = Sampler::default();
    let mut source = Counting { index: 10, ..Default::default() };
    let calls = 10_000_000u32;
    let off = Instant::now();
    for _ in 0..calls {
        placed(Element::CameraTools, 0, CodePath::DeviceCarry, Hidden::No, Some(std::hint::black_box(m0)), 0.0);
        refused(Corrector::Keeper, Reason::HeadMoved);
        sampler.turn(&mut source, 0.0, 0.03, 72.0);
        std::hint::black_box(tick());
        std::hint::black_box(take_finished());
    }
    let off_ns = off.elapsed().as_nanos() as f64 / calls as f64;
    println!("calibration check off: {off_ns:.2} ns for one turn's hooks (placed, refused, sampler, tick, take_finished), {} SteamVR calls, no thread, no file", source.calls);
    assert_eq!(source.calls, 0);
    let dir = temp("cost");
    let path = begin_in(&dir, Duration::from_secs(60), MOST_BYTES, Chain { display_hz: 72.0, ..Default::default() }).unwrap();
    let seconds = 5.0;
    let began = Instant::now();
    let mut push_ns = 0u128;
    let mut pushes = 0u64;
    let m = Matrix34 { m: [[0.98, -0.1, 0.17, 0.12], [0.1, 0.99, 0.0, 1.35], [-0.17, 0.0, 0.98, -0.42]] };
    let mut turn_no = 0u32;
    while began.elapsed().as_secs_f32() < seconds {
        let t0 = Instant::now();
        if turn_no % 89 < 72 {
            push(frame_rec(turn_no));
            pushes += 1;
        }
        for e in [Element::CameraTools, Element::HandPlayer, Element::Translation] {
            placed(e, 0, CodePath::DeviceCarry, Hidden::No, Some(m), 0.00073);
            pushes += 1;
        }
        if turn_no % 18 == 0 {
            push(Rec::Diff { t: now(), element: Element::CameraTools, measured: diff::Offsets::example() });
            pushes += 1;
        }
        push_ns += t0.elapsed().as_nanos();
        turn_no += 1;
        std::thread::sleep(Duration::from_micros(11_200));
    }
    end(Ended::SwitchedOff);
    let f = finished_now();
    let wall = began.elapsed().as_secs_f32();
    println!(
        "calibration check cost: {pushes} pushes in {wall:.1} s, {:.0} ns a push (overlay thread), writer CPU {:.1} ms ({:.3} % of a core), {:.1} writer wake-ups a second, {:.0} KB/s, {:.2} MB a minute, {} dropped, file {}",
        push_ns as f64 / pushes as f64,
        f.writer_cpu_ms,
        f.writer_cpu_ms / 10.0 / wall,
        f.wakes as f32 / wall,
        f.bytes as f32 / 1024.0 / wall,
        f.bytes as f32 / 1e6 / wall * 60.0,
        f.dropped,
        path.display()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// SteamVR's names become codes: the streaming chains told apart, nothing of the name kept.
#[test]
fn the_chain_is_told_by_codes() {
    assert_eq!(driver_code("lighthouse"), 1);
    assert_eq!(driver_code("oculus"), 2);
    assert_eq!(driver_code("VirtualDesktop"), 3);
    assert_eq!(driver_code("vrlink"), 4);
    assert_eq!(driver_code("Steam Link"), 4);
    assert_eq!(driver_code("ALVR server"), 5);
    assert_eq!(driver_code("holographic"), 6);
    assert_eq!(driver_code("something new"), 0);
    assert_eq!(model_code("Meta Quest Pro"), 5);
    assert_eq!(model_code("Oculus Quest2"), 2);
    assert_eq!(model_code("Meta Quest 3S"), 4);
    assert_eq!(model_code("Meta Quest 3"), 3);
    assert_eq!(model_code("Index"), 10);
    assert_eq!(model_code("Unknown"), 0);
}

/// Owner, 2026-12-19: normal use shows nothing of calibration. Off by default and at every start (a check left on by a quit or a crash is
/// not begun again); while off, no guide card and no work (the sampler asks SteamVR nothing: [`the_sampler_costs_nothing_while_off_and_records_each_frame_once`]);
/// switched on in Settings it records, and when its time is up it ends, the card goes and the switch turns itself off.
#[test]
fn off_by_default_and_at_each_start_nothing_shown_until_switched_on_and_off_again_by_itself() {
    let _t = turn();
    assert!(!orbiters_core::settings::Settings::default().calibration_check, "off by default");
    let mut left_on = orbiters_core::settings::Settings { calibration_check: true, ..Default::default() };
    not_carried_over(&mut left_on);
    assert!(!left_on.calibration_check, "a check left on is not begun again at the next start");
    assert!(!on());
    assert_eq!(guide_elapsed(), None, "off: no card in the headset");
    let dir = temp("default-off");
    let path = begin_in(&dir, Duration::from_millis(150), MOST_BYTES, Chain { display_hz: 72.0, ..Default::default() }).unwrap();
    assert!(guide_elapsed().is_some(), "switched on: the card says which movement to make");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(tick(), None);
    assert!(!on());
    assert_eq!(guide_elapsed(), None, "its time up: the card goes");
    let done = finished_now();
    assert_eq!(done.why, Ended::Time);
    let patch = settings_when_finished(&done);
    assert_eq!(patch["calibration_check"], serde_json::json!(false), "the switch turns itself off");
    assert_eq!(patch["calibration_check_last"], serde_json::json!(path));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The summary at a recording's end (frame-clock2): one line per placing used, each camera look counted under the placing, VRChat's
/// rate band and the hand's speed band of the held turn just before it; looks far from any held turn are left out.
#[test]
fn the_summary_says_each_placing_by_rate_and_speed() {
    let look = |mrad: f32| diff::Offsets { marks: 5, ours: 4, mrad: [Some(mrad); 4], px: [Some([0.0; 2]); 4], depth_m: 0.5, ..Default::default() };
    let held = |t: u64, placement: Placement, fps: f32, v: f32| Rec::Held { t, placement, age_s: Some(0.04), reshown: Some(false), fps: Some(fps), hand_mps: v, ease: 0.0, head_mm: None };
    let diff = |t: u64, mrad: f32| Rec::Diff { t, element: Element::CameraTools, measured: look(mrad) };
    let ms = 1_000_000u64;
    let mut tally = Tally::default();
    // Today's placing at 20 fps, a hand at 0.5 m/s: looks of 10..=100 mm (mrad x 0.5 m).
    for i in 0..10u64 {
        tally.see(&held(i * 200 * ms, Placement::Today, 20.0, 0.5));
        tally.see(&diff(i * 200 * ms + 20 * ms, 20.0 * (i + 1) as f32));
    }
    // Frame clock at 35 fps, a still hand: 2 mm looks.
    for i in 10..15u64 {
        tally.see(&held(i * 200 * ms, Placement::FrameClock, 35.0, 0.1));
        tally.see(&diff(i * 200 * ms + 20 * ms, 4.0));
    }
    // A look long after the last held turn (the camera let go): not counted.
    tally.see(&diff(60_000 * ms, 500.0));
    let lines = tally.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    let today: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!((today["k"].as_str(), today["p"].as_u64(), today["n"].as_u64()), (Some("m"), Some(0), Some(10)));
    assert!((today["p50"].as_f64().unwrap() - 60.0).abs() < 0.01 && (today["p90"].as_f64().unwrap() - 90.0).abs() < 0.01, "{today}");
    assert_eq!(today["by"], serde_json::json!([[0, 1, 10, 60.0, 90.0]]));
    let clock: serde_json::Value = serde_json::from_str(&lines[1]).unwrap();
    assert_eq!((clock["p"].as_u64(), clock["n"].as_u64()), (Some(1), Some(5)));
    assert_eq!(clock["by"], serde_json::json!([[1, 0, 5, 2.0, 2.0]]));
    // The bands' edges.
    assert_eq!([rate_band(Some(24.9)), rate_band(Some(25.0)), rate_band(Some(40.0)), rate_band(Some(40.1)), rate_band(None)], [0, 1, 1, 2, 3]);
    assert_eq!([speed_band(0.29), speed_band(0.3), speed_band(0.7), speed_band(0.71)], [0, 1, 1, 2]);
    // A look with one fiducial is no offset.
    assert_eq!(look_mm(&diff::Offsets { mrad: [Some(1.0), None, None, None], depth_m: 0.5, ..Default::default() }), None);
}
