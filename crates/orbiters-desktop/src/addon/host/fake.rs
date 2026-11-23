//! A made-up app for tests: it says what it is told to say, does nothing, and keeps what was asked of it.

use super::*;
use std::sync::Mutex;

pub struct Fake {
    pub state: Mutex<State>,
    pub authority: Mutex<Authority>,
    /// What the server answers; `None`: out of reach.
    pub grant: Mutex<Option<bool>>,
    /// What was asked of it, in order.
    pub asked: Mutex<Vec<String>>,
    pub recordings: Mutex<u64>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            authority: Mutex::new(Authority { generation: Some(1), allowed: true, enabled: true }),
            grant: Mutex::new(Some(true)),
            asked: Mutex::default(),
            recordings: Mutex::default(),
        }
    }
}

impl Fake {
    fn note(&self, what: impl Into<String>) {
        self.asked.lock().unwrap().push(what.into());
    }
}

impl Host for Fake {
    fn authority(&self) -> Authority {
        *self.authority.lock().unwrap()
    }
    fn confirm_grant(&self) -> anyhow::Result<bool> {
        self.note("confirm_grant");
        let answer = self.grant.lock().unwrap().ok_or_else(|| anyhow::anyhow!("out of reach"));
        if let Ok(yes) = answer {
            self.authority.lock().unwrap().allowed = yes;
        }
        answer
    }
    fn turn_off(&self) {
        self.note("turn_off");
        self.authority.lock().unwrap().enabled = false;
    }
    fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
    fn worlds(&self, _query: &WorldQuery, _page: usize) -> Result<WorldPage, Refusal> {
        Ok(WorldPage::default())
    }
    fn world_groups(&self) -> Result<Vec<(String, String)>, Refusal> {
        Ok(Vec::new())
    }
    fn create_private_instance(&self, _world: &str, _region: &str) -> Result<String, Refusal> {
        self.note("create_private_instance");
        Err(Refusal::Vrchat(VrchatRefusal::SignedOut))
    }
    fn reserve_start(&self, ask: StartAsk) -> Result<StartLease, Refusal> {
        self.note(format!("reserve_start {ask:?}"));
        Ok(StartLease { kind: LeaseKind::Beside })
    }
    fn abandon_start(&self, _lease: StartLease) {
        self.note("abandon_start");
    }
    fn commit_start(&self, _lease: Option<StartLease>, _to: &Destination) -> Result<u64, Refusal> {
        Err(Refusal::NotHere)
    }
    fn start_ready(&self) -> Option<Duration> {
        None
    }
    fn launch(&self, _id: u64) -> Option<LaunchSeen> {
        None
    }
    fn close_launch(&self, _id: u64) -> Result<(), Refusal> {
        Err(Refusal::GameGone)
    }
    fn running_games(&self) -> Vec<u32> {
        Vec::new()
    }
    fn report_game(&self, game: OwnedGame) {
        let mut state = self.state.lock().unwrap();
        state.owned.retain(|g| g.session != game.session);
        state.owned.push(game);
    }
    fn relinquish_game(&self, session: &str) {
        self.state.lock().unwrap().owned.retain(|g| g.session != session);
    }
    fn rename_game(&self, from: &str, to: &str) {
        for game in self.state.lock().unwrap().owned.iter_mut().filter(|g| g.session == from) {
            game.session = to.to_string();
        }
    }
    fn expect_game(&self, _starting: bool) {}
    fn set_main_game(&self, pid: Option<u32>) {
        self.state.lock().unwrap().main = pid;
    }
    fn start_capture(&self, _length: Photo3dLength, _mode: PictureMode) -> Result<u64, Refusal> {
        self.note("start_capture");
        let mut recordings = self.recordings.lock().unwrap();
        *recordings += 1;
        Ok(*recordings)
    }
    fn stop_capture(&self, recording: u64) {
        self.note(format!("stop_capture {recording}"));
    }
    fn lend_camera(&self, ask: LoanAsk) -> Result<(), Refusal> {
        self.note(format!("lend_camera {}", ask.session));
        Err(Refusal::PersonsVrchat)
    }
    fn return_camera(&self, session: &str) {
        self.note(format!("return_camera {session}"));
    }
    fn hold_reconstructions(&self, hold: bool) {
        self.note(format!("hold_reconstructions {hold}"));
    }
    fn camera_open(&self) -> Option<bool> {
        None
    }
    fn capture_kit(&self) -> Option<bool> {
        None
    }
    fn camera_pose(&self) -> Option<[f32; 6]> {
        None
    }
    fn camera_placed(&self, _pose: [f32; 6]) {
        self.note("camera_placed");
    }
    fn reconstruction_failed(&self, _capture: &CaptureId) -> Option<String> {
        None
    }
    fn environment(&self) -> EnvironmentSeen {
        EnvironmentSeen { development: true, server: "http://127.0.0.1:4100/".into(), website: String::new(), account: None, other_signed_in: false, labels_pending: 0 }
    }
    fn set_environment(&self, _development: bool) -> Result<(), Refusal> {
        self.note("set_environment");
        Err(Refusal::NotAuthorised)
    }
    fn publish(&self, capture: &CaptureId, _world_id: &str, _world_name: &str, _public: bool) -> Result<(), Refusal> {
        self.note(format!("publish {}", capture.name()));
        Err(Refusal::NotOwned)
    }
    fn published(&self, _capture: &CaptureId) -> PublishSeen {
        PublishSeen::None
    }
    fn free_capture(&self, capture: &CaptureId, _everything: bool) -> Result<u64, Refusal> {
        self.note(format!("free_capture {}", capture.name()));
        Err(Refusal::NotOwned)
    }
    fn capture_size(&self, _capture: &CaptureId) -> u64 {
        0
    }
    fn disks(&self) -> Vec<DiskSeen> {
        Vec::new()
    }
    fn feedback_account(&self) -> Option<FeedbackAccount> {
        None
    }
    fn feedback_show(&self, _world: &str) {}
    fn feedback(&self, _world: &str) -> WorldFeedback {
        WorldFeedback::default()
    }
    fn label(&self, _world: &str, label: &str, _on: bool, _reason: Option<String>) -> Result<(), Refusal> {
        self.note(format!("label {label}"));
        Ok(())
    }
    fn share_pictures(&self, _world_id: String, _world_name: String, _pictures: Vec<PathBuf>) -> Result<(), Refusal> {
        Err(Refusal::NotOfThisWorld)
    }
    fn share_preview(&self, _world_id: String, _world_name: String, _capture: PathBuf) -> Result<(), Refusal> {
        Err(Refusal::NotOfThisWorld)
    }
    fn uploads(&self, _world_id: &str) -> serde_json::Value {
        serde_json::Value::Null
    }
    fn world_here(&self, _world_id: &str) -> serde_json::Value {
        serde_json::Value::Null
    }
    fn projects_changed(&self) {
        self.note("projects_changed");
    }
    fn receipt(&self, _capture: &CaptureId) -> Option<bool> {
        None
    }
}
