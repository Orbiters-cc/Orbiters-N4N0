//! The video's still picture, shown on the hand screen and in the window's player from the press until its first moving
//! picture (batch 1230, F9: owner's yes 2026-12-20). It is the thumbnail YouTube's lists already show
//! (`youtube::thumbnail_url`, 320 x 180): no other request is made of anyone. The last few are kept in memory, so a
//! video pressed from a list it was just seen in, or played again, shows at once.

use orbiters_core::locks::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

/// A decoded thumbnail, RGBA.
pub struct Still {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The newest kept first.
fn kept() -> &'static Mutex<VecDeque<(String, Arc<Still>)>> {
    static KEPT: OnceLock<Mutex<VecDeque<(String, Arc<Still>)>>> = OnceLock::new();
    KEPT.get_or_init(|| Mutex::new(VecDeque::new()))
}

const KEEP: usize = 12;

/// The still of `video_id`, as it arrives: `None` until then (or when it cannot be had).
#[derive(Clone, Default)]
pub struct Fetch(Arc<Mutex<Option<Arc<Still>>>>);

impl Fetch {
    /// Starts fetching (at once from memory when kept). `repaint` is called when it is there.
    pub fn start(video_id: &str, repaint: Arc<dyn Fn() + Send + Sync>) -> Self {
        let fetch = Self::default();
        if cfg!(test) || !super::resolve::is_video_id(video_id) {
            return fetch;
        }
        if let Some(still) = kept().locked().iter().find(|(id, _)| id == video_id).map(|(_, s)| s.clone()) {
            *fetch.0.locked() = Some(still);
            return fetch;
        }
        let (slot, id) = (fetch.0.clone(), video_id.to_string());
        let _ = std::thread::Builder::new().name("hand-player-still".into()).spawn(move || {
            let Some(still) = orbiters_n4n0_core::youtube::thumbnail(&id).ok().and_then(|jpeg| decode(&jpeg)) else { return };
            let still = Arc::new(still);
            {
                let mut kept = kept().locked();
                kept.retain(|(k, _)| *k != id);
                kept.push_front((id, still.clone()));
                kept.truncate(KEEP);
            }
            *slot.locked() = Some(still);
            repaint();
        });
        fetch
    }

    #[cfg(test)]
    pub(super) fn of(still: Still) -> Self {
        Self(Arc::new(Mutex::new(Some(Arc::new(still)))))
    }

    pub fn ready(&self) -> Option<Arc<Still>> {
        self.0.locked().clone()
    }
}

fn decode(jpeg: &[u8]) -> Option<Still> {
    let image = image::load_from_memory(jpeg).ok()?.into_rgba8();
    Some(Still { width: image.width(), height: image.height(), rgba: image.into_raw() })
}
