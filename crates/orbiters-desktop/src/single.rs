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
    Other,
}

#[cfg(windows)]
pub use win::{acquire, running, signal, Guard};

#[cfg(windows)]
mod win {
    use super::{Instance, Request};
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForMultipleObjects, EVENT_MODIFY_STATE, INFINITE};

    /// `Local\OrbitersDesktop.<what>`, with a sandboxed service's mark.
    fn name(what: &str) -> HSTRING {
        HSTRING::from(format!("Local\\OrbitersDesktop.{what}{}", super::suffix()))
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
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
        let instance = name("Instance"); // i18n: not shown (a name of the app's own, never read by a person)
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
        let (instance, show_name, quit_name) = (name("Instance"), name("Show"), name("Quit")); // i18n: not shown (a name of the app's own, never read by a person)
        unsafe {
            let mutex = CreateMutexW(None, false, PCWSTR(instance.as_ptr()))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if show {
                    // This process was started by the person and may give the foreground away; the one that runs may not take it.
                    let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
                    signal(Request::Show);
                }
                return Ok(Instance::Other);
            }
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
}

#[cfg(unix)]
pub use unix::{acquire, running, signal, Guard};

#[cfg(unix)]
mod unix {
    use super::{Instance, Request};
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
            return Ok(Instance::Other);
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
