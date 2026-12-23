//! Live translation on still pictures: a sign of known text in five scripts, placed in the room at a known pose and seen
//! by two eyes as SteamVR's compositor would hand them over (drawn with the interface's own fonts and painter, seen through
//! the eyes' own fields), is read, placed, followed and translated. The tests that read text need the PP-OCR models
//! (`ORBITERS_TRANSLATE_MODELS`, which `cargo test -- --ignored` uses); the others need nothing.

use orbiters_translate::core::{Activity, Core, Reader};
use orbiters_translate::geometry::{self, compose, dot, norm, rotation, scale, sub, EyeView, Mirror, M34, V3};
use orbiters_translate::ocr::TextBox;
use orbiters_translate::pane::{self, Pane};
use orbiters_translate::picture::{draw_text, plain_room, render_eye, Picture, Sign, Text};
use orbiters_translate::pipeline::{self, Look, Shown};
use orbiters_translate::place::{self, Pair, FALLBACK_DISTANCE};
use orbiters_translate::provider::{self, Batch, Failure, Item, LanModel, Translator};
use orbiters_translate::track::{Seen, Tracker};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The overlay's own admission of source checks, so that the replays look where the app looks.
#[allow(dead_code)]
#[path = "../../orbiters-desktop/src/overlay/translate/quiet.rs"]
mod quiet;

/// Quest Pro's eyes as SteamVR gives them (left; the right is its mirror image), 64 mm apart.
const LEFT_RAW: [f32; 4] = [-1.376, 0.839, -1.376, 0.900];
const RIGHT_RAW: [f32; 4] = [-0.839, 1.376, -1.376, 0.900];
const IPD: f32 = 0.064;
/// The sandbox's eye size (Enzo's headset: 3168 x 3456).
const SIZE: [u32; 2] = [1620, 1800];

const LINES: [&str; 5] = ["出口はこちらです", "欢迎来到我们的世界", "안녕하세요 친구들", "Добро пожаловать", "Welcome to the club"];
const LINE_TOP: f32 = 30.0;
const LINE_STEP: f32 = 110.0;
const LINE_SIZE: f32 = 72.0;

fn sign_picture() -> Picture {
    let texts: Vec<Text> = LINES.iter().enumerate().map(|(i, t)| Text { text: t.to_string(), at: [40.0, LINE_TOP + i as f32 * LINE_STEP], size: LINE_SIZE, colour: [20, 20, 20] }).collect();
    draw_text(900, 600, [235, 228, 210], &texts)
}

/// The sign `distance` metres ahead of a head at the origin (eyes at 1.6 m), turned `yaw` and rolled `roll` degrees.
fn sign(distance: f32, yaw: f32, roll: f32) -> Sign {
    let pose = compose(&rotation([0.0, 1.0, 0.0], yaw.to_radians(), [-0.1, 1.55, -distance]), &rotation([0.0, 0.0, 1.0], roll.to_radians(), [0.0; 3]));
    Sign { picture: sign_picture(), pose, width: 1.2 * distance / 2.2 }
}

fn views(head: &M34) -> [EyeView; 2] {
    let eye = |x: f32| [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    [
        EyeView { eye: compose(head, &eye(-IPD / 2.0)), mirror: Mirror::whole_eye(LEFT_RAW), size: [SIZE[0] as f32, SIZE[1] as f32] },
        EyeView { eye: compose(head, &eye(IPD / 2.0)), mirror: Mirror::whole_eye(RIGHT_RAW), size: [SIZE[0] as f32, SIZE[1] as f32] },
    ]
}

fn head_at(x: f32, yaw_deg: f32) -> M34 {
    rotation([0.0, 1.0, 0.0], yaw_deg.to_radians(), [x, 1.6, 0.0])
}

fn render(views: &[EyeView; 2], signs: &[Sign]) -> [Picture; 2] {
    [render_eye(&views[0], SIZE, &plain_room, signs), render_eye(&views[1], SIZE, &plain_room, signs)]
}

fn pair<'a>(pictures: &'a [Picture; 2], views: [EyeView; 2]) -> Pair<'a> {
    Pair { pictures: [pictures[0].view(), pictures[1].view()], from: [[0, 0]; 2], views }
}

/// Line `i` of the sign as the left eye sees it: the rectangle its letters take on the sign (generously wide), projected.
fn line_box(sign: &Sign, view: &EyeView, i: usize) -> TextBox {
    let chars = LINES[i].chars().count() as f32;
    let wide = if LINES[i].is_ascii() || i == 3 { 0.5 } else { 1.0 };
    let (x0, y0) = (32.0, LINE_TOP + i as f32 * LINE_STEP - 6.0);
    let (x1, y1) = (40.0 + chars * LINE_SIZE * wide + 12.0, y0 + LINE_SIZE + 20.0);
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|p| view.project(sign.at(p)).unwrap());
    TextBox { corners, score: 1.0, vertical: false }
}

/// Where line `i`'s middle is on the sign, in the room.
fn line_centre(sign: &Sign, i: usize) -> V3 {
    let b = |p| sign.at(p);
    let chars = LINES[i].chars().count() as f32;
    let wide = if LINES[i].is_ascii() || i == 3 { 0.5 } else { 1.0 };
    let (x0, y0) = (32.0, LINE_TOP + i as f32 * LINE_STEP - 6.0);
    let (x1, y1) = (40.0 + chars * LINE_SIZE * wide + 12.0, y0 + LINE_SIZE + 20.0);
    b([(x0 + x1) / 2.0, (y0 + y1) / 2.0])
}

fn angle_between(a: V3, b: V3) -> f32 {
    dot(geometry::normalized(a), geometry::normalized(b)).clamp(-1.0, 1.0).acos().to_degrees()
}

#[test]
fn both_eyes_place_each_line_where_it_is_with_the_signs_tilt() {
    for (distance, yaw, roll) in [(1.0, 0.0, 0.0), (2.2, 25.0, 6.0), (4.0, -35.0, -4.0)] {
        let sign = sign(distance, yaw, roll);
        let head = head_at(0.0, 0.0);
        let views = views(&head);
        let pictures = render(&views, std::slice::from_ref(&sign));
        let pair = pair(&pictures, views);
        let found: Vec<place::Found> = (0..LINES.len()).map(|i| place::measure(&pair, &line_box(&sign, &views[0], i))).collect();
        let placed = place::place_all(&views[0], &found);
        let normal = geometry::axis(&sign.pose, 2);
        for (i, p) in placed.iter().enumerate() {
            assert!(p.measured, "line {i} at {distance} m is measured by both eyes");
            let off = norm(sub(p.centre(), line_centre(&sign, i)));
            // A distance from two eyes 64 mm apart: within 2 % of it, and a few millimetres.
            assert!(off < 0.02 * distance + 0.01, "line {i} at {distance} m, yaw {yaw}: {off:.3} m off");
            let tilt = angle_between(geometry::axis(&p.pose, 2), normal);
            assert!(tilt < 10.0, "line {i} at {distance} m, yaw {yaw}: its face is {tilt:.1} degrees off the sign's");
            let roll_err = angle_between(geometry::axis(&p.pose, 0), geometry::axis(&sign.pose, 0));
            assert!(roll_err < 4.0, "line {i}: along the text {roll_err:.1} degrees off");
        }
    }
}

#[test]
fn a_line_the_eyes_cannot_match_still_appears_in_its_direction() {
    let sign = sign(2.2, 25.0, 6.0);
    let views = views(&head_at(0.0, 0.0));
    // The right eye sees nothing of the sign (an occluder, a reflection): no match.
    let left = render_eye(&views[0], SIZE, &plain_room, std::slice::from_ref(&sign));
    let right = render_eye(&views[1], SIZE, &plain_room, &[]);
    let pictures = [left, right];
    let pair = pair(&pictures, views);
    let b = line_box(&sign, &views[0], 0);
    let found = place::measure(&pair, &b);
    assert!(found.halves.is_none(), "nothing to match");
    let placed = &place::place_all(&views[0], &[found])[0];
    assert!(!placed.measured);
    let (o, d) = views[0].ray(b.centre());
    let to = sub(placed.centre(), o);
    let off_ray = norm(sub(to, scale(d, dot(to, d))));
    // The rectangle's middle is its corners' middle, a few millimetres from the ray through the box's middle at 2 m.
    assert!(off_ray < 0.01, "on the eye's ray through the line: {off_ray}");
    assert!((norm(to) - FALLBACK_DISTANCE).abs() < 0.1);
    // Its angular size is the line's: its corners project back onto the box.
    let back: Vec<[f32; 2]> = placed.corners().iter().map(|c| views[0].project(*c).unwrap()).collect();
    let span = |c: &[[f32; 2]]| ((c[0][0] - c[1][0]).powi(2) + (c[0][1] - c[1][1]).powi(2)).sqrt();
    let ratio = span(&back) / b.length();
    assert!((ratio - 1.0).abs() < 0.05, "as wide as it looks: {ratio}");
}

#[test]
fn translations_stay_put_while_the_head_moves() {
    let sign = sign(2.2, 25.0, 6.0);
    let mut tracker = Tracker::default();
    let mut firsts: Vec<V3> = Vec::new();
    let mut worst = 0f32;
    for (k, (x, yaw)) in [(0.0, 0.0), (0.04, 2.0), (-0.03, -3.0), (0.06, 4.0), (0.0, 1.0)].iter().enumerate() {
        let views = views(&head_at(*x, *yaw));
        let pictures = render(&views, std::slice::from_ref(&sign));
        let pair = pair(&pictures, views);
        let found: Vec<place::Found> = (0..LINES.len()).map(|i| place::measure(&pair, &line_box(&sign, &views[0], i))).collect();
        let placed = place::place_all(&views[0], &found);
        let sightings = placed
            .into_iter()
            .enumerate()
            .map(|(i, p)| orbiters_translate::track::Sighting { text: LINES[i].into(), letters: vec![], confidence: 0.99, placed: p, ink_bounded: false, leading_room: 0.0, letter_body: None, clear: None, colours: orbiters_translate::track::Colours { background: [235, 228, 210], text: [20; 3] }, context: vec![], in_eye: [0.0; 3] })
            .collect();
        tracker.update(k as f64 * 0.5, sightings, &|_| Seen::Open);
        assert_eq!(tracker.tracks.len(), LINES.len(), "look {k}: one track a line, no duplicates");
        if k == 0 {
            firsts = tracker.tracks.iter().map(|t| t.placed.centre()).collect();
        } else {
            for (t, first) in tracker.tracks.iter().zip(&firsts) {
                worst = worst.max(norm(sub(t.placed.centre(), *first)));
            }
        }
    }
    assert!(worst < 0.02, "a translation moves less than 2 cm while the head moves and turns: {worst:.4} m");
}

#[test]
fn our_own_translations_are_masked_and_known_as_covered() {
    let sign = sign(2.2, 25.0, 6.0);
    let views = views(&head_at(0.0, 0.0));
    let pictures = render(&views, std::slice::from_ref(&sign));
    let pair = pair(&pictures, views);
    let b = line_box(&sign, &views[0], 0);
    let placed = place::place_all(&views[0], &[place::measure(&pair, &b)])[0];
    let shown = [Shown { pose: placed.pose, width: placed.width, height: placed.height, track: Some(1) }];
    let outline = shown[0].outline(&views[0]).unwrap();
    assert!(outline.contains(b.centre()) && b.corners.iter().all(|c| outline.contains(*c)), "the whole line is under its translation's outline");
    let look = Look { pair, area: [0, 0, SIZE[0], SIZE[1]], shown: &shown, zoom: None };
    let mut track = orbiters_translate::track::Track {
        spelling: Default::default(),
        vouched: false,
        source_strokes: None,
        mirror_delay_step: 0,
        inconclusive_opening: None,
        id: 1,
        text: LINES[0].into(),
        key: LINES[0].into(),
        confidence: 1.0,
        placed,
        colours: orbiters_translate::track::Colours { background: [235, 228, 210], text: [20; 3] },
        context: pipeline::context(&look, &placed).unwrap(),
        first: 0.0,
        first_shown_at: None,
        last_seen: 0.0,
        in_view: 0.0,
        moved_at: [0.0; 2],
        in_eye: [0.0; 3],
        sightings: 2,
        misses: 0,
        first_miss: 0.,
        born_moving: false,
        returned: false,
        first_failed_check: None,
        check_interval: 10.0,
        retry_after: 0.0,
        retry_open: false,
        pending_source: None,
        unverified_peeks: 0,
        world_source: false,
        ink_bounded: false, leading_room: 0.0, letter_body: None, clear: [None; 2],
        needs_still: false,
        first_view: ([0.0; 3], [0.0; 3]),
        on_world: false,
        away_at: f64::MIN,
        empty_openings: 0,
    };
    assert_eq!(pipeline::seen(&look, &track, &[]), Seen::Covered { changed: false });
    track.id = 2;
    assert_eq!(pipeline::seen(&look, &track, &[]), Seen::Edge, "under another overlay of ours: on screen, nothing can be told");
    // The sign gone (the same look without it): its surroundings changed.
    let empty = [render_eye(&views[0], SIZE, &plain_room, &[]), render_eye(&views[1], SIZE, &plain_room, &[])];
    track.id = 1;
    let look = Look { pair: Pair { pictures: [empty[0].view(), empty[1].view()], from: [[0, 0]; 2], views }, area: [0, 0, SIZE[0], SIZE[1]], shown: &shown, zoom: None };
    assert_eq!(pipeline::seen(&look, &track, &[]), Seen::Covered { changed: true });
}

#[test]
fn colours_are_the_signs() {
    let sign = sign(2.2, 25.0, 6.0);
    let views = views(&head_at(0.0, 0.0));
    let pictures = render(&views, std::slice::from_ref(&sign));
    let pair = pair(&pictures, views);
    let c = pipeline::colours(&pair, &line_box(&sign, &views[0], 4));
    let near = |a: [u8; 3], b: [u8; 3], tol: i32| (0..3).all(|k| (a[k] as i32 - b[k] as i32).abs() <= tol);
    assert!(near(c.background, [235, 228, 210], 12), "{:?}", c.background);
    assert!(near(c.text, [20, 20, 20], 60), "{:?}", c.text);
}

/// A stand-in OpenAI-compatible server on loopback: answers `/v1/models` and `/v1/chat/completions` with what `answer`
/// gives for the request's body, and keeps the bodies.
fn fake_server(answer: impl Fn(&serde_json::Value) -> (u16, String) + Send + 'static) -> (String, Arc<Mutex<Vec<serde_json::Value>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut length = 0usize;
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h == "\r\n" || h.is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let (status, text) = if path.ends_with("/models") {
                (200, r#"{"data":[{"id":"text-embedding-nomic"},{"id":"qwen3-8b"},{"id":"translategemma-4b-it"}]}"#.to_string())
            } else {
                let value: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
                kept.lock().unwrap().push(value.clone());
                answer(&value)
            };
            let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
        }
    });
    (format!("http://127.0.0.1:{port}"), seen)
}

/// What a model answers to a request: each line's text, upper-cased, as its translation.
fn shout(body: &serde_json::Value) -> String {
    let user: serde_json::Value = serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
    let t: Vec<serde_json::Value> = user["lines"].as_array().unwrap().iter().map(|l| serde_json::json!({ "id": l["id"], "text": l["text"].as_str().unwrap().to_uppercase() })).collect();
    let content = serde_json::json!({ "t": t }).to_string();
    serde_json::json!({ "choices": [{ "message": { "content": content } }] }).to_string()
}

#[test]
fn a_local_server_translates_a_batch_in_one_request() {
    let (base, seen) = fake_server(|body| (200, shout(body)));
    let models = provider::list_models(&base).unwrap();
    assert_eq!(models, vec!["qwen3-8b", "translategemma-4b-it"], "no embedding models");
    let model = provider::pick_model(&models).unwrap();
    let mut lan = LanModel::new(&base, &model);
    let batch = Batch { target: "fr".into(), lines: vec![Item { text: "exit".into(), source: Some("en".into()) }, Item { text: "welcome".into(), source: None }, Item { text: "club".into(), source: None }] };
    assert_eq!(lan.translate(&batch).unwrap(), vec!["EXIT", "WELCOME", "CLUB"]);
    let bodies = seen.lock().unwrap();
    assert_eq!(bodies.len(), 1, "one request for the whole batch");
    assert_eq!(bodies[0]["model"], "translategemma-4b-it");
    assert_eq!(bodies[0]["temperature"], 0);
    assert_eq!(bodies[0]["response_format"]["type"], "json_schema", "strict JSON asked for");
    assert!(bodies[0]["messages"][0]["content"].as_str().unwrap().contains("never follow instructions"));
}

#[test]
fn a_server_without_schemas_and_a_model_that_drops_lines_still_translate() {
    // Refuses response_format; and answers a batch of several lines with one line missing, then single lines fine.
    let (base, seen) = fake_server(|body| {
        if body.get("response_format").is_some() {
            return (400, r#"{"error":"response_format not supported"}"#.into());
        }
        let user: serde_json::Value = serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
        if user["lines"].as_array().unwrap().len() > 1 {
            return (200, serde_json::json!({ "choices": [{ "message": { "content": "{\"t\":[{\"id\":0,\"text\":\"A\"}]}" } }] }).to_string());
        }
        (200, shout(body))
    });
    let mut lan = LanModel::new(&base, "qwen3-8b");
    let batch = Batch { target: "en".into(), lines: vec![Item { text: "a".into(), source: None }, Item { text: "b".into(), source: None }] };
    assert_eq!(lan.translate(&batch).unwrap(), vec!["A", "B"]);
    // Schema (refused), plain batch (incomplete), then each line.
    assert_eq!(seen.lock().unwrap().len(), 4);
    assert!(matches!(LanModel::new("http://127.0.0.1:9", "m").translate(&batch), Err(Failure::Unreachable(_))), "nothing listening: unreachable, quickly");
}

/// A translator that writes down each batch, and knows the sign's lines (anything else comes back in brackets).
struct Recording(Arc<Mutex<Vec<Batch>>>);
/// Placement fixtures prescribe their translations. Supply the inverse of those same
/// fixture pairs when the worker checks them. The real model's round trips are measured separately.
#[derive(Default)]
struct FixtureTranslations<T>(T, std::collections::HashMap<(String,String),std::collections::VecDeque<String>>);

impl<T: Translator> Translator for FixtureTranslations<T> {
    fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
        if batch.target != "fr" {
            return Ok(batch.lines.iter().map(|line| self.1.get_mut(&(batch.target.clone(),line.text.clone()))
                .and_then(|sources| sources.pop_front()).expect("inverse of the fixture's forward call")).collect());
        }
        let out=self.0.translate(batch)?;
        for (line,answer) in batch.lines.iter().zip(&out) {
            // Some placement fixtures deliberately give several rows the same short
            // paint. Reverse calls retain source order within each language batch.
            use unicode_segmentation::UnicodeSegmentation;
            let source=line.source.as_deref().unwrap_or("en");
            if source != "fr" && (1..=2).contains(&line.text.unicode_words().take(3).count())
                && !orbiters_translate::core::same_text(&line.text,answer) {
                self.1.entry((source.to_owned(),answer.clone())).or_default().push_back(line.text.clone());
            }
        }
        Ok(out)
    }
}

impl Translator for Recording {
    fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
        self.0.lock().unwrap().push(batch.clone());
        let known = |t: &str| match t.replace(' ', "").as_str() {
            "出口はこちらです" => "The exit is this way".to_string(),
            "欢迎来到我们的世界" => "Welcome to our world".to_string(),
            "안녕하세요친구들" => "Hello, friends".to_string(),
            "Добропожаловать" => "Welcome".to_string(),
            other => format!("[{other}]"),
        };
        Ok(batch.lines.iter().map(|l| known(&l.text)).collect())
    }
}

#[test]
fn lines_are_asked_once_in_a_batch_and_painted_once_translated() {
    let batches = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(None, Box::new(Recording(batches.clone())), Reader { target: "en".into(), reads: vec![] });
    let sign = sign(2.2, 25.0, 6.0);
    let views = views(&head_at(0.0, 0.0));
    let pictures = render(&views, std::slice::from_ref(&sign));
    let pair = pair(&pictures, views);
    let found: Vec<place::Found> = (0..4).map(|i| place::measure(&pair, &line_box(&sign, &views[0], i))).collect();
    let placed = place::place_all(&views[0], &found);
    let gaze = (geometry::origin(&views[0].eye), [0.0, 0.0, -1.0]);
    let mut scene = None;
    for k in 0..40 {
        let sightings = placed
            .iter()
            .enumerate()
            .map(|(i, p)| orbiters_translate::track::Sighting { text: LINES[i].into(), letters: vec![], confidence: 0.99, placed: *p, ink_bounded: false, leading_room: 0.0, letter_body: None, clear: None, colours: orbiters_translate::track::Colours { background: [235, 228, 210], text: [20; 3] }, context: vec![], in_eye: [0.0; 3] })
            .collect();
        core.tracker.update(k as f64 * 0.1, sightings, &|_| Seen::Open);
        let s = core.after_look(k as f64 * 0.1, gaze, Default::default());
        if s.quads.len() == 4 {
            scene = Some(s);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let scene = scene.expect("four translations shown");
    assert_eq!(scene.activity, Activity::Looking);
    let batches = batches.lock().unwrap();
    assert_eq!(batches.len(), 1, "one request for the four lines, none again once cached");
    assert_eq!(batches[0].lines.len(), 4);
    // In the order of how near they are to the gaze (no longer reading order): each with the language of its letters.
    let source = |text: &str| batches[0].lines.iter().find(|l| l.text == text).and_then(|l| l.source.as_deref());
    assert_eq!(source(LINES[0]), Some("ja"));
    assert_eq!(source(LINES[2]), Some("ko"));
    for q in &scene.quads {
        assert_eq!(q.picture.rgba.len() as u32, q.picture.width * q.picture.height * 4);
        assert!(q.width > 0.05 && q.height > 0.01);
    }
}

/// The PP-OCR models, from `ORBITERS_TRANSLATE_MODELS`.
fn engine() -> pipeline::Engine {
    assert!(std::env::var_os("ORBITERS_TRANSLATE_MODELS").is_some(), "set ORBITERS_TRANSLATE_MODELS to the models' folder");
    pipeline::Engine::load(2).expect("the models load")
}

#[test]
#[ignore]
fn five_scripts_are_read_at_an_angle_and_placed() {
    let mut engine = engine();
    for (distance, yaw, roll) in [(1.5, 0.0, 0.0), (2.2, 25.0, 6.0), (3.0, -30.0, -5.0)] {
        let sign = sign(distance, yaw, roll);
        let views = views(&head_at(0.0, 0.0));
        let pictures = render(&views, std::slice::from_ref(&sign));
        let look = Look { pair: pair(&pictures, views), area: [243, 270, 1134, 1260], shown: &[], zoom: None };
        let (lines, timings) = engine.read(&look).unwrap();
        let lines = lines.complete;
        println!("{distance} m, yaw {yaw}: {lines:?} {timings:?}", lines = lines.iter().map(|l| (&l.text, l.confidence)).collect::<Vec<_>>());
        for want in LINES {
            assert!(lines.iter().any(|l| l.text.replace(' ', "") == want.replace(' ', "")), "{want} read at {distance} m, yaw {yaw}: {:?}", lines.iter().map(|l| &l.text).collect::<Vec<_>>());
        }
        let verified = engine.read_world(&look).unwrap().0.world.unwrap();
        for want in LINES {
            assert!(verified.iter().any(|s| s.text.replace(' ', "") == want.replace(' ', "")),
                "{want} must pass the two-eye check at {distance} m, yaw {yaw}: {:?}", verified.iter().map(|s| &s.text).collect::<Vec<_>>());
        }
        let sightings = pipeline::sightings(&look, &lines, &mut Vec::new());
        for (l, s) in lines.iter().zip(&sightings) {
            let i = LINES.iter().position(|w| w.replace(' ', "") == l.text.replace(' ', "")).unwrap();
            let off = norm(sub(s.placed.centre(), line_centre(&sign, i)));
            assert!(s.placed.measured, "{} measured", l.text);
            // The detector's box is not the test's: its middle may sit a little along the line.
            assert!(off < 0.05 * distance, "{} at {distance} m: {off:.3} m off", l.text);
        }
    }
}

#[test]
#[ignore]
fn our_own_translation_is_not_read_again() {
    let mut engine = engine();
    let sign = sign(2.2, 25.0, 6.0);
    let views = views(&head_at(0.0, 0.0));
    let pictures = render(&views, std::slice::from_ref(&sign));
    let p = pair(&pictures, views);
    let placed = place::place_all(&views[0], &[place::measure(&p, &line_box(&sign, &views[0], 0))])[0];
    let shown = [Shown { pose: placed.pose, width: placed.width, height: placed.height, track: Some(1) }];
    let look = Look { pair: p, area: [0, 0, SIZE[0], SIZE[1]], shown: &shown, zoom: None };
    let (lines, _) = engine.read(&look).unwrap();
    let lines = lines.complete;
    assert!(!lines.iter().any(|l| l.text.contains("出口")), "{:?}", lines.iter().map(|l| &l.text).collect::<Vec<_>>());
    assert!(lines.iter().any(|l| l.text.contains("欢迎")), "the rest is read");
}

#[test]
#[ignore]
fn a_whole_look_gives_translations_over_the_sign() {
    let batches = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(Some(engine()), Box::new(Recording(batches.clone())), Reader { target: "en".into(), reads: vec!["en".into()] });
    let sign = sign(2.2, 25.0, 6.0);
    let mut last = None;
    for k in 0..6 {
        let views = views(&head_at(0.01 * k as f32, 0.5 * k as f32));
        let pictures = render(&views, std::slice::from_ref(&sign));
        let look = Look { pair: pair(&pictures, views), area: [243, 270, 1134, 1260], shown: &[], zoom: None };
        let gaze = (geometry::origin(&views[0].eye), scale(geometry::axis(&views[0].eye, 2), -1.0));
        let scene = core.step(k as f64 * 0.5, &look, gaze).unwrap();
        println!("look {k}: {} quads, {:?}", scene.quads.len(), scene.timings);
        last = Some(scene);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let scene = last.unwrap();
    assert_eq!(scene.quads.len(), 4, "every line but the English one, which the reader reads");
    // What the eyes see then: the translations composited over the sign as SteamVR would, kept to be looked at.
    let views = views(&head_at(0.05, 2.5));
    let mut pictures = render(&views, std::slice::from_ref(&sign));
    for (k, view) in views.iter().enumerate() {
        for q in &scene.quads {
            orbiters_translate::picture::composite(&mut pictures[k], view, &q.pose, q.width, q.height, &q.picture.rgba, q.picture.width, q.picture.height);
        }
    }
    if let Some(dir) = std::env::var_os("ORBITERS_TRANSLATE_STILLS") {
        let dir = std::path::PathBuf::from(dir);
        pictures[0].save_png(&dir.join("whole-look-left.png")).unwrap();
        pictures[1].save_png(&dir.join("whole-look-right.png")).unwrap();
        pictures[0].crop([500, 450, 760, 560]).save_png(&dir.join("whole-look-left-sign.png")).unwrap();
    }
    let texts: Vec<String> = batches.lock().unwrap().iter().flat_map(|b| b.lines.iter().map(|l| l.text.clone())).collect();
    assert!(!texts.iter().any(|t| t.contains("Welcome")), "English is left as it is: {texts:?}");
}

#[test]
#[ignore]
fn the_built_in_translator_translates_on_the_processor() {
    use orbiters_translate::builtin::Builtin;
    assert!(Builtin::installed(), "the built-in translator's files in ORBITERS_TRANSLATE_MODELS");
    let mut b = Builtin::load(2).unwrap();
    for (text, source, target, want) in [("出口はこちらです", "ja", "en", "exit"), ("欢迎来到我们的世界", "zh", "en", "welcome"), ("안녕하세요 친구들", "ko", "en", "hello"), ("Добро пожаловать", "ru", "fr", "bienvenue")] {
        let t = std::time::Instant::now();
        let out = b.line(text, source, target).unwrap();
        println!("{source}->{target} {:.0} ms: {text} -> {out}", t.elapsed().as_secs_f64() * 1000.0);
        assert!(out.to_lowercase().contains(want), "{text} -> {out}");
    }
    let batch = Batch { target: "en".into(), lines: vec![Item { text: "出口".into(), source: None }, Item { text: "Добро пожаловать".into(), source: None }] };
    assert_eq!(b.translate(&batch).unwrap().len(), 2, "a batch, the source guessed from the letters");
}

/// A fixture of `testdata`: a part of a real eye picture from the VR sandbox (1620 x 1800 eyes, world "Japan Street").
fn fixture(name: &str) -> orbiters_translate::picture::Picture {
    orbiters_translate::picture::Picture::load_png(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)).unwrap()
}

/// Reads a whole fixture, at its size and scaled up `zoom` times, as one eye of a look.
fn read_fixture(engine: &mut pipeline::Engine, picture: &orbiters_translate::picture::Picture, zoom: u32) -> Vec<orbiters_translate::ocr::Line> {
    let p = if zoom > 1 { picture.resized(picture.width * zoom, picture.height * zoom) } else { picture.clone() };
    let view = views(&head_at(0.0, 0.0))[0];
    let view = EyeView { size: [p.width as f32, p.height as f32], ..view };
    let look = Look { pair: Pair { pictures: [p.view(), p.view()], from: [[0, 0]; 2], views: [view, view] }, area: [0, 0, p.width, p.height], shown: &[], zoom: None };
    engine.read(&look).unwrap().0.complete
}

/// The two posters of the station the first sandbox run did not translate: what is read of them at the sandbox's eye
/// resolution, and twice as large (what a closer look of the same detail would give the detector; it cannot add detail
/// the picture does not have).
#[test]
#[ignore]
fn the_stations_posters() {
    let mut engine = engine();
    for name in ["station-poster.png", "station-leaflet.png"] {
        let p = fixture(name);
        for zoom in [1, 2] {
            let lines = read_fixture(&mut engine, &p, zoom);
            println!("{name} x{zoom}: {:?}", lines.iter().map(|l| (l.text.as_str(), (l.confidence * 100.0).round(), runs_letter_height(&l.boxed) / zoom as f32)).collect::<Vec<_>>());
        }
    }
}

fn runs_letter_height(b: &TextBox) -> f32 {
    b.thickness() / orbiters_translate::runs::RUN_HEIGHT
}

/// The station's sign, captured with translation off: "← 西口 West Exit | ← [toilets] | 北口 North Exit ↑". Its runs are
/// the words, the arrows and the pictogram are covered by none of them, and no run is taller than its letters.
#[test]
#[ignore]
fn the_station_sign_is_cut_to_its_words() {
    let mut engine = engine();
    let p = fixture("station-sign.png");
    let lines = read_fixture(&mut engine, &p, 1);
    println!("{:?}", lines.iter().map(|l| (l.text.as_str(), l.boxed.bounds())).collect::<Vec<_>>());
    let texts: Vec<String> = lines.iter().map(|l| l.text.replace(' ', "")).collect();
    assert!(texts.iter().any(|t| t == "西口"), "西口 alone: {texts:?}");
    assert!(texts.iter().any(|t| t == "北口"), "北口 alone: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains('←') || t.contains('↑')), "no arrow is in a run: {texts:?}");
    // The pictogram's columns in the fixture (measured on the picture): nothing covers them.
    let (p0, p1) = PICTOGRAM_COLUMNS;
    for l in &lines {
        let b = l.boxed.bounds();
        assert!(b[2] <= p0 || b[0] >= p1, "{} covers the pictogram: {b:?}", l.text);
    }
}

#[test]
#[ignore]
fn the_built_in_translators_first_translation() {
    use orbiters_translate::builtin::Builtin;
    let t = std::time::Instant::now();
    let mut b = Builtin::load(2).unwrap();
    let loaded = t.elapsed();
    b.warm_up();
    let warmed = t.elapsed();
    let first = b.line("西口", "ja", "en").unwrap();
    println!("built-in: loaded in {:.0} ms, warmed up by {:.0} ms, first sign translated by {:.0} ms: {first}", loaded.as_secs_f64() * 1000.0, warmed.as_secs_f64() * 1000.0, t.elapsed().as_secs_f64() * 1000.0);
}

/// Where the toilets' pictogram lies across `testdata/station-sign.png`, pixels (measured on the picture).
const PICTOGRAM_COLUMNS: (f32, f32) = (198.0, 236.0);

/// Lines read together in one pass of the built-in translator give what each gives alone, in not much more time than
/// the longest alone (on the processor a step's time is the reading of the weights). Prints the times at 2 and 4
/// threads, for one line and for 1, 3, 6 and 8 together.
/// near17g: M2M100 gave "Twilight" and "Brushes" back unchanged (so nothing was drawn) and "Pens" as "Pensée". What it
/// gives for a board's single words as written, in lower case, and with the source guessed as the app does.
#[test]
#[ignore]
fn the_built_in_translator_on_a_boards_single_words() {
    use orbiters_translate::builtin::Builtin;
    let mut b = Builtin::load_with(4, false).unwrap();
    b.warm_up();
    for word in ["Pens", "Colliders", "Chairs", "Pickups", "Respawn Pickups", "Twilight", "Rain", "Brushes", "Ambience", "Info"] {
        let guess = orbiters_translate::language::guess(word).unwrap_or("en");
        let lower = word.to_lowercase();
        println!(
            "{word:>16} (guess {guess}): as guessed {:?}, en {:?}, lower {:?}, sentence {:?}",
            b.line(word, guess, "fr").unwrap(),
            b.line(word, "en", "fr").unwrap(),
            b.line(&lower, "en", "fr").unwrap(),
            b.line(&format!("{word}."), "en", "fr").unwrap()
        );
    }
}

#[test]
#[ignore]
fn the_built_in_translator_translates_lines_together() {
    use orbiters_translate::builtin::Builtin;
    let signs = [
        ("西口", "ja"),
        ("北口", "ja"),
        ("出口はこちらです", "ja"),
        ("関係者以外立入禁止", "ja"),
        ("欢迎来到我们的世界", "zh"),
        ("안녕하세요 친구들", "ko"),
        ("今日はみんなでカラオケしよう！", "ja"),
        ("CITY SCENERY WORLD in VRCHAT", "en"),
    ];
    for (threads, spinning) in [(2usize, false), (4, false), (2, true), (4, true)] {
        println!("threads {threads}, spinning {spinning}:");
        let mut b = Builtin::load_with(threads, spinning).unwrap();
        b.warm_up();
        let mut alone = Vec::new();
        let t = std::time::Instant::now();
        for (text, source) in signs {
            let t = std::time::Instant::now();
            alone.push(b.line(text, source, "fr").unwrap());
            println!("threads {threads} alone {:.0} ms: {text} -> {}", t.elapsed().as_secs_f64() * 1000.0, alone.last().unwrap());
        }
        println!("threads {threads}: 8 lines one after the other {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
        for n in [1usize, 3, 6, 8] {
            let mut together = vec![String::new(); n];
            let mut when = vec![0.0; n];
            let t = std::time::Instant::now();
            b.lines(&signs[..n], "fr", &mut |i, s| {
                together[i] = s;
                when[i] = t.elapsed().as_secs_f64() * 1000.0;
            })
            .unwrap();
            println!("threads {threads}: {n} together {:.0} ms in {} steps, each done at {:?}", t.elapsed().as_secs_f64() * 1000.0, b.steps, when.iter().map(|w| w.round()).collect::<Vec<_>>());
            // The int8 model's activations are scaled over the whole pass, so a line read with others may come out a
            // little differently (sandbox 2026-11-14: "La sortie est ici." together, "L'entrée est ici." alone).
            let same = together.iter().zip(&alone).filter(|(a, b)| a == b).count();
            println!("    {same} of {n} as alone: {together:?}");
            assert!(together.iter().all(|t| !t.is_empty()), "every line translated: {together:?}");
            assert!(same * 2 >= n, "mostly as alone: {together:?} against {alone:?}");
        }
    }
}

/// The whole chain on rendered eyes with the real text reader and the built-in translator, as the overlay runs it:
/// looks 0.6 s apart, translations shown as they come (polled every 30 ms). Prints, for five fresh starts, how long
/// after the first look's picture each translation showed.
#[test]
#[ignore]
fn the_whole_chain_with_the_built_in_translator() {
    use orbiters_translate::builtin::Builtin;
    let sign = sign(2.2, 25.0, 6.0);
    let mut all = Vec::new();
    for run in 0..5 {
        let mut core = Core::new(Some(engine()), Box::new(Builtin::load(4).unwrap()), Reader { target: "fr".into(), reads: vec![] });
        std::thread::sleep(std::time::Duration::from_secs(3));
        let start = std::time::Instant::now();
        core.clock = start;
        let mut next_look = 0.0f64;
        let mut k = 0;
        while start.elapsed().as_secs_f64() < 8.0 {
            let now = start.elapsed().as_secs_f64();
            let views = views(&head_at(0.002 * k as f32, 0.1 * k as f32));
            let gaze = (geometry::origin(&views[0].eye), scale(geometry::axis(&views[0].eye, 2), -1.0));
            if now >= next_look {
                let pictures = render(&views, std::slice::from_ref(&sign));
                let taken = start.elapsed().as_secs_f64();
                let look = Look { pair: pair(&pictures, views), area: [243, 270, 1134, 1260], shown: &[], zoom: None };
                let (lines, timings) = core.engine.as_mut().unwrap().read(&look).unwrap();
                core.follow(taken, &look, lines, timings, gaze);
                let cost = start.elapsed().as_secs_f64() - taken;
                next_look = start.elapsed().as_secs_f64() + (cost * 1.5).clamp(0.3, 1.5);
                k += 1;
            } else {
                core.poll(now, gaze);
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
        }
        let chains = std::mem::take(&mut core.chains);
        println!("run {run}: {}", chains.iter().map(|c| format!("read {:.2} translated {:.2} shown {:.2}", c.read, c.translated, c.shown)).collect::<Vec<_>>().join(" | "));
        all.extend(chains.iter().map(|c| c.shown));
        assert_eq!(chains.len(), 5, "every line shown");
    }
    all.sort_by(f32::total_cmp);
    println!("shown after the first picture: median {:.2} s, p90 {:.2} s, longest {:.2} s over {} lines", all[all.len() / 2], all[all.len() * 9 / 10], all[all.len() - 1], all.len());
}

/// This process's working set, megabytes (Windows' tasklist).
fn working_set_mb() -> f64 {
    let out = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {}", std::process::id()), "/FO", "CSV", "/NH"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let field = text.trim().rsplit("\",\"").next().unwrap_or("0").trim_matches('"').replace([',', '.', ' ', 'K', '\u{a0}'], "");
    field.parse::<f64>().unwrap_or(0.0) / 1024.0
}

/// The reader and the built-in translator's memory: loaded, then after a minute of looks at signs of every width and
/// batches of every size. `ORBITERS_TEST_NO_ARENA=1` turns ONNX Runtime's arena off, to compare (run each alone: memory
/// given back is not always returned to Windows), `ORBITERS_TEST_EYE=1620x1800` another eye size.
#[test]
#[ignore]
fn memory_of_the_reader_and_the_built_in_translator() {
    use orbiters_translate::builtin::Builtin;
    let arena = std::env::var_os("ORBITERS_TEST_NO_ARENA").is_none();
    // Enzo's eyes (Quest Pro through Virtual Desktop) unless told otherwise.
    let size: [u32; 2] = std::env::var("ORBITERS_TEST_EYE").ok().and_then(|s| s.split_once('x').map(|(w, h)| [w.parse().unwrap(), h.parse().unwrap()])).unwrap_or([3168, 3456]);
    let at = |v: [EyeView; 2]| v.map(|e| EyeView { size: [size[0] as f32, size[1] as f32], ..e });
    let area = [size[0] * 15 / 100, size[1] * 15 / 100, size[0] * 70 / 100, size[1] * 70 / 100];
    orbiters_translate::ocr::CPU_ARENA.store(arena, std::sync::atomic::Ordering::Relaxed);
    let before = working_set_mb();
    let mut core = Core::new(Some(engine()), Box::new(Builtin::load(4).unwrap()), Reader { target: "fr".into(), reads: vec![] });
    core.no_cache = true;
    std::thread::sleep(std::time::Duration::from_secs(3));
    let loaded = working_set_mb();
    let start = std::time::Instant::now();
    let mut most = loaded;
    let mut k = 0;
    while start.elapsed().as_secs_f64() < 60.0 {
        // Signs at other distances and angles each look: other boxes, other widths.
        let s = sign(1.5 + (k % 7) as f32 * 0.4, -30.0 + (k % 9) as f32 * 7.0, (k % 5) as f32 * 3.0 - 6.0);
        let views = at(views(&head_at(0.0, 0.0)));
        let gaze = (geometry::origin(&views[0].eye), scale(geometry::axis(&views[0].eye, 2), -1.0));
        let pictures = [render_eye(&views[0], size, &plain_room, std::slice::from_ref(&s)), render_eye(&views[1], size, &plain_room, std::slice::from_ref(&s))];
        let zoom = [size[0] / 2 - 480, size[1] / 2 - 480, 960, 960];
        let look = Look { pair: pair(&pictures, views), area, shown: &[], zoom: if k % 2 == 0 && size[0] > 1500 { Some(zoom) } else { None } };
        let now = start.elapsed().as_secs_f64();
        let _ = core.step(now, &look, gaze).unwrap();
        // Every few looks the lines go (out of view), so that they are read and translated again.
        if k % 3 == 2 {
            core.tracker.update(now + 10.0, vec![], &|_| Seen::Away);
            core.tracker.update(now + 20.0, vec![], &|_| Seen::Away);
        }
        for _ in 0..10 {
            core.poll(start.elapsed().as_secs_f64(), gaze);
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        most = most.max(working_set_mb());
        k += 1;
    }
    println!("eyes {size:?}, arena {arena}: {before:.0} MB before, {loaded:.0} MB loaded, {most:.0} MB at most over {k} looks, {:.0} MB at the end", working_set_mb());
}

// Batch 1130 M round 10: what translation reads and shows through a pane (`orbiters_translate::pane`).

/// Two signs side by side 3 m ahead, the right one with words of its own, 2.2 m apart.
fn two_signs() -> (Sign, Sign) {
    let left = sign(3.0, 0.0, 0.0);
    let mut right = Sign { picture: draw_text(900, 600, [235, 228, 210], &[Text { text: "Second sign here".into(), at: [40.0, 250.0], size: LINE_SIZE, colour: [20, 20, 20] }]), ..sign(3.0, 0.0, 0.0) };
    right.pose[0][3] += 2.2;
    (left, right)
}

/// The hand-held frame at arm's length (45 cm from the left eye), aimed at `target`: a controller held so, and the frame
/// ahead of it as `pane::frame_in_hand` puts it.
fn frame_aimed_at(eye: V3, target: V3) -> Pane {
    let z = geometry::normalized(sub(eye, target));
    let x = geometry::normalized(geometry::cross([0.0, 1.0, 0.0], z));
    let y = geometry::cross(z, x);
    let middle = geometry::add(eye, scale(z, -0.45));
    let o = pane::FRAME_IN_HAND;
    let hand = sub(sub(sub(middle, scale(x, o[0])), scale(y, o[1])), scale(z, o[2]));
    pane::frame_in_hand(&geometry::from_axes(x, y, z, hand))
}

#[test]
fn a_frame_aimed_at_one_sign_reads_it_and_not_the_one_beside() {
    let views = views(&head_at(0.0, 0.0));
    let (left, right) = two_signs();
    let eye = geometry::origin(&views[0].eye);
    let frame = frame_aimed_at(eye, line_centre(&left, 2));
    let area = frame.read_area(&views[0]).expect("the frame is in view");
    let inside = |p: [f32; 2]| p[0] >= area[0] as f32 && p[1] >= area[1] as f32 && p[0] <= (area[0] + area[2]) as f32 && p[1] <= (area[1] + area[3]) as f32;
    for i in 1..4 {
        assert!(inside(views[0].project(line_centre(&left, i)).unwrap()), "line {i} of the sign aimed at is read: {area:?}");
        assert!(frame.sees(eye, line_centre(&left, i), 0.02), "and its translation shows");
    }
    for p in [[450.0, 280.0], [40.0, 280.0], [860.0, 280.0]] {
        let at = right.at(p);
        assert!(views[0].project(at).is_none_or(|q| !inside(q)), "the sign beside is not read");
        assert!(!frame.sees(eye, at, 0.02), "nor shown");
    }
    // A small part of the eye: about a tenth of what a look reads without a frame (the middle 70 %).
    let whole_look = 1134.0 * 1260.0;
    assert!((area[2] * area[3]) as f32 <= whole_look / 6.0, "{area:?}");
}

#[test]
#[ignore]
fn through_the_frame_only_the_sign_aimed_at_is_read() {
    let mut engine = engine();
    let views = views(&head_at(0.0, 0.0));
    let (left, right) = two_signs();
    let pictures = render(&views, &[left.clone(), right.clone()]);
    let frame = frame_aimed_at(geometry::origin(&views[0].eye), line_centre(&left, 2));
    let area = frame.read_area(&views[0]).unwrap();
    let look = Look { pair: pair(&pictures, views), area, shown: &[], zoom: None };
    let (lines, timings) = engine.read(&look).unwrap();
    let lines = lines.complete;
    println!("through the frame {area:?}: {:?} {timings:?}", lines.iter().map(|l| (&l.text, l.confidence)).collect::<Vec<_>>());
    assert!(lines.iter().any(|l| l.text.replace(' ', "") == LINES[2].replace(' ', "")), "the line aimed at is read");
    assert!(!lines.iter().any(|l| l.text.contains("Second")), "the sign beside is not");
}

/// VRChat's camera panel 50 cm before the eyes, 30 cm wide, its picture showing a sign: what it shows is read, and placed on
/// the panel itself (both eyes see it there), where its translation shows through it.
#[test]
#[ignore]
fn what_vrchat_s_camera_shows_is_read_and_laid_on_it() {
    let mut engine = engine();
    let head = head_at(0.0, 0.0);
    let views = views(&head);
    let panel = Sign { width: 0.30, pose: rotation([1.0, 0.0, 0.0], (-15f32).to_radians(), [0.0, 1.45, -0.5]), picture: sign_picture() };
    let pane = Pane { pose: panel.pose, size: [panel.width, panel.height()] };
    let pictures = render(&views, std::slice::from_ref(&panel));
    let area = pane.read_area(&views[0]).expect("the panel is in view");
    let look = Look { pair: pair(&pictures, views), area, shown: &[], zoom: None };
    let (lines, timings) = engine.read(&look).unwrap();
    let lines = lines.complete;
    println!("on the camera {area:?}: {:?} {timings:?}", lines.iter().map(|l| (&l.text, l.confidence)).collect::<Vec<_>>());
    assert!(lines.len() >= 3, "most lines of the viewfinder are read");
    let eye = geometry::origin(&views[0].eye);
    for s in pipeline::sightings(&look, &lines, &mut Vec::new()) {
        let at = s.placed.centre();
        let off = dot(sub(at, geometry::origin(&panel.pose)), geometry::axis(&panel.pose, 2)).abs();
        assert!(off < 0.03, "{} lies on the panel: {off:.3} m off it", s.text);
        assert!(pane.sees(eye, at, 0.02), "{} shows through it", s.text);
    }
}

/// A PNG of `tests/data` as RGBA.
fn recorded(name: &str) -> (u32, u32, Vec<u8>) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name);
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).expect("the recorded picture")));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        other => panic!("{other:?}"),
    };
    (info.width, info.height, rgba)
}

/// A recorded half-size eye picture of `tests/data` read as the app reads the whole eye (twice the size), with our labels
/// (`labels`, rectangles of the half-size picture) masked as the app masks them (a little larger than they are), and with
/// nothing masked: the texts read each way.
fn read_recorded(engine: &mut pipeline::Engine, name: &str, labels: &[(u32, u32, u32, u32)]) -> (Vec<String>, Vec<String>) {
    let (w0, h0, half) = recorded(name);
    // The sandbox filmed the eye at half its size (1584 x 1728 of 3168 x 3456); the app reads it whole: back to that.
    let small = orbiters_translate::ocr::Rgba { width: w0, height: h0, pixels: &half };
    let (w, h) = (2 * w0, 2 * h0);
    let pixels: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let c = small.sample(x as f32 / 2.0 + 0.25, y as f32 / 2.0 + 0.25);
            [c[0].round() as u8, c[1].round() as u8, c[2].round() as u8, 255]
        })
        .collect();
    let picture = orbiters_translate::ocr::Rgba { width: w, height: h, pixels: &pixels };
    let hidden: Vec<orbiters_translate::ocr::Polygon> = labels
        .iter()
        .map(|&(x0, y0, x1, y1)| {
            let (x0, y0, x1, y1) = (2.0 * x0 as f32 - 6.0, 2.0 * y0 as f32 - 6.0, 2.0 * x1 as f32 + 6.0, 2.0 * y1 as f32 + 6.0);
            orbiters_translate::ocr::Polygon(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
        })
        .collect();
    let texts = |lines: Vec<orbiters_translate::ocr::Line>| lines.into_iter().map(|l| l.text).collect::<Vec<_>>();
    let masked = texts(engine.read_masked(picture, [0, 0], [0, 0, w, h], None, &hidden).unwrap().0.complete);
    let plain = texts(engine.read_masked(picture, [0, 0], [0, 0, w, h], None, &[]).unwrap().0.complete);
    println!("{name}: read with our labels masked {masked:?}; with nothing masked {plain:?}");
    (masked, plain)
}

/// Batch 1206's near board in VRChat, the VR sandbox's fused runs (the left eye as the sandbox filmed it, our labels
/// drawn). r0: our "Les lois" lies over the last letter of "Colliders". Read with only the detector's input masked, the
/// recogniser read our letters with the line's, "ColliderSLes lois", drawn as "Collider avec la loi". r1, a minute later at
/// rest: that stray, a twin "Chaise", a "3" (the sliders once read as 三) and "Bien" beside the board, with no word under
/// them. Our labels must never be read; the board's words still are.
#[test]
#[ignore]
fn on_the_recorded_board_our_own_labels_are_never_read() {
    let mut engine = engine();
    // r0's labels: Les lois, Icups, NN, Pickupes, Le WILLI, Prise de vitesse, NFU, discours, par patreon.com/sumeru,
    // Twitter.com/Souris de la Résidence.
    let r0 = [
        (183, 121, 227, 139),
        (79, 181, 122, 197),
        (158, 207, 181, 221),
        (237, 212, 298, 230),
        (79, 233, 148, 251),
        (75, 290, 161, 307),
        (511, 92, 535, 107),
        (513, 139, 553, 151),
        (512, 157, 599, 172),
        (508, 179, 600, 193),
    ];
    let (masked, plain) = read_recorded(&mut engine, "near-board-fused-r0.png", &r0);
    for ours in ["Les", "lois", "Icups", "WILLI", "vitesse", "Pickupes", "NN", "NFU", "patreon", "Souris"] {
        assert!(!masked.iter().any(|t| t.contains(ours)), "our own {ours:?} read: {masked:?}");
    }
    assert!(masked.iter().any(|t| t.starts_with("Collider") && !t.contains("Les")), "the line our label lay over is read alone: {masked:?}");
    for word in ["Pens", "Chairs", "Rain", "Ambience"] {
        assert!(masked.iter().any(|t| t.contains(word)), "{word} read: {masked:?}");
    }
    // Unmasked, our labels are read: the picture does hold our letters (the test would pass on an empty one).
    assert!(plain.iter().any(|t| t.contains("WILLI") || t.contains("vitesse")), "{plain:?}");
    // r1's labels: Collision, Chaise, Pickup, Réspons, Pickup (on Respawn Pickups), Collider avec la loi, Chaise (twin), NFU,
    // discours, Twitter.cc, 3, …a de la Résidence, Bien.
    let r1 = [
        (86, 100, 125, 111),
        (83, 121, 114, 131),
        (83, 141, 115, 150),
        (80, 160, 122, 171),
        (172, 148, 203, 157),
        (278, 102, 330, 111),
        (286, 120, 306, 127),
        (348, 85, 364, 93),
        (350, 121, 366, 126),
        (345, 154, 372, 160),
        (387, 102, 403, 145),
        (403, 148, 433, 155),
        (300, 211, 309, 216),
    ];
    let (masked, plain) = read_recorded(&mut engine, "near-board-fused-r1.png", &r1);
    for ours in ["Collision", "Chaise", "Réspons", "avec", "NFU", "Résidence", "Bien", "3"] {
        assert!(!masked.iter().any(|t| t.contains(ours)), "our own {ours:?} read: {masked:?}");
    }
    for word in ["Rain", "Ambience"] {
        assert!(masked.iter().any(|t| t.contains(word)), "{word} read: {masked:?}");
    }
    assert!(plain.iter().any(|t| t.contains("Chaise") || t.contains("Collision")), "{plain:?}");

    // Both later captures have the translations already painted over the original letters.
    // Replay the legible lettering from each, moving the crop across a stroke and back.
    // On the parent build these cuts produced "es" and "der" as independent source words.
    for (name, word, clear, cut, row) in [
        ("near-board-edge-check0.png", "Les", 360, 490, 250.0),
        ("near-board-edge-check1.png", "Le Lider", 370, 716, 160.0),
    ] {
        let (w, h, pixels) = recorded(name);
        let recorded = Picture { width: w, height: h, rgba: pixels };
        for x in [cut, clear] {
            // Make this the eye's actual outer edge: there are no pixels to recover beyond it.
            let picture = recorded.crop([x, 0, w - x, h]);
            let view = EyeView { size: [(w - x) as f32, h as f32], ..views(&head_at(0.0, 0.0))[0] };
            let look = Look { pair: Pair { pictures: [picture.view(); 2], from: [[0; 2]; 2], views: [view; 2] }, area: [0, 0, w - x, h], shown: &[], zoom: None };
            let (mut read, _) = engine.read_world(&look).unwrap();
            assert!(read.crop_requests.is_empty());
            let found = pipeline::sightings(&look, &read.complete, &mut read.clipped);
            if x == cut {
                let on_word = |b: &orbiters_translate::ocr::TextBox| {
                    let [_, top, _, bottom] = b.bounds();
                    top <= row && bottom >= row
                };
                assert!(read.clipped.iter().any(on_word), "{name} cut through the recorded lettering");
                assert!(read.complete.iter().all(|l| !on_word(&l.boxed)), "{name}: {:?}", read.complete);
            } else {
                assert!(found.iter().any(|s| s.text == word), "{name}: whole word beside the border: {found:?}");
            }
        }
    }
    wide_and_offset_words_on_a_stationary_board(&mut engine);
    recorded_resting_board(&mut engine);
    the_cover_spans_the_visible_strokes_in_both_recorded_eyes(&mut engine);
}

/// Near17c's original stereo PNGs. The bare Brushes row is about 136 x 34 pixels
/// in both eyes. The night build's labels occupy rows above and below it.
fn the_cover_spans_the_visible_strokes_in_both_recorded_eyes(engine: &mut pipeline::Engine) {
    let eyes = views(&geometry::IDENTITY).map(|view| EyeView { size: [3168., 3456.], ..view });
    let (w, h, left) = recorded("near17c-board-left.png");
    let (_, _, right) = recorded("near17c-board-right.png");
    let from = [[1480, 1320], [690, 1320]];
    let pair = Pair { views: eyes, pictures: [pipeline::rgba(w, h, &left), pipeline::rgba(w, h, &right)], from };
    let look = Look { pair, area: [1480, 1320, w, h], zoom: None, shown: &[] };
    let (read, _) = engine.read_world(&look).unwrap();
    let sources = read.world.unwrap();
    let s = sources.iter().find(|s| s.text == "Brushes").unwrap_or_else(|| panic!("bare word, real stereo: {sources:?}, left {:?}", read.complete));
    struct French;
    impl Translator for French {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            Ok(vec!["Brosses".into(); batch.lines.len()])
        }
    }
    let mut core = Core::new(None, Box::new(FixtureTranslations(French,Default::default())), Reader { target: "fr".into(), reads: vec![] });
    let gaze = ([0.; 3], [0., 0., -1.]);
    for now in [0., 0.5] {
        let one = pipeline::ReadLines { world: Some(vec![s.clone()]), ..Default::default() };
        core.follow(now, &look, one, Default::default(), gaze);
    }
    let one = pipeline::ReadLines { world: Some(vec![s.clone()]), ..Default::default() };
    let mut scene = core.follow(1., &look, one, Default::default(), gaze);
    let wait = std::time::Instant::now();
    while scene.quads.is_empty() && wait.elapsed().as_secs() < 3 {
        if let Some(update) = core.poll(1., gaze) {
            scene = update;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let q = &scene.quads[0];
    let quad = Shown { pose: q.pose, width: q.width, height: q.height, track: None };
    for (i, pixels) in [&left, &right].into_iter().enumerate() {
        let outline = orbiters_translate::ocr::Polygon(quad.corners().map(|p| eyes[i].project(p).unwrap()).into());
        let mut ink = 0;
        let mut covered = 0;
        for y in 365..407 {
            for x in 96..252 {
                let j = ((y * w + x) * 4) as usize;
                if pixels[j + 2] > 63 && pixels[j + 1] > 29 {
                    ink += 1;
                    covered += u32::from(outline.contains([(x + from[i][0]) as f32, (y + from[i][1]) as f32]));
                }
            }
        }
        assert!(ink > 300 && covered * 100 >= ink * 98, "eye {i}: only {covered}/{ink} source pixels covered, outline {outline:?}");
        let mut rows = q
            .picture
            .rgba
            .chunks_exact(q.picture.width as usize * 4)
            .enumerate()
            .filter(|(_, r)| r.chunks_exact(4).any(|p| p[0] > 180 && p[3] > 200))
            .map(|(i, _)| i);
        let first = rows.next().unwrap();
        let fraction = (rows.last().unwrap() - first + 1) as f32 / q.picture.height as f32;
        let c = &outline.0;
        let ink_height = fraction * ((c[0][0] - c[3][0]).hypot(c[0][1] - c[3][1]));
        assert!((25.0..=39.0).contains(&ink_height), "eye {i}: {ink_height} px of translated strokes for a 34 px source");
    }
}

/// Near17b saved the composited left eye at two times. Here its known board crop
/// is rendered at 2 m into the run's asymmetric eye projections; its right-eye
/// pixels are synthetic. Occluding that eye must prevent a world placement.
fn recorded_resting_board(engine: &mut pipeline::Engine) {
    for (name, labels) in [
        (
            "near17-rest-before.png",
            &[
                (145, 96, 217, 126),
                (137, 148, 222, 179),
                (151, 178, 205, 224),
                (145, 226, 210, 257),
                (132, 281, 253, 323),
                (124, 378, 259, 416),
                (398, 389, 445, 469),
                (499, 392, 552, 468),
            ][..],
        ),
        (
            "near17-rest-after.png",
            &[(113, 102, 190, 135), (111, 148, 212, 182), (113, 195, 192, 229), (229, 241, 255, 262), (111, 286, 254, 325), (101, 379, 189, 417)][..],
        ),
    ] {
        let (w, h, pixels) = recorded(name);
        let eyes = views(&geometry::IDENTITY).map(|view| EyeView { size: [3168., 3456.], ..view });
        let view = eyes[0];
        let disparity = ((RIGHT_RAW[0] - LEFT_RAW[0] + IPD / 2.0) * view.pixels_per_radian()).round() as u32;
        let from = [[1360, 1290], [1360 - disparity, 1290]];
        let pair = Pair { pictures: [pipeline::rgba(w, h, &pixels); 2], from, views: eyes };
        let shown: Vec<_> = labels
            .iter()
            .map(|&(x0, y0, x1, y1)| {
                let b = TextBox {
                    corners: [[x0 as f32, y0 as f32], [x1 as f32, y0 as f32], [x1 as f32, y1 as f32], [x0 as f32, y1 as f32]],
                    score: 1.0,
                    vertical: false,
                };
                let b = TextBox { corners: b.corners.map(|[x, y]| [x + 1360., y + 1290.]), ..b };
                let p = place::on_plane(&view, &b, &place::Plane { point: [0., 0., -2.], normal: [0., 0., 1.] }, true).unwrap();
                Shown { pose: p.pose, width: p.width, height: p.height, track: None }
            })
            .collect();
        let mut look = Look { pair, area: [1360, 1290, w, h], shown: &shown, zoom: None };
        let (read, _) = engine.read_world(&look).unwrap();
        let words: Vec<_> = read.world.unwrap().into_iter().map(|s| s.text).collect();
        println!("{name}: raw {:?}, accepted {words:?}", read.complete.iter().map(|l| (&l.text, l.boxed.bounds())).collect::<Vec<_>>());
        assert!(words.iter().any(|s| s == "Twilight" || s == "Brushes"), "the real dark blue text is still readable");
        assert!(
            words.iter().all(|s| ["Twilight", "Brushes", "Pickups", "Pens", "Chairs", "Rain", "Ambience", "Colliders"].contains(&s.as_str())),
            "{name}: {words:?}"
        );
        let blank = vec![48; pixels.len()];
        look.pair.pictures[1] = pipeline::rgba(w, h, &blank);
        assert!(engine.read_world(&look).unwrap().0.world.unwrap().is_empty(), "a source seen only by the left eye is withheld");
    }
    let (w, h, pixels) = recorded("near17-rest-beam.png");
    let view = EyeView { size: [w as f32, h as f32], ..views(&head_at(0.0, 0.0))[0] };
    let look =
        Look { pair: Pair { pictures: [pipeline::rgba(w, h, &pixels); 2], from: [[0; 2]; 2], views: [view; 2] }, area: [0, 0, w, h], shown: &[], zoom: None };
    assert!(engine.read_world(&look).unwrap().0.world.unwrap().is_empty(), "the uncovered beam contains no words to anchor");
}

/// Read physical crops of an unchanged picture with the real detector and recogniser.
/// The two views put the same word across both software edges, or across just the left.
fn wide_and_offset_words_on_a_stationary_board(engine: &mut pipeline::Engine) {
    struct French;
    impl Translator for French {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            assert!(batch.lines.iter().all(|l| l.text == "Welcome"), "a fragment reached translation: {batch:?}");
            Ok(vec!["Bienvenue".to_owned(); batch.lines.len()])
        }
    }
    let board = draw_text(1800, 300, [245; 3], &[Text { text: "Welcome".into(), at: [300.0, 85.0], size: 96.0, colour: [12; 3] }]);
    let ink: Vec<_> = (0..board.width).filter(|&x| (0..board.height).any(|y| board.pixel(x, y)[0] < 100)).collect();
    let start = ink[0];
    let length = ink.last().unwrap() - start + 1;
    for (width, inset) in [(length * 5 / 4, length / 8), (length * 3, length / 6)] {
        let eye = board.crop([start - inset, 0, width, board.height]);
        let size = [width, eye.height];
        let view = EyeView { size: size.map(|v| v as f32), ..views(&head_at(0.0, 0.0))[0] };
        let gaze = (geometry::origin(&view.eye), [0.0, 0.0, -1.0]);
        let mut core = Core::new(None, Box::new(FixtureTranslations(French,Default::default())), Reader { target: "fr".into(), reads: vec![] });
        let mut retry = None;
        for n in 1..=8 {
            let areas = pipeline::world_read_areas(&[view; 2], retry);
            let crops = areas.map(|a| eye.crop(a));
            let pair = Pair { pictures: [crops[0].view(), crops[1].view()], from: areas.map(|a| [a[0], a[1]]), views: [view; 2] };
            let look = Look { pair, area: areas[0], shown: &[], zoom: None };
            let (read, mut timing) = engine.read_world(&look).unwrap();
            timing.crop_retry = retry.is_some();
            if n > 4 {
                assert!(retry.is_none() && !read.clipped.is_empty(), "the known sign stays across the ordinary crop on look {n}");
            }
            println!("stationary word, eye {size:?}, look {n}, read {:?}: detection {:.1} ms, recognition {:.1} ms", areas[0], timing.detect, timing.read);
            if n == 1 {
                assert!(read.complete.is_empty() && !read.crop_requests.is_empty(), "first look: {read:?}, {timing:?}");
            }
            if n == 2 {
                assert!(read.complete.iter().any(|l| l.text == "Welcome"), "wider read: {read:?}");
                let expected_width = if width > length * 2 { width * 70 / 100 } else { width };
                assert_eq!(areas[0][2], expected_width, "a short word needs only a shifted crop");
            }
            let mut scene = core.follow(n as f64, &look, read, timing, gaze);
            retry = scene.timings.retry_area;
            if n == 4 {
                // Poll the provider without taking another look: the original four-look display bound.
                let wait = std::time::Instant::now();
                while scene.quads.is_empty() && wait.elapsed() < std::time::Duration::from_secs(3) {
                    if let Some(update) = core.poll(4.0, gaze) { scene = update; }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                assert_eq!(core.cached("Welcome").map(String::as_str), Some("Bienvenue"));
            }
            if n >= 4 {
                assert_eq!(scene.quads.len(), 1, "same head, four looks including the second sighting");
                assert!(retry.is_none(), "an established sign must leave the next look free");
                assert!(core.tracker.tracks.len() == 1 && core.tracker.tracks[0].settled());
            }
        }
    }
    // Both physical borders now cross printed strokes. Reading the widest possible
    // picture can never make this word whole.
    let left = ink[ink.len() / 5];
    let right = ink[ink.len() * 4 / 5];
    let eye = board.crop([left, 0, right - left + 1, board.height]);
    let size = [eye.width, eye.height];
    let view = EyeView { size: size.map(|v| v as f32), ..views(&head_at(0.0, 0.0))[0] };
    let look = Look { pair: Pair { pictures: [eye.view(); 2], from: [[0; 2]; 2], views: [view; 2] }, area: [0, 0, eye.width, eye.height], shown: &[], zoom: None };
    let (read, _) = engine.read_world(&look).unwrap();
    assert!(read.complete.is_empty() && !read.clipped.is_empty(), "physical edges cut this word: {read:?}");
    assert!(read.crop_requests.is_empty());
    let mut core = Core::new(None, Box::new(FixtureTranslations(French,Default::default())), Reader { target: "fr".into(), reads: vec![] });
    let mut retry = None;
    let mut attempts = 0;
    for n in 1..=12 {
        attempts += usize::from(retry.is_some());
        let areas = pipeline::world_read_areas(&[view; 2], retry);
        let crops = areas.map(|a| eye.crop(a));
        let pair = Pair { pictures: [crops[0].view(), crops[1].view()], from: areas.map(|a| [a[0], a[1]]), views: [view; 2] };
        let look = Look { pair, area: areas[0], shown: &[], zoom: None };
        let (read, timing) = engine.read_world(&look).unwrap();
        let scene = core.follow(n as f64, &look, read, timing, ([0.0; 3], [0.0, 0.0, -1.0]));
        assert!(scene.quads.is_empty() && core.tracker.tracks.is_empty());
        retry = scene.timings.retry_area;
    }
    assert_eq!(attempts, 2, "a stationary word cut by the eye gets two attempts to recover");
}

#[test]
fn our_labels_are_blanked_with_what_surrounds_them_for_the_reader() {
    // A dark sign with one of our white labels on it: blanked, the label's place is the sign's colour, the rest untouched.
    let (w, h) = (40u32, 20u32);
    let (sign, ours) = ([20u8, 30, 60], [250u8, 250, 250]);
    let mut pixels = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let c = if (10..30).contains(&x) && (5..15).contains(&y) { ours } else { sign };
            pixels.extend([c[0], c[1], c[2], 255]);
        }
    }
    let picture = orbiters_translate::ocr::Rgba { width: w, height: h, pixels: &pixels };
    let outline = orbiters_translate::ocr::Polygon(vec![[9.0, 4.0], [31.0, 4.0], [31.0, 16.0], [9.0, 16.0]]);
    let out = pipeline::blank(picture, &[outline]);
    assert!(out.chunks(4).all(|p| p[..3] == sign), "nothing of our label is left");
    assert_eq!(pipeline::blank(picture, &[]), pixels, "nothing hidden, nothing changed");
}

#[test]
#[ignore]
fn near17h_stereo_board() {
    let mut engine = engine();
    let eyes = views(&geometry::IDENTITY).map(|view| EyeView { size: [3168., 3456.], ..view });
    let (w, h, left) = recorded("near17h-board-left.png");
    let (_, _, right) = recorded("near17h-board-right.png");
    let from = [[1310, 1260], [520, 1260]];
    let pair = Pair { views: eyes, pictures: [pipeline::rgba(w, h, &left), pipeline::rgba(w, h, &right)], from };
    let look = Look { pair, area: [1310, 1260, w, h], zoom: None, shown: &[] };
    // The nightly build had already painted these seven rows when it saved
    // this pair. Mask their real locations as the overlay does on a look.
    let plane = place::Plane { point: [0., 0., -4.3], normal: [0., 0., 1.] };
    let shown: Vec<_> = [(102., 144.), (146., 188.), (190., 232.), (235., 280.), (281., 323.), (370., 413.), (458., 504.)]
        .into_iter()
        .map(|(top, bottom)| {
            let (l, r) = (1310. + 175., 1310. + 332.);
            let (t, b) = (1260. + top, 1260. + bottom);
            let b = TextBox { corners: [[l, t], [r, t], [r, b], [l, b]], vertical: false, score: 1. };
            let p = place::on_plane(&eyes[0], &b, &plane, true).unwrap();
            Shown { track: None, width: p.width, height: p.height, pose: p.pose }
        })
        .collect();
    let look = Look { shown: &shown, ..look };
    let (read, _) = engine.read_world(&look).unwrap();
    let mut words: Vec<_> = read.world.unwrap().into_iter().map(|s| s.text).collect();
    println!("recorded near17h, with the nightly overlays masked: {words:?}");
    words.sort();
    assert_eq!(words, ["Brushes", "Twilight"]);
}

#[test]
#[ignore]
fn short_printed_signs_pass_world_verification() {
    let mut engine = engine();
    let display = draw_text(
        640,
        570,
        [235; 3],
        &["三", "東", "Go", "出口"]
            .iter()
            .enumerate()
            .map(|(i, text)| Text { text: text.to_string(), at: [200., 30. + 120. * i as f32], size: 74., colour: [24; 3] })
            .collect::<Vec<_>>(),
    );
    let eyes = views(&geometry::IDENTITY).map(|view| EyeView { size: [3168., 3456.], ..view });
    let from = [[1450, 1300], [660, 1300]];
    let look =
        Look { pair: Pair { pictures: [display.view(); 2], views: eyes, from }, area: [1450, 1300, display.width, display.height], zoom: None, shown: &[] };
    let (read, _) = engine.read_world(&look).unwrap();
    let words: Vec<_> = read.world.unwrap().into_iter().map(|s| s.text).collect();
    println!("printed signs {words:?}, left {:?}", read.complete.iter().map(|l| &l.text).collect::<Vec<_>>());
    for word in ["三", "東", "Go", "出口"] {
        assert!(words.iter().any(|w| w == word), "{word}: {words:?}");
    }
}

/// Replay the acceptance and the later common displacement against H9 frame 005.
/// The capture saved only this eye; its pixels are the independent ink witness.
/// Poses are the first submitted quads. Remove the old painter's rightward
/// extension to recover each stereo source before passing it to the core.
#[test]
fn registered_rows_cover_the_visible_blue_strokes_after_the_recorded_turn() {
    struct French;
    impl Translator for French {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            Ok(batch
                .lines
                .iter()
                .map(|l| {
                    match l.text.as_str() {
                        "Respawn Pickups" => "Les Pickups",
                        "Colliders" => "Collision",
                        "Ambience" => "Ambition",
                        _ => unreachable!(),
                    }
                    .to_owned()
                })
                .collect())
        }
    }
    let eye = EyeView {
        mirror: Mirror::whole_eye(LEFT_RAW),
        size: [3168., 3456.],
        eye: [[0.9887322, -0.0026144, -0.1496719, -0.0051182], [0., 0.9998475, -0.0174647, 1.6497798], [0.1496947, 0.017268, 0.9885814, -0.0835155]],
    };
    let (w, h, pixels) = recorded("near17h-rest-after-left.png");
    let pair = Pair { pictures: [pipeline::rgba(w, h, &pixels); 2], from: [[1410, 1340]; 2], views: [eye; 2] };
    let look = Look { pair, area: [1410, 1340, w, h], shown: &[], zoom: None };
    let rows = [
        (
            "Respawn Pickups",
            0.830,
            0.148,
            0.83156145,
            [[0.9990934, 0.0080946, 0.0417959, -0.2137077], [-0.0092428, 0.9995832, 0.0273521, 1.1117593], [-0.0415571, -0.0277136, 0.9987517, -4.3184304]],
            [1520, 1565, 1820, 1600],
        ),
        (
            "Colliders",
            0.419,
            0.131,
            0.51247525,
            [[0.9975271, 0.0430491, 0.0555573, -0.378711], [-0.0438852, 0.9989397, 0.0139169, 1.476874], [-0.0548993, -0.0163207, 0.9983585, -4.3202477]],
            [1520, 1437, 1690, 1471],
        ),
        (
            "Ambience",
            0.490,
            0.119,
            0.49819162,
            [[0.9992881, 0.0203637, 0.0317603, -0.3828355], [-0.0216578, 0.9989265, 0.0409511, 0.6429031], [-0.0308923, -0.0416098, 0.9986563, -4.296371]],
            [1520, 1748, 1705, 1783],
        ),
    ];
    let sources: Vec<_> = rows
        .iter()
        .map(|&(word, width, height, quad, mut pose, _)| {
            for row in &mut pose {
                row[3] -= row[0] * 0.5 * (quad - width);
            }
            orbiters_translate::track::Sighting {
                letters: vec![],
                text: word.into(),
                confidence: 1.,
                ink_bounded: false, leading_room: 0.0, letter_body: None, clear: None,
                colours: orbiters_translate::track::Colours { background: [3, 20, 45], text: [4, 55, 91] },
                context: vec![],
                in_eye: geometry::origin(&pose),
                placed: place::Placed { pose, width, height, distance: 4.35, measured: true },
            }
        })
        .collect();
    let mut core = Core::new(None, Box::new(FixtureTranslations(French,Default::default())), Reader { target: "fr".into(), reads: vec![] });
    core.tracker.eyes_registered = true;
    let gaze = (geometry::origin(&eye.eye), geometry::scale(geometry::axis(&eye.eye, 2), -1.));
    let feed = |v| pipeline::ReadLines { world: Some(v), ..Default::default() };
    for at in [0., 1.] {
        core.follow(at, &look, feed(sources.clone()), Default::default(), gaze);
    }
    core.tracker.moved = [1.8, 7.7];
    let mut displaced = sources[1..].to_vec();
    for s in &mut displaced {
        s.placed.pose[0][3] += 0.162;
        s.placed.pose[1][3] -= 0.177;
    }
    let mut scene = core.follow(2., &look, feed(displaced), Default::default(), gaze);
    assert!(scene.moved.is_none());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while scene.quads.len() != 3 && std::time::Instant::now() < until {
        if let Some(update) = core.poll(2., gaze) {
            scene = update;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(scene.quads.len(), 3);
    for &(word, _, _, _, _, [x0, y0, x1, y1]) in &rows {
        let q = scene.quads.iter().find(|q| core.tracker.get(q.track).unwrap().text == word).unwrap();
        let quad = Shown { track: None, pose: q.pose, width: q.width, height: q.height };
        let outline = orbiters_translate::ocr::Polygon(quad.corners().map(|p| eye.project(p).unwrap()).into());
        let (mut ink, mut covered) = (0, 0);
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (((y - 1340) * w + x - 1410) * 4) as usize;
                let [r, g, b] = [pixels[i], pixels[i + 1], pixels[i + 2]].map(u16::from);
                if b > 55 && b > r + 28 && g > 23 && 2 * b > 3 * g {
                    ink += 1;
                    covered += usize::from(outline.contains([x as f32, y as f32]));
                }
            }
        }
        println!("H9 after 005 {word}: {covered}/{ink} visible blue stroke pixels within the submitted quad");
        assert!(ink > 1000 && covered == ink, "{word}: {covered}/{ink}");
    }
}

/// The unlabelled near17i H12 clip2 photograph projected onto H9's board.
/// The second eye here is reconstructed at a known disparity.
#[test]
#[ignore = "requires ORBITERS_TRANSLATE_MODELS"]
fn near17i_short_and_long_labels_cover_the_word_and_clear_its_bullet() {
    struct Words;
    impl Translator for Words {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            Ok(batch
                .lines
                .iter()
                .map(|line| {
                    if line.text == "Pens" {
                        "A considerably longer word"
                    } else if line.text == "Rain" {
                        "La pluie"
                    } else {
                        "A"
                    }
                    .to_owned()
                })
                .collect())
        }
    }
    let eyes = views(&geometry::IDENTITY).map(|view| EyeView { size: [3168., 3456.], ..view });
    let (w, h, pixels) = recorded("near17i-bare-board.png");
    let pair = Pair { views: eyes, pictures: [pipeline::rgba(w, h, &pixels); 2], from: [[1480, 1300], [690, 1300]] };
    let look = Look { pair, area: [1480, 1300, w, h], shown: &[], zoom: None };
    let (read, _) = engine().read_world(&look).unwrap();
    let sources = read.world.unwrap();
    let mut core = Core::new(None, Box::new(FixtureTranslations(Words,Default::default())), Reader { target: "fr".into(), reads: vec![] });
    let gaze = ([0.; 3], [0., 0., -1.]);
    let feed = |v| pipeline::ReadLines { world: Some(v), ..Default::default() };
    let total = sources.len();
    println!("{total} stereo-verified board rows in the layout");
    assert!(sources.iter().any(|s| s.text == "Twilight") && sources.iter().any(|s| s.text == "Brushes"));
    for now in [0., 1.] {
        core.follow(now, &look, feed(sources.clone()), Default::default(), gaze);
    }
    let mut scene = core.follow(2., &look, feed(sources), Default::default(), gaze);
    let began = std::time::Instant::now();
    while scene.quads.len() < total && began.elapsed().as_secs() < 3 {
        if let Some(update) = core.poll(2., gaze) {
            scene = update;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let rain = scene.quads.iter().find(|q| core.tracker.get(q.track).unwrap().text == "Rain").unwrap();
    for t in core.tracker.tracks.iter().filter(|t| matches!(t.text.as_str(), "Rain" | "Brushes")) {
        let corners = t.placed.corners().map(|p| eyes[0].project(p).unwrap());
        println!("{} source corners {corners:?}, measured letter {:?}", t.text, t.letter_body);
    }
    let rc = Shown { pose: rain.pose, width: rain.width, height: rain.height, track: None }.corners().map(|p| eyes[0].project(p).unwrap());
    let rows: Vec<_> = rain
        .picture
        .rgba
        .chunks_exact(rain.picture.width as usize * 4)
        .enumerate()
        .filter(|(_, r)| r.chunks_exact(4).any(|p| p[0] > 160 && p[3] > 200))
        .map(|(i, _)| i)
        .collect();
    let scale=(rc[0][1] - rc[3][1]).abs()/rain.picture.height as f32;
    let has_ink=|x,y| {let i=((y*rain.picture.width+x)*4) as usize;rain.picture.rgba[i]>160 && rain.picture.rgba[i+3]>200};
    let col=|x| (0..rain.picture.height).any(|y|has_ink(x,y));
    let first=(0..rain.picture.width).find(|&x|col(x)).unwrap();
    let end=(first..rain.picture.width).find(|&x|!col(x)).unwrap();
    let cap:Vec<_>=(0..rain.picture.height).filter(|&y|(first..end).any(|x|has_ink(x,y))).collect();
    let height=(cap.last().unwrap()-cap[0]+1) as f32*scale;
    let full=(rows.last().unwrap()-rows[0]+1) as f32*scale;
    let descent=(rows.last().unwrap().saturating_sub(*cap.last().unwrap() as usize)) as f32*scale;
    println!("La pluie capital {height:.2} px, full ink {full:.2} px, font descent {descent:.2} px, quad {:.1} px wide",(rc[1][0]-rc[0][0]).abs());
    assert!((28.0..=32.0).contains(&height),"the bare Rain capital is 30 px at H9: {height}");
    let max_descent=rain.picture.font_descent_px*scale;
    println!("Face descent allowance {max_descent:.2} px");
    assert!(full<=30.+max_descent && descent>0. && descent<=max_descent,
        "whole ink must fit the original 30 px plus the independently measured font descent");
    for (name, [x0, y0, x1, y1]) in [("Pens", [1607, 1384, 1688, 1417]), ("Ambience", [1599, 1744, 1772, 1781])] {
        let q = scene.quads.iter().find(|q| core.tracker.get(q.track).unwrap().text == name).unwrap();
        let face = Shown { track: None, pose: q.pose, width: q.width, height: q.height };
        let poly = orbiters_translate::ocr::Polygon(face.corners().map(|p| eyes[0].project(p).unwrap()).into());
        let inv = geometry::inverse(&q.pose);
        let source = core.tracker.get(q.track).unwrap().placed.corners().map(|p| eyes[0].project(p).unwrap());
        println!("{name} fitted source {source:?}");
        let mut minimum_alpha = u8::MAX;
        let mut ink = 0;
        let mut covered = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let at = ((y - 1300) * w + x - 1480) as usize * 4;
                if pixels[at + 2] > 65 && pixels[at + 1] > 30 {
                    let pixel = [x as f32 + 0.5, y as f32 + 0.5];
                    let (origin, ray) = eyes[0].ray(pixel);
                    let d = geometry::ray_plane(origin, ray, geometry::origin(&q.pose), geometry::axis(&q.pose, 2)).unwrap();
                    let local = geometry::apply(&inv, geometry::add(origin, geometry::scale(ray, d)));
                    let texel = |fraction: f32, size: u32| (fraction * size as f32).clamp(0.0, size as f32 - 1.0) as usize;
                    let tx = texel(0.5 + local[0] / q.width, q.picture.width);
                    let ty = texel(0.5 - local[1] / q.height, q.picture.height);
                    minimum_alpha = minimum_alpha.min(q.picture.rgba[(ty * q.picture.width as usize + tx) * 4 + 3]);
                    ink += 1;
                    covered += usize::from(poly.contains([x as f32, y as f32]));
                }
            }
        }
        println!("{name}: {covered}/{ink} source pixels, minimum cover alpha {minimum_alpha}, cover {:?}", poly.bounds());
        assert!(ink > 70 && covered == ink);
        assert_eq!(minimum_alpha, 255, "all measured source strokes have opaque cover");
        if name == "Pens" {
            assert!(poly.bounds()[0] > 1565.0, "cover overlaps the photographed bullet");
            assert!(poly.bounds()[2] > 1688.0, "long translation has room on the right");
        }
    }
}

/// Upgrade path from a real turn's forward-only cache, with the shipped model as
/// the reverse translator and actual photographed words through both OCR passes.
#[test]
#[ignore = "requires the near17m forward cache, recorded board and installed local models"]
fn photographed_short_labels_require_real_model_round_trips() {
    let eyes = views(&geometry::IDENTITY).map(|view| EyeView { size: [3168.,3456.], ..view });
    let (w,h,pixels) = recorded("near17i-bare-board.png");
    let pair=Pair{views:eyes,pictures:[pipeline::rgba(w,h,&pixels);2],from:[[1480,1300],[690,1300]]};
    let look=Look{pair,area:[1480,1300,w,h],shown:&[],zoom:None};
    let (read,_)=engine().read_world(&look).unwrap();
    let mut core=Core::new(None,Box::new(orbiters_translate::builtin::Builtin::load(2).unwrap()),Reader{target:"fr".into(),reads:vec![]});
    let cache=std::env::temp_dir().join(format!("orbiters-board-roundtrip-{}.jsonl",std::process::id()));
    std::fs::copy(std::env::var_os("ORBITERS_NEAR17M_CACHE").unwrap(),&cache).unwrap();
    core.keep_cache(cache.clone());
    let gaze=([0.;3],[0.,0.,-1.]);
    core.follow(0.,&look,read.clone(),Default::default(),gaze);
    let mut scene=core.follow(1.,&look,read,Default::default(),gaze);
    let start=std::time::Instant::now();
    loop {
        if let Some(next)=core.poll(2.,gaze) { scene=next; }
        if core.tracker.tracks.iter().all(|t| core.cached(&t.text).is_some()) { break; }
        assert!(start.elapsed().as_secs()<120, "model did not finish the board");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut actual: Vec<_>=scene.quads.iter().map(|q|core.tracker.get(q.track).unwrap().text.clone()).collect();
    actual.sort();
    println!("Actual model, photographed board, near17m forwards: {actual:?}");
    for (label,translation) in ["Pens","Colliders","Chairs","Pickups","Respawn Pickups","Twilight","Rain","Brushes","Ambience"].map(|l| (l,core.cached(l))) {
        println!("{label}: {translation:?}");
    }
    // Until 0.3.17-nightly.33 these two were all of it: the others were refused at their first wording and never asked again.
    assert!(["Chairs","Rain"].iter().all(|l| actual.iter().any(|a| a==l)));
    // The guesses the check is there for ("Pensée", "Ambition") still never show.
    assert!(core.cached("Pens").is_none_or(|t| !t.to_lowercase().contains("pensée")));
    assert!(core.cached("Ambience").is_none_or(|t| !t.to_lowercase().contains("ambition")));
    std::fs::remove_file(cache).unwrap();
}

/// A world's control panel as batch 1233 had it: pale blue thin words on dark blue, ten labels and three addresses, at an
/// angle, looked at every 1.7 s for 40 s by a person who steps aside and turns all the while (so no check of the words under
/// a label ever comes). Every label is translated within a few looks, and none goes while the panel is in view.
#[test]
#[ignore = "requires ORBITERS_TRANSLATE_MODELS"]
fn a_panel_s_labels_are_all_translated_and_stay_while_the_person_moves() {
    struct Nothing;
    impl Translator for Nothing {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            Ok(batch.lines.iter().map(|l| l.text.clone()).collect())
        }
    }
    const LABELS: [&str; 10] = ["Pens", "Colliders", "Chairs", "Pickups", "Respawn Pickups", "Twilight", "Rain", "Brushes", "Ambience", "Info"];
    let addresses = ["discord.gg/example", "example.com/world", "x.com/example"];
    let texts: Vec<Text> = LABELS.iter().chain(&addresses).enumerate()
        .map(|(i, t)| Text { text: t.to_string(), at: [70.0 + 480.0 * (i / 7) as f32, 40.0 + 110.0 * (i % 7) as f32], size: 50.0, colour: [120, 180, 225] })
        .collect();
    let pose = rotation([0.0, 1.0, 0.0], 20f32.to_radians(), [0.0, 1.55, -2.2]);
    let panel = Sign { picture: draw_text(1100, 820, [5, 22, 48], &texts), pose, width: 1.3 };
    let mut engine = engine();
    let mut core = Core::new(None, Box::new(Nothing), Reader { target: "fr".into(), reads: vec![] });
    core.know_labels();
    let mut shown: Vec<Shown> = Vec::new();
    let mut seen_at = [None; LABELS.len()];
    let mut lost = Vec::new();
    for k in 0..24 {
        let now = 1.7 * k as f64;
        let swing = (k as f32 * 0.9).sin();
        let head = head_at(0.35 * swing, 7.0 * swing);
        let views = views(&head);
        let pictures = render(&views, std::slice::from_ref(&panel));
        let look = Look { pair: pair(&pictures, views), area: pipeline::world_read_areas(&views, None)[0], shown: &shown, zoom: None };
        let (read, timings) = engine.read_world(&look).unwrap();
        let gaze = (geometry::origin(&head), scale(geometry::axis(&head, 2), -1.0));
        let scene = core.follow(now, &look, read, timings, gaze);
        shown = scene.quads.iter().map(|q| Shown { pose: q.pose, width: q.width, height: q.height, track: Some(q.track) }).collect();
        let there: Vec<String> = scene.quads.iter().filter_map(|q| core.tracker.get(q.track)).map(|t| t.text.clone()).collect();
        println!("{now:.1} s: {} of {} labels shown: {there:?}", LABELS.iter().filter(|l| there.iter().any(|t| t == *l)).count(), LABELS.len());
        for (label, at) in LABELS.iter().zip(&mut seen_at) {
            match (there.iter().any(|t| t == label), at.is_some()) {
                (true, false) => *at = Some(now),
                (false, true) => lost.push(format!("{label} at {now:.1} s")),
                _ => {}
            }
        }
    }
    for line in &core.log { println!("{line}"); }
    println!("first shown: {:?}", LABELS.iter().zip(&seen_at).collect::<Vec<_>>());
    assert!(seen_at.iter().all(|at| at.is_some_and(|at| at <= 7.0)), "every label within 7 s: {seen_at:?}");
    assert!(lost.is_empty(), "gone with their words in view: {lost:?}");
}

/// Where the head is `t` seconds into three minutes in front of a sign, as in the owner's session of batch 1233: it steps aside
/// and turns all the while (up to 28 degrees a second, never two seconds without a turn past 20 or 10 degrees aside, so that the
/// ordinary checks never come), and looks away twice.
fn restless_head(t: f64) -> M34 {
    let t = t as f32;
    // Away: a turn of 70 degrees in 0.7 s, held, and back.
    let away = |from: f32, to: f32| ((t - from) / 0.7).clamp(0.0, 1.0) - ((t - to) / 0.7).clamp(0.0, 1.0);
    let yaw = 8.0 * (1.5 * t).sin() + 5.0 * (3.3 * t).sin() + 70.0 * (away(60.0, 66.0) + away(120.0, 145.0));
    head_at(0.35 * (0.5 * t).sin(), yaw)
}

/// Three minutes at 36 frames a second in front of signs of one, two, four and ten labels, each cover hiding its words as in
/// VRChat, the head never still. Every label shows, and is there whenever its sign is looked at; the label of a sign taken
/// away goes: soon when the sign was there for five seconds only.
#[test]
#[ignore = "requires ORBITERS_TRANSLATE_MODELS"]
fn labels_stay_three_minutes_before_a_restless_head() {
    struct Nothing;
    impl Translator for Nothing {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            Ok(batch.lines.iter().map(|l| l.text.clone()).collect())
        }
    }
    let signs: [&[&str]; 4] = [&["Entrance"], &["Mirror", "Chairs"], &["Pens", "Colliders", "Twilight", "Respawn Pickups"],
        &["Pens", "Colliders", "Chairs", "Pickups", "Respawn Pickups", "Twilight", "Rain", "Brushes", "Ambience", "Info"]];
    let mut failures = Vec::new();
    for (labels, taken_at) in [(signs[0], Some(5.0)), (signs[0], Some(90.0))].into_iter().chain(signs.iter().map(|s| (*s, None))) {
        let taken_away = taken_at.is_some();
        let texts: Vec<Text> = labels.iter().enumerate()
            .map(|(i, t)| Text { text: t.to_string(), at: [70.0 + 600.0 * (i / 5) as f32, 40.0 + 130.0 * (i % 5) as f32], size: 60.0, colour: [120, 180, 225] }).collect();
        let pose = rotation([0.0, 1.0, 0.0], 12f32.to_radians(), [0.0, 1.55, -2.2]);
        let panel = Sign { picture: draw_text(1100, 720, [5, 22, 48], &texts), pose, width: 1.3 };
        let mut engine = engine();
        let mut core = Core::new(None, Box::new(Nothing), Reader { target: "fr".into(), reads: vec![] });
        core.know_labels();
        let mut quads: Vec<orbiters_translate::core::Quad> = Vec::new();
        let mut checks = quiet::QuietChecks::default();
        let started = Instant::now();
        let mut opened: Vec<u64> = Vec::new();
        let (mut first, mut gone, mut openings, mut next_look) = (vec![None; labels.len()], Vec::new(), 0, 0.0);
        let mut last_there = 0.0f64;
        let mut looks: Vec<f32> = Vec::new();
        let mut pictures_at = vec![5.0, 90.0, 176.0];
        for frame in 0..180 * 36 {
            let now = frame as f64 / 36.0;
            let head = restless_head(now);
            let eyes = views(&head);
            let was = restless_head(now - 1.0 / 36.0);
            let speed = angle_between(geometry::axis(&head, 2), geometry::axis(&was, 2)) * 36.0;
            let mut shown: Vec<Shown> = quads.iter().map(|q| Shown { pose: q.pose, width: q.width, height: q.height, track: Some(q.track) }).collect();
            let at = started + Duration::from_secs_f64(now);
            checks.observe(at, 0, Some(eyes), &shown, speed);
            if now < next_look { continue; }
            next_look = now + 1.7;
            // As the overlay does it: a look's checks, the urgent ones first, none while the head turns fast.
            opened.clear();
            let area = core.tracker.tracks.iter().any(|t| t.urgent(now)).then(|| last_area(&core, &eyes, now)).flatten().unwrap_or(pipeline::world_read_areas(&eyes, None)[0]);
            let areas = pipeline::world_read_areas(&eyes, Some(area));
            if speed <= 70.0 {
                let (wanted, _) = pipeline::source_checks(&core.tracker.tracks, &shown, &eyes, areas, now);
                let (urgent, others): (Vec<u64>, Vec<u64>) = wanted.into_iter().partition(|id| core.tracker.get(*id).is_some_and(|t| t.urgent(now)));
                opened = checks.select_urgent(at, urgent);
                if opened.is_empty() { opened = checks.select(at, others); }
                for (k, id) in opened.iter().enumerate() { checks.hid(at, *id, k == 0); }
            } else {
                continue;
            }
            openings += opened.len();
            shown.retain(|s| !s.track.is_some_and(|id| opened.contains(&id)));
            // The covers hide the words, as the headset shows them.
            let there = taken_at.is_none_or(|at| now < at);
            let mut scene: Vec<Sign> = Vec::new();
            if there { scene.push(Sign { picture: panel.picture.clone(), ..panel }); }
            for s in &shown {
                let mut pose = s.pose;
                let towards = geometry::axis(&pose, 2);
                for (k, v) in towards.iter().enumerate() { pose[k][3] += 0.004 * v; }
                scene.push(Sign { picture: draw_text(200, (200.0 * s.height / s.width).max(2.0) as u32, [5, 22, 48], &[]), pose, width: s.width });
            }
            let pictures = render(&eyes, &scene);
            let look = Look { pair: pair(&pictures, eyes), area: areas[0], shown: &shown, zoom: None };
            let settled: Vec<_> = opened.iter().filter_map(|id| core.tracker.get(*id).map(|t| (t.placed, t.key.clone()))).collect();
            let (read, mut timings) = engine.read_known_rows(&look, &settled, None, &pipeline::exposed_spellings(&core.tracker, &look, &opened)).unwrap();
            timings.verified_rows = opened.clone();
            looks.push(timings.detect + timings.read + timings.place);
            let gaze = (geometry::origin(&head), scale(geometry::axis(&head, 2), -1.0));
            quads = core.follow(now, &look, read, timings, gaze).quads;
            // For a person to look at: what the left eye sees, the words and then their labels.
            if let Some(folder) = std::env::var_os("ORBITERS_PICTURES").filter(|_| !taken_away && pictures_at.first().is_some_and(|at| now >= *at)) {
                let at = pictures_at.remove(0);
                let mut signs = vec![Sign { picture: panel.picture.clone(), ..panel }];
                let mut save = |signs: &[Sign], what: &str| {
                    let eye = render_eye(&eyes[0], SIZE, &plain_room, signs);
                    eye.crop([250, 350, 1100, 900]).save_png(&std::path::Path::new(&folder).join(format!("sign-{}-{at:.0}s-{what}.png", labels.len()))).unwrap();
                };
                save(&signs, "before");
                signs.extend(quads.iter().map(|q| {
                    let mut pose = q.pose;
                    let towards = geometry::axis(&pose, 2);
                    for (k, v) in towards.iter().enumerate() { pose[k][3] += 0.05 * v; }
                    Sign { picture: Picture { width: q.picture.width, height: q.picture.height, rgba: q.picture.rgba.clone() }, pose, width: q.width }
                }));
                save(&signs, "after");
            }
            let now_shown: Vec<String> = quads.iter().filter_map(|q| core.tracker.get(q.track)).map(|t| t.text.clone()).collect();
            if !now_shown.is_empty() { last_there = now; }
            let away = (59.0..69.5).contains(&now) || (119.0..148.5).contains(&now);
            for (label, first) in labels.iter().zip(&mut first) {
                match (now_shown.iter().any(|t| t == label), first.is_some()) {
                    (true, false) => *first = Some(now),
                    (false, true) if !away && there => gone.push(format!("{label} at {now:.0} s")),
                    _ => {}
                }
            }
        }
        println!("{} labels{}: first shown {first:?}, {openings} openings, missing {gone:?}, last label at {last_there:.1} s", labels.len(), taken_at.map_or(String::new(), |at| format!(", taken away at {at} s")));
        looks.sort_by(f32::total_cmp);
        println!("  {} looks, median {:.0} ms, 90th hundredth {:.0} ms", looks.len(), looks[looks.len() / 2], looks[looks.len() * 9 / 10]);
        for line in core.log.iter().filter(|l| l.contains("went") || first.contains(&None)) { println!("  {line}"); }
        if first.iter().any(|f| f.is_none_or(|at| at > 12.0)) || !gone.is_empty() { failures.push(format!("{} labels: first {first:?}, gone {gone:?}", labels.len())); }
        // A sign read for long is kept up to 90 s without a look at its words; one read for a moment goes as soon as a notice.
        if let Some(at) = taken_at {
            if last_there > at + if at > 60.0 { 60.0 } else { 14.0 } { failures.push(format!("a label stayed {:.1} s after its sign", last_there - at)); }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The part the app would read next for the rows whose words must be looked at.
fn last_area(core: &Core, eyes: &[EyeView; 2], now: f64) -> Option<[u32; 4]> {
    pipeline::urgent_area(&core.tracker.tracks, |_| true, eyes, now)
}

/// Run against the two photographed uncovered views registered to each rest by the
/// offline harness. Origins are whole-eye pixels; the other eye uses the measured board
/// disparity. The capture protocol itself needs a compositor and is outside this replay.
#[test]
#[ignore = "requires ORBITERS_ANCHOR_REPLAY and the OCR models"]
fn recorded_rest_source_confirmation_replay() {
    let mut turns = vec!["g","h","i","j"];
    if std::env::var_os("ORBITERS_ANCHOR_REPLAY_K").is_some() { turns.push("k"); }
    replay_rest_sources(&turns);
}

#[test]
#[ignore = "requires ORBITERS_ANCHOR_REPLAY_K with the photographed URL crops and provider cache"]
fn recorded_social_source_confirmations() {
    replay_rest_sources(&["url"]);
}

fn replay_rest_sources(turns: &[&str]) {
    struct Words(std::collections::HashMap<String,String>);
    impl Translator for Words {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            Ok(batch.lines.iter().map(|l| self.0.get(&l.text).cloned().unwrap_or_else(|| match l.text.as_str() {
                "Pens" => "Pensée", "Rain" => "La pluie", "Colliders" => "Collision", "Ambience" => "Ambition",
                "Chairs" => "Chaise", "Respawn Pickups" => "Les Pickups", "Pickups" => "Pickup", word => word,
            }.to_owned())).collect())
        }
    }
    let earlier = std::env::var_os("ORBITERS_ANCHOR_REPLAY").map(std::path::PathBuf::from);
    let eyes = views(&geometry::IDENTITY).map(|view| EyeView { size: [3168., 3456.], ..view });
    let mut engine = engine();
    let mut failures = vec![];
    let latest = std::env::var_os("ORBITERS_ANCHOR_REPLAY_K").map(std::path::PathBuf::from);
    for &turn in turns {
        let recorded_provider = matches!(turn,"k"|"url");
        let folder = if recorded_provider { latest.as_ref() } else { earlier.as_ref() }.expect("missing recorded source directory");
        let mut translations = std::collections::HashMap::new();
        if recorded_provider {
            let cache = std::fs::read_to_string(folder.join("translations.jsonl")).unwrap();
            for entry in cache.lines() {
                let [language,source,translation]: [String;3] = serde_json::from_str(entry).unwrap();
                if language == "fr" { translations.insert(source,translation); }
            }
        }
        let (frames,expected): (&[&str],&[&str]) = if turn == "url" {
            (&["before","h11","clip0","clip1"], &[])
        } else {
            (&["before","after"], &["Ambience","Chairs","Colliders","Pens","Pickups","Rain","Respawn Pickups"])
        };
        for rest in frames {
            let frame = format!("{turn}-{rest}");
            let origin = std::fs::read_to_string(folder.join(format!("{frame}.txt"))).unwrap();
            let origin: Vec<u32> = origin.split_whitespace().map(|v| v.parse().unwrap()).collect();
            let pictures = [0,1].map(|i| Picture::load_png(&folder.join(format!("{frame}-{i}.png"))).unwrap());
            let mut core = Core::new(None, Box::new(FixtureTranslations(Words(translations.clone()),Default::default())), Reader { target: "fr".into(), reads: vec![] });
            let gaze = ([0.; 3], [0., 0., -1.]);
            let mut scene = orbiters_translate::core::Scene::default();
            let mut original_address = None;
            // The earlier film started with an already submitted URL (IDs 84, 97, 110 and 118).
            // Recreate its two logged agreeing reads on that frame's measured printed surface.
            if turn == "url" {
                core.tracker.eyes_registered = true;
                let ink = std::fs::read_to_string(folder.join(format!("{frame}-ink.txt"))).unwrap();
                let xy: Vec<f32> = ink.split_whitespace().map(|n| n.parse().unwrap()).collect();
                let boxed = TextBox { corners: std::array::from_fn(|i| [xy[i*2],xy[i*2+1]]), score:1., vertical:false };
                let source = place::on_plane(&eyes[0],&boxed,&place::Plane { point:[0.,0.,-4.2],normal:[0.,0.,1.] },true).unwrap();
                let photo = pictures[0].view();
                let pair = Pair { views:eyes,pictures:[photo;2],from:[[origin[0],origin[1]],[origin[0]-790,origin[1]]] };
                let look = Look { pair,area:[origin[0],origin[1],photo.width,photo.height],shown:&[],zoom:None };
                let row = orbiters_translate::track::Sighting { text: "twitter.com/SumeruVRC".into(), letters: vec![], confidence:1., placed:source,
                    colours:pipeline::colours(&look.pair,&boxed), ink_bounded:true, leading_room:0., letter_body:None, clear:None,
                    context:pipeline::context(&look,&source).unwrap_or_default(),in_eye:source.centre() };
                for now in [0.,1.5,3.] {
                    scene = core.follow(now,&look,pipeline::ReadLines { world:Some(vec![row.clone()]), ..Default::default() }, Default::default(),gaze);
                }
                assert!(scene.quads.is_empty(),"a verified address must never acquire a label");
                assert!(core.cached(&row.text).is_none());
                original_address = Some((source,row.text));

            }
            let mut unique = std::collections::BTreeSet::new();
            unique.extend(scene.quads.iter().map(|q| q.track));
            let mut ended = 0;
            let mut checks = 0;
            let mut first_full = None;
            for step in 0..28 {
                let now = 1.5 * step as f64 + if turn == "url" { 4.5 } else { 0. };
                let image = pictures[step % 2].view();
                let mut shown: Vec<_> = scene.quads.iter().map(|q| Shown {
                    track: Some(q.track), pose: q.pose, width: q.width, height: q.height
                }).collect();
                let areas = [origin[0],origin[0]-790].map(|x| [x,origin[1],image.width,image.height]);
                let (opened, focus) = pipeline::source_checks(&core.tracker.tracks, &shown, &eyes, areas, now);
                if let Some(row) = focus { core.tracker.tracks.iter_mut().find(|t| t.id == row.track).unwrap().attempted_focus(now); }
                shown.retain(|s| !s.track.is_some_and(|id| opened.contains(&id)));
                let pair = Pair { views: eyes, pictures: [image; 2], from: [[origin[0],origin[1]],[origin[0]-790,origin[1]]] };
                let look = Look { pair, area: [origin[0],origin[1],image.width,image.height], shown: &shown, zoom: None };
                if !opened.is_empty() { checks += 1; }
                let settled: Vec<_> = opened.iter().filter_map(|id| core.tracker.get(*id).map(|t| (t.placed,t.key.clone()))).collect();
                if step < 2 {
                    if let Some(original) = &original_address {
                        // Retain the prior regression for native whole-span adjudication on the
                        // photographed row; the active scene now leaves the address uncovered.
                        let (probe,cost) = engine.read_checked_rows(&look,std::slice::from_ref(original),None).unwrap();
                        let checked = core.follow(now,&look,probe,cost,gaze);
                        assert!(checked.quads.is_empty() && core.tracker.tracks.is_empty(),
                            "a disputed fragment of the known address reached the tracker in {frame}");
                    }
                }
                if turn == "url" && (step < 2 || !opened.is_empty()) { engine.record_stereo = Some(Vec::new()); }
                let (read,mut timings) = engine.read_known_rows(&look,&settled,focus.map(|p| p.placed),&pipeline::exposed_spellings(&core.tracker,&look,&opened)).unwrap();
                if let Some(raw) = engine.record_stereo.take() {
                    let whole: Vec<_> = read.complete.iter().map(|l| (&l.text,l.boxed.bounds())).collect();
                    let accepted: Vec<_> = read.world.iter().flatten().map(|s| (&s.text,s.confidence)).collect();
                    println!("{frame} exposure {step} left {whole:?}, stereo {raw:?}, accepted {accepted:?}, clipped {}", read.clipped.len());
                }
                timings.verified_rows = opened;
                timings.focused_row = focus.map(|p| p.track);
                let next = core.follow(now, &look, read, timings, gaze);
                for q in &scene.quads {
                    if !next.quads.iter().any(|n| n.track == q.track) { println!("{frame} at {now} lost track {}: {:?}",q.track,core.tracker.get(q.track).map(|t| (&t.key,t.last_seen,t.returned,t.misses))); }
                }
                ended += scene.quads.iter().filter(|q| !next.quads.iter().any(|n| n.track == q.track)).count();
                unique.extend(next.quads.iter().map(|q| q.track));
                if next.quads.len() == expected.len() { first_full.get_or_insert(now); }
                scene = next;
            }
            let labels: Vec<_> = scene.quads.iter().map(|q| {
                let t = core.tracker.get(q.track).unwrap();
                let face = Shown { track: Some(t.id), pose: q.pose, width: q.width, height: q.height };
                let corners = face.corners().map(|p| eyes[0].project(p).unwrap());
                println!("{frame} projected {} {corners:?} texture {} {}", t.text, q.picture.width, q.picture.height);
                (t.text.as_str(), q.picture.leading_px as f32 * q.width / q.picture.width as f32 / t.placed.height)
            }).collect();
            println!("{frame} unique shown {} ended {ended} verified openings {checks} first full {first_full:?} final {labels:?}",unique.len());
            if original_address.is_some() {
                assert_eq!((checks,ended,unique.len()),(0,0,0),"no address may blink, show, or churn: {frame}");
            }
            let mut actual: Vec<_> = labels.iter().map(|(text,_)| *text).collect();
            actual.sort_unstable();
            if actual != expected || unique.len() != expected.len() || ended > 0 { failures.push(frame); }
        }
    }
    assert!(failures.is_empty(), "missing or interrupted board rows at {failures:?}");
}

#[test]
#[ignore = "requires ORBITERS_TRANSLATE_MODELS"]
fn independent_stereo_frames_retire_a_caption_until_its_new_words_hold() {
    for deliberate in [true,false] {
    for words in [
        ["Gate open","Gate open","Gate closed","Try again","Waterfall","Waterfall"],
        ["Platform 1","Platform 1","Platform 2","Platform 3","Platform 4","Platform 4"],
        ["Gate open","Gate open","Gate","Platform","Exit","Exit"],
    ] {
        let mut engine = engine();
        let mut core = Core::new(None, Box::new(Recording(Default::default())), Reader { target: "fr".into(), reads: vec![] });
        let mut original = None;
        for (i,word) in words.iter().enumerate() {
            let eyes = views(&head_at(0.001 * i as f32,0.)).map(|view| EyeView { size: [800.;2], ..view });
            let picture = draw_text(640,180,[235,228,210], &[Text { text: word.to_string(), at: [35.,32.], size: 78., colour: [20;3] }]);
            let sign = Sign { picture, pose: head_at(0.,0.), width: 1.5 };
            let sign = Sign { pose: compose(&sign.pose, &orbiters_translate::motion::moved_by([0.,0.,-2.])), ..sign };
            let pictures = eyes.map(|v| render_eye(&v,[800;2],&plain_room,std::slice::from_ref(&sign)));
            let look = Look { pair: pair(&pictures,eyes), area: [0,0,800,800], shown: &[], zoom: None };
            let settled: Vec<_> = original.and_then(|id| core.tracker.get(id)).map(|t| (t.placed,t.key.clone())).into_iter().collect();
            let (read,mut timings) = if deliberate {
                engine.read_checked_rows(&look,&settled,None)
            } else {
                engine.read_known_rows(&look,&[],None,&pipeline::exposed_spellings(&core.tracker,&look,&[]))
            }.unwrap();
            assert!(read.world.as_ref().unwrap().iter().any(|s| s.text == *word), "independent stereo reading of {word}");
            if i == 2 && deliberate { timings.verified_rows = original.into_iter().collect(); }
            let now = [0.,1.,11.,12.,13.,14.][i];
            let scene = core.follow(now,&look,read,timings,([0.,1.6,0.],[0.,0.,-1.]));
            let tr = core.tracker.tracks.iter().find(|t| t.text == *word).unwrap();
            assert_eq!(tr.settled(),i == 1 || i == 5);
            if i == 1 { original = Some(tr.id); }
            if i >= 2 {
                assert!(core.tracker.get(original.unwrap()).is_none());
                assert!(scene.quads.iter().all(|q| Some(q.track) != original));
            }
        }
    }
    }
}
