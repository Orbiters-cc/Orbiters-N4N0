//! Replay of the 1.0.29 stand-in. See fixtures/production/README.md.
use super::*;
use std::time::Duration;

const RAW: [f32; 4] = [-1.376, 0.839, -1.376, 0.900];
const CLIENT: [f32; 2] = [1280., 720.];
const EYE: [f32; 2] = [1584., 1728.];

fn picture(data: &[u8]) -> Luma {
    let grey = image::load_from_memory(data).unwrap().to_luma8();
    Luma { width: grey.width() as usize, height: grey.height() as usize, pixels: grey.into_raw() }
}

macro_rules! frame {
    ($name:literal) => {
        picture(include_bytes!(concat!("fixtures/production/", $name, ".png")))
    };
}

fn read(p: &Luma) -> quad5::Found {
    let mut cards = quad5::find_near_or_far(p, 4, 4);
    assert_eq!(cards.len(), 1);
    cards.remove(0)
}

fn paired_crop() -> Mirror {
    static CROP: std::sync::OnceLock<Mirror> = std::sync::OnceLock::new();
    *CROP.get_or_init(calibrate)
}

fn calibrate() -> Mirror {
    let mirror = Mirror::whole_eye(RAW);
    let initial = Mirror::window(RAW, 16. / 9., 0.716, [0.; 2]);
    let first = (read(&frame!("start-13-game")), read(&frame!("start-13-eye")));
    let last = (read(&frame!("start-16-game")), read(&frame!("start-16-eye")));
    let moving = (read(&frame!("start-18-game")), read(&frame!("start-18-eye")));
    let mut calibration = Calibration::default();
    let start = Instant::now();
    let mut observe =
        |ms, pair: &(quad5::Found, quad5::Found)| calibration.observe(start + Duration::from_millis(ms), (&pair.0, CLIENT), (&pair.1, EYE), &mirror, &initial);
    // The clips sample every 250 ms and frames 14-15 weren't saved.
    // Model one intervening steady poll using the first image again.
    assert!(observe(0, &first).is_none());
    assert!(observe(0, &first).is_none());
    assert!(observe(180, &first).is_none());
    let crop = observe(745, &last).expect("the clipped stationary pair calibrates before playback");
    assert!(observe(1241, &moving).is_none());
    println!("production crop {:?} {:?}", crop.from, crop.spans);
    crop
}

#[test]
fn production_pre_roll_projects_a_different_view() {
    let crop = paired_crop();
    let mirror = Mirror::whole_eye(RAW);
    for (game, eye) in [(frame!("start-20-game"), frame!("start-20-eye")), (frame!("start-21-game"), frame!("start-21-eye"))] {
        let (game, eye) = (read(&game), read(&eye));
        for (c, e) in game.marks.into_iter().zip(eye.marks) {
            let [x, y] = c.unwrap();
            let t = crop.tangent(x / CLIENT[0], y / CLIENT[1]);
            let p = e.unwrap();
            let [dx, dy]: [f32; 2] = std::array::from_fn(|i| (t[i] - mirror.from[i]) * EYE[i] / mirror.spans[i] - p[i]);
            println!("production held-out disc {:.2} px", dx.hypot(dy));
            // Three pixels is the 0.003 tangent repeatability bound
            // (just over two eye pixels) plus subpixel resampling.
            assert!(dx.hypot(dy) < 3.);
        }
    }
}

#[test]
fn production_clear_frames() {
    let crop = paired_crop();
    let mut total = 0;
    let mut placed = 0;
    let mut check = |name, picture: Luma| {
        let tags = quad5::find_near_or_far(&picture, 4, 4);
        let aim = Aim { key: 3, width: 0.6, prior: None, prior_width: None };
        let got = look_all(&picture, CLIENT, &crop, &Matrix34::IDENTITY, &[aim]).into_iter().next();
        println!(
            "production {name} tags {:?} result {:?}",
            tags.iter().map(|c| (card_key(c), c.marks_found())).collect::<Vec<_>>(),
            got.as_ref().map(|r| (r.2, r.4))
        );
        total += 1;
        placed += usize::from(got.is_some());
    };
    macro_rules! check { ($($name:literal),*) => { $(check($name, frame!($name));)* }; }
    check!(
        "start-13-game",
        "start-16-game",
        "start-18-game",
        "start-20-game",
        "start-21-game",
        "start-22-game",
        "walk-0-game",
        "walk-14-game",
        "walk-16-game",
        "walk-18-game",
        "walk-21-game",
        "walk-52-game",
        "back-16-game",
        "back-52-game",
        "turn-52-game",
        "reverse-52-game",
        "grab-21-game",
        "grab-32-game",
        "grab-40-game",
        "grab-52-game"
    );
    assert_eq!(placed, total);
}

#[test]
fn production_sideways() {
    let image = frame!("coldside-16-eye");
    let tags = quad5::find_near_or_far(&image, 4, 4);
    println!("production side tags {:?}", tags.iter().map(|c| (card_key(c), c.marks_found(), c.corners())).collect::<Vec<_>>());
    let aim = Aim { key: 27, width: 0.6, prior: None, prior_width: None };
    assert!(look_all(&frame!("coldside-16-game"), CLIENT, &paired_crop(), &Matrix34::IDENTITY, &[aim]).is_empty());
    let poses = mirror_cards(&image, EYE, &Mirror::whole_eye(RAW), &Matrix34::IDENTITY, &[aim]);
    assert_eq!(poses.len(), 1);
    // Three independently measured disc centres, including the two
    // farthest from the tag where extrapolation error is highest.
    for (i, p) in [(1, [1151.83, 448.38]), (2, [988.29, 714.65]), (4, [1003.85, 486.17])] {
        let pose = poses[0].1;
        let [u, v] = quad5::card::MARKS[i];
        let q = std::array::from_fn(|j| pose.m[j][3] + pose.m[j][0] * (u - 0.5) * 0.6 + pose.m[j][1] * (0.5 - v) * 0.6 / quad5::card::ASPECT);
        let xy = on_picture(q, &Matrix34::IDENTITY, &Mirror::whole_eye(RAW), EYE).unwrap();
        let error = (xy[0] - p[0]).hypot(xy[1] - p[1]);
        println!("production side ring {i} error {error:.2} px");
        assert!(error < 3.);
    }
}

/// Frame 32 straddles the release. Frames 40 and 52 are independently
/// exposed stationary frames, 486 and 1,351 ms after the grip was released.
pub(crate) fn released() -> [Matrix34; 3] {
    let crop = paired_crop();
    let aim = Aim { key: 3, width: 0.6, prior: None, prior_width: None };
    [frame!("grab-32-game"), frame!("grab-40-game"), frame!("grab-52-game")].map(|image| {
        let placed = look_all(&image, CLIENT, &crop, &Matrix34::IDENTITY, &[aim]);
        assert_eq!(placed.len(), 1);
        let pose = placed[0].1;
        let mut slipped = pose;
        slipped.m[0][3] += 33. * -pose.m[2][3] * 2.215 / EYE[0];
        slipped.m[1][3] += 47. * -pose.m[2][3] * 2.276 / EYE[1];
        let guided = Aim { prior: Some(slipped), prior_width: Some(aim.width), ..aim };
        let actual = look_all(&image, CLIENT, &crop, &Matrix34::IDENTITY, &[guided]);
        assert_eq!(actual.len(), 1);
        assert!(apart(&pose, &actual[0].1).0 < 0.002);
        let pose = actual[0].1;
        // The clipped right and top edges cannot be used as ground truth.
        // Check the two measured ring centres instead.
        for (i, expected) in [(3, [80.23, 601.66]), (4, [799.45, 124.33])] {
            let [u, v] = quad5::card::MARKS[i];
            let p = std::array::from_fn(|j| pose.m[j][3] + pose.m[j][0] * (u - 0.5) * 0.6 + pose.m[j][1] * (0.5 - v) * 0.6 / quad5::card::ASPECT);
            let xy = on_picture(p, &Matrix34::IDENTITY, &crop, CLIENT).unwrap();
            let error = (xy[0] - expected[0]).hypot(xy[1] - expected[1]);
            println!("production release ring {i} error {error:.2} px");
            assert!(error < 3.);
        }
        pose
    })
}

#[test]
fn production_drop() {
    let [_, first, last] = released();
    let (shift, turn) = apart(&first, &last);
    assert!(shift < 0.002 && turn < 0.3);
}

#[test]
fn pairing_has_a_deadline_and_can_retry_before_acquisition() {
    let now = Instant::now();
    let mut pairing = Pairing::default();
    for ms in (0..=1_000).step_by(10) {
        let at = now + Duration::from_millis(ms);
        if pairing.due(at, false) {
            pairing.start(at);
            pairing.last = Some(at);
        }
        assert_eq!(pairing.warming(at), ms < 800);
    }
    assert!(pairing.due(now + Duration::from_millis(1100), false));
    assert!(!pairing.due(now + Duration::from_millis(1100), true));
}
