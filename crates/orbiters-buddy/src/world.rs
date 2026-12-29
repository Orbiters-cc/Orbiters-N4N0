//! The desktop as a place to stand in: what is ground, what is a wall, where a body lands and what it can jump to. Pure: numbers in,
//! numbers out. Physical pixels of the whole desktop, y down.

/// A box: left, top, right, bottom.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}
pub const fn r(x0: f32, y0: f32, x1: f32, y1: f32) -> R {
    R { x0, y0, x1, y1 }
}
impl R {
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }
    pub fn has(&self, p: P) -> bool {
        p.x >= self.x0 && p.x < self.x1 && p.y >= self.y0 && p.y < self.y1
    }
    pub fn over(&self, o: &R) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }
    pub fn moved(&self, x: f32, y: f32) -> R {
        r(self.x0 + x, self.y0 + y, self.x1 + x, self.y1 + y)
    }
    pub fn covers(&self, o: &R) -> bool {
        self.x0 <= o.x0 && self.y0 <= o.y0 && self.x1 >= o.x1 && self.y1 >= o.y1
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct P {
    pub x: f32,
    pub y: f32,
}
pub const fn p(x: f32, y: f32) -> P {
    P { x, y }
}
impl std::ops::Add for P {
    type Output = P;
    fn add(self, o: P) -> P {
        p(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Sub for P {
    type Output = P;
    fn sub(self, o: P) -> P {
        p(self.x - o.x, self.y - o.y)
    }
}
impl std::ops::Mul<f32> for P {
    type Output = P;
    fn mul(self, k: f32) -> P {
        p(self.x * k, self.y * k)
    }
}
impl P {
    pub fn long(self) -> f32 {
        self.x.hypot(self.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub id: u64,
    pub all: R,
    /// 1 at 96 dots an inch.
    pub scale: f32,
}
/// A taskbar as it is shown now; one that is hidden is not here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub id: u64,
    pub r: R,
}
/// A window that is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub id: u64,
    pub r: R,
    /// It may be pushed: a plain window of a program that has no more rights than this one, neither maximised nor full-screen.
    pub moves: bool,
}
/// What one stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum On {
    Floor(u64),
    Bar(u64),
    Pane(u64),
}
/// A stretch of ground, with nothing before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ledge {
    pub on: On,
    pub y: f32,
    pub x0: f32,
    pub x1: f32,
    /// There is room above it to stand up; else only to sit.
    pub stand: bool,
}
impl Ledge {
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn holds(&self, x: f32) -> bool {
        x >= self.x0 && x <= self.x1
    }
    /// The nearest place on it, `edge` from its ends (its middle where it is narrower).
    pub fn near(&self, x: f32, edge: f32) -> f32 {
        let e = edge.min(self.w() * 0.5);
        x.clamp(self.x0 + e, self.x1 - e)
    }
}
/// The part of a window's side that shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Side {
    pub pane: u64,
    /// The window's left side: one stands left of it.
    pub left: bool,
    pub x: f32,
    pub y0: f32,
    pub y1: f32,
    pub moves: bool,
}

/// How large the body is here, pixels: the hips above the ground, and what it needs above the ground to stand and to sit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub hip: f32,
    pub stand: f32,
    pub sit: f32,
}
impl Size {
    /// `hip` pixels to the hips, on a body `top` hip heights tall.
    pub fn new(hip: f32, top: f32) -> Self {
        Self { hip, stand: hip * (top + 0.05), sit: hip * (top - 0.75) }
    }
}

/// Its place in the app's window, on the desktop: under its feet, and how large it is there, pixels to its hips.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: P,
    pub hip: f32,
}

/// One leap from `a` to `b`, `over` pixels over the higher of the two: where it is, `x` 0 to 1 of the way there.
pub fn arc(a: P, b: P, over: f32, x: f32) -> P {
    let top = a.y.min(b.y) - over.max(1.0);
    let (up, down) = ((a.y - top).sqrt(), (b.y - top).sqrt());
    // Of the way, where it is highest: it falls as it rose.
    let mid = up / (up + down);
    let far = (x - mid) * (up + down);
    p(a.x + (b.x - a.x) * x, top + far * far)
}

/// Pixels a second a second, for each pixel of hip height: brisk, as in a cartoon.
pub const G: f32 = 21.0;
/// How high it leaps at most, how far sideways, hip heights.
pub const LEAP_UP: f32 = 12.0;
pub const LEAP_FAR: f32 = 5.0;
/// How far a foot keeps from the end of a ledge, hip heights.
pub const TOE: f32 = 0.24;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub screens: Vec<Screen>,
    pub bars: Vec<Bar>,
    /// From the front to the back.
    pub panes: Vec<Pane>,
}

/// `from` without `cut`.
fn without(from: &mut Vec<(f32, f32)>, cut: (f32, f32)) {
    let mut out = Vec::with_capacity(from.len() + 1);
    for &(a, b) in from.iter() {
        if cut.1 <= a || cut.0 >= b {
            out.push((a, b));
            continue;
        }
        if cut.0 > a {
            out.push((a, cut.0));
        }
        if cut.1 < b {
            out.push((cut.1, b));
        }
    }
    *from = out;
}

impl World {
    pub fn pane(&self, id: u64) -> Option<&Pane> {
        self.panes.iter().find(|q| q.id == id)
    }
    /// The box that what one stands on belongs to: one rides along with it.
    pub fn place(&self, on: On) -> Option<R> {
        match on {
            On::Floor(i) => self.screens.iter().find(|s| s.id == i).map(|s| s.all),
            On::Bar(i) => self.bars.iter().find(|b| b.id == i).map(|b| b.r),
            On::Pane(i) => self.pane(i).map(|q| q.r),
        }
    }
    /// The screen a point is on, or the nearest one.
    pub fn screen(&self, at: P) -> Option<&Screen> {
        let far = |s: &Screen| {
            let (dx, dy) = ((s.all.x0 - at.x).max(at.x - s.all.x1).max(0.0), (s.all.y0 - at.y).max(at.y - s.all.y1).max(0.0));
            dx.hypot(dy)
        };
        self.screens.iter().min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Everything one can stand or sit on, highest first.
    pub fn ledges(&self, z: Size) -> Vec<Ledge> {
        let mut out: Vec<Ledge> = vec![];
        let least = z.hip * 2.2 * TOE;
        for s in &self.screens {
            let on_it: Vec<&Bar> = self.bars.iter().filter(|b| b.r.over(&s.all)).collect();
            // The screen's own bottom, where no taskbar is.
            let mut free = vec![(s.all.x0, s.all.x1)];
            let mut bottom = s.all.y1;
            for b in &on_it {
                if b.r.w() >= b.r.h() {
                    if b.r.y1 >= s.all.y1 - 2.0 {
                        without(&mut free, (b.r.x0, b.r.x1));
                        bottom = bottom.min(b.r.y0);
                        let (x0, x1) = (b.r.x0.max(s.all.x0), b.r.x1.min(s.all.x1));
                        if x1 - x0 >= least {
                            out.push(Ledge { on: On::Bar(b.id), y: b.r.y0, x0, x1, stand: true });
                        }
                    }
                } else {
                    without(&mut free, (b.r.x0, b.r.x1));
                }
            }
            out.extend(free.iter().filter(|(a, b)| b - a >= least).map(|&(x0, x1)| Ledge { on: On::Floor(s.id), y: s.all.y1, x0, x1, stand: true }));
            // (A taskbar at the top takes its room from what stands under it.)
            let top = on_it.iter().filter(|b| b.r.w() >= b.r.h() && b.r.y0 <= s.all.y0 + 2.0).map(|b| b.r.y1).fold(s.all.y0, f32::max);
            for (i, q) in self.panes.iter().enumerate() {
                let y = q.r.y0;
                // As good as on the ground, or above the screen.
                if y < top + z.sit || y > bottom - z.hip * 0.35 {
                    continue;
                }
                let mut free = vec![(q.r.x0.max(s.all.x0), q.r.x1.min(s.all.x1))];
                for b in self.panes[..i].iter().map(|b| &b.r).chain(on_it.iter().map(|b| &b.r)) {
                    if b.y0 < y + 3.0 && b.y1 > y - 3.0 {
                        without(&mut free, (b.x0, b.x1));
                    }
                }
                out.extend(free.iter().filter(|(a, b)| b - a >= least).map(|&(x0, x1)| Ledge { on: On::Pane(q.id), y, x0, x1, stand: y >= top + z.stand }));
            }
        }
        out.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x0.total_cmp(&b.x0)));
        // Two screens side by side with one ground.
        let mut joined: Vec<Ledge> = vec![];
        for l in out {
            match joined.last_mut() {
                Some(k) if !matches!(k.on, On::Pane(_)) && !matches!(l.on, On::Pane(_)) && (k.y - l.y).abs() < 1.0 && (l.x0 - k.x1).abs() < 2.0 => k.x1 = l.x1,
                _ => joined.push(l),
            }
        }
        joined
    }

    /// Every side of a window that shows, cut to what of it is not covered.
    pub fn sides(&self, z: Size) -> Vec<Side> {
        let mut out = vec![];
        for (i, q) in self.panes.iter().enumerate() {
            for left in [true, false] {
                let x = if left { q.r.x0 } else { q.r.x1 };
                // Something of the desktop is beside it, not the end of all screens.
                let beside = if left { x - 0.7 * z.hip } else { x + 0.7 * z.hip };
                let Some(s) = self.screens.iter().find(|s| s.all.x0 <= x.min(beside) && s.all.x1 >= x.max(beside) && s.all.y0 < q.r.y1 && s.all.y1 > q.r.y0) else { continue };
                let mut free = vec![(q.r.y0.max(s.all.y0), q.r.y1.min(s.all.y1))];
                for b in &self.panes[..i] {
                    if b.r.x0 < x + 3.0 && b.r.x1 > x - 3.0 {
                        without(&mut free, (b.r.y0, b.r.y1));
                    }
                }
                out.extend(free.iter().filter(|(a, b)| b - a >= 0.5 * z.hip).map(|&(y0, y1)| Side { pane: q.id, left, x, y0, y1, moves: q.moves }));
            }
        }
        out
    }

    /// How far a window can go this way before it meets the end of its screen.
    pub fn room(&self, pane: u64, right: bool) -> f32 {
        let Some(q) = self.pane(pane) else { return 0.0 };
        let mid = p((q.r.x0 + q.r.x1) * 0.5, (q.r.y0 + q.r.y1) * 0.5);
        let Some(s) = self.screen(mid) else { return 0.0 };
        if right { (s.all.x1 - q.r.x1).max(0.0) } else { (q.r.x0 - s.all.x0).max(0.0) }
    }

    /// The left and right ends of the desktop at this height.
    pub fn ends(&self, at: P) -> (f32, f32) {
        let mut row: Vec<R> = self.screens.iter().map(|s| s.all).filter(|a| a.y0 <= at.y && a.y1 > at.y).collect();
        if row.is_empty() {
            row.extend(self.screen(at).map(|s| s.all));
        }
        row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        // Those that touch are one.
        let (mut a, mut b) = (f32::NAN, f32::NAN);
        for s in row {
            if a.is_nan() || s.x0 > b + 2.0 {
                if !a.is_nan() && at.x <= b {
                    break;
                }
                (a, b) = (s.x0, s.x1);
            } else {
                b = b.max(s.x1);
            }
        }
        (a, b)
    }
}

/// The ledge under one's feet, `slack` pixels up or down.
pub fn under(ledges: &[Ledge], at: P, slack: f32) -> Option<&Ledge> {
    ledges.iter().filter(|l| l.holds(at.x) && (l.y - at.y).abs() <= slack).min_by(|a, b| (a.y - at.y).abs().total_cmp(&(b.y - at.y).abs()))
}

/// What happens to a body on its way through the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Met {
    Air,
    /// Its feet come down on this one.
    Ground(Ledge, P),
    /// It goes against a side or the desktop's end, at this place of its feet; `right` when that is on its right.
    Wall { at: P, right: bool },
}

/// The way of the feet from `a` to `b` in one step. `ignore` is ground it has just left, `half` how wide the body is to each side.
pub fn sweep(w: &World, ledges: &[Ledge], sides: &[Side], a: P, b: P, half: f32, tall: f32, ignore: Option<&Ledge>) -> Met {
    let mut first: Option<(f32, Met)> = None;
    let mut meet = |t: f32, m: Met| {
        if first.as_ref().is_none_or(|f| t < f.0) {
            first = Some((t, m));
        }
    };
    if b.y > a.y {
        for l in ledges.iter().filter(|l| Some(*l) != ignore && l.y >= a.y && l.y <= b.y) {
            let t = (l.y - a.y) / (b.y - a.y);
            let x = a.x + (b.x - a.x) * t;
            if l.holds(x) {
                meet(t, Met::Ground(*l, p(x, l.y)));
            }
        }
    }
    let right = b.x > a.x;
    let s = if right { half } else { -half };
    if b.x != a.x {
        // Window sides from outside only: what is thrown while before a window stays before it.
        for d in sides.iter().filter(|d| d.left == right) {
            let t = (d.x - s - a.x) / (b.x - a.x);
            if (0.0..=1.0).contains(&t) {
                let y = a.y + (b.y - a.y) * t;
                if y - tall * 0.35 < d.y1 && y - tall * 0.75 > d.y0 {
                    meet(t, Met::Wall { at: p(d.x - s, y), right });
                }
            }
        }
        let (x0, x1) = w.ends(p(a.x, a.y - tall * 0.5));
        let end = if right { x1 } else { x0 };
        let t = (end - s - a.x) / (b.x - a.x);
        if (b.x + s - end) * s.signum() > 0.0 {
            meet(t.clamp(0.0, 1.0), Met::Wall { at: p(end - s, a.y + (b.y - a.y) * t.clamp(0.0, 1.0)), right });
        }
    }
    first.map_or(Met::Air, |f| f.1)
}

/// A jump from one ledge to another: where the feet leave and come down, how it leaves (pixels a second) and how long it is in the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    pub from: P,
    pub to: P,
    pub on: On,
    pub v: P,
    pub secs: f32,
}
impl Jump {
    /// As high as is needed, and a little over the edge.
    pub fn new(from: P, to: P, on: On, z: Size) -> Self {
        let g = G * z.hip;
        let up = (from.y - to.y).max(0.0) + z.hip * (0.22 + 0.10 * ((from.x - to.x).abs() / z.hip)).min(0.7);
        let vy = (2.0 * g * up).sqrt();
        let down = (2.0 * (up + to.y - from.y).max(0.0) / g).sqrt();
        let secs = vy / g + down;
        Self { from, to, on, v: p((to.x - from.x) / secs, -vy), secs }
    }
    pub fn at(&self, t: f32, z: Size) -> P {
        self.from + self.v * t + p(0.0, 0.5 * G * z.hip * t * t)
    }
}

/// The jump from ledge `a` to ledge `b`, begun where it is shortest, as near to `x` as that allows; none where it is out of reach.
pub fn jump(a: &Ledge, b: &Ledge, x: f32, z: Size) -> Option<Jump> {
    if !b.stand && b.w() < z.hip || a == b || (a.y - b.y).abs() < 1.0 && a.x1 >= b.x0 && b.x1 >= a.x0 {
        return None;
    }
    let toe = TOE * z.hip;
    let from = a.near(b.near(x, toe), toe);
    let to = b.near(from, toe + 0.1 * z.hip);
    let (up, far) = ((a.y - b.y) / z.hip, (to - from).abs() / z.hip);
    // A long way sideways goes not as high.
    (up <= LEAP_UP - far && far <= LEAP_FAR).then(|| Jump::new(p(from, a.y), p(to, b.y), b.on, z))
}

/// The jumps that lead from ledge `from`, standing at `x`, to ledge `to`, fewest first; empty when it is there.
pub fn way(ledges: &[Ledge], from: usize, to: usize, x: f32, z: Size) -> Option<Vec<Jump>> {
    let mut came: Vec<Option<(usize, Jump)>> = vec![None; ledges.len()];
    let mut next = std::collections::VecDeque::from([(from, x)]);
    let mut seen = vec![false; ledges.len()];
    *seen.get_mut(from)? = true;
    while let Some((i, x)) = next.pop_front() {
        if i == to {
            let (mut out, mut k) = (vec![], to);
            while let Some((from, j)) = came[k] {
                out.push(j);
                k = from;
            }
            out.reverse();
            return Some(out);
        }
        for (k, l) in ledges.iter().enumerate() {
            if !seen[k] && l.stand && let Some(j) = jump(&ledges[i], l, x, z) {
                seen[k] = true;
                came[k] = Some((i, j));
                next.push_back((k, j.to.x));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z: Size = Size { hip: 100.0, stand: 205.0, sit: 125.0 };
    fn one() -> World {
        World {
            screens: vec![Screen { id: 1, all: r(0.0, 0.0, 2560.0, 1440.0), scale: 1.0 }],
            bars: vec![Bar { id: 9, r: r(0.0, 1392.0, 2560.0, 1440.0) }],
            panes: vec![Pane { id: 11, r: r(900.0, 600.0, 1500.0, 1100.0), moves: true }, Pane { id: 12, r: r(300.0, 400.0, 1200.0, 1300.0), moves: true }],
        }
    }

    #[test]
    fn the_taskbar_and_what_shows_of_the_tops_are_ground() {
        let l = one().ledges(Z);
        let on = |id| l.iter().filter(|l| l.on == id).copied().collect::<Vec<_>>();
        assert_eq!(on(On::Bar(9)), [Ledge { on: On::Bar(9), y: 1392.0, x0: 0.0, x1: 2560.0, stand: true }]);
        assert!(on(On::Floor(1)).is_empty(), "the taskbar lies on it");
        assert_eq!(on(On::Pane(12)).len(), 1);
        assert_eq!(on(On::Pane(12))[0].x1, 1200.0, "nothing covers its top");
        // The front one brought up: it covers the end of the other's top.
        let mut w = one();
        w.panes[0].r = r(900.0, 300.0, 1500.0, 900.0);
        let l = w.ledges(Z);
        assert_eq!(l.iter().find(|l| l.on == On::Pane(12)).map(|l| (l.x0, l.x1)), Some((300.0, 900.0)));
    }

    #[test]
    fn a_top_covered_in_the_middle_is_two_ledges() {
        let mut w = one();
        w.panes[0].r = r(500.0, 300.0, 700.0, 900.0);
        let l: Vec<_> = w.ledges(Z).into_iter().filter(|l| l.on == On::Pane(12)).map(|l| (l.x0, l.x1)).collect();
        assert_eq!(l, [(300.0, 500.0), (700.0, 1200.0)]);
    }

    #[test]
    fn no_ground_above_the_screen_nor_on_a_maximised_window() {
        let mut w = one();
        w.panes = vec![Pane { id: 1, r: r(-8.0, -8.0, 2568.0, 1400.0), moves: false }];
        assert!(w.ledges(Z).iter().all(|l| l.on == On::Bar(9)));
        // Room to sit, not to stand.
        w.panes = vec![Pane { id: 1, r: r(100.0, 150.0, 800.0, 900.0), moves: true }];
        assert_eq!(w.ledges(Z)[0], Ledge { on: On::Pane(1), y: 150.0, x0: 100.0, x1: 800.0, stand: false });
        // As good as on the taskbar.
        w.panes = vec![Pane { id: 1, r: r(100.0, 1370.0, 800.0, 1900.0), moves: true }];
        assert!(w.ledges(Z).iter().all(|l| l.on == On::Bar(9)));
    }

    #[test]
    fn the_taskbar_on_any_side_or_hidden() {
        let mut w = one();
        w.panes.clear();
        w.bars.clear();
        assert_eq!(w.ledges(Z), [Ledge { on: On::Floor(1), y: 1440.0, x0: 0.0, x1: 2560.0, stand: true }]);
        w.bars = vec![Bar { id: 9, r: r(0.0, 0.0, 72.0, 1440.0) }];
        assert_eq!(w.ledges(Z), [Ledge { on: On::Floor(1), y: 1440.0, x0: 72.0, x1: 2560.0, stand: true }]);
        w.bars = vec![Bar { id: 9, r: r(0.0, 0.0, 2560.0, 48.0) }];
        assert_eq!(w.ledges(Z), [Ledge { on: On::Floor(1), y: 1440.0, x0: 0.0, x1: 2560.0, stand: true }]);
        w.panes = vec![Pane { id: 1, r: r(100.0, 160.0, 800.0, 900.0), moves: true }];
        assert!(w.ledges(Z).iter().all(|l| l.on != On::Pane(1)), "under a bar at the top there is less room");
    }

    #[test]
    fn two_screens_of_one_height_are_one_floor_and_others_are_two() {
        let mut w = one();
        w.panes.clear();
        w.screens.push(Screen { id: 2, all: r(2560.0, 0.0, 5120.0, 1440.0), scale: 1.5 });
        w.bars.push(Bar { id: 8, r: r(2560.0, 1392.0, 5120.0, 1440.0) });
        assert_eq!(w.ledges(Z).len(), 1);
        assert_eq!(w.ledges(Z)[0].x1, 5120.0);
        w.screens[1].all = r(2560.0, 200.0, 4480.0, 1280.0);
        w.bars[1].r = r(2560.0, 1220.0, 4480.0, 1280.0);
        let l = w.ledges(Z);
        assert_eq!(l.len(), 2);
        assert!(jump(&l[1], &l[0], 2500.0, Z).is_some() && jump(&l[0], &l[1], 2600.0, Z).is_some());
        assert_eq!(w.ends(p(100.0, 1000.0)), (0.0, 4480.0));
        assert_eq!(w.ends(p(100.0, 100.0)), (0.0, 2560.0), "beside the small screen's top is nothing");
    }

    #[test]
    fn it_falls_onto_the_first_ledge_and_never_through_it() {
        let w = one();
        let (l, s) = (w.ledges(Z), w.sides(Z));
        let mut at = p(700.0, 100.0);
        let mut v = 0.0;
        let mut seen = None;
        for _ in 0..400 {
            v += G * Z.hip / 60.0;
            let to = at + p(0.0, v / 60.0);
            if let Met::Ground(g, p) = sweep(&w, &l, &s, at, to, 20.0, 200.0, None) {
                seen = Some((g.on, p.y));
                break;
            }
            at = to;
        }
        assert_eq!(seen, Some((On::Pane(12), 400.0)));
        // One step over all of the screen, from below the first top: past it, onto the taskbar.
        assert!(matches!(sweep(&w, &l, &s, p(2000.0, 500.0), p(2000.0, 9000.0), 20.0, 200.0, None), Met::Ground(g, _) if g.on == On::Bar(9)));
        // Upward it goes through.
        assert_eq!(sweep(&w, &l, &s, p(700.0, 700.0), p(700.0, 100.0), 20.0, 200.0, None), Met::Air);
    }

    #[test]
    fn thrown_against_a_side_from_outside_it_stops_there_but_not_from_before_the_window() {
        let w = one();
        let (l, s) = (w.ledges(Z), w.sides(Z));
        let hit = sweep(&w, &l, &s, p(100.0, 1200.0), p(600.0, 1190.0), 20.0, 200.0, None);
        assert!(matches!(hit, Met::Wall { at, right: true } if (at.x - 280.0).abs() < 0.01), "{hit:?}");
        assert_eq!(sweep(&w, &l, &s, p(400.0, 1000.0), p(800.0, 1000.0), 20.0, 200.0, None), Met::Air);
        // The end of the desktop always.
        assert!(matches!(sweep(&w, &l, &s, p(2500.0, 300.0), p(2900.0, 290.0), 20.0, 200.0, None), Met::Wall { at, right: true } if at.x == 2540.0));
        assert!(matches!(sweep(&w, &l, &s, p(50.0, 300.0), p(-900.0, 290.0), 20.0, 200.0, None), Met::Wall { at, right: false } if at.x == 20.0));
    }

    #[test]
    fn a_jump_leaves_and_lands_where_it_says_and_passes_over_the_edge() {
        for (a, b) in [((100.0, 1392.0), (300.0, 900.0)), ((500.0, 400.0), (650.0, 1392.0)), ((0.0, 500.0), (400.0, 500.0))] {
            let j = Jump::new(p(a.0, a.1), p(b.0, b.1), On::Bar(9), Z);
            let end = j.at(j.secs, Z);
            assert!((end - j.to).long() < 0.6, "{end:?} {:?}", j.to);
            let top = (0..100).map(|k| j.at(j.secs * k as f32 / 100.0, Z).y).fold(f32::MAX, f32::min);
            assert!(top < a.1.min(b.1) - 0.2 * Z.hip && top > a.1.min(b.1) - 0.8 * Z.hip);
            assert!((0.2..2.0).contains(&j.secs));
        }
    }

    #[test]
    fn the_way_goes_over_several_ledges_and_ends_where_none_is_in_reach() {
        // Steps like a stair, each too far from the floor but in reach of the one before.
        let mut w = World { screens: vec![Screen { id: 1, all: r(0.0, 0.0, 9000.0, 4000.0), scale: 1.0 }], ..World::default() };
        w.panes = (0..3).map(|k| Pane { id: k, r: r(500.0 + 400.0 * k as f32, 3000.0 - 1000.0 * k as f32, 800.0 + 400.0 * k as f32, 3900.0 - 1000.0 * k as f32), moves: true }).collect();
        let l = w.ledges(Z);
        let floor = l.iter().position(|l| l.on == On::Floor(1)).unwrap();
        let top = l.iter().position(|l| l.on == On::Pane(2)).unwrap();
        let j = way(&l, floor, top, 100.0, Z).unwrap();
        assert_eq!(j.iter().map(|j| j.on).collect::<Vec<_>>(), [On::Pane(0), On::Pane(1), On::Pane(2)]);
        assert!(way(&l, top, floor, 1500.0, Z).is_some());
        assert_eq!(way(&l, floor, floor, 100.0, Z).unwrap().len(), 0);
        w.panes.remove(1);
        let l = w.ledges(Z);
        let top = l.iter().position(|l| l.on == On::Pane(2)).unwrap();
        assert!(way(&l, l.len() - 1, top, 100.0, Z).is_none());
    }

    #[test]
    fn sides_show_where_nothing_covers_them_and_room_ends_with_the_screen() {
        let w = one();
        let s = w.sides(Z);
        let right_of_12: Vec<_> = s.iter().filter(|d| d.pane == 12 && !d.left).map(|d| (d.y0, d.y1)).collect();
        assert_eq!(right_of_12, [(400.0, 600.0), (1100.0, 1300.0)]);
        assert_eq!((w.room(11, true), w.room(11, false)), (1060.0, 900.0));
        // At the screen's edge nobody stands beside it.
        let mut w = one();
        w.panes[1].r = r(0.0, 400.0, 1200.0, 1300.0);
        assert!(w.sides(Z).iter().all(|d| d.pane != 12 || !d.left));
    }
}
