//! History (REQUEST19 2: "the Video tab content to be a new page in the overlay accessible from the youtube page on a icon
//! button History"): every video the worlds' players played in VRChat, the latest first, as the window's Videos tab lists
//! them, from the same store (`orbiters_core::video_history`, which the tray service keeps from VRChat's logs). Reached from
//! YouTube's page by its round History button in the page's own head row, before what is searched: on its search, in the place
//! N4N0's menu keeps for its own Back (which the sheet's head has instead, so it is empty there), and on its results before the
//! search's field, the same place. Back (the head's, or this page's own "YouTube" in that same place) goes back.
//!
//! In the overlay's own design, not a smaller copy of the window's: one video a row across the whole page, as YouTube's
//! results are, its picture, its title on two lines, where and when it played, and the two buttons a result has: Copy link
//! (for the world's player; the row pressed does it too) and Drop in world (a card anyone can grab), both through N4N0's
//! menu's own effects, the YouTube page's way of playing a video. What the window also offers that does not belong in a
//! headset is left to it: opening a link in the computer's browser, and the bookmark lists (which the window's page alone
//! writes). One list that scrolls, only its rows in view laid and their pictures asked for (the menu's own cache).

use super::*;
use orbiters_core::video_history::{self, History, Played};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant, SystemTime};

/// Where the rows start, a row's height and the room between two, a picture's width (YouTube's 16:9), and the buttons'.
pub const TOP: f32 = 60.0;
const ROW: f32 = 116.0;
const ROW_GAP: f32 = 12.0;
const PICTURE: f32 = 184.0;
const ACTION_W: f32 = super::RESULT_ACTION_W;
/// The page's own way back, at its top left.
const BACK: Rect = Rect { min: Pos2 { x: 24.0, y: 8.0 }, max: Pos2 { x: 224.0, y: 52.0 } };
/// History's button on YouTube's results, before the search's field; on YouTube's search, the place N4N0's menu keeps for its
/// round Back, empty on the sheet (`Menu::back_on_the_sheet`), and the hover N4N0's page is given while it is pointed at.
pub const RESULTS_BUTTON: Rect = Rect { min: Pos2 { x: 24.0, y: 8.0 }, max: Pos2 { x: 68.0, y: 52.0 } };
pub const SEARCH_BUTTON: Rect = Rect { min: Pos2 { x: 32.0, y: 24.0 }, max: Pos2 { x: 88.0, y: 80.0 } };
pub const INSTALL_HIT: usize = usize::MAX - 100;
pub const ON_MENU: usize = usize::MAX;
/// How many recently watched videos are suggested on YouTube search when the query is empty.
pub const RECENT_MAX: usize = 3;
/// Hover/press sentinel for the `i`-th recently watched video suggestion (`0..RECENT_MAX`) on YouTube search.
pub const fn recent_hit(i: usize) -> usize {
    usize::MAX - 1 - i
}
/// Decodes a recent-video hover/press sentinel back to its history index (`0..RECENT_MAX`).
pub const fn recent_index(hover: usize) -> Option<usize> {
    if hover < ON_MENU && hover >= ON_MENU - RECENT_MAX {
        Some(ON_MENU - 1 - hover)
    } else {
        None
    }
}
/// How often the store's file is looked at while the page shows.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// The page's words.
pub const TITLE: &str = mark("Video history");
pub const RECENT_HEADING: &str = mark("Recently watched");
pub const OPEN_WHY: &str = mark("Every video the worlds' players played, to copy or drop again.");
pub const EMPTY_WHY: &str = mark("Videos the worlds' video players play in VRChat show up here, ready to copy or drop in a world again.");

/// Where the history is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryState {
    /// Being read.
    #[default]
    Reading,
    /// Read.
    Ready,
}

/// A row as the page shows it: its place in the history (the latest first), its title (or its link), where and when it
/// played, how many times, whether it is YouTube's, and its picture once there.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryRow {
    pub index: usize,
    /// Its link: what a press on the row copies or drops, as shown when it was pressed (the file may be read again meanwhile).
    pub url: String,
    pub title: String,
    /// The title is the link: no title was found for it.
    pub link_only: bool,
    pub meta: String,
    pub plays: u32,
    pub youtube: bool,
    pub picture: Option<TextureId>,
}

/// Copy-on-write shared list of visible history rows: O(1) clone and O(1) pointer equality on steady
/// scroll turns, while remaining transparently mutable via `DerefMut` for screenshot/test fixtures.
#[derive(Clone, Debug, Default)]
pub struct HistoryRows(Arc<Vec<HistoryRow>>);

impl HistoryRows {
    fn new(rows: Vec<HistoryRow>) -> Self {
        Self(Arc::new(rows))
    }
}

impl PartialEq for HistoryRows {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl std::ops::Deref for HistoryRows {
    type Target = Vec<HistoryRow>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for HistoryRows {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

/// What the page draws: where the history is, how many videos it has, the rows in view, the row whose link was just
/// copied, whether a card can be dropped, VRChat's logs found on this computer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryFacts {
    pub state: HistoryState,
    pub count: usize,
    pub rows: HistoryRows,
    pub copied: Option<usize>,
    pub log_found: bool,
}

/// The rows in view, scrolled this far: what is laid and whose pictures are asked for, and one more row each side.
pub fn shown(scroll: f32, count: usize) -> std::ops::Range<usize> {
    let first = ((scroll - TOP) / (ROW + ROW_GAP)).floor().max(0.0) as usize;
    let rows = (576.0 / (ROW + ROW_GAP)).ceil() as usize + 2;
    first.saturating_sub(1).min(count)..(first + rows).min(count)
}

/// Where row `index` lies, scrolled this far.
fn row_rect(index: usize, scroll: f32) -> Rect {
    r(24.0, TOP + 4.0 + index as f32 * (ROW + ROW_GAP) - scroll, 1024.0 - 48.0, ROW)
}

/// How far the list scrolls.
pub fn max_scroll(facts: &Facts) -> f32 {
    (TOP + 4.0 + facts.history.count as f32 * (ROW + ROW_GAP) + 8.0 - 576.0).max(0.0)
}

/// Where the list may come to rest: each row's top.
pub fn row_tops(facts: &Facts) -> impl Iterator<Item = f32> {
    (0..facts.history.count).map(|i| i as f32 * (ROW + ROW_GAP))
}

/// What can be pressed: the way back, then each row in view with its two buttons on it.
pub fn items(facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    for row in facts.history.rows.iter() {
        let rect = row_rect(row.index, facts.gallery_scroll);
        if rect.bottom() < TOP || rect.top() >= 576.0 {
            continue;
        }
        out.push(Item { action: Action::HistoryCopy(row.index), rect, look: Look::HistoryRow(row.index) });
        // YouTube's results' toolbar (batch 1214): Copy link, Play on hand player (YouTube's videos), Drop in world (none on an avatar
        // known without N4N0).
        let play = facts.offers_hand_player() && row.youtube && video_history::youtube_id(&row.url).is_some();
        let [copy, play, drop] = toolbar(rect, play, facts.drop_why.visible() && facts.before.is_none());
        out.extend(copy.map(|rect| Item { action: Action::HistoryCopy(row.index), rect, look: Look::HistoryCopy(row.index) }));
        out.extend(play.map(|rect| Item { action: Action::HistoryPlay(row.index), rect, look: Look::HistoryPlay(row.index) }));
        out.extend(drop.map(|rect| Item { action: Action::HistoryDrop(row.index), rect, look: Look::HistoryDrop(row.index) }));
    }
    out.push(Item { action: Action::Back, rect: BACK, look: Look::HistoryBack });
    out
}

/// The page under its items: its name and how many, or why there is nothing.
pub fn draw_page(p: &Painter, facts: &Facts) {
    let h = &facts.history;
    let x = BACK.right() + 18.0;
    text(p, pos2(x, BACK.center().y - 10.0), Align2::LEFT_CENTER, tr(TITLE), 21.0, weight::BOLD, look::label());
    let sub = match h.state {
        HistoryState::Reading => tr("Reading VRChat's logs…").to_string(),
        HistoryState::Ready if h.count == 0 => tr(OPEN_WHY).to_string(),
        HistoryState::Ready => orbiters_i18n::fill(
            &orbiters_i18n::tr_n("{total} video played in worlds, from VRChat's logs", "{total} videos played in worlds, from VRChat's logs", h.count as u64),
            &[("total", &orbiters_ui::format::integer(h.count as f64))],
        ),
    };
    let font = look::font(15.0, weight::MEDIUM);
    paint_fit(p, pos2(x, BACK.center().y + 11.0), Align2::LEFT_CENTER, &sub, font, 1000.0 - x, look::muted());
    if h.count > 0 {
        return;
    }
    let c = pos2(512.0, 300.0);
    let (icon, first, second) = match h.state {
        HistoryState::Reading => (icons::CLOCK_COUNTER_CLOCKWISE, tr("Reading VRChat's logs…"), ""),
        HistoryState::Ready if !h.log_found => (icons::FILM_STRIP, tr("VRChat was not found"), tr("Videos show up here once VRChat ran on this computer.")),
        HistoryState::Ready => (icons::FILM_STRIP, tr("No video yet"), tr(EMPTY_WHY)),
    };
    widgets::icon(p, c - vec2(0.0, 34.0), icon, 54.0, look::muted());
    text(p, c + vec2(0.0, 22.0), Align2::CENTER_CENTER, first, 22.0, weight::BOLD, look::label());
    if !second.is_empty() {
        let mut job = egui::text::LayoutJob::simple(second.to_string(), look::font(16.0, weight::MEDIUM), look::muted(), 620.0);
        job.halign = egui::Align::Center;
        let galley = p.layout_job(job);
        p.galley(pos2(c.x, c.y + 44.0), galley, look::muted());
    }
}

/// One of the page's items.
pub fn draw_item(p: &Painter, item: &Item, facts: &Facts, hovered: bool, pressed: bool) {
    let rect = item.rect;
    let list = p.with_clip_rect(Rect::from_min_max(pos2(0.0, TOP), pos2(1024.0, 576.0)));
    let row_of = |i: usize| facts.history.rows.iter().find(|row| row.index == i);
    match item.look {
        Look::HistoryBack => {
            // As YouTube's results have their search: a field-like pill, here the way back to YouTube.
            let radius = look::radius(rect.height() / 2.0);
            p.tile_filled(rect, radius, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
            p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, Color32::from_white_alpha(if hovered { 110 } else { 44 })), egui::StrokeKind::Inside);
            widgets::icon(p, pos2(rect.left() + 26.0, rect.center().y), icons::ARROW_LEFT, 22.0, look::label());
            widgets::icon(p, pos2(rect.left() + 58.0, rect.center().y), icons::YOUTUBE_LOGO, 22.0, tool_tint(Action::Page(Target::YouTube)));
            let font = look::font(18.0, weight::SEMIBOLD);
            paint_fit(p, pos2(rect.left() + 76.0, rect.center().y), Align2::LEFT_CENTER, "YouTube", font, rect.width() - 88.0, look::label());
        }
        Look::HistoryRow(i) => {
            let Some(row) = row_of(i) else { return };
            let radii = [theme::squircle(14.0); 4];
            let picture = Rect::from_min_size(rect.min + vec2(0.0, (rect.height() - PICTURE * 9.0 / 16.0) / 2.0), vec2(PICTURE, PICTURE * 9.0 / 16.0));
            match row.picture {
                Some(id) => squircle_picture(&list, picture, radii, id, cover_uv(picture.size()), if pressed { Color32::from_gray(200) } else { Color32::WHITE }),
                None => {
                    orbiters_ui::paint::fill_convex(&list, &orbiters_ui::paint::squircle_points_corners(picture, radii), |_| theme::ink_750());
                    widgets::icon(&list, picture.center(), if row.youtube { icons::YOUTUBE_LOGO } else { icons::FILM_STRIP }, 40.0, look::muted());
                }
            }
            if hovered {
                list.tile_stroke(picture.shrink(1.0), look::radius(14.0), Stroke::new(2.0, look::accent()), egui::StrokeKind::Middle);
            }
            // Played more than once: how many times, where YouTube's results have their length.
            if row.plays > 1 {
                let font = look::font(14.0, weight::SEMIBOLD);
                let words = format!("\u{d7}{}", row.plays);
                let galley = cached_galley(&list, &words, &font, look::label());
                let wide = galley.size().x;
                let chip = Rect::from_min_size(picture.right_bottom() - vec2(wide + 20.0, 32.0), vec2(wide + 12.0, 24.0));
                list.tile_filled(chip, look::radius(6.0), Color32::from_black_alpha(190));
                let pos = Align2::CENTER_CENTER.anchor_size(chip.center(), galley.size()).min;
                list.galley(pos, galley, look::label());
            }
            let left = picture.right() + 16.0;
            let room = rect.right() - ACTION_W - 20.0 - left;
            let colour = if row.link_only { look::muted() } else { look::label() };
            let title_font = look::font(18.0, weight::BOLD);
            let title = cached_wrapped_galley(&list, &row.title, &title_font, colour, room, 2, row.link_only);
            let high = title.size().y;
            let top = rect.center().y - (high + 26.0) / 2.0;
            list.galley(pos2(left, top), title, colour);
            let font = look::font(15.5, weight::MEDIUM);
            paint_fit(&list, pos2(left, top + high + 14.0), Align2::LEFT_CENTER, &row.meta, font, room, Color32::from_gray(200));
            list.line_segment([pos2(rect.left(), rect.bottom() + 6.0), pos2(rect.right(), rect.bottom() + 6.0)], Stroke::new(1.0, Color32::from_white_alpha(18)));
        }
        Look::HistoryCopy(i) => {
            // YouTube's results' Copy link: quiet in a list of many, solid when pointed at, and once copied it says so.
            let copied = facts.history.copied == Some(i);
            let radius = look::radius(rect.height() / 2.0);
            if copied || pressed || hovered {
                let fill = if copied { theme::mix(look::accent(), Color32::WHITE, 0.6) } else if pressed { theme::mix(look::accent(), Color32::BLACK, 0.25) } else { look::accent() };
                list.tile_filled(rect, radius, fill);
                paint_fitted(&list, rect.center(), Align2::CENTER_CENTER, if copied { tr("Copied") } else { tr("Copy link") }, 16.0, weight::BOLD, rect.width() - 24.0, 13.5, look::on_accent());
            } else {
                list.tile_filled(rect, radius, theme::alpha(look::accent(), 0.16));
                list.tile_stroke(rect.shrink(0.75), radius, Stroke::new(1.5, look::accent()), egui::StrokeKind::Middle);
                paint_fitted(&list, rect.center(), Align2::CENTER_CENTER, tr("Copy link"), 16.0, weight::BOLD, rect.width() - 24.0, 13.5, theme::mix(look::accent(), Color32::WHITE, 0.25));
            }
        }
        Look::HistoryPlay(_) => draw_play_action(&list, rect, facts, hovered, pressed),
        // Greyed where the avatar is known not to drop a card: pointed at, the caption says why (not known yet, as it is).
        Look::HistoryDrop(_) => draw_round_action(&list, rect, icons::HAND_DEPOSIT, false, !facts.drop_why.greyed(), hovered, pressed, tr("Drop in world")),
        _ => {}
    }
}

/// History's button: round as the menu's own Back it stands in for, the clock turning back, an outline that says it is pressable.
pub fn draw_round_button(p: &Painter, rect: Rect, hovered: bool, pressed: bool) {
    let fill = if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() };
    p.circle_filled(rect.center(), rect.width() / 2.0, fill);
    p.circle_stroke(rect.center(), rect.width() / 2.0 - 0.75, Stroke::new(1.0, Color32::from_white_alpha(if hovered { 110 } else { 44 })));
    widgets::icon(p, rect.center(), icons::CLOCK_COUNTER_CLOCKWISE, rect.width() * 0.52, look::label());
}

/// N4N0's menu on the sheet shows YouTube's search, where History has the place of the menu's own Back.
pub fn on_search(menu: &orbiters_n4n0_core::menu::Menu) -> bool {
    menu.page == orbiters_n4n0_core::menu::Page::Search && menu.back_on_the_sheet
}

/// YouTube search with nothing typed yet: show the last 3 watched videos as one-press suggestions.
pub fn show_recent(menu: &orbiters_n4n0_core::menu::Menu) -> bool {
    on_search(menu) && menu.query.trim().is_empty()
}

/// Where the `i`-th recently watched video suggestion lies on YouTube search.
/// Desktop (`hide_keyboard = true`) uses generous rows matching History; VR (`hide_keyboard = false`) uses
/// compact rows that stay completely above the on-screen keyboard (`y < 300`).
pub fn recent_row_rect(i: usize, hide_keyboard: bool) -> Rect {
    if hide_keyboard {
        r(32.0, 140.0 + i as f32 * 124.0, 960.0, 112.0)
    } else {
        r(32.0, 122.0 + i as f32 * 60.0, 960.0, 54.0)
    }
}

/// What is at `p` on N4N0's menu's page on the sheet, for History and empty-query recent suggestions:
/// [`ON_MENU`] on the History button, [`recent_hit(i)`] on one of the last 3 watched videos when the query is empty.
pub fn menu_hit(menu: &orbiters_n4n0_core::menu::Menu, hide_keyboard: bool, recent_count: usize, cacher: VideoCacher, p: Pos2) -> Option<usize> {
    if !on_search(menu) {
        return None;
    }
    if SEARCH_BUTTON.contains(p) {
        return Some(ON_MENU);
    }
    if let Some(rect) = install_rect(menu, hide_keyboard, cacher) {
        if rect.contains(p) {
            return Some(INSTALL_HIT);
        }
    }
    if show_recent(menu) {
        for i in 0..recent_count.min(RECENT_MAX) {
            if recent_row_rect(i, hide_keyboard).contains(p) {
                return Some(recent_hit(i));
            }
        }
    }
    None
}

use crate::parts::video_cacher::Status as VideoCacher;

/// "Fix video players" (batch 1218 O1, live progress in batch 1219 item 4): its words now.
fn install_words(cacher: VideoCacher) -> String {
    match cacher {
        VideoCacher::Failed(_) => tr("Try again").to_string(),
        _ => cacher.short_label(),
    }
}

/// The room of the cross that stops its download, at the button's end.
const STOP_W: f32 = 26.0;

fn install_font(hide_keyboard: bool) -> FontId {
    look::font(if hide_keyboard { 16.0 } else { 14.0 }, weight::BOLD)
}

/// Where "Fix video players" lies on YouTube search with nothing typed: right under the search field, at its right end, in the row of
/// "Recently watched" (which keeps its left end): the recent rows keep their place, above a headset's keyboard. None when VRCVideoCacher
/// is installed, or while it is checked.
pub fn install_rect(menu: &orbiters_n4n0_core::menu::Menu, hide_keyboard: bool, cacher: VideoCacher) -> Option<Rect> {
    if !show_recent(menu) || !cacher.shown() {
        return None;
    }
    let font = install_font(hide_keyboard);
    let words = install_words(cacher);
    let stop = if cacher.can_stop() { STOP_W } else { 0.0 };
    let wide = (measure(&words, &font) + if hide_keyboard { 62.0 } else { 52.0 } + stop).ceil();
    let (top, high) = if hide_keyboard { (92.0, 40.0) } else { (86.0, 32.0) };
    Some(r(992.0 - wide, top, wide, high))
}

/// The button, its live progress bar while downloading, and beside it: why a try failed or confirmation once ready.
fn draw_install(p: &Painter, rect: Rect, cacher: VideoCacher, hide_keyboard: bool, hovered: bool, pressed: bool) {
    let radius = look::radius(rect.height() / 2.0);
    let busy = cacher.in_progress();
    let ready = cacher == VideoCacher::Ready;
    let (fill, ink) = if ready {
        (theme::alpha(theme::OK, 0.22), look::label())
    } else if busy {
        (look::tile(), look::label())
    } else if pressed {
        (theme::mix(look::accent(), Color32::BLACK, 0.25), look::on_accent())
    } else if hovered {
        (look::accent(), look::on_accent())
    } else {
        (theme::alpha(look::accent(), 0.18), look::label())
    };
    p.tile_filled(rect, radius, fill);
    if let Some(frac) = cacher.fraction().filter(|f| *f > 0.0) {
        let clip = Rect::from_min_size(rect.min, vec2(rect.width() * frac, rect.height()));
        p.with_clip_rect(clip).tile_filled(rect, radius, theme::alpha(look::accent(), 0.30));
    }
    if busy {
        p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, theme::alpha(look::accent(), 0.55)), egui::StrokeKind::Inside);
    } else if ready {
        p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, theme::alpha(theme::OK, 0.65)), egui::StrokeKind::Inside);
    }
    let icon_size = if hide_keyboard { 19.0 } else { 16.0 };
    let lead = pos2(rect.left() + rect.height() / 2.0 + 2.0, rect.center().y);
    let (glyph, tint) = match cacher {
        VideoCacher::Downloading { .. } | VideoCacher::Installing | VideoCacher::InSteam => (icons::DOWNLOAD_SIMPLE, look::accent()),
        VideoCacher::Starting => (icons::PLAY, look::accent()),
        VideoCacher::Ready => (icons::CHECK_CIRCLE, theme::OK),
        VideoCacher::Failed(_) => (icons::WARNING_CIRCLE, if hovered || pressed { ink } else { theme::WARN }),
        _ => (icons::FILM_STRIP, ink),
    };
    widgets::icon(p, lead, glyph, icon_size, tint);
    let font = install_font(hide_keyboard);
    let words = install_words(cacher);
    p.text(pos2(lead.x + icon_size * 0.5 + 8.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
    if cacher.can_stop() {
        widgets::icon(p, pos2(rect.right() - rect.height() / 2.0, rect.center().y), icons::X, icon_size, if hovered || pressed { look::accent() } else { ink });
    }
    let side_note = match cacher {
        VideoCacher::Failed(f) => Some((f.says().to_string(), theme::WARN)),
        VideoCacher::InSteam => Some((cacher.detail_label(), look::muted())),
        VideoCacher::Ready => Some((tr("Starts with VRChat").to_string(), theme::OK)),
        VideoCacher::Downloading { done, total } if total > 0 => {
            let done_mb = format!("{:.1}", done as f64 / (1024.0 * 1024.0));
            let total_mb = format!("{:.1} MB", total as f64 / (1024.0 * 1024.0));
            Some((format!("{done_mb} / {total_mb}"), look::muted()))
        }
        _ => None,
    };
    if let Some((note, color)) = side_note {
        let font = look::font(if hide_keyboard { 14.0 } else { 12.5 }, weight::MEDIUM);
        let heading = measure(tr(RECENT_HEADING), &look::font(if hide_keyboard { 16.0 } else { 14.0 }, weight::SEMIBOLD));
        let room = rect.left() - 16.0 - (36.0 + heading + 20.0);
        if room > 60.0 {
            p.text(pos2(rect.left() - 12.0, rect.center().y), Align2::RIGHT_CENTER, fit(p, &note, &font, room), font, color);
        }
    }
}

/// History's button and (when nothing is typed) "Fix video players" and the last 3 watched videos over N4N0's menu's YouTube search.
#[allow(clippy::too_many_arguments)]
pub fn draw_on_menu(
    p: &Painter,
    menu: &orbiters_n4n0_core::menu::Menu,
    hide_keyboard: bool,
    recent: &[HistoryRow],
    copied: Option<usize>,
    cacher: VideoCacher,
    hover: Option<usize>,
    pressed: Option<usize>,
) {
    if !on_search(menu) {
        return;
    }
    draw_round_button(p, SEARCH_BUTTON, hover == Some(ON_MENU), pressed == Some(ON_MENU));
    if let Some(rect) = install_rect(menu, hide_keyboard, cacher) {
        draw_install(p, rect, cacher, hide_keyboard, hover == Some(INSTALL_HIT), pressed == Some(INSTALL_HIT));
    }
    if !show_recent(menu) || recent.is_empty() {
        return;
    }
    let heading_y = if hide_keyboard { 114.0 } else { 104.0 };
    let heading_size = if hide_keyboard { 16.0 } else { 14.0 };
    text(p, pos2(36.0, heading_y), Align2::LEFT_CENTER, tr(RECENT_HEADING), heading_size, weight::SEMIBOLD, look::muted());
    for (i, row) in recent.iter().take(RECENT_MAX).enumerate() {
        let rect = recent_row_rect(i, hide_keyboard);
        let id_hit = recent_hit(i);
        let is_hover = hover == Some(id_hit);
        let is_press = pressed == Some(id_hit);
        let is_copied = copied == Some(row.index);
        let radius = look::radius(if hide_keyboard { 16.0 } else { 12.0 });
        let fill = if is_press {
            look::tile_down()
        } else if is_hover {
            look::tile_hover()
        } else {
            look::tile()
        };
        p.tile_filled(rect, radius, fill);
        p.tile_stroke(
            rect.shrink(0.5),
            radius,
            Stroke::new(if is_hover { 1.5 } else { 1.0 }, if is_hover { look::accent() } else { Color32::from_white_alpha(26) }),
            egui::StrokeKind::Inside,
        );
        let pad = if hide_keyboard { 8.0 } else { 4.0 };
        let thumb_h = rect.height() - pad * 2.0;
        let thumb_w = (thumb_h * 16.0 / 9.0).round();
        let picture = Rect::from_min_size(pos2(rect.left() + pad, rect.top() + pad), vec2(thumb_w, thumb_h));
        let thumb_radii = [theme::squircle(if hide_keyboard { 12.0 } else { 8.0 }); 4];
        match row.picture {
            Some(tex) => squircle_picture(p, picture, thumb_radii, tex, cover_uv(picture.size()), if is_press { Color32::from_gray(200) } else { Color32::WHITE }),
            None => {
                orbiters_ui::paint::fill_convex(p, &orbiters_ui::paint::squircle_points_corners(picture, thumb_radii), |_| theme::ink_750());
                widgets::icon(p, picture.center(), if row.youtube { icons::YOUTUBE_LOGO } else { icons::FILM_STRIP }, if hide_keyboard { 34.0 } else { 22.0 }, look::muted());
            }
        }
        let action_w = if is_copied { 120.0 } else if hide_keyboard { 48.0 } else { 38.0 };
        let left = picture.right() + if hide_keyboard { 16.0 } else { 12.0 };
        let room = (rect.right() - action_w - 20.0 - left).max(80.0);
        let colour = if row.link_only { look::muted() } else { look::label() };
        if hide_keyboard {
            let mut job = egui::text::LayoutJob::simple(row.title.clone(), look::font(18.0, weight::BOLD), colour, room);
            job.wrap.max_rows = 2;
            job.wrap.break_anywhere = row.link_only;
            job.wrap.overflow_character = Some('\u{2026}');
            let title = p.layout_job(job);
            let high = title.size().y;
            let top = rect.center().y - (high + 22.0) / 2.0;
            p.galley(pos2(left, top), title, colour);
            let font = look::font(15.0, weight::MEDIUM);
            paint_fit(p, pos2(left, top + high + 12.0), Align2::LEFT_CENTER, &row.meta, font, room, look::muted());
        } else {
            let title_font = look::font(16.0, weight::BOLD);
            paint_fit(p, pos2(left, rect.center().y - 9.0), Align2::LEFT_CENTER, &row.title, title_font, room, colour);
            let meta_font = look::font(13.0, weight::MEDIUM);
            paint_fit(p, pos2(left, rect.center().y + 10.0), Align2::LEFT_CENTER, &row.meta, meta_font, room, look::muted());
        }
        // Right side: play affordance, turning into a Copied pill right after a press.
        if is_copied {
            let badge = Rect::from_center_size(pos2(rect.right() - 16.0 - 52.0, rect.center().y), vec2(104.0, if hide_keyboard { 36.0 } else { 30.0 }));
            p.tile_filled(badge, look::radius(badge.height() / 2.0), theme::mix(look::accent(), Color32::WHITE, 0.45));
            paint_fitted(p, badge.center(), Align2::CENTER_CENTER, tr("Copied"), 15.0, weight::BOLD, badge.width() - 16.0, 12.5, look::on_accent());
        } else {
            let d = if hide_keyboard { 42.0 } else { 32.0 };
            let c = pos2(rect.right() - 16.0 - d / 2.0, rect.center().y);
            let btn_fill = if is_press {
                theme::mix(look::accent(), Color32::BLACK, 0.25)
            } else if is_hover {
                look::accent()
            } else {
                theme::alpha(look::accent(), 0.16)
            };
            p.circle_filled(c, d / 2.0, btn_fill);
            let icon_ink = if is_hover || is_press { look::on_accent() } else { look::accent() };
            widgets::icon(p, c + vec2(1.0, 0.0), icons::PLAY, d * 0.48, icon_ink);
        }
    }
}

/// What the caption says of the page's parts.
pub fn caption(action: Action, facts: &Facts) -> Option<(String, String)> {
    let row = |i: usize| facts.history.rows.iter().find(|row| row.index == i);
    Some(match action {
        Action::VideoHistory if facts.sheet == Some(Sheet::VideoHistory) => (tr(TITLE).into(), tr("Back to YouTube.").into()),
        Action::VideoHistory => (tr(TITLE).into(), tr(OPEN_WHY).into()),
        Action::HistoryCopy(i) => (row(i).map_or(String::new(), |r| r.title.clone()), tr("Press to copy its link, for the world's video player.").into()),
        Action::HistoryDrop(_) if facts.drop_why != DropWhy::Can => (tr("Drop in world").into(), facts.drop_why.says().into()),
        Action::HistoryPlay(_) => (tr("Play on hand player").into(), facts.player_why.says().into()),
        Action::HistoryDrop(_) => (tr("Drop in world").into(), tr("Puts a card with the link in front of you, for anyone to grab.").into()),
        _ => return None,
    })
}

struct CachedHistoryRows {
    videos_ptr: usize,
    range: std::ops::Range<usize>,
    now: u64,
    language: orbiters_i18n::Language,
    youtube_ids: Vec<Option<String>>,
    pictures: Vec<Option<TextureId>>,
    rows: HistoryRows,
}

/// The history as the window's Videos tab reads it, from its file, on a thread: read when the page opens and again when the
/// tray service wrote it since (looked at every few seconds while the page shows). The latest first, as the tab lists them.
#[derive(Default)]
pub struct Store {
    /// The file; none (tests): nothing is read, only what is handed in.
    file: Option<std::path::PathBuf>,
    videos: Option<Arc<Vec<Played>>>,
    read_at: Option<SystemTime>,
    looked: Option<Instant>,
    reading: Option<mpsc::Receiver<Option<(Option<SystemTime>, History)>>>,
    cached: std::sync::Mutex<Option<CachedHistoryRows>>,
}

impl Store {
    /// The store reading `file` (`video_history::history_file()` in the app).
    pub fn at(file: Option<std::path::PathBuf>) -> Self {
        Self { file, ..Self::default() }
    }

    /// The app's own history file.
    pub fn app() -> Self {
        Self::at(Some(video_history::history_file()))
    }

    /// Made-up videos in place of the file's (tests, the screenshot review): nothing is read.
    pub fn stand_in(&mut self, history: History) {
        self.file = None;
        self.reading = None;
        self.videos = Some(Arc::new(latest_first(history)));
    }

    /// The videos, the latest first, once read.
    pub fn videos(&self) -> Option<&Arc<Vec<Played>>> {
        self.videos.as_ref()
    }

    /// Looks again now when the page opens.
    pub fn look_now(&mut self) {
        self.looked = None;
    }

    /// While the page shows: takes what a reading brought, and starts the next look when it is due. Whether the videos changed.
    pub fn follow(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.reading {
            match rx.try_recv() {
                Ok(read) => {
                    self.reading = None;
                    if let Some((at, history)) = read {
                        self.read_at = at;
                        self.videos = Some(Arc::new(latest_first(history)));
                        changed = true;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => self.reading = None,
            }
        }
        let Some(file) = self.file.clone() else { return changed };
        if self.looked.is_some_and(|at| now.duration_since(at) < LOOK_EVERY) {
            return changed;
        }
        self.looked = Some(now);
        let (tx, rx) = mpsc::channel();
        let (known, had) = (self.read_at, self.videos.is_some());
        std::thread::spawn(move || {
            let at = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            // Unchanged since it was read: nothing to read again.
            let unchanged = had && at.is_some() && at == known;
            let _ = tx.send((!unchanged).then(|| (at, History::load(&file))));
        });
        self.reading = Some(rx);
        changed
    }

    /// What the page shows of it, scrolled this far: the rows in view only (there may be thousands), `picture` giving each
    /// YouTube video's picture once fetched, `now` the time (Unix seconds) "5 min ago" is told from.
    pub fn facts(&self, scroll: f32, copied: Option<usize>, log_found: bool, now: u64, picture: impl Fn(&str) -> Option<TextureId>) -> HistoryFacts {
        let Some(videos) = self.videos.as_ref() else { return HistoryFacts { log_found, ..HistoryFacts::default() } };
        let range = shown(scroll, videos.len());
        let videos_ptr = Arc::as_ptr(videos) as usize;
        let language = orbiters_i18n::language();
        let mut cache = self.cached.locked();
        if let Some(hit) = cache.as_ref().filter(|c| c.videos_ptr == videos_ptr && c.range == range && c.now == now && c.language == language) {
            let pics_match = hit.youtube_ids.iter().zip(&hit.pictures).all(|(yt, prev)| {
                yt.as_deref().and_then(&picture) == *prev
            });
            if pics_match {
                return HistoryFacts { state: HistoryState::Ready, count: videos.len(), rows: hit.rows.clone(), copied, log_found };
            }
        }
        let mut youtube_ids = Vec::with_capacity(range.len());
        let mut pictures = Vec::with_capacity(range.len());
        let rows = HistoryRows::new(
            range
                .clone()
                .map(|index| {
                    let v = &videos[index];
                    let youtube = v.youtube();
                    let pic = youtube.as_deref().and_then(&picture);
                    let is_yt = youtube.is_some();
                    youtube_ids.push(youtube);
                    pictures.push(pic);
                    let when = orbiters_ui::format::relative_time(v.last, now);
                    let meta = [v.channel.as_deref(), v.world.as_deref(), Some(when.as_str())].into_iter().flatten().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
                    let title = v.title.clone().filter(|t| !t.trim().is_empty());
                    HistoryRow {
                        index,
                        url: v.url.clone(),
                        link_only: title.is_none(),
                        title: title.unwrap_or_else(|| short_link(&v.url)),
                        meta,
                        plays: v.plays,
                        picture: pic,
                        youtube: is_yt,
                    }
                })
                .collect(),
        );
        *cache = Some(CachedHistoryRows { videos_ptr, range, now, language, youtube_ids, pictures, rows: rows.clone() });
        HistoryFacts { state: HistoryState::Ready, count: videos.len(), rows, copied, log_found }
    }

    /// The YouTube videos of the rows in view, whose pictures to fetch.
    /// Key for skipping redundant `pictures_wanted` allocations across scroll frames in the same visible window.
    pub fn pictures_wanted_key(&self, scroll: f32) -> (usize, usize, usize) {
        self.videos.as_ref().map_or((0, 0, 0), |videos| {
            let r = shown(scroll, videos.len());
            (videos.as_ptr() as usize, r.start, r.end)
        })
    }

    pub fn pictures_wanted(&self, scroll: f32) -> Vec<String> {
        self.videos.as_ref().map_or_else(Vec::new, |videos| shown(scroll, videos.len()).filter_map(|i| videos[i].youtube()).collect())
    }

    /// The first `count` videos (latest first) for empty-query YouTube search suggestions.
    pub fn recent_facts(&self, count: usize, copied: Option<usize>, log_found: bool, now: u64, picture: impl Fn(&str) -> Option<TextureId>) -> HistoryFacts {
        let Some(videos) = self.videos.as_ref() else { return HistoryFacts { log_found, ..HistoryFacts::default() } };
        let rows = HistoryRows::new((0..videos.len().min(count))
            .map(|index| {
                let v = &videos[index];
                let youtube = v.youtube();
                let when = orbiters_ui::format::relative_time(v.last, now);
                let meta = [v.channel.as_deref(), v.world.as_deref(), Some(when.as_str())].into_iter().flatten().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
                let title = v.title.clone().filter(|t| !t.trim().is_empty());
                HistoryRow {
                    index,
                    url: v.url.clone(),
                    link_only: title.is_none(),
                    title: title.unwrap_or_else(|| short_link(&v.url)),
                    meta,
                    plays: v.plays,
                    picture: youtube.as_deref().and_then(&picture),
                    youtube: youtube.is_some(),
                }
            })
            .collect());
        HistoryFacts { state: HistoryState::Ready, count: videos.len(), rows, copied, log_found }
    }

    /// The YouTube video IDs of the first `count` recently watched videos, whose thumbnails to fetch.
    pub fn recent_pictures_wanted(&self, count: usize) -> Vec<String> {
        self.videos.as_ref().map_or_else(Vec::new, |videos| videos.iter().take(count).filter_map(|v| v.youtube()).collect())
    }

    /// The video at `index`: its link, its title (or its link), YouTube's id. `shown`: the link that row showed when it was
    /// pressed; the history read again since may have another video there, and then that one is looked for by its link.
    pub fn video(&self, index: usize, shown: Option<&str>) -> Option<(String, String, Option<String>)> {
        let videos = self.videos.as_ref()?;
        let v = match (videos.get(index), shown) {
            (Some(v), Some(url)) if v.url != url => videos.iter().find(|v| v.url == url)?,
            (Some(v), _) => v,
            (None, Some(url)) => videos.iter().find(|v| v.url == url)?,
            (None, None) => return None,
        };
        Some((v.url.clone(), v.title.clone().unwrap_or_else(|| short_link(&v.url)), v.youtube()))
    }
}

/// Made-up videos for tests and the screenshot review: `n` of them a minute apart, the latest "Sample video {n-1}", some
/// played more than once, every fifth with no title (a stream's link), every seventh in a long title.
pub fn sample(n: usize, latest: u64) -> History {
    let mut h = History::default();
    h.videos = (0..n)
        .map(|i| Played {
            url: if i % 5 == 4 { format!("https://stream.example.invalid/live/sample-{i}.m3u8") } else { format!("https://youtu.be/sample{i:05}") },
            title: match i {
                _ if i % 5 == 4 => None,
                _ if i % 7 == 3 => Some(format!("Sample video {i}: a very long title that a world's player shows whole, with a subtitle and the names of everyone in it")), // i18n: not shown (made-up videos)
                _ => Some(format!("Sample video {i}")), // i18n: not shown (made-up videos)
            },
            channel: (i % 5 != 4).then(|| ["Quiet Hours", "Night Radio", "Spatial Notes"][i % 3].to_string()), // i18n: not shown (made-up videos)
            world: Some(["Sample Lounge", "Midnight Rooftop", "Quiet Café"][i % 3].to_string()), // i18n: not shown (made-up videos)
            first: latest - 60 * (n - 1 - i) as u64,
            last: latest - 60 * (n - 1 - i) as u64,
            plays: 1 + (i % 4 == 0) as u32 * 2,
            ..Played::default()
        })
        .collect();
    h
}

/// The videos, the latest played first (the window's tab's order).
fn latest_first(history: History) -> Vec<Played> {
    let mut videos = history.videos;
    videos.sort_by_key(|v| std::cmp::Reverse(v.last));
    videos
}

/// A link without its scheme and `www.`, as a title (the window's tab says it so).
fn short_link(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.strip_prefix("www.").unwrap_or(rest).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn played(url: &str, title: Option<&str>, last: u64, plays: u32) -> Played {
        serde_json::from_value(serde_json::json!({ "url": url, "title": title, "channel": "Sample Channel", "world": "Sample World", "first": last, "last": last, "plays": plays })).unwrap()
    }

    pub(crate) fn history(n: usize) -> History {
        let mut h = History::default();
        h.videos = (0..n).map(|i| played(&format!("https://youtu.be/sample{i:05}"), Some(&format!("Sample video {i}")), 1_700_000_000 + i as u64 * 60, 1 + (i % 3) as u32)).collect();
        h
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_results_and_history_only_offer_play_with_a_working_player() {
        let mut store = Store::default();
        store.stand_in(history(3));
        let mut facts = Facts {
            desktop: true,
            mac: true,
            history: store.facts(0.0, None, true, 1_800_000_100, |_| None),
            videos: vec![VideoTile { id: "sample00000".into(), title: "Forest rain".into(), channel: "Rain".into(), duration: None, picture: None }],
            videos_for: "rain".into(),
            ..Default::default()
        };
        let mut offers_play = Vec::new();
        for sheet in [Sheet::Results, Sheet::VideoHistory] {
            facts.sheet = Some(sheet);
            let rows = sheet_items(sheet, &facts);
            assert!(rows.iter().any(|r| matches!(r.look, Look::VideoCopy(_) | Look::HistoryCopy(_))));
            offers_play.push(rows.iter().any(|r| matches!(r.look, Look::VideoPlay(_) | Look::HistoryPlay(_))));
            if let Some(dir) = std::env::var_os("ORBITERS_MAC_HAND_SHOTS") {
                let mut canvas = crate::overlay::Canvas::new(1024, 576).in_orbit_look();
                for _ in 0..2 {
                    canvas.paint(0.0, |p| paint_sheet(p, sheet, &facts, None, None));
                }
                let image = egui::ColorImage::from_rgba_premultiplied([1024, 576], canvas.pixels());
                orbiters_ui::offscreen::save_png(&std::path::PathBuf::from(dir).join(format!("{sheet:?}.png")), &image).unwrap();
            }
        }
        assert_eq!(offers_play, [crate::hand_player::SUPPORTED; 2]);
    }

    /// REQUEST19 2: the page lists the store's videos the latest first, lays only the rows in view (of thousands), says a
    /// link without a title by its link, and scrolls to its last row.
    #[test]
    fn the_history_page_lists_the_latest_first_and_lays_only_what_shows() {
        let mut store = Store::default();
        let mut h = history(2000);
        h.videos.push(played("https://stream.example.invalid/live/sample.ts", None, 1_800_000_000, 1));
        store.stand_in(h);
        let facts = Facts { sheet: Some(Sheet::VideoHistory), history: store.facts(0.0, None, true, 1_800_000_100, |_| None), ..Facts::default() };
        assert_eq!(facts.history.count, 2001);
        assert!(facts.history.rows.len() < 10, "only the rows in view: {}", facts.history.rows.len());
        let first = &facts.history.rows[0];
        assert_eq!((first.index, first.title.as_str(), first.link_only, first.youtube), (0, "stream.example.invalid/live/sample.ts", true, false), "the latest first, its link for a title");
        assert_eq!(facts.history.rows[1].title, "Sample video 1999");
        let laid = items(&facts);
        assert!(laid.iter().any(|i| i.action == Action::Back), "the page's own way back");
        assert!(laid.iter().filter(|i| matches!(i.look, Look::HistoryRow(_))).all(|i| i.rect.top() < 576.0 && i.rect.bottom() > TOP), "rows in view only");
        let end = max_scroll(&facts);
        let at_end = Facts { gallery_scroll: end, history: store.facts(end, None, true, 1_800_000_100, |_| None), ..facts.clone() };
        let last = items(&at_end).into_iter().filter(|i| matches!(i.look, Look::HistoryRow(_))).map(|i| (i.look, i.rect)).last().unwrap();
        assert_eq!(last.0, Look::HistoryRow(2000), "scrolled to its end, the oldest is the last row");
        assert!(last.1.bottom() <= 576.0, "and wholly on the page: {:?}", last.1);
        assert_eq!(store.video(1, None), Some(("https://youtu.be/sample01999".into(), "Sample video 1999".into(), Some("sample01999".into()))));
        // Pressed on a row that showed another video than the one now there (the file read again in between): that video.
        assert_eq!(store.video(1, Some("https://youtu.be/sample00007")).map(|v| v.0), Some("https://youtu.be/sample00007".into()));
        assert_eq!(store.video(1, Some("https://gone.example.invalid/")), None, "gone since: nothing");
    }

    /// Empty, not read yet, or never read from a file: what the page says.
    #[test]
    fn an_empty_history_says_why() {
        let store = Store::default();
        assert_eq!(store.facts(0.0, None, true, 0, |_| None).state, HistoryState::Reading, "nothing read yet");
        let mut store = Store::default();
        store.stand_in(History::default());
        let facts = store.facts(0.0, None, false, 0, |_| None);
        assert_eq!((facts.state, facts.count, facts.log_found), (HistoryState::Ready, 0, false));
        let facts = Facts { sheet: Some(Sheet::VideoHistory), history: facts, ..Facts::default() };
        assert_eq!(max_scroll(&facts), 0.0);
        assert_eq!(items(&facts).len(), 1, "only the way back");
    }

    /// A store with no file reads nothing (tests never touch the person's folders); one with a file reads it on a thread.
    #[test]
    fn the_store_reads_its_file_and_again_once_it_changed() {
        let dir = std::env::temp_dir().join(format!("orbiters-r19-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("video-history.json");
        std::fs::write(&file, serde_json::to_string(&history(3)).unwrap()).unwrap();
        let mut store = Store::at(Some(file.clone()));
        let start = Instant::now();
        let mut now = start;
        while store.videos().is_none() && now.duration_since(start) < Duration::from_secs(10) {
            store.follow(now);
            std::thread::sleep(Duration::from_millis(10));
            now = Instant::now();
        }
        assert_eq!(store.videos().map(|v| v.len()), Some(3));
        assert_eq!(store.videos().unwrap()[0].title.as_deref(), Some("Sample video 2"), "the latest first");
        let mut none = Store::default();
        assert!(!none.follow(Instant::now()) && none.videos().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Empty YouTube search shows up to 3 recently watched videos with thumbnails & titles, clear of VR keyboard,
    /// hit-testable by one press, and hidden as soon as something is typed.
    #[test]
    fn empty_youtube_search_suggests_last_three_watched_videos() {
        use orbiters_n4n0_core::menu::{KeyboardLayout, Menu, PhotoLength, Target};
        let mut store = Store::default();
        store.stand_in(history(5));
        let facts = store.recent_facts(RECENT_MAX, None, true, 1_700_001_000, |_| None);
        assert_eq!(facts.rows.len(), 3);
        assert_eq!(facts.rows[0].title, "Sample video 4", "most recently watched first");
        assert_eq!(facts.rows[2].title, "Sample video 2");
        assert_eq!(store.recent_pictures_wanted(RECENT_MAX).len(), 3);

        let mut menu = Menu::new(KeyboardLayout::Qwerty, 5, PhotoLength::Standard);
        menu.open();
        menu.back_on_the_sheet = true;
        let _ = menu.press(Target::YouTube);
        assert!(show_recent(&menu));

        // Desktop: 3 rows fit within 576 and hit-test cleanly.
        for i in 0..RECENT_MAX {
            let rect = recent_row_rect(i, true);
            assert!(rect.top() >= 96.0 && rect.bottom() <= 550.0, "desktop row {i}: {rect:?}");
            assert_eq!(menu_hit(&menu, true, facts.rows.len(), VideoCacher::Installed, rect.center()), Some(recent_hit(i)));
            assert_eq!(recent_index(recent_hit(i)), Some(i));
        }
        // VR: 3 compact rows stay completely above the keyboard (y < 300).
        for i in 0..RECENT_MAX {
            let rect = recent_row_rect(i, false);
            assert!(rect.top() >= 96.0 && rect.bottom() <= 300.0, "VR row {i}: {rect:?}");
            assert_eq!(menu_hit(&menu, false, facts.rows.len(), VideoCacher::Installed, rect.center()), Some(recent_hit(i)));
        }
        // History button still hit-tests to ON_MENU.
        assert_eq!(menu_hit(&menu, true, facts.rows.len(), VideoCacher::Installed, SEARCH_BUTTON.center()), Some(ON_MENU));
        assert_eq!(recent_index(ON_MENU), None);

        // Once the user types a query, recent suggestions hide and do not capture clicks.
        menu.type_text("lofi");
        assert!(!show_recent(&menu));
        assert_eq!(menu_hit(&menu, true, facts.rows.len(), VideoCacher::Installed, recent_row_rect(0, true).center()), None);
    }
}
