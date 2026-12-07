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
