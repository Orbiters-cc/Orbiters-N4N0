//! What a menu does as it closes in a headset (batch 1235): it burns, breaks into dust or dissolves into cells, once chosen; "None", the default,
//! is the menu disappearing as ever.
//!
//! The menu is closed the moment it is closed: its presses, its lasers and all that says it is up go at once. What plays is a picture of it, on
//! overlays of its own nothing points at ([`Closing`]): the textures SteamVR was showing, one for each plane the menu lay in ([`layout`]), drawn on
//! the GPU from the time since it closed ([`render`]). The menu's own overlays stay up only until the first of those pictures is there (some
//! milliseconds), so nothing blinks between the two; one that is not there in time is not waited for, and the menu disappears.
//! A menu that opens again takes its place back at once ([`Closing::end`]).
//!
//! Some of the effects are the New Year's fireworks ([`super::closing_fireworks`]): a menu closes into the one chosen, and on New Year's Day into each in
//! turn, whatever is chosen; as long as those are ready.
//!
//! What rode a hand rides it on: its owner says each turn where each part would be were it still open ([`Closing::follow`]), the picture goes
//! there, and what flies off it is drawn against that movement ([`moves`]).

#[cfg(windows)]
use crate::closing_look::render;
use crate::closing_look::{color_of, layout, length, moves};
#[cfg(windows)]
use super::closing_fireworks::{Fireworks, Sent, Stage};
use super::room::On;
use super::Presenter;
#[cfg(windows)]
use crate::space;
use crate::state::Snapshot;
use egui::{pos2, vec2, Pos2, Rect, Vec2};
use orbiters_core::settings::{ClosingEffect, Settings};
use orbiters_openvr::{self as vr, Matrix34};
use std::time::{Duration, Instant};

/// The first picture is waited for this long (with the menu's own still up, though closed): the card is busy, and there is no effect.
const FIRST_WITHIN: Duration = Duration::from_millis(70);
/// A picture that takes this long says the card has no time for it: the effect ends there.
const LATE: Duration = Duration::from_millis(150);
/// And for the fireworks, which first take over what the menu shows.
pub(super) const FIRST_FIREWORK_WITHIN: Duration = Duration::from_millis(180);

/// The effect chosen, in its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// Not the fireworks: "None" where one of those is chosen.
    pub effect: ClosingEffect,
    pub color: [u8; 3],
    /// Fireworks, whatever the effect: one of them is chosen, or it is New Year's Day.
    pub fireworks: bool,
    /// The one chosen, by its place ([`ClosingEffect::firework`]); none is each in turn, as that day has them.
    pub only: Option<usize>,
}

impl Look {
    /// What the settings ask for, or the day; none with "None" on any other day, and never with Reduce motion.
    pub fn of(snap: &Snapshot) -> Option<Self> {
        Self::on(&snap.settings, cfg!(windows) && snap.new_year().on)
    }

    fn on(settings: &Settings, new_year: bool) -> Option<Self> {
        let orbit = &settings.orbit;
        if settings.reduce_motion || (orbit.closing == ClosingEffect::None && !new_year) {
            return None;
        }
        let firework = orbit.closing.firework();
        Some(Self {
            effect: if firework.is_some() { ClosingEffect::None } else { orbit.closing },
            color: color_of(orbit),
            fireworks: new_year || firework.is_some(),
            only: firework.filter(|_| !new_year),
        })
    }
}

/// A part of the menu as SteamVR shows it.
#[derive(Clone, Debug)]
pub struct Part {
    pub handle: vr::OverlayHandle,
    pub at: Matrix34,
    pub width_m: f32,
    pub alpha: f32,
    /// The controller it rides.
    pub on: Option<u32>,
    /// Its tiles ([`pieces`]), for fireworks.
    pub pieces: Vec<[f32; 4]>,
}

/// What one of the parts shows, where its overlay's texture is not the presenter's (this computer's screen, whose pictures SteamVR is given another
/// way): its owner hands it over. It may be large: it is copied first, `most` pixels long at most.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) struct Given {
    /// Which of the parts.
    pub part: usize,
    /// How much of a full turn its width goes round: 0, flat.
    pub bend: f32,
    pub most: u32,
    #[cfg(windows)]
    pub picture: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
}

/// The tiles of a part `size` large whose buttons, cards and rows are `rects`: left, top, right and bottom in it, 0 to 1. What lies in another is
/// one with it; a part with none of its own is one, or is cut into some.
pub fn pieces(rects: impl IntoIterator<Item = Rect>, size: Vec2) -> Vec<[f32; 4]> {
    let whole = Rect::from_min_size(Pos2::ZERO, size);
    let area = |r: &Rect| r.width() * r.height();
    if area(&whole) <= 0.0 {
        return Vec::new();
    }
    let mut all: Vec<Rect> = rects.into_iter().map(|r| r.intersect(whole)).filter(|r| r.width().min(r.height()) >= LEAST_PIECE && area(r) < 0.75 * area(&whole)).collect();
    all.sort_by(|a, b| area(b).total_cmp(&area(a)));
    let mut kept: Vec<Rect> = Vec::new();
    for r in all {
        let over = |k: &Rect| {
            let both = k.intersect(r);
            both.is_positive() && area(&both) > 0.3 * area(&r)
        };
        if !kept.iter().any(over) {
            kept.push(r);
        }
    }
    if kept.is_empty() {
        let cut = |v: f32| ((v / CUT_AT).round() as usize).clamp(1, 4);
        let (across, down) = (cut(size.x), cut(size.y));
        let step = vec2(size.x / across as f32, size.y / down as f32);
        kept = (0..across * down).map(|k| Rect::from_min_size(pos2((k % across) as f32 * step.x, (k / across) as f32 * step.y), step).shrink(if across * down > 1 { 3.0 } else { 0.0 })).collect();
    }
    kept.iter().map(|r| [r.left() / size.x, r.top() / size.y, r.right() / size.x, r.bottom() / size.y]).collect()
}

/// Smaller than this, in the menu's units, is part of what it lies on; and a part without tiles is cut into pieces about this large.
const LEAST_PIECE: f32 = 26.0;
const CUT_AT: f32 = 190.0;

/// What the menu's owner does after a turn of [`Closing::step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    /// Nothing plays, or it goes on: nothing to do.
    Same,
    /// The menu's own overlays go now: its picture is there in their place, or none will be.
    HideParts,
}

/// Fireworks whose menu's picture is still being copied: another device reads it, and only once it is made.
#[cfg(windows)]
struct Copying {
    made: render::Copied,
    sent: Vec<Sent>,
    held: Vec<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D>,
    only: Option<usize>,
}

#[cfg(windows)]
struct Playing {
    look: Look,
    planes: Vec<(layout::Plane, render::Picture)>,
    /// For each plane that rides a hand: its place on the part that leads it, and how it moved since the menu closed.
    rides: Vec<Option<(Matrix34, moves::Moves)>>,
    unit_m: f32,
    menu: [f32; 2],
    seed: f32,
    asked: Instant,
    /// When its first picture was given: its time runs from there.
    since: Option<Instant>,
    /// When the picture under way was drawn.
    drawn: Instant,
    /// Pictures drawn of it so far.
    pictures: u32,
}

pub struct Closing {
    #[cfg_attr(not(windows), allow(dead_code))]
    key: String,
    #[cfg_attr(not(windows), allow(dead_code))]
    order: u32,
    /// One for each plane, made when the first menu opens with an effect chosen and kept while menus are used.
    handles: Vec<vr::OverlayHandle>,
    #[cfg(windows)]
    renderer: Option<render::Renderer>,
    #[cfg(windows)]
    playing: Option<Playing>,
    /// While menus are used that close with them; when a menu's fireworks were asked for, and whether they show yet.
    #[cfg(windows)]
    fireworks: Option<Fireworks>,
    #[cfg(windows)]
    lit: Option<(Instant, bool)>,
    /// What the pictures of a menu that stood in the room stand in: they stay with the person, as it did.
    #[cfg_attr(not(windows), allow(dead_code))]
    room: On,
    #[cfg(windows)]
    copying: Option<Copying>,
    /// One of its overlays was bent the last time.
    #[cfg(windows)]
    bent: bool,
    /// The device refused the shaders, or SteamVR an overlay: not asked again until the menus were away for long ([`Closing::rest`]).
    failed: bool,
}

impl Closing {
    /// `order`: over which of our overlays it lies.
    pub(super) fn new(key: &str, order: u32) -> Self {
        Self {
            key: format!("{key}.closing"),
            order,
            handles: Vec::new(),
            #[cfg(windows)]
            renderer: None,
            #[cfg(windows)]
            playing: None,
            #[cfg(windows)]
            fireworks: None,
            #[cfg(windows)]
            lit: None,
            room: On::Standing,
            #[cfg(windows)]
            copying: None,
            #[cfg(windows)]
            bent: false,
            failed: false,
        }
    }

    /// Something of it shows, or is about to.
    pub(super) fn playing(&self) -> bool {
        #[cfg(windows)]
        return self.playing.is_some() || self.lit.is_some();
        #[cfg(not(windows))]
        false
    }

    pub(super) fn destroy(&mut self, overlay: &vr::Overlay) {
        #[cfg(windows)]
        {
            (self.fireworks, self.lit, self.copying) = (None, None, None);
        }
        for handle in self.handles.drain(..) {
            let _ = overlay.destroy(handle);
        }
    }

    /// The menus have been away for a while: its overlays and shaders go.
    pub(super) fn rest(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) {
        if self.playing() {
            return;
        }
        for handle in self.handles.drain(..) {
            let _ = overlay.destroy(handle);
            presenter.forget(handle);
        }
        self.failed = false;
        #[cfg(windows)]
        {
            self.renderer = None;
            self.fireworks = None;
            self.bent = false;
        }
    }

    /// Lets go of its picture at once: the menu is back, or everything goes.
    pub(super) fn end(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) {
        #[cfg(windows)]
        if self.lit.take().is_some() {
            self.copying = None;
            if let Some(f) = self.fireworks.as_mut() {
                f.stop();
            }
        }
        #[cfg(windows)]
        if let Some(playing) = self.playing.take() {
            // One line for each effect: whether it was seen, how soon and how long (less than its length: another menu took its place).
            super::vr_log::line(&match playing.since {
                Some(since) => format!(
                    "closing effect: {:?}, planes {}, first picture after {} ms, {} pictures, ended at {:.2} s of {:.2}", // i18n: not shown (a log's line)
                    playing.look.effect,
                    playing.planes.len(),
                    since.saturating_duration_since(playing.asked).as_millis(),
                    playing.pictures,
                    since.elapsed().as_secs_f32(),
                    length(playing.look.effect),
                ),
                None => format!("closing effect: {:?}, ended before its first picture", playing.look.effect), // i18n: not shown (a log's line)
            });
            for handle in self.handles.iter().take(playing.planes.len()) {
                let _ = overlay.hide(*handle);
                presenter.forget(*handle);
            }
        }
        #[cfg(not(windows))]
        let _ = (overlay, presenter);
    }
}

#[cfg(not(windows))]
impl Closing {
    pub(super) fn prepare(&mut self, _: &vr::Overlay, _: &mut Presenter, _: &vr::Client, _: Look) {}

    pub(super) fn prepare_given(&mut self, _: &vr::Overlay, _: &mut Presenter, _: &vr::Client, _: Look) {}

    pub(super) fn begin(&mut self, _: &vr::Overlay, _: &mut Presenter, _: &[Part], _: f32, _: Look, _: Instant) -> bool {
        false
    }

    pub(super) fn begin_given(&mut self, _: &vr::Overlay, _: &mut Presenter, _: &[Part], _: Option<Given>, _: f32, _: Look, _: Instant) -> bool {
        false
    }

    pub(super) fn follow(&mut self, _: &vr::Overlay, _: Instant, _: Option<(u32, Matrix34)>, _: impl Fn(usize) -> Option<Matrix34>) {}

    pub(super) fn stand(&mut self, _: &vr::Overlay, _: Option<&Matrix34>, on: On) {
        self.room = on;
    }

    pub(super) fn step(&mut self, _: &vr::Overlay, _: &mut Presenter, _: Instant) -> Now {
        Now::Same
    }
}

#[cfg(windows)]
impl Closing {
    /// A menu is up and an effect is chosen, or it is New Year's Day: what that needs is made now, not as the menu closes.
    pub(super) fn prepare(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, steamvr: &vr::Client, look: Look) {
        if look.effect != ClosingEffect::None {
            self.prepare_effect(overlay, presenter);
        }
        if !look.fireworks {
            if self.lit.is_none() {
                self.fireworks = None;
            }
            return;
        }
        if self.fireworks.is_none() {
            let Some(overlays) = steamvr.overlay_source() else { return };
            let f = Fireworks::start(super::closing_fireworks::Start {
                overlays,
                poses: steamvr.head_pose_source(),
                luid: steamvr.dxgi_adapter_index().and_then(super::worlds::interop::luid_of_index),
                key: self.key.clone(),
                order: self.order,
            });
            f.headset(super::worn::headset(steamvr, steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY)));
            self.fireworks = Some(f);
        }
        if let Some(f) = self.fireworks.as_ref() {
            f.only(look.only);
        }
    }

    #[cfg(test)]
    pub(super) fn fireworks_ready(&self) -> bool {
        self.fireworks.as_ref().is_some_and(Fireworks::ready)
    }

    /// [`Closing::prepare`], for what will close with a picture of its owner's ([`Closing::begin_given`]): it is copied for fireworks too.
    pub(super) fn prepare_given(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, steamvr: &vr::Client, look: Look) {
        self.prepare(overlay, presenter, steamvr, look);
        self.prepare_effect(overlay, presenter);
    }

    /// The menu made of `parts` closes into fireworks, one of them showing `given`'s copy. Whether fireworks come of it.
    fn light(&mut self, presenter: &mut Presenter, parts: &[Part], given: &mut Option<(Given, render::Copied)>, look: Look, now: Instant) -> bool {
        use windows::core::Interface;
        let (Some(fireworks), Some(gpu)) = (self.fireworks.as_mut().filter(|f| f.ready()), presenter.gpu.as_ref()) else { return false };
        if !gpu.uncopied() {
            return false;
        }
        let (mut sent, mut held) = (Vec::with_capacity(parts.len()), Vec::with_capacity(parts.len()));
        for (n, part) in parts.iter().enumerate() {
            let own = given.as_ref().filter(|(g, _)| g.part == n);
            let Some(texture) = own.map(|(_, copy)| &copy.texture).or_else(|| gpu.shown(part.handle).0) else { continue };
            let mut desc = windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE2D_DESC::default();
            // SAFETY: plain queries of a live texture, made to be shared.
            let handle = unsafe {
                texture.GetDesc(&mut desc);
                texture.cast::<windows::Win32::Graphics::Dxgi::IDXGIResource>().and_then(|r| r.GetSharedHandle())
            };
            let Ok(handle) = handle else { continue };
            sent.push(Sent { handle: handle.0 as usize, px: [desc.Width, desc.Height], at: part.at, width_m: part.width_m, bend: own.map_or(0.0, |(g, _)| g.bend), pieces: part.pieces.clone() });
            held.push(texture.clone());
        }
        if sent.is_empty() {
            return false;
        }
        let only = look.only;
        match given.take() {
            // (Its own parts stay up meanwhile: a turn or two.)
            Some((_, made)) => self.copying = Some(Copying { made, sent, held, only }),
            None => fireworks.close(sent, only, held),
        }
        self.lit = Some((now, false));
        true
    }

    /// A turn of the fireworks.
    fn lit_step(&mut self, presenter: &mut Presenter, now: Instant) -> Option<Now> {
        let (asked, shown) = self.lit?;
        if let Some(copying) = self.copying.take_if(|c| c.made.there()) {
            if let Some(f) = self.fireworks.as_mut() {
                f.close(copying.sent, copying.only, copying.held);
            }
        } else if self.copying.is_some() {
            if now.saturating_duration_since(asked) < FIRST_FIREWORK_WITHIN {
                return Some(Now::Same);
            }
            (self.copying, self.lit) = (None, None);
            presenter.released();
            return Some(Now::HideParts);
        }
        let stage = self.fireworks.as_mut().map_or(Stage::Over, Fireworks::stage);
        match stage {
            Stage::Coming if now.saturating_duration_since(asked) < FIRST_FIREWORK_WITHIN => return Some(Now::Same),
            Stage::Shows if shown => return Some(Now::Same),
            Stage::Shows => self.lit = Some((asked, true)),
            Stage::Coming | Stage::Over => {
                self.lit = None;
                if let Some(f) = self.fireworks.as_mut().filter(|_| stage == Stage::Coming) {
                    f.stop();
                }
            }
        }
        // (The menu's textures were let go of with that.)
        presenter.released();
        Some(if shown { Now::Same } else { Now::HideParts })
    }

    fn prepare_effect(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) {
        if self.failed {
            return;
        }
        let Some((device, context)) = presenter.d3d11() else { return };
        if self.renderer.as_ref().is_none_or(|r| r.device() != &device) {
            self.end(overlay, presenter);
            match render::Renderer::new(device, context) {
                Ok(renderer) => self.renderer = Some(renderer),
                Err(e) => return self.fail(&e),
            }
        }
        if self.handles.is_empty() {
            self.more(overlay);
        }
    }

    fn fail(&mut self, why: &str) {
        super::vr_log::line(&format!("closing effect: off for now, {why}")); // i18n: not shown (a log's line)
        self.failed = true;
        self.renderer = None;
    }

    /// One overlay more. Whether SteamVR had room for it.
    fn more(&mut self, overlay: &vr::Overlay) -> bool {
        let n = self.handles.len();
        match super::slots::create(overlay, &format!("{}.{n}", self.key), &format!("Orbiters closing {n}")) { // i18n: not shown (an overlay's name in SteamVR)
            Ok(handle) => {
                let _ = overlay.set_flag(handle, vr::overlay_flag::IS_PREMULTIPLIED, true);
                let _ = overlay.set_sort_order(handle, self.order);
                self.handles.push(handle);
                true
            }
            Err(code) => {
                super::vr_log::line(&format!("closing effect: SteamVR refused its overlay {n} (overlay error {code})")); // i18n: not shown (a log's line)
                false
            }
        }
    }

    /// The menu made of `parts` closes: its picture is asked for. Whether an effect begins: then the parts' overlays stay as they are until
    /// [`Closing::step`] says ([`Now::HideParts`]); else they go now. `unit_m`: a unit of the menu's, in metres.
    pub(super) fn begin(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, parts: &[Part], unit_m: f32, look: Look, now: Instant) -> bool {
        self.begin_given(overlay, presenter, parts, None, unit_m, look, now)
    }

    /// [`Closing::begin`], the picture of one of `parts` being `given`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin_given(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, parts: &[Part], given: Option<Given>, unit_m: f32, look: Look, now: Instant) -> bool {
        self.end(overlay, presenter);
        let fireworks = look.fireworks && self.fireworks.as_ref().is_some_and(Fireworks::ready);
        if !fireworks && look.effect == ClosingEffect::None {
            return false;
        }
        if given.is_some() || !fireworks {
            self.prepare_effect(overlay, presenter);
        }
        let mut given = match given.map(|given| self.copied(given)).transpose() {
            Ok(given) => given,
            Err(e) => {
                self.fail(&e);
                return false;
            }
        };
        if fireworks && self.light(presenter, parts, &mut given, look, now) {
            return true;
        }
        if look.effect == ClosingEffect::None {
            return false;
        }
        self.prepare_effect(overlay, presenter);
        match self.try_begin(overlay, presenter, parts, given.as_ref(), unit_m, look, now) {
            Ok(begun) => begun,
            Err(e) => {
                self.fail(&e);
                false
            }
        }
    }

    /// The copy all that follows is made of: its owner's picture is neither kept nor read any longer.
    fn copied(&self, given: Given) -> Result<(Given, render::Copied), String> {
        let renderer = self.renderer.as_ref().ok_or("no device for a copy")?; // i18n: not shown (the log)
        // SAFETY: a plain query of a live texture.
        if unsafe { given.picture.GetDevice() }.ok().as_ref() != Some(renderer.device()) {
            return Err("a picture of another device".into()); // i18n: not shown (the log)
        }
        let copy = renderer.copy(&given.picture, given.most)?;
        Ok((given, copy))
    }

    #[allow(clippy::too_many_arguments)]
    fn try_begin(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, parts: &[Part], own: Option<&(Given, render::Copied)>, unit_m: f32, look: Look, now: Instant) -> Result<bool, String> {
        let (Some(renderer), Some(gpu)) = (self.renderer.as_ref(), presenter.gpu.as_ref()) else { return Ok(false) };
        if !gpu.uncopied() || unit_m <= 0.0 {
            return Ok(false);
        }
        let mut pictures = Vec::with_capacity(parts.len());
        let mut shown = Vec::with_capacity(parts.len());
        // Which of `parts` each is.
        let mut given = Vec::with_capacity(parts.len());
        for (n, part) in parts.iter().enumerate() {
            let own = own.filter(|(g, _)| g.part == n).map(|(_, copy)| &copy.texture);
            let Some(texture) = own.or_else(|| gpu.shown(part.handle).0) else { continue };
            let picture = render::Picture::of(renderer.device(), texture)?;
            given.push(n);
            shown.push(layout::Shown { at: part.at, width_m: part.width_m, px: picture.size(), device: part.on });
            pictures.push((picture, part.alpha));
        }
        let (planes, menu) = layout::planes(&shown, unit_m, look.effect);
        if planes.is_empty() {
            return Ok(false);
        }
        let mut planes = planes;
        let mut bends = Vec::with_capacity(planes.len());
        let rides = planes
            .iter_mut()
            .map(|plane| {
                plane.lead = given[plane.lead];
                let lead = &parts[plane.lead];
                let bend = own.filter(|(g, _)| g.part == plane.lead).map_or(0.0, |(g, _)| g.bend);
                if bend > 0.0 {
                    // Round the same middle as it was, with the room round it.
                    let to = space::compose(&space::inverse(&lead.at), &Matrix34 { m: plane.at }).m;
                    plane.at = space::compose(&lead.at, &layout::on_face(to[0][3], to[1][3], lead.width_m, bend)).m;
                }
                bends.push(bend * plane.width_m / lead.width_m);
                plane.device.map(|_| (space::compose(&space::inverse(&parts[plane.lead].at), &Matrix34 { m: plane.at }), moves::Moves::default()))
            })
            .collect();
        let planes = planes.into_iter().map(|plane| renderer.flat(&plane, &pictures).map(|picture| (plane, picture))).collect::<Result<Vec<_>, _>>()?;
        while self.handles.len() < planes.len() {
            if !self.more(overlay) {
                return Ok(false);
            }
        }
        for ((plane, _), handle) in planes.iter().zip(&self.handles) {
            let _ = overlay.set_width_in_meters(*handle, plane.width_m);
            let _ = overlay.set_alpha(*handle, 1.0);
            let _ = self.room.tell(overlay, *handle, &self.room.told(&Matrix34 { m: plane.at }));
        }
        let bent = bends.iter().any(|b| *b > 0.0);
        if std::mem::replace(&mut self.bent, bent) || bent {
            for (bend, handle) in bends.iter().zip(&self.handles) {
                let _ = overlay.set_curvature(*handle, *bend);
            }
        }
        let seed = orbiters_core::clock::now_ns() as u32 % 4096;
        self.playing = Some(Playing { look, planes, rides, unit_m, menu, seed: seed as f32, asked: now, since: None, drawn: now, pictures: 0 });
        if !self.draw(presenter, 0.0, now) {
            self.end(overlay, presenter);
            return Ok(false);
        }
        Ok(true)
    }

    /// One picture of every plane, at `at` seconds. Whether they were drawn: if not, it has ended.
    fn draw(&mut self, presenter: &mut Presenter, at: f32, now: Instant) -> bool {
        let (Some(renderer), Some(gpu), Some(playing)) = (self.renderer.as_ref(), presenter.gpu.as_mut(), self.playing.as_mut()) else { return false };
        playing.drawn = now;
        playing.pictures += 1;
        let began = playing.since.map_or(0.0, |since| since.saturating_duration_since(playing.asked).as_secs_f32());
        for (((plane, picture), ride), handle) in playing.planes.iter().zip(&playing.rides).zip(&self.handles) {
            let effect = playing.look.effect;
            let flow = ride.as_ref().map(|(_, moves)| moves.flow(effect, began, playing.unit_m)).unwrap_or_default();
            let moment = render::Moment { effect, color: playing.look.color, at, length: length(effect), seed: playing.seed, flow };
            let drawn = gpu.render_ahead(*handle, plane.target[0], plane.target[1], |target| renderer.draw(plane, playing.menu, picture, &moment, target));
            if let Err(e) = drawn {
                super::vr_log::line(&format!("closing effect: {e}")); // i18n: not shown (a log's line)
                return false;
            }
        }
        true
    }

    /// Where each of the parts it was begun with would be now, were the menu open (none: it stands in the room): its pictures go there, at every
    /// turn, whether or not there is a new one to show. With `on`, a controller and the pose of it that goes with those places, they are told on
    /// it, which SteamVR then moves at the headset's own rate; without, in the room. Before [`Closing::step`].
    pub(super) fn follow(&mut self, overlay: &vr::Overlay, now: Instant, on: Option<(u32, Matrix34)>, part: impl Fn(usize) -> Option<Matrix34>) {
        let Some(playing) = self.playing.as_mut() else { return };
        let at = now.saturating_duration_since(playing.asked).as_secs_f32();
        for (((plane, _), ride), handle) in playing.planes.iter().zip(&mut playing.rides).zip(&self.handles) {
            let (Some((in_lead, moves)), Some(lead)) = (ride.as_mut(), part(plane.lead)) else { continue };
            let pose = space::compose(&lead, in_lead);
            let _ = match &on {
                Some((device, hand)) => overlay.set_transform_device_relative(*handle, *device, &space::compose(&space::inverse(hand), &pose)),
                None => overlay.set_transform_absolute(*handle, &pose),
            };
            if at > 0.0 {
                moves.add(at, &pose);
            }
        }
    }

    /// Where the person's room is this turn (`overlay::room`): carried `by` so much since the last one, and what stands in it is told `on` this.
    pub(super) fn stand(&mut self, overlay: &vr::Overlay, by: Option<&Matrix34>, on: On) {
        let again = on != On::Standing || self.room != On::Standing;
        self.room = on;
        let Some(playing) = self.playing.as_mut() else { return };
        for (((plane, _), ride), handle) in playing.planes.iter_mut().zip(&playing.rides).zip(&self.handles) {
            if ride.is_some() {
                continue;
            }
            if let Some(by) = by {
                plane.at = space::compose(by, &Matrix34 { m: plane.at }).m;
            }
            if again || by.is_some() && matches!(on, On::Standing) {
                let _ = on.tell(overlay, *handle, &on.told(&Matrix34 { m: plane.at }));
            }
        }
    }

    /// A turn of the overlay's loop.
    pub(super) fn step(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, now: Instant) -> Now {
        if let Some(now) = self.lit_step(presenter, now) {
            return now;
        }
        let Some(playing) = self.playing.as_ref() else { return Now::Same };
        presenter.settle(overlay);
        let count = playing.planes.len();
        let (since, asked, drawn, whole) = (playing.since, playing.asked, playing.drawn, length(playing.look.effect));
        let on_way = |shown: bool| {
            let Some(gpu) = presenter.gpu.as_ref() else { return true };
            self.handles.iter().take(count).any(|h| {
                let (texture, coming) = gpu.shown(*h);
                if shown { coming } else { texture.is_none() }
            })
        };
        let Some(since) = since else {
            if on_way(false) {
                if now.saturating_duration_since(asked) < FIRST_WITHIN {
                    return Now::Same;
                }
                super::vr_log::line("closing effect: its first picture was late, none this time"); // i18n: not shown (a log's line)
                self.end(overlay, presenter);
                return Now::HideParts;
            }
            for handle in self.handles.iter().take(count) {
                let _ = overlay.show(*handle);
            }
            if let Some(playing) = self.playing.as_mut() {
                playing.since = Some(now);
            }
            return Now::HideParts;
        };
        let at = now.saturating_duration_since(since).as_secs_f32();
        if at >= whole {
            self.end(overlay, presenter);
        } else if on_way(true) {
            // Never two pictures under way: the card draws as many as it has time for.
            if now.saturating_duration_since(drawn) > LATE {
                super::vr_log::line(&format!("closing effect: a picture was late, ended at {at:.2} s")); // i18n: not shown (a log's line)
                self.end(overlay, presenter);
            }
        } else if !self.draw(presenter, at, now) {
            self.end(overlay, presenter);
        }
        Now::Same
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_has_its_own_whatever_is_chosen_and_reduce_motion_has_none() {
        let mut s = Settings::default();
        assert_eq!(s.orbit.closing, ClosingEffect::None);
        assert_eq!(Look::on(&s, false), None);
        assert!(Look::on(&s, true).is_some_and(|l| l.fireworks && l.only.is_none()));
        s.orbit.closing = ClosingEffect::Dust;
        assert!(Look::on(&s, false).is_some_and(|l| !l.fireworks && l.effect == ClosingEffect::Dust));
        // What is chosen is still there, for a menu whose fireworks do not come.
        assert!(Look::on(&s, true).is_some_and(|l| l.fireworks && l.effect == ClosingEffect::Dust));
        // One of the fireworks is chosen: that one on any day, and on the day each in turn as everybody has them.
        s.orbit.closing = ClosingEffect::Peony;
        assert!(Look::on(&s, false).is_some_and(|l| l.fireworks && l.only == Some(2) && l.effect == ClosingEffect::None));
        assert!(Look::on(&s, true).is_some_and(|l| l.fireworks && l.only.is_none()));
        s.reduce_motion = true;
        assert_eq!((Look::on(&s, false), Look::on(&s, true)), (None, None));
    }

    #[test]
    fn a_menu_is_cut_into_its_tiles() {
        let size = vec2(400.0, 200.0);
        let r = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(pos2(x, y), vec2(w, h));
        // A card with its button, a tile half outside, a hair line, and the page itself.
        let got = pieces([r(200.0, 0.0, 100.0, 100.0), r(210.0, 10.0, 40.0, 30.0), r(360.0, 100.0, 80.0, 100.0), r(0.0, 0.0, 180.0, 2.0), r(0.0, 0.0, 400.0, 200.0)], size);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got.contains(&[0.5, 0.0, 0.75, 0.5]) && got.contains(&[0.9, 0.5, 1.0, 1.0]), "{got:?}");
        // One without tiles of its own is cut, all of it; and one that has no size is none.
        let got = pieces([], vec2(800.0, 200.0));
        assert_eq!(got.len(), 4);
        assert!(got.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
        assert_eq!(pieces([], vec2(60.0, 60.0)), [[0.0, 0.0, 1.0, 1.0]]);
        assert!(pieces([], Vec2::ZERO).is_empty());
    }
    /// A menu closes on New Year's Day, with the overlay's own textures and SteamVR's stand-in: its own overlay stays until the fireworks' first
    /// picture is there, goes then, and they are over by themselves; another menu that opens ends them at once, and what is asked for on any
    /// other day has none of it.
    #[cfg(windows)]
    #[test]
    fn a_menu_becomes_fireworks_that_end_by_themselves_or_with_the_next_menu() {
        use orbiters_core::locks::*;
        use orbiters_openvr::stand_in;
        let _one = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let client = vr::Client::connect_stand_in().unwrap();
        let overlay = client.overlay().unwrap();
        let mut presenter = Presenter::new(&client);
        if !presenter.gpu.as_ref().is_some_and(|g| g.uncopied()) {
            return; // (No graphics card here.)
        }
        let handle = overlay.create("test.new-year.menu", "test").unwrap();
        let rgba: Vec<u8> = [200u8, 120, 40, 255].repeat(400 * 200);
        presenter.show(&overlay, handle, &rgba, 400, 200);
        overlay.show(handle).unwrap();
        let at = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, -0.8]] };
        let part = Part { handle, at, width_m: 0.6, alpha: 1.0, on: None, pieces: pieces([], vec2(400.0, 200.0)) };
        let look = Look { effect: ClosingEffect::None, color: [255; 3], fireworks: true, only: None };
        let up = |key: &str| stand_in::controls().overlays().iter().any(|(k, up, _)| k.starts_with(key) && *up);
        let mut closing = Closing::new("test.new-year", 12);
        closing.prepare(&overlay, &mut presenter, &client, look);
        // (Not ready yet: the menu disappears as ever.)
        let until = Instant::now() + Duration::from_secs(30);
        while !closing.fireworks.as_ref().unwrap().ready() {
            assert!(Instant::now() < until && !closing.fireworks.as_ref().unwrap().ended(), "never ready");
            std::thread::sleep(Duration::from_millis(10));
        }
        let turn = |closing: &mut Closing, presenter: &mut Presenter| {
            std::thread::sleep(Duration::from_millis(4));
            closing.step(&overlay, presenter, Instant::now())
        };
        let mut hid = 0;
        for ends_with_a_menu in [false, true] {
            std::thread::sleep(Duration::from_millis(1500));
            // (The others' programs may still be being made: it says so, and no menu waits for them.)
            while !closing.fireworks.as_ref().unwrap().ready() {
                std::thread::sleep(Duration::from_millis(1));
            }
            // (On a computer this busy the first picture may come too late: that menu disappears as ever, and the next one has them.)
            let mut tries = 0;
            let began = loop {
                let began = Instant::now();
                assert!(closing.begin(&overlay, &mut presenter, &[part.clone()], 0.001, look, began) && closing.playing());
                while turn(&mut closing, &mut presenter) == Now::Same {
                    assert!(began.elapsed() < Duration::from_secs(1), "the menu's own never went");
                }
                if closing.playing() {
                    break began;
                }
                tries += 1;
                assert!(tries < 6, "no fireworks in time, {tries} times");
                overlay.show(handle).unwrap();
                std::thread::sleep(Duration::from_millis(300));
            };
            hid += 1;
            assert!(closing.playing() && up("test.new-year.closing.new-year"), "the fireworks took its place after {:?}", began.elapsed());
            if ends_with_a_menu {
                closing.end(&overlay, &mut presenter);
                assert!(!closing.playing());
                let asked = Instant::now();
                while up("test.new-year.closing.new-year") {
                    assert!(asked.elapsed() < Duration::from_millis(500), "they stay under the menu that opened");
                    std::thread::sleep(Duration::from_millis(2));
                }
            } else {
                while closing.playing() {
                    assert_eq!(turn(&mut closing, &mut presenter), Now::Same);
                    assert!(began.elapsed() < Duration::from_millis(3600), "they never end");
                }
                assert!(began.elapsed() > Duration::from_millis(900) && !up("test.new-year.closing.new-year"));
            }
        }
        assert_eq!(hid, 2);
        // The day is over: the thread goes with the next menu, and nothing comes of one that closes.
        let other = Look { fireworks: false, ..look };
        closing.prepare(&overlay, &mut presenter, &client, other);
        assert!(closing.fireworks.is_none());
        assert!(!closing.begin(&overlay, &mut presenter, &[part], 0.001, other, Instant::now()) && !closing.playing());
        closing.destroy(&overlay);
        let _ = overlay.destroy(handle);
    }
}
