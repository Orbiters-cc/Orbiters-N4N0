//! Photos & captures: the pictures of the member's other devices (stream P, experimental, off), in the one timeline with
//! this computer's. Each tile says quietly where it lives when it is not here ("On Laptop", "On Laptop — offline", "Direct
//! connection not possible right now"); opening one fetches it into Documents › Orbiters › From my devices › <device>
//! (progress on the tile, Stop in its menu) and opens it once here; "Keep on this device" keeps the copy. A copy here is
//! an ordinary picture of this computer for everything else (Share, Edit, Copy: what needs the bytes has them).
//!
//! The list is a file the service writes (`PicturesView::tiles_file`), read here on a worker when its revision moves, with
//! which thumbnails are here: nothing of it is read while painting, and a new list never moves what the person looks at
//! (the gallery's anchor keeps the place). Entries are keyed `device:<picture id>`.

use super::super::{Cx, Job};
use crate::controller::shares::{Entry, Local};
use crate::devices::{Action, Command, FetchFail, PictureAction, PicturesView, Reach};
use crate::device_pictures::TileOut;
use egui::{pos2, vec2, Align2, Color32, Rect};
use orbiters_i18n::tr;
use orbiters_pictures::{hex, Kind};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{weight, Txt};
use orbiters_ui::{icons, theme, widgets};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const KEY: &str = "device:";

pub fn owns(key: &str) -> bool {
    key.starts_with(KEY)
}

/// The picture's id (hex) of a key: `device:<id>`, or `device:<id>:3d` for a 3D capture.
fn id_of(key: &str) -> Option<&str> {
    key.strip_prefix(KEY).map(|rest| rest.split(':').next().unwrap_or(rest))
}

/// What a tile of another device says on it, and its progress while it is fetched.
#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    /// On the picture's corner: where it lives, or why it cannot come (none for a copy here).
    pub badge: Option<String>,
    /// The grid card's line under the picture.
    pub line: String,
    pub glyph: &'static str,
    pub color: Color32,
    pub progress: Option<f32>,
}

type Loaded = (Vec<TileOut>, HashSet<String>);

#[derive(Default)]
pub struct State {
    /// The file, its revision and its thumbnails' revision the entries were made from.
    loaded: Option<(String, u64, u64)>,
    job: Job<Loaded>,
    tiles: Vec<TileOut>,
    entries: Vec<Entry>,
    /// Keys drawn this frame, and what was last said seen (asked again every second while it changes).
    visible: Vec<String>,
    said: (f64, Vec<String>),
    /// A tile opened before it was here: its window opens once it is.
    open_when_here: Option<String>,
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
    });
    let picture = match (&t.here, t.entry.kind) {
        (Some(p), Kind::Picture) => Some(crate::worlds::Picture::Shot { path: p.clone(), size: t.entry.bytes, width: crate::worlds::THUMB_WIDTH }),
        (Some(p), Kind::Capture) => Some(crate::worlds::Picture::Session(p.clone())),
        (None, _) if thumbs.contains(&id) => Some(crate::worlds::Picture::Shot { path: crate::device_pictures::thumb_path(thumbs_dir, &t.entry.id), size: 0, width: crate::worlds::THUMB_WIDTH }),
        (None, _) => None,
    };
    let ready = match (&t.here, t.entry.kind) {
        (Some(p), Kind::Capture) => orbiters_core::reconstruction::read_report(p).is_some(),
        _ => true,
    };
    Entry {
        key: if t.entry.kind == Kind::Capture { format!("{KEY}{id}:3d") } else { format!("{KEY}{id}") },
        world_id: t.entry.world_id.clone(),
        world_name: t.entry.world_name.clone(),
        taken: t.entry.taken,
        instance: t.entry.instance.clone(),
        source_key: None,
        people: t.entry.people.clone(),
        local,
        remote: None,
        content: Default::default(),
        ready,
        no_keyframes: false,
        picture_mode: None,
        no_depth: false,
        trimmed: false,
        result: None,
        picture,
        size: t.entry.dims,
        layers: Vec::new(),
        edits: None,
        uploaded_edits: None,
    }
}

fn read(file: PathBuf, thumbs_dir: PathBuf) -> Loaded {
    let tiles = crate::device_pictures::read_tiles(&file);
    let thumbs = tiles.iter().map(|t| hex(&t.entry.id)).filter(|id| thumbs_dir.join(id).is_file()).collect();
    (tiles, thumbs)
}

impl State {
    /// Follows the service's list: read again (on a worker) when its revision or its thumbnails' moved. Whether what shows
    /// changed. Off (the switch, another account, removed): nothing shows.
    pub fn poll(&mut self, ctx: &egui::Context, cx: &Cx) -> bool {
        if let Some((tiles, view, thumbs)) = self.fixture.clone() {
            if self.loaded.is_none() {
                self.loaded = Some((view.tiles_file.clone(), view.revision, view.thumbs_revision));
                self.entries = tiles.iter().map(|t| entry_of(t, Path::new(&view.thumbs_dir), &thumbs)).collect();
                self.tiles = tiles;
                return true;
            }
            return false;
        }
        let Some(view) = cx.snap.devices.pictures.clone() else {
            let had = !self.entries.is_empty();
            *self = State::default();
            return had;
        };
        let want = (view.tiles_file.clone(), view.revision, view.thumbs_revision);
        if self.loaded.as_ref() != Some(&want) && !self.job.running() {
            self.loaded = Some(want);
            let (file, thumbs) = (PathBuf::from(&view.tiles_file), PathBuf::from(&view.thumbs_dir));
            self.job = Job::spawn(ctx, move || read(file, thumbs));
        }
        if let Some((tiles, thumbs)) = self.job.take() {
            self.entries = tiles.iter().map(|t| entry_of(t, Path::new(&view.thumbs_dir), &thumbs)).collect();
            self.tiles = tiles;
            return true;
        }
        false
    }

    /// The tiles that match the search (the world, or who was there).
    pub fn entries(&self, find: &orbiters_core::search::Query) -> Vec<Entry> {
        self.entries.iter().filter(|e| find.matches(&e.world_name) || e.people.iter().any(|p| find.matches(p))).cloned().collect()
    }

    fn tile(&self, key: &str) -> Option<&TileOut> {
        let id = id_of(key)?;
        self.tiles.iter().find(|t| hex(&t.entry.id) == id)
    }

    /// Whether the copy here of this tile was kept ("Keep on this device"); `None` for what is not another device's.
    pub fn kept(&self, key: &str) -> Option<bool> {
        self.tile(key).map(|t| t.kept)
    }

    /// Whether it is being fetched now.
    pub fn fetching(&self, cx: &Cx, key: &str) -> bool {
        let id = id_of(key).unwrap_or_default();
        view(self, cx).is_some_and(|v| v.fetching.iter().any(|f| f.id == id && f.failed.is_none()))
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
            let line = if t.kept { tr!("From {device}", device = name) } else { tr!("From {device} · not kept yet", device = name) };
            return Some(Caption { badge: None, line, glyph: icons::HARD_DRIVE, color: theme::fg_3(), progress: None });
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
                return Some(Caption { badge: Some(text.clone()), line: text, glyph: icons::WARNING, color: theme::WARN, progress: None });
            }
            let fraction = if f.total > 0 { (f.done as f64 / f.total as f64).clamp(0.0, 1.0) as f32 } else { 0.0 };
            let text = tr!("Getting it from {device}… {percent}%", device = name, percent = format!("{:.0}", fraction * 100.0));
            return Some(Caption { badge: Some(text.clone()), line: text, glyph: icons::DOWNLOAD_SIMPLE, color: theme::accent(), progress: Some(fraction) });
        }
        let reach = best.map_or(Reach::Offline, |d| d.reach);
        let (text, color) = match reach {
            Reach::Direct => (tr!("On {device}", device = name), theme::fg_2()),
            Reach::NotDirect => (tr("Direct connection not possible right now").to_string(), theme::WARN),
            Reach::Offline => (tr!("On {device} — offline", device = name), theme::fg_3()),
        };
        Some(Caption { badge: Some(text.clone()), line: text, glyph: icons::DESKTOP, color, progress: None })
    }

    fn send(cx: &Cx, action: PictureAction) {
        cx.ctl.devices(Command { generation: cx.snap.devices.generation, action: Action::Pictures(action) });
    }

    /// A tile pressed: one not here is fetched (and opens once here; nothing is offered that cannot work: an offline or
    /// not-direct one only says so). Whether the press was taken (the gallery opens nothing itself then).
    pub fn clicked(&mut self, cx: &Cx, e: &Entry) -> bool {
        if !owns(&e.key) || e.local.is_some() || self.fixture.is_some() {
            return false;
        }
        if self.reach(cx, &e.key) == Some(Reach::Direct) && !self.fetching(cx, &e.key) {
            Self::send(cx, PictureAction::Open(id_of(&e.key).unwrap_or_default().to_string()));
            self.open_when_here = Some(e.key.clone());
        }
        true
    }

    /// The tile opened before it was here, once it is (the gallery opens its window).
    pub fn take_open(&mut self, entries: &[Entry]) -> Option<Entry> {
        let key = self.open_when_here.as_ref()?;
        let e = entries.iter().find(|e| &e.key == key && e.local.is_some())?.clone();
        self.open_when_here = None;
        Some(e)
    }

    pub fn keep(&mut self, cx: &Cx, key: &str) {
        if let Some(id) = id_of(key) {
            Self::send(cx, PictureAction::Keep(id.to_string()));
        }
    }

    pub fn stop(&mut self, cx: &Cx, key: &str) {
        if let Some(id) = id_of(key) {
            Self::send(cx, PictureAction::Cancel(id.to_string()));
            if self.open_when_here.as_deref() == Some(key) {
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
    if fetching {
        rows.push((super::Menu::StopFetch, tr("Stop getting it").to_string(), icons::X));
    }
    rows
}

/// A tile's caption on its picture: where it lives (or why it cannot come) in a quiet pill on its top right, cut to the
/// picture's width, and the transfer's progress along its bottom.
pub(super) fn paint(p: &egui::Painter, ui: &egui::Ui, id: egui::Id, thumb: Rect, tile: bool, left_used: f32, c: &Caption) {
    if let Some(text) = &c.badge {
        let t = Txt::new(text.as_str(), 10.5).weight(weight::SEMIBOLD).tracking(0.025).color(c.color);
        let room = (thumb.width() - 12.0 - left_used - 8.0).max(48.0);
        let w = (widgets::text_size(ui, &t).x + 34.0).min(room);
        let r = Rect::from_min_size(pos2(thumb.right() - 12.0 - w, thumb.top() + 12.0), vec2(w, 22.0));
        p.rect_filled(r, theme::radius(11.0), theme::black(0.55));
        widgets::icon(p, pos2(r.left() + 13.0, r.center().y), c.glyph, 11.5, c.color);
        widgets::text_truncated(p, pos2(r.left() + 23.0, r.center().y), Align2::LEFT_CENTER, &t, w - 31.0);
    }
    if let Some(f) = c.progress {
        let inset = if tile { 12.0 } else { 0.0 };
        let bar = Rect::from_min_max(pos2(thumb.left() + inset, thumb.bottom() - 3.0 - inset * 0.5), pos2(thumb.right() - inset, thumb.bottom() - inset * 0.5));
        let f = anim::spring_from(ui.ctx(), id.with("device-fetch"), [0.0], [f], Spring::SOFT)[0].clamp(0.0, 1.0);
        let round = if tile { 1.5 } else { 0.0 };
        p.rect_filled(bar, round, theme::white(0.08));
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * f, 3.0)), round, theme::accent());
    }
}
