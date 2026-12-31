//! What friends share with the member reaches them while the app runs (batch 1129, H): Orbiters says so at once on the
//! member's event stream when it is open (`capture_shared`, the stream of N4N0 calls and the shared 3D view), and the app
//! reads what is shared with it (`GET /captures/shared/status`: whether a VRChat account is linked to this Orbiters
//! account at all, the newest grant, how many are not opened) when told, and every [`EVERY`] while signed in, so that a
//! share arrives within a minute whatever is open. A new grant is a notice; Photos & captures follows [`Status`]: it lists
//! the feed again, counts what is not opened on Shared with me, and says plainly when no VRChat account is linked (a share
//! is made to a VRChat account and reaches only the Orbiters account linked to it: contracts `Docs/capture-sharing.md`).
//! Reading it tells Orbiters that the app knows of them: their sender sees them delivered.

use super::rest::Part;
use super::{NoticeKind, Shared};
use orbiters_core::automations_shared;
use orbiters_core::locks::*;
use orbiters_core::shares::{Kind, SharedStatus};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Reads of what is shared with this account: failures said only when they last (batch 1209).
static SHARED_STATUS: super::streak::Quiet = super::streak::Quiet::new("what is shared with this account could not be read"); // i18n: not shown (the log)

/// How often what is shared with the member is read while signed in, with nothing said on the stream.
pub(super) const EVERY: Duration = Duration::from_secs(60);
/// The longest wait after reads that failed (doubling from [`EVERY`]): an Orbiters without the route answers 404.
const AFTER_FAILURES_MOST: Duration = Duration::from_secs(15 * 60);

/// What every window shows of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Whether a VRChat account is linked to this Orbiters account: `None` until read (or signed out).
    pub linked: Option<bool>,
    /// Shared with the member and not opened yet.
    pub unseen: u32,
    /// The newest grant the member holds (0: none): when it changes, something arrived.
    pub latest: u64,
    /// The VRChat accounts linked to this Orbiters account (lower case): shares to another one do not come here.
    #[serde(default)]
    pub vrchat_user_ids: Vec<String>,
    /// The item of the newest grant: Photos & captures makes sure it is in its list once it is said to have arrived.
    #[serde(default)]
    pub latest_item: Option<(Kind, u64)>,
    /// The automations shared with the member (batch 1239): the Automation page follows it.
    #[serde(default)]
    pub automations: Automations,
}

/// What friends shared of their automations: how many are not opened, and the newest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Automations {
    pub unseen: u32,
    pub latest: u64,
    /// The newest, while it is not opened.
    #[serde(default)]
    pub newest: Option<Newest>,
}

/// What arrived, as the page says it: another person's words, only shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Newest {
    pub item: u64,
    pub by: String,
    pub title: String,
}

/// How soon an arrival whose item could not be read yet is looked at again.
const ITEM_AGAIN: Duration = Duration::from_secs(30);
/// The notices said for the identity of now that are remembered (taken back when it changes).
const SAID_MOST: usize = 8;

/// The loop's own state, for the identity it reads for.
#[derive(Default)]
pub(super) struct Inbox {
    /// Whom it reads for ([`Controller::shared_inbox_identity`]): the Orbiters server and credential, and the VRChat
    /// account signed in here.
    identity: Option<String>,
    /// The newest grant known for this identity once read and said: only one newer than it is said to have arrived.
    baseline: Option<u64>,
    /// The same of the automations.
    automations: Option<u64>,
    read_at: Option<Instant>,
    failures: u32,
    /// The stream said something was shared: read at the next turn.
    asked: bool,
    /// An arrival whose item could not be read: looked at again after [`ITEM_AGAIN`].
    item_pending: bool,
    /// What was said for this identity: taken back from every queue and window when it changes.
    said: Vec<String>,
}

/// Whether the item of an arrival could be read before it is said ([`Controller::shared_inbox_tick`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    /// Not asked: no arrival to say.
    Unasked,
    /// It is there: said.
    Found,
    /// Taken back or not readable for good (404, 403): not said, and not asked again.
    Gone,
    /// Not read this time (a timeout, a server error): not said yet, asked again.
    Failed,
}

impl Inbox {
    /// The identity read for now: another one forgets what the last one had, and gives back what was said for it.
    fn follow(&mut self, identity: Option<String>) -> Option<Vec<String>> {
        if self.identity == identity {
            return None;
        }
        let said = std::mem::take(&mut self.said);
        *self = Self { identity, ..Self::default() };
        Some(said)
    }

    /// The grant and item a read would announce (one newer than any said), when it is one.
    fn announces(&self, read: &SharedStatus) -> Option<(Kind, u64)> {
        let (known, new) = (self.baseline?, read.latest.as_ref()?);
        (new.grant_id > known).then_some((new.kind, new.id))
    }

    /// How long until the next read: none when asked or due.
    fn due(&self, now: Instant) -> Duration {
        if self.asked {
            return Duration::ZERO;
        }
        let pause = if self.failures > 0 {
            EVERY.saturating_mul(1 << self.failures.min(8)).min(AFTER_FAILURES_MOST)
        } else if self.item_pending {
            ITEM_AGAIN
        } else {
            EVERY
        };
        self.read_at.map_or(Duration::ZERO, |at| pause.saturating_sub(now.saturating_duration_since(at)))
    }

    /// A read landed (`reach`: whether the item of its arrival could be read): what to show, and what to say of it (a grant
    /// newer than any said, once its item is there; or on the first read what waits unopened).
    fn landed(&mut self, answer: anyhow::Result<SharedStatus>, reach: Reach, now: Instant) -> (Option<Status>, Option<String>) {
        self.read_at = Some(now);
        self.item_pending = false;
        let read = match answer {
            Ok(read) => read,
            Err(e) => {
                self.failures += 1;
                // A 502 while Orbiters' server restarts is said only when it lasts; a refused credential is the account's
                // one path ([`Controller::orbiters_refused`]) (batch 1209).
                if !super::account::refused_credential(&e) {
                    SHARED_STATUS.failed_at(now, &e);
                }
                return (None, None);
            }
        };
        SHARED_STATUS.answered_at(now);
        self.failures = 0;
        let latest = read.latest.as_ref().map_or(0, |l| l.grant_id);
        let said = match (self.baseline, &read.latest) {
            (Some(known), Some(new)) if new.grant_id > known => match reach {
                Reach::Found => Some(arrival(new)),
                // Not readable yet: said once it is (the baseline stays, so the next read announces it again).
                Reach::Failed | Reach::Unasked => {
                    self.item_pending = true;
                    let vrchat_user_ids = read.vrchat_user_ids.iter().map(|id| id.to_ascii_lowercase()).collect();
                    let status = Status { linked: Some(read.linked), unseen: read.unseen, latest, vrchat_user_ids, latest_item: read.latest.as_ref().map(|l| (l.kind, l.id)), ..Default::default() };
                    return (Some(status), None);
                }
                Reach::Gone => None,
            },
            // The first read since signing in: what waits unopened is said once.
            (None, _) if read.unseen > 0 => Some(orbiters_i18n::tr_n(
                "{count} thing friends shared with you is waiting in Photos & captures, under Shared with me.",
                "{count} things friends shared with you are waiting in Photos & captures, under Shared with me.",
                read.unseen as u64,
            )),
            _ => None,
        };
        self.baseline = Some(self.baseline.map_or(latest, |b| b.max(latest)));
        if let Some(message) = &said {
            self.said.push(message.clone());
            let excess = self.said.len().saturating_sub(SAID_MOST);
            self.said.drain(..excess);
        }
        let vrchat_user_ids = read.vrchat_user_ids.iter().map(|id| id.to_ascii_lowercase()).collect();
        let latest_item = read.latest.as_ref().map(|l| (l.kind, l.id));
        (Some(Status { linked: Some(read.linked), unseen: read.unseen, latest, vrchat_user_ids, latest_item, ..Default::default() }), said)
    }

    /// The same of the automations: what to show, and what to say of it.
    fn automations_landed(&mut self, read: &automations_shared::Status) -> (Automations, Option<String>) {
        let latest = read.latest.as_ref().map_or(0, |l| l.grant_id);
        let said = match (self.automations, &read.latest) {
            (Some(known), Some(new)) if new.grant_id > known => Some(automation_arrival(new)),
            (None, _) if read.unseen > 0 => Some(orbiters_i18n::tr_n(
                "{count} automation friends shared with you is waiting in Automation.",
                "{count} automations friends shared with you are waiting in Automation.",
                read.unseen as u64,
            )),
            _ => None,
        };
        self.automations = Some(self.automations.map_or(latest, |b| b.max(latest)));
        self.said.extend(said.clone());
        let excess = self.said.len().saturating_sub(SAID_MOST);
        self.said.drain(..excess);
        let newest = read.latest.as_ref().filter(|_| read.unseen > 0).map(|l| Newest { item: l.id, by: sent_by(l), title: l.title.trim().into() });
        (Automations { unseen: read.unseen, latest, newest }, said)
    }
}

/// Whom a read is for: the server's address (the environment), the credential, and the VRChat account signed in here.
fn stamp(api: &orbiters_core::account::Api, token: &str, vrchat: Option<&str>) -> String {
    format!("{}\n{token}\n{}", api.url(""), vrchat.unwrap_or_default())
}

/// "Alex shared a 3D picture of Rooftop with you." Their names are other people's words: only shown.
fn arrival(latest: &orbiters_core::shares::SharedLatest) -> String {
    let name = latest.from.as_ref().and_then(|f| f.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| tr("Someone").to_string());
    let world = latest.world.as_ref().map(|w| w.name.clone()).filter(|w| !w.trim().is_empty());
    match (latest.kind, world) {
        (Kind::Capture, Some(world)) => tr!("{name} shared a 3D picture of {world} with you. It's in Photos & captures, under Shared with me.", name = name, world = world),
        (Kind::Picture, Some(world)) => tr!("{name} shared a picture of {world} with you. It's in Photos & captures, under Shared with me.", name = name, world = world),
        (Kind::Capture, None) => tr!("{name} shared a 3D picture with you. It's in Photos & captures, under Shared with me.", name = name),
        (Kind::Picture, None) => tr!("{name} shared a picture with you. It's in Photos & captures, under Shared with me.", name = name),
    }
}

fn sent_by(latest: &automations_shared::Latest) -> String {
    latest.from.as_ref().and_then(|f| f.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| tr("Someone").to_string())
}

fn automation_arrival(latest: &automations_shared::Latest) -> String {
    let name = sent_by(latest);
    match latest.title.trim() {
        "" => tr!("{name} shared an automation with you. It's in Automation.", name = name),
        title => tr!("{name} shared the automation “{title}” with you. It's in Automation.", name = name, title = title),
    }
}

pub(super) fn spawn(ctl: Shared) {
    ctl.schedule(
        super::scheduler::Lane::Io,
        "shared-inbox",
        |s| (Part::of(&s.account), s.settings.development, vrchat_of(s)),
        |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                return super::scheduler::Step::Done;
            }
            super::scheduler::Step::Wait(ctl.shared_inbox_tick())
        },
    );
}

/// The VRChat account signed in here, as the snapshot knows it (the session's, or the one it waits for).
fn vrchat_of(s: &crate::state::Snapshot) -> Option<String> {
    let login = &s.vrchat_login;
    login.user.as_ref().or(login.known.as_ref()).map(|u| u.id.to_ascii_lowercase())
}

/// Whether `e` is Orbiters saying the item is not there for this member, for good.
fn gone(e: &anyhow::Error) -> bool {
    e.downcast_ref::<orbiters_core::account::ApiError>().is_some_and(|a| matches!(a.status, 403 | 404 | 410))
}

/// The automations come in the same answer. An Orbiters from before says nothing of them there: it is asked for them once the first is
/// answered (one that is away is asked no second time).
fn automations_of(read: &SharedStatus, api: &orbiters_core::account::Api, token: &str) -> Option<automations_shared::Status> {
    read.automation.clone().or_else(|| api.automations_status(token).ok())
}

impl super::Controller {
    /// Whom the inbox reads for now, with the credential to read with: the Orbiters account of the environment selected now
    /// (`account_api_for`: none just after a switch, before that environment's account is read), and the VRChat account
    /// signed in here. Any of the three changing is another identity.
    fn shared_inbox_identity(&self) -> (Option<String>, Option<(orbiters_core::account::Api, String)>) {
        let (account, _) = self.account_api_for();
        let vrchat = vrchat_of(&self.view());
        (account.as_ref().map(|(api, token)| stamp(api, token, vrchat.as_deref())), account)
    }

    /// Nothing of an identity before stays: when the identity of now is not the one the inbox read for, what it showed
    /// goes, and what it said is taken back from the queue and from every window. Run where the identity changes (an account
    /// installed, the environment switched), by the inbox's own loop (the VRChat account), and before a window that links
    /// shows anything.
    pub(super) fn shared_inbox_prune(&self) {
        let (identity, _) = self.shared_inbox_identity();
        let said = self.shared_inbox.locked().follow(identity);
        if let Some(said) = said {
            self.update_if(|s| std::mem::take(&mut s.shared_inbox) != Status::default());
            self.retract_notices(said);
        }
    }

    /// One turn: how long until the next (never while signed out: the account's change wakes it).
    pub(super) fn shared_inbox_tick(self: &Shared) -> Option<Duration> {
        // Whom it reads for: the identity's epoch first, then its identity (one installed in between has another epoch,
        // and what was read is dropped below).
        let epoch = self.identity_epoch();
        self.shared_inbox_prune();
        let (identity, account) = self.shared_inbox_identity();
        let wait = {
            let inbox = self.shared_inbox.locked();
            if inbox.identity != identity {
                // Changed again since the prune: the next turn follows it.
                return Some(Duration::ZERO);
            }
            inbox.due(Instant::now())
        };
        let (api, token) = account?;
        if !wait.is_zero() {
            return Some(wait);
        }
        // What the stream says from here on asks again, even while this read is on its way.
        self.shared_inbox.locked().asked = false;
        let answer = api.shared_status(&token);
        if let Err(e) = &answer {
            self.orbiters_refused(e, &token);
        }
        // An arrival is said only once its item can be read (Photos & captures then has it in its list).
        let wants = answer.as_ref().ok().and_then(|read| self.shared_inbox.locked().announces(read));
        let reach = match wants {
            None => Reach::Unasked,
            Some((kind, id)) => match api.capture_item(&token, kind, id) {
                Ok(item) if !item.mine => Reach::Found,
                Ok(_) => Reach::Gone,
                Err(e) if gone(&e) => Reach::Gone,
                Err(_) => Reach::Failed,
            },
        };
        let automations = answer.as_ref().ok().and_then(|read| automations_of(read, &api, &token));
        let wait = self.shared_inbox_landed(epoch, identity.clone(), answer, reach);
        if let Some(read) = automations {
            self.shared_automations_landed(epoch, identity, &read);
        }
        wait
    }

    /// [`Controller::shared_inbox_landed`] for the automations.
    fn shared_automations_landed(&self, epoch: u64, identity: Option<String>, read: &automations_shared::Status) {
        let Some(_theirs) = self.n4n0.acting(epoch) else { return };
        if self.shared_inbox_identity().0 != identity {
            return;
        }
        let (shown, said) = {
            let mut inbox = self.shared_inbox.locked();
            if inbox.identity != identity {
                return;
            }
            inbox.automations_landed(read)
        };
        self.update_if(|s| std::mem::replace(&mut s.shared_inbox.automations, shown.clone()) != shown);
        if let Some(message) = said {
            self.notify(NoticeKind::Info, message);
        }
    }

    /// A read for the member of `epoch` (identity `identity`) came back. Shown and said only while that member is the one
    /// signed in: under their fence (`N4n0::acting`), which an account switch waits for, and only while the identity of
    /// now (the environment, the credential, the VRChat account) is the one it was read for. Otherwise nothing of it is
    /// kept: no count, no name of a sender or a world, no notice.
    pub(super) fn shared_inbox_landed(&self, epoch: u64, identity: Option<String>, answer: anyhow::Result<SharedStatus>, reach: Reach) -> Option<Duration> {
        let Some(_theirs) = self.n4n0.acting(epoch) else { return Some(Duration::ZERO) };
        if self.shared_inbox_identity().0 != identity {
            return Some(Duration::ZERO);
        }
        let (status, said) = {
            let mut inbox = self.shared_inbox.locked();
            if inbox.identity != identity {
                return Some(Duration::ZERO);
            }
            inbox.landed(answer, reach, Instant::now())
        };
        if let Some(mut status) = status {
            self.update_if(|s| {
                status.automations = s.shared_inbox.automations.clone();
                let changed = s.shared_inbox != status;
                s.shared_inbox = status;
                changed
            });
        }
        if let Some(message) = said {
            self.notify(NoticeKind::Info, message);
        }
        Some(self.shared_inbox.locked().due(Instant::now()))
    }

    /// Orbiters said on the stream that something was shared with the member: read at once.
    pub(super) fn shared_inbox_told(&self) {
        self.shared_inbox.locked().asked = true;
        self.rests.wake("shared-inbox");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::shares::{Sender, SharedLatest, WorldRef};

    fn status(latest: Option<(u64, Kind)>, unseen: u32) -> SharedStatus {
        SharedStatus {
            linked: true,
            vrchat_user_ids: vec!["usr_a".into()],
            latest: latest.map(|(grant_id, kind)| SharedLatest {
                grant_id,
                kind,
                id: 12,
                at: String::new(),
                from: Some(Sender { id: 1, name: Some("Robin".into()) }),
                world: Some(WorldRef { id: "wrld_a".into(), name: "Rooftop".into() }),
            }),
            unseen,
            automation: None,
        }
    }

    /// One question a minute where Orbiters answers both in it; one from before is asked for the automations as well.
    #[test]
    fn the_automations_are_asked_for_only_where_the_answer_leaves_them_out() {
        let asked = |first: &str| {
            let answers = vec![("GET /captures/shared/status?kind=automation", 200, r#"{"unseen":2}"#.to_string()), ("GET /captures/shared/status", 200, first.to_string())];
            let (api, seen) = super::super::shares::tests::stand_in(answers);
            let read = api.shared_status("token").unwrap();
            let unseen = automations_of(&read, &api, "token").unwrap().unseen;
            let requests = seen.locked().len();
            (unseen, requests)
        };
        assert_eq!(asked(r#"{"linked":true,"unseen":0,"automation":{"unseen":3}}"#), (3, 1));
        assert_eq!(asked(r#"{"linked":true,"unseen":0}"#), (2, 2));
    }

    /// The identity of now, as the inbox stamps it.
    fn identity(ctl: &super::super::Controller) -> Option<String> {
        ctl.shared_inbox_identity().0
    }

    /// A Robin notice in `notices`.
    fn robin(notices: &[super::super::Notice]) -> bool {
        notices.iter().any(|n| matches!(n, super::super::Notice::Toast { message, .. } if message.contains("Robin")))
    }

    #[test]
    fn a_new_grant_is_said_once_and_the_first_read_says_only_what_waits_unopened() {
        let t = Instant::now();
        let mut inbox = Inbox::default();
        inbox.follow(Some("me".into()));
        assert_eq!(inbox.due(t), Duration::ZERO, "read at once");
        // Nothing waits: nothing said, the newest is known.
        let (shown, said) = inbox.landed(Ok(status(Some((4, Kind::Capture)), 0)), Reach::Unasked, t);
        assert_eq!(shown, Some(Status { linked: Some(true), unseen: 0, latest: 4, vrchat_user_ids: vec!["usr_a".into()], latest_item: Some((Kind::Capture, 12)), ..Default::default() }));
        assert_eq!(said, None);
        assert_eq!(inbox.due(t + Duration::from_secs(10)), EVERY - Duration::from_secs(10));
        // Read again with nothing new: nothing said, nothing to look at.
        assert_eq!(inbox.announces(&status(Some((4, Kind::Capture)), 0)), None);
        assert_eq!(inbox.landed(Ok(status(Some((4, Kind::Capture)), 0)), Reach::Unasked, t + EVERY).1, None);
        // A friend shared a 3D picture, its item there.
        assert_eq!(inbox.announces(&status(Some((7, Kind::Capture)), 1)), Some((Kind::Capture, 12)));
        let said = inbox.landed(Ok(status(Some((7, Kind::Capture)), 1)), Reach::Found, t + EVERY * 2).1.unwrap();
        assert!(said.contains("Robin") && said.contains("3D picture") && said.contains("Rooftop"), "{said}");
        assert_eq!(inbox.landed(Ok(status(Some((7, Kind::Capture)), 1)), Reach::Unasked, t + EVERY * 3).1, None, "said once");
        // A revoke makes the newest older: nothing said, and the next new one still is.
        assert_eq!(inbox.landed(Ok(status(Some((5, Kind::Capture)), 0)), Reach::Unasked, t + EVERY * 4).1, None);
        assert!(inbox.landed(Ok(status(Some((9, Kind::Picture)), 1)), Reach::Found, t + EVERY * 5).1.unwrap().contains("a picture"));
        // Another account: its first read says what waits for it, unopened.
        assert!(inbox.follow(Some("other".into())).is_some());
        let said = inbox.landed(Ok(status(Some((3, Kind::Capture)), 1)), Reach::Unasked, t).1.unwrap();
        assert!(said.starts_with("1 thing") && said.contains("Shared with me"), "{said}");
        inbox.follow(Some("third".into()));
        assert!(inbox.landed(Ok(status(Some((3, Kind::Capture)), 4)), Reach::Unasked, t).1.unwrap().starts_with("4 things"));
    }

    /// Verification of round 1, C: an arrival is said only once its item can be read; not readable yet, it is looked at
    /// again in a while (the grant not taken as said); gone for good, it is never said.
    #[test]
    fn an_arrival_is_said_only_once_its_item_can_be_read() {
        let t = Instant::now();
        let mut inbox = Inbox::default();
        inbox.follow(Some("me".into()));
        inbox.landed(Ok(status(Some((4, Kind::Capture)), 0)), Reach::Unasked, t);
        let (shown, said) = inbox.landed(Ok(status(Some((7, Kind::Capture)), 1)), Reach::Failed, t);
        assert_eq!(said, None, "not said before its item can be read");
        assert_eq!(shown.unwrap().latest, 7, "Photos & captures still hears of it");
        assert_eq!(inbox.due(t), ITEM_AGAIN, "looked at again soon");
        assert_eq!(inbox.announces(&status(Some((7, Kind::Capture)), 1)), Some((Kind::Capture, 12)), "still to announce");
        let said = inbox.landed(Ok(status(Some((7, Kind::Capture)), 1)), Reach::Found, t + ITEM_AGAIN).1;
        assert!(said.is_some_and(|s| s.contains("Robin")));
        assert_eq!(inbox.due(t + ITEM_AGAIN), EVERY);
        // Taken back before it could be read: never said, not asked again.
        let (_, said) = inbox.landed(Ok(status(Some((8, Kind::Capture)), 1)), Reach::Gone, t);
        assert_eq!(said, None);
        assert_eq!(inbox.announces(&status(Some((8, Kind::Capture)), 1)), None);
    }

    #[test]
    fn the_stream_asks_at_once_and_failures_wait_longer_each_time_up_to_a_quarter_hour() {
        let t = Instant::now();
        let mut inbox = Inbox::default();
        inbox.follow(Some("me".into()));
        inbox.landed(Ok(status(None, 0)), Reach::Unasked, t);
        assert!(inbox.due(t) > Duration::ZERO);
        inbox.asked = true;
        assert_eq!(inbox.due(t), Duration::ZERO, "the stream said something came");
        // (The tick clears it as its read goes.)
        inbox.asked = false;
        inbox.landed(Err(anyhow::anyhow!("404")), Reach::Unasked, t);
        assert_eq!(inbox.due(t), EVERY * 2);
        for _ in 0..10 {
            inbox.landed(Err(anyhow::anyhow!("404")), Reach::Unasked, t);
        }
        assert_eq!(inbox.due(t), AFTER_FAILURES_MOST);
        let (shown, _) = inbox.landed(Ok(status(None, 0)), Reach::Unasked, t);
        assert_eq!(shown.unwrap().linked, Some(true));
        assert_eq!(inbox.due(t), EVERY, "back to its pace once it reads");
    }

    #[test]
    fn an_account_with_no_vrchat_link_is_shown_so() {
        let mut inbox = Inbox::default();
        inbox.follow(Some("me".into()));
        let read = SharedStatus { linked: false, ..Default::default() };
        let (shown, said) = inbox.landed(Ok(read), Reach::Unasked, Instant::now());
        assert_eq!(shown, Some(Status { linked: Some(false), ..Default::default() }));
        assert_eq!(said, None);
    }

    #[test]
    fn a_told_share_wakes_the_loop_and_signing_out_clears_what_shows() {
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        let rest = ctl.rest("shared-inbox", |s| Part::of(&s.account));
        ctl.update(|s| s.shared_inbox = Status { linked: Some(false), unseen: 2, latest: 9, ..Default::default() });
        ctl.shared_inbox.locked().identity = Some("before".into());
        ctl.shared_inbox_told();
        assert!(rest.wait(Some(Duration::ZERO)), "woken");
        assert!(ctl.shared_inbox.locked().asked);
        // Nobody signed in in this test: the next turn forgets the account before and shows nothing of it.
        assert_eq!(ctl.shared_inbox_tick(), None);
        assert_eq!(ctl.view().shared_inbox, Status::default());
        assert!(!ctl.shared_inbox.locked().asked);
    }

    /// What friends shared of their automations is said once, and shown beside the captures without either taking the other's place.
    #[test]
    fn a_shared_automation_is_said_and_shown_beside_the_captures() {
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        ctl.sign_in_for_test("a");
        let (epoch, a) = (ctl.identity_epoch(), identity(&ctl));
        ctl.shared_inbox.locked().follow(a.clone());
        ctl.take_notices();
        let read = |grant_id: u64, unseen: u32| automations_shared::Status {
            latest: Some(automations_shared::Latest { grant_id, id: 3, from: Some(Sender { id: 1, name: Some("Robin".into()) }), title: "Karaoke night".into(), ..Default::default() }),
            unseen,
        };
        ctl.shared_automations_landed(epoch, a.clone(), &read(4, 0));
        assert!(ctl.take_notices().is_empty(), "nothing new");
        ctl.shared_automations_landed(epoch, a.clone(), &read(5, 1));
        ctl.shared_automations_landed(epoch, a.clone(), &read(5, 1));
        let said = ctl.take_notices();
        assert_eq!(said.len(), 1, "said once");
        ctl.shared_inbox_landed(epoch, a.clone(), Ok(status(Some((7, Kind::Capture)), 3)), Reach::Unasked);
        let shown = ctl.view().shared_inbox.automations.clone();
        assert_eq!((shown.unseen, shown.latest, shown.newest.is_some()), (1, 5, true));
        assert_eq!(ctl.view().shared_inbox.unseen, 3);
        ctl.shared_automations_landed(epoch, Some("someone else".into()), &read(9, 4));
        assert_eq!(ctl.view().shared_inbox.automations.latest, 5, "another member's");
    }

    /// Review H, B4: a read that comes back after another member signed in (or nobody) shows nothing and says nothing: no
    /// count, no sender or world name of the member before. The same read for the member signed in is shown and said.
    #[test]
    fn a_read_that_comes_back_after_the_account_changed_is_dropped() {
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        ctl.sign_in_for_test("a");
        let (epoch, a) = (ctl.identity_epoch(), identity(&ctl));
        // The tick that sent the read had followed A.
        ctl.shared_inbox.locked().follow(a.clone());
        ctl.shared_inbox.locked().baseline = Some(1);
        // B signs in while A's read is on its way; A's answer lands after.
        ctl.sign_in_for_test("b");
        assert_ne!(ctl.identity_epoch(), epoch);
        ctl.take_notices();
        ctl.shared_inbox_landed(epoch, a.clone(), Ok(status(Some((7, Kind::Capture)), 3)), Reach::Found);
        assert_eq!(ctl.view().shared_inbox, Status::default(), "nothing of A shown to B");
        assert!(ctl.take_notices().is_empty(), "nothing of A said to B");
        // B's own read, for B: shown and said.
        let (epoch, b) = (ctl.identity_epoch(), identity(&ctl));
        ctl.shared_inbox.locked().follow(b.clone());
        ctl.shared_inbox.locked().baseline = Some(1);
        ctl.shared_inbox_landed(epoch, b, Ok(status(Some((7, Kind::Capture)), 3)), Reach::Found);
        assert_eq!(ctl.view().shared_inbox.latest, 7);
        assert_eq!(ctl.view().shared_inbox.latest_item, Some((Kind::Capture, 12)));
        assert_eq!(ctl.take_notices().len(), 1);
    }

    /// Verification of round 1, D (the verifier's case): the environment is switched (published before the account of the
    /// environment before is let go) while a read is on its way; it lands in between and is dropped.
    #[test]
    fn a_read_that_lands_between_an_environment_switch_and_its_account_reset_is_dropped() {
        use orbiters_core::account::Server;
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        ctl.sign_in_for_test("test-a");
        let (epoch, a) = (ctl.identity_epoch(), identity(&ctl));
        ctl.shared_inbox.locked().follow(a.clone());
        ctl.shared_inbox.locked().baseline = Some(1);
        ctl.take_notices();
        // The window `apply_settings` leaves: the environment selected is no longer the one the installed account was read
        // for, its account not reset yet. (Modelled on the account, not by switching this process's environment, which
        // every test's `Controller::new` sets too.)
        let other = if Server::current() == Server::Development { Server::Production } else { Server::Development };
        ctl.account_runtime.locked().read = Some((other, None));
        ctl.shared_inbox_landed(epoch, a, Ok(status(Some((7, Kind::Capture)), 3)), Reach::Found);
        assert_eq!(ctl.view().shared_inbox.latest, 0, "the other environment's grant is not shown");
        assert!(!robin(&ctl.take_notices()), "nor said");
    }

    /// Verification of round 1, D (the verifier's case): A's notice, queued while no window showed it, never reaches B's
    /// window: A signs out, B signs in, a window links.
    #[test]
    fn a_notice_queued_for_one_member_never_reaches_the_next_ones_window() {
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        ctl.sign_in_for_test("a");
        let a = identity(&ctl);
        ctl.shared_inbox.locked().follow(a.clone());
        ctl.shared_inbox.locked().baseline = Some(1);
        ctl.shared_inbox_landed(ctl.identity_epoch(), a, Ok(status(Some((7, Kind::Capture)), 3)), Reach::Found);
        ctl.sign_out_with(orbiters_core::account::Server::current(), || Ok(())).unwrap();
        ctl.sign_in_for_test("b");
        let window = crate::mailbox::Mailbox::new(true);
        ctl.subscribe(window.clone());
        let (messages, _) = window.take().unwrap();
        assert!(
            !messages.iter().any(|v| matches!(v, crate::ipc::ToClient::Notice { notice: super::super::Notice::Toast { message, .. } } if message.contains("Robin"))),
            "B's window received A's notice"
        );
        assert!(!robin(&ctl.take_notices()), "nor kept for later");
    }

    /// Verification of round 1, D: another VRChat account signed in here is another identity: what was said and shown for
    /// the one before goes before a window shows anything, and a read for it that lands after is dropped.
    #[test]
    fn another_vrchat_account_signed_in_here_is_another_identity() {
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        let vrchat = |id: &str| orbiters_core::vrchat_api::User { id: id.into(), display_name: id.into(), ..Default::default() };
        ctl.sign_in_for_test("a");
        ctl.update(|s| s.vrchat_login.user = Some(vrchat("usr_one")));
        let (epoch, one) = (ctl.identity_epoch(), identity(&ctl));
        ctl.shared_inbox.locked().follow(one.clone());
        ctl.shared_inbox.locked().baseline = Some(1);
        ctl.shared_inbox_landed(epoch, one.clone(), Ok(status(Some((7, Kind::Capture)), 3)), Reach::Found);
        assert_eq!(ctl.view().shared_inbox.latest, 7);
        ctl.update(|s| s.vrchat_login.user = Some(vrchat("usr_two")));
        assert_ne!(identity(&ctl), one);
        let window = crate::mailbox::Mailbox::new(true);
        ctl.subscribe(window.clone());
        let (messages, _) = window.take().unwrap();
        assert!(!messages.iter().any(|v| matches!(v, crate::ipc::ToClient::Notice { notice: super::super::Notice::Toast { message, .. } } if message.contains("Robin"))));
        assert_eq!(ctl.view().shared_inbox, Status::default(), "nothing of the VRChat account before shows");
        ctl.shared_inbox_landed(epoch, one, Ok(status(Some((8, Kind::Capture)), 3)), Reach::Found);
        assert_eq!(ctl.view().shared_inbox, Status::default(), "a read for it that lands after is dropped");
    }

    /// Review H, an event during a read: what the stream says while a read is on its way asks again after it.
    #[test]
    fn what_the_stream_says_during_a_read_asks_again() {
        let mut inbox = Inbox::default();
        inbox.follow(Some("me".into()));
        inbox.asked = true;
        // (The tick clears `asked` as the read goes; the stream sets it again meanwhile.)
        inbox.landed(Ok(status(None, 0)), Reach::Unasked, Instant::now());
        assert_eq!(inbox.due(Instant::now()), Duration::ZERO, "a landing read does not swallow it");
    }
}
