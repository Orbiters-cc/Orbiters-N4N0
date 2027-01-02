//! The two ends of the menu that stands in the room (batch 1332): a short bar beside its left and right edges comes up as a hand comes near, and says that it
//! can be taken there. Taken at both, it grows, shrinks and turns with the hands ([`super::super::standalone::stretch`]).

use super::layout::SORT_ORDER;
use crate::overlay::floating::screen::Told;
use crate::overlay::floating::space::{self, Follow, Quad, V3};
use crate::overlay::orbit::standalone::stretch::{to_an_end, End};
use crate::overlay::room::On;
use crate::overlay::{slots, Presenter};
use egui::Color32;
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::anim::Spring;
use std::time::{Duration, Instant};

/// A hand this near an end takes the menu there, its laser on it or not.
pub(super) const TAKES_M: f32 = 0.10;
/// From here on the bar comes up.
const SEEN_M: f32 = 0.22;
/// How far past the edge it stands, and how large it is.
const PAST_M: f32 = 0.018;
const WIDE_M: f32 = 0.011;
const PX: [u32; 2] = [16, 160];
/// How long SteamVR is left alone after it refused one.
const AGAIN: Duration = Duration::from_secs(5);

/// The left and the right end of the menu standing at `frame`, of the parts it shows.
pub(super) fn lies(frame: &Matrix34, parts: impl Iterator<Item = Quad>) -> Option<[End; 2]> {
    let back = space::inverse(frame);
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    // For each side, how far it reaches there on the menu's plane, and the part that does.
    let mut out: [Option<(f32, Quad)>; 2] = [None; 2];
    for q in parts.filter(|q| q.width > 0.0) {
        let on = space::compose(&back, &q.transform);
        let (at, across, up) = (space::position(&on), space::axis(&on, 0), space::axis(&on, 1));
        let tall = (up[1] * q.height).abs() * 0.5;
        (low, high) = (low.min(at[1] - tall), high.max(at[1] + tall));
        for (side, sign) in [-1.0, 1.0].into_iter().enumerate() {
            let reach = sign * at[0] + across[0].abs() * q.width * 0.5;
            if out[side].is_none_or(|(most, _)| reach > most) {
                out[side] = Some((reach, q));
            }
        }
    }
    let end = |side: usize| {
        let (_, q) = out[side]?;
        let edge = [if side == 0 { -0.5 } else { 0.5 } * q.width, 0.0, 0.0];
        let up = space::axis(&q.transform, 1);
        let from = space::apply(&q.transform, edge);
        // Along that edge to halfway up the menu.
        let rise = ((low + high) * 0.5 - space::apply(&back, from)[1]) / space::dot(up, space::axis(frame, 1)).max(0.5);
        let mut at = q.transform;
        let to = space::add(from, space::scale(up, rise));
        (0..3).for_each(|i| at.m[i][3] = to[i]);
        Some(End { at, half: (high - low) * 0.5 })
    };
    Some([end(0)?, end(1)?])
}

/// How much each end's bar shows for the hands where they are, and which hands are at an end.
pub(super) fn near(hands: [Option<V3>; 2], ends: &[End; 2]) -> ([f32; 2], [bool; 2]) {
    let (mut shows, mut takes) = ([0.0f32; 2], [false; 2]);
    for (h, hand) in hands.into_iter().enumerate() {
        let Some((end, far)) = hand.map(|hand| to_an_end(hand, ends)) else { continue };
        takes[h] = far <= TAKES_M;
        shows[end] = shows[end].max(((SEEN_M - far) / (SEEN_M - TAKES_M)).clamp(0.0, 1.0));
    }
    (shows, takes)
}

/// The bars' overlays, made when a hand first comes near.
#[derive(Default)]
pub(super) struct Ends {
    made: Option<[vr::OverlayHandle; 2]>,
    refused: Option<Instant>,
    told: [Told; 2],
    fade: [Option<Follow>; 2],
    alpha: [f32; 2],
    painted: Option<(Color32, bool)>,
}

impl Ends {
    /// A turn: each bar as much there as `shows` says, beside the menu's `ends`. `held`: they light up.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn turn(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, key: &str, ends: &[End; 2], shows: [f32; 2], held: bool, accent: Color32, on: On, now: Instant, dt: f32) {
        let wanted = shows.iter().any(|s| *s > 0.0);
        if !wanted && self.alpha == [0.0; 2] {
            return;
        }
        if self.made.is_none() {
            if !wanted || self.refused.is_some_and(|t| now.saturating_duration_since(t) < AGAIN) {
                return;
            }
            self.made = self.make(overlay, key);
            if self.made.is_none() {
                self.refused = Some(now);
                return;
            }
        }
        let Some(made) = self.made else { return };
        if self.painted.replace((accent, held)) != Some((accent, held)) {
            let picture = paint(accent, held);
            made.iter().for_each(|h| presenter.show(overlay, *h, &picture, PX[0], PX[1]));
        }
        let tall = WIDE_M * PX[1] as f32 / PX[0] as f32;
        for (end, x) in [-PAST_M, PAST_M].into_iter().enumerate() {
            let fade = self.fade[end].get_or_insert(Follow::at(0.0));
            fade.step(shows[end], dt, Spring::SNAPPY);
            let alpha = if fade.value < 0.01 && shows[end] == 0.0 { 0.0 } else { fade.value.clamp(0.0, 1.0) };
            let lies = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 0.0, 0.0]);
            if alpha > 0.0 {
                self.told[end].tell_on(overlay, made[end], &Quad { transform: space::compose(&ends[end].at, &lies), width: WIDE_M, height: tall }, on);
            }
            if (alpha - self.alpha[end]).abs() >= 0.01 || (alpha == 0.0) != (self.alpha[end] == 0.0) {
                let _ = overlay.set_alpha(made[end], alpha);
                if (alpha == 0.0) != (self.alpha[end] == 0.0) {
                    let _ = if alpha > 0.0 { overlay.show(made[end]) } else { overlay.hide(made[end]) };
                }
                self.alpha[end] = alpha;
            }
        }
    }

    fn make(&self, overlay: &vr::Overlay, key: &str) -> Option<[vr::OverlayHandle; 2]> {
        let mut made = Vec::new();
        for side in ["left", "right"] {
            match slots::create(overlay, &format!("{key}.end.{side}"), &format!("Orbiters menu's {side} end")) { // i18n: not shown (an overlay's name in SteamVR)
                Ok(handle) => {
                    let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, true);
                    let _ = overlay.set_sort_order(handle, SORT_ORDER + 1);
                    let _ = overlay.set_alpha(handle, 0.0);
                    made.push(handle);
                }
                Err(_) => {
                    made.iter().for_each(|h| drop(overlay.destroy(*h)));
                    return None;
                }
            }
        }
        Some([made[0], made[1]])
    }

    /// Gone at once, and their overlays given back.
    pub(super) fn destroy(&mut self, overlay: &vr::Overlay, presenter: Option<&mut Presenter>) {
        let made = self.made.take();
        if let Some(presenter) = presenter {
            made.iter().flatten().for_each(|h| presenter.forget(*h));
        }
        made.iter().flatten().for_each(|h| drop(overlay.destroy(*h)));
        *self = Self::default();
    }
}

/// A round-ended bar, a dark line about it, in `accent` once it is held and light until then; premultiplied.
fn paint(accent: Color32, held: bool) -> Vec<u8> {
    let [w, h] = PX.map(|v| v as f32);
    let fill = if held { accent } else { Color32::from_rgb(236, 240, 244) };
    let r = w * 0.5;
    let mut out = Vec::with_capacity((PX[0] * PX[1] * 4) as usize);
    for y in 0..PX[1] {
        for x in 0..PX[0] {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let far = (x - r).hypot(y - y.clamp(r, h - r));
            let (all, inside) = ((r - far).clamp(0.0, 1.0), (r - 3.0 - far).clamp(0.0, 1.0));
            let dark = all * (1.0 - inside) * 0.7;
            let mix = |c: u8, d: f32| (c as f32 * inside + d * dark).round() as u8;
            out.extend([mix(fill.r(), 14.0), mix(fill.g(), 18.0), mix(fill.b(), 24.0), ((inside + dark) * 255.0).round() as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_comes_up_at_the_end_a_hand_comes_to() {
        let frame = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.4, -0.9]);
        let part = |x: f32, width: f32| Quad { transform: space::compose(&frame, &space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, 0.0, 0.01])), width, height: 0.4 };
        let all = lies(&frame, [part(0.0, 0.6), part(0.45, 0.2), part(3.0, 0.0)].into_iter()).unwrap();
        assert!([[-0.3, 1.4, -0.89], [0.55, 1.4, -0.89]].iter().zip(&all).all(|(a, b)| space::length(space::sub(*a, space::position(&b.at))) < 1e-4 && (b.half - 0.2).abs() < 1e-4), "{all:?}");
        let (shows, takes) = near([Some([-0.3, 1.5, -0.88]), Some([0.3, 1.4, -0.3])], &all);
        assert_eq!((shows, takes), ([1.0, 0.0], [true, false]));
        let (shows, takes) = near([None, Some([0.55, 1.4, -0.73])], &all);
        assert!(shows[0] == 0.0 && shows[1] > 0.4 && shows[1] < 0.6 && takes == [false; 2], "{shows:?}");
    }

    /// The side tiles are turned towards the person and stand before the page: the bar is beside them there, not behind them on the page's plane (seen in the
    /// sandbox, 2027-01-01).
    #[test]
    fn an_end_turned_towards_the_person_has_its_bar_beside_it() {
        let frame = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.4, -0.9]);
        let page = Quad { transform: frame, width: 0.8, height: 0.5 };
        let (s, c) = 0.5f32.sin_cos();
        let tiles = Quad { transform: space::from_axes([c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c], [-0.55, 1.5, -0.8]), width: 0.2, height: 0.1 };
        let [left, right] = lies(&frame, [page, tiles].into_iter()).unwrap();
        let edge = [-0.55 - 0.1 * c, 1.4, -0.8 + 0.1 * s];
        assert!(space::length(space::sub(edge, space::position(&left.at))) < 1e-4, "{left:?}");
        assert!(space::length(space::sub([0.4, 1.4, -0.9], space::position(&right.at))) < 1e-4, "{right:?}");
        assert!(space::axis(&left.at, 0)[2] < -0.4, "as the tiles lie");
    }

    #[test]
    fn its_picture_is_round_and_lights_up_when_held() {
        let accent = Color32::from_rgb(0, 218, 109);
        let at = |p: &[u8], x: u32, y: u32| -> [u8; 4] { p[((y * PX[0] + x) * 4) as usize..][..4].try_into().unwrap() };
        let (free, held) = (paint(accent, false), paint(accent, true));
        assert_eq!(at(&free, 0, 0), [0; 4]);
        assert_eq!(at(&free, 8, 80), [236, 240, 244, 255]);
        assert_eq!(at(&held, 8, 80), [0, 218, 109, 255]);
    }
}
