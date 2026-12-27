//! The worn avatar, from the projects already listed by discovery. Call on a worker.
use crate::discovery::Project;
pub use crate::scene::Limits;
use orbiters_character::format::Character;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Source {
    pub project: PathBuf,
    /// Absolute path.
    pub scene_or_prefab: PathBuf,
    /// Hierarchy path, relative to the scene.
    pub object: String,
    pub avatar_id: String,
}

/// Uses the Projects tab's scan, including unregistered projects. Newest save wins,
/// then the lexicographically first file and hierarchy path for equal timestamps.
pub fn find(avatar_id: &str, projects: &[Project]) -> Option<Source> {
    if !avatar_id.starts_with("avtr_") {
        return None;
    }
    projects.iter().filter(|p| !p.missing).flat_map(|p| {
        p.avatars.iter().filter(move |a| a.id == avatar_id).filter_map(move |a| {
            let path = p.path.join(&a.scene);
            let modified = path.metadata().ok()?.modified().ok()?;
            Some((std::cmp::Reverse(modified), path, &a.path, &p.path))
        })
    }).min().map(|(_, scene_or_prefab, object, project)| Source {
        project: project.clone(), scene_or_prefab, object: object.clone(), avatar_id: avatar_id.into(),
    })
}

/// On a dedicated worker. Set limits.cancel to stop an obsolete request.
pub fn load(_source: &Source, limits: &Limits) -> anyhow::Result<Arc<Character>> {
    limits.check("reading the avatar")?;
    anyhow::bail!("The character reader is not ready yet")
}
