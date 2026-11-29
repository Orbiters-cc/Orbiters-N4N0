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
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_core::shares::{Kind, SharedStatus};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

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
}

/// The loop's own state, for the account it reads for.
#[derive(Default)]
pub(super) struct Inbox {
    identity: Option<String>,
    /// The newest grant known for this account once read: only one newer than it is said to have arrived.
    baseline: Option<u64>,
    read_at: Option<Instant>,
    failures: u32,
    /// The stream said something was shared: read at the next turn.
    asked: bool,
}

impl Inbox {
    /// The account read for now: another one forgets what the last one had.
    fn follow(&mut self, identity: Option<String>) -> bool {
        if self.identity == identity {
            return false;
        }
        *self = Self { identity, ..Self::default() };
        true
    }

    /// How long until the next read: none when asked or due.
    fn due(&self, now: Instant) -> Duration {
        if self.asked {
            return Duration::ZERO;
        }
        let pause = if self.failures == 0 { EVERY } else { EVERY.saturating_mul(1 << self.failures.min(8)).min(AFTER_FAILURES_MOST) };
        self.read_at.map_or(Duration::ZERO, |at| pause.saturating_sub(now.saturating_duration_since(at)))
    }

    /// A read landed: what to show, and what to say of it (a grant newer than any known, or on the first read what waits
    /// unopened).
    fn landed(&mut self, answer: anyhow::Result<SharedStatus>, now: Instant) -> (Option<Status>, Option<String>) {
        self.read_at = Some(now);
        let read = match answer {
            Ok(read) => read,
            Err(e) => {
                self.failures += 1;
                if self.failures == 1 {
                    log_warn!("what is shared with this account could not be read: {e:#}", e = e); // i18n: not shown (a log's line)
                }
                return (None, None);
            }
        };
        self.failures = 0;
        let latest = read.latest.as_ref().map_or(0, |l| l.grant_id);
        let said = match (self.baseline, &read.latest) {
            (Some(known), Some(new)) if new.grant_id > known => Some(arrival(new)),
            // The first read since signing in: what waits unopened is said once.
            (None, _) if read.unseen > 0 => Some(orbiters_i18n::tr_n(
                "{count} thing friends shared with you is waiting in Photos & captures, under Shared with me.",
                "{count} things friends shared with you are waiting in Photos & captures, under Shared with me.",
                read.unseen as u64,
            )),
            _ => None,
        };
        self.baseline = Some(self.baseline.map_or(latest, |b| b.max(latest)));
        let vrchat_user_ids = read.vrchat_user_ids.iter().map(|id| id.to_ascii_lowercase()).collect();
        let latest_item = read.latest.as_ref().map(|l| (l.kind, l.id));
        (Some(Status { linked: Some(read.linked), unseen: read.unseen, latest, vrchat_user_ids, latest_item }), said)
    }
}

/// Which credential a read is for: the server's address and the credential (as the shared 3D view stamps its own).
fn stamp(api: &orbiters_core::account::Api, token: &str) -> String {
    format!("{}\n{token}", api.url(""))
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

pub(super) fn spawn(ctl: Shared) {
    let started = std::thread::Builder::new().name("shared-inbox".into()).spawn(move || {
        let rest = ctl.rest("shared-inbox", |s| (Part::of(&s.account), s.settings.development));
        while !ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
            rest.wait(ctl.shared_inbox_tick());
        }
    });
    started.or_log("a thread could not be started");
}

impl super::Controller {
    /// One turn: how long until the next (never while signed out: the account's change wakes it).
    pub(super) fn shared_inbox_tick(self: &Shared) -> Option<Duration> {
        // The member it reads for: the identity's epoch first, then its credential (an account installed in between has
        // another epoch, and what was read is dropped below).
        let epoch = self.identity_epoch();
        let account = self.account_api();
        let identity = account.as_ref().map(|(api, token)| stamp(api, token));
        let wait = {
            let mut inbox = self.shared_inbox.locked();
            if inbox.follow(identity.clone()) {
                self.update_if(|s| std::mem::take(&mut s.shared_inbox) != Status::default());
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
        self.shared_inbox_landed(epoch, identity, answer)
    }

    /// A read for the member of `epoch` (credential `identity`) came back. Shown and said only while that member is the one
    /// signed in: under their fence (`N4n0::acting`), which an account switch waits for, and only for the credential it
    /// was read with. Otherwise nothing of it is kept: no count, no name of a sender or a world, no notice.
    pub(super) fn shared_inbox_landed(&self, epoch: u64, identity: Option<String>, answer: anyhow::Result<SharedStatus>) -> Option<Duration> {
        let Some(_theirs) = self.n4n0.acting(epoch) else { return Some(Duration::ZERO) };
        if self.account_api().map(|(api, token)| stamp(&api, &token)) != identity {
            return Some(Duration::ZERO);
        }
        let (status, said) = {
            let mut inbox = self.shared_inbox.locked();
            if inbox.identity != identity {
                return Some(Duration::ZERO);
            }
            inbox.landed(answer, Instant::now())
        };
        if let Some(status) = status {
            self.update_if(|s| {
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
        }
    }

    #[test]
    fn a_new_grant_is_said_once_and_the_first_read_says_only_what_waits_unopened() {
        let t = Instant::now();
        let mut inbox = Inbox::default();
        inbox.follow(Some("me".into()));
        assert_eq!(inbox.due(t), Duration::ZERO, "read at once");
        // Nothing waits: nothing said, the newest is known.
        let (shown, said) = inbox.landed(Ok(status(Some((4, Kind::Capture)), 0)), t);
        assert_eq!(shown, Some(Status { linked: Some(true), unseen: 0, latest: 4, vrchat_user_ids: vec!["usr_a".into()], latest_item: Some((Kind::Capture, 12)) }));
        assert_eq!(said, None);
        assert_eq!(inbox.due(t + Duration::from_secs(10)), EVERY - Duration::from_secs(10));
        // Read again with nothing new: nothing said.
        assert_eq!(inbox.landed(Ok(status(Some((4, Kind::Capture)), 0)), t + EVERY).1, None);
        // A friend shared a 3D picture.
        let said = inbox.landed(Ok(status(Some((7, Kind::Capture)), 1)), t + EVERY * 2).1.unwrap();
        assert!(said.contains("Robin") && said.contains("3D picture") && said.contains("Rooftop"), "{said}");
        assert_eq!(inbox.landed(Ok(status(Some((7, Kind::Capture)), 1)), t + EVERY * 3).1, None, "said once");
        // A revoke makes the newest older: nothing said, and the next new one still is.
        assert_eq!(inbox.landed(Ok(status(Some((5, Kind::Capture)), 0)), t + EVERY * 4).1, None);
        assert!(inbox.landed(Ok(status(Some((9, Kind::Picture)), 1)), t + EVERY * 5).1.unwrap().contains("a picture"));
        // Another account: its first read says what waits for it, unopened.
        assert!(inbox.follow(Some("other".into())));
        let said = inbox.landed(Ok(status(Some((3, Kind::Capture)), 1)), t).1.unwrap();
        assert!(said.starts_with("1 thing") && said.contains("Shared with me"), "{said}");
        inbox.follow(Some("third".into()));
        assert!(inbox.landed(Ok(status(Some((3, Kind::Capture)), 4)), t).1.unwrap().starts_with("4 things"));
    }

    #[test]
    fn the_stream_asks_at_once_and_failures_wait_longer_each_time_up_to_a_quarter_hour() {
        let t = Instant::now();
        let mut inbox = Inbox::default();
        inbox.follow(Some("me".into()));
        inbox.landed(Ok(status(None, 0)), t);
        assert!(inbox.due(t) > Duration::ZERO);
        inbox.asked = true;
        assert_eq!(inbox.due(t), Duration::ZERO, "the stream said something came");
        // (The tick clears it as its read goes.)
        inbox.asked = false;
        inbox.landed(Err(anyhow::anyhow!("404")), t);
        assert_eq!(inbox.due(t), EVERY * 2);
        for _ in 0..10 {
            inbox.landed(Err(anyhow::anyhow!("404")), t);
        }
        assert_eq!(inbox.due(t), AFTER_FAILURES_MOST);
        let (shown, _) = inbox.landed(Ok(status(None, 0)), t);
        assert_eq!(shown.unwrap().linked, Some(true));
        assert_eq!(inbox.due(t), EVERY, "back to its pace once it reads");
    }

    #[test]
    fn an_account_with_no_vrchat_link_is_shown_so() {
        let mut inbox = Inbox::default();
        inbox.follow(Some("me".into()));
        let read = SharedStatus { linked: false, ..Default::default() };
        let (shown, said) = inbox.landed(Ok(read), Instant::now());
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

    /// Review H, B4: a read that comes back after another member signed in (or nobody) shows nothing and says nothing: no
    /// count, no sender or world name of the member before. The same read for the member signed in is shown and said.
    #[test]
    fn a_read_that_comes_back_after_the_account_changed_is_dropped() {
        let ctl = super::super::Controller::new(orbiters_core::settings::Settings::default());
        let identity = |ctl: &super::super::Controller| ctl.account_api().map(|(api, token)| stamp(&api, &token));
        ctl.sign_in_for_test("a");
        let (epoch, a) = (ctl.identity_epoch(), identity(&ctl));
        // The tick that sent the read had followed A.
        ctl.shared_inbox.locked().follow(a.clone());
        ctl.shared_inbox.locked().baseline = Some(1);
        // B signs in while A's read is on its way; A's answer lands after.
        ctl.sign_in_for_test("b");
        assert_ne!(ctl.identity_epoch(), epoch);
        ctl.take_notices();
        ctl.shared_inbox_landed(epoch, a.clone(), Ok(status(Some((7, Kind::Capture)), 3)));
        assert_eq!(ctl.view().shared_inbox, Status::default(), "nothing of A shown to B");
        assert!(ctl.take_notices().is_empty(), "nothing of A said to B");
        // Signed out: the same.
        ctl.shared_inbox_landed(ctl.identity_epoch(), a, Ok(status(Some((7, Kind::Capture)), 3)));
        assert!(ctl.take_notices().is_empty());
        // B's own read, for B: shown and said.
        let (epoch, b) = (ctl.identity_epoch(), identity(&ctl));
        ctl.shared_inbox.locked().follow(b.clone());
        ctl.shared_inbox.locked().baseline = Some(1);
        ctl.shared_inbox_landed(epoch, b, Ok(status(Some((7, Kind::Capture)), 3)));
        assert_eq!(ctl.view().shared_inbox.latest, 7);
        assert_eq!(ctl.view().shared_inbox.latest_item, Some((Kind::Capture, 12)));
        assert_eq!(ctl.take_notices().len(), 1);
    }

    /// Review H, an event during a read: what the stream says while a read is on its way asks again after it.
    #[test]
    fn what_the_stream_says_during_a_read_asks_again() {
        let mut inbox = Inbox::default();
        inbox.follow(Some("me".into()));
        inbox.asked = true;
        // (The tick clears `asked` as the read goes; the stream sets it again meanwhile.)
        inbox.landed(Ok(status(None, 0)), Instant::now());
        assert_eq!(inbox.due(Instant::now()), Duration::ZERO, "a landing read does not swallow it");
    }

    #[test]
    fn its_words_are_in_every_language() {
        let latest = status(Some((1, Kind::Capture)), 1).latest.unwrap();
        for language in orbiters_i18n::Language::TRANSLATED {
            let said = orbiters_i18n::in_language(language, || arrival(&latest));
            assert!(!said.contains("shared a 3D picture") && said.contains("Robin"), "{language:?}: {said}");
        }
    }
}
