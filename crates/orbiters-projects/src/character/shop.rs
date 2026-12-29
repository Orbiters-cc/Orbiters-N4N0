//! Where an avatar's pictures are made, by as many threads as there may be: each thing as soon as what it is made of is there. A
//! material does not wait for the files of the others, and a large one is painted by all who have nothing else to do.
use super::*;
use orbiters_core::locks::*;
use files::{Came, From, Made, One};
use std::collections::{BinaryHeap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

type Work<'a> = Box<dyn FnOnce(&Crew<'a>) + Send + 'a>;

/// Something to do: what is most urgent first, else what was asked for first.
struct Task<'a>(u64, std::cmp::Reverse<usize>, Work<'a>);
impl PartialEq for Task<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for Task<'_> {}
impl PartialOrd for Task<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Task<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.0, self.1).cmp(&(other.0, other.1))
    }
}

/// Threads and what they have to do; what is done may bring more of it.
struct Crew<'a>(Mutex<Board<'a>>, Condvar);
#[derive(Default)]
struct Board<'a> {
    todo: BinaryHeap<Task<'a>>,
    asked: usize,
    busy: usize,
}

impl<'a> Crew<'a> {
    fn add(&self, urgent: u64, work: impl FnOnce(&Crew<'a>) + Send + 'a) {
        let mut board = self.0.locked();
        board.asked += 1;
        let at = std::cmp::Reverse(board.asked);
        board.todo.push(Task(urgent, at, Box::new(work)));
        drop(board);
        self.1.notify_one();
    }

    /// Until nothing is left and nobody can bring more.
    fn work(&self, limits: &Limits) {
        /// Also when one of them panics the others are not left waiting.
        struct Busy<'c, 'a>(&'c Crew<'a>);
        impl Drop for Busy<'_, '_> {
            fn drop(&mut self) {
                let mut board = self.0 .0.locked();
                board.busy -= 1;
                if board.busy == 0 && board.todo.is_empty() {
                    self.0 .1.notify_all();
                }
            }
        }
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, limits.threads.max(1));
        // The language of the one who asked, for what goes wrong in these threads too.
        let language = orbiters_i18n::language();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    limits.lower_priority();
                    loop {
                        let mut board = self.0.locked();
                        let Task(_, _, work) = loop {
                            if let Some(task) = board.todo.pop() {
                                break task;
                            }
                            if board.busy == 0 {
                                return;
                            }
                            board = self.1.wait_locked(board);
                        };
                        board.busy += 1;
                        drop(board);
                        let _busy = Busy(self);
                        orbiters_i18n::in_language(language, || work(self));
                    }
                });
            }
        });
    }
}

/// All that is to be made.
pub(super) struct Order<'a> {
    pub files: Vec<(One, From<'a>)>,
    /// How many pictures of their own come out of the files.
    pub plain: usize,
    /// None in these: it was kept.
    pub paints: Vec<Option<&'a paint::Job>>,
    pub maps: Vec<Option<&'a surface::Surface>>,
    pub eyes: Vec<(usize, &'a eyes::Eye)>,
    pub meshes: &'a [Mesh],
}

/// And what came of it, each in its place.
pub(super) struct Done {
    pub plain: Vec<Option<Made<Picture>>>,
    pub paints: Vec<Option<paint::Done>>,
    pub maps: Vec<Option<Result<Picture>>>,
    pub eyes: Vec<Option<eyes::Painted>>,
    /// The layers that could not be read, and what is said of them.
    pub lost: HashSet<String>,
    pub missing: Vec<String>,
}

/// A thing to be made of files, and how many of them are still on their way.
struct Pending {
    files: Vec<usize>,
    left: AtomicUsize,
}
impl Pending {
    fn of(files: Vec<usize>) -> Self {
        Self { left: AtomicUsize::new(files.len()), files }
    }
}

struct Shop<'a> {
    order: &'a Order<'a>,
    limits: &'a Limits,
    layers: Vec<OnceLock<Made<paint::Decoded>>>,
    sources: Vec<OnceLock<Made<image::RgbaImage>>>,
    plain: Vec<OnceLock<Made<Picture>>>,
    paints: Vec<Pending>,
    bases: Vec<OnceLock<Result<(Option<Picture>, Option<[f32; 4]>)>>>,
    glows: Vec<OnceLock<Result<(Option<Picture>, [f32; 3])>>>,
    maps: Vec<Pending>,
    mapped: Vec<OnceLock<Result<Picture>>>,
    eyes: Vec<OnceLock<Result<eyes::Painted>>>,
    /// One of the files is not one that is there soon.
    gave_up: AtomicBool,
}

/// How urgent each kind is: what frees the most memory and what others wait for is done first. The files that wait for memory come
/// after all that hold some, or nobody would ever give it back.
const PAINT: u64 = 3 << 40;
const HELD: u64 = 2 << 40;
const OTHER: u64 = 1 << 40;

fn empty<T>(n: usize) -> Vec<OnceLock<T>> {
    (0..n).map(|_| OnceLock::new()).collect()
}

/// Makes it. None when it was to be made of what is there soon ([`From::Soon`]), and that is not enough.
pub(super) fn make(order: &Order, limits: &Limits) -> Result<Option<Done>> {
    let place = |guid: &str, frame: u32| order.files.iter().position(|(one, _)| one.is(guid, frame));
    let paints = order.paints.iter().map(|job| {
        let mut files: Vec<usize> = job.iter().flat_map(|j| j.files()).filter_map(|(guid, frame, _)| place(guid, frame)).collect();
        files.sort_unstable();
        files.dedup();
        Pending::of(files)
    });
    let maps = order.maps.iter().map(|job| {
        let mut files: Vec<usize> = job.iter().flat_map(|j| j.files()).filter_map(|guid| place(guid, 0)).collect();
        files.sort_unstable();
        files.dedup();
        Pending::of(files)
    });
    let shop = Shop {
        limits,
        layers: empty(order.files.len()),
        sources: empty(order.files.len()),
        plain: empty(order.plain),
        paints: paints.collect(),
        bases: empty(order.paints.len()),
        glows: empty(order.paints.len()),
        maps: maps.collect(),
        mapped: empty(order.maps.len()),
        eyes: empty(order.eyes.len()),
        gave_up: AtomicBool::new(false),
        order,
    };
    {
        let shop = &shop;
        let crew = Crew(Mutex::default(), Condvar::new());
        for (i, (one, from)) in order.files.iter().enumerate() {
            crew.add(if from.holds_room() { HELD } else { from.bytes().min(OTHER - 1) }, move |crew| shop.file(crew, i, one, from));
        }
        for i in 0..order.eyes.len() {
            crew.add(OTHER, move |_| shop.eye(i));
        }
        for (i, waits) in shop.paints.iter().enumerate().filter(|(i, w)| order.paints[*i].is_some() && w.files.is_empty()) {
            let _ = waits;
            shop.paint(&crew, i);
        }
        for i in (0..order.maps.len()).filter(|&i| order.maps[i].is_some() && shop.maps[i].files.is_empty()) {
            crew.add(OTHER, move |_| shop.map(i));
        }
        crew.work(limits);
    }
    limits.check("painting avatar materials")?;
    if shop.gave_up.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let mut done = Done { plain: vec![], paints: vec![], maps: vec![], eyes: vec![], lost: HashSet::new(), missing: vec![] };
    for ((one, _), layer) in order.files.iter().zip(shop.layers) {
        if let Some(Err(e)) = layer.into_inner() {
            done.missing.push(format!("Picture {}: {e}", one.guid()));
            done.lost.insert(one.guid().into());
        }
    }
    done.plain = shop.plain.into_iter().map(OnceLock::into_inner).collect();
    for (base, glow) in shop.bases.into_iter().zip(shop.glows) {
        done.paints.push(match (base.into_inner().transpose()?, glow.into_inner().transpose()?) {
            (Some((base, color)), Some((glow, emission))) => Some(paint::Done { base, color, glow, emission }),
            _ => None,
        });
    }
    done.maps = shop.mapped.into_iter().map(OnceLock::into_inner).collect();
    done.eyes = shop.eyes.into_iter().map(|e| e.into_inner().transpose()).collect::<Result<_>>()?;
    Ok(Some(done))
}

impl<'a> Shop<'a> {
    fn over(&self) -> bool {
        self.gave_up.load(Ordering::Relaxed) || self.limits.check("").is_err()
    }

    fn file(&'a self, crew: &Crew<'a>, i: usize, one: &One, from: &From) {
        if self.over() {
            return;
        }
        let soon = one.made(from, self.limits, |came| match came {
            Came::Layer(layer) => {
                let _ = self.layers[i].set(layer);
                for (k, waits) in self.paints.iter().enumerate().filter(|(_, w)| w.files.contains(&i)) {
                    if waits.left.fetch_sub(1, Ordering::AcqRel) == 1 {
                        self.paint(crew, k);
                    }
                }
            }
            Came::Map(map) => {
                let _ = self.sources[i].set(map);
                for (k, waits) in self.maps.iter().enumerate().filter(|(_, w)| w.files.contains(&i)) {
                    if waits.left.fetch_sub(1, Ordering::AcqRel) == 1 {
                        crew.add(OTHER, move |_| self.map(k));
                    }
                }
            }
            Came::Plain(at, picture) => drop(self.plain[at].set(picture)),
        });
        if !soon {
            self.gave_up.store(true, Ordering::Relaxed);
        }
    }

    /// Its files are all there.
    fn paint(&'a self, crew: &Crew<'a>, i: usize) {
        let Some(job) = self.order.paints[i] else { return };
        let mut pics = paint::Pictures::default();
        for &file in &self.paints[i].files {
            if let (one, Some(Ok(layer))) = (&self.order.files[file].0, self.layers[file].get()) {
                pics.add(one.guid(), one.frame(), layer);
            }
        }
        let painting = Arc::new(job.begin(pics));
        let urgent = PAINT + u64::from(job.weight());
        self.bands(crew, urgent, &painting, painting.base_bands(), paint::Painting::base_band, paint::Painting::base_done, &self.bases[i]);
        self.bands(crew, urgent, &painting, painting.glow_bands(), paint::Painting::glow_band, paint::Painting::glow_done, &self.glows[i]);
    }

    /// Each band by whoever is free, and the whole by whoever is last.
    #[allow(clippy::too_many_arguments)]
    fn bands<T: Send + 'a, R: Send + Sync>(
        &'a self,
        crew: &Crew<'a>,
        urgent: u64,
        painting: &Arc<paint::Painting<'a>>,
        count: u32,
        band: fn(&paint::Painting<'a>, u32) -> T,
        whole: fn(&paint::Painting<'a>, Vec<T>) -> R,
        to: &'a OnceLock<R>,
    ) {
        if count == 0 {
            let painting = painting.clone();
            return crew.add(urgent, move |_| drop(to.set(whole(&painting, vec![]))));
        }
        let made = Arc::new(((0..count).map(|_| Mutex::new(None)).collect::<Vec<Mutex<Option<T>>>>(), AtomicUsize::new(count as usize)));
        for i in 0..count {
            let (painting, made) = (painting.clone(), made.clone());
            crew.add(urgent, move |_| {
                if self.over() {
                    return;
                }
                *made.0[i as usize].locked() = Some(band(&painting, i));
                if made.1.fetch_sub(1, Ordering::AcqRel) == 1 {
                    let bands = made.0.iter().filter_map(|m| m.locked().take()).collect();
                    let _ = to.set(whole(&painting, bands));
                }
            });
        }
    }

    fn map(&self, i: usize) {
        let Some(job) = self.order.maps[i].filter(|_| !self.over()) else { return };
        let _t = takes("      a surface made");
        let source = |guid: &str| self.maps[i].files.iter().find(|&&f| self.order.files[f].0.is(guid, 0)).and_then(|&f| self.sources[f].get());
        let _ = self.mapped[i].set(job.paint(source));
    }

    fn eye(&self, i: usize) {
        if self.over() {
            return;
        }
        let _t = takes("      an eye painted");
        let (material, eye) = self.order.eyes[i];
        let uvs = self.order.meshes.iter().flat_map(|m| {
            let of = m.submeshes.iter().filter(move |s| s.material == material);
            of.flat_map(|s| &m.indices[s.first as usize..(s.first + s.count) as usize]).map(|&v| m.uvs[v as usize])
        });
        let _ = self.eyes[i].set(eye.paint(uvs, self.limits));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_work_brings_is_done_too_and_the_urgent_first() {
        for threads in [1, 7] {
            let seen = Mutex::new(vec![]);
            let limits = Limits { threads, ..Limits::default() };
            let crew = Crew(Mutex::default(), Condvar::new());
            for i in 0..50u64 {
                let seen = &seen;
                crew.add(i % 5, move |crew| {
                    seen.locked().push((i % 5, i));
                    for more in 0..3 {
                        crew.add(10, move |_| seen.locked().push((10, i * 3 + more)));
                    }
                });
            }
            crew.work(&limits);
            drop(crew);
            let seen = seen.into_inner().unwrap();
            assert_eq!(seen.iter().filter(|s| s.0 < 10).count(), 50);
            assert_eq!(seen.iter().filter(|s| s.0 == 10).map(|s| s.1).collect::<HashSet<_>>().len(), 150);
            if threads == 1 {
                let order: Vec<_> = seen.iter().filter(|s| s.0 < 10).copied().collect();
                let mut sorted = order.clone();
                sorted.sort_by_key(|s| (std::cmp::Reverse(s.0), s.1));
                assert_eq!(order, sorted);
                assert_eq!(seen[1..4], [(10, 12), (10, 13), (10, 14)]);
            }
        }
    }

    #[test]
    #[should_panic]
    fn one_that_panics_leaves_nobody_waiting() {
        let crew = Crew(Mutex::default(), Condvar::new());
        crew.add(1, |_| panic!("on purpose"));
        crew.add(0, |_| {});
        crew.work(&Limits { threads: 3, ..Limits::default() });
    }
}
