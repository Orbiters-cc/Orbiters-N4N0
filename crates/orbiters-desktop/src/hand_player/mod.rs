//! The hand player: a YouTube video played by N4N0 itself (request rows 8-13 of batch 1214).
//!
//! - [`tools`]: yt-dlp and Deno, fetched pinned the first time.
//! - [`resolve`]: a video id to a stream address, as VRChat's world players find theirs.
//! - [`Session`]: one video playing: resolved on a worker, played by `orbiters_video::stream` (Media Foundation), opened
//!   again at the same place when its address stops working.
//! - [`view`]: the window's player (the picture and its controls).
//! - [`quad5`]: finding hand player screens (their N4N0-Quad5 card) in a picture.

#[cfg(windows)]
pub mod bench;
pub mod light;
#[cfg(target_os = "macos")]
pub mod mac_pipe;
#[cfg(target_os = "macos")]
pub use mac_pipe as picture_pipe;
#[cfg(any(windows, target_os = "macos"))]
mod picture;
pub mod place;
pub mod quad5;
pub mod quality;
pub mod resolve;
pub mod said;
pub mod screen_pose;
pub mod screen_watch;
#[cfg(any(windows, test))]
mod window_crop;
pub mod still;
pub mod test_page;
pub mod tools;
pub mod view;
#[cfg(windows)]
pub mod win_pipe;
#[cfg(windows)]
pub use win_pipe as picture_pipe;

use orbiters_core::locks::*;
use orbiters_i18n::tr;
use orbiters_video::stream::{StreamCommand, StreamError, StreamFrame, StreamOptions, StreamPlayer, StreamState};
use quality::Quality;
use resolve::{Answer, ResolveError, Resolved};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Whether this computer plays the hand player's videos.
pub const SUPPORTED: bool = orbiters_video::stream::SUPPORTED;

/// Keep the Mac game surface, avatar broadcast and room lighting together
/// until their alignment and visibility have been checked in the game.
pub const MAC_TRACKED_PICTURE: bool = false;

/// The VRChat over whose window the desktop's panels lay the video, on the avatar's own screen (batch 1292). Kept behind
/// `player_on_desktop`, which no page offers, until it has been seen in VRChat.
#[cfg(windows)]
pub fn desktop_game(snap: &crate::state::Snapshot) -> Option<u32> {
    let n4n0 = &snap.n4n0;
    let wanted = snap.settings.n4n0.player_on_desktop && n4n0.desktop_mode && n4n0.player && snap.settings.osc.remote.typed.is_none();
    snap.vrchat.pid.filter(|_| wanted && snap.vrchat.running && !snap.steamvr.running)
}

/// The tallest picture asked of YouTube: the hand player's screen is a fraction of the view (a 0.6 m screen at 2 m is
/// about 220 px wide in a headset), and every picture is read back once.
pub const MAX_HEIGHT: u32 = 720;
pub const VIEWER_HEIGHT: u32 = 360;
pub const VIEWER_FPS: u32 = 24;

/// Its card in Settings (N4N0), and the switch for the videos of the people around (batch 1214, D9).
pub const SETTINGS_TITLE: &str = orbiters_i18n::mark("Hand player");
pub const SETTINGS_SUB: &str = orbiters_i18n::mark("Videos on your avatar's screen, and on those of people near you");
pub const WATCH_AROUND: &str = orbiters_i18n::mark("Watch with people around");
pub const WATCH_AROUND_WHY: &str = orbiters_i18n::mark("When someone near you plays a video on their N4N0 hand player, it plays for you too, over their screen and in time with theirs, at half volume within 4 m. In VR only.");
pub const WATCH_AROUND_WORDS: &str = orbiters_i18n::mark("video YouTube watch together sync nearby");

#[cfg(target_os = "macos")]
pub const LINK_HINT: &str = orbiters_i18n::mark("Paste a YouTube link");

/// The window's page asked by the menus around VRChat to play a video: `hand-player:<video id>\t<title>`.
pub const PAGE_PREFIX: &str = "hand-player:";

/// The page that asks the window to play `video_id`.
pub fn page_asking(video_id: &str, title: &str) -> String {
    format!("{PAGE_PREFIX}{video_id}\t{}", title.replace(['\t', '\n', '\r'], " ")) // i18n: not shown (a page's key)
}

/// Whether "Play on hand player" can be pressed, from what N4N0 knows of the avatar worn: greyed where the avatar is known
/// to have no hand player to play on, without N4N0 at all or with an N4N0 from before the hand player (`N4N0/Player/Open`
/// not among its parameters); a press then opens Unity projects, where Add N4N0 adds or updates it. While VRChat has not said
/// which avatar is worn, or without VRChat, it plays (in a panel of ours).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayerWhy {
    #[default]
    Can,
    /// It plays in Orbiters' window: VRChat does not run.
    Window,
    /// It plays in Orbiters' window: VRChat runs in desktop mode, where nothing lays a video over the avatar's screen (batch 1292).
    Desktop,
    /// It plays in Orbiters' window: in VR, but SteamVR does not run, beside which Orbiters lays it there.
    NoSteamVr,
    /// OSC is off, so nothing says which avatar is worn.
    OscOff(crate::osc_off::OscOff),
    /// VRChat has not said yet which avatar is worn.
    NoAvatarYet,
    /// The avatar worn has no N4N0.
    NoN4n0,
    /// The avatar worn has N4N0, from before the hand player.
    NoPlayer,
}

/// Why Play is greyed on an avatar without N4N0 or without the hand player.
pub const NEEDS_PLAYER: &str = orbiters_i18n::mark("Your avatar's N4N0 has no hand player yet. Update it from Unity projects.");
pub const NEEDS_N4N0_HINT: &str = orbiters_i18n::mark("Your current avatar does not have N4N0 installed. Add N4N0 from Unity projects.");

impl PlayerWhy {
    pub fn of_snapshot(snap: &crate::state::Snapshot) -> Self {
        // Obelisk launches the game in the engine's window. There is no
        // Windows process inventory on the Mac.
        #[cfg(target_os = "macos")]
        let running = snap.launcher.desktop_game.is_some();
        #[cfg(not(target_os = "macos"))]
        let running = snap.vrchat.running;
        match (Self::of_status(running, &snap.n4n0), crate::osc_off::osc_off_of(snap)) {
            (PlayerWhy::NoAvatarYet, Some(off)) => PlayerWhy::OscOff(off),
            (PlayerWhy::Can, _) if !snap.steamvr.running => PlayerWhy::NoSteamVr,
            (why, _) => why,
        }
    }

    pub fn of_status(vrchat_running: bool, n4n0: &orbiters_n4n0::status::N4n0Status) -> Self {
        if !vrchat_running {
            PlayerWhy::Window
        } else if n4n0.avatar_id.is_none() || !n4n0.avatar_read {
            PlayerWhy::NoAvatarYet
        } else if n4n0.prop_sync.is_none() {
            PlayerWhy::NoN4n0
        } else if !n4n0.player {
            PlayerWhy::NoPlayer
        } else if n4n0.desktop_mode {
            PlayerWhy::Desktop
        } else {
            PlayerWhy::Can
        }
    }

    pub fn greyed(self) -> bool {
        matches!(self, PlayerWhy::OscOff(_) | PlayerWhy::NoAvatarYet | PlayerWhy::NoN4n0 | PlayerWhy::NoPlayer)
    }

    /// The button's short name: what it does, or why it is greyed.
    pub fn name(self) -> &'static str {
        match self {
            PlayerWhy::Can | PlayerWhy::Window | PlayerWhy::Desktop | PlayerWhy::NoSteamVr => tr("Play on hand player"),
            PlayerWhy::OscOff(_) => tr(place::NEEDS_OSC),
            PlayerWhy::NoAvatarYet => tr("Hand player: waiting for your avatar"),
            PlayerWhy::NoN4n0 => tr("Hand player: needs N4N0 on your avatar"),
            PlayerWhy::NoPlayer => tr("Hand player: update N4N0 on your avatar"),
        }
    }

    /// What the button does, or why it is greyed.
    pub fn says(self) -> &'static str {
        match self {
            _ if cfg!(target_os = "macos") && !self.greyed() => tr("Play in the Orbiters window"),
            PlayerWhy::Can => tr(place::PLAYS_IN_VR),
            PlayerWhy::Window => tr(place::PLAYS_IN_WINDOW),
            PlayerWhy::Desktop => tr(place::PLAYS_ON_DESKTOP),
            PlayerWhy::NoSteamVr => tr(place::PLAYS_WITHOUT_STEAMVR),
            PlayerWhy::OscOff(crate::osc_off::OscOff::Orbiters) => tr(place::NEEDS_ORBITERS_OSC),
            PlayerWhy::OscOff(_) => tr(place::NEEDS_VRCHAT_OSC),
            PlayerWhy::NoAvatarYet => tr("Waiting for VRChat to say which avatar you wear."),
            PlayerWhy::NoN4n0 => tr(NEEDS_N4N0_HINT),
            PlayerWhy::NoPlayer => tr(NEEDS_PLAYER),
        }
    }
}

/// Where a session stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Fetching the programs (the first time only): bytes read of all.
    Readying { read: u64, total: u64 },
    /// Asking YouTube for the stream.
    Finding,
    /// The stream is opening or playing: read [`Session::state`].
    Playing,
    /// It cannot play.
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Video(ResolveError),
    Stream(StreamError),
}

/// One video on the hand player.
pub struct Session {
    pub video_id: String,
    pub title: String,
    pub(crate) opened: Instant,
    viewing: Viewing,
    viewer: bool,
    /// What the search said, when it answers (taken by `poll`).
    resolved: Arc<Mutex<Option<Result<Answer, ResolveError>>>>,
    /// Everything the search found (the picker's sizes).
    answer: Option<Answer>,
    /// The engine made at the press, waiting for the address.
    prepared: Option<StreamPlayer>,
    stream: Option<StreamPlayer>,
    found: Option<Resolved>,
    /// The size this person chose for what they see (theirs alone, kept on this computer).
    quality: Quality,
    /// Another size opening beside the one playing, shown in its place once its picture is there.
    switching: Option<Switch>,
    /// Whether the pictures are looked at (`set_shown`).
    shown: bool,
    /// The video's still picture, shown until its first moving one.
    still: still::Fetch,
    #[cfg(any(windows, target_os = "macos"))]
    publisher: Option<picture_pipe::Publisher>,
    /// This playing of the video, for the panels: played again, it is another.
    #[cfg(any(windows, target_os = "macos"))]
    pub window_session: u64,
    failure: Option<Failure>,
    volume: f32,
    muted: bool,
    /// Where to be when the stream opens (a start, or the place an expired address left).
    start_at: f64,
    /// Paused by the person (kept across a reopen).
    paused: bool,
    /// Times the stream was opened again after it stopped.
    reopened: u8,
    last_position: f64,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

/// A size opening beside the stream that plays: paused where the playing one will be `at`, it takes over when that one
/// reaches it (or at once, paused or live), so the picture never goes black and the video never starts again.
struct Switch {
    player: StreamPlayer,
    found: Resolved,
    at: f64,
    asked: Instant,
}

/// How far ahead a new size opens (its opening takes about 0.6 s; YouTube's HLS segments are a few seconds).
const SWITCH_LEAD_S: f64 = 1.5;

/// A stream can be reopened or reset to frame zero by a seek.
/// A viewing lasts for the whole session across those decoder changes.
#[derive(Clone, Default)]
pub(crate) struct Viewing {
    token: Option<String>,
    accepted: bool,
    retry_at: Option<Instant>,
    failures: u8,
}

impl Viewing {
    pub(crate) fn report(&mut self, visible: bool, send: impl FnOnce(&str) -> bool) {
        self.report_at(Instant::now(), visible, send);
    }

    pub(crate) fn report_at(&mut self, now: Instant, visible: bool, send: impl FnOnce(&str) -> bool) {
        if self.accepted || (!visible && self.token.is_none()) || self.retry_at.is_some_and(|at| now < at) { return; }
        let token = self.token.get_or_insert_with(|| uuid::Uuid::new_v4().to_string());
        self.accepted = send(token);
        if !self.accepted {
            // Keep the same view through a failed write and decoder resets. Retry
            // after 250 ms, doubling up to four seconds, independent of frame rate.
            self.retry_at = Some(now + std::time::Duration::from_millis(250 << self.failures));
            self.failures = (self.failures + 1).min(4);
        }
    }
}

#[test]
fn history_counts_one_view_across_seeks_and_decoder_reopens() {
    let mut viewing = Viewing::default();
    let mut sent = Vec::new();
    for frames in [0, 2, 30, 200, 0, 1, 200, 0, 1] {
        viewing.report(frames > 0, |token| { sent.push(token.to_owned()); true });
        assert_eq!(sent.len(), usize::from(frames != 0 || viewing.accepted));
    }
    Viewing::default().report(true, |token| { sent.push(token.to_owned()); true });
    assert_eq!(sent.len(), 2);
    assert_ne!(sent[0], sent[1]);
}

#[test]
fn continuous_history_failure_backs_off_until_reconnected() {
    for hz in [72, 90, 120] {
        let start = Instant::now();
        let mut v = Viewing::default();
        let mut attempts = Vec::new();
        for frame in 0..20 * hz {
            let at = start + std::time::Duration::from_secs_f64(frame as f64 / hz as f64);
            v.report_at(at, frame == 0, |token| {
                attempts.push((frame, token.to_owned()));
                frame >= hz * 10
            });
        }
        assert!(v.accepted);
        assert_eq!(attempts.len(), 7, "six failures in ten seconds and one success");
        assert!(attempts.windows(2).all(|a| a[0].1 == a[1].1 && a[1].0 - a[0].0 >= hz / 4));
    }
}

impl Session {
    /// Starts finding `video_id`'s stream; it plays as soon as it is found, at `start_at` seconds.
    pub fn start(video_id: &str, title: &str, start_at: f64, volume: f32, repaint: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::begin(video_id, title, start_at, volume, repaint, false)
    }

    pub fn watch(video_id: &str, title: &str, start_at: f64, volume: f32) -> Self {
        Self::begin(video_id, title, start_at, volume, Arc::new(|| {}), true)
    }

    fn begin(video_id: &str, title: &str, start_at: f64, volume: f32, repaint: Arc<dyn Fn() + Send + Sync>, viewer: bool) -> Self {
        let mut session = Self::empty(video_id, title, start_at, volume, repaint, viewer);
        session.still = still::Fetch::start(video_id, session.repaint.clone());
        session.find(false);
        session
    }

    /// A player that asks nobody for its video: the screenshots' (batch 1292).
    pub fn still_looking(video_id: &str, title: &str) -> Self {
        Self::empty(video_id, title, 0.0, 0.5, Arc::new(|| {}), false)
    }

    fn empty(video_id: &str, title: &str, start_at: f64, volume: f32, repaint: Arc<dyn Fn() + Send + Sync>, viewer: bool) -> Self {
        Self {
            viewer,
            video_id: video_id.to_string(),
            title: title.to_string(),
            opened: Instant::now(),
            viewing: Viewing::default(),
            resolved: Arc::new(Mutex::new(None)),
            answer: None,
            prepared: None,
            stream: None,
            found: None,
            quality: quality::load(),
            switching: None,
            shown: true,
            still: Default::default(),
            #[cfg(any(windows, target_os = "macos"))]
            publisher: None,
            #[cfg(any(windows, target_os = "macos"))]
            window_session: uuid::Uuid::new_v4().as_u64_pair().0,
            failure: None,
            volume: volume.clamp(0.0, 1.0),
            muted: false,
            start_at: start_at.max(0.0),
            paused: false,
            reopened: 0,
            last_position: start_at.max(0.0),
            repaint,
        }
    }

    /// Gives the pictures to the desktop's panels, which lay them over the avatar's screen in the window of the VRChat `launcher` (none: to nobody).
    #[cfg(any(windows, target_os = "macos"))]
    pub fn to_panel(&mut self, launcher: Option<u32>) {
        let Some(pid) = launcher.filter(|_| self.failure.is_none() && !self.state().ended) else {
            self.publisher = None;
            return;
        };
        if self.publisher.as_ref().is_none_or(|p| p.game != pid) {
            self.publisher = picture_pipe::Publisher::new(pid, &self.video_id, self.window_session).ok();
        }
        if let Some(p) = &self.publisher {
            p.put(self.stream.as_ref().map(StreamPlayer::frame_source), self.still.clone());
        }
    }

    /// The panel lab starts with its own local listing. No request or retry
    /// leaves the lab, even if the decoder rejects the fixture.
    #[cfg(target_os = "macos")]
    pub fn lab(answer: Answer) -> Self {
        let mut session = Self::empty(&answer.video_id, &answer.title, 0., 0., Arc::new(|| {}), false);
        session.reopened = 2;
        session.quality = Quality::Auto;
        *session.resolved.locked() = Some(Ok(answer));
        session
    }

    /// Account for an actual picture once, even if seeking or refreshing the stream resets its frame count.
    pub fn report_viewing(&mut self, ctl: &crate::backend::Ctl, visible: bool) {
        if self.viewing.accepted { return; }
        let picture = visible && self.state().frames > 0;
        self.viewing.report(picture, |token| ctl.video_viewed(token.to_owned(), self.video_id.clone(), self.title.clone()));
    }

    /// Retry this play in place. Keep its History token and the person's controls.
    fn retry(&mut self) {
        if self.failure.take().is_none() {
            return;
        }
        self.stream = None;
        self.switching = None;
        self.reopened = 0;
        self.opened = Instant::now();
        self.start_at = self.last_position;
        self.find(true);
    }

    fn find(&mut self, fresh: bool) {
        *self.resolved.locked() = None;
        // The engine is made while the address is found (about 0.1 to 0.2 s that no longer follow the search).
        if self.prepared.is_none() && SUPPORTED && resolve::is_video_id(&self.video_id) {
            self.prepared = StreamPlayer::prepare(self.repaint.clone()).ok();
        }
        let (slot, repaint, id) = (self.resolved.clone(), self.repaint.clone(), self.video_id.clone());
        let _ = std::thread::Builder::new().name("hand-player-find".into()).spawn(move || {
            let result = resolve::answer(&id, fresh);
            *slot.locked() = Some(result);
            repaint();
        });
    }

    /// The tallest picture asked for, and whether a viewer's limits apply: Auto is today's choice (720 for one's own
    /// video in every mode, 360 at 24 pictures a second for someone near's); a size chosen is that size.
    fn limit(&self) -> (u32, bool) {
        match self.quality {
            Quality::Auto if self.viewer => (VIEWER_HEIGHT, true),
            Quality::Auto => (MAX_HEIGHT, false),
            Quality::Lines(lines) => (lines, false),
        }
    }

    /// The stream to play from `answer` at the chosen size (Auto's when that size is not offered).
    fn pick(&self, answer: &Answer) -> Option<Resolved> {
        let (lines, viewer) = self.limit();
        answer.pick(lines, viewer).or_else(|| answer.pick(if self.viewer { VIEWER_HEIGHT } else { MAX_HEIGHT }, self.viewer))
    }

    /// Advances the session: call it every frame the player shows (cheap).
    pub fn poll(&mut self) {
        if self.failure.is_some() {
            return;
        }
        if self.stream.is_none() {
            let answer = self.resolved.locked().take();
            match answer {
                Some(Ok(answer)) => match self.pick(&answer) {
                    Some(found) => {
                        self.answer = Some(answer);
                        self.open(found);
                    }
                    None => self.failure = Some(Failure::Video(ResolveError::Other("no format".into()))), // i18n: not shown (diagnostics)
                },
                Some(Err(e)) => self.failure = Some(Failure::Video(e)),
                None => {}
            }
            return;
        }
        self.switch_turn();
        let state = self.stream.as_ref().map(StreamPlayer::state).unwrap_or_default();
        if state.ready && !state.seeking {
            self.last_position = state.position_s;
        }
        if let Some(e) = state.error {
            // An address that stopped working (YouTube's last about 6 hours, a network that dropped): find it again and
            // carry on where it was, twice at most. An address YouTube refuses before the first picture (403) reaches Media
            // Foundation as an unsupported source: asked for again once, the format is blamed only if it fails again.
            let refused = e == StreamError::Unsupported && state.frames == 0 && self.reopened == 0;
            if (e == StreamError::Network || refused) && self.reopened < 2 {
                self.reopened += 1;
                self.stream = None;
                self.switching = None;
                self.start_at = self.last_position;
                log_info!("[hand player] {}: the stream stopped, opened again at {:.1} s", self.video_id, self.start_at); // i18n: not shown (log)
                self.find(true);
            } else {
                self.failure = Some(Failure::Stream(e));
            }
        }
    }

    fn options(&self, found: &Resolved, autoplay: bool, start_at: f64) -> StreamOptions {
        let (height, viewer) = self.limit();
        StreamOptions {
            max_fps: if viewer { VIEWER_FPS } else { 0 },
            autoplay,
            start_at_s: if found.live { 0.0 } else { start_at },
            volume: self.volume,
            muted: self.muted,
            max_width: height * 16 / 9,
            max_height: height,
            audio_endpoint: None,
            announced_size: (found.width > 0 && found.height > 0).then_some((found.width, found.height)),
            fps_hint: found.fps,
        }
    }

    fn open(&mut self, found: Resolved) {
        let options = self.options(&found, !self.paused, self.start_at);
        if self.title.is_empty() {
            self.title = found.title.clone();
        }
        log_info!(
            "[hand player] {}: playing format {} {}x{} {} fps{}, found {} ms after the press", // i18n: not shown (log)
            self.video_id,
            found.format_id,
            found.width,
            found.height,
            found.fps,
            if found.live { " live" } else { "" },
            self.opened.elapsed().as_millis());
        let prepared = match self.prepared.take() {
            Some(player) => Ok(player),
            None => StreamPlayer::prepare(self.repaint.clone()),
        };
        match prepared {
            Ok(stream) => {
                stream.start(found.url.clone(), options);
                if !self.shown {
                    stream.send(StreamCommand::Shown(false));
                }
                self.stream = Some(stream);
            }
            Err(e) => self.failure = Some(Failure::Stream(StreamError::Engine(e.to_string()))),
        }
        self.found = Some(found);
    }

    /// The sizes this video offers, tallest first (empty until it is found).
    pub fn qualities(&self) -> Vec<u32> {
        self.answer.as_ref().map(Answer::heights).unwrap_or_default()
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// The size playing now (lines), once known.
    pub fn playing_lines(&self) -> Option<u32> {
        let state = self.stream.as_ref().map(StreamPlayer::state).filter(|s| s.frames > 0 && s.native_height > 0);
        state.map(|s| s.native_height).or_else(|| self.found.as_ref().map(|f| f.height).filter(|h| *h > 0))
    }

    /// The video's still picture (its thumbnail), once fetched: shown from the press until the first moving picture.
    pub fn still(&self) -> Option<Arc<still::Still>> {
        self.still.ready()
    }

    /// Whether another size is opening (the picker shows it).
    pub fn switching(&self) -> bool {
        self.switching.is_some()
    }

    /// This person's choice of size: kept for their next videos, and played now without starting again (the picture
    /// stays until the new size's is there). Changes nothing for anyone else.
    pub fn set_quality(&mut self, quality: Quality) {
        if quality == self.quality {
            return;
        }
        self.quality = quality;
        quality::save(quality);
        let Some(next) = self.answer.as_ref().and_then(|a| self.pick(a)) else { return };
        if self.found.as_ref().is_some_and(|f| f.format_id == next.format_id) {
            // Back to what plays: the size opening is not needed.
            self.switching = None;
            return;
        }
        if self.stream.is_none() || self.failure.is_some() {
            return;
        }
        let state = self.state();
        let lead = if self.paused || next.live || !state.playing { 0.0 } else { SWITCH_LEAD_S };
        let at = if state.ready { state.position_s } else { self.last_position } + lead;
        let options = self.options(&next, false, at);
        log_info!("[hand player] {}: size {} asked, opening format {} beside the one playing", self.video_id, quality.word(), next.format_id); // i18n: not shown (log)
        match StreamPlayer::open(next.url.clone(), options, self.repaint.clone()) {
            Ok(player) => {
                if !self.shown {
                    player.send(StreamCommand::Shown(false));
                }
                self.switching = Some(Switch { player, found: next, at, asked: Instant::now() });
            }
            Err(e) => log_warn!("[hand player] the size could not open: {e}", e = e), // i18n: not shown (log)
        }
    }

    /// The new size takes over once its picture is there and the playing one has reached it.
    fn switch_turn(&mut self) {
        let Some(switch) = self.switching.as_mut() else { return };
        let next = switch.player.state();
        if next.error.is_some() || switch.asked.elapsed() > std::time::Duration::from_secs(20) {
            log_warn!("[hand player] the size asked did not open: {:?}", next.error); // i18n: not shown (log)
            self.switching = None;
            return;
        }
        if next.frames == 0 || next.seeking || !next.ready {
            return;
        }
        let now = self.stream.as_ref().map(StreamPlayer::state).unwrap_or_default();
        let live = switch.found.live;
        if !(self.paused || live || !now.playing) {
            if now.position_s + 0.04 < switch.at {
                return;
            }
            if now.position_s > switch.at + 0.35 {
                // The playing one went past while the new one opened: it waits a little further on.
                switch.at = now.position_s + SWITCH_LEAD_S;
                switch.player.send(StreamCommand::Seek { to_s: switch.at, exact: true });
                return;
            }
        }
        let Some(switch) = self.switching.take() else { return };
        if !self.paused {
            switch.player.send(StreamCommand::Play);
        }
        log_info!("[hand player] {}: now format {} ({} ms after it was asked)", self.video_id, switch.found.format_id, switch.asked.elapsed().as_millis()); // i18n: not shown (log)
        self.stream = Some(switch.player);
        self.found = Some(switch.found);
    }

    /// Whether the pictures are looked at: under a menu none is drawn, copied or read (the sound and the clock go on).
    pub fn set_shown(&mut self, shown: bool) {
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        for player in self.stream.iter().chain(self.switching.as_ref().map(|s| &s.player)) {
            player.send(StreamCommand::Shown(shown));
        }
    }

    pub fn phase(&self) -> Phase {
        if let Some(f) = &self.failure {
            return Phase::Failed(f.clone());
        }
        if self.stream.is_some() {
            return Phase::Playing;
        }
        match tools::readying() {
            // Its download, then yt-dlp's first start (`tools::warm_up`).
            tools::Readying::Downloading { read, total } => Phase::Readying { read, total },
            _ => Phase::Finding,
        }
    }

    pub fn state(&self) -> StreamState {
        let mut state = self.stream.as_ref().map(StreamPlayer::state).unwrap_or_default();
        // Media Foundation gives no length for YouTube's HLS playlists (no end tag read yet, or none): what yt-dlp found
        // stands in, so that the timeline and the seeks work (seen in the release build's window test, batch 1214).
        if let Some(found) = self.found.as_ref().filter(|f| !f.live) {
            if !(state.duration_s.is_finite() && state.duration_s > 0.0) {
                if let Some(d) = found.duration_s.filter(|d| *d > 0.0) {
                    state.duration_s = d;
                    state.live = false;
                }
            }
        }
        if self.stream.is_none() {
            state.position_s = self.last_position;
            state.volume = self.volume;
            if let Some(found) = &self.found {
                state.duration_s = found.duration_s.unwrap_or(0.0);
                state.live = found.live;
            }
        }
        state
    }

    /// The stream as found (size, format, live).
    pub fn found(&self) -> Option<&Resolved> {
        self.found.as_ref()
    }

    pub fn frame_after(&self, seen: u64) -> Option<Arc<StreamFrame>> {
        self.stream.as_ref()?.frame_after(seen)
    }

    pub fn play(&mut self) {
        self.paused = false;
        if let Some(s) = &self.stream {
            s.send(StreamCommand::Play);
        }
    }

    pub fn pause(&mut self) {
        self.paused = true;
        if let Some(s) = &self.stream {
            s.send(StreamCommand::Pause);
        }
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Moves to `to_s` seconds (exact: the picture there).
    pub fn seek(&mut self, to_s: f64) {
        self.last_position = to_s.max(0.0);
        match &self.stream {
            Some(s) => s.send(StreamCommand::Seek { to_s, exact: true }),
            None => self.start_at = to_s.max(0.0),
        }
        // A size opening goes there too, and takes over once both are there.
        if let Some(switch) = self.switching.as_mut() {
            switch.at = to_s.max(0.0);
            switch.player.send(StreamCommand::Seek { to_s, exact: true });
        }
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        for s in self.stream.iter().chain(self.switching.as_ref().map(|s| &s.player)) {
            s.send(StreamCommand::Volume(self.volume));
        }
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        for s in self.stream.iter().chain(self.switching.as_ref().map(|s| &s.player)) {
            s.send(StreamCommand::Muted(muted));
        }
    }

    /// Playback speed (sync nudges).
    pub fn set_rate(&self, rate: f64) {
        if let Some(s) = &self.stream {
            s.send(StreamCommand::Rate(rate));
        }
    }
}

/// A slider's place (0..=1, as heard) to the engine's linear volume: loudness follows the square of the amplitude
/// closely enough that the middle of the slider sounds like the middle.
pub fn volume_of_slider(slider: f32) -> f32 {
    let s = slider.clamp(0.0, 1.0);
    s * s
}

pub fn slider_of_volume(volume: f32) -> f32 {
    volume.clamp(0.0, 1.0).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_slider_is_heard_evenly_and_goes_both_ways() {
        assert_eq!(volume_of_slider(0.0), 0.0);
        assert_eq!(volume_of_slider(1.0), 1.0);
        assert!((volume_of_slider(0.5) - 0.25).abs() < 1e-6);
        for s in [0.0f32, 0.1, 0.33, 0.5, 0.9, 1.0] {
            assert!((slider_of_volume(volume_of_slider(s)) - s).abs() < 1e-5);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn home_game_waits_for_a_compatible_avatar_even_without_windows_inventory() {
        let mut snap = crate::state::Snapshot::new(Default::default());
        assert_eq!(PlayerWhy::of_snapshot(&snap), PlayerWhy::Window);
        snap.launcher.desktop_game = Some(123);
        assert_eq!(PlayerWhy::of_snapshot(&snap), PlayerWhy::NoAvatarYet);
        snap.n4n0.avatar_id = Some("avtr_x".into());
        snap.n4n0.avatar_read = true;
        assert_eq!(PlayerWhy::of_snapshot(&snap), PlayerWhy::NoN4n0);
        snap.n4n0.prop_sync = Some(8);
        assert_eq!(PlayerWhy::of_snapshot(&snap), PlayerWhy::NoPlayer);
        snap.n4n0.player = true;
        assert!(!PlayerWhy::of_snapshot(&snap).greyed());
    }

    #[test]
    fn play_is_greyed_on_an_avatar_known_to_have_no_hand_player() {
        let mut n4n0 = orbiters_n4n0::status::N4n0Status::default();
        assert_eq!(PlayerWhy::of_status(false, &n4n0), PlayerWhy::Window, "without VRChat it plays in a panel of ours");
        assert_eq!(PlayerWhy::of_status(true, &n4n0), PlayerWhy::NoAvatarYet);
        assert!(PlayerWhy::NoAvatarYet.greyed(), "unknown avatar stays disabled while VRChat runs");
        n4n0.avatar_id = Some("avtr_x".into());
        n4n0.avatar_read = true;
        assert_eq!(PlayerWhy::of_status(true, &n4n0), PlayerWhy::NoN4n0);
        assert!(PlayerWhy::NoN4n0.greyed());
        assert!(PlayerWhy::NoN4n0.says().contains("N4N0"), "without N4N0 it explains why");
        // N4N0 from before the hand player (`N4N0/Player/Open` not among its parameters): greyed, saying to update it.
        n4n0.prop_sync = Some(8);
        assert_eq!(PlayerWhy::of_status(true, &n4n0), PlayerWhy::NoPlayer);
        assert!(PlayerWhy::NoPlayer.greyed() && PlayerWhy::NoPlayer.says().contains("Update it"), "{}", PlayerWhy::NoPlayer.says());
        assert_ne!(PlayerWhy::NoPlayer.name(), PlayerWhy::NoN4n0.name(), "each says its own way out");
        // N4N0 with the hand player: it plays.
        n4n0.player = true;
        assert_eq!(PlayerWhy::of_status(true, &n4n0), PlayerWhy::Can);
        assert!(!PlayerWhy::Can.greyed());
        // In desktop mode it plays, in the window, and the button says so (batch 1292: it promised the avatar's screen).
        n4n0.desktop_mode = true;
        assert_eq!(PlayerWhy::of_status(true, &n4n0), PlayerWhy::Desktop);
        assert!(!PlayerWhy::Desktop.greyed() && PlayerWhy::Desktop.says().contains("window"));
    }

    /// VRChat's OSC off: the button says that, not that it waits for VRChat to say something it never will.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn play_names_osc_when_that_is_what_it_waits_for() {
        use crate::osc_off::OscOff;
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.vrchat.running = true;
        snap.settings.osc.enabled = true;
        assert_eq!(PlayerWhy::of_snapshot(&snap), PlayerWhy::NoAvatarYet);
        snap.osc.vrchat_silent = true;
        assert_eq!(PlayerWhy::of_snapshot(&snap), PlayerWhy::OscOff(OscOff::Vrchat));
        assert!(PlayerWhy::of_snapshot(&snap).greyed() && PlayerWhy::of_snapshot(&snap).says().contains("Action Menu"));
    }

    #[test]
    fn a_video_that_cannot_be_found_fails_without_opening_a_stream() {
        let mut s = Session::start("not-a-video-id", "", 0.0, 0.5, Arc::new(|| {}));
        let until = Instant::now() + std::time::Duration::from_secs(5);
        while matches!(s.phase(), Phase::Finding | Phase::Readying { .. }) && Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
            s.poll();
        }
        assert_eq!(s.phase(), Phase::Failed(Failure::Video(ResolveError::NotAVideo)));
        assert!(s.frame_after(0).is_none());
    }
}

#[test]
fn muted_reopen_preserves_the_volume_to_restore() {
    let mut session = Session::empty("aqz-KE-bpKQ", "", 0., 0.4, Arc::new(|| {}), false);
    session.set_muted(true);
    let answer = resolve::parse_json(&session.video_id, r#"{"formats":[{"ext":"mp4","url":"https://example.test/ok.mp4","vcodec":"avc1","acodec":"mp4a.40.2","height":360}]}"#).unwrap();
    let options = session.options(&session.pick(&answer).unwrap(), false, 1.);
    assert_eq!(options.volume, session.volume());
    assert!(options.muted);
}
