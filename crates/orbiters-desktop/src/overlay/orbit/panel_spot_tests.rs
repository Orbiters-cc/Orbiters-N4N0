use super::*;
use super::super::camera_track::{PANEL_CHEVRON, PANEL_X};
use crate::overlay::orbit::camera_track::{find, stereo_pose};

const WHOLE: [f32; 2] = [1620.0, 1800.0];
const UNIT: f32 = 0.288 / PANEL_SIZE[0];

fn at(x: f32, y: f32, z: f32) -> Matrix34 {
    Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]] }
}

fn quest() -> ([Mirror; 2], [Matrix34; 2]) {
    ([Mirror::whole_eye([-1.376, 0.839, -1.376, 0.9]), Mirror::whole_eye([-0.839, 1.376, -1.376, 0.9])], [at(-0.032, 0.0, 0.0), at(0.032, 0.0, 0.0)])
}

fn off_mm(a: &Matrix34, b: &Matrix34) -> f32 {
    (0..3).map(|i| (a.m[i][3] - b.m[i][3]).powi(2)).sum::<f32>().sqrt() * 1000.0
}

/// VRChat's own pictures of its panel (the sandbox, a Quest Pro's eyes), and where each eye's part lies in its whole.
const PICTURES: [(&str, [[f32; 2]; 2]); 8] = [
    ("cold-highlight", [[550., 900.], [0., 900.]]),
    ("camera-open-wheel", [[650., 650.], [180., 650.]]),
    ("camera-grab-move", [[650., 650.], [180., 650.]]),
    ("camera-stream-baseline", [[650., 650.], [180., 650.]]),
    ("close-open", [[500., 900.], [0., 900.]]),
    ("close-held", [[700., 800.], [150., 800.]]),
    ("mode-print", [[830., 570.], [350., 570.]]),
    ("mode-drone", [[830., 570.], [350., 570.]]),
];

/// A picture's two eyes, and the panel as the slow outline reading of both has it: its frame and how large a unit is.
fn picture(mode: &str, origins: [[f32; 2]; 2]) -> ([image::RgbaImage; 2], Matrix34, f32) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/sandbox");
    let (mirrors, eyes) = quest();
    let images = ["left", "right"].map(|eye| image::open(root.join(format!("{mode}-{eye}.png"))).unwrap().to_rgba8());
    let outline = [0, 1].map(|k| find(images[k].as_raw(), images[k].width() as usize, images[k].height() as usize, images[k].width() as usize * 4).unwrap().shifted(origins[k]));
    let (truth, unit, _) = stereo_pose(&outline[0], &outline[1], [WHOLE; 2], mirrors, eyes, &at(0.0, 0.0, 0.0)).unwrap();
    (images, truth, unit)
}

/// The X and the chevron as both eyes see them, against the panel's outline: the same places on every picture, and those this module solves with.
#[test]
fn where_the_glyphs_lie_on_the_panel() {
    let (mirrors, eyes) = quest();
    let mut sums = [[0f32; 3]; 2];
    let mut all = Vec::new();
    for (mode, origins) in PICTURES {
        let (images, truth, unit) = picture(mode, origins);
        let seen = [0, 1].map(|k| {
            let at = |on| project(&eyes[k], &mirrors[k], WHOLE, on_panel(&truth, unit, on)).unwrap();
            let (x, c) = (at(PANEL_X), at(PANEL_CHEVRON));
            let mut pairs = glyph_pairs(images[k].as_raw(), images[k].width() as usize, images[k].height() as usize, images[k].width() as usize * 4, false, [c[0] - x[0], c[1] - x[1]]);
            for at in pairs.iter_mut().flat_map(|p| [&mut p.x, &mut p.chevron]) {
                (at[0], at[1]) = (at[0] + origins[k][0], at[1] + origins[k][1]);
            }
            let far = |p: &GlyphPair| (p.x[0] - x[0]).hypot(p.x[1] - x[1]) + (p.chevron[0] - c[0]).hypot(p.chevron[1] - c[1]);
            pairs.into_iter().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap()
        });
        let into = undone(&truth);
        let places = [[seen[0].x, seen[1].x], [seen[0].chevron, seen[1].chevron]].map(|both| {
            // The point nearest both eyes' rays through it, on the panel.
            let mut rows = Vec::new();
            for k in 0..2 {
                let t = mirrors[k].tangent(both[k][0] / WHOLE[0], both[k][1] / WHOLE[1]);
                let i = undone(&eyes[k]).m;
                for (axis, s) in [(0, t[0]), (1, -t[1])] {
                    rows.push((std::array::from_fn(|c| i[axis][c] + s * i[2][c]), -(i[axis][3] + s * i[2][3])));
                }
            }
            let p = normal(&rows).unwrap();
            let on: [f32; 3] = std::array::from_fn(|i| into.m[i][3] + (0..3).map(|j| into.m[i][j] * p[j]).sum::<f32>());
            [on[0] / unit, -on[1] / unit, on[2] / unit]
        });
        println!("{mode}: X at {:.1?}, chevron at {:.1?}", places[0], places[1]);
        for (sum, place) in sums.iter_mut().zip(places) {
            for (s, v) in sum.iter_mut().zip(place) {
                *s += v / PICTURES.len() as f32;
            }
        }
        all.push((mode, places));
    }
    println!("mean: X at {:.1?}, chevron at {:.1?}", sums[0], sums[1]);
    for (mode, places) in all {
        for (place, says) in places.into_iter().zip([X_AT, CHEVRON_AT]) {
            assert!((place[0] - says[0]).abs() < 5.0 && (place[1] - says[1]).abs() < 5.0 && (place[2] - says[2]).abs() < 12.0, "{mode}: {place:.1?}, said {says:?}");
        }
    }
}

/// From wherever a hand's wrist puts the opening, up to 15 cm off, the panel is found on VRChat's own pictures within a few millimetres of what the
/// slow outline reading of the same pictures measures, or it is not found; never elsewhere.
#[test]
fn an_opening_laid_wrong_is_put_on_the_panel_of_real_pictures() {
    let (mirrors, eyes) = quest();
    let (mut all_found, mut wrong) = (0, Vec::new());
    let (mut asked, mut worst) = (0, 0f32);
    for (mode, origins) in PICTURES {
        let (images, truth, unit) = picture(mode, origins);
        let parts = [0, 1].map(|k| Part { rgba: images[k].as_raw(), width: images[k].width() as usize, height: images[k].height() as usize, from: origins[k], whole: WHOLE });
        let nudges = [[0.0; 3], [0.0, -0.107, 0.03], [0.0, 0.09, 0.0], [0.08, 0.0, 0.0], [-0.08, -0.05, 0.0], [0.0, 0.0, 0.08], [0.0, -0.05, -0.06]];
        for by in nudges {
            let mut frame = truth;
            for i in 0..3 {
                frame.m[i][3] += by[i];
            }
            asked += 1;
            // Its width is what VRChat's panel always is, not what these pictures measured.
            let began = Instant::now();
            let spot = locate(&parts, &eyes, &mirrors, &Expected { frame, unit: UNIT, faces: None });
            let ms = began.elapsed().as_secs_f32() * 1000.0;
            match spot {
                Ok(spot) => {
                    let off = off_mm(&spot.frame, &truth);
                    worst = worst.max(off);
                    all_found += 1;
                    println!("{mode} from {by:?}: {off:.1} mm off, {:.1} px, support {}, {ms:.0} ms, unit {:.1} %", spot.rms_px, spot.support, (unit / UNIT - 1.0) * 100.0);
                    if off >= 15.0 {
                        wrong.push(format!("{mode} from {by:?}: put {off:.0} mm from VRChat's panel"));
                    }
                }
                Err(why) => println!("{mode} from {by:?}: {why}, {ms:.0} ms"),
            }
        }
    }
    println!("{all_found} of {asked} found, {worst:.1} mm off at most");
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(all_found * 10 >= asked * 8, "{all_found} of {asked}");
}

/// A picture with no camera on it, or one eye's only: nothing is said.
#[test]
fn nothing_is_put_where_no_panel_shows() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/sandbox");
    let (mirrors, eyes) = quest();
    let image = image::open(root.join("close-open-left.png")).unwrap().to_rgba8();
    let blank = vec![40u8; image.as_raw().len()];
    let expected = Expected { frame: at(0.0, -0.15, -0.45), unit: UNIT, faces: None };
    let part = |rgba, from| Part { rgba, width: image.width() as usize, height: image.height() as usize, from, whole: WHOLE };
    assert!(locate(&[part(&blank, [500., 900.]), part(&blank, [0., 900.])], &eyes, &mirrors, &expected).is_err());
    assert!(locate(&[part(image.as_raw(), [500., 900.]), part(&blank, [0., 900.])], &eyes, &mirrors, &expected).is_err());
    // The same eye's picture given twice is no panel at any distance the eyes could see.
    assert!(locate(&[part(image.as_raw(), [500., 900.]), part(image.as_raw(), [500., 900.])], &eyes, &mirrors, &expected).is_err());
}

/// The owner's opening of 2026-12-23: the fit kept for the avatar was 107 mm below VRChat's panel. The place is solved from the glyphs' places, the
/// panel's turn with it, whatever the opening said.
#[test]
fn the_place_is_solved_with_the_turn_that_follows_from_it() {
    let (mirrors, eyes) = quest();
    let head = [0.0; 3];
    let truth = facing([-0.08, -0.12, -0.42], head);
    let glyphs = [0, 1].map(|k| {
        let on = |u| project(&eyes[k], &mirrors[k], WHOLE, glyph(&truth, UNIT, u)).unwrap();
        GlyphPair { x: on(X_AT), chevron: on(CHEVRON_AT), looks: 0.8, support: 2 }
    });
    for by in [[0.0, -0.107, 0.0], [0.06, 0.05, -0.05], [0.0; 3]] {
        let laid = facing(std::array::from_fn(|i| truth.m[i][3] + by[i]), head);
        let expected = Expected { frame: laid, unit: UNIT, faces: Some((head, at(0.0, 0.0, 0.0))) };
        let (frame, rms) = solve([&glyphs[0], &glyphs[1]], &eyes, &mirrors, [WHOLE; 2], &expected).unwrap();
        assert!(off_mm(&frame, &truth) < 0.5 && rms < 0.2, "from {by:?}: {:.2} mm, {rms} px", off_mm(&frame, &truth));
        assert!(crate::overlay::orbit::camera_reposition::turned_deg(&frame, &truth) < 0.1);
    }
}

/// One reading alone moves nothing; two of the same place do, two of different places do not.
#[test]
fn two_readings_must_agree() {
    let spot = |y: f32| Ok(Spot { frame: at(0.0, y, -0.4), rms_px: 1.0, moved_m: 0.1, support: 4 });
    let mut a = Agreeing::default();
    assert!(a.take(spot(0.1)).is_none());
    assert!(a.take(Err("none")).is_none());
    assert!(a.take(spot(0.15)).is_none(), "5 cm apart");
    assert!(a.take(spot(0.153)).is_some());
    assert_eq!((a.looks, a.refused), (4, Some("none")));
}

/// The fit that laid the owner's opening of 2026-12-23 over the panel: 98 mm, mostly down, under the 100 mm taken as a misreading. What his headset's
/// openings really measured stays.
#[test]
fn a_kept_measure_far_below_every_headset_s_opening_is_dropped() {
    use crate::camera_fits::Fit;
    let nudged = |nudge_m| Fit { nudge_m, ..Fit::HEADSET };
    assert!(!nudged([-0.0196, -0.0906, 0.0324]).sound());
    for real in [[-0.0053, 0.0165, -0.0264], [-0.0094, 0.0448, 0.0], [0.0, 0.075, 0.0], [0.0; 3]] {
        assert!(nudged(real).sound(), "{real:?}");
    }
    assert!(Fit { by_person: true, ..nudged([-0.0196, -0.0906, 0.0324]) }.sound(), "the person's own stays theirs");
}

/// The panel found while it lies where it opened: the copy goes there, and the fit kept lays the next opening of the same hand and head there.
#[test]
fn what_the_picture_showed_lays_the_next_opening() {
    use crate::overlay::orbit::camera_reckon::Reckon;
    use crate::camera_fits::Fit;
    let head = at(0.0, 1.6, 0.0);
    let wrist = at(-0.15, 1.35, -0.2);
    let mut reckon = Reckon::default();
    let laid = reckon.open_fitted(&head, &wrist, Some(&wrist), &Fit::HEADSET);
    let seen = facing([laid.m[0][3] + 0.01, laid.m[1][3] - 0.06, laid.m[2][3] + 0.02], [0.0, 1.6, 0.0]);
    let (before, fit) = reckon.found_where_opened(&seen).unwrap();
    assert!(off_mm(&before, &laid) < 0.1);
    assert!(off_mm(&reckon.lying().unwrap(), &seen) < 0.1);
    let fit = fit.expect("one VRChat's panel could have");
    let mut next = Reckon::default();
    let again = next.open_fitted(&head, &wrist, Some(&wrist), &fit);
    assert!(off_mm(&again, &seen) < 0.5 && crate::overlay::orbit::camera_reposition::turned_deg(&again, &seen) < 0.1);
}
