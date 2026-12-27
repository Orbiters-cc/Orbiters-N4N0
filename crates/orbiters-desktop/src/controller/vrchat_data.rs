//! Scoped data requests, picture updates and deliberate instance creation/self-invites for the signed-in account.
//! Only workers call this module; session credentials never cross IPC.
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::{Controller, NoticeKind, Shared};
use crate::state::Snapshot;
use orbiters_i18n::tr;
use orbiters_core::{
    account::Server,
    vrchat_api::{Kind, Step, User},
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Scope {
    development: bool,
    member: Option<String>,
    /// Whom the VRChat account is verified for (verify3-r21 B6: a name can be another member's).
    verified_for: Option<orbiters_core::launcher::VerifiedFor>,
    allowed: bool,
    user: Option<String>,
    revision: u64,
    /// Signed in on another of the member's computers, VRChat used through it.
    #[serde(default)]
    through: bool,
}
impl Scope {
    pub fn of(s: &Snapshot) -> Self {
        Self {
            development: s.settings.development,
            member: s.account.state.username().map(str::to_owned),
            verified_for: s.vrchat_login.verified_for.clone(),
            allowed: s.vrchat_login.allowed,
            user: s.vrchat_login.user.as_ref().map(|u| u.id.clone()),
            revision: s.vrchat_login.revision,
            through: s.vrchat_login.through.is_some(),
        }
    }
    /// Whether what is read under it may be written to this computer's disk: not what came through another of the member's
    /// computers, which would stay here once the two are no longer linked.
    pub fn keeps(&self) -> bool {
        !self.through
    }
    /// Who it is for good (the environment, the Orbiters account, the VRChat account): not the sign-in's revision, which
    /// changes while the account does not.
    pub(crate) fn lasting(&self) -> Option<(bool, Option<&str>, &str)> {
        Some((self.development, self.member.as_deref(), self.user.as_deref()?))
    }
    /// The Orbiters member the VRChat account is verified for, by the id Orbiters gives them (hashed), when it is known.
    pub(crate) fn orbiters_member(&self) -> Option<&str> {
        self.verified_for.as_ref().map(|v| v.member.as_str()).filter(|m| !m.is_empty())
    }
    /// The identity's epoch it was verified in (controller/identity.rs).
    pub(crate) fn epoch(&self) -> Option<u64> {
        self.verified_for.as_ref().map(|v| v.epoch)
    }
    /// Verified for the Orbiters member signed in by `now`, at the same time of theirs.
    pub(super) fn verified_by(&self, now: &super::vrchat_scope::Stamp) -> bool {
        self.verified_for.as_ref().is_some_and(|v| v.epoch == now.epoch && v.member == now.owner.member && v.user == self.user)
    }
    /// Whose folder on this computer is this account's (`orbiters_core::vrchat_store`): the Orbiters member and the VRChat
    /// account it was verified for, signed in or on its way back.
    pub fn account(&self) -> Option<orbiters_core::vrchat_store::Account> {
        let v = self.verified_for.as_ref()?;
        // Signed in as another than the one verified (never, but for a moment between two states): nobody's.
        if self.user.is_some() && self.user != v.user {
            return None;
        }
        orbiters_core::vrchat_store::Account::verified(v)
    }
    /// The signed-in VRChat account this scope was taken under.
    pub fn vrchat_user(&self) -> Option<&str> {
        self.user.as_deref()
    }

    /// Whether a VRChat account is signed in and may be used: what is asked with it can be answered.
    pub fn signed_in(&self) -> bool {
        self.allowed && self.user.is_some()
    }
}

/// The friends of the account signed in, by name, as Home's list has them now: shown at once where friends are chosen, until
/// [`Request::Friends`] answers. None of a list kept from before and not read since, or of any account but that one.
pub fn friends_here(s: &Snapshot) -> Vec<&orbiters_core::launcher::Friend> {
    let login = &s.vrchat_login;
    let theirs = matches!((&s.launcher.source, &login.user), (orbiters_core::launcher::Source::SignedIn { user_id, .. }, Some(u)) if *user_id == u.id);
    if !theirs || !login.allowed || s.launcher.kept.is_some() || s.launcher.verified_for.is_none() || s.launcher.verified_for != login.verified_for {
        return Vec::new();
    }
    let mut friends: Vec<_> = s.launcher.friends.iter().collect();
    friends.sort_by_cached_key(|f| orbiters_i18n::sort_key(&f.name));
    friends
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    WorldDetails { world: String },
    WorldInstances { world: String },
    /// [`Request::WorldInstances`] with only the first [`FIRST_INSTANCES`] looked up (the world's page shows them at once and
    /// asks for the next ones with [`Request::WorldInstancesNext`] behind them).
    WorldInstancesFirst { world: String },
    /// Continue the exact remaining IDs from WorldInstances, at most 16 lookups per call.
    WorldInstancesNext { world: String, instances: Vec<String> },
    CreateInstance { world: String, access: orbiters_core::vrchat_api::CreateAccess, region: orbiters_core::vrchat_api::InstanceRegion },
    Avatars {
        ids: Vec<String>,
    },
    /// Worlds' thumbnails (at most 8), answered as [`Response::Avatars`].
    Worlds {
        ids: Vec<String>,
    },
    Friends,
    Instance {
        world: String,
        instance: String,
    },
    /// Whether it is open, as VRChat said at most `max_age_ms` ago, and how long ago that was: what Play goes by
    /// (verify3-r21 M2).
    InstanceSeen {
        world: String,
        instance: String,
        max_age_ms: u64,
    },
    Image {
        url: String,
    },
    /// Where the picture of `user` is, anyone's (a person in your instance who is not a friend: batch 1233), as VRChat names it now
    /// (`GET /users/{id}`, one a second at most as every such request): [`Response::PersonPicture`].
    PersonPicture {
        user: String,
    },
    /// The Windows build of the account's own avatar `id`, written into the instant studio's downloads
    /// (`orbiters_projects::photoshoot::builds::downloads_dir`), answered as [`Response::AvatarBuild`].
    OwnAvatarBuild {
        id: String,
    },
    /// What VRChat's own card of avatar `id` says (its name, maker, badges), as VRChat said it at most a day ago:
    /// [`Response::AvatarCard`]. The same look-up as [`Request::Owned`]'s, so the thumbnail studio asks nothing new of VRChat.
    AvatarCard {
        id: String,
    },
    /// Which of these avatars and worlds (at most [`OWNED_BATCH`]) the signed-in VRChat account uploaded, answered as
    /// [`Response::Owned`]: none without a personal session.
    Owned {
        ids: Vec<String>,
    },
    /// Author VRChat user IDs for these avatars and worlds (at most [`OWNED_BATCH`]), answered as
    /// [`Response::Authors`]: empty without a personal session.
    Authors {
        ids: Vec<String>,
    },
    /// A page of a world list (the overlay's world search), answered as [`Response::Worlds`]: VRChat's through the
    /// personal session, else Orbiters' public Map explorer.
    WorldList {
        list: orbiters_core::maps::WorldList,
        page: usize,
    },
    /// Worlds like these, or of these themes (VRC Search's VibeDive through Orbiters, batch 1202 round 2), answered as
    /// [`Response::Worlds`]. Needs Orbiters' sign-in.
    WorldsLike {
        like: orbiters_core::vrc_search::Like,
    },
    /// Invite to an exact destination listed or created in this scope within five minutes.
    /// A fresh lookup checks capacity/closure before sending. Answer: Invited or WorldError.
    InviteSelf {
        world: String,
        instance: String,
    },
    /// Takes the person to an exact destination listed or created in this scope within five minutes, directly
    /// (controller/travel.rs): the link to their own VRChat, or VRChat started there; an invite only where neither can be.
    /// A fresh lookup checks capacity/closure first. Answer: Went or WorldError.
    GoThere {
        world: String,
        instance: String,
    },
    /// The instances a VRChat group has open now, as VRChat shows them to this account (an event's window and the Events
    /// tab's "Join now" filter, batch 1215): [`Response::GroupInstances`] or [`Response::ListError`]. Each one listed may then
    /// be asked for as [`Request::InviteSelf`] for five minutes, as a world's listed instances may.
    GroupInstances {
        group: String,
    },
    /// The signed-in VRChat account's avatar favourite groups (the avatar gun's picker), answered as
    /// [`Response::AvatarGroups`] or [`Response::ListError`]. With its groups asked one by one ([`Request::AvatarFavorites`]),
    /// a picker shows each group as it arrives.
    AvatarFavoriteGroups,
    /// The public avatars of one avatar favourite group (its tag), every page: [`Response::AvatarList`] or
    /// [`Response::ListError`].
    AvatarFavorites {
        group: String,
    },
    /// Public Avatars: page `page` of what the avatar databases this app may ask found for `query`
    /// ([`orbiters_core::avatar_search`], one searcher for the app): [`Response::PublicAvatars`].
    PublicAvatarSearch {
        query: String,
        page: usize,
    },
    /// Public Avatars: VRChat's featured public avatars, page `page`: [`Response::PublicAvatarPage`] or [`Response::ListError`].
    FeaturedAvatars {
        page: usize,
    },
    /// Public Avatars: one avatar as VRChat says it now, with all VRChat gives of it and each current build's sizes
    /// ([`orbiters_core::avatar_search::Details`]): [`Response::PublicAvatar`] (None: not public, or gone; hidden from every
    /// search from then on) or [`Response::ListError`].
    PublicAvatar {
        id: String,
    },
    /// Public Avatars: the public avatars of every favourite list of the account, each once, in VRChat's order:
    /// [`Response::PublicAvatarPage`] or [`Response::ListError`]. (One request to the service for all the lists: it is one
    /// entry of the cache.)
    FavoriteAvatars,
    /// Public Avatars: `inner` answered from the shared cache when it holds it (`controller/avatar_cache.rs`), with whether
    /// it is stale (the page shows it and asks `inner` itself again behind it); else asked as `inner`, and kept:
    /// [`Response::Cached`].
    Cached {
        inner: Box<Request>,
    },
    /// Public Avatars: the signed-in account's own public avatars, page `page` (VRChat lists no one else's):
    /// [`Response::PublicAvatarPage`] or [`Response::ListError`].
    OwnAvatars {
        page: usize,
    },
    /// Public Avatars: the avatars this computer saw the person wear (VRCX, N4N0's own record, completed by VRCNext's
    /// cache; `orbiters_core::avatar_history`), read here: [`Response::PublicAvatarPage`].
    WornAvatars,
    /// Public Avatars: the avatars of the maker `author` (`usr_…`), page `page`: the account's own when it is theirs
    /// ([`Response::PublicAvatarPage`]), else what the avatar databases this app may ask found ([`Response::PublicAvatars`]).
    AuthorAvatars {
        author: String,
        page: usize,
    },
}

/// Why a list of the account's own could not be read: no personal session, VRChat's rate limit (for this long), or
/// anything else, in its words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListError {
    SignInRequired,
    RateLimited { seconds: u64 },
    Failed(String),
}

impl ListError {
    fn of(e: &anyhow::Error) -> Self {
        use orbiters_core::vrchat_api::Error;
        match e.downcast_ref::<Error>() {
            Some(Error::Unauthorized | Error::Disabled) => ListError::SignInRequired,
            Some(Error::RateLimited(wait)) => ListError::RateLimited { seconds: wait.as_secs().max(1) },
            _ => ListError::Failed(e.to_string()),
        }
    }
}
/// Only these finite categories and a numeric code cross the service link on failure.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum PictureFailure {
    Fetch, Http(u16), Timeout, Unavailable, Read(i32), Decode, Service, UnsafeUrl, InvalidResponse,
}

impl PictureFailure {
    pub fn detail(self) -> (&'static str, i32) {
        match self {
            Self::Fetch => ("fetch", 0),
            Self::Http(code) => ("fetch HTTP", code.into()), // i18n: not shown (diagnostics only)
            Self::Timeout => ("fetch timeout", 0), // i18n: not shown (diagnostics only)
            Self::Unavailable => ("fetch unavailable", 0), // i18n: not shown (diagnostics only)
            Self::Read(code) => ("read OS", code), // i18n: not shown (diagnostics only)
            Self::Decode => ("decode invalid image", 0), // i18n: not shown (diagnostics only)
            Self::Service => ("service link", 0), // i18n: not shown (diagnostics only)
            Self::UnsafeUrl => ("unsafe url", 0), // i18n: not shown (diagnostics only)
            Self::InvalidResponse => ("invalid response", 0), // i18n: not shown (diagnostics only)
        }
    }

    /// Permanent picture absences/invalid hosts that will not succeed on automatic retry.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Http(404 | 410) | Self::UnsafeUrl)
    }

    fn from_error(e: &anyhow::Error) -> Self {
        use orbiters_core::account::ApiError;
        use orbiters_core::vrchat_api::Error;
        for cause in e.chain() {
            if let Some(api) = cause.downcast_ref::<ApiError>() {
                return Self::Http(api.status);
            }
            if let Some(api) = cause.downcast_ref::<Error>() {
                return match api {
                    Error::Refused(code, _) => Self::Http(*code),
                    Error::NotFound => Self::Http(404),
                    Error::Unauthorized => Self::Http(401),
                    Error::RateLimited(_) => Self::Http(429),
                    Error::DeadlineExceeded => Self::Timeout,
                    Error::Unavailable => Self::Unavailable,
                    Error::UnsafeUrl => Self::UnsafeUrl,
                    Error::InvalidResponse => Self::InvalidResponse,
                    _ => Self::Fetch,
                };
            }
            if let Some(error) = cause.downcast_ref::<ureq::Error>() {
                return match error {
                    ureq::Error::StatusCode(code) => Self::Http(*code),
                    ureq::Error::Timeout(_) => Self::Timeout,
                    _ => Self::Unavailable,
                };
            }
            if let Some(error) = cause.downcast_ref::<std::io::Error>() {
                return Self::Read(error.raw_os_error().unwrap_or_default());
            }
        }
        if orbiters_core::app_log::fault_of(e).is_some_and(|f| f.what == "invalid picture") { // i18n: not shown (diagnostics only)
            return Self::Decode;
        }
        Self::Fetch
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Response {
    WorldDetails(orbiters_core::vrchat_api::World),
    WorldInstances(orbiters_core::vrchat_api::WorldInstances),
    CreatedInstance(orbiters_core::vrchat_api::WorldInstance),
    WorldError(WorldError),
    Avatars {
        pictures: Vec<(String, super::vrchat_login::Picture)>,
        errors: Vec<(String, PictureFailure)>,
        #[serde(default)]
        authors: std::collections::HashMap<String, String>,
    },
    Friends(Vec<User>),
    Instance(Option<bool>),
    InstanceSeen { open: Option<bool>, age_ms: u64 },
    /// Its address; None: no personal VRChat session here, or VRChat names none.
    PersonPicture(Option<String>),
    /// The file's bytes, as base64 on the link (CTL2-1).
    Image(#[serde(with = "super::vrchat_login::bytes_b64")] Vec<u8>),
    /// Where an own avatar's build was written, and with which Unity it was built.
    AvatarBuild { file: std::path::PathBuf, unity_version: String },
    Owned(Vec<String>),
    /// None: no personal session here, or VRChat does not know the avatar.
    AvatarCard(Option<orbiters_core::avatar_search::CardFacts>),
    Authors(std::collections::HashMap<String, String>),
    Worlds(orbiters_core::maps::FoundWorlds),
    Invited,
    Went(super::travel::Went),
    /// Avatar favourite groups: tag and name, in VRChat's order.
    AvatarGroups(Vec<(String, String)>),
    /// A group's public avatars.
    AvatarList(Vec<orbiters_core::vrchat_api::Avatar>),
    /// What the avatar databases found, and what each said.
    PublicAvatars(orbiters_core::avatar_search::Found),
    /// A page of VRChat's featured public avatars, and whether a next may hold more.
    PublicAvatarPage { avatars: Vec<orbiters_core::avatar_search::PublicAvatar>, more: bool },
    /// An answer from the shared cache (or asked now and kept), and whether it is stale.
    Cached { response: Box<Response>, stale: bool },
    /// One avatar's details, when VRChat says it is public.
    PublicAvatar(Option<Box<orbiters_core::avatar_search::Details>>),
    ListError(ListError),
    /// A group's open instances, the fullest first.
    GroupInstances(Vec<orbiters_core::vrchat_api::GroupInstance>),
}

/// Where Public Avatars' answer to `request` is kept in the shared cache: by the VRChat account for what is the account's
/// (its featured, favourite, own, worn lists, a maker's: their own when it is theirs), by what was asked for the rest.
/// None for what is not kept.
pub(crate) fn cache_key(request: &Request, s: &Snapshot) -> Option<String> {
    let account = scope_user(s).unwrap_or_else(|| "-".into());
    Some(match request {
        Request::FeaturedAvatars { page } => format!("{account}|featured|{page}"),
        Request::FavoriteAvatars => format!("{account}|favorites"),
        Request::OwnAvatars { page } => format!("{account}|own|{page}"),
        Request::WornAvatars => format!("{account}|worn"),
        Request::AuthorAvatars { author, page } => format!("{account}|author|{author}|{page}"),
        Request::PublicAvatarSearch { query, page } => format!("-|search|{}|{page}", orbiters_core::avatar_search::Searcher::query(query).to_lowercase()),
        Request::PublicAvatar { id } => format!("-|details|{id}"),
        _ => return None,
    })
}

/// The VRChat account signed in here, if any.
fn scope_user(s: &Snapshot) -> Option<String> {
    s.vrchat_login.user.as_ref().map(|u| u.id.clone())
}

/// The instances [`Request::WorldInstancesFirst`] looks up (each one a request at VRChat's pace, one a second).
pub const FIRST_INSTANCES: usize = 4;

/// Structured failures for WorldDetails, WorldInstances, CreateInstance and InviteSelf. No UI wording here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorldError {
    AccountChanged, SignInRequired, InvalidWorld, NotListed, Full, Closed, NotJoinable,
    /// Only an agent's own VRChat runs, with the person's account: none of the person's to take there.
    AgentBusy,
    /// VRChat could not be started in the instance, in its launcher's words.
    NotStarted(String),
    Api(orbiters_core::vrchat_api::Error),
}

impl WorldError {
    /// Why Go there, a join or an invite to oneself could not be done, in words (the overlay's Go there panel, the cards
    /// of N4N0's answers).
    pub fn words(&self) -> String {
        match self {
            WorldError::AccountChanged => tr("Your VRChat account changed: try again."),
            WorldError::SignInRequired => tr("Sign in to VRChat in Orbiters to go there."),
            WorldError::InvalidWorld => tr("VRChat does not know this world."),
            WorldError::NotListed => tr("That instance is no longer on the list: here it is again."),
            WorldError::Full => tr("That instance is full now."),
            WorldError::Closed => tr("That instance has closed."),
            WorldError::NotJoinable => tr("You cannot join that instance."),
            WorldError::AgentBusy => tr("An agent is using VRChat with your account on this computer: go there once it is done."),
            WorldError::NotStarted(e) => return orbiters_i18n::tr!("VRChat could not be started there: {error}", error = e),
            WorldError::Api(e) => return e.to_string(),
        }
        .to_string()
    }
}

/// The instances a person may be sent to: those the last listing of a world showed joinable, and those made for their
/// press. One per controller (it was one for the process: tests ran into each other's, BUILD-7).
#[derive(Default)]
pub(crate) struct InstancePermits {
    entries: Vec<(Scope, String, String, std::time::Instant)>,
    /// Made for the person's press: a new listing of the world keeps them (VRChat may not list a room nobody entered
    /// yet, and the page refreshes its list between Make and Go).
    made: Vec<(Scope, String, String, std::time::Instant)>,
    /// Whose each instance made here is (world, instance, the VRChat account's user id): its alone, whatever its kind and
    /// however long ago, also once a listing no longer offers it or another account is signed in. For as long as the app runs.
    owners: std::collections::HashMap<(String, String), String>,
    pending: Vec<(Scope, String, Vec<String>, std::time::Instant)>,
}
impl InstancePermits {
    fn allow(&mut self, scope: &Scope, world: &str, items: &[orbiters_core::vrchat_api::WorldInstance]) {
        self.entries.retain(|(s, w, _, at)| s == scope && w != world && at.elapsed().as_secs() < 300);
        self.made.retain(|(s, _, _, at)| s == scope && at.elapsed().as_secs() < 300);
        self.entries.extend(items.iter().filter(|i| i.can_join).map(|i| (scope.clone(), world.into(), i.id.clone(), std::time::Instant::now())));
    }
    /// An instance made for the person's press: it may be gone to, beside those listed.
    fn made(&mut self, scope: &Scope, world: &str, id: &str) {
        self.entries.retain(|(s, _, _, at)| s == scope && at.elapsed().as_secs() < 300);
        self.made.retain(|(s, _, _, at)| s == scope && at.elapsed().as_secs() < 300);
        self.made.push((scope.clone(), world.into(), id.into(), std::time::Instant::now()));
    }
    /// Made for the VRChat account `user`, whoever is on show by now.
    fn owned(&mut self, world: &str, id: &str, user: &str) {
        self.owners.insert((world.into(), id.into()), user.into());
    }
    /// The VRChat account it was made here for, however long ago.
    fn owner(&self, world: &str, id: &str) -> Option<&str> {
        self.owners.get(&(world.to_owned(), id.to_owned())).map(String::as_str)
    }
    /// A group's instances as VRChat listed them now (`(world, instance)`): each may be gone to, beside those listed before.
    fn listed_group(&mut self, scope: &Scope, items: &[(String, String)]) {
        self.entries.retain(|(s, w, i, at)| s == scope && at.elapsed().as_secs() < 300 && !items.iter().any(|(lw, li)| lw == w && li == i));
        self.entries.extend(items.iter().map(|(w, i)| (scope.clone(), w.clone(), i.clone(), std::time::Instant::now())));
    }
    fn contains(&self, scope: &Scope, world: &str, id: &str) -> bool {
        self.entries.iter().chain(&self.made).any(|(s, w, i, at)| s == scope && w == world && i == id && at.elapsed().as_secs() < 300)
    }
}
/// Whether a world request goes there directly or only invites.
#[derive(Clone, Copy)]
enum Way { Direct, Invite }

fn scoped_world_work(
    scope: &Scope,
    current: impl Fn() -> Scope,
    work: impl FnOnce() -> std::result::Result<Response, WorldError>,
) -> Response {
    if *scope != current() { return Response::WorldError(WorldError::AccountChanged); }
    let result = work();
    if *scope != current() { return Response::WorldError(WorldError::AccountChanged); }
    result.unwrap_or_else(Response::WorldError)
}
/// IDs one [`Request::Owned`] may ask about (VRChat's answers are kept a day, so a page asks once).
pub const OWNED_BATCH: usize = 16;
pub type Result = std::result::Result<Response, String>;

/// The lock of one kept picture's file, held while it is fetched anew or replaced, its temporary file included: nobody waits
/// for another picture's, and a picture put on VRChat is never replaced by what was fetched before it.
fn picture_lock(file: &Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    use std::sync::{Arc, Mutex, Weak};
    static LOCKS: Mutex<std::collections::BTreeMap<PathBuf, Weak<Mutex<()>>>> = Mutex::new(std::collections::BTreeMap::new());
    let mut locks = LOCKS.locked();
    if let Some(lock) = locks.get(file).and_then(Weak::upgrade) {
        return lock;
    }
    locks.retain(|_, lock| lock.strong_count() > 0);
    let lock = Arc::new(Mutex::new(()));
    locks.insert(file.to_path_buf(), Arc::downgrade(&lock));
    lock
}

impl Controller {
    pub fn vrchat_data(self: &Shared, scope: Scope, request: Request) -> Result {
        self.vrchat_data_until(scope, request, std::time::Instant::now() + std::time::Duration::from_secs(60))
    }
    pub(crate) fn vrchat_data_until(self: &Shared, scope: Scope, request: Request, deadline: std::time::Instant) -> Result {
        if matches!(&request, Request::WorldDetails { .. } | Request::WorldInstances { .. } | Request::WorldInstancesFirst { .. } | Request::WorldInstancesNext { .. } | Request::CreateInstance { .. } | Request::InviteSelf { .. } | Request::GoThere { .. }) {
            return Ok(self.vrchat_world_data(scope, request, deadline));
        }
        if let Request::GroupInstances { group } = &request {
            return Ok(self.vrchat_group_instances(scope, group, deadline));
        }
        if scope != Scope::of(&self.view()) {
            return Err(tr("The account changed. Please try again.").into());
        }
        // Public Avatars' shared cache: an answer kept is given at once (stale or not: the page asks again behind it).
        if let Request::Cached { inner } = request {
            let key = cache_key(&inner, &self.view());
            if let Some(answer) = key.as_ref().and_then(|k| self.avatar_cache.locked().get::<Response>(k)) {
                return Ok(Response::Cached { response: Box::new(answer.0), stale: answer.1 });
            }
            let response = self.vrchat_data_until(scope, *inner, deadline)?;
            return Ok(Response::Cached { response: Box::new(response), stale: false });
        }
        // One asker at a time per entry: a second one (the window and the menus at once, a neighbour prefetched twice) gets
        // what the first just kept instead of asking VRChat again.
        let key = cache_key(&request, &self.view());
        let lock = key.as_ref().map(|k| picture_lock(&std::path::PathBuf::from(format!("public-avatars:{k}"))));
        let _one = lock.as_ref().map(|l| l.locked());
        if let Some(k) = &key {
            let mut cache = self.avatar_cache.locked();
            if cache.written_within(k, 5) {
                if let Some((answer, _)) = cache.get::<Response>(k) {
                    return Ok(answer);
                }
            }
        }
        let source = self.vrchat_source();
        let result = (|| -> anyhow::Result<Response> {
            Ok(match request {
                Request::Avatars { ids } => {
                    anyhow::ensure!(ids.len() <= 8, "{}", tr("Too many avatar thumbnails requested."));
                    let mut pictures = Vec::new();
                    let mut missing = Vec::new();
                    let mut errors = Vec::new();
                    let mut authors = std::collections::HashMap::new();
                    for id in ids {
                        if let Some(author) = source.cached_author(&id) {
                            authors.insert(id.clone(), author);
                        }
                        if let Some(bytes) = orbiters_projects::avatars::local_thumbnail(&id).and_then(|p| std::fs::read(p).ok()) {
                            if let Some(p) = avatar_picture(&bytes) {
                                pictures.push((id, p));
                                continue;
                            }
                        }
                        missing.push(id);
                    }
                    if source.direct_available() {
                        for id in missing {
                            let file = orbiters_projects::data_dir()
                                .join("avatar-thumbnails/direct")
                                .join(format!("{}.image", orbiters_projects::avatars::filename(&id)));
                            let mut fetched_author = None;
                            let result = cached_avatar_picture(&file, scope.keeps(), || {
                                let Some(a) = source.avatar(&id)? else { return Ok(None) };
                                if !a.author_id.is_empty() {
                                    fetched_author = Some(a.author_id.clone());
                                }
                                let url = if a.thumbnail_image_url.is_empty() { &a.image_url } else { &a.thumbnail_image_url };
                                if url.is_empty() {
                                    return Ok(None);
                                }
                                Ok(Some(source.image(url)?))
                            });
                            if let Some(author) = fetched_author.or_else(|| source.cached_author(&id)) {
                                authors.insert(id.clone(), author);
                            }
                            match result {
                                Ok(Some(p)) => pictures.push((id, p)),
                                Ok(None) => {}
                                Err(e) => errors.push((id, PictureFailure::from_error(&e))),
                            }
                        }
                    } else {
                        let server = if scope.development { Server::Development } else { Server::Production };
                        // Each one's file, in one order (two batches of the same ones).
                        let kept = orbiters_projects::data_dir().join("avatar-thumbnails").join(if scope.development { "development" } else { "production" });
                        let mut files: Vec<PathBuf> = missing.iter().map(|id| kept.join(format!("{}.image", orbiters_projects::avatars::filename(id)))).collect();
                        files.sort();
                        files.dedup();
                        let locks: Vec<_> = files.iter().map(|file| picture_lock(file)).collect();
                        let _ours: Vec<_> = locks.iter().map(|lock| lock.locked()).collect();
                        let asked = missing.clone();
                        match orbiters_projects::network::thumbnails(server, missing) {
                            Ok(paths) => {
                                for (id, t) in paths {
                                    match std::fs::read(t.path) {
                                        Ok(bytes) => match avatar_picture(&bytes) {
                                            Some(p) => pictures.push((id, p)),
                                            None => errors.push((id, PictureFailure::Decode)),
                                        },
                                        Err(e) => errors.push((id, PictureFailure::Read(e.raw_os_error().unwrap_or_default()))),
                                    }
                                }
                            }
                            // Each picture it was for, so that the page counts them and asks for each again.
                            Err(e) => errors.extend(asked.into_iter().map(|id| (id, PictureFailure::from_error(&e)))),
                        }
                    }
                    Response::Avatars { pictures, errors, authors }
                }
                Request::Worlds { ids } => {
                    anyhow::ensure!(ids.len() <= 8, "{}", tr("Too many world thumbnails requested."));
                    // Kept a day: a world's thumbnail changes with its uploads.
                    let cache = orbiters_projects::data_dir().join("world-thumbnails");
                    let mut pictures = Vec::new();
                    let mut errors = Vec::new();
                    let mut authors = std::collections::HashMap::new();
                    for id in ids {
                        let file = cache.join(format!("{}.image", orbiters_projects::avatars::filename(&id)));
                        let result = cached_avatar_picture(&file, scope.keeps(), || {
                            let Some(url) = source.world_thumbnail(&id)? else { return Ok(None) };
                            if url.is_empty() {
                                return Ok(None);
                            }
                            Ok(Some(source.image(&url)?))
                        });
                        if let Some(author) = source.cached_author(&id) {
                            authors.insert(id.clone(), author);
                        }
                        match result {
                            Ok(Some(p)) => pictures.push((id, p)),
                            Ok(None) => {}
                            Err(e) => errors.push((id, PictureFailure::from_error(&e))),
                        }
                    }
                    Response::Avatars { pictures, errors, authors }
                }
                Request::Friends => Response::Friends(source.friends()?),
                Request::Instance { world, instance } => Response::Instance(source.instance_alive(&world, &instance)?),
                Request::InstanceSeen { world, instance, max_age_ms } => {
                    let (open, age) = source.instance_seen(&world, &instance, std::time::Duration::from_millis(max_age_ms))?;
                    Response::InstanceSeen { open, age_ms: age.as_millis() as u64 }
                }
                Request::Image { url } => Response::Image(source.image(&url)?),
                Request::PersonPicture { user } => {
                    anyhow::ensure!(orbiters_core::vrchat_accounts::is_user_id(&user), "not a person's id"); // i18n: not shown (the log)
                    Response::PersonPicture(source.person_picture(&user)?)
                }
                Request::OwnAvatarBuild { id } => {
                    let (file, unity_version) = {
                        // The windows are told at most four times a second.
                        let told = std::cell::Cell::new(None::<std::time::Instant>);
                        let name = super::downloads::avatar(&id);
                        let stop = super::downloads::begin(&name);
                        let got = own_avatar_build(&source, &id, &orbiters_projects::photoshoot::builds::downloads_dir(), &mut |read, total| {
                            if total == Some(read) || told.get().is_none_or(|t| t.elapsed().as_secs_f64() >= orbiters_core::transfer::EVERY) {
                                told.set(Some(std::time::Instant::now()));
                                self.update_if(|s| s.avatar_build.replace((id.clone(), read, total.unwrap_or(0))).as_ref() != s.avatar_build.as_ref());
                            }
                            !stop.load(std::sync::atomic::Ordering::Relaxed)
                        });
                        super::downloads::ended(&name);
                        self.update_if(|s| s.avatar_build.take_if(|b| b.0 == id).is_some());
                        got?
                    };
                    Response::AvatarBuild { file, unity_version }
                }
                Request::AvatarCard { id } => {
                    anyhow::ensure!(orbiters_core::contracts::avatar_gun::is_avatar_id(&id), "{}", tr("That is not an avatar."));
                    // Orbiters' own fallback knows a name and a picture, not the maker nor the builds.
                    Response::AvatarCard(source.avatar(&id)?.filter(|a| !a.author_id.is_empty()).map(|a| orbiters_core::avatar_search::CardFacts::of(&a)))
                }
                Request::Owned { ids } => {
                    anyhow::ensure!(ids.len() <= OWNED_BATCH, "{}", tr("Too many avatars and worlds asked about."));
                    Response::Owned(source.owned(&ids)?)
                }
                Request::Authors { ids } => {
                    anyhow::ensure!(ids.len() <= OWNED_BATCH, "{}", tr("Too many avatars and worlds asked about."));
                    Response::Authors(source.authors(&ids)?)
                }
                Request::WorldList { list, page } => {
                    anyhow::ensure!(page <= orbiters_core::maps::FOUND_PAGES, "{}", tr("That page of worlds is too far."));
                    if let orbiters_core::maps::WorldList::Search(q) = &list {
                        anyhow::ensure!(q.trim().chars().count() >= 2, "{}", tr("Type at least two characters."));
                    }
                    Response::Worlds(source.worlds(&list, page)?)
                }
                Request::WorldsLike { like } => {
                    anyhow::ensure!(!like.worlds.is_empty() || !like.themes.is_empty(), "{}", tr("Pick a world or a theme to start from."));
                    Response::Worlds(source.worlds_like(&like)?)
                }
                Request::AvatarFavoriteGroups => match source.favorite_avatar_groups() {
                    Ok(groups) => Response::AvatarGroups(groups),
                    Err(e) => Response::ListError(ListError::of(&e)),
                },
                Request::AvatarFavorites { group } => match source.favorite_avatars(&group) {
                    Ok(avatars) => Response::AvatarList(avatars),
                    Err(e) => Response::ListError(ListError::of(&e)),
                },
                Request::PublicAvatarSearch { query, page } => {
                    anyhow::ensure!(page < 20, "{}", tr("That page of avatars is too far."));
                    Response::PublicAvatars(super::public_avatars::searcher().locked().search(&query, page))
                }
                Request::FeaturedAvatars { page } => match source.featured_avatars(page) {
                    Ok((avatars, more)) => {
                        let searcher = super::public_avatars::searcher().locked();
                        let avatars = avatars.iter().filter_map(orbiters_core::avatar_search::PublicAvatar::from_vrchat).filter(|a| !searcher.hidden(&a.id)).collect();
                        Response::PublicAvatarPage { avatars, more }
                    }
                    Err(e) => Response::ListError(ListError::of(&e)),
                },
                Request::PublicAvatar { id } => {
                    anyhow::ensure!(orbiters_core::contracts::avatar_gun::is_avatar_id(&id), "{}", tr("That is not an avatar."));
                    match super::public_avatars::details(&source, &id) {
                        Ok(Some(d)) => Response::PublicAvatar(Some(Box::new(d))),
                        Ok(None) => {
                            super::public_avatars::searcher().locked().hide(&id);
                            Response::PublicAvatar(None)
                        }
                        Err(e) => Response::ListError(ListError::of(&e)),
                    }
                }
                Request::FavoriteAvatars => match source.favorite_avatar_groups() {
                    Ok(groups) => {
                        let mut out: Vec<orbiters_core::avatar_search::PublicAvatar> = Vec::new();
                        for (tag, _) in groups {
                            match source.favorite_avatars(&tag) {
                                Ok(list) => {
                                    for a in list.iter().filter_map(orbiters_core::avatar_search::PublicAvatar::from_vrchat) {
                                        if !out.iter().any(|b| b.id == a.id) {
                                            out.push(a);
                                        }
                                    }
                                }
                                // A rate limit holds the rest: what was read is the answer.
                                Err(e) if matches!(ListError::of(&e), ListError::RateLimited { .. }) => break,
                                Err(e) if out.is_empty() => return Ok(Response::ListError(ListError::of(&e))),
                                Err(_) => {}
                            }
                        }
                        Response::PublicAvatarPage { avatars: out, more: false }
                    }
                    Err(e) => Response::ListError(ListError::of(&e)),
                },
                Request::Cached { .. } => unreachable!(),
                Request::OwnAvatars { page } => match source.own_avatars(page) {
                    Ok((avatars, more)) => Response::PublicAvatarPage { avatars: avatars.iter().filter_map(orbiters_core::avatar_search::PublicAvatar::from_vrchat).collect(), more },
                    Err(e) => Response::ListError(ListError::of(&e)),
                },
                Request::WornAvatars => {
                    let user = scope_user(&self.view());
                    let searcher = super::public_avatars::searcher().locked();
                    let avatars = orbiters_core::avatar_history::read_here(user.as_deref()).into_iter().filter(|a| !searcher.hidden(&a.id)).collect();
                    Response::PublicAvatarPage { avatars, more: false }
                }
                Request::AuthorAvatars { author, page } => {
                    anyhow::ensure!(author.starts_with("usr_") && author.len() <= 64, "{}", tr("That is not a VRChat account."));
                    if scope_user(&self.view()).as_deref() == Some(author.as_str()) {
                        match source.own_avatars(page) {
                            Ok((avatars, more)) => Response::PublicAvatarPage { avatars: avatars.iter().filter_map(orbiters_core::avatar_search::PublicAvatar::from_vrchat).collect(), more },
                            Err(e) => Response::ListError(ListError::of(&e)),
                        }
                    } else {
                        Response::PublicAvatars(super::public_avatars::searcher().locked().by_author(&author, page))
                    }
                }
                Request::WorldDetails { .. } | Request::WorldInstances { .. } | Request::WorldInstancesFirst { .. } | Request::WorldInstancesNext { .. } | Request::CreateInstance { .. } | Request::InviteSelf { .. } | Request::GoThere { .. } | Request::GroupInstances { .. } => unreachable!(),
            })
        })()
        .map_err(|e| e.to_string());
        if scope != Scope::of(&self.view()) {
            return Err(tr("The account changed. Please try again.").into());
        }
        // Kept for the next asker (the window, the menus, the next start): never a failure.
        if let (Some(k), Ok(answer)) = (&key, &result) {
            if !matches!(answer, Response::ListError(_)) {
                let mut cache = self.avatar_cache.locked();
                if scope.keeps() { cache.put(k, answer) } else { cache.put_here(k, answer) }
            }
        }
        result
    }

    /// [`Request::GroupInstances`]: one read of VRChat's, through the account's own session and its pacing; what it lists may be
    /// asked for as an invite to oneself for five minutes.
    fn vrchat_group_instances(self: &Shared, scope: Scope, group: &str, deadline: std::time::Instant) -> Response {
        use orbiters_core::vrchat_api::{Error, GroupFailure};
        let changed = || Response::ListError(ListError::Failed(tr("The account changed. Please try again.").into()));
        if scope != Scope::of(&self.view()) {
            return changed();
        }
        let Some(user) = scope.user.clone().filter(|_| scope.allowed) else { return Response::ListError(ListError::SignInRequired) };
        if !orbiters_core::groups::is_group_id(group) {
            return Response::ListError(ListError::Failed(tr("VRChat no longer knows this group.").into()));
        }
        let read = self.vrchat_source().personal_until(&user, || scope == Scope::of(&self.view()), deadline, |c| Ok(c.group_instances(group)));
        if scope != Scope::of(&self.view()) {
            return changed();
        }
        let list = match read {
            Ok(Ok(list)) => list,
            Err(Error::Unauthorized | Error::Disabled) | Ok(Err(GroupFailure::SignedOut | GroupFailure::Disabled)) => return Response::ListError(ListError::SignInRequired),
            Err(Error::RateLimited(wait)) => return Response::ListError(ListError::RateLimited { seconds: wait.as_secs().max(1) }),
            Ok(Err(GroupFailure::RateLimited(seconds))) => return Response::ListError(ListError::RateLimited { seconds }),
            Ok(Err(GroupFailure::Forbidden)) => return Response::ListError(ListError::Failed(tr("VRChat does not show this group's instances to you.").into())),
            Ok(Err(GroupFailure::NotFound)) => return Response::ListError(ListError::Failed(tr("VRChat no longer knows this group.").into())),
            Err(_) | Ok(Err(_)) => return Response::ListError(ListError::Failed(tr("VRChat could not be reached").into())),
        };
        let listed: Vec<(String, String)> = list.iter().map(|i| (i.world_id.clone(), i.instance_id.clone())).collect();
        self.instance_permits.locked().listed_group(&scope, &listed);
        Response::GroupInstances(list)
    }

    /// The VRChat account the instance was made here for.
    pub(crate) fn made_for(&self, world: &str, instance: &str) -> Option<String> {
        self.instance_permits.locked().owner(world, instance).map(str::to_owned)
    }

    #[cfg(test)]
    pub(crate) fn made_for_tests(&self, world: &str, instance: &str, owner: &str) {
        self.instance_permits.lock().unwrap().owned(world, instance, owner);
    }

    fn vrchat_world_data(self: &Shared, scope: Scope, request: Request, deadline: std::time::Instant) -> Response {
        // Created, invited to: the window's buttons, and what the person asked N4N0 for.
        use orbiters_core::vrchat_api::through::carry::pressed;
        scoped_world_work(&scope, || Scope::of(&self.view()), || {
            if !scope.allowed { return Err(WorldError::SignInRequired); }
            let user = scope.user.as_deref().ok_or(WorldError::SignInRequired)?;
            let world = match &request {
                Request::WorldDetails { world } | Request::WorldInstances { world } | Request::WorldInstancesFirst { world } | Request::WorldInstancesNext { world, .. } | Request::CreateInstance { world, .. } | Request::InviteSelf { world, .. } | Request::GoThere { world, .. } => world,
                _ => unreachable!(),
            };
            if !orbiters_core::vrchat_log::is_world_id(world) { return Err(WorldError::InvalidWorld); }
            let source = self.vrchat_source();
            let continuation = match &request { Request::WorldInstancesNext { instances, .. } => Some(instances.clone()), _ => None };
            let first = matches!(request, Request::WorldInstancesFirst { .. });
            let way = if matches!(request, Request::GoThere { .. }) { Way::Direct } else { Way::Invite };
            match request {
                Request::WorldDetails { world } => source.personal_until(user, || scope == Scope::of(&self.view()), deadline, |c| c.world(&world)).map(Response::WorldDetails).map_err(WorldError::Api),
                Request::WorldInstances { world } | Request::WorldInstancesFirst { world } | Request::WorldInstancesNext { world, .. } => {
                    let ids = continuation;
                    if ids.is_none() { let mut permits = self.instance_permits.locked(); permits.allow(&scope, &world, &[]); permits.pending.retain(|(_, w, _, _)| *w != world); }
                    let ids = match ids { Some(ids) => {
                        if !self.instance_permits.locked().pending.iter().any(|(s, w, pending, at)| *s == scope && *w == world && *pending == ids && at.elapsed().as_secs() < 300) { return Err(WorldError::NotListed); }
                        ids
                    }, None => source.personal_until(user, || scope == Scope::of(&self.view()), deadline, |c| c.world_instance_ids(&world)).map_err(WorldError::Api)? };
                    let batch = if first { FIRST_INSTANCES } else { 16 };
                    let remaining = ids.iter().skip(batch).cloned().collect();
                    let mut list = orbiters_core::vrchat_api::WorldInstances { remaining, ..Default::default() };
                    for id in ids.into_iter().take(batch) {
                        // Release the session lock between bounded units, so logout and other requests can proceed.
                        match source.personal_until(user, || scope == Scope::of(&self.view()), deadline, |c| c.world_instance(&world, &id)) {
                            Ok(Some(i)) => list.items.push(i),
                            Ok(None) | Err(orbiters_core::vrchat_api::Error::NotFound) => list.unavailable += 1,
                            Err(e) => return Err(WorldError::Api(e)),
                        }
                    }
                    if scope != Scope::of(&self.view()) { return Err(WorldError::AccountChanged); }
                    let mut permits = self.instance_permits.locked();
                    permits.pending.retain(|(s, w, _, at)| *s == scope && *w != world && at.elapsed().as_secs() < 300);
                    if !list.remaining.is_empty() { permits.pending.push((scope.clone(), world.clone(), list.remaining.clone(), std::time::Instant::now())); }
                    permits.entries.extend(list.items.iter().filter(|i| i.can_join).map(|i| (scope.clone(), world.clone(), i.id.clone(), std::time::Instant::now())));
                    Ok(Response::WorldInstances(list))
                }
                Request::CreateInstance { world, access, region } => {
                    let instance = pressed(|| source.personal_until(user, || scope == Scope::of(&self.view()), deadline, |c| c.create_instance(&world, access, region))).map_err(WorldError::Api)?;
                    // Whose it is, first: VRChat made it, whatever becomes of the answer.
                    self.instance_permits.locked().owned(&world, &instance.id, user);
                    if scope != Scope::of(&self.view()) { return Err(WorldError::AccountChanged); }
                    // Made for this press: it may be gone to, whatever VRChat says of a room nobody entered yet, and the
                    // instances listed before stay as they were (allow() would forget them).
                    self.instance_permits.locked().made(&scope, &world, &instance.id);
                    Ok(Response::CreatedInstance(instance))
                }
                Request::InviteSelf { world, instance } | Request::GoThere { world, instance } => {
                    let direct = matches!(way, Way::Direct);
                    // Made here for another account: not this one's to go to, where there are several profiles.
                    let made_for = self.made_for(&world, &instance);
                    let another = made_for.as_deref().is_some_and(|owner| owner != user);
                    if another && self.launcher_several(self.launcher_machine_now().as_ref(), None) { return Err(WorldError::NotListed); }
                    let bound = made_for.is_some();
                    if !self.instance_permits.locked().contains(&scope, &world, &instance) { return Err(WorldError::NotListed); }
                    let fresh = source.personal_until(user, || scope == Scope::of(&self.view()), deadline, |c| c.world_instance(&world, &instance)).map_err(WorldError::Api)?
                        .ok_or(WorldError::NotJoinable)?;
                    if fresh.full { return Err(WorldError::Full); }
                    if fresh.closed { return Err(WorldError::Closed); }
                    if !fresh.can_join { return Err(WorldError::NotJoinable); }
                    if scope != Scope::of(&self.view()) { return Err(WorldError::AccountChanged); }
                    let mac = self.launcher_machine_now();
                    // Why the invite to oneself failed that this press asked for on the way: it is not asked for again (its outcome
                    // may be unknown, and a second one arrives beside the first).
                    let mut failed = None;
                    let detour = if direct && mac.by_hand() {
                        // A Mac has no link pipe, and its VRChat is not a process of that name: what Home sees of it says whether it
                        // runs. In the game the invite to oneself goes, never a second start (docs/launch-rules.md, rule 2); with
                        // none, Home's own start, in the instance (rule 1).
                        if self.view().vrchat.remote {
                            super::travel::Detour::Remote
                        } else if mac.running().is_empty() {
                            return match self.launcher_start_there(&world, &instance, bound, user) {
                                Ok(()) => Ok(Response::Went(super::travel::Went::Started)),
                                Err(words) => Err(WorldError::NotStarted(words)),
                            };
                        } else if self.launcher_game_is_anothers(mac.as_ref(), Some(user)) {
                            super::travel::Detour::OtherAccount
                        } else {
                            super::travel::Detour::InGame
                        }
                    } else if direct {
                        let travel: std::sync::Arc<dyn super::travel::Travel> = self.travel.locked().clone().unwrap_or_else(|| std::sync::Arc::new(super::travel::Real));
                        let machine = self.launcher_machine_now();
                        let agents = self.launcher_agents(machine.as_ref());
                        // The person's VRChat is started under Home's one start lock: never two at once, and while one
                        // is starting the invite to oneself goes instead (that VRChat shows it once up).
                        let remote = self.view().vrchat.remote;
                        let started = self.launcher_started.locked();
                        // The route decided once, from one look at the processes, is the one taken.
                        let processes = travel.running();
                        let chosen = super::travel::route(remote, &processes, &agents, |p| travel.whose(p));
                        // A start claims profile 0 for itself, as Home's do (REQUEST15 fix B4). Go there says nothing of a
                        // start that never showed (it sends an invite instead): its claim never arms Home's second press.
                        let start = chosen == super::travel::Route::Start;
                        let recently = started.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(60));
                        // A private one that does not go with a start: VRChat is started without it, then it is delivered
                        // (Home's own two steps, on the default profile).
                        if start && !recently {
                            if !self.launcher_may_hand(machine.as_ref(), None, &instance, bound, Some(user)) {
                                drop(started);
                                return match self.launcher_start_there(&world, &instance, bound, user) {
                                    Ok(()) => Ok(Response::Went(super::travel::Went::Started)),
                                    Err(words) => Err(WorldError::NotStarted(words)),
                                };
                            }
                        }
                        // (To the game that runs nothing is started: nothing is held meanwhile.)
                        let held = start.then_some(started);
                        let claim = if start && !recently { Some(self.launcher_claim_unattended(0, self.view().settings.launch.last_mode)) } else { None };
                        let went = match claim {
                            Some(Err(_)) => Err(super::travel::GoFailure::Invite(super::travel::Detour::Asked)),
                            None if start => Err(super::travel::GoFailure::Invite(super::travel::Detour::Asked)),
                            _ => {
                                // A private instance is the account's own game's only: else the invite to oneself goes.
                                let may = |pid: Option<u32>| self.launcher_may_hand(machine.as_ref(), pid, &instance, bound, Some(user));
                                // A start is Home's Play in the mode last played, with the default profile's Options.
                                let launch = self.view().settings.launch.clone();
                                let options = orbiters_core::vrchat_launch::arguments(launch.last_mode, &launch, None);
                                let roster = machine.roster_now().unwrap_or_else(|| self.view().vrchat.runs.clone());
                                // Into a running VRChat, an instance that is not public goes with its short name (VRCX's way).
                                let short = || source.personal_until(user, || scope == Scope::of(&self.view()), deadline, |c| c.instance_short_name(&world, &instance)).ok().flatten();
                                // Into a running VRChat a place that is not public goes as the account's invite to itself, sent now (owner's
                                // decision, 2026-12-03); where it cannot be sent, the link (VRChat's page with Join).
                                let invited = chosen == super::travel::Route::Pipe
                                    && super::travel::invite_in_game(&instance)
                                    && pressed(|| source.personal_until(user, || scope == Scope::of(&self.view()), deadline, |c| c.invite_self(&world, &instance))).map_err(|e| failed = Some(e)).is_ok();
                                let went = if invited {
                                    Ok(super::travel::Went::Invited(super::travel::Detour::InGame))
                                } else {
                                    super::travel::go_on(travel.as_ref(), chosen, &processes, &agents, &world, &instance, &short, &options, &may)
                                };
                                // Followed by its VRChat's own log until it is there, as Home's are.
                                if let Ok(went) = &went {
                                    self.launcher_follow_go(&world, &instance, bound, user, went, &processes, &agents, travel.as_ref(), &roster);
                                }
                                went
                            }
                        };
                        match held {
                            Some(mut started) if went == Ok(super::travel::Went::Started) => *started = Some(std::time::Instant::now()),
                            _ => if let Some(Ok(id)) = claim { self.launcher_unclaim(id) },
                        }
                        match went {
                            Ok(went) => return Ok(Response::Went(went)),
                            Err(super::travel::GoFailure::AgentBusy) => return Err(WorldError::AgentBusy),
                            Err(super::travel::GoFailure::Start(words)) => return Err(WorldError::NotStarted(words)),
                            Err(super::travel::GoFailure::BadDestination) => return Err(WorldError::InvalidWorld),
                            Err(super::travel::GoFailure::Invite(why)) => why,
                        }
                    } else {
                        super::travel::Detour::Asked
                    };
                    if let Some(e) = failed {
                        return Err(WorldError::Api(e));
                    }
                    pressed(|| source.personal_until(user, || scope == Scope::of(&self.view()), deadline, |c| c.invite_self(&world, &instance))).map_err(WorldError::Api)?;
                    Ok(if direct { Response::Went(super::travel::Went::Invited(detour)) } else { Response::Invited })
                }
                _ => unreachable!(),
            }
        })
    }
}

/// A public instance as an invite to oneself names it: a number of at most five digits, and VRChat's region.
pub fn public_instance(instance: &str) -> bool {
    let (number, region) = instance.split_once('~').unwrap_or((instance, ""));
    let region_ok = region.is_empty() || ["us", "use", "eu", "jp"].iter().any(|r| region == format!("region({r})"));
    (1..=5).contains(&number.len()) && number.bytes().all(|c| c.is_ascii_digit()) && region_ok
}

/// The largest picture file a page may pick.
pub(crate) const PICTURE_FILE_LIMIT: u64 = 50 * 1024 * 1024;
/// VRChat's picture size for avatars and worlds (its SDK's camera takes them at 1200 × 900).
pub const PICTURE_SIZE: (u32, u32) = (1200, 900);
/// The shortest side a picked picture may have.
const PICTURE_MIN: u32 = 128;

impl Controller {
    /// Changes the picture of `id`, an avatar or a world of the signed-in VRChat account, to the picture file at `path`.
    /// Answers at once: the file is read, checked and made VRChat's size, then uploaded, on a thread of its own; its
    /// step and outcome are in [`Snapshot::vrchat_login`]'s `upload`, the outcome a notice too. One picture at a time.
    pub fn vrchat_picture(self: &Shared, scope: Scope, id: String, path: PathBuf, request: u64) {
        use super::vrchat_login::PictureUpload;
        // Never repeats, even after an account change empties the snapshot's record: a page takes each outcome once.
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        if scope != Scope::of(&self.view()) {
            return self.notify(NoticeKind::Error, tr("The account changed. Please try again."));
        }
        if Kind::of(&id).is_none() {
            return self.notify(NoticeKind::Error, tr("Only avatars' and worlds' pictures can be changed."));
        }
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed) + 1;
        let mut refused = Some(tr("The account changed. Please try again."));
        let Some(stamp) = self.vrchat_now() else { return self.notify(NoticeKind::Error, tr("Sign in to VRChat in Settings to change pictures.")) };
        self.publish_login(&stamp, |login, _| {
            refused = None;
            if !login.allowed || login.user.is_none() {
                refused = Some(tr("Sign in to VRChat in Settings to change pictures."));
            } else if login.upload.as_ref().is_some_and(PictureUpload::running) {
                refused = Some(tr("A picture is already uploading to VRChat. Try again once it is done."));
            } else {
                login.upload = Some(PictureUpload { serial, id: id.clone(), request, step: Some(Step::Checking), outcome: None });
            }
        });
        if let Some(message) = refused {
            return self.notify(NoticeKind::Error, message);
        }
        let ctl = self.clone();
        let theirs = stamp.clone();
        let finish = move |ctl: &Controller, result: std::result::Result<(), String>| {
            let mut ours = false;
            ctl.publish_login(&stamp, |login, _| {
                if let Some(u) = login.upload.as_mut().filter(|u| u.serial == serial) {
                    u.step = None;
                    u.outcome = Some(result.clone());
                    ours = true;
                }
            });
            // An account change meanwhile discarded it with the rest of the session's state.
            if ours {
                match result {
                    Ok(()) => ctl.notify(NoticeKind::Success, tr("Picture changed on VRChat")),
                    Err(e) => ctl.notify(NoticeKind::Error, tr!("The picture could not be changed: {error}", error = e)),
                }
            }
        };
        let spawned = std::thread::Builder::new().name("vrchat-picture".into()).spawn({
            let finish = finish.clone();
            move || {
                let result = ctl.replace_picture(&scope, &theirs, serial, &id, &path).map_err(|e| format!("{e:#}"));
                finish(&ctl, result);
            }
        });
        if spawned.is_err() {
            finish(self, Err(tr("The upload could not start.").into()));
        }
    }
    fn replace_picture(&self, scope: &Scope, stamp: &super::vrchat_scope::Stamp, serial: u64, id: &str, path: &Path) -> anyhow::Result<()> {
        let png = read_picture(path)?;
        anyhow::ensure!(*scope == Scope::of(&self.view()), "{}", tr("The account changed. Please try again."));
        self.vrchat_source().replace_image(id, &png, |step| {
            self.publish_login(stamp, |login, _| {
                if let Some(u) = login.upload.as_mut().filter(|u| u.serial == serial) {
                    u.step = Some(step);
                }
            });
        })?;
        keep_picture(&orbiters_projects::data_dir(), id, &png);
        Ok(())
    }
}

/// Reads a picked picture file (at most 50 MB) and makes it VRChat's ([`prepare_picture`]).
fn read_picture(path: &Path) -> anyhow::Result<Vec<u8>> {
    let meta = std::fs::metadata(path).map_err(|_| anyhow::anyhow!("{}", tr("The picture file could not be found.")))?;
    anyhow::ensure!(meta.is_file(), "{}", tr("Pick a picture file."));
    anyhow::ensure!(meta.len() > 0, "{}", tr("That file is empty."));
    anyhow::ensure!(meta.len() <= PICTURE_FILE_LIMIT, "{}", tr("That picture is over 50 MB. Pick a smaller one."));
    prepare_picture(&std::fs::read(path).map_err(|_| anyhow::anyhow!("{}", tr("The picture file could not be read.")))?)
}

/// A picture made VRChat's ([`fit_picture`]), as a PNG.
pub(crate) fn prepare_picture(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    use image::ImageEncoder as _;
    let rgb = fit_picture(bytes)?;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(&mut png, image::codecs::png::CompressionType::Best, image::codecs::png::FilterType::Adaptive)
        .write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)?;
    Ok(png)
}

/// A picture made VRChat's: a PNG, JPEG, WebP or GIF (its first frame) of at least 128 pixels a side, turned the way
/// its camera was held, cropped about its centre to 4:3 and made 1200 × 900, opaque (any transparency over black).
/// Cropped rather than letterboxed: VRChat shows these pictures edge to edge at 4:3 (its menus, the website, the SDK's
/// own camera pictures), where bars would show as part of the picture.
pub(crate) fn fit_picture(bytes: &[u8]) -> anyhow::Result<image::RgbImage> {
    use image::ImageDecoder as _;
    let not_a_picture = || anyhow::anyhow!("{}", tr("That file is not a picture VRChat can show (PNG, JPEG, WebP or GIF)."));
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    if reader.format().is_none() {
        return Err(not_a_picture());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| not_a_picture())?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(|_| not_a_picture())?;
    picture.apply_orientation(orientation);
    let (w, h) = (picture.width(), picture.height());
    anyhow::ensure!(w >= PICTURE_MIN && h >= PICTURE_MIN, "{}", tr!("That picture is {w} × {h} pixels: pick one of at least {min} on each side.", w = w, h = h, min = PICTURE_MIN));
    let (tw, th) = PICTURE_SIZE;
    let fitted = picture.resize_to_fill(tw, th, image::imageops::FilterType::Lanczos3).to_rgba8();
    Ok(image::RgbImage::from_fn(tw, th, |x, y| {
        let p = fitted.get_pixel(x, y).0;
        let a = p[3] as u32;
        image::Rgb([0, 1, 2].map(|i| ((p[i] as u32 * a + 127) / 255) as u8))
    }))
}

/// After a picture changed on VRChat, the copies this computer keeps (under `data`) show the new one at once: an
/// avatar's Toolkit picture and Orbiters' cached thumbnails of it, each only where one was kept, and a world's cached
/// thumbnail.
fn keep_picture(data: &Path, id: &str, png: &[u8]) {
    let name = orbiters_projects::avatars::filename(id);
    let files: Vec<PathBuf> = match Kind::of(id) {
        Some(Kind::Avatar) => std::iter::once(data.join("Avatars").join(format!("{name}.png")))
            .chain(["production", "development", "direct"].map(|server| data.join("avatar-thumbnails").join(server).join(format!("{name}.image"))))
            .filter(|f| f.is_file() || f.parent().is_some_and(|p| p.ends_with("direct")))
            .collect(),
        Some(Kind::World) => vec![data.join("world-thumbnails").join(format!("{name}.image"))],
        None => vec![],
    };
    for file in files {
        let lock = picture_lock(&file);
        let _ours = lock.locked();
        let tmp = file.with_extension("tmp");
        let written =
            file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&tmp, png)).and_then(|()| std::fs::rename(&tmp, &file));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        } else {
            let _ = std::fs::remove_file(file.with_extension("missing"));
        }
    }
}

/// Share avatar and world fetches across callers, windows and sessions. Serialize one picture's check/fetch/write so that
/// concurrent IPC requests cannot both miss the same cache entry; a kept one is read without waiting. A failed refresh retains
/// the old picture. Without `keep` ([`Scope::keeps`]) nothing is written: what is there is only read.
fn cached_avatar_picture(file: &Path, keep: bool, fetch: impl FnOnce() -> anyhow::Result<Option<Vec<u8>>>) -> anyhow::Result<Option<super::vrchat_login::Picture>> {
    let read = || std::fs::read(file).ok().and_then(|b| avatar_picture(&b));
    let fresh = || std::fs::metadata(file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 86400);
    if fresh() {
        if let Some(kept) = read() {
            return Ok(Some(kept));
        }
    }
    let lock = picture_lock(file);
    let _ours = lock.locked();
    let kept = read();
    if fresh() && kept.is_some() {
        return Ok(kept);
    }
    // An avatar VRChat had no picture for (or refused) is not asked for again before a day has passed.
    let missing = file.with_extension("missing");
    let missed = std::fs::metadata(&missing).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 86400);
    if missed && kept.is_none() {
        return Ok(None);
    }
    let miss = || {
        if let Some(parent) = missing.parent().filter(|_| keep) {
            std::fs::create_dir_all(parent).and_then(|()| std::fs::write(&missing, b"")).or_log("a file could not be written");
        }
    };
    match fetch() {
        Ok(Some(bytes)) => {
            if let Some(picture) = avatar_picture(&bytes) {
                if let Some(parent) = file.parent().filter(|_| keep) {
                    let tmp = file.with_extension("tmp");
                    std::fs::create_dir_all(parent).and_then(|()| std::fs::write(&tmp, &bytes)).and_then(|()| std::fs::rename(tmp, file)).or_log("a file could not be written");
                }
                let _ = std::fs::remove_file(&missing);
                Ok(Some(picture))
            } else if kept.is_some() {
                Ok(kept)
            } else {
                Err(orbiters_core::app_log::fault("invalid picture", None, "invalid picture")) // i18n: not shown (diagnostics only)
            }
        }
        Ok(None) => {
            if kept.is_none() {
                miss();
            }
            Ok(kept)
        }
        Err(_) if kept.is_some() => Ok(kept),
        // A failure (network, rate limit) is not remembered: the window does not ask again before its next start.
        Err(e) => Err(e),
    }
}

fn avatar_picture(bytes: &[u8]) -> Option<super::vrchat_login::Picture> {
    let rgb = orbiters_n4n0_core::picture::rgb_any(bytes).ok()?;
    let image = orbiters_n4n0_core::picture::letterbox(&rgb, 480, 360, [24, 24, 27]);
    let rgba = image.pixels.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect::<Vec<u8>>();
    Some(super::vrchat_login::Picture { width: 480, height: 360, rgba: rgba.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projects_direct_avatar_cache_avoids_fetch_and_refreshes_expired_entries() {
        let dir = std::env::temp_dir().join(format!("orbiters-direct-avatar-test-{}", std::process::id()));
        let file = dir.join("avtr_test.image");
        let input = image::RgbImage::from_pixel(4, 2, image::Rgb([200, 80, 40]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(input).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let error = cached_avatar_picture(&file, true, || Ok(Some(vec![1, 2, 3]))).unwrap_err();
        assert_eq!(PictureFailure::from_error(&error), PictureFailure::Decode);
        let error = cached_avatar_picture(&file, true, || Err(ureq::Error::StatusCode(503).into())).unwrap_err();
        assert_eq!(PictureFailure::from_error(&error), PictureFailure::Http(503));
        // N25: ApiError, context-wrapped ureq errors, and VRChat NotFound/UnsafeUrl/InvalidResponse must never drop to ("fetch", 0).
        let api_503 = anyhow::Error::new(orbiters_core::account::ApiError { status: 503, message: "busy".into(), code: None }).context("thumbnail lookup");
        assert_eq!(PictureFailure::from_error(&api_503), PictureFailure::Http(503));
        let api_404 = anyhow::Error::new(orbiters_core::account::ApiError { status: 404, message: "gone".into(), code: None });
        assert_eq!(PictureFailure::from_error(&api_404), PictureFailure::Http(404));
        assert!(PictureFailure::from_error(&api_404).is_terminal());
        let wrapped_ureq = anyhow::Error::new(ureq::Error::StatusCode(502)).context("download image");
        assert_eq!(PictureFailure::from_error(&wrapped_ureq), PictureFailure::Http(502));
        let vrc_not_found = anyhow::Error::new(orbiters_core::vrchat_api::Error::NotFound).context("vrchat avatar");
        assert_eq!(PictureFailure::from_error(&vrc_not_found), PictureFailure::Http(404));
        let vrc_unsafe = anyhow::Error::new(orbiters_core::vrchat_api::Error::UnsafeUrl);
        assert_eq!(PictureFailure::from_error(&vrc_unsafe), PictureFailure::UnsafeUrl);
        assert!(PictureFailure::UnsafeUrl.is_terminal());
        let vrc_invalid = anyhow::Error::new(orbiters_core::vrchat_api::Error::InvalidResponse);
        assert_eq!(PictureFailure::from_error(&vrc_invalid), PictureFailure::InvalidResponse);
        assert!(!PictureFailure::Http(503).is_terminal());
        let calls = std::cell::Cell::new(0);
        let fetch = || {
            calls.set(calls.get() + 1);
            Ok(Some(bytes.get_ref().clone()))
        };
        assert!(cached_avatar_picture(&file, true, fetch).unwrap().is_some());
        assert!(cached_avatar_picture(&file, true, fetch).unwrap().is_some());
        assert_eq!(calls.get(), 1);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(172800)).unwrap();
        assert!(cached_avatar_picture(&file, true, fetch).unwrap().is_some());
        assert_eq!(calls.get(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// DCT-5: while one picture is fetched, a kept one is read, another one is fetched, and a picture put on VRChat is kept; what
    /// was being fetched of that very one never replaces it, and it is fetched once.
    #[test]
    fn a_slow_picture_holds_up_no_other() {
        use std::sync::mpsc;
        let data = std::env::temp_dir().join(format!("orbiters-slow-picture-{}", uuid::Uuid::new_v4()));
        let file = |id: &str| data.join("world-thumbnails").join(format!("{}.image", orbiters_projects::avatars::filename(id)));
        let id = |n: u32| format!("wrld_00000000-0000-4000-8000-{n:012}");
        let png = |colour: u8| encoded(image::RgbaImage::from_pixel(4, 3, image::Rgba([colour, colour, colour, 255])));
        assert!(cached_avatar_picture(&file(&id(1)), true, || Ok(Some(png(1)))).unwrap().is_some());
        let (begun, slow) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let (file, id, png) = (&file, &id, &png);
            scope.spawn(move || {
                cached_avatar_picture(&file(&id(2)), true, || {
                    begun.send(()).unwrap();
                    let _ = wait.recv_timeout(std::time::Duration::from_secs(20));
                    Ok(Some(png(2)))
                })
            });
            slow.recv().unwrap();
            let (done, others) = mpsc::channel();
            let data = &data;
            scope.spawn(move || {
                let kept = cached_avatar_picture(&file(&id(1)), true, || panic!("kept")).unwrap().is_some();
                let other = cached_avatar_picture(&file(&id(3)), true, || Ok(Some(png(3)))).unwrap().is_some();
                keep_picture(data, &id(4), &png(4));
                done.send(kept && other && file(&id(4)).is_file()).unwrap();
            });
            let others = others.recv_timeout(std::time::Duration::from_secs(5));
            // Put on VRChat while its old one is still being fetched; and asked for once more.
            let replaced = scope.spawn(move || keep_picture(data, &id(2), &png(200)));
            let again = scope.spawn(move || cached_avatar_picture(&file(&id(2)), true, || panic!("fetched twice")));
            std::thread::sleep(std::time::Duration::from_millis(100));
            go.send(()).unwrap();
            replaced.join().unwrap();
            assert!(again.join().unwrap().unwrap().is_some());
            assert_eq!(others, Ok(true), "nothing waited for it");
            assert_eq!(std::fs::read(file(&id(2))).unwrap(), png(200), "the one put there stays");
        });
        std::fs::remove_dir_all(data).unwrap();
    }
    #[test]
    fn projects_missing_picture_expires_and_errors_are_not_cached() {
        let dir = std::env::temp_dir().join(format!("orbiters-missing-{}", uuid::Uuid::new_v4()));
        let file = dir.join("avtr_a.image");
        assert!(cached_avatar_picture(&file, true, || Ok(None)).unwrap().is_none());
        assert!(file.with_extension("missing").is_file());
        assert!(!file.exists());
        assert!(!file.with_extension("tmp").exists());
        assert!(cached_avatar_picture(&file, true, || panic!("negative cache missed")).unwrap().is_none());
        std::fs::File::options()
            .write(true)
            .open(file.with_extension("missing"))
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(172800))
            .unwrap();
        assert!(cached_avatar_picture(&file, true, || anyhow::bail!("offline")).is_err());
        let png = encoded(image::RgbaImage::from_pixel(4, 3, image::Rgba([1, 2, 3, 255])));
        assert!(cached_avatar_picture(&file, true, || Ok(Some(png))).unwrap().is_some());
        assert!(!file.with_extension("missing").exists());
        let other = dir.join("avtr_b.image");
        assert!(cached_avatar_picture(&other, true, || anyhow::bail!("rate limited")).is_err());
        assert!(!other.with_extension("missing").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn projects_avatar_pictures_keep_the_source_aspect_ratio() {
        let input = image::RgbImage::from_pixel(4, 2, image::Rgb([200, 80, 40]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(input).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let p = avatar_picture(bytes.get_ref()).unwrap();
        assert_eq!((p.width, p.height), (480, 360));
        assert_eq!(&p.rgba[..4], &[24, 24, 27, 255]);
        let middle = (180 * 480 + 240) * 4;
        assert_eq!(&p.rgba[middle..middle + 4], &[200, 80, 40, 255]);
        assert!(avatar_picture(b"broken image").is_none());
    }
    #[test]
    fn data_scope_tracks_account_environment_and_session_revocation() {
        let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
        let base = Scope::of(&s);
        s.settings.development = !s.settings.development;
        assert_ne!(base, Scope::of(&s));
        s.settings.development = !s.settings.development;
        s.vrchat_login.allowed = true;
        s.vrchat_login.user = Some(User { id: "usr_test".into(), ..Default::default() });
        let signed_in = Scope::of(&s);
        s.vrchat_login.user = None;
        assert_ne!(signed_in, Scope::of(&s));
        let c = Controller::new(s.settings);
        assert!(c.vrchat_data(signed_in, Request::Friends).unwrap_err().contains("account changed"));
    }
    #[test]
    fn unavailable_instance_keeps_unknown_without_using_a_session() {
        let c = Controller::new(orbiters_core::settings::Settings::default());
        assert!(matches!(
            c.vrchat_data(Scope::of(&c.view()), Request::Instance { world: "wrld_test".into(), instance: "123".into() }),
            Ok(Response::Instance(None))
        ));
    }
    #[test]
    fn ownership_is_none_without_a_personal_session_and_asked_in_batches() {
        let c = Controller::new(orbiters_core::settings::Settings::default());
        let scope = Scope::of(&c.view());
        assert!(
            matches!(c.vrchat_data(scope.clone(), Request::Owned { ids: vec!["avtr_a".into(), "wrld_b".into()] }), Ok(Response::Owned(ids)) if ids.is_empty())
        );
        let many = (0..=OWNED_BATCH).map(|i| format!("avtr_{i}")).collect();
        assert!(c.vrchat_data(scope.clone(), Request::Owned { ids: many }).unwrap_err().contains("Too many"));
        assert!(
            matches!(c.vrchat_data(scope.clone(), Request::Authors { ids: vec!["avtr_a".into(), "wrld_b".into()] }), Ok(Response::Authors(m)) if m.is_empty())
        );
        let many = (0..=OWNED_BATCH).map(|i| format!("avtr_{i}")).collect();
        assert!(c.vrchat_data(scope, Request::Authors { ids: many }).unwrap_err().contains("Too many"));
    }
    #[test]
    fn world_lists_and_invites_are_checked_before_any_request() {
        use orbiters_core::maps::WorldList;
        let c = Controller::new(orbiters_core::settings::Settings::default());
        let scope = Scope::of(&c.view());
        let ask = |request| c.vrchat_data(scope.clone(), request).unwrap_err();
        assert!(ask(Request::WorldList { list: WorldList::Search(" a ".into()), page: 0 }).contains("two characters"));
        assert!(ask(Request::WorldList { list: WorldList::Popular, page: 21 }).contains("too far"));
        // Without a personal session: the lists only VRChat has say to sign in, and nothing is sent.
        assert!(ask(Request::WorldList { list: WorldList::Favorites, page: 0 }).contains("Sign in to VRChat"));
        let home = "wrld_4432ea9b-729c-46e3-8eaf-846aa0a37fdd";
        assert!(matches!(c.vrchat_data(scope.clone(), Request::InviteSelf { world: home.into(), instance: "48213~region(eu)".into() }),
            Ok(Response::WorldError(WorldError::SignInRequired))));
        for bad in ["48213~private(usr_x)", "123456", "", "1~region(mars)", "12a"] {
            assert!(!public_instance(bad), "{bad}");
            assert!(matches!(c.vrchat_data(scope.clone(), Request::InviteSelf { world: home.into(), instance: bad.into() }),
                Ok(Response::WorldError(WorldError::SignInRequired))));
        }
        assert!(public_instance("7") && public_instance("48213~region(use)"));
        c.update(|s| {
            s.account.state = crate::state::AccountState::SignedIn { username: "tester".into() };
            s.account.development = Server::current() == Server::Development;
            s.vrchat_login.allowed = true;
            s.vrchat_login.user = Some(User { id: "usr_test".into(), ..Default::default() });
        });
        assert!(matches!(c.vrchat_data(Scope::of(&c.view()), Request::InviteSelf { world: "wrld_../x".into(), instance: "1".into() }),
            Ok(Response::WorldError(WorldError::InvalidWorld))));
    }
    fn encoded(picture: image::RgbaImage) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(picture).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }
    fn near(a: image::Rgb<u8>, b: [u8; 3]) -> bool {
        a.0.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 6)
    }
    #[test]
    fn pictures_are_cropped_about_their_centre_to_vrchats_size() {
        use image::GenericImageView as _;
        let (red, green, blue) = (image::Rgba([220, 30, 30, 255]), image::Rgba([30, 200, 60, 255]), image::Rgba([30, 60, 220, 255]));
        // 1920 × 900 is 1200 × 900 with 360 pixels more on each side: bands of 300 at the edges fall off.
        let wide = image::RgbaImage::from_fn(1920, 900, |x, _| {
            if x < 300 {
                red
            } else if x >= 1620 {
                blue
            } else {
                green
            }
        });
        // 600 × 1200 scales to 1200 × 2400, of which the middle 900 stay: bands of 200 (400 scaled) fall off.
        let tall = image::RgbaImage::from_fn(600, 1200, |_, y| {
            if y < 200 {
                red
            } else if y >= 1000 {
                blue
            } else {
                green
            }
        });
        for source in [wide, tall] {
            let png = prepare_picture(&encoded(source)).unwrap();
            assert_eq!(image::guess_format(&png).unwrap(), image::ImageFormat::Png);
            let out = image::load_from_memory(&png).unwrap();
            assert_eq!(out.dimensions(), PICTURE_SIZE);
            let out = out.to_rgb8();
            for (x, y) in [(0, 0), (1199, 0), (0, 899), (1199, 899), (600, 450)] {
                assert!(near(*out.get_pixel(x, y), [30, 200, 60]), "{:?} at {x}, {y}", out.get_pixel(x, y));
            }
        }
        // Opaque: transparency over black.
        let clear = prepare_picture(&encoded(image::RgbaImage::from_pixel(400, 300, image::Rgba([255, 255, 255, 0])))).unwrap();
        assert_eq!(image::load_from_memory(&clear).unwrap().to_rgb8().get_pixel(10, 10).0, [0, 0, 0]);
        // Too small, or not a picture at all.
        assert!(prepare_picture(&encoded(image::RgbaImage::new(100, 400))).unwrap_err().to_string().contains("100 × 400"));
        assert!(prepare_picture(b"definitely not a picture").unwrap_err().to_string().contains("not a picture"));
    }
    #[test]
    fn picked_files_are_checked_before_anything_is_decoded() {
        let dir = std::env::temp_dir().join(format!("orbiters-picture-file-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(read_picture(&dir.join("missing.png")).unwrap_err().to_string().contains("could not be found"));
        assert!(read_picture(&dir).unwrap_err().to_string().contains("Pick a picture file"));
        std::fs::write(dir.join("empty.png"), b"").unwrap();
        assert!(read_picture(&dir.join("empty.png")).unwrap_err().to_string().contains("empty"));
        std::fs::write(dir.join("ok.png"), encoded(image::RgbaImage::from_pixel(320, 240, image::Rgba([1, 2, 3, 255])))).unwrap();
        assert!(read_picture(&dir.join("ok.png")).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn a_changed_picture_replaces_only_the_copies_kept_of_it() {
        let data = std::env::temp_dir().join(format!("orbiters-picture-test-{}", uuid::Uuid::new_v4()));
        let toolkit = data.join("Avatars").join("avtr_a.png");
        std::fs::create_dir_all(toolkit.parent().unwrap()).unwrap();
        std::fs::write(&toolkit, b"old").unwrap();
        keep_picture(&data, "avtr_a", b"new");
        assert_eq!(std::fs::read(&toolkit).unwrap(), b"new");
        // Direct fetches must see the upload even when no previous picture existed.
        assert_eq!(std::fs::read(data.join("avatar-thumbnails/direct/avtr_a.image")).unwrap(), b"new");
        keep_picture(&data, "avtr_other", b"new");
        assert!(!data.join("Avatars").join("avtr_other.png").exists());
        keep_picture(&data, "wrld_b", b"world");
        assert_eq!(std::fs::read(data.join("world-thumbnails").join("wrld_b.image")).unwrap(), b"world");
        assert_eq!(std::fs::read_dir(data.join("Avatars")).unwrap().count(), 1);
        std::fs::remove_dir_all(&data).unwrap();
    }
    #[test]
    fn pictures_need_a_vrchat_session_and_go_one_at_a_time() {
        let c = Controller::new(orbiters_core::settings::Settings::default());
        c.vrchat_picture(Scope::of(&c.view()), "avtr_a".into(), "picture.png".into(), 0);
        assert!(c.view().vrchat_login.upload.is_none());
        assert!(c.take_notices().iter().any(|n| format!("{n:?}").contains("Sign in to VRChat")));
        c.test_vrchat(vec![]);
        c.update(|s| {
            s.vrchat_login.upload =
                Some(super::super::vrchat_login::PictureUpload { serial: 0, id: "avtr_b".into(), step: Some(Step::Uploading), outcome: None, ..Default::default() });
        });
        c.vrchat_picture(Scope::of(&c.view()), "avtr_a".into(), "picture.png".into(), 0);
        assert_eq!(c.view().vrchat_login.upload.as_ref().unwrap().id, "avtr_b");
        assert!(c.take_notices().iter().any(|n| format!("{n:?}").contains("already uploading")));
        c.vrchat_picture(Scope::of(&c.view()), "usr_test".into(), "picture.png".into(), 0);
        assert!(c.take_notices().iter().any(|n| format!("{n:?}").contains("Only avatars")));
    }
    #[test]
    fn chooser_scope_changes_before_and_during_work_discard_results() {
        use std::cell::Cell;
        let c = Controller::new(orbiters_core::settings::Settings::default());
        let scope = Scope::of(&c.view());
        let mut changed = scope.clone(); changed.revision += 1;
        assert!(matches!(scoped_world_work(&scope, || changed.clone(), || panic!("stale work ran")), Response::WorldError(WorldError::AccountChanged)));
        let finished = Cell::new(false);
        let result = scoped_world_work(&scope, || if finished.get() { changed.clone() } else { scope.clone() }, || {
            finished.set(true); Ok(Response::Invited)
        });
        assert!(matches!(result, Response::WorldError(WorldError::AccountChanged)));
    }
    #[test]
    fn chooser_permits_only_exact_listed_world_account_and_revision() {
        let c = Controller::new(orbiters_core::settings::Settings::default());
        let scope = Scope::of(&c.view());
        let item = orbiters_core::vrchat_api::WorldInstance {world:"wrld_test".into(),id:"1~hidden(usr_test)".into(),
            access:orbiters_core::vrchat_api::InstanceAccess::FriendsPlus,region:"eu".into(),occupants:1,capacity:Some(20),friends:None,full:false,closed:false,can_join:true};
        let mut permits = InstancePermits::default();
        assert!(!permits.contains(&scope,"wrld_test",&item.id));
        permits.allow(&scope,"wrld_test",std::slice::from_ref(&item));
        assert!(permits.contains(&scope,"wrld_test",&item.id));
        assert!(!permits.contains(&scope,"wrld_test","2"));
        assert!(!permits.contains(&scope,"wrld_other",&item.id));
        let mut changed=scope.clone();changed.revision+=1;
        assert!(!permits.contains(&changed,"wrld_test",&item.id));
        permits.allow(&scope,"wrld_test",&[]);
        assert!(!permits.contains(&scope,"wrld_test",&item.id));
    }
    #[test]
    fn chooser_service_refuses_unlisted_ids_before_any_http() {
        let c = Controller::new(orbiters_core::settings::Settings::default());
        c.update(|s| {
            s.account.state=crate::state::AccountState::SignedIn {username:"tester".into()};
            s.account.development=Server::current()==Server::Development;
            s.vrchat_login.allowed=true; s.vrchat_login.user=Some(User {id:"usr_test".into(),..Default::default()});
        });
        let result=c.vrchat_data(Scope::of(&c.view()),Request::InviteSelf {
            world:"wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b".into(),instance:"12345".into()
        }).unwrap();
        assert!(matches!(result,Response::WorldError(WorldError::NotListed)));
    }
    const REVIEW_WORLD: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
    const REVIEW_ID: &str = "123~private(usr_test)~region(eu)~nonce(opaque)";
    fn review_instance() -> serde_json::Value {
        serde_json::json!({"worldId":REVIEW_WORLD,"instanceId":REVIEW_ID,"accessType":"invite","ownerId":"usr_test","region":"eu","n_users":1,"capacity":20,"active":true})
    }
    #[test]
    fn review_service_list_create_fresh_lookup_and_invite() {
        for create in [false, true] {
            let ctl = Controller::new(orbiters_core::settings::Settings::default());
            let mut replies = if create { vec![(200,review_instance())] } else { vec![(200,serde_json::json!({"instances":[[REVIEW_ID,1,{}]]})),(200,review_instance())] };
            replies.extend([(200,review_instance()),(200,serde_json::json!({}))]);
            let (_, calls) = ctl.test_vrchat(replies);
            let scope = Scope::of(&ctl.view());
            let request = if create { Request::CreateInstance { world: REVIEW_WORLD.into(), access: orbiters_core::vrchat_api::CreateAccess::Invite, region: orbiters_core::vrchat_api::InstanceRegion::Eu } } else { Request::WorldInstances {world:REVIEW_WORLD.into()} };
            let result = ctl.vrchat_data(scope.clone(),request).unwrap();
            assert!(matches!(result,Response::CreatedInstance(_) | Response::WorldInstances(_)), "{result:?}");
            assert!(matches!(ctl.vrchat_data(scope,Request::InviteSelf {world:REVIEW_WORLD.into(),instance:REVIEW_ID.into()}).unwrap(),Response::Invited));
            let calls = calls.lock().unwrap();
            assert_eq!(calls.last().unwrap().0,"POST");
            assert!(calls.last().unwrap().1.contains("/invite/myself/to/"));
            assert!(calls.last().unwrap().1.ends_with(&format!("/invite/myself/to/{REVIEW_WORLD}:{REVIEW_ID}")));
        }
    }
    #[test]
    fn review_service_fresh_refusals_and_transport_errors() {
        for mode in ["full","closed","null","401","429"] {
            let ctl = Controller::new(orbiters_core::settings::Settings::default());
            let mut fresh = review_instance();
            if mode=="full" { fresh["full"]=true.into(); }
            if mode=="closed" { fresh["hardClose"]=true.into(); }
            if mode=="null" { fresh=serde_json::Value::Null; }
            let status = mode.parse().unwrap_or(200);
            let mut replies = vec![(200,review_instance()),(status,fresh)];
            // r20: a 401 is looked into once (who is signed in) before the session counts as ended.
            if status == 401 { replies.push((401,serde_json::json!({}))); }
            let (_, calls) = ctl.test_vrchat(replies);
            let scope=Scope::of(&ctl.view());
            ctl.vrchat_data(scope.clone(),Request::CreateInstance {world:REVIEW_WORLD.into(),access:orbiters_core::vrchat_api::CreateAccess::Invite,region:orbiters_core::vrchat_api::InstanceRegion::Eu}).unwrap();
            let result=ctl.vrchat_data(scope,Request::InviteSelf {world:REVIEW_WORLD.into(),instance:REVIEW_ID.into()}).unwrap();
            assert!(matches!(result,Response::WorldError(_)),"{mode}: {result:?}");
            assert!(!calls.lock().unwrap().iter().any(|(_,u)|u.contains("/invite/myself")));
        }
        for status in [401,429] {
            let ctl=Controller::new(orbiters_core::settings::Settings::default());
            ctl.test_vrchat(if status == 401 { vec![(401,serde_json::json!({})),(401,serde_json::json!({}))] } else { vec![(status,serde_json::json!({}))] });
            assert!(matches!(ctl.vrchat_data(Scope::of(&ctl.view()),Request::CreateInstance {world:REVIEW_WORLD.into(),access:orbiters_core::vrchat_api::CreateAccess::Invite,region:orbiters_core::vrchat_api::InstanceRegion::Eu}).unwrap(),Response::WorldError(WorldError::Api(_))));
        }
    }
    #[test]
    fn review_signout_acceptance_invalidates_queued_create_before_unlock() {
        let ctl=Controller::new(orbiters_core::settings::Settings::default());
        let (client,calls)=ctl.test_vrchat(vec![(200,serde_json::json!({}))]);
        let locked=client.lock().unwrap();
        let source=ctl.vrchat_source();
        let scope=Scope::of(&ctl.view());
        ctl.vrchat_command(super::super::vrchat_login::Command::SignOut);
        assert_ne!(scope,Scope::of(&ctl.view()),"sign-out must invalidate synchronously");
        assert!(ctl.view().vrchat_login.user.is_none(),"new requests must also be refused while logout waits");
        drop(locked);
        let result=source.personal("usr_test",|| true,|c|c.create_instance(REVIEW_WORLD,orbiters_core::vrchat_api::CreateAccess::Invite,orbiters_core::vrchat_api::InstanceRegion::Eu));
        assert!(result.is_err());
        assert!(!calls.lock().unwrap().iter().any(|(m,_)|m=="POST"));
    }
    #[test]
    fn review_expired_queued_create_never_posts_and_permits_expire() {
        let ctl=Controller::new(orbiters_core::settings::Settings::default());
        let (_,calls)=ctl.test_vrchat(vec![]);
        let result=ctl.vrchat_data_until(Scope::of(&ctl.view()),Request::CreateInstance {world:REVIEW_WORLD.into(),access:orbiters_core::vrchat_api::CreateAccess::Invite,region:orbiters_core::vrchat_api::InstanceRegion::Eu},std::time::Instant::now()-std::time::Duration::from_secs(1)).unwrap();
        assert!(matches!(result,Response::WorldError(_)));
        assert!(calls.lock().unwrap().is_empty());
        let scope=Scope::of(&ctl.view());
        let permits=InstancePermits {entries:vec![(scope.clone(),REVIEW_WORLD.into(),REVIEW_ID.into(),std::time::Instant::now()-std::time::Duration::from_secs(301))],..Default::default()};
        assert!(!permits.contains(&scope,REVIEW_WORLD,REVIEW_ID));
    }

    #[test]
    fn review_invite_post_errors_are_not_success_and_scope_changes_do_no_http() {
        for status in [401,429,500] {
            let ctl=Controller::new(orbiters_core::settings::Settings::default());
            let mut replies=vec![(200,review_instance()),(200,review_instance()),(status,serde_json::json!({}))];
            if status==401 { replies.push((401,serde_json::json!({}))); }
            let (_,calls)=ctl.test_vrchat(replies);
            let scope=Scope::of(&ctl.view());
            ctl.vrchat_data(scope.clone(),Request::CreateInstance {world:REVIEW_WORLD.into(),access:orbiters_core::vrchat_api::CreateAccess::Invite,region:orbiters_core::vrchat_api::InstanceRegion::Eu}).unwrap();
            let reply=ctl.vrchat_data(scope.clone(),Request::InviteSelf {world:REVIEW_WORLD.into(),instance:REVIEW_ID.into()}).unwrap();
            assert!(matches!(reply,Response::WorldError(WorldError::Api(_))));
            if status==500 { assert!(matches!(reply,Response::WorldError(WorldError::Api(orbiters_core::vrchat_api::Error::OutcomeUnknown)))); }
            let before=calls.lock().unwrap().len();
            ctl.update(|s|s.vrchat_login.revision+=1);
            assert!(matches!(ctl.vrchat_data(scope,Request::InviteSelf {world:REVIEW_WORLD.into(),instance:REVIEW_ID.into()}).unwrap(),Response::WorldError(WorldError::AccountChanged)));
            assert_eq!(calls.lock().unwrap().len(),before);
        }
    }
    #[test]
    fn review_continuation_uses_server_ids_and_releases_bounded_batches() {
        let ctl=Controller::new(orbiters_core::settings::Settings::default());
        let ids:Vec<_>=(0..122).map(|n|format!("{n}~region(eu)")).collect();
        let mut replies=vec![(200,serde_json::json!({"instances":ids.iter().map(|id|serde_json::json!([id,1,{}])).collect::<Vec<_>>()}))];
        replies.extend(ids.iter().take(32).map(|id|{let mut v=review_instance();v["instanceId"]=id.clone().into();v["accessType"]="public".into();(200,v)}));
        let (_,calls)=ctl.test_vrchat(replies);
        let scope=Scope::of(&ctl.view());
        let Response::WorldInstances(first)=ctl.vrchat_data(scope.clone(),Request::WorldInstances {world:REVIEW_WORLD.into()}).unwrap() else {panic!("no listing")};
        assert_eq!(first.items.len(),16);assert_eq!(first.remaining.len(),106);
        let bad=ctl.vrchat_data(scope.clone(),Request::WorldInstancesNext {world:REVIEW_WORLD.into(),instances:vec!["arbitrary".into()]}).unwrap();
        assert!(matches!(bad,Response::WorldError(WorldError::NotListed)));
        let Response::WorldInstances(next)=ctl.vrchat_data(scope,Request::WorldInstancesNext {world:REVIEW_WORLD.into(),instances:first.remaining}).unwrap() else {panic!("no continuation")};
        assert_eq!(next.items.len(),16);assert_eq!(next.remaining.len(),90);assert_eq!(calls.lock().unwrap().len(),33);
    }

    /// Batch 1230: the world's page asks for its first instances alone (4 lookups, one a second at VRChat's pace: rows after
    /// about 4 s instead of 16), then for the next ones with the ids the server gave.
    #[test]
    fn the_worlds_page_gets_its_first_instances_first() {
        let ctl=Controller::new(orbiters_core::settings::Settings::default());
        let ids:Vec<_>=(0..10).map(|n|format!("{n}~region(eu)")).collect();
        let mut replies=vec![(200,serde_json::json!({"instances":ids.iter().map(|id|serde_json::json!([id,1,{}])).collect::<Vec<_>>()}))];
        replies.extend(ids.iter().map(|id|{let mut v=review_instance();v["instanceId"]=id.clone().into();v["accessType"]="public".into();(200,v)}));
        let (_,calls)=ctl.test_vrchat(replies);
        let scope=Scope::of(&ctl.view());
        let Response::WorldInstances(first)=ctl.vrchat_data(scope.clone(),Request::WorldInstancesFirst {world:REVIEW_WORLD.into()}).unwrap() else {panic!("no listing")};
        assert_eq!((first.items.len(),first.remaining.len(),calls.lock().unwrap().len()),(FIRST_INSTANCES,10-FIRST_INSTANCES,1+FIRST_INSTANCES));
        let Response::WorldInstances(next)=ctl.vrchat_data(scope,Request::WorldInstancesNext {world:REVIEW_WORLD.into(),instances:first.remaining}).unwrap() else {panic!("no continuation")};
        assert_eq!((next.items.len(),next.remaining.len(),calls.lock().unwrap().len()),(10-FIRST_INSTANCES,0,11));
    }

    #[test]
    fn review_changed_account_environment_and_user_refuse_before_http() {
        let ctl=Controller::new(orbiters_core::settings::Settings::default());
        let (_,calls)=ctl.test_vrchat(vec![]);
        let scope=Scope::of(&ctl.view());
        for change in 0..3 {
            let mut stale=scope.clone();
            match change {0=>stale.member=Some("other".into()),1=>stale.user=Some("usr_other".into()),_=>stale.development=!stale.development}
            assert!(matches!(ctl.vrchat_data(stale,Request::CreateInstance {world:REVIEW_WORLD.into(),access:orbiters_core::vrchat_api::CreateAccess::Public,region:orbiters_core::vrchat_api::InstanceRegion::Eu}).unwrap(),Response::WorldError(WorldError::AccountChanged)));
        }
        assert!(calls.lock().unwrap().is_empty());
    }

    /// VRChat's answer to making a Friends+ instance (2026-11-15, the fields read): nobody in it yet, `active: false`.
    fn made_answer(world: &str) -> serde_json::Value {
        serde_json::json!({"worldId":world,"instanceId":MADE_ID,"accessType":"friendsPlus","ownerId":"usr_test","region":"eu",
            "n_users":0,"capacity":80,"full":false,"active":false,"users":[]})
    }
    const MADE_ID: &str = "40001~hidden(usr_test)~region(eu)";
    // Worlds of their own (permits are per controller since BUILD-7; kept apart all the same).
    const MADE_WORLD: &str = "wrld_5a3b0020-1a2b-4c3d-8e4f-0a1b2c3d4833";
    const KEEP_WORLD: &str = "wrld_5a3b0020-1a2b-4c3d-8e4f-0a1b2c3d4834";
    const DIRECT_WORLDS: [&str; 3] = ["wrld_5a3b0020-1a2b-4c3d-8e4f-0a1b2c3d4835", "wrld_5a3b0020-1a2b-4c3d-8e4f-0a1b2c3d4836", "wrld_5a3b0020-1a2b-4c3d-8e4f-0a1b2c3d4837"];
    /// The VRChats of `fake`, signed in with the test client's account by their own logs.
    struct Own(Vec<u32>, Option<&'static str>);
    impl crate::controller::launcher::Machine for Own {
        fn running(&self) -> Vec<(u32, bool)> {
            self.0.iter().map(|pid| (*pid, false)).collect()
        }
        fn installed(&self) -> bool {
            true
        }
        fn start(&self, _: &[String]) -> std::result::Result<(), String> {
            Ok(())
        }
        fn roster(&self) -> Option<Vec<crate::state::VrchatRunShown>> {
            Some(self.0.iter().map(|pid| crate::state::VrchatRunShown { pid: *pid, profile_known: true, account_id: self.1.map(str::to_owned), ..Default::default() }).collect())
        }
    }
    fn fake_pc(ctl: &Controller, fake: crate::controller::travel::tests::Fake) -> std::sync::Arc<crate::controller::travel::tests::Fake> {
        ctl.launcher_machine(std::sync::Arc::new(Own(fake.running.clone(), Some("usr_test"))));
        let fake = std::sync::Arc::new(fake);
        *ctl.travel.lock().unwrap() = Some(fake.clone() as std::sync::Arc<dyn crate::controller::travel::Travel>);
        fake
    }

    /// BUILD-7: a listing of the world between Make and Go (the page refreshing) does not forget the room just made,
    /// which VRChat may not list yet; and another controller's listing (another test) never touches this one's.
    #[test]
    fn a_made_instance_survives_a_new_listing_of_its_world() {
        let other = Controller::new(orbiters_core::settings::Settings::default());
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let (_, calls) = ctl.test_vrchat(vec![(200, made_answer(REVIEW_WORLD)), (200, serde_json::json!({"instances": []})), (200, made_answer(REVIEW_WORLD)), (200, serde_json::json!({}))]);
        let _ = other.test_vrchat(vec![(200, serde_json::json!({"instances": []}))]);
        let scope = Scope::of(&ctl.view());
        let Response::CreatedInstance(made) = ctl.vrchat_data(scope.clone(), Request::CreateInstance { world: REVIEW_WORLD.into(), access: orbiters_core::vrchat_api::CreateAccess::FriendsPlus, region: orbiters_core::vrchat_api::InstanceRegion::Eu }).unwrap() else { panic!("not made") };
        let Response::WorldInstances(listed) = ctl.vrchat_data(scope.clone(), Request::WorldInstances { world: REVIEW_WORLD.into() }).unwrap() else { panic!("no listing") };
        assert!(listed.items.is_empty(), "VRChat does not list it yet");
        let elsewhere = other.vrchat_data(Scope::of(&other.view()), Request::WorldInstances { world: REVIEW_WORLD.into() }).unwrap();
        assert!(matches!(elsewhere, Response::WorldInstances(_)), "{elsewhere:?}");
        let reply = ctl.vrchat_data(scope, Request::InviteSelf { world: REVIEW_WORLD.into(), instance: made.id }).unwrap();
        assert!(matches!(reply, Response::Invited), "{reply:?}");
        assert_eq!(calls.lock().unwrap().len(), 4);
    }

    /// Enzo's press (L-invite-error): Make a new one, Friends+, then the invite. A new instance said `active: false`, read
    /// as closed, never got its permit, and the invite was refused as "no longer on the list".
    #[test]
    fn a_new_instance_can_be_invited_to_at_once() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let (_, calls) = ctl.test_vrchat(vec![(200, made_answer(MADE_WORLD)), (200, made_answer(MADE_WORLD)), (200, serde_json::json!({}))]);
        let scope = Scope::of(&ctl.view());
        let Response::CreatedInstance(made) = ctl.vrchat_data(scope.clone(), Request::CreateInstance { world: MADE_WORLD.into(), access: orbiters_core::vrchat_api::CreateAccess::FriendsPlus, region: orbiters_core::vrchat_api::InstanceRegion::Eu }).unwrap() else { panic!("not made") };
        assert!(made.can_join);
        let reply = ctl.vrchat_data(scope, Request::InviteSelf { world: MADE_WORLD.into(), instance: made.id }).unwrap();
        assert!(matches!(reply, Response::Invited), "{reply:?}");
        assert!(calls.lock().unwrap().last().unwrap().1.ends_with(&format!("/invite/myself/to/{MADE_WORLD}:{MADE_ID}")));
    }

    #[test]
    fn making_one_keeps_the_listed_ones_open_to_go_to() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let kept = || { let mut v = review_instance(); v["worldId"] = KEEP_WORLD.into(); v };
        ctl.test_vrchat(vec![(200, serde_json::json!({"instances":[[REVIEW_ID,1,{}]]})), (200, kept()), (200, made_answer(KEEP_WORLD)), (200, kept()), (200, serde_json::json!({}))]);
        let pc = fake_pc(&ctl, crate::controller::travel::tests::Fake { running: vec![10], server: Some(10), ..Default::default() });
        let scope = Scope::of(&ctl.view());
        ctl.vrchat_data(scope.clone(), Request::WorldInstances { world: KEEP_WORLD.into() }).unwrap();
        ctl.vrchat_data(scope.clone(), Request::CreateInstance { world: KEEP_WORLD.into(), access: orbiters_core::vrchat_api::CreateAccess::FriendsPlus, region: orbiters_core::vrchat_api::InstanceRegion::Eu }).unwrap();
        let reply = ctl.vrchat_data(scope, Request::GoThere { world: KEEP_WORLD.into(), instance: REVIEW_ID.into() }).unwrap();
        // A private listed instance into the running game: the invite to oneself (owner's decision, 2026-12-03).
        assert!(matches!(reply, Response::Went(crate::controller::travel::Went::Invited(crate::controller::travel::Detour::InGame))), "{reply:?}");
        assert_eq!(pc.written.lock().unwrap().len(), 0);
    }

    /// Tenth verification: Go there hands a private place to no VRChat that is not known to be signed in with the account it is
    /// for, running or to be started: the invite to oneself goes, and says why. Nor one made for the account, whatever its kind.
    #[test]
    fn go_there_hands_a_private_place_to_no_other_account() {
        use crate::controller::travel::{tests::Fake, Detour, Went};
        for (access, id) in [(orbiters_core::vrchat_api::CreateAccess::FriendsPlus, MADE_ID), (orbiters_core::vrchat_api::CreateAccess::Public, "40001~region(eu)")] {
            for (running, account) in [(vec![10], None), (vec![10], Some("usr_other"))] {
                let ctl = Controller::new(orbiters_core::settings::Settings::default());
                ctl.update_settings(|s| drop(s.launch.profiles.insert(1, "Sample Alt".into())));
                let mut made = made_answer(MADE_WORLD);
                made["instanceId"] = id.into();
                if access == orbiters_core::vrchat_api::CreateAccess::Public {
                    made["accessType"] = "public".into();
                }
                let (_, calls) = ctl.test_vrchat(vec![(200, made.clone()), (200, made), (200, serde_json::json!({}))]);
                let pc = fake_pc(&ctl, Fake { server: running.first().copied(), running: running.clone(), ..Default::default() });
                ctl.launcher_machine(std::sync::Arc::new(Own(running.clone(), account)));
                let scope = Scope::of(&ctl.view());
                ctl.vrchat_data(scope.clone(), Request::CreateInstance { world: MADE_WORLD.into(), access, region: orbiters_core::vrchat_api::InstanceRegion::Eu }).unwrap();
                let reply = ctl.vrchat_data(scope, Request::GoThere { world: MADE_WORLD.into(), instance: id.into() }).unwrap();
                // The invite to oneself either way: as the owner's in-game route (2026-12-03), or because that game is not his.
                assert!(matches!(reply, Response::Went(Went::Invited(Detour::OtherAccount | Detour::InGame))), "{reply:?}");
                assert!(pc.written.lock().unwrap().is_empty() && pc.started.lock().unwrap().is_empty());
                assert!(calls.lock().unwrap().last().unwrap().1.contains("/invite/myself/to/"));
            }
        }
    }

    /// Owner's rule 1 (2026-12-03): Go there with no VRChat running starts it right in the instance, on one profile or several, a
    /// private one included (it was: where there were several, a start without it, then the place after it).
    #[test]
    fn go_there_s_start_carries_its_place_on_any_profile() {
        use crate::controller::travel::{tests::Fake, Went};
        for several in [false, true] {
            for (access, id) in [(orbiters_core::vrchat_api::CreateAccess::FriendsPlus, MADE_ID), (orbiters_core::vrchat_api::CreateAccess::Public, "40001~region(eu)")] {
                let ctl = Controller::new(orbiters_core::settings::Settings::default());
                let mut made = made_answer(MADE_WORLD);
                made["instanceId"] = id.into();
                if access == orbiters_core::vrchat_api::CreateAccess::Public {
                    made["accessType"] = "public".into();
                }
                let (_, calls) = ctl.test_vrchat(vec![(200, made.clone()), (200, made), (200, serde_json::json!({}))]);
                let pc = fake_pc(&ctl, Fake::default());
                let started = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
                ctl.launcher_machine(std::sync::Arc::new(Starts(started.clone())));
                ctl.update(|s| s.launcher.possible.play = true);
                if several {
                    ctl.update_settings(|s| drop(s.launch.profiles.insert(1, "Sample Alt".into())));
                }
                let scope = Scope::of(&ctl.view());
                ctl.vrchat_data(scope.clone(), Request::CreateInstance { world: MADE_WORLD.into(), access, region: orbiters_core::vrchat_api::InstanceRegion::Eu }).unwrap();
                let reply = ctl.vrchat_data(scope, Request::GoThere { world: MADE_WORLD.into(), instance: id.into() }).unwrap();
                assert!(matches!(reply, Response::Went(Went::Started)), "{reply:?}");
                // Owner's rule 1 (2026-12-03): VRChat starts IN the instance, however many profiles there are.
                assert_eq!((pc.started.lock().unwrap().len(), started.lock().unwrap().len()), (1, 0), "several: {several}");
                assert!(pc.started.lock().unwrap()[0].contains(id), "the start carries the link");
                assert!(!calls.lock().unwrap().iter().any(|(_, u)| u.contains("/invite/")), "no invite");
            }
        }
    }

    /// R4 (the verifier's case): whose an instance made here is outlives the five minutes it is listed for, another listing, and
    /// another account signed in: as that one it is neither gone to nor invited to.
    #[test]
    fn whose_an_instance_made_here_is_outlives_its_listing() {
        let mut permits = InstancePermits::default();
        let x = Scope { user: Some("usr_x".into()), ..Scope::of(&Controller::new(orbiters_core::settings::Settings::default()).view()) };
        let y = Scope { user: Some("usr_y".into()), revision: 9, ..x.clone() };
        permits.made(&x, MADE_WORLD, "1~region(eu)");
        permits.owned(MADE_WORLD, "1~region(eu)", "usr_x");
        assert!(permits.contains(&x, MADE_WORLD, "1~region(eu)") && !permits.contains(&y, MADE_WORLD, "1~region(eu)"));
        // Another account's listing of that world, which prunes what is X's.
        permits.allow(&y, MADE_WORLD, &[]);
        assert!(!permits.contains(&x, MADE_WORLD, "1~region(eu)"));
        assert_eq!(permits.owner(MADE_WORLD, "1~region(eu)"), Some("usr_x"));
        assert_eq!(permits.owner(MADE_WORLD, "2~region(eu)"), None);
        // However many are made after it (the verifier's case: the 1,025th took the first one's owner away).
        for n in 0..3000 {
            permits.owned(MADE_WORLD, &format!("{n}~region(us)"), "usr_y");
        }
        assert_eq!(permits.owner(MADE_WORLD, "1~region(eu)"), Some("usr_x"));
        // Listed for Y too (it is a public room): not Y's to be taken to from here, where there are several profiles.
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.update_settings(|s| drop(s.launch.profiles.insert(1, "Sample Alt".into())));
        let (_, calls) = ctl.test_vrchat(vec![(200, made_answer(MADE_WORLD)); 2]);
        let scope = Scope::of(&ctl.view());
        ctl.instance_permits.lock().unwrap().made(&scope, MADE_WORLD, MADE_ID);
        ctl.instance_permits.lock().unwrap().owned(MADE_WORLD, MADE_ID, "usr_x");
        for request in [Request::GoThere { world: MADE_WORLD.into(), instance: MADE_ID.into() }, Request::InviteSelf { world: MADE_WORLD.into(), instance: MADE_ID.into() }] {
            assert!(matches!(ctl.vrchat_data(scope.clone(), request).unwrap(), Response::WorldError(WorldError::NotListed)));
        }
        assert!(calls.lock().unwrap().is_empty());
    }

    /// Starts are kept, with what they were made with.
    struct Starts(std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>);
    impl crate::controller::launcher::Machine for Starts {
        fn running(&self) -> Vec<(u32, bool)> {
            Vec::new()
        }
        fn installed(&self) -> bool {
            true
        }
        fn start(&self, args: &[String]) -> std::result::Result<(), String> {
            self.0.lock().unwrap().push(args.to_vec());
            Ok(())
        }
    }

    /// A Mac's machine: Obelisk runs the game, whose starts are kept.
    struct OnMac {
        running: Vec<u32>,
        account: Option<&'static str>,
        starts: std::sync::Mutex<Vec<Vec<String>>>,
    }
    impl crate::controller::launcher::Machine for OnMac {
        fn running(&self) -> Vec<(u32, bool)> {
            self.running.iter().map(|pid| (*pid, true)).collect()
        }
        fn installed(&self) -> bool {
            true
        }
        fn by_hand(&self) -> bool {
            true
        }
        fn direct(&self) -> bool {
            true
        }
        fn roster(&self) -> Option<Vec<crate::state::VrchatRunShown>> {
            Some(self.running.iter().map(|pid| crate::state::VrchatRunShown { pid: *pid, profile_known: true, account_id: self.account.map(str::to_owned), ..Default::default() }).collect())
        }
        fn start(&self, args: &[String]) -> std::result::Result<(), String> {
            self.starts.lock().unwrap().push(args.to_vec());
            Ok(())
        }
    }

    /// The Mac's test session of 2026-12-23: making an instance from the overlay failed with "VRChat is started this way on Windows".
    /// In the game it is the invite to oneself and never a second start (docs/launch-rules.md, rule 2); with none running, Home's own
    /// start, in the instance (rule 1). No link pipe is there, and none is looked for.
    #[test]
    fn go_there_on_a_mac_invites_in_the_game_and_starts_only_without_one() {
        use crate::controller::travel::{tests::Fake, Detour, Went};
        for (running, account, several, access, id) in [
            (vec![10], Some("usr_test"), false, orbiters_core::vrchat_api::CreateAccess::FriendsPlus, MADE_ID),
            (vec![10], Some("usr_test"), true, orbiters_core::vrchat_api::CreateAccess::Public, "40001~region(eu)"),
            (vec![10], None, true, orbiters_core::vrchat_api::CreateAccess::FriendsPlus, MADE_ID),
            (vec![10], Some("usr_other"), true, orbiters_core::vrchat_api::CreateAccess::FriendsPlus, MADE_ID),
            (vec![], None, false, orbiters_core::vrchat_api::CreateAccess::FriendsPlus, MADE_ID),
            (vec![], None, true, orbiters_core::vrchat_api::CreateAccess::Public, "40001~region(eu)"),
        ] {
            let what = format!("running {running:?} as {account:?}, several: {several}, {id}");
            let ctl = Controller::new(orbiters_core::settings::Settings::default());
            let mut made = made_answer(MADE_WORLD);
            made["instanceId"] = id.into();
            if access == orbiters_core::vrchat_api::CreateAccess::Public {
                made["accessType"] = "public".into();
            }
            let (_, calls) = ctl.test_vrchat(vec![(200, made.clone()), (200, made), (200, serde_json::json!({}))]);
            // (what Windows' way sees on a Mac: no process of VRChat's name)
            let pc = fake_pc(&ctl, Fake::default());
            let mac = std::sync::Arc::new(OnMac { running: running.clone(), account, starts: Default::default() });
            ctl.launcher_machine(mac.clone());
            ctl.update(|s| s.launcher.possible.play = true);
            if several {
                ctl.update_settings(|s| drop(s.launch.profiles.insert(1, "Sample Alt".into())));
            }
            let scope = Scope::of(&ctl.view());
            ctl.vrchat_data(scope.clone(), Request::CreateInstance { world: MADE_WORLD.into(), access, region: orbiters_core::vrchat_api::InstanceRegion::Eu }).unwrap();
            let reply = ctl.vrchat_data(scope, Request::GoThere { world: MADE_WORLD.into(), instance: id.into() }).unwrap();
            assert!(pc.started.lock().unwrap().is_empty() && pc.written.lock().unwrap().is_empty(), "{what}: Windows' way is not taken");
            let starts = mac.starts.lock().unwrap().clone();
            let invited = calls.lock().unwrap().iter().any(|(_, url)| url.contains("/invite/myself/to/"));
            if running.is_empty() {
                assert!(matches!(reply, Response::Went(Went::Started)), "{what}: {reply:?}");
                assert_eq!(starts.len(), 1, "{what}");
                assert!(starts[0].iter().any(|a| a.contains(id)), "{what}: the start carries the place: {starts:?}");
                assert!(!invited, "{what}");
            } else {
                let because = if account == Some("usr_other") { Detour::OtherAccount } else { Detour::InGame };
                assert!(matches!(reply, Response::Went(Went::Invited(why)) if why == because), "{what}: {reply:?}");
                assert!(starts.is_empty() && invited, "{what}: never a second start");
            }
        }
    }

    /// L-go-direct: a new instance, then straight there through the person's own VRChat; no invite is sent.
    #[test]
    fn go_there_takes_the_person_directly_and_invites_only_where_it_cannot() {
        use crate::controller::travel::{tests::Fake, Detour, Went};
        let make = |world: &str| Request::CreateInstance { world: world.into(), access: orbiters_core::vrchat_api::CreateAccess::FriendsPlus, region: orbiters_core::vrchat_api::InstanceRegion::Eu };
        let go = |world: &str| Request::GoThere { world: world.into(), instance: MADE_ID.into() };
        // The person's VRChat owns the link pipe.
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let world = DIRECT_WORLDS[0];
        let short = serde_json::json!({"secureName": "7eavhhng", "shortName": "02u7yz8j"});
        let (_, calls) = ctl.test_vrchat(vec![(200, made_answer(DIRECT_WORLDS[0])), (200, made_answer(DIRECT_WORLDS[0])), (200, short)]);
        let pc = fake_pc(&ctl, Fake { running: vec![10], server: Some(10), ..Default::default() });
        let scope = Scope::of(&ctl.view());
        ctl.vrchat_data(scope.clone(), make(world)).unwrap();
        // Owner's decision (2026-12-03): a new Friends+ instance into the running VRChat is the invite to himself, sent at once; nothing
        // is written into the game (a link there only opens the world's page).
        assert!(matches!(ctl.vrchat_data(scope, go(world)).unwrap(), Response::Went(Went::Invited(Detour::InGame))));
        assert!(pc.written.lock().unwrap().is_empty());
        assert!(calls.lock().unwrap().last().unwrap().1.contains("/invite/myself/to/"));
        // A bridge side session owns the pipe: nothing written there, the invite goes, and says why.
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.update_settings(|s| drop(s.launch.profiles.insert(1, "Sample Alt".into())));
        let world = DIRECT_WORLDS[1];
        let (_, calls) = ctl.test_vrchat(vec![(200, made_answer(DIRECT_WORLDS[1])), (200, made_answer(DIRECT_WORLDS[1])), (200, serde_json::json!({}))]);
        let pc = fake_pc(&ctl, Fake { running: vec![20, 10], server: Some(20), side_args: vec![20], ..Default::default() });
        let scope = Scope::of(&ctl.view());
        ctl.vrchat_data(scope.clone(), make(world)).unwrap();
        // (A private place in game is the invite to oneself before any pipe is looked at, owner's decision 2026-12-03.)
        assert!(matches!(ctl.vrchat_data(scope, go(world)).unwrap(), Response::Went(Went::Invited(Detour::OtherVrchat | Detour::InGame))));
        assert!(pc.written.lock().unwrap().is_empty());
        assert!(calls.lock().unwrap().last().unwrap().1.contains("/invite/myself/to/"));
        // The add-on's main VRChat alone: nothing moved, nothing sent.
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let world = DIRECT_WORLDS[2];
        let (_, calls) = ctl.test_vrchat(vec![(200, made_answer(DIRECT_WORLDS[2])), (200, made_answer(DIRECT_WORLDS[2]))]);
        ctl.sides.set_main(Some(30));
        fake_pc(&ctl, Fake { running: vec![30], server: Some(30), ..Default::default() });
        let scope = Scope::of(&ctl.view());
        ctl.vrchat_data(scope.clone(), make(world)).unwrap();
        assert!(matches!(ctl.vrchat_data(scope, go(world)).unwrap(), Response::WorldError(WorldError::AgentBusy)));
        assert!(!calls.lock().unwrap().iter().any(|(_, u)| u.contains("/invite/")));
    }

}

/// Downloads the account's own avatar `id` into `folder` (kept by file and version: a build downloaded before is not
/// read again), then forgets the older downloads of that avatar. Gives the file and the Unity it was built with.
pub(crate) fn own_avatar_build(source: &orbiters_core::vrchat_source::Source, id: &str, folder: &std::path::Path, progress: &mut dyn FnMut(u64, Option<u64>) -> bool) -> anyhow::Result<(std::path::PathBuf, String)> {
    anyhow::ensure!(id.starts_with("avtr_") && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'), "{}", tr("That is not an avatar."));
    std::fs::create_dir_all(folder)?;
    let part = folder.join(format!("{id}.{}.part", uuid::Uuid::new_v4().simple()));
    let written = (|| {
        let mut out = std::io::BufWriter::new(std::fs::File::create(&part)?);
        let build = source.own_avatar_build(id, &mut out, progress)?;
        std::io::Write::flush(&mut out)?;
        drop(out);
        let file = orbiters_projects::photoshoot::builds::download_path(folder, id, &build.file, build.version);
        std::fs::rename(&part, &file)?;
        anyhow::Ok((file, build.unity_version))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    let (file, unity) = written?;
    let prefix = format!("{id}-");
    for old in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) && old.path() != file && name.ends_with(".vrca") {
            let _ = std::fs::remove_file(old.path());
        }
    }
    Ok((file, unity))
}
