//! The video's pictures on their way from the window's process, which has the only decoder and the sound, to the panels' one, which lays them over
//! the avatar's screen on the desktop. The words said on the way and their bounds are here; the way itself is each system's own: a socket on a Mac
//! ([`super::mac_pipe`]), a named pipe on Windows ([`super::win_pipe`]). Neither end waits for the other, and no picture or address goes to disk or
//! into the snapshots.
use super::still::{Fetch, Still};
use orbiters_core::locks::*;
use orbiters_video::stream::{FrameSource, StreamFrame};
use std::io;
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

/// The newest picture that arrived, at the panels' end.
pub(super) type Slot = Mutex<Option<Picture>>;
/// Where the window's end takes the pictures from.
pub(super) type Source = Mutex<Option<(Option<FrameSource>, Fetch)>>;

pub(super) const LIMIT: Duration = Duration::from_millis(500);
pub(super) const POLL: Duration = Duration::from_millis(20);

/// A connection between the two ends. Each call moves all of `bytes`, by `until` at the latest, and gives up as soon as `owner` has gone.
pub(super) trait Wire {
    fn put<T>(&self, owner: &Weak<T>, until: Instant, bytes: &[u8]) -> io::Result<()>;
    fn fill<T>(&self, owner: &Weak<T>, until: Instant, bytes: &mut [u8]) -> io::Result<()>;
}

/// The panel needs at most the largest muxed HD listing. Bound both axes:
/// the warp expands a tall or wide picture to a 16:9 canvas.
pub(super) fn bytes(width: u32, height: u32) -> io::Result<usize> {
    if !(1..=1920).contains(&width) || !(1..=1080).contains(&height) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((width * height * 4) as usize)
}

pub(super) fn hello(video: &str, session: u64) -> io::Result<[u8; 19]> {
    if !super::resolve::is_video_id(video) || session == 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut hello = [0; 19];
    hello[..11].copy_from_slice(video.as_bytes());
    hello[11..].copy_from_slice(&session.to_le_bytes());
    Ok(hello)
}

pub(super) fn send(wire: &impl Wire, id: &[u8; 19], slot: &Weak<Source>) -> io::Result<()> {
    wire.put(slot, Instant::now() + LIMIT, id)?;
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
            wire.put(slot, until, &w.to_le_bytes())?;
            wire.put(slot, until, &h.to_le_bytes())?;
            wire.put(slot, until, &serial.to_le_bytes())?;
            wire.put(slot, until, &pts.to_le_bytes())?;
            wire.put(slot, until, pixels)?;
            previous = Some(frame);
            last = Instant::now();
        } else {
            if last.elapsed() > Duration::from_millis(200) {
                wire.put(slot, Instant::now() + LIMIT, &[0; 24])?;
                last = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
    Ok(())
}

pub(super) fn receive(wire: &impl Wire, expected: &[u8; 19], slot: &Weak<Slot>) -> io::Result<()> {
    let mut id = [0; 19];
    wire.fill(slot, Instant::now() + LIMIT, &mut id)?;
    if &id != expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut last = None;
    while slot.strong_count() > 0 {
        let mut header = [0; 24];
        let until = Instant::now() + LIMIT;
        wire.fill(slot, until, &mut header)?;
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
        wire.fill(slot, until, &mut rgba)?;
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
