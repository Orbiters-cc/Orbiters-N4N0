//! Instances shared with someone, in their profile (b1217 [D1]): how often and when last, then the stays themselves, the
//! newest first, each opening that instance in the profile ([`super::visit`]). Part of the profile's one scroll, never a scroll of its own.

use super::{access_icon, access_name, cover_uv, region_tag, State};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, Ui};
use orbiters_core::social::shared::SharedVisit;
use orbiters_i18n::{tr, tr_n};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{paint, widgets};
use std::sync::Arc;

const HEAD_H: f32 = 22.0;
const SUMMARY_H: f32 = 60.0;
const ROW_H: f32 = 66.0;
const GAP: f32 = 6.0;
const MORE_H: f32 = 36.0;
const NOTE_H: f32 = 52.0;
/// Rows shown before "Show all".
const FIRST: usize = 4;
const THUMB: egui::Vec2 = vec2(88.0, 50.0);

/// What the section shows.
#[derive(Clone)]
pub(super) enum Shown {
    Loading,
    Failed,
    Visits(Arc<Vec<SharedVisit>>),
}

fn all_key(person: &str, opened: f64) -> Id {
    Id::unique(("launcher-together-all", person, opened.to_bits()))
}

/// How many rows show: the first few, all once "Show all" was pressed in this opening of the profile.
fn rows_shown(ctx: &egui::Context, person: &str, opened: f64, total: usize) -> usize {
    if ctx.data(|d| d.get_temp::<bool>(all_key(person, opened)).unwrap_or(false)) {
        total
    } else {
        total.min(FIRST)
    }
}

/// The section's height (the profile lays its sections out by height); `titled` where its name is not over it already.
pub(super) fn height(ctx: &egui::Context, shown: &Shown, person: &str, opened: f64, titled: bool) -> f32 {
    (if titled { HEAD_H } else { 0.0 })
        + match shown {
            Shown::Loading | Shown::Failed => NOTE_H,
            Shown::Visits(v) if v.is_empty() => NOTE_H,
            Shown::Visits(v) => {
                let n = rows_shown(ctx, person, opened, v.len());
                SUMMARY_H + GAP + n as f32 * (ROW_H + GAP) + if n < v.len() { MORE_H } else { 0.0 }
            }
        }
}

/// The section in `r`.
pub(super) fn show(ui: &mut Ui, state: &mut State, r: Rect, shown: &Shown, person: &str, opened: f64, titled: bool) {
    let p = ui.painter().clone();
    let mut y = r.top();
    if titled {
        widgets::text(&p, pos2(r.left(), r.top() + 6.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Instances together")), 13.0).weight(weight::SEMIBOLD).color(theme::fg_2()));
        y += HEAD_H;
    }
    let note = |glyph: &str, text: &str, color: Color32, fill: Color32| {
        let nr = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), NOTE_H));
        widgets::frame(&p, nr, 12.0, fill);
        widgets::icon(&p, pos2(nr.left() + 20.0, nr.center().y), glyph, 15.0, color);
        widgets::text_truncated(&p, pos2(nr.left() + 38.0, nr.center().y), Align2::LEFT_CENTER, &Txt::new(text, 13.0).color(color), nr.width() - 52.0);
    };
    let visits = match shown {
        Shown::Loading => {
            let t = ((anim::working(ui.ctx()) * 0.8) % 1.0) as f32;
            let a = 0.035 + 0.03 * ((t * std::f32::consts::TAU).sin() * 0.5 + 0.5);
            widgets::frame(&p, Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), NOTE_H)), 12.0, theme::white(a));
            return;
        }
        // History could not be read: said as that, never as "none".
        Shown::Failed => return note(icons::WARNING_CIRCLE, tr("Your History could not be read."), theme::WARN, theme::alpha(theme::WARN, 0.08)),
        Shown::Visits(v) if v.is_empty() => return note(icons::CLOCK_COUNTER_CLOCKWISE, tr("No instances together in your History yet."), theme::fg_3(), theme::white(0.035)),
        Shown::Visits(v) => v.clone(),
    };
    let now = state.now().max(0) as u64;

    // The summary: how many times, when last, how long in all when every stay's length is known.
    let sr = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), SUMMARY_H));
    widgets::frame(&p, sr, 14.0, theme::surface_soft());
    let c = pos2(sr.left() + 30.0, sr.center().y);
    p.circle_filled(c, 18.0, theme::alpha(theme::accent(), 0.16));
    widgets::icon(&p, c, icons::USERS_THREE, 17.0, theme::accent());
    let x = c.x + 30.0;
    let count = tr_n("Together in {count} instance", "Together in {count} instances", visits.len() as u64);
    widgets::text_truncated(&p, pos2(x, sr.top() + 21.0), Align2::LEFT_CENTER, &Txt::new(count, 15.0).weight(weight::SEMIBOLD), sr.right() - x - 14.0);
    let last = visits.iter().map(|v| v.start).max().unwrap_or_default().max(0) as u64;
    let mut sub = orbiters_i18n::tr!("Last time {when}", when = super::super::ago(ui.ctx(), last, now));
    if visits.iter().all(|v| v.seconds.is_some_and(|s| s > 0)) {
        let total: i64 = visits.iter().filter_map(|v| v.seconds).sum();
        sub = format!("{sub} · {}", orbiters_i18n::tr!("{length} in all", length = crate::pages::history::stay_length(total.max(0) as u64)));
    }
    widgets::text_truncated(&p, pos2(x, sr.top() + 41.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), sr.right() - x - 14.0);
    y = sr.bottom() + GAP;

    let n = rows_shown(ui.ctx(), person, opened, visits.len());
    for (i, v) in visits.iter().take(n).enumerate() {
        let rr = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), ROW_H));
        if row(ui, state, person, rr, v, i, now) {
            state.open_visit(v.clone(), anim::time(ui.ctx()));
            return;
        }
        y += ROW_H + GAP;
    }
    if n < visits.len() {
        let label = orbiters_i18n::tr!("Show all {count}", count = visits.len());
        let b = widgets::Button::new(&label).icon(icons::CARET_DOWN).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt(("launcher-together-more", person));
        let w = b.desired_width(ui);
        if b.show_at(ui, Rect::from_min_size(pos2(r.left(), y + 2.0), vec2(w, 32.0))).clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(all_key(person, opened), true));
        }
    }
}

/// One stay: the world's picture, its name, when and how long, the instance's kind. Returns whether it was pressed.
fn row(ui: &mut Ui, state: &mut State, person: &str, r: Rect, v: &SharedVisit, i: usize, now: u64) -> bool {
    if !ui.is_rect_visible(r) {
        return false;
    }
    let id = Id::unique(("launcher-together-row", person, &v.place.world_id, v.start, i));
    let resp = ui.interact(r, id, Sense::click());
    let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), Spring::SNAPPY);
    let p = ui.painter().clone();
    widgets::frame(&p, r, 14.0, theme::white(0.035 + 0.035 * hover));
    let pic = Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - THUMB.y * 0.5), THUMB);
    match picture(state, v) {
        Some(t) => paint::squircle_texture(&p, pic, [theme::squircle(7.0); 4], t.id(), cover_uv(t.size_vec2(), pic.size()), Color32::WHITE),
        None => {
            widgets::frame(&p, pic, 7.0, theme::white(0.05));
            widgets::icon(&p, pic.center(), icons::GLOBE, 18.0, theme::fg_4());
        }
    }
    let x = pic.right() + 14.0;
    let room = r.right() - x - 36.0;
    let name = if v.place.world_name.is_empty() { tr("A world").to_string() } else { v.place.world_name.clone() };
    widgets::text_truncated(&p, pos2(x, r.top() + 17.0), Align2::LEFT_CENTER, &Txt::new(name, 13.5).weight(weight::SEMIBOLD), room);
    // When, and how long together: a length not recorded is said so, never left out as if it were nothing.
    let start = v.start.max(0) as u64;
    let when = format!("{} · {}", crate::pages::videos::day(start, now).1, crate::words::local_clock(start));
    let w = widgets::text_truncated(&p, pos2(x, r.center().y), Align2::LEFT_CENTER, &Txt::new(&when, 12.5).color(theme::fg_2()), room);
    let (length, color) = match v.seconds.filter(|s| *s > 0) {
        Some(s) => (orbiters_i18n::tr!("{length} together", length = crate::pages::history::stay_length(s as u64)), theme::fg_2()),
        None => (tr("time together not recorded").to_string(), theme::fg_3()),
    };
    if w.right() + 40.0 < x + room {
        widgets::text_truncated(&p, pos2(w.right(), r.center().y), Align2::LEFT_CENTER, &Txt::new(format!(" · {length}"), 12.5).color(color), x + room - w.right());
    }
    // The instance's kind and region.
    let line = r.bottom() - 16.0;
    widgets::icon(&p, pos2(x + 6.0, line), access_icon(v.place.access), 12.0, theme::fg_3());
    let mut kind = access_name(v.place.access).to_string();
    if !v.place.region.is_empty() {
        kind = format!("{kind} · {}", region_tag(&v.place.region));
    }
    widgets::text_truncated(&p, pos2(x + 17.0, line), Align2::LEFT_CENTER, &Txt::new(kind, 12.0).color(theme::fg_3()), room - 17.0);
    widgets::icon(&p, pos2(r.right() - 18.0, r.center().y), icons::CARET_RIGHT, 14.0, theme::mix(theme::fg_4(), theme::fg_2(), hover));
    widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("See this instance")))
}

/// The world's picture: the one the stay carries, else one kept on this computer, else the world's page's.
pub(super) fn picture(state: &mut State, v: &SharedVisit) -> Option<egui::TextureHandle> {
    if !v.place.world_picture.is_empty() {
        if let Some(t) = state.picture(&v.place.world_picture) {
            return Some(t);
        }
    }
    super::previous::kept_world_picture(state, &v.place.world_id).or_else(|| super::destinations::world_picture(state, &v.place.world_id))
}

/// The quiet "asked" line of an invite request sent within the hour (b1217 [D3]): "Asked 12 min ago", with a frame
/// asked for when it is due to go. Never stops another request.
pub(super) fn asked(ctx: &egui::Context, at: i64, now: i64) -> String {
    let left = (at + orbiters_core::social::REQUEST_REMINDER_SECS - now).max(0);
    super::super::frame_in(ctx, left as f64);
    orbiters_i18n::tr!("Asked {when}", when = super::super::ago(ctx, at.max(0) as u64, now.max(0) as u64))
}
