//! The standalone Windows release runs asInvoker. Fetch directly from its publisher, never rehost it.
use super::{Controller, Shared};
use crate::parts::video_cacher::{Failure, Status};
use orbiters_core::vr_start::OwnTool;
use std::path::{Path, PathBuf};

const EXE: &str = "VRCVideoCacher.exe";
const SIZE: u64 = 106_163_040;
const SHA: &str = "aad3ffd7a366023912f55466efe9e46b926bc05327eb4ebce1b2797187da5334";
const URL: &str = "https://github.com/EllyVR/VRCVideoCacher/releases/download/2026.12.13/VRCVideoCacher.exe";

fn destination() -> PathBuf {
    orbiters_core::paths::local_data_root().join("VRCVideoCacher").join(EXE)
}

fn known(tools: &[OwnTool]) -> bool {
    tools.iter().any(|t| t.path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(EXE)) && t.path.is_file())
}

#[cfg(windows)]
fn external_install() -> bool {
    // The portable publisher build can register itself with VRCX.
    if let Some(dir) = orbiters_home::config_dir() {
        let shortcut = dir.join("VRCX/startup/VRCVideoCacher.lnk");
        if shortcut.is_file() && crate::vr_start::tool_from(&shortcut).is_some_and(|t| known(&[t])) { return true; }
    }
    if orbiters_home::data_local_dir().is_some_and(|dir| dir.join("Programs/VRCVideoCacher").join(EXE).is_file()) { return true; }
    if orbiters_home::download_dir().is_some_and(|dir| dir.join(EXE).is_file()) { return true; }
    if orbiters_home::desktop_dir().is_some_and(|dir| dir.join(EXE).is_file()) { return true; }
    let Some(steam) = orbiters_core::vrchat_start::steam_exe() else { return false };
    let Some(root) = steam.parent() else { return false };
    let file = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let libraries = orbiters_core::vrchat_launch::libraries(&file);
    let found = libraries.iter().map(PathBuf::as_path).chain([root]).any(|lib| {
        let apps = lib.join("steamapps");
        apps.join("appmanifest_4296960.acf").is_file() || apps.join("common/VRCVideoCacher").join(EXE).is_file()
    });
    found
}

fn register(tools: &mut Vec<OwnTool>, path: &Path) {
    let new = OwnTool::at(path, Vec::new());
    tools.retain(|t| t.id != new.id);
    tools.push(new);
}

fn install(path: &Path, size: u64, hash: &str, download: impl FnOnce(&Path) -> Result<(), Failure>, start: impl FnOnce(&Path) -> Result<(), Failure>) -> Result<(), Failure> {
    download(path)?;
    if std::fs::metadata(path).map(|m| m.len()).ok() != Some(size) || orbiters_update::sha256_file(path).ok().as_deref() != Some(hash) {
        return Err(Failure::Verify);
    }
    start(path)
}

fn download(path: &Path) -> Result<(), Failure> {
    let mut step = orbiters_update::net::Step("");
    orbiters_update::net::download_noting(
        &orbiters_update::Artifact { url: URL.into(), sha256: SHA.into(), size: SIZE },
        path, |_, _| {}, &std::sync::atomic::AtomicBool::new(false), &mut step,
    ).map_err(|error| {
        orbiters_core::log_info!("VRCVideoCacher {}: {error}", step.0); // i18n: not shown (log)
        match step.0 {
            "checking its SHA-256" | "checking its size" => Failure::Verify, // i18n: not shown (downloader step)
            "asking for the file" | "receiving" => Failure::Download, // i18n: not shown (downloader step)
            _ => Failure::Write,
        }
    })
}

impl Controller {
    #[cfg(windows)]
    pub(super) fn find_video_cacher(self: &Shared, running: bool) {
        let current = self.view().video_cacher;
        if current == Status::Installing { return; }
        let tools = self.with_settings(|s| s.vr_start.tools.clone());
        let installed = running || known(&tools) || (orbiters_core::paths::roots().is_none() && external_install());
        let next = if installed { Status::Installed } else if matches!(current, Status::Failed(_)) { return; } else { Status::Missing };
        if next != current {
            self.update_if(|s| {
                if s.video_cacher != current { return false; }
                s.video_cacher = next;
                true
            });
        }
    }

    pub fn install_video_cacher(self: &Shared) {
        if !cfg!(windows) || cfg!(test) || !self.update(|s| {
            if !s.video_cacher.can_install() { return false; }
            s.video_cacher = Status::Installing;
            true
        }) { return; }
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("video-cacher".into()).spawn(move || {
            let path = destination();
            let result = install(&path, SIZE, SHA, download, |exe| {
                // A portable third-party app would reach the real user's settings.
                if orbiters_home::sandbox().is_some() || crate::steamvr_start::sandbox_test_app() {
                    return Err(Failure::Start);
                }
                std::process::Command::new(exe).current_dir(exe.parent().ok_or(Failure::Write)?)
                    .spawn().map(|_| ()).map_err(|_| Failure::Start)
            });
            if result.is_ok() {
                ctl.update_settings(|s| register(&mut s.vr_start.tools, &path));
            }
            ctl.update(|s| s.video_cacher = result.map_or_else(Status::Failed, |_| Status::Installed));
        });
        if spawned.is_err() {
            self.update(|s| s.video_cacher = Status::Failed(Failure::Start));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_entry_for_both_modes_and_no_start_on_bad_download() {
        let folder = std::env::temp_dir().join(format!("video-cacher-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join(EXE);
        let mut tools = vec![OwnTool::at(&folder.join("other.exe"), vec![])];
        register(&mut tools, &path);
        register(&mut tools, &path);
        assert_eq!(tools.len(), 2);
        assert!(tools[1].starts_with(true) && tools[1].starts_with(false));
        assert!(!known(&tools));
        assert_eq!(install(&path, SIZE, SHA, |_| Err(Failure::Download), |_| panic!()), Err(Failure::Download));
        assert_eq!(install(&path, SIZE, SHA, |p| { std::fs::write(p, b"wrong").unwrap(); Ok(()) }, |_| panic!()), Err(Failure::Verify));
        assert!(known(&tools));
        let hash = orbiters_update::sha256_file(&path).unwrap();
        assert_eq!(install(&path, 5, SHA, |_| Ok(()), |_| panic!()), Err(Failure::Verify));
        assert_eq!(install(&path, 5, &hash, |_| Ok(()), |_| Err(Failure::Start)), Err(Failure::Start));
        let mut started = false;
        install(&path, 5, &hash, |_| Ok(()), |p| {
            assert_eq!(p, path);
            started = true;
            Ok(())
        }).unwrap();
        assert!(started);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }
}
