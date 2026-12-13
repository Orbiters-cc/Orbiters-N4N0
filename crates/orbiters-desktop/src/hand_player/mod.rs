//! The hand player: a YouTube video played by N4N0 itself (request rows 8-13 of batch 1214).
//!
//! - [`tools`]: yt-dlp and QuickJS, fetched pinned the first time.
//! - [`resolve`]: a video id to a stream address, as VRChat's world players find theirs.
//! - [`Session`]: one video playing: resolved on a worker, played by `orbiters_video::stream` (Media Foundation), opened
//!   again at the same place when its address stops working.
//! - [`view`]: the window's player (the picture and its controls).
//! - [`quad5`]: finding hand player screens (their N4N0-Quad5 card) in a picture.

pub mod quad5;
pub mod resolve;
pub mod test_page;
pub mod tools;
pub mod view;

use orbiters_core::locks::*;
use orbiters_i18n::tr;
use orbiters_video::stream::{StreamCommand, StreamError, StreamFrame, StreamOptions, StreamPlayer, StreamState};
use resolve::{ResolveError, Resolved};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Whether this computer plays the hand player's videos.
pub const SUPPORTED: bool = orbiters_video::stream::SUPPORTED;

/// The tallest picture asked of YouTube: the hand player's screen is a fraction of the view (a 0.6 m screen at 2 m is
/// about 220 px wide in a headset), and every picture is read back once.
pub const MAX_HEIGHT: u32 = 720;

/// The window's page asked by the menus around VRChat to play a video: `hand-player:<video id>\t<title>`.
pub const PAGE_PREFIX: &str = "hand-player:";

/// The page that asks the window to play `video_id`.
pub fn page_asking(video_id: &str, title: &str) -> String {
    format!("{PAGE_PREFIX}{video_id}\t{}", title.replace(['\t', '\n', '\r'], " ")) // i18n: not shown (a page's key)
}

/// Whether "Play on hand player" can be pressed, from what N4N0 knows of the avatar worn: greyed only where the avatar is
/// known to have no N4N0 (a press then shows how to add it), as Drop in world is; while VRChat has not said which avatar
/// is worn, or without VRChat, it plays (on the avatar's screen when its N4N0 has the hand player, else in a panel of ours).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayerWhy {
    #[default]
    Can,
    /// VRChat has not said yet which avatar is worn.
    NoAvatarYet,
    /// The avatar worn has no N4N0.
    NoN4n0,
}

impl PlayerWhy {
    pub fn of_status(vrchat_running: bool, n4n0: &orbiters_n4n0::status::N4n0Status) -> Self {
        if !vrchat_running {
            PlayerWhy::Can
        } else if n4n0.avatar_id.is_none() || !n4n0.avatar_read {
            PlayerWhy::NoAvatarYet
        } else if n4n0.prop_sync.is_none() {
            PlayerWhy::NoN4n0
        } else {
            PlayerWhy::Can
        }
    }

    pub fn greyed(self) -> bool {
        self == PlayerWhy::NoN4n0
    }

    /// What the button does, or why it is greyed and what to do about it.
    pub fn says(self) -> &'static str {
        match self {
            PlayerWhy::Can | PlayerWhy::NoAvatarYet => tr("Plays it on your hand player, for you and everyone near with N4N0"),
            PlayerWhy::NoN4n0 => tr(crate::drop_link::NEEDS_N4N0),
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
    opened: Instant,
    resolved: Arc<Mutex<Option<Result<Resolved, ResolveError>>>>,
    stream: Option<StreamPlayer>,
    found: Option<Resolved>,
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
    /// The sharper stream (up to [`MAX_HEIGHT`]), asked for once the quick one plays.
    better: Arc<Mutex<Option<Result<Resolved, ResolveError>>>>,
    better_asked: bool,
    /// The sharper stream opened paused a little ahead of the playing one, and where: it takes over when the playing one
    /// gets there ([`Session::poll`]).
    upgrade: Option<(StreamPlayer, Resolved, f64)>,
}

/// How far ahead of the playing stream the sharper one waits, paused, to take over (it opens and finds its place in
/// 0.5-1.5 s).
const UPGRADE_LEAD_S: f64 = 2.5;

impl Session {
    /// Starts finding `video_id`'s stream; it plays as soon as it is found, at `start_at` seconds.
    pub fn start(video_id: &str, title: &str, start_at: f64, volume: f32, repaint: Arc<dyn Fn() + Send + Sync>) -> Self {
        let mut session = Self {
            video_id: video_id.to_string(),
            title: title.to_string(),
            opened: Instant::now(),
            resolved: Arc::new(Mutex::new(None)),
            stream: None,
            found: None,
            failure: None,
            volume: volume.clamp(0.0, 1.0),
            muted: false,
            start_at: start_at.max(0.0),
            paused: false,
            reopened: 0,
            last_position: start_at.max(0.0),
            repaint,
            better: Arc::new(Mutex::new(None)),
            better_asked: false,
            upgrade: None,
        };
        session.find(false);
        session
    }

    fn find(&mut self, fresh: bool) {
        *self.resolved.locked() = None;
        let (slot, repaint, id) = (self.resolved.clone(), self.repaint.clone(), self.video_id.clone());
        let _ = std::thread::Builder::new().name("hand-player-find".into()).spawn(move || {
            // The quick client first: playing in about 5 s, at 360p; the sharper stream follows (`upgrade`).
            let result = resolve::resolve(&id, MAX_HEIGHT, fresh, resolve::Speed::Quick);
            *slot.locked() = Some(result);
            repaint();
        });
    }

    /// Advances the session: call it every frame the player shows (cheap).
    pub fn poll(&mut self) {
        if self.failure.is_some() {
            return;
        }
        if self.stream.is_none() {
            let answer = self.resolved.locked().take();
            match answer {
                Some(Ok(found)) => self.open(found),
                Some(Err(e)) => self.failure = Some(Failure::Video(e)),
                None => {}
            }
            return;
        }
        let state = self.stream.as_ref().map(StreamPlayer::state).unwrap_or_default();
        self.upgrade(&state);
        if state.ready && !state.seeking {
            self.last_position = state.position_s;
        }
        if let Some(e) = state.error {
            // An address that stopped working (YouTube's last about 6 hours, a network that dropped): find it again and
            // carry on where it was, twice at most.
            if e == StreamError::Network && self.reopened < 2 {
                self.reopened += 1;
                self.stream = None;
                self.upgrade = None;
                self.better_asked = false;
                self.start_at = self.last_position;
                eprintln!("[hand player] {}: the stream stopped, opened again at {:.1} s", self.video_id, self.start_at); // i18n: not shown (log)
                self.find(true);
            } else {
                self.failure = Some(Failure::Stream(e));
            }
        }
    }

    /// Moves to the sharper stream without a break: asked for once the quick one plays, opened paused a little ahead, then
    /// played the moment the quick one reaches that place (at once while paused).
    fn upgrade(&mut self, state: &StreamState) {
        let Some(found) = self.found.as_ref() else { return };
        if found.live || !state.ready || state.frames == 0 || found.height >= MAX_HEIGHT {
            return;
        }
        if !self.better_asked {
            self.better_asked = true;
            let (slot, id) = (self.better.clone(), self.video_id.clone());
            let _ = std::thread::Builder::new().name("hand-player-sharper".into()).spawn(move || {
                *slot.locked() = Some(resolve::resolve(&id, MAX_HEIGHT, false, resolve::Speed::Full));
            });
            return;
        }
        let duration = state.duration_s.max(found.duration_s.unwrap_or(0.0));
        if self.upgrade.is_none() {
            let Some(Ok(better)) = self.better.locked().take() else { return };
            let at = if self.paused { state.position_s } else { state.position_s + UPGRADE_LEAD_S };
            if better.height <= found.height || better.live || (duration > 0.0 && at > duration - 5.0) {
                return;
            }
            let options = StreamOptions {
                autoplay: false,
                start_at_s: at,
                volume: 0.0,
                max_width: MAX_HEIGHT * 16 / 9,
                max_height: MAX_HEIGHT,
                audio_endpoint: None,
                announced_size: (better.width > 0 && better.height > 0).then_some((better.width, better.height)),
            };
            match StreamPlayer::open(better.url.clone(), options, self.repaint.clone()) {
                Ok(player) => self.upgrade = Some((player, better, at)),
                Err(e) => eprintln!("[hand player] {}: the sharper stream did not open: {e}", self.video_id), // i18n: not shown (log)
            }
            return;
        }
        let Some((next, _, target)) = self.upgrade.as_mut() else { return };
        let ready = next.state();
        if ready.error.is_some() {
            eprintln!("[hand player] {}: the sharper stream failed: {:?}", self.video_id, ready.error); // i18n: not shown (log)
            self.upgrade = None;
            return;
        }
        if !ready.ready || ready.seeking {
            return;
        }
        let now = state.position_s;
        let take = if self.paused {
            if (ready.position_s - now).abs() > 0.05 {
                next.send(StreamCommand::Seek { to_s: now, exact: true });
                *target = now;
                return;
            }
            true
        } else if now + 0.02 >= *target && now < *target + 0.5 {
            next.send(StreamCommand::Play);
            true
        } else {
            if now >= *target + 0.5 || now < *target - UPGRADE_LEAD_S - 1.0 {
                // Moved (a seek) or passed it: wait again, ahead of where it is now.
                *target = now + UPGRADE_LEAD_S;
                next.send(StreamCommand::Seek { to_s: *target, exact: true });
            }
            false
        };
        if take {
            let (next, better, _) = self.upgrade.take().expect("checked above");
            next.send(StreamCommand::Volume(self.volume));
            next.send(StreamCommand::Muted(self.muted));
            eprintln!("[hand player] {}: moved to format {} {}x{} at {:.2} s", self.video_id, better.format_id, better.width, better.height, now); // i18n: not shown (log)
            self.stream = Some(next);
            self.found = Some(better);
        }
    }

    fn open(&mut self, found: Resolved) {
        let options = StreamOptions {
            autoplay: !self.paused,
            start_at_s: if found.live { 0.0 } else { self.start_at },
            volume: if self.muted { 0.0 } else { self.volume },
            max_width: MAX_HEIGHT * 16 / 9,
            max_height: MAX_HEIGHT,
            audio_endpoint: None,
            announced_size: (found.width > 0 && found.height > 0).then_some((found.width, found.height)),
        };
        if self.title.is_empty() {
            self.title = found.title.clone();
        }
        eprintln!(
            "[hand player] {}: playing format {} {}x{} {} fps{}, found {} ms after the press", // i18n: not shown (log)
            self.video_id,
            found.format_id,
            found.width,
            found.height,
            found.fps,
            if found.live { " live" } else { "" },
            self.opened.elapsed().as_millis()
        );
        match StreamPlayer::open(found.url.clone(), options, self.repaint.clone()) {
            Ok(stream) => self.stream = Some(stream),
            Err(e) => self.failure = Some(Failure::Stream(StreamError::Engine(e.to_string()))),
        }
        self.found = Some(found);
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
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(s) = &self.stream {
            s.send(StreamCommand::Volume(self.volume));
        }
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if let Some(s) = &self.stream {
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

    #[test]
    fn play_is_greyed_only_on_an_avatar_known_to_have_no_n4n0() {
        let mut n4n0 = orbiters_n4n0::status::N4n0Status::default();
        assert_eq!(PlayerWhy::of_status(false, &n4n0), PlayerWhy::Can, "without VRChat it plays in a panel of ours");
        assert_eq!(PlayerWhy::of_status(true, &n4n0), PlayerWhy::NoAvatarYet);
        n4n0.avatar_id = Some("avtr_x".into());
        n4n0.avatar_read = true;
        assert_eq!(PlayerWhy::of_status(true, &n4n0), PlayerWhy::NoN4n0);
        assert!(PlayerWhy::NoN4n0.greyed() && !PlayerWhy::NoAvatarYet.greyed());
        n4n0.prop_sync = Some(8);
        assert_eq!(PlayerWhy::of_status(true, &n4n0), PlayerWhy::Can);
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
