//! An `.automation` file opened from the computer (batch 1239): the program Windows starts for it leaves its path for the app and shows
//! the app's window, on the Automation page, which says what is in it before anything is added.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Paths left longer ago than this are of a press that came to nothing.
const FOR: Duration = Duration::from_secs(600);
const MOST: usize = 20;
/// What the window is asked to show for them.
pub const PAGE: &str = "automation-files"; // i18n: not shown (a page's name for the app)

fn left(dir: &Path) -> PathBuf {
    dir.join("automations-to-open.json") // i18n: not shown (a file's name)
}

/// The automations `args` name, when that is what the program was started for, and the arguments it goes on with.
pub fn asked(args: Vec<String>) -> (Vec<String>, Vec<PathBuf>) {
    if args.first().is_none_or(|a| a.starts_with("--") || !crate::pages::automation::travel::is_one(Path::new(a))) {
        return (args, Vec::new());
    }
    // (An argument with a switch's name is never read as one here: whatever a file is called, it only opens the page.)
    let paths = args.iter().filter(|a| crate::pages::automation::travel::is_one(Path::new(a))).take(MOST).filter_map(|a| std::path::absolute(a).ok()).collect();
    let mut on = vec!["--page".to_string(), "Automation".into()]; // i18n: not shown (the app's own arguments)
    // A sandbox stays one.
    on.extend(args.iter().position(|a| a == "--sandbox").into_iter().flat_map(|i| args[i..].iter().take(2).cloned()));
    (on, paths)
}

/// Leaves `paths` for the window.
pub fn leave(paths: &[PathBuf]) {
    leave_in(&orbiters_core::paths::config_dir(), paths);
}

fn leave_in(dir: &Path, paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    // Several files opened at once are several starts of the program: each adds its own.
    let mut all = read(dir);
    all.extend(paths.iter().filter(|p| !all.contains(p)).cloned().collect::<Vec<_>>());
    all.truncate(MOST);
    let _ = std::fs::create_dir_all(dir);
    if let Err(e) = std::fs::write(left(dir), serde_json::to_vec(&all).unwrap_or_default()) {
        orbiters_core::log_error!("the automation opened cannot be handed to the window: {e}", e = e);
    }
}

fn read(dir: &Path) -> Vec<PathBuf> {
    let file = left(dir);
    let fresh = std::fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().map_or(true, |a| a < FOR));
    std::fs::read(&file).ok().filter(|_| fresh).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Whether some were left.
pub fn waiting() -> bool {
    !read(&orbiters_core::paths::config_dir()).is_empty()
}

/// Those left, once.
pub fn take() -> Vec<PathBuf> {
    take_in(&orbiters_core::paths::config_dir())
}

fn take_in(dir: &Path) -> Vec<PathBuf> {
    let all = read(dir);
    let _ = std::fs::remove_file(left(dir));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_opened_is_left_for_the_window_once() {
        let dir = std::env::temp_dir().join(format!("orbiters-automation-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (args, paths) = asked(vec!["C:/a/Karaoke night.automation".into(), "--quit".into(), "C:/a/b.txt".into()]);
        assert_eq!((args, paths.len()), (vec!["--page".to_string(), "Automation".into()], 1));
        assert_eq!(asked(vec!["C:/a/x.automation".into(), "--sandbox".into(), "C:/s".into()]).0, ["--page", "Automation", "--sandbox", "C:/s"]);
        leave_in(&dir, &paths);
        leave_in(&dir, &paths);
        leave_in(&dir, &[PathBuf::from("C:/a/two.automation")]);
        assert_eq!(take_in(&dir).len(), 2);
        assert!(take_in(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
        for other in [vec![], vec!["--hidden".to_string()], vec!["--window".into(), "x.automation".into()], vec!["C:/a/b.txt".into()]] {
            assert_eq!(asked(other.clone()), (other, Vec::new()));
        }
    }
}
