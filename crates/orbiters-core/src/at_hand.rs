//! What is at hand in a moment, or done without (batch 1323). The window reads small files of its own before its first picture (where it was,
//! which graphics cards there are, what a page showed last), each of them only a help. An antivirus that looked at one of them, or a disk that
//! did not answer, held the window for as long as it took: 60 s and three windows, and then the person was told that none could open.
//!
//! [`within`] does such a thing on one thread kept for it and waits for it [`WITHIN`]. One that is not over by then goes on there by itself,
//! and until it is over nothing else is asked of that disk: each caller has its answer, nothing, at once.

use crate::locks::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// A small file is read in a millisecond; a disk that turns and is busy takes some tens.
const WITHIN: Duration = Duration::from_millis(500);

type Job = Box<dyn FnOnce() + Send>;

/// One disk, and the thread that asks it.
struct Hand {
    jobs: OnceLock<Option<Mutex<Sender<Job>>>>,
    /// The jobs given, those that are over, and the last that was not waited for any longer.
    given: AtomicU64,
    over: AtomicU64,
    left: AtomicU64,
}

static HAND: Hand = Hand::new();

/// What `job` comes to, if it is over in a moment.
pub fn within<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    HAND.within(WITHIN, job)
}

/// The file `path`, if it is there and read in a moment.
pub fn read(path: std::path::PathBuf) -> Option<Vec<u8>> {
    within(move || std::fs::read(path).ok()).flatten()
}

impl Hand {
    const fn new() -> Self {
        Self { jobs: OnceLock::new(), given: AtomicU64::new(0), over: AtomicU64::new(0), left: AtomicU64::new(0) }
    }

    fn within<T: Send + 'static>(&'static self, limit: Duration, job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let jobs = self.jobs.get_or_init(|| {
            let (tx, rx) = channel::<Job>();
            std::thread::Builder::new().name("at-hand".into()).spawn(move || rx.into_iter().for_each(|job| job())).ok().map(|_| Mutex::new(tx))
        });
        let (tx, rx) = channel();
        let id = {
            // (in the order of their numbers)
            let jobs = jobs.as_ref()?.locked();
            if self.left.load(Ordering::Acquire) > self.over.load(Ordering::Acquire) {
                return None;
            }
            let id = self.given.fetch_add(1, Ordering::AcqRel) + 1;
            let job = move || {
                let _ = tx.send(job());
                self.over.store(id, Ordering::Release);
            };
            jobs.send(Box::new(job)).ok()?;
            id
        };
        let done = rx.recv_timeout(limit).ok();
        if done.is_none() {
            self.left.fetch_max(id, Ordering::AcqRel);
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn what_is_held_is_done_without_and_the_next_ones_do_not_wait_for_it() {
        static ONE: Hand = Hand::new();
        let short = Duration::from_millis(200);
        assert_eq!(ONE.within(Duration::from_secs(10), || 7), Some(7));
        let (free, held) = channel::<()>();
        let begun = Instant::now();
        assert_eq!(ONE.within(short, move || held.recv().is_ok()), None);
        assert!(begun.elapsed() >= short);
        let begun = Instant::now();
        for _ in 0..50 {
            assert_eq!(ONE.within(short, || 8), None, "asked of the same disk");
        }
        assert!(begun.elapsed() < short, "50 more files cost nothing: {:?}", begun.elapsed());
        free.send(()).unwrap();
        let begun = Instant::now();
        while ONE.within(short, || 9) != Some(9) {
            assert!(begun.elapsed() < Duration::from_secs(10), "it is over, and asked again");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
