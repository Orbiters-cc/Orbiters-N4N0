//! What it feels like doing next. Calm: most of the time it sits somewhere, or stands with something of its own to do; now and then it
//! goes for a stroll or onto a window. Pure: the same seed and the same desktop give the same day.
use crate::world::*;

/// Small and good enough for moods.
#[derive(Clone, Debug)]
pub struct Dice(u64);
impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.roll()
    }
    /// One of them, as likely as its weight says.
    pub fn pick<T: Clone>(&mut self, of: &[(f32, T)]) -> Option<T> {
        let all: f32 = of.iter().map(|o| o.0.max(0.0)).sum();
        let mut at = self.roll() * all;
        of.iter().filter(|o| o.0 > 0.0).find(|o| {
            at -= o.0;
            at <= 0.0
        }).or(of.iter().rev().find(|o| o.0 > 0.0)).map(|o| o.1.clone())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// On the edge, legs hanging.
    Sit { secs: f32 },
    /// Asleep where it sits, until something wakes it.
    Sleep { secs: f32 },
    /// On its feet; with one of its animations' idles, or just so.
    Stand { hobby: Option<&'static str>, secs: f32 },
    /// Along the ledge it is on.
    Walk { x: f32 },
    /// Over these jumps to another ledge.
    Go { jumps: Vec<Jump> },
    /// Back against a window's side.
    Lean { side: Side, secs: f32 },
    /// A window some pixels on.
    Push { side: Side, by: f32 },
    /// One of the person's windows or icons elsewhere: where it is switched on, and thought of by [`crate::prank`] alone.
    Prank { jumps: Vec<Jump>, prank: crate::prank::Prank },
}

/// What it knows when it chooses.
pub struct Seen<'a> {
    pub world: &'a World,
    pub ledges: &'a [Ledge],
    pub sides: &'a [Side],
    /// The ledge it is on, and where.
    pub here: usize,
    pub x: f32,
    pub size: Size,
    pub sits: bool,
    /// The person lets it push windows.
    pub pushes: bool,
    /// It is to stay where it is.
    pub stays: bool,
    /// Seconds since the person last touched it or came near with the pointer.
    pub alone: f32,
    /// The window the person works in: not pushed.
    pub busy: Option<u64>,
}

/// What it does on its feet that needs nothing but a place to stand: idles of the app's own animations.
pub const HOBBIES: &[&str] = &["eyes-on-phone", "first-sip", "headphones-on", "stroll-in"];
/// Left alone for so long it falls asleep where it sits.
pub const SLEEPY: f32 = 420.0;

pub struct Brain {
    dice: Dice,
    /// The last few, so that a day has some variety.
    last: Vec<u8>,
    hobby: usize,
}

impl Brain {
    pub fn new(seed: u64) -> Self {
        Self { dice: Dice::new(seed), last: vec![], hobby: 0 }
    }
    pub fn dice(&mut self) -> &mut Dice {
        &mut self.dice
    }

    pub fn next(&mut self, s: &Seen) -> Plan {
        let Some(l) = s.ledges.get(s.here) else { return Plan::Stand { hobby: None, secs: 2.0 } };
        if s.alone > SLEEPY && s.sits {
            return self.did(9, Plan::Sleep { secs: self.dice.clone().between(300.0, 900.0) });
        }
        let toe = TOE * s.size.hip;
        let wide = l.w() / s.size.hip;
        // Just done is less likely, twice in a row hardly.
        let fresh = |k: u8| if self.last.last() == Some(&k) { 0.12 } else if self.last.contains(&k) { 0.5 } else { 1.0 };
        let mut may: Vec<(f32, u8)> = vec![(if s.sits { 0.0 } else { 34.0 * fresh(1) }, 1)];
        if l.stand {
            may.push((16.0 * fresh(2), 2));
        }
        if s.stays {
            may.push((4.0, 1));
        } else if l.stand {
            if wide > 2.0 {
                may.push((26.0 * fresh(3), 3));
            }
            may.push((13.0 * fresh(4), 4));
            may.push((9.0 * fresh(5), 5));
            if s.pushes {
                may.push((10.0 * fresh(6), 6));
            }
        } else {
            may.push((20.0, 4));
        }
        for _ in 0..6 {
            let Some(k) = self.dice.pick(&may) else { break };
            let plan = match k {
                1 => Some(Plan::Sit { secs: self.dice.between(35.0, 150.0) }),
                2 => {
                    self.hobby = (self.hobby + 1 + (self.dice.roll() * (HOBBIES.len() - 1) as f32) as usize) % HOBBIES.len();
                    Some(Plan::Stand { hobby: Some(HOBBIES[self.hobby]), secs: self.dice.between(25.0, 80.0) })
                }
                3 => self.stroll(l, s, toe),
                4 => self.elsewhere(s),
                5 => self.lean(l, s),
                _ => self.push(l, s),
            };
            match plan {
                Some(p) => return self.did(k, p),
                // Not possible here: something else.
                None => may.iter_mut().filter(|m| m.1 == k).for_each(|m| m.0 = 0.0),
            }
        }
        if s.sits { self.did(1, Plan::Sit { secs: 40.0 }) } else { Plan::Stand { hobby: None, secs: 6.0 } }
    }

    fn did(&mut self, k: u8, p: Plan) -> Plan {
        self.last.push(k);
        if self.last.len() > 4 {
            self.last.remove(0);
        }
        p
    }

    fn stroll(&mut self, l: &Ledge, s: &Seen, toe: f32) -> Option<Plan> {
        let h = s.size.hip;
        // Rather the way with more room, not the whole length of a wide screen every time.
        let (left, right) = (s.x - l.x0 - toe, l.x1 - toe - s.x);
        let go = self.dice.between(1.6, 9.0) * h;
        let to_right = self.dice.roll() * (left.max(0.0) + right.max(0.0)) < right;
        let x = l.near(if to_right { s.x + go } else { s.x - go }, toe * 1.5);
        ((x - s.x).abs() > 1.2 * h).then_some(Plan::Walk { x })
    }

    fn elsewhere(&mut self, s: &Seen) -> Option<Plan> {
        let mut ways: Vec<(f32, Vec<Jump>)> = vec![];
        for (k, l) in s.ledges.iter().enumerate().filter(|(k, _)| *k != s.here) {
            if let Some(j) = way(s.ledges, s.here, k, s.x, s.size).filter(|j| !j.is_empty() && j.len() <= 3) {
                // Near and wide ones first; the way down is always welcome.
                let far = (j[0].from.x - s.x).abs() / s.size.hip;
                let w = (l.w() / s.size.hip).min(8.0) / (1.0 + 0.12 * far) / j.len() as f32;
                ways.push((if matches!(l.on, On::Pane(_)) { w } else { w * 1.6 }, j));
            }
        }
        self.dice.pick(&ways).map(|jumps| Plan::Go { jumps })
    }

    fn lean(&mut self, l: &Ledge, s: &Seen) -> Option<Plan> {
        let at: Vec<(f32, Side)> = s.sides.iter().filter(|d| beside(l, d, s.size).is_some_and(|x| (x - s.x).abs() < 9.0 * s.size.hip)).map(|d| (1.0, *d)).collect();
        self.dice.pick(&at).map(|side| Plan::Lean { side, secs: self.dice.between(25.0, 70.0) })
    }

    fn push(&mut self, l: &Ledge, s: &Seen) -> Option<Plan> {
        let h = s.size.hip;
        let room = |d: &Side| s.world.room(d.pane, d.left);
        let can = |d: &Side| d.moves && Some(d.pane) != s.busy && l.on != On::Pane(d.pane) && beside(l, d, s.size).is_some_and(|x| (x - s.x).abs() < 10.0 * h) && room(d) > 0.4 * h;
        let at: Vec<(f32, Side)> = s.sides.iter().filter(|d| can(d)).map(|d| (1.0, *d)).collect();
        let side = self.dice.pick(&at)?;
        // Nor further than its own ground goes.
        let own = if side.left { l.x1 - side.x } else { side.x - l.x0 };
        let by = (self.dice.between(0.5, 1.8) * h).min(room(&side)).min(own);
        (by > 0.3 * h).then_some(Plan::Push { side, by })
    }
}

/// How far from a window's side it stands to lean on it or to push it, hip heights.
pub const ARM: f32 = 0.80;

/// Whether a side is there at the height of hands and shoulders for somebody whose feet are at `y`.
pub fn at_hand(y: f32, d: &Side, z: Size) -> bool {
    let hands = y - 1.25 * z.hip;
    d.y0 < hands - 0.35 * z.hip && d.y1 > hands + 0.25 * z.hip
}

/// Where on this ledge one stands beside a window's side with the hands on it; none when the side is not there at that height.
pub fn beside(l: &Ledge, d: &Side, z: Size) -> Option<f32> {
    let x = if d.left { d.x - ARM * z.hip } else { d.x + ARM * z.hip };
    (l.stand && x >= l.x0 + TOE * z.hip && x <= l.x1 - TOE * z.hip && at_hand(l.y, d, z)).then_some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z: Size = Size { hip: 110.0, stand: 226.0, sit: 137.0 };
    fn desk() -> World {
        World {
            screens: vec![Screen { id: 1, all: r(0.0, 0.0, 2560.0, 1440.0), scale: 1.0 }],
            bars: vec![Bar { id: 9, r: r(0.0, 1392.0, 2560.0, 1440.0) }],
            panes: vec![Pane { id: 11, r: r(900.0, 600.0, 1500.0, 1300.0), moves: true }, Pane { id: 12, r: r(1700.0, 400.0, 2300.0, 1350.0), moves: false }],
        }
    }

    /// A day of it: every plan, and how long each kind took (sit or sleep, stand, walk and jumps, lean, push).
    fn day(seed: u64, pushes: bool, stays: bool, alone: f32) -> (Vec<Plan>, [f32; 5]) {
        let w = desk();
        let (ledges, sides) = (w.ledges(Z), w.sides(Z));
        let mut b = Brain::new(seed);
        let (mut here, mut x, mut sits) = (ledges.len() - 1, 400.0, false);
        let (mut all, mut t) = (vec![], [0.0f32; 5]);
        for _ in 0..400 {
            let p = b.next(&Seen { world: &w, ledges: &ledges, sides: &sides, here, x, size: Z, sits, pushes, stays, alone, busy: None });
            let l = &ledges[here];
            sits = matches!(p, Plan::Sit { .. } | Plan::Sleep { .. });
            match &p {
                Plan::Sit { secs } | Plan::Sleep { secs } => t[0] += secs,
                Plan::Stand { secs, .. } => t[1] += secs,
                Plan::Walk { x: to } => {
                    assert!(l.holds(*to) && l.stand, "it walks where there is ground");
                    t[2] += (to - x).abs() / (1.1 * Z.hip);
                    x = *to;
                }
                Plan::Go { jumps } => {
                    assert!(!jumps.is_empty());
                    let mut from = l.on;
                    for j in jumps {
                        assert!(ledges.iter().any(|l| l.on == from && l.holds(j.from.x) && l.y == j.from.y));
                        from = j.on;
                        t[2] += j.secs + (j.from.x - x).abs() / (1.1 * Z.hip);
                        x = j.to.x;
                    }
                    here = ledges.iter().position(|l| l.on == from && l.holds(x)).unwrap();
                }
                Plan::Lean { secs, side } => {
                    x = beside(l, side, Z).unwrap();
                    t[3] += secs;
                }
                Plan::Push { side, by } => {
                    assert!(side.moves, "never a window that is not to be moved");
                    assert!(*by <= w.room(side.pane, side.left));
                    x = beside(l, side, Z).unwrap();
                    t[4] += by / 20.0;
                }
                Plan::Prank { .. } => panic!("that is not the brain's to think of"),
            }
            all.push(p);
        }
        (all, t)
    }

    #[test]
    fn most_of_its_day_is_calm() {
        for seed in 1..12 {
            let (_, t) = day(seed, true, false, 10.0);
            let all: f32 = t.iter().sum();
            assert!(t[2] + t[4] < 0.25 * all, "moving {} of {all}", t[2] + t[4]);
            assert!(t[2] > 0.02 * all, "but it does move");
            assert!(t[0] > 0.3 * all, "sitting {} of {all}", t[0]);
        }
    }

    #[test]
    fn it_never_pushes_before_it_may() {
        for seed in 1..40 {
            assert!(day(seed, false, false, 10.0).0.iter().all(|p| !matches!(p, Plan::Push { .. })));
        }
        assert!(day(3, true, false, 10.0).0.iter().any(|p| matches!(p, Plan::Push { .. })));
    }

    #[test]
    fn told_to_stay_it_stays() {
        for p in day(5, true, true, 10.0).0 {
            assert!(matches!(p, Plan::Sit { .. } | Plan::Stand { .. }), "{p:?}");
        }
    }

    #[test]
    fn left_alone_it_falls_asleep_where_it_sits() {
        let (all, _) = day(2, false, false, SLEEPY + 1.0);
        let first = all.iter().position(|p| matches!(p, Plan::Sleep { .. })).unwrap();
        assert!(matches!(all[first - 1], Plan::Sit { .. }));
    }

    #[test]
    fn the_window_the_person_works_in_is_left_alone() {
        let w = desk();
        let (ledges, sides) = (w.ledges(Z), w.sides(Z));
        let mut b = Brain::new(4);
        for _ in 0..500 {
            let p = b.next(&Seen { world: &w, ledges: &ledges, sides: &sides, here: ledges.len() - 1, x: 700.0, size: Z, sits: false, pushes: true, stays: false, alone: 0.0, busy: Some(11) });
            assert!(!matches!(p, Plan::Push { .. }));
        }
    }

    #[test]
    fn with_nowhere_to_go_it_still_has_something_to_do() {
        let w = World { screens: vec![Screen { id: 1, all: r(0.0, 0.0, 200.0, 300.0), scale: 1.0 }], ..World::default() };
        let l = w.ledges(Z);
        let mut b = Brain::new(8);
        for k in 0..100 {
            b.next(&Seen { world: &w, ledges: &l, sides: &[], here: k % 2, x: 100.0, size: Z, sits: k % 3 == 0, pushes: true, stays: false, alone: 0.0, busy: None });
        }
    }
}
