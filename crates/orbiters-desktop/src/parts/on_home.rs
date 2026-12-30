//! Which avatar Home shows, read from the state alone: for Home, and for the process that takes it out on the desktop.
use crate::state::Snapshot;

/// The avatar whose character Home shows: the one worn, unless it is switched off or drawn plainly (Optimized).
pub fn on_home(snap: &Snapshot) -> Option<&str> {
    if !snap.settings.home.character || snap.settings.orbit.rendering.is_optimized() {
        return None;
    }
    // (The one of `home_character::from_file` is worn by nobody, and goes out on the desktop all the same.)
    static BY_FILE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *BY_FILE.get_or_init(|| orbiters_home::developer_switches() && std::env::var_os("ORBITERS_SHOW_CHARACTER").is_some()) {
        return Some("avtr_00000000-0000-0000-0000-000000000000");
    }
    super::public_avatars::worn_now(snap).filter(|id| orbiters_core::contracts::avatar_gun::is_avatar_id(id))
}
