//! The Mac window owns the only decoder and sound. Its panel process reads
//! the latest frame on a local socket in the user's private temporary folder.
//! Neither UI waits for the other. No images or addresses go to disk or IPC
//! snapshots. Drop either end to stop the workers.
use super::still::{Fetch, Still};
use orbiters_core::locks::*;
use orbiters_video::stream::{FrameSource, StreamFrame};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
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

fn same_user(stream: &UnixStream) -> bool {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: the connected socket and both local variables outlive the query.
    unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) == 0 && uid == libc::getuid() }
}

fn path(game: u32) -> PathBuf {
    std::env::temp_dir().join(format!("n4n0-hand-{game}.sock"))
}

pub struct Publisher {
    pub game: u32,
    slot: Arc<Source>,
}

impl Publisher {
    pub fn new(game: u32, video: &str) -> io::Result<Self> {
        let path = path(game);
        // Only the window publishes for this Home game. A new play replaces
        // the previous socket even if its worker is still finishing a write.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        let id = video.to_owned();
        std::thread::Builder::new().name("hand-picture-out".into()).spawn(move || {
            while weak.strong_count() > 0 {
                if let Ok((mut stream, _)) = listener.accept() {
                    if same_user(&stream) {
                        let _ = send(&mut stream, &id, &weak);
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
        })?;
        Ok(Self { game, slot })
    }

    pub fn put(&self, frame: Option<FrameSource>, still: Fetch) {
        *self.slot.locked() = Some((frame, still));
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(path(self.game));
    }
}

fn send(stream: &mut UnixStream, video: &str, slot: &Weak<Source>) -> io::Result<()> {
    // BSD can inherit O_NONBLOCK from the listening socket. A frame
    // spans multiple writes, so allow this worker to wait up to the timeout.
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(Duration::from_millis(400)))?;
    stream.write_all(video.as_bytes())?;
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
            stream.write_all(&w.to_le_bytes())?;
            stream.write_all(&h.to_le_bytes())?;
            let (serial, pts) = match &frame {
                Picture::Movie(f) => (f.serial, f.pts_s),
                Picture::Poster(_) => (0, 0.),
            };
            stream.write_all(&serial.to_le_bytes())?;
            stream.write_all(&pts.to_le_bytes())?;
            stream.write_all(pixels)?;
            previous = Some(frame);
            last = Instant::now();
        } else {
            // A paused frame can be held indefinitely. Notice a departed
            // reader even if no new frame arrives.
            if last.elapsed() > Duration::from_millis(250) {
                stream.write_all(&[0; 24])?;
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
    slot: Arc<Slot>,
}

impl Reader {
    pub fn new(game: u32, video: &str) -> io::Result<Self> {
        let slot = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&slot);
        let id = video.to_owned();
        std::thread::Builder::new().name("hand-picture-in".into()).spawn(move || {
            while weak.strong_count() > 0 {
                if let Ok(mut stream) = UnixStream::connect(path(game)) {
                    if same_user(&stream) {
                        let _ = read(&mut stream, &id, &weak);
                    }
                    if let Some(slot) = weak.upgrade() {
                        *slot.locked() = None;
                    }
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        })?;
        Ok(Self { game, video: video.into(), slot })
    }

    pub fn latest(&self) -> Option<Picture> {
        self.slot.locked().clone()
    }
}

fn read(stream: &mut UnixStream, video: &str, slot: &Weak<Slot>) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(400)))?;
    let mut id = [0; 11];
    stream.read_exact(&mut id)?;
    if id != video.as_bytes() {
        return Ok(());
    }
    while slot.strong_count() > 0 {
        let mut header = [0; 24];
        stream.read_exact(&mut header)?;
        if header == [0; 24] {
            continue;
        }
        let width = u32::from_le_bytes(header[..4].try_into().unwrap());
        let height = u32::from_le_bytes(header[4..8].try_into().unwrap());
        if !(1..=7680).contains(&width) || !(1..=4320).contains(&height) {
            break;
        }
        let mut rgba = vec![0; (width * height * 4) as usize];
        stream.read_exact(&mut rgba)?;
        let Some(slot) = slot.upgrade() else { break };
        let serial = u64::from_le_bytes(header[8..16].try_into().unwrap());
        let pts_s = f64::from_le_bytes(header[16..24].try_into().unwrap());
        *slot.locked() = Some(if serial == 0 {
            Picture::Poster(Arc::new(Still { width, height, rgba }))
        } else {
            Picture::Movie(Arc::new(StreamFrame { width, height, rgba, serial, pts_s }))
        });
    }
    Ok(())
}
