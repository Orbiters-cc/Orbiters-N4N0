//! The Mac window owns the only decoder and sound. Its panel process reads
//! the latest frame on a local socket in the user's private temporary folder.
//! Neither UI waits for the other. No images or addresses go to disk or IPC
//! snapshots. Drop either end to stop the workers.
use super::still::{Fetch, Still};
use orbiters_core::locks::*;
use orbiters_core::mac_process;
use orbiters_video::stream::{FrameSource, StreamFrame};
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub enum Picture {
    Poster(Arc<Still>),
    Movie(Arc<StreamFrame>),
}

impl Picture {
    pub fn pixels(&self) -> (u32, u32, &[u8]) {
        match self {
            Self::Poster(f) => (f.width, f.height, &f.rgba),
            Self::Movie(f) => (f.width, f.height, &f.rgba),
        }
    }

    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Poster(a), Self::Poster(b)) => Arc::ptr_eq(a, b),
            (Self::Movie(a), Self::Movie(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

type Slot = Mutex<Option<Picture>>;
type Source = Mutex<Option<(Option<FrameSource>, Fetch)>>;

const LIMIT: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_millis(20);

/// The service starts both siblings. An arbitrary instance run by the same
/// account, even from this same binary, is not a panel or window of ours.
fn peer(stream: &UnixStream, role: &str) -> bool {
    let (mut uid, mut gid, mut pid) = (0, 0, 0i32);
    let mut len = size_of::<i32>() as libc::socklen_t;
    // SAFETY: all outputs are writable for their declared sizes.
    unsafe {
        if libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) != 0
            || uid != libc::geteuid()
            || libc::getsockopt(stream.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&mut pid as *mut i32).cast(), &mut len) != 0
            || len as usize != size_of::<i32>()
            || pid <= 1
        {
            return false;
        }
    }
    let pid = pid as u32;
    let me = std::process::id();
    if pid == me {
        // Only the stand-in and the unit tests have both ends in one process.
        return cfg!(test) || std::env::args_os().nth(1).is_some_and(|s| s == "--orbit-lab");
    }
    let (Some(us), Some(them), Some(exe)) = (mac_process::process(me), mac_process::process(pid), mac_process::executable(me)) else { return false };
    us.parent > 1
        && us.parent == them.parent
        && mac_process::executable(us.parent).as_ref() == Some(&exe)
        && mac_process::executable(pid).as_ref() == Some(&exe)
        && mac_process::started_with(pid, them.birth).is_some_and(|(args, _)| args.get(1).is_some_and(|a| a == role))
        && mac_process::process(pid) == Some(them)
}

/// Use Darwin's short per-user directory even with a long or shared TMPDIR.
fn path(game: u32) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buf = [0u8; 104];
    // SAFETY: confstr writes at most buf.len() bytes, including the NUL.
    let len = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buf.as_mut_ptr().cast(), buf.len()) };
    if !(2..=buf.len()).contains(&len) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let dir = Path::new(std::ffi::OsStr::from_bytes(&buf[..len - 1]));
    let meta = fs::symlink_metadata(dir)?;
    if !dir.is_absolute() || !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let name = dir.join(format!("n4n0-hand-{game}.sock"));
    if name.as_os_str().len() >= buf.len() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(name)
}

fn socket_file(name: &Path) -> io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(name)?;
    if !meta.file_type().is_socket() || meta.uid() != unsafe { libc::geteuid() } {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(meta)
}

fn connect(name: &Path) -> io::Result<UnixStream> {
    use socket2::{Domain, SockAddr, Socket, Type};
    let socket = Socket::new(Domain::UNIX, Type::STREAM, None)?;
    socket.set_nonblocking(true)?;
    socket.connect(&SockAddr::unix(name)?)?;
    Ok(socket.into())
}

struct Bound {
    name: PathBuf,
    inode: u64,
}

impl Bound {
    fn listen(name: PathBuf) -> io::Result<(Self, UnixListener)> {
        let listener = match UnixListener::bind(&name) {
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                let old = socket_file(&name)?;
                // Only ECONNREFUSED proves the previous listener has gone.
                if !matches!(connect(&name), Err(e) if e.kind() == io::ErrorKind::ConnectionRefused) || socket_file(&name)?.ino() != old.ino() {
                    return Err(e);
                }
                fs::remove_file(&name)?;
                UnixListener::bind(&name)?
            }
            result => result?,
        };
        let bound = Self { inode: socket_file(&name)?.ino(), name };
        bound.restrict()?;
        listener.set_nonblocking(true)?;
        Ok((bound, listener))
    }

    fn restrict(&self) -> io::Result<()> {
        let name = std::ffi::CString::new(self.name.as_os_str().as_encoded_bytes())?;
        // SAFETY: name is NUL terminated and valid for this call. Never
        // follow a link substituted between bind and setting the mode.
        if unsafe { libc::fchmodat(libc::AT_FDCWD, name.as_ptr(), 0o600, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let file = socket_file(&self.name)?;
        if file.ino() != self.inode || file.mode() & 0o777 != 0o600 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        if socket_file(&self.name).is_ok_and(|m| m.ino() == self.inode) {
            let _ = fs::remove_file(&self.name);
        }
    }
}

/// Deadlines cover the entire message. Partial progress never extends them.
/// The weak owner is also checked between partial reads and during backpressure.
fn transfer<T>(
    socket: &UnixStream,
    owner: &Weak<T>,
    until: Instant,
    events: i16,
    len: usize,
    mut part: impl FnMut(usize) -> io::Result<usize>,
) -> io::Result<()> {
    let mut at = 0;
    while at < len {
        if owner.strong_count() == 0 {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        if Instant::now() >= until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match part(at) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => at += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                let mut fd = libc::pollfd { fd: socket.as_raw_fd(), events, revents: 0 };
                // SAFETY: exactly one live descriptor and one writable pollfd.
                if unsafe { libc::poll(&mut fd, 1, POLL.as_millis() as i32) } < 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn write(mut socket: &UnixStream, owner: &Weak<Source>, until: Instant, bytes: &[u8]) -> io::Result<()> {
    transfer(socket, owner, until, libc::POLLOUT, bytes.len(), |at| socket.write(&bytes[at..]))
}

fn take(mut socket: &UnixStream, owner: &Weak<Slot>, until: Instant, bytes: &mut [u8]) -> io::Result<()> {
    transfer(socket, owner, until, libc::POLLIN, bytes.len(), |at| socket.read(&mut bytes[at..]))
}

/// The panel needs at most the largest muxed HD listing. Bound both axes:
/// the warp expands a tall or wide picture to a 16:9 canvas.
fn bytes(width: u32, height: u32) -> io::Result<usize> {
    if !(1..=1920).contains(&width) || !(1..=1080).contains(&height) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((width * height * 4) as usize)
}

fn hello(video: &str, session: u64) -> io::Result<[u8; 19]> {
    if !super::resolve::is_video_id(video) || session == 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut hello = [0; 19];
    hello[..11].copy_from_slice(video.as_bytes());
    hello[11..].copy_from_slice(&session.to_le_bytes());
    Ok(hello)
}

pub struct Publisher {
    pub game: u32,
    slot: Arc<Source>,
    _bound: Bound,
}

impl Publisher {
    pub fn new(game: u32, video: &str, session: u64) -> io::Result<Self> {
        let id = hello(video, session)?;
        let (bound, listener) = Bound::listen(path(game)?)?;
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        std::thread::Builder::new().name("hand-picture-out".into()).spawn(move || {
            while weak.strong_count() > 0 {
                if let Ok((stream, _)) = listener.accept() {
                    if peer(&stream, "--orbit-desktop") {
                        let _ = send(&stream, &id, &weak);
                    }
                }
                std::thread::sleep(POLL);
            }
        })?;
        Ok(Self { game, slot, _bound: bound })
    }

    pub fn put(&self, frame: Option<FrameSource>, still: Fetch) {
        *self.slot.locked() = Some((frame, still));
    }
}

fn send(stream: &UnixStream, id: &[u8; 19], slot: &Weak<Source>) -> io::Result<()> {
    stream.set_nonblocking(true)?;
    write(stream, slot, Instant::now() + LIMIT, id)?;
    let mut previous: Option<Picture> = None;
    let mut last = Instant::now();
    while let Some(current) = slot.upgrade() {
        let next = current
            .locked()
            .as_ref()
            .and_then(|(frame, still)| frame.as_ref().and_then(FrameSource::latest).map(Picture::Movie).or_else(|| still.ready().map(Picture::Poster)));
        drop(current);
        if let Some(frame) = next.filter(|f| previous.as_ref().is_none_or(|old| !f.same(old))) {
            let (w, h, pixels) = frame.pixels();
            if pixels.len() != bytes(w, h)? {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let (serial, pts) = match &frame {
                Picture::Movie(f) => (f.serial, f.pts_s),
                Picture::Poster(_) => (0, 0.),
            };
            let until = Instant::now() + LIMIT;
            write(stream, slot, until, &w.to_le_bytes())?;
            write(stream, slot, until, &h.to_le_bytes())?;
            write(stream, slot, until, &serial.to_le_bytes())?;
            write(stream, slot, until, &pts.to_le_bytes())?;
            write(stream, slot, until, pixels)?;
            previous = Some(frame);
            last = Instant::now();
        } else {
            if last.elapsed() > Duration::from_millis(200) {
                write(stream, slot, Instant::now() + LIMIT, &[0; 24])?;
                last = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
    Ok(())
}

pub struct Reader {
    pub game: u32,
    pub video: String,
    pub session: u64,
    slot: Arc<Slot>,
}

impl Reader {
    pub fn new(game: u32, video: &str, session: u64) -> io::Result<Self> {
        let id = hello(video, session)?;
        let name = path(game)?;
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        std::thread::Builder::new().name("hand-picture-in".into()).spawn(move || {
            while weak.strong_count() > 0 {
                if socket_file(&name).is_ok_and(|m| m.mode() & 0o777 == 0o600) {
                    if let Ok(stream) = connect(&name) {
                        if peer(&stream, "--window") {
                            let _ = read(&stream, &id, &weak);
                        }
                        if let Some(slot) = weak.upgrade() {
                            *slot.locked() = None;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        })?;
        Ok(Self { game, video: video.into(), session, slot })
    }

    pub fn latest(&self) -> Option<Picture> {
        self.slot.locked().clone()
    }
}

fn read(stream: &UnixStream, expected: &[u8; 19], slot: &Weak<Slot>) -> io::Result<()> {
    stream.set_nonblocking(true)?;
    let mut id = [0; 19];
    take(stream, slot, Instant::now() + LIMIT, &mut id)?;
    if &id != expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut last = None;
    while slot.strong_count() > 0 {
        let mut header = [0; 24];
        let until = Instant::now() + LIMIT;
        take(stream, slot, until, &mut header)?;
        if header == [0; 24] {
            continue;
        }
        let width = u32::from_le_bytes(header[..4].try_into().unwrap());
        let height = u32::from_le_bytes(header[4..8].try_into().unwrap());
        let serial = u64::from_le_bytes(header[8..16].try_into().unwrap());
        let pts_s = f64::from_le_bytes(header[16..24].try_into().unwrap());
        if !pts_s.is_finite() || pts_s < 0. || (serial == 0 && pts_s != 0.) || last.is_some_and(|n| serial <= n) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut rgba = vec![0; bytes(width, height)?];
        take(stream, slot, until, &mut rgba)?;
        let Some(slot) = slot.upgrade() else { break };
        last = Some(serial);
        *slot.locked() = Some(if serial == 0 {
            Picture::Poster(Arc::new(Still { width, height, rgba }))
        } else {
            Picture::Movie(Arc::new(StreamFrame { width, height, rgba, serial, pts_s }))
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::net::Shutdown;
    use std::os::unix::fs::MetadataExt;

    const VIDEO: &str = "aqz-KE-bpKQ";

    fn game() -> u32 {
        u32::from_ne_bytes(uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap()) | (1 << 31)
    }

    #[test]
    fn a_regular_file_is_never_replaced() {
        let game = game();
        let name = path(game).unwrap();
        fs::File::create_new(&name).unwrap();
        let result = Publisher::new(game, VIDEO, 1);
        let kept = name.is_file();
        let _ = fs::remove_file(name);
        assert!(result.is_err() && kept);
    }

    #[test]
    fn private_socket_recovers_after_crash_and_leaves_no_name() {
        let game = game();
        let name = path(game).unwrap();
        drop(UnixListener::bind(&name).unwrap());
        let publisher = Publisher::new(game, VIDEO, 1).unwrap();
        assert_eq!(fs::symlink_metadata(&name).unwrap().mode() & 0o777, 0o600);
        drop(publisher);
        assert!(!name.exists());
    }

    #[test]
    fn old_publisher_cannot_remove_a_successor() {
        let game = game();
        let publisher = Publisher::new(game, VIDEO, 1).unwrap();
        let name = path(game).unwrap();
        fs::remove_file(&name).unwrap();
        let other = UnixListener::bind(&name).unwrap();
        drop(publisher);
        let kept = name.exists();
        drop(other);
        let _ = fs::remove_file(name);
        assert!(kept);
    }

    #[test]
    fn setting_the_mode_does_not_follow_a_replaced_socket() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let name = path(game()).unwrap();
        let (bound, _listener) = Bound::listen(name.clone()).unwrap();
        fs::remove_file(&name).unwrap();
        let file = name.with_extension("other");
        fs::File::create_new(&file).unwrap().set_permissions(fs::Permissions::from_mode(0o644)).unwrap();
        symlink(&file, &name).unwrap();
        let result = bound.restrict();
        let mode = fs::metadata(&file).unwrap().mode() & 0o777;
        fs::remove_file(name).unwrap();
        fs::remove_file(file).unwrap();
        assert!(result.is_err());
        assert_eq!(mode, 0o644);
    }

    #[test]
    fn only_a_valid_video_can_open_a_channel() {
        assert!(Publisher::new(game(), "bad", 1).is_err());
        assert!(Reader::new(game(), "bad", 1).is_err());
    }

    // Spawn two real siblings under this test binary. The test runner accepts
    // either flag first, so each role has a distinct argv[1] as in the app.
    #[test]
    fn only_the_service_s_other_child_can_connect() {
        use std::process::Command;
        const ENV: &str = "ORBITERS_HAND_TEST_SOCKET";
        if let Ok(value) = std::env::var(ENV) {
            let name = path(value.parse().unwrap()).unwrap();
            let until = Instant::now() + Duration::from_secs(8);
            if std::env::args().nth(1).as_deref() == Some("--exact") {
                let (_bound, listener) = Bound::listen(name).unwrap();
                loop {
                    if let Ok((mut socket, _)) = listener.accept() {
                        assert!(!peer(&socket, "--window"));
                        assert!(peer(&socket, "--nocapture"));
                        socket.set_nonblocking(false).unwrap();
                        socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                        socket.write_all(&[1]).unwrap();
                        socket.read_exact(&mut [0]).unwrap();
                        return;
                    }
                    assert!(Instant::now() < until);
                    std::thread::sleep(POLL);
                }
            }
            loop {
                if let Ok(mut socket) = UnixStream::connect(&name) {
                    assert!(!peer(&socket, "--orbit-desktop"));
                    assert!(peer(&socket, "--exact"));
                    socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                    socket.read_exact(&mut [0]).unwrap();
                    socket.write_all(&[1]).unwrap();
                    return;
                }
                assert!(Instant::now() < until);
                std::thread::sleep(POLL);
            }
        }
        let game = game();
        let launch = |flags: [&str; 2]| {
            Command::new(std::env::current_exe().unwrap())
                .args(flags)
                .arg("hand_player::mac_pipe::tests::only_the_service_s_other_child_can_connect")
                .env(ENV, game.to_string())
                .spawn()
                .unwrap()
        };
        let mut window = launch(["--exact", "--nocapture"]);
        let mut panel = launch(["--nocapture", "--exact"]);
        let status = (window.wait().unwrap(), panel.wait().unwrap());
        assert!(status.0.success() && status.1.success());
    }

    #[test]
    fn the_user_alone_is_not_a_peer_credential() {
        let name = path(game()).unwrap();
        let (_bound, listener) = Bound::listen(name.clone()).unwrap();
        let mut child = std::process::Command::new("/usr/bin/nc").arg("-U").arg(&name).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        let trusted = loop {
            if let Ok((socket, _)) = listener.accept() {
                break peer(&socket, "--window") || peer(&socket, "--orbit-desktop");
            }
            assert!(Instant::now() < until);
            std::thread::sleep(POLL);
        };
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(!trusted);
    }

    #[test]
    fn publisher_cannot_displace_a_live_session() {
        let game = game();
        let _first = Publisher::new(game, VIDEO, 1).unwrap();
        assert!(Publisher::new(game, VIDEO, 1).is_err());
    }

    #[test]
    fn a_stalled_read_ends_on_close() {
        let (client, _server) = UnixStream::pair().unwrap();
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        let worker = std::thread::spawn(move || read(&client, &hello(VIDEO, 1).unwrap(), &weak));
        std::thread::sleep(Duration::from_millis(40));
        drop(slot);
        let began = Instant::now();
        let _ = worker.join();
        assert!(began.elapsed() < Duration::from_millis(200));
    }

    fn header(w: u32, h: u32, serial: u64, pts: f64) -> Vec<u8> {
        [w.to_le_bytes().as_slice(), &h.to_le_bytes(), &serial.to_le_bytes(), &pts.to_le_bytes()].concat()
    }

    fn receive(bytes: &[u8]) -> Option<Picture> {
        let (client, mut server) = UnixStream::pair().unwrap();
        let slot = Arc::new(Mutex::new(None));
        server.write_all(bytes).unwrap();
        server.shutdown(Shutdown::Write).unwrap();
        let _ = read(&client, &hello(VIDEO, 1).unwrap(), &Arc::downgrade(&slot));
        let result = slot.locked().take();
        result
    }

    #[test]
    fn rejects_other_videos_and_invalid_timestamps() {
        let packet = |video: &str, pts| [hello(video, 1).unwrap().as_slice(), &header(1, 1, 1, pts), &[255; 4]].concat();
        assert!(receive(&packet("YE7VzlLtp-4", 1.)).is_none());
        assert!(receive(&packet(VIDEO, f64::NAN)).is_none());
        assert!(receive(&packet(VIDEO, -1.)).is_none());
    }

    #[test]
    fn a_replay_of_the_same_video_has_a_new_identity() {
        let bytes = [hello(VIDEO, 2).unwrap().as_slice(), &header(1, 1, 1, 0.), &[255; 4]].concat();
        assert!(receive(&bytes).is_none());
    }

    #[test]
    fn closing_a_full_socket_cancels_the_writer() {
        let (client, _server) = UnixStream::pair().unwrap();
        client.set_nonblocking(true).unwrap();
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        let worker = std::thread::spawn(move || write(&client, &weak, Instant::now() + LIMIT, &vec![0; 8 << 20]));
        std::thread::sleep(Duration::from_millis(40));
        drop(slot);
        assert_eq!(worker.join().unwrap().unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    }

    #[test]
    fn rejects_replayed_frame_serials() {
        let bytes = [hello(VIDEO, 1).unwrap().as_slice(), &header(1, 1, 10, 1.), &[255; 4], &header(1, 1, 9, 2.), &[0; 4]].concat();
        assert!(matches!(receive(&bytes), Some(Picture::Movie(f)) if f.serial == 10));
    }

    #[test]
    fn a_trickle_cannot_keep_a_packet_alive() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        let worker = std::thread::spawn(move || read(&client, &hello(VIDEO, 1).unwrap(), &weak));
        server.write_all(&hello(VIDEO, 1).unwrap()).unwrap();
        for _ in 0..10 {
            if server.write_all(&[0]).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let stopped = worker.is_finished();
        drop(server);
        let _ = worker.join();
        assert!(stopped);
    }

    #[test]
    fn excessive_dimensions_are_refused_before_waiting_for_pixels() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let slot = Arc::new(Mutex::new(None));
        server.write_all(&hello(VIDEO, 1).unwrap()).unwrap();
        server.write_all(&header(7680, 4320, 1, 0.)).unwrap();
        let began = Instant::now();
        let _ = read(&client, &hello(VIDEO, 1).unwrap(), &Arc::downgrade(&slot));
        assert!(began.elapsed() < Duration::from_millis(200));
    }
}
