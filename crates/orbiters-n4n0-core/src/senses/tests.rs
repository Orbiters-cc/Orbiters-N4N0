use super::*;

const LOW: Feel = Feel::Level { of: Measure::Frames, side: Side::Under, limit: 20, seconds: 10 };

fn wants(feels: &[Feel]) -> Senses {
    let mut s = Senses::default();
    s.want(feels.iter().cloned());
    s
}

/// `fps` for `seconds`, from `from` (ms): what was felt, and when (s).
fn run(s: &mut Senses, from: &mut i64, seconds: u32, fps: impl Fn(u32) -> u32) -> Vec<(i64, Felt)> {
    let mut felt = Vec::new();
    for i in 0..seconds {
        *from += 1_000;
        let frames = fps(i);
        felt.extend(s.second(*from, Second { span_ms: 1_000, frames, longest_ms: 1_000 / frames.max(1) }).into_iter().map(|f| (*from / 1_000, f)));
    }
    felt
}

#[test]
fn a_low_frame_rate_is_felt_once_and_again_only_after_it_clearly_ended() {
    let (mut s, mut t) = (wants(&[LOW]), 0);
    assert_eq!(s.needs(), Needs { frames: true, ..Default::default() });
    // The owner's evenings: 17 to 38 frames a second, here and there one second under the limit.
    assert!(run(&mut s, &mut t, 120, |i| [31, 24, 38, 17, 28, 19][i as usize % 6]).is_empty());
    assert_eq!(s.now(t, &LOW), Some(false));
    let felt = run(&mut s, &mut t, 30, |i| [17, 18, 16][i as usize % 3]);
    assert_eq!(felt.len(), 1, "{felt:?}");
    // Not at its first slow second, nor long after ten of them.
    assert!((125..=130).contains(&felt[0].0), "{felt:?}");
    assert!((17..20).contains(&felt[0].1.value.unwrap()), "{felt:?}");
    assert_eq!(s.now(t, &LOW), Some(true));
    // Around the number it stays felt, and is not felt anew.
    assert!(run(&mut s, &mut t, 300, |i| [19, 21, 20, 22, 18][i as usize % 5]).is_empty());
    assert_eq!(s.now(t, &LOW), Some(true));
    assert!(run(&mut s, &mut t, 20, |_| 30).is_empty());
    assert_eq!(s.now(t, &LOW), Some(false));
    assert_eq!(run(&mut s, &mut t, 20, |_| 15).len(), 1);
}

#[test]
fn a_world_that_loads_and_its_first_seconds_are_no_low_frame_rate_and_no_freeze() {
    let lag = Feel::LAG;
    let (mut s, mut t) = (wants(&[LOW, lag.clone()]), 0);
    assert!(run(&mut s, &mut t, 30, |_| 30).is_empty());
    // VRChat freezes as it leaves, and its log says so a moment later.
    t += 1_000;
    assert!(s.second(t, Second { span_ms: 2_500, frames: 1, longest_ms: 2_400 }).is_empty());
    s.aside(t + 900, true);
    assert!(run(&mut s, &mut t, 40, |_| 2).is_empty());
    assert_eq!((s.now(t, &LOW), s.shown(t)), (None, (None, None)));
    s.aside(t, false);
    assert!(run(&mut s, &mut t, 9, |_| 3).is_empty(), "everyone's avatar comes in");
    assert!(run(&mut s, &mut t, 12, |_| 30).is_empty());
    assert_eq!(s.now(t, &LOW), Some(false));
    // A new world that is slow is felt anew.
    assert_eq!(run(&mut s, &mut t, 15, |_| 12).len(), 1);
    s.aside(t, true);
    s.aside(t, false);
    assert_eq!(run(&mut s, &mut t, 25, |_| 12).len(), 1);
}

#[test]
fn a_freeze_is_felt_once_with_how_long_it_was() {
    let long = Feel::Hitch { ms: 3_000 };
    let mut s = wants(&[Feel::LAG, long.clone()]);
    let mut t = 0;
    assert!(run(&mut s, &mut t, 5, |_| 20).is_empty());
    let mut felt = Vec::new();
    // It goes on over three seconds of the clock, then ends.
    for longest in [1_200, 2_200, 3_200, 3_400, 50, 50, 50, 50, 50] {
        t += 1_000;
        felt.extend(s.second(t, Second { span_ms: 1_000, frames: 1, longest_ms: longest }));
    }
    assert_eq!(felt.iter().map(|f| f.feel.clone()).collect::<Vec<_>>(), [Feel::LAG, long]);
    assert!(felt[0].value >= Some(2_200) && felt[1].value == Some(3_400), "{felt:?}");
    // The next one is another.
    t += 1_000;
    let mut again = s.second(t, Second { span_ms: 1_600, frames: 9, longest_ms: 1_100 });
    again.extend(run(&mut s, &mut t, 4, |_| 20).into_iter().map(|f| f.1));
    assert_eq!(again, [Felt { feel: Feel::LAG, value: Some(1_100) }]);
}

#[test]
fn a_slow_ping_is_the_usual_echo_not_one_of_them() {
    let slow = Feel::SLOW;
    let mut s = wants(std::slice::from_ref(&slow));
    assert_eq!(s.needs(), Needs { echo_ms: Some(ECHO_MS), ..Default::default() });
    let mut t = 0;
    let mut send = |s: &mut Senses, all: &[Option<u32>]| {
        all.iter().flat_map(|e| { t += 2_000; s.echo(t, *e) }).collect::<Vec<_>>()
    };
    assert!(send(&mut s, &[Some(12), Some(900), Some(14), Some(11), Some(13), None, Some(12), Some(400), Some(12), Some(15)]).is_empty());
    let felt = send(&mut s, &[Some(220), Some(260), Some(240), Some(230), Some(250), Some(240)]);
    assert_eq!(felt.len(), 1, "{felt:?}");
    assert!(send(&mut s, &[Some(160), Some(140), Some(155), Some(145), Some(150), Some(160), Some(140), Some(152)]).is_empty());
    assert_eq!(s.now(t, &slow), Some(true));
}

#[test]
fn a_connection_that_never_answered_is_not_known_and_one_that_stops_is_silent() {
    let mut s = wants(&[Feel::SILENT, Feel::SLOW]);
    let mut t = 0;
    for _ in 0..60 {
        t += 1_000;
        assert!(s.echo(t, None).is_empty(), "echoes are not let through here");
    }
    assert_eq!((s.now(t, &Feel::SILENT), s.now(t, &Feel::SLOW)), (None, None));
    let mut felt = Vec::new();
    for took in [Some(20); 12].into_iter().chain([None; 12]) {
        t += 1_000;
        felt.extend(s.echo(t, took).into_iter().map(|f| f.feel));
    }
    assert_eq!(felt, [Feel::SILENT, Feel::SLOW]);
    assert_eq!(s.now(t, &Feel::SILENT), Some(true));
    t += 1_000;
    assert!(s.echo(t, Some(20)).is_empty());
    assert_eq!(s.now(t, &Feel::SILENT), Some(false));
    // The computer slept: nobody listened for an answer meanwhile.
    t += 3_600_000;
    assert!(s.echo(t, None).is_empty());
    assert_eq!(s.now(t, &Feel::SILENT), None);
}

#[test]
fn nothing_is_measured_or_kept_that_no_flow_wants() {
    let mut s = wants(&[LOW, Feel::SILENT, Feel::Dropped]);
    let mut t = 0;
    run(&mut s, &mut t, 20, |_| 10);
    s.echo(t, Some(5));
    assert_eq!(s.dropped().len(), 1);
    // One more, and what is known of the others stays.
    s.want([LOW, Feel::LAG]);
    assert_eq!(s.now(t, &LOW), Some(true));
    assert_eq!((s.needs().echo_ms, s.dropped()), (None, vec![]));
    assert!(s.echoes.is_empty());
    s.want([]);
    assert_eq!(s.needs(), Needs::default());
    assert!(s.seconds.is_empty() && s.now(t, &LOW).is_none());
}

#[test]
fn the_meter_counts_frames_and_the_longest_time_without_one() {
    // 33 frames a second for 3 s, read every 200 ms; then nothing for 2.6 s, then on.
    let mut starts: Vec<f64> = (0..100).map(|i| 500.0 + f64::from(i) * 0.03).collect();
    let end = *starts.last().unwrap();
    starts.extend((0..60).map(|i| end + 2.6 + f64::from(i) * 0.03));
    let (mut m, mut now, mut next, mut out) = (Meter::default(), 500.0, 0, Vec::new());
    while next < starts.len() {
        now += 0.2;
        while next < starts.len() && starts[next] <= now - 0.03 {
            m.frame(starts[next]);
            next += 1;
        }
        out.extend(m.take(now));
    }
    assert!(out[..2].iter().all(|s| (32..=34).contains(&(s.frames * 1_000 / s.span_ms)) && s.longest_ms == 30), "{out:?}");
    let longest = out.iter().map(|s| s.longest_ms).max().unwrap();
    assert_eq!(longest, 2_600, "{out:?}");
    // Known while it goes on, not only once it is over.
    assert!(out.iter().any(|s| s.frames == 0 && (1_000..2_600).contains(&s.longest_ms)), "{out:?}");
    let (span, frames) = out.iter().fold((0, 0), |(a, b), s| (a + s.span_ms, b + s.frames));
    assert!((span as i64 - 7_000).abs() < 1_100 && frames <= 159, "{span} {frames}");
    m.stop();
    assert_eq!(m.take(now + 5.0), None);
}

#[test]
fn what_is_offered_first_can_be_kept_and_reads_as_a_sentence() {
    for feel in [Feel::LOW, Feel::SLOW, Feel::LAG, Feel::SILENT, Feel::Dropped] {
        assert_eq!(feel.problem(), None, "{feel:?}");
        let kept = serde_json::to_string(&feel).unwrap();
        assert_eq!(serde_json::from_str::<Feel>(&kept).unwrap(), feel, "{kept}");
        assert_eq!(feel.checks().is_empty(), !feel.lasts());
    }
    let says = |f: &Feel| crate::flows::plain(&f.says());
    assert_eq!(says(&Feel::LOW), "When VRChat runs under 15 frames a second for 10 s");
    assert_eq!(says(&Feel::SLOW), "When my connection's ping is over 150 ms for 10 s");
    assert_eq!(says(&Feel::Hitch { ms: 1_500 }), "When VRChat freezes for 1.5 s");
    for wrong in [Feel::Level { of: Measure::Frames, side: Side::Under, limit: 0, seconds: 10 }, Feel::Hitch { ms: 20 }, Feel::Stall { seconds: 1 }] {
        assert!(wrong.problem().is_some(), "{wrong:?}");
    }
}

#[test]
fn a_phrase_is_listened_for_only_when_its_flow_may_hear_it_and_starts_it_once() {
    let said = |list: &[&str], while_muted, without_vrchat| Feel::Said { phrases: list.iter().map(|p| p.to_string()).collect(), while_muted, without_vrchat };
    let (lights, always, closed) = (said(&["lights off", " turn off the light ", ""], false, false), said(&["help me"], true, false), said(&["start VRChat"], false, true));
    let mut s = Senses::default();
    s.want([lights.clone(), always.clone(), closed.clone()]);
    assert_eq!(s.phrases(true, false), ["lights off", "turn off the light", "help me", "start VRChat"]);
    assert_eq!(s.phrases(true, true), ["help me"], "muted in VRChat");
    assert_eq!(s.phrases(false, true), ["start VRChat"], "VRChat closed, where nobody is muted");
    let felt = s.heard(&["turn off the light".into(), "lights off".into()], true, false);
    assert_eq!(felt, [Felt { feel: lights.clone(), value: None }], "two ways to say it in one breath start it once");
    assert!(s.heard(&["lights off".into()], true, true).is_empty(), "heard as they muted themselves");
    assert_eq!(s.needs(), Needs::default());
    s.want([]);
    assert!(s.phrases(true, false).is_empty());

    assert_eq!(orbiters_i18n::in_language(orbiters_i18n::Language::En, || crate::flows::plain(&lights.says())), "When I say “lights off” or 1 other");
    assert!(lights.problem().is_none() && !lights.lasts());
    for wrong in [&["", " "][..], &["?!"], &["おやすみ"], &[&"long ".repeat(30)]] {
        assert!(said(wrong, false, false).problem().is_some(), "{wrong:?}");
    }
}
