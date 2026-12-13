//! `--remove-data-after` (batch 1203 A, a Mac's "Remove its data and quit" in Settings, About): once the app has quit, what it
//! keeps outside the app bundle goes, so that dragging the app to the Trash leaves nothing behind: its login item, the VRChat
//! bridge's entries it added to Claude Code and Codex (`uninstall_cleanup`), its settings folder and its own data folder.
//!
//! Kept: the person's captures and pictures in their own folders, a Unity cache one of their projects' `Library` may lead to
//! (`UnityCache` and its list: removing it could break a project), and the engine's own library that `obelisk-cli` keeps
//! (another program's, which a game may be using). Nothing is followed through a link: a link is removed as a link.

use std::path::Path;
use std::time::{Duration, Instant};

/// The argument.
pub const ARGUMENT: &str = "--remove-data-after";

/// Names in the data folder that stay: the Unity caches a project may lead to, and their list.
pub const KEPT: &[&str] = &["UnityCache", "unity-cache-folders.json"];

/// Removes everything in `root` but the names in `keep`, then `root` itself once empty: links as links. What could not be
/// removed, named.
pub fn remove_except(root: &Path, keep: &[&str]) -> Vec<String> {
    let mut failed = Vec::new();
    let Ok(meta) = std::fs::symlink_metadata(root) else { return failed };
    if meta.file_type().is_symlink() {
        // The folder itself redirected elsewhere: only the link goes.
        if let Err(e) = std::fs::remove_file(root).or_else(|_| std::fs::remove_dir(root)) {
            failed.push(format!("{} ({e})", root.display()));
        }
        return failed;
    }
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if keep.contains(&name.as_str()) {
            continue;
        }
        let path = entry.path();
        let removed = match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() => std::fs::remove_dir_all(&path),
            Ok(m) if m.is_dir() => std::fs::remove_dir(&path),
            Ok(_) => std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path)),
            Err(e) => Err(e),
        };
        if let Err(e) = removed {
            failed.push(format!("{} ({e})", path.display()));
        }
    }
    let _ = std::fs::remove_dir(root);
    failed
}

/// The command: waits for the app to have quit, then removes.
pub fn run(_args: &[String]) -> anyhow::Result<()> {
    if !crate::relaunch::wait_until_gone(crate::single::running, crate::relaunch::PATIENCE, Duration::from_millis(200), std::thread::sleep, Instant::now) {
        anyhow::bail!("the app had not quit: nothing was removed"); // i18n: not shown (a log line)
    }
    std::thread::sleep(Duration::from_millis(800));
    #[cfg(target_os = "macos")]
    if let Err(e) = crate::startup::mac::set(false) {
        orbiters_core::log_warn!("the login item: {e:#}", e = e);
    }
    {
        use orbiters_addon::front_door::clients::{ClaudeCli, CodexCli};
        let (claude, codex) = (ClaudeCli { config_dir: None }, CodexCli { home: None });
        for line in crate::uninstall_cleanup::clean(&[&claude, &codex]) {
            orbiters_core::log_info!("{line}", line = line.text());
        }
    }
    let mut failed = remove_except(&orbiters_core::paths::config_dir(), &[]);
    failed.extend(remove_except(&orbiters_core::paths::local_data_root(), KEPT));
    for f in &failed {
        orbiters_core::log_warn!("not removed: {f}", f = f);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything goes but the Unity caches; a link goes as a link, what it leads to stays.
    #[test]
    fn the_data_goes_but_the_unity_caches() {
        let base = std::env::temp_dir().join(format!("orbiters-remove-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, elsewhere) = (base.join("Orbiters"), base.join("Elsewhere"));
        for f in ["Desktop/cache/a.png", "Models/m.onnx", "logs/x.log", "UnityCache/aaaa/x.bin", "vrchat-session.bin"] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("precious.txt"), b"theirs").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, root.join("linked")).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(root.join("linked")).arg(&elsewhere).output().unwrap().status.success());
        let failed = remove_except(&root, KEPT);
        assert!(failed.is_empty(), "{failed:?}");
        assert!(root.join("UnityCache/aaaa/x.bin").is_file(), "a cache a project may lead to stays");
        for gone in ["Desktop", "Models", "logs", "vrchat-session.bin", "linked"] {
            assert!(std::fs::symlink_metadata(root.join(gone)).is_err(), "{gone}");
        }
        assert!(elsewhere.join("precious.txt").is_file(), "never through a link");
        assert!(remove_except(&base.join("absent"), &[]).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
