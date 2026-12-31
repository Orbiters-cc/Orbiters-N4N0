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

#[cfg(target_os = "macos")]
fn dark() -> bool {
    use objc2_core_foundation::CFString;
    use std::ffi::c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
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
        if CGDisplayIsAsleep(CGMainDisplayID()) != 0 {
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

/// Windows says so by itself, to a thread started once.
#[cfg(windows)]
fn look(ctx: &egui::Context) {
    use orbiters_core::app_log::OrLog as _;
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
