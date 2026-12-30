//! What a person can choose in some of the animations: what is drawn on the glass (`hello-in-there`), who is held
//! (`best-friend`), what comes out of the hat (`magic-hat`) and out of the water
//! (`pond-angler`), and what the phone shows (`eyes-on-phone`). And what takes too long to make in a frame, made ahead on a worker ([`Ready`]).
use crate::acts::{Act, Brings, Plush, Towel};
use crate::hat::{PLACES, Thing};
use crate::screen::Screen;
use glam::{Vec2, vec2};
use std::sync::{Arc, OnceLock};

/// What a person chose; without it the animations are as they were made. Cheap to copy.
#[derive(Clone, Debug, Default)]
pub struct Extras {
    /// What it draws on the glass in `hello-in-there`. None: a face as it comes, then a heart.
    pub drawing: Option<Arc<Drawing>>,
    /// Who it has lost and finds in `best-friend`. None: a plush shark.
    pub plush: Option<Friend>,
    /// What comes out of the hat in `magic-hat`, one after another. None of them: stars, a bow and a heart.
    pub things: [Option<Model<Thing>>; PLACES],
    /// What is on the hook in `pond-angler`, one after another. None of them: nothing ever is.
    pub catch: [Option<Model<Thing>>; PLACES],
    /// What the phone shows in `eyes-on-phone`. None: a face that smiles.
    pub screen: Option<Model<Screen>>,
}

/// Who is held.
pub type Friend = Model<Plush>;

/// A person's own model, which is only read when it is to be seen: a large one takes some tenths of a second and a few megabytes.
pub struct Model<T> {
    mark: u64,
    read: Arc<dyn Fn() -> Option<Arc<T>> + Send + Sync>,
}
impl<T> Clone for Model<T> {
    fn clone(&self) -> Self {
        Self { mark: self.mark, read: self.read.clone() }
    }
}
impl<T> Model<T> {
    /// `mark`: [`Plush::mark`] or [`Thing::key`] of what `read` finds. Where that finds nothing, it is as if none was chosen. On a
    /// worker.
    pub fn new(mark: u64, read: impl Fn() -> Option<Arc<T>> + Send + Sync + 'static) -> Self {
        Self { mark, read: Arc::new(read) }
    }
}
impl From<Arc<Plush>> for Friend {
    fn from(plush: Arc<Plush>) -> Self {
        Self::new(plush.mark(), move || Some(plush.clone()))
    }
}
impl From<Arc<Thing>> for Model<Thing> {
    fn from(thing: Arc<Thing>) -> Self {
        Self::new(thing.key, move || Some(thing.clone()))
    }
}
impl From<Arc<Screen>> for Model<Screen> {
    fn from(screen: Arc<Screen>) -> Self {
        Self::new(screen.key, move || Some(screen.clone()))
    }
}
impl<T> std::fmt::Debug for Model<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "model {:x}", self.mark)
    }
}

/// Where in `act` ([`crate::player::Player::seek`]) what a person chose for it is about to be seen: one who chose just now does not
/// wait for it to walk in first. 0 where there is nothing to choose.
pub fn shows_at(act: &Act) -> f32 {
    match act.id {
        "hello-in-there" => crate::acts::hello_in_there::SHOWS,
        "best-friend" => crate::acts::best_friend::SHOWS,
        "magic-hat" => crate::acts::magic_hat::SHOWS,
        "pond-angler" => crate::acts::pond_angler::SHOWS,
        "eyes-on-phone" => crate::acts::eyes_on_phone::SHOWS,
        _ => 0.0,
    }
}

impl Extras {
    /// Another number for another choice that `act` shows, the same on every start: what is kept of an animation is kept under it.
    /// 0 where it shows none.
    pub fn mark(&self, act: &Act) -> u64 {
        let all = |things: &[Option<Model<Thing>>]| things.iter().flatten().fold(0, |h, t| (h ^ t.mark).wrapping_mul(0x0100_0000_01b3));
        match act.id {
            "hello-in-there" => self.drawing.as_ref().map_or(0, |d| mark_of(d.strokes.iter().flat_map(|s| s.points.iter().flat_map(|p| [p.x, p.y]).chain([-1.0])))),
            "best-friend" => self.plush.as_ref().map_or(0, |p| p.mark),
            "magic-hat" => all(&self.things),
            "pond-angler" => all(&self.catch),
            "eyes-on-phone" => self.screen.as_ref().map_or(0, |s| s.mark),
            _ => 0,
        }
    }
}
/// FNV-1a.
pub(crate) fn mark_of(numbers: impl Iterator<Item = f32>) -> u64 {
    numbers.flat_map(f32::to_le_bytes).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)).max(1)
}

/// A drawing of a finger on glass: strokes one after another, each drawn at the same pace.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    strokes: Vec<Stroke>,
    long: f32,
}
#[derive(Clone, Debug, PartialEq)]
struct Stroke {
    points: Vec<Vec2>,
    /// How long it is up to each point.
    along: Vec<f32>,
    /// When it begins, is done, and the next one begins: shares of the whole.
    from: f32,
    done: f32,
    next: f32,
}

impl Drawing {
    /// More than this is not drawn.
    pub const STROKES: usize = 24;
    /// Of all strokes together: finer ones are thinned out.
    pub const POINTS: usize = 600;

    /// `strokes`: points from (0, 0), the top left, to (1, 1), as the person sees them. What lies outside is moved to the edge.
    /// A stroke of one point is a dot. None where there is nothing to draw.
    pub fn new<P: Copy + Into<[f32; 2]>>(strokes: &[Vec<P>]) -> Option<Self> {
        let mut clean: Vec<Vec<Vec2>> = strokes
            .iter()
            .map(|s| {
                let mut points: Vec<Vec2> =
                    s.iter().map(|p| Vec2::from((*p).into())).filter(|p| p.is_finite()).map(|p| p.clamp(Vec2::ZERO, Vec2::ONE)).collect();
                points.dedup_by(|a, b| a.distance(*b) < 0.004);
                if let [one] = points[..] {
                    points.push(one + vec2(if one.x > 0.5 { -0.012 } else { 0.012 }, 0.0));
                }
                points
            })
            .filter(|s| s.len() > 1)
            .take(Self::STROKES)
            .collect();
        let all: usize = clean.iter().map(Vec::len).sum();
        if all > Self::POINTS {
            // Its ends stay.
            let every = all.div_ceil(Self::POINTS - 2 * Self::STROKES);
            for s in &mut clean {
                let last = s.len() - 1;
                *s = s.iter().enumerate().filter(|(i, _)| i % every == 0 || *i == last).map(|(_, p)| *p).collect();
            }
        }
        let mut t = 0.0;
        let mut long = 0.0;
        let mut out: Vec<Stroke> = vec![];
        for (i, points) in clean.iter().enumerate() {
            let mut along = vec![0.0];
            for w in points.windows(2) {
                along.push(along[along.len() - 1] + w[0].distance(w[1]));
            }
            // A short stroke takes a moment too, and so does the way to the next.
            let own = along[along.len() - 1];
            let from = t;
            let done = from + own + 0.18;
            t = done + clean.get(i + 1).map_or(0.0, |n| 0.12 + 0.6 * points[points.len() - 1].distance(n[0]));
            long += own;
            out.push(Stroke { points: points.clone(), along, from, done, next: t });
        }
        let whole = t;
        for s in &mut out {
            (s.from, s.done, s.next) = (s.from / whole, s.done / whole, s.next / whole);
        }
        (!out.is_empty()).then_some(Self { strokes: out, long: long + 0.3 * clean.len() as f32 })
    }

    /// Seconds it takes a finger, between these.
    pub(crate) fn secs(&self, least: f32, most: f32) -> f32 {
        (0.35 + 0.55 * self.long).clamp(least, most)
    }

    /// Where the finger is after `x` of it (0 to 1), and how far it is off the glass (0 to 1) on its way to the next stroke.
    pub(crate) fn finger(&self, x: f32) -> (Vec2, f32) {
        let i = self.strokes.iter().rposition(|s| s.from <= x).unwrap_or(0);
        let s = &self.strokes[i];
        match self.strokes.get(i + 1) {
            Some(n) if x > s.done => {
                let k = crate::anim::smooth((x - s.done) / (s.next - s.done).max(1e-4));
                (s.points[s.points.len() - 1].lerp(n.points[0], k), (k * std::f32::consts::PI).sin())
            }
            _ => (s.up_to((x - s.from) / (s.done - s.from)).1, 0.0),
        }
    }

    /// What is on the glass by then.
    pub(crate) fn lines(&self, x: f32) -> impl Iterator<Item = Vec<Vec2>> + '_ {
        self.strokes.iter().filter(move |s| x > s.from).map(move |s| {
            let (whole, end) = s.up_to((x - s.from) / (s.done - s.from));
            let mut line = s.points[..whole].to_vec();
            if line.last().is_none_or(|l| l.distance(end) > 1e-4) {
                line.push(end);
            }
            line
        })
    }
}
impl Stroke {
    /// The points passed, and where the finger is, at a share of it.
    fn up_to(&self, x: f32) -> (usize, Vec2) {
        let want = x.clamp(0.0, 1.0) * self.along[self.along.len() - 1];
        let i = self.along.partition_point(|a| *a <= want).clamp(1, self.points.len());
        if i == self.points.len() {
            return (i, self.points[i - 1]);
        }
        let k = (want - self.along[i - 1]) / (self.along[i] - self.along[i - 1]).max(1e-6);
        (i, self.points[i - 1].lerp(self.points[i], k))
    }
}

/// What an animation plays with: the person's choice, and what is worked out once before it can. [`Ready::new`] makes it ahead,
/// on a worker (the shark takes some tenths of a second, the towel's flight about one); what was not made ahead is made where it
/// is first needed.
#[derive(Clone, Debug, Default)]
pub struct Ready {
    extras: Extras,
    plush: OnceLock<Arc<Plush>>,
    towel: OnceLock<Arc<Towel>>,
    things: OnceLock<Vec<Arc<Thing>>>,
    catch: OnceLock<Vec<Arc<Thing>>>,
    screen: OnceLock<Option<Arc<Screen>>>,
}
/// Those that are there, in the order of their places.
fn read(things: &[Option<Model<Thing>>]) -> Vec<Arc<Thing>> {
    things.iter().flatten().filter_map(|t| (t.read)()).collect()
}

impl Ready {
    /// Everything `act` needs.
    pub fn new(act: &Act, extras: &Extras) -> Self {
        let r = Self { extras: extras.clone(), ..Self::default() };
        match act.brings {
            Brings::Nothing | Brings::Dot => {}
            Brings::Friend => drop(r.plush()),
            Brings::Towel => drop(r.towel()),
            Brings::Things => _ = r.things(),
            Brings::Catch => _ = r.catch(),
            Brings::Screen => _ = r.screen(),
        }
        r
    }

    /// Whether [`Ready::new`] has something to do for it: worth a worker.
    pub fn takes_a_while(act: &Act) -> bool {
        matches!(act.brings, Brings::Friend | Brings::Towel | Brings::Things | Brings::Catch | Brings::Screen)
    }

    pub fn extras(&self) -> &Extras {
        &self.extras
    }

    /// What only the animation before `next` needed.
    pub(crate) fn let_go(&mut self, next: &Act) {
        if next.brings != Brings::Friend {
            self.plush = OnceLock::new();
        }
        if next.brings != Brings::Towel {
            self.towel = OnceLock::new();
        }
        if next.brings != Brings::Things {
            self.things = OnceLock::new();
        }
        if next.brings != Brings::Catch {
            self.catch = OnceLock::new();
        }
        if next.brings != Brings::Screen {
            self.screen = OnceLock::new();
        }
    }

    pub(crate) fn plush(&self) -> &Arc<Plush> {
        self.plush.get_or_init(|| self.extras.plush.as_ref().and_then(|f| (f.read)()).unwrap_or_else(|| Arc::new(Plush::shark())))
    }
    pub(crate) fn things(&self) -> &[Arc<Thing>] {
        self.things.get_or_init(|| read(&self.extras.things))
    }
    pub(crate) fn catch(&self) -> &[Arc<Thing>] {
        self.catch.get_or_init(|| read(&self.extras.catch))
    }
    pub(crate) fn screen(&self) -> Option<&Arc<Screen>> {
        self.screen.get_or_init(|| self.extras.screen.as_ref().and_then(|s| (s.read)())).as_ref()
    }
    pub(crate) fn towel(&self) -> &Arc<Towel> {
        self.towel.get_or_init(|| Arc::new(Towel::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_friend_is_read_once_and_only_when_it_is_seen() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let read = Arc::new(AtomicU32::new(0));
        let count = read.clone();
        let extras = Extras { plush: Some(Friend::new(7, move || { count.fetch_add(1, Ordering::Relaxed); None })), ..Extras::default() };
        let act = |id| crate::acts::act(id).unwrap();
        assert_eq!((extras.mark(act("best-friend")), extras.mark(act("hello-in-there"))), (7, 0));
        drop(Ready::new(act("hello-in-there"), &extras));
        assert_eq!(read.load(Ordering::Relaxed), 0);
        // (It is not there: the shark is.)
        let ready = Ready::new(act("best-friend"), &extras);
        ready.plush();
        assert_eq!(read.load(Ordering::Relaxed), 1);
        assert_eq!((shows_at(act("first-sip")), shows_at(act("best-friend")) > 0.0), (0.0, true));
    }

    #[test]
    fn a_drawing_is_drawn_from_its_first_point_to_its_last() {
        let d = Drawing::new(&[vec![[0.1, 0.2], [0.5, 0.2]], vec![[0.9, 0.9]]]).unwrap();
        assert_eq!(d.finger(0.0), (vec2(0.1, 0.2), 0.0));
        assert!(d.finger(1.0).0.distance(vec2(0.888, 0.9)) < 1e-5);
        assert_eq!(d.lines(0.0).count(), 0);
        let whole: Vec<_> = d.lines(1.0).collect();
        assert_eq!((whole.len(), whole[0][0], whole[0][1]), (2, vec2(0.1, 0.2), vec2(0.5, 0.2)));
        // Never a jump: the finger goes on the glass or above it.
        let mut last = d.finger(0.0).0;
        for i in 1..=400 {
            let at = d.finger(i as f32 / 400.0).0;
            assert!(at.distance(last) < 0.02);
            last = at;
        }
    }

    #[test]
    fn strange_drawings_are_tidied_or_refused() {
        assert!(Drawing::new::<[f32; 2]>(&[]).is_none());
        assert!(Drawing::new(&[vec![], vec![[f32::NAN, 0.0]]]).is_none());
        let d = Drawing::new(&[vec![[-4.0, 9.0], [0.5, f32::INFINITY], [2.0, 0.5]]]).unwrap();
        assert!(d.lines(1.0).flatten().all(|p| p.cmpge(Vec2::ZERO).all() && p.cmple(Vec2::ONE).all()));
        let busy: Vec<Vec<[f32; 2]>> =
            (0..90).map(|s| (0..500).map(|i| [(i as f32 * 0.71 + s as f32).sin().abs(), (i as f32 * 0.37).cos().abs()]).collect()).collect();
        let d = Drawing::new(&busy).unwrap();
        let n: usize = d.strokes.iter().map(|s| s.points.len()).sum();
        assert!(d.strokes.len() == Drawing::STROKES && n <= Drawing::POINTS, "{n}");
        assert!(d.secs(1.0, 3.0) == 3.0);
    }
}
