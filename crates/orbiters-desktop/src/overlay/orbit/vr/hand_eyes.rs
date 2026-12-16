//! One reader of the left eye for every hand player screen looked for (batch 1214): ours while our video is on it, and
//! those of the people around who play one ([`super::hand_watch`]). It reads only while there is a card to look for, and
//! ends after a while without any.

pub(super) use crate::hand_player::screen_watch::{Aim, Sighting};
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;

/// A sighting older than this is forgotten.
const KEPT: Duration = Duration::from_secs(60);
/// The reader ends after this long with nothing to look for (it starts again at the next card).
#[cfg(windows)]
const IDLE_ENDS: Duration = Duration::from_secs(30);

#[cfg(windows)]
#[derive(Default)]
struct Retry(Option<Instant>);

#[cfg(windows)]
impl Retry {
    fn start(&mut self, now: Instant, alive: bool) -> bool {
        if alive || self.0.is_some_and(|t| now < t) { return false; }
        self.0 = Some(now + Duration::from_secs(2));
        true
    }
}

#[cfg(windows)]
#[test]
fn reader_start_failure() {
    let t = Instant::now();
    for success in [false, true] {
        let mut retry = Retry::default();
        let mut starts = 0;
        for i in 0..120*90 {
            if retry.start(t + Duration::from_secs_f32(i as f32 / 90.), success && starts >= 2) {
                starts += 1;
            }
        }
        assert_eq!(starts, if success { 2 } else { 60 });
    }
}

pub(super) struct Eyes {
    #[cfg(windows)]
    watch: Option<crate::hand_player::screen_watch::ScreenWatch>,
    #[cfg(windows)]
    idle_since: Option<Instant>,
    #[cfg(windows)]
    retry: Retry,
    /// Each card's last sighting (its key: a broadcast's tag, or `screen_watch::NO_WORLD_VIDEO`).
    seen: Vec<(u16, Sighting)>,
}

impl Eyes {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(windows)]
            watch: None,
            #[cfg(windows)]
            idle_since: None,
            #[cfg(windows)]
            retry: Retry::default(),
            seen: Vec::new(),
        }
    }

    /// A turn: the cards in `aims` are looked for; what the reader saw since is taken.
    pub(super) fn turn(&mut self, cx: &super::Cx<'_, '_>, aims: &[Aim], share: f32, moved: [f32; 2], viewer: bool) {
        #[cfg(windows)]
        {
            use orbiters_openvr as vr;
            if aims.is_empty() {
                let since = *self.idle_since.get_or_insert_with(std::time::Instant::now);
                if since.elapsed() > IDLE_ENDS {
                    self.finish();
                }
            } else {
                self.idle_since = None;
                if self.watch.as_ref().is_some_and(|w| w.finished()) {
                    self.watch.take();
                }
                if self.retry.start(Instant::now(), self.watch.is_some()) {
                    if let Ok(compositor) = cx.steamvr.compositor() {
                        self.watch = Some(crate::hand_player::screen_watch::ScreenWatch::start(
                            compositor.mirror_source(),
                            cx.steamvr.head_pose_source(),
                            cx.steamvr.dxgi_adapter_index(),
                            cx.steamvr.eye_to_head(vr::compositor::Eye::Left),
                            cx.steamvr.projection_raw(vr::compositor::Eye::Left),
                            share, moved,
                        ));
                    }
                }
            }
            if let Some(w) = &self.watch {
                let hand = |role| cx.steamvr.controller_index(role).filter(|&d| (d as usize) < vr::MAX_DEVICES);
                w.aim(aims, [hand(vr::ControllerRole::LeftHand), hand(vr::ControllerRole::RightHand)], viewer);
                for (key, s) in w.take() {
                    self.seen.retain(|(k, _)| *k != key);
                    self.seen.push((key, s));
                }
            }
        }
        #[cfg(not(windows))]
        let _ = (cx, aims, share, moved, viewer);
        self.seen.retain(|(_, s)| s.at.elapsed() < KEPT);
    }

    pub(super) fn room(&self, key: u16, now: std::time::Instant, width: f32) -> Option<[f32; 3]> {
        let direct = self.sighting(key).and_then(|s| s.fresh_room(now, width));
        #[cfg(windows)]
        let direct = direct.or_else(|| self.watch.as_ref()?.room(key, now, width));
        direct
    }

    /// Where broadcast `tag`'s card was last seen in the room, and when.
    pub(super) fn seen(&self, tag: u8) -> Option<(orbiters_openvr::Matrix34, std::time::Instant)> {
        self.sighting(u16::from(tag)).map(|s| (s.world, s.at))
    }

    /// The last sighting of the card with `key`.
    pub(super) fn sighting(&self, key: u16) -> Option<Sighting> {
        self.seen.iter().find(|(k, _)| *k == key).map(|(_, s)| *s)
    }

    /// Drop old results without joining a D3D worker on the display thread.
    pub(super) fn invalidate(&mut self) {
        self.seen.clear();
        #[cfg(windows)]
        if let Some(w) = &self.watch { w.invalidate(); }
    }

    /// The reader ends (at teardown, before the borrowed SteamVR client dies, or after a while without cards).
    pub(super) fn finish(&mut self) {
        #[cfg(windows)]
        {
            if let Some(mut w) = self.watch.take() {
                w.finish();
            }
            self.idle_since = None;
        }
    }
}
