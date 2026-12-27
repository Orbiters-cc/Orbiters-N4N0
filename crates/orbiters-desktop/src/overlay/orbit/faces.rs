//! Friends' faces in the overlay's Social surfaces (batch 1202, Enzo: "the profile pictures are not loaded"): the quick menu's row,
//! Social's window and its live tile in All tools. Until then every face there was a coloured initial: the overlay had no loader for
//! people's pictures at all (batch 1201 D's report says so). The window shows them from [`crate::worlds::profile_pictures`]: kept
//! copies on this computer, VRCX's and VRCNext's caches, else VRChat's image servers through the service with the signed-in session.
//! This is the same store, read the same way, but never on the overlay's turn: two loader threads decode, and a part takes a picture
//! that is ready into its own textures (each part has its own, as what plays's cover does). While one loads, an older picture of the
//! person shows if there is one, and their initial otherwise. Pictures never go through Orbiters' servers.
//!
//! Someone who is not a friend (the people of your instance, batch 1233) comes with no address: the picture kept of them shows, else VRChat
//! is asked where it is (one person a second at most, the service's own pace), then the picture is read as a friend's. One thread at most
//! waits for that, so friends' faces never stand behind strangers'.

use orbiters_core::locks::*;
use egui::ColorImage;
use orbiters_core::locks::Locked as _;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// People kept at most (a face is about 64 px square: a few hundred are a few megabytes).
const KEEP: usize = 240;
/// A picture that could not be had is asked again after this long, while it is still wanted.
const AGAIN_AFTER: Duration = Duration::from_secs(90);

/// One person's picture to read: whose (a `usr_…` id), its address (may be empty: then only the one kept of them), with which session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub user: String,
    pub url: String,
    pub scope: Option<crate::controller::vrchat_data::Scope>,
}

/// What the loader hands back for a job: the picture (`None`: none to be had now), and whether it is an older one meanwhile.
pub type Deliver = Arc<dyn Fn(Option<ColorImage>, bool) + Send + Sync>;
/// Reads a job on a loader thread, calling `deliver` once with the final answer (and before it with an older picture, if any). It may
/// answer later from another thread (VRChat's servers through the service).
pub type Loader = Arc<dyn Fn(&Job, Deliver) + Send + Sync>;

/// Rows asked for this close to the last one asked are of the same paint: they are the ones on screen.
const SAME_PAINT: Duration = Duration::from_millis(200);

/// The next job for a loader thread: one with an address before one without (none of those for the thread that `only_addressed`), and
/// among them the first of the rows on screen (asked for in the last paint) before those scrolled away.
fn next_of(queue: &mut VecDeque<(Job, Instant)>, only_addressed: bool) -> Option<Job> {
    let addressed = queue.iter().any(|(j, _)| !j.url.is_empty());
    if !addressed && only_addressed {
        return None;
    }
    let of_these = |j: &Job| j.url.is_empty() != addressed;
    let last = queue.iter().filter(|(j, _)| of_these(j)).map(|(_, at)| *at).max()?;
    let i = queue.iter().position(|(j, at)| of_these(j) && last.duration_since(*at) <= SAME_PAINT)?;
    queue.remove(i).map(|(job, _)| job)
}

/// Where VRChat says the picture of `user` is, asked through the service with the session of `scope`.
fn address_of(backend: &crate::backend::Ctl, scope: &crate::controller::vrchat_data::Scope, user: &str) -> Option<String> {
    use crate::controller::vrchat_data::{Request, Response};
    if !orbiters_core::vrchat_accounts::is_user_id(user) {
        return None;
    }
    match backend.vrchat_data(scope.clone(), Request::PersonPicture { user: user.to_string() }) {
        Ok(Response::PersonPicture(url)) => url,
        _ => None,
    }
}

#[derive(Clone)]
enum State {
    Loading { interim: Option<Arc<ColorImage>> },
    Ready(Arc<ColorImage>),
    Missing { since: Instant },
}

struct Known {
    url: String,
    state: State,
    used: Instant,
    /// Counts each picture handed over, so a part knows when to load a new texture.
    version: u32,
}

type Done = Vec<(String, String, Option<ColorImage>, bool)>;

/// The overlay's faces: asked for by whose and where, read on two threads of their own.
pub struct Faces {
    known: HashMap<String, Known>,
    /// Each with when a paint last asked for it.
    queue: Arc<(Mutex<VecDeque<(Job, Instant)>>, Condvar)>,
    done: Arc<Mutex<Done>>,
    loader: Option<Loader>,
    stopped: Arc<AtomicBool>,
    started: bool,
    /// Something arrived since [`Faces::arrived`] was last asked: the parts showing faces paint again.
    fresh: bool,
}

impl Drop for Faces {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.queue.1.notify_all();
    }
}

impl Faces {
    /// Faces read from the profile pictures' store, VRChat's servers asked through `backend`'s service.
    pub fn new(backend: Option<crate::backend::Ctl>) -> Self {
        let loader: Loader = Arc::new(move |job: &Job, deliver: Deliver| {
            use crate::worlds::profile_pictures::{kept_of, Profiles};
            let account = job.scope.as_ref().and_then(|s| s.account());
            let mut url = job.url.clone();
            if url.is_empty() || job.scope.is_none() {
                // No address: the picture of theirs N4N0 kept before, if any (the window does the same).
                let kept = kept_of(account.clone(), None, &job.user);
                if kept.is_none() {
                    // None kept: VRChat says where it is, for anyone.
                    url = backend.as_ref().zip(job.scope.as_ref()).and_then(|(b, scope)| address_of(b, scope, &job.user)).unwrap_or_default();
                }
                if url.is_empty() {
                    deliver(kept, false);
                    return;
                }
            }
            let via = match (&backend, &job.scope) {
                (Some(b), Some(scope)) => Some(crate::worlds::profile_fetch(b, scope)),
                _ => None,
            };
            let later = deliver.clone();
            let interim = deliver.clone();
            let profiles = job.scope.as_ref().map_or_else(|| Profiles::of(None), Profiles::for_scope);
            let found = profiles.load(&url, Some(&job.user), via, move |old| interim(Some(old), true), Box::new(move |image| later(image, false)));
            if let Some(image) = found {
                deliver(Some(image), false);
            }
        });
        Self::with_loader(loader)
    }

    /// The same with another way to read (tests: never a real folder or the network).
    pub fn with_loader(loader: Loader) -> Self {
        Self { known: HashMap::new(), queue: Arc::default(), done: Arc::default(), loader: Some(loader), stopped: Arc::default(), started: false, fresh: false }
    }

    fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let Some(loader) = self.loader.clone() else { return };
        for i in 0..2 {
            let (queue, done, loader, stopped) = (self.queue.clone(), self.done.clone(), loader.clone(), self.stopped.clone());
            let spawned = std::thread::Builder::new().name(format!("overlay-faces-{i}")).spawn(move || loop {
                let job = {
                    let (lock, ready) = &*queue;
                    let mut q = lock.locked();
                    loop {
                        if stopped.load(Ordering::Acquire) {
                            return;
                        }
                        if let Some(job) = next_of(&mut q, i == 0) {
                            break job;
                        }
                        q = ready.wait_locked(q);
                    }
                };
                let (user, url, done) = (job.user.clone(), job.url.clone(), done.clone());
                let deliver: Deliver = Arc::new(move |image, interim| done.locked().push((user.clone(), url.clone(), image, interim)));
                // A decoder that panics on a file of any origin ends this face, not the loader.
                let fallback = deliver.clone();
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| loader(&job, deliver))).is_err() {
                    fallback(None, false);
                }
            });
            if spawned.is_err() {
                crate::overlay::vr_log::line("overlay faces: a loader thread did not start"); // i18n: not shown (a log's line)
            }
        }
    }

    /// Takes what the loaders read since the last turn. `true` when something new can show.
    pub fn arrived(&mut self) -> bool {
        let done = std::mem::take(&mut *self.done.locked());
        for (user, url, image, interim) in done {
            // An answer for an address no longer theirs (a new picture since): dropped.
            let Some(known) = self.known.get_mut(&user).filter(|k| k.url == url) else { continue };
            match (image, interim) {
                (Some(image), true) => {
                    if let State::Loading { interim } = &mut known.state {
                        *interim = Some(Arc::new(image));
                        known.version = known.version.wrapping_add(1);
                        self.fresh = true;
                    }
                }
                (Some(image), false) => {
                    known.state = State::Ready(Arc::new(image));
                    known.version = known.version.wrapping_add(1);
                    self.fresh = true;
                }
                (None, _) => {
                    // What showed meanwhile stays; nothing at all: their initial.
                    known.state = match &known.state {
                        State::Loading { interim: Some(old) } => State::Ready(old.clone()),
                        _ => State::Missing { since: Instant::now() },
                    };
                }
            }
        }
        std::mem::take(&mut self.fresh)
    }

    /// The picture of `user` at `url` to show now, with its version (a new texture when it changes): asked of the loaders the first time,
    /// an older one meanwhile, `None` while there is nothing (the initial shows).
    pub fn want(&mut self, scope: Option<&crate::controller::vrchat_data::Scope>, user: &str, url: &str) -> Option<(u32, Arc<ColorImage>)> {
        if user.is_empty() {
            return None;
        }
        let now = Instant::now();
        let ask = match self.known.get_mut(user) {
            Some(k) if k.url == url => {
                k.used = now;
                match &k.state {
                    State::Ready(image) => return Some((k.version, image.clone())),
                    State::Loading { interim } => {
                        // Still on screen: read before those scrolled away.
                        if let Some((_, at)) = self.queue.0.locked().iter_mut().find(|(j, _)| j.user == user) {
                            *at = now;
                        }
                        return interim.clone().map(|i| (k.version, i));
                    }
                    State::Missing { since } if now.duration_since(*since) < AGAIN_AFTER => return None,
                    State::Missing { .. } => {
                        k.state = State::Loading { interim: None };
                        true
                    }
                }
            }
            // A new address: the picture before shows until the new one came.
            Some(k) => {
                let before = match &k.state {
                    State::Ready(image) => Some(image.clone()),
                    State::Loading { interim } => interim.clone(),
                    State::Missing { .. } => None,
                };
                k.url = url.to_string();
                k.used = now;
                k.state = State::Loading { interim: before };
                true
            }
            None => {
                self.known.insert(user.to_string(), Known { url: url.to_string(), state: State::Loading { interim: None }, used: now, version: 0 });
                true
            }
        };
        if ask {
            self.start();
            let (lock, ready) = &*self.queue;
            lock.locked().push_back((Job { user: user.to_string(), url: url.to_string(), scope: scope.cloned() }, now));
            // Both: the first thread leaves the jobs without an address to the other.
            ready.notify_all();
            self.trim();
        }
        let k = self.known.get(user)?;
        match &k.state {
            State::Loading { interim: Some(i) } => Some((k.version, i.clone())),
            _ => None,
        }
    }

    /// The people asked longest ago go once there are too many.
    fn trim(&mut self) {
        if self.known.len() <= KEEP {
            return;
        }
        let mut by_use: Vec<(Instant, String)> = self.known.iter().map(|(u, k)| (k.used, u.clone())).collect();
        by_use.sort();
        for (_, user) in by_use.into_iter().take(self.known.len() - KEEP) {
            self.known.remove(&user);
        }
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(crate) fn ram_stats(&self) -> (usize, usize) {
        let mut count = 0usize;
        let mut bytes = 0usize;
        for k in self.known.values() {
            match &k.state {
                State::Ready(img) => {
                    count += 1;
                    bytes += img.pixels.len() * 4;
                }
                State::Loading { interim: Some(img) } => {
                    count += 1;
                    bytes += img.pixels.len() * 4;
                }
                _ => {}
            }
        }
        (count, bytes)
    }

    pub(crate) fn trim_to(&mut self, max: usize) {
        if self.known.len() <= max {
            return;
        }
        let mut by_use: Vec<(Instant, String)> = self.known.iter().map(|(u, k)| (k.used, u.clone())).collect();
        by_use.sort();
        for (_, user) in by_use.into_iter().take(self.known.len() - max) {
            self.known.remove(&user);
        }
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(crate) fn ram_trim_to(&mut self, max: usize) {
        self.trim_to(max);
    }

    /// Bytes held (the memory budget's report).
    pub fn bytes(&self) -> usize {
        self.known
            .values()
            .map(|k| match &k.state {
                State::Ready(i) | State::Loading { interim: Some(i) } => i.pixels.len() * 4,
                _ => 0,
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for(faces: &mut Faces, what: impl Fn(&mut Faces) -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            faces.arrived();
            if what(faces) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the loader never answered");
    }

    fn image(shade: u8) -> ColorImage {
        ColorImage::new([4, 4], vec![egui::Color32::from_gray(shade); 16])
    }

    /// Nothing is read on the caller's turn: the first ask returns nothing (the initial shows), the picture comes from a loader thread.
    #[test]
    fn a_face_loads_off_the_turn_and_the_initial_shows_meanwhile() {
        let threads = Arc::new(Mutex::new(Vec::new()));
        let seen = threads.clone();
        let loader: Loader = Arc::new(move |job: &Job, deliver: Deliver| {
            seen.lock().unwrap().push((std::thread::current().id(), job.user.clone()));
            deliver(Some(image(200)), false);
        });
        let mut faces = Faces::with_loader(loader);
        assert!(faces.want(None, "usr_a", "https://example.invalid/a.png").is_none(), "nothing yet: the initial");
        wait_for(&mut faces, |f| f.want(None, "usr_a", "https://example.invalid/a.png").is_some());
        let read = threads.lock().unwrap().clone();
        assert_eq!(read.len(), 1, "asked once");
        assert_ne!(read[0].0, std::thread::current().id(), "decoded off the caller's thread");
    }

    /// An older picture of the person shows while the new one loads, then the new one replaces it; nothing at all keeps the initial.
    #[test]
    fn an_older_picture_shows_while_loading_and_none_keeps_the_initial() {
        let loader: Loader = Arc::new(|job: &Job, deliver: Deliver| {
            if job.user == "usr_old" {
                deliver(Some(image(10)), true);
                std::thread::sleep(Duration::from_millis(30));
                deliver(Some(image(250)), false);
            } else {
                deliver(None, false);
            }
        });
        let mut faces = Faces::with_loader(loader);
        let _ = faces.want(None, "usr_old", "u1");
        wait_for(&mut faces, |f| f.want(None, "usr_old", "u1").is_some());
        wait_for(&mut faces, |f| f.want(None, "usr_old", "u1").is_some_and(|(_, i)| i.pixels[0] == egui::Color32::from_gray(250)));
        let _ = faces.want(None, "usr_none", "u2");
        std::thread::sleep(Duration::from_millis(50));
        faces.arrived();
        assert!(faces.want(None, "usr_none", "u2").is_none(), "no picture: the initial stays");
    }

    /// Batch 1233: people without an address (not friends) wait for VRChat one a second; friends' faces do not wait behind them.
    #[test]
    fn friends_faces_do_not_wait_behind_people_without_an_address() {
        let at = Instant::now();
        let job = |user: &str, url: &str| (Job { user: user.into(), url: url.into(), scope: None }, at);
        let mut queue: VecDeque<(Job, Instant)> = [job("usr_stranger", ""), job("usr_friend", "u"), job("usr_other", "")].into();
        assert_eq!(next_of(&mut queue, false).unwrap().user, "usr_friend", "an address first");
        assert!(next_of(&mut queue, true).is_none(), "the first thread takes none without an address");
        assert_eq!(next_of(&mut queue, false).unwrap().user, "usr_stranger", "in the order they were asked");
        // While every stranger's answer takes long, a friend asked after them comes at once.
        let (hold, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let loader: Loader = Arc::new(move |job: &Job, deliver: Deliver| {
            if job.url.is_empty() {
                let _ = held.lock().unwrap().recv();
            }
            deliver(Some(image(120)), false);
        });
        let mut faces = Faces::with_loader(loader);
        for user in ["usr_1", "usr_2", "usr_3"] {
            let _ = faces.want(None, user, "");
        }
        let _ = faces.want(None, "usr_friend", "u");
        wait_for(&mut faces, |f| f.want(None, "usr_friend", "u").is_some());
        assert!(faces.want(None, "usr_1", "").is_none());
        drop(hold);
        wait_for(&mut faces, |f| ["usr_1", "usr_2", "usr_3"].iter().all(|u| f.want(None, u, "").is_some()));
    }

    /// Batch 1233: a long list scrolled by asks for many; the rows on screen are asked of VRChat first, from the top.
    #[test]
    fn the_rows_on_screen_come_before_those_scrolled_away() {
        let began = Instant::now();
        let job = |user: &str, after_ms: u64| (Job { user: user.into(), url: String::new(), scope: None }, began + Duration::from_millis(after_ms));
        let mut queue: VecDeque<(Job, Instant)> = [job("usr_gone1", 0), job("usr_gone2", 1), job("usr_top", 5000), job("usr_under", 5001)].into();
        let order: Vec<String> = std::iter::from_fn(|| next_of(&mut queue, false)).map(|j| j.user).collect();
        assert_eq!(order, ["usr_top", "usr_under", "usr_gone1", "usr_gone2"]);
    }

    /// A loader that panics ends that face, not the loader: the next face still comes.
    #[test]
    fn a_panicking_decoder_does_not_stop_the_others() {
        let loader: Loader = Arc::new(|job: &Job, deliver: Deliver| {
            if job.user == "usr_bad" {
                panic!("a broken file");
            }
            deliver(Some(image(90)), false);
        });
        let mut faces = Faces::with_loader(loader);
        let _ = faces.want(None, "usr_bad", "x");
        let _ = faces.want(None, "usr_good", "y");
        wait_for(&mut faces, |f| f.want(None, "usr_good", "y").is_some());
        assert!(faces.want(None, "usr_bad", "x").is_none());
    }
}
