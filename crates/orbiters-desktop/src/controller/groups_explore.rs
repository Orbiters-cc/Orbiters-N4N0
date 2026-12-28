//! Explore groups in the service (b1215/groups, `orbiters_core::group_explore`): the slow crawl of the groups each friend
//! shows, and the window's three requests (the graph's input, a group's details, Join).
//!
//! - The crawl starts the first time the person opens Explore (a record in the account's store says so), and then reads one
//!   friend at a time on its own thread, at [`group_explore::BUDGET`]'s pace, through N4N0's one VRChat client and its rate
//!   limiter: friends the person spends the most time with first, each kept with when it was read, read again after two
//!   weeks. A 429 or a session that is not usable stops it a quarter of an hour. Never a burst, nothing per frame.
//! - Once every friend is read, the names of the groups whose instances the person spent time in (from the local history)
//!   are read the same way, a group at a time.
//! - Everything stays in the account's own folder (`vrchat_store`): signing out removes it. Nothing of it goes anywhere.
use orbiters_core::locks::*;
use super::*;
use orbiters_core::group_explore::{self as gx, Crawl as CrawlNow, Did, Doing, Found, FriendGroups, Input, Pacer, Pause, Reads, Seen, Went, BUDGET};
use orbiters_core::vrchat_store::{kind, Account, Change, Store, ONLY};
use std::sync::atomic::AtomicI64;
use std::sync::{Condvar, Mutex};

/// The id of the record that says the person opened Explore (the crawl runs from then on).
const ON: &str = "on"; // i18n: not shown (a record's id)
/// The account's own groups, read again after this long when Explore is opened (seconds).
const MINE_FRESH: i64 = 600;
/// The local history is read again this often by the crawl (seconds).
const HISTORY_AGAIN: i64 = 1800;
/// Groups of the time view named at most by the crawl (the most visited first).
const NAMES_MAX: usize = 300;
/// A crawl's read waits this long for the client at most (it never holds the window's reads up for long).
const CRAWL_WAIT: Duration = Duration::from_secs(20);

/// When the crawl reads next (Unix seconds; 0: nothing due), for the window's "next in".
static NEXT_AT: AtomicI64 = AtomicI64::new(0);
/// Rung when Explore is opened: the crawl looks at once instead of at its next minute.
static BELL: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
/// What the crawl does now and its last steps, for the window (b1216/shell [9]); of the account in `.0`.
static SAID: Mutex<Option<(String, CrawlNow)>> = Mutex::new(None);

/// Keeps what the crawl of `user` does now, and `did` as its newest step.
fn say(user: &str, doing: Doing, did: Option<Did>, now: i64) {
    let mut said = SAID.locked();
    if said.as_ref().is_none_or(|(of, _)| of != user) {
        *said = Some((user.to_string(), CrawlNow::default()));
    }
    if let Some((_, c)) = said.as_mut() {
        c.doing = doing;
        if let Some(did) = did {
            c.note(now, did);
        }
    }
}

/// What the crawl of `user` says now, with when it looks next.
fn said(user: &str) -> CrawlNow {
    let said = SAID.locked();
    let mut c = said.as_ref().filter(|(of, _)| of == user).map(|(_, c)| c.clone()).unwrap_or_default();
    c.next_at = NEXT_AT.load(Ordering::Relaxed);
    c
}

/// Why a read that is not this friend's own fault stopped the crawl.
pub(super) fn pause_of(f: Failure) -> Pause {
    match f {
        Failure::Api(GroupFailure::RateLimited(_)) => Pause::RateLimited,
        Failure::Api(GroupFailure::Unavailable) => Pause::Unavailable,
        Failure::SignedOut | Failure::AccountChanged | Failure::Api(GroupFailure::SignedOut) => Pause::Session,
        Failure::Offline => Pause::Offline,
        Failure::TimedOut => Pause::Busy,
        _ => Pause::Error,
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

static WAKE_CTL: std::sync::Mutex<Option<std::sync::Weak<Controller>>> = std::sync::Mutex::new(None);

fn ring() {
    *BELL.0.locked() += 1;
    BELL.1.notify_all();
    if let Some(ctl) = WAKE_CTL.locked().as_ref().and_then(std::sync::Weak::upgrade) {
        ctl.rests.wake("groups-explore");
    }
}

/// The crawl's own memory (its thread's).
#[derive(Default)]
struct Crawl {
    pacer: Pacer,
    /// The account the history below is of, when it was read, seconds with each person, seconds in each group.
    history: Option<(String, i64, HashMap<String, i64>, HashMap<String, i64>)>,
}

/// What the account's history says (time with each person, time in each group), read only.
pub(super) fn history(user: &str) -> (HashMap<String, i64>, HashMap<String, i64>) {
    match orbiters_core::history_store::open_reader(&orbiters_core::history_store::file(user)) {
        Some(conn) => {
            let (together, visits) = gx::read_history(&conn);
            (together, gx::time_in_groups(visits))
        }
        None => Default::default(),
    }
}

fn reads_of(store: &Store) -> Reads {
    store.all::<FriendGroups>(kind::FRIEND_GROUPS).into_iter().map(|(id, r)| (id, (r.at, r.value.failed))).collect()
}

impl Controller {
    /// The crawl, scheduled cooperatively on the I/O lane (asleep until VRChat signs in).
    pub(in crate::controller) fn start_groups_explore(self: &super::super::Shared) {
        if cfg!(test) {
            return;
        }
        *WAKE_CTL.locked() = Some(Arc::downgrade(self));
        let mut crawl = Crawl::default();
        self.schedule(
            super::super::scheduler::Lane::Io,
            "groups-explore",
            |s| s.vrchat_login.presence(),
            move |ctl| {
                if ctl.quitting.load(Ordering::Relaxed) {
                    return super::super::scheduler::Step::Done;
                }
                let signed_in = ctl.view().vrchat_login.presence() == Presence::SignedIn;
                let wait = ctl.explore_step(&mut crawl, now());
                if !signed_in {
                    return super::super::scheduler::Step::Wait(None);
                }
                super::super::scheduler::Step::Wait(Some(Duration::from_secs(wait.clamp(1, 60) as u64)))
            },
        );
    }

    /// One look of the crawl: at most one call to VRChat. Seconds until the next look.
    fn explore_step(&self, crawl: &mut Crawl, now: i64) -> i64 {
        let view = self.view();
        let scope = Scope::of(&view);
        if view.vrchat_login.presence() != Presence::SignedIn || !self.groups_live(&scope) {
            NEXT_AT.store(0, Ordering::Relaxed);
            // Said for the account it was reading, which the window of that account shows.
            let last = SAID.locked().as_ref().map(|(of, _)| of.clone());
            if let Some(user) = last {
                say(&user, Doing::SignedOut, None, now);
            }
            return 60;
        }
        let (Some(account), Ok(user)) = (scope.account(), scope_user(&scope)) else { return 60 };
        let Some(Some(_)) = self.kept_with(&account, |s| s.get::<bool>(kind::EXPLORE, ON)) else {
            NEXT_AT.store(0, Ordering::Relaxed);
            return 60;
        };
        if !crawl.pacer.ready(now, &BUDGET) {
            return crawl.pacer.wait(now, &BUDGET);
        }
        // Only the signed-in account's own list.
        let friends: Vec<String> = if view.launcher.verified_for.as_ref().and_then(|v| v.user.as_deref()) == Some(user.as_str()) { view.launcher.friends.iter().map(|f| f.id.clone()).collect() } else { Vec::new() };
        if crawl.history.as_ref().is_none_or(|(of, at, ..)| *of != user || now - at >= HISTORY_AGAIN) {
            let (together, time) = history(&user);
            crawl.history = Some((user.clone(), now, together, time));
        }
        let Some((_, _, together, time)) = crawl.history.as_ref() else { return 60 };
        let Some(reads) = self.kept_with(&account, |s| reads_of(s)) else { return 60 };
        let order = gx::order(&friends, together);
        let deadline = Instant::now() + CRAWL_WAIT;
        if let Some(friend) = gx::next_due(&order, &reads, now, &BUDGET).map(str::to_string) {
            let who = view.launcher.friends.iter().find(|f| f.id == friend).map(|f| f.name.clone()).unwrap_or_default();
            let read = self.groups_read_until(&scope, deadline, "friend's groups", |c| c.user_groups(&friend)); // i18n: not shown (the log)
            let did = match &read {
                Ok(cards) => Did::Read { who, groups: cards.len() as u32 },
                Err(Failure::Api(GroupFailure::Forbidden | GroupFailure::NotFound | GroupFailure::Invalid | GroupFailure::BadAnswer)) => Did::Hidden { who },
                Err(f) => Did::Paused(pause_of(*f)),
            };
            let doing = match &did {
                Did::Paused(why) if *why != Pause::Busy => Doing::Paused(*why),
                _ => Doing::Friends,
            };
            say(&user, doing, Some(did), now);
            let went = match read {
                Ok(cards) => {
                    let mut changes: Vec<Change> = cards.iter().filter_map(|c| Change::put(kind::SEEN_GROUP, &c.id, now, "a friend's groups", &Seen::of(c))).collect(); // i18n: not shown (a record's words)
                    changes.extend(Change::put(kind::FRIEND_GROUPS, &friend, now, "a friend's groups", &FriendGroups { groups: cards.iter().map(|c| c.id.clone()).collect(), failed: false })); // i18n: not shown (a record's words)
                    self.kept_with(&account, |s| s.write(&changes));
                    Went::Read
                }
                Err(f) => self.explore_failed(&account, &friend, f, now),
            };
            crawl.pacer.used(now, went, &BUDGET);
        } else {
            // Every friend is read: the groups of the time view that no friend showed get their names.
            let named = self.kept_with(&account, |s| s.all::<Seen>(kind::SEEN_GROUP).into_iter().map(|(id, _)| id).collect::<HashSet<String>>()).unwrap_or_default();
            let mut unnamed: Vec<(&String, &i64)> = time.iter().filter(|(g, _)| !named.contains(*g)).collect();
            unnamed.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            let Some(group) = unnamed.into_iter().take(NAMES_MAX).map(|(g, _)| g.clone()).next() else {
                NEXT_AT.store(0, Ordering::Relaxed);
                say(&user, Doing::Done, None, now);
                return 600;
            };
            let read = self.groups_read_until(&scope, deadline, "explored group", |c| c.explore_group(&group)); // i18n: not shown (the log)
            match &read {
                Ok(found) => say(&user, Doing::Naming, Some(Did::Named { group: found.name.clone() }), now),
                Err(Failure::Api(GroupFailure::Forbidden | GroupFailure::NotFound | GroupFailure::Invalid | GroupFailure::BadAnswer)) => say(&user, Doing::Naming, None, now),
                Err(f) => say(&user, if pause_of(*f) == Pause::Busy { Doing::Naming } else { Doing::Paused(pause_of(*f)) }, Some(Did::Paused(pause_of(*f))), now),
            }
            let went = match read {
                Ok(found) => {
                    self.kept_with(&account, |s| s.write(&Change::put(kind::SEEN_GROUP, &group, now, "a group", &found.seen()).into_iter().collect::<Vec<_>>())); // i18n: not shown (a record's words)
                    Went::Read
                }
                Err(Failure::Api(GroupFailure::Forbidden | GroupFailure::NotFound | GroupFailure::Invalid | GroupFailure::BadAnswer)) => {
                    // Kept without a name, so that it is not asked again and again.
                    self.kept_with(&account, |s| s.write(&Change::put(kind::SEEN_GROUP, &group, now, "a group", &Seen { id: group.clone(), ..Default::default() }).into_iter().collect::<Vec<_>>())); // i18n: not shown (a record's words)
                    Went::Failed
                }
                Err(_) => Went::Wait,
            };
            crawl.pacer.used(now, went, &BUDGET);
        }
        let wait = crawl.pacer.wait(now, &BUDGET);
        NEXT_AT.store(now + wait, Ordering::Relaxed);
        wait
    }

    /// A friend's read that failed: VRChat would not show them (kept so, tried again in two days), or it is not the time
    /// to ask (nothing kept, the crawl waits).
    fn explore_failed(&self, account: &Account, friend: &str, f: Failure, now: i64) -> Went {
        match f {
            Failure::Api(GroupFailure::Forbidden | GroupFailure::NotFound | GroupFailure::Invalid | GroupFailure::BadAnswer) => {
                let change = Change::put(kind::FRIEND_GROUPS, friend, now, "a friend's groups", &FriendGroups { groups: Vec::new(), failed: true }); // i18n: not shown (a record's words)
                self.kept_with(account, |s| s.write(&change.into_iter().collect::<Vec<_>>()));
                Went::Failed
            }
            // The client was busy with the window's own reads: the next look tries again.
            Failure::TimedOut => Went::Failed,
            _ => Went::Wait,
        }
    }

    /// The graph's input (the window's Explore): what the store and the history hold; the account's own groups read again
    /// when old. Opening it starts the crawl.
    pub(super) fn explore_input(&self, scope: &Scope) -> Result<Input, Failure> {
        let account = scope.account().ok_or(Failure::SignedOut)?;
        let user = scope_user(scope)?;
        let at = now();
        let first = self.kept_with(&account, |s| {
            let first = s.get::<bool>(kind::EXPLORE, ON).is_none();
            if first {
                s.write(&Change::put(kind::EXPLORE, ON, at, "explore", &true).into_iter().collect::<Vec<_>>()); // i18n: not shown (a record's words)
            }
            first
        });
        if first == Some(true) {
            orbiters_core::log_info!("Explore groups: opened for the first time, the friends' groups are read slowly from now on"); // i18n: not shown (the log)
            say(&user, Doing::Starting, None, at);
        }
        ring();
        // The account's own groups (every membership, not only those it runs).
        let kept_mine = self.kept_with(&account, |s| s.get::<Vec<Seen>>(kind::EXPLORE, ONLY)).flatten();
        let mine: Vec<Seen> = match kept_mine {
            Some(r) if at - r.at < MINE_FRESH => r.value,
            kept => match self.groups_read_within(scope, LIST_WAIT, "memberships list", |c| c.my_groups()) { // i18n: not shown (the log)
                Ok(list) => {
                    let mine: Vec<Seen> = list.iter().map(|(c, _)| Seen::of(c)).collect();
                    self.kept_with(&account, |s| s.write(&Change::put(kind::EXPLORE, ONLY, at, "my groups", &mine).into_iter().collect::<Vec<_>>())); // i18n: not shown (a record's words)
                    mine
                }
                Err(_) => kept.map(|r| r.value).unwrap_or_default(),
            },
        };
        let view = self.view();
        let friends: Vec<String> = if view.launcher.verified_for.as_ref().and_then(|v| v.user.as_deref()) == Some(user.as_str()) { view.launcher.friends.iter().map(|f| f.id.clone()).collect() } else { Vec::new() };
        let (_, time) = history(&user);
        let (reads, kept, seen) = self
            .kept_with(&account, |s| (reads_of(s), s.all::<FriendGroups>(kind::FRIEND_GROUPS), s.all::<Seen>(kind::SEEN_GROUP)))
            .unwrap_or_default();
        let mut input = Input { progress: gx::progress(&friends, &reads), ..Default::default() };
        let mut index: HashMap<String, u32> = HashMap::new();
        let seen: HashMap<String, Seen> = seen.into_iter().map(|(id, r)| (id, r.value)).collect();
        let mut place = |id: &str, input: &mut Input, known: Option<&Seen>| -> u32 {
            if let Some(i) = index.get(id) {
                return *i;
            }
            let i = input.groups.len() as u32;
            input.groups.push(known.or_else(|| seen.get(id)).cloned().unwrap_or_else(|| Seen { id: id.to_string(), ..Default::default() }));
            index.insert(id.to_string(), i);
            i
        };
        for s in &mine {
            let i = place(&s.id, &mut input, Some(s));
            input.mine.push(i);
        }
        let on_list: HashSet<&str> = friends.iter().map(String::as_str).collect();
        for (friend, r) in kept.iter().filter(|(f, r)| on_list.contains(f.as_str()) && !r.value.failed) {
            let groups = r.value.groups.iter().map(|g| place(g, &mut input, None)).collect();
            input.friends.push((friend.clone(), groups));
        }
        for (g, s) in &time {
            let i = place(g, &mut input, None);
            input.time.push((i, *s));
        }
        let next = NEXT_AT.load(Ordering::Relaxed);
        input.next_in = (next > 0 && gx::next_due(&friends, &reads, at, &BUDGET).is_some()).then(|| (next - at).max(0));
        input.crawl = said(&user);
        // Opened before, the service started since: the crawl has not looked yet, and looks at once (rung above).
        // Through another computer nothing is crawled (its friends' groups are read there): no "Starting" that never starts.
        if input.crawl.doing == Doing::Off && self.vrchat_through_held().is_none() {
            input.crawl.doing = if gx::next_due(&friends, &reads, at, &BUDGET).is_some() { Doing::Starting } else { Doing::Done };
        }
        Ok(input)
    }

    /// A group's details for the window (kept as seen).
    pub(super) fn explore_group(&self, scope: &Scope, group: &str) -> Result<Found, Failure> {
        let found = self.groups_read(scope, "explored group", |c| c.explore_group(group))?; // i18n: not shown (the log)
        if let Some(account) = scope.account().filter(|_| scope.keeps()) {
            self.kept_with(&account, |s| {
                // (Its page does not say when it posted last; the lists do.)
                let last_post = s.get::<Seen>(kind::SEEN_GROUP, group).and_then(|r| r.value.last_post);
                let change = Change::put(kind::SEEN_GROUP, group, now(), "a group", &Seen { last_post, ..found.seen() }); // i18n: not shown (a record's words)
                s.write(&change.into_iter().collect::<Vec<_>>())
            });
        }
        Ok(found)
    }

    /// Join (or ask to join) `group`, on the person's press. Where the account stands after it.
    pub(super) fn explore_join(&self, scope: &Scope, group: &str) -> Result<String, Failure> {
        if !g::is_group_id(group) {
            return Err(Failure::Api(GroupFailure::NotFound));
        }
        let status = orbiters_core::vrchat_api::through::carry::pressed(|| self.groups_read(scope, "group join", |c| c.join_group(group)))?; // i18n: not shown (the log)
        orbiters_core::log_info!("Explore groups: a join was sent, VRChat says {status}", status = status); // i18n: not shown (the log)
        // The account's own groups are read again at the next Explore.
        if let Some(account) = scope.account() {
            self.kept_with(&account, |s| s.write(&[Change::Drop { kind: kind::EXPLORE, id: ONLY.into() }]));
        }
        Ok(status)
    }
}
