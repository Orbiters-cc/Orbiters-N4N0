//! How much of the text a person can read in a headset's view is found, read, followed and translated (batch 1235), and where the
//! rest is lost. Takes a folder of whole left-eye pictures (`<name>.png`) with their lines (`<name>.tsv`: the line's middle from
//! its start to its end `x0 y0 x1 y1`, its height, a flag, its words; "-" for a place not known; flag `h`: hard for a person too,
//! counted apart). Each picture is stood in the room and seen by both eyes, the head never quite still, and read look after look
//! as the overlay reads the world.
//! `cargo run --release --example translate_ruler -- <folder> [--only a,b] [--looks 10] [--depth 2.5] [--target fr] [--lines]
//! [--sightings] [--pictures <folder>]`. Needs `ORBITERS_TRANSLATE_MODELS` and `ORBITERS_ONNXRUNTIME`. The translator is a stand-in.

use orbiters_translate::core::{Core, Reader, Scene};
use orbiters_translate::geometry::{self, EyeView, Mirror, M34, V3};
use orbiters_translate::language::needs_translating;
use orbiters_translate::picture::{composite, Picture};
use orbiters_translate::pipeline::{self, Engine, Look, Shown};
use orbiters_translate::place::Pair;
use orbiters_translate::provider::{Batch, Failure, Translator};
use orbiters_translate::track::alike;
use std::path::PathBuf;

const RAW: [[f32; 4]; 2] = [[-1.376, 0.839, -1.376, 0.900], [-0.839, 1.376, -1.376, 0.900]];
const READS_AS: f32 = 0.8;

/// Marks what it is given, and takes the mark off again when a short label is translated back.
struct Marks;
impl Translator for Marks {
    fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
        Ok(batch.lines.iter().map(|l| l.text.strip_prefix("tr. ").map_or_else(|| format!("tr. {}", l.text), str::to_owned)).collect())
    }
}

struct Label {
    /// Start, end, height.
    at: Option<([f32; 2], [f32; 2], f32)>,
    hard: bool,
    text: String,
    found: bool,
    read: f32,
    both: bool,
    settled: Option<f64>,
    shown: Option<f64>,
    why: std::collections::BTreeMap<&'static str, u32>,
}

impl Label {
    fn near(&self, p: [f32; 2]) -> bool {
        let Some((a, b, h)) = self.at else { return true };
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1.0);
        let (u, v) = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l, ((p[1] - a[1]) * dx - (p[0] - a[0]) * dy) / l);
        u > -0.2 * h && u < l + 0.2 * h && v.abs() < 0.6 * h
    }
    fn is(&self, text: &str, p: [f32; 2]) -> bool {
        // (Capitals read for small letters of the same shape are the same words.)
        self.near(p) && alike(&self.text.to_lowercase(), &text.to_lowercase()) >= READS_AS
    }
}

fn labels(path: &std::path::Path) -> anyhow::Result<Vec<Label>> {
    Ok(std::fs::read_to_string(path)?.lines().filter(|l| !l.trim().is_empty()).map(|l| {
        let p: Vec<&str> = l.split('\t').collect();
        let n: Vec<f32> = p[..5].iter().filter_map(|v| v.parse().ok()).collect();
        Label { at: (n.len() == 5).then(|| ([n[0], n[1]], [n[2], n[3]], n[4])), hard: p[5] == "h", text: p[6].to_owned(), found: false, read: 0.0, both: false, settled: None, shown: None, why: Default::default() }
    }).collect())
}

fn view(head: &M34, k: usize, size: [f32; 2]) -> EyeView {
    let x = if k == 0 { -0.032 } else { 0.032 };
    EyeView { eye: geometry::compose(head, &[[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]), mirror: Mirror::whole_eye(RAW[k]), size }
}

/// `picture`, what `rest` sees of a flat scene `depth` metres ahead, as `eye` sees that scene.
fn seen_from(picture: &Picture, rest: &EyeView, eye: &EyeView, depth: f32) -> Picture {
    let (w, h) = (picture.width, picture.height);
    let mut out = Picture::new(w, h, [0, 0, 0, 255]);
    let threads = 8;
    let rows = (h as usize).div_ceil(threads);
    std::thread::scope(|s| {
        for (k, part) in out.rgba.chunks_mut(rows * w as usize * 4).enumerate() {
            s.spawn(move || {
                for (i, px) in part.chunks_exact_mut(4).enumerate() {
                    let (x, y) = (i % w as usize, k * rows + i / w as usize);
                    let (o, d) = eye.ray([x as f32 + 0.5, y as f32 + 0.5]);
                    let t = (-depth - o[2]) / d[2];
                    if d[2] >= 0.0 || t <= 0.0 { continue; }
                    let Some(p) = rest.project(geometry::add(o, geometry::scale(d, t))) else { continue };
                    if p[0] < 0.0 || p[1] < 0.0 || p[0] >= w as f32 || p[1] >= h as f32 { continue; }
                    let c = picture.view().sample(p[0], p[1]);
                    px[..3].copy_from_slice(&c.map(|v| v.round() as u8));
                }
            });
        }
    });
    out
}

fn crop(p: &Picture, [x, y, w, h]: [u32; 4]) -> Picture {
    let mut out = Picture::new(w, h, [0; 4]);
    for (row, to) in out.rgba.chunks_exact_mut(w as usize * 4).enumerate() {
        let at = ((y as usize + row) * p.width as usize + x as usize) * 4;
        to.copy_from_slice(&p.rgba[at..at + to.len()]);
    }
    out
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = PathBuf::from(args.first().expect("a folder of eye pictures"));
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let has = |name: &str| args.iter().any(|a| a == name);
    let looks: usize = opt("--looks").map_or(10, |v| v.parse().unwrap());
    let depth: f32 = opt("--depth").map_or(2.5, |v| v.parse().unwrap());
    let target = opt("--target").unwrap_or_else(|| "fr".into());
    let only: Option<Vec<String>> = opt("--only").map(|v| v.split(',').map(str::to_owned).collect());
    let mut names: Vec<String> = std::fs::read_dir(&folder)?.flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".tsv").map(str::to_owned)).collect();
    names.sort();
    names.retain(|n| only.as_ref().is_none_or(|o| o.contains(n)));
    let mut engine = Some(Engine::load(2)?);
    let mut total = [[0usize; 7]; 2];
    let mut times: Vec<f64> = Vec::new();
    let mut costs: Vec<f32> = Vec::new();
    println!("{:<12} lines found read both-eyes followed shown | hard: lines shown | wrong other | looks ms/look", "picture");
    for name in &names {
        let mut labels = labels(&folder.join(format!("{name}.tsv")))?;
        labels.retain(|l| needs_translating(&l.text, &target, &[]));
        let picture = Picture::load_png(&folder.join(format!("{name}.png")))?;
        let size = [picture.width as f32, picture.height as f32];
        let rest = view(&geometry::IDENTITY, 0, size);
        let mut e = engine.take().unwrap();
        e.record_stereo = Some(Vec::new());
        let mut core = Core::new(Some(e), Box::new(Marks), Reader { target: target.clone(), reads: vec![] });
        let (mut tiles, mut retry) = (pipeline::Tiles::default(), None);
        let mut scene: Option<Scene> = None;
        let (mut now, mut spent) = (0.0f64, Vec::new());
        for k in 0..looks {
            // A head at rest still sways: some millimetres and tenths of a degree.
            let s = k as f32;
            let head = geometry::rotation([0.0, 1.0, 0.0], (0.25 * (s * 1.7).sin()).to_radians(), [0.004 * (s * 2.3).sin(), 0.003 * (s * 1.1).cos(), 0.004 * (s * 0.9).sin()]);
            let views = [0, 1].map(|k| view(&head, k, size));
            let eyes = views.map(|v| seen_from(&picture, &rest, &v, depth));
            let gaze: (V3, V3) = (geometry::origin(&head), geometry::scale(geometry::axis(&head, 2), -1.0));
            let shown: Vec<Shown> = scene.iter().flat_map(|s| &s.quads).map(|q| Shown { pose: q.pose, width: q.width, height: q.height, track: Some(q.track) }).collect();
            // Each eye captured only where the overlay captures it.
            let areas = pipeline::world_read_areas(&views, retry);
            let part = [0, 1].map(|k| crop(&eyes[k], areas[k]));
            let pipeline::Part { area, zoom } = if retry.is_some() { pipeline::Part { area: areas[0], zoom: None } } else { tiles.next(&views[0], areas[0], gaze.1, false) };
            let look = Look { pair: Pair { pictures: [part[0].view(), part[1].view()], from: areas.map(|a| [a[0], a[1]]), views }, area, shown: &shown, zoom };
            let mut engine = core.engine.take().unwrap();
            let exposed = pipeline::exposed_spellings(&core.tracker, &look, &[]);
            let began = std::time::Instant::now();
            let (read, mut timings) = engine.read_known_rows(&look, &[], None, &exposed)?;
            let ms = began.elapsed().as_secs_f32() * 1000.0;
            timings.crop_retry = retry.is_some();
            for l in &mut labels {
                l.found |= read.complete.iter().any(|r| l.at.is_some() && l.near(r.boxed.centre()) || l.is(&r.text, r.boxed.centre()))
                    || read.clipped.iter().any(|b| l.at.is_some() && l.near(b.centre()));
                l.read = read.complete.iter().filter(|r| l.near(r.boxed.centre())).map(|r| alike(&l.text, &r.text)).fold(l.read, f32::max);
                l.both |= read.world.iter().flatten().any(|s| rest.project(s.placed.centre()).is_some_and(|p| l.is(&s.text, p)));
            }
            for (b, text, sure, other, other_sure, why) in engine.record_stereo.as_mut().unwrap().drain(..) {
                if has("--trace") { println!("    checked {text:?} {sure:.2} / {other:?} {other_sure:.2} at {:.0?}: {why}", b); }
                let c = [0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3])];
                if let Some(l) = labels.iter_mut().find(|l| if l.at.is_some() { l.near(c) } else { l.is(&text, c) }) {
                    *l.why.entry(why).or_default() += 1;
                    if has("--lines") && why.starts_with("right conf") { println!("    eyes differ: {text:?} / {other:?}"); }
                }
            }
            core.engine = Some(engine);
            if has("--trace") {
                println!("LOOK {k} area {area:?} zoom {zoom:?} retry {} {ms:.0} ms: find {:.0} read {:.0} place {:.0}", retry.is_some(), timings.detect, timings.read, timings.place);
                for s in read.world.iter().flatten() { println!("    seen {:?} {:.2} at {:.3?} {:.3} x {:.3} measured {}", s.text, s.confidence, s.placed.centre(), s.placed.width, s.placed.height, s.placed.measured); }
            }
            // Every two-eye reading, for choosing how sure is sure: look, right / wrong / other, confidence, share of its letters
            // under 80 %, its letters' height in the eye (pixels).
            if has("--sightings") {
                for s in read.world.iter().flatten().filter(|s| needs_translating(&s.text, &target, &[])) {
                    let Some(p) = rest.project(s.placed.centre()) else { continue };
                    let verdict = if labels.iter().any(|l| l.is(&s.text, p)) { "right" } else if labels.iter().any(|l| l.at.is_some() && l.near(p)) { "wrong" } else { "other" };
                    let unsure = s.letters.iter().filter(|l| l.1 < 0.8).count() as f32 / s.letters.len().max(1) as f32;
                    let px = s.placed.height / 1.5 / (RAW[0][1] - RAW[0][0]) * size[0] / s.placed.distance.max(0.1);
                    println!("SIGHT {name} {k} {verdict} {:.3} {unsure:.2} {px:.0} {:?}", s.confidence, s.text);
                }
            }
            // As the overlay paces its looks.
            let taken = now;
            now += f64::from((1.5 * (ms + 20.0)).clamp(300.0, 1500.0).max(ms + 20.0)) / 1000.0;
            spent.push(ms);
            let s = core.follow(taken, &look, read, timings, gaze);
            retry = s.timings.retry_area;
            tiles.read(&views[0], area, &s.timings.unread);
            scene = Some(s);
            if has("--trace") {
                for l in core.log.drain(..) { println!("    log {l}"); }
                for t in &core.tracker.tracks { println!("    track {} {:?} x{} missed {} at {:.3?} {:.3} x {:.3}", t.id, t.text, t.sightings, t.misses, t.placed.centre(), t.placed.width, t.placed.height); }
            }
            let until = std::time::Instant::now() + std::time::Duration::from_millis(400);
            while core.has_in_flight() && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(3));
                if let Some(s) = core.poll(taken, gaze) { scene = Some(s); }
            }
            let at = taken + f64::from(ms) / 1000.0;
            for t in core.tracker.tracks.iter().filter(|t| t.settled()) {
                let Some(p) = rest.project(t.placed.centre()) else { continue };
                let drawn = scene.iter().flat_map(|s| &s.quads).any(|q| q.track == t.id);
                if let Some(l) = labels.iter_mut().find(|l| l.is(&t.text, p)) {
                    l.settled.get_or_insert(at);
                    if drawn { l.shown.get_or_insert(at); }
                }
            }
            if let Some(dir) = opt("--pictures").filter(|_| k + 1 == looks) {
                let mut after = eyes[0].clone();
                for q in scene.iter().flat_map(|s| &s.quads) { composite(&mut after, &views[0], &q.pose, q.width, q.height, &q.picture.rgba, q.picture.width, q.picture.height); }
                after.save_png(&PathBuf::from(dir).join(format!("{name}.png")))?;
            }
        }
        // What is followed that is no labelled line: over one (misread), or elsewhere (often a line too poor to be labelled).
        let (mut wrong, mut other) = (Vec::new(), Vec::new());
        for t in core.tracker.tracks.iter().filter(|t| t.settled()) {
            let Some(p) = rest.project(t.placed.centre()) else { continue };
            if labels.iter().any(|l| l.is(&t.text, p)) { continue; }
            if labels.iter().any(|l| l.at.is_some() && l.near(p)) { wrong.push(t.text.clone()) } else { other.push(t.text.clone()) }
        }
        let count = |hard: bool| {
            let of: Vec<&Label> = labels.iter().filter(|l| l.hard == hard).collect();
            let n = |f: &dyn Fn(&&&Label) -> bool| of.iter().filter(f).count();
            [of.len(), n(&|l| l.found), n(&|l| l.read >= READS_AS), n(&|l| l.both), n(&|l| l.settled.is_some()), n(&|l| l.shown.is_some())]
        };
        let (c, h) = (count(false), count(true));
        spent.sort_by(f32::total_cmp);
        println!("{name:<12} {:>5} {:>5} {:>4} {:>9} {:>8} {:>5} | {:>11} {:>5} | {:>5} {:>5} | {looks:>5} {:>7.0}", c[0], c[1], c[2], c[3], c[4], c[5], h[0], h[5], wrong.len(), other.len(), spent[spent.len() / 2]);
        for (t, c) in total.iter_mut().zip([c, h]) { for i in 0..6 { t[i] += c[i]; } }
        total[0][6] += wrong.len();
        total[1][6] += other.len();
        times.extend(labels.iter().filter(|l| !l.hard).filter_map(|l| l.shown));
        costs.extend(&spent);
        if has("--lines") {
            for l in &labels {
                println!("  {} {:<4} found {} read {:.2} both {} shown {} {:?} {:?}", if l.shown.is_some() { "ok " } else { "-- " }, if l.hard { "hard" } else { "" }, u8::from(l.found), l.read, u8::from(l.both), l.shown.map_or("never".into(), |t| format!("{t:.1} s")), l.text, l.why);
            }
            println!("  misread {wrong:?}\n  other {other:?}");
        }
        engine = core.engine.take();
    }
    times.sort_by(f64::total_cmp);
    costs.sort_by(f32::total_cmp);
    let at = |q: f64| times.get(((times.len() as f64 - 1.0) * q).max(0.0) as usize).copied().unwrap_or(f64::NAN);
    let [t, h] = total;
    println!("ALL {:>14} {:>5} {:>4} {:>9} {:>8} {:>5} | {:>11} {:>5} | {:>5} {:>5} | shown: {:.0} % of the readable lines, median {:.1} s, p90 {:.1} s; look median {:.0} ms p90 {:.0} ms",
        t[0], t[1], t[2], t[3], t[4], t[5], h[0], h[5], t[6], h[6], 100.0 * t[5] as f64 / t[0].max(1) as f64, at(0.5), at(0.9), costs[costs.len() / 2], costs[costs.len() * 9 / 10]);
    Ok(())
}
