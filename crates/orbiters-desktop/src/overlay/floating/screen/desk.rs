//! The computer's own mouse, moved and pressed by the laser on its screen ([`super::mouse`]): through Windows' input, in the pixels of the
//! monitor shown, whatever the others are and however each is scaled.

use super::mouse::Act;
use super::source::{self, Source};

/// A monitor's place on the desktop, in its own pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Place {
    /// The pixel at `uv` (0 to 1 from the top left).
    pub fn pixel(&self, [u, v]: [f32; 2]) -> [i32; 2] {
        let on = |from: i32, long: i32, x: f32| from + ((x * long as f32) as i32).clamp(0, (long - 1).max(0));
        [on(self.left, self.width, u), on(self.top, self.height, v)]
    }

    /// `pixel` as Windows' input counts it over the `whole` desktop: 0 to 65535, its middle, so that rounding never lands beside it.
    fn counted(whole: &Place, [x, y]: [i32; 2]) -> [i32; 2] {
        let on = |x: i32, from: i32, long: i32| (((f64::from(x - from) + 0.5) * 65536.0) / f64::from(long.max(1))) as i32;
        [on(x, whole.left, whole.width), on(y, whole.top, whole.height)]
    }
}

/// The computer's mouse as the laser left it.
#[derive(Debug, Default)]
pub struct Hand {
    sent: Option<[i32; 2]>,
    /// Where the laser points, put there or not.
    meant: Option<[i32; 2]>,
    /// Turns in a row the pointer was found elsewhere.
    elsewhere: u8,
    /// Our press of the left button is not let go yet.
    down: bool,
}

/// The pointer this far from where it was put (pixels) was moved by something else: the person's own mouse.
const MOVED: i32 = 3;

impl Hand {
    /// Someone else moved the pointer since it was put somewhere: `now` is where it is. Seen twice in a row, as Windows moves it a little
    /// after it is told to.
    fn moved(&mut self, now: Option<[i32; 2]>) -> bool {
        let off = self.sent.zip(now).is_some_and(|(s, n)| (s[0] - n[0]).abs().max((s[1] - n[1]).abs()) > MOVED);
        self.elsewhere = if off { self.elsewhere.saturating_add(1) } else { 0 };
        if self.elsewhere >= 2 {
            self.sent = None;
            self.elsewhere = 0;
            return true;
        }
        false
    }

    /// Whether the person's own mouse moved since the last turn.
    pub fn taken_over(&mut self) -> bool {
        self.sent.is_some() && self.moved(windows_of::cursor())
    }

    /// Does `acts` on what shows (`shown`), at `place`. On a window lying under another, pointing does nothing; a press brings it to the front
    /// first, and is dropped where it would still fall on another. Returns whether Windows kept a press from the program under it.
    pub fn act(&mut self, shown: Source, place: &Place, acts: &[Act]) -> bool {
        if acts.is_empty() {
            return false;
        }
        let mut refused = false;
        let mut told = Vec::with_capacity(acts.len() + 1);
        for act in acts {
            match *act {
                Act::Move(uv) => {
                    let at = place.pixel(uv);
                    self.meant = Some(at);
                    if self.sent != Some(at) && (self.down || source::on_top(shown, at)) {
                        self.sent = Some(at);
                        self.elsewhere = 0;
                        told.push(windows_of::Told::To(at));
                    }
                }
                Act::Left(down) => {
                    if down {
                        if !self.reach(shown, &mut told) {
                            continue;
                        }
                        refused |= source::refuses(self.meant);
                    }
                    if down || self.down {
                        told.push(windows_of::Told::Left(down));
                    }
                    self.down = down;
                }
                Act::Right => {
                    if self.reach(shown, &mut told) {
                        refused |= source::refuses(self.meant);
                        told.extend([windows_of::Told::Right(true), windows_of::Told::Right(false)]);
                    }
                }
                Act::Wheel(_) | Act::Across(_) if !self.meant.is_some_and(|at| self.sent == Some(at) && source::on_top(shown, at)) => {}
                Act::Wheel(by) => told.push(windows_of::Told::Wheel(by)),
                Act::Across(by) => told.push(windows_of::Told::Across(by)),
            }
        }
        windows_of::tell(&told);
        refused
    }

    /// Nothing stays pressed.
    pub fn let_go(&mut self) {
        if std::mem::take(&mut self.down) {
            windows_of::tell(&[windows_of::Told::Left(false)]);
        }
    }

    /// A press at the place meant will fall on `shown`, brought to the front if another window is over it.
    fn reach(&mut self, shown: Source, told: &mut Vec<windows_of::Told>) -> bool {
        let Some(at) = self.meant else { return false };
        if !source::on_top(shown, at) {
            source::bring(shown);
            if !source::on_top(shown, at) {
                return false;
            }
        }
        if self.sent != Some(at) {
            self.sent = Some(at);
            self.elsewhere = 0;
            told.push(windows_of::Told::To(at));
        }
        true
    }
}

impl Drop for Hand {
    /// A button never stays down behind the screen.
    fn drop(&mut self) {
        self.let_go();
    }
}

#[cfg(windows)]
pub use windows_of::{place, RealPixels};

#[cfg(windows)]
mod windows_of {
    use super::Place;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Told {
        To([i32; 2]),
        Left(bool),
        Right(bool),
        Wheel(i32),
        Across(i32),
    }

    /// While it lives this thread counts in real pixels, whatever the process does.
    pub struct RealPixels(DPI_AWARENESS_CONTEXT);

    impl RealPixels {
        pub fn here() -> Self {
            // SAFETY: a plain setting of this thread, put back when this is dropped.
            Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
        }
    }

    impl Drop for RealPixels {
        fn drop(&mut self) {
            if !self.0 .0.is_null() {
                // SAFETY: what this thread had before.
                unsafe { SetThreadDpiAwarenessContext(self.0) };
            }
        }
    }

    pub fn place(monitor: HMONITOR) -> Option<Place> {
        let _real = RealPixels::here();
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: a valid output; a monitor that is gone only fails.
        let there = unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool();
        let r = info.rcMonitor;
        (there && r.right > r.left && r.bottom > r.top).then_some(Place { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top })
    }

    pub fn cursor() -> Option<[i32; 2]> {
        let _real = RealPixels::here();
        let mut at = POINT::default();
        // SAFETY: a valid output.
        unsafe { GetCursorPos(&mut at) }.ok()?;
        Some([at.x, at.y])
    }

    pub fn tell(told: &[Told]) {
        if told.is_empty() {
            return;
        }
        let _real = RealPixels::here();
        // SAFETY: plain queries.
        let (whole, swapped) = unsafe {
            let of = |what| GetSystemMetrics(what);
            (Place { left: of(SM_XVIRTUALSCREEN), top: of(SM_YVIRTUALSCREEN), width: of(SM_CXVIRTUALSCREEN), height: of(SM_CYVIRTUALSCREEN) }, of(SM_SWAPBUTTON) != 0)
        };
        let inputs: Vec<INPUT> = told
            .iter()
            .map(|t| {
                let mut mi = MOUSEINPUT::default();
                // Windows' input names the buttons by their place: with them swapped, the main one is the right one.
                let button = |main: bool, down: bool| match (main != swapped, down) {
                    (true, true) => MOUSEEVENTF_LEFTDOWN,
                    (true, false) => MOUSEEVENTF_LEFTUP,
                    (false, true) => MOUSEEVENTF_RIGHTDOWN,
                    (false, false) => MOUSEEVENTF_RIGHTUP,
                };
                mi.dwFlags = match *t {
                    Told::To(at) => {
                        [mi.dx, mi.dy] = Place::counted(&whole, at);
                        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK
                    }
                    Told::Left(down) => button(true, down),
                    Told::Right(down) => button(false, down),
                    Told::Wheel(by) => {
                        mi.mouseData = by as u32;
                        MOUSEEVENTF_WHEEL
                    }
                    Told::Across(by) => {
                        mi.mouseData = by as u32;
                        MOUSEEVENTF_HWHEEL
                    }
                };
                INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }
            })
            .collect();
        // SAFETY: whole, valid mouse inputs.
        unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    }
}

/// Off Windows the screen is not offered ([`super::OFFERED`]).
#[cfg(not(windows))]
mod windows_of {
    #[derive(Clone, Copy, Debug, PartialEq)]
    #[allow(dead_code)]
    pub enum Told {
        To([i32; 2]),
        Left(bool),
        Right(bool),
        Wheel(i32),
        Across(i32),
    }

    pub fn cursor() -> Option<[i32; 2]> {
        None
    }

    pub fn tell(_told: &[Told]) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pixel_of_every_monitor_is_reached() {
        // One of 3840 to the left of the main one, one higher than it to the right.
        let whole = Place { left: -3840, top: -600, width: 3840 + 2560 + 1920, height: 2160 + 600 };
        for place in [Place { left: -3840, top: 0, width: 3840, height: 2160 }, Place { left: 0, top: 0, width: 2560, height: 1440 }, Place { left: 2560, top: -600, width: 1920, height: 1080 }] {
            assert_eq!(place.pixel([0.0, 0.0]), [place.left, place.top]);
            assert_eq!(place.pixel([1.0, 1.0]), [place.left + place.width - 1, place.top + place.height - 1]);
            for i in 0..=1000 {
                let at = place.pixel([i as f32 / 1000.0; 2]);
                let [x, y] = Place::counted(&whole, at);
                assert!((0..=65535).contains(&x) && (0..=65535).contains(&y));
                // As Windows turns it back.
                let back = [whole.left + (i64::from(x) * i64::from(whole.width) / 65536) as i32, whole.top + (i64::from(y) * i64::from(whole.height) / 65536) as i32];
                assert_eq!(back, at);
            }
        }
    }

    #[test]
    fn the_person_s_own_mouse_is_told_from_the_laser_s() {
        let mut hand = Hand { sent: Some([100, 100]), ..Default::default() };
        assert!(!hand.moved(Some([102, 99])) && !hand.moved(Some([101, 100])), "where it was put, or nearly");
        assert!(!hand.moved(Some([160, 100])), "once: it may be on its way");
        assert!(!hand.moved(Some([100, 100])));
        assert!(!hand.moved(Some([160, 100])) && hand.moved(Some([170, 100])));
        assert!(!hand.moved(Some([300, 100])) && !hand.moved(Some([300, 100])), "said once");
    }
}
