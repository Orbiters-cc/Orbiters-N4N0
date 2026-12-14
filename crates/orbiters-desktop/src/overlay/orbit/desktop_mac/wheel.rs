//! VRChat's wheel on a Mac's picture of the game, where it is not to the pixel where [`zones::wheel`] has it, and the numbers of a look that found nothing.
//!
//! [`detect::wheel_seen`] holds only within about 3% of the radius: with the wheel 5% smaller, 0% of its ring is "of one colour" (the hub's side of the rim is the world), and
//! with it 5% larger its rim's line is 4% of what it was (measured on the real frames, 2026-11-25). Whatever moves VRChat's wheel that little (its view's point, an avatar's
//! height) hid the ring for good, and the owner's first real session on a Mac had every R looked at for its whole 1.5 s and none found. So after R it is also looked for
//! **around** its place, on the same three measures held to more than in place ([`FIT`]).
//!
//! **Its size is not always Windows' own.** In a real session on this Mac (2026-11-30: 2940 x 1912 full screen, the game drawn at 45 %) VRChat's wheel was **1.25 times** the
//! radius [`zones::wheel`] gives (measured on Windows at ten window sizes, every one of them 0.139 of the height) and its centre 0.030 of the height further right and down:
//! there it has 1.00 of its edge, 0.96 of one colour and 0.96 of its line, the soft upscaled picture notwithstanding, and in its Windows place 0.86, 0.64 and 0.23. Grown, it
//! also moves out from the picture's middle, as something VRChat draws in front of its camera does (0.77 of that move at 1.25). So it is looked for between [`SIZES`], round
//! where that move puts it ([`expected`]), within [`NEAR`] radii and a share of that move again ([`DOUBT`]), and the ring is laid round it at that size. On that session's eight
//! frames without the wheel no place of that search passes the rim's first look ([`rim`]), and the best of every place within 0.08 of the height and size from 0.8 to 1.45
//! came to 0.68 of [`FIT`]; the wheel to 1.11, also drawn again at 35 % (`tests::real_pictures_in_a_folder`, with the pictures, which stay out of the repository).

use super::super::detect::{self, Part};
use super::super::zones;
use egui::{pos2, vec2, Pos2, Vec2};

/// The share of the rim that stands out, of one colour inside it, and of the rim's line ([`detect::wheel_scores`]), that a wheel found beside its place must have.
pub const FIT: Scores = Scores { edge: 0.9, uniform: 0.6, line: 0.6 };
/// What one in place must have: [`detect`]'s own.
pub const IN_PLACE: Scores = Scores { edge: detect::WHEEL_EDGE, uniform: detect::WHEEL_UNIFORM, line: detect::WHEEL_LINE };
/// Between what sizes of its place's it is looked for; how far from where that size puts it ([`expected`]), in its radii, and how much of the way there it may still be
/// off besides; the steps of the search, in its radii.
const SIZES: std::ops::RangeInclusive<f32> = 0.8..=1.45;
const NEAR: f32 = 0.1;
const DOUBT: f32 = 0.35;
const STEP: f32 = 0.02;
/// How far out from the picture's middle the wheel moves as it grows, against how much it grows (from the one real wheel of another size: 1.25 times, 0.030 of the height away).
const OUTWARD: f32 = 0.77;
/// The wide search's: coarse places first, the best of them looked at closely.
const WIDE_SIZES: [f32; 10] = [0.45, 0.6, 0.75, 0.88, 1.0, 1.12, 1.25, 1.45, 1.7, 2.0];

/// How a wheel's place looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scores {
    pub edge: f32,
    pub uniform: f32,
    pub line: f32,
}

impl Scores {
    fn at(part: &Part, center: Pos2, radius: f32) -> Self {
        let (edge, uniform, line) = detect::wheel_scores_at(part, center, radius);
        Self { edge, uniform, line }
    }

    /// How far it is from what is asked: 1 and over, it has all of it.
    pub fn of(&self, asked: &Scores) -> f32 {
        (self.edge / asked.edge).min(self.uniform / asked.uniform).min(self.line / asked.line)
    }

    pub fn has(&self, asked: &Scores) -> bool {
        self.of(asked) >= 1.0
    }

    fn sum(&self) -> f32 {
        self.edge + self.uniform + self.line
    }
}

/// Where a wheel is, against its place ([`zones::wheel`]): off it, in the window's heights, and how large against its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub off: Vec2,
    pub size: f32,
    pub scores: Scores,
}

impl Fit {
    /// Centre and radius in a window of `client`.
    pub fn circle(&self, client: Vec2) -> (Pos2, f32) {
        let (center, radius) = zones::wheel(client);
        (center + self.off * client.y, radius * self.size)
    }

    /// The same wheel, within what one look and the next differ by.
    pub fn same(&self, other: &Fit) -> bool {
        (self.off - other.off).length() <= 0.139 * 0.045 && (self.size - other.size).abs() <= 0.045
    }
}

impl std::fmt::Display for Fit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Scores { edge, uniform, line } = self.scores;
        write!(f, "{:+.4} {:+.4} of the height off its place, {:.3} of its size: edge {edge:.2}, one colour {uniform:.2}, line {line:.2}", self.off.x, self.off.y, self.size) // i18n: not shown (a log's line)
    }
}

/// The wheel's scores in its place.
pub fn in_place(part: &Part, client: Vec2) -> Scores {
    let (center, radius) = zones::wheel(client);
    Scores::at(part, center, radius)
}

/// A wheel known to be at `fit`: still there?
pub fn still(part: &Part, client: Vec2, fit: &Fit) -> bool {
    let (center, radius) = fit.circle(client);
    // (as steps of the search are, it may be one off: the hand of a highlighted slice takes its share, as in place)
    [0.0, -0.01, 0.01].iter().any(|d| Scores::at(part, center, radius * (1.0 + d)).has(&IN_PLACE))
}

/// The rim at a few angles: what a place that can be a wheel's has nearly all of. Cheap: most places end here.
fn rim(part: &Part, center: Pos2, radius: f32, angles: usize) -> f32 {
    let stands = |i: usize| {
        let (s, c) = (i as f32 / angles as f32 * std::f32::consts::TAU).sin_cos();
        let at = |r: f32| part.nearest(center.x + radius * r * c, center.y + radius * r * s);
        let (a, b) = (at(0.955), at(1.07));
        (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 15.0
    };
    (0..angles).filter(|i| stands(*i)).count() as f32 / angles as f32
}

/// Where a wheel `size` times its place's lies: further out from the picture's middle as it grows, and nearer as it shrinks.
pub fn expected(client: Vec2, size: f32) -> Pos2 {
    let (center, _) = zones::wheel(client);
    center + (center - pos2(client.x / 2.0, client.y / 2.0)) * (size - 1.0) * OUTWARD
}

/// The best wheel around its place, whatever its scores are: of every size in [`SIZES`], round where that size puts it. Every other step first, then every step round the best.
pub fn near(part: &Part, client: Vec2) -> Option<Fit> {
    let (center, radius) = zones::wheel(client);
    let mut best: Option<Fit> = None;
    let consider = |best: &mut Option<Fit>, size: f32, at: Pos2| {
        let r = radius * size;
        if rim(part, at, r, 24) < 0.85 {
            return;
        }
        let scores = Scores::at(part, at, r);
        if best.is_none_or(|b| (scores.of(&FIT).min(1.0), scores.sum()) > (b.scores.of(&FIT).min(1.0), b.scores.sum())) {
            *best = Some(Fit { off: (at - center) / client.y, size, scores });
        }
    };
    let coarse = 2.0 * STEP;
    let sizes = ((SIZES.end() - SIZES.start()) / coarse).round() as i32;
    for k in 0..=sizes {
        let size = SIZES.start() + k as f32 * coarse;
        let (there, r) = (expected(client, size), radius * size);
        let reach = NEAR + DOUBT * (there - center).length() / r;
        let n = (reach / coarse).ceil() as i32;
        for (dx, dy) in (-n..=n).flat_map(|y| (-n..=n).map(move |x| (x, y))) {
            let off = vec2(dx as f32, dy as f32) * coarse;
            if off.length() <= reach {
                consider(&mut best, size, there + off * r);
            }
        }
    }
    let rough = best?;
    let (at, size) = (center + rough.off * client.y, rough.size);
    for (dx, dy, k) in (-2..=2).flat_map(|x| (-2..=2).flat_map(move |y| (-1..=1).map(move |k| (x, y, k)))) {
        let size = (size + k as f32 * STEP).clamp(*SIZES.start(), *SIZES.end());
        consider(&mut best, size, at + vec2(dx as f32, dy as f32) * STEP * radius * size);
    }
    best
}

/// The disc that looks most like a wheel anywhere in the picture, of any size it may be: for the log alone, nothing is opened on it.
pub fn anywhere(part: &Part, client: Vec2) -> Option<Fit> {
    let (center, radius) = zones::wheel(client);
    let mut found: Vec<(f32, Pos2, f32)> = Vec::new();
    for size in WIDE_SIZES {
        let r = radius * size;
        let step = (r * 0.09).max(4.0);
        let mut y = r * 0.8;
        while y < client.y - r * 0.8 {
            let mut x = r * 0.8;
            while x < client.x - r * 0.8 {
                if rim(part, pos2(x, y), r, 12) >= 0.8 {
                    let scores = Scores::at(part, pos2(x, y), r);
                    found.push((scores.sum(), pos2(x, y), r));
                }
                x += step;
            }
            y += step;
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.truncate(12);
    let mut best: Option<Fit> = None;
    for (_, at, r) in found {
        for (dx, dy, k) in (-3..=3).flat_map(|x| (-3..=3).flat_map(move |y| (-4..=4).map(move |k| (x, y, k)))) {
            let (c, r) = (at + vec2(dx as f32, dy as f32) * r * 0.03, r * (1.0 + k as f32 * 0.03));
            let scores = Scores::at(part, c, r);
            if best.is_none_or(|b| scores.sum() > b.scores.sum()) {
                best = Some(Fit { off: (c - center) / client.y, size: r / radius, scores });
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::super::capture::{measure, Measured, Search};
    use super::super::game::Shot;
    use super::super::lab::{self, Picture, Shows, LARGER};
    use super::*;
    use std::path::{Path, PathBuf};

    fn testdata() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata")
    }

    /// The picture a look reads of a full-screen window of `points` at `scale` pixels a point: at most 1080 rows, as [`Shot::of`] asks.
    fn shot_of(points: Vec2, scale: f32) -> Shot {
        let k = scale.min(1080.0 / points.y);
        Shot { width: (points.x * k).round() as u32, height: (points.y * k).round() as u32, title: 0 }
    }

    /// What the game draws at `render` of the window's pixels, stretched by the engine over the window, then to the look's size: as soft as the real picture is.
    fn rendered(picture: impl Fn(Vec2) -> Picture, window: Vec2, render: f32, shot: &Shot) -> Picture {
        let drawn = (window * render).round();
        picture(drawn).stretched(window.x as usize, window.y as usize).stretched(shot.width as usize, shot.height as usize)
    }

    fn look(picture: &Picture, shot: &Shot, search: &Search) -> Measured {
        measure(&picture.bgra, picture.width, picture.height, picture.width * 4, shot, search).expect("a frame of its size")
    }

    /// The window sizes of the owner's sessions on a Mac (`vr-test.log`), in points, and their pixels a point.
    const WINDOWS: [(f32, f32, f32); 3] = [(1470.0, 956.0, 2.0), (1442.0, 876.0, 2.0), (1442.0, 876.0, 1.0)];
    const RENDERS: [f32; 4] = [0.35, 0.45, 0.6, 1.0];

    #[test]
    fn a_wheel_as_large_as_the_owner_s_is_found_where_it_is_and_the_ring_lies_round_it() {
        let data = testdata();
        for (w, h, scale) in WINDOWS {
            let (points, shot) = (vec2(w, h), shot_of(vec2(w, h), scale));
            let window = points * scale;
            for render in RENDERS {
                let picture = rendered(|c| lab::frame(&data, Shows::Larger, c).unwrap(), window, render, &shot);
                let saw = look(&picture, &shot, &Search::Around);
                let fit = saw.fit.expect("found around its place");
                let what = format!("{w}x{h}@{scale} at {render}: in place {:?}, {fit}", saw.wheel);
                // Where the shipped look missed it: in its place it has not what is asked there.
                assert!(!saw.wheel.has(&IN_PLACE), "{what}");
                assert_eq!(saw.menu, Some(zones::Around::Wheel), "{what}");
                assert!(fit.scores.has(&FIT), "{what}");
                assert!((fit.size - LARGER.1).abs() <= 0.025, "{what}");
                let r = 0.139 * LARGER.1;
                assert!((fit.off - LARGER.0).length() <= 0.04 * r, "{what}");
                // The ring is laid round that circle, as large: its first cell's middle 1.4 of its radii over its centre.
                let client = shot.client();
                let (center, radius) = fit.circle(client);
                let (want_center, want_radius) = (zones::wheel(client).0 + LARGER.0 * client.y, zones::wheel(client).1 * LARGER.1);
                assert!((center - want_center).length() <= 0.04 * want_radius && (radius / want_radius - 1.0).abs() <= 0.025, "{what}");
                let cells = zones::layout_wheel_at(client, center, radius);
                let worlds = cells.iter().find(|p| p.zone == zones::Zone::WheelWorlds).expect("its first cell fits");
                assert!((worlds.unit - radius / 100.0).abs() < 1e-3 && worlds.center == center, "{what}");
                // Once found, the next frames are looked at there and keep it.
                let still = look(&picture, &shot, &Search::At(fit));
                assert_eq!(still.menu, Some(zones::Around::Wheel), "{what}: not kept");
            }
        }
    }

    #[test]
    fn nothing_is_taken_for_a_wheel_where_there_is_none() {
        let data = testdata();
        for (w, h, scale) in WINDOWS {
            let (points, shot) = (vec2(w, h), shot_of(vec2(w, h), scale));
            for render in RENDERS {
                for shows in [Shows::Nothing, Shows::QuickMenu] {
                    let picture = rendered(|c| lab::frame(&data, shows, c).unwrap(), points * scale, render, &shot);
                    let saw = look(&picture, &shot, &Search::Around);
                    let what = format!("{shows:?} {w}x{h}@{scale} at {render}: {:?} {:?}", saw.wheel, saw.fit);
                    assert_ne!(saw.menu, Some(zones::Around::Wheel), "{what}");
                    assert!(saw.fit.is_none_or(|f| f.scores.of(&FIT) < 0.85), "{what}");
                }
            }
        }
    }

    /// VRChat's wheel stays up while one goes through its pages (Expressions and the like): its pages, real frames of them, as large as the owner's.
    #[test]
    fn the_larger_wheel_s_ring_stays_through_its_pages_and_goes_with_it() {
        let data = testdata();
        let (points, scale) = (vec2(1470.0, 956.0), 2.0);
        let shot = shot_of(points, scale);
        let first = rendered(|c| lab::frame(&data, Shows::Larger, c).unwrap(), points * scale, 0.45, &shot);
        let fit = look(&first, &shot, &Search::Around).fit.expect("found");
        for page in ["wheel-sub", "wheel-sub2", "wheel-tab", "wheel-hover", "wheel-forest-page3a-1280x720", "wheel-forest-page3b-1280x720"] {
            let picture = rendered(|c| lab::frame_of(&data, [page, "none-forest-1280x720-row"], Some(LARGER), c).unwrap(), points * scale, 0.45, &shot);
            let saw = look(&picture, &shot, &Search::At(fit));
            let part = Part { x0: 0, y0: 0, width: shot.width, height: shot.height, stride: shot.width * 4, bgra: &picture.bgra };
            let (center, radius) = fit.circle(shot.client());
            assert_eq!(saw.menu, Some(zones::Around::Wheel), "{page}: {:?}", Scores::at(&part, center, radius));
        }
        let gone = rendered(|c| lab::frame(&data, Shows::Nothing, c).unwrap(), points * scale, 0.45, &shot);
        assert_ne!(look(&gone, &shot, &Search::At(fit)).menu, Some(zones::Around::Wheel), "it goes with the wheel");
    }

    #[test]
    fn the_ring_follows_the_wheel_as_it_finishes_opening() {
        let data = testdata();
        let shot = Shot { width: 1661, height: 1080, title: 0 };
        let frame = |shows| rendered(|client| lab::frame(&data, shows, client).unwrap(), vec2(2940.0, 1912.0), 0.45, &shot);
        let settled = frame(Shows::Larger);
        let closed = frame(Shows::Nothing);
        for (off, size) in [(vec2(0.0276, 0.0278), 1.080), (vec2(0.0268, 0.0272), 1.100)] {
            let opening = Fit { off, size, scores: FIT };
            let saw = look(&settled, &shot, &Search::At(opening));
            assert_eq!(saw.menu, Some(zones::Around::Wheel));
            let fit = saw.fit.unwrap();
            assert!((fit.size - LARGER.1).abs() <= 0.025, "{fit}");
            assert_eq!(look(&settled, &shot, &Search::At(fit)).fit, Some(fit));
            assert_eq!(look(&closed, &shot, &Search::At(fit)).fit, None);
        }
    }

    /// The beside wheel of before (a little off its place and smaller) is still found there.
    #[test]
    fn a_wheel_a_little_off_its_place_is_still_found() {
        let data = testdata();
        let shot = Shot { width: 1280, height: 720, title: 0 };
        let picture = lab::frame(&data, Shows::Beside, shot.client()).unwrap();
        let fit = look(&picture, &shot, &Search::Around).fit.expect("found");
        assert!((fit.size - lab::BESIDE.1).abs() <= 0.025, "{fit}");
        assert!((fit.off * 720.0 / zones::wheel(shot.client()).1 - lab::BESIDE.0).length() <= 0.04, "{fit}");
    }

    /// Real pictures of the game's window, which never go in the repository (they show the person's world and avatar): `ORBIT_WHEEL_REAL=<folder>` of PNGs of the whole
    /// window, and `ORBIT_WHEEL_REAL_OPEN=<names>` those of them, by their names without `.png`, that show VRChat's wheel. Read as a look reads them, at the look's size
    /// (1080 rows, and 956 as on a screen of one pixel a point), and drawn again at 35 % of the window for a softer picture still.
    #[test]
    fn real_pictures_in_a_folder() {
        let Ok(folder) = std::env::var("ORBIT_WHEEL_REAL") else { return };
        let open: Vec<String> = std::env::var("ORBIT_WHEEL_REAL_OPEN").unwrap_or_default().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
        paths.sort();
        let (mut worst_open, mut best_none) = (f32::MAX, 0.0f32);
        for path in paths {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let real = image::open(&path).unwrap().to_rgba8();
            let shows = open.contains(&name);
            for (rows, soft) in [(1080, None), (956, None), (1080, Some(0.35))] {
                let mut source = real.clone();
                if let Some(render) = soft {
                    let (w, h) = ((real.width() as f32 * render) as u32, (real.height() as f32 * render) as u32);
                    let small = image::imageops::resize(&real, w, h, image::imageops::FilterType::Triangle);
                    source = image::imageops::resize(&small, real.width(), real.height(), image::imageops::FilterType::Triangle);
                }
                let width = (real.width() as f32 * rows as f32 / real.height() as f32).round() as u32;
                let small = image::imageops::resize(&source, width, rows, image::imageops::FilterType::Triangle);
                let picture = Picture { width: width as usize, height: rows as usize, bgra: small.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect() };
                let shot = Shot { width, height: rows, title: 0 };
                let started = std::time::Instant::now();
                let saw = look(&picture, &shot, &Search::Around);
                let took = started.elapsed();
                let of = saw.fit.map_or(0.0, |f| f.scores.of(&FIT));
                println!("{name} ({width}x{rows}{}): wheel {shows}, found {:?}; in place {:?}; around: {} (of what is asked {of:.2}); {took:?}", soft.map_or(String::new(), |r| format!(", drawn again at {r}")), saw.menu, saw.wheel, saw.fit.map_or("none".into(), |f| f.to_string()));
                if shows {
                    worst_open = worst_open.min(of);
                    assert_eq!(saw.menu, Some(zones::Around::Wheel), "{name}: not found");
                    if let Some(fit) = saw.fit.filter(|fit| fit.scores.has(&FIT)) {
                        let opening = Fit { size: fit.size - 0.16, ..fit };
                        assert_eq!(look(&picture, &shot, &Search::At(opening)).menu, saw.menu, "{name}: lost as it opened");
                    }
                } else {
                    best_none = best_none.max(of);
                    assert_ne!(saw.menu, Some(zones::Around::Wheel), "{name}: found where there is none");
                }
            }
        }
        println!("of what is asked around its place: the wheel at worst {worst_open:.2}, without it at best {best_none:.2}");
    }
}
