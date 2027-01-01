//! What Windows wrote in its System log around the end of a run that did not quit (production 2026-12: 16 of 40 such ends had no witness and no
//! crash, and their reports could not say whether the computer was shutting down, slept, or was out of memory). Only the kinds and times of the
//! events below are read, and of Windows' word that memory ran out the numbers of the app's own programs and VRChat's: no name of another
//! program, of the person or of the computer.

use super::Running;

/// The events asked for (each a provider and its ids).
const WHICH: &str = "((Provider[@Name='User32'] and EventID=1074) or (Provider[@Name='EventLog'] and (EventID=6006 or EventID=6008)) \
or (Provider[@Name='Microsoft-Windows-Winlogon'] and (EventID=7001 or EventID=7002)) or (Provider[@Name='Microsoft-Windows-Kernel-General'] and EventID=13) \
or (Provider[@Name='Microsoft-Windows-Kernel-Boot'] and EventID=27) \
or (Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=41 or EventID=42 or EventID=107 or EventID=109 or EventID=506 or EventID=507)) \
or (Provider[@Name='Microsoft-Windows-Resource-Exhaustion-Detector'] and EventID=2004) or (Provider[@Name='Display'] and EventID=4101))"; // i18n: not shown (a query)

/// What an event says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// The person signs out, or Windows shuts down or starts again.
    Leaving(&'static str),
    SignsIn,
    /// Sleep, or what a shutdown is with fast startup: the state it goes to and why, by the kernel's own numbers.
    Sleeps(Option<u32>, Option<u32>),
    Wakes,
    /// Windows started after it had stopped without shutting down (the power, a stop error).
    Stopped,
    /// Windows started, by its boot type: 0 from nothing, [`FAST`], [`HIBERNATED`].
    Started(Option<u32>),
    ShortOfMemory(Memory),
    /// The graphics driver stopped answering and was started again.
    GraphicsRestarted,
}

/// After a shutdown with fast startup: the kernel had only been put to sleep.
const FAST: u32 = 1;
const HIBERNATED: u32 = 2;

/// Windows' word that memory ran out: what programs held of the most it can give, the app's part and VRChat's (MB; 0: not among the largest).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Memory {
    limit: u64,
    held: u64,
    app: u64,
    vrchat: u64,
    /// The other programs Windows lists among the largest: how many, and what they hold together.
    others: (u32, u64),
}

/// The events around a run's end, the oldest first, each with its time (seconds since 1970).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Around(Vec<(i64, What)>);

/// The System log since an hour before the last sign of life of run `before`, seen at `now`.
#[cfg(windows)]
pub(crate) fn of(before: &Running, now: i64) -> Around {
    let since = now - last_sign(before) + 3600;
    read(&super::crash_log::events("System", WHICH, since, 256).unwrap_or_default())
}

fn last_sign(before: &Running) -> i64 {
    before.alive.max(before.started)
}

/// The text of the first `<name>…</name>` in `xml`, and what follows it.
fn tag<'a>(xml: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    xml.split_once(&format!("<{name}>"))?.1.split_once(&format!("</{name}>"))
}

/// The number an event gives as `name` (`5` or `0x5`).
fn number(xml: &str, name: &str) -> Option<u32> {
    let after = xml.split_once(&format!("Name='{name}'>")).or_else(|| xml.split_once(&format!("Name=\"{name}\">")))?.1;
    let value = after.split('<').next()?.trim();
    value.strip_prefix("0x").map_or_else(|| value.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())
}

fn memory(xml: &str) -> Memory {
    let mb = |name: &str| tag(xml, name).and_then(|(v, _)| v.trim().parse::<u64>().ok()).unwrap_or(0) >> 20;
    let mut out = Memory { limit: mb("SystemCommitLimit"), held: mb("SystemCommitCharge"), app: 0, vrchat: 0, others: (0, 0) }; // i18n: not shown (names of an event)
    let mut rest = xml;
    while let Some((name, after)) = tag(rest, "Name") { // i18n: not shown (a name of an event)
        let Some((held, after)) = tag(after, "CommitCharge") else { break }; // i18n: not shown (a name of an event)
        let held = held.trim().parse::<u64>().unwrap_or(0) >> 20;
        let name = name.trim().to_ascii_lowercase();
        if name.starts_with("orbiters-") {
            out.app += held;
        } else if name == "vrchat.exe" {
            out.vrchat += held;
        } else {
            out.others = (out.others.0 + 1, out.others.1 + held);
        }
        rest = after;
    }
    out
}

fn read(events: &[String]) -> Around {
    let mut out: Vec<(i64, What)> = events
        .iter()
        .filter_map(|xml| {
            let (id, _) = super::crash_log::values(xml)?;
            let quoted = |after: &str| xml.split_once(after)?.1.get(1..)?.split(['\'', '"']).next();
            let provider = quoted("<Provider Name=")?;
            let at = time::OffsetDateTime::parse(quoted("SystemTime=")?, &time::format_description::well_known::Rfc3339).ok()?.unix_timestamp();
            let what = match (provider, id) {
                ("User32", 1074) => What::Leaving("a shutdown or restart was asked for"), // i18n: not shown (a report)
                ("Microsoft-Windows-Winlogon", 7002) => What::Leaving("the person signed out"), // i18n: not shown (a report)
                ("Microsoft-Windows-Winlogon", 7001) => What::SignsIn,
                ("Microsoft-Windows-Kernel-Boot", 27) => What::Started(number(xml, "BootType")), // i18n: not shown (a name of an event)
                ("EventLog", 6006) | ("Microsoft-Windows-Kernel-General", 13) | ("Microsoft-Windows-Kernel-Power", 109) => What::Leaving("Windows shut down"), // i18n: not shown (a report)
                ("EventLog", 6008) | ("Microsoft-Windows-Kernel-Power", 41) => What::Stopped,
                ("Microsoft-Windows-Kernel-Power", 42 | 506) => What::Sleeps(number(xml, "TargetState"), number(xml, "Reason")), // i18n: not shown (names of an event)
                ("Microsoft-Windows-Kernel-Power", 107 | 507) => What::Wakes,
                ("Microsoft-Windows-Resource-Exhaustion-Detector", 2004) => What::ShortOfMemory(memory(xml)),
                ("Display", 4101) => What::GraphicsRestarted,
                _ => return None,
            };
            Some((at, what))
        })
        .collect();
    out.sort_by_key(|(at, _)| *at);
    Around(out)
}

/// The codes a run may be ended with while Windows leaves: none seen, a clean one, another program's, and Windows' own at a sign-out.
const LEAVING_CODES: [u32; 5] = [0, 1, 0x4001_0004, 0xC000_013A, 0xC000_026B];
/// How long after its last sign of life a run is still taken to be there (a sign every [`super::ended::ALIVE_EVERY`], and some).
const STILL_THERE_S: i64 = 90;

impl Around {
    /// How Windows was leaving when the run ended, if it was and nothing says the run ended of something else (its exit code; the caller has looked
    /// for a crash, a panic and an error of it): the ending it is meant to have, not one to report.
    pub(crate) fn ended_with_windows(&self, before: &Running, code: Option<u32>) -> Option<&'static str> {
        if code.is_some_and(|c| !LEAVING_CODES.contains(&c)) {
            return None;
        }
        let (mut from, mut slept, mut asleep) = (last_sign(before) - STILL_THERE_S, 0, None);
        // Whether the computer last went to sleep as the run was still there: what a shutdown with fast startup is, told by the start after it.
        let mut slept_with_it = false;
        for (at, what) in &self.0 {
            match what {
                What::Sleeps(..) => {
                    slept_with_it = *at >= from && at - slept <= last_sign(before) + STILL_THERE_S;
                    if *at >= from {
                        asleep = asleep.or(Some(*at));
                    }
                }
                What::Started(Some(FAST)) if slept_with_it => return Some("Windows shut down (fast startup)"), // i18n: not shown (a report)
                What::Wakes => slept += asleep.take().map_or(0, |s| at - s),
                What::Leaving(how) if *at >= from && at - slept <= last_sign(before) + STILL_THERE_S => return Some(how),
                // It ran on past an earlier one (cancelled).
                What::Leaving(_) => from = from.max(*at),
                _ => {}
            }
        }
        None
    }

    /// Whether the computer went to sleep after `sign`, or as it was given.
    pub(crate) fn slept_after(&self, sign: i64) -> bool {
        self.0.iter().any(|(at, what)| matches!(what, What::Sleeps(..)) && *at >= sign - STILL_THERE_S)
    }

    /// Whether the computer stopped without shutting down after `sign` (said by the start after it).
    pub(crate) fn stopped_after(&self, sign: i64) -> bool {
        self.0.iter().any(|(at, what)| matches!(what, What::Stopped) && *at >= sign)
    }

    /// Whether Windows said that memory ran out within `near` seconds of `sign`.
    pub(crate) fn short_of_memory(&self, sign: i64, near: i64) -> bool {
        self.0.iter().any(|(at, what)| matches!(what, What::ShortOfMemory(_)) && (at - sign).abs() <= near)
    }

    /// What the report's facts say of it: the nearest event of each kind, from an hour before the last sign of life on.
    pub(crate) fn said(&self, before: &Running) -> Vec<String> {
        let sign = last_sign(before);
        let when = |at: i64| match at - sign {
            d if d < 0 => format!("{} s before its last sign of life", -d), // i18n: not shown (a report)
            d => format!("{d} s after its last sign of life"), // i18n: not shown (a report)
        };
        let nearest = |of: fn(&What) -> bool| self.0.iter().filter(|(_, w)| of(w)).min_by_key(|(at, _)| (at - sign).abs());
        let mut out = Vec::new();
        let kinds: [fn(&What) -> bool; 8] = [
            |w| matches!(w, What::Leaving(_)),
            |w| matches!(w, What::Stopped),
            |w| matches!(w, What::Sleeps(..)),
            |w| matches!(w, What::Wakes),
            |w| matches!(w, What::Started(_)),
            |w| matches!(w, What::SignsIn),
            |w| matches!(w, What::ShortOfMemory(_)),
            |w| matches!(w, What::GraphicsRestarted),
        ];
        for of in kinds {
            let Some((at, what)) = nearest(of) else { continue };
            let when = when(*at);
            out.push(match what {
                What::Leaving(how) => format!("{how} {when}"), // i18n: not shown (a report)
                What::Stopped => format!("the computer had stopped without shutting down (said {when})"), // i18n: not shown (a report)
                What::Sleeps(None, None) => format!("the computer went to sleep {when}"), // i18n: not shown (a report)
                What::Sleeps(state, why) => format!("the computer went to sleep {when} (to state {state:?}, reason {why:?})"), // i18n: not shown (a report)
                What::SignsIn => format!("somebody signed in {when}"), // i18n: not shown (a report)
                What::Started(Some(0)) => format!("Windows started from nothing {when}"), // i18n: not shown (a report)
                What::Started(Some(FAST)) => format!("Windows started after a fast startup's shutdown {when}"), // i18n: not shown (a report)
                What::Started(Some(HIBERNATED)) => format!("the computer came back from hibernation {when}"), // i18n: not shown (a report)
                What::Started(kind) => format!("Windows started {when} (kind {kind:?})"), // i18n: not shown (a report)
                What::Wakes => format!("the computer woke {when}"), // i18n: not shown (a report)
                What::ShortOfMemory(m) => format!(
                    "Windows said memory ran out {when}: {} of {} MB given, the app's programs {} MB, VRChat {} MB, {} others of the largest {} MB", // i18n: not shown (a report)
                    m.held, m.limit, m.app, m.vrchat, m.others.0, m.others.1
                ),
                What::GraphicsRestarted => format!("the graphics driver was started again {when}"), // i18n: not shown (a report)
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-25T10:00:00Z.
    const TEN: i64 = 1_798_192_800;

    fn event(provider: &str, id: u32, at: &str, data: &str) -> String {
        format!("<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='{provider}' Guid='{{1}}'/><EventID Qualifiers='32768'>{id}</EventID><TimeCreated SystemTime='2026-12-25T{at}.1234567Z'/><Computer>A-PERSON</Computer></System>{data}</Event>")
    }

    /// A run whose last sign of life was at 10:00:00.
    fn run() -> Running {
        Running {
            session: "old".into(),
            version: "1".into(),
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

    #[test]
    fn a_run_that_ended_as_windows_left_is_told_from_a_crash_then() {
        let leaving = read(&[
            event("Microsoft-Windows-Winlogon", 7002, "10:00:41", ""),
            event("User32", 1074, "10:00:28", "<EventData><Data Name='param1'>C:\\A Person\\x.exe</Data></EventData>"),
        ]);
        assert_eq!(leaving.ended_with_windows(&run(), None), Some("a shutdown or restart was asked for"));
        assert_eq!(leaving.ended_with_windows(&run(), Some(0x4001_0004)), Some("a shutdown or restart was asked for"));
        // A crash in the very same seconds is reported.
        assert_eq!(leaving.ended_with_windows(&run(), Some(0xC000_0409)), None);
        assert_eq!(leaving.ended_with_windows(&run(), Some(0xC000_0005)), None);
        let said = leaving.said(&run()).join(" · ");
        assert_eq!(said, "a shutdown or restart was asked for 28 s after its last sign of life");
        // The run was gone long before the computer was shut down, or went on long after a shutdown that was cancelled.
        let later = read(&[event("User32", 1074, "10:20:00", "")]);
        assert_eq!(later.ended_with_windows(&run(), None), None);
        assert_eq!(read(&[event("User32", 1074, "09:40:00", "")]).ended_with_windows(&run(), None), None);
        // It slept meanwhile: its signs of life did too.
        let slept = read(&[
            event("Microsoft-Windows-Kernel-Power", 42, "10:00:30", ""),
            event("Microsoft-Windows-Kernel-Power", 107, "10:19:40", ""),
            event("User32", 1074, "10:20:00", ""),
        ]);
        assert!(slept.ended_with_windows(&run(), None).is_some());
        assert_eq!(read(&[]).ended_with_windows(&run(), None), None);
    }

    /// A shutdown with fast startup puts the kernel to sleep, and only the start after it says so; a computer that hibernated under a run
    /// that then ended is still a report, with what Windows said of it.
    #[test]
    fn a_fast_startup_s_shutdown_is_told_from_a_night_s_sleep() {
        let sleep = |at| event("Microsoft-Windows-Kernel-Power", 42, at, "<EventData><Data Name='TargetState'>5</Data><Data Name='Reason'>6</Data></EventData>");
        let woke = event("Microsoft-Windows-Kernel-Power", 107, "18:00:01", "");
        let start = |kind: &str| event("Microsoft-Windows-Kernel-Boot", 27, "18:00:02", &format!("<EventData><Data Name='BootType'>{kind}</Data></EventData>"));
        assert_eq!(read(&[sleep("10:00:20"), woke.clone(), start("1")]).ended_with_windows(&run(), None), Some("Windows shut down (fast startup)"));
        // The run was gone long before that shutdown.
        assert_eq!(read(&[sleep("12:00:00"), woke.clone(), start("0x1")]).ended_with_windows(&run(), None), None);
        let hibernated = read(&[sleep("10:00:20"), woke, start("0x2")]);
        assert_eq!(hibernated.ended_with_windows(&run(), None), None);
        let said = hibernated.said(&run()).join(" · ");
        assert!(said.starts_with("the computer went to sleep 20 s after its last sign of life (to state Some(5), reason Some(6))") && said.contains("came back from hibernation"), "{said}");
    }

    /// Who held the memory is said for the app and VRChat alone.
    #[test]
    fn memory_that_ran_out_is_said_with_the_apps_own_part() {
        let data = "<UserData><MemoryExhaustionInfo xmlns='x'><SystemInfo><SystemCommitLimit>25769803776</SystemCommitLimit><SystemCommitCharge>25700000000</SystemCommitCharge></SystemInfo><ProcessInfo><Process_1><Name>VRChat.exe</Name><ID>1</ID><CreationTime>x</CreationTime><CommitCharge>12884901888</CommitCharge></Process_1><Process_2><Name>A Persons Game.exe</Name><ID>2</ID><CommitCharge>4294967296</CommitCharge></Process_2><Process_3><Name>orbiters-desktop.exe</Name><ID>3</ID><CommitCharge>314572800</CommitCharge></Process_3></ProcessInfo></MemoryExhaustionInfo></UserData>";
        let around = read(&[event("Microsoft-Windows-Resource-Exhaustion-Detector", 2004, "09:59:20", data), event("Display", 4101, "09:58:00", "")]);
        assert_eq!(
            around.said(&run()),
            [
                "Windows said memory ran out 40 s before its last sign of life: 24509 of 24576 MB given, the app's programs 300 MB, VRChat 12288 MB, 1 others of the largest 4096 MB",
                "the graphics driver was started again 120 s before its last sign of life"
            ]
        );
    }

    /// The query is one Windows takes, and this computer's own events are understood.
    #[cfg(windows)]
    #[test]
    fn windows_answers_the_question() {
        let events = super::super::crash_log::events("System", WHICH, 30 * 86_400, 256).expect("the System log is read");
        assert_eq!(read(&events).0.len(), events.len(), "every event asked for is one that is understood");
    }
}
