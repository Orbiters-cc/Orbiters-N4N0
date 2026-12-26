//! What macOS wrote of the crash of a run (batch 1238): its own report in the person's `Library/Logs/DiagnosticReports`, which it writes for
//! every program that crashes and lets any program of theirs read. Only fixed words, numbers and the names of the app's program and of
//! macOS's own libraries leave it: a library of another folder is "a module not of the app's list", and no path is ever said.

use serde_json::Value;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// The app's program, and how its reports are named.
const PROGRAM: &str = "orbiters-desktop";
/// A report larger than this is not read, nor more than this many.
const LARGEST: u64 = 16 << 20;
const MOST: usize = 32;
/// macOS writes a report some seconds after the crash; the app may be there again before it.
const LOOKS: u32 = 4;
const BETWEEN: Duration = Duration::from_secs(5);

const TYPES: &[&str] = &["EXC_BAD_ACCESS", "EXC_BAD_INSTRUCTION", "EXC_ARITHMETIC", "EXC_BREAKPOINT", "EXC_CRASH", "EXC_RESOURCE", "EXC_GUARD"];
const SIGNALS: &[&str] = &["SIGABRT", "SIGBUS", "SIGFPE", "SIGILL", "SIGKILL", "SIGSEGV", "SIGSYS", "SIGTRAP"];
const ENDED_BY: &[&str] = &["SIGNAL", "CODESIGNING", "DYLD", "EXEC", "JETSAM", "LIBSYSTEM", "LIBXPC", "RUNNINGBOARD", "SPRINGBOARD", "TCC", "WATCHDOG"];

/// The crash of process `pid`, that began at `started` (seconds since 1970), as macOS wrote it; waits a little for it.
pub(crate) fn of(pid: u32, started: i64) -> Option<String> {
    let folder = orbiters_home::home_dir()?.join("Library/Logs/DiagnosticReports");
    if pid == 0 {
        return None;
    }
    (0..LOOKS).find_map(|look| {
        if look > 0 {
            std::thread::sleep(BETWEEN);
        }
        find(&folder, pid, started)
    })
}

/// The same, among the reports there now.
fn find(folder: &Path, pid: u32, started: i64) -> Option<String> {
    let since = SystemTime::UNIX_EPOCH + Duration::from_secs(started.max(0) as u64);
    let mut reports: Vec<_> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(PROGRAM) && n.ends_with(".ips")))
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(|m| m.is_file() && m.len() <= LARGEST)?;
            Some((meta.modified().ok().filter(|at| *at >= since)?, e.path()))
        })
        .collect();
    reports.sort_by(|a, b| b.0.cmp(&a.0));
    reports.into_iter().take(MOST).find_map(|(_, path)| said(&std::fs::read_to_string(path).ok()?, pid))
}

/// A word of a list of ours, as the list has it.
fn word(list: &'static [&'static str], value: &Value) -> Option<&'static str> {
    list.iter().copied().find(|w| Some(*w) == value.as_str())
}

/// `EXC_BAD_ACCESS (SIGSEGV) in AppKit at +0x1A2B, called from orbiters-desktop at +0x3C4D`, if `report` is of process `pid` of the
/// app: a line of its own, then the report.
fn said(report: &str, pid: u32) -> Option<String> {
    let v: Value = serde_json::from_str(report.split_once('\n')?.1).ok()?;
    if v["pid"].as_u64() != Some(pid.into()) || v["procName"].as_str() != Some(PROGRAM) {
        return None;
    }
    // i18n: not shown (a report)
    let what = word(TYPES, &v["exception"]["type"]).unwrap_or("an exception of another kind");
    let signal = word(SIGNALS, &v["exception"]["signal"]).map(|s| format!(" ({s})")).unwrap_or_default();
    let ended = match word(ENDED_BY, &v["termination"]["namespace"]) {
        Some("SIGNAL") | None => String::new(),
        Some(by) => format!(", ended by {by} {}", v["termination"]["code"].as_u64().unwrap_or(0)),
    };
    let thread = v["faultingThread"].as_u64().and_then(|t| usize::try_from(t).ok()).unwrap_or(0);
    let frames = v["threads"][thread]["frames"].as_array().map_or(&[][..], Vec::as_slice);
    let place = |frame: &Value| {
        let offset = frame["imageOffset"].as_u64()?;
        let image = &v["usedImages"][usize::try_from(frame["imageIndex"].as_u64()?).ok()?];
        let (name, path) = (image["name"].as_str().unwrap_or_default(), image["path"].as_str().unwrap_or_default());
        // What is in these folders is macOS's: nobody else can put anything there.
        let systems = ["/usr/lib/", "/System/"].iter().any(|own| path.starts_with(own)) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b));
        Some(match name {
            PROGRAM => format!("{PROGRAM} at +0x{offset:X}"),
            name if systems && !name.is_empty() => format!("{name} at +0x{offset:X}"),
            _ => "a module not of the app's list".into(),
        })
    };
    let first = frames.first().and_then(place).map(|p| format!(" in {p}")).unwrap_or_default();
    let ours = frames.iter().skip(1).find_map(|f| place(f).filter(|p| p.starts_with(PROGRAM))).filter(|_| !first.contains(PROGRAM));
    let from = ours.map(|p| format!(", called from {p}")).unwrap_or_default();
    Some(format!("{what}{signal}{first}{from}{ended}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A report as macOS 27 writes one, with a folder of a person's in it.
    fn report(pid: u32, top: &str) -> String {
        format!(
            r#"{{"app_name":"orbiters-desktop","bug_type":"309"}}
{{"pid":{pid},"procName":"orbiters-desktop","procPath":"/Users/someone/Orbiters.app/Contents/MacOS/orbiters-desktop",
"exception":{{"type":"EXC_CRASH","signal":"SIGABRT","codes":"0x0, 0x0"}},"termination":{{"namespace":"SIGNAL","code":6,"indicator":"Abort trap: 6"}},
"faultingThread":1,"threads":[{{"frames":[]}},{{"frames":[{top},{{"imageOffset":255,"imageIndex":1}},{{"imageOffset":70000,"imageIndex":0}}]}}],
"usedImages":[{{"name":"orbiters-desktop","path":"/Users/someone/Orbiters.app/Contents/MacOS/orbiters-desktop"}},
{{"name":"libsystem_kernel.dylib","path":"/usr/lib/system/libsystem_kernel.dylib"}},{{"name":"someones.dylib","path":"/Users/someone/someones.dylib"}}]}}"#
        )
    }

    #[test]
    fn a_macs_crash_report_says_where_and_nothing_of_the_person() {
        assert_eq!(said(&report(7, r#"{"imageOffset":16,"imageIndex":1}"#), 7).unwrap(), "EXC_CRASH (SIGABRT) in libsystem_kernel.dylib at +0x10, called from orbiters-desktop at +0x11170");
        assert_eq!(said(&report(7, r#"{"imageOffset":16,"imageIndex":0}"#), 7).unwrap(), "EXC_CRASH (SIGABRT) in orbiters-desktop at +0x10");
        let theirs = said(&report(7, r#"{"imageOffset":16,"imageIndex":2}"#), 7).unwrap();
        assert!(theirs.contains("in a module not of the app's list, called from orbiters-desktop") && !theirs.contains("someone"), "{theirs}");
        assert_eq!(said(&report(7, r#"{"imageOffset":16,"imageIndex":9}"#), 8), None, "another run's");
        for other in ["", "{}", "{}\n{", "{}\n{\"pid\":7}"] {
            assert_eq!(said(other, 7), None);
        }
    }

    /// The report of the run is found among the others; one of a run before with the same number is not taken.
    #[test]
    fn the_runs_own_report_is_found() {
        let folder = std::env::temp_dir().join(format!("orbiters-mac-crash-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let top = r#"{"imageOffset":16,"imageIndex":0}"#;
        std::fs::write(folder.join("orbiters-desktop-2026-01-01-000000.ips"), report(7, top)).unwrap();
        std::fs::write(folder.join("orbiters-desktop-2026-01-01-000001.ips"), report(8, top)).unwrap();
        std::fs::write(folder.join("another-2026-01-01-000001.ips"), report(9, top)).unwrap();
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        assert!(find(&folder, 7, now - 60).is_some() && find(&folder, 9, now - 60).is_none());
        assert_eq!(find(&folder, 7, now + 60), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
