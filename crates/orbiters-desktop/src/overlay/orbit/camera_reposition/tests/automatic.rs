//! One-eye observability in the retained test-room films. A film has no right
//! eye and cannot certify a stereo vote, a world-space error, or a placement.
use super::*;

#[test]
fn the_complete_grab_pattern_finds_a_rolled_panel_but_four_corners_never_give_its_way_up() {
    let eye = eyes()[0];
    let mirror = mirrors()[0];
    let size = [3168.0, 3456.0];
    for roll in [0.0f32, 80.0, 150.0, 180.0] {
        let frame = with_rot(exp([0.3, -0.5, roll.to_radians()]), [0.12, -0.04, -0.5]);
        let (points, radius, _) = marks_predicted(&eye, &mirror, size, &frame, U4).unwrap();
        let discs = points.map(|at| Marker { at, radius_px: radius, dim: false });
        let recovered = grab_pattern(&discs, &mirror, &eye, size, U4).expect("five oriented discs");
        assert!(apart_m(&frame, &recovered) < 0.001 && turned_deg(&frame, &recovered) < 0.15);
        assert!(grab_pattern(&discs[..4], &mirror, &eye, size, U4).is_none());
        assert!(grab_pattern(&discs[..3], &mirror, &eye, size, U4).is_none());
        for hidden in 0..4 {
            let visible: Vec<_> = discs.iter().enumerate().filter(|(i, _)| *i != hidden).map(|(_, p)| *p).collect();
            if let Some(recovered) = grab_pattern(&visible, &mirror, &eye, size, U4) {
                assert!(apart_m(&frame, &recovered) < 0.001 && turned_deg(&frame, &recovered) < 0.15);
            }
        }
    }
}

#[test]
#[ignore = "requires the externally retained automatic pickup films and tracking records"]
fn replay_automatic_pickup_films() {
    use serde_json::Value;
    let folder = std::path::PathBuf::from(std::env::var("REPOSITION_FILMS").expect("film record folder"));
    let matrix = |v: &Value| Matrix34 { m: serde_json::from_value(v.clone()).unwrap() };
    let xy = |v: &Value| serde_json::from_value::<[f32; 2]>(v.clone()).unwrap();
    for trial in ["A01", "A02", "fresh-30", "fresh-30-repeat", "rel1-pickup", "rel1-release", "calibrated-0", "calibrated-1", "calibrated-2"] {
        let turns: Vec<Value> = serde_json::from_slice(&std::fs::read(folder.join(format!("{trial}.json"))).unwrap()).unwrap();
        for rel3 in [false, true] {
            let mut last: Option<(f64, Option<usize>, Matrix34)> = None;
            let mut local = 0;
            let mut guided = 0;
            let mut observed = 0;
            let mut seeds = 0;
            let mut histogram = [0; 6];
            let mut longest_run = 0;
            let mut run = 0;
            let mut last_holder = None;
            for row in &turns {
                let time = row["t"].as_f64().unwrap();
                let held = row["held"].as_u64().map(|n| n as usize);
                let unit = row["unit"].as_f64().unwrap() as f32;
                let eye = matrix(&row["eye"]);
                let belief = matrix(&row["panel"]);
                let hand = (!row["hand"].is_null()).then(|| matrix(&row["hand"]));
                let mirror = camera_track::Mirror { from: xy(&row["mirror"]["from"]), spans: xy(&row["mirror"]["spans"]) };
                let im = image::open(folder.join(row["image"].as_str().unwrap())).unwrap().into_rgba8();
                let size = [im.width() as f32, im.height() as f32];
                let part = Part { rgba: im.as_raw(), width: im.width() as usize, height: im.height() as usize, from: [0.0; 2], size, guided: false };
                let shot = |at| shot_in(part, mirror, eye, None, Some((at, unit)), || None);
                let usable = |s: &EyeShot| s.marks[ODD_MARK].is_some() && s.marks.iter().flatten().count() >= 4;
                let base = shot(belief);
                let coarse = search_discs(part, &mirror, &eye, (belief, unit), rel3);
                histogram[coarse.candidates.min(5)] += 1;
                let wide = coarse.frame.filter(|_| !coarse.three || coarse.edge_seed).map(|p| (p, shot(p)));
                let carried = last.filter(|(t, h, _)| time - t <= 0.30 && held == *h).map(|(_, _, frame)| {
                    let room = hand.map_or(frame, |h| then(&h, &frame));
                    (room, shot(room))
                });
                local += usize::from(usable(&base));
                guided += usize::from(carried.as_ref().is_some_and(|(_, s)| usable(s)) || usable(&base));
                let best = carried.into_iter().chain(std::iter::once((belief, base))).chain(wide)
                    .filter(|(_, s)| usable(s)).max_by_key(|(_, s)| s.marks.iter().flatten().count());
                if let Some((origin, s)) = best {
                    observed += 1;
                    // Conditional search diagnostic only. At a known width, one eye
                    // can suggest where to look in the next image. Never synthesize
                    // the missing second eye or put this result into the vote path.
                    if let Ok((pose, _, rms)) = fit::solve_marks(&[(eye, mirror, size, s.marks)], &origin, unit, false) {
                        if rms < 1.0 {
                            last = Some((time, held, hand.map_or(pose, |h| then(&undone(&h), &pose))));
                            seeds += 1;
                            if held != last_holder { run = 0; }
                            run += 1;
                            longest_run = longest_run.max(run);
                            last_holder = held;
                            continue;
                        }
                    }
                }
                run = 0;
            }
            println!("FILM rel3={rel3} {trial} frames={} ringed_0_1_2_3_4_5plus={histogram:?} local={local} conditional_carried={guided} visible_with_wide={observed} mono_seeds={seeds} longest_run={longest_run} stereo_placements=unobservable", turns.len());
        }
    }
}
