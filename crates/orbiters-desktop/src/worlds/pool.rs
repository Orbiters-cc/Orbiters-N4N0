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
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

/// Loaders reading at once.
pub(super) const LOADERS: usize = 8;
/// Of those, the most that may be waiting on VRChat's pace.
const THROUGH_VRCHAT: usize = 2;
/// When a loader that could not be started is tried again, where there is none.
const AGAIN: Duration = Duration::from_secs(1);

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
            self.one_more(&mut st, |n| self.loader(n));
        }
        drop(st);
        self.ready.notify_one();
    }

    fn loader(&'static self, n: usize) -> std::io::Result<()> {
        std::thread::Builder::new().name(format!("pictures-{n}")).spawn(move || self.load()).map(drop)
    }

    /// Starts one that reads. The system may refuse it (production 60696: no memory left, and the window ended there): the others read what
    /// waits, and where there is none yet, whoever waits for a picture looks again in a moment ([`Self::forward`]).
    fn one_more(&self, st: &mut State, start: impl FnOnce(usize) -> std::io::Result<()>) {
        let started = start(st.started + 1);
        if started.is_ok() {
            st.started += 1;
        } else if st.started == 0 {
            st.askers.values().flatten().for_each(|a| a.ctx.request_repaint_after(AGAIN));
        }
        started.or_log("a thread could not be started"); // i18n: not shown (the log)
    }

    /// Brings a waiting picture forward (it is on screen); whether it is waiting.
    pub(super) fn forward(&'static self, picture: &Picture) -> bool {
        let mut st = self.state.locked();
        if st.started == 0 && !st.queue.is_empty() {
            self.one_more(&mut st, |n| self.loader(n));
        }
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

/// 60696: the system had no memory for a thread, and the window ended.
#[test]
fn a_loader_that_cannot_be_started_is_started_later() {
    let pool = Pool { state: Mutex::default(), ready: Condvar::new() };
    let (tx, rx) = std::sync::mpsc::channel();
    let ctx = egui::Context::default();
    ctx.set_request_repaint_callback(move |asked| drop(tx.send(asked.delay)));
    let mut st = pool.state.locked();
    let picture = Picture::Session("a session".into());
    st.askers.insert(picture, vec![Asker { set: 1, done: Arc::default(), ctx, backend: None }]);
    pool.one_more(&mut st, |n| Err(std::io::Error::from_raw_os_error(if n == 1 { 1455 } else { 0 })));
    assert_eq!((st.started, rx.try_iter().last()), (0, Some(AGAIN)), "the page looks again");
    pool.one_more(&mut st, |_| Ok(()));
    pool.one_more(&mut st, |_| Err(std::io::Error::from_raw_os_error(1455)));
    assert_eq!((st.started, rx.try_iter().last()), (1, None), "the one there is reads what waits");
}
