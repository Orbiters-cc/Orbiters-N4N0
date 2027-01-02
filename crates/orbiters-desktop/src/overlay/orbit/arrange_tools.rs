//! All tools being arranged (batch 1314): the frame Home has ([`crate::arrange_map`]) round the page itself, its real widgets a little smaller so that all of them are in
//! sight, and beside it everything that can be added, as it will look. It is a page of the sheet painted as Home's is ([`super::launcher`]), so its pictures are textures
//! of that page's own interface ([`Shelf`]).

use super::panels::all_tools::{self, WidgetFacts, CELL, COLS, GAP, KINDS};
use super::panels::{look, Facts};
use super::Panels;
use crate::arrange_map::{of, Arrange, Board, Did, Face, Hand, Key, Words};
use crate::backend::Ctl;
use crate::state::Snapshot;
use crate::worlds::Pictures;
use egui::emath::TSTransform;
use egui::{pos2, vec2, Align2, Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureId, TextureOptions, Ui, Vec2};
use orbiters_core::widget_grid::{self as grid, Cells, Kind, Widget};
use orbiters_i18n::mark;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;
use orbiters_ui::{icons, paint};
use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const TITLE: &str = mark("Arrange All tools");
pub(super) const WHY: &str = mark("Put its panels where you want them, larger or smaller.");

/// The rows the page has without scrolling: a shorter page is not drawn larger for it.
const ROWS: f32 = 6.0;
/// Beside the page they are this large.
const SHOWN: f32 = 0.6;
/// The most what is carried covers.
const CARD: Vec2 = vec2(200.0, 110.0);

const ALL: usize = 0;
const TOOLS: usize = 1;
const PEOPLE: usize = 2;
const WORLDS: usize = 3;
const GROUPS: [&str; 4] = [mark("All"), mark("Tools"), mark("People"), mark("Worlds")];

fn group_of(kind: &str) -> usize {
    match kind {
        "friends" | "here" | "friend" | "social" => PEOPLE,
        "worlds" | "instances" | "world" => WORLDS,
        _ => TOOLS,
    }
}

fn size_name(size: Cells) -> &'static str {
    match size {
        (1, 1) => mark("Small"),
        grid::SLIM => mark("Slim"),
        (_, 1) => mark("Row"),
        (2, _) => mark("Square"),
        (3, 2) => mark("Medium"),
        _ => mark("Large"),
    }
}

fn kind(id: &str) -> &'static Kind {
    all_tools::kind_of(id).or_else(|| all_tools::kind_of("settings")).expect("the way to the settings is a kind")
}

struct Usual {
    page: Vec<Widget>,
    places: Vec<Rect>,
    /// The same in the sizes nearest to how it looks here, which is what a first change is made to.
    base: Vec<Widget>,
}

/// The page as [`Board`] has it. `w`: what its widgets show, of everything there is to add.
struct Tools<'a> {
    facts: &'a Facts,
    w: &'a WidgetFacts,
    /// Kinds that cannot be shown here just now.
    absent: &'a [&'static str],
    /// How large the page is drawn, on its way as its rows change.
    zoom: Cell<f32>,
    /// The page as it comes here, and where each of it is while nobody arranged it: until something is changed it stands on the map as it does without arranging.
    usual: OnceCell<Usual>,
}

fn key(w: &Widget) -> Key {
    (w.kind, w.of.clone())
}

fn find<'p>(page: &'p [Widget], key: &Key) -> Option<&'p Widget> {
    page.iter().find(|w| w.kind == key.0 && w.of == key.1)
}

/// How far, in points of the map, a widget of that place is from there.
fn far(p: &grid::Place, at: (f32, f32), k: f32) -> f32 {
    let [x, y, w, h] = p.cells();
    (x + w / 2.0 - at.0).hypot(y + h / 2.0 - at.1) * k * (CELL.x + CELL.y) / 2.0
}

fn pack(page: &[Widget]) -> Vec<grid::Place> {
    grid::pack(&page.iter().map(|w| w.size).collect::<Vec<Cells>>(), COLS)
}

impl<'a> Tools<'a> {
    fn new(facts: &'a Facts, w: &'a WidgetFacts, absent: &'a [&'static str]) -> Self {
        Self { facts, w, absent, zoom: Cell::new(1.0), usual: OnceCell::new() }
    }

    /// Where each of a page is, from its corner.
    fn places(&self, page: &[Widget]) -> Vec<Rect> {
        self.untouched(page).map_or_else(|| all_tools::places(page), |u| u.places.clone())
    }

    /// What is known of the page as it comes, when this is that one.
    fn untouched(&self, page: &[Widget]) -> Option<&Usual> {
        let usual = self.usual.get_or_init(|| {
            let page: Vec<Widget> = all_tools::usual().into_iter().filter(|w| self.there(w.kind)).collect();
            let at = all_tools::usual_places(self.facts);
            let places: Option<Vec<Rect>> = page.iter().map(|w| at.iter().find(|a| a.0 == w.kind).map(|a| a.1)).collect();
            let places = places.unwrap_or_else(|| all_tools::places(&page));
            // (On a screen its few tools stand in two rows, an icon over each name; a headset's many in three low ones.)
            let squares = page.iter().zip(&places).all(|(w, r)| w.size != grid::SLIM || r.height() >= 70.0);
            let base = page.iter().cloned().map(|w| if squares && w.size == grid::SLIM { Widget { size: (1, 1), ..w } } else { w }).collect();
            Usual { page, places, base }
        });
        (usual.page == page).then_some(usual)
    }

    /// The page a change is made to.
    fn base(&self, page: &[Widget]) -> Vec<Widget> {
        self.untouched(page).map_or_else(|| page.to_vec(), |u| u.base.clone())
    }

    /// Where the page begins on the map, and how large it is there.
    fn frame(&self, page: &[Widget], map: Rect) -> (Pos2, f32) {
        let high = self.places(page).iter().map(|r| r.bottom()).fold(ROWS * (CELL.y + GAP) - GAP, f32::max);
        let wide = COLS as f32 * (CELL.x + GAP) - GAP;
        let k = (map.width() / wide).min(map.height() / high).min(1.0);
        (pos2(map.center().x - wide * k / 2.0, map.top()), k)
    }

    fn widget(&self, page: &[Widget], key: &Key) -> Widget {
        find(&self.base(page), key).cloned().unwrap_or_else(|| Widget::new(kind(key.0), &key.1).named(&self.name(key)))
    }

    /// Whose or which it is, where there can be several.
    fn name(&self, key: &Key) -> String {
        match key.0 {
            "friend" => self.w.people.iter().find(|p| p.id == key.1).map(|p| p.name.clone()),
            "world" => self.w.worlds.iter().find(|w| w.id == key.1).map(|w| w.name.clone()),
            "automation" => self.w.flows.iter().find(|f| f.id.to_string() == key.1).map(|f| f.name.clone()),
            _ => None,
        }
        .unwrap_or_default()
    }

    /// One drawn `k` times as large as it is on the page: as it is there, then all of it made smaller, words and pictures alike.
    fn drawn(&self, ui: &Ui, widget: &Widget, at: Rect, k: f32, alpha: f32) {
        let k = k.max(0.05);
        let whole = Rect::from_min_size(Pos2::ZERO, at.size() / k);
        let mut p = ui.painter().with_clip_rect(whole.expand(12.0));
        p.multiply_opacity(alpha);
        let layer = p.layer_id();
        let from = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
        all_tools::paint(&p, widget, whole, self.facts);
        ui.ctx().graphics_mut(|g| {
            let list = g.entry(layer);
            let to = list.next_idx();
            list.transform_range(from, to, TSTransform::new(at.min.to_vec2(), k));
        });
    }

    fn there(&self, kind: &str) -> bool {
        !self.absent.contains(&kind)
    }
}

impl Board for Tools<'_> {
    type Page = Vec<Widget>;

    fn usual(&self) -> Vec<Widget> {
        all_tools::usual().into_iter().filter(|w| self.there(w.kind)).collect()
    }

    fn lay(&self, page: &Vec<Widget>, map: Rect) -> Vec<(Key, Rect)> {
        let (from, k) = self.frame(page, map);
        page.iter().zip(self.places(page)).map(|(w, r)| (key(w), Rect::from_min_size(from + r.min.to_vec2() * k, r.size() * k))).collect()
    }

    fn put(&self, page: &Vec<Widget>, now: Option<&Vec<Widget>>, key: &Key, map: Rect, hand: Hand) -> (Option<(Vec<Widget>, f32)>, f32) {
        // (By the page as it was before it was taken up, so that the page making room does not move the place under the hand.)
        let (from, k) = self.frame(page, map);
        let widget = self.widget(page, key);
        // (Over the very place it has, whatever the grid would make of that place.)
        let untouched = self.untouched(page).is_some();
        if untouched && of(key, &self.lay(page, map)).is_some_and(|r| r.contains(hand.middle)) {
            return (Some((page.clone(), 0.0)), if now == Some(page) { 0.0 } else { f32::MAX });
        }
        let at = (hand.middle - from) / k;
        let at = ((at.x + GAP / 2.0) / (CELL.x + GAP), (at.y + GAP / 2.0) / (CELL.y + GAP));
        let base = self.base(page);
        let (to, _) = grid::nearest(&base, &widget, COLS, at);
        let new = grid::moved(&base, &widget, to);
        let place = |page: &[Widget]| page.iter().position(|w| w.same(&widget)).map(|i| far(&pack(page)[i], at, k));
        let away = place(&new).unwrap_or(f32::MAX);
        // (Its own place still: nothing is changed by that.)
        let new = if untouched && new == base { page.clone() } else { new };
        (Some((new, away)), now.and_then(|now| place(now)).unwrap_or(f32::MAX))
    }

    fn step(&self, page: &Vec<Widget>, key: &Key, on: bool) -> Option<Vec<Widget>> {
        let page = self.base(page);
        let widget = find(&page, key)?;
        let i = page.iter().position(|w| w.same(widget))?;
        let was = pack(&page)[i];
        let tos: Vec<usize> = if on { (i + 1..page.len()).collect() } else { (0..i).rev().collect() };
        // (The next place in the order may be the very same on the page: on to one that is not.)
        tos.into_iter().map(|to| (to, grid::moved(&page, widget, to))).find(|(to, new)| pack(new).get(*to) != Some(&was)).map(|n| n.1)
    }

    fn with(&self, page: &Vec<Widget>, key: &Key) -> Vec<Widget> {
        grid::moved(&self.base(page), &self.widget(page, key), page.len())
    }

    fn without(&self, page: &Vec<Widget>, key: &Key) -> Option<Vec<Widget>> {
        (!all_tools::stays(key.0)).then(|| self.base(page).into_iter().filter(|w| !(w.kind == key.0 && w.of == key.1)).collect())
    }

    fn sizes(&self, key: &Key) -> Vec<&'static str> {
        kind(key.0).sizes.iter().map(|s| size_name(*s)).collect()
    }

    fn size(&self, page: &Vec<Widget>, key: &Key) -> usize {
        let size = self.widget(page, key).size;
        kind(key.0).sizes.iter().position(|s| *s == size).unwrap_or(0)
    }

    fn sized(&self, page: &Vec<Widget>, key: &Key, size: usize) -> Vec<Widget> {
        let to = kind(key.0).sizes.get(size).copied();
        self.base(page).into_iter().map(|w| if w.kind == key.0 && w.of == key.1 { Widget { size: to.unwrap_or(w.size), ..w } } else { w }).collect()
    }

    fn size_picture(&self, p: &Painter, at: Rect, key: &Key, size: usize, mine: Color32, other: Color32) {
        let Some(&(w, h)) = kind(key.0).sizes.get(size) else { return };
        // Five cells by three, whichever size: what is larger looks larger.
        let (cols, rows, gap) = (5usize, 3usize, 2.5);
        let one = vec2((at.width() - gap * (cols as f32 - 1.0)) / cols as f32, (at.height() - gap * (rows as f32 - 1.0)) / rows as f32);
        let cell = |x: usize, y: usize, w: usize, h: usize| Rect::from_min_size(at.min + vec2(x as f32 * (one.x + gap), y as f32 * (one.y + gap)), vec2(w as f32 * (one.x + gap) - gap, h as f32 * (one.y + gap) - gap));
        for y in 0..rows {
            for x in 0..cols {
                if x >= w as usize || y >= h.max(1) as usize {
                    p.rect_filled(cell(x, y, 1, 1), 3.0, other);
                }
            }
        }
        let whole = cell(0, 0, (w as usize).min(cols), (h.max(1) as usize).min(rows));
        p.rect_filled(if h == 0 { whole.shrink2(vec2(0.0, whole.height() * 0.17)) } else { whole }, 4.0, mine);
    }

    fn pulled(&self, page: &Vec<Widget>, key: &Key, map: Rect, corner: Pos2) -> Option<usize> {
        let kind = kind(key.0);
        let i = page.iter().position(|w| w.kind == key.0 && w.of == key.1)?;
        // (How far its corner is pulled counts: a page nobody arranged has them a little wider or narrower than their cells.)
        let k = self.frame(page, map).1;
        let size = all_tools::sized(Pos2::ZERO, self.base(page)[i].size).size() + (corner - self.lay(page, map)[i].1.max) / k;
        let to = grid::nearest_size(kind, (size.x + GAP) / (CELL.x + GAP), (size.y + GAP) / (CELL.y + GAP));
        kind.sizes.iter().position(|s| *s == to).filter(|_| kind.sizes.len() > 1)
    }

    fn face(&self, key: &Key) -> Face {
        let (name, icon, color) = all_tools::face(key.0);
        let own = self.name(key);
        Face {
            name: if own.is_empty() { name.to_string() } else { own },
            icon,
            color,
            away: if all_tools::stays(key.0) { mark("It stays here: it is the way to how the menus look.") } else { mark("It can be added again at any time.") },
        }
    }

    fn round(&self) -> f32 {
        f32::from(look::radius(look::ROW_RADIUS).nw) * self.zoom.get()
    }

    fn ground(&self, p: &Painter, page: &Vec<Widget>, map: Rect) {
        let (from, k) = self.frame(page, map);
        let k = anim::spring(p.ctx(), egui::Id::unique("arrange-tools-zoom"), [k], Spring::BOUNCY)[0].max(0.05);
        self.zoom.set(k);
        // The page's cells, faint: where there is room, and how much.
        let rows = grid::rows(&pack(page)).max(ROWS as usize);
        let taken = self.places(page);
        // (Not while nobody changed it: that page has cells of its own.)
        for y in 0..if self.untouched(page).is_some() { 0 } else { rows } {
            for x in 0..COLS {
                let r = Rect::from_min_size(pos2(x as f32 * (CELL.x + GAP), y as f32 * (CELL.y + GAP)), CELL);
                if taken.iter().any(|t| t.shrink(1.0).intersects(r)) || r.bottom() > (map.bottom() - from.y) / k + 1.0 {
                    continue;
                }
                paint::fill_squircle(p, Rect::from_min_size(from + r.min.to_vec2() * k, r.size() * k), theme::squircle(12.0), theme::white(0.03));
            }
        }
    }

    fn draw(&self, ui: &mut Ui, page: &Vec<Widget>, key: &Key, at: Rect, alpha: f32) {
        let widget = find(page, key).cloned().unwrap_or_else(|| self.widget(page, key));
        self.drawn(ui, &widget, at, self.zoom.get(), alpha);
    }

    fn carried(&self, page: &Vec<Widget>, key: &Key) -> Vec2 {
        let whole = all_tools::sized(Pos2::ZERO, self.widget(page, key).size).size();
        whole * (CARD.x / whole.x).min(CARD.y / whole.y).min(SHOWN)
    }

    fn draw_carried(&self, ui: &mut Ui, page: &Vec<Widget>, key: &Key, at: Rect) {
        let widget = self.widget(page, key);
        let k = at.width() / all_tools::sized(Pos2::ZERO, widget.size).width();
        self.drawn(ui, &widget, at, k, 1.0);
    }

    fn words(&self) -> Words {
        Words { add: mark("Add"), how: "", drop: mark("Drop it here to take it off the page"), all_there: mark("All of these are on the page.") }
    }

    fn groups(&self) -> &'static [&'static str] {
        &GROUPS
    }

    fn offers(&self, page: &Vec<Widget>, group: usize, search: &str) -> Vec<(Key, String)> {
        let wanted = search.trim().to_lowercase();
        let mut out = Vec::new();
        for kind in KINDS.iter().filter(|k| self.there(k.id)) {
            if wanted.is_empty() && group != ALL && group_of(kind.id) != group {
                continue;
            }
            let all: Vec<(String, String)> = match kind.id {
                // (Who is online first.)
                "friend" => {
                    let (here, away): (Vec<_>, Vec<_>) = self.w.people.iter().partition(|p| p.dot.is_some());
                    here.into_iter().chain(away).map(|p| (p.id.clone(), p.name.clone())).collect()
                }
                "world" => self.w.worlds.iter().map(|w| (w.id.clone(), w.name.clone())).collect(),
                "automation" => self.w.flows.iter().map(|f| (f.id.to_string(), f.name.clone())).collect(),
                id => vec![(String::new(), all_tools::face(id).0.to_string())],
            };
            // Among everything one of each is enough to say that there is such a thing.
            let most = if group == ALL && wanted.is_empty() { 1 } else { usize::MAX };
            out.extend(all.into_iter().map(|(of, name)| ((kind.id, of), name)).filter(|(k, name)| find(page, k).is_none() && (wanted.is_empty() || name.to_lowercase().contains(&wanted))).take(most));
        }
        out
    }

    fn offer_size(&self, key: &Key, wide: f32) -> Vec2 {
        let whole = all_tools::sized(Pos2::ZERO, kind(key.0).size).size();
        let shown = whole * SHOWN.min(wide / whole.x);
        vec2(shown.x.floor(), shown.y.floor())
    }

    fn draw_offer(&self, ui: &mut Ui, key: &Key, _name: &str, at: Rect, lit: f32) {
        let widget = self.widget(&[], key);
        let whole = all_tools::sized(Pos2::ZERO, widget.size).size();
        let k = (at.width() / whole.x).min(SHOWN) * (1.0 + 0.03 * lit);
        let size = whole * k;
        let r = Rect::from_center_size(at.center(), size);
        self.drawn(ui, &widget, r, k, 1.0);
        let p = ui.painter();
        if lit > 0.01 {
            paint::stroke_squircle(p, r.shrink(0.75), theme::squircle(12.0), egui::Stroke::new(1.5, theme::alpha(theme::fg(), 0.7 * lit)));
        }
        let c = r.right_top() + vec2(-3.0, 3.0);
        p.circle_filled(c, 10.0 + 1.5 * lit, theme::black(0.4));
        p.circle_filled(c, 9.0 + 1.5 * lit, theme::accent());
        widgets::icon(p, c, icons::PLUS, 11.5, theme::on_accent());
    }
}

pub struct ToolsMap {
    map: Arrange<Vec<Widget>>,
    /// The page as it is kept: with what cannot be shown here just now.
    whole: Vec<Widget>,
    absent: Vec<&'static str>,
}

impl ToolsMap {
    pub fn new(snap: &Snapshot) -> Self {
        Self { map: Arrange::default(), whole: all_tools::arranged(&snap.settings.home.tools), absent: Vec::new() }
    }

    /// The page being arranged; whether it is done.
    pub fn show(&mut self, ui: &mut Ui, ctl: &Ctl, facts: &Facts) -> bool {
        let none = WidgetFacts::default();
        let w = facts.widgets.as_deref().unwrap_or(&none);
        self.absent = KINDS.iter().map(|k| k.id).filter(|id| !all_tools::there(id, facts, w.can_record)).collect();
        let page = self.page();
        let absent = self.absent.clone();
        let board = Tools::new(facts, w, &absent);
        let full = ui.max_rect();
        let inside = Rect::from_min_max(pos2(full.left(), full.top() + 6.0), pos2(full.right(), full.bottom() - 18.0));
        let did = self.map.show(ui, inside, None, &page, &board);
        // (What was drawn says where its pictures are to the look of the menus, which this page is not painted in.)
        super::panels::forget_pictures();
        match did {
            Some(Did::Changed(new)) => self.keep(ctl, new),
            Some(Did::Done) => return true,
            Some(Did::Look) | None => {}
        }
        false
    }

    fn page(&self) -> Vec<Widget> {
        self.whole.iter().filter(|w| !self.absent.contains(&w.kind)).cloned().collect()
    }

    fn keep(&mut self, ctl: &Ctl, new: Vec<Widget>) {
        let absent = |w: &Widget| self.absent.contains(&w.kind);
        let usual = all_tools::usual();
        // (Back as it comes, it is that with what is absent too: nothing is kept.)
        let whole = if usual.iter().filter(|w| !absent(w)).eq(new.iter()) { usual.clone() } else { grid::with_absent(&self.whole, &new, absent) };
        self.whole = whole;
        ctl.patch_settings(serde_json::json!({ "home": { "tools": grid::keep(&KINDS, &usual, &self.whole) } }));
    }

    pub fn can_undo(&self) -> bool {
        self.map.can_undo()
    }

    pub fn undo(&mut self, ctl: &Ctl) {
        if let Some(page) = self.map.undo() {
            self.keep(ctl, page);
        }
    }

    /// Whose faces are looked at beside the page.
    pub(super) fn offered(&self) -> Vec<Key> {
        self.map.offered().cloned().collect()
    }
}

/// The page's pictures, as textures of its own interface.
#[derive(Default)]
pub(super) struct Shelf {
    textures: HashMap<String, TextureHandle>,
    pictures: Option<Pictures>,
    /// How many are not here yet, and since when it is that many.
    missing: Option<(usize, Instant)>,
}

/// After so long with no picture arriving, those missing are not coming.
const COMING: Duration = Duration::from_secs(10);

impl Shelf {
    /// Whether to look again for pictures on their way.
    pub(super) fn coming(&self) -> bool {
        self.missing.is_some_and(|(n, since)| n > 0 && since.elapsed() < COMING)
    }
}

impl Panels {
    /// What the page being arranged is drawn from: the facts of the menus, with every picture a texture of `ctx`. `offered`: what shows beside the page.
    pub(super) fn facts_to_arrange(&mut self, ctx: &egui::Context, shelf: &mut Shelf, offered: &[Key]) -> Facts {
        let mut facts = self.facts.clone();
        let now = anim::time(ctx);
        let mut missing = 0;
        let textures = &mut shelf.textures;
        let mut texture = |name: String, image: &dyn Fn() -> Option<Arc<ColorImage>>| -> Option<TextureId> {
            if let Some(texture) = textures.get(&name) {
                return Some(texture.id());
            }
            let texture = ctx.load_texture(name.clone(), image()?, TextureOptions::LINEAR);
            let id = texture.id();
            textures.insert(name, texture);
            Some(id)
        };
        // The large tiles' pictures, as All tools has them.
        let (captures, any) = self.recents.newest();
        let mut recent = |i: usize| {
            let loaded = self.recents.loaded.get(i)?;
            texture(format!("recent {}", loaded.key.display()), &|| loaded.image.clone()) // i18n: not shown (a key of the picture cache)
        };
        let shown: Vec<(TextureId, String)> = captures.into_iter().filter_map(|i| Some((recent(i)?, self.recents.loaded.get(i)?.title.clone()))).collect();
        (facts.hero_captures, facts.hero_capture_names) = shown.into_iter().unzip();
        facts.hero_picture = any.and_then(&mut recent);
        facts.art = self.art.as_ref().and_then(|(key, image)| texture(format!("art {key}"), &|| Some(image.clone()))); // i18n: not shown (a key of the picture cache)
        facts.world_video_picture = self.stage.host.menu.world_video.as_ref().and_then(|v| orbiters_n4n0_core::videos::youtube_id(&v.url)).and_then(|id| {
            texture(format!("video {id}"), &|| self.stage.host.image(&id)) // i18n: not shown (a key of the picture cache)
        });
        facts.launcher = None;

        // Worlds and avatars, read as every page of the menus reads them.
        let pictures = shelf.pictures.get_or_insert_with(|| Pictures::with_backend(ctx, Some(self.backend.clone())).within(crate::overlay::PICTURES_HOLD));
        let own = crate::overlay::PaintTextures::of(ctx);
        let mut get = |picture: &crate::worlds::Picture| {
            let id = pictures.get_at(&own, now, picture).map(|t| t.id());
            missing += usize::from(id.is_none());
            id
        };
        for (i, visit) in facts.worlds_visited.iter_mut().enumerate() {
            let source = if i < 3 { self.stage.worlds.as_mut().and_then(|w| w.world_thumbnail_source(&visit.world_id)) } else { None };
            visit.picture = source.and_then(|p| get(&p));
        }
        let wanted = |kind: &str, id: &str, page: &[Widget]| page.iter().any(|w| w.kind == kind && w.of == id) || offered.iter().any(|o| o.0 == kind && o.1 == id);
        facts.widget_pictures = facts.widgets.as_ref().map(|w| {
            let worlds = w.worlds.iter().filter(|t| wanted("world", &t.id, &w.page)).filter_map(|t| Some((t.id.clone(), t.picture.as_ref()?)));
            let avatars = w.avatars.iter().filter_map(|a| Some((a.id.clone(), a.picture.as_ref()?)));
            worlds.chain(avatars).filter_map(|(id, picture)| Some((id, get(picture)?))).collect()
        }).unwrap_or_default();

        // Faces: those on the page, and of all the others only the ones looked at.
        facts.social.on_widgets = facts.widgets.as_ref().map(|w| {
            let people = w.people.iter().filter(|p| wanted("friend", &p.id, &w.page));
            w.friends.iter().chain(&w.here).chain(people).map(|p| (p.key, p.face.clone())).collect()
        }).unwrap_or_default();
        let load = |name: String, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
        super::social_faces(&mut self.faces, &self.backend, self.face_scope.as_ref(), &mut shelf.textures, &load, &mut facts.social, false, false, true);
        let asked = super::panels::social_sheet::faces_wanted(&facts.social, false, false, true).iter().filter(|(_, face)| !face.0.is_empty()).count();
        missing += asked.saturating_sub(facts.social.pictures.len());
        if shelf.missing.is_none_or(|m| m.0 != missing) {
            shelf.missing = Some((missing, Instant::now()));
        }
        facts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn friend(id: &str) -> all_tools::Person {
        let key = super::super::panels::SocialKey::Person(super::super::panels::share_sheet::person_key(id));
        all_tools::Person { id: id.into(), key, name: format!("Friend {id}"), line: String::new(), dot: None, face: (String::new(), id.into()), world: None }
    }

    fn with<R>(facts: &Facts, f: impl FnOnce(&Tools) -> R) -> R {
        let w = facts.widgets.clone().unwrap_or_default();
        f(&Tools::new(facts, &w, &["record"]))
    }

    fn facts() -> Facts {
        Facts { widgets: Some(Arc::new(WidgetFacts { people: vec![friend("a"), friend("b")], ..Default::default() })), ..Default::default() }
    }

    const MAP: Rect = Rect::from_min_max(pos2(24.0, 6.0), pos2(650.0, 370.0));

    /// All of the page is on the map, however long it is, and each widget held over its own place keeps it.
    #[test]
    fn all_of_a_page_is_on_the_map_and_a_widget_over_its_place_keeps_it() {
        with(&facts(), |b| {
            let mut page = b.usual();
            for key in [("friend", "a"), ("friend", "b"), ("friends", ""), ("avatars", ""), ("here", ""), ("clock", "")] {
                let laid = b.lay(&page, MAP);
                for (key, r) in &laid {
                    assert!(MAP.expand(0.5).contains_rect(*r), "{key:?} {r:?}");
                    let (new, here) = b.put(&page, Some(&page), key, MAP, Hand { at: r.center(), middle: r.center() });
                    let new = new.expect("a place").0;
                    assert!(here < 0.5, "{key:?} {here}");
                    assert_eq!(b.lay(&new, MAP).iter().find(|l| l.0 == *key).map(|l| l.1), Some(*r), "{key:?}");
                }
                page = b.with(&page, &(key.0, key.1.to_string()));
            }
        });
    }

    /// The pencil shows the very page there was: each at its place and size, only smaller all together. Held over its own place a widget changes nothing, and the first
    /// change is made to the page in the sizes nearest to how it looked.
    #[test]
    fn arranging_begins_with_the_page_as_it_was() {
        for desktop in [false, true] {
            let facts = Facts { desktop, can_states: true, can_light: true, ..facts() };
            let absent: Vec<&str> = KINDS.iter().map(|k| k.id).filter(|id| !all_tools::there(id, &facts, false)).collect();
            let w = facts.widgets.clone().unwrap();
            let b = Tools::new(&facts, &w, &absent);
            let page = b.usual();
            let today = super::super::panels::sheet_items(super::super::panels::Sheet::All, &Facts { widgets: None, ..facts.clone() });
            let (from, k) = b.frame(&page, MAP);
            let laid = b.lay(&page, MAP);
            assert!(k > 0.6 && laid.len() == page.len(), "{k}");
            for (key, r) in &laid {
                let whole = Rect::from_min_size(((r.min - from) / k).to_pos2() + vec2(24.0, 8.0), r.size() / k);
                let near = |i: Rect| (i.min - whole.min).length() < 0.1 && (i.max - whole.max).length() < 0.1;
                assert!(key.0 == "social" || today.iter().any(|i| near(i.rect)), "{key:?} {whole:?}");
                assert_eq!(b.put(&page, Some(&page), key, MAP, Hand { at: r.center(), middle: r.center() }).0.map(|n| n.0).as_ref(), Some(&page), "{key:?}");
            }
            // Its tools stay the low buttons they are in a headset, and the small tiles they are on a screen.
            let moved = b.with(&page, &("clock", String::new()));
            let light = find(&moved, &("light", String::new())).unwrap().size;
            assert_eq!(light, if desktop { (1, 1) } else { grid::SLIM });
            assert_eq!(b.without(&moved, &("clock", String::new())), Some(b.base(&page)));
        }
    }

    /// What is on the page is not offered again; people are each their own, and what stays has no way off.
    #[test]
    fn what_can_be_added_is_what_is_not_there() {
        with(&facts(), |b| {
            let page = b.usual();
            let names = |page: &Vec<Widget>, group, search: &str| b.offers(page, group, search).into_iter().map(|o| o.0).collect::<Vec<Key>>();
            let all = names(&page, ALL, "");
            assert!(all.iter().all(|k| find(&page, k).is_none() && k.0 != "record"), "{all:?}");
            assert_eq!(all.iter().filter(|k| k.0 == "friend").count(), 1);
            assert_eq!(names(&page, PEOPLE, "").iter().filter(|k| k.0 == "friend").count(), 2);
            // (Free space, batch 1332: among the tools, and found by its name from any list.)
            let free = ("free-space", String::new());
            let here = crate::controller::vrchat_cache::HERE;
            assert_eq!((names(&page, TOOLS, "").contains(&free), names(&page, PEOPLE, "free sp").contains(&free)), (here, here));
            assert!(!names(&b.with(&page, &free), ALL, "").contains(&free) && b.without(&b.with(&page, &free), &free) == Some(b.base(&page)));
            assert_eq!(names(&page, TOOLS, "friend b"), [("friend", "b".to_string())], "a search is over everything");
            let with = b.with(&page, &("friend", "a".into()));
            assert_eq!(find(&with, &("friend", "a".into())).map(|w| w.name.as_str()), Some("Friend a"), "its name is kept for when VRChat is not asked");
            assert!(!names(&with, PEOPLE, "").contains(&("friend", "a".into())));
            assert!(b.without(&with, &("settings", String::new())).is_none());
            assert_eq!(b.without(&with, &("friend", "a".into())), Some(b.base(&page)));
        });
    }

    /// The keys move a widget to another place each time, never by nothing that shows.
    #[test]
    fn a_step_by_the_keys_is_seen() {
        with(&facts(), |b| {
            let page = b.base(&b.usual());
            for w in &page {
                for on in [false, true] {
                    let Some(new) = b.step(&page, &key(w), on) else { continue };
                    let at = |page: &Vec<Widget>| b.lay(page, MAP).into_iter().find(|l| l.0 == key(w)).unwrap().1;
                    assert_ne!(at(&page), at(&new), "{w:?}");
                }
            }
        });
    }

    /// Every size of a kind has a name of its own among its sizes, and its corner pulled that far gives it.
    #[test]
    fn sizes_have_names_and_corners() {
        with(&facts(), |b| {
            for kind in KINDS.iter().filter(|k| k.id != "record") {
                let names: Vec<&str> = kind.sizes.iter().map(|s| size_name(*s)).collect();
                assert_eq!(names.iter().collect::<std::collections::HashSet<_>>().len(), names.len(), "{}: {names:?}", kind.id);
                let of = if kind.several { "a" } else { "" };
                let key = (kind.id, of.to_string());
                let page = b.with(&vec![], &key);
                for i in (0..kind.sizes.len()).filter(|_| kind.sizes.len() > 1) {
                    let r = b.lay(&b.sized(&page, &key, i), MAP)[0].1;
                    assert_eq!(b.pulled(&page, &key, MAP, r.max), Some(i), "{} {:?}", kind.id, kind.sizes[i]);
                }
            }
        });
    }
}
