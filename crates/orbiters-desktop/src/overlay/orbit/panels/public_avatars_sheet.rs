//! Public Avatars in VR and in desktop mode (batch 1201 E, `docs/public-avatars.md`), reached from All tools: the gallery
//! (`crate::public_avatars`) as the 3D worlds panel shows worlds. Its head: the search field (pressed, the page's keyboard
//! comes up, the same keys as the 3D worlds panel's; Search puts it away) and two chips that step through the platforms and
//! the ranks. Under it, on the left, the lists as sections of a grid of three (VRChat's pictures, names, who made them),
//! the only part that scrolls; on the right, the avatar picked: its picture, who made it, its platforms and ranks, and Equip,
//! which puts it on in VRChat on this press only (controller/public_avatars.rs) or says what to do.

use super::*;
use crate::controller::vrchat_data::Scope;
use crate::public_avatars::{self as gallery, Checked, EquipView, Kind, Load};
use crate::state::Snapshot;
use orbiters_core::avatar_search::{Filters, Platform, PublicAvatar, Rank};
use orbiters_n4n0_core::menu::{FieldCursor, KeyboardLayout};

/// The head's height, where the lists start, the grid's margins and columns, the side pane.
pub const TOP: f32 = 72.0;
const X: f32 = 24.0;
const GRID_W: f32 = 600.0;
const COLUMNS: usize = 3;
const GAP: f32 = 12.0;
const SECTION_H: f32 = 40.0;
const NOTE_H: f32 = 74.0;
const BUTTON_H: f32 = 48.0;
const AFTER: f32 = 14.0;
const NAME_H: f32 = 46.0;
/// The side pane, and the scroll bar between it and the grid.
const PANE: Rect = Rect { min: Pos2 { x: 652.0, y: TOP }, max: Pos2 { x: 1000.0, y: 568.0 } };
pub const BAR_X: f32 = X + GRID_W + 4.0;
/// The head: the field, the two chips; while typing, Search in the chips' place.
const FIELD: Rect = Rect { min: Pos2 { x: X, y: 10.0 }, max: Pos2 { x: 392.0, y: 58.0 } };
/// With a maker picked: the field shorter, the maker's chip (× takes it off) beside it.
const FIELD_SHORT: Rect = Rect { min: Pos2 { x: X, y: 10.0 }, max: Pos2 { x: 200.0, y: 58.0 } };
const MAKER: Rect = Rect { min: Pos2 { x: 208.0, y: 10.0 }, max: Pos2 { x: 392.0, y: 58.0 } };
const PLATFORM: Rect = Rect { min: Pos2 { x: 404.0, y: 10.0 }, max: Pos2 { x: 550.0, y: 58.0 } };
const RANK: Rect = Rect { min: Pos2 { x: 558.0, y: 10.0 }, max: Pos2 { x: 704.0, y: 58.0 } };
const WITHIN: Rect = Rect { min: Pos2 { x: 712.0, y: 10.0 }, max: Pos2 { x: 852.0, y: 58.0 } };
const SORT: Rect = Rect { min: Pos2 { x: 860.0, y: 10.0 }, max: Pos2 { x: 1000.0, y: 58.0 } };
const DONE: Rect = Rect { min: Pos2 { x: 404.0, y: 10.0 }, max: Pos2 { x: 1000.0, y: 58.0 } };

pub const OPEN_WHY: &str = mark("Find a public avatar and wear it in VRChat.");
pub const TILE_LINE: &str = mark("Find an avatar and wear it");
pub const HOW: &str = mark("Press an avatar, then Wear it to put it on in VRChat.");

fn tile_w() -> f32 {
    (GRID_W - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32
}
fn picture_h() -> f32 {
    tile_w() * 3.0 / 4.0
}
fn tile_h() -> f32 {
    picture_h() + NAME_H
}

/// An avatar as the page shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AvatarTile {
    pub avatar: PublicAvatar,
    pub picture: Option<TextureId>,
    pub selected: bool,
    pub worn: bool,
    pub favorite: bool,
}

/// A list as the page shows it: its avatars (their place in [`AvatarsFacts::tiles`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SheetSection {
    pub kind: Kind,
    pub tiles: std::ops::Range<usize>,
    pub load: Load,
    pub note: Option<String>,
    /// The filters took everything out.
    pub filtered: bool,
}

/// What the page draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AvatarsFacts {
    pub query: String,
    pub typing: bool,
    /// On-screen keyboard shows (in a headset while typing; never on desktop).
    pub keys: bool,
    pub cursor: FieldCursor,
    pub keyboard: KeyboardLayout,
    pub filters: Filters,
    /// The maker picked, if any (their list alone shows).
    pub author: Option<orbiters_core::avatar_search::Author>,
    pub sections: Vec<SheetSection>,
    pub tiles: Vec<AvatarTile>,
    /// The avatar picked, as VRChat said it, its picture, and Equip.
    pub selected: Option<(PublicAvatar, Checked, Option<TextureId>)>,
    pub equip: Option<EquipView>,
    /// Signed-in selection only. Label, enabled, already in a list.
    pub favorite: Option<(String, bool, bool)>,
    pub favorite_rows: Vec<gallery::FavoriteRow>,
    pub favorite_page: Option<usize>,
    pub favorite_reading: bool,
    pub favorite_result: Option<(String, bool)>,
    pub scope: Option<Scope>,
}

/// The page's facts from the gallery and the snapshot.
pub fn facts(g: &gallery::Gallery, snap: &Snapshot, typing: bool, keyboard: KeyboardLayout) -> AvatarsFacts {
    facts_for(g, snap, typing, false, FieldCursor::default(), keyboard)
}

/// The page's facts, knowing whether this is the desktop overlay (`desktop`: never shows the on-screen keyboard)
/// and the search field's caret.
pub fn facts_for(g: &gallery::Gallery, snap: &Snapshot, typing: bool, desktop: bool, cursor: FieldCursor, keyboard: KeyboardLayout) -> AvatarsFacts {
    use crate::parts::public_avatars::Star;
    let user = snap.vrchat_login.user.as_ref().filter(|_| snap.vrchat_login.allowed).map(|u| u.id.as_str());
    let favorites = &snap.public_avatars.favorites;
    let worn = snap.n4n0.avatar_id.as_deref();
    let mut tiles = Vec::new();
    let sections = g
        .sections()
        .into_iter()
        .map(|s| {
            let first = tiles.len();
            tiles.extend(s.avatars.iter().map(|a| AvatarTile { avatar: a.clone(), picture: None, selected: g.selected_id() == Some(a.id.as_str()), worn: worn == Some(a.id.as_str()), favorite: matches!(favorites.star(user, &a.id), Star::On { .. }) }));
            SheetSection { kind: s.kind, tiles: first..tiles.len(), filtered: s.avatars.is_empty() && g.filtered(s.kind), load: s.load, note: s.note }
        })
        .collect();
    let selected = g.selected().map(|(a, c)| (a, c, None));
    let equip = selected.as_ref().map(|(a, c, _)| gallery::equip_view(snap, &a.id, c, worn));
    let mut favorite_rows = Vec::new();
    let mut favorite_result = None;
    let favorite = selected.as_ref().filter(|_| snap.vrchat_login.changing_user().is_some() && equip.as_ref().is_some_and(|v| !v.hidden)).map(|(a, _, _)| {
        let star = favorites.star(user, &a.id);
        let (label, enabled) = gallery::favorite_label(&star);
        if favorites.user.as_deref() == user {
            favorite_rows = gallery::favorite_rows(favorites, &star);
            favorite_result = favorites.said.as_ref().filter(|r| r.avatar == a.id).map(|r| (r.words.clone(), r.failed));
        }
        (label, enabled, matches!(star, Star::On { .. }))
    });
    AvatarsFacts { favorite, favorite_rows, favorite_result, favorite_page: None, favorite_reading: favorites.reading, query: g.query().to_string(), typing, keys: typing && !desktop, cursor, keyboard, filters: g.filters.clone(), author: g.by_author().cloned(), sections, tiles, selected, equip, scope: Some(Scope::of(snap)) }
}

/// What a list lays, from the list's top (unscrolled).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Laid {
    Section(usize, f32),
    Tile(usize, Rect),
    Grey(Rect),
    Note(usize, f32),
    More(usize, Rect),
    Retry(usize, Rect),
}

/// What a list holds under its name: its line, its tiles, Show more, Try again.
fn layout(f: &AvatarsFacts) -> (Vec<Laid>, f32) {
    let mut out = Vec::new();
    let mut y = 0.0;
    let (w, h) = (tile_w(), tile_h());
    let grid = |out: &mut Vec<Laid>, y: f32, n: usize, tile: &dyn Fn(usize, Rect) -> Laid| -> f32 {
        for i in 0..n {
            let (c, row) = ((i % COLUMNS) as f32, (i / COLUMNS) as f32);
            out.push(tile(i, r(X + c * (w + GAP), y + row * (h + GAP), w, h)));
        }
        n.div_ceil(COLUMNS) as f32 * (h + GAP) - GAP
    };
    for (s, section) in f.sections.iter().enumerate() {
        out.push(Laid::Section(s, y));
        y += SECTION_H;
        let said = section.note.is_some() || matches!(section.load, Load::Off(_) | Load::Failed(_)) || (section.tiles.is_empty() && section.load != Load::Loading);
        if said {
            out.push(Laid::Note(s, y));
            y += NOTE_H;
        }
        if section.tiles.is_empty() && section.load == Load::Loading {
            y += grid(&mut out, y, COLUMNS, &|_, rect| Laid::Grey(rect)) + GAP;
        } else if !section.tiles.is_empty() {
            let range = section.tiles.clone();
            y += grid(&mut out, y, range.len(), &|i, rect| Laid::Tile(range.start + i, rect)) + GAP;
        }
        match section.load {
            Load::Ready { more: true } => {
                out.push(Laid::More(s, r(X, y, GRID_W, BUTTON_H)));
                y += BUTTON_H + GAP;
            }
            Load::Failed(_) => {
                out.push(Laid::Retry(s, r(X, y, 220.0, BUTTON_H)));
                y += BUTTON_H + GAP;
            }
            Load::Loading if !section.tiles.is_empty() => {
                y += grid(&mut out, y, COLUMNS, &|_, rect| Laid::Grey(rect)) + GAP;
            }
            _ => {}
        }
        y += AFTER;
    }
    (out, y)
}

/// How far the list scrolls.
pub fn max_scroll(f: &AvatarsFacts) -> f32 {
    if f.keys {
        return 0.0;
    }
    (TOP + layout(f).1 + 8.0 - 576.0).max(0.0)
}

/// Where the list may come to rest: each list's name and each row's top.
pub fn row_tops(f: &AvatarsFacts) -> Vec<f32> {
    let row_start = |i: usize| f.sections.iter().any(|s| s.tiles.contains(&i) && (i - s.tiles.start) % COLUMNS == 0);
    layout(f)
        .0
        .into_iter()
        .filter_map(|l| match l {
            Laid::Section(_, y) => Some(y),
            Laid::Tile(i, rect) if row_start(i) => Some(rect.top() - GAP),
            _ => None,
        })
        .collect()
}

/// The avatars whose pictures to ask for: those in view, and a row each side.
pub fn shown(f: &AvatarsFacts, scroll: f32) -> Vec<usize> {
    let margin = tile_h();
    layout(f)
        .0
        .into_iter()
        .filter_map(|l| match l {
            Laid::Tile(i, rect) if rect.bottom() + TOP - scroll > TOP - margin && rect.top() + TOP - scroll < 576.0 + margin => Some(i),
            _ => None,
        })
        .collect()
}

/// The keyboard's keys, as the 3D worlds panel lays its own (`overlay/worlds/panel.rs`, `keys`): digits, three rows of letters,
/// Backspace at the end of the last, then the space bar.
fn keys(layout: KeyboardLayout) -> Vec<(Action, Rect)> {
    let rows: [&str; 4] = match layout {
        KeyboardLayout::Qwerty => ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm-"],
        KeyboardLayout::Azerty => ["1234567890", "azertyuiop", "qsdfghjklm", "wxcvbn'-"],
    };
    let (w, gap, h) = (88.0f32, 8.0f32, 50.0f32);
    let top = 240.0;
    let mut out = Vec::new();
    for (row_n, row) in rows.iter().enumerate() {
        let y = top + row_n as f32 * (h + gap);
        let n = row.chars().count() as f32;
        let mut x = if row_n == 3 { 36.0 } else { 36.0 + (10.0 - n) * (w + gap) / 2.0 };
        for c in row.chars() {
            out.push((Action::PublicAvatarKey(c), Rect::from_min_size(pos2(x, y), vec2(w, h))));
            x += w + gap;
        }
        if row_n == 3 {
            out.push((Action::PublicAvatarBackspace, Rect::from_min_max(pos2(x, y), pos2(988.0, y + h))));
        }
    }
    let y = top + 4.0 * (h + gap);
    out.push((Action::PublicAvatarKey(' '), Rect::from_min_max(pos2(228.0, y), pos2(796.0, y + h))));
    // Everything typed away at once, beside the space bar.
    out.push((Action::PublicAvatarClear, Rect::from_min_max(pos2(804.0, y), pos2(988.0, y + h))));
    out
}

/// What can be pressed.
pub fn items(facts: &Facts) -> Vec<Item> {
    let f = &facts.public_avatars;
    let show_keys = f.keys && !facts.no_page_keys();
    let mut out = vec![Item { action: Action::PublicAvatarField, rect: if f.author.is_some() && !show_keys { FIELD_SHORT } else { FIELD }, look: Look::PublicAvatarField }];
    if show_keys {
        out.push(Item { action: Action::PublicAvatarDone, rect: DONE, look: Look::PublicAvatarButton });
        out.extend(keys(f.keyboard).into_iter().map(|(action, rect)| Item { action, rect, look: Look::PublicAvatarKey }));
        return out;
    }
    if f.author.is_some() {
        out.push(Item { action: Action::PublicAvatarMakerClear, rect: MAKER, look: Look::PublicAvatarChip });
    }
    out.push(Item { action: Action::PublicAvatarPlatform, rect: PLATFORM, look: Look::PublicAvatarChip });
    out.push(Item { action: Action::PublicAvatarRank, rect: RANK, look: Look::PublicAvatarChip });
    out.push(Item { action: Action::PublicAvatarWithin, rect: WITHIN, look: Look::PublicAvatarChip });
    out.push(Item { action: Action::PublicAvatarSort, rect: SORT, look: Look::PublicAvatarChip });
    let scroll = facts.gallery_scroll;
    for laid in layout(f).0 {
        let (action, rect, look) = match laid {
            Laid::Tile(i, rect) => (Action::PublicAvatarPick(i), rect, Look::PublicAvatarTile(i)),
            Laid::More(s, rect) => (Action::PublicAvatarMore(f.sections[s].kind), rect, Look::PublicAvatarButton),
            Laid::Retry(_, rect) => (Action::PublicAvatarRetry, rect, Look::PublicAvatarButton),
            _ => continue,
        };
        let rect = rect.translate(vec2(0.0, TOP - scroll));
        if rect.bottom() > TOP && rect.top() < 576.0 {
            out.push(Item { action, rect, look });
        }
    }
    // The side pane: the maker (their avatars), Equip, and Sign in to VRChat when that is what to do.
    if let (Some((a, _, _)), Some(view)) = (&f.selected, &f.equip) {
        let (equip, sign_in) = pane_buttons(f);
        if !a.author.is_empty() {
            out.push(Item { action: Action::PublicAvatarMaker, rect: pane_maker(), look: Look::PublicAvatarButton });
        }
        if !view.hidden {
            out.push(Item { action: Action::PublicAvatarEquip, rect: equip, look: Look::PublicAvatarButton });
        }
        if let Some(star) = pane_star(f) {
            out.push(Item { action: Action::PublicAvatarFavorites, rect: star, look: Look::PublicAvatarButton });
        }
        if let Some(pick) = picker(f) {
            for (i, rect) in &pick.rows {
                if !matches!(f.favorite_rows.get(*i), Some(gallery::FavoriteRow::Note(_))) {
                    out.push(Item { action: Action::PublicAvatarFavorite(*i), rect: *rect, look: Look::PublicAvatarButton });
                }
            }
            if let Some(rect) = pick.refresh {
                out.push(Item { action: Action::PublicAvatarFavoritesRefresh, rect, look: Look::PublicAvatarButton });
            }
            if pick.pages > 1 {
                if pick.page > 0 {
                    out.push(Item { action: Action::PublicAvatarFavoritePage(false), rect: pick.previous, look: Look::PublicAvatarButton });
                }
                if pick.page + 1 < pick.pages {
                    out.push(Item { action: Action::PublicAvatarFavoritePage(true), rect: pick.next, look: Look::PublicAvatarButton });
                }
            }
            // Over the details: what lies under the card takes nothing.
            return out;
        }
        if view.sign_in {
            out.push(Item { action: Action::ConnectVrchat, rect: sign_in, look: Look::PublicAvatarButton });
        } else if view.undo.is_some() {
            out.push(Item { action: Action::PublicAvatarUndo, rect: sign_in, look: Look::PublicAvatarButton });
        }
    } else if f.sections.iter().any(|s| matches!(s.load, Load::Off(_)) && s.kind != Kind::Found) && f.scope.as_ref().is_some_and(|s| !s.signed_in()) {
        out.push(Item { action: Action::ConnectVrchat, rect: r(PANE.left() + 24.0, PANE.center().y + 60.0, PANE.width() - 48.0, BUTTON_H), look: Look::PublicAvatarButton });
    }
    out
}

/// Where the side pane's picture (beside its name and maker), the maker's button, Equip and Sign in lie.
fn pane_picture() -> Rect {
    Rect::from_min_size(PANE.min, vec2(150.0, 112.0))
}
fn pane_maker() -> Rect {
    let pic = pane_picture();
    Rect::from_min_max(pos2(pic.right() + 12.0, pic.top() + 56.0), pos2(PANE.right(), pic.top() + 92.0))
}
/// The room of the line under Equip: two rows, up to four for a longer one (a letter of Chinese, Japanese or Korean as wide as two).
fn pane_line_rows(words: &str) -> usize {
    let wide = |c: char| if ('\u{1100}'..'\u{ffff}').contains(&c) && !('\u{2000}'..'\u{2e80}').contains(&c) { 2 } else { 1 };
    words.lines().map(|l| l.chars().map(wide).sum::<usize>().div_ceil(46).max(1)).sum::<usize>().clamp(2, 4)
}
fn pane_line_h(f: &AvatarsFacts) -> f32 {
    f.equip.as_ref().and_then(|v| v.line.as_ref()).map_or(0.0, |(words, _)| 10.0 + 18.0 * pane_line_rows(words) as f32)
}
fn pane_buttons(f: &AvatarsFacts) -> (Rect, Rect) {
    let star = if f.favorite.is_some() { STAR_W + 8.0 } else { 0.0 };
    let equip = r(PANE.left(), pane_picture().bottom() + 12.0, PANE.width() - star, 52.0);
    let lines = pane_line_h(f);
    (equip, r(PANE.left(), equip.bottom() + 8.0 + lines, PANE.width(), 44.0))
}
/// The favourites' star beside Equip (signed in, an avatar that can be worn): pressed, the lists to put it in or take it out.
const STAR_W: f32 = 52.0;
fn pane_star(f: &AvatarsFacts) -> Option<Rect> {
    f.favorite.as_ref()?;
    let (equip, _) = pane_buttons(f);
    Some(Rect::from_min_size(pos2(PANE.right() - STAR_W, equip.top()), vec2(STAR_W, equip.height())))
}

/// The favourites' choices while open: a card over the pane's details, its rows a page at a time (never a list that scrolls
/// in the page), each saying its list's name and how full it is before anything is sent.
#[derive(Clone, Debug, PartialEq)]
struct Picker {
    card: Rect,
    /// Each row on this page: its place in [`AvatarsFacts::favorite_rows`], where it lies.
    rows: Vec<(usize, Rect)>,
    page: usize,
    pages: usize,
    previous: Rect,
    next: Rect,
    /// Read the favourites again: shown when they could not be read.
    refresh: Option<Rect>,
    /// What the last change said, at the card's foot.
    result: Option<Rect>,
}

const FAV_HEAD: f32 = 40.0;
const FAV_ROW: f32 = 50.0;
const FAV_GAP: f32 = 6.0;
const FAV_FOOT: f32 = 44.0;

fn picker(f: &AvatarsFacts) -> Option<Picker> {
    let page = f.favorite_page?;
    f.favorite.as_ref()?;
    let card = Rect::from_min_max(pos2(PANE.left(), pane_details_top(f) - 4.0), PANE.max);
    let inner = card.shrink2(vec2(10.0, 8.0));
    let n = f.favorite_rows.len();
    let failed = !f.favorite_reading && f.favorite_rows.iter().any(|row| matches!(row, gallery::FavoriteRow::Note(_)));
    let result_h = if f.favorite_result.is_some() { 40.0 } else { 0.0 };
    let refresh_h = if failed { BUTTON_H + FAV_GAP } else { 0.0 };
    let room = inner.height() - FAV_HEAD - result_h - refresh_h;
    let fits = (((room + FAV_GAP) / (FAV_ROW + FAV_GAP)).floor() as usize).max(1);
    // Pages only when they do not all fit: the foot then takes the room of a row.
    let per = if n <= fits { fits } else { ((((room - FAV_FOOT) + FAV_GAP) / (FAV_ROW + FAV_GAP)).floor() as usize).max(1) };
    let pages = n.div_ceil(per).max(1);
    let page = page.min(pages - 1);
    let mut y = inner.top() + FAV_HEAD;
    let rows = (page * per..(page * per + per).min(n))
        .map(|i| {
            let rect = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), FAV_ROW));
            y += FAV_ROW + FAV_GAP;
            (i, rect)
        })
        .collect();
    let refresh = failed.then(|| Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), BUTTON_H)));
    let foot = inner.bottom() - if pages > 1 { FAV_FOOT } else { 0.0 };
    let result = f.favorite_result.as_ref().map(|_| Rect::from_min_max(pos2(inner.left(), foot - result_h), pos2(inner.right(), foot)));
    let arrows = inner.bottom() - 40.0;
    let previous = Rect::from_min_size(pos2(inner.left(), arrows), vec2(56.0, 40.0));
    let next = Rect::from_min_size(pos2(inner.right() - 56.0, arrows), vec2(56.0, 40.0));
    Some(Picker { card, rows, page, pages, previous, next, refresh, result })
}

/// Where the details start under Equip, its line and Sign in.
fn pane_details_top(f: &AvatarsFacts) -> f32 {
    let (equip, sign_in) = pane_buttons(f);
    let view = f.equip.as_ref();
    if view.is_some_and(|v| v.sign_in || v.undo.is_some()) {
        sign_in.bottom() + 12.0
    } else if view.is_some_and(|v| v.line.is_some()) {
        equip.bottom() + 8.0 + pane_line_h(f)
    } else {
        equip.bottom() + 14.0
    }
}

/// The one platform chosen, if one alone is (the menus' chip chooses one at a time; the window's, several).
pub fn single(p: orbiters_core::avatar_search::Platforms) -> Option<Platform> {
    let chosen: Vec<Platform> = Platform::ALL.into_iter().filter(|q| p.has(*q)).collect();
    (chosen.len() == 1).then(|| chosen[0])
}
/// Only `p` chosen (none: any).
pub fn only(p: Option<Platform>) -> orbiters_core::avatar_search::Platforms {
    let mut out = orbiters_core::avatar_search::Platforms::default();
    if let Some(p) = p {
        out.add(p);
    }
    out
}
/// The next last-upload choice, and the next order.
pub fn next_within(w: Option<u32>) -> Option<u32> {
    let all = crate::public_avatars::WITHIN;
    all[(all.iter().position(|x| *x == w).unwrap_or(0) + 1) % all.len()]
}
pub fn next_sort(s: orbiters_core::avatar_search::Sort) -> orbiters_core::avatar_search::Sort {
    let all = orbiters_core::avatar_search::Sort::ALL;
    all[(all.iter().position(|x| *x == s).unwrap_or(0) + 1) % all.len()]
}

/// The platforms chosen, in words on a chip.
fn platforms_words(p: orbiters_core::avatar_search::Platforms) -> String {
    let chosen: Vec<&str> = Platform::ALL.into_iter().filter(|q| p.has(*q)).map(crate::public_avatars::platform_name).collect();
    if chosen.is_empty() {
        tr(gallery::ANY_PLATFORM).to_string()
    } else {
        chosen.join(" + ")
    }
}
fn rank_words(r: Option<Rank>) -> String {
    match r {
        None => tr(gallery::ANY_RANK).to_string(),
        Some(r) => orbiters_i18n::fill(tr(mark("{rank} or better")), &[("rank", &crate::public_avatars::rank_name(r))]),
    }
}

/// The next platform a press on its chip chooses, and the next rank.
pub fn next_platform(p: Option<Platform>) -> Option<Platform> {
    match p {
        None => Some(Platform::Pc),
        Some(Platform::Pc) => Some(Platform::Android),
        Some(Platform::Android) => Some(Platform::Ios),
        Some(Platform::Ios) => None,
    }
}
pub fn next_rank(r: Option<Rank>) -> Option<Rank> {
    match r {
        None => Some(Rank::Good),
        Some(Rank::Excellent | Rank::Good) => Some(Rank::Medium),
        _ => None,
    }
}

/// The page under its items: the lists' names, their lines and grey tiles, the side pane's words, the keyboard's room.
pub fn draw_page(p: &Painter, facts: &Facts) {
    let f = &facts.public_avatars;
    if f.keys && !facts.no_page_keys() {
        // What the search finds, said under the field while typing.
        let said = f.sections.first().map(|s| match &s.load {
            Load::Loading => tr("Searching…").to_string(),
            Load::Off(why) | Load::Failed(why) => why.clone(),
            Load::Ready { .. } if !s.tiles.is_empty() => orbiters_i18n::fill(&orbiters_i18n::tr_n("{count} avatar", "{count} avatars", s.tiles.len() as u64), &[("count", &s.tiles.len())]),
            Load::Ready { .. } => s.note.clone().unwrap_or_default(),
        });
        let words = said.filter(|w| !w.is_empty()).unwrap_or_else(|| tr(mark("Type the avatar's name, then Search.")).to_string());
        let mut job = egui::text::LayoutJob::simple(words, look::font(16.0, weight::MEDIUM), look::muted(), 940.0);
        job.halign = egui::Align::Center;
        p.galley(pos2(512.0, 120.0), p.layout_job(job), look::muted());
        return;
    }
    let list = p.with_clip_rect(Rect::from_min_max(pos2(0.0, TOP - 6.0), pos2(BAR_X - 2.0, 576.0)));
    let scroll = facts.gallery_scroll;
    let at = |y: f32| y + TOP - scroll;
    for laid in layout(f).0 {
        match laid {
            Laid::Section(s, y) => {
                let Some(section) = f.sections.get(s) else { continue };
                let y = at(y) + SECTION_H / 2.0 - 2.0;
                let font = look::font(18.0, weight::BOLD);
                let name = match (section.kind, &f.author) {
                    (Kind::Author, Some(a)) => orbiters_i18n::fill(tr(gallery::BY_MAKER), &[("author", &a.name)]),
                    _ => section.kind.title().to_string(),
                };
                let wide = list.layout_no_wrap(name.clone(), font.clone(), look::label()).size().x;
                list.text(pos2(X, y), Align2::LEFT_CENTER, name, font, look::label());
                let count = match section.load {
                    Load::Loading if section.tiles.is_empty() => tr("Loading…").to_string(),
                    _ if !section.tiles.is_empty() => orbiters_i18n::fill(&orbiters_i18n::tr_n("{count} avatar", "{count} avatars", section.tiles.len() as u64), &[("count", &section.tiles.len())]),
                    _ => String::new(),
                };
                list.text(pos2(X + wide + 12.0, y + 1.0), Align2::LEFT_CENTER, count, look::font(15.0, weight::MEDIUM), look::muted());
            }
            Laid::Note(s, y) => {
                let Some(section) = f.sections.get(s) else { continue };
                let words = match (&section.load, &section.note) {
                    (Load::Off(why) | Load::Failed(why), _) => why.clone(),
                    (_, Some(note)) => note.clone(),
                    _ if section.filtered => tr(gallery::FILTERED_OUT).to_string(),
                    _ if section.kind == Kind::Found => tr(gallery::NOTHING_FOUND).to_string(),
                    _ => String::new(),
                };
                let job = egui::text::LayoutJob::simple(words, look::font(15.0, weight::MEDIUM), look::muted(), GRID_W);
                list.galley(pos2(X, at(y)), list.layout_job(job), look::muted());
            }
            Laid::Grey(rect) => {
                let rect = rect.translate(vec2(0.0, TOP - scroll));
                let pic = Rect::from_min_size(rect.min, vec2(rect.width(), picture_h()));
                orbiters_ui::paint::fill_convex(&list, &orbiters_ui::paint::squircle_points_corners(pic, [theme::squircle(14.0); 4]), |_| look::tile());
                list.tile_filled(Rect::from_min_size(pos2(rect.left() + 2.0, pic.bottom() + 12.0), vec2(rect.width() * 0.6, 10.0)), look::radius(5.0), look::tile());
            }
            _ => {}
        }
    }
    draw_pane(p, f);
}

/// The side pane: the avatar picked (its picture beside its name, maker and upload, Equip and what it says, then each build
/// with its rank and download size, its styles, content warnings and description), or how to pick one.
fn draw_pane(p: &Painter, f: &AvatarsFacts) {
    use crate::public_avatars::{platform_name, rank_colour, rank_name, when};
    use crate::public_avatars::Checked;
    let Some((a, checked, picture)) = &f.selected else {
        let c = PANE.center() - vec2(0.0, 40.0);
        widgets::icon(p, c - vec2(0.0, 30.0), icons::PERSON_ARMS_SPREAD, 50.0, look::muted());
        let mut job = egui::text::LayoutJob::simple(tr(gallery::PICK_ONE).to_string(), look::font(16.0, weight::MEDIUM), look::muted(), PANE.width() - 40.0);
        job.halign = egui::Align::Center;
        p.galley(pos2(c.x, c.y + 14.0), p.layout_job(job), look::muted());
        return;
    };
    let pic = pane_picture();
    let radii = [theme::squircle(12.0); 4];
    match picture {
        Some(id) => squircle_picture(p, pic, radii, *id, cover_uv_of(pic.size(), 4.0 / 3.0), Color32::WHITE),
        None => {
            orbiters_ui::paint::fill_convex(p, &orbiters_ui::paint::squircle_points_corners(pic, radii), |_| look::tile());
            widgets::icon(p, pic.center(), icons::USER, 40.0, look::muted());
        }
    }
    let x = pic.right() + 12.0;
    let room = PANE.right() - x;
    let mut job = egui::text::LayoutJob::simple(a.name.clone(), look::font(19.0, weight::BOLD), look::label(), room);
    job.wrap.max_rows = 2;
    p.galley(pos2(x, pic.top() + 2.0), p.layout_job(job), look::label());
    let details = match checked {
        Checked::Public(d) => Some(d.as_ref()),
        _ => None,
    };
    let upload = match details {
        Some(d) => [when(&a.updated), orbiters_i18n::fill(tr(mark("version {n}")), &[("n", &d.version)])].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
        None => when(&a.updated),
    };
    let font = look::font(13.0, weight::MEDIUM);
    p.text(pos2(x, pic.bottom() - 8.0), Align2::LEFT_CENTER, fit(p, &upload, &font, room), font, look::muted());
    let (equip, _) = pane_buttons(f);
    if let Some((words, warn)) = f.equip.as_ref().and_then(|v| v.line.clone()) {
        let top = if f.equip.as_ref().is_some_and(|v| v.hidden) { equip.top() } else { equip.bottom() + 6.0 };
        let colour = if warn { theme::WARN } else { look::muted() };
        let rows = pane_line_rows(&words);
        let mut job = egui::text::LayoutJob::simple(words, look::font(13.5, weight::MEDIUM), colour, PANE.width());
        job.wrap.max_rows = rows;
        p.galley(pos2(PANE.left(), top), p.layout_job(job), colour);
    }
    // The details, as many lines as the pane has room for.
    let mut y = pane_details_top(f);
    let bottom = PANE.bottom();
    let line = |p: &Painter, y: &mut f32, words: String, colour: Color32, rows: usize| {
        if words.trim().is_empty() || *y + 18.0 > bottom {
            return;
        }
        let mut job = egui::text::LayoutJob::simple(words, look::font(13.5, weight::MEDIUM), colour, PANE.width());
        job.wrap.max_rows = rows.min(((bottom - *y) / 19.0).floor().max(1.0) as usize);
        let g = p.layout_job(job);
        let h = g.size().y;
        p.galley(pos2(PANE.left(), *y), g, colour);
        *y += h + 6.0;
    };
    // What the last change of its favourites said (the card says it while open).
    if let (Some((words, failed)), None) = (&f.favorite_result, f.favorite_page) {
        line(p, &mut y, words.clone(), if *failed { theme::WARN } else { look::accent() }, 2);
    }
    // Each build: its rank, its download size.
    let builds: Vec<(Option<Platform>, Option<Rank>, Option<u64>, bool)> = match details {
        Some(d) => d.current().into_iter().map(|b| (b.platform, b.rank, b.size, b.impostor)).collect(),
        None => Platform::ALL.into_iter().filter(|q| a.platforms.has(*q)).map(|q| (Some(q), a.performance.of(q), None, false)).collect(),
    };
    for (platform, rank, size, impostor) in builds.into_iter().take(4) {
        if y + 26.0 > bottom {
            break;
        }
        let chip = r(PANE.left(), y, PANE.width(), 26.0);
        p.tile_filled(chip, look::radius(13.0), look::tile());
        let mut tx = chip.left() + 12.0;
        if let Some(rank) = rank.filter(|_| !impostor) {
            p.circle_filled(pos2(tx + 2.0, chip.center().y), 4.5, rank_colour(rank));
            tx += 13.0;
        }
        let name = platform.map_or("?", platform_name);
        let head = match (rank, impostor) {
            (_, true) => format!("{name} · {}", tr(mark("Impostor"))),
            (Some(r), _) => format!("{name} · {}", rank_name(r)),
            (None, _) => name.to_string(),
        };
        let font = look::font(13.5, weight::SEMIBOLD);
        p.text(pos2(tx, chip.center().y), Align2::LEFT_CENTER, head, font, look::label());
        if let Some(n) = size {
            p.text(pos2(chip.right() - 12.0, chip.center().y), Align2::RIGHT_CENTER, orbiters_ui::format::bytes(n as f64), look::font(13.0, weight::MEDIUM), look::muted());
        }
        y += 32.0;
    }
    if let Some(d) = details {
        if !d.content_tags.is_empty() {
            let warnings = d.content_tags.iter().map(|t| t.trim_start_matches("content_").replace('_', " ")).collect::<Vec<_>>().join(", ");
            line(p, &mut y, orbiters_i18n::fill(tr(mark("Content: {tags}")), &[("tags", &warnings)]), theme::WARN, 1);
        }
        if !d.styles.is_empty() {
            line(p, &mut y, d.styles.join(" · "), look::muted(), 1);
        }
    }
    line(p, &mut y, a.description.clone(), look::muted(), 4);
    draw_picker(p, f);
}

/// The favourites' card: what the star says now, then each list (or why there is none yet), and the page's arrows.
fn draw_picker(p: &Painter, f: &AvatarsFacts) {
    let Some(pick) = picker(f) else { return };
    let radius = look::radius(16.0);
    p.tile_filled(pick.card, radius, theme::ink_750());
    p.tile_stroke(pick.card, radius, Stroke::new(1.0, theme::alpha(look::label(), 0.10)), egui::StrokeKind::Inside);
    let inner = pick.card.shrink2(vec2(10.0, 8.0));
    let head = f.favorite.as_ref().map(|(label, _, _)| label.clone()).unwrap_or_default();
    let on = f.favorite.as_ref().is_some_and(|(_, _, on)| *on);
    let centre = pos2(inner.left() + 12.0, inner.top() + FAV_HEAD / 2.0 - 2.0);
    if on {
        widgets::icon_fill(p, centre, icons::STAR, 18.0, theme::WARN);
    } else {
        widgets::icon(p, centre, icons::STAR, 18.0, look::muted());
    }
    let font = look::font(16.0, weight::BOLD);
    p.text(pos2(inner.left() + 30.0, centre.y), Align2::LEFT_CENTER, fit(p, &head, &font, inner.width() - 30.0), font, look::label());
    for (i, rect) in &pick.rows {
        if let Some(gallery::FavoriteRow::Note(words)) = f.favorite_rows.get(*i) {
            let colour = if f.favorite_reading { look::muted() } else { theme::WARN };
            let mut job = egui::text::LayoutJob::simple(words.clone(), look::font(14.0, weight::MEDIUM), colour, rect.width());
            job.wrap.max_rows = 2;
            p.galley(pos2(rect.left() + 4.0, rect.top() + 4.0), p.layout_job(job), colour);
        }
    }
    if let (Some(rect), Some((words, failed))) = (pick.result, &f.favorite_result) {
        let colour = if *failed { theme::WARN } else { look::accent() };
        let mut job = egui::text::LayoutJob::simple(words.clone(), look::font(13.5, weight::MEDIUM), colour, rect.width());
        job.wrap.max_rows = 2;
        p.galley(rect.left_top(), p.layout_job(job), colour);
    }
    if pick.pages > 1 {
        let font = look::font(14.0, weight::SEMIBOLD);
        p.text(pos2(inner.center().x, pick.previous.center().y), Align2::CENTER_CENTER, format!("{}/{}", pick.page + 1, pick.pages), font, look::muted());
    }
}

/// The favourites' star, a list's row, Read again and the arrows of the favourites' card.
fn draw_favorite_item(p: &Painter, item: &Item, f: &AvatarsFacts, hovered: bool, pressed: bool) {
    let rect = item.rect;
    let fill = |live: bool| if !live { look::tile() } else if pressed { theme::mix(look::tile_hover(), Color32::BLACK, 0.2) } else if hovered { look::tile_hover() } else { look::tile() };
    match item.action {
        Action::PublicAvatarFavorites => {
            let Some((_, enabled, on)) = f.favorite.clone() else { return };
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, fill(enabled));
            if f.favorite_page.is_some() {
                p.tile_stroke(rect, radius, Stroke::new(2.0, look::accent()), egui::StrokeKind::Inside);
            }
            let ink = if !enabled { theme::alpha(look::muted(), 0.6) } else if on { theme::WARN } else { look::label() };
            if on {
                widgets::icon_fill(p, rect.center(), icons::STAR, 24.0, ink);
            } else {
                widgets::icon(p, rect.center(), icons::STAR, 24.0, ink);
            }
        }
        Action::PublicAvatarFavorite(i) => {
            let radius = look::radius(12.0);
            match f.favorite_rows.get(i) {
                Some(gallery::FavoriteRow::Add { label, detail, refused, .. }) => {
                    p.tile_filled(rect, radius, fill(!refused));
                    let ink = if *refused { look::muted() } else { look::label() };
                    widgets::icon(p, pos2(rect.left() + 22.0, rect.center().y), if *refused { icons::STAR } else { icons::PLUS }, 18.0, if *refused { look::muted() } else { look::accent() });
                    let small = look::font(13.0, weight::MEDIUM);
                    let detail_w = p.layout_no_wrap(detail.clone(), small.clone(), look::muted()).size().x.min(rect.width() * 0.42);
                    let (words, font) = fitted(p, label, 15.5, weight::SEMIBOLD, rect.width() - 56.0 - detail_w - 12.0, 12.0);
                    p.text(pos2(rect.left() + 42.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
                    let detail_ink = if *refused { theme::WARN } else { look::muted() };
                    p.text(pos2(rect.right() - 14.0, rect.center().y), Align2::RIGHT_CENTER, fit(p, detail, &small, detail_w), small, detail_ink);
                }
                Some(gallery::FavoriteRow::Remove { label }) => {
                    p.tile_filled(rect, radius, fill(true));
                    widgets::icon(p, pos2(rect.left() + 22.0, rect.center().y), icons::TRASH, 18.0, theme::WARN);
                    let (words, font) = fitted(p, label, 15.5, weight::SEMIBOLD, rect.width() - 56.0, 12.0);
                    p.text(pos2(rect.left() + 42.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
                }
                _ => {}
            }
        }
        Action::PublicAvatarFavoritesRefresh => {
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, fill(!f.favorite_reading));
            let ink = if f.favorite_reading { look::muted() } else { look::label() };
            let (words, font) = fitted(p, tr(gallery::FAVORITES_REFRESH), 15.5, weight::SEMIBOLD, rect.width() - 64.0, 12.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
            let start = rect.center().x - (wide + 28.0) / 2.0;
            widgets::icon(p, pos2(start + 9.0, rect.center().y), icons::ARROW_CLOCKWISE, 18.0, ink);
            p.text(pos2(start + 28.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        Action::PublicAvatarFavoritePage(next) => {
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill(true));
            widgets::icon(p, rect.center(), if next { icons::CARET_RIGHT } else { icons::CARET_LEFT }, 20.0, look::label());
        }
        _ => {}
    }
}

/// One of the page's items.
pub fn draw_item(p: &Painter, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    let f = &facts.public_avatars;
    let rect = item.rect;
    match item.look {
        Look::PublicAvatarTile(i) => {
            let Some(tile) = f.tiles.get(i) else { return };
            let list = p.with_clip_rect(Rect::from_min_max(pos2(0.0, TOP - 6.0), pos2(BAR_X - 2.0, 576.0)));
            let pic = Rect::from_min_size(rect.min, vec2(rect.width(), picture_h()));
            let radii = [theme::squircle(14.0); 4];
            let tint = if pressed { Color32::from_gray(200) } else { Color32::WHITE };
            match tile.picture {
                Some(id) => squircle_picture(&list, pic, radii, id, cover_uv_of(pic.size(), 4.0 / 3.0), tint),
                None => {
                    orbiters_ui::paint::fill_convex(&list, &orbiters_ui::paint::squircle_points_corners(pic, radii), |_| theme::ink_750());
                    widgets::icon(&list, pic.center(), icons::USER, 36.0, look::muted());
                }
            }
            if tile.selected {
                list.tile_stroke(pic.expand(1.5), look::radius(15.5), Stroke::new(3.0, look::accent()), egui::StrokeKind::Middle);
            } else if hovered {
                list.tile_stroke(pic.shrink(1.0), look::radius(14.0), Stroke::new(2.0, look::accent()), egui::StrokeKind::Middle);
            }
            // In the player's VRChat favourites: a star at the picture's top left (Wearing's check has the right).
            if tile.favorite {
                let badge = pos2(pic.left() + 18.0, pic.top() + 18.0);
                list.circle_filled(badge, 13.0, theme::alpha(Color32::BLACK, 0.55));
                widgets::icon_fill(&list, badge, icons::STAR, 15.0, theme::WARN);
            }
            if tile.worn {
                let badge = pos2(pic.right() - 18.0, pic.top() + 18.0);
                list.circle_filled(badge, 13.0, look::accent());
                widgets::icon(&list, badge, icons::CHECK, 15.0, look::on_accent());
            }
            let font = look::font(15.5, weight::SEMIBOLD);
            let colour = if tile.selected { theme::mix(look::accent(), Color32::WHITE, 0.35) } else { look::label() };
            list.text(pos2(rect.left() + 2.0, pic.bottom() + 14.0), Align2::LEFT_CENTER, fit(&list, &tile.avatar.name, &font, rect.width() - 4.0), font, colour);
            if !tile.avatar.author.is_empty() {
                let font = look::font(13.0, weight::MEDIUM);
                list.text(pos2(rect.left() + 2.0, pic.bottom() + 34.0), Align2::LEFT_CENTER, fit(&list, &tile.avatar.author, &font, rect.width() - 4.0), font, look::muted());
            }
        }
        Look::PublicAvatarField => {
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if hovered || f.typing { look::tile_hover() } else { look::tile() });
            if f.typing {
                p.tile_stroke(rect, radius, Stroke::new(2.0, look::accent()), egui::StrokeKind::Inside);
            }
            widgets::icon(p, pos2(rect.left() + 26.0, rect.center().y), icons::MAGNIFYING_GLASS, 20.0, look::muted());
            let font = look::font(18.0, weight::MEDIUM);
            let room = rect.width() - 64.0;
            draw_field_text(p, rect.left() + 48.0, rect.center().y, room, &f.query, tr(gallery::SEARCH_HINT), f.cursor, font, look::label(), look::muted(), look::accent(), f.typing);
        }
        Look::PublicAvatarChip => {
            let radius = look::radius(rect.height() / 2.0);
            let set = match item.action {
                Action::PublicAvatarPlatform => f.filters.platforms.known(),
                Action::PublicAvatarRank => f.filters.at_least.is_some(),
                Action::PublicAvatarWithin => f.filters.updated_within.is_some(),
                Action::PublicAvatarSort => f.filters.sort != orbiters_core::avatar_search::Sort::Listed,
                _ => true,
            };
            let fill = if pressed { theme::mix(look::tile_hover(), Color32::BLACK, 0.2) } else if hovered { look::tile_hover() } else { look::tile() };
            p.tile_filled(rect, radius, fill);
            if set {
                p.tile_stroke(rect, radius, Stroke::new(2.0, look::accent()), egui::StrokeKind::Inside);
            }
            let (icon, words) = match item.action {
                Action::PublicAvatarPlatform => (icons::DESKTOP, platforms_words(f.filters.platforms)),
                Action::PublicAvatarRank => (icons::GAUGE, rank_words(f.filters.at_least)),
                Action::PublicAvatarWithin => (icons::CLOCK, crate::public_avatars::within_name(f.filters.updated_within).to_string()),
                Action::PublicAvatarSort => (icons::LIST, crate::public_avatars::sort_name(f.filters.sort).to_string()),
                _ => (icons::X, f.author.as_ref().map(|a| a.name.clone()).unwrap_or_default()),
            };
            let (words, font) = fitted(p, &words, 16.0, weight::SEMIBOLD, rect.width() - 56.0, 12.5);
            widgets::icon(p, pos2(rect.left() + 22.0, rect.center().y), icon, 18.0, if set { look::accent() } else { look::muted() });
            p.text(pos2(rect.left() + 40.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
        }
        Look::PublicAvatarKey => {
            let radius = look::radius(10.0);
            p.tile_filled(rect, radius, if pressed { look::accent() } else if hovered { look::tile_hover() } else { look::tile() });
            let ink = if pressed { look::on_accent() } else { look::label() };
            match item.action {
                Action::PublicAvatarBackspace => widgets::icon(p, rect.center(), icons::BACKSPACE, 22.0, ink),
                Action::PublicAvatarClear => {
                    let font = look::font(17.0, weight::SEMIBOLD);
                    let words = fit(p, tr("Clear"), &font, rect.width() - 52.0);
                    let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
                    let start = rect.center().x - (wide + 28.0) / 2.0;
                    widgets::icon(p, pos2(start + 9.0, rect.center().y), icons::X, 18.0, ink);
                    p.text(pos2(start + 28.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
                }
                Action::PublicAvatarKey(' ') => {}
                Action::PublicAvatarKey(c) => {
                    p.text(rect.center(), Align2::CENTER_CENTER, c.to_string(), look::font(22.0, weight::SEMIBOLD), ink);
                }
                _ => {}
            }
        }
        Look::PublicAvatarButton if matches!(item.action, Action::PublicAvatarFavorites | Action::PublicAvatarFavorite(_) | Action::PublicAvatarFavoritesRefresh | Action::PublicAvatarFavoritePage(_)) => {
            draw_favorite_item(p, item, f, hovered, pressed);
        }
        Look::PublicAvatarButton => {
            let (icon, words, primary, enabled) = match item.action {
                Action::PublicAvatarDone => (icons::MAGNIFYING_GLASS, tr("Search").to_string(), true, true),
                Action::PublicAvatarMore(_) => (icons::PLUS, tr(gallery::MORE).to_string(), false, true),
                Action::PublicAvatarRetry => (icons::ARROW_CLOCKWISE, tr(gallery::RETRY).to_string(), false, true),
                Action::ConnectVrchat => (icons::SIGN_IN, tr("Sign in to VRChat").to_string(), false, true),
                Action::PublicAvatarMaker => {
                    let name = f.selected.as_ref().map(|(a, _, _)| a.author.clone()).unwrap_or_default();
                    (icons::USER_CIRCLE, orbiters_i18n::fill(tr(gallery::BY), &[("author", &name)]), false, true)
                }
                Action::PublicAvatarEquip => match &f.equip {
                    Some(v) => (v.glyph, v.label.to_string(), true, v.enabled),
                    None => return,
                },
                Action::PublicAvatarUndo => match f.equip.as_ref().and_then(|v| v.undo.clone()) {
                    Some(words) => (icons::ARROW_COUNTER_CLOCKWISE, words, false, true),
                    None => return,
                },
                _ => return,
            };
            let radius = look::radius(rect.height() / 2.0);
            let fill = match (primary, enabled) {
                (true, true) if pressed => theme::mix(look::accent(), Color32::BLACK, 0.25),
                (true, true) if hovered => theme::mix(look::accent(), Color32::WHITE, 0.15),
                (true, true) => look::accent(),
                (true, false) => theme::alpha(look::accent(), 0.35),
                _ if pressed => theme::mix(look::tile_hover(), Color32::BLACK, 0.2),
                _ if hovered => look::tile_hover(),
                _ => look::tile(),
            };
            p.tile_filled(rect, radius, fill);
            let ink = if primary { look::on_accent() } else { look::label() };
            let (words, font) = fitted(p, &words, 17.0, weight::BOLD, rect.width() - 64.0, 13.0);
            let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
            let start = rect.center().x - (wide + 30.0) / 2.0;
            widgets::icon(p, pos2(start + 10.0, rect.center().y), icon, 20.0, ink);
            p.text(pos2(start + 30.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
        }
        _ => {}
    }
}

/// What the caption says of the page's parts.
pub fn caption(action: Action, facts: &Facts) -> Option<(String, String)> {
    let f = &facts.public_avatars;
    Some(match action {
        Action::PublicAvatars => (tr(gallery::TITLE).into(), tr(OPEN_WHY).into()),
        Action::PublicAvatarPick(i) => {
            let tile = f.tiles.get(i)?;
            let by = if tile.avatar.author.is_empty() { String::new() } else { orbiters_i18n::fill(tr(gallery::BY), &[("author", &tile.avatar.author)]) };
            (tile.avatar.name.clone(), by)
        }
        Action::PublicAvatarField => (tr(gallery::SEARCH_HINT).into(), tr(mark("Press to type a name.")).into()),
        Action::PublicAvatarPlatform => (platforms_words(f.filters.platforms), tr(mark("Press for the next platform: only avatars made for it show.")).into()),
        Action::PublicAvatarWithin => (crate::public_avatars::within_name(f.filters.updated_within).into(), tr(mark("Press for the next choice: only avatars updated since then show.")).into()),
        Action::PublicAvatarSort => (crate::public_avatars::sort_name(f.filters.sort).into(), tr(mark("Press for the next order of every list.")).into()),
        Action::PublicAvatarMaker => {
            let (a, _, _) = f.selected.as_ref()?;
            (a.author.clone(), tr(crate::public_avatars::MAKER_HINT).into())
        }
        Action::PublicAvatarMakerClear => (f.author.as_ref().map(|a| a.name.clone()).unwrap_or_default(), tr(mark("Press to see every list again.")).into()),
        Action::PublicAvatarRank => (rank_words(f.filters.at_least), tr(mark("Press for the next rank: only avatars ranked this well or better show.")).into()),
        Action::PublicAvatarFavorites => (f.favorite.as_ref()?.0.clone(), String::new()),
        Action::PublicAvatarFavoritesRefresh => (tr(gallery::FAVORITES_REFRESH).into(), String::new()),
        Action::PublicAvatarFavorite(i) => match f.favorite_rows.get(i)? {
            gallery::FavoriteRow::Add { label, detail, .. } => (label.clone(), detail.clone()),
            gallery::FavoriteRow::Remove { label } => (label.clone(), String::new()),
            gallery::FavoriteRow::Note(_) => return None,
        },
        Action::PublicAvatarUndo => (f.equip.as_ref().and_then(|v| v.undo.clone())?, tr(mark("Press to put back the avatar you wore before.")).into()),
        Action::PublicAvatarEquip => {
            let (a, _, _) = f.selected.as_ref()?;
            (a.name.clone(), f.equip.as_ref().and_then(|v| v.line.as_ref().map(|(w, _)| w.clone())).unwrap_or_else(|| tr(mark("Press to wear it in VRChat.")).into()))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public_avatars::{sample, Gallery, Section, Staged};

    fn facts_of(g: &Gallery, typing: bool) -> Facts {
        let snap = Snapshot::new(Default::default());
        Facts { sheet: Some(Sheet::PublicAvatars), public_avatars: super::facts(g, &snap, typing, KeyboardLayout::Qwerty), ..Facts::default() }
    }

    fn gallery(featured: usize) -> Gallery {
        let names: Vec<String> = (0..featured).map(|n| format!("Avatar {n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut g = Gallery::default();
        g.stand_in(Staged {
            featured: Some(Section { kind: Kind::Featured, avatars: sample(&names, 0), load: Load::Ready { more: true }, note: None }),
            favorites: Some(Section { kind: Kind::Favorites, avatars: sample(&["Glass Cat", "Paper Robot"], 100), load: Load::Ready { more: false }, note: None }),
            ..Staged::default()
        });
        g
    }

    /// The grid holds three across on the left, only what is in view; the side pane never scrolls; the list scrolls to its
    /// last row; Show more ends a list that has more; every tile is large enough for a laser.
    #[test]
    fn the_lists_are_a_grid_beside_the_pane() {
        let f = facts_of(&gallery(20), false);
        let laid = items(&f);
        let tiles: Vec<&Item> = laid.iter().filter(|i| matches!(i.look, Look::PublicAvatarTile(_))).collect();
        assert!(tiles.iter().all(|i| i.rect.right() <= BAR_X && i.rect.top() < 576.0 && i.rect.bottom() > TOP), "the grid stays left of the pane, in view");
        assert!(tiles.len() <= 9, "{}", tiles.len());
        assert!(tiles[0].rect.width() > 140.0);
        let end = max_scroll(&f.public_avatars);
        assert!(end > 0.0);
        let at_end = Facts { gallery_scroll: end, ..f.clone() };
        let laid = items(&at_end);
        assert!(laid.iter().any(|i| i.action == Action::PublicAvatarPick(21)), "the favourites' last tile in view at the end");
        assert!(laid.iter().any(|i| i.action == Action::PublicAvatarMore(Kind::Featured)) || items(&Facts { gallery_scroll: end * 0.8, ..f.clone() }).iter().any(|i| i.action == Action::PublicAvatarMore(Kind::Featured)));
        assert!(!row_tops(&f.public_avatars).is_empty());
        assert!(shown(&f.public_avatars, 0.0).contains(&0));
    }

    /// Typing in VR: the field, Search, the keyboard's keys (every letter once, Backspace, space); nothing scrolls.
    /// Typing on desktop: NO on-screen keyboard, the avatar list stays visible and scrollable.
    #[test]
    fn typing_shows_the_keyboard_and_search() {
        let f = facts_of(&gallery(20), true);
        let laid = items(&f);
        assert!(laid.iter().any(|i| i.action == Action::PublicAvatarDone));
        for c in "abcdefghijklmnopqrstuvwxyz0123456789 ".chars() {
            assert_eq!(laid.iter().filter(|i| i.action == Action::PublicAvatarKey(c)).count(), 1, "{c:?}");
        }
        assert!(laid.iter().any(|i| i.action == Action::PublicAvatarBackspace));
        assert!(laid.iter().any(|i| i.action == Action::PublicAvatarClear));
        assert!(!laid.iter().any(|i| matches!(i.look, Look::PublicAvatarTile(_))));
        assert_eq!(max_scroll(&f.public_avatars), 0.0);

        let snap = Snapshot::new(Default::default());
        let desk = Facts {
            desktop: true,
            sheet: Some(Sheet::PublicAvatars),
            public_avatars: super::facts_for(&gallery(20), &snap, true, true, FieldCursor::default(), KeyboardLayout::Qwerty),
            ..Facts::default()
        };
        let laid = items(&desk);
        assert!(!laid.iter().any(|i| matches!(i.action, Action::PublicAvatarKey(_) | Action::PublicAvatarBackspace | Action::PublicAvatarClear)), "no on-screen keyboard on desktop");
        assert!(laid.iter().any(|i| matches!(i.look, Look::PublicAvatarTile(_))), "grid stays visible on desktop while typing");
        assert!(max_scroll(&desk.public_avatars) > 0.0, "grid stays scrollable on desktop while typing");
    }

    /// Picked: Equip in the pane; signed out, what to do instead (Sign in to VRChat), never Equip enabled.
    #[test]
    fn the_pane_offers_equip_or_says_what_to_do() {
        let mut g = gallery(4);
        let id = sample(&["x"], 0)[0].id.clone();
        g.stand_in(Staged {
            featured: Some(Section { kind: Kind::Featured, avatars: sample(&["A", "B", "C", "D"], 0), load: Load::Ready { more: false }, note: None }),
            selected: Some((id.clone(), Checked::Unknown)),
            ..Staged::default()
        });
        let mut snap = Snapshot::new(Default::default());
        snap.vrchat_login.allowed = true;
        let f = Facts { sheet: Some(Sheet::PublicAvatars), public_avatars: super::facts(&g, &snap, false, KeyboardLayout::Qwerty), ..Facts::default() };
        let laid = items(&f);
        assert!(laid.iter().any(|i| i.action == Action::PublicAvatarEquip && i.rect.left() >= PANE.left()));
        let equip = f.public_avatars.equip.as_ref().unwrap();
        assert!(equip.enabled && equip.press == gallery::EquipPress::SignIn && equip.label == tr(gallery::WEAR_SIGN_IN), "signed out: the button itself signs in, and says so: {equip:?}");
        assert!(!laid.iter().any(|i| i.action == Action::ConnectVrchat), "no second sign-in button beside it");
        assert!(f.public_avatars.tiles[0].selected);
        assert!(laid.iter().any(|i| i.action == Action::PublicAvatarMaker && i.rect.left() >= PANE.left()), "the maker: their avatars");
        for chip in [Action::PublicAvatarPlatform, Action::PublicAvatarRank, Action::PublicAvatarWithin, Action::PublicAvatarSort] {
            assert!(laid.iter().any(|i| i.action == chip), "{chip:?}");
        }
        let heads: Vec<Rect> = laid.iter().filter(|i| i.rect.top() < TOP).map(|i| i.rect).collect();
        for (n, a) in heads.iter().enumerate() {
            for b in &heads[n + 1..] {
                assert!(!a.intersects(*b), "the head's parts never overlap: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn favorites_keep_the_displayed_list_and_disable_full_or_unavailable_groups() {
        use crate::controller::public_avatars::{Command, FavoriteGroup};
        use orbiters_core::vrchat_api::AvatarFavorite;
        let mut g = gallery(4);
        let id = sample(&["A"], 0)[0].id.clone();
        g.stand_in(Staged {
            featured: Some(Section { kind: Kind::Featured, avatars: sample(&["A", "B"], 0), load: Load::Ready { more: false }, note: None }),
            selected: Some((id.clone(), Checked::Unknown)),
            ..Default::default()
        });
        let mut snap = Snapshot::new(Default::default());
        let user = "usr_00000000-0000-4000-8000-000000000009";
        snap.vrchat_login.allowed = true;
        snap.vrchat_login.user = serde_json::from_value(serde_json::json!({"id": user, "displayName": "SampleMember"})).ok();
        let fav = &mut snap.public_avatars.favorites;
        fav.user = Some(user.into());
        fav.read = true;
        fav.per_group = 1;
        fav.groups = ["Party", "Full", "Locked"].iter().enumerate()
            .map(|(i, name)| FavoriteGroup { tag: format!("avatars{i}"), name: name.to_string(), usable: i != 2 }).collect();
        fav.avatars.push(AvatarFavorite { id: "fav".into(), avatar: "another".into(), group: "avatars1".into() });
        let mut f = super::facts(&g, &snap, false, KeyboardLayout::Qwerty);
        f.favorite_page = Some(0);
        let avatar = &f.selected.as_ref().unwrap().0;
        assert!(matches!(f.favorite_rows[0].command(Some("usr_a"), avatar), Some(Command::Favorite { group: Some(tag), on: true, .. }) if tag == "avatars0"));
        assert!(f.favorite_rows[1].command(Some("usr_a"), avatar).is_none());
        assert!(f.favorite_rows[2].command(Some("usr_a"), avatar).is_none());
        assert!(!f.tiles[0].favorite);
        let facts = Facts { sheet: Some(Sheet::PublicAvatars), public_avatars: f, ..Facts::default() };
        let buttons = items(&facts);
        assert!(buttons.iter().any(|i| i.action == Action::PublicAvatarFavorites));
        assert!(buttons.iter().any(|i| i.action == Action::PublicAvatarFavorite(0)));
        snap.public_avatars.favorites.avatars[0].avatar = id;
        let f = super::facts(&g, &snap, false, KeyboardLayout::Qwerty);
        assert!(f.tiles[0].favorite);
        assert_eq!(f.favorite_rows.len(), 1);
        assert!(matches!(f.favorite_rows[0].command(Some("usr_a"), &f.tiles[0].avatar), Some(Command::Favorite { group: None, on: false, .. })));
    }

    /// A maker picked: the field shorter, the maker's chip beside it (pressed: every list again), their list titled.
    #[test]
    fn a_maker_picked_shows_their_chip() {
        let mut g = gallery(4);
        let maker = orbiters_core::avatar_search::Author { id: "usr_00000000-0000-4000-8000-000000000900".into(), name: "Maker Of Foxes".into() };
        g.stand_in(Staged { author: Some((maker, Section::new(Kind::Author, Load::Ready { more: false }))), featured: Some(Section { kind: Kind::Featured, avatars: sample(&["A", "B", "C", "D", "E"], 0), load: Load::Ready { more: false }, note: None }), ..Staged::default() });
        let f = facts_of(&g, false);
        let laid = items(&f);
        assert!(laid.iter().any(|i| i.action == Action::PublicAvatarMakerClear));
        assert_eq!(f.public_avatars.sections.len(), 1);
        assert_eq!(f.public_avatars.sections[0].kind, Kind::Author);
        assert_eq!(f.public_avatars.tiles.len(), 2, "theirs among the lists read here");
        let field = laid.iter().find(|i| i.action == Action::PublicAvatarField).unwrap().rect;
        let chip = laid.iter().find(|i| i.action == Action::PublicAvatarMakerClear).unwrap().rect;
        assert!(field.right() < chip.left());
    }

    #[test]
    fn the_chips_step_through_every_choice() {
        let mut p = None;
        let mut seen = Vec::new();
        for _ in 0..4 {
            p = next_platform(p);
            seen.push(p);
        }
        assert_eq!(seen, [Some(Platform::Pc), Some(Platform::Android), Some(Platform::Ios), None]);
        assert_eq!(next_rank(next_rank(next_rank(None))), None);
        assert_eq!(single(only(Some(Platform::Ios))), Some(Platform::Ios));
        assert_eq!(single(orbiters_core::avatar_search::Platforms { pc: true, ios: true, ..Default::default() }), None);
        assert_eq!(next_within(next_within(next_within(None))), None);
        let s = orbiters_core::avatar_search::Sort::Listed;
        assert_eq!(next_sort(next_sort(next_sort(next_sort(s)))), s);
    }
}
