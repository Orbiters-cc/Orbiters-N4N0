//! Orbiters' presence heatmap visual language, flat theme-derived ramps, localized labels, and desktop modal card
//! (shared with the overlay's Social sheet).

use egui::text::{LayoutJob, TextFormat};
use egui::{pos2, vec2, Align2, Color32, Id, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder};
use orbiters_core::presence_history::{HeatmapGrid, Period, PresenceHeatmap, Sources, DAYS, HOURS};
use orbiters_i18n::{fill, tr, tr_ctx, tr_n};
use orbiters_ui::anim;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, SegOption};

/// App accent green (same constant as Join / Play buttons) for Friend Presence.
pub fn friend_accent() -> Color32 {
    theme::accent()
}

/// App violet (same theme family as the Socials tab and friend names) for Common Presence.
pub const OVERLAP_ACCENT: Color32 = theme::VIOLET;

/// Five flat alpha steps over the card surface for Friend Presence, ending at the plain accent itself.
const FRIEND_STEPS: [f32; 5] = [0.34, 0.50, 0.66, 0.83, 1.0];

/// Five flat alpha steps over the card surface for Common Presence (violet), ending at the plain violet itself.
const OVERLAP_STEPS: [f32; 5] = [0.46, 0.60, 0.74, 0.87, 1.0];

/// Quantizes a positive intensity (`1..=255`) into one of five flat step indices (`0..=4`).
fn step_index(intensity: u8) -> usize {
    (((intensity.saturating_sub(1)) as usize * 5) / 255).min(4)
}

/// Flat five-step ramp for Friend Presence from the app's accent green over the card surface.
/// The top step is the plain accent itself, never lighter than it.
pub fn friend_color(intensity: u8, known_zero: Color32) -> Color32 {
    if intensity == 0 {
        return known_zero;
    }
    let a = FRIEND_STEPS[step_index(intensity)];
    let accent = friend_accent();
    if a >= 1.0 {
        accent
    } else {
        theme::alpha(accent, a)
    }
}

/// Flat five-step ramp for Common Presence from the app's violet over the card surface.
/// The top step is the plain violet itself, never lighter than it.
pub fn overlap_color(intensity: u8, known_zero: Color32) -> Color32 {
    if intensity == 0 {
        return known_zero;
    }
    let a = OVERLAP_STEPS[step_index(intensity)];
    if a >= 1.0 {
        OVERLAP_ACCENT
    } else {
        theme::alpha(OVERLAP_ACCENT, a)
    }
}

/// Empty (transparent) fill for an UNKNOWN (never observed) cell so it stays quieter than observed 0%.
pub fn unknown_fill(_on_overlay: bool) -> Color32 {
    Color32::TRANSPARENT
}

/// Quiet muted colour for the small centred dot marking an UNKNOWN (never observed) cell.
pub fn unknown_dot_color(on_overlay: bool) -> Color32 {
    if on_overlay {
        Color32::from_white_alpha(38)
    } else {
        theme::white(0.14)
    }
}

/// Radius of the centred dot for an UNKNOWN cell (diameter about a fifth of `cell_side`, at least 2 px).
pub fn unknown_dot_radius(cell_side: f32) -> f32 {
    (cell_side * 0.20).max(2.0) * 0.5
}

/// Quiet slightly-lifted surface fill for an OBSERVED ZERO (0% online during observed time) cell.
pub fn known_zero_fill(on_overlay: bool) -> Color32 {
    if on_overlay {
        Color32::from_white_alpha(30)
    } else {
        theme::white(0.06)
    }
}

/// Fill colour for an observed cell `(day, hour)`, or `None` when unobserved (drawn as a small centred dot, or omitted
/// in micro-grids).
pub fn cell_fill(grid: &HeatmapGrid, day: u8, hour: u8, overlap: bool, on_overlay: bool) -> Option<Color32> {
    if !grid.is_observed(day, hour) {
        return None;
    }
    let val = grid.intensity_at(day, hour);
    let kz = known_zero_fill(on_overlay);
    Some(if overlap { overlap_color(val, kz) } else { friend_color(val, kz) })
}

/// Five legend swatch intensities from observed 0% ("Less") up to the plain accent ("More").
pub const LEGEND_LEVELS: [u8; 5] = [0, 40, 110, 180, 255];

/// Hour axis ticks shown below the 24-hour grid (end of day is implied).
pub const AXIS_HOURS: [u8; 4] = [0, 6, 12, 18];

/// Square cell geometry for a 7×24 grid filling `width` (including the weekday label gutter `label_w`) with an even
/// gap horizontally and vertically. Returns `(cell_side, total_grid_height, corner_radius)`.
pub fn grid_metrics(width: f32, label_w: f32, gap: f32) -> (f32, f32, f32) {
    let grid_w = (width - label_w).max(24.0);
    let cell = ((grid_w - gap * (HOURS - 1) as f32) / HOURS as f32).max(2.0);
    let grid_h = cell * DAYS as f32 + gap * (DAYS - 1) as f32;
    let radius = (cell * 0.25).clamp(1.0, 8.0);
    (cell, grid_h, radius)
}

/// Local `(weekday 0=Mon..6=Sun, hour 0..23)` for a Unix timestamp, matching the heatmap's local-time binning.
pub fn local_day_hour(unix_secs: i64) -> Option<(u8, u8)> {
    let off = orbiters_core::presence_history::local_utc_offset_secs(unix_secs);
    let offset = time::UtcOffset::from_whole_seconds(off).ok()?;
    let dt = time::OffsetDateTime::from_unix_timestamp(unix_secs).ok()?.to_offset(offset);
    Some((dt.weekday().number_days_from_monday(), dt.hour()))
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

/// Legend low-end label ("Less").
pub fn legend_less() -> &'static str {
    tr_ctx("heatmap legend", "Less")
}

/// Legend high-end label ("More").
pub fn legend_more() -> &'static str {
    tr_ctx("heatmap legend", "More")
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

/// Appends a localized template string to `job`, drawing literal text in `muted_fmt` and substituted `{key}` values
/// in `value_fmt`, preserving each locale's exact word order.
fn append_template(
    job: &mut LayoutJob,
    template: &str,
    values: &[(&str, &str)],
    muted_fmt: &TextFormat,
    value_fmt: &TextFormat,
) {
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        if open > 0 {
            job.append(&rest[..open], 0.0, muted_fmt.clone());
        }
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            job.append(&rest[open..], 0.0, muted_fmt.clone());
            return;
        };
        let key = &after[..close];
        if let Some((_, val)) = values.iter().find(|(k, _)| *k == key) {
            job.append(val, 0.0, value_fmt.clone());
        } else {
            job.append(&rest[open..open + 1 + close + 1], 0.0, muted_fmt.clone());
        }
        rest = &after[close + 1..];
    }
    if !rest.is_empty() {
        job.append(rest, 0.0, muted_fmt.clone());
    }
}

/// Line 2 of the Activity head: plain text in muted colour with the values (day, peak range, session count) in normal
/// text colour, followed by the recency weighting note when active.
pub fn facts_line_job(hm: &PresenceHeatmap, muted_fmt: TextFormat, value_fmt: TextFormat, max_w: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = max_w.max(40.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');

    let mut any = false;
    match (hm.peak_day, hm.peak_hours) {
        (Some(day), Some((s, e))) => {
            let d = day_short(day);
            let rng = fmt_range(s, e);
            let k_day = "day"; // i18n: not shown
            let k_range = "range"; // i18n: not shown
            append_template(
                &mut job,
                tr("Most active: {day} · Peak {range}"),
                &[(k_day, d), (k_range, &rng)],
                &muted_fmt,
                &value_fmt,
            );
            any = true;
        }
        (Some(day), None) => {
            let d = day_short(day);
            let k_day = "day"; // i18n: not shown
            append_template(&mut job, tr("Most active: {day}"), &[(k_day, d)], &muted_fmt, &value_fmt);
            any = true;
        }
        _ => {}
    }

    if any {
        job.append(" · ", 0.0, muted_fmt.clone());
    }
    let count_s = hm.session_count.to_string();
    let k_count = "count"; // i18n: not shown
    append_template(
        &mut job,
        &tr_n("{count} session", "{count} sessions", hm.session_count as u64),
        &[(k_count, &count_s)],
        &muted_fmt,
        &value_fmt,
    );

    if hm.weighted_recent {
        job.append(" · ", 0.0, muted_fmt.clone());
        job.append(tr("Past 30 days weigh 2×"), 0.0, muted_fmt);
    }
    job
}

/// Common presence best-overlap line with muted label and normal-coloured day/range value.
pub fn overlap_summary_job(
    hm: &PresenceHeatmap,
    muted_fmt: TextFormat,
    value_fmt: TextFormat,
    max_w: f32,
) -> Option<LayoutJob> {
    if !hm.has_owner_data {
        return None;
    }
    let mut job = LayoutJob::default();
    job.wrap.max_width = max_w.max(40.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    match hm.peak_overlap {
        Some((day, s, e)) if hm.overlap_percent > 0 => {
            let d = day_short(day);
            let rng = fmt_range(s, e);
            let k_day = "day"; // i18n: not shown
            let k_range = "range"; // i18n: not shown
            append_template(
                &mut job,
                tr("Best overlap: {day}, {range}"),
                &[(k_day, d), (k_range, &rng)],
                &muted_fmt,
                &value_fmt,
            );
        }
        _ => {
            job.append(tr("No common presence recorded in this period."), 0.0, muted_fmt);
        }
    }
    Some(job)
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
    parts.extend(orbiters_core::history_import::names_of(sources.others));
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

// Desktop modal card layout constants (matches `place_card`: 16 px squircle, `theme::surface_soft()`, 12–14 px inner pad).
const CARD_PAD_X: f32 = 14.0;
const CARD_PAD_Y: f32 = 12.0;
const DESK_LABEL_W: f32 = 34.0;
const DESK_GAP: f32 = 3.0;
const HEAD_H: f32 = 36.0;
const HEAD_GAP: f32 = 6.0;
const FACTS_H: f32 = 20.0;
const SHORT_NOTICE_H: f32 = 18.0;
const GRID_TOP_GAP: f32 = 10.0;
const AXIS_H: f32 = 18.0;
const LEGEND_H: f32 = 18.0;
const SECTION_GAP: f32 = 20.0;
const OV_HEAD_H: f32 = 26.0;
const OV_BAR_H: f32 = 6.0;
const OV_BAR_GAP: f32 = 8.0;
const OV_LINE_H: f32 = 18.0;
const FOOTER_TOP_GAP: f32 = 10.0;
const FOOTER_H: f32 = 16.0;

/// Height needed for the desktop profile modal's presence activity card at `card_width`.
pub fn modal_card_height(hm: Option<&PresenceHeatmap>, card_width: f32) -> f32 {
    let Some(hm) = hm else {
        return CARD_PAD_Y + HEAD_H + 10.0 + 54.0 + CARD_PAD_Y;
    };
    if hm.loading {
        return CARD_PAD_Y + HEAD_H + 10.0 + 54.0 + CARD_PAD_Y;
    }
    if hm.session_count == 0 {
        return CARD_PAD_Y + HEAD_H + 12.0 + 18.0 + 6.0 + 36.0 + CARD_PAD_Y;
    }
    let inner_w = (card_width - CARD_PAD_X * 2.0).max(160.0);
    let (_, grid_h, _) = grid_metrics(inner_w, DESK_LABEL_W, DESK_GAP);
    let has_overlap_grid = hm.has_owner_data && !hm.overlap.is_empty();
    let has_short = hm.partial_history && hm.collecting_since.is_some();
    let has_ov_sub = hm.has_owner_data;
    let has_footer = !coverage_note(hm).is_empty();

    let mut h = CARD_PAD_Y + HEAD_H + HEAD_GAP + FACTS_H;
    if has_short {
        h += SHORT_NOTICE_H;
    }
    h += GRID_TOP_GAP + grid_h + AXIS_H + LEGEND_H;
    h += SECTION_GAP + OV_HEAD_H;
    if hm.has_owner_data {
        h += 6.0 + OV_BAR_H + OV_BAR_GAP;
    } else {
        h += 4.0;
    }
    h += OV_LINE_H;
    if has_ov_sub {
        h += OV_LINE_H;
    }
    if has_overlap_grid {
        h += GRID_TOP_GAP + grid_h + AXIS_H + LEGEND_H;
    }
    if has_footer {
        h += FOOTER_TOP_GAP + FOOTER_H;
    }
    h + CARD_PAD_Y
}

/// Draws the full desktop user-modal Presence Activity card inside `r`.
/// Returns `Some(new_period)` if the user clicked a different period segment.
pub fn show_modal_card(
    ui: &mut Ui,
    r: Rect,
    hm: Option<&PresenceHeatmap>,
    selected_period: Period,
    now_unix: i64,
) -> Option<Period> {
    let p = ui.painter().clone();
    widgets::frame(&p, r, 16.0, theme::surface_soft());

    let inner = r.shrink2(vec2(CARD_PAD_X, CARD_PAD_Y));
    let mut y = inner.top();
    let mut picked = None;

    // 1. Line 1: "Activity" title on the left, app's segmented period selector on the right.
    let title_txt = Txt::new(orbiters_ui::retro::caps(tr("Activity")), 15.0).weight(weight::SEMIBOLD).color(theme::fg());
    let title_r = widgets::text(&p, pos2(inner.left(), y + HEAD_H * 0.5), Align2::LEFT_CENTER, &title_txt);

    let seg_opts: [SegOption<'_, Period>; 6] = Period::ALL.map(|per| SegOption::new(per, period_short(per)).hint(period_long(per)));
    let max_seg_w = (inner.width() - title_r.width() - 12.0).max(120.0);
    let seg_w = widgets::segmented_width(ui, &seg_opts, true).min(max_seg_w);
    let seg_rect = Rect::from_min_size(pos2(inner.right() - seg_w, y), vec2(seg_w, HEAD_H));
    let mut seg_val = selected_period;
    let mut seg_ui = ui.new_child(UiBuilder::new().max_rect(seg_rect).id_salt("presence-period-seg"));
    if widgets::segmented(&mut seg_ui, "presence-period", &mut seg_val, &seg_opts, true) {
        picked = Some(seg_val);
    }
    y += HEAD_H + HEAD_GAP;

    // 2. Loading or empty state.
    let Some(hm) = hm else {
        draw_loading_bars(ui, Rect::from_min_size(pos2(inner.left(), y + 4.0), vec2(inner.width(), 54.0)));
        return picked;
    };
    if hm.loading {
        draw_loading_bars(ui, Rect::from_min_size(pos2(inner.left(), y + 4.0), vec2(inner.width(), 54.0)));
        return picked;
    }
    if hm.session_count == 0 {
        y += 6.0;
        let msg = tr("No online activity recorded in this period yet.");
        widgets::text_truncated(
            &p,
            pos2(inner.left(), y + 9.0),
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
        p.galley(pos2(inner.left(), y + 24.0), galley, theme::fg_3());
        return picked;
    }

    // 3. Line 2: plain-text facts in muted colour with values in normal colour; recency weighting inline.
    let muted_fmt = Txt::new("", 12.0).color(theme::fg_3()).format();
    let value_fmt = Txt::new("", 12.0).weight(weight::MEDIUM).color(theme::fg()).format();
    let facts_galley = p.layout_job(facts_line_job(hm, muted_fmt.clone(), value_fmt.clone(), inner.width()));
    let facts_y = y + (FACTS_H - facts_galley.size().y) * 0.5;
    p.galley(pos2(inner.left(), facts_y), facts_galley, theme::fg_3());
    if hm.weighted_recent {
        let tip_rect = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), FACTS_H));
        ui.interact(tip_rect, Id::unique("presence-weight-tip"), Sense::hover())
            .on_hover_text(tr("In the 3-month view, the past 30 days count twice as much as earlier days."));
    }
    y += FACTS_H;

    // 4. Short-history notice: one plain muted line under Line 2, no coloured banner.
    if hm.partial_history {
        if let Some(since) = hm.collecting_since {
            let line = orbiters_i18n::tr!("Collecting since {date}", date = fmt_date(since));
            widgets::text_truncated(
                &p,
                pos2(inner.left(), y + SHORT_NOTICE_H * 0.5),
                Align2::LEFT_CENTER,
                &Txt::new(line, 11.5).color(theme::fg_3()),
                inner.width(),
            );
            y += SHORT_NOTICE_H;
        }
    }

    let now_dh = local_day_hour(now_unix);
    let (_, grid_h, _) = grid_metrics(inner.width(), DESK_LABEL_W, DESK_GAP);

    // 5. Friend 7×24 square heatmap grid, hour axis, and right-aligned legend under the grid.
    y += GRID_TOP_GAP;
    let friend_grid_rect = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), grid_h));
    draw_desktop_grid(ui, friend_grid_rect, hm, false, now_dh, "modal-friend-grid"); // i18n: not shown (egui id)
    y += grid_h;

    draw_hour_axis(
        &p,
        Rect::from_min_size(pos2(inner.left() + DESK_LABEL_W, y), vec2(inner.width() - DESK_LABEL_W, AXIS_H)),
        DESK_GAP,
        now_dh.map(|(_, h)| h),
    );
    y += AXIS_H;

    draw_legend(&p, ui, pos2(inner.right(), y + LEGEND_H * 0.5), false);
    y += LEGEND_H;

    // 6. Common presence section: separated by spacing only (no hairline rule).
    y += SECTION_GAP;

    let ov_cy = y + OV_HEAD_H * 0.5;
    widgets::text(
        &p,
        pos2(inner.left(), ov_cy),
        Align2::LEFT_CENTER,
        &Txt::new(orbiters_ui::retro::caps(tr("Common presence")), 15.0).weight(weight::SEMIBOLD).color(theme::fg()),
    );
    if hm.has_owner_data {
        let pct_str = format!("{}%", hm.overlap_percent);
        let pct_col = if hm.overlap_percent > 0 { OVERLAP_ACCENT } else { theme::fg_3() };
        widgets::text(
            &p,
            pos2(inner.right(), ov_cy),
            Align2::RIGHT_CENTER,
            &Txt::new(&pct_str, 20.0).weight(weight::SEMIBOLD).color(pct_col),
        );
        y += OV_HEAD_H + 6.0;

        let bar = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), OV_BAR_H));
        let bar_r = theme::radius(OV_BAR_H * 0.5);
        p.rect_filled(bar, bar_r, known_zero_fill(false));
        if hm.overlap_percent > 0 {
            let fill_w = (bar.width() * hm.overlap_percent as f32 / 100.0).max(OV_BAR_H).min(bar.width());
            p.rect_filled(Rect::from_min_size(bar.min, vec2(fill_w, OV_BAR_H)), bar_r, OVERLAP_ACCENT);
        }
        y += OV_BAR_H + OV_BAR_GAP;
    } else {
        y += OV_HEAD_H + 4.0;
    }

    widgets::text_truncated(
        &p,
        pos2(inner.left(), y + OV_LINE_H * 0.5),
        Align2::LEFT_CENTER,
        &Txt::new(overlap_headline(hm), 12.0).color(theme::fg_3()),
        inner.width(),
    );
    y += OV_LINE_H;

    if let Some(ov_job) = overlap_summary_job(hm, muted_fmt, value_fmt, inner.width()) {
        let ov_galley = p.layout_job(ov_job);
        let ov_y = y + (OV_LINE_H - ov_galley.size().y) * 0.5;
        p.galley(pos2(inner.left(), ov_y), ov_galley, theme::fg_3());
        y += OV_LINE_H;
    }

    if hm.has_owner_data && !hm.overlap.is_empty() {
        y += GRID_TOP_GAP;
        let ov_grid = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), grid_h));
        draw_desktop_grid(ui, ov_grid, hm, true, now_dh, "modal-overlap-grid"); // i18n: not shown (egui id)
        y += grid_h;

        draw_hour_axis(
            &p,
            Rect::from_min_size(pos2(inner.left() + DESK_LABEL_W, y), vec2(inner.width() - DESK_LABEL_W, AXIS_H)),
            DESK_GAP,
            now_dh.map(|(_, h)| h),
        );
        y += AXIS_H;

        draw_legend(&p, ui, pos2(inner.right(), y + LEGEND_H * 0.5), true);
        y += LEGEND_H;
    }

    // 7. Footer: source attribution / coverage note.
    let note = coverage_note(hm);
    if !note.is_empty() {
        y += FOOTER_TOP_GAP;
        let fy = y + FOOTER_H * 0.5;
        widgets::icon(&p, pos2(inner.left() + 6.0, fy), icons::INFO, 11.5, theme::fg_4());
        widgets::text_truncated(
            &p,
            pos2(inner.left() + 18.0, fy),
            Align2::LEFT_CENTER,
            &Txt::new(note, 11.0).color(theme::fg_3()),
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

fn draw_desktop_grid(
    ui: &mut Ui,
    r: Rect,
    hm: &PresenceHeatmap,
    overlap: bool,
    now_dh: Option<(u8, u8)>,
    id_salt: &str,
) {
    let p = ui.painter().clone();
    let grid: &HeatmapGrid = if overlap { &hm.overlap } else { &hm.friend };
    let (cell_side, _, cell_r) = grid_metrics(r.width(), DESK_LABEL_W, DESK_GAP);
    let corner = theme::radius(cell_r);
    let grid_left = r.left() + DESK_LABEL_W;

    let pointer = ui.ctx().input(|i| i.pointer.hover_pos());
    let mut hovered_cell: Option<(u8, u8, Rect)> = None;

    for day in 0..DAYS as u8 {
        let cy = r.top() + day as f32 * (cell_side + DESK_GAP);
        let is_today = now_dh.is_some_and(|(d, _)| d == day);
        let day_txt = Txt::new(day_short(day), 10.5)
            .weight(if is_today { weight::MEDIUM } else { weight::REGULAR })
            .color(if is_today { theme::fg() } else { theme::fg_3() });
        widgets::text(&p, pos2(grid_left - 8.0, cy + cell_side * 0.5), Align2::RIGHT_CENTER, &day_txt);
        let dot_r = unknown_dot_radius(cell_side);
        let dot_col = unknown_dot_color(false);
        for hour in 0..HOURS as u8 {
            let cx = grid_left + hour as f32 * (cell_side + DESK_GAP);
            let cell = Rect::from_min_size(pos2(cx, cy), vec2(cell_side, cell_side));
            match cell_fill(grid, day, hour, overlap, false) {
                Some(fill) => {
                    p.rect_filled(cell, corner, fill);
                }
                None => {
                    p.circle_filled(cell.center(), dot_r, dot_col);
                }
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
            p.rect_stroke(cell.expand(0.5), corner, Stroke::new(1.5, theme::fg()), StrokeKind::Outside);
            resp.on_hover_text(cell_tooltip(hm, overlap, day, hour));
        }
    }
}

fn draw_hour_axis(p: &Painter, r: Rect, gap: f32, now_hour: Option<u8>) {
    let cell_side = (r.width() - gap * (HOURS - 1) as f32) / HOURS as f32;
    let current_bucket = now_hour.map(|h| (h / 6) * 6);
    for h in AXIS_HOURS {
        let x = r.left() + h as f32 * (cell_side + gap);
        let is_now = current_bucket == Some(h);
        let txt = Txt::new(fmt_hour(h), 10.0)
            .weight(if is_now { weight::MEDIUM } else { weight::REGULAR })
            .color(if is_now { theme::fg() } else { theme::fg_3() });
        widgets::text(p, pos2(x, r.center().y + 1.0), Align2::LEFT_CENTER, &txt);
    }
}

/// Draws the compact legend (`[dot] No data   Less [5 swatches] More`) right-aligned at `right_center`.
fn draw_legend(p: &Painter, ui: &Ui, right_center: Pos2, overlap: bool) {
    let kz = known_zero_fill(false);
    let sw_side = 10.0;
    let sw_gap = 3.0;
    let sw_r = theme::radius(sw_side * 0.25);

    let more_txt = Txt::new(legend_more(), 10.5).color(theme::fg_3());
    let more_w = widgets::text_size(ui, &more_txt).x;
    let mut x = right_center.x - more_w;
    widgets::text(p, pos2(x, right_center.y), Align2::LEFT_CENTER, &more_txt);
    x -= 6.0;

    for (idx, &lvl) in LEGEND_LEVELS.iter().rev().enumerate() {
        if idx > 0 {
            x -= sw_gap;
        }
        x -= sw_side;
        let sw = Rect::from_min_size(pos2(x, right_center.y - sw_side * 0.5), vec2(sw_side, sw_side));
        let fill = if overlap { overlap_color(lvl, kz) } else { friend_color(lvl, kz) };
        p.rect_filled(sw, sw_r, fill);
    }

    let less_txt = Txt::new(legend_less(), 10.5).color(theme::fg_3());
    let less_w = widgets::text_size(ui, &less_txt).x;
    x -= 6.0 + less_w;
    widgets::text(p, pos2(x, right_center.y), Align2::LEFT_CENTER, &less_txt);

    // Unknown (No data) centred dot in a cell-sized space + label.
    x -= 14.0;
    let nd_txt = Txt::new(tr("No data"), 10.5).color(theme::fg_3());
    let nd_w = widgets::text_size(ui, &nd_txt).x;
    x -= nd_w;
    widgets::text(p, pos2(x, right_center.y), Align2::LEFT_CENTER, &nd_txt);
    x -= 5.0 + sw_side;
    let unk = Rect::from_min_size(pos2(x, right_center.y - sw_side * 0.5), vec2(sw_side, sw_side));
    p.circle_filled(unk.center(), unknown_dot_radius(sw_side), unknown_dot_color(false));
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
    fn top_step_is_plain_accent_and_unknown_is_empty_dot() {
        let kz = known_zero_fill(false);
        assert_eq!(friend_color(255, kz), friend_accent());
        assert_eq!(overlap_color(255, kz), OVERLAP_ACCENT);
        assert_eq!(unknown_fill(false), Color32::TRANSPARENT);
        assert_eq!(unknown_fill(true), Color32::TRANSPARENT);
        assert!((unknown_dot_radius(16.0) * 2.0 - 3.2).abs() < 1e-4);
        assert!((unknown_dot_radius(6.0) * 2.0 - 2.0).abs() < 1e-4);
        let empty = HeatmapGrid::default();
        assert_eq!(cell_fill(&empty, 0, 0, false, false), None);
        assert_eq!(cell_fill(&empty, 0, 0, true, true), None);
    }

    #[test]
    fn grid_metrics_keep_cells_square_with_even_gaps_and_scaled_radius() {
        let (cell, grid_h, radius) = grid_metrics(504.0, DESK_LABEL_W, DESK_GAP);
        let total_w = DESK_LABEL_W + 24.0 * cell + 23.0 * DESK_GAP;
        assert!((total_w - 504.0).abs() < 0.01, "grid fills inner width: {total_w}");
        assert!((grid_h - (7.0 * cell + 6.0 * DESK_GAP)).abs() < 0.01, "rows match cell side");
        assert!((radius - cell * 0.25).abs() < 0.01, "corner radius is a quarter of cell side");
    }

    #[test]
    fn weekdays_months_periods_dates_and_labels_translate_in_every_locale() {
        use orbiters_i18n::{in_language, Language};

        let ts = 1_796_126_400; // 2026-12-01 12:00 UTC
        let sample = orbiters_core::presence_history::sample_heatmap("usr_i18n", Period::Days90, ts);

        for lang in Language::TRANSLATED {
            in_language(lang, || {
                for d in 0..7 {
                    let s = day_short(d);
                    let en = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][d as usize];
                    assert_ne!(s, en, "{lang:?}: weekday {en} must translate (got {s:?})");
                }
                assert_ne!(period_short(Period::All), "All", "{lang:?}: All pill must translate");
                assert_ne!(period_short(Period::Days7), "7d", "{lang:?}: 7d pill must translate");
                assert_ne!(period_short(Period::Days365), "1y", "{lang:?}: 1y pill must translate");
                assert_ne!(legend_less(), "Less", "{lang:?}: Less must translate");
                assert_ne!(legend_more(), "More", "{lang:?}: More must translate");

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
