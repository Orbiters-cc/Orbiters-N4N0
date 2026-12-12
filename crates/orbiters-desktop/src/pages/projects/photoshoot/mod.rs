//! Avatar thumbnail photoshoot studio modal in Unity Projects.
//! Runs My Avatar's exact Unity Photoshoot engine via a background batch-mode Unity worker (or attaches to an
//! already-open interactive Unity editor), renders live interactive previews, and uploads saved thumbnails
//! through N4N0's signed-in VRChat session.

mod canvas;
pub(super) mod fixtures;
mod dev_click;
mod dev_script;
mod live_stage;
mod orbit_sphere;
mod route;
mod style_pane;

use self::canvas::{show_stage_and_framing, CanvasState};
use self::style_pane::StyleUiState;
use super::state::State;
use super::vrchat_picture;
use crate::pages::{Cx, Go, Job};
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, Id, Order, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui,
    UiBuilder,
};
use orbiters_i18n::tr;
use orbiters_projects::avatars::Avatar;
use orbiters_projects::discovery::Project;
use orbiters_projects::photoshoot::{
    avatar_cache_id, default_cache_dir, same_arrangement, ApplyPresetPayload, AssetPathPayload, AvatarTarget,
    CapturePayload, CatalogPayload, DecodedImage, PackageStatus, PathPayload,
    PhotoshootWorker, RenderPayload, ResetFramingPayload, SeqPayload, StartupStage, StateDto, SwatchKey, SwatchKind,
    SwatchLoader, WorkerCommand, WorkerMode, WorkerPhase, WorkerUpdate, MY_AVATAR_PACKAGE, TOOLKIT_PACKAGE,
};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::viewer::{self, Morph};
use orbiters_ui::widgets::{self, Button, SegOption, Size, Tone, Variant};
use orbiters_ui::{feedback, icons, paint};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

const INTERACTIVE_SIZE: (u32, u32) = (320, 240);
const SETTLED_SIZE: (u32, u32) = (512, 384);
/// The ref sheet's live picture: 16:9, as it is captured (1920 × 1080).
const REF_SHEET_INTERACTIVE_SIZE: (u32, u32) = (480, 270);
const REF_SHEET_SETTLED_SIZE: (u32, u32) = (960, 540);

/// The size of a live picture asked of the studio. Batch 1213: the ref sheet was asked at the thumbnail's 4:3 size and shown on
/// its 16:9 stage, so its three views looked stretched sideways; it is asked at its own aspect now.
fn render_size(ref_sheet: bool, interactive: bool) -> (u32, u32) {
    match (ref_sheet, interactive) {
        (true, true) => REF_SHEET_INTERACTIVE_SIZE,
        (true, false) => REF_SHEET_SETTLED_SIZE,
        (false, true) => INTERACTIVE_SIZE,
        (false, false) => SETTLED_SIZE,
    }
}
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];
/// What the Toolkit takes a pose from: a humanoid animation or a model's clips, inside the project.
const POSE_EXTENSIONS: [&str; 2] = ["anim", "fbx"];
/// What the Toolkit takes a background from.
const BACKGROUND_EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

/// Which avatar the studio would open, for readying its build ahead.
pub(super) fn studio_target(project: &Project, avatar: &Avatar) -> AvatarTarget {
    route::target(project, avatar)
}

/// Owned by `projects::State`; holds the open photoshoot modal session (if any).
#[derive(Default)]
pub(super) struct Photoshoot {
    pub(super) session: Option<PhotoshootSession>,
}

impl Photoshoot {
    pub(super) fn is_open(&self) -> bool {
        self.session.is_some()
    }

    pub(super) fn open(&mut self, ctx: &egui::Context, project: Project, avatar: Avatar, origin: Rect) {
        self.close_now();
        let mut s = PhotoshootSession::new_live(ctx, project, avatar, origin);
        s.choose_route(ctx);
        self.session = Some(s);
    }

    pub(super) fn close_now(&mut self) {
        if let Some(mut s) = self.session.take() {
            if let Some(w) = s.worker.take() {
                w.request_close();
            }
        }
    }

    pub(super) fn stage(&mut self, ctx: &egui::Context, project: &Project, avatar: &Avatar, name: &str) {
        // A developer's check against a real Unity (`live_stage`): the same scenes on a real session.
        if let Some(live) = live_stage::stage(ctx, name) {
            self.session = live.session;
            return;
        }
        if let Some(staged) = fixtures::stage_session(ctx, project, avatar, name) {
            self.session = staged.session;
        }
    }
}

pub(super) struct PhotoshootSession {
    project: Project,
    avatar: Avatar,
    morph: Morph,
    fixture: bool,
    worker: Option<PhotoshootWorker>,
    pub(super) phase: WorkerPhase,
    pub(super) opened_at: Instant,
    log_path: Option<PathBuf>,

    pub(super) catalog: Option<CatalogPayload>,
    pub(super) state: StateDto,
    pub(super) saved_state: StateDto,
    canvas: CanvasState,
    style: StyleUiState,

    pub(super) preview: Option<TextureHandle>,
    pub(super) swatches: HashMap<SwatchKey, TextureHandle>,
    swatch_loader: Option<SwatchLoader>,
    last_prioritized: Option<(SwatchKind, Vec<SwatchKey>)>,
    pub(super) shot_colors: Vec<[f32; 3]>,
    placement_per_frame: [f32; 2],
    ref_sheet_lift_per_view: f32,
    pub(super) text_bounds: Option<[f32; 4]>,

    seq: u64,
    in_flight_render: bool,
    capturing: bool,
    capture_for_vrchat: bool,
    save_copy_in_project: bool,

    /// External picked image overriding the live studio preview (matching My Avatar's Browse button).
    custom_image_path: Option<PathBuf>,
    custom_image_tex: Option<TextureHandle>,

    /// Background file dialogs and package install job.
    pick_pose: Job<Option<PathBuf>>,
    pick_bg: Job<Option<PathBuf>>,
    pick_custom: Job<Option<(PathBuf, ColorImage)>>,
    install_pkg: Job<Result<(), String>>,
    /// The catalog's text fonts, read from the project for the font cards ([`read_fonts`]).
    font_job: Job<Vec<(String, Vec<u8>)>>,

    /// Status / error / success notices inside the modal.
    banner: Option<(Tone, String)>,
    saved_local_folder: Option<PathBuf>,
    pub(super) uploading_for: Option<String>,
    seen_upload_serial: Option<u64>,

    /// Save was pressed: the studio closes once the picture is saved (uploaded, for VRChat).
    close_after_save: bool,
    /// What is said once the studio closed after a save.
    closing_toast: Option<String>,
    /// Save PNG of the ref sheet: where the person chose to write it, and the dialog asking.
    png_target: Option<PathBuf>,
    pick_png: Job<Option<PathBuf>>,
    /// When Esc or a press beside the studio was refused because something is not saved (the header says so for a moment).
    nudged_at: Option<f64>,
    /// The project has no Library yet: Unity's first import runs before the studio opens.
    first_import: bool,
    /// The install ran but the newest Toolkit published is still too old: said instead of the install button.
    install_unavailable: Option<String>,

    /// How the studio reaches the avatar ([`route`]).
    pub(super) route: Route,
    /// Which build the picture comes from: label, what it says on hover, whether the project changed since.
    pub(super) build_label: Option<(String, String, bool)>,
    /// Looking whether Unity opened the project (the person asked to open it).
    editor_look: Job<bool>,
    editor_looked: Option<Instant>,
    /// The signed-in VRChat account uploaded this avatar (its version on VRChat may be used).
    own_avatar: bool,
}

/// What the person asked of the no-build card, done where the page's state is at hand.
pub(super) enum RouteAsk {
    OpenUnity,
    FromVrchat,
    BackgroundUnity,
}

/// Where the studio stands in reaching the avatar.
pub(super) enum Route {
    /// Finding how (folders read, a build readied).
    Choosing(Job<route::Choice>),
    /// The studio player is being downloaded.
    Installing,
    /// Nothing to show from: the person chooses. With what was found and could not be used, and whether the project's
    /// Toolkit keeps no build for the studio.
    NoBuild { why: Option<String>, old_toolkit: bool },
    /// The avatar has a build, and the studio could not be downloaded: why.
    InstallFailed(String),
    /// Unity is opening the project; the studio uses it once it is open.
    WaitingForEditor,
    /// The version uploaded to VRChat is being downloaded.
    Downloading(Job<Result<(), String>>),
    /// A worker runs (or ran).
    Started,
}

impl PhotoshootSession {
    fn new_live(ctx: &egui::Context, project: Project, avatar: Avatar, origin: Rect) -> Self {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let avatar_id = avatar_cache_id(&project.path, &avatar.id, &avatar.scene, &avatar.path, &avatar.name);
        let wake = ctx.clone();
        let loader = SwatchLoader::start(default_cache_dir(), project.path.clone(), avatar_id, move || wake.request_repaint());
        Self {
            project,
            avatar,
            morph: Morph::new(Id::unique(("photoshoot-modal", n)), origin, 14.0),
            fixture: false,
            worker: None,
            phase: WorkerPhase::Idle,
            opened_at: Instant::now(),
            log_path: None,
            catalog: None,
            state: StateDto::default(),
            saved_state: StateDto::default(),
            canvas: CanvasState::default(),
            style: StyleUiState::default(),
            preview: None,
            swatches: HashMap::new(),
            swatch_loader: Some(loader),
            last_prioritized: None,
            shot_colors: Vec::new(),
            placement_per_frame: [0.8, 0.6],
            ref_sheet_lift_per_view: 1.0,
            text_bounds: None,
            seq: 0,
            in_flight_render: false,
            capturing: false,
            capture_for_vrchat: false,
            save_copy_in_project: true,
            custom_image_path: None,
            custom_image_tex: None,
            pick_pose: Job::default(),
            pick_bg: Job::default(),
            pick_custom: Job::default(),
            install_pkg: Job::default(),
            font_job: Job::default(),
            banner: None,
            saved_local_folder: None,
            uploading_for: None,
            seen_upload_serial: None,
            close_after_save: false,
            closing_toast: None,
            png_target: None,
            pick_png: Job::default(),
            nudged_at: None,
            first_import: false,
            install_unavailable: None,
            route: Route::Started,
            build_label: None,
            editor_look: Job::default(),
            editor_looked: None,
            own_avatar: false,
        }
    }

    pub(super) fn new_fixture(project: Project, avatar: Avatar, origin: Rect) -> Self {
        let mut s = Self {
            project,
            avatar,
            morph: Morph::new(Id::unique("photoshoot-modal-fixture"), origin, 14.0),
            fixture: true,
            worker: None,
            phase: WorkerPhase::Idle,
            opened_at: Instant::now(),
            log_path: None,
            catalog: None,
            state: StateDto::default(),
            saved_state: StateDto::default(),
            canvas: CanvasState::default(),
            style: StyleUiState::default(),
            preview: None,
            swatches: HashMap::new(),
            swatch_loader: None,
            last_prioritized: None,
            shot_colors: Vec::new(),
            placement_per_frame: [0.8, 0.6],
            ref_sheet_lift_per_view: 1.0,
            text_bounds: None,
            seq: 0,
            in_flight_render: false,
            capturing: false,
            capture_for_vrchat: false,
            save_copy_in_project: true,
            custom_image_path: None,
            custom_image_tex: None,
            pick_pose: Job::default(),
            pick_bg: Job::default(),
            pick_custom: Job::default(),
            install_pkg: Job::default(),
            font_job: Job::default(),
            banner: None,
            saved_local_folder: None,
            uploading_for: None,
            seen_upload_serial: None,
            close_after_save: false,
            closing_toast: None,
            png_target: None,
            pick_png: Job::default(),
            nudged_at: None,
            first_import: false,
            install_unavailable: None,
            route: Route::Started,
            build_label: None,
            editor_look: Job::default(),
            editor_looked: None,
            own_avatar: false,
        };
        // Settle the morph immediately in fixtures so screenshots capture the full open studio cleanly.
        let _ = &mut s.morph;
        s
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn send_render(&mut self, interactive: bool, refit: bool, force_blendshapes: bool) {
        if self.worker.is_none() {
            return;
        }
        let (width, height) = render_size(self.state.ref_sheet_open, interactive);
        let seq = self.next_seq();
        self.in_flight_render = true;
        let state = self.state.clone();
        if let Some(worker) = &self.worker {
            let _ = worker.send(WorkerCommand::Render(RenderPayload {
                seq,
                width,
                height,
                interactive,
                refit,
                force_blendshapes,
                state,
            }));
        }
    }

    /// "Try again": how to reach the avatar is decided again (a build made meanwhile, Unity opened meanwhile).
    fn restart_worker(&mut self, ctx: &egui::Context) {
        if self.fixture {
            return;
        }
        if let Some(w) = self.worker.take() {
            w.request_close();
        }
        self.choose_route(ctx);
    }

    /// Decides how the studio reaches the avatar, in the background ([`route::choose`]).
    fn choose_route(&mut self, ctx: &egui::Context) {
        let (project, avatar) = (self.project.clone(), self.avatar.clone());
        self.route = Route::Choosing(Job::spawn(ctx, move || route::choose(&project, &avatar)));
        self.phase = WorkerPhase::Idle;
        self.opened_at = Instant::now();
        self.catalog = None;
        self.preview = None;
        self.banner = None;
        self.first_import = false;
        self.build_label = None;
    }

    /// Starts the worker for `target`: the open editor, the studio player, or Unity in the background when asked.
    fn start_worker(&mut self, ctx: &egui::Context, target: AvatarTarget) {
        if let Some(w) = self.worker.take() {
            w.request_close();
        }
        let player = target.player.is_some();
        let wake = ctx.clone();
        self.worker = Some(PhotoshootWorker::start(target, move || wake.request_repaint()));
        self.phase = if player { WorkerPhase::StartingBatch { stage: StartupStage::Connecting } } else { WorkerPhase::StartingBatch { stage: StartupStage::StartingUnity } };
        self.route = Route::Started;
        self.catalog = None;
        self.preview = None;
        // The card pictures stay: they belong to the avatar, whichever way it is reached, and the loader sends each once.
        self.banner = None;
        self.first_import = false;
    }

    /// What was decided ([`route::Choice`]) is done.
    fn follow(&mut self, ctx: &egui::Context, choice: route::Choice) {
        match choice {
            route::Choice::Editor => {
                self.build_label = None;
                self.start_worker(ctx, route::target(&self.project, &self.avatar));
            }
            route::Choice::Player { route: way, build } => {
                self.build_label = Some(route::build_line(&build));
                let mut target = route::target(&self.project, &self.avatar);
                target.player = Some(way);
                self.start_worker(ctx, target);
            }
            route::Choice::Install => {
                let wake = ctx.clone();
                crate::studio_player::start_install(move || wake.request_repaint());
                self.route = Route::Installing;
            }
            route::Choice::NoBuild { why, old_toolkit } => self.route = Route::NoBuild { why, old_toolkit },
        }
    }

    /// "Open Unity in the background (slow)", asked for by the person.
    fn start_background_unity(&mut self, ctx: &egui::Context) {
        self.build_label = None;
        let mut target = route::target(&self.project, &self.avatar);
        target.background_unity = true;
        self.start_worker(ctx, target);
    }

    /// Unity went away (crash, lost link, closed): nothing it was asked for will answer, so a capture in progress or a
    /// "keep & close" waiting on it must not hold the studio open (its Close and Save buttons wait on them).
    fn leave_lost_session(&mut self) {
        if matches!(self.phase, WorkerPhase::Ready { .. }) {
            return;
        }
        self.capturing = false;
        self.capture_for_vrchat = false;
        self.in_flight_render = false;
        self.close_after_save = false;
        self.png_target = None;
    }

    /// Something not saved: the arrangement changed since it was last kept, or a picture chosen from the computer.
    fn pending(&self) -> bool {
        self.dirty() || self.custom_image_path.is_some()
    }

    /// The studio closes (its player or Unity let go).
    fn close(&mut self) {
        if let Some(w) = self.worker.as_ref() {
            w.request_close();
        }
        self.morph.close();
    }

    /// What Save does here: the ref sheet into the project, the thumbnail to VRChat (signed in), or into the project.
    fn save_kind(&self, signed_in: bool) -> Option<SaveKind> {
        let live = matches!(self.phase, WorkerPhase::Ready { .. });
        if self.custom_image_path.is_some() {
            return signed_in.then_some(SaveKind::Vrchat);
        }
        if !live {
            return None;
        }
        Some(if self.state.ref_sheet_open {
            SaveKind::RefSheet
        } else if signed_in {
            SaveKind::Vrchat
        } else {
            SaveKind::Project
        })
    }

    /// Save: the picture captured and kept as `kind` says, the arrangement kept, and the studio closed once that is done.
    fn save(&mut self, kind: SaveKind, upload_request: &mut Option<(String, PathBuf)>) {
        if self.fixture {
            return;
        }
        self.banner = None;
        if kind == SaveKind::Vrchat {
            if let Some(ref custom) = self.custom_image_path {
                self.close_after_save = true;
                self.uploading_for = Some(self.avatar.id.clone());
                *upload_request = Some((self.avatar.id.clone(), custom.clone()));
                return;
            }
        }
        if self.worker.is_none() {
            return;
        }
        let seq = self.next_seq();
        self.capturing = true;
        self.close_after_save = true;
        self.capture_for_vrchat = kind == SaveKind::Vrchat;
        let payload = CapturePayload {
            seq,
            kind: if kind == SaveKind::RefSheet { "refSheet" } else { "thumbnail" }.into(), // i18n: not shown (protocol key)
            save_to_project: kind != SaveKind::Vrchat || self.save_copy_in_project,
            keep_arrangement: true,
            state: self.state.clone(),
        };
        if let Some(w) = &self.worker {
            let _ = w.send(WorkerCommand::Capture(payload));
        }
    }

    /// Save PNG of the ref sheet, to `path`: captured at full size, written there, the studio left open.
    fn save_png(&mut self, path: PathBuf) {
        if self.worker.is_none() || self.capturing {
            return;
        }
        let seq = self.next_seq();
        self.capturing = true;
        self.capture_for_vrchat = false;
        self.close_after_save = false;
        self.png_target = Some(path);
        self.banner = None;
        let payload = CapturePayload { seq, kind: "refSheet".into(), save_to_project: false, keep_arrangement: true, state: self.state.clone() }; // i18n: not shown (protocol key)
        if let Some(w) = &self.worker {
            let _ = w.send(WorkerCommand::Capture(payload));
        }
    }

    fn dirty(&self) -> bool {
        matches!(self.phase, WorkerPhase::Ready { .. })
            && self.custom_image_path.is_none()
            && !(same_arrangement(&self.state, &self.saved_state) && same_sheet(&self.state, &self.saved_state))
    }

    fn is_busy_saving(&self, cx: &Cx) -> bool {
        if self.capturing {
            return true;
        }
        self.active_upload(cx).is_some()
    }

    fn active_upload<'a>(&self, cx: &'a Cx) -> Option<&'a crate::controller::vrchat_login::PictureUpload> {
        let u = cx.snap.vrchat_login.upload.as_ref()?;
        if u.running() && u.id == self.avatar.id {
            Some(u)
        } else {
            None
        }
    }
}

/// Renders and drives the Photoshoot modal if open. Called from `pages/projects/ui.rs` beside `preview::window`.
pub(super) fn window(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    dev_click::tick(ui.ctx(), state);
    dev_script::tick(ui.ctx(), state);
    if !state.photoshoot.is_open() {
        return;
    }
    let ctx = ui.ctx().clone();
    // Poll worker updates, dialogs, package install, and VRChat upload completion first.
    let mut upload_request: Option<(String, PathBuf)> = None;
    let mut go_sign_in = false;
    let mut close_done = false;
    let mut open_folder: Option<PathBuf> = None;

    let mut route_ask: Option<RouteAsk> = None;
    if let Some(id) = state.photoshoot.session.as_ref().map(|s| s.avatar.id.clone()) {
        let owned = state.is_owned(&id);
        if let Some(s) = state.photoshoot.session.as_mut() {
            s.own_avatar = owned;
        }
    }
    if let Some(s) = state.photoshoot.session.as_mut() {
        poll_session(&ctx, cx, s, &mut upload_request);
    }

    if let Some((avatar_id, path)) = upload_request.take() {
        vrchat_picture::upload_file(cx, state, avatar_id, path);
    }

    let Some(s) = state.photoshoot.session.as_mut() else { return };

    let screen = ctx.content_rect();
    let area = Rect::from_min_max(pos2(screen.left(), screen.top() + crate::pages::TITLE_H), screen.max);
    let max_size = vec2((area.width() - 40.0).max(640.0), (area.height() - 28.0).max(520.0));
    let target_size = vec2(1060.0_f32.min(max_size.x), 748.0_f32.min(max_size.y));
    let target = Rect::from_center_size(area.center(), target_size);

    let f = s.morph.frame(&ctx, target);
    if f.closed {
        close_done = true;
    } else {
        let (wid, closing) = (s.morph.id(), s.morph.is_closing());
        let mut want_close = false;

        if !closing && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            want_close = true;
        }

        orbiters_ui::front::area(&ctx, wid.with("area"), Order::Foreground, !closing)
            .fixed_pos(area.min)
            .fade_in(false)
            .show(&ctx, |ui| {
                ui.set_min_size(area.size());
                let backdrop = ui.interact(area, wid.with("backdrop"), Sense::click());
                viewer::paint_backdrop(&ui.painter().with_clip_rect(screen), screen, &f);
                if widgets::pressed(&backdrop) && !f.rect.contains(backdrop.interact_pointer_pos().unwrap_or_default()) {
                    want_close = true;
                }

                let k = f.t.clamp(0.0, 1.0);
                paint::shadow(ui.painter(), f.rect, f.radius, vec2(0.0, 24.0 * k), 48.0, -8.0, theme::black(0.55 * k));
                widgets::frame(ui.painter(), f.rect, f.radius, theme::ink_900());
                let _ = ui.interact(f.rect, wid.with("body-catch"), Sense::click());

                if f.content > 0.05 {
                    let mut mu = ui.new_child(
                        UiBuilder::new()
                            .max_rect(f.rect)
                            .layout(egui::Layout::top_down(egui::Align::Min))
                            .id_salt(wid.with("content")),
                    );
                    mu.set_clip_rect(f.rect.shrink(1.0).intersect(screen));
                    mu.multiply_opacity(f.content.clamp(0.0, 1.0));

                    draw_modal_contents(
                        &mut mu,
                        &ctx,
                        cx,
                        s,
                        f.rect,
                        &mut want_close,
                        &mut go_sign_in,
                        &mut upload_request,
                        &mut open_folder,
                        &mut route_ask,
                    );
                }
            });

        // Esc, a press beside the studio or Close: it closes only when nothing would be lost; otherwise the header's Save and
        // Discard say what happens to the picture, and are pointed at for a moment.
        if want_close && !s.is_busy_saving(cx) {
            if s.pending() {
                s.nudged_at = Some(ctx.input(|i| i.time));
            } else {
                s.close();
            }
        }
        if let Some(said) = s.closing_toast.take() {
            cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Success, said);
        }
    }

    if let Some((avatar_id, path)) = upload_request.take() {
        vrchat_picture::upload_file(cx, state, avatar_id, path);
    }

    match route_ask {
        Some(RouteAsk::OpenUnity) => {
            if let Some(project) = state.photoshoot.session.as_ref().map(|s| s.project.clone()) {
                state.open_unity(&ctx, &project, true);
                if let Some(s) = state.photoshoot.session.as_mut() {
                    s.route = Route::WaitingForEditor;
                    s.editor_looked = Some(Instant::now());
                }
            }
        }
        Some(RouteAsk::FromVrchat) => {
            if let Some(s) = state.photoshoot.session.as_mut() {
                let backend = cx.ctl.clone();
                let scope = crate::controller::vrchat_data::Scope::of(cx.snap);
                let id = s.avatar.id.clone();
                s.route = Route::Downloading(Job::spawn(&ctx, move || {
                    use crate::controller::vrchat_data::{Request, Response};
                    match backend.vrchat_data(scope, Request::OwnAvatarBuild { id }) {
                        Ok(Response::AvatarBuild { .. }) => Ok(()),
                        Ok(_) => Err(tr("VRChat did not send this avatar's build.").into()),
                        Err(e) => Err(e.to_string()),
                    }
                }));
            }
        }
        Some(RouteAsk::BackgroundUnity) => {
            if let Some(s) = state.photoshoot.session.as_mut() {
                s.start_background_unity(&ctx);
            }
        }
        None => {}
    }

    if let Some(folder) = open_folder {
        let _ = orbiters_projects::reveal(&folder);
    }

    if go_sign_in {
        state.photoshoot.close_now();
        cx.go = Some(Go::VrchatAccount);
    } else if close_done {
        state.photoshoot.close_now();
    }
}

/// Moves the studio on as how it reaches the avatar is decided, installed, downloaded, or Unity opens.
fn poll_route(ctx: &egui::Context, s: &mut PhotoshootSession) {
    match &mut s.route {
        Route::Choosing(job) => {
            if let Some(choice) = job.take() {
                s.follow(ctx, choice);
            } else if job.died() {
                s.route = Route::NoBuild { why: None, old_toolkit: false };
            }
        }
        Route::Installing => match crate::studio_player::install_status() {
            crate::studio_player::Install::Ready => s.choose_route(ctx),
            crate::studio_player::Install::Failed(why) => s.route = Route::InstallFailed(why),
            _ => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
        },
        Route::Downloading(job) => {
            if let Some(done) = job.take() {
                match done {
                    Ok(()) => s.choose_route(ctx),
                    Err(why) => s.route = Route::NoBuild { why: Some(why), old_toolkit: false },
                }
            }
        }
        Route::WaitingForEditor => {
            if let Some(open) = s.editor_look.take() {
                if open {
                    s.follow(ctx, route::Choice::Editor);
                    return;
                }
            }
            if !s.editor_look.running() && s.editor_looked.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(2)) {
                s.editor_looked = Some(Instant::now());
                let project = s.project.clone();
                s.editor_look = Job::spawn(ctx, move || route::editor_open(&project));
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        Route::NoBuild { .. } | Route::InstallFailed(_) | Route::Started => {}
    }
}

fn poll_session(
    ctx: &egui::Context,
    cx: &Cx,
    s: &mut PhotoshootSession,
    upload_request: &mut Option<(String, PathBuf)>,
) {
    poll_route(ctx, s);
    drain_worker(ctx, s, upload_request);
    after_drain(ctx, cx, s);
}

/// What Unity and the card-picture loader sent since the last frame: phase, catalog, frames, card pictures. Returns how
/// many card pictures came from Unity and how many from the loader (light spheres, backgrounds, pose pictures kept on disk).
fn drain_worker(ctx: &egui::Context, s: &mut PhotoshootSession, upload_request: &mut Option<(String, PathBuf)>) -> (usize, usize) {
    let mut from_unity = 0;
    let mut from_loader = 0;
    // Drain worker updates
    let updates: Vec<WorkerUpdate> = s.worker.as_ref().map(|w| w.drain()).unwrap_or_default();
    for u in updates {
        if absorb(ctx, s, u, upload_request) {
            from_unity += 1;
        }
    }

    // Drain locally generated light spheres, direct disk backgrounds, and disk-cached pose icons.
    if let Some(loader) = s.swatch_loader.as_mut() {
        for (key, img) in loader.drain() {
            let tex = upload_texture(ctx, &format!("photoshoot-swatch-{}:{}", key.kind.as_str(), key.id), &img);
            s.swatches.insert(key, tex);
            from_loader += 1;
        }
    }
    // The text fonts, each its own family, so that a font card shows its own letters as My Avatar's do.
    if let Some(fonts) = s.font_job.take() {
        for (asset_path, bytes) in fonts {
            let name = format!("photoshoot-font:{asset_path}"); // i18n: not shown (a font's name inside the program)
            let family = egui::FontFamily::Name(name.clone().into());
            ctx.add_font(egui::epaint::text::FontInsert::new(
                &name,
                egui::FontData::from_owned(bytes),
                vec![egui::epaint::text::InsertFontFamily { family: family.clone(), priority: egui::epaint::text::FontPriority::Highest }],
            ));
            s.style.fonts.insert(asset_path, family);
        }
    }
    (from_unity, from_loader)
}

/// One thing Unity sent, taken in. Returns whether it was a card picture.
fn absorb(ctx: &egui::Context, s: &mut PhotoshootSession, u: WorkerUpdate, upload_request: &mut Option<(String, PathBuf)>) -> bool {
    match u {
        WorkerUpdate::Phase(phase) => {
            if matches!(phase, WorkerPhase::StartingBatch { .. } | WorkerPhase::Attaching { .. } | WorkerPhase::Connecting { .. } | WorkerPhase::LoadingAvatar { .. }) {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
            s.phase = phase;
            s.leave_lost_session();
        }
        WorkerUpdate::LogPath(p) => s.log_path = Some(p),
        WorkerUpdate::FirstImport => s.first_import = true,
        WorkerUpdate::Catalog(cat) => {
            s.state = cat.initial_state.clone();
            s.saved_state = cat.opened_state.clone();
            if let Some(ref missing) = cat.missing_arrangement {
                s.banner = Some((Tone::Warn, missing.clone()));
            }
            if let Some(loader) = s.swatch_loader.as_ref() {
                loader.set_catalog(cat.clone(), s.style.tab.swatch_kind().unwrap_or(SwatchKind::Pose));
            }
            if !s.fixture {
                let project = s.project.path.clone();
                let paths: Vec<String> = cat.fonts.iter().map(|f| f.asset_path.clone()).collect();
                s.font_job = Job::spawn(ctx, move || read_fonts(&project, &paths));
            }
            s.catalog = Some(cat);
        }
        WorkerUpdate::Frame { meta, image } => {
            s.in_flight_render = false;
            if let Some(ppf) = meta.placement_per_frame {
                s.placement_per_frame = ppf;
            }
            if meta.ref_sheet_lift_per_view > 0.001 {
                s.ref_sheet_lift_per_view = meta.ref_sheet_lift_per_view;
            }
            s.text_bounds = meta.text_bounds;
            if !meta.shot_colors.is_empty() {
                s.shot_colors = meta.shot_colors;
            }
            // Sync framing updates from Unity (e.g. after ApplyPreset or ResetFraming).
            if !s.canvas.dragging_camera && !s.canvas.dragging_text && !s.canvas.resizing_text {
                s.state.zoom = meta.state.zoom;
                s.state.placement = meta.state.placement;
                s.state.framing_preset = meta.state.framing_preset;
                s.state.ref_sheet_zoom = meta.state.ref_sheet_zoom;
                s.state.ref_sheet_lift = meta.state.ref_sheet_lift;
            }
            if s.preview.is_none() && !s.fixture {
                let route = if s.build_label.is_some() { "studio player" } else { "Unity" }; // i18n: not shown (a log's line)
                let cards = s.swatches.len();
                let ms = s.opened_at.elapsed().as_millis();
                orbiters_core::log_info!("studio: first picture of {name} {ms} ms after opening, through {route}; {cards} card pictures in", name = s.avatar.name, ms = ms); // i18n: not shown (a log's line)
                dev_click::note(&format!("studio: first picture of {} {ms} ms after opening, through {route}; {cards} card pictures in", s.avatar.name)); // i18n: not shown (a developer's line)
            }
            s.preview = Some(upload_texture(ctx, "photoshoot-preview", &image));
        }
        WorkerUpdate::Swatch { meta, image } => {
            let resolved = if let Some(loader) = s.swatch_loader.as_mut() {
                loader.ingest_backend_swatch(&meta, image, s.catalog.as_ref())
            } else {
                SwatchKey::resolve_meta(&meta, s.catalog.as_ref()).map(|k| (k, image))
            };
            if let Some((key, img)) = resolved {
                let tex = upload_texture(ctx, &format!("photoshoot-swatch-{}:{}", key.kind.as_str(), key.id), &img);
                s.swatches.insert(key, tex);
                return true;
            }
        }
        WorkerUpdate::StateUpdated(upd) => {
            if let Some(ppf) = upd.placement_per_frame {
                s.placement_per_frame = ppf;
            }
            s.state.pivot = upd.state.pivot;
            s.saved_state = s.state.clone();
        }
        WorkerUpdate::Captured { mut meta, png, image } => {
            if s.build_label.is_some() {
                meta.warning = meta.warning.map(|w| route::player_words(&w));
            }
            s.capturing = false;
            // Saved only what was really kept (batch 1213, seen in the running window: after Save PNG the header said Close
            // and the thumbnail's turn was gone at the next opening). A ref sheet keeps the sheet's own settings only (the
            // Toolkit's `KeepArrangement(refSheetOnly)`), a thumbnail all of it; nothing when the arrangement was not kept.
            if meta.arrangement_saved {
                if meta.kind.eq_ignore_ascii_case("refSheet") {
                    keep_sheet(&mut s.saved_state, &s.state);
                } else {
                    s.saved_state = s.state.clone();
                }
            }
            s.preview = Some(upload_texture(ctx, "photoshoot-preview", &image));
            if let Some(ref lp) = meta.local_path {
                s.saved_local_folder = PathBuf::from(lp).parent().map(PathBuf::from);
            }
            if let (true, Some(path)) = (meta.kind.eq_ignore_ascii_case("refSheet"), s.png_target.take()) {
                // Save PNG: the full-size sheet where the person chose.
                match std::fs::write(&path, &png) {
                    Ok(()) => {
                        s.saved_local_folder = path.parent().map(PathBuf::from);
                        s.banner = Some((Tone::Ok, tr!("Ref sheet saved to {path}", path = path.display())));
                    }
                    Err(e) => s.banner = Some((Tone::Danger, tr!("Could not write {path}: {error}", path = path.display(), error = e))),
                }
            } else if meta.kind.eq_ignore_ascii_case("refSheet") {
                let msg = match meta.local_path {
                    Some(ref p) => tr!("Ref sheet saved to {path}", path = p),
                    None => tr("Ref sheet captured.").into(),
                };
                if s.close_after_save && meta.warning.is_none() {
                    s.close_after_save = false;
                    s.closing_toast = Some(msg);
                    s.close();
                } else {
                    s.close_after_save = false;
                    s.banner = Some(match meta.warning {
                        Some(w) => (Tone::Warn, w),
                        None => (Tone::Ok, msg),
                    });
                }
            } else if s.capture_for_vrchat {
                s.capture_for_vrchat = false;
                let upload_path = meta
                    .local_path
                    .as_deref()
                    .map(PathBuf::from)
                    .filter(|p| p.is_file())
                    .or_else(|| write_temp_upload_png(&png));
                match upload_path {
                    Some(path) => {
                        s.uploading_for = Some(s.avatar.id.clone());
                        s.banner = meta.warning.map(|w| (Tone::Warn, w));
                        *upload_request = Some((s.avatar.id.clone(), path));
                    }
                    None => {
                        s.close_after_save = false;
                        s.banner = Some((Tone::Danger, tr("Could not write the captured thumbnail for upload.").into()));
                    }
                }
            } else {
                let warned = meta.warning.is_some();
                let msg = match (meta.local_path, meta.warning) {
                    (Some(p), None) => tr!("Saved a local copy to {path}", path = p),
                    (_, Some(w)) => w,
                    (None, None) => tr("Thumbnail captured.").into(),
                };
                if s.close_after_save && !warned {
                    s.close_after_save = false;
                    s.closing_toast = Some(msg);
                    s.close();
                } else {
                    s.close_after_save = false;
                    s.banner = Some((if warned { Tone::Warn } else { Tone::Ok }, msg));
                }
            }
        }
        WorkerUpdate::Error(mut err) => {
            if s.build_label.is_some() {
                err.message = route::player_words(&err.message);
            }
            s.capturing = false;
            s.capture_for_vrchat = false;
            s.in_flight_render = false;
            s.close_after_save = false;
            s.png_target = None;
            if err.code == "avatar_not_found" || err.code == "bundle_refused" {
                s.phase = WorkerPhase::Failed { message: err.message };
            } else {
                s.banner = Some((Tone::Danger, err.message));
            }
        }
    }
    false
}

/// The catalog's font files inside the project (`Packages/orbiters.myavatar/Editor/Fonts/…`), read off the UI thread.
/// Unity's built-in font has no file there: its card keeps the app's own letters.
fn read_fonts(project: &std::path::Path, asset_paths: &[String]) -> Vec<(String, Vec<u8>)> {
    asset_paths
        .iter()
        .filter_map(|asset_path| {
            let file = project.join(asset_path);
            let ext = file.extension()?.to_str()?.to_ascii_lowercase();
            if ext != "ttf" && ext != "otf" {
                return None;
            }
            let size = std::fs::metadata(&file).ok()?.len();
            (size <= 8 << 20).then(|| std::fs::read(&file).ok()).flatten().map(|bytes| (asset_path.clone(), bytes))
        })
        .collect()
}

/// The rest of a frame's polling: startup repaints, file pickers, the Toolkit install, the VRChat upload.
fn after_drain(ctx: &egui::Context, cx: &Cx, s: &mut PhotoshootSession) {
    // Repaint smoothly while waiting for Unity startup so elapsed timer & spinner animate.
    if matches!(
        s.phase,
        WorkerPhase::StartingBatch { .. }
            | WorkerPhase::Attaching { .. }
            | WorkerPhase::Connecting { .. }
            | WorkerPhase::LoadingAvatar { .. }
    ) {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    // Check file pickers
    if let Some(Some(path)) = s.pick_pose.take() {
        if let Some(w) = &s.worker {
            let _ = w.send(WorkerCommand::AddPose(PathPayload { path: path.to_string_lossy().into_owned() }));
        }
    }
    if let Some(Some(path)) = s.pick_bg.take() {
        if let Some(w) = &s.worker {
            let _ = w.send(WorkerCommand::AddBackground(PathPayload { path: path.to_string_lossy().into_owned() }));
        }
    }
    if let Some(Some(path)) = s.pick_png.take() {
        s.save_png(path);
    }
    if let Some(Some((path, img))) = s.pick_custom.take() {
        s.custom_image_tex = Some(ctx.load_texture("photoshoot-custom-img", img, TextureOptions::LINEAR));
        s.custom_image_path = Some(path);
        s.banner = None;
    }

    // Check package installation job
    if let Some(res) = s.install_pkg.take() {
        match res.map(|()| orbiters_projects::photoshoot::check_toolkit_package(&s.project.path)) {
            Ok(PackageStatus::Ready { .. }) => {
                s.banner = Some((Tone::Ok, tr("Orbiters Toolkit updated. Starting photoshoot studio…").into()));
                s.restart_worker(ctx);
            }
            // The newest Orbiters Toolkit published is still older than the studio needs: installing again would
            // change nothing, so say it rather than offer the same button in a loop.
            Ok(PackageStatus::Outdated { installed, required }) => {
                s.banner = None;
                s.install_unavailable = Some(tr!(
                    "The newest Orbiters Toolkit available is {installed}; the studio needs {required}, which is not published yet. Try again once it is.",
                    installed = installed,
                    required = required
                ));
            }
            Ok(PackageStatus::Missing { .. }) => {
                s.banner = Some((Tone::Danger, tr("Orbiters Toolkit is still not in this project after the install. Check the project's packages, then try again.").into()));
            }
            Err(e) => {
                s.banner = Some((Tone::Danger, e));
            }
        }
    }

    // Watch VRChat upload completion for this avatar
    if let Some(u) = cx.snap.vrchat_login.upload.as_ref() {
        if !u.running() && u.id == s.avatar.id && s.uploading_for.as_deref() == Some(s.avatar.id.as_str()) {
            if s.seen_upload_serial != Some(u.serial) {
                s.seen_upload_serial = Some(u.serial);
                s.uploading_for = None;
                match &u.outcome {
                    Some(Ok(())) if s.close_after_save => {
                        s.close_after_save = false;
                        s.closing_toast = Some(tr("Avatar thumbnail updated on VRChat.").into());
                        s.close();
                    }
                    Some(Ok(())) => {
                        s.banner = Some((Tone::Ok, tr("Avatar thumbnail updated on VRChat.").into()));
                    }
                    Some(Err(e)) => {
                        s.close_after_save = false;
                        s.banner = Some((Tone::Danger, e.clone()));
                    }
                    None => {}
                }
            }
        }
    }
}

/// The ref sheet's own settings of `from`, now kept in `saved`.
fn keep_sheet(saved: &mut StateDto, from: &StateDto) {
    saved.ref_sheet_lift = from.ref_sheet_lift;
    saved.ref_sheet_zoom = from.ref_sheet_zoom;
    saved.ref_sheet_side_faces_right = from.ref_sheet_side_faces_right;
    saved.ref_sheet_background = from.ref_sheet_background;
}

/// The ref sheet's own settings (where its views sit, their zoom, the side view's direction, its background), which the
/// thumbnail's arrangement leaves out: a change to them is unsaved too, so the header offers Discard and Esc nudges rather
/// than closing it away (batch 1213, seen in the running window: a sheet dragged after Save PNG closed without a word).
fn same_sheet(a: &StateDto, b: &StateDto) -> bool {
    let near = |x: f32, y: f32| (x - y).abs() < 1e-3;
    near(a.ref_sheet_lift, b.ref_sheet_lift)
        && near(a.ref_sheet_zoom, b.ref_sheet_zoom)
        && a.ref_sheet_side_faces_right == b.ref_sheet_side_faces_right
        && a.ref_sheet_background.iter().zip(b.ref_sheet_background).all(|(x, y)| near(*x, y))
}

#[allow(clippy::too_many_arguments)]
fn draw_modal_contents(
    ui: &mut Ui,
    ctx: &egui::Context,
    cx: &Cx,
    s: &mut PhotoshootSession,
    rect: Rect,
    want_close: &mut bool,
    go_sign_in: &mut bool,
    upload_request: &mut Option<(String, PathBuf)>,
    open_folder: &mut Option<PathBuf>,
    route_ask: &mut Option<RouteAsk>,
) {
    let header_h = 56.0;
    let footer_h = if footer_shown(cx, s) { 60.0 } else { 0.0 };
    let header_r = Rect::from_min_size(rect.min, vec2(rect.width(), header_h));
    let footer_r = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_h), rect.max);
    let body_r = Rect::from_min_max(pos2(rect.left() + 16.0, header_r.bottom() + 8.0), pos2(rect.right() - 16.0, footer_r.top() - 8.0));

    // ---- Header ----
    {
        let p = ui.painter().clone();
        let icon_tile = Rect::from_min_size(pos2(header_r.left() + 18.0, header_r.center().y - 18.0), vec2(36.0, 36.0));
        p.rect_filled(icon_tile, theme::radius(11.0), theme::alpha(theme::accent(), 0.14));
        widgets::icon(&p, icon_tile.center(), icons::CAMERA, 17.0, theme::accent());

        let tx = icon_tile.right() + 12.0;
        // Where the X was: what happens to the picture, said by the buttons themselves (batch 1213).
        let mut right_edge = header_actions(ui, cx, s, header_r, want_close, upload_request) - 14.0;
        let nudged = s.nudged_at.is_some_and(|t| ctx.input(|i| i.time) - t < 2.6);
        if nudged {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            let said = Txt::new(tr("Save or discard your changes first"), 12.0).weight(weight::MEDIUM).color(theme::WARN);
            let w = widgets::text_size(ui, &said).x;
            if right_edge - w > tx + 180.0 {
                widgets::text(&p, pos2(right_edge, header_r.center().y), Align2::RIGHT_CENTER, &said);
                right_edge -= w + 14.0;
            }
        }

        // Thumbnail / Ref sheet mode segmented switch when ready and live camera active
        if matches!(s.phase, WorkerPhase::Ready { .. }) && s.custom_image_path.is_none() {
            let mode_opts = [SegOption::new(false, tr("Thumbnail")), SegOption::new(true, tr("Ref sheet"))];
            let mw = widgets::segmented_width(ui, &mode_opts, true).min(220.0);
            let mr = Rect::from_min_size(pos2(right_edge - mw, header_r.center().y - 18.0), vec2(mw, 36.0));
            let mut mu = ui.new_child(UiBuilder::new().max_rect(mr).id_salt("ps-mode-seg"));
            if widgets::segmented(&mut mu, "ps-mode", &mut s.state.ref_sheet_open, &mode_opts, true) {
                s.send_render(false, true, false);
            }
            right_edge = mr.left() - 14.0;
        }

        // Attached/batch subtle pill when ready
        if let (WorkerPhase::Ready { mode }, false) = (&s.phase, nudged) {
            // A state, not a button: where the pictures are rendered, with what that means on hover.
            let mut dot = theme::OK;
            let (badge, why) = match mode {
                WorkerMode::Attached => (
                    tr("Using your open Unity").to_string(),
                    tr("The pictures are rendered by the Unity editor you have open on this project. Your scene and selection are left as they are.").to_string(),
                ),
                WorkerMode::Batch => (
                    tr("Unity running in the background").to_string(),
                    tr("Unity runs hidden on this project while the studio is open and quits when you close it. Close the studio before opening the project in Unity.").to_string(),
                ),
                WorkerMode::Player => match &s.build_label {
                    Some((label, more, changed)) => {
                        if *changed {
                            dot = theme::WARN;
                        }
                        (label.clone(), more.clone())
                    }
                    None => (tr("From the avatar's last build").to_string(), String::new()),
                },
            };
            let bt = Txt::new(badge, 11.0).color(theme::fg_2());
            let bw = widgets::text_size(ui, &bt).x + 34.0;
            if right_edge - bw > tx + 180.0 {
                let br = Rect::from_min_size(pos2(right_edge - bw, header_r.center().y - 11.0), vec2(bw, 22.0));
                p.rect_filled(br, theme::radius(11.0), theme::white(0.06));
                p.circle_filled(pos2(br.left() + 12.0, br.center().y), 3.5, dot);
                widgets::text(&p, pos2(br.left() + 22.0, br.center().y), Align2::LEFT_CENTER, &bt);
                let _ = ui.interact(br, Id::unique("ps-unity-state"), Sense::hover()).on_hover_text(why);
                right_edge = br.left() - 12.0;
            }
        }

        let max_title_w = (right_edge - tx).max(120.0);
        widgets::text_truncated(
            &p,
            pos2(tx, header_r.center().y - 9.0),
            Align2::LEFT_CENTER,
            &Txt::new(tr("Avatar thumbnail"), 15.5).weight(weight::SEMIBOLD),
            max_title_w,
        );
        let sub = tr!("{avatar} · {project}", avatar = s.avatar.name, project = s.project.name);
        widgets::text_truncated(
            &p,
            pos2(tx, header_r.center().y + 10.0),
            Align2::LEFT_CENTER,
            &Txt::new(sub, 12.0).color(theme::fg_3()),
            max_title_w,
        );

        p.line_segment([pos2(rect.left() + 18.0, header_r.bottom()), pos2(rect.right() - 18.0, header_r.bottom())], Stroke::new(1.0, theme::white(0.06)));
    }

    // ---- Body ----
    let show_studio = matches!(s.phase, WorkerPhase::Ready { .. }) || s.custom_image_tex.is_some();
    if show_studio {
        let gap = 14.0;
        let left_w = ((body_r.width() - gap) * 0.50).clamp(360.0, 560.0);
        let left_r = Rect::from_min_size(body_r.min, vec2(left_w, body_r.height()));
        let right_r = Rect::from_min_max(pos2(left_r.right() + gap, body_r.top()), body_r.max);

        // Left column: fixed 4:3 preview stage + Framing card (NO scroll area!)
        let mut lu = ui.new_child(UiBuilder::new().max_rect(left_r).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("ps-left"));
        lu.spacing_mut().item_spacing.y = 0.0;
        let text_tab_active = s.style.tab == style_pane::StyleTab::Text;
        let cact = show_stage_and_framing(
            &mut lu,
            &mut s.state,
            &mut s.canvas,
            s.preview.as_ref(),
            s.custom_image_tex.as_ref(),
            s.placement_per_frame,
            s.ref_sheet_lift_per_view,
            s.text_bounds,
            text_tab_active,
            s.in_flight_render,
            body_r.height(),
        );

        if cact.begin_turn && s.worker.is_some() {
            let seq = s.next_seq();
            if let Some(w) = &s.worker {
                let _ = w.send(WorkerCommand::BeginTurn(SeqPayload { seq }));
            }
        }
        if let Some(preset) = cact.apply_preset {
            if s.worker.is_some() {
                let seq = s.next_seq();
                s.in_flight_render = true;
                if let Some(w) = &s.worker {
                    let _ = w.send(WorkerCommand::ApplyPreset(ApplyPresetPayload {
                        seq,
                        preset: preset.into(),
                        width: render_size(s.state.ref_sheet_open, false).0,
                        height: render_size(s.state.ref_sheet_open, false).1,
                    }));
                }
            }
        } else if cact.reset_framing {
            if s.worker.is_some() {
                let seq = s.next_seq();
                s.in_flight_render = true;
                if let Some(w) = &s.worker {
                    let _ = w.send(WorkerCommand::ResetFraming(ResetFramingPayload {
                        seq,
                        width: render_size(s.state.ref_sheet_open, false).0,
                        height: render_size(s.state.ref_sheet_open, false).1,
                    }));
                }
            }
        } else if let Some(interactive) = cact.render {
            s.send_render(interactive, false, false);
        }
        if cact.browse_image && !s.fixture {
            start_pick_custom_image(ctx, s);
        }
        if cact.save_png && !s.fixture && !s.capturing && !s.pick_png.running() {
            let name = format!("{}.png", orbiters_core::safe_file_name(&tr!("{avatar} ref sheet", avatar = s.avatar.name)));
            s.pick_png = Job::spawn(ctx, move || {
                rfd::FileDialog::new().set_title(tr("Save the ref sheet as PNG")).add_filter("PNG", &["png"]) /* i18n: not shown (a format's name, the same in every language) */.set_file_name(&name).save_file()
            });
        }
        if cact.clear_custom_image {
            s.custom_image_path = None;
            s.custom_image_tex = None;
        }

        // Right column: ONE single scroll area containing the Style card (never nested!)
        let mut ru = ui.new_child(UiBuilder::new().max_rect(right_r).id_salt("ps-right"));
        ru.set_clip_rect(right_r.intersect(ui.clip_rect()));
        let catalog = s.catalog.clone().unwrap_or_default();
        let mut sact = style_pane::StyleActions::default();
        egui::ScrollArea::vertical()
            .id_salt("photoshoot-style-scroll")
            .auto_shrink([false, false])
            .show(&mut ru, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin { right: 10, ..Default::default() }).show(ui, |ui| {
                    sact = style_pane::show(
                        ui,
                        &catalog,
                        &mut s.state,
                        &mut s.style,
                        &s.swatches,
                        &s.shot_colors,
                        s.custom_image_tex.is_some(),
                    );
                });
            });

        if let Some((kind, keys)) = sact.visible_swatches {
            if s.last_prioritized.as_ref() != Some(&(kind, keys.clone())) {
                if let Some(loader) = s.swatch_loader.as_ref() {
                    loader.prioritize(kind, keys.clone());
                }
                s.last_prioritized = Some((kind, keys));
            }
        }
        if let Some((interactive, refit, force_bs)) = sact.render {
            s.send_render(interactive, refit, force_bs);
        }
        if sact.add_pose && !s.fixture {
            // A pose comes from an animation inside the project (Unity reads it as an asset): start there.
            let assets = s.project.path.join("Assets");
            s.pick_pose = Job::spawn(ctx, move || {
                rfd::FileDialog::new()
                    .set_title(tr("Add a pose animation"))
                    .add_filter(tr("Poses"), &POSE_EXTENSIONS)
                    .set_directory(assets)
                    .pick_file()
            });
        }
        if let Some(ap) = sact.remove_pose {
            if let Some(w) = &s.worker {
                let _ = w.send(WorkerCommand::RemovePose(AssetPathPayload { asset_path: ap }));
            }
        }
        if sact.add_background && !s.fixture {
            s.pick_bg = Job::spawn(ctx, move || {
                rfd::FileDialog::new()
                    .set_title(tr("Add a background image"))
                    .add_filter(tr("Pictures"), &BACKGROUND_EXTENSIONS)
                    .pick_file()
            });
        }
        if let Some(ap) = sact.remove_background {
            if let Some(w) = &s.worker {
                let _ = w.send(WorkerCommand::RemoveBackground(AssetPathPayload { asset_path: ap }));
            }
        }
    } else if !matches!(s.route, Route::Started) {
        draw_route_body(ui, ctx, s, body_r, route_ask);
    } else {
        draw_non_ready_body(ui, ctx, s, body_r, open_folder);
    }

    // ---- Footer ----
    if footer_h > 0.0 {
        ui.painter().line_segment([pos2(rect.left() + 18.0, footer_r.top()), pos2(rect.right() - 18.0, footer_r.top())], Stroke::new(1.0, theme::white(0.06)));
        draw_footer(ui, cx, s, footer_r, go_sign_in, open_folder);
    }
}

/// What Save keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaveKind {
    /// The thumbnail uploaded to VRChat (a copy in the project if asked), or the picture chosen from the computer.
    Vrchat,
    /// The thumbnail into the project (not signed in to VRChat).
    Project,
    /// The reference sheet into the project.
    RefSheet,
}

/// The studio's one set of actions, at the header's right where its X was (batch 1213, the owner: "replace the close button of
/// the modal by the discard / save / close buttons to avoid confusion"): Save keeps the picture and closes; Discard closes without
/// keeping it, shown only while something is not saved; Close otherwise. Returns the left edge of what it drew.
fn header_actions(ui: &mut Ui, cx: &Cx, s: &mut PhotoshootSession, header: Rect, want_close: &mut bool, upload_request: &mut Option<(String, PathBuf)>) -> f32 {
    let signed_in = cx.snap.vrchat_login.allowed && cx.snap.vrchat_login.user.is_some();
    let uploading = s.active_upload(cx).is_some();
    let busy = s.capturing || uploading;
    let (h, y) = (36.0, header.center().y - 18.0);
    let mut right = header.right() - 18.0;
    if let Some(kind) = s.save_kind(signed_in) {
        let (label, tip) = match kind {
            SaveKind::Vrchat if s.capturing => (tr("Rendering 1200 × 900…"), ""),
            SaveKind::Vrchat if uploading => (tr("Uploading to VRChat…"), ""),
            SaveKind::Vrchat => (tr("Save to VRChat"), tr("Uploads this picture as the avatar's thumbnail on VRChat and keeps the studio's arrangement, then closes")),
            SaveKind::Project if s.capturing => (tr("Saving…"), ""),
            SaveKind::Project => (tr("Save to project"), tr("Saves this picture in the project and keeps the studio's arrangement, then closes")),
            SaveKind::RefSheet if s.capturing => (tr("Rendering ref sheet…"), ""),
            SaveKind::RefSheet => (tr("Save ref sheet"), tr("Saves the reference sheet in the project and keeps the studio's arrangement, then closes")),
        };
        let icon = if kind == SaveKind::Vrchat { icons::CLOUD_ARROW_UP } else { icons::FLOPPY_DISK };
        let save = Button::new(label).icon(icon).variant(Variant::Primary).size(Size::Md).enabled(!busy).id_salt("ps-save");
        let w = save.desired_width(ui);
        let r = Rect::from_min_size(pos2(right - w, y), vec2(w, h));
        let mut resp = save.show_at(ui, r);
        if !tip.is_empty() {
            resp = resp.on_hover_text(tip);
        }
        if widgets::activated(&resp) {
            s.save(kind, upload_request);
        }
        right = r.left() - 8.0;
    }
    if s.pending() {
        let discard = Button::new(tr("Discard")).variant(Variant::Secondary).size(Size::Md).enabled(!busy).id_salt("ps-discard");
        let w = discard.desired_width(ui);
        let r = Rect::from_min_size(pos2(right - w, y), vec2(w, h));
        if widgets::activated(&discard.show_at(ui, r).on_hover_text(tr("Closes the studio without keeping this picture or the changes made since the last save"))) {
            s.close();
        }
        right = r.left();
    } else {
        let close = Button::new(tr("Close")).variant(Variant::Ghost).size(Size::Md).enabled(!busy).id_salt("ps-close");
        let w = close.desired_width(ui);
        let r = Rect::from_min_size(pos2(right - w, y), vec2(w, h));
        if widgets::activated(&close.show_at(ui, r)) {
            *want_close = true;
        }
        right = r.left();
    }
    right
}

/// Whether the footer has anything to say: the studio's own lines (the sign-in, the copy in the project, an upload, a notice).
fn footer_shown(cx: &Cx, s: &PhotoshootSession) -> bool {
    // Ready, the thumbnail's footer has its sign-in line or its "Also save PNG in project"; the ref sheet's has nothing of its own.
    (matches!(s.phase, WorkerPhase::Ready { .. }) && !s.state.ref_sheet_open)
        || s.custom_image_path.is_some()
        || s.banner.is_some()
        || s.capturing
        || s.active_upload(cx).is_some()
}

fn draw_non_ready_body(
    ui: &mut Ui,
    ctx: &egui::Context,
    s: &mut PhotoshootSession,
    body_r: Rect,
    open_folder: &mut Option<PathBuf>,
) {
    let card_w = 560.0_f32.min(body_r.width() - 24.0);
    let card_h = 270.0_f32.min(body_r.height() - 24.0);
    let card = Rect::from_center_size(body_r.center(), vec2(card_w, card_h));
    widgets::frame(ui.painter(), card, 18.0, theme::surface());

    let inner = card.shrink2(vec2(26.0, 24.0));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("ps-status-card"));

    let via_player = s.build_label.is_some();
    match s.phase.clone() {
        WorkerPhase::StartingBatch { .. } | WorkerPhase::Connecting { .. } | WorkerPhase::LoadingAvatar { .. } if via_player => {
            draw_calm_card(&mut cu, inner.width(), &tr!("Getting {avatar} ready…", avatar = s.avatar.name));
        }
        WorkerPhase::StartingBatch { stage } => {
            draw_loading_card(&mut cu, inner.width(), stage.label(), stage.progress(), s.opened_at.elapsed().as_secs(), false, s.first_import);
        }
        WorkerPhase::Attaching { .. } => {
            draw_loading_card(&mut cu, inner.width(), tr("Connecting to your open Unity editor…"), 0.55, s.opened_at.elapsed().as_secs(), true, false);
        }
        WorkerPhase::Connecting { .. } => {
            draw_loading_card(&mut cu, inner.width(), StartupStage::Connecting.label(), StartupStage::Connecting.progress(), s.opened_at.elapsed().as_secs(), false, s.first_import);
        }
        WorkerPhase::LoadingAvatar { .. } => {
            draw_loading_card(&mut cu, inner.width(), StartupStage::LoadingAvatar.label(), StartupStage::LoadingAvatar.progress(), s.opened_at.elapsed().as_secs(), false, s.first_import);
        }
        WorkerPhase::NeedsPackage(status) => {
            let (title, body) = match status {
                PackageStatus::Outdated { installed, required } => (
                    tr("Orbiters Toolkit needs an update"),
                    tr!(
                        "This project has Orbiters Toolkit {installed}. Background thumbnail photoshoots require {required} or newer so Unity can render your avatar with its real shaders.",
                        installed = installed,
                        required = required
                    ),
                ),
                PackageStatus::Missing { required } => (
                    tr("Orbiters Toolkit is not installed"),
                    tr!(
                        "Install Orbiters Toolkit {required} in this project to take thumbnail photoshoots without opening Unity yourself.",
                        required = required
                    ),
                ),
                PackageStatus::Ready { .. } => (tr("Preparing…"), String::new()),
            };
            draw_icon_heading(&mut cu, icons::CUBE, theme::accent(), title);
            draw_wrapped(&mut cu, inner.width(), &body, theme::fg_2());
            cu.add_space(16.0);

            if let Some(why) = s.install_unavailable.clone() {
                draw_wrapped(&mut cu, inner.width(), &why, theme::WARN);
                cu.add_space(8.0);
                let (row, _) = cu.allocate_exact_size(vec2(inner.width(), 40.0), Sense::hover());
                let pick = Button::new(tr("Pick image file…")).icon(icons::IMAGE).variant(Variant::Secondary).size(Size::Md).id_salt("ps-pkg-browse");
                let pw = pick.desired_width(&cu).min(inner.width());
                if widgets::activated(&pick.show_at(&mut cu, Rect::from_min_size(row.min, vec2(pw, 40.0)))) && !s.fixture {
                    start_pick_custom_image(ctx, s);
                }
            } else if s.install_pkg.running() {
                let (row, _) = cu.allocate_exact_size(vec2(inner.width(), 32.0), Sense::hover());
                feedback::spinner(cu.painter(), pos2(row.left() + 12.0, row.center().y), 8.0, 2.0, theme::accent());
                widgets::text(cu.painter(), pos2(row.left() + 30.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Installing Orbiters Toolkit…"), 13.0).color(theme::fg()));
            } else {
                let (row, _) = cu.allocate_exact_size(vec2(inner.width(), 40.0), Sense::hover());
                let install = Button::new(tr("Install & update Orbiters Toolkit"))
                    .icon(icons::CLOUD_ARROW_UP)
                    .variant(Variant::Primary)
                    .size(Size::Md)
                    .id_salt("ps-install-toolkit");
                let iw = install.desired_width(&cu).min(inner.width() * 0.62);
                if widgets::activated(&install.show_at(&mut cu, Rect::from_min_size(row.min, vec2(iw, 40.0)))) && !s.fixture {
                    let project_path = s.project.path.clone();
                    s.install_pkg = Job::spawn(ctx, move || {
                        let vcc = orbiters_projects::vcc_dir();
                        // The studio needs Orbiters Toolkit only; My Avatar is updated with it when the project has it
                        // (its own requirement on the Toolkit), never added to a project that does not.
                        let names: &[&str] = if project_path.join("Packages").join(MY_AVATAR_PACKAGE).is_dir() {
                            &[TOOLKIT_PACKAGE, MY_AVATAR_PACKAGE]
                        } else {
                            &[TOOLKIT_PACKAGE]
                        };
                        orbiters_projects::runtime()
                            .map_err(|e| format!("{e:#}"))?
                            .block_on(orbiters_projects::vpm::install_orbiters(&vcc, &project_path, names))
                            .map_err(|e| format!("{e:#}"))
                    });
                }

                let pick = Button::new(tr("Pick image file…")).icon(icons::IMAGE).variant(Variant::Secondary).size(Size::Md).id_salt("ps-pkg-browse");
                let pw = pick.desired_width(&cu).min((inner.width() - iw - 10.0).max(100.0));
                if widgets::activated(&pick.show_at(&mut cu, Rect::from_min_size(pos2(row.left() + iw + 10.0, row.top()), vec2(pw, 40.0)))) && !s.fixture {
                    start_pick_custom_image(ctx, s);
                }
            }
        }
        WorkerPhase::ProjectLocked => {
            draw_icon_heading(&mut cu, icons::LOCK_SIMPLE, theme::WARN, tr("This project is currently locked"));
            draw_wrapped(
                &mut cu,
                inner.width(),
                tr("Another Unity process is holding this project's lock file. Wait for it to finish closing (or open the project in Unity so Orbiters can attach to it), then try again."),
                theme::fg_2(),
            );
            cu.add_space(16.0);
            draw_retry_row(&mut cu, ctx, s, inner.width(), open_folder);
        }
        WorkerPhase::TimedOut { message, .. } | WorkerPhase::Crashed { message, .. } | WorkerPhase::Failed { message } => {
            draw_icon_heading(&mut cu, icons::WARNING, theme::DANGER, tr("Could not start the photoshoot studio"));
            draw_wrapped(&mut cu, inner.width(), &message, theme::fg_2());
            cu.add_space(16.0);
            draw_retry_row(&mut cu, ctx, s, inner.width(), open_folder);
        }
        _ => {
            draw_loading_card(&mut cu, inner.width(), tr("Preparing photoshoot studio…"), 0.15, s.opened_at.elapsed().as_secs(), false, s.first_import);
        }
    }
}

/// A quiet wait: a spinner and one line, nothing counting.
fn draw_calm_card(ui: &mut Ui, w: f32, label: &str) {
    let (top, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    feedback::spinner(ui.painter(), pos2(top.left() + 14.0, top.center().y), 10.0, 2.2, theme::accent());
    widgets::text(ui.painter(), pos2(top.left() + 36.0, top.center().y), Align2::LEFT_CENTER, &Txt::new(label, 14.5).color(theme::fg_2()));
}

/// The studio's way to the avatar while it is not started: deciding, downloading, waiting for Unity, or what the person
/// may do when the avatar has no build.
fn draw_route_body(ui: &mut Ui, ctx: &egui::Context, s: &mut PhotoshootSession, body_r: Rect, route_ask: &mut Option<RouteAsk>) {
    let no_build = matches!(s.route, Route::NoBuild { .. } | Route::InstallFailed(_));
    let card_w = 580.0_f32.min(body_r.width() - 24.0);
    // A card with choices is as tall as what it said last frame (its text wraps differently in each language).
    let measured = Id::new("ps-route-card-h");
    let fits = ui.ctx().data(|d| d.get_temp::<f32>(measured)).filter(|_| no_build);
    let card_h = if no_build { fits.unwrap_or(400.0_f32) } else { 150.0 }.min(body_r.height() - 24.0);
    let card = Rect::from_center_size(body_r.center(), vec2(card_w, card_h));
    widgets::frame(ui.painter(), card, 18.0, theme::surface());
    let inner = card.shrink2(vec2(26.0, 24.0));
    let mut cu = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)).id_salt("ps-route-card"));
    let w = inner.width();
    match &s.route {
        Route::Choosing(_) | Route::Started => draw_calm_card(&mut cu, w, &tr!("Getting {avatar} ready…", avatar = s.avatar.name)),
        Route::Installing => {
            draw_calm_card(&mut cu, w, tr("Downloading the studio (only the first time)…"));
            cu.add_space(8.0);
            if let crate::studio_player::Install::Downloading { read, total, started } = crate::studio_player::install_status() {
                let fraction = if total > 0 { read as f32 / total as f32 } else { 0.0 };
                widgets::progress(&mut cu, Id::new("ps-studio-download"), fraction, 6.0);
                cu.add_space(8.0);
                let rate = read as f64 / started.elapsed().as_secs_f64().max(0.5);
                let left = if read > 0 && rate > 1.0 { ((total.saturating_sub(read)) as f64 / rate).ceil() as u64 } else { 0 };
                let line = if left > 0 {
                    tr!("{done} of {total} MB · about {seconds} s left", done = read / 1_000_000, total = total / 1_000_000, seconds = left)
                } else {
                    tr!("{done} of {total} MB", done = read / 1_000_000, total = total / 1_000_000)
                };
                widgets::text(cu.painter(), cu.cursor().min + vec2(0.0, 8.0), Align2::LEFT_CENTER, &Txt::new(line, 11.5).mono().color(theme::fg_4()));
            }
        }
        Route::Downloading(_) => {
            draw_calm_card(&mut cu, w, &tr!("Downloading {avatar} from VRChat…", avatar = s.avatar.name));
            cu.add_space(6.0);
            draw_wrapped(&mut cu, w, tr("The Windows version you uploaded, with your VRChat account. Nothing is uploaded."), theme::fg_3());
        }
        Route::WaitingForEditor => {
            draw_calm_card(&mut cu, w, tr("Waiting for Unity to open the project…"));
            cu.add_space(6.0);
            draw_wrapped(&mut cu, w, tr("The studio uses it as soon as it is open."), theme::fg_3());
        }
        Route::NoBuild { .. } | Route::InstallFailed(_) => {
            let (why, old_toolkit, install_failed) = match &s.route {
                Route::NoBuild { why, old_toolkit } => (why.clone(), *old_toolkit, false),
                Route::InstallFailed(why) => (Some(why.clone()), false, true),
                _ => (None, false, false),
            };
            let (heading, body) = if install_failed {
                // The avatar has a build: only the studio is missing.
                (tr("The studio could not be downloaded"), tr("Try again in a moment, or open the project in Unity: the studio then uses it."))
            } else if !crate::studio_player::SUPPORTED {
                (tr("Build this avatar once in Unity"), tr("On this computer the studio uses Unity: open the project in Unity and the studio uses it, or start Unity in the background."))
            } else if old_toolkit {
                (tr("Build this avatar once in Unity"), tr("The studio shows your avatar from its last build, without opening Unity. This avatar has none yet, and this project's Orbiters Toolkit is too old to keep one: update it to 0.5.16 or newer, then in Unity open the VRChat SDK panel and choose Build & Test. Then come back here."))
            } else {
                (tr("Build this avatar once in Unity"), tr("The studio shows your avatar from its last build, without opening Unity. This avatar has none yet: in Unity, open the VRChat SDK panel and choose Build & Test, or upload it. Then come back here."))
            };
            draw_icon_heading(&mut cu, if install_failed { icons::WARNING } else { icons::CUBE }, if install_failed { theme::WARN } else { theme::accent() }, heading);
            draw_wrapped(&mut cu, w, body, theme::fg_2());
            if let Some(why) = why {
                cu.add_space(6.0);
                draw_wrapped(&mut cu, w, &why, theme::WARN);
            }
            cu.add_space(14.0);
            let row = |cu: &mut Ui, button: Button| -> bool {
                let (r, _) = cu.allocate_exact_size(vec2(w, 38.0), Sense::hover());
                let bw = button.desired_width(cu).min(w);
                widgets::activated(&button.show_at(cu, Rect::from_min_size(r.min, vec2(bw, 38.0))))
            };
            if row(&mut cu, Button::new(tr("Open the project in Unity")).icon(icons::PLAY).variant(Variant::Primary).size(Size::Md).id_salt("ps-route-open")) && !s.fixture {
                *route_ask = Some(RouteAsk::OpenUnity);
            }
            draw_wrapped(&mut cu, w, tr("The studio uses it as soon as it is open."), theme::fg_4());
            cu.add_space(8.0);
            if crate::studio_player::SUPPORTED && !install_failed && s.own_avatar && !s.avatar.id.is_empty() {
                if row(&mut cu, Button::new(tr("Use the version on VRChat")).icon(icons::DOWNLOAD_SIMPLE).variant(Variant::Secondary).size(Size::Md).id_salt("ps-route-vrchat")) && !s.fixture {
                    *route_ask = Some(RouteAsk::FromVrchat);
                }
                draw_wrapped(&mut cu, w, tr("Downloads the Windows version you uploaded to VRChat, with your account. Changes made since the upload are not shown."), theme::fg_4());
                cu.add_space(8.0);
            }
            let (r, _) = cu.allocate_exact_size(vec2(w, 36.0), Sense::hover());
            let again = Button::new(tr("Try again")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Ghost).size(Size::Md).id_salt("ps-route-again");
            let aw = again.desired_width(&cu);
            if widgets::activated(&again.show_at(&mut cu, Rect::from_min_size(r.min, vec2(aw, 36.0)))) && !s.fixture {
                s.restart_worker(ctx);
            }
            let slow = Button::new(tr("Open Unity in the background (slow)")).variant(Variant::Ghost).size(Size::Md).id_salt("ps-route-slow");
            let sw = slow.desired_width(&cu).min((w - aw - 8.0).max(80.0));
            if widgets::activated(&slow.show_at(&mut cu, Rect::from_min_size(pos2(r.left() + aw + 8.0, r.top()), vec2(sw, 36.0)))) && !s.fixture {
                *route_ask = Some(RouteAsk::BackgroundUnity);
            }
            let used = cu.min_rect().height() + 48.0;
            if fits.is_none_or(|h| (h - used).abs() > 0.5) {
                ui.ctx().data_mut(|d| d.insert_temp(measured, used));
                ui.ctx().request_repaint();
            }
        }
    }
}

fn draw_loading_card(ui: &mut Ui, w: f32, stage_label: &str, progress: f32, elapsed_secs: u64, attached: bool, first_import: bool) {
    let (top, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    feedback::spinner(ui.painter(), pos2(top.left() + 14.0, top.center().y), 11.0, 2.4, theme::accent());
    widgets::text(ui.painter(), pos2(top.left() + 36.0, top.center().y), Align2::LEFT_CENTER, &Txt::new(stage_label, 15.0).weight(weight::SEMIBOLD));

    ui.add_space(10.0);
    // Smooth progress bar
    let (bar_r, _) = ui.allocate_exact_size(vec2(w, 8.0), Sense::hover());
    ui.painter().rect_filled(bar_r, theme::radius(4.0), theme::white(0.08));
    let fill = Rect::from_min_size(bar_r.min, vec2((bar_r.width() * progress.clamp(0.05, 1.0)).max(12.0), bar_r.height()));
    ui.painter().rect_filled(fill, theme::radius(4.0), theme::accent());

    ui.add_space(12.0);
    let desc = if first_import && !attached {
        tr("Unity is importing this project for the first time, hidden in the background. This can take several minutes for a large project; later starts take well under a minute.")
    } else if attached {
        tr("Using your open Unity editor. Your scene stays as it is.")
    } else {
        tr("This takes about as long as opening the project in Unity.")
    };
    draw_wrapped(ui, w, desc, theme::fg_3());

    ui.add_space(12.0);
    let elapsed_txt = tr!("Elapsed: {secs}s", secs = elapsed_secs);
    widgets::text(ui.painter(), ui.cursor().min + vec2(0.0, 8.0), Align2::LEFT_CENTER, &Txt::new(elapsed_txt, 11.5).mono().color(theme::fg_4()));
}

fn draw_icon_heading(ui: &mut Ui, glyph: &'static str, color: Color32, title: &str) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let badge = Rect::from_min_size(row.min, vec2(32.0, 32.0));
    ui.painter().rect_filled(badge, theme::radius(10.0), theme::alpha(color, 0.14));
    widgets::icon(ui.painter(), badge.center(), glyph, 16.0, color);
    widgets::text(ui.painter(), pos2(badge.right() + 12.0, badge.center().y), Align2::LEFT_CENTER, &Txt::new(title, 15.0).weight(weight::SEMIBOLD));
    ui.add_space(8.0);
}

fn draw_wrapped(ui: &mut Ui, w: f32, text: &str, color: Color32) {
    let g = ui.painter().layout_job(Txt::new(text, 12.5).color(color).line_height(19.0).job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 4.0), Sense::hover());
    ui.painter().galley(r.min, g, color);
}

fn draw_retry_row(
    ui: &mut Ui,
    ctx: &egui::Context,
    s: &mut PhotoshootSession,
    w: f32,
    open_folder: &mut Option<PathBuf>,
) {
    let (row, _) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
    let mut x = row.left();

    let retry = Button::new(tr("Try again")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Primary).size(Size::Md).id_salt("ps-retry");
    let rw = retry.desired_width(ui);
    if widgets::activated(&retry.show_at(ui, Rect::from_min_size(pos2(x, row.top()), vec2(rw, 38.0)))) {
        s.restart_worker(ctx);
    }
    x += rw + 10.0;

    let pick = Button::new(tr("Pick image file…")).icon(icons::IMAGE).variant(Variant::Secondary).size(Size::Md).id_salt("ps-err-browse");
    let pw = pick.desired_width(ui);
    if widgets::activated(&pick.show_at(ui, Rect::from_min_size(pos2(x, row.top()), vec2(pw, 38.0)))) && !s.fixture {
        start_pick_custom_image(ctx, s);
    }
    x += pw + 10.0;

    if let Some(lp) = s.log_path.clone() {
        let log_btn = Button::new(tr("Open Unity log")).icon(icons::FOLDER_OPEN).variant(Variant::Ghost).size(Size::Md).id_salt("ps-open-log");
        let lw = log_btn.desired_width(ui);
        if x + lw <= row.right() && widgets::activated(&log_btn.show_at(ui, Rect::from_min_size(pos2(x, row.top()), vec2(lw, 38.0)))) {
            *open_folder = Some(lp);
        }
    }
}

fn draw_footer(ui: &mut Ui, cx: &Cx, s: &mut PhotoshootSession, footer: Rect, go_sign_in: &mut bool, open_folder: &mut Option<PathBuf>) {
    let inner = footer.shrink2(vec2(18.0, 12.0));
    let signed_in = cx.snap.vrchat_login.allowed && cx.snap.vrchat_login.user.is_some();
    let active_upload = s.active_upload(cx);
    let mut right = inner.right();

    // Not signed in to VRChat: Save keeps the picture in the project; the way to VRChat is offered here.
    if !signed_in && !s.state.ref_sheet_open {
        let sign_in = Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(Variant::Secondary).size(Size::Md).id_salt("ps-sign-in");
        let siw = sign_in.desired_width(ui);
        let sir = Rect::from_min_size(pos2(right - siw, inner.center().y - 18.0), vec2(siw, 36.0));
        if widgets::activated(&sign_in.show_at(ui, sir)) {
            *go_sign_in = true;
        }
        right = sir.left() - 14.0;
    }

    // Left status area
    let left_w = (right - inner.left()).max(0.0);
    if left_w < 80.0 {
        return;
    }
    let left_r = Rect::from_min_size(inner.min, vec2(left_w, inner.height()));

    if let Some(u) = active_upload {
        let step_label = u.step.map_or(tr("Uploading to VRChat…"), |st| st.label());
        let pct = u.step.map_or(0.15, |st| st.progress());
        feedback::spinner(ui.painter(), pos2(left_r.left() + 10.0, left_r.center().y - 6.0), 6.0, 1.8, theme::accent());
        widgets::text_truncated(
            ui.painter(),
            pos2(left_r.left() + 24.0, left_r.center().y - 6.0),
            Align2::LEFT_CENTER,
            &Txt::new(step_label, 12.5).weight(weight::MEDIUM),
            left_w - 28.0,
        );
        let bar = Rect::from_min_size(pos2(left_r.left(), left_r.bottom() - 8.0), vec2(left_w.min(320.0), 5.0));
        ui.painter().rect_filled(bar, theme::radius(2.5), theme::white(0.08));
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * pct).max(8.0), bar.height())), theme::radius(2.5), theme::accent());
    } else if s.capturing {
        feedback::spinner(ui.painter(), pos2(left_r.left() + 10.0, left_r.center().y), 6.5, 1.8, theme::accent());
        widgets::text_truncated(
            ui.painter(),
            pos2(left_r.left() + 24.0, left_r.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(tr("Capturing full-resolution shot in Unity…"), 12.5).color(theme::fg_2()),
            left_w - 28.0,
        );
    } else if let Some((tone, ref msg)) = s.banner {
        let (glyph, color) = match tone {
            Tone::Ok => (icons::CHECK_CIRCLE, theme::OK),
            Tone::Warn => (icons::WARNING, theme::WARN),
            Tone::Danger => (icons::WARNING_CIRCLE, theme::DANGER),
            _ => (icons::INFO, theme::fg_2()),
        };
        widgets::icon(ui.painter(), pos2(left_r.left() + 10.0, left_r.center().y), glyph, 15.0, color);
        let mut msg_w = left_w - 26.0;
        if tone == Tone::Ok {
            if let Some(ref folder) = s.saved_local_folder {
                let open_b = Button::new(tr("Open folder")).icon(icons::FOLDER_OPEN).variant(Variant::Ghost).size(Size::Sm).id_salt("ps-open-saved");
                let ow = open_b.desired_width(ui);
                if ow + 120.0 < msg_w {
                    let or = Rect::from_min_size(pos2(left_r.right() - ow, left_r.center().y - 16.0), vec2(ow, 32.0));
                    if widgets::activated(&open_b.show_at(ui, or)) {
                        *open_folder = Some(folder.clone());
                    }
                    msg_w -= ow + 8.0;
                }
            }
        }
        widgets::text_truncated(ui.painter(), pos2(left_r.left() + 24.0, left_r.center().y), Align2::LEFT_CENTER, &Txt::new(msg, 12.5).color(color), msg_w.max(40.0));
    } else if !signed_in && !s.state.ref_sheet_open {
        widgets::icon(ui.painter(), pos2(left_r.left() + 10.0, left_r.center().y), icons::INFO, 15.0, theme::accent());
        widgets::text_truncated(
            ui.painter(),
            pos2(left_r.left() + 26.0, left_r.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(tr("Sign in to VRChat to update this avatar's thumbnail."), 12.5).color(theme::fg_2()),
            left_w - 30.0,
        );
    } else if matches!(s.phase, WorkerPhase::Ready { .. }) && !s.state.ref_sheet_open && s.custom_image_path.is_none() {
        // Subtle "Keep a copy in project" toggle matching My Avatar's local project save.
        let sw = Rect::from_min_size(pos2(left_r.left(), left_r.center().y - 14.0), vec2(48.0, 28.0));
        let mut su = ui.new_child(UiBuilder::new().max_rect(sw).id_salt("ps-keep-copy-u"));
        widgets::toggle(&mut su, "ps-keep-copy", &mut s.save_copy_in_project);
        widgets::text_truncated(
            ui.painter(),
            pos2(sw.right() + 10.0, left_r.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(tr("Also save PNG in project"), 12.5).color(theme::fg_2()),
            (left_w - 60.0).max(40.0),
        );
    }
}

fn start_pick_custom_image(ctx: &egui::Context, s: &mut PhotoshootSession) {
    s.pick_custom = Job::spawn(ctx, move || {
        let path = rfd::FileDialog::new()
            .set_title(tr("Choose an avatar thumbnail image"))
            .add_filter(tr("Pictures"), &IMAGE_EXTENSIONS)
            .pick_file()?;
        let bytes = std::fs::read(&path).ok()?;
        let rgb = crate::controller::vrchat_data::fit_picture(&bytes).ok()?;
        let small = image::imageops::resize(&rgb, 512, 384, image::imageops::FilterType::Triangle);
        let img = ColorImage::from_rgb([512, 384], small.as_raw());
        Some((path, img))
    });
}

fn upload_texture(ctx: &egui::Context, name: &str, img: &DecodedImage) -> TextureHandle {
    let color = ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.rgba);
    ctx.load_texture(name, color, TextureOptions::LINEAR)
}

fn write_temp_upload_png(png: &[u8]) -> Option<PathBuf> {
    let dir = orbiters_projects::data_dir().join("Photoshoot");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("upload-{}.png", uuid::Uuid::new_v4()));
    std::fs::write(&path, png).ok()?;
    Some(path)
}

#[cfg(test)]
mod swatch_routing_tests {
    use super::*;
    use orbiters_projects::photoshoot::{BackgroundItemDto, LightItemDto, PoseItemDto, SwatchMetaPayload};

    #[test]
    fn unity_swatch_updates_match_style_pane_lookup_keys_and_survive_tab_switches() {
        let cat = CatalogPayload {
            avatar_name: "Ultirex".into(),
            poses: vec![
                PoseItemDto { display_name: "Default Pose".into(), asset_path: String::new(), custom: false },
                PoseItemDto {
                    display_name: "Bow".into(),
                    asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/bow_pose.anim".into(),
                    custom: false,
                },
            ],
            lights: vec![LightItemDto { display_name: "Studio Soft".into() }],
            backgrounds: vec![
                BackgroundItemDto { display_name: "Color".into(), asset_path: String::new(), solid_color: true, custom: false },
                BackgroundItemDto {
                    display_name: "Forest".into(),
                    asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/forest.png".into(),
                    solid_color: false,
                    custom: false,
                },
            ],
            ..Default::default()
        };

        let ctx = egui::Context::default();
        let img = DecodedImage { width: 2, height: 2, rgba: vec![255; 16] };
        let mut swatches: HashMap<SwatchKey, TextureHandle> = HashMap::new();

        for meta in [
            SwatchMetaPayload { kind: "pose".into(), index: 0, key: "__default_pose".into() },
            SwatchMetaPayload {
                kind: "pose".into(),
                index: 1,
                key: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/bow_pose.anim".into(),
            },
            SwatchMetaPayload { kind: "light".into(), index: 0, key: "Studio Soft".into() },
            SwatchMetaPayload {
                kind: "background".into(),
                index: 1,
                key: "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/forest.png".into(),
            },
        ] {
            let key = SwatchKey::resolve_meta(&meta, Some(&cat)).expect("resolved canonical key");
            let tex = upload_texture(&ctx, &format!("test-{}:{}", key.kind.as_str(), key.id), &img);
            swatches.insert(key, tex);
        }

        // Exact lookups performed by style_pane.rs:
        assert!(swatches.contains_key(&SwatchKey::pose(&cat.poses[0])));
        assert!(swatches.contains_key(&SwatchKey::pose(&cat.poses[1])));
        assert!(swatches.contains_key(&SwatchKey::light(&cat.lights[0], 0)));
        assert!(swatches.contains_key(&SwatchKey::background(&cat.backgrounds[1], 1)));
    }

    /// The catalog as Orbiters Toolkit 0.5.15 sends it (`PhotoshootRemote.SendCatalog`): a pose's and a picture's asset
    /// path, a light's name; the colour background has no picture.
    fn toolkit_catalog() -> CatalogPayload {
        let pose = |name: &str, path: &str| PoseItemDto { display_name: name.into(), asset_path: path.into(), custom: false };
        let bg = |name: &str, path: &str, solid: bool| BackgroundItemDto { display_name: name.into(), asset_path: path.into(), solid_color: solid, custom: false };
        CatalogPayload {
            avatar_name: "The 1MB Ultirex".into(),
            poses: vec![
                pose("Default Pose", ""),
                pose("Bow", "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/Bow.anim"),
                pose("Hero Landing", "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/Hero Landing.anim"),
                PoseItemDto { display_name: "Wave".into(), asset_path: "Assets/My poses/Wave.anim".into(), custom: true },
            ],
            lights: ["Studio Soft", "Warm Sunset", "Neon"].iter().map(|n| LightItemDto { display_name: (*n).into() }).collect(),
            backgrounds: vec![
                bg("Color", "", true),
                bg("Forest", "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/Forest.jpg", false),
                bg("Beach", "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/Beach.jpg", false),
            ],
            ..Default::default()
        }
    }

    /// The card pictures as `PhotoshootRemote.QueueAllSwatches` names them on the wire: the default pose
    /// "__default_pose", poses and pictures by asset path, lights by name, the colour background none.
    fn toolkit_wire_swatches(cat: &CatalogPayload) -> Vec<SwatchMetaPayload> {
        let mut metas = Vec::new();
        for (i, p) in cat.poses.iter().enumerate() {
            let key = if p.asset_path.is_empty() { "__default_pose".to_string() } else { p.asset_path.clone() };
            metas.push(SwatchMetaPayload { kind: "pose".into(), index: i, key });
        }
        for (i, l) in cat.lights.iter().enumerate() {
            metas.push(SwatchMetaPayload { kind: "light".into(), index: i, key: l.display_name.clone() });
        }
        for (i, b) in cat.backgrounds.iter().enumerate().filter(|(_, b)| !b.solid_color) {
            metas.push(SwatchMetaPayload { kind: "background".into(), index: i, key: b.asset_path.clone() });
        }
        metas
    }

    fn painted_textures(shapes: &[egui::epaint::ClippedShape]) -> std::collections::HashSet<egui::TextureId> {
        fn walk(shape: &egui::Shape, out: &mut std::collections::HashSet<egui::TextureId>) {
            match shape {
                egui::Shape::Mesh(m) => {
                    out.insert(m.texture_id);
                }
                egui::Shape::Rect(r) => {
                    if let Some(b) = &r.brush {
                        out.insert(b.fill_texture_id);
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = std::collections::HashSet::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    /// Draws the style pane on `tab` and returns the textures it painted.
    fn paint_tab(ctx: &egui::Context, s: &mut PhotoshootSession, tab: style_pane::StyleTab) -> std::collections::HashSet<egui::TextureId> {
        s.style.tab = tab;
        let catalog = s.catalog.clone().unwrap_or_default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(520.0, 1400.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            style_pane::show(ui, &catalog, &mut s.state, &mut s.style, &s.swatches, &[], false);
        });
        out.textures_delta.clear();
        painted_textures(&out.shapes)
    }

    /// Owner's report 2026-12-10: the studio's pose, light and background cards stayed blank. Unity filed each picture
    /// under its asset path or name and the cards looked for "pose:0", "light:0", "bg:1". The session here takes the
    /// catalog and the pictures through the same path as from a live Unity (`absorb`), with the names the Toolkit really
    /// sends, and the real style pane must paint every card's own picture, the default pose's too; a picture Unity sends
    /// again (the avatar changed) replaces the one on its card.
    #[test]
    fn every_card_paints_the_picture_unity_sent_under_its_real_name() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let project = Project { path: std::env::temp_dir().join("orbiters-photoshoot-no-project"), ..Default::default() };
        let avatar = Avatar { name: "The 1MB Ultirex".into(), ..Default::default() };
        let mut s = PhotoshootSession::new_fixture(project, avatar, Rect::from_min_size(egui::Pos2::ZERO, vec2(64.0, 64.0)));
        let cat = toolkit_catalog();
        assert!(!absorb(&ctx, &mut s, WorkerUpdate::Catalog(cat.clone()), &mut None));

        let mut sent: HashMap<(String, usize), egui::TextureId> = HashMap::new();
        for (n, meta) in toolkit_wire_swatches(&cat).into_iter().enumerate() {
            let image = DecodedImage { width: 2, height: 2, rgba: [n as u8, 7, 9, 255].repeat(4) };
            let (kind, index) = (meta.kind.clone(), meta.index);
            let before: std::collections::HashSet<egui::TextureId> = s.swatches.values().map(|t| t.id()).collect();
            assert!(absorb(&ctx, &mut s, WorkerUpdate::Swatch { meta, image }, &mut None), "{kind} {index} taken in");
            let new: Vec<egui::TextureId> = s.swatches.values().map(|t| t.id()).filter(|id| !before.contains(id)).collect();
            assert_eq!(new.len(), 1, "{kind} {index}: one new picture");
            sent.insert((kind, index), new[0]);
        }

        for (tab, kind, cards) in [
            (style_pane::StyleTab::Pose, "pose", (0..cat.poses.len()).collect::<Vec<_>>()),
            (style_pane::StyleTab::Light, "light", (0..cat.lights.len()).collect()),
            (style_pane::StyleTab::Background, "background", vec![1, 2]),
        ] {
            paint_tab(&ctx, &mut s, tab);
            let painted = paint_tab(&ctx, &mut s, tab);
            for i in cards {
                let tex = sent[&(kind.to_string(), i)];
                assert!(painted.contains(&tex), "{kind} card {i} does not show the picture Unity sent for it");
            }
        }

        // The avatar changed: Unity draws the default pose again; its card shows the new picture, not the one before.
        let old = sent[&("pose".to_string(), 0)];
        let meta = SwatchMetaPayload { kind: "pose".into(), index: 0, key: "__default_pose".into() };
        assert!(absorb(&ctx, &mut s, WorkerUpdate::Swatch { meta, image: DecodedImage { width: 2, height: 2, rgba: vec![200; 16] } }, &mut None));
        let painted = paint_tab(&ctx, &mut s, style_pane::StyleTab::Pose);
        assert!(!painted.contains(&old), "the default pose card still shows the picture from before");
        assert_eq!(s.swatches.len(), cat.poses.len() + cat.lights.len() + 2);
    }
}

#[cfg(test)]
mod b1213_tests {
    use super::*;

    /// Batch 1213, the owner: "The refsheet mode image is horizontally stretched". Its live picture was asked at the thumbnail's
    /// 512 × 384 and shown on a 16:9 stage; every size asked now has the shape of what it shows.
    #[test]
    fn the_ref_sheet_is_asked_at_its_own_aspect() {
        for interactive in [true, false] {
            let (w, h) = render_size(true, interactive);
            assert!((w as f32 / h as f32 - 16.0 / 9.0).abs() < 1e-3, "ref sheet {w}×{h}");
            let (w, h) = render_size(false, interactive);
            assert!((w as f32 / h as f32 - 4.0 / 3.0).abs() < 1e-3, "thumbnail {w}×{h}");
        }
        assert_eq!(render_size(false, false), SETTLED_SIZE, "the thumbnail's sizes are as they were");
    }

    /// Seen in the running window (batch 1213): after Save PNG the header went back to Close, and the thumbnail's turn, which
    /// a ref sheet does not keep, was gone at the next opening. A capture marks saved only what it kept.
    #[test]
    fn a_capture_saves_the_changes_only_when_the_arrangement_was_kept() {
        let ctx = egui::Context::default();
        let capture = |kind: &str, kept: bool| WorkerUpdate::Captured {
            meta: orbiters_projects::photoshoot::CapturedMetaPayload {
                seq: 1,
                kind: kind.into(),
                width: 1,
                height: 1,
                local_path: None,
                arrangement_saved: kept,
                warning: None,
                staged: Default::default(),
            },
            png: Vec::new(),
            image: orbiters_projects::photoshoot::DecodedImage { width: 1, height: 1, rgba: vec![0; 4] },
        };
        let mut s = ready_fixture();
        s.state.rotation_degrees = -58.0;
        s.state.ref_sheet_lift = 0.4;
        absorb(&ctx, &mut s, capture("refSheet", false), &mut None);
        assert!(s.pending(), "not kept: still Discard beside Save, and Esc nudges");
        absorb(&ctx, &mut s, capture("refSheet", true), &mut None);
        assert!(s.pending(), "a ref sheet keeps the sheet only: the thumbnail's turn is still unsaved");
        assert_eq!(s.saved_state.ref_sheet_lift, 0.4, "the sheet's own settings are kept");
        s.state.rotation_degrees = 0.0;
        assert!(!s.pending(), "turned back: nothing left to save");
        s.state.rotation_degrees = -58.0;
        absorb(&ctx, &mut s, capture("thumbnail", true), &mut None);
        assert!(!s.pending(), "a thumbnail keeps all of it: Close");
    }

    fn ready_fixture() -> PhotoshootSession {
        let project = Project { name: "Sample".into(), ..Project::default() };
        let avatar = Avatar { id: "avtr_00000000-0000-4000-8000-000000000000".into(), name: "Sample".into(), ..Avatar::default() };
        let mut s = PhotoshootSession::new_fixture(project, avatar, Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, 10.0)));
        s.phase = WorkerPhase::Ready { mode: WorkerMode::Player };
        s
    }

    /// Batch 1213, the owner: "replace the close button of the modal by the discard / save / close buttons to avoid confusion".
    /// One set: Save says where the picture goes; Discard only while something is not saved, Close otherwise.
    #[test]
    fn the_studio_says_what_happens_to_the_picture() {
        let mut s = ready_fixture();
        assert!(!s.pending(), "nothing changed: Close");
        assert_eq!(s.save_kind(true), Some(SaveKind::Vrchat));
        assert_eq!(s.save_kind(false), Some(SaveKind::Project), "signed out: into the project");
        s.state.body_pose_index += 1;
        assert!(s.pending(), "a change: Discard beside Save");
        s.state.ref_sheet_open = true;
        assert_eq!(s.save_kind(true), Some(SaveKind::RefSheet));
        s.state.ref_sheet_open = false;
        s.saved_state = s.state.clone();
        assert!(!s.pending(), "saved: Close again");
        s.state.ref_sheet_lift += 0.2;
        assert!(s.pending(), "the ref sheet's views moved: Discard beside Save");
        s.saved_state = s.state.clone();
        s.state.ref_sheet_side_faces_right = !s.state.ref_sheet_side_faces_right;
        assert!(s.pending(), "the side view turned the other way");
        s.saved_state = s.state.clone();
        assert!(!s.pending());
        s.custom_image_path = Some(PathBuf::from("picked.png"));
        assert!(s.pending(), "a picture chosen from the computer is not saved yet");
        assert_eq!(s.save_kind(false), None, "signed out, a chosen picture has nowhere to go");
        let mut loading = ready_fixture();
        loading.phase = WorkerPhase::Idle;
        assert_eq!(loading.save_kind(true), None, "nothing to save before the studio shows the avatar");
        assert!(!loading.pending());
    }
}
