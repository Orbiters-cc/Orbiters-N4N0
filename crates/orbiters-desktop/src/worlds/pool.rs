//! One pool of picture loaders for the whole process (batch 1230, "pictures-lists"): every page's set of pictures
//! ([`super::Pictures`]) hands its requests here instead of keeping three loader threads of its own.
//!
//! - [`LOADERS`] pictures are read at once, the newest asked first (what is on screen now: a set asks again, every frame,
//!   for what it shows, which brings it forward).
//! - A picture asked by two sets (a page and a card, Home and Events) is read once and handed to both.
//! - Pictures asked of VRChat through the service wait for VRChat's own pace (one a second): at most
//!   [`THROUGH_VRCHAT`] loaders wait on it, so that Orbiters' and this computer's pictures never queue behind them.
//! - A set that lets a request go (scrolled past, the page closed) takes it out; nobody left asking, it is not read.

use super::{Loaded, Picture};
use orbiters_core::locks::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Loaders reading at once.
pub(super) const LOADERS: usize = 8;
/// Of those, the most that may be waiting on VRChat's pace.
const THROUGH_VRCHAT: usize = 2;

/// Where a set wants a picture handed: its own list of what arrived, and the interface to wake.
#[derive(Clone)]
pub(super) struct Asker {
    pub set: u64,
    pub done: Arc<Mutex<Vec<Loaded>>>,
    pub ctx: egui::Context,
    pub backend: Option<crate::backend::Ctl>,
}

#[derive(Default)]
struct State {
    /// Waiting to be read, the newest asked last.
    queue: Vec<Picture>,
    /// Who asked for each picture waiting or being read.
    askers: HashMap<Picture, Vec<Asker>>,
    reading: HashSet<Picture>,
    through_vrchat: usize,
    started: usize,
}

pub(super) struct Pool {
    state: Mutex<State>,
    ready: Condvar,
}

pub(super) fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Pool { state: Mutex::default(), ready: Condvar::new() })
}

/// Read through the service, at VRChat's pace.
fn through_vrchat(p: &Picture) -> bool {
    matches!(p, Picture::Profile { .. } | Picture::World { .. } | Picture::Avatar { .. } | Picture::Wide { .. })
}

impl Pool {
    /// `asker` wants `picture`: read (once, whoever else asks) and handed to it.
    pub(super) fn ask(&'static self, picture: &Picture, asker: Asker) {
        let mut st = self.state.locked();
        let askers = st.askers.entry(picture.clone()).or_default();
        if !askers.iter().any(|a| a.set == asker.set) {
            askers.push(asker);
        }
        if !st.reading.contains(picture) {
            if let Some(i) = st.queue.iter().position(|p| p == picture) {
                let p = st.queue.remove(i);
                st.queue.push(p);
            } else {
                st.queue.push(picture.clone());
            }
        }
        if st.started < LOADERS {
            st.started += 1;
            let n = st.started;
            std::thread::Builder::new().name(format!("pictures-{n}")).spawn(move || self.load()).expect("picture loader");
        }
        drop(st);
        self.ready.notify_one();
    }

    /// Brings a waiting picture forward (it is on screen); whether it is waiting.
    pub(super) fn forward(&self, picture: &Picture) -> bool {
        let mut st = self.state.locked();
        let Some(i) = st.queue.iter().position(|p| p == picture) else { return false };
        let p = st.queue.remove(i);
        st.queue.push(p);
        true
    }

    /// The set `set` no longer wants the pictures `gone` says: a picture nobody else asked for leaves the queue.
    pub(super) fn let_go(&self, set: u64, gone: impl Fn(&Picture) -> bool) {
        let mut st = self.state.locked();
        let State { queue, askers, .. } = &mut *st;
        askers.retain(|p, list| {
            if gone(p) {
                list.retain(|a| a.set != set);
            }
            !list.is_empty()
        });
        queue.retain(|p| askers.contains_key(p));
    }

    /// A loader: the newest picture that may be read now, until the process ends.
    fn load(&'static self) {
        loop {
            let (picture, asker) = {
                let mut st = self.state.locked();
                loop {
                    let full = st.through_vrchat >= THROUGH_VRCHAT;
                    if let Some(i) = st.queue.iter().rposition(|p| !(full && through_vrchat(p))) {
                        let p = st.queue.remove(i);
                        if let Some(a) = st.askers.get(&p).and_then(|l| l.first()).cloned() {
                            st.reading.insert(p.clone());
                            if through_vrchat(&p) {
                                st.through_vrchat += 1;
                            }
                            break (p, a);
                        }
                        continue;
                    }
                    st = self.ready.wait_locked(st);
                }
            };
            let vrchat = through_vrchat(&picture);
            super::read_one(&picture, &asker);
            if vrchat {
                let mut st = self.state.locked();
                st.through_vrchat -= 1;
                drop(st);
                self.ready.notify_one();
            }
        }
    }

    /// Hands what was read to every set that asks for it now; `last`: the picture is done (not a stand-in before it).
    pub(super) fn deliver(&self, picture: &Picture, image: Result<Option<egui::ColorImage>, ()>, interim: bool) {
        let askers = {
            let mut st = self.state.locked();
            if interim {
                st.askers.get(picture).cloned().unwrap_or_default()
            } else {
                st.reading.remove(picture);
                st.askers.remove(picture).unwrap_or_default()
            }
        };
        for a in askers {
            a.done.locked().push((picture.clone(), image.clone(), interim));
            orbiters_ui::anim::wake(&a.ctx);
        }
    }
}
