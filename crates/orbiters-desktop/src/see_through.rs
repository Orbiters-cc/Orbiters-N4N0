//! What lets the window show the desktop behind it (Settings, Appearance; batch 1260), one function per system: [`system::apply`] is told
//! whether it is on and how strong a blur is asked for, and answers what that system can really do, which is what the settings
//! offer. The blur is the system's own work: it costs this app no drawing, and nothing while the window is hidden.
//!
//! A window is made see-through or not when it is made (`window.rs`). Turned on in an opaque one, the window opens again by itself on
//! its page ([`Reopening`]); turned off, it stays as it is and is painted over whole.

use orbiters_core::appearance::{AppearanceSettings, Background, WindowTheme};
use orbiters_core::settings::Settings;
use orbiters_core::locks::Locked as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// What a system can do for a window that shows what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Can {
    pub see_through: bool,
    /// The amounts of blur there are, 0 to 100, in order; empty, any.
    pub steps: &'static [u8],
}

impl Can {
    /// The amount nearest to `asked` that there is.
    pub fn nearest(&self, asked: u8) -> u8 {
        let asked = asked.min(100);
        self.steps.iter().copied().min_by_key(|s| s.abs_diff(asked)).unwrap_or(asked)
    }
}

static FOUND: Mutex<Option<Can>> = Mutex::new(None);
/// This window was made see-through (or asked to be, which is not asked twice).
static MADE: AtomicBool = AtomicBool::new(false);

/// What this system can do, as it last answered.
pub fn can() -> Can {
    FOUND.locked().unwrap_or(system::EXPECTED)
}

/// The argument the service gives a window that is to be see-through.
pub const ARGUMENT: &str = "--see-through";

/// Whether the settings have the window show what is behind it: Retro and Optimized rendering have grounds of their own.
pub fn wanted(settings: &Settings) -> bool {
    settings.appearance.background == Background::SeeThrough && settings.appearance.theme() != WindowTheme::Retro && !settings.orbit.rendering.is_optimized()
}

/// The window being made is see-through.
pub fn made() {
    MADE.store(true, Ordering::Relaxed);
    orbiters_ui::see_through::made();
}

pub fn is_made() -> bool {
    MADE.load(Ordering::Relaxed)
}

/// What lies between the desktop and the pages of `a`.
pub fn ground(a: &AppearanceSettings) -> orbiters_ui::see_through::Ground {
    orbiters_ui::see_through::Ground::of(&orbiters_ui::look::Tokens::of(&crate::appearance::look(a)), f32::from(a.see_through.darkness.min(100)) / 100.0)
}

/// What the service tells a window of it beside [`ARGUMENT`], for the moment before the window knows the settings: how strong the blur is, and
/// how much of its ground covers the desktop (of 255).
pub fn word(settings: &Settings) -> String {
    format!("{},{}", settings.appearance.see_through.blur.min(100), (ground(&settings.appearance).opacity * 255.0).round() as u8)
}

/// That, as the window reads it.
pub fn from_args(args: &[String]) -> Option<(u8, u8)> {
    let at = args.iter().position(|a| a == ARGUMENT)?;
    let (blur, opacity) = args.get(at + 1)?.split_once(',')?;
    Some((blur.parse().ok()?, opacity.parse().ok()?))
}

/// The window, not shown yet and with no GPU, will show on the desktop with its ground `color` over it, as told ([`from_args`]).
#[cfg(windows)]
pub fn begin(hwnd: isize, color: egui::Color32, (blur, opacity): (u8, u8), scale: f32) {
    system::begin(hwnd, blur, scale, [color.r(), color.g(), color.b(), opacity]);
}

/// The window's first frame is on the screen.
#[cfg(windows)]
pub fn first_drawn() {
    system::drawn();
}

/// Keeps the system's side in step with the settings; asked each frame, it speaks to the system only of what changed (the density of the
/// screen the window is on is some of it).
#[derive(Default)]
pub struct Follow {
    last: Option<(bool, u8, u32)>,
}

impl Follow {
    pub fn follow(&mut self, settings: &Settings, frame: &eframe::Frame) {
        let on = is_made() && wanted(settings);
        let blur = can().nearest(settings.appearance.see_through.blur);
        let density = frame.winit_window().map_or(0, |w| (w.scale_factor() * 100.0) as u32);
        if self.last != Some((on, blur, density)) {
            self.last = Some((on, blur, density));
            *FOUND.locked() = Some(system::apply(on, blur, frame));
        }
    }
}

/// How long the line that says the window opens again is there before it does.
pub const SAID_FOR: f64 = 1.6;

/// An opaque window that is to be see-through: when it was first seen to be.
#[derive(Default)]
pub struct Reopening {
    since: Option<f64>,
}

impl Reopening {
    /// Whether the window opens again now, or in how many seconds it is to be asked again. `busy`: work that closing it would cut short; the
    /// wait begins again after it, in which a video's full screen is given back and the window is again as the person had it.
    pub fn step(&mut self, now: f64, wanted: bool, can: Can, made: bool, busy: bool) -> (bool, Option<f64>) {
        if !wanted || made || !can.see_through {
            self.since = None;
            return (false, None);
        }
        if busy {
            self.since = Some(now);
        }
        let left = *self.since.get_or_insert(now) + SAID_FOR - now;
        if left <= 0.0 { (true, None) } else { (false, Some(left)) }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::Can;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    use std::ffi::c_void;

    pub const EXPECTED: Can = Can { see_through: true, steps: &[] };

    /// The strongest blur, as the window server's radius: beyond it nothing more is lost of what is behind.
    const MOST: f32 = 64.0;

    type Connection = unsafe extern "C" fn() -> *mut c_void;
    type SetRadius = unsafe extern "C" fn(*mut c_void, isize, i64) -> i32;

    /// The window server's own blur, by its radius: what winit's `set_blur` and Apple's Terminal use. It is no public interface, so it is
    /// looked for when it is needed, and where a macOS no longer has it the public material takes its place.
    fn window_server() -> Option<(Connection, SetRadius)> {
        // SAFETY: names looked up in what is loaded; both have had these signatures since Mac OS X 10.5 (winit declares them so).
        unsafe {
            let connection = libc::dlsym(libc::RTLD_DEFAULT, c"CGSMainConnectionID".as_ptr());
            let radius = libc::dlsym(libc::RTLD_DEFAULT, c"CGSSetWindowBackgroundBlurRadius".as_ptr());
            if connection.is_null() || radius.is_null() {
                return None;
            }
            Some((std::mem::transmute::<*mut c_void, Connection>(connection), std::mem::transmute::<*mut c_void, SetRadius>(radius)))
        }
    }

    pub fn apply(on: bool, blur: u8, frame: &eframe::Frame) -> Can {
        let Ok(RawWindowHandle::AppKit(handle)) = frame.window_handle().map(|handle| handle.as_raw()) else { return EXPECTED };
        // SAFETY: eframe's view, alive while its frame is, on the main thread where frames are drawn.
        let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        let Some(window) = view.window() else { return EXPECTED };
        if super::is_made() {
            corner(&window);
        }
        let share = if on { f32::from(blur) / 100.0 } else { 0.0 };
        if let Some((connection, set_radius)) = window_server() {
            // SAFETY: the window's own number, which the server knows; a refusal is a code.
            let refused = unsafe { set_radius(connection(), window.windowNumber() as isize, (share * MOST).round() as i64) };
            if refused == 0 {
                return EXPECTED;
            }
            log_warn!("macOS refused the window's blur ({refused}): its public material is used", refused = refused);
        }
        material(view, share);
        EXPECTED
    }

    /// The window's edge and shadow follow the corner macOS gives every window, to which it cuts the contents too. Where the background is
    /// wholly clear, as winit leaves a see-through window's, macOS makes them after a coarse, tighter corner instead: a jagged edge outside
    /// of the contents, the desktop between the two. A trace of white, which nobody sees, is a background, and keeps macOS' own corner at
    /// every size (seen on macOS 27).
    fn corner(window: &objc2_app_kit::NSWindow) {
        window.setBackgroundColor(Some(&objc2_app_kit::NSColor::colorWithWhite_alpha(1.0, 0.001)));
        window.invalidateShadow();
    }

    /// AppKit's material behind the window's view, as strong as `share`: it has no radius, so the amount is how much of it covers the
    /// sharp desktop.
    fn material(view: &NSView, share: f32) {
        const NAME: &str = "orbiters-see-through"; // i18n: not shown (a view's name)
        // SAFETY: AppKit's own classes and messages, on the main thread; the view is kept by the one it is put in.
        unsafe {
            let Some(parent) = view.superview() else { return };
            let name = objc2_foundation::NSString::from_str(NAME);
            let known: Option<Retained<NSView>> = parent.subviews().iter().find(|v| {
                let id: Option<Retained<objc2_foundation::NSString>> = msg_send![&**v, identifier];
                id.is_some_and(|id| id.isEqualToString(&name))
            });
            let effect = match known {
                Some(v) => v,
                None if share <= 0.0 => return,
                None => {
                    let made: *mut AnyObject = msg_send![objc2::class!(NSVisualEffectView), alloc];
                    let made: Option<Retained<NSView>> = Retained::from_raw(msg_send![made, initWithFrame: view.frame()]);
                    let Some(made) = made else { return };
                    // Behind the window, always as in an active one, as large as the window, dark as the app is.
                    let (behind, active, under_window, both): (isize, isize, isize, usize) = (0, 1, 21, 2 | 16);
                    let _: () = msg_send![&*made, setBlendingMode: behind];
                    let _: () = msg_send![&*made, setState: active];
                    let _: () = msg_send![&*made, setMaterial: under_window];
                    let _: () = msg_send![&*made, setAutoresizingMask: both];
                    let _: () = msg_send![&*made, setIdentifier: &*name];
                    let below: isize = -1;
                    let _: () = msg_send![&*parent, addSubview: &*made, positioned: below, relativeTo: view];
                    made
                }
            };
            effect.setHidden(share <= 0.0);
            effect.setAlphaValue(f64::from(share));
        }
    }
}

#[cfg(windows)]
mod behind;

#[cfg(windows)]
mod system {
    use super::behind::Behind;
    use super::Can;
    use orbiters_core::locks::Locked as _;
    use std::sync::Mutex;

    pub const EXPECTED: Can = Can { see_through: true, steps: &[] };
    /// Without the blur the desktop is seen as it is.
    const SHARP: Can = Can { see_through: true, steps: &[0] };

    /// The strongest blur, a gaussian's sigma in points: beyond it nothing more is lost of what is behind.
    const MOST: f32 = 48.0;

    /// What is behind this process' window, once it was asked for; `None` in it where Windows gives none.
    static BEHIND: Mutex<Option<Option<Behind>>> = Mutex::new(None);

    fn sigma(blur: u8, scale: f32) -> f32 {
        f32::from(blur.min(100)) / 100.0 * MOST * scale
    }

    fn start(hwnd: isize, on: bool, blur: f32, tint: Option<[u8; 4]>) -> Option<Behind> {
        Behind::start(hwnd, on, blur, tint).inspect_err(|e| log_warn!("Windows does not blur what is behind the window: {e}", e = e)).ok()
    }

    /// Before the window first shows: what is behind it, under its ground's colour `tint` until it draws ([`super::first_drawn`]).
    pub fn begin(hwnd: isize, blur: u8, scale: f32, tint: [u8; 4]) {
        *BEHIND.locked() = Some(start(hwnd, true, sigma(blur, scale), Some(tint)));
    }

    pub fn drawn() {
        if let Some(Some(behind)) = &*BEHIND.locked() {
            behind.drawn();
        }
    }

    pub fn apply(on: bool, blur: u8, frame: &eframe::Frame) -> Can {
        use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
        let mut behind = BEHIND.locked();
        if behind.is_none() && !on {
            return EXPECTED;
        }
        let Ok(RawWindowHandle::Win32(handle)) = frame.window_handle().map(|handle| handle.as_raw()) else { return EXPECTED };
        let blur = sigma(blur, frame.winit_window().map_or(1.0, |w| w.scale_factor() as f32));
        match behind.get_or_insert_with(|| start(handle.hwnd.get(), on, blur, None)) {
            Some(behind) => {
                behind.look(on, blur);
                EXPECTED
            }
            None => SHARP,
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    use super::Can;

    pub const EXPECTED: Can = Can { see_through: true, steps: &[0] };

    /// KDE's desktop blurs behind a window that asks for it, by an amount that is its own setting; no other says it does.
    fn blurs() -> bool {
        std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|names| names.split(':').any(|n| n.eq_ignore_ascii_case("KDE")))
    }

    pub fn apply(on: bool, blur: u8, frame: &eframe::Frame) -> Can {
        if let Some(window) = frame.winit_window().filter(|_| blurs()) {
            window.set_blur(on && blur >= 50);
            return Can { see_through: true, steps: &[0, 100] };
        }
        EXPECTED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_service_tells_the_window_is_what_it_reads() {
        let mut settings = Settings::default();
        settings.appearance.see_through.blur = 35;
        let args = |w: &str| ["--window", ARGUMENT, w, "--no-focus"].map(String::from).to_vec();
        let (blur, opacity) = from_args(&args(&word(&settings))).expect("read");
        assert_eq!((blur, opacity), (35, (ground(&settings.appearance).opacity * 255.0).round() as u8));
        assert_eq!((from_args(&args("--sandbox")), from_args(&["--window".into()])), (None, None), "an older service says less");
    }
    use orbiters_ui::look::{self, Tokens};

    /// Words are read whatever lies behind the window: every palette, over a white desktop and over a black one.
    #[test]
    fn words_are_read_over_any_desktop() {
        for tint in crate::appearance::TINTS {
            for darkness in [0, 40, 100] {
                let mut a = AppearanceSettings { tint, background: Background::SeeThrough, ..Default::default() };
                a.see_through.darkness = darkness;
                let ground = ground(&a);
                let tokens = Tokens::of(&crate::appearance::look(&a)).over(ground.brightest());
                for desktop in [egui::Color32::WHITE, egui::Color32::BLACK, egui::Color32::from_rgb(255, 60, 60)] {
                    for word in [tokens.fg, tokens.fg_2, tokens.fg_3, tokens.accent, ground.words(tokens.fg_4), ground.words(orbiters_ui::theme::WARN)] {
                        let c = look::contrast(word, ground.over(desktop));
                        assert!(c >= look::AA - 0.02, "{tint:?}, {darkness} % darker, over {desktop:?}: {c}");
                    }
                }
                assert!(darkness == 100 || ground.opacity < 0.95, "{tint:?}: the desktop is seen, {}", ground.opacity);
            }
        }
    }

    /// The window opens again once, after its line was read, never while that would cut work short, and never without end.
    #[test]
    fn a_window_opens_again_once_and_waits_for_its_work() {
        let any = Can { see_through: true, steps: &[] };
        let mut r = Reopening::default();
        assert_eq!(r.step(0.0, true, any, false, false), (false, Some(SAID_FOR)));
        assert!(!r.step(SAID_FOR, true, any, false, true).0, "busy");
        assert!(!r.step(SAID_FOR + 0.1, true, any, false, false).0, "the frame its work ends the window may still be a video's full screen");
        assert_eq!(r.step(20.0, true, any, false, false), (true, None));
        assert_eq!(r.step(20.0, true, any, true, false), (false, None), "made so already");
        assert_eq!(r.step(20.0, true, Can { see_through: false, ..any }, false, false), (false, None), "a system that cannot");
        assert_eq!((Can { see_through: true, steps: &[0, 100] }.nearest(60), any.nearest(60)), (100, 60));
    }
}
