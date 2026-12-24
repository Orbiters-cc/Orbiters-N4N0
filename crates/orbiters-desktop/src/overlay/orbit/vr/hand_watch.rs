//! The hand players of the people around, in a headset (batch 1214, step 4, D1 and D9): N4N0 lists the instance's
//! broadcasts; when the eye sees one's card within [`AUTO_WITHIN`], its video starts here at half volume, over that
//! screen, at the same moment as on its owner's (the sync service's clock), and follows the owner's pauses and seeks. It
//! fades where the card is not seen, its sound fades with the distance, and one plays at a time: ours first.
//!
//! A laser on it brings up the sound and a way to stop watching ([`super::hand_controls`]); what plays is its owner's.

use super::hand_controls::{Bar, Control, Shows};
use super::hand_eyes::Eyes;
use super::hand_screen::{FOLLOW, SIGHTING_HOLDS};
use crate::hand_player::recolour::Viewed;
use crate::hand_player::{volume_of_slider, Phase, Session};
use crate::ipc::N4n0Command;
use crate::overlay::floating::laser::Laser;
use crate::overlay::floating::space;
use orbiters_n4n0::hand::{Nearby, PlayerOrder, Watching};
use orbiters_n4n0::player_sync::{local_ms, PlayState};
use orbiters_openvr::{self as vr, Matrix34};
use std::time::{Duration, Instant};

/// A screen seen this close starts its video (D9).
pub(super) const AUTO_WITHIN: f32 = 4.0;
/// The sound fades from [`AUTO_WITHIN`] to nothing here; further still, the video is left.
const SILENT_AT: f32 = 7.0;
/// Its video is left after this long without seeing its card.
const UNSEEN_LEAVES: Duration = Duration::from_secs(45);
/// The slider's place it starts at: half volume, as heard (D9).
const START_SLIDER: f32 = 0.5;
/// How long a fade in or out takes.
const FADE: Duration = Duration::from_millis(400);
/// How often the position is compared with the owner's.
const SYNC_EVERY: Duration = Duration::from_millis(250);
/// Further apart than this, it jumps there; closer, the speed is nudged until they meet.
const SEEK_OVER_S: f64 = 1.0;
/// Closer than this, it is in time.
const IN_TIME_S: f64 = 0.08;
/// How much faster or slower a nudge plays, at most.
const MOST_NUDGE: f64 = 0.08;
/// After a jump, the stream settles this long before it is compared again.
const SETTLES: Duration = Duration::from_millis(1500);
/// Seeks take about this long to show the picture: a jump aims that far ahead while it plays.
const SEEK_LEAD_S: f64 = 0.3;
/// Under our own hand player (`hand_screen`), and so under every menu.
const SORT_ORDER: u32 = 4;

/// What keeps a video in time with its owner's: a jump, and the speed to play at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Nudge {
    pub seek_to: Option<f64>,
    pub rate: f64,
}

/// At `position_s` here, `target_s` at the owner's who plays at `owner_rate` (`playing`): what to do.
pub(super) fn nudge(position_s: f64, target_s: f64, playing: bool, owner_rate: f64) -> Nudge {
    let drift = position_s - target_s;
    if !playing {
        // Paused: the very picture the owner stopped on.
        let seek_to = (drift.abs() > IN_TIME_S * 2.0).then_some(target_s);
        return Nudge { seek_to, rate: owner_rate };
    }
    if drift.abs() > SEEK_OVER_S {
        return Nudge { seek_to: Some(target_s + SEEK_LEAD_S * owner_rate), rate: owner_rate };
    }
    if drift.abs() <= IN_TIME_S {
        return Nudge { seek_to: None, rate: owner_rate };
    }
    // Ahead: slower; behind: faster; by half the drift a second, within the most a nudge goes.
    Nudge { seek_to: None, rate: owner_rate * (1.0 - (drift * 0.5).clamp(-MOST_NUDGE, MOST_NUDGE)) }
}

/// How loud at `distance` meters, as a share of the slider's level.
pub(super) fn by_distance(distance: f32) -> f32 {
    if distance <= AUTO_WITHIN {
        1.0
    } else {
        ((SILENT_AT - distance) / (SILENT_AT - AUTO_WITHIN)).clamp(0.0, 1.0)
    }
}

/// The broadcast to start, among `nearby` seen at these distances: the nearest within [`AUTO_WITHIN`], its owner's video on
/// its screen, not one the person stopped watching.
pub(super) fn pick<'a>(nearby: &'a [Nearby], distance_of: impl Fn(&Nearby) -> Option<f32>, declined: &[String]) -> Option<&'a Nearby> {
    nearby
        .iter()
        .filter(|n| n.mine && !declined.contains(&n.id))
        .filter_map(|n| distance_of(n).filter(|d| *d <= AUTO_WITHIN).map(|d| (n, d)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(n, _)| n)
}

// Do not transplant a discovery pose across the independent network and
// optical size updates. In particular visibility cannot override a mismatch.
fn scale_matches(announced: Option<f32>, placed: f32) -> bool {
    announced.is_none_or(|width| (width - placed).abs() < 0.001)
}

struct Following {
    id: String,
    tag: u8,
    session: Option<Session>,
    /// Where its screen was last seen in the room, and when.
    seen: Option<(Matrix34, Instant)>,
    placed_width: Option<f32>,
    mirror: bool,
    /// When this one was started (it is left if never seen for [`UNSEEN_LEAVES`]).
    since: Instant,
    synced: Instant,
    jumped: Option<Instant>,
    rate: f64,
    volume: f32,
}

impl Following {
    fn covered(&self, visible: bool) -> bool {
        visible && self.mirror
    }

    fn lost(&self, now: Instant, visible: bool) -> bool {
        !self.covered(visible) && now.saturating_duration_since(self.seen.map_or(self.since, |(_, at)| at)) > UNSEEN_LEAVES
    }
}

#[derive(Default)]
struct WatchHistory {
    current: Option<(String, String, Instant, crate::hand_player::Viewing)>,
}

impl WatchHistory {
    fn report(&mut self, now: Instant, broadcast: &str, video: &str, visible: bool, send: impl FnOnce(&str) -> bool) {
        if self.current.as_ref().is_none_or(|(id, v, t, _)| id != broadcast || v != video || now.duration_since(*t) > UNSEEN_LEAVES) {
            self.current = Some((broadcast.into(), video.into(), now, Default::default()));
        }
        if let Some((_, _, t, viewing)) = self.current.as_mut() {
            *t = now;
            viewing.report_at(now, visible, send);
        }
    }
}

pub(super) struct HandWatch {
    history: WatchHistory,
    handle: Option<vr::OverlayHandle>,
    bar: Bar,
    following: Option<Following>,
    /// What N4N0 was told to follow.
    asked: Option<String>,
    /// Broadcasts the person stopped watching (until they leave the instance's list).
    declined: Vec<String>,
    /// The person's sound for the videos around (the slider's place) and whether it is off.
    slider: f32,
    muted: bool,
    shown: Option<Matrix34>,
    alpha: f32,
    visible: bool,
    frame: u64,
    /// The quality picker's sizes are up on the controls.
    quality_open: bool,
    uploads: (u64, u64),
    reported: Option<Instant>,
    lighting: crate::hand_player::light::Lighting,
    recolour: crate::hand_player::recolour::Recolour,
    last_turn: Option<Instant>,
}

impl HandWatch {
    pub(super) fn new() -> Self {
        Self {
            handle: None,
            bar: Bar::new("hand-player-around-bar", SORT_ORDER + 1),
            following: None,
            history: Default::default(),
            asked: None,
            declined: Vec::new(),
            slider: START_SLIDER,
            muted: false,
            shown: None,
            alpha: 0.0,
            visible: false,
            frame: 0,
            quality_open: false,
            uploads: (0, 0),
            reported: None,
            lighting: Default::default(),
            recolour: Default::default(),
            last_turn: None,
        }
    }

    /// Something to look for or to show.
    pub(super) fn active(&self) -> bool {
        self.following.is_some() || self.visible || self.asked.is_some()
    }

    /// The cards to look for: those of the instance's broadcasts with their owner's video on the screen.
    pub(super) fn aims(&self, snap: &crate::state::Snapshot) -> Vec<super::hand_eyes::Aim> {
        let Some(around) = snap.n4n0.around.as_ref() else { return Vec::new() };
        let width_of = |n: &Nearby| {
            let watched = around.watching.as_ref().filter(|w| w.id == n.id).and_then(|w| w.state.as_ref()).and_then(|s| s.size_m);
            watched.unwrap_or(orbiters_contracts::n4n0::player::WIDTHS[0])
        };
        // The one followed is followed by its corners too, from where its video is shown (the video covers its tag).
        let prior = |n: &Nearby| self.shown.filter(|_| self.visible && self.following.as_ref().is_some_and(|f| f.id == n.id));
        around.nearby.iter().filter(|n| n.mine).map(|n| super::hand_eyes::Aim { key: u16::from(n.tag), width: width_of(n), prior: prior(n), prior_width: self.following.as_ref().filter(|f| f.id == n.id).and_then(|f| f.placed_width) }).collect()
    }

    pub(super) fn destroy(&self, overlay: &vr::Overlay) {
        if let Some(h) = self.handle {
            let _ = overlay.destroy(h);
        }
        self.bar.destroy(overlay);
    }

    fn say(&mut self, backend: &crate::backend::Ctl, id: Option<String>) {
        if self.asked != id {
            crate::overlay::vr_log::line(if id.is_some() { "hand player around: following" } else { "hand player around: none followed" }); // i18n: not shown (a log's line)
            self.asked = id.clone();
            backend.n4n0(N4n0Command::Player { order: PlayerOrder::Watch { id } });
        }
    }

    pub(super) fn reset(&mut self, overlay: &vr::Overlay, backend: &crate::backend::Ctl) {
        self.leave(backend);
        self.history = Default::default();
        self.declined.clear();
        self.shown = None;
        self.lighting = Default::default();
        self.recolour = Default::default();
        self.alpha = 0.;
        self.visible = false;
        self.frame = 0;
        self.bar.forget(overlay);
        if let Some(h) = self.handle {
            let _ = overlay.hide(h);
            let _ = overlay.set_color(h, [1.;3]);
        }
    }

    fn leave(&mut self, backend: &crate::backend::Ctl) {
        self.following = None;
        self.say(backend, None);
    }

    /// A turn: which one plays, in time with its owner, where its screen is. `ours`: our own hand player is open (it plays,
    /// and none of the others). Returns the lasers to draw on it.
    pub(super) fn turn(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, eyes: &Eyes, ours: bool, menus_up: bool) -> [Option<Laser>; 2] {
        let now = Instant::now();
        let dt = self.last_turn.map_or(Duration::ZERO, |t| now - t);
        self.last_turn = Some(now);
        let around = cx.snap.n4n0.around.clone().unwrap_or_default();
        if cx.snap.n4n0.around.is_some() {
            self.declined.retain(|id| around.nearby.iter().any(|n| &n.id == id));
        }
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        cx.steamvr.predicted_poses(vr::Universe::Standing, 0.0, &mut poses);
        let head = space::position(&poses[0].device_to_absolute);
        let distance = |pose: &Matrix34| {
            let p = space::position(pose);
            ((p[0] - head[0]).powi(2) + (p[1] - head[1]).powi(2) + (p[2] - head[2]).powi(2)).sqrt()
        };
        // Which one: the one followed while it lasts, else the nearest seen.
        if let Some(f) = self.following.as_mut() {
            if let Some(s) = eyes.sighting(u16::from(f.tag)) {
                if f.seen.is_none_or(|(_, at)| at < s.at) {
                    f.seen = Some((s.world, s.at));
                    f.placed_width = Some(s.width);
                    f.mirror = s.mirror;
                }
            }
        }
        let leave = self.following.as_ref().is_some_and(|f| {
            let listed = around.nearby.iter().any(|n| n.id == f.id);
            let ended = around.watching.as_ref().is_some_and(|w| w.id == f.id && w.gone);
            let far = f.seen.is_some_and(|(pose, _)| distance(&pose) > SILENT_AT);
            ours || !listed || ended || far || f.lost(now, self.visible)
        });
        if leave {
            self.leave(cx.backend);
        }
        if self.following.is_none() && !ours && !menus_up {
            let fresh = |n: &Nearby| eyes.seen(n.tag).filter(|(_, at)| at.elapsed() < SIGHTING_HOLDS).map(|(pose, _)| distance(&pose));
            if let Some(n) = pick(&around.nearby, fresh, &self.declined) {
                // Another card, elsewhere: its light is not the last one's.
                self.recolour = Default::default();
                self.following = Some(Following { id: n.id.clone(), tag: n.tag, session: None, seen: eyes.seen(n.tag), placed_width: eyes.sighting(u16::from(n.tag)).map(|s| s.width), mirror: eyes.sighting(u16::from(n.tag)).is_some_and(|s| s.mirror), since: now, synced: now, jumped: None, rate: 1.0, volume: -1.0 });
                self.say(cx.backend, Some(n.id.clone()));
            }
        }
        if self.following.is_none() && self.asked.is_some() {
            self.say(cx.backend, None);
        }
        // What plays, in time with the owner's.
        let watching = self.following.as_ref().and_then(|f| around.watching.as_ref().filter(|w| w.id == f.id)).cloned();
        let (slider, muted) = (self.slider, self.muted);
        if let Some(f) = self.following.as_mut() {
            let before = f.session.as_ref().map(|s| s.opened);
            follow(f, watching.as_ref(), slider, muted, f.seen.map_or(AUTO_WITHIN, |(pose, _)| distance(&pose)));
            if before != f.session.as_ref().map(|s| s.opened) {
                self.frame = 0;
                self.recolour.restart();
                self.uploads = (0, 0);
                self.reported = Some(now);
            }
        }
        let state = watching.as_ref().and_then(|w| w.state.clone());
        let width = self.following.as_ref().and_then(|f| f.placed_width).or_else(|| state.as_ref().and_then(|s| s.size_m)).unwrap_or(orbiters_contracts::n4n0::player::WIDTHS[0]);
        let height = width / crate::hand_player::quad5::card::ASPECT;
        // Where: over its screen while seen, faded out where it is not.
        let fresh = self.following.as_ref().and_then(|f| f.seen).filter(|(_, at)| at.elapsed() < SIGHTING_HOLDS).map(|(pose, _)| pose);
        // A remote hand can move independently while our movie covers
        // the eye. Keep the subscription, never the stale room transform.
        // Releasing the texture exposes the tag for another optical fix.
        let target = fresh.filter(|_| scale_matches(state.as_ref().and_then(|s| s.size_m), width) && state.is_some());
        let has_picture = self.following.as_ref().and_then(|f| f.session.as_ref()).is_some_and(|s| !s.state().ended);
        let want = if target.is_some() && has_picture && !ours { 1.0 } else { 0.0 };
        let step = dt.as_secs_f32() / FADE.as_secs_f32();
        self.alpha = if want > self.alpha { (self.alpha + step).min(want) } else { (self.alpha - step).max(want) };
        if let Some(pose) = target {
            self.shown = Some(self.shown.filter(|_| self.visible).map_or(pose, |shown| super::hand_screen::ease(&shown, &pose, FOLLOW)));
        }
        if target.is_none() && self.alpha == 0. {
            self.shown = None;
        }
        if self.handle.is_none() && self.following.is_some() {
            let Ok(h) = crate::overlay::slots::create(cx.overlay, &format!("{key}.hand-player-around"), "Orbiters hand player, someone near") else { return [None, None] }; // i18n: not shown (a name for SteamVR)
            let _ = cx.overlay.set_sort_order(h, SORT_ORDER);
            self.handle = Some(h);
        }
        let Some(handle) = self.handle else { return [None, None] };
        if let Some(shown) = self.shown {
            let _ = cx.overlay.set_width_in_meters(handle, width);
            let _ = cx.overlay.set_transform_absolute(handle, &shown);
        }
        let room = self.following.as_ref().and_then(|f| eyes.room(u16::from(f.tag), now, width));
        if let Some(tint) = self.lighting.adapt(now, room, cx.snap.settings.n4n0.player_adapt_light, self.recolour.by_the_card()) {
            let _ = cx.overlay.set_color(handle, tint);
        }
        // Pictures only while they show: under a menu, or the screen not seen, none is drawn, copied or uploaded.
        if let Some(s) = self.following.as_mut().and_then(|f| f.session.as_mut()) {
            s.set_shown(has_picture && target.is_some() && !ours && !menus_up);
        }
        if let Some(seen) = self.following.as_ref().and_then(|f| eyes.sighting(u16::from(f.tag))) {
            self.recolour.seen(seen.at, &seen.light);
        }
        let from = self.shown.map(|pose| Viewed::new(&pose, head, width)).unwrap_or_default();
        if let Some(next) = self.following.as_ref().and_then(|f| f.session.as_ref())
            .filter(|_| has_picture && target.is_some() && !ours && !menus_up)
            .and_then(|s| self.recolour.next(now, cx.snap.settings.n4n0.player_adapt_light, from, self.frame, |after| s.frame_after(after))) {
            let frame = next.frame().clone();
            if cx.presenter.show_part(cx.overlay, handle, next.rgba(), frame.width, frame.height, [0, 0, frame.width, frame.height]) {
                self.frame = frame.serial;
                self.uploads.0 += 1;
                self.uploads.1 += frame.rgba.len() as u64;
            }
            self.recolour.shown(next);
        }
        if self.alpha > 0.0 && self.shown.is_some() && self.frame > 0 && !menus_up && has_picture && !ours {
            let _ = cx.overlay.set_alpha(handle, self.alpha);
            if !self.visible {
                self.visible = cx.overlay.show(handle).is_ok();
            }
        } else if self.visible {
            let _ = cx.overlay.hide(handle);
            self.visible = false;
            if self.following.is_none() {
                self.shown = None;
                self.frame = 0;
            }
        }
        if let Some(f) = &self.following {
            if let Some(s) = &f.session {
                let shown = self.visible && self.alpha > 0. && self.frame > 0 && fresh.is_some() && !ours;
                if self.reported.is_some_and(|at| now.duration_since(at) >= Duration::from_secs(3)) {
                    self.reported = Some(now);
                    let st = s.state();
                    let age_ms = f.seen.map(|(_, at)| now.saturating_duration_since(at).as_millis());
                    let announced = state.as_ref().and_then(|s| s.size_m);
                    crate::vr_log::line(&format!(
                        "hand player viewer: native={}x{} texture={}x{} transfers={} uploads={} bytes={} age_ms={age_ms:?} mirror={} announced_m={announced:?} placed_m={width} visible={shown}", // i18n: not shown (diagnostic)
                        st.native_width, st.native_height, st.width, st.height, st.frames, self.uploads.0, self.uploads.1, f.mirror
                    ));
                }
                self.history.report(now, &f.id, &s.video_id, shown, |token|
                    cx.backend.video_viewed(token.to_owned(), s.video_id.clone(), s.title.clone()));
            }
        }
        if ours {
            // Ours has the lasers and the triggers.
            self.bar.hide(cx.overlay);
            return [None, None];
        }
        // The controls: the sound and stopping.
        let session = self.following.as_ref().and_then(|f| f.session.as_ref());
        let st = session.map(Session::state).unwrap_or_default();
        let shows = Shows {
            position_s: st.position_s,
            duration_s: st.duration_s,
            live: st.live,
            playing: state.as_ref().is_some_and(|s| s.playing),
            mine: true,
            viewer: true,
            volume: self.slider,
            muted: self.muted,
            ..Default::default()
        };
        // Their own quality picker: what this person sees of the video near them, nobody else's.
        let shows = super::hand_controls::with_quality(shows, session, self.quality_open);
        let devices = [vr::ControllerRole::LeftHand, vr::ControllerRole::RightHand].map(|role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < vr::MAX_DEVICES && poses[d as usize].pose_is_valid));
        let placed = self.shown.filter(|_| self.visible && self.alpha > 0.5 && !menus_up && !cx.dashboard && cx.in_game);
        let (pressed, lasers) = self.bar.turn(cx, key, placed, width, height, shows, &poses, devices);
        if !self.bar.up() {
            self.quality_open = false;
        }
        match pressed {
            Some(Control::Quality) => self.quality_open = !self.quality_open,
            Some(Control::Choose(i)) => {
                self.quality_open = false;
                if let Some(s) = self.following.as_mut().and_then(|f| f.session.as_mut()) {
                    if let Some(q) = crate::hand_player::quality::choices(&s.qualities()).get(usize::from(i)) {
                        s.set_quality(*q);
                    }
                }
            }
            Some(Control::Mute) => self.muted = !self.muted,
            Some(Control::Volume(v)) => {
                self.muted = false;
                self.slider = v;
            }
            Some(Control::Close) => {
                self.history = Default::default();
                if let Some(f) = &self.following {
                    self.declined.push(f.id.clone());
                }
                self.bar.forget(cx.overlay);
                cx.actions.player_hidden("stopped watching"); // i18n: not shown (diagnostics)
                self.leave(cx.backend);
                return [None, None];
            }
            _ => {}
        }
        lasers
    }
}

/// The followed video against what its owner says: started, changed, paused, kept in time, at its volume.
fn follow(f: &mut Following, watching: Option<&Watching>, slider: f32, muted: bool, distance: f32) {
    let Some((state, offset)) = watching.and_then(|w| Some((w.state.as_ref()?, w.offset_ms?))) else { return };
    // The owner's world video (mode A): nothing of ours over the screen.
    if state.mode != "mine" {
        f.session = None;
        return;
    }
    let target = |state: &PlayState| state.position_at(local_ms() + offset);
    let playing = state.playing && !state.ad;
    if f.session.as_ref().is_none_or(|s| s.video_id != state.video) {
        let volume = if muted { 0.0 } else { volume_of_slider(slider) * by_distance(distance) };
        let mut session = Session::watch(&state.video, &state.title, if state.live { 0.0 } else { target(state) }, volume);
        if !playing {
            session.pause();
        }
        f.session = Some(session);
        f.volume = volume;
        f.jumped = None;
        f.rate = 1.0;
    }
    let Some(session) = f.session.as_mut() else { return };
    session.poll();
    let volume = if muted { 0.0 } else { volume_of_slider(slider) * by_distance(distance) };
    if (volume - f.volume).abs() > 0.01 {
        session.set_volume(volume);
        f.volume = volume;
    }
    if f.synced.elapsed() < SYNC_EVERY {
        return;
    }
    f.synced = Instant::now();
    if playing == session.paused() {
        if playing {
            session.play();
        } else {
            session.pause();
        }
    }
    if session.phase() != Phase::Playing {
        // Still opening: it starts where the owner will be.
        if !state.live {
            session.seek(target(state));
        }
        return;
    }
    let st = session.state();
    if state.live || !st.ready || st.seeking || st.buffering || f.jumped.is_some_and(|t| t.elapsed() < SETTLES) {
        return;
    }
    let n = nudge(st.position_s, target(state), playing, state.rate);
    if let Some(to) = n.seek_to {
        crate::overlay::vr_log::line(&format!("hand player around: at {:.2} s, the owner at {:.2} s: to {to:.2} s", st.position_s, target(state))); // i18n: not shown (a log's line)
        session.seek(to);
        f.jumped = Some(Instant::now());
    }
    if (n.rate - f.rate).abs() > 0.004 {
        session.set_rate(n.rate);
        f.rate = n.rate;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_apart_it_jumps_close_it_nudges_in_time_it_plays_as_the_owner() {
        // Two seconds behind: a jump, a little ahead of the owner for the seek's time.
        let n = nudge(10.0, 12.0, true, 1.0);
        assert_eq!(n.seek_to, Some(12.0 + SEEK_LEAD_S));
        // Half a second ahead: slower until they meet.
        let n = nudge(12.5, 12.0, true, 1.0);
        assert_eq!(n.seek_to, None);
        assert!(n.rate < 1.0 && n.rate >= 1.0 - MOST_NUDGE, "{n:?}");
        // A little behind: faster.
        assert!(nudge(11.8, 12.0, true, 1.0).rate > 1.0);
        // In time: the owner's own speed.
        assert_eq!(nudge(12.05, 12.0, true, 1.5), Nudge { seek_to: None, rate: 1.5 });
        // Paused: the very picture, even a little apart.
        assert_eq!(nudge(12.3, 12.0, false, 1.0).seek_to, Some(12.0));
        assert_eq!(nudge(12.05, 12.0, false, 1.0).seek_to, None);
    }

    #[test]
    fn half_volume_within_four_meters_then_fading() {
        assert_eq!(by_distance(1.0), 1.0);
        assert_eq!(by_distance(AUTO_WITHIN), 1.0);
        assert!((by_distance((AUTO_WITHIN + SILENT_AT) / 2.0) - 0.5).abs() < 1e-5);
        assert_eq!(by_distance(SILENT_AT + 1.0), 0.0);
        assert_eq!(volume_of_slider(START_SLIDER), 0.25, "half as heard");
    }

    #[test]
    fn the_nearest_screen_within_four_meters_plays_unless_declined_or_showing_the_world_s_video() {
        let n = |id: &str, tag: u8, mine: bool| Nearby { id: id.into(), tag, by: None, video: "v".into(), title: String::new(), mine };
        let nearby = [n("far", 1, true), n("near", 2, true), n("world", 3, false), n("nearer", 4, true)];
        let at = |d: &[(u8, f32)]| {
            let d = d.to_vec();
            move |x: &Nearby| d.iter().find(|(t, _)| *t == x.tag).map(|(_, d)| *d)
        };
        let seen = [(1, 5.0), (2, 2.0), (3, 0.5), (4, 1.5)];
        assert_eq!(pick(&nearby, at(&seen), &[]).map(|x| x.id.as_str()), Some("nearer"));
        assert_eq!(pick(&nearby, at(&seen), &["nearer".into()]).map(|x| x.id.as_str()), Some("near"));
        assert_eq!(pick(&nearby, at(&[(1, 5.0), (3, 0.5)]), &[]).map(|x| x.id.as_str()), None, "beyond 4 m, or the world's video");
    }
}

#[test]
fn mirror_coverage_outlives_the_reader_cache_but_not_the_overlay() {
    let now = Instant::now();
    for mirror in [false, true] {
        let f = Following {
            id: "broadcast".into(), tag: 42, session: None, seen: Some((Matrix34::IDENTITY, now)),
            placed_width: Some(0.6), mirror, since: now, synced: now, jumped: None, rate: 1., volume: 0.,
        };
        for seconds in [1, 45, 46, 60, 61, 120, 600] {
            for visible in [false, true] {
                assert_eq!(f.lost(now + Duration::from_secs(seconds), visible), seconds > 45 && !(visible && mirror));
            }
        }
    }
}

#[test]
fn nearby_history_requires_visible_picture_and_survives_automatic_rejoin() {
    let mut history = WatchHistory::default();
    let mut count = 0;
    let t = Instant::now();
    for ms in [2500, 3500, 4000, 7000, 53000] {
        let at = t + Duration::from_millis(ms);
        history.report(at, "broadcast", "video", ms >= 4000, |_| { count += 1; true });
        assert_eq!(count, if ms < 4000 { 0 } else if ms < 53000 { 1 } else { 2 });
    }
}

#[test]
fn discovery_size_must_not_cover_a_larger_broadcast() {
    assert!(!scale_matches(Some(1.2), 0.6));
    assert!(scale_matches(Some(1.2), 1.2));
    assert!(scale_matches(None, 0.6));
}
