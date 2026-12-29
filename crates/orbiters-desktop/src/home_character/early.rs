//! The avatars worn lately are read before one of them is put on again: what is kept of each then only has to be opened. One after
//! the other with little of the computer, once the one worn stands on Home; never beside a game, on a battery, or while the one worn
//! is read. Nothing of them stays in memory.
use super::{character, stamp, Reader, Stamp, Stop, READS_FOR};
use orbiters_core::locks::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// After the one worn came, and from one time to the next.
const AFTER: Duration = Duration::from_secs(8);
const AGAIN: Duration = Duration::from_secs(600);
/// So many of them, the last ones first.
const MOST: usize = 6;

/// Those that could not be read or kept, as they were then: not tried again until they are saved.
type Vain = Arc<Mutex<HashMap<String, Stamp>>>;

#[derive(Default)]
pub struct Early {
    worn: String,
    due: Option<Instant>,
    going: Option<(Arc<AtomicBool>, Stop)>,
    vain: Vain,
}

impl Early {
    /// The one under way ends, and is taken up again a while after the one worn stands there.
    pub fn stop(&mut self) {
        if self.going.take().is_some_and(|(over, _)| !over.load(Ordering::Relaxed)) {
            self.due = None;
        }
    }

    /// Once a frame while `worn` stands on Home. `work` reads the others until it is told to stop.
    pub fn turn<W: FnOnce(&Vain, Arc<AtomicBool>) + Send + 'static>(&mut self, worn: &str, sparing: bool, now: Instant, work: impl FnOnce() -> W) {
        if self.worn != worn || sparing {
            self.stop();
            (self.worn, self.due) = (worn.into(), None);
        }
        let due = *self.due.get_or_insert(now + AFTER);
        if sparing || now < due || self.going.as_ref().is_some_and(|(over, _)| !over.load(Ordering::Relaxed)) {
            return;
        }
        self.due = Some(now + AGAIN);
        let (over, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (done, told, vain, work) = (over.clone(), stop.clone(), self.vain.clone(), work());
        let started = orbiters_core::threads::start("home-character-early", move || {
            work(&vain, told);
            done.store(true, Ordering::Relaxed);
        });
        self.going = started.then(|| (over, Stop(stop)));
    }
}

/// Reads those worn lately by `user`, but for `worn`, which is there.
pub fn work(reader: Reader, user: Option<String>, worn: String) -> impl FnOnce(&Vain, Arc<AtomicBool>) + Send + 'static {
    move |vain, stop| {
        let began = Instant::now();
        let mut lately = orbiters_core::avatar_history::worn_by(user.as_deref());
        lately.retain(|a| !a.gone && a.at > 0 && a.id != worn);
        lately.sort_by_key(|a| std::cmp::Reverse(a.at));
        let read = lately.iter().take(MOST).filter(|a| one(&reader, &a.id, user.as_deref(), vain, &stop)).count();
        if read > 0 {
            log_info!("home character: {count} avatars worn lately were made ready in {ms} ms", count = read, ms = began.elapsed().as_millis()); // i18n: not shown (the log)
        }
    }
}

/// Says whether it had to be read.
fn one(reader: &Reader, avatar: &str, user: Option<&str>, vain: &Vain, stop: &Arc<AtomicBool>) -> bool {
    if stop.load(Ordering::Relaxed) {
        return false;
    }
    let Some(source) = reader.copies.of(avatar).or_else(|| (reader.find)(avatar)) else { return false };
    let saved = stamp(&source.scene_or_prefab);
    if vain.locked().get(avatar) == Some(&saved) {
        return false;
    }
    let limits = character::Limits { cancel: Some(stop.clone()), ..character::Limits::new(READS_FOR) };
    let read = character::prepare(&source, &reader.wearing(avatar, user, &reader.choices.of(avatar).unwrap_or_default()), &limits);
    if stop.load(Ordering::Relaxed) {
        return false;
    }
    if !matches!(read, Ok(false)) {
        // (Read once for what it is now, whatever came of it.)
        vain.locked().insert(avatar.into(), saved);
    }
    matches!(read, Ok(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn they_are_read_once_the_one_worn_stands_there_and_never_beside_anything() {
        let (mut e, runs) = (Early::default(), Arc::new(AtomicUsize::new(0)));
        let start = Instant::now();
        // Each goes on until it is told to stop, or at once.
        let mut turn = |e: &mut Early, worn: &str, sparing: bool, at: Duration, waits: bool| {
            let runs = runs.clone();
            e.turn(worn, sparing, start + at, || {
                move |_: &Vain, stop: Arc<AtomicBool>| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    while waits && !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
            });
        };
        let ran = |n: usize| super::super::own::tests::until(|| runs.load(Ordering::SeqCst) == n);
        turn(&mut e, "a", false, Duration::ZERO, true);
        assert!(e.going.is_none());
        turn(&mut e, "a", false, AFTER, true);
        assert!(ran(1));
        // One at a time.
        turn(&mut e, "a", false, AFTER + AGAIN * 2, true);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        // A game, or the one worn is read: it ends, and begins anew a while later.
        let over = e.going.as_ref().unwrap().0.clone();
        e.stop();
        assert!(super::super::own::tests::until(|| over.load(Ordering::Relaxed)));
        turn(&mut e, "a", false, AGAIN * 3, false);
        assert!(e.going.is_none());
        turn(&mut e, "a", false, AGAIN * 3 + AFTER, false);
        assert!(ran(2));
        let over = e.going.as_ref().unwrap().0.clone();
        assert!(super::super::own::tests::until(|| over.load(Ordering::Relaxed)));
        // Not again for a while, never on a battery, and another worn begins anew.
        turn(&mut e, "a", false, AGAIN * 3 + AFTER * 2, false);
        turn(&mut e, "a", true, AGAIN * 9, false);
        turn(&mut e, "b", false, AGAIN * 9, false);
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        turn(&mut e, "b", false, AGAIN * 9 + AFTER, false);
        assert!(ran(3));
    }
}
