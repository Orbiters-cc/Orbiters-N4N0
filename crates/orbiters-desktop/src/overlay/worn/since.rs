//! From SteamVR's start to the avatar, for the log: once for each overlay, as the person first sees it.
use orbiters_core::locks::*;
use std::sync::Mutex;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// The overlay is there for the SteamVR that runs.
    Noticed,
    /// The graphics card's device is.
    Device,
    /// The first avatar is on the card.
    Avatar,
    /// The person has put the headset on, and is in no instance.
    Wanted,
    Seen,
}

const SAID: [&str; 5] = ["noticed", "device", "avatar ready", "headset on", "seen"]; // i18n: not shown (the log)

#[derive(Default)]
struct Since {
    began: Option<SystemTime>,
    marks: [Option<SystemTime>; SAID.len()],
    told: bool,
}

static SINCE: Mutex<Since> = Mutex::new(Since { began: None, marks: [None; SAID.len()], told: false });

/// When this SteamVR began.
pub fn began(at: Option<SystemTime>) {
    SINCE.locked().began = at;
}

/// It is so since `at`: the first time counts.
pub fn mark(what: Mark, at: SystemTime) {
    SINCE.locked().marks[what as usize].get_or_insert(at);
}

/// All of it, the first time it is asked for: seconds from SteamVR's start, less than none for what was there before it.
pub fn told() -> Option<String> {
    let mut s = SINCE.locked();
    let began = s.began?;
    (!std::mem::replace(&mut s.told, true)).then(|| words(began, &s.marks))
}

fn words(began: SystemTime, marks: &[Option<SystemTime>; SAID.len()]) -> String {
    let seconds = |at: SystemTime| at.duration_since(began).map_or_else(|e| -e.duration().as_secs_f64(), |d| d.as_secs_f64());
    let each: Vec<String> = SAID.iter().zip(marks).map(|(what, at)| at.map_or_else(|| format!("{what} not known"), |at| format!("{what} {:.2} s", seconds(at)))).collect(); // i18n: not shown (the log)
    format!("; from SteamVR's start: {}", each.join(", ")) // i18n: not shown (the log)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    /// What got ready before SteamVR began is said as that, and not as the slowest of all.
    #[test]
    fn what_was_there_before_steamvr_is_less_than_none() {
        let began = UNIX_EPOCH + Duration::from_secs(1000);
        let (before, after) = (|ms| Some(began - Duration::from_millis(ms)), |ms| Some(began + Duration::from_millis(ms)));
        assert_eq!(words(began, &[after(210), before(3100), before(2500), after(14_200), None]), "; from SteamVR's start: noticed 0.21 s, device -3.10 s, avatar ready -2.50 s, headset on 14.20 s, seen not known");
    }
}
