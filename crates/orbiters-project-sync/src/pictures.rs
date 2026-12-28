//! The sharp picture of a project of another computer. The catalogue carries a very small one; this one is asked for by itself, only
//! for what is on screen, and named after the small one: a project whose picture changed has another small one, so another name.
//! A computer answers only for a small picture it lists now. What came is kept in [`folder`], for the window to read.
use super::*;
use orbiters_link::wire::PROJECT_PICTURE;
pub use orbiters_pictures::Id;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::SystemTime;
use worker::Exchange;

/// The widest place one is drawn in is the panel, 380 points: 760 pixels on a screen of twice the density.
const WIDE: u32 = 800;
const HIGH: u32 = 1200;
const MOST_BYTES: usize = 256 * 1024;
const MOST_SIDE: u32 = 1280;
/// A picture as it lies in a project.
const MOST_SOURCE: u64 = 8 << 20;
/// Asked for at once by a window.
const ASKED: usize = 64;
const KEPT_BYTES: u64 = 64 << 20;
const KEPT_FILES: usize = 1000;
const KEPT_FOR: Duration = Duration::from_secs(60 * 86_400);
const DAY: Duration = Duration::from_secs(86_400);
/// Until a computer is asked again: one that does not know the question, one that has no such picture, one that was busy.
const OLDER: Duration = Duration::from_secs(3600);
const NOTHING: Duration = Duration::from_secs(600);
const LATER: Duration = Duration::from_secs(15);
/// Between two pictures that leave beside a game.
const GENTLY: Duration = Duration::from_millis(200);

pub const FOLDER: &str = "project-covers";
/// (Named here for the window and Quick clean alike.)
pub fn folder() -> PathBuf {
    orbiters_core::paths::cache_dir().join(FOLDER)
}

/// The name of the sharp picture that goes with this small one (as the catalogue has it).
pub fn name(cover: &str) -> Id {
    *blake3::hash(cover.as_bytes()).as_bytes()
}

/// Where the small picture of a project was made from.
#[derive(Clone)]
pub struct Source {
    pub path: PathBuf,
    pub stamp: FileStamp,
    /// One the app keeps, at the size its own cards show: it leaves as it is, beside a game too.
    pub kept: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Asks {
    pub project: String,
    pub picture: Id,
}
#[derive(Serialize, Deserialize)]
pub(crate) enum Answer {
    Picture(Vec<u8>),
    Later,
    Nothing,
}

#[derive(Default)]
pub(crate) struct Pictures {
    sources: Mutex<HashMap<Id, Source>>,
    sending: AtomicUsize,
    wants: Mutex<Wants>,
    came: AtomicU64,
    /// The questions it got, and those it sent.
    #[cfg(test)]
    pub asked: AtomicUsize,
}
#[cfg(test)]
impl Pictures {
    pub fn fetching(&self) -> bool {
        self.wants.locked().running
    }
}
#[derive(Default)]
struct Wants {
    list: Vec<Id>,
    running: bool,
    wait: HashMap<Id, Instant>,
    older: HashMap<DeviceId, Instant>,
}

/// A picture that came, read whole within its limits: never larger than one of these is, whatever it says of itself.
pub fn read(bytes: &[u8]) -> Option<image::RgbImage> {
    if bytes.len() > MOST_BYTES {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(MOST_SIDE), Some(MOST_SIDE), Some(16 << 20));
    reader.limits(limits);
    Some(reader.decode().ok()?.to_rgb8())
}

fn make(source: &Source) -> Option<Vec<u8>> {
    if source.path.ancestors().any(fsx::is_link) || source.path.metadata().ok()?.len() > MOST_SOURCE {
        return None;
    }
    let bytes = fs::read(&source.path).ok()?;
    if source.kept && read(&bytes).is_some() {
        return Some(bytes);
    }
    let mut reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(32 << 20);
    reader.limits(limits);
    let mut picture = reader.decode().ok()?;
    if picture.width() > WIDE || picture.height() > HIGH {
        picture = picture.resize(WIDE, HIGH, image::imageops::FilterType::CatmullRom);
    }
    let rgb = picture.to_rgb8();
    [88, 70, 50].into_iter().find_map(|quality| {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(&rgb).ok()?;
        (out.len() <= MOST_BYTES).then_some(out)
    })
}

fn of(device: &str) -> String {
    orbiters_pictures::hex(blake3::hash(device.as_bytes()).as_bytes())[..16].to_owned()
}
/// The pictures kept in `folder`: their names, whose they are, and where.
fn kept(folder: &Path) -> Vec<(String, String, PathBuf)> {
    let parts = |path: PathBuf| {
        let mut parts = path.file_name()?.to_str()?.split('.').map(str::to_owned);
        let (name, from, last) = (parts.next()?, parts.next()?, parts.next()?);
        (name.len() == 64 && from.len() == 16 && last == "jpg" && parts.next().is_none()).then_some((name, from, path))
    };
    // Led into a folder of Creator Companion's, it holds nothing of ours.
    if orbiters_projects::may_write(folder).is_err() {
        return Vec::new();
    }
    fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| parts(e.path())).collect()
}
/// Those of these pictures that are kept, read. One that cannot be read goes, and is asked for again.
pub fn load(folder: &Path, names: &[Id]) -> Vec<(Id, image::RgbImage)> {
    let kept: HashMap<String, PathBuf> = kept(folder).into_iter().map(|(name, _, path)| (name, path)).collect();
    let mut found = Vec::new();
    for name in names {
        let Some(path) = kept.get(&orbiters_pictures::hex(name)) else { continue };
        let Ok(meta) = path.symlink_metadata() else { continue };
        let bytes = (meta.is_file() && meta.len() <= MOST_BYTES as u64).then(|| fs::read(path).ok()).flatten();
        let Some(picture) = bytes.and_then(|b| read(&b)) else {
            let _ = fs::remove_file(path);
            continue;
        };
        if meta.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|old| old > DAY) {
            let _ = fs::File::options().write(true).open(path).and_then(|f| f.set_modified(SystemTime::now()));
        }
        found.push((*name, picture));
    }
    found
}
/// Those of other computers than these go: one was removed, or nothing is shared any more.
pub fn keep_only_from(folder: &Path, devices: &[String]) {
    let devices: Vec<String> = devices.iter().map(|d| of(d)).collect();
    for (_, from, path) in kept(folder) {
        if !devices.contains(&from) {
            let _ = fs::remove_file(path);
        }
    }
}
fn tidy(folder: &Path) {
    for e in fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).unwrap_or_default();
        if old > KEPT_FOR {
            let _ = fs::remove_file(e.path());
        }
    }
    orbiters_core::trim_folder(folder, KEPT_FILES, KEPT_BYTES);
}

struct Sending<'a>(&'a AtomicUsize);
impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Exchange {
    pub(crate) fn picture_handler(&self, h: Handlers) -> Handlers {
        let (server, guard) = (self.clone(), self.clone());
        h.on_request(PROJECT_PICTURE, move |from, body| {
            let server = server.clone();
            async move {
                tokio::task::spawn_blocking(move || {
                    discovery::low_priority();
                    server.give(from, &body).and_then(|a| Ok(postcard::to_stdvec(&a)?))
                })
                .await
                .map_err(|_| "unavailable".to_owned())?
                .map(Into::into)
                .map_err(|_| "unavailable".to_owned())
            }
        })
        .guard(PROJECT_PICTURE, move || guard.service().is_some_and(|s| s.shares()))
    }

    fn give(&self, from: DeviceId, bytes: &[u8]) -> Result<Answer> {
        let data = self.service().filter(|s| s.shares_with(from)).ok_or(Reason::Offline)?;
        let ask: Asks = postcard::from_bytes(bytes)?;
        let p = &data.pictures;
        #[cfg(test)]
        p.asked.fetch_add(1, Ordering::Relaxed);
        if !data.ready.load(Ordering::Acquire) {
            return Ok(Answer::Later);
        }
        let listed = data.published.locked().cards(&peer(from)).iter().any(|c| c.id == ask.project && !c.cover.is_empty() && name(&c.cover) == ask.picture);
        let Some(source) = p.sources.locked().get(&ask.picture).filter(|_| listed).cloned() else { return Ok(Answer::Nothing) };
        let playing = (data.host.playing)();
        let before = p.sending.fetch_add(1, Ordering::AcqRel);
        let _sending = Sending(&p.sending);
        let answer = if before >= if playing { 1 } else { 2 } || playing && (!source.kept || (data.host.busy)()) {
            Answer::Later
        } else {
            if playing {
                std::thread::sleep(GENTLY);
            }
            // (Changed since the catalogue was made: the next one has its new small picture.)
            let same = || scan::stamp(&source.path).is_ok_and(|s| s == source.stamp);
            if !same() {
                Answer::Later
            } else {
                match make(&source) {
                    Some(_) if !same() => Answer::Later,
                    Some(picture) => Answer::Picture(picture),
                    None => Answer::Nothing,
                }
            }
        };
        if !data.shares_with(from) {
            return Err(Reason::Offline);
        }
        Ok(answer)
    }

    /// The pictures a window shows now and has only small, the most wanted first. Those of before are not wanted any more.
    pub fn want_pictures(&self, mut names: Vec<Id>) {
        let Some(data) = self.service() else { return };
        names.truncate(ASKED);
        {
            let mut wants = data.pictures.wants.locked();
            wants.list = names;
            if wants.running || wants.list.is_empty() {
                return;
            }
            wants.running = true;
        }
        let (ex, of) = (self.clone(), data.clone());
        let started = std::thread::Builder::new().name("device-project-pictures".into()).spawn(move || {
            discovery::low_priority();
            // (The one that finds nothing more to do says so itself, under the lock of a new list.)
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ex.fetch_pictures(&of)));
            if !matches!(done, Ok(true)) {
                of.pictures.wants.locked().running = false;
            }
        });
        if started.is_err() {
            data.pictures.wants.locked().running = false;
        }
    }

    /// How many pictures came since the start: another number, and a window looks again.
    pub fn pictures(&self) -> u64 {
        self.service().map_or(0, |s| s.pictures.came.load(Ordering::Acquire))
    }

    /// Whether it ended because nothing more is wanted.
    fn fetch_pictures(&self, data: &worker::Service) -> bool {
        let folder = &data.host.pictures;
        let mut have: HashSet<String> = kept(folder).into_iter().map(|k| k.0).collect();
        let (mut some, mut all) = (false, false);
        while data.active() {
            let Some((picture, project, to)) = data.next_picture(&have) else {
                all = true;
                break;
            };
            let hex = orbiters_pictures::hex(&picture);
            #[cfg(test)]
            data.pictures.asked.fetch_add(1, Ordering::Relaxed);
            let asked = postcard::to_stdvec(&Asks { project, picture }).map_err(Reason::from).and_then(|b| self.request(to, PROJECT_PICTURE, &b));
            let wait = match asked.and_then(|b| Ok(postcard::from_bytes(&b)?)) {
                Ok(Answer::Picture(bytes)) if read(&bytes).is_some() => {
                    let path = folder.join(format!("{hex}.{}.jpg", of(&peer(to))));
                    let done =
                        orbiters_projects::may_write(folder).and_then(|_| fs::create_dir_all(folder)).and_then(|_| orbiters_core::write_atomic(&path, &bytes));
                    // Removed, or no longer shared, while it came: it does not stay.
                    if !data.shares_with(to) {
                        let _ = fs::remove_file(path);
                        break;
                    }
                    if done.is_ok() {
                        have.insert(hex);
                        some = true;
                        data.pictures.came.fetch_add(1, Ordering::AcqRel);
                        (data.host.picture_came)();
                        continue;
                    }
                    NOTHING
                }
                Ok(Answer::Picture(_)) | Ok(Answer::Nothing) | Err(Reason::Invalid) => NOTHING,
                Err(Reason::Update) => {
                    data.pictures.wants.locked().older.insert(to, Instant::now() + OLDER);
                    continue;
                }
                Ok(Answer::Later) | Err(_) => LATER,
            };
            let mut wants = data.pictures.wants.locked();
            if wants.wait.len() >= 1024 {
                wants.wait.clear();
            }
            wants.wait.insert(picture, Instant::now() + wait);
        }
        if some {
            tidy(folder);
        }
        all
    }
}

impl worker::Service {
    /// What the small pictures of the catalogue were made from.
    pub(crate) fn picture_sources(&self, list: &[Local]) {
        *self.pictures.sources.locked() = list.iter().filter_map(|l| Some((name(&l.cover_jpeg), l.picture.clone()?))).collect();
    }

    fn next_picture(&self, have: &HashSet<String>) -> Option<(Id, String, DeviceId)> {
        let peers: Vec<_> = self.roster().into_iter().map(|d| (peer(d), d, self.shares_with(d))).collect();
        let mut from: HashMap<Id, Vec<(String, DeviceId)>> = HashMap::new();
        for (key, cover) in self.covers() {
            if let Some((_, d, true)) = peers.iter().find(|p| p.0 == key.device) {
                from.entry(name(&cover)).or_default().push((key.id, *d));
            }
        }
        let now = Instant::now();
        let mut wants = self.pictures.wants.locked();
        // One that was away may have come back as a newer version.
        wants.older.retain(|d, until| *until > now && peers.iter().any(|p| p.1 == *d && p.2));
        let next = wants.list.iter().filter(|n| !have.contains(&orbiters_pictures::hex(*n)) && wants.wait.get(*n).is_none_or(|t| *t <= now)).find_map(|n| {
            let (project, d) = from.get(n)?.iter().find(|(_, d)| !wants.older.contains_key(d))?;
            Some((*n, project.clone(), *d))
        });
        // (Under the same lock as a new list: one that comes now starts another round.)
        wants.running = next.is_some();
        next
    }
}
