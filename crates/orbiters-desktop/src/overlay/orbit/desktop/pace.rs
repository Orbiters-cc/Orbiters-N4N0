//! VRChat's frames on the desktop, a second at a time, for the flows that start by a low frame rate or a freeze (batch 1239): how many pictures
//! VRChat has handed to Windows, by the counters Windows' graphics kernel keeps of every program (`D3DKMTQueryStatistics`, gdi32: what the Task
//! Manager's graphics columns come from). Nothing is put into VRChat and nothing of its memory is read; the numbers are asked of Windows.
//!
//! Not by Windows Graphics Capture, which was here first: it hands over a picture at nearly every refresh of the screen, whether the window drew a new
//! one or not (a window presenting 0 a second was given 8, one presenting 15 was given 46), so a low rate or a freeze never showed.

use orbiters_core::locks::*;
use orbiters_n4n0_core::senses::{Meter, Second};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::s;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LUID};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

/// How often the counters are read: a freeze's length is right within this.
const LOOK: Duration = Duration::from_millis(25);
/// A program whose counters cannot be had is asked for again after this.
const AGAIN: Duration = Duration::from_secs(10);

/// `D3DKMT_QUERYSTATISTICS` (d3dkmthk.h) on 64 bits: which numbers, of which program on which graphics card, and the numbers.
#[repr(C)]
struct Query {
    kind: u32,
    card: LUID,
    program: HANDLE,
    result: [u32; 194],
    index: u32,
}
const _: () = assert!(std::mem::size_of::<Query>() == 808 && std::mem::offset_of!(Query, result) == 24 && std::mem::offset_of!(Query, index) == 800);

/// A program's packets on one engine of a card. Of its numbers, the packets of the software kind handed in: one for each picture presented, on the
/// screen or behind it, however much else the picture took (measured from 8 to 58 a second).
const ON_ENGINE: u32 = 6;
const PRESENTED: usize = 33;
/// A program's pictures that went to a screen without Windows composing them: never more than those presented.
const ON_SCREEN: u32 = 8;
const SHOWN: usize = 0;

type Ask = unsafe extern "system" fn(*mut Query) -> i32;

/// What is read of one program.
struct Counters {
    ask: Ask,
    program: HANDLE,
    /// The cards' engines and screens: (kind, card, index).
    places: Vec<(u32, LUID, u32)>,
}
// SAFETY: a process handle and a function's address, good on any thread.
unsafe impl Send for Counters {}

/// Why nothing is counted: the step and Windows' code. (A text of ours alone is "…" in the log: production 59984, 60001, 60054, 60078.)
struct NotCounted {
    step: &'static str,
    code: i32,
}

impl NotCounted {
    fn at(step: &'static str) -> impl Fn(windows::core::Error) -> Self {
        move |e| Self { step, code: e.code().0 }
    }

    /// Windows does not give these counters on this computer: VRChat's process is not opened to us (its anti-cheat, another program's
    /// protection, VRChat started as administrator), or no graphics card counts for it. The panel does without, and there is nothing to repair.
    fn refused(&self) -> bool {
        matches!(self.step, "program" | "counters") // i18n: not shown (the log)
    }
}

impl std::fmt::Display for NotCounted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({:#010X})", self.step, self.code)
    }
}

impl orbiters_core::app_log::Plain for NotCounted {
    fn plain(&self) -> String {
        self.to_string()
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: the handle this opened.
        let _ = unsafe { CloseHandle(self.program) };
    }
}

impl Counters {
    fn of(window: HWND) -> Result<Self, NotCounted> {
        let said = NotCounted::at;
        // SAFETY: plain queries; gdi32's export of this name has this signature (d3dkmthk.h), and the handle is closed with `Counters`.
        unsafe {
            let gdi = GetModuleHandleA(s!("gdi32.dll")).map_err(said("gdi32"))?; // i18n: not shown (the log)
            let ask = GetProcAddress(gdi, s!("D3DKMTQueryStatistics")).ok_or(NotCounted { step: "no counters", code: 0 })?; // i18n: not shown (the log)
            let ask: Ask = std::mem::transmute(ask);
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            // Windows gives these counters for this right only, not for the limited one.
            let program = OpenProcess(PROCESS_QUERY_INFORMATION, false, pid).map_err(said("program"))?; // i18n: not shown (the log)
            let mut counters = Self { ask, program, places: Vec::new() };
            let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(said("cards"))?; // i18n: not shown (the log)
            let cards: Vec<LUID> = (0..).map_while(|i| factory.EnumAdapters1(i).ok()).filter_map(|c| c.GetDesc1().ok()).map(|d| d.AdapterLuid).collect();
            let mut refused = 0;
            for card in cards {
                for kind in [ON_ENGINE, ON_SCREEN] {
                    for index in 0..64 {
                        match counters.read((kind, card, index)) {
                            Ok(_) => counters.places.push((kind, card, index)),
                            Err(code) => {
                                refused = code;
                                break;
                            }
                        }
                    }
                }
            }
            if !counters.places.iter().any(|p| p.0 == ON_ENGINE) {
                return Err(NotCounted { step: "counters", code: refused }); // i18n: not shown (the log)
            }
            Ok(counters)
        }
    }

    fn read(&self, (kind, card, index): (u32, LUID, u32)) -> Result<u32, i32> {
        let mut query = Query { kind, card, program: self.program, result: [0; 194], index };
        // SAFETY: the whole structure is this one's, of the size Windows writes.
        match unsafe { (self.ask)(&mut query) } {
            0 => Ok(query.result[if kind == ON_ENGINE { PRESENTED } else { SHOWN }]),
            code => Err(code),
        }
    }

    /// Presented and shown since the program began; none once Windows says nothing of it.
    fn now(&self) -> Option<(u32, u32)> {
        let sum = |of: u32| self.places.iter().filter(|p| p.0 == of).try_fold(0u32, |sum, p| Some(sum.wrapping_add(self.read(*p).ok()?)));
        Some((sum(ON_ENGINE)?, sum(ON_SCREEN)?))
    }
}

/// Turns the two counts into [`Second`]s.
#[derive(Default)]
struct Tally {
    meter: Meter,
    last: Option<u32>,
    /// Where both counts stood when they were last held against each other, and when.
    compared: Option<(f64, u32, u32)>,
    /// More pictures were on the screen than the program presented: on this computer the count means something else, and nothing is told by it.
    wrong: bool,
    /// A picture was counted.
    counted: bool,
    /// That nothing can be told was said.
    told: bool,
}

impl Tally {
    fn read(&mut self, at: f64, presented: u32, shown: u32) {
        if let Some(last) = self.last.replace(presented) {
            self.meter.frames(at, presented.wrapping_sub(last));
            self.counted |= presented != last;
        }
        match self.compared {
            Some((since, _, _)) if at - since < 1.0 => {}
            Some((_, p, s)) if shown.wrapping_sub(s) > presented.wrapping_sub(p).saturating_add(5) => self.wrong = true,
            _ => self.compared = Some((at, presented, shown)),
        }
    }

    /// The last second once it is over; `Some(None)`, once: the count is of no use here.
    fn take(&mut self, now: f64) -> Option<Option<Second>> {
        // VRChat on the screen draws all the time: a count that never began is one Windows does not keep here.
        if self.wrong || (!self.counted && now >= AGAIN.as_secs_f64()) {
            return (!std::mem::replace(&mut self.told, true)).then_some(None);
        }
        self.meter.take(now).map(Some)
    }
}

struct Follow {
    window: isize,
    began: Instant,
    tally: Arc<Mutex<Tally>>,
    /// No longer wanted, or the program is gone.
    over: Arc<AtomicBool>,
}

impl Follow {
    fn new(window: HWND) -> Result<Self, NotCounted> {
        let counters = Counters::of(window)?;
        let (began, tally, over) = (Instant::now(), Arc::new(Mutex::new(Tally::default())), Arc::new(AtomicBool::new(false)));
        let (counted, done) = (tally.clone(), over.clone());
        // Its own thread: the panels' loop may take longer over a turn than a frame lasts.
        std::thread::Builder::new()
            .name("vrchat-frames".into())
            .spawn(move || {
                while !done.load(Relaxed) {
                    let Some((presented, shown)) = counters.now() else { break };
                    counted.locked().read(began.elapsed().as_secs_f64(), presented, shown);
                    std::thread::sleep(LOOK);
                }
                done.store(true, Relaxed);
            })
            .map_err(|e| NotCounted { step: "thread", code: e.raw_os_error().unwrap_or_default() })?; // i18n: not shown (the log)
        Ok(Self { window: window.0 as isize, began, tally, over })
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        self.over.store(true, Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Pace {
    follow: Option<Follow>,
    failed: Option<Instant>,
}

impl Pace {
    /// `window`: VRChat's, on the screen, while its frames are wanted; its last second once it is over.
    /// `Some(None)`: Windows does not let them be counted, told again as often as it is asked.
    pub(super) fn turn(&mut self, window: Option<HWND>) -> Option<Option<Second>> {
        let Some(window) = window else {
            self.follow = None;
            return None;
        };
        if self.follow.as_ref().is_none_or(|f| f.window != window.0 as isize || f.over.load(Relaxed)) {
            self.follow = None;
            if self.failed.is_some_and(|t| t.elapsed() < AGAIN) {
                return None;
            }
            match Follow::new(window) {
                Ok(f) => (self.follow, self.failed) = (Some(f), None),
                Err(e) => {
                    if self.failed.replace(Instant::now()).is_none() {
                        if e.refused() {
                            orbiters_core::log_info!("VRChat's frames are not counted on the desktop, Windows refuses: {e}", e = e); // i18n: not shown (the log)
                        } else {
                            orbiters_core::log_warn!("VRChat's frames cannot be counted on the desktop: {e}", e = e); // i18n: not shown (the log)
                        }
                    }
                    return Some(None);
                }
            }
        }
        let f = self.follow.as_ref()?;
        // The first picture starts the count: a window that shows nothing new yet is no freeze.
        let now = f.began.elapsed().as_secs_f64();
        f.tally.locked().take(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_that_says_less_than_the_screen_shows_is_not_told() {
        // Forty looks a second, a picture every second look, for twelve seconds: 20 a second.
        let told = |presented: fn(u32) -> u32, shown: fn(u32) -> u32| {
            let mut tally = Tally::default();
            (0..480u32).filter_map(|i| { let at = f64::from(i) * 0.025; tally.read(at, presented(i), shown(i)); tally.take(at) }).collect::<Vec<_>>()
        };
        let composed = told(|i| 7 + i / 2, |_| 3);
        assert!(composed.len() >= 10 && composed.iter().all(|s| s.is_some_and(|s| s.frames * 1_000 / s.span_ms == 20 && s.longest_ms == 50)), "{composed:?}");
        assert_eq!(told(|i| 7 + i / 2, |i| i / 2), composed, "straight to the screen");
        assert_eq!(told(|i| (u32::MAX - 20).wrapping_add(i / 2), |_| 0), composed, "the count starts over at its end");
        assert_eq!(told(|i| i / 20, |i| i / 2), [None], "2 a second counted while 20 are shown");
        assert_eq!(told(|_| 7, |_| 0), [None], "never one counted is no freeze: said once, after ten seconds");
    }
}
