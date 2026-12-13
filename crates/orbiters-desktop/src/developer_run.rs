//! Which kind of developer run this process is, for the few places of the app that draw differently in one: what the
//! harness (`harness.rs`, a developer program) settles at the start, kept here, below every layer that reads it.

/// The screenshots' two picture libraries, read in place: set once by the harness of `--screenshot`.
static SCREENSHOT_LIBRARY: std::sync::OnceLock<(std::path::PathBuf, std::path::PathBuf)> = std::sync::OnceLock::new();

/// The screenshots' libraries, when this process renders the screenshots.
pub fn screenshot_library() -> Option<&'static (std::path::PathBuf, std::path::PathBuf)> {
    SCREENSHOT_LIBRARY.get()
}

/// Settles them, once: false when they were already given.
pub fn set_screenshot_library(library: (std::path::PathBuf, std::path::PathBuf)) -> bool {
    SCREENSHOT_LIBRARY.set(library).is_ok()
}
