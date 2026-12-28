//! VRChat through another of the member's computers (batch 1239): with nobody signed in here, everything VRChat is asked goes to
//! one that is, over the sealed direct link (`orbiters_core::vrchat_api::through`: the list of what may, and both ends' words).
//!
//! 1. **Asking** ([`Share::look_through`]): which computer, from what each says of itself (`vrcstate`): of this member, signed in
//!    to the account last used here (or the only one there is), reachable directly; the one holding the account's events first.
//!    A hand-over of the sign-in itself is tried before; after "Sign out here only" nothing happens until the person says so.
//!    What is held ([`Held`]) lives beside the sign-in's own client in its runtime, never in its place: `vrchat_login.through`
//!    says so, and whatever needs a session of this computer's own goes by `own_user`.
//! 2. **Answering** ([`Share::through_request`]): the desk, asked for the member's own devices only, and again as each answer
//!    leaves; what is taken back or removed gets nothing.
//!    After a restart it goes on where it was, from what is kept sealed ([`Share::take_up`]), before that computer is reached.
//! 3. **Events**: the events' holder sends them to such a computer too ([`Share::subscribe`]); it is asked by who it is and may
//!    be served, as it has no sign-in to prove.

use super::*;
use crate::controller::vrchat_login::{Acts, Picture, Through, ThroughOffer};
use crate::controller::vrchat_scope::Stamp;
use orbiters_core::vrchat_api::through::carry::{frame, Carried, Carrier, Photo, Said, Why};
use orbiters_core::vrchat_api::through::desk::{refused, Names, Room, Since, What};
use orbiters_core::vrchat_api::through::Outcome as Done;
use orbiters_core::vrchat_api::{Client, ClientLock, Error, Gate, User};
use crate::device_link::{hex, unhex};
use crate::devices::ThroughDeed;
use orbiters_link::{FetchReason, LinkError, Size};

/// A hand-over under way is waited for this long before VRChat is used through the other computer meanwhile.
const HAND_OVER_FIRST: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
/// Something that did not work is looked at again after this.
const AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
/// The page says that there is no direct way to a computer once there has been none this long: at a start one takes a moment.
const NO_WAY: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 12 });
/// Tries in a row at that pace; then once in [`SELDOM`], and whenever the way to a computer changes.
const TRIES: u32 = 6;
/// Each try asks VRChat, there: one that keeps failing is no stream of them.
const SELDOM: Duration = Duration::from_secs(60);
/// What was granted at first; the sign-in's own turns extend it with its grant.
const GRANTED: Duration = Duration::from_secs(5 * 60);
/// A picture sent with an action comes within this, or the action is not done (whoever asked hears within 20 s, or asks what
/// became of it).
const PHOTO_IN: Duration = Duration::from_secs(15);
/// What another computer is given goes by a list of devices read from Orbiters at most this long ago, as a hand-over does.
const DESK_FRESH: Duration = if cfg!(test) { Duration::from_secs(20) } else { ROSTER_FRESH };
/// The size VRChat is asked for a face in.
const FACE: u32 = 256;

/// VRChat through another computer: its client, and who is signed in there.
pub(in crate::controller) struct Held {
    pub(in crate::controller) shown: Through,
    pub(in crate::controller) user: User,
    pub(in crate::controller) picture: Option<Picture>,
    pub(in crate::controller) client: Arc<ClientLock>,
    pub(in crate::controller) gate: Arc<Gate>,
}

/// What the share knows of its own looks.
#[derive(Default)]
pub(super) struct Looks {
    /// What the others say of themselves was read once: before that nothing is concluded from it.
    pub(super) ready: bool,
    running: bool,
    again: bool,
    /// Another look is on its way ([`Share::later`]).
    due: bool,
    misses: u32,
    /// Not tried before this.
    rests: Option<Instant>,
    pub(super) holder: Option<DeviceId>,
    /// What is kept of the last run cannot be read: not tried at every look.
    unread: bool,
    /// Since when a hand-over is asked for.
    asking: Option<Instant>,
    /// The holder's last yes to this device's subscription, and the launcher's stand-in it was told to.
    yes: Option<(Instant, usize)>,
    direct: BTreeSet<DeviceId>,
    /// Computers that said they answer no more, when, and with what they said of themselves then: not tried again for
    /// [`SELDOM`], or until that changes.
    over: BTreeMap<DeviceId, (Instant, Option<OfItself>)>,
    /// Computers whose N4N0 did not know this when last asked, until they are reached again or say otherwise.
    older: BTreeSet<DeviceId>,
    /// Since when there is no direct way to the one that is signed in.
    no_way: Option<Instant>,
}

impl Looks {
    /// `devices` say themselves that they answer for others.
    pub(super) fn are_newer(&mut self, devices: &[DeviceId]) {
        self.older.retain(|d| !devices.contains(d));
    }
}

/// Why VRChat is used through no other computer, while nobody is signed in here ([`Share::not_through`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::controller) enum WhyNot {
    Off,
    /// The link, or the sign-in, is being made again here.
    NotReady,
    NotAllowed,
    NobodyThere,
    OtherAccount,
    NoWay,
    Older,
    Press,
    SignInFirst,
    HandOverFirst,
    NoAnswer,
}

impl WhyNot {
    /// For the log.
    fn word(self) -> &'static str {
        match self {
            Self::Off => "My devices is off here", // i18n: not shown (the log)
            Self::NotReady => "My devices or the sign-in is just being made again here", // i18n: not shown (the log)
            Self::NotAllowed => "Orbiters has not said that VRChat may be used here", // i18n: not shown (the log)
            Self::NobodyThere => "no other computer says it is signed in", // i18n: not shown (the log)
            Self::OtherAccount => "more than one account there, or not the one last used here", // i18n: not shown (the log)
            Self::NoWay => "no direct way to the one that is signed in", // i18n: not shown (the log)
            Self::Older => "its N4N0 is too old for this", // i18n: not shown (the log)
            Self::Press => "signed out here on purpose, it waits for a press", // i18n: not shown (the log)
            Self::SignInFirst => "a sign-in here goes first", // i18n: not shown (the log)
            Self::HandOverFirst => "a hand-over of the sign-in goes first", // i18n: not shown (the log)
            Self::NoAnswer => "it did not answer as the account's computer, tried again", // i18n: not shown (the log)
        }
    }
}

/// What a computer says of its sign-in ([`Share::others`]).
type OfItself = (bool, Option<String>, u64);

/// The way to `device`: whichever link runs at the time.
struct Over {
    ctl: Weak<Controller>,
    device: DeviceId,
    /// What is lent now, with where: another link may run by the time it is done with.
    lent: Mutex<Vec<(String, Arc<crate::device_link::Lent>)>>,
}

impl Carrier for Over {
    fn carry(&self, message: &[u8], within: Duration, still: &dyn Fn() -> bool) -> Carried {
        let Some(share) = self.ctl.upgrade().and_then(|c| c.devices_share()) else { return Carried::NotSent };
        if share.on().is_none() || !share.roster.locked().contains_key(&self.device) || share.removed.locked().contains(&self.device) {
            return Carried::NotSent;
        }
        share.carry(&self.device, message, within, still)
    }

    fn who(&self) -> Option<String> {
        Some(self.ctl.upgrade()?.devices_share()?.me.to_string())
    }

    fn lend(&self, png: &[u8]) -> Option<Photo> {
        let lent = self.ctl.upgrade()?.devices_share()?.lent.locked().clone()?;
        let hash = hex(&lent.lend(png)?);
        self.lent.locked().push((hash.clone(), lent));
        Some(Photo { hash, size: png.len() as u64 })
    }

    fn done_with(&self, photo: &Photo) {
        let mut lent = self.lent.locked();
        let Some(at) = lent.iter().position(|(hash, _)| *hash == photo.hash) else { return };
        let (hash, from) = lent.swap_remove(at);
        if let Some(hash) = unhex(&hash) {
            from.done_with(&hash);
        }
    }

    fn over(&self, why: &Why) {
        if let Some(share) = self.ctl.upgrade().and_then(|c| c.devices_share()) {
            share.said_over(self.device, why);
        }
    }
}

/// The desk's side of one question: who asks, and what this computer has for them.
struct AtDesk {
    share: Weak<Share>,
    device: DeviceId,
    /// What is told of an action still under way when the share ended goes to the same person's list, and to nobody else.
    ctl: Weak<Controller>,
    epoch: u64,
    name: String,
    deeds: Arc<Mutex<super::deeds::Deeds>>,
}

impl Room for AtDesk {
    fn refuses(&self) -> Option<Why> {
        match self.share.upgrade() {
            Some(share) => share.refuses(&self.device, DESK_FRESH),
            None => Some(Why::Unavailable),
        }
    }

    fn permission(&self) -> u64 {
        self.share.upgrade().map_or(0, |s| s.permission(&self.device))
    }

    fn signed_out(&self, me: &str) -> bool {
        self.share.upgrade().and_then(|s| s.ctl()).is_some_and(|ctl| signed_out(&ctl, Some(me)))
    }

    fn fetch(&self, photo: &Photo) -> Option<Vec<u8>> {
        self.share.upgrade()?.fetch_photo(&self.device, photo)
    }

    fn held_picture(&self, me: &str, url: &str) -> Option<Vec<u8>> {
        // Kept by the picture, not by its size: one kept as a face is no answer to who asks for it large.
        url.rsplit_once('/').and_then(|(_, size)| size.parse::<u32>().ok()).filter(|size| *size <= FACE)?;
        let ctl = self.share.upgrade()?.ctl()?;
        let account = crate::controller::vrchat_data::Scope::of(&ctl.view()).account().filter(|a| a.user() == me)?;
        use orbiters_core::vrchat_store::{root, Pictures};
        Pictures::of(&root(), &account, 0).only_read().original_copy(url)
    }

    fn home(&self, me: &str) -> Option<Vec<u8>> {
        self.share.upgrade()?.ctl()?.launcher_home(me)
    }

    fn did(&self, line: &str, what: What, names: &Names, outcome: &Done) -> Result<(), Why> {
        let ctl = self.ctl.upgrade();
        let wakes = || self.share.upgrade().into_iter().for_each(|share| (share.wake)());
        let friend = |user: &str| ctl.as_ref()?.view().launcher.friends.iter().find(|f| f.id == user).map(|f| f.name.clone());
        let deed = ThroughDeed { line: format!("{} {line}", self.device), device: self.name.clone(), code: code_of(&self.device), id: self.device.to_string(), sure: matches!(outcome, Done::Done { .. }), under_way: *outcome == Done::Running, ..super::deeds::line(what, names, friend) }; // i18n: not shown (a key)
        if *outcome == Done::Running || refused(outcome) {
            let written = self.deeds.locked().told(deed, outcome);
            wakes();
            return written;
        }
        orbiters_core::log_info!("VRChat: something {what} for another of your devices: {how}", what = Word(if deed.kind.of_a_group() { "in a group" } else { "of the account" }), how = Word(if deed.sure { "done" } else { "its outcome not known" })); // i18n: not shown (the log)
        let written = self.deeds.locked().told(deed.clone(), outcome);
        // Others feel what is done in a group: said at once, and where the person is not in front of N4N0 too.
        if let (true, Some(ctl)) = (deed.kind.of_a_group(), &ctl) {
            let text = fill(&tr("Your computer {device} did this in a VRChat group: {what}"), &[("device", &deed.by()), ("what", &deed.what())]);
            if ctl.devices_says(self.epoch, NoticeKind::Info, text) {
                // The other computer waits for its answer, and the system may take seconds.
                let (ctl, epoch) = (ctl.clone(), self.epoch);
                orbiters_core::threads::start("vrchat-deed-told", move || {
                    ctl.devices_tells_system(epoch, "VRChat", tr("VRChat through this computer"), tr("Another of your devices did something in a VRChat group. See what in N4N0, Settings, My devices."));
                });
            }
        }
        wakes();
        written
    }
}

/// What a computer's answer says of whether it acts; one that did not come says nothing.
fn acts_of(said: Result<bool, Error>) -> Acts {
    match said {
        Ok(true) => Acts::Does,
        Ok(false) => Acts::Reads,
        Err(_) => Acts::Unknown,
    }
}

/// Nobody is signed in here (as `me`), for certain: not a sign-in under way, on its way back, or waiting for Orbiters.
fn signed_out(ctl: &Controller, me: Option<&str>) -> bool {
    let login = ctl.view().vrchat_login.clone();
    login.allowed && !login.busy && !login.restoring && !login.waiting && login.own_user().is_none_or(|u| me.is_some_and(|me| u.id != me))
}

impl Share {
    /// Why `device` may not use this computer's VRChat now; none when it may. What giving it the sign-in itself requires is
    /// required here too: one of the member's by a list read from Orbiters at most `fresh` ago, nothing in doubt.
    ///
    /// [`Why::Off`] is for good, and ends its use over there: it was removed, or what is shared with it was taken back. What
    /// may be over in a moment is [`Why::Unavailable`].
    fn refuses(&self, device: &DeviceId, fresh: Duration) -> Option<Why> {
        if !self.listed.load(Ordering::SeqCst) {
            return Some(Why::Unavailable);
        }
        if self.removed.locked().contains(device) || !self.roster.locked().contains_key(device) || !self.machine.locked().lets(&device.to_string()) {
            return Some(Why::Off);
        }
        let sure = self.on().is_some()
            && !self.retired.load(Ordering::SeqCst)
            && !self.fenced.load(Ordering::SeqCst)
            && self.capable.load(Ordering::SeqCst)
            && self.relays_off.load(Ordering::SeqCst)
            && !self.conflict(device)
            && self.verified.locked().is_some_and(|t| t.elapsed() < fresh);
        (!sure).then_some(Why::Unavailable)
    }

    /// What a device that is not on the roster is told ([`Self::refuses`]).
    fn stranger(&self) -> Why {
        if self.listed.load(Ordering::SeqCst) { Why::Off } else { Why::Unavailable }
    }

    /// Tests: as in the moment after a start, the link running and the list of devices not read yet.
    #[cfg(test)]
    pub(in crate::controller) fn just_started_for_tests(&self) {
        self.listed.store(false, Ordering::SeqCst);
        self.roster.locked().clear();
    }

    /// [`Self::refuses`] for what goes on by itself (the events): the list read within a subscription's life.
    pub(super) fn serves(&self, device: &DeviceId) -> bool {
        self.refuses(device, FOLLOW_LIFE).is_none()
    }

    /// The list of devices read again before it is too old for whoever is served now, without waiting for it.
    pub(super) fn keep_fresh(&self, fresh: Duration) {
        if self.verified.locked().is_none_or(|t| t.elapsed() >= fresh / 2) {
            (self.wake)();
        }
    }

    /// `device`, which VRChat may be used through, says it answers no more: over at once, whatever its record still says.
    fn said_over(self: &Arc<Self>, device: DeviceId, why: &Why) {
        let of_itself = self.others.locked().get(&device).cloned();
        self.looks.locked().over.insert(device, (Instant::now(), of_itself));
        orbiters_core::log_info!("VRChat: another of your devices says it is not used through it any more ({why})", why = Word(if *why == Why::Off { "not shared" } else { "signed out" })); // i18n: not shown (the log)
        self.look_through();
    }

    /// `from` says what it lets this one use has changed: what it said before is forgotten.
    pub(super) fn looks_again_at(&self, from: &orbiters_link::DeviceId) {
        if let Some(device) = self.known(from) {
            self.looks.locked().over.remove(&device);
        }
    }

    /// Whether `device` uses this computer's VRChat now: it asked for something, or renewed its events, within their life.
    pub(in crate::controller) fn uses_this(&self, device: &DeviceId) -> bool {
        self.serves(device) && self.used_by.locked().get(device).is_some_and(|at| at.elapsed() < FOLLOW_LIFE)
    }

    /// How often the person changed what `device` may do here ([`Room::permission`]).
    pub(in crate::controller) fn permission(&self, device: &DeviceId) -> u64 {
        let permits = self.permits.locked();
        [device.to_string().as_str(), ""].iter().filter_map(|d| permits.get(*d)).sum()
    }

    /// A picture `from` lends for an action it asked for: read once, in a folder of its own that goes with it.
    fn fetch_photo(&self, from: &DeviceId, photo: &Photo) -> Option<Vec<u8>> {
        let (to, hash) = (link_id(from)?, unhex(&photo.hash)?);
        let place = self.lent.locked().as_ref()?.place();
        let link = self.link.locked().upgrade()?;
        let (size, dir) = (Size::Exactly(photo.size), place.0.clone());
        let fetched = link.try_block_on(|l| async move { tokio::time::timeout(PHOTO_IN, l.fetch_blob_into(&dir, to, hash, FetchReason::Asked, size)).await });
        let bytes = match fetched {
            Ok(Ok(Ok(file))) => std::fs::read(&file).ok(),
            _ => None,
        };
        if bytes.is_none() {
            orbiters_core::log_info!("VRChat: a picture another of your devices sends did not come: nothing was sent"); // i18n: not shown (the log)
        }
        bytes
    }

    /// Said on My devices from the first time on.
    pub(super) fn used_now(&self, device: DeviceId) {
        if self.used_by.locked().insert(device, Instant::now()).is_none_or(|at| at.elapsed() >= FOLLOW_LIFE) {
            (self.wake)();
        }
    }

    /// One question of another computer, answered on a thread of its own: the link's few are never held by VRChat.
    pub(super) async fn through_request(self: Arc<Self>, from: orbiters_link::DeviceId, body: Vec<u8>) -> Vec<u8> {
        let busy = || frame(&Said::Not { why: Why::Busy }, &[]);
        let Some(device) = self.known(&from) else { return frame(&Said::Not { why: self.stranger() }, &[]) };
        let Some(seat) = self.desk.seat(&device.to_string()) else { return busy() };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let started = orbiters_core::threads::start("vrchat-desk", move || {
            let _seat = seat;
            let reply = self.through_answer(&from, &body);
            let _ = tx.send(reply);
        });
        if !started {
            return busy();
        }
        // It panicked, and how far it had come is not known: asked about, not called undone.
        rx.await.unwrap_or_else(|_| frame(&Said::Became { outcome: Done::Running }, &[]))
    }

    fn through_answer(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> Vec<u8> {
        let off = |why: Why| frame(&Said::Not { why }, &[]);
        let Some(device) = self.known(from) else { return off(self.stranger()) };
        let Some(ctl) = self.on() else { return off(Why::Unavailable) };
        // Before anything is waited for: an action goes for this sign-in and this permission alone.
        let since = Since { session: ctl.vrchat_session_version(), permission: self.permission(&device) };
        let room: Arc<dyn Room> = Arc::new(AtDesk { share: self.weak_self.locked().clone(), device, ctl: self.ctl.clone(), epoch: self.epoch, name: clean_name(&self.name_of(&device)), deeds: self.deeds.clone() });
        // The list of devices read again where it is too old to go by; before that it is asked for ahead of time.
        self.keep_fresh(DESK_FRESH);
        if room.refuses() == Some(Why::Unavailable) {
            if let Some(since) = Instant::now().checked_sub(DESK_FRESH) {
                self.verified_since(since);
            }
        }
        if let Some(why) = room.refuses() {
            return off(why);
        }
        self.used_now(device);
        // One that itself goes through another computer serves nobody (the desk looks at that too).
        let Some((client, _)) = ctl.vrchat_granted() else { return off(if signed_out(&ctl, None) { Why::SignedOut } else { Why::Unavailable }) };
        self.desk.answer(&device.to_string(), body, since, &client, &room)
    }

    #[cfg(test)]
    pub(in crate::controller) fn desk_for_tests(&self, from: &DeviceId, body: &[u8]) -> Said {
        let reply = self.through_answer(&link_id(from).unwrap(), body);
        orbiters_core::vrchat_api::through::carry::unframe(&reply).unwrap().0
    }

    /// Tests: the list of devices was read from Orbiters this long ago.
    #[cfg(test)]
    pub(in crate::controller) fn read_ago_for_tests(&self, ago: Duration) {
        *self.verified.locked() = Instant::now().checked_sub(ago);
    }

    /// One message to `peer`, and whether it can have arrived.
    fn carry(&self, peer: &DeviceId, message: &[u8], within: Duration, still: &dyn Fn() -> bool) -> Carried {
        let Some(to) = link_id(peer) else { return Carried::NotSent };
        let Some(link) = self.link.locked().upgrade() else { return Carried::NotSent };
        // Without a way there now it would wait for a new one: whoever asks hears at once, and the way back is noticed.
        if !self.direct(peer) {
            return Carried::NotSent;
        }
        let reply = link.try_block_on(|l| async move { tokio::time::timeout(within, l.call_while(to, wire::VRCHAT_THROUGH, message, still)).await });
        drop(link);
        match reply {
            Ok(Ok(Ok(Reply::Ok(bytes)))) => Carried::Answer(bytes.to_vec()),
            Ok(Ok(Ok(Reply::Ignored | Reply::Version(_)))) => Carried::Older,
            // Turned away before anybody read it.
            Ok(Ok(Ok(Reply::Busy | Reply::NotApproved))) => Carried::NotSent,
            Ok(Ok(Err(LinkError::NotApproved | LinkError::Unreachable | LinkError::OutboundOnly | LinkError::BothOutboundOnly | LinkError::NotDirect | LinkError::CalledOff | LinkError::TooLarge | LinkError::Start(_)))) => Carried::NotSent,
            _ => Carried::Lost,
        }
    }

    /// Looks at everything of this again, on a thread of its own; one at a time, and once more when asked meanwhile.
    pub(in crate::controller) fn look_through(self: &Arc<Self>) {
        {
            let mut looks = self.looks.locked();
            if !looks.ready {
                return;
            }
            if std::mem::replace(&mut looks.running, true) {
                looks.again = true;
                return;
            }
        }
        struct Ends(Arc<Share>);
        impl Drop for Ends {
            fn drop(&mut self) {
                self.0.looks.locked().running = false;
            }
        }
        let ends = Ends(self.clone());
        orbiters_core::threads::start("vrchat-through-look", move || loop {
            ends.0.through_look();
            // Asked again meanwhile, or done: said in one step, so that no question falls between.
            let mut looks = ends.0.looks.locked();
            if !std::mem::take(&mut looks.again) {
                looks.running = false;
                return;
            }
        });
    }

    /// A look a little later; one is enough.
    fn later(self: &Arc<Self>, after: Duration) {
        if std::mem::replace(&mut self.looks.locked().due, true) {
            return;
        }
        let share = Arc::downgrade(self);
        let started = orbiters_core::threads::start("vrchat-through-again", move || {
            std::thread::sleep(after);
            if let Some(share) = share.upgrade() {
                share.looks.locked().due = false;
                share.look_through();
            }
        });
        if !started {
            self.looks.locked().due = false;
        }
    }

    /// Something did not work: again soon a few times, then with the actor's turns.
    fn missed_one(self: &Arc<Self>) {
        let misses = {
            let mut looks = self.looks.locked();
            looks.misses += 1;
            looks.rests = Some(Instant::now() + if looks.misses <= TRIES { AGAIN } else { SELDOM });
            looks.misses
        };
        if misses <= TRIES {
            self.later(AGAIN);
        }
    }

    /// The way to a computer opened or closed: looked at within the moment, not at the next turn. Called on the link's thread.
    pub(super) fn paths_moved(self: &Arc<Self>, now: &LinkStatus) {
        let direct: BTreeSet<DeviceId> = now.peers.iter().filter(|(_, p)| matches!(p, PeerPath::Direct { .. })).map(|(d, _)| sync_id(d)).collect();
        {
            let mut looks = self.looks.locked();
            if looks.direct == direct {
                return;
            }
            looks.direct = direct;
            looks.misses = 0;
            looks.rests = None;
        }
        self.look_through();
    }

    /// The hand-over's question is on its way, or came to its end.
    pub(super) fn asking_now(self: &Arc<Self>, asking: bool) {
        self.looks.locked().asking = asking.then(Instant::now);
        if !asking {
            self.look_through();
        }
    }

    /// The other computers signed in to VRChat by their own word, with the account each says: this member's, not being removed
    /// here, told apart from every other.
    fn signed_in_there(&self) -> Vec<(DeviceId, String)> {
        let others = self.others.locked().clone();
        let known: BTreeSet<DeviceId> = self.roster.locked().keys().copied().collect();
        let removed = self.removed.locked().clone();
        let over: BTreeSet<DeviceId> = {
            let mut looks = self.looks.locked();
            looks.over.retain(|d, (at, said)| at.elapsed() < SELDOM && others.get(d) == said.as_ref());
            looks.over.keys().copied().collect()
        };
        others.into_iter().filter(|(d, (on, _, _))| *on && known.contains(d) && !removed.contains(d) && !over.contains(d)).filter_map(|(d, (_, user, _))| Some((d, user?))).filter(|(d, _)| !self.conflict(d)).collect()
    }

    fn through_look(self: &Arc<Self>) {
        let Some(ctl) = self.ctl() else { return };
        #[cfg(test)]
        if !ctl.devices.locked().through {
            return;
        }
        let login = ctl.view().vrchat_login.clone();
        let signed_in_here = ctl.vrchat_signed_in_now().is_some() || login.own_user().is_some();
        if self.on().is_none() {
            // Another actor's by now: what is held is looked at by its share. Switched off: over.
            let off = !switched(&ctl);
            if off {
                ctl.vrchat_through_ends();
            }
            return if signed_in_here { self.no_why(&ctl) } else { self.not_through(&ctl, if off { WhyNot::Off } else { WhyNot::NotReady }) };
        }
        if signed_in_here {
            self.looks.locked().misses = 0;
            ctl.kept_through_forget();
            return self.no_why(&ctl);
        }
        let Some(stamp) = ctl.vrchat_now().filter(|_| login.allowed) else { return self.not_through(&ctl, WhyNot::NotAllowed) };
        let holder = self.looks.locked().holder;
        let mut there = self.signed_in_there();
        there.sort_by_key(|(d, _)| (Some(*d) != holder, *d));
        let held = ctl.vrchat_through_held().or_else(|| self.take_up(&ctl, &stamp, &login).then(|| ctl.vrchat_through_held()).flatten());
        if let Some((device, user, live)) = &held {
            let id = device.parse::<DeviceId>().ok();
            let same: Vec<DeviceId> = there.iter().filter(|(_, u)| u == user).map(|(d, _)| *d).collect();
            let direct = id.is_some_and(|d| same.contains(&d) && self.direct(&d));
            // It is gone, or cannot be reached while another one can: that one, as the same account.
            let next = same.iter().copied().find(|d| Some(*d) != id && self.direct(d));
            match (direct, next) {
                (true, _) => {
                    self.no_why(&ctl);
                    if !live {
                        self.asks_whether_it_acts(&ctl, device);
                        ctl.vrchat_through_says(device, true);
                        ctl.rests.wake("launcher");
                        self.portrait(&ctl, device);
                    } else if ctl.vrchat_through_acts() == Some(Acts::Unknown) && self.looks.locked().rests.is_none_or(|until| Instant::now() >= until) {
                        self.asks_whether_it_acts(&ctl, device);
                    }
                    self.borrow_events(&ctl, user, id);
                }
                (false, Some(next)) => self.go_through(&ctl, &stamp, next, user),
                // Signed out there, or no device of the member's any more: nothing of it stays.
                (false, None) if id.is_none_or(|d| !same.contains(&d)) => {
                    orbiters_core::log_info!("VRChat: no longer used through another of your devices: it is signed out there, or was removed"); // i18n: not shown (the log)
                    ctl.vrchat_through_ends();
                    self.set_role(&ctl, Role::Alone);
                    self.not_through(&ctl, WhyNot::NobodyThere);
                }
                (false, None) => {
                    if *live {
                        orbiters_core::log_info!("VRChat: the device it is used through cannot be reached; what is known stays"); // i18n: not shown (the log)
                        ctl.vrchat_through_says(device, false);
                        self.set_role(&ctl, Role::Alone);
                    }
                    self.no_way(&ctl, &stamp, id.map(|d| self.name_of(&d)).unwrap_or_default());
                }
            }
            return;
        }
        // The account last used here, and no other; with none, the only one there is.
        let last = login.known.as_ref().map(|u| u.id.clone());
        let users: BTreeSet<&String> = there.iter().map(|(_, u)| u).filter(|u| last.as_ref().is_none_or(|l| l == *u)).collect();
        let user = match users.iter().next() {
            Some(user) if users.len() == 1 => (*user).clone(),
            _ => {
                self.not_through(&ctl, if there.is_empty() { WhyNot::NobodyThere } else { WhyNot::OtherAccount });
                return ctl.vrchat_through_offers(&stamp, None);
            }
        };
        there.retain(|(_, u)| *u == user);
        let first = login.busy || login.restoring || login.waiting || !login.methods.is_empty();
        let Some(device) = there.iter().map(|(d, _)| *d).find(|d| self.direct(d)) else {
            let older = there.iter().map(|(d, _)| *d).find(|d| self.looks.locked().older.contains(d));
            return match older {
                _ if first => {
                    self.not_through(&ctl, WhyNot::SignInFirst);
                    ctl.vrchat_through_offers(&stamp, None);
                    self.later(HAND_OVER_FIRST);
                }
                // The next thing to do about it, whatever else keeps them apart.
                Some(device) => {
                    self.not_through(&ctl, WhyNot::Older);
                    ctl.vrchat_through_offers(&stamp, Some(ThroughOffer::Update(self.name_of(&device))));
                }
                None => self.no_way(&ctl, &stamp, there.first().map(|(d, _)| self.name_of(d)).unwrap_or_default()),
            };
        };
        // There is a way now, whatever is still waited for.
        if matches!(login.through_offer, Some(ThroughOffer::NoWay(_))) {
            ctl.vrchat_through_offers(&stamp, None);
        }
        if !ctl.vrchat_may_go_through(&stamp) {
            self.not_through(&ctl, WhyNot::Press);
            return ctl.vrchat_through_offers(&stamp, Some(ThroughOffer::Use(self.name_of(&device))));
        }
        // A sign-in under way here, or a hand-over: that first.
        let asking = self.looks.locked().asking;
        if first || asking.is_some_and(|t| t.elapsed() < HAND_OVER_FIRST) {
            self.not_through(&ctl, if first { WhyNot::SignInFirst } else { WhyNot::HandOverFirst });
            return self.later(HAND_OVER_FIRST);
        }
        self.go_through(&ctl, &stamp, device, &user);
    }

    /// Not used through another computer now, for `why`: in the log once, until it is another reason or used after all.
    fn not_through(&self, ctl: &Controller, why: WhyNot) {
        if why != WhyNot::NoWay {
            self.looks.locked().no_way = None;
        }
        if ctl.devices.locked().through_why.replace(why) != Some(why) {
            orbiters_core::log_info!("VRChat: nobody is signed in here, and it is not used through another of your devices: {why}", why = Word(why.word())); // i18n: not shown (the log)
        }
    }

    /// Signed in here, or used through another computer.
    fn no_why(&self, ctl: &Controller) {
        self.looks.locked().no_way = None;
        ctl.devices.locked().through_why = None;
    }

    /// No direct way to the computer called `name`, which is signed in: on the page once it has lasted.
    fn no_way(self: &Arc<Self>, ctl: &Shared, stamp: &Stamp, name: String) {
        self.not_through(ctl, WhyNot::NoWay);
        let lasted = self.looks.locked().no_way.get_or_insert_with(Instant::now).elapsed();
        if lasted >= NO_WAY {
            return ctl.vrchat_through_offers(stamp, Some(ThroughOffer::NoWay(name)));
        }
        // (Said already, by this link or the one before it: it stays.)
        if !matches!(ctl.view().vrchat_login.through_offer, Some(ThroughOffer::NoWay(_))) {
            ctl.vrchat_through_offers(stamp, None);
        }
        self.later(NO_WAY - lasted);
    }

    /// What the last run read through another computer, on show again as it was, until that one is reached or says otherwise.
    /// One that is not the member's any more, or another account than the one last used here: that goes instead.
    fn take_up(self: &Arc<Self>, ctl: &Shared, stamp: &Stamp, login: &crate::controller::vrchat_login::Status) -> bool {
        if self.looks.locked().unread || !ctl.kept_through_there() || login.busy || login.restoring || login.waiting || !login.methods.is_empty() {
            return false;
        }
        let Some(kept) = ctl.kept_through(&stamp.owner.member) else {
            self.looks.locked().unread = true;
            return false;
        };
        let device = kept.device.parse::<DeviceId>().ok().filter(|d| self.roster.locked().contains_key(d) && !self.removed.locked().contains(d) && !self.conflict(d));
        let same = login.known.as_ref().is_none_or(|known| known.id == kept.user.id);
        let Some(device) = device.filter(|_| same && ctl.vrchat_may_go_through(stamp)) else {
            ctl.kept_through_forget();
            return false;
        };
        let gate = Arc::new(Gate::for_owner(GRANTED, Some(stamp.owner.member.clone())));
        let client = Client::through(gate.clone(), kept.user.clone(), Arc::new(Over { ctl: self.ctl.clone(), device, lent: Mutex::default() }));
        let shown = Through { device: kept.device, name: self.name_of(&device), live: false, acts: Acts::Unknown };
        let held = Held { shown, user: kept.user, picture: login.picture.clone(), client: Arc::new(ClientLock::new(client)), gate };
        let started = self.on().is_some() && ctl.vrchat_through_starts(stamp, held);
        if started {
            ctl.rests.wake("launcher");
        }
        started
    }

    /// The picture of who is signed in there, when it is not on show yet.
    fn portrait(&self, ctl: &Shared, device: &str) {
        let missing = ctl.vrchat_login.locked().through.as_ref().filter(|h| h.shown.device == device && h.picture.is_none()).map(|h| (h.client.clone(), h.user.picture().to_string()));
        let Some((client, url)) = missing.filter(|(_, url)| !url.is_empty()) else { return };
        if let Some(picture) = client.detached("through_portrait", |_| Ok(()), |c| c.image(&url)).ok().and_then(crate::controller::vrchat_login::picture) {
            ctl.vrchat_through_shows(device, picture);
        }
    }

    /// Reached (again), maybe with another version of N4N0: whether it does what is pressed here. Not known after this one:
    /// asked again.
    fn asks_whether_it_acts(self: &Arc<Self>, ctl: &Shared, device: &str) {
        let Some(client) = ctl.vrchat_login.locked().through.as_ref().filter(|h| h.shown.device == device).map(|h| h.client.clone()) else { return };
        let acts = acts_of(client.detached("through_acts", |_| Ok(()), Client::acts_there));
        if acts == Acts::Unknown {
            return self.missed_one();
        }
        ctl.vrchat_through_does(&client, acts);
    }

    /// From now on VRChat through `device`, once it answered who is signed in there.
    fn go_through(self: &Arc<Self>, ctl: &Shared, stamp: &Stamp, device: DeviceId, user: &str) {
        if self.looks.locked().rests.is_some_and(|until| Instant::now() < until) {
            return self.not_through(ctl, WhyNot::NoAnswer);
        }
        let gate = Arc::new(Gate::for_owner(GRANTED, Some(stamp.owner.member.clone())));
        let who = User { id: user.to_string(), ..Default::default() };
        let mut client = Client::through(gate.clone(), who, Arc::new(Over { ctl: self.ctl.clone(), device, lent: Mutex::default() }));
        let signed_in = client.current_user();
        let there = match signed_in {
            Ok(there) if there.id == user => there,
            Err(Error::OlderThere) => {
                self.looks.locked().older.insert(device);
                self.not_through(ctl, WhyNot::Older);
                return ctl.vrchat_through_offers(stamp, Some(ThroughOffer::Update(self.name_of(&device))));
            }
            Ok(_) => {
                self.not_through(ctl, WhyNot::NoAnswer);
                return self.missed_one();
            }
            Err(e) => {
                orbiters_core::log_info!("VRChat: not used through another of your devices yet ({class})", class = Word(e.class())); // i18n: not shown (the log)
                self.not_through(ctl, WhyNot::NoAnswer);
                return self.missed_one();
            }
        };
        let acts = acts_of(client.acts_there());
        let client = Arc::new(ClientLock::new(client));
        let shown = Through { device: device.to_string(), name: self.name_of(&device), live: true, acts };
        let held = Held { shown, user: there, picture: ctl.vrchat_through_picture(user), client, gate };
        if self.on().is_none() || !ctl.vrchat_through_starts(stamp, held) {
            return self.not_through(ctl, WhyNot::NotReady);
        }
        self.no_why(ctl);
        self.looks.locked().older.remove(&device);
        // The list on show may be of a sign-in here, or of what was read through a computer that did more, or less: held to this
        // one already, and read again from it.
        ctl.launcher_reads_again();
        self.looks.locked().misses = 0;
        orbiters_core::log_info!("VRChat: used through another of your devices, which is signed in"); // i18n: not shown (the log)
        ctl.rests.wake("launcher");
        self.borrow_events(ctl, user, Some(device));
        if acts == Acts::Unknown {
            self.missed_one();
        }
        // After who it is, as with a sign-in here.
        self.portrait(ctl, &device.to_string());
    }

    /// The account's events, from the computer that holds them (it need not be the one VRChat is used through).
    fn borrow_events(self: &Arc<Self>, ctl: &Shared, user: &str, through: Option<DeviceId>) {
        let stop = self.follow_stop.locked().clone().filter(|(_, u)| u == user).map(|(s, _)| s);
        let stand_in = stop.as_ref().map_or(0, |s| Arc::as_ptr(s) as usize);
        let (holder, yes) = {
            let looks = self.looks.locked();
            (looks.holder, looks.yes)
        };
        let current = match self.role.locked().clone() {
            Role::Follow { host, user: u } if u == user => Some(host),
            _ => None,
        };
        if current.is_some() && yes.is_some_and(|(at, told)| at.elapsed() < FOLLOW_LIFE / 3 && (told == stand_in || stand_in == 0)) {
            return;
        }
        let mut hosts: Vec<DeviceId> = Vec::new();
        for d in [current, holder, through].into_iter().flatten() {
            if !hosts.contains(&d) && self.direct(&d) && self.roster.locked().contains_key(&d) {
                hosts.push(d);
            }
        }
        let body = json!({ "follow": user, "through": true }).to_string();
        for host in hosts {
            let said = match self.call(&host, wire::HOST_EVENTS, body.as_bytes(), Duration::from_secs(3)) {
                Some(Reply::Ok(b)) => serde_json::from_slice::<Value>(&b).ok().filter(|v| v["ok"] == true),
                _ => None,
            };
            let Some(said) = said else { continue };
            // Signed in here meanwhile: this device's own business again.
            if ctl.vrchat_through_held().is_none_or(|(_, u, _)| u != user) {
                return;
            }
            *self.follow_until.locked() = Some(Instant::now() + FOLLOW_LIFE.saturating_sub(FOLLOW_MARGIN));
            *self.delivery.locked() = said["delivery"].as_u64();
            self.looks.locked().yes = Some((Instant::now(), stand_in));
            self.set_role(ctl, Role::Follow { host, user: user.to_string() });
            if let (Some(up), Some(stop)) = (said["up"].as_bool(), &stop) {
                ctl.launcher_pipeline_says(stop, up);
            }
            return;
        }
        if current.is_some() && self.follow_until.locked().is_none_or(|t| Instant::now() >= t) {
            self.set_role(ctl, Role::Alone);
        }
        self.missed_one();
    }

    /// Whether this device follows the events with no sign-in of its own.
    pub(super) fn borrows(&self) -> bool {
        self.ctl().and_then(|c| c.vrchat_through_held()).is_some_and(|(_, user, _)| matches!(&*self.role.locked(), Role::Follow { user: u, .. } if *u == user))
    }
}

impl Controller {
    /// The computer VRChat is used through, who is signed in there, and whether it can be reached.
    pub(in crate::controller) fn vrchat_through_held(&self) -> Option<(String, String, bool)> {
        self.vrchat_login.locked().through.as_ref().map(|h| (h.shown.device.clone(), h.user.id.clone(), h.shown.live))
    }

    pub(in crate::controller) fn vrchat_through_acts(&self) -> Option<Acts> {
        self.vrchat_login.locked().through.as_ref().map(|h| h.shown.acts)
    }

    /// The computer asked through `client` says whether it does what is pressed here. Its word is for that very way alone: come
    /// after a sign-in here, or after another computer took its place, it changes nothing. Whether it was taken.
    pub(in crate::controller) fn vrchat_through_does(&self, client: &Arc<ClientLock>, acts: Acts) -> bool {
        let Some(stamp) = self.vrchat_now() else { return false };
        let mut taken = false;
        self.publish_login(&stamp, |_, rt| {
            if rt.is_way(client, true) {
                if let Some(held) = rt.through.as_mut() {
                    held.shown.acts = acts;
                    taken = true;
                }
            }
        });
        if taken {
            self.launcher_reads_again();
        }
        taken
    }

    fn vrchat_through_starts(&self, stamp: &Stamp, held: Held) -> bool {
        let device = held.shown.device.clone();
        let mut held = Some(held);
        self.publish_login(stamp, |st, rt| {
            rt.end_through();
            rt.through = held.take();
            st.restoring = false;
        });
        self.vrchat_through_held().is_some_and(|(d, _, _)| d == device)
    }

    fn vrchat_through_says(&self, device: &str, live: bool) {
        let Some(stamp) = self.vrchat_now() else { return };
        self.publish_login(&stamp, |_, rt| {
            if let Some(held) = rt.through.as_mut().filter(|h| h.shown.device == device) {
                held.shown.live = live;
                // Reached again it may be another version: what it said of itself goes with the way to it.
                if !live {
                    held.shown.acts = Acts::Unknown;
                }
            }
        });
        if !live {
            self.launcher_reads_again();
        }
    }

    fn vrchat_through_shows(&self, device: &str, picture: Picture) {
        let Some(stamp) = self.vrchat_now() else { return };
        self.publish_login(&stamp, |_, rt| {
            if let Some(held) = rt.through.as_mut().filter(|h| h.shown.device == device) {
                held.picture = Some(picture);
            }
        });
    }

    /// The picture already on show for that account: another computer it is used through does not take it away.
    fn vrchat_through_picture(&self, user: &str) -> Option<Picture> {
        self.vrchat_login.locked().through.as_ref().filter(|h| h.user.id == user).and_then(|h| h.picture.clone())
    }

    /// It is over, not away: what was read that way goes too.
    pub(in crate::controller) fn vrchat_through_ends(&self) {
        self.vrchat_login.locked().end_through();
        self.kept_through_forget();
        match self.vrchat_now() {
            Some(stamp) => {
                self.publish_login(&stamp, |st, _| st.through_offer = None);
            }
            None => self.forget_login(|st| {
                if st.through.take().is_some() {
                    st.user = None;
                    st.picture = None;
                }
                st.through_offer = None;
            }),
        }
        self.rests.wake("launcher");
    }

    fn vrchat_through_offers(&self, stamp: &Stamp, offer: Option<ThroughOffer>) {
        if self.view().vrchat_login.through_offer != offer {
            self.publish_login(stamp, |st, _| st.through_offer = offer);
        }
    }

    /// Not signed out here on purpose, or the person chose this all the same.
    fn vrchat_may_go_through(&self, stamp: &Stamp) -> bool {
        !self.deliberately_signed_out() || self.through_chosen_file(&stamp.owner.member).is_some_and(|f| f.try_exists().unwrap_or(false))
    }

    /// The person's press of "Use VRChat through <computer>".
    pub(in crate::controller) fn vrchat_choose_through(&self, stamp: &Stamp) -> bool {
        let Some(file) = self.through_chosen_file(&stamp.owner.member) else { return false };
        if let Err(e) = orbiters_core::write_atomic_private(&file, b"1") {
            orbiters_core::log_warn!("VRChat: the choice to use it through another device could not be kept ({e})", e = e); // i18n: not shown (the log)
            return false;
        }
        if let Some(share) = self.devices_share() {
            share.looks.locked().rests = None;
            share.look_through();
        }
        true
    }

    /// What is held stays only while this computer is one of the member's devices and they are used together; a link that is
    /// being made again, or Orbiters out of reach, ends nothing (at the sign-in's own turns).
    pub(in crate::controller) fn vrchat_through_follows_devices(&self) {
        use crate::devices::State;
        let view = self.view();
        if !view.settings.devices.sync || matches!(view.devices.state, State::Absent | State::NoLog | State::Outside | State::Removed | State::Mismatch | State::Replaced | State::Cloned) {
            self.friends_given_by(Vec::new());
        }
        if self.vrchat_through_held().is_none() {
            // Nor does what an earlier run kept outlive them; while Orbiters or its answer is only awaited, it waits too.
            let over = matches!(view.devices.state, State::Absent | State::NoLog | State::Outside | State::Removed | State::Mismatch | State::Replaced | State::Cloned)
                || !switched_ctl(self)
                || view.vrchat_login.own_user().is_some()
                || matches!(self.vrchat_orbiters(), crate::controller::vrchat_login::Orbiters::Gone);
            if over {
                self.kept_through_forget();
                // Nor what was said of the other computers.
                if let Some(stamp) = self.vrchat_now() {
                    self.vrchat_through_offers(&stamp, None);
                }
            }
            return;
        }
        let kept = matches!(view.devices.state, State::Member | State::Connecting | State::Unavailable(_));
        if !switched_ctl(self) || !kept {
            return self.vrchat_through_ends();
        }
        // No share: no way there now.
        if self.devices_share().is_none() {
            if let Some((device, _, true)) = self.vrchat_through_held() {
                self.vrchat_through_says(&device, false);
            }
        }
    }
}
