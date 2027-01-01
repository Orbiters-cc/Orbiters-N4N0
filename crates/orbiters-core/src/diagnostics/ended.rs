//! Why a run of the service ended without quitting (batch 1214). Production report 484 (13 runs of 6 people over five
//! days) said only "it crashed, or it was ended from outside", with the last lines of the log: nobody could tell a crash
//! from a kill. What the next start says now, each from what the run itself left, and only what it left while the person's
//! diagnostics were on (the run's mark and its crash record are bound to the consent's generation, [`super::Run`]):
//!
//! - an error the service stopped on (`main` returned it): its kinds and codes ([`super::ended_on_error`]);
//! - a crash Windows was about to end it for (an exception nobody handled): its code, and the module it happened in when
//!   that is one of [`KNOWN_MODULES`] (with the offset there), else "a module not of the app's list" ([`crash`]: a record of
//!   fixed size in a file mapped at start, written by the top-level exception filter without a call into the system);
//! - a panic of its main thread: the crash record the panic hook wrote for that run (its place in the source); a panic of
//!   another thread is said beside, not as the cause (the run may have gone on after it);
//! - otherwise how long it ran, its last sign of life (the mark is rewritten every [`ALIVE_EVERY`]) and its memory then,
//!   and whether it was the installed app or a copy elsewhere: the cause is unknown.
//!
//! A run that Windows ended with its sign-in or its start is not reported at all ([`super::ended_badly`]).

use std::path::Path;
use std::time::Duration;

/// The crash record of the run, beside its mark: a file of [`RECORD_SIZE`] bytes, mapped while the run's diagnostics are on.
pub(crate) const CRASH_RECORD: &str = "service-crash.bin";
/// The text note builds before this one left: removed, never read.
pub(crate) const OLD_CRASH_NOTE: &str = "service-crash.txt";
/// How often the run's mark says it is alive.
pub(crate) const ALIVE_EVERY: Duration = Duration::from_secs(60);

/// The modules a report may name (lower case): the app's own, and Windows', the graphics drivers', SteamVR's and the codecs'
/// that a crash of the service can happen in. Any other is "a module not of the app's list": a module's name can be anything
/// (a folder's, a person's), so only these words ever reach a report.
pub(crate) const KNOWN_MODULES: &[&str] = &[
    // The app's.
    "orbiters-desktop.exe",
    "orbiters-capture.exe",
    "orbiters-call.exe",
    "orbiters-voice.exe",
    "orbiters-reconstruct.exe",
    "orbiters-setup.exe",
    "driver_orbiters_smooth.dll",
    "onnxruntime.dll",
    "onnxruntime_providers_shared.dll",
    "sherpa-onnx-c-api.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "msvcp140.dll",
    "ucrtbase.dll",
    // Windows'.
    "ntdll.dll",
    "kernel32.dll",
    "kernelbase.dll",
    "user32.dll",
    "win32u.dll",
    "gdi32.dll",
    "gdi32full.dll",
    "combase.dll",
    "ole32.dll",
    "oleaut32.dll",
    "rpcrt4.dll",
    "shell32.dll",
    "shcore.dll",
    "windows.storage.dll",
    "advapi32.dll",
    "sechost.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "crypt32.dll",
    "ncrypt.dll",
    "ws2_32.dll",
    "mswsock.dll",
    "winhttp.dll",
    "dnsapi.dll",
    "iphlpapi.dll",
    "uxtheme.dll",
    "dwmapi.dll",
    "comctl32.dll",
    "imm32.dll",
    "msctf.dll",
    "textinputframework.dll",
    "coremessaging.dll",
    "windows.ui.dll",
    "inputhost.dll",
    "hid.dll",
    "setupapi.dll",
    "cfgmgr32.dll",
    "powrprof.dll",
    "dbghelp.dll",
    "dbgcore.dll",
    // Graphics.
    "d3d11.dll",
    "d3d12.dll",
    "d3d12core.dll",
    "dxgi.dll",
    "dxcore.dll",
    "dcomp.dll",
    "d3dcompiler_47.dll",
    "d3d10warp.dll",
    "opengl32.dll",
    "vulkan-1.dll",
    "nvwgf2umx.dll",
    "nvldumdx.dll",
    "nvd3dumx.dll",
    "nvoglv64.dll",
    "nvgpucomp64.dll",
    "nvapi64.dll",
    "nvcuda.dll",
    "nvencodeapi64.dll",
    "nvcuvid.dll",
    "amdxx64.dll",
    "amdxc64.dll",
    "atidxx64.dll",
    "atiuxp64.dll",
    "amdvlk64.dll",
    "amfrt64.dll",
    "igd10iumd64.dll",
    "igd12umd64.dll",
    "igc64.dll",
    "igdgmm64.dll",
    "intelocl64.dll",
    // SteamVR.
    "openvr_api.dll",
    "vrclient_x64.dll",
    // Sound and video.
    "audioses.dll",
    "mmdevapi.dll",
    "avrt.dll",
    "xaudio2_9.dll",
    "mfplat.dll",
    "mfreadwrite.dll",
    "mf.dll",
    "mfcore.dll",
    "msmpeg2vdec.dll",
    "msmpeg2enc.dll",
    "mfh264enc.dll",
    "windows.media.dll",
    "windows.graphics.dll",
    "graphics-capture.dll",
];

/// A module's index in [`KNOWN_MODULES`] by its file name (any case), if it is one.
pub(crate) fn known_module(name: &str) -> Option<usize> {
    KNOWN_MODULES.iter().position(|k| k.eq_ignore_ascii_case(name))
}

/// The size of a crash record, and its layout: magic (8), generation (8), session (16), code (4), module (2), reserved (2),
/// offset (8; of memory refused: the bytes asked for), done (4), then of memory refused the MB Windows had left to give, the most it can
/// give and the MB of memory free (4 each; the last two 0 in a record of before them); of a crash at an address of no module who called
/// there: its module's index and one (2, 0: not known), reserved (2), its offset (8); else zero.
pub(crate) const RECORD_SIZE: usize = 64;
const MAGIC: &[u8; 8] = b"N4N0CRS1";
const AT_CODE: usize = 32;
const AT_MODULE: usize = 36;
const AT_OFFSET: usize = 40;
const AT_DONE: usize = 48;
const AT_LEFT: usize = 52;
const AT_LIMIT: usize = 56;
const AT_FREE: usize = 60;
const AT_CALLER: usize = 52;
const AT_CALLED_FROM: usize = 56;
/// The module of a crash record: not one of [`KNOWN_MODULES`], or no module the run knew of at the address.
const EXTERNAL: u16 = 0xFFFF;
const NO_MODULE: u16 = 0xFFFE;
/// The code of a record that says Windows refused the app memory (STATUS_NO_MEMORY): Rust ends the process then without an
/// exception or a panic (0xC0000409, as any `abort`).
const NO_MEMORY: u32 = 0xC000_0017;
/// The code Windows ends a process with that ended itself at once (`abort`): what a refused allocation comes to.
const ABORTED: u32 = 0xC000_0409;

/// Where a crash happened, as a record says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Module {
    /// [`KNOWN_MODULES`]'s, at this offset.
    Known(usize, u64),
    External,
    None,
}

/// What a crash record of a run says, read back and checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub generation: u64,
    pub session: [u8; 16],
    pub code: u32,
    pub module: Module,
    /// Of memory refused: what was asked for and what Windows had.
    pub refused: Option<Refused>,
    /// Of a crash at an address of no module: the code that called there (a module of the list and the offset in it). Of one in
    /// a library or a driver, or of a full stack: the app's own code nearest on the stack.
    pub caller: Option<(usize, u64)>,
}

/// Memory Windows refused (a huge ask with much left is the app's own fault, a small one with nothing left a full computer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refused {
    pub asked: u64,
    /// The MB Windows had left to give, the most it can give (memory and page file; 0: a record of before this field) and the MB of memory
    /// free.
    pub left_mb: u32,
    pub limit_mb: u32,
    pub free_mb: u32,
}

impl Refused {
    fn said(&self) -> String {
        let mut said = format!("refused: {} bytes asked for, {} MB left to give", self.asked, self.left_mb); // i18n: not shown (a report)
        if self.limit_mb > 0 {
            said.push_str(&format!(" of {} MB, {} MB of memory free", self.limit_mb, self.free_mb)); // i18n: not shown (a report)
        }
        said
    }
}

/// The crash record a run is said to have ended of, given the code Windows ended it with if anything saw it, and what is only a fact of it.
/// Memory refused leaves a record even when what asked goes on without it: a run that then ended with another code (Task Manager's, a crash of
/// its own) did not end of that.
pub(crate) fn blamed(record: Option<Record>, code: Option<u32>) -> (Option<Record>, Option<String>) {
    match record {
        Some(Record { refused: Some(refused), .. }) if code.is_some_and(|c| c != ABORTED) => (None, Some(format!("earlier, memory {}", refused.said()))), // i18n: not shown (a report)
        record => (record, None),
    }
}

impl Record {
    /// Whether run `before` wrote it, under the consent it ran with.
    pub(super) fn is_of(&self, before: &super::Running) -> bool {
        self.generation == record_generation(before.generation) && Some(self.session) == session_bytes(&before.session)
    }

    /// `exception 0xC0000005 in d3d11.dll at +0x1A2B3`: words of the app's own and numbers only.
    pub(crate) fn said(&self) -> String {
        let code = self.code;
        if code == NO_MEMORY && self.module == Module::None {
            return "Windows had no memory left to give it".into(); // i18n: not shown (a report)
        }
        match self.module {
            Module::Known(i, offset) => {
                let from = self.caller.map(|(i, offset)| format!(", called from {} at +0x{offset:X}", KNOWN_MODULES[i])).unwrap_or_default(); // i18n: not shown (a report)
                format!("exception 0x{code:08X} in {} at +0x{offset:X}{from}", KNOWN_MODULES[i]) // i18n: not shown (a report)
            }
            Module::External => {
                let from = self.caller.map(|(i, offset)| format!(", called from {} at +0x{offset:X}", KNOWN_MODULES[i])).unwrap_or_default(); // i18n: not shown (a report)
                format!("exception 0x{code:08X} in a module not of the app's list{from}") // i18n: not shown (a report)
            }
            Module::None => match self.caller {
                Some((i, offset)) => format!("exception 0x{code:08X} at an address of no module, called from {} at +0x{offset:X}", KNOWN_MODULES[i]), // i18n: not shown (a report)
                None => format!("exception 0x{code:08X} at an address of no module known to the run"), // i18n: not shown (a report)
            },
        }
    }
}

/// A run's session id (32 hex digits) as the record keeps it.
pub(crate) fn session_bytes(session: &str) -> Option<[u8; 16]> {
    if session.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(session.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// The record armed for a run: its header, nothing happened yet.
pub(crate) fn header(session: [u8; 16], generation: u64) -> [u8; RECORD_SIZE] {
    let mut bytes = [0u8; RECORD_SIZE];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..16].copy_from_slice(&generation.to_le_bytes());
    bytes[16..32].copy_from_slice(&session);
    bytes
}

/// A record as the filter left it, if it is one of this format, whole and written (anything else: none).
pub(crate) fn parse(bytes: &[u8]) -> Option<Record> {
    if bytes.len() != RECORD_SIZE || &bytes[..8] != MAGIC {
        return None;
    }
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or_default());
    let u64_at = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or_default());
    if u32_at(AT_DONE) != 1 || u16_at(AT_MODULE + 2) != 0 {
        return None;
    }
    let nowhere = u16_at(AT_MODULE) == NO_MODULE;
    let refused = (u32_at(AT_CODE) == NO_MEMORY && nowhere).then(|| Refused {
        asked: u64_at(AT_OFFSET),
        left_mb: u32_at(AT_LEFT),
        limit_mb: u32_at(AT_LIMIT),
        free_mb: u32_at(AT_FREE),
    });
    let caller = match u16_at(AT_CALLER) {
        i if refused.is_none() && i > 0 && usize::from(i) <= KNOWN_MODULES.len() && u16_at(AT_CALLER + 2) == 0 => {
            Some((usize::from(i) - 1, u64_at(AT_CALLED_FROM)))
        }
        _ => None,
    };
    if refused.is_none() && caller.is_none() && bytes[AT_LEFT..].iter().any(|b| *b != 0) {
        return None;
    }
    let module = match u16_at(AT_MODULE) {
        EXTERNAL => Module::External,
        NO_MODULE => Module::None,
        i if usize::from(i) < KNOWN_MODULES.len() => Module::Known(usize::from(i), u64_at(AT_OFFSET)),
        _ => return None,
    };
    if refused.is_none() && !matches!(module, Module::Known(..)) && u64_at(AT_OFFSET) != 0 {
        return None;
    }
    Some(Record { generation: u64_at(8), session: bytes[16..32].try_into().ok()?, code: u32_at(AT_CODE), module, refused, caller })
}

/// The crash record of the run before, if it left one (and it is gone either way: it is that run's alone), with the text
/// note of older builds (removed unread).
pub(crate) fn take_crash_record(dir: &Path) -> Option<Record> {
    let _ = std::fs::remove_file(dir.join(OLD_CRASH_NOTE));
    let path = dir.join(CRASH_RECORD);
    let bytes = std::fs::read(&path).ok();
    let _ = std::fs::remove_file(&path);
    parse(&bytes?)
}

/// What the next start's report of a run that ended without quitting says: its message (the issue's title, grouped by
/// cause) and its facts.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Why {
    pub message: String,
    pub facts: String,
}

/// A panic of that run, from its crash record: its place in the source, its words (the source's own, or withheld) and
/// whether it was its main thread's (a panic there ends the process; elsewhere the run may have gone on).
pub(crate) struct Panic<'a> {
    pub place: &'a str,
    pub message: &'a str,
    pub fatal: bool,
}

/// The message of a run nothing is known of.
pub(crate) const UNKNOWN: &str = "The previous run of the app ended without quitting; the cause is unknown: no error, crash or panic of it was recorded."; // i18n: not shown (a report)

/// The report of `before`, a run that ended without quitting, seen at `now` (seconds since 1970), with the crash record it
/// left and its panic, if any (both already checked to be that run's).
pub(crate) fn why(before: &super::Running, crash: Option<&Record>, panic: Option<Panic<'_>>, now: i64) -> Why {
    let fatal_panic = panic.as_ref().filter(|p| p.fatal);
    let message = match (before.error.as_deref(), crash, fatal_panic) {
        (Some(error), _, _) => format!("The previous run of the app stopped on an error: {error}."), // i18n: not shown (a report)
        (None, Some(crash), _) => format!("The previous run of the app crashed: {}.", crash.said()), // i18n: not shown (a report)
        (None, None, Some(panic)) => format!("The previous run of the app ended after a panic at {}: {}", panic.place, panic.message), // i18n: not shown (a report)
        // Nothing of its own: a kill, a hang, a fail-fast, a crash its filter did not see. Nothing tells them apart.
        (None, None, None) => UNKNOWN.into(),
    };
    let mut facts = vec!["service · the previous run's mark was still there at this start".to_string()]; // i18n: not shown (a report)
    if before.alive > 0 {
        facts.push(format!("its last sign of life {} after it started, {} before this start", span(before.alive - before.started), span(now - before.alive))); // i18n: not shown (a report)
    } else {
        facts.push(format!("it started {} before this start, no later sign of life", span(now - before.started))); // i18n: not shown (a report)
    }
    if let Some(mb) = before.memory_mb {
        facts.push(format!("its memory then {mb} MB")); // i18n: not shown (a report)
    }
    if let Some((left, limit)) = before.left_mb.zip(before.limit_mb) {
        facts.push(format!("the computer then had {left} MB of {limit} MB left to give")); // i18n: not shown (a report)
    }
    if let Some(holders) = &before.holders {
        facts.push(holders.to_string());
    }
    if let Some(refused) = crash.and_then(|c| c.refused) {
        facts.push(refused.said());
    }
    if let Some(installed) = before.installed {
        facts.push(format!("the installed app: {}", if installed { "yes" } else { "no (a copy elsewhere)" })); // i18n: not shown (a report)
    }
    if let Some(panic) = panic.as_ref().filter(|p| !p.fatal || before.error.is_some() || crash.is_some()) {
        facts.push(format!("a panic of it at {} (not known to have ended it)", panic.place)); // i18n: not shown (a report)
    }
    Why { message, facts: facts.join(" · ") }
}

/// A duration in whole units a person reads (`3 h 12 min`, `45 s`).
fn span(seconds: i64) -> String {
    let s = seconds.max(0);
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// The panic of run `session` among the crash records waiting in `dir`, if one is, collected under consent `generation` (the
/// one its hook took when the panic began, second look D): its place, its words and whether its thread was the main one.
pub(crate) fn panic_of(dir: &Path, session: &str, generation: u128) -> Option<(String, String, bool)> {
    super::spool::crash_records(dir).iter().rev().find_map(|path| {
        let crash: super::Crash = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (generation != 0 && crash.generation == generation && crash.session == session && crash.role == "service")
            .then(|| (crash.place, crash.message, crash.thread == "main"))
    })
}

/// What a crash record keeps of consent `generation` (its low 64 bits: the record's field).
pub(crate) fn record_generation(generation: u128) -> u64 {
    generation as u64
}

/// Whether this process is the installed app's (its folder has the installer's `install.json`), not a copy elsewhere.
pub fn installed() -> Option<bool> {
    let exe = std::env::current_exe().ok()?;
    match exe.parent()?.join("install.json").metadata() {
        Ok(meta) => Some(meta.is_file()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

/// The memory this process holds of its own (private bytes), in MB.
#[cfg(windows)]
pub(crate) fn memory_mb() -> Option<u64> {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        peak_paged_pool: usize,
        paged_pool: usize,
        peak_nonpaged_pool: usize,
        nonpaged_pool: usize,
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(process: *mut std::ffi::c_void, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Counters::default() };
    // SAFETY: this process's pseudo-handle and a structure of ours with its size.
    (unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0).then(|| (c.private >> 20) as u64)
}

#[cfg(not(windows))]
pub(crate) fn memory_mb() -> Option<u64> {
    None
}

/// The MB Windows can still give programs, and the most it can (memory and page file).
#[cfg(windows)]
pub(crate) fn computer_mb() -> Option<(u64, u64)> {
    crash::computer().map(|(left, limit, _)| (left.into(), limit.into()))
}

#[cfg(not(windows))]
pub(crate) fn computer_mb() -> Option<(u64, u64)> {
    None
}

/// The times Windows refused this process memory and gave it a moment later since this was last asked, with the longest wait in ms.
#[cfg(windows)]
pub(crate) fn memory_waits() -> Option<(u64, u64)> {
    crash::waits()
}

#[cfg(not(windows))]
pub(crate) fn memory_waits() -> Option<(u64, u64)> {
    None
}

/// From now on an exception that would end this process (nobody handled it) is written in the record at `dir`'s
/// [`CRASH_RECORD`], bound to run `session` and consent `generation`. Windows' own handling goes on after.
#[cfg(windows)]
pub(crate) fn arm(dir: &Path, session: [u8; 16], generation: u64) -> std::io::Result<()> {
    crash::arm(&dir.join(CRASH_RECORD), session, generation)
}

#[cfg(not(windows))]
pub(crate) fn arm(_dir: &Path, _session: [u8; 16], _generation: u64) -> std::io::Result<()> {
    Ok(())
}

/// No crash is written any more, and the record is gone (diagnostics turned off, or a quit).
#[cfg(windows)]
pub(crate) fn disarm() {
    crash::disarm();
}

#[cfg(not(windows))]
pub(crate) fn disarm() {}

/// The table of the modules loaded now, for the filter (the heartbeat calls it: a module loaded since is "no module").
#[cfg(windows)]
pub(crate) fn refresh_modules() {
    crash::refresh_modules();
}

#[cfg(not(windows))]
pub(crate) fn refresh_modules() {}

/// A record [`disarm`] could not let go of while a filter was writing it is let go of now, if none is (the heartbeat).
#[cfg(windows)]
pub(crate) fn retry_cleanup() {
    crash::retry_cleanup();
}

#[cfg(not(windows))]
pub(crate) fn retry_cleanup() {}

/// The filter and what it writes. In the filter only reads of tables made before and writes into a view mapped before: no
/// call into the system (no loader query, no file opened, nothing flushed), no allocation, no lock; then the filter of before
/// at once. The mapped view's bytes reach the file when the process is gone (the system writes a file's mapped pages back).
#[cfg(windows)]
pub(crate) mod crash {
    use super::{header, known_module, ABORTED, AT_CALLED_FROM, AT_CALLER, AT_CODE, AT_DONE, AT_FREE, AT_LEFT, AT_LIMIT, AT_MODULE, AT_OFFSET};
    use super::super::big_blocks;
    use super::{EXTERNAL, KNOWN_MODULES, NO_MEMORY, NO_MODULE, RECORD_SIZE};
    use crate::locks::*;
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle as _;
    use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Mutex, Once};
    use std::time::{Duration, Instant};

    #[repr(C)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        record: *mut ExceptionRecord,
        address: *mut c_void,
        parameters: u32,
        information: [usize; 15],
    }

    #[repr(C)]
    pub(crate) struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut c_void,
    }

    #[repr(C)]
    struct ModuleInfo {
        base: *mut c_void,
        size: u32,
        entry: *mut c_void,
    }

    type Filter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

    /// C's `abort` (a C or C++ library's: Rust's own does not come by here).
    const SIGABRT: i32 = 22;

    // The C runtime's (ucrtbase.dll), the one the app's libraries share.
    unsafe extern "C" {
        fn signal(number: i32, handler: Option<unsafe extern "C" fn(i32)>) -> *mut c_void;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn SetUnhandledExceptionFilter(filter: Option<Filter>) -> Option<Filter>;
        fn GetCurrentProcess() -> *mut c_void;
        fn RtlCaptureStackBackTrace(skip: u32, count: u32, frames: *mut *mut c_void, hash: *mut u32) -> u16;
        fn K32EnumProcessModules(process: *mut c_void, modules: *mut *mut c_void, cb: u32, needed: *mut u32) -> i32;
        fn K32GetModuleInformation(process: *mut c_void, module: *mut c_void, info: *mut ModuleInfo, cb: u32) -> i32;
        fn K32GetModuleBaseNameW(process: *mut c_void, module: *mut c_void, name: *mut u16, size: u32) -> u32;
        fn CreateFileMappingW(file: *mut c_void, attributes: *const c_void, protect: u32, high: u32, low: u32, name: *const u16) -> *mut c_void;
        fn MapViewOfFile(mapping: *mut c_void, access: u32, high: u32, low: u32, bytes: usize) -> *mut c_void;
        fn UnmapViewOfFile(view: *const c_void) -> i32;
        fn VirtualLock(address: *mut c_void, size: usize) -> i32;
        fn VirtualUnlock(address: *mut c_void, size: usize) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
        fn Sleep(ms: u32);
    }

    /// Windows' MEMORYSTATUSEX.
    #[repr(C)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        /// Memory (total, left), what can be given to programs (total, left to this one), addresses (total, left), extended.
        bytes: [u64; 7],
    }

    /// The MB Windows can still give this process, the most it can give, and the MB of memory free. Allocates nothing.
    pub(super) fn computer() -> Option<(u32, u32, u32)> {
        let mut status = MemoryStatus { length: std::mem::size_of::<MemoryStatus>() as u32, load: 0, bytes: [0; 7] };
        // SAFETY: a structure of ours that says its size.
        let asked = unsafe { GlobalMemoryStatusEx(&mut status) };
        let mb = |i: usize| u32::try_from(status.bytes[i] >> 20).unwrap_or(u32::MAX);
        (asked != 0).then(|| (mb(3), mb(2), mb(1)))
    }

    /// How often memory Windows refused is asked for again, and for how long in all. A refusal is often a moment's: Windows says no while it
    /// makes its page file larger, or until the program that took the last of it has ended. A process of the app ended at once for it, 20
    /// times in the reports of 2026-12.
    const ASK_EVERY_MS: u32 = 50;
    const ASK_AGAIN: u32 = 100;
    /// The most that is waited for: a larger ask is not refused for want of a moment.
    const WAITED_FOR: usize = 256 << 20;
    static WAITS: AtomicU64 = AtomicU64::new(0);
    static LONGEST_WAIT_MS: AtomicU64 = AtomicU64::new(0);

    pub(super) fn waits() -> Option<(u64, u64)> {
        let n = WAITS.swap(0, Ordering::Relaxed);
        let longest = LONGEST_WAIT_MS.swap(0, Ordering::Relaxed);
        (n > 0).then_some((n, longest))
    }

    const CONTINUE_SEARCH: i32 = 0;
    const PAGE_READWRITE: u32 = 0x04;
    const FILE_MAP_WRITE: u32 = 0x0002;

    /// The modules of the process: a fixed table, two of them (the filter reads the one [`ACTIVE`] names while the other
    /// is made again).
    const SLOTS: usize = 1024;

    struct Table {
        count: AtomicUsize,
        start: [AtomicUsize; SLOTS],
        end: [AtomicUsize; SLOTS],
        name: [AtomicU16; SLOTS],
    }

    impl Table {
        const fn new() -> Self {
            Self {
                count: AtomicUsize::new(0),
                start: [const { AtomicUsize::new(0) }; SLOTS],
                end: [const { AtomicUsize::new(0) }; SLOTS],
                name: [const { AtomicU16::new(0) }; SLOTS],
            }
        }
    }

    static TABLES: [Table; 2] = [const { Table::new() }; 2];
    static ACTIVE: AtomicUsize = AtomicUsize::new(0);
    static REFRESHING: Mutex<()> = Mutex::new(());

    /// The view of the record while armed; the filter writes there only while [`ARMED`], counted in [`BUSY`].
    static VIEW: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());
    static ARMED: AtomicBool = AtomicBool::new(false);
    static BUSY: AtomicUsize = AtomicUsize::new(0);
    static WRITTEN: AtomicBool = AtomicBool::new(false);
    static PREVIOUS: AtomicUsize = AtomicUsize::new(0);
    static INSTALLED: Once = Once::new();

    /// What the view is mapped from, kept until it is disarmed.
    struct Armed {
        file: std::fs::File,
        mapping: usize,
        view: usize,
        path: std::path::PathBuf,
    }

    static ARM: Mutex<Option<Armed>> = Mutex::new(None);

    /// The table made again from the modules loaded now: each one's range and its index in the list (or external).
    pub(crate) fn refresh_modules() {
        let _one = REFRESHING.locked();
        let mut modules = vec![std::ptr::null_mut::<c_void>(); SLOTS];
        let mut needed = 0u32;
        // SAFETY: no arguments: this process's pseudo-handle.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: this process's pseudo-handle and a buffer of ours with its size in bytes.
        if unsafe { K32EnumProcessModules(process, modules.as_mut_ptr(), (SLOTS * std::mem::size_of::<*mut c_void>()) as u32, &mut needed) } == 0 {
            return;
        }
        let count = (needed as usize / std::mem::size_of::<*mut c_void>()).min(SLOTS);
        let next = 1 - ACTIVE.load(Ordering::Acquire);
        let table = &TABLES[next];
        table.count.store(0, Ordering::Release);
        let mut n = 0;
        for &module in &modules[..count] {
            let mut info = ModuleInfo { base: std::ptr::null_mut(), size: 0, entry: std::ptr::null_mut() };
            // SAFETY: a module of this process and a structure of ours with its size.
            if unsafe { K32GetModuleInformation(process, module, &mut info, std::mem::size_of::<ModuleInfo>() as u32) } == 0 {
                continue;
            }
            let mut name = [0u16; 260];
            // SAFETY: a buffer of ours with its size in characters.
            let len = unsafe { K32GetModuleBaseNameW(process, module, name.as_mut_ptr(), name.len() as u32) } as usize;
            // A name cut short, or none, is no name of the list.
            let index = (len > 0 && len < name.len())
                .then(|| String::from_utf16(&name[..len]).ok())
                .flatten()
                .and_then(|n| known_module(&n))
                .and_then(|i| u16::try_from(i).ok())
                .unwrap_or(EXTERNAL);
            table.start[n].store(info.base as usize, Ordering::Relaxed);
            table.end[n].store(info.base as usize + info.size as usize, Ordering::Relaxed);
            table.name[n].store(index, Ordering::Relaxed);
            n += 1;
        }
        table.count.store(n, Ordering::Release);
        ACTIVE.store(next, Ordering::Release);
    }

    /// The record at `path` made again for run `session` and `generation`, mapped, and the filter on.
    pub(crate) fn arm(path: &std::path::Path, session: [u8; 16], generation: u64) -> std::io::Result<()> {
        disarm();
        use std::io::Write as _;
        let mut file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(path)?;
        file.write_all(&header(session, generation))?;
        let handle = file.as_raw_handle();
        // SAFETY: a file of ours, open for reading and writing, of the record's size; the handles are kept in ARM.
        let mapping = unsafe { CreateFileMappingW(handle, std::ptr::null(), PAGE_READWRITE, 0, RECORD_SIZE as u32, std::ptr::null()) };
        if mapping.is_null() {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the mapping just made, its whole size.
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, RECORD_SIZE) };
        if view.is_null() {
            let e = std::io::Error::last_os_error();
            // SAFETY: the mapping just made, not used.
            unsafe { CloseHandle(mapping) };
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
        // The page is touched and kept in memory (Astra 1214 #6, second look I): the filter's write never waits on a page
        // fault. If it cannot be kept, nothing is recorded.
        // SAFETY: the view just mapped, RECORD_SIZE bytes; a read of its first byte and a lock of its page.
        let locked = unsafe {
            let _ = std::ptr::read_volatile(view.cast::<u8>());
            VirtualLock(view, RECORD_SIZE) != 0
        };
        if !locked {
            let e = std::io::Error::last_os_error();
            // SAFETY: the view and the mapping just made, not used.
            unsafe {
                UnmapViewOfFile(view);
                CloseHandle(mapping);
            }
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
        refresh_modules();
        *ARM.locked() = Some(Armed { file, mapping: mapping as usize, view: view as usize, path: path.to_path_buf() });
        WRITTEN.store(false, Ordering::SeqCst);
        VIEW.store(view.cast(), Ordering::SeqCst);
        ARMED.store(true, Ordering::SeqCst);
        INSTALLED.call_once(|| {
            // SAFETY: a function that lives as long as the process; the previous filter is kept and called after ours.
            let previous = unsafe { SetUnhandledExceptionFilter(Some(unhandled)) };
            PREVIOUS.store(previous.map_or(0, |f| f as usize), Ordering::SeqCst);
            // SAFETY: a function that lives as long as the process; `abort` goes on to end the process after it.
            unsafe { signal(SIGABRT, Some(aborting)) };
        });
        Ok(())
    }

    /// The filter writes nothing any more; once a filter that began writing is done (it is ending the process: a second
    /// at most), the view is let go of and the record removed.
    pub(crate) fn disarm() {
        let mut arm = ARM.locked();
        ARMED.store(false, Ordering::SeqCst);
        let until = Instant::now() + Duration::from_secs(1);
        while BUSY.load(Ordering::SeqCst) > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        if BUSY.load(Ordering::SeqCst) > 0 {
            // A filter is still writing: the process ends with it, or, if it goes on, the heartbeat lets go of the view
            // ([`retry_cleanup`]).
            return;
        }
        let_go(&mut arm);
    }

    /// A view [`disarm`] had to leave, let go of once no filter writes.
    pub(crate) fn retry_cleanup() {
        let mut arm = ARM.locked();
        if arm.is_some() && !ARMED.load(Ordering::SeqCst) && BUSY.load(Ordering::SeqCst) == 0 {
            let_go(&mut arm);
        }
    }

    /// The view unlocked and unmapped, the mapping closed, the record removed (not armed, none busy).
    fn let_go(arm: &mut Option<Armed>) {
        VIEW.store(std::ptr::null_mut(), Ordering::SeqCst);
        if let Some(armed) = arm.take() {
            // SAFETY: the view and the mapping made by `arm`, no longer used by the filter (not armed, none busy).
            unsafe {
                VirtualUnlock(armed.view as *mut c_void, RECORD_SIZE);
                UnmapViewOfFile(armed.view as *const c_void);
                CloseHandle(armed.mapping as *mut c_void);
            }
            drop(armed.file);
            let _ = std::fs::remove_file(&armed.path);
        }
    }

    /// `write` with the view, once a run and only while armed.
    fn once(write: impl FnOnce(*mut u8)) {
        BUSY.fetch_add(1, Ordering::SeqCst);
        if ARMED.load(Ordering::SeqCst) && !WRITTEN.swap(true, Ordering::SeqCst) {
            let view = VIEW.load(Ordering::SeqCst);
            if !view.is_null() {
                write(view);
            }
        }
        BUSY.fetch_sub(1, Ordering::SeqCst);
    }

    /// Windows' own allocator, a refusal written in the record: what asked usually ends the process next, and nothing else
    /// would say why. What goes on without that memory and crashes later writes its own crash over it.
    pub struct Memory;

    // SAFETY: every call is `System`'s; [`no_memory`] allocates nothing.
    unsafe impl std::alloc::GlobalAlloc for Memory {
        unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
            // SAFETY: the caller's layout.
            noted(given(layout.size(), || unsafe { std::alloc::System.alloc(layout) }), layout.size())
        }
        unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
            // SAFETY: the caller's layout.
            noted(given(layout.size(), || unsafe { std::alloc::System.alloc_zeroed(layout) }), layout.size())
        }
        unsafe fn dealloc(&self, block: *mut u8, layout: std::alloc::Layout) {
            if layout.size() >= big_blocks::BIG {
                big_blocks::gone(block);
            }
            // SAFETY: a block of `System`'s, as the caller promises.
            unsafe { std::alloc::System.dealloc(block, layout) }
        }
        unsafe fn realloc(&self, block: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
            if layout.size() >= big_blocks::BIG {
                big_blocks::gone(block);
            }
            // SAFETY: a block of `System`'s, as the caller promises; a refusal leaves it as it is.
            let new = given(size, || unsafe { std::alloc::System.realloc(block, layout, size) });
            if new.is_null() { noted(block, layout.size()) } else { noted(new, size) };
            new
        }
    }

    /// A big block is written down ([`big_blocks`]).
    #[inline(always)]
    fn noted(block: *mut u8, size: usize) -> *mut u8 {
        if size >= big_blocks::BIG && !block.is_null() {
            big_blocks::given(block, size);
        }
        block
    }

    #[inline(always)]
    fn given(size: usize, ask: impl Fn() -> *mut u8) -> *mut u8 {
        let block = ask();
        if block.is_null() { ask_again(size, ask) } else { block }
    }

    #[cold]
    fn ask_again(size: usize, ask: impl Fn() -> *mut u8) -> *mut u8 {
        if size <= WAITED_FOR {
            for asked in 1..=ASK_AGAIN {
                // SAFETY: a plain wait.
                unsafe { Sleep(ASK_EVERY_MS) };
                let block = ask();
                if !block.is_null() {
                    WAITS.fetch_add(1, Ordering::Relaxed);
                    LONGEST_WAIT_MS.fetch_max(u64::from(asked * ASK_EVERY_MS), Ordering::Relaxed);
                    return block;
                }
            }
        }
        no_memory(size);
        std::ptr::null_mut()
    }

    #[cold]
    pub(super) fn no_memory(asked: usize) {
        BUSY.fetch_add(1, Ordering::SeqCst);
        let view = VIEW.load(Ordering::SeqCst);
        if ARMED.load(Ordering::SeqCst) && !WRITTEN.load(Ordering::SeqCst) && !view.is_null() {
            // SAFETY: the view is mapped while armed and busy.
            unsafe {
                let (left, limit, free) = computer().unwrap_or_default();
                for (at, mb) in [(AT_LEFT, left), (AT_LIMIT, limit), (AT_FREE, free)] {
                    std::ptr::write_volatile(view.add(at).cast::<u32>(), mb.to_le());
                }
                put(view, NO_MEMORY, (NO_MODULE, asked as u64));
            }
        }
        BUSY.fetch_sub(1, Ordering::SeqCst);
    }

    /// A library called `abort`: who, by the first caller outside the C runtime. Windows' own entry of it names only
    /// ucrtbase.dll.
    unsafe extern "C" fn aborting(_: i32) {
        once(|view| {
            let mut frames = [std::ptr::null_mut::<c_void>(); 16];
            // SAFETY: a buffer of ours with its size; it reads this thread's stack.
            let n = unsafe { RtlCaptureStackBackTrace(1, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) };
            let runtime = [known_module("ucrtbase.dll"), known_module("vcruntime140.dll")];
            let caller = frames[..usize::from(n)].iter().map(|f| *f as usize).find(|f| !runtime.contains(&Some(usize::from(module_at(*f).0))));
            // SAFETY: the view is mapped while armed and busy.
            unsafe { put(clean(view), ABORTED, caller.map_or((NO_MODULE, 0), module_at)) };
        });
    }

    unsafe extern "system" fn unhandled(info: *mut ExceptionPointers) -> i32 {
        // SAFETY: Windows hands the filter the exception's record; the view is mapped while armed and busy.
        once(|view| unsafe { note(info, view) });
        match PREVIOUS.load(Ordering::SeqCst) {
            0 => CONTINUE_SEARCH,
            // SAFETY: the filter that was there before ours, a function of the process.
            previous => unsafe { std::mem::transmute::<usize, Filter>(previous)(info) },
        }
    }

    /// The module an address is in, from the table: its index in the list and the offset, or external, or none.
    fn module_at(address: usize) -> (u16, u64) {
        let table = &TABLES[ACTIVE.load(Ordering::Acquire)];
        let count = table.count.load(Ordering::Acquire).min(SLOTS);
        for i in 0..count {
            let (start, end) = (table.start[i].load(Ordering::Relaxed), table.end[i].load(Ordering::Relaxed));
            if address >= start && address < end {
                let name = table.name[i].load(Ordering::Relaxed);
                return if name == EXTERNAL { (EXTERNAL, 0) } else { (name, (address - start) as u64) };
            }
        }
        (NO_MODULE, 0)
    }

    /// STATUS_STACK_OVERFLOW.
    const STACK_FULL: u32 = 0xC000_00FD;
    /// How much of a stack is looked through for the app's own code (places of eight bytes).
    const LOOKED_AT: usize = 8192;

    /// Whether a module of the table is one of the app's programs.
    fn of_the_app(module: u16) -> bool {
        KNOWN_MODULES.get(usize::from(module)).is_some_and(|name| name.starts_with("orbiters-"))
    }

    unsafe fn note(info: *mut ExceptionPointers, view: *mut u8) {
        // SAFETY: the pointers Windows gave, checked for null.
        let (code, address) = unsafe {
            let record = if info.is_null() { std::ptr::null_mut() } else { (*info).record };
            if record.is_null() { (0, 0) } else { ((*record).code, (*record).address as usize) }
        };
        let place = if address == 0 { (NO_MODULE, 0) } else { module_at(address) };
        // SAFETY: the caller's view.
        unsafe { put(clean(view), code, place) };
        // An address of no module is mostly a call into a library that is gone: who called is the last thing on the stack. A crash
        // in a library or a driver, and a full stack (its address is only where the stack is looked after), say nothing of the app's
        // part either (production 59252, 59699): the nearest code of the app's on the stack is it. Written after the record is
        // whole: a stack that cannot be read costs this alone.
        #[cfg(target_arch = "x86_64")]
        if !info.is_null() {
            /// Where a CONTEXT has its stack pointer (x64).
            const RSP: usize = 0x98;
            // SAFETY: the context Windows gave, checked for null; the top of the stack of the thread that faulted.
            unsafe {
                let context = (*info).context;
                if !context.is_null() {
                    let stack = std::ptr::read_volatile(context.cast::<u8>().add(RSP).cast::<*const usize>());
                    if !stack.is_null() && stack.is_aligned() {
                        let (module, offset) = if place.0 == NO_MODULE {
                            module_at(std::ptr::read_volatile(stack))
                        } else if code == STACK_FULL || !of_the_app(place.0) {
                            // No further than the thread's stack goes (its base, in the thread's block).
                            let base: usize;
                            std::arch::asm!("mov {}, gs:[8]", out(reg) base, options(nostack, pure, readonly));
                            let slots = (base.saturating_sub(stack as usize) / std::mem::size_of::<usize>()).min(LOOKED_AT);
                            (0..slots).map(|i| module_at(std::ptr::read_volatile(stack.add(i)))).find(|m| of_the_app(m.0) && *m != place).unwrap_or((NO_MODULE, 0))
                        } else {
                            (NO_MODULE, 0)
                        };
                        if module != NO_MODULE && module != EXTERNAL {
                            std::ptr::write_volatile(view.add(AT_CALLED_FROM).cast::<u64>(), offset.to_le());
                            std::ptr::write_volatile(view.add(AT_CALLER).cast::<u16>(), (module + 1).to_le());
                        }
                    }
                }
            }
        }
    }

    /// The view with nothing of an earlier refusal after its fields.
    unsafe fn clean(view: *mut u8) -> *mut u8 {
        for at in [AT_LEFT, AT_LIMIT, AT_FREE] {
            // SAFETY: the view is RECORD_SIZE bytes, page-aligned.
            unsafe { std::ptr::write_volatile(view.add(at).cast::<u32>(), 0) };
        }
        view
    }

    /// The code, the module and the offset (or the bytes asked for) written in the view, then that it is whole.
    unsafe fn put(view: *mut u8, code: u32, (module, offset): (u16, u64)) {
        // SAFETY: the view is RECORD_SIZE bytes, page-aligned: each field at its aligned place in it.
        unsafe {
            std::ptr::write_volatile(view.add(AT_CODE).cast::<u32>(), code.to_le());
            std::ptr::write_volatile(view.add(AT_MODULE).cast::<u16>(), module.to_le());
            std::ptr::write_volatile(view.add(AT_OFFSET).cast::<u64>(), offset.to_le());
            AtomicU32::from_ptr(view.add(AT_DONE).cast::<u32>()).store(1u32.to_le(), Ordering::Release);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Second look I: armed, the record's page is locked in memory; a disarm while a filter writes leaves it, and it is let
        /// go of (unlocked, unmapped, removed) once none writes.
        #[test]
        fn the_record_s_page_is_kept_in_memory_and_let_go_of_once_no_filter_writes() {
            let dir = std::env::temp_dir().join(format!("orbiters-crash-page-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("service-crash.bin");
            arm(&path, [3; 16], 7).unwrap();
            let view = VIEW.load(Ordering::SeqCst);
            // SAFETY: the view armed just now; unlocking succeeds only on a locked page, and it is locked again at once.
            unsafe {
                assert!(VirtualUnlock(view.cast(), RECORD_SIZE) != 0, "the page was locked");
                assert!(VirtualLock(view.cast(), RECORD_SIZE) != 0);
            }
            BUSY.fetch_add(1, Ordering::SeqCst);
            disarm();
            assert!(path.exists() && ARM.locked().is_some(), "left while a filter writes");
            retry_cleanup();
            assert!(path.exists(), "not while one writes");
            BUSY.fetch_sub(1, Ordering::SeqCst);
            retry_cleanup();
            assert!(!path.exists() && ARM.locked().is_none(), "let go of once none writes");
            std::fs::remove_dir_all(&dir).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(alive: i64) -> super::super::Running {
        super::super::Running {
            session: "old".into(),
            version: "1".into(),
            started: 10_000,
            boot: 500,
            logon: None,
            alive,
            memory_mb: Some(812),
            left_mb: None,
            limit_mb: None,
            holders: None,
            installed: Some(false),
            generation: 3,
            error: None,
            pid: 0,
        }
    }

    fn record(module: Module) -> Record {
        Record { generation: 3, session: [7; 16], code: 0xC000_0005, module, refused: None, caller: None }
    }

    /// Production 484: every report said "it crashed, or it was ended from outside". Each cause is its own now; without one
    /// the cause is unknown (Astra 1214 #8: no evidence is no cause).
    #[test]
    fn the_report_says_how_the_run_ended() {
        let d3d11 = known_module("D3D11.dll").unwrap();
        let crashed = why(&run(10_000 + 3 * 3600 + 120), Some(&record(Module::Known(d3d11, 0x1A2B3))), None, 10_000 + 3 * 3600 + 160);
        assert_eq!(crashed.message, "The previous run of the app crashed: exception 0xC0000005 in d3d11.dll at +0x1A2B3.");
        assert_eq!(
            crashed.facts,
            "service · the previous run's mark was still there at this start · its last sign of life 3 h 2 min after it started, 40 s before this start · its memory then 812 MB · the installed app: no (a copy elsewhere)"
        );
        let place = "orbiters-desktop/src/service.rs:12";
        let panicked = why(&run(10_100), None, Some(Panic { place, message: "called `Option::unwrap()` on a `None` value", fatal: true }), 20_000);
        assert!(panicked.message.starts_with("The previous run of the app ended after a panic at orbiters-desktop/src/service.rs:12"), "{}", panicked.message);
        let unknown = why(&run(0), None, None, 10_045);
        assert!(unknown.message.contains("the cause is unknown"), "{}", unknown.message);
        assert!(!unknown.message.contains("from outside"), "{}", unknown.message);
        assert!(unknown.facts.contains("it started 45 s before this start, no later sign of life"), "{}", unknown.facts);
        // A panic of another thread is beside, not the cause.
        let beside = why(&run(10_100), None, Some(Panic { place, message: "x", fatal: false }), 20_000);
        assert!(beside.message.contains("the cause is unknown"), "{}", beside.message);
        assert!(beside.facts.ends_with("a panic of it at orbiters-desktop/src/service.rs:12 (not known to have ended it)"), "{}", beside.facts);
        // An error the service stopped on is what it is.
        let mut stopped = run(10_100);
        stopped.error = Some("NotFound (os 2)".into());
        assert_eq!(why(&stopped, None, None, 20_000).message, "The previous run of the app stopped on an error: NotFound (os 2).");
        assert_eq!(record(Module::External).said(), "exception 0xC0000005 in a module not of the app's list");
    }

    /// Astra 1214 #2: only a whole record of this format is read; a module's index outside the list is no record.
    #[test]
    fn a_crash_record_is_read_strictly() {
        let session = session_bytes("0123456789abcdef0123456789abcdef").unwrap();
        let mut bytes = header(session, 9);
        assert_eq!(parse(&bytes), None, "armed, nothing happened");
        bytes[AT_CODE..AT_CODE + 4].copy_from_slice(&0xC000_0005u32.to_le_bytes());
        bytes[AT_MODULE..AT_MODULE + 2].copy_from_slice(&2u16.to_le_bytes());
        bytes[AT_OFFSET..AT_OFFSET + 8].copy_from_slice(&0x40u64.to_le_bytes());
        bytes[AT_DONE..AT_DONE + 4].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(parse(&bytes), Some(Record { generation: 9, session, code: 0xC000_0005, module: Module::Known(2, 0x40), refused: None, caller: None }));
        let mut outside = bytes;
        outside[AT_MODULE..AT_MODULE + 2].copy_from_slice(&(KNOWN_MODULES.len() as u16).to_le_bytes());
        assert_eq!(parse(&outside), None);
        let mut tail = bytes;
        tail[RECORD_SIZE - 1] = b'x';
        assert_eq!(parse(&tail), None);
        assert_eq!(parse(&bytes[..RECORD_SIZE - 1]), None);
        assert_eq!(session_bytes("old"), None);
    }

    /// The filter, in a process of its own that dies of an exception nobody handles: it leaves the record. `module`: where
    /// the exception happens (`""`: in the system, raised; `unknown`: in a module of a long folder and a name of no list);
    /// `disarmed`: diagnostics turned off before.
    #[cfg(windows)]
    fn crash_in_a_child(name: &str, module: &str, disarmed: bool) -> (bool, Option<Record>) {
        let dir = std::env::temp_dir().join(format!("orbiters-ended-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = child("crashing_child", |command| {
            command
                .env("ORBITERS_TEST_CRASH_DIR", &dir)
                .env("ORBITERS_TEST_CRASH_MODULE", module)
                .env("ORBITERS_TEST_CRASH_DISARMED", if disarmed { "1" } else { "" });
        });
        let left = dir.join(CRASH_RECORD).exists() || dir.join(OLD_CRASH_NOTE).exists();
        let record = take_crash_record(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!status.success(), "the child crashed");
        (left, record)
    }

    /// The ignored test `name` of this module, in a process of its own.
    #[cfg(windows)]
    fn child(name: &str, with: impl FnOnce(&mut std::process::Command)) -> std::process::ExitStatus {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", &format!("diagnostics::ended::tests::{name}"), "--ignored", "--nocapture", "--test-threads=1"])
            .env("ORBITERS_TEST_CRASH_DIR", std::env::temp_dir())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        with(&mut command);
        command.status().unwrap()
    }

    #[cfg(windows)]
    const CHILD_SESSION: &str = "00112233445566778899aabbccddeeff";

    #[cfg(windows)]
    #[test]
    fn an_unhandled_exception_leaves_its_code_and_module() {
        let (_, record) = crash_in_a_child("raised", "", false);
        let record = record.expect("the crash record");
        assert_eq!((record.code, record.generation, record.session), (0xE04F_5242, 41, session_bytes(CHILD_SESSION).unwrap()));
        assert!(record.said().starts_with("exception 0xE04F5242 in kernelbase.dll at +0x"), "{}", record.said());
    }

    /// Astra 1214 #2: a module in a folder past 260 characters, of a name no list has: neither its name nor a piece of its
    /// folder is in the record or what the report says.
    #[cfg(windows)]
    #[test]
    fn a_crash_in_a_module_of_no_list_names_nothing_of_it() {
        let (_, record) = crash_in_a_child("unknown", "unknown", false);
        let record = record.expect("the crash record");
        assert_eq!(record.module, Module::External);
        assert_eq!(record.code, 0xC000_0005);
        let said = record.said();
        for word in ["PrivateClientFalcon", "PrivateModuleName", "pppp", ".dll at"] {
            assert!(!said.contains(word), "{said}");
        }
    }

    /// Production 2026-12 (0xC0000409, 17 runs, no cause): a library's `abort` goes past the exception filter; its caller is
    /// recorded all the same.
    #[cfg(windows)]
    #[test]
    fn an_abort_of_a_library_leaves_a_record() {
        let (_, record) = crash_in_a_child("abort", "abort", false);
        let record = record.expect("the crash record");
        assert_eq!(record.code, 0xC000_0409);
        assert_eq!(record.module, Module::External, "the test program called it, which is no module of the list");
    }

    /// Production 12-17..12-23: 18 runs ended by an `abort` nothing explained. Rust's own, when memory is refused, now says so;
    /// a crash after a refusal the app lived through is still the one recorded.
    #[cfg(windows)]
    #[test]
    fn memory_refused_is_said_unless_something_else_crashed_after() {
        let (_, record) = crash_in_a_child("memory", "memory", false);
        let record = record.expect("the record");
        assert_eq!(record.said(), "Windows had no memory left to give it");
        let refused = record.refused.expect("what was refused");
        assert!(refused.asked > 1 << 30, "the bytes asked for: {refused:?}");
        assert!(refused.left_mb > 0 && refused.limit_mb >= refused.left_mb && refused.free_mb > 0, "what Windows had: {refused:?}");
        let (_, record) = crash_in_a_child("memory-then", "memory-then", false);
        assert_eq!(record.expect("the record").code, 0xE04F_5242);
    }

    /// This process short of memory: by a job of its own, which Windows lets no more than so much.
    #[cfg(windows)]
    mod short {
        #[repr(C)]
        #[derive(Default)]
        struct Limits {
            times: [i64; 2],
            flags: u32,
            working_set: [usize; 2],
            processes: u32,
            affinity: usize,
            classes: [u32; 2],
            io: [u64; 6],
            process_memory: usize,
            job_memory: usize,
            peaks: [usize; 2],
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn CreateJobObjectW(attributes: *const std::ffi::c_void, name: *const u16) -> isize;
            fn AssignProcessToJobObject(job: isize, process: isize) -> i32;
            fn SetInformationJobObject(job: isize, class: i32, info: *const Limits, length: u32) -> i32;
        }

        pub fn job() -> isize {
            // SAFETY: a job of no name, for this process (its pseudo-handle) alone.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            assert!(job != 0 && unsafe { AssignProcessToJobObject(job, -1) } != 0, "{}", std::io::Error::last_os_error());
            job
        }

        /// `more` MB than it has now are the most it gets; none: as much as there is.
        pub fn limit(job: isize, more: Option<usize>) {
            const EXTENDED: i32 = 9;
            const PROCESS_MEMORY: u32 = 0x100;
            let limits = more.map_or_else(Limits::default, |more| Limits { flags: PROCESS_MEMORY, process_memory: (super::memory_mb().unwrap() as usize + more) << 20, ..Limits::default() });
            // SAFETY: a job of this test's and a structure of ours with its size.
            assert!(unsafe { SetInformationJobObject(job, EXTENDED, &limits, std::mem::size_of::<Limits>() as u32) } != 0, "{}", std::io::Error::last_os_error());
        }
    }

    /// Production 59070, 59075, 58985 (0.3.17): the service ended itself because Windows refused it memory once, with 39 to 104 MB in use. A
    /// refusal that lasts a moment is waited out. (The child has a memory limit of its own, taken away after 400 ms.)
    #[cfg(windows)]
    #[test]
    fn memory_refused_for_a_moment_ends_nothing() {
        let status = child("a_child_short_of_memory_for_a_moment", |_| {});
        assert_eq!(status.code(), Some(0), "0x{:08X}", status.code().unwrap_or_default());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "run by memory_refused_for_a_moment_ends_nothing in a process of its own"]
    fn a_child_short_of_memory_for_a_moment() {
        use std::alloc::GlobalAlloc as _;
        if std::env::var_os("ORBITERS_TEST_CRASH_DIR").is_none() {
            return;
        }
        let job = short::job();
        let relief = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            short::limit(job, None);
        });
        short::limit(job, Some(8));
        let layout = std::alloc::Layout::from_size_align(32 << 20, 8).unwrap();
        // SAFETY: a layout of some size; the block is let go of below.
        assert!(unsafe { std::alloc::System.alloc(layout) }.is_null(), "it is short of memory");
        // SAFETY: the same.
        let block = unsafe { crash::Memory.alloc(layout) };
        assert!(!block.is_null(), "refused although there was memory a moment later");
        // SAFETY: allocated just above with this layout.
        unsafe { crash::Memory.dealloc(block, layout) };
        let (times, longest) = memory_waits().expect("the wait is counted");
        assert!(times == 1 && (50..=5000).contains(&longest), "{times} {longest}");
        assert_eq!(memory_waits(), None);
        relief.join().unwrap();
    }

    /// 60696: a computer with no memory left. The list of its addresses, which mDNS asks for as it runs, panicked, and that took the whole app
    /// down ("stack overflow": none was left for the panic's way out either). It is an error now (vendor/if-addrs/ORBITERS.md).
    #[cfg(windows)]
    #[test]
    fn no_memory_for_the_addresses_ends_nothing() {
        let status = child("a_child_with_no_memory_for_the_addresses", |_| {});
        assert_eq!(status.code(), Some(0), "0x{:08X}", status.code().unwrap_or_default());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "run by no_memory_for_the_addresses_ends_nothing in a process of its own"]
    fn a_child_with_no_memory_for_the_addresses() {
        use std::alloc::GlobalAlloc as _;
        /// (The stack this test needs is there before Windows refuses more of it.)
        #[inline(never)]
        fn deep() {
            std::hint::black_box([1u8; 256 * 1024]);
        }
        if std::env::var_os("ORBITERS_TEST_CRASH_DIR").is_none() {
            return;
        }
        deep();
        assert!(!if_addrs::get_if_addrs().unwrap().is_empty());
        let job = short::job();
        let (now, relieved) = std::sync::mpsc::channel::<()>();
        let relief = std::thread::spawn(move || {
            relieved.recv().unwrap();
            std::thread::sleep(Duration::from_millis(300));
            short::limit(job, None);
        });
        short::limit(job, Some(2));
        // All that is left, down to less than the list asks for. It is this process' to its end.
        for size in [16 * 1024, 8 * 1024] {
            let layout = std::alloc::Layout::from_size_align(size, 8).unwrap();
            // SAFETY: a layout of some size; the blocks are never looked into.
            while !unsafe { std::alloc::System.alloc(layout) }.is_null() {}
        }
        let refused = if_addrs::get_if_addrs().map(|all| all.len()).map_err(|e| e.kind());
        now.send(()).unwrap();
        let after = if_addrs::get_if_addrs().map(|all| all.len()).map_err(|e| e.kind());
        relief.join().unwrap();
        assert_eq!(refused, Err(std::io::ErrorKind::OutOfMemory));
        assert!(after.as_ref().is_ok_and(|n| *n > 0), "a refusal of a moment is waited out: {after:?}");
    }

    /// A refusal the run lived through is no cause of an end with another code.
    #[test]
    fn a_refusal_survived_is_not_what_ended_a_run_that_was_killed() {
        let refused = Some(Refused { asked: 24, left_mb: 0, limit_mb: 17_000, free_mb: 90 });
        let refusal = Record { code: NO_MEMORY, module: Module::None, refused, ..record(Module::None) };
        assert_eq!(blamed(Some(refusal), Some(ABORTED)), (Some(refusal), None));
        assert_eq!(blamed(Some(refusal), None), (Some(refusal), None), "nothing says otherwise");
        let (record, fact) = blamed(Some(refusal), Some(1));
        assert_eq!(record, None, "Task Manager ended it");
        assert_eq!(fact.as_deref(), Some("earlier, memory refused: 24 bytes asked for, 0 MB left to give of 17000 MB, 90 MB of memory free"));
        let crash = super::tests::record(Module::External);
        assert_eq!(blamed(Some(crash), Some(1)), (Some(crash), None));
    }

    /// Production 58841: "exception 0xC0000005 at an address of no module" named nothing. Who called there is named.
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn a_call_to_where_nothing_is_names_its_caller() {
        let (_, record) = crash_in_a_child("nowhere", "nowhere", false);
        let record = record.expect("the crash record");
        assert_eq!((record.code, record.module), (0xC000_0005, Module::None));
        assert_eq!(record.caller.map(|(i, _)| KNOWN_MODULES[i]), Some("kernel32.dll"), "{}", record.said());
        assert!(record.said().contains("called from kernel32.dll at +0x"), "{}", record.said());
    }

    /// Production 59252, 59699: a full stack and a crash in a graphics driver named nothing of the app's. A record with the
    /// app's code on the stack is read and says it.
    #[test]
    fn a_crash_in_a_library_says_what_of_the_app_was_on_the_stack() {
        let driver = known_module("nvwgf2umx.dll").unwrap() as u16;
        for (module, offset) in [(driver, 0x80E926u64), (EXTERNAL, 0)] {
            let mut bytes = header([7; 16], 3);
            bytes[AT_CODE..AT_CODE + 4].copy_from_slice(&0xC000_0005u32.to_le_bytes());
            bytes[AT_MODULE..AT_MODULE + 2].copy_from_slice(&module.to_le_bytes());
            bytes[AT_OFFSET..AT_OFFSET + 8].copy_from_slice(&offset.to_le_bytes());
            bytes[AT_DONE..AT_DONE + 4].copy_from_slice(&1u32.to_le_bytes());
            assert_eq!(parse(&bytes).unwrap().caller, None);
            bytes[AT_CALLER..AT_CALLER + 2].copy_from_slice(&1u16.to_le_bytes());
            bytes[AT_CALLED_FROM..AT_CALLED_FROM + 8].copy_from_slice(&0x1234u64.to_le_bytes());
            let said = parse(&bytes).unwrap().said();
            assert!(said.ends_with("called from orbiters-desktop.exe at +0x1234"), "{said}");
        }
    }

    /// A full stack still leaves its record, looked through with what room is left.
    #[cfg(windows)]
    #[test]
    fn a_full_stack_leaves_a_record() {
        let (_, record) = crash_in_a_child("stack", "stack", false);
        assert_eq!(record.expect("the crash record").code, 0xC000_00FD);
    }

    /// Astra 1214 #1: with diagnostics off, a crash leaves nothing.
    #[cfg(windows)]
    #[test]
    fn with_diagnostics_off_a_crash_leaves_no_record() {
        assert_eq!(crash_in_a_child("off", "", true), (false, None));
    }

    /// The child of the tests above: arms the record and dies of an exception nobody handles.
    #[cfg(windows)]
    #[test]
    #[ignore = "run by the crash tests above in a process of its own"]
    fn crashing_child() {
        #[link(name = "kernel32")]
        extern "system" {
            fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const usize);
            fn SetErrorMode(mode: u32) -> u32;
            fn LoadLibraryExW(name: *const u16, file: *mut std::ffi::c_void, flags: u32) -> *mut std::ffi::c_void;
        }
        let Some(dir) = std::env::var_os("ORBITERS_TEST_CRASH_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        // No Windows Error Reporting dialog on the screen for a test's crash.
        // SAFETY: this process's own error mode.
        unsafe { SetErrorMode(0x0001 | 0x0002) };
        let mut target = std::ptr::null_mut();
        if std::env::var("ORBITERS_TEST_CRASH_MODULE").as_deref() == Ok("unknown") {
            use std::os::windows::ffi::OsStrExt as _;
            // A system DLL copied under a folder that takes the path past 260 characters, with a name of no list.
            let folder = dir.join("p".repeat(200)).join("PrivateClientFalconAndFamily");
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join("PrivateModuleName.dll");
            std::fs::copy(r"C:\Windows\System32\version.dll", &file).unwrap();
            let long: Vec<u16> = std::ffi::OsStr::new(&format!(r"\\?\{}", file.display())).encode_wide().chain([0]).collect();
            // SAFETY: a NUL-ended path; mapped as an image, its references left unresolved (no code of it runs).
            target = unsafe { LoadLibraryExW(long.as_ptr(), std::ptr::null_mut(), 0x0000_0001) };
            assert!(!target.is_null(), "{}", std::io::Error::last_os_error());
        }
        arm(&dir, session_bytes(CHILD_SESSION).unwrap(), 41).unwrap();
        if std::env::var("ORBITERS_TEST_CRASH_DISARMED").as_deref() == Ok("1") {
            disarm();
        }
        let how = std::env::var("ORBITERS_TEST_CRASH_MODULE").unwrap_or_default();
        if how.starts_with("memory") {
            use std::alloc::GlobalAlloc as _;
            // SAFETY: 64 TB: refused, and nothing is done with it.
            assert!(unsafe { crash::Memory.alloc(std::alloc::Layout::from_size_align(1 << 46, 8).unwrap()) }.is_null());
            if how == "memory" {
                std::process::abort();
            }
        }
        if how == "stack" {
            #[allow(unconditional_recursion)]
            fn deeper(n: u64) -> u64 {
                let held = std::hint::black_box([n; 64]);
                deeper(n + 1) + std::hint::black_box(held)[3]
            }
            std::hint::black_box(deeper(0));
        }
        if how == "nowhere" {
            #[link(name = "kernel32")]
            extern "system" {
                fn CreateThread(a: *const std::ffi::c_void, stack: usize, start: usize, with: *const std::ffi::c_void, flags: u32, id: *mut u32) -> isize;
                fn WaitForSingleObject(handle: isize, ms: u32) -> u32;
            }
            // A thread that starts where no code is: kernel32.dll calls there.
            // SAFETY: the process ends there, as the test wants.
            unsafe {
                let thread = CreateThread(std::ptr::null(), 0, 0x10_0000_0000, std::ptr::null(), 0, std::ptr::null_mut());
                WaitForSingleObject(thread, 10_000);
            }
        }
        if std::env::var("ORBITERS_TEST_CRASH_MODULE").as_deref() == Ok("abort") {
            unsafe extern "C" {
                fn abort() -> !;
            }
            // SAFETY: the process ends there, as the test wants.
            unsafe { abort() };
        }
        if target.is_null() {
            // SAFETY: an exception of the test's own; nothing handles it and the process ends.
            unsafe { RaiseException(0xE04F_5242, 1, 0, std::ptr::null()) };
        } else {
            // The module's first page is no code: running it is an access violation at an address in that module.
            // SAFETY: the process ends there, as the test wants.
            let jump: extern "system" fn() = unsafe { std::mem::transmute::<*mut std::ffi::c_void, extern "system" fn()>(target) };
            jump();
        }
    }
}
