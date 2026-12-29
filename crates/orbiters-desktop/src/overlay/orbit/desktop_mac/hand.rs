//! Click-through movie over the engine window. ScreenCaptureKit sees only
//! the window behind it, so even a fully opaque movie leaves all marks readable.
use super::super::{
    desk_shared::hand::{Card, Screen, Target},
    detect::Part,
};
use super::{
    game::Game,
    panel::{self, PanelWindow},
};
use crate::hand_player::{
    light::Lighting,
    mac_pipe::{Picture, Reader},
    quad5::Luma,
};
use egui::Rect;
use objc2::MainThreadMarker;
use std::time::Instant;

#[repr(C)]
struct Buffer {
    data: *const u8,
    height: usize,
    width: usize,
    stride: usize,
}

#[link(name = "Accelerate", kind = "framework")]
unsafe extern "C" {
    fn vImageMatrixMultiply_ARGB8888ToPlanar8(src: &Buffer, dst: &Buffer, weights: *const i16, divisor: i32, bias: *const i16, post: i32, flags: u32) -> isize;
    fn vImageGetPerspectiveWarp(src: &[[f32; 2]; 4], dst: &[[f32; 2]; 4], matrix: &mut [f32; 9], flags: u32) -> isize;
    fn vImagePerspectiveWarp_ARGB8888(
        src: &Buffer,
        dst: &Buffer,
        temp: *mut u8,
        matrix: &[f32; 9],
        interpolation: i32,
        background: *const u8,
        flags: u32,
    ) -> isize;
}

pub(super) fn find(target: Target, part: &Part<'_>) -> Option<Card> {
    let (width, height, stride) = (part.width as usize, part.height as usize, part.stride as usize);
    if width < 64 || height < 64 || stride < width * 4 || part.bgra.len() < stride.checked_mul(height)? {
        return None;
    }
    let mut image = Luma::new(width, height);
    let src = Buffer { data: part.bgra.as_ptr(), width, height, stride };
    let dst = Buffer { data: image.pixels.as_mut_ptr(), width, height, stride: width };
    // SAFETY: the cropped BGRA rows, including their stride, and the equally sized
    // one-byte destination are alive and disjoint for this synchronous call.
    if unsafe { vImageMatrixMultiply_ARGB8888ToPlanar8(&src, &dst, [19, 183, 54, 0].as_ptr(), 256, std::ptr::null(), 0, 0) } != 0 {
        return None;
    }
    Card::find(target, &image, part.bgra, stride)
}

#[derive(Default)]
pub(super) struct Surface {
    reader: Option<Reader>,
    target: Option<Target>,
    screen: Screen,
    panel: Option<PanelWindow>,
    previous: Option<(Picture, [[f32; 2]; 4])>,
    canvas: Vec<u8>,
    padded: Vec<u8>,
    light: Lighting,
}

impl Surface {
    pub fn follow(&mut self, game: &Game, launcher: u32, video: &str, session: u64, tag: Option<u8>) -> Target {
        let target = Target { session, window: game.window.id, client: game.client(), tag, recording: false };
        if self.reader.as_ref().is_none_or(|r| r.game != launcher || r.video != video || r.session != session) {
            *self = Self::default();
            self.reader = Reader::new(launcher, video, session).ok();
        }
        if self.target != Some(target) {
            self.cover();
            self.target = Some(target);
        }
        target
    }

    pub fn observe(&mut self, at: Instant, seen: Option<(Target, Card)>) {
        if let Some((_, card)) = seen.filter(|(target, _)| Some(*target) == self.target) {
            self.screen.seen(card, at);
        }
    }

    pub fn stop(&mut self) {
        if self.target.is_some() {
            *self = Self::default();
        }
    }

    pub fn cover(&mut self) {
        self.screen = Screen::default();
        self.hide();
    }

    fn hide(&mut self) {
        if let Some(panel) = &mut self.panel {
            panel.hide();
        }
    }

    pub fn visible(&self) -> Option<&PanelWindow> {
        self.panel.as_ref().filter(|w| w.shown())
    }

    /// Laid over what came into view after it.
    pub fn over(&self, game: &Game) {
        if let Some(window) = self.visible() {
            window.over_game(game);
        }
    }

    pub fn colour(&mut self, now: Instant, enabled: bool, strength: u8) -> Option<[u8; 3]> {
        self.light.emit(now, enabled && self.visible().is_some(), strength)
    }

    pub fn show(&mut self, mtm: MainThreadMarker, now: Instant, game: &Game, badge: Option<Rect>) {
        let Some((card, alpha)) = self.screen.visible(now) else { return self.hide() };
        let Some(frame) = self.reader.as_ref().and_then(Reader::latest) else { return self.hide() };
        let Some(rect) = card.bounds(game.client()) else { return self.hide() };
        let rects: Vec<_> = badge.into_iter().chain([rect]).collect();
        if panel::uncovering(&rects, game.client()).last() != Some(&true) {
            return self.hide();
        }
        let px = [rect.width() as u32, rect.height() as u32];
        if self.panel.as_ref().is_none_or(|w| w.px() != px) {
            self.panel = Some(PanelWindow::new(mtm, px, game.scale));
            self.previous = None;
        }
        let window = self.panel.as_mut().unwrap();
        let same = self.previous.as_ref().is_some_and(|(old, _)| old.same(&frame));
        self.light.adapt(now, card.room, false);
        if !same && matches!(frame, Picture::Movie(_)) {
            let (w, h, p) = frame.pixels();
            self.light.picture(now, p, w as usize, h as usize);
        }
        if !same || self.previous.as_ref().is_none_or(|(_, corners)| *corners != card.corners) {
            if !warp(&frame, card, rect, &mut self.canvas, &mut self.padded) {
                return self.hide();
            }
            window.picture(&self.canvas, [0, 0, px[0], px[1]]);
            self.previous = Some((frame, card.corners));
        }
        if window.place(game, [rect.left() as i32, rect.top() as i32], alpha, false) {
            window.over_game(game);
        }
    }
}

fn warp(frame: &Picture, card: Card, rect: Rect, canvas: &mut Vec<u8>, padded: &mut Vec<u8>) -> bool {
    let (w, h, bytes) = frame.pixels();
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || bytes.len() != w * h * 4 {
        return false;
    }
    // Fit without stretching. The unused bands must cover the printed tag too.
    let (sw, sh) = (w.max((h * 16 + 4) / 9), h.max((w * 9 + 8) / 16));
    let bytes = if (sw, sh) == (w, h) {
        bytes
    } else {
        padded.resize(sw * sh * 4, 0);
        for p in padded.chunks_exact_mut(4) {
            p.copy_from_slice(&[0, 0, 0, 255]);
        }
        for (i, row) in bytes.chunks_exact(w * 4).enumerate() {
            let start = ((i + (sh - h) / 2) * sw + (sw - w) / 2) * 4;
            padded[start..start + row.len()].copy_from_slice(row);
        }
        &padded[..]
    };
    let (width, height) = (rect.width() as usize, rect.height() as usize);
    canvas.resize(width * height * 4, 0);
    let src = Buffer { data: bytes.as_ptr(), width: sw, height: sh, stride: sw * 4 };
    let dst = Buffer { data: canvas.as_mut_ptr(), width, height, stride: width * 4 };
    // vImage counts from bottom left. The detector counts from top left.
    let from = [[0., sh as f32], [sw as f32, sh as f32], [sw as f32, 0.], [0., 0.]];
    let to = card.corners.map(|[x, y]| [x - rect.left(), rect.bottom() - y]);
    let mut matrix = [0.; 9];
    // SAFETY: vImage_PerpsectiveTransform consists of nine floats. Both
    // four-channel buffers cover the sizes given, with no overlapping bytes.
    unsafe {
        vImageGetPerspectiveWarp(&from, &to, &mut matrix, 0) == 0
            && vImagePerspectiveWarp_ARGB8888(&src, &dst, std::ptr::null_mut(), &matrix, 1, [0; 4].as_ptr(), 4) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand_player::still::Still;
    use std::sync::Arc;

    #[test]
    fn skewed_card_keeps_the_top_edge_and_transparent_outside() {
        let mut rgba = [244, 0, 0, 255].repeat(160 * 45);
        rgba.extend([0, 0, 244, 255].repeat(160 * 45));
        let frame = Picture::Poster(Arc::new(Still { width: 160, height: 90, rgba }));
        let card = Card { corners: [[40., 20.], [240., 40.], [230., 140.], [60., 120.]], room: None };
        let rect = card.bounds(egui::vec2(260., 180.)).unwrap();
        let mut canvas = Vec::new();
        assert!(warp(&frame, card, rect, &mut canvas, &mut Vec::new()));
        let pixel = |x: usize, y: usize| &canvas[(y * 200 + x) * 4..][..4];
        assert_eq!(pixel(165, 4)[3], 0);
        assert_eq!(pixel(25, 115)[3], 0);
        assert_eq!(pixel(34, 10), [244, 0, 0, 255]);
        assert_eq!(pixel(90, 90), [0, 0, 244, 255]);
    }
}
