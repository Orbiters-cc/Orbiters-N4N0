//! One instance at a time. A second launch asks the running one to show its window (or, with `--quit`, to shut
//! down cleanly, e.g. before an update replaces the files), then exits. A hidden one (Windows or SteamVR starting the
//! app) leaves it as it is.

/// What another launch asks the running instance to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Show,
    Quit,
}

/// What tells this app's instance apart from another's: nothing for the app, a mark of its folder for a sandboxed service
/// (`children::sandboxed_service`), which never sees the person's app nor is seen by it.
fn suffix() -> String {
    crate::children::sandboxed_service().map_or_else(String::new, |root| {
        // FNV-1a of the folder: the same folder, the same instance.
        let hash = root.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        format!(".sandbox-{hash:016x}") // i18n: not shown (a name of the app's own, never read by a person)
    })
}

/// Whether this process is the one that runs.
pub enum Instance {
    /// First instance; keep the guard alive. Requests from other launches arrive on a background thread.
    First(Guard),
    /// Another instance runs (and was asked to show itself, unless this launch was hidden).
    Other(Asked),
}

/// What became of asking the one that runs for its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// A hidden launch asks for nothing.
    Nothing,
    /// It took it after so long.
    Heard(std::time::Duration),
    /// It had not within so long.
    NotHeard(std::time::Duration),
}

#[cfg(windows)]
pub use win::{acquire, running, signal, Guard};

#[cfg(windows)]
mod win {
    use super::{Asked, Instance, Request};
    use std::time::{Duration, Instant};
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE, SYNCHRONIZATION_SYNCHRONIZE};

    /// `Local\OrbitersDesktop.<what>`, with a sandboxed service's mark.
    fn name(what: &str) -> HSTRING {
        named(what, &super::suffix())
    }
    fn named(what: &str, suffix: &str) -> HSTRING {
        HSTRING::from(format!("Local\\OrbitersDesktop.{what}{suffix}"))
    }

    /// Keeps the instance mutex and the request events open for the life of the process.
    pub struct Guard {
        _handles: [isize; 3],
    }

    /// Sends `request` to the running instance; false when none runs.
    pub fn signal(request: Request) -> bool {
        let name = name(if request == Request::Show { "Show" } else { "Quit" }); // i18n: not shown (a name of the app's own, never read by a person)
        unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())).map(|event| SetEvent(event).is_ok()).unwrap_or(false) }
    }

    /// Whether an instance runs now (its mutex is held): what a restart waits on before it starts the app again.
    pub fn running() -> bool {
        runs(&name("Instance")) // i18n: not shown (a name of the app's own, never read by a person)
    }
    fn runs(instance: &HSTRING) -> bool {
        use windows::Win32::System::Threading::OpenMutexW;
        unsafe {
            match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(instance.as_ptr())) {
                Ok(mutex) => {
                    let _ = CloseHandle(mutex);
                    true
                }
                Err(_) => false,
            }
        }
    }

    /// This process runs, or another does (asked to show its window when `show`).
    pub fn acquire(show: bool, on_request: impl Fn(Request) + Send + 'static) -> anyhow::Result<Instance> {
        acquire_as(&super::suffix(), show, on_request)
    }

    /// One that crashed or was ended is still there for a moment, and does nothing any more: opened again right then, N4N0 asked it for its
    /// window and left, and none came. One that does not take what it was asked is looked at for so long, whether it goes.
    const GOES_WITHIN: Duration = Duration::from_secs(3);

    /// Asks the one that runs for its window: whether it does that, or may yet ([`GOES_WITHIN`] after `since`). None once it is gone.
    fn is_shown_by(instance: &HSTRING, show: &HSTRING, since: Instant) -> Option<Asked> {
        let mut event = None;
        let shown = loop {
            // SAFETY: an event by its name, closed below.
            unsafe {
                // (One that just starts has none yet.)
                if event.is_none() {
                    event = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(show.as_ptr())).ok().inspect(|e| _ = SetEvent(*e));
                }
                std::thread::sleep(Duration::from_millis(5));
                if !runs(instance) {
                    break None;
                }
                // It is no more set as soon as somebody took it: whoever runs does so at once. Still set, it is set again.
                match event {
                    Some(e) if WaitForSingleObject(e, 0) != WAIT_OBJECT_0 => break Some(Asked::Heard(since.elapsed())),
                    Some(e) => _ = SetEvent(e),
                    None => {}
                }
            }
            if since.elapsed() > GOES_WITHIN {
                break Some(Asked::NotHeard(since.elapsed()));
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        if let Some(e) = event {
            // SAFETY: opened above.
            let _ = unsafe { CloseHandle(e) };
        }
        shown
    }

    fn acquire_as(suffix: &str, show: bool, on_request: impl Fn(Request) + Send + 'static) -> anyhow::Result<Instance> {
        let (instance, show_name, quit_name) = (named("Instance", suffix), named("Show", suffix), named("Quit", suffix)); // i18n: not shown (a name of the app's own, never read by a person)
        unsafe {
            let since = Instant::now();
            let mutex = loop {
                let mutex = CreateMutexW(None, false, PCWSTR(instance.as_ptr()))?;
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    break mutex;
                }
                // (Its name is there for as long as anybody holds it: this process does not.)
                let _ = CloseHandle(mutex);
                if !show {
                    return Ok(Instance::Other(Asked::Nothing));
                }
                // This process was started by the person and may give the foreground away; the one that runs may not take it.
                let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
                if let Some(asked) = is_shown_by(&instance, &show_name, since) {
                    return Ok(Instance::Other(asked));
                }
            };
            let show = CreateEventW(None, false, false, PCWSTR(show_name.as_ptr()))?;
            let quit = CreateEventW(None, false, false, PCWSTR(quit_name.as_ptr()))?;
            let raw = [show.0 as isize, quit.0 as isize];
            std::thread::Builder::new().name("single-instance".into()).spawn(move || {
                let handles = raw.map(|h| HANDLE(h as *mut _));
                loop {
                    let request = match WaitForMultipleObjects(&handles, false, INFINITE).0 {
                        0 => Request::Show,
                        1 => Request::Quit,
                        _ => break,
                    };
                    on_request(request);
                }
            })?;
            Ok(Instance::First(Guard { _handles: [mutex.0 as isize, raw[0], raw[1]] }))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Opened again as the one before is just going, it runs; beside one that stays, it leaves. (Names of this test's own.)
        #[test]
        fn opened_as_the_one_before_goes_it_runs() {
            let suffix = format!(".test-{}", std::process::id());
            // SAFETY: a mutex of this test's own.
            let hold = || unsafe { CreateMutexW(None, false, PCWSTR(named("Instance", &suffix).as_ptr())).unwrap().0 as isize };
            let going = hold();
            let ends = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                // SAFETY: the handle made above.
                unsafe { CloseHandle(HANDLE(going as *mut _)).unwrap() };
            });
            assert!(matches!(acquire_as(&suffix, false, |_| ()).unwrap(), Instance::Other(Asked::Nothing)), "a hidden start never waits");
            let (asked, asks) = std::sync::mpsc::channel();
            assert!(matches!(acquire_as(&suffix, true, move |r| _ = asked.send(r)).unwrap(), Instance::First(_)));
            ends.join().unwrap();
            assert!(asks.try_recv().is_err(), "nobody asked this one yet");
            // (Its handles stay for the life of the process, as the app's do: it is one that stays now, and answers.)
            let since = Instant::now();
            assert!(matches!(acquire_as(&suffix, true, |_| ()).unwrap(), Instance::Other(Asked::Heard(_))));
            assert!(since.elapsed() < Duration::from_secs(2), "one that answers is not waited for: {:?}", since.elapsed());
            assert_eq!(asks.recv_timeout(Duration::from_secs(2)), Ok(Request::Show));
        }
    }
}

#[cfg(unix)]
pub use unix::{acquire, running, signal, Guard};

#[cfg(unix)]
mod unix {
    use super::{Asked, Instance, Request};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;

    pub struct Guard {
        path: PathBuf,
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn socket_path() -> PathBuf {
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        dir.join(format!("orbiters-desktop{}.sock", super::suffix())) // i18n: not shown (a name of the app's own, never read by a person)
    }

    /// Sends `request` to the running instance; false when none runs.
    pub fn signal(request: Request) -> bool {
        let Ok(mut stream) = UnixStream::connect(socket_path()) else { return false };
        stream.write_all(if request == Request::Show { b"show\n" } else { b"quit\n" }).is_ok()
    }

    /// Whether an instance runs now (it answers on its socket): what a restart waits on before it starts the app again.
    pub fn running() -> bool {
        UnixStream::connect(socket_path()).is_ok()
    }

    /// This process runs, or another does (asked to show its window when `show`).
    pub fn acquire(show: bool, on_request: impl Fn(Request) + Send + 'static) -> anyhow::Result<Instance> {
        let other = if show { signal(Request::Show) } else { UnixStream::connect(socket_path()).is_ok() };
        if other {
            return Ok(Instance::Other(if show { Asked::Heard(std::time::Duration::ZERO) } else { Asked::Nothing }));
        }
        // Nobody answered: a stale socket from a crash.
        let path = socket_path();
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        std::thread::Builder::new().name("single-instance".into()).spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(stream).read_line(&mut line).is_ok() {
                    // A hidden launch only looks: it sends nothing.
                    match line.trim() {
                        "quit" => on_request(Request::Quit),
                        "show" => on_request(Request::Show),
                        _ => {}
                    }
                }
            }
        })?;
        Ok(Instance::First(Guard { path }))
    }
}
