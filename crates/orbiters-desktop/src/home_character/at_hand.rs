//! The avatars Home has at hand: the one taken off last, so that it is back at once when VRChat refuses the new one, and the one the
//! pointer rests on in the Wearing row. Each is whole on the graphics card, and stands on the page from one frame to the next.
//!
//! None of it is for long: a while after the last change or look at the row all of it is let go of.
use super::choice::Choice;
use super::view::Body;
use super::{From, Stop};
use orbiters_character::parts::Part;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// All of it goes so long after it was last of use.
pub(super) const FOR: Duration = Duration::from_secs(45);
/// So many at most, and so much of the graphics card: beside the one taken off last, which may have to come back, and the newest.
const MOST: usize = 3;
const BYTES: u64 = 256 << 20;

/// What Home knows of an avatar beside its body.
#[derive(Clone)]
pub(super) struct Known {
    pub from: From,
    pub parts: Vec<Part>,
    pub choice: Choice,
}

/// One on its way, for a pointer that rests on it; told to stop here.
struct Coming {
    avatar: String,
    answer: Receiver<Option<(Known, Body)>>,
    _stop: Stop,
}

#[derive(Default)]
pub struct AtHand {
    known: Vec<(String, Known)>,
    /// The newest is the last.
    bodies: Vec<Body>,
    /// The one taken off last.
    off: String,
    coming: Option<Coming>,
    used: Option<Instant>,
    /// The one the pointer rests on, once it was begun: not again while the pointer stays, whether it could be made ready or was let go of.
    pointed: String,
}

impl AtHand {
    /// What is known of the one that stands there, before another takes its place.
    pub(super) fn note(&mut self, avatar: &str, known: Known) {
        self.known.retain(|k| k.0 != avatar);
        self.known.push((avatar.into(), known));
        if self.known.len() > 2 * MOST {
            self.known.remove(0);
        }
        self.used = Some(Instant::now());
    }

    /// Another copy of this one is to stand there.
    pub fn forget(&mut self, avatar: &str) {
        self.known.retain(|k| k.0 != avatar);
        self.bodies.retain(|b| b.of != avatar);
    }

    pub(super) fn known(&self, avatar: &str) -> Option<&Known> {
        self.known.iter().find(|k| k.0 == avatar).map(|k| &k.1)
    }

    /// Those that left the page.
    pub fn hang(&mut self, bodies: Vec<Body>) {
        for b in bodies {
            if self.known(&b.of).is_some() {
                self.off = b.of.clone();
                self.put(b);
            }
        }
    }

    fn put(&mut self, body: Body) {
        self.bodies.retain(|b| b.of != body.of);
        self.bodies.push(body);
        while self.bodies.len() > 2 && (self.bodies.len() > MOST || self.bodies.iter().map(Body::bytes).sum::<u64>() > BYTES) {
            let k = usize::from(self.bodies[0].of == self.off);
            self.bodies.remove(k);
        }
    }

    /// This one is to stand there now.
    pub(super) fn take(&mut self, avatar: &str) -> Option<(Known, Body)> {
        let k = self.bodies.iter().position(|b| b.of == avatar)?;
        let known = self.known(avatar)?.clone();
        self.used = Some(Instant::now());
        Some((known, self.bodies.remove(k)))
    }

    /// The pointer rests on this one, once a frame: `work` gives what reads it and puts it on the graphics card, on a thread of its own.
    pub(super) fn wants<W: FnOnce(&Arc<AtomicBool>) -> Option<(Known, Body)> + Send + 'static>(&mut self, avatar: &str, work: impl FnOnce() -> Option<W>) {
        if self.pointed == avatar || self.is_coming(avatar) || self.bodies.iter().any(|b| b.of == avatar) {
            return;
        }
        // (The one before it is told to stop.)
        self.coming = None;
        let Some(work) = work() else { return };
        (self.pointed, self.used) = (avatar.into(), Some(Instant::now()));
        let ((tx, answer), stop) = (channel(), Arc::new(AtomicBool::new(false)));
        let told = stop.clone();
        let started = orbiters_core::threads::start("home-character-at-hand", move || {
            let _ = tx.send(work(&told));
        });
        self.coming = started.then(|| Coming { avatar: avatar.into(), answer, _stop: Stop(stop) });
    }

    /// What came of it, once a frame.
    pub(super) fn take_in(&mut self) {
        let Some(c) = &self.coming else { return };
        let came = match c.answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(came) => came,
            Err(TryRecvError::Disconnected) => None,
        };
        let Some(Coming { avatar, .. }) = self.coming.take() else { return };
        if let Some((known, body)) = came {
            self.note(&avatar, known);
            self.put(body);
        }
    }

    /// The pointer rests on none.
    pub fn wants_none(&mut self) {
        self.pointed.clear();
    }

    /// This one is on its way here.
    pub fn is_coming(&self, avatar: &str) -> bool {
        self.coming.as_ref().is_some_and(|c| c.avatar == avatar)
    }

    /// How long until all of it goes; none: nothing is here.
    pub fn left(&self) -> Option<Duration> {
        let has = !self.bodies.is_empty() || !self.known.is_empty();
        has.then(|| FOR.saturating_sub(self.used.map_or(Duration::ZERO, |u| u.elapsed())))
    }

    /// Says whether anything of the graphics card went with it.
    pub fn clear(&mut self) -> bool {
        let had = !self.bodies.is_empty();
        *self = Self { pointed: std::mem::take(&mut self.pointed), ..Self::default() };
        had
    }

    #[cfg(test)]
    pub fn has(&self) -> Vec<&str> {
        self.bodies.iter().map(|b| b.of.as_str()).collect()
    }
    #[cfg(test)]
    pub fn ages(&mut self) {
        self.used = Instant::now().checked_sub(FOR);
    }
}
