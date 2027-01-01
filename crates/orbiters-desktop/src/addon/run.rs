//! The add-on as a program of its own: started from files that are held as they were verified, with two pipes of its own and nothing
//! else of the app's, and ended by the app.

use super::store::Held;
use orbiters_addon::package::documents::Mac;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// A program that was started: what it says, what it is told, and its end.
pub struct Running {
    pub from: Box<dyn Read + Send>,
    pub out: Box<dyn Write + Send>,
    pub program: Box<dyn Ends>,
}

pub trait Ends: Send {
    /// Whether it ended by itself.
    fn ended(&mut self) -> bool;
    fn end(&mut self);
    /// Its process, when it is one.
    fn pid(&self) -> Option<u32> {
        None
    }
}

/// What starts the add-on.
pub trait Starts: Send + Sync {
    fn signed(&self, folder: &Path, mac: Option<&Mac>) -> bool {
        signed(folder, mac)
    }
    fn start(&self, held: &Held) -> std::io::Result<Running>;
}

/// The verified program.
pub struct Verified;

impl Starts for Verified {
    fn start(&self, held: &Held) -> std::io::Result<Running> {
        start(&held.program, &held.folder)
    }
}

impl Ends for Child {
    fn ended(&mut self) -> bool {
        crate::children::over(self)
    }

    fn end(&mut self) {
        if self.ended() {
            return;
        }
        let _ = self.kill();
        let _ = self.wait();
    }

    fn pid(&self) -> Option<u32> {
        Some(self.id())
    }
}

/// The variable that gives a sandboxed service's folder to its add-on.
pub const SANDBOX_ROOT: &str = "ORBITERS_SANDBOX_ROOT";

/// Starts `program`, its folder its own. Its standard input and output are the two pipes: made for it, inherited by it alone, named
/// nowhere, and closed here but for this end. On Windows it is made suspended, found to be the very file, put in the service's job
/// (which Windows ends with the service, even one killed: the add-on never outlives the app) and only then let run.
/// Its role among the app's programs ([`crate::children::running`]).
pub const ROLE: &str = "bridge add-on"; // i18n: not shown (a process's role)

pub fn start(program: &Path, folder: &Path) -> std::io::Result<Running> {
    launch(program, &[], folder)
}

fn launch(program: &Path, args: &[&str], folder: &Path) -> std::io::Result<Running> {
    // (`Stdio::piped` is a pipe with a name on Windows.)
    let (its_in, out) = std::io::pipe()?;
    let (from, its_out) = std::io::pipe()?;
    let mut command = Command::new(program);
    command.args(args).current_dir(folder).stdin(its_in).stdout(its_out).stderr(Stdio::null());
    // A sandboxed service's add-on keeps its own files in the sandbox too (its journal, its maps): `ORBITERS_SANDBOX_ROOT`, the
    // folder whose `config`, `local`, `cache` and `documents` are this app's (`link_smoke::sandbox`).
    if let Some(root) = crate::children::sandboxed_service() {
        command.env(SANDBOX_ROOT, root);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000 | 0x0000_0004); // CREATE_NO_WINDOW | CREATE_SUSPENDED
    }
    let mut child = crate::children::start_new(&mut command, orbiters_update::starts::FREE_WITHIN)?;
    // Its ends are its own from here: gone with it.
    drop(command);
    if !is(&child, program) || !crate::worker::keep_with_service(&child) || !resume(&child) {
        child.end();
        return Err(std::io::ErrorKind::Other.into());
    }
    // Counted with the app's programs (the N4N0 page's footprint, batch 1208).
    crate::children::count(&child, ROLE);
    Ok(Running { from: Box::new(from), out: Box::new(out), program: Box::new(child) })
}

/// Lets the process made suspended run: its one thread.
#[cfg(windows)]
fn resume(child: &Child) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
    use windows::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    let pid = child.id();
    let mut resumed = 0;
    // SAFETY: the snapshot and each thread handle are opened, used and closed here; the entry is ours, its size set.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return false };
        let mut entry = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(snapshot, &mut entry).is_ok();
        while more {
            if entry.th32OwnerProcessID == pid {
                if let Ok(thread) = OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) {
                    if ResumeThread(thread) != u32::MAX {
                        resumed += 1;
                    }
                    let _ = CloseHandle(thread);
                }
            }
            more = Thread32Next(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    resumed > 0
}

#[cfg(not(windows))]
fn resume(_child: &Child) -> bool {
    true
}

/// Whether the process that came of it is the very file.
#[cfg(windows)]
fn is(child: &Child, program: &Path) -> bool {
    use std::os::windows::ffi::OsStringExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
    let mut name = [0u16; 2048];
    let mut length = name.len() as u32;
    // SAFETY: the process handle is the child's, alive; the buffer and its length are ours.
    let named = unsafe { QueryFullProcessImageNameW(HANDLE(child.as_raw_handle() as _), PROCESS_NAME_WIN32, windows::core::PWSTR(name.as_mut_ptr()), &mut length) };
    let image = std::path::PathBuf::from(std::ffi::OsString::from_wide(&name[..length as usize]));
    let same = orbiters_projects::owned::id_of(&image).ok().zip(orbiters_projects::owned::id_of(program).ok());
    named.is_ok() && same.is_some_and(|(a, b)| a == b)
}

#[cfg(not(windows))]
fn is(_child: &Child, program: &Path) -> bool {
    program.is_file()
}

/// Whether macOS says the bundle is the one that was signed: its signature whole, strictly, with everything in it, by that team, meeting
/// its requirement, and notarized. Elsewhere nothing is asked.
#[cfg(target_os = "macos")]
pub fn signed(folder: &Path, mac: Option<&Mac>) -> bool {
    let Some(mac) = mac else { return false };
    let requirement = format!("={} and identifier \"{}\" and certificate leaf[subject.OU] = \"{}\" and notarized", mac.designated_requirement, mac.bundle_id, mac.team_id); // i18n: not shown (codesign reads it)
    let checked = Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict", "--verbose=1"]).arg(format!("-R{requirement}")).arg(folder.join(&mac.bundle)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    checked.is_ok_and(|status| status.success())
}

#[cfg(not(target_os = "macos"))]
pub fn signed(_folder: &Path, mac: Option<&Mac>) -> bool {
    mac.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program of the system's, started as the add-on is: what it is told reaches it, what it says comes back, and the end of either is
    /// the end of both.
    #[test]
    fn a_program_has_its_two_pipes_and_ends_with_them() {
        let dir = std::env::temp_dir().join(format!("orbiters-addon-run-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = if cfg!(windows) { Path::new(&std::env::var("SystemRoot").unwrap()).join("System32").join("cmd.exe") } else { "/bin/sh".into() };
        let Running { mut from, mut out, program: mut ends } = start(&program, &dir).unwrap();
        assert!(!ends.ended());
        out.write_all(b"echo it is here\n").unwrap();
        // Its own end of what it says is held by nobody else: it ends with it.
        drop(out);
        let mut said = String::new();
        from.read_to_string(&mut said).unwrap();
        assert!(said.contains("it is here"), "{said}");
        let begun = std::time::Instant::now();
        while !ends.ended() {
            assert!(begun.elapsed() < std::time::Duration::from_secs(10), "it ends with what it is told");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // One that does not is made to.
        let mut other = start(&program, &dir).unwrap();
        assert!(!other.program.ended());
        other.program.end();
        assert!(other.program.ended());
        assert!(start(&dir.join("none.exe"), &dir).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    const HELPER: &str = "ORBITERS_ADDON_JOB_HELPER";

    /// Review #5: a program that answers nothing and never reads its pipes (this test binary, sleeping) does not outlive the
    /// service that started it, killed without a word: Windows ends it with the service's job.
    #[cfg(windows)]
    #[test]
    fn a_program_never_outlives_its_service() {
        use std::io::BufRead as _;
        let me = std::env::current_exe().unwrap();
        let mut service = Command::new(&me)
            .args(["--exact", "addon::run::tests::a_service_that_dies", "--ignored", "--nocapture", "--test-threads=1"])
            .env(HELPER, "service")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(service.stdout.take().unwrap()).lines();
        // (after libtest's "test … ... " on the same line)
        let pid = lines.find_map(|line| line.ok()?.split("ADDON PID ").nth(1).map(str::to_string)).and_then(|p| p.trim().parse::<u32>().ok());
        let _ = service.wait();
        let pid = pid.expect("the service says its program's pid");
        let begun = std::time::Instant::now();
        let mut gone = false;
        while begun.elapsed() < std::time::Duration::from_secs(10) {
            if !alive(pid) {
                gone = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !gone {
            kill(pid);
        }
        assert!(gone, "the add-on's process {pid} outlived its service");
    }

    /// The service of [`a_program_never_outlives_its_service`]: starts the program as the add-on is started, says its pid, and is
    /// gone at once, as a process killed is (nothing ends the program, nothing closes its pipes first).
    #[test]
    #[ignore = "a helper of a_program_never_outlives_its_service"]
    fn a_service_that_dies() {
        if std::env::var(HELPER).as_deref() != Ok("service") {
            return;
        }
        let dir = std::env::temp_dir();
        let me = std::env::current_exe().unwrap();
        // (this helper process runs this one test: nothing else reads its environment meanwhile)
        std::env::set_var(HELPER, "program");
        let running = launch(&me, &["--exact", "addon::run::tests::a_program_that_sleeps", "--ignored", "--test-threads=1"], &dir).unwrap();
        println!("ADDON PID {}", running.program.pid().unwrap());
        std::mem::forget(running);
        std::process::exit(0);
    }

    /// The program: hears nothing, says nothing, and sleeps.
    #[test]
    #[ignore = "a helper of a_program_never_outlives_its_service"]
    fn a_program_that_sleeps() {
        if std::env::var(HELPER).as_deref() == Ok("program") {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    }

    #[cfg(windows)]
    fn alive(pid: u32) -> bool {
        use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
        use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
        // SAFETY: the handle is opened and closed here.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return false };
            let running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
            let _ = CloseHandle(process);
            running
        }
    }

    #[cfg(windows)]
    fn kill(pid: u32) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        // SAFETY: the handle is opened and closed here; the pid is the one this test's own helper started.
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(process, 1);
                let _ = CloseHandle(process);
            }
        }
    }
}
