//! An end of the app that left no word of its cause (batch 1277): no crash, no panic, no error, no exit code of its own. What is around it
//! says which are worth somebody's reading. One where the person had opened the app again just before, one that had stopped giving a
//! sign of life, or one where Windows had run out of memory names that as its cause and is reported. The others (the computer switched
//! off, asleep, the whole app ended by another program) point at nothing in the app: they are a number of the usage statistics
//! (production 2026-12: 29 reports "the cause is unknown" and "neither the app nor Windows recorded a crash", none of which could be worked on).

use super::around::Around;
use super::{Running, TrailLine, HIDDEN_START, OPENED_AGAIN, WINDOW_BEHIND, WINDOW_STANDS};

/// The codes another program or Windows ends one with: Task Manager's, a closed session's and a closed console's.
const FROM_OUTSIDE: [u32; 3] = [1, 0x4001_0004, 0xC000_013A];
/// How long before its end a run that was opened again is taken to have been ended for that.
const OPENED_WITHIN_S: i64 = 180;
/// Signs of life come every [`super::ended::ALIVE_EVERY`]: without one for this long, with the computer on, the whole process stood still.
const SILENT_S: i64 = 200;
/// Memory that ran out this near the end is taken for its cause.
const MEMORY_WITHIN_S: i64 = 120;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unseen {
    /// Reported, with this cause.
    Cause(String),
    /// Reported as it is: its exit code says something.
    AsItIs,
    /// Only counted, under this name.
    Counted(&'static str),
}

/// What an end without a word of its cause is. `code`: the exit code another process of the app saw, `gone`: when it saw it (seconds since
/// 1970), `trail`: the run's last lines, `now`: this start, `version`: this start's.
pub(crate) fn of(before: &Running, code: Option<u32>, gone: Option<i64>, trail: &[TrailLine], around: &Around, now: i64, version: &str) -> Unseen {
    if code.is_some_and(|c| !FROM_OUTSIDE.contains(&c)) {
        return Unseen::AsItIs;
    }
    let sign = before.alive.max(before.started);
    if around.short_of_memory(sign, MEMORY_WITHIN_S) {
        return Unseen::Cause("The previous run of the app ended as Windows had run out of memory.".into()); // i18n: not shown (a report)
    }
    let slept = around.slept_after(sign);
    // The last moment it is known to have been there.
    let there = gone.unwrap_or(sign).max(sign);
    let opened = trail.iter().enumerate().filter(|(_, l)| l.text == OPENED_AGAIN).filter(|(_, l)| {
        let at = (l.at_ms / 1000) as i64;
        at >= there - OPENED_WITHIN_S && at <= now
    });
    let (mut times, mut behind) = (0usize, 0usize);
    for came in opened.map(|(i, _)| came_of(&trail[i + 1..])) {
        match came {
            Came::Nothing => times += 1,
            Came::Behind => behind += 1,
            Came::Window | Came::NotAsked => {}
        }
    }
    if before.version != version {
        // A new version's own start is one of them.
        times = times.saturating_sub(1);
    }
    if times > 0 && !slept {
        return Unseen::Cause("The app was opened again just before it was ended from outside: its window had not come up, or not in time.".into()); // i18n: not shown (a report)
    }
    if behind > 0 && !slept {
        return Unseen::Cause("The app was opened again just before it was ended from outside: its window stood behind other windows.".into()); // i18n: not shown (a report)
    }
    if gone.is_some_and(|gone| gone - sign > SILENT_S) && !slept {
        return Unseen::Cause("The app had given no sign of life for minutes when it was ended from outside: all of it stood still.".into()); // i18n: not shown (a report)
    }
    Unseen::Counted(if around.stopped_after(sign) {
        "the computer stopped" // i18n: not shown (a name of the statistics)
    } else if slept {
        "the computer slept" // i18n: not shown (a name of the statistics)
    } else if before.version != version {
        "another version replaced it" // i18n: not shown (a name of the statistics)
    } else if code.is_some() {
        "ended by another program" // i18n: not shown (a name of the statistics)
    } else {
        "nobody saw it end" // i18n: not shown (a name of the statistics)
    })
}

/// What another start of the app got from the run that was there.
enum Came {
    /// Nothing that the run's lines tell of.
    Nothing,
    /// A window, behind the others.
    Behind,
    Window,
    /// It was a hidden one.
    NotAsked,
}

/// `after`: the trail's lines after that start's own.
fn came_of(after: &[TrailLine]) -> Came {
    let own = after.iter().position(|l| l.text == OPENED_AGAIN).unwrap_or(after.len());
    if after[..own].iter().any(|l| l.text.contains(HIDDEN_START)) {
        return Came::NotAsked;
    }
    match after.iter().rfind(|l| l.text.contains(WINDOW_STANDS)) {
        Some(l) if l.text.contains(WINDOW_BEHIND) => Came::Behind,
        Some(_) => Came::Window,
        None => Came::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEN: i64 = 1_798_192_800;

    fn run() -> Running {
        Running {
            session: "old".into(),
            version: "0.3.18".into(),
            started: TEN - 7200,
            boot: TEN - 9000,
            logon: None,
            alive: TEN,
            memory_mb: Some(40),
            left_mb: None,
            limit_mb: None,
            holders: None,
            installed: Some(true),
            generation: 3,
            error: None,
            pid: 7,
        }
    }

    fn opened(at: &[i64]) -> Vec<TrailLine> {
        let line = |at: i64, text: &str| TrailLine { at: String::new(), level: super::super::Severity::Info, text: text.into(), offset_ms: None, at_ms: (at * 1000) as u64 };
        at.iter().map(|at| line(*at, OPENED_AGAIN)).chain([line(TEN, "service event: VRChat: closed")]).collect()
    }

    fn judged(code: Option<u32>, gone: Option<i64>, trail: &[TrailLine], now: i64, version: &str) -> Unseen {
        of(&run(), code, gone, trail, &Around::default(), now, version)
    }

    fn is_cause(said: Unseen, words: &str) -> bool {
        matches!(said, Unseen::Cause(w) if w.contains(words))
    }

    /// 59732, 59783 and 59778: opened two or three times within a minute, then ended with Task Manager.
    #[test]
    fn an_app_opened_again_in_vain_says_so() {
        let again = opened(&[TEN - 73, TEN - 51, TEN - 18]);
        assert!(is_cause(judged(None, None, &again, TEN + 16, "0.3.18"), "opened again"));
        assert!(is_cause(judged(Some(1), Some(TEN + 30), &again, TEN + 32, "0.3.18"), "opened again"));
        assert!(is_cause(judged(None, None, &opened(&[TEN - 34, TEN - 5]), TEN + 9, "0.3.19"), "opened again"));
        // Once, hours before: nothing to do with the end.
        assert_eq!(judged(None, None, &opened(&[TEN - 4000]), TEN + 60, "0.3.18"), Unseen::Counted("nobody saw it end"));
        // The only one is the new version's own start (59387).
        assert_eq!(judged(None, None, &opened(&[TEN + 20]), TEN + 45, "0.3.19"), Unseen::Counted("another version replaced it"));
    }

    /// 60666: "its window had not come up" was said of every other start, a hidden one and one whose window stood there among them.
    #[test]
    fn a_hidden_start_and_a_window_that_came_are_no_app_opened_in_vain() {
        let judge = |lines: &[&str]| {
            let line = |text: &&str| TrailLine { at: String::new(), level: super::super::Severity::Info, text: text.to_string(), offset_ms: None, at_ms: ((TEN - 30) * 1000) as u64 };
            judged(None, None, &lines.iter().map(line).collect::<Vec<_>>(), TEN + 60, "0.3.18")
        };
        let (hidden, stands) = (format!("service service:2140 {HIDDEN_START}"), format!("service service::window_watch:250 {WINDOW_STANDS} before the others, 900 ms after it was asked for"));
        let behind = format!("service service::window_watch:250 {WINDOW_STANDS} {WINDOW_BEHIND}, 2100 ms after it was asked for");
        assert_eq!(judge(&[OPENED_AGAIN, &hidden]), Unseen::Counted("nobody saw it end"));
        assert_eq!(judge(&[OPENED_AGAIN, &stands]), Unseen::Counted("nobody saw it end"));
        assert_eq!(judge(&[OPENED_AGAIN, OPENED_AGAIN, &stands]), Unseen::Counted("nobody saw it end"), "the second time it came");
        assert!(is_cause(judge(&[OPENED_AGAIN, &behind]), "behind other windows"));
        assert!(is_cause(judge(&[&stands, OPENED_AGAIN]), "had not come up"), "that one was there before");
        assert!(is_cause(judge(&[OPENED_AGAIN, OPENED_AGAIN, &hidden]), "had not come up"), "the first was no hidden one");
    }

    #[test]
    fn an_end_that_points_at_nothing_of_the_app_is_a_number() {
        assert_eq!(judged(None, None, &[], TEN + 60, "0.3.18"), Unseen::Counted("nobody saw it end"));
        assert_eq!(judged(Some(1), Some(TEN + 20), &[], TEN + 60, "0.3.18"), Unseen::Counted("ended by another program"));
    }

    #[test]
    fn a_code_of_its_own_and_a_process_that_stood_still_are_reported() {
        assert_eq!(judged(Some(0xC000_0409), Some(TEN + 5), &[], TEN + 60, "0.3.18"), Unseen::AsItIs);
        assert_eq!(judged(Some(0x4E34_0001), Some(TEN + 5), &[], TEN + 60, "0.3.18"), Unseen::AsItIs, "its setup had to close it");
        assert!(is_cause(judged(Some(1), Some(TEN + 400), &[], TEN + 500, "0.3.18"), "no sign of life"));
    }
}
