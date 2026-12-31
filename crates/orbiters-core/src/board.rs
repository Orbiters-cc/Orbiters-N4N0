//! Home's panels as a person arranges them (batch 1314). A board is a list of panels, each with one of the few sizes it looks good in; where each goes
//! follows from the order alone, so nothing can overlap, leave a hole or fall off, whatever was chosen. What is kept is that list, by names: a panel a later version adds
//! comes where it stands by itself, one it no longer has is passed over.

use serde::{Deserialize, Serialize};

/// How large a panel is: its share of the width, or a column of its own at a side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    Quarter,
    Half,
    Whole,
    /// Half the width, a large card.
    Large,
    Left,
    Right,
}

impl Size {
    const ALL: [(Size, &'static str); 6] = [(Size::Quarter, "quarter"), (Size::Half, "half"), (Size::Whole, "whole"), (Size::Large, "large"), (Size::Left, "left"), (Size::Right, "right")];

    fn key(self) -> &'static str {
        Self::ALL.iter().find(|s| s.0 == self).map_or("", |s| s.1)
    }

    fn of(key: &str) -> Option<Self> {
        Self::ALL.iter().find(|s| s.1 == key).map(|s| s.0)
    }

    /// A column beside the others, not among them.
    pub fn at_side(self) -> bool {
        matches!(self, Size::Left | Size::Right)
    }

    /// The columns it takes of `cols` (Home's four, two, or one in a narrow place).
    pub fn span(self, cols: usize) -> usize {
        match self {
            Size::Quarter => (cols / 4).max(1),
            Size::Half | Size::Large => (cols / 2).max(1),
            Size::Whole | Size::Left | Size::Right => cols,
        }
    }
}

/// A panel a board can have.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub id: &'static str,
    /// The sizes it looks good in, the smallest first, and about how high it is in each: which panel goes under which is settled by these, not by what it holds just now.
    pub sizes: &'static [(Size, f32)],
    /// The one it has by itself.
    pub size: Size,
    /// It cannot be hidden: the way to something that has no other.
    pub stays: bool,
    /// It fills the room under it when a panel beside it is higher.
    pub fills: bool,
}

/// A panel on somebody's board, or put away from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    pub id: &'static str,
    pub size: Size,
    pub hidden: bool,
}

/// The same as it is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub id: String,
    pub size: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// The board nobody arranged.
pub fn as_it_comes(pieces: &[Piece]) -> Vec<Panel> {
    pieces.iter().map(|p| Panel { id: p.id, size: p.size, hidden: false }).collect()
}

/// The board somebody kept, with every piece there is on it once.
pub fn of(pieces: &[Piece], kept: &[Kept]) -> Vec<Panel> {
    if kept.is_empty() {
        return as_it_comes(pieces);
    }
    let mut out: Vec<Panel> = Vec::with_capacity(pieces.len());
    for k in kept {
        let Some(piece) = pieces.iter().find(|p| p.id == k.id).filter(|p| out.iter().all(|o| o.id != p.id)) else { continue };
        let size = Size::of(&k.size).filter(|s| piece.sizes.iter().any(|has| has.0 == *s)).unwrap_or(piece.size);
        out.push(Panel { id: piece.id, size, hidden: k.hidden && !piece.stays });
    }
    // One they never saw: after the panel it follows by itself.
    for (i, piece) in pieces.iter().enumerate() {
        if out.iter().all(|o| o.id != piece.id) {
            let at = pieces[..i].iter().rev().find_map(|before| out.iter().position(|o| o.id == before.id)).map_or(0, |at| at + 1);
            out.insert(at, Panel { id: piece.id, size: piece.size, hidden: false });
        }
    }
    out
}

/// What is kept of a board: nothing when it is as it comes.
pub fn keep(pieces: &[Piece], board: &[Panel]) -> Vec<Kept> {
    if board == as_it_comes(pieces) {
        return Vec::new();
    }
    board.iter().map(|p| Kept { id: p.id.into(), size: p.size.key().into(), hidden: p.hidden }).collect()
}

/// How high a panel is by itself.
pub fn high(pieces: &[Piece], panel: &Panel) -> f32 {
    pieces.iter().find(|p| p.id == panel.id).and_then(|p| p.sizes.iter().find(|s| s.0 == panel.size)).map_or(60.0, |s| s.1)
}

/// The columns a panel stands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Columns {
    pub first: usize,
    pub span: usize,
}

/// Which columns of `cols` each panel goes to, in their order: each as high up as it can. `panels`: size, and height as [`high`] says. A panel with room left beside it that
/// the next one does not take grows into it.
pub fn columns(panels: &[(Size, f32)], cols: usize) -> Vec<Columns> {
    let cols = cols.max(1);
    let mut out: Vec<Columns> = Vec::with_capacity(panels.len());
    let mut tops: Vec<f32> = Vec::with_capacity(panels.len());
    let mut down = vec![0.0f32; cols];
    // The room beside the last panel of a line, which nothing takes any more: that panel's.
    let grow = |out: &mut Vec<Columns>, tops: &[f32], down: &mut [f32], needs: usize| loop {
        let lowest = down.iter().copied().fold(f32::MAX, f32::min);
        let first = down.iter().position(|d| *d == lowest).unwrap_or(0);
        let wide = down[first..].iter().take_while(|d| **d == lowest).count();
        if wide >= needs || wide == cols {
            return;
        }
        let beside = |c: &Columns| c.first + c.span == first;
        let Some(i) = (0..out.len()).rev().find(|&i| tops[i] == lowest && beside(&out[i])) else { return };
        let bottom = down[out[i].first];
        out[i].span += wide;
        down[first..first + wide].fill(bottom);
    };
    for (size, high) in panels {
        let span = size.span(cols).min(cols);
        grow(&mut out, &tops, &mut down, span);
        let top = |first: usize| down[first..first + span].iter().copied().fold(0.0, f32::max);
        let first = (0..=cols - span).min_by(|a, b| top(*a).total_cmp(&top(*b)).then(a.cmp(b))).unwrap_or(0);
        let at = top(first);
        down[first..first + span].fill(at + high.max(1.0));
        out.push(Columns { first, span });
        tops.push(at);
    }
    grow(&mut out, &tops, &mut down, usize::MAX);
    out
}

/// Where a panel starts and how high it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rows {
    pub top: f32,
    pub high: f32,
}

/// The panels one under the other in their [`columns`], `gap` between them; `heights`: how high each is now, and whether it fills what is left under it. And how high all of
/// them are.
pub fn rows(at: &[Columns], heights: &[(f32, bool)], cols: usize, gap: f32) -> (Vec<Rows>, f32) {
    let mut down = vec![0.0f32; cols.max(1)];
    let mut out: Vec<Rows> = Vec::with_capacity(at.len());
    for (c, (high, _)) in at.iter().zip(heights) {
        let over = down[c.first..c.first + c.span].iter().copied().fold(0.0, f32::max);
        // (Nothing in it just now: no gap of its own either.)
        let top = if over > 0.0 && *high > 0.0 { over + gap } else { over };
        down[c.first..c.first + c.span].fill(top + high);
        out.push(Rows { top, high: *high });
    }
    let all = down.iter().copied().fold(0.0, f32::max);
    for i in 0..out.len() {
        if !heights[i].1 || out[i].high <= 0.0 {
            continue;
        }
        let shares = |c: &Columns| c.first < at[i].first + at[i].span && at[i].first < c.first + c.span;
        let under = (i + 1..out.len()).filter(|&j| shares(&at[j]) && out[j].high > 0.0).map(|j| out[j].top - gap).fold(all, f32::min);
        out[i].high = out[i].high.max(under - out[i].top);
    }
    (out, all)
}

/// `id` taken from where it is and put before what is then the `to`th panel shown (hidden ones and those at a side do not count).
pub fn put(board: &mut Vec<Panel>, id: &str, to: usize) {
    let Some(from) = board.iter().position(|p| p.id == id) else { return };
    let panel = board.remove(from);
    let at = board.iter().enumerate().filter(|(_, p)| !p.hidden && !p.size.at_side()).nth(to).map_or(board.len(), |(i, _)| i);
    board.insert(at, panel);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOW: &[(Size, f32)] = &[(Size::Quarter, 60.0), (Size::Half, 60.0), (Size::Large, 140.0)];
    const HIGH: &[(Size, f32)] = &[(Size::Half, 230.0), (Size::Whole, 230.0)];
    const fn piece(id: &'static str, sizes: &'static [(Size, f32)], size: Size) -> Piece {
        Piece { id, sizes, size, stays: false, fills: false }
    }
    const PIECES: [Piece; 6] = [
        piece("a", HIGH, Size::Whole),
        piece("b", LOW, Size::Half),
        piece("c", LOW, Size::Half),
        Piece { stays: true, ..piece("d", LOW, Size::Quarter) },
        piece("e", HIGH, Size::Half),
        piece("f", &[(Size::Half, 100.0), (Size::Right, 0.0), (Size::Left, 0.0)], Size::Right),
    ];

    fn kept(id: &str, size: &str, hidden: bool) -> Kept {
        Kept { id: id.into(), size: size.into(), hidden }
    }

    #[test]
    fn a_board_is_kept_and_read_back_and_nothing_is_kept_of_the_usual_one() {
        assert!(keep(&PIECES, &as_it_comes(&PIECES)).is_empty());
        assert_eq!(of(&PIECES, &[]), as_it_comes(&PIECES));
        let mut board = as_it_comes(&PIECES);
        put(&mut board, "e", 0);
        board[2].hidden = true;
        board[1].size = Size::Half;
        let text = serde_json::to_string(&keep(&PIECES, &board)).unwrap();
        assert_eq!(of(&PIECES, &serde_json::from_str::<Vec<Kept>>(&text).unwrap()), board, "{text}");
    }

    /// A version that has other panels and sizes, an older one's words and a file somebody wrote in.
    #[test]
    fn panels_that_come_and_go_and_words_nobody_knows_do_no_harm() {
        let board = of(&PIECES, &[kept("c", "half", false), kept("gone", "whole", false), kept("a", "giant", false), kept("c", "quarter", true), kept("d", "quarter", true), kept("b", "whole", true)]);
        let ids: Vec<_> = board.iter().map(|p| p.id).collect();
        assert_eq!(ids, ["c", "a", "d", "e", "f", "b"], "the new ones after what they follow by themselves");
        assert_eq!((board[0].size, board[1].size), (Size::Half, Size::Whole));
        assert!(!board[2].hidden, "one that stays is never away");
        assert!(board[5].hidden && board[5].size == Size::Half);
    }

    /// Every order of six panels in every size they have, in nine, four, two and one columns, with the heights they say or others.
    #[test]
    fn nothing_overlaps_nothing_is_left_out_and_no_line_has_a_hole() {
        let mut seed = 7u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for round in 0..20_000 {
            let mut panels: Vec<(Size, f32)> = PIECES[..5].iter().chain(&PIECES[..3]).map(|p| p.sizes[next(p.sizes.len())]).collect();
            for i in (1..panels.len()).rev() {
                panels.swap(i, next(i + 1));
            }
            let cols = [4, 2, 1, 9][round % 4];
            let at = columns(&panels, cols);
            let heights: Vec<_> = panels.iter().map(|p| (if round % 8 < 4 { p.1 } else { 40.0 + next(200) as f32 }, p.1 < 200.0)).collect();
            let (rows, all) = rows(&at, &heights, cols, 10.0);
            for (i, (c, r)) in at.iter().zip(&rows).enumerate() {
                assert!(c.span >= 1 && c.first + c.span <= cols && r.top >= 0.0 && r.top + r.high <= all + 0.01, "{panels:?}");
                assert!(r.high >= heights[i].0);
                for j in 0..i {
                    let across = at[j].first < c.first + c.span && c.first < at[j].first + at[j].span;
                    let down = rows[j].top < r.top + r.high + 9.9 && r.top < rows[j].top + rows[j].high + 9.9;
                    assert!(!(across && down), "{i} on {j}: {panels:?} {at:?} {rows:?}");
                }
            }
            // The first line and the last reach across the board.
            let wide: usize = at.iter().zip(&rows).filter(|(_, r)| r.top == 0.0).map(|(c, _)| c.span).sum();
            assert_eq!(wide, cols, "{panels:?} {at:?}");
        }
    }

    #[test]
    fn low_ones_go_under_each_other_beside_a_high_one_and_the_last_fills_what_is_left() {
        let panels = [(Size::Half, 230.0), (Size::Half, 60.0), (Size::Quarter, 60.0), (Size::Quarter, 60.0), (Size::Whole, 100.0)];
        let at = columns(&panels, 4);
        assert_eq!(at.iter().map(|c| (c.first, c.span)).collect::<Vec<_>>(), [(0, 2), (2, 2), (2, 1), (3, 1), (0, 4)]);
        let (rows, all) = rows(&at, &panels.map(|p| (p.1, p.1 < 80.0)), 4, 10.0);
        assert_eq!(rows.iter().map(|r| (r.top, r.high)).collect::<Vec<_>>(), [(0.0, 230.0), (0.0, 60.0), (70.0, 160.0), (70.0, 160.0), (240.0, 100.0)]);
        assert_eq!(all, 340.0);
        // One alone on its line is as wide as the board.
        assert_eq!(columns(&[(Size::Quarter, 60.0), (Size::Whole, 100.0), (Size::Half, 60.0)], 4).iter().map(|c| c.span).collect::<Vec<_>>(), [4, 4, 4]);
    }

    #[test]
    fn a_panel_is_put_among_those_that_show() {
        let mut board = as_it_comes(&PIECES);
        board[1].hidden = true;
        put(&mut board, "a", 1);
        assert_eq!(board.iter().map(|p| p.id).collect::<Vec<_>>(), ["b", "c", "a", "d", "e", "f"]);
        put(&mut board, "a", 99);
        assert_eq!(board.last().unwrap().id, "a");
        put(&mut board, "nobody", 0);
        assert_eq!(board.len(), PIECES.len());
    }
}
