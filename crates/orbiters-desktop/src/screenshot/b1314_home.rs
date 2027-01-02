//! `--only b1314-home`: Home's panels being arranged (batch 1314), in our own Quick Menu's page, painted on the CPU as the headset gets it: Home nobody arranged, the map,
//! a panel chosen, one carried to its place and put there, one put away, and the Homes that make. The pointer and its button do it all, as the laser does.
//! `--only b1314-tools`: the same for All tools, and the pages it makes, on our own Quick Menu.
//! `b1314-window-*`: the same in the window, with the avatar standing beside it.

use super::{b1252_home, groups, orbit::b1264_menus as menus, orbit::stand_in, vrchat_kept, Page, Scenario};
use crate::app::App;
use crate::backend::{Ctl, Local};
use crate::controller::Controller;
use crate::overlay::orbit::arrange_tools::ToolsMap;
use crate::overlay::orbit::panels::all_tools::{self, AvatarTile, FlowTile, Person, WidgetFacts, WorldTile};
use crate::overlay::orbit::panels::social_sheet::{Face, SocialTile};
use crate::overlay::orbit::panels::{share_sheet, Facts, Sheet, SocialFacts, SocialKey, WorldVisit};
use crate::overlay::tab::Tab;
use anyhow::Context as _;
use egui::{pos2, vec2, Color32, Event, Key, Pos2, RawInput, Rect, TextureHandle, TextureOptions, ViewportId, ViewportInfo};
use orbiters_core::board::Kept;
use orbiters_core::widget_grid::{Cells, Widget};
use orbiters_i18n::{tr, Language};
use orbiters_ui::offscreen::save_png;
use orbiters_ui::{theme, widgets};
use std::path::Path;
use std::sync::Arc;

/// (name, the board, the map open on this panel, carried here)
const WINDOWS: [&str; 5] = ["b1314-window-usual", "b1314-window-arranged", "b1314-window-left", "b1314-window-map", "b1314-window-narrow"];

fn kept(list: &[(&str, &str, bool)]) -> Vec<Kept> {
    list.iter().map(|(id, size, hidden)| Kept { id: (*id).into(), size: (*size).into(), hidden: *hidden }).collect()
}

fn play_first() -> Vec<Kept> {
    kept(&[
        ("play", "half", false),
        ("profile", "half", false),
        ("where", "whole", false),
        ("wearing", "half", false),
        ("groups", "half", false),
        ("call", "quarter", false),
        ("suggest", "quarter", false),
        ("avatars", "quarter", false),
        ("tools", "quarter", false),
        ("automation", "half", false),
        ("space", "half", false),
        ("friends", "right", false),
    ])
}

/// The way to N4N0's tools first.
fn tools_first() -> Vec<Kept> {
    let mut all = play_first();
    all.retain(|p| p.id != "tools");
    all.insert(0, Kept { id: "tools".into(), size: "half".into(), hidden: false });
    all.insert(1, Kept { id: "suggest".into(), size: "half".into(), hidden: false });
    all
}

fn friends_in_the_page() -> Vec<Kept> {
    kept(&[
        ("friends", "whole", false),
        ("where", "half", false),
        ("wearing", "half", false),
        ("play", "whole", false),
        ("tools", "large", false),
        ("avatars", "large", false),
        ("call", "half", true),
        ("suggest", "half", true),
        ("automation", "half", false),
        ("space", "half", true),
        ("groups", "whole", false),
        ("profile", "whole", true),
    ])
}

fn friends_left() -> Vec<Kept> {
    let mut all = play_first();
    all.iter_mut().filter(|k| k.id == "friends").for_each(|k| k.size = "left".into());
    all
}

fn base(scenarios: &[Scenario]) -> Option<crate::state::Snapshot> {
    scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone())
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(base) = base(scenarios) else { return };
    for name in WINDOWS {
        let mut snapshot = base.clone();
        snapshot.settings.home.panels = match name {
            "b1314-window-arranged" => play_first(),
            "b1314-window-left" | "b1314-window-narrow" => friends_left(),
            _ => Vec::new(),
        };
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

/// On frame `f` of one of the window's.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, sc: &Scenario, f: u32) {
    if !sc.name.starts_with("b1314-window") {
        return;
    }
    if f == 0 {
        b1252_home::stage(ctx, app, "b1252-lane");
        groups::stand_in(ctx, app.home_mut(), &sc.snapshot);
    }
    if f == 40 && sc.name == "b1314-window-map" {
        app.home_mut().open_arranging(&sc.snapshot).stage("where", None);
    }
}

enum Do {
    Wait(u32),
    /// The pointer on the control of this name, and this far from its middle.
    On(&'static str, f32, f32),
    To(f32, f32),
    Down,
    Up,
    Press,
    Key(Key),
    Board(Vec<Kept>),
    /// N4N0 listens or not, on a Home nobody arranged.
    Listens(bool),
    Scroll(f32),
    Shot(&'static str),
}

pub(super) fn shots(out: &Path, scenarios: &[Scenario]) -> anyhow::Result<()> {
    use Do::*;
    widgets::watch_controls();
    let snapshot = base(scenarios).context("no scene b1252-lane")?;
    let px = menus::page_px();
    let en = || -> Vec<Do> {
        vec![
            Wait(70), Shot("1-usual"),
            On("Arrange", 0.0, 0.0), Press, Wait(50), Shot("2-map"),
            On("Wearing", 0.0, 0.0), Press, Wait(30), Shot("3-chosen"),
            On("Half a row", 0.0, 0.0), Press, Wait(40), Shot("4-half"),
            On("Play", 0.0, 0.0), Down, To(-6.0, 5.0), Wait(4), To(-10.0, -60.0), Wait(3), To(-20.0, -90.0), Wait(4), To(0.0, -30.0), Wait(40), Shot("5-carried"), Up, Wait(40), Shot("6-put"),
            On("Your groups", 0.0, 0.0), Press, Wait(4), On("Move", 0.0, 0.0), Press, Wait(4), On("Where", 0.0, 0.0), Wait(40), Shot("7-press-where"), Press, Wait(40), Shot("8-moved"),
            On("Call", 0.0, 0.0), Press, Wait(4), On("Take away", 0.0, 0.0), Press, Wait(30), On("Suggest", 0.0, 0.0), Press, Wait(4), On("Take away", 0.0, 0.0), Press, Wait(40), Shot("9-put-away"),
            On("Friends", 0.0, 0.0), Press, Wait(4), On("On the left", 0.0, 0.0), Press, Wait(40), Shot("10-friends-left"),
            On("Done", 0.0, 0.0), Press, Wait(80), Shot("11-home"),
            Board(play_first()), Wait(60), Shot("12-play-first"), Scroll(400.0), Wait(40), Shot("13-play-first-down"), Scroll(-900.0),
            Board(friends_in_the_page()), Wait(60), Shot("14-friends-in-page"), Scroll(500.0), Wait(40), Shot("15-friends-in-page-down"), Scroll(-900.0),
            Wait(40), On("Arrange", 0.0, 0.0), Press, Wait(50), On("Put back as it was", 0.0, 0.0), Press, Wait(50), Shot("16-put-back"), Key(egui::Key::Escape), Wait(80), Shot("17-usual-again"),
            Listens(true), Wait(60), Scroll(900.0), Wait(40), Shot("18-listens-usual"), Scroll(-900.0), Board(play_first()), Wait(60), Scroll(900.0), Wait(40), Shot("19-listens-small"), Scroll(-900.0),
            Board(friends_in_the_page()), Wait(60), Scroll(1200.0), Wait(40), Shot("20-listens-large"), Scroll(-1200.0), Board(tools_first()), Wait(60), Shot("21-listens-first"),
        ]
    };
    walk(out, "", &snapshot, px, en())?;
    // The longest words, and the narrowest.
    for language in [orbiters_i18n::Language::De, orbiters_i18n::Language::Ja] {
        orbiters_i18n::in_language(language, || walk(out, &format!("-{}", language.tag()), &snapshot, px, vec![
            Wait(70), On("Arrange", 0.0, 0.0), Press, Wait(50), On(orbiters_i18n::tr("Friends"), 0.0, 0.0), Press, Wait(40), Shot("friends"),
            On(orbiters_i18n::tr("Automation"), 0.0, 0.0), Press, Wait(40), Shot("automation"),
            Board(play_first()), Key(egui::Key::Escape), Wait(80), Shot("play-first"),
        ]))?;
    }
    Ok(())
}

/// All tools' facts, with everybody and everything its widgets can show; `full`: not, as somebody who is alone, signed out and without a headset has it.
pub(super) fn tools(sheet: Sheet, page: Vec<Widget>, full: bool) -> Facts {
    let person = |i: usize, name: &str, line: &str, dot: Option<Color32>| Person {
        id: format!("usr_{i}"),
        key: SocialKey::Person(share_sheet::person_key(&format!("usr_{i}"))),
        name: name.into(),
        line: line.into(),
        dot,
        face: (String::new(), format!("usr_{i}")),
        world: (i % 2 == 0 && dot.is_some()).then_some(i as u64),
    };
    let (join, ask) = (Some(theme::CYAN), Some(theme::OK));
    let friends = vec![
        person(0, "Mira", "Palm Bay \u{b7} Friends", join),
        person(1, "TheLongestNameThereIs", tr("In a private instance"), ask),
        person(2, "Ro", "Sky Dream \u{b7} Public", join),
        person(3, "\u{3086}\u{3063}\u{305f}\u{308a}", "After The Rain \u{b7} Friends+", ask),
        person(4, "Kit", "The Great Pug \u{b7} Public", join),
        person(5, "Noor", tr("In a private instance"), ask),
    ];
    let world = |i: usize, name: &str, friends: usize| WorldTile { id: format!("wrld_{i}"), name: name.into(), friends, picture: None };
    let avatar = |i: usize, name: &str, worn: bool| AvatarTile { id: format!("avtr_{i}"), name: name.into(), worn, picture: None };
    let visit = |name: &str, line: &str, here: bool| WorldVisit { name: name.into(), line: line.into(), here, ..Default::default() };
    let widgets = if full {
        WidgetFacts {
            page,
            signed_in: true,
            can_record: true,
            online: 14,
            people: friends.clone(),
            here: (0..11).map(|i| Person { name: friends[i % 6].name.clone(), ..person(i + 20, "", "", None) }).collect(),
            friends,
            in_world: true,
            worlds: vec![world(0, "Palm Bay", 2), world(1, "everyone is asleep except you", 0), world(2, "Sky Dream", 1)],
            flows: vec![FlowTile { id: 1, name: "Mute me when the alarm rings".into(), line: orbiters_i18n::tr!("Ran {when}", when = "2 min") }, FlowTile { id: 2, name: "Lights".into(), line: tr("Not run yet").into() }],
            states: vec![("1".into(), "Dress".into(), true), ("2".into(), "Winter coat and boots".into(), false), ("3".into(), "Swim".into(), false)],
            avatars: vec![avatar(0, "Fox", true), avatar(1, "Robot with a long name", false), avatar(2, "Cat", false), avatar(3, "Bird", false), avatar(4, "Wolf", false)],
            time: "21:04".into(),
            date: orbiters_i18n::tr!("{weekday} {date}", weekday = "Thu", date = "31 Dec"),
            fps: Some(31),
            hz: Some(72),
            past: (0..60).map(|i| 30 + (i * 7 % 13) as u32).collect(),
        }
    } else {
        WidgetFacts { page, time: "21:04".into(), date: orbiters_i18n::tr!("{weekday} {date}", weekday = "Thu", date = "31 Dec"), ..Default::default() }
    };
    let faces = friends_faces(full);
    let facts = Facts {
        n4n0: true,
        social: SocialFacts { tile: SocialTile { signed_in: full, online: if full { 14 } else { 0 }, faces, ..Default::default() }.into(), ..Default::default() },
        vr_close: true,
        can_states: true,
        can_light: true,
        sheet: Some(sheet),
        sheet_title: if sheet == Sheet::Arrange { "Arrange All tools" } else { "All tools" }.into(),
        widgets: Some(Arc::new(widgets)),
        ..Default::default()
    };
    if !full {
        return facts;
    }
    Facts {
        music: Some(("DJ Brace - 2016 DMC Online Finals (Winning Routine)".into(), true)),
        music_times: Some((120, 364)),
        volume: Some((40, false)),
        can_copy_playing: true,
        can_drop_playing: true,
        worlds_visited: vec![visit("Palm Bay", "now", true), visit("everyone is asleep except you", "Fri 23:03 \u{b7} Friends", false), visit("Sky Dream", "Fri 22:41 \u{b7} Public", false)],
        ..facts
    }
}

/// Those on Social's live tile.
fn friends_faces(full: bool) -> Vec<(SocialKey, String, Face)> {
    let names = ["Mira", "TheLongestNameThereIs", "Ro", "Kit", "Noor"];
    names.iter().enumerate().filter(|_| full).map(|(i, n)| (SocialKey::Person(share_sheet::person_key(&format!("usr_{i}"))), n.to_string(), (String::new(), format!("usr_{i}")))).collect()
}

/// In place of the captures' names: the page nobody arranged, with the pictures the others have.
pub(super) const PICTURES: &str = "b1314";

/// The pictures its widgets have, as stand-ins in `ctx`.
pub(super) fn pictures(ctx: &egui::Context, facts: &mut Facts) -> Vec<TextureHandle> {
    let w = facts.widgets.clone().unwrap_or_else(|| Arc::new(WidgetFacts { friends: vec![tools(Sheet::All, Vec::new(), true).widgets.unwrap().friends[0].clone()], ..Default::default() }));
    let all: Vec<TextureHandle> = (0..6).map(|i| ctx.load_texture("widget", stand_in(i), TextureOptions::LINEAR)).collect();
    facts.widget_pictures = w.worlds.iter().map(|t| &t.id).chain(w.avatars.iter().map(|a| &a.id)).enumerate().map(|(i, id)| (id.clone(), all[i % 6].id())).collect();
    if !w.friends.is_empty() {
        facts.hero_captures = all[..3].iter().map(TextureHandle::id).collect();
        facts.hero_capture_names = ["Palm Bay", "Sky Dream", "After The Rain"].map(String::from).to_vec();
        facts.hero_picture = Some(all[3].id());
        facts.worlds_visited.iter_mut().zip(&all).for_each(|(visit, t)| visit.picture = Some(t.id()));
    }
    all
}

pub(super) fn widget(kind: &str, of: &str, size: Cells) -> Widget {
    let kind = all_tools::kind_of(kind).expect("a kind");
    Widget { size, ..Widget::new(kind, of) }
}

/// A page as somebody with friends, worlds and avatars would have it.
pub(super) fn rich() -> Vec<Widget> {
    vec![
        widget("friends", "", (3, 2)), widget("here", "", (2, 2)), widget("avatars", "", (3, 2)),
        widget("playing", "", (3, 2)), widget("world", "wrld_0", (2, 2)), widget("clock", "", (2, 1)), widget("walk", "", (1, 1)), widget("friend", "usr_0", (2, 1)), widget("light", "", (1, 1)),
        widget("worlds", "", (3, 2)), widget("automation", "1", (2, 1)), widget("friend", "usr_1", (2, 1)), widget("gun", "", (1, 1)), widget("states", "", (1, 1)), widget("settings", "", (1, 1)), widget("vr", "", (2, 1)),
    ]
}

/// Every kind in every size it has, in as many pages as that takes.
fn every_size() -> Vec<Vec<Widget>> {
    let mut pages: Vec<Vec<Widget>> = vec![Vec::new()];
    for kind in &all_tools::KINDS {
        let of = match kind.id { "friend" => "usr_1", "world" => "wrld_1", "automation" => "1", _ => "" };
        for size in kind.sizes {
            let one = widget(kind.id, of, *size);
            let mut with = pages.last().cloned().unwrap_or_default();
            with.push(one.clone());
            if all_tools::high(&with) > 6.0 * 95.0 {
                pages.push(vec![one]);
            } else if let Some(last) = pages.last_mut() {
                *last = with;
            }
        }
    }
    pages
}

/// `--only b1314-tools`: pages somebody made, every size of every widget, what they show when there is nothing, and the page being arranged.
pub(super) fn tools_shots(out: &Path, scenarios: &[Scenario]) -> anyhow::Result<()> {
    use Do::*;
    widgets::watch_controls();
    let snapshot = base(scenarios).context("no scene b1252-lane")?;
    let px = menus::page_px();
    for language in [Language::En, Language::De, Language::Ja] {
        orbiters_i18n::in_language(language, || -> anyhow::Result<()> {
            let tag = language.tag();
            menus::quick_menu_with(out, &format!("b1314-tools-rich-{tag}"), &tools(Sheet::All, rich(), true), 0, None, None)?;
            for (full, name) in [(true, "sizes"), (false, "nothing")] {
                for (i, page) in every_size().into_iter().enumerate() {
                    menus::quick_menu_with(out, &format!("b1314-tools-{name}-{tag}-{i}"), &tools(Sheet::All, page, full), 0, None, None)?;
                }
            }
            Ok(())
        })?;
    }
    // Nobody arranged it, in a headset and on a screen, and the pencil on each.
    for desktop in [false, true] {
        let on = if desktop { "screen" } else { "headset" };
        menus::quick_menu_with(out, &format!("b1314-tools-usual-{on}"), &Facts { widgets: None, desktop, hero_capture_names: vec![PICTURES.into()], ..tools(Sheet::All, Vec::new(), true) }, 0, None, None)?;
    }
    walk(out, "tools-screen", &snapshot, px, vec![Wait(40), Shot("1-page"), On("YouTube", 0.0, 0.0), Down, To(40.0, 20.0), Wait(4), To(60.0, 60.0), Wait(40), Up, Wait(40), Shot("2-changed")])?;
    walk(out, "tools", &snapshot, px, vec![
        Wait(40), Shot("1-page"),
        On("Social", 0.0, 0.0), Press, Wait(30), Shot("2-chosen"),
        On("Fast walk", 0.0, 0.0), Down, To(-8.0, -20.0), Wait(4), To(-60.0, -100.0), Wait(4), To(-100.0, -120.0), Wait(40), Shot("3-carried"), Up, Wait(40), Shot("4-put"),
        On("Friends online", 0.0, 0.0), Press, Wait(40), Shot("5-added"),
        On("Large", 0.0, 0.0), Press, Wait(40), Shot("6-large"),
        On("People", 0.0, 0.0), Press, Wait(40), Shot("7-people"),
        On("Mira", 0.0, 0.0), Down, To(-60.0, 10.0), Wait(4), To(-300.0, -60.0), Wait(40), Shot("8-from-the-list"), Up, Wait(40), Shot("9-there"),
        On("YouTube", 0.0, 0.0), Down, To(40.0, 20.0), Wait(4), On("People", 0.0, 140.0), Wait(40), Shot("10-off-the-page"), Up, Wait(40), Shot("11-off"),
        On("Worlds", 0.0, 0.0), Press, Wait(40), Shot("12-worlds"),
    ])?;
    orbiters_i18n::in_language(Language::De, || walk(out, "tools-de", &snapshot, px, vec![Wait(40), On(tr("Fast walk"), 0.0, 0.0), Press, Wait(30), Shot("chosen"), On(tr("People"), 0.0, 0.0), Press, Wait(40), Shot("people")]))?;
    orbiters_i18n::in_language(Language::Ja, || walk(out, "tools-ja", &snapshot, px, vec![Wait(40), On(tr("Fast walk"), 0.0, 0.0), Press, Wait(30), Shot("chosen")]))
}

/// `--only b1332-free-space-arranging` (batch 1332): Free space in the list to add from, put on the page, and made smaller, in a headset and on a screen.
pub(super) fn free_space_shots(out: &Path, scenarios: &[Scenario]) -> anyhow::Result<()> {
    use Do::*;
    widgets::watch_controls();
    let snapshot = base(scenarios).context("no scene b1252-lane")?;
    for tag in ["tools-free-space", "tools-free-space-screen"] {
        walk(out, tag, &snapshot, menus::page_px(), vec![
            Wait(40), On("Tools", 0.0, 0.0), Press, Wait(40), Shot("1-list"),
            On("Free space", 0.0, 0.0), Press, Wait(40), Shot("2-added"),
            On("Small", 0.0, 0.0), Press, Wait(40), Shot("3-small"),
        ])?;
    }
    Ok(())
}

fn walk(out: &Path, tag: &str, snapshot: &crate::state::Snapshot, px: [u32; 2], steps: Vec<Do>) -> anyhow::Result<()> {
    let ppp = px[0] as f32 / 1024.0;
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl = Controller::new(snapshot.settings.clone());
    let sc = Scenario { name: "b1314-home", page: Page::Home, snapshot: snapshot.clone(), frames: 0, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None };
    vrchat_kept::member(&ctl, &sc);
    ctl.set_snapshot(snapshot.clone());
    let backend: Ctl = std::sync::Arc::new(Local::new(ctl.clone()));
    let mut tab = Tab::of(px, ppp);
    b1252_home::people(&ctx, tab.home_mut());
    groups::stand_in(&ctx, tab.home_mut(), snapshot);
    let mut map = tag.starts_with("tools").then(|| ToolsMap::new(snapshot));
    let mut facts = Facts { desktop: tag.ends_with("screen"), free_space_bytes: if tag.contains("free-space") { 11_600_000_000 } else { 0 }, ..tools(Sheet::Arrange, Vec::new(), true) };
    let _pictures = pictures(&ctx, &mut facts);
    let mut sw = orbiters_ui::software::Software::new(px[0], px[1]);
    let (mut f, mut at) = (0u32, pos2(1.0, 1.0));
    let mut frame = |f: &mut u32, tab: &mut Tab, sw: &mut orbiters_ui::software::Software, events: Vec<Event>, shot: Option<&str>| -> anyhow::Result<()> {
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(px[0] as f32, px[1] as f32) / ppp)), time: Some(*f as f64 / 60.0), events, ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(ppp), focused: Some(true), ..Default::default() });
        *f += 1;
        let snap = backend.view();
        let mut full = ctx.run_ui(input, |ui| match map.as_mut() {
            Some(map) => drop(tab.dressed(&snap, || map.show(ui, &backend, &facts))),
            None => tab.show(ui, &snap, &backend),
        });
        facts.can_undo = map.as_ref().is_some_and(ToolsMap::can_undo);
        sw.set_textures(&mut full.textures_delta);
        if let Some(name) = shot {
            let prims = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
            let image = sw.paint(&prims, full.pixels_per_point, orbiters_ui::theme::ink_950()).to_vec();
            if tag.starts_with("tools") {
                menus::quick_menu_with(out, &format!("b1314-{tag}-map-{name}"), &facts, 0, None, Some(&image))?;
                sw.free_textures(&mut full.textures_delta);
                return Ok(());
            }
            let path = out.join(format!("b1314-home{tag}-{name}.png"));
            save_png(&path, &egui::ColorImage::from_rgba_premultiplied([px[0] as usize, px[1] as usize], &image))?;
            println!("{}", path.display());
        }
        sw.free_textures(&mut full.textures_delta);
        Ok(())
    };
    let button = |pos: Pos2, pressed: bool| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    for step in steps {
        let mut go = |events: Vec<Event>, shot: Option<&str>| frame(&mut f, &mut tab, &mut sw, events, shot);
        match step {
            Do::Wait(n) => (0..n).try_for_each(|_| go(vec![], None))?,
            Do::On(label, x, y) => {
                at = widgets::control(&ctx, label).with_context(|| format!("nothing called {label:?} is there"))?.0.center() + vec2(x, y);
                (0..3).try_for_each(|_| go(vec![Event::PointerMoved(at)], None))?;
            }
            Do::To(x, y) => {
                let from = at;
                at += vec2(x, y);
                (1..=6).try_for_each(|n| go(vec![Event::PointerMoved(from + (at - from) * (n as f32 / 6.0))], None))?;
            }
            Do::Down => go(vec![button(at, true)], None)?,
            Do::Up => go(vec![button(at, false)], None)?,
            Do::Press => {
                go(vec![button(at, true)], None)?;
                (0..3).try_for_each(|_| go(vec![], None))?;
                go(vec![button(at, false)], None)?;
            }
            Do::Key(key) => (0..2).try_for_each(|n| go(vec![Event::Key { key, physical_key: None, pressed: n == 0, repeat: false, modifiers: Default::default() }], None))?,
            Do::Board(panels) => ctl.patch_settings(&serde_json::json!({ "home": { "panels": panels } })),
            Do::Listens(on) => {
                let mut now = snapshot.clone();
                now.n4n0.listening = on;
                ctl.set_snapshot(now);
            }
            Do::Scroll(by) => {
                at = pos2(300.0, 400.0);
                go(vec![Event::PointerMoved(at)], None)?;
                go(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -by), phase: egui::TouchPhase::Move, modifiers: Default::default(), source: egui::MouseWheelSource::Wheel }], None)?;
            }
            Do::Shot(name) => go(vec![], Some(name))?,
        }
    }
    Ok(())
}
