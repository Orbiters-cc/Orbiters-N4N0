//! The studio's saves driven through their real path (ST01, ST02, ST04, ST05, ST06, ST10, ST14): `save` sends the
//! capture to a worker with nothing behind it ([`PhotoshootWorker::loopback`]); the test answers as the studio does; the
//! window's own frame (`window`, with the panel's `vrchat_picture::poll`) takes the answer, hands the picture to a
//! recording service and follows the service's upload record. No process, no network, temp folders only.
use super::*;
use crate::backend::{Backend, Ctl};
use crate::ipc::{N4n0Command, UpdateAction};
use crate::state::Snapshot;
use orbiters_core::settings::Settings;
use orbiters_projects::photoshoot::{CapturedMetaPayload, StateUpdatedPayload};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

/// The pictures handed to the service: avatar, file, request.
#[derive(Default)]
struct Recorder {
    pictures: Mutex<Vec<(String, PathBuf, u64)>>,
}


impl Backend for Recorder {
    fn n4n0(&self, _command: N4n0Command) {}
    fn patch_settings(&self, _patch: serde_json::Value) {}
    fn vrchat_picture(&self, _scope: crate::controller::vrchat_data::Scope, id: String, path: PathBuf, request: u64) {
        self.pictures.lock().unwrap().push((id, path, request));
    }
    fn view(&self) -> Arc<Snapshot> {
        Arc::new(Snapshot::new(Settings::default()))
    }
    fn take_notices(&self) -> Vec<crate::controller::Notice> {
        Vec::new()
    }
    fn library_version(&self) -> u64 {
        0
    }
    fn attach(&self, _ctx: &egui::Context) {}
    fn start_capture(&self) {}
    fn stop_capture(&self) {}
    fn pause_capture(&self, _paused: bool) {}
    fn start_test_capture(&self) {}
    fn import_raw_capture(&self, _dir: PathBuf) {}
    fn trash_session(&self, _dir: PathBuf) {}
    fn clean_up(&self, _trim: Vec<PathBuf>, _delete: Vec<PathBuf>) {}
    fn reconstruct(&self, _dir: PathBuf) {}
    fn stop_reconstruction(&self) {}
    fn unqueue_reconstruction(&self, _dir: PathBuf) {}
    fn send_to_mixer(&self, _dir: PathBuf, _title: String) {}
    fn sign_in(&self) {}
    fn reopen_sign_in(&self) {}
    fn cancel_sign_in(&self) {}
    fn sign_out(&self) {}
    fn request_worker_log(&self) {}
    fn worker_log(&self) -> Option<Vec<String>> {
        None
    }
    fn upload_pictures(&self, _world_id: String, _world_name: String, _paths: Vec<PathBuf>) {}
    fn upload_preview(&self, _world_id: String, _world_name: String, _session: PathBuf) {}
    fn request_maps(&self) {}
    fn maps(&self) -> Option<crate::state::MapsMine> {
        None
    }
    fn frames(&self, _chunk: crate::state::FrameChunk) {}
    fn headset(&self, _in_use: bool) {}
    fn walk_boost(&self, _strength: f32) {}
    fn osc_reconnect(&self) {}
    fn updates(&self, _action: UpdateAction) {}
    fn quit(&self) {}
}


/// A folder of the test's own under the system's temporary folder, removed with it.
struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("orbiters-studio-save-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const AVATAR: &str = "avtr_00000000-0000-4000-8000-000000000000";

struct Studio {
    ctx: egui::Context,
    recorder: Arc<Recorder>,
    ctl: Ctl,
    snap: Snapshot,
    toasts: orbiters_ui::toast::Toasts,
    state: State,
    cmds: Receiver<WorkerCommand>,
    updates: Sender<WorkerUpdate>,
    dir: TempDir,
    t: f64,
    go: Option<Go>,
}

impl Studio {
    /// The studio open on a ready avatar, its catalog taken through the real path.
    fn new() -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let recorder = Arc::new(Recorder::default());
        let ctl: Ctl = recorder.clone();
        let dir = TempDir::new();
        let mut snap = Snapshot::new(Settings::default());
        snap.vrchat_login.allowed = true;
        snap.vrchat_login.user = Some(Default::default());
        let mut studio = Self { ctx, recorder, ctl, snap, toasts: Default::default(), state: State::default(), cmds: std::sync::mpsc::channel().1, updates: std::sync::mpsc::channel().0, dir, t: 0.0, go: None };
        studio.open();
        studio
    }

    /// A new studio session on the same avatar (the person clicks it again).
    fn open(&mut self) {
        let (worker, cmds, updates) = PhotoshootWorker::loopback();
        let project = Project { name: "Sample".into(), path: self.dir.path().join("Sample"), ..Project::default() };
        let avatar = Avatar { id: AVATAR.into(), name: "Sample".into(), ..Avatar::default() };
        let mut s = PhotoshootSession::new_fixture(project, avatar, Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, 10.0)));
        s.fixture = false;
        s.worker = Some(worker);
        s.uploads_dir = Some(self.dir.path().join("uploads"));
        self.state.photoshoot.session = Some(s);
        (self.cmds, self.updates) = (cmds, updates);
        self.send(WorkerUpdate::Catalog(CatalogPayload::default()));
        self.send(WorkerUpdate::Phase(WorkerPhase::Ready { mode: WorkerMode::Player }));
        self.frames(3);
        while self.cmds.try_recv().is_ok() {}
    }

    fn s(&mut self) -> &mut PhotoshootSession {
        self.state.photoshoot.session.as_mut().expect("the studio is open")
    }

    fn send(&self, u: WorkerUpdate) {
        self.updates.send(u).unwrap();
    }

    /// The window's frames, as the Projects page runs them.
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.t += 0.1;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 820.0))), time: Some(self.t), ..Default::default() };
            let (snap, ctl, state, toasts, go) = (&self.snap, &self.ctl, &mut self.state, &mut self.toasts, &mut self.go);
            let mut out = self.ctx.run_ui(input, |ui| {
                let mut cx = Cx { ctl, snap, toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                super::super::vrchat_picture::poll(&ui.ctx().clone(), &cx, state);
                window(ui, &mut cx, state);
                if cx.go.is_some() {
                    *go = cx.go;
                }
            });
            out.textures_delta.clear();
        }
    }

    /// Save pressed, as the header's button does.
    fn save(&mut self, kind: SaveKind) {
        let mut up = None;
        self.s().save(kind, &mut up);
        assert!(up.is_none() || kind == SaveKind::Vrchat);
        if let Some(send) = up {
            let cx = Cx { ctl: &self.ctl, snap: &self.snap, toasts: &mut self.toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
            super::super::vrchat_picture::upload_file(&cx, &mut self.state, send);
        }
    }

    /// The capture the window sent.
    fn asked(&self) -> CapturePayload {
        loop {
            match self.cmds.try_recv().expect("a capture was sent") {
                WorkerCommand::Capture(p) => return p,
                _ => continue,
            }
        }
    }

    /// The studio's answer to `asked`.
    fn captured(&self, asked: &CapturePayload, local: Option<&Path>, kept: bool, warning: Option<&str>) {
        let meta = CapturedMetaPayload {
            seq: asked.seq,
            kind: asked.kind.clone(),
            width: 2,
            height: 2,
            local_path: local.map(|p| p.to_string_lossy().into_owned()),
            arrangement_saved: kept,
            warning: warning.map(str::to_owned),
            staged: Default::default(),
        };
        let png = tiny_png();
        self.send(WorkerUpdate::Captured { meta, png, image: DecodedImage { width: 1, height: 1, rgba: vec![9, 9, 9, 255] } });
    }

    /// The service's upload record for request `request`: running, or ended as `outcome`.
    fn service_upload(&mut self, serial: u64, request: u64, outcome: Option<Result<(), String>>) {
        self.snap.vrchat_login.upload = Some(crate::controller::vrchat_login::PictureUpload { serial, id: AVATAR.into(), request, step: None, outcome });
    }

    fn open_now(&self) -> bool {
        self.state.photoshoot.session.as_ref().is_some_and(|s| !s.morph.is_closing())
    }

    fn banner(&mut self) -> Option<(Tone, String)> {
        self.s().banner.clone()
    }
}

use std::path::Path;

fn tiny_png() -> Vec<u8> {
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(&[9, 9, 9, 255], 1, 1, image::ExtendedColorType::Rgba8).unwrap();
    png
}
use image::ImageEncoder as _;

/// ST01: the thumbnail turned, then the ref sheet saved from the header. The sheet is kept; the turn is not, so the studio
/// stays open with Discard beside Save and says where the sheet went.
#[test]
fn saving_the_ref_sheet_keeps_the_studio_open_while_the_thumbnail_s_turn_is_unsaved() {
    let mut st = Studio::new();
    st.s().state.rotation_degrees = -58.0;
    st.s().state.ref_sheet_open = true;
    st.s().state.ref_sheet_lift = 0.4;
    st.save(SaveKind::RefSheet);
    let asked = st.asked();
    assert_eq!(asked.kind, "refSheet");
    let sheet = st.dir.path().join("sheet.png");
    st.captured(&asked, Some(&sheet), true, None);
    st.frames(30);
    assert!(st.open_now(), "the studio closed with the turn unsaved");
    assert!(st.s().pending(), "the turn is still unsaved");
    assert_eq!(st.s().saved_state.ref_sheet_lift, 0.4, "the sheet's own settings are kept");
    assert!(matches!(st.banner(), Some((Tone::Ok, _))), "{:?}", st.banner());
    // The thumbnail saved too: nothing left, the studio closes.
    st.s().state.ref_sheet_open = false;
    st.save(SaveKind::Project);
    let asked = st.asked();
    st.captured(&asked, Some(&st.dir.path().join("thumb.png")), true, None);
    st.frames(40);
    assert!(st.state.photoshoot.session.is_none(), "all saved: the studio closed");
}

/// ST06: what is marked saved is what was sent. An edit made while the picture rendered stays unsaved and keeps the
/// studio open; a turn's start (the Toolkit's StateUpdated) keeps nothing.
#[test]
fn edits_made_while_saving_stay_unsaved_and_a_turn_keeps_nothing() {
    let mut st = Studio::new();
    st.s().state.ref_sheet_lift = 0.3;
    st.s().state.body_pose_index = 2;
    st.save(SaveKind::Project);
    let asked = st.asked();
    st.s().state.ref_sheet_lift = 0.7;
    st.captured(&asked, Some(&st.dir.path().join("thumb.png")), true, None);
    st.frames(30);
    assert!(st.open_now(), "closed over an edit made while saving");
    assert_eq!(st.s().saved_state.ref_sheet_lift, 0.3, "the lift sent is kept, not the one after");
    assert_eq!(st.s().saved_state.body_pose_index, 2);
    assert!(st.s().pending());

    st.s().state.ref_sheet_lift = 0.3;
    assert!(!st.s().pending());
    st.s().state.zoom += 0.25;
    let mut turned = st.s().state.clone();
    turned.pivot = "Hips".into();
    st.send(WorkerUpdate::StateUpdated(StateUpdatedPayload { seq: 9, state: turned, placement_per_frame: None, staged: Default::default() }));
    st.frames(2);
    assert!(st.s().pending(), "a turn's start marked the zoom saved");
    assert_eq!(st.s().state.pivot, "Hips");
}

/// ST05: two saves to VRChat one after the other. The first's finished upload is still the service's record when the
/// second studio saves: the second neither closes on it nor before its own upload ended, and its refusal is said.
#[test]
fn a_previous_upload_never_closes_the_next_save() {
    let mut st = Studio::new();
    st.s().save_copy_in_project = false;
    st.save(SaveKind::Vrchat);
    let asked = st.asked();
    st.captured(&asked, None, true, None);
    st.frames(2);
    let first = st.recorder.pictures.lock().unwrap().last().cloned().expect("handed to the service");
    assert!(first.2 != 0);
    st.service_upload(1, first.2, None);
    st.frames(3);
    assert!(st.open_now(), "closed while uploading");
    st.service_upload(1, first.2, Some(Ok(())));
    st.frames(40);
    assert!(st.state.photoshoot.session.is_none(), "uploaded: the studio closed");

    // Opened again, a new picture: the first upload's success is still in the record.
    st.open();
    st.s().save_copy_in_project = false;
    st.s().state.zoom += 0.5;
    st.save(SaveKind::Vrchat);
    let asked = st.asked();
    st.captured(&asked, None, true, None);
    st.frames(30);
    assert!(st.open_now(), "the previous upload's success closed the new save");
    let second = st.recorder.pictures.lock().unwrap().last().cloned().unwrap();
    assert_ne!(second.2, first.2, "each save its own request");
    assert!(st.s().upload.is_some(), "waiting for its own upload");
    st.service_upload(2, second.2, None);
    st.frames(2);
    st.service_upload(2, second.2, Some(Err("VRChat refused the picture".into())));
    st.frames(30);
    assert!(st.open_now(), "a failed upload closed the studio");
    assert_eq!(st.banner(), Some((Tone::Danger, "VRChat refused the picture".into())));
    assert!(st.s().upload.is_none());
    // ST14: the render made for these uploads is gone once each ended. A refused one's at once; an accepted one's once the
    // card's thumbnail was read from it, on a job of its own (`vrchat_picture::poll`): waited for, not timed (batch 1214).
    assert!(!second.1.exists(), "the refused upload's render was left behind");
    let waited = std::time::Instant::now();
    while first.1.exists() && waited.elapsed() < std::time::Duration::from_secs(20) {
        st.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!first.1.exists(), "the accepted upload's render was left behind");
}

/// ST06: the copy in the project failed (the studio's files not put in place) while the upload went through: said, and
/// the studio stays open, its arrangement not marked saved.
#[test]
fn an_upload_that_went_through_does_not_close_over_a_failed_project_copy() {
    let mut st = Studio::new();
    st.s().state.zoom += 0.5;
    st.save(SaveKind::Vrchat);
    let asked = st.asked();
    st.captured(&asked, None, false, Some("Could not save the copy"));
    st.frames(2);
    let sent = st.recorder.pictures.lock().unwrap().last().cloned().unwrap();
    st.service_upload(3, sent.2, Some(Ok(())));
    st.frames(30);
    assert!(st.open_now());
    let (tone, said) = st.banner().unwrap();
    assert!(tone == Tone::Warn && said.contains("Could not save the copy"), "{said}");
    assert!(st.s().pending(), "the arrangement was not kept");
}

/// ST05: a picture the service never took (refused before it started: a notice says why) frees the studio after a grace.
#[test]
fn an_upload_the_service_never_started_frees_the_studio() {
    let mut st = Studio::new();
    st.s().custom_image_path = Some(st.dir.path().join("picked.png"));
    st.save(SaveKind::Vrchat);
    st.frames(2);
    assert!(st.s().upload.is_some() && !st.s().may_leave(), "the hand-over counts as saving");
    st.s().upload.as_mut().unwrap().since -= UPLOAD_START_GRACE + std::time::Duration::from_secs(1);
    st.frames(2);
    assert!(st.s().upload.is_none() && st.open_now());
    assert!(matches!(st.banner(), Some((Tone::Danger, _))));
    assert!(st.s().custom_image_path.is_some(), "the picked picture is still there to send again");
}

/// ST10: a capture that never answers gives the studio back, the arrangement intact; its late answer is left.
#[test]
fn a_stalled_capture_frees_the_studio_and_its_late_answer_is_left() {
    let mut st = Studio::new();
    st.s().state.zoom += 0.5;
    st.save(SaveKind::Project);
    let asked = st.asked();
    st.frames(2);
    assert!(st.s().capturing());
    st.s().capture.as_mut().unwrap().since -= CAPTURE_DEADLINE + std::time::Duration::from_secs(1);
    st.frames(2);
    assert!(!st.s().capturing() && st.open_now());
    assert!(matches!(st.banner(), Some((Tone::Danger, _))));
    assert!(st.s().pending(), "the arrangement is still the person's, unsaved");
    st.captured(&asked, Some(&st.dir.path().join("late.png")), true, None);
    st.frames(30);
    assert!(st.open_now() && st.s().pending(), "a late answer was taken as the save");
    // A capture that cannot be sent is said at once.
    let (worker, cmds, _updates) = PhotoshootWorker::loopback();
    drop(cmds);
    st.s().worker = Some(worker);
    st.save(SaveKind::Project);
    assert!(!st.s().capturing() && matches!(st.banner(), Some((Tone::Danger, _))));
}

/// ST02: Save PNG over an existing file replaces it whole, written off the window's thread; a file changed since it was
/// chosen is left as it is.
#[test]
fn save_png_replaces_the_chosen_file_whole_or_leaves_it() {
    let mut st = Studio::new();
    st.s().state.ref_sheet_open = true;
    let target = st.dir.path().join("sheet.png");
    std::fs::write(&target, b"the old sheet").unwrap();
    let seen = FileSeen::at(&target);
    st.s().save_png(target.clone(), seen);
    let asked = st.asked();
    st.captured(&asked, None, true, None);
    let start = Instant::now();
    while st.s().png_write.running() || st.s().banner.is_none() {
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        st.frames(1);
    }
    assert_eq!(std::fs::read(&target).unwrap(), tiny_png());
    assert!(matches!(st.banner(), Some((Tone::Ok, _))), "{:?}", st.banner());
    assert!(st.open_now(), "Save PNG leaves the studio open");

    // Changed after it was chosen: left.
    let seen = FileSeen::at(&target);
    st.s().save_png(target.clone(), seen);
    let asked = st.asked();
    std::fs::write(&target, b"someone else's newer file").unwrap();
    st.captured(&asked, None, true, None);
    st.s().banner = None;
    let start = Instant::now();
    while st.s().png_write.running() || st.s().banner.is_none() {
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        st.frames(1);
    }
    assert_eq!(std::fs::read(&target).unwrap(), b"someone else's newer file");
    assert!(matches!(st.banner(), Some((Tone::Danger, _))));
    let parts: Vec<_> = std::fs::read_dir(st.dir.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".part")).collect();
    assert!(parts.is_empty(), "a part was left");
}

/// ST04: one leave decision. Edits survive the renderer going away and coming back; Sign in, another avatar and the
/// window's close are refused while something is unsaved, and allowed once it is saved or discarded.
#[test]
fn edits_survive_a_lost_renderer_and_nothing_leaves_over_them() {
    let mut st = Studio::new();
    st.s().state.zoom += 0.5;
    let edited = st.s().state.clone();
    st.send(WorkerUpdate::Phase(WorkerPhase::Failed { message: "lost".into() }));
    st.frames(2);
    assert!(st.s().pending(), "a lost renderer forgot the edits");
    // Try again reaches it again: the catalog comes anew, the person's arrangement stays and is drawn again.
    st.send(WorkerUpdate::Catalog(CatalogPayload::default()));
    st.send(WorkerUpdate::Phase(WorkerPhase::Ready { mode: WorkerMode::Player }));
    st.frames(2);
    assert_eq!(st.s().state, edited);
    assert!(st.s().pending());
    assert!(std::iter::from_fn(|| st.cmds.try_recv().ok()).any(|c| matches!(c, WorkerCommand::Render(r) if r.state == edited)), "the arrangement was not drawn again");

    let ctx = st.ctx.clone();
    assert!(st.state.studio_refuses_leave(&ctx), "the window closed over unsaved edits");
    let project = st.s().project.clone();
    let other = Avatar { id: "avtr_other".into(), name: "Other".into(), ..Avatar::default() };
    st.state.photoshoot.open(&ctx, project, other, Rect::ZERO);
    assert_eq!(st.s().avatar.id, AVATAR, "another avatar replaced the studio over unsaved edits");
    assert!(st.s().nudged_at.is_some(), "Save and Discard are pointed at");

    st.s().saved_state = st.s().state.clone();
    assert!(!st.state.studio_refuses_leave(&ctx), "saved: free to go");
}

/// ST14: renders for uploads left by an earlier window are swept once they are old; nothing else in the folder is.
#[test]
fn old_renders_for_uploads_are_swept() {
    let dir = TempDir::new();
    for name in ["upload-old.png", "upload-new.png", "mine.png"] {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    let later = std::time::SystemTime::now() + STALE_UPLOAD + std::time::Duration::from_secs(60);
    let file = std::fs::OpenOptions::new().write(true).open(dir.path().join("upload-new.png")).unwrap();
    file.set_modified(later).unwrap();
    drop(file);
    sweep_stale_uploads(dir.path(), later);
    assert!(!dir.path().join("upload-old.png").exists());
    assert!(dir.path().join("upload-new.png").exists() && dir.path().join("mine.png").exists());
}
