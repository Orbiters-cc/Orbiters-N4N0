//! What the headset says while VRChat has no picture in it yet: a file of words in the person's language, written before each start in VR and read by obelisk-cli
//! (`--vr-words`, the fork's `docs/PANEL.md`), with N4N0's own reasons for the failures it knows.

use super::obelisk_cli;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::mac_vr::Link;
use orbiters_i18n::tr;
use serde_json::{json, Value};
use std::path::Path;

/// The codes a start fails with that N4N0 has words for ([`obelisk_cli::words`]).
const CODES: [&str; 21] = [ // i18n: not shown (a program's codes)
    "not_signed_in", "sign_in_expired", "login_expired", "other_account", "not_owned", "network", "rate_limited", "keychain_unavailable", "already_running",
    "another_game_running", "busy", "cloud_conflict", "cloud_sync_failed", "vr_not_installed", "vr_update_needed", "vr_busy", "vr_unavailable", "vr_no_connection",
    "vr_failed", "not_paired", "headset_offline",
];

/// Those of a start whose picture goes over `link`. A code without words of ours is not there: the headset then says only that VRChat could not start.
fn texts(link: Link) -> Value {
    let mut reasons: serde_json::Map<String, Value> = CODES
        .iter()
        .map(|code| {
            let over_wifi = (link == Link::Wifi).then(|| obelisk_cli::words_over_wifi(code)).flatten();
            (code.to_string(), over_wifi.unwrap_or_else(|| obelisk_cli::words(code, "")).into())
        })
        .collect();
    // (Said elsewhere in N4N0, where more than the code is known.)
    for (code, words) in [
        ("engine_files", tr("What runs VRChat on this Mac is not whole: press Repair on Home.")),
        ("not_installed", tr("VRChat is not set up on this Mac yet.")),
        ("game_crashed", tr("VRChat closed shortly after it started. If it crashed, press Play again.")),
    ] {
        reasons.insert(code.into(), words.into());
    }
    json!({
        "title": "VRChat", // i18n: not shown (a name)
        "connecting": tr("Connected. Getting ready"),
        // (`{percent}` is put in by the program.)
        "updating": tr("Downloading: {percent} %"),
        "steam": tr("Starting Steam"),
        "starting": tr("Starting VRChat"),
        "loading": tr("VRChat is loading"),
        "waiting": tr("VRChat is busy. It goes on in a moment"),
        "ended": tr("VRChat has ended"),
        "failed": tr("VRChat could not start"),
        "failed_reasons": reasons,
    })
}

/// Writes them to `file` as they are now; its path, or none when that failed: the start goes on, and the headset has the program's English words.
pub(super) fn write(file: &Path, link: Link) -> Option<String> {
    let written = orbiters_core::write_atomic(file, texts(link).to_string().as_bytes());
    let there = written.is_ok();
    written.or_log("the headset's words were not written"); // i18n: not shown (the log)
    file.to_str().filter(|_| there).map(str::to_owned)
}
