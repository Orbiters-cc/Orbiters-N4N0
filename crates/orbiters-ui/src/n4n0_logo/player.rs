//! One mark on screen, playing its [`Duo`]. At rest it is [`super::paint`]: nothing of an animation is kept then, and nothing asks
//! for a frame. While one plays, each frame is a small picture drawn anew ([`super::sheet`]).

use super::duos::Inks;
use super::sheet::{Sheet, P};
use super::{paint, Duo, VIEW};
use crate::theme;
use egui::{pos2, Color32, Painter, Pos2, Rect, TextureHandle, TextureOptions};
use std::time::Duration;

/// What the mark is told of each frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// The pointer, while it is over the mark or its name.
    pub over: Option<Pos2>,
    /// Less motion: no opening, and nothing moves under the pointer.
    pub still: bool,
    /// The window is not to be seen yet, or it is not this mark's turn: an opening stays at its beginning.
    pub waits: bool,
}

#[derive(Default)]
pub struct Player {
    duo: Duo,
    /// How far its opening is (seconds).
    opening: Option<f32>,
    /// Since the pointer came (seconds), and how far the hover is up.
    t: f32,
    k: f32,
    /// Where the pointer was last, in the mark's units.
    at: P,
    /// The frame before, and the longest that may lie between it and the next one (a hitch does not eat an animation).
    last: Option<f64>,
    gap: f32,
    drawn: Option<Drawn>,
}

/// The picture on screen, and what it is of.
struct Drawn {
    of: (Duo, Moment, [u32; 2], Inks),
    sheet: Sheet,
    texture: TextureHandle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Moment {
    Opening(f32),
    Hover { t: f32, k: f32, at: P },
}

const HITCH: f32 = 0.05;

impl Player {
    /// Plays its opening from the beginning, from the next frame on.
    pub fn open(&mut self) {
        self.opening = Some(0.0);
        (self.t, self.k, self.last) = (0.0, 0.0, None);
    }

    /// Whether something of it moves.
    pub fn is_playing(&self) -> bool {
        self.opening.is_some() || self.k > 0.0
    }

    /// Paints the mark into `rect`.
    pub fn show(&mut self, painter: &Painter, rect: Rect, duo: Duo, now: Now) {
        let ctx = painter.ctx().clone();
        let time = ctx.input(|i| i.time);
        // (The first frame of a hover shows it already.)
        let first = if self.opening.is_some() { 0.0 } else { 1.0 / 60.0 };
        let dt = self.last.map_or(first, |last| (time - last).max(0.0) as f32).min(self.gap.max(HITCH));
        self.gap = HITCH;
        self.duo = duo;
        let moment = if now.still { None } else { self.step(rect, now, dt) };
        let Some(moment) = moment else {
            *self = Self { duo, ..Self::default() };
            return paint(painter, rect, theme::mark());
        };
        self.last = Some(time);
        self.draw(painter, rect, moment);
        match moment {
            // (A window that is not to be seen is drawn again when it is.)
            Moment::Opening(_) if now.waits => {}
            Moment::Opening(_) => ctx.request_repaint(),
            Moment::Hover { t, k, .. } if k >= 1.0 => {
                let still = duo.still_for(t);
                if still <= 0.0 {
                    ctx.request_repaint();
                } else if still.is_finite() {
                    self.gap = still + HITCH;
                    ctx.request_repaint_after(Duration::from_secs_f32(still));
                }
            }
            Moment::Hover { .. } => ctx.request_repaint(),
        }
    }

    /// `dt` later: what is to be seen, unless it is the mark at rest.
    fn step(&mut self, rect: Rect, now: Now, dt: f32) -> Option<Moment> {
        if let Some(t) = self.opening {
            let t = if now.waits { t } else { t + dt };
            if t < self.duo.len() {
                self.opening = Some(t);
                return Some(Moment::Opening(t));
            }
            (self.opening, self.t, self.k) = (None, 0.0, 0.0);
        }
        if let Some(p) = now.over {
            let v = (p - rect.min) / rect.size();
            self.at = [v.x * VIEW.x, v.y * VIEW.y];
        }
        let (comes, goes) = self.duo.comes_and_goes();
        self.k = (self.k + if now.over.is_some() { dt / comes } else { -dt / goes }).clamp(0.0, 1.0);
        if self.k <= 0.0 {
            return None;
        }
        self.t += dt;
        // What has come to rest is one picture, however long the pointer stays.
        let t = if self.k >= 1.0 && self.duo.still_for(self.t) == f32::INFINITY { f32::MAX } else { self.t };
        Some(Moment::Hover { t, k: self.k, at: self.at })
    }

    fn draw(&mut self, painter: &Painter, rect: Rect, moment: Moment) {
        let ctx = painter.ctx();
        let ppp = ctx.pixels_per_point();
        let size = [rect.width(), rect.height()].map(|v| (v * ppp).round().clamp(1.0, 4096.0) as u32);
        let soft = !crate::retro::on() && !crate::cells::on();
        let of = (self.duo, moment, size, Inks::of(theme::mark(), soft));
        if self.drawn.as_ref().is_none_or(|d| d.of != of) {
            let before = self.drawn.take().filter(|d| d.of.0 == self.duo && d.sheet.is_for(size));
            let (mut sheet, texture) = match before {
                Some(d) => (d.sheet, Some(d.texture)),
                None => match Sheet::new(size, self.duo.reach()) {
                    Some(sheet) => (sheet, None),
                    None => return paint(painter, rect, theme::mark()),
                },
            };
            picture(&mut sheet, self.duo, &of.3, moment);
            let texture = match texture {
                Some(mut t) => {
                    // (Into the texture there is, rather than another one each frame.)
                    t.set_partial([0, 0], sheet.image(), TextureOptions::LINEAR);
                    t
                }
                None => ctx.load_texture("n4n0-logo-moves", sheet.image(), TextureOptions::LINEAR),
            };
            self.drawn = Some(Drawn { of, sheet, texture });
        }
        if let Some(d) = &self.drawn {
            painter.image(d.texture.id(), d.sheet.place(rect), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
}

fn picture(sheet: &mut Sheet, duo: Duo, inks: &Inks, moment: Moment) {
    sheet.clear();
    match moment {
        Moment::Opening(t) => duo.opening(sheet, inks, t),
        Moment::Hover { t, k, at } => duo.hover(sheet, inks, t, k, at),
    }
}

/// One moment of `duo` for a mark `mark` pixels large in `color`, with `room` pixels free on every side: its opening at `t`, or its
/// hover `t` seconds after the pointer came to `at` (in the mark's units) and `k` of the way up. For `examples/n4n0_logo_film.rs`.
pub fn still(duo: Duo, mark: [u32; 2], room: u32, color: Color32, t: f32, hover: Option<(f32, P)>) -> egui::ColorImage {
    let mut sheet = Sheet::new(mark, [room.saturating_sub(1) as f32 / mark[0] as f32; 4]).expect("a picture");
    let moment = hover.map_or(Moment::Opening(t), |(k, at)| Moment::Hover { t, k, at });
    picture(&mut sheet, duo, &Inks::of(color, true), moment);
    sheet.image()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{vec2, Context, RawInput};

    const INK: Color32 = Color32::from_rgb(0xe9, 0xe9, 0xf2);
    const MARK: [u32; 2] = [128, 112];
    const ROOM: u32 = 120;

    fn at_rest() -> egui::ColorImage {
        let mut sheet = Sheet::new(MARK, [(ROOM - 1) as f32 / MARK[0] as f32; 4]).unwrap();
        for (x, y, c) in super::super::rasterize(MARK[0], MARK[1], INK).pixels.iter().enumerate().map(|(i, c)| (i % MARK[0] as usize, i / MARK[0] as usize, c)) {
            let at = ((y + ROOM as usize) * sheet.map.width() as usize + x + ROOM as usize) * 4;
            sheet.map.data_mut()[at..at + 4].copy_from_slice(&c.to_array());
        }
        sheet.image()
    }

    /// How far two pictures are apart: the mean over the mark's own pixels, of 255.
    fn apart(a: &egui::ColorImage, b: &egui::ColorImage) -> f32 {
        assert_eq!(a.size, b.size);
        let sum: u64 = a.pixels.iter().zip(&b.pixels).flat_map(|(a, b)| a.to_array().into_iter().zip(b.to_array())).map(|(a, b)| u64::from(a.abs_diff(b))).sum();
        sum as f32 / (MARK[0] * MARK[1] * 4) as f32
    }

    /// An opening ends, and a hover begins and ends, on the mark at rest, wherever the pointer is; in between it is something else.
    #[test]
    fn every_duo_lands_on_the_mark() {
        let rest = at_rest();
        for duo in Duo::ALL {
            let end = still(duo, MARK, ROOM, INK, duo.len(), None);
            assert!(apart(&end, &rest) < 0.5, "{duo:?} ends {} from the mark", apart(&end, &rest));
            for (t, at) in [(0.7, [470.0, 411.0]), (3.3, [100.0, 700.0]), (0.1, [4000.0, 300.0])] {
                let none = still(duo, MARK, ROOM, INK, t, Some((0.0, at)));
                assert!(apart(&none, &rest) < 0.5, "{duo:?} hovers from {}", apart(&none, &rest));
            }
            assert!(apart(&still(duo, MARK, ROOM, INK, duo.len() * 0.4, None), &rest) > 5.0, "{duo:?} opens");
            assert!(apart(&still(duo, MARK, ROOM, INK, 0.45, Some((1.0, [300.0, 200.0]))), &rest) > 5.0, "{duo:?} hovers");
        }
    }

    /// The same moment is the same picture, whatever was drawn before it on the sheet.
    #[test]
    fn a_moment_is_one_picture() {
        for duo in Duo::ALL {
            let inks = Inks::of(INK, true);
            let mut sheet = Sheet::new(MARK, duo.reach()).unwrap();
            let moments = [Moment::Opening(0.3), Moment::Opening(0.9), Moment::Hover { t: 0.4, k: 0.6, at: [200.0, 300.0] }, Moment::Hover { t: 1.1, k: 1.0, at: [800.0, 100.0] }];
            let first = moments.map(|m| { picture(&mut sheet, duo, &inks, m); sheet.image() });
            for (m, first) in moments.into_iter().zip(first).rev() {
                picture(&mut sheet, duo, &inks, m);
                assert!(sheet.image() == first, "{duo:?} {m:?}");
            }
        }
    }

    /// Nothing is cut off: no animation comes to the edge of the room it says it needs.
    #[test]
    fn nothing_is_drawn_past_its_room() {
        for duo in Duo::ALL {
            let mut sheet = Sheet::new(MARK, duo.reach()).unwrap();
            let around = [[-600.0, -600.0], [470.0, -600.0], [1600.0, -600.0], [1600.0, 1500.0], [-600.0, 1500.0], [470.0, 411.0], [200.0, 180.0], [726.0, 638.0], [4000.0, 300.0]];
            let opening = (0..=60).map(|i| Moment::Opening(duo.len() * i as f32 / 60.0));
            let hovers = around.into_iter().flat_map(|at| (0..=30).map(move |i| Moment::Hover { t: i as f32 / 25.0, k: 1.0, at }));
            for m in opening.chain(hovers) {
                picture(&mut sheet, duo, &Inks::of(INK, true), m);
                let image = sheet.image();
                let [w, h] = image.size;
                let most = (0..w).flat_map(|x| [x, (h - 1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w - 1])).map(|i| image.pixels[i].a()).max();
                assert!(most <= Some(6), "{duo:?} {m:?}: {most:?} at the edge");
            }
        }
    }

    /// The greens and what lies beside them are told from the ground they are on, light or dark.
    #[test]
    fn the_greens_are_seen_on_a_light_ground_too() {
        let dark = Color32::from_rgb(0x18, 0x18, 0x1b);
        for (ink, ground) in [(INK, dark), (dark, Color32::from_rgb(0xf4, 0xf4, 0xf6))] {
            let of = |duo: Duo, t: f32| still(duo, MARK, ROOM, ink, t, None);
            // The pen's wet edge, before anything is dry.
            let seen: Vec<Color32> = of(Duo::InOneGo, 0.11).pixels.into_iter().filter(|c| c.a() == 255).collect();
            assert!(!seen.is_empty());
            for c in seen {
                assert!(crate::look::contrast(c, ground) >= 3.0, "{c:?} on {ground:?}");
            }
        }
    }

    #[test]
    fn what_is_not_known_is_typed() {
        assert_eq!(Duo::default(), Duo::Typed);
        for duo in Duo::ALL {
            assert_eq!(Duo::from_id(duo.id()), duo);
        }
        for other in ["", "Typed", "wave", "city block"] {
            assert_eq!(Duo::from_id(other), Duo::Typed, "{other:?}");
        }
    }

    struct Screen {
        ctx: Context,
        time: f64,
        player: Player,
    }

    impl Screen {
        fn new() -> Self {
            Self { ctx: Context::default(), time: 1.0, player: Player::default() }
        }

        /// A frame `dt` later: after how long the next one is asked for (seconds).
        fn frame(&mut self, duo: Duo, dt: f64, now: Now) -> f64 {
            self.time += dt;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0))), time: Some(self.time), ..Default::default() };
            let rect = Rect::from_min_size(pos2(60.0, 60.0), super::super::size_for_width(36.0));
            let (ctx, player) = (&self.ctx, &mut self.player);
            let mut out = ctx.run_ui(input, |ui| player.show(ui.painter(), rect, duo, now));
            out.textures_delta.clear();
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay.as_secs_f64()
        }

        fn settle(&mut self) {
            for _ in 0..4 {
                self.frame(Duo::Typed, 1.0, Now::default());
            }
        }
    }

    /// An opening plays once and leaves nothing: no frame is asked for after it, and none was before.
    #[test]
    fn an_opening_plays_once_and_then_nothing_asks_for_a_frame() {
        for duo in Duo::ALL {
            let mut s = Screen::new();
            s.settle();
            assert!(s.frame(duo, 1.0, Now::default()) > 60.0, "{duo:?} at rest");
            s.player.open();
            let waits = Now { waits: true, ..Default::default() };
            for _ in 0..5 {
                assert!(s.frame(duo, 1.0, waits) > 60.0 && s.player.is_playing(), "{duo:?} waits for the window without a frame");
            }
            let mut played = 0;
            while s.player.is_playing() {
                let next = s.frame(duo, 1.0 / 60.0, Now::default());
                assert!(next < 0.05 || !s.player.is_playing(), "{duo:?}: {next}");
                played += 1;
                assert!(played < 200);
            }
            assert!((played as f32 / 60.0 - duo.len()).abs() < 0.1, "{duo:?} took {played} frames");
            assert!(s.player.drawn.is_none(), "its picture is given back");
            assert!(s.frame(duo, 1.0, Now::default()) > 60.0, "{duo:?} after it");
        }
    }

    /// A hover asks for frames while something moves, leaves by itself, and with less motion there is neither.
    #[test]
    fn a_hover_leaves_and_less_motion_has_none() {
        for duo in Duo::ALL {
            let mut s = Screen::new();
            s.settle();
            let over = Now { over: Some(pos2(70.0, 70.0)), ..Default::default() };
            assert!(s.frame(duo, 5.0, over) < 0.05 && s.player.is_playing(), "{duo:?} answers at once");
            let mut last = 0.0;
            for _ in 0..90 {
                last = s.frame(duo, 1.0 / 60.0, over);
            }
            if matches!(duo, Duo::CityBlock | Duo::Typed) {
                assert!(last > 60.0, "{duo:?} has settled under a pointer that rests");
            }
            let mut left = 0;
            while s.player.is_playing() {
                s.frame(duo, 1.0 / 60.0, Now::default());
                left += 1;
                assert!(left < 60);
            }
            assert!(left > 12, "{duo:?} leaves softly: {left} frames");
            assert!(s.frame(duo, 1.0, Now::default()) > 60.0, "{duo:?} gone");
            s.player.open();
            assert!(s.frame(duo, 0.1, Now { still: true, ..over }) > 60.0 && !s.player.is_playing(), "{duo:?} with less motion");
        }
    }

    /// Under a pointer that stays the board turns again, though no frame was drawn while it stood.
    #[test]
    fn the_board_turns_again() {
        let mut s = Screen::new();
        s.settle();
        let over = Now { over: Some(pos2(70.0, 70.0)), ..Default::default() };
        let (mut waited, mut frames) = (0.0f64, 0);
        for _ in 0..200 {
            let next = s.frame(Duo::Departures, 1.0 / 60.0, over);
            if next > 0.1 {
                waited = next;
                break;
            }
            frames += 1;
        }
        assert!((0.8..2.6).contains(&waited) && frames > 40, "{waited} after {frames}");
        assert!(s.frame(Duo::Departures, waited, over) < 0.1, "it turns");
    }
}
