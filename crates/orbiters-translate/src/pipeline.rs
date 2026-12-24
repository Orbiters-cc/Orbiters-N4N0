//! One look, from the two eyes' pictures to lines placed in the room: the text reader on the left eye (with our own
//! overlays masked out of it), each line measured with the right eye, placed, coloured, and compared with what
//! surrounded the lines already shown. Pure of SteamVR: the tests feed it still pictures.

use crate::geometry::{self, add, scale, EyeView, M34, V3};
use crate::ocr::{det_size, DetInput, Detector, Line, Polygon, Reader, Recogniser, Rgba, TextBox};
use crate::paint::Room;
use crate::place::{self, Pair, Placed};
use crate::track::{Colours, Seen, Sighting, Track};
use std::time::Instant;
mod edge;
mod retry;
mod source;
mod strokes;
mod tiles;
pub use strokes::SourceStrokes;
pub use edge::whole_source;
pub(crate) use retry::CropRetries;
pub use retry::CropRequest;
pub use tiles::{Part, Tiles};

/// Usually read a part 70% of the left eye wide and high, in the middle of what both eyes see, with extra disparity room in the right.
/// A crop-boundary retry replaces that pass and takes the right eye whole for stereo placement.
///
/// A headset's eye sees much further outward than inward (a Quest Pro's left eye 54 degrees to the left, 40 to the right), and what
/// only one eye sees can never pass the reader's two-eye check. Until batch 1235 the part lay in the middle of the eye's own picture:
/// from 46 degrees left, where the right eye sees nothing, to only 27 degrees right.
pub fn world_read_areas(views: &[EyeView; 2], retry: Option<[u32; 4]>) -> [[u32; 4]; 2] {
    let sizes = views.map(|v| v.size.map(|x| x as u32));
    let eyes = sizes.map(|[w, h]| [0, 0, w, h]);
    if let Some(area) = retry {
        return [edge::intersect(area, eyes[0]), eyes[1]];
    }
    if sizes.iter().any(|[w, _]| *w >= u32::MAX / 4) { return eyes; } // First capture, before SteamVR supplied the dimensions.
    // Where a far point at `x` of eye `k`'s picture is in the other's.
    let across = |k: usize, x: f32| {
        let (o, ray) = views[k].ray([x, 0.5 * views[k].size[1]]);
        views[1 - k].project(geometry::add(o, geometry::scale(ray, 1.0e4))).map(|p| p[0])
    };
    let [w, right] = [views[0].size[0], views[1].size[0]];
    let (from, to) = (across(1, 0.0).unwrap_or(0.0).clamp(0.0, w), across(1, right).unwrap_or(w).clamp(0.0, w));
    // (Eyes that share less than that much of their pictures: the part stays within the picture.)
    let (from, to) = if to - from >= 0.3 * w { (from, to) } else { (0.0, w) };
    let wide = 0.7 * w;
    let x = (0.5 * (from + to - wide)).clamp(0.0, w - wide);
    let shifted = across(0, x).unwrap_or(0.15 * right).clamp(0.0, 0.3 * right);
    let near = (shifted - 0.12 * right).max(0.0);
    let part = |x: f32, wide: f32, k: usize| [x.round() as u32, sizes[k][1] * 15 / 100, wide.round() as u32, sizes[k][1] * 70 / 100];
    [part(x, wide, 0), part(near, shifted + 0.7 * right - near, 1)]
}

/// Whether `area` is a part of the ordinary one, read at its own scale ([`Tiles`]).
fn closer(area: [u32; 4], ordinary: [u32; 4]) -> bool {
    area != ordinary && edge::intersect(area, ordinary) == area
}

/// The letters a pass over `area` can find: smaller ones, made as much smaller as that part is, are lost to the detector.
const FINDABLE_PX: f32 = 7.0;

/// One of our own overlays as it was when the pictures were taken: what to mask out of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub pose: M34,
    pub width: f32,
    pub height: f32,
    /// The translation of this track, if it is one.
    pub track: Option<u64>,
}

impl Shown {
    pub fn corners(&self) -> [V3; 4] {
        Placed { pose: self.pose, width: self.width, height: self.height, measured: true, distance: 0.0 }.corners()
    }
    /// Its outline in an eye's whole picture, a little larger than it is (its edges fade, and poses drift a little).
    pub fn outline(&self, view: &EyeView) -> Option<Polygon> {
        let grown = Shown { width: self.width * 1.06 + 0.01, height: self.height * 1.12 + 0.01, ..*self };
        let points: Option<Vec<[f32; 2]>> = grown.corners().iter().map(|c| view.project(*c)).collect();
        points.map(Polygon)
    }
}

/// A neighbouring cover that reaches into the recognition padding around the source.
/// Only a scheduling hint: its mask still applies until the capture proves its absence.
pub fn adjoining_cover(target: &Placed, own: u64, shown: &[Shown], view: &EyeView) -> Option<u64> {
    let source = Shown { track: Some(own), pose: target.pose, width: target.width, height: target.height };
    let p = source.outline(view)?.bounds();
    let height = p[3] - p[1];
    shown.iter().filter_map(|s| {
        let id = s.track?;
        if id == own { return None; }
        let b = s.outline(view)?.bounds();
        let overlap = p[2].min(b[2]) - p[0].max(b[0]);
        if overlap <= 0. { return None; }
        // The right-eye recognition crop extends 22% of the row height above and below it.
        let gap = (p[1] - b[3]).max(b[1] - p[3]);
        (gap < 0.22 * height).then_some((id, gap))
    }).min_by(|a,b| a.1.total_cmp(&b.1)).map(|(id,_)| id)
}

#[derive(Clone, Copy)]
pub struct PendingSource {
    pub track: u64,
    pub placed: Placed,
    /// The neighbouring cover whose absence must be verified before reading this row.
    pub cover: Option<u64>,
}

/// A neighbouring cover can block both the independent second reading of a new row and
/// a fresh reading of an expired one. Only request a row whose whole source is in view.
pub fn pending_source(
    tracks: &[Track], shown: &[Shown], views: &[EyeView; 2], areas: [[u32; 4]; 2], now: f64,
) -> Option<PendingSource> {
    let t = tracks.iter()
        .filter(|t| t.world_source && now >= t.retry_after && whole_source(&t.placed, views, areas)
            && if t.settled() { now >= t.last_seen + 24.0 && !shown.iter().any(|s| s.track == Some(t.id)) }
               else { now - t.last_seen <= crate::track::PROVISIONAL_S })
        .min_by(|a, b| a.retry_after.total_cmp(&b.retry_after).then(a.id.cmp(&b.id)))?;
    Some(PendingSource {
        track: t.id,
        placed: t.placed,
        cover: adjoining_cover(&t.placed, t.id, shown, &views[0]),
    })
}

/// Minimum perpendicular width and height in the projected quadrilateral, measured at
/// both ends of each edge. Shared with the actual paint-absence test.
pub fn projected_size(corners: [V3;4], view: &EyeView) -> Option<[f32;2]> {
    let [Some(a),Some(b),Some(c),Some(d)] = corners.map(|p| view.project(p)) else { return None };
    let altitude = |origin: [f32;2], x: [f32;2], y: [f32;2]| {
        let (x,y) = ([x[0]-origin[0],x[1]-origin[1]],[y[0]-origin[0],y[1]-origin[1]]);
        (x[0]*y[1]-x[1]*y[0]).abs()/y[0].hypot(y[1]).max(0.001)
    };
    Some([altitude(a,b,d).min(altitude(c,d,b)).min(altitude(b,a,c)).min(altitude(d,c,a)),
        altitude(a,d,b).min(altitude(c,b,d)).min(altitude(b,c,a)).min(altitude(d,a,c))])
}

/// Native-detail rereading needs its context on all sides; clipping that patch made a
/// central URL inconclusive even when its ink and submitted overlay just fitted.
fn native_patch(bounds: [f32;4]) -> [f32;4] {
    let [x,y,z,t]=bounds;
    let pad=(t-y).min(z-x).max(16.);
    [x-pad,y-pad,z+pad,t+pad]
}

/// Keep both the source and its paint inside the normal reading region of both eyes,
/// even on a widened crop retry. The extra space in the right eye is for disparity.
pub fn source_checkable(source: &Placed, face: &Shown, views: &[EyeView; 2], areas: [[u32;4];2]) -> bool {
    let ordinary = world_read_areas(views, None);
    let safe = [0,1].map(|k| edge::intersect(areas[k], ordinary[k]));
    let patch_fits = (0..2).all(|k| {
        let [Some(a),Some(b),Some(c),Some(d)] = source.corners().map(|p| views[k].project(p)) else { return false };
        let [x,y,z,t]=native_patch(Polygon(vec![a,b,c,d]).bounds());
        edge::inside(safe[k],[x,y]) && edge::inside(safe[k],[z,t])
    });
    patch_fits && whole_source(source, views, safe) && views.iter().all(|v| [source.corners(),face.corners()].into_iter()
        .all(|corners| projected_size(corners,v).is_some_and(|size| size.iter().all(|&d| d >= 8.))))
        && (0..2).all(|k| face.corners().into_iter()
        .all(|p| views[k].project(p).is_some_and(|px| edge::inside(safe[k], px))))
}

/// Select one crop's source checks. Every returned ID is an actual check target:
/// a blocking cover can be checked early to let a new neighbouring row settle.
pub fn source_checks(
    tracks: &[Track], shown: &[Shown], views: &[EyeView; 2], areas: [[u32; 4]; 2], now: f64,
) -> (Vec<u64>, Option<PendingSource>) {
    let ordinary = world_read_areas(views, None);
    let safe = [0,1].map(|k| edge::intersect(areas[k], ordinary[k]));
    // An urgent row is looked at wherever the whole of it was captured ([`urgent_area`]).
    let anywhere = [0,1].map(|k| edge::intersect(areas[k], [0, 0, views[k].size[0] as u32, views[k].size[1] as u32]));
    let pending = pending_source(tracks, shown, views, safe, now);
    let acquisition_cover = pending.filter(|p| tracks.iter().any(|t| t.id == p.track && !t.settled())).and_then(|p| p.cover);
    let mut ids = Vec::new();
    for face in shown {
        let Some(t) = face.track.and_then(|id| tracks.iter().find(|t| t.id == id)) else { continue };
        if !source_checkable(&t.placed, face, views, if t.urgent(now) { anywhere } else { safe }) { continue; }
        if t.wants_peek_from(now,geometry::origin(&views[0].eye)) || (acquisition_cover == Some(t.id) && t.can_lend_cover(now)) {
            ids.push(t.id);
        }
    }
    let focus = pending.filter(|p| p.cover.is_none_or(|id| ids.contains(&id)));
    (ids, focus)
}

/// The part of the left eye to read next so that a row whose words must soon be looked at ([`Track::urgent`]) is in it, when
/// it is whole in both eyes but outside the part an ordinary look reads: that part, moved over it. The nearest to it first.
pub fn urgent_area(tracks: &[Track], shown: impl Fn(u64) -> bool, views: &[EyeView; 2], next_look: f64) -> Option<[u32; 4]> {
    let sizes = views.map(|v| v.size.map(|x| x as u32));
    let ordinary = world_read_areas(views, None);
    let eyes = sizes.map(|[w, h]| [0, 0, w, h]);
    tracks.iter().filter(|t| shown(t.id) && t.urgent(next_look) && !whole_source(&t.placed, views, ordinary) && whole_source(&t.placed, views, eyes)).filter_map(|t| {
        let corners: Option<Vec<_>> = t.placed.corners().iter().map(|&c| views[0].project(c)).collect();
        let [x0, y0, x1, y1] = Polygon(corners?).bounds();
        // Room round the row for its label, longer and taller than its words.
        let room = [0.5 * (x1 - x0) + 40.0, 0.5 * (y1 - y0) + 40.0];
        let place = |at: u32, long: u32, eye: u32, from: f32, to: f32| {
            let most = eye.saturating_sub(long) as f32;
            (at as f32).min(from).max(to - long as f32).clamp(0.0, most) as u32
        };
        let [x, y, w, h] = ordinary[0];
        let area = [place(x, w, sizes[0][0], x0 - room[0], x1 + room[0]), place(y, h, sizes[0][1], y0 - room[1], y1 + room[1]), w, h];
        Some((area[0].abs_diff(x) + area[1].abs_diff(y), area))
    }).min_by_key(|(moved, _)| *moved).map(|(_, area)| area)
}

/// A label whose source needs no translation leaves its letters visible. A weaker
/// near-spelling of that known row must pass the same whole-span adjudication as a
/// deliberate opening. This list never asks for a capture, hide or detector retry.
pub fn exposed_spellings(tracker: &crate::track::Tracker, look: &Look, opened: &[u64]) -> Vec<(Placed,String)> {
    let area=[edge::intersect(look.area,edge::capture(&look.pair,0)),edge::capture(&look.pair,1)];
    tracker.known_rows().filter(|t| t.world_source && t.settled() && !opened.contains(&t.id)
        && !look.shown.iter().any(|face| face.track==Some(t.id))
        && whole_source(&t.placed,&look.pair.views,area))
        .map(|t|(t.placed,t.key.clone())).collect()
}

/// A look: the pair of pictures, the part of the left eye to read (whole-eye pixels: x, y, width, height) and our overlays.
pub struct Look<'a> {
    pub pair: Pair<'a>,
    pub area: [u32; 4],
    pub shown: &'a [Shown],
    /// A part about where the eye looks (whole-eye pixels) also read at its own scale, for text too small for the
    /// detector at the area's scale (on a large eye the area is scaled down two to three times).
    pub zoom: Option<[u32; 4]>,
}

/// What a look ran, the milliseconds it cost, and any missing area to acquire next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timings {
    pub detect: f32,
    pub read: f32,
    pub place: f32,
    pub lines: usize,
    /// The look read its zoomed part too.
    pub zoomed: bool,
    /// This capture was widened specifically for the last look's incomplete sources.
    pub crop_retry: bool,
    /// A target independently uncovered during a widened capture, if any.
    pub verified_rows: Vec<u64>,
    pub focused_row: Option<u64>,
    /// Whole-eye coordinates to capture and read on the next look when a software crop cut a line.
    pub retry_area: Option<[u32; 4]>,
    /// Lines found in the part read that are not followed yet ([`Tiles::read`]).
    pub unread: Vec<TextBox>,
}

#[derive(Clone, Debug, Default)]
pub struct ReadLines {
    /// Recognised source lines from complete left-eye detections; placement checks the other eye.
    pub complete: Vec<Line>,
    /// Bounds of incomplete detections in whole-eye pixels, retained as evidence for known lines.
    pub clipped: Vec<TextBox>,
    /// Software crop cuts, kept individually until compared with the tracked sources.
    pub crop_requests: Vec<CropRequest>,
    /// Stereo-checked placements for a world look. Flat pictures have their own placement policy.
    pub world: Option<Vec<Sighting>>,
}

/// The text reader's models, loaded. Secondary script recognisers (`korean`, `cyrillic`) are loaded
/// lazily on the first uncertain detection so typical English/Japanese/Latin worlds save ~60 MB of
/// ONNX RAM and start faster.
pub struct Engine {
    /// Filled only during an explicitly recorded sandbox check, including rejected opposite-eye reads.
    pub record_stereo: Option<Vec<([f32; 4], String, f32, String, f32, &'static str)>>,
    pub detector: Detector,
    pub main: Recogniser,
    pub korean: Option<Recogniser>,
    pub cyrillic: Option<Recogniser>,
    threads: usize,
    korean_attempted: bool,
    cyrillic_attempted: bool,
    /// The detector's input's longer side.
    pub detail: u32,
}

/// A line the main reader was not sure of is read by the other readers too, and the surest read wins.
const SURE: f32 = 0.85;
/// Lines read with less confidence than this are dropped.
const LEAST: f32 = 0.6;
/// On a flat picture, lines of three letters or fewer read with less confidence than this are dropped.
const SHORT_SURE: f32 = 0.85;

/// A targeted pass can use a different depth for the same photographed letters.
/// Keep one sighting per left detection and preserve an existing measured disparity.
fn add_focused_read(world: &mut Vec<Sighting>, confirmed: Sighting, view: &EyeView) {
    let middle = view.project(confirmed.placed.centre());
    let same_input = |s: &Sighting| s.text == confirmed.text && middle.is_some_and(|m| {
        let corners: Option<Vec<_>> = s.placed.corners().map(|p| view.project(p)).into_iter().collect();
        corners.is_some_and(|p| Polygon(p).contains(m))
    });
    if world.iter().any(|s| s.placed.measured && same_input(s)) { return; }
    world.retain(|s| !same_input(s));
    world.push(confirmed);
}

impl Engine {
    /// The models from [`crate::models::folder`], each on `threads` threads.
    /// Loads only the detector and primary recogniser up front; `korean` and `cyrillic` load on demand
    /// the first time an uncertain detection asks for secondary scripts.
    pub fn load(threads: usize) -> anyhow::Result<Self> {
        use crate::models::{path, DETECTOR, MAIN};
        let rec = |files: &[crate::models::ModelFile; 2], reader| Recogniser::load(&path(&files[0]), &path(&files[1]), reader, threads);
        Ok(Self {
            detector: Detector::load(&path(&DETECTOR), threads)?,
            main: rec(&MAIN, Reader::Main)?,
            korean: None,
            cyrillic: None,
            threads,
            korean_attempted: false,
            cyrillic_attempted: false,
            record_stereo: None,
            detail: 960,
        })
    }

    pub(crate) fn ensure_recogniser(&mut self, reader: Reader) {
        use crate::models::{path, CYRILLIC, KOREAN};
        match reader {
            Reader::Main => {}
            Reader::Korean => {
                if !self.korean_attempted {
                    self.korean_attempted = true;
                    self.korean = Recogniser::load(&path(&KOREAN[0]), &path(&KOREAN[1]), Reader::Korean, self.threads).ok();
                }
            }
            Reader::Cyrillic => {
                if !self.cyrillic_attempted {
                    self.cyrillic_attempted = true;
                    self.cyrillic = Recogniser::load(&path(&CYRILLIC[0]), &path(&CYRILLIC[1]), Reader::Cyrillic, self.threads).ok();
                }
            }
        }
    }

    fn ensure_other_readers(&mut self) {
        self.ensure_recogniser(Reader::Korean);
        self.ensure_recogniser(Reader::Cyrillic);
    }

    /// The lines of text in the look's part of the left eye, our overlays left out.
    pub fn read(&mut self, look: &Look) -> anyhow::Result<(ReadLines, Timings)> {
        self.read_look(look, None)
    }

    /// The world reader can recapture outside a detector pass on its next scheduled look.
    pub fn read_world(&mut self, look: &Look) -> anyhow::Result<(ReadLines, Timings)> {
        // A line cut by the edge of a closer part is whole in the ordinary one: nothing is captured anew for it.
        let ordinary = world_read_areas(&look.pair.views, None)[0];
        let (mut read, mut timings) = self.read_look(look, Some((look.pair.views[0].size.map(|v| v as u32), ordinary, !closer(look.area, ordinary))))?;
        let start = Instant::now();
        let placed = placements(look, &read.complete, &mut read.clipped, &mut read.crop_requests);
        if let Some(record) = self.record_stereo.as_mut() {
            for l in read.complete.iter().filter(|l| !placed.iter().any(|(p, _)| std::ptr::eq(*p, *l))) {
                record.push((l.boxed.bounds(), l.text.clone(), l.confidence, String::new(), 0.0, "cut in the other eye"));
            }
        }
        read.world = Some(source::verify(self, look, placed)?);
        timings.place += start.elapsed().as_secs_f32() * 1000.0;
        Ok((read, timings))
    }

    /// If the full-frame detector missed the verified opening, give this row a native-detail
    /// pass. Both passes use the captured stereo pair and the same overlay masks. A local
    /// detection still has to pass all the word, crop-edge, depth and other-eye checks.
    pub fn read_world_at(&mut self, look: &Look, target: &Placed) -> anyhow::Result<(ReadLines, Timings)> {
        self.read_world_rows(look, std::slice::from_ref(target))
    }

    /// One shared crop detection, then recover only missing verified rows from the same pixels.
    pub fn read_world_rows(&mut self, look: &Look, targets: &[Placed]) -> anyhow::Result<(ReadLines, Timings)> {
        let (mut read, mut timings) = self.read_world(look)?;
        for target in targets {
            self.complete_row(look, target, &mut read, &mut timings)?;
        }
        Ok((read, timings))
    }

    /// An isolated fragment or a near-identical spelling can disagree with the remaining
    /// letters of a settled row. Check the proposed replacement on the same pair before it votes.
    pub fn read_checked_rows(&mut self, look: &Look, settled: &[(Placed,String)], focus: Option<Placed>) -> anyhow::Result<(ReadLines, Timings)> {
        self.read_known_rows(look,settled,focus,&[])
    }

    /// The exposed rows contribute spelling evidence only. They never add a local detector pass.
    pub fn read_known_rows(&mut self, look: &Look, settled: &[(Placed,String)], focus: Option<Placed>, exposed: &[(Placed,String)]) -> anyhow::Result<(ReadLines, Timings)> {
        let targets: Vec<_> = settled.iter().map(|(p,_)| *p).chain(focus).collect();
        let (mut read,mut timings) = self.read_world_rows(look,&targets)?;
        let began = Instant::now();
        let world = read.world.as_mut().unwrap();
        for (old,key) in settled.iter().chain(exposed) {
            let pieces: Vec<_> = world.iter().filter(|s| crate::track::occupies_row(old,&s.placed)).collect();
            if pieces.is_empty() || pieces.iter().any(|s| crate::spelling::same_line(key, &crate::track::key(&s.text))) { continue; }
            // A detector can split a line at punctuation and verify only its suffix on
            // the old plane. Check shortened candidates across the original extent.
            let shortened = pieces.iter().any(|s| s.placed.width + old.height < old.width);
            if !shortened && !pieces.iter().any(|s| key.contains(&s.text) || crate::track::alike(key,&s.text) >= 0.75) { continue; }
            let widest = pieces.iter().max_by(|a,b| a.placed.width.total_cmp(&b.placed.width)).unwrap();
            let axis = geometry::axis(&widest.placed.pose,0);
            let one_span = pieces.iter().all(|s| geometry::dot(geometry::sub(s.placed.centre(),widest.placed.centre()),axis).abs() <= 0.5*widest.placed.width);
            let span = if one_span && widest.placed.width > old.width + old.height { widest.placed } else { *old };
            let Some(middle) = look.pair.views[0].project(span.centre()) else { continue };
            let nearest = read.complete.iter().min_by(|a,b| {
                let dist = |l: &Line| { let p = l.boxed.centre(); (p[0]-middle[0]).hypot(p[1]-middle[1]) };
                dist(a).total_cmp(&dist(b))
            });
            let reader = nearest.map_or(Reader::Main,|l| l.reader);
            let vertical = nearest.is_some_and(|l| l.boxed.vertical);
            let whole = if one_span { Some((**widest).clone()) } else {
                source::read_span(self,look,&span,reader,vertical)?
            };
            world.retain(|s| !crate::track::occupies_row(old,&s.placed));
            if let Some(word) = whole {
                let spelling = crate::track::key(&word.text);
                if spelling == *key || source::corroborates(self,look,&span,reader,vertical,&spelling)? {
                    world.push(word);
                    continue;
                }
            }
            // Recognising two different spellings on different crops of the very same
            // pixels is inconclusive. Keep that measurement from becoming a blank vote.
            let projected: Option<Vec<_>>=old.corners().into_iter().map(|p| look.pair.views[0].project(p)).collect();
            if let Some(corners)=projected.and_then(|v| v.try_into().ok()) {
                read.clipped.push(TextBox{corners,score:1.,vertical});
            }
        }
        timings.read += began.elapsed().as_secs_f32()*1000.;
        Ok((read,timings))
    }

    fn complete_row(&mut self, look: &Look, target: &Placed, read: &mut ReadLines, timings: &mut Timings) -> anyhow::Result<()> {
        let world = read.world.as_mut().unwrap();
        if world.iter().any(|s| crate::track::occupies_row(target, &s.placed)) { return Ok(()); }
        // A sparse look at a covered board can fit a different depth to the only long
        // word. Its previous plane is another hypothesis, subject to all the same pixel,
        // crop, disparity and two-eye word checks before it can count.
        if target.measured {
            let plane = place::Plane { point: target.centre(), normal: geometry::axis(&target.pose, 2) };
            let area = edge::intersect(look.area, edge::capture(&look.pair,0));
            let candidates = read.complete.iter().filter_map(|line| {
                if !line.boxed.corners.iter().all(|&p| edge::inside(area,p)) { return None; }
                let p = place::on_plane(&look.pair.views[0], &line.boxed, &plane, true)?;
                (crate::track::occupies_row(target,&p) && edge::fits_right(&look.pair,&line.boxed,&p)).then_some((line,p))
            }).collect();
            let start = Instant::now();
            for confirmed in source::verify(self, look, candidates)? {
                add_focused_read(world, confirmed, &look.pair.views[0]);
            }
            timings.place += start.elapsed().as_secs_f32() * 1000.;
            if world.iter().any(|s| crate::track::occupies_row(target,&s.placed)) { return Ok(()); }
        }
        let [Some(a), Some(b), Some(c), Some(d)] = target.corners().map(|p| look.pair.views[0].project(p)) else { return Ok(()) };
        let [x,y,z,t] = native_patch(Polygon(vec![a,b,c,d]).bounds());
        let x0=x.max(0.) as u32;
        let y0=y.max(0.) as u32;
        let area=edge::intersect(look.area,[x0,y0,(z.ceil() as u32).saturating_sub(x0),(t.ceil() as u32).saturating_sub(y0)]);
        if area[2] < 2 || area[3] < 2 || area == look.area { return Ok(()); }
        let pair = Pair { views: look.pair.views, pictures: look.pair.pictures, from: look.pair.from };
        let local = Look { pair, area, shown: look.shown, zoom: None };
        let (retry, cost) = self.read_world(&local)?;
        timings.detect += cost.detect;
        timings.read += cost.read;
        timings.place += cost.place;
        for confirmed in retry.world.into_iter().flatten().filter(|s| crate::track::occupies_row(target, &s.placed)) {
            add_focused_read(world, confirmed, &look.pair.views[0]);
        }
        Ok(())
    }

    fn read_look(&mut self, look: &Look, whole: Option<([u32; 2], [u32; 4], bool)>) -> anyhow::Result<(ReadLines, Timings)> {
        let from = look.pair.from[0];
        // In the picture's own pixels (it may be a part of the eye).
        let hidden: Vec<Polygon> = look
            .shown
            .iter()
            .filter_map(|s| s.outline(&look.pair.views[0]))
            .map(|p| Polygon(p.0.iter().map(|q| [q[0] - from[0] as f32, q[1] - from[1] as f32]).collect()))
            .collect();
        self.read_passes(look.pair.pictures[0], from, whole, look.area, look.zoom, &hidden)
    }

    /// [`Engine::read`] with our overlays' outlines given in the picture's own pixels (`hidden`); `area` and `zoom` in the
    /// whole eye's, the picture taken at `from` in it.
    pub fn read_masked(&mut self, left: Rgba, from: [u32; 2], area: [u32; 4], zoom: Option<[u32; 4]>, hidden: &[Polygon]) -> anyhow::Result<(ReadLines, Timings)> {
        self.read_passes(left, from, None, area, zoom, hidden)
    }

    fn read_passes(&mut self, left: Rgba, from: [u32; 2], whole: Option<([u32; 2], [u32; 4], bool)>, area: [u32; 4], zoom: Option<[u32; 4]>, hidden: &[Polygon]) -> anyhow::Result<(ReadLines, Timings)> {
        let mut timings = Timings::default();
        let captured = [from[0], from[1], left.width, left.height];
        let local = |r| {
            let [x, y, w, h] = edge::intersect(r, captured);
            [x - from[0], y - from[1], w, h]
        };
        let area = local(area);
        if area[2] == 0 || area[3] == 0 { return Ok((ReadLines::default(), timings)); }
        let hidden = hidden.to_vec();
        // What the detector and the recogniser read: the picture with our overlays filled with what surrounds them. With only
        // the detector's input greyed, a box's own margin reached into one beside its line, and the recogniser read our letters
        // with the line's (batch 1206 near board: "Colliders" with our "Les lois" drawn over its last letter read
        // "ColliderSLes lois", translated and drawn as "Collider avec la loi", which no read could ever confirm or remove).
        // Grey blocks on a dark board also read as shapes to the detector: "Pens", "Chairs" and "Ambience" beside them were
        // lost or cut (the recorded board, `tests/still.rs`); filled with their surroundings they are not there at all.
        let blanked = (!hidden.is_empty()).then(|| blank(left, &hidden));
        let reading = blanked.as_deref().map_or(left, |pixels| Rgba { width: left.width, height: left.height, pixels });
        let t = Instant::now();
        // Each box's lines, and their letters where measured on the way: a look measures a box's strokes once.
        let mut measured: Vec<(TextBox, Option<crate::runs::Ink>)> = Vec::new();
        let mut lines_of = |found: Vec<TextBox>| -> Vec<TextBox> {
            found.iter().flat_map(|b| crate::runs::lines_measured(reading, b)).map(|(b, ink)| {
                if let Some(ink) = ink { measured.push((b.clone(), ink)); }
                b
            }).collect()
        };
        let mut boxes: Vec<TextBox> = lines_of(self.detector.detect(&DetInput { picture: reading, area, size: det_size(area, self.detail), hidden: &[] })?);
        let near = match zoom.map(local) {
            Some(z) if z[2] != 0 && z[3] != 0 => {
                let near: Vec<TextBox> = lines_of(self.detector.detect(&DetInput { picture: reading, area: z, size: det_size(z, self.detail), hidden: &[] })?);
                // Batch 1209: a box of the far pass that the closer look sees as several lines one above the other (two lines
                // a few pixels apart drawn as one box at the far pass's scale) gives way to the closer look's lines.
                boxes.retain(|k| !merged_lines(k, &near));
                Some((z, near))
            }
            _ => None,
        };
        let known: Vec<_> = boxes.iter().map(|b| (b.bounds(), b.length())).collect();
        let mut clipped = Vec::new();
        let mut crop_requests = Vec::new();
        let mut complete = |b: &TextBox, pass, zoom: bool| {
            // Only its middle identifies our own overlay. The detector pads a word's
            // corners, which can run into a neighbouring overlay that was blanked.
            if hidden.iter().any(|h| h.contains(b.centre())) { return false; }
            if whole.is_some() && source::masked_row(b, &hidden) {
                clipped.push(b.clone());
                return false;
            }
            if let Some(area) = whole.filter(|w| !zoom && w.2).and_then(|(size, ordinary, _)| edge::retry_at_crop(b, pass, from, size, ordinary)) {
                crop_requests.push(CropRequest::new(b, from, area));
                clipped.push(b.clone());
                false
            } else if (whole.is_some() && !edge::whole_box(b,pass)) || edge::cuts_ink(reading, pass, b) {
                clipped.push(b.clone());
                false
            } else { true }
        };
        boxes.retain(|b| complete(b, area, false));
        if let Some((z, near)) = near {
            for b in near {
                let c = b.centre();
                let mut found_far = false;
                let longer = known.iter().any(|k| {
                    let there = c[0] >= k.0[0] && c[0] <= k.0[2] && c[1] >= k.0[1] && c[1] <= k.0[3];
                    found_far |= there;
                    there && k.1 > 1.1 * b.length()
                });
                if longer || !complete(&b, z, true) { continue; }
                // The same line at its own scale is read better, and the far pass may have found only a piece of it.
                let own = b.bounds();
                boxes.retain(|k| { let c = k.centre(); !(c[0] >= own[0] && c[0] <= own[2] && c[1] >= own[1] && c[1] <= own[3] && k.vertical == b.vertical && k.length() <= 1.1 * b.length()) });
                boxes.push(b);
            }
            timings.zoomed = true;
        }
        timings.detect = t.elapsed().as_secs_f32() * 1000.0;
        let t = Instant::now();
        let mut lines = self.main.read(reading, &boxes)?;
        let unsure: Vec<usize> = (0..lines.len()).filter(|&i| asks_others(&lines[i])).collect();
        if !unsure.is_empty() {
            self.ensure_other_readers();
            let unsure_boxes: Vec<_> = unsure.iter().map(|&i| lines[i].boxed.clone()).collect();
            for other in [self.korean.as_mut(), self.cyrillic.as_mut()].into_iter().flatten() {
                let reader = other.reader;
                for (k, l) in other.read(reading, &unsure_boxes)?.into_iter().enumerate() {
                    let i = unsure[k];
                    // A reader for one script reads any other as look-alike letters of its own ("o6po noxanoBaTb" for
                    // "Добро пожаловать", and sure of it): its read counts only in its own script.
                    if own_script(reader, &l.text) && !chinese_or_japanese(&lines[i]) && l.confidence > lines[i].confidence + 0.02 {
                        lines[i] = l;
                    }
                }
            }
        }
        // Only what is text: a line over an arrow, a word and a pictogram becomes the word, its box measured on its strokes.
        let mut lines: Vec<Line> = lines
            .iter()
            .flat_map(|l| match measured.iter().find(|(b, _)| *b == l.boxed) {
                Some((_, ink)) => crate::runs::split_measured(l, ink.as_ref()),
                None => crate::runs::split_seen(l, reading),
            })
            .collect();
        lines.retain(|l| l.confidence >= LEAST && !l.text.trim().is_empty());
        if whole.is_none() {
            // A flat picture has no other eye to confirm a read: a short one must be sure (batch 1209, a board at an angle with
            // letters 6 px high: "ンE7" at 66%, "カフ" at 80% for "カフェ部屋・チル部屋モデル", each painted over a part of its line).
            lines.retain(|l| l.text.chars().filter(|c| c.is_alphanumeric()).count() > 3 || l.confidence >= SHORT_SURE);
        }
        one_read_a_line(&mut lines);
        timings.read = t.elapsed().as_secs_f32() * 1000.0;
        timings.lines = lines.len();
        // The parent detector box passed the ink check. The recogniser's padding can still run
        // past the clear border of a complete word. Keep only the visible extent for projection.
        for l in &mut lines {
            for p in &mut l.boxed.corners {
                for i in 0..2 {
                    if area[i + 2] >= 2 {
                        p[i] = p[i].clamp((area[i] + 1) as f32, (area[i] + area[i + 2] - 1) as f32);
                    }
                }
            }
        }
        // Back to whole-eye pixels.
        for b in lines.iter_mut().map(|l| &mut l.boxed).chain(&mut clipped) {
            for c in &mut b.corners {
                *c = [c[0] + from[0] as f32, c[1] + from[1] as f32];
            }
        }
        Ok((ReadLines { complete: lines, clipped, crop_requests, world: None }, timings))
    }
}

/// `picture`'s pixels with each of `hidden` (its own pixels) filled with the median colour of a ring just outside it: what
/// the surface around our overlay is, so that a box reaching into one reads nothing there (a flat grey patch on a dark
/// sign can read as a letter).
pub fn blank(picture: Rgba, hidden: &[Polygon]) -> Vec<u8> {
    let mut out = picture.pixels.to_vec();
    let (w, h) = (picture.width as i32, picture.height as i32);
    let at = |x: i32, y: i32| {
        let i = ((y * w + x) * 4) as usize;
        [picture.pixels[i], picture.pixels[i + 1], picture.pixels[i + 2]]
    };
    for poly in hidden {
        let b = poly.bounds();
        if !b.iter().all(|v| v.is_finite()) {
            continue;
        }
        let (x0, y0, x1, y1) = ((b[0].floor() as i32).max(0), (b[1].floor() as i32).max(0), (b[2].ceil() as i32).min(w - 1), (b[3].ceil() as i32).min(h - 1));
        if x0 > x1 || y0 > y1 {
            continue;
        }
        let mut ring: Vec<[u8; 3]> = Vec::new();
        let (rx0, ry0, rx1, ry1) = (x0 - 3, y0 - 3, x1 + 3, y1 + 3);
        let inside = |x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h;
        for x in (rx0..=rx1).step_by(2) {
            for y in [ry0, ry1] {
                if inside(x, y) {
                    ring.push(at(x, y));
                }
            }
        }
        for y in (ry0..=ry1).step_by(2) {
            for x in [rx0, rx1] {
                if inside(x, y) {
                    ring.push(at(x, y));
                }
            }
        }
        let fill: [u8; 3] = if ring.is_empty() {
            [128; 3]
        } else {
            std::array::from_fn(|c| {
                let mut v: Vec<u8> = ring.iter().map(|p| p[c]).collect();
                v.sort_unstable();
                v[v.len() / 2]
            })
        };
        for y in y0..=y1 {
            for x in x0..=x1 {
                if poly.contains([x as f32 + 0.5, y as f32 + 0.5]) {
                    let i = ((y * w + x) * 4) as usize;
                    out[i..i + 3].copy_from_slice(&fill);
                }
            }
        }
    }
    out
}

/// Whether the main reader's `line` is given to the other readers: not when it is sure, nor (N4N-14) when no read of theirs would
/// replace it.
/// Batch 1209 (Enzo's board at an angle): a line read twice in one look (its own box, and a band of a box the far pass
/// drew over it and the lines below) is one line, the surer read: two reads mostly in the same place that read alike.
/// Before, both went to the tracker, which follows one read a look a line, and the second became a second translation.
fn one_read_a_line(lines: &mut Vec<Line>) {
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| lines[b].confidence.total_cmp(&lines[a].confidence));
    let area = |b: [f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let mut kept: Vec<usize> = Vec::new();
    let mut keep = vec![false; lines.len()];
    for i in order {
        let a = lines[i].boxed.bounds();
        let twice = kept.iter().any(|&j| {
            let b = lines[j].boxed.bounds();
            let both = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
            area(both) >= 0.6 * area(a).min(area(b)) && crate::track::alike(&lines[i].text, &lines[j].text) >= 0.75
        });
        if !twice {
            kept.push(i);
            keep[i] = true;
        }
    }
    let mut k = keep.into_iter();
    lines.retain(|_| k.next().unwrap_or(true));
}

/// Whether the closer look (`near`) sees two or more lines one above the other inside `k`, each thinner than it.
fn merged_lines(k: &TextBox, near: &[TextBox]) -> bool {
    if k.vertical {
        return false;
    }
    let b = k.bounds();
    let inside: Vec<&TextBox> = near
        .iter()
        .filter(|n| {
            let c = n.centre();
            !n.vertical && c[0] >= b[0] && c[0] <= b[2] && c[1] >= b[1] && c[1] <= b[3] && n.thickness() < 0.75 * k.thickness()
        })
        .collect();
    inside.iter().enumerate().any(|(i, a)| inside[i + 1..].iter().any(|c| (a.centre()[1] - c.centre()[1]).abs() > 0.6 * a.thickness().min(c.thickness())))
}

fn asks_others(line: &Line) -> bool {
    line.confidence < SURE && !chinese_or_japanese(line)
}

/// Read in Chinese characters or kana, and no guess: the other readers' reads do not count over it (西 read a little unsure became the
/// Korean reader's "뼈" at 0.94 in the sandbox).
fn chinese_or_japanese(line: &Line) -> bool {
    line.confidence >= 0.5 && crate::language::guess(&line.text).is_some_and(|g| g == "ja" || g == "zh")
}

/// Whether a read of the Korean or the Cyrillic reader has letters of its script.
fn own_script(reader: Reader, text: &str) -> bool {
    match reader {
        Reader::Main => true,
        Reader::Korean => text.chars().any(|c| ('\u{AC00}'..='\u{D7AF}').contains(&c) || ('\u{1100}'..='\u{11FF}').contains(&c) || ('\u{3130}'..='\u{318F}').contains(&c)),
        Reader::Cyrillic => text.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c)),
    }
}

/// The lines of a look placed in the room, with their colours and surroundings.
pub fn sightings(look: &Look, lines: &[Line], clipped: &mut Vec<TextBox>) -> Vec<Sighting> {
    place_lines(look, lines, clipped, &mut Vec::new())
}

pub(crate) fn place_lines(look: &Look, lines: &[Line], clipped: &mut Vec<TextBox>, requests: &mut Vec<CropRequest>) -> Vec<Sighting> {
    placements(look, lines, clipped, requests).into_iter().map(|(l, p)| sighting(look, l, p, colours(&look.pair, &l.boxed))).collect()
}

fn placements<'a>(look: &Look, lines: &'a [Line], clipped: &mut Vec<TextBox>, requests: &mut Vec<CropRequest>) -> Vec<(&'a Line, Placed)> {
    let area = edge::intersect(look.area, edge::capture(&look.pair, 0));
    let ordinary = world_read_areas(&look.pair.views, None)[0];
    let lines: Vec<_> = lines.iter().filter(|l| {
        let whole = l.boxed.corners.iter().all(|&p| edge::inside(area, p));
        if !whole {
            clipped.push(l.boxed.clone());
            if let Some(next) = (!closer(look.area, ordinary)).then(|| edge::retry_at_crop(&l.boxed, area, [0; 2], look.pair.views[0].size.map(|v| v as u32), ordinary)).flatten() {
                requests.push(CropRequest::new(&l.boxed, [0; 2], next));
            }
        }
        whole
    }).collect();
    let found: Vec<place::Found> = lines.iter().map(|l| place::measure(&look.pair, &l.boxed)).collect();
    let placed = place::place_all(&look.pair.views[0], &found);
    lines
        .into_iter()
        .zip(placed)
        .filter_map(|(l, p)| {
            if !edge::fits_right(&look.pair, &l.boxed, &p) {
                clipped.push(l.boxed.clone());
                let [w, h] = look.pair.views[1].size;
                if edge::capture(&look.pair, 1) != [0, 0, w as u32, h as u32] {
                    // The other eye can still supply more disparity evidence. Retake it whole.
                    requests.push(CropRequest::new(&l.boxed, [0; 2], area));
                }
                return None;
            }
            Some((l, p))
        })
        .collect()
}

/// How far round its line a label is reckoned to reach, of the lower of the two lines' heights (the ruler, batch 1235: at 0.35 the sure
/// title of a poster hid the row under it before that one was read; 114 lines shown against 117 and 118).
const LABEL_REACH: f32 = 0.8;

/// Whether one of `others` (bounds in the picture) is so near `row` that a label on `row` reaches it.
pub(crate) fn beside(row: [f32; 4], others: &[[f32; 4]]) -> bool {
    others.iter().any(|o| {
        let near = LABEL_REACH * (row[3] - row[1]).min(o[3] - o[1]);
        row[0] - near < o[2] && o[0] < row[2] + near && row[1] - near < o[3] && o[1] < row[3] + near
    })
}

fn sighting(look: &Look, l: &Line, p: Placed, colours: Colours) -> Sighting {
    Sighting {
        text: l.text.clone(),
        letters: l.letters(),
        confidence: l.confidence,
        ink_bounded: false, leading_room: 0.0, letter_body: None,
        clear: (look.pair.pictures[0].pixels.as_ptr() == look.pair.pictures[1].pixels.as_ptr()).then(|| clear_room(&look.pair, &l.boxed, colours, &l.text)),
        colours,
        context: context(look, &p).unwrap_or_default(),
        in_eye: geometry::apply(&geometry::inverse(&look.pair.views[0].eye), p.centre()),
        placed: p,
    }
}

/// The background and text colours of a line in the left eye: the median of a ring just outside its box, and the
/// mean of the pixels inside it furthest from that.
pub fn colours(pair: &Pair, b: &crate::ocr::TextBox) -> Colours {
    let p = pair.pictures[0];
    let from = pair.from[0];
    let at = |q: [f32; 2]| p.sample(q[0] - from[0] as f32, q[1] - from[1] as f32);
    let [tl, tr, br, bl] = b.corners;
    let lerp2 = |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    // Inside the box (padded around the letters) most pixels are the surface the text is written on: its colour is the
    // commonest there. A ring around the box was tried first and in VRChat (a station's yellow signs, 2026-11-13) it
    // caught the sign's black frame and painted the cover dark.
    let mut samples: Vec<[f32; 3]> = Vec::new();
    for j in 1..12 {
        for i in 1..48 {
            samples.push(at(lerp2(lerp2(tl, tr, i as f32 / 48.0), lerp2(bl, br, i as f32 / 48.0), j as f32 / 12.0)));
        }
    }
    let bin = |p: &[f32; 3]| ((p[0] as u32 / 24) << 16) | ((p[1] as u32 / 24) << 8) | (p[2] as u32 / 24);
    let mut counts: std::collections::HashMap<u32, (u32, [f32; 3])> = std::collections::HashMap::new();
    for p in &samples {
        let e = counts.entry(bin(p)).or_insert((0, [0.0; 3]));
        e.0 += 1;
        for k in 0..3 {
            e.1[k] += p[k];
        }
    }
    let (n, sum) = counts.values().max_by_key(|(n, _)| *n).copied().unwrap_or((1, [128.0; 3]));
    let bg = sum.map(|v| v / n as f32);
    let inside: Vec<([f32; 3], f32)> = samples.iter().map(|s| (*s, (0..3).map(|k| (s[k] - bg[k]).powi(2)).sum::<f32>())).collect();
    let mut inside = inside;
    inside.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top = &inside[..(inside.len() / 8).max(1)];
    let ink = top.iter().fold([0f32; 3], |a, (s, _)| [a[0] + s[0], a[1] + s[1], a[2] + s[2]]).map(|v| v / top.len() as f32);
    Colours { background: bg.map(|v| v.round().clamp(0.0, 255.0) as u8), text: ink.map(|v| v.round().clamp(0.0, 255.0) as u8) }
}

/// How far round a line's box the surface it is written on goes on, with nothing else written or drawn on it (a sign's frame, the wall behind it, the next line): first
/// straight above and below it, then along it and above and below all of that, in the box's heights.
pub(crate) fn clear_room(pair: &Pair, b: &crate::ocr::TextBox, colours: Colours, text: &str) -> crate::track::Clear {
    let (p, from) = (pair.pictures[0], pair.from[0]);
    let [tl, tr, br, bl] = b.corners;
    let apart = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let lerp2 = |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let (long, high) = (0.5 * (apart(tl, tr) + apart(bl, br)), 0.5 * (apart(tl, bl) + apart(tr, br)));
    if !(long > 1.0 && high > 1.0) {
        let none = Room { left: 0.0, right: 0.0, above: 0.0, below: 0.0 };
        return crate::track::Clear { near: none, wide: none, letters: [0.0; 2], others: [0.0; 2] };
    }
    let bg = colours.background.map(f32::from);
    let contrast = (0..3).map(|k| (f32::from(colours.text[k]) - bg[k]).abs()).fold(0.0, f32::max);
    // (what stands out from the surface about half as much as the letters do; its own grain does not)
    let stands_out = (0.45 * contrast).clamp(24.0, 48.0);
    // Whether the surface is seen at `along` of the box's length and `down` of its height.
    let bare = |along: f32, down: f32| {
        let q = lerp2(lerp2(tl, tr, along), lerp2(bl, br, along), down);
        let (x, y) = (q[0] - from[0] as f32, q[1] - from[1] as f32);
        x >= 0.0 && y >= 0.0 && x < p.width as f32 && y < p.height as f32 && p.sample(x, y).iter().zip(bg).all(|(v, b)| (v - b).abs() < stands_out)
    };
    // Outwards a step at a time, up to `most` heights; the letters' own edges may stand out of their box a little.
    let step = (1.0 / high).max(0.08);
    let clear = |most: f32, row: &dyn Fn(f32) -> bool| {
        let (mut at, mut far, mut began) = (0.5 * step, 0.0, false);
        while at <= most {
            if row(at) {
                (far, began) = (at, true);
            } else if began || at > OWN_EDGE {
                break;
            }
            at += step;
        }
        (far - ROOM_EDGE).max(0.0)
    };
    let across = |along: f32| (1..=12).all(|i| bare(along, i as f32 / 13.0));
    let shape = high / long;
    let sides = (crate::paint::LONGER - 1.0) * long / high;
    let (left, right) = (clear(sides, &|by| across(-by * shape)), clear(sides, &|by| across(1.0 + by * shape)));
    let beyond = |left: f32, right: f32| {
        let (from, to) = (-left * shape, 1.0 + right * shape);
        let samples = (((to - from) * long / (0.25 * high).max(2.0)) as usize).clamp(12, 200);
        let row = |down: f32| (0..=samples).all(|i| bare(from + (to - from) * i as f32 / samples as f32, down));
        Room { left, right, above: clear(ROWS_ROOM, &|by| row(-by)), below: clear(ROWS_ROOM, &|by| row(1.0 + by)) }
    };
    let even = |c: &char| matches!(*c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF66..=0xFF9F);
    let even = 2 * text.chars().filter(even).count() > text.chars().filter(|c| c.is_alphanumeric()).count();
    let (letters, others) = letters_band(&|along, down| !bare(along, down), long / high, even);
    crate::track::Clear { near: beyond(0.0, 0.0), wide: beyond(left, right), letters, others }
}

/// Where the letters of a line begin and end down its box: outwards from its fullest row up to one with next to nothing on it, and what ends on its own past that (the few
/// tall letters of a Latin line, those that hang below it, accents and dots close to it). What else there is is the next line's, in a box fatter than its letters: the second
/// pair, how much of the box that takes from its top and from its bottom (0: nothing). What goes all the way through is neither (a sign's frame). `even`: the line's letters
/// are all of one height (Japanese, Chinese, Korean), none goes on past the band.
fn letters_band(ink: &dyn Fn(f32, f32) -> bool, shape: f32, even: bool) -> ([f32; 2], [f32; 2]) {
    const ROWS: usize = 32;
    let columns = ((shape * 24.0) as usize).clamp(24, 480);
    let marks: Vec<Vec<bool>> = (0..ROWS).map(|r| (0..columns).map(|c| ink((c as f32 + 0.5) / columns as f32, (r as f32 + 0.5) / ROWS as f32)).collect()).collect();
    let rows: Vec<usize> = marks.iter().map(|r| r.iter().filter(|m| **m).count()).collect();
    let fullest = (ROWS / 4..ROWS - ROWS / 4).max_by_key(|&r| rows[r]).unwrap_or(ROWS / 2);
    let little = rows[fullest] / 8;
    let (mut first, mut last) = (fullest, fullest);
    while first > 0 && rows[first - 1] > little {
        first -= 1;
    }
    while last + 1 < ROWS && rows[last + 1] > little {
        last += 1;
    }
    // (a tall letter goes on half as far again; an accent is as high at most, and as far off)
    let tallest = (last + 1 - first).div_ceil(2);
    const ACCENT: usize = 5;
    // On one side of that band, its rows from the box's edge inwards: how many are free before the letters', and how many something else takes.
    let side = |inwards: Vec<usize>| {
        let n = inwards.len();
        // (only where there is more past its letters than a box has)
        let taken = |free: usize, theirs: usize| (free as f32 / ROWS as f32, if free * 5 > ROWS { theirs.min(free) as f32 / ROWS as f32 } else { 0.0 });
        if even {
            return taken(n, inwards.iter().rposition(|&r| rows[r] > little).map_or(0, |r| r + 1));
        }
        let (mut free, mut theirs) = (n, 0);
        let mut seen = vec![vec![false; columns]; n];
        for at in 0..n * columns {
            let (mut top, mut bottom, mut stack) = (n, 0, Vec::new());
            let mut reach = |r: usize, c: usize, stack: &mut Vec<(usize, usize)>| {
                if !seen[r][c] && marks[inwards[r]][c] {
                    seen[r][c] = true;
                    stack.push((r, c));
                }
            };
            reach(at / columns, at % columns, &mut stack);
            while let Some((r, c)) = stack.pop() {
                (top, bottom) = (top.min(r), bottom.max(r));
                for r in r.saturating_sub(1)..(r + 2).min(n) {
                    for c in c.saturating_sub(1)..(c + 2).min(columns) {
                        reach(r, c, &mut stack);
                    }
                }
            }
            let (touches, tall) = (bottom + 1 == n, bottom + 1 - top.min(bottom));
            if top > bottom {
                continue;
            }
            if top > 0 && (touches && tall <= tallest || !touches && bottom + 1 + ACCENT >= n && tall <= ACCENT) {
                free = free.min(top);
            } else if !touches {
                theirs = theirs.max(bottom + 1);
            }
        }
        taken(free, theirs)
    };
    let (above, below) = (side((0..first).collect()), side((last + 1..ROWS).rev().collect()));
    ([above.0, below.0], [above.1, below.1])
}

/// [`clear_room`]: how far a line's own letters may stand out of its box, the edge left free before what stands there, and how far above and below is looked, all in
/// the box's heights.
const OWN_EDGE: f32 = 0.2;
const ROOM_EDGE: f32 = 0.1;
const ROWS_ROOM: f32 = 2.0;

/// Grey samples of the left eye on a ring around a placed line, outside any translation drawn over it (which may be up
/// to [`crate::paint`]'s longer and taller box). `None` when part of it is outside the picture.
pub fn context(look: &Look, placed: &Placed) -> Option<Vec<f32>> {
    let pair = &look.pair;
    let masks: Vec<_> = look.shown.iter().filter_map(|s| s.outline(&pair.views[0])).collect();
    let ring = Placed { width: placed.width * 2.0 + 0.02, height: placed.height * 2.2 + 0.02, ..*placed };
    let [tl, tr, br, bl] = ring.corners();
    let mut out = Vec::with_capacity(64);
    for (a, b) in [(tl, tr), (tr, br), (br, bl), (bl, tl)] {
        for i in 0..16 {
            let q = geometry::lerp(a, b, i as f32 / 16.0);
            let px = pair.views[0].project(q)?;
            let (x, y) = (px[0] - pair.from[0][0] as f32, px[1] - pair.from[0][1] as f32);
            let p = pair.pictures[0];
            if x < 0.0 || y < 0.0 || x >= p.width as f32 || y >= p.height as f32 {
                return None;
            }
            if masks.iter().any(|m| m.contains(px)) {
                out.push(f32::NAN);
                continue;
            }
            let s = p.sample(x, y);
            out.push(0.299 * s[0] + 0.587 * s[1] + 0.114 * s[2]);
        }
    }
    Some(out)
}

/// A missed recognition on a textured row is inconclusive. Require an actually
/// empty source footprint in *both* images before counting such a check as absence.
pub(crate) fn empty_source(look: &Look, placed: &Placed, max_range: u8) -> bool {
    (0..2).all(|k| {
        let corners: Option<Vec<_>> = placed.corners().iter().map(|&p| look.pair.views[k].project(p)).collect();
        let Some(corners) = corners else { return false };
        if !corners.iter().all(|&p| edge::inside(edge::capture(&look.pair,k), p)) { return false; }
        let poly = Polygon(corners);
        if look.shown.iter().filter_map(|s| s.outline(&look.pair.views[k])).any(|cover| source::overlaps(&poly.0, &cover.0)) { return false; }
        let [x,y,z,b] = poly.bounds();
        let pic = look.pair.pictures[k];
        let [ox,oy] = look.pair.from[k];
        let (mut lo,mut hi) = ([255u8;3],[0u8;3]);
        let mut samples = 0;
        for row in y.floor() as u32..b.ceil() as u32 {
            for col in x.floor() as u32..z.ceil() as u32 {
                if !poly.contains([col as f32 + 0.5,row as f32 + 0.5]) { continue; }
                let i = (((row-oy)*pic.width + col-ox)*4) as usize;
                for c in 0..3 {
                    lo[c] = lo[c].min(pic.pixels[i+c]);
                    hi[c] = hi[c].max(pic.pixels[i+c]);
                    if hi[c] - lo[c] > max_range { return false; }
                }
                samples += 1;
            }
        }
        samples >= 8*8
    })
}

/// World-source withdrawal requires independent evidence from the source plane. An ordinary
/// masked look cannot use a texture change; only a deliberately proved clean pair can do that.
pub(crate) fn source_gone(look: &Look, track: &Track, checked: bool) -> bool {
    // Without a usable stroke reference, a low-contrast glyph could itself pass the old
    // nine-level blank test. Only a genuinely constant footprint can vote in that case.
    let flat = empty_source(look, &track.placed, if track.source_strokes.is_some() {9} else {0});
    if !flat && !checked { return false; }
    match &track.source_strokes {
        Some(reference) => reference.absent(look,&track.placed,flat),
        None => flat,
    }
}

/// Whether two context rings differ: by their mean change once the overall brightness is taken out.
pub fn context_changed(before: &[f32], now: &[f32]) -> bool {
    if before.len() != now.len() || before.is_empty() {
        return false;
    }
    let common = || before.iter().zip(now).filter(|(a,b)| a.is_finite() && b.is_finite());
    let n = common().count() as f32;
    if n == 0. { return false; }
    let shift = common().map(|(a,b)| b-a).sum::<f32>() / n;
    let diff = common().map(|(a,b)| (b-a-shift).abs()).sum::<f32>() / n;
    diff > 28.0 || shift.abs() > 60.0
}

/// What a look could tell of a followed line: open when its middle is in the part read and nothing of ours covers it,
/// covered when its own translation does (its surroundings then compared), at the edge when on screen but not read,
/// away when off the screen.
pub fn seen(look: &Look, track: &Track, clipped: &[TextBox]) -> Seen {
    let view = &look.pair.views[0];
    let Some(c) = view.project(track.placed.centre()) else { return Seen::Away };
    let a = edge::intersect(look.area, edge::capture(&look.pair, 0));
    let whole = edge::whole_source(&track.placed, &look.pair.views, [a, edge::capture(&look.pair, 1)]);
    if !whole || !clipped.is_empty() {
        let partial = if track.settled() { Seen::Masked } else { Seen::Edge };
        let corners = track.placed.corners().map(|p| view.project(p));
        if let [Some(tl), Some(tr), Some(br), Some(bl)] = corners {
            let bounds = Polygon(vec![tl, tr, br, bl]).bounds();
            let overlaps = |r: [f32; 4]| bounds[0] < r[2] && r[0] < bounds[2] && bounds[1] < r[3] && r[1] < bounds[3];
            if !overlaps([0.0, 0.0, view.size[0], view.size[1]]) { return Seen::Away; }
            if !overlaps([a[0] as f32, a[1] as f32, (a[0] + a[2]) as f32, (a[1] + a[3]) as f32]) {
                // In the periphery, outside the capture. A source crossing the picture edge
                // is still partly visible even when the captured middle contains none of it.
                let full_eye = [0, 0, view.size[0] as u32, view.size[1] as u32];
                return if [tl, tr, br, bl].iter().all(|&p| edge::inside(full_eye, p)) { Seen::Edge } else { partial };
            }
            if clipped.iter().any(|b| overlaps(b.bounds())) { return partial; }
        }
        if !whole { return partial; }
    }
    // Too small for this look to find: that it did not says nothing. (A settled line under its label is told by its surroundings.)
    if let (true, false, Some([_, high])) = (track.world_source, track.settled(), projected_size(track.placed.corners(), view)) {
        let smaller = |part: [u32; 4]| part[2].max(part[3]) as f32 / 960.0;
        let close = look.zoom.is_some_and(|z| edge::inside(z, c));
        if !close && high / crate::runs::RUN_HEIGHT < FINDABLE_PX * smaller(a) { return Seen::Edge; }
    }
    for s in look.shown {
        if let Some(outline) = s.outline(view) {
            if outline.contains(c) {
                return if s.track == Some(track.id) {
                    if track.returned && track.inconclusive_opening.is_none() {
                        return Seen::Masked;
                    }
                    let changed = context(look, &track.placed).is_some_and(|now| context_changed(&track.context, &now));
                    Seen::Covered { changed }
                } else {
                    // Under another translation: on screen, nothing to tell.
                    Seen::Edge
                };
            }
        }
    }
    Seen::Open
}

/// A point in front of an eye, for the tests and the stand-in eyes.
pub fn ahead(view: &EyeView, px: [f32; 2], distance: f32) -> V3 {
    let (o, d) = view.ray(px);
    add(o, scale(d, distance))
}

/// A picture as the pipeline reads it.
pub fn rgba(width: u32, height: u32, pixels: &[u8]) -> Rgba<'_> {
    Rgba { width, height, pixels }
}

/// Coarse strided luma grid (`24 x 18`) of the left-eye read region, masking out any cell that falls
/// under one of our own overlays (`hidden`). Costs ~3 us to compute and lets the reading loop skip
/// full PaddleOCR (~80-250 ms) when the head is still and the scene pixels have not changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneFingerprint {
    luma: [u8; Self::CELLS],
    valid: [u8; Self::CELLS],
}

impl SceneFingerprint {
    const COLS: usize = 24;
    const ROWS: usize = 18;
    const CELLS: usize = Self::COLS * Self::ROWS;

    /// Computes a fingerprint of `area` (whole-eye pixels) inside `left` (whose corner is `from`),
    /// skipping any cell whose centre falls inside an overlay polygon of `hidden` (local pixels).
    pub fn compute(left: Rgba, from: [u32; 2], area: [u32; 4], hidden: &[Polygon]) -> Option<Self> {
        let captured = [from[0], from[1], left.width, left.height];
        let [ix, iy, iw, ih] = edge::intersect(area, captured);
        if iw < 4 || ih < 4 || left.width < 2 || left.height < 2 {
            return None;
        }
        let lx = ix - from[0];
        let ly = iy - from[1];
        let bounds: Vec<[f32; 4]> = hidden.iter().map(Polygon::bounds).filter(|b| b.iter().all(|v| v.is_finite())).collect();
        let mut luma = [0u8; Self::CELLS];
        let mut valid = [0u8; Self::CELLS];
        let mut valid_count = 0usize;
        let stride = left.width as usize * 4;
        for r in 0..Self::ROWS {
            let y = (ly + (r as u32 * ih + ih / (2 * Self::ROWS as u32)) / Self::ROWS as u32).min(left.height - 2);
            let yf = y as f32;
            for c in 0..Self::COLS {
                let x = (lx + (c as u32 * iw + iw / (2 * Self::COLS as u32)) / Self::COLS as u32).min(left.width - 2);
                let xf = x as f32;
                let idx = r * Self::COLS + c;
                if bounds.iter().any(|b| xf >= b[0] && xf <= b[2] && yf >= b[1] && yf <= b[3]) {
                    continue;
                }
                // 2x2 average reduces single-pixel AA/temporal shimmer while preserving new-text contrast.
                let mut acc = 0u32;
                for dy in 0..2 {
                    let row = (y as usize + dy) * stride;
                    for dx in 0..2 {
                        let o = row + (x as usize + dx) * 4;
                        let r_v = left.pixels[o] as u32;
                        let g_v = left.pixels[o + 1] as u32;
                        let b_v = left.pixels[o + 2] as u32;
                        acc += (r_v * 77 + g_v * 150 + b_v * 29) >> 8;
                    }
                }
                luma[idx] = (acc >> 2) as u8;
                valid[idx] = 1;
                valid_count += 1;
            }
        }
        (valid_count >= Self::CELLS / 4).then_some(Self { luma, valid })
    }

    /// True when the scene outside our own overlays is visually unchanged from `other`: low mean
    /// luma drift and no localized high-contrast cell change (such as a new subtitle or sign line).
    pub fn similar(&self, other: &Self) -> bool {
        let mut compared = 0usize;
        let mut sum = 0u32;
        let mut max_d = 0u8;
        for i in 0..Self::CELLS {
            if self.valid[i] == 1 && other.valid[i] == 1 {
                let d = self.luma[i].abs_diff(other.luma[i]);
                sum += d as u32;
                if d > max_d {
                    max_d = d;
                }
                compared += 1;
            }
        }
        compared >= Self::CELLS / 4 && (sum as f32 / compared as f32) <= 2.0 && max_d <= 12
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The few tall letters of a Latin line, and those that hang below it, are its own: nothing of it is left uncovered (the stand-in's German sign showed the tops of its
    /// "D", "B", "h" and "l" over "The bar is closed today.").
    #[test]
    fn a_label_reaches_the_row_below_and_not_the_next_sign() {
        let title = [100.0, 100.0, 400.0, 150.0];
        assert!(beside(title, &[[120.0, 180.0, 380.0, 220.0]]), "the row below, 30 px away");
        assert!(!beside(title, &[[120.0, 260.0, 380.0, 300.0]]), "a line further down");
        assert!(!beside(title, &[[500.0, 100.0, 700.0, 150.0]]), "another sign on its right");
    }

    #[test]
    fn tall_letters_are_a_lines_own() {
        for text in ["Die Bar ist heute geschlossen", "toucher aux tableaux", "enqête près ajouré", "出口は左側です", "ありがとうございます"] {
            let picture = crate::picture::draw_text(900, 200, [40, 40, 45], &[crate::picture::Text { text: text.into(), at: [60.0, 70.0], size: 40.0, colour: [230, 230, 230] }]);
            let lit = |x: usize, y: usize| picture.rgba[(y * 900 + x) * 4] > 120;
            let rows: Vec<usize> = (0..200).filter(|&y| (0..900).any(|x| lit(x, y))).collect();
            let columns: Vec<usize> = (0..900).filter(|&x| (0..200).any(|y| lit(x, y))).collect();
            let (top, bottom, left, right) = (rows[0] as f32, rows[rows.len() - 1] as f32 + 1.0, columns[0] as f32, columns[columns.len() - 1] as f32 + 1.0);
            let margin = 0.25 * (bottom - top);
            let boxed = TextBox { corners: [[left, top - margin], [right, top - margin], [right, bottom + margin], [left, bottom + margin]], score: 0.9, vertical: false };
            let shot = Rgba { width: 900, height: 200, pixels: &picture.rgba };
            let v = crate::view_track::Lens::new([900, 200], 60.0).view(crate::view_track::Pose::default());
            let clear = clear_room(&Pair { pictures: [shot, shot], from: [[0, 0]; 2], views: [v, v] }, &boxed, Colours { background: [40, 40, 45], text: [230; 3] }, text);
            assert!(clear.letters.iter().all(|l| (0.1..0.167 + 0.06).contains(l)) && clear.others == [0.0; 2], "{text}: {:?} {:?}", clear.letters, clear.others);
        }
    }

    /// A sign's frame, the next line and a picture beside end a line's room; the surface's own grain does not. Seen level and slanted.
    #[test]
    fn a_lines_room_ends_where_its_sign_does() {
        let colours = Colours { background: [30, 40, 60], text: [240, 240, 230] };
        let (w, h) = (800u32, 400u32);
        for slant in [0.0f32, 0.3] {
            // A board from 100 to 700 and 60 to 340 in a purple frame, a line of 40 high from 300 to 460, another under it.
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let (u, v) = (x as f32, y as f32 - slant * (x as f32 - 400.0));
                    let on = |l: f32, r: f32, t: f32, b: f32| u >= l && u < r && v >= t && v < b;
                    let grain = ((x * 7 + y * 13) % 17) as u8;
                    let c = if on(300.0, 460.0, 160.0, 200.0) || on(300.0, 640.0, 230.0, 270.0) { if (x / 5) % 2 == 0 { [240, 240, 230] } else { [30, 40, 60] } }
                        else if on(100.0, 700.0, 60.0, 340.0) { [30 + grain, 40 + grain, 60] }
                        else if on(94.0, 706.0, 54.0, 346.0) { [150, 30, 240] } else { [30, 40, 60] };
                    let i = ((y * w + x) * 4) as usize;
                    pixels[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
            let picture = Rgba { width: w, height: h, pixels: &pixels };
            let v = crate::view_track::Lens::new([w, h], 60.0).view(crate::view_track::Pose::default());
            let pair = Pair { pictures: [picture, picture], from: [[0, 0]; 2], views: [v, v] };
            let at = |x: f32, y: f32| [x, y + slant * (x - 400.0)];
            let boxed = TextBox { corners: [at(300.0, 160.0), at(460.0, 160.0), at(460.0, 200.0), at(300.0, 200.0)], score: 0.9, vertical: false };
            let crate::track::Clear { near, wide, letters, .. } = clear_room(&pair, &boxed, colours, "出口");
            assert!(letters.iter().all(|l| *l < 0.08), "{slant}: its letters fill it: {letters:?}");
            // A box fatter than its letters, into the line below.
            let fat = TextBox { corners: [at(300.0, 130.0), at(460.0, 130.0), at(460.0, 240.0), at(300.0, 240.0)], score: 0.9, vertical: false };
            let crate::track::Clear { others, letters: of, .. } = clear_room(&pair, &fat, colours, "出口");
            assert!((others[1] - 10.0 / 110.0).abs() < 0.05 && others[0] == 0.0, "{slant}: the line below: {others:?}");
            assert!((of[0] - 30.0 / 110.0).abs() < 0.05 && (of[1] - 40.0 / 110.0).abs() < 0.05, "{slant}: {of:?}");
            let about = |a: f32, b: f32| (a - b).abs() < 0.25;
            assert!(near.left == 0.0 && near.right == 0.0 && about(near.above, 1.9) && about(near.below, 0.65), "{slant}: {near:?}");
            // (at most as long as a translation may become)
            assert!(about(wide.left, 4.7) && about(wide.right, 4.7) && about(wide.below, 0.65), "{slant}: {wide:?}");
        }
    }

    /// Batch 1209, Enzo's board at an angle: "ワールド設計・制作進行" read from its box (76 x 14, 96 %) and again from a band of a box
    /// over it and the lines below ("ワールド設计·制作進行", 76 x 11, 85 %) is one line, the surer read; the line under it, and a
    /// line that reads otherwise in the same place, stay.
    #[test]
    fn a_line_read_twice_in_a_look_is_one_line() {
        let line = |text: &str, confidence: f32, y: f32, h: f32| Line {
            boxed: TextBox { corners: [[1117.0, y], [1193.0, y], [1193.0, y + h], [1117.0, y + h]], score: 0.8, vertical: false },
            text: text.into(),
            confidence,
            reader: Reader::Main,
            glyphs: Vec::new(),
        };
        let mut lines = vec![line("ワールド設计·制作進行", 0.85, 655.0, 11.0), line("ワールド設計・制作進行", 0.96, 652.0, 14.0), line("エンジン・カズミ", 1.0, 670.0, 17.0), line("X @wallL3D", 0.9, 653.0, 12.0)];
        one_read_a_line(&mut lines);
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), vec!["ワールド設計・制作進行", "エンジン・カズミ", "X @wallL3D"]);
    }

    #[test]
    fn neighbouring_paint_cannot_reset_an_unchanged_sources_check_interval() {
        let hidden = f32::NAN;
        assert!(!context_changed(&[12.,hidden,230.,14.], &[13.,240.,hidden,14.]));
        assert!(context_changed(&[12.,hidden,230.,14.], &[91.,240.,hidden,95.]));
        assert!(!context_changed(&[12.,hidden], &[hidden,240.]));
    }

    /// N4N-14: the other readers read only what they may replace.
    #[test]
    fn only_lines_the_other_readers_may_replace_are_read_again() {
        let line = |text: &str, confidence| Line { boxed: crate::ocr::TextBox { corners: [[0.0; 2]; 4], score: 1.0, vertical: false }, text: text.into(), confidence, reader: Reader::Main, glyphs: Vec::new() };
        for (text, confidence, asks) in [
            ("o6po noxanoBaTb", 0.7, true),
            ("Exit", 0.9, false),
            ("西", 0.49, true),
            ("西", 0.5, false),
            ("出口", 0.84, false),
            ("ひらがな", 0.7, false),
            ("ひらがな", 0.95, false),
            ("뼈", 0.7, true),
        ] {
            assert_eq!(asks_others(&line(text, confidence)), asks, "{text} {confidence}");
        }
    }

    #[test]
    fn scene_fingerprint_skips_unchanged_frames_and_catches_new_text() {
        let (w, h) = (480u32, 360u32);
        let mut img_a = vec![60u8; (w * h * 4) as usize];
        // Slight +/-1 temporal jitter still counts as unchanged.
        let mut img_b = img_a.clone();
        for (i, px) in img_b.chunks_exact_mut(4).enumerate() {
            let v = if i % 2 == 0 { 61 } else { 59 };
            px[0] = v;
            px[1] = v;
            px[2] = v;
        }
        let area = [0, 0, w, h];
        let fp_a = SceneFingerprint::compute(rgba(w, h, &img_a), [0, 0], area, &[]).unwrap();
        let fp_b = SceneFingerprint::compute(rgba(w, h, &img_b), [0, 0], area, &[]).unwrap();
        assert!(fp_a.similar(&fp_b), "tiny jitter should stay similar and skip OCR");

        // A change strictly inside a masked overlay polygon is ignored.
        let overlay = Polygon(vec![[100.0, 100.0], [220.0, 100.0], [220.0, 150.0], [100.0, 150.0]]);
        let mut img_overlay = img_a.clone();
        for y in 105..145 {
            for x in 105..215 {
                let o = ((y * w + x) * 4) as usize;
                img_overlay[o..o + 4].copy_from_slice(&[240, 240, 240, 255]);
            }
        }
        let fp_masked_a = SceneFingerprint::compute(rgba(w, h, &img_a), [0, 0], area, std::slice::from_ref(&overlay)).unwrap();
        let fp_masked_b = SceneFingerprint::compute(rgba(w, h, &img_overlay), [0, 0], area, std::slice::from_ref(&overlay)).unwrap();
        assert!(fp_masked_a.similar(&fp_masked_b), "changes inside our own overlay must not trigger OCR");

        // A small new bright text strip outside masks breaks similarity immediately.
        for y in 200..220 {
            for x in 160..320 {
                let o = ((y * w + x) * 4) as usize;
                img_a[o..o + 4].copy_from_slice(&[230, 230, 230, 255]);
            }
        }
        let fp_new_text = SceneFingerprint::compute(rgba(w, h, &img_a), [0, 0], area, &[]).unwrap();
        assert!(!fp_b.similar(&fp_new_text), "new text band must break similarity and run OCR");
    }
}
