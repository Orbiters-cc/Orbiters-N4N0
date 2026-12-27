//! The window's background on a sheet (Settings, Appearance: Enzo, 2026-12-08, "use the appearance settings and background used in the desktop window in the overlay").
//!
//! One still picture of it, as the window lays it behind its pages (the scene at its own opacity, the wash, the veil that keeps words at AA: [`crate::appearance::still`]),
//! made once for a look and a sheet's size in pixels, on a thread of its own and on a GPU device given back after it, then kept. A sheet paints it as one textured
//! shape, a texel a pixel: nothing of it is drawn again while nothing changes, and where a part of the sheet is painted again its rows are copied, never worked out
//! ([`orbiters_ui::software`], "a picture laid a texel a pixel"). It never moves on these menus: a pattern that moves would be a new picture of the whole sheet for
//! SteamVR at each step.
//!
//! **Where it lies.** Only on what is as large as a page: a sheet (its head and its page, one picture across both). What floats (the tiles beside the Quick Menu, the
//! ring's cells, the camera's buttons, pills and captions) has the look's surfaces and no picture: a tile shows a dozen dots of a wave, which reads as dirt, and nothing
//! floating has a frame to hold a picture (docs/overlay-design.md, "The background").
//!
//! With no background chosen, with the retro look, and until the picture is there (or where no GPU could make it), a sheet's ground is the page's ink.
// In tests a picture is given ([`with_picture`]), never made: what makes one is not built there.
#![cfg_attr(test, allow(dead_code))]

use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureId, TextureOptions};
use orbiters_core::appearance::{AppearanceSettings, Background};
use orbiters_core::locks::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A sheet in the Quick Menu's units ([`super::zones::Zone::SheetBack`]): what the picture covers, whatever its size in pixels.
pub const SHEET: egui::Vec2 = egui::vec2(704.0, 445.5);
/// How long a look, and a size asked for, stay the same before a picture is made for them (a colour being dragged in Settings, a window being sized).
const SETTLE: Duration = Duration::from_millis(400);
/// A size no sheet asked for this long is no longer waited for.
const ASKED_FOR: Duration = Duration::from_secs(2);
/// No picture is made for a sheet narrower than this many pixels (a part of a few pixels while a window is being sized).
const LEAST: u32 = 96;
/// How many pictures are kept: the sheet's, and one more where a second size shows beside it.
const KEPT: usize = 2;

/// What a picture is made for: the look, and the sheet's size in pixels.
type Key = (AppearanceSettings, [u32; 2]);

/// A picture made.
#[derive(Clone)]
struct Made {
    of: Key,
    image: Arc<ColorImage>,
    /// Its mean colour: what fades toward a sheet's ground fade to.
    mean: Color32,
    /// It frosted, small ([`frost_of`]): the glass of Best look.
    frost: Arc<ColorImage>,
    /// The brightest the words of a page lie on over it ([`crate::appearance::Still::ground`]).
    brightest: Option<Color32>,
    /// Told apart from every other picture made in this process.
    number: u64,
    /// It is the background at rest (a still, or an opening's last frame), not a frame on the way: one on the way stands in while nothing plays, and the
    /// still is made in its place (review of nightly.64, R1: an opening left half way kept its frame as the sheet's picture for good).
    settled: bool,
}

struct State {
    /// The look the app has now, and since when.
    look: Option<(AppearanceSettings, Instant)>,
    /// The sizes sheets ask for: since when, and when last.
    asked: Vec<([u32; 2], Instant, Instant)>,
    /// The pictures kept, the last one used first.
    made: Vec<Arc<Made>>,
    /// What a thread is making now.
    making: Option<Key>,
    /// What could not be made, and when: not tried again for this look before [`RETRY`] has gone by.
    failed: Vec<(Key, Instant)>,
    /// The picture is made at once, on the thread that paints (the screenshots and the bench: what they paint must not depend on when a thread finished).
    at_once: bool,
    /// Best look: an opening asked for (the menu or a page opened), started by the next paint that asks for a picture, at its size.
    replay: Option<Instant>,
    /// The opening asked for last ([`Play::Open`]'s number), until it has ended: its frames are the pictures meanwhile.
    playing: Option<u64>,
    /// The thread that plays the openings, while it is kept.
    player: Option<std::sync::mpsc::Sender<Play>>,
    /// The first frame of the last opening, small: shown at once when the next one is asked for.
    first: Option<Arc<Made>>,
    /// The number of the opening asked for last.
    openings: u64,
}

impl State {
    const fn new() -> Self {
        State { look: None, asked: Vec::new(), made: Vec::new(), making: None, failed: Vec::new(), at_once: false, replay: None, playing: None, player: None, first: None, openings: 0 }
    }

    /// The opening `number` has ended (played to rest, stopped, or let go): nothing plays, unless another was asked for since.
    fn ended(&mut self, number: u64) {
        if self.playing == Some(number) {
            self.playing = None;
        }
    }
}

/// How long a picture that could not be made is not asked of a helper again for the same look and size: a helper that crashed, a device lost for a
/// moment (R4: a failure was remembered until the look changed, and reopening at the same settings never tried again).
const RETRY: Duration = Duration::from_secs(5);

/// The pictures, the openings and the helper that plays them: one for the app ([`GROUND`]); a test makes its own, with its own helpers.
struct Ground {
    state: Mutex<State>,
    /// Counts what changed in the pictures there are: what is painted over one is out of date once this differs.
    generation: AtomicU64,
    /// The last change of the pictures that was a frame of an opening: what paints the sheets paints them alone again for it, not every part.
    opening_frame: AtomicU64,
    /// The picture a sheet waits for while its look or its size may still be changing.
    due: Due,
    /// Best look is chosen ([`Ground::set_best`]).
    best: AtomicBool,
    /// Optimized (ultra-lightweight) rendering is chosen ([`Ground::set_optimized`]): solid tinted ground, no helper or background textures.
    optimized: AtomicBool,
    /// Motion is reduced (the app's switch, or the system's): Best look keeps its glass and shows its background still.
    still: AtomicBool,
    /// The retro look is chosen: no sheet lays the picture, and nothing plays.
    retro: AtomicBool,
    /// A menu is up: with Best look the helper that plays the openings is kept, so that a page opened while it is up plays at once.
    menu_up: AtomicBool,
    /// How long the helper is kept once the menus are down ([`LINGER`]).
    linger: Duration,
    /// A test's helpers, instead of this program started as one.
    #[cfg(test)]
    helpers: Option<Box<dyn Fn(bool) -> anyhow::Result<crate::ground_helper::Helper> + Send + Sync>>,
}

static GROUND: Ground = Ground::new(LINGER);

/// What is painted over a picture is out of date once this differs: another picture is kept, or one waited for may be made now. Watched each turn by what
/// paints the sheets, which then paints them again, and so asks for the picture again.
pub fn generation() -> u64 {
    // Tests paint side by side in one process, each with its own thread's picture ([`with_picture`]): what another test's pictures, looks and openings
    // change is nothing of this one's, and a count shared by all made every menu of every test running then paint all again. That broke what compares
    // a test's pictures turn for turn (a kept part's letters 18 levels off a new one's, Best look at rest drawing 27 times: only in a full run).
    #[cfg(test)]
    if !real() {
        return 0;
    }
    GROUND.generation()
}

/// From when a picture waited for may be made, so that it is asked for again then. A sheet at rest paints once for a new look, inside the time a look has
/// to stay the same ([`SETTLE`]), gets the last look's picture, and nothing painted it again: the new background came only with the next hover (review of
/// 2b8b3f69). No thread and no timer: a time, read by what already looks each turn ([`generation`]).
struct Due(AtomicU64);

impl Due {
    const fn new() -> Self {
        Due(AtomicU64::new(0))
    }

    /// Asked again from `at` on (milliseconds, [`ms`]). The earliest of what waits: what comes later is waited for again when that one is asked for.
    fn wait(&self, at: u64) {
        let at = at.max(1);
        let _ = self.0.try_update(Ordering::Relaxed, Ordering::Relaxed, |due| (due == 0 || at < due).then_some(at));
    }

    fn pending(&self) -> bool {
        self.0.load(Ordering::Relaxed) != 0
    }

    /// Whether its time has come: said once, and then nothing waits.
    fn ripe(&self, now: u64) -> bool {
        let due = self.0.load(Ordering::Relaxed);
        due != 0 && now >= due && self.0.compare_exchange(due, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    }
}

/// `at` in milliseconds of this process's own count, never 0.
fn ms(at: Instant) -> u64 {
    static FROM: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    at.saturating_duration_since(*FROM.get_or_init(Instant::now)).as_millis() as u64 + 1
}

/// Whether a look has a picture behind its pages at all.
fn pictured(a: &AppearanceSettings) -> bool {
    match a.background {
        Background::None => false,
        Background::Picture => a.shown_picture().is_some(),
        _ => true,
    }
}

/// The app's look, said each turn by what follows the settings ([`follow_settings`]). Cheap: a comparison.
pub fn follow(a: &AppearanceSettings) {
    GROUND.follow(a);
}

/// Takes up the look `settings` ask for in this process ([`crate::appearance::follow`]): the menus beside VRChat's lay the window's background
/// under their sheets, and their words are as readable over it as the window's are. With it, how the sheets are drawn: Best look or Optimized, motion
/// reduced or not, the retro look or not, each turn, menus up or not (review of nightly.64, R5: Best look was taken only when a menu's style changed,
/// so closed menus kept the last one's keep time and helper, and motion reduced during an opening went unseen).
pub fn follow_settings(settings: &orbiters_core::settings::Settings) {
    #[cfg(test)]
    let real_here = real();
    #[cfg(not(test))]
    let real_here = true;
    if real_here {
        // Fast path: skip 3x mutex locks + Windows `SystemParametersInfoW` when settings and ground generation haven't changed.
        // Re-check `system_reduces_motion()` once per second so OS accessibility toggles still propagate promptly.
        use std::cell::RefCell;
        struct Cached {
            appearance: AppearanceSettings,
            reduce_motion: bool,
            rendering: orbiters_core::settings::MenuRendering,
            theme: orbiters_core::settings::MenuLook,
            ground_gen: u64,
            checked_at: Instant,
        }
        thread_local! {
            static LAST: RefCell<Option<Cached>> = const { RefCell::new(None) };
        }
        let cur_gen = GROUND.generation.load(Ordering::Relaxed);
        let unchanged = LAST.with(|c| {
            c.borrow().as_ref().is_some_and(|last| {
                last.ground_gen == cur_gen
                    && last.reduce_motion == settings.reduce_motion
                    && last.rendering == settings.orbit.rendering
                    && last.theme == settings.orbit.theme
                    && last.appearance == settings.appearance
                    && last.checked_at.elapsed() < Duration::from_secs(1)
            })
        });
        if unchanged {
            return;
        }
        follow(&settings.appearance);
        // Best look shows its background still where motion is reduced, by the app or the system, or the window's background does not move.
        let still = settings.reduce_motion || !settings.appearance.animate || crate::appearance::system_reduces_motion();
        let best = settings.orbit.rendering.is_best();
        let opt = settings.orbit.rendering.is_optimized();
        let retro = settings.orbit.theme == orbiters_core::settings::MenuLook::Retro;
        #[cfg(not(test))]
        orbiters_ui::set_optimized(opt);
        GROUND.set_optimized(opt);
        GROUND.policy(best, still, retro);
        crate::appearance::follow(settings, if opt { None } else { brightest() }, || {});
        let after_gen = GROUND.generation.load(Ordering::Relaxed);
        LAST.with(|c| {
            *c.borrow_mut() = Some(Cached {
                appearance: settings.appearance.clone(),
                reduce_motion: settings.reduce_motion,
                rendering: settings.orbit.rendering,
                theme: settings.orbit.theme,
                ground_gen: after_gen,
                checked_at: Instant::now(),
            });
        });
        return;
    }
    follow(&settings.appearance);
    let best = settings.orbit.rendering.is_best();
    let opt = settings.orbit.rendering.is_optimized();
    #[cfg(not(test))]
    orbiters_ui::set_optimized(opt);
    set_optimized(opt);
    set_best(best);
    crate::appearance::follow(settings, if opt { None } else { brightest() }, || {});
}

/// From now on a picture is made where it is asked for, before anything is painted over it.
pub fn make_at_once(on: bool) {
    GROUND.state.locked().at_once = on;
}

/// How many bytes the pictures kept take.
pub fn held_bytes() -> usize {
    GROUND.state.locked().made.iter().map(|m| m.image.pixels.len() * 4).sum()
}

/// The brightest the words lie on over this look's picture, for the look's text steps ([`orbiters_ui::look::Tokens::over`]). None while there is none.
pub fn brightest() -> Option<Color32> {
    #[cfg(test)]
    if !real() {
        return TEST.with(|t| t.borrow().as_ref().and_then(|m| m.brightest));
    }
    let state = GROUND.state.locked();
    let look = &state.look.as_ref()?.0;
    state.made.iter().find(|m| m.of.0 == *look).and_then(|m| m.brightest)
}

/// What fades toward a sheet's ground fade to: the picture's mean colour, or the page's ink.
pub fn mean() -> Color32 {
    #[cfg(test)]
    let made = if real() { GROUND.state.locked().made.first().cloned() } else { TEST.with(|t| t.borrow().clone()) };
    #[cfg(not(test))]
    let made = GROUND.state.locked().made.first().cloned();
    made.filter(|_| !super::panels::look::retro()).map_or_else(super::panels::look::opaque, |m| m.mean)
}

#[cfg(test)]
thread_local! {
    /// A test's picture, on the thread that paints: tests run side by side in one process and paint what no thread's timing decides.
    static TEST: std::cell::RefCell<Option<Arc<Made>>> = const { std::cell::RefCell::new(None) };
}

/// For a live test (`desktop/live.rs`): the pictures made and played as in the app, by the helper program `ORBITERS_GROUND_HELPER` names (a
/// test's own program is no helper), instead of a test's picture. Off in every other test.
#[cfg(test)]
pub static REAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
fn real() -> bool {
    REAL.load(Ordering::Relaxed)
}

/// For a test: `image` as the picture, on this thread, until `f` is over.
#[cfg(test)]
pub fn with_picture<T>(image: ColorImage, f: impl FnOnce() -> T) -> T {
    let px = [image.size[0] as u32, image.size[1] as u32];
    let made = Arc::new(Made { of: (AppearanceSettings::default(), px), mean: mean_of(&image), frost: Arc::new(frost_of(&image)), image: Arc::new(image), brightest: None, number: next_number(), settled: true });
    struct Restore(Option<Arc<Made>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST.with(|t| *t.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(TEST.with(|t| t.borrow_mut().replace(made)));
    f()
}

fn next_number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn mean_of(image: &ColorImage) -> Color32 {
    let n = image.pixels.len().max(1) as u64;
    let sum = image.pixels.iter().fold([0u64; 3], |s, c| [s[0] + c.r() as u64, s[1] + c.g() as u64, s[2] + c.b() as u64]);
    Color32::from_rgb((sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8)
}

/// What is to be done about the picture a sheet asked for.
#[derive(Debug, PartialEq)]
enum Step {
    /// It is there, cannot be, or is being made.
    Nothing,
    /// Made now, where it is asked for (the screenshots and the bench).
    MakeHere(Key),
    /// Made on a thread of its own.
    Make(Key),
    /// The look or the size may still be changing: asked for again from then on ([`Due`]).
    Wait(Instant),
}

/// A sheet `px` big asks for its picture at `now`: the one there is (its own, or meanwhile another size's or the last look's), and what is to be done for
/// its own. The first one as soon as the look has settled; a look or a size that keeps changing (a colour dragged in Settings, a window being sized) only
/// once it has stopped for [`SETTLE`].
fn asked(state: &mut State, px: [u32; 2], now: Instant) -> (Option<Arc<Made>>, Step) {
    let Some((look, look_since)) = state.look.clone().filter(|(look, _)| pictured(look)) else { return (None, Step::Nothing) };
    let key = (look, px);
    if let Some(at) = state.made.iter().position(|m| m.of == key) {
        // The last one used first: what is let go of when a third size comes is the one no sheet asks for.
        let made = state.made.remove(at);
        state.made.insert(0, made.clone());
        // A frame of an opening that no longer plays only stands in: the still is made in its place.
        if made.settled || state.playing.is_some() {
            return (Some(made), Step::Nothing);
        }
    }
    let stand_in = state.made.first().cloned();
    // An opening plays: its frames are the pictures, nothing else is made meanwhile.
    if state.playing.is_some() {
        return (stand_in, Step::Nothing);
    }
    state.failed.retain(|(_, at)| now.saturating_duration_since(*at) < RETRY);
    if px[0] < LEAST || px[1] < LEAST || state.failed.iter().any(|(k, _)| *k == key) {
        return (stand_in, Step::Nothing);
    }
    state.asked.retain(|(_, _, last)| now.saturating_duration_since(*last) < ASKED_FOR);
    let since = match state.asked.iter_mut().find(|(asked, ..)| *asked == px) {
        Some((_, since, last)) => {
            *last = now;
            *since
        }
        None => {
            state.asked.push((px, now, now));
            now
        }
    };
    if state.at_once {
        return (stand_in, Step::MakeHere(key));
    }
    let first = stand_in.is_none() && state.asked.len() == 1;
    let from = if first { look_since } else { look_since.max(since) } + SETTLE;
    if now < from {
        return (stand_in, Step::Wait(from));
    }
    if state.making.is_some() {
        return (stand_in, Step::Nothing);
    }
    state.making = Some(key.clone());
    (stand_in, Step::Make(key))
}

/// The picture for a sheet `px` big, if it is there; asks for it otherwise (made on a thread of its own once the look and the size have settled), and gives what there
/// is meanwhile: another size's, or the last look's.
fn wanted(px: [u32; 2]) -> Option<Arc<Made>> {
    #[cfg(test)]
    if !real() {
        return TEST.with(|t| t.borrow().clone());
    }
    GROUND.wanted(px)
}

/// For the screenshots: the look the app has now, and the size of the last picture kept.
pub fn now_for_screenshot() -> Option<(AppearanceSettings, [u32; 2])> {
    let state = GROUND.state.locked();
    Some((state.look.as_ref()?.0.clone(), state.made.first()?.of.1))
}

/// For the screenshots: `still` as the picture of the look there is now, at its size, as an opening's frame is shown.
pub fn show_for_screenshot(still: &crate::appearance::Still) {
    let mut state = GROUND.state.locked();
    let Some((look, _)) = state.look.clone() else { return };
    let image = opaque_image(still);
    let made = Made { of: (look, still.px), mean: mean_of(&image), frost: Arc::new(frost_of(&image)), image: Arc::new(image), brightest: still.ground, number: next_number(), settled: true };
    GROUND.keep(&mut state, made);
}


// ------------------------------------------------------------------------------------------------ Best look (batch 1213)
//
// The menus' Best look (Settings, Rendering): the background plays the window's opening each time the menu or a page opens, then rests on its
// last frame, which is then a still like any other (nothing is drawn for it while nothing changes); and All tools' page and every page's head lie
// on a dark frosted glass of it. What the sheets lie over cannot be read here (in a headset SteamVR gives an overlay nothing of what is behind
// it; on a screen VRChat's window would have to be captured), so the glass frosts the background these menus lay under themselves.

/// Best look chosen or not, from what Settings say ([`super::panels::set_style`], [`follow_settings`]).
pub fn set_best(on: bool) {
    // Tests paint side by side in one process: each its own look, on its own thread.
    #[cfg(test)]
    if !real() {
        BEST_HERE.with(|b| b.set(on));
        return;
    }
    GROUND.set_best(on);
}

pub fn best() -> bool {
    #[cfg(test)]
    if !real() {
        return BEST_HERE.with(|b| b.get());
    }
    GROUND.best.load(Ordering::Relaxed)
}

/// Optimized (ultra-lightweight) mode chosen or not, from Settings ([`super::panels::set_style`], [`follow_settings`]).
pub fn set_optimized(on: bool) {
    #[cfg(test)]
    if !real() {
        OPT_HERE.with(|b| b.set(on));
        return;
    }
    GROUND.set_optimized(on);
}

pub fn optimized() -> bool {
    #[cfg(test)]
    if !real() {
        return OPT_HERE.with(|b| b.get());
    }
    GROUND.optimized.load(Ordering::Relaxed)
}

#[cfg(test)]
thread_local! {
    static BEST_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static OPT_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How dark the frosted glass of a page's head is over the blurred background: its tabs' names read at least as well as on the head's calm wash before.
pub const FROST_DARK: f32 = 0.52;
/// How dark the glass under All tools is: its cards are opaque and nothing is written on the glass itself, so more of the background's colour comes through.
pub const FROST_PAGE_DARK: f32 = 0.3;
/// The blurred background is kept this many times smaller than the sheet, and laid stretched (smoothed) over it: a picture of a few kilobytes.
const FROST_SHRINK: usize = 12;
/// The first frame of an opening is kept this many times smaller, to show at once while the next opening's device is made.
#[cfg_attr(test, allow(dead_code))]
const FIRST_SHRINK: usize = 4;
/// How long the helper that plays the openings is kept once the menus are down (kept while they are up: [`menu_up`]): then it ends, and its device's
/// memory (some 150 MB of the driver's, release build) goes with it. Started again when the menu opens ([`warm`]).
#[cfg_attr(test, allow(dead_code))]
const LINGER: Duration = Duration::from_secs(4);
/// How often a frame of an opening is asked for at most: one a refresh of a 60 Hz display. The opening's time is the clock's: a frame that comes late
/// is the one of its time, never one behind.
#[cfg_attr(test, allow(dead_code))]
const PLAY_FRAME: f64 = 1.0 / 60.0;
/// How often a frame is asked for once the opening has come in and the scene goes on moving, while a menu is up (the owner, 2026-12-13: "the
/// background is not animated, it was moving a bit at first and then stopped"). The window's scenes are drawn at 30 a second and move slowly: at
/// this rate the menus' copy moves as the window's does, at half the cost of the opening's rate.
#[cfg_attr(test, allow(dead_code))]
const MOVING_FRAME: f64 = 1.0 / 30.0;

/// [`MOVING_FRAME`], or for the ram study alone (`--features ram-study`) one over what `ORBITERS_STUDY_MOVING_FPS` says, to measure other rates.
fn moving_frame() -> f64 {
    #[cfg(feature = "ram-study")]
    if let Some(fps) = std::env::var("ORBITERS_STUDY_MOVING_FPS").ok().and_then(|v| v.parse::<f64>().ok()).filter(|f| *f > 0.0) {
        return 1.0 / fps;
    }
    MOVING_FRAME
}

/// `image` made `n` times smaller, each pixel the mean of those it covers.
fn shrunk(image: &ColorImage, n: usize) -> ColorImage {
    let [w, h] = image.size;
    let (sw, sh) = ((w / n).max(1), (h / n).max(1));
    let mut out = Vec::with_capacity(sw * sh);
    for y in 0..sh {
        for x in 0..sw {
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for yy in y * n..((y + 1) * n).min(h) {
                for xx in x * n..((x + 1) * n).min(w) {
                    let c = image.pixels[yy * w + xx];
                    for (s, v) in sum.iter_mut().zip(c.to_array()) {
                        *s += v as u32;
                    }
                    count += 1;
                }
            }
            let c = count.max(1);
            out.push(Color32::from_rgba_premultiplied((sum[0] / c) as u8, (sum[1] / c) as u8, (sum[2] / c) as u8, (sum[3] / c) as u8));
        }
    }
    ColorImage::new([sw, sh], out)
}

/// A frosted glass of `image`: much smaller, then blurred (three box passes each way, about a Gaussian), to be laid smoothed over the sheet.
pub(crate) fn frost_of(image: &ColorImage) -> ColorImage {
    let mut small = shrunk(image, FROST_SHRINK);
    let [w, h] = small.size;
    for _ in 0..3 {
        for horizontal in [true, false] {
            let from = small.pixels.clone();
            for y in 0..h {
                for x in 0..w {
                    let mut sum = [0u32; 4];
                    for d in -1i32..=1 {
                        let (sx, sy) = if horizontal { ((x as i32 + d).clamp(0, w as i32 - 1) as usize, y) } else { (x, (y as i32 + d).clamp(0, h as i32 - 1) as usize) };
                        for (s, v) in sum.iter_mut().zip(from[sy * w + sx].to_array()) {
                            *s += v as u32;
                        }
                    }
                    small.pixels[y * w + x] = Color32::from_rgba_premultiplied((sum[0] / 3) as u8, (sum[1] / 3) as u8, (sum[2] / 3) as u8, (sum[3] / 3) as u8);
                }
            }
        }
    }
    small
}

/// Where the textures of the frosted glass are kept in an interface.
const FROSTS: &str = "orbit-ground-frosts";

/// Paints the part `part` of the sheet over `rect` as frosted glass (Best look), `dark` black over it, with corners of `radius`. Says whether it did: Optimized, the retro look
/// and a sheet with no picture yet paint nothing, and the caller paints what it always did.
pub fn paint_frosted(p: &Painter, rect: Rect, radius: egui::CornerRadius, part: Rect, dark: f32) -> bool {
    if !best() || optimized() || super::panels::look::retro() || rect.width() <= 0.0 || rect.height() <= 0.0 || part.width() <= 0.0 {
        return false;
    }
    let ppp = p.ctx().pixels_per_point();
    let Some(made) = wanted(size_for(rect.width() * ppp, part.width())) else { return false };
    let id = egui::Id::new(FROSTS);
    let kept = p.ctx().data(|d| d.get_temp::<Arc<Vec<(u64, TextureHandle)>>>(id)).unwrap_or_default();
    let texture = match kept.iter().find(|(number, _)| *number == made.number) {
        Some((_, texture)) => texture.id(),
        None => {
            let texture = p.ctx().load_texture("orbit frost", egui::ImageData::Color(made.frost.clone()), TextureOptions::LINEAR); // i18n: not shown (a texture's name)
            let texture_id = texture.id();
            let mut list = (*kept).clone();
            // The pictures kept and no more: each frame of an opening is a new one, and four full backgrounds were kept a context (R6).
            list.truncate(KEPT - 1);
            list.insert(0, (made.number, texture));
            p.ctx().data_mut(|d| d.insert_temp(id, Arc::new(list)));
            texture_id
        }
    };
    let uv = Rect::from_min_max((part.min.to_vec2() / SHEET).to_pos2(), (part.max.to_vec2() / SHEET).to_pos2());
    p.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, uv));
    p.rect_filled(rect, radius, Color32::from_black_alpha((dark * 255.0).round() as u8));
    true
}

/// The menu or a page opens: with Best look, the background plays its opening from its first frame (made on the next paint that asks for the picture,
/// at that sheet's size). Nothing with Optimized, with no background, with the retro look, or with motion reduced.
pub fn replay() {
    // A test's picture is its own and plays nothing ([`generation`]).
    #[cfg(test)]
    if !real() {
        return;
    }
    GROUND.replay();
}

/// Whether the pictures as they are at `generation` ([`generation`]) are an opening's frame: only the sheets lie on them, only they are painted again.
pub fn opening_frame(generation: u64) -> bool {
    GROUND.opening_frame(generation)
}

/// Whether an opening is playing now: what paints the sheets paints them alone again for each of its frames.
pub fn playing() -> bool {
    GROUND.playing()
}

/// What the thread that plays the openings is told.
enum Play {
    /// The menu opened: the helper and its device made now, at the size the sheets had last, so that the opening of the page opened next starts at once.
    Warm(Key),
    /// An opening, at this size, on the clock from when it was asked for, and its number ([`State::playing`]).
    Open(Key, Instant, u64),
    /// The menu went down: the helper is kept [`LINGER`] from now.
    Stay,
}

/// The menus went up or down. Up: the helper is started ([`warm`]) and kept while they stay up. Down: it goes [`LINGER`] later.
pub fn menu_up(up: bool) {
    GROUND.menu_up(up);
}

/// The menu opens (Best look): the helper that plays the openings is started now, if it is not there, so that the page opened next plays at once
/// rather than once a helper process and its GPU device are made (1.5 to 2 s in a release build).
pub fn warm() {
    // A test's picture is given, never made ([`generation`]).
    #[cfg(test)]
    if !real() {
        return;
    }
    GROUND.warm();
}

impl Ground {
    const fn new(linger: Duration) -> Self {
        Ground {
            state: Mutex::new(State::new()),
            generation: AtomicU64::new(0),
            opening_frame: AtomicU64::new(0),
            due: Due::new(),
            best: AtomicBool::new(false),
            optimized: AtomicBool::new(false),
            still: AtomicBool::new(false),
            retro: AtomicBool::new(false),
            menu_up: AtomicBool::new(false),
            linger,
            #[cfg(test)]
            helpers: None,
        }
    }

    fn generation(&self) -> u64 {
        if self.due.pending() && self.due.ripe(ms(Instant::now())) {
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
        self.generation.load(Ordering::Relaxed)
    }

    /// The pictures changed: what is painted over them is painted again. The new count.
    fn changed(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// A helper: for the openings someone watches, or for a still.
    fn helper(&self, watched: bool) -> anyhow::Result<crate::ground_helper::Helper> {
        #[cfg(test)]
        if let Some(helpers) = &self.helpers {
            return helpers(watched);
        }
        if watched { crate::ground_helper::Helper::for_openings() } else { crate::ground_helper::Helper::start() }
    }

    /// Whether an opening may play now: Best look, motion not reduced, and a look that lays the picture.
    fn plays(&self) -> bool {
        !self.optimized.load(Ordering::Relaxed) && self.best.load(Ordering::Relaxed) && !self.still.load(Ordering::Relaxed) && !self.retro.load(Ordering::Relaxed)
    }

    fn follow(&'static self, a: &AppearanceSettings) {
        let mut state = self.state.locked();
        if state.look.as_ref().is_some_and(|(look, _)| look == a) {
            return;
        }
        state.look = Some((a.clone(), Instant::now()));
        state.failed.clear();
        // With no background, the page's ink at once. Another look's picture stays under the sheets until this one's is there: a moment of the last waves, not a flash of ink.
        if !pictured(a) && !state.made.is_empty() {
            state.made.clear();
            self.changed();
        }
        drop(state);
        // A menu already up when the look comes (the first one after a start: Best look was taken from the settings before the look, and warming had
        // nothing to warm; R5): the helper is started now, not at the first page.
        if pictured(a) && self.menu_up.load(Ordering::Relaxed) {
            self.warm();
        }
    }

    /// What Settings say of how the sheets are drawn, each turn: Best look or not, motion reduced or not, the retro look or not. What may no longer play
    /// stops at its next frame, and the helper kept for it goes ([`Ground::wait`]).
    fn policy(&'static self, best: bool, still: bool, retro: bool) {
        self.still.store(still, Ordering::Relaxed);
        self.retro.store(retro, Ordering::Relaxed);
        self.set_best(best);
    }

    fn set_optimized(&'static self, on: bool) {
        if self.optimized.swap(on, Ordering::Relaxed) == on {
            return;
        }
        if on {
            let mut state = self.state.locked();
            state.made.clear();
            state.first = None;
            state.asked.clear();
            state.replay = None;
        }
        self.changed();
    }

    fn set_best(&'static self, on: bool) {
        if self.best.swap(on, Ordering::Relaxed) == on {
            return;
        }
        if !on {
            // Back to Optimized: no opening plays, and what one left goes with its device.
            self.state.locked().replay = None;
        }
        self.changed();
        // Chosen with a menu up (its Settings page): the helper is started now, as at a menu's opening, so the next page plays at once rather than
        // ≈ 1.6 s in (seen live over VRChat).
        if on && self.menu_up.load(Ordering::Relaxed) {
            self.warm();
        }
    }

    fn replay(&self) {
        if !self.plays() {
            return;
        }
        let mut state = self.state.locked();
        if !state.look.as_ref().is_some_and(|(look, _)| pictured(look)) {
            return;
        }
        state.replay = Some(Instant::now());
        // Its first frame at once, where one was kept: the scene comes in from there as soon as the device can draw it. A video of the person's own
        // goes on instead: what was seen of it last stays until then.
        let video = |look: &AppearanceSettings| look.shown_picture().is_some_and(orbiters_core::appearance::is_video_name);
        if let Some(first) = state.first.clone().filter(|f| !video(&f.of.0) && state.look.as_ref().is_some_and(|(look, _)| *look == f.of.0)) {
            let first = Arc::new(Made { number: next_number(), settled: false, ..(*first).clone() });
            state.made.retain(|m| m.of.0 == first.of.0 && m.of.1 != first.of.1);
            state.made.insert(0, first);
            state.made.truncate(KEPT);
        }
        self.opening_frame.store(self.changed(), Ordering::Relaxed);
    }

    fn opening_frame(&self, generation: u64) -> bool {
        generation != 0 && self.opening_frame.load(Ordering::Relaxed) == generation
    }

    fn menu_up(&'static self, up: bool) {
        self.menu_up.store(up, Ordering::Relaxed);
        if up {
            self.warm();
        } else if let Some(player) = self.state.locked().player.as_ref() {
            // Its time counted from now.
            let _ = player.send(Play::Stay);
        }
    }

    fn warm(&'static self) {
        if !self.plays() {
            return;
        }
        let mut state = self.state.locked();
        if state.playing.is_some() {
            return;
        }
        if let Some(player) = state.player.as_ref() {
            // Sent with the state held: the player cannot be letting go meanwhile ([`Ground::wait`]).
            if player.send(Play::Stay).is_ok() {
                return;
            }
            state.player = None;
        }
        let Some(look) = state.look.clone().map(|(look, _)| look).filter(pictured) else { return };
        // At the size of the last picture, or before any (the first opening after a start) at a sheet's size on a 1080p screen: what costs is the helper and
        // its device, and an opening at another size starts on them at once.
        let px = state.made.iter().find(|m| m.of.0 == look).map(|m| m.of.1).filter(|px| px[0] >= LEAST && px[1] >= LEAST).unwrap_or([(SHEET.x * 2.0) as u32, (SHEET.y * 2.0) as u32]);
        self.spawn_player(&mut state, Play::Warm((look, px)));
    }

    fn spawn_player(&'static self, state: &mut State, first: Play) {
        let (tx, rx) = std::sync::mpsc::channel();
        let number = match &first {
            Play::Open(_, _, number) => Some(*number),
            _ => None,
        };
        let spawned = std::thread::Builder::new().name("orbit opening".into()).spawn(move || self.play(first, rx)); // i18n: not shown (a thread's name)
        if spawned.is_ok() {
            state.player = Some(tx);
        } else if let Some(number) = number {
            state.ended(number);
        }
    }

    /// Starts the opening asked for at `asked_at`, at the size `px` a sheet asks for: on the helper of the one played last if it is still kept, or on a thread of its own.
    fn start_play(&'static self, state: &mut State, px: [u32; 2], asked_at: Instant) {
        let Some((look, _)) = state.look.clone().filter(|(look, _)| pictured(look)) else { return };
        if px[0] < LEAST || px[1] < LEAST {
            return;
        }
        state.openings += 1;
        let number = state.openings;
        state.playing = Some(number);
        let open = Play::Open((look, px), asked_at, number);
        let open = match state.player.as_ref() {
            Some(player) => match player.send(open) {
                Ok(()) => return,
                Err(std::sync::mpsc::SendError(open)) => open,
            },
            None => open,
        };
        self.spawn_player(state, open);
    }

    fn playing(&self) -> bool {
        self.state.locked().playing.is_some()
    }

    /// Keeps `made`, and lets go of what is no longer the look's.
    fn keep(&self, state: &mut State, made: Made) {
        let look = made.of.0.clone();
        state.made.retain(|m| m.of.0 == look && m.of.1 != made.of.1);
        state.made.insert(0, Arc::new(made));
        state.made.truncate(KEPT);
        self.changed();
    }

    fn make(&self, key: &Key, here: bool) -> anyhow::Result<Made> {
        let (a, px) = key;
        // In a helper process (ground_helper): a DX12 device made here would keep the driver's DX12 half in this process for good. Made here only for
        // the screenshots and the bench, which make every picture at once.
        let ppp = px[0] as f32 / SHEET.x;
        let still = if here || crate::overlay::ram_before() { crate::appearance::still(a, orbiters_ui::glow::Mood::Idle, *px, ppp)? } else { self.helper(false)?.still(a, orbiters_ui::glow::Mood::Idle, *px, ppp)? };
        anyhow::ensure!(still.px == *px && still.rgba.len() == px[0] as usize * px[1] as usize * 4, "a picture of another size"); // i18n: not shown (a log's line)
        let mut image = ColorImage::from_rgba_premultiplied([px[0] as usize, px[1] as usize], &still.rgba);
        // It hides what is under it, each texel of it: a sheet's ground is never seen through, and its rows are copied.
        make_opaque(&mut image);
        Ok(Made { of: key.clone(), mean: mean_of(&image), frost: Arc::new(frost_of(&image)), image: Arc::new(image), brightest: still.ground, number: next_number(), settled: true })
    }

    /// The picture could not be made: not asked again before [`RETRY`]; what asks for it now (another look chosen meanwhile) is asked again.
    fn failed(&self, state: &mut State, key: Key, e: anyhow::Error) {
        if state.look.as_ref().is_some_and(|(look, _)| *look != key.0) {
            self.changed();
            return;
        }
        crate::overlay::vr_log::line(&format!("orbit ground: the background could not be made, the sheets show the page's ink: {e:#}")); // i18n: not shown (a log's line)
        state.failed.retain(|(k, _)| *k != key);
        state.failed.push((key, Instant::now()));
    }

    fn wanted(&'static self, px: [u32; 2]) -> Option<Arc<Made>> {
        if self.optimized.load(Ordering::Relaxed) {
            return None;
        }
        let mut state = self.state.locked();
        if let Some(asked_at) = state.replay.take() {
            self.start_play(&mut state, px, asked_at);
        }
        let (stand_in, step) = asked(&mut state, px, Instant::now());
        match step {
            Step::Nothing => {}
            Step::Wait(from) => self.due.wait(ms(from)),
            Step::MakeHere(key) => {
                drop(state);
                let made = self.make(&key, true);
                let mut state = self.state.locked();
                match made {
                    Ok(made) => self.keep(&mut state, made),
                    Err(e) => self.failed(&mut state, key, e),
                }
                return state.made.first().cloned();
            }
            Step::Make(key) => {
                let spawned = std::thread::Builder::new().name("orbit ground".into()).spawn(move || { // i18n: not shown (a thread's name)
                    let made = self.make(&key, false);
                    let mut state = self.state.locked();
                    state.making = None;
                    match made {
                        // The look may have changed meanwhile: only the picture of the look there is now is kept.
                        Ok(made) if state.look.as_ref().is_some_and(|(look, _)| *look == made.of.0) => self.keep(&mut state, made),
                        // The new look's was asked for while this one was being made, and was not started: it is asked for again.
                        Ok(_) => {
                            self.changed();
                        }
                        Err(e) => self.failed(&mut state, key, e),
                    }
                });
                if spawned.is_err() {
                    state.making = None;
                }
            }
        }
        stand_in
    }

    fn coming(&self) -> bool {
        if self.optimized.load(Ordering::Relaxed) {
            return false;
        }
        let state = self.state.locked();
        let Some((look, _)) = state.look.as_ref().filter(|(look, _)| pictured(look)) else { return false };
        let now = Instant::now();
        state.making.is_some()
            || state.asked.iter().any(|(px, _, last)| {
                now.duration_since(*last) < ASKED_FOR && !state.made.iter().any(|m| m.of.0 == *look && m.of.1 == *px && m.settled) && !state.failed.iter().any(|(f, at)| f.1 == *px && now.duration_since(*at) < RETRY)
            })
    }

    /// The thread that plays the openings: each from its first frame to rest, a picture of the whole sheet each frame (with its frosted glass), the last one left as the
    /// sheet's ground. A new opening asked for meanwhile starts over. Kept for [`LINGER`] after one (while a menu is up with Best look: for as long), then let
    /// go with its helper.
    ///
    /// The helper draws a frame while the one before is made into the sheet's pictures here (one asked ahead), and each is of the opening's time on the clock
    /// from when it was asked for: where the helper had to be started first, the opening joins at its time rather than running late.
    ///
    /// However it ends (played to rest, stopped, its helper gone or ended for not answering, a panic), what it played is said to have ended: a sheet never
    /// waits on an opening nobody plays (R1, R2).
    fn play(&'static self, first: Play, rx: std::sync::mpsc::Receiver<Play>) {
        struct Leaving(&'static Ground);
        impl Drop for Leaving {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    let mut state = self.0.state.locked();
                    (state.playing, state.player) = (None, None);
                    self.0.changed();
                }
            }
        }
        let _leaving = Leaving(self);
        let failed = |e: anyhow::Error| {
            crate::overlay::vr_log::line(&format!("orbit ground: the background's opening could not be played, it shows still: {e:#}")); // i18n: not shown (a log's line)
            let mut state = self.state.locked();
            (state.playing, state.player) = (None, None);
            self.changed();
        };
        let ppp = |px: [u32; 2]| px[0] as f32 / SHEET.x;
        // Drawn in a helper process, kept while openings follow each other (ground_helper): its DX12 device goes with it.
        let mut opening = match self.helper(true) {
            Ok(o) => o,
            Err(e) => return failed(e),
        };
        // A frame asked for and not read yet: read before anything else is asked.
        let mut in_flight = false;
        let mut next = Some(first);
        loop {
            let (key, began, number) = match next.take() {
                Some(Play::Open(key, at, number)) if self.plays() => (key, at, number),
                // Asked for before Optimized was chosen, or motion reduced: not played.
                Some(Play::Open(_, _, number)) => {
                    self.state.locked().ended(number);
                    self.changed();
                    next = self.wait(&rx);
                    if next.is_none() {
                        return;
                    }
                    continue;
                }
                Some(Play::Warm(key)) => {
                    // The device made now, by the first opening's start: the opening asked for next restarts it at once.
                    if let Err(e) = opening.open(&key.0, orbiters_ui::glow::Mood::Idle, key.1, ppp(key.1)) {
                        return failed(e);
                    }
                    next = self.wait(&rx);
                    if next.is_none() {
                        return;
                    }
                    continue;
                }
                Some(Play::Stay) => {
                    next = self.wait(&rx);
                    if next.is_none() {
                        return;
                    }
                    continue;
                }
                None => return,
            };
            if in_flight {
                if let Err(e) = opening.frame() {
                    return failed(e);
                }
                in_flight = false;
            }
            // Best look: its scene goes on moving once it has come in, for as long as a menu is up.
            if let Err(e) = opening.open_moving(&key.0, orbiters_ui::glow::Mood::Idle, key.1, ppp(key.1)) {
                return failed(e);
            }
            let clock = |at: Instant| at.saturating_duration_since(began).as_secs_f64();
            if let Err(e) = opening.ask(clock(Instant::now())) {
                return failed(e);
            }
            in_flight = true;
            let mut n = 0u32;
            let again = loop {
                #[cfg(feature = "ram-study")]
                let waited = Instant::now();
                let (still, at) = match opening.frame() {
                    Ok(frame) => frame,
                    Err(e) => return failed(e),
                };
                // At rest (a picture of one's own, which only fades in): its last frame. Moving on: the scene after its coming in.
                let (done, moving) = (at == crate::ground_helper::At::Rest, at == crate::ground_helper::At::Moving);
                in_flight = false;
                #[cfg(feature = "ram-study")]
                let worked = {
                    STUDY_WAIT_US.fetch_add(waited.elapsed().as_micros() as u64, Ordering::Relaxed);
                    Instant::now()
                };
                // The next one asked for now, at the time it will be shown: drawn there while this one is made into pictures here.
                let due = Instant::now() + Duration::from_secs_f64(if moving { moving_frame() } else { PLAY_FRAME });
                if !done {
                    if let Err(e) = opening.ask(clock(due)) {
                        return failed(e);
                    }
                    in_flight = true;
                }
                // The last opening asked for meanwhile, from its start. A menu closed meanwhile changes nothing here: the opening plays to its rest (a few
                // seconds), and the helper's time is counted from then.
                if let Some(next) = newest(None, &rx).filter(|p| matches!(p, Play::Open(..))) {
                    break Some(next);
                }
                let image = opaque_image(&still);
                let made = Made { of: key.clone(), mean: mean_of(&image), frost: Arc::new(frost_of(&image)), image: Arc::new(image), brightest: still.ground, number: next_number(), settled: done };
                {
                    let mut state = self.state.locked();
                    // Another look, Optimized chosen, motion reduced or the retro look meanwhile, or no menu up any more (nothing of it is seen): it
                    // stops, and the frame shown stands in until a still of what there is now is made in its place (the next opening, with Best look).
                    if !self.plays() || !self.menu_up.load(Ordering::Relaxed) || state.look.as_ref().is_none_or(|(look, _)| *look != key.0) {
                        state.ended(number);
                        self.changed();
                        break None;
                    }
                    if n == 0 {
                        let first = shrunk(&made.image, FIRST_SHRINK);
                        let [w, h] = first.size;
                        state.first = Some(Arc::new(Made { of: (key.0.clone(), [w as u32, h as u32]), mean: made.mean, frost: made.frost.clone(), image: Arc::new(first), brightest: made.brightest, number: 0, settled: false }));
                    }
                    // The words' steps stay those of the background at rest: a frame of the scene coming in is darker, and words that changed with it would
                    // have every part painted again.
                    let brightest = state.made.iter().find(|m| m.of.0 == key.0).and_then(|m| m.brightest).or(made.brightest);
                    self.keep(&mut state, Made { brightest, ..made });
                    #[cfg(feature = "ram-study")]
                    STUDY_FRAMES.fetch_add(1, Ordering::Relaxed);
                    self.opening_frame.store(self.generation.load(Ordering::Relaxed), Ordering::Relaxed);
                    if done {
                        state.ended(number);
                    }
                }
                #[cfg(feature = "ram-study")]
                STUDY_WORK_US.fetch_add(worked.elapsed().as_micros() as u64, Ordering::Relaxed);
                if done {
                    break None;
                }
                n += 1;
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
            };
            next = match again {
                Some(next) => Some(next),
                None => self.wait(&rx),
            };
            if next.is_none() {
                return;
            }
        }
    }

    /// The next thing asked of the player within its time ([`Ground::linger`]); None once it is let go. Kept as long as a menu is up and an opening may play.
    /// Let go, nothing plays: no opening is left waiting on a player that is gone (R1). Whatever is asked as this is decided is taken, not lost: it is sent
    /// with the state held.
    fn wait(&self, rx: &std::sync::mpsc::Receiver<Play>) -> Option<Play> {
        loop {
            match rx.recv_timeout(self.linger) {
                Ok(next) => return newest(Some(next), rx),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if self.menu_up.load(Ordering::Relaxed) && self.plays() => continue,
                Err(_) => {
                    let mut state = self.state.locked();
                    let next = newest(None, rx);
                    if next.is_none() {
                        state.player = None;
                        if state.playing.take().is_some() {
                            self.changed();
                        }
                    }
                    return next;
                }
            }
        }
    }
}

/// The newest opening asked for, among `first` and what waits in `rx`; or `first` where none was. What was asked before it is not played, and a menu
/// that closed after it was asked for does not take its place: it would have been lost, and with it the end of what it asked to play.
fn newest(first: Option<Play>, rx: &std::sync::mpsc::Receiver<Play>) -> Option<Play> {
    let (mut open, mut other) = (None, None);
    for p in first.into_iter().chain(rx.try_iter()) {
        if matches!(p, Play::Open(..)) {
            open = Some(p);
        } else {
            other = Some(p);
        }
    }
    open.or(other)
}

/// Every texel of `image` made opaque, as [`Color32::to_opaque`] makes it. A texel already opaque is as it was (the round trip through linear
/// colour gives it back unchanged): only the others go through it. A sheet's picture is opaque nearly everywhere, and every texel through it took
/// some 40 ms a frame of a Best look opening (release build, 1408x891: ram-study `best-look`).
fn make_opaque(image: &mut ColorImage) {
    for c in &mut image.pixels {
        if c.a() != 255 {
            *c = c.to_opaque();
        }
    }
}

/// A still's pixels as a picture that hides what is under it, each texel of it: a sheet's ground is never seen through, and its rows are copied.
fn opaque_image(still: &crate::appearance::Still) -> ColorImage {
    let mut image = ColorImage::from_rgba_premultiplied([still.px[0] as usize, still.px[1] as usize], &still.rgba);
    make_opaque(&mut image);
    image
}

/// Whether a picture is being made or waited for: what paints a sheet looks again soon ([`generation`] says when it came).
pub fn coming() -> bool {
    GROUND.coming()
}

/// Where the textures of the pictures are kept in an interface: one for each picture it painted with.
const TEXTURES: &str = "orbit-ground-textures";

/// A picture's texture in `p`'s interface, and where each point of `rect` (which shows the part `part` of the sheet, in [`SHEET`]'s units from its top left) reads it.
/// None where there is no picture (none chosen, the retro look, not made yet).
fn laid(p: &Painter, rect: Rect, part: Rect) -> Option<(TextureId, Box<dyn Fn(Pos2) -> Pos2>)> {
    if optimized() || super::panels::look::retro() || rect.width() <= 0.0 || rect.height() <= 0.0 || part.width() <= 0.0 {
        return None;
    }
    let ppp = p.ctx().pixels_per_point();
    // The picture is made for the whole sheet at this painter's pixels, so that a texel is a pixel. How wide in whole pixels, from what is painted: a sheet's
    // back and its page are two pictures of the same width in pixels whose scales differ by a hair (each is rounded to whole pixels its own way), and they
    // must ask for one picture, not two a pixel apart. Its height follows from its width alone.
    let px = size_for(rect.width() * ppp, part.width());
    // Texels a unit of the sheet.
    let scale = px[0] as f32 / SHEET.x;
    let made = wanted(px)?;
    let exact = made.of.1 == px;
    let id = egui::Id::new(TEXTURES);
    let kept = p.ctx().data(|d| d.get_temp::<Arc<Vec<(u64, bool, TextureHandle)>>>(id)).unwrap_or_default();
    let texture = match kept.iter().find(|(number, was_exact, _)| *number == made.number && *was_exact == exact) {
        Some((_, _, texture)) => texture.id(),
        None => {
            // A texel a pixel where the picture is this sheet's size; smoothed while one of another size stands in.
            let options = if exact { TextureOptions::NEAREST } else { TextureOptions::LINEAR };
            let texture = p.ctx().load_texture("orbit ground", egui::ImageData::Color(made.image.clone()), options); // i18n: not shown (a texture's name)
            let texture_id = texture.id();
            let mut list = (*kept).clone();
            // Those of the pictures let go of go with them: as many as the pictures kept, and no more (review of nightly.64, R6: each frame of an
            // opening is a new picture, and four full backgrounds stayed in each context, and in the headset's banks of their textures, after it).
            list.truncate(KEPT - 1);
            list.insert(0, (made.number, exact, texture));
            p.ctx().data_mut(|d| d.insert_temp(id, Arc::new(list)));
            texture_id
        }
    };
    let size = egui::vec2(made.of.1[0] as f32, made.of.1[1] as f32);
    if exact {
        // In texels: where the part starts, at a whole one, then one for each pixel.
        let start = egui::vec2((part.min.x * scale).round(), (part.min.y * scale).round());
        Some((texture, Box::new(move |at: Pos2| ((start + (at - rect.min) * ppp) / size).to_pos2())))
    } else {
        let per = part.size() / rect.size();
        Some((texture, Box::new(move |at: Pos2| ((part.min.to_vec2() + (at - rect.min) * per) / SHEET).to_pos2())))
    }
}

/// The picture's size for a sheet of which `part_width` units are painted `width_px` pixels wide.
fn size_for(width_px: f32, part_width: f32) -> [u32; 2] {
    let wide = (width_px * SHEET.x / part_width).round().max(1.0);
    [wide as u32, (wide * SHEET.y / SHEET.x).round().max(1.0) as u32]
}

/// Paints the part `part` of the sheet (in [`SHEET`]'s units, from its top left) over `rect`, with corners of `radius`. Says whether it did: where there is no picture
/// nothing is painted, and the caller paints the page's ink.
pub fn paint(p: &Painter, rect: Rect, radius: egui::CornerRadius, part: Rect) -> bool {
    let Some((texture, uv)) = laid(p, rect, part) else { return false };
    if radius == egui::CornerRadius::ZERO {
        // Crisp 2-triangle unfeathered textured quad (avoids 8 off-screen fringe triangles on CPU
        // and guarantees exact opaque coverage on GPU single-pass).
        let mut mesh = egui::epaint::Mesh::with_texture(texture);
        let uv_min = uv(rect.min);
        let uv_max = uv(rect.max);
        mesh.vertices.extend_from_slice(&[
            egui::epaint::Vertex { pos: rect.left_top(), uv: uv_min, color: Color32::WHITE },
            egui::epaint::Vertex { pos: rect.right_top(), uv: egui::pos2(uv_max.x, uv_min.y), color: Color32::WHITE },
            egui::epaint::Vertex { pos: rect.right_bottom(), uv: uv_max, color: Color32::WHITE },
            egui::epaint::Vertex { pos: rect.left_bottom(), uv: egui::pos2(uv_min.x, uv_max.y), color: Color32::WHITE },
        ]);
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        p.add(egui::Shape::mesh(mesh));
    } else {
        p.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, Rect::from_min_max(uv(rect.min), uv(rect.max))));
    }
    true
}

/// The ram study's count of the openings' frames kept (`--mode best-look`).
#[cfg(feature = "ram-study")]
pub(crate) static STUDY_FRAMES: AtomicU64 = AtomicU64::new(0);
/// The ram study's time the player waited for the helper's frames, and spent making them into pictures, in microseconds.
#[cfg(feature = "ram-study")]
pub(crate) static STUDY_WAIT_US: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "ram-study")]
pub(crate) static STUDY_WORK_US: AtomicU64 = AtomicU64::new(0);

#[cfg(all(windows, feature = "ram-study"))]
pub(crate) fn ram_stats() -> (usize, usize) {
    let state = GROUND.state.locked();
    let count = state.made.len();
    let bytes: usize = state.made.iter().map(|m| m.image.pixels.len() * 4).sum();
    (count, bytes)
}

/// The same around `hole`, rounded by `hole_radius`, where what is behind shows (a world turning in a sheet). As [`crate::overlay::worlds::panel::fill_around`]
/// paints a colour.
pub fn paint_around(p: &Painter, rect: Rect, radius: f32, hole: Rect, hole_radius: f32, part: Rect) -> bool {
    let Some((texture, uv)) = laid(p, rect, part) else { return false };
    const PER_CORNER: usize = 9;
    let ring = |r: Rect, radius: f32| -> Vec<Pos2> {
        let corners = [(r.max.x - radius, r.min.y + radius, -90.0f32), (r.max.x - radius, r.max.y - radius, 0.0), (r.min.x + radius, r.max.y - radius, 90.0), (r.min.x + radius, r.min.y + radius, 180.0)];
        corners
            .iter()
            .flat_map(|&(x, y, from)| {
                (0..PER_CORNER).map(move |i| {
                    let (s, c) = (from + 90.0 * i as f32 / (PER_CORNER - 1) as f32).to_radians().sin_cos();
                    egui::pos2(x + c * radius, y + s * radius)
                })
            })
            .collect()
    };
    let (outer, inner) = (ring(rect, radius), ring(hole, hole_radius));
    let mut mesh = egui::epaint::Mesh::with_texture(texture);
    for (o, i) in outer.iter().zip(&inner) {
        mesh.vertices.push(egui::epaint::Vertex { pos: *o, uv: uv(*o), color: Color32::WHITE });
        mesh.vertices.push(egui::epaint::Vertex { pos: *i, uv: uv(*i), color: Color32::WHITE });
    }
    let n = outer.len() as u32;
    for i in 0..n {
        let (o, h) = (i * 2, i * 2 + 1);
        let (o2, h2) = (((i + 1) % n) * 2, ((i + 1) % n) * 2 + 1);
        mesh.indices.extend_from_slice(&[o, o2, h, h, o2, h2]);
    }
    p.add(egui::Shape::mesh(mesh));
    // The edge the mesh leaves rough.
    let edge = egui::Stroke::new(1.0, mean());
    p.rect_stroke(rect, egui::CornerRadius::same(radius as u8), edge, egui::StrokeKind::Inside);
    p.rect_stroke(hole, egui::CornerRadius::same(hole_radius as u8), edge, egui::StrokeKind::Outside);
    true
}

#[cfg(test)]
mod tests {
    /// An opaque texel made opaque is the same texel: the shortcut of [`super::make_opaque`] changes nothing.
    #[test]
    fn an_opaque_texel_is_kept_as_it_is() {
        for v in 0..=255u8 {
            for c in [Color32::from_rgb(v, 0, 0), Color32::from_rgb(0, v, 0), Color32::from_rgb(0, 0, v), Color32::from_rgb(v, 255 - v, v / 2), Color32::from_rgb(v, v, v)] {
                assert_eq!(c.to_opaque(), c, "{c:?}");
            }
        }
        let mut image = ColorImage::new([3, 1], vec![Color32::from_rgb(10, 20, 30), Color32::from_rgba_premultiplied(10, 20, 30, 128), Color32::TRANSPARENT]);
        let wanted: Vec<Color32> = image.pixels.iter().map(|c| c.to_opaque()).collect();
        super::make_opaque(&mut image);
        assert_eq!(image.pixels, wanted);
    }

    use super::*;

    impl PartialEq for Made {
        fn eq(&self, other: &Self) -> bool {
            self.number == other.number
        }
    }

    impl std::fmt::Debug for Made {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "picture {} of {:?}", self.number, self.of.1)
        }
    }

    fn picture(w: usize, h: usize) -> ColorImage {
        ColorImage::new([w, h], (0..w * h).map(|i| Color32::from_rgb((i % w % 251) as u8, (i / w % 241) as u8, 7)).collect())
    }

    /// A sheet's ground is the picture, a texel a pixel, each part of the sheet its own part of it; with none it paints nothing and says so.
    #[test]
    fn a_sheet_paints_its_part_of_the_picture_a_texel_a_pixel() {
        // As in a headset: two pixels a unit, the page 44 units under the sheet's top.
        let (w, h) = (1408usize, 891usize);
        let image = picture(w, h);
        let mut canvas = crate::overlay::Canvas::zoomed(w as u32, 792, 1408.0 / 1024.0);
        let page = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 576.0));
        let part = Rect::from_min_size(egui::pos2(0.0, 44.0), egui::vec2(704.0, 396.0));
        let mut painted = false;
        with_picture(image.clone(), || {
            canvas.paint(0.0, |p| painted = paint(p, page, egui::CornerRadius::ZERO, part));
        });
        assert!(painted);
        let px = canvas.pixels();
        for (x, y) in [(2usize, 2usize), (17, 3), (700, 400), (1405, 789)] {
            assert_eq!(px[(y * w + x) * 4..][..4], image.pixels[(y + 88) * w + x].to_array(), "{x},{y}");
        }
        let mut none = true;
        canvas.paint(1.0, |p| none = paint(p, page, egui::CornerRadius::ZERO, part));
        assert!(!none, "no picture: the caller paints the page's ink");
    }

    /// Best look: the words of a page's head read at least as well on its frosted glass as on the calm wash it had (Optimized), over any picture: the
    /// glass is never brighter there than the wash at its brightest, so the head's colour and its words over both are as legible or more.
    #[test]
    fn the_frosted_head_is_never_brighter_than_the_calm_wash() {
        let (w, h) = (704usize, 446usize);
        let line = ColorImage::new([w, h], (0..w * h).map(|i| if i % w == 300 { Color32::WHITE } else { Color32::BLACK }).collect());
        let stripes = ColorImage::new([w, h], (0..w * h).map(|i| if i % w / 40 % 2 == 0 { Color32::WHITE } else { Color32::BLACK }).collect());
        let white = ColorImage::new([w, h], vec![Color32::WHITE; w * h]);
        let dots = ColorImage::new([w, h], (0..w * h).map(|i| if (i % w) % 9 < 3 && (i / w) % 9 < 3 { Color32::from_rgb(40, 200, 120) } else { Color32::from_rgb(8, 12, 12) }).collect());
        let luma = |c: Color32| 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32;
        for (name, image) in [("a thin line", line), ("stripes", stripes), ("white", white), ("dots", dots), ("a gradient", picture(w, h))] {
            let mean = luma(mean_of(&image));
            let pattern = super::super::panels::look::HEAD_PATTERN;
            let wash = image.pixels.iter().map(|&c| pattern * luma(c) + (1.0 - pattern) * mean).fold(0.0, f32::max);
            let glass = frost_of(&image).pixels.iter().map(|&c| (1.0 - FROST_DARK) * luma(c)).fold(0.0, f32::max);
            assert!(glass <= wash + 0.5, "{name}: the glass at its brightest ({glass:.1}) is brighter than the calm wash ({wash:.1})");
        }
    }

    /// Best look lays the frosted glass where it is asked for, darker than the picture; Optimized lays nothing and the caller paints what it always did.
    #[test]
    fn the_glass_is_laid_with_best_look_alone() {
        let (w, h) = (704usize, 446usize);
        let image = ColorImage::new([w, h], vec![Color32::from_rgb(200, 180, 160); w * h]);
        let mut canvas = crate::overlay::Canvas::zoomed(w as u32, 396, 704.0 / 1024.0);
        let page = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 576.0));
        let part = Rect::from_min_size(egui::pos2(0.0, 44.0), egui::vec2(704.0, 396.0));
        with_picture(image, || {
            let mut laid = true;
            canvas.paint(0.0, |p| laid = paint_frosted(p, page, egui::CornerRadius::ZERO, part, FROST_PAGE_DARK));
            assert!(!laid, "Optimized");
            set_best(true);
            canvas.paint(1.0, |p| laid = paint_frosted(p, page, egui::CornerRadius::ZERO, part, FROST_PAGE_DARK));
            set_best(false);
            assert!(laid, "Best look");
        });
        let px = canvas.pixels();
        let at = (200 * w + 300) * 4;
        let want = (200.0 * (1.0 - FROST_PAGE_DARK)).round() as i32;
        assert!((px[at] as i32 - want).abs() <= 3, "{} for about {want}", px[at]);
    }

    /// Review of nightly.64, R6: a sheet that paints one picture after another (an opening's frames) keeps the textures of as many as are kept, and
    /// egui (and with it the headset's banks of its textures) lets go of the others.
    #[test]
    fn a_sheet_keeps_the_textures_of_the_pictures_kept_and_no_more() {
        let (w, h) = (704usize, 446usize);
        let mut canvas = crate::overlay::Canvas::zoomed(w as u32, 396, 704.0 / 1024.0);
        let page = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 576.0));
        let part = Rect::from_min_size(egui::pos2(0.0, 44.0), egui::vec2(704.0, 396.0));
        set_best(true);
        for n in 0..6u8 {
            let image = ColorImage::new([w, h], vec![Color32::from_rgb(20 * n, 40, 60); w * h]);
            with_picture(image, || {
                canvas.paint(n as f64, |p| {
                    assert!(paint(p, page, egui::CornerRadius::ZERO, part));
                    assert!(paint_frosted(p, page, egui::CornerRadius::ZERO, part, FROST_DARK));
                });
            });
        }
        set_best(false);
        let ctx = canvas.ctx().clone();
        let grounds = ctx.data(|d| d.get_temp::<Arc<Vec<(u64, bool, TextureHandle)>>>(egui::Id::new(TEXTURES))).map_or(0, |l| l.len());
        let frosts = ctx.data(|d| d.get_temp::<Arc<Vec<(u64, TextureHandle)>>>(egui::Id::new(FROSTS))).map_or(0, |l| l.len());
        assert!(grounds <= KEPT && frosts <= KEPT, "{grounds} backgrounds and {frosts} glasses kept after 6 pictures");
    }

    /// The frosted glass is a small picture: a hundredth or so of the sheet's.
    #[test]
    fn the_frosted_glass_is_small() {
        let image = picture(1408, 891);
        let frost = frost_of(&image);
        assert!(frost.pixels.len() * 100 < image.pixels.len(), "{:?} for {:?}", frost.size, image.size);
    }

    /// A picture of another size stands in, stretched over the same part, until the sheet's own is there.
    #[test]
    fn a_picture_of_another_size_stands_in() {
        let image = picture(704, 446);
        let mut canvas = crate::overlay::Canvas::zoomed(1408, 792, 1408.0 / 1024.0);
        let page = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 576.0));
        let part = Rect::from_min_size(egui::pos2(0.0, 44.0), egui::vec2(704.0, 396.0));
        let mut painted = false;
        with_picture(image.clone(), || {
            canvas.paint(0.0, |p| painted = paint(p, page, egui::CornerRadius::ZERO, part));
        });
        assert!(painted);
        let px = canvas.pixels();
        // The middle of the page is the middle of its part of the picture: 352 across, 44 + 198 down, of 704 by 445.5.
        let want = image.pixels[(242.0f32 * 446.0 / 445.5) as usize * 704 + 352];
        let at = (396 * 1408 + 704) * 4;
        assert!(px[at..at + 3].iter().zip(want.to_array()).all(|(a, b)| a.abs_diff(b) <= 2), "{:?} against {want:?}", &px[at..at + 4]);
    }

    /// Around a hole, what is behind shows through it, and the picture lies where it does without one.
    #[test]
    fn around_a_hole_the_picture_lies_where_it_does_without_one() {
        let (w, h) = (1408usize, 891usize);
        let image = picture(w, h);
        let mut canvas = crate::overlay::Canvas::zoomed(w as u32, h as u32, 2.0);
        let sheet = Rect::from_min_size(egui::pos2(0.0, 0.0), SHEET);
        let hole = Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(400.0, 300.0));
        let mut painted = false;
        with_picture(image.clone(), || {
            canvas.paint(0.0, |p| painted = paint_around(p, sheet, 14.0, hole, 10.0, sheet));
        });
        assert!(painted);
        let px = canvas.pixels();
        assert_eq!(px[(400 * w + 500) * 4 + 3], 0, "the hole's middle is clear");
        for (x, y) in [(100usize, 100usize), (1000, 500), (60, 700)] {
            assert_eq!(px[(y * w + x) * 4..][..4], image.pixels[y * w + x].to_array(), "{x},{y}");
        }
    }

    /// A sheet's back and its page ask for one picture, whatever the window's scale rounds each of them to (a desktop's menus at 1.37 pixels a unit made two, a
    /// pixel apart, and the bench remade them at each turn).
    #[test]
    fn a_sheets_back_and_its_page_ask_for_one_picture() {
        for scale in [1.0f32, 1.37, 1.5, 1.913, 2.0, 2.4] {
            let back = size_for(704.0 * scale, 704.0);
            // The page's picture is a whole number of pixels wide: the back's width, rounded.
            let page = size_for((704.0 * scale).round(), 704.0);
            assert_eq!(back, page, "at {scale}");
            assert_eq!(back[1], (back[0] as f32 * 445.5 / 704.0).round() as u32);
        }
        assert_eq!(size_for(1408.0, 704.0), [1408, 891], "a headset's two pixels a unit");
    }

    /// Review of 2b8b3f69: another background chosen with a sheet open and the pointer still. The sheet paints once for the new look, inside the time
    /// a look has to stay the same, over the last look's picture, and nothing asked again: the old background stayed until a hover. What is asked for
    /// too early now says from when, that time is kept, and what watches the pictures each turn is told once when it has come; asked again then, the
    /// picture is made.
    #[test]
    fn a_picture_asked_for_too_early_is_asked_for_again_when_its_time_has_come() {
        let px = [704, 446];
        let waves = AppearanceSettings { background: Background::PatternWaves, ..Default::default() };
        let other = AppearanceSettings { accent: [1, 2, 3], ..waves.clone() };
        let began = Instant::now();
        let ms_in = |n: u64| began + Duration::from_millis(n);
        let mut state = State::new();
        // The first picture of all: as soon as the look has been the same for a while.
        state.look = Some((waves.clone(), began));
        assert_eq!(asked(&mut state, px, ms_in(10)), (None, Step::Wait(began + SETTLE)));
        assert_eq!(asked(&mut state, px, began + SETTLE), (None, Step::Make((waves.clone(), px))));
        assert_eq!(asked(&mut state, px, began + SETTLE), (None, Step::Nothing), "being made: not twice");
        let image = picture(8, 8);
        let made = Arc::new(Made { of: (waves.clone(), px), mean: mean_of(&image), frost: Arc::new(frost_of(&image)), image: Arc::new(image), brightest: None, number: next_number(), settled: true });
        (state.making, state.made) = (None, vec![made.clone()]);
        assert_eq!(asked(&mut state, px, ms_in(1000)), (Some(made.clone()), Step::Nothing));
        // Another look, the sheet at rest: its one paint comes a few milliseconds later. The last look's picture meanwhile, and from when to ask again.
        let changed = ms_in(5000);
        state.look = Some((other.clone(), changed));
        let painted = changed + Duration::from_millis(12);
        assert_eq!(asked(&mut state, px, painted), (Some(made.clone()), Step::Wait(painted + SETTLE)));
        // That time is kept, said once when it has come, and never before.
        let due = Due::new();
        assert!(!due.pending());
        due.wait(5400);
        due.wait(5900);
        assert!(due.pending() && !due.ripe(5399), "not before its time");
        assert!(due.ripe(5400), "the earliest of what waits");
        assert!(!due.ripe(5401) && !due.pending(), "once");
        // Asked again then, by the paint that brought: made.
        assert_eq!(asked(&mut state, px, painted + SETTLE), (Some(made.clone()), Step::Make((other.clone(), px))));
        // A size that keeps changing is not made for: each waits from when it was first asked for, and the one still asked for at its time is made.
        state.making = None;
        let sizing = ms_in(9000);
        assert_eq!(asked(&mut state, [800, 506], sizing).1, Step::Wait(sizing + SETTLE));
        assert_eq!(asked(&mut state, [802, 508], sizing + Duration::from_millis(100)).1, Step::Wait(sizing + Duration::from_millis(100) + SETTLE));
        assert_eq!(asked(&mut state, [802, 508], sizing + Duration::from_millis(500)).1, Step::Make((other, [802, 508])));
        // With no background there is nothing to wait for.
        state.look = Some((AppearanceSettings { background: Background::None, ..Default::default() }, began));
        assert_eq!(asked(&mut state, px, ms_in(20_000)), (None, Step::Nothing));
        assert!(ms(began) >= 1, "a time is never the nothing-waits mark");
    }

    #[test]
    fn only_a_look_with_a_background_has_a_picture() {
        assert!(!pictured(&AppearanceSettings { background: Background::None, ..Default::default() }));
        assert!(pictured(&AppearanceSettings { background: Background::PatternWaves, ..Default::default() }));
    }

    // ------------------------------------------------------------------ the openings' player, with helpers that stand in (review of nightly.64)

    use crate::ground_helper::stand_in::{self, Acts, Seen};

    /// A ground of a test's own, its helpers stand-ins acting as `script` says, one after the other (then answering well), kept `linger` once menus are down.
    fn ground(script: &[Acts], linger: Duration) -> (&'static Ground, Arc<Mutex<Vec<(bool, Arc<Seen>)>>>) {
        let script = Arc::new(Mutex::new(script.iter().copied().collect::<std::collections::VecDeque<_>>()));
        let started = Arc::new(Mutex::new(Vec::new()));
        let record = started.clone();
        let helpers = move |watched: bool| {
            let acts = script.locked().pop_front().unwrap_or(Acts::Well);
            // The app's own limits for one that answers: with 400 ms for a frame, a busy computer had it given up as one that hangs, and the background
            // at rest for good. Short ones only where it is meant to hang.
            let limits = match acts {
                Acts::HangsAfter(_) => (crate::ground_helper::FIRST_ANSWER, Duration::from_secs(1)),
                _ => (crate::ground_helper::FIRST_ANSWER, crate::ground_helper::ANSWER),
            };
            let (helper, seen) = stand_in::helper(acts, limits);
            record.locked().push((watched, seen));
            Ok(helper)
        };
        let ground: &'static Ground = Box::leak(Box::new(Ground { helpers: Some(Box::new(helpers)), ..Ground::new(linger) }));
        (ground, started)
    }

    fn waves() -> AppearanceSettings {
        AppearanceSettings { background: Background::PatternWaves, ..Default::default() }
    }

    /// Asks `g` for the picture of a sheet `px` big, as each paint does, until `done` says it is the one waited for.
    fn until(g: &'static Ground, px: [u32; 2], what: &str, done: impl Fn(&Made) -> bool) -> Arc<Made> {
        let began = Instant::now();
        loop {
            if let Some(made) = g.wanted(px).filter(|m| m.of.1 == px && done(m)) {
                return made;
            }
            assert!(began.elapsed() < Duration::from_secs(8), "{what}: never came (playing {:?})", g.state.locked().playing);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn eventually(what: &str, done: impl Fn() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(8), "{what}: never");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The menu opens with Best look, a page opens, and the menu closes while its opening plays, then stays closed past the helper's time. Before, the
    /// opening was left "playing" with no player: no still was made for any sheet again (Optimized chosen, another size) until another opening in Best
    /// look. Now the opening stops (nothing of it is seen), the helper goes, nothing is said to play, the frame it left is no still, and stills are made.
    #[test]
    fn closing_the_menu_during_an_opening_leaves_nothing_playing_when_the_helper_goes() {
        let (g, started) = ground(&[Acts::Long], Duration::from_millis(150));
        let px = [192, 121];
        g.follow(&waves());
        g.policy(true, false, false);
        g.menu_up(true);
        g.replay();
        until(g, px, "a frame of the opening", |m| !m.settled);
        g.menu_up(false);
        eventually("the helper let go", || g.state.locked().player.is_none());
        assert!(!g.playing(), "an opening is said to play with no helper");
        let rest = until(g, px, "the still in place of the frame left", |m| m.settled);
        assert_eq!(rest.image.pixels[0].r(), stand_in::STILL);
        g.policy(false, false, false);
        let other = until(g, [256, 162], "Optimized's still of another size", |m| m.settled);
        assert_eq!(other.image.pixels[0].r(), stand_in::STILL);
        assert_eq!(started.locked().iter().filter(|(watched, _)| !*watched).count(), 2, "a still helper for each");
    }


    /// The owner, 2026-12-13: with Best look the background keeps moving for as long as a menu is up, past its opening, at [`MOVING_FRAME`]; it stops
    /// once no menu is up, and the helper goes [`Ground::linger`] after. (It played its opening, then rested.)
    #[test]
    fn the_background_keeps_moving_while_a_menu_is_up_and_stops_once_it_closes() {
        let linger = Duration::from_millis(300);
        let (g, started) = ground(&[], linger);
        let px = [192, 121];
        g.follow(&waves());
        g.policy(true, false, false);
        g.menu_up(true);
        g.replay();
        let _ = g.wanted(px);
        let asked = || started.locked().iter().filter(|(watched, _)| *watched).map(|(_, seen)| seen.asked.locked().iter().filter(|l| l.contains("\"next\"")).count()).sum::<usize>();
        eventually("ten frames past the opening", || asked() >= stand_in::FRAMES as usize + 10);
        assert!(g.playing(), "still moving with the menu up");
        let moving = until(g, px, "a frame moving on", |m| !m.settled);
        assert!(!moving.settled, "a frame of the scene moving is no still");
        // At about 30 a second once it has come in, not at the opening's 60.
        let (from, at) = (asked(), Instant::now());
        std::thread::sleep(Duration::from_millis(600));
        let rate = (asked() - from) as f64 / at.elapsed().as_secs_f64();
        assert!((5.0..=40.0).contains(&rate), "{rate:.1} frames a second");
        g.menu_up(false);
        let closed = Instant::now();
        eventually("it stopped", || !g.playing());
        eventually("the helper let go", || g.state.locked().player.is_none());
        assert!(closed.elapsed() < linger + Duration::from_secs(2), "let go {:?} after the close", closed.elapsed());
        let after = asked();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(asked(), after, "no frame asked with no menu up");
        // Opened again: it comes in and moves again, on a new helper.
        g.menu_up(true);
        g.replay();
        let _ = g.wanted(px);
        eventually("moving again", || asked() >= after + stand_in::FRAMES as usize + 3);
        g.menu_up(false);
    }

    /// Optimized chosen while an opening plays: it stops at its next frame, and the frame it showed only stands in until the still is made, at the same
    /// size (before, it was kept as that size's picture for good: a frame of the scene coming in, darker, under every sheet).
    #[test]
    fn an_opening_stopped_half_way_leaves_its_still_not_its_frame() {
        let (g, _) = ground(&[Acts::Long], Duration::from_millis(150));
        let px = [192, 121];
        g.follow(&waves());
        g.policy(true, false, false);
        g.menu_up(true);
        g.replay();
        let frame = until(g, px, "a frame of the opening", |m| !m.settled);
        g.policy(false, false, false);
        eventually("the opening stopped", || !g.playing());
        // Meanwhile the frame stands in: no flash of ink.
        assert!(g.wanted(px).is_some());
        let still = until(g, px, "the still at the same size", |m| m.settled);
        assert_eq!(still.image.pixels[0].r(), stand_in::STILL);
        assert_ne!(still.number, frame.number);
        // Then it stays: nothing is made again.
        assert_eq!(g.wanted(px).map(|m| m.number), Some(still.number));
    }

    /// The helper of an opening hangs half way: it is ended in its time, the opening ends, nothing is said to play, and the sheet gets its still from a
    /// helper of its own (before, the thread waited on it for ever, and with it every sheet of the session).
    #[test]
    fn a_helper_that_hangs_during_an_opening_is_ended_and_the_sheet_gets_its_still() {
        let (g, started) = ground(&[Acts::HangsAfter(2)], Duration::from_millis(150));
        let px = [192, 121];
        g.follow(&waves());
        g.policy(true, false, false);
        g.menu_up(true);
        g.replay();
        until(g, px, "a frame of the opening", |m| !m.settled);
        eventually("the opening ended", || !g.playing());
        assert!(started.locked()[0].1.killed.load(Ordering::Relaxed), "the hung helper was ended");
        let still = until(g, px, "the still", |m| m.settled);
        assert_eq!(still.image.pixels[0].r(), stand_in::STILL);
        // The next page plays again, on a new helper.
        g.replay();
        until(g, px, "the next opening's frame", |m| !m.settled);
        eventually("a second player helper", || started.locked().iter().filter(|(watched, _)| *watched).count() == 2);
    }

    /// Motion reduced during an opening: it stops, and the helper kept for openings while the menu is up goes. The retro look starts no helper.
    #[test]
    fn reduced_motion_or_the_retro_look_keep_no_helper() {
        let (g, started) = ground(&[Acts::Long], Duration::from_millis(150));
        let px = [192, 121];
        g.follow(&waves());
        g.policy(true, false, false);
        g.menu_up(true);
        g.replay();
        until(g, px, "a frame of the opening", |m| !m.settled);
        g.policy(true, true, false);
        eventually("the opening stopped", || !g.playing());
        eventually("the helper let go with the menu up", || g.state.locked().player.is_none());
        let (g, started_retro) = ground(&[], Duration::from_millis(150));
        g.follow(&waves());
        g.policy(true, false, true);
        g.menu_up(true);
        g.replay();
        let _ = g.wanted(px);
        std::thread::sleep(Duration::from_millis(100));
        assert!(started_retro.locked().iter().all(|(watched, _)| !*watched), "a helper for openings with the retro look");
        assert!(!g.playing());
        drop(started);
    }

    /// Best look taken from the settings before the look itself (the first menu after a start): the helper starts when the look comes, with the menu up,
    /// not at the first page.
    #[test]
    fn the_helper_starts_when_the_look_comes_after_the_menu() {
        let (g, started) = ground(&[], Duration::from_millis(150));
        g.policy(true, false, false);
        g.menu_up(true);
        assert!(started.locked().is_empty(), "nothing to warm without a look");
        g.follow(&waves());
        eventually("the helper started", || started.locked().iter().any(|(watched, _)| *watched));
        eventually("its device asked for", || started.locked()[0].1.asked.locked().iter().any(|l| l.contains("\"open\"")));
    }

    /// An opening asked for, then the menu closed, both before the player read either: the opening is played, not lost behind the close (it was, and
    /// it stayed "playing").
    #[test]
    fn an_opening_asked_before_a_close_is_not_lost() {
        let (tx, rx) = std::sync::mpsc::channel();
        let key = (waves(), [192, 121]);
        tx.send(Play::Open(key.clone(), Instant::now(), 7)).unwrap();
        tx.send(Play::Stay).unwrap();
        assert!(matches!(newest(None, &rx), Some(Play::Open(_, _, 7))));
        tx.send(Play::Stay).unwrap();
        assert!(matches!(newest(Some(Play::Stay), &rx), Some(Play::Stay)), "a close alone is kept");
        tx.send(Play::Open(key.clone(), Instant::now(), 8)).unwrap();
        tx.send(Play::Open(key, Instant::now(), 9)).unwrap();
        assert!(matches!(newest(Some(Play::Stay), &rx), Some(Play::Open(_, _, 9))), "the newest opening");
    }

    /// Review of nightly.64, R4: a picture that could not be made (a helper that crashed) is tried again once [`RETRY`] has gone by, at the same look
    /// and size; before, not until the look changed.
    #[test]
    fn a_picture_that_could_not_be_made_is_tried_again_later() {
        let px = [704, 446];
        let began = Instant::now();
        let mut state = State::new();
        state.look = Some((waves(), began));
        state.failed.push(((waves(), px), began + Duration::from_secs(1)));
        assert_eq!(asked(&mut state, px, began + Duration::from_secs(2)).1, Step::Nothing, "not at once");
        let later = began + Duration::from_secs(1) + RETRY;
        assert_eq!(asked(&mut state, px, later).1, Step::Make((waves(), px)));
        assert!(state.failed.is_empty());
    }

    /// A still that failed for a look chosen before the one there is now: the new look's picture is asked for again (it waited on nothing), and the old
    /// one's failure is not kept against it.
    #[test]
    fn a_failure_for_the_look_before_asks_again_for_the_new_one() {
        let (g, _) = ground(&[Acts::Crashes], Duration::from_millis(150));
        let px = [192, 121];
        g.follow(&waves());
        let before = g.generation();
        let mut state = g.state.locked();
        state.look = Some((AppearanceSettings { accent: [1, 2, 3], ..waves() }, Instant::now()));
        g.failed(&mut state, (waves(), px), anyhow::anyhow!("crashed"));
        assert!(state.failed.is_empty());
        drop(state);
        assert!(g.generation() > before, "the new look is asked for again");
    }

}
