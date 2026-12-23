//! The Unity projects of the person's other computers, on this page (docs/devices-sync.md, "Unity projects").
//!
//! A project that is only on another computer is a card among the person's own ([`view::cards`]); its panel gets it here
//! ([`view::panel`]). A project that is here too is its own card once, with a small mark ([`view::mark`]) and a line in
//! its panel ([`view::follow`]). What each state says and offers is one table ([`words`]).
//!
//! The engine gives one row for each project of each other computer. [`merge`] makes the page's lists of them, on a
//! worker, only when something changed; a frame draws what it made and reads nothing from the disk.

mod fixtures;
#[cfg(test)]
mod tests;
mod view;
mod words;

use super::state::State as PageState;
use crate::pages::{Cx, Job};
use egui::{ColorImage, TextureHandle};
use orbiters_project_sync::{Command, Key, Project as Row, Reason, Snapshot, State as RowState};
use orbiters_projects::discovery::{self, Project, Scan};
use orbiters_projects::size;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) use fixtures::{rows as stand_in_rows, DEVICES, SCENES};
pub(super) use fixtures::stage;
pub(super) use view::{cards, follow, mark, panel};

/// How long a press waits for the service's answer before the control may be pressed again.
const ANSWER: f64 = 5.0;
/// The room on the disk is read again after this long while a project of another computer is open.
const ROOM_FOR: Duration = Duration::from_secs(15);

/// A project that is on other computers and not on this one.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Remote {
    pub id: String,
    /// What the gallery's list of places calls it (never a folder).
    pub place: PathBuf,
    /// The computer it would come from (or comes from), and what the page shows of it.
    pub row: Arc<Row>,
    /// Every computer that has it, that one first.
    pub devices: Vec<String>,
    pub cover: Option<u64>,
}

/// What one other computer has of a project that is here.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Link {
    pub row: Arc<Row>,
    /// This folder is the other computer's version, put beside the person's own.
    pub sibling: bool,
}

/// The rows as the page shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Lists {
    pub remote: Vec<Arc<Remote>>,
    /// By the path of this computer's scan.
    pub links: HashMap<PathBuf, Vec<Link>>,
    /// The projects that are here: where.
    pub here: HashMap<String, PathBuf>,
}

struct Made {
    lists: Lists,
    images: HashMap<u64, Arc<ColorImage>>,
}

#[derive(Default)]
pub(super) struct State {
    /// The project of another computer whose panel is open (never with one of this computer's).
    pub selected: Option<String>,
    lists: Lists,
    images: HashMap<u64, Arc<ColorImage>>,
    textures: HashMap<u64, TextureHandle>,
    /// What the lists were made from (or are being).
    rows: Option<Arc<Snapshot>>,
    scan: Option<Arc<Scan>>,
    this: String,
    names: Vec<(String, String)>,
    job: Job<Made>,
    /// The lists were made once for these rows.
    known: bool,
    visit: u64,
    /// Cards came or went: the gallery keeps what is in view where it is.
    moved: bool,
    room: Option<Option<u64>>,
    room_at: Option<Instant>,
    room_job: Job<Option<u64>>,
    /// Where a project got here goes.
    folder: PathBuf,
    /// The last press on a project's action, until its state answers.
    asked: Option<(Key, RowState, f64)>,
    /// A switch pressed, until its row agrees.
    switched: Option<(Key, bool, f64)>,
}

impl State {
    pub fn remote(&self, id: &str) -> Option<&Arc<Remote>> {
        self.lists.remote.iter().find(|r| r.id == id)
    }
    /// Those the gallery shows for this search, in their order.
    pub fn shown(&self, query: &str, hidden: bool) -> Vec<Arc<Remote>> {
        if self.lists.remote.is_empty() {
            return Vec::new();
        }
        let find = orbiters_core::search::Query::new(query);
        self.lists.remote.iter().filter(|r| (hidden || !r.row.hidden) && find.matches(&r.row.name)).cloned().collect()
    }
    /// How many are listed, and how many of the others are hidden.
    pub fn counts(&self) -> (usize, usize) {
        let hidden = self.lists.remote.iter().filter(|r| r.row.hidden).count();
        (self.lists.remote.len() - hidden, hidden)
    }
    fn links(&self, path: &Path) -> &[Link] {
        self.lists.links.get(path).map_or(&[], Vec::as_slice)
    }
    /// The other computers' projects are being put in the lists for the first time.
    pub fn looking(&self) -> bool {
        !self.known && self.rows.as_ref().is_some_and(|r| !r.projects.is_empty())
    }
    /// Whether cards came or went since the last frame that asked.
    pub fn moved(&mut self) -> bool {
        std::mem::take(&mut self.moved)
    }
    fn name(&self, device: &str) -> &str {
        self.names.iter().find(|(id, _)| id == device).map(|(_, n)| n.as_str()).filter(|n| !n.is_empty()).unwrap_or_else(|| orbiters_i18n::tr("another device"))
    }
    pub fn has_textures(&self) -> bool {
        !self.textures.is_empty()
    }
    pub fn let_go(&mut self) {
        self.textures = HashMap::new();
    }
    /// The picture of a card in view.
    fn picture(&mut self, ctx: &egui::Context, cover: Option<u64>) -> Option<TextureHandle> {
        let key = cover?;
        if let Some(t) = self.textures.get(&key) {
            return Some(t.clone());
        }
        let image = self.images.get(&key)?.clone();
        let texture = ctx.load_texture("project-elsewhere", image, egui::TextureOptions::LINEAR);
        self.textures.insert(key, texture.clone());
        Some(texture)
    }
    /// The service has not answered this row's last press yet.
    fn answering(&self, row: &Row, now: f64) -> bool {
        self.asked.as_ref().is_some_and(|(key, state, at)| *key == row.key && *state == row.state && now - at < ANSWER)
    }
    /// Whether the two are kept the same, as the switch shows it.
    fn follows(&self, row: &Row, now: f64) -> bool {
        let is = row.following || matches!(row.state, RowState::Waiting | RowState::Copying { .. } | RowState::Restoring);
        match &self.switched {
            Some((key, on, at)) if *key == row.key && now - at < ANSWER => *on,
            _ => is,
        }
    }
}

/// Sends a press about a project to the service.
fn send(cx: &Cx, command: Command) {
    #[cfg(test)]
    tests::SENT.with(|s| s.borrow_mut().push(command.clone()));
    cx.ctl.devices(crate::devices::Command { generation: cx.snap.devices.generation, action: crate::devices::Action::Projects(command) });
}

/// The rows of the other computers, when there are other computers and the person's projects are shared with them.
fn rows<'a>(cx: &Cx<'a>) -> Option<&'a Snapshot> {
    let devices = &cx.snap.devices;
    if devices.devices.is_empty() || !cx.snap.settings.devices.share_projects {
        return None;
    }
    devices.projects.as_ref()
}

/// Looks for what changed since the last frame, once a frame before the page draws.
pub(super) fn poll(ctx: &egui::Context, cx: &Cx, page: &mut PageState) {
    let scan = page.scan.arc();
    let fixture = page.fixture;
    let e = &mut page.elsewhere;
    let Some(now) = rows(cx) else {
        if e.rows.is_some() || e.selected.is_some() {
            *e = State { moved: !e.lists.remote.is_empty(), ..State::default() };
        }
        return;
    };
    let again = e.visit != cx.visit;
    e.visit = cx.visit;
    let devices = &cx.snap.devices;
    if !e.names.iter().map(|(i, n)| (i, n)).eq(devices.devices.iter().map(|d| (&d.id, &d.name))) {
        e.names = devices.devices.iter().map(|d| (d.id.clone(), d.name.clone())).collect();
    }
    if let Some(made) = e.job.take() {
        take(e, made);
    }
    let same = e.rows.as_deref() == Some(now) && e.scan.as_ref().is_some_and(|s| Arc::ptr_eq(s, &scan)) && e.this == devices.this_id;
    if !same && !e.job.running() {
        let rows = match &e.rows {
            Some(rows) if **rows == *now => rows.clone(),
            _ => Arc::new(now.clone()),
        };
        e.rows = Some(rows.clone());
        e.scan = Some(scan.clone());
        e.this = devices.this_id.clone();
        let (this, before) = (e.this.clone(), e.images.clone());
        let order: Vec<String> = e.lists.remote.iter().map(|r| r.id.clone()).collect();
        let make = move || {
            let lists = merge(&rows, &scan.projects, &this, &order);
            let images = pictures(&lists, &rows, before);
            Made { lists, images }
        };
        if fixture {
            take(e, make());
        } else {
            e.job = Job::spawn(ctx, make);
        }
    }
    // A new look at the page: the newest first again.
    if again {
        e.lists.remote.sort_by(newest);
    }
    if let Some((key, on, _)) = &e.switched {
        let agrees = e.rows.as_ref().is_some_and(|r| r.projects.iter().any(|p| p.key == *key && p.following == *on));
        if agrees {
            e.switched = None;
        }
    }
    // The one open came here, or its computers do not have it any more.
    if let Some(id) = e.selected.clone().filter(|id| e.known && e.remote(id).is_none()) {
        match e.lists.here.get(&id).cloned() {
            Some(path) => page.open(ctx, path),
            None => e.selected = None,
        }
    }
    look_at_room(ctx, page);
}

/// Reads the room on the disk a project would go to, on a worker, while one is open.
fn look_at_room(ctx: &egui::Context, page: &mut PageState) {
    let fixture = page.fixture;
    let e = &mut page.elsewhere;
    if let Some(room) = e.room_job.take() {
        e.room = Some(room);
        e.room_at = Some(Instant::now());
    }
    if e.selected.is_none() || fixture {
        return;
    }
    if e.folder.as_os_str().is_empty() {
        e.folder = orbiters_core::paths::documents_root().join("Unity");
    }
    if !e.room_job.running() && e.room_at.is_none_or(|t| t.elapsed() > ROOM_FOR) {
        let folder = e.folder.clone();
        e.room_job = Job::spawn(ctx, move || size::room(&folder).map(|r| r.free));
    }
}

fn take(e: &mut State, made: Made) {
    let ids = |l: &Lists| l.remote.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    e.moved |= ids(&e.lists) != ids(&made.lists);
    e.known = true;
    e.lists = made.lists;
    e.images = made.images;
    let images = &e.images;
    e.textures.retain(|key, _| images.contains_key(key));
}

/// The panel of a project of another computer.
pub(super) fn open(ctx: &egui::Context, page: &mut PageState, id: &str) {
    if page.elsewhere.selected.as_deref() == Some(id) && !page.panel_closing {
        return;
    }
    if (page.selected.is_none() && page.elsewhere.selected.is_none()) || page.panel_closing {
        page.panel_serial += 1;
    }
    page.selected = None;
    page.elsewhere.selected = Some(id.to_string());
    page.switches += 1;
    page.panel_closing = false;
    ctx.request_repaint();
}

fn newest(a: &Arc<Remote>, b: &Arc<Remote>) -> std::cmp::Ordering {
    b.row.modified.cmp(&a.row.modified).then_with(|| a.row.name.cmp(&b.row.name)).then_with(|| a.id.cmp(&b.id))
}

/// The computer to name for a project that several have: the one it already comes from, else one that is on, else the
/// one with the newest files.
fn preferred(row: &Row) -> (u8, bool, std::cmp::Reverse<u64>) {
    let asked = match row.state {
        RowState::Available => 2,
        RowState::Stopped | RowState::Following | RowState::Error(_) => 1,
        _ => 0,
    };
    (asked, !row.online, std::cmp::Reverse(row.modified))
}

/// The page's lists: each project once. `order`: the cards of other computers as they are on screen, which keep their
/// places; the new ones come after them.
fn merge(rows: &Snapshot, scan: &[Project], this: &str, order: &[String]) -> Lists {
    let paths: HashMap<String, &PathBuf> = scan.iter().map(|p| (discovery::key(&p.path), &p.path)).collect();
    let find = |path: &Option<PathBuf>| path.as_ref().and_then(|p| paths.get(&discovery::key(p))).map(|p| (*p).clone());
    let mut lists = Lists::default();
    for row in &rows.projects {
        if let Some(path) = find(&row.destination) {
            lists.here.entry(row.key.id.clone()).or_insert(path);
        }
    }
    let mut groups: HashMap<&str, Vec<&Row>> = HashMap::new();
    for row in &rows.projects {
        let id = row.key.id.as_str();
        if let Some(path) = lists.here.get(id) {
            // Without its picture: this computer has its own.
            let row = Arc::new(Row { cover_jpeg: String::new(), ..row.clone() });
            if let Some(beside) = find(&row.conflict).filter(|b| b != path) {
                lists.links.entry(beside).or_default().push(Link { row: row.clone(), sibling: true });
            }
            lists.links.entry(path.clone()).or_default().push(Link { row, sibling: false });
            continue;
        }
        let holders = rows.holders.get(id);
        // Here, in a folder this look at the disks has not named (being looked for, or renamed): its own card is it.
        if holders.is_some_and(|h| h.iter().any(|d| d == this)) {
            continue;
        }
        // Gone from that computer.
        if row.state == RowState::Error(Reason::Missing) && holders.is_some_and(|h| !h.contains(&row.key.device)) {
            continue;
        }
        groups.entry(id).or_default().push(row);
    }
    let mut remote: Vec<Arc<Remote>> = groups
        .into_iter()
        .map(|(id, mut rows)| {
            rows.sort_by_key(|r| preferred(r));
            let cover = rows.iter().find(|r| !r.cover_jpeg.is_empty()).map(|r| hash(&r.cover_jpeg));
            Arc::new(Remote {
                id: id.to_string(),
                place: PathBuf::from(format!("elsewhere:{id}")),
                devices: rows.iter().map(|r| r.key.device.clone()).collect(),
                row: Arc::new(Row { cover_jpeg: String::new(), ..rows[0].clone() }),
                cover,
            })
        })
        .collect();
    let places: HashMap<&str, usize> = order.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
    let place = |r: &Arc<Remote>| places.get(r.id.as_str()).copied().unwrap_or(usize::MAX);
    remote.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| newest(a, b)));
    lists.remote = remote;
    lists
}

fn hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The cards' pictures, those already read kept. One that cannot be read is left out.
fn pictures(lists: &Lists, rows: &Snapshot, before: HashMap<u64, Arc<ColorImage>>) -> HashMap<u64, Arc<ColorImage>> {
    use base64::Engine as _;
    let wanted: HashSet<u64> = lists.remote.iter().filter_map(|r| r.cover).collect();
    let mut images: HashMap<u64, Arc<ColorImage>> = before.into_iter().filter(|(k, _)| wanted.contains(k)).collect();
    for row in rows.projects.iter().filter(|r| !r.cover_jpeg.is_empty()) {
        let key = hash(&row.cover_jpeg);
        if !wanted.contains(&key) || images.contains_key(&key) {
            continue;
        }
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&row.cover_jpeg) else { continue };
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
        // What another computer says is a small picture is read as one, whatever its header says.
        let mut limits = image::Limits::default();
        (limits.max_image_width, limits.max_image_height) = (Some(512), Some(512));
        reader.limits(limits);
        let Ok(picture) = reader.decode() else { continue };
        let rgba = picture.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        images.insert(key, Arc::new(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw())));
    }
    images
}
