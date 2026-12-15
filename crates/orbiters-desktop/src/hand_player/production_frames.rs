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

#[test]
fn production_clipped_before_lift() {
    // Measured centre and axes from the upper edge, tag and ring
    // centres. The in-game window shows neither lower ring nor
    // the right corner. Preserve the last known orientation.
    let crop = paired_crop();
    let (s, c) = 20_f32.to_radians().sin_cos();
    for (image, x, y, z) in [
        (frame!("carry-track-game"), 0.01722, -0.24939, -0.33620),
        (frame!("carry-dev-game"), 0.00125, -0.24930, -0.33484),
    ] {
        let actual = Matrix34 { m: [[1., 0., 0., x], [0., c, s, y], [0., -s, c, z]] };
        for mm in [-25., -10., 0., 10., 25., 35.] {
            let mut prior = actual;
            prior.m[2][3] -= mm * 0.001;
            prior.m[1][3] += mm * 0.0004;
            let mut aim = Aim { key: LOCAL_VIDEO, width: 0.6, prior: Some(prior), prior_width: Some(0.6) };
            let find = |a| look_all(&image, CLIENT, &crop, &Matrix34::IDENTITY, &[a]);
            let found = find(aim);
            assert_eq!(found.len(), 1, "clipped at {mm} mm, x={x}");
            let (shift, turn) = apart(&actual, &found[0].1);
            println!("carry before lift {mm} mm -> {:.3} mm", shift * 1000.);
            assert!(shift < 0.002 && turn < 0.1);
            assert!(!found[0].4);
            aim.prior_width = Some(0.9);
            assert!(find(aim).is_empty());
        }
    }
}

#[test]
fn production_range_sweep() {
    // Real native-scale crops. No tag reading is possible with fewer
    // horizontal tag pixels than cells. Do not fit the nearby movie.
    for image in [frame!("far-frontfar-eye"), frame!("far-return")] {
        assert!(quad5::find_near_or_far(&image, 4, 4).is_empty());
    }
    let crop = paired_crop();
    let mut counts = [0; 13];
    let widths = [17, 40, 60, 80, 100, 120, 140, 160, 180, 200, 240, 280, 320];
    for p in [frame!("walk-0-game"), frame!("back-16-game"), frame!("turn-52-game"), frame!("reverse-52-game")] {
        let c = read(&p).corners();
        let width = (c[1][0] - c[0][0]).hypot(c[1][1] - c[0][1]);
        let original = image::GrayImage::from_raw(p.width as u32, p.height as u32, p.pixels).unwrap();
        for (i, target) in widths.into_iter().enumerate() {
            let ratio = target as f32 / width;
            let (w, h) = ((ratio * CLIENT[0]).round() as u32, (ratio * CLIENT[1]).round() as u32);
            let scaled = image::imageops::resize(&original, w, h, image::imageops::FilterType::Triangle);
            for shift in 0..4 {
                // Change phase relative to the 4px detector grid without
                // changing cell size or resolving a different video.
                let mut pixels = vec![0; (w*h) as usize];
                for (line, dst) in scaled.as_raw().chunks_exact(w as usize).zip(pixels.chunks_exact_mut(w as usize)) {
                    dst[shift..].copy_from_slice(&line[..w as usize-shift]);
                }
                let small = Luma { width: w as usize, height: h as usize, pixels };
                let aim = Aim { key: 3, width: 0.6, prior: None, prior_width: None };
                let hits = look_all(&small, [w as f32, h as f32], &crop, &Matrix34::IDENTITY, &[aim]);
                counts[i] += usize::from(!hits.is_empty());
            }
        }
    }
    println!("production range solved per 16 views {widths:?} {counts:?}");
    assert_eq!(counts[0], 0);
    assert_eq!(counts[12], 16);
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

/// Native-grid observations at either limit of the desktop crop. The
/// optical object is really present, even when the desktop has no tag.
pub(crate) fn visibility_planes() -> [Matrix34; 3] {
    static PLANES: std::sync::OnceLock<[Matrix34; 3]> = std::sync::OnceLock::new();
    *PLANES.get_or_init(|| {
        let eye = |image: Luma| {
            let aim = Aim { key: card_key(&read(&image)), width: 0.6, prior: None, prior_width: None };
            let hits = mirror_cards(&image, EYE, &Mirror::whole_eye(RAW), &Matrix34::IDENTITY, &[aim]);
            assert_eq!(hits.len(), 1);
            hits[0].1
        };
        let image = frame!("approach");
        let aim = Aim { key: card_key(&read(&image)), width: 0.6, prior: None, prior_width: None };
        let hits = look_all(&image, CLIENT, &paired_crop(), &Matrix34::IDENTITY, &[aim]);
        assert_eq!(hits.len(), 1);
        [eye(frame!("periphery")), eye(frame!("reverse-drop")), hits[0].1]
    })
}

#[test]
fn eye_first_reserves_the_same_bounded_pairing_opportunity() {
    // At cold Play two 200 ms mirror polls succeeded while the window
    // had no stable tag. Its first clear frames came after the head moved.
    let now = Instant::now();
    for delay in [0, 100, 200, 400, 600] {
        let mut pairing = Pairing::default();
        for ms in [0, 200] {
            assert!(pairing.reserve_eye(now + Duration::from_millis(ms), true, false));
        }
        let window = now + Duration::from_millis(delay);
        pairing.start(window);
        for ms in [0, 90, 180] {
            let at = window + Duration::from_millis(ms);
            assert!(pairing.due(at, false) && pairing.warming(at));
            pairing.last = Some(at);
        }
        assert!(!pairing.reserve_eye(now + Duration::from_millis(800), true, false));
    }
    let mut pairing = Pairing::default();
    assert!(!pairing.reserve_eye(now, false, false));
    assert!(!pairing.reserve_eye(now, true, true));
    assert!(!pairing.warming(now));
}

#[test]
fn production_missing_osc_clipped_reverse() {
    // Measured lower ring centres and sampled eye pose in the dropped-screen clips.
    let eye = Matrix34 { m: [
        [0.994522, 0.035751, -0.098225, -0.021825],
        [0., 0.939693, 0.342020, 1.65],
        [0.104528, -0.340147, 0.934545, 0.416655],
    ] };
    // Three ring centres, with the pitched solution selected against
    // the recorded room pose. The apparent bottom edge alone could
    // also come from an upright card about 8 cm too close.
    let mut prior = Matrix34 { m: [
        [0.990540, 0.078346, -0.112659, -0.062333],
        [0.000608, 0.818481, 0.574533, 1.441987],
        [0.137221, -0.569166, 0.810691, -0.328062],
    ] };
    let crop = paired_crop();
    for (image, left, right) in [
        (frame!("drop-before"), [422.3,241.7], [1034.3,250.9]),
        (frame!("drop-turn"), [510.3,225.9], [1110.3,257.7]),
        (frame!("drop-back"), [413.5,243.6], [1027.2,250.4]),
    ] {
        let aim = Aim { key: LOCAL_VIDEO, width: 0.6, prior: Some(prior), prior_width: Some(0.6) };
        let found = look_all(&image, CLIENT, &crop, &eye, &[aim]);
        assert_eq!(found.len(), 1, "failed to follow lower edge at {left:?}");
        prior = found[0].1;
        for (i, expected) in [(3, left), (2, right)] {
            let [u,v] = quad5::card::MARKS[i];
            let p = prior.m.map(|row| row[3]+row[0]*(u-0.5)*0.6+row[1]*(0.5-v)*0.6/quad5::card::ASPECT);
            let [x,y] = on_picture(p, &eye, &crop, CLIENT).unwrap();
            assert!((x-expected[0]).hypot(y-expected[1]) < 3., "ring {i} at {x},{y}, expected {expected:?}");
        }
    }
}

pub(crate) fn missing_osc_lift() -> [Matrix34; 2] {
    let (s,c) = 20_f32.to_radians().sin_cos();
    let eye = Matrix34 { m: [[1.,0.,0.,-0.032], [0.,c,s,1.65], [0.,-s,c,0.]] };
    // The upper-left/inner rings, top of the tag, QR and outer edge
    // constrain the initial pitched screen. For the cropped second read
    // transport only the measured controller rotation, never the shift.
    let mut prior = Matrix34 { m: [
        [0.999557,-0.011772,-0.027354,-0.01162],
        [0.025489,0.813148,0.581499,1.29759],
        [0.015398,-0.581938,0.813087,-0.23209],
    ] };
    let crop = paired_crop();
    let mut first = true;
    [frame!("grip-start"), frame!("grip-motion")].map(|image| {
        if !first {
            let (s,c) = (-1.445_f32).to_radians().sin_cos();
            for j in 0..3 {
                let (x,z) = (prior.m[0][j], prior.m[2][j]);
                prior.m[0][j] = c*x+s*z;
                prior.m[2][j] = -s*x+c*z;
            }
        }
        first = false;
        let aim = Aim { key: LOCAL_VIDEO, width: 0.6, prior: Some(prior), prior_width: Some(0.6) };
        let found = look_all(&image, CLIENT, &crop, &eye, &[aim]);
        assert_eq!(found.len(), 1);
        prior = found[0].1;
        prior
    })
}
