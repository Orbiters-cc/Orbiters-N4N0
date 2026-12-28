//! Which copy of an avatar stands on Home, where the person said it: an avatar may be in no project under the upload it has now, or
//! in several. Kept in a file of this computer's own (`orbiters_core::paths::home_dir`): the paths in it are only here. Read and
//! written on workers.

use super::kept::Kept;
use orbiters_projects::character::Source;
use std::path::PathBuf;

pub struct Copies(Kept<Source>);

impl Copies {
    pub fn new(folder: PathBuf) -> Self {
        Self(Kept::new(folder, "avatar-copies.json"))
    }

    /// The copy chosen for this avatar, while its file is there. (Reads the file the first time.)
    pub fn of(&self, avatar: &str) -> Option<Source> {
        self.0.of(avatar).filter(|s| s.scene_or_prefab.is_file())
    }

    /// One was chosen for this avatar, wherever its file is by now. (Reads this app's own file the first time.)
    pub fn chose(&self, avatar: &str) -> bool {
        self.0.of(avatar).is_some()
    }

    /// One was chosen for this avatar, as far as is known by now: for a frame, which waits for no file.
    pub fn has(&self, avatar: &str) -> bool {
        self.0.has(avatar)
    }

    /// This copy from now on; none: what is found by the upload.
    pub fn choose(&self, avatar: &str, copy: Option<Source>) {
        self.0.choose(avatar, copy);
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
