//! Orbiters' presence heatmap visual language, colour-blind-safe ramps, localized labels, and desktop modal card
//! (shared with the overlay's Social sheet).

use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Painter, Pos2, Rect, Sense, Stroke, Ui};
use orbiters_core::presence_history::{HeatmapGrid, Period, PresenceHeatmap, Sources, DAYS, HOURS};
use orbiters_i18n::{fill, tr, tr_ctx, tr_n};
use orbiters_ui::anim;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// Colour-blind-safe luminance-monotonic ramp for Friend Presence (mid-teal -> Orbiters mint-cyan -> ice-mint).
/// Starts well above observed-zero luminance on both desktop and overlay composited backgrounds, and separates
/// cleanly from [`overlap_color`] under deuteranopia, protanopia, tritanopia, and grayscale.
pub fn friend_color(intensity: u8, known_zero: Color32) -> Color32 {
    if intensity == 0 {
        return known_zero;
    }
    let t = (intensity.saturating_sub(1)) as f32 / 254.0;
    const S0: Color32 = Color32::from_rgb(0x1d, 0x64, 0x72);
    const S1: Color32 = Color32::from_rgb(0x22, 0x98, 0xa3);
    const S2: Color32 = Color32::from_rgb(0x3e, 0xd1, 0xbd);
    const S3: Color32 = Color32::from_rgb(0xb6, 0xfb, 0xf2);
    ramp4(S0, S1, S2, S3, t)
}

/// Colour-blind-safe luminance-monotonic ramp for Common Presence (warm ochre -> bright amber -> sunlit gold).
/// Starts well above observed-zero luminance on both desktop and overlay composited backgrounds.
pub fn overlap_color(intensity: u8, known_zero: Color32) -> Color32 {
    if intensity == 0 {
        return known_zero;
    }
    let t = (intensity.saturating_sub(1)) as f32 / 254.0;
    const S0: Color32 = Color32::from_rgb(0x7e, 0x51, 0x20);
    const S1: Color32 = Color32::from_rgb(0xbd, 0x79, 0x25);
    const S2: Color32 = Color32::from_rgb(0xf2, 0xae, 0x42);
    const S3: Color32 = Color32::from_rgb(0xff, 0xeb, 0xb3);
    ramp4(S0, S1, S2, S3, t)
}

/// Quiet recessed fill for an UNKNOWN (never observed) cell.
pub fn unknown_fill(on_overlay: bool) -> Color32 {
    if on_overlay {
        Color32::from_black_alpha(64)
    } else {
        theme::black(0.22)
    }
}

/// Subtle outline for an UNKNOWN (never observed) cell so it reads distinctly from an observed 0% cell.
pub fn unknown_stroke(on_overlay: bool) -> Stroke {
    let col = if on_overlay {
        Color32::from_white_alpha(28)
    } else {
        theme::white(0.11)
    };
    Stroke::new(0.75, col)
}

/// Solid neutral muted fill for an OBSERVED ZERO (0% online during observed time) cell.
pub fn known_zero_fill(on_overlay: bool) -> Color32 {
    if on_overlay {
        Color32::from_white_alpha(26)
    } else {
        theme::white(0.08)
    }
}

/// Fill and optional stroke for one cell `(day, hour)`, distinguishing unknown, observed zero, and positive shares.
pub fn cell_style(grid: &HeatmapGrid, day: u8, hour: u8, overlap: bool, on_overlay: bool) -> (Color32, Option<Stroke>) {
    if !grid.is_observed(day, hour) {
        return (unknown_fill(on_overlay), Some(unknown_stroke(on_overlay)));
    }
    let val = grid.intensity_at(day, hour);
    let kz = known_zero_fill(on_overlay);
    let fill = if overlap { overlap_color(val, kz) } else { friend_color(val, kz) };
    (fill, None)
}

/// Absolute legend swatch intensities representing `0%`, `25%`, `50%`, `75%`, `100%` on the perceptual scale.
pub const LEGEND_LEVELS: [u8; 5] = [0, 91, 152, 206, 255];

/// Accent colour used for common-presence badges and progress bar.
pub const OVERLAP_ACCENT: Color32 = Color32::from_rgb(0xf2, 0xae, 0x42);
/// Accent colour used for friend-presence highlights.
pub const FRIEND_ACCENT: Color32 = Color32::from_rgb(0x3e, 0xd1, 0xbd);

fn ramp4(s0: Color32, s1: Color32, s2: Color32, s3: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.35 {
        theme::mix(s0, s1, t / 0.35)
    } else if t < 0.70 {
        theme::mix(s1, s2, (t - 0.35) / 0.35)
    } else {
        theme::mix(s2, s3, (t - 0.70) / 0.30)
    }
}

/// Short weekday label (`0` = Mon .. `6` = Sun).
pub fn day_short(day: u8) -> &'static str {
    match day % 7 {
        0 => tr("Mon"),
        1 => tr("Tue"),
        2 => tr("Wed"),
        3 => tr("Thu"),
        4 => tr("Fri"),
        5 => tr("Sat"),
        _ => tr("Sun"),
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
        Period::All => tr("All"),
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

/// Formats a Unix timestamp as a localized short calendar date (e.g. `1 Dec 2026`, `1 déc. 2026`, `2026年12月1日`).
pub fn fmt_date(unix_secs: i64) -> String {
    let off = orbiters_core::presence_history::local_utc_offset_secs(unix_secs);
    let offset = time::UtcOffset::from_whole_seconds(off).unwrap_or(time::UtcOffset::UTC);
    let Ok(dt) = time::OffsetDateTime::from_unix_timestamp(unix_secs).map(|d| d.to_offset(offset)) else {
        return String::new();
    };
    let month = match dt.month() {
        time::Month::January => tr("Jan"),
        time::Month::February => tr("Feb"),
        time::Month::March => tr("Mar"),
        time::Month::April => tr("Apr"),
        time::Month::May => tr("May"),
        time::Month::June => tr("Jun"),
        time::Month::July => tr("Jul"),
        time::Month::August => tr("Aug"),
        time::Month::September => tr("Sep"),
        time::Month::October => tr("Oct"),
        time::Month::November => tr("Nov"),
        time::Month::December => tr("Dec"),
    };
    orbiters_i18n::tr!("{day} {month} {year}", day = dt.day(), month = month, year = dt.year())
}

/// Hover/laser tooltip text for a single `(day, hour)` cell, distinguishing unknown, observed zero, and positive shares.
pub fn cell_tooltip(hm: &PresenceHeatmap, overlap: bool, day: u8, hour: u8) -> String {
    let grid = if overlap { &hm.overlap } else { &hm.friend };
    let d = day_short(day);
    let from = fmt_hour(hour);
    let to = fmt_hour(hour + 1);
    if !grid.is_observed(day, hour) {
        return orbiters_i18n::tr!("{day} · {from}–{to} · No data recorded for this hour", day = d, from = from, to = to);
    }
    let pct = grid.share_at(day, hour);
    if overlap {
        if pct > 0 {
            orbiters_i18n::tr!("{day} · {from}–{to} · Both in VRChat {pct}% of the recorded time", day = d, from = from, to = to, pct = pct)
        } else {
            orbiters_i18n::tr!("{day} · {from}–{to} · Never both in VRChat while recorded", day = d, from = from, to = to)
        }
    } else if pct > 0 {
        orbiters_i18n::tr!("{day} · {from}–{to} · In VRChat {pct}% of the recorded time", day = d, from = from, to = to, pct = pct)
    } else {
        orbiters_i18n::tr!("{day} · {from}–{to} · Not in VRChat while recorded", day = d, from = from, to = to)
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

/// Plain-word common presence headline stating the denominator (`You were in VRChat for 10% of their playtime`).
pub fn overlap_headline(hm: &PresenceHeatmap) -> String {
    if !hm.has_owner_data {
        return tr("Play VRChat with Orbiters running to measure common presence.").to_string();
    }
    orbiters_i18n::tr!("You were in VRChat for {pct}% of their playtime", pct = hm.overlap_percent)
}

/// Summary line for common presence (`Best overlap: Sun, 21:00–23:00`).
pub fn overlap_summary(hm: &PresenceHeatmap) -> String {
    if !hm.has_owner_data {
        return String::new();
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
    let has_ov_sub = !overlap_summary(hm).is_empty();
    let mut h = 14.0 + 28.0 + if has_short_banner { 20.0 } else { 0.0 } + 22.0 + 20.0 + 110.0 + 18.0; // header + short banner + summary + readout/legend + friend grid + axis
    h += 14.0 + 28.0 + 20.0 + if has_ov_sub { 18.0 } else { 0.0 }; // divider + common presence bar + headline + best overlap
    if has_overlap_grid {
        h += 20.0 + 110.0 + 18.0; // overlap readout/legend + overlap grid + axis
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
                "Collecting since {date}. VRCX, VRCX-0, and VRCNext history are read automatically when installed.",
                date = fmt_date(since)
            )
        } else {
            tr("Orbiters records when friends come online from now on, and reads VRCX, VRCX-0, or VRCNext history automatically when installed.").to_string()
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

    // 4. Friend stationary readout + absolute legend above grid, then Friend 7×24 heatmap grid.
    let friend_readout_y = y + 9.0;
    let friend_grid_rect = Rect::from_min_size(pos2(inner.left(), y + 20.0), vec2(inner.width(), 110.0));
    let friend_hover = draw_desktop_grid(ui, friend_grid_rect, hm, false, "modal-friend-grid"); // i18n: not shown (egui id)
    let friend_leg_left = draw_legend(&p, ui, pos2(inner.right(), friend_readout_y), false);
    let friend_ro = match friend_hover {
        Some((d, h)) => (cell_tooltip(hm, false, d, h), theme::fg()),
        None => (tr("Point at a cell for details").to_string(), theme::fg_4()),
    };
    widgets::text_truncated(
        &p,
        pos2(inner.left(), friend_readout_y),
        Align2::LEFT_CENTER,
        &Txt::new(friend_ro.0, 11.0).color(friend_ro.1),
        (friend_leg_left - inner.left() - 8.0).max(60.0),
    );
    y += 20.0 + 110.0;

    draw_hour_axis(&p, Rect::from_min_size(pos2(inner.left() + 34.0, y), vec2(inner.width() - 34.0, 16.0)));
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

    // Plain-word headline explaining the percentage denominator.
    widgets::text_truncated(
        &p,
        pos2(inner.left(), y + 8.0),
        Align2::LEFT_CENTER,
        &Txt::new(overlap_headline(hm), 12.5).color(theme::fg_2()),
        inner.width(),
    );
    y += 20.0;

    let ov_sum = overlap_summary(hm);
    if !ov_sum.is_empty() {
        widgets::text_truncated(
            &p,
            pos2(inner.left(), y + 7.0),
            Align2::LEFT_CENTER,
            &Txt::new(ov_sum, 11.5).color(theme::fg_3()),
            inner.width(),
        );
        y += 18.0;
    }

    if hm.has_owner_data && !hm.overlap.is_empty() {
        let ov_readout_y = y + 9.0;
        let ov_grid = Rect::from_min_size(pos2(inner.left(), y + 20.0), vec2(inner.width(), 110.0));
        let ov_hover = draw_desktop_grid(ui, ov_grid, hm, true, "modal-overlap-grid"); // i18n: not shown (egui id)
        let ov_leg_left = draw_legend(&p, ui, pos2(inner.right(), ov_readout_y), true);
        let ov_ro = match ov_hover {
            Some((d, h)) => (cell_tooltip(hm, true, d, h), theme::fg()),
            None => (tr("Point at a cell for details").to_string(), theme::fg_4()),
        };
        widgets::text_truncated(
            &p,
            pos2(inner.left(), ov_readout_y),
            Align2::LEFT_CENTER,
            &Txt::new(ov_ro.0, 11.0).color(ov_ro.1),
            (ov_leg_left - inner.left() - 8.0).max(60.0),
        );
        y += 20.0 + 110.0;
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

fn draw_desktop_grid(ui: &mut Ui, r: Rect, hm: &PresenceHeatmap, overlap: bool, id_salt: &str) -> Option<(u8, u8)> {
    let p = ui.painter().clone();
    let grid: &HeatmapGrid = if overlap { &hm.overlap } else { &hm.friend };
    let label_w = 34.0;
    let gap = 2.0;
    let grid_left = r.left() + label_w;
    let grid_w = (r.width() - label_w).max(24.0);
    let cell_w = (grid_w - gap * (HOURS - 1) as f32) / HOURS as f32;
    let cell_h = (r.height() - gap * (DAYS - 1) as f32) / DAYS as f32;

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
            let (fill, stroke) = cell_style(grid, day, hour, overlap, false);
            p.rect_filled(cell, theme::radius(3.0), fill);
            if let Some(st) = stroke {
                p.rect_stroke(cell, theme::radius(3.0), st, egui::StrokeKind::Inside);
            }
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
            return Some((day, hour));
        }
    }
    None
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

/// Draws the absolute scale legend (`[unknown] No data  0% [swatches] 100%`) right-aligned at `right_center`.
/// Returns the left edge x coordinate so a stationary readout beside it never collides.
fn draw_legend(p: &Painter, ui: &Ui, right_center: Pos2, overlap: bool) -> f32 {
    let kz = known_zero_fill(false);
    let max_txt = Txt::new("100%", 10.0).color(theme::fg_4());
    let max_w = widgets::text_size(ui, &max_txt).x;
    let mut x = right_center.x - max_w;
    widgets::text(p, pos2(x, right_center.y), Align2::LEFT_CENTER, &max_txt);
    x -= 5.0;
    for &lvl in LEGEND_LEVELS.iter().rev() {
        x -= 9.5;
        let sw = Rect::from_min_size(pos2(x, right_center.y - 4.75), vec2(9.5, 9.5));
        let fill = if overlap { overlap_color(lvl, kz) } else { friend_color(lvl, kz) };
        p.rect_filled(sw, theme::radius(2.0), fill);
        x -= 2.5;
    }
    let zero_txt = Txt::new("0%", 10.0).color(theme::fg_4());
    let zero_w = widgets::text_size(ui, &zero_txt).x;
    x -= 2.5 + zero_w;
    widgets::text(p, pos2(x, right_center.y), Align2::LEFT_CENTER, &zero_txt);

    // Unknown (No data) swatch + label.
    x -= 10.0;
    let nd_txt = Txt::new(tr("No data"), 10.0).color(theme::fg_4());
    let nd_w = widgets::text_size(ui, &nd_txt).x;
    x -= nd_w;
    widgets::text(p, pos2(x, right_center.y), Align2::LEFT_CENTER, &nd_txt);
    x -= 4.0 + 9.5;
    let unk = Rect::from_min_size(pos2(x, right_center.y - 4.75), vec2(9.5, 9.5));
    p.rect_filled(unk, theme::radius(2.0), unknown_fill(false));
    p.rect_stroke(unk, theme::radius(2.0), unknown_stroke(false), egui::StrokeKind::Inside);
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn composite_over(fg: Color32, bg: Color32) -> [f32; 3] {
        let a = fg.a() as f32 / 255.0;
        let ch = |f: u8, b: u8| {
            // egui stores premultiplied RGBA when constructed via gamma_multiply / from_white_alpha / from_black_alpha.
            let fc = f as f32 / 255.0;
            let bc = b as f32 / 255.0;
            (fc + bc * (1.0 - a)).clamp(0.0, 1.0)
        };
        [ch(fg.r(), bg.r()), ch(fg.g(), bg.g()), ch(fg.b(), bg.b())]
    }

    fn relative_luminance(rgb: [f32; 3]) -> f32 {
        let lin = |c: f32| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
    }

    #[test]
    fn palette_luminance_is_strictly_monotonic_and_distinct_on_both_composited_backgrounds() {
        let desktop_base = theme::surface_strong();
        let desktop_soft = composite_over(theme::surface_soft(), desktop_base);
        let desktop_bg = Color32::from_rgb(
            (desktop_soft[0] * 255.0).round() as u8,
            (desktop_soft[1] * 255.0).round() as u8,
            (desktop_soft[2] * 255.0).round() as u8,
        );
        let overlay_bg = theme::ink_900();

        for (name, on_overlay, bg) in [("desktop", false, desktop_bg), ("overlay", true, overlay_bg)] {
            let lum_unk = relative_luminance(composite_over(unknown_fill(on_overlay), bg));
            let kz = known_zero_fill(on_overlay);
            let lum_zero = relative_luminance(composite_over(kz, bg));
            assert!(
                lum_zero > lum_unk + 0.005,
                "{name}: observed zero ({lum_zero:.4}) must be brighter than unknown ({lum_unk:.4})"
            );

            for (ramp_name, overlap) in [("friend", false), ("overlap", true)] {
                let mut prev_lum = lum_zero;
                for &lvl in &[1u8, 64, 128, 192, 255] {
                    let c = if overlap { overlap_color(lvl, kz) } else { friend_color(lvl, kz) };
                    let lum = relative_luminance(composite_over(c, bg));
                    if lvl == 1 {
                        assert!(
                            lum > lum_zero + 0.04,
                            "{name}/{ramp_name}: lowest nonempty ({lum:.4}) must be clearly distinct from observed zero ({lum_zero:.4})"
                        );
                    } else {
                        assert!(
                            lum > prev_lum + 0.02,
                            "{name}/{ramp_name}: step {lvl} ({lum:.4}) must increase over previous ({prev_lum:.4})"
                        );
                    }
                    prev_lum = lum;
                }
            }
        }
    }

    #[test]
    fn weekdays_months_periods_dates_and_labels_translate_in_every_locale() {
        use orbiters_i18n::{in_language, Language};

        let ts = 1_796_126_400; // 2026-12-01 12:00 UTC
        let sample = orbiters_core::presence_history::sample_heatmap("usr_i18n", Period::Days90, ts);

        for lang in [Language::Fr, Language::Ja, Language::Es, Language::PtBr] {
            in_language(lang, || {
                for d in 0..7 {
                    let s = day_short(d);
                    let en = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][d as usize];
                    assert_ne!(s, en, "{lang:?}: weekday {en} must translate (got {s:?})");
                }
                assert_ne!(period_short(Period::All), "All", "{lang:?}: All pill must translate");
                assert_ne!(period_short(Period::Days7), "7d", "{lang:?}: 7d pill must translate");
                assert_ne!(period_short(Period::Days365), "1y", "{lang:?}: 1y pill must translate");

                let date_str = fmt_date(ts);
                assert!(!date_str.contains("Dec"), "{lang:?}: date should use localized month, got {date_str:?}");
                if lang == Language::Ja {
                    assert!(date_str.contains("年") && date_str.contains("月") && date_str.contains("日"), "ja date should use Y年M月D日, got {date_str:?}");
                }

                let headline = overlap_headline(&sample);
                assert!(!headline.contains("You were in VRChat"), "{lang:?}: overlap headline must translate, got {headline:?}");

                let unk_tip = cell_tooltip(&sample, false, 0, 4);
                assert!(!unk_tip.contains("No data recorded"), "{lang:?}: unknown tooltip must translate, got {unk_tip:?}");

                let pos_tip = cell_tooltip(&sample, false, 5, 22);
                assert!(!pos_tip.contains("of the recorded time"), "{lang:?}: positive tooltip must translate, got {pos_tip:?}");
            });
        }
    }
}
