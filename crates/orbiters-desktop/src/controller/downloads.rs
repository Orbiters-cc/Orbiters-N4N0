//! What stops a download the service runs, by a name both the window and the service know: the request's own for what is
//! asked of Orbiters, one of these for what there is only one of. The bytes and the ending are each download's own.

use orbiters_core::locks::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// An update of the app.
pub const UPDATE: &str = "app-update"; // i18n: not shown
/// What runs VRChat on a Mac, and VRChat by it.
pub const ENGINE: &str = "vrchat-engine"; // i18n: not shown
/// VR's parts on a Mac.
pub const MAC_VR: &str = "mac-vr"; // i18n: not shown
/// VRCVideoCacher from its publisher.
pub const VIDEO_CACHER: &str = "video-cacher"; // i18n: not shown

/// The build of the person's own avatar `id`, from VRChat.
pub fn avatar(id: &str) -> String {
    format!("avatar-build {id}") // i18n: not shown
}

static STOPS: Mutex<BTreeMap<String, Arc<AtomicBool>>> = Mutex::new(BTreeMap::new());

/// Stops the download `id`. One asked for that still waits for its turn finds itself stopped then.
pub fn stop(id: &str) {
    stop_of(id).store(true, Ordering::Relaxed);
}

pub(crate) fn stop_of(id: &str) -> Arc<AtomicBool> {
    STOPS.locked().entry(id.to_string()).or_default().clone()
}

/// A download there is one of starts: a stop pressed for an earlier one is not its own.
pub(crate) fn begin(id: &str) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    STOPS.locked().insert(id.to_string(), stop.clone());
    stop
}

pub(crate) fn ended(id: &str) {
    STOPS.locked().remove(id);
}

/// The app quits.
pub(super) fn stop_all() {
    for stop in STOPS.locked().values() {
        stop.store(true, Ordering::Relaxed);
    }
}
