//! The device worker owns no global folders. Supply only this actor's locations
//! and the gallery and package operations already used by the projects page.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use orbiters_project_sync::pictures::{self, Source};
use orbiters_project_sync::{Check, Host, Local};
use orbiters_projects::{discovery, gallery, hidden, templates};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn host(data: PathBuf, key: [u8; 32], current: Check, playing: Check, busy: Check, wake: Arc<dyn Fn() + Send + Sync>, picture_came: Arc<dyn Fn() + Send + Sync>) -> Host {
    let links = data.parent().and_then(Path::parent).map(Path::to_owned);
    Host {
        age_retired: Arc::new(move |elapsed| {
            let Some(root) = &links else { return };
            for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    let _ = orbiters_project_sync::age_retired(&entry.path().join("projects"), elapsed);
                }
            }
        }),
        keeps: Arc::new(orbiters_projects::package_lock::keeps),
        destination: orbiters_core::paths::documents_root().join("Unity"),
        data,
        key,
        current,
        playing,
        busy,
        wake,
        pictures: pictures::folder(),
        picture_came,
        list: Arc::new(list),
        room: Arc::new(orbiters_projects::size::room),
        register: Arc::new(|path| gallery::add(&orbiters_projects::vcc_dir(), path).is_ok()),
        restore: Arc::new(|path, id| {
            if templates::installed_dependencies_complete(path).unwrap_or(false) {
                return true;
            }
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return false };
            runtime.block_on(templates::restore_shared(&orbiters_projects::vcc_dir(), &orbiters_projects::data_dir(), path, id)).is_ok()
        }),
    }
}

fn list() -> Vec<Local> {
    use orbiters_projects::unity6::authority::{allow, Action};
    let hidden = hidden::load();
    let data = orbiters_projects::data_dir();
    let listed = gallery::listed(&orbiters_projects::vcc_dir());
    let removed = gallery::removed(&orbiters_projects::vcc_dir());
    let scan = discovery::cached();
    let mut paths = listed.projects;
    for p in &scan.projects {
        if !p.registered && !p.missing && !removed(&p.path) && !paths.contains(&p.path) {
            paths.push(p.path.clone())
        }
    }
    let thumbs: Vec<_> = std::fs::read_dir(data.join("project-pictures")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    paths
        .into_iter()
        .filter(|p| allow(&data, p, Action::Duplicate).is_ok())
        .map(|path| {
            let cover = scan
                .projects
                .iter()
                .find(|p| p.path == path)
                .and_then(|p| {
                    p.avatars.iter().chain(&p.worlds).find_map(|a| {
                        thumbs
                            .iter()
                            .find(|f| f.file_name().and_then(|s| s.to_str()).and_then(|s| s.split_once('.')).is_some_and(|(id, _)| id == a.id))
                            .and_then(|f| cover(f, true))
                            .or_else(|| a.thumbnail.as_ref().filter(|f| f.starts_with(&path)).and_then(|f| cover(f, false)))
                    })
                });
            let (cover_jpeg, picture) = cover.map(|(small, from)| (small, Some(from))).unwrap_or_default();
            Local { hidden: hidden::contains(&hidden, &path), path, cover_jpeg, picture }
        })
        .collect()
}

/// The small picture of the catalogue, and what the sharp one is made from.
fn cover(path: &Path, kept: bool) -> Option<(String, Source)> {
    let (small, stamp) = small(path)?;
    Some((small, Source { path: path.to_path_buf(), stamp, kept }))
}
fn small(path: &Path) -> Option<(String, orbiters_project_sync::FileStamp)> {
    use orbiters_project_sync::{file_stamp, FileStamp};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    thread_local! {
        static CACHE:RefCell<BTreeMap<PathBuf,(FileStamp,Option<String>)>>=const { RefCell::new(BTreeMap::new()) };
    }
    if path.ancestors().any(orbiters_pictures::fsx::is_link) {
        return None;
    }
    let stamp = file_stamp(path).ok()?;
    CACHE.with_borrow_mut(|cache| {
        if let Some((old, value)) = cache.get(path) {
            if *old == stamp {
                return Some((value.clone()?, stamp));
            }
        }
        let value = decode_cover(path);
        if file_stamp(path).ok()? != stamp {
            return None;
        }
        if cache.len() >= 512 {
            cache.pop_first();
        }
        cache.insert(path.into(), (stamp.clone(), value.clone()));
        Some((value?, stamp))
    })
}
fn decode_cover(path: &Path) -> Option<String> {
    if path.ancestors().any(orbiters_pictures::fsx::is_link) || path.metadata().ok()?.len() > 8 << 20 {
        return None;
    }
    let mut image = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(32 << 20);
    image.limits(limits);
    let rgb = image.decode().ok()?.thumbnail(96, 96).to_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 75).encode_image(&rgb).ok()?;
    (jpeg.len() <= 12288).then(|| STANDARD.encode(jpeg))
}

/// What an interrupted move left is put right. The start waits for this `within` that long: only what is left after it gives way to
/// other programs (it used to from its first instruction, and a computer busy starting held the app's start for the whole second:
/// production 59082).
pub fn recover(within: Duration) {
    let started = Instant::now();
    if orbiters_booster::vrchat::pids().is_empty() {
        recover_in(&orbiters_core::paths::local_data_root().join("link"), started, within);
    } else {
        // Startup joins this call. Wait separately so recovery still runs
        // after the game closes, even with no active device account.
        let _ = std::thread::Builder::new().name("deferred-project-recovery".into()).spawn(|| {
            discovery::low_priority();
            while !orbiters_booster::vrchat::pids().is_empty() {
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
            recover_in(&orbiters_core::paths::local_data_root().join("link"), Instant::now(), Duration::ZERO);
        });
    }
}
fn recover_in(root: &Path, started: Instant, within: Duration) {
    let Ok(folders) = std::fs::read_dir(root) else { return };
    let mut waited_for = true;
    for entry in folders.flatten() {
        if waited_for && started.elapsed() >= within {
            waited_for = false;
            discovery::low_priority();
        }
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if let Err(cause) = orbiters_project_sync::recover_at_start(&entry.path().join("projects")) {
                orbiters_core::log_warn!("devices: project recovery pending ({cause})", cause = cause);
                // i18n: not shown (diagnostic)
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Production 59082: the start waited a second for work that gave way to every other program while Windows was starting.
    #[test]
    fn recovery_gives_way_only_once_the_start_no_longer_waits() {
        let root = std::env::temp_dir().join(format!("orbiters-recovery-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join("one")).unwrap();
        let priority = |within: Duration| {
            let root = root.clone();
            let run = move || {
                recover_in(&root, Instant::now(), within);
                // SAFETY: reads this thread's own priority.
                unsafe { windows::Win32::System::Threading::GetThreadPriority(windows::Win32::System::Threading::GetCurrentThread()) }
            };
            std::thread::spawn(run).join().unwrap()
        };
        assert_eq!(priority(Duration::from_secs(60)), 0, "the start waits: as any other thread");
        assert!(priority(Duration::ZERO) < 0, "nobody waits: below the others");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
