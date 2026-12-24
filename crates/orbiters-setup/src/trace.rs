//! The setup's start, stage by stage, for whoever measures it (`ORBITERS_START_TRACE=<file>`, as the app's own start trace):
//! one line a stage, `setup <ms since the first> <stage>`. Nothing happens without it.

use std::io::Write as _;
use std::sync::OnceLock;
use std::time::Instant;

/// The stage `stage` is reached now.
pub fn stage(stage: &str) {
    static TO: OnceLock<Option<(std::path::PathBuf, Instant)>> = OnceLock::new();
    let to = TO.get_or_init(|| std::env::var_os("ORBITERS_START_TRACE").filter(|f| !f.is_empty()).map(|f| (f.into(), Instant::now())));
    let Some((file, began)) = to else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "setup {} {stage}", began.elapsed().as_millis());
    }
}
