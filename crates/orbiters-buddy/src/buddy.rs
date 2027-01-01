//! The avatar on the desktop: what it is doing, on what, and how one thing follows another. It is given the desktop as it is now, the
//! pointer and time; it answers with a frame, the place under it, and windows it would like moved.
use crate::brain::{ARM, Brain, Plan, Seen, at_hand, beside};
use crate::moves::{self, Held, Leap, Mood};
use crate::prank::{self, Icon, Icons, Prank, Reach, Sight, Thing};
use crate::tricks;
use crate::world::*;
use orbiters_character::acts::kit::{Ease, Frame, Root, smooth, toward_pointer, vec3};
use orbiters_character::ctx::Ctx;
use orbiters_character::gait::Walker;
use orbiters_character::glam::Vec3;
use orbiters_character::player::Player;
use orbiters_character::touch::Spot;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
pub enum Doing {
    Stand { hobby: Option<&'static str>, secs: f32 },
    /// To a place of its ground, and how it stands there.
    Walk { x: f32, face: f32, speed: f32 },
    Jump { j: Jump, l: Leap, to: P },
    Fall { v: P, tilt: f32, spin: f32 },
    Land { hard: f32 },
    SitDown,
    Sit { secs: f32 },
    Sleep { secs: f32 },
    GetUp,
    Lean { pane: u64, left: bool, secs: f32 },
    /// `start` is where the window's left side was, `edge` where it stands from the window's side on.
    Push { pane: u64, dir: f32, by: f32, start: f32, edge: f32, off: f32, prank: bool },
    /// The same towards itself, walking backwards; `dir` is where the window goes.
    Pull { pane: u64, dir: f32, by: f32, start: f32, edge: f32, off: f32 },
    /// It takes an icon that is to its right (1) or left, in a leap of `rise` hip heights where that is needed.
    Takes { icon: Icon, dir: f32, rise: f32, ground: f32 },
    /// With it to a place of its ground.
    Carries { icon: Icon, x: f32, face: f32, speed: f32 },
    /// Down with it, there.
    Puts { icon: Icon, dir: f32, to: P },
    /// One in each hand, each to where the other was. `a` is in its left, at the picture's right, or the upper one.
    Swaps { a: Icon, b: Icon },
    Held { by: Held, tilt: f32, swing: f32, off: P },
    /// It has seen the pointer over it, and is about to jump at it.
    Eye,
    /// On its way up: from where, how long, how fast it leaves the ground, and whether it will miss.
    Pounce { from: P, air: f32, v: P, aim: P, misses: bool },
    /// Hanging from it by its own hands, for `secs`. `worn`: how much of its hold has been shaken off, 1 is all of it.
    Hang { by: Held, tilt: f32, swing: f32, off: P, worn: f32, secs: f32 },
    Mood(Mood),
    /// Into the window it came from: `to` on the desktop.
    Home { from: P, to: P },
    /// Out of the app's window in one leap: from its size there to its own. What it comes down on, and where that is from its corner.
    Comes { from: Place, to: P, on: On, rel: P, l: Leap },
    /// The same back into it, and then it stands there until the window has it.
    Returns { from: P, to: Place, l: Leap },
}
impl Doing {
    fn on_ground(&self, t: f32) -> bool {
        match self {
            Doing::Fall { .. } | Doing::Held { .. } | Doing::Hang { .. } | Doing::Home { .. } | Doing::Returns { .. } => false,
            Doing::Comes { l, .. } => t > came(l.air),
            Doing::Pounce { .. } => t < moves::OFF,
            Doing::Takes { rise, .. } => *rise <= 0.0 || t < moves::OFF || t > moves::OFF + 2.0 * aloft(*rise),
            Doing::Jump { l, .. } => t < moves::PREP || t > moves::PREP + l.air,
            _ => true,
        }
    }
    fn sits(&self) -> bool {
        matches!(self, Doing::SitDown | Doing::Sit { .. } | Doing::Sleep { .. } | Doing::GetUp)
    }
    pub fn name(&self) -> &'static str {
        match self {
            Doing::Stand { hobby, .. } => hobby.unwrap_or("stands"),
            Doing::Walk { .. } => "walks",
            Doing::Eye => "eyes it",
            Doing::Pounce { .. } => "pounces",
            Doing::Hang { .. } => "hangs",
            Doing::Mood(m) => match m {
                Mood::Proud => "proud",
                Mood::Huffy => "huffy",
                Mood::Missed => "missed",
                Mood::Caught => "caught",
                Mood::Startled => "startled",
            },
            Doing::Jump { .. } => "jumps",
            Doing::Fall { .. } => "falls",
            Doing::Land { .. } => "lands",
            Doing::SitDown => "sits down",
            Doing::Sit { .. } => "sits",
            Doing::Sleep { .. } => "sleeps",
            Doing::GetUp => "gets up",
            Doing::Lean { .. } => "leans",
            Doing::Push { .. } => "pushes",
            Doing::Pull { .. } => "pulls",
            Doing::Takes { .. } => "takes it",
            Doing::Carries { .. } => "carries it",
            Doing::Puts { .. } => "puts it down",
            Doing::Swaps { .. } => "swaps them",
            Doing::Held { .. } => "is held",
            Doing::Home { .. } => "goes home",
            Doing::Comes { .. } => "comes out",
            Doing::Returns { .. } => "returns",
        }
    }
    /// What of the person's it has in its hands, `t` seconds into it.
    fn holds(&self, t: f32) -> [Option<Thing>; 2] {
        let icon = |i: &Icon, has: bool| has.then_some(Thing::Icon(i.id));
        match self {
            Doing::Push { pane, prank: true, .. } | Doing::Pull { pane, .. } => [Some(Thing::Pane(*pane)), None],
            Doing::Takes { icon: i, rise, .. } => [icon(i, t >= taken_at(*rise)), None],
            Doing::Carries { icon: i, .. } => [icon(i, true), None],
            Doing::Puts { icon: i, .. } => [icon(i, t < PUT), None],
            Doing::Swaps { a, b } => [a, b].map(|i| icon(i, (SWAP_AT..SWAPPED).contains(&t))),
            _ => [None; 2],
        }
    }
    /// It is at something of the person's: about to take it, has it, or lets go of it.
    fn pranks(&self) -> bool {
        matches!(self, Doing::Push { prank: true, .. } | Doing::Pull { .. } | Doing::Takes { .. } | Doing::Carries { .. } | Doing::Puts { .. } | Doing::Swaps { .. })
    }
}

/// What is still to come of a plan. Places are kept from the ground they are on.
#[derive(Clone, Copy, Debug)]
enum Next {
    Walk { x: f32, face: f32 },
    Jump { on: On, x: f32 },
    Do(Doing),
    Push { side: Side, by: f32 },
    /// It is where that begins.
    Prank(Prank),
    /// With what it has in its hands to there, and down with it.
    Carry { icon: Icon, put: f32, dir: f32 },
    Put { icon: Icon, dir: f32, to: P },
    /// That is done: how it looks now.
    Done,
}

/// The button is down on it.
struct Pressed {
    at: P,
    /// The place on its body, metres.
    hit: Vec3,
    low: bool,
    hand: Held,
}

#[derive(Clone, Copy, Debug)]
struct Was {
    doing: Doing,
    t: f32,
    blend: f32,
    len: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub pane: u64,
    /// Where its left side goes.
    pub x: i32,
}

pub struct Buddy {
    pub size: Size,
    world: World,
    ledges: Vec<Ledge>,
    sides: Vec<Side>,
    on: Option<On>,
    /// From the ground's own corner; on the desktop where there is none.
    rel: P,
    pub doing: Doing,
    t: f32,
    was: Option<Was>,
    walker: Option<Walker>,
    /// The walk's frame of this moment, and since when it stands at its goal.
    walks: Option<Frame>,
    there: f32,
    todo: VecDeque<Next>,
    /// What it does now, if it only passes the time, ends here.
    hurry: bool,
    brain: Brain,
    pub pushes: bool,
    pub stays: bool,
    pub busy: Option<u64>,
    /// How the ground moves, pixels a second, and what that does to its balance.
    ground: P,
    last_ground: Option<(On, P)>,
    sway: (f32, f32),
    clock: f32,
    /// Since it has no ground any more though it should.
    lost: f32,
    pointer: Option<P>,
    /// Pointer: how fast, and for how long still.
    flick: P,
    still: f32,
    /// It may jump at the pointer; nobody presses or types anything now; how large the arrow is; and the seconds until it may again.
    pub jumps: bool,
    pub calm: bool,
    pub arrow: P,
    rests_for: f32,
    /// For how long the pointer has been over it, slow.
    over: f32,
    /// What it thinks of how that went, once it is down.
    after: Option<Mood>,
    /// By which hands, and whether it misses: told by a rehearsal.
    told: Option<(Option<Held>, bool)>,
    pressed: Option<Pressed>,
    /// Something of a touch is still to be seen.
    feels: bool,
    alone: f32,
    attention: f32,
    base: P,
    pub shown: f32,
    pub gone: bool,
    /// How many times its own size it is, on its way out of the app's window or back into it.
    big: f32,
    pub moved: Vec<Moved>,
    /// It may put windows and icons elsewhere ([`crate::prank`]).
    pub teases: bool,
    /// Seconds until it feels like that; and that it wants to know what there is, now ([`Buddy::finds`]).
    due: f32,
    pub looks: bool,
    kind: Option<usize>,
    /// For whoever looks at one of them: this kind and no other.
    pub only: Option<usize>,
    /// It has begun with one: the next one is some minutes away.
    did: bool,
    /// What it is at, for as long as it is.
    at: Vec<Thing>,
    /// Told by whoever moves them: what is out of its place already; that everything is written down; that the person has a button down.
    pub out: Vec<Thing>,
    pub kept: bool,
    pub down: bool,
    /// For whoever moves them: what it is about to move (an icon with its place), where icons are now, what it has let go of where it is
    /// to stay, what is to go back, and what the person took.
    pub begins: Vec<(Thing, Option<P>)>,
    pub put: Vec<(u64, P)>,
    /// The icons in its hands, and where they are.
    held: Vec<(u64, P)>,
    pub done: Vec<Thing>,
    pub drops: Vec<Thing>,
    pub theirs: Vec<Thing>,
}

impl Buddy {
    /// Coming out at `at` (its feet), thrown so many pixels a second.
    pub fn new(seed: u64, size: Size, at: P, v: P) -> Self {
        Self {
            size,
            world: World::default(),
            ledges: vec![],
            sides: vec![],
            on: None,
            rel: at,
            doing: Doing::Fall { v, tilt: 0.0, spin: 0.0 },
            t: 0.0,
            was: None,
            walker: None,
            walks: None,
            there: 0.0,
            todo: VecDeque::new(),
            hurry: false,
            brain: Brain::new(seed),
            pushes: false,
            stays: false,
            busy: None,
            ground: P::default(),
            last_ground: None,
            sway: (0.0, 0.0),
            clock: 0.0,
            lost: 0.0,
            pointer: None,
            flick: P::default(),
            still: 9.0,
            jumps: false,
            calm: true,
            arrow: p(12.0, 19.0),
            rests_for: 40.0,
            over: 0.0,
            after: None,
            told: None,
            pressed: None,
            feels: false,
            alone: 0.0,
            attention: 0.0,
            base: at,
            shown: 0.0,
            gone: false,
            big: 1.0,
            moved: vec![],
            teases: false,
            due: 0.0,
            looks: false,
            kind: None,
            only: None,
            did: false,
            at: vec![],
            out: vec![],
            kept: true,
            down: false,
            begins: vec![],
            put: vec![],
            held: vec![],
            done: vec![],
            drops: vec![],
            theirs: vec![],
        }
    }
    /// Out of its place in the app's window, where it stands `seen` as somebody has already drawn it there, or comes up now.
    pub fn from_home(seed: u64, size: Size, world: World, home: Place, seen: bool) -> Self {
        let mut b = Self::new(seed, size, home.at, P::default());
        b.sees(world);
        b.shown = f32::from(seen);
        b.big = home.hip / size.hip;
        let h = size.hip;
        let Some((l, to)) = b.lands(home.at) else {
            // Nothing to stand on far and wide: it drops from there.
            b.doing = Doing::Fall { v: p(2.2, -10.0) * h, tilt: 0.0, spin: 0.0 };
            return b;
        };
        let far = (to - home.at).long() / h;
        let leap = moves::far_leap((0.62 + 0.035 * far).clamp(0.75, 1.1), if to.x < home.at.x { -1.0 } else { 1.0 });
        b.doing = Doing::Comes { from: home, to, on: l.on, rel: to - b.corner(l.on).unwrap_or_default(), l: leap };
        b
    }
    /// What it did in the window before it was let go, `waited` seconds of it, nobody sees here: its tail swings as it does there.
    pub fn remembers(player: &mut Player, waited: f32) {
        const DT: f32 = 1.0 / 60.0;
        let from = waited - waited.min(1.5);
        // (Until its first picture here: by then the window has shown it down for a moment.)
        let down = moves::DOWN_AT + STAYS_DOWN - FADES;
        for k in 1..=((waited - from + down) / DT) as usize {
            let t = from + k as f32 * DT;
            player.advance_with(DT, |ctx| if t < waited { moves::eager(ctx, t) } else { moves::lets_go(ctx, waited, t - waited) });
        }
    }
    /// Where a leap out of the window at `from` ends: a few steps to the right (that is where it looks as the window lets it go; to the
    /// left where there is nothing), as near to its height as there is something.
    fn lands(&self, from: P) -> Option<(Ledge, P)> {
        let h = self.size.hip;
        let screen = self.world.screen(from)?.all;
        let far = |to: P| ((to.x - from.x).abs() / h - 4.5).abs() + 0.45 * (to.y - from.y).abs() / h - if to.x > from.x + h { 5.0 } else { 0.0 };
        let on = self.ledges.iter().filter(|l| l.stand && screen.has(p(l.x0.max(screen.x0) + 1.0, l.y - 2.0)));
        on.flat_map(|l| [4.5, -4.5].map(|x| (*l, p(l.near(from.x + x * h, TOE * h * 1.4), l.y)))).min_by(|a, b| far(a.1).total_cmp(&far(b.1)))
    }
    /// How large it is now: its own size, or on its way from and to the window's.
    pub fn drawn(&self) -> Size {
        let (z, k) = (self.size, self.big);
        Size { hip: z.hip * k, stand: z.stand * k, sit: z.sit * k }
    }
    /// The most of that on its way.
    pub fn largest(&self) -> Size {
        let k = match self.doing {
            Doing::Comes { from: home, .. } | Doing::Returns { to: home, .. } => (home.hip / self.size.hip).max(1.0),
            _ => 1.0,
        };
        Size { hip: self.size.hip * k, stand: self.size.stand * k, sit: self.size.sit * k }
    }
    /// On its way out of the window or back, larger than its own size.
    pub fn is_big(&self) -> bool {
        matches!(self.doing, Doing::Comes { .. } | Doing::Returns { .. })
    }
    /// It stands in its place in the window, which may draw it from here on.
    pub fn is_home(&self) -> bool {
        matches!(self.doing, Doing::Returns { l, .. } if self.t >= l.secs() + CALMS)
    }
    /// The place under it, on the desktop.
    pub fn base(&self) -> P {
        self.base
    }
    pub fn on(&self) -> Option<On> {
        self.on
    }
    pub fn world(&self) -> &World {
        &self.world
    }
    /// The desktop as it is now.
    pub fn sees(&mut self, w: World) {
        if w != self.world {
            self.world = w;
            self.look_round();
        }
    }
    fn look_round(&mut self) {
        self.ledges = self.world.ledges(self.size);
        self.sides = self.world.sides(self.size);
    }
    pub fn resize(&mut self, size: Size) {
        self.size = size;
        self.look_round();
        self.todo.clear();
        match self.doing {
            Doing::Held { .. } | Doing::Fall { .. } | Doing::Home { .. } | Doing::Comes { .. } | Doing::Returns { .. } | Doing::Stand { .. } | Doing::Sit { .. } | Doing::Sleep { .. } => {}
            _ => self.begin(Doing::Stand { hobby: None, secs: 1.0 }, 0.25),
        }
    }
    /// How long nobody has been near: 0 somebody is, 1 not for long.
    pub fn quiet(&self) -> f32 {
        orbiters_character::anim::smooth((self.alone - 15.0) / 8.0)
    }
    /// Frames a second it needs now; none for as many as the screen shows.
    pub fn rate(&self) -> Option<f32> {
        let blending = self.was.is_some() || self.feels || self.sway.0.abs() > 0.01 || self.shown < 1.0 || self.pressed.is_some();
        match self.doing {
            _ if blending => None,
            // (At most: of what moves slowly only as many are drawn as are seen to differ, [`crate::draw::Seen`].)
            Doing::Stand { .. } | Doing::Sit { .. } | Doing::Lean { .. } | Doing::Sleep { .. } => Some(30.0),
            _ => None,
        }
    }

    fn corner(&self, on: On) -> Option<P> {
        self.world.place(on).map(|r| if matches!(on, On::Floor(_)) { p(r.x0, r.y1) } else { p(r.x0, r.y0) })
    }
    fn here(&self) -> P {
        match self.on.map(|on| self.corner(on)) {
            Some(Some(corner)) => corner + self.rel,
            // What it was on has just gone: it is still where it was.
            Some(None) => self.base,
            None => self.rel,
        }
    }
    /// Its place stays, what it is counted from changes.
    fn stand_on(&mut self, on: Option<On>, at: P) {
        self.rel = at - on.and_then(|on| self.corner(on)).unwrap_or_default();
        self.on = on;
        self.last_ground = None;
        self.lost = 0.0;
    }
    fn begin(&mut self, d: Doing, blend: f32) {
        self.was = (blend > 0.0).then_some(Was { doing: self.doing, t: self.t, blend: 0.0, len: blend });
        let had = self.doing.holds(self.t);
        (self.doing, self.t) = (d, 0.0);
        // An icon it had in its hands and has no more, before it put it down: back where it was.
        let has = self.doing.holds(0.0);
        let lost: Vec<Thing> = had.into_iter().flatten().filter(|t| matches!(t, Thing::Icon(_)) && !has.contains(&Some(*t)) && !self.theirs.contains(t)).collect();
        self.at.retain(|t| !lost.contains(t));
        self.drops.extend(lost);
        if !self.is_big() {
            self.big = 1.0;
        }
    }
    fn ledge(&self) -> Option<usize> {
        let (on, at) = (self.on?, self.here());
        self.ledges.iter().position(|l| l.holds(at.x) && (l.y - at.y).abs() < 1.5 && l.on == on)
            .or_else(|| self.ledges.iter().position(|l| l.holds(at.x) && (l.y - at.y).abs() < 1.5))
    }

    /// This place of the desktop in its own space, hip heights.
    fn stage(&self, q: P, z: f32) -> Vec3 {
        let h = self.size.hip * self.big;
        vec3((self.base.x - q.x) / h, (self.base.y - q.y) / h, z)
    }

    /// Whether this place of the desktop is on its body.
    pub fn touches(&self, player: &Player, at: P) -> bool {
        !self.is_big() && self.limbs(player).into_iter().any(|l| off_limb(l, at) < 0.0)
    }
    /// Its body on the desktop, from place to place, and how wide to each side: hips to head, legs, and what sticks out.
    pub fn limbs(&self, player: &Player) -> Vec<(P, P, f32)> {
        use orbiters_character::rig::Part::*;
        let u = player.rig.unit;
        let place = |q| {
            let v = player.rig.part(&player.skel, q).0 / u;
            p(self.base.x - v.x * self.size.hip, self.base.y - v.y * self.size.hip)
        };
        let b = &player.rig.body;
        [
            (Hips, UpperChest, b.waist_side.max(b.chest_side) + 0.03), (UpperChest, Head, 0.10), (Head, EyeL, b.head_side + 0.06), (EyeL, EarTipL, 0.10), (EyeR, EarTipR, 0.10),
            (UpperArmL, ForearmL, 0.08), (ForearmL, HandL, 0.08), (UpperArmR, ForearmR, 0.08), (ForearmR, HandR, 0.08),
            (ThighL, ShinL, 0.11), (ShinL, BallL, 0.09), (ThighR, ShinR, 0.11), (ShinR, BallR, 0.09), (TailBase, TailMid, 0.09), (TailMid, TailTip, 0.08),
        ]
        .iter()
        .map(|&(a, b, wide)| (place(a), place(b), wide * self.size.hip))
        .collect()
    }

    pub fn pointer(&mut self, at: Option<P>, dt: f32) {
        if let (Some(a), Some(b)) = (self.pointer, at) {
            let v = (b - a) * (1.0 / dt.max(1e-3));
            self.flick = self.flick + (v - self.flick) * (1.0 - (-dt * 28.0).exp());
            if (b - a).long() > 0.5 {
                self.still = 0.0;
            }
        }
        self.still += dt;
        self.pointer = at;
    }
    /// The button went down on it.
    pub fn press(&mut self, player: &mut Player, at: P) {
        use orbiters_character::rig::Part::*;
        self.pointer = Some(at);
        self.flick = P::default();
        let u = player.rig.unit;
        let far = |q| {
            let v = player.rig.part(&player.skel, q).0 / u;
            (p(self.base.x - v.x * self.size.hip, self.base.y - v.y * self.size.hip) - at).long() / self.size.hip
        };
        let hand = if far(HandL) < 0.16 { Held::HandL } else if far(HandR) < 0.16 { Held::HandR } else { Held::Scruff };
        // Seen from straight ahead; hair and whatever else is missed counts as the head.
        let eye = self.stage(at, 5.0) * u;
        let hit = player.hit(eye, vec3(0.0, 0.0, -1.0)).unwrap_or_else(|| player.aim(Spot::Head));
        player.press(hit);
        self.pressed = Some(Pressed { at, hit: hit.at, low: hit.low, hand });
        self.feels = true;
        self.alone = 0.0;
    }
    pub fn holds(&self) -> bool {
        self.pressed.is_some() || matches!(self.doing, Doing::Held { .. })
    }
    pub fn release(&mut self, player: &mut Player) {
        if self.pressed.take().is_some() {
            // What it has to say about the click or the pull.
            player.let_go();
            if matches!(self.doing, Doing::Sleep { .. }) {
                self.begin(Doing::Sit { secs: 30.0 }, 0.35);
            }
        }
        self.drop();
        self.lets_go(None);
    }
    /// It hangs from the pointer, or is on its way there: every click is somebody else's.
    pub fn hangs(&self) -> bool {
        matches!(self.doing, Doing::Pounce { .. } | Doing::Hang { .. })
    }
    /// It is after the pointer, whether anybody would have it now or not (a rehearsal).
    pub fn pounce(&mut self, by: Option<Held>, misses: bool) {
        self.told = Some((by, misses));
        self.begin(Doing::Eye, 0.3);
    }
    fn drop(&mut self) {
        if let Doing::Held { tilt, swing, .. } = self.doing {
            let v = self.flick;
            let fast = v.long() / self.size.hip;
            let v = v * (22.0 / fast.max(22.0));
            let at = self.here();
            self.stand_on(None, at);
            self.begin(Doing::Fall { v, tilt, spin: swing.clamp(-400.0, 400.0) }, 0.18);
        }
    }
    /// Back into its place in the app's window, in one leap.
    pub fn return_home(&mut self, to: Place) {
        let from = self.here();
        let far = (to.at - from).long() / self.size.hip;
        let l = moves::far_leap((0.62 + 0.035 * far).clamp(0.75, 1.1), if to.at.x < from.x { -1.0 } else { 1.0 });
        let crouches = self.doing.on_ground(self.t);
        self.pressed = None;
        self.todo.clear();
        (self.sway, self.ground) = ((0.0, 0.0), P::default());
        self.stand_on(None, from);
        self.begin(Doing::Returns { from, to, l }, 0.16);
        // (In the air already, it has nothing to push off from.)
        self.t = if crouches { moves::PREP * 0.3 } else { moves::PREP * 0.85 };
    }
    /// Its place in the window is there now.
    pub fn home_moved(&mut self, now: Place) {
        if let Doing::Returns { to, .. } = &mut self.doing {
            *to = now;
        }
    }
    /// Away, where the app's window is not to be seen.
    pub fn go_home(&mut self, to: Option<P>) {
        if matches!(self.doing, Doing::Home { .. } | Doing::Returns { .. }) {
            return;
        }
        let from = self.here();
        let to = to.unwrap_or(from + p(0.0, 1.2 * self.size.hip));
        self.pressed = None;
        self.todo.clear();
        self.stand_on(None, from);
        self.begin(Doing::Home { from, to }, 0.15);
    }
    pub fn at_once(&mut self, plan: Plan) {
        self.todo.clear();
        self.take(plan);
        self.hurry = !self.todo.is_empty();
    }

    fn take(&mut self, plan: Plan) {
        let front = moves::FRONT;
        if self.doing.sits() {
            match plan {
                Plan::Sit { secs } => return self.begin(Doing::Sit { secs }, 0.5),
                Plan::Sleep { secs } => return self.begin(Doing::Sleep { secs }, 1.2),
                _ => self.todo.push_back(Next::Do(Doing::GetUp)),
            }
        }
        match plan {
            Plan::Sit { secs } => self.todo.extend([Next::Do(Doing::SitDown), Next::Do(Doing::Sit { secs })]),
            Plan::Sleep { secs } => self.todo.extend([Next::Do(Doing::SitDown), Next::Do(Doing::Sleep { secs })]),
            Plan::Stand { hobby, secs } => self.todo.push_back(Next::Do(Doing::Stand { hobby, secs })),
            Plan::Walk { x } => {
                let rest = self.brain.dice().between(1.5, 4.5);
                self.todo.extend([Next::Walk { x, face: front }, Next::Do(Doing::Stand { hobby: None, secs: rest })]);
            }
            Plan::Go { jumps } => {
                for j in jumps {
                    self.todo.extend([Next::Walk { x: j.from.x, face: front }, Next::Jump { on: j.on, x: j.to.x }]);
                }
                let rest = self.brain.dice().between(1.0, 3.0);
                self.todo.push_back(Next::Do(Doing::Stand { hobby: None, secs: rest }));
            }
            Plan::Lean { side, secs } => self.todo.extend([Next::Walk { x: side.x, face: if side.left { 14.0 } else { -14.0 } }, Next::Do(Doing::Lean { pane: side.pane, left: side.left, secs })]),
            Plan::Push { side, by } => {
                let dir = if side.left { 1.0 } else { -1.0 };
                self.todo.extend([Next::Walk { x: side.x - dir * ARM * self.size.hip, face: -84.0 * dir }, Next::Push { side, by }, Next::Do(Doing::Stand { hobby: None, secs: 3.0 })]);
            }
            Plan::Prank { jumps, prank } => {
                for j in jumps {
                    self.todo.extend([Next::Walk { x: j.from.x, face: front }, Next::Jump { on: j.on, x: j.to.x }]);
                }
                let (x, face) = prank.stands(self.size);
                self.todo.extend([Next::Walk { x, face }, Next::Prank(prank)]);
                self.at = prank.things();
                let place = |t: &Thing| match prank {
                    Prank::Carry { icon, .. } => Some(icon.mid),
                    Prank::Swap { a, b, .. } => Some(if *t == Thing::Icon(a.id) { a.mid } else { b.mid }),
                    _ => None,
                };
                self.begins.extend(self.at.iter().map(|t| (*t, place(t))));
                self.kept = false;
            }
        }
    }

    /// Goes on to what comes next.
    fn next(&mut self, ctx: &Ctx) {
        self.hurry = false;
        let h = self.size.hip;
        let at = self.here();
        loop {
            let Some(n) = self.todo.pop_front() else {
                let Some(here) = self.ledge() else { return self.begin(Doing::Stand { hobby: None, secs: 0.5 }, 0.3) };
                let seen = Seen {
                    world: &self.world,
                    ledges: &self.ledges,
                    sides: &self.sides,
                    here,
                    x: at.x,
                    size: self.size,
                    sits: self.doing.sits(),
                    pushes: self.pushes,
                    stays: self.stays,
                    alone: self.alone,
                    busy: self.busy,
                };
                let mut plan = self.brain.next(&seen);
                if let Plan::Lean { side, .. } = &mut plan {
                    side.x += moves::beside(ctx, side.left) * h;
                }
                self.take(plan);
                if self.todo.is_empty() {
                    return;
                }
                continue;
            };
            match n {
                Next::Walk { x, face } => {
                    let far = (x - at.x) / h;
                    if far.abs() < 0.12 {
                        continue;
                    }
                    // It sets off from the feet it stands on.
                    let now = self.frame_of(ctx, &self.doing, self.t);
                    let mut w = if now.feet.iter().all(|f| f.hold > 0.9 && f.pos.y.abs() < 0.02) && now.root.pos.length() < 0.05 { Walker::on(now.root, now.feet) } else { Walker::new(ctx, now.root) };
                    let speed = if far.abs() < 1.5 { 0.7 } else { self.brain.dice().between(0.75, 1.15) };
                    self.walks = Some(moves::walks(&mut w, ctx, 0.0, 0.0, far, face, speed).0);
                    (self.walker, self.there) = (Some(w), 0.0);
                    return self.begin(Doing::Walk { x: self.rel.x + x - at.x, face, speed }, 0.35);
                }
                Next::Jump { on, x } => {
                    // The desktop may have changed on the way there.
                    let target = self.ledges.iter().find(|l| l.on == on && l.holds(x)).copied();
                    let (Some(i), Some(target)) = (self.ledge(), target) else {
                        self.todo.clear();
                        continue;
                    };
                    let Some(j) = jump(&self.ledges[i], &target, x, self.size).filter(|j| (j.from.x - at.x).abs() < 0.5 * h) else {
                        self.todo.clear();
                        continue;
                    };
                    let j = Jump::new(at, j.to, on, self.size);
                    let dir = if (j.to.x - at.x).abs() < 0.05 * h { 1.0 } else { (j.to.x - at.x).signum() };
                    let l = Leap { air: j.secs, dir, high: ((at.y - j.to.y).max(0.0) / h / 8.0).min(1.0) };
                    let to = j.to - self.corner(on).unwrap_or_default();
                    return self.begin(Doing::Jump { j, l, to }, 0.2);
                }
                Next::Push { side, by } => {
                    let there = self.sides.iter().find(|d| d.pane == side.pane && d.left == side.left && d.moves).copied();
                    let near = there.filter(|d| self.pushes && self.ledge().is_some_and(|i| beside(&self.ledges[i], d, self.size).is_some_and(|x| (x - at.x).abs() < 0.35 * h)));
                    let (Some(d), Some(q)) = (near, self.world.pane(side.pane)) else { continue };
                    let dir = if d.left { 1.0 } else { -1.0 };
                    let start = q.r.x0;
                    self.begins.push((Thing::Pane(d.pane), None));
                    self.at.push(Thing::Pane(d.pane));
                    return self.begin(Doing::Push { pane: d.pane, dir, by: by / h, start, edge: d.x - start, off: at.x - d.x, prank: false }, 0.4);
                }
                Next::Prank(k) => {
                    let there = self.ledge().is_some_and(|i| k.is_there(&self.ledges[i], &self.sides, at.x, self.size));
                    // (Nor where a window has come before an icon or its way since. And not while somebody has a button down, or where what
                    // it moves could not be written down.)
                    let seen = match k {
                        Prank::Carry { icon, to, .. } => prank::seen_along(&self.world, icon.mid, self.carries_at(ctx, at.y), to, icon.half),
                        Prank::Swap { a, b, .. } => prank::seen_round(&self.world, a.mid, b.mid, a.half),
                        _ => true,
                    };
                    if !there || !seen || self.down || !self.kept || !self.teases {
                        self.todo.clear();
                        self.due = self.brain.dice().between(prank::AGAIN[0], prank::AGAIN[1]);
                        continue;
                    }
                    let d = match k {
                        Prank::Pull { side, by, .. } | Prank::Nudge { side, by } => {
                            let Some(q) = self.world.pane(side.pane).filter(|q| q.moves && Some(q.id) != self.busy) else {
                                self.todo.clear();
                                continue;
                            };
                            let (start, to_it) = (q.r.x0, if side.left { 1.0 } else { -1.0 });
                            let (pane, by, edge, off) = (side.pane, by / h, side.x - start, at.x - side.x);
                            if matches!(k, Prank::Nudge { .. }) { Doing::Push { pane, dir: to_it, by, start, edge, off, prank: true } } else { Doing::Pull { pane, dir: -to_it, by, start, edge, off } }
                        }
                        Prank::Carry { icon, dir, rise, to, put, puts, .. } => {
                            self.todo.extend([Next::Carry { icon, put, dir: puts }, Next::Put { icon, dir: puts, to }]);
                            Doing::Takes { icon, dir, rise: rise / h, ground: self.rel.y }
                        }
                        Prank::Swap { a, b, .. } => {
                            // (Its left is the picture's right; of two over each other the upper one is its left's.)
                            let first = if (a.mid.x - b.mid.x).abs() > (a.mid.y - b.mid.y).abs() { a.mid.x > b.mid.x } else { a.mid.y < b.mid.y };
                            let (a, b) = if first { (a, b) } else { (b, a) };
                            Doing::Swaps { a, b }
                        }
                    };
                    self.todo.push_back(Next::Done);
                    self.did = true;
                    return self.begin(d, 0.4);
                }
                Next::Carry { icon, put, dir } => {
                    let now = self.frame_of(ctx, &self.doing, self.t);
                    let mut w = Walker::on(now.root, now.feet);
                    let (far, face, speed) = ((put - at.x) / h, tricks::faces(dir), 1.05);
                    self.walks = Some(moves::walks(&mut w, ctx, 0.0, 0.0, far, face, speed).0);
                    (self.walker, self.there) = (Some(w), 0.0);
                    return self.begin(Doing::Carries { icon, x: self.rel.x + put - at.x, face, speed }, 0.3);
                }
                Next::Put { icon, dir, to } => return self.begin(Doing::Puts { icon, dir, to }, 0.2),
                Next::Done => {
                    // Somebody may have seen that.
                    let seen = self.still < 4.0 && self.near_pointer(9.0);
                    let rest = self.brain.dice().between(4.0, 9.0);
                    self.todo.push_front(Next::Do(Doing::Stand { hobby: None, secs: rest }));
                    return self.begin(Doing::Mood(if seen { Mood::Caught } else { Mood::Proud }), 0.35);
                }
                Next::Do(d) => {
                    let blend = match (&self.doing, &d) {
                        (Doing::SitDown, Doing::Sit { .. } | Doing::Sleep { .. }) => 0.35,
                        (_, Doing::Stand { hobby: Some(_), .. } | Doing::Lean { .. }) => 0.7,
                        (_, Doing::SitDown | Doing::GetUp) => 0.25,
                        _ => 0.5,
                    };
                    return self.begin(d, blend);
                }
            }
        }
    }

    /// Pixels under what it sits on until the screen ends or the taskbar's foot.
    fn room(&self) -> f32 {
        let at = self.here();
        let bottom = self.world.screen(p(at.x, at.y - 1.0)).map_or(at.y, |s| s.all.y1);
        ((bottom - at.y) / self.size.hip).clamp(0.12, 2.0)
    }

    /// A movement's frame at its time, round the place under it.
    fn frame_of(&self, ctx: &Ctx, d: &Doing, t: f32) -> Frame {
        let h = self.size.hip;
        match *d {
            Doing::Stand { hobby, .. } => moves::standing(ctx, hobby, t, self.quiet()),
            Doing::Walk { .. } => self.walks.clone().unwrap_or_else(|| moves::standing(ctx, None, t, 0.0)),
            Doing::Jump { l, .. } => l.at(ctx, t),
            Doing::Fall { v, tilt, .. } => moves::falling(ctx, t, (v.x / h, v.y / h), tilt),
            Doing::Land { hard } => moves::landed(ctx, t, hard),
            Doing::SitDown => moves::sits_down(ctx, t, self.room()),
            Doing::Sit { .. } => moves::sitting(ctx, t, self.room(), self.quiet()),
            Doing::Sleep { .. } => moves::asleep(ctx, t, self.room()),
            Doing::GetUp => moves::gets_up(ctx, t, self.room()),
            Doing::Lean { left, .. } => moves::leaning(ctx, t, left, self.quiet()),
            Doing::Push { dir, off, .. } => moves::pushing(ctx, (t - PUSH_IN).max(0.0), dir, (-off * dir / h).clamp(0.5, 1.0)),
            Doing::Pull { dir, off, .. } => tricks::pulling(ctx, (t - PUSH_IN).max(0.0), dir, (off * dir / h).clamp(0.1, 1.0)),
            Doing::Takes { icon, dir, rise, .. } => {
                let (mid, half) = (self.icon_of(ctx, d, t)[0].unwrap_or_default(), icon.half / h);
                let has = taken_at(rise);
                if rise <= 0.0 {
                    return tricks::takes(ctx, t, dir, mid, half, smooth(t / (has - 0.08)));
                }
                let down = moves::OFF + 2.0 * aloft(rise);
                if t < down { tricks::leaps_for(ctx, t, aloft(rise), dir, mid, half, smooth((t - moves::OFF) / (has - moves::OFF - 0.03))) } else { tricks::lands_with(ctx, t - down, dir, mid, half) }
            }
            Doing::Carries { icon, .. } => {
                let mut f = self.walks.clone().unwrap_or_else(|| moves::standing(ctx, None, t, 0.0));
                let mid = tricks::carried_at(ctx, &f.root, icon.half / h, 0.6 * f.pose.hips.y);
                tricks::carries(ctx, &mut f, t, mid, icon.half / h);
                f
            }
            Doing::Puts { icon, dir, .. } => tricks::takes(ctx, t, dir, self.icon_of(ctx, d, t)[0].unwrap_or_default(), icon.half / h, 1.0 - smooth((t - PUT) / 0.32)),
            Doing::Swaps { a, .. } => {
                let [p, q] = self.icon_of(ctx, d, t).map(Option::unwrap_or_default);
                let on = smooth(t / (SWAP_AT - 0.06)) * (1.0 - smooth((t - SWAPPED) / 0.3));
                let x = (t - SWAP_AT) / (SWAPPED - SWAP_AT);
                tricks::swaps(ctx, t, p, q, a.half / h, on, 4.0 * x.clamp(0.0, 1.0) * (1.0 - x.clamp(0.0, 1.0)))
            }
            Doing::Held { by, tilt, swing, .. } => moves::carried(ctx, t, by, tilt, swing),
            Doing::Eye => moves::eyes_it(ctx, t, self.pointer.map_or(moves::you(ctx), |q| self.stage(q, 0.6))),
            Doing::Pounce { air, v, .. } => moves::pounces(ctx, t, air, if v.x.abs() < 0.3 * h { 0.0 } else { v.x.signum() }, self.pointer.map_or(moves::you(ctx), |q| self.stage(q, 0.4))),
            Doing::Hang { by, tilt, swing, worn, .. } => moves::hangs(ctx, t, by, tilt, swing, smooth((worn - 0.35) / 0.65), self.arrow.x * 0.5 / h),
            Doing::Mood(m) => moves::takes_it(ctx, t, m),
            Doing::Comes { l, .. } => {
                let (at, f) = (came_at(t), l.at(ctx, came_at(t)));
                // (It looked to the right as the window let it go.)
                if l.dir > 0.0 || at > moves::PREP { f } else { moves::far_leap(l.air, 1.0).at(ctx, at).mix(f, smooth((at - moves::DOWN_AT) / (moves::PREP - moves::DOWN_AT))) }
            }
            Doing::Returns { l, .. } => {
                let end = l.secs();
                let f = l.at(ctx, t.min(end));
                if t < end - AT_REST { f } else { f.mix(moves::at_home(ctx, moves::clock()), smooth((t - end) / AT_REST + 1.0)) }
            }
            Doing::Home { .. } => {
                let l = Leap { air: HOME, dir: 1.0, high: 0.6 };
                l.at(ctx, (t + moves::PREP * 0.55).min(moves::PREP + HOME * 0.8))
            }
        }
    }

    /// The middle of each icon it is at, from the place under it: where they hang until it has them, in its hands, and where they hang then.
    fn icon_of(&self, ctx: &Ctx, d: &Doing, t: f32) -> [Option<Vec3>; 2] {
        let h = self.size.hip;
        let hangs = |q: P| self.stage(q, 0.0);
        match *d {
            Doing::Takes { icon, dir, rise, .. } => {
                let has = taken_at(rise);
                if t < has {
                    return [Some(hangs(icon.mid)), None];
                }
                // From its place, as it was before its hands then, to before its chest.
                let from = hangs(icon.mid) + vec3(0.0, if rise > 0.0 { self.aloft_at(rise, t) - rise } else { 0.0 }, 0.0);
                let down = moves::OFF + 2.0 * aloft(rise);
                let gives = if rise > 0.0 && t > down { tricks::gives(t - down) } else { 0.0 };
                let to = tricks::carried_at(ctx, &Root::at(Vec3::ZERO, tricks::faces(dir)), icon.half / h, -gives);
                let k = if rise > 0.0 { smooth((t - has) / (1.1 * aloft(rise))) } else { smooth((t - has - 0.12) / 0.38) };
                [Some(from.lerp(to, k)), None]
            }
            Doing::Carries { icon, .. } => [self.walks.as_ref().map(|f| tricks::carried_at(ctx, &f.root, icon.half / h, 0.6 * f.pose.hips.y)), None],
            Doing::Puts { icon, dir, to } => {
                let from = tricks::carried_at(ctx, &Root::at(Vec3::ZERO, tricks::faces(dir)), icon.half / h, 0.0);
                [Some(from.lerp(hangs(to), smooth((t - 0.05) / (PUT - 0.13)))), None]
            }
            Doing::Swaps { a, b } => {
                let x = smooth((t - SWAP_AT - 0.08) / (SWAPPED - SWAP_AT - 0.16));
                let (mid, r) = ((a.mid + b.mid) * 0.5, (a.mid - b.mid) * 0.5);
                // Half round: the one at the right goes over the other.
                let (s, c) = (-std::f32::consts::PI * x).sin_cos();
                let r = p(r.x * c - r.y * s, r.x * s + r.y * c);
                [Some(hangs(mid + r)), Some(hangs(mid - r))]
            }
            _ => [None; 2],
        }
    }
    /// How high it is in a leap of `rise`, hip heights.
    fn aloft_at(&self, rise: f32, t: f32) -> f32 {
        let x = ((t - moves::OFF) / aloft(rise)).clamp(0.0, 2.0) - 1.0;
        rise * (1.0 - x * x)
    }
    /// Lost its ground, or was knocked off it.
    fn falls(&mut self, v: P) {
        let at = self.here();
        self.stand_on(None, at);
        // In the air there is no balance to lose.
        (self.sway, self.ground) = ((0.0, 0.0), P::default());
        self.todo.clear();
        self.begin(Doing::Fall { v, tilt: 0.0, spin: v.x / self.size.hip * -9.0 }, 0.22);
    }

    fn ride(&mut self, dt: f32) {
        let h = self.size.hip;
        let Some((on, now)) = self.on.and_then(|on| Some((on, self.corner(on)?))) else {
            self.ground = P::default();
            self.last_ground = None;
            return;
        };
        let was = self.last_ground.filter(|w| w.0 == on).map_or(now, |w| w.1);
        self.last_ground = Some((on, now));
        let v = (now - was) * (1.0 / dt.max(1e-3));
        let k = 1.0 - (-dt * 14.0).exp();
        let before = self.ground;
        self.ground = self.ground + (v - self.ground) * k;
        // Pushed back by what the ground does, a spring that is a little too soft.
        let pull = (self.ground - before) * (1.0 / dt.max(1e-3)) * (1.0 / h);
        let (x, vx) = self.sway;
        let a = -120.0 * x - 7.0 * vx - pull.x * 1.5 - pull.y * 0.5 * if x < 0.0 { -1.0 } else { 1.0 };
        let vx = vx + a.clamp(-400.0, 400.0) * dt;
        self.sway = (x + vx * dt, vx);
        if self.sway.0.abs() < 0.004 && self.sway.1.abs() < 0.02 {
            self.sway = (0.0, 0.0);
        }
        let holds = if self.doing.sits() { 2.4 } else { 1.7 };
        if self.sway.0.abs() > holds || self.ground.y / h > 11.0 && !self.doing.sits() {
            // Thrown up a little: the window goes on under it, and away.
            let v = p(self.ground.x * 0.25, self.ground.y.min(0.0) * 0.25 - 4.5 * h);
            self.falls(v);
        }
    }

    /// Time goes on. Leaves the player posed for this moment.
    pub fn tick(&mut self, player: &mut Player, dt: f32) {
        let h = self.size.hip;
        self.moved.clear();
        self.put.clear();
        self.t += dt;
        self.clock += dt;
        self.alone = if self.still < 1.0 && self.near_pointer(5.0) { 0.0 } else { self.alone + dt };
        self.shown = (self.shown + dt / 0.35).min(1.0);
        if let Some(w) = &mut self.was {
            w.t += dt;
            w.blend += dt;
            if w.blend >= w.len {
                self.was = None;
            }
        }
        // Pulled a little it gives way there, with what it holds; pulled far, or up, it is picked up. By a leg at once.
        if let (Some(q), Some(to)) = (&self.pressed, self.pointer) {
            let (from, by, by_now) = (q.at, q.hand, to - q.at);
            let u = player.rig.unit;
            player.drag(q.hit + vec3(-by_now.x, -by_now.y, 0.0) * (u / h));
            let calm = matches!(self.doing, Doing::Stand { .. } | Doing::Sit { .. } | Doing::Sleep { .. } | Doing::Lean { .. });
            let far = if q.low || !calm { 0.10 } else { PULL };
            if by_now.long() > (far * h).max(5.0) || -by_now.y > (0.55 * far * h).max(5.0) {
                self.pressed = None;
                player.let_go();
                self.todo.clear();
                let here = self.here();
                self.stand_on(None, here);
                let hang = self.hang(&player.ctx, by, 0.0, from);
                self.begin(Doing::Held { by, tilt: 0.0, swing: 0.0, off: here - hang }, 0.22);
            }
        }
        // The same ground under another name: the taskbar is told another way while a game runs.
        if self.on.is_some_and(|on| self.corner(on).is_none()) && self.doing.on_ground(self.t) && let Some(i) = self.ledge() {
            let at = self.here();
            self.stand_on(Some(self.ledges[i].on), at);
        }
        self.ride(dt);
        // Is there still ground?
        if self.on.is_some() && self.doing.on_ground(self.t) {
            self.lost = if self.ledge().is_some() { 0.0 } else { self.lost + dt };
            if self.lost > 0.12 || self.on.is_some_and(|on| self.corner(on).is_none()) {
                self.falls(self.ground * 0.5);
            }
        }
        self.go_on(&player.ctx, dt);
        self.show(player, dt);
    }

    fn near_pointer(&self, hips: f32) -> bool {
        self.pointer.is_some_and(|q| (q - (self.base - p(0.0, self.size.hip))).long() < hips * self.size.hip)
    }

    /// Where its feet are when it hangs from the pointer.
    fn hang(&self, ctx: &Ctx, by: Held, tilt: f32, from: P) -> P {
        let at = by.at(ctx);
        let (s, c) = tilt.to_radians().sin_cos();
        let (x, y) = (at.x * c + (at.y - 1.0) * s, 1.0 - at.x * s + (at.y - 1.0) * c);
        from + p(x, y) * self.size.hip
    }

    /// A weight on a string: how it hangs from the pointer a moment later.
    fn swings(&mut self, ctx: &Ctx, by: Held, tilt: f32, swing: f32, dt: f32) -> (f32, f32) {
        let long = (by.at(ctx).y - 1.1).max(0.25);
        let was = self.ground;
        self.ground = self.flick * (1.0 / self.size.hip);
        let a = ((self.ground.x - was.x) / dt.max(1e-3)).clamp(-30.0, 30.0) * 0.4;
        let hands = matches!(self.doing, Doing::Hang { .. });
        let (s, c) = (tilt - if hands { by.rest(ctx) } else { 0.0 }).to_radians().sin_cos();
        let turn = -(G / long) * s - a / long * c;
        // It holds itself together: past a slant it swings on less and less.
        let far = (tilt.abs() - 24.0).max(0.0) * tilt.signum();
        // (By its own hands it swings for longer than by its scruff.)
        let brakes = if hands { 1.5 } else { 3.6 };
        let swing = swing + (turn.to_degrees() - brakes * swing - 90.0 * far) * dt;
        ((tilt + swing * dt).clamp(-52.0, 52.0), swing)
    }

    /// Where its hands go on the pointer: the middle of the arrow, under its tip.
    fn grip(&self) -> Option<P> {
        self.pointer.map(|q| q + p(0.36 * self.arrow.x, 0.52 * self.arrow.y))
    }
    /// The pointer at `q` is over it, where a jump gets it; `more` for one that is after it already.
    fn within(&self, ctx: &Ctx, q: P, more: f32) -> bool {
        let to = (q - self.base) * (1.0 / self.size.hip);
        let reach = Held::Both.at(ctx).y;
        to.x.abs() < 1.9 * more && (-to.y - reach > 0.35 / more) && (-to.y - reach) < 2.6 * more
    }
    /// Now and then, where the pointer rests over it, or goes slowly, and nobody uses it for anything.
    fn watches(&mut self, ctx: &Ctx, dt: f32) {
        self.rests_for = (self.rests_for - dt).max(0.0);
        let free = matches!(self.doing, Doing::Stand { .. } | Doing::Sit { .. }) && self.was.is_none() && self.pressed.is_none() && self.todo.is_empty() && self.sway.0.abs() < 0.05;
        let there = free && self.jumps && self.calm && self.rests_for <= 0.0 && self.flick.long() < 1.4 * self.size.hip && self.pointer.is_some_and(|q| self.within(ctx, q, 1.0));
        self.over = if there { self.over + dt } else { 0.0 };
        if self.over > 1.1 && self.ledge().is_some_and(|i| self.ledges[i].stand) {
            self.over = 0.0;
            if self.doing.sits() {
                self.todo.extend([Next::Do(Doing::GetUp), Next::Do(Doing::Eye)]);
                self.hurry = true;
            } else {
                self.begin(Doing::Eye, 0.3);
            }
        }
    }
    /// Off the ground, so that its hands are at the pointer as it is at its highest.
    fn leaps(&mut self, ctx: &Ctx, q: P) {
        let h = self.size.hip;
        let q = q + p(0.36 * self.arrow.x, 0.52 * self.arrow.y);
        let from = self.here();
        // (A miss is a hand's breadth beside it.)
        let misses = self.told.map_or_else(|| self.brain.dice().roll() < 0.2, |t| t.1);
        let beside = if misses { p(0.35 * h * if q.x < from.x { 1.0 } else { -1.0 }, 0.42 * h) } else { P::default() };
        let to = self.hang(ctx, Held::Both, 0.0, q) + beside;
        let up = ((from.y - to.y) / h).max(0.2);
        let air = (2.0 * up / G).sqrt();
        let v = p((to.x - from.x) / air, -G * h * air);
        self.todo.clear();
        self.begin(Doing::Pounce { from, air, v, aim: q, misses }, 0.12);
    }
    /// Some minutes until the next time.
    fn done(&mut self) {
        self.rests_for = self.brain.dice().between(180.0, 480.0);
        self.told = None;
    }
    fn lets_go(&mut self, mood: Option<Mood>) {
        let Doing::Hang { tilt, swing, .. } = self.doing else { return };
        let v = self.flick;
        let v = v * (9.0 * self.size.hip / v.long().max(9.0 * self.size.hip));
        let at = self.rel;
        self.stand_on(None, at);
        (self.sway, self.ground) = ((0.0, 0.0), P::default());
        self.todo.clear();
        self.after = mood;
        self.done();
        self.begin(Doing::Fall { v, tilt, spin: swing.clamp(-300.0, 300.0) }, 0.18);
    }

    /// It may put things elsewhere, or no more: what it is at it lets go of.
    pub fn may_tease(&mut self, on: bool, begun: bool) {
        if std::mem::replace(&mut self.teases, on) != on {
            let of = if begun { prank::COMES } else { prank::FIRST };
            self.due = self.brain.dice().between(of[0], of[1]);
            self.looks = false;
        }
        if !on {
            self.breaks_off();
        }
    }
    /// It is on its way to something of the person's, or has it.
    pub fn pranks(&self) -> bool {
        self.doing.pranks() || self.todo.iter().any(|n| matches!(n, Next::Prank(_) | Next::Carry { .. } | Next::Put { .. }))
    }
    /// Where what it has in its hands is: an icon's middle, or its place at a window's side.
    pub fn in_hand(&self) -> Option<P> {
        let has = self.doing.holds(self.t)[0]?;
        Some(self.held.first().map_or(self.base - p(if self.world.pane(match has { Thing::Pane(k) | Thing::Icon(k) => k }).is_some_and(|q| q.r.x0 > self.base.x) { -1.0 } else { 1.0 }, 1.0) * self.size.hip, |q| q.1))
    }
    /// This is no moment for it.
    pub fn not_now(&mut self) {
        self.looks = false;
        self.due = self.brain.dice().between(prank::AGAIN[0], prank::AGAIN[1]);
    }
    /// What there is: it thinks of something, or finds nothing it could do here.
    pub fn finds(&mut self, ctx: &Ctx, icons: &Icons) {
        self.not_now();
        let free = matches!(self.doing, Doing::Stand { .. } | Doing::Sit { .. } | Doing::Sleep { .. } | Doing::Lean { .. }) && self.pressed.is_none() && !self.stays && self.teases;
        let (Some(here), true) = (self.ledge(), free) else { return };
        let b = &ctx.body;
        let half = icons.all.first().map_or(0.25, |i| i.half / self.size.hip);
        let reach = Reach { shoulders: b.shoulders, arm: b.arm, ahead: tricks::ahead(ctx, half) };
        let x = self.here().x;
        let sight = Sight { world: &self.world, ledges: &self.ledges, sides: &self.sides, here, x, size: self.size, busy: self.busy, icons, out: &self.out, reach };
        let (dice, last, only) = (self.brain.dice(), self.kind, self.only);
        let chosen = (0..only.map_or(1, |_| 500)).filter_map(|_| sight.choose(dice, last)).find(|c| only.is_none_or(|k| k == c.0));
        if let Some((kind, jumps, prank)) = chosen {
            self.kind = Some(kind);
            self.at_once(Plan::Prank { jumps, prank });
        }
    }
    /// That one stays where it is now.
    fn leaves(&mut self, t: Thing) {
        self.at.retain(|k| *k != t);
        self.done.push(t);
    }
    /// It lets go of everything and goes on with something else.
    pub fn breaks_off(&mut self) {
        if self.pranks() {
            self.todo.clear();
            if !self.drops_down(None) {
                self.begin(Doing::Stand { hobby: None, secs: 3.0 }, 0.35);
            }
        }
    }
    /// How high on the desktop it has what it carries over this ground.
    fn carries_at(&self, ctx: &Ctx, ground: f32) -> f32 {
        ground - (ctx.body.shoulders - prank::HOLDS) * self.size.hip
    }
    /// A window has come before the icon it has, or before where that goes: its hands would look empty.
    fn hides(&self, ctx: &Ctx) -> bool {
        if let Doing::Swaps { a, b } = self.doing {
            return self.t < SWAPPED && !prank::seen_round(&self.world, a.mid, b.mid, a.half);
        }
        let to = self.todo.iter().find_map(|n| if let Next::Put { to, .. } = n { Some(*to) } else { None });
        let (icon, to, ground) = match (self.doing, to) {
            (Doing::Takes { icon, ground, .. }, Some(to)) => (icon, to, self.here().y - self.rel.y + ground),
            (Doing::Carries { icon, .. }, Some(to)) => (icon, to, self.here().y),
            (Doing::Puts { icon, to, .. }, _) if self.t < PUT => (icon, to, self.here().y),
            _ => return false,
        };
        let from = self.held.iter().find(|h| h.0 == icon.id).map_or(icon.mid, |h| h.1);
        !prank::seen_along(&self.world, from, self.carries_at(ctx, ground), to, icon.half)
    }
    /// In the middle of a leap for something it comes down first, and looks like that after.
    fn drops_down(&mut self, after: Option<Mood>) -> bool {
        let flies = self.doing.pranks() && !self.doing.on_ground(self.t);
        if let (true, Doing::Takes { rise, .. }) = (flies, self.doing) {
            let v = -2.0 * rise / aloft(rise) * (1.0 - (self.t - moves::OFF) / aloft(rise));
            self.after = after;
            self.falls(p(0.0, v * self.size.hip));
        }
        flies
    }
    /// Somebody pressed a button: they have what it holds, or saw it.
    fn lets_be(&mut self, taken: bool) {
        let has: Vec<Thing> = self.doing.holds(self.t).into_iter().flatten().collect();
        if taken {
            let grabbed = |t: &Thing| match (t, self.pointer) {
                (Thing::Icon(id), Some(q)) => self.held.iter().any(|(i, at)| i == id && (*at - q).long() < 0.9 * self.size.hip),
                _ => true,
            };
            let theirs: Vec<Thing> = has.into_iter().filter(grabbed).collect();
            self.at.retain(|t| !theirs.contains(t));
            self.theirs.extend(theirs);
        }
        let mood = if taken { Mood::Startled } else { Mood::Caught };
        if !self.drops_down(Some(mood)) {
            self.todo.clear();
            self.todo.push_back(Next::Do(Doing::Stand { hobby: None, secs: 5.0 }));
            self.begin(Doing::Mood(mood), 0.12);
        }
    }
    /// Every few minutes it feels like it; and somebody may be quicker.
    fn teases(&mut self, ctx: &Ctx, dt: f32) {
        // (Back where it was with it, and it is surprised.)
        if self.hides(ctx) && !self.drops_down(Some(Mood::Startled)) {
            self.todo.clear();
            self.todo.push_back(Next::Do(Doing::Stand { hobby: None, secs: 5.0 }));
            self.begin(Doing::Mood(Mood::Startled), 0.12);
        }
        let has: Vec<Thing> = self.doing.holds(self.t).into_iter().flatten().collect();
        if self.down && !has.is_empty() {
            let on = |t: &Thing| match (t, self.pointer) {
                (Thing::Pane(id), Some(q)) => self.world.pane(*id).is_some_and(|w| w.r.has(q)),
                (Thing::Icon(id), Some(q)) => self.held.iter().any(|(i, at)| i == id && (*at - q).long() < 0.9 * self.size.hip),
                _ => false,
            };
            self.lets_be(has.iter().any(on));
        }
        if self.pranks() || matches!(self.doing, Doing::Push { .. }) {
            return;
        }
        // It was at something, and is no more: what is not on its way back stays where it is.
        if !self.at.is_empty() {
            self.done.append(&mut self.at);
        }
        if std::mem::take(&mut self.did) {
            self.due = self.brain.dice().between(prank::NEXT[0], prank::NEXT[1]);
        }
        let free = matches!(self.doing, Doing::Stand { .. } | Doing::Sit { .. } | Doing::Sleep { .. } | Doing::Lean { .. }) && self.was.is_none() && self.todo.is_empty() && self.pressed.is_none() && self.sway.0.abs() < 0.05;
        if self.teases && !self.stays {
            self.due -= dt;
            self.looks |= self.due <= 0.0 && free;
        }
    }

    fn go_on(&mut self, ctx: &Ctx, dt: f32) {
        self.watches(ctx, dt);
        self.teases(ctx, dt);
        let h = self.size.hip;
        if self.hurry && matches!(self.doing, Doing::Stand { .. } | Doing::Sit { .. } | Doing::Sleep { .. } | Doing::Lean { .. }) {
            return self.next(ctx);
        }
        match self.doing {
            Doing::Stand { secs, .. } | Doing::Sit { secs } | Doing::Sleep { secs } if self.t >= secs => self.next(ctx),
            Doing::Lean { pane, left, secs } => {
                let there = self.world.pane(pane).is_some_and(|q| (if left { q.r.x0 } else { q.r.x1 } + moves::beside(ctx, left) * h - self.here().x).abs() < 0.08 * h) && self.sides.iter().any(|d| d.pane == pane && d.left == left && at_hand(self.here().y, d, self.size));
                if !there {
                    // What it leaned on is gone.
                    self.sway.1 += 9.0;
                    self.todo.clear();
                    self.begin(Doing::Stand { hobby: None, secs: 3.0 }, 0.3);
                } else if self.t >= secs {
                    self.next(ctx);
                }
            }
            Doing::Walk { x, face, speed } | Doing::Carries { x, face, speed, .. } => {
                let far = (x - self.rel.x) / h;
                let Some(w) = &mut self.walker else { return self.next(ctx) };
                let (f, gone) = moves::walks(w, ctx, dt, self.t, far, face, speed);
                self.rel.x += gone * h;
                // There, on both feet, looking the right way: what comes next takes it from here.
                let turned = (w.root().yaw - face + 180.0).rem_euclid(360.0) - 180.0;
                let there = w.speed().length() < 0.09 && turned.abs() < 10.0 && f.feet.iter().all(|f| f.pos.y < 0.006 && f.roll.abs() < 8.0);
                self.there = if (there || w.stands_still()) && (far - gone).abs() < 0.12 { self.there + dt } else { 0.0 };
                self.walks = Some(f);
                // (Ten times as long as it can take: something holds it up.)
                if self.there > 0.05 || self.t > 6.0 + 12.0 * far.abs().max(4.0) {
                    self.next(ctx);
                }
            }
            Doing::Jump { j, l, to } => {
                let x = self.t - moves::PREP;
                if x >= 0.0 && x < l.air {
                    let Some(corner) = self.corner(j.on) else {
                        let v = p(j.v.x, j.v.y + G * h * x);
                        let at = j.at(x, self.size);
                        self.stand_on(None, at);
                        return self.falls(v);
                    };
                    // It comes down where the ledge is then.
                    let at = j.at(x, self.size) + (corner + to - j.to) * smooth(x / l.air);
                    self.stand_on(None, at);
                } else if x >= l.air {
                    if self.on.is_none() {
                        let at = self.corner(j.on).unwrap_or_default() + to;
                        self.stand_on(Some(j.on), at);
                        if self.ledge().is_none() {
                            self.falls(p(j.v.x, j.v.y + G * h * l.air) * 0.6);
                            return;
                        }
                    }
                    if self.t >= l.secs() {
                        self.next(ctx);
                    }
                }
            }
            Doing::Fall { mut v, mut tilt, mut spin } => {
                let a = self.rel;
                v.y = (v.y + G * h * dt).min(26.0 * h);
                v.x *= (-dt * 0.35).exp();
                let b = a + v * dt;
                let met = sweep(&self.world, &self.ledges, &self.sides, a, b, 0.2 * h, 1.95 * h, None);
                // Its feet find down again by themselves.
                spin += (-60.0 * tilt - 9.0 * spin) * dt;
                tilt += spin * dt;
                match met {
                    Met::Air => self.rel = b,
                    Met::Wall { at, .. } => {
                        self.rel = at;
                        v.x *= -0.42;
                        spin -= v.x / h * 20.0;
                    }
                    Met::Ground(l, at) => {
                        let hard = ((v.y / h - 5.5) / 15.0).clamp(0.0, 1.0);
                        self.stand_on(Some(l.on), at);
                        self.todo.clear();
                        let edge = l.near(at.x, TOE * h * 1.2);
                        self.todo.push_back(if l.stand { Next::Walk { x: edge, face: moves::FRONT } } else { Next::Do(Doing::SitDown) });
                        if let Some(m) = self.after.take().filter(|_| l.stand) {
                            self.todo.push_back(Next::Do(Doing::Mood(m)));
                        }
                        self.todo.push_back(Next::Do(if l.stand { Doing::Stand { hobby: None, secs: 2.5 } } else { Doing::Sit { secs: 60.0 } }));
                        return self.begin(Doing::Land { hard }, 0.14);
                    }
                }
                // Out of every screen: back at the nearest one.
                if let Some(s) = self.world.screen(self.rel)
                    && self.rel.y > s.all.y1 + 3.0 * h
                {
                    self.rel = p(self.rel.x.clamp(s.all.x0 + h, s.all.x1 - h), s.all.y0);
                    v = P::default();
                }
                self.doing = Doing::Fall { v, tilt, spin };
            }
            Doing::Land { hard } if self.t >= moves::landed_secs(hard) => self.next(ctx),
            Doing::SitDown if self.t >= moves::DOWN => self.next(ctx),
            Doing::GetUp if self.t >= moves::UP => self.next(ctx),
            Doing::Push { pane, dir, by, start, edge, off, .. } | Doing::Pull { pane, dir, by, start, edge, off } => {
                let prank = self.doing.pranks();
                let Some(q) = self.world.pane(pane).copied() else {
                    self.sway.1 -= dir * 12.0;
                    self.todo.clear();
                    return self.begin(Doing::Stand { hobby: None, secs: 3.0 }, 0.3);
                };
                let gone = moves::pushed((self.t - PUSH_IN).max(0.0));
                let x = (start + dir * gone.min(by) * h).round();
                // Somebody else moves it, or it does not let itself be moved.
                let fights = (q.r.x0 - x).abs() > 0.35 * h || !q.moves || prank && self.busy == Some(pane) || !(self.pushes && !prank || self.teases && prank);
                if self.t > PUSH_IN && !fights {
                    self.moved.push(Moved { pane, x: x as i32 });
                }
                let at = start + edge + off + dir * gone.min(by) * h;
                self.rel.x += at - self.here().x;
                if fights && prank {
                    // (Somebody has it: it is theirs.)
                    self.lets_be(true);
                } else if fights || gone >= by && (self.t - PUSH_IN) / moves::HEAVE % 1.0 > 0.95 {
                    self.next(ctx);
                }
            }
            Doing::Held { by, mut tilt, mut swing, mut off } => {
                let Some(q) = self.pointer else { return self.drop() };
                (tilt, swing) = self.swings(ctx, by, tilt, swing, dt);
                off = off * (-dt * 16.0).exp();
                self.rel = self.hang(ctx, by, tilt, q) + off;
                self.doing = Doing::Held { by, tilt, swing, off };
            }
            Doing::Mood(m) if self.t >= moves::mood_secs(m) => self.next(ctx),
            Doing::Takes { rise, ground, .. } => {
                if rise > 0.0 {
                    self.rel.y = ground - self.aloft_at(rise, self.t) * h;
                }
                if self.t >= taken_at(rise) + if rise > 0.0 { aloft(rise) + 0.55 } else { 0.52 } {
                    self.rel.y = ground;
                    self.next(ctx);
                }
            }
            Doing::Puts { icon, to, .. } => {
                if self.t >= PUT && !self.done.contains(&Thing::Icon(icon.id)) && self.at.contains(&Thing::Icon(icon.id)) {
                    self.put.push((icon.id, to));
                    self.leaves(Thing::Icon(icon.id));
                }
                if self.t >= PUT + 0.36 {
                    self.next(ctx);
                }
            }
            Doing::Swaps { a, b } => {
                if self.t >= SWAPPED && self.at.contains(&Thing::Icon(a.id)) {
                    self.put.extend([(a.id, b.mid), (b.id, a.mid)]);
                    self.leaves(Thing::Icon(a.id));
                    self.leaves(Thing::Icon(b.id));
                }
                if self.t >= SWAPPED + 0.34 {
                    self.next(ctx);
                }
            }
            Doing::Eye => {
                let q = self.pointer.filter(|q| self.within(ctx, *q, 1.25));
                if self.t >= moves::EYES {
                    match q {
                        Some(q) => self.leaps(ctx, q),
                        None => self.begin(Doing::Stand { hobby: None, secs: 4.0 }, 0.6),
                    }
                } else if q.is_none() || self.told.is_none() && !(self.calm && self.jumps) {
                    // Gone, or somebody works with it: it looks after it for a moment.
                    self.rests_for = self.rests_for.max(20.0);
                    self.begin(Doing::Stand { hobby: None, secs: 4.0 }, 0.6);
                }
            }
            Doing::Pounce { from, air, v, aim, misses } => {
                let x = self.t - moves::OFF;
                if x < 0.0 {
                    return;
                }
                let flies = |x: f32| from + p(v.x * x, v.y * x + 0.5 * G * h * x * x);
                // It steers a little: as far as somebody can who has left the ground.
                let moved = self.grip().filter(|_| !misses).map_or(P::default(), |q| q - aim);
                let moved = moved * (1.2 * h / moved.long().max(1.2 * h));
                let at = flies(x.min(air)) + moved * smooth(x / air);
                self.stand_on(None, at);
                if x < air {
                    return;
                }
                let by = self.told.and_then(|t| t.0).unwrap_or_else(|| {
                    let roll = self.brain.dice().roll();
                    if roll < 0.7 { Held::Both } else if v.x > 0.0 { Held::HandL } else { Held::HandR }
                });
                let there = self.grip().filter(|_| !misses && self.flick.long() < 7.0 * h).map(|q| at - self.hang(ctx, by, 0.0, q)).filter(|off| off.long() < 0.45 * h);
                let Some(off) = there else {
                    self.after = Some(Mood::Missed);
                    self.done();
                    return self.falls(p(v.x, 0.0));
                };
                let secs = self.brain.dice().between(6.0, 11.0);
                self.ground = P::default();
                // Its way there goes on in the swing.
                self.begin(Doing::Hang { by, tilt: 0.0, swing: (-v.x / h * 38.0).clamp(-160.0, 160.0), off, worn: 0.0, secs }, 0.13);
            }
            Doing::Hang { by, tilt, swing, off, mut worn, secs } => {
                let Some(q) = self.grip() else { return self.lets_go(Some(Mood::Huffy)) };
                let was = self.flick;
                let before = self.ground;
                let (tilt, swing) = self.swings(ctx, by, tilt, swing, dt);
                // Every jolt costs it some of its hold, and it takes that again in a calm moment.
                let jolt = (self.ground - before).long();
                worn = worn * (-dt * 0.9).exp() + jolt * if by == Held::Both { 0.011 } else { 0.017 } + (was.long() / h - 16.0).max(0.0) * 0.6 * dt;
                let off = off * (-dt * 20.0).exp();
                self.rel = self.hang(ctx, by, tilt, q) + off;
                self.doing = Doing::Hang { by, tilt, swing, off, worn, secs };
                if worn >= 1.0 {
                    self.lets_go(Some(Mood::Huffy));
                } else if self.t > secs && tilt.abs() < 14.0 {
                    self.lets_go(Some(Mood::Proud));
                }
            }
            Doing::Comes { from, to, on, rel, l } => {
                let x = ((came_at(self.t) - moves::PREP) / l.air).clamp(0.0, 1.0);
                self.big = (from.hip / h).powf(1.0 - smooth(x / 0.94));
                let corner = self.corner(on);
                if self.on.is_none() && x > 0.0 {
                    // It comes down where that is then.
                    let to = corner.map_or(to, |c| to + (c + rel - to) * smooth(x));
                    self.rel = arc(from.at, to, OVER * h, x);
                }
                if x >= 1.0 && self.on.is_none() {
                    let Some(corner) = corner else { return self.falls(p((to.x - from.at.x) / l.air * 0.5, 0.0)) };
                    self.stand_on(Some(on), corner + rel);
                    if self.ledge().is_none() {
                        return self.falls(p((to.x - from.at.x) / l.air * 0.5, 0.0));
                    }
                }
                if self.t >= came(l.air) + moves::LAND {
                    self.todo.push_back(Next::Do(Doing::Stand { hobby: None, secs: 2.5 }));
                    self.next(ctx);
                }
            }
            Doing::Returns { from, to, l } => {
                let x = ((self.t - moves::PREP) / l.air).clamp(0.0, 1.0);
                self.big = (to.hip / h).powf(smooth((x - 0.04) / 0.96));
                self.rel = if x > 0.0 { arc(from, to.at, OVER * h, x) } else { from };
            }
            Doing::Home { from, to } => {
                let x = (self.t / HOME).min(1.0);
                self.rel = from + (to - from) * Ease::InOut.at(x) + p(0.0, -4.0 * x * (1.0 - x) * 0.9 * h);
                self.shown = 1.0 - smooth((x - 0.55) / 0.45);
                self.gone = x >= 1.0;
            }
            _ => {}
        }
    }

    fn show(&mut self, player: &mut Player, dt: f32) {
        let h = self.size.hip;
        let base = self.here();
        // Its own space goes with it: tail and ears feel the way it goes. (Put somewhere else at once, they do not.)
        let gone = base - self.base;
        if gone.long() < 2.0 * h {
            player.carry(vec3(gone.x, gone.y, 0.0) * (player.rig.unit / (h * self.big)));
        }
        self.base = base;
        // The pointer, for whoever looks at it.
        let near = self.still < 3.5 && self.near_pointer(7.0);
        self.attention += (f32::from(near) - self.attention) * (1.0 - (-dt * 5.0).exp());
        // What it has in its hands is where they are, as they go over from one to the next.
        self.held.clear();
        for (k, t) in self.doing.holds(self.t).into_iter().enumerate() {
            let (Some(Thing::Icon(id)), Some(mut at)) = (t, self.icon_of(&player.ctx, &self.doing, self.t)[k]) else { continue };
            if let Some(w) = self.was
                && w.doing.holds(w.t).contains(&t)
                && let Some(was) = self.icon_of(&player.ctx, &w.doing, w.t)[0]
            {
                at = was.lerp(at, smooth(w.blend / w.len));
            }
            self.held.push((id, self.base - p(at.x, at.y) * h));
        }
        self.put.extend(self.held.iter().copied());
        let mut now = self.frame_of(&player.ctx, &self.doing, self.t);
        if let Some(w) = self.was {
            let was = self.frame_of(&player.ctx, &w.doing, w.t);
            let x = w.blend / w.len;
            let mut m = was.clone().mix(now.clone(), smooth(x));
            m.feet = now.feet;
            moves::restep(&was, &mut m, x);
            now = m;
        }
        if let Some(q) = self.pointer {
            player.ctx.pointer = self.stage(q, 2.2);
        }
        player.ctx.attention = self.attention;
        if matches!(self.doing, Doing::Sit { .. } | Doing::Stand { .. }) || self.feels && self.on.is_some() && !matches!(self.doing, Doing::Sleep { .. }) {
            let (at, head) = (now.look.at, now.look.head);
            toward_pointer(&player.ctx, &mut now, at, head.min(0.6));
        }
        let feet = !self.doing.sits() && self.on.is_some();
        // The ground pulled to the right throws it to the left.
        moves::balance(&mut now, self.sway.0, self.clock, feet);
        now.skin.opacity *= self.shown;
        if matches!(self.doing, Doing::Home { .. }) {
            now.root.size = -0.75 * (1.0 - self.shown);
        }
        player.advance_with(dt, |_| now);
        self.feels = player.touch.awake();
    }
    /// How plainly it stands on something: its shadow on it.
    pub fn grounded(&self) -> f32 {
        let k = |d: &Doing, t: f32| match d {
            Doing::Fall { .. } | Doing::Held { .. } | Doing::Hang { .. } | Doing::Home { .. } => 0.0,
            // (As plain as in the window it comes from or goes to.)
            Doing::Comes { l, .. } | Doing::Returns { l, .. } => {
                let x = if matches!(d, Doing::Comes { .. }) { came_at(t) } else { t } - moves::PREP;
                1.0 - smooth(x / 0.08) * (1.0 - smooth((x - l.air + 0.06) / 0.06))
            }
            Doing::Pounce { .. } => 1.0 - smooth((t - moves::OFF) / 0.08),
            Doing::Takes { rise, .. } if *rise > 0.0 => 1.0 - smooth((t - moves::OFF) / 0.08) * (1.0 - smooth((t - moves::OFF - 2.0 * aloft(*rise) + 0.06) / 0.06)),
            Doing::Jump { l, .. } => {
                let x = t - moves::PREP;
                1.0 - smooth(x / 0.08) * (1.0 - smooth((x - l.air + 0.06) / 0.06))
            }
            d if d.sits() => 0.22,
            _ => 1.0,
        };
        let now = k(&self.doing, self.t);
        self.was.map_or(now, |w| k(&w.doing, w.t) + (now - k(&w.doing, w.t)) * smooth(w.blend / w.len)) * self.shown
    }
}
/// How far this place is from the outline of one of its limbs: below 0 on it.
pub(crate) fn off_limb((a, b, wide): (P, P, f32), at: P) -> f32 {
    let d = b - a;
    let k = (((at - a).x * d.x + (at - a).y * d.y) / (d.x * d.x + d.y * d.y).max(1.0)).clamp(0.0, 1.0);
    (at - (a + d * k)).long() - wide
}
/// How far it can be pulled before it is picked up, hip heights.
const PULL: f32 = 0.42;
/// How long it goes up for something `rise` hip heights over its reach; and when it has it.
fn aloft(rise: f32) -> f32 {
    (2.0 * rise.max(0.0) / G).sqrt()
}
fn taken_at(rise: f32) -> f32 {
    if rise > 0.0 { moves::OFF + aloft(rise) } else { 0.50 }
}
/// It lets go of what it puts down after so long; and has two of them in its hands from here to there.
const PUT: f32 = 0.62;
const SWAP_AT: f32 = 0.55;
const SWAPPED: f32 = 1.75;
/// Seconds until its hands are on the window; and for the way home.
const PUSH_IN: f32 = 0.55;
const HOME: f32 = 0.75;
/// Its picture out here comes over the window's, and goes from it, in so many seconds: the window's is finer.
pub const FADES: f32 = 0.07;
/// So long it stays down in its crouch as it comes out: its picture is there, and the window has let go of it by then.
const STAYS_DOWN: f32 = FADES + 0.09;
/// How high a leap out of the window or into it goes over both its ends, hip heights.
const OVER: f32 = 1.5;
/// Down in the window it comes to rest in so many seconds.
const AT_REST: f32 = 0.3;
/// Home, its tail still swings from the way; the window has it once that is over, as the one there has not swung.
const CALMS: f32 = 0.9;
/// The leap's own time as it comes out, `t` seconds after it was drawn first; and when it is down.
fn came_at(t: f32) -> f32 {
    moves::DOWN_AT + (t - STAYS_DOWN).max(0.0)
}
fn came(air: f32) -> f32 {
    STAYS_DOWN + moves::PREP - moves::DOWN_AT + air
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_character::glam::Quat;
    use orbiters_character::made_up::{Build, character};
    use orbiters_character::mesh::Model;
    use orbiters_character::rig::Rig;
    use std::sync::Arc;

    const DT: f32 = 1.0 / 60.0;
    fn player(b: Build) -> Player {
        let c = character(b);
        let (rig, skel) = Rig::new(&c).unwrap();
        let model = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
        let mut p = Player::new(&c, Arc::new(rig), skel, model.binds, &orbiters_character::acts::ACTS[0]);
        p.take_skin(&model.vertices);
        p
    }
    fn desk() -> World {
        World {
            screens: vec![Screen { id: 1, all: r(0.0, 0.0, 1600.0, 900.0), scale: 1.0 }],
            bars: vec![Bar { id: 9, r: r(0.0, 852.0, 1600.0, 900.0) }],
            panes: vec![Pane { id: 1, r: r(860.0, 470.0, 1290.0, 800.0), moves: true }, Pane { id: 2, r: r(180.0, 330.0, 640.0, 760.0), moves: true }],
        }
    }
    struct Try {
        b: Buddy,
        p: Player,
        w: World,
    }
    impl Try {
        /// Standing on whatever is under `x`.
        fn at(x: f32, y: f32) -> Self {
            let p = player(Build::HUMAN);
            let mut b = Buddy::new(3, Size::new(80.0, p.rig.body.top), super::p(x, y), P::default());
            b.stays = true;
            let mut t = Self { b, p, w: desk() };
            t.go(3.0);
            t.b.at_once(Plan::Stand { hobby: None, secs: 500.0 });
            t.go(1.0);
            t
        }
        fn step(&mut self) {
            self.b.sees(self.w.clone());
            self.b.pointer(self.b.pointer, DT);
            self.b.tick(&mut self.p, DT);
            for m in std::mem::take(&mut self.b.moved) {
                let q = self.w.panes.iter_mut().find(|q| q.id == m.pane).expect("a window that is there");
                assert!(q.moves, "one that may be moved");
                q.r = q.r.moved(m.x as f32 - q.r.x0, 0.0);
            }
            assert!(self.b.base().x.is_finite() && self.b.base().y.is_finite());
            assert!(self.p.palette().all(|m| m.is_finite()));
        }
        fn go(&mut self, secs: f32) {
            for _ in 0..(secs / DT) as usize {
                self.step();
            }
        }
        fn pane(&mut self, id: u64) -> &mut Pane {
            self.w.panes.iter_mut().find(|q| q.id == id).unwrap()
        }
        fn push(&mut self, left: bool, by: f32) {
            let side = *self.w.sides(self.b.size).iter().find(|d| d.pane == 1 && d.left == left).unwrap();
            self.b.at_once(Plan::Push { side, by });
        }
    }

    /// Icons where it gets to them from the taskbar.
    fn some_icons() -> Icons {
        let cell = p(76.0, 100.0);
        Icons { all: (0..6).map(|k| Icon { id: 100 + k, mid: p(1340.0 + (k % 2) as f32 * cell.x, 520.0 + (k / 2) as f32 * cell.y), half: 24.0 }).collect(), cell }
    }
    /// Beside [`Try`]: what it asks for is done, and written down.
    struct Teases {
        t: Try,
        icons: Icons,
        begun: Vec<Thing>,
        done: Vec<Thing>,
        theirs: Vec<Thing>,
        drops: Vec<Thing>,
    }
    impl Teases {
        /// On its way to a prank of this kind, and which one that is.
        fn at(kind: usize) -> (Self, Prank) {
            let mut t = Try::at(560.0, 0.0);
            t.b.teases = true;
            let mut s = Self { t, icons: some_icons(), begun: vec![], done: vec![], theirs: vec![], drops: vec![] };
            let b = &s.t.b;
            let reach = Reach { shoulders: s.t.p.ctx.body.shoulders, arm: s.t.p.ctx.body.arm, ahead: tricks::ahead(&s.t.p.ctx, 0.3) };
            let here = b.ledge().expect("it stands");
            let sight = Sight { world: &b.world, ledges: &b.ledges, sides: &b.sides, here, x: b.base.x, size: b.size, busy: None, icons: &s.icons, out: &[], reach };
            let (_, jumps, prank) = (1..900).filter_map(|seed| sight.choose(&mut crate::brain::Dice::new(seed), None)).find(|c| c.0 == kind).unwrap_or_else(|| panic!("none of kind {kind} here"));
            s.t.b.at_once(Plan::Prank { jumps, prank });
            (s, prank)
        }
        fn where_is(&self, t: Thing) -> P {
            match t {
                Thing::Pane(id) => { let q = self.t.w.pane(id).unwrap().r; p(q.x0, q.y0) }
                Thing::Icon(id) => self.icons.all.iter().find(|i| i.id == id).unwrap().mid,
            }
        }
        fn step(&mut self) {
            self.begun.extend(self.t.b.begins.drain(..).map(|q| q.0));
            self.t.b.kept = true;
            let panes = self.t.w.clone();
            self.t.step();
            let (b, h) = (&mut self.t.b, 80.0);
            for (id, at) in b.put.drain(..) {
                let i = self.icons.all.iter_mut().find(|i| i.id == id).unwrap();
                let far = (at - i.mid).long();
                assert!(self.begun.contains(&Thing::Icon(id)), "written down before it moves");
                assert!(far < 0.45 * h, "it jumps {far} pixels, {}", b.doing.name());
                // It is in its hands, or as good as that.
                assert!((at - (b.base - p(0.0, 1.2 * h))).long() < 2.3 * h, "nobody is at it, {}", b.doing.name());
                assert!(prank::seen(&self.t.w, at, at, i.half), "its hands look empty at {at:?}, {}", b.doing.name());
                i.mid = at;
            }
            for (was, is) in panes.panes.iter().zip(&self.t.w.panes).filter(|(a, b)| a != b) {
                assert!(self.begun.contains(&Thing::Pane(is.id)));
                assert!((is.r.x0 - was.r.x0).abs() < 0.2 * h);
                assert!((is.r.x0 - b.base.x).abs().min((is.r.x1 - b.base.x).abs()) < 1.2 * h, "nobody is at it");
            }
            self.done.append(&mut b.done);
            self.theirs.append(&mut b.theirs);
            self.drops.append(&mut b.drops);
        }
        fn until(&mut self, what: &str, is: impl Fn(&Buddy) -> bool) {
            for _ in 0..60 * 60 {
                self.step();
                if is(&self.t.b) {
                    return;
                }
            }
            panic!("never {what}: {}", self.t.b.doing.name());
        }
    }

    /// Each of them from its first step to how it looks after: what it moves is where it was to go, and nothing else has moved.
    #[test]
    fn it_puts_things_elsewhere() {
        for kind in 0..4 {
            let (mut s, prank) = Teases::at(kind);
            let (panes, icons) = (s.t.w.clone(), s.icons.clone());
            let was: Vec<P> = prank.things().iter().map(|t| s.where_is(*t)).collect();
            s.until("done", |b| matches!(b.doing, Doing::Mood(Mood::Proud | Mood::Caught)));
            for _ in 0..200 {
                s.step();
            }
            let now: Vec<P> = prank.things().iter().map(|t| s.where_is(*t)).collect();
            let near = |a: P, b: P| (a - b).long() < 1.5;
            match prank {
                Prank::Pull { side, by, .. } => assert!(near(now[0], was[0] + p(if side.left { -by } else { by }, 0.0)), "{was:?} {now:?} {by}"),
                Prank::Nudge { side, by } => assert!(near(now[0], was[0] + p(if side.left { by } else { -by }, 0.0)), "{was:?} {now:?} {by}"),
                Prank::Carry { to, .. } => assert!(near(now[0], to), "{now:?} {to:?}"),
                Prank::Swap { .. } => assert!(near(now[0], was[1]) && near(now[1], was[0]), "{was:?} {now:?}"),
            }
            let (mut done, mut things) = (s.done.clone(), prank.things());
            let id = |t: &Thing| match t { Thing::Pane(k) | Thing::Icon(k) => *k };
            (done.sort_by_key(id), things.sort_by_key(id));
            assert_eq!(done, things);
            assert!(s.theirs.is_empty() && s.drops.is_empty());
            for (a, b) in panes.panes.iter().zip(&s.t.w.panes).filter(|(a, _)| !prank.things().contains(&Thing::Pane(a.id))) {
                assert_eq!(a, b);
            }
            for (a, b) in icons.all.iter().zip(&s.icons.all).filter(|(a, _)| !prank.things().contains(&Thing::Icon(a.id))) {
                assert_eq!(a, b);
            }
        }
    }
    /// The person takes what it holds: it is theirs at once, and stays where they have it. A click elsewhere: it was seen, and lets go.
    #[test]
    fn somebody_is_quicker_or_sees_it() {
        for kind in 0..4 {
            for taken in [true, false] {
                let (mut s, prank) = Teases::at(kind);
                s.until("at it", |b| b.doing.holds(b.t)[0].is_some() && b.t > PUSH_IN + 0.4 && !matches!(b.doing, Doing::Takes { .. }));
                let held = s.t.b.held.first().map(|q| q.1);
                let thing = s.t.b.doing.holds(s.t.b.t)[0].unwrap();
                let on = match thing {
                    Thing::Pane(id) => { let q = s.t.w.pane(id).unwrap().r; p(0.5 * (q.x0 + q.x1), 0.5 * (q.y0 + q.y1)) },
                    Thing::Icon(_) => held.unwrap(),
                };
                s.t.b.pointer(Some(if taken { on } else { p(1500.0, 60.0) }), DT);
                s.t.b.down = true;
                s.step();
                assert_eq!(s.t.b.doing.name(), if taken { "startled" } else { "caught" }, "{prank:?}");
                assert_eq!(s.theirs.contains(&thing), taken);
                let (panes, icons) = (s.t.w.clone(), s.icons.clone());
                s.t.b.down = false;
                for _ in 0..240 {
                    s.step();
                }
                assert_eq!((s.t.w, s.icons), (panes, icons), "it has let go");
                assert!(!taken || !s.done.contains(&thing) && !s.drops.contains(&thing), "theirs is not put anywhere");
                // An icon that is nowhere yet goes back; a window stays where it was let go of, until everything is put back.
                assert!(taken || if matches!(thing, Thing::Icon(_)) { s.drops.contains(&thing) } else { s.done.contains(&thing) });
            }
        }
    }
    /// A window comes before what it carries, before its way or before where it goes: it lets go, and the icon goes back. Before it had it,
    /// it does not even take it.
    #[test]
    fn no_icon_goes_behind_a_window() {
        for kind in [2, 3] {
            for wait in [None, Some(0.0), Some(0.6), Some(1.0), Some(1.5)] {
                let (mut s, prank) = Teases::at(kind);
                let (icon, over) = match prank {
                    Prank::Carry { icon, to, .. } => (icon, to),
                    Prank::Swap { a, b, .. } => (a, (a.mid + b.mid) * 0.5),
                    _ => unreachable!(),
                };
                if let Some(wait) = wait {
                    s.until("at it", |b| b.doing.pranks());
                    for _ in 0..(wait / DT) as usize {
                        s.step();
                    }
                }
                s.t.w.panes.push(Pane { id: 77, r: r(over.x - 30.0, over.y - 30.0, over.x + 30.0, over.y + 30.0), moves: false });
                let had = s.t.b.doing.holds(s.t.b.t)[0].is_some();
                let icons = s.icons.clone();
                for _ in 0..60 * 20 {
                    s.step();
                }
                assert_eq!(s.icons, icons, "{prank:?} after {wait:?}");
                assert!(!s.t.b.pranks());
                assert_eq!(s.drops.contains(&Thing::Icon(icon.id)), had, "{prank:?} after {wait:?}: {:?} {:?}", s.done, s.drops);
            }
        }
    }
    /// Switched off, a call begins, or a game: from that moment on it moves nothing.
    #[test]
    fn it_lets_go_when_it_is_to() {
        for kind in 0..4 {
            for wait in [0.05, 0.4, 0.8, 1.2] {
                let (mut s, prank) = Teases::at(kind);
                s.until("at it", |b| b.doing.pranks());
                for _ in 0..(wait / DT) as usize {
                    s.step();
                }
                s.t.b.may_tease(false, true);
                s.drops.append(&mut s.t.b.drops);
                let (panes, icons) = (s.t.w.clone(), s.icons.clone());
                for _ in 0..300 {
                    s.step();
                }
                assert_eq!((&s.t.w, &s.icons), (&panes, &icons), "{prank:?} after {wait}");
                assert!(s.t.b.on().is_some() && !s.t.b.pranks());
                for t in prank.things() {
                    assert!(s.done.contains(&t) != s.drops.contains(&t), "one or the other: {t:?} {:?} {:?}", s.done, s.drops);
                }
            }
        }
    }
    /// The first one comes while the person still looks, the next ones after some minutes, each time after another while. What cannot be
    /// written down, or with a button down, is not begun.
    #[test]
    fn how_often_it_feels_like_it() {
        let mut t = Try::at(560.0, 0.0);
        (t.b.stays, t.b.jumps) = (false, false);
        let mut waits = vec![];
        let next = |t: &mut Try| {
            t.b.at_once(Plan::Stand { hobby: None, secs: 5000.0 });
            let mut n = 0;
            while !std::mem::take(&mut t.b.looks) {
                t.step();
                n += 1;
                assert!(n < 60 * 700, "never");
            }
            n as f32 * DT
        };
        t.b.may_tease(true, false);
        assert!(next(&mut t) < 25.0);
        for _ in 0..4 {
            t.b.did = true;
            // (It has just done one.)
            t.step();
            waits.push(next(&mut t));
        }
        assert!(waits.iter().all(|w| (110.0..380.0).contains(w)) && waits.windows(2).all(|w| (w[0] - w[1]).abs() > 1.0), "{waits:?}");
        for (kept, down) in [(false, false), (true, true)] {
            let (mut s, _) = Teases::at(1);
            for _ in 0..60 * 30 {
                s.t.b.begins.clear();
                (s.t.b.kept, s.t.b.down) = (kept, down);
                s.t.step();
                assert!(!s.t.b.doing.pranks());
            }
            assert!(!s.t.b.pranks(), "it has thought better of it");
        }
    }

    #[test]
    fn it_lands_on_what_is_under_it() {
        assert_eq!(Try::at(400.0, 0.0).b.on(), Some(On::Pane(2)));
        assert_eq!(Try::at(750.0, 0.0).b.on(), Some(On::Bar(9)));
    }
    /// The pointer so many hip heights over it, and it is let after it.
    fn after_the_pointer(b: Build, by: Held, misses: bool) -> Try {
        let mut t = Try::at(750.0, 0.0);
        t.p = player(b);
        t.b.resize(Size::new(80.0, t.p.rig.body.top));
        t.go(0.5);
        let up = t.p.rig.body.shoulders + t.p.rig.body.arm + 1.1;
        t.b.pointer = Some(t.b.base() + super::p(40.0, -80.0 * up));
        t.b.pounce(Some(by), misses);
        t
    }
    /// Its hands, on the desktop.
    fn hands(t: &Try) -> [P; 2] {
        use orbiters_character::rig::Part::{HandL, HandR};
        [HandL, HandR].map(|k| {
            let v = t.p.rig.part(&t.p.skel, k).0 / t.p.rig.unit;
            t.b.base() - super::p(v.x, v.y) * t.b.size.hip
        })
    }
    /// Whatever body it has, its hands are where the arrow is, however it swings; and every click is somebody else's meanwhile.
    #[test]
    fn its_hands_are_on_the_pointer() {
        for (b, by) in [(Build::HUMAN, Held::Both), (Build::SMALL, Held::Both), (Build::DIGITIGRADE, Held::Both), (Build::HUMAN, Held::HandL), (Build::HUMAN, Held::HandR)] {
            let mut t = after_the_pointer(b, by, false);
            t.go(4.2);
            assert_eq!(t.b.doing.name(), "hangs");
            assert!(t.b.hangs());
            for k in 0..150 {
                // Slowly to and fro: it swings, and holds on.
                let q = t.b.pointer.unwrap();
                t.b.pointer(Some(q + super::p(2.0 * (k as f32 * 0.08).cos(), 0.0)), DT);
                t.b.tick(&mut t.p, DT);
                let grip = t.b.grip().unwrap();
                let far = hands(&t).map(|h| (h - grip).long() / t.b.size.hip);
                let off = match by {
                    Held::HandL => far[0],
                    Held::HandR => far[1],
                    _ => far[0].max(far[1]),
                };
                assert!(off < 0.30, "{by:?}: {off} hip heights beside it at {k}");
            }
        }
    }
    #[test]
    fn it_drops_by_itself_and_not_again_soon() {
        let mut t = after_the_pointer(Build::HUMAN, Held::Both, false);
        t.go(4.2);
        assert!(t.b.hangs());
        t.go(16.0);
        assert!(!t.b.hangs() && t.b.on().is_some());
        // The pointer rests there still, and it may jump: not for some minutes.
        (t.b.jumps, t.b.calm) = (true, true);
        for _ in 0..(120.0 / DT) as usize {
            t.step();
            assert!(!matches!(t.b.doing, Doing::Eye) && !t.b.hangs());
        }
    }
    #[test]
    fn shaken_it_loses_its_hold() {
        let mut t = after_the_pointer(Build::HUMAN, Held::Both, false);
        t.go(4.2);
        let at = t.b.pointer.unwrap();
        for k in 0..90 {
            t.b.pointer(Some(at + super::p(70.0 * (k as f32 * DT * 4.0 * std::f32::consts::TAU).sin(), 0.0)), DT);
            t.b.tick(&mut t.p, DT);
        }
        assert!(!t.b.hangs());
        t.go(2.5);
        assert_eq!(t.b.doing.name(), "huffy");
    }
    #[test]
    fn it_misses_now_and_then() {
        let mut t = after_the_pointer(Build::HUMAN, Held::Both, true);
        for _ in 0..(4.0 / DT) as usize {
            t.step();
            assert_ne!(t.b.doing.name(), "hangs");
        }
        t.go(1.0);
        assert!(t.b.on().is_some());
    }
    /// Only where the pointer rests over it, is let, and nobody uses it.
    #[test]
    fn it_leaves_a_pointer_that_is_used() {
        let eyes = |jumps: bool, calm: bool, up: f32| {
            let mut t = Try::at(750.0, 0.0);
            (t.b.jumps, t.b.calm, t.b.rests_for) = (jumps, calm, 0.0);
            t.b.pointer = Some(t.b.base() + super::p(20.0, -80.0 * up));
            (0..(4.0 / DT) as usize).any(|_| {
                t.step();
                matches!(t.b.doing, Doing::Eye)
            })
        };
        assert!(eyes(true, true, 3.6));
        assert!(!eyes(false, true, 3.6), "switched off");
        assert!(!eyes(true, false, 3.6), "somebody types");
        assert!(!eyes(true, true, 1.0), "beside it");
        assert!(!eyes(true, true, 7.5), "too high");
    }
    #[test]
    fn it_rides_a_window_and_falls_when_that_is_gone() {
        let mut t = Try::at(400.0, 0.0);
        let before = t.b.base();
        for _ in 0..60 {
            let q = t.pane(2);
            q.r = q.r.moved(1.0, 0.5);
            t.step();
        }
        let d = t.b.base() - before;
        assert_eq!(t.b.on(), Some(On::Pane(2)));
        assert!((d.x - 60.0).abs() < 2.0 && (d.y - 30.0).abs() < 2.0, "{d:?}");
        t.w.panes.retain(|q| q.id != 2);
        let at = t.b.base();
        t.step();
        assert!((t.b.base() - at).long() < 5.0, "it falls from where it was: {:?}", t.b.base());
        t.go(0.2);
        assert_eq!(t.b.on(), None);
        t.go(3.0);
        assert_eq!(t.b.on(), Some(On::Bar(9)));
    }
    /// A game begins: the desktop is its taskbar and nothing else. From a window it comes down to it; what sits or stands on the taskbar
    /// stays as it is, though that has another name now; what it pushed or leaned on, it lets go of. And back, once the game is over.
    #[test]
    fn beside_a_game_it_is_on_the_taskbar() {
        let begins = |t: &mut Try| {
            t.w.panes.clear();
            t.w.bars[0].id = 77;
        };
        let mut t = Try::at(400.0, 0.0);
        begins(&mut t);
        let mut before = t.b.base();
        for _ in 0..240 {
            t.step();
            assert!((t.b.base() - before).long() < 60.0, "it goes there, at no moment it jumps: {before:?} {:?}", t.b.base());
            before = t.b.base();
        }
        assert_eq!((t.b.on(), t.b.base().y), (Some(On::Bar(77)), 852.0));
        for plan in [Plan::Stand { hobby: None, secs: 500.0 }, Plan::Sit { secs: 500.0 }] {
            let mut t = Try::at(750.0, 0.0);
            t.b.at_once(plan);
            t.go(4.0);
            let (at, does) = (t.b.base(), t.b.doing.name());
            begins(&mut t);
            t.go(1.0);
            assert_eq!((t.b.on(), t.b.base(), t.b.doing.name()), (Some(On::Bar(77)), at, does));
            t.w = desk();
            t.go(1.0);
            assert_eq!((t.b.on(), t.b.base(), t.b.doing.name()), (Some(On::Bar(9)), at, does));
        }
        let mut t = Try::at(750.0, 0.0);
        t.b.pushes = true;
        t.push(true, 300.0);
        let from = t.pane(1).r.x0;
        while t.pane(1).r.x0 < from + 10.0 {
            t.step();
            assert!(t.b.clock < 60.0, "it began");
        }
        begins(&mut t);
        t.b.pushes = false;
        for _ in 0..180 {
            t.b.sees(t.w.clone());
            t.b.tick(&mut t.p, DT);
            assert!(t.b.moved.is_empty());
        }
        assert_eq!(t.b.on(), Some(On::Bar(77)));
    }
    #[test]
    fn a_window_pulled_away_leaves_it_behind() {
        let (mut t, mut left) = (Try::at(400.0, 0.0), false);
        for _ in 0..12 {
            let q = t.pane(2);
            q.r = q.r.moved(90.0, 0.0);
            t.step();
            left |= t.b.on().is_none();
        }
        assert!(left);
        t.go(3.0);
        assert!(t.b.on().is_some());
    }
    #[test]
    fn it_leans_on_either_side_and_not_on_nothing() {
        for left in [true, false] {
            for gone in [super::p(0.0, -400.0), super::p(300.0, 0.0)] {
                let mut t = Try::at(750.0, 0.0);
                *t.pane(1) = Pane { id: 1, r: r(860.0, 470.0, 1200.0, 800.0), moves: true };
                t.step();
                let mut side = *t.w.sides(t.b.size).iter().find(|d| d.pane == 1 && d.left == left).unwrap();
                side.x += moves::beside(&t.p.ctx, left) * t.b.size.hip;
                t.b.at_once(Plan::Lean { side, secs: 500.0 });
                t.go(9.0);
                assert!(matches!(t.b.doing, Doing::Lean { .. }), "left {left}: {:?}", t.b.doing);
                assert_eq!(t.b.base().x > 1200.0, !left);
                let q = t.pane(1);
                q.r = q.r.moved(gone.x, gone.y);
                t.go(1.0);
                assert!(!matches!(t.b.doing, Doing::Lean { .. }), "left {left}, moved by {gone:?}");
            }
        }
    }
    #[test]
    fn it_pushes_only_what_it_may_and_only_when_it_may() {
        // Not switched on.
        let mut t = Try::at(750.0, 0.0);
        let was = t.w.clone();
        t.push(true, 60.0);
        t.go(8.0);
        assert_eq!(t.w, was);
        // Switched on: some pixels, the same size, the same height.
        t.b.pushes = true;
        t.push(true, 60.0);
        t.go(12.0);
        let (a, b) = (was.panes[0].r, t.w.panes[0].r);
        assert!((b.x0 - a.x0 - 60.0).abs() <= 1.0, "{b:?}");
        assert_eq!((a.w(), a.h(), a.y0), (b.w(), b.h(), b.y0));
        assert_eq!(was.panes[1], t.w.panes[1]);
        // Switched off in the middle of it: it stops.
        t.push(true, 200.0);
        let from = t.pane(1).r.x0;
        while t.pane(1).r.x0 < from + 20.0 {
            t.step();
            assert!(t.b.clock < 120.0, "it began");
        }
        t.b.pushes = false;
        t.step();
        let stopped = t.pane(1).r;
        t.go(6.0);
        assert_eq!(t.pane(1).r, stopped);
    }
    #[test]
    fn it_lets_go_of_a_window_somebody_else_moves() {
        let mut t = Try::at(750.0, 0.0);
        t.b.pushes = true;
        t.push(true, 300.0);
        let from = t.pane(1).r.x0;
        while t.pane(1).r.x0 < from + 10.0 {
            t.step();
            assert!(t.b.clock < 60.0, "it began");
        }
        let q = t.pane(1);
        q.r = q.r.moved(140.0, 0.0);
        let there = q.r;
        t.go(5.0);
        assert_eq!(t.pane(1).r, there);
    }
    #[test]
    fn picked_up_and_thrown_it_comes_down_on_a_screen() {
        for (x, y) in [(9000.0, -4000.0), (-9000.0, 500.0), (0.0, 6000.0), (40.0, 30.0)] {
            let mut t = Try::at(750.0, 0.0);
            let at = t.b.base() - p(0.0, 1.5 * t.b.size.hip);
            t.b.press(&mut t.p, at);
            for k in 0..30 {
                t.b.pointer(Some(at + p(x, y) * (k as f32 * DT * 0.5)), DT);
                t.step();
            }
            assert!(t.b.holds());
            t.b.release(&mut t.p);
            t.b.pointer(None, DT);
            t.go(8.0);
            let b = t.b.base();
            assert!(t.b.on().is_some() && b.x >= 0.0 && b.x <= 1600.0 && b.y >= 0.0 && b.y <= 900.0, "{x} {y}: {b:?} {:?}", t.b.doing);
        }
    }
    /// One leap: where the window let it go, as large as it was there, then smaller and smaller until it stands somewhere at its own
    /// size; and all that backwards, until the window has it.
    #[test]
    fn it_leaves_the_window_and_comes_back_in_one_leap() {
        for (build, at) in [(Build::HUMAN, super::p(330.0, 740.0)), (Build::SMALL, super::p(1500.0, 300.0)), (Build::DIGITIGRADE, super::p(20.0, 860.0))] {
            let p = player(build);
            let (z, home) = (Size::new(80.0, p.rig.body.top), Place { at, hip: 300.0 });
            let mut t = Try { b: Buddy::from_home(3, z, desk(), home, true), p, w: desk() };
            t.b.stays = true;
            assert_eq!((t.b.shown, t.b.base(), t.b.drawn().hip), (1.0, at, 300.0));
            // Nothing leaps from one picture to the next: no farther than a leap goes, no more than so much smaller.
            let steps = |t: &mut Try, until: &dyn Fn(&Buddy) -> bool, grows: bool| {
                for _ in 0..240 {
                    let (was, size) = (t.b.base(), t.b.drawn().hip);
                    t.step();
                    let (now, new) = (t.b.base(), t.b.drawn().hip);
                    assert!((now - was).long() < 0.35 * new.max(size) + 12.0, "{build:?} {:?}: {was:?} to {now:?} at {new}", t.b.doing);
                    assert!(if grows { new >= size - 0.01 && new < size * 1.12 } else { new <= size + 0.01 && new > size * 0.88 }, "{build:?}: {size} to {new}");
                    if until(&t.b) {
                        return;
                    }
                }
                panic!("{build:?} is still {:?}", t.b.doing);
            };
            steps(&mut t, &|b| !b.is_big(), false);
            assert!(t.b.on().is_some() && t.b.drawn() == z, "{:?}", t.b.doing);
            t.go(1.0);
            assert!(t.b.on().is_some());
            t.b.return_home(home);
            assert!(!t.b.is_home());
            steps(&mut t, &|b| b.is_home(), true);
            assert!((t.b.base() - at).long() < 0.5 && (t.b.drawn().hip - 300.0).abs() < 0.5);
            assert!(!t.b.gone, "until the window has it");
        }
    }
    /// The window goes elsewhere while it is on its way.
    #[test]
    fn it_finds_a_window_that_moves() {
        let mut t = Try::at(750.0, 0.0);
        t.b.return_home(Place { at: super::p(300.0, 700.0), hip: 200.0 });
        t.go(0.6);
        t.b.home_moved(Place { at: super::p(700.0, 600.0), hip: 240.0 });
        t.go(2.4);
        assert!(t.b.is_home() && (t.b.base() - super::p(700.0, 600.0)).long() < 0.5 && (t.b.drawn().hip - 240.0).abs() < 0.5);
    }
    #[test]
    fn it_goes_home_from_anything() {
        for plan in [Plan::Sit { secs: 60.0 }, Plan::Sleep { secs: 60.0 }, Plan::Walk { x: 300.0 }] {
            let mut t = Try::at(750.0, 0.0);
            t.b.at_once(plan);
            t.go(1.0);
            t.b.go_home(Some(p(200.0, 200.0)));
            t.go(1.0);
            assert!(t.b.gone && (t.b.base() - p(200.0, 200.0)).long() < 1.0);
        }
    }
    /// Twenty minutes of a desktop on which things happen all the time, for bodies of every kind.
    #[test]
    fn long_days_leave_it_on_a_screen() {
        for (seed, build) in [(1, Build::HUMAN), (2, Build::SMALL), (3, Build::DIGITIGRADE)] {
            let p = player(build);
            let mut b = Buddy::new(seed, Size::new(80.0, p.rig.body.top), super::p(700.0, 100.0), P::default());
            b.pushes = true;
            b.may_tease(true, false);
            let mut t = Try { b, p, w: desk() };
            let (mut icons, mut pranks) = (some_icons(), 0);
            let mut dice = crate::brain::Dice::new(seed);
            for k in 0..20 * 60 * 30 {
                if k % 900 == 899 {
                    let id = 1 + (dice.roll() * 2.0) as u64;
                    if dice.roll() < 0.3 {
                        t.w.panes.retain(|q| q.id != id);
                    } else if let Some(q) = t.w.panes.iter_mut().find(|q| q.id == id) {
                        q.r = q.r.moved(dice.between(-60.0, 60.0), dice.between(-60.0, 60.0));
                    } else {
                        t.w.panes.push(desk().panes[id as usize - 1]);
                    }
                }
                t.b.sees(t.w.clone());
                if std::mem::take(&mut t.b.looks) {
                    t.b.finds(&t.p.ctx, &icons);
                }
                t.b.tick(&mut t.p, 1.0 / 30.0);
                pranks += t.b.begins.drain(..).count();
                t.b.kept = true;
                for (id, at) in t.b.put.drain(..) {
                    icons.all.iter_mut().find(|i| i.id == id).unwrap().mid = at;
                }
                for of in [&mut t.b.done, &mut t.b.theirs, &mut t.b.drops] {
                    of.clear();
                }
                for m in std::mem::take(&mut t.b.moved) {
                    let q = t.w.panes.iter_mut().find(|q| q.id == m.pane).unwrap();
                    q.r = q.r.moved(m.x as f32 - q.r.x0, 0.0);
                    assert!(q.r.x0 >= -1.0 && q.r.x1 <= 1601.0, "a window stays on the screen: {:?}", q.r);
                }
                let at = t.b.base();
                assert!(at.x > -200.0 && at.x < 1800.0 && at.y < 1200.0, "{seed} at {k}: {at:?} {:?}", t.b.doing);
            }
            assert!((3..14).contains(&pranks), "{pranks} in twenty minutes");
        }
    }

    /// Made-up, with a tail, standing where it may sit down.
    fn with_a_tail(b: Build) -> Try {
        let mut t = Try::at(400.0, 0.0);
        t.p = player(b);
        t.b.resize(Size::new(80.0, t.p.rig.body.top));
        t.go(3.0);
        t
    }
    /// Every corner of its skin on the desktop.
    fn skin(t: &Try, all: &[orbiters_character::mesh::Vertex]) -> Vec<P> {
        let m: Vec<_> = t.p.palette().collect();
        let at = |v: &orbiters_character::mesh::Vertex| v.joints.iter().zip(v.weights).map(|(j, w)| m[usize::from(*j)].transform_point3(v.pos.into()) * (f32::from(w) / 65535.0)).sum::<Vec3>();
        all.iter().map(at).map(|v| t.b.base() - super::p(v.x, v.y) * (t.b.size.hip / t.p.rig.unit)).collect()
    }
    /// Nobody near, it is drawn seldom, and nobody is to see that: wherever it stood still for a moment, none of it is elsewhere all at
    /// once. Its bones had not moved by a pixel where the fur of its tail jumped by six, twice a second (1 January 2027).
    #[test]
    fn nothing_of_it_jumps_while_it_is_drawn_seldom() {
        let c = character(Build::FLUFFY);
        let (rig, skel) = Rig::new(&c).unwrap();
        let all = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap().vertices;
        for plan in [Plan::Stand { hobby: None, secs: 900.0 }, Plan::Sit { secs: 900.0 }, Plan::Sleep { secs: 900.0 }] {
            let mut t = with_a_tail(Build::FLUFFY);
            t.b.pointer = None;
            t.b.at_once(plan.clone());
            t.go(30.0);
            let (mut seen, mut gone, mut stood, mut was) = (crate::draw::Seen::default(), 0.0, 0.0, None::<Vec<P>>);
            while gone < 64.0 {
                let dt = seen.wait(t.b.rate(), 60.0);
                t.b.pointer(None, dt);
                t.b.tick(&mut t.p, dt);
                (gone, stood) = (gone + dt, stood + dt);
                if seen.differs(&t.p, t.b.drawn(), t.b.base(), t.b.grounded(), dt) {
                    let now = skin(&t, &all);
                    let far = was.iter().flat_map(|w| w.iter().zip(&now)).map(|(a, b)| (*a - *b).long()).fold(0.0, f32::max);
                    assert!(far < 1.5 || stood < 0.045, "{plan:?} after {gone:.1} s: it stood for {stood:.2} s and then jumps by {far:.1} pixels");
                    (was, stood) = (Some(now), 0.0);
                }
            }
        }
    }
    /// What it holds is drawn at every look: thirty of those a second are enough, however fast a hand goes. A leg that swings has them all.
    #[test]
    fn with_something_in_its_hands_it_is_drawn_thirty_times_a_second() {
        let fastest = |plan: Plan| {
            let mut t = with_a_tail(Build::DIGITIGRADE);
            t.b.pointer = None;
            t.b.at_once(plan);
            t.go(30.0);
            let (mut seen, mut gone, mut least) = (crate::draw::Seen::default(), 0.0, 1.0f32);
            seen.differs(&t.p, t.b.drawn(), t.b.base(), t.b.grounded(), 1.0);
            while gone < 64.0 {
                let dt = seen.wait(t.b.rate(), 60.0);
                (least, gone) = (least.min(dt), gone + dt);
                t.b.pointer(None, dt);
                t.b.tick(&mut t.p, dt);
                seen.differs(&t.p, t.b.drawn(), t.b.base(), t.b.grounded(), dt);
            }
            (1.0 / least).round()
        };
        for hobby in ["eyes-on-phone", "first-sip"] {
            assert_eq!(fastest(Plan::Stand { hobby: Some(hobby), secs: 900.0 }), 30.0, "{hobby}");
        }
        assert_eq!(fastest(Plan::Sit { secs: 900.0 }), 60.0);
    }
    /// Pictures it asks for in a minute of this with nobody near, asked as the overlay asks.
    fn drawn(b: Build, plan: Plan) -> f32 {
        let mut t = with_a_tail(b);
        t.b.pointer = None;
        t.b.at_once(plan);
        t.go(30.0);
        assert!(t.b.quiet() == 1.0 && t.b.rate().is_some(), "{:?}", t.b.doing);
        let (mut seen, mut drawn, mut gone, long) = (crate::draw::Seen::default(), 0, 0.0, 128.0);
        while gone < long {
            let dt = seen.wait(t.b.rate(), 60.0);
            t.b.pointer(None, dt);
            t.b.tick(&mut t.p, dt);
            gone += dt;
            drawn += u32::from(seen.differs(&t.p, t.b.drawn(), t.b.base(), t.b.grounded(), dt));
        }
        drawn as f32 * 60.0 / long
    }
    /// Nobody near, it is drawn seldom: a tail that swings by itself would have it drawn again and again. (It is looked at 1800 times a
    /// minute. The limits were 248, 292 and 105 when it went by its bones: what was saved by that was seen to jump.)
    #[test]
    fn a_quiet_tail_asks_for_no_pictures() {
        for (plan, most) in [(Plan::Stand { hobby: None, secs: 900.0 }, 950.0), (Plan::Sit { secs: 900.0 }, 850.0), (Plan::Sleep { secs: 900.0 }, 220.0)] {
            let n = drawn(Build::DIGITIGRADE, plan.clone());
            assert!(n < most, "{plan:?}: {n:.0} pictures a minute");
        }
    }
    /// Frames in which a tail may pass behind the legs of a body that turns round, and hip heights its tip may go in one: more is a jump.
    const PASSES: usize = 8;
    const JUMPS: f32 = 0.19;
    /// The end of what is seen of its tail, from where it begins.
    fn tip(p: &Player) -> Vec3 {
        let t = &p.rig.tails[0];
        (p.skel.world_pos(t[p.ctx.tail().unwrap().shown().min(t.len() - 1)]) - p.skel.world_pos(t[0])) / p.rig.unit
    }
    /// Some of its tail is seen in the gap between its legs.
    fn between(p: &Player) -> bool {
        use orbiters_character::rig::Part;
        let u = p.rig.unit;
        let part = |q| p.rig.part(&p.skel, q).0 / u;
        let legs = [[Part::ThighL, Part::ShinL, Part::FootL], [Part::ThighR, Part::ShinR, Part::FootR]].map(|l| l.map(part));
        let shown = (p.ctx.tail().unwrap().shown() + 1).min(p.rig.tails[0].len());
        // (Through the lens it is drawn with: what is behind the hips is nearer to the middle.)
        let (eye, hips) = (p.frame.camera.eye(), part(Part::Hips).z);
        let across = |q: Vec3| eye.x + (q.x - eye.x) * (eye.z - hips) / (eye.z - q.z);
        let x = |l: &[Vec3; 3], y: f32| {
            let (a, b) = if y > l[1].y { (l[0], l[1]) } else { (l[1], l[2]) };
            across(a + (b - a) * ((a.y - y) / (a.y - b.y).max(1e-3)).clamp(0.0, 1.0))
        };
        let crotch = legs[0][0].y.min(legs[1][0].y) - 0.12;
        p.rig.tails[0][1..shown].iter().map(|b| p.skel.world_pos(*b) / u).any(|t| {
            let (l, r) = (x(&legs[0], t.y), x(&legs[1], t.y));
            t.y < crotch && across(t) > l.min(r) + 0.03 && across(t) < l.max(r) - 0.03
        })
    }
    #[test]
    fn its_tail_is_beside_its_legs_and_on_its_seat() {
        // (Where the whole body turns or leaps up at once it may pass behind them, an eighth of a second: quicker than that it would jump.)
        let passes = |name: &str| if ["gets up", "leaps left"].contains(&name) { PASSES } else { 0 };
        type Move = Box<dyn Fn(&Ctx, f32) -> Frame>;
        let there = Vec3::new(-0.5, 1.5, 0.4);
        // (On an edge the ground is what it sits on.)
        let all: Vec<(&str, f32, Move)> = vec![
            ("stands", 52.0, Box::new(|c, t| moves::standing(c, None, t, 0.0))),
            ("stands quiet", 52.0, Box::new(|c, t| moves::standing(c, None, t, 1.0))),
            ("leans left", 12.0, Box::new(|c, t| moves::leaning(c, t, true, 0.0))),
            ("leans right", 12.0, Box::new(|c, t| moves::leaning(c, t, false, 0.0))),
            ("sits down", 1.2, Box::new(|c, t| moves::sits_down(c, t, 1.0))),
            ("sits", 64.0, Box::new(|c, t| moves::sitting(c, t, 1.0, 0.0))),
            ("sits quiet", 64.0, Box::new(|c, t| moves::sitting(c, t, 1.0, 1.0))),
            ("sits low", 32.0, Box::new(|c, t| moves::sitting(c, t, 0.3, 0.0))),
            ("sleeps", 20.0, Box::new(|c, t| moves::asleep(c, t, 1.0))),
            ("gets up", 1.0, Box::new(|c, t| moves::gets_up(c, t, 1.0))),
            ("eager", 4.0, Box::new(|c, t| moves::eager(c, t))),
            ("at home", 10.0, Box::new(|c, t| moves::at_home(c, t))),
            ("leaps", 2.0, Box::new(|c, t| moves::far_leap(0.8, 1.0).at(c, t))),
            ("leaps left", 2.0, Box::new(|c, t| moves::far_leap(0.8, -1.0).at(c, t))),
            ("falls", 2.0, Box::new(|c, t| moves::falling(c, t, (0.0, 6.0), 0.0))),
            ("lands", 2.5, Box::new(|c, t| moves::landed(c, t, 1.0))),
            ("pushes", 4.0, Box::new(|c, t| moves::pushing(c, t, 1.0, 0.8))),
            ("pulls", 4.0, Box::new(|c, t| tricks::pulling(c, t, 1.0, 0.8))),
            ("carried", 6.0, Box::new(|c, t| moves::carried(c, t, Held::Scruff, 0.0, 0.0))),
            ("hangs", 6.0, Box::new(|c, t| moves::hangs(c, t, Held::Both, 0.0, 0.0, 0.0, 0.05))),
            ("eyes it", 2.5, Box::new(move |c, t| moves::eyes_it(c, t, there))),
            ("pounces", 1.2, Box::new(move |c, t| moves::pounces(c, t, 0.6, 1.0, there))),
            ("proud", 3.0, Box::new(|c, t| moves::takes_it(c, t, Mood::Proud))),
            ("caught", 3.0, Box::new(|c, t| moves::takes_it(c, t, Mood::Caught))),
            ("takes", 1.5, Box::new(|c, t| tricks::takes(c, t, 1.0, Vec3::new(-0.6, 0.5, 0.3), 0.3, smooth(t / 0.8)))),
        ];
        let mut found = vec![];
        for b in [Build::DIGITIGRADE, Build { tail_bones: 12, tail_long: 1.5, ..Build::DIGITIGRADE }] {
            for (name, long, at) in &all {
                let mut p = player(b);
                (0..60).for_each(|_| p.advance_with(DT, |c| at(c, 0.0)));
                let (mut gap, mut low, mut step, mut last) = (vec![], f32::MAX, 0f32, None);
                for t in (0..(long / DT) as usize).map(|i| i as f32 * DT) {
                    p.advance_with(DT, |c| at(c, t));
                    step = step.max(last.replace(tip(&p)).map_or(0.0, |l: Vec3| l.distance(tip(&p))));
                    if between(&p) {
                        gap.push(t);
                    }
                    low = p.rig.tails[0].iter().map(|b| p.skel.world_pos(*b).y / p.rig.unit).fold(low, f32::min);
                }
                if gap.len() > passes(name) || low < 0.0 || step > JUMPS {
                    found.push(format!("{name}, {} bones: between its legs at {gap:.2?}, lowest {low:.2}, {step:.2} in a frame", b.tail_bones));
                }
            }
        }
        assert!(found.is_empty(), "{}", found.join("\n"));
    }
    /// On its way it passes behind them only while it turns round, and goes over without a jump.
    #[test]
    fn its_tail_goes_round_with_it() {
        let mut t = with_a_tail(Build::DIGITIGRADE);
        for x in [300.0, 520.0, 420.0, 600.0, 250.0] {
            t.b.at_once(Plan::Walk { x });
            let (mut passes, mut last) = (0, tip(&t.p));
            for i in 0..420 {
                t.step();
                let (now, yaw) = (tip(&t.p), t.p.frame.root.yaw);
                let at = format!("to {x}, after {:.2} s, turned {yaw:.0}", i as f32 * DT);
                assert!(now.distance(last) < JUMPS, "{at}: {:.2} in a frame", now.distance(last));
                last = now;
                if between(&t.p) {
                    assert!((28.0..80.0).contains(&yaw.abs()), "{at}");
                    passes += 1;
                }
            }
            assert!(passes <= PASSES, "to {x}: {passes} frames");
        }
    }
    /// Hip joint, knee and ankle of each leg as the body looks at them, hip heights from between the hips: to its own side, up, ahead.
    fn legs(p: &Player) -> [[Vec3; 3]; 2] {
        use orbiters_character::rig::Part;
        let back = Quat::from_rotation_y(-p.frame.root.yaw.to_radians());
        let at = [[Part::ThighL, Part::ShinL, Part::FootL], [Part::ThighR, Part::ShinR, Part::FootR]].map(|l| l.map(|q| back * p.rig.part(&p.skel, q).0 / p.rig.unit));
        let mid = (at[0][0] + at[1][0]) * 0.5;
        at.map(|l| l.map(|v| (v - mid) * Vec3::new((l[0].x - mid.x).signum(), 1.0, 1.0)))
    }
    /// Hip heights a knee and a foot may go in a frame, seen from the hips: a low seat has the feet go far ahead, and quickly.
    const KNEES: f32 = 0.12;
    const STEPS: f32 = 0.19;
    /// What is wrong with the legs, a frame after they were as in `was`. `eased`: it stands at ease, with a foot wherever that has it.
    fn knotted(p: &Player, was: &mut [[Vec3; 3]; 2], eased: bool) -> Option<String> {
        let now = legs(p);
        let mut wrong = None;
        for ([_, knee0, foot0], [hip, knee, foot]) in std::mem::replace(was, now).into_iter().zip(now) {
            // The knee is ahead of the line from hip to ankle, or over it.
            let line = (foot - hip).normalize_or(-Vec3::Y);
            let off = (knee - hip) - line * (knee - hip).dot(line);
            let ok = [
                (knee.distance(knee0) < KNEES, "a knee jumps"),
                (foot.distance(foot0) < STEPS, "a foot jumps"),
                (eased || (0.04..0.26).contains(&knee.x), "a knee is not on its side"),
                (eased || (0.04..0.22).contains(&foot.x), "a foot is not on its side"),
                (foot.z > -0.2 && foot.y < 0.12, "a foot is behind it or over its hips"),
                (off.z.max(off.y) > -0.02, "a knee bends back"),
            ];
            wrong = wrong.or(ok.iter().find(|o| !o.0).map(|o| format!("{}: knee {knee:.2?}, foot {foot:.2?}, before {knee0:.2?}, {foot0:.2?}", o.1)));
        }
        wrong
    }
    /// Down onto an edge, up again, and out of a fall or a leap: its legs go the way legs do.
    #[test]
    fn its_legs_stay_under_it_and_before_it() {
        type Move = Box<dyn Fn(&Ctx, f32) -> Frame>;
        let mut all: Vec<(String, f32, Move)> = vec![];
        for room in [0.12, 0.3, 0.5, 1.0, 2.0] {
            all.push((format!("gets up, {room} over the ground"), moves::UP, Box::new(move |c, t| moves::gets_up(c, t, room))));
            all.push((format!("sits down, {room} over the ground"), moves::DOWN, Box::new(move |c, t| moves::sits_down(c, t, room))));
        }
        for hard in [0.0, 0.5, 1.0] {
            all.push((format!("lands, {hard} hard"), moves::landed_secs(hard), Box::new(move |c, t| moves::landed(c, t, hard))));
        }
        for dir in [1.0, -1.0] {
            let leap = moves::far_leap(0.8, dir);
            all.push((format!("leaps {dir}"), leap.secs(), Box::new(move |c, t| leap.at(c, t))));
        }
        let large = Build { tall: 1.35, girth: 1.3, scale: 1.4, ..Build::HUMAN };
        let mut found = vec![];
        for (body, b) in [("as most", Build::HUMAN), ("small", Build::SMALL), ("large", large), ("on its toes", Build::DIGITIGRADE)] {
            for (name, long, at) in &all {
                let mut p = player(b);
                (0..30).for_each(|_| p.advance_with(DT, |c| at(c, 0.0)));
                let mut was = legs(&p);
                let wrong = (0..(long / DT) as usize).map(|i| i as f32 * DT).find_map(|t| {
                    p.advance_with(DT, |c| at(c, t));
                    knotted(&p, &mut was, false).map(|w| format!("{body}, {name}, after {t:.2} s: {w}"))
                });
                found.extend(wrong);
            }
            // And as it does it: from standing, and to standing again.
            for plan in [Plan::Sit { secs: 60.0 }, Plan::Sleep { secs: 60.0 }] {
                let mut t = with_a_tail(b);
                t.b.at_once(plan.clone());
                let mut was = legs(&t.p);
                for i in 0..(9.0 / DT) as usize {
                    if i == (6.0 / DT) as usize {
                        t.b.at_once(Plan::Stand { hobby: None, secs: 60.0 });
                    }
                    t.step();
                    // (And while it goes over from that.)
                    let eased = !t.b.doing.sits() || matches!(t.b.doing, Doing::SitDown) && t.b.t < 0.3;
                    if let Some(w) = knotted(&t.p, &mut was, eased) {
                        found.push(format!("{body}, {plan:?}, {} after {:.2} s: {w}", t.b.doing.name(), i as f32 * DT));
                        break;
                    }
                }
            }
        }
        assert!(found.is_empty(), "{}", found.join("\n"));
    }
}
