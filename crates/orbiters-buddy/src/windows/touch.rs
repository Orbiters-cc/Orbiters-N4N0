//! What is pressed on it beside a game, where nobody looks where the pointer is: a window with nothing to see, cut to the figure's
//! shape. Windows itself brings it the clicks on the figure, and lets every other one through to what is under it. While the person
//! holds the figure it is a square round the pointer, so that a quick hand does not lose it.
use super::window;
use crate::buddy::Buddy;
use crate::draw::{extent, shot};
use crate::world::{P, p};
use orbiters_character::player::Player;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Its shape is taken anew this often: it goes along with the figure meanwhile.
const CUT_EVERY: Duration = Duration::from_millis(250);
/// How fine that is, and how far the square round the pointer goes to each side, hip heights.
const CELL: f32 = 0.12;
const HELD: f32 = 3.0;

pub struct Touch {
    w: HWND,
    /// Its left upper corner and its size; and what it was cut to, and when.
    at: [i32; 4],
    cut: Vec<[i32; 4]>,
    since: Option<Instant>,
    shown: bool,
}
impl Touch {
    pub fn new() -> Self {
        Self { w: window(false), at: [0; 4], cut: vec![], since: None, shown: false }
    }
    pub fn window(&self) -> HWND {
        self.w
    }
    /// Where the figure is now, or the pointer that holds it.
    pub fn follows(&mut self, b: &Buddy, player: &Player, held: Option<P>) {
        let h = b.size.hip;
        if let Some(q) = held {
            let side = (HELD * h) as i32;
            if !self.cut.is_empty() {
                self.cut.clear();
                unsafe { SetWindowRgn(self.w, null_mut(), 0) };
            }
            self.since = None;
            return self.goes([q.x as i32 - side, q.y as i32 - side, 2 * side, 2 * side]);
        }
        let (corner, _) = shot(b.drawn(), b.base(), player.rig.body.height);
        let size = extent(b.drawn()).map(|n| n as i32);
        if self.since.is_none_or(|s| s.elapsed() >= CUT_EVERY) {
            self.since = Some(Instant::now());
            // (On its way out of the app's window it takes no hand.)
            let limbs = if b.is_big() { vec![] } else { b.limbs(player) };
            let cut = shape(&limbs, corner, size, (CELL * h).max(4.0) as i32);
            if cut.is_empty() {
                self.hides();
            } else if cut != self.cut {
                cuts(self.w, &cut);
            }
            self.cut = cut;
        }
        if !self.cut.is_empty() {
            self.goes([corner[0], corner[1], size[0], size[1]]);
        }
    }
    /// Over the taskbar again, which comes to the front when it is used.
    pub fn rises(&self) {
        if self.shown {
            unsafe { SetWindowPos(self.w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    }
    fn goes(&mut self, to: [i32; 4]) {
        if to != self.at || !self.shown {
            let show = if self.shown { SWP_NOZORDER } else { SWP_SHOWWINDOW };
            unsafe { SetWindowPos(self.w, HWND_TOPMOST, to[0], to[1], to[2], to[3], SWP_NOACTIVATE | SWP_NOREDRAW | show) };
            (self.at, self.shown) = (to, true);
        }
    }
    fn hides(&mut self) {
        if std::mem::take(&mut self.shown) {
            unsafe { ShowWindow(self.w, SW_HIDE) };
        }
    }
}
impl Drop for Touch {
    fn drop(&mut self) {
        // SAFETY: made in `new`, on this thread.
        unsafe { DestroyWindow(self.w) };
    }
}

/// The window is only there where these are: left, top, right, bottom, from its own corner.
fn cuts(w: HWND, to: &[[i32; 4]]) {
    let n = to.len() as i32;
    let ends = |k: usize| to.iter().map(move |q| q[k]);
    let bound = [ends(0).min(), ends(1).min(), ends(2).max(), ends(3).max()].map(Option::unwrap_or_default);
    // A RGNDATA: its header of 32 bytes, and the boxes.
    let mut data: Vec<i32> = vec![size_of::<RGNDATAHEADER>() as i32, RDH_RECTANGLES as i32, n, n * 16];
    data.extend(bound.iter().chain(to.iter().flatten()));
    // SAFETY: as many boxes as it says; the region is the window's from here on.
    unsafe {
        let region = ExtCreateRegion(null(), size_of_val(&data[..]) as u32, data.as_ptr().cast());
        if !region.is_null() && SetWindowRgn(w, region, 0) == 0 {
            DeleteObject(region);
        }
    }
}

/// The figure as boxes, a row at a time: where a place is within `wide` of one of its limbs.
fn shape(limbs: &[(P, P, f32)], corner: [i32; 2], size: [i32; 2], cell: i32) -> Vec<[i32; 4]> {
    let mut boxes: Vec<[i32; 4]> = vec![];
    if limbs.is_empty() {
        return boxes;
    }
    let half = cell as f32 * 0.5;
    for y in (0..size[1]).step_by(cell as usize) {
        let mut from = None;
        for x in (0..size[0] + cell).step_by(cell as usize) {
            let q = p((corner[0] + x) as f32 + half, (corner[1] + y) as f32 + half);
            let on = x < size[0] && limbs.iter().any(|l| crate::buddy::off_limb(*l, q) < half);
            match (on, from) {
                (true, None) => from = Some(x),
                (false, Some(x0)) => {
                    boxes.push([x0, y, x.min(size[0]), (y + cell).min(size[1])]);
                    from = None;
                }
                _ => {}
            }
        }
    }
    boxes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything of a limb is in it, and what is well beside it is not: that click is somebody else's.
    #[test]
    fn it_has_the_figures_shape() {
        let limbs = [(p(150.0, 100.0), p(150.0, 260.0), 14.0), (p(150.0, 120.0), p(210.0, 180.0), 8.0)];
        let (corner, size) = ([40, 20], [240, 300]);
        let boxes = shape(&limbs, corner, size, 9);
        let has = |q: P| boxes.iter().any(|b| ((b[0] + corner[0]) as f32..(b[2] + corner[0]) as f32).contains(&q.x) && ((b[1] + corner[1]) as f32..(b[3] + corner[1]) as f32).contains(&q.y));
        for l in limbs {
            for k in 0..=20 {
                let q = l.0 + (l.1 - l.0) * (k as f32 / 20.0);
                assert!(has(q) && has(q + p(l.2 * 0.7, 0.0)) && has(q - p(l.2 * 0.7, 0.0)), "{q:?}");
            }
        }
        for q in [p(110.0, 180.0), p(200.0, 230.0), p(150.0, 60.0), p(60.0, 30.0)] {
            assert!(!has(q), "{q:?}");
        }
        assert!(boxes.iter().all(|b| b[0] >= 0 && b[1] >= 0 && b[2] <= size[0] && b[3] <= size[1] && b[0] < b[2]));
        assert!(shape(&[], corner, size, 9).is_empty());
    }
}
