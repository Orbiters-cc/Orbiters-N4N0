//! What a menu does as it closes in a headset (batch 1235): it burns, breaks into dust or dissolves into cells, once chosen; "None", the default,
//! is the menu disappearing as ever.
//!
//! The menu is closed the moment it is closed: its presses, its lasers and all that says it is up go at once. What plays is a picture of it, on
//! overlays of its own nothing points at ([`Closing`]): the textures SteamVR was showing, one for each plane the menu lay in ([`layout`]), drawn on
//! the GPU from the time since it closed ([`render`]). The menu's own overlays stay up only until the first of those pictures is there (some
//! milliseconds), so nothing blinks between the two; one that is not there in time is not waited for, and the menu disappears.
//! A menu that opens again takes its place back at once ([`Closing::end`]).
//!
//! What rode a hand rides it on: its owner says each turn where each part would be were it still open ([`Closing::follow`]), the picture goes
//! there, and what flies off it is drawn against that movement ([`moves`]).

#[cfg(windows)]
use crate::closing_look::render;
use crate::closing_look::{color_of, layout, length, moves};
use super::Presenter;
#[cfg(windows)]
use crate::space;
use orbiters_core::settings::{ClosingEffect, Settings};
use orbiters_openvr::{self as vr, Matrix34};
use std::time::{Duration, Instant};

/// The first picture is waited for this long (with the menu's own still up, though closed): the card is busy, and there is no effect.
const FIRST_WITHIN: Duration = Duration::from_millis(70);
/// A picture that takes this long says the card has no time for it: the effect ends there.
const LATE: Duration = Duration::from_millis(150);

/// The effect chosen, in its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub effect: ClosingEffect,
    pub color: [u8; 3],
}

impl Look {
    /// What the settings ask for; none with "None" and with Reduce motion.
    pub fn of(settings: &Settings) -> Option<Self> {
        let orbit = &settings.orbit;
        if settings.reduce_motion || orbit.closing == ClosingEffect::None {
            return None;
        }
        Some(Self { effect: orbit.closing, color: color_of(orbit) })
    }
}

/// A part of the menu as SteamVR shows it.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub handle: vr::OverlayHandle,
    pub at: Matrix34,
    pub width_m: f32,
    pub alpha: f32,
    /// The controller it rides.
    pub on: Option<u32>,
}

/// What the menu's owner does after a turn of [`Closing::step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    /// Nothing plays, or it goes on: nothing to do.
    Same,
    /// The menu's own overlays go now: its picture is there in their place, or none will be.
    HideParts,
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
            failed: false,
        }
    }

    /// Something of it shows, or is about to.
    pub(super) fn playing(&self) -> bool {
        #[cfg(windows)]
        return self.playing.is_some();
        #[cfg(not(windows))]
        false
    }

    pub(super) fn destroy(&mut self, overlay: &vr::Overlay) {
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
        }
    }

    /// Lets go of its picture at once: the menu is back, or everything goes.
    pub(super) fn end(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) {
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
    pub(super) fn prepare(&mut self, _: &vr::Overlay, _: &mut Presenter) {}

    pub(super) fn begin(&mut self, _: &vr::Overlay, _: &mut Presenter, _: &[Part], _: f32, _: Look, _: Instant) -> bool {
        false
    }

    pub(super) fn follow(&mut self, _: &vr::Overlay, _: Instant, _: Option<(u32, Matrix34)>, _: impl Fn(usize) -> Option<Matrix34>) {}

    pub(super) fn step(&mut self, _: &vr::Overlay, _: &mut Presenter, _: Instant) -> Now {
        Now::Same
    }
}

#[cfg(windows)]
impl Closing {
    /// A menu is up and an effect is chosen: what it needs is made now, not as the menu closes.
    pub(super) fn prepare(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter) {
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
        self.end(overlay, presenter);
        self.prepare(overlay, presenter);
        match self.try_begin(overlay, presenter, parts, unit_m, look, now) {
            Ok(begun) => begun,
            Err(e) => {
                self.fail(&e);
                false
            }
        }
    }

    fn try_begin(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, parts: &[Part], unit_m: f32, look: Look, now: Instant) -> Result<bool, String> {
        let (Some(renderer), Some(gpu)) = (self.renderer.as_ref(), presenter.gpu.as_ref()) else { return Ok(false) };
        if !gpu.uncopied() || unit_m <= 0.0 {
            return Ok(false);
        }
        let mut pictures = Vec::with_capacity(parts.len());
        let mut shown = Vec::with_capacity(parts.len());
        // Which of `parts` each is.
        let mut given = Vec::with_capacity(parts.len());
        for (n, part) in parts.iter().enumerate() {
            let Some(texture) = gpu.shown(part.handle).0 else { continue };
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
        let rides = planes
            .iter_mut()
            .map(|plane| {
                plane.lead = given[plane.lead];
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
            let _ = overlay.set_transform_absolute(*handle, &Matrix34 { m: plane.at });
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

    /// A turn of the overlay's loop.
    pub(super) fn step(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, now: Instant) -> Now {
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
