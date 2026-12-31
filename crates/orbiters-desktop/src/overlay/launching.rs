//! The launching show in the headset ([`crate::launching`]): from the press on Play until VRChat shows its own picture.
//!
//! Its ground is far and dark, all around: a wide black overlay held to the head at [`VEIL_AT`], further than anything of ours. SteamVR
//! draws overlays by their distance, whatever their sort order says, so what the person has in hand (the menus, the mirror, the avatar
//! they wear) stays in front of it. A soft light lies on the floor where they stand, held to the room: the ground under them stays still
//! from the first moment to the last, and the pictures grow out of that very place ([`crate::overlay::worlds`]).
//!
//! It is overlays of this process alone, never the compositor's own fade: SteamVR takes them down with the process, however it ends
//! ([`crate::overlay::quit_veil`] says why).

use super::launch_label::{self, Label};
use super::worlds::show::Show as Pictures;
use super::{Presenter, KEY};
use crate::launching::{self, Card, Facts, Part, Show};
use orbiters_core::launcher::{Game, LaunchMode};
use orbiters_openvr::{self as vr, Matrix34};
use std::time::Instant;

/// How far the dark is: behind the pictures' far cube ([`super::worlds::view`]), whose corners lie at 14 m.
const VEIL_AT: f32 = 16.0;
/// 144° across.
const VEIL_M: f32 = 100.0;
const VEIL_ORDER: u32 = 0;
/// The light on the floor: its width, and its picture's pixels.
const GLOW_M: f32 = 5.0;
const GLOW_PX: usize = 256;
const GLOW_ORDER: u32 = 1;

/// The overlay has been up this long before the pictures from before are looked at.
const LOOKS_AFTER: std::time::Duration = std::time::Duration::from_secs(45);

/// The floor's light: a soft pool with a thin brighter ring, in the accent's tint, premultiplied.
fn glow(px: usize) -> Vec<u8> {
    let [r, g, b, _] = orbiters_ui::theme::accent().to_array().map(|c| f32::from(c) / 255.0);
    let mut out = Vec::with_capacity(px * px * 4);
    for y in 0..px {
        for x in 0..px {
            let at = |v: usize| (v as f32 + 0.5) / px as f32 * 2.0 - 1.0;
            let d = (at(x).powi(2) + at(y).powi(2)).sqrt();
            let pool = (1.0 - d).clamp(0.0, 1.0).powi(3) * 0.34;
            let ring = (-((d - 0.3) / 0.018).powi(2)).exp() * 0.5 + (-((d - 0.3) / 0.07).powi(2)).exp() * 0.16;
            let a = (pool + ring).min(1.0);
            // (Straight colours: SteamVR multiplies them by the alpha, as the veil's.)
            out.extend([r, g, b].map(|c| ((0.35 + 0.65 * c) * 255.0) as u8));
            out.push((a * 255.0) as u8);
        }
    }
    out
}

/// The light of the wave a picture comes with: the accent's, near white.
pub fn wave_light() -> [f32; 3] {
    let [r, g, b, _] = orbiters_ui::theme::accent().to_array().map(|c| f32::from(c) / 255.0);
    [r, g, b].map(|c| 0.55 + 0.45 * c)
}

fn ahead(distance: f32) -> Matrix34 {
    Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, -distance]] }
}

/// Flat on the floor under `head`, its picture up.
fn on_floor(head: &Matrix34) -> Matrix34 {
    Matrix34 { m: [[1.0, 0.0, 0.0, head.m[0][3]], [0.0, 0.0, 1.0, 0.01], [0.0, -1.0, 0.0, head.m[2][3]]] }
}

/// The pictures stay ready this long after a menu of ours was last open: Play is pressed in one.
const READY_FOR: std::time::Duration = std::time::Duration::from_secs(60);
/// Whether there are pictures by now, while none were: asked this often.
const ASKS_AGAIN: std::time::Duration = std::time::Duration::from_secs(15);

struct Made {
    veil: vr::OverlayHandle,
    glow: Option<vr::OverlayHandle>,
    alpha: f32,
}

pub struct LaunchingHost {
    show: Show,
    made: Option<Made>,
    pictures: Option<Pictures>,
    /// Whose world is around the person.
    label: Label,
    /// The next start's, with nothing of them up: their device and programs made and the first picture read, so that a press shows it at once.
    ready: Option<(Pictures, Instant)>,
    /// A menu of ours was open then.
    menu_at: Option<Instant>,
    /// SteamVR would not make them: once for each start.
    refused: Option<u64>,
    card: Option<Card>,
    /// The start that had its pictures: they are not begun twice.
    pictured: Option<u64>,
    /// The light copies of pictures kept from before there were any, looked for once in a calm moment.
    since: Instant,
    looked: bool,
    /// The start made of a press here that had the room for itself.
    roomed: Option<u64>,
    /// The menu it was pressed in is to close.
    room: bool,
    /// The press, in the log with how long the ground took.
    timed: Option<(u64, Instant)>,
}

impl Default for LaunchingHost {
    fn default() -> Self {
        Self { show: Show::new(LaunchMode::Vr), made: None, pictures: None, label: Label::default(), ready: None, menu_at: None, refused: None, card: None, pictured: None, since: Instant::now(), looked: false, roomed: None, room: false, timed: None }
    }
}

impl LaunchingHost {
    /// Whether anything of it is up: the loop turns at its full pace.
    pub fn up(&self) -> bool {
        self.made.is_some() || self.card.is_some() || self.pictures.is_some() || self.label.up()
    }

    /// The pictures around the person, while there are any: they are served between the loop's turns.
    pub fn pictures(&mut self) -> Option<&mut Pictures> {
        self.pictures.as_mut()
    }

    /// Once for each start pressed here: the menu it was pressed in closes, so that the card and the pictures have the room.
    pub fn takes_the_room(&mut self) -> bool {
        std::mem::take(&mut self.room)
    }

    /// The person said where ahead is (SteamVR's recentring): the label is there again.
    pub fn recentred(&mut self) {
        self.label.recentred();
    }

    /// What the card before the eyes says.
    pub fn card(&self) -> Option<&Card> {
        self.card.as_ref()
    }

    fn make(overlay: &vr::Overlay, steamvr: &vr::Client) -> Result<Made, i32> {
        let veil = super::slots::create(overlay, &format!("{KEY}.launching"), "Orbiters starting VRChat")?; // i18n: not shown (a name for SteamVR)
        let _ = overlay.set_raw(veil, &[3, 4, 9, 255].repeat(16), 4, 4);
        let _ = overlay.set_width_in_meters(veil, VEIL_M);
        let _ = overlay.set_sort_order(veil, VEIL_ORDER);
        let _ = overlay.set_alpha(veil, 0.0);
        let _ = overlay.set_transform_device_relative(veil, 0, &ahead(VEIL_AT));
        // (Without its slot, the dark alone.)
        let glow = super::slots::create(overlay, &format!("{KEY}.launching.floor"), "Orbiters starting VRChat").ok(); // i18n: not shown (a name for SteamVR)
        if let Some(glow) = glow {
            let head = super::worlds::view::head_pose(steamvr, 0.0);
            let _ = overlay.set_raw(glow, &self::glow(GLOW_PX), GLOW_PX as u32, GLOW_PX as u32);
            let _ = overlay.set_width_in_meters(glow, GLOW_M);
            let _ = overlay.set_sort_order(glow, GLOW_ORDER);
            let _ = overlay.set_alpha(glow, 0.0);
            let _ = overlay.set_transform_absolute(glow, &on_floor(&head));
        }
        Ok(Made { veil, glow, alpha: 0.0 })
    }

    /// The next start's pictures are got ready while Play can be pressed in the headset, and let go of a while after: no game runs, and a menu of ours is or
    /// was just open.
    fn get_ready(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client, wanted: bool, calm: bool, now: Instant) {
        let wanted = wanted && self.menu_at.is_some_and(|at| now.saturating_duration_since(at) < READY_FOR);
        if let Some((pictures, looked)) = self.ready.as_mut() {
            pictures.prepare(steamvr);
            let again = now.saturating_duration_since(*looked) >= ASKS_AGAIN;
            if again {
                *looked = now;
            }
            if !wanted || pictures.calm() != calm || again && pictures.has_only_now_some() {
                pictures.destroy(overlay);
                self.ready = None;
            }
        } else if wanted {
            let mut pictures = Pictures::begin(KEY, calm);
            pictures.prepare(steamvr);
            self.ready = Some((pictures, now));
        }
    }

    /// One turn. `shows`: SteamVR has VRChat's picture; `menu`: a menu of ours is open. `taken`: a 3D picture somebody opened is up: it stays,
    /// and the show has none of its own.
    pub(super) fn update(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client, presenter: &mut Presenter, snap: &crate::state::Snapshot, shows: bool, menu: bool, taken: bool, now: Instant) {
        // (Never beside VRChat: it is minutes of a processor's core.)
        let alone = !snap.vrchat.running && !matches!(snap.launcher.game, Game::Starting(_) | Game::Running(_));
        if !self.looked && alone && snap.settings.vr_space.launching && now.saturating_duration_since(self.since) >= LOOKS_AFTER && self.show.idle(now) {
            self.looked = true;
            super::worlds::show::light_copies_from_before();
        }
        if menu {
            self.menu_at = Some(now);
        }
        let frame = self.show.step(&Facts::of(snap, shows, now));
        if !frame.pictures && self.pictures.is_none() {
            self.get_ready(overlay, steamvr, alone && !taken && snap.settings.vr_space.launching, snap.settings.reduce_motion, now);
        }
        if let Some(id) = self.show.starts_here().filter(|id| self.roomed != Some(*id)) {
            (self.roomed, self.room) = (Some(id), true);
        }
        // (Not while the service is asked: the menu it was pressed in is there still, and the card would change its place a moment later.)
        self.card = frame.says.filter(|_| !self.show.asking()).map(|says| Card { id: frame.id, says, world: self.pictures.as_ref().and_then(|p| p.world()).filter(|_| !self.label.names()).map(str::to_owned) });
        if frame.pictures && !self.show.asking() {
            self.label.stand(steamvr);
        }
        if let Some(pictures) = self.pictures.as_mut() {
            if !frame.pictures || taken {
                pictures.leave();
            }
            pictures.update(overlay, steamvr);
            if pictures.gone() {
                pictures.destroy(overlay);
                self.pictures = None;
            }
        }
        let words = self.pictures.as_ref().and_then(|p| p.named(launch_label::AWAY_M)).and_then(launch_label::Words::of);
        self.label.update(overlay, steamvr, presenter, words, snap.settings.reduce_motion, !frame.pictures || taken, now);
        if frame.ground <= 0.0 && !frame.pictures {
            self.timed = None;
            self.label.destroy(overlay);
            if let Some(made) = self.made.take() {
                Self::let_go(overlay, &made);
            }
            return;
        }
        if frame.pictures && self.timed.is_none_or(|(id, _)| id != frame.id) {
            self.timed = Some((frame.id, now));
            log_info!("launching show: begins {ms} ms after the press", ms = crate::controller::unix_ms().saturating_sub(frame.id)); // i18n: not shown (the log)
        }
        if self.made.is_none() {
            if self.refused == Some(frame.id) {
                return;
            }
            match Self::make(overlay, steamvr) {
                Ok(made) => self.made = Some(made),
                Err(code) => {
                    self.refused = Some(frame.id);
                    log_info!("launching show: SteamVR would not make its ground ({code}): the card alone", code = code); // i18n: not shown (the log)
                    return;
                }
            }
        }
        let Some(made) = self.made.as_mut() else { return };
        // (At once at the first look: never a turn with nothing to see. And only darker from there until it goes.)
        let alpha = if frame.pictures { frame.ground.max(made.alpha).max(0.12) } else { frame.ground };
        if (alpha - made.alpha).abs() > 0.004 || (alpha == 1.0) != (made.alpha == 1.0) {
            for handle in [Some(made.veil), made.glow].into_iter().flatten() {
                let _ = overlay.set_alpha(handle, alpha);
                if made.alpha == 0.0 {
                    let _ = overlay.show(handle);
                }
            }
            made.alpha = alpha;
        }
        // The ground first: the pictures' graphics device is made the turn after it is seen.
        if frame.pictures && !taken && (made.alpha > 0.3 || self.ready.is_some()) && self.pictured != Some(frame.id) {
            self.pictured = Some(frame.id);
            let mut pictures = self.ready.take().map_or_else(|| Pictures::begin(KEY, snap.settings.reduce_motion), |(ready, _)| ready);
            pictures.starts();
            self.pictures = Some(pictures);
        }
    }

    /// A press on the card.
    pub fn pressed(&mut self, part: Part, backend: &crate::backend::Ctl, now: Instant) {
        self.show.hide(now);
        self.card = None;
        if part == Part::Again {
            backend.launcher(orbiters_core::launcher::Action::StartAgain);
        }
    }

    fn let_go(overlay: &vr::Overlay, made: &Made) {
        for handle in [Some(made.veil), made.glow].into_iter().flatten() {
            let _ = overlay.destroy(handle);
        }
    }

    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        self.label.destroy(overlay);
        for mut pictures in self.pictures.take().into_iter().chain(self.ready.take().map(|(ready, _)| ready)) {
            pictures.destroy(overlay);
        }
        if let Some(made) = self.made.take() {
            Self::let_go(overlay, &made);
        }
        *self = Self::default();
    }
}

/// The card's picture before the eyes, for the band ([`super::floating::prompt`]): painted again as its mark turns.
pub(super) fn paint(prompt: &mut super::floating::prompt::Prompt, overlay: &vr::Overlay, presenter: &mut Presenter, shared: &mut Option<super::SharedCtx>, card: &Card, hover: Option<Part>) {
    let tick = if card.failed() { 0 } else { super::floating::turning() };
    let look = super::floating::prompt::look_of((card, hover, orbiters_i18n::language(), tick));
    prompt.paint_with(overlay, presenter, shared, look, |p| launching::paint(p, egui::Pos2::ZERO, launching::VR_S, crate::world_notice::GROUND, card, hover));
    prompt.fade(overlay, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_floor_s_light_lies_flat_under_the_person_and_is_soft_at_its_edge() {
        let head = Matrix34 { m: [[0.0, 0.0, 1.0, 1.5], [0.0, 1.0, 0.0, 1.7], [-1.0, 0.0, 0.0, -0.5]] };
        let at = on_floor(&head);
        assert_eq!([at.m[0][3], at.m[2][3]], [1.5, -0.5]);
        assert!(at.m[1][3] < 0.02, "on the floor");
        assert_eq!([at.m[0][2], at.m[1][2], at.m[2][2]], [0.0, 1.0, 0.0], "its face up");
        let px = glow(64);
        assert_eq!(px.len(), 64 * 64 * 4);
        assert_eq!(px[3], 0, "nothing at its corner");
        assert!(px[(32 * 64 + 32) * 4 + 3] > 40);
    }
}
