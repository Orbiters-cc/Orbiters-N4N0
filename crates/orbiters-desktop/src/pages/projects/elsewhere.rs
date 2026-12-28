//! The Unity projects of the person's other computers, on this page (docs/devices-sync.md, "Unity projects").
//!
//! A project that is only on another computer is a card among the person's own ([`view::cards`]); its panel gets it here
//! ([`view::panel`]). A project that is here too is its own card once, with a small mark ([`view::mark`]) and a line in
//! its panel ([`view::follow`]). What each state says and offers is one table ([`words`]).
//!
//! The engine gives one row for each project of each other computer. [`merge`] makes the page's lists of them, on a
//! worker, only when something changed; a frame draws what it made and reads nothing from the disk.

mod fixtures;
mod sharp;
#[cfg(test)]
mod tests;
mod view;
mod words;

use super::state::State as PageState;
use crate::pages::{Cx, Job};
use egui::{ColorImage, TextureHandle};
use orbiters_project_sync::{Command, Key, Project as Row, Reason, Snapshot, State as RowState};
use orbiters_projects::discovery::{self, Project, Scan};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) use fixtures::{rows as stand_in_rows, DEVICES, SCENES};
pub(super) use fixtures::stage;
pub(super) use view::{cards, follow, late, mark, panel};

/// How long a press waits for the service's answer before the control may be pressed again.
const ANSWER: f64 = 5.0;

/// The page is being read this long after it was opened, in seconds.
const SETTLED: f64 = 1.0;
/// A panel is being read this long after it was opened.
const OPENED: f64 = 0.5;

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
    pub kind: LinkKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinkKind {
    /// The same project.
    Same,
    /// This folder is the other computer's version, put beside the person's own.
    Sibling,
    /// The same files, in a folder that is not known as the same project (this computer joined again with nothing kept).
    Twin,
}

/// The rows as the page shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Lists {
    pub remote: Vec<Arc<Remote>>,
    /// By the path of this computer's scan.
    pub links: HashMap<PathBuf, Vec<Link>>,
    /// The projects that are here: where.
    pub here: HashMap<String, PathBuf>,
    /// The other computer that keeps the packages of a project that is here up to date.
    pub keepers: HashMap<PathBuf, String>,
}

struct Made {
    lists: Lists,
    images: HashMap<u64, Arc<ColorImage>>,
    names: HashMap<u64, orbiters_project_sync::pictures::Id>,
    /// Where a project got here goes.
    folder: PathBuf,
}

#[derive(Default)]
pub(super) struct State {
    /// The project of another computer whose panel is open (never with one of this computer's).
    pub selected: Option<String>,
    lists: Lists,
    images: HashMap<u64, Arc<ColorImage>>,
    textures: HashMap<u64, TextureHandle>,
    sharp: sharp::Sharp,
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
    /// The cards that arrived while the projects found on the computer were in view: they are after those until the next visit,
    /// so nothing that is being read moves.
    late: HashSet<String>,
    folder: PathBuf,
    /// The last press on a project's action, until its state answers.
    asked: Option<(Key, RowState, f64)>,
    /// A switch pressed, until its row agrees.
    switched: Option<(Key, bool, f64)>,
    /// The big changes put off with "Not now", as long as they wait.
    later: HashSet<(String, String)>,
    /// The project panel as it was opened, and since when; and the other computers that had a line in it then.
    opening: Option<(PathBuf, u64, u64, f64)>,
    lines: HashSet<(String, String)>,
}

fn tag(key: &Key) -> (String, String) {
    (key.device.clone(), key.id.clone())
}

impl State {
    pub fn remote(&self, id: &str) -> Option<&Arc<Remote>> {
        self.lists.remote.iter().find(|r| r.id == id)
    }
    /// Those the gallery shows for this search, in their order.
    /// First those among the person's own, then those that came while what is under them was being read.
    pub fn shown(&self, query: &str, hidden: bool) -> (Vec<Arc<Remote>>, Vec<Arc<Remote>>) {
        if self.lists.remote.is_empty() {
            return Default::default();
        }
        let find = orbiters_core::search::Query::new(query);
        self.lists.remote.iter().filter(|r| (hidden || !r.row.hidden) && find.matches(&r.row.name)).cloned().partition(|r| !self.late.contains(&r.id))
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
        !self.textures.is_empty() || !self.sharp.is_empty()
    }
    pub fn let_go(&mut self) {
        self.textures = HashMap::new();
        self.sharp.let_go();
    }
    /// The picture of a card in view: the sharp one once it is here.
    fn picture(&mut self, ctx: &egui::Context, cover: Option<u64>) -> Option<TextureHandle> {
        let key = cover?;
        if let Some(sharp) = self.sharp.picture(key) {
            return Some(sharp);
        }
        if let Some(t) = self.textures.get(&key) {
            return Some(t.clone());
        }
        let image = self.images.get(&key)?.clone();
        let texture = ctx.load_texture("project-elsewhere", image, egui::TextureOptions::LINEAR);
        self.textures.insert(key, texture.clone());
        Some(texture)
    }
    /// The lines of an ordinary panel. One that comes while the panel is being read would push down what is under it: it is
    /// there at the next opening (the project's card says it meanwhile).
    fn lines(&mut self, project: &Path, switches: u64, visit: u64, now: f64) -> Vec<Link> {
        let same = self.opening.as_ref().is_some_and(|(p, s, v, _)| p == project && *s == switches && *v == visit);
        if !same {
            self.opening = Some((project.to_path_buf(), switches, visit, now));
            self.lines.clear();
        }
        let links = self.links(project).to_vec();
        if self.opening.as_ref().is_some_and(|(.., at)| now - at < OPENED) {
            self.lines.extend(links.iter().map(|l| tag(&l.row.key)));
        }
        links.into_iter().filter(|l| self.lines.contains(&tag(&l.row.key))).collect()
    }
    /// The service has not answered this row's last press yet.
    fn answering(&self, row: &Row, now: f64) -> bool {
        self.asked.as_ref().is_some_and(|(key, state, at)| *key == row.key && *state == row.state && now - at < ANSWER)
    }
    /// Whether the two are kept the same, as the switch shows it.
    fn follows(&self, row: &Row, now: f64) -> bool {
        match &self.switched {
            Some((key, on, at)) if *key == row.key && now - at < ANSWER => *on,
            _ => follows(row),
        }
    }
}

/// Neither computer stopped it: it may wait, or have something in its way, and it is still kept the same.
fn follows(row: &Row) -> bool {
    row.paused_by.is_empty() && !matches!(row.state, RowState::Available | RowState::Stopped | RowState::Error(Reason::Missing))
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
    // (not what the page still puts in place as it opens)
    let reading = page.found_in_view && ctx.input(|i| i.time) - cx.entered > SETTLED;
    let e = &mut page.elsewhere;
    let Some(now) = rows(cx) else {
        if e.rows.is_some() || e.selected.is_some() {
            *e = State { moved: !e.lists.remote.is_empty(), ..State::default() };
        }
        return;
    };
    let again = e.known && e.visit != cx.visit;
    e.visit = cx.visit;
    let devices = &cx.snap.devices;
    if !e.names.iter().map(|(i, n)| (i, n)).eq(devices.devices.iter().map(|d| (&d.id, &d.name))) {
        e.names = devices.devices.iter().map(|d| (d.id.clone(), d.name.clone())).collect();
    }
    if let Some(made) = e.job.take() {
        take(e, made, reading);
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
            let wanted: HashSet<u64> = lists.remote.iter().filter_map(|r| r.cover).collect();
            let names = rows.projects.iter().map(|r| (hash(&r.cover_jpeg), &r.cover_jpeg)).filter(|(k, _)| wanted.contains(k)).map(|(k, c)| (k, orbiters_project_sync::pictures::name(c))).collect();
            let folder = if fixture { PathBuf::from(super::state::STAND_IN_PROJECTS) } else { orbiters_core::paths::documents_root().join("Unity") };
            Made { lists, images, names, folder }
        };
        if fixture {
            take(e, make(), reading);
        } else {
            e.job = Job::spawn(ctx, make);
        }
    }
    e.sharp.poll(ctx, cx, fixture, now);
    // A new look at the page: the newest first again.
    if again {
        e.late.clear();
        e.lists.remote.sort_by(newest);
    }
    if let Some((key, on, _)) = &e.switched {
        let agrees = e.rows.as_ref().is_some_and(|r| r.projects.iter().any(|p| p.key == *key && follows(p) == *on));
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
}

/// `reading`: what comes after the cards is in view, and must not move.
fn take(e: &mut State, made: Made, reading: bool) {
    let ids = |l: &Lists| l.remote.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    let (before, now) = (ids(&e.lists), ids(&made.lists));
    e.moved |= before != now;
    if reading {
        e.late.extend(now.into_iter().filter(|id| !before.contains(id)));
    }
    e.known = true;
    e.later.retain(|key| made.lists.links.values().flatten().any(|l| tag(&l.row.key) == *key && matches!(l.row.state, RowState::Confirm { .. })));
    e.lists = made.lists;
    e.images = made.images;
    e.sharp.names = made.names;
    e.folder = made.folder;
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

/// The computer to name for a project that several have: the one it already comes from, else one that is on (one that
/// was stopped or failed after the others), else the one with the newest files.
fn preferred(row: &Row) -> (u8, std::cmp::Reverse<u64>) {
    use Reason::{Busy, Changed, Offline, Paused, SizeUnknown, UnityOpen};
    let rank = match row.state {
        RowState::Available | RowState::Following => 1,
        // Asked for, and it goes on by itself.
        RowState::Error(UnityOpen | Busy | Changed | Offline | Paused | SizeUnknown) if row.requested => 0,
        RowState::Stopped | RowState::Error(_) => 2,
        _ => 0,
    };
    (if rank > 0 && !row.online { rank + 2 } else { rank }, std::cmp::Reverse(row.modified))
}

/// The page's lists: each project once. `order`: the cards of other computers as they are on screen, which keep their
/// places; the new ones come after them.
fn merge(rows: &Snapshot, scan: &[Project], this: &str, order: &[String]) -> Lists {
    let paths: HashMap<String, &PathBuf> = scan.iter().map(|p| (discovery::key(&p.path), &p.path)).collect();
    let find = |path: Option<&PathBuf>| path.and_then(|p| paths.get(&discovery::key(p))).map(|p| (*p).clone());
    let mut lists = Lists::default();
    for (id, path) in &rows.local {
        if let Some(path) = find(Some(path)) {
            if let Some(keeper) = rows.keepers.get(id).filter(|k| *k != this) {
                lists.keepers.insert(path.clone(), keeper.clone());
            }
            lists.here.insert(id.clone(), path);
        }
    }
    let mut groups: HashMap<&str, Vec<&Row>> = HashMap::new();
    for row in &rows.projects {
        let id = row.key.id.as_str();
        if let Some(path) = lists.here.get(id) {
            // Without its picture: this computer has its own.
            let row = Arc::new(Row { cover_jpeg: String::new(), ..row.clone() });
            if let Some(beside) = find(row.conflict.as_ref()).filter(|b| b != path) {
                lists.links.entry(beside).or_default().push(Link { row: row.clone(), kind: LinkKind::Sibling });
            }
            lists.links.entry(path.clone()).or_default().push(Link { row, kind: LinkKind::Same });
            continue;
        }
        // The same files are here, not known as the same project: that folder's card says so, and offers to join the two.
        if matches!(row.state, RowState::Available | RowState::Waiting) || row.requested && matches!(row.state, RowState::Error(_)) {
            let twins: Vec<PathBuf> = row.matching.iter().filter_map(|path| find(Some(path))).collect();
            if !twins.is_empty() {
                let row = Arc::new(Row { cover_jpeg: String::new(), ..row.clone() });
                for path in twins {
                    lists.links.entry(path).or_default().push(Link { row: row.clone(), kind: LinkKind::Twin });
                }
                continue;
            }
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
