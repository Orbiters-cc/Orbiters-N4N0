//! A program that ends with this one, however this one ends.

use std::io;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// How long it may take to end when asked: SlimeVR's server gives itself five seconds.
pub const TIME_TO_END: Duration = Duration::from_secs(8);

/// Holds the program's life: on Unix the open end of a pipe, on Windows a job.
pub struct Kept {
    child: Child,
    time_to_end: Duration,
    #[cfg(windows)]
    _job: Job,
}

/// The Mac has nothing that ends a child with its parent. So a shell stands between: it waits on a pipe whose other end is ours alone.
/// When we let go of it, or are killed, the pipe ends, and the shell asks the program to end, and after a while (its first word, in tenths
/// of a second) makes it.
#[cfg(unix)]
const KEEPER: &str = r#"exec 3<&0 </dev/null
t=$1; shift
"$@" 3<&- & p=$!
{ read -r _ <&3; kill -TERM $p; n=0; while kill -0 $p && [ $n -lt $t ]; do sleep 0.1; n=$((n+1)); done; kill -KILL $p; } 2>/dev/null & k=$!
exec 3<&-
wait $p; s=$?
kill $k 2>/dev/null
exit $s"#;

impl Kept {
    /// `make` gives the command for a program: where it runs, with what. Its standard input is this one's.
    #[cfg(unix)]
    pub fn start(program: &std::path::Path, args: &[std::ffi::OsString], time_to_end: Duration, make: impl FnOnce(&mut Command)) -> io::Result<Self> {
        use std::os::unix::process::CommandExt;
        let mut command = Command::new("/bin/sh");
        command.args(["-c", KEEPER, "slimevr"]).arg((time_to_end.as_millis() / 100).to_string()).arg(program).args(args);
        make(&mut command);
        // A group of its own: Ctrl+C in a terminal is for us, and we end it.
        Ok(Self { child: command.stdin(Stdio::piped()).process_group(0).spawn()?, time_to_end })
    }

    #[cfg(windows)]
    pub fn start(program: &std::path::Path, args: &[std::ffi::OsString], time_to_end: Duration, make: impl FnOnce(&mut Command)) -> io::Result<Self> {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(program);
        command.args(args);
        make(&mut command);
        let job = Job::new()?;
        let mut child = command.stdin(Stdio::null()).creation_flags(0x0800_0000).spawn()?; // CREATE_NO_WINDOW
        if let Err(e) = job.take(&child) {
            let _ = child.kill();
            return Err(e);
        }
        Ok(Self { child, time_to_end, _job: job })
    }

    /// None while it runs.
    pub fn ended(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// Asks it to end and waits until it has. (Windows has no way to ask a program without a window.)
    pub fn end(mut self) {
        self.let_go();
        let until = Instant::now() + self.time_to_end + Duration::from_secs(2);
        while self.ended().is_none() {
            if Instant::now() > until {
                let _ = self.child.kill();
                let _ = self.child.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn let_go(&mut self) {
        drop(self.child.stdin.take());
        #[cfg(windows)]
        let _ = self.child.kill();
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.let_go();
    }
}

#[cfg(windows)]
struct Job(windows::Win32::Foundation::HANDLE);
// SAFETY: a handle of the process's, used from any thread.
#[cfg(windows)]
unsafe impl Send for Job {}

#[cfg(windows)]
impl Job {
    fn new() -> io::Result<Self> {
        use windows::Win32::System::JobObjects::*;
        // SAFETY: plain calls with a structure that lives through them; the handle is closed in `drop`, or by Windows with this process,
        // which is what ends the program in it.
        unsafe {
            let job = Self(CreateJobObjectW(None, windows::core::PCWSTR::null())?);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const info).cast(), std::mem::size_of_val(&info) as u32)?;
            Ok(job)
        }
    }

    fn take(&self, child: &Child) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: both handles are open.
        unsafe { windows::Win32::System::JobObjects::AssignProcessToJobObject(self.0, windows::Win32::Foundation::HANDLE(child.as_raw_handle()))? };
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: made here, closed once.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A program that will not end when asked is ended too, and one that ends by itself says how.
    #[test]
    fn nothing_is_left_when_the_pipe_ends() {
        let folder = tempfile::tempdir().unwrap();
        let pid_file = folder.path().join("pid");
        let script = |text: &str| vec!["-c".into(), text.into(), "x".into(), pid_file.clone().into_os_string()];
        let kept = Kept::start("/bin/sh".as_ref(), &script("trap '' TERM; echo $$ > \"$1\"; while :; do sleep 0.2; done"), Duration::from_millis(500), |_| ())
            .unwrap();
        let pid = loop {
            if let Some(pid) = std::fs::read_to_string(&pid_file).ok().filter(|p| p.ends_with('\n')) {
                break pid.trim().to_string();
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let there = || Command::new("/bin/kill").args(["-0", &pid]).stderr(Stdio::null()).status().unwrap().success();
        assert!(there());
        kept.end();
        assert!(!there(), "it was made to end");

        let mut short = Kept::start("/bin/sh".as_ref(), &script("exit 7"), Duration::from_millis(500), |_| ()).unwrap();
        let status = loop {
            if let Some(status) = short.ended() {
                break status;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(status.code(), Some(7));
    }
}
