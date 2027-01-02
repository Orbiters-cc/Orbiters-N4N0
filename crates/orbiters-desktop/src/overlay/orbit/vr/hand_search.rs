//! Looking for a video in the hand player's own frame (batch 1235, row 18): N4N0's YouTube search as its menu has it (what is typed, its suggestions,
//! its results and their pictures, from the same host), laid for this frame, with what plays going on small beside it. The general menu stays closed.
//!
//! A press on the small video, or Back, puts the page away; a press on a result plays it here.

use super::super::panels::look::{self, Tiles as _};
use crate::menu_host::MenuHost;
use crate::overlay::floating::laser::Laser;
use crate::overlay::floating::space::{self, Quad};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind};
use orbiters_i18n::tr;
use orbiters_n4n0_core::menu::layout::{self, Content, Look};
use orbiters_n4n0_core::menu::{Menu, Page, Target, RESULTS_PER_PAGE};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};
use std::time::{Duration, Instant};

/// The page, over the whole of the player's frame (16:9).
pub const PX: [u32; 2] = [1024, 576];
/// What plays, small at the right under the search, and the button under it.
const SMALL: Rect = Rect { min: Pos2 { x: 712.0, y: 96.0 }, max: Pos2 { x: 992.0, y: 253.5 } };
const RETURN: Rect = Rect { min: Pos2 { x: 712.0, y: 264.0 }, max: Pos2 { x: 992.0, y: 308.0 } };
/// Where the rows end beside it, and without it.
const ROWS_END: [f32; 2] = [696.0, 992.0];
/// Backspace held goes on after the first, then this often.
const HELD: [Duration; 2] = [Duration::from_millis(450), Duration::from_millis(70)];
/// The caret and what is waited for are drawn again at least this often.
const PAINT_EVERY: Duration = Duration::from_millis(500);

/// What is under a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// The small video, or the button under it.
    Video,
    /// A result: it plays.
    Play(u8),
    /// One of the menu's own.
    Menu(Target),
}

/// What the page asks of the player.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Close,
    Play { id: String, title: String },
}

fn of(r: layout::Rect) -> Rect {
    Rect::from_min_size(pos2(r.x as f32, r.y as f32), vec2(r.w as f32, r.h as f32))
}

fn row(i: usize, small: bool) -> Rect {
    Rect::from_min_max(pos2(32.0, 96.0 + i as f32 * 92.0), pos2(ROWS_END[usize::from(!small)], 180.0 + i as f32 * 92.0))
}

fn suggestion(i: u8, small: bool) -> Rect {
    Rect::from_min_max(pos2(32.0, 96.0 + f32::from(i) * 44.0), pos2(ROWS_END[usize::from(!small)], 136.0 + f32::from(i) * 44.0))
}

/// What is at `p` of the page. `small`: what plays is shown beside the rows.
pub fn at(menu: &Menu, small: bool, p: Pos2) -> Option<At> {
    if small && (SMALL.contains(p) || RETURN.contains(p)) {
        return Some(At::Video);
    }
    if menu.page == Page::Results {
        if let Some(i) = (0..menu.page_results().len().min(RESULTS_PER_PAGE)).find(|i| row(*i, small).contains(p)) {
            return Some(At::Play(i as u8));
        }
    }
    let shown = layout::shown(menu);
    shown.elements.iter().rev().filter(|e| own(e.target) && layout::state(menu, e).pointable()).find(|e| match e.target {
        Target::Suggestion(i) => suggestion(i, small).contains(p),
        _ => of(e.rect).expand(3.0).contains(p),
    }).map(|e| At::Menu(e.target))
}

/// The menu's own targets this page keeps: a result is played here, not copied nor dropped in the world.
fn own(target: Target) -> bool {
    !matches!(target, Target::Copy(_) | Target::Drop(_) | Target::TakeBack)
}

/// A press on `at`: what the player does, or what the menu is told.
pub fn pressed(menu: &Menu, at: At) -> Result<Ask, Target> {
    match at {
        At::Video => Ok(Ask::Close),
        At::Play(i) => menu.page_results().get(usize::from(i)).map(|v| Ask::Play { id: v.id.clone(), title: v.title.clone() }).ok_or(Target::Field),
        // From the results back to what was typed; from there back to the video.
        At::Menu(Target::Back) if menu.page != Page::Results => Ok(Ask::Close),
        At::Menu(target) => Err(target),
    }
}

/// The page. `still`: a stand-in for what plays (the screenshots); in a headset it is a picture of its own over [`SMALL`].
pub fn paint(p: &Painter, menu: &Menu, small: bool, hover: Option<At>, down: bool, picture: &dyn Fn(&str) -> Option<egui::TextureId>, still: Option<egui::TextureId>) {
    let page = Rect::from_min_size(Pos2::ZERO, vec2(PX[0] as f32, PX[1] as f32));
    p.rect_filled(page, CornerRadius::ZERO, look::opaque());
    let fill = |at: At| if hover != Some(at) { look::tile() } else if down { look::tile_down() } else { look::tile_hover() };
    let results = menu.page == Page::Results;
    for e in layout::shown(menu).elements.iter().filter(|e| own(e.target)) {
        let state = layout::state(menu, e);
        if state.hidden {
            continue;
        }
        let at = At::Menu(e.target);
        let r = of(e.rect);
        let ink = if state.unavailable { theme::alpha(look::label(), 0.35) } else { look::label() };
        match e.target {
            Target::Back | Target::Previous | Target::Next => {
                p.circle_filled(r.center(), r.width() / 2.0, fill(at));
                let icon = match e.target { Target::Back => icons::ARROW_LEFT, Target::Previous => icons::CARET_LEFT, _ => icons::CARET_RIGHT };
                widgets::icon(p, r.center(), icon, 26.0, ink);
            }
            Target::Field => {
                p.tile_filled(r, look::radius(16.0), look::tile());
                p.rect_stroke(r.shrink(1.0), look::radius(15.0), Stroke::new(2.0, look::accent()), StrokeKind::Inside);
                widgets::icon(p, pos2(r.left() + 32.0, r.center().y), icons::MAGNIFYING_GLASS, 24.0, look::muted());
                super::super::panels::draw_field_text(p, r.left() + 60.0, r.center().y, r.width() - 80.0, &menu.query, tr("Search YouTube"), menu.query_cursor, look::font(23.0, weight::REGULAR), look::label(), look::muted(), look::accent(), true);
            }
            Target::Suggestion(i) => {
                let r = suggestion(i, small);
                p.tile_filled(r, look::radius(12.0), fill(at));
                let words = menu.shown_suggestions().nth(usize::from(i)).unwrap_or_default();
                let (words, font) = super::super::panels::fitted(p, words, 20.0, weight::MEDIUM, r.width() - 32.0, 14.0);
                p.text(pos2(r.left() + 16.0, r.center().y), Align2::LEFT_CENTER, words, font, look::label());
            }
            _ => key(p, e, r, menu, fill(at), ink),
        }
    }
    if results {
        // What was looked for, or what is the matter, in the head's row.
        let title = layout::text(menu, Content::ResultsTitle);
        let (title, font) = super::super::panels::fitted(p, &title, 24.0, weight::SEMIBOLD, 640.0, 16.0);
        p.text(pos2(106.0, 52.0), Align2::LEFT_CENTER, title, font, look::label());
        if !menu.page_results().is_empty() {
            p.text(pos2(900.0, 52.0), Align2::CENTER_CENTER, layout::text(menu, Content::PageLabel), look::font(19.0, weight::MEDIUM), look::muted());
        }
        for (i, video) in menu.page_results().iter().enumerate() {
            result(p, row(i, small), video, picture(&video.id), hover == Some(At::Play(i as u8)), down);
        }
        if menu.loading() && menu.page_results().is_empty() {
            for i in 0..RESULTS_PER_PAGE {
                p.tile_filled(row(i, small), look::radius(16.0), theme::alpha(look::tile(), 0.5));
            }
        }
    }
    if small {
        let lit = hover == Some(At::Video);
        p.tile_filled(SMALL, look::radius(14.0), Color32::BLACK);
        if let Some(id) = still {
            look::tile_texture(p, SMALL, look::radius(14.0), id, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        p.tile_filled(RETURN, look::radius(14.0), if lit && down { look::tile_down() } else if lit { theme::alpha(look::accent(), 0.3) } else { look::tile() });
        let (words, font) = super::super::panels::fitted(p, tr("Back to the video"), 19.0, weight::SEMIBOLD, RETURN.width() - 64.0, 13.0);
        let wide = p.layout_no_wrap(words.clone(), font.clone(), look::label()).size().x;
        let left = RETURN.center().x - (wide + 30.0) / 2.0;
        widgets::icon(p, pos2(left + 10.0, RETURN.center().y), icons::CORNERS_OUT, 20.0, look::label());
        p.text(pos2(left + 30.0, RETURN.center().y), Align2::LEFT_CENTER, words, font, look::label());
    }
}

fn key(p: &Painter, e: &layout::Element, r: Rect, menu: &Menu, fill: Color32, ink: Color32) {
    let accent = e.look == Look::Accent;
    p.tile_filled(r, look::radius(13.0), if accent { look::accent() } else { fill });
    let ink = if accent { look::on_accent() } else { ink };
    let words = |words: &str| {
        let (words, font) = super::super::panels::fitted(p, words, 20.0, weight::SEMIBOLD, r.width() - 16.0, 12.0);
        p.text(r.center(), Align2::CENTER_CENTER, words, font, ink);
    };
    match e.target {
        Target::Key(c) => {
            p.text(r.center(), Align2::CENTER_CENTER, c.to_string(), look::font(24.0, weight::MEDIUM), ink);
        }
        Target::Space => {
            p.line_segment([pos2(r.center().x - 34.0, r.center().y + 7.0), pos2(r.center().x + 34.0, r.center().y + 7.0)], Stroke::new(2.5, ink));
        }
        Target::Backspace => widgets::icon(p, r.center(), icons::BACKSPACE, 26.0, ink),
        Target::Symbols => words("?123"), // i18n: not shown (a key's own sign, the same in every language)
        Target::Letters => words("ABC"),
        Target::Search => widgets::icon(p, r.center(), icons::MAGNIFYING_GLASS, 26.0, ink),
        _ => words(&layout::text(menu, Content::Query)),
    }
}

fn result(p: &Painter, r: Rect, video: &orbiters_n4n0_core::youtube::Video, picture: Option<egui::TextureId>, lit: bool, down: bool) {
    p.tile_filled(r, look::radius(16.0), if lit && down { look::tile_down() } else if lit { look::tile_hover() } else { look::tile() });
    let thumb = Rect::from_min_size(pos2(r.left() + 6.0, r.top() + 6.0), vec2(128.0, 72.0));
    match picture {
        Some(id) => look::tile_texture(p, thumb, look::radius(11.0), id, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE),
        None => p.tile_filled(thumb, look::radius(11.0), look::opaque()),
    }
    let button = Rect::from_center_size(pos2(r.right() - 38.0, r.center().y), vec2(48.0, 48.0));
    p.circle_filled(button.center(), 24.0, if lit { look::accent() } else { theme::alpha(look::accent(), 0.25) });
    widgets::icon_fill(p, button.center(), icons::PLAY, 22.0, if lit { look::on_accent() } else { look::accent() });
    let left = thumb.right() + 16.0;
    let room = button.left() - 14.0 - left;
    let font = look::font(18.5, weight::SEMIBOLD);
    let galley = p.layout_job(egui::text::LayoutJob {
        wrap: egui::text::TextWrapping { max_width: room, max_rows: 2, ..Default::default() },
        ..egui::text::LayoutJob::simple(video.title.clone(), font, look::label(), room)
    });
    let meta = [Some(video.channel.as_str()).filter(|c| !c.is_empty()), if video.live { Some(tr("Live")) } else { video.duration.as_deref() }].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let (meta, meta_font) = super::super::panels::fitted(p, &meta, 15.0, weight::MEDIUM, room, 12.0);
    let tall = galley.size().y + 20.0;
    let top = r.center().y - tall / 2.0 - 1.0;
    let under = top + galley.size().y + 10.0;
    p.galley(pos2(left, top), galley, look::label());
    p.text(pos2(left, under), Align2::LEFT_CENTER, meta, meta_font, look::muted());
}

type Drawn = (Option<At>, bool, bool, orbiters_i18n::Language);

/// The page over the player's screen, what plays small on it, and who points at it.
pub(super) struct Search {
    host: MenuHost,
    canvas: crate::overlay::Canvas,
    page: Option<vr::OverlayHandle>,
    small: Option<vr::OverlayHandle>,
    shown: [bool; 2],
    drawn: Option<(Drawn, Instant)>,
    pub(super) frame: u64,
    /// Put away at the next turn, once the video under it is on its newest picture again.
    pub(super) ends: bool,
    touch: [super::hand_controls::Touch; 2],
    closed_was: [bool; 2],
    erasing: Option<Instant>,
}

/// What plays, as the page shows it: its picture and its number.
pub(super) struct Playing<'a> {
    pub rgba: &'a [u8],
    pub size: [u32; 2],
    pub serial: u64,
}

impl Search {
    pub(super) fn open(snap: &crate::state::Snapshot) -> Self {
        let canvas = crate::overlay::Canvas::new(PX[0], PX[1]);
        let mut host = MenuHost::new(canvas.ctx().clone());
        host.open(snap);
        let _ = host.press(Target::YouTube);
        Self { host, canvas, page: None, small: None, shown: [false; 2], drawn: None, frame: 0, ends: false, touch: Default::default(), closed_was: [true; 2], erasing: None }
    }

    /// Over the player now.
    pub(super) fn up(&self) -> bool {
        self.shown[0]
    }

    pub(super) fn hide(&mut self, overlay: &vr::Overlay) {
        for (handle, shown) in [self.page, self.small].into_iter().zip(&mut self.shown) {
            if let Some(h) = handle.filter(|_| std::mem::take(shown)) {
                let _ = overlay.hide(h);
            }
        }
    }

    pub(super) fn destroy(&self, overlay: &vr::Overlay) {
        for h in [self.page, self.small].into_iter().flatten() {
            let _ = overlay.destroy(h);
        }
    }

    /// The VR sandbox's inlet: `type <words>` (searched), `result <n>`, `back`, as its keys and rows are pressed.
    pub(super) fn sandbox_ask(&mut self, words: &str, snap: &crate::state::Snapshot, backend: &crate::backend::Ctl) -> Option<Ask> {
        let (what, rest) = words.split_once(' ').unwrap_or((words, ""));
        let effects = match what {
            "type" => self.host.menu.search_for(rest),
            "result" => return pressed(&self.host.menu, At::Play(rest.parse().ok()?)).ok(),
            "back" => match pressed(&self.host.menu, At::Menu(Target::Back)) {
                Ok(ask) => return Some(ask),
                Err(target) => self.host.press(target),
            },
            _ => return None,
        };
        let _ = self.host.effects(effects, snap, backend);
        self.host.dirty = true;
        None
    }

    /// A turn over the screen `placed`, `width` wide (none: not shown now, what was typed stays).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn turn(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, sort: u32, placed: Option<Matrix34>, width: f32, playing: Option<Playing>,
                       small: bool, poses: &[vr::Pose; vr::MAX_DEVICES], devices: [Option<u32>; 2]) -> (Option<Ask>, [Option<Laser>; 2]) {
        let effects = self.host.poll();
        let _ = self.host.effects(effects, cx.snap, cx.backend);
        let Some(placed) = placed else {
            cx.actions.set_player_block([false; 2]);
            self.hide(cx.overlay);
            return (None, [None, None]);
        };
        let now = Instant::now();
        let scale = width / PX[0] as f32;
        let pose = space::offset(&placed, [0.0, 0.0, 0.004]);
        let quad = Quad { transform: pose, width, height: scale * PX[1] as f32 };
        let lasers = cx.actions.lasers(cx.steamvr, 0.0);
        let mut on: [Option<Option<At>>; 2] = [None; 2];
        let mut touching = [false; 2];
        let mut ends: [Option<(space::V3, Matrix34)>; 2] = [None; 2];
        for hand in 0..2 {
            let Some(tip) = lasers[hand] else { continue };
            let (origin, direction) = space::ray(&tip);
            let in_view = |hit: &space::Hit| poses[0].pose_is_valid && crate::overlay::actions::hit_in_view(cx.steamvr, &poses[0].device_to_absolute, hit.point);
            let (under, away) = quad.nearest(space::position(&tip));
            touching[hand] = self.touch[hand].turn(away);
            let hit = if away <= super::hand_controls::NEAR_M { Some(under) } else { quad.hit(origin, direction, 0.0) };
            if let Some(hit) = hit.filter(in_view) {
                on[hand] = Some(at(&self.host.menu, small, pos2(hit.uv[0] * PX[0] as f32, hit.uv[1] * PX[1] as f32)));
                ends[hand] = Some((hit.point, pose));
            }
        }
        let triggers = cx.actions.orbit_triggers(cx.steamvr, cx.actions.blocked_active());
        let closed: [bool; 2] = std::array::from_fn(|h| triggers[h] || touching[h]);
        let mut ask = None;
        for h in 0..2 {
            let Some(Some(what)) = on[h] else { continue };
            let edge = self.shown[0] && closed[h] && !self.closed_was[h] && (touching[h] || cx.actions.blocked_active()[h]);
            let again = what == At::Menu(Target::Backspace) && closed[h] && self.erasing.is_some_and(|t| now >= t);
            if !edge && !again {
                continue;
            }
            match pressed(&self.host.menu, what) {
                Ok(asked) => ask = Some(asked),
                Err(target) => {
                    let effects = self.host.press(target);
                    let _ = self.host.effects(effects, cx.snap, cx.backend);
                    self.erasing = (target == Target::Backspace).then(|| now + HELD[usize::from(again)]);
                }
            }
        }
        if !(0..2).any(|h| closed[h] && on[h] == Some(Some(At::Menu(Target::Backspace)))) {
            self.erasing = None;
        }
        self.closed_was = closed;
        let hover = on.iter().flatten().flatten().next().copied();
        let down = (0..2).any(|h| closed[h] && on[h].flatten().is_some());
        if self.page.is_none() {
            let Ok(h) = crate::overlay::slots::create(cx.overlay, &format!("{key}.hand-player-search"), "Orbiters hand player's search") else { return (Some(Ask::Close), [None, None]) }; // i18n: not shown (a name for SteamVR)
            let _ = cx.overlay.set_flag(h, overlay_flag::IS_PREMULTIPLIED, true);
            let _ = cx.overlay.set_sort_order(h, sort);
            self.page = Some(h);
        }
        let Some(page) = self.page else { return (None, [None, None]) };
        if cx.overlay.set_width_in_meters(page, width).is_err() || cx.overlay.set_transform_absolute(page, &pose).is_err() {
            self.hide(cx.overlay);
            return (None, [None, None]);
        }
        let drawn: Drawn = (hover, down, small, orbiters_i18n::language());
        if std::mem::take(&mut self.host.dirty) || self.drawn.is_none_or(|(was, when)| was != drawn || now.duration_since(when) >= PAINT_EVERY) {
            let host = &self.host;
            let picture = |id: &str| host.picture(id, false);
            let pixels = self.canvas.paint(0.0, |p| paint(p, &host.menu, small, hover, down, &picture, None));
            cx.presenter.show(cx.overlay, page, pixels, PX[0], PX[1]);
            self.drawn = Some((drawn, now));
        }
        if !self.shown[0] {
            self.shown[0] = cx.overlay.show(page).is_ok();
        }
        self.video(cx, key, sort, &pose, scale, small, playing);
        let active = cx.actions.blocked_active();
        cx.actions.set_player_block(std::array::from_fn(|h| self.shown[0] && on[h].is_some() && (!triggers[h] || active[h])));
        let head = space::position(&poses[0].device_to_absolute);
        let beams = std::array::from_fn(|h| {
            let ((end, surface), device) = ends[h].zip(devices[h])?;
            Some(Laser { device, finger: None, grip: poses[device as usize].device_to_absolute, tip: lasers[h]?, eyes: head, end, surface, pressed: triggers[h] })
        });
        (ask, beams)
    }

    /// What plays, small, on a picture of its own: nothing of the page is painted again for it.
    fn video(&mut self, cx: &mut super::Cx<'_, '_>, key: &str, sort: u32, page: &Matrix34, scale: f32, small: bool, playing: Option<Playing>) {
        if !small {
            if let Some(h) = self.small.filter(|_| std::mem::take(&mut self.shown[1])) {
                let _ = cx.overlay.hide(h);
            }
            return;
        }
        if self.small.is_none() {
            let Ok(h) = crate::overlay::slots::create(cx.overlay, &format!("{key}.hand-player-small"), "Orbiters hand player, small") else { return }; // i18n: not shown (a name for SteamVR)
            let _ = cx.overlay.set_sort_order(h, sort + 1);
            self.small = Some(h);
        }
        let Some(h) = self.small else { return };
        let middle = SMALL.center() - vec2(PX[0] as f32 / 2.0, PX[1] as f32 / 2.0).to_pos2().to_vec2();
        let inset = SMALL.width() - 12.0;
        let _ = cx.overlay.set_width_in_meters(h, inset * scale);
        if cx.overlay.set_transform_absolute(h, &space::offset(page, [middle.x * scale, -middle.y * scale, 0.003])).is_err() {
            return;
        }
        if let Some(p) = playing.filter(|p| cx.presenter.show_part(cx.overlay, h, p.rgba, p.size[0], p.size[1], [0, 0, p.size[0], p.size[1]])) {
            self.frame = p.serial;
        }
        if !self.shown[1] && self.frame > 0 {
            self.shown[1] = cx.overlay.show(h).is_ok();
        }
    }
}

/// A menu on what the pages show, for the pictures of them: `typed` and its suggestions, then its results if `results`.
pub fn sample(typed: &str, suggestions: &[&str], results: &[(&str, &str, &str)]) -> Menu {
    use orbiters_n4n0_core::menu::Effect;
    let mut menu = Menu::new(orbiters_n4n0_core::menu::KeyboardLayout::Qwerty, 5, orbiters_n4n0_core::menu::PhotoLength::Standard);
    menu.open();
    let _ = menu.press(Target::YouTube);
    let id = menu.type_text(typed).into_iter().find_map(|e| match e { Effect::Suggest { id, .. } => Some(id), _ => None });
    if let Some(id) = id {
        menu.suggestions_arrived(id, typed, suggestions.iter().map(|s| s.to_string()).collect());
    }
    if !results.is_empty() {
        let id = menu.press(Target::Search).into_iter().find_map(|e| match e { Effect::Search { id, .. } => Some(id), _ => None });
        let videos = results.iter().enumerate().map(|(i, (title, channel, duration))| orbiters_n4n0_core::youtube::Video {
            id: format!("{i:011}"), title: title.to_string(), channel: channel.to_string(), duration: (!duration.is_empty()).then(|| duration.to_string()), live: duration.is_empty(),
        }).collect();
        let _ = menu.results_arrived(id.unwrap_or(1), orbiters_n4n0_core::youtube::Results { videos, continuation: Some("next".into()) }, false);
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: [&str; 5] = ["rain sounds", "rain sounds for sleeping", "rain sounds 10 hours", "rain sounds and thunder", "rain sounds on a tent"];
    const FOUND: [(&str, &str, &str); 7] = [("One", "A", "3:01"), ("Two", "B", "1:04:42"), ("Three", "C", ""), ("Four", "D", "0:10"), ("Five", "E", "9:59"), ("Six", "F", "1:00"), ("Seven", "G", "2:00")];

    /// Typed key by key where each key is drawn, a suggestion taken, a result played, and both ways back: the same with the video beside it and without.
    #[test]
    fn a_video_is_found_and_played_from_the_page() {
        for small in [false, true] {
            let mut menu = sample("", &[], &[]);
            let press = |menu: &Menu, p: Pos2| {
                let what = at(menu, small, p).unwrap_or_else(|| panic!("nothing at {p:?} (small {small})"));
                pressed(menu, what)
            };
            let place = |menu: &Menu, target: Target| of(layout::shown(menu).elements.iter().find(|e| e.target == target).unwrap().rect).center();
            for c in "rain".chars() {
                let Err(target) = press(&menu, place(&menu, Target::Key(c))) else { panic!("a key") };
                let _ = menu.press(target);
            }
            assert_eq!(menu.query, "rain");
            let Err(Target::Backspace) = press(&menu, place(&menu, Target::Backspace)) else { panic!("backspace") };
            assert_eq!(press(&menu, place(&menu, Target::Back)), Ok(Ask::Close), "back to the video");
            let menu = sample("rain", &WORDS, &[]);
            assert_eq!(press(&menu, suggestion(4, small).center()), Err(Target::Suggestion(4)));
            let mut menu = sample("rain", &WORDS, &FOUND);
            assert_eq!(menu.page, Page::Results);
            assert_eq!(press(&menu, row(1, small).center()), Ok(Ask::Play { id: "00000000001".into(), title: "Two".into() }));
            assert_eq!(press(&menu, row(4, small).right_center() - vec2(30.0, 0.0)), Ok(Ask::Play { id: "00000000004".into(), title: "Five".into() }));
            let Err(next) = press(&menu, place(&menu, Target::Next)) else { panic!("next") };
            let _ = menu.press(next);
            assert_eq!(press(&menu, row(0, small).center()), Ok(Ask::Play { id: "00000000005".into(), title: "Six".into() }));
            let Err(back) = press(&menu, place(&menu, Target::Back)) else { panic!("from the results, to what was typed") };
            let _ = menu.press(back);
            assert_eq!(menu.page, Page::Search);
            if small {
                assert_eq!(press(&menu, SMALL.center()), Ok(Ask::Close));
                assert_eq!(press(&menu, RETURN.center()), Ok(Ask::Close));
            }
        }
    }

    /// Nothing lies over another thing, and all of it on the page.
    #[test]
    fn nothing_on_the_page_overlaps() {
        let page = Rect::from_min_size(Pos2::ZERO, vec2(PX[0] as f32, PX[1] as f32));
        for menu in [sample("rain", &WORDS, &[]), sample("rain", &WORDS, &FOUND)] {
            let mut rects: Vec<Rect> = layout::shown(&menu).elements.iter().filter(|e| own(e.target) && !layout::state(&menu, e).hidden).map(|e| match e.target {
                Target::Suggestion(i) => suggestion(i, true),
                _ => of(e.rect),
            }).collect();
            if menu.page == Page::Results {
                rects.extend((0..5).map(|i| row(i, true)));
            }
            rects.extend([SMALL, RETURN]);
            for (i, a) in rects.iter().enumerate() {
                assert!(page.contains_rect(*a), "{a:?}");
                for b in &rects[i + 1..] {
                    assert!(!a.shrink(0.5).intersects(b.shrink(0.5)), "{a:?} over {b:?}");
                }
            }
        }
    }
}
