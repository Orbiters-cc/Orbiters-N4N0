//! Windows' own entry of a crash (production 2026-12: 17 runs of the service ended with 0xC0000409, a fail-fast, and nothing
//! of theirs said where). A fail-fast (`abort`, an allocation refused, a damaged stack) goes past every handler of the process,
//! [`super::ended`]'s filter included. Windows Error Reporting still writes it in the Application log: event 1000 with the
//! module, the code and the offset, then event 1001 with the kind of fail-fast. The next start reads the entry of that very
//! process (its program and id). Only a module of [`super::ended::KNOWN_MODULES`] is named, the rest is numbers: no path, no
//! name of the computer or the person.

use super::ended::{known_module, Module};

/// What Windows wrote of a crash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub code: u32,
    pub module: Module,
    /// The kind of fail-fast (7: `abort`, 2: a damaged stack, 10: a call to a place that is none), when event 1001 is there.
    pub kind: Option<u32>,
    /// The module was unloaded before the crash: something of the app still called it.
    pub unloaded: bool,
}

/// What was found in Windows' log, and whether it could be read (no entry in a log that was read: Windows recorded no crash).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Looked {
    pub entry: Option<Entry>,
    pub read: bool,
}

impl Entry {
    /// The entry as the crash record of run `before`.
    pub(crate) fn record(&self, before: &super::Running) -> Option<super::ended::Record> {
        let session = super::ended::session_bytes(&before.session)?;
        Some(super::ended::Record { generation: super::ended::record_generation(before.generation), session, code: self.code, module: self.module, refused: None, caller: None })
    }

    /// What the report's facts say of it.
    pub(crate) fn said(&self) -> String {
        let gone = if self.unloaded { ", in a library unloaded before" } else { "" }; // i18n: not shown (a report)
        match self.kind {
            Some(kind) => format!("; as Windows recorded it (kind {kind}){gone}"), // i18n: not shown (a report)
            None => format!("; as Windows recorded it{gone}"), // i18n: not shown (a report)
        }
    }
}

/// Windows' entry of the run `before`, seen at `now` (seconds since 1970).
#[cfg(windows)]
pub(crate) fn of(before: &super::Running, now: i64) -> Looked {
    if before.pid == 0 {
        return Looked::default();
    }
    let since = now - before.alive.max(before.started) + 120;
    let events = recent(since);
    Looked { entry: events.as_deref().and_then(|e| find(e, "orbiters-desktop.exe", before.pid)), read: events.is_some() }
}

/// What Windows wrote of a process of the app that ended by itself, for the line that says so: a fail-fast leaves nothing of the process's own
/// (production 60432 said its code alone).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorded(Looked);

impl Recorded {
    /// Whether Windows writes of an end with this code: a fault, and not a code of the app's own.
    pub fn is_of(code: i32) -> bool {
        code as u32 >> 28 == 0xC
    }

    /// Of process `pid` of the program `exe` (its file's name), which ended just now. Windows writes it up to seconds later, in two parts: they are
    /// waited for, at most so long.
    #[cfg(windows)]
    pub fn of(exe: &str, pid: u32, at_most: std::time::Duration) -> Self {
        let since = std::time::Instant::now();
        loop {
            let events = recent(since.elapsed().as_secs() as i64 + 60);
            let entry = events.as_deref().and_then(|e| find(e, exe, pid));
            if entry.is_some_and(|e| e.kind.is_some()) || since.elapsed() >= at_most {
                return Self(Looked { entry, read: events.is_some() });
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
}

impl std::fmt::Display for Recorded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Looked { entry: Some(e), .. } => {
                let record = super::ended::Record { generation: 0, session: [0; 16], code: e.code, module: e.module, refused: None, caller: None };
                write!(f, ": {}{}", record.said(), e.said())
            }
            Looked { read: true, .. } => f.write_str("; Windows recorded nothing of it"), // i18n: not shown (a report)
            Looked { .. } => f.write_str("; Windows' record of it could not be read"), // i18n: not shown (a report)
        }
    }
}

/// (Words of the app's own, a module of its list and numbers.)
impl crate::app_log::Plain for Recorded {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// An event's id and its values in order (`<Data Name='…'>…</Data>`; older Windows give no names).
pub(super) fn values(xml: &str) -> Option<(u32, Vec<&str>)> {
    let id = xml.split_once("<EventID")?.1.split_once('>')?.1.split_once('<')?.0.trim().parse().ok()?;
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some((_, after)) = rest.split_once("<Data") {
        let (tag, body) = after.split_once('>')?;
        if tag.ends_with('/') {
            out.push("");
            rest = body;
        } else {
            let (value, next) = body.split_once("</Data>")?;
            out.push(value.trim());
            rest = next;
        }
    }
    Some((id, out))
}

fn hex(text: &str) -> Option<u64> {
    u64::from_str_radix(text.strip_prefix("0x").unwrap_or(text), 16).ok()
}

/// The entry of process `pid` of program `exe` among these events (XML), if Windows wrote one.
pub(crate) fn find(events: &[String], exe: &str, pid: u32) -> Option<Entry> {
    let events: Vec<_> = events.iter().filter_map(|e| values(e)).collect();
    let crash = events.iter().find(|(id, v)| {
        *id == 1000 && v.first().is_some_and(|app| app.eq_ignore_ascii_case(exe)) && v.get(8).and_then(|p| hex(p)) == Some(pid.into())
    })?;
    let v = &crash.1;
    let code = u32::try_from(hex(v.get(6)?)?).ok()?;
    let name = *v.get(3)?;
    let still = name.strip_suffix("_unloaded");
    let module = match known_module(still.unwrap_or(name)) {
        Some(i) => Module::Known(i, hex(v.get(7)?)?),
        None => Module::External,
    };
    let report = v.get(12).filter(|r| !r.is_empty());
    let kind = events.iter().find(|(id, w)| *id == 1001 && report.is_some() && w.get(19) == report).and_then(|(_, w)| {
        (w.get(12).and_then(|c| hex(c)) == Some(code.into())).then(|| hex(w.get(13)?)).flatten()
    });
    Some(Entry { code, module, kind: kind.and_then(|k| u32::try_from(k).ok()), unloaded: still.is_some() })
}

/// The crash events of the last `seconds`, the newest first (`None` when the log cannot be read).
#[cfg(windows)]
pub(crate) fn recent(seconds: i64) -> Option<Vec<String>> {
    // Plenty: one computer's crashes since the app's last sign of life.
    events("Application", "(Provider[@Name='Application Error'] or Provider[@Name='Windows Error Reporting']) and (EventID=1000 or EventID=1001)", seconds, 64) // i18n: not shown (a query)
}

/// The newest `most` events of `channel` that are `which` (an XPath of an event's System part) of the last `seconds`, as XML.
#[cfg(windows)]
pub(super) fn events(channel: &str, which: &str, seconds: i64, most: usize) -> Option<Vec<String>> {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    type Query = unsafe extern "system" fn(Handle, *const u16, *const u16, u32) -> Handle;
    type Next = unsafe extern "system" fn(Handle, u32, *mut Handle, u32, u32, *mut u32) -> i32;
    type Render = unsafe extern "system" fn(Handle, Handle, u32, u32, *mut c_void, *mut u32, *mut u32) -> i32;
    type Close = unsafe extern "system" fn(Handle) -> i32;
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
        fn GetProcAddress(module: Handle, name: *const u8) -> Handle;
    }
    const SYSTEM32: u32 = 0x0800;
    const CHANNEL: u32 = 0x1;
    const NEWEST_FIRST: u32 = 0x200;
    const AS_XML: u32 = 1;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let query = format!(
        "*[System[{which} and TimeCreated[timediff(@SystemTime) <= {}]]]", // i18n: not shown (a query)
        seconds.clamp(60, 30 * 86_400) * 1000
    );
    let mut out = Vec::new();
    // Loaded here and not with the app: it is read after a crash only.
    // SAFETY: a system library by its name, its functions with their documented signatures; each handle closed once.
    unsafe {
        let library = LoadLibraryExW(wide("wevtapi.dll").as_ptr(), std::ptr::null_mut(), SYSTEM32);
        if library.is_null() {
            return None;
        }
        let at = |name: &std::ffi::CStr| Some(GetProcAddress(library, name.as_ptr().cast())).filter(|p| !p.is_null());
        let (Some(open), Some(next), Some(render), Some(close)) = (at(c"EvtQuery"), at(c"EvtNext"), at(c"EvtRender"), at(c"EvtClose")) else { return None };
        let open = std::mem::transmute::<Handle, Query>(open);
        let next = std::mem::transmute::<Handle, Next>(next);
        let render = std::mem::transmute::<Handle, Render>(render);
        let close = std::mem::transmute::<Handle, Close>(close);
        let found = open(std::ptr::null_mut(), wide(channel).as_ptr(), wide(&query).as_ptr(), CHANNEL | NEWEST_FIRST);
        if found.is_null() {
            return None;
        }
        while out.len() < most {
            let (mut event, mut n) = (std::ptr::null_mut(), 0u32);
            if next(found, 1, &mut event, 2000, 0, &mut n) == 0 || n == 0 {
                break;
            }
            let (mut buffer, mut used, mut count) = (vec![0u16; 16 * 1024], 0u32, 0u32);
            if render(std::ptr::null_mut(), event, AS_XML, (buffer.len() * 2) as u32, buffer.as_mut_ptr().cast(), &mut used, &mut count) != 0 {
                buffer.truncate(used as usize / 2);
                out.push(String::from_utf16_lossy(&buffer).trim_end_matches('\0').to_string());
            }
            close(event);
        }
        close(found);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRASH: &str = "<Event><System><Provider Name='Application Error'/><EventID>1000</EventID></System><EventData><Data Name='AppName'>orbiters-desktop.exe</Data><Data Name='AppVersion'>0.3.17.30</Data><Data Name='AppTimeStamp'>6b2b08b0</Data><Data Name='ModuleName'>UCRTBASE.dll</Data><Data Name='ModuleVersion'>10.0.22621.3593</Data><Data Name='ModuleTimeStamp'>10c46e71</Data><Data Name='ExceptionCode'>c0000409</Data><Data Name='FaultingOffset'>000000000007f6fe</Data><Data Name='ProcessId'>0x4ef4</Data><Data Name='ProcessCreationTime'>0x1dd926d0478aa61</Data><Data Name='AppPath'>C:\\Users\\A Person\\orbiters-desktop.exe</Data><Data Name='ModulePath'>C:\\Windows\\System32\\ucrtbase.dll</Data><Data Name='IntegratorReportId'>c6650afc</Data><Data Name='PackageFullName'/><Data Name='PackageRelativeAppId'></Data></EventData></Event>";
    const REPORT: &str = "<Event><System><Provider Name='Windows Error Reporting'/><EventID Qualifiers='0'>1001</EventID></System><EventData><Data>17</Data><Data>5</Data><Data>BEX64</Data><Data>Not available</Data><Data>0</Data><Data>orbiters-desktop.exe</Data><Data>0.3.17.30</Data><Data>6b2b08b0</Data><Data>ucrtbase.dll</Data><Data>10.0</Data><Data>10c46e71</Data><Data>000000000007f6fe</Data><Data>c0000409</Data><Data>0000000000000007</Data><Data/><Data>\\?\\C:\\x</Data><Data>\\?\\C:\\y</Data><Data></Data><Data>0</Data><Data>c6650afc</Data></EventData></Event>";

    #[test]
    fn windows_entry_of_a_fail_fast_is_read_for_that_process_only() {
        let events = [REPORT.to_string(), CRASH.to_string()];
        let ucrt = known_module("ucrtbase.dll").unwrap();
        let entry = Entry { code: 0xC000_0409, module: Module::Known(ucrt, 0x7F6FE), kind: Some(7), unloaded: false };
        assert_eq!(find(&events, "orbiters-desktop.exe", 0x4EF4), Some(entry));
        assert_eq!(find(&events[1..], "orbiters-desktop.exe", 0x4EF4), Some(Entry { kind: None, ..entry }), "event 1001 comes seconds later");
        assert_eq!(find(&events, "orbiters-desktop.exe", 1), None, "another process");
        assert_eq!(find(&events, "orbiters-capture.exe", 0x4EF4), None, "another program");
        let unnamed = CRASH.replace("UCRTBASE.dll", "A Person's.dll").replace("0x4ef4", "4ef4");
        assert_eq!(find(&[unnamed], "orbiters-desktop.exe", 0x4EF4).unwrap().module, Module::External, "a module of no list is not named");
        assert_eq!(find(&["<Event>".into(), String::new()], "orbiters-desktop.exe", 1), None);
        // Production 58841: the app's own record says "no module"; Windows' names the library that was there.
        let gone = CRASH.replace("UCRTBASE.dll", "vrclient_x64.dll_unloaded").replace("c0000409", "c0000005");
        let gone = find(&[gone], "orbiters-desktop.exe", 0x4EF4).unwrap();
        assert_eq!((gone.module, gone.unloaded), (Module::Known(known_module("vrclient_x64.dll").unwrap(), 0x7F6FE), true));
        assert_eq!(gone.said(), "; as Windows recorded it, in a library unloaded before");
    }

    /// Production 60432: the avatar's process ended with 0xC0000409 and the line had that number alone.
    #[test]
    fn what_windows_wrote_goes_into_the_line_of_a_process_that_ended() {
        let of = |events: &[String], read| Recorded(Looked { entry: find(events, "orbiters-desktop.exe", 0x4EF4), read }).to_string();
        assert_eq!(of(&[REPORT.into(), CRASH.into()], true), ": exception 0xC0000409 in ucrtbase.dll at +0x7F6FE; as Windows recorded it (kind 7)");
        assert_eq!(of(&[CRASH.replace("UCRTBASE.dll", "A Person's.dll")], true), ": exception 0xC0000409 in a module not of the app's list; as Windows recorded it");
        assert_eq!((of(&[], true).as_str(), of(&[], false).as_str()), ("; Windows recorded nothing of it", "; Windows' record of it could not be read"));
        assert!(Recorded::is_of(0xC000_0409_u32 as i32) && Recorded::is_of(0xC000_0005_u32 as i32));
        assert!(![0, 1, 5, 101, -1, 0x4C56_0000].into_iter().any(Recorded::is_of));
    }

    /// A process that aborts on purpose, as Windows writes it: `cargo test -p orbiters-core windows_writes -- --ignored`.
    /// (It leaves an entry in this computer's Application log.)
    #[cfg(windows)]
    #[test]
    #[ignore = "aborts a process and waits for Windows' entry of it"]
    fn windows_writes_an_abort_and_it_is_found() {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetErrorMode(mode: u32) -> u32;
        }
        if std::env::var_os("ORBITERS_TEST_ABORT").is_some() {
            // SAFETY: this process's own error mode: Windows Error Reporting on.
            unsafe { SetErrorMode(0) };
            std::process::abort();
        }
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "diagnostics::crash_log::tests::windows_writes_an_abort_and_it_is_found", "--ignored"])
            .env("ORBITERS_TEST_ABORT", "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        assert_eq!(child.wait().unwrap().code().map(|c| c as u32), Some(0xC000_0409));
        let exe = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let found = find(&recent(120).unwrap(), &exe, pid);
            println!("{found:?}");
            if let Some(Entry { code, kind: Some(kind), .. }) = found {
                assert_eq!((code, kind), (0xC000_0409, 7));
                return;
            }
            assert!(std::time::Instant::now() < until, "no whole entry in a minute: {found:?}");
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }
}
