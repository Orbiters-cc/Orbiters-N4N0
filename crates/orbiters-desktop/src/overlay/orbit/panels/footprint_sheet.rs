//! What Orbiters - N4N0 takes of this computer, from All tools' memory pill (batch 1201 C round 5, Enzo: "it would be nice if
//! it could give more numbers like how much CPU, GPU and RAM it takes"): the window's Footprint rows (`crate::footprint_view`)
//! laid out for a laser: the whole computer above, then each of Orbiters' processes with its memory, its
//! processor share (of the whole computer · in cores), its share of the graphics card and its memory there, VRChat after
//! for scale. While the page shows it asks the service, every two seconds, to measure the graphics card ([`watch`]). A row whose
//! reason line names what holds its memory or processor (live translation, the speech recognition) has a Turn off right beside
//! that line (batch 1213, Enzo: "add buttons to disable translation or text recognition in one click when they are activated").

use super::*;
use crate::footprint_view::Row;
use orbiters_i18n::{mark, tr};

pub const OPEN_WHY: &str = mark("Its memory, processor and graphics card, process by process.");

/// What the page shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootprintFacts {
    pub rows: Vec<Row>,
    pub machine: Option<String>,
    pub gpu_note: Option<&'static str>,
}

impl FootprintFacts {
    pub fn of(snap: &crate::state::Snapshot) -> Self {
        Self { rows: crate::footprint_view::rows(snap), machine: crate::footprint_view::machine(snap), gpu_note: crate::footprint_view::gpu_note(snap) }
    }
}

/// When the page last asked (Unix ms).
static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The page shows: the service measures the graphics card while this keeps coming (at most every two seconds).
pub fn watch(backend: &dyn crate::backend::Backend) {
    use std::sync::atomic::Ordering;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    if now.saturating_sub(ASKED.load(Ordering::Relaxed)) >= 2_000 {
        ASKED.store(now, Ordering::Relaxed);
        backend.watch_footprint();
    }
}

const X: f32 = 24.0;
const HEAD_Y: f32 = 78.0;
const FIRST: f32 = 100.0;
/// Columns from the right: RAM, CPU, GPU, GPU memory (their right edges).
const COLUMNS: [f32; 5] = [1024.0 - X - 470.0, 1024.0 - X - 320.0, 1024.0 - X - 220.0, 1024.0 - X - 100.0, 1024.0 - X];

/// A row's place on the page: its top and height, or none once the page is full.
struct Placed {
    top: f32,
    tall: f32,
}

impl Placed {
    /// Its name's line; the reason line is under it.
    fn mid(&self, noted: bool) -> f32 {
        self.top + self.tall / 2.0 - if noted { 9.0 } else { 0.0 }
    }
}

/// Where the rows go, as many as fit.
fn placed(rows: &[Row]) -> Vec<Placed> {
    let mut y = FIRST;
    let bottom = 576.0 - 56.0;
    let mut out = Vec::new();
    for row in rows {
        // A reason line takes a line of its own; with its button beside it, a little more.
        let tall = if row.part { 34.0 } else { 44.0 } + match (&row.note, row.off) {
            (Some(_), Some(_)) => 22.0,
            (Some(_), None) => 16.0,
            _ => 0.0,
        };
        if y + tall > bottom {
            break;
        }
        out.push(Placed { top: y, tall });
        y += tall;
    }
    out
}

/// A row's left edge (a part of the program above is set in).
fn left(row: &Row) -> f32 {
    X + if row.part { 22.0 } else { 0.0 }
}

/// The names' room: up to the RAM column.
const NAME_RIGHT: f32 = COLUMNS[0] - 110.0;
const OFF_W: f32 = 112.0;
const OFF_H: f32 = 30.0;

/// The Turn off beside a reason line: on its line, at the end of the names' room.
fn off_rect(row: &Row, at: &Placed) -> Rect {
    let _ = row;
    let line = at.mid(true) + 19.0;
    r(NAME_RIGHT - OFF_W, line - OFF_H / 2.0, OFF_W, OFF_H)
}

/// Its presses: a Turn off per row whose reason line names what can be turned off.
pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let rows = &facts.footprint.rows;
    rows.iter()
        .zip(placed(rows))
        .filter_map(|(row, at)| {
            let off = row.off.filter(|_| row.note.is_some())?;
            Some(Item { action: Action::FootprintOff(off), rect: off_rect(row, &at), look: Look::FootprintOff(off) })
        })
        .collect()
}

/// A Turn off: quiet (a tile like the page's, the reason's colour on its words) until the laser is on it.
pub(super) fn draw_item(p: &Painter, item: &Item, hovered: bool, pressed: bool) {
    let Look::FootprintOff(off) = item.look else { return };
    let rect = item.rect;
    let fill = if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() };
    p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
    let ink = if hovered || pressed { look::label() } else { theme::WARN };
    let (words, font) = fitted(p, off.label(), 14.5, weight::SEMIBOLD, rect.width() - 40.0, 11.5);
    let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
    let start = rect.center().x - (wide + 22.0) / 2.0;
    widgets::icon(p, pos2(start + 8.0, rect.center().y), if off == crate::footprint_view::TurnOff::SpeechDownload { icons::X } else { icons::POWER }, 15.0, ink);
    p.text(pos2(start + 22.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
}

pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    let f = &facts.footprint;
    let font = look::font(16.0, weight::MEDIUM);
    let machine = match &f.machine {
        Some(line) => tr!("This computer: {figures}", figures = line),
        None => tr("Measuring…").to_string(),
    };
    p.text(pos2(X, 30.0), Align2::LEFT_CENTER, fit(p, &machine, &font, 1024.0 - X * 2.0), font, look::label());
    if f.rows.is_empty() {
        p.text(pos2(X, FIRST + 12.0), Align2::LEFT_CENTER, tr("Measured every few seconds while Orbiters runs."), look::font(16.0, weight::MEDIUM), look::muted());
        return;
    }
    let heading = look::font(13.0, weight::BOLD);
    for (label, x) in [tr("RAM"), tr("CPU"), tr("GPU"), tr("GPU memory"), orbiters_i18n::tr_ctx("gpu memory", "Shared")].into_iter().zip(COLUMNS) {
        p.text(pos2(x, HEAD_Y), Align2::RIGHT_CENTER, label.to_uppercase(), heading.clone(), look::muted());
    }
    for (i, (row, at)) in f.rows.iter().zip(placed(&f.rows)).enumerate() {
        if i > 0 && !row.part {
            p.line_segment([pos2(X, at.top), pos2(1024.0 - X, at.top)], Stroke::new(1.0, Color32::from_white_alpha(28)));
        }
        let mid = at.mid(row.note.is_some());
        let left = left(row);
        let name_w = NAME_RIGHT - left;
        let name = if row.part { look::font(16.0, weight::MEDIUM) } else { look::font(18.0, weight::SEMIBOLD) };
        p.text(pos2(left, mid), Align2::LEFT_CENTER, fit(p, &row.name, &name, name_w), name, if row.part { look::muted() } else { look::label() });
        if let Some(note) = &row.note {
            let small = look::font(13.5, weight::MEDIUM);
            // Its Turn off right after it, on its line ([`items`]).
            let room = if row.off.is_some() { off_rect(row, &at).left() - 12.0 - left } else { name_w };
            p.text(pos2(left, off_rect(row, &at).center().y), Align2::LEFT_CENTER, fit(p, note, &small, room), small, theme::WARN);
        }
        let value = look::font(if row.part { 15.0 } else { 16.5 }, weight::SEMIBOLD);
        for (text, x) in [&row.ram, &row.cpu, &row.gpu, &row.vram, &row.shared].into_iter().zip(COLUMNS) {
            p.text(pos2(x, mid), Align2::RIGHT_CENTER, text.as_str(), value.clone(), if row.part { look::muted() } else { look::label() });
        }
    }
    let small = look::font(13.5, weight::MEDIUM);
    p.text(pos2(X, 576.0 - 40.0), Align2::LEFT_CENTER, fit(p, tr("Memory as Task Manager counts it: what each process takes for itself."), &small, 1024.0 - X * 2.0), small.clone(), look::muted());
    if let Some(note) = f.gpu_note {
        p.text(pos2(X, 576.0 - 18.0), Align2::LEFT_CENTER, fit(p, note, &small, 1024.0 - X * 2.0), small, look::muted());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its columns stay on the page, with room for the names.
    #[test]
    fn its_columns_stay_on_the_page() {
        assert!(COLUMNS.windows(2).all(|w| w[0] < w[1]) && COLUMNS[4] <= 1024.0 && COLUMNS[0] - 110.0 - X > 300.0);
    }
}
