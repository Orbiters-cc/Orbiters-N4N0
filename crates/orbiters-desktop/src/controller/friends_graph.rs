//! The friends' graph in the service (batch 1260, `orbiters_core::friend_graph`): reads who of the account's friends knows whom while
//! the window has the graph open, and hands the window what is known.
//!
//! - The window says every few seconds that the graph is open ([`Request::FriendGraph`]); without its word for [`OPEN_FOR`], or once it
//!   says it closed, nothing is asked any more. One request at a time, through N4N0's one VRChat client, at the reader's pace.
//! - What is read is kept in the account's own folder (`vrchat_store`), which goes with a sign-out. Used through another of the person's
//!   devices, it is kept in a sealed file that goes once it is not (`vrchat_kept`), like the friends list read there.
//! - **Before VRChat is asked** (batch 1262), what is known already is gathered: from the person's other computers
//!   (`orbiters_records::friends`) and from VRCX, VRCX-0 and VRCNext here (`friend_graph::theirs`). VRChat is asked for the rest, after
//!   [`GATHER`] at most. The others are asked again while it is open, so that two of them do not read the same friends.
//! - **A person's profile** ([`Request::InCommon`]) shows the same of that person: what is known at once, and a request only for what is
//!   not ([`Reader::in_common`]), by the same reader at the same pace, once the profile's own requests are over and while it is open.
//! - Only the person's own computers get it, for the same VRChat account, while "Use my devices together" is on and VRChat is shared with
//!   that computer. What one gave goes with it ([`Controller::friends_given_by`]). The log has how many, never who.
use super::*;
use orbiters_core::friend_graph::theirs::Places;
use orbiters_core::friend_graph::{Access, Answer, InCommon, Input, Kept, Known, Reader, Record, Turn, BUDGET};
use orbiters_core::group_explore::{self as gx, Doing, Pause};
use orbiters_core::vrchat_store::{kind, Change, ONLY};

/// The graph counts as open this long after the window last said so.
const OPEN_FOR: Duration = Duration::from_secs(15);
/// A request waits this long for the client at most.
const WAIT: Duration = Duration::from_secs(20);
/// Whether the account itself shares its friends in common is asked again after this long, at an opening.
const SHARES_AGAIN: Duration = Duration::from_secs(600);
/// What others know is waited for this long at most, from when the graph opens.
const GATHER: Duration = Duration::from_secs(8);
/// VRCX's and VRCNext's files are looked at again after this long, and read when they changed.
const THEIRS_AGAIN: Duration = Duration::from_secs(300);
/// Another computer that asks waits this long for them.
const THEIRS_FOR: Duration = Duration::from_secs(4);
/// A profile counts as open this long after the window last asked for who is in common.
const PROFILE_OPEN_FOR: Duration = Duration::from_secs(4);
/// It waits for its turn this long at most (seconds), and is tried this often while N4N0's own connection is busy.
const PROFILE_WAITS: i64 = 30;
const PROFILE_TRIES: u32 = 3;
/// Used through another device, what is read is written this often.
const WRITE_EVERY: Duration = Duration::from_secs(60);
/// The read's name in the log.
pub(super) const WHAT: &str = "friends in common"; // i18n: not shown (the log)

/// What the service has of the graph, for one account at a time.
#[derive(Default)]
pub(super) struct Watch {
    reader: Reader,
    /// When the window last said that it is open.
    open: Option<Instant>,
    /// Since when it is, this time.
    opened: Option<Instant>,
    /// When the person's other computers were last asked.
    others: Option<Instant>,
    /// When the other programs' files were last looked at, and how they were when they were read.
    looked: Option<Instant>,
    theirs: Option<Stamp>,
    importing: bool,
    /// Not written yet, since (used through another device).
    unwritten: Option<Instant>,
    /// When the account's own setting was read.
    shares: Option<Instant>,
    /// Seconds with each friend, from this computer's history.
    together: Option<HashMap<String, i64>>,
    /// Whose profile is open and not read yet.
    profile: Option<OfProfile>,
}

struct OfProfile {
    person: String,
    since: Instant,
    /// When the window last asked.
    asked: Instant,
    tries: u32,
    /// A refusal, or nobody at all: kept as theirs only once it is known that it is not the account itself that takes no part.
    doubt: Option<Answer>,
}

/// How the programs' files were, and how many friends there were.
type Stamp = (usize, Vec<(u64, Option<std::time::SystemTime>)>);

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

    /// What is kept of the account of `scope` is in the reader. Whose it is.
    fn friends_loaded(&self, scope: &Scope) -> Option<String> {
        let whose = whose(scope)?;
        if self.groups.locked().friends.reader.is_of(&whose) {
            return Some(whose);
        }
        // (Read before the lock is taken: the store has its own.)
        let kept = scope.account().and_then(|a| {
            if !scope.keeps() {
                let kept = self.kept_through_friends(&a);
                return Some((kept.records, kept.until));
            }
            self.kept_with(&a, |s| {
                let all = s.all::<Kept>(kind::FRIEND_MUTUALS).into_iter().map(|(id, r)| (id, r.at, r.value)).collect::<Vec<_>>();
                (all, s.get::<i64>(kind::MUTUALS_WAIT, ONLY).map_or(0, |r| r.value))
            })
        });
        let (kept, until) = kept.unwrap_or_default();
        // (A clock put back does not make it wait for ever.)
        let mut reader = Reader::of(&whose, kept, until.min(now() + 86_400));
        let mut rt = self.groups.locked();
        // (Another thread may have been quicker, and put more in since.)
        if !rt.friends.reader.is_of(&whose) {
            let from = if self.view().settings.devices.sync { rt.friends_from.clone() } else { Some(Vec::new()) };
            if let Some(from) = from {
                reader.keep_given_by(&from);
            }
            rt.friends = Watch { reader, ..Default::default() };
        }
        Some(whose)
    }

    /// What others read of the account of `scope`: the newer of each stands, and is kept.
    fn friends_take(&self, scope: &Scope, records: Vec<Record>, now: i64) {
        let turn = self.kept_turn();
        let Some(whose) = self.friends_loaded(scope).filter(|_| self.groups_live(scope)) else { return };
        let new = {
            let mut rt = self.groups.locked();
            if !rt.friends.reader.is_of(&whose) {
                return;
            }
            // (A computer removed while it answered gives nothing.)
            let from = rt.friends_from.clone();
            let records = records.into_iter().filter(|(_, _, k)| k.by.as_ref().is_none_or(|by| from.as_ref().is_some_and(|f| f.contains(by))));
            rt.friends.reader.take(records, now)
        };
        if !new.is_empty() {
            self.friends_keep(scope, turn, &new, None, true);
            self.rests.wake("friends-graph");
        }
    }

    /// Writes `new` where the account's is kept, and until when VRChat said to wait. `now`: at once, wherever that is.
    fn friends_keep(&self, scope: &Scope, turn: u64, new: &[Record], until: Option<i64>, now: bool) {
        let Some(account) = scope.account().filter(|_| self.kept_turn() == turn) else { return };
        if scope.keeps() {
            let mut changes: Vec<Change> = new.iter().filter_map(|(id, at, k)| Change::put(kind::FRIEND_MUTUALS, id, *at, WHAT, k)).collect();
            changes.extend(until.and_then(|u| Change::put(kind::MUTUALS_WAIT, ONLY, self::now(), WHAT, &u)));
            if !changes.is_empty() {
                self.kept_with(&account, |s| s.write(&changes));
            }
            return;
        }
        let (records, until) = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            if whose(scope).is_none_or(|w| !watch.reader.is_of(&w)) {
                return;
            }
            // (The file is written whole: not after each friend.)
            if !new.is_empty() || until.is_some() {
                watch.unwritten.get_or_insert_with(Instant::now);
            }
            if watch.unwritten.is_none_or(|since| !now && since.elapsed() < WRITE_EVERY) {
                return;
            }
            watch.unwritten = None;
            (watch.reader.records().map(|(id, at, k)| (id.clone(), at, k.clone())).collect::<Vec<_>>(), watch.reader.until())
        };
        self.kept_through_friends_save(&account, turn, records, until);
    }

    /// The person's other computers that may give friends' records are these now: what any other gave goes, here and where it is kept.
    pub(in crate::controller) fn friends_given_by(&self, computers: Vec<String>) {
        let turn = self.kept_turn();
        let gone = {
            let mut rt = self.groups.locked();
            if rt.friends_from.as_ref() == Some(&computers) {
                return;
            }
            rt.friends_from = Some(computers.clone());
            rt.friends.reader.keep_given_by(&computers)
        };
        if gone.is_empty() {
            return;
        }
        let scope = Scope::of(&self.view());
        if scope.keeps() {
            if let Some(account) = scope.account() {
                let changes: Vec<Change> = gone.into_iter().map(|id| Change::Drop { kind: kind::FRIEND_MUTUALS, id }).collect();
                self.kept_with(&account, |s| s.write(&changes));
            }
        } else {
            self.groups.locked().friends.unwritten = Some(Instant::now());
            self.friends_keep(&scope, turn, &[], None, true);
        }
    }

    fn friends_places(&self) -> Places {
        #[cfg(test)]
        return self.groups.locked().friends_places.clone();
        #[cfg(not(test))]
        Places::here()
    }

    /// Reads VRCX's, VRCX-0's and VRCNext's files on a thread of its own, when they changed since they were last read.
    fn friends_import(self: &super::super::Shared, scope: &Scope) {
        let (Some(whose), Ok(user)) = (self.friends_loaded(scope), scope_user(scope)) else { return };
        let friends = self.friends_now(&user);
        let due = |watch: &Watch| !friends.is_empty() && watch.reader.is_of(&whose) && !watch.importing && watch.looked.is_none_or(|at| at.elapsed() >= THEIRS_AGAIN);
        if !due(&self.groups.locked().friends) {
            return;
        }
        let places = self.friends_places();
        {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            if !due(watch) {
                return;
            }
            (watch.looked, watch.importing) = (Some(Instant::now()), places != Places::default());
            if !watch.importing {
                return;
            }
        }
        let (ctl, scope) = (self.clone(), scope.clone());
        let over = {
            let (ctl, whose) = (self.clone(), whose.clone());
            move |stamp: Option<Stamp>| {
                let mut rt = ctl.groups.locked();
                if rt.friends.reader.is_of(&whose) {
                    rt.friends.importing = false;
                    if stamp.is_some() {
                        rt.friends.theirs = stamp;
                    }
                }
                drop(rt);
                ctl.rests.wake("friends-graph");
            }
        };
        let failed = over.clone();
        let began = std::thread::Builder::new().name("friends-import".into()).spawn(move || {
            let stamp = (friends.len(), places.stamp(&user));
            if ctl.groups.locked().friends.theirs.as_ref() == Some(&stamp) {
                return over(None);
            }
            let began = Instant::now();
            let records = places.read(&user, &friends.into_iter().collect(), now());
            orbiters_core::log_info!("friends' graph: {n} records found in other programs in {ms} ms", n = records.len(), ms = began.elapsed().as_millis() as u64); // i18n: not shown (the log)
            ctl.friends_take(&scope, records, now());
            over(Some(stamp));
        });
        if began.is_err() {
            failed(None);
        }
    }

    /// The service's side of the exchange between the person's computers, while `current` (the link of now) and `with` that computer.
    pub(in crate::controller) fn friends_host(self: &super::super::Shared, current: Arc<dyn Fn() -> bool + Send + Sync>, with: Arc<dyn Fn(&str) -> bool + Send + Sync>) -> Arc<dyn orbiters_records::friends::Host> {
        Arc::new(OfThisOne { ctl: self.clone(), current, with })
    }

    /// The window's graph is `open` (said again every few seconds), or closed: what is known now.
    pub(super) fn friend_graph(&self, scope: &Scope, open: bool) -> Result<Input, Failure> {
        let (user, whose) = (scope_user(scope)?, self.friends_loaded(scope).ok_or(Failure::SignedOut)?);
        let friends = self.friends_now(&user);
        let input = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            let opens = open && watch.open.is_none_or(|at| at.elapsed() >= OPEN_FOR);
            watch.open = open.then(Instant::now);
            if opens {
                (watch.opened, watch.others, watch.looked) = (watch.open, None, None);
            }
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

    /// Who `person`, whose profile is open, has in common with the account: what is known now. VRChat is asked behind, when it is to be.
    pub(super) fn friends_in_common(&self, scope: &Scope, person: &str) -> Result<InCommon, Failure> {
        let (user, whose) = (scope_user(scope)?, self.friends_loaded(scope).ok_or(Failure::SignedOut)?);
        if person == user || !orbiters_core::vrchat_accounts::is_user_id(person) {
            return Err(Failure::Api(GroupFailure::NotFound));
        }
        let view = self.view();
        let profile = view.launcher.profile.as_ref().filter(|p| p.friend.id == person);
        let (loading, count) = profile.map_or((true, None), |p| (p.loading, p.mutual_friends));
        let now = now();
        let out = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            if !watch.reader.is_of(&whose) {
                return Err(Failure::AccountChanged);
            }
            if watch.reader.shut() && !watch.is_open() && watch.shares.is_none_or(|at| at.elapsed() >= SHARES_AGAIN) {
                watch.shares = None;
                watch.reader.access(Access::Open);
            }
            let (mut out, ask) = watch.reader.in_common(person, count, now);
            if !ask {
                watch.profile = None;
                return Ok(out);
            }
            let same = watch.profile.take().filter(|p| p.person == person);
            let over = watch.reader.wait(now) > PROFILE_WAITS || same.as_ref().is_some_and(|p| p.tries >= PROFILE_TRIES);
            if over {
                // (An old record is better than none.)
                out.known = if !watch.reader.knows(person) { Known::NotNow } else if watch.reader.refuses(person) { Known::NotShared } else { Known::All };
            }
            // (After what the profile itself asks for, one after the other. One given up stays so while its window asks.)
            if !loading || same.is_some() {
                let mut of = same.unwrap_or_else(|| OfProfile { person: person.into(), since: Instant::now(), asked: Instant::now(), tries: 0, doubt: None });
                of.asked = Instant::now();
                watch.profile = Some(of);
            }
            out
        };
        self.rests.wake("friends-graph");
        Ok(out)
    }

    /// The open profile's turn, before the graph's: a request to VRChat at most. Seconds until the next; `None`: nothing to read for one.
    fn friends_profile_step(self: &super::super::Shared, scope: &Scope, whose: &str, friends: &[String], now: i64) -> Option<i64> {
        let view = self.view();
        let count = |person: &str| view.launcher.profile.as_ref().filter(|p| p.friend.id == person).and_then(|p| p.mutual_friends);
        let (person, since, known) = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            watch.profile.take_if(|p| p.asked.elapsed() >= PROFILE_OPEN_FOR);
            let p = watch.profile.as_ref().filter(|p| p.tries < PROFILE_TRIES)?;
            (p.person.clone(), p.since, watch.reader.knows(&p.person))
        };
        let friend = friends.contains(&person);
        if friend && !known {
            // VRCX and the others here may have them.
            self.friends_import(scope);
        }
        let (offset, doubt) = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            if friend && !known && watch.importing && since.elapsed() < GATHER {
                return Some(1);
            }
            // (Read by now, or found elsewhere.)
            if !watch.reader.in_common(&person, count(&person), now).1 {
                watch.profile = None;
                return None;
            }
            let p = watch.profile.as_mut().filter(|p| p.person == person)?;
            match watch.reader.turn_of(&person, now) {
                Turn::Ask { offset, .. } => (offset, p.doubt.take()),
                Turn::Wait(s) => return (s <= PROFILE_WAITS).then_some(s),
                Turn::Done => return None,
            }
        };
        let (answer, read) = match doubt {
            Some(answer) => match self.friends_shares(scope, whose, now) {
                Some(true) => (answer, false),
                Some(false) => return Some(BUDGET.every),
                None => {
                    self.groups.locked().friends.profile.iter_mut().filter(|p| p.person == person).for_each(|p| (p.tries, p.doubt) = (p.tries + 1, Some(answer.clone())));
                    return Some(BUDGET.every);
                }
            },
            None => (answer_of(self.groups_read_until(scope, Instant::now() + WAIT, WHAT, |c| c.mutual_friends(&person, offset))), true),
        };
        let turn = self.kept_turn();
        if !self.groups_live(scope) {
            return Some(1);
        }
        let (kept, until) = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            if !watch.reader.is_of(whose) {
                return Some(1);
            }
            let nobody = offset == 0 && matches!(&answer, Answer::Refused) || matches!(&answer, Answer::Page(ids, _) if offset == 0 && ids.is_empty());
            if read && nobody && watch.shares.is_none() {
                watch.reader.asked(now);
                watch.profile.iter_mut().filter(|p| p.person == person).for_each(|p| p.doubt = Some(answer.clone()));
                return Some(BUDGET.every);
            }
            match &answer {
                // (Somebody's are shown: the account takes part. And an older N4N0 is not asked at every look.)
                Answer::Page(..) | Answer::OlderThere => drop(watch.shares.get_or_insert_with(Instant::now)),
                Answer::Busy => watch.profile.iter_mut().filter(|p| p.person == person).for_each(|p| p.tries += 1),
                _ => {}
            }
            let before = watch.reader.until();
            let kept = watch.reader.took(&person, answer, now);
            if !friend {
                watch.reader.met(&person);
            }
            (kept.filter(|_| friend), Some(watch.reader.until()).filter(|u| *u != before))
        };
        self.friends_keep(scope, turn, &kept.map(|k| (person, now, k)).into_iter().collect::<Vec<_>>(), until, false);
        Some(BUDGET.every)
    }

    /// Asks whether the account itself shares its friends in common; none: no answer.
    fn friends_shares(&self, scope: &Scope, whose: &str, now: i64) -> Option<bool> {
        let shares = self.groups_read_until(scope, Instant::now() + WAIT, WHAT, |c| c.shares_connections());
        let mut rt = self.groups.locked();
        let watch = &mut rt.friends;
        if !watch.reader.is_of(whose) {
            return None;
        }
        match shares {
            Ok(on) => {
                watch.shares = Some(Instant::now());
                watch.reader.asked(now);
                watch.reader.access(if on { Access::Open } else { Access::OwnOff });
                Some(on)
            }
            Err(f) => {
                watch.reader.took("", if f == Failure::TimedOut { Answer::Busy } else { answer_of(Err(f)) }, now);
                None
            }
        }
    }

    /// One look of the reader: a request to VRChat at most. Seconds until the next; `None`: asleep until the graph opens.
    pub(super) fn friends_graph_step(self: &super::super::Shared, now: i64) -> Option<i64> {
        let view = self.view();
        let scope = Scope::of(&view);
        if view.vrchat_login.presence() != Presence::SignedIn || !self.groups_live(&scope) {
            // Nothing of an account stays once it is not the one signed in.
            self.groups.locked().friends = Watch::default();
            return None;
        }
        let (Some(whose), Ok(user)) = (whose(&scope), scope_user(&scope)) else { return None };
        let friends = self.friends_now(&user);
        let open = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            if !watch.reader.is_of(&whose) {
                return None;
            }
            let closed = watch.open.is_none_or(|at| at.elapsed() >= OPEN_FOR);
            if closed {
                watch.reader.stands(Doing::Off);
            }
            (!closed).then_some((watch.shares.is_none(), watch.together.is_none()))
        };
        if let Some(wait) = self.friends_profile_step(&scope, &whose, &friends, now) {
            return Some(wait);
        }
        let Some((first, together)) = open else {
            self.friends_keep(&scope, self.kept_turn(), &[], None, true);
            return None;
        };
        if self.friends_gather(&scope) {
            return Some(1);
        }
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
            Turn::Wait(s) => return Some(s.min(orbiters_records::friends::EVERY.as_secs() as i64)),
            Turn::Done => return Some(orbiters_records::friends::EVERY.as_secs() as i64),
        };
        if first {
            // Whoever does not take part in it is shown nobody's: one request says so, not a refusal a friend.
            self.friends_shares(&scope, &whose, now);
            return Some(BUDGET.every);
        }
        let turn = self.kept_turn();
        let answer = answer_of(self.groups_read_until(&scope, Instant::now() + WAIT, WHAT, |c| c.mutual_friends(&friend, offset)));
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
        self.friends_keep(&scope, turn, &kept.map(|k| (friend, now, k)).into_iter().collect::<Vec<_>>(), until, false);
        Some(BUDGET.every)
    }

    /// Asks the person's other computers and the other programs here, when it is time. Whether VRChat is not to be asked yet: they have not
    /// answered, and the graph has only just opened.
    fn friends_gather(self: &super::super::Shared, scope: &Scope) -> bool {
        self.friends_import(scope);
        let others = self.devices_friends();
        let due = {
            let mut rt = self.groups.locked();
            let watch = &mut rt.friends;
            let due = watch.others.is_none_or(|at| at.elapsed() >= orbiters_records::friends::EVERY);
            if due {
                watch.others = Some(Instant::now());
            }
            due
        };
        if let Some(others) = others.as_ref().filter(|_| due) {
            others.ask();
        }
        let mut rt = self.groups.locked();
        let watch = &mut rt.friends;
        watch.reader.behind(others.as_ref().is_some_and(|o| o.behind()));
        let waits = (watch.importing || others.is_some_and(|o| o.busy())) && watch.opened.is_some_and(|at| at.elapsed() < GATHER);
        if waits {
            watch.reader.stands(Doing::Starting);
        }
        waits
    }
}

#[cfg(test)]
impl Controller {
    pub(in crate::controller) fn friends_put_for_tests(&self, records: Vec<Record>) {
        self.friends_take(&Scope::of(&self.view()), records, now());
    }
    pub(in crate::controller) fn friends_have_for_tests(&self) -> Vec<Record> {
        self.groups.locked().friends.reader.records().map(|(id, at, k)| (id.clone(), at, k.clone())).collect()
    }
    pub(in crate::controller) fn friends_step_for_tests(self: &super::super::Shared, now: i64) {
        self.friends_graph_step(now);
    }
    /// As after a restart.
    pub(in crate::controller) fn friends_forget_for_tests(&self) {
        self.groups.locked().friends = Watch::default();
    }
}

/// This computer, as the others' exchange sees it.
struct OfThisOne {
    ctl: super::super::Shared,
    current: Arc<dyn Fn() -> bool + Send + Sync>,
    with: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

impl OfThisOne {
    fn scope(&self, account: &str) -> Option<Scope> {
        let view = self.ctl.view();
        let scope = Scope::of(&view);
        let usable = view.settings.devices.sync && view.vrchat_login.presence() == Presence::SignedIn && (self.current)() && self.ctl.groups_live(&scope);
        (usable && scope.vrchat_user() == Some(account)).then_some(scope)
    }
}

impl orbiters_records::friends::Host for OfThisOne {
    fn account(&self) -> Option<String> {
        let user = Scope::of(&self.ctl.view()).vrchat_user()?.to_string();
        self.scope(&user).map(|_| user)
    }

    fn with(&self, computer: &str) -> bool {
        (self.with)(computer)
    }

    fn records(&self, account: &str) -> Vec<Record> {
        let Some(scope) = self.scope(account) else { return Vec::new() };
        // Whoever has VRCX here and never opened the graph has it for the other computers all the same.
        self.ctl.friends_import(&scope);
        let began = Instant::now();
        while self.ctl.groups.locked().friends.importing && began.elapsed() < THEIRS_FOR {
            std::thread::sleep(Duration::from_millis(20));
        }
        let Some(whose) = self.ctl.friends_loaded(&scope) else { return Vec::new() };
        let rt = self.ctl.groups.locked();
        if !rt.friends.reader.is_of(&whose) {
            return Vec::new();
        }
        rt.friends.reader.records().map(|(id, at, k)| (id.clone(), at, k.clone())).collect()
    }

    fn take(&self, account: &str, records: Vec<Record>) {
        if let Some(scope) = self.scope(account) {
            self.ctl.friends_take(&scope, records, now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::world::{scope, U, V};
    use super::*;
    use orbiters_core::settings::Settings;
    use orbiters_core::vrchat_api::{Routed, Scripted};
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
        for at in [600, BUDGET.after_refusal - BUDGET.every - 1] {
            assert!(c.friends_graph_step(now + at).is_some());
            assert_eq!(count(), 3, "up to a quarter of an hour after a 429: nothing");
        }
    }

    /// A profile opened: nothing is asked while its own requests run, then one request and never again; a refusal counts as theirs only once the
    /// account itself is known to take part; nothing for a profile closed meanwhile.
    #[test]
    fn a_profile_is_one_request_after_its_own_and_none_once_known() {
        let (c, count) = with(|_| vec![Scripted::Answer(200, json!([{ "id": V }])), Scripted::Answer(403, json!({})), Scripted::Answer(200, json!({ "id": "usr_me" }))]);
        let of = |person: &str| match c.groups(LINK, scope(&c), Request::InCommon { person: person.into() }) {
            Reply::InCommon(said) => said,
            other => panic!("{other:?}"),
        };
        let opens = |person: &str, loading: bool, count: Option<u32>| {
            let friend = orbiters_core::launcher::Friend { id: person.into(), ..Default::default() };
            c.update(|s| s.launcher.profile = Some(orbiters_core::launcher::Profile { friend, loading, mutual_friends: count, ..Default::default() }));
        };
        let mut at = now();
        opens(U, true, None);
        assert_eq!(of(U).known, Known::Coming);
        assert_eq!((c.friends_graph_step(at), count()), (None, 0), "its own requests first");
        opens(U, false, Some(1));
        assert_eq!(of(U).known, Known::Coming);
        assert!(c.friends_graph_step(at).is_some());
        assert_eq!((of(U), count()), (InCommon { with: vec![V.into()], known: Known::All, unnamed: 0 }, 1));
        at += BUDGET.every;
        assert_eq!((c.friends_graph_step(at), count()), (None, 1), "known: nothing more");
        // V, of whom U's record knows.
        c.groups.locked().friends.shares = None;
        opens(V, false, None);
        assert_eq!(of(V), InCommon { with: vec![U.into()], known: Known::Coming, unnamed: 0 });
        c.friends_graph_step(at);
        assert_eq!((of(V).known, count()), (Known::Coming, 2), "a refusal, whoever's");
        assert!(c.friends_graph_step(at + 1).is_some_and(|s| s > 0) && count() == 2, "at the graph's pace");
        c.friends_graph_step(at + BUDGET.every);
        assert_eq!((of(V), count()), (InCommon { with: vec![U.into()], known: Known::NotShared, unnamed: 0 }, 3));
        // One who is no friend is asked about all the same, and closed before its turn: nothing.
        let other = "usr_00000000-0000-4000-8000-0000000000c1";
        opens(other, false, None);
        of(other);
        c.groups.locked().friends.profile.as_mut().unwrap().asked = Instant::now() - PROFILE_OPEN_FOR;
        assert_eq!((c.friends_graph_step(at + 60), count()), (None, 3));
    }

    /// VRCX's graph stands at once, VRChat is asked for the friend it does not have alone, and the old ones only after; a second opening reads
    /// VRCX's file no second time while it is the same.
    #[test]
    fn what_vrcx_has_is_drawn_at_once_and_only_the_rest_is_read() {
        // (An account with an id like VRChat's.)
        const ME: &str = "usr_00000000-0000-4000-8000-00000000126b";
        let (c, _) = with(|_| Vec::new());
        let sent = c.test_vrchat_for_member(Some(ME), Arc::new(|s: &orbiters_core::vrchat_api::Sent| Routed::Answer(200, if s.url.contains("/mutuals") { json!([]) } else { json!({ "id": ME }) })));
        let count = move || sent.locked().len();
        let dir = crate::pages::test_root().join("friends-graph-vrcx");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let user = scope_user(&scope(&c)).unwrap();
        let said = c.vrchat_now().unwrap().said(Some(&user));
        c.update(|s| s.launcher.verified_for = Some(said));
        let friends = [U, V].map(String::from);
        let places = orbiters_core::friend_graph::theirs::made_up(&dir, &user, &friends[..1], |_| vec![], "2026-06-01T10:20:30.123Z");
        c.groups.locked().friends_places = Places { vrcnext: None, ..places };
        asked(&c);
        let (start, mut now) = (Instant::now(), now());
        while c.friends_have_for_tests().is_empty() {
            assert!(start.elapsed() < Duration::from_secs(20));
            c.friends_graph_step(now);
            assert_eq!(count(), 0, "VRChat is not asked before");
            std::thread::sleep(Duration::from_millis(2));
        }
        let input = asked(&c);
        assert_eq!((input.common.len(), input.old, input.from), (1, 1, vec![orbiters_core::friend_graph::Origin::Vrcx]));
        while count() < 2 {
            assert!(start.elapsed() < Duration::from_secs(20));
            c.friends_graph_step(now);
            now += BUDGET.every;
        }
        let have = c.friends_have_for_tests();
        assert_eq!(have.iter().find(|r| r.0 == U).map(|r| r.1), Some(1_780_309_230), "of its own day still");
        assert!(have.iter().any(|r| r.0 == V), "the missing one came first");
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
