//! What the library pages read, in the window process: the sessions (with their sizes kept between listings, for the
//! Sessions and Visited worlds pages alike); the worlds visited (the tray service keeps them from VRChat's logs), the
//! screenshots taken in each and the sessions recorded there; each world's public page on the Map explorer (cached
//! for a few days); and pictures, decoded off the interface thread by a few loaders, with small thumbnails kept on
//! disk so a library of 4K screenshots opens at once the second time.

pub mod at_once;
pub mod followed;
pub(crate) mod kept_shown;
mod picture_cache;
mod pool;
pub mod profile_pictures;
#[cfg(test)]
mod server_tiles;
mod shrink;

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use egui::{ColorImage, TextureHandle, TextureOptions};
use orbiters_contracts::qoi;
use orbiters_core::account::{Api, Server};
use orbiters_core::bundle::{self, SessionSummary};
use orbiters_core::maps::WorldPage;
use orbiters_core::visited::{self, Shot};
use orbiters_i18n::tr;
use crate::shot_index;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::Duration;

/// Sessions under `root`, newest first ([`bundle::list_sessions`]), each session's size kept from the last listing
/// while it has not changed (`bundle::session_size`, which the tray service's storage count shares): entering a library
/// page reads the manifests again and walks only the sessions written since, not every file of every session.
pub fn sessions(root: &Path) -> Vec<SessionSummary> {
    bundle::list_sessions(root)
}

/// The screenshot index is read, changed and saved by two jobs of this window (the worlds, a world's hashes): one at
/// a time, so neither saves over what the other just added.
fn shot_index_lock() -> ShotIndexHeld {
    let guard = SHOT_INDEX.locked();
    #[cfg(test)]
    HELD_HERE.with(|n| n.set(n.get() + 1));
    ShotIndexHeld(guard)
}
static SHOT_INDEX: Mutex<()> = Mutex::new(());

/// The screenshot index held ([`shot_index_lock`]); let go when dropped.
struct ShotIndexHeld(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
impl Drop for ShotIndexHeld {
    fn drop(&mut self) {
        HELD_HERE.with(|n| n.set(n.get() - 1));
    }
}

#[cfg(test)]
thread_local! {
    /// How many holds of the screenshot index this thread has now (tests: the index is one process's, and parallel
    /// tests hold it too, so "does the hash worker hold it" is asked of the worker's thread, not of the lock).
    static HELD_HERE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Whether this thread holds the screenshot index now.
#[cfg(test)]
fn shot_index_held_here() -> bool {
    HELD_HERE.with(|n| n.get() > 0)
}

/// A world with what this computer has of it.
#[derive(Clone, Debug)]
pub struct VisitedWorld {
    pub id: String,
    pub name: String,
    /// Unix seconds of the latest visit, picture or session.
    pub last: u64,
    pub visits: usize,
    /// Newest first. A multi-layer picture is one shot (its picture, else its bottom layer), its layers in `layers`.
    pub shots: Vec<Shot>,
    /// The layers of the shots that have them ([`group_layers`]), by the shot's path.
    pub layers: HashMap<PathBuf, Vec<Layer>>,
    /// Newest first.
    pub sessions: Vec<SessionSummary>,
}

/// One file of a VRChat multi-layer picture. VRChat's camera in its Multi Layer mode saves, beside the picture itself,
/// one PNG per mask turned on, named as the picture with the mask after it: `VRChat_2026-10-29_21-04-11.532_3840x2160.png`
/// with `…_3840x2160_Environment.png` (the world), `…_Player.png` (the people, transparent around them) and `…_UI.png`
/// (transparent). Photos & captures shows them as one picture ([`crate::controller::shares::Entry::layers`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub path: PathBuf,
    /// VRChat's name for it, as its file has it ("Environment", "Player", "UI"): shown as is.
    pub name: String,
    /// Its size in pixels (the picture's).
    pub width: u32,
    pub height: u32,
    /// What Orbiters has of it when it was shared on its own (this account's upload record; the listing fills it).
    #[serde(default)]
    pub shared: Option<orbiters_core::shares::Item>,
}

impl Layer {
    /// Saved with transparency (every layer but the world): shown over a checkerboard.
    pub fn transparent(&self) -> bool {
        !self.name.eq_ignore_ascii_case("Environment")
    }

    /// How it is shown: with its transparency, at most `width` wide.
    pub fn picture(&self, width: u32) -> Picture {
        Picture::Layer { path: self.path.clone(), width }
    }

    /// Back to front: the world, the people, other masks, the interface on top.
    fn depth(&self) -> u8 {
        match self.name.to_ascii_lowercase().as_str() {
            "environment" => 0,
            "player" => 1,
            "ui" => 3,
            _ => 2,
        }
    }
}

/// A VRChat picture's file name as the name its files share and, for one of a multi-layer picture's layers, the layer:
/// `VRChat_2026-10-29_21-04-11.532_3840x2160.png` is the picture, `…_3840x2160_Player.png` its Player layer, and
/// `…_3840x2160_wrld_….png` (VRCX's renamed copy, with the world in its name) the picture too. None for other names
/// (VRChat's old ones put the size first and had no layers).
pub fn shot_name(file: &str) -> Option<(&str, Option<&str>)> {
    let stem = file.strip_suffix(".png").or_else(|| file.strip_suffix(".PNG"))?;
    let rest = stem.strip_prefix("VRChat_")?;
    // The time (`2026-10-29_21-04-11.532`), then the size (`3840x2160`).
    let time = rest.get(..23)?.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (10, b'_'), (13, b'-'), (16, b'-'), (19, b'.')];
    let fits = time.iter().enumerate().all(|(i, c)| separators.iter().find(|(at, _)| *at == i).map_or(c.is_ascii_digit(), |(_, s)| c == s));
    if !fits || rest.as_bytes().get(23) != Some(&b'_') {
        return None;
    }
    let after = &rest[24..];
    let size = &after[..after.find('_').unwrap_or(after.len())];
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !size.split_once('x').is_some_and(|(w, h)| digits(w) && digits(h)) {
        return None;
    }
    let base = &stem[.."VRChat_".len() + 24 + size.len()];
    match after[size.len()..].strip_prefix('_').map(|s| s.split("_wrld_").next().unwrap_or(s)) {
        None => Some((base, None)),
        Some(s) if s.starts_with("wrld_") => Some((base, None)),
        Some(s) if !s.is_empty() && s.len() <= 32 && s.bytes().all(|c| c.is_ascii_alphabetic()) => Some((base, Some(s))),
        // Something else after the size (`_2`, a copy): a picture of its own.
        Some(_) => None,
    }
}

/// The files of each multi-layer picture as one shot and its layers (back to front), the other pictures as they are,
/// in the order given. A picture's files share its timestamp and size across the configured folders; the shot is the picture itself,
/// else (deleted) its bottom layer, and it takes the world any of them has (VRChat may write it in one only). A layer
/// alone is a shot of its own whose one layer is itself, so that it shows as a layer still.
pub fn group_layers(shots: Vec<Shot>) -> Vec<(Shot, Vec<Layer>)> {
    // Each picture's files: the picture, and its layers by name.
    let mut sets: Vec<(Option<Shot>, Vec<(Layer, Shot)>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for shot in shots {
        let file = shot.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some((base, layer)) = shot_name(&file) else {
            sets.push((Some(shot), Vec::new()));
            continue;
        };
        let key = base.to_ascii_lowercase();
        let layer = layer.map(str::to_owned);
        let i = *at.entry(key).or_insert_with(|| {
            sets.push((None, Vec::new()));
            sets.len() - 1
        });
        match layer {
            Some(name) => {
                let l = Layer { path: shot.path.clone(), name, width: shot.info.width, height: shot.info.height, shared: None };
                sets[i].1.push((l, shot));
            }
            None if sets[i].0.is_none() => sets[i].0 = Some(shot),
            // A second file named as the picture (VRCX's copy beside VRChat's): a picture of its own.
            None => sets.push((Some(shot), Vec::new())),
        }
    }
    sets.into_iter()
        .filter_map(|(picture, mut layers)| {
            layers.sort_by(|a, b| a.0.depth().cmp(&b.0.depth()).then_with(|| a.0.name.cmp(&b.0.name)));
            let world = picture.iter().chain(layers.iter().map(|(_, s)| s)).find(|s| s.info.world_id.is_some()).map(|s| s.info.clone());
            let mut face = picture.or_else(|| layers.first().map(|(_, s)| s.clone()))?;
            if let Some(w) = world.filter(|_| face.info.world_id.is_none()) {
                face.info.world_id = w.world_id;
                face.info.world_name = w.world_name;
                face.info.instance = w.instance;
            }
            Some((face, layers.into_iter().map(|(l, _)| l).collect()))
        })
        .collect()
}

impl VisitedWorld {
    pub fn reconstructed(&self) -> usize {
        self.sessions.iter().filter(|s| s.reconstruction.is_some()).count()
    }
}

/// Every world visited, pictured or recorded, the latest first.
pub fn load(sessions_dir: &Path) -> Vec<VisitedWorld> {
    let file = visited::shot_index_file();
    let index = {
        let _one = shot_index_lock();
        let mut index = shot_index::read(&file);
        if visited::ShotIndex::refresh_shared(&mut index, &visited::screenshot_dirs(), |_| {}) { shot_index::save(&file, &index); }
        index
    };
    picture_cache::set_index(&index);
    from_index(sessions_dir, &index, &visited::History::load(&visited::history_file()), false)
}

/// Photos & captures can show the cached listing while an archive is being checked, including pictures with no world.
pub fn load_gallery(sessions_dir: &Path, folders: &[PathBuf]) -> Vec<VisitedWorld> {
    load_gallery_with(sessions_dir, folders, &visited::History::load(&visited::history_file()))
}

/// [`load_gallery`] with the visit history its caller read (and needs too: it was parsed once for each).
pub fn load_gallery_with(sessions_dir: &Path, folders: &[PathBuf], history: &visited::History) -> Vec<VisitedWorld> {
    from_index(sessions_dir, &picture_index(&visited::shot_index_file(), visited::screenshot_dirs_with(folders)), history, true)
}

/// [`load_gallery`] from a pictures' index and a visit history handed over, not read from where the app keeps them.
pub fn gallery_from(sessions_dir: &Path, index: visited::ShotIndex, history: &visited::History) -> Vec<VisitedWorld> {
    from_index(sessions_dir, &index, history, true)
}

fn from_index(sessions_dir: &Path, index: &visited::ShotIndex, history: &visited::History, unplaced: bool) -> Vec<VisitedWorld> {
    let mut worlds: BTreeMap<String, VisitedWorld> = BTreeMap::new();
    fn entry<'a>(worlds: &'a mut BTreeMap<String, VisitedWorld>, id: &str) -> &'a mut VisitedWorld {
        worlds.entry(id.to_string()).or_insert_with(|| VisitedWorld {
            id: id.to_string(),
            name: String::new(),
            last: 0,
            visits: 0,
            shots: Vec::new(),
            layers: HashMap::new(),
            sessions: Vec::new(),
        })
    }
    for (id, v) in &history.worlds {
        let w = entry(&mut worlds, id);
        w.visits = v.visits.len();
        w.last = w.last.max(v.last().unwrap_or(0));
        if let Some(n) = v.name.as_ref().filter(|n| !n.is_empty()) {
            w.name = n.clone();
        }
    }
    for (shot, layers) in group_layers(index.every_shot()) {
        if shot.info.world_id.is_none() && !unplaced { continue; }
        let id = shot.info.world_id.clone().unwrap_or_default();
        let w = entry(&mut worlds, &id);
        w.last = w.last.max(shot.info.taken);
        if w.name.is_empty() {
            w.name = shot.info.world_name.clone().unwrap_or_default();
        }
        if !layers.is_empty() {
            w.layers.insert(shot.path.clone(), layers);
        }
        w.shots.push(shot);
    }
    for s in sessions(sessions_dir) {
        let Some(world) = s.manifest.world.as_ref() else { continue };
        let Some(id) = world.id.clone().filter(|id| id.starts_with("wrld_")) else { continue };
        let w = entry(&mut worlds, &id);
        w.last = w.last.max(s.modified);
        if w.name.is_empty() {
            w.name = world.name.clone().unwrap_or_default();
        }
        w.sessions.push(s);
    }
    let mut out: Vec<VisitedWorld> = worlds.into_values().collect();
    for w in &mut out {
        w.sessions.sort_by_key(|s| std::cmp::Reverse(s.modified));
        if w.name.is_empty() {
            w.name = if w.id.is_empty() { tr("Pictures without a world") } else { tr("Unnamed world") }.into();
        }
    }
    out.sort_by(|a, b| b.last.cmp(&a.last).then_with(|| a.name.cmp(&b.name)));
    out
}

/// Whose news of the pictures a thread's are (a scan's finds, a folder's notices): the app has one listener for all of it
/// (scope 0, every build but the tests'). The tests of one process each have their own (green-main, batch 1214): a scan
/// or a folder notice of one test woke every other test's page and moved their pictures' revision, so a page at rest in one
/// test drew (or one checking "no frame" saw one) whenever another test, run beside it, looked at its own picture folders.
/// A thread started for the pictures (a scan, a page's watch, the overlay's lister) takes the scope of the one that
/// started it ([`news::enter`]); news from a thread of no test's is everyone's, as in the app.
pub(crate) mod news {
    use orbiters_core::locks::*;
    #[cfg(test)]
    mod scope {
        use std::cell::Cell;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        thread_local!(static SCOPE: Cell<u64> = const { Cell::new(0) });
        /// The scope of a thread that listens (a test's, which draws pages): its own from its first look on.
        pub fn listener() -> u64 {
            SCOPE.with(|s| {
                if s.get() == 0 {
                    s.set(NEXT.fetch_add(1, Ordering::Relaxed));
                }
                s.get()
            })
        }
        /// The scope of this thread's news, for a thread it starts: none (everyone's) if it never listened nor was given one.
        pub fn current() -> u64 {
            SCOPE.with(Cell::get)
        }
        /// A thread started for the pictures takes `scope`, its starter's.
        pub fn enter(scope: u64) {
            if scope != 0 {
                SCOPE.with(|s| s.set(scope));
            }
        }
        /// The bit of a scope that hears its own news only ([`alone`]).
        const ALONE: u64 = 1 << 63;
        /// While it is held, this test hears its own news and none of everyone's: a thread of another test's controller or
        /// service has no scope, and what it finds would reach a test that counts on no news at all.
        pub fn alone() -> Alone {
            SCOPE.with(|s| s.set(NEXT.fetch_add(1, Ordering::Relaxed) | ALONE));
            Alone
        }
        pub struct Alone;
        impl Drop for Alone {
            fn drop(&mut self) {
                SCOPE.with(|s| s.set(0));
            }
        }
        /// Whether `scope` hears everyone's news too.
        pub fn hears_everyone(scope: u64) -> bool {
            scope & ALONE == 0
        }
    }
    #[cfg(not(test))]
    mod scope {
        #[inline]
        pub fn listener() -> u64 {
            0
        }
        #[inline]
        pub fn current() -> u64 {
            0
        }
        #[inline]
        pub fn enter(_scope: u64) {}
        #[inline]
        pub fn hears_everyone(_scope: u64) -> bool {
            true
        }
    }
    pub use scope::*;

    /// Counts of news by scope: one for everyone's (the app's only one), one per test's scope.
    pub(super) struct Counts {
        everyone: std::sync::atomic::AtomicU64,
        scoped: std::sync::Mutex<Vec<(u64, u64)>>,
    }
    impl Counts {
        pub const fn new() -> Self {
            Self { everyone: std::sync::atomic::AtomicU64::new(0), scoped: std::sync::Mutex::new(Vec::new()) }
        }
        /// One more for `scope` (0: everyone's).
        pub fn bump(&self, scope: u64) {
            if scope == 0 {
                self.everyone.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                return;
            }
            let mut scoped = self.scoped.locked();
            match scoped.iter_mut().find(|(s, _)| *s == scope) {
                Some((_, n)) => *n += 1,
                None => scoped.push((scope, 1)),
            }
        }
        /// What `scope` heard: everyone's and its own.
        pub fn of(&self, scope: u64) -> u64 {
            let own = if scope == 0 { 0 } else { self.scoped.locked().iter().find(|(s, _)| *s == scope).map_or(0, |(_, n)| *n) };
            let everyone = if hears_everyone(scope) { self.everyone.load(std::sync::atomic::Ordering::Acquire) } else { 0 };
            everyone + own
        }
    }
}

/// Changes when the background folder scan found pictures (as it goes, and when it finishes). Pages may keep showing
/// their cached listing meanwhile.
pub fn picture_revision() -> u64 {
    PICTURE_REVISION.of(news::listener())
}
static PICTURE_REVISION: news::Counts = news::Counts::new();

/// What the last walk of this process that found something knew, and the file it keeps it in.
static LIVE_PICTURES: Mutex<Option<(PathBuf, Arc<visited::ShotIndex>)>> = Mutex::new(None);

/// The interfaces drawn again when the scan found pictures ([`wake_on_pictures`]): the window's, with their news scope.
static PICTURE_WAKE: Mutex<Vec<(egui::Context, u64)>> = Mutex::new(Vec::new());

/// Has the folder scan ask `ctx` for a frame whenever [`picture_revision`] changes. Nothing told a page that the scan
/// had found pictures, so Photos & captures drew itself ten times a second to look.
pub fn wake_on_pictures(ctx: &egui::Context) {
    let scope = news::listener();
    let mut woken = PICTURE_WAKE.locked();
    if !woken.iter().any(|(c, _)| c == ctx) {
        woken.push((ctx.clone(), scope));
    }
}

/// Asks a frame of each interface that hears news of `scopes`.
fn wake_pictures_of(scopes: &[u64]) {
    for (ctx, scope) in &*PICTURE_WAKE.locked() {
        if scopes.iter().any(|s| s == scope || *s == 0 && news::hears_everyone(*scope)) {
            orbiters_ui::anim::wake(ctx);
        }
    }
}

/// What the scan found so far, for the pages: the index, a new revision, and a frame to show it.
fn publish_pictures(file: &Path, index: &Arc<visited::ShotIndex>) {
    *LIVE_PICTURES.locked() = Some((file.to_path_buf(), index.clone()));
    pictures_changed();
}

/// A new revision of the pictures, and a frame for the pages that show them.
fn pictures_changed() {
    let scope = news::current();
    PICTURE_REVISION.bump(scope);
    wake_pictures_of(&[scope]);
}

fn picture_index(file: &Path, dirs: Vec<PathBuf>) -> Arc<visited::ShotIndex> {
    // (Let go before the file is read: a walk that found something waits for it to say so.)
    // (Of this file: the tests walk others beside it, and one listed another's pictures.)
    let live = LIVE_PICTURES.locked().as_ref().filter(|(of, _)| of == file).map(|(_, index)| index.clone());
    let index = live.unwrap_or_else(|| shot_index::read(file));
    picture_cache::set_index(&index);
    scan_pictures(file, dirs);
    index
}

/// Walks the picture folders again on a thread, for what was taken or removed since the last walk: Photos & captures
/// asks every few seconds while it shows. [`picture_revision`] changes if the walk found something, and only then.
pub fn rescan_pictures(folders: &[PathBuf]) {
    scan_pictures(&visited::shot_index_file(), visited::screenshot_dirs_with(folders));
}

/// [`rescan_pictures`], saying whether the walk started: one asked while another runs is not, and is to be asked again once that one is over (it may
/// have passed the folder of a picture saved meanwhile).
pub fn rescan_pictures_started(folders: &[PathBuf]) -> bool {
    scan_pictures(&visited::shot_index_file(), visited::screenshot_dirs_with(folders))
}

/// How many times the system told of a change in `folders`, a set [`watch_media`] follows (batch 1213); `None` while that set is not followed
/// that way (a folder on a drive that gives no notice, or a set not asked for): who shows them looks by itself then.
///
/// Each set counts its own notices: a picture or video written in folders the asker does not show never makes it look again
/// (b1214: a test recording into its own folder made the gallery of another read its list again and draw at rest).
pub fn media_notices(folders: &[PathBuf]) -> Option<u64> {
    MEDIA_FOLLOWED.locked().iter().find(|f| f.folders == folders).and_then(|f| f.told.then(|| f.notices.load(std::sync::atomic::Ordering::Acquire)))
}
/// A set of folders followed, whether the system tells of it, and how many times it did.
struct MediaFollowed {
    folders: Vec<PathBuf>,
    told: bool,
    notices: Arc<std::sync::atomic::AtomicU64>,
    /// Whose pages hear of it: the news scopes ([`news`]) that asked to follow it (the app's only one, 0, is everyone's).
    scopes: Arc<Mutex<Vec<u64>>>,
}
/// Each set of folders followed so far (on a Mac, the one followed now).
static MEDIA_FOLLOWED: Mutex<Vec<MediaFollowed>> = Mutex::new(Vec::new());

fn media_changed(notices: &std::sync::atomic::AtomicU64, scopes: &Mutex<Vec<u64>>) {
    notices.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    // The pages of whoever follows the set: in the app every page (scope 0). In the tests, those of the tests that asked for
    // it (batch 1214: a recording test's folder notices woke the gallery test beside it while it checked for no frame).
    let scopes = scopes.locked().clone();
    wake_pictures_of(&scopes);
}

#[cfg(target_os = "macos")]
pub fn watch_media(folders: Vec<PathBuf>) {
    use orbiters_core::folder_watch::{local_folder, subscribe_tree, Subscription};
    static CURRENT: Mutex<Option<(Vec<PathBuf>, Subscription)>> = Mutex::new(None);
    let mut current = CURRENT.locked();
    if current.as_ref().is_some_and(|(roots, _)| *roots == folders) {
        return;
    }
    *current = None;
    let notices = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let scopes = Arc::new(Mutex::new(vec![news::listener()]));
    if !folders.is_empty() && folders.iter().all(|folder| local_folder(folder)) {
        let (counted, heard) = (notices.clone(), scopes.clone());
        *current = subscribe_tree(folders.clone(), move || media_changed(&counted, &heard)).map(|watch| (folders.clone(), watch));
    }
    let told = current.is_some();
    *MEDIA_FOLLOWED.locked() = vec![MediaFollowed { folders, told, notices, scopes }];
}

/// Has the system tell of every picture or video made, written, renamed or removed in `folders` and below them (VRChat's month folders), from now on
/// and for as long as the process runs: what shows them learns it at once ([`media_notices`]) instead of at its next look (batch 1213: a picture taken
/// did not show in the overlay's gallery until something else made it look again). Each set of folders is followed once.
///
/// What [`media_notices`] says is of the set asked about (Astra 1214 SOC-07): another set the system gives no notice of is
/// looked at by whoever shows it, even after an earlier set was followed.
#[cfg(not(target_os = "macos"))]
pub fn watch_media(folders: Vec<PathBuf>) {
    let mut followed = MEDIA_FOLLOWED.locked();
    // The asker's scope, as a page's (`wake_on_pictures`): a test that follows folders only wakes its own pages.
    let scope = news::listener();
    if let Some(f) = followed.iter().find(|f| f.folders == folders) {
        let mut scopes = f.scopes.locked();
        if !scopes.contains(&scope) {
            scopes.push(scope);
        }
        return;
    }
    if folders.is_empty() {
        return;
    }
    let notices = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let scopes = Arc::new(Mutex::new(vec![scope]));
    let (counted, heard) = (notices.clone(), scopes.clone());
    let told = orbiters_core::folder_watch::watch_tree("media-folders", folders.clone(), move || media_changed(&counted, &heard));
    followed.push(MediaFollowed { folders, told, notices, scopes });
}

/// One walk of `dirs` at a time, on a thread: a walk asked for while one runs is not started (the next one asked sees
/// what it would have).
/// A walk of the picture folders is running ([`scan_pictures`]; tests wait for it).
static SCANNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a walk of the picture folders runs (tests wait for it).
#[cfg(test)]
pub fn picture_scan_running() -> bool {
    SCANNING.load(std::sync::atomic::Ordering::Acquire)
}

fn scan_pictures(file: &Path, dirs: Vec<PathBuf>) -> bool {
    let file = file.to_path_buf();
    one_at_a_time(&SCANNING, "picture-scan", move || {
        let _one = shot_index_lock();
        let mut current = shot_index::read(&file);
        if visited::ShotIndex::refresh_shared(&mut current, &dirs, |index| publish_pictures(&file, index)) {
            shot_index::save(&file, &current);
            publish_pictures(&file, &current);
        } else if behind(LIVE_PICTURES.locked().as_ref(), &file, &current) {
            publish_pictures(&file, &current);
        }
    })
}

/// Whether this process still lists other pictures than `current`, which its walk of `file` just found nothing to add to: the window and the service
/// each keep a list, and the first to walk writes what it found to the file. The other's walk then found nothing new and it listed its old
/// pictures for good (batch 1237: a picture taken while Photos & captures was open never reached the member's other devices).
fn behind(live: Option<&(PathBuf, Arc<visited::ShotIndex>)>, file: &Path, current: &Arc<visited::ShotIndex>) -> bool {
    live.is_some_and(|(of, live)| of == file && !Arc::ptr_eq(live, current) && !live.fingerprints().eq(current.fingerprints()))
}

/// The pages' list and the thumbnails' dates hold `now` where they held `was`: the same pictures, with hashes read since. Not
/// news (nothing shows differently), but two copies of the index otherwise stay in memory until the next picture.
fn hold_instead(was: &Arc<visited::ShotIndex>, now: &Arc<visited::ShotIndex>) {
    if let Some((_, live)) = LIVE_PICTURES.locked().as_mut().filter(|(_, live)| Arc::ptr_eq(live, was)) {
        *live = now.clone();
    }
    picture_cache::hold_instead(was, now);
}

/// Runs `work` on a thread named `name` unless one started with the same `running` flag still runs; says whether it
/// started. The flag is cleared however the work ends: a panic in it (or a thread the system refuses) used to leave
/// the flag set, and no folder scan ran again for the rest of the process.
fn one_at_a_time(running: &'static std::sync::atomic::AtomicBool, name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Clear(&'static AtomicBool);
    impl Drop for Clear {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
    if running.swap(true, Ordering::AcqRel) {
        return false;
    }
    // Dropped with the closure when the thread cannot start, at the end of the work, or as a panic unwinds through it.
    let clear = Clear(running);
    // Work of the window while it runs (it writes the pictures' index): the window does not close to the tray meanwhile.
    let working = crate::pages::Working::begin();
    let scope = news::current();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            news::enter(scope);
            let _clear = clear;
            let _working = working;
            work();
        })
        .is_ok()
}

/// The SHA-256 of each screenshot (computed once, then kept in the index): Orbiters knows the pictures this member
/// shared by it.
pub fn hashes(paths: Vec<PathBuf>) -> HashMap<PathBuf, String> {
    let index = hashed_index(&visited::shot_index_file(), &paths);
    // Layers without a world of their own are shared too.
    paths.into_iter().filter_map(|p| index.hashes_of(&p).0.map(str::to_owned).map(|hash| (p, hash))).collect()
}

/// The screenshot index at `file` with the hashes of `paths` it lacked, read with the index's lock let go (DPG-27): the
/// lock is held to see what is missing, and again to put what was read into the index as it is by then and save it.
/// Held over the reading, it kept the folder scan, Visited worlds and Photos & captures waiting behind every byte of
/// every picture of a world.
fn hashed_index(file: &Path, paths: &[PathBuf]) -> Arc<visited::ShotIndex> {
    // A walk that replaced or removed a picture meanwhile makes what was read not to be put in (W56-verify B5): asked
    // once more then, with what the index is by then.
    let mut attempts = 0;
    loop {
        attempts += 1;
        let (todo, asked) = {
            let _one = shot_index_lock();
            let index = shot_index::read(file);
            let todo = index.unhashed(paths);
            if todo.is_empty() {
                return index;
            }
            (todo, index.generation())
        };
        #[cfg(test)]
        tests::hash_pause(file);
        let hashed = visited::hash_files(todo);
        #[cfg(test)]
        tests::hash_pause(file);
        let _one = shot_index_lock();
        let was = shot_index::read(file);
        let mut index = was.clone();
        if Arc::make_mut(&mut index).put_hashes(hashed) {
            shot_index::save(file, &index);
            hold_instead(&was, &index);
        }
        if index.generation() == asked || attempts == 2 {
            return index;
        }
    }
}

/// Every hash Orbiters may know each screenshot by: the file's own (what was sent before PRIV-8, and a gallery share's
/// `sourceKey`) and its copy without metadata's (what is sent now): the Map explorer recognises a picture by either.
pub fn map_hashes(paths: Vec<PathBuf>) -> HashMap<PathBuf, Vec<String>> {
    let index = hashed_index(&visited::shot_index_file(), &paths);
    paths
        .into_iter()
        .map(|p| {
            let (own, clean) = index.hashes_of(&p);
            let hashes: Vec<String> = own.into_iter().chain(clean).map(str::to_owned).collect();
            (p, hashes)
        })
        .filter(|(_, hashes)| !hashes.is_empty())
        .collect()
}

/// World pages, their pictures and thumbnails: made again when missing, so they live on this computer only
/// ([`orbiters_core::paths::cache_dir`]), not in the roaming config folder where they were before. What was kept there
/// is moved over once (a rename on the same disk; when it cannot be, it is made again).
fn cache_dir() -> PathBuf {
    static MOVED: std::sync::Once = std::sync::Once::new();
    let dir = orbiters_core::paths::cache_dir();
    if !cfg!(test) {
        MOVED.call_once(|| {
            let old = orbiters_core::paths::config_dir().join("cache");
            for part in ["worlds", "thumbs", "screenshots.json"] {
                let (from, to) = (old.join(part), dir.join(part));
                if from.exists() && !to.exists() && std::fs::create_dir_all(&dir).is_ok() {
                    std::fs::rename(&from, &to).or_log("a file could not be moved or copied");
                }
            }
        });
    }
    dir
}

/// Orbiters for public reads. `ORBITERS_PUBLIC_API` points them at another server (screenshots against a disposable
/// one); what that server says is then kept in memory only.
fn public_api() -> (Api, bool) {
    public_api_of(Server::current())
}

/// [`public_api`] of `server`.
fn public_api_of(server: Server) -> (Api, bool) {
    #[cfg(test)]
    if let Some(base) = stand_in() {
        return (Api::at(&base), true);
    }
    match std::env::var("ORBITERS_PUBLIC_API") {
        Ok(base) if !base.is_empty() => (Api::at(&base), false),
        _ => (Api::new(server), true),
    }
}

/// Tests and the lists bench (`lists_bench`): Orbiters' pictures and pages are asked of this stand-in server
/// (`http://127.0.0.1:<port>`), an address's host replaced by it, and kept on disk as Orbiters' are.
#[cfg(test)]
pub(crate) static STAND_IN: Mutex<Option<String>> = Mutex::new(None);

#[cfg(test)]
fn stand_in() -> Option<String> {
    STAND_IN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Pictures handed to the pages by the loaders and read from disk in the frame (tests: what a page visit decoded).
#[cfg(test)]
pub(crate) static DECODED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The lists bench: what this process keeps of the pictures in memory goes, as at a second start.
#[cfg(test)]
pub(crate) fn forget_memory_for_bench() {
    profile_pictures::Profiles::forget_all_for_bench();
    kept_shown::forget_run();
}

/// Tests: what each server offers is not known again (another stand-in answers next).
#[cfg(test)]
pub(crate) fn forget_servers_for_test() {
    ONE_BY_ONE.locked().clear();
}

/// Tests: an Orbiters picture as read from the server, and whether it was answered as the same for good.
#[cfg(test)]
pub(crate) fn served_for_test(picture: &Picture) -> Option<(ColorImage, bool)> {
    decode_served(&public_api().0, true, picture)
}

/// A picture at `url` (https) as Orbiters' public reads fetch it.
fn fetch_image(api: &Api, url: &str) -> anyhow::Result<Vec<u8>> {
    #[cfg(test)]
    if let Some(base) = stand_in() {
        let path = url.splitn(4, '/').nth(3).unwrap_or_default();
        let r = orbiters_core::http_agent(None, None).get(&format!("{base}/{path}")).call()?;
        return Ok(r.into_body().with_config().limit(32 << 20).read_to_vec()?);
    }
    api.image(url)
}

/// A world's page on the Map explorer as last fetched.
#[derive(Clone, Debug, PartialEq)]
pub enum Info {
    Listed(Arc<WorldPage>),
    /// Orbiters does not list it: not public on VRChat.
    Unlisted,
    /// Orbiters could not be reached.
    Unknown,
}

#[derive(Serialize, Deserialize)]
struct CachedInfo {
    fetched: u64,
    page: Option<WorldPage>,
}

/// A world's picture address as the Map explorer's page kept on this computer says it, reading nothing but that file
/// (never Orbiters): what a list that must not send world ids before a choice shows (verify-r21 Major 6).
pub fn kept_thumbnail(world_id: &str) -> Option<String> {
    let server = Server::current();
    let file = cache_dir().join("worlds").join(server.cache_name()).join(format!("{world_id}.json"));
    let cached: CachedInfo = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    let page = cached.page?;
    page.world.thumbnail_url.or(page.world.image_url).filter(|u| u.starts_with("https://"))
}

/// A world's name as the Map explorer's page kept on this computer says it, reading nothing but that file (never Orbiters).
pub fn kept_name(world_id: &str) -> Option<String> {
    let server = Server::current();
    let file = cache_dir().join("worlds").join(server.cache_name()).join(format!("{world_id}.json"));
    let cached: CachedInfo = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    Some(cached.page?.world.name).filter(|n| !n.trim().is_empty())
}

/// Tests: every world id this process asked Orbiters or VRChat about (a page, a picture), to count what a view sends.
#[cfg(test)]
pub static OUTBOUND: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn note_outbound(world_id: &str) {
    #[cfg(test)]
    OUTBOUND.lock().unwrap_or_else(|e| e.into_inner()).push(world_id.to_string());
    let _ = world_id;
}

/// Listed worlds are fetched again after three days, unlisted ones after one.
const LISTED_FOR: u64 = 3 * 86_400;
const UNLISTED_FOR: u64 = 86_400;

/// Worlds' pages, fetched one at a time on a background thread as cards come into view.
/// Each environment's pages apart (in memory and on disk, a folder each): one server's page is never shown for the
/// other, and a request goes to the server of the environment it was made in.
pub struct Infos {
    known: Arc<Known>,
    asked: [HashSet<String>; 2],
    tx: mpsc::Sender<(Server, String)>,
    ctx: egui::Context,
    /// Goes with the list: its readers ask nothing more then.
    _here: Arc<()>,
}

type Known = Mutex<[Pages; 2]>;

/// An environment's pages.
#[derive(Default)]
struct Pages {
    /// What Orbiters answered, or this computer keeps of it.
    answers: HashMap<String, Info>,
    /// Orbiters' older copies ([`show_copies`]): on show while there is no answer, and never one.
    copies: HashMap<String, Arc<WorldPage>>,
}

impl Pages {
    /// The answer for world `id`. When Orbiters could not say, its older copy stays on show.
    fn settle(&mut self, id: String, info: Info) {
        if info != Info::Unknown {
            self.copies.remove(&id);
        }
        self.answers.insert(id, info);
    }

    /// What a card of world `id` shows.
    fn shown(&self, id: &str) -> Option<Info> {
        match self.answers.get(id) {
            None | Some(Info::Unknown) if self.copies.contains_key(id) => Some(Info::Listed(self.copies[id].clone())),
            answer => answer.cloned(),
        }
    }
}

/// Where an environment's pages are in [`Infos`].
fn env_index(server: Server) -> usize {
    match server {
        Server::Production => 0,
        Server::Development => 1,
    }
}

/// World pages read at once ([`Infos`]).
const INFO_READERS: usize = 4;

/// The page of world `id` as kept on this computer, and whether it is fresh enough not to ask again.
fn kept_info(server: Server, id: &str) -> (Option<CachedInfo>, bool) {
    let (_, keep) = public_api_of(server);
    let file = cache_dir().join("worlds").join(server.cache_name()).join(format!("{id}.json"));
    let cached = keep.then(|| std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<CachedInfo>(&b).ok())).flatten();
    let fresh = cached.as_ref().is_some_and(|c| visited::now().saturating_sub(c.fetched) < if c.page.is_some() { LISTED_FOR } else { UNLISTED_FOR });
    (cached, fresh)
}

/// A fresh kept page into `known`.
fn store_kept(known: &Known, server: Server, id: String, cached: Option<CachedInfo>) {
    let info = cached.and_then(|c| c.page).map_or(Info::Unlisted, |p| Info::Listed(Arc::new(p)));
    known.locked()[env_index(server)].settle(id, info);
}

/// What Orbiters answered for world `id` (its page, none: not listed), kept, into `known`; when it could not answer, the
/// older answer when there is one (offline).
fn store_info(known: &Known, server: Server, id: String, cached: Option<CachedInfo>, answer: Result<Option<WorldPage>, ()>) {
    let (_, keep) = public_api_of(server);
    let info = match answer {
        Ok(page) => {
            if keep {
                let dir = cache_dir().join("worlds").join(server.cache_name());
                std::fs::create_dir_all(&dir).or_log("a folder could not be made");
                orbiters_core::write_atomic(&dir.join(format!("{id}.json")), &serde_json::to_vec(&CachedInfo { fetched: visited::now(), page: page.clone() }).unwrap_or_default())
                    .or_log("a file could not be written");
            }
            page.map_or(Info::Unlisted, |p| Info::Listed(Arc::new(p)))
        }
        Err(()) => cached.and_then(|c| c.page).map_or(Info::Unknown, |p| Info::Listed(Arc::new(p))),
    };
    known.locked()[env_index(server)].settle(id, info);
}

/// The servers (by address) found not to answer several worlds' pages in one request ([`orbiters_core::account::Api::worlds`]),
/// servers from before it: asked one world at a time for the rest of the run.
static ONE_BY_ONE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Whether `server` may answer several worlds at once (not found otherwise in this run).
fn answers_many(server: Server) -> bool {
    let address = public_api_of(server).0.url("maps/worlds");
    !ONE_BY_ONE.locked().contains(&address)
}

fn ids_of(worlds: &[(String, Option<CachedInfo>)]) -> Vec<String> {
    worlds.iter().map(|(id, _)| id.clone()).collect()
}

/// What Orbiters answered for some of `worlds`, which are then done with ([`store_info`]).
fn store_answers(known: &Known, server: Server, worlds: &mut Vec<(String, Option<CachedInfo>)>, answers: Vec<(String, orbiters_core::maps::Answered)>) {
    for (id, answer) in answers {
        let Some(at) = worlds.iter().position(|(w, _)| *w == id) else { continue };
        let (id, cached) = worlds.swap_remove(at);
        let answer = match answer {
            orbiters_core::maps::Answered::Page(page) => Ok(Some(*page)),
            orbiters_core::maps::Answered::Unlisted => Ok(None),
            orbiters_core::maps::Answered::Failed => Err(()),
            orbiters_core::maps::Answered::Withdrawn => {
                known.locked()[env_index(server)].copies.remove(&id);
                Err(())
            }
        };
        store_info(known, server, id, cached, answer);
    }
}

/// Orbiters' older copies, shown where nothing shows yet until it answers for these worlds. Such a world may have become
/// private since: its copy is no answer, and is never written on this computer.
fn show_copies(known: &Known, server: Server, worlds: &[(String, Option<CachedInfo>)], old: Vec<(String, WorldPage)>) {
    let mut known = known.locked();
    for (id, page) in old {
        if worlds.iter().any(|(w, _)| *w == id) {
            known[env_index(server)].copies.insert(id, Arc::new(page));
        }
    }
}

/// Reads the pages of several worlds none of which is kept fresh (with what is kept of each): in one request from a
/// server that answers several at once; from a server from before, each on its own, [`INFO_READERS`] at once as the
/// readers do. With `old`, what Orbiters has of them shows first ([`show_copies`]). Once `list` is gone, nothing more is asked.
fn read_infos(known: &Known, server: Server, mut worlds: Vec<(String, Option<CachedInfo>)>, ctx: &egui::Context, old: bool, list: &Weak<()>) {
    use orbiters_core::maps::AtOnce;
    if worlds.len() > 1 && answers_many(server) {
        let api = public_api_of(server).0;
        let ask = |worlds: &[(String, Option<CachedInfo>)]| api.worlds(&ids_of(worlds));
        let answer = match old.then(|| api.worlds_known(&ids_of(&worlds))) {
            None => ask(&worlds),
            Some(Ok(Some(AtOnce::Copies { settled, old }))) => {
                store_answers(known, server, &mut worlds, settled);
                show_copies(known, server, &worlds, old);
                orbiters_ui::anim::wake(ctx);
                if worlds.is_empty() || list.strong_count() == 0 {
                    return;
                }
                ask(&worlds)
            }
            // A server from before the question waited for VRChat and answered in full: nothing is asked again.
            Some(Ok(Some(AtOnce::Whole(answers)))) => Ok(Some(answers)),
            Some(Ok(None)) => Ok(None),
            // It may have failed waiting for VRChat (a server from before): not sent a second time.
            Some(Err(e)) => Err(e),
        };
        match answer {
            Ok(Some(answers)) => return store_answers(known, server, &mut worlds, answers),
            // A server from before: one by one, now and for the rest of the run.
            Ok(None) => ONE_BY_ONE.locked().push(public_api_of(server).0.url("maps/worlds")),
            // Offline: the older answers.
            Err(_) => {
                for (id, cached) in worlds {
                    store_info(known, server, id, cached, Err(()));
                }
                return;
            }
        }
    }
    if worlds.len() == 1 {
        let (id, cached) = worlds.remove(0);
        let answer = public_api_of(server).0.world(&id).map_err(drop);
        return store_info(known, server, id, cached, answer);
    }
    let mut lanes: Vec<Vec<(String, Option<CachedInfo>)>> = (0..INFO_READERS).map(|_| Vec::new()).collect();
    for (n, world) in worlds.into_iter().enumerate() {
        lanes[n % INFO_READERS].push(world);
    }
    std::thread::scope(|scope| {
        for lane in lanes.into_iter().filter(|l| !l.is_empty()) {
            let read = move || {
                for (n, (id, cached)) in lane.into_iter().enumerate() {
                    if n > 0 {
                        // Gentle on Orbiters (and on VRChat behind it).
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    if list.strong_count() == 0 {
                        return;
                    }
                    let answer = public_api_of(server).0.world(&id).map_err(drop);
                    store_info(known, server, id, cached, answer);
                    orbiters_ui::anim::wake(ctx);
                }
            };
            std::thread::Builder::new().name("world-infos-one-by-one".into()).spawn_scoped(scope, read).or_log("a thread could not be started"); // i18n: not shown (the log)
        }
    });
}

/// How long a reader waits for the other cards of a frame before asking (they are all asked within one frame).
const GATHER: Duration = Duration::from_millis(16);
/// Held by a test while it asks for the cards of one frame, however slow the computer is.
#[cfg(test)]
pub static ONE_FRAME: Mutex<()> = Mutex::new(());

impl Infos {
    /// For who keeps the first page it gets: only pages Orbiters answers for.
    pub fn new(ctx: &egui::Context) -> Self {
        Self::reading(ctx, false)
    }

    /// For cards that look at every frame ([`Infos::get`]): a page Orbiters has from before shows at once, until its answer
    /// takes its place or says that the world is no longer public.
    pub fn showing_old(ctx: &egui::Context) -> Self {
        Self::reading(ctx, true)
    }

    fn reading(ctx: &egui::Context, old: bool) -> Self {
        let known: Arc<Known> = Arc::default();
        let here = Arc::new(());
        let (tx, rx) = mpsc::channel::<(Server, String)>();
        let clock = ctx.clone();
        // What is asked goes through one thread, which gathers the cards of a frame: the ones kept fresh go to the page
        // at once, the others to the readers, several worlds a request when the server answers several at once.
        // Four readers (a screen of cards in one or two rounds, not twenty one after the other), each a moment apart.
        let (jobs, todo) = mpsc::channel::<(Server, Vec<(String, Option<CachedInfo>)>)>();
        let todo = Arc::new(Mutex::new(todo));
        for n in 0..INFO_READERS {
            let (k, ctx, todo, list) = (known.clone(), ctx.clone(), todo.clone(), Arc::downgrade(&here));
            std::thread::Builder::new()
                .name(format!("world-infos-{n}"))
                .spawn(move || {
                    loop {
                        let next = todo.locked().recv();
                        let Ok((server, worlds)) = next else { return };
                        // The list is gone: what still waits is asked by the next one that shows it.
                        if list.strong_count() == 0 {
                            return;
                        }
                        read_infos(&k, server, worlds, &ctx, old, &list);
                        orbiters_ui::anim::wake(&ctx);
                        // Gentle on Orbiters (and on VRChat behind it).
                        std::thread::sleep(Duration::from_millis(50));
                    }
                })
                .or_log("a thread could not be started"); // i18n: not shown (the log)
        }
        let (k, ctx) = (known.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("world-infos-asked".into())
            .spawn(move || {
                // Ends when the page's `Infos` goes (and with it the readers).
                while let Ok(first) = rx.recv() {
                    let mut asked = vec![first];
                    if answers_many(asked[0].0) {
                        std::thread::sleep(GATHER);
                        #[cfg(test)]
                        drop(ONE_FRAME.locked());
                    }
                    asked.extend(rx.try_iter());
                    let mut stale: Vec<(Server, String, Option<CachedInfo>)> = Vec::new();
                    let mut kept = false;
                    for (server, id) in asked {
                        match kept_info(server, &id) {
                            (cached, true) => {
                                store_kept(&k, server, id, cached);
                                kept = true;
                            }
                            (cached, false) => stale.push((server, id, cached)),
                        }
                    }
                    if kept {
                        orbiters_ui::anim::wake(&ctx);
                    }
                    for server in [Server::Production, Server::Development] {
                        let (mine, rest): (Vec<_>, Vec<_>) = stale.into_iter().partition(|w| w.0 == server);
                        stale = rest;
                        let mut worlds: Vec<(String, Option<CachedInfo>)> = mine.into_iter().map(|(_, id, cached)| (id, cached)).collect();
                        let at_once = if answers_many(server) { orbiters_core::maps::WORLDS_AT_ONCE } else { 1 };
                        while !worlds.is_empty() {
                            let rest = worlds.split_off(at_once.min(worlds.len()));
                            if jobs.send((server, worlds)).is_err() {
                                return;
                            }
                            worlds = rest;
                        }
                    }
                }
            })
            .or_log("a thread could not be started"); // i18n: not shown (the log)
        Self { known, asked: Default::default(), tx, ctx: clock, _here: here }
    }

    /// The world's page once fetched; asks for it the first time.
    pub fn get(&mut self, id: &str) -> Option<Info> {
        // Called for every card in view at every frame: the id is copied only the first time.
        let server = Server::current();
        let e = env_index(server);
        if !self.asked[e].contains(id) {
            self.asked[e].insert(id.to_string());
            // What is kept on this computer shows in this very frame, however old; a new page takes its place.
            let asked = id.to_string();
            let kept = at_once::read(self.ctx.input(|i| i.time), false, move || {
                let (_, keep) = public_api_of(server);
                let file = cache_dir().join("worlds").join(server.cache_name()).join(format!("{asked}.json"));
                keep.then(|| std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<CachedInfo>(&b).ok())).flatten()?.page
            });
            if let Some(Some(page)) = kept {
                self.known.locked()[e].answers.entry(id.to_string()).or_insert_with(|| Info::Listed(Arc::new(page)));
            }
            note_outbound(id);
            self.tx.send((server, id.to_string())).or_log("what a worker was asked did not reach it");
        }
        self.known.locked()[e].shown(id)
    }

    /// The world's page when it was fetched already; asks for nothing.
    pub fn known(&self, id: &str) -> Option<Info> {
        self.known.locked()[env_index(Server::current())].shown(id)
    }

    /// Tests: what is held as Orbiters' answer, whatever shows.
    #[cfg(test)]
    pub(crate) fn answered(&self, id: &str) -> Option<Info> {
        self.known.locked()[env_index(Server::current())].answers.get(id).cloned()
    }

    /// Fetches it again (after sharing something there).
    pub fn refresh(&mut self, id: &str) {
        let server = Server::current();
        let _ = std::fs::remove_file(cache_dir().join("worlds").join(server.cache_name()).join(format!("{id}.json")));
        self.asked[env_index(server)].remove(id);
    }
}

/// A picture to show: below the window and the overlay, since the service lists them too (its gallery entries).
pub use crate::controller::picture_source::Picture;

/// Where a picture stands ([`Pictures::look`]).
pub enum Look {
    NotAsked,
    Loading,
    Ready(TextureHandle),
    Missing,
}

enum Slot {
    /// Being read; `tries`: the failed readings before this one (a retry is not "loading" for the page).
    Loading { tries: u8 },
    Ready(TextureHandle),
    /// Could not be read (`since`: when it failed, egui's clock), `tries` times: read again when asked after
    /// [`retry_after`]. [`NEVER`] tries: its reading panicked, it is not read again.
    Missing { since: f64, tries: u8 },
}

/// A picture whose reading panicked is not read again (the same file would do it again).
const NEVER: u8 = u8::MAX;

/// A picture that could not be read is read again when asked this long after (Night PAGES-UI-4: one network hiccup,
/// a server answering 502 during a deploy, left its card blank until the window was reopened): from 5 s for what comes
/// over the network, 30 s for a file of this computer (a missing file stays missing, mostly), doubling, at most 5 min.
fn retry_after(picture: &Picture, tries: u8) -> Option<f64> {
    if tries == NEVER {
        return None;
    }
    let local = match picture {
        Picture::Glow(inner) => matches!(**inner, Picture::Shot { .. } | Picture::Layer { .. } | Picture::Session(_)),
        p => matches!(p, Picture::Shot { .. } | Picture::Layer { .. } | Picture::Session(_)),
    };
    let first = if local { 30.0 } else { 5.0 };
    Some((first * 2f64.powi(tries.saturating_sub(1).min(16) as i32)).min(300.0))
}

/// A picture that could not be read and nobody asked for since this long is forgotten (its next ask reads it).
const FORGET_MISSING: f64 = 60.0;

/// A picture as the pages keep it, and when they last asked for it (egui's clock).
struct Kept {
    slot: Slot,
    used: f64,
    /// Shown while it is not read yet: a person's picture before their new one ([`profile_pictures`]).
    interim: Option<TextureHandle>,
}

impl Kept {
    /// The bytes of its textures.
    fn bytes(&self) -> usize {
        let shown = match &self.slot {
            Slot::Ready(t) => t.byte_size(),
            _ => 0,
        };
        shown + self.interim.as_ref().map_or(0, |t| t.byte_size())
    }
}

/// A picture read by a loader: its image, or none; `Err` when its reading panicked. `true`: only a stand-in shown until
/// the picture itself arrives.
type Loaded = (Picture, Result<Option<ColorImage>, ()>, bool);

/// Bytes of picture textures kept (about forty thumbnails, two screens of a world's pictures): those asked for
/// most recently. The others are decoded again (from the small copies kept on disk) when they come back into view.
const KEEP_BYTES: usize = 20 << 20;

/// What a new set of pictures keeps ([`KEEP_BYTES`] unless the process says less: the SteamVR overlay, which paints on the
/// processor, so that its textures are the computer's memory; batch 1202 footprint).
static DEFAULT_KEEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(KEEP_BYTES);

/// Every set of pictures made from now on in this process keeps `bytes` of textures at most.
pub fn keep_by_default(bytes: usize) {
    DEFAULT_KEEP.store(bytes, std::sync::atomic::Ordering::Relaxed);
}

/// A waiting picture nobody asked for since this long (scrolled past) is not decoded after all.
const STALE_REQUEST: f64 = 2.0;

/// A page's pictures: read by the process's one pool of loaders ([`pool`]: newest requests first, one read for every set
/// that asks), uploaded as textures on the interface thread. A set made and never used (a picture window makes one that its
/// first frame replaces) costs nothing.
pub struct Pictures {
    slots: HashMap<Picture, Kept>,
    /// Bytes of textures kept at most, but for what shows.
    keep: usize,
    /// Who this set is to the pool, and where what was read for it arrives.
    asker: pool::Asker,
    done: Arc<Mutex<Vec<Loaded>>>,
    /// Whether it asked the pool for anything yet (tests).
    asked: bool,
    /// When the pictures were last trimmed to [`KEEP_BYTES`] (egui's clock).
    trimmed: f64,
    /// The clock of the frame asking now, and of the frame before it: what that one asked for is on screen. Trimming
    /// runs at a frame's first ask, before its other pictures were asked; after the window stood still (no frame drawn)
    /// for more than a second, "asked in the last second" protected none of them (PAGES-UI-5).
    frame: f64,
    frame_before: f64,
    /// Where profile pictures are read (the background's too).
    backend: Option<crate::backend::Ctl>,
    /// The interface to wake when a picture that could not be read may be read again.
    wake: egui::Context,
}

impl Pictures {
    pub fn new(ctx: &egui::Context) -> Self {
        Self::with_backend(ctx, None)
    }
    pub fn with_backend(ctx: &egui::Context, backend: Option<crate::backend::Ctl>) -> Self {
        static SETS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let done: Arc<Mutex<Vec<Loaded>>> = Arc::default();
        let set = SETS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            slots: HashMap::new(),
            keep: DEFAULT_KEEP.load(std::sync::atomic::Ordering::Relaxed),
            asker: pool::Asker { set, done: done.clone(), ctx: ctx.clone(), backend: backend.clone() },
            done,
            asked: false,
            trimmed: f64::NEG_INFINITY,
            frame: f64::NEG_INFINITY,
            frame_before: f64::NEG_INFINITY,
            backend,
            wake: ctx.clone(),
        }
    }

    /// The service it reads through.
    pub(crate) fn backend(&self) -> Option<&crate::backend::Ctl> {
        self.backend.as_ref()
    }

    /// The same within `bytes` of textures ([`KEEP_BYTES`] otherwise).
    pub(crate) fn within(mut self, bytes: usize) -> Self {
        self.keep = bytes;
        self
    }

    /// The bytes of the textures it keeps.
    pub(crate) fn bytes(&self) -> usize {
        self.slots.values().map(Kept::bytes).sum()
    }

    /// Asks the pool for `picture`, for this set.
    fn ask(&mut self, picture: &Picture) {
        self.asked = true;
        pool::pool().ask(picture, self.asker.clone());
    }

    /// Whether the loader threads were started (tests).
    #[cfg(test)]
    pub(crate) fn started(&self) -> bool {
        self.asked
    }

    /// The picture as a texture once decoded; asks for it the first time (and again to bring it forward while it
    /// waits, so what is on screen loads first).
    pub fn get(&mut self, ctx: &egui::Context, picture: &Picture) -> Option<TextureHandle> {
        let now = ctx.input(|i| i.time);
        self.get_at(&crate::overlay::PaintTextures::of(ctx), now, picture)
    }

    pub(crate) fn get_at(&mut self, textures: &crate::overlay::PaintTextures, now: f64, picture: &Picture) -> Option<TextureHandle> {
        if now != self.frame {
            (self.frame_before, self.frame) = (self.frame, now);
        }
        for (p, image, interim) in std::mem::take(&mut *self.done.locked()) {
            // One no longer wanted (scrolled past while it was decoded) is dropped.
            let Some(kept) = self.slots.get_mut(&p) else { continue };
            if interim {
                if let (Ok(Some(image)), Slot::Loading { .. }) = (image, &kept.slot) {
                    kept.interim = Some(textures.load_texture(format!("picture-{:x}-before", key(&p)), image, TextureOptions::LINEAR));
                }
                continue;
            }
            let tries = match kept.slot {
                Slot::Loading { tries } => tries,
                _ => 0,
            };
            kept.slot = match image {
                Ok(Some(image)) => {
                    kept.interim = None;
                    let texture = textures.load_texture(format!("picture-{:x}", key(&p)), image, TextureOptions::LINEAR);
                    if let Some(name) = at_once::name(&p) {
                        at_once::keep(textures, name, &texture);
                    }
                    Slot::Ready(texture)
                }
                Ok(None) => Slot::Missing { since: now, tries: tries.saturating_add(1).min(NEVER - 1) },
                Err(()) => Slot::Missing { since: now, tries: NEVER },
            };
        }
        if now - self.trimmed > 0.5 {
            self.trimmed = now;
            self.trim(now);
        }
        match self.slots.get_mut(picture) {
            Some(kept) => {
                kept.used = now;
                let interim = kept.interim.clone();
                match &kept.slot {
                    Slot::Ready(t) => Some(t.clone()),
                    &Slot::Missing { since, tries } => {
                        // Asked again (it is on screen): read again once its wait is over; woken then.
                        let Some(wait) = retry_after(picture, tries) else { return interim };
                        if now - since >= wait {
                            kept.slot = Slot::Loading { tries };
                            self.asked = true;
                            pool::pool().ask(picture, self.asker.clone());
                        } else {
                            self.wake.request_repaint_after(std::time::Duration::from_secs_f64(since + wait - now));
                        }
                        interim
                    }
                    Slot::Loading { .. } => {
                        // (Not waiting: a loader has it, or VRChat is being asked for it.)
                        if pool::pool().forward(picture) {
                        } else if let Picture::Profile { scope, url, user } = picture {
                            profile_pictures::Profiles::for_scope(scope).bump(url, user.as_deref());
                        }
                        interim
                    }
                }
            }
            None => {
                // One of VRChat's, shown on another page or under another state of the sign-in already, or kept on this
                // computer: in this very frame (REQUEST28).
                let name = at_once::name(picture);
                let mut interim = None;
                if let Some(name) = name {
                    let texture = at_once::texture(textures, &name).or_else(|| {
                        let (image, exact) = at_once::kept(picture, now)?;
                        #[cfg(test)]
                        DECODED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let texture = textures.load_texture(format!("picture-{:x}", key(picture)), image, TextureOptions::LINEAR);
                        if exact {
                            at_once::keep(textures, name, &texture);
                            return Some(texture);
                        }
                        interim = Some(texture);
                        None
                    });
                    if let Some(texture) = texture {
                        self.slots.insert(picture.clone(), Kept { slot: Slot::Ready(texture.clone()), used: now, interim: None });
                        return Some(texture);
                    }
                }
                let interim = interim.or_else(|| self.at_its_last_address(picture));
                self.slots.insert(picture.clone(), Kept { slot: Slot::Loading { tries: 0 }, used: now, interim: interim.clone() });
                self.ask(picture);
                interim
            }
        }
    }

    /// The picture on screen until now of what `picture` shows at a new address (a world whose page changed it).
    fn at_its_last_address(&self, picture: &Picture) -> Option<TextureHandle> {
        let Picture::Remote { world_id, large, .. } = picture else { return None };
        let before = self.slots.iter().filter(|(p, k)| k.used >= self.frame_before && matches!(p, Picture::Remote { world_id: w, large: l, .. } if w == world_id && l == large));
        before.max_by(|a, b| a.1.used.total_cmp(&b.1.used)).and_then(|(_, k)| match &k.slot {
            Slot::Ready(t) => Some(t.clone()),
            _ => k.interim.clone(),
        })
    }

    /// Where `picture` stands, asking nothing.
    pub fn look(&self, picture: &Picture) -> Look {
        match self.slots.get(picture).map(|k| &k.slot) {
            None => Look::NotAsked,
            Some(Slot::Loading { .. }) => Look::Loading,
            Some(Slot::Ready(t)) => Look::Ready(t.clone()),
            Some(Slot::Missing { .. }) => Look::Missing,
        }
    }

    /// One that could not be read is read again at its next ask, without its wait (the person asked for it anew).
    pub fn again(&mut self, picture: &Picture) {
        if let Some(Slot::Missing { since, tries }) = self.slots.get_mut(picture).map(|k| &mut k.slot) {
            if *tries != NEVER {
                (*since, *tries) = (f64::NEG_INFINITY, 0);
            }
        }
    }

    /// The pictures of VRChat people a page will show (the whole friends list, in its order: `(address, usr_ id)`), read
    /// with the session of `scope`: those not kept on this computer are completed from VRCX's and VRCNext's copies, and
    /// the rest asked of VRChat in the background, slowly ([`profile_pictures::Profiles::warm`]).
    /// A person's picture that could not be had is asked again at its next look, not after its wait (up to five minutes):
    /// a new list, or the session back after waiting, is when it can be had.
    pub fn warm_profiles(&mut self, scope: &crate::controller::vrchat_data::Scope, items: Vec<(String, Option<String>)>) {
        for (picture, kept) in &mut self.slots {
            if let (Picture::Profile { .. }, Slot::Missing { since, tries }) = (picture, &mut kept.slot) {
                if *tries != NEVER {
                    (*since, *tries) = (f64::NEG_INFINITY, 0);
                }
            }
        }
        if let Some(backend) = &self.backend {
            profile_pictures::Profiles::for_scope(scope).warm(items, profile_fetch(backend, scope));
        }
    }

    /// Whether pictures asked for are still being decoded.
    pub fn loading(&self) -> bool {
        self.slots.values().any(|k| matches!(k.slot, Slot::Loading { tries: 0 }))
    }

    /// Requests nobody repeated for [`STALE_REQUEST`] leave the queue, and the textures asked for longest ago go
    /// beyond [`KEEP_BYTES`] (a big library browsed end to end would otherwise keep hundreds).
    fn trim(&mut self, now: f64) {
        // What the frame before asked for is on screen, however long ago that frame was drawn.
        let shown = self.frame_before;
        let stale = |k: &Kept| k.used < shown && match k.slot {
            Slot::Loading { .. } => now - k.used > STALE_REQUEST,
            // Not read, and nobody asks any more: forgotten (a page browsed end to end kept every one).
            Slot::Missing { .. } => now - k.used > FORGET_MISSING,
            Slot::Ready(_) => false,
        };
        if self.asked {
            let slots = &self.slots;
            pool::pool().let_go(self.asker.set, |p| slots.get(p).is_none_or(|k| stale(k)));
        }
        self.slots.retain(|_, k| !stale(k));
        let mut total = self.bytes();
        if total <= self.keep {
            return;
        }
        // What was on screen in the last second, or in the frame before, stays, whatever it weighs.
        let mut old: Vec<(f64, Picture, usize)> =
            self.slots.iter().filter(|(_, k)| matches!(k.slot, Slot::Ready(_)) && k.used < now - 1.0 && k.used < shown).map(|(p, k)| (k.used, p.clone(), k.bytes())).collect();
        old.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, p, size) in old {
            if total <= self.keep {
                break;
            }
            self.slots.remove(&p);
            total -= size;
        }
    }

    /// Lets go of the large pictures (the viewer closed).
    pub fn forget_large(&mut self) {
        self.slots.retain(|p, _| !matches!(p, Picture::Shot { width, .. } | Picture::Layer { width, .. } if *width > THUMB_WIDTH));
    }

    /// Whether this loader currently holds decoded GPU textures.
    #[allow(dead_code)]
    pub fn has_textures(&self) -> bool {
        self.slots.values().any(|k| matches!(k.slot, Slot::Ready(_)) || k.interim.is_some())
    }

    /// Releases every decoded GPU texture and pending request, shrinking internal maps.
    #[allow(dead_code)]
    pub fn clear(&mut self) {
        if self.asked {
            pool::pool().let_go(self.asker.set, |_| true);
        }
        self.done.locked().clear();
        self.slots.clear();
        self.slots.shrink_to_fit();
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        if self.asked {
            pool::pool().let_go(self.asker.set, |_| true);
        }
    }
}

/// Pictures as pixels, for what draws them from a texture of its own (a graph's atlas, `crate::pages::graph3d`): read by the same
/// pool as every page's, each handed over once and not kept here.
pub struct Pixels {
    asker: pool::Asker,
    done: Arc<Mutex<Vec<Loaded>>>,
    slots: HashMap<Picture, Asked>,
    /// Made-up pictures, nothing read (pictures of the pages, the bench).
    stand_in: Option<StandIn>,
}

/// A made-up picture for an address.
pub type StandIn = Arc<dyn Fn(&str) -> ColorImage + Send + Sync>;

enum Asked {
    Reading { tries: u8, used: f64 },
    Given,
    Missing { since: f64, tries: u8 },
}

impl Pixels {
    pub fn new(ctx: &egui::Context, backend: Option<crate::backend::Ctl>) -> Self {
        let pictures = Pictures::with_backend(ctx, backend);
        Self { asker: pictures.asker.clone(), done: pictures.done.clone(), slots: HashMap::new(), stand_in: None }
    }

    /// `picture` is on show at `now` (egui's clock): it is read, or read again after its wait when it could not be.
    pub fn want(&mut self, now: f64, picture: &Picture) {
        let tries = match self.slots.get_mut(picture) {
            Some(Asked::Given) => return,
            Some(Asked::Reading { used, .. }) => {
                *used = now;
                return;
            }
            Some(Asked::Missing { since, tries }) => match retry_after(picture, *tries) {
                Some(wait) if now - *since >= wait => *tries,
                _ => return,
            },
            None => 0,
        };
        self.slots.insert(picture.clone(), Asked::Reading { tries, used: now });
        match (&self.stand_in, picture) {
            (Some(of), Picture::Profile { url, .. }) => self.done.locked().push((picture.clone(), Ok(Some(of(url))), false)),
            _ => pool::pool().ask(picture, self.asker.clone()),
        }
    }

    /// What was read since the last time (a person's picture before their new one may come first). What nobody wanted for a while
    /// leaves the queue.
    pub fn arrived(&mut self, now: f64) -> Vec<(Picture, ColorImage)> {
        let slots = &mut self.slots;
        let stale = |a: &Asked| matches!(a, Asked::Reading { used, .. } if now - used > STALE_REQUEST);
        if slots.values().any(stale) {
            pool::pool().let_go(self.asker.set, |p| slots.get(p).is_some_and(stale));
            slots.retain(|_, a| !stale(a));
        }
        let mut out = Vec::new();
        for (picture, image, interim) in std::mem::take(&mut *self.done.locked()) {
            let Some(asked) = slots.get_mut(&picture) else { continue };
            let tries = if let Asked::Reading { tries, .. } = asked { *tries } else { 0 };
            match image {
                Ok(Some(image)) => {
                    if !interim {
                        *asked = Asked::Given;
                    }
                    out.push((picture, image));
                }
                Ok(None) if !interim => *asked = Asked::Missing { since: now, tries: tries.saturating_add(1).min(NEVER - 1) },
                Err(()) => *asked = Asked::Missing { since: now, tries: NEVER },
                Ok(None) => {}
            }
        }
        out
    }

    /// Its pixels are gone: it is read again when it is wanted.
    pub fn let_go(&mut self, picture: &Picture) {
        self.slots.remove(picture);
    }
    pub fn forget(&mut self) {
        pool::pool().let_go(self.asker.set, |_| true);
        self.slots.clear();
    }
    pub fn stand_in(&mut self, of: StandIn) {
        self.stand_in = Some(of);
    }
}

impl Drop for Pixels {
    fn drop(&mut self) {
        pool::pool().let_go(self.asker.set, |_| true);
    }
}

/// [`Picture::World`] and [`Picture::Avatar`] as a loader reads them.
#[cfg(test)]
pub(crate) fn read_for_tests(backend: &crate::backend::Ctl, picture: &Picture) -> Option<ColorImage> {
    match picture {
        Picture::World { scope, world_id, url } => world_picture(Some(backend), scope, world_id, url),
        Picture::Avatar { scope, avatar_id, url } => avatar_picture(Some(backend), scope, avatar_id, url),
        Picture::Wide { scope, url } => wide_picture(Some(backend), scope, url),
        _ => None,
    }
}

/// Reads one picture for the pool (on one of its loaders) and hands it to every set asking for it. A decoder that panics
/// on a file of any origin ends this picture, not the loader (three such files stopped every picture of the page).
fn read_one(picture: &Picture, asker: &pool::Asker) {
    let pool = pool::pool();
    let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Picture::Profile { scope, url, user } = picture {
            // Kept, or VRCX's or VRCNext's copy: now. Else asked of VRChat; the answer comes later.
            let reply: profile_pictures::Reply = {
                let picture = picture.clone();
                Box::new(move |image| {
                    #[cfg(test)]
                    if image.is_some() {
                        DECODED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    pool::pool().deliver(&picture, Ok(image), false);
                })
            };
            let via = asker.backend.as_ref().map(|b| profile_fetch(b, scope));
            profile_pictures::Profiles::for_scope(scope)
                .load(url, user.as_deref(), via, |old| pool.deliver(picture, Ok(Some(old)), true), reply)
                .map(|image| Some(Some(image)))
                .unwrap_or(None)
        } else if let Picture::World { scope, world_id, url } = picture {
            Some(world_picture(asker.backend.as_ref(), scope, world_id, url))
        } else if let Picture::Avatar { scope, avatar_id, url } = picture {
            Some(avatar_picture(asker.backend.as_ref(), scope, avatar_id, url))
        } else if let Picture::Wide { scope, url } = picture {
            Some(wide_picture(asker.backend.as_ref(), scope, url))
        } else {
            // The environment of the moment, for each picture (one chosen since the loader started is the one asked; CORE2-13).
            let (api, keep) = public_api();
            if !keep || kept_shown::of(picture).is_none() {
                return Some(decode(&api, keep, picture));
            }
            // Orbiters' picture kept at the size shown: exact, it is all; else shown until it is read again, once in this run.
            match kept_shown::read(picture) {
                Some((image, true)) => return Some(Some(image)),
                Some((image, false)) => pool.deliver(picture, Ok(Some(image)), true),
                None => {}
            }
            if let Some((image, for_good)) = decode_served(&api, keep, picture) {
                // Handed over first, kept after.
                pool.deliver(picture, Ok(Some(image.clone())), false);
                #[cfg(test)]
                DECODED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                keep_shown(picture, &image, for_good);
                return None;
            }
            Some(None)
        }
    }))
    .map_err(|_| ());
    // `None`: asked of VRChat and handed over when it comes, or handed over already.
    let image = match image {
        Ok(Some(image)) => Ok(image),
        Ok(None) => return,
        Err(()) => Err(()),
    };
    #[cfg(test)]
    if matches!(image, Ok(Some(_))) {
        DECODED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    pool.deliver(picture, image, false);
}

/// An animated picture of VRChat's shop at `url`, whole (the same for whoever wears it): kept on this computer, at most
/// `files` and `bytes` of them, or read once by `fetch`, which gives only what can be shown. Not written while VRChat is used
/// through another computer (`keeps`: [`crate::controller::vrchat_data::Scope::keeps`]).
pub(crate) fn worn_file(url: &str, (files, bytes): (usize, u64), keeps: bool, fetch: impl Fn(&str) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let dir = cache_dir().join("worn");
    let file = dir.join(remote_file_name("worn", url, false));
    if let Some(kept) = std::fs::read(&file).ok().filter(|b| !b.is_empty()) {
        return Some(kept);
    }
    let read = fetch(url)?;
    if keeps && std::fs::create_dir_all(&dir).is_ok() {
        orbiters_core::write_atomic(&file, &read).or_log("a file could not be written");
        trim_folder(&dir, files, bytes);
    }
    Some(read)
}

/// How a person's picture is asked of VRChat: through the service, with the session of `scope`.
pub(crate) fn profile_fetch(backend: &crate::backend::Ctl, scope: &crate::controller::vrchat_data::Scope) -> profile_pictures::Fetch {
    use crate::controller::vrchat_data::{Request, Response};
    let (backend, scope) = (backend.clone(), scope.clone());
    std::sync::Arc::new(move |url: &str| match backend.vrchat_data(scope.clone(), Request::Image { url: url.to_string() }) {
        Ok(Response::Image(bytes)) => Ok(bytes),
        Ok(_) => Err(String::new()),
        Err(e) => Err(e),
    })
}

/// A picture on this computer (a screenshot, from its kept thumbnail, or a session's thumbnail) decoded on the calling
/// thread, for the drag image of Photos & captures' cards; None for pictures from the network.
pub fn decode_local(picture: &Picture) -> Option<ColorImage> {
    #[cfg(test)]
    DECODED_HERE.with(|n| n.set(n.get() + 1));
    match picture {
        Picture::Shot { .. } | Picture::Layer { .. } | Picture::Session(_) => decode(&Api::new(Server::Production), true, picture),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: the pictures [`decode_local`] decoded on this thread.
    pub static DECODED_HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Thumbnails are this wide (kept on disk).
pub const THUMB_WIDTH: u32 = 560;

fn key(p: &Picture) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    p.hash(&mut h);
    h.finish()
}

fn decode(api: &Api, keep: bool, picture: &Picture) -> Option<ColorImage> {
    // Orbiters' pictures kept at the size shown: exact ones are not asked again; the others once in each run.
    if keep {
        if let Some((image, true)) = kept_shown::read(picture) {
            return Some(image);
        }
        let (image, for_good) = decode_served(api, keep, picture)?;
        keep_shown(picture, &image, for_good);
        return Some(image);
    }
    decode_fresh(api, keep, picture)
}

/// Keeps an Orbiters picture at the size shown: for good when the server answered it as the same picture for good.
fn keep_shown(picture: &Picture, image: &ColorImage, for_good: bool) {
    if for_good {
        kept_shown::write_for_good(picture, image);
    } else {
        kept_shown::write(picture, image);
    }
}

/// [`decode_fresh`], and whether the server answered the picture as the same for good (`Cache-Control: immutable`).
fn decode_served(api: &Api, keep: bool, picture: &Picture) -> Option<(ColorImage, bool)> {
    match picture {
        Picture::Capture { development, id, large } => capture_picture(*development, *id, *large),
        Picture::EventCover { development, id, revision } => event_cover(*development, id, revision.as_deref()),
        p => decode_fresh(api, keep, p).map(|image| (image, false)),
    }
}

/// Whether an answer says it is the same for good (a server's `Cache-Control: …, immutable`).
fn immutable(response: &ureq::http::Response<ureq::Body>) -> bool {
    response.headers().get_all("cache-control").iter().filter_map(|v| v.to_str().ok()).any(|v| v.split(',').any(|d| d.trim().eq_ignore_ascii_case("immutable")))
}

/// A photo on Orbiters, made a tile (fitted inside 560 x 1120) unless `large` (inside 2048 x 4096), and whether it is
/// the same for good. Its tile is asked as the server's copy of it at that size (`tile=1`: the very pixels made here from
/// the whole picture, lossless; the whole file when that is not smaller), which this app's step of fitting leaves as it
/// is (`worlds::server_tiles` tests both). A server from before sends the whole picture, made a tile here as always.
fn capture_picture(development: bool, id: u64, large: bool) -> Option<(ColorImage, bool)> {
    let server = if development { Server::Development } else { Server::Production };
    #[cfg(test)]
    let reader = stand_in().map(|base| (Api::at(&base), "bench".to_string()));
    #[cfg(not(test))]
    let reader: Option<(Api, String)> = None;
    let (api, token) = match reader {
        Some(r) => r,
        None => crate::member::reading(server)?.api(),
    };
    let address = if large { format!("captures/picture/{id}/file") } else { format!("captures/picture/{id}/file?tile=1") };
    let r = api.agent().get(&api.url(&address)).header("Authorization", &format!("Bearer {token}")).call().ok()?;
    if !r.status().is_success() {
        return None;
    }
    let for_good = !large && immutable(&r);
    let bytes = r.into_body().with_config().limit(32 << 20).read_to_vec().ok()?;
    let image = image::load_from_memory(&bytes).ok()?.thumbnail(if large { 2048 } else { 560 }, if large { 4096 } else { 1120 }).to_rgba8();
    Some((ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw()), for_good))
}

/// An event's cover, fitted inside 1600 x 900, and whether it is the same for good: read at its card's revision when
/// known, as the server's lossless copy ([`orbiters_core::account::Api::event_cover_url`]).
fn event_cover(development: bool, id: &str, revision: Option<&str>) -> Option<(ColorImage, bool)> {
    let server = if development { Server::Development } else { Server::Production };
    let api = crate::member::reading(server).map_or_else(|| Api::new(server), |m| m.api().0);
    #[cfg(test)]
    let api = stand_in().map_or(api, |base| Api::at(&base));
    let r = api.agent().get(&api.event_cover_url(id, revision).ok()?).call().ok()?;
    if !r.status().is_success() {
        return None;
    }
    let for_good = revision.is_some() && immutable(&r);
    let bytes = r.into_body().with_config().limit(16 << 20).read_to_vec().ok()?;
    let image = image::load_from_memory(&bytes).ok()?.thumbnail(1600, 900).to_rgba8();
    Some((ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw()), for_good))
}

/// [`decode`], from where the picture is, nothing kept looked at.
fn decode_fresh(api: &Api, keep: bool, picture: &Picture) -> Option<ColorImage> {
    match picture {
        Picture::Profile { .. } => None, // Requires the service backend, handled by the loader.
        // Not the server's thumbnail (640 pixels, lossy WebP): smaller than a portrait tile and not the same pixels.
        Picture::Capture { development, id, large } => capture_picture(*development, *id, *large).map(|(image, _)| image),
        Picture::CaptureView { development, id, url, large } => {
            let server = if *development { Server::Development } else { Server::Production };
            // As the other public reads: another server when `ORBITERS_PUBLIC_API` names one (screenshots), asked
            // without the account and kept in memory only.
            #[cfg(test)]
            let stand_in = stand_in();
            #[cfg(not(test))]
            let stand_in: Option<String> = None;
            let (api, token) = match stand_in.or_else(|| std::env::var("ORBITERS_PUBLIC_API").ok()) {
                Some(base) if !base.is_empty() => (Api::at(&base), None),
                _ => match crate::member::reading(server).map(|m| m.api()) {
                    Some((api, token)) => (api, Some(token)),
                    None => (Api::new(server), None),
                },
            };
            let file = keep.then(|| capture_view_file(*development, *id, url, *large));
            let image = capture_view(&api, token.as_deref(), url, *large, file.as_deref())?;
            Some(ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw()))
        }
        Picture::EventCover { development, id, revision } => event_cover(*development, id, revision.as_deref()).map(|(image, _)| image),
        Picture::Glow(inner) => {
            let full = decode(api, keep, inner)?;
            let [w, h] = full.size;
            let rgba: Vec<u8> = full.pixels.iter().flat_map(|c| c.to_array()).collect();
            let full = image::RgbaImage::from_raw(w as u32, h as u32, rgba)?;
            let (tw, th) = if w >= h { (16, (16 * h / w.max(1)).max(1) as u32) } else { ((16 * w / h.max(1)).max(1) as u32, 16) };
            let small = image::imageops::thumbnail(&full, tw, th);
            Some(ColorImage::from_rgba_premultiplied([small.width() as usize, small.height() as usize], small.as_raw()))
        }
        Picture::Gallery { development, asset, id, url, large } => {
            let given = (!url.is_empty()).then(|| fetch_image(api, url).ok()).flatten();
            let bytes = match given {
                Some(b) => b,
                None if *id != 0 => {
                    let server = if *development { Server::Development } else { Server::Production };
                    let (api, token) = crate::member::reading(server)?.api();
                    let renewed = api.picture_source(&token, *asset, *id, !url.is_empty()).ok()?;
                    let url = if *large { renewed.full_url.or(renewed.src) } else { renewed.src }?;
                    fetch_image(&api, &url).ok()?
                }
                None => return None,
            };
            let image = image::load_from_memory(&bytes).ok()?.thumbnail(if *large { 2048 } else { 560 }, if *large { 4096 } else { 1120 }).to_rgba8();
            Some(ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw()))
        }
        Picture::Session(dir) => {
            let (w, h, rgba) = bundle::read_thumbnail(dir)?;
            Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
        }
        Picture::Shot { path, width, .. } => {
            if let Some((h, rgba)) = picture_cache::read(picture, path, *width) {
                return Some(ColorImage::from_rgba_unmultiplied([h.width as usize, h.height as usize], &rgba));
            }
            let before = picture_cache::stamp(path);
            let (tw, th, rgb) = shrink::shot(path, *width)?;
            picture_cache::write(picture, path, *width, before, &qoi::encode(&rgb, tw, th, 3));
            Some(ColorImage::from_rgb([tw as usize, th as usize], &rgb))
        }
        Picture::Layer { path, width } => {
            if let Some((h, rgba)) = picture_cache::read(picture, path, *width) {
                return Some(ColorImage::from_rgba_premultiplied([h.width as usize, h.height as usize], &rgba));
            }
            let before = picture_cache::stamp(path);
            let (tw, th, rgba) = shrink::layer(path, *width)?;
            if tw == 0 {
                return None;
            }
            picture_cache::write(picture, path, *width, before, &qoi::encode(&rgba, tw, th, 4));
            Some(ColorImage::from_rgba_premultiplied([tw as usize, th as usize], &rgba))
        }
        Picture::Remote { world_id, url, large } => {
            let file = cache_dir().join("worlds").join(remote_file_name(world_id, url, *large));
            // One kept that cannot be read (cut short) is fetched again.
            let kept = keep.then(|| std::fs::read(&file).ok()).flatten().and_then(|b| decode_image(&b));
            let (w, h, rgba) = match kept {
                Some(picture) => picture,
                None => {
                    note_outbound(world_id);
                    let b = fetch_image(api, url).ok()?;
                    if keep {
                        std::fs::create_dir_all(file.parent()?).or_log("a folder could not be made");
                        orbiters_core::write_atomic(&file, &b).or_log("a file could not be written");
                    }
                    decode_image(&b)?
                }
            };
            Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
        }
        // (Read with a session, by the loader itself.)
        Picture::World { world_id, url, .. } => kept_world(world_id, url),
        Picture::Avatar { avatar_id, url, .. } => kept_avatar(avatar_id, url),
        Picture::Wide { .. } => None,
        Picture::RemoteKept { world_id, url } => {
            let file = cache_dir().join("worlds").join(remote_file_name(world_id, url, false));
            let (w, h, rgba) = decode_image(&std::fs::read(&file).ok()?)?;
            Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
        }
    }
}

/// The picture at `url` as VRChat sent it, where VRChat is used through another of the member's computers.
fn kept_through(url: &str) -> Option<Vec<u8>> {
    orbiters_core::vrchat_through::picture(&orbiters_core::vrchat_through::dir(), url)
}

fn kept_world(world_id: &str, url: &str) -> Option<ColorImage> {
    let (w, h, rgba) = decode_image(&std::fs::read(cache_dir().join("worlds").join(remote_file_name(world_id, url, false))).ok().or_else(|| kept_through(url))?)?;
    Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
}

/// [`Picture::Wide`], on a loader thread: kept for this account, or asked of VRChat through the service and kept.
fn wide_picture(backend: Option<&crate::backend::Ctl>, scope: &crate::controller::vrchat_data::Scope, url: &str) -> Option<ColorImage> {
    use profile_pictures::{Kept, Profiles, Size};
    let profiles = Profiles::for_scope(scope);
    if let Kept::Exact(image) = profiles.now(url, None, Size::Wide) {
        return Some(image);
    }
    let bytes = profile_fetch(backend.filter(|_| scope.signed_in())?, scope)(url).ok()?;
    let image = profile_pictures::smaller(&bytes, Size::Wide)?;
    if scope.account().is_some() {
        profiles.keep_sent(url, Size::Wide, &image, &bytes);
    }
    Some(ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw()))
}

/// [`Picture::World`], on a loader thread: kept, or asked once of VRChat through the service (without a session, as any
/// world's public picture) and kept.
fn world_picture(backend: Option<&crate::backend::Ctl>, scope: &crate::controller::vrchat_data::Scope, world_id: &str, url: &str) -> Option<ColorImage> {
    if let Some(kept) = kept_world(world_id, url) {
        return Some(kept);
    }
    note_outbound(world_id);
    let bytes = match backend.filter(|_| scope.signed_in()) {
        Some(backend) => profile_fetch(backend, scope)(url).ok()?,
        // Tests reach nothing but their own stand-in for the service.
        None if cfg!(test) => return None,
        None => fetch_image(&public_api().0, url).ok()?,
    };
    let (w, h, rgba) = decode_image(&bytes)?;
    let file = cache_dir().join("worlds").join(remote_file_name(world_id, url, false));
    if scope.keeps() && file.parent().is_some_and(|dir| std::fs::create_dir_all(dir).is_ok()) {
        orbiters_core::write_atomic(&file, &bytes).or_log("a file could not be written");
    }
    Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
}

fn avatar_file(avatar_id: &str, url: &str) -> PathBuf {
    cache_dir().join("avatars").join(remote_file_name(avatar_id, url, false))
}

/// Where an avatar's picture is kept (tests: to put one there as the window would have).
#[cfg(test)]
pub(crate) fn avatar_file_for_test(avatar_id: &str, url: &str) -> PathBuf {
    avatar_file(avatar_id, url)
}

fn kept_avatar(avatar_id: &str, url: &str) -> Option<ColorImage> {
    if !orbiters_contracts::avatar_gun::is_avatar_id(avatar_id) {
        return None;
    }
    let (w, h, rgba) = decode_avatar(&std::fs::read(avatar_file(avatar_id, url)).ok().or_else(|| kept_through(url))?)?;
    Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
}

/// The widest an avatar's picture is decoded: a card shows it at most this wide (VRChat's full pictures are 1200 wide;
/// a smaller texture loads and uploads faster and keeps more cards within the textures kept).
pub const AVATAR_PICTURE_WIDTH: u32 = 512;
/// The avatars' pictures kept on disk: at most so many files and bytes, the oldest written first out.
/// Kept for as long as they fit (a search made months later shows its pictures at once); emptied on its own by a
/// cleaning surface (`controller::avatar_cache::empty`).
pub const AVATAR_FILES_KEPT: usize = 10_000;
pub const AVATAR_BYTES_KEPT: u64 = 500 << 20;

/// An avatar's picture as RGBA at the size a card shows (made smaller, never larger), on the loader thread.
pub fn decode_avatar(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let image = image::load_from_memory(bytes).ok()?;
    let image = if image.width() > AVATAR_PICTURE_WIDTH { image.thumbnail(AVATAR_PICTURE_WIDTH, AVATAR_PICTURE_WIDTH * 4) } else { image };
    let image = image.to_rgba8();
    Some((image.width(), image.height(), image.into_raw()))
}

/// (Below both the service and the surfaces, which trim their folders alike: `layers`.)
pub use orbiters_core::trim_folder;

/// Every so many avatar pictures written, their folder is trimmed (on the loader thread that wrote).
fn trim_avatars_now_and_then() {
    static WRITTEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if WRITTEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 64 == 0 {
        trim_folder(&cache_dir().join("avatars"), AVATAR_FILES_KEPT, AVATAR_BYTES_KEPT);
    }
}

/// Has an avatar's picture kept before a page shows it (on a worker; one kept is not asked for).
pub(crate) fn keep_avatar_ahead(backend: &crate::backend::Ctl, scope: &crate::controller::vrchat_data::Scope, avatar_id: &str, url: &str) {
    if !avatar_file(avatar_id, url).is_file() && !orbiters_core::vrchat_through::has_picture(&orbiters_core::vrchat_through::dir(), url) {
        avatar_picture(Some(backend), scope, avatar_id, url);
    }
}

/// [`Picture::Avatar`], on a loader thread: kept, or read through the service (VRChat's image hosts with the person's
/// session) and kept; without one, as any public picture.
fn avatar_picture(backend: Option<&crate::backend::Ctl>, scope: &crate::controller::vrchat_data::Scope, avatar_id: &str, url: &str) -> Option<ColorImage> {
    if let Some(kept) = kept_avatar(avatar_id, url) {
        return Some(kept);
    }
    if !orbiters_contracts::avatar_gun::vrchat_picture(url) || !orbiters_contracts::avatar_gun::is_avatar_id(avatar_id) {
        return None;
    }
    let bytes = match backend.filter(|_| scope.signed_in()) {
        Some(backend) => profile_fetch(backend, scope)(url).ok()?,
        None if cfg!(test) => return None,
        None => fetch_image(&public_api().0, url).ok()?,
    };
    let (w, h, rgba) = decode_avatar(&bytes)?;
    let file = avatar_file(avatar_id, url);
    if scope.keeps() && file.parent().is_some_and(|dir| std::fs::create_dir_all(dir).is_ok()) {
        orbiters_core::write_atomic(&file, &bytes).or_log("a file could not be written");
        trim_avatars_now_and_then();
    }
    Some(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba))
}

/// The file a world's picture read at `url` is kept in: by world and by address (another environment's picture, or the
/// same world's new one, is another address, so never the file kept for the other; CORE2-13).
fn remote_file_name(world_id: &str, url: &str, large: bool) -> String {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(url.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("{world_id}-{digest}{}.png", if large { "-large" } else { "" })
}

/// Where a capture's picture on Orbiters is kept once read ([`Picture::CaptureView`]): by environment, capture and the
/// address it was read at (a new picture or revision is another address, so another file).
pub fn capture_view_file(development: bool, id: u64, url: &str, large: bool) -> PathBuf {
    // FNV-1a: the same name in every build.
    let h = url.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    let env = if development { "dev" } else { "prod" };
    cache_dir().join("captures").join(format!("{env}-{id}-{h:016x}{}.img", if large { "-large" } else { "" }))
}

/// A capture's picture on Orbiters as RGBA, at most 560 (or, `large`, 2048) wide: from `file` when kept there and
/// readable, else asked of `api` (with `token`) and then kept in `file`.
pub(crate) fn capture_view(api: &Api, token: Option<&str>, url: &str, large: bool, file: Option<&Path>) -> Option<image::RgbaImage> {
    let kept = file.and_then(|f| std::fs::read(f).ok()).and_then(|b| image::load_from_memory(&b).ok());
    let picture = match kept {
        Some(p) => p,
        None => {
            let bytes = api.capture_picture(token, url, !large).ok()?;
            let picture = image::load_from_memory(&bytes).ok()?;
            if let Some(f) = file {
                if f.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) {
                    orbiters_core::write_atomic(f, &bytes).or_log("a file could not be written");
                }
            }
            picture
        }
    };
    let (w, h) = if large { (2048, 4096) } else { (560, 1120) };
    // Made smaller to fit, never larger.
    Some(if picture.width() > w || picture.height() > h { picture.thumbnail(w, h) } else { picture }.to_rgba8())
}

/// [`shrink::layer`] of a whole picture, one small pixel after another: what the rows' sums are compared with.
///
/// A picture with transparency at most `max_width` wide (a box filter in whole steps, as [`bundle::downscale`]),
/// premultiplied by its alpha: an edge keeps its colour instead of darkening toward the transparent black around it.
#[cfg(test)]
fn downscale_premultiplied(rgba: &[u8], width: u32, height: u32, max_width: u32) -> (u32, u32, Vec<u8>) {
    if width == 0 || height == 0 || (rgba.len() as u64) < u64::from(width) * u64::from(height) * 4 {
        return (0, 0, Vec::new());
    }
    let factor = width.div_ceil(max_width.max(1)).max(1);
    let (tw, th) = ((width / factor).max(1), (height / factor).max(1));
    let n = factor * factor;
    let mut out = vec![0u8; (tw * th * 4) as usize];
    for ty in 0..th {
        for tx in 0..tw {
            let mut acc = [0u32; 4];
            for dy in 0..factor {
                let y = (ty * factor + dy).min(height - 1);
                for dx in 0..factor {
                    let x = (tx * factor + dx).min(width - 1);
                    let i = ((y * width + x) * 4) as usize;
                    let a = u32::from(rgba[i + 3]);
                    for c in 0..3 {
                        acc[c] += u32::from(rgba[i + c]) * a;
                    }
                    acc[3] += a;
                }
            }
            let o = ((ty * tw + tx) * 4) as usize;
            for c in 0..3 {
                out[o + c] = (acc[c] / (255 * n)) as u8;
            }
            out[o + 3] = (acc[3] / n) as u8;
        }
    }
    (tw, th, out)
}

/// Remote thumbnails may be JPEG or WebP as well as PNG.
fn decode_image(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some((image.width(), image.height(), image.into_raw()))
}

/// The largest picture file decoded for a card (VRChat's 8K pictures are far under it).
pub const MAX_PICTURE_FILE: u64 = 256 << 20;
/// The most pixels a picture may have to be decoded (16K × 16K would be 1 GB; 8K is 33 million).
pub const MAX_PIXELS: u64 = 80_000_000;
const MAX_SIDE: u32 = 16_384;

/// A file's bytes when it is at most `max` long (asked before reading it).
pub fn read_bounded(path: &std::path::Path, max: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > max {
        return None;
    }
    let mut out = Vec::new();
    file.take(max + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 <= max).then_some(out)
}

/// Any picture format the app reads (JPEG, WebP, PNG…) as RGBA, its size checked against the bounds before decoding.
pub fn decode_image_bounded(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let image = decode_bounded(bytes)?.to_rgba8();
    Some((image.width(), image.height(), image.into_raw()))
}

/// [`decode_image_bounded`], as the file has its pixels.
fn decode_bounded(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    reader.decode().ok()
}

/// A PNG as RGBA; one whose header says more than [`MAX_PIXELS`] (or a side over 16 384) is not decoded (nothing is
/// allocated for it: review B04).
pub fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (w, h) = (reader.info().width, reader.info().height);
    if w > MAX_SIDE || h > MAX_SIDE || w as u64 * h as u64 > MAX_PIXELS {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let px = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.as_chunks::<2>().0.iter().flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some((info.width, info.height, rgba))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// b1239: an animated picture read through another computer is shown and not written here; read here, it is asked once.
    #[test]
    fn a_worn_picture_read_through_another_computer_is_not_written_here() {
        let url = "https://assets.example/worn/b1239-kept.png";
        let asked = std::cell::Cell::new(0);
        let read = |keeps| {
            worn_file(url, (200, 1 << 20), keeps, |_| {
                asked.set(asked.get() + 1);
                Some(vec![7; 16])
            })
        };
        assert_eq!((read(false), read(false)), (Some(vec![7; 16]), Some(vec![7; 16])));
        assert_eq!(asked.get(), 2, "nothing of it stayed on the disk");
        assert_eq!((read(true), read(true), read(false)), (Some(vec![7; 16]), Some(vec![7; 16]), Some(vec![7; 16])));
        assert_eq!(asked.get(), 3, "kept once read here");
        let _ = std::fs::remove_file(cache_dir().join("worn").join(remote_file_name("worn", url, false)));
    }

    /// b1214: a video written in folders another gallery follows (a test recording into its own folder) is no change of the
    /// folders this one shows: only the set written in counts it, so nothing else reads its list again and draws at rest.
    #[cfg(windows)]
    #[test]
    fn a_change_in_other_followed_folders_is_no_notice_for_these() {
        let root = std::env::temp_dir().join(format!("orbiters-media-sets-{}-{}", std::process::id(), orbiters_core::clock::now_ns()));
        let (shown, other) = (vec![root.join("shown")], vec![root.join("other")]);
        std::fs::create_dir_all(&shown[0]).unwrap();
        std::fs::create_dir_all(&other[0]).unwrap();
        watch_media(shown.clone());
        watch_media(other.clone());
        let (before, other_before) = (media_notices(&shown), media_notices(&other));
        assert!(before.is_some() && other_before.is_some(), "both sets are followed with the system's notices");
        std::fs::write(other[0].join("video.mp4"), b"not a video").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while media_notices(&other) == other_before && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_ne!(media_notices(&other), other_before, "the set written in is told of it");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(media_notices(&shown), before, "the folders shown were not written in");
        assert_eq!(media_notices(&[std::env::temp_dir().join("never-followed")]), None, "a set never asked for gives no notices");
        std::fs::write(shown[0].join("picture.png"), b"not a picture").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while media_notices(&shown) == before && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_ne!(media_notices(&shown), before, "a change in the folders shown is told");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Round 5 (batch 1201 E): an avatar's picture decodes at the size a card shows, quickly (timed: VRChat's thumbnail
    /// and its full picture); the folder of kept pictures stays bounded, the oldest written going first.
    #[test]
    fn avatar_pictures_decode_at_the_shown_size_and_their_folder_is_bounded() {
        let encode = |w: u32, h: u32| {
            let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x % 251) as u8, (y % 241) as u8, ((x ^ y) % 239) as u8, 255]));
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        for (w, h) in [(256, 192), (1200, 900)] {
            let bytes = encode(w, h);
            let began = std::time::Instant::now();
            let (dw, dh, rgba) = decode_avatar(&bytes).unwrap();
            println!("{w}x{h} png ({} KB) decoded to {dw}x{dh} in {:?}", bytes.len() / 1024, began.elapsed());
            assert!(dw <= AVATAR_PICTURE_WIDTH && dw == w.min(AVATAR_PICTURE_WIDTH));
            assert_eq!(dh, h * dw / w);
            assert_eq!(rgba.len(), (dw * dh * 4) as usize);
        }
        let dir = std::env::temp_dir().join(format!("orbiters-tests-avatar-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in 0..12u32 {
            let f = dir.join(format!("avtr_{n:02}.png"));
            std::fs::write(&f, vec![0u8; 100]).unwrap();
            let at = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + u64::from(n));
            std::fs::File::options().write(true).open(&f).unwrap().set_modified(at).unwrap();
        }
        assert_eq!(trim_folder(&dir, 10, 10_000), 2, "past the most files");
        assert!(!dir.join("avtr_00.png").exists() && !dir.join("avtr_01.png").exists() && dir.join("avtr_02.png").exists());
        assert_eq!(trim_folder(&dir, 10, 500), 5, "past the most bytes");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 5);
        assert!(dir.join("avtr_11.png").exists(), "the newest stay");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where a test holds the hash worker ([`hashed_index`]) of one index file: after it saw what to read, and after it
    /// read it; each time until the test met it twice there. Once only.
    static HASH_HOLD: std::sync::Mutex<Option<(PathBuf, Arc<std::sync::Barrier>, u8)>> = std::sync::Mutex::new(None);

    /// The hold is the process's one: the tests that set it take turns.
    fn hold_turn() -> std::sync::MutexGuard<'static, ()> {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn hash_pause(file: &Path) {
        let held = {
            let mut hold = HASH_HOLD.lock().unwrap_or_else(|e| e.into_inner());
            match hold.as_mut() {
                Some((f, barrier, left)) if f.as_path() == file => {
                    *left -= 1;
                    let barrier = barrier.clone();
                    if *left == 0 {
                        *hold = None;
                    }
                    Some(barrier)
                }
                _ => None,
            }
        };
        if let Some(barrier) = held {
            HELD_AT_PAUSE.lock().unwrap_or_else(|e| e.into_inner()).push(super::shot_index_held_here());
            barrier.wait();
            barrier.wait();
        }
    }

    /// Whether the hash worker held the screenshot index at each of its pauses, in order (read by the test holding
    /// the hold's turn).
    static HELD_AT_PAUSE: std::sync::Mutex<Vec<bool>> = std::sync::Mutex::new(Vec::new());

    /// W56-verify B5: picture A asked to be hashed; while the worker waits, A is moved aside and another picture B (of
    /// another length) put at its path, which the folder scan takes in; the worker reads; A is put back and taken in
    /// again; the worker puts in what it read. The digest of B was kept for A for good. Now what is read is of the
    /// file opened, checked against what the index had, and nothing read before a walk replaced a picture is put in:
    /// A's own digest is kept.
    #[test]
    fn a_picture_swapped_while_it_is_hashed_keeps_its_own_digest() {
        let r = std::env::temp_dir().join(format!("orbiters-hash-swap-{}", uuid::Uuid::new_v4()));
        let d = r.join("pics");
        std::fs::create_dir_all(&d).unwrap();
        let png = |n: u8, extra: usize| {
            let mut out = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(2, 2, image::Rgba([n, n, 1, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
            let mut bytes = out.into_inner();
            bytes.extend(vec![1u8; extra]);
            bytes
        };
        let p = d.join("changed.png");
        std::fs::write(&p, png(41, 0)).unwrap();
        let index = r.join("screenshots.json");
        let walk = || {
            let _one = shot_index_lock();
            let mut i = visited::ShotIndex::load(&index);
            i.refresh(std::slice::from_ref(&d));
            i.save(&index).unwrap();
        };
        walk();
        let _turn = hold_turn();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        *HASH_HOLD.lock().unwrap() = Some((index.clone(), barrier.clone(), 2));
        let (i, pp) = (index.clone(), p.clone());
        let worker = std::thread::spawn(move || hashed_index(&i, &[pp]));
        // It saw what to read: A swapped for B, taken in.
        barrier.wait();
        std::fs::rename(&p, r.join("original")).unwrap();
        std::fs::write(&p, png(23, 47)).unwrap();
        walk();
        barrier.wait();
        // It read: A put back, taken in again.
        barrier.wait();
        std::fs::remove_file(&p).unwrap();
        std::fs::rename(r.join("original"), &p).unwrap();
        walk();
        barrier.wait();
        let done = worker.join().unwrap();
        let actual = visited::sha256_file(&p).unwrap();
        assert_eq!(done.hashes_of(&p).0, Some(actual.as_str()), "A's own digest");
        assert_eq!(hashed_index(&index, std::slice::from_ref(&p)).hashes_of(&p).0, Some(actual.as_str()), "and kept");
        let mut reread = visited::ShotIndex::load(&index);
        reread.refresh(std::slice::from_ref(&d));
        assert_eq!(reread.hashes_of(&p).0, Some(actual.as_str()), "after another walk too");
        let _ = std::fs::remove_dir_all(&r);
    }

    /// Review 1124, W56-verify B1, B2, B3, M1 (the folder notices of DPG-23, taken out again): the picture folders are
    /// walked at every look, whatever the folder set was before.
    mod picture_walks {
        use super::*;
        use std::sync::atomic::Ordering;
        use std::{fs, thread, time::Duration};

        fn png(n: u8) -> Vec<u8> {
            let mut out = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(4, 4, image::Rgba([n, n, n, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        }

        fn root() -> PathBuf {
            let p = std::env::temp_dir().join(format!("orbiters-walks-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&p).unwrap();
            p
        }

        /// What one look of the page lists: a walk of `dirs` into the index at `index`, once it ended. (One look at a
        /// time over these tests: a walk asked while another runs is not started.)
        fn look(index: &Path, dirs: &[PathBuf]) -> Vec<PathBuf> {
            look_only(index, dirs);
            // (Off the disk, not what this process keeps of it.)
            let mut listed: Vec<PathBuf> = visited::ShotIndex::load(index).every_shot().into_iter().map(|s| s.path).collect();
            listed.sort();
            listed
        }

        /// The walk of [`look`].
        fn look_only(index: &Path, dirs: &[PathBuf]) {
            static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            // What the walk finds is this test's news, not every page's of the process (`news`).
            super::news::listener();
            let until = std::time::Instant::now() + Duration::from_secs(20);
            let idle = || {
                while SCANNING.load(Ordering::Acquire) {
                    assert!(std::time::Instant::now() < until, "a walk never ended");
                    thread::sleep(Duration::from_millis(2));
                }
            };
            idle();
            // (Another test's page may start one in between: this one is asked until it is taken.)
            while !scan_pictures(index, dirs.to_vec()) {
                idle();
            }
            idle();
        }

        /// The window and the service each keep a list over one index file: what the first to walk found and saved is new to the other, whose own
        /// walk adds nothing.
        #[test]
        fn a_picture_another_process_found_first_is_listed_by_this_one_too() {
            let r = root();
            let (photos, file) = (vec![r.clone()], r.join("screenshots.json"));
            fs::write(r.join("one.png"), png(1)).unwrap();
            let mut here = visited::ShotIndex::load(&file);
            assert!(here.refresh_progress(&photos, |_| {}));
            here.save(&file).unwrap();
            let live = (file.clone(), Arc::new(here));
            assert!(!behind(Some(&live), &file, &Arc::new(visited::ShotIndex::load(&file))), "nothing new: no page looks again");
            // The other process.
            fs::write(r.join("two.png"), png(2)).unwrap();
            let mut other = visited::ShotIndex::load(&file);
            assert!(other.refresh_progress(&photos, |_| {}));
            other.save(&file).unwrap();
            // This one's walk, after it.
            let mut current = visited::ShotIndex::load(&file);
            assert!(!current.refresh_progress(&photos, |_| {}));
            let current = Arc::new(current);
            assert!(behind(Some(&live), &file, &current));
            assert!(!behind(Some(&live), &r.join("another.json"), &current));
            assert!(!behind(None, &file, &current));
            let _ = fs::remove_dir_all(r);
        }

        /// A visit of the page: what it lists, at once and once its walk of the folders ended.
        fn visit(index: &Path, dirs: &[PathBuf]) -> (usize, Vec<PathBuf>) {
            let at_once = shot_index::read(index).every_shot().len();
            (at_once, look(index, dirs))
        }

        /// The index is parsed once by a process, then only when another one wrote it; and what a picture added, written again,
        /// moved or deleted between two visits, or while the page is closed, comes to is listed all the same.
        #[test]
        fn a_visit_parses_the_index_only_when_another_process_wrote_it() {
            let r = root();
            let (pics, index) = (r.join("pics"), r.join("screenshots.json"));
            fs::create_dir(&pics).unwrap();
            let (a, b, c, moved) = (pics.join("a.png"), pics.join("b.png"), pics.join("c.png"), pics.join("moved.png"));
            let dirs = [pics.clone()];
            // An empty library: nothing to parse, nothing listed, no file made.
            assert_eq!(visit(&index, &dirs), (0, vec![]));
            assert!(!index.exists());
            for (p, n) in [(&a, 1), (&b, 2)] {
                fs::write(p, png(n)).unwrap();
            }
            assert_eq!(visit(&index, &dirs).1, [a.clone(), b.clone()]);
            // As after a start: the first visit parses the file, its walk and the visits after it do not.
            shot_index::forget(&index);
            let before = shot_index::parses(&index);
            for _ in 0..4 {
                assert_eq!(visit(&index, &dirs), (2, vec![a.clone(), b.clone()]));
            }
            assert_eq!(shot_index::parses(&index), before + 1, "once for four visits and their walks");
            // Added, moved, deleted, written again: found by the walk, written by it, and not parsed again.
            fs::write(&c, png(3)).unwrap();
            assert_eq!(visit(&index, &dirs), (2, vec![a.clone(), b.clone(), c.clone()]));
            fs::rename(&b, &moved).unwrap();
            fs::remove_file(&a).unwrap();
            assert_eq!(visit(&index, &dirs), (3, vec![c.clone(), moved.clone()]));
            let mut longer = png(4);
            longer.extend([0; 9]);
            let size = longer.len() as u64;
            fs::write(&c, longer).unwrap();
            visit(&index, &dirs);
            assert_eq!(shot_index::read(&index).every_shot().iter().find(|s| s.path == c).unwrap().size, size);
            assert_eq!(shot_index::parses(&index), before + 1);
            // The other process (the service) found one first and wrote it: read again, once.
            fs::write(&a, png(5)).unwrap();
            let mut other = visited::ShotIndex::load(&index);
            assert!(other.refresh(&dirs));
            other.save(&index).unwrap();
            assert_eq!(visit(&index, &dirs), (3, vec![a.clone(), c.clone(), moved.clone()]));
            assert_eq!(visit(&index, &dirs).0, 3);
            assert_eq!(shot_index::parses(&index), before + 2);
            // Damaged from outside: an empty list at once, as ever, and the walk makes it whole again.
            fs::write(&index, b"{\"files\":{\"half").unwrap();
            assert_eq!(visit(&index, &dirs), (0, vec![a.clone(), c.clone(), moved.clone()]));
            assert_eq!(visited::ShotIndex::load(&index).every_shot().len(), 3, "whole on the disk too");
            assert_eq!(visit(&index, &dirs).0, 3);
            // Taken away: the same.
            fs::remove_file(&index).unwrap();
            assert_eq!(visit(&index, &dirs), (0, vec![a, c, moved]));
            assert!(index.exists());
            let _ = fs::remove_dir_all(r);
        }

        /// Two parts of the app at the index at once, a walk that finds pictures and hashes being read: neither loses what the
        /// other put in, in memory or in the file.
        #[test]
        fn a_walk_and_hashes_at_once_lose_nothing_of_each_other() {
            let r = root();
            let (pics, index) = (r.join("pics"), r.join("screenshots.json"));
            fs::create_dir(&pics).unwrap();
            let at = |n: u8| pics.join(format!("{n:03}.png"));
            for n in 0..12 {
                fs::write(at(n), png(n)).unwrap();
            }
            let dirs = [pics.clone()];
            look(&index, &dirs);
            let hashers: Vec<_> = (0..3u8)
                .map(|t| {
                    let (index, mine) = (index.clone(), (0..4).map(|n| at(t * 4 + n)).collect::<Vec<_>>());
                    thread::spawn(move || mine.iter().for_each(|p| drop(hashed_index(&index, std::slice::from_ref(p)))))
                })
                .collect();
            // Only added meanwhile: hashes asked before a picture was replaced or removed are asked again, twice at most.
            for n in 12..20 {
                fs::write(at(n), png(n)).unwrap();
                look(&index, &dirs);
            }
            hashers.into_iter().for_each(|h| h.join().unwrap());
            for (which, i) in [("in memory", shot_index::read(&index)), ("in the file", Arc::new(visited::ShotIndex::load(&index)))] {
                assert_eq!(i.every_shot().len(), 20, "{which}");
                for n in 0..12 {
                    assert_eq!(i.hashes_of(&at(n)).0, Some(visited::sha256_file(&at(n)).unwrap().as_str()), "{which}: {n}");
                }
            }
            let _ = fs::remove_dir_all(r);
        }

        /// 40,000 pictures (their disk unplugged, so that none has to be made here): parsed once for five visits and their
        /// walks, asked for by several at once as the page and its walk do; and one copy in memory, shared.
        #[test]
        fn forty_thousand_pictures_are_parsed_once() {
            let r = root();
            let (away, index) = (r.join("away"), r.join("screenshots.json"));
            let files: serde_json::Map<String, serde_json::Value> = (0..40_000)
                .map(|n| {
                    let path = away.join(format!("2026-{:02}", n % 12 + 1)).join(format!("VRChat_2026-01-01_00-00-00.000_{n:05}x1080.png"));
                    let info = serde_json::json!({ "world_id": null, "world_name": null, "taken": 1_700_000_000 + n, "width": 1920, "height": 1080 });
                    (path.to_string_lossy().into_owned(), serde_json::json!({ "size": 1, "modified": 1, "info": info }))
                })
                .collect();
            fs::write(&index, serde_json::json!({ "files": files }).to_string()).unwrap();
            let dirs = [away];
            for _ in 0..5 {
                let reader = |_| {
                    let index = index.clone();
                    thread::spawn(move || shot_index::read(&index))
                };
                let readers: Vec<_> = (0..3).map(reader).collect();
                look_only(&index, &dirs);
                let mut held: Vec<_> = readers.into_iter().map(|t| t.join().unwrap()).collect();
                held.push(shot_index::read(&index));
                assert!(held.windows(2).all(|w| Arc::ptr_eq(&w[0], &w[1])), "one copy for all");
                assert_eq!(held[0].fingerprints().count(), 40_000, "remembered while their disk is away");
            }
            assert_eq!(shot_index::parses(&index), 1);
            let _ = fs::remove_dir_all(r);
        }

        /// B1: a folder added, then removed in the settings (and the other way round, back to a set used before): the
        /// next look lists what the folders now hold, with nothing changed on disk in between.
        #[test]
        fn a_folder_added_and_removed_is_listed_and_unlisted_at_the_next_look() {
            let r = root();
            let (a, b, index) = (r.join("a"), r.join("b"), r.join("screenshots.json"));
            fs::create_dir(&a).unwrap();
            fs::create_dir(&b).unwrap();
            let photo = b.join("photo.png");
            fs::write(&photo, png(1)).unwrap();
            let (one, both) = (vec![a.clone()], vec![a.clone(), b.clone()]);
            assert!(look(&index, &one).is_empty());
            assert_eq!(look(&index, &both), [photo.clone()], "added: listed");
            assert!(look(&index, &one).is_empty(), "removed: no longer listed");
            assert_eq!(look(&index, &both), [photo.clone()], "added again: listed again");
            assert!(look(&index, &one).is_empty());
            let _ = fs::remove_dir_all(&r);
        }

        /// B2: a picture that could not be opened at a walk (another program held it without sharing) is listed by a
        /// later walk once it can be, though nothing wrote to it.
        #[cfg(windows)]
        #[test]
        fn a_picture_held_by_another_program_is_listed_once_it_is_let_go() {
            use std::os::windows::fs::OpenOptionsExt;
            let r = root();
            let d = r.join("pictures");
            fs::create_dir(&d).unwrap();
            let p = d.join("pic.png");
            fs::write(&p, png(3)).unwrap();
            let index = r.join("screenshots.json");
            let held = fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
            assert!(look(&index, std::slice::from_ref(&d)).is_empty(), "held: cannot be read");
            drop(held);
            assert_eq!(look(&index, std::slice::from_ref(&d)), [p]);
            let _ = fs::remove_dir_all(&r);
        }

        /// B3: a folder that cannot be read (held by another program, as a disk going away) keeps no other folder
        /// from showing what is taken in it.
        #[cfg(windows)]
        #[test]
        fn a_folder_that_cannot_be_read_keeps_no_other_from_being_walked() {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_DELETE: u32 = 4;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            let r = root();
            let (a, b, index) = (r.join("a"), r.join("b"), r.join("screenshots.json"));
            fs::create_dir(&a).unwrap();
            fs::create_dir(&b).unwrap();
            fs::write(a.join("one.png"), png(1)).unwrap();
            fs::write(b.join("two.png"), png(2)).unwrap();
            let dirs = vec![a.clone(), b.clone()];
            assert_eq!(look(&index, &dirs).len(), 2);
            // The second folder held open, sharing only deletion: Windows refuses to list it.
            let held = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_DELETE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(&b).unwrap();
            fs::write(a.join("three.png"), png(3)).unwrap();
            let listed = look(&index, &dirs);
            assert!(listed.contains(&a.join("three.png")), "the readable folder's new picture: {listed:?}");
            drop(held);
            assert_eq!(look(&index, &dirs).len(), 3);
            let _ = fs::remove_dir_all(&r);
        }
    }

    /// Verifier (CORE2-13): a world's picture from one environment (or a new one of the same world) is kept apart from
    /// the other's: another address, another file.
    #[test]
    fn a_worlds_picture_is_kept_by_its_address() {
        let w = "wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd";
        let prod = remote_file_name(w, "https://api.orbiters.cc/files/1.png", false);
        let dev = remote_file_name(w, "http://127.0.0.1:4100/files/1.png", false);
        assert_ne!(prod, dev);
        assert_eq!(prod, remote_file_name(w, "https://api.orbiters.cc/files/1.png", false), "the same address, the same file");
        assert_ne!(prod, remote_file_name(w, "https://api.orbiters.cc/files/1.png", true), "the large one apart");
        assert!(prod.starts_with(w) && prod.ends_with(".png"));
    }

    /// What the scan does for the pages when it found pictures, the index left as it is (the pages' tests).
    pub(crate) fn publish_for_test() {
        pictures_changed();
    }

    fn shot(path: &str, world: Option<&str>, taken: u64) -> Shot {
        let info = visited::ShotInfo {
            instance: None,
            world_id: world.map(str::to_owned),
            world_name: world.map(|w| format!("{w} name")),
            taken,
            width: 1920,
            height: 1080,
        };
        Shot { path: PathBuf::from(path), size: 100, info, sha256: None, clean_sha256: None }
    }

    fn names(grouped: &[(Shot, Vec<Layer>)]) -> Vec<(String, Vec<String>)> {
        grouped
            .iter()
            .map(|(s, l)| (s.path.file_name().unwrap().to_string_lossy().into_owned(), l.iter().map(|l| l.name.clone()).collect()))
            .collect()
    }

    /// The folder scan ran once at a time behind a flag that only the end of the scan cleared: a scan that panicked left
    /// it set, and none ran again until the app restarted.
    #[test]
    fn a_scan_that_panics_does_not_stop_the_next_one() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        static RUNNING: AtomicBool = AtomicBool::new(false);
        static DONE: AtomicU32 = AtomicU32::new(0);
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while !done() {
                assert!(std::time::Instant::now() < until, "{what}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        // While one runs, another is not started.
        let (go, held) = mpsc::channel::<()>();
        assert!(one_at_a_time(&RUNNING, "test-scan", move || {
            let _ = held.recv();
        }));
        assert!(!one_at_a_time(&RUNNING, "test-scan", || unreachable!("one at a time")));
        go.send(()).unwrap();
        wait("the first to end", &|| !RUNNING.load(Ordering::Acquire));
        // One that panics clears the flag as it unwinds.
        assert!(one_at_a_time(&RUNNING, "test-scan", || panic!("a walk that fails (expected in this test)")));
        wait("the flag after a panic", &|| !RUNNING.load(Ordering::Acquire));
        assert!(one_at_a_time(&RUNNING, "test-scan", || {
            DONE.fetch_add(1, Ordering::SeqCst);
        }));
        wait("the next scan", &|| DONE.load(Ordering::SeqCst) == 1);
    }

    /// Set ORBITERS_PICTURE_BENCH to a disposable folder containing representative PNGs.
    #[test]
    #[ignore]
    fn picture_folder_benchmark() {
        let root = PathBuf::from(std::env::var("ORBITERS_PICTURE_BENCH").expect("benchmark folder"));
        let mut index = visited::ShotIndex::default();
        let start = std::time::Instant::now();
        index.refresh(&[root.clone()]);
        println!("listing: {:?}, {} pictures", start.elapsed(), index.every_shot().len());
        let saved = root.join("benchmark-index.json");
        index.save(&saved).unwrap();
        let start = std::time::Instant::now();
        let index = shot_index::read(&saved);
        picture_cache::set_index(&index);
        println!("cached listing: {:?}", start.elapsed());
        let pictures: Vec<_> = index.every_shot().into_iter().take(8)
            .map(|s| Picture::Shot { path: s.path, size: s.size, width: 560 }).collect();
        for pass in 0..2 {
            let start = std::time::Instant::now();
            for p in &pictures { assert!(decode_local(p).is_some()); }
            println!("thumbnails pass {pass}: {:?} for {}", start.elapsed(), pictures.len());
        }
    }

    #[test]
    fn vrchat_names_say_their_picture_and_layer() {
        let base = "VRChat_2026-10-29_21-04-11.532_3840x2160";
        assert_eq!(shot_name(&format!("{base}.png")), Some((base, None)));
        assert_eq!(shot_name(&format!("{base}_Player.png")), Some((base, Some("Player"))));
        assert_eq!(shot_name(&format!("{base}_Environment.PNG")), Some((base, Some("Environment"))));
        assert_eq!(shot_name(&format!("{base}_UI.png")), Some((base, Some("UI"))));
        // VRCX's copy with the world in its name is the picture; a layer it renamed so too is still the layer.
        assert_eq!(shot_name(&format!("{base}_wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd.png")), Some((base, None)));
        assert_eq!(shot_name(&format!("{base}_Player_wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd.png")), Some((base, Some("Player"))));
        // Not layers: a numbered copy, VRChat's old names (size first), other files, a broken time.
        assert_eq!(shot_name(&format!("{base}_2.png")), None);
        assert_eq!(shot_name("VRChat_1920x1080_2021-04-10_03-32-22.312.png"), None);
        assert_eq!(shot_name("holiday.png"), None);
        assert_eq!(shot_name("VRChat_2026-10-29_21-04-1x.532_3840x2160_Player.png"), None);
        assert_eq!(shot_name(&format!("{base}.jpg")), None);
    }

    #[test]
    fn a_multi_layer_picture_is_one_shot_with_its_layers_back_to_front() {
        let dir = "C:/Pictures/VRChat/2026-10/";
        let base = "VRChat_2026-10-29_21-04-11.532_1920x1080";
        // Newest first, as the index lists them: the layers in any order, their world on the picture only.
        let shots = vec![
            shot(&format!("{dir}{base}_UI.png"), None, 100),
            shot(&format!("{dir}{base}.png"), Some("wrld_a"), 100),
            shot(&format!("{dir}{base}_Player.png"), None, 100),
            shot(&format!("{dir}{base}_Environment.png"), None, 100),
            shot(&format!("{dir}VRChat_2026-10-29_21-00-00.001_1920x1080.png"), Some("wrld_a"), 90),
        ];
        let grouped = group_layers(shots);
        assert_eq!(
            names(&grouped),
            vec![
                (format!("{base}.png"), vec!["Environment".to_string(), "Player".into(), "UI".into()]),
                ("VRChat_2026-10-29_21-00-00.001_1920x1080.png".into(), vec![]),
            ]
        );
        let (face, layers) = &grouped[0];
        assert_eq!(face.info.world_id.as_deref(), Some("wrld_a"));
        assert!(!layers[0].transparent() && layers[1].transparent() && layers[2].transparent());
        assert_eq!((layers[1].width, layers[1].height), (1920, 1080));
    }

    #[test]
    fn partial_sets_keep_what_is_there() {
        let base = "C:/P/VRChat_2026-10-29_21-04-11.532_1920x1080";
        // The picture and its Player layer only.
        let grouped = group_layers(vec![shot(&format!("{base}.png"), Some("wrld_a"), 5), shot(&format!("{base}_Player.png"), Some("wrld_a"), 5)]);
        assert_eq!(names(&grouped), vec![("VRChat_2026-10-29_21-04-11.532_1920x1080.png".to_string(), vec!["Player".to_string()])]);
        // The picture deleted: the world layer is the shot, both layers listed, the world taken from the one that has it.
        let grouped = group_layers(vec![shot(&format!("{base}_Player.png"), Some("wrld_b"), 5), shot(&format!("{base}_Environment.png"), None, 5)]);
        assert_eq!(names(&grouped), vec![("VRChat_2026-10-29_21-04-11.532_1920x1080_Environment.png".to_string(), vec!["Environment".to_string(), "Player".into()])]);
        assert_eq!(grouped[0].0.info.world_id.as_deref(), Some("wrld_b"));
    }

    #[test]
    fn a_lone_layer_is_a_shot_of_its_own_and_still_a_layer() {
        let path = "C:/P/VRChat_2026-10-29_21-04-11.532_1920x1080_Player.png";
        let grouped = group_layers(vec![shot(path, Some("wrld_a"), 5)]);
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].0.path, PathBuf::from(path));
        assert_eq!(grouped[0].1.iter().map(|l| l.path.clone()).collect::<Vec<_>>(), vec![PathBuf::from(path)]);
    }

    #[test]
    fn the_same_time_and_size_groups_across_archive_folders() {
        let shots = vec![
            // Another millisecond, another picture.
            shot("C:/P/VRChat_2026-10-29_21-04-11.533_1920x1080.png", Some("wrld_a"), 5),
            shot("C:/P/VRChat_2026-10-29_21-04-11.532_1920x1080.png", Some("wrld_a"), 5),
            shot("C:/P/VRChat_2026-10-29_21-04-11.532_1920x1080_Player.png", None, 5),
            // Layers moved to another archive folder still belong to the picture.
            shot("C:/Q/VRChat_2026-10-29_21-04-11.532_1920x1080_UI.png", None, 5),
            // Another size is another shot.
            shot("C:/P/VRChat_2026-10-29_21-04-11.532_3840x2160_UI.png", None, 5),
            // VRCX's renamed copy beside VRChat's own: two pictures, the layers go to the first.
            shot("C:/P/VRChat_2026-10-29_21-04-11.532_1920x1080_wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd.png", Some("wrld_a"), 5),
            shot("C:/R/holiday.png", None, 5),
        ];
        let grouped = group_layers(shots);
        assert_eq!(
            names(&grouped),
            vec![
                ("VRChat_2026-10-29_21-04-11.533_1920x1080.png".to_string(), vec![]),
                ("VRChat_2026-10-29_21-04-11.532_1920x1080.png".into(), vec!["Player".into(), "UI".into()]),
                ("VRChat_2026-10-29_21-04-11.532_3840x2160_UI.png".into(), vec!["UI".into()]),
                ("VRChat_2026-10-29_21-04-11.532_1920x1080_wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd.png".into(), vec![]),
                ("holiday.png".into(), vec![]),
            ]
        );
    }

    #[test]
    fn a_layer_keeps_its_transparency_when_shrunk() {
        // Half transparent red beside clear black: shrunk premultiplied, the red stays red (not darkened by the black).
        let rgba = [255, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 255, 0, 0, 0, 0];
        let (w, h, out) = downscale_premultiplied(&rgba, 2, 2, 1);
        assert_eq!((w, h), (1, 1));
        assert_eq!(out, [127, 0, 0, 127]);
        let image = ColorImage::from_rgba_premultiplied([1, 1], &out);
        assert_eq!(image.pixels[0].to_srgba_unmultiplied()[0], 255);
    }

    #[test]
    fn session_sizes_are_kept_until_the_session_changes() {
        let root = std::env::temp_dir().join(format!("orbiters-window-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let m = orbiters_contracts::manifest::SessionManifest::new("id-1".into(), orbiters_core::now_utc_iso(), "0.1.0");
        let (dir, _) = bundle::BundleWriter::create(&root, "World: test", m).unwrap().finish().unwrap();
        let first = sessions(&root);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].size_bytes, bundle::folder_size(&dir));
        assert_eq!(sessions(&root)[0].size_bytes, first[0].size_bytes);
        // A file added to the session: its folder changed, its size is walked again (past the file system clock's
        // tick, about 16 ms on Windows, so that the change has a time of its own).
        std::thread::sleep(Duration::from_millis(40));
        std::fs::write(dir.join("extra.bin"), vec![0u8; 1000]).unwrap();
        assert_eq!(sessions(&root)[0].size_bytes, first[0].size_bytes + 1000);
        // Gone from the folder, gone from the list.
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(sessions(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Night PAGES-UI-4: a picture that could not be read is read again when asked after its wait (doubling), not
    /// before, without showing as loading; one nobody asks for any more is forgotten.
    #[test]
    fn a_picture_that_failed_is_read_again_after_a_wait() {
        let ctx = egui::Context::default();
        let textures = crate::overlay::PaintTextures::of(&ctx);
        let mut pictures = Pictures::new(&ctx);
        let picture = Picture::Session(PathBuf::from("Z:/orbiters-test/no-such-session-retry"));
        let slot = |p: &Pictures| match p.slots.get(&picture).map(|k| &k.slot) {
            Some(Slot::Missing { tries, .. }) => format!("missing {tries}"),
            Some(Slot::Loading { tries }) => format!("loading {tries}"),
            Some(Slot::Ready(_)) => "ready".into(),
            None => "none".into(),
        };
        let settle = |p: &mut Pictures, now: f64, want: &str| {
            let until = std::time::Instant::now() + Duration::from_secs(10);
            loop {
                p.get_at(&textures, now, &picture);
                if slot(p) == want {
                    return;
                }
                assert!(std::time::Instant::now() < until, "{want}: {}", slot(p));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        settle(&mut pictures, 0.0, "missing 1");
        pictures.get_at(&textures, 20.0, &picture);
        assert_eq!(slot(&pictures), "missing 1", "not before its wait (30 s for a file here)");
        pictures.get_at(&textures, 30.5, &picture);
        assert_eq!(slot(&pictures), "loading 1", "read again once asked after it");
        assert!(!pictures.loading(), "a retry does not show as loading");
        settle(&mut pictures, 30.5, "missing 2");
        pictures.get_at(&textures, 80.0, &picture);
        assert_eq!(slot(&pictures), "missing 2", "the wait doubled");
        pictures.get_at(&textures, 91.0, &picture);
        assert_eq!(slot(&pictures), "loading 2");
        settle(&mut pictures, 91.0, "missing 3");
        // Nobody asks for it any more (a frame passed without it): forgotten at a later trim.
        pictures.get_at(&textures, 199.0, &Picture::Session(PathBuf::from("Z:/orbiters-test/another")));
        pictures.get_at(&textures, 200.0, &Picture::Session(PathBuf::from("Z:/orbiters-test/another")));
        assert_eq!(slot(&pictures), "none");
    }

    /// Night PAGES-UI-5: a big window shows more than [`KEEP_BYTES`] of thumbnails; it stands still five seconds (no frame), and
    /// the next frame's first ask trimmed the others it was about to ask for (all "older than a second"): they flashed their
    /// shimmer and were decoded again. What the frame before asked for stays; what no frame asks for any more still goes.
    #[test]
    fn a_trim_after_the_window_stood_still_keeps_the_pictures_on_screen() {
        let ctx = egui::Context::default();
        let textures = crate::overlay::PaintTextures::of(&ctx);
        let mut pictures = Pictures::new(&ctx);
        // 80 thumbnails of 560 x 315 (0.7 MB each): 56 MB, over the 48 MB kept.
        let shown: Vec<Picture> = (0..80).map(|i| Picture::Session(PathBuf::from(format!("Z:/orbiters-test/shown-{i}")))).collect();
        for (i, p) in shown.iter().enumerate() {
            let texture = textures.load_texture(format!("test-{i}"), egui::ColorImage::filled([560, 315], egui::Color32::GRAY), TextureOptions::LINEAR);
            pictures.slots.insert(p.clone(), Kept { slot: Slot::Ready(texture), used: 0.0, interim: None });
        }
        let frame = |pictures: &mut Pictures, now: f64, which: &[Picture]| which.iter().filter(|p| pictures.get_at(&textures, now, p).is_some()).count();
        assert_eq!(frame(&mut pictures, 10.0, &shown), 80);
        assert_eq!(frame(&mut pictures, 15.0, &shown), 80, "every picture on screen is still there after the pause");
        // Scrolled away from the first 60: they go, down to the budget, at the next trims.
        let rest = &shown[60..];
        frame(&mut pictures, 20.0, rest);
        frame(&mut pictures, 25.0, rest);
        let total: usize = pictures.slots.values().map(|k| if let Slot::Ready(t) = &k.slot { t.byte_size() } else { 0 }).sum();
        assert!(total <= KEEP_BYTES, "{total} bytes kept");
        assert_eq!(frame(&mut pictures, 25.0, rest), 20);
    }

    /// Every picture window started three loader threads that its first frame threw away (the window makes its set
    /// again once it knows whose pictures it shows). A set starts its loaders at the first picture asked for.
    #[test]
    fn pictures_start_their_loaders_at_the_first_picture_asked_for() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(&ctx);
        assert!(!pictures.started(), "made, nothing asked: no thread");
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            // A session folder that is not there: decoded to nothing, on a loader.
            assert!(pictures.get(ui.ctx(), &Picture::Session(PathBuf::from("Z:/orbiters-test/no-such-session"))).is_none());
        });
        out.textures_delta.clear();
        assert!(pictures.started());
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while pictures.loading() {
            assert!(std::time::Instant::now() < until, "the loader answers");
            std::thread::sleep(Duration::from_millis(5));
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                pictures.get(ui.ctx(), &Picture::Session(PathBuf::from("Z:/orbiters-test/no-such-session")));
            });
            out.textures_delta.clear();
        }
    }

    /// DPG-27: hashing a world's pictures (24 of 4 MB each) held the screenshot index's lock over every byte read: the
    /// folder scan, Visited worlds and Photos & captures, which take the same lock, waited until the last one was read.
    /// Now the lock is let go while the files are read, and each hash still lands in the index and its file.
    #[test]
    fn hashing_a_world_s_pictures_lets_the_index_go_while_it_reads() {
        let dir = std::env::temp_dir().join(format!("orbiters-hash-lock-{}", uuid::Uuid::new_v4()));
        let pictures = dir.join("pictures");
        std::fs::create_dir_all(&pictures).unwrap();
        let paths: Vec<PathBuf> = (0..3).map(|i| pictures.join(format!("VRChat_2026-11-26_10-00-{i:02}.000_2x2.png"))).collect();
        for (n, p) in (1u8..).zip(&paths) {
            image::RgbaImage::from_pixel(2, 2, image::Rgba([n, n, 1, 255])).save(p).unwrap();
        }
        let file = dir.join("screenshots.json");
        let mut index = visited::ShotIndex::default();
        assert!(index.refresh(std::slice::from_ref(&pictures)));
        index.save(&file).unwrap();
        // Where the worker reads (after it saw what to read, and after it read it), nothing holds the index: looked at there,
        // not judged by how long another job waited (batch 1214: a wait of 146 ms of a loaded computer's scheduling, beside
        // 304 ms of reading, failed a ratio of the two).
        let _turn = hold_turn();
        HELD_AT_PAUSE.lock().unwrap().clear();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        *HASH_HOLD.lock().unwrap() = Some((file.clone(), barrier.clone(), 2));
        let (f, p) = (file.clone(), paths.clone());
        let hasher = std::thread::spawn(move || hashed_index(&f, &p));
        for (i, at) in ["before it reads", "after it read"].into_iter().enumerate() {
            barrier.wait();
            // Asked of the worker's own thread at its pause: parallel tests of this process hold the index too, so
            // "can the lock be taken now" would be theirs as well (batch 1214 y2).
            let held = HELD_AT_PAUSE.lock().unwrap().get(i).copied();
            assert_eq!(held, Some(false), "the worker holds the index {at}");
            barrier.wait();
        }
        let index = hasher.join().unwrap();
        let saved = visited::ShotIndex::load(&file);
        for p in &paths {
            assert!(index.hashes_of(p).0.is_some() && index.hashes_of(p).1.is_some(), "both hashes of {}", p.display());
            assert_eq!(saved.hashes_of(p), index.hashes_of(p), "and saved");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
