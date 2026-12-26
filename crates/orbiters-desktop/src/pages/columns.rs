//! Cards in as many columns as a page has room for, in the page's own scrolling (none of their own). A card goes where the
//! next one in reading order belongs, under the shortest column, and stays in that column: one that grows pushes only what is
//! under it. When the window becomes wide or narrow enough for another number of columns, the cards glide from where they were.
use egui::{pos2, vec2, Id, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::layout;
use std::collections::HashMap;

/// The space between columns, and between the cards of one.
pub const GAP: f32 = 16.0;
/// The widest a line of reading text goes, however wide its card is.
pub const TEXT_MAX: f32 = 720.0;
/// The furthest a card glides, so that none crosses the whole of a long page.
const GLIDE_MAX: f32 = 480.0;

/// Where a card goes.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    key: Id,
    pub column: usize,
    /// Its place, and where it shows now (on its way there after a change of columns).
    to: Pos2,
    pub at: Pos2,
    pub width: f32,
}

impl Slot {
    /// Its rectangle now, `height` high.
    pub fn rect(&self, height: f32) -> Rect {
        Rect::from_min_size(self.at, vec2(self.width, height))
    }
    /// Whether any of it is in view, or within `near` of it, now or once it is there.
    pub fn in_view(&self, ui: &Ui, height: f32, near: f32) -> bool {
        ui.is_rect_visible(self.rect(height).union(Rect::from_min_size(self.to, vec2(self.width, height))).expand(near))
    }
}

/// What is kept from one frame to the next.
#[derive(Clone, Default)]
struct Kept {
    /// How many columns, and the pass it was drawn at.
    columns: usize,
    pass: u64,
    /// The column of each card drawn at this many columns.
    column: HashMap<Id, usize>,
    /// Where the cards in view showed, from the top left of them all; and where they glide from since the last change.
    shown: HashMap<Id, Vec2>,
    from: HashMap<Id, Vec2>,
    changes: u64,
}

pub struct Columns {
    id: Id,
    top: Pos2,
    /// The width of them all, and of one.
    all: f32,
    width: f32,
    bottoms: Vec<f32>,
    kept: Kept,
    shown: HashMap<Id, Vec2>,
    /// How far the glide is: 1 when over.
    glide: f32,
}

impl Columns {
    /// Columns of at least `min` over the rest of `ui`'s width, `most` at most, from its cursor down.
    pub fn new(ui: &Ui, id: Id, min: f32, most: usize) -> Self {
        let ctx = ui.ctx();
        let all = ui.available_width();
        let (n, width) = fit(all, min, most);
        // Taken out and put back: the columns of a long list are not copied at each frame.
        let mut kept: Kept = ctx.data_mut(|d| d.remove_temp(id)).unwrap_or_default();
        let pass = ctx.cumulative_pass_nr();
        if kept.columns != n {
            // Only what was on screen just before glides: a page come back to is simply there.
            kept.from = if kept.columns > 0 && pass.saturating_sub(kept.pass) <= 1 { std::mem::take(&mut kept.shown) } else { HashMap::new() };
            kept.column.clear();
            kept.columns = n;
            kept.changes += 1;
        }
        kept.pass = pass;
        let glide = if kept.from.is_empty() { 1.0 } else { anim::spring_from(ctx, id.with(("glide", kept.changes)), [0.0], [1.0], Spring::SOFT)[0] };
        if glide >= 1.0 {
            kept.from.clear();
        }
        Self { id, top: ui.cursor().min, all, width, bottoms: vec![0.0; n], kept, shown: HashMap::new(), glide }
    }

    pub fn count(&self) -> usize {
        self.bottoms.len()
    }
    /// Where the card `key` goes: its column if it has one, else the shortest.
    pub fn next(&self, key: Id) -> Slot {
        self.next_in(key, self.kept.column.get(&key).copied().unwrap_or_else(|| shortest(&self.bottoms)))
    }
    /// The same, in a column chosen for it.
    pub fn next_in(&self, key: Id, column: usize) -> Slot {
        let column = column.min(self.bottoms.len() - 1);
        let to = vec2(column as f32 * (self.width + GAP), self.bottoms[column]);
        let away = self.kept.from.get(&key).map_or(Vec2::ZERO, |from| (*from - to) * (1.0 - self.glide));
        let away = away * (GLIDE_MAX / away.length().max(GLIDE_MAX));
        Slot { key, column, to: self.top + to, at: self.top + to + away, width: self.width }
    }
    /// The card was drawn there, `height` high.
    pub fn drew(&mut self, slot: &Slot, height: f32) {
        self.kept.column.insert(slot.key, slot.column);
        self.shown.insert(slot.key, slot.at - self.top);
        self.hold(slot, height);
    }
    /// The card is out of view: its room is kept.
    pub fn hold(&mut self, slot: &Slot, height: f32) {
        self.bottoms[slot.column] += height + GAP;
    }
    /// A part of `ui` for what goes in `slot`, as wide as it and as high as it takes.
    pub fn part(&self, ui: &mut Ui, slot: &Slot) -> Ui {
        ui.new_child(UiBuilder::new().max_rect(slot.rect(100_000.0)).layout(egui::Layout::top_down(egui::Align::Min)).id_salt(slot.key))
    }
    /// Takes the room of them all in `ui`.
    pub fn finish(self, ui: &mut Ui) {
        let Self { id, all, bottoms, mut kept, shown, .. } = self;
        kept.shown = shown;
        ui.ctx().data_mut(|d| d.insert_temp(id, kept));
        let height = bottoms.into_iter().fold(0.0, f32::max) - GAP;
        if height > 0.0 {
            ui.allocate_exact_size(vec2(all, height), Sense::hover());
        }
    }
}

/// How many columns of at least `min` fit in `width` (`most` at most), and how wide each is.
pub fn fit(width: f32, min: f32, most: usize) -> (usize, f32) {
    let n = layout::columns(width, min, GAP).0.min(most.max(1));
    (n, ((width - GAP * (n - 1) as f32) / n as f32).max(0.0))
}

/// The first of the shortest columns.
fn shortest(bottoms: &[f32]) -> usize {
    (0..bottoms.len()).fold(0, |best, i| if bottoms[i] < bottoms[best] - 0.5 { i } else { best })
}

/// Tiles of at least `min` in rows that fill `width`, `gap` apart, `shape` wide for 1 high: their rectangles from the top left,
/// and the height of them all.
pub fn tiles(count: usize, width: f32, min: f32, gap: f32, shape: f32) -> (Vec<Rect>, f32) {
    let (n, w) = layout::columns(width, min, gap);
    let h = w / shape;
    let at = |i: usize| Rect::from_min_size(pos2((i % n) as f32 * (w + gap), (i / n) as f32 * (h + gap)), vec2(w, h));
    ((0..count).map(at).collect(), (count.div_ceil(n) as f32 * (h + gap) - gap).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws cards of these heights in columns of at least 400 on a page `width` wide; each one's place.
    fn page(ctx: &egui::Context, time: f64, width: f32, cards: &[(&str, f32)]) -> Vec<Slot> {
        let mut out = Vec::new();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 900.0))), time: Some(time), ..Default::default() };
        let mut full = ctx.run_ui(input, |ui| {
            ui.set_max_width(width);
            let mut c = Columns::new(ui, Id::unique("columns-test"), 400.0, 9);
            for (key, h) in cards {
                let slot = c.next(Id::unique(*key));
                c.drew(&slot, *h);
                out.push(slot);
            }
            c.finish(ui);
        });
        full.textures_delta.clear();
        out
    }

    #[test]
    fn as_many_columns_as_fit_fill_the_width() {
        for width in (300..2600).step_by(7) {
            let width = width as f32;
            let (n, w) = fit(width, 460.0, 9);
            assert!((n as f32 * w + (n - 1) as f32 * GAP - width).abs() < 0.1, "{width}: {n} of {w}");
            assert!(n == 1 || w >= 460.0, "{width}: {n} of {w}");
            assert!((width - GAP * n as f32) / ((n + 1) as f32) < 460.0, "{width}: room for one more than {n}");
        }
        assert_eq!(fit(2260.0, 460.0, 2), (2, 1122.0), "no more columns than cards");
    }

    /// Under the shortest one, so that what comes later never stands above what came before; a card that grows moves only those
    /// under it.
    #[test]
    fn cards_read_downwards_and_keep_their_column() {
        let ctx = egui::Context::default();
        let cards = [("a", 100.0), ("b", 300.0), ("c", 100.0), ("d", 100.0), ("e", 50.0)];
        let first = page(&ctx, 0.0, 900.0, &cards);
        assert_eq!(first.iter().map(|s| s.column).collect::<Vec<_>>(), [0, 1, 0, 0, 1]);
        assert!(first.windows(2).all(|w| w[0].to.y <= w[1].to.y), "{first:?}");
        let grown = page(&ctx, 0.1, 900.0, &[("a", 700.0), ("b", 300.0), ("c", 100.0), ("d", 100.0), ("e", 50.0)]);
        assert_eq!(grown.iter().map(|s| s.column).collect::<Vec<_>>(), [0, 1, 0, 0, 1], "no card changes column");
        assert_eq!((grown[1].to, grown[4].to), (first[1].to, first[4].to));
    }

    /// A window made narrower or wider: no card jumps. It starts from where it was and arrives at its new place.
    #[test]
    fn a_change_of_columns_glides() {
        let ctx = egui::Context::default();
        let cards = [("a", 100.0), ("b", 100.0), ("c", 100.0)];
        let wide = page(&ctx, 0.0, 900.0, &cards);
        let narrow = page(&ctx, 0.016, 780.0, &cards);
        assert_eq!((wide[1].column, narrow[1].column), (1, 0));
        assert!((narrow[1].at - wide[1].at).length() < 60.0, "{:?} from {:?}", narrow[1], wide[1]);
        let mut last = narrow[1].at;
        for i in 2..200 {
            let now = page(&ctx, i as f64 * 0.016, 780.0, &cards)[1].at;
            assert!((now - last).length() < 90.0, "a jump of {} at {i}", (now - last).length());
            last = now;
        }
        assert_eq!(last, narrow[1].to);
        // The width alone changing moves nothing by itself.
        assert_eq!(page(&ctx, 4.0, 700.0, &cards)[2].at, narrow[2].to);
    }

    #[test]
    fn tiles_fill_their_rows() {
        let (r, h) = tiles(7, 1000.0, 176.0, 10.0, 16.0 / 9.0);
        assert!((r[4].right() - 1000.0).abs() < 0.1 && r[5].left() == 0.0 && r[5].top() > r[0].bottom());
        assert!((h - r[6].bottom()).abs() < 0.1);
        assert_eq!(tiles(0, 1000.0, 176.0, 10.0, 1.0).1, 0.0);
    }
}
