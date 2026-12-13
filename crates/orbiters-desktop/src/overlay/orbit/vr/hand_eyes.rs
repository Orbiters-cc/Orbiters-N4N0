//! One reader of the left eye for every hand player screen looked for (batch 1214): ours while our video is on it, and
//! those of the people around who play one ([`super::hand_watch`]). It reads only while there is a card to look for, and
//! ends after a while without any.

use orbiters_openvr::Matrix34;
use std::time::{Duration, Instant};

/// A sighting older than this is forgotten.
const KEPT: Duration = Duration::from_secs(60);
/// The reader ends after this long with nothing to look for (it starts again at the next card).
#[cfg(windows)]
const IDLE_ENDS: Duration = Duration::from_secs(30);

pub(super) struct Eyes {
    #[cfg(windows)]
    watch: Option<crate::hand_player::screen_watch::ScreenWatch>,
    #[cfg(windows)]
    idle_since: Option<Instant>,
    /// Each card's last place in the room, and when the eye saw it there.
    seen: Vec<(u8, Matrix34, Instant)>,
}

impl Eyes {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(windows)]
            watch: None,
            #[cfg(windows)]
            idle_since: None,
            seen: Vec::new(),
        }
    }

    /// A turn: the cards in `aims` (tag, screen width in meters) are looked for; what the reader saw since is taken.
    pub(super) fn turn(&mut self, cx: &super::Cx<'_, '_>, aims: &[(u8, f32)]) {
        #[cfg(windows)]
        {
            use orbiters_openvr as vr;
            if aims.is_empty() {
                let since = *self.idle_since.get_or_insert_with(Instant::now);
                if since.elapsed() > IDLE_ENDS {
                    self.finish();
                }
            } else {
                self.idle_since = None;
                if self.watch.is_none() {
                    if let Ok(compositor) = cx.steamvr.compositor() {
                        self.watch = Some(crate::hand_player::screen_watch::ScreenWatch::start(
                            compositor.mirror_source(),
                            cx.steamvr.head_pose_source(),
                            cx.steamvr.dxgi_adapter_index(),
                            cx.steamvr.eye_to_head(vr::compositor::Eye::Left),
                            cx.steamvr.projection_raw(vr::compositor::Eye::Left),
                        ));
                    }
                }
            }
            if let Some(w) = &self.watch {
                w.aim(aims);
                for (tag, s) in w.take() {
                    self.seen.retain(|(t, ..)| *t != tag);
                    self.seen.push((tag, s.world, s.at));
                }
            }
        }
        #[cfg(not(windows))]
        let _ = (cx, aims);
        self.seen.retain(|(.., at)| at.elapsed() < KEPT);
    }

    /// Where card `tag` was last seen in the room, and when.
    pub(super) fn seen(&self, tag: u8) -> Option<(Matrix34, Instant)> {
        self.seen.iter().find(|(t, ..)| *t == tag).map(|(_, pose, at)| (*pose, *at))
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
