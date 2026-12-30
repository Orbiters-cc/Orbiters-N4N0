//! Whose what VRChat says is (verify3-r21 B6), and the one way it gets into the shared state.
//!
//! Everything that comes from a VRChat account (who is signed in, their name and picture, their friends, their own
//! profile, a profile read with their session, a picture being replaced) was read for an Orbiters member, of an
//! environment, at the identity's epoch then ([`Stamp`]: controller/identity.rs's one counter, so a member who left and
//! came back is another time), and for a VRChat account ([`By`]). A producer takes its stamp in the step that gives it its
//! client ([`Controller::vrchat_session`], [`Controller::vrchat_ready`]) and hands it to [`Controller::publish_login`] or
//! [`Controller::publish_launcher`]: with the state held, the value is written only while that stamp is the current one,
//! and the state says whom it was verified for. A value whose member left meanwhile is dropped, never relabelled.
//!
//! The same is checked at every publish ([`enforce`]): what is not the current member's does not go out, whatever wrote
//! it. Nothing else in the controller writes these parts (a test reads the sources for it): what this computer alone says
//! (the game, its profiles, the engine) goes through [`Controller::publish_machine`], and what only takes away through
//! [`Controller::forget_login`] and [`Controller::forget_launcher`]. Groups, and whatever else is read with a VRChat
//! session, belong here too.

use super::identity::Identity;
use super::vrchat_login::{Grounds, Runtime, Status};
use super::Controller;
use crate::state::{AccountState, AccountStatus, Snapshot};
use orbiters_core::account::{Api, Server};
use orbiters_core::launcher::{EngineSetup, EngineTrouble, Game, GameProfile, JoinStep, Joining, LauncherState, Notice, Source, StartTrouble, VerifiedFor};
use orbiters_core::launcher_reading::Coming;
use orbiters_core::vrchat_api::ClientLock;
use std::sync::Arc;

/// Whose a VRChat account, its name and picture are to see: an Orbiters member of an environment, by the id Orbiters gives
/// them, as controller/identity.rs knows them ([`Owner::of`]). Nobody else owns anything here: a credential whose member is
/// not known (an older file, with no id) is unknown there and is nobody here (verify4-r21 P5).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Owner {
    /// A digest of the environment and the member's id: what the cache on disk is kept for. Ids are Orbiters' own (digits,
    /// as text): compared exactly, with no case or Unicode folding; a name, which can be reused, changed or missing, and a
    /// credential have no part in it.
    pub(super) member: String,
}

impl Owner {
    pub(super) fn of(identity: &Identity) -> Option<Self> {
        use sha2::{Digest, Sha256};
        let Identity::Member { development, user } = identity else { return None };
        let env = if *development { "development" } else { "production" };
        let digest = Sha256::digest(format!("{env}\nmember\n{user}").as_bytes()); // i18n: not shown
        Some(Self { member: digest.iter().take(16).map(|b| format!("{b:02x}")).collect() })
    }
}

/// The Orbiters member something was read for, and the identity's epoch then.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stamp {
    pub(super) epoch: u64,
    pub(super) owner: Owner,
}

impl Stamp {
    pub(super) fn same(&self, other: &Stamp) -> bool {
        self == other
    }

    pub(super) fn said(&self, user: Option<&str>) -> VerifiedFor {
        VerifiedFor { epoch: self.epoch, member: self.owner.member.clone(), user: user.map(str::to_string) }
    }
}

/// A VRChat account, as verified for an Orbiters member.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct By {
    pub(super) stamp: Stamp,
    pub(super) user: String,
}

/// A VRChat session the Orbiters member signed in now may use: its client, and whose it is, taken together.
pub(super) struct Session {
    pub(super) client: Arc<ClientLock>,
    pub(super) by: By,
}

fn same(a: Option<&Stamp>, b: Option<&Stamp>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.same(b))
}

/// Whose the account installed is, in its environment; none while who it is is unknown (its file could not be read or names
/// no member, the environment is being switched: controller/identity.rs).
fn installed(rt: &super::account::AccountRuntime) -> Option<(Server, Owner)> {
    let owner = rt.identity().as_ref().and_then(Owner::of)?;
    rt.read.map(|(server, _)| (server, owner))
}

/// What this computer alone says on Home's launcher: the game, its profiles and what runs it. Nobody's account.
pub(super) struct MachineParts {
    pub(super) game: Game,
    pub(super) play: bool,
    pub(super) profiles: Vec<GameProfile>,
    pub(super) unresolved: u32,
    pub(super) start_trouble: Option<StartTrouble>,
    pub(super) start_held: Option<orbiters_core::launcher::StartHeld>,
    pub(super) picture_lost: Option<String>,
    pub(super) desktop_game: Option<u32>,
    pub(super) camera: bool,
    pub(super) home_features: Option<orbiters_core::obelisk::HostFeatures>,
    pub(super) vr: orbiters_core::mac_vr::MacVr,
    pub(super) engine_trouble: Option<EngineTrouble>,
    pub(super) engine_setup: Option<EngineSetup>,
    pub(super) several_profiles: bool,
    pub(super) log_trouble: Option<orbiters_core::launcher::LogTrouble>,
    pub(super) last_start: Option<orbiters_core::launcher::LastStart>,
}

impl MachineParts {
    fn of(l: &LauncherState) -> Self {
        Self {
            game: l.game.clone(),
            play: l.possible.play,
            profiles: l.profiles.clone(),
            unresolved: l.unresolved,
            start_trouble: l.start_trouble.clone(),
            start_held: l.start_held.clone(),
            picture_lost: l.picture_lost.clone(),
            desktop_game: l.desktop_game,
            camera: l.camera,
            home_features: l.home_features,
            vr: l.vr.clone(),
            engine_trouble: l.engine_trouble.clone(),
            engine_setup: l.engine_setup.clone(),
            several_profiles: l.several_profiles,
            log_trouble: l.log_trouble.clone(),
            last_start: l.last_start.clone(),
        }
    }

    fn into(self, l: &mut LauncherState) {
        l.game = self.game;
        l.possible.play = self.play;
        l.profiles = self.profiles;
        l.unresolved = self.unresolved;
        l.start_trouble = self.start_trouble;
        l.start_held = self.start_held;
        l.picture_lost = self.picture_lost;
        l.desktop_game = self.desktop_game;
        l.camera = self.camera;
        l.home_features = self.home_features;
        l.vr = self.vr;
        l.engine_trouble = self.engine_trouble;
        l.engine_setup = self.engine_setup;
        l.several_profiles = self.several_profiles;
        l.log_trouble = self.log_trouble;
        l.last_start = self.last_start;
    }
}

/// What no list changes, from `l` into `to`: what this computer says, and the place on its way to a VRChat (an account's, with
/// an owner of its own: [`Controller::publish_joining`]).
fn carry(l: &LauncherState, to: &mut LauncherState) {
    MachineParts::of(l).into(to);
    to.joining = l.joining.clone();
    to.people = l.people.clone();
}

/// A launcher with nobody's list: what this computer says, and nothing of an account's list.
fn blank(l: &LauncherState) -> LauncherState {
    let mut out = LauncherState { loading: matches!(l.source, Source::SignedIn { .. }), ..LauncherState::default() };
    carry(l, &mut out);
    out.people.clear();
    out
}

/// The sign-in's state as the Orbiters account goes: nobody signed in to Orbiters (or its credential refused) and nothing of
/// VRChat shows as usable; the environment switching (its account not read yet), and the session shows as kept and
/// waiting, not signed out (r20).
fn follow_orbiters(st: &mut Status, grounds: Grounds) {
    match grounds {
        Grounds::Gone if st.allowed || st.user.is_some() || st.waiting || st.busy || st.qr.is_some() => {
            Runtime::unpaint_through(st);
            let known = st.user.take().or(st.known.take());
            *st = Status { revision: st.revision, known, upload: st.upload.take(), ..Status::default() };
        }
        Grounds::Switching if st.allowed || st.user.is_some() || st.qr.is_some() => {
            Runtime::unpaint_through(st);
            let known = st.user.take().or(st.known.take());
            *st = Status { revision: st.revision, waiting: true, restoring: true, known, picture: st.picture.take(), upload: st.upload.take(), ..Status::default() };
        }
        _ => {}
    }
}

/// Takes out of the status what is not `now`'s: the account, its name and picture, what was being done with it.
fn drop_foreign(st: &mut Status, rt: &mut Runtime, now: Option<&Stamp>) {
    // Tests put a status in place by hand now and then (nothing ever said whose it is).
    if rt.status_for.is_none() && cfg!(test) {
        return;
    }
    // What could not be removed of a session from this computer is said to whoever is at it.
    let local = st.recovery == super::vrchat_login::Recovery::RemoveSavedSession;
    let theirs = st.user.is_some() || st.known.is_some() || st.picture.is_some() || st.upload.is_some() || !st.methods.is_empty() || st.qr.is_some() || (st.error.is_some() && !local);
    if same(rt.status_for.as_ref(), now) || !(theirs || st.allowed) {
        return;
    }
    // A session there was goes on being connected, plainly (its file and its memory are kept for a next grant).
    let had = st.allowed || st.user.is_some() || st.waiting || st.restoring;
    if st.allowed || st.user.is_some() {
        rt.suspend();
    }
    let (error, recovery) = if local { (st.error.take(), st.recovery.clone()) } else { Default::default() };
    *st = Status { revision: st.revision, waiting: had, restoring: had, error, recovery, ..Status::default() };
}

/// The made-up state of `--publish-cost` (`controller/publish_cost.rs`), with an account's picture the size of the one VRChat gives.
pub(super) fn stand_in_picture(s: &mut Snapshot, picture: super::vrchat_login::Picture) {
    s.vrchat_login.picture = Some(picture);
}

/// At each publish, with the state held, before it goes out: what is not the current member's of VRChat does not
/// (`now`: the member this very state is for; none, when nobody's account is known).
pub(super) fn enforce(s: &mut Snapshot, rt: &mut Runtime, now: Option<&Stamp>) {
    let grounds = rt.follow_account(&s.account);
    follow_orbiters(&mut s.vrchat_login, grounds);
    drop_foreign(&mut s.vrchat_login, rt, now);
    // Sync 1130 S (S08): whether the session shown is shared is the session's own, at every publish (a grant recovered, a status
    // settled, a restore): never a flag a waiting state reset.
    let shared = s.vrchat_login.user.is_some() && rt.gate.shared();
    if s.vrchat_login.shared != shared {
        s.vrchat_login.shared = shared;
    }
    // The session's version as shown (a sign-out button carries it: round 3 S08); none shown, none (0).
    let session = if s.vrchat_login.own_user().is_some() { rt.gate.session_version() } else { 0 };
    if s.vrchat_login.session != session {
        s.vrchat_login.session = session;
    }
    if let Source::SignedIn { user_id, .. } = &s.launcher.source {
        let known = rt.list_for.is_some() || !cfg!(test);
        let login = &s.vrchat_login;
        // Signed in as that account, or on the way back to it (the session waits for Orbiters).
        let account = login.user.as_ref().map_or(login.waiting || login.restoring, |u| u.id == *user_id);
        if known && !(same(rt.list_for.as_ref(), now) && account) {
            let blank = blank(&s.launcher);
            *s.launcher = blank;
            rt.list_for = None;
        }
    }
    if let Some(coming) = s.friends_coming.as_ref() {
        // (As for the list: one a test puts there without saying whose stays.)
        let known = rt.coming_for.is_some() || !cfg!(test);
        let login = &s.vrchat_login;
        let account = login.user.as_ref().map_or(login.waiting || login.restoring, |u| u.id == coming.user_id);
        if known && !(same(rt.coming_for.as_ref(), now) && account) {
            end_coming(s, rt);
        }
    }
    if s.launcher.joining.is_some() {
        let login = &s.vrchat_login;
        // (One of no account's is this computer's.)
        let theirs = rt.joining_for.as_ref().is_none_or(|by| same(Some(&by.stamp), now) && login.user.as_ref().map_or(login.waiting || login.restoring, |u| u.id == by.user));
        if !theirs {
            s.launcher.joining = None;
            rt.joining_for = None;
        }
    }
}

/// The friends that were coming in are nobody's any more: they go, and what was read beside them (a profile opened from them,
/// the account's own), while no list of the account's holds it.
fn end_coming(s: &mut Snapshot, rt: &mut Runtime) {
    s.friends_coming.set(None);
    rt.coming_for = None;
    end_copys(s);
}

/// What was opened beside a list that is no signed-in account's goes.
fn end_copys(s: &mut Snapshot) {
    if !matches!(s.launcher.source, Source::SignedIn { .. }) && (s.launcher.profile.is_some() || s.launcher.mine.is_some() || !s.launcher.leaving.is_empty()) {
        let l = &mut *s.launcher;
        (l.profile, l.mine) = (None, None);
        l.leaving.clear();
    }
}

impl Controller {
    /// Whom what is read from VRChat now is for: the Orbiters member whose account is installed (at launch, the one its file
    /// names), while the one on show is of the environment chosen; none while no member is known (the account being read,
    /// one with no member id, signed out, refused).
    pub(super) fn vrchat_now(&self) -> Option<Stamp> {
        self.vrchat_stamp_of(&self.view().account)
    }

    /// [`Self::vrchat_now`] for the account state `shown` (about to be published: the snapshot may be held, nothing else of
    /// the account's or of VRChat's).
    pub(super) fn vrchat_stamp_of(&self, shown: &AccountStatus) -> Option<Stamp> {
        if matches!(shown.state, AccountState::Unknown | AccountState::SignedOut | AccountState::Expired { .. }) {
            return None;
        }
        if shown.development != (Server::current() == Server::Development) {
            return None;
        }
        let (read, owner, epoch) = {
            let rt = self.account_runtime.locked();
            // The epoch moves under this lock: it is the account's beside it.
            (rt.read.is_some() || rt.unknown, installed(&rt).map(|(_, owner)| owner), self.identity_epoch())
        };
        let mut login = self.vrchat_login.locked();
        if read {
            // The account thread read it (or could not): from here on only what is installed counts.
            login.at_launch = None;
        }
        owner.or_else(|| login.at_launch.clone()).map(|owner| Stamp { epoch, owner })
    }

    /// The Orbiters member's account VRChat may be asked for now: its API and credential, and whom that is for, taken together.
    pub(super) fn vrchat_ready(&self) -> Option<(Api, String, Stamp)> {
        let view = self.view();
        if view.account.development != (Server::current() == Server::Development) {
            return None;
        }
        if matches!(view.account.state, AccountState::Unknown | AccountState::SignedOut | AccountState::Expired { .. }) {
            return None;
        }
        let rt = self.account_runtime.locked();
        let (server, owner) = installed(&rt)?;
        let token = rt.account.as_ref()?.token.clone();
        Some((Api::new(server), token, Stamp { epoch: self.identity_epoch(), owner }))
    }

    /// Pictures of the page: what the state is about to say of VRChat is the member `member`'s (a digest), who is the one
    /// signed in to Orbiters here.
    pub(crate) fn stand_in_vrchat_member(&self, member: &str) {
        let stamp = Stamp { epoch: self.identity_epoch(), owner: Owner { member: member.to_string() } };
        let mut rt = self.vrchat_login.locked();
        rt.at_launch = Some(stamp.owner.clone());
        (rt.status_for, rt.list_for) = (Some(stamp.clone()), Some(stamp));
    }

    /// The VRChat session signed in and allowed for the Orbiters member now, and whose it is.
    pub(super) fn vrchat_session(&self) -> Option<Session> {
        let (client, stamp) = self.vrchat_granted()?;
        let user = client.locked().signed_in_user_id().map(str::to_owned)?;
        Some(Session { client, by: By { stamp, user } })
    }

    /// The sign-in's state, changed by what was read for `stamp`, only while that is whom it is for now. Whether it was
    /// written.
    pub(super) fn publish_login(&self, stamp: &Stamp, f: impl FnOnce(&mut Status, &mut Runtime)) -> bool {
        let mut written = false;
        self.update_if(|s| {
            let now = self.vrchat_stamp_of(&s.account);
            if !same(now.as_ref(), Some(stamp)) {
                return false;
            }
            let mut rt = self.vrchat_login.locked();
            let before = s.vrchat_login.clone();
            drop_foreign(&mut s.vrchat_login, &mut rt, now.as_ref());
            // `f` writes of this computer's own sign-in; who is signed in on the computer VRChat is used through comes back
            // after it (batch 1239).
            Runtime::unpaint_through(&mut s.vrchat_login);
            f(&mut s.vrchat_login, &mut rt);
            rt.paint_through(&mut s.vrchat_login);
            let st = &mut s.vrchat_login;
            rt.status_for = Some(stamp.clone());
            let user = st.user.as_ref().or(st.known.as_ref()).map(|u| u.id.clone());
            st.verified_for = user.is_some().then(|| stamp.said(user.as_deref()));
            written = true;
            let mut changed = *st != before;
            // With the way itself, never apart from it: what Home's list offers of it.
            if let Some(checking) = rt.hold_to_way(&s.launcher) {
                s.launcher.only_shows(checking);
                changed = true;
            }
            changed
        });
        written
    }

    /// The sign-in's state with something taken away, or said of nobody's account (busy, connecting): whatever it still
    /// shows of one is what it showed.
    pub(super) fn forget_login(&self, f: impl FnOnce(&mut Status)) {
        self.update_if(|s| {
            let before = s.vrchat_login.clone();
            let st = &mut s.vrchat_login;
            f(st);
            if st.user != before.user {
                st.user = None;
            }
            if st.known != before.known && st.known != before.user {
                st.known = None;
            }
            if st.picture != before.picture {
                st.picture = None;
            }
            if st.user.is_none() {
                st.through = None;
            }
            if st.user.is_none() && st.known.is_none() {
                st.verified_for = None;
            }
            *st != before
        });
    }

    /// Home's list, changed by what `by`'s session gave, only while that is the session of the member signed in now and
    /// the list is that account's (the one on show, or the one `f` puts there). Whether it was written. What this computer says stays as it is.
    pub(super) fn publish_launcher(&self, by: &By, f: impl FnOnce(&mut LauncherState)) -> bool {
        self.publish_launcher_of(by, None, f)
    }

    /// [`Self::publish_launcher`] for what was read with a client (`way`, and whether it goes through another computer): not
    /// written either once VRChat is used another way, be it as the same account ([`Runtime::is_way`]).
    pub(super) fn publish_launcher_of(&self, by: &By, way: Option<(&Arc<ClientLock>, bool)>, f: impl FnOnce(&mut LauncherState)) -> bool {
        let mut written = false;
        self.update_if(|s| {
            let now = self.vrchat_stamp_of(&s.account);
            let login = &s.vrchat_login;
            let account = match &login.user {
                Some(u) => u.id == by.user,
                // Connecting again: only onto the list that account already has on show.
                None => (login.waiting || login.restoring) && matches!(&s.launcher.source, Source::SignedIn { user_id, .. } if *user_id == by.user),
            };
            if !(same(now.as_ref(), Some(&by.stamp)) && account) {
                return false;
            }
            let mut rt = self.vrchat_login.locked();
            if way.is_some_and(|(client, through)| !rt.is_way(client, through)) {
                return false;
            }
            let mut state = (*s.launcher).clone();
            f(&mut state);
            carry(&s.launcher, &mut state);
            if let Some(checking) = rt.hold_to_way(&state) {
                state.only_shows(checking);
            }
            // Onto that account's list, or as it: what a session says is in no other.
            let mut ended = false;
            if matches!(&state.source, Source::SignedIn { user_id, .. } if *user_id == by.user) {
                rt.list_for = Some(by.stamp.clone());
                state.verified_for = Some(by.stamp.said(Some(&by.user)));
                // The whole list, in the same step as those who were in so far go.
                if state.kept.is_none() {
                    ended = s.friends_coming.set(None);
                    rt.coming_for = None;
                }
            } else if !(!matches!(state.source, Source::SignedIn { .. }) && same(rt.coming_for.as_ref(), Some(&by.stamp)) && s.friends_coming.as_ref().is_some_and(|c| c.user_id == by.user)) {
                // (No list of an account's yet, but that one's friends coming in: a profile opened from them, its own.)
                return false;
            }
            written = true;
            let changed = state != *s.launcher;
            if changed {
                *s.launcher = state;
                // Written a moment later (controller/vrchat_kept.rs).
                self.vrchat_kept.bell.ring();
        self.rests.wake("vrchat-kept");
            }
            changed || ended
        });
        if written {
            // The same read said which avatar the account wears (batch 1252).
            self.wears_said();
        }
        written
    }

    /// The friends of `by`'s account that are in so far, for the friends column alone: only while that is the session of the member
    /// signed in now and VRChat is used the way they were read, and never beside a list of the account's that is whole. Whether
    /// they were put on show.
    pub(super) fn publish_coming(&self, by: &By, way: (&Arc<ClientLock>, bool), mut coming: Coming) -> bool {
        let mut shown = false;
        self.update_if(|s| {
            let now = self.vrchat_stamp_of(&s.account);
            let theirs = s.vrchat_login.user.as_ref().is_some_and(|u| u.id == by.user) && coming.user_id == by.user;
            let whole = matches!(&s.launcher.source, Source::SignedIn { .. }) && s.launcher.kept.is_none();
            if !same(now.as_ref(), Some(&by.stamp)) || !theirs || whole {
                return false;
            }
            let mut rt = self.vrchat_login.locked();
            if !rt.is_way(way.0, way.1) {
                return false;
            }
            coming.name = s.vrchat_login.user.as_ref().map(|u| u.display_name.clone()).unwrap_or_default();
            coming.verified_for = Some(by.stamp.said(Some(&by.user)));
            rt.coming_for = Some(by.stamp.clone());
            shown = true;
            // The first of them, over another tool's copy: a window open on someone of the copy says what that tool wrote of them, and
            // is no window of this account's.
            if s.friends_coming.is_none() {
                end_copys(s);
            }
            s.friends_coming.set(Some(coming))
        });
        shown
    }

    /// No friends are coming in any more, and no whole list took their place.
    pub(super) fn forget_coming(&self) {
        self.update_if(|s| {
            let some = s.friends_coming.is_some();
            if some {
                end_coming(s, &mut self.vrchat_login.locked());
            }
            some
        });
    }

    /// The friends in so far of `by`'s account, changed (a word about one of them, a boop's cool-down), while they are on show.
    pub(super) fn change_coming(&self, by: &By, change: impl FnOnce(&mut Coming)) {
        self.update_if(|s| {
            if !s.friends_coming.as_ref().is_some_and(|c| c.user_id == by.user) || !same(self.vrchat_login.locked().coming_for.as_ref(), Some(&by.stamp)) {
                return false;
            }
            let Some(mut coming) = (*s.friends_coming).clone() else { return false };
            change(&mut coming);
            s.friends_coming.set(Some(coming))
        });
    }

    /// How many people are where the friends on show are, of what VRChat already said (nothing is asked). Counted from the
    /// list it is put on, with the state held: never another account's.
    pub(super) fn publish_people(&self) {
        use orbiters_core::launcher::Whereabouts;
        self.update_if(|s| {
            let people: std::collections::BTreeMap<String, u32> = s
                .launcher
                .friends
                .iter()
                .filter_map(|f| match &f.whereabouts {
                    Whereabouts::World(p) => Some((format!("{}:{}", p.world_id, p.instance_id), orbiters_core::vrchat_api::people_in(&p.world_id, &p.instance_id)?)),
                    _ => None,
                })
                .collect();
            let changed = s.launcher.people != people;
            if changed {
                s.launcher.people = people;
            }
            changed
        });
    }

    /// Home's list as it was last on show for this very member and account, while the session saved here is being restored
    /// as that account (REQUEST28): only onto nobody's list, and only while the sign-in says that account was verified for
    /// that member and is on its way back. VRChat's own read takes its place.
    pub(super) fn publish_kept_list(&self, stamp: &Stamp, user: &str, list: LauncherState) -> bool {
        self.update_if(|s| {
            let now = self.vrchat_stamp_of(&s.account);
            let login = &s.vrchat_login;
            let connecting = login.user.is_none() && (login.waiting || login.restoring);
            let theirs = login.known.as_ref().is_some_and(|u| u.id == user) && login.verified_for == Some(stamp.said(Some(user)));
            if !same(now.as_ref(), Some(stamp)) || !connecting || !theirs || matches!(s.launcher.source, Source::SignedIn { .. }) {
                return false;
            }
            if list.kept.is_none() || !matches!(&list.source, Source::SignedIn { user_id, .. } if user_id == user) {
                return false;
            }
            let mut state = list;
            carry(&s.launcher, &mut state);
            state.verified_for = Some(stamp.said(Some(user)));
            self.vrchat_login.locked().list_for = Some(stamp.clone());
            *s.launcher = state;
            true
        })
    }

    /// Home's list as VRCX's or VRCNext's copy on this computer gives it, changed: only while no VRChat account is signed in
    /// here (a list read with a session is never turned into it, nor it into one).
    pub(super) fn publish_local_list(&self, f: impl FnOnce(&mut LauncherState)) -> bool {
        self.update_if(|s| {
            if s.vrchat_login.user.is_some() {
                return false;
            }
            let mut state = (*s.launcher).clone();
            f(&mut state);
            carry(&s.launcher, &mut state);
            if matches!(state.source, Source::SignedIn { .. }) && state.source != s.launcher.source {
                return false;
            }
            if !matches!(state.source, Source::SignedIn { .. }) {
                state.verified_for = None;
                self.vrchat_login.locked().list_for = None;
            }
            let changed = state != *s.launcher;
            if changed {
                *s.launcher = state;
            }
            changed
        })
    }

    /// Invites another of the member's devices received for `account` (My devices, controller/devices.rs): added to Home's list
    /// only while the list on show is that very account's, signed in here; one already there is left as it is.
    /// `still`: asked inside this update, where the list changes (My devices: the actor that read them is still the current
    /// one of the Orbiters sign-in on show, VERIFY5 B1).
    pub(super) fn publish_invites_from_devices(&self, account: &str, invites: &[orbiters_core::launcher::Invite], still: &dyn Fn() -> bool) -> bool {
        self.update_if(|s| {
            if !still() || !matches!(&s.launcher.source, Source::SignedIn { user_id, .. } if user_id == account) {
                return false;
            }
            let fresh: Vec<_> = invites.iter().filter(|i| !s.launcher.invites.iter().any(|j| j.id == i.id)).cloned().collect();
            if fresh.is_empty() {
                return false;
            }
            let mut state = (*s.launcher).clone();
            state.invites.extend(fresh);
            state.invites.sort_by(|a, b| b.received_at.cmp(&a.received_at));
            *s.launcher = state;
            true
        })
    }

    /// Boops "Dismiss all" put away, back on the list it took them from (its Undo, batch 1203): only while that very list (`source`) is
    /// on show; one there already is left as it is.
    pub(super) fn publish_boops_back(&self, source: &Source, boops: &[orbiters_core::launcher::Boop]) -> bool {
        self.update_if(|s| {
            if s.launcher.source != *source {
                return false;
            }
            let fresh: Vec<_> = boops.iter().filter(|b| !s.launcher.boops.iter().any(|x| x.id == b.id)).cloned().collect();
            if fresh.is_empty() {
                return false;
            }
            let mut state = (*s.launcher).clone();
            state.boops.extend(fresh);
            state.boops.sort_by_key(|b| std::cmp::Reverse(b.received_at));
            *s.launcher = state;
            true
        })
    }

    /// Home's list sorted into its sections again, the same friends (the service accounts changed: batch 1205).
    pub(super) fn regroup_launcher(&self) {
        self.update_if(|s| {
            // A list never sorted into sections (none read yet) stays as it is.
            if s.launcher.groups.is_empty() {
                return false;
            }
            let favourites: Vec<(String, String)> =
                s.launcher.groups.iter().filter(|g| g.kind == orbiters_core::launcher::GroupKind::Favourite).map(|g| (g.id.clone(), g.name.clone())).collect();
            let mut state = (*s.launcher).clone();
            orbiters_core::launcher_feed::regroup(&mut state, &favourites);
            let changed = state != *s.launcher;
            if changed {
                *s.launcher = state;
            }
            changed
        });
    }

    /// Home's list with something taken away (a profile closed, an invite put away), or whether it is being read.
    pub(super) fn forget_launcher(&self, f: impl FnOnce(&mut LauncherState)) {
        self.update_if(|s| {
            let mut state = (*s.launcher).clone();
            f(&mut state);
            let before = &*s.launcher;
            // Taken away only: nothing of an account comes in this way.
            debug_assert!(state.friends.len() <= before.friends.len() && state.invites.len() <= before.invites.len() && state.boops.len() <= before.boops.len());
            debug_assert!(state.source == before.source && (state.profile.is_none() || state.profile == before.profile) && state.me == before.me && state.mine == before.mine);
            let changed = state != *s.launcher;
            if changed {
                *s.launcher = state;
            }
            changed
        });
    }

    /// Nobody's list: what this computer says stays. `only`: while the list on show is as it says.
    pub(super) fn blank_launcher(&self, only: impl FnOnce(&LauncherState) -> bool) -> bool {
        self.update_if(|s| {
            if !only(&s.launcher) {
                return false;
            }
            let blank = blank(&s.launcher);
            *s.launcher = blank;
            true
        })
    }

    /// The place on its way to a VRChat that was started without it, put on show for whom it is of (`by`: the member who asked
    /// for it, and the VRChat account): only while that account is signed in, for that member still. One of nobody's (a public
    /// place, pressed on no account's list): whoever is there. Whether it was.
    pub(super) fn publish_joining(&self, by: Option<&By>, joining: Joining) -> bool {
        let mut shown = false;
        self.update_if(|s| {
            let now = self.vrchat_stamp_of(&s.account);
            if by.is_some_and(|by| !same(now.as_ref(), Some(&by.stamp)) || s.vrchat_login.user.as_ref().is_none_or(|u| u.id != by.user)) {
                return false;
            }
            self.vrchat_login.locked().joining_for = by.cloned();
            shown = true;
            let joining = Some(joining);
            let changed = s.launcher.joining != joining;
            if changed {
                s.launcher.joining = joining;
            }
            changed
        });
        shown
    }

    /// The place on its way on show, if any, as it goes: its step, or (`None`) no longer on its way.
    pub(super) fn joining_goes(&self, step: Option<JoinStep>) {
        self.update_if(|s| {
            let next = step.and_then(|step| s.launcher.joining.clone().map(|j| Joining { step, ..j }));
            let changed = s.launcher.joining != next;
            if changed {
                s.launcher.joining = next;
            }
            changed
        });
    }

    /// What this computer says on Home's launcher; whether it changed.
    pub(super) fn publish_machine(&self, f: impl FnOnce(&mut MachineParts)) -> bool {
        self.update_if(|s| {
            let mut parts = MachineParts::of(&s.launcher);
            f(&mut parts);
            let mut state = (*s.launcher).clone();
            parts.into(&mut state);
            let changed = state != *s.launcher;
            if changed {
                *s.launcher = state;
            }
            changed
        })
    }

    /// An action's outcome, shown to the member who asked for it (`asked`: who it was then), or taken back (whoever is
    /// there by then).
    pub(super) fn publish_notice(&self, asked: Option<&Stamp>, f: impl FnOnce(Option<&Notice>) -> Option<Option<Notice>>) {
        self.update_if(|s| {
            let now = self.vrchat_stamp_of(&s.account);
            let still = match (asked, &now) {
                (None, None) => true,
                (a, b) => same(a, b.as_ref()),
            };
            match f(s.launcher.notice.as_ref()).filter(|next| still || next.is_none()) {
                Some(next) if next != s.launcher.notice => {
                    s.launcher.notice = next;
                    true
                }
                _ => false,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// verify2-r21 M2, verify4-r21 P5: who it belongs to: the member's id in its environment (exactly, spaces around it
    /// aside), as controller/identity.rs says it; a credential with no member id, and nobody, own nothing.
    #[test]
    fn verify2_the_owner_is_the_member_id_in_its_environment() {
        use orbiters_core::account::Account;
        let of = |server, token: &str, id: Option<&str>| {
            let account = Account { token: token.into(), user: id.map(str::to_string), username: Some("tester".into()), avatar_url: None, features: None };
            Owner::of(&Identity::of(server, Some(&account)))
        };
        let (prod, dev) = (Server::Production, Server::Development);
        let one = of(prod, "a", Some("1"));
        assert!(one.is_some());
        assert_eq!(one, of(prod, "b", Some(" 1 ")), "the same member, another credential");
        assert_ne!(one, of(prod, "a", Some("2")), "another member, whatever the credential");
        assert_ne!(one, of(dev, "a", Some("1")), "another environment");
        assert_eq!((of(prod, "a", None), of(prod, "a", Some("  "))), (None, None), "no id is no member");
        assert_eq!((Owner::of(&Identity::Anonymous), Owner::of(&Identity::Unknown { key: None })), (None, None));
        // The same member at another time of the identity: what was read before they left is not theirs now.
        let at = |epoch| Stamp { epoch, owner: one.clone().unwrap() };
        assert!(at(3).same(&at(3)) && !at(3).same(&at(5)));
    }

    /// Where a line writes VRChat's parts of the shared state.
    fn writes(line: &str) -> bool {
        let code = line.split("//").next().unwrap_or_default();
        ["launcher", "vrchat_login", "friends_coming"].iter().any(|part| {
            let mut rest = code;
            while let Some(i) = rest.find(&format!(".{part}")) {
                let before = &rest[..i];
                let after = &rest[i + part.len() + 1..];
                rest = after;
                // Another name that only starts so, or the runtimes' own locks.
                if after.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '(') || after.starts_with(".lock()") || ["self", "launch"].iter().any(|o| before.trim_end().ends_with(o)) {
                    continue;
                }
                // The path that follows: `.friends`, `.user`, `[0]`…
                let path: String = after.chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.')).collect();
                let tail = after[path.len()..].trim_start();
                let assigned = tail.starts_with('=') && !tail.starts_with("==") && !tail.starts_with("=>");
                let compound = ["+=", "-=", "|=", "&="].iter().any(|op| tail.starts_with(op));
                let borrowed = {
                    let name_start = before.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| i + 1);
                    let lead = before[..name_start].trim_end();
                    let place = lead.trim_end_matches('*');
                    place.trim_end().ends_with("&mut") || place != lead && assigned
                };
                let changing = ["push", "retain", "take", "insert", "clear", "get_or_insert_with", "get_or_insert_default", "as_mut", "iter_mut", "sort_by_key", "sort", "replace", "extend", "truncate", "remove", "drain", "pop", "dedup"]
                    .iter()
                    .any(|m| path.ends_with(&format!(".{m}")) && tail.starts_with('('));
                if assigned || compound || borrowed || changing {
                    return true;
                }
            }
            false
        })
    }

    /// Nothing but this file writes what VRChat says into the shared state (verify3-r21 B6): the controller's sources,
    /// read for a writer elsewhere.
    #[test]
    fn nothing_else_writes_vrchats_parts_of_the_state() {
        // The reading of the lines itself.
        for wrong in [
            "s.launcher.friends = vec![];",
            "*s.launcher = state;",
            "s.vrchat_login.user = Some(u);",
            "let st = &mut s.vrchat_login;",
            "s.launcher.invites.retain(|i| i.id != id);",
            "s.launcher.profile.take().is_some()",
            "cooldowns.mark(&mut s.launcher.friends, now());",
            "let mine = s.launcher.mine.get_or_insert_with(MyProfile::default);",
            "if let Some(me) = s.launcher.me.as_mut() {",
            "s.vrchat_login.revision += 1;",
            "std::mem::replace(&mut s.launcher.loading, true)",
            "let list = &mut *s.launcher;",
            "Arc::make_mut(&mut view.vrchat_login).user = None;",
            "s.launcher.friends.iter_mut().for_each(|f| f.name.clear());",
            "*st = Status::default(); s.vrchat_login = st;",
            "*s.friends_coming = Some(coming);",
        ] {
            assert!(writes(wrong), "a writer not seen: {wrong}");
        }
        for fine in [
            "let found = self.view().launcher.invites.iter().find(|i| i.id == invite).cloned();",
            "if s.launcher.source == state.source {",
            "match &self.view().launcher.source {",
            "let mut rt = self.launcher.lock().unwrap();",
            "self.vrchat_login.lock().unwrap().at_launch = None;",
            "user: s.vrchat_login.user.as_ref().map(|u| u.id.clone()),",
            "let same = s.launcher.notice.as_ref() == Some(notice);",
            "ctl.launcher_notice(Notice::Error(why))",
            "Source::SignedIn { .. } => s.launcher.friends.len() >= 2,",
            "// s.launcher.friends = vec![]; (said in a comment)",
            "launch.launcher = pid;",
        ] {
            assert!(!writes(fine), "not a writer: {fine}");
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        let files: Vec<(String, String)> = orbiters_core::source::named(&root).into_iter().filter(|(name, _)| matches!(name.as_str(), "controller.rs" | "service.rs") || name.starts_with("controller/")).collect();
        assert!(files.len() > 40, "the controller's sources: {}", files.len());
        // (What tests do by hand is theirs: only what the app compiles is read.)
        for (name, text) in files.iter().filter(|(name, _)| name != "controller/vrchat_scope.rs") {
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                // A chain over several lines is read as one.
                let chain: String = std::iter::once(*line).chain(lines[i + 1..].iter().map(|l| l.trim()).take_while(|l| l.starts_with('.'))).collect();
                if writes(&chain) {
                    found.push(format!("{name}:{}: {}", i + 1, line.trim()));
                }
            }
        }
        assert!(found.is_empty(), "written outside controller/vrchat_scope.rs (publish_login, publish_launcher…):\n{}", found.join("\n"));
    }
}
