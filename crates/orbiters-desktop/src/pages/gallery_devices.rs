//! Photos & captures: media from the member's other devices, in the one timeline with
//! this computer's. Each tile says quietly where it lives when it is not here ("On Laptop", "On Laptop — offline", "Direct
//! connection not possible right now"); opening a video fetches it into the app cache
//! (progress on the tile, Stop in its menu) and opens it once here; "Keep on this device" keeps the copy. A copy here is
//! an ordinary picture of this computer for everything else (Share, Edit, Copy: what needs the bytes has them).
//!
//! The list is a file the service writes (`PicturesView::tiles_file`, sealed under the run's key the view gives), read and
//! made into entries on a worker when its revision moves, with which thumbnails are here: nothing of it is read or built
//! while painting, a tile is found by its key in a map (review S03), and a new list never moves what the person looks at
//! (the gallery's anchor keeps the place). The list belongs to the account's actor that made it (its generation and file):
//! another one, or none, clears it at once, and a read asked for an earlier one is dropped when it lands (review B07).
//! Entries are keyed `device:<picture id>` with `:3d` for captures and `:video` for videos.

use super::super::{Cx, Job};
use crate::controller::shares::{Entry, Local};
use crate::devices::{Action, Command, FetchFail, PictureAction, PicturesView, Reach};
use crate::device_pictures::TileOut;
use egui::{pos2, vec2, Align2, Color32, Rect};
use crate::transfer_view::{self, Doing};
use orbiters_core::transfer::Reading;
use orbiters_i18n::tr;
use orbiters_pictures::{hex, Kind};
use orbiters_ui::theme::{weight, Txt};
use orbiters_ui::{icons, theme, widgets};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const KEY: &str = "device:";

pub fn owns(key: &str) -> bool {
    key.starts_with(KEY)
}

/// All device media keys start with the hexadecimal ID, before any kind suffix.
fn id_of(key: &str) -> Option<&str> {
    key.strip_prefix(KEY).map(|rest| rest.split(':').next().unwrap_or(rest))
}

/// What a tile of another device says on it, and its progress while it is fetched.
#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    /// On the picture's corner: where it lives, or why it cannot come, or a downloaded video’s destination.
    pub badge: Option<String>,
    /// The grid card's line under the picture.
    pub line: String,
    pub glyph: &'static str,
    pub color: Color32,
    pub progress: Option<Reading>,
    pub duration_s: u32,
    /// It is coming, or waits to go on: Stop stands on the picture ([`stop_button`]).
    pub stops: bool,
}

/// What a list was made from: the actor's generation, the file, its revision and its thumbnails' revision; and, with a 3D
/// capture here among them, the library's version (its splats edited, its 3D view made again).
type From = (u64, String, u64, u64, u64);

/// A list made on the worker: the tiles by key, the entries, and what it was made from.
struct Loaded {
    from: From,
    remote: usize,
    captures: bool,
    tiles: HashMap<String, TileOut>,
    entries: Vec<Entry>,
}

#[derive(Default)]
pub struct State {
    /// What the entries shown were made from.
    loaded: Option<From>,
    /// What the read under way was asked for.
    asked: Option<From>,
    job: Job<Loaded>,
    tiles: HashMap<String, TileOut>,
    entries: Vec<Entry>,
    remote: usize,
    /// A 3D capture is here among them: the list follows the library too.
    captures: bool,
    /// Keys drawn this frame, and what was last said seen (asked again every second while it changes).
    visible: Vec<String>,
    said: (f64, Vec<String>),
    /// A tile opened (or shared: `true`) before it was here: its window opens once it is.
    open_when_here: Option<(String, bool)>,
    /// How far each of those coming is, looked at once a frame, by its id.
    readings: HashMap<String, Reading>,
    /// Screenshots: a made-up list and view, instead of the service's.
    fixture: Option<(Vec<TileOut>, PicturesView, HashSet<String>)>,
}

fn view<'a>(state: &'a State, cx: &'a Cx) -> Option<&'a PicturesView> {
    match &state.fixture {
        Some((_, v, _)) => Some(v),
        None => cx.snap.devices.pictures.as_ref(),
    }
}

/// A tile as the gallery's entry: a copy here is a picture (or capture) of this computer; else its thumbnail once here.
fn entry_of(t: &TileOut, thumbs_dir: &Path, thumbs: &HashSet<String>) -> Entry {
    let id = hex(&t.entry.id);
    let local = t.here.as_ref().map(|p| match t.entry.kind {
        Kind::Picture => Local::Picture(p.clone()),
        Kind::Capture => Local::Session(p.clone()),
        Kind::Video => Local::Video { path: p.clone(), duration_s: t.entry.duration_s.into(), notes: String::new(), favorite: false },
    });
    let picture = match (&t.here, t.entry.kind) {
        (Some(p), Kind::Picture) => Some(crate::worlds::Picture::Shot { path: p.clone(), size: t.entry.bytes, width: crate::worlds::THUMB_WIDTH }),
        (Some(p), Kind::Capture) => Some(crate::worlds::Picture::Session(p.clone())),
        (_, _) if thumbs.contains(&id) => Some(crate::worlds::Picture::Shot { path: crate::device_pictures::thumb_path(thumbs_dir, &t.entry.id), size: 0, width: crate::worlds::THUMB_WIDTH }),
        _ => None,
    };
    // No world's name travels: the words for it are this device's, in its own language.
    let world_name = match t.entry.world_name.is_empty() {
        true if t.entry.world_id.is_empty() => tr("Pictures without a world").into(),
        true => tr("Unnamed world").into(),
        false => t.entry.world_name.clone(),
    };
    let mut entry = Entry {
        key: key_of(t),
        world_id: t.entry.world_id.clone(),
        world_name,
        taken: t.entry.taken,
        instance: t.entry.instance.clone(),
        source_key: None,
        people: t.entry.people.clone(),
        local,
        remote: None,
        content: Default::default(),
        ready: true,
        no_keyframes: false,
        picture_mode: None,
        no_depth: false,
        trimmed: false,
        result: None,
        improved: false,
        picture,
        size: t.entry.dims,
        layers: Vec::new(),
        edits: None,
        uploaded_edits: None,
    };
    // A capture here is one of this computer's to its card and its window: the live 3D thumbnail, its result, its edits.
    if let (Some(dir), Kind::Capture) = (&t.here, t.entry.kind) {
        match crate::controller::shares::session_files(dir) {
            Some(session) => entry.set_session(session),
            None => entry.ready = false,
        }
    }
    entry
}

fn key_of(t: &TileOut) -> String {
    let id = hex(&t.entry.id);
    if t.entry.kind == Kind::Capture {
        format!("{KEY}{id}:3d")
    } else if t.entry.kind == Kind::Video {
        format!("{KEY}{id}:video")
    } else {
        format!("{KEY}{id}")
    }
}

/// The list read, its thumbnails looked for and its entries made: all of it on a worker.
/// `library`: the library's version when it was asked for.
fn read(mut from: From, library: u64, key: String, thumbs_dir: PathBuf) -> Loaded {
    let tiles = crate::device_pictures::read_tiles(Path::new(&from.1), &key);
    from.4 = library;
    let mut made = make(from, tiles, &thumbs_dir, None);
    if !made.captures {
        made.from.4 = 0;
    }
    made
}

fn make(from: From, tiles: Vec<TileOut>, thumbs_dir: &Path, thumbs: Option<&HashSet<String>>) -> Loaded {
    let have = |id: &str| thumbs.map_or_else(|| thumbs_dir.join(id).is_file(), |t| t.contains(id));
    let thumbs: HashSet<String> = tiles.iter().map(|t| hex(&t.entry.id)).filter(|id| have(id)).collect();
    let entries = tiles.iter().map(|t| entry_of(t, thumbs_dir, &thumbs)).collect();
    let remote = tiles.iter().filter(|t| !t.holders.is_empty()).count();
    let captures = tiles.iter().any(|t| t.here.is_some() && t.entry.kind == Kind::Capture);
    Loaded { from, remote, captures, tiles: tiles.into_iter().map(|t| (key_of(&t), t)).collect(), entries }
}

impl State {
    /// Follows the service's list: read again (on a worker) when its revision or its thumbnails' moved. Whether what shows
    /// changed. Off (the switch, another account, removed): nothing shows.
    pub fn poll(&mut self, ctx: &egui::Context, cx: &Cx) -> bool {
        self.readings = view(self, cx).map_or_else(HashMap::new, |v| {
            let coming = v.fetching.iter().filter(|f| f.failed.is_none());
            coming.map(|f| (f.id.clone(), transfer_view::follow(ctx, egui::Id::unique(("device-fetch", &f.id)), f.done, f.total))).collect()
        });
        if let Some((tiles, view, thumbs)) = self.fixture.clone() {
            if self.loaded.is_none() {
                let from = (0, view.tiles_file.clone(), view.revision, view.thumbs_revision, 0);
                let made = make(from.clone(), tiles, Path::new(&view.thumbs_dir), Some(&thumbs));
                self.loaded = Some(from);
                self.entries = made.entries;
                self.remote = made.remote;
                self.captures = made.captures;
                self.tiles = made.tiles;
                return true;
            }
            return false;
        }
        let Some(view) = cx.snap.devices.pictures.as_ref() else {
            let had = !self.entries.is_empty() || self.loaded.is_some();
            self.clear();
            return had;
        };
        let library = cx.ctl.library_version();
        let want: From = (cx.snap.devices.generation, view.tiles_file.clone(), view.revision, view.thumbs_revision, if self.captures { library } else { 0 });
        // Another actor (another account, a restart) or another file: what showed goes now, not when the new list lands.
        let mut changed = false;
        if self.loaded.as_ref().is_some_and(|l| (l.0, &l.1) != (want.0, &want.1)) {
            self.clear();
            changed = true;
        }
        if view.revision > 0 && self.loaded.as_ref() != Some(&want) && self.asked.as_ref() != Some(&want) && !self.job.running() {
            self.asked = Some(want.clone());
            let (key, thumbs) = (view.tiles_key.clone(), PathBuf::from(&view.thumbs_dir));
            let from = want.clone();
            self.job = Job::spawn(ctx, move || read(from, library, key, thumbs));
        }
        if let Some(made) = self.job.take() {
            self.asked = None;
            // Made for another actor or file than the one current now: dropped.
            if (made.from.0, &made.from.1) == (want.0, &want.1) {
                self.loaded = Some(made.from);
                self.entries = made.entries;
                self.remote = made.remote;
                self.captures = made.captures;
                self.tiles = made.tiles;
                return true;
            }
        }
        changed
    }

    /// Nothing of the other devices shows any more (another account: at once, review B07).
    pub fn clear(&mut self) {
        let fixture = self.fixture.take();
        *self = State::default();
        self.fixture = fixture;
    }

    /// The tiles that match the search (the world, or who was there).
    pub fn entries(&self, find: &orbiters_core::search::Query) -> Vec<Entry> {
        self.entries.iter().filter(|e| find.matches(&e.world_name) || e.people.iter().any(|p| find.matches(p))).cloned().collect()
    }

    /// What the member shared from another device is one item, not two: the entry Orbiters gives of it (`entries`, before
    /// the other devices' are added) becomes that device's, with what Orbiters says of it. A 3D capture is known by its
    /// folder's name, its source key there. A picture's source key is a hash the other device does not give, so it is known
    /// by its world, its second and its size, and only when nothing else could be meant. Gives the keys joined.
    pub(super) fn join(&self, entries: &mut [Entry]) -> HashSet<String> {
        use orbiters_core::shares::Kind as Shared;
        let mut joined = HashSet::new();
        let shared = |e: &Entry| e.local.is_none() && e.remote.as_ref().is_some_and(|i| i.mine);
        if self.entries.is_empty() || !entries.iter().any(shared) {
            return joined;
        }
        let mut captures: HashMap<&str, Vec<&Entry>> = HashMap::new();
        let mut pictures: HashMap<(&str, u64), Vec<&Entry>> = HashMap::new();
        for e in &self.entries {
            match self.tile(&e.key).map(|t| &t.entry) {
                Some(t) if t.kind == Kind::Capture => captures.entry(&t.name).or_default().push(e),
                Some(t) if t.kind == Kind::Picture && !t.world_id.is_empty() => pictures.entry((&t.world_id, t.taken)).or_default().push(e),
                _ => {}
            }
        }
        // Two pictures shared of the same world and second: neither can be told from the other.
        let mut seconds: HashMap<(String, u64), usize> = HashMap::new();
        for e in entries.iter().filter(|e| shared(e) && e.is_picture()) {
            *seconds.entry((e.world_id.clone(), e.taken)).or_default() += 1;
        }
        for e in entries.iter_mut().filter(|e| shared(e)) {
            let Some(item) = e.remote.clone() else { continue };
            let found = match item.kind {
                Shared::Capture => {
                    let Some(name) = item.source_key.as_deref().filter(|k| !k.is_empty()) else { continue };
                    let same = captures.get(name).into_iter().flatten().filter(|d| d.world_id.is_empty() || d.world_id == e.world_id);
                    // The copy here first, when two devices have it.
                    same.min_by_key(|d| d.local.is_none())
                }
                Shared::Picture => {
                    if item.taken_at.is_none() || seconds.get(&(e.world_id.clone(), e.taken)) != Some(&1) {
                        continue;
                    }
                    match pictures.get(&(e.world_id.as_str(), e.taken)).map(Vec::as_slice) {
                        Some([d]) if d.size.is_none() || e.size.is_none() || d.size == e.size => Some(d),
                        _ => None,
                    }
                }
            };
            let Some(&found) = found.filter(|d| !joined.contains(&d.key)) else { continue };
            joined.insert(found.key.clone());
            let one = Entry {
                world_id: e.world_id.clone(),
                world_name: e.world_name.clone(),
                instance: found.instance.clone().or_else(|| e.instance.clone()),
                source_key: item.source_key.clone(),
                content: e.content.clone(),
                picture: found.picture.clone().or_else(|| e.picture.clone()),
                size: found.size.or(e.size),
                // Which edits were shared is known to the device that shared it: nothing here says they differ.
                uploaded_edits: found.edits.clone().and_then(Result::ok),
                remote: Some(item),
                ..found.clone()
            };
            *e = one;
        }
        joined
    }

    fn tile(&self, key: &str) -> Option<&TileOut> {
        self.tiles.get(key)
    }

    pub(super) fn remote_count(&self) -> usize {
        self.remote
    }

    pub(super) fn video_name(&self, key: &str) -> Option<&str> {
        let t = self.tile(key)?;
        (t.entry.kind == Kind::Video).then_some(t.entry.name.as_str())
    }

    fn holder(&self, cx: &Cx, key: &str) -> Option<String> {
        let t = self.tile(key)?;
        let v = view(self, cx)?;
        let mut devices = t.holders.iter().filter_map(|h| v.devices.iter().find(|d| d.key == hex(h)));
        let best = devices.clone().find(|d| d.reach == Reach::Direct).or_else(|| devices.next())?;
        Some(best.name.clone())
    }

    pub(super) fn location(&self, cx: &Cx, key: &str) -> Option<String> {
        self.holder(cx, key).map(|name| tr!("On {device}", device = name))
    }

    /// Whether the copy here of this tile was kept ("Keep on this device"); `None` for what is not another device's.
    pub fn kept(&self, key: &str) -> Option<bool> {
        self.tile(key).map(|t| t.kept)
    }

    /// Whether it is being fetched now.
    pub fn fetching(&self, cx: &Cx, key: &str) -> bool {
        let id = id_of(key).unwrap_or_default();
        view(self, cx).is_some_and(|v| v.fetching.iter().any(|f| f.id == id && matches!(f.failed, None | Some(FetchFail::Offline | FetchFail::NotDirect))))
    }

    /// How the best of its holders is reached now.
    pub fn reach(&self, cx: &Cx, key: &str) -> Option<Reach> {
        let t = self.tile(key)?;
        let v = view(self, cx)?;
        let reaches: Vec<Reach> = t.holders.iter().filter_map(|h| v.devices.iter().find(|d| d.key == hex(h))).map(|d| d.reach).collect();
        Some(if reaches.contains(&Reach::Direct) {
            Reach::Direct
        } else if reaches.contains(&Reach::NotDirect) {
            Reach::NotDirect
        } else {
            Reach::Offline
        })
    }

    /// What its tile says (see [`Caption`]).
    pub fn caption(&self, cx: &Cx, key: &str) -> Option<Caption> {
        let t = self.tile(key)?;
        let v = view(self, cx)?;
        let id = hex(&t.entry.id);
        // The holder to name: one reached directly if any, else the first.
        let devices: Vec<_> = t.holders.iter().filter_map(|h| v.devices.iter().find(|d| d.key == hex(h))).collect();
        let best = devices.iter().find(|d| d.reach == Reach::Direct).or(devices.first()).copied();
        let name = best.map(|d| d.name.clone()).unwrap_or_else(|| tr("another device").to_string());
        let fetch = v.fetching.iter().find(|f| f.id == id);
        if t.here.is_some() {
            let line = match (t.entry.kind, t.kept) {
                (Kind::Video, false) => tr("Temporary video in the N4N0 cache").to_string(),
                (Kind::Video, true) => tr("Saved in Documents › Orbiters › From my devices").to_string(),
                (_, true) => tr!("From {device}", device = name),
                (_, false) => tr!("From {device} · not kept yet", device = name),
            };
            // Rows have no text below the picture. Keep the destination visible there too.
            let badge = (t.entry.kind == Kind::Video).then(|| line.clone());
            return Some(Caption { duration_s: t.entry.duration_s, badge, line, glyph: icons::HARD_DRIVE, color: theme::fg_2(), progress: None, stops: false });
        }
        if let Some(f) = fetch {
            if let Some(why) = f.failed {
                let text = match why {
                    FetchFail::NotDirect => tr("Direct connection not possible right now").to_string(),
                    FetchFail::Offline => tr!("On {device} — offline", device = name),
                    FetchFail::NoSpace => tr("Not enough space on this computer").to_string(),
                    FetchFail::Metered => tr("Waiting for a network that isn't metered").to_string(),
                    FetchFail::Gone => tr("No device has it any more").to_string(),
                    FetchFail::Failed => tr!("Couldn't get it from {device}", device = name),
                };
                return Some(Caption { duration_s: t.entry.duration_s, badge: Some(text.clone()), line: text, glyph: icons::WARNING, color: theme::WARN, progress: None, stops: matches!(why, FetchFail::Offline | FetchFail::NotDirect) });
            }
            // One that is here in a moment says nothing new.
            if let Some(r) = self.readings.get(&f.id).filter(|r| r.shows) {
                let from = tr!("From {device}", device = name);
                // Waiting for its turn is not a line that stands.
                let text = if f.total == 0 { from.clone() } else { transfer_view::lines(r, Doing { now: "", then: tr("Checking…") }).pop().unwrap_or_default() };
                // The device last: where there is little room, it goes first.
                let line = if f.total == 0 { from } else { format!("{text} · {from}") };
                return Some(Caption { duration_s: t.entry.duration_s, badge: Some(text), line, glyph: icons::DOWNLOAD_SIMPLE, color: theme::accent(), progress: Some(*r), stops: true });
            }
        }
        let reach = best.map_or(Reach::Offline, |d| d.reach);
        let (text, color) = match reach {
            Reach::Direct => (tr!("On {device}", device = name), theme::fg_2()),
            Reach::NotDirect => (tr("Direct connection not possible right now").to_string(), theme::WARN),
            Reach::Offline => (tr!("On {device} — offline", device = name), theme::fg_3()),
        };
        Some(Caption { duration_s: t.entry.duration_s, badge: Some(text.clone()), line: text, glyph: icons::DESKTOP, color, progress: None, stops: false })
    }

    fn send(cx: &Cx, action: PictureAction) {
        cx.ctl.devices(Command { generation: cx.snap.devices.generation, action: Action::Pictures(action) });
    }

    /// A tile pressed: one not here is fetched (and opens once here; nothing is offered that cannot work: an offline or
    /// not-direct one only says so). Whether the press was taken (the gallery opens nothing itself then).
    pub fn clicked(&mut self, cx: &Cx, e: &Entry) -> bool {
        self.fetch_first(cx, e, false)
    }

    /// Share… of a tile not here: it is fetched first, and its window opens on sharing once here, with the same steps and
    /// consent as any picture of this computer (review S05). Whether it was taken (it is another device's, not here).
    pub fn share(&mut self, cx: &Cx, e: &Entry) -> bool {
        self.fetch_first(cx, e, true)
    }

    fn fetch_first(&mut self, cx: &Cx, e: &Entry, share: bool) -> bool {
        if !owns(&e.key) || self.fixture.is_some() {
            return false;
        }
        if let Some(local) = &e.local {
            // Already cached: protect the file for the rest of this session
            // while letting the normal local player open it immediately.
            if matches!(local, Local::Video { .. }) {
                if let Some(id) = id_of(&e.key) {
                    Self::send(cx, PictureAction::Open(id.to_owned()));
                }
            }
            return false;
        }
        // Shared too, and its device cannot give it now: the copy on Orbiters opens instead.
        if e.remote.is_some() && self.reach(cx, &e.key) != Some(Reach::Direct) {
            return false;
        }
        if self.reach(cx, &e.key) == Some(Reach::Direct) && !self.fetching(cx, &e.key) {
            Self::send(cx, PictureAction::Open(id_of(&e.key).unwrap_or_default().to_string()));
            self.open_when_here = Some((e.key.clone(), share));
        }
        true
    }

    /// The tile opened before it was here, once it is (the gallery opens its window; on sharing when `true`).
    pub fn take_open(&mut self, entries: &[Entry]) -> Option<(Entry, bool)> {
        let (key, share) = self.open_when_here.clone()?;
        let e = entries.iter().find(|e| e.key == key && e.local.is_some())?.clone();
        self.open_when_here = None;
        Some((e, share))
    }

    pub fn keep(&mut self, cx: &Cx, key: &str) {
        if let Some(id) = id_of(key) {
            Self::send(cx, PictureAction::Keep(id.to_string()));
        }
    }

    pub fn stop(&mut self, cx: &Cx, key: &str) {
        if let Some(id) = id_of(key) {
            Self::send(cx, PictureAction::Cancel(id.to_string()));
            if self.open_when_here.as_ref().is_some_and(|o| o.0 == key) {
                self.open_when_here = None;
            }
        }
    }

    /// A tile drawn this frame.
    pub fn drawn(&mut self, key: &str) {
        if owns(key) && self.visible.len() < 256 {
            self.visible.push(key.to_string());
        }
    }

    /// After the frame: the tiles in view are told to the service (their thumbnails come; they count as seen), at most
    /// every second and only when what is in view changed (or every ten seconds while it shows: a thumbnail asked for that
    /// was not ready yet).
    pub fn flush(&mut self, cx: &Cx, now: f64) {
        let mut visible = std::mem::take(&mut self.visible);
        visible.sort();
        visible.dedup();
        if visible.is_empty() || self.fixture.is_some() {
            return;
        }
        let changed = visible != self.said.1;
        if (changed && now - self.said.0 >= 1.0) || now - self.said.0 >= 10.0 {
            let ids = visible.iter().filter_map(|k| id_of(k)).map(str::to_string).collect();
            Self::send(cx, PictureAction::Seen(ids));
            self.said = (now, visible);
        }
    }

    /// Screenshots: a made-up list of two other devices' pictures (thumbnails from `thumbs`, a folder of pictures).
    pub fn stage(&mut self, tiles: Vec<TileOut>, view: PicturesView, thumbs: HashSet<String>) {
        self.fixture = Some((tiles, view, thumbs));
        self.loaded = None;
    }
}

/// The caption of an item that is shared too ([`State::join`]): where it lives, then who sees it, in the one pill.
pub(super) fn with_sharing(mut c: Caption, e: &Entry) -> Caption {
    let Some(item) = e.remote.as_ref().filter(|i| i.mine && c.progress.is_none()) else { return c };
    let said = if item.public {
        tr("Public").to_string()
    } else if !item.grants.is_empty() {
        tr!("Shared · {count}", count = item.grants.len())
    } else {
        return c;
    };
    if let Some(badge) = c.badge.as_mut() {
        *badge = format!("{badge} · {said}");
    }
    c.line = format!("{} · {said}", c.line);
    c
}

/// The caption of an item coming from Orbiters (its window opened it, or its picture is being saved), its window closed
/// or not; none for what is here in a moment.
pub(super) fn from_orbiters(ctx: &egui::Context, job: &crate::controller::shares::ShareJob) -> Option<Caption> {
    let crate::controller::shares::Stage::Receiving { done, total } = job.stage else { return None };
    let r = transfer_view::follow(ctx, egui::Id::unique(("shared-coming", &job.id)), done, total);
    r.shows.then(|| {
        let line = transfer_view::lines(&r, Doing { now: "", then: tr("Checking…") }).pop().unwrap_or_default();
        Caption { badge: Some(line.clone()), line, glyph: icons::DOWNLOAD_SIMPLE, color: theme::accent(), progress: Some(r), duration_s: 0, stops: true }
    })
}

/// Stop, in plain sight on the picture of what is coming: its word where there is room, else its cross alone.
pub(super) fn stop_button(ui: &mut egui::Ui, thumb: Rect, key: &str) -> bool {
    let button = |label| widgets::Button::new(label).icon(icons::X).variant(widgets::Variant::Glass).size(widgets::Size::Sm).id_salt(("stop-coming", key));
    let word = button(tr("Stop"));
    let w = word.desired_width(ui);
    if w + 16.0 <= thumb.width() {
        word.show_at(ui, Rect::from_center_size(thumb.center(), vec2(w, 32.0))).clicked()
    } else {
        button("").hint(tr("Stop")).show_at(ui, Rect::from_center_size(thumb.center(), vec2(32.0, 32.0))).clicked()
    }
}

/// A tile's rows in its card's menu: Open and "Keep on this device" while it can come (a holder reached directly), Stop
/// while it comes; for a copy here not kept, "Keep on this device" alone.
pub(super) fn menu_rows(state: &State, cx: &Cx, key: &str) -> Vec<(super::Menu, String, &'static str)> {
    let mut rows = Vec::new();
    let here = state.tile(key).is_some_and(|t| t.here.is_some());
    let fetching = state.fetching(cx, key);
    let can_come = here || state.reach(cx, key) == Some(Reach::Direct);
    if !here && can_come && !fetching {
        rows.push((super::Menu::Open, tr("Open").to_string(), icons::ARROWS_OUT));
    }
    if state.kept(key) == Some(false) && can_come {
        rows.push((super::Menu::KeepHere, tr("Keep on this device").to_string(), icons::HARD_DRIVE));
    }
    // A picture not here can be shared: it comes first, then the window shares it as any of this computer's (S05).
    if !here && can_come && !fetching && state.tile(key).is_some_and(|t| t.entry.kind == Kind::Picture) {
        rows.push((super::Menu::ShareTo, tr("Share to …").to_string(), icons::USERS));
    }
    if fetching {
        rows.push((super::Menu::StopFetch, tr("Stop getting it").to_string(), icons::X));
    }
    rows
}

/// A tile's caption on its picture: where it lives (or why it cannot come) in a quiet pill on its top right, cut to the
/// picture's width, and the transfer's progress along its bottom.
pub(super) fn paint(p: &egui::Painter, ui: &egui::Ui, thumb: Rect, tile: bool, left_used: f32, c: &Caption) {
    if let Some(text) = &c.badge {
        let t = Txt::new(text.as_str(), 10.5).weight(weight::SEMIBOLD).tracking(0.025).color(c.color);
        let room = (thumb.width() - 12.0 - left_used - 8.0).max(48.0);
        let w = (widgets::text_size(ui, &t).x + 34.0).min(room);
        let r = Rect::from_min_size(pos2(thumb.right() - 12.0 - w, thumb.top() + 12.0), vec2(w, 22.0));
        p.rect_filled(r, theme::radius(11.0), theme::black(0.55));
        widgets::icon(p, pos2(r.left() + 13.0, r.center().y), c.glyph, 11.5, c.color);
        widgets::text_truncated(p, pos2(r.left() + 23.0, r.center().y), Align2::LEFT_CENTER, &t, w - 31.0);
    }
    if let Some(r) = &c.progress {
        let inset = if tile { 12.0 } else { 0.0 };
        let bar = Rect::from_min_max(pos2(thumb.left() + inset, thumb.bottom() - 3.0 - inset * 0.5), pos2(thumb.right() - inset, thumb.bottom() - inset * 0.5));
        transfer_view::bar(p, bar, r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::PictureDevice;

    /// S05: "Share to …" on a tile of another device that is not here asks only for the picture (Open), never to share it;
    /// once it is here its window opens on the existing sharing window, where the person chooses (nothing is shared
    /// before that press).
    #[test]
    fn share_on_a_remote_tile_fetches_first_then_opens_the_existing_consent() {
        let ctl: crate::backend::Ctl = std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
        let mut snap = (*ctl.view()).clone();
        let holder = [4u8; 32];
        snap.devices.pictures = Some(PicturesView { devices: vec![PictureDevice { key: hex(&holder), name: "Desk PC".into(), reach: Reach::Direct }], ..Default::default() });
        let entry = orbiters_pictures::Entry { id: [8; 32], kind: Kind::Picture, name: "p.png".into(), taken: 1, world_id: String::new(), world_name: "Made-up".into(), instance: None, people: vec![], bytes: 10, dims: None, duration_s: 0, thumb: None };
        let tile = TileOut { entry, holders: vec![holder], here: None, kept: false };
        let mut state = State::default();
        let made = make((0, String::new(), 1, 0, 0), vec![tile.clone()], Path::new("."), Some(&HashSet::new()));
        state.tiles = made.tiles;
        state.entries = made.entries;
        let e = state.entries[0].clone();
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
        assert!(state.share(&cx, &e), "taken: it is another device's, not here");
        assert_eq!(state.open_when_here, Some((e.key.clone(), true)));
        assert!(state.take_open(&state.entries.clone()).is_none(), "nothing opens before it is here");
        // Here now: its window opens on sharing (the existing consent), and nothing was shared on the way.
        let here = make((0, String::new(), 2, 0, 0), vec![TileOut { here: Some("C:/made-up/p.png".into()), ..tile }], Path::new("."), Some(&HashSet::new()));
        let (opened, share) = state.take_open(&here.entries).unwrap();
        assert!(share && opened.local.is_some());
        state.remote = made.remote;
        assert_eq!(state.remote_count(), 1);
        assert!(state.location(&cx, &opened.key).unwrap().contains("Desk PC"));
        assert!(cx.snap.capture_shares.is_empty(), "nothing shared before the person's press");
        // A menu offers Share only for what can come.
        let rows = menu_rows(&state, &cx, &e.key);
        assert!(rows.iter().any(|r| r.0 == super::super::Menu::ShareTo));
    }

    /// Owner, 2026-12-23: a 3D capture taken on the PC and shared from it showed twice on the Mac, as shared and as the PC's.
    #[test]
    fn what_was_shared_from_another_device_is_one_tile() {
        use orbiters_core::shares::{Item, Kind as Shared};
        let holder = [4u8; 32];
        let world = "wrld_11111111-1111-1111-1111-111111111111";
        let tile = |n: u8, kind: Kind, name: &str, taken: u64| TileOut {
            entry: orbiters_pictures::Entry { id: [n; 32], kind, name: name.into(), taken, world_id: world.into(), world_name: "Bay".into(), instance: None, people: vec!["Mika".into()], bytes: 10, dims: Some([1920, 1080]), duration_s: 0, thumb: None },
            holders: vec![holder],
            here: None,
            kept: false,
        };
        let state_of = |tiles: Vec<TileOut>| {
            let made = make((0, String::new(), 1, 0, 0), tiles, Path::new("."), Some(&HashSet::new()));
            State { tiles: made.tiles, entries: made.entries, ..Default::default() }
        };
        let shared = |id: u64, kind: Shared, key: &str, taken: u64| {
            let mut item = Item { kind, id, mine: true, can_share: true, source_key: Some(key.into()), taken_at: Some(crate::controller::shares::iso(taken)), explicit: true, ..Default::default() };
            item.world.id = world.into();
            item.grants = vec![Default::default()];
            crate::controller::shares::remote_entry(item)
        };
        let state = state_of(vec![
            tile(1, Kind::Capture, "2026-12-16_02-10-00", 100),
            tile(2, Kind::Capture, "2026-12-16_02-20-00", 700),
            tile(3, Kind::Picture, "a.png", 900),
            tile(4, Kind::Picture, "b.png", 950),
            tile(5, Kind::Picture, "c.png", 950),
        ]);
        let mut entries = vec![
            shared(1, Shared::Capture, "2026-12-16_02-10-00", 100),
            shared(2, Shared::Picture, "a hash", 900),
            // Two pictures of that second there: which one is meant cannot be known, so nothing is hidden.
            shared(3, Shared::Picture, "another hash", 950),
            shared(4, Shared::Capture, "only on Orbiters", 100),
        ];
        // Someone else's of the same name is theirs.
        let mut other = shared(5, Shared::Capture, "2026-12-16_02-20-00", 700);
        other.remote.as_mut().unwrap().mine = false;
        entries.push(other);
        let joined = state.join(&mut entries);
        let keys: Vec<&str> = entries.iter().map(|e| e.key.as_str()).collect();
        let (capture, picture) = (state.entries[0].key.clone(), state.entries[2].key.clone());
        assert_eq!(joined, HashSet::from([capture.clone(), picture.clone()]));
        assert_eq!((keys[0], keys[1]), (capture.as_str(), picture.as_str()));
        assert!(entries[2..].iter().all(|e| !owns(&e.key)), "{keys:?}");
        assert_eq!(entries[0].remote.as_ref().unwrap().id, 1);
        assert!(entries[0].content.explicit, "what Orbiters says of it stays with it");
        assert_eq!(entries[0].people, ["Mika"]);
        assert!(!entries[0].is_picture() && entries[1].is_picture());

        // Its one pill says both; its device away, the copy on Orbiters opens.
        let ctl: crate::backend::Ctl = std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
        let mut snap = (*ctl.view()).clone();
        let mut state = state;
        for (reach, taken) in [(Reach::Direct, true), (Reach::Offline, false)] {
            snap.devices.pictures = Some(PicturesView { devices: vec![PictureDevice { key: hex(&holder), name: "Desk PC".into(), reach }], ..Default::default() });
            let mut toasts = orbiters_ui::toast::Toasts::default();
            let cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            let badge = with_sharing(state.caption(&cx, &capture).unwrap(), &entries[0]).badge.unwrap();
            assert!(badge.contains("Desk PC") && badge.ends_with("Shared · 1"), "{badge}");
            assert_eq!(state.clicked(&cx, &entries[0]), taken, "{reach:?}");
        }
    }

    #[test]
    fn a_remote_video_offers_open_and_stop_without_a_picture_share_action() {
        let ctl: crate::backend::Ctl = std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
        let mut snap = (*ctl.view()).clone();
        let holder = [4u8; 32];
        snap.devices.pictures = Some(PicturesView { devices: vec![PictureDevice { key: hex(&holder), name: "Desk PC".into(), reach: Reach::Direct }], ..Default::default() });
        let entry = orbiters_pictures::Entry { id: [8; 32], kind: Kind::Video, name: "Evening.mp4".into(), taken: 1, world_id: String::new(), world_name: "Made-up".into(), instance: None, people: vec![], bytes: 10, dims: None, duration_s: 123, thumb: None };
        let tile = TileOut { entry, holders: vec![holder], here: None, kept: false };
        let mut state = State::default();
        let made = make((0, String::new(), 1, 0, 0), vec![tile.clone()], Path::new("."), Some(&HashSet::new()));
        state.tiles = made.tiles;
        state.entries = made.entries;
        let e = state.entries[0].clone();
        assert!(e.is_video() && !e.is_picture());
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
        let rows = menu_rows(&state, &cx, &e.key);
        assert!(rows.iter().any(|r| r.0 == super::super::Menu::Open));
        assert!(!rows.iter().any(|r| r.0 == super::super::Menu::ShareTo));
        assert!(state.clicked(&cx, &e));
        state.stop(&cx, &e.key);
        assert!(state.open_when_here.is_none());
        assert!(state.clicked(&cx, &e));
        let here = make((0, String::new(), 2, 0, 0), vec![TileOut { here: Some("video.mp4".into()), ..tile }], Path::new("."), Some(&HashSet::new()));
        let (opened, share) = state.take_open(&here.entries).unwrap();
        assert_eq!(state.video_name(&e.key), Some("Evening.mp4"));
        assert_eq!(state.caption(&cx, &e.key).unwrap().duration_s, 123);
        assert_eq!(opened.video_duration_s(), Some(123.0));
        assert!(!share && matches!(opened.local, Some(Local::Video { .. })));
        state.tiles = here.tiles;
        for kept in [false, true] {
            state.tiles.get_mut(&e.key).unwrap().kept = kept;
            let caption = state.caption(&cx, &e.key).unwrap();
            assert_eq!(caption.badge.as_deref(), Some(caption.line.as_str()), "the destination must be visible in rows");
        }
    }

    /// A 3D capture of another device: Stop stands on it while it waits or comes, and once it is here its card has what a
    /// live 3D thumbnail is made from, as one made on this computer (2026-12-27: it stayed a flat picture).
    #[test]
    fn a_fetched_capture_can_be_stopped_and_is_live_once_here() {
        use orbiters_core::contracts::manifest as m;
        let dir = std::env::temp_dir().join(format!("orbiters-fetched-capture-{}", std::process::id()));
        let result = orbiters_core::reconstruction::result_dir(&dir);
        std::fs::create_dir_all(&result).unwrap();
        let manifest = serde_json::json!({ "format": m::MANIFEST_FORMAT, "version": 1, "stats": { "frames": 0, "keyframes": 0, "depth_frames": 0 } });
        std::fs::write(dir.join(m::MANIFEST_FILE), manifest.to_string()).unwrap();
        let report = orbiters_core::reconstruction::Report { created_utc: "2026-12-16T02:10:00Z".into(), ..Default::default() };
        std::fs::write(result.join(orbiters_core::reconstruction::REPORT_FILE), serde_json::to_vec(&report).unwrap()).unwrap();

        let ctl: crate::backend::Ctl = std::sync::Arc::new(crate::backend::Local::new(crate::controller::Controller::new(orbiters_core::settings::Settings::default())));
        let mut snap = (*ctl.view()).clone();
        let holder = [4u8; 32];
        let fetching = vec![crate::devices::Fetching { id: hex(&[8; 32]), done: 5, total: 10, failed: Some(FetchFail::NotDirect), keep: false }];
        snap.devices.pictures = Some(PicturesView { devices: vec![PictureDevice { key: hex(&holder), name: "Desk PC".into(), reach: Reach::Direct }], fetching, ..Default::default() });
        let entry = orbiters_pictures::Entry { id: [8; 32], kind: Kind::Capture, name: "c".into(), taken: 1, world_id: String::new(), world_name: "Made-up".into(), instance: None, people: vec![], bytes: 10, dims: None, duration_s: 0, thumb: None };
        let tile = TileOut { entry, holders: vec![holder], here: None, kept: false };
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
        for here in [None, Some(dir.clone())] {
            let made = make((0, String::new(), 1, 0, 0), vec![TileOut { here: here.clone(), ..tile.clone() }], Path::new("."), Some(&HashSet::new()));
            let state = State { tiles: made.tiles, entries: made.entries, ..Default::default() };
            let e = &state.entries[0];
            assert_eq!(state.caption(&cx, &e.key).unwrap().stops, here.is_none());
            assert_eq!(e.result.is_some() && matches!(e.edits, Some(Ok(_))), here.is_some());
            assert_eq!(made.captures, here.is_some(), "the list follows its edits then");
        }
        std::fs::remove_dir_all(dir).ok();
    }
}
