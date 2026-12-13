//! A made-up app for tests: it says what it is told to say, does nothing, and keeps what was asked of it.

use super::*;
use std::sync::Mutex;

pub struct Fake {
    pub state: Mutex<State>,
    pub authority: Mutex<Authority>,
    /// What each game is, by the handle [`Fake::add_game`] gave.
    pub games: Mutex<Vec<(GameHandle, GameSeen)>>,
    pub captures: Mutex<Vec<OwnCapture>>,
    /// What a capture's start is refused with.
    pub no_capture: Mutex<Option<Refusal>>,
    /// What an effect that asks the person is refused with.
    pub consent: Mutex<Option<Refusal>>,
    pub environment: Mutex<EnvironmentSeen>,
    pub media: Mutex<MediaSeen>,
    pub held: Mutex<bool>,
    /// What was asked of it, in order.
    pub asked: Mutex<Vec<String>>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            authority: Mutex::new(Authority { epoch: Some(1), allowed: true, asked: true, enabled: true, ..Default::default() }),
            games: Mutex::default(),
            captures: Mutex::default(),
            no_capture: Mutex::default(),
            consent: Mutex::default(),
            environment: Mutex::default(),
            media: Mutex::default(),
            held: Mutex::default(),
            asked: Mutex::default(),
        }
    }
}

impl Fake {
    fn note(&self, what: impl Into<String>) {
        self.asked.lock().unwrap().push(what.into());
    }

    /// The next game started is this one.
    pub fn set_game(&self, game: &GameHandle, seen: GameSeen) {
        for (h, s) in self.games.lock().unwrap().iter_mut().filter(|(h, _)| h == game) {
            let _ = h;
            *s = seen.clone();
        }
    }

    fn consent(&self) -> Result<(), Refusal> {
        self.consent.lock().unwrap().clone().map_or(Ok(()), Err)
    }

    fn known(&self, game: &GameHandle) -> Result<GameSeen, Refusal> {
        self.games.lock().unwrap().iter().find(|(h, _)| h == game).map(|(_, s)| s.clone()).ok_or(Refusal::NotYours)
    }
}

impl Host for Fake {
    fn authority(&self) -> Authority {
        *self.authority.lock().unwrap()
    }
    fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
    fn end(&self) {
        self.note("end");
    }
    fn worlds(&self, _query: &WorldQuery, _page: usize) -> Result<WorldPage, Refusal> {
        Ok(WorldPage::default())
    }
    fn world_groups(&self) -> Result<Vec<(String, String)>, Refusal> {
        Ok(Vec::new())
    }
    fn create_private_instance(&self, _world: &str, _region: &str) -> Result<Made, Refusal> {
        self.note("create_private_instance");
        self.consent()?;
        Ok(Made { handle: InstanceHandle::issue(), instance: "1~private(usr_x)".into() })
    }
    fn reserve_start(&self, own: Option<&GameHandle>) -> Result<LeaseHandle, Refusal> {
        self.note(format!("reserve_start {}", own.is_some()));
        Ok(LeaseHandle::issue())
    }
    fn abandon_start(&self, _lease: &LeaseHandle) -> Result<(), Refusal> {
        self.note("abandon_start");
        Ok(())
    }
    fn start_ready(&self) -> Option<Duration> {
        None
    }
    fn start_game(&self, lease: Option<LeaseHandle>, start: &Start) -> Result<GameHandle, Refusal> {
        let to = match &start.to {
            To::Home => "home",
            To::Made(_) => "made",
            To::Own { .. } => "own",
        };
        self.note(format!("start_game {} {to} {:?}", lease.is_some(), start.seat));
        let handle = GameHandle::issue();
        self.games.lock().unwrap().push((handle.clone(), GameSeen::default()));
        Ok(handle)
    }
    fn resume_game(&self, profile: u32) -> Result<GameHandle, Refusal> {
        self.note(format!("resume_game {profile}"));
        Err(Refusal::GameGone)
    }
    fn game(&self, game: &GameHandle) -> Result<GameSeen, Refusal> {
        self.known(game)
    }
    fn close_game(&self, game: &GameHandle) -> Result<(), Refusal> {
        self.note("close_game");
        self.known(game).map(drop)
    }
    fn release_game(&self, game: &GameHandle) -> Result<(), Refusal> {
        self.note("release_game");
        self.games.lock().unwrap().retain(|(h, _)| h != game);
        Ok(())
    }
    fn start_capture(&self, game: &GameHandle, _length: Photo3dLength, _mode: PictureMode) -> Result<CaptureHandle, Refusal> {
        self.note("start_capture");
        self.known(game)?;
        match self.no_capture.lock().unwrap().clone() {
            Some(refusal) => Err(refusal),
            None => Ok(CaptureHandle::issue()),
        }
    }
    fn stop_capture(&self, _capture: &CaptureHandle) -> Result<(), Refusal> {
        self.note("stop_capture");
        Ok(())
    }
    fn capture(&self, _capture: &CaptureHandle) -> Result<CaptureSeen, Refusal> {
        Ok(CaptureSeen { state: "recording".into(), ..Default::default() })
    }
    fn captures(&self) -> Vec<OwnCapture> {
        self.captures.lock().unwrap().clone()
    }
    fn camera(&self, game: &GameHandle) -> Result<CameraSeen, Refusal> {
        self.known(game).map(|_| CameraSeen::default())
    }
    fn pause_pressed(&self) -> Standing {
        self.note("pause_pressed");
        let mut held = self.held.lock().unwrap();
        *held = !*held;
        let mut authority = self.authority.lock().unwrap();
        authority.revision += 1;
        authority.paused = *held;
        authority.standing()
    }
    fn place_camera(&self, game: &GameHandle, _pose: [f32; 6]) -> Result<(), Refusal> {
        self.note("place_camera");
        self.consent()?;
        self.known(game).map(drop)
    }
    fn environment(&self) -> EnvironmentSeen {
        *self.environment.lock().unwrap()
    }
    fn set_environment(&self, development: bool) -> Result<(), Refusal> {
        self.note(format!("set_environment {development}"));
        self.consent()
    }
    fn publish(&self, _capture: &CaptureHandle, public: bool) -> Result<(), Refusal> {
        self.note(format!("publish {public}"));
        self.consent()
    }
    fn published(&self, _capture: &CaptureHandle) -> Result<PublishSeen, Refusal> {
        Ok(PublishSeen::None)
    }
    fn free_capture(&self, _capture: &CaptureHandle, everything: bool) -> Result<u64, Refusal> {
        self.note(format!("free_capture {everything}"));
        self.consent().map(|()| 7)
    }
    fn capture_size(&self, _capture: &CaptureHandle) -> Result<u64, Refusal> {
        Ok(9)
    }
    fn space(&self) -> Vec<DiskSeen> {
        Vec::new()
    }
    fn labels(&self, _world: &str, refresh: bool) -> Result<LabelsSeen, Refusal> {
        self.note(format!("labels {refresh}"));
        Ok(LabelsSeen { labels: vec![("good".into(), 3, true)], ..Default::default() })
    }
    fn label(&self, _world: &str, label: &str, on: bool, _reason: Option<String>) -> Result<(), Refusal> {
        self.note(format!("label {label} {on}"));
        self.consent()
    }
    fn world_media(&self, _world: &str) -> Result<MediaSeen, Refusal> {
        Ok(self.media.lock().unwrap().clone())
    }
    fn share_media(&self, media: &[MediaHandle]) -> Result<(), Refusal> {
        self.note(format!("share_media {}", media.len()));
        self.consent()
    }
    fn projects_changed(&self) {
        self.note("projects_changed");
    }
}
