//! Explore groups (batch 1215, owner: "a graph of all the groups … so the user can easily find new groups that could match
//! him based on what groups his friends are in", and "another view that will give weight to groups of which the user have
//! spent time in this group's instance").
//!
//! Everything here is pure: no network, no file but the history store a caller hands in.
//!
//! - **What a friend is in** comes from VRChat, one friend at a time (`GET /users/{id}/groups`, only what that friend
//!   shows): a slow crawl ([`Budget`], [`next_due`]) kept in the account's own store with when each friend was read, so it
//!   resumes where it stopped and is read again only after [`Budget::fresh_for`]. Friends the person spends the most time
//!   with come first ([`order`]), from the local history (N4N0's own and what Home imported from VRCX, VRCX-0, VRCNext).
//! - **Time in a group's instances** is the local history alone (`stays.instance` holds `~group(grp_…)`): no request.
//! - **The graph** ([`build`]): a node a group; in the friends view its weight is how many friends are in it, in the time
//!   view the time spent in its instances; a link is the friends two groups share. Communities ([`communities`], Louvain as
//!   on the website's presence graph) colour it, and [`layout`] settles it once, off the window's thread.
//!
//! Nothing of it leaves the computer: it is what VRChat shows the person's own account, kept in that account's folder.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub mod placement;
pub mod space;

/// A group as a friend's list (or the account's own) shows it: enough for a node and its label.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub short_code: String,
    #[serde(default)]
    pub discriminator: String,
    #[serde(default)]
    pub icon_url: String,
    #[serde(default)]
    pub member_count: Option<u32>,
    /// When it posted last (Unix seconds; 0: never). `None`: not read (what was kept before batch 1260 did not say).
    #[serde(default)]
    pub last_post: Option<i64>,
}

impl Seen {
    pub fn of(card: &crate::groups::GroupCard) -> Self {
        Seen { id: card.id.clone(), name: card.name.clone(), short_code: card.short_code.clone(), discriminator: card.discriminator.clone(), icon_url: card.icon_url.clone(), member_count: card.member_count, last_post: card.last_post }
    }
}

/// A group as Explore groups' details show it (`GET /groups/{g}`), kept in the account's store a while.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub short_code: String,
    pub discriminator: String,
    pub description: String,
    pub icon_url: String,
    pub banner_url: String,
    pub member_count: Option<u32>,
    pub online_count: Option<u32>,
    /// `open`, `request`, `invite`, `closed`.
    pub join_state: String,
    /// Where the account stands: `member`, `requested`, `invited`, `inactive`, `banned`… (empty: not in it).
    pub membership: String,
    pub languages: Vec<String>,
}

impl Found {
    pub fn seen(&self) -> Seen {
        Seen { id: self.id.clone(), name: self.name.clone(), short_code: self.short_code.clone(), discriminator: self.discriminator.clone(), icon_url: self.icon_url.clone(), member_count: self.member_count, last_post: None }
    }
}

/// What a friend's record holds: the ids of the groups they show (the groups themselves are kept once, [`Seen`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FriendGroups {
    pub groups: Vec<String>,
    /// VRChat refused or did not answer this friend (kept to try again later, never counted as "in no group").
    #[serde(default)]
    pub failed: bool,
}

// ---------------------------------------------------------------------------------------------------------------------
// The crawl.

/// How slowly the crawl asks VRChat. One friend at a time, never two calls closer than `every`; nothing at all for
/// `after_refusal` once VRChat said to wait (a 429) or refused the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Seconds between two calls of the crawl (on top of the client's own one-second spacing per family).
    pub every: i64,
    /// A friend read this long ago is read again (seconds).
    pub fresh_for: i64,
    /// A friend whose read failed is tried again after this long (seconds).
    pub failed_again: i64,
    /// After VRChat asked to wait.
    pub after_refusal: i64,
    /// Calls in one hour at most (a second bound, whatever `every` says).
    pub per_hour: u32,
}

/// 12 s a friend: 1,100 friends are read in under four hours of the app running, about 300 calls an hour at most.
pub const BUDGET: Budget = Budget { every: 12, fresh_for: 14 * 86_400, failed_again: 2 * 86_400, after_refusal: 15 * 60, per_hour: 300 };

/// Friends in the order they are read: those the person spent the most time with first (`together`, seconds), then the
/// others in the list's own order. Each once.
pub fn order(friends: &[String], together: &HashMap<String, i64>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out: Vec<(usize, i64, String)> = friends.iter().enumerate().filter(|(_, f)| seen.insert(f.as_str())).map(|(i, f)| (i, together.get(f).copied().unwrap_or(0), f.clone())).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.into_iter().map(|(_, _, f)| f).collect()
}

/// When each friend was last read, and whether that read failed.
pub type Reads = HashMap<String, (i64, bool)>;

/// The next friend to read, in `order`: one never read first, then one whose failed read may be tried again, then the
/// one read the longest ago once it is older than the budget's `fresh_for`. `None`: every friend is fresh.
pub fn next_due<'a>(order: &'a [String], reads: &Reads, now: i64, budget: &Budget) -> Option<&'a str> {
    if let Some(f) = order.iter().find(|f| !reads.contains_key(*f)) {
        return Some(f);
    }
    if let Some(f) = order.iter().find(|f| reads.get(*f).is_some_and(|(at, failed)| *failed && now - at >= budget.failed_again)) {
        return Some(f);
    }
    order.iter().filter_map(|f| reads.get(f).filter(|(at, failed)| !failed && now - at >= budget.fresh_for).map(|(at, _)| (at, f))).min_by_key(|(at, _)| **at).map(|(_, f)| f.as_str())
}

/// The crawl's pace: when it may call next, and the calls of the last hour.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pacer {
    next_at: i64,
    hour: Vec<i64>,
}

/// How a call of the crawl went, for its pace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Went {
    Read,
    /// Refused or failed for this friend alone (hidden, gone): the crawl goes on at its pace.
    Failed,
    /// VRChat asked to wait, or the session is not usable: nothing for a while.
    Wait,
}

impl Pacer {
    /// Whether a call may go now.
    pub fn ready(&self, now: i64, budget: &Budget) -> bool {
        now >= self.next_at && self.hour.iter().filter(|t| now - **t < 3600).count() < budget.per_hour as usize
    }
    /// Seconds until a call may go.
    pub fn wait(&self, now: i64, budget: &Budget) -> i64 {
        let hour = self.hour.iter().filter(|t| now - **t < 3600).copied().collect::<Vec<_>>();
        let full = if hour.len() >= budget.per_hour as usize { hour.iter().min().map_or(0, |t| t + 3600 - now) } else { 0 };
        (self.next_at - now).max(full).max(0)
    }
    pub fn used(&mut self, now: i64, went: Went, budget: &Budget) {
        self.hour.retain(|t| now - *t < 3600);
        self.hour.push(now);
        self.next_at = now + if went == Went::Wait { budget.after_refusal } else { budget.every };
    }
}

/// How far the crawl is: friends on the list now, and how many of them were read (fresh or not).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub friends: usize,
    pub read: usize,
    /// Of those read, how many VRChat would not show (hidden, refused).
    pub hidden: usize,
}

/// What the crawl does now and its last steps (b1216/shell, owner: "more feedback on what is happening, with a loading
/// bar and / or some logging of what it's doing exactly"): what the service's crawl really did, said by the window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crawl {
    pub doing: Doing,
    /// When it looks next (Unix seconds; 0: not known).
    #[serde(default)]
    pub next_at: i64,
    /// Its last steps, the newest last, [`STEPS_KEPT`] at most.
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// The crawl's steps kept for the window.
pub const STEPS_KEPT: usize = 6;

/// What the crawl is at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Doing {
    /// Explore was never opened for this account (or the service has not looked yet).
    #[default]
    Off,
    /// Just opened: the first read comes at once.
    Starting,
    /// Reading the friends' groups, one friend at its pace.
    Friends,
    /// Stopped a while: why, and it goes on by itself at [`Crawl::next_at`].
    Paused(Pause),
    /// Not signed in to VRChat in N4N0 (or the account is changing): nothing is read until it is.
    SignedOut,
    /// Every friend read: naming the groups of the time spent no friend shows.
    Naming,
    /// Every friend read and fresh, every group named.
    Done,
}

/// Why the crawl stopped a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pause {
    /// VRChat answered "too many requests".
    RateLimited,
    /// VRChat's servers are having trouble.
    Unavailable,
    /// VRChat's session in N4N0 is not usable (signed out there, another account).
    Session,
    /// No connection.
    Offline,
    /// N4N0's connection to VRChat was busy with the window's own reads: tried again at the next look.
    Busy,
    /// Another error of VRChat's.
    Error,
}

/// One step of the crawl.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Unix seconds.
    pub at: i64,
    pub what: Did,
}

/// What a step did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Did {
    /// A friend's groups read: their name and how many groups they show.
    Read { who: String, groups: u32 },
    /// VRChat would not show this friend's groups (hidden, refused): tried again in two days.
    Hidden { who: String },
    /// Stopped a while.
    Paused(Pause),
    /// A group of the time spent named.
    Named { group: String },
}

impl Crawl {
    /// Keeps `what` as the newest step.
    pub fn note(&mut self, at: i64, what: Did) {
        self.steps.push(Step { at, what });
        let over = self.steps.len().saturating_sub(STEPS_KEPT);
        self.steps.drain(..over);
    }

    /// Whether it still has work (the window keeps saying how far it is).
    pub fn busy(&self) -> bool {
        !matches!(self.doing, Doing::Off | Doing::Done)
    }
}

/// About how long the friends left take at the budget's pace (seconds): the next look, then one friend every
/// [`Budget::every`], and the rest of the hour waited out after each [`Budget::per_hour`] of them.
pub fn time_left(progress: Progress, next_in: i64, budget: &Budget) -> i64 {
    let left = progress.friends.saturating_sub(progress.read) as i64;
    if left == 0 {
        return 0;
    }
    let hour = i64::from(budget.per_hour.max(1));
    next_in.max(0) + (left - 1) * budget.every + (left - 1) / hour * (3600 - hour * budget.every).max(0)
}

pub fn progress(friends: &[String], reads: &Reads) -> Progress {
    let mut p = Progress { friends: friends.len(), ..Default::default() };
    for f in friends {
        if let Some((_, failed)) = reads.get(f) {
            p.read += 1;
            if *failed {
                p.hidden += 1;
            }
        }
    }
    p
}

// ---------------------------------------------------------------------------------------------------------------------
// The local history.

/// The group of an instance (`77505~group(grp_…)~groupAccessType(public)~region(eu)`), when it is a group's.
pub fn group_of_instance(instance: &str) -> Option<&str> {
    let at = instance.find("~group(")? + "~group(".len();
    let rest = &instance[at..];
    let id = &rest[..rest.find(')')?];
    crate::groups::is_group_id(id).then_some(id)
}

/// A visit as the history has it: when it began, the world, how long, the instance (each recorder its own row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub start: i64,
    pub world: String,
    pub seconds: i64,
    pub instance: String,
}

/// Seconds spent in each group's instances. A visit seen by several recorders (the same world begun within
/// [`crate::my_history::SAME_VISIT`]) counts once, with the longest length any of them knew; one longer than 12 hours is
/// not believed (a game left open overnight).
pub fn time_in_groups(mut visits: Vec<Visit>) -> HashMap<String, i64> {
    visits.sort_by(|a, b| a.world.cmp(&b.world).then(a.start.cmp(&b.start)));
    let mut out: HashMap<String, i64> = HashMap::new();
    let mut i = 0;
    while i < visits.len() {
        let mut j = i + 1;
        let (mut seconds, mut group) = (visits[i].seconds, group_of_instance(&visits[i].instance).map(str::to_string));
        while j < visits.len() && visits[j].world == visits[i].world && visits[j].start - visits[i].start <= crate::my_history::SAME_VISIT {
            seconds = seconds.max(visits[j].seconds);
            group = group.or_else(|| group_of_instance(&visits[j].instance).map(str::to_string));
            j += 1;
        }
        if let Some(g) = group {
            if seconds > 0 && seconds <= 12 * 3600 {
                *out.entry(g).or_default() += seconds;
            }
        }
        i = j;
    }
    out
}

/// What the account's history knows for the crawl and the time view: seconds spent with each person (the recorder that
/// knew the most), and every visit of a group's instance. Read only.
pub fn read_history(conn: &rusqlite::Connection) -> (HashMap<String, i64>, Vec<Visit>) {
    use crate::foreign::choice::{Choice, Time, FIRST, PLACES};
    let choice = Choice::of(conn);
    let mut together: HashMap<String, i64> = HashMap::new();
    // Of the tools that are only imported a time may be in the history twice, from two computers: only one of the two counts.
    if let Ok(mut q) = conn.prepare(&format!("SELECT m.source, u.vrc_id, m.start_at, m.seconds, {PLACES} FROM met m JOIN users u ON u.id = m.user_idx WHERE m.source >= ?1")) { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([FIRST], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?, r.get(4)?)))) {
            let mut by: HashMap<(i64, String), Vec<(i64, i64, String)>> = HashMap::new();
            rows.flatten().for_each(|(key, time)| by.entry(key).or_default().push(time));
            for ((src, who), times) in by {
                let times: Vec<Time> = times.iter().map(|(at, secs, places)| Time { at: *at, secs: *secs, places: Some(places) }).collect();
                let s: i64 = choice.times(src, &times).into_iter().flatten().sum();
                let e = together.entry(who).or_default();
                *e = (*e).max(s);
            }
        }
    }
    if let Ok(mut q) = conn.prepare("SELECT u.vrc_id, m.source, SUM(m.seconds) FROM met m JOIN users u ON u.id = m.user_idx WHERE m.source < 5 GROUP BY u.vrc_id, m.source") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(2)?))) {
            for (who, s) in rows.flatten() {
                let e = together.entry(who).or_default();
                *e = (*e).max(s);
            }
        }
    }
    let mut visits = Vec::new();
    if let Ok(mut q) = conn.prepare("SELECT start_at, world, seconds, instance, source FROM stays WHERE instance LIKE '%~group(%'") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([], |r| Ok((r.get(4)?, Visit { start: r.get(0)?, world: r.get(1)?, seconds: r.get(2)?, instance: r.get(3)? }))) {
            visits.extend(rows.flatten().filter(|(src, v)| choice.visit(*src, &v.world, v.start)).map(|(_, v)| v));
        }
    }
    (together, visits)
}

// ---------------------------------------------------------------------------------------------------------------------
// The graph.

/// Which weight the nodes take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum View {
    /// How many of the person's friends are in the group.
    #[default]
    Friends,
    /// The time the person spent in the group's instances.
    Time,
}

/// What a graph is built from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Input {
    /// Every group known, once.
    pub groups: Vec<Seen>,
    /// Each friend read, and the groups (indexes in `groups`) they show.
    pub friends: Vec<(String, Vec<u32>)>,
    /// The account's own groups (indexes in `groups`).
    pub mine: Vec<u32>,
    /// Seconds spent in a group's instances (index in `groups`).
    pub time: Vec<(u32, i64)>,
    pub progress: Progress,
    /// Seconds until the crawl reads its next friend, when it is reading; `None` when every friend is read and fresh.
    #[serde(default)]
    pub next_in: Option<i64>,
    /// What the crawl does now and did last (b1216/shell): said by the window, never part of the graph.
    #[serde(default)]
    pub crawl: Crawl,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Index in [`Input::groups`].
    pub group: u32,
    /// Friends in it (indexes in [`Input::friends`]).
    pub friends: Vec<u32>,
    pub seconds: i64,
    pub mine: bool,
    /// The view's weight: friends, or hours.
    pub weight: f32,
    pub community: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub a: u32,
    pub b: u32,
    /// Friends in both.
    pub shared: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Community {
    pub size: usize,
    /// Its heaviest node.
    pub top: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub view: View,
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    /// Largest first; a node's `community` is an index here.
    pub communities: Vec<Community>,
    /// Groups left out to keep the graph readable (the lightest).
    pub left_out: usize,
}

/// Nodes at most, links at most, and the links a node keeps at most (its strongest): a few thousand nodes stay smooth.
pub const NODES_MAX: usize = 2500;
pub const LINKS_MAX: usize = 9000;
const LINKS_PER_NODE: usize = 8;
/// A friend's groups taken for links at most (the heaviest): one friend in 100 groups would make 4,950 pairs alone.
const PAIRS_PER_FRIEND: usize = 40;

/// The graph of `view`. Friends: every group a friend is in (the account's own among them, marked); time: every group
/// whose instances the person spent time in.
pub fn build(input: &Input, view: View) -> Graph {
    let n = input.groups.len();
    let mut friends_of: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (fi, (_, groups)) in input.friends.iter().enumerate() {
        let mut once = HashSet::new();
        for g in groups.iter().filter(|g| (**g as usize) < n && once.insert(**g)) {
            friends_of[*g as usize].push(fi as u32);
        }
    }
    let mut seconds = vec![0i64; n];
    for (g, s) in input.time.iter().filter(|(g, _)| (*g as usize) < n) {
        seconds[*g as usize] += s;
    }
    let mine: HashSet<u32> = input.mine.iter().copied().collect();
    let weight = |g: usize| -> f32 {
        match view {
            View::Friends => friends_of[g].len() as f32,
            View::Time => seconds[g] as f32 / 3600.0,
        }
    };
    let mut kept: Vec<usize> = (0..n).filter(|g| weight(*g) > 0.0).collect();
    kept.sort_by(|a, b| weight(*b).total_cmp(&weight(*a)).then(input.groups[*a].name.to_lowercase().cmp(&input.groups[*b].name.to_lowercase())));
    let left_out = kept.len().saturating_sub(NODES_MAX);
    kept.truncate(NODES_MAX);
    let index: HashMap<usize, u32> = kept.iter().enumerate().map(|(i, g)| (*g, i as u32)).collect();
    let nodes: Vec<Node> = kept
        .iter()
        .map(|g| Node { group: *g as u32, friends: friends_of[*g].clone(), seconds: seconds[*g], mine: mine.contains(&(*g as u32)), weight: weight(*g), community: 0 })
        .collect();
    // Shared friends of each pair of kept groups.
    let mut pairs: HashMap<(u32, u32), u32> = HashMap::new();
    for (_, groups) in &input.friends {
        let mut mine: Vec<u32> = groups.iter().filter_map(|g| index.get(&(*g as usize)).copied()).collect::<HashSet<_>>().into_iter().collect();
        mine.sort_unstable();
        // The heaviest groups of this friend (lowest node index: nodes are sorted by weight).
        mine.truncate(PAIRS_PER_FRIEND);
        for i in 0..mine.len() {
            for j in i + 1..mine.len() {
                *pairs.entry((mine[i], mine[j])).or_default() += 1;
            }
        }
    }
    let mut all: Vec<Link> = pairs.into_iter().map(|((a, b), shared)| Link { a, b, shared }).collect();
    all.sort_by(|x, y| y.shared.cmp(&x.shared).then(x.a.cmp(&y.a)).then(x.b.cmp(&y.b)));
    // Each node keeps its strongest links; the graph keeps the strongest of those.
    let mut per = vec![0usize; nodes.len()];
    let mut links = Vec::new();
    for l in all {
        if links.len() >= LINKS_MAX {
            break;
        }
        if per[l.a as usize] < LINKS_PER_NODE || per[l.b as usize] < LINKS_PER_NODE {
            per[l.a as usize] += 1;
            per[l.b as usize] += 1;
            links.push(l);
        }
    }
    let mut graph = Graph { view, nodes, links, communities: Vec::new(), left_out };
    let membership = communities(graph.nodes.len(), &graph.links.iter().map(|l| (l.a as usize, l.b as usize, l.shared as f64)).collect::<Vec<_>>());
    let mut sizes: Vec<Community> = Vec::new();
    for (i, c) in membership.iter().enumerate() {
        let c = *c as usize;
        if sizes.len() <= c {
            sizes.resize(c + 1, Community { size: 0, top: u32::MAX });
        }
        sizes[c].size += 1;
        // Nodes are sorted heaviest first: the first seen is the top.
        if sizes[c].top == u32::MAX {
            sizes[c].top = i as u32;
        }
        graph.nodes[i].community = c as u32;
    }
    graph.communities = sizes;
    graph
}

/// Louvain modularity clustering (as the website's presence graph): a community per node, numbered by size, largest 0.
pub fn communities(n: usize, edges: &[(usize, usize, f64)]) -> Vec<u32> {
    let mut membership: Vec<usize> = (0..n).collect();
    let mut size = n;
    let mut current: Vec<(usize, usize, f64)> = edges.iter().copied().filter(|(a, b, w)| *w > 0.0 && *a < n && *b < n).collect();
    for _level in 0..12 {
        if current.is_empty() {
            break;
        }
        let mut adjacency: Vec<HashMap<usize, f64>> = vec![HashMap::new(); size];
        let mut degree = vec![0.0f64; size];
        for (a, b, w) in &current {
            *adjacency[*a].entry(*b).or_default() += w;
            if a != b {
                *adjacency[*b].entry(*a).or_default() += w;
            }
            degree[*a] += w;
            degree[*b] += w;
        }
        let total: f64 = degree.iter().sum();
        if total <= 0.0 {
            break;
        }
        let mut community: Vec<usize> = (0..size).collect();
        let mut tot = degree.clone();
        let mut moved = false;
        for _pass in 0..20 {
            let mut improved = false;
            for i in 0..size {
                let current_c = community[i];
                let mut links: HashMap<usize, f64> = HashMap::new();
                for (j, w) in &adjacency[i] {
                    if *j != i {
                        *links.entry(community[*j]).or_default() += w;
                    }
                }
                tot[current_c] -= degree[i];
                let mut best = current_c;
                let mut best_gain = links.get(&current_c).copied().unwrap_or(0.0) - tot[current_c] * degree[i] / total;
                let mut candidates: Vec<(&usize, &f64)> = links.iter().collect();
                candidates.sort_by_key(|(c, _)| **c);
                for (c, w) in candidates {
                    let gain = w - tot[*c] * degree[i] / total;
                    if gain > best_gain + 1e-12 {
                        best = *c;
                        best_gain = gain;
                    }
                }
                tot[best] += degree[i];
                if best != current_c {
                    community[i] = best;
                    improved = true;
                    moved = true;
                }
            }
            if !improved {
                break;
            }
        }
        if !moved {
            break;
        }
        let mut renumber: HashMap<usize, usize> = HashMap::new();
        for c in &community {
            let next = renumber.len();
            renumber.entry(*c).or_insert(next);
        }
        membership = membership.iter().map(|m| renumber[&community[*m]]).collect();
        let mut merged: HashMap<(usize, usize), f64> = HashMap::new();
        for (a, b, w) in &current {
            let (x, y) = (renumber[&community[*a]], renumber[&community[*b]]);
            *merged.entry((x.min(y), x.max(y))).or_default() += w;
        }
        current = merged.into_iter().map(|((a, b), w)| (a, b, w)).collect();
        current.sort_by(|p, q| p.0.cmp(&q.0).then(p.1.cmp(&q.1)));
        size = renumber.len();
    }
    let mut sizes: HashMap<usize, usize> = HashMap::new();
    for c in &membership {
        *sizes.entry(*c).or_default() += 1;
    }
    let mut order: Vec<(usize, usize)> = sizes.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let rank: HashMap<usize, u32> = order.iter().enumerate().map(|(i, (c, _))| (*c, i as u32)).collect();
    membership.iter().map(|c| rank[c]).collect()
}

// ---------------------------------------------------------------------------------------------------------------------
// The layout.

/// A node's radius in graph units for its weight (`max` the largest): what the layout keeps apart and the window draws.
pub fn radius(weight: f32, max: f32) -> f32 {
    4.0 + 16.0 * (weight / max.max(1e-6)).clamp(0.0, 1.0).sqrt()
}

/// Positions for `graph`, settled: communities start around a ring and keep a gentle pull to their anchor (islands, not one
/// hairball), links pull by what they share, every node pushes the others near it away (a grid of cells: a few thousand
/// nodes take well under a second). `start`: earlier positions by group index, kept as the start of the same nodes so a
/// graph that grew does not jump. Deterministic.
pub fn layout(graph: &Graph, start: &HashMap<u32, [f32; 2]>) -> Vec<[f32; 2]> {
    let n = graph.nodes.len();
    if n == 0 {
        return Vec::new();
    }
    let max = graph.nodes.iter().map(|x| x.weight).fold(0.0f32, f32::max);
    let r: Vec<f32> = graph.nodes.iter().map(|x| radius(x.weight, max)).collect();
    let cs = graph.communities.len().max(1);
    let ring = 60.0 + (n as f32).sqrt() * 14.0;
    // The eight biggest communities around a ring (they are first); the small ones, often single groups, in the middle,
    // held more loosely, so they neither crowd the big ones into one arc nor draw a ring of their own.
    let big = cs.min(8);
    let anchor = |c: u32| -> [f32; 2] {
        if big <= 1 || c as usize >= big {
            return [0.0, 0.0];
        }
        let a = c as f32 / big as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        [a.cos() * ring, a.sin() * ring]
    };
    let hold = |c: u32| if (c as usize) < big { 0.06 } else { 0.02 };
    let mut p: Vec<[f32; 2]> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| start.get(&node.group).copied().unwrap_or_else(|| {
            let c = anchor(node.community);
            let a = i as f32 * 2.399_963; // the golden angle: no two start on one spot
            let d = 6.0 * (i as f32).sqrt().min(30.0);
            [c[0] + a.cos() * d, c[1] + a.sin() * d]
        }))
        .collect();
    let max_shared = graph.links.iter().map(|l| l.shared).max().unwrap_or(1).max(1) as f32;
    // Most nodes where they were (a refresh): warmed gently, so what is on screen does not jump; else a full settle.
    let warm = start.len() * 2 >= n;
    let (iterations, heat) = if warm { (120, 0.2) } else { (320, 1.0) };
    let cell = 48.0f32;
    let reach = 140.0f32;
    let mut v = vec![[0.0f32; 2]; n];
    for it in 0..iterations {
        let alpha = heat * (1.0 - it as f32 / iterations as f32);
        let mut f = vec![[0.0f32; 2]; n];
        // Repulsion and collision, among nodes in nearby cells.
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, q) in p.iter().enumerate() {
            grid.entry(((q[0] / cell).floor() as i32, (q[1] / cell).floor() as i32)).or_default().push(i);
        }
        let span = (reach / cell).ceil() as i32;
        for (i, q) in p.iter().enumerate() {
            let (cx, cy) = ((q[0] / cell).floor() as i32, (q[1] / cell).floor() as i32);
            for dx in -span..=span {
                for dy in -span..=span {
                    let Some(list) = grid.get(&(cx + dx, cy + dy)) else { continue };
                    for &j in list {
                        if j <= i {
                            continue;
                        }
                        let (mut ddx, mut ddy) = (q[0] - p[j][0], q[1] - p[j][1]);
                        let mut d2 = ddx * ddx + ddy * ddy;
                        if d2 < 1e-4 {
                            ddx = ((i * 7 + j * 13) % 17) as f32 - 8.0;
                            ddy = ((i * 11 + j * 5) % 19) as f32 - 9.0;
                            d2 = ddx * ddx + ddy * ddy + 1e-3;
                        }
                        let d = d2.sqrt();
                        if d > reach {
                            continue;
                        }
                        let mut push = 26.0 * 26.0 / d2.max(16.0);
                        let touch = r[i] + r[j] + 3.0;
                        if d < touch {
                            push += (touch - d) * 0.5;
                        }
                        let (ux, uy) = (ddx / d, ddy / d);
                        f[i][0] += ux * push;
                        f[i][1] += uy * push;
                        f[j][0] -= ux * push;
                        f[j][1] -= uy * push;
                    }
                }
            }
        }
        // Links.
        for l in &graph.links {
            let (a, b) = (l.a as usize, l.b as usize);
            let w = l.shared as f32 / max_shared;
            let want = 18.0 + 50.0 * (1.0 - w) + r[a] + r[b];
            let (dx, dy) = (p[b][0] - p[a][0], p[b][1] - p[a][1]);
            let d = (dx * dx + dy * dy).sqrt().max(0.01);
            let k = (0.05 + 0.6 * w) * (d - want) / d * 0.5;
            f[a][0] += dx * k;
            f[a][1] += dy * k;
            f[b][0] -= dx * k;
            f[b][1] -= dy * k;
        }
        // The community's anchor.
        for (i, node) in graph.nodes.iter().enumerate() {
            let c = anchor(node.community);
            let k = hold(node.community);
            f[i][0] += (c[0] - p[i][0]) * k;
            f[i][1] += (c[1] - p[i][1]) * k;
        }
        for i in 0..n {
            v[i][0] = (v[i][0] + f[i][0] * alpha) * 0.6;
            v[i][1] = (v[i][1] + f[i][1] * alpha) * 0.6;
            let speed = (v[i][0] * v[i][0] + v[i][1] * v[i][1]).sqrt();
            if speed > 30.0 {
                v[i][0] *= 30.0 / speed;
                v[i][1] *= 30.0 / speed;
            }
            p[i][0] += v[i][0];
            p[i][1] += v[i][1];
        }
    }
    p
}

/// A large made-up graph's input (screenshots and the speed test; marked as such wherever it shows): `friends` friends in
/// `groups` groups, in a few clusters, with some time spent in some of them. Deterministic.
pub fn synthetic(friends: usize, groups: usize) -> Input {
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    const WORDS: [&str; 24] = ["Moon", "Rooftop", "Neon", "Cozy", "Dance", "Avatar", "Chill", "Club", "Sleep", "Art", "Music", "Furry", "Japan", "Café", "Pixel", "Horror", "Anime", "Garden", "Night", "Talk", "Cinema", "Studio", "Lounge", "Crew"]; // i18n: not shown (made-up sample names)
    let groups_v: Vec<Seen> = (0..groups)
        .map(|i| {
            let h = (i as u64).wrapping_mul(0x9e37_79b9) >> 7;
            let (a, b) = (WORDS[(h % 24) as usize], WORDS[((h / 24) % 24) as usize]);
            Seen { id: format!("grp_{:08x}-0000-4000-8000-{:012x}", i, i), name: if a == b { format!("{a} {i}") } else { format!("{a} {b}") }, short_code: format!("{}{}", &a[..1], &b[..1]).to_uppercase(), discriminator: format!("{:04}", i % 10_000), icon_url: String::new(), member_count: Some(20 + (i as u32 * 37) % 4000), last_post: None }
        })
        .collect();
    let clusters = 9usize;
    let mut friends_v = Vec::new();
    for f in 0..friends {
        let home = (next() as usize) % clusters;
        let k = 2 + (next() as usize) % 9;
        let mut gs = Vec::new();
        for _ in 0..k {
            // Most of a friend's groups in their cluster, a few anywhere; popular groups (low index in a cluster) more often.
            let g = if next() % 5 == 0 { (next() as usize) % groups } else {
                let per = groups / clusters;
                let pick = ((next() % 1000) as f64 / 1000.0).powi(3) * per as f64;
                (home * per + pick as usize).min(groups - 1)
            };
            gs.push(g as u32);
        }
        gs.sort_unstable();
        gs.dedup();
        friends_v.push((format!("usr_{:08x}-0000-4000-8000-{:012x}", f, f), gs));
    }
    let mine = (0..6).map(|i| (i * groups / 6) as u32).collect();
    let time = (0..groups).step_by(7).map(|g| (g as u32, ((next() % 400) as i64 + 1) * 600)).collect();
    Input { groups: groups_v, friends: friends_v, mine, time, progress: Progress { friends, read: friends, hidden: 0 }, next_in: None, crawl: Crawl::default() }
}

/// A made-up graph's input shaped as a real account's (batch 1233, row 26: the 3D graph's pictures, tests and bench): a few
/// circles of friends around well-known groups, some groups everyone is in, and a long tail of groups one friend alone is in.
/// Deterministic; `friends` more or less, the ones before are the same.
pub fn crowd(friends: usize, groups: usize) -> Input {
    let mut input = synthetic(0, groups);
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    // Groups everyone knows, then each circle's own, then the tail.
    let (known, circles) = ((groups / 120).max(1), 7usize);
    let per = groups / 16;
    let tail = known + circles * per;
    for f in 0..friends {
        let home = ((next() * 1.15 * circles as f64) as usize).min(circles - 1);
        let beside = (home + 1 + (next() * 2.0) as usize) % circles;
        let many = 6 + (next().powi(2) * 60.0) as usize;
        let mut gs: Vec<u32> = Vec::new();
        for _ in 0..many {
            let (kind, pick) = (next(), next());
            let g = if kind < 0.10 {
                (pick.powi(3) * known as f64) as usize
            } else if kind < 0.62 {
                known + home * per + (pick.powf(1.7) * per as f64) as usize
            } else if kind < 0.72 {
                known + beside * per + (pick.powi(3) * per as f64) as usize
            } else {
                tail + (pick * (groups - tail) as f64) as usize
            };
            gs.push(g.min(groups - 1) as u32);
        }
        gs.sort_unstable();
        gs.dedup();
        input.friends.push((format!("usr_{f:08x}-0000-4000-8000-{f:012x}"), gs));
    }
    input.progress = Progress { friends, read: friends, hidden: 0 };
    input
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn friends_seen_most_are_read_first_then_the_list_s_order() {
        let together = HashMap::from([("c".to_string(), 50), ("b".to_string(), 900)]);
        assert_eq!(order(&ids(&["a", "b", "c", "d", "b"]), &together), ids(&["b", "c", "a", "d"]));
    }

    #[test]
    fn the_crawl_resumes_where_it_stopped_and_reads_again_only_when_old() {
        let order = ids(&["a", "b", "c"]);
        let day = 86_400;
        let now = 100 * day;
        let mut reads: Reads = HashMap::new();
        assert_eq!(next_due(&order, &reads, now, &BUDGET), Some("a"));
        reads.insert("a".into(), (now, false));
        // A restart: what was read stays read, the next one is the first never read.
        assert_eq!(next_due(&order, &reads, now + 1, &BUDGET), Some("b"));
        reads.insert("b".into(), (now - day, true));
        reads.insert("c".into(), (now - 3 * day, false));
        // b failed a day ago: not yet; c is fresh: nothing to do.
        assert_eq!(next_due(&order, &reads, now, &BUDGET), None);
        // Two days on: b's failure is tried again first.
        assert_eq!(next_due(&order, &reads, now + day, &BUDGET), Some("b"));
        reads.insert("b".into(), (now + day, false));
        // Two weeks after c was read, the oldest read is read again.
        assert_eq!(next_due(&order, &reads, now + 11 * day, &BUDGET), Some("c"));
        // Someone who left the list is never asked.
        reads.clear();
        reads.insert("gone".into(), (0, false));
        assert_eq!(next_due(&order, &reads, now, &BUDGET), Some("a"));
    }

    #[test]
    fn the_pace_is_never_a_burst() {
        let mut p = Pacer::default();
        let mut t = 1_000_000i64;
        let mut calls = 0;
        // A whole simulated day of a loop that would call at every second it may.
        for _ in 0..86_400 {
            if p.ready(t, &BUDGET) {
                calls += 1;
                p.used(t, Went::Read, &BUDGET);
            }
            t += 1;
        }
        assert!(calls <= 24 * BUDGET.per_hour as usize && calls >= 86_400 / BUDGET.every as usize - 1, "{calls}");
        // Two calls are never closer than the budget says.
        let mut p = Pacer::default();
        p.used(10, Went::Read, &BUDGET);
        assert!(!p.ready(10 + BUDGET.every - 1, &BUDGET) && p.ready(10 + BUDGET.every, &BUDGET));
        // VRChat asked to wait: nothing for a quarter of an hour.
        p.used(100, Went::Wait, &BUDGET);
        assert!(!p.ready(100 + 14 * 60, &BUDGET) && p.ready(100 + 15 * 60, &BUDGET));
        assert_eq!(p.wait(100, &BUDGET), 15 * 60);
        // An hour's bound holds even with a faster budget.
        let fast = Budget { every: 1, per_hour: 10, ..BUDGET };
        let mut p = Pacer::default();
        let n = (0..3600).filter(|s| {
            let go = p.ready(*s, &fast);
            if go {
                p.used(*s, Went::Read, &fast);
            }
            go
        }).count();
        assert_eq!(n, 10);
    }

    #[test]
    fn progress_counts_only_friends_on_the_list() {
        let reads: Reads = HashMap::from([("a".to_string(), (1, false)), ("b".to_string(), (1, true)), ("gone".to_string(), (1, false))]);
        assert_eq!(progress(&ids(&["a", "b", "c"]), &reads), Progress { friends: 3, read: 2, hidden: 1 });
    }

    #[test]
    fn time_in_a_group_s_instances_counts_each_visit_once() {
        let g = "grp_1d2e3f40-1a2b-4c3d-9e8f-0a1b2c3d4e5f";
        let inst = format!("77505~group({g})~groupAccessType(public)~region(eu)");
        assert_eq!(group_of_instance(&inst), Some(g));
        assert_eq!(group_of_instance("123~private(usr_x)"), None);
        let v = |start, world: &str, seconds, instance: &str| Visit { start, world: world.into(), seconds, instance: instance.into() };
        let visits = vec![
            // N4N0 and VRCX saw the same visit: the longest counts, once.
            v(1000, "wrld_a", 1800, &inst),
            v(1060, "wrld_a", 2400, ""),
            // Another visit an hour later.
            v(9000, "wrld_a", 600, &inst),
            // A night left open is not believed.
            v(50_000, "wrld_a", 20 * 3600, &inst),
            // Not a group's instance.
            v(1000, "wrld_b", 999, "1~friends(usr_x)"),
        ];
        assert_eq!(time_in_groups(visits), HashMap::from([(g.to_string(), 3000)]));
    }

    fn input() -> Input {
        let g = |i: usize| Seen { id: format!("grp_{i}"), name: format!("G{i}"), ..Default::default() };
        Input {
            groups: (0..6).map(g).collect(),
            friends: vec![("f0".into(), vec![0, 1]), ("f1".into(), vec![0, 1, 2]), ("f2".into(), vec![0, 2]), ("f3".into(), vec![3, 4]), ("f4".into(), vec![3, 4, 4])],
            mine: vec![1],
            time: vec![(5, 7200), (2, 1800)],
            ..Default::default()
        }
    }

    #[test]
    fn friends_view_weighs_by_friends_and_links_by_shared_friends() {
        let g = build(&input(), View::Friends);
        let weight = |id: u32| g.nodes.iter().find(|n| n.group == id).map(|n| n.weight);
        assert_eq!((weight(0), weight(1), weight(2), weight(3), weight(4), weight(5)), (Some(3.0), Some(2.0), Some(2.0), Some(2.0), Some(2.0), None));
        assert!(g.nodes.iter().find(|n| n.group == 1).unwrap().mine && !g.nodes.iter().find(|n| n.group == 0).unwrap().mine);
        let shared = |a: u32, b: u32| {
            let (x, y) = (g.nodes.iter().position(|n| n.group == a).unwrap() as u32, g.nodes.iter().position(|n| n.group == b).unwrap() as u32);
            g.links.iter().find(|l| (l.a, l.b) == (x.min(y), x.max(y))).map(|l| l.shared)
        };
        assert_eq!((shared(0, 1), shared(0, 2), shared(1, 2), shared(3, 4), shared(0, 3)), (Some(2), Some(2), Some(1), Some(2), None));
        // Two islands: {0,1,2} and {3,4}.
        let c = |id: u32| g.nodes.iter().find(|n| n.group == id).unwrap().community;
        assert!(c(0) == c(1) && c(1) == c(2) && c(3) == c(4) && c(0) != c(3));
        assert_eq!(g.communities.iter().map(|c| c.size).collect::<Vec<_>>(), vec![3, 2]);
        assert_eq!(g.nodes[g.communities[0].top as usize].group, 0);
    }

    #[test]
    fn time_view_weighs_by_hours_in_the_group_s_instances() {
        let g = build(&input(), View::Time);
        assert_eq!(g.nodes.iter().map(|n| (n.group, n.weight)).collect::<Vec<_>>(), vec![(5, 2.0), (2, 0.5)]);
    }

    #[test]
    fn a_few_thousand_groups_are_cut_to_the_most_and_a_graph_settles_the_same_way_again() {
        // More than either limit holds.
        let g = build(&synthetic(3000, 3000), View::Friends);
        assert_eq!((g.nodes.len(), g.links.len()), (NODES_MAX, LINKS_MAX));
        assert!(g.left_out > 0);
        // A few hundred show how it settles: a debug build lays thousands out for many seconds.
        let g = build(&synthetic(300, 300), View::Friends);
        assert!(g.nodes.len() > 200, "{}", g.nodes.len());
        let p = layout(&g, &HashMap::new());
        assert_eq!(p.len(), g.nodes.len());
        assert!(p.iter().all(|q| q[0].is_finite() && q[1].is_finite()));
        // The same graph settles the same way, and from the last positions it stays put more or less.
        assert_eq!(layout(&g, &HashMap::new()), p);
        let start: HashMap<u32, [f32; 2]> = g.nodes.iter().zip(&p).map(|(n, q)| (n.group, *q)).collect();
        let again = layout(&g, &start);
        let moved = again.iter().zip(&p).map(|(a, b)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()).sum::<f32>() / p.len() as f32;
        assert!(moved < 25.0, "{moved}");
    }

    #[test]
    fn the_history_gives_time_with_people_and_group_visits() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::history_store::SCHEMA).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, vrc_id) VALUES (1, 'usr_a'), (2, 'usr_b');
             INSERT INTO met VALUES (1, 100, 0, 600, ''), (1, 900, 0, 600, ''), (1, 100, 1, 1000, ''), (2, 100, 0, 60, '');
             INSERT INTO stays (start_at, world, source, seconds, name, instance) VALUES (1, 'wrld_a', 0, 60, '', '1~group(grp_1d2e3f40-1a2b-4c3d-9e8f-0a1b2c3d4e5f)'), (5, 'wrld_b', 0, 60, '', '2~friends(usr_a)');",
        )
        .unwrap();
        let (together, visits) = read_history(&conn);
        assert_eq!(together, HashMap::from([("usr_a".to_string(), 1200), ("usr_b".to_string(), 60)]));
        assert_eq!(visits.len(), 1);
    }

    /// b1216/shell [9]: the crawl keeps its last steps only, newest last, and the time left counts the next look then the
    /// budget's pace for every friend still unread.
    #[test]
    fn the_crawl_keeps_its_last_steps_and_says_the_time_left() {
        let mut c = Crawl::default();
        assert!(!c.busy(), "never opened: nothing to say");
        for i in 0..(STEPS_KEPT + 3) {
            c.note(i as i64, Did::Read { who: format!("f{i}"), groups: i as u32 });
        }
        assert_eq!(c.steps.len(), STEPS_KEPT);
        assert_eq!(c.steps.last().map(|s| s.at), Some((STEPS_KEPT + 2) as i64));
        assert_eq!(c.steps[0].at, 3, "the oldest went first");
        c.doing = Doing::Paused(Pause::RateLimited);
        assert!(c.busy());
        let p = Progress { friends: 223, read: 0, hidden: 0 };
        assert_eq!(time_left(p, 5, &BUDGET), 5 + 222 * BUDGET.every);
        assert_eq!(time_left(Progress { read: 223, ..p }, 5, &BUDGET), 0, "all read: nothing left");
        let slow = Budget { every: 1, per_hour: 60, ..BUDGET };
        assert_eq!(time_left(Progress { friends: 61, read: 1, hidden: 0 }, 0, &slow), 59, "an hour's worth goes at every");
        assert_eq!(time_left(Progress { friends: 122, read: 1, hidden: 0 }, 0, &slow), 2 * 3600, "more waits for the next hour");
        // The window gets it over the wire, older answers without it too.
        let old: Input = serde_json::from_str(r#"{"groups":[],"friends":[],"mine":[],"time":[],"progress":{"friends":1,"read":0,"hidden":0}}"#).unwrap();
        assert_eq!(old.crawl, Crawl::default());
    }
}
