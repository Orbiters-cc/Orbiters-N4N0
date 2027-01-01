//! Whether the window the person asked for is really there (batch 1277). Opening the app again only told the linked window to come to
//! the front, and that was all: a window whose own thread was held (a graphics driver, a wait, its own end), one that drew nothing or
//! one that stood where no screen is any more left the person with nothing, however often they opened the app, until they ended it with
//! Task Manager (production 59732, 59783, 59778).
//!
//! The service now asks the window whether it is up ([`crate::ipc::ToClient::AreYouUp`]). The answer comes from a thread that is not the
//! window's own, so that a window that hangs still says where its own thread stands; it says so until it is up ([`Stands`]). What the
//! service does with it is [`judge`]: a window that is only slow, or that has work under way, is waited for; one that is stuck is ended,
//! and a new one opens on its page.
//!
//! How stuck is told from slow: the window's thread begins a turn for the frame it is asked for. No turn, and Windows never even gave
//! the thread the processor meanwhile: it waits for something that does not come. A slow disk or a computer short of memory gives it
//! the processor now and then, and it has much longer.

use orbiters_core::app_log::Word;
use orbiters_core::locks::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Where the window's own thread is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Place {
    /// Its start is not over: [`Stands::stage`] says after what.
    #[default]
    Start,
    /// Between two frames.
    Rest,
    /// What it does before a frame.
    Turn,
    /// Its page.
    Page,
    /// The frame's shapes.
    Shapes,
    /// The graphics card: the frame handed over and shown.
    Graphics,
    /// It closes.
    Leaving,
}

const PLACES: [Place; 7] = [Place::Start, Place::Rest, Place::Turn, Place::Page, Place::Shapes, Place::Graphics, Place::Leaving];

impl Place {
    pub fn said(self) -> &'static str {
        match self {
            Place::Start => "starting",                             // i18n: not shown (the log)
            Place::Rest => "between two frames",                    // i18n: not shown (the log)
            Place::Turn => "in what it does before a frame",        // i18n: not shown (the log)
            Place::Page => "in its page",                           // i18n: not shown (the log)
            Place::Shapes => "between its page and the graphics card", // i18n: not shown (the log)
            Place::Graphics => "with the graphics card",            // i18n: not shown (the log)
            Place::Leaving => "closing",                            // i18n: not shown (the log)
        }
    }
}

/// Where a thread that stands still is: its calls as `overlay::stall`'s `Calls` names them (modules of Windows, of the graphics drivers and
/// of ours, and offsets), so all of it may be in the log.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Calls(String);

impl Calls {
    fn of_the_window() -> Self {
        Self(CALLS.get().map(|calls| calls(OWN_THREAD.load(Ordering::Relaxed))).unwrap_or_default())
    }
}

impl std::fmt::Display for Calls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_empty() { "not known" } else { &self.0 }) // i18n: not shown (the log)
    }
}

impl orbiters_core::app_log::Plain for Calls {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// What the window says of itself, the times in ms since it was asked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stands {
    /// Drawn since it was asked (or behind another window, with nothing to draw), shown, and on a screen.
    pub up: bool,
    /// Every pixel of it is behind other windows.
    pub covered: bool,
    /// It closes: whether it did before it was asked for (it cannot come back), or since (the person closed it).
    pub leaving: Option<bool>,
    /// The turns its own thread began since it was asked.
    pub turns: u64,
    /// How long nothing of it moved on: no turn, no step of its start.
    pub still_ms: u64,
    /// How long Windows has not given its own thread the processor.
    pub frozen_ms: u64,
    /// [`Self::frozen_ms`] was counted (not on a Mac, where it says nothing).
    pub counted: bool,
    /// It has drawn at least once.
    pub drew: bool,
    /// For how long the graphics card has refused it a surface to draw in, tried again since (0: it has one, or none was asked for yet).
    pub refused_ms: u64,
    /// Something of it works (a copy, a save, an install) and moves on.
    pub works: bool,
    /// Something of the person's in it is not saved.
    pub unsaved: bool,
    /// For how long nothing of its whole process used the processor or the disk.
    #[serde(default)]
    pub idle_ms: u64,
    /// A dialog of its own is open and holds it (Windows' file chooser).
    pub dialog: bool,
    pub place: Place,
    /// The last step of its start.
    pub stage: String,
    /// Windows' number for what its own thread waits for (`KWAIT_REASON`).
    pub waits: Option<u32>,
    /// Where its own thread stands, read only once the service has given it up ([`given_up`]; 60151: a start that waits, and nobody knows for what).
    #[serde(default)]
    pub calls: Option<Calls>,
    /// Its page, to come back on.
    pub page: Option<String>,
}

/// Why a window is ended and another one opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Leaving,
    Frozen,
    Busy,
    Start,
    NoSurface,
    NotShown,
    Silent,
}

impl Why {
    pub fn said(self) -> &'static str {
        match self {
            Why::Leaving => "it was closing and did not end",                       // i18n: not shown (the log)
            Why::Frozen => "its own thread waits for something that does not come", // i18n: not shown (the log)
            Why::Busy => "its own thread does not come to a frame",                 // i18n: not shown (the log)
            Why::Start => "its start does not come to a frame",                     // i18n: not shown (the log)
            Why::NoSurface => "the graphics card gives it nothing to draw in",      // i18n: not shown (the log)
            Why::NotShown => "it draws frames that are not shown",                  // i18n: not shown (the log)
            Why::Silent => "nothing of its process answers",                        // i18n: not shown (the log)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Up,
    /// The person closed it since.
    Closed,
    Wait,
    End(Why),
}

/// A window's process that has not linked after this long is not going to: its link is the first thing it does ([`crate::window::link_first`]),
/// so that all it had to do until then is to be read. The longest seen, on the slowest disks: 7.4 s.
const LINKS_WITHIN: Duration = Duration::from_secs(45);
/// A window that closes has this long to be gone (its own state is saved within: `ipc::leave_soon`).
const LEAVES_WITHIN: Duration = Duration::from_secs(4);
/// A thread that was not given the processor for this long waits for what does not come (a disk that wakes answers in less).
const FROZEN: Duration = Duration::from_secs(10);
/// A thread that does get the processor, or a start, moves on within this on the slowest computers seen (59812: 17 s for one frame).
const MOVES_ON_WITHIN: Duration = Duration::from_secs(45);
/// The same of a start whose own thread does get the processor: it reads the program and the graphics driver from a slow disk (60006-60009:
/// ended after 45 s with a page still being read, and the one opened in its place had it all to read again).
const STARTS_WITHIN: Duration = Duration::from_secs(120);
/// A start that stands still this long is given up when its whole process did nothing for the last [`NOTHING_FOR`]: it waits for what does not
/// come (60151: a lock in a graphics driver), and every second of it is the person's. One that is only slow works on.
const STANDS_WITHIN: Duration = Duration::from_secs(15);
const NOTHING_FOR: Duration = Duration::from_secs(10);
/// A window that never drew and is refused a surface at every try: the same refusal comes back for as long as it is asked for (60102-60104: 85 s
/// of an empty window). One that drew before keeps its last frame and goes on trying.
const REFUSED_FOR: Duration = Duration::from_secs(8);
/// A window whose frames come and are not shown.
const SHOWN_WITHIN: Duration = Duration::from_secs(20);
/// A window whose frames the system neither shows nor refuses is there after this long ([`Seen::may_be_unseen`]), if it turned this lately.
const UNSEEN_AFTER: Duration = Duration::from_secs(20);
const STILL_TURNS: Duration = Duration::from_secs(3);
/// Nothing is heard of a window that said it was there, or never did.
const HEARD_WITHIN: Duration = Duration::from_secs(20);
/// With something of the person's not saved in it, a window has at least this long.
const UNSAVED: Duration = Duration::from_secs(60);

/// Whether a process that did nothing for `idle` waits for what does not come.
pub fn for_nothing(idle: Duration) -> bool {
    idle >= NOTHING_FOR
}

/// Whether a process started `age` ago that has not linked and did nothing for `idle` is not going to.
pub fn never_links(age: Duration, idle: Duration) -> bool {
    age >= LINKS_WITHIN || age >= STANDS_WITHIN && for_nothing(idle)
}

/// What to do about a window asked for `since` ago that last said `said`, `heard` ago (never: since it was asked).
pub fn judge(since: Duration, heard: Duration, said: Option<&Stands>) -> Verdict {
    let Some(s) = said.filter(|_| heard < HEARD_WITHIN) else {
        return if heard >= HEARD_WITHIN { Verdict::End(Why::Silent) } else { Verdict::Wait };
    };
    match s.leaving {
        Some(false) => return Verdict::Closed,
        Some(true) if since >= LEAVES_WITHIN => return Verdict::End(Why::Leaving),
        Some(true) => return Verdict::Wait,
        None => {}
    }
    if s.up || s.dialog {
        return Verdict::Up;
    }
    if s.works {
        return Verdict::Wait;
    }
    let least = if s.unsaved { UNSAVED } else { Duration::ZERO };
    let (still, frozen) = (Duration::from_millis(s.still_ms), Duration::from_millis(s.frozen_ms));
    if !s.drew {
        if Duration::from_millis(s.refused_ms) >= REFUSED_FOR {
            return Verdict::End(Why::NoSurface);
        }
        // (One that turns is past its start: what it lacks is a picture, 60104: 803 turns and none.)
        let within = if s.counted && frozen < FROZEN && s.turns == 0 { STARTS_WITHIN } else { MOVES_ON_WITHIN };
        let waits = still >= STANDS_WITHIN && for_nothing(Duration::from_millis(s.idle_ms));
        return if waits || still >= within || since >= within * 2 { Verdict::End(Why::Start) } else { Verdict::Wait };
    }
    if still >= FROZEN.max(least) && frozen >= FROZEN {
        Verdict::End(Why::Frozen)
    } else if still >= MOVES_ON_WITHIN.max(least) {
        Verdict::End(Why::Busy)
    } else if s.turns > 1 && since >= SHOWN_WITHIN.max(least) {
        Verdict::End(Why::NotShown)
    } else {
        Verdict::Wait
    }
}

// The window's side.

static PLACE: AtomicU8 = AtomicU8::new(Place::Start as u8);
static TURNS: AtomicU64 = AtomicU64::new(0);
static SHOWN: AtomicU64 = AtomicU64::new(0);
/// When the surface was first refused, of the refusals in a row.
static REFUSED: Mutex<Option<Instant>> = Mutex::new(None);
static OWN_THREAD: AtomicU32 = AtomicU32::new(0);
static HWND: AtomicUsize = AtomicUsize::new(0);
static UNSAVED_NOW: AtomicBool = AtomicBool::new(false);
static PAGE: Mutex<Option<String>> = Mutex::new(None);
static WORKING: OnceLock<fn() -> usize> = OnceLock::new();
static GIVEN_UP: AtomicBool = AtomicBool::new(false);
/// Reads the calls of a thread of this process.
static CALLS: OnceLock<fn(u32) -> String> = OnceLock::new();
/// The window may not take the foreground (a test's, beside somebody at work).
static KEEPS_BACK: AtomicBool = AtomicBool::new(false);
/// The person asked for the window itself since it was last up.
static WANTED: AtomicBool = AtomicBool::new(false);
/// Somebody waits for the answer: one thread gives it, from the last time it was asked.
static ASKED: Mutex<Asked> = Mutex::new(Asked { times: 0, answering: false });

struct Asked {
    times: u64,
    answering: bool,
}

/// This thread is the window's own. `working`: how much of the window works now; `calls`: reads the calls of a thread.
pub fn begin(working: fn() -> usize, calls: fn(u32) -> String, keeps_back: bool) {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    OWN_THREAD.store(crate::threads::this_thread(), Ordering::Relaxed);
    KEEPS_BACK.store(keeps_back, Ordering::Relaxed);
    let _ = WORKING.set(working);
    let _ = CALLS.set(calls);
}

/// The window's own thread is at `place` now.
pub fn at(place: Place) {
    PLACE.store(place as u8, Ordering::Release);
}

/// A turn of the window's own thread begins.
pub fn turn() {
    at(Place::Turn);
    TURNS.fetch_add(1, Ordering::AcqRel);
}

/// The graphics card refused the window a surface, once more (`vendor/egui-wgpu` tries again by itself).
pub fn refused() {
    at(Place::Graphics);
    REFUSED.locked().get_or_insert_with(Instant::now);
}

/// A frame was handed to the screen.
pub fn shown() {
    *REFUSED.locked() = None;
    SHOWN.fetch_add(1, Ordering::AcqRel);
    at(Place::Rest);
}

/// The window's handle, once it has one.
pub fn is(hwnd: isize) {
    HWND.store(hwnd as usize, Ordering::Release);
}

/// The page it is on, as `window_rest::resume` keeps it.
pub fn page(name: String) {
    *PAGE.locked() = Some(name);
}

/// Whether something of the person's in it is not saved.
pub fn unsaved(is: bool) {
    UNSAVED_NOW.store(is, Ordering::Relaxed);
}

/// The person asked for the window itself (not for a page of it from a menu of ours): it may come before the others.
pub fn wanted() {
    WANTED.store(true, Ordering::Release);
}

/// The service ends this window whatever comes now: it says once more how it stands, with the calls of its own thread.
pub fn given_up() {
    GIVEN_UP.store(true, Ordering::Release);
}

/// The service asks whether the window is up: `say` tells it, until it is.
pub fn asked(say: impl Fn(Stands) + Send + 'static) {
    {
        let mut asked = ASKED.locked();
        asked.times += 1;
        if std::mem::replace(&mut asked.answering, true) {
            return;
        }
    }
    let answer = move || loop {
        let times = ASKED.locked().times;
        answer(times, &say);
        let mut asked = ASKED.locked();
        if asked.times == times {
            asked.answering = false;
            return;
        }
    };
    if std::thread::Builder::new().name("window-up".into()).spawn(answer).is_err() {
        ASKED.locked().answering = false;
    }
}

/// The person opens the app and then closes the window it gave them: not within this long. A window that closes so soon after it was asked for
/// had been told to before, and had not come to it yet: it is none to have opened the app for.
const MEANT: Duration = Duration::from_secs(1);

/// What the answer to somebody who asked `since` ago may say of a window that closes, `left_before` by its own word: whether it did before.
fn closed_before(left_before: bool, since: Duration) -> bool {
    left_before || since < MEANT
}

/// Whether a window that is up needs no more be done for. `covered`: behind other windows; `since`: it has something to show.
fn settled(covered: bool, nudged: u32, may_come_forward: bool, since: Duration) -> bool {
    !covered || nudged >= 2 || !may_come_forward || since > Duration::from_secs(3)
}

/// How often the window is looked at, and how often the service hears of it meanwhile.
const LOOK: Duration = Duration::from_millis(100);
const SAY: Duration = Duration::from_secs(1);

fn place() -> Place {
    PLACES.get(PLACE.load(Ordering::Acquire) as usize).copied().unwrap_or_default()
}

fn answer(times: u64, say: &impl Fn(Stands)) {
    let begun = Instant::now();
    let (turns, frames) = (TURNS.load(Ordering::Acquire), SHOWN.load(Ordering::Acquire));
    let left_before = place() == Place::Leaving;
    let (mut moved, mut last_move) = ((turns, orbiters_core::start_trace::last()), begun);
    let (mut given, mut last_given, mut waits, mut counted) = (None, begun, None, false);
    let (mut seen_turns, mut last_turn) = (turns, None::<Instant>);
    let mut works = Works::default();
    #[cfg(windows)]
    let mut idle = orbiters_ui::at_work::Idle::default();
    let mut said: Option<Instant> = None;
    let mut calls: Option<Calls> = None;
    let mut nudged = 0u32;
    // Since when it has something to show. (A new one is nudged from then on: it used up its nudges while it started, and stayed behind.)
    let mut drawn = (frames > 0).then_some(begun);
    // It was up since it was asked: the person who puts it in the taskbar after that wants it there.
    let mut stood = false;
    while ASKED.locked().times == times {
        let now = Instant::now();
        let turned = TURNS.load(Ordering::Acquire);
        if turned != seen_turns {
            (seen_turns, last_turn) = (turned, Some(now));
        }
        let step = (turned, orbiters_core::start_trace::last());
        if step != moved {
            (moved, last_move) = (step, now);
        }
        // (Its thread is held for that, and may hold a lock the reading needs: this one may then never go on. The service waits a moment only.)
        let read = calls.is_none() && GIVEN_UP.load(Ordering::Acquire);
        if read {
            calls = Some(Calls::of_the_window());
        }
        let place = place();
        let window = Seen::now();
        let drew = SHOWN.load(Ordering::Acquire);
        if drawn.is_none() && drew > 0 {
            (drawn, nudged) = (Some(now), 0);
        }
        let shows = now.duration_since(drawn.unwrap_or(begun));
        // (one that was there may have been told to close: [`MEANT`])
        stood = stood || is_up(last_turn.map(|at| now.duration_since(at)), (frames, drew), REFUSED.locked().is_some(), &window, now.duration_since(begun));
        let up = stood && (frames == 0 || now.duration_since(begun) >= MEANT);
        let due = read || said.is_none_or(|at| now.duration_since(at) >= SAY);
        let leaving = (place == Place::Leaving).then(|| closed_before(left_before, now.duration_since(begun)));
        // (which of the two the frame shows: a window at once behind another has the time to come before it)
        let settled = settled(window.covered, nudged, may_come_forward(), shows);
        let done = up && settled || leaving.is_some();
        if !stood || !settled {
            nudge(&window, shows, &mut nudged);
        }
        if due || done {
            // What it costs to ask Windows is paid only for a window that takes its time.
            if !done && said.is_some() {
                let own = own_thread();
                if own.map(|t| t.0) != given || own.is_none() {
                    (given, last_given) = (own.map(|t| t.0), now);
                }
                (waits, counted) = (own.and_then(|t| t.1), own.is_some());
            }
            // (but for this thread, which looks at it)
            #[cfg(windows)]
            let idle = if drew == 0 && !done { idle.of(std::process::id(), Some(crate::threads::this_thread())) } else { Duration::ZERO };
            #[cfg(not(windows))]
            let idle = Duration::ZERO;
            say(Stands {
                up,
                covered: window.covered,
                leaving,
                turns: turned - turns,
                still_ms: now.duration_since(last_move).as_millis() as u64,
                frozen_ms: now.duration_since(last_given).as_millis() as u64,
                counted,
                drew: drew > 0,
                refused_ms: REFUSED.locked().map_or(0, |at| now.duration_since(at).as_millis() as u64),
                works: works.goes_on(now),
                unsaved: UNSAVED_NOW.load(Ordering::Relaxed),
                idle_ms: idle.as_millis() as u64,
                dialog: turned == turns && window.dialog,
                place,
                stage: step.1.unwrap_or_default().to_string(),
                waits,
                calls: calls.clone(),
                page: PAGE.locked().clone(),
            });
            said = Some(now);
        }
        if done {
            if up {
                WANTED.store(false, Ordering::Release);
            }
            return;
        }
        std::thread::sleep(LOOK);
    }
}

/// Whether the window is there: its last turn since it was asked was `turned` ago, with the frames shown `(before, now)`.
fn is_up(turned: Option<Duration>, (before, now): (u64, u64), refused: bool, window: &Seen, since: Duration) -> bool {
    let unseen = now == 0 && window.may_be_unseen && !refused && since >= UNSEEN_AFTER && turned.is_some_and(|ago| ago <= STILL_TURNS);
    turned.is_some() && window.shown && window.on_screen && (now > before || (now > 0 && window.covered) || unseen)
}

/// How often the window's own thread was given the processor, and what it waits for.
fn own_thread() -> Option<(u64, Option<u32>)> {
    #[cfg(any(windows, target_os = "linux"))]
    return crate::threads::threads().get(&OWN_THREAD.load(Ordering::Relaxed)).map(|t| (t.switches, t.waits));
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

/// Whether the window's work moves on: some runs, and the process has read, written or worked within [`Works::MOVED`].
#[derive(Default)]
struct Works {
    done: u64,
    moved: Option<Instant>,
}

impl Works {
    const MOVED: Duration = Duration::from_secs(20);

    fn goes_on(&mut self, now: Instant) -> bool {
        if WORKING.get().is_none_or(|working| working() == 0) {
            *self = Self::default();
            return false;
        }
        let done = work_done();
        if done != self.done || self.moved.is_none() {
            (self.done, self.moved) = (done, Some(now));
        }
        self.moved.is_some_and(|at| now.duration_since(at) < Self::MOVED)
    }
}

/// The reads and writes of this process so far (what answers the service itself is on a socket and small: not counted under 64 KB).
#[cfg(windows)]
fn work_done() -> u64 {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS};
    let mut io = IO_COUNTERS::default();
    // SAFETY: this process's pseudo handle and a structure of ours.
    let asked = unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut io) };
    if asked.is_ok() { (io.ReadTransferCount + io.WriteTransferCount) >> 16 } else { 0 }
}

/// Elsewhere work counts as moving on for as long as it runs.
#[cfg(not(windows))]
fn work_done() -> u64 {
    static LOOKS: AtomicU64 = AtomicU64::new(0);
    LOOKS.fetch_add(1, Ordering::Relaxed)
}

fn may_come_forward() -> bool {
    WANTED.load(Ordering::Acquire) && !KEEPS_BACK.load(Ordering::Relaxed)
}

/// The window as Windows has it.
#[derive(Clone, Copy, Debug)]
struct Seen {
    shown: bool,
    on_screen: bool,
    covered: bool,
    dialog: bool,
    /// The system gives a window nobody can see nothing to draw in, and does not say so otherwise.
    may_be_unseen: bool,
}

#[cfg(not(windows))]
impl Seen {
    fn now() -> Self {
        // (a Mac keeps its windows on a screen by itself, and gives none a frame while the screen is locked or it is behind others:
        // 60172 and 60173, a window that turned 2571 times was ended, and the one after it)
        Self { shown: true, on_screen: true, covered: true, dialog: false, may_be_unseen: cfg!(target_os = "macos") }
    }
}

#[cfg(not(windows))]
fn nudge(_: &Seen, _: Duration, _: &mut u32) {}

#[cfg(windows)]
fn own_window() -> Option<windows::Win32::Foundation::HWND> {
    let raw = HWND.load(Ordering::Acquire);
    (raw != 0).then(|| windows::Win32::Foundation::HWND(raw as *mut _))
}

#[cfg(windows)]
impl Seen {
    fn now() -> Self {
        use crate::win_cover::Visibility;
        let Some(hwnd) = own_window() else { return Self { shown: false, on_screen: false, covered: false, dialog: false, may_be_unseen: false } };
        let visibility = crate::win_cover::visibility_of(hwnd.0 as isize);
        let on_screen = crate::window_place::win::now(hwnd.0 as isize)
            .is_some_and(|now| now.minimized || !crate::window_place::lost(&now.rect, now.scale, &crate::window_place::win::screens()));
        Self { shown: visibility != Visibility::Minimized, on_screen, covered: visibility == Visibility::Occluded, dialog: dialog().is_some(), may_be_unseen: false }
    }
}

/// A dialog of Windows' (a file chooser) that the window's own thread runs now.
#[cfg(windows)]
fn dialog() -> Option<windows::Win32::Foundation::HWND> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetClassNameW, IsWindowVisible};
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        let mut class = [0u16; 16];
        // SAFETY: queries of a window Windows handed over; `found` is the caller's, alive for the enumeration.
        unsafe {
            let n = GetClassNameW(hwnd, &mut class) as usize;
            if IsWindowVisible(hwnd).as_bool() && String::from_utf16_lossy(&class[..n]) == "#32770" {
                *(found.0 as *mut Option<HWND>) = Some(hwnd);
                return false.into();
            }
        }
        true.into()
    }
    let mut found: Option<HWND> = None;
    // SAFETY: the callback writes only into `found` while this call runs.
    unsafe {
        let _ = EnumThreadWindows(OWN_THREAD.load(Ordering::Relaxed), Some(each), LPARAM(&mut found as *mut Option<HWND> as isize));
    }
    found
}

/// What the window itself was asked to do and has not come to (it is behind others, away from every screen, still minimized) is asked of
/// Windows. Never waits for the window's own thread.
#[cfg(windows)]
fn nudge(seen: &Seen, since: Duration, times: &mut u32) {
    use windows::Win32::Graphics::Gdi::InvalidateRect;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindowAsync, HWND_NOTOPMOST, HWND_TOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE, SW_SHOWNA, SW_SHOWNOACTIVATE,
    };
    if since < Duration::from_millis(700) * (*times + 1) || *times >= 4 {
        return;
    }
    let Some(hwnd) = own_window() else { return };
    let raw = hwnd.0 as isize;
    *times += 1;
    let never_drew = SHOWN.load(Ordering::Acquire) == 0;
    // SAFETY: our own window; each call is only posted to its thread.
    unsafe {
        // A frame is asked for once more: the wish for the one that was due may be lost. And a window minimized before its first one is never
        // given any (`eframe` draws nothing that is minimized, 60522): it stood in the taskbar, 45 s later it was ended, and the next one too.
        let _ = InvalidateRect(Some(hwnd), None, false);
        if never_drew {
            if crate::window_place::win::now(raw).is_some_and(|now| now.minimized) {
                log_info!("the window was minimized before it drew anything: it is brought back"); // i18n: not shown (the log)
                let _ = ShowWindowAsync(hwnd, if KEEPS_BACK.load(Ordering::Relaxed) { SW_SHOWNOACTIVATE } else { SW_RESTORE });
            }
        } else if !seen.on_screen {
            let Some(now) = crate::window_place::win::now(raw) else { return };
            let left = crate::window_place::Placement { rect: now.rect, scale: now.scale, maximized: false };
            if let Some(p) = crate::window_place::fit(&left, &crate::window_place::win::screens()) {
                log_info!("the window stood where no screen is: it is put back on one"); // i18n: not shown (the log)
                let _ = SetWindowPos(hwnd, None, p.rect.left, p.rect.top, p.rect.width(), p.rect.height(), SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        } else if !seen.shown {
            let minimized = crate::window_place::win::now(raw).is_some_and(|now| now.minimized);
            let _ = ShowWindowAsync(hwnd, if minimized { SW_RESTORE } else { SW_SHOWNA });
        } else if seen.covered && may_come_forward() {
            // Windows did not let it take the foreground: before the others all the same, without the keyboard.
            for order in [HWND_TOPMOST, HWND_NOTOPMOST] {
                let _ = SetWindowPos(dialog().unwrap_or(hwnd), Some(order), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
        }
    }
}

/// The steps of a window's start, for the log's own words.
const STAGES: [&str; 25] = [
    "main", "prepared", "log", "linked", "viewport", "event loop", "ground", "painter", "instance", "window", "surface made", "refused", "adapters", // i18n: not shown (the log)
    "device", "renderer", "surface", "app", "fonts", "pipelines", "app made", "page ready", "background later", "frame", "drawn", "presented", // i18n: not shown (the log)
];

/// `stage`, a step of a window's start, as the log may say it.
pub fn stage_word(stage: &str) -> Word {
    Word(STAGES.iter().find(|known| **known == stage).copied().unwrap_or("another step")) // i18n: not shown (the log)
}

/// `said`, as the service's log says it of a window that did not come up: where its own thread is and after which step of its start, what
/// it waits for, its turns, how long nothing moved and how long it was not run.
pub fn stood(said: Option<&Stands>) -> (Word, Word, u32, u64, u64, u64) {
    let Some(s) = said else { return (Word("not known"), Word("not known"), 0, 0, 0, 0) }; // i18n: not shown (the log)
    (Word(s.place.said()), stage_word(&s.stage), s.waits.unwrap_or_default(), s.turns, s.still_ms, s.frozen_ms)
}

fn word_file() -> Option<&'static std::path::Path> {
    static FILE: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    FILE.get_or_init(|| std::env::var_os("ORBITERS_TEST_WINDOW").filter(|_| cfg!(debug_assertions)).map(Into::into)).as_deref()
}

/// Whether this app was started to go wrong ([`test_word`]).
pub fn may_go_wrong() -> bool {
    word_file().is_some()
}

/// A development build's window made to go wrong: `ORBITERS_TEST_WINDOW=<file>`, whose word says how, and a number after it how many windows
/// do, one after the other (one, without). Each takes one, so that the next windows are well: `stopped` (none of it runs), `fail` (it ends), `card` (it ends, unless it
/// draws without the graphics card), `silent` (it never links), `start` (its start stops), `small` (minimized before its first frame), `turn`
/// and `leave` (stuck before a frame, and as it closes), `taken` (its graphics device is taken away, as by a driver that resets the card); `app`: the whole app ends as it starts. A release build never reads it.
pub fn test_word(word: &str) -> bool {
    let Some(file) = word_file() else { return false };
    let Ok(said) = std::fs::read_to_string(file) else { return false };
    let mut said = said.split_whitespace();
    if said.next() != Some(word) {
        return false;
    }
    match said.next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(1) {
        0 | 1 => std::fs::remove_file(file).is_ok(),
        n => std::fs::write(file, format!("{word} {}", n - 1)).is_ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn there(turns: u64, still_s: u64, frozen_s: u64) -> Stands {
        Stands { drew: true, turns, still_ms: still_s * 1000, frozen_ms: frozen_s * 1000, place: Place::Graphics, ..Stands::default() }
    }

    fn said(since: u64, s: &Stands) -> Verdict {
        judge(S(since), S(1), Some(s))
    }

    /// 59732, 59783, 59778: a window that hangs is ended and another opens.
    #[test]
    fn a_window_whose_thread_is_held_is_ended() {
        assert_eq!(said(9, &there(0, 9, 9)), Verdict::Wait);
        assert_eq!(said(10, &there(0, 10, 10)), Verdict::End(Why::Frozen));
        assert_eq!(said(45, &there(0, 45, 0)), Verdict::End(Why::Busy), "a thread that turns in a circle, or polls");
        assert_eq!(judge(S(20), S(20), None), Verdict::End(Why::Silent), "nothing of its process runs");
        assert_eq!(judge(S(40), S(20), Some(&there(0, 1, 1))), Verdict::End(Why::Silent));
        assert_eq!(said(20, &there(9, 0, 0)), Verdict::End(Why::NotShown), "frames nobody sees");
    }

    /// 59812: one frame took 17 s on a computer where everything waits for the disk.
    #[test]
    fn a_slow_window_is_waited_for() {
        assert_eq!(said(30, &there(0, 30, 2)), Verdict::Wait, "its thread gets the processor now and then");
        let start = Stands { still_ms: 17_000, frozen_ms: 17_000, ..Stands::default() };
        assert_eq!(said(30, &start), Verdict::Wait, "before the first frame its thread waits for others");
        assert_eq!(said(60, &Stands { still_ms: 45_000, ..start }), Verdict::End(Why::Start));
        assert_eq!(judge(S(19), S(19), None), Verdict::Wait);
        // 60006: a page of the program is being read (`WrPageIn`), again and again.
        let reads = Stands { counted: true, still_ms: 45_382, ..Stands::default() };
        assert_eq!(said(91, &reads), Verdict::Wait, "the disk is slow, the start goes on");
        assert_eq!(said(130, &Stands { still_ms: 120_000, ..reads.clone() }), Verdict::End(Why::Start));
        // 60104: its thread turned 803 times and no picture came.
        assert_eq!(said(91, &Stands { turns: 803, still_ms: 8614, ..reads }), Verdict::End(Why::Start), "past its start, and empty");
    }

    /// 60151 and ten more: a start that waits for a lock in the graphics driver was looked at for 45 s, and the one after it.
    #[test]
    fn a_start_is_given_up_early_only_when_its_whole_process_does_nothing() {
        let start = |still_s: u64, idle_s: u64| Stands { counted: true, still_ms: still_s * 1000, frozen_ms: still_s * 1000, idle_ms: idle_s * 1000, ..Stands::default() };
        assert_eq!(said(16, &start(15, 10)), Verdict::End(Why::Start));
        assert_eq!(said(16, &start(14, 14)), Verdict::Wait);
        assert_eq!(said(40, &start(40, 9)), Verdict::Wait, "something of it worked 9 s ago: 12 s of one step were seen on a busy computer");
        assert_eq!(said(45, &start(45, 0)), Verdict::End(Why::Start));
        assert_eq!(said(9, &Stands { drew: true, ..start(9, 9) }), Verdict::Wait);
        assert!(!never_links(S(14), S(14)) && never_links(S(15), S(10)) && !never_links(S(44), S(9)) && never_links(S(45), S(0)));
    }

    /// 60098 to 60104: a window that is refused a surface at every try is not looked at for 90 s; one that had drawn keeps its last frame
    /// and tries on (60032: no memory for a moment).
    #[test]
    fn a_window_never_given_a_surface_is_replaced_in_seconds() {
        let refused = |ms| Stands { counted: true, turns: 40, refused_ms: ms, ..Stands::default() };
        assert_eq!(said(6, &refused(5_000)), Verdict::Wait, "a driver that is late");
        assert_eq!(said(9, &refused(8_000)), Verdict::End(Why::NoSurface));
        assert_eq!(said(9, &Stands { drew: true, ..refused(8_000) }), Verdict::Wait);
    }

    /// 60172, 60173: the screen was locked while the app updated itself, and macOS showed no frame of the new window.
    #[test]
    fn a_window_no_one_can_see_is_there_unless_its_surface_is_refused() {
        let mac = Seen { shown: true, on_screen: true, covered: true, dialog: false, may_be_unseen: true };
        let turns = Some(S(1));
        assert!(is_up(turns, (0, 0), false, &mac, S(20)));
        assert!(!is_up(turns, (0, 0), false, &mac, S(5)), "its first frame may still come");
        assert!(!is_up(None, (0, 0), false, &mac, S(60)), "it does not turn");
        assert!(!is_up(Some(S(19)), (0, 0), false, &mac, S(20)), "it turned once and hangs since");
        assert!(!is_up(turns, (0, 0), true, &mac, S(60)), "refused a surface");
        assert!(!is_up(turns, (0, 0), false, &Seen { may_be_unseen: false, ..mac }, S(60)), "60104: Windows would have shown it");
    }

    /// Found beside 60666: the app opened again in the moment its window closes. That window was asked, and said that it was closed since.
    #[test]
    fn a_window_that_closes_as_the_app_is_opened_again_is_no_answer_to_it() {
        assert!(closed_before(false, Duration::from_millis(60)) && closed_before(true, S(9)));
        assert!(!closed_before(false, S(2)), "the person had a look at it");
    }

    #[test]
    fn a_new_window_that_was_asked_for_does_not_stay_behind_others() {
        assert!(!settled(true, 0, true, Duration::from_millis(100)) && settled(true, 2, true, S(1)) && settled(false, 0, true, Duration::ZERO));
        assert!(settled(true, 0, false, Duration::ZERO), "one nobody asked for stays where it is");
    }

    #[test]
    fn work_that_goes_on_and_what_is_not_saved_are_not_cut() {
        assert_eq!(said(600, &Stands { works: true, ..there(0, 600, 600) }), Verdict::Wait);
        let unsaved = |s| Stands { unsaved: true, ..there(0, s, s) };
        assert_eq!(said(59, &unsaved(59)), Verdict::Wait);
        assert_eq!(said(60, &unsaved(60)), Verdict::End(Why::Frozen));
    }

    #[test]
    fn a_window_that_is_up_or_was_closed_is_left_alone() {
        assert_eq!(said(1, &Stands { up: true, ..there(2, 0, 0) }), Verdict::Up);
        assert_eq!(said(100, &Stands { dialog: true, ..there(0, 100, 0) }), Verdict::Up, "Windows' file chooser is its own answer");
        let leaving = |before| Stands { leaving: Some(before), ..there(0, 3, 3) };
        assert_eq!(said(9, &leaving(false)), Verdict::Closed, "the person closed it meanwhile");
        assert_eq!((said(3, &leaving(true)), said(4, &leaving(true))), (Verdict::Wait, Verdict::End(Why::Leaving)));
    }
}
