//! The way of the video's pictures on Windows: a named pipe between the window's process (which has the decoder and the sound) and the desktop
//! panels', both started by the same service. As on a Mac ([`super::mac_pipe`]) an end speaks only to the service's other child: the pipe takes no
//! other account and no other computer, and each end asks Windows who is at the other before a byte is said.
pub use super::picture::Picture;
use super::picture::{hello, receive, send, Slot, Source, Wire, LIMIT, POLL};
use super::still::Fetch;
use orbiters_core::locks::*;
use orbiters_video::stream::FrameSource;
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

type Raw = *mut c_void;

/// `OVERLAPPED`, and the calls below: Windows' own, by hand, as their two features of the `windows` crate are on nowhere else here.
#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: [u32; 2],
    event: Raw,
}

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: Raw,
    inherit: i32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateNamedPipeW(name: *const u16, open: u32, mode: u32, instances: u32, out: u32, inward: u32, timeout: u32, security: *const SecurityAttributes) -> Raw;
    fn ConnectNamedPipe(pipe: Raw, overlapped: *mut Overlapped) -> i32;
    fn DisconnectNamedPipe(pipe: Raw) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: *const c_void, how: u32, flags: u32, template: Raw) -> Raw;
    fn ReadFile(file: Raw, into: *mut c_void, bytes: u32, read: *mut u32, overlapped: *mut Overlapped) -> i32;
    fn WriteFile(file: Raw, from: *const c_void, bytes: u32, written: *mut u32, overlapped: *mut Overlapped) -> i32;
    fn GetOverlappedResult(file: Raw, overlapped: *mut Overlapped, moved: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(file: Raw, overlapped: *mut Overlapped) -> i32;
    fn GetNamedPipeClientProcessId(pipe: Raw, pid: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(pipe: Raw, pid: *mut u32) -> i32;
    fn LocalFree(memory: Raw) -> Raw;
}

#[link(name = "advapi32")]
extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(words: *const u16, revision: u32, into: *mut Raw, size: *mut u32) -> i32;
}

const PIPE_ACCESS_DUPLEX: u32 = 3;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
/// Whoever serves the pipe learns who we are, and cannot act as us (`SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`).
const ONLY_NAMED: u32 = 0x0011_0000;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 8;
const GENERIC_READ_WRITE: u32 = 0xC000_0000;
const OPEN_EXISTING: u32 = 3;
const ERROR_IO_PENDING: i32 = 997;
const ERROR_PIPE_CONNECTED: i32 = 535;
/// What Windows keeps of the pictures between the two ends, and the most moved in one call.
const ROOM: u32 = 1 << 20;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The pipe of one service's window and panels, for one VRChat: a second Orbiters - N4N0 beside this one (a test's) has its own.
fn path(service: u32, game: u32) -> Vec<u16> {
    wide(&format!(r"\\.\pipe\n4n0-hand-{service}-{game}"))
}

struct Pipe {
    file: OwnedHandle,
    event: OwnedHandle,
}

impl Pipe {
    fn of(file: Raw) -> io::Result<Self> {
        if file.is_null() || file as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle was just made and has no other owner; the event is made here.
        unsafe {
            let file = OwnedHandle::from_raw_handle(file);
            let event = CreateEventW(None, true, false, PCWSTR::null()).map_err(io::Error::from)?;
            Ok(Self { file, event: OwnedHandle::from_raw_handle(event.0) })
        }
    }

    /// The only server of its name: with the name taken, by whomever, there is no pipe.
    fn serve(name: &[u16]) -> io::Result<Self> {
        // Its owner alone: no other account of this computer reads or opens it.
        let words = wide("D:P(A;;GA;;;OW)");
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: the words end with a 0; the descriptor is Windows' memory, freed below once the pipe is made.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(words.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let security = SecurityAttributes { length: size_of::<SecurityAttributes>() as u32, descriptor, inherit: 0 };
        // SAFETY: the name ends with a 0 and the descriptor lives through the call.
        let pipe = Self::of(unsafe {
            CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED, PIPE_REJECT_REMOTE_CLIENTS, 1, ROOM, 64, 0, &security)
        });
        // SAFETY: allocated by the conversion above, not used again.
        unsafe { LocalFree(descriptor) };
        pipe
    }

    fn open(name: &[u16]) -> io::Result<Self> {
        // SAFETY: the name ends with a 0; an existing pipe is opened, nothing is made.
        Self::of(unsafe { CreateFileW(name.as_ptr(), GENERIC_READ_WRITE, 0, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED | ONLY_NAMED, std::ptr::null_mut()) })
    }

    /// Does `start`, waits for its end, and says how many bytes it moved. Given up when `owner` goes or at `until`; Windows has let go of the
    /// bytes it was given before this returns, whatever happened.
    fn done<T>(&self, owner: &Weak<T>, until: Option<Instant>, start: impl FnOnce(Raw, *mut Overlapped) -> i32) -> io::Result<u32> {
        let mut overlapped = Overlapped { internal: 0, internal_high: 0, offset: [0; 2], event: self.event.as_raw_handle() };
        let file = self.file.as_raw_handle();
        let mut given_up = None;
        if start(file, &mut overlapped) == 0 {
            match io::Error::last_os_error() {
                e if e.raw_os_error() == Some(ERROR_IO_PENDING) => {}
                e if e.raw_os_error() == Some(ERROR_PIPE_CONNECTED) => return Ok(0),
                e => return Err(e),
            }
            loop {
                // SAFETY: an event of ours, alive.
                match unsafe { WaitForSingleObject(HANDLE(self.event.as_raw_handle()), POLL.as_millis() as u32) } {
                    WAIT_OBJECT_0 => break,
                    WAIT_TIMEOUT if owner.strong_count() == 0 => given_up = Some(io::ErrorKind::ConnectionAborted.into()),
                    WAIT_TIMEOUT if until.is_some_and(|t| Instant::now() >= t) => given_up = Some(io::ErrorKind::TimedOut.into()),
                    WAIT_TIMEOUT => continue,
                    _ => given_up = Some(io::Error::last_os_error()),
                }
                // SAFETY: the call under way on this handle, and no other.
                unsafe { CancelIoEx(file, &mut overlapped) };
                break;
            }
        }
        let mut moved = 0;
        // SAFETY: waits until the call is over (at once, or as soon as it is called off): the record and the bytes are Windows' no longer.
        let ok = unsafe { GetOverlappedResult(file, &mut overlapped, &mut moved, 1) };
        match given_up {
            Some(e) => Err(e),
            None if ok == 0 => Err(io::Error::last_os_error()),
            None => Ok(moved),
        }
    }

    /// Someone at the other end, or the owner gone.
    fn accept<T>(&self, owner: &Weak<T>) -> io::Result<()> {
        // SAFETY: the record outlives the call (`done`).
        self.done(owner, None, |pipe, overlapped| unsafe { ConnectNamedPipe(pipe, overlapped) }).map(|_| ())
    }

    fn hang_up(&self) {
        // SAFETY: a pipe of ours.
        unsafe { DisconnectNamedPipe(self.file.as_raw_handle()) };
    }
}

fn all<T>(len: usize, owner: &Weak<T>, until: Instant, mut part: impl FnMut(usize, u32) -> io::Result<u32>) -> io::Result<()> {
    let mut at = 0;
    while at < len {
        if owner.strong_count() == 0 {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        if Instant::now() >= until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match part(at, (len - at).min(ROOM as usize) as u32)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => at += n as usize,
        }
    }
    Ok(())
}

impl Wire for Pipe {
    fn put<T>(&self, owner: &Weak<T>, until: Instant, bytes: &[u8]) -> io::Result<()> {
        all(bytes.len(), owner, until, |at, n| {
            // SAFETY: `n` bytes from `at` are inside the slice, which Windows is done with when `done` returns.
            self.done(owner, Some(until), |pipe, overlapped| unsafe { WriteFile(pipe, bytes[at..].as_ptr().cast(), n, std::ptr::null_mut(), overlapped) })
        })
    }

    fn fill<T>(&self, owner: &Weak<T>, until: Instant, bytes: &mut [u8]) -> io::Result<()> {
        all(bytes.len(), owner, until, |at, n| {
            let into = bytes[at..].as_mut_ptr();
            // SAFETY: as above, and nothing else reads the slice meanwhile.
            self.done(owner, Some(until), |pipe, overlapped| unsafe { ReadFile(pipe, into.cast(), n, std::ptr::null_mut(), overlapped) })
        })
    }
}

// --------------------------------------------------------------------------------------------- who is at the other end

/// The word after the program in a command line: the role our service starts a process in.
fn role_in(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let rest = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?.1,
        None => line.split_once(char::is_whitespace)?.1,
    };
    rest.split_whitespace().next()
}

/// The process that started `pid`, as Windows remembers it.
fn parent(pid: u32) -> Option<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    // SAFETY: a snapshot closed when `list` goes, read with an entry of the size it says.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let _list = OwnedHandle::from_raw_handle(snapshot.0);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            if entry.th32ProcessID == pid {
                return Some(entry.th32ParentProcessID).filter(|p| *p != 0);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
    }
    None
}

/// Our service: the process that started this one.
fn service() -> Option<u32> {
    static SERVICE: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *SERVICE.get_or_init(|| if cfg!(test) { Some(std::process::id()) } else { parent(std::process::id()) })
}

/// A process held open: its number is nobody else's meanwhile.
struct Process(OwnedHandle);

impl Process {
    fn open(pid: u32) -> Option<Self> {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        // SAFETY: a handle of ours, closed with it.
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().map(|h| Self(OwnedHandle::from_raw_handle(h.0))) }
    }

    fn program(&self) -> Option<String> {
        use windows::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
        let mut name = vec![0u16; 32_768];
        let mut length = name.len() as u32;
        // SAFETY: the buffer and its length are ours.
        unsafe { QueryFullProcessImageNameW(HANDLE(self.0.as_raw_handle()), PROCESS_NAME_WIN32, windows::core::PWSTR(name.as_mut_ptr()), &mut length) }.ok()?;
        Some(String::from_utf16_lossy(&name[..length as usize]))
    }
}

/// Whether `pid` is the service's child of this `role`: the same program as this one and as the service, started by it. A process of the same
/// account, even of this same program, is not.
fn ours(pid: u32, role: &str) -> bool {
    let me = std::process::id();
    if pid == me {
        // Both ends in one process: the unit tests' alone.
        return cfg!(test);
    }
    let started_by = |pid: u32| parent(pid).and_then(|by| Some((by, Process::open(by)?.program()?)));
    let checked = || {
        let them = Process::open(pid)?;
        let program = Process::open(me)?.program()?;
        let (service, its_program) = started_by(me)?;
        let same = |other: &str| other.eq_ignore_ascii_case(&program);
        Some(
            started_by(pid).is_some_and(|(by, _)| by == service)
                && same(&its_program)
                && same(&them.program()?)
                && orbiters_core::launcher_seen::command_line(pid).as_deref().and_then(role_in) == Some(role),
        )
    };
    checked().unwrap_or(false)
}

impl Pipe {
    fn client(&self) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: a pipe of ours; Windows writes one number.
        (unsafe { GetNamedPipeClientProcessId(self.file.as_raw_handle(), &mut pid) } != 0).then_some(pid)
    }

    fn server(&self) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: as above.
        (unsafe { GetNamedPipeServerProcessId(self.file.as_raw_handle(), &mut pid) } != 0).then_some(pid)
    }
}

// --------------------------------------------------------------------------------------------- the two ends

/// The window's end: gives the pictures to the panels, when they ask.
pub struct Publisher {
    pub game: u32,
    slot: Arc<Source>,
}

impl Publisher {
    pub fn new(game: u32, video: &str, session: u64) -> io::Result<Self> {
        let id = hello(video, session)?;
        let pipe = Pipe::serve(&path(service().ok_or(io::ErrorKind::NotFound)?, game))?;
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        std::thread::Builder::new().name("hand-picture-out".into()).spawn(move || {
            while weak.strong_count() > 0 {
                if pipe.accept(&weak).is_ok() && pipe.client().is_some_and(|pid| ours(pid, "--orbit-desktop")) {
                    let _ = send(&pipe, &id, &weak);
                }
                pipe.hang_up();
                std::thread::sleep(POLL);
            }
        })?;
        Ok(Self { game, slot })
    }

    pub fn put(&self, frame: Option<FrameSource>, still: Fetch) {
        *self.slot.locked() = Some((frame, still));
    }
}

/// The panels' end: the newest picture there is.
pub struct Reader {
    pub game: u32,
    pub video: String,
    pub session: u64,
    slot: Arc<Slot>,
}

impl Reader {
    pub fn new(game: u32, video: &str, session: u64) -> io::Result<Self> {
        let id = hello(video, session)?;
        let name = path(service().ok_or(io::ErrorKind::NotFound)?, game);
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        std::thread::Builder::new().name("hand-picture-in".into()).spawn(move || {
            while weak.strong_count() > 0 {
                if let Ok(pipe) = Pipe::open(&name) {
                    if pipe.server().is_some_and(|pid| ours(pid, "--window")) {
                        let _ = receive(&pipe, &id, &weak);
                    }
                    if let Some(slot) = weak.upgrade() {
                        *slot.locked() = None;
                    }
                }
                std::thread::sleep(4 * POLL);
            }
        })?;
        Ok(Self { game, video: video.into(), session, slot })
    }

    pub fn latest(&self) -> Option<Picture> {
        self.slot.locked().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::super::still::Still;
    use super::*;
    use std::time::Duration;

    const VIDEO: &str = "aqz-KE-bpKQ";

    /// A number no VRChat of this computer has, another at each call.
    fn game() -> u32 {
        u32::from_ne_bytes(uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap()) | (1 << 31)
    }

    fn until(mut there: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if there() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// Two ends of a pipe of the test's own, connected.
    fn pair() -> (Pipe, Pipe) {
        let name = path(std::process::id(), game());
        let server = Pipe::serve(&name).unwrap();
        let client = Pipe::open(&name).unwrap();
        let alive = Arc::new(());
        server.accept(&Arc::downgrade(&alive)).unwrap();
        (server, client)
    }

    fn put(wire: &Pipe, bytes: &[u8]) -> io::Result<()> {
        let alive = Arc::new(());
        wire.put(&Arc::downgrade(&alive), Instant::now() + LIMIT, bytes)
    }

    fn header(w: u32, h: u32, serial: u64, pts: f64) -> Vec<u8> {
        [w.to_le_bytes().as_slice(), &h.to_le_bytes(), &serial.to_le_bytes(), &pts.to_le_bytes()].concat()
    }

    /// What the panels' end keeps of these bytes, once the other end is gone.
    fn received(bytes: &[u8]) -> Option<Picture> {
        let (server, client) = pair();
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        let reader = std::thread::spawn(move || receive(&client, &hello(VIDEO, 1).unwrap(), &weak));
        let _ = put(&server, bytes);
        // (a pipe closed with bytes in it loses them: it stays until the reader has given up)
        let _ = reader.join();
        let kept = slot.locked().take();
        kept
    }

    #[test]
    fn a_whole_picture_arrives_as_it_was_sent() {
        let rgba: Vec<u8> = (0..1920u32 * 1080 * 4).map(|i| (i % 251) as u8).collect();
        let bytes = [hello(VIDEO, 1).unwrap().as_slice(), &header(1920, 1080, 3, 1.5), &rgba].concat();
        let Some(Picture::Movie(frame)) = received(&bytes) else { panic!("no picture") };
        assert_eq!((frame.width, frame.height, frame.serial, frame.pts_s), (1920, 1080, 3, 1.5));
        assert!(frame.rgba == rgba);
    }

    #[test]
    fn the_still_picture_goes_from_the_window_to_the_panels_and_a_replay_is_another() {
        let game = game();
        let still = Fetch::of(Still { width: 2, height: 1, rgba: vec![1, 2, 3, 255, 4, 5, 6, 255] });
        let publisher = Publisher::new(game, VIDEO, 7).unwrap();
        publisher.put(None, still);
        let other = Reader::new(game, VIDEO, 8).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(other.latest().is_none(), "another playing of the same video");
        drop(other);
        let reader = Reader::new(game, VIDEO, 7).unwrap();
        assert!(until(|| matches!(reader.latest(), Some(Picture::Poster(s)) if s.rgba[..4] == [1, 2, 3, 255])));
        // The window's end goes: no old picture stays on the avatar's screen, and the name is free for the next video.
        drop(publisher);
        assert!(until(|| reader.latest().is_none()));
        assert!(until(|| Publisher::new(game, VIDEO, 9).is_ok()));
    }

    #[test]
    fn what_is_not_this_video_s_or_not_a_picture_is_refused() {
        let good = |id: &str, session, head: Vec<u8>| received(&[hello(id, session).unwrap().as_slice(), &head, &[255; 4]].concat());
        assert!(good(VIDEO, 1, header(1, 1, 1, 0.)).is_some());
        assert!(good("YE7VzlLtp-4", 1, header(1, 1, 1, 0.)).is_none());
        assert!(good(VIDEO, 2, header(1, 1, 1, 0.)).is_none());
        assert!(good(VIDEO, 1, header(1, 1, 1, f64::NAN)).is_none());
        assert!(good(VIDEO, 1, header(1, 1, 1, -1.)).is_none());
        assert!(good(VIDEO, 1, header(7680, 4320, 1, 0.)).is_none());
        assert!(Publisher::new(game(), "bad", 1).is_err() && Reader::new(game(), "bad", 1).is_err());
    }

    #[test]
    fn a_name_already_served_is_not_served_twice() {
        let game = game();
        let _first = Publisher::new(game, VIDEO, 1).unwrap();
        assert!(Publisher::new(game, VIDEO, 1).is_err());
    }

    /// Whoever closes the hand player does not wait for a stuck end: a read with nothing to read and a write nobody reads both end.
    #[test]
    fn a_stuck_end_lets_go_when_its_owner_goes_and_in_time() {
        let (server, client) = pair();
        let owner = Arc::new(());
        let weak = Arc::downgrade(&owner);
        let far = Instant::now() + Duration::from_secs(60);
        let reader = std::thread::spawn(move || client.fill(&weak, far, &mut [0; 8]).unwrap_err().kind());
        std::thread::sleep(Duration::from_millis(40));
        let began = Instant::now();
        drop(owner);
        assert_eq!(reader.join().unwrap(), io::ErrorKind::ConnectionAborted);
        assert!(began.elapsed() < Duration::from_millis(500));
        drop(server);
        let (server, _client) = pair();
        assert_eq!(put(&server, &vec![0; 16 << 20]).unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn the_role_is_the_first_word_after_the_program() {
        assert_eq!(role_in(r#""C:\Some folder\orbiters.exe" --window --service 1 2"#), Some("--window"));
        assert_eq!(role_in(r"C:\orbiters.exe --orbit-desktop --service 1 --window"), Some("--orbit-desktop"));
        assert_eq!(role_in(r#""C:\a --window\orbiters.exe""#), None);
        assert_eq!(role_in(""), None);
    }

    /// A program of the same person that is not the service's other child is refused, whatever it says it is.
    #[test]
    fn another_program_of_the_same_person_is_not_the_other_end() {
        use std::os::windows::process::CommandExt;
        let mut child = std::process::Command::new("cmd").args(["/C", "more"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).creation_flags(0x0800_0000).spawn().unwrap();
        assert!(!ours(child.id(), "/C") && !ours(child.id(), "--window") && !ours(child.id(), "--orbit-desktop"));
        drop(child.stdin.take());
        let _ = child.wait();
        assert!(!ours(0, "--window"));
    }
}
