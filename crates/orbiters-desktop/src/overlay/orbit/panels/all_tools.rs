//! All tools as somebody arranged it (batch 1314): widgets in a grid of eight columns, each of a size it looks good in, in the order kept
//! (`orbiters_core::widget_grid`). The page scrolls as a whole when it is longer than the sheet. All tools nobody arranged is not laid here
//! ([`super::sheet_items`], as it always was); its widgets are the usual page, which arranging begins with. What a widget is drawn as: [`super::widget_draw`].

use super::*;
use orbiters_core::widget_grid::{self as grid, Cells, Kind, Widget};
use std::sync::Arc;

pub const COLS: usize = 8;
pub const GAP: f32 = 10.0;
pub const CELL: Vec2 = vec2((976.0 - GAP * 7.0) / 8.0, 85.0);
const X0: f32 = 24.0;
const Y0: f32 = 8.0;

const TILE: &[Cells] = &[(1, 1), (2, 1)];
/// A tool is on the page as it comes as the low button it always was there.
const TOOL: &[Cells] = &[(1, 1), grid::SLIM, (2, 1)];
const CARD: &[Cells] = &[(1, 1), (2, 1), (2, 2), (3, 2), (4, 2)];

const fn kind(id: &'static str, sizes: &'static [Cells], size: Cells) -> Kind {
    Kind { id, sizes, size, several: false }
}

const fn tool(id: &'static str) -> Kind {
    kind(id, TOOL, grid::SLIM)
}

/// Everything the page can have, as the list to add from has it.
pub const KINDS: [Kind; 28] = [
    kind("friends", &[(1, 1), (2, 1), (2, 2), (3, 2), (3, 3)], (3, 2)),
    kind("here", &[(1, 1), (2, 1), (2, 2), (3, 2)], (2, 2)),
    Kind { several: true, ..kind("friend", TILE, (2, 1)) },
    kind("playing", &[(1, 1), (2, 1), (3, 2), (5, 2)], (5, 2)),
    kind("clock", &[(1, 1), (2, 1), (2, 2)], (2, 1)),
    Kind { several: true, ..kind("world", &[(1, 1), (2, 1), (2, 2), (3, 2)], (2, 2)) },
    kind("worlds", CARD, (3, 2)),
    kind("instances", CARD, (3, 2)),
    kind("media", CARD, (3, 2)),
    kind("avatars", &[(2, 2), (3, 2), (4, 2)], (3, 2)),
    Kind { several: true, ..kind("automation", TILE, (2, 1)) },
    kind("social", &[(1, 1), (2, 1), (3, 2)], (3, 2)),
    kind("youtube", &[(1, 1), (2, 1), (2, 2), (3, 2)], (2, 2)),
    kind("states", &[(1, 1), grid::SLIM, (2, 1), (2, 2), (3, 2)], grid::SLIM),
    tool("light"),
    tool("walk"),
    tool("vr"),
    tool("feedback"),
    tool("suggest"),
    tool("public-avatars"),
    tool("translation"),
    tool("gun"),
    tool("record"),
    tool("shot-world"),
    tool("shot-people"),
    tool("ask"),
    // (No low button of it: there is no room there for how much there is.)
    kind("free-space", TILE, (2, 1)),
    tool("settings"),
];

/// Those on the page as it comes, in its order.
const USUAL: [&str; 16] = ["worlds", "youtube", "instances", "playing", "media", "social", "states", "light", "walk", "vr", "feedback", "suggest", "public-avatars", "translation", "gun", "settings"];

pub fn kind_of(id: &str) -> Option<&'static Kind> {
    static ALL: [Kind; 28] = KINDS;
    ALL.iter().find(|k| k.id == id)
}

pub fn usual() -> Vec<Widget> {
    USUAL.iter().filter_map(|id| kind_of(id)).map(|k| Widget::new(k, "")).collect()
}

/// Where each of the page's as it comes is while nobody arranged it, from the page's corner: arranging begins with that very page.
pub fn usual_places(facts: &Facts) -> Vec<(&'static str, Rect)> {
    let items = layout::usual_tools(facts);
    let from = vec2(X0, Y0);
    let live = items.iter().position(|i| i.action == Action::Pictures && matches!(i.look, Look::Hero { .. })).map_or(items.len(), |i| i + 1);
    USUAL.iter().filter_map(|id| {
        let rect = match *id {
            "playing" => items.iter().find(|i| matches!(i.look, Look::NowPlaying))?.rect,
            // (A live tile of many parts, between the large ones and the tools.)
            "social" => items[live..].iter().take_while(|i| !matches!(i.look, Look::Small { .. })).map(|i| i.rect).reduce(Rect::union)?,
            id => items.iter().find(|i| matches!(i.look, Look::Hero { .. } | Look::Small { .. }) && action_of(id) == Some(i.action))?.rect,
        };
        Some((*id, rect.translate(-from)))
    }).collect()
}

/// The page somebody arranged, with what cannot be shown here just now ([`there`]).
pub fn arranged(kept: &grid::KeptPage) -> Vec<Widget> {
    grid::page(&KINDS, &usual(), kept)
}

/// What a tool's tile does.
pub fn action_of(id: &str) -> Option<Action> {
    Some(match id {
        "worlds" => Action::Worlds,
        "youtube" => Action::Page(Target::YouTube),
        "instances" => Action::Page(Target::Instances),
        "media" => Action::Pictures,
        "friends" | "here" | "friend" | "social" => Action::Social,
        "states" => Action::Page(Target::States),
        "light" => Action::Page(Target::Light),
        "walk" => Action::FastWalk,
        "vr" => Action::Page(Target::Tracking),
        "feedback" => Action::Page(Target::WorldFeedback),
        "suggest" => Action::Page(Target::Suggest),
        "avatars" | "public-avatars" => Action::PublicAvatars,
        "translation" => Action::Translate,
        "gun" => Action::AvatarGun,
        "record" => Action::RecordView,
        "shot-world" => Action::Picture(PhotoMode::World),
        "shot-people" => Action::Picture(PhotoMode::People),
        "ask" => Action::Talk,
        "free-space" => Action::FreeSpace,
        "settings" => Action::Settings,
        _ => return None,
    })
}

/// What a widget is called, its icon and its colour.
pub fn face(id: &str) -> (&'static str, &'static str, Color32) {
    let tint = action_of(id).map_or(theme::mark(), tool_tint);
    match id {
        "friends" => (tr("Friends online"), icons::USERS, theme::INDIGO),
        "here" => (tr("Who is here"), icons::USERS_THREE, theme::BLUE),
        "friend" => (tr("A friend"), icons::USER, theme::INDIGO),
        "playing" => (tr("Now playing"), icons::MUSIC_NOTES, theme::VIOLET),
        "clock" => (tr("Clock and frame rate"), icons::CLOCK, theme::CYAN),
        "world" => (tr("A world"), icons::GLOBE, theme::OK),
        "avatars" => (tr("Your avatars"), icons::PERSON_ARMS_SPREAD, tint),
        "automation" => (tr("An automation"), icons::MAGIC_WAND, theme::VIOLET),
        "worlds" => (tr("Worlds in 3D"), icons::GLOBE_HEMISPHERE_WEST, tint),
        "youtube" => ("YouTube", icons::YOUTUBE_LOGO, tint), // i18n: not shown (a name)
        "instances" => (tr("Instances"), icons::CLOCK, tint),
        "media" => (tr(MEDIA), icons::IMAGES, tint),
        "social" => (tr(social_sheet::TITLE), icons::CHAT_CIRCLE_TEXT, tint),
        "states" => (tr("Avatar state"), icons::BOOKMARKS_SIMPLE, tint),
        "light" => (tr_ctx("lamp", "Light"), icons::LIGHTBULB, tint),
        "walk" => (tr("Fast walk"), icons::PERSON_SIMPLE_RUN, tint),
        "vr" => (tr(crate::vr_space::TITLE), icons::VIRTUAL_REALITY, tint),
        "feedback" => (tr("World feedback"), icons::HEART, tint),
        "suggest" => (tr("Suggest"), icons::CHAT_TEARDROP_TEXT, tint),
        "public-avatars" => (tr(crate::public_avatars::TITLE), icons::PERSON_ARMS_SPREAD, tint),
        "translation" => (tr("Translation"), icons::GLOBE, tint),
        "gun" => (tr(avatar_gun_sheet::TITLE), icons::CROSSHAIR, tint),
        "record" => (tr("Record"), icons::VIDEO_CAMERA, tint),
        "shot-world" => (tr("3D picture of this world"), icons::IMAGE, tint),
        "shot-people" => (tr("3D picture of people"), icons::USERS, tint),
        "ask" => (tr_ctx("tile", "Ask N4N0"), icons::MICROPHONE, tint),
        "free-space" => (tr(free_space_sheet::TITLE), icons::BROOM, tint),
        _ => (tr("Settings"), icons::GEAR_SIX, tint),
    }
}

/// Whether a kind can be shown here now: only what can work.
pub fn there(id: &str, facts: &Facts, can_record: bool) -> bool {
    match id {
        "states" | "light" | "walk" | "vr" | "feedback" | "suggest" | "public-avatars" | "translation" | "gun" | "settings" => action_of(id).is_some_and(|a| accessories(facts).iter().any(|t| t.0 == a)),
        "record" => facts.before.is_none() && can_record,
        "shot-world" | "shot-people" => facts.before.is_none() && !facts.no_camera(),
        "ask" => facts.n4n0,
        "free-space" => crate::controller::vrchat_cache::HERE,
        _ => true,
    }
}

/// The page somebody arranged has one of `kind`.
pub fn kept_has(kept: &grid::KeptPage, kind: &str) -> bool {
    kept.widgets.iter().any(|w| w.kind == kind)
}

/// It never leaves the page: the way to how the menus look.
pub fn stays(id: &str) -> bool {
    id == "settings"
}

/// Someone on a widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub key: SocialKey,
    pub name: String,
    /// Where they are, as VRChat lets others see it.
    pub line: String,
    pub dot: Option<Color32>,
    pub face: social_sheet::Face,
    /// The world they are in, when it can be opened.
    pub world: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldTile {
    pub id: String,
    pub name: String,
    /// Friends in it now.
    pub friends: usize,
    pub picture: Option<crate::worlds::Picture>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowTile {
    pub id: u64,
    pub name: String,
    pub line: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvatarTile {
    pub id: String,
    pub name: String,
    pub worn: bool,
    pub picture: Option<crate::worlds::Picture>,
}

/// What the live widgets of an arranged page show. Only what its widgets need is filled (all of it while it is being arranged).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WidgetFacts {
    /// The page as it is shown here.
    pub page: Vec<Widget>,
    pub signed_in: bool,
    pub can_record: bool,
    /// How many friends are online, and the first of them.
    pub online: usize,
    pub friends: Vec<Person>,
    /// Those the page has a widget of.
    pub people: Vec<Person>,
    /// In a world, and who else is there.
    pub in_world: bool,
    pub here: Vec<Person>,
    pub worlds: Vec<WorldTile>,
    pub flows: Vec<FlowTile>,
    /// The worn avatar's saved states: their ids and names, and the marked one.
    pub states: Vec<(String, String, bool)>,
    pub avatars: Vec<AvatarTile>,
    pub time: String,
    pub date: String,
    /// VRChat's frames a second and the headset's, and the last of them, a second each. Nothing on a screen.
    pub fps: Option<u32>,
    pub hz: Option<u32>,
    pub past: Vec<u32>,
}

/// A part of a widget: itself, one of what it lists, its button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Whole,
    One(u16),
    Go,
}

/// A widget's part as it is drawn ([`super::widget_draw`]). `n`: which of what [`WidgetFacts`] lists it is of, for a kind there can be several of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub kind: &'static str,
    pub size: Cells,
    pub part: Part,
    pub n: u16,
}

/// Where a widget of `size` is with its corner at `at`.
pub fn sized(at: Pos2, size: Cells) -> Rect {
    let (w, h) = grid::cells(size);
    Rect::from_min_size(at, vec2(w * (CELL.x + GAP) - GAP, h * (CELL.y + GAP) - GAP))
}

/// Where each widget of a page is, from its top left corner.
pub fn places(page: &[Widget]) -> Vec<Rect> {
    let cells: Vec<Cells> = page.iter().map(|w| w.size).collect();
    grid::pack(&cells, COLS).iter().zip(&cells).map(|(p, size)| {
        let [x, y, ..] = p.cells();
        sized(pos2(x * (CELL.x + GAP), y * (CELL.y + GAP)), *size)
    }).collect()
}

/// How high a page is.
pub fn high(page: &[Widget]) -> f32 {
    places(page).iter().map(|r| r.bottom()).fold(0.0, f32::max)
}

pub fn max_scroll(facts: &Facts) -> f32 {
    facts.widgets.as_ref().map_or(0.0, |w| (high(&w.page) + Y0 * 2.0 - 576.0).max(0.0))
}

/// The page's items, when somebody arranged it.
pub(super) fn items(facts: &Facts) -> Option<Vec<Item>> {
    let w: &Arc<WidgetFacts> = facts.widgets.as_ref()?;
    let mut out = Vec::new();
    for (widget, rect) in w.page.iter().zip(places(&w.page)) {
        let rect = rect.translate(vec2(X0, Y0 - facts.gallery_scroll));
        if rect.bottom() > 0.0 && rect.top() < 576.0 {
            out.extend(laid(widget, rect, facts));
        }
    }
    Some(out)
}

fn index<T>(all: &[T], is: impl Fn(&T) -> bool) -> u16 {
    all.iter().position(is).map_or(u16::MAX, |i| i as u16)
}

/// A widget in its place: itself, and what is pressed in it.
pub fn laid(widget: &Widget, rect: Rect, facts: &Facts) -> Vec<Item> {
    static NONE: std::sync::LazyLock<WidgetFacts> = std::sync::LazyLock::new(WidgetFacts::default);
    let w: &WidgetFacts = facts.widgets.as_deref().unwrap_or(&NONE);
    let (id, size) = (widget.kind, widget.size);
    let (name, icon, tint) = face(id);
    let n = match id {
        "friend" => index(&w.people, |p| p.id == widget.of),
        "world" => index(&w.worlds, |p| p.id == widget.of),
        "automation" => index(&w.flows, |p| p.id.to_string() == widget.of),
        _ => 0,
    };
    let part = |action, rect, part| Item { action, rect, look: Look::Widget(Piece { kind: id, size, part, n }) };
    let own = action_of(id).unwrap_or(Action::Idle);
    let mut out = Vec::new();
    match (id, size) {
        ("worlds" | "youtube" | "instances" | "media", (_, 2..)) => {
            let line = match id {
                "worlds" => tr("Search any world. See the ones captured in 3D."),
                "youtube" if facts.before.is_some() => tr(before_draw::FIND_A_VIDEO),
                "youtube" => tr("Find a video for this world's player"),
                "instances" => tr("Where you were lately: go back"),
                _ => tr("Your pictures and 3D captures"),
            };
            out.push(Item { action: own, rect, look: Look::Hero { icon, label: name, line, badge: id == "worlds", tint } });
        }
        ("playing", (5.., _)) => {
            out.push(Item { action: Action::Idle, rect, look: Look::NowPlaying });
            out.extend(now_playing_controls(rect, facts));
        }
        ("playing", _) => {
            let plays = facts.music.is_some();
            out.push(part(if plays && size == (1, 1) { Action::PlayPause } else { Action::Idle }, rect, Part::Whole));
            if plays && size == (2, 1) {
                out.push(part(Action::PlayPause, Rect::from_center_size(pos2(rect.right() - 12.0 - 23.0, rect.center().y), Vec2::splat(46.0)), Part::Go));
            } else if plays && size.1 > 1 {
                let y = rect.bottom() - 12.0 - 21.0;
                let x = rect.center().x;
                out.push(Item { action: Action::Previous, rect: Rect::from_center_size(pos2(x - 56.0, y), Vec2::splat(42.0)), look: Look::Transport(icons::SKIP_BACK) });
                out.push(part(Action::PlayPause, Rect::from_center_size(pos2(x, y), Vec2::splat(46.0)), Part::Go));
                out.push(Item { action: Action::Next, rect: Rect::from_center_size(pos2(x + 56.0, y), Vec2::splat(42.0)), look: Look::Transport(icons::SKIP_FORWARD) });
                if facts.music_times.is_some_and(|t| t.1 > 0) {
                    out.push(Item { action: if facts.can_seek { Action::Timeline } else { Action::Idle }, rect: Rect::from_min_max(pos2(rect.left() + 14.0, rect.top() + 91.0), pos2(rect.right() - 14.0, rect.top() + 121.0)), look: Look::Timeline });
                }
            }
        }
        ("social", (3.., 2..)) => out.extend(social_sheet::tile_items(rect, facts)),
        ("friends", _) => {
            out.push(part(own, rect, Part::Whole));
            for (i, at) in widget_draw::listed(rect, size).into_iter().enumerate().take(w.friends.len()) {
                out.push(part(Action::SocialOpen(w.friends[i].key), at, Part::One(i as u16)));
            }
        }
        ("here", _) => {
            out.push(part(own, rect, Part::Whole));
            for (i, at) in widget_draw::faces(rect, size).into_iter().enumerate().take(w.here.len()) {
                out.push(part(Action::SocialOpen(w.here[i].key), at, Part::One(i as u16)));
            }
        }
        ("friend", _) => {
            let who = w.people.get(n as usize);
            out.push(part(who.map_or(own, |p| Action::SocialOpen(p.key)), rect, Part::Whole));
            let there = who.and_then(|p| Some((p.key, p.world?))).filter(|_| size.0 > 1);
            if let Some((social_sheet::SocialKey::Person(person), world)) = there {
                out.push(part(Action::SocialWorld(person, world), Rect::from_center_size(pos2(rect.right() - 12.0 - 20.0, rect.center().y), Vec2::splat(40.0)), Part::Go));
            }
        }
        ("clock", _) => out.push(part(Action::Idle, rect, Part::Whole)),
        ("world", _) => out.push(part(if (n as usize) < w.worlds.len() { Action::WidgetWorld(n) } else { Action::Idle }, rect, Part::Whole)),
        ("automation", _) => out.push(part(w.flows.get(n as usize).map_or(Action::Idle, |f| Action::WidgetRun(f.id)), rect, Part::Whole)),
        ("avatars", _) => {
            out.push(part(own, rect, Part::Whole));
            for (i, at) in widget_draw::cards(rect, size.0 as usize).into_iter().enumerate().take(w.avatars.len()) {
                out.push(part(Action::WidgetAvatar(i as u16), at, Part::One(i as u16)));
            }
        }
        ("states", (_, 2..)) => {
            out.push(part(own, rect, Part::Whole));
            for (i, at) in widget_draw::listed(rect, size).into_iter().enumerate().take(w.states.len()) {
                out.push(part(Action::WidgetState(i as u16), at, Part::One(i as u16)));
            }
        }
        (_, grid::SLIM) => out.push(Item { action: own, rect, look: Look::Small { icon, label: name, tint } }),
        _ => out.push(part(own, rect, Part::Whole)),
    }
    out
}

/// A widget drawn whole, nothing of it pointed at: on the page while it is arranged, and in the list to add from.
pub fn paint(p: &Painter, widget: &Widget, rect: Rect, facts: &Facts) {
    for item in laid(widget, rect, facts) {
        super::draw_item::draw(p, Zone::Takeover, &item, facts, false, false);
    }
}

/// The people whose faces the page needs beside Social's own.
pub fn faces_of(w: &WidgetFacts) -> impl Iterator<Item = (SocialKey, &social_sheet::Face)> {
    w.friends.iter().chain(&w.people).chain(&w.here).map(|p| (p.key, &p.face))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::orbit::panels::tests::interface;

    /// A page of every kind in every size, each on its own row: where nothing of one can be mistaken for another's.
    fn every() -> Vec<(Widget, Rect)> {
        KINDS.iter().flat_map(|k| k.sizes.iter().map(move |s| (Widget { size: *s, ..Widget::new(k, "1") }, sized(pos2(40.0, 40.0), *s)))).collect()
    }

    /// Every text painted, where it lies, and whether some of it was cut.
    fn texts(draw: impl FnOnce(&Painter)) -> Vec<(String, Rect, bool)> {
        fn walk(shape: &Shape, out: &mut Vec<(String, Rect, bool)>) {
            match shape {
                Shape::Vec(list) => list.iter().for_each(|s| walk(s, out)),
                Shape::Text(t) if !t.galley.job.text.trim().is_empty() && !t.galley.job.text.chars().any(|c| ('\u{E000}'..='\u{F8FF}').contains(&c)) => {
                    out.push((t.galley.job.text.clone(), t.galley.rect.translate(t.pos.to_vec2()), t.galley.elided || t.galley.job.text.ends_with('\u{2026}')));
                }
                _ => {}
            }
        }
        let ctx = interface();
        let mut draw = Some(draw);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024.0, 576.0))), ..Default::default() };
        let mut full = ctx.run_ui(input, |ui| {
            if let Some(draw) = draw.take() {
                draw(ui.painter());
            }
        });
        full.textures_delta.clear();
        let mut out = Vec::new();
        full.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        out
    }

    fn full() -> WidgetFacts {
        let person = |i: usize| Person {
            id: i.to_string(),
            key: SocialKey::Person(i as u64),
            name: format!("Somebody with a long name {i}"),
            line: "everyone is asleep except you".into(),
            dot: Some(theme::OK),
            face: Default::default(),
            world: Some(7),
        };
        WidgetFacts {
            signed_in: true,
            can_record: true,
            online: 128,
            friends: (0..12).map(person).collect(),
            people: (0..3).map(person).collect(),
            in_world: true,
            here: (0..79).map(person).collect(),
            worlds: vec![WorldTile { id: "1".into(), name: "everyone is asleep except you".into(), friends: 12, picture: None }],
            flows: vec![FlowTile { id: 1, name: "Mute me when somebody calls me on the phone".into(), line: tr("Not run yet").into() }],
            states: (0..12).map(|i| (i.to_string(), format!("A coat with a long name {i}"), i == 1)).collect(),
            avatars: (0..12).map(|i| AvatarTile { id: i.to_string(), name: format!("An avatar with a long name {i}"), worn: i == 0, picture: None }).collect(),
            time: "10:44 PM".into(),
            date: "Wed 31 Dec".into(),
            fps: Some(119),
            hz: Some(120),
            past: vec![90; 60],
            ..Default::default()
        }
    }

    fn facts(w: WidgetFacts) -> Facts {
        let music = w.signed_in.then(|| ("A performer nobody knows - A song with quite a long name (extended mix)".to_string(), true));
        Facts { music, music_times: Some((3600, 7300)), widgets: Some(Arc::new(w)), can_states: true, can_light: true, n4n0: true, ..Default::default() }
    }

    /// However much there is to say, all of it is inside its widget, and so is what is pressed, each as large as a hand needs.
    #[test]
    fn nothing_leaves_its_widget() {
        let f = facts(full());
        for (widget, rect) in every() {
            for item in laid(&widget, rect, &f) {
                assert!(rect.expand(0.5).contains_rect(item.rect), "{widget:?}: {item:?}");
                assert!(item.action == Action::Idle || item.rect.size().min_elem() >= 28.0, "{widget:?}: {item:?}");
            }
            for (words, at, _) in texts(|p| paint(p, &widget, rect, &f)) {
                assert!(rect.expand(1.5).contains_rect(at), "{} {:?}: {words:?} at {at:?} in {rect:?}", widget.kind, widget.size);
            }
        }
    }

    /// Japanese has no spaces: YouTube's line ends its lines between phrases, never inside a word; other languages are left to their spaces.
    #[test]
    fn a_japanese_line_ends_between_its_phrases() {
        let ja = orbiters_i18n::in_language(orbiters_i18n::Language::Ja, || tr("Find a video for this world's player"));
        let lines = super::super::lines_between_phrases(ja, |s| s.chars().count() <= 8).expect("phrases");
        assert_eq!(lines, "\u{3053}\u{306e}\u{30ef}\u{30fc}\u{30eb}\u{30c9}\u{306e}\n\u{30d7}\u{30ec}\u{30fc}\u{30e4}\u{30fc}\u{7528}\u{306e}\n\u{52d5}\u{753b}\u{3092}\u{63a2}\u{3059}");
        assert_eq!(super::super::lines_between_phrases(ja, |s| s.chars().count() <= 3), None, "too narrow for a phrase");
        assert_eq!(super::super::lines_between_phrases("Find a video", |_| true), None);
        // And so it stands on the widget of today's page.
        orbiters_i18n::in_language(orbiters_i18n::Language::Ja, || {
            let f = facts(WidgetFacts::default());
            let (widget, rect) = every().into_iter().find(|(w, _)| w.kind == "youtube" && w.size == (2, 2)).expect("YouTube's");
            let said = texts(|p| paint(p, &widget, rect, &f));
            assert!(said.iter().any(|t| !t.2 && t.0.contains('\n') && t.0.replace('\n', "") == ja), "{said:?}");
        });
    }

    /// With nobody online, nothing playing, nobody signed in and no headset each says so, whole, in every language; and a tool's name is never cut.
    #[test]
    fn what_has_nothing_says_so_whole_in_every_language() {
        let mut cut = Vec::new();
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let f = facts(WidgetFacts { time: "22:44".into(), date: "Wed".into(), ..Default::default() });
                for (widget, rect) in every() {
                    let said = texts(|p| paint(p, &widget, rect, &f));
                    assert!(!said.is_empty(), "{language:?} {} {:?} is an empty frame", widget.kind, widget.size);
                    for (words, at, elided) in said {
                        if elided || !rect.expand(1.5).contains_rect(at) {
                            cut.push(format!("{language:?} {} {:?}: {words:?}", widget.kind, widget.size));
                        }
                    }
                }
            });
        }
        assert!(cut.is_empty(), "{} cut:\n{}", cut.len(), cut.join("\n"));
    }

    /// Free space (batch 1332) is for whoever adds it: on no page by itself, neither the one that comes nor one kept before there was such a widget. Added, it opens its
    /// page and says how much there is to free, whole, in every language and size; with nothing measured, or nothing to free, its name and no figure.
    #[test]
    fn free_space_is_added_and_says_how_much() {
        assert!(usual().iter().all(|w| w.kind != "free-space"));
        let mut before = usual();
        before.push(Widget::new(kind_of("clock").unwrap(), ""));
        let mut kept = grid::keep(&KINDS, &usual(), &before);
        kept.known.retain(|k| k != "free-space");
        assert_eq!(arranged(&kept), before, "what somebody arranged stays as it is");
        assert!(!kept_has(&kept, "free-space"));
        assert_eq!(there("free-space", &Facts::default(), false), crate::controller::vrchat_cache::HERE);
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for bytes in [0u64, 2_362_232_013, 999 << 20, 128 << 30] {
                    let f = Facts { free_space_bytes: bytes, ..facts(WidgetFacts::default()) };
                    for (widget, rect) in every().into_iter().filter(|(w, _)| w.kind == "free-space") {
                        let items = laid(&widget, rect, &f);
                        assert!(items.len() == 1 && items[0].action == Action::FreeSpace, "{items:?}");
                        let said = texts(|p| paint(p, &widget, rect, &f));
                        assert!(said.iter().all(|t| !t.2 && rect.expand(1.0).contains_rect(t.1)), "{language:?} {:?}: {said:?}", widget.size);
                        // (A figure of one cell, clear of its edges.)
                        let figure = said.iter().filter(|t| widget.size == (1, 1) && Some(&t.0) == free_space_words(bytes).as_ref());
                        assert!(figure.clone().all(|t| t.1.right() <= rect.right() - 9.0), "{language:?} {bytes}: {said:?}");
                        let name = tr(free_space_sheet::TITLE);
                        assert!(said.iter().any(|t| t.0.replace('\n', " ") == name), "{language:?} {:?}: {said:?}", widget.size);
                        match free_space_words(bytes) {
                            Some(words) => assert!(said.iter().any(|t| t.0.contains(&words)), "{language:?} {:?} {words}: {said:?}", widget.size),
                            None => assert!(said.iter().all(|t| !t.0.contains(|c: char| c.is_ascii_digit())), "{said:?}"),
                        }
                    }
                }
            });
        }
    }

    /// The page as it comes fills the sheet and no more; a longer one scrolls to its last row and no further; one nobody arranged is not laid here.
    #[test]
    fn a_page_longer_than_the_sheet_scrolls_to_its_end() {
        let scroll = |page: Vec<Widget>| max_scroll(&facts(WidgetFacts { page, ..Default::default() }));
        // (A headset's nine tools beside Social end where the sheet does; the avatar gun's, the tenth, is one low row more.)
        let nine: Vec<Widget> = usual().into_iter().filter(|w| w.kind != "gun").collect();
        assert_eq!(scroll(nine.clone()), 0.0);
        assert!((scroll(usual()) - (CELL.y + GAP) * 2.0 / 3.0).abs() < 0.01);
        let long: Vec<Widget> = nine.into_iter().chain([Widget::new(kind_of("friends").unwrap(), "")]).collect();
        let end = scroll(long.clone());
        assert!((end - 2.0 * (CELL.y + GAP)).abs() < 0.01, "{end}");
        let mut f = facts(WidgetFacts { page: long, ..Default::default() });
        f.gallery_scroll = end;
        let last = items(&f).unwrap().into_iter().map(|i| i.rect.bottom()).fold(0.0, f32::max);
        assert!((last - (576.0 - Y0)).abs() < 0.6, "{last}");
        assert!(items(&Facts::default()).is_none() && max_scroll(&Facts::default()) == 0.0);
    }

    /// Every way the page has on it when nobody arranged it is there on the one arranging begins with.
    #[test]
    fn arranging_begins_with_everything_that_was_there() {
        let f = Facts { can_call: true, desktop: false, sheet: Some(Sheet::All), ..facts(WidgetFacts::default()) };
        let actions = |f: &Facts| crate::overlay::orbit::panels::sheet_items(Sheet::All, f).into_iter().map(|i| i.action).filter(|a| *a != Action::Idle).collect::<Vec<_>>();
        let today = actions(&Facts { widgets: None, ..f.clone() });
        let page = usual().into_iter().filter(|w| there(w.kind, &f, false)).collect();
        let mine = actions(&Facts { widgets: Some(Arc::new(WidgetFacts { page, ..Default::default() })), ..f.clone() });
        let missing: Vec<_> = today.iter().filter(|a| !mine.contains(a)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
