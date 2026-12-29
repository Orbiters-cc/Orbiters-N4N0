//! The worn avatar packed for the person's other computers (`orbiters_character::packed`), and where packed ones are kept: those of
//! this computer's projects, and those that came from another. `docs/avatar-link-design.md`, "What is kept".
use super::*;
use crate::disk;
use orbiters_character::packed::{self, is_avatar, List};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// All kept ones together.
pub const BUDGET: u64 = 256 << 20;
/// One nobody looked at for this long goes.
const AGE: Duration = Duration::from_secs(60 * 86_400);
/// What a process that was ended left half written.
const HALF: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(86_400);

/// The folders of the feature, in the app's cache folder.
#[derive(Clone, Debug)]
pub struct Folders(PathBuf);

impl Default for Folders {
    fn default() -> Self {
        Self(orbiters_core::paths::cache_dir().join(Self::NAME))
    }
}

impl Folders {
    pub const NAME: &'static str = "avatar-link";
    pub fn at(root: PathBuf) -> Self {
        Self(root)
    }
    pub fn root(&self) -> &Path {
        &self.0
    }
    /// Of this computer's projects.
    pub fn packed(&self) -> PathBuf {
        self.0.join("packed")
    }
    /// From another computer.
    pub fn elsewhere(&self) -> PathBuf {
        self.0.join("elsewhere")
    }
    /// On its way from one.
    pub fn coming(&self) -> PathBuf {
        self.0.join("coming")
    }

    /// One that came from another computer, looked at and whole: kept, until something newer of it is.
    pub fn keep(&self, avatar: &str, device: &str, bytes: &[u8]) -> Result<()> {
        let path = file(&self.elsewhere(), avatar).context("not an avatar")?;
        write(&path.with_extension("json"), &serde_json::to_vec(&Sender { device: device.into() })?)?;
        write(&path, bytes)?;
        self.tidy(BUDGET, SystemTime::now());
        Ok(())
    }

    /// One that came from another computer goes: it turned out to be no avatar.
    pub fn forget(&self, avatar: &str) {
        if let Some(path) = file(&self.elsewhere(), avatar) {
            remove(&path);
        }
    }

    /// Those that came from other computers than these go: one was removed, or nothing is shared any more.
    pub fn keep_only_from(&self, devices: &[String]) {
        for e in fs::read_dir(self.elsewhere()).into_iter().flatten().flatten() {
            let path = e.path();
            if path.extension().is_some_and(|x| x == "n4a") {
                let from = fs::read(path.with_extension("json")).ok().and_then(|b| serde_json::from_slice::<Sender>(&b).ok());
                if !from.is_some_and(|f| devices.contains(&f.device)) {
                    remove(&path);
                }
            }
        }
    }

    /// The least recently used go until the others are within `budget`, and what nobody looked at for long.
    pub fn tidy(&self, budget: u64, now: SystemTime) {
        let mut all = vec![];
        for e in [self.packed(), self.elsewhere()].iter().filter_map(|d| fs::read_dir(d).ok()).flatten().flatten() {
            let (path, Ok(m)) = (e.path(), e.metadata()) else { continue };
            let Ok(at) = m.modified() else { continue };
            let old = now.duration_since(at).unwrap_or_default();
            match path.extension().and_then(|x| x.to_str()) {
                Some("n4a") if old < AGE => all.push((at, m.len(), path)),
                Some("n4a") => remove(&path),
                Some("new") if old > HALF => drop(disk::remove_file(path)),
                _ => {}
            }
        }
        all.sort();
        let mut total: u64 = all.iter().map(|x| x.1).sum();
        for (_, size, path) in all {
            if total <= budget {
                break;
            }
            remove(&path);
            total -= size;
        }
    }
}

/// Beside a kept one that came from another computer.
#[derive(Serialize, Deserialize)]
struct Sender {
    device: String,
}

fn remove(path: &Path) {
    let _ = disk::remove_file(path);
    let _ = disk::remove_file(path.with_extension("json"));
}

/// The kept file of an avatar in one of the [`Folders`].
pub fn file(folder: &Path, avatar: &str) -> Option<PathBuf> {
    is_avatar(avatar).then(|| folder.join(format!("{avatar}.n4a")))
}

/// It was looked at: it stays longer than those that were not.
pub fn used(path: &Path) {
    let old = path.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    if old.is_some_and(|o| o > DAY) {
        let _ = disk::open(File::options().write(true), path).and_then(|f| f.set_modified(SystemTime::now()));
    }
}

/// Whole or not at all, under its own name.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        disk::create_dir_all(dir)?;
    }
    let mut new = path.as_os_str().to_os_string();
    new.push(".new");
    let done = (|| {
        let mut f = disk::create_file(&new)?;
        f.write_all(bytes)?;
        // (On the disk before it has its name: a computer that loses its power keeps no name of a file that is not there.)
        f.sync_all()?;
        drop(f);
        disk::rename(&new, path)
    })();
    if done.is_err() {
        let _ = disk::remove_file(new);
    }
    done
}

/// An avatar's project as it is now: another state, and the avatar is packed again. Dates and sizes only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub source: Source,
    /// When its scene was saved, in milliseconds since 1970, and how long it is.
    pub scene: Option<(u64, u64)>,
    /// [`files_now`].
    files: Option<u64>,
}

impl State {
    pub fn of(source: &Source, wearing: &Wearing) -> Self {
        let scene = source.scene_or_prefab.metadata().ok().and_then(|m| Some((m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64, m.len())));
        Self { source: source.clone(), scene, files: files_now(source, wearing) }
    }
    /// When it was saved, in seconds since 1970.
    pub fn saved(&self) -> u64 {
        self.scene.map_or(0, |s| s.0 / 1000)
    }
}

/// What is known of a packed avatar beside its file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    /// Its project was chosen by hand.
    pub chosen: bool,
    state: State,
    by: (u32, u32),
}

impl Note {
    pub fn is_of(&self, state: &State) -> bool {
        self.state == *state && self.by == (packed::FORMAT, packed::PACKER)
    }
    pub fn saved(&self) -> u64 {
        self.state.saved()
    }
}

/// The packed file of an avatar of this computer, and what is known of it. Reads nothing of a project.
pub fn kept(folders: &Folders, avatar: &str) -> Option<(PathBuf, Note)> {
    let path = file(&folders.packed(), avatar)?;
    let note = serde_json::from_slice(&fs::read(path.with_extension("json")).ok()?).ok()?;
    path.is_file().then_some((path, note))
}

/// Reads the avatar from its project and packs it. In a process of its own: a large project's takes hundreds of megabytes.
pub fn make(folders: &Folders, avatar: &str, source: &Source, wearing: &Wearing, chosen: bool, limits: &Limits) -> Result<List> {
    let path = file(&folders.packed(), avatar).context("not an avatar")?;
    let mut c = load_as(source, wearing, limits)?.character;
    let mut state = State::of(source, wearing);
    if !cache::is_current(source, wearing) {
        // Something of it was saved while it was read. (Or it cannot be kept, and is read twice for nothing.)
        c = load_as(source, wearing, limits)?.character;
        state = State::of(source, wearing);
        if !cache::is_current(source, wearing) {
            state.files = None;
        }
    }
    // (A copy chosen by hand has another upload's id, or none.)
    Arc::make_mut(&mut c).avatar_id = avatar.into();
    let (list, parts) = packed::pack(&c, &|| limits.check("packing the avatar").is_err())?;
    drop(c);
    let note = Note { chosen, state, by: (packed::FORMAT, packed::PACKER) };
    write(&path, &list.file(&parts)?)?;
    write(&path.with_extension("json"), &serde_json::to_vec(&note)?)?;
    folders.tidy(BUDGET, SystemTime::now());
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A material of it saved again is another state and another version; what is kept meanwhile stays as it was, and whole.
    #[test]
    fn an_avatar_whose_material_changed_is_packed_again() {
        let red = "    m_Colors:\n    - _Color: {r: 1, g: 0, b: 0, a: 1}";
        let (dir, source) = super::super::tests::material_fixture("Standard", red);
        let folders = Folders::at(dir.path().join("kept"));
        let wearing = Wearing::default();
        let (avatar, limits) = ("avtr_00000000-0000-4000-8000-000000000001", Limits::default());
        assert!(kept(&folders, avatar).is_none());
        // (Files saved in the same moment as the reading are not trusted.)
        std::thread::sleep(Duration::from_millis(20));
        let first = make(&folders, avatar, &source, &wearing, true, &limits).unwrap();
        let (path, note) = kept(&folders, avatar).unwrap();
        assert!(note.is_of(&State::of(&source, &wearing)) && note.chosen);
        assert_eq!(List::of_file(&mut File::open(&path).unwrap()).unwrap(), first);
        assert_eq!(first.avatar, avatar, "the one asked for, whatever its copy says");

        let surface = source.project.join("Assets/Surface.asset");
        fs::write(&surface, fs::read_to_string(&surface).unwrap().replace("{r: 1, g: 0", "{r: 0, g: 0.5")).unwrap();
        assert!(!note.is_of(&State::of(&source, &wearing)), "seen without reading it");
        assert_eq!(List::of_file(&mut File::open(&path).unwrap()).unwrap(), first);
        std::thread::sleep(Duration::from_millis(20));
        let second = make(&folders, avatar, &source, &wearing, false, &limits).unwrap();
        assert_ne!(second.version(), first.version());
        assert!(kept(&folders, avatar).unwrap().1.is_of(&State::of(&source, &wearing)));
        assert_eq!(fs::read_dir(folders.packed()).unwrap().count(), 2, "the file and its note, nothing half written");
    }

    #[test]
    fn what_a_removed_computer_gave_goes_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::at(dir.path().into());
        let avatars = [1, 2].map(|n| format!("avtr_00000000-0000-4000-8000-00000000000{n}"));
        folders.keep(&avatars[0], "here", b"a").unwrap();
        folders.keep(&avatars[1], "gone", b"b").unwrap();
        let there = || [&avatars[0], &avatars[1]].map(|a| file(&folders.elsewhere(), a).unwrap().is_file());
        folders.keep_only_from(&["here".into(), "gone".into()]);
        assert_eq!(there(), [true, true]);
        folders.keep_only_from(&["here".into()]);
        assert_eq!(there(), [true, false]);
        folders.keep_only_from(&[]);
        assert_eq!(fs::read_dir(folders.elsewhere()).unwrap().count(), 0);
        assert!(folders.keep("../a", "here", b"a").is_err());
    }

    #[test]
    fn the_least_used_go_first_from_both_folders_and_the_forgotten_always() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::at(dir.path().into());
        let now = SystemTime::now();
        let put = |folder: PathBuf, name: &str, days: u64| {
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join(name);
            fs::write(&path, [0; 10]).unwrap();
            File::options().write(true).open(&path).unwrap().set_modified(now - DAY * days as u32).unwrap();
            path
        };
        let new = put(folders.packed(), "a.n4a", 1);
        let old = put(folders.packed(), "b.n4a", 9);
        let note = put(folders.packed(), "b.json", 0);
        let mid = put(folders.elsewhere(), "c.n4a", 5);
        let forgotten = put(folders.elsewhere(), "d.n4a", 61);
        let half = put(folders.elsewhere(), "e.n4a.new", 2);
        let being_written = put(folders.elsewhere(), "f.n4a.new", 0);
        folders.tidy(20, now);
        assert_eq!([&new, &old, &note, &mid, &forgotten, &half, &being_written].map(|p| p.exists()), [true, false, false, true, false, false, true]);
    }
}
