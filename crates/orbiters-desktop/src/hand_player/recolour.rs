//! The hand player's pictures in the world's light ([`super::world_light`]), painted on a thread of their own: the thread that
//! shows them also keeps held screens in the hand at the display's rate, and a picture takes a few milliseconds.
//!
//! Pictures reach SteamVR as they are, copied from memory to a texture: nothing draws them there that could do this on the way.

use super::world_light::{Light, Look, Seen, WorldLight};
use orbiters_openvr::Matrix34;
use orbiters_core::locks::*;
use orbiters_video::stream::StreamFrame;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A picture that stands still (a paused video) is painted again this often at most while its light changes.
const STILL_EVERY: Duration = Duration::from_millis(66);

struct Job {
    round: u64,
    frame: Arc<StreamFrame>,
    light: Light,
    amount: f32,
    from: Viewed,
}

#[derive(Default)]
struct Desk {
    job: Option<Job>,
    done: Option<(u64, Painted)>,
    spare: Vec<Vec<u8>>,
    stop: bool,
}

/// A picture in the world's light, and the one it was made of.
pub struct Painted {
    pub of: Arc<StreamFrame>,
    pub rgba: Vec<u8>,
}

/// What to show next.
pub enum Next {
    /// The video's picture as it is.
    Plain(Arc<StreamFrame>),
    Painted(Painted),
}

impl Next {
    pub fn frame(&self) -> &Arc<StreamFrame> {
        match self { Next::Plain(f) => f, Next::Painted(p) => &p.of }
    }

    pub fn rgba(&self) -> &[u8] {
        match self { Next::Plain(f) => &f.rgba, Next::Painted(p) => &p.rgba }
    }
}

struct Painter {
    desk: Arc<(Mutex<Desk>, Condvar)>,
}

impl Painter {
    fn start() -> Option<Self> {
        let desk = Arc::new((Mutex::new(Desk::default()), Condvar::new()));
        let shared = desk.clone();
        std::thread::Builder::new()
            .name("hand player light".into()) // i18n: not shown (thread name)
            .spawn(move || {
                let (desk, news) = &*shared;
                loop {
                    let (job, mut out) = {
                        let mut d = desk.locked();
                        loop {
                            if d.stop {
                                return;
                            }
                            if let Some(job) = d.job.take() {
                                break (job, d.spare.pop().unwrap_or_default());
                            }
                            d = news.wait_locked(d);
                        }
                    };
                    let (w, h) = (job.frame.width as usize, job.frame.height as usize);
                    Look::new(&job.light, job.amount, job.from.width_m, job.from.eye).paint(&job.frame.rgba, w, h, &mut out);
                    let mut d = desk.locked();
                    if let Some((_, old)) = d.done.replace((job.round, Painted { of: job.frame, rgba: out })) {
                        d.spare.push(old.rgba);
                    }
                }
            })
            .ok()?;
        Some(Self { desk })
    }

    /// The newest picture asked for; one not begun yet is dropped for it.
    fn ask(&self, job: Job) {
        self.desk.0.locked().job = Some(job);
        self.desk.1.notify_one();
    }

    fn busy(&self) -> bool {
        self.desk.0.locked().job.is_some()
    }

    fn take(&self, round: u64) -> Option<Painted> {
        self.desk.0.locked().done.take().filter(|(r, _)| *r == round).map(|(_, p)| p)
    }

    fn give_back(&self, rgba: Vec<u8>) {
        let mut d = self.desk.0.locked();
        if d.spare.len() < 2 {
            d.spare.push(rgba);
        }
    }
}

impl Drop for Painter {
    /// It ends by itself after the picture it is at: the thread that shows pictures does not wait for it.
    fn drop(&mut self) {
        self.desk.0.locked().stop = true;
        self.desk.1.notify_one();
    }
}

/// Where a screen is looked at from: how wide it is, and the viewer's eye in its frame (right, up, out of its face; meters).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewed {
    pub width_m: f32,
    pub eye: [f32; 3],
}

impl Viewed {
    /// A screen `width_m` wide at `pose`, looked at by a head at `head` (the room's space).
    pub fn new(pose: &Matrix34, head: [f32; 3], width_m: f32) -> Self {
        let away: [f32; 3] = std::array::from_fn(|i| head[i] - pose.m[i][3]);
        Self { width_m, eye: std::array::from_fn(|axis| (0..3).map(|i| pose.m[i][axis] * away[i]).sum()) }
    }

    /// Far enough from `other` for the sheen to look different.
    fn moved(&self, other: &Self) -> bool {
        (self.width_m - other.width_m).abs() > 0.01 || self.eye.iter().zip(other.eye).any(|(a, b)| (a - b).abs() > 0.03)
    }
}

impl Default for Viewed {
    /// From straight in front, an arm away.
    fn default() -> Self {
        Self { width_m: 0.6, eye: [0.0, 0.0, 0.7] }
    }
}

/// A picture given to the painter, and what it was to be painted in.
struct Given {
    frame: Arc<StreamFrame>,
    at: Instant,
    light: Light,
    amount: f32,
    from: Viewed,
}

/// One screen's video in the world's light.
#[derive(Default)]
pub struct Recolour {
    light: WorldLight,
    painter: Option<Painter>,
    /// Counts the videos: what was painted for one before is not shown.
    round: u64,
    /// The newest picture given to the painter.
    given: Option<Given>,
    /// The picture shown last is a painted one.
    painted: bool,
}

impl Recolour {
    /// What the last look at the card said of its light, made at `at`.
    pub fn seen(&mut self, at: Instant, seen: &Seen) {
        self.light.seen(at, seen);
    }

    /// The card says its light: the light around it on the picture gives the video no tint of its own.
    pub fn by_the_card(&self) -> bool {
        self.light.has_patches()
    }

    /// Another video, or its first picture asked again.
    pub fn restart(&mut self) {
        self.round += 1;
        self.given = None;
        self.painted = false;
    }

    /// The picture to show at `now`, if there is a new one; `on`: the person wants the video in the world's light, `newer`:
    /// the video's newest picture after the one of this serial, `shown`: the serial of the one on the screen.
    pub fn next(&mut self, now: Instant, on: bool, from: Viewed, shown: u64, newer: impl Fn(u64) -> Option<Arc<StreamFrame>>) -> Option<Next> {
        self.light.turn(now, on);
        let Some((light, amount)) = self.light.now() else {
            // As the video is, and at once for a paused one painted before.
            if self.given.take().is_some() {
                self.round += 1;
            }
            let after = if std::mem::take(&mut self.painted) { 0 } else { shown };
            return newer(after).map(Next::Plain);
        };
        if self.painter.is_none() {
            self.painter = Painter::start();
        }
        let Some(painter) = &self.painter else { return newer(shown).map(Next::Plain) };
        // The first one is the newest there is: a paused video takes the light too.
        let new = newer(self.given.as_ref().map_or(0, |g| g.frame.serial));
        let still = || {
            let changed = |g: &&Given| light.differs(&g.light) || (amount - g.amount).abs() > 0.01 || from.moved(&g.from);
            self.given.as_ref().filter(|g| now.saturating_duration_since(g.at) >= STILL_EVERY && !painter.busy()).filter(changed).map(|g| g.frame.clone())
        };
        if let Some(frame) = new.or_else(still) {
            painter.ask(Job { round: self.round, frame: frame.clone(), light, amount, from });
            self.given = Some(Given { frame, at: now, light, amount, from });
        }
        let painted = painter.take(self.round)?;
        self.painted = true;
        Some(Next::Painted(painted))
    }

    /// The picture was shown: its memory serves the next one.
    pub fn shown(&mut self, next: Next) {
        if let (Next::Painted(p), Some(painter)) = (next, &self.painter) {
            painter.give_back(p.rgba);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(serial: u64) -> Arc<StreamFrame> {
        Arc::new(StreamFrame { serial, width: 64, height: 36, pts_s: 0.0, rgba: [200, 180, 160, 255].repeat(64 * 36) })
    }

    fn light(falls: f32) -> Seen {
        let greys = [0.0037f32, 0.045, 0.15, 0.35, 0.745].map(|g| [g.powf(1.0 / 2.2); 3]);
        Seen::Light(Light { greys, falls: [falls; 3], toward: [0.0, 0.0, 1.0], strongest: [0.0; 3], around: [[falls; 3]; 4] })
    }

    /// Turns at 90 a second, a look at the card at each, until something is there to show (at most five seconds of them).
    struct Player {
        recolour: Recolour,
        now: Instant,
        shown: u64,
    }

    impl Player {
        fn new() -> Self {
            Self { recolour: Recolour::default(), now: Instant::now(), shown: 0 }
        }

        fn turn(&mut self, on: bool, seen: &Seen, newest: &Arc<StreamFrame>) -> Option<Next> {
            self.now += Duration::from_millis(11);
            self.recolour.seen(self.now, seen);
            let next = self.recolour.next(self.now, on, Viewed::default(), self.shown, |after| (newest.serial > after).then(|| newest.clone()));
            if let Some(next) = &next {
                self.shown = next.frame().serial;
            }
            next
        }

        fn until(&mut self, seen: &Seen, newest: &Arc<StreamFrame>, good: impl Fn(&Next) -> bool) -> Option<Next> {
            (0..450).find_map(|_| {
                let next = self.turn(true, seen, newest).filter(&good);
                std::thread::sleep(Duration::from_millis(2));
                next
            })
        }
    }

    #[test]
    fn switched_off_or_from_a_card_without_patches_the_video_is_shown_as_it_is() {
        for (on, seen) in [(false, light(0.1)), (true, Seen::Plain), (true, Seen::Nothing)] {
            let mut player = Player::new();
            for serial in 1..20 {
                let newest = frame(serial);
                let next = player.turn(on, &seen, &newest).expect("each picture at once");
                assert!(matches!(&next, Next::Plain(f) if Arc::ptr_eq(f, &newest)));
                assert!(player.turn(on, &seen, &newest).is_none(), "and only once");
            }
            assert!(player.recolour.painter.is_none(), "nothing more runs for it");
        }
    }

    #[test]
    fn a_paused_video_takes_the_light_follows_it_and_drops_it_with_the_switch() {
        let mut player = Player::new();
        let newest = frame(1);
        assert!(matches!(player.turn(true, &Seen::Nothing, &newest), Some(Next::Plain(_))));
        // The card can be read only now, and the video stands still.
        let first = player.until(&light(0.02), &newest, |n| n.rgba()[0] < 180).expect("painted, darker");
        assert!(matches!(&first, Next::Painted(p) if Arc::ptr_eq(&p.of, &newest) && p.rgba.len() == newest.rgba.len()));
        let dark = first.rgba()[0];
        player.recolour.shown(first);
        // A lamp goes on.
        let second = player.until(&light(3.0), &newest, |n| n.rgba()[0] > dark + 4).expect("painted again");
        player.recolour.shown(second);
        let off = player.turn(false, &light(3.0), &newest).expect("at once");
        assert!(matches!(&off, Next::Plain(f) if Arc::ptr_eq(f, &newest)));
        assert!(player.turn(false, &light(3.0), &newest).is_none());
    }

    #[test]
    fn a_picture_painted_for_the_video_before_is_never_shown() {
        let mut player = Player::new();
        let old = frame(9);
        player.until(&light(0.02), &old, |n| matches!(n, Next::Painted(_))).expect("painted");
        player.turn(true, &light(0.02), &frame(10));
        player.recolour.restart();
        player.shown = 0;
        // The new video has no picture yet, then its first.
        for _ in 0..30 {
            assert!(player.turn(true, &light(0.02), &frame(0)).is_none());
            std::thread::sleep(Duration::from_millis(1));
        }
        let newest = frame(1);
        let next = player.until(&light(0.02), &newest, |_| true).expect("the new video's");
        assert!(Arc::ptr_eq(next.frame(), &newest));
    }

    #[test]
    fn the_eye_is_said_in_the_screen_s_own_frame() {
        // Turned a quarter to the left: its face looks along the room's x.
        let pose = Matrix34 { m: [[0.0, 0.0, 1.0, 1.0], [0.0, 1.0, 0.0, 1.5], [-1.0, 0.0, 0.0, 0.0]] };
        let from = Viewed::new(&pose, [1.8, 1.7, -0.1], 0.6);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(near(from.eye[0], 0.1) && near(from.eye[1], 0.2) && near(from.eye[2], 0.8), "{from:?}");
    }
}
