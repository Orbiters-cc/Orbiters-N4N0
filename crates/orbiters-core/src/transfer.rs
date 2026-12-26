//! How far something large has come, for whoever waits for it: a download, a file fetched from another of the person's
//! computers, an upload. [`Meter`] turns bytes and moments into what may be said (a share, a calm time left, whether the
//! line stands still); [`Counter`] carries the bytes from the thread that moves them; [`fetch`] is a download that keeps
//! its place when the line is cut and stops at once when told to.
//!
//! A meter is pure: it is given the time and the bytes, and never asks for either.

use orbiters_i18n::tr;
use std::collections::VecDeque;
use std::io::{Read as _, Seek as _, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// Nothing new shows for what ends sooner than this: a small file never flickers.
pub const APPEARS: f64 = 0.5;
/// The numbers change at most this often.
pub const EVERY: f64 = 0.25;
/// Nothing came for this long: the line stands still.
pub const STANDS: f64 = 3.0;
/// How long the bytes must have been coming before a time is said.
const TRUSTED: f64 = 2.0;
/// The speed is that of the last seconds.
const SPAN: f64 = 6.0;
/// How slowly the moment it ends follows a new estimate.
const SMOOTH: f64 = 2.0;
/// A longer time than the one said is said only once it has held this long.
const HOLDS: f64 = 3.0;

/// About how long it still takes, rounded as it is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Left {
    /// Less than five seconds.
    Moments,
    /// 5 to 55, in fives.
    Seconds(u32),
    Minutes(u32),
    Hours(u32),
}

impl Left {
    pub fn of(seconds: f64) -> Self {
        let seconds = if seconds.is_finite() { seconds.clamp(0.0, 1e7) } else { 1e7 };
        if seconds < 5.0 {
            Self::Moments
        } else if seconds < 57.5 {
            Self::Seconds((seconds / 5.0).round() as u32 * 5)
        } else if seconds < 90.0 * 60.0 {
            Self::Minutes(((seconds / 60.0).round() as u32).max(1))
        } else {
            Self::Hours((seconds / 3600.0).round() as u32)
        }
    }

    fn seconds(self) -> f64 {
        match self {
            Self::Moments => 5.0,
            Self::Seconds(s) => s as f64,
            Self::Minutes(m) => m as f64 * 60.0,
            Self::Hours(h) => h as f64 * 3600.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    #[default]
    Moving,
    /// Nothing came for [`STANDS`] seconds.
    Waiting,
    /// Every byte is here: what is left to do is another step.
    Whole,
}

/// What may be said now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub done: u64,
    /// None while the size is not known.
    pub total: Option<u64>,
    pub left: Option<Left>,
    pub motion: Motion,
    /// Whether it has lasted long enough to be shown at all.
    pub shows: bool,
}

impl Reading {
    /// 0 to 1, when the size is known.
    pub fn part(&self) -> Option<f32> {
        self.total.filter(|t| *t > 0).map(|t| (self.done as f64 / t as f64).clamp(0.0, 1.0) as f32)
    }

    /// Whole percents: 100 only once every byte is here.
    pub fn percent(&self) -> Option<u32> {
        let total = self.total.filter(|t| *t > 0)?;
        Some(if self.done >= total { 100 } else { ((self.done as f64 / total as f64 * 100.0) as u32).min(99) })
    }
}

/// Follows one transfer. Asked for a reading when a surface draws it, with the time of that surface's clock in seconds.
#[derive(Clone, Debug, Default)]
pub struct Meter {
    began: Option<f64>,
    looked: f64,
    /// The bytes as they came, over the last [`SPAN`] seconds and one before.
    came: VecDeque<(f64, u64)>,
    moved: f64,
    total: Option<u64>,
    /// When it should end, and when that was last worked out.
    ends: Option<(f64, f64)>,
    left: Option<Left>,
    longer_since: Option<f64>,
    given: Option<(f64, Reading)>,
}

impl Meter {
    /// What may be said of `done` bytes of `total` (0 or less than `done`: not known) at `now`.
    pub fn look(&mut self, now: f64, done: u64, total: u64) -> Reading {
        let total = Some(total).filter(|t| *t > 0 && *t >= done);
        let began = *self.began.get_or_insert(now);
        // The clock went back: what was measured with it is worth nothing.
        if now < self.looked {
            self.began = Some(now.min(began));
            self.learn(now, done);
            self.moved = now;
        }
        let last = self.came.back().map(|c| c.1);
        match last {
            None => {
                self.learn(now, done);
                self.moved = now;
            }
            // Begun again from less, or another file than the one measured.
            Some(last) if done < last || (self.total.is_some() && total.is_some() && total != self.total) => {
                self.learn(now, done);
                self.moved = now;
            }
            Some(last) if done > last => {
                // After a stand, a sleep of the computer or a window that was closed, the speed is learnt again: the
                // pause is no part of it.
                if now - self.moved >= STANDS || now - self.looked >= STANDS {
                    self.learn(now, done);
                } else {
                    self.came.push_back((now, done));
                    while self.came.len() > 2 && now - self.came[1].0 >= SPAN {
                        self.came.pop_front();
                    }
                }
                self.moved = now;
            }
            Some(_) => {}
        }
        self.looked = now;
        self.total = total;
        let motion = match total {
            Some(t) if done >= t => Motion::Whole,
            _ if now - self.moved >= STANDS => Motion::Waiting,
            _ => Motion::Moving,
        };
        if motion == Motion::Moving {
            self.estimate(now, done);
        } else {
            (self.ends, self.left, self.longer_since) = (None, None, None);
        }
        // What shows stays, whatever the clock does.
        let shows = now - self.began.unwrap_or(now) >= APPEARS || self.given.is_some_and(|g| g.1.shows);
        let reading = Reading { done, total, left: self.left, motion, shows };
        // The numbers rest between two changes; what kind of line it is changes at once.
        if let Some((at, given)) = self.given {
            if (0.0..EVERY).contains(&(now - at)) && given.motion == motion && given.shows == reading.shows && given.total == total && done >= given.done {
                return given;
            }
        }
        self.given = Some((now, reading));
        reading
    }

    /// Seconds from `now` until what is said changes though nothing more comes. None: it stays as it is.
    pub fn next(&self, now: f64) -> Option<f64> {
        let (at, given) = self.given?;
        let shows = (!given.shows).then(|| self.began.unwrap_or(now) + APPEARS);
        let stands = (given.motion == Motion::Moving).then_some(self.moved + STANDS);
        let rested = (self.came.back().is_some_and(|c| c.1 != given.done)).then_some(at + EVERY);
        // A hair later, so that the look finds it changed.
        [shows, stands, rested].into_iter().flatten().map(|t| (t - now).max(0.0) + 0.005).min_by(f64::total_cmp)
    }

    fn learn(&mut self, now: f64, done: u64) {
        self.came.clear();
        self.came.push_back((now, done));
        (self.ends, self.left, self.longer_since) = (None, None, None);
    }

    fn estimate(&mut self, now: f64, done: u64) {
        let (Some(total), Some(&(first, from))) = (self.total, self.came.front()) else {
            (self.ends, self.left) = (None, None);
            return;
        };
        let spent = now - first;
        if spent < TRUSTED || done <= from {
            return;
        }
        let ends = now + (total - done) as f64 * spent / (done - from) as f64;
        let ends = match self.ends {
            Some((was, at)) => was + (ends - was) * (1.0 - (-(now - at).max(0.0) / SMOOTH).exp()),
            None => ends,
        };
        self.ends = Some((ends, now));
        let seconds = (ends - now).max(0.0);
        let new = Left::of(seconds);
        match self.left {
            Some(said) if new > said => {
                // Longer than said: only when it is clearly so, and stays so.
                if seconds > said.seconds() * 1.3 + 5.0 {
                    let since = *self.longer_since.get_or_insert(now);
                    if now - since >= HOLDS {
                        (self.left, self.longer_since) = (Some(new), None);
                    }
                } else {
                    self.longer_since = None;
                }
            }
            _ => (self.left, self.longer_since) = (Some(new), None),
        }
    }
}

/// The bytes of a transfer, written by the thread that moves them and read by what shows them.
#[derive(Debug, Default)]
pub struct Counter {
    done: AtomicU64,
    /// 0 while it is not known.
    total: AtomicU64,
    stop: AtomicBool,
}

impl Counter {
    pub fn set(&self, done: u64, total: Option<u64>) {
        self.total.store(total.unwrap_or(0), Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
    }

    /// Bytes here, bytes in all (0: not known).
    pub fn get(&self) -> (u64, u64) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }

    /// Nobody waits for it any more.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopping(&self) -> &AtomicBool {
        &self.stop
    }
}

/// Why a [`fetch`] ended without its file, in words for the person.
#[derive(Debug)]
pub enum Ended {
    /// Told to stop.
    Stopped,
    /// The line was cut and did not come back; whether what came is kept for the next try.
    Lost { kept: bool },
    /// No room left on the disk.
    Full,
    /// The file could not be written.
    Disk(std::io::Error),
    /// The server's own answer.
    Refused(anyhow::Error),
}

impl std::fmt::Display for Ended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stopped => f.write_str(tr("Stopped")),
            Self::Lost { kept: true } => f.write_str(tr("The connection was lost. What already came is kept: Try again goes on from there.")),
            Self::Lost { kept: false } => f.write_str(tr("The connection was lost. Check your network, then try again.")),
            Self::Full => f.write_str(tr("Not enough space on this computer. Make some room, then try again.")),
            Self::Disk(e) => f.write_str(&orbiters_i18n::tr!("The file could not be written: {e}", e = e)),
            Self::Refused(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Ended {}

/// What came of a file before its line was cut, to go on from: it holds only while the server says it is the same file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub have: u64,
    pub total: Option<u64>,
    /// The server's name of this version of the file (its strong `ETag`).
    pub version: Option<String>,
}

/// How long a line may be silent in the middle of a file before another is tried.
const SILENT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
/// Waits before the tries after a cut that brought nothing more.
const WAITS: [Duration; 4] = if cfg!(test) { [Duration::from_millis(20); 4] } else { [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(8)] };

enum News {
    Head { status: u16, from: u64, total: Option<u64>, version: Option<String> },
    Bytes(Vec<u8>),
    Refused(anyhow::Error),
    /// The answer came to its own end.
    End,
    /// The line was cut, or the server is busy.
    Cut,
    /// The server has no such part of it.
    Anew,
}

type Request = ureq::RequestBuilder<ureq::typestate::WithoutBody>;

/// Downloads what `ask` asks for into `to`. A line that is cut or falls silent is taken up again where it was, several
/// times; `kept`, for who can go on another time, holds what came when it ends unfinished (and what an earlier try left
/// there, on the way in). `progress`
/// is told the bytes here and in all. Reading waits on a thread of its own, so `stop` ends it within a moment whatever
/// the line does.
pub fn fetch(ask: impl Fn() -> Request + Send + Sync + 'static, to: &Path, mut kept: Option<&mut Option<Kept>>, stop: &AtomicBool, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<(), Ended> {
    let ask = Arc::new(ask);
    let disk = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::StorageFull {
            crate::disk::found_full();
            Ended::Full
        } else {
            Ended::Disk(e)
        }
    };
    // An earlier try's bytes are worth something only under the version they are of, and all there.
    let mut had = kept.as_deref_mut().and_then(Option::take).filter(|k| k.version.is_some() && std::fs::metadata(to).is_ok_and(|m| m.len() >= k.have));
    let mut out = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(to).map_err(disk)?;
    let (mut fruitless, mut most) = (0, had.as_ref().map_or(0, |k| k.have));
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Ended::Stopped);
        }
        let from = had.as_ref().map_or(0, |k| k.have);
        let (tx, rx) = mpsc::sync_channel(8);
        let (again, version) = (ask.clone(), had.as_ref().and_then(|k| k.version.clone()));
        if !crate::threads::start("download", move || read(&*again, from, version, &tx)) {
            return Err(Ended::Lost { kept: false });
        }
        let mut heard = None;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(Ended::Stopped);
            }
            let news = match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(news) => news,
                // Before its answer the request's own patience counts (`account::TRANSFER_ANSWER`).
                Err(mpsc::RecvTimeoutError::Timeout) if heard.is_none_or(|t: Instant| t.elapsed() < SILENT) => continue,
                Err(_) => break,
            };
            heard = Some(Instant::now());
            match news {
                News::Head { status, from: starts, total, version } => {
                    // Only the part asked for, of a file as long as the one begun; anything else begins it anew.
                    let same = had.as_ref().is_some_and(|k| status == 206 && starts == k.have && total == k.total);
                    if status == 206 && !same {
                        had = None;
                        break;
                    }
                    let have = if same { from } else { 0 };
                    if !same {
                        out.set_len(0).map_err(disk)?;
                    }
                    out.seek(std::io::SeekFrom::Start(have)).map_err(disk)?;
                    had = Some(Kept { have, total, version: version.or_else(|| had.as_ref().filter(|_| same).and_then(|k| k.version.clone())) });
                    progress(have, total);
                }
                News::Bytes(bytes) => {
                    let Some(k) = had.as_mut() else { break };
                    out.write_all(&bytes).map_err(disk)?;
                    k.have += bytes.len() as u64;
                    progress(k.have, k.total);
                }
                News::Refused(e) => return Err(Ended::Refused(e)),
                News::Anew => {
                    had = None;
                    break;
                }
                News::Cut => break,
                News::End => {
                    // Of a file whose size was not told, the answer's end is all there is to go by.
                    if had.as_ref().is_some_and(|k| k.total.is_none_or(|t| t == k.have)) {
                        out.flush().map_err(disk)?;
                        return Ok(());
                    }
                    break;
                }
            }
        }
        drop(rx);
        if had.as_ref().is_some_and(|k| k.have > most) {
            (fruitless, most) = (0, had.as_ref().map_or(0, |k| k.have));
        }
        let Some(wait) = WAITS.get(fruitless) else {
            // Kept only for who will come back for it.
            let keeps = had.filter(|k| k.version.is_some() && k.have > 0);
            let lost = Ended::Lost { kept: keeps.is_some() && kept.is_some() };
            if let Some(kept) = kept {
                *kept = keeps;
            }
            return Err(lost);
        };
        fruitless += 1;
        let until = Instant::now() + *wait;
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50).min(*wait));
        }
    }
}

/// One request and its answer, told to `tell` as they come; it ends when nobody listens.
fn read(ask: &dyn Fn() -> Request, from: u64, version: Option<String>, tell: &mpsc::SyncSender<News>) {
    // As the file is, not packed on the way: only then is its length the bytes that come.
    let mut request = ask().header("Accept-Encoding", "identity");
    if from > 0 {
        request = request.header("Range", &format!("bytes={from}-"));
        if let Some(version) = &version {
            request = request.header("If-Range", version);
        }
    }
    let Ok(response) = request.call() else {
        let _ = tell.send(News::Cut);
        return;
    };
    let status = response.status().as_u16();
    if !response.status().is_success() {
        // Busy or being restarted: tried again, as a cut line. A part that is not there: from the start.
        let again = matches!(status, 500 | 502 | 503 | 504);
        let news = match crate::account::Api::json::<serde_json::Value>(response) {
            _ if status == 416 => News::Anew,
            Err(e) if !again => News::Refused(e),
            _ => News::Cut,
        };
        let _ = tell.send(news);
        return;
    }
    let text = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok());
    // "bytes 5-17/18"
    let part = text("content-range").and_then(|t| t.strip_prefix("bytes ")).and_then(|t| t.split_once('/')).and_then(|(range, all)| Some((range.split_once('-')?.0.parse::<u64>().ok()?, all.parse::<u64>().ok())));
    let (starts, total) = match part {
        Some(part) if status == 206 => part,
        _ => (0, text("content-length").and_then(|t| t.trim().parse().ok())),
    };
    let version = text("etag").filter(|t| t.starts_with('"')).map(str::to_string);
    if tell.send(News::Head { status, from: starts, total, version }).is_err() {
        return;
    }
    let mut body = response.into_body().into_reader();
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        match body.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if tell.send(News::Bytes(chunk[..n].to_vec())).is_err() {
                    return;
                }
            }
            Err(_) => {
                let _ = tell.send(News::Cut);
                return;
            }
        }
    }
    let _ = tell.send(News::End);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locks::*;
    use std::sync::Mutex;

    /// Looks every quarter second from `from` for `seconds`, `done` telling the bytes at each moment: what was said.
    fn follow(m: &mut Meter, from: f64, seconds: f64, total: u64, done: impl Fn(f64) -> u64) -> Vec<(f64, Reading)> {
        (0..=(seconds * 4.0) as u32).map(|i| from + i as f64 * 0.25).map(|t| (t, m.look(t, done(t), total))).collect()
    }

    fn times(said: &[(f64, Reading)]) -> Vec<Left> {
        let mut out: Vec<Left> = said.iter().filter_map(|s| s.1.left).collect();
        out.dedup();
        out
    }

    #[test]
    fn a_steady_line_counts_down_and_never_up() {
        let mut m = Meter::default();
        // 60 MB at 2 MB/s: half a minute.
        let said = follow(&mut m, 10.0, 30.0, 60_000_000, |t| ((t - 10.0) * 2e6) as u64);
        assert!(said.iter().filter(|s| s.0 < 12.0).all(|s| s.1.left.is_none()), "no time before it is trustworthy");
        assert!(said.iter().find(|s| s.0 >= 12.25).unwrap().1.left.is_some());
        use Left::*;
        assert_eq!(times(&said), [Seconds(30), Seconds(25), Seconds(20), Seconds(15), Seconds(10), Seconds(5), Moments]);
        assert_eq!(said.last().unwrap().1, Reading { done: 60_000_000, total: Some(60_000_000), left: None, motion: Motion::Whole, shows: true });
        let percents: Vec<u32> = said.iter().filter_map(|s| s.1.percent()).collect();
        assert!(percents.windows(2).all(|w| w[0] <= w[1]) && percents[percents.len() - 2] < 100, "100 % only once it is here");
    }

    #[test]
    fn an_uneven_line_stays_calm() {
        let mut m = Meter::default();
        // 2 MB/s on average, in bursts and lulls (bytes never go back).
        let most = std::cell::Cell::new(0u64);
        let said = follow(&mut m, 0.0, 55.0, 120_000_000, |t| {
            most.set(most.get().max((t * 2e6 + 1.2e6 * (t * 2.3).sin() + 0.6e6 * (t * 0.7).sin()).max(0.0) as u64));
            most.get()
        });
        let times = times(&said);
        let ups = times.windows(2).filter(|w| w[1] > w[0]).count();
        assert!(ups <= 1, "it jumped up {ups} times: {times:?}");
        assert!(times.len() <= 14, "{times:?}");
    }

    #[test]
    fn a_slow_start_is_not_held_against_it() {
        let mut m = Meter::default();
        // A tenth of the speed for its first two seconds.
        let said = follow(&mut m, 0.0, 22.0, 60_000_000, |t| if t < 2.0 { (t * 3e5) as u64 } else { (6e5 + (t - 2.0) * 3e6) as u64 });
        let left = said.iter().find(|s| s.0 >= 9.0).unwrap().1.left.unwrap();
        assert!(left <= Left::Seconds(20), "after the slow seconds went by it follows the speed now: {left:?}");
        let times = times(&said);
        assert!(times.windows(2).all(|w| w[1] < w[0]), "{times:?}");
    }

    #[test]
    fn a_slower_line_says_longer_once_and_only_when_it_lasts() {
        let mut m = Meter::default();
        follow(&mut m, 0.0, 10.0, 100_000_000, |t| (t * 4e6) as u64);
        assert_eq!(m.look(10.0, 40_000_000, 100_000_000).left, Some(Left::Seconds(15)));
        // A quarter of the speed from now on.
        let said = follow(&mut m, 10.25, 20.0, 100_000_000, |t| (4e7 + (t - 10.0) * 1e6) as u64);
        assert!(said.iter().filter(|s| s.0 < 13.0).all(|s| s.1.left <= Some(Left::Seconds(15))), "not at the first slow second");
        assert!(said.last().unwrap().1.left >= Some(Left::Seconds(40)), "{:?}", said.last());
    }

    #[test]
    fn a_line_that_stands_says_so_and_no_ever_longer_time() {
        let mut m = Meter::default();
        follow(&mut m, 0.0, 5.0, 60_000_000, |t| (t * 2e6) as u64);
        let still = follow(&mut m, 5.25, 30.0, 60_000_000, |_| 10_000_000);
        let before = still.iter().filter(|s| s.0 < 8.0).all(|s| s.1.motion == Motion::Moving && s.1.left <= Some(Left::Seconds(30)));
        assert!(before && still.iter().filter(|s| s.0 >= 8.0).all(|s| s.1.motion == Motion::Waiting && s.1.left.is_none()));
        assert_eq!(m.next(40.0), None, "it stands: nothing is drawn again for it");
        // It goes on: its place kept, the pause no part of its speed.
        let on = follow(&mut m, 41.0, 6.0, 60_000_000, |t| (1e7 + (t - 40.75) * 2e6) as u64);
        assert_eq!(on[0].1.motion, Motion::Moving);
        assert_eq!(on.iter().find_map(|s| s.1.left), Some(Left::Seconds(25)));
    }

    #[test]
    fn one_taken_up_again_does_not_count_what_was_there() {
        let mut m = Meter::default();
        let said = follow(&mut m, 0.0, 4.0, 100_000_000, |t| (8e7 + t * 1e6) as u64);
        assert_eq!(said[0].1.percent(), Some(80));
        assert_eq!(said.iter().find_map(|s| s.1.left), Some(Left::Seconds(20)));
        // Begun anew by a server that cannot go on: learnt again.
        assert_eq!(m.look(5.0, 0, 100_000_000), Reading { done: 0, total: Some(100_000_000), left: None, motion: Motion::Moving, shows: true });
    }

    #[test]
    fn a_size_not_known_is_never_made_up() {
        let mut m = Meter::default();
        for (_, r) in follow(&mut m, 0.0, 10.0, 0, |t| (t * 1e6) as u64) {
            assert_eq!((r.total, r.left, r.part(), r.percent()), (None, None, None, None));
            assert_eq!(r.motion, Motion::Moving);
        }
        // More than was said: the size was wrong, so there is none.
        assert_eq!(m.look(11.0, 11_000_000, 10_000_000).total, None);
    }

    #[test]
    fn a_clock_that_jumps_changes_nothing_said_wrongly() {
        let mut m = Meter::default();
        follow(&mut m, 1000.0, 5.0, 60_000_000, |t| ((t - 1000.0) * 2e6) as u64);
        // Back by a quarter of an hour.
        let back = follow(&mut m, 100.0, 5.0, 60_000_000, |t| (1.05e7 + (t - 100.0) * 2e6) as u64);
        assert!(back[0].1.left.is_none() && back[0].1.motion == Motion::Moving && back[0].1.shows);
        assert_eq!(times(&back)[0], Left::Seconds(25));
        // On by an hour (the computer slept), and the bytes go on.
        let on = follow(&mut m, 3705.0, 5.0, 60_000_000, |t| (2.1e7 + (t - 3705.0) * 2e6) as u64);
        assert!(on[0].1.left.is_none() && on[0].1.motion == Motion::Moving);
        assert_eq!(times(&on)[0], Left::Seconds(20));
    }

    #[test]
    fn a_small_file_shows_nothing_and_numbers_rest() {
        let mut m = Meter::default();
        assert!(!m.look(0.0, 0, 900_000).shows);
        assert!(!m.look(0.4, 700_000, 900_000).shows);
        assert!((m.next(0.4).unwrap() - 0.105).abs() < 1e-9, "looked at again when it would show");
        assert!(m.look(0.51, 700_000, 900_000).shows);
        // Sixty looks a second: at most four changes.
        let mut m = Meter::default();
        let mut said: Vec<Reading> = (0..=600).map(|i| m.look(i as f64 / 60.0, i * 100_000, 100_000_000)).collect();
        said.dedup();
        assert!(said.len() <= 43, "{} changes in ten seconds", said.len());
    }

    #[test]
    fn times_are_rounded_as_they_are_said() {
        use Left::*;
        let of = |s: f64| Left::of(s);
        assert_eq!([of(0.0), of(4.9), of(5.0), of(12.4), of(12.6), of(57.0), of(58.0), of(89.0), of(91.0), of(1500.0), of(5400.0), of(9000.0)],
            [Moments, Moments, Seconds(5), Seconds(10), Seconds(15), Seconds(55), Minutes(1), Minutes(1), Minutes(2), Minutes(25), Hours(2), Hours(3)]);
        assert_eq!(of(f64::INFINITY), of(1e7));
    }

    /// A stand-in on the loopback: each request gets the next answer (its head, its body, and whether it then hangs), and
    /// what each asked for is kept.
    fn server(answers: Vec<(String, Vec<u8>, bool)>) -> (String, Arc<Mutex<Vec<String>>>) {
        use std::io::{BufRead as _, BufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for (head, body, hangs) in answers {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut range = String::new();
                for line in BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty()) {
                    let line = line.to_ascii_lowercase();
                    if line.starts_with("range:") || line.starts_with("if-range:") {
                        range += &line;
                    }
                }
                log.locked().push(range);
                let _ = write!(stream, "HTTP/1.1 {head}\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(&body);
                if hangs {
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(20));
                        drop(stream);
                    });
                }
            }
        });
        (url, asked)
    }

    fn ask(url: &str) -> impl Fn() -> Request + Send + Sync + 'static {
        let (agent, url) = (ureq::Agent::config_builder().proxy(None).http_status_as_error(false).build().new_agent(), url.to_string());
        move || agent.get(&url)
    }

    fn file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("orbiters-transfer-{name}-{}", std::process::id()))
    }

    const BODY: &[u8] = b"the whole of the file, as it was shared";

    fn got(name: &str, answers: Vec<(String, Vec<u8>, bool)>) -> (Result<Vec<u8>, Ended>, Vec<String>, Option<Kept>, Vec<u64>) {
        let (url, asked) = server(answers);
        let (to, mut kept, mut came) = (file(name), None, Vec::new());
        let r = fetch(ask(&url), &to, Some(&mut kept), &AtomicBool::new(false), &mut |n, _| came.push(n)).map(|()| std::fs::read(&to).unwrap());
        let _ = std::fs::remove_file(&to);
        let asked = asked.locked().clone();
        (r, asked, kept, came)
    }

    fn head(from: usize, status: &str) -> String {
        let n = BODY.len();
        format!("{status}\r\nETag: \"v1\"\r\nContent-Range: bytes {from}-{}/{n}\r\nContent-Length: {}", n - 1, n - from)
    }

    #[test]
    fn a_cut_download_goes_on_where_it_was() {
        let (r, asked, kept, came) = got("cut", vec![(head(0, "200 OK"), BODY[..9].to_vec(), false), (head(9, "206 Partial Content"), BODY[9..].to_vec(), false)]);
        assert_eq!(r.unwrap(), BODY);
        assert_eq!(asked[1], "range: bytes=9-if-range: \"v1\"");
        assert!(kept.is_none() && came.windows(2).all(|w| w[0] <= w[1]), "its place is kept: {came:?}");
    }

    #[test]
    fn a_silent_line_is_given_up_for_another() {
        let (r, asked, ..) = got("silent", vec![(head(0, "200 OK"), BODY[..9].to_vec(), true), (head(9, "206 Partial Content"), BODY[9..].to_vec(), false)]);
        assert_eq!((r.unwrap().as_slice(), asked.len()), (BODY, 2));
    }

    #[test]
    fn a_server_that_cannot_go_on_begins_it_anew() {
        let whole = || (head(0, "200 OK"), BODY.to_vec(), false);
        assert_eq!(got("anew", vec![(head(0, "200 OK"), BODY[..9].to_vec(), false), whole()]).0.unwrap(), BODY);
        // Another part than the one asked for, or none of it.
        assert_eq!(got("other", vec![(head(0, "200 OK"), BODY[..9].to_vec(), false), (head(4, "206 Partial Content"), BODY[4..].to_vec(), false), whole()]).0.unwrap(), BODY);
        assert_eq!(got("none", vec![(head(0, "200 OK"), BODY[..9].to_vec(), false), ("416 Range Not Satisfiable\r\nContent-Length: 0".into(), Vec::new(), false), whole()]).0.unwrap(), BODY);
        // A size that was not told.
        assert_eq!(got("unknown", vec![("200 OK".into(), BODY.to_vec(), false)]).0.unwrap(), BODY);
    }

    #[test]
    fn a_lost_line_keeps_what_came_for_the_next_try() {
        let (url, _) = server(vec![(head(0, "200 OK"), BODY[..9].to_vec(), false)]);
        let (to, mut kept) = (file("lost"), None);
        let said = fetch(ask(&url), &to, Some(&mut kept), &AtomicBool::new(false), &mut |_, _| {}).unwrap_err();
        assert!(matches!(said, Ended::Lost { kept: true }), "{said:?}");
        let (url, asked) = server(vec![(head(9, "206 Partial Content"), BODY[9..].to_vec(), false)]);
        let mut first = None;
        fetch(ask(&url), &to, Some(&mut kept), &AtomicBool::new(false), &mut |n, _| { first.get_or_insert(n); }).unwrap();
        assert_eq!((std::fs::read(&to).unwrap().as_slice(), first, asked.locked().len()), (BODY, Some(9), 1));
        let _ = std::fs::remove_file(&to);
        // Refused: at once, with the server's words.
        let (r, asked, ..) = got("refused", vec![("403 Forbidden\r\nContent-Length: 33".into(), br#"{"message":"It is not shared now"}"#[..33].to_vec(), false)]);
        assert!(matches!(r, Err(Ended::Refused(_))) && asked.len() == 1);
    }

    #[test]
    fn told_to_stop_it_stops_whatever_the_line_does() {
        let (url, _) = server(vec![(head(0, "200 OK"), BODY[..9].to_vec(), true)]);
        let (to, stop) = (file("stop"), AtomicBool::new(false));
        let started = Instant::now();
        let r = fetch(ask(&url), &to, None, &stop, &mut |_, _| stop.store(true, Ordering::Relaxed));
        assert!(matches!(r, Err(Ended::Stopped)) && started.elapsed() < Duration::from_millis(900), "{:?}", started.elapsed());
        let _ = std::fs::remove_file(&to);
    }
}
