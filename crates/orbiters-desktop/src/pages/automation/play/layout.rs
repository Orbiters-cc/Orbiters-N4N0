//! Where the blocks of a stack stand, in points at 100 %: a column, the blocks that hold others around theirs, and between any two the
//! place where one may be laid down.

use super::doc::{Block, Key, Spot, Stack};
use egui::{pos2, vec2, Pos2, Rect, Vec2};
use orbiters_n4n0_core::flows::{Start, Step};

/// A stack's width; a block's line, its tile, and the room between two blocks.
pub const W: f32 = 344.0;
pub const HEAD: f32 = 48.0;
pub const TILE: f32 = 32.0;
pub const GAP: f32 = 6.0;
/// The line with the "+" after the last block of a list, and the one that says "Otherwise".
pub const ADD: f32 = 30.0;
pub const LABEL: f32 = 30.0;
/// How far what a block holds stands in from its edges, and the ground's own margin.
const LEFT: f32 = 12.0;
const RIGHT: f32 = 8.0;
const PAD: f32 = 8.0;
/// Over a stack: its name and how it is.
pub const TOP: f32 = 62.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Start,
    Block,
    /// The ground of what a block holds; of what it does otherwise.
    Ground(bool),
    Otherwise,
    /// The same with nothing in it yet.
    AddOtherwise,
    /// The "+" of a list, the holder's second one or not.
    Add(bool),
    /// Where what is moved would lie.
    Hole,
}

/// A block's own line: how high, and its pieces (`P`) from the block's corner.
#[derive(Clone, Debug)]
pub struct Head<P> {
    pub h: f32,
    pub pieces: Vec<P>,
}

#[derive(Clone, Debug)]
pub struct Line<P> {
    pub key: Key,
    pub what: What,
    /// From the stack's corner; with all it holds.
    pub rect: Rect,
    pub head: f32,
    /// A line joins it to what is over it.
    pub joined: bool,
    pub pieces: Vec<P>,
}

/// A stack laid out.
#[derive(Clone, Debug)]
pub struct Laid<P> {
    pub lines: Vec<Line<P>>,
    pub size: Vec2,
    /// Every place a block can go, at which height.
    spots: Vec<(Spot, f32)>,
    /// The ground of each list, the inner ones after those that hold them.
    lists: Vec<(Key, bool, Rect)>,
}

pub enum Of<'a> {
    Start(&'a Start),
    Step(&'a Step),
}

struct Pen<'a, P> {
    laid: Laid<P>,
    hole: Option<(Spot, f32)>,
    /// Only to be looked at: no place where a block could be laid down.
    still: bool,
    head: &'a mut dyn FnMut(Of<'_>, f32) -> Head<P>,
}

/// `stack` with room for something `hole.1` high at `hole.0`. `head`: the line of a block that is so wide.
pub fn lay<P>(stack: &Stack, hole: Option<(Spot, f32)>, head: &mut dyn FnMut(Of<'_>, f32) -> Head<P>) -> Laid<P> {
    laid(stack, W, hole, false, head)
}

/// `stack` so wide, to be looked at alone: its blocks and nothing between them.
pub fn lay_still<P>(stack: &Stack, wide: f32, head: &mut dyn FnMut(Of<'_>, f32) -> Head<P>) -> Laid<P> {
    laid(stack, wide, None, true, head)
}

fn laid<P>(stack: &Stack, wide: f32, hole: Option<(Spot, f32)>, still: bool, head: &mut dyn FnMut(Of<'_>, f32) -> Head<P>) -> Laid<P> {
    let mut pen = Pen { laid: Laid { lines: Vec::new(), size: vec2(wide, 0.0), spots: Vec::new(), lists: Vec::new() }, hole, still, head };
    let mut y = 0.0;
    if let Some((key, start)) = &stack.start {
        let head = (pen.head)(Of::Start(start), wide);
        pen.laid.lines.push(Line { key: *key, what: What::Start, rect: Rect::from_min_size(Pos2::ZERO, vec2(wide, head.h)), head: head.h, joined: false, pieces: head.pieces });
        y = head.h + GAP;
    }
    y = pen.list(&stack.blocks, (stack.key, false), pos2(0.0, y), wide, stack.start.is_some());
    pen.laid.size.y = y;
    pen.laid.lists.insert(0, (stack.key, false, Rect::from_min_size(Pos2::ZERO, pen.laid.size)));
    pen.laid
}

impl<P> Pen<'_, P> {
    fn line(&mut self, key: Key, what: What, at: Pos2, size: Vec2, joined: bool) {
        self.laid.lines.push(Line { key, what, rect: Rect::from_min_size(at, size), head: size.y, joined, pieces: Vec::new() });
    }

    /// Where the list ends, its "+" with it.
    fn list(&mut self, blocks: &[Block], (holder, other): (Key, bool), at: Pos2, w: f32, mut joined: bool) -> f32 {
        let mut y = at.y;
        for n in 0..=blocks.len() {
            let spot = Spot { holder, other, at: n };
            self.laid.spots.push((spot, y - GAP * 0.5));
            if let Some((_, h)) = self.hole.filter(|h| h.0 == spot) {
                self.line(holder, What::Hole, pos2(at.x, y), vec2(w, h), joined);
                // (Within it, nothing is nearer.)
                self.laid.spots.push((spot, y + h * 0.5));
                self.laid.spots.push((spot, y + h));
                (y, joined) = (y + h + GAP, true);
            }
            let Some(b) = blocks.get(n) else { break };
            (y, joined) = (self.block(b, pos2(at.x, y), w, joined) + GAP, true);
        }
        if self.still {
            return y - GAP;
        }
        self.line(holder, What::Add(other), pos2(at.x, y), vec2(w, ADD), joined);
        y + ADD
    }

    fn block(&mut self, b: &Block, at: Pos2, w: f32, joined: bool) -> f32 {
        let head = (self.head)(Of::Step(&b.step), w);
        let n = self.laid.lines.len();
        self.laid.lines.push(Line { key: b.key, what: What::Block, rect: Rect::from_min_size(at, vec2(w, head.h)), head: head.h, joined, pieces: head.pieces });
        let mut y = at.y + head.h;
        if b.holds() == 0 {
            return y;
        }
        for (i, list) in b.lists.iter().enumerate().take(b.holds()) {
            let other = i == 1;
            if self.still && list.is_empty() {
                continue;
            }
            if other && list.is_empty() && !self.hole.is_some_and(|(s, _)| s.holder == b.key && s.other) {
                let r = Rect::from_min_size(pos2(at.x, y), vec2(w, LABEL));
                self.line(b.key, What::AddOtherwise, r.min, r.size(), false);
                self.laid.spots.push((Spot { holder: b.key, other, at: 0 }, r.center().y));
                self.laid.lists.push((b.key, other, r));
                y += LABEL;
                continue;
            }
            let top = y;
            if other {
                self.line(b.key, What::Otherwise, pos2(at.x, y), vec2(w, LABEL), false);
                y += LABEL;
            }
            let (ground, corner) = (self.laid.lines.len(), pos2(at.x + LEFT, y));
            self.line(b.key, What::Ground(other), corner, vec2(w - LEFT - RIGHT, 0.0), false);
            let place = self.laid.lists.len();
            self.laid.lists.push((b.key, other, Rect::NOTHING));
            let end = self.list(list, (b.key, other), corner + vec2(PAD, PAD), w - LEFT - RIGHT - PAD * 2.0, false) + if self.still { PAD } else { 4.0 };
            let r = Rect::from_min_max(corner, pos2(at.x + w - RIGHT, end));
            // (Its name is part of the second list: what lies over it stays with it once room is made.)
            (self.laid.lines[ground].rect, self.laid.lists[place].2) = (r, r.with_min_y(top));
            y = end;
        }
        y += RIGHT;
        self.laid.lines[n].rect.max.y = y;
        y
    }
}

impl<P> Laid<P> {
    /// Where something let go at `p` (from the stack's corner) would lie: the nearest place of the innermost list there. None: it is not
    /// over the stack, nor just beside it.
    pub fn spot(&self, p: Pos2) -> Option<Spot> {
        let near = Rect::from_min_size(Pos2::ZERO, self.size).expand2(vec2(36.0, 30.0));
        if !near.contains(p) {
            return None;
        }
        let (holder, other, _) = self.lists.iter().rev().find(|(.., r)| r.contains(p)).or(self.lists.first())?;
        let mine = self.spots.iter().filter(|(s, _)| s.holder == *holder && s.other == *other);
        mine.min_by(|a, b| (a.1 - p.y).abs().total_cmp(&(b.1 - p.y).abs())).map(|(s, _)| *s)
    }

    /// The line of a block or of what starts the stack.
    pub fn of(&self, key: Key) -> Option<&Line<P>> {
        self.lines.iter().find(|l| l.key == key && matches!(l.what, What::Start | What::Block))
    }
}

/// The room between two stacks side by side.
const BESIDE: f32 = 44.0;

/// Where a stack of this size goes among others (each its corner and its size), in so many columns: under the shortest one.
pub fn free(others: &[(Pos2, Vec2)], columns: usize) -> Pos2 {
    let bottom = |x: f32| others.iter().filter(|(at, size)| at.x < x + W + BESIDE * 0.5 && at.x + size.x > x - BESIDE * 0.5).map(|(at, size)| at.y + size.y).fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.max(b))));
    (0..columns.max(1))
        .map(|c| {
            let x = c as f32 * (W + BESIDE);
            pos2(x, bottom(x).map_or(0.0, |b| b + TOP + 34.0))
        })
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap_or_default()
}

/// The least zoom at which the blocks' words are still read: the playground opens no smaller.
pub const READS: f32 = 0.65;

/// Where stacks of these sizes lie when none has a place yet: in as many columns as show them the largest in `sight`, or, where that would
/// be too small to read, as many as are read side by side.
pub fn arrange(sizes: &[Vec2], sight: Vec2) -> Vec<Pos2> {
    let wide = |columns: usize| columns as f32 * (W + BESIDE) - BESIDE;
    let lie = |columns: usize| {
        let mut all: Vec<(Pos2, Vec2)> = Vec::new();
        for size in sizes {
            all.push((free(&all, columns), *size));
        }
        let high = all.iter().map(|(at, size)| at.y + size.y).fold(0.0, f32::max) + TOP;
        ((sight.x / wide(columns)).min(sight.y / high).min(1.0), all)
    };
    let mut best = lie(1);
    for columns in 2..=sizes.len().min(12) {
        let next = lie(columns);
        // As large either way: side by side, with room under each.
        if next.0 >= best.0 {
            best = next;
        }
    }
    if best.0 < READS {
        let beside = (1..=12).take_while(|c| *c == 1 || wide(*c) * READS <= sight.x).last().unwrap_or(1);
        best = lie(beside);
    }
    best.1.into_iter().map(|(at, _)| at).collect()
}

/// The nearest place right of `at`, then under it, where a stack of `size` covers none of the others.
pub fn beside(at: Pos2, size: Vec2, others: &[(Pos2, Vec2)]) -> Pos2 {
    let room = |p: Pos2| {
        let mine = Rect::from_min_size(p - vec2(0.0, TOP), size + vec2(0.0, TOP)).expand(8.0);
        others.iter().map(|(at, size)| Rect::from_min_size(*at - vec2(0.0, TOP), *size + vec2(0.0, TOP))).find(|r| r.intersects(mine))
    };
    let mut p = at;
    for n in 0..200 {
        let Some(taken) = room(p) else { return p };
        p = if n % 4 == 3 { pos2(at.x, taken.bottom() + TOP + 34.0) } else { pos2(taken.right() + 44.0, p.y) };
    }
    p
}

#[cfg(test)]
mod tests {
    use super::super::doc::{Doc, Drawn};
    use super::*;
    use orbiters_n4n0_core::flows::walk::How;
    use orbiters_n4n0_core::flows::{Check, Clock};

    fn stack(steps: Vec<Step>) -> Doc {
        let mut doc = Doc::default();
        doc.add(None, [0.0, 0.0], Drawn { start: Some(Start::Press), steps, name: String::new(), once: false, until: None, rest: 0 });
        doc
    }

    fn laid(doc: &Doc, hole: Option<(Spot, f32)>) -> Laid<()> {
        lay(&doc.stacks[0], hole, &mut |_, _| Head { h: HEAD, pieces: Vec::new() })
    }

    fn held() -> Doc {
        let inner = Step::Loop { how: How::Times { times: 2 }, steps: vec![Step::Picture, Step::Picture] };
        stack(vec![Step::Picture, Step::If { only_if: vec![Check::Clock(Clock::Playing)], steps: vec![inner], otherwise: Vec::new() }, Step::Picture])
    }

    #[test]
    fn nothing_covers_anything_that_does_not_hold_it() {
        let doc = held();
        let laid = laid(&doc, None);
        let blocks: Vec<&Line<()>> = laid.lines.iter().filter(|l| l.what == What::Block).collect();
        assert_eq!(blocks.len(), 6);
        for (i, a) in blocks.iter().enumerate() {
            assert!(Rect::from_min_size(Pos2::ZERO, laid.size).contains_rect(a.rect), "{a:?}");
            for b in &blocks[i + 1..] {
                let holds = doc.block(a.key).unwrap().has(b.key);
                assert_eq!(a.rect.contains_rect(b.rect), holds);
                assert_eq!(a.rect.intersects(b.rect), holds, "{a:?} {b:?}");
            }
        }
    }

    /// Every place can be reached, and once something is held there it stays there: the room made for it does not send it away.
    #[test]
    fn to_be_looked_at_there_is_nothing_but_the_blocks() {
        let doc = held();
        let laid = lay_still(&doc.stacks[0], 260.0, &mut |_, _| Head::<()> { h: HEAD, pieces: Vec::new() });
        assert!(laid.lines.iter().all(|l| !matches!(l.what, What::Add(_) | What::AddOtherwise | What::Hole)));
        let last = laid.lines.iter().map(|l| l.rect.bottom()).fold(0.0, f32::max);
        assert_eq!((laid.size.x, laid.size.y), (260.0, last), "no room is left under the last");
        assert!(laid.lines.iter().all(|l| l.rect.right() <= 260.0));
    }

    #[test]
    fn every_place_is_reached_and_holds_still() {
        let doc = held();
        let before = laid(&doc, None);
        let mut places = std::collections::HashSet::new();
        let mut y = -20.0;
        while y < before.size.y + 20.0 {
            for x in [40.0, W * 0.5] {
                let p = pos2(x, y);
                let Some(spot) = before.spot(p) else { continue };
                places.insert(spot);
                let mut now = spot;
                // The pointer rests: at most it settles once more.
                for _ in 0..3 {
                    now = laid(&doc, Some((now, HEAD))).spot(p).unwrap();
                }
                assert_eq!(laid(&doc, Some((now, HEAD))).spot(p), Some(now), "at {p:?}");
            }
            y += 3.0;
        }
        // Four in the stack, two in the "only if", one otherwise, three in the repeat.
        assert_eq!(places.len(), 10, "{places:?}");
        assert!(before.spot(pos2(W + 80.0, 40.0)).is_none());
    }

    /// They are as large as they can be, and never too small to read, whatever there is.
    #[test]
    fn flows_without_a_place_use_the_room_there_is() {
        let across = |sizes: &[Vec2], sight: Vec2| arrange(sizes, sight).iter().map(|p| p.x + W).fold(0.0, f32::max);
        let tall = [vec2(W, 640.0), vec2(W, 620.0), vec2(W, 400.0)];
        assert_eq!(across(&tall, vec2(770.0, 600.0)), 3.0 * (W + BESIDE) - BESIDE, "side by side, not two and one under them");
        assert_eq!(across(&[vec2(W, 200.0); 2], vec2(770.0, 600.0)), 2.0 * W + BESIDE);
        let many = [vec2(W, 500.0); 20];
        for sight in [vec2(540.0, 500.0), vec2(770.0, 600.0), vec2(2_000.0, 1_100.0)] {
            let wide = across(&many, sight) * READS;
            assert!(wide <= sight.x && wide + (W + BESIDE) * READS > sight.x, "{sight:?}: {wide}");
        }
    }

    #[test]
    fn new_stacks_find_room() {
        let mut all: Vec<(Pos2, Vec2)> = Vec::new();
        for h in [300.0, 100.0, 200.0, 500.0, 80.0] {
            let at = free(&all, 2);
            let size = vec2(W, h);
            assert!(all.iter().all(|(a, s)| !Rect::from_min_size(*a - vec2(0.0, TOP), *s + vec2(0.0, TOP)).intersects(Rect::from_min_size(at - vec2(0.0, TOP), size + vec2(0.0, TOP)))));
            all.push((at, size));
        }
        let at = beside(pos2(0.0, 0.0), vec2(W, 200.0), &all);
        assert!(all.iter().all(|(a, s)| !Rect::from_min_size(*a, *s).intersects(Rect::from_min_size(at, vec2(W, 200.0)))));
    }
}
