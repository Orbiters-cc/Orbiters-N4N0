//! What this process did lately that may explain a fault nobody saw happen: a few words of the source with their time, the
//! last [`KEPT`] of them. Said in the log beside the fault (batch 1239: the device link's event queue was closed under it,
//! and nothing told what else happened in that second).

use crate::locks::*;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

const KEPT: usize = 64;

static NOTED: Mutex<VecDeque<(u64, &'static str)>> = Mutex::new(VecDeque::new());

/// Notes `what` (words of the source, never a value).
pub fn note(what: &'static str) {
    note_at(&mut NOTED.locked(), crate::diagnostics::now_ms(), what);
}

fn note_at(noted: &mut VecDeque<(u64, &'static str)>, now: u64, what: &'static str) {
    if noted.len() >= KEPT {
        noted.pop_front();
    }
    noted.push_back((now, what));
}

/// What was noted within `span` before now, the newest first, as the log says it.
pub fn within(span: Duration) -> Recently {
    said(&NOTED.locked(), crate::diagnostics::now_ms(), span)
}

/// By the wall clock: it goes on while a Mac sleeps.
fn said(noted: &VecDeque<(u64, &'static str)>, now: u64, span: Duration) -> Recently {
    let from = now.saturating_sub(span.as_millis() as u64);
    Recently(noted.iter().rev().filter(|(at, _)| (from..=now).contains(at)).map(|(at, what)| (now - at, *what)).collect())
}

/// Words of the source and how long ago, in milliseconds.
pub struct Recently(Vec<(u64, &'static str)>);

impl std::fmt::Display for Recently {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.is_empty() {
            return f.write_str("nothing noted"); // i18n: not shown (the log)
        }
        for (i, (ago, what)) in self.0.iter().enumerate() {
            write!(f, "{}{what} {ago} ms before", if i == 0 { "" } else { ", " })?; // i18n: not shown (the log)
        }
        Ok(())
    }
}

impl crate::app_log::Plain for Recently {
    fn plain(&self) -> String {
        self.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_happened_just_before_and_keeps_a_bounded_number() {
        let mut noted = VecDeque::new();
        note_at(&mut noted, 1_000, "an old thing");
        note_at(&mut noted, 9_000, "a folder watch ended");
        note_at(&mut noted, 9_900, "the network changed");
        assert_eq!(said(&noted, 10_000, Duration::from_secs(5)).to_string(), "the network changed 100 ms before, a folder watch ended 1000 ms before");
        assert_eq!(said(&noted, 60_000, Duration::from_secs(5)).to_string(), "nothing noted");
        for _ in 0..KEPT * 2 {
            note_at(&mut noted, 9_950, "again");
        }
        assert_eq!(noted.len(), KEPT);
    }
}
