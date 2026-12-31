//! "Annoying": every few minutes it puts one of the person's windows or desktop icons a little further, where they see it do that. Here is
//! which one, where it has to stand for it and when; nothing of it happens before the person switched it on. Pure.
//!
//! It only ever does what it can do by itself: it walks and leaps there, and leaves alone what it does not get to.
use crate::brain::{ARM, Dice, at_hand, beside};
use crate::world::*;

/// What it can put elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Thing {
    Pane(u64),
    Icon(u64),
}

/// One of the desktop's icons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icon {
    pub id: u64,
    /// The middle of its picture, and half as large as that is, pixels.
    pub mid: P,
    pub half: f32,
}
/// The desktop's icons as they are now; none where they are not to be touched.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icons {
    pub all: Vec<Icon>,
    /// From one place to the next.
    pub cell: P,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prank {
    /// A window by its edge, walking backwards; it stands `far` hip heights from it, as it leans away from it.
    Pull { side: Side, by: f32, far: f32 },
    /// A window from its side.
    Nudge { side: Side, by: f32 },
    /// An icon out of its place, `rise` pixels up in a leap for it, to another one (its picture's middle). From `x` and to `put` on its
    /// ground, on the side of it that has the icon at its right (1) or left (-1).
    Carry { icon: Icon, x: f32, dir: f32, rise: f32, to: P, put: f32, puts: f32 },
    /// Two icons side by side, each to where the other was.
    Swap { a: Icon, b: Icon, x: f32 },
}

/// What the choice needs of its body, hip heights.
#[derive(Clone, Copy, Debug)]
pub struct Reach {
    pub shoulders: f32,
    pub arm: f32,
    /// How far ahead of it it holds what it carries.
    pub ahead: f32,
}
impl Reach {
    /// How far from a window's edge it stands to pull at it with its arms out and its weight back.
    pub fn pulls(&self) -> f32 {
        (0.92 * self.arm - 0.14).clamp(0.2, ARM)
    }
    /// How far beside something `up` hip heights over its ground it stands, and how high it leaps for that; none where it does not get
    /// to it.
    pub fn of(&self, up: f32) -> Option<(f32, f32)> {
        if up < 0.42 {
            return None;
        }
        // (An arm held straight up holds nothing: it leaps before that.)
        let most = 0.55 * self.arm;
        let over = up - self.shoulders;
        let rise = (over - most).max(0.0);
        let over = over.min(most);
        let far = ((0.92 * self.arm).powi(2) - over * over).max(0.0).sqrt();
        // (Down there it bends: that is no matter of the arm.)
        let far = if over < 0.0 { self.ahead } else { far.min(self.ahead) };
        (rise <= HIGHEST).then_some((far, rise))
    }
}
/// How far under its shoulders it holds what it carries.
pub const HOLDS: f32 = 0.26;
/// It leaps no higher for an icon, hip heights.
const HIGHEST: f32 = 6.5;
/// How far a window goes, pixels.
pub const FAR: [f32; 2] = [80.0, 250.0];
/// So many of each are out of their places at most.
pub const PANES: usize = 3;
pub const ICONS: usize = 6;

/// Icons lie on the desktop, and the desktop is behind all windows: whether one as large as this is seen all the way from `a` to `b`.
pub fn seen(w: &World, a: P, b: P, half: f32) -> bool {
    let q = r(a.x.min(b.x) - half, a.y.min(b.y) - half, a.x.max(b.x) + half, a.y.max(b.y) + half);
    !w.panes.iter().map(|b| &b.r).chain(w.bars.iter().map(|b| &b.r)).any(|b| b.over(&q))
}
/// The same for its whole way: from where it is to the height `y` it is carried at, along there, and to where it goes.
pub fn seen_along(w: &World, from: P, y: f32, to: P, half: f32) -> bool {
    seen(w, from, p(from.x, y), half) && seen(w, p(from.x, y), p(to.x, y), half) && seen(w, p(to.x, y), to, half)
}
/// And for two that go half round each other.
pub fn seen_round(w: &World, a: P, b: P, half: f32) -> bool {
    let mid = (a + b) * 0.5;
    seen(w, mid, mid, 0.5 * (a - b).long() + half)
}
/// So much more room than an icon needs there has to be when it chooses, hip heights: it sways as it walks.
const SPARE: f32 = 0.08;

/// What it knows when it chooses.
pub struct Sight<'a> {
    pub world: &'a World,
    pub ledges: &'a [Ledge],
    pub sides: &'a [Side],
    pub here: usize,
    pub x: f32,
    pub size: Size,
    pub busy: Option<u64>,
    pub icons: &'a Icons,
    /// What it has put elsewhere already.
    pub out: &'a [Thing],
    pub reach: Reach,
}

/// One of `of`, the likelier the higher its weight; and which kind it was.
type Ways = Vec<(f32, Vec<Jump>, Prank)>;

impl Sight<'_> {
    /// Whether one more may leave its place.
    fn may(&self, t: Thing) -> bool {
        let of = |t: &Thing| matches!(t, Thing::Pane(_));
        self.out.contains(&t) || self.out.iter().filter(|o| of(o) == of(&t)).count() < if of(&t) { PANES } else { ICONS }
    }
    /// The jumps to a place on ledge `k`, and how likely it goes there: rather to what is near.
    fn way(&self, k: usize, x: f32) -> Option<(f32, Vec<Jump>)> {
        let jumps = way(self.ledges, self.here, k, self.x, self.size).filter(|j| j.len() <= 3)?;
        let from = jumps.last().map_or(self.x, |j| j.to.x);
        let far = ((from - x).abs() + jumps.first().map_or(0.0, |j| (j.from.x - self.x).abs())) / self.size.hip;
        // (Past a minute's walk it would be somewhere else before it is there.)
        (far < 45.0).then(|| (1.0 / (1.0 + 0.15 * far + 0.5 * jumps.len() as f32), jumps))
    }
    /// All of a window is on its display, and stays so.
    fn whole(&self, pane: u64) -> bool {
        self.world.pane(pane).is_some_and(|q| self.world.screens.iter().any(|s| s.all.covers(&q.r)))
    }

    fn windows(&self, dice: &mut Dice) -> [Ways; 2] {
        let (mut pulls, mut nudges): (Ways, Ways) = (vec![], vec![]);
        let toe = TOE * self.size.hip;
        for d in self.sides.iter().filter(|d| d.moves && Some(d.pane) != self.busy && self.whole(d.pane) && self.may(Thing::Pane(d.pane))) {
            for (k, l) in self.ledges.iter().enumerate().filter(|(_, l)| l.on != On::Pane(d.pane)) {
                let Some(x) = beside(l, d, self.size) else { continue };
                let far = self.reach.pulls();
                let near = if d.left { d.x - far * self.size.hip } else { d.x + far * self.size.hip };
                // Towards it as far as there is ground behind it; away from it as far as there is ground under it.
                let behind = if d.left { near - l.x0 } else { l.x1 - near } - toe;
                let before = if d.left { l.x1 - toe - x } else { x - l.x0 - toe };
                let side = *d;
                for (to, x, room, pulls_it) in [(!d.left, near, behind, true), (d.left, x, before, false)] {
                    if x < l.x0 + toe || x > l.x1 - toe {
                        continue;
                    }
                    let Some((w, jumps)) = self.way(k, x) else { continue };
                    let by = dice.between(FAR[0], FAR[1]).min(self.world.room(d.pane, to)).min(room);
                    if by >= FAR[0] {
                        if pulls_it { pulls.push((w, jumps, Prank::Pull { side, by, far })) } else { nudges.push((w, jumps, Prank::Nudge { side, by })) }
                    }
                }
            }
        }
        [pulls, nudges]
    }

    /// Nothing is before this place of the desktop, an icon as large as this one.
    fn clear(&self, at: P, half: f32) -> bool {
        self.free(at, at, half)
    }
    /// Nor before any of it on its way from `a` to `b`.
    fn free(&self, a: P, b: P, half: f32) -> bool {
        let q = r(a.x.min(b.x) - half, a.y.min(b.y) - half, a.x.max(b.x) + half, a.y.max(b.y) + half);
        self.world.screens.iter().any(|s| s.all.covers(&q)) && seen(self.world, a, b, half)
    }
    /// Nor before its name, under it.
    fn named(&self, at: P, half: f32) -> bool {
        let c = self.icons.cell;
        self.clear(at, half) && [-1.0, 1.0].iter().all(|k| seen(self.world, at + p(k * (0.42 * c.x - half).max(0.0), 0.0), at + p(0.0, (0.62 * c.y - half).max(0.0)), half))
    }
    fn carries(&self, dice: &mut Dice) -> Ways {
        let (h, cell, mut ways): (f32, P, Ways) = (self.size.hip, self.icons.cell, vec![]);
        if cell.x < 8.0 || cell.y < 8.0 {
            return ways;
        }
        for i in self.icons.all.iter().filter(|i| self.may(Thing::Icon(i.id)) && self.clear(i.mid, i.half)) {
            for (k, l) in self.ledges.iter().enumerate().filter(|(_, l)| l.stand) {
                let Some((far, rise)) = self.reach.of((l.y - i.mid.y) / h) else { continue };
                let toe = TOE * h;
                let on = |x: f32| x >= l.x0 + toe && x <= l.x1 - toe;
                for dir in [1.0, -1.0] {
                    let x = i.mid.x - dir * far * h;
                    if !on(x) {
                        continue;
                    }
                    // Before its chest, it goes along at this height.
                    let held = |x: f32, dir: f32| p(x + dir * self.reach.ahead * h, l.y - (self.reach.shoulders - HOLDS) * h);
                    let room = i.half + SPARE * h;
                    if !seen(self.world, i.mid, held(x, dir), room) {
                        continue;
                    }
                    let Some((w, jumps)) = self.way(k, x) else { continue };
                    // Another place of the same grid, some steps on, where it can put it down without a leap.
                    let mut to = vec![];
                    for n in -7..=7_i32 {
                        for m in -9..=9_i32 {
                            let at = i.mid + p(n as f32 * cell.x, m as f32 * cell.y);
                            let up = (l.y - at.y) / h;
                            let free = |o: &Icon| o.id == i.id || (o.mid.x - at.x).abs() > 0.6 * cell.x || (o.mid.y - at.y).abs() > 0.6 * cell.y;
                            let near = (at - i.mid).long() / h;
                            if n.abs() < 2 || !(1.2..9.0).contains(&near) || !self.icons.all.iter().all(free) || !self.named(at, i.half) {
                                continue;
                            }
                            let puts = (n as f32).signum();
                            if let Some((far, rise)) = self.reach.of(up) && rise <= 0.0
                                && on(at.x - puts * far * h)
                                && seen(self.world, held(x, dir), held(at.x - puts * far * h, puts), room)
                                && seen(self.world, held(at.x - puts * far * h, puts), at, room)
                            {
                                to.push((1.0, (at, at.x - puts * far * h, puts)));
                            }
                        }
                    }
                    if let Some((to, put, puts)) = dice.pick(&to) {
                        ways.push((w, jumps, Prank::Carry { icon: *i, x, dir, rise: rise * h, to, put, puts }));
                    }
                }
            }
        }
        ways
    }
    fn swaps(&self) -> Ways {
        let (h, mut ways): (f32, Ways) = (self.size.hip, vec![]);
        let of: Vec<&Icon> = self.icons.all.iter().filter(|i| self.may(Thing::Icon(i.id)) && self.clear(i.mid, i.half)).collect();
        // (Neither may be the one that is one too many.)
        let more = |i: &Icon| usize::from(!self.out.contains(&Thing::Icon(i.id)));
        let out = self.out.iter().filter(|t| matches!(t, Thing::Icon(_))).count();
        for (n, a) in of.iter().enumerate() {
            for b in &of[n + 1..] {
                let (d, mid) = (b.mid - a.mid, (a.mid + b.mid) * 0.5);
                // (Nothing between them: they are next to each other, or as good as that.)
                if d.long() < 0.35 * h || d.long() > (1.7 * self.reach.arm * h).min(1.7 * self.icons.cell.long()) || out + more(a) + more(b) > ICONS || !seen_round(self.world, a.mid, b.mid, a.half.max(b.half) + 2.0) {
                    continue;
                }
                for (k, l) in self.ledges.iter().enumerate().filter(|(_, l)| l.stand) {
                    let up = |i: P| (l.y - i.y) / h - self.reach.shoulders;
                    let ok = |i: P| (-0.75..0.9 * self.reach.arm).contains(&up(i)) && up(i).hypot((i.x - mid.x) / h) < 0.97 * self.reach.arm;
                    if ok(a.mid) && ok(b.mid) && mid.x > l.x0 + TOE * h && mid.x < l.x1 - TOE * h && let Some((w, jumps)) = self.way(k, mid.x) {
                        ways.push((w, jumps, Prank::Swap { a: **a, b: **b, x: mid.x }));
                    }
                }
            }
        }
        ways
    }

    /// What it does next and how it gets there; `last` is the kind it did last. None: there is nothing it could do from here.
    pub fn choose(&self, dice: &mut Dice, last: Option<usize>) -> Option<(usize, Vec<Jump>, Prank)> {
        let [pulls, nudges] = self.windows(dice);
        let ways = [pulls, nudges, self.carries(dice), self.swaps()];
        let kinds: Vec<(f32, usize)> = [1.0, 0.6, 1.1, 0.8].into_iter().enumerate().filter(|(k, _)| !ways[*k].is_empty()).map(|(k, w)| (if last == Some(k) { 0.15 * w } else { w }, k)).collect();
        let k = dice.pick(&kinds)?;
        let of: Vec<(f32, usize)> = ways[k].iter().enumerate().map(|(n, w)| (w.0, n)).collect();
        let (_, jumps, prank) = ways[k][dice.pick(&of)?].clone();
        Some((k, jumps, prank))
    }
}

impl Prank {
    /// What it puts elsewhere, and between which places.
    pub fn things(&self) -> Vec<Thing> {
        match *self {
            Prank::Pull { side, .. } | Prank::Nudge { side, .. } => vec![Thing::Pane(side.pane)],
            Prank::Carry { icon, .. } => vec![Thing::Icon(icon.id)],
            Prank::Swap { a, b, .. } => vec![Thing::Icon(a.id), Thing::Icon(b.id)],
        }
    }
    /// Where on its ground it begins, and the way it faces there, degrees.
    pub fn stands(&self, z: Size) -> (f32, f32) {
        match *self {
            Prank::Pull { side, .. } | Prank::Nudge { side, .. } => {
                let (dir, far) = (if side.left { 1.0 } else { -1.0 }, if let Prank::Pull { far, .. } = self { *far } else { ARM });
                (side.x - dir * far * z.hip, -84.0 * dir)
            }
            Prank::Carry { x, dir, .. } => (x, -84.0 * dir),
            Prank::Swap { x, .. } => (x, crate::moves::FRONT),
        }
    }
    /// It is still as it was when this was chosen: the window's side is there at its hands.
    pub fn is_there(&self, l: &Ledge, sides: &[Side], x: f32, z: Size) -> bool {
        match self {
            Prank::Pull { side, .. } | Prank::Nudge { side, .. } => sides.iter().any(|d| d.pane == side.pane && d.left == side.left && d.moves && at_hand(l.y, d, z) && (d.x - side.x).abs() < 3.0) && (self.stands(z).0 - x).abs() < 0.35 * z.hip,
            Prank::Carry { .. } | Prank::Swap { .. } => (self.stands(z).0 - x).abs() < 0.35 * z.hip,
        }
    }
}

/// Seconds: until the first one once it was switched on, until the first where it came out with it on, from one to the next, and until
/// it looks again where there was nothing for it to do.
pub const FIRST: [f32; 2] = [6.0, 18.0];
pub const COMES: [f32; 2] = [45.0, 140.0];
pub const NEXT: [f32; 2] = [120.0, 360.0];
pub const AGAIN: [f32; 2] = [12.0, 25.0];

#[cfg(test)]
mod tests {
    use super::*;

    const Z: Size = Size { hip: 92.0, stand: 190.0, sit: 115.0 };
    const REACH: Reach = Reach { shoulders: 1.5, arm: 0.85, ahead: 0.7 };
    fn desk() -> World {
        World {
            screens: vec![Screen { id: 1, all: r(0.0, 0.0, 2560.0, 1440.0), scale: 1.0 }],
            bars: vec![Bar { id: 9, r: r(0.0, 1392.0, 2560.0, 1440.0) }],
            panes: vec![Pane { id: 11, r: r(900.0, 600.0, 1500.0, 1320.0), moves: true }, Pane { id: 12, r: r(1700.0, 400.0, 2300.0, 1350.0), moves: true }],
        }
    }
    /// Two columns of them at the left, as Windows puts them.
    fn icons() -> Icons {
        let cell = p(76.0, 104.0);
        Icons { all: (0..19).map(|k| Icon { id: 100 + k, mid: p(40.0 + (k / 13) as f32 * cell.x, 40.0 + (k % 13) as f32 * cell.y), half: 24.0 }).collect(), cell }
    }
    fn sight<'a>(w: &'a World, ledges: &'a [Ledge], sides: &'a [Side], icons: &'a Icons, out: &'a [Thing]) -> Sight<'a> {
        Sight { world: w, ledges, sides, here: ledges.len() - 1, x: 700.0, size: Z, busy: None, icons, out, reach: REACH }
    }

    /// Whatever it chooses, on many desktops: it can stand there and reach it, the window stays whole on its display, and an icon goes to
    /// a free place of the same grid that can be seen.
    #[test]
    fn what_it_does_stays_on_the_display() {
        let (w, icons) = (desk(), icons());
        let (ledges, sides) = (w.ledges(Z), w.sides(Z));
        let mut kinds = [0; 4];
        for seed in 1..400 {
            let s = sight(&w, &ledges, &sides, &icons, &[]);
            let (k, jumps, prank) = s.choose(&mut Dice::new(seed), None).expect("there is always something here");
            kinds[k] += 1;
            assert!(jumps.len() <= 3);
            let on = jumps.last().map_or(ledges[s.here], |j| *ledges.iter().find(|l| l.on == j.on && l.holds(j.to.x)).unwrap());
            assert!(on.holds(prank.stands(Z).0) && on.stand);
            match prank {
                Prank::Pull { side, by, .. } | Prank::Nudge { side, by } => {
                    assert!((FAR[0]..=FAR[1]).contains(&by));
                    let q = w.pane(side.pane).unwrap();
                    let right = side.left == matches!(prank, Prank::Nudge { .. });
                    assert!(w.screens[0].all.covers(&q.r.moved(if right { by } else { -by }, 0.0)));
                    assert!(on.holds(prank.stands(Z).0 + if right { by } else { -by }));
                }
                Prank::Carry { icon, to, put, rise, .. } => {
                    assert!(rise <= HIGHEST * Z.hip && on.holds(put));
                    assert!(icons.all.iter().all(|i| i.id == icon.id || (i.mid - to).long() > 50.0), "the place is free");
                    let n = p((to.x - icon.mid.x) / icons.cell.x, (to.y - icon.mid.y) / icons.cell.y);
                    assert!((n.x - n.x.round()).abs() < 0.01 && (n.y - n.y.round()).abs() < 0.01, "of the same grid");
                    // All of it is seen, there and on its way.
                    let on = on.y - (REACH.shoulders - HOLDS) * Z.hip;
                    assert!(seen_along(&w, icon.mid, on, to, icon.half) && seen(&w, to, to + p(0.0, 0.4 * icons.cell.y), icon.half), "{icon:?} to {to:?}");
                }
                Prank::Swap { a, b, .. } => assert!(a.id != b.id && (a.mid - b.mid).long() < 1.8 * icons.cell.long()),
            }
        }
        assert!(kinds.iter().all(|k| *k > 20), "{kinds:?}");
    }
    #[test]
    fn it_leaves_alone_what_it_is_to_leave_alone() {
        let icons = icons();
        let chosen = |change: &dyn Fn(&mut World), busy: Option<u64>, icons: &Icons, out: &[Thing]| {
            let mut w = desk();
            change(&mut w);
            let (ledges, sides) = (w.ledges(Z), w.sides(Z));
            let s = Sight { busy, ..sight(&w, &ledges, &sides, icons, out) };
            (1..200).filter_map(|seed| s.choose(&mut Dice::new(seed), None)).flat_map(|c| c.2.things()).collect::<std::collections::HashSet<_>>()
        };
        let none = Icons::default();
        assert_eq!(chosen(&|_| {}, None, &none, &[]).len(), 2);
        // The one the person works in; one that may not be moved; one that hangs over the end of its display.
        assert!(!chosen(&|_| {}, Some(11), &none, &[]).contains(&Thing::Pane(11)));
        assert!(!chosen(&|w| w.panes[1].moves = false, None, &none, &[]).contains(&Thing::Pane(12)));
        assert!(!chosen(&|w| w.panes[1].r = r(2100.0, 400.0, 2700.0, 1350.0), None, &none, &[]).contains(&Thing::Pane(12)));
        // As many as may be are out: only those again.
        let out: Vec<Thing> = [11, 77, 78].map(Thing::Pane).into_iter().chain((100..106).map(Thing::Icon)).collect();
        let again = chosen(&|_| {}, None, &icons, &out);
        assert!(!again.is_empty() && again.iter().all(|t| out.contains(t)), "{again:?}");
        // Icons under a window are not to be seen, and not carried.
        let under = chosen(&|w| w.panes.push(Pane { id: 13, r: r(0.0, 0.0, 200.0, 1390.0), moves: false }), None, &icons, &[]);
        assert!(under.iter().all(|t| matches!(t, Thing::Pane(_))), "{under:?}");
        // Nowhere it gets to: nothing.
        assert!(chosen(&|w| w.panes.clear(), None, &none, &[]).is_empty());
    }
    /// Two are swapped where both hands get to them from between them, and are not even tried where they do not: icons as far from each
    /// other as Windows puts them, for each of its sizes and for short arms and long ones.
    #[test]
    fn it_swaps_what_it_reaches_with_both_hands() {
        let cell = p(93.0, 98.0);
        let w = World { panes: vec![], ..desk() };
        let mut can = vec![];
        for arm in [0.62, 0.85, 1.05] {
            for hip in crate::SIZES {
                let z = Size { hip, ..Z };
                let (ledges, sides) = (w.ledges(z), w.sides(z));
                // (A block of them, from its feet to over its head.)
                let all: Vec<Icon> = (0..40).map(|k| Icon { id: 100 + k, mid: p(900.0 + (k % 4) as f32 * cell.x, 1340.0 - (k / 4) as f32 * cell.y), half: 24.0 }).collect();
                let icons = Icons { all, cell };
                let s = Sight { size: z, reach: Reach { arm, ..REACH }, ..sight(&w, &ledges, &sides, &icons, &[]) };
                let ways = s.swaps();
                for (_, _, prank) in &ways {
                    let Prank::Swap { a, b, x } = prank else { panic!("{prank:?}") };
                    for i in [a, b] {
                        let off = p(i.mid.x - x, 1392.0 - REACH.shoulders * hip - i.mid.y);
                        assert!(off.long() < arm * hip, "{prank:?} at {hip} with arms of {arm}");
                    }
                }
                can.push(!ways.is_empty());
            }
        }
        assert_eq!(can, [false, true, true, true, false, true, true, true, true, true, true, true]);
    }
    /// Where it stands for an icon at any height, its arm reaches it.
    #[test]
    fn it_reaches_what_it_goes_for() {
        for k in 0..90 {
            let up = 0.1 * k as f32;
            let Some((far, rise)) = REACH.of(up) else {
                assert!(!(0.42..=REACH.shoulders + 0.55 * REACH.arm + HIGHEST - 0.1).contains(&up), "{up}");
                continue;
            };
            let over = up - rise - REACH.shoulders;
            assert!(far > 0.2 && far <= REACH.ahead && (over < 0.0 || far.hypot(over) <= 0.93 * REACH.arm), "{up}: {far} {rise}");
        }
    }
}
