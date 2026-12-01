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
use orbiters_n4n0_core::menu::KeyboardLayout;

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
const FIELD: Rect = Rect { min: Pos2 { x: X, y: 10.0 }, max: Pos2 { x: 580.0, y: 58.0 } };
const PLATFORM: Rect = Rect { min: Pos2 { x: 592.0, y: 10.0 }, max: Pos2 { x: 788.0, y: 58.0 } };
const RANK: Rect = Rect { min: Pos2 { x: 800.0, y: 10.0 }, max: Pos2 { x: 1000.0, y: 58.0 } };
const DONE: Rect = Rect { min: Pos2 { x: 592.0, y: 10.0 }, max: Pos2 { x: 1000.0, y: 58.0 } };

pub const OPEN_WHY: &str = mark("Find a public avatar and wear it in VRChat.");
pub const TILE_LINE: &str = mark("Find an avatar and wear it");
pub const HOW: &str = mark("Press an avatar, then Equip to wear it in VRChat.");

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
    pub keyboard: KeyboardLayout,
    pub filters: Filters,
    pub sections: Vec<SheetSection>,
    pub tiles: Vec<AvatarTile>,
    /// The avatar picked, as VRChat said it, its picture, and Equip.
    pub selected: Option<(PublicAvatar, Checked, Option<TextureId>)>,
    pub equip: Option<EquipView>,
    pub scope: Option<Scope>,
}

/// The page's facts from the gallery and the snapshot.
pub fn facts(g: &gallery::Gallery, snap: &Snapshot, typing: bool, keyboard: KeyboardLayout) -> AvatarsFacts {
    let worn = snap.n4n0.avatar_id.as_deref();
    let mut tiles = Vec::new();
    let sections = g
        .sections()
        .into_iter()
        .map(|s| {
            let first = tiles.len();
            tiles.extend(s.avatars.iter().map(|a| AvatarTile { avatar: a.clone(), picture: None, selected: g.selected_id() == Some(a.id.as_str()), worn: worn == Some(a.id.as_str()) }));
            SheetSection { kind: s.kind, tiles: first..tiles.len(), filtered: s.avatars.is_empty() && g.filtered(s.kind), load: s.load, note: s.note }
        })
        .collect();
    let selected = g.selected().map(|(a, c)| (a, c, None));
    let equip = selected.as_ref().map(|(a, c, _)| gallery::equip_view(snap, &a.id, c, worn));
    AvatarsFacts { query: g.query().to_string(), typing, keyboard, filters: g.filters, sections, tiles, selected, equip, scope: Some(Scope::of(snap)) }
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
    if f.typing {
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
    let mut out = vec![Item { action: Action::PublicAvatarField, rect: FIELD, look: Look::PublicAvatarField }];
    if f.typing {
        out.push(Item { action: Action::PublicAvatarDone, rect: DONE, look: Look::PublicAvatarButton });
        out.extend(keys(f.keyboard).into_iter().map(|(action, rect)| Item { action, rect, look: Look::PublicAvatarKey }));
        return out;
    }
    out.push(Item { action: Action::PublicAvatarPlatform, rect: PLATFORM, look: Look::PublicAvatarChip });
    out.push(Item { action: Action::PublicAvatarRank, rect: RANK, look: Look::PublicAvatarChip });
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
    // The side pane: Equip, and Sign in to VRChat when that is what to do.
    if let (Some(_), Some(view)) = (&f.selected, &f.equip) {
        let (equip, sign_in) = pane_buttons(f);
        if !view.hidden {
            out.push(Item { action: Action::PublicAvatarEquip, rect: equip, look: Look::PublicAvatarButton });
        }
        if view.sign_in {
            out.push(Item { action: Action::ConnectVrchat, rect: sign_in, look: Look::PublicAvatarButton });
        }
    } else if f.sections.iter().any(|s| matches!(s.load, Load::Off(_)) && s.kind != Kind::Found) && f.scope.as_ref().is_some_and(|s| !s.signed_in()) {
        out.push(Item { action: Action::ConnectVrchat, rect: r(PANE.left() + 24.0, PANE.center().y + 60.0, PANE.width() - 48.0, BUTTON_H), look: Look::PublicAvatarButton });
    }
    out
}

/// Where the side pane's picture, Equip and Sign in lie.
fn pane_picture() -> Rect {
    Rect::from_min_size(PANE.min, vec2(PANE.width(), (PANE.width() * 0.68).round()))
}
fn pane_buttons(f: &AvatarsFacts) -> (Rect, Rect) {
    let known = f.selected.as_ref().is_some_and(|(a, _, _)| a.platforms.known());
    let top = pane_picture().bottom() + 70.0 + if known { 34.0 } else { 0.0 };
    let equip = r(PANE.left(), top, PANE.width(), 52.0);
    let lines = f.equip.as_ref().and_then(|v| v.line.as_ref()).map_or(0.0, |_| 50.0);
    (equip, r(PANE.left(), equip.bottom() + 8.0 + lines, PANE.width(), 44.0))
}

/// A platform's words on a chip.
fn platform_words(p: Option<Platform>) -> String {
    match p {
        None => tr(gallery::ANY_PLATFORM).to_string(),
        Some(p) => crate::pages::public_avatars::platform_name(p).to_string(),
    }
}
fn rank_words(r: Option<Rank>) -> String {
    match r {
        None => tr(gallery::ANY_RANK).to_string(),
        Some(r) => orbiters_i18n::fill(tr(mark("{rank} or better")), &[("rank", &crate::pages::public_avatars::rank_name(r))]),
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
    if f.typing {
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
                let name = section.kind.title().to_string();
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
                orbiters_ui::paint::fill_convex(&list, &orbiters_ui::paint::squircle_points_corners(pic, [theme::squircle(14.0); 4]), |_| look::TILE);
                list.rect_filled(Rect::from_min_size(pos2(rect.left() + 2.0, pic.bottom() + 12.0), vec2(rect.width() * 0.6, 10.0)), look::radius(5.0), look::TILE);
            }
            _ => {}
        }
    }
    draw_pane(p, f);
}

/// The side pane: the avatar picked (its picture, name, maker, platforms and ranks, what Equip says), or how to pick one.
fn draw_pane(p: &Painter, f: &AvatarsFacts) {
    let Some((a, _, picture)) = &f.selected else {
        let c = PANE.center() - vec2(0.0, 40.0);
        widgets::icon(p, c - vec2(0.0, 30.0), icons::PERSON_ARMS_SPREAD, 50.0, look::muted());
        let mut job = egui::text::LayoutJob::simple(tr(gallery::PICK_ONE).to_string(), look::font(16.0, weight::MEDIUM), look::muted(), PANE.width() - 40.0);
        job.halign = egui::Align::Center;
        p.galley(pos2(c.x, c.y + 14.0), p.layout_job(job), look::muted());
        return;
    };
    let pic = pane_picture();
    let radii = [theme::squircle(14.0); 4];
    match picture {
        Some(id) => squircle_picture(p, pic, radii, *id, cover_uv_of(pic.size(), 4.0 / 3.0), Color32::WHITE),
        None => {
            orbiters_ui::paint::fill_convex(p, &orbiters_ui::paint::squircle_points_corners(pic, radii), |_| look::TILE);
            widgets::icon(p, pic.center(), icons::USER, 48.0, look::muted());
        }
    }
    let mut y = pic.bottom() + 22.0;
    let font = look::font(21.0, weight::BOLD);
    p.text(pos2(PANE.left(), y), Align2::LEFT_CENTER, fit(p, &a.name, &font, PANE.width()), font, look::label());
    y += 28.0;
    if !a.author.is_empty() {
        let font = look::font(15.0, weight::MEDIUM);
        p.text(pos2(PANE.left(), y), Align2::LEFT_CENTER, fit(p, &orbiters_i18n::fill(tr(gallery::BY), &[("author", &a.author)]), &font, PANE.width()), font, look::muted());
    }
    y += 20.0;
    if a.platforms.known() {
        let mut x = PANE.left();
        for platform in Platform::ALL.into_iter().filter(|q| a.platforms.has(*q)) {
            let rank = a.performance.of(platform);
            let words = match rank {
                Some(rank) => format!("{} · {}", crate::pages::public_avatars::platform_name(platform), crate::pages::public_avatars::rank_name(rank)),
                None => crate::pages::public_avatars::platform_name(platform).to_string(),
            };
            let font = look::font(13.5, weight::SEMIBOLD);
            let w = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x + if rank.is_some() { 30.0 } else { 20.0 };
            if x + w > PANE.right() {
                break;
            }
            let chip = r(x, y + 4.0, w, 26.0);
            p.rect_filled(chip, look::radius(13.0), look::TILE);
            let mut tx = chip.left() + 10.0;
            if let Some(rank) = rank {
                p.circle_filled(pos2(chip.left() + 13.0, chip.center().y), 4.5, crate::pages::public_avatars::rank_colour(rank));
                tx += 11.0;
            }
            p.text(pos2(tx, chip.center().y), Align2::LEFT_CENTER, words, font, look::label());
            x += w + 6.0;
        }
    }
    let (equip, _) = pane_buttons(f);
    if let Some((words, warn)) = f.equip.as_ref().and_then(|v| v.line.clone()) {
        let top = if f.equip.as_ref().is_some_and(|v| v.hidden) { equip.top() } else { equip.bottom() + 8.0 };
        let colour = if warn { theme::WARN } else { look::muted() };
        let mut job = egui::text::LayoutJob::simple(words, look::font(14.0, weight::MEDIUM), colour, PANE.width());
        job.wrap.max_rows = 3;
        p.galley(pos2(PANE.left(), top), p.layout_job(job), colour);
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
                list.rect_stroke(pic.expand(1.5), look::radius(15.5), Stroke::new(3.0, look::accent()), egui::StrokeKind::Middle);
            } else if hovered {
                list.rect_stroke(pic.shrink(1.0), look::radius(14.0), Stroke::new(2.0, look::accent()), egui::StrokeKind::Middle);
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
            p.rect_filled(rect, radius, if hovered || f.typing { look::TILE_HOVER } else { look::TILE });
            if f.typing {
                p.rect_stroke(rect, radius, Stroke::new(2.0, look::accent()), egui::StrokeKind::Inside);
            }
            widgets::icon(p, pos2(rect.left() + 26.0, rect.center().y), icons::MAGNIFYING_GLASS, 20.0, look::muted());
            let font = look::font(18.0, weight::MEDIUM);
            let room = rect.width() - 64.0;
            if f.query.is_empty() {
                p.text(pos2(rect.left() + 48.0, rect.center().y), Align2::LEFT_CENTER, tr(gallery::SEARCH_HINT), font, look::muted());
            } else {
                // Its end in view while typing (the caret's side).
                let mut shown = f.query.clone();
                while shown.chars().count() > 1 && p.layout_no_wrap(shown.clone(), font.clone(), look::label()).size().x > room {
                    shown.remove(0);
                }
                let end = p.text(pos2(rect.left() + 48.0, rect.center().y), Align2::LEFT_CENTER, shown, font, look::label()).right();
                if f.typing {
                    p.line_segment([pos2(end + 3.0, rect.top() + 12.0), pos2(end + 3.0, rect.bottom() - 12.0)], Stroke::new(2.0, look::accent()));
                }
            }
        }
        Look::PublicAvatarChip => {
            let radius = look::radius(rect.height() / 2.0);
            let set = match item.action {
                Action::PublicAvatarPlatform => f.filters.platform.is_some(),
                _ => f.filters.at_least.is_some(),
            };
            let fill = if pressed { theme::mix(look::TILE_HOVER, Color32::BLACK, 0.2) } else if hovered { look::TILE_HOVER } else { look::TILE };
            p.rect_filled(rect, radius, fill);
            if set {
                p.rect_stroke(rect, radius, Stroke::new(2.0, look::accent()), egui::StrokeKind::Inside);
            }
            let (icon, words) = match item.action {
                Action::PublicAvatarPlatform => (icons::DESKTOP, platform_words(f.filters.platform)),
                _ => (icons::GAUGE, rank_words(f.filters.at_least)),
            };
            let (words, font) = fitted(p, &words, 16.0, weight::SEMIBOLD, rect.width() - 56.0, 12.5);
            widgets::icon(p, pos2(rect.left() + 22.0, rect.center().y), icon, 18.0, if set { look::accent() } else { look::muted() });
            p.text(pos2(rect.left() + 40.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
        }
        Look::PublicAvatarKey => {
            let radius = look::radius(10.0);
            p.rect_filled(rect, radius, if pressed { look::accent() } else if hovered { look::TILE_HOVER } else { look::TILE });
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
        Look::PublicAvatarButton => {
            let (icon, words, primary, enabled) = match item.action {
                Action::PublicAvatarDone => (icons::MAGNIFYING_GLASS, tr("Search").to_string(), true, true),
                Action::PublicAvatarMore(_) => (icons::PLUS, tr(gallery::MORE).to_string(), false, true),
                Action::PublicAvatarRetry => (icons::ARROW_CLOCKWISE, tr(gallery::RETRY).to_string(), false, true),
                Action::ConnectVrchat => (icons::SIGN_IN, tr("Sign in to VRChat").to_string(), false, true),
                Action::PublicAvatarEquip => match &f.equip {
                    Some(v) => (v.glyph, v.label.to_string(), true, v.enabled),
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
                _ if pressed => theme::mix(look::TILE_HOVER, Color32::BLACK, 0.2),
                _ if hovered => look::TILE_HOVER,
                _ => look::TILE,
            };
            p.rect_filled(rect, radius, fill);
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
        Action::PublicAvatarPlatform => (platform_words(f.filters.platform), tr(mark("Press for the next platform: only avatars made for it show.")).into()),
        Action::PublicAvatarRank => (rank_words(f.filters.at_least), tr(mark("Press for the next rank: only avatars ranked this well or better show.")).into()),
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
    use crate::public_avatars::{sample, Gallery, Section};

    fn facts_of(g: &Gallery, typing: bool) -> Facts {
        let snap = Snapshot::new(Default::default());
        Facts { sheet: Some(Sheet::PublicAvatars), public_avatars: super::facts(g, &snap, typing, KeyboardLayout::Qwerty), ..Facts::default() }
    }

    fn gallery(featured: usize) -> Gallery {
        let names: Vec<String> = (0..featured).map(|n| format!("Avatar {n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut g = Gallery::default();
        g.stand_in(
            "",
            None,
            Section { kind: Kind::Featured, avatars: sample(&names, 0), load: Load::Ready { more: true }, note: None },
            Section { kind: Kind::Favorites, avatars: sample(&["Glass Cat", "Paper Robot"], 100), load: Load::Ready { more: false }, note: None },
            None,
        );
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

    /// Typing: the field, Search, the keyboard's keys (every letter once, Backspace, space); nothing scrolls.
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
    }

    /// Picked: Equip in the pane; signed out, what to do instead (Sign in to VRChat), never Equip enabled.
    #[test]
    fn the_pane_offers_equip_or_says_what_to_do() {
        let mut g = gallery(4);
        let id = sample(&["x"], 0)[0].id.clone();
        g.stand_in(
            "",
            None,
            Section { kind: Kind::Featured, avatars: sample(&["A", "B", "C", "D"], 0), load: Load::Ready { more: false }, note: None },
            Section { kind: Kind::Favorites, avatars: Vec::new(), load: Load::Ready { more: false }, note: None },
            Some((&id, Checked::Unknown)),
        );
        let mut snap = Snapshot::new(Default::default());
        snap.vrchat_login.allowed = true;
        let f = Facts { sheet: Some(Sheet::PublicAvatars), public_avatars: super::facts(&g, &snap, false, KeyboardLayout::Qwerty), ..Facts::default() };
        let laid = items(&f);
        assert!(laid.iter().any(|i| i.action == Action::PublicAvatarEquip && i.rect.left() >= PANE.left()));
        assert!(laid.iter().any(|i| i.action == Action::ConnectVrchat), "signed out: Sign in to VRChat beside what it says");
        assert!(!f.public_avatars.equip.as_ref().unwrap().enabled);
        assert!(f.public_avatars.tiles[0].selected);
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
    }

    #[test]
    fn its_words_are_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            for words in [OPEN_WHY, TILE_LINE, HOW] {
                let said = orbiters_i18n::in_language(language, || tr(words).to_string());
                assert!(said != words, "{language:?}: {words}");
            }
        }
    }
}
