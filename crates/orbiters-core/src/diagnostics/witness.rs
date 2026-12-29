//! The capture worker already survives its service to finish a recording. Hold a
//! query-only handle from launch and sample it when the pipe closes. Never launch
//! a helper to observe the service or infer an exit from a reused PID.
use super::{spool, Raw, Running, PROCESS, RUNNING, SESSION_VARIABLE};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE};

const FILE: &str = "service-exit.json";
const DIR: &str = "ORBITERS_WITNESS_DIR";
const PID: &str = "ORBITERS_WITNESS_PID";
/// The exit code the setup ends the app with when it did not close and the person chose to close it (`orbiters-setup`'s
/// `system::CLOSED_BY_SETUP`). Task Manager's is 1.
const CLOSED_BY_SETUP: u32 = 0x4E34_0001;

pub fn offer(command: &mut std::process::Command) {
    if let Some(p) = PROCESS.get().filter(|p| p.role == "service") {
        command.env(DIR, &p.dir).env(PID, std::process::id().to_string());
    }
}

pub struct Witness {
    dir: PathBuf,
    session: String,
    process: OwnedHandle,
}

fn handle(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: OpenProcess returns a new owned handle on success.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) }.ok()?;
    Some(unsafe { OwnedHandle::from_raw_handle(raw.0) })
}

pub fn open() -> Option<Witness> {
    let dir = PathBuf::from(std::env::var_os(DIR)?);
    let session = std::env::var(SESSION_VARIABLE).ok()?;
    let process = handle(std::env::var(PID).ok()?.parse().ok()?)?;
    Some(Witness { dir, session, process })
}

fn status(process: &OwnedHandle, wait_ms: u32) -> Option<u32> {
    let raw = HANDLE(process.as_raw_handle());
    let mut code = 0;
    // SAFETY: the handle remains owned throughout both calls.
    unsafe {
        if WaitForSingleObject(raw, wait_ms) != WAIT_OBJECT_0 { return None; }
        GetExitCodeProcess(raw, &mut code).ok()?;
    }
    Some(code)
}

impl Witness {
    pub fn finished(self) {
        // A quit removes the mark before it lets go of its worker: nothing to see then, and no quit waits here for it.
        let marked = || std::fs::read(self.dir.join(RUNNING)).ok().and_then(|b| serde_json::from_slice::<Running>(&b).ok());
        if marked().is_none_or(|mark| mark.session != self.session) { return; }
        let Some(code) = status(&self.process, 250) else { return };
        let Some(_held) = spool::hold(&self.dir, std::time::Duration::from_secs(1)) else { return };
        let consent = spool::state(&self.dir);
        if !consent.on || consent.generation == 0 { return; }
        let Some(mark) = marked() else { return };
        // A normal quit, including an update, removed the mark before closing stdin.
        if mark.session != self.session || mark.generation != consent.generation { return; }
        if let Ok(bytes) = serde_json::to_vec(&(self.session, mark.generation, code)) {
            let _ = crate::write_atomic(&self.dir.join(FILE), &bytes);
        }
    }
}

/// When the worker saw run `mark` end (seconds since 1970): when it wrote so.
pub(super) fn seen_at(dir: &Path) -> Option<i64> {
    let written = std::fs::metadata(dir.join(FILE)).ok()?.modified().ok()?;
    Some(written.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}

pub(super) fn read(dir: &Path, mark: &Running) -> Option<u32> {
    let (session, generation, code): (String, u128, u32) = serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?;
    (session == mark.session && generation == mark.generation).then_some(code)
}

/// The code a program is ended with by another, as Task Manager does (the service never leaves with it by itself while its mark is there: an
/// error `main` returns is in the mark, [`super::ended_on_error`]).
const ENDED_BY_ANOTHER: u32 = 1;

/// What the capture worker saw and what Windows wrote (`logged`), added to the report. A run nothing else is known of is
/// grouped by its exit code (production 2026-12: crashes, kills and power cuts were one group, "the cause is unknown"); without one,
/// by whether Windows' log was read and has no crash of it.
pub(super) fn annotate(mut raw: Raw, status: Option<u32>, logged: &super::crash_log::Looked) -> Raw {
    if let Some(entry) = &logged.entry {
        raw.stack.push_str(&entry.said());
    }
    if raw.message == super::ended::UNKNOWN {
        raw.message = match status {
            Some(CLOSED_BY_SETUP) => "The app did not close when its setup asked; the person had the setup close it.".into(), // i18n: not shown (a report)
            Some(ENDED_BY_ANOTHER) => "The previous run of the app was ended by another program, as Task Manager does (exit code 0x00000001).".into(), // i18n: not shown (a report)
            Some(code) => format!("The previous run of the app ended without quitting, with exit code 0x{code:08X}: no error, crash or panic of it was recorded."), // i18n: not shown (a report)
            None if logged.read => "The previous run of the app ended without quitting; neither the app nor Windows recorded a crash of it.".into(), // i18n: not shown (a report)
            None => raw.message,
        };
    }
    match status {
        Some(code) => raw.stack.push_str(&format!("; capture worker observed service exit 0x{code:08x} before clean quit")),
        None => raw.stack.push_str("; no matching service exit witness"),
    }
    raw
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_its_setup_had_to_close_is_said_so() {
        let setup = include_str!("../../../orbiters-setup/src/system.rs");
        assert!(setup.contains("const CLOSED_BY_SETUP: u32 = 0x4E34_0001;"), "the setup's code is this one");
        let report = |code| annotate(super::super::raw(super::super::Severity::Warn, super::super::Kind::Log, "unclean-exit".into(), super::super::ended::UNKNOWN.into(), String::new()), code, &super::super::crash_log::Looked { entry: None, read: code.is_none() }).message;
        assert!(report(Some(CLOSED_BY_SETUP)).contains("did not close when its setup asked"));
        assert!(report(Some(1)).contains("ended by another program"));
        assert!(report(Some(0xC000_0409)).contains("exit code 0xC0000409"));
        assert!(report(None).contains("neither the app nor Windows recorded a crash"));
    }

    #[test]
    fn only_a_matching_unclean_run_gets_the_observed_exit_code() {
        use std::os::windows::process::CommandExt;
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        spool::apply(&dir, true, true, super::super::now_ms()).unwrap();
        let mut run = super::super::Run::new(dir.clone(), "a".repeat(32), Some(1), None);
        run.follow(spool::state(&dir), 2);
        let mut child = std::process::Command::new("cmd.exe").args(["/c", "exit 17"]).creation_flags(0x08000000).spawn().unwrap();
        let process = handle(child.id()).unwrap();
        child.wait().unwrap();
        let witness = Witness { dir: dir.clone(), session: run.mark.session.clone(), process };
        witness.finished();
        assert_eq!(read(&dir, &run.mark), Some(17));
        let mut other = run.mark.clone();
        other.session = "b".repeat(32);
        assert_eq!(read(&dir, &other), None);
        other = run.mark.clone();
        other.generation += 1;
        assert_eq!(read(&dir, &other), None);
        let stopped = || {
            let mut child = std::process::Command::new("cmd.exe").args(["/d", "/c", "set /p x="])
                .creation_flags(0x08000000).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
            let process = handle(child.id()).unwrap();
            assert_eq!(status(&process, 0), None);
            child.kill().unwrap();
            let code = child.wait().unwrap().code().unwrap() as u32;
            (process, code)
        };
        let (process, code) = stopped();
        Witness { dir: dir.clone(), session: run.mark.session.clone(), process }.finished();
        assert_eq!(read(&dir, &run.mark), Some(code));
        let (process, _) = stopped();
        run.close();
        Witness { dir: dir.clone(), session: run.mark.session.clone(), process }.finished();
        assert_eq!(read(&dir, &run.mark), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
