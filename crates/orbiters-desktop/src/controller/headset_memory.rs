//! The memory N4N0's overlay in a Mac's headset shares with the program that shows it (`orbiters_openvr::headset`): made here once the engine asks for it, the same for the
//! headset without a game and for every game. A service that starts again finds the one a running game still has, and the overlay goes on in it.

#[cfg(target_os = "macos")]
use orbiters_core::locks::*;

/// Its name, one for each of N4N0's own folders: a second N4N0 over another folder has another.
#[cfg(target_os = "macos")]
fn name_of(folder: &std::path::Path) -> String {
    use sha2::Digest as _;
    let of = sha2::Sha256::digest(folder.as_os_str().as_encoded_bytes());
    format!("/n4n0-{}", of[..8].iter().map(|b| format!("{b:02x}")).collect::<String>()) // i18n: not shown (a name in memory)
}

#[cfg(target_os = "macos")]
static THERE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// The memory, made if it is not there; none where that failed (and is said in the log).
#[cfg(target_os = "macos")]
pub(crate) fn name() -> Option<String> {
    use orbiters_openvr::headset::file;
    let name = name_of(&orbiters_core::paths::local_data_root());
    let mut there = THERE.locked();
    if !*there && !file::is_there(&name) {
        if let Err(e) = file::make(&name) {
            orbiters_core::log_warn!("the memory of the headset's overlay could not be made: {e}", e = e); // i18n: not shown (the log)
            return None;
        }
    }
    *there = true;
    Some(name)
}

/// What the engine's `--panel` takes for it.
pub(crate) fn panel() -> Option<String> {
    #[cfg(target_os = "macos")]
    return name().map(|name| format!("shm:{name}")); // i18n: not shown (a program's option)
    #[cfg(not(target_os = "macos"))]
    None
}

/// Whether it is there from before this service, whose engine was not asked yet: only one that shows the overlay is ever given it.
pub(crate) fn left() -> bool {
    #[cfg(target_os = "macos")]
    return orbiters_openvr::headset::file::is_there(&name_of(&orbiters_core::paths::local_data_root()));
    #[cfg(not(target_os = "macos"))]
    false
}

/// The tests of one process share its name.
#[cfg(all(test, target_os = "macos"))]
pub(crate) static ONE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// N4N0 quits, and no game in the headset has it: it goes. (Who still has it keeps it to their own end.)
#[cfg(target_os = "macos")]
pub(crate) fn over() {
    let mut there = THERE.locked();
    if std::mem::take(&mut *there) {
        orbiters_openvr::headset::file::unlink(&name_of(&orbiters_core::paths::local_data_root()));
    }
}
