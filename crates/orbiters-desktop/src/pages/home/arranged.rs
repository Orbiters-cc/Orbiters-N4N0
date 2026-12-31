//! Home as somebody arranged it (batch 1314): its panels, the sizes each looks good in, and the page made of them in the order and sizes kept (`orbiters_core::board`).
//! Home nobody arranged is not drawn here (`tiles::home`, as it always was); its board in the map ([`crate::arrange_map`]) is [`pieces`] as they come.

use super::*;
use crate::arrange_map::{self, Arrange, Board, Did, Face, Hand, Key, Words};
use crate::pages::launcher::{self, Side};
use orbiters_core::board::{self, Panel, Piece, Size as Wide};
use orbiters_ui::paint;
use std::collections::HashMap;

/// Between two panels, both ways.
pub(super) const PANEL_GAP: f32 = 16.0;
/// Four columns from this width, two from the other.
const FOUR_FROM: f32 = 600.0;
const TWO_FROM: f32 = 354.0;
/// The narrowest half a section keeps its cards in; under it the section takes the whole row.
const HALF_MIN: f32 = 296.0;
/// The line the two ways in stand on where no heading is beside them.
const WAYS_H: f32 = 32.0;
/// What the Play heading takes of its line, in the longest language.
const PLAY_HEAD_W: f32 = 260.0;

const SECTION: &[(Wide, f32)] = &[(Wide::Half, 220.0), (Wide::Whole, 220.0)];
const PLAY: &[(Wide, f32)] = &[(Wide::Half, 160.0), (Wide::Whole, 120.0)];
const LOW: &[(Wide, f32)] = &[(Wide::Half, 76.0), (Wide::Whole, 76.0)];
const TILE: &[(Wide, f32)] = &[(Wide::Quarter, 60.0), (Wide::Half, 60.0), (Wide::Large, 136.0)];
const ROW: &[(Wide, f32)] = &[(Wide::Quarter, 60.0), (Wide::Half, 60.0), (Wide::Whole, 60.0)];
const FRIENDS: &[(Wide, f32)] = &[(Wide::Half, 72.0), (Wide::Whole, 72.0), (Wide::Left, 0.0), (Wide::Right, 0.0)];

const fn piece(id: &'static str, sizes: &'static [(Wide, f32)], size: Wide) -> Piece {
    Piece { id, sizes, size, stays: false, fills: false }
}

const fn tile(id: &'static str, sizes: &'static [(Wide, f32)], size: Wide, stays: bool) -> Piece {
    Piece { id, sizes, size, stays, fills: true }
}

/// Home's panels, in the order it has by itself.
pub fn pieces() -> Vec<Piece> {
    let mut all = vec![
        piece("wearing", SECTION, Wide::Whole),
        Piece { stays: true, ..piece("where", SECTION, Wide::Whole) },
        Piece { stays: true, ..piece("play", PLAY, Wide::Whole) },
        piece("profile", LOW, Wide::Whole),
        tile("avatars", TILE, Wide::Half, true),
        tile("tools", TILE, Wide::Half, true),
        tile("call", TILE, Wide::Half, false),
        tile("suggest", TILE, Wide::Half, false),
        tile("automation", ROW, Wide::Whole, false),
        tile("space", LOW_ROW, Wide::Whole, false),
        piece("groups", SECTION, Wide::Whole),
        piece("friends", FRIENDS, Wide::Right),
    ];
    if !crate::controller::vrchat_cache::HERE {
        all.retain(|p| p.id != "space");
    }
    if crate::pages::in_headset() {
        // (Play is first there, then Where, then Wearing.)
        all[..3].rotate_left(1);
        all.swap(0, 1);
    }
    all
}
const LOW_ROW: &[(Wide, f32)] = &[(Wide::Half, 60.0), (Wide::Whole, 60.0)];

/// What the map shows of a panel, and where what it has is still found when it is hidden (or why it cannot be).
pub(super) struct Known {
    name: &'static str,
    icon: &'static str,
    color: Color32,
    away: &'static str,
}

pub(super) fn face(id: &str) -> Known {
    let f = |name, icon, color, away| Known { name, icon, color, away };
    match id {
        "wearing" => f(tr_ctx("home", "Wearing"), icons::PERSON_ARMS_SPREAD, theme::accent(), mark("While hidden, avatars are put on from Public Avatars and the menus beside VRChat.")),
        "where" => f(tr_ctx("launch", "Where"), icons::GLOBE_HEMISPHERE_WEST, theme::BLUE, mark("It stays on Home: it is where a chosen world shows before Play.")),
        "play" => f(tr_ctx("launch", "Play"), icons::PLAY, theme::accent(), mark("It stays on Home: VRChat is started here.")),
        "profile" => f(tr("Your VRChat profile"), icons::USER_CIRCLE, theme::VIOLET, mark("While hidden, it opens from the top of the friends list, in Social too.")),
        "avatars" => f(tr(crate::public_avatars::TITLE), icons::PERSON_ARMS_SPREAD, theme::CYAN, mark("It stays on Home: it is the way to this page.")),
        "tools" => f(tr("All tools"), icons::SQUARES_FOUR, theme::accent(), mark("It stays on Home: it is the way to every tool.")),
        "call" => f(tr("Call"), icons::PHONE, theme::OK, mark("While hidden, it is in All tools.")),
        "suggest" => f(tr("Suggest"), icons::CHAT_TEARDROP_TEXT, theme::WARN, mark("While hidden, it is in All tools.")),
        "automation" => f(tr("Automation"), icons::MAGIC_WAND, theme::VIOLET, mark("While hidden, it is in the side menu and in All tools.")),
        "space" => f(tr("Free space"), icons::BROOM, theme::BLUE, mark("While hidden, it is in the bar at the top of the window.")),
        "groups" => f(tr("Your groups"), icons::USERS_THREE, theme::WARN, mark("While hidden, groups open from people's profiles.")),
        _ => f(tr("Friends"), icons::USERS, theme::OK, mark("While hidden, your friends are in Social.")),
    }
}

/// The columns of a page this wide.
pub(super) fn cols_for(width: f32) -> usize {
    if width >= FOUR_FROM { 4 } else if width >= TWO_FROM { 2 } else { 1 }
}

/// The size a panel really has on a page this wide: a section too narrow at a half has the whole row.
pub(super) fn real(id: &str, size: Wide, width: f32) -> Wide {
    let small = matches!(id, "avatars" | "tools" | "call" | "suggest" | "automation");
    if size == Wide::Half && !small && (width - PANEL_GAP) / 2.0 < HALF_MIN { Wide::Whole } else { size }
}

/// Where the friends are: beside the page, among the panels, or hidden.
pub(super) fn friends(snap: &crate::state::Snapshot) -> Option<Wide> {
    if snap.settings.home.panels.is_empty() {
        return Some(Wide::Right);
    }
    board::of(&pieces(), &snap.settings.home.panels).iter().find(|p| p.id == "friends" && !p.hidden).map(|p| p.size)
}

/// The two ways in at a heading's end: how the page looks, and where its panels are.
pub(super) struct Ways {
    arrange: f32,
    look: f32,
    named: bool,
}

impl Ways {
    fn look<'a>() -> Button<'a> {
        Button::new(tr("Customize")).icon(icons::PALETTE).variant(Variant::Ghost).size(Size::Sm).id_salt("home-customize").hint(tr("The colors, the font and the background of Home and every page"))
    }

    fn arrange<'a>() -> Button<'a> {
        Button::new(tr(arrange_map::ARRANGE)).icon(icons::PENCIL_SIMPLE).variant(Variant::Ghost).size(Size::Sm).id_salt("home-arrange").hint(tr(ARRANGE_HINT))
    }

    /// (By its sign alone where Home is narrow: the heading beside them has its own words.)
    pub fn of(ui: &Ui) -> Self {
        let named = ui.available_width() >= 760.0;
        Self { arrange: if named { Self::arrange().desired_width(ui) } else { 32.0 }, look: Self::look().desired_width(ui), named }
    }

    pub fn width(&self) -> f32 {
        self.arrange + 4.0 + self.look
    }

    /// Their right end and middle at `at`; whether "Arrange" was pressed.
    pub fn show(&self, ui: &mut Ui, cx: &mut Cx, at: Pos2) -> bool {
        if Self::look().show_at(ui, Rect::from_min_size(pos2(at.x - self.look, at.y - 16.0), vec2(self.look, 32.0))).clicked() {
            cx.go = Some(crate::pages::Go::Settings("appearance"));
        }
        let r = Rect::from_min_size(pos2(at.x - self.width(), at.y - 16.0), vec2(self.arrange, 32.0));
        if self.named { Self::arrange().show_at(ui, r).clicked() } else { IconButton::new(icons::PENCIL_SIMPLE, arrange_map::ARRANGE).size(32.0, 15.0).id_salt("home-arrange").show_at(ui, r).clicked() }
    }
}

const ARRANGE_HINT: &str = mark("Move Home's panels, change their size, hide or bring back one");

/// What Home's panels are drawn from.
pub(super) struct Parts<'a, 'm> {
    pub menu: &'m Menu,
    pub copied: Option<&'a str>,
    pub network: &'a mut crate::pages::network::State,
    pub launcher: &'a mut launcher::State,
    pub wearing: &'a mut super::wearing::State,
    pub groups: &'a mut crate::pages::groups::State,
    pub said: Said,
    /// How high each panel was as it was drawn last; nothing in it: 0.
    pub heights: &'a mut HashMap<&'static str, f32>,
    pub acts: &'a mut Vec<Act>,
}

/// The page, in the order and sizes kept.
pub(super) fn home(ui: &mut Ui, cx: &mut Cx, panels: &[Panel], h: &mut Parts) {
    let ctx = ui.ctx().clone();
    let pieces = pieces();
    // What comes and goes by itself stays over the panels.
    launcher::options_dialog(ui, cx, h.launcher);
    crate::pages::vrchat_link_card::card(ui, cx, 1);
    if !orbiters_core::osc::VRCHAT_RUNS_HERE && !matches!(cx.snap.lan.link, crate::state::LanLink::Connected | crate::state::LanLink::Off) {
        crate::pages::network::card_saving(ui, cx, 1, h.network);
    }
    if crate::controller::vrchat_cache::HERE {
        crate::pages::db_import_card::cards(ui, cx, 1);
    }

    let w = ui.available_width();
    let cols = cols_for(w);
    let col = (w + PANEL_GAP) / cols as f32;
    let there = |p: &&Panel| !p.hidden && !p.size.at_side();
    // (One with nothing to show just now leaves its room to the one beside it.)
    let (shown, empty): (Vec<&Panel>, Vec<&Panel>) = panels.iter().filter(there).partition(|p| h.heights.get(p.id).is_none_or(|h| *h > 0.5));
    let sizes: Vec<(Wide, f32)> = shown.iter().map(|p| (real(p.id, p.size, w), board::high(&pieces, p))).collect();
    let at = board::columns(&sizes, cols);
    let fills = |id: &str| pieces.iter().any(|p| p.id == id && p.fills);
    let highs: Vec<(f32, bool)> = shown.iter().zip(&at).zip(&sizes).map(|((p, c), (size, nominal))| {
        if fills(p.id) {
            // A tile has the height of its form.
            return (if *size == Wide::Large { tile_height((c.span as f32 * col - PANEL_GAP).min(TILE_MAX)) } else { COMPACT_H }, true);
        }
        (h.heights.get(p.id).copied().unwrap_or(*nominal), false)
    }).collect();
    let (rows, all) = board::rows(&at, &highs, cols, PANEL_GAP);

    // The two ways in: at the end of the heading in the top right corner, or on a line of their own over the panels.
    let ways = Ways::of(ui);
    let headed = |i: usize| match shown[i].id {
        "wearing" | "where" => true,
        // (Its heading leaves the rest of its line free.)
        "play" => at[i].span as f32 * col - PANEL_GAP >= ways.width() + PLAY_HEAD_W && launcher::destinations::play_head_shows(h.launcher),
        _ => false,
    };
    let corner = (0..shown.len()).find(|&i| rows[i].top <= 0.0 && at[i].first + at[i].span == cols && headed(i));
    let mut ends = None;
    if corner.is_none() {
        let (line, _) = ui.allocate_exact_size(vec2(w, WAYS_H), Sense::hover());
        ends = Some(pos2(line.right(), line.center().y));
        ui.add_space(-12.0);
    }
    let (area, _) = ui.allocate_exact_size(vec2(w, all), Sense::hover());
    let mut changed = false;
    for (i, panel) in shown.iter().enumerate() {
        // (A tile fills what is left under it, but not a whole column: twice its height at most.)
        let high = if fills(panel.id) { rows[i].high.min(highs[i].0 * 2.0) } else { rows[i].high };
        let rect = Rect::from_min_size(area.min + vec2(at[i].first as f32 * col, rows[i].top), vec2(at[i].span as f32 * col - PANEL_GAP, high));
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("home-panel", panel.id)));
        child.spacing_mut().item_spacing = vec2(0.0, 20.0);
        let kept = if corner == Some(i) { ways.width() + 8.0 } else { 0.0 };
        let end = panel_ui(&mut child, cx, h, panel.id, 1 + i, rect, kept);
        if corner == Some(i) {
            ends = Some(end.unwrap_or(rect.right_top() + vec2(0.0, WAYS_H / 2.0)));
        }
        if !fills(panel.id) {
            changed |= measured(h.heights, panel.id, child.min_rect().height());
        }
    }
    // Nothing in them the last time: asked again, unseen. And the avatars worn are followed though their panel is hidden: the one that stands here is of them.
    let unseen = |p: &&Panel| p.id == "wearing" && p.hidden;
    for (panel, away) in empty.into_iter().map(|p| (p, false)).chain(panels.iter().filter(unseen).map(|p| (p, true))) {
        let rect = Rect::from_min_size(area.min, vec2((w / 2.0).max(HALF_MIN).min(w), 1.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("home-panel-empty", panel.id)));
        child.set_invisible();
        panel_ui(&mut child, cx, h, panel.id, 0, rect, 0.0);
        if !away {
            changed |= measured(h.heights, panel.id, child.min_rect().height());
        }
    }
    if let Some(at) = ends {
        if ways.show(ui, cx, at) {
            h.acts.push(Act::Arrange);
        }
    }
    if changed {
        ctx.request_repaint();
    }
}

fn measured(heights: &mut HashMap<&'static str, f32>, id: &'static str, high: f32) -> bool {
    let was = heights.insert(id, high);
    was.is_none_or(|w| (w - high).abs() > 0.5)
}

/// One panel in its place; where its heading ends, when it has one that left room there.
fn panel_ui(ui: &mut Ui, cx: &mut Cx, h: &mut Parts, id: &'static str, index: usize, rect: Rect, kept: f32) -> Option<Pos2> {
    let low = rect.height() < 110.0;
    match id {
        "wearing" => return super::wearing::section(ui, cx, h.wearing, index, h.said, kept),
        "where" => return launcher::destinations::row_alone(ui, cx, h.launcher, index, kept),
        "play" => {
            let end = launcher::destinations::play_head(ui, cx, h.launcher, index);
            launcher::hero(ui, cx, h.launcher, index);
            return end;
        }
        "profile" => launcher::mine_card(ui, cx, h.launcher, index),
        "groups" => crate::pages::groups::home_section(ui, cx, h.groups),
        "friends" => launcher::strip(ui, cx, h.launcher),
        "space" => crate::pages::vrchat_cache_card::card_in(ui, cx, index, rect),
        "automation" => crate::pages::automation::card::tile_in(ui, cx, index, rect),
        "avatars" | "tools" => {
            let avatars = id == "avatars";
            let face = face(id);
            let says = if avatars { mark("Avatars anyone can wear") } else { mark("Every tool of N4N0's menu") };
            // N4N0 listens: said on the way to its tools, which no Home is without.
            let listens = !avatars && h.menu.listening;
            let says = if listens { layout::text(h.menu, Content::Status) } else { tr(says).to_string() };
            let entry = crate::pages::automation::card::Entry { icon: face.icon, color: face.color, name: face.name, says, on: listens, dot: listens };
            if crate::pages::automation::card::entry(ui, cx, Id::unique(("home-way", id)), index, rect, low, &entry) {
                h.acts.push(if avatars { Act::Avatars } else { Act::Tools(true) });
            }
        }
        _ => {
            let target = if id == "call" { Target::Call } else { Target::Suggest };
            if let Some((i, tile)) = home_tiles().enumerate().find(|t| t.1.0 == target) {
                if low {
                    feature_compact(ui, cx, i, tile, rect, h.menu, h.copied, h.acts);
                } else {
                    feature(ui, cx, i, tile, rect, h.menu, h.copied, h.acts);
                }
            }
        }
    }
    None
}

/// The map of Home while it is open.
#[derive(Default)]
pub struct Arranging {
    map: Arrange<Vec<Panel>>,
    /// The board as it is now; kept in the settings at each change, and shown from here meanwhile.
    panels: Vec<Panel>,
    /// How far the avatar moved the page aside as it was opened.
    aside: f32,
}

impl Arranging {
    pub fn new(snap: &crate::state::Snapshot, aside: f32) -> Self {
        Self { map: Arrange::default(), panels: board::of(&pieces(), &snap.settings.home.panels), aside }
    }

    /// The screenshot review: this one chosen, carried there.
    pub fn stage(&mut self, id: &'static str, carried_at: Option<Pos2>) {
        self.map.stage((id, String::new()), carried_at);
    }

    /// The map in Home's place; whether it is done.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, wearing: &mut super::wearing::State, groups: &mut crate::pages::groups::State) -> bool {
        let full = ui.max_rect();
        let page = Rect::from_min_max(pos2(full.left(), full.top() + cx.top + 8.0), full.max);
        let pieces = pieces();
        let mut pictures: HashMap<&'static str, Vec<egui::TextureHandle>> = HashMap::new();
        pictures.insert("wearing", wearing.few_pictures(cx.snap, cx.ctl, ui.ctx(), 4));
        pictures.insert("where", launcher::destinations::few_pictures(launcher, 4));
        pictures.insert("friends", launcher.few_faces(4));
        pictures.insert("groups", groups.few_icons(ui.ctx(), cx.ctl, 4));
        let aside = self.aside;
        let width = |side: bool| {
            let whole = full.width() - aside;
            if side { whole - launcher::side(full.width()).width() - launcher::GAP - 52.0 } else { whole - 64.0 }
        };
        let board = Panels { pieces: &pieces, width: &width, pictures: &pictures };
        match self.map.show(ui, page, Some(tr(TITLE)), &self.panels, &board) {
            Some(Did::Done) => return true,
            Some(Did::Look) => cx.go = Some(crate::pages::Go::Settings("appearance")),
            Some(Did::Changed(panels)) => {
                self.panels = panels;
                cx.ctl.patch_settings(serde_json::json!({ "home": { "panels": board::keep(&pieces, &self.panels) } }));
            }
            None => {}
        }
        false
    }
}

/// Between two of the map's blocks.
const MAP_GAP: f32 = 8.0;
/// The map's side columns, and how near its edge a panel that can stand there goes there.
const SIDE: f32 = 0.24;
const EDGE: f32 = 0.09;
/// A hidden panel, beside the map.
const OFFER_H: f32 = 52.0;

/// Home as [`Board`] has it: its panels as blocks, each with a few of the pictures it holds.
struct Panels<'a> {
    pieces: &'a [Piece],
    /// How wide Home's own page is (with a column beside it).
    width: &'a dyn Fn(bool) -> f32,
    pictures: &'a HashMap<&'static str, Vec<egui::TextureHandle>>,
}

fn size_name(size: Wide) -> &'static str {
    match size {
        Wide::Quarter => mark("Small"),
        Wide::Half => mark("Half a row"),
        Wide::Whole => mark("Whole row"),
        Wide::Large => mark("Large"),
        Wide::Left => mark("On the left"),
        Wide::Right => mark("On the right"),
    }
}

fn rect_of(id: &str, laid: &[(Key, Rect)]) -> Option<Rect> {
    laid.iter().find(|l| l.0.0 == id).map(|l| l.1)
}

impl Panels<'_> {
    fn piece(&self, id: &str) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.id == id)
    }

    /// Among the others, as the so manyth.
    fn among(&self, page: &[Panel], id: &'static str, to: usize) -> Vec<Panel> {
        let mut out = page.to_vec();
        if let (Some(panel), Some(piece)) = (out.iter_mut().find(|p| p.id == id), self.piece(id)) {
            panel.hidden = false;
            if panel.size.at_side() {
                panel.size = piece.sizes.iter().map(|s| s.0).find(|s| !s.at_side()).unwrap_or(panel.size);
            }
            board::put(&mut out, id, to);
        }
        out
    }

    fn changed(&self, page: &[Panel], id: &str, change: impl Fn(&mut Panel)) -> Vec<Panel> {
        let mut out = page.to_vec();
        out.iter_mut().filter(|p| p.id == id).for_each(change);
        out
    }
}

impl Board for Panels<'_> {
    type Page = Vec<Panel>;

    fn usual(&self) -> Vec<Panel> {
        board::as_it_comes(self.pieces)
    }

    /// All of Home in sight: its panels in their columns under each other, the high ones a little higher.
    fn lay(&self, page: &Vec<Panel>, map: Rect) -> Vec<(Key, Rect)> {
        let shown: Vec<&Panel> = page.iter().filter(|p| !p.hidden).collect();
        let key = |p: &Panel| (p.id, String::new());
        let mut grid = map;
        let mut blocks = Vec::with_capacity(shown.len());
        let mut side = false;
        for p in shown.iter().filter(|p| p.size.at_side()) {
            side = true;
            let w = map.width() * SIDE;
            let at = if p.size == Wide::Left {
                grid.min.x += w + MAP_GAP;
                Rect::from_min_size(map.min, vec2(w, map.height()))
            } else {
                grid.max.x -= w + MAP_GAP;
                Rect::from_min_size(pos2(map.right() - w, map.top()), vec2(w, map.height()))
            };
            blocks.push((key(p), at));
        }
        let width = (self.width)(side);
        let cols = cols_for(width).max(1);
        let among: Vec<&&Panel> = shown.iter().filter(|p| !p.size.at_side()).collect();
        let sizes: Vec<(Wide, f32)> = among.iter().map(|p| (real(p.id, p.size, width), board::high(self.pieces, p))).collect();
        let at = board::columns(&sizes, cols);
        // (Nearer to each other than the panels are, and never lower than a laser needs.)
        let highs: Vec<(f32, bool)> = sizes.iter().map(|s| (46.0 + s.1.min(240.0) * 0.22, true)).collect();
        let (rows, all) = board::rows(&at, &highs, cols, MAP_GAP);
        let k = (grid.height() / all.max(1.0)).min(1.0);
        let w = (grid.width() + MAP_GAP) / cols as f32;
        for ((p, c), r) in among.iter().zip(&at).zip(&rows) {
            // (Squeezed where all of them are higher than the map, the gaps too: still none on another.)
            let gap = MAP_GAP * (1.0 - k) * 0.5;
            blocks.push((key(p), Rect::from_min_size(grid.min + vec2(c.first as f32 * w, r.top * k), vec2(c.span as f32 * w - MAP_GAP, r.high * k - gap))));
        }
        blocks
    }

    /// The place of all it could have that is under the pointer or nearest to it; at an edge, the side it can stand at.
    fn put(&self, page: &Vec<Panel>, now: Option<&Vec<Panel>>, key: &Key, map: Rect, hand: Hand) -> (Option<(Vec<Panel>, f32)>, f32) {
        let (id, p) = (key.0, hand.at);
        let here = now.and_then(|now| rect_of(id, &self.lay(now, map))).map_or(f32::MAX, |r| r.distance_to_pos(p));
        let has = |side: Wide| self.piece(id).is_some_and(|q| q.sizes.iter().any(|s| s.0 == side));
        for (side, near) in [(Wide::Left, p.x < map.left() + map.width() * EDGE), (Wide::Right, p.x > map.right() - map.width() * EDGE)] {
            if near && has(side) {
                return (Some((self.changed(page, id, |p| (p.size, p.hidden) = (side, false)), 0.0)), f32::MAX);
            }
        }
        let others = page.iter().filter(|q| q.id != id && !q.hidden && !q.size.at_side()).count();
        let mut best: Option<(Vec<Panel>, f32, f32)> = None;
        for n in 0..=others {
            let there = self.among(page, id, n);
            let Some(r) = rect_of(id, &self.lay(&there, map)) else { continue };
            let (d, middle) = (r.distance_to_pos(p), (r.center() - p).length());
            if best.as_ref().is_none_or(|b| d < b.1 - 0.01 || (d - b.1).abs() <= 0.01 && middle < b.2) {
                best = Some((there, d, middle));
            }
        }
        (best.map(|b| (b.0, b.1)), here)
    }

    fn step(&self, page: &Vec<Panel>, key: &Key, on: bool) -> Option<Vec<Panel>> {
        let among: Vec<&str> = page.iter().filter(|q| !q.hidden && !q.size.at_side()).map(|q| q.id).collect();
        let i = among.iter().position(|q| *q == key.0)?;
        let to = if on { i + 1 } else { i.checked_sub(1)? };
        (to < among.len()).then(|| self.among(page, key.0, to))
    }

    fn with(&self, page: &Vec<Panel>, key: &Key) -> Vec<Panel> {
        // (Where it was.)
        self.changed(page, key.0, |p| p.hidden = false)
    }

    fn without(&self, page: &Vec<Panel>, key: &Key) -> Option<Vec<Panel>> {
        self.piece(key.0).filter(|p| !p.stays)?;
        Some(self.changed(page, key.0, |p| p.hidden = true))
    }

    fn sizes(&self, key: &Key) -> Vec<&'static str> {
        self.piece(key.0).map(|p| p.sizes.iter().map(|s| size_name(s.0)).collect()).unwrap_or_default()
    }

    fn size(&self, page: &Vec<Panel>, key: &Key) -> usize {
        let size = page.iter().find(|p| p.id == key.0).map(|p| p.size);
        self.piece(key.0).and_then(|p| p.sizes.iter().position(|s| Some(s.0) == size)).unwrap_or(0)
    }

    fn sized(&self, page: &Vec<Panel>, key: &Key, size: usize) -> Vec<Panel> {
        let Some((to, _)) = self.piece(key.0).and_then(|p| p.sizes.get(size)) else { return page.clone() };
        // (One at a side: another there comes among the others.)
        self.changed(page, key.0, |p| p.size = *to)
    }

    fn note(&self, page: &Vec<Panel>, key: &Key) -> Option<&'static str> {
        page.iter().find(|p| p.id == key.0 && p.size == Wide::Half)?;
        let laid = self.lay(page, Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0)));
        let side = |k: &Key| page.iter().any(|p| p.id == k.0 && p.size.at_side());
        let row = laid.iter().filter(|l| !side(&l.0)).map(|l| l.1.right()).fold(0.0, f32::max) - laid.iter().filter(|l| !side(&l.0)).map(|l| l.1.left()).fold(f32::MAX, f32::min);
        let width = (self.width)(page.iter().any(|p| !p.hidden && p.size.at_side()));
        let alone = arrange_map::of(key, &laid).is_some_and(|r| r.width() > row * 0.75);
        alone.then_some(if real(key.0, Wide::Half, width) == Wide::Half { mark("It fills the row until another half stands beside it") } else { mark("It takes half a row where the page is wider") })
    }
    fn size_picture(&self, p: &Painter, at: Rect, key: &Key, size: usize, mine: Color32, other: Color32) {
        let Some((size, _)) = self.piece(key.0).and_then(|p| p.sizes.get(size)) else { return };
        let part = |x: (f32, f32), y: (f32, f32), c: Color32| {
            let r = Rect::from_min_max(at.min + vec2(x.0, y.0) * at.size(), at.min + vec2(x.1, y.1) * at.size());
            p.rect_filled(r.shrink(1.25), 3.0, c);
        };
        const ALL: (f32, f32) = (0.0, 1.0);
        const TOP: (f32, f32) = (0.0, 0.5);
        const FOOT: (f32, f32) = (0.5, 1.0);
        match size {
            Wide::Quarter | Wide::Half | Wide::Whole => {
                let to = match size { Wide::Quarter => 0.25, Wide::Half => 0.5, _ => 1.0 };
                part((0.0, to), TOP, mine);
                if to < 1.0 {
                    part((to, 1.0), TOP, other);
                }
                part(ALL, FOOT, other);
            }
            Wide::Large => {
                part((0.0, 0.5), ALL, mine);
                part((0.5, 1.0), TOP, other);
                part((0.5, 1.0), FOOT, other);
            }
            Wide::Left | Wide::Right => {
                let (side, rest) = if *size == Wide::Left { ((0.0, 0.3), (0.3, 1.0)) } else { ((0.7, 1.0), (0.0, 0.7)) };
                part(side, ALL, mine);
                part(rest, TOP, other);
                part(rest, FOOT, other);
            }
        }
    }

    fn face(&self, key: &Key) -> Face {
        let Known { name, icon, color, away } = face(key.0);
        Face { name: name.to_string(), icon, color, away }
    }

    fn draw(&self, ui: &mut Ui, _: &Vec<Panel>, key: &Key, at: Rect, alpha: f32) {
        block(ui, at, &face(key.0), self.pictures.get(key.0).map_or(&[], Vec::as_slice), alpha);
    }

    fn carried(&self, _: &Vec<Panel>, _: &Key) -> Vec2 {
        vec2(190.0, 58.0)
    }

    fn words(&self) -> Words {
        Words {
            add: mark("Not on Home"),
            how: mark("Press one to bring it back, or drop a panel here to hide it."),
            drop: mark("Drop it here to hide it"),
            all_there: mark("Every panel is on Home. Drop one here to hide it."),
        }
    }

    fn offers(&self, page: &Vec<Panel>, _: usize, _: &str) -> Vec<(Key, String)> {
        page.iter().filter(|p| p.hidden).map(|p| ((p.id, String::new()), face(p.id).name.to_string())).collect()
    }

    fn offer_size(&self, _: &Key, wide: f32) -> Vec2 {
        vec2(wide, OFFER_H)
    }

    fn draw_offer(&self, ui: &mut Ui, key: &Key, name: &str, at: Rect, lit: f32) {
        let face = face(key.0);
        let p = ui.painter();
        paint::fill_squircle(p, at, theme::squircle(14.0), theme::mix(theme::ink_900(), face.color, 0.16 + 0.10 * lit));
        widgets::icon(p, pos2(at.left() + 26.0, at.center().y), face.icon, 20.0, theme::mix(face.color, Color32::WHITE, 0.25));
        widgets::text_truncated(p, pos2(at.left() + 48.0, at.center().y), Align2::LEFT_CENTER, &Txt::new(name, 15.0).weight(weight::SEMIBOLD), at.width() - 48.0 - 40.0);
        widgets::icon(p, pos2(at.right() - 24.0, at.center().y), icons::PLUS, 16.0, theme::mix(theme::fg_2(), theme::fg(), lit));
    }
}

/// A panel as a block: its colour, its sign and name, and a few of the pictures it holds where they fit.
fn block(ui: &Ui, r: Rect, face: &Known, pictures: &[egui::TextureHandle], alpha: f32) {
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    paint::fill_squircle(&p, r, theme::squircle(14.0), theme::mix(theme::ink_900(), face.color, 0.20));
    let name = Txt::new(face.name, if r.width() < 150.0 { 13.0 } else { 15.5 }).weight(weight::SEMIBOLD);
    let name_w = widgets::text_size(ui, &name).x;
    let icon = theme::mix(face.color, Color32::WHITE, 0.25);
    if r.width() < 190.0 && r.height() >= 48.0 && name_w + 40.0 > r.width() - 16.0 || r.height() > r.width() * 1.4 {
        widgets::icon(&p, r.center() - vec2(0.0, 11.0), face.icon, 19.0, icon);
        widgets::text_truncated(&p, r.center() + vec2(0.0, 11.0), Align2::CENTER_CENTER, &name, r.width() - 14.0);
        return;
    }
    let side = (r.height() - 18.0).clamp(24.0, 52.0);
    let fit = (((r.width() - 16.0 - 28.0 - name_w - 24.0) / (side + 6.0)).floor().max(0.0) as usize).min(pictures.len()).min(4);
    // (All of them begin at the left, those with pictures at their end and those without: one line down the page.)
    let x = r.left() + 16.0;
    widgets::icon(&p, pos2(x + 10.0, r.center().y), face.icon, 20.0, icon);
    widgets::text_truncated(&p, pos2(x + 28.0, r.center().y), Align2::LEFT_CENTER, &name, r.right() - 8.0 - x - 28.0);
    for (i, t) in pictures.iter().take(fit).enumerate() {
        let at = Rect::from_center_size(pos2(r.right() - 10.0 - side / 2.0 - (fit - 1 - i) as f32 * (side + 6.0), r.center().y), Vec2::splat(side));
        // (The middle square of each.)
        let size = t.size_vec2();
        let least = size.min_elem().max(1.0);
        let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(least / size.x.max(1.0), least / size.y.max(1.0)));
        paint::squircle_texture(&p, at, [theme::squircle(9.0); 4], t.id(), uv, Color32::WHITE);
    }
}

const TITLE: &str = mark("Arrange Home");

/// The column beside Home, and the page beside it.
pub(super) fn beside(full: Rect, top: f32, side: Side, left: bool) -> (Rect, Rect) {
    let gap = launcher::GAP;
    let (y0, y1) = (full.top() + top + 8.0, full.bottom() - gap);
    if left {
        let column = Rect::from_min_max(pos2(full.left() + gap, y0), pos2(full.left() + gap + side.width(), y1));
        (Rect::from_min_max(pos2(column.right(), full.top()), full.max), column)
    } else {
        let column = Rect::from_min_max(pos2(full.right() - gap - side.width(), y0), pos2(full.right() - gap, y1));
        (Rect::from_min_max(full.min, pos2(column.left(), full.bottom())), column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: Rect = Rect::from_min_max(pos2(20.0, 60.0), pos2(640.0, 400.0));

    fn with<R>(width: f32, f: impl FnOnce(&Panels) -> R) -> R {
        f(&Panels { pieces: &pieces(), width: &|side| if side { width - 330.0 } else { width }, pictures: &HashMap::new() })
    }

    /// Whatever is moved where, on a wide Home and a narrow one: all of it is on the map, nothing lies on another, and what is carried is under the hand or nearest to it.
    #[test]
    fn every_panel_goes_everywhere_and_all_of_home_stays_on_the_map() {
        for width in [1200.0, 560.0, 330.0] {
            with(width, |b| {
                let mut page = b.usual();
                for (n, piece) in b.pieces.iter().enumerate() {
                    let key = (piece.id, String::new());
                    let at = pos2(MAP.left() + 90.0 + (n * 157 % 440) as f32, MAP.top() + (n * 83 % 330) as f32);
                    let (new, _) = b.put(&page, None, &key, MAP, Hand { at, middle: at });
                    page = new.expect("a place").0;
                    let laid = b.lay(&page, MAP);
                    assert_eq!(laid.len(), b.pieces.len());
                    for (i, (key, r)) in laid.iter().enumerate() {
                        assert!(MAP.expand(0.5).contains_rect(*r) && r.height() > 10.0, "{key:?} {r:?}");
                        assert!(laid[..i].iter().all(|o| { let over = o.1.intersect(*r); over.width() < 0.5 || over.height() < 0.5 }), "{key:?} lies on another");
                    }
                }
            });
        }
    }

    #[test]
    fn the_friends_go_to_a_side_and_what_stays_has_no_way_off() {
        with(1200.0, |b| {
            let page = b.usual();
            let friends = ("friends", String::new());
            let edge = pos2(MAP.left() + 8.0, 200.0);
            let (new, _) = b.put(&page, Some(&page), &friends, MAP, Hand { at: edge, middle: edge });
            assert_eq!(new.unwrap().0.iter().find(|p| p.id == "friends").unwrap().size, Wide::Left);
            for piece in b.pieces {
                let key = (piece.id, String::new());
                assert_eq!(b.without(&page, &key).is_none(), piece.stays, "{}", piece.id);
                let Some(away) = b.without(&page, &key) else { continue };
                assert_eq!(b.offers(&away, 0, "").len(), 1);
                assert_eq!(b.with(&away, &key), page, "back where it was");
            }
        });
    }
}
