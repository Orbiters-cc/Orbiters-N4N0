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
/// YouTube could not be asked (no network): not again for this long, twice as long after each further failure, at most
/// [`LONGEST_PAUSE`].
const OFFLINE_PAUSE: Duration = Duration::from_secs(120);
const LONGEST_PAUSE: Duration = Duration::from_secs(30 * 60);

/// What YouTube said of a link: its title and channel, none (private, removed), or that it could not be asked.
type Answer = (String, anyhow::Result<Option<(String, String)>>);

fn malformed(e: &anyhow::Error) -> bool {
    orbiters_core::app_log::fault_of(e).is_some_and(|f| f.what == "oEmbed invalid reply") // i18n: not shown (diagnostics only)
}

/// How asking YouTube goes in this run: when to ask again, and what the log was told. A title is a nicety: a failure is a
/// warning (a diagnostics report) once a run at most, and never one for a network that is away or cut on the way.
#[derive(Default)]
struct Asking {
    /// Failures in a row.
    failed: u32,
    not_before: Option<Instant>,
    /// Videos YouTube's answer could not be read for: not asked again before the next start.
    aside: std::collections::HashSet<String>,
    said: bool,
}

impl Asking {
    fn answered(&mut self) {
        self.failed = 0;
        self.not_before = None;
    }

    /// The title of `url` could not be had at `now`: whether that is worth a warning.
    fn failed(&mut self, now: Instant, url: String, e: &anyhow::Error) -> bool {
        if malformed(e) {
            self.aside.insert(url);
        } else {
            let pause = OFFLINE_PAUSE.saturating_mul(1 << self.failed.min(8)).min(LONGEST_PAUSE);
            self.failed = self.failed.saturating_add(1);
            self.not_before = Some(now + pause);
            if super::streak::offline(e) || super::streak::passing(e) {
                return false;
            }
        }
        !std::mem::replace(&mut self.said, true)
    }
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
    asking: Asking,
    flush: bool,
}

impl Videos {
    /// The videos kept in `video-history.json`.
    pub(super) fn load() -> Self {
        let file = orbiters_core::video_history::history_file();
        Self { recent: Default::default(), history: History::load(&file), file, changed: false, flush: false, titles: None, asking: Asking::default() }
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

    pub(super) fn merge_devices(&mut self, visits: &mut orbiters_core::visited::History, delta: &orbiters_records::library::Delta) -> bool {
        let (worlds, plays) = delta.merge(visits, &mut self.history);
        self.changed |= plays;
        self.flush |= plays;
        worlds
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
            #[cfg(not(target_os = "macos"))]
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

    /// Mac backfill uses exactly the same files as the world history, even on a remote OSC route.
    #[cfg(target_os = "macos")]
    pub(super) fn scan(&mut self, files: &super::mac_game::Logs, following: Option<(&str, u64)>) {
        self.changed |= self.history.read_log_files(&files.paths, following);
    }

    /// What YouTube answered so far.
    fn take_titles(&mut self) {
        let Some(rx) = &self.titles else { return };
        loop {
            match rx.try_recv() {
                Ok((url, Ok(found))) => {
                    self.asking.answered();
                    self.changed |= self.history.set_title(&url, found);
                }
                Ok((url, Err(e))) => {
                    if self.asking.failed(Instant::now(), url, &e) {
                        log_warn!("video history: YouTube's titles: {e}", e = e);
                    } else {
                        log_info!("video history: YouTube's titles: {e}", e = e);
                    }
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
        if self.titles.is_some() || self.asking.not_before.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let mut urls = self.history.wanting_titles(TITLES_AT_ONCE + self.asking.aside.len());
        urls.retain(|url| !self.asking.aside.contains(url));
        urls.truncate(TITLES_AT_ONCE);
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
        // in this batch; this one is put aside until the next start.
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
        use super::super::mac_game::{Fixture, OwnGame};
        use orbiters_core::visited;
        let root = crate::pages::test_root().join("mac-video-history");
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let mut game = OwnGame::default();
        let run = Fixture::start(&ctl, &root, 1);
        let library = run.machine.library();
        let url = "https://www.youtube.com/watch?v=36YnV9STBqc";
        let line = format!("2026.10.18 21:33:11 Debug      -  [Behaviour] Joining wrld_00000000-0000-4000-8000-000000000001:12345\n\
                            2026.10.18 21:33:12 Debug      -  [Behaviour] Joining or Creating Room: First\n\
                            2026.10.18 21:33:13 Debug      -  [Video Playback] Attempting to resolve URL '{url}'\n\
                            2026.10.18 21:33:14 Debug      -  [Behaviour] Joining or Creating Room: Second\n");
        run.write("output_log_2026-10-18_21-33-10.txt", &line);
        let other = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
        std::fs::write(run.dir.join("output_log_2026-10-18_22-33-10.txt"),
            format!("Launching with args: 2\nx Arg: VRChat.exe\nx Arg: --profile=2\n{}", line.replace(url, other))).unwrap();
        let file = root.join("videos.json");
        let visits = root.join("visits.json");
        let mut videos = Videos {
            file: file.clone(), history: History::default(), changed: false, titles: None,
            asking: Asking { not_before: Some(Instant::now() + Duration::from_secs(60)), ..Default::default() }, flush: false, recent: Default::default(),
        };
        let mut worlds = visited::History::default();
        let turn = |game: &mut OwnGame, videos: &mut Videos, worlds: &mut visited::History| {
            let events = game.turn(&ctl, library, 10);
            let last = game.log.as_ref().and_then(|log| log.last_read());
            if let Some((name, from, to)) = last {
                worlds.follow(name, from, to, &events);
            }
            if let Some(logs) = &game.logs {
                let following = last.map(|(name, _, to)| (name, to));
                worlds.read_log_files(&logs.paths, following);
                videos.scan(logs, following);
            }
            videos.flush();
            videos.step(last, &events, true);
            worlds.checkpoint(&visits).unwrap();
        };
        let pid = ctl.view().launcher.desktop_game;
        ctl.update(|s| s.launcher.desktop_game = None);
        turn(&mut game, &mut videos, &mut worlds);
        assert!(videos.history.get(url).is_none() && worlds.runs.is_empty());
        ctl.update(|s| s.launcher.desktop_game = pid);
        turn(&mut game, &mut videos, &mut worlds);
        assert_eq!(videos.history.get(url).and_then(|v| v.world.as_deref()), Some("First"));
        assert!(videos.history.get(other).is_none());
        assert_eq!(worlds.runs.len(), 1);
        // A real reload of all cursors, including the bytes before the follower's last join.
        videos.history = History::load(&file);
        worlds = visited::History::load(&visits);
        assert_eq!(videos.history.get(url).unwrap().plays, 1);
        turn(&mut OwnGame::default(), &mut videos, &mut worlds);
        assert_eq!(videos.history.get(url).unwrap().plays, 1);
        assert_eq!(worlds.runs[0].joins.len(), 1);
        let rotated = line.replace("21:33", "21:35").replace("12345", "54321").replace(url, other);
        run.write("output_log_2026-10-18_21-35-10.txt", &rotated);
        turn(&mut game, &mut videos, &mut worlds);
        assert_eq!(worlds.runs.len(), 2);
        assert_eq!(videos.history.get(other).unwrap().plays, 1);
    }

    #[test]
    fn history_retries_do_not_increment_but_another_session_does() {
        let mut videos = Videos {
            file: PathBuf::new(), history: History::default(), changed: false, titles: None,
            asking: Asking::default(), flush: false, recent: Default::default(),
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

    /// Production 12-17..12-22: 383 reports of one unreadable title each, 200 of an unstable network. One line for a run at
    /// most, and the pauses grow.
    #[test]
    fn a_title_that_cannot_be_had_is_reported_once_and_a_network_never() {
        let now = Instant::now();
        let bad = || orbiters_core::app_log::fault("oEmbed invalid reply", Some(200), "bad");
        let cut = || anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::ConnectionReset));
        let mut asking = Asking::default();
        for _ in 0..3 {
            assert!(!asking.failed(now, "a".into(), &cut()), "a network that cuts is no report");
        }
        assert_eq!(asking.not_before, Some(now + OFFLINE_PAUSE * 4), "each failure doubles the pause");
        for _ in 0..20 {
            asking.failed(now, "a".into(), &cut());
        }
        assert_eq!(asking.not_before, Some(now + LONGEST_PAUSE));
        asking.answered();
        assert_eq!(asking.not_before, None);
        assert!(asking.failed(now, "b".into(), &bad()), "said once");
        assert!(!asking.failed(now, "c".into(), &bad()), "not for each video");
        assert!(asking.aside.contains("b") && asking.aside.contains("c") && !asking.aside.contains("a"));
        assert_eq!(asking.not_before, None, "one bad answer stops no other title");
    }

    #[test]
    fn a_video_put_aside_is_not_asked_for_again() {
        let mut videos = Videos {
            file: PathBuf::new(), history: History::default(), changed: false, titles: None,
            asking: Asking::default(), flush: false, recent: Default::default(),
        };
        let url = "https://www.youtube.com/watch?v=36YnV9STBqc";
        videos.history.follow("output_log_2026-10-18_21-33-10.txt", 0, 90, &[LogEvent::Video { url: url.into(), at: Some(1_792_359_193) }]);
        let wanted = videos.history.wanting_titles(1);
        assert_eq!(wanted.len(), 1);
        videos.asking.failed(Instant::now(), wanted[0].clone(), &orbiters_core::app_log::fault("oEmbed invalid reply", Some(200), "bad"));
        videos.ask_titles();
        assert!(videos.titles.is_none(), "nothing is asked");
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

#[test]
#[cfg(target_os = "macos")]
fn review_no_home_session_no_bridge_history_on_ten_second_beat() {
    let root = crate::pages::test_root().join("review-beat");
    let dir = orbiters_core::paths::test_roots().local_data.join("LocalLow/VRChat/VRChat");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("output_log_2026-10-18_21-33-10.txt");
    let url = "https://www.youtube.com/watch?v=36YnV9STBqc";
    std::fs::write(&path, format!("2026.10.18 21:33:13 Debug      -  [Video Playback] Attempting to resolve URL '{url}'\n")).unwrap();
    let mut videos = Videos {
        file: root.join("videos.json"), history: History::default(), changed: false, titles: None,
        asking: Asking { not_before: Some(Instant::now() + Duration::from_secs(60)), ..Default::default() }, flush: false, recent: Default::default(),
    };
    videos.step(None, &[], true);
    std::fs::remove_file(path).unwrap();
    assert!(videos.history.get(url).is_none(), "read a video without any Home session");
}
