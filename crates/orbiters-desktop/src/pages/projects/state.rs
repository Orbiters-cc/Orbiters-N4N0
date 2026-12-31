use orbiters_core::locks::*;
use orbiters_i18n::{mark, tr, tr_n};
use super::thumb_cache;
use crate::pages::{Cx, Job};
use egui::{ColorImage, Id, Rect, TextureHandle};
use orbiters_core::account::Server;
use orbiters_core::slice::Slice;
use orbiters_projects::{
    avatars::Avatar,
    blender,
    discovery::{self, Project, Scan},
    editor, git, hidden, icons, network, setup, size, templates, updates, vpm,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::{Duration, Instant};

pub(super) enum ScanEvent {
    /// The projects hidden from the lists, read before the cached scan.
    /// The hidden projects, and how many of the changes made here were saved when they were read.
    Hidden(BTreeSet<String>, u64),
    Update(Scan),
    Done(Result<Scan, String>),
}
#[derive(Clone, PartialEq)]
pub(super) enum Modal {
    Repos,
    New,
    Avatars,
    ChooseProject(String),
    Setup,
    /// A copy of the project in this folder.
    Duplicate(PathBuf),
    /// A package change that conflicted, and the plan solving it.
    Conflict,
    /// Try on Unity 6, for the project in this folder.
    Unity6(PathBuf),
}
/// The Duplicate dialog's choices: the copy's name and where it goes, Library taken along, and what was found of that
/// place (on a worker, when they change).
#[derive(Default)]
pub(super) struct Dup {
    /// The project measured, with Library or not, and what a copy of it takes.
    pub measured: Option<(PathBuf, bool, Result<size::Need, String>)>,
    pub measure: Job<(PathBuf, bool, Result<size::Need, String>)>,
    pub name: String,
    pub location: String,
    pub library: bool,
    /// The (location, name) last checked: whether that folder exists already, and the room on its disk.
    pub checked: Option<(String, String, bool, Option<size::Room>)>,
    pub check: Job<((String, String, bool, Option<size::Room>), Option<String>)>,
    /// Why no copy can be made at the place last checked (a share, inside another project).
    pub refused: Option<String>,
    /// The folder dialog of its location.
    pub pick: Job<Option<PathBuf>>,
}
pub(super) struct Flow {
    pub project: Project,
    pub avatar: Avatar,
    pub request: Option<String>,
    pub unity_open: bool,
    pub result: Option<setup::ResultFile>,
    pub packages_only: bool,
    /// What the person is told before uploading from this project.
    pub warning: Option<String>,
    pub acknowledged: bool,
    /// Update & upload of a gallery asset the avatar carries (batch 1201 F), rather than adding N4N0.
    pub update: Option<super::gallery_card::ItemUpdate>,
    /// The request as written for Unity: followed look after look (`setup::progress`), taken back by Cancel, asked again.
    pub sent: Option<setup::Request>,
    /// How it stood at the last look (batch 1202: an answer that never came used to be waited for with no end).
    pub progress: Option<setup::Progress>,
    /// When the wait for Unity's answer began (the request written, asked again, or Unity opened for it).
    pub since: Instant,
    /// When the item was first seen on the avatar with no answer of Unity's yet, and whether nothing of the request is left there.
    pub reached: Option<Instant>,
    pub ended: bool,
    /// Unity's own Orbiters server and window, as the request meets them.
    pub unity: super::add_n4n0::Unity,
}
impl Flow {
    /// An Update & upload, or N4N0 being added, that stopped before Unity was asked anything: ended, failed, saying `why` (ST12).
    pub(super) fn stopped(project: Project, avatar: Avatar, update: Option<super::gallery_card::ItemUpdate>, why: String) -> Self {
        let result = setup::ResultFile { schema: 1, id: String::new(), status: setup::Status::Failed, message: why, finished_utc: String::new(), installed: Vec::new(), reason: None, unity_server: None, avatars: Vec::new() };
        Self { project, avatar, request: None, unity_open: false, result: Some(result), packages_only: false, warning: None, acknowledged: false, update, sent: None, progress: None, since: Instant::now(), reached: None, ended: false, unity: Default::default() }
    }

    /// Unity is still being followed for it, or it has not been asked yet: not ended (ST11).
    pub(super) fn in_flight(&self) -> bool {
        self.request.is_some() && self.result.is_none() && !matches!(self.progress, Some(setup::Progress::Reached { .. } | setup::Progress::Gone))
    }
}

pub(super) enum BatchEvent {
    Progress(updates::BatchProgress),
    Done(updates::BatchSummary),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BatchRunning {
    pub index: usize,
    pub total: usize,
    pub current: PathBuf,
    pub current_name: String,
}

pub(super) enum Outcome {
    Changed(String),
    /// A project added to the list or created: its folder, and what to say.
    Added(PathBuf, String),
    Setup(Flow),
    Picked(Option<PathBuf>),
    /// Done, with only this to say (a program opened).
    Said(String),
    /// A project Unity did not open: what is said beside the button.
    NotOpened(Box<super::opening::Note>),
    /// A package change refused for a conflict: the project and the plan making it coherent.
    Conflict(PathBuf, orbiters_projects::coherent::Plan),
}
type ViewResult = Result<(vpm::View, Vec<templates::Template>, Option<git::Repo>), String>;

/// A package's icon, loaded: a picture that fills its tile (solid nearly everywhere) or a mark to frame, and a mark dark
/// enough to need a light tile.
#[derive(Clone)]
pub(super) struct PackageIcon {
    pub tex: TextureHandle,
    pub fills: bool,
    pub dark: bool,
}
impl PackageIcon {
    pub fn load(ctx: &egui::Context, name: &str, image: &icons::Image) -> Self {
        let pixels = ColorImage::from_rgba_unmultiplied([image.size[0] as usize, image.size[1] as usize], &image.rgba);
        // Drawn at a third of their size or less: mipmaps keep them smooth.
        let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
        Self { tex: ctx.load_texture(format!("package-icon-{name}"), pixels, options), fills: image.fills(), dark: image.lightness() < 0.3 }
    }
}
/// Packages whose icons one batch looks for.
const ICON_BATCH: usize = 12;

/// A batch of pictures asked for: the different ones with their sums, the ids whose picture was the same, the errors,
/// the requested versions, and any newly learned `blueprint_id -> author_id` pairs.
/// The waits before a picture that did not load is asked for again by itself; after the last, the page says it.
pub(super) const THUMB_AGAIN: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(6), Duration::from_secs(15)];
/// The wait after one refused for too many requests (429) (60182).
const THUMB_LIMITED: Duration = Duration::from_secs(60);
use crate::controller::vrchat_data::PictureFailure;
pub(super) type ThumbBatch = (HashMap<String, (ColorImage, u64)>, Vec<String>, Vec<(String, PictureFailure)>, HashMap<String, u64>, HashMap<String, String>);

pub struct State {
    pub(super) scan: Slice<Scan>,
    pub(super) started: bool,
    pub(super) fixture: bool,
    pub(super) visit: u64,
    pub(super) device_gallery: u64,
    pub(super) scan_rx: Option<mpsc::Receiver<ScanEvent>>,
    pub(super) ahead: super::ahead::Ahead,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) selected: Option<PathBuf>,
    /// The projects of the person's other computers.
    pub(super) elsewhere: super::elsewhere::State,
    /// What the gallery has after the cards (projects found on the computer, trials being made) was in view last frame.
    pub(super) found_in_view: bool,
    pub(super) panel_serial: u64,
    /// The panel scrolls to its packages, or to Mixer's card, on its next frame (screenshots).
    pub(super) scroll_to_packages: bool,
    pub(super) scroll_to_mixer: bool,
    /// The panel scrolls to its last card, the Git repository's (screenshots).
    pub(super) scroll_to_commits: bool,
    /// The docked panel's width as the person dragged it.
    pub(super) panel_width: Option<f32>,
    /// The sliding panel (narrow windows) is closing.
    pub(super) panel_closing: bool,
    /// Every project found on the computer listed, not the first few.
    pub(super) all_proposals: bool,
    /// Every package the repositories offer listed, not the first few.
    pub(super) all_packages: bool,
    /// The package an action changes (its row shows it working).
    pub(super) busy_package: Option<String>,
    pub(super) view: Slice<vpm::View>,
    pub(super) view_job: Job<ViewResult>,
    /// The selected project's Git repository (its branch, changes, last commits, remote page), when it is one.
    pub(super) git: Option<git::Repo>,
    /// Commits opened to their whole message.
    pub(super) commit_open: HashSet<String>,
    pub(super) templates: Vec<templates::Template>,
    pub(super) catalog: network::Catalog,
    pub(super) catalog_job: Job<network::Catalog>,
    /// The catalog's repositories as the dialog lists them, and what the search finds among them: kept, as it is asked for
    /// every frame ([`Self::set_catalog`]).
    pub(super) suggestions: orbiters_projects::suggestions::Suggestions,
    /// What is typed in the dialog's search.
    pub(super) repo_query: String,
    /// The suggested repository being added, for its card to say so.
    pub(super) repo_adding: Option<String>,
    pub(super) thumbs: HashMap<String, TextureHandle>,
    /// The sum ([`thumb_cache::sum`]) of the picture each texture shows: a picture asked for again changes nothing
    /// when it is the same.
    pub(super) thumb_sums: HashMap<String, u64>,
    /// A picture replaced by a different one: the one before, drawn under the new one while that fades in (the
    /// serial names the fade).
    pub(super) thumb_before: HashMap<String, (TextureHandle, u64)>,
    pub(super) thumb_swaps: u64,
    /// The pictures and known authors kept on this computer by the last window, being read ([`thumb_cache::preload`]).
    pub(super) thumb_preload: Option<mpsc::Receiver<(Vec<thumb_cache::Cached>, HashMap<String, String>)>>,
    /// VRChat user IDs belonging to the person (signed-in session + linked accounts), lowercased.
    pub(super) own_vrchat_ids: HashSet<String>,
    /// Known `blueprint_id -> author_id` pairs, loaded from disk cache and filled from VRChat responses.
    pub(super) authors: HashMap<String, String>,
    /// Blueprint IDs already asked about for their author in the current VRChat session scope.
    authors_asked: HashSet<String>,
    authors_scope: Option<crate::controller::vrchat_data::Scope>,
    authors_job: Job<(Vec<String>, Result<HashMap<String, String>, String>)>,
    authors_retry_at: Option<Instant>,
    /// Pictures asked for (or not to ask for) in this window.
    pub(super) thumb_ids: HashSet<String>,
    /// Pictures that did not load: how many times, and when each is asked for again by itself (a passing network failure
    /// is never shown to the person before [`THUMB_AGAIN`] ran out).
    pub(super) thumb_retry: HashMap<String, (usize, Instant)>,
    /// The pictures the running `thumb_job` asks for.
    thumb_asking: Vec<String>,
    pub(super) thumb_versions: Arc<Mutex<HashMap<String, u64>>>,
    thumb_preload_waited: bool,
    /// The preload was started.
    thumb_warmed: bool,
    /// Pictures checked less than [`thumb_cache::FRESH`] ago: never asked for again meanwhile, whatever the account,
    /// VRChat session or update (only Refresh asks for them).
    pub(super) thumb_fresh: HashSet<String>,
    /// Pictures shown from this computer's copy: drawn at once, without the fade of a picture arriving.
    pub(super) thumb_instant: HashSet<String>,
    pub(super) thumbnail_environment: Option<crate::controller::vrchat_data::Scope>,
    /// When the account or its session changed while the page was there.
    account_changed: Option<Instant>,
    pub(super) thumb_job: Job<Result<ThumbBatch, String>>,
    /// Package icons by package name: those looked for (once each), the batch looking, and the packages whose rows
    /// were drawn since the last look (only those are looked for).
    pub(super) icons: HashMap<String, PackageIcon>,
    pub(super) icons_asked: HashSet<String>,
    pub(super) icon_job: Job<Vec<(String, Option<icons::Image>)>>,
    pub(super) icons_wanted: Vec<String>,
    /// Repositories' icons by listing URL, as packages' (their website's icon, or the logo Orbiters keeps).
    pub(super) repo_icons: HashMap<String, PackageIcon>,
    pub(super) repo_icons_asked: HashSet<String>,
    pub(super) repo_icon_job: Job<Vec<(String, Option<icons::Image>)>>,
    pub(super) repo_icons_wanted: Vec<String>,
    /// Creator Companion's template covers by file, and their loading.
    pub(super) banners: HashMap<PathBuf, TextureHandle>,
    pub(super) banner_job: Job<Vec<(PathBuf, Option<ColorImage>)>>,
    banners_loaded: bool,
    /// Mixer's card tells what Mixer adds.
    pub(super) mixer_info: bool,
    pub(super) modal: Option<Modal>,
    /// The dialog's serial (a new one for each dialog opened) and what it grew out of.
    pub(super) modal_serial: u64,
    pub(super) modal_origin: Rect,
    /// The colour of what the dialog grew out of.
    pub(super) modal_fill: egui::Color32,
    /// Bumped each time the panel shows another project (its cards crossfade).
    pub(super) switches: u64,
    /// Where the page's controls were drawn last frame (dialogs grow out of them; screenshots open them there).
    pub(super) anchors: HashMap<String, Rect>,
    /// The copy of the avatar picked in the project choice: its project and scene.
    pub(super) choice: Option<(PathBuf, String)>,
    /// What is being set up while the installation runs: the project's and the avatar's names, and N4N0 or My
    /// Avatar only.
    pub(super) pending: Option<(String, String, bool)>,
    /// A project added or created, opened once the scan lists it.
    pub(super) reveal: Option<PathBuf>,
    pub(super) flow: Option<Flow>,
    pub(super) result_job: Job<Result<(String, setup::Progress, bool), String>>,
    pub(super) ack_job: Job<Result<(), String>>,
    pub(super) result_at: Option<Instant>,
    pub(super) action: Job<Result<Outcome, String>>,
    pub(super) action_label: String,
    /// The running action adds repositories (the missing packages card shows its Retry busy meanwhile).
    pub(super) adding_repositories: bool,
    /// The shown project's disk and Unity's log, looked at on a thread while its panel shows, and the last look.
    pub(super) storage_watch: crate::pages::Watch<PathBuf, super::storage_card::Seen>,
    pub(super) storage_health: Option<(PathBuf, orbiters_projects::storage::Health)>,
    pub(super) storage: super::storage_card::Storage,
    /// Screenshots: a real run's Move to <disk> (the Library's move) was pressed.
    pub(super) stage_repair_started: bool,
    pub(super) error: Option<String>,
    /// Open in Unity: what it came to, and the editor being installed (`opening`).
    pub(super) opening: super::opening::Opening,
    pub(super) query: String,
    pub(super) package_query: String,
    pub(super) prerelease: bool,
    pub(super) repo_url: String,
    pub(super) repo_headers: String,
    pub(super) new_name: String,
    pub(super) new_location: String,
    /// Why no new project can be made at (location, name), as looked at on a worker.
    pub(super) new_place: Job<((String, String), Option<String>)>,
    pub(super) new_refused: Option<((String, String), Option<String>)>,
    pub(super) new_unity: String,
    pub(super) template_index: usize,
    pub(super) duplicate: bool,
    pub(super) duplicate_index: usize,
    pub(super) copy_cancel: Arc<AtomicBool>,
    pub(super) copy_progress: templates::SharedProgress,
    pub(super) preselected: Option<String>,
    /// The add dialog asked for from the camera's "Add N4N0 to my avatar" (batch 1209), with the avatar worn then: only that one is
    /// selected for the person (when a listed project holds it), never the list's first, so that with no match they choose. Until the
    /// dialog closes.
    pub(super) asked_add: Option<Option<String>>,
    /// Screenshots: a scan, the packages' reading or an action shown as running.
    pub(super) fixture_scanning: bool,
    pub(super) fixture_view_loading: bool,
    pub(super) fixture_action: Option<String>,
    /// Screenshots: avatar pictures, package icons and template covers that arrive later (they fade in).
    pub(super) fixture_later: HashMap<String, TextureHandle>,
    /// The selected project's 3D preview and the window it grows into.
    pub(super) preview: super::preview::Previews,
    pub(super) fixture_icons_later: HashMap<String, PackageIcon>,
    /// Screenshots (`projects-icons-live`): the stand-in packages' icons looked for for real (cache, then network).
    pub(super) fixture_live_icons: bool,
    pub(super) fixture_banners_later: HashMap<PathBuf, TextureHandle>,
    pub(super) fixture_repo_icons_later: HashMap<String, PackageIcon>,
    /// Screenshots (`projects-revisit`): the pictures asked for again after the page's second visit, the same but one.
    pub(super) fixture_arrivals: Vec<(String, TextureHandle, u64)>,
    /// Projects hidden from the lists ([`hidden`], by [`discovery::key`] of their folder), how many changes were made
    /// to it here and how many of them are saved (a list read before one was never replaces it), and whether the lists show
    /// them anyway, dimmed and marked.
    pub(super) hidden: BTreeSet<String>,
    pub(super) hidden_changes: u64,
    pub(super) hidden_saved: Arc<std::sync::atomic::AtomicU64>,
    pub(super) show_hidden: bool,
    /// Projects kept up to date by themselves (`kept`).
    pub(super) kept: super::kept::Kept,
    /// Projects' sizes on disk as last measured ([`size`]), the projects looked up since the page opened, the lookup
    /// and the walk running (one project at a time) and its cancel.
    pub(super) sizes: HashMap<PathBuf, size::Size>,
    pub(super) sizes_asked: HashSet<PathBuf>,
    pub(super) size_lookup: Job<(PathBuf, size::Lookup)>,
    pub(super) size_walk: Job<(PathBuf, anyhow::Result<size::Size>)>,
    pub(super) size_waiting: Vec<PathBuf>,
    pub(super) size_cancel: Arc<AtomicBool>,
    /// The Duplicate dialog's choices.
    pub(super) dup: Dup,
    /// The selected project's Blender files ([`blender`]), read when it is opened, and for which project.
    pub(super) links: Vec<blender::Link>,
    pub(super) links_of: Option<PathBuf>,
    pub(super) links_job: Job<(PathBuf, Vec<blender::Link>)>,
    /// World projects' worlds as this computer has them (the captures recorded and the pictures taken there), read
    /// once per visit and library change, for the Worlds card.
    pub(super) here: HashMap<String, super::world_card::Here>,
    pub(super) here_key: Option<(u64, PathBuf, u64)>,
    pub(super) here_job: Job<HashMap<String, super::world_card::Here>>,
    /// Pictures picked to add to a world (the file dialog runs on a worker): the world's ID and name, and the files.
    pub(super) pick_job: Job<Option<(String, String, Vec<PathBuf>)>>,
    /// The Orbiters identity's epoch shown as the pictures were asked for.
    pub(super) pick_for: u64,
    /// Uploads handed to the tray service, by world: when, and what (shown as starting until the service lists them).
    pub(super) handed: HashMap<String, (f64, crate::state::UploadKind)>,
    /// The visit Orbiters was last asked what this member added to its Map explorer.
    pub(super) maps_visit: Option<u64>,
    /// Screenshots: what this member added on Orbiters, and the uploads, instead of the controller's.
    pub(super) fixture_maps: Option<crate::state::MapsMine>,
    pub(super) fixture_uploads: Vec<crate::state::UploadStatus>,
    /// Screenshots: the cards kept scrolled down by this much (under the header's blur).
    pub(super) scroll_gallery: Option<f32>,
    /// The member's avatars and worlds whose pictures can be changed on VRChat from their thumbnails.
    pub(super) vrchat_pictures: super::vrchat_picture::Pictures,
    /// Open avatar thumbnail photoshoot studio modal (batch or attached Unity worker).
    pub(super) photoshoot: super::photoshoot::Photoshoot,
    /// The selected project's package updates (for releases and with pre-releases) and the check running.
    pub(super) updates: Option<(PathBuf, updates::Check)>,
    /// Orbiters' own listings asked again (while Unity projects is shown, and at once when Orbiters' event stream says
    /// one changed): when last, and the look running (`vpm::refresh_orbiters`).
    pub(super) ours_checked: Option<Instant>,
    pub(super) ours_job: Job<Result<bool, String>>,
    /// The count of changed listings the event stream brought, last seen (`Snapshot::listings_changed`).
    pub(super) listings_seen: Option<u64>,
    pub(super) refresh_updates: super::refresh_updates::Refresh,
    /// The asset (avatar, asset) whose release notes are shown whole.
    pub(super) gallery_unfolded: Option<(String, u64)>,
    /// Avatar asset updates shared by every project's card and panel.
    pub(super) asset_looks: HashMap<PathBuf, super::gallery_card::Look>,
    /// Whether each avatar of the shown project carries N4N0 (batch 1203), the look reading it, and when it was taken.
    pub(super) n4n0_on: Option<(PathBuf, HashMap<String, orbiters_projects::gallery_updates::N4n0On>)>,
    pub(super) n4n0_job: Job<(PathBuf, HashMap<String, orbiters_projects::gallery_updates::N4n0On>)>,
    pub(super) n4n0_checked: Option<(PathBuf, Instant)>,
    /// Update & upload under way, before its flow exists.
    pub(super) pending_update: Option<super::gallery_card::ItemUpdate>,
    /// Its project and avatar, so that a failure before the flow exists still has one to say it (ST12).
    pub(super) pending_update_for: Option<(Project, Avatar)>,
    /// N4N0 (or My Avatar) being put in, before its flow exists: said, and gone on with, if it stops there.
    pub(super) pending_add: Option<super::waiting::Work>,
    /// Package work pressed while something ran, and what could not be done (`waiting`).
    pub(super) line: super::waiting::Line,
    pub(super) updates_job: Job<(PathBuf, Result<updates::Check, String>)>,
    /// The repositories last downloaded again for the update check (once a window, then every half hour).
    pub(super) repos_checked: Option<Instant>,
    /// The view being read is that periodic look: its failure is not shown (the cached view stays).
    pub(super) view_quiet: bool,
    /// Update all's plan opened, waiting for its confirmation.
    pub(super) plan_open: bool,
    /// The package change last started: retried once the missing packages' repositories are added.
    pub(super) last_change: Option<(PathBuf, vpm::Change)>,
    /// Packages a project needs that no repository lists: the error card with "Add their repositories".
    pub(super) missing: Option<super::missing_card::Card>,
    /// Each project's Unity editor, and since when Unity's save question was answered.
    pub(super) sessions: HashMap<PathBuf, (editor::Session, Option<Instant>)>,
    /// The editors as a look at the processes sees them, by project, taken on a thread while the page shows; and when
    /// a look was last taken in.
    pub(super) editors: crate::pages::Watch<u64, super::unity_session::Looks>,
    /// What each project's editor is doing as it opens: still opening, or stuck there (`orbiters_projects::starting`).
    pub(super) verdicts: HashMap<PathBuf, orbiters_projects::starting::Verdict>,
    /// Close Unity and open again, for an editor stuck while opening (not the page's one action: a package change may be waiting
    /// for that very editor).
    pub(super) stuck_fix: Job<(PathBuf, Result<(), String>)>,
    /// Screenshots: a wait as a package change or Open in Unity has it.
    pub(super) fixture_waiting: Option<orbiters_projects::starting::Waiting>,
    pub(super) editors_at: Option<Instant>,
    /// Show, Save & Exit or Kill running (not the page's one action: Unity may be asked while packages change).
    pub(super) editor_action: Job<Result<(), String>>,
    /// The project whose Kill waits for its confirmation.
    pub(super) kill_confirm: Option<PathBuf>,
    /// The conflict dialog's plan.
    pub(super) conflict: Option<super::conflict::View>,
    /// The Orbiters server the window uses (where missing packages are looked up), from the last frame.
    pub(super) server_now: Option<Server>,
    /// The tray service's count of changes the VRChat bridge made to projects, as last seen: a new one looks again.
    pub(super) bridge_changes: Option<u64>,
    /// Where each row of "Your projects" and of "Found on this computer" stands while a scan runs (PROJECTS-18).
    pub(super) places: [std::collections::HashMap<PathBuf, usize>; 2],
    /// Each card's and row's place in the gallery this frame (its layout place, before any spring), in screen points.
    pub(super) row_places: Vec<(PathBuf, egui::Rect)>,
    /// How many of them this frame placed so far ([`State::place_row`]).
    pub(super) rows_placed: usize,
    /// The first project in view and its place in the gallery's content, kept while a scan adds rows (verifier, point 8).
    pub(super) scroll_anchor: Option<(PathBuf, f32)>,
    /// A one-time scroll that keeps that project where it was.
    pub(super) scroll_fix: Option<f32>,
    /// Until when (egui's clock) that is done: a little longer than the scan, for its final sort and the banners it leaves.
    pub(super) anchored_until: f64,
    /// VRChat's move to Unity 6: standings, trials, editors, the Try on Unity 6 sheet (`unity6`).
    pub(super) u6: super::unity6::U6,
    /// Counts the scan's updates taken in (what depends on the list of projects is rebuilt only when it changes).
    pub(super) scan_serial: u64,
    /// Sequential batch "Update all" across projects with package updates.
    pub(super) batch_rx: Option<mpsc::Receiver<BatchEvent>>,
    pub(super) batch_running: Option<BatchRunning>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            scan: Slice::new(Scan::default()),
            started: false,
            fixture: false,
            visit: 0,
            device_gallery: 0,
            scan_rx: None,
            ahead: Default::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            selected: None,
            elsewhere: Default::default(),
            found_in_view: false,
            panel_serial: 0,
            scroll_to_packages: false,
            scroll_to_mixer: false,
            scroll_to_commits: false,
            panel_width: None,
            panel_closing: false,
            all_proposals: false,
            all_packages: false,
            busy_package: None,
            view: Slice::new(vpm::View::default()),
            view_job: Job::default(),
            git: None,
            commit_open: HashSet::new(),
            templates: vec![],
            catalog: network::Catalog::default(),
            catalog_job: Job::default(),
            suggestions: Default::default(),
            repo_query: String::new(),
            repo_adding: None,
            thumbs: HashMap::new(),
            thumb_sums: HashMap::new(),
            thumb_before: HashMap::new(),
            thumb_swaps: 0,
            // Read at the window's start, so that the page's first visit shows them; never in unit tests.
            thumb_preload: None,
            own_vrchat_ids: HashSet::new(),
            authors: HashMap::new(),
            authors_asked: HashSet::new(),
            authors_scope: None,
            authors_job: Job::default(),
            authors_retry_at: None,
            thumb_warmed: false,
            thumb_ids: HashSet::new(),
            thumb_retry: HashMap::new(),
            thumb_asking: Vec::new(),
            thumb_versions: Arc::default(),
            thumb_preload_waited: false,
            thumb_fresh: HashSet::new(),
            thumb_instant: HashSet::new(),
            thumbnail_environment: None,
            account_changed: None,
            thumb_job: Job::default(),
            icons: HashMap::new(),
            icons_asked: HashSet::new(),
            icon_job: Job::default(),
            icons_wanted: vec![],
            repo_icons: HashMap::new(),
            repo_icons_asked: HashSet::new(),
            repo_icon_job: Job::default(),
            repo_icons_wanted: vec![],
            banners: HashMap::new(),
            banner_job: Job::default(),
            banners_loaded: false,
            mixer_info: false,
            modal: None,
            modal_serial: 0,
            modal_origin: Rect::NOTHING,
            modal_fill: orbiters_ui::theme::surface_strong(),
            switches: 0,
            anchors: HashMap::new(),
            choice: None,
            pending: None,
            reveal: None,
            flow: None,
            result_job: Job::default(),
            ack_job: Job::default(),
            result_at: None,
            action: Job::default(),
            action_label: String::new(),
            adding_repositories: false,
            storage_watch: Default::default(),
            storage_health: None,
            storage: Default::default(),
            stage_repair_started: false,
            error: None,
            opening: Default::default(),
            query: String::new(),
            package_query: String::new(),
            prerelease: false,
            repo_url: String::new(),
            repo_headers: String::new(),
            new_name: String::new(),
            new_location: String::new(),
            new_place: Job::default(),
            new_refused: None,
            new_unity: String::new(),
            template_index: 0,
            duplicate: false,
            duplicate_index: 0,
            copy_cancel: Arc::new(AtomicBool::new(false)),
            copy_progress: Arc::new(Mutex::default()),
            preselected: None,
            asked_add: None,
            fixture_scanning: false,
            fixture_view_loading: false,
            fixture_action: None,
            fixture_later: HashMap::new(),
            preview: Default::default(),
            fixture_icons_later: HashMap::new(),
            fixture_live_icons: false,
            fixture_banners_later: HashMap::new(),
            fixture_repo_icons_later: HashMap::new(),
            fixture_arrivals: vec![],
            hidden: BTreeSet::new(),
            hidden_changes: 0,
            hidden_saved: Arc::default(),
            show_hidden: false,
            kept: Default::default(),
            sizes: HashMap::new(),
            sizes_asked: HashSet::new(),
            size_lookup: Job::default(),
            size_walk: Job::default(),
            size_waiting: vec![],
            size_cancel: Arc::new(AtomicBool::new(false)),
            dup: Dup::default(),
            links: vec![],
            links_of: None,
            links_job: Job::default(),
            here: HashMap::new(),
            here_key: None,
            here_job: Job::default(),
            pick_job: Job::default(),
            pick_for: 0,
            handed: HashMap::new(),
            maps_visit: None,
            fixture_maps: None,
            fixture_uploads: vec![],
            scroll_gallery: None,
            vrchat_pictures: Default::default(),
            photoshoot: Default::default(),
            updates: None,
            ours_checked: None,
            ours_job: Job::default(),
            listings_seen: None,
            gallery_unfolded: None,
            refresh_updates: Default::default(),
            asset_looks: HashMap::new(),
            n4n0_on: None,
            n4n0_job: Job::default(),
            n4n0_checked: None,
            pending_update: None,
            pending_update_for: None,
            pending_add: None,
            line: Default::default(),
            updates_job: Job::default(),
            repos_checked: None,
            view_quiet: false,
            plan_open: false,
            last_change: None,
            missing: None,
            sessions: HashMap::new(),
            editors: Default::default(),
            verdicts: HashMap::new(),
            stuck_fix: Job::default(),
            fixture_waiting: None,
            editors_at: None,
            editor_action: Job::default(),
            kill_confirm: None,
            conflict: None,
            server_now: None,
            bridge_changes: None,
            places: Default::default(),
            row_places: vec![],
            rows_placed: 0,
            scroll_anchor: None,
            scroll_fix: None,
            anchored_until: 0.0,
            u6: Default::default(),
            scan_serial: 0,
            batch_rx: None,
            batch_running: None,
        }
    }
}
impl Drop for State {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.copy_cancel.store(true, Ordering::Relaxed);
        self.size_cancel.store(true, Ordering::Relaxed);
        self.photoshoot.close_now();
        if let Some(run) = &self.u6.run {
            run.cancel.store(true, Ordering::Relaxed);
        }
    }
}
/// Mixer's package, from the Orbiters repository.
pub(super) const MIXER: &str = "orbiters.mixer";
/// Mixer's presentation on the website.
pub(super) const MIXER_PAGE: &str = "https://orbiters.cc/mixer";
/// How often the repositories are downloaded again while a project is shown.
const REPOS_EVERY: Duration = Duration::from_secs(30 * 60);
/// How long the page's first frame waits for the pictures kept from the last window, at most.
const PRELOAD_WAIT: Duration = Duration::from_millis(250);

pub(super) fn server(cx: &Cx) -> Server {
    if cx.snap.account.development {
        Server::Development
    } else {
        Server::Production
    }
}
impl State {
    pub fn busy(&self) -> bool {
        self.busy_now()
    }

    /// The thumbnail studio has something unsaved or being saved: it stays, pointing at its Save and Discard, and the window
    /// must not close or quit (ST04). Returns whether it refused.
    pub fn studio_refuses_leave(&mut self, ctx: &egui::Context) -> bool {
        self.photoshoot.refuse_leave(ctx)
    }

    /// The thumbnail studio holds something that is not saved.
    pub fn studio_unsaved(&self) -> bool {
        self.photoshoot.unsaved()
    }

    /// A dialog of the page is open (`crate::window_rest`).
    pub fn holds(&self) -> bool {
        self.modal.is_some() || self.photoshoot.is_open()
    }

    fn busy_now(&self) -> bool {
        self.scan_rx.is_some() || self.view_job.running() || self.thumb_job.running()
    }
    /// Looking for projects on the computer.
    pub(super) fn scanning(&self) -> bool {
        self.scan_rx.is_some() || self.fixture_scanning
    }
    /// Reading the selected project's packages and the repositories.
    pub(super) fn view_loading(&self) -> bool {
        self.view_job.running() || self.fixture_view_loading
    }
    /// An action runs (one at a time): what it says it does.
    pub(super) fn acting(&self) -> Option<&str> {
        if self.action.running() {
            Some(self.action_label.as_str())
        } else {
            self.fixture_action.as_deref()
        }
    }
    pub(super) fn running(&self) -> bool {
        self.acting().is_some() || self.batch_running.is_some()
    }

    /// Whether `path` has at least one non-SDK package update that "Update all" can apply.
    pub(super) fn has_batch_update(&self, path: &std::path::Path) -> bool {
        self.updates_of(path)
            .filter(|_| self.selected.as_ref().is_some_and(|s| s == path))
            .map_or_else(|| self.refresh_updates.batch_packages(path), |u| !u.all.targets.is_empty())
    }

    /// Registered, non-missing, non-hidden projects in `projects` that have package updates ready for "Update all".
    pub(super) fn batch_updatable(&self, projects: &[&Project]) -> Vec<(PathBuf, String)> {
        projects
            .iter()
            .filter(|p| p.registered && !p.missing && !self.is_hidden(&p.path) && self.has_batch_update(&p.path))
            .map(|p| (p.path.clone(), p.name.clone()))
            .collect()
    }

    /// Update all in each project of `targets`: now, or in its turn when something else runs (`waiting`).
    pub(super) fn start_update_all(&mut self, ctx: &egui::Context, targets: Vec<(PathBuf, String)>) {
        if !targets.is_empty() {
            self.ask_work(ctx, super::waiting::Work::Updates(targets));
        }
    }

    /// Updates all projects in `targets` sequentially through `updates::apply_all`, respecting project locks and
    /// reporting live per-project progress. Each project's plan is made there, on its packages as they are then.
    pub(super) fn run_update_all(&mut self, ctx: &egui::Context, targets: Vec<(PathBuf, String)>) {
        self.error = None;
        self.plan_open = false;
        self.batch_running = Some(BatchRunning {
            index: 1,
            total: targets.len(),
            current: targets[0].0.clone(),
            current_name: targets[0].1.clone(),
        });
        ctx.request_repaint();
        if self.fixture {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.batch_rx = Some(rx);
        let prerelease = self.prerelease;
        let ctx = ctx.clone();
        let working = super::super::Working::begin();
        std::thread::Builder::new()
            .name("projects-update-all".into()) // i18n: not shown (thread name)
            .spawn(move || {
                let _working = working;
                let summary = match orbiters_projects::runtime() {
                    Ok(rt) => rt.block_on(updates::apply_all(&orbiters_projects::vcc_dir(), &targets, prerelease, |progress| {
                        let _ = tx.send(BatchEvent::Progress(progress));
                        orbiters_ui::anim::wake(&ctx);
                    })),
                    Err(e) => updates::BatchSummary {
                        updated: 0,
                        skipped: 0,
                        failed: targets.iter().map(|(path, name)| updates::Failed { path: path.clone(), name: name.clone(), why: format!("{e:#}") }).collect(),
                        left: vec![],
                    },
                };
                let _ = tx.send(BatchEvent::Done(summary));
                orbiters_ui::anim::wake(&ctx);
            })
            .ok();
    }

    fn poll_batch_update(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        let Some(rx) = self.batch_rx.as_ref() else { return };
        let mut done = None;
        while let Ok(event) = rx.try_recv() {
            match event {
                BatchEvent::Progress(p) => {
                    self.batch_running = Some(BatchRunning {
                        index: p.index,
                        total: p.total,
                        current: p.path,
                        current_name: p.name,
                    });
                }
                BatchEvent::Done(summary) => {
                    done = Some(summary);
                }
            }
        }
        if let Some(summary) = done {
            self.batch_rx = None;
            self.batch_running = None;
            self.updates_old();
            self.load_view(ctx, false);
            self.refresh(ctx, false);
            if summary.updated > 0 {
                cx.toasts.push(
                    ctx,
                    orbiters_ui::toast::Kind::Success,
                    tr_n("Updated packages in {count} project", "Updated packages in {count} projects", summary.updated as u64),
                );
            } else if summary.failed.is_empty() && summary.left.is_empty() {
                cx.toasts.push(ctx, orbiters_ui::toast::Kind::Info, tr("Projects are already up to date"));
            }
            if let Some(f) = summary.failed.first() {
                cx.toasts.push(ctx, orbiters_ui::toast::Kind::Error, tr!("{name}: not everything was updated", name = f.name));
            }
            self.updates_ended(&summary);
        }
    }
    /// The open dialog's id.
    pub(super) fn dialog_id(&self) -> Id {
        Id::unique(("unity-project-dialog", self.modal_serial))
    }
    /// Opens `modal`, growing out of `origin`; a dialog already open (and not closing) changes its contents instead.
    pub(super) fn open_modal(&mut self, ctx: &egui::Context, modal: Modal, origin: Rect) {
        let open = self.modal.is_some() && !orbiters_ui::dialog::is_closing(ctx, self.dialog_id());
        if !open {
            self.modal_serial += 1;
            self.modal_origin =
                if origin.is_finite() && origin.is_positive() { origin } else { Rect::from_center_size(ctx.content_rect().center(), egui::vec2(160.0, 48.0)) };
        }
        if !open && modal == Modal::Repos {
            self.repo_query.clear();
        }
        self.modal = Some(modal);
    }
    /// Starts closing the open dialog (it is dropped once its morph back ended).
    pub(super) fn close_modal(&self, ctx: &egui::Context) {
        if self.modal.is_some() {
            orbiters_ui::dialog::close(ctx, self.dialog_id());
        }
    }
    /// Where the control `name` was drawn last frame, if it was.
    pub(super) fn anchor(&self, name: &str) -> Rect {
        self.anchors.get(name).copied().unwrap_or(Rect::NOTHING)
    }
    /// The frame's next row or card is `path`'s, at `rect`: the same ones as the frame before, most of the time, whose
    /// paths are kept.
    pub(super) fn place_row(&mut self, path: &std::path::Path, rect: egui::Rect) {
        match self.row_places.get_mut(self.rows_placed) {
            Some((was, at)) => {
                if was.as_path() != path {
                    *was = path.to_path_buf();
                }
                *at = rect;
            }
            None => self.row_places.push((path.to_path_buf(), rect)),
        }
        self.rows_placed += 1;
    }
    /// Starts reading the pictures the last window kept, once (every core decodes them: not beside the window's first
    /// frame, where the page's making started it).
    pub fn warm(&mut self) {
        if !std::mem::replace(&mut self.thumb_warmed, true) && !cfg!(test) {
            self.thumb_preload = Some(thumb_cache::preload());
        }
    }
    pub(super) fn ensure(&mut self, ctx: &egui::Context) {
        self.warm();
        if !self.banners_loaded && !self.templates.is_empty() {
            self.load_banners(ctx);
        }
        if !self.started {
            self.started = true;
            self.refresh(ctx, false);
            self.load_view(ctx, false);
        }
    }

    #[cfg(test)]
    pub(crate) fn put_thumb_for_test(&mut self, id: String, tex: TextureHandle, sum: u64) {
        self.put_thumb(id, tex, sum);
    }

    /// Whether Unity Projects holds decoded GPU textures or 3D preview buffers that can be released while unseen.
    pub fn has_unseen_textures(&self) -> bool {
        !self.fixture
            && !self.photoshoot.is_open()
            && (!self.thumbs.is_empty()
                || !self.thumb_before.is_empty()
                || !self.banners.is_empty()
                || !self.icons.is_empty()
                || !self.repo_icons.is_empty()
                || self.elsewhere.has_textures()
                || self.preview.has_unseen_cache())
    }

    /// Releases decoded GPU textures and 3D preview caches held by Unity Projects after [`crate::app::UNSEEN_FOR`] away
    /// from the page or when the window is backgrounded. Disk-cached avatar thumbnails, icons, and template covers
    /// reload cleanly on the next visit.
    pub fn let_go_of_unseen_textures(&mut self) -> bool {
        if !self.has_unseen_textures() {
            return false;
        }
        self.let_go_of_pictures();
        self.preview.release_unseen();
        true
    }

    /// [`Self::let_go_of_unseen_textures`] of a window nobody sees, whatever it has open: the page is as it was left when it is back, its 3D
    /// preview turned as it was.
    pub fn rest_unseen(&mut self) -> bool {
        if self.fixture || self.photoshoot.is_open() {
            return false;
        }
        let mut shed = self.has_unseen_textures();
        shed |= self.preview.rest_unseen();
        if shed {
            self.let_go_of_pictures();
        }
        shed
    }

    fn let_go_of_pictures(&mut self) {
        self.thumbs.clear();
        self.thumbs.shrink_to_fit();
        self.thumb_sums.clear();
        self.thumb_sums.shrink_to_fit();
        self.thumb_before.clear();
        self.thumb_before.shrink_to_fit();
        self.banners.clear();
        self.banners.shrink_to_fit();
        self.icons.clear();
        self.icons.shrink_to_fit();
        self.icons_asked.clear();
        self.repo_icons.clear();
        self.repo_icons.shrink_to_fit();
        self.repo_icons_asked.clear();
        self.elsewhere.let_go();
        self.thumb_warmed = false;
        self.thumb_preload = None;
        self.thumb_preload_waited = false;
        self.banners_loaded = false;
    }
    pub(super) fn refresh(&mut self, ctx: &egui::Context, force: bool) {
        if self.fixture {
            return;
        }
        if force {
            self.refresh_updates.invalidate();
            self.ours_checked = None;
        }
        self.cancel.store(true, Ordering::Relaxed);
        self.ahead.stop();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.scan_rx = Some(rx);
        let ctx = ctx.clone();
        // The window's first look shows the projects the last one knew at once (a small file), so their covers are
        // there on the first frame; the scan then goes on from them.
        if self.scan.projects.is_empty() {
            self.scan = Slice::new(discovery::cached());
        }
        // A revisit must not replace live discoveries with an older (or temporarily unreadable) disk snapshot.
        let retained = (!self.scan.projects.is_empty()).then(|| (*self.scan).clone());
        // Work of the window (it writes the projects' list it keeps): the window does not close to the tray meanwhile.
        let working = super::super::Working::begin();
        let hidden_saved = self.hidden_saved.clone();
        std::thread::spawn(move || {
            let _working = working;
            let saved = hidden_saved.load(Ordering::SeqCst);
            let _ = tx.send(ScanEvent::Hidden(hidden::load(), saved));
            let scan = retained.unwrap_or_else(discovery::cached);
            let _ = tx.send(ScanEvent::Update(scan.clone()));
            ctx.request_repaint();
            let result = discovery::discover(scan, force, &cancel, |s| {
                let _ = tx.send(ScanEvent::Update(s.clone()));
                orbiters_ui::anim::wake(&ctx);
            })
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(ScanEvent::Done(result));
            ctx.request_repaint();
        });
    }
    pub(super) fn load_view(&mut self, ctx: &egui::Context, refresh: bool) {
        if self.fixture {
            return;
        }
        self.view_quiet = false;
        let path = self.selected.clone();
        self.view_job = Job::spawn(ctx, move || {
            let root = orbiters_projects::vcc_dir();
            let view = orbiters_projects::runtime().and_then(|rt| rt.block_on(vpm::view(&root, path.as_deref(), refresh))).map_err(|e| format!("{e:#}"))?;
            let repo = path.as_deref().and_then(git::read);
            Ok((view, templates::list(&root), repo))
        });
    }
    /// A project a card of N4N0's answers asked for (batch 1129 I): its pane, and (`unity`) Open in Unity as the pane's own
    /// button does, with its refusals. One the tab does not list is not opened.
    pub fn open_from_n4n0(&mut self, ctx: &egui::Context, path: PathBuf, unity: bool) {
        let Some(project) = self.scan.projects.iter().find(|p| orbiters_projects::discovery::same(&p.path, &path)).cloned() else { return };
        self.open(ctx, project.path.clone());
        if unity {
            self.open_unity(ctx, &project, false);
        }
    }

    pub(super) fn open(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.selected.as_ref() == Some(&path) && !self.panel_closing {
            return;
        }
        // A panel already on screen changes its project (no slide); a closed one slides in again.
        let elsewhere = self.elsewhere.selected.take().is_some();
        if (self.selected.is_none() && !elsewhere) || self.panel_closing {
            self.panel_serial += 1;
        }
        self.selected = Some(path);
        self.switches += 1;
        self.panel_closing = false;
        self.scroll_to_packages = false;
        self.plan_open = false;
        self.u6.unfolded = None;
        if !self.fixture {
            self.view.packages.clear();
            self.git = None;
            self.links.clear();
            self.links_of = None;
        }
        self.load_view(ctx, false);
        self.load_links(ctx);
    }
    /// Checks the selected project's packages for updates (after each look at its packages).
    fn check_updates(&mut self, ctx: &egui::Context) {
        if self.fixture {
            return;
        }
        let Some(path) = self.selected.clone() else { return };
        self.updates_job = Job::spawn(ctx, move || {
            let r = orbiters_projects::runtime()
                .and_then(|rt| rt.block_on(updates::check(&orbiters_projects::vcc_dir(), &path)))
                .map_err(|e| format!("{e:#}"));
            (path, r)
        });
    }
    fn poll_updates(&mut self, ctx: &egui::Context) {
        if let Some((path, result)) = self.updates_job.take() {
            match result {
                Ok(check) => self.updates = Some((path, check)),
                // A project that cannot be read now (moved, its manifest broken) shows no update.
                Err(_) => self.updates = None,
            }
        }
        // The repositories downloaded again once a window and every half hour while a project is shown, so new
        // versions show without Refresh; the check follows the view that brings them.
        let live = orbiters_ui::anim::is_live(ctx);
        if live
            && !self.fixture
            && self.selected.is_some()
            && !self.running()
            && !self.view_job.running()
            && !self.updates_job.running()
            && self.repos_checked.is_none_or(|t| t.elapsed() > REPOS_EVERY)
        {
            self.repos_checked = Some(Instant::now());
            self.load_view(ctx, true);
            self.view_quiet = true;
        }
        // The half hour is the clock's alone to bring: a frame then, while a project is shown and while it is still
        // to come. Once it is past and something above stands in the way (an action, a look at the packages, a check
        // for updates), no frame is asked for: each of those wakes the page when it ends, and the download starts on
        // that frame. Asked for with a floor, the page drew twenty frames a second for as long as the job took.
        if let (true, false, Some(_), Some(checked)) = (live, self.fixture, &self.selected, self.repos_checked) {
            crate::pages::frame_in(ctx, REPOS_EVERY.saturating_sub(checked.elapsed()).as_secs_f64());
        }
    }
    /// The selected project's updates, with pre-releases when the switch is on.
    pub(super) fn updates_of(&self, path: &std::path::Path) -> Option<&updates::Updates> {
        self.updates.as_ref().filter(|(p, _)| p == path).map(|(_, c)| c.get(self.prerelease))
    }
    /// The server's catalog arrived: it replaces the suggestions and what was found among them.
    pub(super) fn set_catalog(&mut self, catalog: network::Catalog) {
        self.suggestions = orbiters_projects::suggestions::Suggestions::new(&catalog);
        // What is being looked at stays: this is not a new search.
        self.suggestions.set_query(&self.repo_query);
        self.catalog = catalog;
    }
    pub(super) fn catalog(&mut self, ctx: &egui::Context, server: Server) {
        if !self.fixture {
            self.catalog_job = Job::spawn(ctx, move || network::catalog(server));
        }
    }
    pub(super) fn task(&mut self, ctx: &egui::Context, label: &str, f: impl FnOnce() -> anyhow::Result<Outcome> + Send + 'static) {
        if self.action.running() || self.fixture {
            return;
        }
        self.error = None;
        self.action_label = label.into();
        self.action = Job::spawn(ctx, move || f().map_err(|e| format!("{e:#}")));
        ctx.request_repaint();
    }
    pub(super) fn poll(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        self.server_now = Some(server(cx));
        // What the repositories list is kept read while a project is shown, and let go of after.
        orbiters_projects::listings::hold(self.selected.is_some() && !self.fixture);
        // An agent changed packages, repositories or projects through the bridge: the page looks again, as after its own.
        let changes = cx.snap.projects_changed;
        if self.bridge_changes.replace(changes).is_some_and(|seen| seen != changes) && self.started && !self.fixture {
            self.load_view(ctx, false);
            self.refresh(ctx, false);
        }
        self.poll_thumbs(ctx);
        if !self.fixture {
            self.own_vrchat_ids = Self::own_vrchat_accounts(cx.snap);
            self.poll_authors(ctx, cx);
        }
        self.poll_unity6(ctx, cx);
        let environment = crate::controller::vrchat_data::Scope::of(cx.snap);
        // Another account or VRChat session: every picture is asked for again, the ones shown staying until their
        // replacements arrive (a sign-in must not blank the page's covers first).
        // Only pictures not checked lately are asked for again (one missing for the account before is asked for).
        if !self.fixture && self.thumbnail_environment.as_ref() != Some(&environment) {
            self.account_changed = self.thumbnail_environment.replace(environment).map(|_| Instant::now());
            let fresh = &self.thumb_fresh;
            self.thumb_ids.retain(|id| fresh.contains(id));
            self.thumb_job = Job::default();
        }
        if let Some(rx) = &self.scan_rx {
            let mut done = false;
            while let Ok(event) = rx.try_recv() {
                match event {
                    // A list read before a change made here would undo it.
                    ScanEvent::Hidden(list, saved) if saved == self.hidden_changes => self.hidden = list,
                    ScanEvent::Hidden(..) => {}
                    ScanEvent::Update(scan) => {
                        self.scan = Slice::new(scan);
                        self.scan_serial += 1;
                    }
                    ScanEvent::Done(result) => {
                        done = true;
                        match result {
                            Ok(scan) => self.scan = Slice::new(scan),
                            Err(e) => self.error = Some(e),
                        }
                    }
                }
            }
            if done {
                self.scan_rx = None;
                // Its scenes may have changed: their links are read again.
                self.load_links(ctx);
            }
        }
        self.poll_kept(ctx);
        self.poll_listings(ctx, cx);
        if let Some(result) = self.view_job.take() {
            match result {
                Ok((view, templates, repo)) => {
                    if self.new_location.is_empty() {
                        self.new_location = view.default_path.display().to_string();
                    }
                    self.refresh_updates.listings_changed();
                    self.view = Slice::new(view);
                    self.templates = templates;
                    self.git = repo;
                    self.load_banners(ctx);
                    self.check_updates(ctx);
                }
                // The periodic look at the repositories says nothing when it fails: the cached view stays.
                Err(_) if self.view_quiet => {}
                Err(e) => self.error = Some(e),
            }
            self.view_quiet = false;
        }
        self.poll_updates(ctx);
        self.poll_editors(ctx, cx);
        self.poll_repair(ctx, cx);
        self.load_icons(ctx);
        self.load_repo_icons(ctx);
        if let Some(covers) = self.banner_job.take() {
            let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
            for (file, image) in covers {
                if let Some(image) = image {
                    let tex = ctx.load_texture(format!("template-cover-{}", file.display()), image, options);
                    self.banners.insert(file, tex);
                }
            }
        }
        if let Some(c) = self.catalog_job.take() {
            let c = c.or_what_was_loaded(&self.catalog);
            self.set_catalog(c);
        }
        self.poll_opening(ctx, cx);
        self.poll_batch_update(ctx, cx);
        if let Some(result) = self.action.take() {
            self.action_label.clear();
            self.opening.now = None;
            self.adding_repositories = false;
            self.busy_package = None;
            self.repo_adding = None;
            let change = self.last_change.take();
            // Whatever it ended in, the update being prepared is no longer (ST11: never a project left waiting on it).
            let update_for = self.pending_update_for.take();
            let add = self.pending_add.take();
            if result.is_ok() {
                self.missing = None;
            }
            match result {
                Ok(Outcome::Changed(message)) => {
                    cx.toasts.push(ctx, orbiters_ui::toast::Kind::Success, message);
                    self.work_done(change.is_some());
                    self.load_view(ctx, false);
                    self.refresh(ctx, false);
                }
                Ok(Outcome::Added(path, message)) => {
                    cx.toasts.push(ctx, orbiters_ui::toast::Kind::Success, message);
                    // The dialog that made it closes: the project opens in the panel.
                    if matches!(self.modal, Some(Modal::New | Modal::Duplicate(_))) {
                        self.close_modal(ctx);
                    }
                    self.reveal = Some(path);
                    self.load_view(ctx, false);
                    self.refresh(ctx, false);
                }
                Ok(Outcome::NotOpened(note)) => {
                    // (what the set-up dialog was to go on with did not come)
                    if let Some(f) = self.flow.as_mut() {
                        f.unity_open = false;
                    }
                    self.not_opened(ctx, *note);
                    self.load_view(ctx, false);
                    self.refresh(ctx, false);
                }
                Ok(Outcome::Said(message)) => cx.toasts.push(ctx, orbiters_ui::toast::Kind::Success, message),
                // The updates waiting for this project bring what it needs along: Mixer goes in after them.
                Ok(Outcome::Conflict(path, _)) if self.after_the_updates(&path) => {}
                Ok(Outcome::Conflict(path, plan)) => {
                    self.line.now = None;
                    self.pending = None;
                    self.conflict = Some(super::conflict::View { path, plan, solving: Job::default(), then: add });
                    let origin = self.anchor("conflict-origin");
                    self.open_modal(ctx, Modal::Conflict, origin);
                }
                Ok(Outcome::Setup(flow)) => {
                    self.line.now = None;
                    self.updates_old();
                    // The project is opened for it: Unity asks there, My Avatar does it, then the SDK panel opens.
                    let open = flow.request.is_some() && !flow.unity_open;
                    let project = flow.project.clone();
                    self.flow = Some(flow);
                    self.pending = None;
                    self.pending_update = None;
                    if open {
                        self.open_unity(ctx, &project, true);
                        if let Some(f) = self.flow.as_mut() {
                            f.unity_open = true;
                        }
                    }
                    self.open_modal(ctx, Modal::Setup, Rect::NOTHING);
                    self.result_at = None;
                    self.load_view(ctx, false);
                }
                Ok(Outcome::Picked(Some(p))) => self.new_location = p.display().to_string(),
                Ok(Outcome::Picked(None)) => {}
                Err(e) if self.pending_update.is_some() && update_for.is_some() => {
                    // Update & upload stopped before Unity was asked (a package change refused, its request not written):
                    // its own ended flow says why, on the card and in the dialog, with Try again (ST12). Nothing was sent.
                    let (Some(item), Some((project, avatar))) = (self.pending_update.take(), update_for) else { unreachable!() };
                    // Packages no repository lists: the card still offers to add the repositories that have them.
                    self.missing = super::missing_card::Card::from_error(&e, change.or_else(|| Some((project.path.clone(), vpm::Change::Resolve))));
                    self.pending = None;
                    self.flow = Some(Flow::stopped(project, avatar, Some(item), e));
                    self.load_view(ctx, false);
                    self.refresh(ctx, false);
                }
                Err(e) => {
                    // Packages no repository lists: the card offers to add the repositories that have them.
                    self.missing = super::missing_card::Card::from_error(&e, change.or_else(|| self.selected.clone().map(|p| (p, vpm::Change::Resolve))));
                    if let Some(super::waiting::Work::Add { project, avatar, nano, .. }) = add {
                        // N4N0 not added yet, and why: the dialog says it, with Try again (batch 1236: it went on saying "Installing").
                        self.line.now = None;
                        self.flow = Some(Flow { packages_only: !nano, ..Flow::stopped(project, avatar, None, e) });
                    } else if self.missing.is_some() || !self.work_failed(&e) {
                        self.line.now = None;
                        self.error = Some(e);
                    } else {
                        cx.toasts.push(ctx, orbiters_ui::toast::Kind::Error, tr("Mixer was not added"));
                    }
                    self.pending = None;
                    self.load_view(ctx, false);
                    self.refresh(ctx, false);
                }
            }
        }
        // A project just added or created: opened once the scan lists it.
        if let Some(path) = self.reveal.clone() {
            if self.scan.projects.iter().any(|p| p.path == path) {
                self.reveal = None;
                self.open(ctx, path);
            } else if !self.scanning() {
                self.reveal = None;
            }
        }
        // Not before this computer's copies are in: those checked lately are never asked for.
        if !self.fixture && self.started && !self.thumb_job.running() && self.thumb_preload.is_none() {
            let ids = self.pending_thumbnails();
            if !ids.is_empty() {
                self.thumb_ids.extend(ids.iter().cloned());
                self.thumb_asking = ids.clone();
                let backend = cx.ctl.clone();
                let scope = crate::controller::vrchat_data::Scope::of(cx.snap);
                // A world's own picture (My World's thumbnail) is read here; the others are asked for.
                let local: HashMap<String, PathBuf> = self
                    .scan
                    .projects
                    .iter()
                    .flat_map(|p| &p.worlds)
                    .filter(|w| ids.contains(&w.id))
                    .filter_map(|w| Some((w.id.clone(), w.thumbnail.clone()?)))
                    .collect();
                // What is shown already: a picture that is the same is neither kept again nor shown again.
                let known: HashMap<String, u64> = ids.iter().filter_map(|id| Some((id.clone(), *self.thumb_sums.get(id)?))).collect();
                let versions = self.thumb_versions.clone();
                let requested_versions = versions.locked().clone();
                self.thumb_job = Job::spawn(ctx, move || {
                    use crate::controller::vrchat_data::{Request, Response};
                    let mut images = HashMap::new();
                    let mut errors = Vec::new();
                    let mut authors = HashMap::new();
                    for (id, file) in &local {
                        if let Some(i) = image::open(file).ok().map(|i| i.thumbnail(640, 480).to_rgba8()) {
                            images.insert(id.clone(), ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i));
                        }
                    }
                    let (worlds, avatars): (Vec<String>, Vec<String>) =
                        ids.into_iter().filter(|id| !images.contains_key(id)).partition(|id| id.starts_with("wrld_"));
                    let requests =
                        [(!avatars.is_empty()).then_some(Request::Avatars { ids: avatars }), (!worlds.is_empty()).then_some(Request::Worlds { ids: worlds })];
                    for request in requests.into_iter().flatten() {
                        if let Response::Avatars { pictures, errors: failures, authors: got_authors } = backend.vrchat_data(scope.clone(), request)? {
                            errors.extend(failures);
                            authors.extend(got_authors);
                            for (id, p) in pictures {
                                images.insert(id, ColorImage::from_rgba_unmultiplied([p.width as usize, p.height as usize], &p.rgba));
                            }
                        }
                    }
                    thumb_cache::save_authors(&authors);
                    // Hold through disk writes: an upload cannot be overwritten by an older response.
                    let current = versions.locked();
                    let mut same = Vec::new();
                    let images = images
                        .into_iter()
                        .filter_map(|(id, image): (String, ColorImage)| {
                            if current.get(&id) != requested_versions.get(&id) {
                                return None;
                            }
                            let sum = thumb_cache::sum(&image);
                            if known.get(&id) == Some(&sum) {
                                thumb_cache::touch(&id, sum);
                                same.push(id);
                                return None;
                            }
                            thumb_cache::save(&id, sum, &image);
                            Some((id, (image, sum)))
                        })
                        .collect();
                    Ok((images, same, errors, requested_versions, authors))
                });
            }
        }
        if let Some(result) = self.thumb_job.take() {
            ctx.request_repaint(); // Publish this batch before requesting the next one.
            match result {
                Ok(batch) => self.apply_thumb_batch(ctx, batch),
                // The whole ask failed (the service did not answer): each of its pictures is asked for again by itself.
                Err(_) => {
                    let failed = std::mem::take(&mut self.thumb_asking).into_iter().map(|id| (id, PictureFailure::Service)).collect();
                    self.thumbs_failed(ctx, failed);
                }
            }
        }
        // The request followed until it ends one way or another (batch 1202): Unity's answer, My Avatar's work on it, or the item on
        // the avatar by any route (the person's own Update press in Unity included).
        let followed = |f: &Flow| f.sent.is_some() && f.result.is_none() && !f.ended && !matches!(f.progress, Some(setup::Progress::Gone));
        // Followed with its dialog closed too: the project's card, or the avatar's row, shows how it goes.
        if !self.fixture && self.flow.as_ref().is_some_and(followed) {
            ctx.request_repaint_after(Duration::from_secs(1));
            if !self.result_job.running() && self.result_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                let f = self.flow.as_ref().unwrap();
                let (path, sent) = (f.project.path.clone(), f.sent.clone().unwrap());
                let late = f.reached.is_some_and(|at| at.elapsed() >= setup::QUIET);
                self.result_at = Some(Instant::now());
                self.result_job = Job::spawn(ctx, move || {
                    let now = setup::progress(&path, &sent).map_err(|e| e.to_string())?;
                    // On the avatar another way: the question is taken back, so that Unity never asks it later. One Unity accepted
                    // is left a while to save the scene and answer, then ended: it follows an installation that goes nowhere, and
                    // Unity would come to no later request.
                    let mut ended = false;
                    if matches!(now, setup::Progress::Reached { .. }) {
                        ended = setup::withdraw(&path, &sent.id).unwrap_or(false) || (late && setup::end(&path, &sent.id).is_ok());
                    }
                    Ok((sent.id, now, ended))
                });
            }
        }
        if let Some(result) = self.result_job.take() {
            match result {
                Ok((id, now, ended)) => self.looked_at_setup(ctx, cx, &id, now, ended),
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(Err(e)) = self.ack_job.take() {
            self.error = Some(tr!("Setup result was shown but could not be removed: {error}", error = e));
        }
        self.poll_setup(ctx);
        self.poll_panel(ctx, cx);
        // Last: whatever ended above, and what followed from it, comes first.
        self.go_on(ctx);
    }
    /// What a look at the request `id` found; `ended`: Unity has nothing left of it, and no look still under way changes it.
    pub(super) fn looked_at_setup(&mut self, ctx: &egui::Context, cx: &mut Cx, id: &str, now: setup::Progress, ended: bool) {
        // (A look at a request asked again since is not this one's.)
        let Some(f) = self.flow.as_mut().filter(|f| !f.ended && f.sent.as_ref().is_some_and(|s| s.id == id)) else { return };
        f.ended = ended;
        if f.progress.as_ref() == Some(&now) {
            return;
        }
        // An asset update that ended is asked about again, so its card and panel drop the offer it answered.
        if f.update.is_some() && matches!(now, setup::Progress::Answered(_) | setup::Progress::Reached { .. }) {
            self.refresh_updates.invalidate();
        }
        // Unity's own yes after the item was seen on the avatar says nothing new.
        let said = matches!(f.progress, Some(setup::Progress::Reached { .. })) && matches!(&now, setup::Progress::Answered(r) if r.status == setup::Status::Done);
        match now {
            setup::Progress::Answered(result) => f.result = Some(result),
            now => {
                if matches!(now, setup::Progress::Reached { .. }) {
                    f.reached = Some(Instant::now());
                }
                f.progress = Some(now);
            }
        }
        self.n4n0_checked = None;
        self.note_refusal();
        if said {
            self.acknowledge_result(ctx);
        } else {
            self.setup_moved(ctx, cx);
        }
    }
    fn apply_thumb_batch(&mut self, ctx: &egui::Context, batch: ThumbBatch) {
        let (images, same, errors, requested_versions, authors) = batch;
        let asked = std::mem::take(&mut self.thumb_asking);
        let came: HashSet<String> = images.keys().cloned().collect();
        self.authors.extend(authors);
        for id in images.keys().chain(&same) {
            self.thumb_retry.remove(id);
        }
        let current = self.thumb_versions.locked().clone();
        self.thumb_fresh.extend(same.into_iter().filter(|id| current.get(id) == requested_versions.get(id)));
        for (id, (image, sum)) in images {
            if current.get(&id) != requested_versions.get(&id) {
                continue;
            }
            self.thumb_fresh.insert(id.clone());
            self.set_thumb(ctx, id, image, sum);
        }
        let mut seen = HashSet::new();
        let failed = errors.into_iter().filter(|(id, _)| {
            asked.contains(id) && !came.contains(id) && current.get(id) == requested_versions.get(id) && seen.insert(id.clone())
        }).collect();
        self.thumbs_failed(ctx, failed);
    }
    /// Pictures that did not load (`id`, why): each asked for again by itself after a growing wait, the reason only in the
    /// log; said, without it, once the last try failed too. Refresh starts them over.
    pub(super) fn thumbs_failed(&mut self, ctx: &egui::Context, failed: Vec<(String, PictureFailure)>) {
        let mut given_up = 0u64;
        for (id, why) in failed {
            let (stage, code) = why.detail();
            let stage = orbiters_core::app_log::Word(stage);
            if why.is_terminal() {
                orbiters_core::log_info!("project picture unavailable: {stage}, code {code}", stage = stage, code = code); // i18n: not shown (diagnostics only)
                self.thumb_retry.remove(&id);
                continue;
            }
            let tries = self.thumb_retry.get(&id).map_or(0, |t| t.0);
            match THUMB_AGAIN.get(tries) {
                Some(wait) => {
                    let wait = if code == 429 { &THUMB_LIMITED } else { wait };
                    orbiters_core::log_info!("project picture retry {}: {stage}, code {code}", tries + 1, stage = stage, code = code);
                    self.thumb_retry.insert(id.clone(), (tries + 1, Instant::now() + *wait));
                    self.thumb_ids.remove(&id);
                    ctx.request_repaint_after(*wait);
                }
                None => {
                    // A server that is down for a while is a state, as are a limit that lasts and a session that has just ended or begun (60193): said
                    // to the person, and a line of the log.
                    let changed = self.account_changed.is_some_and(|at| at.elapsed() < Duration::from_secs(120));
                    if (500..600).contains(&code) || code == 429 || (code == 401 && changed) {
                        orbiters_core::log_info!("project picture retries exhausted: {stage}, code {code}", stage = stage, code = code);
                    } else {
                        orbiters_core::log_warn!("project picture retries exhausted: {stage}, code {code}", stage = stage, code = code);
                    }
                    self.thumb_retry.remove(&id);
                    given_up += 1;
                }
            }
        }
        if given_up > 0 {
            self.error = Some(orbiters_i18n::fill(
                &tr_n("{count} avatar picture could not load. Refresh to try again.", "{count} avatar pictures could not load. Refresh to try again.", given_up),
                &[("count", &given_up)],
            ));
        }
    }
    fn pending_thumbnails(&self) -> Vec<String> {
        if self.thumb_preload.is_some() {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        self.scan
            .projects
            .iter()
            .flat_map(|p| p.avatars.iter().chain(&p.worlds).map(|a| &a.id))
            .filter(|id| !self.thumb_ids.contains(*id) && self.thumb_retry.get(*id).is_none_or(|(_, at)| *at <= Instant::now()) && seen.insert(*id))
            .take(8)
            .cloned()
            .collect()
    }
    /// Shows `image` (its sum `sum`) as the picture of `id`. Nothing changes when it is the picture shown already; a
    /// different one fades in over the one before ([`art::avatar`](super::art)), which stays drawn meanwhile.
    pub(super) fn set_thumb(&mut self, ctx: &egui::Context, id: String, image: ColorImage, sum: u64) {
        if self.thumb_sums.get(&id) == Some(&sum) && self.thumbs.contains_key(&id) {
            return;
        }
        let tex = ctx.load_texture(format!("project-avatar-{id}"), image, egui::TextureOptions::LINEAR);
        self.put_thumb(id, tex, sum);
    }
    /// [`Self::set_thumb`] with the texture made.
    pub(super) fn put_thumb(&mut self, id: String, tex: TextureHandle, sum: u64) {
        if self.thumb_sums.get(&id) == Some(&sum) && self.thumbs.contains_key(&id) {
            return;
        }
        self.thumb_sums.insert(id.clone(), sum);
        if let Some(before) = self.thumbs.insert(id.clone(), tex) {
            self.thumb_swaps += 1;
            self.thumb_before.insert(id, (before, self.thumb_swaps));
        }
    }
    /// How far the picture of `id` has faded in over the one before (1: no picture before, or done).
    pub(super) fn thumb_swap(ctx: &egui::Context, id: &str, serial: u64) -> f32 {
        orbiters_ui::anim::spring_from(ctx, Id::unique(("project-picture-swap", id, serial)), [0.0], [1.0], orbiters_ui::anim::Spring::SOFT)[0]
    }
    /// The pictures the last window kept, once read (those the page has meanwhile stay), and the fades that ended.
    fn poll_thumbs(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.thumb_preload {
            // The page's first visit waits for them (read on every core: a few tens of milliseconds) rather than
            // drawing empty covers that fill in after. Not for long: this is the interface's thread, and on a cold or
            // busy disk the window stood frozen for up to three seconds at the click on the page. Past the wait the
            // covers come as any late picture does.
            let kept = if self.started && !self.thumb_preload_waited {
                self.thumb_preload_waited = true;
                rx.recv_timeout(PRELOAD_WAIT).map_err(|e| match e {
                    mpsc::RecvTimeoutError::Timeout => mpsc::TryRecvError::Empty,
                    mpsc::RecvTimeoutError::Disconnected => mpsc::TryRecvError::Disconnected,
                })
            } else {
                rx.try_recv()
            };
            match kept {
                Ok((kept, authors)) => {
                    self.thumb_preload = None;
                    if !self.fixture {
                        for (id, author) in authors {
                            self.authors.entry(id).or_insert(author);
                        }
                        for c in kept {
                            if c.fresh {
                                self.thumb_fresh.insert(c.id.clone());
                                self.thumb_ids.insert(c.id.clone());
                            }
                            if !self.thumbs.contains_key(&c.id) {
                                let tex = ctx.load_texture(format!("project-avatar-{}", c.id), c.image, egui::TextureOptions::LINEAR);
                                self.thumbs.insert(c.id.clone(), tex);
                                self.thumb_sums.insert(c.id.clone(), c.sum);
                                self.thumb_instant.insert(c.id);
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(30)),
                Err(mpsc::TryRecvError::Disconnected) => self.thumb_preload = None,
            }
        }
        self.thumb_before.retain(|id, (_, serial)| Self::thumb_swap(ctx, id, *serial) < 1.0);
    }

    /// Collects every VRChat account ID known to belong to this user (signed-in VRChat session, remembered sign-in,
    /// linked accounts on Orbiters, and the launcher's active account), lowercased for comparison.
    pub(super) fn own_vrchat_accounts(snap: &crate::state::Snapshot) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut push = |id: &str| {
            let trimmed = id.trim();
            if !trimmed.is_empty() {
                out.insert(trimmed.to_ascii_lowercase());
            }
        };
        if let Some(u) = &snap.vrchat_login.user {
            push(&u.id);
        }
        if let Some(u) = &snap.vrchat_login.known {
            push(&u.id);
        }
        for a in &snap.vrchat_link.accounts {
            push(&a.vrchat_id);
        }
        if let Some(s) = &snap.vrchat_link.session {
            push(s);
        }
        match &snap.launcher.source {
            orbiters_core::launcher::Source::SignedIn { user_id, .. } => push(user_id),
            orbiters_core::launcher::Source::Database { following: true, account, .. } => push(account),
            _ => {}
        }
        out
    }

    /// Whether `id` (an avatar or world blueprint) is known to be authored by one of the user's own VRChat accounts.
    pub(super) fn is_owned(&self, id: &str) -> bool {
        self.vrchat_pictures.is_owned(id)
            || self.authors.get(id).is_some_and(|author| self.own_vrchat_ids.contains(&author.to_ascii_lowercase()))
    }

    /// Orders `items` with those authored by one of the user's own VRChat accounts first, then the rest,
    /// preserving the exact previous relative order inside each group.
    pub(super) fn order_owned<'a, T>(&self, items: impl IntoIterator<Item = &'a T>, id_of: impl Fn(&T) -> &str) -> Vec<&'a T> {
        let mut mine = Vec::new();
        let mut rest = Vec::new();
        for item in items {
            if self.is_owned(id_of(item)) {
                mine.push(item);
            } else {
                rest.push(item);
            }
        }
        mine.extend(rest);
        mine
    }

    /// Backfills missing blueprint authors once per VRChat session for projects that hold more than one avatar or world
    /// (so already-cached thumbnails can still put the user's own items first without per-paint requests).
    fn poll_authors(&mut self, ctx: &egui::Context, cx: &Cx) {
        use crate::controller::vrchat_data::{Request, Response, Scope, OWNED_BATCH};
        let scope = Scope::of(cx.snap);
        if self.authors_scope.as_ref() != Some(&scope) {
            self.authors_scope = Some(scope.clone());
            self.authors_asked.clear();
            self.authors_job = Job::default();
            self.authors_retry_at = None;
        }
        if let Some((ids, result)) = self.authors_job.take() {
            match result {
                Ok(found) => {
                    self.authors.extend(found);
                }
                Err(_) => {
                    for id in ids {
                        self.authors_asked.remove(&id);
                    }
                    self.authors_retry_at = Some(Instant::now() + Duration::from_secs(60));
                }
            }
        }
        if !self.started
            || self.thumb_preload.is_some()
            || self.authors_job.running()
            || !scope.signed_in()
            || self.authors_retry_at.is_some_and(|t| Instant::now() < t)
        {
            return;
        }
        let mut ids = Vec::new();
        for project in &self.scan.projects {
            if project.avatars.len() + project.worlds.len() <= 1 {
                continue;
            }
            for item in project.worlds.iter().chain(&project.avatars) {
                if ids.len() >= OWNED_BATCH {
                    break;
                }
                if !self.authors.contains_key(&item.id) && !self.authors_asked.contains(&item.id) && !ids.contains(&item.id) {
                    ids.push(item.id.clone());
                }
            }
            if ids.len() >= OWNED_BATCH {
                break;
            }
        }
        if ids.is_empty() {
            return;
        }
        self.authors_asked.extend(ids.iter().cloned());
        let backend = cx.ctl.clone();
        self.authors_job = Job::spawn(ctx, move || {
            let result = match backend.vrchat_data(scope, Request::Authors { ids: ids.clone() }) {
                Ok(Response::Authors(authors)) => {
                    thumb_cache::save_authors(&authors);
                    Ok(authors)
                }
                Ok(_) => Err(tr("Unexpected answer.").to_string()),
                Err(e) => Err(e),
            };
            (ids, result)
        });
    }
    /// The panel's own jobs: projects' sizes, the Blender links, the worlds' captures and pictures, files picked to
    /// add to a world, and the Duplicate dialog's check.
    fn poll_panel(&mut self, ctx: &egui::Context, cx: &mut Cx) {
        if let Some((path, lookup)) = self.size_lookup.take() {
            if let Some(s) = lookup.size {
                self.sizes.insert(path.clone(), s);
            }
            if !lookup.fresh && !self.size_waiting.contains(&path) {
                self.size_waiting.push(path);
            }
        }
        if let Some((path, result)) = self.size_walk.take() {
            self.size_waiting.retain(|p| p != &path);
            match result {
                Ok(s) => {
                    self.sizes.insert(path, s);
                }
                // Measuring is a nicety: a project it fails on shows no size (the folder went away, say).
                Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::Interrupted) => {}
                // It went away meanwhile (deleted, a disk taken out: production 58813).
                Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) => {
                    log_info!("project size walk: {e}", e = e) // i18n: not shown (the log)
                }
                Err(e) => log_warn!("project size walk: {e}", e = e),
            }
        }
        // The first waiting is walked; it stays listed (as measuring) until its answer arrives.
        if let Some(path) = self.size_waiting.first().cloned().filter(|_| !self.size_walk.running()) {
            let cancel = self.size_cancel.clone();
            self.size_walk = Job::spawn(ctx, move || {
                discovery::low_priority();
                let r = size::measure(&path, &cancel);
                (path, r)
            });
        }
        if let Some((path, links)) = self.links_job.take() {
            if self.selected.as_ref() == Some(&path) {
                self.links = links;
                self.links_of = Some(path);
            }
        }
        if let Some(here) = self.here_job.take() {
            self.here = here;
        }
        if let Some(Some((id, name, paths))) = self.pick_job.take() {
            // Picked while another member was shown: nothing is sent as the one signed in now.
            if !paths.is_empty() && self.pick_for == cx.ctl.shown_epoch() {
                self.handed.insert(id.clone(), (orbiters_ui::anim::time(ctx), crate::state::UploadKind::Pictures));
                cx.ctl.upload_pictures(id, name, paths);
            }
        }
        if let Some((checked, refused)) = self.dup.check.take() {
            self.dup.checked = Some(checked);
            self.dup.refused = refused;
        }
    }
    /// Looks up (then, when it changed or is old, measures) the size of the project in `path`, once per visit of the
    /// page.
    pub(super) fn want_size(&mut self, ctx: &egui::Context, path: &std::path::Path) {
        if self.fixture || !self.sizes_asked.insert(path.to_path_buf()) {
            return;
        }
        if self.size_lookup.running() {
            // One lookup at a time: this one waits for the next frame.
            self.sizes_asked.remove(path);
            return;
        }
        let p = path.to_path_buf();
        self.size_lookup = Job::spawn(ctx, move || {
            let lookup = size::lookup(&p);
            (p, lookup)
        });
    }
    /// Whether the size of `path` is being looked up or measured (or waits to be).
    pub(super) fn measuring(&self, path: &std::path::Path) -> bool {
        self.size_waiting.iter().any(|p| p == path) || (self.size_lookup.running() && self.sizes_asked.contains(path) && !self.sizes.contains_key(path))
    }
    /// Whether the project in `path` is hidden from the lists.
    pub(super) fn is_hidden(&self, path: &std::path::Path) -> bool {
        hidden::contains(&self.hidden, path)
    }
    /// Hides the project in `path` from the lists, or shows it again, and keeps that on a worker.
    pub(super) fn set_hidden(&mut self, path: &std::path::Path, hide: bool) {
        let key = discovery::key(path);
        let changed = if hide { self.hidden.insert(key) } else { self.hidden.remove(&key) };
        if !changed || self.fixture {
            return;
        }
        self.hidden_changes += 1;
        let (change, saved) = (hidden::Change::new(path, hide), self.hidden_saved.clone());
        let working = super::super::Working::begin();
        std::thread::spawn(move || {
            let _working = working;
            match change.save() {
                Ok(()) => drop(saved.fetch_add(1, Ordering::SeqCst)),
                // (Not counted as saved: the list as it is here stays.)
                Err(e) => log_warn!("hidden projects: {e:#}", e = e),
            }
        });
    }
    /// The selected project's Blender links, read again.
    pub(super) fn load_links(&mut self, ctx: &egui::Context) {
        if self.fixture {
            return;
        }
        let Some(project) = self.selected.as_ref().and_then(|s| self.scan.projects.iter().find(|p| &p.path == s)) else { return };
        let path = project.path.clone();
        let scenes: Vec<String> = project.avatars.iter().chain(&project.worlds).map(|a| a.scene.clone()).collect();
        self.links_job = Job::spawn(ctx, move || {
            let scenes: Vec<&str> = scenes.iter().map(String::as_str).collect();
            let links = blender::links(&path, &scenes);
            (path, links)
        });
    }
    /// What this member added to Orbiters' Map explorer (a stand-in in screenshots).
    pub(super) fn maps(&self, cx: &Cx) -> Option<crate::state::MapsMine> {
        if self.fixture {
            self.fixture_maps.clone()
        } else {
            cx.ctl.maps()
        }
    }
    /// The uploads to Orbiters' Map explorer of the world `id`, the latest first.
    pub(super) fn uploads(&self, cx: &Cx, id: &str) -> Vec<crate::state::UploadStatus> {
        let all = if self.fixture { &self.fixture_uploads } else { &cx.snap.uploads };
        let mut list: Vec<_> = all.iter().filter(|u| u.world_id == id).cloned().collect();
        list.sort_by_key(|u| std::cmp::Reverse(u.id));
        list
    }
    /// Looks for the icons of the packages drawn since the last look that were never looked for, a batch at a time.
    fn load_icons(&mut self, ctx: &egui::Context) {
        let wanted = std::mem::take(&mut self.icons_wanted);
        if (!self.fixture || self.fixture_live_icons) && !self.icon_job.running() {
            let mut batch: Vec<vpm::Package> = vec![];
            for name in wanted {
                if batch.len() < ICON_BATCH && !self.icons_asked.contains(&name) {
                    if let Some(p) = self.view.packages.iter().find(|p| p.name == name) {
                        self.icons_asked.insert(name);
                        batch.push(p.clone());
                    }
                }
            }
            if !batch.is_empty() {
                self.icon_job = Job::spawn(ctx, move || {
                    let sources: Vec<icons::Sources> = batch.iter().map(icons::sources).collect();
                    batch.into_iter().map(|p| p.name).zip(icons::resolve_all(&sources)).collect()
                });
            }
        }
        if let Some(found) = self.icon_job.take() {
            for (name, image) in found {
                if let Some(image) = image {
                    let icon = PackageIcon::load(ctx, &name, &image);
                    self.icons.insert(name, icon);
                }
            }
        }
    }
    /// Looks for the icons of the repositories drawn since the last look (the dialog's rows and its suggestions), as
    /// packages' icons are looked for.
    fn load_repo_icons(&mut self, ctx: &egui::Context) {
        let wanted = std::mem::take(&mut self.repo_icons_wanted);
        if (!self.fixture || self.fixture_live_icons) && !self.repo_icon_job.running() {
            let mut batch: Vec<(String, Vec<String>)> = vec![];
            for url in wanted {
                if batch.len() >= ICON_BATCH || !self.repo_icons_asked.insert(url.clone()) {
                    continue;
                }
                // Its packages' authors' websites, the most common first.
                let mut counts: HashMap<&String, usize> = HashMap::new();
                for p in self.view.packages.iter().filter(|p| p.repository.as_deref() == Some(url.as_str())) {
                    if let Some(a) = &p.author_url {
                        *counts.entry(a).or_default() += 1;
                    }
                }
                let mut authors: Vec<(&String, usize)> = counts.into_iter().collect();
                authors.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
                let authors = authors.into_iter().take(2).map(|(a, _)| a.clone()).collect();
                batch.push((url, authors));
            }
            if !batch.is_empty() {
                self.repo_icon_job = Job::spawn(ctx, move || {
                    let sources: Vec<icons::Sources> = batch.iter().map(|(url, authors)| icons::repository_sources(url, authors)).collect();
                    batch.into_iter().map(|(url, _)| url).zip(icons::resolve_all(&sources)).collect()
                });
            }
        }
        if let Some(found) = self.repo_icon_job.take() {
            for (url, image) in found {
                if let Some(image) = image {
                    let icon = PackageIcon::load(ctx, &format!("repo-{url}"), &image);
                    self.repo_icons.insert(url, icon);
                }
            }
        }
    }
    /// Decodes the covers of the templates listed that are not loaded yet.
    fn load_banners(&mut self, ctx: &egui::Context) {
        self.banners_loaded = true;
        let files: HashSet<PathBuf> = self.templates.iter().filter_map(|t| t.banner.clone()).filter(|f| !self.banners.contains_key(f)).collect();
        if files.is_empty() || self.banner_job.running() || self.fixture {
            return;
        }
        self.banner_job = Job::spawn(ctx, move || {
            files
                .into_iter()
                .map(|f| {
                    let image = image::open(&f).ok().map(|i| {
                        let i = i.to_rgba8();
                        ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i)
                    });
                    (f, image)
                })
                .collect()
        });
    }
    /// Adds Mixer to `project`: now, or in its turn when something else runs (`waiting`).
    pub(super) fn add_mixer(&mut self, ctx: &egui::Context, project: &Project) {
        self.ask_work(ctx, super::waiting::Work::Mixer(project.clone()));
    }
    /// Adds Mixer to `project` from the Orbiters repository (added to the repositories first if needed).
    pub(super) fn start_mixer(&mut self, ctx: &egui::Context, project: &Project) {
        let path = project.path.clone();
        self.busy_package = Some(MIXER.into());
        self.last_change = Some((path.clone(), vpm::Change::Install { names: vec![(MIXER.into(), None)], prerelease: false }));
        self.task(ctx, tr("Adding Mixer…"), move || super::waiting::mixer(path));
    }
    pub(super) fn acknowledge_result(&mut self, ctx: &egui::Context) {
        if self.fixture {
            return;
        }
        let Some(flow) = self.flow.as_mut() else { return };
        if flow.acknowledged || flow.result.is_none() {
            return;
        }
        let Some(id) = flow.request.clone() else { return };
        let path = flow.project.path.clone();
        flow.acknowledged = true;
        self.ack_job = Job::spawn(ctx, move || setup::take_result(&path, &id).map(|_| ()).map_err(|e| e.to_string()));
    }
    pub(super) fn install(&mut self, ctx: &egui::Context, project: Project, avatar: Avatar, nano: bool, server: Server, origin: Rect) {
        if nano && server.n4n0_gallery_asset_id().is_none() {
            self.error = Some(tr("N4N0 has not been published on the production gallery yet. My Avatar can still be installed.").into());
            return;
        }
        self.open_modal(ctx, Modal::Setup, origin);
        self.flow = None;
        self.pending_update = None;
        self.pending_update_for = None;
        self.pending = Some((project.name.clone(), avatar.name.clone(), nano));
        self.pending_add = Some(super::waiting::Work::Add { project: project.clone(), avatar: avatar.clone(), nano, server });
        self.task(ctx, if nano { tr("Installing My Avatar and preparing N4N0…") } else { tr("Installing My Avatar…") }, move || {
            // It ends in an upload of the avatar: leave for that first, from the project as it is now.
            let leave = orbiters_projects::unity6::authority::upload(&orbiters_projects::data_dir(), &project.path).map_err(|why| anyhow::anyhow!("{why}"))?;
            // Other tools of the project may have to change with it: shown first, and N4N0 goes on once they did.
            if let Err(e) = orbiters_projects::runtime()?.block_on(vpm::install_my_avatar(&orbiters_projects::vcc_dir(), &project.path)) {
                return Ok(Outcome::Conflict(project.path.clone(), e.downcast::<orbiters_projects::coherent::Conflicted>()?.plan));
            }
            if nano {
                return Ok(Outcome::Setup(super::add_n4n0::ask(project, avatar, None, server, leave, false)?));
            }
            // Asked again now that its packages changed (a request asks it itself, when it is written).
            leave.still(&project.path).map_err(|why| anyhow::anyhow!("{why}"))?;
            let unity_open = orbiters_projects::unity_open(&project.path);
            Ok(Outcome::Setup(Flow { project, avatar, request: None, unity_open, result: None, packages_only: true, acknowledged: false, warning: leave.warning, update: None, sent: None, progress: None, since: Instant::now(), reached: None, ended: false, unity: Default::default() }))
        });
    }
    /// The camera's "Add N4N0 to my avatar" (batch 1209, [`crate::backend::add_n4n0_page`]): the add dialog open, the avatar worn selected when a
    /// listed project holds it (one press of Add N4N0 then adds it), else nothing selected and the person picks the avatar. While the
    /// projects are still being read the dialog shows them coming, and the avatar worn is selected as soon as it is among them. A setup
    /// under way shows its steps instead.
    pub fn ask_add_n4n0(&mut self, ctx: &egui::Context, worn: Option<String>) {
        self.ensure(ctx);
        self.modal_fill = orbiters_ui::theme::surface();
        if self.running() {
            self.open_modal(ctx, Modal::Setup, Rect::NOTHING);
            return;
        }
        let worn = worn.filter(|id| !id.is_empty());
        self.preselected = worn.clone().filter(|id| !self.copies(id).is_empty());
        self.asked_add = Some(worn);
        self.open_modal(ctx, Modal::Avatars, Rect::NOTHING);
    }
    /// The registered projects' copies of the avatar `id`, with their projects.
    pub(super) fn copies(&self, id: &str) -> Vec<(Project, Avatar)> {
        self.scan.projects.iter().filter(|p| p.registered).flat_map(|p| p.avatars.iter().filter(|a| a.id == id).map(|a| (p.clone(), a.clone()))).collect()
    }
    pub(super) fn choose_avatar(&mut self, ctx: &egui::Context, id: String, server: Server) {
        self.preselected = Some(id.clone());
        let choices = self.copies(&id);
        if choices.len() == 1 {
            let (p, a) = choices.into_iter().next().unwrap();
            self.install(ctx, p, a, true, server, Rect::NOTHING);
        } else {
            self.choice = choices.first().map(|(p, a)| (p.path.clone(), a.scene.clone()));
            self.open_modal(ctx, Modal::ChooseProject(id), Rect::NOTHING);
        }
    }
    /// Deterministic offscreen samples: no filesystem scan, API requests, or project mutations.
    pub fn stage(&mut self, ctx: &egui::Context, name: &str) {
        self.fixture = true;
        self.started = true;
        self.scan_rx = None;
        let names = ["MoonlitCanine", "Rexouium", "Nova", "Ultinova", "Kitsune", "Protogen"]; // i18n: not shown (sample data of the screenshot scenes)
        let projects = [
            ("My avatars", 4, discovery::Kind::Avatars, 0.2), // i18n: not shown (sample data of the screenshot scenes)
            ("Weekend avatar", 1, discovery::Kind::Avatars, 26.0), // i18n: not shown (sample data of the screenshot scenes)
            ("Moonlight world", 0, discovery::Kind::Worlds, 50.0), // i18n: not shown (sample data of the screenshot scenes)
            ("Club outfits", 2, discovery::Kind::Avatars, 90.0), // i18n: not shown (sample data of the screenshot scenes)
            ("Avatar backup", 1, discovery::Kind::Avatars, 200.0), // i18n: not shown (sample data of the screenshot scenes)
            ("Old avatar project", 3, discovery::Kind::Avatars, 400.0), // i18n: not shown (sample data of the screenshot scenes)
            ("Test world", 0, discovery::Kind::Worlds, 700.0), // i18n: not shown (sample data of the screenshot scenes)
        ];
        let found = if name == "projects-proposals" { 14 } else { 4 };
        self.scan.projects = (0..3 + found)
            .map(|i| {
                let (label, count, kind, hours) = projects[i.min(projects.len() - 1)];
                let label = if i < projects.len() { label.to_string() } else { format!("Avatar project {}", i - 2) }; // i18n: not shown (sample data of the screenshot scenes)
                let avatars = (0..count)
                    .map(|a| {
                        let k = (a + i) % names.len();
                        Avatar {
                            id: format!("avtr_00000000-0000-4000-8000-{:012}", k),
                            name: names[k].into(),
                            scene: format!("Assets/{}/{}.unity", names[k], if a == 0 { "Avatar" } else { "Scenes/Main" }), // i18n: not shown (sample data of the screenshot scenes)
                            path: names[k].into(),
                            ..Default::default()
                        }
                    })
                    .collect();
                Project {
                    path: PathBuf::from(format!("{STAND_IN_PROJECTS}/{label}")),
                    name: label,
                    unity: if i == 5 { "2019.4.31f1".into() } else { "2022.3.22f1".into() },
                    kind,
                    modified: discovery::now() - (hours * 3600.0) as u64 - i as u64 * 7,
                    registered: i < 3,
                    shared: i < 3,
                    missing: false,
                    avatars,
                    worlds: vec![],
                }
            })
            .collect();
        // Stand-in portraits: a soft studio backdrop in each avatar's colour and its silhouette.
        let hues: [[f32; 3]; 6] = [[96., 116., 196.], [170., 98., 150.], [70., 160., 150.], [210., 140., 80.], [150., 110., 220.], [90., 170., 110.]];
        for (i, n) in names.iter().enumerate() {
            let (w, h) = (320usize, 320usize);
            let mut pixels = vec![0u8; w * h * 3];
            let c = hues[i];
            for y in 0..h {
                for x in 0..w {
                    let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
                    let glow = (1.0 - ((fx - 0.5).powi(2) + (fy - 0.35).powi(2)).sqrt() * 1.6).clamp(0.0, 1.0);
                    let head = ((fx - 0.5) / 0.15).powi(2) + ((fy - 0.38) / 0.17).powi(2) < 1.0;
                    let ears =
                        (((fx - 0.37) / 0.05).powi(2) + ((fy - 0.2) / 0.1).powi(2) < 1.0) || (((fx - 0.63) / 0.05).powi(2) + ((fy - 0.2) / 0.1).powi(2) < 1.0);
                    let body = ((fx - 0.5) / 0.3).powi(2) + ((fy - 1.02) / 0.4).powi(2) < 1.0;
                    let col: [f32; 3] = if head || body || (ears && i % 2 == 0) {
                        let shade = 0.55 + 0.45 * (1.0 - fy);
                        [c[0] * shade + 40.0, c[1] * shade + 40.0, c[2] * shade + 40.0]
                    } else {
                        [14.0 + c[0] * 0.32 * glow, 14.0 + c[1] * 0.32 * glow, 18.0 + c[2] * 0.32 * glow]
                    };
                    let at = (y * w + x) * 3;
                    for k in 0..3 {
                        pixels[at + k] = col[k].clamp(0.0, 255.0) as u8;
                    }
                }
            }
            let id = format!("avtr_00000000-0000-4000-8000-{:012}", i);
            let image = ColorImage::from_rgb([w, h], &pixels);
            let sum = thumb_cache::sum(&image);
            let tex = ctx.load_texture(*n, image, egui::TextureOptions::LINEAR);
            if name == "projects-revisit" {
                // Asked for again: the same picture, but Nova's, changed on VRChat meanwhile (its colours turned).
                if i == 2 {
                    let turned: Vec<u8> = pixels.chunks_exact(3).flat_map(|c| [c[2], c[0], c[1]]).collect();
                    let image = ColorImage::from_rgb([w, h], &turned);
                    let sum = thumb_cache::sum(&image);
                    self.fixture_arrivals.push((id.clone(), ctx.load_texture("Nova changed", image, egui::TextureOptions::LINEAR), sum));
                } else {
                    self.fixture_arrivals.push((id.clone(), tex.clone(), sum));
                }
            }
            self.thumb_sums.insert(id.clone(), sum);
            self.thumbs.insert(id, tex);
        }
        self.view.repos = vec![
            vpm::Repository {
                name: "VRChat official".into(), // i18n: not shown (sample data of the screenshot scenes)
                url: "https://packages.vrchat.com/official".into(),
                id: "official".into(),
                enabled: true,
                builtin: true,
            },
            vpm::Repository {
                name: "VRChat curated".into(), // i18n: not shown (sample data of the screenshot scenes)
                url: "https://packages.vrchat.com/curated".into(),
                id: "curated".into(),
                enabled: false,
                builtin: true,
            },
            vpm::Repository { name: "Orbiters".into(), url: vpm::ORBITERS_REPOSITORY.into(), id: "orbiters".into(), enabled: true, builtin: false },
        ];
        self.view.packages = [
            ("com.vrchat.avatars", "VRChat SDK – Avatars", Some("3.9.0"), vec!["3.9.0", "3.8.2", "3.8.1", "3.7.6"]), // i18n: not shown (sample data of the screenshot scenes)
            ("com.vrchat.base", "VRChat SDK – Base", Some("3.9.0"), vec!["3.9.0", "3.8.2", "3.8.1", "3.7.6"]), // i18n: not shown (sample data of the screenshot scenes)
            ("orbiters.toolkit", "Orbiters Toolkit", Some("0.5.0"), vec!["0.6.0-beta.2", "0.5.0", "0.4.5"]),
            ("orbiters.myavatar", "My Avatar", Some("0.9.14"), vec!["0.9.14", "0.9.12", "0.8.0"]),
            ("com.vrcfury.vrcfury", "VRCFury", Some("1.1434.0"), vec!["1.1434.0", "1.1300.0"]),
            ("orbiters.mixer", "Mixer", None, vec!["0.7.0", "0.6.2"]),
            ("orbiters.refit", "ReFit", None, vec!["0.7.3", "0.7.2"]),
            ("com.poiyomi.toon", "Poiyomi Toon Shader", None, vec!["9.2.67"]), // i18n: not shown (sample data of the screenshot scenes)
        ]
        .into_iter()
        .map(|(n, d, v, versions)| vpm::Package {
            name: n.into(),
            display_name: d.into(),
            installed: v.map(Into::into),
            versions: versions.into_iter().map(Into::into).collect(),
            ..Default::default()
        })
        .collect();
        // Creator Companion's covers on the templates (stand-ins; `-covers` reads VCC's own files when it is installed,
        // `-novcc` has none, as a computer without VCC).
        let template = |name: &str, id: &str, unity: &str, builtin: bool| templates::Template {
            name: name.into(),
            unity: unity.into(),
            builtin,
            id: id.into(),
            banner: Some(PathBuf::from(format!("covers/{id}.png"))),
            ..Default::default()
        };
        self.templates = vec![
            template(tr("VRChat Avatar Project"), "com.vrchat.template.avatar", "2022.3.22f1", true),
            template(tr("VRChat World Project"), "com.vrchat.template.world", "2022.3.22f1", true),
            template("Studio base", "com.studio.template.base", "", false), // i18n: not shown (sample data of the screenshot scenes)
        ];
        let app = orbiters_projects::vcc_app_dir().filter(|_| name == "projects-new-covers");
        for (i, t) in self.templates.iter_mut().enumerate() {
            if name.ends_with("-novcc") {
                t.banner = None;
                continue;
            }
            let real = app.as_ref().and_then(|app| templates::banner(app, &t.id)).and_then(|f| image::open(f).ok()).map(|i| {
                let i = i.to_rgba8();
                ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i)
            });
            let cover = real.unwrap_or_else(|| stand_in_cover(i));
            let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
            self.banners.insert(t.banner.clone().unwrap(), ctx.load_texture(format!("fixture-cover-{i}"), cover, options));
        }
        for (package, look) in [
            ("com.vrchat.avatars", Look::Picture([30., 90., 200.])),
            ("com.vrchat.base", Look::Picture([30., 90., 200.])),
            ("orbiters.toolkit", Look::Wings),
            ("orbiters.myavatar", Look::Wings),
            (MIXER, Look::Wings),
            ("com.vrcfury.vrcfury", Look::Mark([24., 24., 28.])),
            ("com.poiyomi.toon", Look::Mark([255., 120., 190.])),
        ] {
            self.icons.insert(package.into(), stand_in_icon(ctx, package, look));
        }
        for (url, look) in [
            ("https://packages.vrchat.com/official", Look::Picture([30., 90., 200.])),
            (vpm::ORBITERS_REPOSITORY, Look::Wings),
            ("https://vcc.vrcfury.com", Look::Mark([24., 24., 28.])),
            ("https://poiyomi.github.io/vpm/index.json", Look::Mark([255., 120., 190.])),
        ] {
            self.repo_icons.insert(url.into(), stand_in_icon(ctx, &format!("repo-{url}"), look));
        }
        self.new_location = STAND_IN_PROJECTS.into();
        self.new_name = "My new avatar".into(); // i18n: not shown (sample data of the screenshot scenes)
        let known = vec![
            network::Listing {
                name: "VRCFury".into(),
                url: "https://vcc.vrcfury.com".into(),
                description: "Avatar tools and setup helpers".into(), // i18n: not shown (sample data of the screenshot scenes)
                ..Default::default()
            },
            network::Listing {
                name: "Poiyomi".into(), // i18n: not shown (sample data of the screenshot scenes)
                url: "https://poiyomi.github.io/vpm/index.json".into(),
                description: "Poiyomi Toon and Pro shaders".into(), // i18n: not shown (sample data of the screenshot scenes)
                ..Default::default()
            },
        ];
        let public = vec![network::Listing {
            name: "Orbiters".into(),
            url: vpm::ORBITERS_REPOSITORY.into(),
            description: "My Avatar, Toolkit, Mixer and more".into(), // i18n: not shown (sample data of the screenshot scenes)
            ..Default::default()
        }];
        self.set_catalog(network::Catalog { known, public, errors: vec![] });
        let first = self.scan.projects[0].clone();
        let flow = |unity_open: bool, result: Option<(setup::Status, &str)>, packages_only: bool| Flow {
            project: first.clone(),
            avatar: first.avatars[0].clone(),
            request: (!packages_only).then(|| "00000000-0000-4000-8000-000000000001".to_string()),
            unity_open,
            result: result.map(|(status, message)| setup::ResultFile {
                schema: 1,
                id: "00000000-0000-4000-8000-000000000001".into(),
                status,
                message: message.into(),
                finished_utc: "2026-10-29T10:00:00Z".into(),
                installed: vec![], reason: None, unity_server: None, avatars: vec![],
            }),
            packages_only,
            warning: None,
            acknowledged: true,
            update: None,
            sent: None,
            progress: None,
            since: Instant::now(),
            reached: None,
            ended: false,
            unity: Default::default(),
        };
        let now = discovery::now();
        let commit = |short: &str, author: &str, ago: u64, subject: &str, body: &str| git::Commit {
            hash: format!("{short}{}", "0".repeat(33)),
            short: short.into(),
            author: author.into(),
            email: format!("{}@example.com", author.to_lowercase()),
            time: now - ago,
            subject: subject.into(),
            body: body.into(),
        };
        self.git = Some(git::Repo {
            branch: Some("main".into()),
            upstream: Some("origin/main".into()),
            ahead: 2,
            behind: 0,
            changes: 3,
            commits: vec![
                commit(
                    "8e21f0a",
                    "Juno", // i18n: not shown (sample data of the screenshot scenes)
                    2 * 3600,
                    "Save MoonlitCanine's outfit with the new hoodie and its expression menu", // i18n: not shown (sample data of the screenshot scenes)
                    "The hoodie's materials moved to Poiyomi 9.2, its toggles to the expression menu.\nChecked in Build & Test.", // i18n: not shown (sample data of the screenshot scenes)
                ),
                commit("620df02", "Juno", 26 * 3600, "Add the expression menu", ""), // i18n: not shown (sample data of the screenshot scenes)
                commit("1b9c4d3", "Nova", 3 * 86400, "Texture pass on the hoodie", "Albedo and normal maps redone at 2K."), // i18n: not shown (sample data of the screenshot scenes)
                commit("77aa310", "Juno", 9 * 86400, "Import the base avatar", ""), // i18n: not shown (sample data of the screenshot scenes)
            ],
            web: Some("https://github.com/Orbiters-cc/my-avatars".into()),
            host: Some("github.com".into()),
        });
        // The world project's own thumbnail (My World's), a stand-in.
        if let Some(w) = self.scan.projects.iter_mut().find(|p| p.kind == discovery::Kind::Worlds) {
            w.worlds = vec![Avatar { id: "wrld_00000000-0000-4000-8000-000000000001".into(), name: "Moonlight".into(), ..Default::default() }]; // i18n: not shown (sample data of the screenshot scenes)
            let (wd, ht) = (480usize, 360usize);
            let mut pixels = vec![0u8; wd * ht * 3];
            for y in 0..ht {
                for x in 0..wd {
                    let (fx, fy) = (x as f32 / wd as f32, y as f32 / ht as f32);
                    let moon = ((fx - 0.72).powi(2) + (fy - 0.28).powi(2)).sqrt() < 0.09;
                    let hill = fy > 0.68 + 0.08 * (fx * 6.0).sin() * (1.0 - fx);
                    let sky = [20.0 + 60.0 * fy, 24.0 + 40.0 * fy, 60.0 + 90.0 * fy];
                    let c = if moon {
                        [235.0, 232.0, 210.0]
                    } else if hill {
                        [16.0, 22.0 + 30.0 * fy, 30.0]
                    } else {
                        sky
                    };
                    for k in 0..3 {
                        pixels[(y * wd + x) * 3 + k] = c[k] as u8;
                    }
                }
            }
            self.thumbs
                .insert(w.worlds[0].id.clone(), ctx.load_texture("fixture-world", ColorImage::from_rgb([wd, ht], &pixels), egui::TextureOptions::LINEAR));
        }
        // A project whose avatars have no picture but one (Enzo's MCB Test): the cover shows that one alone.
        if let Some(p) = self.scan.projects.get_mut(5) {
            for (k, a) in p.avatars.iter_mut().enumerate().skip(1) {
                a.id = format!("avtr_00000000-0000-4000-8000-1000000000{k:02}");
            }
        }
        match name {
            "projects-detail" | "projects-packages" | "projects-narrow-detail" | "projects-dropdown" => {
                self.selected = Some(first.path.clone());
                self.scroll_to_packages = matches!(name, "projects-packages" | "projects-dropdown");
            }
            // The Packages card whole, its Check now row in sight (batch 1201 F).
            "projects-packages-check" => {
                self.selected = Some(first.path.clone());
                self.scroll_to_packages = true;
                let mut kept = 0;
                for p in self.view.packages.iter_mut().filter(|p| p.installed.is_some()) {
                    kept += 1;
                    if kept > 2 {
                        p.installed = None;
                    }
                }
            }
            // Duplicated, created or added here, and not in Creator Companion's list.
            "projects-only-here" => {
                self.scan.companion = true;
                if let Some(p) = self.scan.projects.first_mut() {
                    p.shared = false;
                }
                self.selected = Some(first.path.clone());
            }
            "projects-loading" => {
                // The first look ever: nothing kept from a run before.
                self.scan.projects.clear();
                self.scan.last_full = 0;
                self.fixture_scanning = true;
            }
            "projects-scanning" => self.fixture_scanning = true,
            "projects-empty" => self.scan.projects.clear(),
            "projects-panel-loading" => {
                self.selected = Some(first.path.clone());
                self.view.packages.clear();
                self.git = None;
                self.fixture_view_loading = true;
            }
            // Batch 1203: the Avatars card says which avatar carries N4N0 (and its version), which has none, and which is not known yet.
            "projects-n4n0-on" => {
                use orbiters_projects::gallery_updates::N4n0On;
                self.selected = Some(first.path.clone());
                let on = first.avatars.iter().enumerate().map(|(i, a)| {
                    let on = match i {
                        0 => N4n0On::Yes { version: Some("1.0.26".into()) },
                        1 => N4n0On::Unknown,
                        _ => N4n0On::No,
                    };
                    (a.id.clone(), on)
                });
                self.n4n0_on = Some((first.path.clone(), on.collect()));
            }
            // Batch 1213: the cards' Update: offered (one asset, two), under way with its dialog closed, stopped, done.
            name if name.starts_with("projects-card-updat") => {
                use orbiters_projects::gallery_updates::{Carried, Release, Update};
                let with_avatars: Vec<Project> = self.scan.projects.iter().filter(|p| p.registered && !p.avatars.is_empty()).cloned().collect();
                let offer = |p: &Project, asset_id: u64, asset: &str, from: &str, to: &str| Update {
                    carried: Carried {
                        avatar_id: p.avatars[0].id.clone(),
                        avatar_name: p.avatars[0].name.clone(),
                        scene: "Assets/Avatar.unity".into(),
                        asset_id,
                        name: asset.into(),
                        version: from.into(),
                    },
                    latest: to.into(),
                    notes: vec![Release { version: to.into(), title: asset.into(), changelog: String::new() }],
                };
                let (a, b) = (with_avatars[0].clone(), with_avatars[1].clone());
                let look = |p: &Project, updates: Vec<Update>| super::gallery_card::Look { path: p.path.clone(), updates, in_place: true };
                // Once it is on the avatar, the gallery asked again no longer offers it.
                let first_offers = if name == "projects-card-updated" { vec![] } else { vec![offer(&a, 30, "N4N0", "1.0.19", "1.0.27")] };
                self.asset_looks.insert(a.path.clone(), look(&a, first_offers));
                self.asset_looks.insert(b.path.clone(), look(&b, vec![offer(&b, 30, "N4N0", "1.0.25", "1.0.27"), offer(&b, 41, "Avatar gun", "1.2.0", "1.3.1")])); // i18n: not shown (sample data of the screenshot scenes)
                let item = super::gallery_card::ItemUpdate { asset_id: 30, name: "N4N0".into(), from: "1.0.19".into(), to: "1.0.27".into() };
                let flow = |progress: Option<setup::Progress>, result: Option<(setup::Status, &str)>| Flow {
                    project: a.clone(),
                    avatar: a.avatars[0].clone(),
                    request: Some("00000000-0000-4000-8000-000000000003".into()),
                    unity_open: true,
                    result: result.map(|(status, message)| setup::ResultFile {
                        schema: 1,
                        id: "00000000-0000-4000-8000-000000000003".into(),
                        status,
                        message: message.into(),
                        finished_utc: "2026-12-11T10:00:00Z".into(),
                        installed: vec![], reason: None, unity_server: None, avatars: vec![],
                    }),
                    packages_only: false,
                    acknowledged: false,
                    warning: None,
                    update: Some(item.clone()),
                    sent: None,
                    progress,
                    since: Instant::now(),
                    reached: None,
                    ended: false,
                    unity: Default::default(),
                };
                self.flow = match name {
                    "projects-card-updating" => Some(flow(Some(setup::Progress::Working { step: None, asks: None, held: false }), None)),
                    "projects-card-update-failed" => Some(flow(None, Some((setup::Status::Failed, "The avatar's scene has unsaved changes: save it in Unity, then try again.")))), // i18n: not shown (sample data of the screenshot scenes)
                    "projects-card-updated" => Some(flow(Some(setup::Progress::Reached { version: "1.0.27".into() }), None)),
                    _ => None,
                };
            }
            name if name.starts_with("projects-asset-") => {
                use orbiters_projects::gallery_updates::{Carried, Release, Update};
                self.selected = Some(first.path.clone());
                // The first avatar carries N4N0 1.0.23: its row offers the update rather than Add N4N0.
                if let Some(a) = first.avatars.first() {
                    let on = [(a.id.clone(), orbiters_projects::gallery_updates::N4n0On::Yes { version: Some("1.0.23".into()) })];
                    self.n4n0_on = Some((first.path.clone(), on.into_iter().collect()));
                }
                let carried = Carried {
                    avatar_id: first.avatars.first().map(|a| a.id.clone()).unwrap_or_default(),
                    avatar_name: first.avatars.first().map(|a| a.name.clone()).unwrap_or_default(),
                    scene: "Assets/Avatar.unity".into(),
                    asset_id: 30,
                    name: "N4N0".into(),
                    version: "1.0.23".into(),
                };
                let release = |version: &str, changelog: &str| Release { version: version.into(), title: "N4N0".into(), changelog: changelog.into() };
                let notes = vec![
                    release("1.0.25", "The world anchor: with Orbiters - N4N0, a 3D picture shown in VR stays where it is in VRChat's world as you walk, turn, jump or fall.\nNo synced bits; its contacts are local and don't count in VRChat's performance rank."), // i18n: not shown (sample data of the screenshot scenes)
                    release("1.0.24", "Carries the avatar gun's receiver: another player's avatar gun can change your avatar, as your settings allow."), // i18n: not shown (sample data of the screenshot scenes)
                ];
                let update = Update { carried: carried.clone(), latest: "1.0.25".into(), notes };
                let in_place = name != "projects-asset-update-old";
                self.asset_looks.insert(first.path.clone(), super::gallery_card::Look { path: first.path.clone(), updates: vec![update], in_place });
                if name.starts_with("projects-asset-updating") {
                    let avatar = Avatar { id: carried.avatar_id.clone(), name: carried.avatar_name.clone(), scene: carried.scene.clone(), ..Avatar::default() };
                    let item = super::gallery_card::ItemUpdate { asset_id: 30, name: "N4N0".into(), from: "1.0.23".into(), to: "1.0.25".into() };
                    // Batch 1202: the question unanswered for minutes, My Avatar at work, the version reached by the person's own press.
                    let (progress, since) = match name {
                        "projects-asset-updating-lost" => (None, Instant::now().checked_sub(Duration::from_secs(300)).unwrap_or_else(Instant::now)),
                        "projects-asset-updating-working" => (Some(setup::Progress::Working { step: Some("Importing N4N0 1.0.25…".into()), asks: None, held: false }), Instant::now()), // i18n: not shown (sample data of the screenshot scenes)
                        "projects-asset-updating-reached" => (Some(setup::Progress::Reached { version: "1.0.25".into() }), Instant::now()),
                        _ => (None, Instant::now()),
                    };
                    self.flow = Some(Flow { project: first.clone(), avatar, request: Some("00000000-0000-4000-8000-000000000002".into()), unity_open: true, result: None, packages_only: false, acknowledged: false, warning: None, update: Some(item), sent: None, progress, since, reached: None, ended: false, unity: Default::default() });
                    self.modal = Some(Modal::Setup);
                }
            }
            name if name.starts_with("projects-unity-") => {
                use orbiters_projects::starting::{Verdict, Waiting};
                self.selected = Some(first.path.clone());
                let pid = 4242;
                self.sessions.insert(first.path.clone(), (editor::Session::Open { pid }, None));
                let log = Some(PathBuf::from(r"C:\Users\Avatar\AppData\Local\Unity\Editor\Editor.log")); // i18n: not shown (sample data of the screenshot scenes)
                match name {
                    "projects-unity-stuck" => {
                        let who = orbiters_projects::starting::Identity { pid, started: 1_764_600_000, command: vec!["Unity.exe".into(), "-projectPath".into(), first.path.display().to_string()] };
                        self.verdicts.insert(first.path.clone(), Verdict::Stuck { who, log });
                    }
                    "projects-unity-waiting" => {
                        self.verdicts.insert(first.path.clone(), Verdict::Opening { pid, asking: false });
                        self.fixture_waiting = Some(Waiting::ForUnity);
                        self.fixture_action = Some(tr!("Updating {n} packages…", n = 3));
                    }
                    _ => {}
                }
            }
            name if name.starts_with("projects-opening-") => {
                use orbiters_projects::unity_install::{End, Step, Wanted};
                self.selected = Some(first.path.clone());
                let wanted = Wanted { version: first.unity.clone(), changeset: Some("887be4894c44".into()), project: first.path.clone(), name: first.name.clone() };
                let gb = 1_000_000_000u64;
                let (step, ended) = match name {
                    "projects-opening-installing" => (Some(Step::Editor { percent: 43, installing: false, bytes: 3_813_490_806 }), None),
                    "projects-opening-licence" => (Some(Step::Licence { signed_in: false }), None),
                    "projects-opening-room" => (None, Some(End::Room { at: "/Applications/Unity/Hub/Editor".into(), need: 16 * gb, free: Some(9 * gb) })),
                    "projects-opening-failed" => (None, Some(End::Failed("Unity Hub could not install it: the connection was lost.".into()))), // i18n: not shown (sample data of the screenshot scenes)
                    _ => (None, None),
                };
                self.opening = super::opening::Opening::fixture(wanted.clone(), step, ended);
                #[cfg(target_os = "macos")]
                if name == "projects-opening-rosetta" {
                    let need = orbiters_projects::rosetta::NeedsRosetta { version: wanted.version.clone(), program: "UnityPackageManager".into() };
                    self.opening.note = Some(super::opening::Note::of(&first, &need.into()));
                }
                if matches!(name, "projects-opening-missing" | "projects-opening-elsewhere" | "projects-opening-scrolled") {
                    self.opening.offers = Some(name != "projects-opening-elsewhere");
                    let error = anyhow::Error::new(orbiters_projects::unity_install::NotInstalled {
                        version: wanted.version.clone(),
                        revision: wanted.changeset,
                        found: None,
                        words: tr!("Unity {version} is not installed. Open Unity Hub to install this version.", version = wanted.version),
                    });
                    self.opening.note = Some(super::opening::Note::of(&first, &error));
                }
            }
            "projects-error" => {
                self.error = Some("Creator Companion's project list cannot be read now: its projects are shown as they last were.".into()); // i18n: not shown (sample data of the screenshot scenes)
                self.scan.warnings = vec!["D: could not be searched: access denied".into()]; // i18n: not shown (sample data of the screenshot scenes)
            }
            "projects-busy" => {
                self.selected = Some(first.path.clone());
                self.fixture_action = Some(tr!("Duplicating {name}…", name = SAMPLE_PROJECT));
                *self.copy_progress.locked() = templates::Progress {
                    copied: 1840,
                    total: 4310,
                    file: "Assets/MoonlitCanine/Textures/Body_Albedo.png".into(),
                    phase: String::from(mark("Copying project")),
                    ..Default::default()
                };
            }
            "projects-search" => self.query = "avatar".into(),
            "projects-avatar-menu" => self.selected = Some(first.path.clone()),
            "projects-crossfade" => {
                self.fixture_later = std::mem::take(&mut self.thumbs);
                self.fixture_icons_later = std::mem::take(&mut self.icons);
                self.selected = Some(first.path.clone());
                self.scroll_to_packages = true;
            }
            "projects-new-covers" | "projects-new-novcc" => self.modal = Some(Modal::New),
            "projects-new-loading" => {
                self.modal = Some(Modal::New);
                self.fixture_banners_later = std::mem::take(&mut self.banners);
            }
            "projects-icons-live" => {
                // The packages' real listings and websites, their icons looked for as the page does.
                self.selected = Some(first.path.clone());
                self.scroll_to_packages = true;
                self.icons.clear();
                self.fixture_live_icons = true;
                for p in &mut self.view.packages {
                    let (repository, author, site) = match p.name.as_str() {
                        n if n.starts_with("com.vrchat.") => (None, Some("https://github.com/vrchat/packages"), None),
                        n if n.starts_with("orbiters.") => (Some(vpm::ORBITERS_REPOSITORY), Some("https://orbiters.cc"), None),
                        "com.vrcfury.vrcfury" => (None, None, Some("https://vrcfury.com")),
                        "com.poiyomi.toon" => (None, Some("https://github.com/poiyomi/PoiyomiToonShader"), None),
                        _ => (None, None, None),
                    };
                    p.repository = repository.map(Into::into);
                    p.author_url = author.map(Into::into);
                    p.site_url = site.map(Into::into);
                }
            }
            "projects-repos-novcc" => {
                self.modal = Some(Modal::Repos);
                self.view.repos.retain(|r| r.builtin);
                self.view.repos.iter_mut().for_each(|r| r.enabled = true);
            }
            "projects-mixer" => {
                self.selected = Some(first.path.clone());
                self.scroll_to_mixer = true;
                self.mixer_info = true;
            }
            "projects-mixer-installed" => {
                self.selected = Some(first.path.clone());
                if let Some(p) = self.view.packages.iter_mut().find(|p| p.name == MIXER) {
                    p.installed = Some("0.7.0".into());
                }
            }
            "projects-mixer-adding" => {
                self.selected = Some(first.path.clone());
                self.scroll_to_mixer = true;
                self.busy_package = Some(MIXER.into());
                self.fixture_action = Some(tr("Adding Mixer…").into());
            }
            "projects-mixer-open-mid" | "projects-mixer-open" | "projects-mixer-fold-mid" => {
                self.selected = Some(first.path.clone());
                self.scroll_to_mixer = true;
            }
            "projects-repos" => self.modal = Some(Modal::Repos),
            "projects-repos-cards"
            | "projects-repos-scrolled"
            | "projects-repos-search"
            | "projects-repos-search-japanese"
            | "projects-repos-search-owner"
            | "projects-repos-nothing"
            | "projects-repos-many"
            | "projects-repos-added"
            | "projects-repos-unreachable"
            | "projects-repos-partly"
            | "projects-repos-bare" => self.stage_repo_cards(ctx, name),
            "projects-panel-cut" | "projects-panel-cut-top" => {
                self.selected = Some(first.path.clone());
                self.scroll_to_packages = name == "projects-panel-cut";
            }
            "projects-repos-crossfade" => {
                self.modal = Some(Modal::Repos);
                self.fixture_repo_icons_later = std::mem::take(&mut self.repo_icons);
            }
            "projects-repos-live" => {
                // The repositories' real websites, their icons looked for as the dialog does.
                self.modal = Some(Modal::Repos);
                self.repo_icons.clear();
                self.fixture_live_icons = true;
            }
            "projects-commits" | "projects-commits-mid" | "projects-commits-open" | "projects-commits-narrow" => {
                self.selected = Some(first.path.clone());
                self.scroll_to_commits = true;
                if name == "projects-commits-open" {
                    let hash = self.git.as_ref().map(|g| g.commits[0].hash.clone()).unwrap_or_default();
                    self.commit_open.insert(hash);
                }
            }
            "projects-world" => {
                let world = self.scan.projects.iter().find(|p| p.kind == discovery::Kind::Worlds).map(|p| p.path.clone());
                self.selected = world;
                self.git = None;
            }
            "projects-repos-loading" => {
                self.modal = Some(Modal::Repos);
                self.set_catalog(network::Catalog::default());
                self.catalog_job = Job::spawn(ctx, || {
                    std::thread::sleep(Duration::from_secs(3600));
                    network::Catalog::default()
                });
            }
            "projects-new" => self.modal = Some(Modal::New),
            "projects-new-custom" => {
                self.modal = Some(Modal::New);
                self.template_index = 2;
                self.new_name = "Studio/Base".into();
            }
            "projects-new-duplicate" => {
                self.modal = Some(Modal::New);
                self.duplicate = true;
                self.new_name = "My avatars copy".into(); // i18n: not shown (sample data of the screenshot scenes)
            }
            "projects-new-copying" => {
                self.modal = Some(Modal::New);
                self.duplicate = true;
                self.new_name = "My avatars copy".into(); // i18n: not shown (sample data of the screenshot scenes)
                self.fixture_action = Some(tr("Creating project…").into());
                *self.copy_progress.locked() = templates::Progress {
                    copied: 1840,
                    total: 4310,
                    file: "Assets/MoonlitCanine/Textures/Body_Albedo.png".into(),
                    phase: String::from(mark("Copying project")),
                    ..Default::default()
                };
            }
            "projects-avatars" => {
                self.modal = Some(Modal::Avatars);
                self.preselected = Some(first.avatars[0].id.clone());
            }
            // Batch 1209: asked from the camera's "Add N4N0 to my avatar": the avatar worn found in a project (selected, one press adds
            // it), and not found (nothing selected: the person picks).
            "projects-add-n4n0-worn" => {
                let worn = "avtr_00000000-0000-4000-8000-000000000000".to_string(); // i18n: not shown (sample data of the screenshot scenes)
                self.preselected = Some(worn.clone()).filter(|id| !self.copies(id).is_empty());
                self.asked_add = Some(Some(worn));
                self.modal = Some(Modal::Avatars);
            }
            "projects-add-n4n0-pick" => {
                self.preselected = None;
                self.asked_add = Some(Some("avtr_00000000-0000-4000-8000-999999999999".into())); // i18n: not shown (sample data of the screenshot scenes)
                self.modal = Some(Modal::Avatars);
            }
            "projects-avatars-loading" => {
                self.modal = Some(Modal::Avatars);
                self.scan.projects.clear();
                self.scan.last_full = 0;
                self.fixture_scanning = true;
            }
            "projects-avatars-empty" => {
                self.modal = Some(Modal::Avatars);
                self.scan.projects.clear();
            }
            "projects-choice" => {
                // An avatar saved in two projects.
                let id =
                    self.scan.projects.iter().flat_map(|p| p.avatars.iter()).map(|a| a.id.clone()).find(|id| self.copies(id).len() > 1).unwrap_or_default();
                self.choice = self.copies(&id).first().map(|(p, a)| (p.path.clone(), a.scene.clone()));
                self.modal = Some(Modal::ChooseProject(id));
            }
            "projects-installing" => {
                self.modal = Some(Modal::Setup);
                self.pending = Some((first.name.clone(), first.avatars[0].name.clone(), true));
                self.fixture_action = Some(tr("Installing My Avatar and preparing N4N0…").into());
            }
            "projects-setup" => {
                self.modal = Some(Modal::Setup);
                self.flow = Some(flow(true, None, false));
            }
            "projects-setup-closed" => {
                self.modal = Some(Modal::Setup);
                self.flow = Some(flow(false, None, false));
            }
            "projects-setup-several" | "projects-setup-several-some" => {
                self.modal = Some(Modal::Setup);
                let all = name == "projects-setup-several";
                let mut f = flow(true, Some((if all { setup::Status::Done } else { setup::Status::Failed }, "Unity's own words")), false); // i18n: not shown (sample data of the screenshot scenes)
                let copy = |scene: &str, done: bool, message: &str| setup::AvatarResult { name: "MoonlitCanine".into(), scene: format!("Assets/{scene}.unity"), done, message: message.into() }; // i18n: not shown (sample data of the screenshot scenes)
                if let Some(r) = f.result.as_mut() {
                    r.avatars = vec![copy("Main", true, ""), copy("Club", true, ""), copy("Winter", all, if all { "" } else { "The scene could not be saved: the file is read-only." })]; // i18n: not shown (sample data of the screenshot scenes)
                }
                self.flow = Some(f);
            }
            "projects-setup-done" => {
                self.modal = Some(Modal::Setup);
                self.flow = Some(flow(true, Some((setup::Status::Done, "N4N0 was added to MoonlitCanine and the scene was saved.")), false)); // i18n: not shown (sample data of the screenshot scenes)
            }
            "projects-setup-declined" => {
                self.modal = Some(Modal::Setup);
                self.flow = Some(flow(true, Some((setup::Status::Declined, "You chose Not now in Unity. Nothing was changed.")), false)); // i18n: not shown (sample data of the screenshot scenes)
            }
            "projects-setup-failed" => {
                self.modal = Some(Modal::Setup);
                self.flow = Some(flow(
                    true,
                    Some((setup::Status::Failed, "The avatar's descriptor could not be found in Assets/MoonlitCanine/Avatar.unity.")), // i18n: not shown (sample data of the screenshot scenes)
                    false,
                ));
            }
            "projects-installed" => {
                self.modal = Some(Modal::Setup);
                self.flow = Some(flow(false, None, true));
            }
            _ => {}
        }
        self.stage_panel(name);
        super::vrchat_picture::stage(self, name);
        if name.starts_with("projects-thumbshoot-") {
            if let Some(p) = self.scan.projects.first().cloned() {
                self.selected = Some(p.path.clone());
                if let Some(a) = p.avatars.first().cloned() {
                    self.photoshoot.stage(ctx, &p, &a, name);
                }
            }
        }
        self.stage_unity6(name);
        super::elsewhere::stage(self, name);
        if self.modal.is_some() {
            self.modal_serial = 1;
            self.modal_origin = Rect::from_center_size(ctx.content_rect().center() + egui::vec2(0.0, 120.0), egui::vec2(180.0, 44.0));
        }
    }
    /// The stand-ins of the panel's sizes, Blender links, worlds' captures and uploads, the Duplicate dialog and the
    /// hidden projects (`screenshot/projects_panel.rs`).
    fn stage_panel(&mut self, name: &str) {
        self.stage_packages(name);
        self.stage_storage(name);
        use crate::state::{MapsMine, UploadKind, UploadState, UploadStatus};
        use orbiters_core::maps::{MinePicture, MinePreview, MineWorld};
        // Every project measured (its Library a good part of it), but the one the panel measures in `-measuring`.
        for (i, p) in self.scan.projects.iter().enumerate() {
            let gb = [18.4, 3.1, 7.6, 12.9, 2.2, 5.4, 9.8][i % 7];
            let total = (gb * 1e9) as u64;
            self.sizes.insert(p.path.clone(), size::Size { total, library: total / 10 * 6, files: 40_000 + 23_000 * i as u64 });
        }
        // Nothing listed in this scene.
        let Some(first) = self.scan.projects.first().map(|p| p.path.clone()) else { return };
        let world = self.scan.projects.iter().find(|p| p.kind == discovery::Kind::Worlds).map(|p| p.path.clone());
        if let Some(w) = self.scan.projects.iter_mut().find(|p| p.kind == discovery::Kind::Worlds) {
            for a in &mut w.worlds {
                a.scene = "Assets/Scenes/Moonlight.unity".into();
            }
        }
        let world_id = "wrld_00000000-0000-4000-8000-000000000001".to_string();
        let now = discovery::now();
        let links = |project: &str| -> Vec<blender::Link> {
            let at = |file: &str| PathBuf::from(format!("{STAND_IN_PROJECTS}/{project}/{file}"));
            match project {
                "My avatars" => vec![ // i18n: not shown (sample data of the screenshot scenes)
                    blender::Link::new(
                        at("Assets/MCB/blenderProjects/MoonlitCanine_a4d47dec0b66/blend~/MoonlitCanine.blend"),
                        blender::Tool::Mcb,
                        Some("Assets/MoonlitCanine/Avatar.unity".into()),
                        Some("MoonlitCanine".into()),
                        now - 3 * 3600,
                    ),
                    blender::Link::new(
                        PathBuf::from(if cfg!(target_os = "macos") { "/Volumes/Archive/Blender/Hoodie outfit.blend" } else { "H:/Blender/Hoodie outfit.blend" }),
                        blender::Tool::Mixer,
                        Some("Assets/MoonlitCanine/Avatar.unity".into()),
                        None,
                        now - 2 * 86400,
                    ),
                ],
                _ => vec![blender::Link::new(
                    at("Assets/Orbiters/Mixer/Blender/0b4e0f0e2c8d4a51b6f0a4c7d1e2f3a4/blend~/Moonlight.blend"),
                    blender::Tool::Mixer,
                    Some("Assets/Scenes/Moonlight.unity".into()),
                    None,
                    now - 26 * 3600,
                )],
            }
        };
        let here = super::world_card::Here {
            name: Some("Moonlight".into()), // i18n: not shown (sample data of the screenshot scenes)
            captures: vec![
                super::world_card::Capture { dir: PathBuf::from("captures/moonlight-2"), when: "28 Oct 2026, 21:14".into(), splats: Some(1_240_000) }, // i18n: not shown (sample data of the screenshot scenes)
                super::world_card::Capture { dir: PathBuf::from("captures/moonlight-1"), when: "21 Oct 2026, 19:02".into(), splats: Some(860_000) }, // i18n: not shown (sample data of the screenshot scenes)
                super::world_card::Capture { dir: PathBuf::from("captures/moonlight-0"), when: "20 Oct 2026, 22:40".into(), splats: None }, // i18n: not shown (sample data of the screenshot scenes)
            ],
            pictures: 23,
            folder: None,
        };
        let mine = |preview: bool, pictures: u64| MapsMine {
            worlds: vec![MineWorld {
                world_id: world_id.clone(),
                preview: preview.then(|| MinePreview { id: 1, splats: 1_240_000, ..Default::default() }),
                pictures: (0..pictures).map(|id| MinePicture { id, source_hash: format!("{id:064x}") }).collect(),
            }],
            error: None,
        };
        let upload = |state: UploadState| UploadStatus {
            id: 7,
            world_id: world_id.clone(),
            world_name: "Moonlight".into(), // i18n: not shown (sample data of the screenshot scenes)
            kind: UploadKind::Pictures,
            paths: (0..4).map(|i| PathBuf::from(format!("VRChat/2026-10/VRChat_2026-10-28_21-1{i}.png"))).collect(),
            sent: 45,
            total: 100,
            state,
        };
        match name {
            "projects-size" | "projects-size-measuring" => {
                self.selected = Some(first.clone());
                if name == "projects-size-measuring" {
                    self.sizes.remove(&first);
                }
            }
            "projects-avatars-links" => {
                self.selected = Some(first.clone());
                self.links = links("My avatars"); // i18n: not shown (sample data of the screenshot scenes)
                self.links_of = Some(first.clone());
            }
            "projects-worlds"
            | "projects-worlds-sharing"
            | "projects-worlds-done"
            | "projects-worlds-failed"
            | "projects-worlds-new"
            | "projects-worlds-signed-out"
            | "projects-worlds-capture-menu" => {
                self.selected = world.clone();
                self.git = None;
                self.links = links("Moonlight world"); // i18n: not shown (sample data of the screenshot scenes)
                self.links_of = world.clone();
                self.here.insert(world_id.clone(), here);
                self.fixture_maps = Some(if name == "projects-worlds-new" { MapsMine::default() } else { mine(true, 12) });
                self.fixture_uploads = match name {
                    "projects-worlds-sharing" => vec![upload(UploadState::Sending)],
                    "projects-worlds-done" => vec![upload(UploadState::Done { added: 4, skipped: 1 })],
                    "projects-worlds-failed" => vec![upload(UploadState::Failed { message: "Orbiters could not be reached. Try again shortly.".into() })], // i18n: not shown (sample data of the screenshot scenes)
                    _ => vec![],
                };
            }
            "projects-duplicate" | "projects-duplicate-taken" | "projects-duplicate-library" | "projects-duplicate-copying" => {
                self.selected = Some(first.clone());
                self.modal = Some(Modal::Duplicate(first.clone()));
                let copy = if name == "projects-duplicate-taken" { "Weekend avatar" } else { "My avatars copy" }; // i18n: not shown (sample data of the screenshot scenes)
                self.dup = Dup {
                    name: copy.into(),
                    location: STAND_IN_PROJECTS.into(),
                    library: name == "projects-duplicate-library",
                    checked: Some((STAND_IN_PROJECTS.into(), copy.into(), name == "projects-duplicate-taken", Some(size::Room { free: 412_000_000_000, unit: 4096 }))),
                    ..Default::default()
                };
                if name == "projects-duplicate-copying" {
                    self.fixture_action = Some(tr!("Duplicating {name}…", name = SAMPLE_PROJECT));
                    *self.copy_progress.locked() = templates::Progress {
                        copied: 1840,
                        total: 4310,
                        file: "Assets/MoonlitCanine/Textures/Body_Albedo.png".into(),
                        phase: String::from(mark("Copying project")),
                    ..Default::default()
                    };
                }
            }
            "projects-hidden" | "projects-hidden-shown" | "projects-hidden-press" => {
                for p in [1, 4] {
                    if let Some(p) = self.scan.projects.get(p) {
                        self.hidden.insert(discovery::key(&p.path));
                    }
                }
                self.show_hidden = name == "projects-hidden-shown";
            }
            "projects-header-blur" => {
                self.selected = Some(first.clone());
                self.scroll_gallery = Some(250.0);
            }
            _ => {}
        }
    }
    /// Screenshots: what the person does at `frame` of the scenario `name` (a press on a control where it was drawn,
    /// the pointer over a card), for states reached through the interface and frames in the middle of their motion.
    pub fn stage_frame(&mut self, name: &str, frame: u32) -> Option<Poke> {
        if let Some(poke) = self.stage_storage_frame(name, frame) {
            return Some(poke);
        }
        // The page left (frame 50) and entered again (62, the harness), then what a new VRChat session does (80): the
        // scan's list again and every picture asked for again, as `poll` takes them.
        // Right-click menus: a project card's, a found project's, an avatar's row.
        match (name, frame) {
            ("projects-elsewhere-menu", 40) => return self.anchors.get("elsewhere-card-0").map(|r| Poke::Context(r.center())),
            ("projects-card-menu", 40) => return self.anchors.get("card-1").map(|r| Poke::Context(r.center())),
            ("projects-unity-menu", 40) => return self.anchors.get("card-0").map(|r| Poke::Context(r.center())),
            ("projects-avatar-menu", 50) => return self.anchors.get("vrchat-picture-0").map(|r| Poke::Context(r.center() + egui::vec2(220.0, 0.0))),
            _ => {}
        }
        if name == "projects-revisit" && frame == 80 {
            self.scan = self.scan.clone();
            self.thumb_ids.clear();
            for (id, tex, sum) in std::mem::take(&mut self.fixture_arrivals) {
                self.put_thumb(id, tex, sum);
            }
        }
        if name == "projects-crossfade" && frame == 60 {
            self.thumbs = std::mem::take(&mut self.fixture_later);
            self.icons = std::mem::take(&mut self.fixture_icons_later);
        }
        self.stage_repo_query(name, frame);
        if name == "projects-repos-crossfade" && frame == 60 {
            self.repo_icons = std::mem::take(&mut self.fixture_repo_icons_later);
        }
        if name == "projects-new-loading" && frame == 60 {
            self.banners = std::mem::take(&mut self.fixture_banners_later);
        }
        // Mixer added: its card folds away.
        if name == "projects-mixer-fold-mid" && frame == 60 {
            if let Some(p) = self.view.packages.iter_mut().find(|p| p.name == MIXER) {
                p.installed = Some("0.7.0".into());
            }
        }
        if name.starts_with("projects-vrchat-picture") || name.starts_with("projects-thumbshoot-hover") {
            return super::vrchat_picture::stage_frame(self, name, frame);
        }
        let at = |key: &str| self.anchors.get(key).map(|r| r.center());
        match (name, frame) {
            // The panel's edge dragged 160 points to the left, a frame at a time.
            ("projects-resize" | "projects-resize-mid", 50) => at("panel-grip").map(Poke::Hold),
            ("projects-resize" | "projects-resize-mid", 51..=58) => at("panel-grip").map(|p| Poke::Hover(p - egui::vec2(20.0 * (frame - 50) as f32, 0.0))),
            ("projects-new-mid" | "projects-new-open", 60) => at("new").map(Poke::Press),
            ("projects-repos-mid", 60) => at("repos").map(Poke::Press),
            ("projects-avatars-mid" | "projects-avatars-open", 60) => at("capture-card").map(Poke::Press),
            ("projects-sheet-mid" | "projects-sheet-open", 60) => at("card-1").map(Poke::Press),
            ("projects-switch-mid", 60) => at("card-1").map(Poke::Press),
            ("projects-press", 80) => at("card-1").map(Poke::Hold),
            ("projects-hover", 40..) => at("card-0").map(Poke::Hover),
            ("projects-dropdown", 60) => at("version-0").map(Poke::Press),
            ("projects-menu", 60) => at("project-menu").map(Poke::Press),
            ("projects-setup-from-panel", 60) => at("add-n4n0-0").map(Poke::Press),
            ("projects-mixer-open-mid" | "projects-mixer-open", 60) => at("mixer-info").map(Poke::Press),
            ("projects-worlds-capture-menu", 60) => at("world-capture-0").map(Poke::Press),
            ("projects-hidden-press", 60) => at("hidden-filter").map(Poke::Press),
            _ => None,
        }
    }
}
/// How a stand-in package icon looks (screenshots).
#[derive(Clone, Copy)]
pub(super) enum Look {
    /// A picture filling its tile: a gradient in this colour and a white speech bubble.
    Picture([f32; 3]),
    /// Orbiters' wings on a dark square, as orbiters.cc's icon.
    Wings,
    /// A diamond in this colour on nothing (a mark to frame).
    Mark([f32; 3]),
}

/// Where screenshots' stand-in projects say they are.
const SAMPLE_PROJECT: &str = "My avatars"; // i18n: not shown (the sample project of the screenshot scenes)
pub(super) const STAND_IN_PROJECTS: &str = if cfg!(target_os = "macos") { "/Users/juno/Unity projects" } else { "H:/Unity projects" }; // i18n: not shown (sample data of the screenshot scenes)

pub(super) fn stand_in_icon(ctx: &egui::Context, name: &str, look: Look) -> PackageIcon {
    let n = 96usize;
    let wings = orbiters_ui::n4n0_face::rasterize(64, 57, egui::Color32::WHITE);
    let mut rgba = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
            let c: [f32; 4] = match look {
                Look::Picture(c) => {
                    let bubble = (fx - 0.5).abs() < 0.3 && (fy - 0.47).abs() < 0.16 || ((fx - 0.4).abs() < 0.06 && fy > 0.6 && fy < 0.72);
                    if bubble {
                        [255.0, 255.0, 255.0, 255.0]
                    } else {
                        let k = 0.75 + 0.5 * (1.0 - fy);
                        [c[0] * k, c[1] * k, c[2] * k, 255.0]
                    }
                }
                Look::Wings => {
                    let (wx, wy) = (x as i64 - 16, y as i64 - 20);
                    let a = if (0..64).contains(&wx) && (0..57).contains(&wy) { wings.pixels[wy as usize * 64 + wx as usize].a() as f32 / 255.0 } else { 0.0 };
                    let bg = [18.0, 19.0, 24.0];
                    [bg[0] + (230.0 - bg[0]) * a, bg[1] + (230.0 - bg[1]) * a, bg[2] + (235.0 - bg[2]) * a, 255.0]
                }
                Look::Mark(c) => {
                    let d = (fx - 0.5).abs() + (fy - 0.5).abs();
                    let a = ((0.36 - d) * 60.0).clamp(0.0, 1.0) * if d < 0.16 { 0.0 } else { 1.0 };
                    [c[0], c[1], c[2], 255.0 * a]
                }
            };
            for k in 0..4 {
                rgba[(y * n + x) * 4 + k] = c[k].clamp(0.0, 255.0) as u8;
            }
        }
    }
    PackageIcon::load(ctx, name, &icons::Image { size: [n as u32, n as u32], rgba })
}

/// A stand-in template cover (screenshots): a 400 × 50 strip in the template's colour with soft lights.
fn stand_in_cover(i: usize) -> ColorImage {
    let (w, h) = (400usize, 50usize);
    let base = [[40., 70., 170.], [110., 60., 170.], [30., 120., 130.]][i % 3];
    let mut pixels = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let glow = (1.0 - ((fx - 0.75) * 3.0).powi(2) - ((fy - 0.4) * 1.6).powi(2)).max(0.0);
            let k = 0.45 + 0.35 * fx + 0.6 * glow;
            for c in 0..3 {
                pixels[(y * w + x) * 3 + c] = (base[c] * k).clamp(0.0, 255.0) as u8;
            }
        }
    }
    ColorImage::from_rgb([w, h], &pixels)
}

/// What a screenshot scenario does with the pointer on one frame.
#[derive(Clone, Copy, Debug)]
pub enum Poke {
    /// Pressed there, released on the next frame.
    Press(egui::Pos2),
    /// Pressed there and held.
    Hold(egui::Pos2),
    /// Over it.
    Hover(egui::Pos2),
    /// A right press there (a context menu), released on the next frame.
    Context(egui::Pos2),
}

#[cfg(test)]
mod thumbnail_tests {
    use super::*;

    #[test]
    fn projects_upload_rejects_an_older_refresh_result() {
        let mut state = State::default();
        let ctx = egui::Context::default();
        let id = "avtr_upload".to_string();
        let new = ColorImage::new([2, 2], vec![egui::Color32::GREEN; 4]);
        state.thumb_versions.lock().unwrap().insert(id.clone(), 1);
        state.set_thumb(&ctx, id.clone(), new, 123);
        let texture = state.thumbs[&id].id();
        let old = ColorImage::new([2, 2], vec![egui::Color32::RED; 4]);
        state.apply_thumb_batch(&ctx, (HashMap::from([(id.clone(), (old, 456))]), vec![], vec![], HashMap::new(), HashMap::new()));
        assert_eq!(state.thumbs[&id].id(), texture);
        assert_eq!(state.thumb_sums[&id], 123);
    }

    /// The repositories are downloaded again half an hour after the last time, on a frame asked for then. With the
    /// half hour past and another job in the way, that frame was asked for again at every frame, twenty a second,
    /// until the job ended.
    #[test]
    fn an_overdue_repository_refresh_held_up_by_a_job_asks_for_no_frame() {
        let ctx = egui::Context::default();
        let asked = |state: &mut State| -> Duration {
            let mut asked = Duration::ZERO;
            // egui's own first frames ask for more: what the last of a few asks is the page's.
            for frame in 0..5 {
                let mut out = ctx.run_ui(egui::RawInput { time: Some(frame as f64 / 60.0), ..Default::default() }, |ui| state.poll_updates(ui.ctx()));
                out.textures_delta.clear();
                asked = crate::pages::rest::asked(&out);
            }
            asked
        };
        let mut state = State::default();
        state.selected = Some(PathBuf::from("C:/Projects/Avatar"));
        // A check for updates that does not end: it stands in the refresh's way.
        let (hold, held) = mpsc::channel::<()>();
        state.updates_job = Job::spawn(&ctx, move || {
            let _ = held.recv();
            (PathBuf::new(), Err(String::new()))
        });
        // Twenty-nine minutes after the last download: a frame in a minute.
        let Some(recent) = Instant::now().checked_sub(REPOS_EVERY - Duration::from_secs(60)) else { return };
        state.repos_checked = Some(recent);
        let wait = asked(&mut state);
        assert!(wait > Duration::from_secs(50) && wait <= Duration::from_secs(61), "{wait:?}");
        // Thirty-one minutes after it, the check still running: nothing to do yet, and no frame asked for.
        let Some(overdue) = Instant::now().checked_sub(REPOS_EVERY + Duration::from_secs(60)) else { return };
        state.repos_checked = Some(overdue);
        assert_eq!(asked(&mut state), Duration::MAX, "an overdue refresh that cannot start asks for nothing");
        assert_eq!(state.repos_checked, Some(overdue), "and has not started");
        drop(hold);
    }

    #[test]
    fn projects_preload_timeout_is_only_waited_once() {
        let mut state = State::default();
        state.started = true;
        state.thumb_preload_waited = true;
        let (_tx, rx) = mpsc::channel();
        state.thumb_preload = Some(rx);
        // A hundred looks, each of which would wait [`PRELOAD_WAIT`] (25 s in all).
        let start = Instant::now();
        for _ in 0..100 {
            state.poll_thumbs(&egui::Context::default());
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
        assert!(state.thumb_preload.is_some());
    }

    /// Batch 1214: "1 image d'avatar n'a pas pu se charger : io: Peer disconnected." A picture whose loading failed is asked
    /// for again by itself after a growing wait, nothing said; only once the last try failed too the page says so, plainly,
    /// without the transport's words; Refresh asks again, with its tries anew.
    #[test]
    fn a_picture_that_failed_to_load_is_asked_again_before_anything_is_said() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        state.started = true;
        let ids = ["avtr_a", "avtr_b"].map(String::from);
        state.scan.projects.push(Project { avatars: ids.iter().map(|id| Avatar { id: id.clone(), ..Default::default() }).collect(), ..Default::default() });
        let fail = |state: &mut State| {
            let asked = state.pending_thumbnails();
            assert_eq!(asked, vec!["avtr_a".to_string()], "only the one that failed is asked for again");
            state.thumb_ids.extend(asked.iter().cloned());
            state.thumb_asking = asked;
            // The service's answer: one failure, its picture named.
            state.apply_thumb_batch(&ctx, (HashMap::new(), Vec::new(), vec![("avtr_a".into(), PictureFailure::Unavailable)], HashMap::new(), HashMap::new()));
        };
        state.thumb_ids.insert("avtr_b".into());
        for (try_, wait) in THUMB_AGAIN.iter().enumerate() {
            fail(&mut state);
            assert!(state.error.is_none(), "try {try_}: nothing said yet");
            assert!(state.pending_thumbnails().is_empty(), "not before its wait");
            let (n, at) = state.thumb_retry["avtr_a"];
            assert_eq!(n, try_ + 1);
            assert!(at > Instant::now() + *wait - Duration::from_millis(500));
            state.thumb_retry.get_mut("avtr_a").unwrap().1 = Instant::now();
        }
        fail(&mut state);
        let said = state.error.clone().expect("said once the last try failed");
        assert!(said.contains('1') && !said.contains("Peer") && !said.contains("io:"), "{said}");
        assert!(state.pending_thumbnails().is_empty(), "not asked again by itself after that");
        // Refresh: asked for again, with its tries anew.
        state.thumb_ids.clear();
        state.thumb_fresh.clear();
        assert_eq!(state.pending_thumbnails().len(), 2);
        assert!(!state.thumb_retry.contains_key("avtr_a"));
        // A failure of the whole ask (the service did not answer) is each picture's: asked for again, not shown.
        let mut state2 = State::default();
        state2.scan.projects.push(Project { avatars: vec![Avatar { id: "avtr_c".into(), ..Default::default() }], ..Default::default() });
        state2.thumb_asking = vec!["avtr_c".into()];
        state2.thumbs_failed(&ctx, vec![("avtr_c".into(), PictureFailure::Service)]);
        assert!(state2.error.is_none() && state2.thumb_retry.contains_key("avtr_c"));

        // N25: terminal 404 / UnsafeUrl failures do not retry or exhaust retries with an error banner/warning.
        let mut state3 = State::default();
        state3.scan.projects.push(Project {
            avatars: vec![
                Avatar { id: "avtr_gone".into(), ..Default::default() },
                Avatar { id: "avtr_badurl".into(), ..Default::default() },
            ],
            ..Default::default()
        });
        let asked = state3.pending_thumbnails();
        state3.thumb_ids.extend(asked.iter().cloned());
        state3.thumb_asking = asked;
        state3.apply_thumb_batch(
            &ctx,
            (
                HashMap::new(),
                Vec::new(),
                vec![
                    ("avtr_gone".into(), PictureFailure::Http(404)),
                    ("avtr_badurl".into(), PictureFailure::UnsafeUrl),
                ],
                HashMap::new(),
                HashMap::new(),
            ),
        );
        assert!(state3.error.is_none(), "terminal 404/UnsafeUrl must not surface retry-exhausted error");
        assert!(state3.thumb_retry.is_empty(), "terminal 404/UnsafeUrl must not schedule retries");
        assert!(state3.pending_thumbnails().is_empty(), "terminal 404/UnsafeUrl stays marked attempted until refresh");
    }

    #[test]
    fn projects_window_cache_is_present_before_requests_and_unchanged_keeps_texture() {
        let dir = std::env::temp_dir().join(format!("orbiters-projects-state-{}", std::process::id()));
        let id = "avtr_cache_test".to_string();
        let image = ColorImage::new([8, 8], vec![egui::Color32::RED; 64]);
        let sum = thumb_cache::sum(&image);
        thumb_cache::save_in(&dir, &id, sum, &image).unwrap();
        let mut state = State::default();
        state.started = true;
        state.scan.projects.push(Project { avatars: vec![Avatar { id: id.clone(), ..Default::default() }], ..Default::default() });
        let (tx, rx) = mpsc::channel();
        state.thumb_preload = Some(rx);
        assert!(state.pending_thumbnails().is_empty(), "no requests while preload runs");
        tx.send((thumb_cache::load_in(&dir), HashMap::new())).unwrap();
        let ctx = egui::Context::default();
        state.poll_thumbs(&ctx);
        assert!(state.thumbs.contains_key(&id), "present on first poll");
        assert!(state.thumb_instant.contains(&id));
        assert!(state.pending_thumbnails().is_empty(), "fresh IDs must never reach the request job");
        let fresh = &state.thumb_fresh;
        state.thumb_ids.retain(|id| fresh.contains(id));
        assert!(state.pending_thumbnails().is_empty(), "scope change retains fresh IDs");
        let texture = state.thumbs[&id].id();
        state.set_thumb(&ctx, id.clone(), image, sum);
        assert_eq!(texture, state.thumbs[&id].id());
        assert!(state.thumb_before.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn owned_avatars_and_worlds_come_first_preserving_order_across_linked_accounts() {
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat_login.user = Some(orbiters_core::vrchat_api::User { id: "usr_Primary".into(), ..Default::default() });
        snap.vrchat_link.accounts = vec![
            orbiters_core::vrchat_links::Linked { vrchat_id: "usr_AltOne".into(), display_name: "Alt 1".into(), proven: true, ..Default::default() },
            orbiters_core::vrchat_links::Linked { vrchat_id: "usr_AltTwo".into(), display_name: "Alt 2".into(), proven: false, ..Default::default() },
        ];
        let own = State::own_vrchat_accounts(&snap);
        assert!(own.contains("usr_primary") && own.contains("usr_altone") && own.contains("usr_alttwo"));

        let mut state = State::default();
        state.own_vrchat_ids = own;
        state.authors.insert("avtr_other_1".into(), "usr_rezillo".into());
        state.authors.insert("avtr_mine_alt".into(), "usr_altone".into());
        state.authors.insert("avtr_other_2".into(), "usr_someone".into());
        state.authors.insert("avtr_mine_main".into(), "usr_PRIMARY".into());
        // avtr_unknown has no author entry at all.
        state.authors.insert("wrld_other".into(), "usr_rezillo".into());
        state.authors.insert("wrld_mine".into(), "usr_alttwo".into());

        let mk = |id: &str| Avatar { id: id.into(), name: id.into(), ..Default::default() };
        let project = Project {
            worlds: vec![mk("wrld_other"), mk("wrld_mine")],
            avatars: vec![mk("avtr_other_1"), mk("avtr_unknown"), mk("avtr_mine_alt"), mk("avtr_other_2"), mk("avtr_mine_main")],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let img = ColorImage::new([4, 4], vec![egui::Color32::WHITE; 16]);
        for item in project.worlds.iter().chain(&project.avatars) {
            state.set_thumb(&ctx, item.id.clone(), img.clone(), 1);
        }

        let ordered_pics: Vec<&str> = super::super::art::pictured(&state, &project).into_iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            ordered_pics,
            vec!["wrld_mine", "avtr_mine_alt", "avtr_mine_main", "wrld_other", "avtr_other_1", "avtr_unknown", "avtr_other_2"],
            "owned items from primary and linked accounts come first; relative order preserved inside each group"
        );

        let ordered_avatars: Vec<&str> = state.order_owned(&project.avatars, |a| &a.id).into_iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ordered_avatars, vec!["avtr_mine_alt", "avtr_mine_main", "avtr_other_1", "avtr_unknown", "avtr_other_2"]);

        let ordered_worlds: Vec<&str> = state.order_owned(&project.worlds, |w| &w.id).into_iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ordered_worlds, vec!["wrld_mine", "wrld_other"]);

        // Without any known own VRChat accounts, original order is untouched.
        state.own_vrchat_ids.clear();
        let unchanged: Vec<&str> = state.order_owned(&project.avatars, |a| &a.id).into_iter().map(|a| a.id.as_str()).collect();
        assert_eq!(unchanged, vec!["avtr_other_1", "avtr_unknown", "avtr_mine_alt", "avtr_other_2", "avtr_mine_main"]);
    }
}
#[cfg(test)]
mod add_n4n0_tests {
    use super::*;

    /// Batch 1209, Enzo: the camera's "Add N4N0 to my avatar" opens Unity projects with the dialog that adds N4N0: on the avatar worn,
    /// selected, when a listed project holds it (its id is a project avatar's blueprint id), so one press adds it; else the same dialog
    /// with nothing selected, which asks the person which avatar. The page's name carries the avatar worn.
    #[test]
    fn the_camera_s_add_n4n0_opens_the_dialog_on_the_avatar_worn_or_asks_which() {
        let worn = "avtr_00000000-0000-4000-8000-000000000000";
        use crate::backend::{add_n4n0_asked, add_n4n0_page};
        assert_eq!(add_n4n0_asked(&add_n4n0_page(Some(worn))), Some(Some(worn.to_string())));
        assert_eq!(add_n4n0_asked(&add_n4n0_page(None)), Some(None), "the avatar worn not known");
        assert_eq!(add_n4n0_asked("projects"), None);
        let ctx = egui::Context::default();
        let mut state = State::default();
        state.stage(&ctx, "projects");
        state.modal = None;
        assert_eq!(state.copies(worn).len(), 1, "a listed project holds the avatar worn");
        // A match: the dialog, the avatar worn selected.
        state.ask_add_n4n0(&ctx, Some(worn.into()));
        assert!(state.modal == Some(Modal::Avatars), "the add dialog");
        assert_eq!(state.preselected.as_deref(), Some(worn));
        assert_eq!(state.asked_add, Some(Some(worn.to_string())));
        // The dialog keeps it as the list is laid out (the worn avatar first), and keeps nothing else for the person.
        let list: Vec<(Project, Avatar, usize)> = state.scan.projects.iter().filter(|p| p.registered).flat_map(|p| p.avatars.iter().map(move |a| (p.clone(), a.clone(), 1))).collect();
        assert_eq!(super::super::dialogs::preselect(&list, state.asked_add.as_ref()).as_deref(), Some(worn));
        // No match: the same dialog, nothing selected: the person picks.
        state.modal = None;
        state.ask_add_n4n0(&ctx, Some("avtr_00000000-0000-4000-8000-999999999999".into()));
        assert!(state.modal == Some(Modal::Avatars), "the add dialog");
        assert_eq!(state.preselected, None);
        assert_eq!(super::super::dialogs::preselect(&list, state.asked_add.as_ref()), None, "never the list's first for them");
        // The avatar worn not known: the same, asking.
        state.ask_add_n4n0(&ctx, None);
        assert!(state.modal == Some(Modal::Avatars) && state.preselected.is_none());
        // Opened from the page itself, the dialog selects the list's first as it always did.
        assert_eq!(super::super::dialogs::preselect(&list, None), list.first().map(|(_, a, _)| a.id.clone()));
    }
}
