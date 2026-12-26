//! VRChat's frames told to the service one by one, while N4N0's menu shows on the avatar: the avatar's screen is written a
//! step at a time, and each step has to stay until VRChat's animator read it, once a frame
//! (`orbiters_n4n0_core::menu::screen::LocalPace`). SteamVR keeps one record per frame VRChat handed it, whatever the
//! number of times it shows it, so a new record is a frame drawn.
//!
//! A thread of its own: the overlay's turn may be longer than a frame. It sleeps while the menu is closed.

use orbiters_openvr::compositor::MirrorSource;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Between two looks for the next frame, once it may be near.
const LOOK: Duration = Duration::from_millis(2);
/// The first look after a frame comes after this part of the last interval, and no later than `LONGEST_REST`.
const REST: f32 = 0.6;
const LONGEST_REST: Duration = Duration::from_millis(25);

#[derive(Default)]
struct Shared {
    wanted: AtomicBool,
    end: AtomicBool,
}

#[derive(Default)]
pub struct FrameNews {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl FrameNews {
    /// `wanted`: the menu shows on the avatar and VRChat has the scene. `source` is asked once, for the thread; the
    /// SteamVR client it came from outlives `self`. `tell` gets each new frame's number.
    pub fn set(&mut self, wanted: bool, source: impl FnOnce() -> Option<MirrorSource>, tell: impl FnOnce() -> Box<dyn Fn(u32) + Send>) {
        if self.shared.wanted.swap(wanted, Ordering::AcqRel) == wanted || !wanted {
            return;
        }
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
            return;
        }
        let Some(source) = source() else {
            // Asked again at the next turn.
            self.shared.wanted.store(false, Ordering::Release);
            return;
        };
        let (shared, tell) = (self.shared.clone(), tell());
        self.thread = std::thread::Builder::new().name("vrchat-frames".into()).spawn(move || run(&shared, || source.frame_index(), tell)).ok();
    }
}

impl Drop for FrameNews {
    fn drop(&mut self) {
        self.shared.end.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn run(shared: &Shared, index: impl Fn() -> Option<u32>, tell: impl Fn(u32)) {
    #[cfg(windows)]
    let timer = super::orbit::pacing::HighResTimer::new();
    let sleep = |d: Duration| {
        #[cfg(windows)]
        timer.sleep(d, true);
        #[cfg(not(windows))]
        std::thread::sleep(d);
    };
    let mut last: Option<(u32, Instant)> = None;
    while !shared.end.load(Ordering::Acquire) {
        if !shared.wanted.load(Ordering::Acquire) {
            last = None;
            std::thread::park();
            continue;
        }
        let rest = match (index(), last) {
            // The first one read may be long drawn: it only starts the count.
            (Some(now), None) => {
                last = Some((now, Instant::now()));
                LOOK
            }
            (Some(now), Some((before, at))) if now != before => {
                tell(now);
                last = Some((now, Instant::now()));
                at.elapsed().mul_f32(REST).clamp(LOOK, LONGEST_REST)
            }
            _ => LOOK,
        };
        sleep(rest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Mutex};

    /// Every frame is told once, only while wanted, and the thread ends. The thread's readings are handed to it one by one, so nothing here depends on
    /// how soon it runs.
    #[test]
    fn each_frame_is_told_once_while_the_menu_shows() {
        const HANG: Duration = Duration::from_secs(60);
        let shared = Arc::new(Shared::default());
        shared.wanted.store(true, Ordering::Release);
        let told = Arc::new(Mutex::new(Vec::new()));
        let (asks, asked) = mpsc::channel::<()>();
        let (give, readings) = mpsc::channel::<u32>();
        let thread = std::thread::spawn({
            let (shared, told) = (shared.clone(), told.clone());
            let index = move || {
                let _ = asks.send(());
                readings.recv().ok()
            };
            move || run(&shared, index, move |i| told.lock().unwrap().push(i))
        });
        // The first one read only starts the count; each other one is told once, though read twice.
        for i in 7..=12 {
            for _ in 0..2 {
                asked.recv_timeout(HANG).expect("the thread looks for a frame");
                give.send(i).unwrap();
            }
        }
        // It asks again once done with the last one.
        asked.recv_timeout(HANG).expect("the thread looks for a frame");
        assert_eq!(*told.lock().unwrap(), vec![8, 9, 10, 11, 12]);
        shared.wanted.store(false, Ordering::Release);
        give.send(12).unwrap();
        assert!(asked.recv_timeout(LOOK * 10).is_err(), "no look while the menu is closed");
        shared.end.store(true, Ordering::Release);
        thread.thread().unpark();
        thread.join().unwrap();
    }
}
