//! Which copy of an avatar stands on Home, where the person said it: an avatar may be in no project under the upload it has now, or
//! in several. Kept in a file of this computer's own (`orbiters_core::paths::home_dir`): the paths in it are only here. Read and
//! written on workers.

use orbiters_core::locks::*;
use orbiters_projects::character::Source;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const FILE: &str = "avatar-copies.json";
/// As many as anybody chooses by hand; the file is no place for more.
const MOST: usize = 256;

type Chosen = BTreeMap<String, Source>;

#[derive(Default)]
pub struct Copies {
    folder: PathBuf,
    /// None until the file was read.
    known: Mutex<Option<Chosen>>,
}

fn read(path: &Path) -> Chosen {
    let of = |b: Vec<u8>| serde_json::from_slice::<Chosen>(&b).ok();
    let mut chosen = std::fs::read(path).ok().and_then(of).unwrap_or_default();
    while chosen.len() > MOST {
        chosen.pop_first();
    }
    chosen
}

impl Copies {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, known: Mutex::default() }
    }

    /// The copy chosen for this avatar, while its file is there. (Reads the file the first time.)
    pub fn of(&self, avatar: &str) -> Option<Source> {
        let mut known = self.known.locked();
        let chosen = known.get_or_insert_with(|| read(&self.folder.join(FILE)));
        chosen.get(avatar).filter(|s| s.scene_or_prefab.is_file()).cloned()
    }

    /// One was chosen for this avatar, as far as is known by now: for a frame, which waits for no file.
    pub fn has(&self, avatar: &str) -> bool {
        self.known.try_locked().is_some_and(|k| k.as_ref().is_some_and(|c| c.contains_key(avatar)))
    }

    /// This copy from now on; none: what is found by the upload.
    pub fn choose(&self, avatar: &str, copy: Option<Source>) {
        let mut known = self.known.locked();
        let chosen = known.get_or_insert_with(|| read(&self.folder.join(FILE)));
        match copy {
            Some(s) => drop(chosen.insert(avatar.into(), s)),
            None => drop(chosen.remove(avatar)),
        }
        let kept = serde_json::to_vec(chosen).map_err(std::io::Error::other).and_then(|bytes| {
            std::fs::create_dir_all(&self.folder)?;
            orbiters_core::write_atomic(&self.folder.join(FILE), &bytes)
        });
        if let Err(e) = kept {
            log_info!("home character: which copy of the avatar was chosen is not kept: {why}", why = e); // i18n: not shown (the log)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_chosen_is_there_the_next_time_while_its_file_is() {
        let dir = super::super::own::tests::folder("copies");
        std::fs::create_dir_all(&dir).unwrap();
        let scene = dir.join("Scene.unity");
        std::fs::write(&scene, "%YAML").unwrap();
        let copy = Source { project: dir.clone(), scene_or_prefab: scene.clone(), object: "Fox".into(), avatar_id: String::new() };
        let of = || Copies::new(dir.join("home"));
        let c = of();
        assert!(c.of("avtr_a").is_none() && !c.has("avtr_a"));
        c.choose("avtr_a", Some(copy.clone()));
        assert!(c.has("avtr_a") && !c.has("avtr_b"));
        assert_eq!(of().of("avtr_a"), Some(copy.clone()));
        // Its project was moved away: what is found by the upload shows again, and the choice is there when it comes back.
        std::fs::rename(&scene, dir.join("away")).unwrap();
        assert_eq!(of().of("avtr_a"), None);
        std::fs::rename(dir.join("away"), &scene).unwrap();
        assert_eq!(of().of("avtr_a"), Some(copy));
        c.choose("avtr_a", None);
        assert_eq!(of().of("avtr_a"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
