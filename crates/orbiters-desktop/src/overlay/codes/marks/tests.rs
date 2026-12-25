use super::*;
use orbiters_translate::geometry::{rotation, Mirror, IDENTITY};

const SIZE: [f32; 2] = [1620.0, 1800.0];

/// The left eye at the origin, looking along -Z; the middle of its picture is read.
fn view() -> EyeView {
    EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: SIZE }
}

fn seen(read: Vec<Read>) -> Look {
    Look { view: view(), area: [360, 400, 900, 1000], read }
}

fn spot(at: [f32; 3]) -> Spot {
    Spot { pose: rotation([0.0, 1.0, 0.0], 0.0, at), side: 0.4 }
}

fn read(url: &str, at: Option<[f32; 3]>) -> Read {
    Read { url: url.into(), spot: at.map(spot) }
}

const A: &str = "https://orbiters.cc/a?x=1";
const B: &str = "https://example.org/b";

#[test]
fn a_code_read_and_placed_is_marked_until_it_is_no_longer_read() {
    let mut marks = Marks::default();
    marks.looked(0.0, &seen(vec![read(A, None)]));
    assert!(marks.all().is_empty(), "no place, no mark");
    marks.looked(0.5, &seen(vec![read(A, Some([0.0, 0.0, -2.0]))]));
    assert_eq!((marks.all().len(), marks.all()[0].host.as_str()), (1, "orbiters.cc"));
    let id = marks.all()[0].id;
    // Read again without being placed: the same mark. A look or two that miss it: still there.
    marks.looked(1.0, &seen(vec![read(A, None)]));
    marks.looked(1.5, &seen(vec![]));
    marks.looked(2.0, &seen(vec![]));
    assert!(marks.get(id).is_some());
    marks.looked(2.5, &seen(vec![read(A, None)]));
    // Taken down: looked at for four seconds and not read.
    let mut now = 3.0;
    while now < 6.9 {
        marks.looked(now, &seen(vec![]));
        assert!(marks.get(id).is_some(), "at {now} s");
        now += 0.5;
    }
    marks.looked(7.0, &seen(vec![]));
    assert!(marks.all().is_empty());
}

#[test]
fn a_code_looked_away_from_stays_a_while_and_no_longer() {
    let mut marks = Marks::default();
    marks.looked(0.0, &seen(vec![read(A, Some([0.0, 0.0, -2.0]))]));
    // The person looks elsewhere: looks that could not see it say nothing of it.
    let away = Look { view: EyeView { eye: rotation([0.0, 1.0, 0.0], 2.0, [0.0; 3]), ..view() }, area: [360, 400, 900, 1000], read: vec![] };
    for k in 1..36 {
        marks.looked(f64::from(k) * 0.5, &away);
    }
    assert_eq!(marks.all().len(), 1);
    marks.expire(KEPT_FOR_S + 0.1);
    assert!(marks.all().is_empty());
}

/// Measured again nearly where it is, a mark does not tremble; nearer and surer, it moves.
#[test]
fn a_mark_moves_only_for_a_difference_that_shows() {
    let mut marks = Marks::default();
    marks.looked(0.0, &seen(vec![read(A, Some([0.0, 0.0, -2.0]))]));
    marks.looked(1.0, &seen(vec![read(A, Some([0.01, 0.0, -2.02]))]));
    assert_eq!(marks.all()[0].spot, spot([0.0, 0.0, -2.0]));
    marks.looked(2.0, &seen(vec![read(A, Some([0.05, 0.0, -2.1]))]));
    assert_eq!(marks.all()[0].spot, spot([0.05, 0.0, -2.1]));
}

/// The same link on two posters: the mark does not jump between them; once the first is gone from view, it goes to the second.
#[test]
fn one_link_on_two_posters_keeps_the_first() {
    let mut marks = Marks::default();
    marks.looked(0.0, &seen(vec![read(A, Some([-0.8, 0.0, -2.0]))]));
    marks.looked(1.0, &seen(vec![read(A, Some([0.8, 0.0, -2.0]))]));
    assert_eq!(marks.all()[0].spot, spot([-0.8, 0.0, -2.0]));
    marks.looked(3.5, &seen(vec![read(A, Some([0.8, 0.0, -2.0]))]));
    assert_eq!(marks.all()[0].spot, spot([0.8, 0.0, -2.0]));
    assert_eq!(marks.all().len(), 1);
}

#[test]
fn three_marks_at_most_those_read_last() {
    let mut marks = Marks::default();
    for (k, url) in [A, B, "https://c.example/", "https://d.example/"].iter().enumerate() {
        marks.looked(k as f64, &seen(vec![read(url, Some([k as f32 * 0.5 - 1.0, 0.0, -3.0]))]));
    }
    let shown: Vec<&str> = marks.all().iter().map(|m| m.host.as_str()).collect();
    assert_eq!(shown, ["d.example", "c.example", "example.org"]);
    marks.clear();
    assert!(marks.all().is_empty());
}

#[test]
fn the_host_said_is_the_site_that_opens() {
    assert_eq!(host("https://orbiters.cc/a/b?c#d"), "orbiters.cc");
    assert_eq!(host("http://example.org:8080"), "example.org:8080");
    assert_eq!(shown_host("orbiters.cc"), "orbiters.cc");
    // A long one keeps its end: that is whose it is.
    let long = shown_host("a-login-page-that-looks-like.yours.but-is.someone-else.example");
    assert!(long.ends_with("someone-else.example") && long.chars().count() == 28 && long.starts_with('\u{2026}'), "{long}");
}

/// A code hung sideways or upside down has its words upright all the same, on the same face, in the same place.
#[test]
fn a_turned_code_has_its_words_upright() {
    for quarter in 0..4 {
        let pose = rotation([0.0, 0.0, 1.0], quarter as f32 * std::f32::consts::FRAC_PI_2 + 0.1, [0.3, 1.5, -2.0]);
        let placed = Placed { pose, width: 0.4, height: 0.42, measured: true, distance: 2.5 };
        let spot = Spot::of(&placed, [0.0, 1.0, 0.0]);
        assert!(geometry::axis(&spot.pose, 1)[1] > 0.99);
        assert!(geometry::axis(&spot.pose, 2)[2] > 0.99);
        assert_eq!(geometry::origin(&spot.pose), [0.3, 1.5, -2.0]);
        assert!((spot.side - 0.41).abs() < 1e-5);
    }
}

#[test]
fn the_capsule_reads_from_afar_and_stays_small_near() {
    // The least of it beside the code; larger the further, never past its bound; by steps, so a step aside paints nothing.
    assert_eq!(tall(1.0, 0.5), LEAST_TALL);
    assert!(tall(0.4, 4.0) > tall(0.4, 2.0));
    assert!(tall(0.1, 30.0) <= 1.4);
    assert_eq!(tall(0.4, 3.0), tall(0.4, 3.05));
}

#[test]
fn a_mark_s_parts_stay_in_its_picture_and_off_the_code() {
    let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(PX[0] as f32, PX[1] as f32));
    for tall in [LEAST_TALL, 0.4, 0.9, 1.4] {
        for long in [3.0, 6.0, 9.0] {
            let at = layout(tall, long);
            assert!(all.contains_rect(at.code.expand(at.code.width() * (OUTSIDE + STROKE))), "{tall} {long}: {:?}", at.code);
            assert!(all.contains_rect(at.capsule), "{tall} {long}: {:?}", at.capsule);
            assert!((at.capsule.width() / at.capsule.height() - long).abs() < 0.01);
            assert!(at.capsule.top() > at.code.expand(at.code.width() * OUTSIDE).bottom());
            // On its overlay the code's clear middle lies on the code, at its size.
            let here = Matrix34::IDENTITY;
            let (pose, width) = at.overlay(&here, 0.5);
            let k = width / PX[0] as f32;
            let middle = [pose.m[0][3] + (at.code.center().x - PX[0] as f32 / 2.0) * k, pose.m[1][3] - (at.code.center().y - PX[1] as f32 / 2.0) * k];
            assert!(middle[0].abs() < 1e-4 && middle[1].abs() < 1e-4 && (at.code.width() * k - 0.5).abs() < 1e-4);
            // And a laser meets both the code and the capsule.
            let target = at.target(&here, 0.5);
            assert!(target.width >= 0.5 && target.height > 0.5);
        }
    }
}

/// A marked code still reads: its mark is seen by the next look, which must not lose it for it.
#[test]
fn a_mark_does_not_hide_its_code() {
    let host = "orbiters.cc";
    let mut canvas = crate::overlay::Canvas::with_shared(crate::overlay::SharedCtx::new(), PX[0], PX[1], 1.0);
    let mut at = layout(0.3, 4.0);
    for pointed in [false, true] {
        for _ in 0..2 {
            canvas.paint(0.0, |p| {
                at = layout(0.3, long(p, host));
                paint(p, &at, host, pointed);
            });
        }
        let pixels = canvas.pixels();
        let [w, h] = PX.map(|v| v as usize);
        let code = qrcode::QrCode::new(b"https://orbiters.cc").unwrap();
        let (n, colors) = (code.width(), code.to_colors());
        let module = at.code.width() / n as f32;
        // The poster under it: white well past the code, and over that the mark as SteamVR lays it.
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let (mx, my) = ((x as f32 + 0.5 - at.code.left()) / module, (y as f32 + 0.5 - at.code.top()) / module);
                let dark = mx >= 0.0 && my >= 0.0 && (mx as usize) < n && (my as usize) < n && colors[my as usize * n + mx as usize] == qrcode::Color::Dark;
                let under = if dark { 20.0 } else { 235.0 };
                let i = (y * w + x) * 4;
                let through = 1.0 - pixels[i + 3] as f32 / 255.0;
                for c in 0..3 {
                    out[i + c] = (pixels[i + c] as f32 + under * through).min(255.0) as u8;
                }
                out[i + 3] = 255;
            }
        }
        let mut looks = orbiters_qr::Looks::every();
        let frame = orbiters_qr::Pixels { width: w, height: h, stride: w * 4, data: &out, bgra: false };
        let reading = looks.read(&looks.copy(&frame));
        assert_eq!(reading.codes, ["https://orbiters.cc"], "pointed at: {pointed}");
        // And something of it shows: the ticks and the capsule.
        assert!(pixels.chunks_exact(4).filter(|p| p[3] > 100).count() > 4000);
    }
}
