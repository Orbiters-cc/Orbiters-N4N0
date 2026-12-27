//! Export a local character from discovery, or from a project and object path.
//! character <avtr_id | project [Assets/scene.unity] object> --out <file>
use anyhow::{bail, Context, Result};
use orbiters_projects::{
    avatars,
    character::{self, Limits, Source},
    discovery,
};
use std::{path::PathBuf, time::Instant};

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let out = PathBuf::from(args.pop().context("missing output file")?);
    anyhow::ensure!(args.pop().as_deref() == Some("--out"), "expected --out <file>");
    // Cargo enables dev dependencies for examples, including test-support.
    // The command-line tool needs the project's real discovery snapshot.
    // orbiters_home also honours an explicitly sandboxed account.
    #[cfg(not(test))]
    {
        let local_data = orbiters_home::data_local_dir().context("missing local data folder")?.join("Orbiters");
        let cache = if cfg!(target_os = "linux") {
            orbiters_home::cache_dir().context("missing cache folder")?.join("orbiters")
        } else {
            local_data.join("Desktop/cache")
        };
        orbiters_core::paths::set_roots(orbiters_core::paths::Roots { config: cache.clone(), documents: cache.clone(), cache, local_data })?;
    }
    let start = Instant::now();
    let source = match args.as_slice() {
        [id] => character::find(id, &discovery::cached().projects).context("No project lists that avatar")?,
        [project, object] => {
            let project = std::fs::canonicalize(project)?;
            let found = avatars::in_project(&project, &mut Default::default())
                .into_iter()
                .filter(|a| a.path == *object || a.name == *object)
                .max_by_key(|a| project.join(&a.scene).metadata().and_then(|m| m.modified()).ok())
                .context("No uploaded avatar with that name")?;
            Source { scene_or_prefab: project.join(found.scene), object: found.path, avatar_id: found.id, project }
        }
        [project, scene, object] => {
            let project = PathBuf::from(project);
            Source { scene_or_prefab: project.join(scene), project, object: object.clone(), avatar_id: String::new() }
        }
        _ => bail!("character <avatar id | project [scene] object> --out <file>"),
    };
    let found = start.elapsed();
    let start = Instant::now();
    let c = character::load(&source, &Limits::default())?;
    let elapsed = start.elapsed();
    let start = Instant::now();
    let bytes = c.write()?;
    std::fs::write(&out, &bytes)?;
    println!("{}: find {found:?}, load {elapsed:?}, write {:?}, {} bytes", c.name, start.elapsed(), bytes.len());
    println!(
        "{} bones, {} human, {} meshes, {} vertices, {} triangles, {} shapes, {} PhysBones, {} colliders, {} materials, {} pictures, {} visemes, {:?} eyelids",
        c.skeleton.len(),
        c.humanoid.len(),
        c.meshes.len(),
        c.meshes.iter().map(|m| m.positions.len()).sum::<usize>(),
        c.meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>(),
        c.meshes.iter().map(|m| m.shapes.len()).sum::<usize>(),
        c.phys_bones.len(),
        c.colliders.len(),
        c.materials.len(),
        c.pictures.len(),
        c.visemes.iter().flatten().count(),
        c.eyelids
    );
    if let Some(t) = avatars::local_thumbnail(&c.avatar_id) {
        println!("Thumbnail {}", t.display());
    }
    for l in &c.left_out {
        println!("Left out: {l}");
    }
    Ok(())
}
