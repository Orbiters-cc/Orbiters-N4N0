//! Leave for one effect, given as it happens.
//!
//! # What the host guarantees, and what it does not
//!
//! The add-on is the app's own program: built from the private repository, signed with the add-on's own key, verified by the
//! app before every start, and talking over a channel only the app opened. So the host does not have to defeat an add-on made
//! to harm, nor another program of the same user that edits that user's files: the permissions and the records it keeps beside
//! the settings are as safe as the settings are. Against that second one it does this much: what it recorded in this run is
//! held in its own memory, and what comes from a file is a cache, checked again at every use.
//!
//! What it does guarantee, against mistakes, stale state and timing in either program:
//!
//! - nothing of the **person's** (their VRChat, recording, captures, uploads, labels, account) is affected but by a consent
//!   that is theirs;
//! - every effect is authorised **as it happens**, for the identity and the session that asked;
//! - the product's own rules hold whatever is asked: private instances only, the person before anybody, Pause.
//!
//! # How
//!
//! Everything that causes an effect goes through [`Core::effect`], which judges the request whole, in one place
//! ([`Core::judged`]): the session open, the identity the one it was asked under, the server's and the person's switch, Pause,
//! whose every object named is, the product's rules on what is seen now, and the person's word for exactly this. Only then is
//! there a [`Permit`], for as long as the effect takes; `outside.rs` has everything there is to do with one, and nothing of it
//! can be done without. What is sent is judged as it is handed to the network ([`Core::handoff`]: after its turn came, the
//! connection was made and the body was prepared, before its first byte), and a wait for a server's answer holds nobody.
//!
//! What is queued, deferred, tried again or done in steps keeps **what** to do and **for whom** ([`Ticket`], handles, the
//! [`Approval`] it stands on), never a permit: each step asks anew, and is dropped when refused.
//!
//! **Locks, outermost first**: what starts (`starting`, the launcher's, the recording's start gate), the gate ([`Core::gate`]),
//! N4N0's effects (an identity handover waits for them), the host's own tables, the app's state. A permit holds the gate and
//! the effects shared; whoever takes something away changes the state first and then passes the gate alone
//! ([`Core::barrier`]), so that what they clean up next has nothing added to it.

use super::consent::{told, Approval, Said};
use super::games::{self, Game};
use super::*;
use crate::addon::shown::Item;
use crate::controller::through::Sending;
use orbiters_core::handoff::Handoff;
use crate::roster::{Driver, SideMark};
use crate::state::CaptureState;
use orbiters_core::account::Server;
use orbiters_core::vrchat_api::private_instance_of;
use orbiters_core::vrchat_log::is_world_id;
use orbiters_n4n0::Acting;
use std::net::SocketAddr;

/// The longest reason with a label.
const REASON: usize = 2000;
/// Pictures of a world whose handles are issued; and those shared at once: as many as one question shows, all of them.
pub(super) const PICTURES: usize = 500;
pub(super) const SHARED_AT_ONCE: usize = 40;
/// The longest name of a file, as a question shows it.
const FILE_NAME: usize = 160;
/// How long an instance made is good for a start.
const INSTANCE_LASTS: Duration = Duration::from_secs(30 * 60);

/// Whom something is done for: the session that asked, and the identity it asked under. It allows nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::controller) struct Ticket {
    pub session: u64,
    pub epoch: u64,
}

/// An effect asked for.
pub(super) enum What<'a> {
    /// `account`: the VRChat account that makes it, which the person is told of.
    Instance { world: &'a str, region: &'a str, account: &'a str },
    Reserve { own: Option<&'a GameHandle> },
    /// `lease`: until when what it was reserved with holds.
    Start { start: &'a Start, lease: Option<Instant> },
    Resume { profile: u32 },
    Lend { game: &'a GameHandle },
    /// A picture in that game, its camera lent (`loan`).
    Record { game: &'a GameHandle, loan: Option<u64> },
    /// Its recording, accepted, writes: at each Start the worker is sent, at each folder it opens, and as it goes on.
    GoOn { serial: u64 },
    Place { game: &'a GameHandle, pose: &'a [f32; 6] },
    Environment { development: bool },
    /// `step`: one request of it; else it is queued.
    Publish { capture: &'a CaptureHandle, public: bool, server: Server, step: bool },
    Delete { capture: &'a CaptureHandle, everything: bool },
    Label { world: &'a str, label: &'a str, on: bool, reason: Option<&'a str> },
    SendLabel { world: &'a str },
    Refresh { world: &'a str },
    Share { media: &'a [MediaHandle], server: Server, step: bool },
    Projects,
    /// What was sent to Orbiters is taken back there, as it was sent: by the account that sent it, whatever else is over.
    Undo,
    // What only gives back or ends what is the session's own: allowed whatever was turned off since.
    StopCapture { capture: &'a CaptureHandle },
    CloseGame { game: &'a GameHandle },
    ReleaseGame { game: &'a GameHandle },
    AbandonStart { lease: &'a LeaseHandle },
}

impl What<'_> {
    /// Every one there is.
    #[cfg(test)]
    pub(super) const NAMES: [&'static str; 23] = [
        "instance", "reserve", "start", "resume", "lend", "record", "go_on", "place", "environment", "publish", "publishing", "delete", "label", "send_label", "refresh", "share", "sharing",
        "projects", "undo", "stop_capture", "close_game", "release_game", "abandon_start",
    ];

    pub(super) fn name(&self) -> &'static str {
        match self {
            What::Instance { .. } => "instance",
            What::Reserve { .. } => "reserve",
            What::Start { .. } => "start",
            What::Resume { .. } => "resume",
            What::Lend { .. } => "lend",
            What::Record { .. } => "record",
            What::GoOn { .. } => "go_on",
            What::Place { .. } => "place",
            What::Environment { .. } => "environment",
            What::Publish { step: false, .. } => "publish",
            What::Publish { .. } => "publishing",
            What::Delete { .. } => "delete",
            What::Label { .. } => "label",
            What::SendLabel { .. } => "send_label",
            What::Refresh { .. } => "refresh",
            What::Share { step: false, .. } => "share",
            What::Share { .. } => "sharing",
            What::Projects => "projects",
            What::Undo => "undo",
            What::StopCapture { .. } => "stop_capture",
            What::CloseGame { .. } => "close_game",
            What::ReleaseGame { .. } => "release_game",
            What::AbandonStart { .. } => "abandon_start",
        }
    }

    /// It only gives back or ends what is the session's own.
    fn ends(&self) -> bool {
        matches!(self, What::StopCapture { .. } | What::CloseGame { .. } | What::ReleaseGame { .. } | What::AbandonStart { .. })
    }
}

/// What was looked at to judge it, as it was then.
pub(super) enum Found {
    Nothing,
    /// A start's launch link (`None`: home).
    Destination(Option<String>),
    Game(Live),
    Launch(u64),
    Lease(u64),
    Recording(u64),
    Started(receipts::Started),
    Picture(PathBuf, receipts::Picture),
    /// A world (id, name) and its files to share; a capture's, or pictures.
    Media { world: String, name: String, paths: Vec<PathBuf>, capture: bool, hashes: Vec<String> },
}

/// One of the add-on's games, up now.
pub(super) struct Live {
    pub pid: u32,
    pub seat: Seat,
    pub query: Option<SocketAddr>,
    pub place: Place,
    pub mark: SideMark,
    /// It arrived in a private instance: one the app made for the add-on, or one of its own account's.
    pub private: bool,
}

/// What it needs the person's word for: the class, exactly what, and how they are told.
struct Demand {
    class: Class,
    key: String,
    about: String,
    /// Every file it is about.
    items: Vec<Item>,
}

struct Judged {
    found: Found,
    demand: Option<Demand>,
}

/// Leave for one effect, while it is done: an identity handover, the person's Pause and the session's end wait for it.
pub(in crate::controller) struct Permit<'a> {
    pub(super) ticket: Ticket,
    pub(super) found: Found,
    _gate: parking_lot::RwLockReadGuard<'a, ()>,
    acting: std::cell::Cell<Option<Acting<'a>>>,
}

impl<'a> Permit<'a> {
    /// Who is signed in, held by this until now, is held by whoever has it next: for the effect that moves the account, which
    /// waits for it.
    pub(super) fn end_acting(&self) -> Option<Acting<'a>> {
        self.acting.take()
    }

    /// Leave to send the request this is for. It is used up by it.
    pub(super) fn sending(&self) -> Sending {
        Sending::under(self)
    }

    /// Leave to take back what the request this is for names.
    pub(super) fn taking_back(&self) -> TakingBack {
        TakingBack(())
    }
}

/// Leave to end or give back what is the add-on's own.
pub(super) struct TakingBack(());

impl Core {
    /// What the host itself takes back of its own tables (a session that ended, the person's word gone).
    pub(super) fn taking_back(&self) -> TakingBack {
        TakingBack(())
    }

    /// Whoever took something away (a session's end, Pause, a switch) waits here for the effects under way: those after find
    /// it taken.
    pub(super) fn barrier(&self) {
        drop(self.gate.write());
    }

    /// The whole judgement of `what` for `ticket`, now, but for the person's word.
    fn judged(&self, ctl: &Shared, ticket: Ticket, what: &What<'_>) -> Result<Judged, Refusal> {
        if matches!(what, What::Undo) {
            // The account's own, undone as that account and while it is the one signed in: nothing else is needed, or the person's
            // word taken back would keep what it took back.
            return if ctl.identity_epoch() == ticket.epoch { Ok(Judged { found: Found::Nothing, demand: None }) } else { Err(Refusal::NotAuthorised) };
        }
        if !self.inner.lock().unwrap().sessions.contains(&ticket.session) {
            return Err(Refusal::SessionOver);
        }
        if what.ends() {
            if ctl.identity_epoch() != ticket.epoch {
                return Err(Refusal::NotYours);
            }
            return Ok(Judged { found: self.ending(ctl, ticket, what)?, demand: None });
        }
        let allowed = {
            let inner = self.inner.lock().unwrap();
            inner.epoch == ticket.epoch && inner.grant.allowed(Instant::now())
        };
        if !allowed || ctl.identity_epoch() != ticket.epoch || !ctl.with_settings(|s| s.experimental.vrchat_bridge) {
            return Err(Refusal::NotAuthorised);
        }
        let member = Self::member(ctl, ticket.epoch)?;
        if self.is_held() {
            return Err(Refusal::Paused);
        }
        self.rules(ctl, ticket, &member, what)
    }

    /// What only ends something: whose it is, and nothing else.
    fn ending(&self, ctl: &Shared, ticket: Ticket, what: &What<'_>) -> Result<Found, Refusal> {
        Ok(match what {
            What::StopCapture { capture } => Found::Recording(self.resolve_capture(ctl, ticket, capture, |c| c.serial)?),
            What::CloseGame { game } => Found::Launch(self.resolve_game(ctl, ticket, game, |g| g.launch)?.ok_or(Refusal::NotHere)?),
            What::AbandonStart { lease } => {
                let inner = self.inner.lock().unwrap();
                Found::Lease(inner.leases.iter().find(|l| l.handle == **lease && l.session == ticket.session && l.epoch == ticket.epoch).map(|l| l.token).ok_or(Refusal::NotYours)?)
            }
            What::ReleaseGame { game } => {
                self.resolve_game(ctl, ticket, game, |_| ())?;
                Found::Nothing
            }
            _ => return Err(Refusal::NotAuthorised),
        })
    }

    /// The product's rules for `what`, and whose every object it names is.
    fn rules(&self, ctl: &Shared, ticket: Ticket, member: &str, what: &What<'_>) -> Result<Judged, Refusal> {
        let plain = |found| Ok(Judged { found, demand: None });
        let asks_with = |found, class, key: String, about: String, items| Ok(Judged { found, demand: Some(Demand { class, key, about, items }) });
        let asks = |found, class, key: String, about: String| asks_with(found, class, key, about, Vec::new());
        match what {
            What::Instance { world, region, account } => {
                if !is_world_id(world) || !["eu", "us", "use", "jp"].contains(region) {
                    return Err(Refusal::Vrchat(VrchatRefusal::NotFound));
                }
                let me = ctl.view().vrchat_login.user.clone().filter(|u| u.id == *account).ok_or(Refusal::Vrchat(VrchatRefusal::SignedOut))?;
                let about = tr!("a private instance of world {id} (region {region}), made by {account}", id = world, region = region, account = told(&me.display_name));
                asks(Found::Nothing, Class::Instances, format!("{world}|{region}|{account}"), about)
            }
            What::Reserve { own } => {
                if let Some(own) = own {
                    self.resolve_game(ctl, ticket, own, |_| ())?;
                }
                Self::one_profile(ctl, 0)?;
                plain(Found::Nothing)
            }
            What::Start { start, lease } => {
                if lease.is_some_and(|ends| ends <= Instant::now()) {
                    return Err(Refusal::NotYours);
                }
                plain(Found::Destination(self.may_start(ctl, ticket, start)?))
            }
            What::Resume { profile } => {
                let started = self.receipts.lock().unwrap().started(member, ticket.epoch, *profile).ok_or(Refusal::NotYours)?;
                self.may_resume(ctl, &started)?;
                plain(Found::Started(started))
            }
            What::Lend { game } => {
                let live = self.live(ctl, ticket, game)?;
                self.may_record(ctl, &live, None)?;
                if self.inner.lock().unwrap().loan.as_ref().is_some_and(|l| ctl.loan_is(l.id)) {
                    return Err(Refusal::Lent);
                }
                plain(Found::Game(live))
            }
            What::Record { game, loan } => {
                let live = self.live(ctl, ticket, game)?;
                self.may_record(ctl, &live, None)?;
                Self::routed(ctl, &live, *loan)?;
                plain(Found::Game(live))
            }
            What::GoOn { serial } => {
                let game = {
                    let inner = self.inner.lock().unwrap();
                    let capture = inner.captures.iter().find(|c| *serial > 0 && c.serial == *serial && c.session == ticket.session && c.epoch == ticket.epoch && !c.left);
                    capture.and_then(|c| c.game.clone()).ok_or(Refusal::NotYours)?
                };
                let live = self.live(ctl, ticket, &game)?;
                self.may_record(ctl, &live, Some(*serial))?;
                let loan = self.inner.lock().unwrap().loan.as_ref().filter(|l| l.serial == Some(*serial)).map(|l| l.id);
                Self::routed(ctl, &live, loan)?;
                plain(Found::Game(live))
            }
            What::Place { game, pose } => {
                let live = self.live(ctl, ticket, game)?;
                let bounded = pose.iter().all(|v| v.is_finite() && v.abs() <= 100_000.0);
                if !bounded || ctl.sides.chosen() == Some(live.pid) {
                    return Err(Refusal::NotFollowed);
                }
                Self::private(&live)?;
                plain(Found::Game(live))
            }
            What::Environment { development } => {
                if ctl.feedback_pending() > 0 {
                    return Err(Refusal::LabelsWaiting);
                }
                if self.pacer.busy() {
                    return Err(Refusal::Publishing);
                }
                let to = environment_name(if *development { Server::Development } else { Server::Production });
                asks(Found::Nothing, Class::Environment, format!("{development}"), tr!("move the app to {environment} (agents lose the VRChats they have now)", environment = to))
            }
            What::Publish { capture, public, server, .. } => {
                let (dir, record) = self.own_dir(ctl, ticket, capture)?;
                self.published_under(ctl, ticket, *server)?;
                let environment = environment_name(*server);
                let picture = picture_name(&record);
                let about = if *public {
                    tr!("publish the 3D picture of {world} for everyone on {environment}", world = picture, environment = environment)
                } else {
                    tr!("put the 3D picture of {world} on {environment}, unlisted", world = picture, environment = environment)
                };
                let key = format!("{}|{}|{public}|{}|{}", record.recording, record.name, server.api(), self.library.result_of(&dir));
                let items = vec![item_of(&dir)];
                asks_with(Found::Picture(dir, record), Class::Publish, key, about, items)
            }
            What::Delete { capture, everything } => {
                let (dir, record) = self.own_dir(ctl, ticket, capture)?;
                self.may_free(ctl, member, &dir, *everything)?;
                let picture = picture_name(&record);
                let about = if *everything {
                    tr!("delete the 3D picture of {world} from this computer", world = picture)
                } else {
                    tr!("delete the recording behind the 3D picture of {world}, keeping its 3D view", world = picture)
                };
                let key = format!("{}|{}|{everything}", record.recording, record.name);
                let items = vec![item_of(&dir)];
                asks_with(Found::Picture(dir, record), Class::Delete, key, about, items)
            }
            What::Label { world, label, on, reason } => {
                self.labelled(member, world)?;
                // The labels the worlds page offers: nothing else of the feedback is the add-on's to give, and no words with one
                // taken back (the person is told of what is sent, whole).
                if !orbiters_contracts::world_feedback::labels().iter().any(|l| l.id == *label) || reason.is_some_and(|r| r.chars().count() > REASON || !on && !r.trim().is_empty()) {
                    return Err(Refusal::NotOffered);
                }
                ctl.account_api_of(ticket.epoch).ok_or(Refusal::OrbitersSignedOut)?;
                let server = environment_name(server_of(ctl));
                let about = match (on, reason.map(told).filter(|r| !r.is_empty())) {
                    (true, Some(words)) => tr!("the label {label} on world {id}, on {environment}, with the words: {words}", label = label, id = world, environment = server, words = words),
                    (true, None) => tr!("the label {label} on world {id}, on {environment}", label = label, id = world, environment = server),
                    (false, _) => tr!("the label {label} taken back from world {id}, on {environment}", label = label, id = world, environment = server),
                };
                asks(Found::Nothing, Class::Labels, format!("{world}|{label}|{on}"), about)
            }
            What::SendLabel { world } => {
                self.labelled(member, world)?;
                // Asked for a while ago: the permission is looked for again, whatever was then.
                if !self.book.lock().unwrap().shown(Some(member)).allowed.contains(&Class::Labels) {
                    return Err(Refusal::NeedsPermission(Class::Labels));
                }
                plain(Found::Nothing)
            }
            What::Refresh { world } => {
                self.labelled(member, world)?;
                plain(Found::Nothing)
            }
            What::Share { media, server, step } => {
                let (world, name, paths, capture) = self.own_media(ctl, ticket, member, media, *step)?;
                self.published_under(ctl, ticket, *server)?;
                let environment = environment_name(*server);
                // Those very files, as they are now: one changed since is another question. A capture's, its 3D view.
                let hashes: Vec<String> = if capture {
                    vec![self.library.result_of(&paths[0])]
                } else {
                    paths.iter().map(|p| self.library.hash_of(p).ok_or(Refusal::NotYours)).collect::<Result<_, _>>()?
                };
                let (class, about) = if capture {
                    let record = self.receipts.lock().unwrap().of(member).into_iter().find(|p| p.dir() == paths[0]);
                    let picture = record.map(|r| picture_name(&r)).unwrap_or_else(|| told(&name));
                    (Class::Publish, tr!("share the 3D view of {world} on {environment} for everyone, in place of the world's view there now", world = picture, environment = environment))
                } else {
                    (Class::Pictures, tr!("share {count} of your VRChat pictures of {world} on {environment} for everyone", count = paths.len(), world = told(&name), environment = environment))
                };
                let key = format!("{world}|{capture}|{}|{paths:?}|{hashes:?}", server.api());
                let items = paths.iter().map(|p| item_of(p)).collect();
                asks_with(Found::Media { world, name, paths, capture, hashes }, class, key, about, items)
            }
            What::Projects => plain(Found::Nothing),
            What::Undo | What::StopCapture { .. } | What::CloseGame { .. } | What::ReleaseGame { .. } | What::AbandonStart { .. } => Err(Refusal::NotAuthorised),
        }
    }

    /// The person's word for `what`, asked of them when there is none: the [`Approval`] it stands on (`None`: it needs none).
    /// Nothing is done here.
    pub(super) fn request(&self, ticket: Ticket, what: &What<'_>) -> Result<Option<Approval>, Refusal> {
        let ctl = self.ctl()?;
        let Some(Demand { class, key, about, items }) = self.judged(&ctl, ticket, what)?.demand else { return Ok(None) };
        let member = Self::member(&ctl, ticket.epoch)?;
        let said = self.book.lock().unwrap().ask(&member, ticket.session, ticket.epoch, class, &key, &about, &items);
        if said == Said::Asked(true) {
            ctl.notify(NoticeKind::Info, tr!("An agent asks you: {what}", what = about));
        }
        self.show_consent();
        match said {
            Said::Yes(approval) => Ok(Some(approval)),
            Said::Off => Err(Refusal::NeedsPermission(class)),
            Said::Asked(_) => Err(Refusal::AskedPerson(class)),
            Said::No => Err(Refusal::Declined(class)),
            Said::Lapsed => Err(Refusal::AnswerLapsed(class)),
            Said::Full => Err(Refusal::QuestionsFull),
            Said::Doing => Err(Refusal::Publishing),
            Said::Unkept => Err(Refusal::RecordsUnkept),
        }
    }

    /// Does `act`, the effect `what` is, if it may be done now for `ticket`: judged here, whole, whatever was judged before,
    /// and nothing of it changes until `act` returns.
    pub(super) fn effect<R>(&self, ticket: Ticket, what: &What<'_>, approval: Option<&Approval>, act: impl FnOnce(&Permit<'_>) -> Result<R, Refusal>) -> Result<R, Refusal> {
        #[cfg(test)]
        self.between(what.name());
        let ctl = self.ctl()?;
        let gate = self.gate.read_recursive();
        let acting = if what.ends() { None } else { Some(ctl.n4n0.acting(ticket.epoch).ok_or(Refusal::NotAuthorised)?) };
        let Judged { found, demand } = self.judged(&ctl, ticket, what)?;
        if let Some(Demand { class, key, .. }) = demand {
            let member = Self::member(&ctl, ticket.epoch)?;
            let holds = approval.is_some_and(|a| self.book.lock().unwrap().holds(a, &member, ticket.session, ticket.epoch, class, &key));
            if !holds {
                return Err(Refusal::NeedsPermission(class));
            }
        }
        let permit = Permit { ticket, found, _gate: gate, acting: std::cell::Cell::new(acting) };
        act(&permit)
    }

    /// Leave for a queued step; else whether it may go later (the person paused), or never.
    pub(super) fn step(&self, ticket: Ticket, what: &What<'_>, approval: Option<&Approval>) -> Result<Sending, May> {
        self.effect(ticket, what, approval, |permit| Ok(permit.sending())).map_err(|refusal| match refusal {
            Refusal::Paused => May::Wait,
            _ => May::Drop,
        })
    }

    /// What undoing something of `ticket`'s on Orbiters asks.
    pub(super) fn undo(&self, ticket: Ticket) -> Arc<dyn Fn() -> Result<Sending, May> + Send + Sync> {
        let me = self.me.clone();
        Arc::new(move || me.upgrade().ok_or(May::Drop)?.step(ticket, &What::Undo, None))
    }

    /// What is asked as a request of `ticket`'s is handed to the network: `judge`, then. Refused, why is in what comes with it.
    pub(super) fn handoff(&self, judge: impl Fn(&Core) -> Result<Sending, Refusal> + Send + Sync + 'static) -> (Handoff, Arc<Mutex<Option<Refusal>>>) {
        let (me, why) = (self.me.clone(), Arc::<Mutex<Option<Refusal>>>::default());
        let said = why.clone();
        let handoff = Handoff::new(move || {
            let judged = me.upgrade().ok_or(Refusal::Closing).and_then(|core| judge(&core));
            judged.map(drop).map_err(|refusal| {
                *said.lock().unwrap() = Some(refusal);
                super::super::paced_publish::over()
            })
        })
        .with_wire(self.wire());
        (handoff, why)
    }

    /// What a test wants done as a request is about to go, after all that is before it.
    pub(super) fn wire(&self) -> crate::controller::through::Wire {
        #[cfg(test)]
        return self.wire.lock().unwrap().clone();
        #[cfg(not(test))]
        None
    }

    /// What `approval` was for is over, as `outcome` says.
    pub(super) fn over(&self, approval: Option<&Approval>, outcome: Outcome) {
        if let Some(approval) = approval {
            self.book.lock().unwrap().over(approval, outcome);
            self.show_consent();
        }
    }

    /// [`Core::over`], as `done` went.
    pub(super) fn went<R>(&self, approval: Option<&Approval>, done: Result<R, Refusal>) -> Result<R, Refusal> {
        self.over(approval, if done.is_ok() { Outcome::Done } else { Outcome::Failed });
        done
    }

    // ---- whose, and what is seen of it now ----

    /// Runs `with` on the game `handle` names, when it was issued for `ticket`.
    pub(super) fn resolve_game<R>(&self, ctl: &Controller, ticket: Ticket, handle: &GameHandle, with: impl FnOnce(&mut Game) -> R) -> Result<R, Refusal> {
        let mut inner = self.inner.lock().unwrap();
        if !inner.sessions.contains(&ticket.session) {
            return Err(Refusal::SessionOver);
        }
        if ctl.identity_epoch() != ticket.epoch {
            return Err(Refusal::NotYours);
        }
        inner.games.iter_mut().find(|g| g.handle == *handle && g.session == ticket.session && g.epoch == ticket.epoch).map(with).ok_or(Refusal::NotYours)
    }

    pub(super) fn resolve_capture<R>(&self, ctl: &Controller, ticket: Ticket, handle: &CaptureHandle, with: impl FnOnce(&Capture) -> R) -> Result<R, Refusal> {
        let inner = self.inner.lock().unwrap();
        if !inner.sessions.contains(&ticket.session) {
            return Err(Refusal::SessionOver);
        }
        if ctl.identity_epoch() != ticket.epoch {
            return Err(Refusal::NotYours);
        }
        inner.captures.iter().find(|c| c.handle == *handle && c.session == ticket.session && c.epoch == ticket.epoch).map(with).ok_or(Refusal::NotYours)
    }

    /// The folder of one of the add-on's own pictures, and the app's record of it: as the record says, for this member, and
    /// while it is that very folder.
    pub(super) fn own_dir(&self, ctl: &Controller, ticket: Ticket, handle: &CaptureHandle) -> Result<(PathBuf, receipts::Picture), Refusal> {
        let (dir, member) = self.resolve_capture(ctl, ticket, handle, |c| (c.dirs.last().cloned(), c.member.clone()))?;
        let dir = dir.ok_or(Refusal::NotACapture)?;
        if Self::member(ctl, ticket.epoch)? != member {
            return Err(Refusal::NotYours);
        }
        let record = self.receipts.lock().unwrap().of(&member).into_iter().find(|p| p.dir() == dir).ok_or(Refusal::NotYours)?;
        match record.here() {
            Some(dir) => Ok((dir, record)),
            None => Err(Refusal::NotACapture),
        }
    }

    /// What `media` names: the world, its name, and its files; one capture of the add-on's own, or the person's pictures of a
    /// Unity project's world. `step`: of a sharing under way, whose library was read as it was let: what can change since is
    /// looked at here, not the whole of it again (a request waits with its connection open).
    fn own_media(&self, ctl: &Shared, ticket: Ticket, member: &str, media: &[MediaHandle], step: bool) -> Result<(String, String, Vec<PathBuf>, bool), Refusal> {
        if media.is_empty() || media.len() > SHARED_AT_ONCE {
            return Err(if media.is_empty() { Refusal::NotYours } else { Refusal::TooMany(SHARED_AT_ONCE) });
        }
        let chosen: Vec<(String, String, PathBuf, bool)> = {
            let inner = self.inner.lock().unwrap();
            let of = |h: &MediaHandle| inner.media.iter().find(|m| m.handle == *h && m.session == ticket.session && m.epoch == ticket.epoch);
            media.iter().map(|h| of(h).map(|m| (m.world.clone(), m.world_name.clone(), m.path.clone(), m.capture)).ok_or(Refusal::NotYours)).collect::<Result<_, _>>()?
        };
        // One capture, or pictures, of one world.
        let (world, name, _, capture) = chosen[0].clone();
        if chosen.iter().any(|(w, _, _, c)| *w != world || *c != capture) || capture && chosen.len() > 1 {
            return Err(Refusal::NotOffered);
        }
        let paths: Vec<PathBuf> = chosen.into_iter().map(|(_, _, p, _)| p).collect();
        if step {
            let own = |dir: &PathBuf| self.receipts.lock().unwrap().of(member).iter().any(|p| p.dir() == *dir && p.here().is_some());
            let still = self.library.is_projects_world(&world) && (!capture || paths.iter().all(own));
            return if still { Ok((world, name, paths, capture)) } else { Err(Refusal::NotYours) };
        }
        let offered = self.media_of(ctl, member, &world);
        let there = |p: &PathBuf| offered.as_ref().is_some_and(|o| if capture { o.captures.iter().any(|c| c.0 == *p) } else { o.pictures.contains(p) });
        if !paths.iter().all(there) {
            return Err(Refusal::NotYours);
        }
        Ok((world, name, paths, capture))
    }

    /// What there is of a Unity project's world that may be shared: the add-on's own pictures of it, and the person's VRChat
    /// pictures (each of which they are asked about).
    pub(super) fn media_of(&self, ctl: &Shared, member: &str, world: &str) -> Option<Offered> {
        if !is_world_id(world) || !self.library.is_projects_world(world) {
            return None;
        }
        let found = self.library.world(ctl, world)?;
        let own = self.receipts.lock().unwrap().of(member);
        let of_own = |dir: &Path| own.iter().any(|p| p.dir() == dir && p.world.as_ref().is_some_and(|(w, _)| w.eq_ignore_ascii_case(world)) && p.here().is_some());
        let captures = found.sessions.iter().filter(|s| of_own(&s.dir)).map(|s| (s.dir.clone(), s.manifest.created_utc.clone(), s.reconstruction.as_ref().map(|r| r.gaussians as u64))).collect();
        Some(Offered { name: found.name.clone(), captures, pictures: found.shots.iter().map(|s| s.path.clone()).collect() })
    }

    /// Published where the app is, under the account that asked.
    fn published_under(&self, ctl: &Shared, ticket: Ticket, server: Server) -> Result<(), Refusal> {
        if server_of(ctl) != server || ctl.account_api_of(ticket.epoch).is_none() {
            return Err(Refusal::OrbitersSignedOut);
        }
        Ok(())
    }

    /// Whether `world` (as labels name it) is one of those one of the add-on's games was seen in.
    pub(super) fn labelled(&self, member: &str, world: &str) -> Result<(), Refusal> {
        if !is_world_id(world) || world != world.to_ascii_lowercase() || !self.receipts.lock().unwrap().been(member, world) {
            return Err(Refusal::NotOffered);
        }
        Ok(())
    }

    // ---- games ----

    /// The game, looked at now, while it runs as this start's own.
    pub(super) fn live(&self, ctl: &Shared, ticket: Ticket, game: &GameHandle) -> Result<Live, Refusal> {
        self.resolve_game(ctl, ticket, game, |g| g.look_again())?;
        self.look(ctl, Some(game));
        let eyes = self.eyes.clone();
        let inner = self.inner.lock().unwrap();
        if !inner.sessions.contains(&ticket.session) {
            return Err(Refusal::SessionOver);
        }
        let g = inner.games.iter().find(|g| g.handle == *game && g.session == ticket.session && g.epoch == ticket.epoch).ok_or(Refusal::NotYours)?;
        let Some(pid) = g.pid.filter(|_| g.still(eyes.as_ref())) else { return Err(Refusal::GameGone) };
        let (osc_in, osc_out) = g.osc.unwrap_or_default();
        let mark = SideMark { session: g.mark.clone(), profile: g.profile(), osc_in, osc_out, pid: g.pid, log: g.log.clone(), query: g.query };
        Ok(Live { pid, seat: g.seat, query: g.query, place: g.place(), mark, private: in_own_instance(g, &inner.instances) })
    }

    fn private(game: &Live) -> Result<(), Refusal> {
        if !game.place.in_world {
            return Err(Refusal::GameGone);
        }
        game.private.then_some(()).ok_or(Refusal::NotPrivate)
    }

    /// Why a 3D picture cannot be taken (or go on, `serial`) in that game now, whatever happened before: where it is, then the
    /// person's choice and their recording.
    fn may_record(&self, ctl: &Controller, game: &Live, serial: Option<u64>) -> Result<(), Refusal> {
        Self::private(game)?;
        if ctl.sides.chosen() == Some(game.pid) {
            return Err(Refusal::ChosenByPerson);
        }
        match serial {
            None if !matches!(ctl.view().capture.state, CaptureState::Idle) => return Err(Refusal::Recording),
            Some(serial) if ctl.recording_number() != serial => return Err(Refusal::Recording),
            _ => {}
        }
        let persons = match ctl.sides.person_target() {
            // The add-on's own on the default profile is followed while the person runs none.
            Some(t) => t.driver != Driver::Main || matches!(game.seat, Seat::Main { .. }) && t.pid != game.pid,
            None => false,
        };
        if persons || !ctl.sides.roster_known() {
            return Err(Refusal::PersonsVrchat);
        }
        Ok(())
    }

    /// The app's camera is on that game: lent to it (`loan`, in its time), or the one the app follows.
    fn routed(ctl: &Controller, game: &Live, loan: Option<u64>) -> Result<(), Refusal> {
        match (game.seat, loan) {
            (Seat::Beside { .. }, Some(id)) if ctl.loan_is(id) && ctl.sides.lent().is_some_and(|m| m.session == game.mark.session) => Ok(()),
            (Seat::Beside { .. }, _) => Err(Refusal::TakenByPerson),
            _ if ctl.sides.target().is_some_and(|t| t.pid == game.pid) => Ok(()),
            _ => Err(Refusal::NotFollowed),
        }
    }

    /// The app follows that very game, in the world the game is in: what it records now is that. (What follows a game is a
    /// moment behind it: after its camera was lent, after it went somewhere.)
    pub(super) fn followed(ctl: &Controller, found: &Found) -> Result<(), Refusal> {
        let Found::Game(game) = found else { return Err(Refusal::NotYours) };
        let app = ctl.view().vrchat.clone();
        let there = app.running && app.pid == Some(game.pid) && app.world.world_id.is_some() && app.world.world_id == game.place.world_id;
        there.then_some(()).ok_or(Refusal::NotFollowed)
    }

    /// Where a start goes, when it may be made now: its launch link (`None`: home).
    fn may_start(&self, ctl: &Shared, ticket: Ticket, start: &Start) -> Result<Option<String>, Refusal> {
        seat_here(ctl.launcher_machine_now().as_mac().is_some(), start.seat)?;
        let link = self.destination(ticket, start)?;
        if matches!(start.seat, Seat::Shared { .. }) {
            // This computer's one start is arbitrated by what runs it.
            Self::one_profile(ctl, games::profile_of(start.seat))?;
            return Ok(link);
        }
        self.look(ctl, None);
        let profile = games::profile_of(start.seat);
        // A VRChat on that profile already, as the app sees them: the person's is theirs, and no account is in two.
        let gone = |pid| self.eyes.identity(pid) == orbiters_booster::vrchat::Identity::Gone;
        let roster = ctl.sides.roster();
        match roster.iter().find(|r| r.profile_known && r.profile == profile && !gone(r.pid)).map(|r| r.driver.clone()) {
            None => {}
            Some(Driver::Person) => return Err(Refusal::PersonsVrchat),
            Some(_) => return Err(Refusal::StartUnderWay),
        }
        if matches!(start.seat, Seat::Main { .. }) && profile == 0 && roster.iter().any(|r| r.driver == Driver::Person && !r.profile_known) {
            return Err(Refusal::PersonsVrchat);
        }
        let eyes = self.eyes.as_ref();
        let here = |g: &Game| g.profile() == profile && std::mem::discriminant(&g.seat) == std::mem::discriminant(&start.seat);
        if self.inner.lock().unwrap().games.iter().any(|g| here(g) && (g.still(eyes) || g.is_starting() || g.session != ticket.session)) {
            return Err(Refusal::StartUnderWay);
        }
        self.room(ctl, None)?;
        Ok(link)
    }

    /// A Mac's shared start carries its private place (the rule Home's starts are held to, `vrchat_launch::way`), which needs a Mac
    /// with one VRChat profile, the one it starts on among them. Where there are several, a private place is delivered after the
    /// start, as an invite a person takes in the game: there is nobody to take an agent's. Elsewhere a start is told apart as it is.
    fn one_profile(ctl: &Shared, profile: u32) -> Result<(), Refusal> {
        let machine = ctl.launcher_machine_now();
        if machine.as_mac().is_some() && ctl.launcher_several(machine.as_ref(), Some(profile)) {
            return Err(Refusal::SeveralProfiles);
        }
        Ok(())
    }

    /// Whether one more VRChat of the add-on's has room (`but`: one that runs and is not counted): those that run count,
    /// whoever still holds a handle of theirs.
    fn room(&self, ctl: &Shared, but: Option<u32>) -> Result<(), Refusal> {
        let eyes = self.eyes.as_ref();
        let limit = Self::limits(ctl).sessions;
        let left: Vec<u32> = ctl.sides.roster().into_iter().filter(|r| r.driver == Driver::Left).map(|r| r.pid).filter(|p| eyes.identity(*p) != orbiters_booster::vrchat::Identity::Gone).collect();
        let mut inner = self.inner.lock().unwrap();
        inner.spawned.retain(|(pid, born)| eyes.identity(*pid) == orbiters_booster::vrchat::Identity::Running(*born));
        let of_games = inner.games.iter().filter(|g| g.still(eyes)).filter_map(|g| g.pid);
        let mut pids: Vec<u32> = inner.spawned.iter().map(|(pid, _)| *pid).chain(left).chain(of_games).filter(|p| Some(*p) != but).collect();
        pids.sort_unstable();
        pids.dedup();
        let starting = inner.games.iter().filter(|g| g.is_starting()).count();
        if pids.len() + starting >= usize::from(limit) {
            return Err(Refusal::Full(limit));
        }
        Ok(())
    }

    /// Where a start goes: its launch link (`None`: home).
    fn destination(&self, ticket: Ticket, start: &Start) -> Result<Option<String>, Refusal> {
        let inner = self.inner.lock().unwrap();
        match &start.to {
            // On the app's own account nothing would tell its VRChat from the person's.
            To::Home => matches!(start.seat, Seat::Beside { .. }).then_some(None).ok_or(Refusal::NotYours),
            To::Made(handle) => inner
                .instances
                .iter()
                .find(|i| i.handle == *handle && i.session == ticket.session && i.epoch == ticket.epoch && i.made.elapsed() < INSTANCE_LASTS)
                .map(|i| Some(super::super::travel::link(&i.world, &i.instance)))
                .ok_or(Refusal::NotYours),
            To::Own { world, instance } => {
                // Strictly private, of the very account the app saw sign in there, in a start of this session's.
                let own = match start.seat {
                    Seat::Beside { profile, .. } => inner.accounts.get(&(ticket, profile)).is_some_and(|(id, _)| private_instance_of(instance, id)),
                    _ => false,
                };
                if !own || !is_world_id(world) || !orbiters_core::vrchat_launch::is_destination(world, instance) {
                    return Err(Refusal::NotYours);
                }
                Ok(Some(super::super::travel::link(world, instance)))
            }
        }
    }

    /// Whether what `started` recorded still runs, as that very process with that very log, and is nobody's now.
    fn may_resume(&self, ctl: &Shared, started: &receipts::Started) -> Result<(), Refusal> {
        seat_here(ctl.launcher_machine_now().as_mac().is_some(), Seat::Beside { profile: started.profile, vr: false })?;
        // Held by a session there is, or marked already: not one that was left.
        let held = self.inner.lock().unwrap().games.iter().any(|g| g.profile() == started.profile && matches!(g.seat, Seat::Beside { .. }) && g.gone.is_none());
        if held || ctl.sides.marks().iter().any(|m| m.profile == started.profile) {
            return Err(Refusal::StartUnderWay);
        }
        if !games::is_the_one(self.eyes.as_ref(), started) {
            return Err(Refusal::GameGone);
        }
        self.room(ctl, Some(started.pid))
    }

    /// Why that picture's files cannot go: what is being written, made or sent, and what is nowhere else.
    fn may_free(&self, ctl: &Shared, member: &str, dir: &Path, everything: bool) -> Result<(), Refusal> {
        let snap = ctl.view();
        if snap.capture.session_dir.as_deref() == Some(dir) && !matches!(snap.capture.state, CaptureState::Idle) {
            return Err(Refusal::Recording);
        }
        if snap.reconstruction.as_ref().is_some_and(|job| job.session_dir == dir) || snap.reconstruct_queue.iter().any(|d| d == dir) {
            return Err(Refusal::Reconstructing);
        }
        let published = self.published_of(ctl, member, dir);
        if matches!(published, PublishSeen::Running { .. } | PublishSeen::RateLimited { .. }) {
            return Err(Refusal::Publishing);
        }
        let made = orbiters_core::reconstruction::read_report(dir).is_some();
        let stats = orbiters_core::bundle::read_manifest(dir).map(|m| m.stats).ok();
        let failed = ctl.reconstruction_failures.lock().unwrap().contains_key(dir);
        let nothing_to_publish = failed || stats.is_some_and(|s| s.frames > 0 && s.keyframes == 0);
        if !everything && !made {
            return Err(Refusal::NotMade);
        }
        if everything && !nothing_to_publish && !matches!(published, PublishSeen::Done { .. }) {
            return Err(Refusal::NotPublished);
        }
        // Its gallery card on Orbiters shows the picture Orbiters keeps of it: never deleted before that is there. Looked at in
        // the records here: nothing is asked of Orbiters, nor given to it.
        if everything && self.library.card_needs(dir) {
            return Err(Refusal::KeptFiles);
        }
        Ok(())
    }

    pub(super) fn published_of(&self, ctl: &Controller, member: &str, dir: &Path) -> PublishSeen {
        let server = server_of(ctl);
        let mine = self.pacer.seen(member, dir);
        if let Some((s, seen)) = &mine {
            if *s == server && !matches!(seen, PublishSeen::Done { .. }) {
                return seen.clone();
            }
        }
        // The upload records of this computer: what was published before, for the add-on or by the person.
        match self.library.published(server, dir) {
            Some(done) => done,
            None => match mine {
                Some((s, seen)) if s == server => seen,
                _ => PublishSeen::None,
            },
        }
    }
}

/// What may be shared of a world: its name, the add-on's own pictures (folder, when, splats), the person's VRChat pictures.
pub(super) struct Offered {
    pub name: String,
    pub captures: Vec<(PathBuf, String, Option<u64>)>,
    pub pictures: Vec<PathBuf>,
}

/// Whether that seat is started on this computer at all: one whose start is shared with Home's (a Mac) has that one only, and
/// no other computer has it.
pub(super) fn seat_here(shared_only: bool, seat: Seat) -> Result<(), Refusal> {
    if matches!(seat, Seat::Shared { .. }) != shared_only {
        return Err(Refusal::NotHere);
    }
    // The main start's profiles are Home's own, one policy for both; a side one's are those that have ports.
    let allowed = match seat {
        Seat::Main { profile, .. } => orbiters_core::vrchat_launch::main_profile(u64::from(profile)).is_some(),
        Seat::Shared { profile } => profile.is_none_or(|p| orbiters_core::vrchat_launch::main_profile(u64::from(p)).is_some()),
        Seat::Beside { profile, .. } => orbiters_core::vrchat_head::ports_of(profile).is_some(),
    };
    allowed.then_some(()).ok_or(Refusal::NotYours)
}

/// Whether the game is, now and arrived, in a private instance that is the add-on's to act in: one the app made for that
/// session, or (a game on its own account) one of that account's. Whatever it travelled to since it was started.
fn in_own_instance(game: &Game, made: &[Instance]) -> bool {
    let place = game.place();
    let (Some(world), Some(instance)) = (&place.world_id, &place.instance) else { return false };
    if !place.in_world || !game.settled() {
        return false;
    }
    let of_made = made.iter().any(|i| i.session == game.session && i.epoch == game.epoch && i.world.eq_ignore_ascii_case(world) && is_that_instance(instance, &i.instance));
    let of_own = matches!(game.seat, Seat::Beside { .. }) && game.account.as_ref().is_some_and(|(id, _)| private_instance_of(instance, id));
    of_made || of_own
}

/// Whether VRChat's log (`seen`) names the private instance `made`: its number and its owner, and strictly private.
pub(super) fn is_that_instance(seen: &str, made: &str) -> bool {
    let number = |i: &str| i.split('~').next().unwrap_or_default().to_ascii_lowercase();
    let owner = made.split('~').find_map(|p| p.strip_prefix("private(")?.strip_suffix(')'));
    number(seen) == number(made) && owner.is_some_and(|owner| private_instance_of(seen, owner))
}

pub(super) fn server_of(ctl: &Controller) -> Server {
    if ctl.with_settings(|s| s.development) {
        Server::Development
    } else {
        Server::Production
    }
}

/// Where something would go, as the person knows it.
pub(super) fn environment_name(server: Server) -> &'static str {
    if server == Server::Development {
        orbiters_i18n::tr("Orbiters' development environment")
    } else {
        "Orbiters" // i18n: not shown (the name is the same in every language)
    }
}

/// How people see a picture in a request: its world's name (else its folder's), and when it was taken.
fn picture_name(record: &receipts::Picture) -> String {
    let name = record.world.as_ref().map(|(_, name)| told(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| told(&record.name));
    format!("{name} ({})", crate::words::local_time_unix(record.at))
}

/// A file (or a picture's folder) as the person finds it: its whole name, told from another of the same name by where it is.
fn item_of(path: &Path) -> Item {
    let plain = |name: &std::ffi::OsStr| super::consent::flat(&name.to_string_lossy()).chars().take(FILE_NAME).collect::<String>();
    let meta = std::fs::metadata(path).ok();
    let at = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    let folder = path.parent().map(|p| super::consent::flat(&p.to_string_lossy())).unwrap_or_default();
    Item { name: path.file_name().map(plain).unwrap_or_default(), folder, bytes: meta.filter(|m| m.is_file()).map_or(0, |m| m.len()), at }
}
