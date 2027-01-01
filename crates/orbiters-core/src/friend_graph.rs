//! The friends' graph (batch 1260, owner: "a 3D graph that represent the social distance / groups of the user's friends using the
//! 'friend in common' data from vrchat"): who of the account's friends knows whom, read slowly from VRChat while the graph is open,
//! and where each stands. Pure: no network and no file.
//!
//! - **What is read**: `GET /users/{id}/mutuals/friends`, a friend at a time ([`Reader`]), those the person spends the most time with
//!   first, at [`BUDGET`]'s pace: slower than a person who opens one profile after another (each profile is three requests). What a
//!   friend shares is believed for a month, a refusal for two weeks, and a 429 stops it a quarter of an hour or as long as VRChat says.
//! - **A link** is two friends who know each other, whichever of the two said so: one who shares nothing still has a place when others
//!   name them. It is as strong as the friends those two have in common ([`map`]).
//! - **Where they stand** ([`places`]): as Explore's groups in space ([`super::group_explore::space`]); those nothing joins to the rest
//!   on a ring around, each kind in its own arc ([`Standing`]).
//!
//! - **What others read already** (batch 1262): the person's other computers (`orbiters_records::friends`) and VRCX, VRCX-0 and VRCNext on
//!   this one ([`theirs`]). Of each friend the record read last stands, with the time it was really read ([`Reader::take`]). An old one is
//!   drawn like any other and read again after those nobody ever read.
//!
//! - **One person's profile** asks for that one alone ([`Reader::in_common`], [`Reader::turn_of`]): what is known says it at once, and VRChat
//!   is asked, by the same request at the same pace, only for somebody whose record is missing, old, or counts others than VRChat now does.
//!
//! It is private: what is kept stays in the account's own folder and goes with it, and nothing here writes a name or an id anywhere else.
//! Only the person's own computers get it, over the direct link, for the same VRChat account.
pub mod theirs;

use crate::group_explore::{self as gx, space::P3, Budget, Community, Crawl, Doing, Graph, Link, Node, Pacer, Pause, Progress, View, Went};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// A request every six seconds at most, 400 an hour: 223 friends in about 22 minutes, once a month.
pub const BUDGET: Budget = Budget { every: 6, fresh_for: 30 * 86_400, failed_again: 14 * 86_400, after_refusal: 15 * 60, per_hour: 400 };
/// Pages read of one friend at most (a hundred friends in common each).
const PAGES_MAX: usize = 20;
/// A profile's record is read again for another count than VRChat's after this long: whom it does not name are in its count for good.
const RECOUNT: i64 = 86_400;
/// People who are no friends remembered at most.
const MET_MAX: usize = 64;
/// VRChat's stand-in for someone it does not name.
const NOBODY: &str = "usr_00000000-0000-0000-0000-000000000000";

/// What a friend's record holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// The friends they have in common with the account.
    pub with: Vec<String>,
    /// VRChat does not show them: not asked again soon.
    #[serde(default)]
    pub refused: bool,
    /// Who read it.
    #[serde(default)]
    pub from: Origin,
    /// The person's other computer that gave it, by its id: it goes when that one is not theirs any more. None: this one's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// Which program read a record from VRChat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Origin {
    #[default]
    N4n0,
    Vrcx,
    Vrcx0,
    Vrcx0Nanashi,
    Vrcnext,
    /// One this version does not know.
    #[serde(other)]
    Another,
}

/// A friend's record: who, when it was read (0: nobody knows, so it counts as older than any other), what it says.
pub type Record = (String, i64, Kept);

/// Why nothing is read at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access {
    #[default]
    Open,
    /// The account itself does not take part in it (VRChat's own setting).
    OwnOff,
    /// VRChat is used through another of the person's devices, whose N4N0 does not know this request yet.
    OlderThere,
}

/// What the window draws.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Input {
    /// The friends on the list, by id, in its order.
    pub friends: Vec<String>,
    /// Those read, and who of [`Input::friends`] they have in common with the account.
    pub common: Vec<(u32, Vec<u32>)>,
    pub refused: Vec<u32>,
    /// The programs whose records are drawn, beside N4N0's own; and whether another of the person's computers gave some.
    #[serde(default)]
    pub from: Vec<Origin>,
    #[serde(default)]
    pub given: bool,
    /// Drawn as they are, and to be read again.
    #[serde(default)]
    pub old: usize,
    pub access: Access,
    pub progress: Progress,
    pub crawl: Crawl,
}

/// The friends one person has in common with the account, as their profile shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InCommon {
    /// By id, in no order.
    pub with: Vec<String>,
    pub known: Known,
    /// So many more VRChat counts and does not name.
    #[serde(default)]
    pub unnamed: u32,
}

/// What [`InCommon::with`] is worth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Known {
    /// Still to be read: what is there is not all.
    #[default]
    Coming,
    All,
    /// They do not share them: those there were named by the others.
    NotShared,
    /// The account itself takes no part in it ([`Access::OwnOff`]).
    OwnOff,
    /// [`Access::OlderThere`].
    OlderThere,
    /// VRChat cannot be asked now.
    NotNow,
    /// One this version does not know.
    #[serde(other)]
    Another,
}

/// How a request ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// A page of ids; whether it was a full one (another may follow).
    Page(Vec<String>, bool),
    /// This friend does not share them, or is gone.
    Refused,
    /// Not the time to ask: VRChat said to wait (so many seconds, when it said), is down, or the session is not usable.
    Stop(Pause, i64),
    /// N4N0's own connection was busy: tried again at the next turn.
    Busy,
    /// Asked through another device that does not know the request: nobody's refusal.
    OlderThere,
}

/// What to do now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    Ask { friend: String, offset: usize },
    /// Look again in so many seconds.
    Wait(i64),
    Done,
}

/// What is known of one account's friends, and the pace it is read at.
#[derive(Clone, Debug, Default)]
pub struct Reader {
    whose: String,
    kept: HashMap<String, (i64, Kept)>,
    pacer: Pacer,
    /// Nothing is asked before.
    until: i64,
    /// Those with more than one page, as far as they were read.
    half: HashMap<String, Vec<String>>,
    /// People who are no friends, whose profiles were open: of this run alone, neither kept nor given to another computer.
    met: HashMap<String, (i64, Kept)>,
    access: Access,
    doing: Doing,
    /// Another of the person's computers reads from the front of the order: this one goes from its end.
    behind: bool,
}

/// Due to be read again, though it is drawn until then.
fn is_old(at: i64, k: &Kept, now: i64) -> bool {
    now - at >= if k.refused { BUDGET.failed_again } else { BUDGET.fresh_for }
}

impl Reader {
    /// `whose`: the account, by whatever names it for good. `until`: nothing is asked before (kept from the last time).
    pub fn of(whose: &str, kept: impl IntoIterator<Item = (String, i64, Kept)>, until: i64) -> Self {
        Reader { whose: whose.into(), kept: kept.into_iter().map(|(id, at, k)| (id, (at, k))).collect(), until, ..Default::default() }
    }
    pub fn is_of(&self, whose: &str) -> bool {
        self.whose == whose
    }
    pub fn access(&mut self, access: Access) {
        self.access = access;
    }
    pub fn behind(&mut self, behind: bool) {
        self.behind = behind;
    }
    /// Takes `records` from elsewhere in: of each friend the one read last stands, with the time it was really read. One from the time to
    /// come (a clock that is wrong) is left out. What changed.
    pub fn take(&mut self, records: impl IntoIterator<Item = Record>, now: i64) -> Vec<Record> {
        let mut new: HashMap<String, (i64, Kept)> = HashMap::new();
        for (id, at, kept) in records {
            let at = at.max(0);
            if at > now || self.kept.get(&id).is_some_and(|(have, _)| *have >= at) {
                continue;
            }
            self.kept.insert(id.clone(), (at, kept.clone()));
            new.insert(id, (at, kept));
        }
        new.into_iter().map(|(id, (at, kept))| (id, at, kept)).collect()
    }
    /// All there is.
    pub fn records(&self) -> impl Iterator<Item = (&String, i64, &Kept)> {
        self.kept.iter().map(|(id, (at, k))| (id, *at, k))
    }
    /// What other computers gave stays only from those in `computers`: who it was of that went.
    pub fn keep_given_by(&mut self, computers: &[String]) -> Vec<String> {
        let gone: Vec<String> = self.kept.iter().filter(|(_, (_, k))| k.by.as_ref().is_some_and(|by| !computers.contains(by))).map(|(id, _)| id.clone()).collect();
        gone.iter().for_each(|id| drop(self.kept.remove(id)));
        gone
    }
    /// Whose turn it is by age: never read, then refused long ago, then read long ago ([`gx::next_due`]); from the other end while another
    /// computer reads too.
    fn due(&self, order: &[String], now: i64) -> Option<String> {
        if !self.behind {
            return gx::next_due(order, &self.reads(), now, &BUDGET).map(str::to_string);
        }
        let missing = order.iter().rev().find(|f| !self.kept.contains_key(*f));
        let old = |refused: bool| order.iter().filter(|f| self.kept.get(*f).is_some_and(|(at, k)| k.refused == refused && is_old(*at, k, now))).max_by_key(|f| self.kept[*f].0);
        missing.or_else(|| old(true)).or_else(|| old(false)).cloned()
    }
    /// Nobody can be asked now.
    pub fn shut(&self) -> bool {
        self.access != Access::Open
    }
    /// A request that is about no friend.
    pub fn asked(&mut self, now: i64) {
        self.pacer.used(now, Went::Read, &BUDGET);
    }
    pub fn until(&self) -> i64 {
        self.until
    }
    /// The graph closed, or the account is not usable now.
    pub fn stands(&mut self, doing: Doing) {
        self.doing = doing;
    }

    fn reads(&self) -> gx::Reads {
        self.kept.iter().map(|(id, (at, k))| (id.clone(), (*at, k.refused))).collect()
    }

    /// Whose turn it is among `order` (the friends of now, [`gx::order`]).
    pub fn turn(&mut self, order: &[String], now: i64) -> Turn {
        if self.access != Access::Open {
            return Turn::Done;
        }
        let wait = self.pacer.wait(now, &BUDGET).max(self.until - now);
        let next = match self.half.iter().filter(|(friend, _)| order.contains(friend)).min() {
            Some((friend, with)) => Some((friend.clone(), with.len())),
            None => self.due(order, now).map(|f| (f, 0)),
        };
        match next {
            None => {
                self.doing = Doing::Done;
                Turn::Done
            }
            Some(_) if wait > 0 => Turn::Wait(wait),
            Some((friend, offset)) => {
                self.doing = Doing::Friends;
                Turn::Ask { friend, offset }
            }
        }
    }

    /// The turn of `friend` alone, whose profile is open.
    pub fn turn_of(&self, friend: &str, now: i64) -> Turn {
        match self.wait(now) {
            _ if self.shut() => Turn::Done,
            0 => Turn::Ask { friend: friend.into(), offset: self.half.get(friend).map_or(0, Vec::len) },
            wait => Turn::Wait(wait),
        }
    }

    /// Seconds until VRChat may be asked again.
    pub fn wait(&self, now: i64) -> i64 {
        self.pacer.wait(now, &BUDGET).max(self.until - now).max(0)
    }

    /// What was read of `friend`, who is none of the account's, is for this run alone.
    pub fn met(&mut self, friend: &str) {
        if let Some(read) = self.kept.remove(friend) {
            if self.met.len() >= MET_MAX {
                self.met.clear();
            }
            self.met.insert(friend.into(), read);
        }
    }

    /// Who `person` has in common with the account as far as it is known, and whether VRChat is to be asked. `count`: how many it counts
    /// now, when it said.
    pub fn in_common(&self, person: &str, count: Option<u32>, now: i64) -> (InCommon, bool) {
        let own = self.kept.get(person).or_else(|| self.met.get(person));
        let read_at = own.map_or(i64::MIN, |(at, _)| *at);
        let mut with = own.map_or_else(Vec::new, |(_, k)| k.with.clone());
        let counted = with.len() as u32;
        // (Whoever named them since; of one who shares nothing, whoever ever did: their own record says nothing of it.)
        let since = own.filter(|(_, k)| !k.refused).map_or(i64::MIN, |(at, _)| *at);
        with.extend(self.kept.iter().filter(|(id, (at, k))| *id != person && *at > since && k.with.iter().any(|w| w == person)).map(|(id, _)| id.clone()));
        with.sort_unstable();
        with.dedup();
        let of_today = now - read_at.max(0) < RECOUNT;
        let other_count = |k: &Kept| !k.refused && !of_today && count.is_some_and(|n| n != counted);
        let due = own.is_none_or(|(at, k)| is_old(*at, k, now) || other_count(k));
        let known = match (self.access, own) {
            (Access::OwnOff, _) => Known::OwnOff,
            (Access::OlderThere, _) => Known::OlderThere,
            _ if due => Known::Coming,
            (_, Some((_, k))) if k.refused => Known::NotShared,
            _ => Known::All,
        };
        let unnamed = if known == Known::All && of_today { count.unwrap_or(0).saturating_sub(counted) } else { 0 };
        (InCommon { with, known, unnamed }, due && !self.shut())
    }

    /// Whether anything was read of `person`.
    pub fn knows(&self, person: &str) -> bool {
        self.kept.contains_key(person) || self.met.contains_key(person)
    }

    /// Whether `person` does not share theirs, as last read.
    pub fn refuses(&self, person: &str) -> bool {
        self.kept.get(person).or_else(|| self.met.get(person)).is_some_and(|(_, k)| k.refused)
    }

    /// The request for `friend` ended so: what is to be kept of them, if anything.
    pub fn took(&mut self, friend: &str, answer: Answer, now: i64) -> Option<Kept> {
        let keep = |r: &mut Self, kept: Kept| {
            r.half.remove(friend);
            r.kept.insert(friend.into(), (now, kept.clone()));
            Some(kept)
        };
        let (went, kept) = match answer {
            Answer::Page(ids, full) => {
                let mut with = self.half.remove(friend).unwrap_or_default();
                let page = with.len() / 100 + 1;
                with.extend(ids);
                if full && page < PAGES_MAX {
                    self.half.insert(friend.into(), with);
                    (Went::Read, None)
                } else {
                    with.retain(|id| id != NOBODY && crate::vrchat_accounts::is_user_id(id));
                    (Went::Read, keep(self, Kept { with, ..Default::default() }))
                }
            }
            Answer::Refused => (Went::Failed, keep(self, Kept { refused: true, ..Default::default() })),
            Answer::Busy => (Went::Failed, None),
            Answer::OlderThere => {
                self.access = Access::OlderThere;
                (Went::Failed, None)
            }
            Answer::Stop(why, seconds) => {
                self.until = now + BUDGET.after_refusal.max(seconds);
                self.doing = Doing::Paused(why);
                (Went::Wait, None)
            }
        };
        self.pacer.used(now, went, &BUDGET);
        kept
    }

    /// What the window draws of `friends`; nothing for another account than `whose`.
    pub fn input(&self, whose: &str, friends: &[String], now: i64) -> Input {
        let mut input = Input { friends: friends.to_vec(), ..Default::default() };
        if !self.is_of(whose) {
            return input;
        }
        let index: HashMap<&str, u32> = friends.iter().enumerate().map(|(i, f)| (f.as_str(), i as u32)).collect();
        for (i, f) in friends.iter().enumerate() {
            if let Some((at, k)) = self.kept.get(f) {
                input.old += usize::from(is_old(*at, k, now));
                input.given |= k.by.is_some();
                if k.by.is_none() && !matches!(k.from, Origin::N4n0 | Origin::Another) && !input.from.contains(&k.from) {
                    input.from.push(k.from);
                }
            }
            match self.kept.get(f) {
                Some((_, k)) if k.refused => input.refused.push(i as u32),
                Some((_, k)) => input.common.push((i as u32, k.with.iter().filter_map(|id| index.get(id.as_str()).copied()).filter(|j| *j != i as u32).collect())),
                None => {}
            }
        }
        input.from.sort_unstable();
        input.progress = gx::progress(friends, &self.reads());
        input.access = self.access;
        input.crawl.doing = self.doing;
        input.crawl.next_at = now + self.pacer.wait(now, &BUDGET).max(self.until - now).max(0);
        input
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The graph.

/// Where a friend stands, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    /// Among those they know.
    Among,
    /// They know someone here, but nothing joins them to the rest: beside the picture.
    Aside,
    /// They were asked, and know none of the others.
    NoneInCommon,
    /// They do not share their friends in common, and nobody else named them.
    NotShared,
    /// Not asked yet.
    NotAsked,
}

/// Who knows whom.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    /// Those with a link; a node's `group` is its index in [`Input::friends`].
    pub graph: Graph,
    /// Of every friend.
    pub standing: Vec<Standing>,
    /// Whom of the others each knows, all of them: the picture has the strongest links alone.
    pub knows: Vec<Vec<u32>>,
}

/// The links a person keeps in the picture (the strongest).
const LINKS_PER_PERSON: usize = 7;
const LINKS_MAX: usize = 9_000;

impl Map {
    pub fn count(&self, standing: Standing) -> usize {
        self.standing.iter().filter(|s| **s == standing).count()
    }
}

pub fn map(input: &Input) -> Map {
    let n = input.friends.len();
    let mut knows: Vec<HashSet<u32>> = vec![HashSet::new(); n];
    for (a, with) in &input.common {
        for b in with.iter().filter(|b| **b != *a && (**b as usize) < n && (*a as usize) < n) {
            knows[*a as usize].insert(*b);
            knows[*b as usize].insert(*a);
        }
    }
    let lists: Vec<Vec<u32>> = knows.iter().map(|k| { let mut v: Vec<u32> = k.iter().copied().collect(); v.sort_unstable(); v }).collect();
    let most = lists.iter().map(Vec::len).max().unwrap_or(0).max(1) as f32;
    // Those who know the most first, as everywhere a graph is read.
    let mut linked: Vec<u32> = (0..n as u32).filter(|i| !lists[*i as usize].is_empty()).collect();
    linked.sort_by_key(|i| (std::cmp::Reverse(lists[*i as usize].len()), *i));
    let mut node = vec![u32::MAX; n];
    linked.iter().enumerate().for_each(|(k, i)| node[*i as usize] = k as u32);
    let mut nodes: Vec<Node> = linked
        .iter()
        // (Faces are all about as large: from three fifths of the largest up.)
        .map(|i| Node { group: *i, friends: Vec::new(), seconds: 0, mine: false, weight: 0.3 + 0.7 * lists[*i as usize].len() as f32 / most, community: 0 })
        .collect();
    let mut all: Vec<Link> = Vec::new();
    for (a, list) in lists.iter().enumerate() {
        for b in list.iter().filter(|b| **b as usize > a) {
            let (x, y) = (node[a], node[*b as usize]);
            all.push(Link { a: x.min(y), b: x.max(y), shared: 1 + both(list, &lists[*b as usize]) });
        }
    }
    // The groups come from everything that is known, the picture has the strongest links of each.
    let groups = gx::communities(nodes.len(), &all.iter().map(|l| (l.a as usize, l.b as usize, f64::from(l.shared))).collect::<Vec<_>>());
    let mut communities: Vec<Community> = Vec::new();
    for (i, c) in groups.iter().enumerate() {
        let c = *c as usize;
        if communities.len() <= c {
            communities.resize(c + 1, Community { size: 0, top: u32::MAX });
        }
        communities[c].size += 1;
        communities[c].top = communities[c].top.min(i as u32);
        nodes[i].community = c as u32;
    }
    all.sort_by(|x, y| y.shared.cmp(&x.shared).then(x.a.cmp(&y.a)).then(x.b.cmp(&y.b)));
    let mut per = vec![0usize; nodes.len()];
    let mut links = Vec::new();
    for l in all {
        if links.len() < LINKS_MAX && (per[l.a as usize] < LINKS_PER_PERSON || per[l.b as usize] < LINKS_PER_PERSON) {
            per[l.a as usize] += 1;
            per[l.b as usize] += 1;
            links.push(l);
        }
    }
    let graph = Graph { view: View::Friends, nodes, links, communities, left_out: 0 };
    let mut standing = vec![Standing::NotAsked; n];
    input.common.iter().filter(|(i, _)| (*i as usize) < n).for_each(|(i, _)| standing[*i as usize] = Standing::NoneInCommon);
    input.refused.iter().filter(|i| (**i as usize) < n).for_each(|i| standing[*i as usize] = Standing::NotShared);
    for (node, island) in graph.nodes.iter().zip(gx::space::apart(&graph)) {
        standing[node.group as usize] = if island.is_some() { Standing::Aside } else { Standing::Among };
    }
    Map { graph, standing, knows: lists }
}

/// How many are in both sorted lists.
fn both(a: &[u32], b: &[u32]) -> u32 {
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => (i, j, n) = (i + 1, j + 1, n + 1),
        }
    }
    n
}

/// Every friend's place in space. `start`: the places of now, by the friend's index: those among the others stay about there while
/// more is read (none: laid out anew, always the same way).
pub fn places(map: &Map, start: &HashMap<u32, P3>) -> Vec<P3> {
    let mut out = vec![[0.0f32; 3]; map.standing.len()];
    // Those among the others, as a graph of their own.
    let mut index = vec![u32::MAX; map.graph.nodes.len()];
    let mut nodes = Vec::new();
    for (i, node) in map.graph.nodes.iter().enumerate().filter(|(_, x)| map.standing[x.group as usize] == Standing::Among) {
        index[i] = nodes.len() as u32;
        nodes.push(node.clone());
    }
    let inside = |i: u32| index[i as usize] != u32::MAX;
    let links = map.graph.links.iter().filter(|l| inside(l.a) && inside(l.b)).map(|l| Link { a: index[l.a as usize], b: index[l.b as usize], shared: l.shared }).collect();
    // (The communities keep their numbers; one that stands aside is empty here.)
    let mut communities: Vec<Community> = map.graph.communities.iter().map(|c| Community { size: 0, top: c.top }).collect();
    for (i, node) in nodes.iter().enumerate() {
        let c = &mut communities[node.community as usize];
        if c.size == 0 {
            c.top = i as u32;
        }
        c.size += 1;
    }
    // Numbered again by size, as the layout reads them.
    let mut order: Vec<usize> = (0..communities.len()).filter(|c| communities[*c].size > 0).collect();
    order.sort_by_key(|c| (std::cmp::Reverse(communities[*c].size), *c));
    let mut number = vec![0u32; communities.len()];
    order.iter().enumerate().for_each(|(k, c)| number[*c] = k as u32);
    nodes.iter_mut().for_each(|n| n.community = number[n.community as usize]);
    let main = Graph { view: View::Friends, links, communities: order.iter().map(|c| communities[*c].clone()).collect(), nodes, left_out: 0 };
    let laid = gx::space::layout(&main, start);
    let mut reach = 60.0f32;
    for (node, p) in main.nodes.iter().zip(&laid) {
        out[node.group as usize] = *p;
        reach = reach.max((p[0] * p[0] + p[2] * p[2]).sqrt());
    }
    // The others around them, in rows, each kind after the other in the list's order.
    let mut around: Vec<(Standing, u32, u32)> = (0..map.standing.len() as u32).filter(|i| map.standing[*i as usize] != Standing::Among).map(|i| (map.standing[i as usize], 0, i)).collect();
    let community: HashMap<u32, u32> = map.graph.nodes.iter().map(|n| (n.group, n.community)).collect();
    around.iter_mut().filter(|a| a.0 == Standing::Aside).for_each(|a| a.1 = community.get(&a.2).copied().unwrap_or(0));
    around.sort_unstable();
    let mut row = if main.nodes.is_empty() { 40.0 } else { reach + 70.0 };
    let mut left = around.as_slice();
    while !left.is_empty() {
        let fits = ((std::f32::consts::TAU * row / STEP) as usize).max(1);
        let (now, then) = left.split_at(fits.min(left.len()));
        // A row that is not full keeps its step: an arc.
        let step = std::f32::consts::TAU / fits as f32;
        for (k, (_, _, i)) in now.iter().enumerate() {
            let a = (k as f32 - 0.5 * (now.len() - 1) as f32) * step + std::f32::consts::FRAC_PI_2;
            out[*i as usize] = [row * a.cos(), 0.0, row * a.sin()];
        }
        left = then;
        row += STEP;
    }
    out
}

/// Between two on the ring, and two rows.
const STEP: f32 = 34.0;

/// Made-up friends (pictures, tests, the bench): `friends` of them in a few circles, the first `asked` of them read, one in
/// `refuses` not sharing (0: all do). Deterministic.
pub fn made_up(friends: usize, asked: usize, refuses: usize) -> Input {
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let circles = (friends / 32).clamp(3, 14);
    // Some know nobody, a pair knows only each other, the rest are in a circle and a few in two.
    let home: Vec<Option<usize>> = (0..friends).map(|i| (i % 19 != 7).then(|| ((next().powf(1.4)) * circles as f64) as usize)).collect();
    let second: Vec<Option<usize>> = (0..friends).map(|_| (next() < 0.14).then(|| (next() * circles as f64) as usize)).collect();
    let mut with: Vec<Vec<u32>> = vec![Vec::new(); friends];
    for a in 0..friends {
        for b in a + 1..friends {
            let (Some(x), Some(y)) = (home[a], home[b]) else { continue };
            let near = x == y || second[a] == Some(y) || second[b] == Some(x);
            // (A circle of a large list is large: each knows about as many.)
            let chance = if near { (18.0 / (friends as f64 / circles as f64)).min(0.62) } else { 0.8 / friends as f64 };
            if next() < chance {
                with[a].push(b as u32);
                with[b].push(a as u32);
            }
        }
    }
    let refused = |i: usize| refuses > 0 && if refuses == 1 { i % 9 != 0 } else { i % refuses == 1 };
    let asked = asked.min(friends);
    let mut input = Input { friends: (0..friends).map(|f| format!("usr_{f:08x}-0000-4000-8000-{f:012x}")).collect(), ..Default::default() };
    for (i, list) in with.into_iter().enumerate().take(asked) {
        if refused(i) { input.refused.push(i as u32) } else { input.common.push((i as u32, list)) }
    }
    input.progress = Progress { friends, read: asked, hidden: input.refused.len() };
    input.crawl.doing = if asked == friends { Doing::Done } else { Doing::Friends };
    input
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(i: usize) -> String {
        format!("usr_{i:08x}-0000-4000-8000-{i:012x}")
    }
    fn list(n: usize) -> Vec<String> {
        (0..n).map(id).collect()
    }

    /// A graph left open: never two requests closer than the budget, none at all while VRChat said to wait, a refusal is not asked
    /// about again for two weeks nor an answer for a month, and a friend with more than a page is read to its end, a page a turn.
    #[test]
    fn it_reads_at_its_pace_stops_when_told_and_asks_nobody_twice() {
        let friends = list(223);
        let mut r = Reader::of("me", [], 0);
        let (mut now, start) = (1_000_000i64, 1_000_000i64);
        let (mut asked, mut stopped): (Vec<(i64, String, usize)>, i64) = (Vec::new(), 0);
        loop {
            match r.turn(&friends, now) {
                Turn::Done => break,
                Turn::Wait(s) => now += s.max(1),
                Turn::Ask { friend, offset } => {
                    if stopped == 0 && asked.len() == 50 {
                        // A 429 that names twenty minutes.
                        stopped = now;
                        assert_eq!(r.took(&friend, Answer::Stop(Pause::RateLimited, 1200), now), None);
                        assert_eq!(r.input("me", &friends, now).crawl.doing, Doing::Paused(Pause::RateLimited));
                        continue;
                    }
                    asked.push((now, friend.clone(), offset));
                    let i = friends.iter().position(|f| *f == friend).unwrap();
                    let answer = match i {
                        5 if offset < 200 => Answer::Page(list(100), true),
                        _ if i % 4 == 0 => Answer::Refused,
                        _ => Answer::Page(vec![id((i + 1) % 223), NOBODY.into()], false),
                    };
                    r.took(&friend, answer, now);
                }
            }
            assert!(now < start + 100_000, "it ends");
        }
        assert_eq!(asked.len(), 225, "one a friend, and two more pages");
        assert_eq!(asked.iter().filter(|a| a.1 == friends[5]).map(|a| a.2).collect::<Vec<_>>(), [0, 100, 200]);
        assert!(asked.windows(2).all(|w| w[1].0 - w[0].0 >= BUDGET.every));
        assert!(asked.iter().all(|a| a.0 <= stopped || a.0 >= stopped + 1200), "nothing while VRChat said to wait");
        assert!(asked.iter().all(|a| asked.iter().filter(|b| (a.0..a.0 + 3600).contains(&b.0)).count() <= BUDGET.per_hour as usize));
        // Another start, from what was kept.
        let kept = |r: &Reader| r.kept.iter().map(|(id, (at, k))| (id.clone(), *at, k.clone())).collect::<Vec<_>>();
        let mut again = Reader::of("me", kept(&r), 0);
        assert_eq!(again.turn(&friends, now + 13 * 86_400), Turn::Done);
        assert!(matches!(again.turn(&friends, now + 15 * 86_400), Turn::Ask { friend, .. } if friends.iter().position(|f| *f == friend).unwrap() % 4 == 0), "a refusal, two weeks on");
        assert!(!r.kept[&friends[1]].1.with.contains(&NOBODY.to_string()));
    }

    /// Of two records of a friend the one read last stands, whichever came first and whoever read it; one from the time to come is
    /// none. What a computer gave goes with it. Two computers begin at different ends, and nobody waits for an old record to be read again.
    #[test]
    fn the_newer_record_stands_with_its_own_time_and_two_do_not_read_the_same() {
        let friends = list(6);
        let (day, now) = (86_400, 1_800_000_000);
        let with = |i: usize, by: &str| Kept { with: vec![id(i)], by: (!by.is_empty()).then(|| by.into()), ..Default::default() };
        let mut r = Reader::of("me", [(id(0), now - 9 * day, with(1, "")), (id(1), now - 2 * day, with(0, ""))], 0);
        let refused = Kept { refused: true, by: Some("b".into()), ..Default::default() };
        let new = r.take([(id(0), now - 3 * day, with(2, "b")), (id(1), now - 5 * day, refused.clone()), (id(2), now - 20 * day, refused), (id(3), now + day, with(0, "b")), (id(4), now - 60 * day, with(0, "c"))], now);
        assert_eq!(new.len(), 3);
        assert_eq!(r.kept[&id(0)], (now - 3 * day, with(2, "b")));
        assert_eq!(r.kept[&id(1)], (now - 2 * day, with(0, "")));
        let input = r.input("me", &friends, now);
        assert_eq!((input.common.len(), input.refused.len(), input.old, input.given), (3, 1, 2, true));
        // Never read first: 3 and 5; then the refusal, then the one two months old.
        let mut front = r.clone();
        r.behind(true);
        assert_eq!((front.turn(&friends, now), r.turn(&friends, now)), (Turn::Ask { friend: id(3), offset: 0 }, Turn::Ask { friend: id(5), offset: 0 }));
        front.take([(id(3), now, with(0, "b")), (id(5), now, with(0, "b"))], now);
        assert_eq!(front.turn(&friends, now), Turn::Ask { friend: id(2), offset: 0 });
        assert_eq!(front.keep_given_by(&["c".into()]).len(), 4);
        assert!(front.kept.contains_key(&id(4)) && !front.kept.contains_key(&id(0)));
    }

    #[test]
    fn another_account_is_shown_nothing_of_it_and_an_older_device_is_no_refusal() {
        let friends = list(3);
        let mut r = Reader::of("me", [(id(0), 5, Kept { with: vec![id(1)], ..Default::default() }), (id(2), 5, Kept { refused: true, ..Default::default() })], 0);
        assert_eq!(r.input("me", &friends, 10).common, vec![(0, vec![1])]);
        let other = r.input("someone else", &friends, 10);
        assert!(other.common.is_empty() && other.refused.is_empty() && other.progress.read == 0);
        assert_eq!(r.turn(&friends, 10), Turn::Ask { friend: id(1), offset: 0 });
        assert_eq!(r.took(&id(1), Answer::OlderThere, 10), None);
        assert_eq!((r.turn(&friends, 100), r.input("me", &friends, 100).access, r.kept.len()), (Turn::Done, Access::OlderThere, 2));
    }

    /// A profile: nobody known is asked about again, somebody missing, old or counted otherwise is; what the others say of them shows
    /// meanwhile. Somebody who is no friend is in nothing that is kept or given away.
    #[test]
    fn a_profile_asks_for_what_is_not_known_and_for_nothing_else() {
        let (day, now) = (86_400, 1_800_000_000);
        let with = |ids: &[usize]| Kept { with: ids.iter().map(|i| id(*i)).collect(), ..Default::default() };
        let refused = Kept { refused: true, ..Default::default() };
        let mut r = Reader::of("me", [(id(0), now - 2 * day, with(&[1, 2])), (id(1), now - day, with(&[0, 3])), (id(2), now - 3 * day, refused), (id(4), now - 40 * day, with(&[5]))], 0);
        let of = |r: &Reader, i: usize, count| { let (c, ask) = r.in_common(&id(i), count, now); (c.with, c.known, c.unnamed, ask) };
        assert_eq!(of(&r, 0, None), (vec![id(1), id(2)], Known::All, 0, false));
        assert_eq!(of(&r, 0, Some(2)), (vec![id(1), id(2)], Known::All, 0, false));
        assert_eq!(of(&r, 0, Some(3)), (vec![id(1), id(2)], Known::Coming, 0, true), "VRChat counts others by now");
        assert_eq!(of(&r, 2, Some(9)), (vec![id(0)], Known::NotShared, 0, false), "named by one who read since");
        assert_eq!(of(&r, 3, None), (vec![id(1)], Known::Coming, 0, true));
        let mut later = Reader::of("me", [(id(0), now - 2 * day, with(&[1, 2]))], 0);
        later.took(&id(2), Answer::Refused, now);
        assert_eq!(of(&later, 2, None), (vec![id(0)], Known::NotShared, 0, false), "named before they were asked");
        assert_eq!(of(&r, 4, None), (vec![id(5)], Known::Coming, 0, true), "older than a month");
        // Read: two of whom VRChat names one; not asked again for that.
        assert_eq!(r.turn_of(&id(7), now), Turn::Ask { friend: id(7), offset: 0 });
        r.took(&id(7), Answer::Page(vec![id(1), NOBODY.into()], false), now);
        r.met(&id(7));
        assert_eq!(of(&r, 7, Some(2)), (vec![id(1)], Known::All, 1, false));
        assert!(matches!(r.turn_of(&id(8), now + 1), Turn::Wait(_)), "at the graph's pace");
        assert!(r.records().all(|(who, ..)| *who != id(7)));
        r.access(Access::OwnOff);
        assert_eq!((of(&r, 3, None).1, of(&r, 3, None).3, r.turn_of(&id(3), now + 60)), (Known::OwnOff, false, Turn::Done));
    }

    /// Those who know each other stand nearer than those who do not, the same way at every opening; who has no place among them is
    /// around them, for what they are; and one who shares nothing is placed by those who name them.
    #[test]
    fn people_who_know_each_other_stand_together_and_the_rest_around() {
        let input = made_up(223, 223, 6);
        let m = map(&input);
        let p = places(&m, &HashMap::new());
        assert_eq!(p, places(&map(&input), &HashMap::new()));
        assert!(p.len() == 223 && p.iter().flatten().all(|v| v.is_finite()));
        let far = |a: usize, b: usize| (0..3).map(|k| (p[a][k] - p[b][k]).powi(2)).sum::<f32>().sqrt();
        let among: Vec<&Node> = m.graph.nodes.iter().filter(|n| m.standing[n.group as usize] == Standing::Among).collect();
        assert!(among.len() > 150 && m.graph.communities.iter().filter(|c| c.size > 8).count() >= 3);
        let (mut same, mut other) = ((0.0, 0), (0.0, 0));
        for (i, a) in among.iter().enumerate() {
            for b in &among[i + 1..] {
                let sum = if a.community == b.community { &mut same } else { &mut other };
                *sum = (sum.0 + far(a.group as usize, b.group as usize), sum.1 + 1);
            }
        }
        assert!(same.0 / same.1 as f32 * 1.6 < other.0 / other.1 as f32);
        let reach = among.iter().map(|n| { let q = p[n.group as usize]; q[0].hypot(q[2]) }).fold(0.0f32, f32::max);
        for (i, s) in m.standing.iter().enumerate().filter(|(_, s)| **s != Standing::Among) {
            assert!(p[i][0].hypot(p[i][2]) > reach + 20.0, "{s:?}");
        }
        for (i, q) in p.iter().enumerate() {
            assert!(p[..i].iter().all(|o| (0..3).map(|k| (q[k] - o[k]).powi(2)).sum::<f32>() > 16.0), "{i} on another");
        }
        let named = input.refused.iter().filter(|i| m.standing[**i as usize] == Standing::Among).count();
        assert!(named > 0 && m.count(Standing::NotShared) + named == input.refused.len() && m.count(Standing::NoneInCommon) > 0);
        // Nobody read yet, and nobody at all.
        let none = made_up(40, 0, 0);
        assert!(places(&map(&none), &HashMap::new()).iter().flatten().all(|v| v.is_finite()) && map(&none).count(Standing::NotAsked) == 40);
        assert!(places(&map(&Input::default()), &HashMap::new()).is_empty());
    }
}
