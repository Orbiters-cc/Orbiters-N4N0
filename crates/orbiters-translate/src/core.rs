//! Live translation without SteamVR: each look's lines read, placed and followed ([`crate::pipeline`],
//! [`crate::track`]), the lines that need it sent to the translator in batches on a thread of its own (a slow model
//! never holds the reading back), translations cached by text, painted, and handed out as the quads to show now.

use crate::geometry::{self, V3};
use crate::language;
use crate::paint::{Painted, Painter, Room};
use crate::pipeline::{self, Engine, Look, Timings};
use crate::provider::{Batch, Cache, Failure, Item, Translator};
use crate::track::{Colours, Track, Tracker};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::sync::Arc;

/// Translations shown at once, at most: the most central and nearest lines first. Batch 1209: 40, as in the world (it was 20):
/// a world's staff-credits board has 25 lines in Japanese and the desktop translated the 20 nearest the middle of the window,
/// its title, its headings on the edges and a whole box beside never ("whole lines never translated").
pub const MOST_SHOWN: usize = 40;
/// World overlays are allocated on demand from SteamVR’s shared pool.
pub const MOST_WORLD_SHOWN: usize = 40;
/// Lines asked for in one request, the most central first. Small, so that a line looked at never waits behind a long
/// batch: Enzo's log of 2026-11-14 had batches of 24 lines taking 21 s on the built-in translator, and the line he looked
/// at waited for the whole batch and for its own after it. The built-in translator reads them together in one pass
/// ([`crate::builtin::Builtin::lines`]) and hands each out as it is done.
pub const MOST_IN_BATCH: usize = 6;

/// Whom the translations are for.
#[derive(Clone, Debug, PartialEq)]
pub struct Reader {
    /// The language to translate into (BCP 47).
    pub target: String,
    /// Languages also read: lines in them are left as they are.
    pub reads: Vec<String>,
}

/// How long a label may be (metres from its source's start, along it) before it covers the next line on its row: the
/// start of the nearest line after the source's middle that overlaps its row on the same surface, less a small gap.
/// Infinite with no such line (the painter caps a label's growth itself).
fn room_after<'a>(p: &crate::place::Placed, others: impl Iterator<Item = &'a crate::place::Placed>) -> f32 {
    let (x, y, z) = (geometry::axis(&p.pose, 0), geometry::axis(&p.pose, 1), geometry::axis(&p.pose, 2));
    let c = p.centre();
    let (half_w, half_h) = (0.5 * p.width, 0.5 * p.height);
    let mut room = f32::INFINITY;
    for o in others {
        let mut span = [f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY];
        let mut depth = 0.0f32;
        for corner in o.corners() {
            let v = geometry::sub(corner, c);
            let (a, b) = (geometry::dot(v, x), geometry::dot(v, y));
            span = [span[0].min(a), span[1].max(a), span[2].min(b), span[3].max(b)];
            depth = depth.max(geometry::dot(v, z).abs());
        }
        // Not on this row (a fifth of its height overlapping is a neighbour's descenders), not on its surface, or not
        // after it.
        if span[3] <= -half_h + 0.2 * p.height || span[2] >= half_h - 0.2 * p.height || depth > 0.3 || span[0] <= 0.0 {
            continue;
        }
        room = room.min(span[0] + half_w - 0.1 * p.height);
    }
    room.max(p.width)
}

/// Distances from the top and bottom of the source box to other rows on
/// the same surface. Include earlier allocated labels and every source.
fn vertical_room(p: &crate::place::Placed, leading: f32, run: f32,
    obstacles: impl Iterator<Item=crate::place::Placed>) -> [f32;2] {
    let inv=geometry::inverse(&p.pose);
    let mut room=[f32::INFINITY;2];
    let start=-p.width*0.5;
    for o in obstacles {
        let local=o.corners().map(|v|geometry::apply(&inv,v));
        if local.iter().any(|v|v[2].abs()>0.3)
            || local.iter().all(|v|v[0]<=start-leading) || local.iter().all(|v|v[0]>=start+run) { continue; }
        let ymin=local.iter().map(|v|v[1]).fold(f32::INFINITY,f32::min);
        let ymax=local.iter().map(|v|v[1]).fold(f32::NEG_INFINITY,f32::max);
        if ymin+ymax > p.height { room[0]=room[0].min(ymin-p.height*0.5); }
        if ymin+ymax < -p.height { room[1]=room[1].min(-ymax-p.height*0.5); }
    }
    room
}

/// How a flat picture's translation lies in the room round its line.
struct Fit {
    taken: Room,
    /// The room there was when it was painted, and whether its letters are as large as with all there could be.
    had: [Room; 2],
    full: bool,
    /// From its line's middle to its own, along the line and up it, metres.
    beside: [f32; 2],
}

fn beside(p: &crate::place::Placed, by: [f32; 2]) -> V3 {
    geometry::add(p.centre(), geometry::add(geometry::scale(geometry::axis(&p.pose, 0), by[0]), geometry::scale(geometry::axis(&p.pose, 1), by[1])))
}

/// Where a line's letters begin and end within its box, from its top and from its bottom, in its heights: as measured, else as a box is made about its letters.
fn letters_in(t: &Track) -> [f32; 2] {
    let made = 0.5 * (1.0 - 1.0 / crate::runs::RUN_HEIGHT);
    t.clear[0].map_or([made; 2], |c| c.letters)
}

/// The room a flat picture's translation has round its line: what is clear round it in the picture, up to half way between its letters and those of each of the other lines
/// there (`eye`: where the picture is seen from), so that two translations beside each other both fit and none lies on another line's words. Less than none where the boxes
/// lie on each other: they are fatter than their letters, most of all where lines lean. `covered`: whether a line has a translation over it.
fn flat_room(t: &Track, others: &[Track], eye: V3, covered: &dyn Fn(&Track) -> bool) -> [Room; 2] {
    let p = &t.placed;
    let letters = letters_in(t);
    let mut rooms = match t.clear {
        [Some(a), Some(b)] => [a.near.each(b.near, f32::max), a.wide.each(b.wide, f32::max)],
        [Some(a), None] => [a.near, a.wide],
        [None, _] => [Room::ANY; 2],
    };
    let (x, y, z) = (geometry::axis(&p.pose, 0), geometry::axis(&p.pose, 1), geometry::axis(&p.pose, 2));
    let c = p.centre();
    let far = geometry::dot(geometry::sub(c, eye), z);
    let high = p.height.max(1e-4);
    // What is in its box besides its letters: another line's, which that one's translation covers, or something that keeps showing (a date, a drawing).
    let mut stays = t.clear[0].map_or([0.0; 2], |c| c.others);
    for o in others.iter().filter(|o| o.id != t.id) {
        // Where its corners are seen on this line's own plane, along it and up it (`None`: behind the eye, or as good as beside it, so not in this view).
        let corners = o.placed.corners().map(|corner| {
            let ray = geometry::sub(corner, eye);
            let by = far / geometry::dot(ray, z);
            let v = geometry::sub(geometry::add(eye, geometry::scale(ray, by)), c);
            (by.is_finite() && (0.0..50.0).contains(&by)).then(|| [geometry::dot(v, x), geometry::dot(v, y)])
        });
        let [Some(tl), Some(tr), Some(br), Some(bl)] = corners else { continue };
        let of = |k: usize, f: fn(f32, f32) -> f32| f(f(tl[k], tr[k]), f(bl[k], br[k]));
        let (from, to) = (of(0, f32::min), of(0, f32::max));
        let (half_w, half_h) = (0.5 * p.width, 0.5 * p.height);
        // Above and below only where they are above and below each other: lines seen from the side lean, and the ends of one are far from its middle.
        let ends = [from.max(-half_w), to.min(half_w)];
        let height_at = |a: [f32; 2], b: [f32; 2], x: f32| a[1] + (b[1] - a[1]) * ((x - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
        let level = ends[0] < ends[1] && tr[0] - tl[0] > 1e-4 && br[0] - bl[0] > 1e-4;
        // (the nearest, and the mean along both: that where boxes that lean lie on each other, a little more at one end than at the other)
        let along = |a: [f32; 2], b: [f32; 2], from: f32, to: fn(f32, f32) -> f32, off: fn(f32, f32) -> f32| {
            let [one, two] = if level { ends.map(|x| off(height_at(a, b, x), from)) } else { [off(of(1, to), from); 2] };
            let near = one.min(two);
            (0.5 * (one + two)).min(near.max((near + 0.1 * high).min(0.0)))
        };
        let above = along(bl, br, half_h, f32::min, |y, h| y - h);
        let below = along(tl, tr, -half_h, f32::max, |y, h| h - y);
        let gaps = [-half_w - to, from - half_w, above, below].map(|g| g / high);
        // Kept apart the way they are furthest apart, which is the same for both of them.
        let side = (0..4).fold(0, |best, k| if gaps[k] > gaps[best] { k } else { best });
        let gap = gaps[side];
        let half = if side < 2 {
            (0.5 * gap - 0.03).max(0.0)
        } else {
            // Half way between the letters of both, a little over it where nothing else would cover what lies there (a cover's edge fades), a little short of it where
            // there is plenty between them, and off words that keep showing. (Its own letters are covered in any case.)
            let (own, its) = (letters[side - 2], letters_in(o)[3 - side] * o.placed.height / high);
            let half = 0.5 * (gap + own + its) - own;
            if gap < 0.0 && covered(o) {
                stays[side - 2] = 0.0;
            }
            let shared = 0.04 - 0.07 * (gap / 0.2).clamp(0.0, 1.0);
            (if covered(o) { half + shared } else { half.min(gap + its) - 0.03 }).max(-own)
        };
        // Where they lean towards each other, on beside its line only as far as they stay apart (no further than the other's own translation can come).
        let mut beside = [f32::INFINITY; 2];
        if side >= 2 && level {
            let (a, b) = if side == 2 { (bl, br) } else { (tl, tr) };
            let slope = (b[1] - a[1]) / (b[0] - a[0]);
            let gap_at = |x: f32| { let edge = a[1] + slope * (x - a[0]); if side == 2 { edge - half_h } else { -half_h - edge } };
            let reach = (crate::paint::LONGER - 1.0) * (to - from);
            for (room, end) in beside.iter_mut().zip([-half_w, half_w]) {
                let out = end.signum();
                let closer = -out * if side == 2 { slope } else { -slope };
                let far = (gap_at(end) - (gap - 0.1) * high) / closer;
                if closer > 1e-4 && out * end + far.max(0.0) < out * if out > 0.0 { to } else { from } + reach {
                    *room = far.max(0.0) / high;
                }
            }
        }
        for room in &mut rooms {
            let of = [&mut room.left, &mut room.right, &mut room.above, &mut room.below];
            for (k, v) in of.into_iter().enumerate() {
                if k == side {
                    *v = v.min(half);
                }
                if let Some(most) = beside.get(k) {
                    *v = v.min(*most);
                }
            }
        }
    }
    for room in &mut rooms {
        for (v, stays) in [&mut room.above, &mut room.below].into_iter().zip(stays) {
            if stays > 0.0 {
                *v = v.min(-stays);
            }
        }
    }
    rooms
}

/// Include the observed leading-edge error and the painter's feather in the cover.
/// The source used for OCR, stereo and track identity remains the measured rectangle.
fn world_cover(mut p: crate::place::Placed, others: &[Track], id: u64) -> (crate::place::Placed, f32) {
    if p.width < p.height { return (p, p.width); }
    let neighbours = || others.iter().filter(|o| o.id != id).map(|o| &o.placed);
    let room = room_after(&p, neighbours());
    let mut reversed = p;
    for row in &mut reversed.pose { row[0] = -row[0]; }
    // near17h left 6.4-8.4 px exposed on 40-50 px high covers. Allow 0.24
    // heights of registration error plus the texture's 0.06-height fade.
    let leading = (room_after(&reversed, neighbours()) - p.width).min(0.30 * p.height);
    for row in &mut p.pose { row[3] -= 0.5 * leading * row[0]; }
    p.width += leading;
    (p, room + leading)
}

/// A translation to show: where (the original line's place in the room), how large, and its picture.
#[derive(Clone, Debug)]
pub struct Quad {
    pub track: u64,
    pub world_source: bool,
    pub pose: geometry::M34,
    pub width: f32,
    pub height: f32,
    pub picture: Arc<Painted>,
}

impl Quad {
    /// Where it is seen through `view` and how large, pixels: the middle of its projected outline, and the distances between
    /// the middles of its opposite sides (batch 1209). Its width over its distance times the view's pixels a radian is right
    /// only in the picture's middle; a pinhole view magnifies what is off its axis, and the desktop's windows over a board's
    /// edge came out at 74% of their lines ("スタッフクレジット" 256 px over 346 px), the line's ends standing on either side.
    /// Nor is its middle where its centre projects: off the axis, a quad facing the eye is nearer on one side, which looks
    /// larger (15 px off for that title).
    pub fn seen_from(&self, view: &geometry::EyeView) -> Option<([f32; 2], [f32; 2])> {
        let corners = crate::place::Placed { pose: self.pose, width: self.width, height: self.height, measured: false, distance: 0.0 }.corners();
        let [Some(tl), Some(tr), Some(br), Some(bl)] = corners.map(|c| view.project(c)) else { return None };
        let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let apart = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let (left, right) = (mid(tl, bl), mid(tr, br));
        Some((mid(left, right), [apart(left, right), apart(mid(tl, tr), mid(bl, br))]))
    }

    /// Its corners as `view` sees them (pixels): top left, top right, bottom right, bottom left.
    pub fn outline_from(&self, view: &geometry::EyeView) -> Option<[[f32; 2]; 4]> {
        let corners = crate::place::Placed { pose: self.pose, width: self.width, height: self.height, measured: false, distance: 0.0 }.corners();
        let [Some(tl), Some(tr), Some(br), Some(bl)] = corners.map(|c| view.project(c)) else { return None };
        Some([tl, tr, br, bl])
    }
}

/// What the translation is doing, for the menu's status line.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Activity {
    /// Looking; nothing to translate in view.
    #[default]
    Looking,
    /// The translator is getting ready (a server loading its model).
    Waking,
    /// Lines are waiting for the translator.
    Translating(usize),
    /// The translator failed: the last reason.
    Failed(Failure),
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub quads: Vec<Quad>,
    pub activity: Activity,
    pub timings: Timings,
    /// Lines followed now (shown or not).
    pub lines: usize,
    /// How long the batch on its way has been waited for, seconds.
    pub waiting_s: Option<f32>,
    /// This look found lines again elsewhere than the anchors had them: all lines moved by this (anchor space), after
    /// turning by `turned` (radians about the vertical through the head, when the error was a turn's).
    pub moved: Option<V3>,
    pub turned: Option<f32>,
}

/// How long a line took to show, seconds after the picture it was first read in was taken: read (recognised and
/// placed), its translation there, its translation shown. `known`: translated before it was read (the cache).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chain {
    pub read: f32,
    pub translated: f32,
    pub shown: f32,
    pub known: bool,
    /// Its angle off where the head looked when it showed, degrees.
    pub off_deg: f32,
}

struct Request {
    target: String,
    keys: Vec<String>,
    batch: Batch,
    world: bool,
    forward: Vec<Option<String>>,
    asked: std::time::Instant,
}

enum FromTranslator {
    /// Ready, after warming up this long.
    Warm(std::time::Duration),
    /// One line of a request translated (its key), before the others are.
    Line(String, String, String, bool),
    /// The request done: how, how long it took, and how long its first line took.
    Answer(Request, Result<(), Failure>, std::time::Duration, Option<std::time::Duration>),
}

/// The translator on its own thread: requests in, answers out.
struct TranslatorThread {
    send: mpsc::Sender<Request>,
    answers: mpsc::Receiver<FromTranslator>,
    /// Set when this thread's answers are no longer wanted: its translator ends a batch early and the thread ends, letting
    /// go of what the translator holds (batch 1203: Off frees the built-in model within a decoder step, not a batch).
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for TranslatorThread {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl TranslatorThread {
    #[cfg(test)]
    fn start(translator: Box<dyn Translator>) -> Self {
        Self::start_with_idle(translator, IDLE_UNLOAD)
    }

    fn start_with_idle(mut translator: Box<dyn Translator>, idle_unload: std::time::Duration) -> Self {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        translator.stop_when(stop.clone());
        let stop_seen = stop.clone();
        let (send, requests) = mpsc::channel::<Request>();
        let (give, answers) = mpsc::channel();
        std::thread::Builder::new()
            .name("translate requests".into())
            .spawn(move || {
                let t = std::time::Instant::now();
                if stop_seen.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                translator.warm_up();
                if give.send(FromTranslator::Warm(t.elapsed())).is_err() {
                    return;
                }
                let mut rested = true;
                let mut unloaded = true;
                let mut last_active: Option<std::time::Instant> = None;
                let stopped = || stop_seen.load(std::sync::atomic::Ordering::Relaxed);
                loop {
                    // Turned off: what waits in the queue is dropped, nothing more is asked (Astra 1214 SOC-03).
                    if stopped() {
                        break;
                    }
                    let wait = if !rested {
                        QUIET.min(idle_unload)
                    } else if !unloaded {
                        let elapsed = last_active.map_or(idle_unload, |a| a.elapsed());
                        idle_unload.saturating_sub(elapsed).min(std::time::Duration::from_millis(500))
                    } else {
                        std::time::Duration::from_millis(500)
                    };
                    let r = match requests.recv_timeout(wait) {
                        Ok(r) => r,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if !rested && last_active.is_none_or(|a| a.elapsed() >= QUIET.min(idle_unload)) {
                                rested = true;
                                translator.rest();
                            }
                            if !unloaded && last_active.is_some_and(|a| a.elapsed() >= idle_unload) {
                                unloaded = true;
                                translator.unload_idle();
                            }
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    if stopped() {
                        break;
                    }
                    rested = false;
                    unloaded = false;
                    let t = std::time::Instant::now();
                    let mut first = None;
                    let answer = crate::roundtrip::translate(translator.as_mut(),&r.batch,r.world,&r.forward, &mut |i, text| {
                        first.get_or_insert(t.elapsed());
                        if let Some(k) = r.keys.get(i) {
                            let _ = give.send(FromTranslator::Line(r.target.clone(), k.clone(), text, r.world));
                        }
                    });
                    last_active = Some(std::time::Instant::now());
                    if give.send(FromTranslator::Answer(r, answer, t.elapsed(), first)).is_err() {
                        break;
                    }
                }
            })
            .expect("a thread for the translator");
        Self { send, answers, stop }
    }
}

/// The translator has had nothing to do this long: it rests ([`crate::provider::Translator::rest`]: the built-in one gives
/// its scratch memory back, 1 GB of 2; batch 1202 footprint).
pub const QUIET: std::time::Duration = std::time::Duration::from_secs(2);
/// The translator has had nothing to do this long: heavy local models unload completely ([`crate::provider::Translator::unload_idle`])
/// and return their ~960 MB ONNX RAM to the OS until the next uncached line needs translating.
pub const IDLE_UNLOAD: std::time::Duration = std::time::Duration::from_secs(60);

/// A line the translator failed on is asked again after this long (seconds).
const FAILED_RETRY_S: f64 = 8.0;
/// Past this many failed lines, those whose wait is over are forgotten (they no longer hold anything back).
const FAILED_KEPT: usize = 256;

/// Notes that the translator failed on `key` at `now`. The list stays bounded while the provider keeps failing (no
/// network, an expired key: every new text the OCR reads failed once): entries past their retry time go (SWEEP-15).
fn note_failed(failed: &mut HashMap<(String, String), f64>, key: (String, String), now: f64) {
    failed.insert(key, now);
    if failed.len() > FAILED_KEPT {
        failed.retain(|_, at| now - *at < FAILED_RETRY_S);
    }
}

pub struct Core {
    address_rows: Vec<crate::addresses::AddressRow>,
    pub engine: Option<Engine>,
    pub tracker: Tracker,
    crop_retries: pipeline::CropRetries,
    cache: Cache,
    painter: Painter,
    translator: TranslatorThread,
    idle_unload: std::time::Duration,
    in_flight: HashSet<(String, String)>,
    /// Lines the translator failed on, and when: asked again after a while.
    failed: HashMap<(String, String), f64>,
    /// Lines whose answer may not be shown ([`Cache::put`]): they keep their own words, and are not asked again.
    refused: HashSet<(String, String)>,
    last_failure: Option<Failure>,
    /// Each line's painted translation: its text, colours, picture, and the source's aspect and room it was painted for.
    fitted: HashMap<u64, Fit>,
    painted: HashMap<u64, (String, Colours, Arc<Painted>, (f32, f32, f32), Option<[f32;5]>)>,
    pub reader: Reader,
    /// The translator has warmed up.
    warm: bool,
    /// When the batch on its way was sent.
    asked_at: Option<std::time::Instant>,
    /// When a line to translate was first followed, and whether a translation was shown since (for the log).
    first_seen: Option<std::time::Instant>,
    first_shown: bool,
    /// Lines for translate.log: what batches cost, and how long the first translation took. Taken by the caller.
    pub log: Vec<String>,
    /// Also what was read and translated (development builds only: the text seen in VR is the person's).
    pub log_text: bool,
    /// The source text in each "showing world line" acceptance line only (the VR sandbox's test turns, whose logs stay in
    /// the sandbox): films are checked against what was shown.
    pub log_shown_text: bool,
    /// Answers taken from the translator so far.
    answered: u64,
    /// The lines shown by the last scene: they keep their place among the [`MOST_SHOWN`] while they are about as central
    /// as the others (a head moving a little must not swap translations in and out).
    shown: HashSet<u64>,
    /// The clock the times here are on; [`Core::step`]'s `now` must be on it too (the caller may set it to its own).
    pub clock: std::time::Instant,
    /// Where the head looked last: the lines nearest it are translated first.
    gaze: Option<(V3, V3)>,
    /// For each line followed: when the picture it was first read in was taken, and when it was read (clock seconds).
    born: HashMap<u64, (f64, f64)>,
    /// When the look being followed was read (set by [`Core::follow`] for [`Core::after_look`]).
    read_at: Option<f64>,
    /// When each translation arrived, by key (clock seconds).
    arrived: HashMap<String, f64>,
    /// Lines shown at least once.
    ever_shown: HashSet<u64>,
    /// World lines whose words had no room round them (covered on their own box instead): said once in the log.
    no_room: HashSet<u64>,
    /// How each world line shown was laid out (its translation, the source's aspect then, the word layout or none, the room and
    /// leading): kept while the translation and the source's shape stay, so a line settled keeps its size and place whatever
    /// neighbours a later look sees round it (round 4, the sandbox: "La pluie" went small on its own box after a turn, when a look
    /// saw a neighbour nearer than the one before, and back).
    laid: HashMap<u64, (String, f32, Option<crate::paint::WordLayout>, f32, f32, Option<f32>)>,
    /// The chains of the lines shown for the first time since the caller last took them.
    pub chains: Vec<Chain>,
    /// A line newly followed is translated again even when its text was translated before (development builds, to
    /// measure the translator on texts seen before).
    pub no_cache: bool,
    /// A flat picture's translation is as large as its line was last read ([`crate::track::Tracker::snap`]), not as when it was first painted: whoever walks reads a line first
    /// from nearby or far off, and goes on (a Mac; the desktop on Windows keeps the first).
    pub sized_as_read: bool,
    /// The labels of worlds' panels are taken from [`crate::labels`] first ([`Core::know_labels`]).
    labels: bool,
    /// Where translations are kept between sessions, whether some arrived since they were written, and when that was last tried.
    cache_file: Option<std::path::PathBuf>,
    cache_changed: bool,
    cache_saved: std::time::Instant,
}

impl Core {
    pub fn new(engine: Option<Engine>, translator: Box<dyn Translator>, reader: Reader) -> Self {
        Self::new_with_idle_unload(engine, translator, reader, IDLE_UNLOAD)
    }

    pub fn new_with_idle_unload(engine: Option<Engine>, translator: Box<dyn Translator>, reader: Reader, idle_unload: std::time::Duration) -> Self {
        Self {
            engine,
            tracker: Tracker::default(),
            address_rows: Vec::new(),
            crop_retries: pipeline::CropRetries::default(),
            cache: Cache::default(),
            painter: Painter::default(),
            translator: TranslatorThread::start_with_idle(translator, idle_unload),
            idle_unload,
            in_flight: HashSet::new(),
            failed: HashMap::new(),
            refused: HashSet::new(),
            last_failure: None,
            painted: HashMap::new(),
            fitted: HashMap::new(),
            reader,
            warm: false,
            asked_at: None,
            first_seen: None,
            first_shown: false,
            log: Vec::new(),
            log_text: false,
            log_shown_text: false,
            answered: 0,
            shown: HashSet::new(),
            clock: std::time::Instant::now(),
            gaze: None,
            born: HashMap::new(),
            read_at: None,
            arrived: HashMap::new(),
            ever_shown: HashSet::new(),
            no_room: HashSet::new(),
            laid: HashMap::new(),
            chains: Vec::new(),
            no_cache: false,
            sized_as_read: false,
            labels: false,
            cache_file: None,
            cache_changed: false,
            cache_saved: std::time::Instant::now(),
        }
    }

    /// Translations kept in `path` from earlier sessions, and new ones kept there ([`Core::save_cache`]).
    pub fn keep_cache(&mut self, path: std::path::PathBuf) {
        self.cache = Cache::load(&path);
        self.cache_file = Some(path);
    }

    /// The labels worlds write on their panels are translated by hand ([`crate::labels`]), at once and with no translator.
    pub fn know_labels(&mut self) {
        self.labels = true;
    }

    /// Writes the translations that arrived since the last time, at most every 30 s unless `now`.
    pub fn save_cache(&mut self, now: bool) {
        if !self.cache_changed || !(now || self.cache_saved.elapsed() >= std::time::Duration::from_secs(30)) {
            return;
        }
        self.cache_saved = std::time::Instant::now();
        // Those that could not be written are still to be (N4N-17).
        self.cache_changed = match self.cache_file.as_ref().map(|path| self.cache.save(path)) {
            Some(Err(e)) => {
                self.log.push(format!("translations not kept: {e}")); // i18n: not shown (a log's line)
                true
            }
            _ => false,
        };
    }

    /// Another translator (the person chose another provider): what was translated stays.
    pub fn set_translator(&mut self, translator: Box<dyn Translator>) {
        self.translator = TranslatorThread::start_with_idle(translator, self.idle_unload);
        self.in_flight.clear();
        self.failed.clear();
        self.refused.clear();
        self.last_failure = None;
        self.warm = false;
        self.asked_at = None;
    }

    /// Whether a translation batch is currently queued or running on the translator thread.
    pub fn has_in_flight(&self) -> bool {
        !self.in_flight.is_empty() || self.asked_at.is_some()
    }

    /// The translator is ready (warmed up: the built-in one loaded its model, an AI server answered a first request).
    pub fn warm(&self) -> bool {
        self.warm
    }

    /// Every line followed forgotten, their translations kept (batch 1205): what is read changed kind (the view in VR, a flat picture: VRChat's
    /// camera's, the held screen's) and no place of one means anything in the other. `snap`: the new kind is a flat picture, places exact
    /// ([`Tracker::snap`]). Lines go on being numbered from the last.
    pub fn forget_lines(&mut self, snap: bool) {
        self.tracker.forget_rows();
        self.crop_retries = Default::default();
        self.tracker.head_locked.clear();
        self.tracker.snap = snap;
        self.shown.clear();
        self.painted.clear();
        self.laid.clear();
        self.born.clear();
        self.address_rows.clear();
        self.ever_shown.clear();
        self.read_at = None;
    }

    pub fn set_reader(&mut self, reader: Reader) {
        if reader != self.reader {
            self.reader = reader;
            self.painted.clear();
            self.laid.clear();
            self.in_flight.clear();
        }
    }

    /// Current texture for a worker-side check of the actual submitted paint. The overlay checks
    /// the identity of this allocation and the projected footprint again before it hides a handle.
    pub fn source_paint(&self, id: u64) -> Option<Arc<Painted>> {
        self.painted.get(&id).map(|(_,_,paint,_,_)| Arc::clone(paint))
    }

    /// One look: read, place, follow, ask, paint. `gaze` is where the head looks now (origin, direction), to choose
    /// which translations to show when there are too many.
    pub fn step(&mut self, now: f64, look: &Look, gaze: (V3, V3)) -> anyhow::Result<Scene> {
        let engine = self.engine.as_mut().ok_or_else(|| anyhow::anyhow!("the text reader is not loaded"))?; // i18n: not shown (log detail)
        let (lines, timings) = engine.read(look)?;
        Ok(self.follow(now, look, lines, timings, gaze))
    }

    /// The part of a step after the text is read (the caller may read with the engine taken out of the core, so that
    /// translations arriving meanwhile show): place, follow, ask, paint. `now` is when the look's picture was taken.
    pub fn follow(&mut self, now: f64, look: &Look, read: pipeline::ReadLines, mut timings: Timings, gaze: (V3, V3)) -> Scene {
        let pipeline::ReadLines { complete: lines, mut clipped, mut crop_requests, world } = read;
        let read_at = self.clock.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        if self.log_text {
            self.log.push(format!("read: {:?}", lines.iter().map(|l| (l.text.as_str(), (l.confidence * 100.0).round())).collect::<Vec<_>>())); // i18n: not shown (a log's line)
        }
        let needed = |s: &str| language::needs_translating(s, &self.reader.target, &self.reader.reads);
        self.tracker.world_reads = world.is_some();
        // What a closer look may read better: not what the reader surely understands, nor a stray letter.
        let mut unread: Vec<_> = if world.is_some() {
            lines.iter().filter(|l| l.text.chars().filter(|c| c.is_alphanumeric()).count() > 1 && (l.confidence < 0.85 || needed(&l.text))).map(|l| l.boxed.clone()).collect()
        } else { Vec::new() };
        let mut sightings = if let Some(verified) = world {
            crate::addresses::exclude_fragments(&mut self.address_rows, now, look, &lines, verified)
        } else {
            let lines: Vec<_> = lines.into_iter().filter(|l| needed(&l.text)).collect();
            pipeline::place_lines(look, &lines, &mut clipped, &mut crop_requests)
        };
        if self.tracker.world_reads {
            // The rows known: those of this look, and those followed (a label must not cover the next row, whichever look found it).
            let followed: Vec<_> = self.tracker.tracks.iter().filter(|t| t.world_source).map(|t| t.placed).collect();
            crate::rows::part(&mut sightings.iter_mut().map(|s| (&mut s.placed, &mut s.letter_body)).collect::<Vec<_>>(), &followed);
        }
        if self.tracker.world_reads {
            // A line right beside one not surely read yet waits for the closer look: its label would lie on the edge of that one.
            let view = &look.pair.views[0];
            let sure = |b: &crate::ocr::TextBox| sightings.iter().any(|s| s.confidence >= crate::track::FIRST_SURE
                && view.project(s.placed.centre()).is_some_and(|c| crate::ocr::Polygon(b.corners.to_vec()).contains(c)));
            let weak: Vec<_> = unread.iter().filter(|b| !sure(b)).map(|b| b.bounds()).collect();
            self.tracker.wait = sightings.iter().filter(|s| {
                let c = s.placed.corners().map(|p| view.project(p));
                let [Some(a), Some(b), Some(c), Some(d)] = c else { return true };
                pipeline::beside(crate::ocr::Polygon(vec![a, b, c, d]).bounds(), &weak)
            }).map(|s| s.placed.centre()).collect();
        }
        if timings.crop_retry {
            let uncovered: Vec<_> = timings.verified_rows.iter().copied().chain(timings.focused_row).filter_map(|id| self.tracker.get(id)).collect();
            // A line whole in the part an ordinary look reads is as good here: this look replaced one. Left out before
            // 0.3.17-nightly.34, every look for a cut line cost the whole sign a reading (8 of 24 looks in the owner's
            // minute at a panel, 6 of them for nothing at all).
            let ordinary = pipeline::world_read_areas(&look.pair.views, None);
            let cut = sightings.iter().filter(|s| self.crop_retries.wanted(&s.placed)).count();
            sightings.retain(|s| self.crop_retries.wanted(&s.placed) || pipeline::whole_source(&s.placed, &look.pair.views, ordinary) || uncovered.iter().any(|t|
                geometry::norm(geometry::sub(t.placed.centre(), s.placed.centre())) < 0.5 * t.placed.height.max(s.placed.height)
                || self.tracker.same_uncovered_row(t, s) || crate::track::occupies_row(&t.placed, &s.placed)));
            crop_requests.retain(|r| self.crop_retries.continuation(&look.pair.views[0], r));
            self.log.push(format!("crop retry {:?}: {cut} stereo-verified target lines, {} lines read in all, {} still cut", look.area, sightings.len(), crop_requests.len())); // i18n: not shown (a log line)
        }
        self.tracker.head = Some(gaze.0);
        self.tracker.verified_rows.clone_from(&timings.verified_rows);
        let locked = self.tracker.head_locked.len();
        // Why a shown line's label went (near17g: "Pens" was found again three times in its first minute, each time two
        // looks unlabelled, and nothing said why its line had ended).
        let verified_rows: Vec<_> = if self.tracker.world_reads { sightings.iter().map(|s| s.placed).collect() } else { Vec::new() };
        let inconclusive: Vec<_> = timings.verified_rows.iter().filter_map(|id| self.tracker.get(*id))
            .filter(|t| !verified_rows.iter().any(|p| crate::track::occupies_row(&t.placed,p))
                && !pipeline::source_gone(look, t, true)).map(|t| t.id).collect();
        let seen = |track: &Track| {
            let targeted = timings.verified_rows.contains(&track.id);
            if inconclusive.contains(&track.id) { return crate::track::Seen::Masked; }
            if timings.crop_retry && !targeted && !self.crop_retries.wanted(&track.placed) {
                match pipeline::seen(look, track, &clipped) {
                    crate::track::Seen::Away => crate::track::Seen::Away,
                    _ => crate::track::Seen::Masked,
                }
            } else if targeted && verified_rows.iter().any(|p| crate::track::occupies_row(&track.placed,p)) {
                // A whole, independently verified detection supersedes an overlapping
                // cut from the other detector pass. Keep every overlay and eye-edge check.
                pipeline::seen(look, track, &[])
            } else {
                let view = pipeline::seen(look, track, &clipped);
                if view == crate::track::Seen::Open && !targeted && track.world_source && (
                    look.shown.iter().any(|s| s.track == Some(track.id)) ||
                    (self.ever_shown.contains(&track.id) && !verified_rows.iter().any(|p| crate::track::occupies_row(&track.placed,p))
                        && !pipeline::source_gone(look,track,false))
                ) {
                    // A correction can shift the predicted source away from its own still-submitted cover.
                    // An ordinary look cannot count as having opened that label.
                    crate::track::Seen::Masked
                } else { view }
            }
        };
        let shown_before: Vec<_> = self.tracker.tracks.iter().filter(|t| self.ever_shown.contains(&t.id))
            .map(|t| (t.id, t.last_seen, t.in_view, t.sightings, t.misses, t.unverified_peeks, seen(t))).collect();
        // Keep verified words the owner already reads as negative evidence on the corrected
        // geometry, without ever asking for a translation of them.
        let confirmed: Vec<_> = if self.tracker.world_reads {
            sightings.iter().map(|s| (crate::track::key(&s.text),s.placed)).collect()
        } else { Vec::new() };
        let (wanted, other) = sightings.into_iter().partition::<Vec<_>, _>(|s| needed(&s.text));
        let followed = self.tracker.update_with_other_words(now, wanted, &other, &seen);
        for t in self.tracker.tracks.iter_mut().filter(|t| t.world_source && t.settled() && t.last_seen == now
            && (t.source_strokes.is_none() || timings.verified_rows.contains(&t.id))) {
            if let Some((_,placed)) = confirmed.iter().filter(|(k,p)| crate::track::occupies_row(&t.placed,p) && crate::spelling::same_line(k, &t.key))
                .min_by(|(_,a),(_,b)| geometry::norm(geometry::sub(a.centre(),t.placed.centre()))
                    .total_cmp(&geometry::norm(geometry::sub(b.centre(),t.placed.centre())))) {
                if let Some(reference) = pipeline::SourceStrokes::read(look,placed) {
                    t.source_strokes = Some(Box::new(reference));
                }
            }
        }
        let followed_now: Vec<_> = self.tracker.tracks.iter().filter(|t| t.world_source && t.settled())
            .filter_map(|t| { let c = t.placed.corners().map(|p| look.pair.views[0].project(p)); let [Some(a), Some(b), Some(c), Some(d)] = c else { return None }; Some(crate::ocr::Polygon(vec![a, b, c, d])) }).collect();
        unread.retain(|b| !followed_now.iter().any(|t| t.contains(b.centre())));
        timings.unread = unread;
        for id in &inconclusive {
            if let Some(t) = self.tracker.tracks.iter_mut().find(|t| t.id == *id) {
                t.found_empty(now,geometry::origin(&look.pair.views[0].eye));
            }
        }
        for (id, last_seen, in_view, sightings, misses, peeks, view) in shown_before {
            if view == (crate::track::Seen::Covered { changed: true }) {
                if let Some(t) = self.tracker.tracks.iter_mut().find(|t| t.id == id) {
                    if let Some(ring) = pipeline::context(look,&t.placed) { t.context = ring; }
                }
            }
            if self.tracker.get(id).is_none() {
                self.log.push(format!( // i18n: not shown (a log line)
                    "shown line {id} ended at this look ({view:?}): before this update, read {:.1} s ago, in view {:.1} s ago, {sightings} sightings, {misses} misses, {peeks} unverified peeks",
                    now - last_seen, now - in_view));
            }
        }
        timings.retry_area = self.crop_retries.next(&look.pair.views[0], &crop_requests, &self.tracker.tracks, now);
        if timings.retry_area.is_none() && self.tracker.world_reads {
            // (By the next look, some seconds from now at worst.)
            timings.retry_area = pipeline::urgent_area(&self.tracker.tracks, |id| self.shown.contains(&id), &look.pair.views, now + 2.0);
        } else if let Some(next) = timings.retry_area {
            self.log.push(format!("crop edge: requesting {:?} for the next look ({} cut detections)", next, crop_requests.len())); // i18n: not shown (a log line)
        }
        if self.log_text {
            let at = |t: &Track| t.placed.centre().map(|v| (v * 100.0).round() / 100.0);
            self.log.push(format!("followed: {:?}", self.tracker.tracks.iter().map(|t| (t.text.as_str(), at(t), t.placed.measured, t.sightings)).collect::<Vec<_>>())); // i18n: not shown (a log's line)
        }
        if self.tracker.head_locked.len() > locked {
            self.log.push(format!("{} text(s) found to move with the head: left alone for a minute", self.tracker.head_locked.len() - locked)); // i18n: not shown (a log's line)
        }
        if followed.held {
            self.log.push(format!(
                "found lines again {:.0} cm and {:.1} degrees from their anchors, {} agreeing (not moved: anchors held)", // i18n: not shown (a log's line)
                geometry::norm(followed.moved.unwrap_or_default()) * 100.0,
                followed.turned.unwrap_or(0.0).to_degrees(),
                followed.agreeing
            ));
        }
        self.read_at = Some(read_at);
        timings.place += t.elapsed().as_secs_f32() * 1000.0;
        let mut scene = self.after_look(now, gaze, timings);
        if !followed.held && (followed.moved.is_some() || followed.turned.is_some()) {
            scene.moved = Some(followed.moved.unwrap_or_default());
            scene.turned = followed.turned;
        }
        scene
    }

    /// An inconclusive world hide schedules a retry. Only a completed, uncovered observation can disprove a world row. The other reading modes retain their two-attempt rule.
    pub fn unverified_peek(&mut self, id: u64, now: f64) -> Option<Scene> {
        let gaze = self.gaze?;
        let track = self.tracker.tracks.iter_mut().find(|t| t.id == id && (t.world_source || t.returned))?;
        track.retry_after = now + 3.0;
        track.retry_open = false;
        if track.world_source {
            track.failed_world_opening(now,gaze.0,true);
            // Proof of a hide is a prerequisite for examining the words beneath it.
            return None;
        }
        track.unverified_peeks += 1;
        if track.unverified_peeks < 2 {
            return None;
        }
        self.tracker.remove(id);
        Some(self.after_look(now, gaze, Timings::default()))
    }

    /// Between looks (none come while a menu is over the view): lines whose words went unread too long go
    /// ([`Tracker::expire`]); the quads to show now when any did.
    pub fn expire(&mut self, now: f64) -> Option<Scene> {
        let gaze = self.gaze?;
        self.tracker.expire(now).then(|| self.after_look(now, gaze, Timings::default()))
    }

    /// The part of a step after the lines are followed: ask, collect, paint, choose. Tests call it after feeding the
    /// tracker themselves.
    pub fn after_look(&mut self, now: f64, gaze: (V3, V3), timings: Timings) -> Scene {
        self.gaze = Some(gaze);
        for (id, unread) in std::mem::take(&mut self.tracker.expired) {
            if self.ever_shown.contains(&id) {
                self.log.push(format!("shown line {id} went: its words unread {unread:.1} s")); // i18n: not shown (a log line)
            }
        }
        let read_at = self.read_at.take().unwrap_or(now);
        for t in &self.tracker.tracks {
            if let std::collections::hash_map::Entry::Vacant(e) = self.born.entry(t.id) {
                e.insert((now, read_at));
                if self.no_cache {
                    self.cache.remove(&crate::roundtrip::cache_target(&self.reader.target,&t.key,self.labels || t.world_source), &t.key);
                }
            }
        }
        self.collect(now);
        self.ask(now);
        let live: HashSet<u64> = self.tracker.tracks.iter().map(|t| t.id).collect();
        self.painted.retain(|id, _| live.contains(id));
        self.fitted.retain(|id, _| live.contains(id));
        self.born.retain(|id, _| live.contains(id));
        self.ever_shown.retain(|id| live.contains(id));
        self.no_room.retain(|id| live.contains(id));
        self.laid.retain(|id, _| live.contains(id));
        if self.arrived.len() > 4 * MOST_SHOWN + self.tracker.tracks.len() {
            let keys: HashSet<&String> = self.tracker.tracks.iter().map(|t| &t.key).collect();
            self.arrived.retain(|k, _| keys.contains(k));
        }
        let target = self.reader.target.clone();
        let mut quads: Vec<Quad> = Vec::new();
        let mut label_ink = Vec::new();
        let mut order: Vec<&Track> = self.tracker.tracks.iter().filter(|t| t.settled()).collect();
        let shown = &self.shown;
        let priority = |t: &Track| {
            let p = gaze_priority(t, gaze);
            if shown.contains(&t.id) {
                0.6 * p
            } else {
                p
            }
        };
        order.sort_by(|a, b| priority(a).total_cmp(&priority(b)));
        let mut wanted = Vec::new();
        for t in order {
            if crate::addresses::only(&t.key) { continue; }
            if wanted.len() >= if self.tracker.world_reads { MOST_WORLD_SHOWN } else { MOST_SHOWN } {
                break;
            }
            // A clearer read of a line shown asks for its translation anew: meanwhile the one shown stays.
            let guarded = t.world_source && crate::roundtrip::short(&t.key);
            let Some(translation) = known(self.labels, &self.cache, &target, &t.key, t.world_source).or_else(|| {
                if guarded { return None; }
                self.painted.get(&t.id).map(|p| p.0.as_str()).filter(|old| crate::addresses::valid_answer(&t.key,old))
            }) else { continue };
            if same_text(translation, &t.text) {
                continue;
            }
            let (cover, room) = if self.tracker.world_reads {
                if t.ink_bounded {
                    (t.placed, room_after(&t.placed, self.tracker.tracks.iter().filter(|o| o.id != t.id).map(|o| &o.placed)))
                } else {
                    world_cover(t.placed, &self.tracker.tracks, t.id)
                }
            } else {
                (t.placed, t.placed.width)
            };
            wanted.push((t.id, t.world_source, translation.to_owned(), t.colours, cover, room, t.leading_room, &t.text,t.ink_bounded,t.letter_body));
        }
        // One size for the rows of a list, then the size the tightest of them has room for.
        let sized: Vec<_> = wanted.iter().map(|w| (w.4, (w.1 && w.8).then(|| self.painter.source_em(w.7, w.9, w.4.width, w.4.height)).flatten())).collect();
        let sizes = crate::rows::one_size(&sized);
        let level: Vec<_> = sized.iter().zip(&sizes).filter_map(|(r, (group, em))| Some((r.0, *group, (*em)?))).collect();
        // (All of them first: the room round a row is what its neighbours' own letters leave.)
        let mut letters = HashMap::new();
        for (w, (group, em)) in wanted.iter_mut().zip(&sizes) {
            let Some(em) = *em else { continue };
            crate::rows::level(&mut w.4, &mut w.9, em, level.iter().filter(|r| r.1 == *group).map(|r| (&r.0, r.2)));
            letters.insert(w.0, crate::place::Placed { height: crate::rows::LETTERS_OF_EM * em, ..w.4 });
        }
        for ((id, world_source, translation, colours, mut placed, room, leading,source,bounded,body), (_, em)) in wanted.into_iter().zip(sizes) {
            let aspect = placed.width / placed.height.max(1e-4);
            let kept = self.laid.get(&id).filter(|k| k.0 == translation && (k.1 - aspect).abs() <= 0.15 * aspect && em.zip(k.5).is_none_or(|(a, b)| (a - b).abs() <= 0.1 * b)).map(|k| (k.2.clone(), k.3, k.4));
            let (layout, room, leading) = if let Some(kept) = kept { kept } else {
            let layout = if world_source && bounded && (body.is_some() || placed.width>=placed.height) {
                let plan=self.painter.world_word(source,&translation,body,placed.width,placed.height,room,leading,em,|lead,run| {
                    let sources = self.tracker.tracks.iter().filter(|t| t.id != id).map(|t| {
                        if let Some(letters) = letters.get(&t.id) { return *letters; }
                        let mut ink = t.placed;
                        // measure_ink symmetrically pads the original strokes
                        // to RUN_HEIGHT; this background is free for a descender.
                        if t.ink_bounded && t.letter_body.is_some() {
                            ink.height /= crate::runs::RUN_HEIGHT;
                        }
                        ink
                    });
                    vertical_room(&placed, lead, run, sources.chain(label_ink.iter().copied()))
                });
                // No size of it fits the room round its line (a neighbour closer than its letters reach): before batch 1209 the line was then
                // never translated in the headset. As on the desktop, it is covered whole on its own box instead, its words fitted to it.
                if plan.is_none() && !self.no_room.contains(&id) {
                    self.no_room.insert(id);
                    self.log.push(format!("world line {id}: no room for its words round it, covered on its own box")); // i18n: not shown (a log line)
                }
                plan
            } else {None};
            if self.tracker.world_reads {
                self.laid.insert(id, (translation.clone(), aspect, layout.clone(), room, leading, em));
            }
            (layout, room, leading)
            };
            let glyphs = layout.as_ref().map(|plan| plan.ink_placement(&placed));
            let signature=layout.as_ref().map(crate::paint::WordLayout::signature);
            let rooms = if self.tracker.world_reads { None } else { self.tracker.get(id).map(|t| flat_room(t, &self.tracker.tracks, gaze.0, &|o| self.painted.contains_key(&o.id))) };
            let fresh = match self.painted.get(&id) {
                Some((text, c, _, (was_aspect, was_room, was_leading), prev)) => *prev != signature || text != &translation || colours_far(*c, colours)
                    || self.tracker.world_reads && ((aspect - was_aspect).abs() > 0.04 * aspect
                        || leading != *was_leading || (room - was_room).abs() > 0.1 * placed.height)
                    // (as large as it is read by its width, so painted anew only for a line of another shape)
                    || self.sized_as_read && !self.tracker.world_reads && (aspect - was_aspect).abs() > 0.2 * was_aspect,
                None => true,
            } || rooms.is_some_and(|now| self.fitted.get(&id).is_none_or(|Fit { taken, had, full, .. }| {
                // Kept while it still lies in its room (a look measures that a little differently each time), and painted larger once there is plainly more.
                let wide = |r: &[Room; 2]| r.map(|r| ((r.left + r.right + aspect).min(crate::paint::LONGER * aspect), r.above + r.below + 1.0));
                !now.iter().any(|r| r.holds(*taken, 0.15)) || !full && wide(&now).iter().zip(wide(had)).any(|(n, h)| n.0 > 1.25 * h.0 || n.1 > 1.25 * h.1)
            }));
            if fresh {
                let painted = Arc::new(if let Some(layout)=layout { layout.paint(&mut self.painter,colours) } else if self.tracker.world_reads {
                    self.painter.paint_world(&translation, colours, placed.width, placed.height, room, leading, em)
                } else {
                    let rooms = rooms.unwrap_or([Room::ANY; 2]);
                    let fit = self.painter.paint_within(&translation, colours, placed.width, placed.height, &rooms);
                    self.fitted.insert(id, Fit { taken: fit.taken, had: rooms, full: fit.full, beside: [0.0; 2] });
                    fit.picture
                });
                self.painted.insert(id, (translation.clone(), colours, painted, (aspect, room, leading),signature));
            }
            let picture = self.painted[&id].2.clone();
            let [width, height] = if self.tracker.world_reads { picture.world_size(placed.width, placed.height) } else {
                let by = if self.sized_as_read { placed.width / self.painted[&id].3.1.max(1e-4) } else { 1.0 };
                [picture.quad_width * by, picture.quad_height * by]
            };
            if self.tracker.world_reads && (signature.is_some() || placed.width >= placed.height) {
                // A longer label starts where its words start and runs on after them (into the room [`room_after`]
                // found free), never back over what comes before them on the row (a bullet, an icon).
                let along = geometry::scale(geometry::axis(&placed.pose, 0), 0.5 * (width - placed.width) - width * picture.leading_px as f32 / picture.width as f32);
                let dy=if signature.is_some() {
                    picture.top_extra_px as f32 * height / picture.height as f32 - 0.5*(height-placed.height)
                } else {0.};
                let offset=geometry::add(along,geometry::scale(geometry::axis(&placed.pose,1),dy));
                for i in 0..3 { placed.pose[i][3] += offset[i]; }
            }
            if let Some(fit) = self.fitted.get_mut(&id).filter(|_| !self.tracker.world_reads) {
                // Where its room is: further on one side of its line than on the other.
                let (taken, high) = (fit.taken, height / (1.0 + fit.taken.above + fit.taken.below));
                fit.beside = [0.5 * (taken.right - taken.left) * high, 0.5 * (taken.above - taken.below) * high];
                let to = beside(&placed, fit.beside);
                for i in 0..3 { placed.pose[i][3] = to[i]; }
            }
            label_ink.push(glyphs.unwrap_or(crate::place::Placed { width, height, ..placed }));
            quads.push(Quad { track: id, world_source, pose: placed.pose, width, height, picture });
        }
        for q in &quads {
            if !self.shown.contains(&q.track) && self.ever_shown.contains(&q.track) {
                self.log.push(format!("showing known line {} again", q.track)); // i18n: not shown (a log line)
            }
        }
        self.shown = quads.iter().map(|q| q.track).collect();
        let shown_at = self.clock.elapsed().as_secs_f64();
        for q in &quads {
            if self.ever_shown.insert(q.track) {
                if let Some(t) = self.tracker.tracks.iter_mut().find(|t| t.id == q.track) {
                    t.first_shown_at = Some(now);
                }
                if let (Some(&(taken, read)), Some(t)) = (self.born.get(&q.track), self.tracker.get(q.track)) {
                    let arrived = self.arrived.get(&t.key).copied().unwrap_or(taken);
                    let to = geometry::sub(t.placed.centre(), gaze.0);
                    let off_deg = geometry::dot(geometry::scale(to, 1.0 / geometry::norm(to).max(0.01)), gaze.1).clamp(-1.0, 1.0).acos().to_degrees();
                    if self.tracker.world_reads {
                        let source = if self.log_text || self.log_shown_text { format!(" {:?}", t.text) } else { String::new() };
                        self.log.push(format!("showing world line {}{} after {} agreeing sightings, best two-eye OCR {:.0}%, depth {:.2} m ({}), source {:.3} x {:.3} m, quad {:.3} x {:.3} m", // i18n: not shown (a log line)
                            t.id, source, t.sightings, t.confidence * 100.0, t.placed.distance, if t.placed.measured { "stereo disparity" } else { "plane verified in other eye" },
                            t.placed.width, t.placed.height, q.width, q.height));
                    }
                    self.chains.push(Chain { read: (read - taken) as f32, translated: (arrived - taken) as f32, shown: (shown_at - taken) as f32, known: arrived <= taken, off_deg });
                }
            }
        }
        let untranslated = self.tracker.tracks.iter().any(|t| self.wanted(&target, t));
        let waiting = self.in_flight.len() + usize::from(untranslated);
        if self.first_seen.is_none() && untranslated {
            self.first_seen = Some(std::time::Instant::now());
        }
        if !self.first_shown && !quads.is_empty() {
            self.first_shown = true;
            if let Some(seen) = self.first_seen {
                self.log.push(format!("first translation shown {:.1} s after its line was first followed", seen.elapsed().as_secs_f32())); // i18n: not shown (a log's line)
            }
        }
        let activity = match (&self.last_failure, waiting) {
            (None, n) if n > 0 && !self.warm => Activity::Waking,
            (Some(f), _) => Activity::Failed(f.clone()),
            (None, 0) => Activity::Looking,
            (None, n) => Activity::Translating(n),
        };
        Scene { quads, activity, timings, lines: self.tracker.tracks.len(), waiting_s: self.asked_at.map(|t| t.elapsed().as_secs_f32()), moved: None, turned: None }
    }

    /// Between looks: when the translator answered since, the quads to show now (a translation shows when it arrives,
    /// not at the next look, which can be seconds away while the game is short of processor time).
    pub fn poll(&mut self, now: f64, gaze: (V3, V3)) -> Option<Scene> {
        let before = self.answered;
        self.collect(now);
        (self.answered != before).then(|| self.after_look(now, gaze, Timings::default()))
    }

    fn collect(&mut self, now: f64) {
        while let Ok(message) = self.translator.answers.try_recv() {
            let (request, answer, took, first) = match message {
                FromTranslator::Warm(took) => {
                    self.warm = true;
                    self.log.push(format!("translator ready after {:.0} ms of warming up", took.as_secs_f64() * 1000.0)); // i18n: not shown (a log's line)
                    continue;
                }
                FromTranslator::Line(target, key, text, world) => {
                    // Shown now, before the rest of its batch.
                    self.answered += 1;
                    self.last_failure = None;
                    if self.log_text {
                        self.log.push(format!("into {target}: {key:?} -> {text:?}")); // i18n: not shown (a log's line)
                    }
                    self.in_flight.remove(&(target.clone(), key.clone()));
                    if target == self.reader.target {
                        self.arrived.insert(key.clone(), self.clock.elapsed().as_secs_f64());
                    }
                    let kept_at = crate::roundtrip::cache_target(&target, &key, world);
                    self.cache.put(&kept_at, &key, text);
                    if self.cache.get(&kept_at, &key).is_none() {
                        if self.refused.len() >= FAILED_KEPT { self.refused.clear(); }
                        self.refused.insert((target, key));
                    }
                    self.cache_changed = true;
                    continue;
                }
                FromTranslator::Answer(r, a, took, first) => (r, a, took, first),
            };
            self.answered += 1;
            self.asked_at = None;
            self.log.push(format!(
                "batch of {} lines: {} in {:.0} ms, the first line after {:.0} ms ({:.0} ms queued behind the translator)", // i18n: not shown (a log's line)
                request.keys.len(),
                if answer.is_ok() { "translated" } else { "failed" }, // i18n: not shown (a log's line)
                took.as_secs_f64() * 1000.0,
                first.unwrap_or(took).as_secs_f64() * 1000.0,
                request.asked.elapsed().saturating_sub(took).as_secs_f64() * 1000.0
            ));
            for k in &request.keys {
                self.in_flight.remove(&(request.target.clone(), k.clone()));
            }
            match answer {
                Ok(()) => self.last_failure = None,
                Err(f) => {
                    for k in &request.keys {
                        if self.cache.get(&crate::roundtrip::cache_target(&request.target,k,request.world), k).is_none() {
                            note_failed(&mut self.failed, (request.target.clone(), k.clone()), now);
                        }
                    }
                    self.last_failure = Some(f);
                }
            }
        }
    }

    /// The next lines to translate, when the translator is free: those nearest where the head looks first (Enzo looks
    /// at a sign and waits for it; the 2026-11-14 log asked in reading order, 24 at a time, with up to 215 lines
    /// followed).
    fn ask(&mut self, now: f64) {
        let target = self.reader.target.clone();
        // One request at a time: what is looked at by the time the translator is free goes first.
        if self.in_flight.iter().any(|(t, _)| *t == target) {
            return;
        }
        let mut todo: Vec<(f32, &Track)> = self
            .tracker
            .tracks
            .iter()
            // A single character can be a whole word. Require two complete stereo
            // readings before spending a translation on it.
            .filter(|t| !t.world_source || t.settled() || t.key.chars().filter(|c| c.is_alphabetic()).take(2).count() == 2)
            .filter(|t| self.wanted(&target, t))
            .filter(|t| !self.failed.get(&(target.clone(), t.key.clone())).is_some_and(|at| now - at < FAILED_RETRY_S))
            .map(|t| (self.gaze.map_or(0.0, |g| gaze_priority(t, g)) + if t.settled() { 0.0 } else { 0.1 }, t))
            .collect();
        todo.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut keys: Vec<String> = Vec::new();
        for (_, t) in todo {
            if !keys.contains(&t.key) {
                keys.push(t.key.clone());
            }
            if keys.len() >= MOST_IN_BATCH {
                break;
            }
        }
        if keys.is_empty() {
            return;
        }
        let batch = Batch { target: target.clone(), lines: keys.iter().map(|k| Item { text: k.clone(), source: language::guess(&crate::addresses::prose(k)).map(str::to_string) }).collect() };
        for k in &keys {
            self.in_flight.insert((target.clone(), k.clone()));
        }
        self.asked_at = Some(std::time::Instant::now());
        // The same check on every line once the labels are known: the desktop's window reads short labels too.
        let world=self.labels || self.tracker.world_reads;
        let forward=keys.iter().map(|k| if world && crate::roundtrip::short(k) {
            self.cache.get(&target,k).cloned()
        } else {None}).collect();
        if self.translator.send.send(Request { target, keys, batch, world, forward, asked: std::time::Instant::now() }).is_err() {
            self.in_flight.clear();
        }
    }

    /// Whether a line has a translation still to come: not known, not an address alone, and none refused.
    fn wanted(&self, target: &str, t: &Track) -> bool {
        !crate::addresses::only(&t.key) && known(self.labels, &self.cache, target, &t.key, t.world_source).is_none() && !self.refused.contains(&(target.to_string(), t.key.clone()))
    }

    /// The middle of what shows over a line: its translation's, which lies where its room is, not always about its line.
    pub fn middle_shown(&self, t: &Track) -> V3 {
        beside(&t.placed, self.fitted.get(&t.id).map_or([0.0; 2], |f| f.beside))
    }

    /// A translation already known.
    pub fn cached(&self, text: &str) -> Option<&String> {
        let key = crate::track::key(text);
        self.cache.get(&crate::roundtrip::cache_target(&self.reader.target,&key,self.labels || self.tracker.world_reads), &key)
    }
}

/// How much a line should wait behind others: how far from where the head looks (its angle off the gaze counts most),
/// then how far away. Lower first.
pub fn gaze_priority(t: &Track, gaze: (V3, V3)) -> f32 {
    let to = geometry::sub(t.placed.centre(), gaze.0);
    let d = geometry::norm(to).max(0.01);
    let off = 1.0 - geometry::dot(geometry::scale(to, 1.0 / d), gaze.1);
    off * 4.0 + d * 0.05
}

/// What `key` is in `target`, when that is known already: a panel's label from the list, else what the translator gave.
fn known<'a>(labels: bool, cache: &'a Cache, target: &str, key: &str, world: bool) -> Option<&'a str> {
    labels.then(|| crate::labels::label(key, target)).flatten().or_else(|| cache.get(&crate::roundtrip::cache_target(target, key, labels || world), key).map(String::as_str))
}

/// A translation equal to its source (ignoring case, spaces and punctuation) is not drawn.
pub fn same_text(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect::<String>();
    norm(a) == norm(b)
}

fn colours_far(a: Colours, b: Colours) -> bool {
    let d = |x: [u8; 3], y: [u8; 3]| (0..3).map(|i| (x[i] as i32 - y[i] as i32).abs()).max().unwrap_or(0);
    d(a.background, b.background) > 24 || d(a.text, b.text) > 40
}

#[cfg(test)]
mod failed_tests {
    /// SWEEP-15: with the provider failing on every new text for hours, the list of failed lines stays bounded, and a
    /// line that failed just now is still held back.
    #[test]
    fn the_failed_lines_stay_bounded() {
        let mut failed = std::collections::HashMap::new();
        for i in 0..100_000u32 {
            super::note_failed(&mut failed, ("fr".into(), format!("line {i}")), i as f64 * 0.5);
        }
        assert!(failed.len() <= super::FAILED_KEPT + 1, "{}", failed.len());
        assert!(failed.contains_key(&("fr".to_string(), "line 99999".to_string())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Placed;
    use crate::track::{Seen, Sighting};

    /// Astra 1214 SOC-03: requests queued for the translator when it is stopped are dropped, not translated.
    #[test]
    fn a_stopped_translator_thread_drops_what_waits() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Barrier};
        struct Counting(Arc<AtomicUsize>, Arc<Barrier>);
        impl crate::provider::Translator for Counting {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, crate::provider::Failure> {
                if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                    // The first one is on its way while Stop is pressed and two more wait.
                    self.1.wait();
                    self.1.wait();
                }
                Ok(batch.lines.iter().map(|l| l.text.clone()).collect())
            }
        }
        let (calls, turn) = (Arc::new(AtomicUsize::new(0)), Arc::new(Barrier::new(2)));
        let thread = TranslatorThread::start(Box::new(Counting(calls.clone(), turn.clone())));
        let request = || Request { target: "en".into(), keys: vec!["Salut".into()], batch: Batch { target: "en".into(), lines: vec![Item { text: "Salut".into(), source: None }] }, world: false, forward: vec![None], asked: std::time::Instant::now() };
        thread.send.send(request()).unwrap();
        turn.wait();
        thread.send.send(request()).unwrap();
        thread.send.send(request()).unwrap();
        thread.stop.store(true, Ordering::Relaxed);
        turn.wait();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "the two waiting are dropped");
    }

    /// Its rows read over more than [`crate::track::SHORT_LIVED_S`] before: tests of an established row's checks.
    fn established(core: &mut Core) {
        for t in &mut core.tracker.tracks { t.first -= crate::track::SHORT_LIVED_S; }
    }

    // Geometry and retention fixtures start with these translations already approved.
    fn known_world(core: &mut Core, text:&str, answer:String) {
        core.cache.put(&crate::roundtrip::cache_target("fr",text,true),text,answer);
    }

    struct Echo;
    impl Translator for Echo {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            Ok(batch.lines.iter().map(|l| format!("T {}", l.text)).collect())
        }
    }

    /// A line `degrees` to the right of straight ahead, 3 m away.
    fn line(text: &str, degrees: f32) -> Sighting {
        let a = degrees.to_radians();
        let mut pose = geometry::rotation([0.0, 1.0, 0.0], -a, [0.0; 3]);
        pose[0][3] = 3.0 * a.sin();
        pose[1][3] = 1.6;
        pose[2][3] = -3.0 * a.cos();
        Sighting { text: text.into(), letters: vec![], confidence: 0.95, placed: Placed { pose, width: 0.3, height: 0.06, measured: true, distance: 3.0 }, ink_bounded: false, leading_room: 0.0, letter_body: None, clear: None, colours: Colours { background: [250; 3], text: [0; 3] }, context: vec![], in_eye: [0.0; 3] }
    }

    fn gaze(degrees: f32) -> (V3, V3) {
        let a = degrees.to_radians();
        ([0.0, 1.6, 0.0], [a.sin(), 0.0, -a.cos()])
    }

    /// N4N-17: translations that could not be written are written once they can be, with no new one come meanwhile.
    #[test]
    fn translations_that_could_not_be_kept_are_kept_later() {
        let dir = std::env::temp_dir().join(format!("orbiters-translate-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("folder").join("kept.jsonl");
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.keep_cache(path.clone());
        core.cache.put("fr", "Exit", "Sortie".into());
        core.cache_changed = true;
        // A file where its folder goes.
        std::fs::write(dir.join("folder"), b"").unwrap();
        core.save_cache(true);
        assert_eq!(core.log.len(), 1, "{:?}", core.log);
        // Not at every look.
        core.save_cache(false);
        assert_eq!(core.log.len(), 1);
        std::fs::remove_file(dir.join("folder")).unwrap();
        core.save_cache(true);
        assert_eq!(Cache::load(&path).get("fr", "Exit").map(String::as_str), Some("Sortie"));
        // And then no more.
        std::fs::remove_file(&path).unwrap();
        core.save_cache(true);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Until every line followed is translated (the translator answers on its own thread).
    fn settle(core: &mut Core, lines: &dyn Fn() -> Vec<Sighting>, at: f32) -> Scene {
        for k in 0..200 {
            core.tracker.update(k as f64 * 0.01, lines(), &|_| Seen::Open);
            let scene = core.after_look(k as f64 * 0.01, gaze(at), Default::default());
            if core.tracker.tracks.iter().all(|t| core.cached(&t.text).is_some()) && k > 2 {
                return scene;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never translated");
    }

    #[test]
    fn room_below_includes_a_label_reaching_sideways_over_the_descender() {
        let mut source=line("Road",0.).placed;
        source.pose=crate::geometry::IDENTITY;
        source.width=0.3;source.height=0.1;
        let mut next=source;
        next.pose[0][3]=0.5;
        next.pose[1][3]=-0.13;
        assert!(vertical_room(&source,0.,0.4,[next].into_iter())[1].is_infinite());
        let mut label=next;label.width=0.72;
        assert!((vertical_room(&source,0.,0.4,[next,label].into_iter())[1]-0.03).abs()<1e-5);
    }

    #[test]
    fn short_world_labels_need_a_cached_round_trip_before_their_first_paint() {
        struct Model(Arc<std::sync::Mutex<Vec<String>>>);
        impl Translator for Model {
            fn translate(&mut self, batch:&Batch)->Result<Vec<String>,Failure> {
                Ok(batch.lines.iter().map(|l| {
                    self.0.lock().unwrap().push(l.text.clone());
                    match (batch.target.as_str(),l.text.as_str()) {
                        ("en","Il est")=>"He is", ("fr","iwilignt"|"the iwilignt")=>"Il est", ("fr","Chairs")=>"Chaise", ("en","Chaise")=>"chair",
                        other=>panic!("unexpected {other:?}"),
                    }.to_owned()
                }).collect())
            }
        }
        let calls=Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut core=Core::new(None,Box::new(Model(calls.clone())),Reader {target:"fr".into(),reads:vec![]});
        core.tracker.world_reads=true;
        core.cache.put("fr","Iwilignt","Il est".into());
        // Look until the round trip (answered on the translator's own thread) is in the cache and nothing is in flight: a fixed
        // number of looks failed under load (the release gate, 2026-12-20) when the answer came after the last one. The bound
        // only stops a hang; nothing may be painted at any look before or after the answer.
        for n in 0.. {
            core.tracker.update(n as f64,vec![line("Iwilignt",0.)],&|_|Seen::Open);
            assert!(core.after_look(n as f64,gaze(0.),Default::default()).quads.is_empty());
            if n >= 100 && core.cached("Iwilignt").is_some() && !core.has_in_flight() { break; }
            assert!(n < 30_000, "the round trip never came back");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(core.cached("Iwilignt").map(String::as_str),Some("Iwilignt"));
        let refused=["Il est","iwilignt","the iwilignt","Il est","Il est"];
        assert_eq!(*calls.lock().unwrap(),refused);
        core.tracker.forget_rows();
        let correct=settle(&mut core,&||vec![line("Chairs",0.)],0.);
        assert_eq!(correct.quads.len(),1);
        assert_eq!(calls.lock().unwrap()[refused.len()..],["Chairs","Chaise"]);
    }

    #[test]
    fn one_letter_waits_for_two_whole_stereo_observations_before_translation() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.tracker.world_reads = true;
        core.tracker.update(0., vec![line("日",0.)], &|_| Seen::Open);
        core.ask(0.);
        assert!(core.in_flight.is_empty());
        core.tracker.update(1., vec![line("日",0.)], &|_| Seen::Open);
        core.ask(1.);
        assert_eq!(core.in_flight.len(), 1);
    }

    #[test]
    fn protected_addresses_never_acquire_a_quad_and_the_worker_copies_one_inside_prose() {
        struct JustProse;
        impl Translator for JustProse {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                Ok(batch.lines.iter().map(|line| match line.text.as_str() {
                    "Find us at" => "Retrouvez-nous sur".to_owned(),
                    other => panic!("a protected token reached the provider: {other}"),
                }).collect())
            }
        }
        let mut core = Core::new(None, Box::new(JustProse), Reader { target: "fr".into(), reads: vec![] });
        let bare = ["discord.gg/gnbxTvOB7g", "twitter.com/team", "patreon.com/creator", "@name", "ZX9-4Q"];
        for i in 0..3 {
            core.tracker.update(i as f64, bare.iter().enumerate().map(|(i,s)| line(s, 5. * i as f32)).collect(), &|_| Seen::Open);
            assert!(core.after_look(i as f64, gaze(0.), Default::default()).quads.is_empty());
            assert!(core.in_flight.is_empty() && core.cache.len()==0);
        }
        core.tracker = Tracker::default();
        let text = "Find us at discord.gg/gnbxTvOB7g";
        let scene = settle(&mut core, &|| vec![line(text, 0.)], 0.);
        assert_eq!(scene.quads.len(),1);
        assert_eq!(core.cached(text).map(String::as_str), Some("Retrouvez-nous sur discord.gg/gnbxTvOB7g"));
    }

    #[test]
    fn a_little_head_movement_does_not_swap_the_translations_shown() {
        // More lines than are shown (in one batch, so that all come at once), one every 3 degrees.
        let texts: Vec<String> = (0..MOST_SHOWN + 2).map(|i| format!("線 {i}")).collect();
        let lines = || texts.iter().enumerate().map(|(i, t)| line(t, i as f32 * 3.0 - 1.5 * (MOST_SHOWN + 1) as f32)).collect::<Vec<_>>();
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
        let first = settle(&mut core, &lines, 0.0);
        assert_eq!(first.quads.len(), MOST_SHOWN);
        let shown: HashSet<u64> = first.quads.iter().map(|q| q.track).collect();
        // The head turns 4 degrees: the lines at the edge are hardly more or less central than before.
        let after = core.after_look(10.0, gaze(4.0), Default::default());
        let now: HashSet<u64> = after.quads.iter().map(|q| q.track).collect();
        assert_eq!(now, shown, "the same translations stay");
        // Turned well away, the ones now central take over.
        let far = core.after_look(10.5, gaze(40.0), Default::default());
        let now: HashSet<u64> = far.quads.iter().map(|q| q.track).collect();
        assert_ne!(now, shown);
    }

    #[test]
    fn still_boards_share_a_check_per_crop_and_keep_every_shown_row_for_five_minutes() {
        use crate::geometry::{EyeView, Mirror, IDENTITY};
        let eye = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.,1.,-1.,1.]), size: [3200.,3200.] };
        for count in [1,20,40] {
            for boards in [1,3] {
                let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
                core.tracker.world_reads = true;
                let rows: Vec<_> = (0..count).map(|i| {
                    let text = format!("Source {i}");
                    known_world(&mut core, &text, format!("Label {i}"));
                    let mut row = line(&text, 0.);
                    row.placed.pose[0][3] = [-0.6, 0.0, 0.6][i % boards];
                    row.placed.pose[1][3] = (i / boards) as f32 * 0.025 - 0.45;
                    row.placed.width = 0.12;
                    row.placed.height = 0.018;
                    row
                }).collect();
                for at in [0.,1.] { core.tracker.update(at, rows.clone(), &|_| Seen::Open); }
                let mut scene = core.after_look(1., gaze(0.), Default::default());
                assert_eq!(scene.quads.len(), count);
                let ids: HashSet<_> = scene.quads.iter().map(|q| q.track).collect();
                let mut checks = vec![0; boards];
                for tick in 1..=200 {
                    let now = 1. + 1.5 * tick as f64;
                    let board = (tick-1) % boards;
                    let centre = eye.project(rows[board.min(count-1)].placed.centre()).unwrap()[0];
                    let area = if board >= count { [0,0,100,3200] } else { [(centre-120.) as u32,0,240,3200] };
                    let shown: Vec<_> = scene.quads.iter().map(|q| pipeline::Shown { track: Some(q.track), pose: q.pose, width: q.width, height: q.height }).collect();
                    let (opened, focus) = pipeline::source_checks(&core.tracker.tracks, &shown, &[eye;2], [area;2], now);
                    assert!(focus.is_none());
                    let read: Vec<_> = rows.iter().enumerate().filter(|(i,_)| i % boards == board && !opened.is_empty()).map(|(_,r)| r.clone()).collect();
                    assert_eq!(opened.len(), read.len());
                    checks[board] += usize::from(!opened.is_empty());
                    core.tracker.verified_rows.clone_from(&opened);
                    core.tracker.update(now, read, &|t| if opened.contains(&t.id) { Seen::Open } else { Seen::Covered { changed:false } });
                    scene = core.after_look(now, gaze(0.), Default::default());
                    assert_eq!(scene.quads.iter().map(|q| q.track).collect::<HashSet<_>>(), ids);
                }
                // Every 40 s at most once established (batch 1213: read again within the net), a few more while new.
                for (i,n) in checks.iter().enumerate() {
                    assert!(if i < count { (8..=10).contains(n) } else { *n == 0 }, "{count} rows, {boards} crops: {n} checks");
                }
            }
        }
    }

    #[test]
    fn a_clearer_read_keeps_the_translation_shown_until_its_own_comes() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
        let first = settle(&mut core, &|| vec![line("出口はこちら", 0.0)], 0.0);
        assert_eq!(first.quads.len(), 1);
        let id = first.quads[0].track;
        // A clearer read of the same line (one letter more): asked anew; meanwhile the old translation stays.
        let mut better = line("出口はこちらです", 0.0);
        better.confidence = 0.99;
        core.tracker.update(5.0, vec![better], &|_| Seen::Open);
        assert_eq!(core.tracker.tracks[0].text, "出口はこちらです");
        let scene = core.after_look(5.0, gaze(0.0), Default::default());
        assert!(scene.quads.iter().any(|q| q.track == id), "no gap while the new translation is on its way");
    }

    #[test]
    fn a_partial_read_leaves_the_known_translation_on_its_words() {
        use crate::geometry::{EyeView, Mirror, IDENTITY};
        use crate::ocr::{Line, TextBox};
        use crate::place::Pair;

        let pixels = vec![48; 80 * 80 * 4];
        let picture = pipeline::rgba(80, 80, &pixels);
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [80.0; 2] };
        let mut look = Look { pair: Pair { pictures: [picture; 2], from: [[0; 2]; 2], views: [view; 2] }, area: [0, 0, 80, 80], shown: &[], zoom: None };
        let read = |text: &str, x: f32| pipeline::ReadLines {
            complete: vec![Line {
                text: text.into(), boxed: TextBox { corners: [[x, 30.0], [60.0, 30.0], [60.0, 50.0], [x, 50.0]], score: 1.0, vertical: false },
                confidence: 1.0, reader: crate::ocr::Reader::Main, glyphs: vec![],
            }],
            ..Default::default()
        };
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.cache.put("fr", "Colliders", "Collisions".into());
        look.area = [35, 0, 45, 80];
        for t in [0.0, 0.4] {
            let scene = core.follow(t, &look, read("liders", 35.0), Default::default(), gaze(0.0));
            assert!(scene.quads.is_empty() && core.tracker.tracks.is_empty() && core.in_flight.is_empty());
            assert_eq!(scene.timings.retry_area, Some([0, 0, 80, 80]), "a cut in the read can be recovered with the head still");
        }
        look.area = [0, 0, 80, 80];
        core.follow(1.0, &look, read("Colliders", 20.0), Default::default(), gaze(0.0));
        let first = core.follow(1.4, &look, read("Colliders", 20.0), Default::default(), gaze(0.0));
        assert_eq!(first.quads.len(), 1);
        assert!(first.timings.retry_area.is_none());
        let original = &first.quads[0];
        look.area = [35, 0, 45, 80];
        for t in [2.0, 5.0, 30.0] {
            let scene = core.follow(t, &look, read("liders", 35.0), Default::default(), gaze(0.0));
            assert!(scene.timings.retry_area.is_none(), "a clipped read over an established line leaves the next look free");
            assert_eq!(scene.quads.len(), 1);
            assert_eq!((scene.quads[0].track, scene.quads[0].pose), (original.track, original.pose));
            assert!(Arc::ptr_eq(&scene.quads[0].picture, &original.picture));
            assert_eq!(core.tracker.get(original.track).unwrap().misses, 0);
            assert!(core.in_flight.is_empty());
        }
        let mut both = read("liders", 35.0);
        let mut next_row = both.complete[0].clone();
        for corner in &mut next_row.boxed.corners { corner[1] += 24.0; }
        both.complete.push(next_row);
        let scene = core.follow(31.0, &look, both, Default::default(), gaze(0.0));
        assert_eq!(scene.timings.retry_area, Some([0, 0, 80, 80]), "another clipped row beside the known one still gets read");
        assert_eq!(scene.quads[0].track, original.track);
    }

    #[test]
    fn a_verified_number_retires_the_old_words_without_requesting_a_translation() {
        use crate::geometry::{EyeView, Mirror, IDENTITY};
        let pixels = vec![48; 160 * 160 * 4];
        let image = pipeline::rgba(160,160,&pixels);
        let eye = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.,1.,-1.,1.]), size: [160.;2] };
        let look = Look { pair: crate::place::Pair { pictures: [image;2], views: [eye;2], from: [[0;2];2] },
            area: [0,0,160,160], shown: &[], zoom: None };
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        known_world(&mut core, "Door", "Porte".into());
        let read = |s| pipeline::ReadLines { world: Some(vec![line(s,0.)]), ..Default::default() };
        for time in [0.,1.] { core.follow(time,&look,read("Door"),Default::default(),gaze(0.)); }
        let id = *core.shown.iter().next().unwrap();
        let scene = core.follow(11., &look, read("12:30"), Timings { verified_rows: vec![id], ..Default::default() }, gaze(0.));
        assert!(scene.quads.is_empty() && core.tracker.tracks.is_empty());
        assert!(!core.in_flight.iter().any(|(_, k)| k == "12:30"));
    }

    #[test]
    fn unreadable_ink_in_either_eye_is_not_a_blank_source_check() {
        use crate::geometry::{EyeView, Mirror, IDENTITY};
        let eye = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.,1.,-1.,1.]), size: [800.;2] };
        let flat = vec![48; 800*800*4];
        let mut ink = flat.clone();
        for row in (0..800).step_by(2) { ink[row*800*4..(row+1)*800*4].fill(200); }
        let picture = |on| if on { pipeline::rgba(800,800,&ink) } else { pipeline::rgba(800,800,&flat) };
        let look = |left,right| Look {pair:crate::place::Pair {pictures:[picture(left),picture(right)],views:[eye;2],from:[[0;2];2]},area:[0,0,800,800],shown:&[],zoom:None};
        let mut core = Core::new(None, Box::new(Echo), Reader { target:"fr".into(), reads:vec![] });
        known_world(&mut core, "Gate", "Porte".into());
        let source = |found| pipeline::ReadLines { world:Some(if found { vec![line("Gate",0.)] } else { vec![] }), ..Default::default() };
        for time in [0.,1.] { core.follow(time,&look(true,true),source(true),Default::default(),gaze(0.)); }
        established(&mut core);
        let id = *core.shown.iter().next().unwrap();
        let check = || Timings { verified_rows:vec![id], ..Default::default() };
        // (Within the net: batch 1213, no line outlives its last read by more than it, inconclusive checks or not.)
        for (at,l,r) in [(12.,true,false),(25.,false,true),(60.,true,true)] {
            let scene = core.follow(at,&look(l,r),source(false),check(),gaze(0.));
            assert_eq!(scene.quads[0].track,id);
            assert!(core.tracker.get(id).unwrap().first_failed_check.is_none());
        }
        for at in [63.,67.,71.] {
            assert_eq!(core.follow(at,&look(true,true),source(false),Default::default(),gaze(0.)).quads[0].track,id);
        }
        assert_eq!(core.follow(80.,&look(false,false),source(false),check(),gaze(0.)).quads[0].track,id);
        assert!(core.follow(83.,&look(false,false),source(false),check(),gaze(0.)).quads.is_empty());
    }

    #[test]
    fn a_settled_near_word_has_no_hides_when_too_small_and_bounds_inconclusive_openings() {
        use crate::geometry::{EyeView, Mirror, IDENTITY};
        let eye=EyeView{eye:IDENTITY, mirror:Mirror::whole_eye([-1.,1.,-1.,1.]),size:[1200.;2]};
        let mut row=line("Platform",0.);
        row.placed.pose[1][3]=0.;
        let mut core=Core::new(None,Box::new(Echo),Reader{target:"fr".into(),reads:vec![]});
        core.tracker.world_reads=true;
        known_world(&mut core,"Platform","Quai".into());
        for at in [0.,1.] { core.tracker.update(at,vec![row.clone()],&|_| Seen::Open); }
        // Known to be on the world: a possible notice goes after 12 s, its checks being closer together until then.
        core.tracker.tracks[0].on_world=true;
        let quad=core.after_look(1.,gaze(0.),Default::default()).quads.remove(0);
        let face=pipeline::Shown{track:Some(quad.track),pose:quad.pose,width:quad.width,height:quad.height};
        let area=[[0,0,1200,1200];2];
        let ids=|core:&Core,v:EyeView,now| pipeline::source_checks(&core.tracker.tracks,&[face],&[v;2],area,now).0;
        let mut far=eye;
        far.eye[2][3]=8.;
        assert!(pipeline::projected_size(face.corners(),&far).unwrap()[1]<8.);
        for sec in 2..=301 {
            assert!(ids(&core,far,sec as f64).is_empty());
            assert!(core.tracker.get(quad.track).is_some());
        }
        let mut opened=Vec::new();
        for sec in 302..=601 {
            let at=sec as f64;
            if !ids(&core,eye,at).is_empty() {
                opened.push(sec);
                let track=core.tracker.tracks.iter_mut().find(|t|t.id==quad.track).unwrap();
                // Both kinds of inconclusive opening are physically visible. An unstamped
                // copy cannot teach a mirror delay. Reading texture cannot renew the source.
                match opened.len() {
                    1 => track.failed_world_opening(at,geometry::origin(&eye.eye),true),
                    2 => track.failed_world_opening(at,geometry::origin(&eye.eye),false),
                    _ => track.inconclusive(at,geometry::origin(&eye.eye)),
                }
            }
        }
        assert_eq!(opened,[302,322,362,442,562]);
        let track=core.tracker.get(quad.track).unwrap();
        assert_eq!((track.last_seen,track.mirror_delay_step),(1.,1));
        assert!(ids(&core,eye,601.).is_empty());
        let mut nearer=eye;
        nearer.eye[2][3]=-0.9;
        assert_eq!(ids(&core,nearer,601.),[quad.track]);
        core.tracker.verified_rows=vec![quad.track];
        core.tracker.update(601.,vec![row],&|_|Seen::Open);
        let track=core.tracker.get(quad.track).unwrap();
        assert!(track.inconclusive_opening.is_none());
        assert_eq!(track.mirror_delay_step,1,"reuse the successful delay at the next check");
    }

    #[test]
    fn registered_source_strokes_distinguish_removal_from_low_contrast_scale_and_occlusion() {
        use crate::geometry::{EyeView, Mirror, IDENTITY};
        const W: u32 = 640;
        const H: u32 = 256;
        let mut row = line("Menu", 0.);
        row.placed.pose = IDENTITY;
        row.placed.pose[2][3] = -2.;
        row.placed.width = 0.85;
        row.placed.height = 0.19;
        row.placed.distance = 2.;
        let text = [[17, 27, 21, 21, 17, 17, 17], [31, 16, 16, 30, 16, 16, 31], [17, 25, 25, 21, 19, 19, 17], [17, 17, 17, 17, 17, 17, 14]];
        let eyes = |back: f32, yaw: f32| {
            [-0.032, 0.032].map(|x| {
                let mut eye = geometry::rotation([0., 1., 0.], yaw, [0.; 3]);
                eye[0][3] = x;
                eye[2][3] = back;
                EyeView { eye, mirror: Mirror::whole_eye([-0.5, 0.5, -0.2, 0.2]), size: [W as f32, H as f32] }
            })
        };
        // Render both eyes independently. Behind the text is a textured plane at 3.5 m.
        // The hand is in front at 1.1 m and has a different disparity in each eye.
        let render = |views: [EyeView; 2], closed: bool, hand: bool| {
            views.map(|eye| {
                let mut pixels = vec![255; (W * H * 4) as usize];
                for y in 0..H {
                    for x in 0..W {
                        let (o, r) = eye.ray([x as f32 + 0.5, y as f32 + 0.5]);
                        let at = |depth: f32| geometry::add(o, geometry::scale(r, (-depth - o[2]) / r[2]));
                        let [sx, sy, _] = at(2.);
                        let (u, v) = (sx / row.placed.width + 0.5, 0.5 - sy / row.placed.height);
                        let [bx, by, _] = at(3.5);
                        let grain = |x: f32, y: f32| {
                            ((x * 91. + (y * 67.).sin() * 2.).sin() * 22. + (y * 113. + (x * 41.).cos() * 2.).sin() * 19. + (x * 54. + y * 49.).cos() * 14.)
                                as i32
                        };
                        let mut level = (121 + grain(bx, by)) as u8;
                        if !closed && (0.0..1.).contains(&u) && (0.0..1.).contains(&v) {
                            let col = (u * 24.) as usize;
                            let ink = col % 6 < 5 && text[col / 6][(v * 7.) as usize] & (16 >> (col % 6)) != 0;
                            level = if ink { 106 } else { 112 };
                        }
                        let [hx, hy, _] = at(1.1);
                        if hand && hx < 0. && hy.abs() < 0.15 {
                            level = (155 + grain(hx, hy)) as u8;
                        }
                        let i = ((y * W + x) * 4) as usize;
                        pixels[i..i + 3].fill(level);
                    }
                }
                pixels
            })
        };
        let initial = eyes(0., 0.);
        let source = render(initial, false, false);
        for (case, views, closed, hand) in [
            ("textured menu closure", initial, true, false),
            ("unchanged six-level ink", initial, false, false),
            ("one step back and rotated", eyes(0.55, 0.045), false, false),
            ("half covered", initial, false, true),
            ("foreground over the closed menu", initial, true, true),
        ] {
            let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
            known_world(&mut core, "Menu", "Sommaire".into());
            let feed = |core: &mut Core, time, views, pixels: &[Vec<u8>; 2], found, ids: Vec<u64>| {
                let look = Look {
                    pair: crate::place::Pair { pictures: [0, 1].map(|i| pipeline::rgba(W, H, &pixels[i])), views, from: [[0; 2]; 2] },
                    area: [0, 0, W, H],
                    shown: &[],
                    zoom: None,
                };
                core.follow(
                    time,
                    &look,
                    pipeline::ReadLines { world: Some(if found { vec![row.clone()] } else { vec![] }), ..Default::default() },
                    Timings { verified_rows: ids, ..Default::default() },
                    gaze(0.),
                )
            };
            feed(&mut core, 0., initial, &source, true, vec![]);
            let id = feed(&mut core, 1., initial, &source, true, vec![]).quads[0].track;
            established(&mut core);
            let current = render(views, closed, hand);
            assert_eq!(feed(&mut core, 11., views, &current, false, vec![id]).quads[0].track, id, "{case}");
            let second = feed(&mut core, 14., views, &current, false, vec![id]);
            if closed && !hand {
                assert!(second.quads.is_empty(), "{case}");
            } else {
                assert_eq!(second.quads[0].track, id, "{case}");
                let track = core.tracker.get(id).unwrap();
                assert!(track.source_strokes.is_some() && track.first_failed_check.is_none(), "{case}");
            }
        }
    }

    #[test]
    fn an_occluded_world_source_cannot_cover_its_row_forever() {
        // Batch 1213: no longer kept for minutes under its label while nothing reads its words. A row read only for a moment
        // goes once they went unread for SHORT_UNCONFIRMED_S, and a read of them gives it back under its identity.
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.tracker.world_reads = true;
        known_world(&mut core, "Gate open", "Ouvert".into());
        for at in [0., 1.] {
            core.tracker.update(at, vec![line("Gate open", 0.)], &|_| Seen::Open);
        }
        let id = core.after_look(1., gaze(0.), Default::default()).quads[0].track;
        for at in 2..=13 {
            core.tracker.update(at as f64, vec![], &|_| Seen::Covered { changed: false });
            assert_eq!(core.after_look(at as f64, gaze(0.), Default::default()).quads[0].track, id, "at {at} s");
        }
        // A busy reader and a clipped view cannot keep it longer.
        core.tracker.update(14., vec![], &|_| Seen::Masked);
        assert!(core.after_look(14., gaze(0.), Default::default()).quads.is_empty());
        for at in [20., 300., 370.] {
            core.tracker.update(at, vec![], &|_| Seen::Away);
            assert!(core.after_look(at, gaze(0.), Default::default()).quads.is_empty());
        }
        core.tracker.update(371., vec![line("Gate open", 0.)], &|_| Seen::Open);
        assert_eq!(core.after_look(371., gaze(0.), Default::default()).quads[0].track, id);
    }

    #[test]
    fn a_notice_s_line_goes_soon_after_the_notice_even_when_no_check_can_prove_it() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.tracker.world_reads = true;
        core.tracker.away_s = Some(60.0);
        let notice = "Starting: OVR Advanced Settings";
        known_world(&mut core, notice, "Démarrage : OVR Advanced Settings".into());
        for at in [0.0, 0.8] {
            core.tracker.update(at, vec![line(notice, 0.0)], &|_| Seen::Open);
        }
        let id = core.after_look(0.8, gaze(0.0), Default::default()).quads[0].track;
        let mut last_shown = 0.8;
        let mut at = 0.8;
        while at < 222.0 {
            at += 0.8;
            if (191.0..191.8).contains(&at) {
                // The one check of the log: the hide never showed in the mirror.
                let _ = core.unverified_peek(id, at);
            }
            core.tracker.update(at, vec![], &|_| Seen::Covered { changed: false });
            if core.after_look(at, gaze(0.0), Default::default()).quads.iter().any(|q| q.track == id) {
                last_shown = at;
            }
        }
        assert!(last_shown - 0.8 <= crate::track::SHORT_UNCONFIRMED_S + 0.8, "the notice's line stayed {:.1} s after its last read", last_shown - 0.8);
    }

    /// The same notice line while a menu is over the view: no look comes at all, and it still goes.
    #[test]
    fn a_line_goes_between_looks_while_none_come() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.tracker.world_reads = true;
        known_world(&mut core, "Invite received", "Invitation reçue".into());
        for at in [0.0, 0.8] {
            core.tracker.update(at, vec![line("Invite received", 0.0)], &|_| Seen::Open);
        }
        assert_eq!(core.after_look(0.8, gaze(0.0), Default::default()).quads.len(), 1);
        assert!(core.expire(5.0).is_none(), "nothing went yet: no new scene");
        let scene = core.expire(0.8 + crate::track::SHORT_UNCONFIRMED_S + 0.1).expect("the line went");
        assert!(scene.quads.is_empty());
        assert!(core.log.iter().any(|l| l.contains("went: its words unread")), "{:?}", core.log);
    }

    /// The net, for a line read over a long time (no longer short-lived) and then never again (covered, masked, its
    /// checks unproved): it goes after a minute, and a read of its words gives it back under the same identity.
    #[test]
    fn no_line_outlives_its_last_read_by_more_than_the_net() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.tracker.world_reads = true;
        known_world(&mut core, "Gate open", "Porte ouverte".into());
        for at in [0.0, 1.0, 30.0] {
            core.tracker.update(at, vec![line("Gate open", 0.0)], &|_| Seen::Open);
        }
        let id = core.after_look(30.0, gaze(0.0), Default::default()).quads[0].track;
        let mut at = 30.0;
        let mut last_shown = at;
        while at < 200.0 {
            at += 1.0;
            core.tracker.update(at, vec![], &|_| if at as u64 % 2 == 0 { Seen::Masked } else { Seen::Covered { changed: false } });
            if core.after_look(at, gaze(0.0), Default::default()).quads.iter().any(|q| q.track == id) {
                last_shown = at;
            }
        }
        assert!(last_shown - 30.0 <= crate::track::UNCONFIRMED_MOST_S, "kept {:.0} s unread", last_shown - 30.0);
        core.tracker.update(201.0, vec![line("Gate open", 0.0)], &|_| Seen::Open);
        assert_eq!(core.after_look(201.0, gaze(0.0), Default::default()).quads.iter().map(|q| q.track).collect::<Vec<_>>(), vec![id]);
    }

    /// A short-lived row's surroundings change under its label (the notice's panel went): it goes at that look.
    #[test]
    fn a_short_lived_line_goes_when_what_was_around_it_changes() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.tracker.world_reads = true;
        known_world(&mut core, "Friend request", "Demande d'ami".into());
        for at in [0.0, 0.8] {
            core.tracker.update(at, vec![line("Friend request", 0.0)], &|_| Seen::Open);
        }
        assert_eq!(core.after_look(0.8, gaze(0.0), Default::default()).quads.len(), 1);
        core.tracker.update(1.6, vec![], &|_| Seen::Covered { changed: false });
        assert_eq!(core.after_look(1.6, gaze(0.0), Default::default()).quads.len(), 1);
        core.tracker.update(2.4, vec![], &|_| Seen::Covered { changed: true });
        assert!(core.after_look(2.4, gaze(0.0), Default::default()).quads.is_empty());
    }

    /// A message in the world, read from two directions for a moment and then gone: three looks under its label without a word
    /// and it goes as soon as a notice does; after two it still has the time any line has.
    #[test]
    fn a_message_whose_place_is_found_empty_three_times_goes_as_a_notice_does() {
        for (looks, stays) in [(2, true), (3, false)] {
            let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
            core.tracker.world_reads = true;
            known_world(&mut core, "Round over", "Manche terminée".into());
            for at in [0.0, 1.7] { core.tracker.update(at, vec![line("Round over", 0.0)], &|_| Seen::Open); }
            core.tracker.tracks[0].on_world = true;
            for k in 0..looks { core.tracker.tracks[0].found_empty(8.0 + 1.7 * k as f64, [0.0; 3]); }
            core.tracker.expire(13.0);
            assert_eq!(core.tracker.tracks.len(), 1, "never sooner than a notice");
            core.tracker.expire(14.0);
            assert_eq!(!core.tracker.tracks.is_empty(), stays, "{looks} looks");
        }
    }

    /// Batch 1233: a sign's lines, read twice and under their own labels since, in front of a person who never keeps still
    /// enough for a check. All went after 12 s, as a notice's line does.
    #[test]
    fn a_sign_s_lines_stay_where_a_notice_s_goes() {
        let words = ["Pens", "Colliders", "Chairs", "Pickups", "Twilight", "Brushes"];
        let shown = |lines: &dyn Fn(f64) -> Vec<Sighting>, texts: &[&str], until: f64| {
            let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
            core.tracker.world_reads = true;
            for text in texts { known_world(&mut core, text, format!("T {text}")); }
            for at in [0.0, 1.7] { core.tracker.update(at, lines(at), &|_| Seen::Open); }
            let mut at = 1.7;
            while at < until {
                at += 1.7;
                core.tracker.update(at, vec![], &|_| Seen::Covered { changed: false });
            }
            core.after_look(at, gaze(0.0), Default::default()).quads.len()
        };
        let sign = |n: usize| move |_: f64| words[..n].iter().enumerate().map(|(i, w)| {
            let mut l = line(w, 0.0);
            l.placed.pose[1][3] -= 0.12 * i as f32;
            l
        }).collect::<Vec<_>>();
        assert_eq!(shown(&sign(6), &words, 60.0), 6, "a sign: many lines on one plane");
        assert_eq!(shown(&sign(2), &words, 60.0), 0, "two lines read from one place may be a notice");
        // One line read again at its place in the room from 10 degrees aside; and one that came along with the head.
        let aside = |at: f64| if at > 0.0 { 10f32.to_radians() } else { 0.0 };
        let still = |at: f64| { let mut l = line("Pens", 0.0); l.in_eye = [3.0 * aside(at).sin(), 0.0, -3.0 * aside(at).cos()]; vec![l] };
        assert_eq!(shown(&still, &words, 60.0), 1, "on the world: seen from elsewhere at the same place");
        assert_eq!(shown(&still, &words, 95.0), 0, "the net holds for a sign too");
        let along = |at: f64| { let mut l = line("Pens", if at > 0.0 { 2.0 } else { 0.0 }); l.in_eye = [0.0, 0.0, -3.0]; vec![l] };
        assert_eq!(shown(&along, &words, 60.0), 0, "it moved with the head");
    }

    /// Batch 1233: labels of a panel the built-in translator gets wrong show at their second reading, with no translator.
    #[test]
    fn a_panel_s_labels_show_at_once_without_the_translator() {
        struct Never;
        impl Translator for Never {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> { panic!("asked for {:?}", batch.lines) }
        }
        let mut core = Core::new(None, Box::new(Never), Reader { target: "fr".into(), reads: vec![] });
        core.know_labels();
        core.tracker.world_reads = true;
        let lines = || ["Pens", "Colliders", "Respawn Pickups"].iter().enumerate().map(|(i, w)| line(w, 12.0 * i as f32)).collect::<Vec<_>>();
        core.tracker.update(0.0, lines(), &|_| Seen::Open);
        assert!(core.after_look(0.0, gaze(0.0), Default::default()).quads.is_empty(), "read once");
        core.tracker.update(1.0, lines(), &|_| Seen::Open);
        let scene = core.after_look(1.0, gaze(0.0), Default::default());
        assert_eq!(scene.quads.len(), 3);
        assert_eq!(scene.activity, Activity::Looking);
        assert!(!core.has_in_flight());
    }

    /// Batch 1233: a look for a line cut by the crop's edge replaces an ordinary one. The lines it read whole where an
    /// ordinary look reads count; one at the edge it was not made for does not.
    #[test]
    fn a_look_for_a_cut_line_still_counts_the_others_it_read() {
        use crate::geometry::{EyeView, Mirror, IDENTITY};
        const W: u32 = 640;
        const H: u32 = 640;
        let views = [-0.032, 0.032].map(|x| {
            let mut eye = IDENTITY;
            eye[0][3] = x;
            EyeView { eye, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: [W as f32, H as f32] }
        });
        let pixels = vec![40; (W * H * 4) as usize];
        let look = Look { pair: crate::place::Pair { pictures: [pipeline::rgba(W, H, &pixels); 2], views, from: [[0; 2]; 2] }, area: [0, 0, W, H], shown: &[], zoom: None };
        let at = |text: &str, x: f32| {
            let mut l = line(text, 0.0);
            l.placed.pose = IDENTITY;
            l.placed.pose[0][3] = x;
            l.placed.pose[2][3] = -3.0;
            l
        };
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        let read = pipeline::ReadLines { world: Some(vec![at("Whole sentence in the middle", 0.0), at("Another sentence at the edge", 2.7)]), ..Default::default() };
        core.follow(0.0, &look, read, Timings { crop_retry: true, ..Default::default() }, ([0.0; 3], [0.0, 0.0, -1.0]));
        assert_eq!(core.tracker.tracks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Whole sentence in the middle"]);
    }

    #[test]
    fn a_never_verified_peek_withdraws_only_that_line_until_its_words_are_read_again() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.tracker.away_s = Some(60.0);
        for (text, translation) in [("Exit", "Sortie"), ("Lift", "Ascenseur")] {
            core.cache.put("fr", text, translation.into());
        }
        core.tracker.update(0.0, vec![line("Exit", 0.0), line("Lift", 15.0)], &|_| Seen::Open);
        assert_eq!(core.after_look(0.0, gaze(0.0), Default::default()).quads.len(), 2);
        let id = core.tracker.tracks[0].id;
        let neighbour = core.tracker.tracks[1].id;
        core.tracker.update(16.0, vec![], &|_| Seen::Away);

        assert!(core.unverified_peek(id, 16.4).is_none());
        core.tracker.update(16.4, vec![], &|_| Seen::Masked);
        let remaining = core.unverified_peek(id, 16.8).expect("second failed peek withdraws the stale label");
        assert_eq!(remaining.quads.len(), 1);
        assert_eq!(remaining.quads[0].track, neighbour);
        for look in 0..30 {
            core.tracker.update(17.0 + f64::from(look) * 0.4, vec![], &|_| Seen::Masked);
            assert!(core.tracker.get(id).is_none(), "nothing to peek again, even if the mirror never verifies");
        }

        core.tracker.update(30.0, vec![line("Exit", 0.0)], &|_| Seen::Open);
        let fresh = core.tracker.tracks.iter().find(|t| t.text == "Exit").unwrap();
        assert_ne!(fresh.id, id);
        assert!(!fresh.returned);
        let new_id = fresh.id;
        assert!(core.after_look(30.0, gaze(0.0), Default::default()).quads.iter().any(|q| q.track == new_id));
    }

    #[test]
    fn a_changed_gate_never_uses_its_previous_translation_while_waiting() {
        let (mut core, go, asked, _) = stepped();
        core.tracker.away_s = Some(60.0);
        let mut now = 0.0;
        core.tracker.update(now, vec![line("Gate 12", 0.0)], &|_| Seen::Open);
        go.send(()).unwrap();
        until("first label painted", &mut now, |t| !core.after_look(t, gaze(0.0), Default::default()).quads.is_empty());
        let old_id = core.tracker.tracks[0].id;
        now += 16.0;
        core.tracker.update(now, vec![], &|_| Seen::Away);
        for _ in 0..2 {
            now += 0.3;
            core.tracker.update(now, vec![line("Gate 13", 0.0)], &|_| Seen::Open);
        }
        let changed = core.after_look(now, gaze(0.0), Default::default());
        assert!(changed.quads.is_empty());
        until("new source requested", &mut now, |t| {
            core.after_look(t, gaze(0.0), Default::default());
            asked.lock().unwrap().iter().flatten().any(|text| text == "Gate 13")
        });
        go.send(()).unwrap();
        until("replacement painted", &mut now, |t| core.after_look(t, gaze(0.0), Default::default()).quads.iter().any(|q| q.track != old_id));
    }

    /// A translator that hands out a line each time the test lets it (`go`), and says which lines it was asked for, in order.
    /// Once `go` is dropped it runs freely. What it measures is in lines translated, not in time: with 150 ms a line by the wall
    /// clock, "shown within 600 ms" failed on a loaded machine (VR1115 flaky) and said nothing about the order.
    struct Stepped {
        go: std::sync::mpsc::Receiver<()>,
        asked: Arc<std::sync::Mutex<Vec<Vec<String>>>>,
        handed: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl Translator for Stepped {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            let mut out = Vec::new();
            self.translate_each(batch, &mut |_, t| out.push(t))?;
            Ok(out)
        }
        fn translate_each(&mut self, batch: &Batch, each: &mut dyn FnMut(usize, String)) -> Result<(), Failure> {
            self.asked.lock().unwrap().push(batch.lines.iter().map(|l| l.text.clone()).collect());
            for (i, l) in batch.lines.iter().enumerate() {
                // Waits for the test's word, or for nothing once it has none to give.
                let _ = self.go.recv();
                self.handed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                each(i, format!("T {}", l.text));
            }
            Ok(())
        }
    }

    /// A [`Stepped`] translator's core, its word, what it was asked and how many lines it handed out.
    type Asked = Arc<std::sync::Mutex<Vec<Vec<String>>>>;
    type Handed = Arc<std::sync::atomic::AtomicUsize>;
    fn stepped() -> (Core, std::sync::mpsc::Sender<()>, Asked, Handed) {
        let (go, gate) = std::sync::mpsc::channel();
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let handed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let core = Core::new(None, Box::new(Stepped { go: gate, asked: asked.clone(), handed: handed.clone() }), Reader { target: "en".into(), reads: vec![] });
        (core, go, asked, handed)
    }

    /// Looks, 10 ms of the core's clock (`t`) a turn, until `done`; the translator answers on its own thread, so the turns wait a little
    /// for it. The wall clock only says that it hangs.
    fn until(what: &str, t: &mut f64, mut done: impl FnMut(f64) -> bool) {
        let began = std::time::Instant::now();
        loop {
            *t += 0.01;
            if done(*t) {
                return;
            }
            assert!(began.elapsed() < std::time::Duration::from_secs(30), "{what}: never");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Enzo's 2026-11-14 log: 40 to 215 lines followed, asked 24 at a time in reading order, 21 s a batch; the sign he
    /// looked at waited for whole batches before its own. The line looked at goes first, in a small batch, and shows
    /// as soon as it is translated: after one line, not after its batch nor all 40.
    #[test]
    fn the_line_looked_at_is_translated_first_and_shows_at_once() {
        let (mut core, go, asked, handed) = stepped();
        let texts: Vec<String> = (0..40).map(|i| format!("線 {i}")).collect();
        // Lines from 60 degrees left to 57 right; the head looks at the one 21 degrees right ("線 27").
        let lines = || texts.iter().enumerate().map(|(i, t)| line(t, i as f32 * 3.0 - 60.0)).collect::<Vec<_>>();
        core.tracker.update(0.0, lines(), &|_| Seen::Open);
        let shown = |core: &mut Core, t: f64| {
            let scene = core.after_look(t, gaze(21.0), Default::default());
            scene.quads.iter().any(|q| core.tracker.get(q.track).is_some_and(|t| t.text == "線 27"))
        };
        let mut t = 0.0;
        until("the first batch asked for", &mut t, |t| {
            assert!(!shown(&mut core, t), "nothing is translated yet");
            !asked.lock().unwrap().is_empty()
        });
        let first = asked.lock().unwrap()[0].clone();
        assert!(first.len() > 1 && first.len() <= MOST_IN_BATCH, "a small batch: {first:?}");
        assert_eq!(first[0], "線 27", "the line looked at is asked for first: {first:?}");
        for near in ["線 26", "線 28"] {
            assert!(first.contains(&near.to_string()), "its neighbours come with it: {first:?}");
        }
        // One line translated: the translator waits for the next word, so whatever this machine's speed, the line looked at
        // is shown with only its own translation done.
        go.send(()).unwrap();
        until("the line looked at shown", &mut t, |t| shown(&mut core, t));
        assert_eq!(handed.load(std::sync::atomic::Ordering::SeqCst), 1, "shown at its own line, not its batch's {}", first.len());
        // Every line is translated in the end.
        drop(go);
        until("every line translated", &mut t, |t| {
            core.after_look(t, gaze(21.0), Default::default());
            core.tracker.tracks.iter().all(|t| core.cached(&t.text).is_some())
        });
        assert_eq!(handed.load(std::sync::atomic::Ordering::SeqCst), 40, "each line once");
    }

    /// A line turned to while a batch is on its way goes into the next batch, before the lines asked for earlier.
    #[test]
    fn a_line_turned_to_goes_before_those_waiting() {
        let (mut core, go, asked, _) = stepped();
        let texts: Vec<String> = (0..30).map(|i| format!("札 {i}")).collect();
        let lines = || texts.iter().enumerate().map(|(i, t)| line(t, i as f32 * 4.0 - 60.0)).collect::<Vec<_>>();
        core.tracker.update(0.0, lines(), &|_| Seen::Open);
        let mut t = 0.0;
        until("the first batch asked for", &mut t, |t| {
            core.after_look(t, gaze(-60.0), Default::default());
            !asked.lock().unwrap().is_empty()
        });
        // The head turns to the far right while the first batch (the far left) is being translated: it is held until the
        // turn has been looked at a few times.
        for _ in 0..5 {
            t += 0.01;
            core.after_look(t, gaze(56.0), Default::default());
        }
        drop(go);
        until("札 29 translated", &mut t, |t| {
            core.after_look(t, gaze(56.0), Default::default());
            core.cached("札 29").is_some()
        });
        let asked = asked.lock().unwrap().clone();
        assert!(asked[0].contains(&"札 0".to_string()), "{asked:?}");
        assert_eq!(asked[1][0], "札 29", "the line turned to is next: {asked:?}");
    }

    /// The chain's times are measured from the picture: read, translated, shown. A line translated before shows at once.
    #[test]
    fn the_chain_is_timed_and_a_known_line_shows_at_once() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
        let scene = settle(&mut core, &|| vec![line("出口", 0.0)], 0.0);
        assert_eq!(scene.quads.len(), 1);
        let chains = std::mem::take(&mut core.chains);
        assert_eq!(chains.len(), 1, "one line shown for the first time: {chains:?}");
        assert!(!chains[0].known && chains[0].shown >= chains[0].translated && chains[0].translated >= 0.0, "{chains:?}");
        // The same text on another sign, later: from the cache, at the first look that reads it.
        // (Its place before the eye differs too: the same text at the same place before the eye is a notice that moves
        // with the head.)
        let mut other = line("出口", 40.0);
        other.in_eye = [1.0, 0.0, -2.0];
        core.tracker.update(10.0, vec![other], &|_| Seen::Away);
        let scene = core.after_look(10.0, gaze(40.0), Default::default());
        assert_eq!(scene.quads.len(), 1);
        let chains = std::mem::take(&mut core.chains);
        assert!(chains.len() == 1 && chains[0].known, "{chains:?}");
    }

    /// The room a label may take runs to the next line on its row: lines above or below, behind, or before it do not count.
    /// Round 4 (the sandbox, batch 1227): a world line shown keeps its size and place when a later look sees a neighbour nearer
    /// than before (it went small on its own box after a turn, then back).
    #[test]
    fn a_line_shown_keeps_its_size_when_a_neighbour_comes_nearer() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.tracker.world_reads = true;
        known_world(&mut core, "Rain", "La pluie qui tombe longtemps".into());
        known_world(&mut core, "Gate open", "Porte ouverte".into());
        for at in [0.0, 0.8] {
            core.tracker.update(at, vec![line("Rain", 0.0)], &|_| Seen::Open);
        }
        let first = core.after_look(0.8, gaze(0.0), Default::default()).quads[0].clone();
        // A neighbour on its row, right after it.
        for at in [1.6, 2.4, 3.2] {
            core.tracker.update(at, vec![line("Rain", 0.0), line("Gate open", 6.5)], &|_| Seen::Open);
            let quads = core.after_look(at, gaze(0.0), Default::default()).quads;
            let rain = quads.iter().find(|q| q.track == first.track).expect("still shown");
            assert!((rain.width - first.width).abs() < 1e-4 && (rain.height - first.height).abs() < 1e-4, "at {at} s: {} x {} from {} x {}", rain.width, rain.height, first.width, first.height);
        }
    }

    /// A flat picture (the desktop), whoever plays walking: first read from nearby, a line's translation shrinks with it as it is read from further off (it stayed a
    /// third larger than its sign for as long as nobody moved again), its picture painted once; on Windows it is as it was.
    #[test]
    fn a_flat_translation_is_as_large_as_its_line_was_last_read() {
        for sized in [true, false] {
            let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
            core.tracker.snap = true;
            core.sized_as_read = sized;
            core.cache.put(&crate::roundtrip::cache_target("fr", "Rain", false), "Rain", "La pluie".into());
            let mut read = |core: &mut Core, at: f64, by: f32| {
                let mut l = line("Rain", 0.0);
                (l.placed.width, l.placed.height, l.placed.measured) = (0.3 * by, 0.06 * by, false);
                core.tracker.update(at, vec![l], &|_| Seen::Open);
                core.after_look(at, gaze(0.0), Default::default()).quads.first().cloned()
            };
            read(&mut core, 0.0, 1.0);
            let near = read(&mut core, 0.8, 1.0).expect("shown");
            for (at, by) in [(1.6, 0.75), (2.4, 0.5), (3.2, 1.25)] {
                let q = read(&mut core, at, by).expect("still shown");
                let expect = if sized { by } else { 1.0 };
                assert!((q.width / near.width - expect).abs() < 0.01 && (q.height / near.height - expect).abs() < 0.01, "read {by} as large: {} x {} from {} x {}", q.width, q.height, near.width, near.height);
                assert!(Arc::ptr_eq(&q.picture, &near.picture), "painted once");
            }
        }
    }

    /// The first session in the real VRChat with this translator (2026-12-23, "JP Tutorial"'s log of updates): lines close to each other on one sign, each with a translation
    /// several times its length. Each stays off the others' words and translations, and as near its own as that allows.
    #[test]
    fn a_flat_translation_never_lies_on_another_line_or_its_translation() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
        core.tracker.snap = true;
        core.sized_as_read = true;
        let long = "The following two updates have been made so that the form of the pride can be changed and implemented";
        // (texts, degrees to the right, metres up, widths)
        let rows = [("更新ログ", 0.0, 0.16, 0.24), ("以下の二点を更新しました", 0.0, 0.08, 0.60), ("お気に入り登録", 1.0, 0.0, 0.40), ("フォルムを変更可能に", 9.0, 0.0, 0.30), ("画像全体の差し替え", 0.0, -0.08, 0.50)];
        for (text, ..) in rows {
            core.cache.put(&crate::roundtrip::cache_target("en", text, false), text, long.into());
        }
        let lines = || rows.iter().map(|&(text, right, up, width)| {
            let mut l = line(text, right);
            l.placed.pose[1][3] += up;
            (l.placed.width, l.placed.height, l.placed.measured) = (width, 0.06, false);
            l
        }).collect::<Vec<_>>();
        let mut quads = Vec::new();
        for at in [0.0, 0.8, 1.6] {
            core.tracker.update(at, lines(), &|_| Seen::Open);
            quads = core.after_look(at, gaze(0.0), Default::default()).quads;
        }
        assert_eq!(quads.len(), rows.len());
        // As the eye sees them: left, right, top, bottom, degrees off straight ahead.
        let seen = |p: crate::place::Placed| p.corners().map(|c| [c[0] / -c[2], c[1] / -c[2]]).iter().fold([f32::MAX, f32::MIN, f32::MAX, f32::MIN], |s, c| [s[0].min(c[0]), s[1].max(c[0]), s[2].min(c[1]), s[3].max(c[1])]);
        let shared = |a: [f32; 4], b: [f32; 4]| (a[1].min(b[1]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[2].max(b[2])).max(0.0);
        let quad = |q: &Quad| seen(crate::place::Placed { pose: q.pose, width: q.width, height: q.height, measured: false, distance: 0.0 });
        for q in &quads {
            let own = core.tracker.get(q.track).unwrap();
            assert!(shared(quad(q), seen(own.placed)) > 0.97 * shared(seen(own.placed), seen(own.placed)), "{}: covers its own words", own.text);
            for t in core.tracker.tracks.iter().filter(|t| t.id != q.track) {
                assert!(shared(quad(q), seen(t.placed)) < 1e-6, "{}'s translation lies on {}", own.text, t.text);
            }
            for o in quads.iter().filter(|o| o.track != q.track) {
                // (up to a twenty-fifth of a line's height, where covers fade: a longer one, as Windows' letters make it, leans a hair more than the line it starts from)
                let (a, b) = (quad(q), quad(o));
                let deep = (a[1].min(b[1]) - a[0].max(b[0])).min(a[3].min(b[3]) - a[2].max(b[2]));
                assert!(deep < 0.04 * (seen(own.placed)[3] - seen(own.placed)[2]), "{}'s translation lies on another's", own.text);
            }
        }
        // The same looks again: painted once, not anew at each.
        let again = { core.tracker.update(2.4, lines(), &|_| Seen::Open); core.after_look(2.4, gaze(0.0), Default::default()).quads };
        assert!(again.iter().all(|a| quads.iter().any(|q| Arc::ptr_eq(&q.picture, &a.picture))));
    }

    /// The same sign seen from the side: the boxes of its slanted lines are fatter than their letters, fan out, and lie on each other. Each translation gives way by half of that,
    /// down to its own letters.
    #[test]
    fn translations_of_slanted_lines_that_lie_on_each_other_stay_apart() {
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
        core.tracker.snap = true;
        core.sized_as_read = true;
        // (texts, metres up, widths, degrees anticlockwise)
        let rows = [("以下の二点を更新しました", 0.046, 0.70, 16.6), ("フォルムを変更可能に", 0.0, 0.70, 15.0), ("画像全体の差し替え", -0.046, 0.50, 13.6)];
        for (text, ..) in rows {
            core.cache.put(&crate::roundtrip::cache_target("en", text, false), text, "The following two updates have been made so that the form can be changed".into());
        }
        let lines = || rows.iter().map(|&(text, up, width, roll)| {
            let mut l = line(text, 0.0);
            l.placed.pose = geometry::compose(&l.placed.pose, &geometry::rotation([0.0, 0.0, 1.0], f32::to_radians(roll), [0.0; 3]));
            l.placed.pose[1][3] += up;
            (l.placed.width, l.placed.height, l.placed.measured) = (width, 0.06, false);
            l
        }).collect::<Vec<_>>();
        let mut quads = Vec::new();
        for at in [0.0, 0.8, 1.6] {
            core.tracker.update(at, lines(), &|_| Seen::Open);
            quads = core.after_look(at, gaze(0.0), Default::default()).quads;
        }
        assert_eq!(quads.len(), rows.len());
        // Points all over `a`, in parts of `b`'s half width and height.
        let on = |a: &crate::place::Placed, up: f32, b: &crate::place::Placed| {
            let mut out = Vec::new();
            for i in 0..=40 {
                for j in 0..=10 {
                    let v = geometry::sub(beside(a, [(i as f32 / 40.0 - 0.5) * a.width, (j as f32 / 10.0 - 0.5) * a.height * up]), b.centre());
                    out.push([2.0 * geometry::dot(v, geometry::axis(&b.pose, 0)) / b.width, 2.0 * geometry::dot(v, geometry::axis(&b.pose, 1)) / b.height]);
                }
            }
            out
        };
        let quad = |q: &Quad| crate::place::Placed { pose: q.pose, width: q.width, height: q.height, measured: false, distance: 0.0 };
        for q in &quads {
            let own = core.tracker.get(q.track).unwrap();
            assert!(on(&own.placed, 0.5, &quad(q)).iter().all(|p| p[0].abs() < 1.02 && p[1].abs() < 1.05), "{}: its letters are covered", own.text);
            for o in quads.iter().filter(|o| o.track != q.track) {
                // (their fading edges lie on each other, so that nothing shows between them)
                assert!(!on(&quad(q), 0.8, &quad(o)).iter().any(|p| p[0].abs() < 0.98 && p[1].abs() < 0.8), "{}'s translation lies on another's", own.text);
            }
        }
    }

    #[test]
    fn a_labels_room_ends_at_the_next_line_on_its_row() {
        let at = |x: f32, y: f32, z: f32, width: f32| {
            let mut pose = geometry::IDENTITY;
            pose[0][3] = x;
            pose[1][3] = y;
            pose[2][3] = z;
            crate::place::Placed { pose, width, height: 0.1, measured: true, distance: -z }
        };
        let pens = at(-0.66, 1.6, -4.3, 0.24);
        assert_eq!(room_after(&pens, std::iter::empty()), f32::INFINITY);
        let row_below = at(-0.6, 1.48, -4.3, 0.42);
        let bullet_before = at(-0.9, 1.6, -4.3, 0.05);
        let behind = at(-0.3, 1.6, -5.0, 0.3);
        assert_eq!(room_after(&pens, [&row_below, &bullet_before, &behind].into_iter()), f32::INFINITY);
        // A column of text starting 30 cm after the word's start.
        let next = at(-0.78 + 0.30 + 0.15, 1.6, -4.3, 0.3);
        let room = room_after(&pens, [&row_below, &next].into_iter());
        assert!((room - (0.30 - 0.01)).abs() < 1e-4, "{room}");
        // Right against it: never less than the word itself.
        let touching = at(-0.66 + 0.12 + 0.05, 1.6, -4.3, 0.1);
        assert_eq!(room_after(&pens, std::iter::once(&touching)), 0.24);
    }

    #[test]
    fn the_opaque_cover_reaches_the_recorded_leading_strokes_and_preserves_the_far_edge() {
        let mut p = line("Station", 0.).placed;
        // Projected in pixels along each row of the near17h H9 before frame.
        for (height, left, ink) in [(44., 1568.8, 1561.), (43., 1567.4, 1561.),
            (50., 1569.7, 1562.), (41., 1567.4, 1559.)] {
            p.width = 150.;
            p.height = height;
            p.pose[0][3] = left + p.width * 0.5;
            let (cover, _) = world_cover(p, &[], 0);
            let edge = cover.centre()[0] - cover.width * 0.5;
            assert!(edge + 0.06 * height < ink);
            assert!((edge + cover.width - (left + p.width)).abs() < 0.001);
            assert_eq!(cover.height, height);
        }
    }

    /// An answer that may not be shown (here one that spoils the account's name in its line) is not asked for again at once, for good: "JP Tutorial"'s log had such a line, and
    /// the translator ran without a pause for as long as it was in view.
    #[test]
    fn a_line_whose_answer_is_refused_is_asked_once() {
        struct Spoils(Arc<std::sync::atomic::AtomicUsize>);
        impl Translator for Spoils {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(batch.lines.iter().map(|_| "It goes to other@place.example now".into()).collect())
            }
        }
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut core = Core::new(None, Box::new(Spoils(asked.clone())), Reader { target: "en".into(), reads: vec![] });
        core.tracker.snap = true;
        let text = "まだワールド製作者のX(@tamsco274)が凍結し";
        let mut activity = Activity::Waking;
        for k in 0..40 {
            let at = f64::from(k) * 0.1;
            core.tracker.update(at, vec![line(text, 0.0)], &|_| Seen::Open);
            activity = core.after_look(at, gaze(0.0), Default::default()).activity;
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(matches!(activity, Activity::Looking), "nothing is awaited: {activity:?}");
        // Asked anew in another language.
        assert!(core.cached(text).is_none());
    }

    /// Bad answers kept by an earlier version are asked again, not shown for good.
    #[test]
    fn a_bad_answer_kept_from_before_is_forgotten() {
        let file = std::env::temp_dir().join(format!("orbiters-translate-bad-{}.jsonl", std::process::id()));
        std::fs::write(&file, "[\"en\",\"連絡はこちらに\",\"Contact us<unk>here\"]\n[\"en\",\"出口はこちらです\",\"The exit is here\"]\n").unwrap();
        let cache = Cache::load(&file);
        let _ = std::fs::remove_file(&file);
        assert_eq!(cache.get("en", "連絡はこちらに"), None);
        assert_eq!(cache.get("en", "出口はこちらです").map(String::as_str), Some("The exit is here"));
    }

    #[test]
    fn translations_are_kept_between_sessions() {
        let dir = std::env::temp_dir().join(format!("orbiters-translate-cache-{}", std::process::id()));
        let path = dir.join("translations.jsonl");
        let _ = std::fs::remove_file(&path);
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "fr".into(), reads: vec![] });
        core.keep_cache(path.clone());
        settle(&mut core, &|| vec![line("西口", 0.0)], 0.0);
        core.save_cache(true);
        // Another session, a translator that never answers: the sign seen before shows from the first look.
        struct Never;
        impl Translator for Never {
            fn translate(&mut self, _: &Batch) -> Result<Vec<String>, Failure> {
                std::thread::sleep(std::time::Duration::from_secs(5));
                Err(Failure::Busy)
            }
        }
        let mut next = Core::new(None, Box::new(Never), Reader { target: "fr".into(), reads: vec![] });
        next.keep_cache(path.clone());
        assert_eq!(next.cached("西口").map(String::as_str), Some("T 西口"));
        next.tracker.update(0.0, vec![line("西口", 0.0)], &|_| Seen::Open);
        next.tracker.update(0.3, vec![line("西口", 0.0)], &|_| Seen::Open);
        assert_eq!(next.after_look(0.3, gaze(0.0), Default::default()).quads.len(), 1);
        // A damaged line is skipped, the rest read.
        next.cache.put("fr", "東口", "Sortie est".into());
        next.cache.save(&path).unwrap();
        let valid = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("not json\n{valid}[\"fr\",\"East\",\"Est\"]\n")).unwrap();
        let c = Cache::load(&path);
        assert_eq!(c.get("fr", "East").map(String::as_str), Some("Est"));
        assert_eq!(c.get("fr", "東口").map(String::as_str), Some("Sortie est"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod stop_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    /// A translator in a long batch that ends it as soon as it is told nobody waits.
    struct Long {
        stop: Option<Arc<AtomicBool>>,
        started: Arc<AtomicBool>,
        dropped: Arc<AtomicBool>,
    }

    impl Translator for Long {
        fn stop_when(&mut self, stop: Arc<AtomicBool>) {
            self.stop = Some(stop);
        }
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            self.started.store(true, Ordering::Relaxed);
            // Ten seconds of work, step by step, unless stopped.
            for _ in 0..1000 {
                if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Relaxed)) {
                    return Err(Failure::BadAnswer("stopped".into()));
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Ok(batch.lines.iter().map(|l| l.text.clone()).collect())
        }
    }

    impl Drop for Long {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::Relaxed);
        }
    }

    /// Batch 1203: turned off in the middle of a batch, the translator stops at its next step and goes, with what it holds,
    /// instead of finishing a batch nobody waits for (a batch of eight lines takes the built-in one up to 4 s).
    #[test]
    fn a_translator_no_longer_wanted_goes_in_the_middle_of_a_batch() {
        let (started, dropped) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let thread = TranslatorThread::start(Box::new(Long { stop: None, started: started.clone(), dropped: dropped.clone() }));
        let batch = Batch { target: "en".into(), lines: vec![crate::provider::Item { text: "Bonjour".into(), source: None }] };
        thread.send.send(Request { target: "en".into(), keys: vec!["bonjour".into()], batch, world: false, forward:vec![], asked: std::time::Instant::now() }).unwrap();
        let t = std::time::Instant::now();
        while !started.load(Ordering::Relaxed) && t.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(started.load(Ordering::Relaxed), "the batch began");
        let off = std::time::Instant::now();
        drop(thread);
        while !dropped.load(Ordering::Relaxed) && off.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(dropped.load(Ordering::Relaxed), "the translator went");
        assert!(off.elapsed() < std::time::Duration::from_millis(500), "within a step of Off, not the batch's ten seconds: {:?}", off.elapsed());
    }

    /// Idle unload: after a batch completes and no new lines arrive for `idle_unload`,
    /// `TranslatorThread` calls `rest()` and then `unload_idle()`; the next batch reloads cleanly.
    #[test]
    fn idle_translator_rests_then_unloads_and_reloads_on_next_batch() {
        use std::sync::atomic::AtomicUsize;
        struct IdleSpy {
            loads: Arc<AtomicUsize>,
            rests: Arc<AtomicUsize>,
            unloads: Arc<AtomicUsize>,
            loaded: bool,
        }
        impl Translator for IdleSpy {
            fn rest(&mut self) {
                self.rests.fetch_add(1, Ordering::SeqCst);
            }
            fn unload_idle(&mut self) {
                if self.loaded {
                    self.loaded = false;
                    self.unloads.fetch_add(1, Ordering::SeqCst);
                }
            }
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                if !self.loaded {
                    self.loaded = true;
                    self.loads.fetch_add(1, Ordering::SeqCst);
                }
                Ok(batch.lines.iter().map(|l| format!("T:{}", l.text)).collect())
            }
        }
        let (loads, rests, unloads) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let thread = TranslatorThread::start_with_idle(
            Box::new(IdleSpy { loads: loads.clone(), rests: rests.clone(), unloads: unloads.clone(), loaded: false }),
            std::time::Duration::from_millis(60),
        );
        // Before any batch: 0 loads, 0 unloads.
        std::thread::sleep(std::time::Duration::from_millis(90));
        assert_eq!(loads.load(Ordering::SeqCst), 0, "lazy: nothing loaded before first batch");
        assert_eq!(unloads.load(Ordering::SeqCst), 0);

        // First batch loads once, then rests & unloads after idle timeout.
        let req = |text: &str| Request {
            target: "en".into(),
            keys: vec![text.into()],
            batch: Batch { target: "en".into(), lines: vec![Item { text: text.into(), source: None }] },
            world: false,
            forward: vec![None],
            asked: std::time::Instant::now(),
        };
        thread.send.send(req("Bonjour")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while unloads.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert!(rests.load(Ordering::SeqCst) >= 1, "rest() called before/at unload");
        assert_eq!(unloads.load(Ordering::SeqCst), 1, "unload_idle() called after quiet spell");

        // Second batch reloads cleanly and unloads again when idle.
        thread.send.send(req("Merci")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while unloads.load(Ordering::SeqCst) < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert_eq!(loads.load(Ordering::SeqCst), 2, "reloaded on demand for second batch");
        assert_eq!(unloads.load(Ordering::SeqCst), 2, "unloaded cleanly a second time");
    }
}
