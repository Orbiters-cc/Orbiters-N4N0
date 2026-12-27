//! "No 3D picture of this world yet" with an avatar that cannot take one (batch 1129, stream D): when the avatar worn is known
//! to have no capture kit (VRChat's tree says so, [`crate::state::Snapshot::worn_kit`]), the notice gains one small button that
//! puts on one that has: the person's own upload with N4N0 and its capture kit that they wore last (Orbiters Toolkit's
//! manifests in [`orbiters_core::paths::avatars_dir`], ranked by when this computer last saw each worn, then by upload), else
//! the public N4N0 demo avatar. Its label says which. The change is the person's own press, made the way the avatar gun makes
//! its changes today (VRChat's API with the person's VRChat sign-in, else OSC's `/avatar/change`, held as done only once VRChat
//! names the avatar: `Controller::avatar_gun_wear`); once done the notice is as it always was, "Take a 3D picture" under
//! its words.

use super::explorer::{now_ms, WorldNotice, NOTICE_MS};
use super::Shared;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_i18n::{fill, mark, tr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The public N4N0 demo avatar: N4N0 and its capture kit on it, for anyone to wear.
pub const DEMO_AVATAR_ID: &str = "avtr_4f3b5bc4-87f0-4872-bc7e-22c5c071fdcf";
pub const SWITCH_TO: &str = mark("Switch to {avatar}");
pub const WEAR_DEMO: &str = mark("Wear the N4N0 demo avatar");
pub const SWITCHING: &str = mark("Switching avatar…");
pub const NOT_SWITCHED: &str = mark("Could not switch");
/// Why it is offered (the window's hover).
pub const SWITCH_WHY: &str = mark("Your avatar has no capture kit: 3D pictures need an avatar with N4N0.");
/// How long the switch may take: VRChat asked, then waited for, twice (the API, then OSC), and a little more.
const SWITCH_MS: u64 = orbiters_contracts::avatar_gun::CHANGE_WAIT_S * 2000 + 4000;
/// How long a failure stays said.
const FAILED_MS: u64 = 8000;
/// Avatars remembered as worn (the oldest go first).
const REMEMBERED: usize = 64;

/// The notice's switch: to which avatar, and how it goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switch {
    pub avatar_id: String,
    /// The person's own avatar's name; none for the demo avatar.
    pub name: Option<String>,
    #[serde(default)]
    pub state: SwitchState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwitchState {
    #[default]
    Offered,
    Switching,
    /// VRChat did not follow; whether the person is signed in to VRChat here (what to do differs).
    Failed { signed_in: bool },
}

impl Switch {
    /// Its button's words.
    pub fn label(&self) -> String {
        match (self.state, &self.name) {
            (SwitchState::Switching, _) => tr(SWITCHING).to_string(),
            (SwitchState::Failed { .. }, _) => tr(NOT_SWITCHED).to_string(),
            (SwitchState::Offered, Some(name)) => fill(tr(SWITCH_TO), &[("avatar", name)]),
            (SwitchState::Offered, None) => tr(WEAR_DEMO).to_string(),
        }
    }

    /// What it says on hover: why it is offered, or why it did not work.
    pub fn hint(&self) -> &'static str {
        match self.state {
            SwitchState::Failed { signed_in } => super::avatar_gun::Failure::DidNotFollow { signed_in }.says(),
            _ => tr(SWITCH_WHY),
        }
    }

    /// It takes a press (it is not under way).
    pub fn pressable(&self) -> bool {
        self.state != SwitchState::Switching
    }
}

/// When this computer last saw each avatar with the capture kit worn (Unix seconds), on disk.
#[derive(Default, Serialize, Deserialize)]
struct Worn {
    avatars: BTreeMap<String, u64>,
}

fn worn_path() -> PathBuf {
    orbiters_core::paths::local_data_root().join("avatars-worn.json")
}

fn read_worn(path: &Path) -> BTreeMap<String, u64> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Worn>(&b).ok()).map(|w| w.avatars).unwrap_or_default()
}

/// Whether `manifest` is of an avatar with N4N0 and its capture kit.
fn carries_kit(manifest: &orbiters_contracts::avatar::AvatarManifest) -> bool {
    manifest.n4n0.is_some() && manifest.parameters.iter().any(|p| p.name == orbiters_core::osc::RECORD_PARAMETER)
}

/// The avatar to offer: of the manifests in `dir` (the person's own uploads), one with N4N0 and its capture kit and a name,
/// not the one worn (`wearing`), the last seen worn (`worn`), else the last uploaded; else the demo avatar.
pub fn target(dir: &Path, worn: &BTreeMap<String, u64>, wearing: Option<&str>) -> Switch {
    let mut mine: Vec<(u64, String, String, String)> = Vec::new();
    for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
        let Some(m) = std::fs::read_to_string(&path).ok().and_then(|t| orbiters_contracts::avatar::AvatarManifest::parse(&t).ok()) else { continue };
        let Some(name) = m.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) else { continue };
        if !carries_kit(&m) || !orbiters_contracts::avatar_gun::is_avatar_id(&m.avatar_id) || Some(m.avatar_id.as_str()) == wearing || m.avatar_id == DEMO_AVATAR_ID {
            continue;
        }
        let seen = worn.get(&m.avatar_id).copied().unwrap_or(0);
        mine.push((seen, m.written_utc.clone().unwrap_or_default(), m.avatar_id.clone(), name.to_string()));
    }
    // The last seen worn first; never seen, the last uploaded (`written_utc` is ISO 8601: it sorts as text).
    mine.sort_by(|a, b| (b.0, &b.1).cmp(&(a.0, &a.1)));
    match mine.into_iter().next() {
        Some((_, _, avatar_id, name)) => Switch { avatar_id, name: Some(name), state: SwitchState::Offered },
        None => Switch { avatar_id: DEMO_AVATAR_ID.into(), name: None, state: SwitchState::Offered },
    }
}

/// The avatar last remembered worn, so that the file is written only when another one is.
static LAST_REMEMBERED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The avatar `id` is worn, with the capture kit: remembered (only one of the person's own uploads, by its manifest).
pub(super) fn remember_worn(id: &str) {
    remember_worn_in(id, &orbiters_core::paths::avatars_dir(), &worn_path());
}

fn remember_worn_in(id: &str, avatars: &Path, path: &Path) {
    {
        let mut last = LAST_REMEMBERED.locked();
        if last.as_deref() == Some(id) {
            return;
        }
        *last = Some(id.to_string());
    }
    let file = avatars.join(orbiters_contracts::avatar::file_name(id));
    let mine = std::fs::read_to_string(file).ok().and_then(|t| orbiters_contracts::avatar::AvatarManifest::parse(&t).ok()).is_some_and(|m| m.avatar_id == id && carries_kit(&m));
    if !mine {
        return;
    }
    let mut avatars = read_worn(path);
    avatars.insert(id.to_string(), now_ms() / 1000);
    while avatars.len() > REMEMBERED {
        let Some(oldest) = avatars.iter().min_by_key(|(_, at)| **at).map(|(id, _)| id.clone()) else { break };
        avatars.remove(&oldest);
    }
    if let Ok(bytes) = serde_json::to_vec(&Worn { avatars }) {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).or_log("a folder could not be made");
        }
        orbiters_core::write_atomic(path, &bytes).or_log("a file could not be written");
    }
}

/// The switch the notice shows with the avatar worn as VRChat says it (`kit`: whether it has the capture kit): offered only on
/// one known without; one under way or that failed stays until it ends.
pub(super) fn follow(notice: &mut WorldNotice, kit: Option<bool>, wearing: Option<&str>, avatars: &Path) -> bool {
    let wanted = match (&notice.switch, kit) {
        (Some(s), _) if s.state != SwitchState::Offered => return false,
        (Some(_), Some(false)) => return false,
        (None, Some(false)) => Some(target(avatars, &read_worn(&worn_path()), wearing)),
        _ => None,
    };
    let changed = notice.switch != wanted;
    notice.switch = wanted;
    changed
}

/// The notice stays at least `ms` from now, its fade in where it was.
fn keep(notice: &mut WorldNotice, ms: u64) {
    let until = now_ms() + ms;
    if until > notice.until_ms {
        notice.for_ms += until - notice.until_ms;
        notice.until_ms = until;
    }
}

impl super::Controller {
    /// The notice's switch pressed (on notice `id`): VRChat asked to put its avatar on, the person's own press.
    pub(super) fn notice_switch(self: &Shared, id: u64) {
        let mut target = None;
        self.update_if(|s| {
            let Some(n) = s.explorer.notice.as_mut().filter(|n| n.id == id) else { return false };
            let Some(sw) = n.switch.as_mut().filter(|sw| sw.pressable()) else { return false };
            sw.state = SwitchState::Switching;
            target = Some(sw.avatar_id.clone());
            keep(n, SWITCH_MS);
            true
        });
        let Some(avatar) = target else { return };
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("notice-switch".into())
            .spawn(move || {
                log_info!("world notice: switching to {avatar} (the person's press)", avatar = avatar); // i18n: not shown (a log's line)
                let worn = orbiters_core::vrchat_api::through::carry::pressed(|| ctl.avatar_gun_wear(&avatar, || true));
                let signed_in = ctl.vrchat_source().direct_available();
                ctl.update_if(|s| {
                    let Some(n) = s.explorer.notice.as_mut().filter(|n| n.id == id) else { return false };
                    if worn {
                        // As it always was: "Take a 3D picture" under its words, for its whole time again.
                        n.switch = None;
                        keep(n, NOTICE_MS);
                    } else if let Some(sw) = n.switch.as_mut() {
                        sw.state = SwitchState::Failed { signed_in };
                        keep(n, FAILED_MS);
                    }
                    true
                });
            })
            .or_log("a thread could not be started");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own under the test process's temporary roots (never the person's).
    fn scratch(name: &str) -> PathBuf {
        let dir = orbiters_core::paths::local_data_root().join("notice-switch-tests").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn manifest(dir: &Path, id: &str, name: &str, kit: bool, written: &str) {
        let mut parameters = vec![serde_json::json!({ "name": "Hoodie", "type": "bool" })];
        if kit {
            parameters.push(serde_json::json!({ "name": orbiters_core::osc::RECORD_PARAMETER, "type": "bool" }));
        }
        let m = serde_json::json!({ "format": orbiters_contracts::avatar::FORMAT, "version": 1, "avatar_id": id, "name": name, "written_utc": written,
            "parameters": parameters, "n4n0": { "screen": 0, "text_sync": 8 } });
        std::fs::write(dir.join(orbiters_contracts::avatar::file_name(id)), m.to_string()).unwrap();
    }

    fn id(n: u32) -> String {
        format!("avtr_00000000-0000-4000-8000-{n:012}")
    }

    /// The person's own N4N0 avatar worn last is offered by its name; never seen worn, the last uploaded; one without the kit,
    /// the one worn now, or nothing of theirs: the demo avatar.
    #[test]
    fn the_avatar_offered_is_their_own_worn_last_else_the_demo() {
        let dir = scratch("offered");
        assert_eq!(target(&dir, &BTreeMap::new(), None), Switch { avatar_id: DEMO_AVATAR_ID.into(), name: None, state: SwitchState::Offered });
        manifest(&dir, &id(1), "Moss Golem", true, "2026-10-01T10:00:00Z");
        manifest(&dir, &id(2), "Paper Fox", true, "2026-11-01T10:00:00Z");
        manifest(&dir, &id(3), "No Kit", false, "2026-11-20T10:00:00Z");
        let offered = target(&dir, &BTreeMap::new(), None);
        assert_eq!((offered.avatar_id.as_str(), offered.name.as_deref()), (id(2).as_str(), Some("Paper Fox")), "never seen worn: the last uploaded");
        let worn = BTreeMap::from([(id(1), 1_700_000_000u64)]);
        assert_eq!(target(&dir, &worn, None).name.as_deref(), Some("Moss Golem"), "the one worn last");
        assert_eq!(target(&dir, &worn, Some(&id(1))).name.as_deref(), Some("Paper Fox"), "not the one worn now");
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            assert_eq!(target(&dir, &worn, None).label(), "Switch to Moss Golem");
            assert_eq!(target(&scratch("none"), &worn, None).label(), "Wear the N4N0 demo avatar");
        });
    }

    /// Only an avatar of the person's own with the kit is remembered worn, and only when it is another than the last.
    #[test]
    fn only_their_own_kit_avatars_are_remembered_worn() {
        let dir = scratch("remembered");
        let file = dir.join("worn.json");
        manifest(&dir, &id(5), "Moss Golem", true, "2026-10-01T10:00:00Z");
        manifest(&dir, &id(6), "No Kit", false, "2026-10-01T10:00:00Z");
        remember_worn_in(&id(6), &dir, &file);
        remember_worn_in("avtr_someone_elses", &dir, &file);
        assert!(read_worn(&file).is_empty());
        remember_worn_in(&id(5), &dir, &file);
        assert_eq!(read_worn(&file).keys().cloned().collect::<Vec<_>>(), [id(5)]);
    }

    fn notice() -> WorldNotice {
        WorldNotice { id: 3, world_id: "wrld_x".into(), world_name: String::new(), earns: None, until_ms: now_ms() + NOTICE_MS, for_ms: NOTICE_MS, switch: None, off: false }
    }

    /// The switch shows only while the avatar worn is known without the kit; not known, or with it, the notice is as before.
    /// One under way stays whatever is said meanwhile.
    #[test]
    fn the_switch_follows_what_vrchat_says_of_the_avatar_worn() {
        let dir = scratch("follows");
        let mut n = notice();
        assert!(!follow(&mut n, None, None, &dir) && n.switch.is_none(), "not known: nothing");
        assert!(!follow(&mut n, Some(true), None, &dir) && n.switch.is_none(), "with the kit: nothing");
        assert!(follow(&mut n, Some(false), None, &dir));
        assert_eq!(n.switch.as_ref().map(|s| s.avatar_id.as_str()), Some(DEMO_AVATAR_ID));
        n.switch.as_mut().unwrap().state = SwitchState::Switching;
        assert!(!follow(&mut n, Some(true), None, &dir) && n.switch.is_some(), "under way: stays");
        n.switch.as_mut().unwrap().state = SwitchState::Offered;
        assert!(follow(&mut n, Some(true), None, &dir) && n.switch.is_none(), "the kit is there now: gone");
    }

    /// Kept up for the switch: its time grows, and where it faded in stays where it was.
    #[test]
    fn a_notice_kept_longer_does_not_fade_in_again() {
        let mut n = notice();
        let came = n.until_ms - n.for_ms;
        keep(&mut n, SWITCH_MS);
        assert_eq!(n.until_ms - n.for_ms, came);
        assert!(n.until_ms >= now_ms() + SWITCH_MS - 50);
    }

    #[test]
    fn its_words_are_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            for words in [SWITCH_TO, WEAR_DEMO, SWITCHING, NOT_SWITCHED, SWITCH_WHY] {
                let said = orbiters_i18n::in_language(language, || tr(words).to_string());
                assert!(said != words, "{language:?}: {words}");
            }
        }
    }
}
