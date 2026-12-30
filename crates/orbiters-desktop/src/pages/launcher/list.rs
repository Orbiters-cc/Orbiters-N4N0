//! The friends list as rows, without drawing, in VRCNext's sections (REQUEST20 3, Enzo: "the online friends (actively in
//! the game), the web active friends and the offline friends to be separated, in the same exact way it is in VRCNext"):
//! first the favourites who are in the game (one section, split by favourite group when two or more groups have someone
//! in it), then the others in the game, those active on the website (or the companion app) but not in the game, and the
//! offline ones, and last the service accounts (batch 1205: Orbiters', Furality's), in that section only whatever their
//! presence. A favourite who is not in the game is in their presence section only, and nobody shows twice. Each
//! section is a header with its count and its people unless folded (remembered; Offline starts folded, as VRCNext's
//! does); a section with nobody says nothing. A search keeps the people it finds in the sections they are in, opens the
//! folded ones and drops the sections left empty. Only the rows in view are drawn ([`visible`]); a refresh keeps the
//! first row in view where it was ([`anchored`]). The boops and invite requests received come first, rows of the same
//! list ([`with_received`]): one list, one scroll (REQUEST18 1).
//!
//! Friends in the same instance stand together (batch 1260, [`together`]): inside each section, under a line that names the
//! instance, at the place of the first of them. The search also goes through the friends' bios, and says which words of a note
//! or a bio it found ([`found_in`]).

use orbiters_core::friend_bios::Bios;
use orbiters_core::launcher::{Friend, FriendGroup, GroupKind, InviteKind, LauncherState, Place, Presence, Whereabouts};
use orbiters_i18n::tr;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// A section's header and a person's row.
pub const HEADER_H: f32 = 34.0;
pub const PERSON_H: f32 = 58.0;
/// The line over friends who are in the same instance, and the room under the last of them.
pub const TOGETHER_H: f32 = 34.0;
pub const TOGETHER_FOOT: f32 = 6.0;
/// The heading over two or more received rows (what they are, how many), and one received row (a boop, an invite request)
/// with the gap under it.
pub const GOT_HEAD_H: f32 = 28.0;
pub const GOT_H: f32 = 54.0;
/// "Want to play with you" section header and one horizontal row (4 profile pics) above the friend list (batch 1211).
pub const PLAY_HEAD_H: f32 = 30.0;
pub const PLAY_ROW_H: f32 = 82.0;
pub const PLAY_COLS: usize = 4;

/// The sections' keys (what a fold remembers): a favourite group's own is its id (`group_0`…).
pub const FAVOURITES: &str = "favourites";
pub const OTHER_FAVOURITES: &str = "favourites-other";
pub const IN_GAME: &str = "in-game";
pub const WEBSITE: &str = "website";
pub const OFFLINE: &str = "offline";
/// The VRChat accounts of organisations and bots (batch 1205): last, under Offline.
pub const SERVICE: &str = "service";

/// What a section is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// The favourites in the game, all their groups together.
    Favourites,
    /// One favourite group's people in the game, under [`Section::Favourites`] when two or more groups have someone.
    FavouriteGroup,
    /// Favourites in the game whose group the account no longer lists (VRCNext's "Other").
    OtherFavourites,
    InGame,
    Website,
    Offline,
    /// The service accounts ([`orbiters_core::service_accounts`]): in no other section, whatever their presence.
    Service,
}

impl Section {
    /// Drawn indented, inside the favourites.
    pub fn nested(self) -> bool {
        matches!(self, Section::FavouriteGroup | Section::OtherFavourites)
    }
}

/// Whether a person's row is one of several in the same instance, under a [`Row::Together`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tie {
    #[default]
    None,
    With,
    /// The last of them.
    Last,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Header {
        /// The section's key ([`FAVOURITES`], a favourite group's id, [`IN_GAME`]…): what folds it.
        group: String,
        section: Section,
        /// The favourite group's own name (empty for the others).
        name: String,
        /// People in it (found by the search, while one is typed).
        count: usize,
        folded: bool,
    },
    Person {
        /// The key of the section the row is in.
        group: String,
        /// Index in [`LauncherState::friends`].
        friend: usize,
        tie: Tie,
    },
    /// Over the friends of a section who are in one instance.
    Together {
        group: String,
        place: Box<Place>,
        /// How many friends are there, in every section, and those who are not right under this line.
        count: usize,
        elsewhere: Vec<usize>,
    },
    /// Over two or more received rows: how many, and how many of them are boops.
    GotHead { count: usize, boops: usize },
    /// A boop or an invite request received, by its notification id.
    Got { id: String },
    /// "Dismiss all" just put this many boops away: its Undo, for a few seconds (batch 1203).
    Undone { count: usize },
    /// Heading above the "Want to play with you" profile-picture grid (only shown when non-empty).
    PlayIntentHead { count: usize },
    /// One row (up to `PLAY_COLS` profile pictures) of the "Want to play with you" grid inside the single list scroll.
    PlayIntentRow { row: usize, items: Vec<(String, i64)> },
}

impl Row {
    pub fn height(&self) -> f32 {
        match self {
            Row::Header { .. } => HEADER_H,
            Row::Person { tie, .. } => PERSON_H + if *tie == Tie::Last { TOGETHER_FOOT } else { 0.0 },
            Row::Together { .. } => TOGETHER_H,
            Row::GotHead { .. } | Row::Undone { .. } => GOT_HEAD_H,
            Row::Got { .. } => GOT_H,
            Row::PlayIntentHead { .. } => PLAY_HEAD_H,
            Row::PlayIntentRow { .. } => PLAY_ROW_H,
        }
    }

    /// What tells a row from the others across refreshes.
    pub fn key(&self, state: &LauncherState) -> String {
        match self {
            Row::Header { group, .. } => format!("h:{group}"),
            Row::Together { group, place, .. } => format!("t:{group}:{}:{}", place.world_id, place.instance_id),
            Row::Person { group, friend, .. } => format!("p:{group}:{}", state.friends.get(*friend).map_or("", |f| f.id.as_str())),
            Row::GotHead { .. } => "gh".into(),
            Row::Undone { .. } => "undone".into(),
            Row::Got { id } => format!("g:{id}"),
            Row::PlayIntentHead { .. } => "play-head".into(),
            Row::PlayIntentRow { row, .. } => format!("play-row:{row}"),
        }
    }
}

/// Whether `friend` is what `query` (already lower case, trimmed) looks for: their name, status line, the world
/// they are in, or the account's note about them.
pub fn matches(friend: &Friend, query: &str) -> bool {
    query.is_empty() || matches_shown(friend, query) || plain(&friend.note).contains(query)
}

/// By what the row itself says.
fn matches_shown(friend: &Friend, query: &str) -> bool {
    let has = |s: &str| plain(s).contains(query);
    has(&friend.name) || has(&friend.status_text) || matches!(&friend.whereabouts, Whereabouts::World(place) if has(&place.world_name))
}

/// `text` as it is searched: lower case, its lines and runs of spaces as one space.
pub fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Where a search found someone whose row does not say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Note(String),
    Bio(String),
}

/// The words of the account's note, or of their bio, that `query` (as [`plain`] makes it) found, with what is around them; none
/// where the row itself shows why it is there.
pub fn found_in(friend: &Friend, bio: Option<&String>, query: &str) -> Option<Found> {
    if query.is_empty() || matches_shown(friend, query) {
        return None;
    }
    excerpt(&friend.note, query).map(Found::Note).or_else(|| excerpt(bio?, query).map(Found::Bio))
}

/// The part of `text` around the first `query` in it.
fn excerpt(text: &str, query: &str) -> Option<String> {
    const BEFORE: usize = 14;
    const MOST: usize = 90;
    let text: Vec<char> = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    // (A letter may be written by several in lower case: whose each is, is kept.)
    let (mut low, mut whose) = (String::new(), Vec::new());
    for (i, c) in text.iter().enumerate() {
        for l in c.to_lowercase() {
            whose.extend(std::iter::repeat_n(i, l.len_utf8()));
            low.push(l);
        }
    }
    let at = whose[low.find(query)?];
    let mut from = at.saturating_sub(BEFORE);
    // From a word's beginning.
    if from > 0 {
        from = (from..at).find(|i| text[*i] == ' ').map_or(from, |i| i + 1);
    }
    let words: String = text[from..].iter().take(MOST).collect();
    Some(if from > 0 { format!("…{words}") } else { words })
}

/// Whether the list knows who is in the game: a copy without presence (VRCX's database) does not, and then the
/// favourites hold every favourite (else they would all be "offline" and the favourites empty).
fn knows_presence(state: &LauncherState) -> bool {
    !state.friends.iter().all(|f| f.whereabouts == Whereabouts::Unknown)
}

/// The rows of the list for `query` with the sections in `folded` closed.
pub fn rows(state: &LauncherState, query: &str, folded: &HashSet<String>) -> Vec<Row> {
    rows_kept(state, query, folded, &|_| true)
}

/// [`rows`] of the friends `keep` keeps alone (batch 1213: those with Orbiters - N4N0), each section counting them alone and none left empty.
pub fn rows_kept(state: &LauncherState, query: &str, folded: &HashSet<String>, keep: &dyn Fn(&Friend) -> bool) -> Vec<Row> {
    rows_found(state, query, folded, &|f, query| keep(f) && matches(f, query))
}

/// The rows of those `matches` takes for the query.
fn rows_found(state: &LauncherState, query: &str, folded: &HashSet<String>, matches: &dyn Fn(&Friend, &str) -> bool) -> Vec<Row> {
    let query = plain(query);
    let searching = !query.is_empty();
    let is_folded = |key: &str| !searching && folded.contains(key);
    let index: HashMap<&str, usize> = state.friends.iter().enumerate().map(|(i, f)| (f.id.as_str(), i)).collect();
    let presence_known = knows_presence(state);
    let favourite_groups: Vec<&FriendGroup> = state.groups.iter().filter(|g| g.kind == GroupKind::Favourite).collect();
    // A favourite shows among the favourites while in the game (VRCNext), under the first of their groups the account lists.
    let in_favourites = |f: &Friend| !f.favourite_groups.is_empty() && (f.presence == Presence::InGame || !presence_known);
    let home = |f: &Friend| f.favourite_groups.iter().find(|g| favourite_groups.iter().any(|fg| fg.id == **g)).cloned();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut subs: Vec<(&FriendGroup, Vec<usize>)> = Vec::new();
    for group in &favourite_groups {
        let people: Vec<usize> = group
            .members
            .iter()
            .filter_map(|id| index.get(id.as_str()).copied())
            .filter(|&i| {
                let f = &state.friends[i];
                in_favourites(f) && home(f).as_deref() == Some(group.id.as_str()) && matches(f, &query)
            })
            .filter(|&i| seen.insert(i))
            .collect();
        if !people.is_empty() {
            subs.push((group, people));
        }
    }
    // Favourites of a group the account does not list (any more), in the presence sections' order.
    let other: Vec<usize> = state
        .groups
        .iter()
        .filter(|g| !matches!(g.kind, GroupKind::Favourite | GroupKind::Service))
        .flat_map(|g| g.members.iter())
        .filter_map(|id| index.get(id.as_str()).copied())
        .filter(|&i| in_favourites(&state.friends[i]) && home(&state.friends[i]).is_none() && matches(&state.friends[i], &query))
        .filter(|&i| seen.insert(i))
        .collect();
    let mut out = Vec::new();
    let header = |group: &str, section, name: &str, count| Row::Header { group: group.into(), section, name: name.into(), count, folded: is_folded(group) };
    let total = subs.iter().map(|s| s.1.len()).sum::<usize>() + other.len();
    if total > 0 {
        out.push(header(FAVOURITES, Section::Favourites, "", total));
        if !is_folded(FAVOURITES) {
            let person = |group: &str, friend| Row::Person { group: group.into(), friend, tie: Tie::None };
            if subs.len() > 1 {
                for (group, people) in &subs {
                    out.push(header(&group.id, Section::FavouriteGroup, &group.name, people.len()));
                    if !is_folded(&group.id) {
                        out.extend(people.iter().map(|&i| person(&group.id, i)));
                    }
                }
                if !other.is_empty() {
                    out.push(header(OTHER_FAVOURITES, Section::OtherFavourites, "", other.len()));
                    if !is_folded(OTHER_FAVOURITES) {
                        out.extend(other.iter().map(|&i| person(OTHER_FAVOURITES, i)));
                    }
                }
            } else {
                out.extend(subs.iter().flat_map(|s| s.1.iter()).chain(&other).map(|&i| person(FAVOURITES, i)));
            }
        }
    }
    let sections = [
        (IN_GAME, GroupKind::InGame, Section::InGame),
        (WEBSITE, GroupKind::Website, Section::Website),
        (OFFLINE, GroupKind::Offline, Section::Offline),
        (SERVICE, GroupKind::Service, Section::Service),
    ];
    for (key, kind, section) in sections {
        let found: Vec<usize> = state
            .groups
            .iter()
            .filter(|g| g.kind == kind)
            .flat_map(|g| g.members.iter())
            .filter_map(|id| index.get(id.as_str()).copied())
            .filter(|&i| !seen.contains(&i) && matches(&state.friends[i], &query))
            .collect();
        if found.is_empty() {
            continue;
        }
        out.push(header(key, section, "", found.len()));
        if !is_folded(key) {
            out.extend(found.into_iter().map(|friend| Row::Person { group: key.into(), friend, tie: Tie::None }));
        }
    }
    out
}

/// The instance `friend` is in, when the list knows it.
fn place_of(friend: &Friend) -> Option<&Place> {
    match &friend.whereabouts {
        Whereabouts::World(place) if !place.instance_id.is_empty() && !orbiters_core::service_accounts::is_service(&friend.id) => Some(place),
        _ => None,
    }
}

/// The instances of `world` that friends are in, and who: the one with the most first, everyone in the list's order.
pub fn in_world<'a>(state: &'a LauncherState, world: &str) -> Vec<(&'a Place, Vec<&'a Friend>)> {
    let mut out: Vec<(&Place, Vec<&Friend>)> = Vec::new();
    for f in &state.friends {
        let Some(place) = place_of(f).filter(|p| p.world_id == world) else { continue };
        match out.iter_mut().find(|(p, _)| p.instance_id == place.instance_id) {
            Some((_, who)) => who.push(f),
            None => out.push((place, vec![f])),
        }
    }
    out.sort_by_key(|(_, who)| std::cmp::Reverse(who.len()));
    out
}

/// Whether `friend` is at `place` now.
pub fn is_at(friend: &Friend, place: &Place) -> bool {
    place_of(friend).is_some_and(|p| p.world_id == place.world_id && p.instance_id == place.instance_id)
}

/// `rows` with the friends who are in one instance next to each other, under a line of their own (batch 1260). Nobody leaves their
/// section or shows twice: where some of them are in another one, each part says how many they are in all, and who the others are.
pub fn together(rows: Vec<Row>, state: &LauncherState) -> Vec<Row> {
    let mut there: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (i, f) in state.friends.iter().enumerate() {
        if let Some(p) = place_of(f) {
            there.entry((&p.world_id, &p.instance_id)).or_default().push(i);
        }
    }
    there.retain(|_, who| who.len() > 1);
    if there.is_empty() {
        return rows;
    }
    let all = |friend: usize| state.friends.get(friend).and_then(place_of).and_then(|p| Some((p, there.get(&(p.world_id.as_str(), p.instance_id.as_str()))?)));
    let mut out = Vec::with_capacity(rows.len() + there.len());
    let mut i = 0;
    while i < rows.len() {
        let Row::Person { group, .. } = &rows[i] else {
            out.push(rows[i].clone());
            i += 1;
            continue;
        };
        // The people of one section, as they stand.
        let run: Vec<usize> = rows[i..].iter().map_while(|r| match r { Row::Person { group: g, friend, .. } if g == group => Some(*friend), _ => None }).collect();
        i += run.len();
        let mut placed = HashSet::new();
        for &friend in &run {
            if !placed.insert(friend) {
                continue;
            }
            let Some((place, all)) = all(friend) else {
                out.push(Row::Person { group: group.clone(), friend, tie: Tie::None });
                continue;
            };
            let here: Vec<usize> = run.iter().copied().filter(|f| all.contains(f)).collect();
            placed.extend(&here);
            out.push(Row::Together { group: group.clone(), place: Box::new(place.clone()), count: all.len(), elsewhere: all.iter().copied().filter(|f| !here.contains(f)).collect() });
            let last = here.len() - 1;
            out.extend(here.into_iter().enumerate().map(|(n, friend)| Row::Person { group: group.clone(), friend, tie: if n == last { Tie::Last } else { Tie::With } }));
        }
    }
    out
}

/// `rows`, made of `before`, of the same people in `after`: who stands where stays, what each row says is new. None when someone of
/// them is gone from the list.
pub fn carried(rows: &[Row], before: &LauncherState, after: &LauncherState) -> Option<Vec<Row>> {
    let index: HashMap<&str, usize> = after.friends.iter().enumerate().map(|(i, f)| (f.id.as_str(), i)).collect();
    let now = |i: &usize| index.get(before.friends.get(*i)?.id.as_str()).copied();
    rows.iter()
        .map(|row| {
            let mut row = row.clone();
            match &mut row {
                Row::Person { friend, .. } => *friend = now(friend)?,
                Row::Together { elsewhere, .. } => *elsewhere = elsewhere.iter().map(now).collect::<Option<_>>()?,
                Row::Got { id } if !after.boops.iter().any(|b| b.id == *id) && !after.invites.iter().any(|i| i.id == *id) => return None,
                _ => {}
            }
            Some(row)
        })
        .collect()
}

/// The boops and invite requests received and not put away, newest first, by id, with whether each is a boop: every one,
/// never a count of the rest. While a search is typed, those from someone it finds.
pub fn received(state: &LauncherState, dismissed: &HashSet<String>, query: &str) -> Vec<(String, bool)> {
    let query = plain(query);
    let found = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
    let mut got: Vec<(i64, String, bool)> = Vec::new();
    for b in state.boops.iter().filter(|b| !dismissed.contains(&b.id) && found(&b.from_name)) {
        got.push((b.received_at, b.id.clone(), true));
    }
    for i in state.invites.iter().filter(|i| i.kind == InviteKind::Request && !dismissed.contains(&i.id) && found(&i.from_name)) {
        got.push((i.received_at, i.id.clone(), false));
    }
    got.sort_by_key(|g| std::cmp::Reverse(g.0));
    got.into_iter().map(|(_, id, boop)| (id, boop)).collect()
}

/// The whole list (REQUEST18 1, Enzo: "the whole thing is scrollable", never a scrolling frame inside it): what was
/// received first, every one a row (under a heading when there are two or more), then the sections and their people.
pub fn with_received(state: &LauncherState, query: &str, folded: &HashSet<String>, dismissed: &HashSet<String>, bios: &Bios) -> Vec<Row> {
    let got = received(state, dismissed, query);
    let mut out = Vec::with_capacity(got.len() + 1);
    if got.len() > 1 {
        out.push(Row::GotHead { count: got.len(), boops: got.iter().filter(|g| g.1).count() });
    }
    out.extend(got.into_iter().map(|(id, _)| Row::Got { id }));
    out.extend(rows_found(state, query, folded, &|f, query| matches(f, query) || bios.get(&f.id).is_some_and(|b| plain(b).contains(query))));
    out
}

/// Who `p` is, for their picture in the row: the friend of the list, or, while the list does not have them, what their notice said.
pub fn play_person(state: &LauncherState, p: &crate::parts::social::PlayIntent) -> Friend {
    state.friend(&p.vrchat_id).cloned().unwrap_or_else(|| {
        let name = if p.name.is_empty() { tr("A friend").to_string() } else { p.name.clone() };
        let mut friend = Friend { id: p.vrchat_id.clone(), name, ..Default::default() };
        friend.look.icon = p.icon.clone();
        friend
    })
}

/// "Want to play with you" section rows above the friend list (empty when nobody active matches).
pub fn play_intent_rows(state: &LauncherState, received: &[crate::parts::social::PlayIntent], query: &str, now: i64) -> Vec<Row> {
    let query = plain(query);
    let active: Vec<(String, i64)> = received
        .iter()
        .filter(|p| orbiters_core::social::play_intent_brightness(p.set_at, now) > 0.0)
        .filter(|p| matches(&play_person(state, p), &query))
        .map(|p| (p.vrchat_id.clone(), p.set_at))
        .collect();
    if active.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(1 + active.len().div_ceil(PLAY_COLS));
    out.push(Row::PlayIntentHead { count: active.len() });
    for (row, chunk) in active.chunks(PLAY_COLS).enumerate() {
        out.push(Row::PlayIntentRow { row, items: chunk.to_vec() });
    }
    out
}

/// The tops of the rows (one more: the list's height).
pub fn tops(rows: &[Row]) -> Vec<f32> {
    let mut y = 0.0;
    let mut out = Vec::with_capacity(rows.len() + 1);
    for row in rows {
        out.push(y);
        y += row.height();
    }
    out.push(y);
    out
}

/// The rows that meet the band `from..to` of the list (its scroll offset and the view's height): the only ones drawn.
pub fn visible(tops: &[f32], from: f32, to: f32) -> Range<usize> {
    let count = tops.len().saturating_sub(1);
    // The first row whose bottom is below `from`, then up to the first whose top is at or past `to`.
    let start = tops[1..].partition_point(|&bottom| bottom <= from).min(count);
    let end = (start + tops[start..count].partition_point(|&top| top < to)).min(count);
    start..end
}

/// The scroll offset that keeps `anchor` (a row's key and how far the view's top is into it) where it was after the
/// rows changed: people arriving or leaving above the view do not move what the person looks at. `None`: the row is
/// gone, the offset stays. `pointed`: the row is the one under the pointer: a person who went to another section (their favourite
/// groups came in, they went offline) is followed there, so that a press lands on who was aimed at.
pub fn anchored(new_keys: &[String], new_tops: &[f32], anchor: &(String, f32), pointed: bool) -> Option<f32> {
    let person = |key: &str| key.strip_prefix("p:").and_then(|k| k.rsplit(':').next()).map(str::to_string);
    let i = new_keys.iter().position(|k| *k == anchor.0).or_else(|| {
        let id = person(&anchor.0).filter(|id| pointed && !id.is_empty())?;
        new_keys.iter().position(|k| person(k).as_deref() == Some(id.as_str()))
    })?;
    Some(new_tops[i] + anchor.1)
}

/// The row at the view's top and how far into it the view starts.
pub fn anchor_at(keys: &[String], tops: &[f32], offset: f32) -> Option<(String, f32)> {
    let i = visible(tops, offset, offset + 1.0).start;
    keys.get(i).map(|k| (k.clone(), offset - tops[i]))
}

/// [`anchor_at`] while friends are still coming in, page by page, above and below: the row under the pointer (`at`, how far down
/// the view it is) stays under it, so that a press lands on who was aimed at. With the pointer elsewhere, a list at its top stays
/// at its top (`None`): those who come first show first.
pub fn anchor_while_coming(keys: &[String], tops: &[f32], offset: f32, at: Option<f32>) -> Option<(String, f32)> {
    if let Some(at) = at {
        let i = visible(tops, offset + at, offset + at + 1.0).start;
        if let Some(key) = keys.get(i) {
            return Some((key.clone(), offset - tops[i]));
        }
    }
    if offset < 1.0 { None } else { anchor_at(keys, tops, offset) }
}

/// The counts the header gives: in the game, on the website, everyone.
pub fn counts(state: &LauncherState) -> (usize, usize, usize) {
    // The sections' own members, as the rows (and N4N0's assistant, batch 1201 A) read them.
    let (in_game, website) = state.online_counts();
    (in_game, website, state.friends.len())
}

/// The favourite groups only (what a person's modal says they are in).
pub fn favourite_names<'a>(state: &'a LauncherState, friend: &Friend) -> Vec<&'a str> {
    state
        .groups
        .iter()
        .filter(|g: &&FriendGroup| g.kind == GroupKind::Favourite && friend.favourite_groups.contains(&g.id))
        .map(|g| g.name.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::{sample, Presence};

    fn people(rows: &[Row], state: &LauncherState) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Header { group, count, .. } => format!("[{group} {count}]"),
                Row::Person { friend, .. } => state.friends[*friend].name.clone(),
                Row::GotHead { count, .. } => format!("<{count} received>"),
                Row::Undone { count } => format!("<{count} dismissed>"),
                Row::Got { id } => format!("<{id}>"),
                Row::Together { count, elsewhere, .. } => format!("(together {count}, {} elsewhere)", elsewhere.len()),
                Row::PlayIntentHead { count } => format!("<play-head {count}>"),
                Row::PlayIntentRow { row, items } => format!("<play-row {row} {}>", items.len()),
            })
            .collect()
    }

    /// Batch 1292: whoever wants to play is in the row even while the friends list is still coming in, by what their notice said.
    #[test]
    fn who_wants_to_play_does_not_wait_for_the_friends_list() {
        use crate::parts::social::PlayIntent;
        let (now, someone) = (1_798_000_000, "usr_1b8c9d0e-0000-4000-8000-000000000009");
        let intent = PlayIntent { name: "Wren".into(), icon: "https://files.example.com/wren".into(), ..PlayIntent::of(someone, now - 5) };
        let empty = LauncherState::default();
        let rows = |query: &str| play_intent_rows(&empty, std::slice::from_ref(&intent), query, now);
        assert_eq!(people(&rows(""), &empty), ["<play-head 1>", "<play-row 0 1>"]);
        assert!(rows("robin").is_empty() && !rows("wre").is_empty(), "searched by the name shown");
        let shown = play_person(&empty, &intent);
        assert_eq!((shown.id.as_str(), shown.name.as_str(), shown.look.icon.as_str()), (someone, "Wren", "https://files.example.com/wren"));
        // Listed: the list's own, newer than what the notice said.
        let mut listed = LauncherState::default();
        listed.friends.push(Friend { id: someone.into(), name: "Wren of today".into(), ..Default::default() });
        assert_eq!(play_person(&listed, &intent).name, "Wren of today");
    }

    fn headers(rows: &[Row]) -> Vec<(String, Section, usize)> {
        rows.iter().filter_map(|r| if let Row::Header { group, section, count, .. } = r { Some((group.clone(), *section, *count)) } else { None }).collect()
    }

    /// A friend of the sample, changed.
    fn one(state: &mut LauncherState, n: usize, presence: Presence, whereabouts: Whereabouts, groups: &[&str]) {
        let f = &mut state.friends[n];
        f.presence = presence;
        f.whereabouts = whereabouts;
        f.favourite_groups = groups.iter().map(|g| g.to_string()).collect();
        let id = f.id.clone();
        for g in &mut state.groups {
            g.members.retain(|m| *m != id);
            let here = match g.kind {
                GroupKind::Favourite => groups.contains(&g.id.as_str()),
                GroupKind::InGame => presence == Presence::InGame,
                GroupKind::Website => presence == Presence::Website,
                GroupKind::Offline => presence == Presence::Offline,
                GroupKind::Service => false,
            };
            if here {
                g.members.push(id.clone());
            }
        }
    }

    /// REQUEST20 3, as VRCNext's friends list: the favourites in the game (by group when two or more groups have someone),
    /// then the others in the game, on the website, offline; a favourite not in the game only in their presence section.
    #[test]
    fn sections_are_vrcnext_s_favourites_in_game_then_in_game_website_offline() {
        let state = sample();
        let rows = rows(&state, "", &HashSet::new());
        assert_eq!(
            people(&rows, &state),
            [
                "[favourites 3]", "[group_0 2]", "Nova Sample", "Pixel Fox", "[group_1 1]", "Mochi Byte",
                "[in-game 1]", "Orbit Tester", "[website 1]", "Lumen", "[offline 2]", "Quiet Kite", "Sample Seven"
            ]
        );
        let sections: Vec<Section> = headers(&rows).into_iter().map(|h| h.1).collect();
        assert_eq!(sections, [Section::Favourites, Section::FavouriteGroup, Section::FavouriteGroup, Section::InGame, Section::Website, Section::Offline]);
        // Pixel Fox is in both groups: under the first the account lists, once. Quiet Kite (a favourite, offline) is in Offline only.
        let shown: Vec<usize> = rows.iter().filter_map(|r| if let Row::Person { friend, .. } = r { Some(*friend) } else { None }).collect();
        assert_eq!(shown.len(), state.friends.len(), "everyone once");
        assert_eq!(shown.iter().collect::<HashSet<_>>().len(), state.friends.len(), "nobody twice");
        // The names a favourite group header shows.
        assert!(matches!(&rows[1], Row::Header { name, .. } if name == "best people"));
    }

    /// One favourite group with someone in the game: one Favourites section, its people right under it (VRCNext).
    #[test]
    fn one_group_in_the_game_is_one_favourites_section() {
        let mut state = sample();
        let there = state.friends[2].whereabouts.clone();
        one(&mut state, 2, Presence::InGame, there, &["group_0"]);
        let shown = rows(&state, "", &HashSet::new());
        assert_eq!(people(&shown, &state)[..4], ["[favourites 3]", "Nova Sample", "Pixel Fox", "Mochi Byte"]);
        assert!(!shown.iter().any(|r| matches!(r, Row::Header { section: Section::FavouriteGroup, .. })));
        // Nobody of them in the game: no Favourites at all, they are in their sections.
        let mut state = sample();
        for n in [0, 1, 2] {
            one(&mut state, n, Presence::Website, Whereabouts::Website, &["group_0"]);
        }
        let shown = rows(&state, "", &HashSet::new());
        assert_eq!(headers(&shown).iter().map(|h| h.0.as_str()).collect::<Vec<_>>(), ["in-game", "website", "offline"]);
        assert_eq!(headers(&shown)[1].2, 4);
    }

    /// Every presence a friend can have puts them in one section, by these rules.
    #[test]
    fn every_friend_state_has_its_section() {
        let place = match &sample().friends[0].whereabouts {
            Whereabouts::World(p) => p.clone(),
            _ => unreachable!(),
        };
        let cases: [(Presence, Whereabouts, &[&str], &str); 9] = [
            (Presence::InGame, Whereabouts::World(place.clone()), &[], IN_GAME),
            (Presence::InGame, Whereabouts::Private, &[], IN_GAME),
            (Presence::InGame, Whereabouts::Traveling, &[], IN_GAME),
            (Presence::Website, Whereabouts::Website, &[], WEBSITE),
            (Presence::Offline, Whereabouts::Offline, &[], OFFLINE),
            (Presence::InGame, Whereabouts::Private, &["group_0"], FAVOURITES),
            (Presence::Website, Whereabouts::Website, &["group_0"], WEBSITE),
            (Presence::Offline, Whereabouts::Offline, &["group_0"], OFFLINE),
            // A favourite group the account no longer lists.
            (Presence::InGame, Whereabouts::World(place), &["group_9"], FAVOURITES),
        ];
        for (presence, whereabouts, groups, expected) in cases {
            let mut state = sample();
            one(&mut state, 6, presence, whereabouts.clone(), groups);
            let rows = rows(&state, "", &HashSet::new());
            let at: Vec<&str> = rows.iter().filter_map(|r| match r {
                Row::Person { group, friend: 6, .. } => Some(group.as_str()),
                _ => None,
            }).collect();
            // Under the favourites, split by group here (two groups have someone): its group's key, or the others'.
            let expected = match (expected, groups.first()) {
                (FAVOURITES, Some(&"group_9")) => OTHER_FAVOURITES,
                (FAVOURITES, Some(g)) => *g,
                (e, _) => e,
            };
            assert_eq!(at, [expected], "{presence:?} {whereabouts:?} {groups:?}");
        }
        // A copy that knows nobody's presence (VRCX's database): the favourites hold every favourite.
        let mut state = sample();
        for n in 0..state.friends.len() {
            let groups: Vec<String> = state.friends[n].favourite_groups.clone();
            let groups: Vec<&str> = groups.iter().map(String::as_str).collect();
            one(&mut state, n, Presence::Offline, Whereabouts::Unknown, &groups);
        }
        let rows = rows(&state, "", &HashSet::new());
        assert_eq!(headers(&rows).iter().map(|h| (h.0.as_str(), h.2)).collect::<Vec<_>>(), [("favourites", 4), ("group_0", 2), ("group_1", 2), ("offline", 3)]);
    }

    /// The header's line ("9 in game · 24 on the website · 224 friends") says what the sections hold.
    #[test]
    fn the_counts_line_agrees_with_the_sections() {
        let mut state = sample();
        one(&mut state, 5, Presence::InGame, Whereabouts::Private, &["group_1"]);
        let rows = rows(&state, "", &HashSet::new());
        let count = |s: Section| headers(&rows).iter().filter(|h| h.1 == s).map(|h| h.2).sum::<usize>();
        let (in_game, web, all) = counts(&state);
        assert_eq!(count(Section::Favourites) + count(Section::InGame), in_game);
        assert_eq!(count(Section::Website), web);
        assert_eq!(count(Section::Favourites) + count(Section::InGame) + count(Section::Website) + count(Section::Offline), all);
        // The groups inside the favourites add up to it.
        assert_eq!(count(Section::FavouriteGroup) + count(Section::OtherFavourites), count(Section::Favourites));
    }

    #[test]
    fn a_folded_section_keeps_its_header_and_count_and_hides_its_people() {
        let state = sample();
        let folded: HashSet<String> = [OFFLINE.to_string(), "group_0".to_string()].into();
        assert_eq!(
            people(&rows(&state, "", &folded), &state),
            ["[favourites 3]", "[group_0 2]", "[group_1 1]", "Mochi Byte", "[in-game 1]", "Orbit Tester", "[website 1]", "Lumen", "[offline 2]"]
        );
        let all = rows(&state, "", &folded);
        assert!(matches!(all.last(), Some(Row::Header { folded: true, count: 2, section: Section::Offline, .. })));
        // The favourites folded: their groups go with them.
        let folded: HashSet<String> = [FAVOURITES.to_string()].into();
        assert_eq!(people(&rows(&state, "", &folded), &state)[..3], ["[favourites 3]", "[in-game 1]", "Orbit Tester"]);
    }

    #[test]
    fn search_finds_names_status_worlds_and_notes_across_sections_and_opens_folded_ones() {
        let state = sample();
        let mut folded: HashSet<String> = state.groups.iter().map(|g| g.id.clone()).collect();
        folded.insert(FAVOURITES.into());
        assert_eq!(people(&rows(&state, "  MOCHI ", &folded), &state), ["[favourites 1]", "Mochi Byte"]);
        // The world someone is in.
        assert_eq!(people(&rows(&state, "café", &folded), &state), ["[favourites 1]", "Mochi Byte"]);
        // Their status line, the account's note; one in every section.
        assert!(people(&rows(&state, "unity", &folded), &state).contains(&"Orbit Tester".to_string()));
        assert!(people(&rows(&state, "meetup", &folded), &state).contains(&"Pixel Fox".to_string()));
        assert_eq!(people(&rows(&state, "e", &folded), &state).iter().filter(|r| r.starts_with('[')).count(), 6, "{:?}", people(&rows(&state, "e", &folded), &state));
        assert!(rows(&state, "nobody by this name", &folded).is_empty());
    }

    /// Those in one instance stand next to each other under its line, each in their own section still, nobody twice and no count
    /// changed; a line says how many they are in all where some stand in another section.
    #[test]
    fn friends_in_one_instance_stand_together() {
        let mut state = sample();
        let lounge = state.friends[0].whereabouts.clone();
        one(&mut state, 6, Presence::InGame, lounge.clone(), &[]);
        one(&mut state, 5, Presence::InGame, Whereabouts::Private, &[]);
        one(&mut state, 4, Presence::InGame, lounge.clone(), &[]);
        let before = rows(&state, "", &HashSet::new());
        let after = together(before.clone(), &state);
        assert_eq!(people(&before, &state), ["[favourites 3]", "[group_0 2]", "Nova Sample", "Pixel Fox", "[group_1 1]", "Mochi Byte", "[in-game 4]", "Orbit Tester", "Sample Seven", "Quiet Kite", "Lumen"]);
        assert_eq!(
            people(&after, &state),
            ["[favourites 3]", "[group_0 2]", "(together 3, 2 elsewhere)", "Nova Sample", "Pixel Fox", "[group_1 1]", "Mochi Byte", "[in-game 4]", "Orbit Tester", "(together 3, 1 elsewhere)", "Sample Seven", "Lumen", "Quiet Kite"]
        );
        let ties = |rows: &[Row]| rows.iter().filter_map(|r| if let Row::Person { friend, tie, .. } = r { Some((*friend, *tie)) } else { None }).filter(|t| t.1 != Tie::None).collect::<Vec<_>>();
        assert_eq!(ties(&after), [(0, Tie::Last), (6, Tie::With), (4, Tie::Last)]);
        let keys: HashSet<String> = after.iter().map(|r| r.key(&state)).collect();
        assert_eq!(keys.len(), after.len(), "every row is told from the others");
        // Of the world's page: the same people, once.
        let Whereabouts::World(place) = &lounge else { unreachable!() };
        let there = in_world(&state, &place.world_id);
        assert_eq!(there.iter().map(|(p, who)| (p.instance_id.as_str(), who.len())).collect::<Vec<_>>(), [("12345~region(eu)", 3)]);
        assert!(in_world(&state, "wrld_00000000-0000-4000-8000-000000000999").is_empty());
        // One alone in an instance, and those whose instance is not known, have no line.
        assert!(!together(rows(&sample(), "", &HashSet::new()), &sample()).iter().any(|r| matches!(r, Row::Together { .. })));
    }

    /// The owner's own words: what is written in a note finds its friend, and so does what their bio says; the row says where.
    #[test]
    fn a_search_finds_words_of_notes_and_bios_and_says_where() {
        let mut state = sample();
        state.friends[3].note = "Met at the harbour,\nplays   the violin and knows a lot about old lighthouses".into();
        let id = |n: usize| state.friends[n].id.clone();
        let bios: Bios = [(id(4), "I draw foxes.\nCommissions OPEN".to_string())].into();
        let find = |query: &str| people(&with_received(&state, query, &HashSet::new(), &HashSet::new(), &bios), &state);
        assert_eq!(find("violin"), ["[in-game 1]", "Orbit Tester"]);
        assert_eq!(find("harbour, plays the VIO"), ["[in-game 1]", "Orbit Tester"], "over the end of a line");
        assert_eq!(find("commissions o"), ["[website 1]", "Lumen"]);
        assert!(find("trombone").is_empty());
        assert_eq!(found_in(&state.friends[3], None, "lighthouses"), Some(Found::Note("…about old lighthouses".into())));
        assert_eq!(found_in(&state.friends[4], bios.get(&id(4)), "foxes"), Some(Found::Bio("I draw foxes. Commissions OPEN".into())));
        assert_eq!(found_in(&state.friends[3], None, "orbit"), None, "their name says it");
    }

    /// The order on show with other people in it: everyone keeps their row, whatever their place in the new list; someone gone
    /// ends that.
    #[test]
    fn rows_are_carried_over_to_a_new_list() {
        let before = sample();
        let shown = rows(&before, "", &HashSet::new());
        let mut after = before.clone();
        after.friends.reverse();
        let carried_rows = carried(&shown, &before, &after).unwrap();
        assert_eq!(people(&carried_rows, &after), people(&shown, &before));
        after.friends.remove(0);
        assert!(carried(&shown, &before, &after).is_none());
    }

    /// Batch 1205: a service account (Orbiters' own here) is listed last, under Offline, in "Service accounts", even in a
    /// world and in a favourite group; it is not counted in the header's line; a search still finds it.
    #[test]
    fn a_service_account_is_listed_last_under_offline_and_found_by_a_search() {
        orbiters_core::service_accounts::reset();
        let mut state = sample();
        let mut bot = state.friends[0].clone();
        bot.id = orbiters_core::service_accounts::BUILT_IN[0].0.into();
        bot.name = "Orbiters".into();
        bot.favourite_groups = vec!["group_0".into()];
        state.friends.push(bot);
        let favourites: Vec<(String, String)> = state.groups.iter().filter(|g| g.kind == GroupKind::Favourite).map(|g| (g.id.clone(), g.name.clone())).collect();
        let before = counts(&state);
        orbiters_core::launcher_feed::regroup(&mut state, &favourites);
        let shown = rows(&state, "", &HashSet::new());
        assert_eq!(people(&shown, &state)[people(&shown, &state).len() - 5..], ["[offline 2]", "Quiet Kite", "Sample Seven", "[service 1]", "Orbiters"]);
        assert_eq!(headers(&shown).last().map(|h| h.1), Some(Section::Service));
        assert_eq!(people(&shown, &state).iter().filter(|p| *p == "Orbiters").count(), 1, "not among the favourites too");
        let (in_game, web, _) = counts(&state);
        assert_eq!((in_game, web), (before.0, before.1), "never counted online");
        let folded: HashSet<String> = [SERVICE.to_string()].into();
        assert_eq!(people(&rows(&state, "orbit", &folded), &state), ["[in-game 1]", "Orbit Tester", "[service 1]", "Orbiters"], "found, its section opened");
    }

    /// Exactly one scrolling region in the panel (Enzo 2026-11-20, never a scroll area inside another): the list's own,
    /// whose rows are the received ones, the section headers and the people.
    #[test]
    fn the_friends_panel_has_one_scroll_region() {
        let scrolls = |source: &str| source.matches("ScrollArea::").count();
        assert_eq!(scrolls(include_str!("row.rs")), 1, "the list");
        assert_eq!(scrolls(include_str!("list.rs")), 1, "rows only (the one here is this test's own)");
        // The column draws the head, then that list: mod.rs has none (the profile window and the account's own are over the page).
        assert_eq!(scrolls(include_str!("mod.rs")), 0);
    }

    /// REQUEST18 1: every boop and invite request received is a row of the one list, newest first, before the sections;
    /// what was put away is not; a search keeps those from someone it finds.
    #[test]
    fn what_was_received_is_the_first_rows_of_the_one_list() {
        let mut state = sample();
        let from = state.friends[2].clone();
        // Newer than the sample's invite request, which comes after them.
        let newest = state.invites.iter().map(|i| i.received_at).max().unwrap_or(0) + 1_000;
        state.boops = (0..30)
            .map(|i| orbiters_core::launcher::Boop { id: format!("not_boop_{i:02}"), from_id: from.id.clone(), from_name: from.name.clone(), from_icon: String::new(), emoji: None, received_at: newest - i })
            .collect();
        let requests = state.invites.iter().filter(|i| i.kind == InviteKind::Request).count();
        assert!(requests > 0, "the sample has an invite request");
        let dismissed: HashSet<String> = ["not_boop_05".to_string()].into();
        let all = with_received(&state, "", &HashSet::new(), &dismissed, &Bios::new());
        let got = 29 + requests;
        assert_eq!(all[0], Row::GotHead { count: got, boops: 29 });
        assert!(all[1..=got].iter().all(|r| matches!(r, Row::Got { .. })), "every one a row, none folded into a count");
        assert!(!all.contains(&Row::Got { id: "not_boop_05".into() }), "put away");
        assert_eq!(all[1], Row::Got { id: "not_boop_00".into() }, "the newest first");
        // Then the sections, as they are without anything received: one list.
        assert_eq!(all[got + 1..], rows(&state, "", &HashSet::new())[..]);
        let t = tops(&all);
        assert_eq!(t[got + 1], GOT_HEAD_H + got as f32 * GOT_H, "the friends start right under the last received row");
        // One received: its row alone, no heading. A search: those from whom it finds.
        state.boops.truncate(1);
        state.invites.retain(|i| i.kind != InviteKind::Request);
        assert_eq!(with_received(&state, "", &HashSet::new(), &HashSet::new(), &Bios::new())[0], Row::Got { id: "not_boop_00".into() });
        assert!(matches!(with_received(&state, &from.name.to_uppercase(), &HashSet::new(), &HashSet::new(), &Bios::new())[0], Row::Got { .. }));
        assert!(!with_received(&state, "nobody by this name", &HashSet::new(), &HashSet::new(), &Bios::new()).iter().any(|r| matches!(r, Row::Got { .. })));
    }

    /// 400 friends: only the rows in the view are drawn, whatever the scroll.
    #[test]
    fn only_the_rows_in_view_are_drawn() {
        let mut state = sample();
        let template = state.friends[6].clone();
        for i in 0..400 {
            let mut f = template.clone();
            f.id = format!("usr_many_{i}");
            f.name = format!("Many {i}");
            state.groups.iter_mut().find(|g| g.id == OFFLINE).unwrap().members.push(f.id.clone());
            state.friends.push(f);
        }
        let rows = rows(&state, "", &HashSet::new());
        assert!(rows.len() > 400);
        let tops = tops(&rows);
        let view = 700.0;
        for offset in [0.0, 1234.5, tops[tops.len() - 1] - view] {
            let range = visible(&tops, offset, offset + view);
            assert!(range.len() <= (view / HEADER_H) as usize + 2, "{} rows drawn at {offset}", range.len());
            assert!(tops[range.start] <= offset && tops[range.end] >= offset + view - 0.01, "the view is covered at {offset}");
        }
        assert_eq!(visible(&tops, 0.0, 0.0), 0..0);
    }

    /// People coming online above the view do not move the row the person looks at.
    #[test]
    fn a_refresh_keeps_the_row_in_view_where_it_was() {
        let state = sample();
        let before = rows(&state, "", &HashSet::new());
        let keys: Vec<String> = before.iter().map(|r| r.key(&state)).collect();
        let tops_before = tops(&before);
        // Orbit Tester, in the game.
        let offset = tops_before[7] + 10.0;
        let anchor = anchor_at(&keys, &tops_before, offset).unwrap();
        // Two more favourites come into the game in the first group (above the view).
        let mut after_state = state.clone();
        for n in [4, 6] {
            one(&mut after_state, n, Presence::InGame, Whereabouts::Private, &["group_0"]);
        }
        let after = rows(&after_state, "", &HashSet::new());
        let after_keys: Vec<String> = after.iter().map(|r| r.key(&after_state)).collect();
        let new_offset = anchored(&after_keys, &tops(&after), &anchor, false).unwrap();
        // Two more rows above it, and the Website section (Lumen, its only one) gone below it.
        assert_eq!(new_offset, offset + 2.0 * PERSON_H);
    }

    /// While friends come in page by page (10WH), the row under the pointer stays under it, wherever in the view it is; at the top
    /// with the pointer elsewhere, the first ones are shown.
    #[test]
    fn friends_coming_in_do_not_move_the_row_under_the_pointer() {
        let state = sample();
        let before = rows(&state, "", &HashSet::new());
        let keys: Vec<String> = before.iter().map(|r| r.key(&state)).collect();
        let tops_before = tops(&before);
        let mut after_state = state.clone();
        for n in [4, 6] {
            one(&mut after_state, n, Presence::InGame, Whereabouts::Private, &["group_0"]);
        }
        let after = rows(&after_state, "", &HashSet::new());
        let after_keys: Vec<String> = after.iter().map(|r| r.key(&after_state)).collect();
        // The view at its top, the pointer on the row 7: what `anchor_at` keeps is the first row, and that one would move.
        let at = tops_before[7] + 20.0;
        let anchor = anchor_while_coming(&keys, &tops_before, 0.0, Some(at)).unwrap();
        assert_eq!(anchor.0, keys[7]);
        let new_offset = anchored(&after_keys, &tops(&after), &anchor, true).unwrap();
        let there = visible(&tops(&after), new_offset + at, new_offset + at + 1.0).start;
        assert_eq!(after_keys[there], keys[7], "the same person under the pointer");
        assert_eq!(new_offset, 2.0 * PERSON_H);
        // The pointer elsewhere, or under the last row.
        assert_eq!(anchor_while_coming(&keys, &tops_before, 0.0, None), None);
        assert_eq!(anchor_while_coming(&keys, &tops_before, 0.0, Some(tops_before[tops_before.len() - 1] + 50.0)), None);
        assert_eq!(anchor_while_coming(&keys, &tops_before, 200.0, None), anchor_at(&keys, &tops_before, 200.0));
    }

    /// Someone far down, under the pointer, turns out to be a favourite: their row goes to the first section, and the list with it.
    /// Without the pointer on them the list stays where it is rather than running after whoever was at its top.
    #[test]
    fn the_person_under_the_pointer_is_followed_into_another_section() {
        let people = |group: &str, of: std::ops::Range<usize>| of.map(|n| format!("p:{group}:usr_{n}")).collect::<Vec<_>>();
        let keys = |first: Vec<String>, second: Vec<String>| [vec!["h:group_0".to_string()], first, vec!["h:in_game".to_string()], second].concat();
        let heights = |keys: &[String]| keys.iter().scan(0.0, |y, k| Some(std::mem::replace(y, *y + if k.starts_with('h') { HEADER_H } else { PERSON_H }))).collect::<Vec<f32>>();
        let before = keys(people("group_0", 0..30), people("in_game", 30..80));
        let mut tops_before = heights(&before);
        tops_before.push(tops_before[before.len() - 1] + PERSON_H);
        let row = before.iter().position(|k| k == "p:in_game:usr_60").unwrap();
        // Two rows and a bit down the view.
        let offset = tops_before[row] - 2.0 * PERSON_H - 10.0;
        let at = tops_before[row] - offset + 5.0;
        let anchor = anchor_while_coming(&before, &tops_before, offset, Some(at)).unwrap();
        assert_eq!(anchor.0, "p:in_game:usr_60");
        let after = keys([people("group_0", 0..30), vec!["p:group_0:usr_60".into()]].concat(), [people("in_game", 30..60), people("in_game", 61..80)].concat());
        let tops_after = heights(&after);
        let there = anchored(&after, &tops_after, &anchor, true).expect("the same person, in another section");
        let now = after.iter().position(|k| k == "p:group_0:usr_60").unwrap();
        assert!(there > 0.0 && (tops_after[now] - there - (tops_before[row] - offset)).abs() < 0.01, "as far down the view as before");
        assert_eq!(anchored(&after, &tops_after, &anchor, false), None);
        // Gone from the list: the list stays.
        assert_eq!(anchored(&before[..5], &tops_before[..5], &anchor, true), None);
    }
}
