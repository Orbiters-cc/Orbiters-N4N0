//! The videos the worlds' players played (`orbiters_core::video_history`), kept by the tray service from VRChat's logs
//! beside the visited worlds: the newest log as the follower reads it, the older ones (and the newest up to the
//! follower) on the watchers' ten-second beat. YouTube's titles and channels are asked for a few at a time on a thread
//! of their own, as a browser would, never in a burst. The window's Videos page reads the file.

use orbiters_core::locks::*;
use orbiters_core::video_history::History;
use orbiters_core::vrchat_log::LogEvent;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Titles asked for in one go, and the pause between two.
const TITLES_AT_ONCE: usize = 12;
const TITLE_PAUSE: Duration = Duration::from_millis(800);
/// YouTube could not be asked (no network): not again for this long.
const OFFLINE_PAUSE: Duration = Duration::from_secs(120);

/// What YouTube said of a link: its title and channel, none (private, removed), or that it could not be asked.
type Answer = (String, anyhow::Result<Option<(String, String)>>);

fn malformed(e: &anyhow::Error) -> bool {
    orbiters_core::app_log::fault_of(e).is_some_and(|f| f.what == "oEmbed invalid reply") // i18n: not shown (diagnostics only)
}

pub(super) struct Viewing {
    token: String,
    pub id: String,
    pub title: String,
    pub at: u64,
    pub world_id: Option<String>,
    pub world: Option<String>,
}

impl super::Controller {
    pub fn video_viewed(&self, token: String, id: String, title: String) {
        let w = &self.snapshot.locked().vrchat.world;
        self.viewed.locked().push(Viewing {
            token, id, title,
            at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
            world_id: w.world_id.clone().filter(|_| w.in_world),
            world: w.world_name.clone().filter(|_| w.in_world),
        });
    }
}

pub(super) struct Videos {
    file: PathBuf,
    history: History,
    recent: std::collections::VecDeque<String>,
    changed: bool,
    /// The titles being asked for.
    titles: Option<mpsc::Receiver<Answer>>,
    offline_until: Option<Instant>,
    flush: bool,
}

impl Videos {
    /// The videos kept in `video-history.json`.
    pub(super) fn load() -> Self {
        let file = orbiters_core::video_history::history_file();
        Self { recent: Default::default(), history: History::load(&file), file, changed: false, flush: false, titles: None, offline_until: None }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn mac_plays(&mut self, events: &[LogEvent], mut world: orbiters_core::vrchat_log::WorldState) {
        for event in events {
            if matches!(event, LogEvent::Joining { .. } | LogEvent::JoinedRoom { .. } | LogEvent::EnteringRoom { .. } | LogEvent::LeftRoom { .. }) {
                world.apply(event);
            }
            let LogEvent::Video { url, at: Some(at) } = event else { continue };
            // A restart reads back the current room from its join. Never
            // count the old plays again, even if they are minutes apart.
            if self.history.get(url).is_some_and(|played| played.last >= *at) {
                continue;
            }
            if self.history.record(url, *at, world.world_id.as_deref(), world.world_name.as_deref()) {
                self.changed = true;
                self.flush = true;
            }
        }
    }

    pub(super) fn viewed(&mut self, v: Viewing) {
        if self.recent.contains(&v.token) { return; }
        if self.recent.len() == 128 { self.recent.pop_front(); }
        self.recent.push_back(v.token);
        if self.history.viewed(&v.id, &v.title, v.at, v.world_id.as_deref(), v.world.as_deref()) {
            self.changed = true;
            self.flush = true;
        }
    }

    /// VRChat closed: what changed is saved at the next beat, how far the logs were read included.
    pub(super) fn flush(&mut self) {
        self.flush = true;
    }

    /// The follower's last read (`last_read`: the log's name and the bytes read, `events` what they said); on `beat`, the
    /// logs it did not read, the titles to ask for, and the file saved when anything changed.
    pub(super) fn step(&mut self, last_read: Option<(&str, u64, u64)>, events: &[LogEvent], beat: bool) {
        if let Some((name, from, to)) = last_read {
            self.changed |= self.history.follow(name, from, to, events);
        }
        self.take_titles();
        if !beat && !self.flush {
            return;
        }
        if beat {
            if let Some(dir) = orbiters_core::paths::vrchat_log_dir() {
                self.changed |= self.history.read_logs_following(&dir, last_read.map(|(name, _, to)| (name, to)));
            }
            self.ask_titles();
        }
        // At once when a video or a title is new, every few minutes for how far the logs were read; a save that failed
        // stays to do and is tried again.
        let flush = std::mem::take(&mut self.flush);
        if self.changed && (flush || self.history.save_due(true)) {
            match self.history.checkpoint(&self.file) {
                Ok(()) => self.changed = false,
                Err(e) => log_warn!("video history: {e}", e = e),
            }
        }
    }

    /// What YouTube answered so far.
    fn take_titles(&mut self) {
        let Some(rx) = &self.titles else { return };
        loop {
            match rx.try_recv() {
                Ok((url, Ok(found))) => self.changed |= self.history.set_title(&url, found),
                Ok((_, Err(e))) => {
                    log_warn!("video history: YouTube's titles: {e}", e = e);
                    self.offline_until = Some(Instant::now() + OFFLINE_PAUSE);
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.titles = None;
                    return;
                }
            }
        }
    }

    /// Asks YouTube for the titles of the latest videos without one, unless it is being asked or could not be.
    fn ask_titles(&mut self) {
        if self.titles.is_some() || self.offline_until.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let urls = self.history.wanting_titles(TITLES_AT_ONCE);
        if urls.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("video-titles".into()).spawn(move || ask(urls, &tx, orbiters_n4n0_core::videos::youtube_oembed));
        if spawned.is_ok() {
            self.titles = Some(rx);
        }
    }
}

/// Asks `oembed` for each of `urls` in turn, a pause between two; stops at the first that could not be asked.
fn ask(urls: Vec<String>, tx: &mpsc::Sender<Answer>, oembed: impl Fn(&str) -> anyhow::Result<Option<(String, String)>>) {
    for (i, url) in urls.into_iter().enumerate() {
        if i > 0 {
            std::thread::sleep(TITLE_PAUSE);
        }
        let answer = oembed(&url);
        // A malformed answer concerns just this title. Keep asking for the others
        // in this batch, then wait before trying this title again.
        let failed = answer.as_ref().is_err_and(|e| !malformed(e));
        if tx.send((url, answer)).is_err() || failed {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_video_history_follows_only_the_session_home_started() {
        let root = crate::pages::test_root().join("mac-video-history");
        let dir = orbiters_core::obelisk::vrchat_log_dir(&root);
        std::fs::create_dir_all(&dir).unwrap();
        let url = "https://www.youtube.com/watch?v=36YnV9STBqc";
        let line = format!("2026.10.18 21:33:12 Debug      -  [Behaviour] Joining or Creating Room: First\n\
                            2026.10.18 21:33:13 Debug      -  [Video Playback] Attempting to resolve URL '{url}'\n\
                            2026.10.18 21:33:14 Debug      -  [Behaviour] Joining or Creating Room: Second\n");
        std::fs::write(dir.join("output_log_2026-10-18_21-33-10.txt"), line).unwrap();
        let mut videos = Videos {
            file: root.join("videos.json"), history: History::default(), changed: false, titles: None,
            offline_until: None, flush: false, recent: Default::default(),
        };
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let mut game = super::super::mac_game::OwnGame::default();
        game.turn(&ctl, &root, 1, &mut videos);
        assert!(videos.history.get(url).is_none());
        ctl.update(|s| {
            s.launcher.desktop_game = Some(1234);
            s.launcher.camera = true;
        });
        game.turn(&ctl, &root, 3, &mut videos);
        super::super::mac_game::OwnGame::default().turn(&ctl, &root, 5, &mut videos);
        assert_eq!(videos.history.get(url).and_then(|v| v.world.as_deref()), Some("First"));
        assert_eq!(videos.history.get(url).map(|v| v.plays), Some(1));
    }

    #[test]
    fn history_retries_do_not_increment_but_another_session_does() {
        let mut videos = Videos {
            file: PathBuf::new(), history: History::default(), changed: false, titles: None,
            offline_until: None, flush: false, recent: Default::default(),
        };
        let id = "aqz-KE-bpKQ";
        let url = format!("https://www.youtube.com/watch?v={id}");
        for (token, count) in [("first", 1), ("first", 1), ("second", 2), ("first", 2)] {
            videos.viewed(Viewing { token: token.into(), id: id.into(), title: "Local".into(), at: 100 + count as u64,
                world: None, world_id: None });
            assert_eq!(videos.history.get(&url).unwrap().plays, count);
        }
        videos.history.set_title(&url, None);
        assert_eq!(videos.history.get(&url).unwrap().title.as_deref(), Some("Local"));
    }

    #[test]
    fn a_bad_title_does_not_stop_the_batch_but_a_timeout_does() {
        let (tx, rx) = mpsc::channel();
        ask(["gone", "invalid", "ok", "timeout", "later"].map(String::from).to_vec(), &tx, |url| match url {
            "gone" => Ok(None),
            "invalid" => Err(orbiters_core::app_log::fault("oEmbed invalid reply", Some(200), "bad")),
            "ok" => Ok(Some(("Video".into(), "Channel".into()))),
            "timeout" => Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into()),
            _ => panic!("a transport failure pauses the batch"),
        });
        drop(tx);
        let answers: Vec<Answer> = rx.iter().collect();
        assert_eq!(answers.len(), 4);
        assert!(malformed(answers[1].1.as_ref().unwrap_err()));
        assert_eq!(answers[2].1.as_ref().unwrap().as_ref().unwrap().0, "Video");
        assert_eq!(answers[3].1.as_ref().unwrap_err().downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn titles_are_asked_in_turn_until_youtube_cannot_be_reached() {
        let (tx, rx) = mpsc::channel();
        let urls = vec!["https://youtu.be/36YnV9STBqc".to_string(), "https://youtu.be/dQw4w9WgXcQ".to_string(), "https://youtu.be/aaaaaaaaaaa".to_string()];
        ask(urls, &tx, |url| match url {
            "https://youtu.be/36YnV9STBqc" => Ok(Some(("Lo-fi".into(), "Lofi Girl".into()))),
            "https://youtu.be/dQw4w9WgXcQ" => anyhow::bail!("offline"),
            _ => Ok(None),
        });
        drop(tx);
        let answers: Vec<Answer> = rx.iter().collect();
        assert_eq!(answers.len(), 2, "the third is not asked once YouTube could not be");
        assert_eq!(answers[0].1.as_ref().unwrap(), &Some(("Lo-fi".to_string(), "Lofi Girl".to_string())));
        assert!(answers[1].1.is_err());
    }
}
