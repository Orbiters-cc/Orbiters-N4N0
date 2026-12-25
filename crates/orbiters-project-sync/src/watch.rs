//! Changes to a tree invalidate its hash-cache walk. Poll at the ordinary
//! interval if a volume cannot be watched. Always re-read after a half hour.
use super::*;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use orbiters_core::folder_watch::{subscribe_tree, Subscription};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(crate) struct Watches {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    groups: Vec<(Vec<PathBuf>, Subscription, Arc<AtomicBool>, Instant)>,
}
impl Watches {
    pub fn quiet(&mut self, mut roots: Vec<PathBuf>) -> HashSet<PathBuf> {
        roots.sort();
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        return HashSet::new();
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        {
            let mut quiet = HashSet::new();
            let mut previous = std::mem::take(&mut self.groups);
            for group in roots.chunks(32) {
                if let Some(i) = previous.iter().position(|(paths, ..)| paths == group) {
                    let (paths, watch, dirty, mut checked) = previous.swap_remove(i);
                    if !dirty.swap(false, Ordering::AcqRel) && checked.elapsed() < Duration::from_secs(1800) {
                        quiet.extend(paths.iter().cloned());
                    } else {
                        checked = Instant::now();
                    }
                    self.groups.push((paths, watch, dirty, checked));
                } else {
                    let dirty = Arc::new(AtomicBool::new(false));
                    let changed = dirty.clone();
                    if let Some(watch) = subscribe_tree(group.to_vec(), move || changed.store(true, Ordering::Release)) {
                        self.groups.push((group.to_vec(), watch, dirty, Instant::now()));
                    }
                }
            }
            quiet
        }
    }
}
