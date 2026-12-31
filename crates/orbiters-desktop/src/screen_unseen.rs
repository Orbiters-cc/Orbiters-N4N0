//! Whether nobody can see this computer's screen: it is locked, or off. What only moves to be looked at rests then (the avatar on Home).
//! Where the system does not say, it is seen.

use std::sync::atomic::{AtomicBool, Ordering};

static UNSEEN: AtomicBool = AtomicBool::new(false);

/// Asked by a window as it draws; the first frame that finds it seen again is asked for here.
pub(crate) fn now(ctx: &egui::Context) -> bool {
    look(ctx);
    UNSEEN.load(Ordering::Acquire)
}

/// macOS is asked once a second while there are frames, and by a thread of its own from when it is unseen until it is not.
#[cfg(target_os = "macos")]
fn look(ctx: &egui::Context) {
    use std::time::{Duration, Instant};
    static ASKED: parking_lot::Mutex<Option<Instant>> = parking_lot::Mutex::new(None);
    let mut asked = ASKED.lock();
    if UNSEEN.load(Ordering::Acquire) || asked.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
        return;
    }
    *asked = Some(Instant::now());
    if !dark() {
        return;
    }
    UNSEEN.store(true, Ordering::Release);
    let ctx = ctx.clone();
    let watch = move || {
        while dark() {
            std::thread::sleep(Duration::from_millis(250));
        }
        UNSEEN.store(false, Ordering::Release);
        orbiters_ui::anim::wake(&ctx);
    };
    if std::thread::Builder::new().name("screen-unseen".into()).spawn(watch).is_err() {
        UNSEEN.store(false, Ordering::Release);
    }
}

/// One that is awake may be looked at, whichever it is; with none known, somebody may look too.
#[cfg(target_os = "macos")]
fn all_asleep(displays: impl Iterator<Item = bool>) -> bool {
    let mut displays = displays.peekable();
    displays.peek().is_some() && displays.all(|asleep| asleep)
}

#[cfg(target_os = "macos")]
fn dark() -> bool {
    use objc2_core_foundation::CFString;
    use std::ffi::c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGGetOnlineDisplayList(most: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayIsAsleep(display: u32) -> u32;
        fn CGSessionCopyCurrentDictionary() -> *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDictionaryGetValue(dictionary: *const c_void, key: *const c_void) -> *const c_void;
        fn CFBooleanGetValue(boolean: *const c_void) -> u8;
        fn CFRelease(object: *const c_void);
    }
    // SAFETY: plain questions; the dictionary is ours to release, and what it holds is read before that.
    unsafe {
        // (The online ones: macOS leaves those asleep out of its active ones.)
        let (mut displays, mut count) = ([0; 32], 0);
        let listed = CGGetOnlineDisplayList(32, displays.as_mut_ptr(), &mut count) == 0;
        if listed && all_asleep(displays.iter().take(count as usize).map(|d| CGDisplayIsAsleep(*d) != 0)) {
            return true;
        }
        let session = CGSessionCopyCurrentDictionary();
        if session.is_null() {
            return false;
        }
        // (There only while it is locked.)
        let key = CFString::from_str("CGSSessionScreenIsLocked"); // i18n: not shown (macOS's name for it)
        let locked = CFDictionaryGetValue(session, (&raw const *key).cast());
        let locked = !locked.is_null() && CFBooleanGetValue(locked) != 0;
        CFRelease(session);
        locked
    }
}

/// Windows says so by itself, to a thread started once. Whoever uses the window sees it, whatever was said until then.
#[cfg(windows)]
fn look(ctx: &egui::Context) {
    use orbiters_core::app_log::OrLog as _;
    use egui::Event;
    let used = |i: &egui::InputState| {
        let does = |e: &Event| matches!(e, Event::PointerButton { .. } | Event::Key { pressed: true, .. } | Event::MouseWheel { .. } | Event::Text(_) | Event::WindowFocused(true));
        i.pointer.delta() != egui::Vec2::ZERO || i.events.iter().any(does)
    };
    if UNSEEN.load(Ordering::Acquire) && ctx.input(used) {
        orbiters_buddy::windows::unseen::used();
        UNSEEN.store(false, Ordering::Release);
    }
    static WATCHED: std::sync::Once = std::sync::Once::new();
    WATCHED.call_once(|| {
        let ctx = ctx.clone();
        let told = move |unseen: bool| {
            UNSEEN.store(unseen, Ordering::Release);
            if !unseen {
                orbiters_ui::anim::wake(&ctx);
            }
        };
        std::thread::Builder::new().name("screen-unseen".into()).spawn(|| orbiters_buddy::windows::unseen::watch(told)).or_log("a thread could not be started");
    });
}

#[cfg(not(any(windows, target_os = "macos")))]
fn look(_: &egui::Context) {}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::all_asleep;

    #[test]
    fn one_display_awake_is_a_screen_that_is_seen() {
        assert!(all_asleep([true, true].into_iter()));
        assert!(!all_asleep([true, false].into_iter()), "the main one sleeps, the other is looked at");
        assert!(!all_asleep([].into_iter()), "none known");
    }
}
