//! Both directions use the same pull protocol. Only the publisher chooses a
//! source file. Each receiver validates its entire list before opening a file.
use super::*;
use orbiters_core::{
    bundle,
    contracts::{
        frame_record::{record_flags as flags, FrameRecord, RECORD_SIZE},
        manifest::SessionManifest,
        performance::SKELETON_FILE,
    },
    picture,
};
use std::io::{Read, Seek, SeekFrom, Write};

pub const DEFAULT_STEPS: u32 = 3000;
pub const CHUNK: usize = 768 << 10;
pub const SMALL: usize = 128 << 10;
/// The least asked for at once, on the slowest line that is still one.
pub const PIECE_MIN: usize = 16 << 10;
pub const PLAY_RATE: u64 = 10 << 20;
const PAGE: usize = 256;
const INPUT_CAP: u64 = 64 << 30;
const RESULT_CAP: u64 = 2 << 30;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Part {
    Input,
    First,
    Result,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    band: bool,
    remove: bool,
    faces: bool,
    eye: Option<f32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct List {
    pub part: Part,
    pub settings: Settings,
    pub files: Vec<FileRef>,
}
#[derive(Serialize, Deserialize)]
pub struct Page {
    pub key: Key,
    pub part: Part,
    pub hash: Id,
    pub settings: Settings,
    pub files: Vec<FileRef>,
    pub more: bool,
}
#[derive(Clone)]
pub struct Source {
    pub root: PathBuf,
    pub list: Arc<List>,
    pub hash: Id,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub file: u32,
    pub offset: u64,
    pub len: u32,
}

fn numbered(name: &str, dir: &str, ext: &str) -> bool {
    name.strip_prefix(dir)
        .and_then(|s| s.strip_prefix('/'))
        .and_then(|s| s.strip_suffix(ext))
        .is_some_and(|s| s.parse::<i32>().is_ok_and(|n| n >= 0 && format!("{n:06}") == s))
}
fn allowed(part: Part, name: &str) -> Option<u64> {
    match part {
        Part::Input if matches!(name, "frames.bin" | SKELETON_FILE) => Some(256 << 20),
        Part::Input if numbered(name, "keyframes", ".qoi") || numbered(name, "depth", ".d16") => Some(256 << 20),
        Part::First | Part::Result if name == rec::PLY_FILE => Some(1 << 30),
        Part::First | Part::Result if name == rec::SKY_FILE => Some(64 << 20),
        Part::First if name == rec::FIRST_FILE => Some(4096),
        Part::Result if name == rec::REPORT_FILE => Some(1 << 20),
        Part::Result if name == rec::PREVIEW_FILE || numbered(name, rec::HELD_OUT_DIR, ".qoi") => Some(64 << 20),
        _ => None,
    }
}
fn plain(root: &Path, path: &Path) -> bool {
    !fsx::is_link(root) && path.ancestors().take_while(|p| *p != root).all(|p| !fsx::is_link(p))
}
// Pace local reads on whichever computer plays. Limit disk bursts even when
// rechecking the original capture before publishing a first or final view.
struct Reader<'a> {
    file: fs::File,
    gate: Option<&'a Gate<'a>>,
}
impl Read for Reader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(gate) = self.gate.filter(|gate| gate.gentle()) else {
            return self.file.read(buf);
        };
        let limit = buf.len().min(SMALL);
        let n = self.file.read(&mut buf[..limit])?;
        if n != 0 {
            gate.pace_read(n);
        }
        Ok(n)
    }
}
fn hash(path: &Path, stop: &dyn Fn() -> bool, gate: Option<&Gate>) -> Result<Id> {
    let reader = Reader { file: fs::File::open(path)?, gate };
    fsx::hash_reader_stop(reader, stop)?.ok_or(Reason::Stopped)
}
fn references(root: &Path, stop: &dyn Fn() -> bool, gate: Option<&Gate>) -> Result<Vec<String>> {
    if !plain(root, &root.join("frames.bin")) || root.join("frames.bin").metadata()?.len() > 256 << 20 {
        return Err(Reason::Invalid);
    }
    let mut names = vec!["frames.bin".to_owned()];
    // Same handling of damaged and incomplete records as bundle::read_records.
    let mut records = Reader { file: fs::File::open(root.join("frames.bin"))?, gate };
    let mut left = records.file.metadata()?.len() as usize / RECORD_SIZE * RECORD_SIZE;
    let mut buf = vec![0; SMALL / RECORD_SIZE * RECORD_SIZE];
    while left != 0 {
        if stop() {
            return Err(Reason::Stopped);
        }
        let n = left.min(buf.len());
        records.read_exact(&mut buf[..n])?;
        left -= n;
        for r in buf[..n].as_chunks::<RECORD_SIZE>().0.iter().filter_map(|b| FrameRecord::from_bytes(b).ok()).filter(|r| r.has(flags::STRIP_OK)) {
            check((1..=16384).contains(&r.width) && (1..=16384).contains(&r.height) && r.width as u64 * r.height as u64 <= 64 << 20)?;
            if r.has(flags::KEYFRAME) && r.keyframe_index >= 0 {
                names.push(format!("keyframes/{}", bundle::keyframe_file(r.keyframe_index)))
            }
            if r.has(flags::DEPTH) && r.depth_index >= 0 {
                names.push(format!("depth/{}", bundle::depth_file(r.depth_index)))
            }
        }
    }
    names.sort();
    names.dedup();
    check(names.len() <= 50000)?;
    Ok(names)
}
impl List {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
    pub fn frames(&self) -> Id {
        self.files.iter().find(|f| f.rel == "frames.bin").map(|f| f.hash).unwrap_or_default()
    }
    pub fn steps(&self) -> u32 {
        (self.files.iter().filter(|f| f.rel.starts_with("keyframes/")).count() as u32 * 100).clamp(DEFAULT_STEPS, 30_000)
    }
    pub fn digest(&self) -> Result<Id> {
        Ok(*blake3::hash(&postcard::to_stdvec(self)?).as_bytes())
    }
    pub fn validate(&self) -> Result<()> {
        check(self.files.len() <= 50000 && self.files.windows(2).all(|w| w[0].rel < w[1].rel))?;
        for f in &self.files {
            check(f.size > 0 && f.size <= allowed(self.part, &f.rel).ok_or(Reason::Invalid)?)?;
        }
        let has = |name: &str| self.files.iter().any(|f| f.rel == name);
        match self.part {
            Part::Input => check(
                self.bytes() <= INPUT_CAP
                    && has("frames.bin")
                    && self.files.iter().filter(|f| f.rel.starts_with("keyframes/")).count() >= 2
                    && self.settings.eye.is_none_or(|n| n.is_finite() && (0.05..50.).contains(&n))
                    && (!has(SKELETON_FILE) || self.settings.remove || self.settings.faces),
            ),
            Part::First => check(self.bytes() <= RESULT_CAP && has(rec::FIRST_FILE) && has(rec::PLY_FILE)),
            Part::Result => check(self.bytes() <= RESULT_CAP && has(rec::REPORT_FILE) && has(rec::PLY_FILE) && has(rec::PREVIEW_FILE)),
        }
    }
    /// During play an offer can use names and lengths. It cannot touch
    /// image bytes, compute a digest or start a probe.
    pub fn sizes(root: &Path) -> Result<Self> {
        let mut files = vec![];
        for name in ["keyframes", "depth"] {
            let folder = root.join(name);
            if fsx::is_link(&folder) {
                return Err(Reason::Invalid);
            }
            if !folder.is_dir() {
                continue;
            }
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let rel = format!("{name}/{}", entry.file_name().to_string_lossy());
                if allowed(Part::Input, &rel).is_some() && entry.file_type()?.is_file() {
                    files.push(FileRef { rel, size: entry.metadata()?.len(), hash: [0; 32] });
                    check(files.len() <= 50000)?;
                }
            }
        }
        Ok(Self { part: Part::Input, settings: Settings::default(), files })
    }
    pub fn input(root: &Path, stop: &dyn Fn() -> bool) -> Result<Self> {
        Self::read_input(root, stop, None)
    }
    pub fn input_gated(root: &Path, gate: &Gate) -> Result<Self> {
        Self::read_input(root, &|| gate.stopped(), Some(gate))
    }
    fn read_input(root: &Path, stop: &dyn Fn() -> bool, gate: Option<&Gate>) -> Result<Self> {
        if stop() {
            return Err(Reason::Stopped);
        }
        for name in ["manifest.json", picture::FILE, picture::WEARER_FILE] {
            check(!fsx::is_link(&root.join(name)))?;
        }
        let manifest = bundle::read_manifest(root).map_err(|_| Reason::Changed)?;
        let mut names = references(root, stop, gate)?;
        let remove = picture::wearer_goes(root);
        let faces = picture::Picture::trains_faces(root);
        let mut eye = None;
        if (remove || faces) && root.join(SKELETON_FILE).is_file() {
            names.push(SKELETON_FILE.into());
            eye = orbiters_core::measured::eye_height(root, None).filter(|n| (0.05..50.).contains(n));
        }
        let settings = Settings { remove, faces, band: manifest.performance.skeleton_frames > 0, eye };
        Self::collect(root, Part::Input, settings, names, stop, gate)
    }
    pub fn output(root: &Path, part: Part, stop: &dyn Fn() -> bool, gate: Option<&Gate>) -> Result<Self> {
        let mut names = vec![rec::PLY_FILE.to_owned(), rec::SKY_FILE.to_owned()];
        if part == Part::First {
            names.push(rec::FIRST_FILE.into())
        } else {
            names.extend([rec::REPORT_FILE.into(), rec::PREVIEW_FILE.into()]);
            let held = root.join(rec::HELD_OUT_DIR);
            if held.try_exists()? {
                check(!fsx::is_link(&held))?;
                for entry in fs::read_dir(held)? {
                    let rel = format!("{}/{}", rec::HELD_OUT_DIR, entry?.file_name().to_string_lossy());
                    if allowed(part, &rel).is_some() {
                        names.push(rel)
                    }
                }
            }
        }
        Self::collect(root, part, Settings::default(), names, stop, gate)
    }
    fn collect(root: &Path, part: Part, settings: Settings, names: Vec<String>, stop: &dyn Fn() -> bool, gate: Option<&Gate>) -> Result<Self> {
        let mut files = Vec::new();
        for rel in names {
            if stop() {
                return Err(Reason::Stopped);
            }
            let path = root.join(&rel);
            check(plain(root, &path))?;
            if !path.try_exists()? {
                continue;
            }
            let meta = path.metadata()?;
            check(meta.is_file() && meta.len() <= allowed(part, &rel).ok_or(Reason::Invalid)?)?;
            let hash = hash(&path, stop, gate)?;
            files.push(FileRef { rel, size: meta.len(), hash });
        }
        let list = Self { part, settings, files: Manifest::of(files).files };
        list.validate()?;
        Ok(list)
    }
    pub fn prepare(&self, root: &Path, stop: &dyn Fn() -> bool, gate: Option<&Gate>) -> Result<()> {
        let names = references(root, stop, gate)?;
        check(self.files.iter().all(|f| f.rel == SKELETON_FILE || names.binary_search(&f.rel).is_ok()))?;
        // Never send the actual manifest (world, people, video, notes), OSC
        // history or parameter table. Recreate exactly the inputs read by prepare.
        let mut m = SessionManifest::new(orbiters_pictures::hex(&self.digest()?), String::new(), "");
        m.performance.skeleton_frames = u64::from(self.settings.band);
        let write = |name: &str, v: serde_json::Value| fsx::write_atomic(&root.join(name), v.to_string().as_bytes());
        write("manifest.json", serde_json::json!(m))?;
        write(picture::WEARER_FILE, serde_json::json!({"take_out":self.settings.remove}))?;
        let mut picture = picture::Picture::default();
        picture.mode = if self.settings.faces { orbiters_core::settings::PictureMode::People } else { orbiters_core::settings::PictureMode::World };
        write(picture::FILE, serde_json::json!(picture))?;
        if let Some(h) = self.settings.eye {
            write(orbiters_core::measured::FILE, serde_json::json!({"eye_heights":[[0,h]]}))?
        }
        Ok(())
    }
}
/// What the files a list is made from look like: names, lengths and times, none read. All that lies directly in the capture, for
/// the small files beside the frames that change what is made of them.
pub fn stamp(root: &Path) -> Option<Id> {
    let mut files = vec![];
    for name in ["", "keyframes", "depth"] {
        for entry in fs::read_dir(root.join(name)).into_iter().flatten() {
            let entry = entry.ok()?;
            let m = entry.metadata().ok()?;
            if !m.is_dir() {
                files.push((name, entry.file_name().to_string_lossy().into_owned(), m.len(), fsx::mtime_ns(&m)));
            }
        }
    }
    files.sort();
    Some(*blake3::hash(&postcard::to_stdvec(&files).ok()?).as_bytes())
}
impl Source {
    pub fn new(root: PathBuf, list: List) -> Result<Self> {
        Ok(Self { root, hash: list.digest()?, list: Arc::new(list) })
    }
    pub fn page(&self, key: Key, offset: u32) -> Result<Page> {
        let start = offset as usize;
        let end = (start + PAGE).min(self.list.files.len());
        check(start < end)?;
        Ok(Page {
            key,
            part: self.list.part,
            hash: self.hash,
            settings: self.list.settings.clone(),
            files: self.list.files[start..end].to_vec(),
            more: end < self.list.files.len(),
        })
    }
    pub fn read(&self, r: Range) -> Result<Vec<u8>> {
        let f = self.list.files.get(r.file as usize).ok_or(Reason::Invalid)?;
        let path = self.root.join(&f.rel);
        check(r.offset < f.size)?;
        // It was there, with this length, when it was listed.
        let same = plain(&self.root, &path) && path.metadata().map_or_else(|e| e.kind() != std::io::ErrorKind::NotFound, |m| m.is_file() && m.len() == f.size);
        if !same {
            return Err(Reason::Changed);
        }
        let mut file = fs::File::open(&path)?;
        file.seek(SeekFrom::Start(r.offset))?;
        check(r.len > 0 && r.len as usize <= CHUNK && r.len as u64 <= f.size - r.offset)?;
        let mut out = vec![0; r.len as usize];
        file.read_exact(&mut out)?;
        Ok(out)
    }
}

pub struct Pull<'a> {
    pub service: &'a Service,
    pub device: DeviceId,
    pub key: Key,
    pub part: Part,
    pub role: Role,
    pub stop: &'a dyn Fn() -> bool,
}
/// Recheck the local policy on every chunk, including during hashes and
/// copies. A peer can withhold a range immediately. Check its policy during
/// long disk-only stretches too, without an RPC per disk read.
pub struct Gate<'a> {
    service: &'a Service,
    pub peer: Option<DeviceId>,
    pub stop: &'a dyn Fn() -> bool,
    pub role: Role,
    checked: std::cell::Cell<Option<Instant>>,
    next_read: std::cell::Cell<Option<Instant>>,
}
#[derive(Clone, Copy)]
pub enum Role {
    Sender(bool),
    Helper(Key),
}
impl<'a> Gate<'a> {
    pub fn new(service: &'a Service, peer: Option<DeviceId>, stop: &'a dyn Fn() -> bool, role: Role) -> Self {
        Self { service, peer, stop, role, checked: Default::default(), next_read: Default::default() }
    }
    pub fn held(&self) -> bool {
        match self.role {
            Role::Sender(pressed) => self.service.sender_held(pressed),
            Role::Helper(_) => self.service.host.queue.transfer_held() || self.service.host.queue.capacity().battery,
        }
    }
    fn gentle(&self) -> bool {
        !matches!(self.role, Role::Sender(false)) && self.service.host.queue.activity().0
    }
    /// Between two chunks of a copy that reads by itself: `stopped`, and that chunk paid for.
    fn paced(&self) -> bool {
        self.pay();
        self.stopped()
    }
    pub fn pay(&self) {
        if self.gentle() {
            self.pace_read(1 << 20)
        }
    }
    // Pace the whole pass, including many small files. A utility thread's
    // short sleep can last much longer than requested. Count that time too,
    // with at most one short burst of credit and no credit for idle time.
    fn pace_read(&self, bytes: usize) {
        let now = Instant::now();
        let base = self.next_read.get().filter(|t| now.saturating_duration_since(*t) < Duration::from_millis(16)).unwrap_or(now);
        let next = base + Duration::from_secs_f64(bytes as f64 / (64 << 20) as f64);
        self.next_read.set(Some(next));
        let delay = next.saturating_duration_since(now);
        // Yield at most a MiB apart, while still checking policy on every
        // small read. Even sched_yield can cost tens of ms at utility QoS.
        if delay >= Duration::from_millis(15) {
            thread::sleep(delay);
        }
    }
    pub fn image(&self, path: &Path) -> Result<Vec<u8>> {
        let file = fs::File::open(path)?;
        let len = file.metadata()?.len();
        check(len <= 64 << 20)?;
        let mut reader = Reader { file, gate: Some(self) };
        let mut data = Vec::with_capacity(len as usize);
        let mut buf = vec![0; SMALL];
        while data.len() < len as usize {
            if self.stopped() {
                return Err(Reason::Offline);
            }
            let n = (len as usize - data.len()).min(SMALL);
            reader.read_exact(&mut buf[..n])?;
            data.extend_from_slice(&buf[..n]);
        }
        Ok(data)
    }
    /// What it means that work behind this gate ended with `e`: `Stopped` is only what `stop` says. A gate closes for a call without an
    /// answer too, and that is a lost line.
    pub fn told(&self, e: Reason) -> Reason {
        if e == Reason::Stopped && !(self.stop)() {
            Reason::Offline
        } else {
            e
        }
    }
    pub fn stopped(&self) -> bool {
        loop {
            if (self.stop)() {
                return true;
            }
            if !self.held() {
                if let Some(d) = self.peer {
                    if self.checked.get().is_none_or(|t| t.elapsed() >= Duration::from_millis(250)) {
                        let ask = match self.role {
                            Role::Helper(key) => Ask::ReadyFor(key),
                            Role::Sender(_) => Ask::Ready,
                        };
                        match self.service.call(d, ask) {
                            Ok(Answer::Ready(true)) => self.checked.set(Some(Instant::now())),
                            Ok(Answer::Ready(false)) => {
                                thread::sleep(Duration::from_millis(100));
                                continue;
                            }
                            _ => return true,
                        }
                    }
                }
                return false;
            }
            thread::sleep(Duration::from_millis(100))
        }
    }
}
impl Pull<'_> {
    pub fn list(&self, hash: Id) -> Result<List> {
        let mut list = List { part: self.part, settings: Settings::default(), files: vec![] };
        loop {
            let Answer::Page(p) = self.service.call(self.device, Ask::Page(self.key, self.part, list.files.len() as u32))? else { return Err(Reason::Invalid) };
            check(
                p.key == self.key
                    && p.part == self.part
                    && p.hash == hash
                    && p.files.len() <= PAGE
                    && !p.files.is_empty()
                    && (!p.more || p.files.len() == PAGE),
            )?;
            check(p.files.iter().all(|f| f.rel.len() <= 64))?;
            list.settings = p.settings;
            list.files.extend(p.files);
            check(list.files.len() <= 50000)?;
            if !p.more {
                break;
            }
        }
        list.validate()?;
        check(list.digest()? == hash)?;
        Ok(list)
    }
    pub fn fetch(&self, root: &Path, list: &List, tick: impl FnMut(u64)) -> Result<()> {
        let gate = Gate::new(self.service, Some(self.device), self.stop, self.role);
        self.fetch_gated(root, list, tick, &gate).map_err(|e| gate.told(e))
    }
    fn fetch_gated(&self, root: &Path, list: &List, mut tick: impl FnMut(u64), gate: &Gate) -> Result<()> {
        let stop = || gate.stopped();
        if stop() {
            return Err(Reason::Offline);
        }
        check(!fsx::is_link(root))?;
        fs::create_dir_all(root)?;
        let mut missing = list.bytes();
        for f in &list.files {
            let path = root.join(&f.rel);
            check(plain(root, &path))?;
            if path.try_exists()? {
                let m = path.metadata()?;
                check(m.is_file() && m.len() <= f.size)?;
                missing -= m.len();
            }
        }
        let host = &self.service.host;
        let reserve = if self.part == Part::Input { 2 << 30 } else { 256 << 20 };
        if (host.free)(root).ok_or(Reason::DiskHere)? < missing + reserve + list.files.len() as u64 * 4096 {
            return Err(Reason::NoSpaceHere);
        }
        let copy = if self.part == Part::Input { (host.copy)(&list.frames(), &|| gate.paced()) } else { None };
        let mut transferred = 0;
        for (i, f) in list.files.iter().enumerate() {
            if stop() {
                return Err(Reason::Stopped);
            }
            let path = root.join(&f.rel);
            fs::create_dir_all(path.parent().unwrap())?;
            check(plain(root, &path))?;
            if !path.try_exists()? {
                if let Some(base) = copy.as_ref() {
                    let src = base.join(&f.rel);
                    if plain(base, &src)
                        && src.metadata().is_ok_and(|m| m.is_file() && m.len() == f.size)
                        && hash(&src, &stop, Some(gate)).is_ok_and(|h| h == f.hash)
                    {
                        if !fsx::copy_new_staged(&src, &path, &|| gate.paced())? {
                            return Err(Reason::Stopped);
                        }
                    }
                }
            }
            let mut retry = false;
            loop {
                let mut out = fs::OpenOptions::new().append(true).create(true).open(&path)?;
                let mut offset = out.metadata()?.len();
                check(offset <= f.size)?;
                let partial = offset > 0 && offset < f.size;
                while offset < f.size {
                    if stop() {
                        return Err(Reason::Stopped);
                    }
                    let limit = if gate.gentle() { SMALL } else { CHUNK };
                    let mut len = 0;
                    let data = self.service.piece(
                        self.device,
                        &mut |n| {
                            len = n;
                            Ask::Bytes(self.key, self.part, f.hash, Range { file: i as u32, offset, len })
                        },
                        (f.size - offset).min(limit as u64),
                    )?;
                    if data.is_empty() {
                        thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    if stop() {
                        return Err(Reason::Offline);
                    }
                    // The other computer can enter play between two requests.
                    check(data.len() == len as usize || (data.len() == SMALL && len as usize > SMALL))?;
                    out.write_all(&data)?;
                    #[cfg(test)]
                    if offset == 0 && f.size > CHUNK as u64 {
                        crate::tests::interrupt(if self.part == Part::Input { "input" } else { "result" });
                    }
                    transferred += data.len() as u64;
                    offset += data.len() as u64;
                    tick(transferred);
                }
                if self.part != Part::Input {
                    out.sync_all()?
                }
                drop(out);
                if hash(&path, &stop, Some(gate))? != f.hash {
                    fs::remove_file(&path)?;
                    if partial && !retry {
                        retry = true;
                        if (host.free)(root).ok_or(Reason::DiskHere)? < f.size + reserve {
                            return Err(Reason::NoSpaceHere);
                        }
                        continue;
                    }
                    return Err(Reason::Invalid);
                }
                break;
            }
        }
        Ok(())
    }
}

/// Matching is only a hint. Pull still verifies the contents of every file.
#[derive(Default)]
pub struct FrameIndex(BTreeMap<PathBuf, ((owned::FileId, u64, u128), Id)>);
impl FrameIndex {
    pub fn find(&mut self, copies: &orbiters_pictures::place::Copies, id: &Id, stop: &dyn Fn() -> bool) -> Option<PathBuf> {
        let mut found = None;
        copies.visit_until(&mut |c| {
            if stop() {
                return true;
            }
            if c.entry.kind == orbiters_pictures::Kind::Capture && self.frames(&c.path, stop).as_ref() == Some(id) {
                found = Some(c.path);
                return true;
            }
            false
        });
        found
    }
    fn frames(&mut self, dir: &Path, stop: &dyn Fn() -> bool) -> Option<Id> {
        let path = dir.join("frames.bin");
        let stamp = || {
            if !plain(dir, &path) {
                return None;
            }
            let m = path.metadata().ok()?;
            if !m.is_file() || m.len() > 256 << 20 {
                return None;
            }
            Some((owned::id_of(&path).ok()?, m.len(), fsx::mtime_ns(&m)))
        };
        let before = stamp()?;
        if let Some((_, hash)) = self.0.get(&path).filter(|(k, _)| *k == before) {
            return Some(*hash);
        }
        let hash = fsx::hash_file_stop(&path, stop).ok()??;
        if stamp()? != before {
            return None;
        }
        self.0.insert(path, (before, hash));
        Some(hash)
    }
}
