//! VRChat's servers, from All tools' corner pill (batch 1201 C round 5, Enzo: "on the overlay, when clicking on the vrchat
//! status, it would be nice to have more details and the graph like on the desktop window"): the window's unfolded details
//! laid out for a laser on one page, nothing scrolling: the state and when it was read, the day's four graphs side by side
//! (each as it came, shimmering while first read, "Couldn't load" when it could not be), the services by group on the left,
//! the incidents and maintenance on the right; Open on your computer, and Retry when a read failed. The same pieces as the
//! window's (`pages::vrchat_status`: cells, ink, times, the line), the same data (`controller::vrchat_service`).

use super::*;
use crate::status_view::{cell, ink, sparkline, when, Cell, COULD_NOT_LOAD};
use crate::parts::vrchat_service::{event_state, MetricKind};
use orbiters_i18n::{mark, tr};

pub const OPEN_WHY: &str = mark("Their state, the day's graphs, incidents and maintenance.");

const X: f32 = 24.0;
const GRAPHS_TOP: f32 = 76.0;
const GRAPH_H: f32 = 160.0;
const GAP: f32 = 12.0;
const BELOW: f32 = GRAPHS_TOP + GRAPH_H + 20.0;
const SPLIT: f32 = 470.0;
const SERVICE_ROW: f32 = 27.0;

fn graph_rect(i: usize) -> Rect {
    let w = (1024.0 - X * 2.0 - GAP * 3.0) / 4.0;
    r(X + i as f32 * (w + GAP), GRAPHS_TOP, w, GRAPH_H)
}

fn open_rect() -> Rect {
    r(1024.0 - X - 300.0, 10.0, 300.0, 50.0)
}

fn retry_rect() -> Rect {
    r(1024.0 - X - 300.0 - 12.0 - 160.0, 10.0, 160.0, 50.0)
}

/// Something could not be read: the head offers Retry.
fn failed(facts: &Facts) -> bool {
    let d = &facts.status.details;
    (d.failed || d.metrics.iter().any(|m| m.failed)) && !d.loading
}

pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let mut out = vec![Item { action: Action::StatusPage, rect: open_rect(), look: Look::StatusButton(false) }];
    if failed(facts) {
        out.push(Item { action: Action::StatusRetry, rect: retry_rect(), look: Look::StatusButton(true) });
    }
    out
}

pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    let s = &facts.status;
    let d = &s.details;
    // The state, and when it was read (or since when it could not be).
    let room = retry_rect().left() - X - 40.0;
    p.circle_filled(pos2(X + 8.0, 26.0), 7.0, crate::appearance::service_tone(s.health).color());
    let font = look::font(22.0, weight::BOLD);
    p.text(pos2(X + 26.0, 26.0), Align2::LEFT_CENTER, fit(p, s.health.says(), &font, room), font, look::label());
    let font = look::font(14.5, weight::MEDIUM);
    let (line, colour) = match (d.read_at, d.failed) {
        (0, _) if d.loading => (tr("Reading status.vrchat.com…").to_string(), look::muted()),
        (0, _) => (tr("Couldn't read status.vrchat.com").to_string(), theme::WARN),
        (at, true) => (tr!("Couldn't update: shown from {time}", time = when(at)), theme::WARN),
        (at, false) => (tr!("status.vrchat.com · read at {time}", time = when(at)), look::muted()),
    };
    p.text(pos2(X + 26.0, 52.0), Align2::LEFT_CENTER, fit(p, &line, &font, room), font, colour);
    // The day's graphs, side by side.
    for (i, kind) in MetricKind::ALL.iter().enumerate() {
        let rect = graph_rect(i);
        p.tile_filled(rect, look::radius(14.0), look::tile());
        let title = look::font(15.0, weight::SEMIBOLD);
        let m = d.metric(*kind);
        // The overlay's font has no narrow no-break space: a plain one groups the thousands.
        let value = m.filter(|m| !m.points.is_empty()).and_then(|m| m.kind.value(m.last)).map(|v| v.replace('\u{202f}', " "));
        let value_w = value.as_ref().map_or(0.0, |v| p.layout_no_wrap(v.clone(), look::font(17.0, weight::BOLD), look::label()).size().x + 8.0);
        p.text(pos2(rect.left() + 14.0, rect.top() + 22.0), Align2::LEFT_CENTER, fit(p, kind.title(), &title, rect.width() - 28.0 - value_w), title, look::muted());
        if let Some(v) = value {
            let stale = m.is_some_and(|m| m.failed);
            p.text(pos2(rect.right() - 14.0, rect.top() + 22.0), Align2::RIGHT_CENTER, v, look::font(17.0, weight::BOLD), if stale { look::muted() } else { look::label() });
        }
        let plot = Rect::from_min_max(pos2(rect.left() + 14.0, rect.top() + 40.0), pos2(rect.right() - 14.0, rect.bottom() - 26.0));
        match (cell(m), m) {
            (Cell::Plot, Some(m)) => {
                sparkline(p, plot, m, if m.failed { look::muted() } else { ink(m) });
                // Its time axis: where the day starts and ends, in the person's own time.
                let small = look::font(12.5, weight::MEDIUM);
                if m.start > 0 {
                    p.text(pos2(plot.left(), rect.bottom() - 7.0), Align2::LEFT_BOTTOM, when(m.start), small.clone(), look::muted());
                    p.text(pos2(plot.right(), rect.bottom() - 7.0), Align2::RIGHT_BOTTOM, when(m.start + crate::controller::vrchat_service::DAY), small, look::muted());
                }
            }
            (Cell::Failed, _) => {
                p.text(plot.left_center(), Align2::LEFT_CENTER, tr(COULD_NOT_LOAD), look::font(15.0, weight::MEDIUM), look::muted());
            }
            _ => orbiters_ui::feedback::shimmer(p, plot, 10.0),
        }
    }
    // The services, by group, on the left.
    let mut groups: Vec<&str> = Vec::new();
    for service in &d.services {
        if !groups.contains(&service.group.as_str()) {
            groups.push(&service.group);
        }
    }
    let mut y = BELOW;
    let heading = look::font(13.0, weight::BOLD);
    let name = look::font(16.0, weight::MEDIUM);
    for g in groups {
        if y > 576.0 - SERVICE_ROW * 2.0 {
            break;
        }
        let text = if g.is_empty() { tr("Services").to_string() } else { g.to_uppercase() };
        p.text(pos2(X, y + 10.0), Align2::LEFT_CENTER, fit(p, &text, &heading, SPLIT - X), heading.clone(), look::muted());
        y += 24.0;
        for service in d.services.iter().filter(|s| s.group == g) {
            if y > 576.0 - SERVICE_ROW {
                break;
            }
            p.circle_filled(pos2(X + 6.0, y + SERVICE_ROW / 2.0), 5.0, crate::appearance::service_tone(service.state.health()).color());
            p.text(pos2(X + 20.0, y + SERVICE_ROW / 2.0), Align2::LEFT_CENTER, fit(p, &service.name, &name, SPLIT - X - 30.0), name.clone(), look::label());
            y += SERVICE_ROW;
        }
        y += 10.0;
    }
    // Incidents and maintenance, on the right.
    let left = X + SPLIT + 10.0;
    let width = 1024.0 - X - left;
    let mut y = BELOW;
    if d.events.is_empty() && d.read_at > 0 {
        p.text(pos2(left, y + 12.0), Align2::LEFT_CENTER, tr("No incident or maintenance."), look::font(16.0, weight::MEDIUM), look::muted());
    }
    for e in &d.events {
        if y > 576.0 - 70.0 {
            break;
        }
        let state = event_state(e);
        let state_font = look::font(14.5, weight::SEMIBOLD);
        let state_w = p.layout_no_wrap(state.to_string(), state_font.clone(), theme::WARN).size().x + 12.0;
        let font = look::font(17.0, weight::SEMIBOLD);
        p.text(pos2(left, y + 12.0), Align2::LEFT_CENTER, fit(p, &e.name, &font, width - state_w), font, look::label());
        p.text(pos2(1024.0 - X, y + 12.0), Align2::RIGHT_CENTER, state, state_font, theme::WARN);
        y += 26.0;
        let kind = if e.maintenance { tr("Maintenance") } else { tr("Incident") };
        let window = match (e.from, e.until) {
            (Some(a), Some(b)) => tr!("{kind}, {from} to {until}", kind = kind, from = when(a), until = when(b)),
            _ if e.at > 0 => tr!("{kind}, updated {time}", kind = kind, time = when(e.at)),
            _ => kind.to_string(),
        };
        let small = look::font(13.5, weight::MEDIUM);
        p.text(pos2(left, y + 9.0), Align2::LEFT_CENTER, fit(p, &window, &small, width), small, look::muted());
        y += 22.0;
        if !e.update.is_empty() {
            // Two lines at most of VRChat's own words.
            let mut job = egui::text::LayoutJob::simple(e.update.clone(), look::font(14.5, weight::REGULAR), look::label(), width);
            job.wrap.max_rows = 2;
            let galley = p.layout_job(job);
            let h = galley.size().y;
            p.galley(pos2(left, y), galley, look::label());
            y += h + 4.0;
        }
        y += 12.0;
    }
}

/// Open on your computer, or Retry.
pub(super) fn draw_item(p: &Painter, item: &Item, hovered: bool, pressed: bool) {
    let Look::StatusButton(retry) = item.look else { return };
    let rect = item.rect;
    let radius = look::radius(rect.height() / 2.0);
    let (fill, ink) = if retry {
        (if pressed { theme::mix(look::accent(), Color32::BLACK, 0.25) } else if hovered { theme::mix(look::accent(), Color32::WHITE, 0.15) } else { look::accent() }, look::on_accent())
    } else {
        (if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() }, look::label())
    };
    p.tile_filled(rect, radius, fill);
    let (icon, words) = if retry { (icons::ARROW_CLOCKWISE, tr("Retry")) } else { (icons::ARROW_SQUARE_OUT, tr("Open on your computer")) };
    let (words, font) = fitted(p, words, 17.0, weight::BOLD, rect.width() - 64.0, 13.5);
    let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
    let start = rect.center().x - (wide + 30.0) / 2.0;
    widgets::icon(p, pos2(start + 10.0, rect.center().y), icon, 20.0, ink);
    p.text(pos2(start + 30.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
}

/// What the caption says of the page's buttons.
pub fn caption(action: Action) -> Option<(String, String)> {
    Some(match action {
        Action::StatusPage => (tr("Open on your computer").into(), tr("Opens status.vrchat.com in your browser.").into()),
        Action::StatusRetry => (tr("Retry").into(), tr("Reads status.vrchat.com again.").into()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::vrchat_service::{Details, Metric, Status};

    /// Everything stays on the page, and Retry shows only when a read failed and none is under way.
    #[test]
    fn its_parts_stay_on_the_page_and_retry_shows_when_needed() {
        for i in 0..4 {
            let g = graph_rect(i);
            assert!(g.left() >= 0.0 && g.right() <= 1024.0, "{g:?}");
        }
        let mut facts = Facts::default();
        assert_eq!(items(&facts).iter().map(|i| i.action).collect::<Vec<_>>(), [Action::StatusPage]);
        facts.status = Status { details: Details { metrics: vec![Metric { kind: MetricKind::ApiLatency, failed: true, ..Default::default() }], ..Default::default() }, ..Default::default() };
        assert_eq!(items(&facts).iter().map(|i| i.action).collect::<Vec<_>>(), [Action::StatusPage, Action::StatusRetry]);
        facts.status.details.loading = true;
        assert_eq!(items(&facts).len(), 1);
        for item in items(&Facts { status: Status { details: Details { failed: true, ..Default::default() }, ..Default::default() }, ..Default::default() }) {
            assert!(item.rect.left() >= 0.0 && item.rect.right() <= 1024.0 && item.rect.bottom() <= 576.0, "{:?}", item.rect);
        }
    }
}
