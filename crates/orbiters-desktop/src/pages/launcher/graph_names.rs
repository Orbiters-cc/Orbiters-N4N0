//! Where the names of everyone a friend knows stand in the friends' graph (batch 1329): all of them, each by its picture or as near to it
//! as there is room, none over another. Plain geometry.
//!
//! - A name keeps the place beside its picture it had as long as that is free: while the graph turns, the names go with the pictures and
//!   only one that would come over another moves, a little aside where that will do.
//! - The nearest free place is found exactly: on each line near the picture, beside what stands there already.
use egui::{pos2, vec2, Pos2, Rect, Vec2};
use std::f32::consts::TAU;

/// Between two names, and between a name and its picture.
const APART: f32 = 2.0;
const BESIDE: f32 = 3.0;
/// How far between two lines tried.
const LINE: f32 = 7.0;
/// How far a name steps aside for another before it looks for a new place.
const ASIDE: usize = 10;
/// A name goes over somebody else's picture rather than so much farther away.
const OVER: f32 = 46.0;

/// A name to place.
#[derive(Clone, Copy, Debug)]
pub(super) struct Want {
    /// The picture's middle and its radius.
    pub at: Pos2,
    pub r: f32,
    pub size: Vec2,
    /// Where the name's middle was, from the picture's.
    pub was: Option<Vec2>,
}

/// What is taken, by lines of the view.
struct Taken {
    top: f32,
    high: f32,
    lines: Vec<Vec<Rect>>,
}

impl Taken {
    fn new(view: Rect, high: f32) -> Self {
        let high = high.max(4.0);
        Self { top: view.top(), high, lines: vec![Vec::new(); (view.height() / high).ceil().max(1.0) as usize + 1] }
    }
    fn lines(&self, top: f32, bottom: f32) -> std::ops::RangeInclusive<usize> {
        let line = |y: f32| (((y - self.top) / self.high).max(0.0) as usize).min(self.lines.len() - 1);
        line(top)..=line(bottom)
    }
    fn add(&mut self, r: Rect) {
        for k in self.lines(r.top(), r.bottom()) {
            self.lines[k].push(r);
        }
    }
    fn on(&self, top: f32, bottom: f32) -> impl Iterator<Item = &Rect> {
        self.lines[self.lines(top, bottom)].iter().flatten().filter(move |r| r.top() < bottom && r.bottom() > top)
    }
    fn free(&self, r: Rect) -> bool {
        self.on(r.top(), r.bottom()).all(|o| o.left() >= r.right() || o.right() <= r.left())
    }
}

fn clear(r: Rect) -> Rect {
    r.expand(APART * 0.5)
}

/// Where in `view` the middle of each name goes, clear of `out` and of each other; `None` for one there is no room for.
pub(super) fn place(view: Rect, out: &[Rect], wants: &[Want]) -> Vec<Option<Pos2>> {
    let mut places = vec![None; wants.len()];
    let high = wants.iter().map(|w| w.size.y).fold(8.0f32, f32::max) + APART;
    let (mut names, mut faces) = (Taken::new(view, high), Taken::new(view, high));
    out.iter().for_each(|r| names.add(*r));
    wants.iter().for_each(|w| faces.add(Rect::from_center_size(w.at, Vec2::splat(1.7 * w.r))));
    // Those that stay; then from the middle of them outwards, so that the inner ones are not walled in.
    let middle = wants.iter().fold(Vec2::ZERO, |a, w| a + near(view, w).to_vec2()) / wants.len().max(1) as f32;
    let mut order: Vec<(bool, f32, usize)> = wants.iter().enumerate().map(|(i, w)| (w.was.is_none(), (near(view, w).to_vec2() - middle).length(), i)).collect();
    order.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut moved = Vec::new();
    for (_, _, i) in order {
        let w = &wants[i];
        let fits = |c: &Pos2| {
            let r = Rect::from_center_size(*c, w.size);
            // (A hair's breadth is rounding.)
            view.expand(0.02).contains_rect(r) && names.free(clear(r).shrink(0.02)) && own(view, w).is_none_or(|o| !o.intersects(r))
        };
        // (Or a little aside of it, rather than off to another side.)
        let kept = w.was.and_then(|was| (0..=ASIDE * 12).map(|k| w.at + was + Vec2::angled(k as f32 * TAU / 12.0) * k.div_ceil(12) as f32).find(fits));
        match kept {
            Some(c) => {
                names.add(clear(Rect::from_center_size(c, w.size)));
                places[i] = Some(c);
            }
            None => moved.push(i),
        }
    }
    for i in moved {
        let w = &wants[i];
        let Some((far, over)) = nearest(view, &[&names], w, f32::INFINITY) else { continue };
        let c = nearest(view, &[&names, &faces], w, far + OVER).map_or(over, |(_, c)| c);
        names.add(clear(Rect::from_center_size(c, w.size)));
        places[i] = Some(c);
    }
    places
}

/// The picture's middle, or where the view ends towards it.
fn near(view: Rect, w: &Want) -> Pos2 {
    view.shrink2(w.size * 0.5).clamp(w.at)
}

/// Its own picture, which it does not cover unless that fills the view.
fn own(view: Rect, w: &Want) -> Option<Rect> {
    (w.r < 0.3 * view.height()).then(|| Rect::from_center_size(w.at, Vec2::splat(2.0 * w.r)))
}

/// The free place nearest to the picture of `w`, less than `limit` away, and how far that is.
fn nearest(view: Rect, taken: &[&Taken], w: &Want, limit: f32) -> Option<(f32, Pos2)> {
    let half = w.size * 0.5;
    let room = view.shrink2(half);
    if room.is_negative() {
        return None;
    }
    let at = near(view, w);
    let own = own(view, w);
    let mut best: Option<(f32, Pos2)> = None;
    let mut wall: Vec<(f32, f32)> = Vec::new();
    let mut line = |y: f32, best: &mut Option<(f32, Pos2)>| {
        if y < room.top() || y > room.bottom() {
            return;
        }
        let (top, bottom) = (y - half.y - APART * 0.5, y + half.y + APART * 0.5);
        // (Only what stands no farther aside than a place that would still be nearer.)
        let wide = best.map_or(limit, |b| b.0) + half.x;
        wall.clear();
        for r in taken.iter().flat_map(|t| t.on(top, bottom)) {
            let (a, b) = (r.left() - half.x - APART * 0.5, r.right() + half.x + APART * 0.5);
            if a < at.x + wide && b > at.x - wide {
                wall.push((a, b));
            }
        }
        wall.extend(own.filter(|o| o.top() - BESIDE < y + half.y && o.bottom() + BESIDE > y - half.y).map(|o| (o.left() - BESIDE - half.x, o.right() + BESIDE + half.x)));
        // From the picture to both sides, past each that stands in the way.
        for side in [1.0f32, -1.0] {
            let mut x = at.x;
            let mut on = true;
            while on && (x - at.x).abs() < wide {
                on = false;
                for (a, b) in &wall {
                    if x > *a + 0.01 && x < *b - 0.01 {
                        x = if side > 0.0 { *b } else { *a };
                        on = true;
                    }
                }
            }
            if on || x < room.left() - 0.01 || x > room.right() + 0.01 {
                continue;
            }
            let r = Rect::from_center_size(pos2(x, y), w.size);
            // (Under its picture rather than over it, and rather there than beside it.)
            let far = (r.clamp(at) - at).length() + 0.12 * (x - at.x).abs() + if y < at.y { 2.0 } else { 0.0 };
            if far < best.map_or(limit, |b| b.0) {
                *best = Some((far, pos2(x, y)));
            }
        }
    };
    let under = w.r + BESIDE + half.y;
    line(at.y + under, &mut best);
    line(at.y - under, &mut best);
    for k in 0..(view.height() / LINE) as usize {
        let d = k as f32 * LINE;
        if d - half.y > best.map_or(limit, |b| b.0) {
            break;
        }
        line(at.y + d, &mut best);
        line(at.y - d, &mut best);
    }
    best
}

/// The line from a picture to its name, where there is one to be drawn.
pub(super) fn thread(at: Pos2, r: f32, name: Rect) -> Option<[Pos2; 2]> {
    let to = name.clamp(at);
    let d = to - at;
    (d.length() > r + BESIDE + 4.0).then(|| [at + d.normalized() * (r + 1.0), to])
}

/// A name's letters and how wide it may be: the first for a few names, the next for more, or where there is no room.
pub(super) const SIZES: [(f32, f32); 7] = [(12.5, 150.0), (11.5, 140.0), (10.5, 124.0), (9.5, 110.0), (9.0, 92.0), (8.5, 74.0), (8.0, 58.0)];

pub(super) fn size_for(names: usize) -> usize {
    match names {
        0..=24 => 0,
        25..=60 => 1,
        61..=140 => 2,
        _ => 3,
    }
}

/// A name's plate around letters `w` wide.
pub(super) fn plate(points: f32, w: f32) -> Vec2 {
    vec2(w + 0.8 * points, (points * 1.5).ceil())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hundred and fifty and three hundred names, in a crowd: everyone has a place, in the view, over no other name and nothing that is
    /// kept clear. The graph a little further round: those that can stay do.
    #[test]
    fn every_name_has_a_place_of_its_own_and_keeps_it() {
        let view = Rect::from_min_size(pos2(8.0, 110.0), vec2(1180.0, 640.0));
        let out = [Rect::from_center_size(pos2(600.0, 430.0), Vec2::splat(60.0)), Rect::from_min_size(pos2(20.0, 560.0), vec2(330.0, 180.0))];
        for n in [20usize, 150, 300] {
            let (points, wide) = SIZES[size_for(n)];
            let crowd = |turn: f32| -> Vec<Want> {
                (0..n).map(|i| {
                    let a = i as f32 * 2.399_963 + turn;
                    let d = 300.0 * ((i as f32 + 0.5) / n as f32).sqrt();
                    // (A few out of the view.)
                    let far = if i % 29 == 7 { 3.0 } else { 1.0 };
                    Want { at: pos2(600.0 + 1.5 * d * far * a.cos(), 430.0 + 0.8 * d * a.sin()), r: 5.0 + (i % 7) as f32 * 2.0, size: plate(points, (32.0 + (i * 37 % 60) as f32).min(wide)), was: None }
                }).collect()
            };
            let check = |wants: &[Want], places: &[Option<Pos2>]| -> Vec<Rect> {
                let all: Vec<Rect> = wants.iter().zip(places).map(|(w, c)| Rect::from_center_size(c.expect("a place"), w.size)).collect();
                for (i, r) in all.iter().enumerate() {
                    assert!(view.expand(0.1).contains_rect(*r), "{n}: {r:?} is out of the view");
                    assert!(out.iter().chain(&all[..i]).all(|o| !o.shrink(0.05).intersects(r.shrink(0.05))), "{n}: {i} is over another");
                }
                all
            };
            let mut wants = crowd(0.0);
            let places = place(view, &out, &wants);
            check(&wants, &places);
            // Most are beside their picture.
            let far = wants.iter().zip(&places).filter(|(w, c)| thread(w.at, w.r, Rect::from_center_size(c.unwrap(), w.size)).is_some_and(|[a, b]| (b - a).length() > 120.0)).count();
            assert!(far <= n / 8, "{n}: {far} far away");
            for (w, c) in wants.iter_mut().zip(&places) {
                w.was = Some(c.unwrap() - w.at);
            }
            assert!(place(view, &out, &wants).iter().zip(&places).all(|(a, b)| a.unwrap().distance(b.unwrap()) < 0.1), "{n}: nothing moves while nothing moved");
            let mut next = crowd(0.004);
            next.iter_mut().zip(&wants).for_each(|(w, b)| w.was = b.was);
            let then = place(view, &out, &next);
            check(&next, &then);
            let stayed = next.iter().zip(&then).filter(|(w, c)| (c.unwrap() - w.at - w.was.unwrap()).length() < 0.1 + ASIDE as f32).count();
            assert!(stayed * 10 >= n * 9, "{n}: {stayed} stayed");
        }
    }
}
