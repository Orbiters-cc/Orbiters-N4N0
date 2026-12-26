//! An automation opened from the computer (batch 1239): an `.automation` file, or one of the app's own links
//! ([`orbiters_core::automations_shared::Link`]). The program the system starts for it leaves it for the app and shows the app's window, on the
//! Automation page, which says what is in it before anything is added.

use orbiters_core::automations_shared::{Link, SCHEME};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What was left longer ago than this is of a press that came to nothing.
const FOR: Duration = Duration::from_secs(600);
const MOST: usize = 20;
/// What the window is asked to show for them.
pub const PAGE: &str = "automation-files"; // i18n: not shown (a page's name for the app)

/// What was opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Opened {
    File(PathBuf),
    Link(Link),
}

fn left(dir: &Path) -> PathBuf {
    dir.join("automations-to-open.json") // i18n: not shown (a file's name)
}

/// Whether `path` is an automation's file, by its ending.
pub fn is_one(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(orbiters_n4n0_core::flows::document::EXTENSION))
}

/// The file at `path`, when it is an automation's.
pub fn file(path: &Path) -> Option<Opened> {
    is_one(path).then(|| std::path::absolute(path).ok()).flatten().map(Opened::File)
}

/// The link `text` is, when it is one of the two there are.
pub fn link(text: &str) -> Option<Opened> {
    Link::parse(text).map(Opened::Link)
}

/// Whether `text` is meant as a link of the app's, whatever is in it.
fn is_link(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
}

/// What `args` name, when that is what the program was started for, and the arguments it goes on with.
pub fn asked(args: Vec<String>) -> (Vec<String>, Vec<Opened>) {
    let page = || vec!["--page".to_string(), "Automation".into()]; // i18n: not shown (the app's own arguments)
    let Some(first) = args.first() else { return (args, Vec::new()) };
    // Anyone can write a link: nothing else the program was started with counts then, and one that is not understood opens the page alone.
    if is_link(first) {
        return (page(), link(first).into_iter().collect());
    }
    if first.starts_with("--") || file(Path::new(first)).is_none() {
        return (args, Vec::new());
    }
    // (An argument with a switch's name is never read as one here: whatever a file is called, it only opens the page.)
    let files = args.iter().filter_map(|a| file(Path::new(a))).take(MOST).collect();
    let mut on = page();
    // A sandbox stays one.
    on.extend(args.iter().position(|a| a == "--sandbox").into_iter().flat_map(|i| args[i..].iter().take(2).cloned()));
    (on, files)
}

/// Leaves `opened` for the window.
pub fn leave(opened: &[Opened]) {
    leave_in(&orbiters_core::paths::config_dir(), opened);
}

fn leave_in(dir: &Path, opened: &[Opened]) {
    if opened.is_empty() {
        return;
    }
    // Several files opened at once are several starts of the program: each adds its own.
    let mut all = read(dir);
    all.extend(opened.iter().filter(|o| !all.contains(o)).cloned().collect::<Vec<_>>());
    all.truncate(MOST);
    let _ = std::fs::create_dir_all(dir);
    if let Err(e) = std::fs::write(left(dir), serde_json::to_vec(&all).unwrap_or_default()) {
        orbiters_core::log_error!("the automation opened cannot be handed to the window: {e}", e = e);
    }
}

fn read(dir: &Path) -> Vec<Opened> {
    let file = left(dir);
    let fresh = std::fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().map_or(true, |a| a < FOR));
    std::fs::read(&file).ok().filter(|_| fresh).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Whether some were left.
pub fn waiting() -> bool {
    !read(&orbiters_core::paths::config_dir()).is_empty()
}

/// Those left, once.
pub fn take() -> Vec<Opened> {
    take_in(&orbiters_core::paths::config_dir())
}

fn take_in(dir: &Path) -> Vec<Opened> {
    let all = read(dir);
    let _ = std::fs::remove_file(left(dir));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "orbiters-n4n0://automation/6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a10";

    #[test]
    fn a_file_opened_is_left_for_the_window_once() {
        let dir = std::env::temp_dir().join(format!("orbiters-automation-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (args, files) = asked(vec!["C:/a/Karaoke night.automation".into(), "--quit".into(), "C:/a/b.txt".into()]);
        assert_eq!((args, files.len()), (vec!["--page".to_string(), "Automation".into()], 1));
        assert_eq!(asked(vec!["C:/a/x.automation".into(), "--sandbox".into(), "C:/s".into()]).0, ["--page", "Automation", "--sandbox", "C:/s"]);
        leave_in(&dir, &files);
        leave_in(&dir, &files);
        leave_in(&dir, &[link(LINK).unwrap()]);
        assert_eq!(take_in(&dir), [files[0].clone(), link(LINK).unwrap()]);
        assert!(take_in(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
        for other in [vec![], vec!["--hidden".to_string()], vec!["--window".into(), "x.automation".into()], vec!["C:/a/b.txt".into()]] {
            assert_eq!(asked(other.clone()), (other, Vec::new()));
        }
    }

    #[test]
    fn a_link_never_brings_an_argument_along() {
        let page = vec!["--page".to_string(), "Automation".into()];
        assert_eq!(asked(vec![LINK.into()]), (page.clone(), vec![link(LINK).unwrap()]));
        // Whatever stands in it or after it, it opens the page and nothing else.
        for not in ["orbiters-n4n0:", "orbiters-n4n0://quit", "ORBITERS-N4N0://automation-store/1", "orbiters-n4n0://automation/../../x", "orbiters-n4n0://é"] {
            assert_eq!(asked(vec![not.into(), "--sandbox".into(), "C:/theirs".into(), "C:/a/x.automation".into()]), (page.clone(), Vec::new()), "{not}");
        }
        assert!(!is_link("orbiters-n4n0x://a") && !is_link("orbiters") && !is_link("éééééééééééééé"));
    }
}
