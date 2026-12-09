//! Orbiters' presence heatmap visual language, colour-blind-safe ramps, localized labels, and desktop modal card
//! (shared with the overlay's Social sheet).

use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Painter, Pos2, Rect, Sense, Stroke, Ui};
use orbiters_core::presence_history::{HeatmapGrid, Period, PresenceHeatmap, Sources, DAYS, HOURS};
use orbiters_i18n::{fill, tr, tr_ctx, tr_n};
use orbiters_ui::anim;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// Colour-blind-safe luminance-monotonic ramp for Friend Presence (deep slate-teal -> Orbiters mint-cyan -> ice-mint).
/// Separates cleanly from [`overlap_color`] under deuteranopia, protanopia, tritanopia, and grayscale.
pub fn friend_color(intensity: u8, empty: Color32) -> Color32 {
    if intensity == 0 {
        return empty;
    }
    let t = intensity as f32 / 255.0;
    const S0: Color32 = Color32::from_rgb(0x13, 0x30, 0x38);
    const S1: Color32 = Color32::from_rgb(0x17, 0x73, 0x82);
    const S2: Color32 = Color32::from_rgb(0x26, 0xc9, 0xb5);
    const S3: Color32 = Color32::from_rgb(0xa4, 0xf7, 0xee);
    ramp4(S0, S1, S2, S3, t)
}

/// Colour-blind-safe luminance-monotonic ramp for Common Presence (deep warm umber -> amber -> sunlit gold).
pub fn overlap_color(intensity: u8, empty: Color32) -> Color32 {
    if intensity == 0 {
        return empty;
    }
    let t = intensity as f32 / 255.0;
    const S0: Color32 = Color32::from_rgb(0x36, 0x24, 0x16);
    const S1: Color32 = Color32::from_rgb(0x9a, 0x58, 0x1e);
    const S2: Color32 = Color32::from_rgb(0xec, 0xa2, 0x3a);
    const S3: Color32 = Color32::from_rgb(0xff, 0xe4, 0xa6);
    ramp4(S0, S1, S2, S3, t)
}

/// Accent colour used for common-presence badges and progress bar.
pub const OVERLAP_ACCENT: Color32 = Color32::from_rgb(0xec, 0xa2, 0x3a);
/// Accent colour used for friend-presence highlights.
pub const FRIEND_ACCENT: Color32 = Color32::from_rgb(0x26, 0xc9, 0xb5);

fn ramp4(s0: Color32, s1: Color32, s2: Color32, s3: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.45 {
        theme::mix(s0, s1, t / 0.45)
    } else if t < 0.80 {
        theme::mix(s1, s2, (t - 0.45) / 0.35)
    } else {
        theme::mix(s2, s3, (t - 0.80) / 0.20)
    }
}

/// Short weekday label (`0` = Mon .. `6` = Sun).
pub fn day_short(day: u8) -> &'static str {
    match day % 7 {
        0 => tr_ctx("weekday short", "Mon"),
        1 => tr_ctx("weekday short", "Tue"),
        2 => tr_ctx("weekday short", "Wed"),
        3 => tr_ctx("weekday short", "Thu"),
        4 => tr_ctx("weekday short", "Fri"),
        5 => tr_ctx("weekday short", "Sat"),
        _ => tr_ctx("weekday short", "Sun"),
    }
}

/// Short period pill label.
pub fn period_short(period: Period) -> &'static str {
    match period {
        Period::Days7 => tr_ctx("period short", "7d"),
        Period::Days30 => tr_ctx("period short", "30d"),
        Period::Days90 => tr_ctx("period short", "3m"),
        Period::Days180 => tr_ctx("period short", "6m"),
        Period::Days365 => tr_ctx("period short", "1y"),
        Period::All => tr_ctx("period short", "All"),
    }
}

/// Full period label for tooltips.
pub fn period_long(period: Period) -> &'static str {
    match period {
        Period::Days7 => tr("Last 7 days"),
        Period::Days30 => tr("Last 30 days"),
        Period::Days90 => tr("Last 3 months (past 30 days weigh 2×)"),
        Period::Days180 => tr("Last 6 months"),
        Period::Days365 => tr("Last year"),
        Period::All => tr("All recorded time"),
    }
}

/// Formats an hour `0..=24` as `HH:00`.
pub fn fmt_hour(h: u8) -> String {
    format!("{h:02}:00")
}

/// Formats an hour range `(start, end)` such as `21:00–24:00` or `22:00–01:00`.
pub fn fmt_range(start: u8, end: u8) -> String {
    format!("{:02}:00\u{2013}{:02}:00", start, end)
}

/// Formats a Unix timestamp as a short local calendar date (e.g. `Dec 1, 2026`).
pub fn fmt_date(unix_secs: i64) -> String {
    let off = orbiters_core::presence_history::local_utc_offset_secs(unix_secs);
    let offset = time::UtcOffset::from_whole_seconds(off).unwrap_or(time::UtcOffset::UTC);
    let Ok(dt) = time::OffsetDateTime::from_unix_timestamp(unix_secs).map(|d| d.to_offset(offset)) else {
        return String::new();
    };
    let month = match dt.month() {
        time::Month::January => tr_ctx("month short", "Jan"),
        time::Month::February => tr_ctx("month short", "Feb"),
        time::Month::March => tr_ctx("month short", "Mar"),
        time::Month::April => tr_ctx("month short", "Apr"),
        time::Month::May => tr_ctx("month short", "May"),
        time::Month::June => tr_ctx("month short", "Jun"),
        time::Month::July => tr_ctx("month short", "Jul"),
        time::Month::August => tr_ctx("month short", "Aug"),
        time::Month::September => tr_ctx("month short", "Sep"),
        time::Month::October => tr_ctx("month short", "Oct"),
        time::Month::November => tr_ctx("month short", "Nov"),
        time::Month::December => tr_ctx("month short", "Dec"),
    };
    format!("{month} {}, {}", dt.day(), dt.year())
}

/// Hover/laser tooltip text for a single `(day, hour)` cell.
pub fn cell_tooltip(hm: &PresenceHeatmap, overlap: bool, day: u8, hour: u8) -> String {
    let grid = if overlap { &hm.overlap } else { &hm.friend };
    let pct = grid.share_at(day, hour);
    let d = day_short(day);
    let from = fmt_hour(hour);
    let to = fmt_hour(hour + 1);
    if overlap {
        if pct > 0 {
            orbiters_i18n::tr!("{day} · {from}–{to} · Both online {pct}% of the time", day = d, from = from, to = to, pct = pct)
        } else {
            orbiters_i18n::tr!("{day} · {from}–{to} · No common presence", day = d, from = from, to = to)
        }
    } else if pct > 0 {
        orbiters_i18n::tr!("{day} · {from}–{to} · Online {pct}% of the time", day = d, from = from, to = to, pct = pct)
    } else {
        orbiters_i18n::tr!("{day} · {from}–{to} · Not seen online", day = d, from = from, to = to)
    }
}

/// Summary line for friend presence (`Most active: Sat · Peak 21:00–24:00`).
pub fn friend_summary(hm: &PresenceHeatmap) -> String {
    match (hm.peak_day, hm.peak_hours) {
        (Some(day), Some((s, e))) => orbiters_i18n::tr!(
            "Most active: {day} · Peak {range}",
            day = day_short(day),
            range = fmt_range(s, e)
        ),
        (Some(day), None) => orbiters_i18n::tr!("Most active: {day}", day = day_short(day)),
        _ => String::new(),
    }
}

/// Session count label (`42 sessions`).
pub fn sessions_label(count: u32) -> String {
    fill(&tr_n("{count} session", "{count} sessions", count as u64), &[("count", &count)])
}

/// Summary line for common presence (`Peak overlap: Sun, 21:00–23:00`).
pub fn overlap_summary(hm: &PresenceHeatmap) -> String {
    if !hm.has_owner_data {
        return tr("Play VRChat with Orbiters running to measure common presence.").to_string();
    }
    match hm.peak_overlap {
        Some((day, s, e)) if hm.overlap_percent > 0 => orbiters_i18n::tr!(
            "Best overlap: {day}, {range}",
            day = day_short(day),
            range = fmt_range(s, e)
        ),
        _ => tr("No common presence recorded in this period.").to_string(),
    }
}

/// Human-readable source attribution (`Orbiters · VRCX-0`).
pub fn sources_label(sources: Sources) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if sources.n4n0 {
        parts.push("Orbiters"); // i18n: not shown (brand name)
    }
    if sources.vrcx0 {
        parts.push("VRCX-0"); // i18n: not shown (brand name)
    }
    if sources.vrcx {
        parts.push("VRCX"); // i18n: not shown (brand name)
    }
    if sources.vrcnext {
        parts.push("VRCNext"); // i18n: not shown (brand name)
    }
    parts.join(" · ")
}

/// Coverage footer line (e.g. `Collecting since Dec 1, 2026 · VRCX-0`), or empty when none needed.
pub fn coverage_note(hm: &PresenceHeatmap) -> String {
    let src = sources_label(hm.sources);
    if hm.partial_history {
        if let Some(since) = hm.collecting_since {
            let base = orbiters_i18n::tr!("Collecting since {date}", date = fmt_date(since));
            if src.is_empty() {
                return base;
            }
            return format!("{base} · {src}");
        }
    }
    if !src.is_empty() {
        return orbiters_i18n::tr!("From {sources}", sources = src);
    }
    String::new()
}

/// Height needed for the desktop profile modal's presence activity card.
pub fn modal_card_height(hm: Option<&PresenceHeatmap>) -> f32 {
    let Some(hm) = hm else {
        return 118.0;
    };
    if hm.loading {
        return 118.0;
    }
    if hm.session_count == 0 {
        return 124.0;
    }
    let has_overlap_grid = hm.has_owner_data && !hm.overlap.is_empty();
    let has_short_banner = hm.partial_history && hm.collecting_since.is_some();
    let has_footer = !coverage_note(hm).is_empty();
    let mut h = 14.0 + 28.0 + if has_short_banner { 20.0 } else { 0.0 } + 22.0 + 110.0 + 18.0 + 18.0; // header + short banner + summary + friend grid + axis + legend
    h += 14.0 + 34.0 + 20.0; // divider + common presence header/bar + overlap summary
    if has_overlap_grid {
        h += 110.0 + 18.0; // overlap grid + axis
    }
    if has_footer {
        h += 22.0;
    }
    h + 14.0
}

/// Draws the full desktop user-modal Presence Activity card inside `r`.
/// Returns `Some(new_period)` if the user clicked a different period pill.
pub fn show_modal_card(
    ui: &mut Ui,
    r: Rect,
    hm: Option<&PresenceHeatmap>,
    selected_period: Period,
) -> Option<Period> {
    let p = ui.painter().clone();
    widgets::frame(&p, r, 16.0, theme::surface_soft());

    let inner = r.shrink2(vec2(14.0, 14.0));
    let mut y = inner.top();
    let mut picked = None;

    // 1. Header: title + session count on the left, period pills on the right.
    let head_cy = y + 13.0;
    let title = widgets::text(
        &p,
        pos2(inner.left(), head_cy),
        Align2::LEFT_CENTER,
        &Txt::new(tr("Activity"), 14.5).weight(weight::SEMIBOLD),
    );
    if let Some(hm) = hm.filter(|h| !h.loading && h.session_count > 0) {
        let count_txt = Txt::new(sessions_label(hm.session_count), 12.0).color(theme::fg_3());
        widgets::text(&p, pos2(title.right() + 10.0, head_cy), Align2::LEFT_CENTER, &count_txt);
    }

    // Period pills laid right-to-left.
    let mut px = inner.right();
    for period in Period::ALL.into_iter().rev() {
        let label = period_short(period);
        let active = period == selected_period;
        let txt = Txt::new(label, 11.5)
            .weight(if active { weight::SEMIBOLD } else { weight::MEDIUM })
            .color(if active { theme::fg() } else { theme::fg_3() });
        let pw = (widgets::text_size(ui, &txt).x + 14.0).max(30.0);
        px -= pw;
        let pr = Rect::from_min_size(pos2(px, y + 1.0), vec2(pw, 24.0));
        let id = Id::unique(("presence-period", period as u8));
        let resp = ui.interact(pr, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let bg = if active {
            theme::alpha(FRIEND_ACCENT, 0.22)
        } else if resp.hovered() {
            theme::white(0.08)
        } else {
            theme::white(0.03)
        };
        p.rect_filled(pr, theme::radius(8.0), bg);
        if active {
            p.rect_stroke(pr, theme::radius(8.0), Stroke::new(1.0, theme::alpha(FRIEND_ACCENT, 0.55)), egui::StrokeKind::Inside);
        }
        widgets::text(&p, pr.center(), Align2::CENTER_CENTER, &txt);
        if resp.on_hover_text(period_long(period)).clicked() && !active {
            picked = Some(period);
        }
        px -= 4.0;
    }
    y += 28.0;

    // 2. Loading or empty state.
    let Some(hm) = hm else {
        draw_loading_bars(ui, Rect::from_min_size(pos2(inner.left(), y + 8.0), vec2(inner.width(), 58.0)));
        return picked;
    };
    if hm.loading {
        draw_loading_bars(ui, Rect::from_min_size(pos2(inner.left(), y + 8.0), vec2(inner.width(), 58.0)));
        return picked;
    }
    if hm.session_count == 0 {
        let msg = tr("No online activity recorded in this period yet.");
        widgets::text_truncated(
            &p,
            pos2(inner.left(), y + 20.0),
            Align2::LEFT_CENTER,
            &Txt::new(msg, 13.0).color(theme::fg_2()),
            inner.width(),
        );
        let sub = if let Some(since) = hm.collecting_since {
            orbiters_i18n::tr!(
                "Collecting since {date}. VRCX and VRCX-0 history are read automatically when installed.",
                date = fmt_date(since)
            )
        } else {
            tr("Orbiters records when friends come online from now on, and reads VRCX or VRCX-0 history automatically when installed.").to_string()
        };
        let job = Txt::new(sub, 12.0).color(theme::fg_3()).line_height(17.0).job(inner.width());
        let galley = p.layout_job(job);
        p.galley(pos2(inner.left(), y + 36.0), galley, theme::fg_3());
        return picked;
    }

    // 3. Honest short-history banner when history is shorter than the selected period.
    if hm.partial_history {
        if let Some(since) = hm.collecting_since {
            let line = orbiters_i18n::tr!("Collecting since {date}", date = fmt_date(since));
            widgets::icon(&p, pos2(inner.left() + 6.0, y + 9.0), icons::INFO, 12.0, theme::fg_3());
            widgets::text_truncated(
                &p,
                pos2(inner.left() + 19.0, y + 9.0),
                Align2::LEFT_CENTER,
                &Txt::new(line, 11.5).color(theme::fg_3()),
                inner.width() - 22.0,
            );
            y += 20.0;
        }
    }

    // 4. Friend summary + weighting badge.
    let summary = friend_summary(hm);
    let badge_w = if hm.weighted_recent {
        let btxt = Txt::new(tr("Past 30 days weigh 2×"), 11.0).weight(weight::MEDIUM).color(FRIEND_ACCENT);
        let bw = widgets::text_size(ui, &btxt).x + 14.0;
        let br = Rect::from_min_size(pos2(inner.right() - bw, y + 1.0), vec2(bw, 19.0));
        p.rect_filled(br, theme::radius(9.0), theme::alpha(FRIEND_ACCENT, 0.14));
        widgets::text(&p, br.center(), Align2::CENTER_CENTER, &btxt);
        ui.interact(br, Id::unique("presence-weight-tip"), Sense::hover())
            .on_hover_text(tr("In the 3-month view, the past 30 days count twice as much as earlier days."));
        bw + 8.0
    } else {
        0.0
    };
    widgets::text_truncated(
        &p,
        pos2(inner.left(), y + 10.0),
        Align2::LEFT_CENTER,
        &Txt::new(summary, 12.5).color(theme::fg_2()),
        (inner.width() - badge_w).max(80.0),
    );
    y += 22.0;

    // 4. Friend 7×24 heatmap grid.
    let grid_rect = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 110.0));
    draw_desktop_grid(ui, grid_rect, hm, false, "modal-friend-grid"); // i18n: not shown (egui id)
    y += 110.0;

    draw_hour_axis(&p, Rect::from_min_size(pos2(inner.left() + 34.0, y), vec2(inner.width() - 34.0, 16.0)));
    y += 18.0;

    // Legend row (`Less` [swatches] `More`).
    draw_legend(&p, ui, pos2(inner.right(), y + 7.0), false);
    y += 18.0;

    // 5. Divider + Common presence section.
    p.line_segment([pos2(inner.left(), y + 5.0), pos2(inner.right(), y + 5.0)], Stroke::new(1.0, theme::white(0.07)));
    y += 14.0;

    let ov_cy = y + 10.0;
    let ov_title = widgets::text(
        &p,
        pos2(inner.left(), ov_cy),
        Align2::LEFT_CENTER,
        &Txt::new(tr("Common presence"), 13.5).weight(weight::SEMIBOLD),
    );
    if hm.has_owner_data {
        let pct_str = format!("{}%", hm.overlap_percent);
        let pct_txt = Txt::new(&pct_str, 13.0)
            .weight(weight::SEMIBOLD)
            .color(if hm.overlap_percent > 0 { OVERLAP_ACCENT } else { theme::fg_3() });
        let pct_r = widgets::text(&p, pos2(ov_title.right() + 10.0, ov_cy), Align2::LEFT_CENTER, &pct_txt);
        let bar_left = pct_r.right() + 10.0;
        let bar_w = (inner.right() - bar_left).max(40.0);
        let bar = Rect::from_min_size(pos2(bar_left, ov_cy - 3.5), vec2(bar_w, 7.0));
        p.rect_filled(bar, theme::radius(3.5), theme::white(0.07));
        if hm.overlap_percent > 0 {
            let fill_w = (bar_w * hm.overlap_percent as f32 / 100.0).max(7.0).min(bar_w);
            p.rect_filled(Rect::from_min_size(bar.min, vec2(fill_w, 7.0)), theme::radius(3.5), OVERLAP_ACCENT);
        }
    }
    y += 28.0;

    let ov_sum = overlap_summary(hm);
    widgets::text_truncated(
        &p,
        pos2(inner.left(), y + 9.0),
        Align2::LEFT_CENTER,
        &Txt::new(ov_sum, 12.5).color(theme::fg_2()),
        inner.width(),
    );
    y += 22.0;

    if hm.has_owner_data && !hm.overlap.is_empty() {
        let ov_grid = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 110.0));
        draw_desktop_grid(ui, ov_grid, hm, true, "modal-overlap-grid"); // i18n: not shown (egui id)
        y += 110.0;
        draw_hour_axis(&p, Rect::from_min_size(pos2(inner.left() + 34.0, y), vec2(inner.width() - 34.0, 16.0)));
        y += 18.0;
    }

    // 6. Footer: collecting since / sources.
    let note = coverage_note(hm);
    if !note.is_empty() {
        widgets::icon(&p, pos2(inner.left() + 6.0, y + 10.0), icons::INFO, 12.0, theme::fg_4());
        widgets::text_truncated(
            &p,
            pos2(inner.left() + 18.0, y + 10.0),
            Align2::LEFT_CENTER,
            &Txt::new(note, 11.5).color(theme::fg_3()),
            inner.width() - 20.0,
        );
    }

    picked
}

fn draw_loading_bars(ui: &mut Ui, r: Rect) {
    let p = ui.painter();
    let t = ((anim::working(ui.ctx()) * 0.8) % 1.0) as f32;
    for (i, w) in [0.92f32, 0.78, 0.56].iter().enumerate() {
        let bar = Rect::from_min_size(r.left_top() + vec2(0.0, i as f32 * 18.0), vec2(r.width() * w, 10.0));
        let a = 0.05 + 0.04 * ((t * std::f32::consts::TAU + i as f32).sin() * 0.5 + 0.5);
        p.rect_filled(bar, theme::radius(5.0), theme::white(a));
    }
}

fn draw_desktop_grid(ui: &mut Ui, r: Rect, hm: &PresenceHeatmap, overlap: bool, id_salt: &str) {
    let p = ui.painter().clone();
    let grid: &HeatmapGrid = if overlap { &hm.overlap } else { &hm.friend };
    let label_w = 34.0;
    let gap = 2.0;
    let grid_left = r.left() + label_w;
    let grid_w = (r.width() - label_w).max(24.0);
    let cell_w = (grid_w - gap * (HOURS - 1) as f32) / HOURS as f32;
    let cell_h = (r.height() - gap * (DAYS - 1) as f32) / DAYS as f32;
    let empty = theme::white(0.05);

    let pointer = ui.ctx().input(|i| i.pointer.hover_pos());
    let mut hovered_cell: Option<(u8, u8, Rect)> = None;

    for day in 0..DAYS as u8 {
        let cy = r.top() + day as f32 * (cell_h + gap);
        widgets::text(
            &p,
            pos2(r.left() + label_w - 6.0, cy + cell_h * 0.5),
            Align2::RIGHT_CENTER,
            &Txt::new(day_short(day), 10.5).color(theme::fg_3()),
        );
        for hour in 0..HOURS as u8 {
            let cx = grid_left + hour as f32 * (cell_w + gap);
            let cell = Rect::from_min_size(pos2(cx, cy), vec2(cell_w, cell_h));
            let val = grid.intensity_at(day, hour);
            let fill = if overlap { overlap_color(val, empty) } else { friend_color(val, empty) };
            p.rect_filled(cell, theme::radius(3.0), fill);
            if pointer.is_some_and(|pt| cell.contains(pt)) {
                hovered_cell = Some((day, hour, cell));
            }
        }
    }

    let grid_hit = Rect::from_min_max(pos2(grid_left, r.top()), r.max);
    let resp = ui.interact(grid_hit, Id::unique((id_salt, &hm.person)), Sense::hover());
    if let Some((day, hour, cell)) = hovered_cell {
        if resp.hovered() {
            p.rect_stroke(cell.expand(0.5), theme::radius(3.0), Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Outside);
            let tip = cell_tooltip(hm, overlap, day, hour);
            resp.on_hover_text(tip);
        }
    }
}

fn draw_hour_axis(p: &Painter, r: Rect) {
    let gap = 2.0;
    let cell_w = (r.width() - gap * (HOURS - 1) as f32) / HOURS as f32;
    for h in (0..HOURS).step_by(3) {
        let x = r.left() + h as f32 * (cell_w + gap) + cell_w * 0.5;
        widgets::text(
            p,
            pos2(x, r.center().y),
            Align2::CENTER_CENTER,
            &Txt::new(format!("{h:02}:00"), 10.0).color(theme::fg_4()),
        );
    }
}

fn draw_legend(p: &Painter, ui: &Ui, right_center: Pos2, overlap: bool) {
    let empty = theme::white(0.05);
    let more = Txt::new(tr("More"), 10.5).color(theme::fg_4());
    let more_w = widgets::text_size(ui, &more).x;
    let mut x = right_center.x - more_w;
    widgets::text(p, pos2(x, right_center.y), Align2::LEFT_CENTER, &more);
    x -= 6.0;
    for &lvl in [255u8, 190, 125, 65, 0].iter() {
        x -= 10.0;
        let sw = Rect::from_min_size(pos2(x, right_center.y - 5.0), vec2(10.0, 10.0));
        let fill = if overlap { overlap_color(lvl, empty) } else { friend_color(lvl, empty) };
        p.rect_filled(sw, theme::radius(2.5), fill);
        x -= 3.0;
    }
    let less = Txt::new(tr("Less"), 10.5).color(theme::fg_4());
    let less_w = widgets::text_size(ui, &less).x;
    widgets::text(p, pos2(x - 3.0 - less_w, right_center.y), Align2::LEFT_CENTER, &less);
}
