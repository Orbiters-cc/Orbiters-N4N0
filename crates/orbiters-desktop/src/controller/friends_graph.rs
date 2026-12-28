//! The friends' graph in the service (batch 1260, `orbiters_core::friend_graph`): reads who of the account's friends knows whom while
//! the window has the graph open, and hands the window what is known.
//!
//! - The window says every few seconds that the graph is open ([`Request::FriendGraph`]); without its word for [`OPEN_FOR`], or once it
//!   says it closed, nothing is asked any more. One request at a time, through N4N0's one VRChat client, at the reader's pace.
//! - What is read is kept in the account's own folder (`vrchat_store`), which goes with a sign-out. Used through another of the person's
//!   devices, it is kept in memory only, like everything read there.
//! - Nothing of it leaves the computer, and the log has how many, never who.
use super::*;
use orbiters_core::friend_graph::{Access, Answer, Input, Kept, Reader, Turn, BUDGET};
use orbiters_core::group_explore::{self as gx, Doing, Pause};
use orbiters_core::vrchat_store::{kind, Change, ONLY};

/// The graph counts as open this long after the window last said so.
const OPEN_FOR: Duration = Duration::from_secs(15);
/// A request waits this long for the client at most.
const WAIT: Duration = Duration::from_secs(20);
/// Whether the account itself shares its friends in common is asked again after this long, at an opening.
const SHARES_AGAIN: Duration = Duration::from_secs(600);
/// The read's name in the log.
pub(super) const WHAT: &str = "friends in common"; // i18n: not shown (the log)

/// What the service has of the graph, for one account at a time.
#[derive(Default)]
pub(super) struct Watch {
    reader: Reader,
    /// When the window last said that it is open.
    open: Option<Instant>,
    /// When the account's own setting was read.
    shares: Option<Instant>,
    /// Seconds with each friend, from this computer's history.
    together: Option<HashMap<String, i64>>,
}

impl Watch {
    /// Whether the window has the graph up: it asks VRChat about one friend after the other then.
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some_and(|at| at.elapsed() < OPEN_FOR)
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Whose the graph is: the account for good, not the sign-in.
fn whose(scope: &Scope) -> Option<String> {
    scope.lasting().map(|l| format!("{l:?}")) // i18n: not shown (a key)
}

fn answer_of(read: Result<Vec<String>, Failure>) -> Answer {
    match read {
        Ok(ids) => {
            let full = ids.len() >= orbiters_core::vrchat_api::MUTUALS_PAGE;
            Answer::Page(ids, full)
        }
        Err(Failure::Api(GroupFailure::Forbidden | GroupFailure::NotFound)) => Answer::Refused,
        Err(Failure::Api(GroupFailure::NotThrough)) => Answer::OlderThere,
        Err(Failure::Api(GroupFailure::RateLimited(s))) => Answer::Stop(Pause::RateLimited, s as i64),
        Err(Failure::TimedOut) => Answer::Busy,
        Err(f) => Answer::Stop(explore::pause_of(f), 0),
    }
}

impl Controller {
    pub(in crate::controller) fn start_friends_graph(self: &super::super::Shared) {
        if cfg!(test) {
            return;
        }
        self.schedule_with(super::super::scheduler::Lane::Io, "friends-graph", |s| s.vrchat_login.presence(), false, move |ctl| {
            if ctl.quitting.load(Ordering::Relaxed) {
                return super::super::scheduler::Step::Done;
            }
            super::super::scheduler::Step::Wait(ctl.friends_graph_step(now()).map(|s| Duration::from_secs(s.clamp(1, 60) as u64)))
        });
    }

    /// The friends on the list of whoever is signed in, when it is their list.
    fn friends_now(&self, user: &str) -> Vec<String> {
        let view = self.view();
        if view.launcher.verified_for.as_ref().and_then(|v| v.user.as_deref()) == Some(user) { view.launcher.friends.iter().map(|f| f.id.clone()).collect() } else { Vec::new() }
    }

    /// The window's graph is `open` (said again every few seconds), or closed: what is known now.
    pub(super) fn friend_graph(&self, scope: &Scope, open: bool) -> Result<Input, Failure> {
        let (user, whose) = (scope_user(scope)?, whose(scope).ok_or(Failure::SignedOut)?);
        let friends = self.friends_now(&user);
        let known = self.groups.locked().friends.reader.is_of(&whose);
        if !known {
            // (Read before the lock is taken: the store has its own.)
            let kept = scope.account().and_then(|a| {
                self.kept_with(&a, |s| {
                    let all = s.all::<Kept>(kind::FRIEND_MUTUALS).into_iter().map(|(id, r)| (id, r.at, r.value)).collect::<Vec<_>>();
                    (all, s.get::<i64>(kind::MUTUALS_WAIT, ONLY).map_or(0, |r| r.value))
                })
            });
            let (kept, until) = kept.unwrap_or_default();
            // (A clock put back does not make it wait for ever.)
            let until = until.min(now() + 86_400);
            self.groups.locked().friends = Watch { reader: Reader::of(&whose, kept, until), ..Default::default() };
        }
        let input = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            let opens = open && watch.open.is_none_or(|at| at.elapsed() >= OPEN_FOR);
            watch.open = open.then(Instant::now);
            if opens && (watch.reader.shut() || watch.shares.is_none_or(|at| at.elapsed() >= SHARES_AGAIN)) {
                // Asked anew: it, or the other device's N4N0, may have changed since.
                watch.shares = None;
                watch.reader.access(Access::Open);
            }
            watch.reader.input(&whose, &friends, now())
        };
        self.rests.wake("friends-graph");
        Ok(input)
    }

    /// One look of the reader: a request to VRChat at most. Seconds until the next; `None`: asleep until the graph opens.
    pub(super) fn friends_graph_step(&self, now: i64) -> Option<i64> {
        let view = self.view();
        let scope = Scope::of(&view);
        if view.vrchat_login.presence() != Presence::SignedIn || !self.groups_live(&scope) {
            // Nothing of an account stays once it is not the one signed in.
            self.groups.locked().friends = Watch::default();
            return None;
        }
        let (Some(whose), Ok(user)) = (whose(&scope), scope_user(&scope)) else { return None };
        let friends = self.friends_now(&user);
        let (first, together) = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            if !watch.reader.is_of(&whose) {
                return None;
            }
            if watch.open.is_none_or(|at| at.elapsed() >= OPEN_FOR) {
                watch.reader.stands(Doing::Off);
                return None;
            }
            (watch.shares.is_none(), watch.together.is_none())
        };
        if together {
            let known = explore::history(&user).0;
            self.groups.locked().friends.together = Some(known);
        }
        let turn = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            let order = gx::order(&friends, watch.together.as_ref().unwrap_or(&HashMap::new()));
            watch.reader.turn(&order, now)
        };
        let (friend, offset) = match turn {
            Turn::Ask { friend, offset } => (friend, offset),
            Turn::Wait(s) => return Some(s),
            Turn::Done => return Some(60),
        };
        let deadline = Instant::now() + WAIT;
        if first {
            // Whoever does not take part in it is shown nobody's: one request says so, not a refusal a friend.
            let shares = self.groups_read_until(&scope, deadline, WHAT, |c| c.shares_connections());
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            if watch.reader.is_of(&whose) {
                match shares {
                    Ok(on) => {
                        watch.shares = Some(Instant::now());
                        watch.reader.asked(now);
                        watch.reader.access(if on { Access::Open } else { Access::OwnOff });
                    }
                    Err(f) => drop(watch.reader.took("", if f == Failure::TimedOut { Answer::Busy } else { answer_of(Err(f)) }, now)),
                }
            }
            return Some(BUDGET.every);
        }
        let turn = self.kept_turn();
        let answer = answer_of(self.groups_read_until(&scope, deadline, WHAT, |c| c.mutual_friends(&friend, offset)));
        // Answered for someone who is not signed in any more: it is dropped.
        if !self.groups_live(&scope) {
            return Some(1);
        }
        let (kept, until) = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            if !watch.reader.is_of(&whose) {
                return Some(1);
            }
            let before = watch.reader.until();
            let kept = watch.reader.took(&friend, answer, now);
            (kept, Some(watch.reader.until()).filter(|u| *u != before))
        };
        if let Some(account) = scope.account().filter(|_| scope.keeps() && self.kept_turn() == turn) {
            let mut changes: Vec<Change> = kept.and_then(|k| Change::put(kind::FRIEND_MUTUALS, &friend, now, "friends in common", &k)).into_iter().collect(); // i18n: not shown (a record's words)
            changes.extend(until.and_then(|u| Change::put(kind::MUTUALS_WAIT, ONLY, now, "friends in common", &u))); // i18n: not shown (a record's words)
            if !changes.is_empty() {
                self.kept_with(&account, |s| s.write(&changes));
            }
        }
        Some(BUDGET.every)
    }
}

#[cfg(test)]
mod tests {
    use super::super::world::{scope, U, V};
    use super::*;
    use orbiters_core::settings::Settings;
    use orbiters_core::vrchat_api::Scripted;
    use serde_json::json;

    const LINK: u64 = 7;

    fn asked(c: &super::super::super::Shared) -> Input {
        match c.groups(LINK, scope(c), Request::FriendGraph { open: true }) {
            Reply::FriendGraph(i) => *i,
            other => panic!("{other:?}"),
        }
    }

    /// Signed in with two friends on the list, VRChat answering `replies`; how many requests went out.
    fn with(replies: impl FnOnce(&super::super::super::Shared) -> Vec<Scripted>) -> (super::super::super::Shared, impl Fn() -> usize) {
        let c = Controller::new(Settings::default());
        let sent = c.test_vrchat_scripted(replies(&c));
        let user = scope_user(&scope(&c)).unwrap();
        let said = c.vrchat_now().unwrap().said(Some(&user));
        c.update(|s| {
            s.launcher.verified_for = Some(said);
            s.launcher.friends = [U, V].map(|id| orbiters_core::launcher::Friend { id: id.into(), ..Default::default() }).to_vec();
        });
        (c, move || sent.locked().len())
    }

    /// Nothing is asked of VRChat until the graph is open, a request a turn while it is, none once it said to wait.
    #[test]
    fn it_reads_only_while_open_and_stops_when_told() {
        let (c, count) = with(|_| vec![Scripted::Answer(200, json!({ "id": "usr_me" })), Scripted::Answer(200, json!([{ "id": V, "displayName": "Sam" }])), Scripted::Answer(429, json!({}))]);
        assert_eq!((c.friends_graph_step(1_000), count()), (None, 0), "closed: nothing");
        assert_eq!(asked(&c).progress.friends, 2);
        assert!(matches!(c.groups(LINK, scope(&c), Request::FriendGraph { open: false }), Reply::FriendGraph(_)));
        assert_eq!((c.friends_graph_step(1_000), count()), (None, 0), "closed again: nothing");
        asked(&c);
        // The account's own setting, then a friend, then VRChat says to wait.
        let mut now = 1_000;
        for n in 1..=3 {
            assert!(c.friends_graph_step(now).is_some());
            assert_eq!(count(), n);
            assert!(c.friends_graph_step(now + 1).is_some());
            assert_eq!(count(), n, "a second later: not yet");
            now += BUDGET.every;
        }
        assert_eq!(asked(&c).common, vec![(0, vec![1])]);
        assert_eq!((c.friends_graph_step(now + 600), count()), (Some(BUDGET.after_refusal - BUDGET.every - 600), 3), "ten minutes after a 429: nothing");
    }

    /// What comes for an account that is not signed in any more is nobody's.
    #[test]
    fn an_answer_for_the_account_before_is_dropped() {
        let (c, count) = with(|c| {
            let c2 = c.clone();
            let another = move || {
                let before = c2.identity_epoch();
                let c3 = c2.clone();
                std::thread::spawn(move || c3.sign_in_for_test("another"));
                let start = Instant::now();
                while c2.identity_epoch() == before && start.elapsed() < Duration::from_secs(60) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            vec![Scripted::Answer(200, json!({ "id": "usr_me" })), Scripted::During(Box::new(another), 200, json!([{ "id": V }]))]
        });
        let mine = scope(&c);
        asked(&c);
        c.friends_graph_step(1_000);
        c.friends_graph_step(2_000);
        assert_eq!(count(), 2);
        assert_eq!(c.groups(LINK, mine, Request::FriendGraph { open: true }), Reply::Failed(Failure::AccountChanged));
        c.friends_graph_step(3_000);
        assert_eq!((count(), c.groups.locked().friends.reader.is_of("")), (2, true), "nothing of the one before is left");
    }
}
