//! Astra, camera-layout-8 2: one failed SteamVR input update mid-hold read a Quick Menu slider's trigger as let go (its unblocked level, false
//! under the binding that takes it), committing the slider while still held, and the next good read was a second press.
use super::*;
use std::time::{Duration, Instant};

/// A hand held on a slider under the set that takes it, one turn whose input update fails, then the hand still held, then let go: one press,
/// one let-go, and that at the physical up. As `orbit_triggers` reads: the hands that read from the taking set ([`trigger_read_from`]) read
/// it (a failed update: unknown, kept a while), the others their unblocked level, which the taking binding holds false.
#[test]
fn a_failed_input_update_mid_hold_is_no_let_go_and_no_second_press() {
    let t = Instant::now();
    let asked = [false, true];
    // (input update ok, physically down) for each turn, 11 ms apart.
    let turns = [(true, false), (true, true), (true, true), (false, true), (true, true), (true, true), (true, false), (true, false)];
    let (mut known, mut was, mut presses, mut let_go_at) = ((false, None), false, 0, Vec::new());
    for (i, (ok, physical)) in turns.into_iter().enumerate() {
        let acknowledged = if ok { asked } else { [false; 2] };
        let from = trigger_read_from(ok, acknowledged, asked);
        let now = t + Duration::from_millis(11 * i as u64);
        let down = if from[1] {
            let read = ok.then_some(physical);
            super::super::super::actions::trigger_reading(read, &mut known, now)
        } else {
            false
        };
        if down && !was {
            presses += 1;
        }
        if !down && was {
            let_go_at.push(i);
        }
        was = down;
    }
    assert_eq!(presses, 1, "one press");
    assert_eq!(let_go_at, vec![6], "let go once, at the physical up");
    assert_eq!(trigger_read_from(true, [false, false], asked), [false, false], "an update that went through reads what SteamVR acknowledged");
}

/// Astra, camera-layout-8 verify A.2: a Quick Menu sheet's slider held, its laser swept across a camera button and out into empty space, then
/// let go. The camera's routing took the held press as the game's, dropped its block, and the pointer saw a let-go on leaving: the slider was
/// committed early. Through the pointer's routing and the update's press rule, with good reads and with the read missing on leaving: one
/// press (the slider's), its block kept throughout, one let-go at the physical up, and nothing pressed on the camera.
#[test]
fn a_held_slider_swept_across_a_camera_button_lets_go_only_at_the_up() {
    use super::super::block::{Block, CameraTrigger, TriggerSample};
    let blocked_read = |down: bool| TriggerSample { down, since: None, changed_after_block: false };
    for missing_on_leaving in [false, true] {
        let (mut routes, mut block, mut panel_press) = ([CameraTrigger::default(); 2], Block::default(), [false; 2]);
        let (mut active, mut trigger_was) = (None, [false; 2]);
        let (mut presses, mut camera_presses, mut let_go_at) = (0, 0, Vec::new());
        let t = Instant::now();
        let mut known = (false, None);
        // (where the right laser is, physically down, the read missing)
        let turns = [
            (Some(Zone::Takeover), false, false),
            (Some(Zone::Takeover), true, false),
            (Some(Zone::Takeover), true, false),
            (Some(Zone::CameraTimer), true, false),
            (Some(Zone::CameraTimer), true, false),
            (None, true, missing_on_leaving),
            (None, true, false),
            (None, false, false),
            (None, false, false),
        ];
        for (i, (zone, physical, missing)) in turns.into_iter().enumerate() {
            let on = [false, zone.is_some()];
            let near_camera = [false, zone.is_some_and(|z| Zone::CAMERA.contains(&z))];
            let now = t + Duration::from_millis(11 * i as u64);
            let asked = block.blocked();
            let read = (!missing).then_some(physical);
            let mut triggers = [false, asked[1] && super::super::super::actions::trigger_reading(read, &mut known, now)];
            let sample = (!missing && asked[1]).then(|| blocked_read(physical));
            let routed = route_pointer(
                PointerState { camera_triggers: &mut routes, block: &mut block, panel_press: &mut panel_press, active, trigger_was },
                on, [false; 2], near_camera, &mut triggers, |h| (on[h], false), asked, [None, sample], |_| [None, sample],
            );
            if i >= 1 && i <= 6 {
                assert!(routed.blocked[1], "turn {i} (missing {missing_on_leaving}): the slider's press keeps its block");
            }
            if routed.let_go.is_some() {
                let_go_at.push(i);
            }
            active = routed.active;
            if let Some(h) = active {
                if triggers[h] && !routed.was[h] && routed.press_allowed[h] {
                    if zone.is_some_and(|z| Zone::CAMERA.contains(&z)) { camera_presses += 1 } else { presses += 1 }
                    note_press(&mut panel_press, h, zone);
                }
            }
            trigger_was = triggers;
        }
        assert_eq!(presses, 1, "missing {missing_on_leaving}: the slider pressed once");
        assert_eq!(camera_presses, 0, "missing {missing_on_leaving}: nothing pressed on the camera");
        assert_eq!(let_go_at, vec![7], "missing {missing_on_leaving}: let go once, at the physical up");
    }
}

/// Astra, camera-layout-9 verify 2: the left laser on a timer chip, the right holding a sheet's slider. The left leaves the chip, and the
/// resample its handover makes reads the right's up; then the right clicks a 3D picture's tile under the same block, the down dated after it.
/// The panel's press ended in that resample was kept and swallowed the click. Now: the slider is let go (saved) once, at that up, and the
/// next click is the camera's. Again with the up unread (the resample still down) and the click's changed down the first proof of it: let go
/// there, the click taken on the next poll.
#[test]
fn a_slider_let_go_in_the_other_hands_resample_ends_there_and_the_next_camera_click_is_taken() {
    use super::super::block::{Block, CameraTrigger, TriggerSample};
    let t = Instant::now();
    let s = |down: bool, since: Option<Instant>, changed: bool| Some(TriggerSample { down, since, changed_after_block: changed });
    let blocked = Some(t);
    for missed_up in [false, true] {
        let (mut routes, mut block, mut panel_press) = ([CameraTrigger::default(); 2], Block::default(), [false; 2]);
        let (mut active, mut trigger_was) = (None, [false; 2]);
        let (mut slider_held, mut slider_saved_at, mut slider_presses, mut camera_presses_at) = (false, Vec::new(), 0, Vec::new());
        // (zones [left, right], the panels' read, the samples, the handover's resample)
        let idle = [s(false, blocked, false), s(false, blocked, false)];
        let held = [s(false, blocked, false), s(true, blocked, false)];
        let turns: [([Option<Zone>; 2], [bool; 2], [Option<TriggerSample>; 2], [Option<TriggerSample>; 2]); 9] = [
            ([Some(Zone::CameraTimer), Some(Zone::Takeover)], [false, false], idle, idle),
            ([Some(Zone::CameraTimer), Some(Zone::Takeover)], [false, false], idle, idle),
            ([Some(Zone::CameraTimer), Some(Zone::Takeover)], [false, true], [s(false, blocked, false), s(true, blocked, true)], idle),
            ([Some(Zone::CameraTimer), Some(Zone::Takeover)], [false, true], held, held),
            // The left leaves its chip; the poll before saw the right still down, the resample sees its up (or, missed, still down).
            ([None, Some(Zone::Takeover)], [false, true], held, [s(false, None, false), s(missed_up, blocked, false)]),
            // The right on the world picture's tile, pulled again: a changed down under its unbroken block.
            ([None, Some(Zone::CameraWorld)], [false, true], [s(false, None, false), s(true, blocked, true)], [s(false, None, false), s(true, blocked, false)]),
            ([None, Some(Zone::CameraWorld)], [false, true], [s(false, None, false), s(true, blocked, false)], [s(false, None, false), s(true, blocked, false)]),
            ([None, Some(Zone::CameraWorld)], [false, false], [s(false, None, false), s(false, blocked, false)], [s(false, None, false), s(false, blocked, false)]),
            ([None, Some(Zone::CameraWorld)], [false, false], [s(false, None, false), s(false, blocked, false)], [s(false, None, false), s(false, blocked, false)]),
        ];
        for (i, (zones, read, samples, resample)) in turns.into_iter().enumerate() {
            let on = zones.map(|z| z.is_some());
            let near_camera = zones.map(|z| z.is_some_and(|z| Zone::CAMERA.contains(&z)));
            let mut triggers = read;
            let asked = block.blocked();
            let routed = route_pointer(
                PointerState { camera_triggers: &mut routes, block: &mut block, panel_press: &mut panel_press, active, trigger_was },
                on, [false; 2], near_camera, &mut triggers, |h| (on[h], false), asked, samples, |_| resample,
            );
            // As the update dispatches: a let-go the pointer reports, or the pointer's hand up after a down; then a press edge.
            active = routed.active;
            let mut released = routed.let_go.is_some();
            if let Some(h) = active {
                let (down, was) = (triggers[h], routed.was[h]);
                if !down && was && routed.let_go.is_none() {
                    released = true;
                } else if down && !was && routed.press_allowed[h] {
                    if zones[h].is_some_and(|z| Zone::CAMERA.contains(&z)) {
                        camera_presses_at.push(i);
                    } else {
                        slider_presses += 1;
                        slider_held = true;
                    }
                    note_press(&mut panel_press, h, zones[h]);
                }
            }
            if released && slider_held {
                slider_held = false;
                slider_saved_at.push(i);
            }
            trigger_was = triggers;
        }
        let (up, click) = if missed_up { (5, 6) } else { (4, 5) };
        assert_eq!(slider_presses, 1, "missed {missed_up}: the slider pressed once");
        assert_eq!(slider_saved_at, vec![up], "missed {missed_up}: the slider saved once, at its up");
        assert_eq!(camera_presses_at, vec![click], "missed {missed_up}: the next click is the camera's");
    }
}
