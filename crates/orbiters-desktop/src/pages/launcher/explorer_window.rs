//! The window the title bar's Explorer points grow into (batch 1260, owner: "make it grow into a little modal like with the cleaning
//! button on the top bar, with all the progress across the ranks, small thumbnails of the 5 latest world captures uploaded and your
//! rank among other players"): where the member stands on the way through every title, their five latest 3D captures on Orbiters
//! (pressed, one opens in Photos & captures), and the way to the settings.
//!
//! The titles and the points are Orbiters' own answer, as on the pill. The place among the other members shows only when that answer
//! says it ([`orbiters_core::explorer::Rank`]): it is never worked out here. The captures are read when the window opens.

use super::super::grown::Grown;
use super::super::Job;
use super::points::{self, Chip};
use crate::controller::explorer as ex;
use crate::controller::shares;
use crate::state::Snapshot;
use crate::worlds::{Picture, Pictures};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, Ui};
use orbiters_core::explorer::Explorer;
use orbiters_core::shares::{Item, Kind, Query};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{feedback, icons, paint};
use std::collections::HashMap;

const WIDTH: f32 = 440.0;
const TALL: f32 = 470.0;
/// The captures shown.
pub const LATEST: usize = 5;
/// The captures are read again by an opening this long after the last read (seconds).
const READ_AGAIN: f64 = 60.0;
const RUNG_H: f32 = 32.0;
const THUMB_GAP: f32 = 8.0;

/// What a press in the window asks of the app.
pub enum Act {
    /// Settings, where the points and the notice about worlds without a 3D picture are.
    Settings,
    /// This capture, in Photos & captures.
    Capture(Box<Item>),
}

/// One title on the way: whether it is reached, and how much of the way from the one before it is behind the member.
#[derive(Clone, Debug, PartialEq)]
pub struct Rung {
    pub name: String,
    pub points: f64,
    pub reached: bool,
    /// The title held now (the highest reached).
    pub held: bool,
    pub way: f32,
}

/// The titles of `e` from the first to the last.
pub fn rungs(e: &Explorer) -> Vec<Rung> {
    let mut titles = e.titles.clone();
    titles.sort_by(|a, b| a.points.total_cmp(&b.points));
    let held = titles.iter().rposition(|t| e.points >= t.points);
    let mut from = 0.0;
    titles
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let span = t.points - from;
            let way = if e.points >= t.points { 1.0 } else if span > 0.0 { (((e.points - from) / span) as f32).clamp(0.0, 1.0) } else { 0.0 };
            from = t.points;
            Rung { name: ex::title_name(t), points: t.points, reached: e.points >= t.points, held: held == Some(i), way }
        })
        .collect()
}

/// The member's latest captures on Orbiters that everyone may see among `items`, the one uploaded last first (Orbiters lists them by when they
/// were taken). One shared with friends alone gives no points and is not shown among those that do.
pub fn latest(mut items: Vec<Item>) -> Vec<Item> {
    items.retain(|i| i.mine && i.public && i.kind == Kind::Capture);
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
    items.truncate(LATEST);
    items
}

/// What was read of the member's captures.
#[derive(Default)]
struct Uploads {
    /// Whose, and what they were; `None`: not read yet.
    items: Option<(String, Vec<Item>)>,
    job: Job<(String, Option<Vec<Item>>)>,
    /// Whom they were last asked for, and when.
    asked: Option<(String, f64)>,
    failed: bool,
    /// Pictures of the page: these pictures, nothing asked.
    staged: Option<HashMap<u64, egui::TextureHandle>>,
}

impl Uploads {
    /// Asks for them where due, and takes what came.
    fn see(&mut self, ctx: &egui::Context, development: bool) {
        if self.staged.is_some() {
            return;
        }
        if let Some((whose, items)) = self.job.take() {
            self.failed = items.is_none();
            if let Some(items) = items {
                self.items = Some((whose, items));
            }
        }
        let server = if development { orbiters_core::account::Server::Development } else { orbiters_core::account::Server::Production };
        let Some(member) = crate::member::reading(server) else { return };
        let (key, now) = (member.key(), ctx.input(|i| i.time));
        if self.items.as_ref().is_some_and(|(whose, _)| *whose != key) {
            self.items = None;
        }
        if self.job.running() || self.asked.as_ref().is_some_and(|(whose, at)| *whose == key && now - at < READ_AGAIN) {
            return;
        }
        self.asked = Some((key.clone(), now));
        self.job = Job::spawn(ctx, move || {
            let (api, token) = member.api();
            let query = Query { filter: "mine".into(), kind: Some(Kind::Capture), limit: 48, ..Default::default() };
            (key, api.captures(&token, &query).ok().map(|feed| latest(feed.items)))
        });
    }
}

#[derive(Default)]
pub struct Window {
    grown: Option<Grown>,
    uploads: Uploads,
}

impl Window {
    /// The pill at `anchor` was pressed: the window grows out of it, or goes back. Whether it opened.
    pub fn pressed(&mut self, anchor: Rect) -> bool {
        match self.grown.as_mut().filter(|g| g.is_open()) {
            Some(grown) => grown.close(),
            None => self.grown = Some(Grown::new(Id::unique("explorer-window"), anchor, WIDTH, TALL)),
        }
        self.is_open()
    }

    /// Where the pill is now (it moves with the title bar's room).
    pub fn at(&mut self, anchor: Rect) {
        if let Some(grown) = self.grown.as_mut() {
            grown.at(anchor);
        }
    }

    pub fn is_open(&self) -> bool {
        self.grown.as_ref().is_some_and(Grown::is_open)
    }

    /// Pictures of the page: these captures with these pictures; `None`: they could not be read.
    pub fn stand_in(&mut self, items: Option<Vec<Item>>, pictures: HashMap<u64, egui::TextureHandle>) {
        self.uploads = Uploads { failed: items.is_none(), items: items.map(|i| (String::new(), latest(i))), staged: Some(pictures), ..Default::default() };
    }

    /// Draws it while it is there; what a press in it asks.
    pub fn show(&mut self, ctx: &egui::Context, snap: &Snapshot, pictures: impl FnOnce() -> Pictures, kept: &mut Option<Pictures>) -> Option<Act> {
        self.grown.as_ref()?;
        let chip = points::chip(snap);
        if self.is_open() {
            // Signed out since: there are no points to show.
            if chip.is_none() {
                self.grown.as_mut()?.close();
            }
            self.uploads.see(ctx, snap.settings.development);
        }
        let grown = self.grown.as_mut()?;
        let uploads = &mut self.uploads;
        let mut act = None;
        let there = grown.show(ctx, false, |ui| {
            let pictures = kept.get_or_insert_with(pictures);
            act = content(ui, snap, chip.as_ref(), uploads, pictures);
        });
        if act.is_some() {
            grown.close();
            anim::wake(ctx);
        }
        if !there {
            self.grown = None;
        }
        act
    }
}

fn content(ui: &mut Ui, snap: &Snapshot, chip: Option<&Chip>, uploads: &mut Uploads, pictures: &mut Pictures) -> Option<Act> {
    let mut act = None;
    let (title, line) = match chip {
        Some(Chip::Standing { title, points, next, .. }) => (title.clone(), [Some(points.as_str()), next.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" · ")),
        _ => (None, String::new()),
    };
    let top = ui.cursor().min;
    widgets::section_header(ui, icons::COMPASS, title.as_deref().unwrap_or(tr(ex::EXPLORER_POINTS)), Some(&line));
    if let Some(e) = snap.explorer.points.as_ref() {
        if let Some(rank) = e.rank.filter(|r| r.place > 0 && r.of >= r.place) {
            ui.add_space(12.0);
            place_among(ui, rank);
        }
        let rungs = rungs(e);
        if !rungs.is_empty() {
            ui.add_space(14.0);
            ladder(ui, &rungs);
        }
    } else {
        // Before Orbiters' very first answer: where the points and the titles come, quietly.
        feedback::shimmer(ui.painter(), Rect::from_min_size(top + vec2(48.0, 25.0), vec2(132.0, 10.0)), 5.0);
        ui.add_space(14.0);
        ladder_to_come(ui);
    }
    ui.add_space(16.0);
    widgets::separator(ui);
    ui.add_space(14.0);
    heading(ui, tr("Latest uploads"));
    ui.add_space(10.0);
    if let Some(item) = captures(ui, snap, uploads, pictures) {
        act = Some(Act::Capture(Box::new(item)));
    }
    ui.add_space(16.0);
    // How they are earned, and where they live.
    let button = Button::new(tr("Settings")).icon(icons::GEAR_SIX).variant(Variant::Secondary).size(Size::Sm).id_salt("explorer-window-settings");
    let bw = button.desired_width(ui);
    let w = ui.available_width();
    let galley = ui.painter().layout_job(Txt::new(tr(points::HOW_EARNED), 12.0).color(theme::fg_3()).line_height(17.0).job(w - bw - 16.0));
    let (row, _) = ui.allocate_exact_size(vec2(w, galley.size().y.max(32.0)), Sense::hover());
    ui.painter().galley(pos2(row.left(), row.center().y - galley.size().y * 0.5), galley, theme::fg_3());
    if widgets::activated(&button.show_at(ui, Rect::from_min_size(pos2(row.right() - bw, row.center().y - 16.0), vec2(bw, 32.0)))) {
        act = Some(Act::Settings);
    }
    act
}

fn heading(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(text), 13.5).weight(weight::SEMIBOLD), r.width());
}

/// The member's place among everyone with points, as Orbiters says it.
fn place_among(ui: &mut Ui, rank: orbiters_core::explorer::Rank) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, theme::radius(orbiters_ui::looks::inner_radius(20.0, 20.0, 12.0)), theme::alpha(theme::accent(), 0.1));
    widgets::icon(p, pos2(r.left() + 20.0, r.center().y), icons::RANKING, 16.0, theme::accent());
    let words = orbiters_i18n::tr!("#{place} of {count} explorers", place = orbiters_i18n::grouped(rank.place), count = orbiters_i18n::grouped(rank.of));
    widgets::text_truncated(p, pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(words, 13.5).weight(weight::SEMIBOLD), r.width() - 50.0);
}

/// Every title, one under the other, on a line filled as far as the member came.
fn ladder(ui: &mut Ui, rungs: &[Rung]) {
    let ctx = ui.ctx().clone();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), rungs.len() as f32 * RUNG_H), Sense::hover());
    let p = ui.painter().clone();
    let x = rect.left() + 18.0;
    let y = |i: usize| rect.top() + (i as f32 + 0.5) * RUNG_H;
    const DOT: f32 = 8.0;
    let next = rungs.iter().position(|r| !r.reached);
    for (i, rung) in rungs.iter().enumerate() {
        // The way from the title before (from nothing, to the first).
        let from = if i == 0 { rect.top() - 2.0 } else { y(i - 1) + DOT + 3.0 };
        let to = y(i) - DOT - 3.0;
        let track = Rect::from_min_max(pos2(x - 1.5, from), pos2(x + 1.5, to));
        p.rect_filled(track, theme::radius(1.5), theme::white(0.1));
        let way = anim::spring_from(&ctx, Id::unique(("explorer-way", i)), [0.0], [rung.way], Spring::SOFT)[0].clamp(0.0, 1.0);
        if way > 0.01 {
            p.rect_filled(Rect::from_min_size(track.min, vec2(track.width(), (track.height() * way).max(3.0))), theme::radius(1.5), theme::accent());
        }
        let c = pos2(x, y(i));
        if rung.reached {
            p.circle_filled(c, DOT, theme::accent());
            widgets::icon(&p, c, icons::CHECK, 10.0, theme::on_accent());
        } else {
            let color = if next == Some(i) { theme::accent() } else { theme::white(0.22) };
            p.circle_stroke(c, DOT - 1.0, egui::Stroke::new(2.0, color));
        }
        let words = Txt::new(ex::points_words(rung.points), 12.5).color(theme::fg_3());
        let taken = widgets::text(&p, pos2(rect.right(), c.y), Align2::RIGHT_CENTER, &words);
        let (w, color) = match (rung.held, rung.reached || next == Some(i)) {
            (true, _) => (weight::SEMIBOLD, theme::fg()),
            (false, true) => (weight::MEDIUM, theme::fg_2()),
            _ => (weight::MEDIUM, theme::fg_3()),
        };
        let left = x + 20.0;
        widgets::text_truncated(&p, pos2(left, c.y), Align2::LEFT_CENTER, &Txt::new(rung.name.as_str(), 13.5).weight(w).color(color), taken.left() - left - 12.0);
    }
}

/// The titles Orbiters has today, as many lines, before it said them: the window keeps its height when they come.
const RUNGS_TO_COME: usize = 5;

/// The way through the titles while nothing of it is known yet.
fn ladder_to_come(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), RUNGS_TO_COME as f32 * RUNG_H), Sense::hover());
    let p = ui.painter();
    for i in 0..RUNGS_TO_COME {
        let c = pos2(rect.left() + 18.0, rect.top() + (i as f32 + 0.5) * RUNG_H);
        p.circle_stroke(c, 7.0, egui::Stroke::new(2.0, theme::white(0.1)));
        let width = [84.0, 96.0, 104.0, 92.0, 136.0][i];
        feedback::shimmer(p, Rect::from_min_size(pos2(c.x + 20.0, c.y - 5.0), vec2(width, 10.0)), 5.0);
    }
}

/// The picture of a capture's card: its own 3D view on Orbiters, else its world's. None for one marked explicit (the window opens
/// over any page).
fn picture_of(item: &Item, development: bool) -> Option<Picture> {
    if item.explicit {
        return None;
    }
    let world = || item.world.thumbnail_url.as_ref().filter(|u| u.starts_with("https://")).map(|url| Picture::Remote { world_id: item.world.id.clone(), url: url.clone(), large: false });
    shares::remote_picture(item, development, false).or_else(world)
}

/// The latest captures, side by side; the one pressed.
fn captures(ui: &mut Ui, snap: &Snapshot, uploads: &mut Uploads, pictures: &mut Pictures) -> Option<Item> {
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let tw = (w - THUMB_GAP * (LATEST as f32 - 1.0)) / LATEST as f32;
    let th = (tw * 0.66).round();
    let items = uploads.items.as_ref().map(|(_, items)| items.as_slice());
    let slot = |r: Rect, i: usize| Rect::from_min_size(pos2(r.left() + i as f32 * (tw + THUMB_GAP), r.top()), vec2(tw, th));
    let radius = 10.0;
    match items {
        None if uploads.failed => {
            let (r, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
            let again = Button::new(tr("Try again")).variant(Variant::Ghost).size(Size::Sm).id_salt("explorer-window-again");
            let bw = again.desired_width(ui);
            widgets::text_truncated(ui.painter(), r.left_center(), Align2::LEFT_CENTER, &Txt::new(tr("Your captures on Orbiters could not be read."), 12.5).color(theme::fg_3()), w - bw - 12.0);
            if widgets::activated(&again.show_at(ui, Rect::from_min_size(pos2(r.right() - bw, r.top()), vec2(bw, 32.0)))) {
                (uploads.asked, uploads.failed) = (None, false);
            }
            None
        }
        None => {
            let (r, _) = ui.allocate_exact_size(vec2(w, th), Sense::hover());
            for i in 0..LATEST {
                orbiters_ui::feedback::shimmer(ui.painter(), slot(r, i), radius);
            }
            None
        }
        Some([]) => {
            let galley = ui.painter().layout_job(Txt::new(tr("The public 3D captures you upload to Orbiters show up here, the latest first."), 12.5).color(theme::fg_3()).line_height(18.0).job(w - 34.0));
            let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y.max(24.0)), Sense::hover());
            widgets::icon(ui.painter(), pos2(r.left() + 12.0, r.center().y), icons::IMAGES, 18.0, theme::fg_4());
            ui.painter().galley(pos2(r.left() + 34.0, r.center().y - galley.size().y * 0.5), galley, theme::fg_3());
            None
        }
        Some(items) => {
            let (r, _) = ui.allocate_exact_size(vec2(w, th), Sense::hover());
            let mut pressed = None;
            for (i, item) in items.iter().enumerate() {
                let at = slot(r, i);
                let id = Id::unique(("explorer-capture", item.id));
                let resp = ui.interact(at, id, Sense::click());
                let name = shares::shared_world_name(&item.world, |_| None);
                widgets::note_control(&ctx, &name, at, true);
                let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SNAPPY).clamp(0.0, 1.0);
                let p = ui.painter().clone();
                let texture = match &uploads.staged {
                    Some(staged) => staged.get(&item.id).cloned(),
                    None => picture_of(item, snap.settings.development).and_then(|picture| pictures.get(&ctx, &picture)),
                };
                let radii = [theme::squircle(radius); 4];
                match texture.filter(|_| !item.explicit) {
                    Some(t) => paint::squircle_texture(&p, at, radii, t.id(), super::cover_uv(t.size_vec2(), at.size()), Color32::WHITE),
                    None => {
                        let color = widgets::name_color(&name);
                        paint::fill_convex(&p, &paint::squircle_points_corners(at, radii), |_| theme::mix(theme::ink_800(), color, 0.22));
                        widgets::icon(&p, at.center(), if item.explicit { icons::EYE_SLASH } else { icons::GLOBE_HEMISPHERE_WEST }, 18.0, theme::alpha(theme::fg(), 0.6));
                    }
                }
                if hover > 0.01 {
                    paint::stroke_squircle(&p, at.expand(2.0 * hover), theme::squircle(radius + 2.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), hover)));
                }
                if widgets::activated(&resp) {
                    pressed = Some(item.clone());
                }
                let when = shares::unix(&item.created_at);
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let said = if when > 0 { format!("{name}\n{}", orbiters_ui::format::relative_time(when, now)) } else { name };
                resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(said);
            }
            pressed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::explorer::Title;

    fn explorer(points: f64) -> Explorer {
        let titles = [("discoverer", 100.0), ("explorer", 10.0), ("navigator", 50.0)].map(|(key, points)| Title { key: key.into(), points, name: key.into() }).to_vec();
        Explorer { points, titles, ..Default::default() }
    }

    /// Every title in order, those behind the member reached, the way to the next one filled as far as they are, nothing of the ones
    /// after it.
    #[test]
    fn the_ladder_shows_the_way_through_every_title() {
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            let said = |points| rungs(&explorer(points)).into_iter().map(|r| (r.name, r.reached, r.held, r.way)).collect::<Vec<_>>();
            assert_eq!(said(30.0), [("Explorer".into(), true, true, 1.0), ("Navigator".into(), false, false, 0.5), ("Discoverer".into(), false, false, 0.0)]);
            assert_eq!(said(0.0), [("Explorer".into(), false, false, 0.0), ("Navigator".into(), false, false, 0.0), ("Discoverer".into(), false, false, 0.0)]);
            assert_eq!(said(-1.0)[0], ("Explorer".into(), false, false, 0.0), "below nothing");
            assert_eq!(said(100.0).iter().filter(|r| r.1 && r.3 == 1.0).count(), 3);
            assert_eq!(said(100.0).iter().filter(|r| r.2).map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Discoverer"], "one title is held");
        });
    }

    fn item(id: u64, uploaded: &str, taken: &str) -> Item {
        serde_json::from_value(serde_json::json!({
            "type": "capture", "id": id, "world": { "id": "wrld_a", "name": "Made-up world" }, "owner": { "id": 1, "username": "Sample" }, "takenAt": taken,
            "createdAt": uploaded, "public": true, "mine": true, "canShare": true, "explicit": false
        }))
        .unwrap()
    }

    /// The five uploaded last, whenever they were taken; another's, one that is not public, and pictures that are not 3D captures, never.
    #[test]
    fn the_latest_five_are_the_last_uploaded() {
        let mut items: Vec<Item> = (1..=7).map(|n| item(n, &format!("2026-12-{n:02}T10:00:00.000Z"), &format!("2026-11-{:02}T10:00:00.000Z", 20 - n))).collect();
        items.push(Item { mine: false, ..item(8, "2026-12-20T10:00:00.000Z", "2026-12-20T10:00:00.000Z") });
        items.push(Item { kind: Kind::Picture, ..item(9, "2026-12-21T10:00:00.000Z", "2026-12-21T10:00:00.000Z") });
        items.push(Item { public: false, ..item(10, "2026-12-22T10:00:00.000Z", "2026-12-22T10:00:00.000Z") });
        assert_eq!(latest(items).iter().map(|i| i.id).collect::<Vec<_>>(), [7, 6, 5, 4, 3]);
        assert_eq!(picture_of(&Item { explicit: true, ..item(1, "", "") }, false), None, "one marked explicit is never shown over a page");
    }

    fn drawn(window: &mut Window, ctx: &egui::Context, snap: &Snapshot) -> String {
        let mut kept = None;
        let mut texts = String::new();
        for n in 0..60 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))), time: Some(n as f64 / 30.0), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                window.show(ui.ctx(), snap, || Pictures::new(ctx), &mut kept);
            });
            out.textures_delta.clear();
            texts = super::super::super::rest::texts(&out);
        }
        texts
    }

    /// Before Orbiters' very first answer nothing is written where the points come, and the window has its height already.
    #[test]
    fn before_the_first_answer_it_waits_without_a_sentence() {
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let mut snap = Snapshot::new(orbiters_core::settings::Settings::default());
            snap.account.state = crate::state::AccountState::SignedIn { username: "Sample".into() };
            let mut window = Window::default();
            window.stand_in(Some(Vec::new()), HashMap::new());
            assert!(window.pressed(Rect::from_min_size(pos2(500.0, 6.0), vec2(120.0, 28.0))), "it opened: the points are asked for");
            let texts = drawn(&mut window, &ctx, &snap);
            assert!(texts.contains("Explorer points") && !texts.contains("Shown once"), "{texts}");
            assert!(!window.pressed(Rect::from_min_size(pos2(500.0, 6.0), vec2(120.0, 28.0))), "it goes back");
        });
    }

    /// The window says every title; the place among the others only when Orbiters said one (it does not yet); with no capture on
    /// Orbiters, what goes there; and it goes with the sign-in.
    #[test]
    fn the_window_says_what_orbiters_said_and_nothing_more() {
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let mut snap = Snapshot::new(orbiters_core::settings::Settings::default());
            snap.account.state = crate::state::AccountState::SignedIn { username: "Sample".into() };
            snap.explorer.points = Some(explorer(30.0));
            let mut window = Window::default();
            window.stand_in(Some(Vec::new()), HashMap::new());
            window.pressed(Rect::from_min_size(pos2(500.0, 6.0), vec2(120.0, 28.0)));
            let texts = drawn(&mut window, &ctx, &snap);
            for said in ["Explorer", "Navigator", "Discoverer", "30 points · 20 to Navigator", "Latest uploads", "show up here"] {
                assert!(texts.contains(said), "{said}: {texts}");
            }
            assert!(!texts.contains("explorers"), "no place was said: none is made up: {texts}");
            snap.explorer.points.as_mut().unwrap().rank = Some(orbiters_core::explorer::Rank { place: 12, of: 340 });
            assert!(drawn(&mut window, &ctx, &snap).contains("#12 of 340 explorers"));
            snap.account.state = crate::state::AccountState::SignedOut;
            drawn(&mut window, &ctx, &snap);
            assert!(!window.is_open());
        });
    }
}
