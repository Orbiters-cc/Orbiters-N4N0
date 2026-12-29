//! A light that runs before the character and is the person's pointer: what it makes of that. It is told where the light is
//! ([`crate::ctx::Around::dot`]) and keeps what it is up to; the animation ([`crate::acts::Brings::Dot`]) only draws it. Where there
//! is no pointer the animation plays by itself, and nothing here says anything.
use crate::anim::smooth;
use crate::measure::Body;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Game {
    /// Eyes on it, ready.
    #[default]
    Watches,
    /// One paw at it, too late: 0 left, 1 right.
    Pats(usize),
    /// Hips from side to side, and with both hands on it; then a look under them.
    Pounces,
    /// It is on its hands: hand on hand on hand.
    Slaps,
    /// It went round and round.
    Dizzy,
    /// It lies there and lies there: is that yours?
    Asks,
    /// Where did it go?
    Searches,
    /// Back to where the animation has it.
    Returns,
}
impl Game {
    /// Seconds.
    pub fn len(self) -> f32 {
        match self {
            Self::Watches => f32::MAX,
            Self::Pats(_) => 0.90,
            Self::Pounces => 2.9,
            Self::Slaps => 2.5,
            Self::Dizzy => 3.2,
            Self::Asks => 2.8,
            Self::Searches => 3.4,
            Self::Returns => 0.9,
        }
    }
}
/// Of [`Game::Pounces`]: it leaves the ground, and comes down.
pub const JUMP: [f32; 2] = [0.55, 0.88];
/// Of [`Game::Returns`].
pub const BACK: [f32; 2] = [0.30, 0.62];
/// Seconds of the animation at which it can go over to this: between two of its own jumps, and after them.
const TAKES: [f32; 2] = [2.06, 2.60];
const AFTER: f32 = 3.90;
/// But not with a hand on its own nose.
const BUSY: [f32; 2] = [5.05, 6.80];
/// The eye the stage is seen from.
const VIEWER: Vec3 = Vec3::new(0.0, 1.34, 5.9);

#[derive(Clone, Copy, Debug, Default)]
pub struct Chase {
    /// The light, a moment behind the pointer: stage space. How fast it goes, and how much of it is to be seen.
    pub at: Vec3,
    /// The same as a body can follow it, later and without a jerk.
    pub slow: Vec3,
    pub speed: Vec3,
    pub glow: f32,
    /// How much of what it does is this, 0 to 1.
    pub live: f32,
    pub game: Game,
    /// What it did before and how far that had got (it goes on), and how much of the way from there to this is done.
    pub was: (Game, f32),
    pub over: f32,
    /// Seconds since that began, and since it all did.
    pub t: f32,
    pub time: f32,
    /// What it goes for, or went for; and where it last jumped at it.
    pub aim: Vec3,
    jumped: Vec3,
    /// Down on its toes, 0 to 1; and how much it is about to jump.
    pub low: f32,
    pub keen: f32,
    /// Where it stands: how far to its right, and 0 back there, 1 where the animation has it. Before and after a jump.
    pub from: Vec2,
    pub to: Vec2,
    seen: bool,
    /// Seconds the light lies still; it is away; since the last jump; since the last pat; since it asked.
    still: f32,
    gone: f32,
    since: f32,
    patted: f32,
    asked: f32,
    /// Which way it goes, and how far it has gone round lately.
    heading: Option<f32>,
    round: f32,
    turned: f32,
    sink: f32,
    drift: Vec3,
}

impl Chase {
    /// Where it stands now, and how far through the air (0 and 1: on the ground).
    pub fn stands(&self) -> (Vec2, f32) {
        let [a, b] = match self.game {
            Game::Pounces => JUMP,
            Game::Returns => BACK,
            _ => return (self.to, 0.0),
        };
        let x = ((self.t - a) / (b - a)).clamp(0.0, 1.0);
        (self.from.lerp(self.to, smooth(x)), x)
    }
    /// It could touch it from there.
    pub fn near(&self, b: &Body) -> bool {
        (self.at.x - self.to.x).abs() < 0.10 + 0.72 * b.arm && self.at.y < b.shoulders + 0.70 * b.arm
    }
    /// The light is where it went for it.
    pub fn there(&self) -> bool {
        self.seen && self.at.distance(self.aim) < 0.16
    }
    pub fn seen(&self) -> bool {
        self.seen
    }

    fn begin(&mut self, game: Game) {
        (self.was, self.over) = ((self.game, self.t), 0.0);
        (self.game, self.t, self.from) = (game, 0.0, self.to);
        // (What it did before still has its hand where it went for it.)
        if !matches!(game, Game::Watches | Game::Searches | Game::Returns | Game::Slaps) {
            self.aim = self.at;
        }
    }

    /// `t`: seconds since the animation began.
    pub(crate) fn step(&mut self, dot: Option<Vec3>, t: f32, b: &Body, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let was = self.at;
        if let Some(p) = dot {
            if self.gone > 0.4 || self.glow <= 0.0 {
                (self.at, self.speed, self.heading) = (p, Vec3::ZERO, None);
            }
            self.at = self.at.lerp(p, 1.0 - (-dt * 28.0).exp());
        }
        let dt_at = if self.glow > 0.0 { (self.at - was) / dt } else { Vec3::ZERO };
        self.seen = dot.is_some();
        self.gone = if self.seen { 0.0 } else { self.gone + dt };
        self.glow = (self.glow + if self.seen { dt / 0.12 } else { -dt / 0.15 }).clamp(0.0, 1.0);
        self.speed = self.speed.lerp(dt_at, 1.0 - (-dt * 10.0).exp());
        let fast = self.speed.length();
        self.still = if fast < 0.06 { self.still + dt } else { 0.0 };
        self.goes_round(fast, dt);

        // Is this its business at all?
        if self.live <= 0.0 {
            self.time = 0.0;
            let begins = (TAKES[0]..TAKES[1]).contains(&t);
            if !(self.seen && (begins || t >= AFTER && !(BUSY[0]..BUSY[1]).contains(&t))) {
                return;
            }
            let here = Vec2::new(0.0, if begins { 0.0 } else { 1.0 });
            *self = Self { at: self.at, slow: self.at, speed: self.speed, glow: self.glow, seen: true, low: 1.0, from: here, to: here, since: 1.0, patted: 0.0, asked: 4.0, turned: -9.0, over: 1.0, jumped: Vec3::splat(9.0), ..Self::default() };
        }
        let w = 9.0;
        self.drift += ((self.at - self.slow) * w * w - self.drift * 2.0 * w) * dt;
        self.slow += self.drift * dt;
        (self.time, self.t) = (self.time + dt, self.t + dt);
        (self.was.1, self.over) = (self.was.1 + dt, (self.over + dt / 0.30).min(1.0));
        (self.since, self.patted, self.asked) = (self.since + dt, self.patted + dt, self.asked + dt);
        let leaves = self.game == Game::Returns && self.t > Game::Returns.len() && t >= AFTER;
        self.live = (self.live + if leaves { -dt / 0.7 } else { dt / 0.45 }).clamp(0.0, 1.0);

        let near = self.near(b);
        // As low as that is: its shoulders stay well over it, so that a hand goes down to it.
        let on = if matches!(self.game, Game::Pounces | Game::Slaps | Game::Asks | Game::Pats(_)) { self.aim.y } else { self.at.y };
        let knee = 0.90 * b.shoulders / Body::REFERENCE.shoulders;
        let want = match self.game {
            Game::Returns => 1.0,
            Game::Dizzy | Game::Searches => 0.45,
            _ if !near && self.game != Game::Asks => 0.30,
            _ => 1.0 - ((on - 0.12) / (knee - 0.12)).clamp(0.0, 1.0),
        };
        // (A spring without a swing.)
        let k = 7.0;
        let a = (want - self.low) * k * k - 2.0 * k * self.sink;
        self.sink += a * dt;
        self.low = (self.low + self.sink * dt).clamp(0.0, 1.0);
        let keen = near && fast < 0.35 && self.game == Game::Watches && self.since > 1.6;
        self.keen += (f32::from(u8::from(keen)) - self.keen) * (1.0 - (-dt * 5.0).exp());

        if self.game == Game::Pounces && self.t < JUMP[0] {
            // (To the last moment.)
            (self.aim, self.jumped) = (self.at, self.at);
            // On the floor it is as far back as it looks from where the person is: no further than that.
            let back = if self.at.y < 0.10 { (self.at.z + (VIEWER.z - self.at.z) * -self.at.y / (VIEWER.y - self.at.y)) / 0.36 } else { 1.0 };
            self.to = Vec2::new((self.at.x * 0.55).clamp(-0.12, 0.13), back.clamp(0.0, 1.0));
        }
        self.plays(near, fast);
    }

    /// How far it has gone round lately, one way or the other.
    fn goes_round(&mut self, fast: f32, dt: f32) {
        if fast > 0.45 {
            let h = self.speed.y.atan2(self.speed.x);
            if let Some(old) = self.heading {
                let by = (h - old + 1.5 * TAU).rem_euclid(TAU) - 0.5 * TAU;
                self.round += by;
            }
            self.heading = Some(h);
        } else {
            self.heading = None;
        }
        self.round *= (-dt / 2.2).exp();
    }

    fn plays(&mut self, near: bool, fast: f32) {
        if self.over < 1.0 {
            return;
        }
        let over = self.t > self.game.len();
        match self.game {
            Game::Watches => {
                if self.gone > 0.45 {
                    self.begin(Game::Searches);
                } else if self.round.abs() > 1.75 * TAU && self.time - self.turned > 6.0 {
                    self.turned = self.time;
                    self.begin(Game::Dizzy);
                } else if self.still > 1.0 && self.since > 7.0 && self.asked > 11.0 {
                    self.asked = 0.0;
                    self.begin(Game::Asks);
                } else if self.still > 0.8 && self.since > 2.0 && near {
                    // Where it already went for it, there is no use in jumping again.
                    let again = self.at.distance(self.jumped) < 0.12 && self.since < 14.0;
                    if !again {
                        self.since = 0.0;
                        self.begin(Game::Pounces);
                    } else if self.since > 5.0 {
                        self.begin(Game::Pats(usize::from(self.at.x > self.to.x)));
                        self.since = 2.1;
                    }
                } else if near && (0.10..2.6).contains(&fast) && self.patted > 0.75 && self.time > 0.6 {
                    self.patted = -Game::Pats(0).len();
                    self.begin(Game::Pats(usize::from(self.at.x > self.to.x)));
                }
            }
            Game::Pounces if self.t > 1.45 && self.t < 1.6 && self.there() => self.begin(Game::Slaps),
            // It is not lying there any more.
            Game::Asks if fast > 0.5 && self.t > 0.4 => self.begin(Game::Watches),
            Game::Searches if self.seen && self.t > 0.3 => self.begin(Game::Watches),
            Game::Searches if over => {
                self.to = Vec2::new(0.0, 1.0);
                let from = self.from;
                self.begin(Game::Returns);
                self.from = from;
            }
            // Back before it had left.
            Game::Returns if self.seen && self.t > Game::Returns.len() => self.begin(Game::Watches),
            Game::Returns => {}
            _ if over => {
                self.begin(Game::Watches);
            }
            _ => {}
        }
    }
}
