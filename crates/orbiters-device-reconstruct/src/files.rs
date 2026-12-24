//! Both directions use the same pull protocol. Only the publisher chooses a
//! source file. Each receiver validates its entire list before opening a file.
use super::*;
use orbiters_core::{
    bundle,
    contracts::{frame_record::record_flags as flags, manifest::SessionManifest, performance::SKELETON_FILE},
    picture,
};
use std::io::{Read, Seek, SeekFrom, Write};

pub const DEFAULT_STEPS: u32 = 3000;
pub const CHUNK: usize = 768 << 10;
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
fn references(root: &Path) -> Result<Vec<String>> {
    if !plain(root, &root.join("frames.bin")) || root.join("frames.bin").metadata()?.len() > 256 << 20 {
        return Err(Reason::Invalid);
    }
    let mut names = vec!["frames.bin".to_owned()];
    let records = bundle::read_records(root).map_err(|_| Reason::Invalid)?;
    for r in records.iter().filter(|r| r.has(flags::STRIP_OK)) {
        check((1..=16384).contains(&r.width) && (1..=16384).contains(&r.height) && r.width as u64 * r.height as u64 <= 64 << 20)?;
        if r.has(flags::KEYFRAME) && r.keyframe_index >= 0 {
            names.push(format!("keyframes/{}", bundle::keyframe_file(r.keyframe_index)))
        }
        if r.has(flags::DEPTH) && r.depth_index >= 0 {
            names.push(format!("depth/{}", bundle::depth_file(r.depth_index)))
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
    pub fn input(root: &Path, stop: &dyn Fn() -> bool) -> Result<Self> {
        for name in ["manifest.json", picture::FILE, picture::WEARER_FILE] {
            check(!fsx::is_link(&root.join(name)))?;
        }
        let manifest = bundle::read_manifest(root).map_err(|_| Reason::Changed)?;
        let mut names = references(root)?;
        let remove = picture::wearer_goes(root);
        let faces = picture::Picture::trains_faces(root);
        let mut eye = None;
        if (remove || faces) && root.join(SKELETON_FILE).is_file() {
            names.push(SKELETON_FILE.into());
            eye = orbiters_core::measured::eye_height(root, None).filter(|n| (0.05..50.).contains(n));
        }
        let settings = Settings { remove, faces, band: manifest.performance.skeleton_frames > 0, eye };
        Self::collect(root, Part::Input, settings, names, stop)
    }
    pub fn output(root: &Path, part: Part, stop: &dyn Fn() -> bool) -> Result<Self> {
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
        Self::collect(root, part, Settings::default(), names, stop)
    }
    fn collect(root: &Path, part: Part, settings: Settings, names: Vec<String>, stop: &dyn Fn() -> bool) -> Result<Self> {
        let mut files = Vec::new();
        for rel in names {
            let path = root.join(&rel);
            check(plain(root, &path))?;
            if !path.try_exists()? {
                continue;
            }
            let meta = path.metadata()?;
            check(meta.is_file() && meta.len() <= allowed(part, &rel).ok_or(Reason::Invalid)?)?;
            let hash = fsx::hash_file_stop(&path, stop)?.ok_or(Reason::Stopped)?;
            files.push(FileRef { rel, size: meta.len(), hash });
        }
        let list = Self { part, settings, files: Manifest::of(files).files };
        list.validate()?;
        Ok(list)
    }
    pub fn prepare(&self, root: &Path) -> Result<()> {
        let names = references(root)?;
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
        check(r.offset < f.size && plain(&self.root, &path))?;
        let mut file = fs::File::open(&path)?;
        check(file.metadata()?.is_file() && file.metadata()?.len() == f.size)?;
        file.seek(SeekFrom::Start(r.offset))?;
        let mut out = vec![0; (f.size - r.offset).min(CHUNK as u64) as usize];
        file.read_exact(&mut out)?;
        Ok(out)
    }
}

pub struct Pull<'a> {
    pub service: &'a Service,
    pub device: DeviceId,
    pub key: Key,
    pub part: Part,
    pub stop: &'a dyn Fn() -> bool,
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
    pub fn fetch(&self, root: &Path, list: &List, mut tick: impl FnMut(u64)) -> Result<()> {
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
        if (host.free)(root).ok_or(Reason::SpaceUnknown)? < missing + reserve + list.files.len() as u64 * 4096 {
            return Err(Reason::NoSpace);
        }
        let copy = if self.part == Part::Input { (host.copy)(&list.frames()) } else { None };
        let mut transferred = 0;
        for (i, f) in list.files.iter().enumerate() {
            if (self.stop)() {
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
                        && fsx::hash_file_stop(&src, self.stop).ok().flatten() == Some(f.hash)
                    {
                        if !fsx::copy_new_staged(&src, &path, self.stop)? {
                            return Err(Reason::Stopped);
                        }
                    }
                }
            }
            let mut out = fs::OpenOptions::new().append(true).create(true).open(&path)?;
            let mut offset = out.metadata()?.len();
            check(offset <= f.size)?;
            while offset < f.size {
                if (self.stop)() {
                    return Err(Reason::Stopped);
                }
                let range = Range { file: i as u32, offset };
                let data = self.service.bytes(self.device, Ask::Bytes(self.key, self.part, f.hash, range))?;
                check(data.len() as u64 == (f.size - offset).min(CHUNK as u64))?;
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
            if fsx::hash_file_stop(&path, self.stop)?.ok_or(Reason::Stopped)? != f.hash {
                fs::remove_file(&path)?;
                return Err(Reason::Invalid);
            }
        }
        Ok(())
    }
}
