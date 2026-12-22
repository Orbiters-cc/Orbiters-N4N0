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
    use std::sync::atomic::AtomicU32;
    use std::sync::Mutex;

    /// Every frame is told once, soon after it was drawn, only while wanted, and the thread ends.
    #[test]
    fn each_frame_is_told_once_while_the_menu_shows() {
        let shared = Arc::new(Shared::default());
        shared.wanted.store(true, Ordering::Release);
        let (frame, told) = (Arc::new(AtomicU32::new(7)), Arc::new(Mutex::new(Vec::new())));
        let thread = std::thread::spawn({
            let (shared, frame, told) = (shared.clone(), frame.clone(), told.clone());
            move || run(&shared, || Some(frame.load(Ordering::Acquire)), move |i| told.lock().unwrap().push(i))
        });
        let until = |n: usize| {
            let end = Instant::now() + Duration::from_secs(20);
            while told.lock().unwrap().len() < n && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        std::thread::sleep(Duration::from_millis(50));
        for i in 8..=12 {
            frame.store(i, Ordering::Release);
            until(i as usize - 7);
        }
        assert_eq!(*told.lock().unwrap(), vec![8, 9, 10, 11, 12]);
        shared.wanted.store(false, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        frame.store(20, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(told.lock().unwrap().len(), 5, "nothing while the menu is closed");
        shared.end.store(true, Ordering::Release);
        thread.thread().unpark();
        thread.join().unwrap();
    }
}
