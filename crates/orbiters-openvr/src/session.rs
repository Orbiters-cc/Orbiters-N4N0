//! The session with SteamVR, as the threads that call into it share it: it is there until the client disconnects, which waits for the calls being
//! made. They do not wait for one another (SteamVR's interfaces may be called from several threads at once), so that the thread that draws the avatar
//! worn is not held up by the one that reads the buttons. How long a thread's calls took it can ask ([`took`]), and who else was in SteamVR meanwhile.
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{RwLock, RwLockReadGuard, TryLockError};
use std::time::Instant;

/// What a call is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum For {
    Poses,
    Overlays,
    Buttons,
}

impl For {
    pub const ALL: [For; 3] = [For::Poses, For::Overlays, For::Buttons];

    pub fn name(self) -> &'static str {
        match self {
            For::Poses => "poses", // i18n: not shown (the log)
            For::Overlays => "overlays", // i18n: not shown (the log)
            For::Buttons => "buttons", // i18n: not shown (the log)
        }
    }
}

/// A call that takes longer than this is one that waited, seconds: who else was in SteamVR as it began is told.
const LONG: f64 = 0.001;

/// This thread's calls since it asked last, seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Took {
    pub calls: u32,
    /// In SteamVR, all together and the longest one.
    pub inside: f64,
    pub longest: f64,
    /// Until the session was free (it is, but for its end).
    pub waited: f64,
    /// The long ones, by what another thread was in SteamVR for as they began.
    pub beside: [f64; For::ALL.len()],
}

thread_local! {
    static TOOK: Cell<Took> = const { Cell::new(Took { calls: 0, inside: 0.0, longest: 0.0, waited: 0.0, beside: [0.0; For::ALL.len()] }) };
}

pub fn took() -> Took {
    TOOK.take()
}

pub(crate) struct Session {
    open: RwLock<bool>,
    /// How many threads are in SteamVR for what.
    inside: [AtomicU32; For::ALL.len()],
}

impl Session {
    pub fn new() -> Self {
        Self { open: RwLock::new(true), inside: Default::default() }
    }

    /// None once it is over.
    pub fn enter(&self, what: For) -> Option<Inside<'_>> {
        let mut waited = 0.0;
        let open = match self.open.try_read() {
            Ok(open) => open,
            Err(TryLockError::Poisoned(_)) => return None,
            Err(TryLockError::WouldBlock) => {
                let since = Instant::now();
                let open = self.open.read().ok()?;
                waited = since.elapsed().as_secs_f64();
                open
            }
        };
        if !*open {
            return None;
        }
        let beside = std::array::from_fn(|k| self.inside[k].load(Ordering::Relaxed) > 0);
        self.inside[what as usize].fetch_add(1, Ordering::Relaxed);
        Some(Inside { session: self, what, began: Instant::now(), waited, beside, _open: open })
    }

    /// It is over: nobody is in it when this returns, and nobody comes in again.
    pub fn end(&self) {
        *self.open.write().unwrap_or_else(|e| e.into_inner()) = false;
    }
}

/// A thread that is in SteamVR: the session stays while this is.
pub(crate) struct Inside<'a> {
    session: &'a Session,
    what: For,
    began: Instant,
    waited: f64,
    beside: [bool; For::ALL.len()],
    _open: RwLockReadGuard<'a, bool>,
}

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        self.session.inside[self.what as usize].fetch_sub(1, Ordering::Relaxed);
        let long = self.began.elapsed().as_secs_f64();
        // (A thread that ends has nobody to tell.)
        let _ = TOOK.try_with(|t| {
            let mut took = t.get();
            took.calls += 1;
            took.inside += long;
            took.longest = took.longest.max(long);
            took.waited += self.waited;
            if long > LONG {
                for (all, _) in took.beside.iter_mut().zip(self.beside).filter(|(_, was)| *was) {
                    *all += long;
                }
            }
            t.set(took);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    /// One that reads the buttons for long holds nobody up, and its end waits for it.
    #[test]
    fn nobody_waits_for_another_s_call_but_the_end() {
        let session = Session::new();
        std::thread::scope(|s| {
            let (inside, is) = channel();
            let (go, told) = channel::<()>();
            let session = &session;
            s.spawn(move || {
                let _held = session.enter(For::Buttons).unwrap();
                inside.send(()).unwrap();
                told.recv().unwrap();
            });
            is.recv().unwrap();
            took();
            // (Behind a lock of one at a time this never came back.)
            let held = session.enter(For::Poses).unwrap();
            std::thread::sleep(Duration::from_millis(3));
            drop(held);
            let t = took();
            assert!(t.calls == 1 && t.longest >= 0.002 && t.waited == 0.0, "{t:?}");
            assert!(t.beside[For::Buttons as usize] > 0.0 && t.beside[For::Overlays as usize] == 0.0, "{t:?}");
            assert_eq!(took(), Took::default());
            let end = s.spawn(|| session.end());
            std::thread::sleep(Duration::from_millis(20));
            assert!(!end.is_finished(), "it ended under a call");
            go.send(()).unwrap();
            end.join().unwrap();
            assert!(session.enter(For::Poses).is_none());
        });
    }
}
