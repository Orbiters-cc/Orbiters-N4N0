//! `controller::public_avatars`'s part of the state (moved here unchanged: the state is below the service, `layers`).

use crate::osc_off::{osc_off_short, OscOff};
use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};

/// What the gallery shows of the last Equip.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub equip: Option<Equip>,
    /// The account's avatar favourites (batch 1216 [15]).
    #[serde(default)]
    pub favorites: Favorites,
    /// The avatar the account wears, kept also while VRChat does not run (`controller/wearing.rs`, batch 1252).
    #[serde(default)]
    pub wears: Option<Wears>,
    /// What was so as the last Equip was pressed.
    #[serde(default)]
    pub pressed: Option<Pressed>,
}

/// Beside [`Equip`], of the same serial: whose press it was, and what the game had last said it wears by then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pressed {
    pub serial: u64,
    pub user: Option<String>,
    pub game: Option<String>,
}

/// An avatar worn, and by which VRChat account (`None`: the last one worn on this computer, whoever wore it).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wears {
    pub user: Option<String>,
    pub avatar: String,
}

/// The avatar worn now: the game's own word while VRChat runs, else what VRChat last said of the account signed in. A local test
/// avatar (`local:…`) is told as it is.
pub fn worn_now(s: &crate::state::Snapshot) -> Option<&str> {
    if let Some(id) = s.n4n0.avatar_id.as_deref().filter(|_| s.vrchat.running) {
        return Some(id);
    }
    selected(s)
}

/// The avatar to draw, wherever it is drawn: the one just pressed, before VRChat has said anything of it, else the one worn. Refused or
/// not followed, it is the one worn again. For pictures alone: what is kept, sent or asked of VRChat is [`worn_now`]'s.
pub fn drawn(s: &crate::state::Snapshot) -> Option<&str> {
    pressed(s).or_else(|| worn_now(s))
}

/// The avatar pressed, while it goes before what is known to be worn: until VRChat answered, and from its yes until the game has said
/// another word than the one it had said before.
pub fn pressed(s: &crate::state::Snapshot) -> Option<&str> {
    let e = s.public_avatars.equip.as_ref()?;
    let then = s.public_avatars.pressed.as_ref().filter(|p| p.serial == e.serial);
    if let (Some(by), Some(now)) = (then.and_then(|p| p.user.as_ref()), &s.vrchat_login.user) {
        if *by != now.id {
            return None;
        }
    }
    let goes_before = match e.state {
        EquipState::Busy => true,
        // (Said by the game since, it is what is selected as well: `controller/wearing.rs`.)
        EquipState::Worn | EquipState::Chosen => selected(s) == Some(e.id.as_str()) && then.is_some_and(|p| p.game == s.n4n0.avatar_id),
        EquipState::Failed(_) => false,
    };
    goes_before.then_some(e.id.as_str())
}

/// What VRChat last said the account signed in wears: before the game that runs has a word of its own.
pub fn selected(s: &crate::state::Snapshot) -> Option<&str> {
    let w = s.public_avatars.wears.as_ref()?;
    let theirs = match (&w.user, &s.vrchat_login.user) {
        (Some(wore), Some(now)) => *wore == now.id,
        _ => true,
    };
    theirs.then_some(w.avatar.as_str())
}

/// The account that wears it: the one the game that runs is signed in with, else the one signed in here. None: not known.
pub fn wearer(s: &crate::state::Snapshot) -> Option<String> {
    let playing = s.vrchat.runs.iter().filter_map(|r| r.account_id.clone()).next().filter(|_| s.vrchat.runs.len() == 1);
    let wore = || s.public_avatars.wears.as_ref().and_then(|w| w.user.clone());
    playing.or_else(|| s.vrchat_login.user.as_ref().map(|u| u.id.clone())).or_else(wore)
}

/// The VRChat account's avatar favourites as every surface shows them: read once (kept five minutes, read again by the
/// person's Refresh), never a request per card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorites {
    /// The VRChat account they are of: another account signed in shows nothing of them.
    pub user: Option<String>,
    /// Its avatar favourite groups, in VRChat's order.
    pub groups: Vec<FavoriteGroup>,
    pub avatars: Vec<orbiters_core::vrchat_api::AvatarFavorite>,
    /// What one group holds.
    pub per_group: usize,
    /// They were read for `user`; a read is under way.
    pub read: bool,
    pub reading: bool,
    /// The last read failed, and why.
    pub failed: Option<String>,
    /// The avatar being put in or taken out now.
    pub busy: Option<String>,
    /// What the last press did.
    pub said: Option<FavoriteSaid>,
}

/// One avatar favourite group: its tag (`avatars1`…), its name, and whether the account may use it now (a group past what
/// its limits allow, VRC+ ended, is shown but takes nothing).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteGroup {
    pub tag: String,
    pub name: String,
    pub usable: bool,
}

/// What a star press did: for which avatar, in words, whether it failed; its number tells a new one from the last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteSaid {
    pub id: u64,
    pub avatar: String,
    pub words: String,
    pub failed: bool,
}

/// An avatar's star, as the account signed in has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Star {
    /// Not known: no VRChat account here, or not read yet.
    Unknown,
    Off,
    /// In the group of this tag and name.
    On { group: String, name: String },
    /// Being put in or taken out.
    Busy,
}

impl Favorites {
    /// `avatar`'s star for the account `user` signed in.
    pub fn star(&self, user: Option<&str>, avatar: &str) -> Star {
        if user.is_none() || self.user.as_deref() != user {
            return Star::Unknown;
        }
        if self.busy.as_deref() == Some(avatar) {
            return Star::Busy;
        }
        if !self.read {
            return Star::Unknown;
        }
        match self.avatars.iter().find(|f| f.avatar == avatar) {
            Some(f) => Star::On { group: f.group.clone(), name: self.group_name(&f.group).to_string() },
            None => Star::Off,
        }
    }

    /// The name of the group `tag` (its tag when unknown).
    pub fn group_name<'a>(&'a self, tag: &'a str) -> &'a str {
        self.groups.iter().find(|g| g.tag == tag).map_or(tag, |g| g.name.as_str())
    }

    /// How many avatars the group `tag` holds.
    pub fn held(&self, tag: &str) -> usize {
        self.avatars.iter().filter(|f| f.group == tag).count()
    }

    /// Whether the group `tag` takes one more: usable now, and not full.
    pub fn has_room(&self, tag: &str) -> bool {
        self.groups.iter().any(|g| g.tag == tag && g.usable) && self.held(tag) < self.per_group
    }

    /// The first group, in VRChat's order, with room for one more.
    pub fn first_with_room(&self) -> Option<&str> {
        self.groups.iter().map(|g| g.tag.as_str()).find(|t| self.has_room(t))
    }
}

/// The groups as the account may use them: those VRChat lists, and up to its limit `usable` the `avatars<n>` it does not
/// list yet (named "Favorites <n>"); a listed group past the limit is kept, not usable.
pub fn favorite_groups(listed: &[(String, String)], usable: usize) -> Vec<FavoriteGroup> {
    let number = |tag: &str| tag.strip_prefix("avatars").and_then(|n| n.parse::<usize>().ok());
    let mut out: Vec<FavoriteGroup> = listed.iter().map(|(tag, name)| FavoriteGroup { tag: tag.clone(), name: name.clone(), usable: number(tag).is_some_and(|n| n >= 1 && n <= usable) }).collect();
    for n in 1..=usable.min(32) {
        let tag = format!("avatars{n}");
        if !out.iter().any(|g| g.tag == tag) {
            out.push(FavoriteGroup { name: orbiters_i18n::fill(tr(FAVORITES_N), &[("n", &n)]), tag, usable: true });
        }
    }
    out.sort_by_key(|g| number(&g.tag).unwrap_or(usize::MAX));
    out
}

pub const FAVORITES_N: &str = mark("Favorites {n}");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Equip {
    pub id: String,
    pub name: String,
    pub state: EquipState,
    /// Bumped at each press: a late answer to an older one changes nothing.
    pub serial: u64,
    /// The avatar worn before it, when known: what Undo puts back (batch 1216 [14]).
    #[serde(default)]
    pub previous: Option<Worn>,
    /// This press is an Undo of the avatar of this id: its pane says it went back.
    #[serde(default)]
    pub undo_of: Option<String>,
    /// The VRChat account it is for, named when this computer uses several (`docs/vrchat-accounts.md`).
    #[serde(default)]
    pub account: Option<String>,
}

/// An avatar worn before, by id and name (empty when VRChat did not say it).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worn {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EquipState {
    Busy,
    /// VRChat switched to it in the game that runs.
    Worn,
    /// VRChat runs nowhere: it is the account's avatar now, and the game starts in it (VRChat's site's "Change Into
    /// Avatar", batch 1216 [14]).
    Chosen,
    Failed(Why),
}

/// How a press of Equip goes now (batch 1216 [14]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// VRChat plays with the account signed in here: switched in the game (VRChat's API, OSC if it does not follow).
    InGame,
    /// VRChat is not running: the account's avatar is chosen through VRChat's API, worn at the next start.
    Closed,
    /// VRChat plays and nobody is signed in to VRChat here: switched in the game over OSC alone, nothing asked of VRChat's API.
    Osc,
}

/// Why an avatar could not be put on, each with what to do about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// The server does not offer VRChat's sign-in to this Orbiters account now.
    Gated,
    /// Not signed in to VRChat in the app.
    SignIn,
    /// Signed in on another of the member's computers, which does it.
    Elsewhere,
    /// Whether that computer does it for this one is being asked.
    Checking,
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
    /// Asked over OSC alone ([`Route::Osc`]), VRChat did not switch to it. `heard`: its OSC is known to be on, else it may be off
    /// too; `sign_in`: signing in to VRChat is offered to this Orbiters account.
    NotFollowedByOsc { heard: bool, sign_in: bool },
    /// Nobody is signed in to VRChat here, and OSC, the one way left, is off there.
    OscOff(OscOff),
    /// VRChat asks to slow down.
    RateLimited { seconds: u64 },
    /// VRChat refuses it to this account (no build for this computer's platform, or not allowed to it).
    NotAllowed,
    /// The avatar has no PC build: VRChat on this computer cannot wear it.
    NoPcBuild,
    /// Anything else, in its words.
    Failed(String),
}

impl Why {
    /// What the log says of it: its kind, never [`Why::Failed`]'s words (VRChat's, or made while running).
    pub fn kind(&self) -> &'static str {
        match self {
            Why::Gated => "not offered to this account", // i18n: not shown (the log)
            Why::SignIn => "not signed in", // i18n: not shown (the log)
            Why::Elsewhere => "signed in on another computer", // i18n: not shown (the log)
            Why::Checking => "asking the other computer", // i18n: not shown (the log)
            Why::NotRunning => "VRChat not running", // i18n: not shown (the log)
            Why::NotLoaded => "VRChat still loading", // i18n: not shown (the log)
            Why::OtherAccount => "another account plays", // i18n: not shown (the log)
            Why::Capturing => "a 3D picture under way", // i18n: not shown (the log)
            Why::NotPublic => "not public", // i18n: not shown (the log)
            Why::DidNotFollow => "VRChat did not switch", // i18n: not shown (the log)
            Why::NotFollowedByOsc { heard: true, .. } => "not signed in, VRChat did not follow OSC", // i18n: not shown (the log)
            Why::NotFollowedByOsc { heard: false, .. } => "not signed in, nothing heard from VRChat's OSC", // i18n: not shown (the log)
            Why::OscOff(_) => "not signed in, OSC off", // i18n: not shown (the log)
            Why::RateLimited { .. } => "rate limited", // i18n: not shown (the log)
            Why::NotAllowed => "not allowed", // i18n: not shown (the log)
            Why::NoPcBuild => "no PC build", // i18n: not shown (the log)
            Why::Failed(_) => "another failure, on the line before", // i18n: not shown (the log)
        }
    }
}

pub const GONE: &str = mark("VRChat says you can't wear this avatar anymore.");

pub const SIGN_IN: &str = mark("Sign in to VRChat in Orbiters - N4N0 to equip avatars: Settings, VRChat account.");

pub const GATED: &str = mark("VRChat sign-in isn't available for your Orbiters account right now, and equipping needs it.");

pub const NOT_RUNNING: &str = mark("Start VRChat first, then press Equip.");

pub const NOT_LOADED: &str = mark("VRChat hasn't said who's playing yet. Wait until you're in a world, then press Equip again.");

pub const OTHER_ACCOUNT: &str = mark("VRChat is playing with another account than the one signed in here. Sign in here with the account you play with.");

pub const CAPTURING: &str = mark("A 3D picture is being taken. Equip once it's done.");

pub const NOT_PUBLIC: &str = mark("VRChat says this avatar isn't public anymore, so it can't be worn. It's hidden from your searches now.");

pub const DID_NOT_FOLLOW: &str = mark("VRChat didn't switch to it. Try again, or pick it in VRChat's own menu.");

pub const NOT_FOLLOWED_BY_OSC: &str = mark("VRChat didn't switch to it. Without a sign-in, VRChat only follows avatars in your favorites.");

pub const NOT_FOLLOWED_OSC_MAYBE_OFF: &str = mark("VRChat didn't switch to it. Its OSC may be off (Action Menu › Options › OSC › Enabled). Without a sign-in, VRChat only follows avatars in your favorites.");

pub const NOT_ALLOWED: &str = mark("VRChat doesn't let your account wear this avatar.");

pub const NO_PC_BUILD: &str = mark("This avatar has no PC version, so VRChat on this computer can't wear it.");

impl Why {
    pub fn says(&self) -> String {
        match self {
            Why::Gated => tr(GATED).into(),
            Why::SignIn => tr(SIGN_IN).into(),
            Why::Elsewhere => tr("This can only be done on the computer that is signed in to VRChat.").into(),
            Why::Checking => tr("Checking the other computer…").into(),
            Why::NotRunning => tr(NOT_RUNNING).into(),
            Why::NotLoaded => tr(NOT_LOADED).into(),
            Why::OtherAccount => tr(OTHER_ACCOUNT).into(),
            Why::Capturing => tr(CAPTURING).into(),
            Why::NotPublic => tr(NOT_PUBLIC).into(),
            Why::DidNotFollow => tr(DID_NOT_FOLLOW).into(),
            Why::NotFollowedByOsc { heard: true, .. } => tr(NOT_FOLLOWED_BY_OSC).into(),
            Why::NotFollowedByOsc { heard: false, .. } => tr(NOT_FOLLOWED_OSC_MAYBE_OFF).into(),
            // (The camera tools' own line.)
            Why::OscOff(off) => {
                let (head, line) = osc_off_short(*off);
                format!("{head}\n{line}")
            }
            Why::NotAllowed => tr(NOT_ALLOWED).into(),
            Why::NoPcBuild => tr(NO_PC_BUILD).into(),
            Why::RateLimited { seconds } => orbiters_i18n::fill(tr(mark("VRChat asks to slow down. Try again in {seconds} s.")), &[("seconds", seconds)]),
            Why::Failed(why) => orbiters_i18n::fill(tr(mark("Couldn't equip it: {why}")), &[("why", why)]),
        }
    }

    /// In words that fit any place a switch is pressed at ([`Self::says`] speaks of Public Avatars' Equip button).
    pub fn says_short(&self) -> String {
        match self {
            Why::SignIn => tr("Sign in to VRChat to change avatar here.").into(),
            Why::Gated => tr("VRChat sign-in isn't available for your Orbiters account right now, so avatars can't be changed here.").into(),
            Why::NotRunning => tr("Start VRChat first.").into(),
            Why::NotLoaded => tr("VRChat is still loading. Try again once you're in a world.").into(),
            Why::Capturing => tr("A 3D picture is being taken. Try again once it's done.").into(),
            Why::NotPublic => tr(GONE).into(),
            // (Signed in, VRChat's web service is asked, and the game's own log says that it followed: neither is needed.)
            Why::NotFollowedByOsc { heard: false, sign_in: true } => tr("VRChat's OSC may be off, or the avatar isn't in your favorites. Sign in to switch without either.").into(),
            Why::NotFollowedByOsc { heard: false, .. } => tr("VRChat didn't switch to it. Its OSC may be off, or the avatar isn't in your favorites.").into(),
            Why::OscOff(off) => {
                let (head, line) = osc_off_short(*off);
                format!("{head}. {line}")
            }
            Why::Failed(words) => words.clone(),
            why => why.says(),
        }
    }

    /// Settings' VRChat account is where it is put right.
    pub fn signs_in(&self) -> bool {
        matches!(self, Why::SignIn | Why::OtherAccount | Why::NotFollowedByOsc { sign_in: true, .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Snapshot;

    /// The one pressed is drawn before VRChat has said anything, and what is kept and sent is the one worn until it has; refused, the one
    /// before it is drawn again. From VRChat's yes to the game's word nothing goes back, and after that the game has the last word.
    #[test]
    fn the_one_pressed_is_drawn_and_the_one_worn_is_kept() {
        let user: orbiters_core::vrchat_api::User = serde_json::from_value(serde_json::json!({ "id": "usr_me", "displayName": "Me" })).unwrap();
        let wears = |a: &str| Some(Wears { user: Some("usr_me".into()), avatar: a.into() });
        let mut s = Snapshot::new(Default::default());
        s.vrchat_login.user = Some(user);
        s.vrchat.running = true;
        (s.n4n0.avatar_id, s.public_avatars.wears) = (Some("old".into()), wears("old"));
        let both = |s: &Snapshot| [drawn(s), worn_now(s)].map(|a| a.unwrap_or("none").to_string());
        assert_eq!(both(&s), ["old", "old"]);
        let press = |s: &mut Snapshot, id: &str, state: EquipState| {
            s.public_avatars.equip = Some(Equip { id: id.into(), name: String::new(), state, serial: 4, previous: None, undo_of: None, account: None });
            s.public_avatars.pressed = Some(Pressed { serial: 4, user: Some("usr_me".into()), game: s.n4n0.avatar_id.clone() });
        };
        press(&mut s, "new", EquipState::Busy);
        assert_eq!(both(&s), ["new", "old"]);
        s.public_avatars.equip.as_mut().unwrap().state = EquipState::Failed(Why::DidNotFollow);
        assert_eq!(both(&s), ["old", "old"]);

        // VRChat's yes, and the game's word a moment after it.
        press(&mut s, "new", EquipState::Busy);
        (s.public_avatars.equip.as_mut().unwrap().state, s.public_avatars.wears) = (EquipState::Worn, wears("new"));
        assert_eq!(both(&s), ["new", "old"]);
        s.n4n0.avatar_id = Some("new".into());
        assert_eq!(both(&s), ["new", "new"]);
        // The old one put on again in the game; and one that is only on this computer.
        (s.n4n0.avatar_id, s.public_avatars.wears) = (Some("old".into()), wears("old"));
        assert_eq!(both(&s), ["old", "old"]);
        (s.n4n0.avatar_id, s.public_avatars.wears) = (Some("local:test".into()), wears("new"));
        assert_eq!(both(&s), ["local:test", "local:test"]);

        // Chosen with the game closed: it starts, and what it had said in its last run is not what it wears.
        (s.vrchat.running, s.n4n0.avatar_id) = (false, Some("old".into()));
        press(&mut s, "new", EquipState::Chosen);
        s.vrchat.running = true;
        assert_eq!(both(&s), ["new", "old"]);
        // Another account signed in since: not its avatar.
        press(&mut s, "new", EquipState::Busy);
        s.vrchat_login.user.as_mut().unwrap().id = "usr_other".into();
        assert_eq!(drawn(&s), Some("old"));
    }
}
