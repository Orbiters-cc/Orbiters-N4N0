//! What it put elsewhere, and where that was: all of it can be put back, by one press, as it goes home, and after a crash the next time.
//! Every place is on the disk before the thing leaves it. What somebody moved since is theirs, and stays there.
//!
//! The desktop's list of icons may take its time, and so may the disk: both are a thread's own ([`Places::hands`]), which also carries
//! everything back, one after the other; the avatar's pictures wait for none of it.
use super::desk::{Call, answers, born, held, is_away, may, set_window, whole_rect};
use super::icons::{List, View};
use crate::prank::{Icons, Thing};
use crate::world::P;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Where something was before it was first moved, and where it was left last: a window's corner, the middle of an icon's picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    was: [i32; 2],
    left: [i32; 2],
    on: Way,
    /// Whose window it is, and since when that program runs: numbers of windows are used again.
    of: (u32, u64),
    /// It was left in the middle of what `on` says, and nobody has looked since where it really is: by a program before this one, or it did
    /// not answer on its way back. (Not on the disk: whatever is read from there is that.)
    before: bool,
}
/// What is done with it now: what a crash leaves behind is somewhere near that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Nothing: it is where it was left.
    None,
    /// The avatar has it: it is near where it was left as this was written, which is done again every [`STEP`] pixels.
    Held,
    /// It glides back, straight from where it was left to where it was.
    Back,
}
type Out = HashMap<Thing, Place>;
/// An icon's, and a window's (which is told a little later).
const STEP: [i32; 2] = [24, 40];

/// Everything as a file. No names: numbers of windows, icons and places.
fn written(of: &Out) -> String {
    let mut all: Vec<String> = of
        .iter()
        .map(|(t, q)| {
            let (kind, id) = match t {
                Thing::Pane(id) => ("window", id),
                Thing::Icon(id) => ("icon", id),
            };
            format!("{kind} {id} {} {} {} {} {} {} {}\n", q.was[0], q.was[1], q.left[0], q.left[1], q.on as u8, q.of.0, q.of.1)
        })
        .collect();
    all.sort();
    all.concat()
}
/// The same back; a line that is not whole is left out.
fn read(file: &str) -> Out {
    file.lines()
        .filter_map(|l| {
            let mut w = l.split(' ');
            let kind = w.next()?;
            let id: u64 = w.next()?.parse().ok()?;
            let n: Vec<i64> = w.map(|x| x.parse().ok()).collect::<Option<_>>()?;
            let &[a, b, c, d, on, process, born] = n.as_slice() else { return None };
            let to = |a: i64, b: i64| Some([i32::try_from(a).ok()?, i32::try_from(b).ok()?]);
            let thing = match kind {
                "window" => Thing::Pane(id),
                "icon" => Thing::Icon(id),
                _ => return None,
            };
            Some((thing, Place { was: to(a, b)?, left: to(c, d)?, on: match on { 0 => Way::None, 1 => Way::Held, 2 => Way::Back, _ => return None }, of: (u32::try_from(process).ok()?, born as u64), before: true }))
        })
        .collect()
}
/// Whether something that is at `now` is where the avatar left it: if not, somebody has moved it since. What was left in
/// the middle of it is near that, or on its way back.
fn is_ours(t: Thing, q: &Place, now: [i32; 2]) -> bool {
    let far = |a: [i32; 2], by: [i32; 2]| (a[0] - now[0]).abs() <= by[0] && (a[1] - now[1]).abs() <= by[1];
    far(q.left, [2; 2])
        || q.before && match (q.on, t) {
            (Way::None, _) => false,
            // (Windows only ever along the ground.)
            (Way::Held, Thing::Pane(_)) => far(q.left, [2 * STEP[1] + 20, 2]),
            (Way::Held, Thing::Icon(_)) => far(q.left, [STEP[0] + 12; 2]),
            (Way::Back, _) => {
                let (a, b) = ([0, 1].map(|i| (q.was[i] - q.left[i]) as f32), [0, 1].map(|i| (now[i] - q.left[i]) as f32));
                let k = ((a[0] * b[0] + a[1] * b[1]) / (a[0] * a[0] + a[1] * a[1]).max(1.0)).clamp(0.0, 1.0);
                (b[0] - k * a[0]).hypot(b[1] - k * a[1]) <= 3.0
            }
        }
}

/// What the thread shares with the avatar's.
#[derive(Default)]
struct Shared {
    out: Mutex<Out>,
    /// A game runs: nothing is moved.
    game: AtomicBool,
    /// How many times it was to be written down, and how many times it was.
    told: AtomicU64,
    kept: AtomicU64,
}
impl Shared {
    fn with<T>(&self, f: impl FnOnce(&mut Out) -> T) -> T {
        f(&mut self.out.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

enum Do {
    /// What icons there are.
    Look,
    Put(u64, [i32; 2]),
    /// It has let go of this icon: where Windows has it now is where it was left.
    Rests(u64),
    Keep,
    /// Each to where it was, softly or at once.
    Back { of: Vec<Thing>, softly: bool },
    End,
}
struct Hands {
    to: Sender<Do>,
    found: Receiver<Icons>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// How the thread works: where it gets the icons from, and where it writes.
#[derive(Clone, Default)]
pub struct Means {
    pub icons: Option<View>,
    pub file: Option<PathBuf>,
}

/// Each thing glides back in so long, the next one begins so much after it.
const GLIDES: f32 = 0.42;
const APART: f32 = 0.13;

struct Worker {
    shared: Arc<Shared>,
    means: Means,
    list: Option<List>,
    com: bool,
    /// Where each was left as that was written last.
    wrote: HashMap<Thing, [i32; 2]>,
}
impl Worker {
    fn keep(&mut self) {
        let told = self.shared.told.load(Ordering::Acquire);
        let (of, wrote) = self.shared.with(|o| (written(o), o.iter().map(|(t, q)| (*t, q.left)).collect()));
        let ok = match &self.means.file {
            None => true,
            Some(f) if of.is_empty() => !f.exists() || std::fs::remove_file(f).is_ok(),
            // (Whole or not at all.)
            Some(f) => {
                let next = f.with_extension("new");
                f.parent().is_none_or(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(&next, of).is_ok() && std::fs::rename(&next, f).is_ok()
            }
        };
        // (Not written: nothing is moved then.)
        if ok {
            self.wrote = wrote;
            self.shared.kept.store(told, Ordering::Release);
        }
    }
    fn look(&mut self) -> Icons {
        self.list = None;
        let Some(view) = self.means.icons.as_ref().filter(|_| !self.stopped()) else { return Icons::default() };
        if !std::mem::replace(&mut self.com, true) {
            use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
            // SAFETY: this thread's own; it has no window that somebody would wait for.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        }
        match List::read(view) {
            Ok(Some((list, icons))) => {
                self.list = Some(list);
                icons
            }
            _ => Icons::default(),
        }
    }
    fn stopped(&self) -> bool {
        self.shared.game.load(Ordering::Acquire)
    }
    fn at(&self, t: Thing, q: &Place) -> Option<[i32; 2]> {
        match t {
            Thing::Pane(id) => whole_rect(id).filter(|_| born(id) == Some(q.of)),
            Thing::Icon(id) => self.list.as_ref()?.place(id),
        }
    }
    /// Whether it is gone for good; and whether nobody can say now where it is or will be: it does not answer, or is down on the taskbar.
    fn is_gone(&self, t: Thing, q: &Place) -> bool {
        matches!(t, Thing::Pane(id) if born(id) != Some(q.of))
    }
    fn is_silent(&self, t: Thing) -> bool {
        match t {
            Thing::Pane(id) => is_away(id) || !answers(id, 1000),
            Thing::Icon(id) => self.list.as_ref().is_none_or(|l| l.place(id).is_none()),
        }
    }
    fn put(&self, t: Thing, to: [i32; 2]) {
        match t {
            Thing::Pane(id) => set_window(id, to),
            Thing::Icon(id) => {
                if let Some(l) = &self.list {
                    let _ = l.put(id, to);
                }
            }
        }
    }
    fn back(&mut self, mut of: Vec<Thing>, softly: bool) {
        if of.iter().any(|t| matches!(t, Thing::Icon(_))) {
            // (Anew: the desktop may have started again since, and the list from before says nothing then.)
            self.look();
            if self.list.is_none() {
                // No list now: they are kept in mind for the next time.
                of.retain(|t| !matches!(t, Thing::Icon(_)));
            }
        }
        // Those that are still where they were left; the others are somebody's own by now.
        let mut ways: Vec<(f32, Thing, Place, [i32; 2])> = vec![];
        for t in of {
            let Some(q) = self.shared.with(|o| o.get(&t).copied()) else { continue };
            // (Nobody sees where it is now: once it is back on the desktop.)
            if let Thing::Pane(id) = t && born(id) == Some(q.of) && is_away(id) {
                continue;
            }
            match self.at(t, &q) {
                Some(now) if is_ours(t, &q, now) => ways.push((ways.len() as f32 * APART, t, q, now)),
                _ => self.shared.with(|o| { o.remove(&t); }),
            }
        }
        self.shared.with(|o| {
            for (_, t, _, now) in &ways {
                o.entry(*t).and_modify(|q| (q.left, q.on, q.before) = (*now, Way::Back, false));
            }
        });
        if !ways.is_empty() {
            self.keep();
        }
        let begun = Instant::now();
        let mut late = 0.0;
        let mut last: HashMap<Thing, [i32; 2]> = HashMap::new();
        while !ways.is_empty() {
            if self.stopped() {
                // (A game: what is on its way waits where it is.)
                self.shared.with(|o| {
                    for (_, t, ..) in &ways {
                        o.entry(*t).and_modify(|q| (q.on, q.before) = (Way::Back, true));
                    }
                });
                break;
            }
            // (Somebody has the mouse down: what they hold is not pulled out of their hand.)
            if held() {
                let from = Instant::now();
                std::thread::sleep(Duration::from_millis(30));
                late += from.elapsed().as_secs_f32();
                continue;
            }
            let t = begun.elapsed().as_secs_f32() - late;
            ways.retain(|(begins, thing, q, from)| {
                let x = if softly { (t - begins) / GLIDES } else { 1.0 };
                if x <= 0.0 {
                    return true;
                }
                let k = { let x = x.min(1.0); x * x * (3.0 - 2.0 * x) };
                let to = [0, 1].map(|i| from[i] + ((q.was[i] - from[i]) as f32 * k).round() as i32);
                let off = |by: [i32; 2], most: i32| self.at(*thing, q).is_none_or(|now| (now[0] - by[0]).abs().max((now[1] - by[1]).abs()) > most);
                // Taken on the way, or slow to follow.
                let astray = last.get(thing).is_some_and(|l| off(*l, 60));
                if !astray {
                    self.put(*thing, to);
                    last.insert(*thing, to);
                    if x < 1.0 {
                        return true;
                    }
                }
                // It is forgotten once it is seen there, is gone, or is somebody's: one that does not answer is kept in mind.
                if (astray || off(q.was, 2)) && !self.is_gone(*thing, q) && self.is_silent(*thing) {
                    self.shared.with(|o| { o.entry(*thing).and_modify(|q| (q.on, q.before) = (Way::Back, true)); });
                    return false;
                }
                // (It has answered: whatever it had yet to do is done.)
                if astray && last.get(thing).is_some_and(|l| !off(*l, 60)) {
                    return true;
                }
                self.shared.with(|o| { o.remove(thing); });
                false
            });
            std::thread::sleep(Duration::from_millis(7));
        }
        self.keep();
    }

    fn run(mut self, asked: &Receiver<Do>, found: &Sender<Icons>) {
        while let Ok(first) = asked.recv() {
            // Of an icon's places only the last one counts.
            let mut all = vec![first];
            all.extend(asked.try_iter());
            let mut puts: HashMap<u64, [i32; 2]> = HashMap::new();
            for d in all {
                if let Do::Put(id, to) = d {
                    puts.insert(id, to);
                    continue;
                }
                self.puts(&mut puts);
                match d {
                    Do::Look => {
                        let _ = found.send(self.look());
                    }
                    Do::Rests(id) => {
                        if let Some(at) = self.list.as_ref().and_then(|l| l.place(id)) {
                            self.shared.with(|o| { o.entry(Thing::Icon(id)).and_modify(|q| q.left = at); });
                        }
                    }
                    Do::Keep => self.keep(),
                    Do::Back { of, softly } => self.back(of, softly),
                    Do::Put(..) => {}
                    Do::End => return,
                }
            }
            self.puts(&mut puts);
        }
    }
    fn puts(&mut self, all: &mut HashMap<u64, [i32; 2]>) {
        for (id, to) in all.drain() {
            if !self.stopped() {
                // (Written before it is there.)
                if self.wrote.get(&Thing::Icon(id)).is_none_or(|w| (w[0] - to[0]).abs().max((w[1] - to[1]).abs()) > STEP[0]) {
                    self.keep();
                }
                self.put(Thing::Icon(id), to);
            }
        }
    }
}

#[derive(Default)]
pub struct Places {
    shared: Arc<Shared>,
    means: Means,
    hands: Option<Hands>,
    /// What was let go of while a game ran: back as soon as that is over.
    owed: Vec<Thing>,
    /// When it was seen to last that nothing stays behind, and how many times in vain.
    seen_to: Option<(Instant, u32)>,
}
impl Places {
    /// What a program before this one left out of its place is known from the start.
    pub fn new(means: Means) -> Self {
        let was = means.file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).map(|s| read(&s)).unwrap_or_default();
        let new = Self { means, ..Self::default() };
        new.shared.with(|o| *o = was);
        new
    }
    pub fn any(&self) -> bool {
        self.shared.with(|o| !o.is_empty())
    }
    pub fn out(&self) -> Vec<Thing> {
        self.shared.with(|o| o.keys().copied().collect())
    }
    fn hands(&mut self) -> &Hands {
        self.hands.get_or_insert_with(|| {
            let ((to, asked), (tell, found)) = (channel(), channel());
            let (shared, means) = (self.shared.clone(), self.means.clone());
            // (Made there: the shell's objects stay on the thread that asked for them.)
            let work = move || Worker { shared, means, list: None, com: false, wrote: HashMap::new() }.run(&asked, &tell);
            Hands { to, found, thread: std::thread::Builder::new().name("buddy-hands".into()).spawn(work).ok() }
        })
    }
    fn ask(&mut self, d: Do) {
        let _ = self.hands().to.send(d);
    }
    fn keep(&mut self) {
        self.shared.told.fetch_add(1, Ordering::AcqRel);
        self.ask(Do::Keep);
    }
    /// Everything there is to know is on the disk.
    pub fn is_kept(&self) -> bool {
        self.shared.kept.load(Ordering::Acquire) >= self.shared.told.load(Ordering::Acquire)
    }
    /// Asks what icons there are ([`Places::found`]).
    pub fn look(&mut self) {
        self.ask(Do::Look);
    }
    pub fn found(&self) -> Option<Icons> {
        self.hands.as_ref()?.found.try_iter().last()
    }

    /// It is about to move this one: where it is now is remembered, for good.
    pub fn begins(&mut self, t: Thing, at: Option<P>) {
        let now = match t {
            Thing::Pane(id) => whole_rect(id),
            Thing::Icon(_) => at.map(|q| [q.x.round() as i32, q.y.round() as i32]),
        };
        let Some(now) = now else { return };
        let of = if let Thing::Pane(id) = t { born(id).unwrap_or_default() } else { (0, 0) };
        self.shared.with(|o| {
            let q = o.entry(t).or_insert(Place { was: now, left: now, on: Way::Held, of, before: false });
            // (Somebody put it elsewhere since: that is its place now.)
            if !is_ours(t, q, now) {
                *q = Place { was: now, left: now, on: Way::Held, of, before: false };
            }
            (q.left, q.on, q.before) = (now, Way::Held, false);
        });
        self.keep();
    }
    /// A window's seen left side goes to `x`. Nothing else of it changes.
    pub fn pane(&mut self, id: u64, x: i32) {
        if !may(Call::Move) || held() || !self.is_kept() || !self.shared.with(|o| o.contains_key(&Thing::Pane(id))) {
            return;
        }
        super::desk::slide(id, x);
        if let Some(now) = whole_rect(id)
            && self.shared.with(|o| o.get_mut(&Thing::Pane(id)).is_some_and(|q| (q.left[0] - now[0]).abs() > STEP[1] && { q.left = now; true }))
        {
            self.ask(Do::Keep);
        }
    }
    pub fn icon(&mut self, id: u64, mid: P) {
        if may(Call::Move) && self.is_kept() && self.shared.with(|o| o.contains_key(&Thing::Icon(id))) {
            self.shared.with(|o| { o.entry(Thing::Icon(id)).and_modify(|q| q.left = [mid.x.round() as i32, mid.y.round() as i32]); });
            self.ask(Do::Put(id, [mid.x.round() as i32, mid.y.round() as i32]));
        }
    }
    /// It has let go of it, there.
    pub fn done(&mut self, t: Thing) {
        let now = match t {
            Thing::Pane(id) => whole_rect(id),
            Thing::Icon(id) => {
                self.ask(Do::Rests(id));
                None
            }
        };
        self.shared.with(|o| {
            if let Some(q) = o.get_mut(&t) {
                (q.left, q.on) = (now.unwrap_or(q.left), Way::None);
                if q.left == q.was {
                    o.remove(&t);
                }
            }
        });
        self.keep();
    }
    /// The person took it: it is where they want it.
    pub fn theirs(&mut self, t: Thing) {
        self.shared.with(|o| { o.remove(&t); });
        self.keep();
    }
    /// These where they were, softly, but for those somebody has moved since. While a game runs they are kept in mind.
    pub fn back(&mut self, of: Vec<Thing>) {
        if of.is_empty() || !self.any() {
            return;
        }
        self.lets_go(&of);
        if !may(Call::Move) {
            self.owed.extend(of);
            return;
        }
        self.ask(Do::Back { of, softly: true });
    }
    /// The avatar has these in its hands no more. (What a program before this one had in its own stays as that wrote it, until it was seen
    /// where it is: how far from there it may be hangs on it.)
    fn lets_go(&self, of: &[Thing]) {
        self.shared.with(|o| {
            for q in o.iter_mut().filter(|(t, q)| of.contains(t) && !q.before) {
                q.1.on = Way::None;
            }
        });
    }
    /// Also what a program before this one left elsewhere, as it ended in the middle of it.
    pub fn all_back(&mut self) {
        self.back(self.out());
    }
    /// A game runs, or no more.
    pub fn game(&mut self, on: bool) {
        self.shared.game.store(on, Ordering::Release);
        if !on {
            let owed = std::mem::take(&mut self.owed);
            self.back(owed);
        }
    }
    /// It moves nothing any more: what could not go back yet, a window that was away or a desktop that did not answer, goes as soon as
    /// it can; and then nobody needs its thread.
    pub fn rests(&mut self) {
        let n = self.seen_to.map_or(0, |s| s.1);
        if !self.any() {
            self.seen_to = None;
        } else if self.owed.is_empty() && self.seen_to.is_none_or(|s| s.0.elapsed() > Duration::from_secs(6 << n.min(6))) {
            self.seen_to = Some((Instant::now(), n + 1));
            self.all_back();
        }
        if !self.any() && self.is_kept() && let Some(h) = self.hands.take() {
            let _ = h.to.send(Do::End);
        }
    }
    /// Everything back at once: the program ends. (Not while a game runs: it is on the disk for the next time.)
    pub fn ends(&mut self) {
        if self.any() && may(Call::Move) && !self.shared.game.load(Ordering::Acquire) {
            let all = self.out();
            self.lets_go(&all);
            self.ask(Do::Back { of: all, softly: false });
        }
        let Some(mut h) = self.hands.take() else { return };
        let _ = h.to.send(Do::End);
        // (A desktop that does not answer is not waited for: what is left is put back the next time.)
        let by = Instant::now() + Duration::from_secs(3);
        while h.thread.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < by {
            std::thread::sleep(Duration::from_millis(5));
        }
        if let Some(t) = h.thread.take().filter(|t| t.is_finished()) {
            let _ = t.join();
        }
    }
}

/// Whether something is still out of its place from a program that ended before it could put it back.
pub fn left(file: &Path) -> bool {
    file.metadata().is_ok_and(|m| m.len() > 0)
}
/// Puts back what a program before this one left elsewhere and could not put back itself, and forgets about it. Takes a moment: for a
/// thread. How many there were, and how many of them are out of their places still: their desktop does not answer.
pub fn put_back(means: Means) -> (usize, usize) {
    let p = Places::new(means);
    let all = p.out();
    let n = all.len();
    let mut w = Worker { shared: p.shared.clone(), means: p.means.clone(), list: None, com: false, wrote: HashMap::new() };
    w.back(all, true);
    (n, p.out().len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(was: [i32; 2], left: [i32; 2], on: Way) -> Place {
        Place { was, left, on, of: (4711, 133_801_234_567_890_123), before: true }
    }
    #[test]
    fn what_is_out_of_its_place_is_written_down_and_read_again() {
        let out: Out = [(Thing::Pane(66_312), place([-1800, 40], [-1700, 40], Way::Back)), (Thing::Icon(u64::MAX), place([13, 2], [913, 802], Way::Held))].into();
        assert_eq!(read(&written(&out)), out);
        assert!(read("").is_empty());
        // Half a file, or somebody else's.
        assert_eq!(read(&format!("{}icon 5 1 2\nwindow x 1 2 3 4 0 0 0\nicon 5 1 2 3 4 9 0 0\nhello\n", written(&out))), out);
    }
    /// What somebody moved since is theirs: it is not put back.
    #[test]
    fn only_what_is_where_it_was_left_is_put_back() {
        // (After a program that ended in the middle of it; and in this one's own time.)
        let ours = |t: Thing, q: &Place, now| (is_ours(t, q, now), is_ours(t, &Place { before: false, ..*q }, now));
        let (pane, icon) = (Thing::Pane(1), Thing::Icon(1));
        let q = place([100, 50], [220, 50], Way::None);
        assert_eq!((ours(pane, &q, [220, 50]), ours(pane, &q, [221, 49])), ((true, true), (true, true)));
        for now in [[260, 50], [220, 90], [100, 50]] {
            assert_eq!(ours(pane, &q, now), (false, false), "{now:?}");
        }
        // The program ended with it in the avatar's hands: near where that was written last, or it is somebody's.
        let q = place([100, 50], [220, 50], Way::Held);
        assert_eq!(ours(pane, &q, [300, 50]), (true, false));
        assert!(!is_ours(pane, &q, [420, 50]) && !is_ours(pane, &q, [260, 90]));
        assert!(is_ours(icon, &q, [240, 80]) && !is_ours(icon, &q, [296, 50]), "the next place of the grid is somebody's");
        // Or as it glided back: on that way.
        let q = place([100, 50], [500, 450], Way::Back);
        assert!(is_ours(icon, &q, [300, 250]) && is_ours(icon, &q, [100, 50]));
        assert!(!is_ours(icon, &q, [300, 300]) && !is_ours(icon, &q, [540, 490]));
    }
    /// A program ended in the middle of a pull. The next one may have to wait before it can put the window back (a game, a desktop that
    /// does not answer), and is asked more than once: it goes back all the same. (A window of this test's own that is never shown.)
    #[test]
    fn what_a_program_before_left_goes_back_however_late() {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let name: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a window of this thread's own, and its messages.
        let w = unsafe { CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, name.as_ptr(), name.as_ptr(), WS_POPUP, 813, 900, 60, 40, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null()) };
        assert!(!w.is_null());
        let id = w as u64;
        let of = born(id).expect("this program runs");
        let (dir, moves) = (std::env::temp_dir().join(format!("n4n0-late-{}", std::process::id())), |to: [i32; 2]| set_window(id, to));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("places");
        // (Told at 817, it was pulled on to 813.) A second one the person has taken further since.
        for (at, goes) in [(813, 900), (600, 600)] {
            moves([at, 900]);
            std::fs::write(&file, written(&[(Thing::Pane(id), Place { was: [900, 900], left: [817, 900], on: Way::Held, of, before: false })].into())).unwrap();
            let mut p = Places::new(Means { icons: None, file: Some(file.clone()) });
            p.game(true);
            p.all_back();
            p.game(false);
            p.rests();
            p.all_back();
            assert_eq!(p.out(), vec![Thing::Pane(id)], "nothing is forgotten before anybody looked");
            // (No test asks the desktop anything: what its thread would do is done here.)
            Worker { shared: p.shared.clone(), means: p.means.clone(), list: None, com: false, wrote: HashMap::new() }.back(p.out(), true);
            assert_eq!(whole_rect(id), Some([goes, 900]));
            assert!(!p.any() && !file.exists());
        }
        // SAFETY: its own.
        unsafe { DestroyWindow(w) };
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// A window whose program does nothing for a while cannot go back then: it is kept in mind for the next time.
    #[test]
    fn a_window_that_does_not_answer_is_not_forgotten() {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let ((tell, told), (go, goes)) = (channel(), channel::<()>());
        let owner = std::thread::spawn(move || {
            let name: Vec<u16> = "STATIC\0".encode_utf16().collect();
            // SAFETY: a window of this thread's own that is never shown, and its messages.
            unsafe {
                let w = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, name.as_ptr(), name.as_ptr(), WS_POPUP, 700, 900, 60, 40, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
                tell.send(w as u64).unwrap();
                let _ = goes.recv();
                let mut m = std::mem::zeroed();
                while goes.try_recv() != Err(std::sync::mpsc::TryRecvError::Disconnected) {
                    while PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                DestroyWindow(w);
            }
        });
        let id = told.recv().unwrap();
        let p = Places::default();
        p.shared.with(|o| o.insert(Thing::Pane(id), Place { was: [900, 900], left: [700, 900], on: Way::None, of: born(id).unwrap(), before: false }));
        let mut worker = Worker { shared: p.shared.clone(), means: Means::default(), list: None, com: false, wrote: HashMap::new() };
        worker.back(p.out(), true);
        assert_eq!((p.out(), whole_rect(id)), (vec![Thing::Pane(id)], Some([700, 900])));
        // It answers again, and has done by then what it was told, or part of it.
        go.send(()).unwrap();
        assert!(answers(id, 5000));
        worker.back(p.out(), true);
        assert!(!p.any());
        assert_eq!(whole_rect(id), Some([900, 900]));
        drop(go);
        owner.join().unwrap();
    }
    /// It is on the disk before anything moves; what cannot be written is not moved; and with nothing out of its place there is no file.
    #[test]
    fn nothing_leaves_its_place_before_that_is_written_down() {
        let dir = std::env::temp_dir().join(format!("n4n0-places-{}", std::process::id()));
        let file = dir.join("places");
        let wait = |p: &Places| (0..400).any(|_| p.is_kept() || { std::thread::sleep(Duration::from_millis(5)); false });
        let mut p = Places::new(Means { icons: None, file: Some(file.clone()) });
        p.begins(Thing::Icon(7), Some(crate::world::p(40.0, 60.0)));
        assert!(wait(&p) && left(&file));
        // Ended here: the next one knows of it.
        let q = Places::new(Means { icons: None, file: Some(file.clone()) });
        assert_eq!(q.out(), vec![Thing::Icon(7)]);
        assert_eq!(q.shared.with(|o| o[&Thing::Icon(7)]), Place { was: [40, 60], left: [40, 60], on: Way::Held, of: (0, 0), before: true });
        // The person takes it: it is out of nothing any more.
        p.theirs(Thing::Icon(7));
        assert!(wait(&p) && !p.any() && !file.exists());
        p.ends();
        // A folder that cannot be: a file is in its way.
        std::fs::write(dir.join("way"), "x").unwrap();
        let mut p = Places::new(Means { icons: None, file: Some(dir.join("way").join("places")) });
        p.begins(Thing::Icon(7), Some(crate::world::p(40.0, 60.0)));
        std::thread::sleep(Duration::from_millis(150));
        assert!(!p.is_kept());
        p.ends();
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// Moved a second time, it still goes back to where it was at first; put elsewhere by the person in between, to there.
    #[test]
    fn its_first_place_is_the_one_it_goes_back_to() {
        let at = |x: f32| Some(crate::world::p(x, 60.0));
        let was = |p: &Places| p.shared.with(|o| o[&Thing::Icon(7)].was[0]);
        let mut p = Places::default();
        p.begins(Thing::Icon(7), at(40.0));
        p.shared.with(|o| o.get_mut(&Thing::Icon(7)).unwrap().left = [240, 60]);
        p.done(Thing::Icon(7));
        p.begins(Thing::Icon(7), at(240.0));
        assert_eq!(was(&p), 40);
        p.done(Thing::Icon(7));
        p.begins(Thing::Icon(7), at(900.0));
        assert_eq!(was(&p), 900);
        p.done(Thing::Icon(7));
        assert!(!p.any(), "where it was, nothing is out of its place");
        p.ends();
    }
}
