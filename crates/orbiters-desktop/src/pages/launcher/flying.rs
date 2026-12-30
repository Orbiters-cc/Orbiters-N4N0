//! What someone's row, chip or ball and their profile window show both, by name: the window grows out of the one and
//! goes back into it as one thing ([`orbiters_ui::shared`]). Whatever shows a person and opens their window draws them
//! through these, and [`super::person_card`] and [`super::modal`] draw the same names.

use super::{presence_dot, status_color, State};
use egui::{pos2, vec2, Color32, Id, Painter, Rect, TextureHandle};
use orbiters_core::launcher::{Friend, Look};
use orbiters_ui::shared::{Fit, Picture, Taking, Wash};
use orbiters_ui::{anim, theme, widgets};

/// Their face, without what lies around it.
pub(in crate::pages) const FACE: &str = "face";
/// Their icon frame around it.
pub(in crate::pages) const FRAME: &str = "frame";
/// Their status mark.
pub(in crate::pages) const DOT: &str = "dot";
pub(in crate::pages) const NAME: &str = "name";
/// The world they are in, or what is said instead.
pub(in crate::pages) const WHERE: &str = "where";
/// Their nameplate.
pub(in crate::pages) const PLATE: &str = "plate";
/// The picture (or the colour) at the top of their profile.
pub(in crate::pages) const BAND: &str = "band";

/// The person, wherever they are shown: a window whose row went goes back to another of theirs.
pub(in crate::pages) fn who(id: &str) -> Id {
    Id::unique(("orbiters-person", id))
}

/// How far a frame goes beyond a picture in a list, on each side, of the picture's own side.
const AROUND: f32 = 0.16;

/// [`super::person_picture`] in its parts.
pub(in crate::pages) fn person(t: &mut Taking, p: &Painter, rect: Rect, picture: Option<&TextureHandle>, frame: Option<&TextureHandle>, friend: &Friend, ring: Color32) {
    t.part(FACE, p, |p| face(p, rect, picture, frame.is_some(), friend));
    marks(t, p, rect, frame, friend, ring);
}

/// Their face alone in `rect`; `in_frame`: a frame is drawn around it.
pub(super) fn face(p: &Painter, rect: Rect, picture: Option<&TextureHandle>, in_frame: bool, friend: &Friend) -> Rect {
    orbiters_ui::retro::face(in_frame, || widgets::avatar(p, rect, picture, &friend.name));
    rect
}

/// What [`person`] draws around the face.
pub(super) fn around(p: &Painter, rect: Rect, frame: Option<&TextureHandle>, friend: &Friend, ring: Color32) {
    marks(&mut Taking::straight(), p, rect, frame, friend, ring);
}

fn marks(t: &mut Taking, p: &Painter, rect: Rect, frame: Option<&TextureHandle>, friend: &Friend, ring: Color32) {
    // Their icon frame (a VRChat decoration) around it.
    if let Some(frame) = frame {
        t.part(FRAME, p, |p| framed(p, frame, rect.expand(rect.width() * AROUND)));
    }
    let r = (rect.width() * 0.15).clamp(4.0, 9.0);
    let c = rect.right_bottom() - vec2(r * 0.95, r * 0.95);
    // In Retro the mark itself says the status, cut out of the picture: on a ring of its own colour it could not be seen.
    let (r, ring) = if orbiters_ui::retro::on() && ring == status_color(friend.status) { (r.min(7.5), theme::ink_900()) } else { (r, ring) };
    t.part(DOT, p, |p| dot(p, c, r, r + 2.5, ring, friend));
}

/// A status mark on its ground; returns the ground's square.
pub(super) fn dot(p: &Painter, c: egui::Pos2, r: f32, ground: f32, fill: Color32, friend: &Friend) -> Rect {
    p.circle_filled(c, ground, fill);
    presence_dot(p, c, r, friend);
    Rect::from_center_size(c, egui::Vec2::splat(2.0 * ground))
}

pub(super) fn framed(p: &Painter, frame: &TextureHandle, at: Rect) -> Rect {
    p.image(frame.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    at
}

/// A nameplate: as VRChat draws it, as high as the plate, at its right end, in its own proportions, thinning out to its
/// left under the words. (As a banner, over the whole row, it showed a part of it, enlarged.)
pub(super) fn nameplate(texture: &TextureHandle, radius: f32, strength: f32) -> Picture {
    let most = if orbiters_ui::retro::on() { 0.36 } else { 0.72 };
    Picture::new(texture.id(), texture.size_vec2(), Fit::End, [radius; 4]).shown(|k| strength * most * anim::ease::in_out((k / 0.8).min(1.0)))
}

/// What is behind a person's row or head: their nameplate, else their banner, else their banner's colour as a soft
/// wash, thinning out towards the left from `from`.
#[allow(clippy::too_many_arguments)]
pub(super) fn backdrop(t: &mut Taking, p: &Painter, rect: Rect, radius: f32, state: &mut State, look: &Look, from: f32, strength: f32) {
    let shows = move |k: f32| anim::ease::in_out(((k - from) / (1.0 - from).max(0.01)).clamp(0.0, 1.0));
    if let Some(texture) = state.picture(&look.nameplate) {
        t.picture(PLATE, p, rect, nameplate(&texture, radius, strength));
    } else if let Some(texture) = state.picture(&look.banner) {
        // (Under words all of one colour a picture keeps back.)
        let most = if orbiters_ui::retro::on() { 0.36 } else { 0.62 };
        t.picture(BAND, p, rect, Picture::new(texture.id(), texture.size_vec2(), Fit::Cover, [radius; 4]).shown(|k| strength * most * shows(k)));
    } else if let Some([r, g, b]) = look.banner_colour {
        let c = Color32::from_rgb(r, g, b);
        t.wash(BAND, p, rect, Wash::new([radius; 4], move |q| theme::alpha(c, 0.42 * strength * shows(q.x))));
    } else {
        return;
    }
    // (It covered the row's line: the rows with one looked unlike those without.)
    orbiters_ui::retro::over_card(p, rect, radius);
}

#[cfg(test)]
#[path = "flying_tests.rs"]
mod tests;
