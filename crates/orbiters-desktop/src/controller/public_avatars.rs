//! Public Avatars (batch 1201 E, `docs/public-avatars.md`): the service's side of the gallery the window's Home and the
//! menus' All tools open. It asks the avatar databases ([`orbiters_core::avatar_search`], one searcher for the app, so the
//! window and the menus share its pacing and what it keeps) and VRChat's featured avatars, and it puts an avatar on when the
//! person presses Equip, and only then: VRChat is asked first whether the avatar is public (one VRChat no longer lists as
//! public is hidden from every search from then on), then the avatar is put on the way the app always does
//! ([`Controller::avatar_gun_wear`]: VRChat's API with the person's sign-in, held as done once VRChat names it, OSC's
//! `/avatar/change` if VRChat did not follow). Nothing is sent from the account but that one selection.

use super::{Controller, Shared};
use orbiters_core::avatar_search::Searcher;
use orbiters_core::locks::*;
use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock};

/// A press of the gallery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// Equip pressed on this avatar (its name, for what the page says).
    Equip { id: String, name: String },
}

/// What the gallery shows of the last Equip.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub equip: Option<Equip>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Equip {
    pub id: String,
    pub name: String,
    pub state: EquipState,
    /// Bumped at each press: a late answer to an older one changes nothing.
    pub serial: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EquipState {
    Busy,
    Worn,
    Failed(Why),
}

/// Why an avatar could not be put on, each with what to do about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// The server does not offer VRChat's sign-in to this Orbiters account now.
    Gated,
    /// Not signed in to VRChat in the app.
    SignIn,
    /// VRChat is not running on this computer.
    NotRunning,
    /// VRChat has not said yet who plays (it is still loading).
    NotLoaded,
    /// VRChat plays with another account than the one signed in here.
    OtherAccount,
    /// A 3D picture is being taken.
    Capturing,
    /// VRChat says it is not public, or no longer there.
    NotPublic,
    /// VRChat did not switch to it.
    DidNotFollow,
    /// VRChat asks to slow down.
    RateLimited { seconds: u64 },
    /// Anything else, in its words.
    Failed(String),
}

pub const SIGN_IN: &str = mark("Sign in to VRChat in Orbiters - N4N0 to equip avatars: Settings, VRChat account.");
pub const GATED: &str = mark("VRChat sign-in isn't available for your Orbiters account right now, and equipping needs it.");
pub const NOT_RUNNING: &str = mark("Start VRChat first, then press Equip.");
pub const NOT_LOADED: &str = mark("VRChat hasn't said who's playing yet. Wait until you're in a world, then press Equip again.");
pub const OTHER_ACCOUNT: &str = mark("VRChat is playing with another account than the one signed in here. Sign in here with the account you play with.");
pub const CAPTURING: &str = mark("A 3D picture is being taken. Equip once it's done.");
pub const NOT_PUBLIC: &str = mark("VRChat says this avatar isn't public anymore, so it can't be worn. It's hidden from your searches now.");
pub const DID_NOT_FOLLOW: &str = mark("VRChat didn't switch to it. Try again, or pick it in VRChat's own menu.");

impl Why {
    pub fn says(&self) -> String {
        match self {
            Why::Gated => tr(GATED).into(),
            Why::SignIn => tr(SIGN_IN).into(),
            Why::NotRunning => tr(NOT_RUNNING).into(),
            Why::NotLoaded => tr(NOT_LOADED).into(),
            Why::OtherAccount => tr(OTHER_ACCOUNT).into(),
            Why::Capturing => tr(CAPTURING).into(),
            Why::NotPublic => tr(NOT_PUBLIC).into(),
            Why::DidNotFollow => tr(DID_NOT_FOLLOW).into(),
            Why::RateLimited { seconds } => orbiters_i18n::fill(tr(mark("VRChat asks to slow down. Try again in {seconds} s.")), &[("seconds", seconds)]),
            Why::Failed(why) => orbiters_i18n::fill(tr(mark("Couldn't equip it: {why}")), &[("why", why)]),
        }
    }

    /// Settings' VRChat account is where it is put right.
    pub fn signs_in(&self) -> bool {
        matches!(self, Why::SignIn | Why::OtherAccount)
    }
}

/// Whether Equip can be pressed now, else why not: VRChat's sign-in here, VRChat running with that very account (its own
/// log says who plays), no 3D picture being taken.
pub fn ready(snap: &crate::state::Snapshot) -> Result<(), Why> {
    if !snap.vrchat_login.allowed {
        return Err(Why::Gated);
    }
    let Some(user) = snap.vrchat_login.user.as_ref() else { return Err(Why::SignIn) };
    if !snap.vrchat.running {
        return Err(Why::NotRunning);
    }
    let w = &snap.vrchat.world;
    let Some(playing) = w.local_player.as_ref().and_then(|me| w.players.iter().find(|(_, n)| *n == me).map(|(id, _)| id)) else { return Err(Why::NotLoaded) };
    if *playing != user.id {
        return Err(Why::OtherAccount);
    }
    if snap.is_capturing() || snap.capture.state == crate::state::CaptureState::Stopping {
        return Err(Why::Capturing);
    }
    Ok(())
}

/// The app's one searcher of the avatar databases.
pub(crate) fn searcher() -> &'static Mutex<Searcher> {
    static SEARCHER: OnceLock<Mutex<Searcher>> = OnceLock::new();
    SEARCHER.get_or_init(|| {
        #[cfg(test)]
        {
            // Tests reach no database: a searcher with no contact asks none.
            Mutex::new(Searcher::new(std::sync::Arc::new(Unreachable), None, false))
        }
        #[cfg(not(test))]
        {
            Mutex::new(Searcher::default())
        }
    })
}

/// How long an avatar's details are kept (its record, its builds' sizes).
const DETAILS_KEEP: std::time::Duration = std::time::Duration::from_secs(1800);

/// One avatar's details: VRChat's record now (`/avatars/{id}`), and what VRChat measured of each current build's file
/// (`/analysis/{file}/{version}`: sizes, counts), each asked at the client's pace; kept half an hour. None: not public, or
/// gone. A build whose measure cannot be had keeps its sizes unknown.
pub(super) fn details(source: &orbiters_core::vrchat_source::Source, id: &str) -> anyhow::Result<Option<orbiters_core::avatar_search::Details>> {
    use orbiters_core::avatar_search::Details;
    type Kept = std::collections::HashMap<String, (std::time::Instant, Option<Details>)>;
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    if let Some((at, d)) = kept.locked().get(id) {
        if at.elapsed() < DETAILS_KEEP {
            return Ok(d.clone());
        }
    }
    let details = match source.avatar_now(id)? {
        Some(a) => Details::from_vrchat(&a),
        None => None,
    };
    let details = details.map(|mut d| {
        let current: Vec<usize> = d.builds.iter().enumerate().filter(|(_, b)| b.variant != "security").map(|(i, _)| i).collect();
        let mut seen = Vec::new();
        for i in current {
            let b = &d.builds[i];
            if seen.contains(&(b.platform, b.variant.clone())) {
                continue;
            }
            seen.push((b.platform, b.variant.clone()));
            let Some((file, version)) = b.file.clone() else { continue };
            match source.file_analysis(&file, version) {
                Ok(Some(a)) => d.measured(i, &a),
                Ok(None) => {}
                // A rate limit: the rest stay unknown for now.
                Err(e) if matches!(e.downcast_ref::<orbiters_core::vrchat_api::Error>(), Some(orbiters_core::vrchat_api::Error::RateLimited(_))) => break,
                Err(_) => {}
            }
        }
        d
    });
    let mut kept = kept.locked();
    if kept.len() >= 256 {
        kept.clear();
    }
    kept.insert(id.to_string(), (std::time::Instant::now(), details.clone()));
    Ok(details)
}

/// VRChat said over OSC that `id` is worn now: N4N0's own record of the avatars worn (Public Avatars' "You wore"), on
/// this computer only. Written only when another avatar is worn.
pub(crate) fn remember_worn(id: &str) {
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    {
        let mut last = LAST.locked();
        if last.as_deref() == Some(id) {
            return;
        }
        *last = Some(id.to_string());
    }
    if cfg!(test) {
        return;
    }
    let (id, now) = (id.to_string(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    std::thread::Builder::new()
        .name("avatars-worn".into())
        .spawn(move || orbiters_core::avatar_history::remember(&orbiters_core::avatar_history::record_path(), &id, None, now))
        .ok();
}

#[cfg(test)]
struct Unreachable;
#[cfg(test)]
impl orbiters_core::avatar_search::Transport for Unreachable {
    fn get(&self, url: &str, _: &str) -> Result<orbiters_core::avatar_search::Answer, String> {
        panic!("a test asked an avatar database: {url}"); // i18n: not shown (a test's failure)
    }
}

impl Controller {
    pub fn public_avatars_command(self: &Shared, command: Command) {
        match command {
            Command::Equip { id, name } => self.public_avatar_equip(id, name),
        }
    }

    fn public_avatar_equip(self: &Shared, id: String, name: String) {
        if !orbiters_core::contracts::avatar_gun::is_avatar_id(&id) {
            return;
        }
        let mut serial = 0;
        let mut go = false;
        self.update_if(|s| {
            if s.public_avatars.equip.as_ref().is_some_and(|e| e.state == EquipState::Busy) {
                return false;
            }
            serial = s.public_avatars.equip.as_ref().map_or(1, |e| e.serial + 1);
            let state = match ready(s) {
                Ok(()) => {
                    go = true;
                    EquipState::Busy
                }
                Err(why) => EquipState::Failed(why),
            };
            s.public_avatars.equip = Some(Equip { id: id.clone(), name: name.clone(), state, serial });
            true
        });
        if !go {
            return;
        }
        let ctl = self.clone();
        let account = self.view().vrchat_login.user.as_ref().map(|u| u.id.clone());
        std::thread::Builder::new()
            .name("public-avatar-equip".into())
            .spawn(move || {
                log_info!("public avatars: equipping {id} (the person's press)", id = id); // i18n: not shown (a log's line)
                let state = ctl.public_avatar_wear(&id, serial, account);
                if let EquipState::Failed(why) = &state {
                    log_warn!("public avatars: {id} not equipped: {why:?}", id = id, why = why); // i18n: not shown (a log's line)
                }
                ctl.update_if(|s| {
                    let Some(e) = s.public_avatars.equip.as_mut().filter(|e| e.serial == serial) else { return false };
                    e.state = state.clone();
                    true
                });
            })
            .ok();
    }

    /// On the equip's thread: VRChat asked whether `id` is public, then asked to put it on, while this press is the last one
    /// and the account is the one it was made with.
    fn public_avatar_wear(self: &Shared, id: &str, serial: u64, account: Option<String>) -> EquipState {
        let source = self.vrchat_source();
        if !source.direct_available() {
            return EquipState::Failed(Why::SignIn);
        }
        match source.avatar_seen(id) {
            Ok(Some(a)) if a.public() => {}
            Ok(_) => {
                searcher().locked().hide(id);
                return EquipState::Failed(Why::NotPublic);
            }
            Err(e) => {
                return EquipState::Failed(match e.downcast_ref::<orbiters_core::vrchat_api::Error>() {
                    Some(orbiters_core::vrchat_api::Error::RateLimited(wait)) => Why::RateLimited { seconds: wait.as_secs().max(1) },
                    Some(orbiters_core::vrchat_api::Error::Unauthorized | orbiters_core::vrchat_api::Error::Disabled) => Why::SignIn,
                    _ => Why::Failed(e.to_string()),
                });
            }
        }
        let permitted = || {
            let snap = self.view();
            snap.public_avatars.equip.as_ref().is_some_and(|e| e.serial == serial) && snap.vrchat_login.user.as_ref().map(|u| u.id.clone()) == account && ready(&snap).is_ok()
        };
        if self.avatar_gun_wear(id, permitted) {
            EquipState::Worn
        } else if !permitted() {
            // What changed meanwhile says why.
            EquipState::Failed(ready(&self.view()).err().unwrap_or(Why::DidNotFollow))
        } else {
            EquipState::Failed(Why::DidNotFollow)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing() -> crate::state::Snapshot {
        let mut s = crate::state::Snapshot::new(Default::default());
        s.vrchat_login.allowed = true;
        s.vrchat_login.user = Some(serde_json::from_value(serde_json::json!({"id": "usr_test", "displayName": "Tester"})).unwrap());
        s.vrchat.running = true;
        s.vrchat.world.local_player = Some("Tester".into());
        s.vrchat.world.players.insert("usr_test".into(), "Tester".into());
        s
    }

    /// Equip asks for VRChat's sign-in here and VRChat playing with that very account, not while a 3D picture is taken; each
    /// refusal says what to do.
    #[test]
    fn equip_is_ready_only_with_the_account_that_plays() {
        assert_eq!(ready(&playing()), Ok(()));
        let mut s = playing();
        s.vrchat_login.allowed = false;
        assert_eq!(ready(&s), Err(Why::Gated));
        let mut s = playing();
        s.vrchat_login.user = None;
        assert_eq!(ready(&s), Err(Why::SignIn));
        let mut s = playing();
        s.vrchat.running = false;
        assert_eq!(ready(&s), Err(Why::NotRunning));
        let mut s = playing();
        s.vrchat.world.local_player = None;
        assert_eq!(ready(&s), Err(Why::NotLoaded));
        let mut s = playing();
        s.vrchat_login.user.as_mut().unwrap().id = "usr_other".into();
        assert_eq!(ready(&s), Err(Why::OtherAccount));
        let mut s = playing();
        s.capture.state = crate::state::CaptureState::Recording;
        assert_eq!(ready(&s), Err(Why::Capturing));
        for why in [Why::Gated, Why::SignIn, Why::NotRunning, Why::NotLoaded, Why::OtherAccount, Why::Capturing, Why::NotPublic, Why::DidNotFollow, Why::RateLimited { seconds: 4 }, Why::Failed("x".into())] {
            assert!(!why.says().is_empty());
        }
    }

    /// A press that cannot go says why at once and sends nothing; a press while one is under way is ignored.
    #[test]
    fn a_press_that_cannot_go_says_why_and_sends_nothing() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        ctl.public_avatars_command(Command::Equip { id: "avtr_00000000-0000-4000-8000-000000000001".into(), name: "Paper Fox".into() });
        let e = ctl.view().public_avatars.equip.clone().unwrap();
        assert_eq!((e.state, e.serial, e.name.as_str()), (EquipState::Failed(Why::Gated), 1, "Paper Fox"));
        ctl.public_avatars_command(Command::Equip { id: "not an avatar".into(), name: "x".into() });
        assert_eq!(ctl.view().public_avatars.equip.as_ref().map(|e| e.serial), Some(1), "an id that is no avatar's is never sent");
        ctl.update(|s| s.public_avatars.equip.as_mut().unwrap().state = EquipState::Busy);
        ctl.public_avatars_command(Command::Equip { id: "avtr_00000000-0000-4000-8000-000000000002".into(), name: "Other".into() });
        assert_eq!(ctl.view().public_avatars.equip.as_ref().map(|e| e.serial), Some(1), "one at a time");
    }

    #[test]
    fn its_words_are_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            for words in [SIGN_IN, GATED, NOT_RUNNING, NOT_LOADED, OTHER_ACCOUNT, CAPTURING, NOT_PUBLIC, DID_NOT_FOLLOW] {
                let said = orbiters_i18n::in_language(language, || tr(words).to_string());
                assert!(said != words, "{language:?}: {words}");
            }
        }
    }
}
