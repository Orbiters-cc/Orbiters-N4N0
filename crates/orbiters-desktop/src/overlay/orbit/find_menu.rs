//! Finding VRChat's wheel and Quick Menu in its window when they are not where [`zones`] has them.
//!
//! **They are not in one place for everybody** (production, 2026-12-29: one person's Quick Menu flashed ours and their wheel never had them). VRChat's menus stand in the
//! world before its camera, so the camera's field of view moves them towards the window's middle or away from it. Measured on that person's picture, in a 1280 x 720
//! window: the Quick Menu's row of icons 11 units higher than on every fixture, its size unchanged, and the wheel's centre at 0.697 of its distance from the window's
//! middle, both ways. A field of view of 79 to 80 degrees where the fixtures had VRChat's 60 says both within a unit; on a Mac (`desktop_mac::wheel`) the row lies 6
//! units lower and the wheel 1.19 times as far out, which one of 52 says. It does **not** say the wheel's size, 0.87 there and 1.25 on that Mac: another setting has its
//! part in it. So nothing here is reckoned from a setting: both are looked for in the picture, over every place a field of view can put them.
//!
//! Every place only while a menu may be opening; once found, that place alone ([`Where`]). A menu slides and grows as it opens and closes, and is found all along:
//! [`super::detect::Watcher`] opens nothing on one that still moves.

use super::detect::{self, MenuSight, Part, ICON_HALF, ICON_PATCH};
use super::zones::{self, Around};
use egui::{pos2, vec2, Pos2, Rect, Vec2};

/// Where one of VRChat's menus is, against its usual place ([`zones::frame`]): how far off in the window's heights, and how large. The same in a window of any size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub menu: Around,
    /// Of the wheel's centre, or of the Quick Menu's row of icons, which is what is measured.
    pub off: Vec2,
    pub size: f32,
}

impl Place {
    pub fn usual(menu: Around) -> Self {
        Self { menu, off: Vec2::ZERO, size: 1.0 }
    }

    /// `at`: the wheel's centre, or the middle of the Quick Menu's row. Its usual place within what a picture's measure is off by.
    fn found(menu: Around, client: Vec2, at: Pos2, unit: f32) -> Self {
        let (usual, usual_unit) = zones::frame(menu, client);
        let found = Self { menu, off: (at - usual - vec2(0.0, Self::under(menu) * usual_unit)) / client.y, size: unit / usual_unit };
        let (off, size) = match menu {
            Around::Wheel => (0.02 * 0.139, 0.02),
            _ => (3.2 / 720.0, 0.02),
        };
        if found.off.length() <= off && (found.size - 1.0).abs() <= size { Self::usual(menu) } else { found }
    }

    /// How far under the menu's centre what is measured of it lies, in its units.
    fn under(menu: Around) -> f32 {
        if menu == Around::Wheel { 0.0 } else { zones::QM_ICONS_Y }
    }

    /// Its centre and unit in a window of `client`, as [`zones::frame`] gives the usual ones. The Quick Menu's icons say its size to about 1%: what is that near is its usual one.
    pub fn frame(&self, client: Vec2) -> (Pos2, f32) {
        let (center, usual) = zones::frame(self.menu, client);
        let unit = if self.menu != Around::Wheel && (self.size - 1.0).abs() <= 0.03 { usual } else { usual * self.size };
        (center + self.off * client.y + vec2(0.0, Self::under(self.menu) * (usual - unit)), unit)
    }

    /// The same place, within what two looks at a menu that stands still differ by. The Quick Menu's row turns back as it slides, hardly moving while the menu still
    /// changes size, so its size counts as well.
    pub fn same(&self, other: &Self) -> bool {
        let (units, size) = if self.menu == Around::Wheel { (2.1, 0.03) } else { (1.5, 0.018) };
        self.within(other, units, size)
    }

    fn within(&self, other: &Self, units: f32, size: f32) -> bool {
        self.menu == other.menu && (self.off - other.off).length() <= units / 720.0 && (self.size - other.size).abs() <= size
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:+.1} {:+.1} thousandths of the window's height off its usual place, {:.2} of its size", self.off.x * 1000.0, self.off.y * 1000.0, self.size) // i18n: not shown (the log)
    }
}

/// What a look looks for, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Where {
    pub wheel: Place,
    pub quick_menu: Place,
    /// Everywhere they can be, not in these two places alone.
    pub wide: bool,
    /// The wheel's place is where it was seen before: its rim alone says it comes.
    pub rim: bool,
    /// The Quick Menu is open: what is left of its icons is asked too.
    pub open: bool,
}

impl Default for Where {
    fn default() -> Self {
        Self { wheel: Place::usual(Around::Wheel), quick_menu: Place::usual(Around::QuickMenu), wide: false, rim: false, open: false }
    }
}

/// How much a disc is VRChat's wheel: [`detect::wheel_scores_at`]'s three, and the share of its middle disc's edge that stands out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wheel {
    pub edge: f32,
    pub uniform: f32,
    pub line: f32,
    pub hub: f32,
}

/// What a disc found anywhere must have: more than one in the usual place ([`detect::WHEEL_UNIFORM`]). Real wheels moved and drawn at 0.6 to 1.45 of their size over real
/// worlds have at least 1.01 of this; the best disc of twelve worlds without one, also three times as bright, 0.82.
pub const WHEEL: Wheel = Wheel { edge: 0.9, uniform: 0.6, line: 0.6, hub: 0.6 };
/// How far from the window's middle the wheel is looked for, against its usual distance: VRChat's fields of view from 50 to 100 degrees give 1.24 to 0.48.
const ALONG: [f32; 2] = [0.42, 1.32];
/// The sizes it is looked for in, the larger first: the middle disc of a large wheel looks like a small one.
const SIZES: [[f32; 2]; 2] = [[0.9, 1.5], [0.6, 0.9]];
/// The search's step, in radii, and how many of them either side of the line from the window's middle.
const STEP: f32 = 0.05;
const BESIDE: i32 = 2;
/// How many of the best places are looked at closely.
const CLOSELY: usize = 6;

impl Wheel {
    fn at<const N: usize>(part: &Part, center: Pos2, radius: f32) -> Self {
        let (edge, uniform, line) = detect::wheel_scores_with::<N>(part, center, radius);
        let stands_out = |i: &usize| {
            let (s, c) = (*i as f32 / N as f32 * std::f32::consts::TAU).sin_cos();
            let at = |r: f32| part.at(center.x + radius * r * c, center.y + radius * r * s);
            let (a, b) = (at(0.33), at(0.42));
            (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 15.0
        };
        Self { edge, uniform, line, hub: (0..N).filter(stands_out).count() as f32 / N as f32 }
    }

    /// How far it is from [`WHEEL`]: 1 and over, it is one.
    pub fn of(&self) -> f32 {
        (self.edge / WHEEL.edge).min(self.uniform / WHEEL.uniform).min(self.line / WHEEL.line).min(self.hub / WHEEL.hub)
    }

    fn rank(&self) -> (f32, f32) {
        (self.of().min(1.0), self.edge + self.uniform + self.line + self.hub)
    }
}

impl std::fmt::Display for Wheel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "edge {:.2} of {:.2}, one colour {:.2} of {:.2}, rim's line {:.2} of {:.2}, middle disc {:.2} of {:.2}", self.edge, WHEEL.edge, self.uniform, WHEEL.uniform, self.line, WHEEL.line, self.hub, WHEEL.hub) // i18n: not shown (the log)
    }
}

/// Whether a place can be a wheel's at all: its rim stands out nearly all the way round. Most places end at the first few angles.
fn rim(part: &Part, center: Pos2, radius: f32) -> bool {
    const ANGLES: usize = 24;
    let mut missing = 0;
    for i in 0..ANGLES {
        let (s, c) = (i as f32 / ANGLES as f32 * std::f32::consts::TAU).sin_cos();
        let at = |r: f32| part.nearest(center.x + radius * r * c, center.y + radius * r * s);
        let (a, b) = (at(0.955), at(1.07));
        if (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() <= 15.0 {
            missing += 1;
            if missing > 4 {
                return false;
            }
        }
    }
    true
}

/// The disc that is most a wheel, wherever one can be, and whether it is one is for [`Wheel::of`] to say.
pub fn find_wheel(part: &Part, client: Vec2) -> Option<(Place, Wheel)> {
    let (usual, unit) = zones::frame(Around::Wheel, client);
    let middle = pos2(client.x / 2.0, client.y / 2.0);
    let out = usual - middle;
    let (away, along) = (out.length(), out.normalized());
    let across = vec2(-along.y, along.x);
    let mut best: Option<(Wheel, Pos2, f32)> = None;
    for [from, to] in SIZES {
        let mut places: Vec<(f32, Pos2, f32)> = Vec::new();
        let mut size = from;
        while size <= to {
            let radius = unit * 100.0 * size;
            let step = radius * STEP;
            let mut at = away * ALONG[0];
            while at <= away * ALONG[1] + step {
                for beside in -BESIDE..=BESIDE {
                    let center = middle + along * at + across * (beside as f32 * step);
                    if rim(part, center, radius) {
                        places.push((Wheel::at::<32>(part, center, radius).of(), center, radius));
                    }
                }
                at += step;
            }
            size *= 1.0 + STEP;
        }
        places.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, mut center, mut radius) in places.into_iter().take(CLOSELY) {
            let mut wheel = Wheel::default();
            for step in [STEP / 2.0, STEP / 4.0] {
                let round = (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |k| (x as f32, y as f32, k as f32))));
                let mut nearest: Option<(Wheel, Pos2, f32)> = None;
                for (x, y, k) in round {
                    let r = radius * (1.0 + k * step);
                    let c = center + vec2(x, y) * step * r;
                    let w = Wheel::at::<96>(part, c, r);
                    if nearest.is_none_or(|(n, ..)| w.rank() > n.rank()) {
                        nearest = Some((w, c, r));
                    }
                }
                if let Some(n) = nearest {
                    (wheel, center, radius) = n;
                }
            }
            if best.is_none_or(|(b, ..)| wheel.rank() > b.rank()) {
                best = Some((wheel, center, radius));
            }
        }
        if best.is_some_and(|(w, ..)| w.of() >= 1.0) {
            break;
        }
    }
    best.map(|(wheel, center, radius)| (Place::found(Around::Wheel, client, center, radius / 100.0), wheel))
}

/// The wheel at `place`, looked at as it always was in its usual one.
fn wheel_there(part: &Part, client: Vec2, place: &Place) -> bool {
    let (center, unit) = place.frame(client);
    let (edge, uniform, line) = detect::wheel_scores_at(part, center, unit * 100.0);
    edge >= detect::WHEEL_EDGE && uniform >= detect::WHEEL_UNIFORM && line >= detect::WHEEL_LINE
}

/// How far up and down the Quick Menu's row is looked for, in its units: a field of view of 100 degrees puts it 19 higher, one of 50, 9 lower.
const UP_AND_DOWN: [i32; 2] = [-24, 12];
const SIDEWAYS: [f32; 3] = [-4.0, 0.0, 4.0];
/// And how large, its usual size first.
const ROW_SIZES: [f32; 3] = [1.0, 0.94, 1.06];
/// How many of the 7 icons make it the row anywhere: one more than in its usual place. On the twelve worlds without it never more than 2, three times as bright too.
pub const ICONS_ANYWHERE: usize = detect::ICONS_NEEDED + 1;

/// A part's greys, looked at in many places.
struct Greys {
    x0: f32,
    y0: f32,
    width: usize,
    height: usize,
    grey: Vec<f32>,
}

impl Greys {
    fn of(part: &Part) -> Self {
        let (width, height) = (part.width as usize, part.height as usize);
        let mut grey = Vec::with_capacity(width * height);
        for y in 0..height {
            let row = part.bgra.get(y * part.stride as usize..).unwrap_or_default();
            grey.extend((0..width).map(|x| row.get(x * 4..x * 4 + 3).map_or(0.0, |p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0)));
        }
        Self { x0: part.x0 as f32, y0: part.y0 as f32, width, height, grey }
    }

    fn at(&self, x: f32, y: f32) -> f32 {
        let fx = (x - self.x0).clamp(0.0, self.width as f32 - 1.001);
        let fy = (y - self.y0).clamp(0.0, self.height as f32 - 1.001);
        let (ix, iy) = (fx as usize, fy as usize);
        let (ax, ay) = (fx - ix as f32, fy - iy as f32);
        let g = |x: usize, y: usize| self.grey[y * self.width + x];
        (g(ix, iy) * (1.0 - ax) + g(ix + 1, iy) * ax) * (1.0 - ay) + (g(ix, iy + 1) * (1.0 - ax) + g(ix + 1, iy + 1) * ax) * ay
    }

    /// How much the row is there, its middle and unit being these: its icons, and how like them they are in all.
    fn row(&self, middle: Pos2, unit: f32) -> (usize, f32) {
        let mut found = (0, 0.0);
        for (i, x) in zones::QM_ICONS_X.iter().enumerate() {
            let at = middle + vec2(x * unit, 0.0);
            let g = |v: usize| ((v as f32 + 0.5) / ICON_PATCH as f32 * 2.0 - 1.0) * ICON_HALF * unit;
            let patch = std::array::from_fn(|k| self.at(at.x + g(k % ICON_PATCH), at.y + g(k / ICON_PATCH)));
            let like = detect::icon_correlation(&patch, i);
            found.0 += usize::from(like >= detect::ICON_MATCH);
            found.1 += like.max(0.0);
        }
        found
    }
}

/// Where the Quick Menu's row is most itself, and with how many of its icons.
pub fn find_row(part: &Part, client: Vec2) -> Option<(Place, usize)> {
    if part.width < 2 || part.height < 2 {
        return None;
    }
    let greys = Greys::of(part);
    let (usual, usual_unit) = zones::quick_menu(client);
    let mut best: Option<((usize, f32), Pos2, f32)> = None;
    let consider = |best: &mut Option<((usize, f32), Pos2, f32)>, middle: Pos2, unit: f32| {
        let found = greys.row(middle, unit);
        if best.is_none_or(|(b, ..)| found > b) {
            *best = Some((found, middle, unit));
        }
    };
    for size in ROW_SIZES {
        for dy in (UP_AND_DOWN[0]..=UP_AND_DOWN[1]).step_by(4) {
            for dx in SIDEWAYS {
                consider(&mut best, usual + vec2(dx, zones::QM_ICONS_Y + dy as f32) * usual_unit, usual_unit * size);
            }
        }
        if best.is_some_and(|((icons, _), ..)| icons >= ICONS_ANYWHERE) {
            break;
        }
    }
    for step in [2.0, 1.0] {
        let (_, middle, unit) = best?;
        for (x, y, k) in (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |k| (x as f32, y as f32, k as f32)))) {
            consider(&mut best, middle + vec2(x, y) * step * usual_unit, unit + k * step * 0.0125 * usual_unit);
        }
    }
    best.map(|((icons, _), middle, unit)| (Place::found(Around::QuickMenu, client, middle, unit), icons))
}

/// What of a frame a look reads, in window pixels, inside the window: the wheel's part and the row's.
pub fn parts(client: Vec2, at: &Where) -> [Rect; 2] {
    let window = Rect::from_min_size(pos2(0.0, 0.0), client);
    let disc = |center: Pos2, radius: f32| Rect::from_center_size(center, Vec2::splat(radius * 2.0 * detect::WHEEL_OUTSIDE + 4.0));
    let row = |center: Pos2, unit: f32, reach: [f32; 3]| {
        let [across, up, down] = reach.map(|r| r + ICON_HALF + 1.0);
        Rect::from_min_max(
            center + vec2(zones::QM_ICONS_X[0] - across, zones::QM_ICONS_Y - up) * unit,
            center + vec2(zones::QM_ICONS_X[6] + across, zones::QM_ICONS_Y + down) * unit,
        )
    };
    let (center, unit) = at.wheel.frame(client);
    let (row_center, row_unit) = at.quick_menu.frame(client);
    let shifts = detect::DOWN.iter().chain(&detect::SHIFTS).fold(0.0f32, |a, s| a.max(s.abs()));
    let (mut wheel, mut icons) = (disc(center, unit * 100.0), row(row_center, row_unit, [shifts; 3]));
    if at.wide {
        let (usual, unit) = zones::frame(Around::Wheel, client);
        let middle = pos2(client.x / 2.0, client.y / 2.0);
        let largest = unit * 100.0 * SIZES[0][1];
        for along in ALONG {
            wheel = wheel.union(disc(middle + (usual - middle) * along, largest * (1.0 + 2.0 * STEP)));
        }
        let (usual, unit) = zones::quick_menu(client);
        // (the icons' own size and spacing at the largest, on top of how far the row goes)
        let grown = (zones::QM_ICONS_X[6] + ICON_HALF) * (ROW_SIZES[2] + 0.0375 - 1.0);
        icons = icons.union(row(usual, unit, [SIDEWAYS[2] + 3.0 + grown, 4.0 - UP_AND_DOWN[0] as f32, 4.0 + UP_AND_DOWN[1] as f32]));
    }
    [wheel.intersect(window), icons.intersect(window)]
}

/// Where the Quick Menu's top right corner is looked at, in its units: from its main panel's title bar to just off its right edge, over both the heights it has.
const CORNER: Rect = Rect { min: pos2(130.0, -204.0 - zones::VRCHAT_QM_TALLER - 14.0), max: pos2(196.0, -152.0) };

/// What of a frame says how tall the Quick Menu is ([`taller`]), in window pixels, inside the window.
pub fn corner(client: Vec2, at: &Where) -> Rect {
    let window = Rect::from_min_size(pos2(0.0, 0.0), client);
    let of = |(center, unit): (Pos2, f32)| Rect::from_min_max(center + CORNER.min.to_vec2() * unit, center + CORNER.max.to_vec2() * unit);
    let mut part = of(at.quick_menu.frame(client));
    if at.wide {
        let (center, unit) = zones::quick_menu(client);
        let far = |across: f32, down: i32, size: f32| of((center + vec2(across, down as f32 + zones::QM_ICONS_Y * (1.0 - size)) * unit, unit * size));
        for size in [ROW_SIZES[1], ROW_SIZES[2]] {
            for across in [-SIDEWAYS[2], SIDEWAYS[2]] {
                part = part.union(far(across, UP_AND_DOWN[0], size)).union(far(across, UP_AND_DOWN[1], size));
            }
        }
    }
    part.expand(1.0).intersect(window)
}

/// Whether the Quick Menu centred on `center` is the taller one ([`zones::VRCHAT_QM_TALLER`]) or the usual one; `None` where neither shows. Its title bar begins at the
/// one height or the other: there a level edge runs under what is over it, the bar under that edge is one colour, and the main panel's right edge goes on down from it.
/// On the real pictures the height it has scores 0.90 and over, the other 0.38 at most; VRChat's camera panel, its big menu and worlds without a menu are not asked.
pub fn taller(part: &Part, (center, unit): (Pos2, f32)) -> Option<bool> {
    let at = |x: f32, y: f32| part.at(center.x + x * unit, center.y + y * unit);
    let differ = |a: [f32; 3], b: [f32; 3]| (0..3).map(|c| (a[c] - b[c]).abs()).sum::<f32>();
    let score = |more: f32| -> f32 {
        const ALONG: usize = 24;
        let x = |i: usize| 132.0 + i as f32 * 2.0;
        let bar: [[f32; 3]; ALONG] = std::array::from_fn(|i| at(x(i), -200.5 - more));
        let middle: [f32; 3] = std::array::from_fn(|c| {
            let mut channel = bar.map(|p| p[c]);
            channel.sort_by(f32::total_cmp);
            channel[ALONG / 2]
        });
        let edge = (0..ALONG).filter(|&i| [-208.5, -206.0].iter().any(|y| differ(at(x(i), y - more), at(x(i), -200.0 - more)) > 12.0)).count();
        let one_colour = bar.iter().filter(|p| differ(**p, middle) < 24.0).count();
        let side = (0..ALONG).filter(|&i| {
            let y = -197.0 + i as f32 * 1.75 - more;
            differ(at(183.0, y), at(193.0, y)) > 12.0
        });
        edge.min(one_colour).min(side.count()) as f32 / ALONG as f32
    };
    // (its height is known to a few units)
    let tall = [-3.0, 0.0, 3.0].map(|more| score(zones::VRCHAT_QM_TALLER + more)).into_iter().fold(0.0, f32::max);
    let usual = [-2.0, 0.0, 2.0].map(score).into_iter().fold(0.0, f32::max);
    match (usual >= 0.8, tall >= 0.8) {
        (true, false) => Some(false),
        (false, true) => Some(true),
        _ => None,
    }
}

/// A look at a frame's two [`parts`].
pub fn look(wheel: &Part, row: &Part, client: Vec2, at: &Where) -> MenuSight {
    // Found where it was already, to what one measure and the next differ by: that place. No further: a menu sliding by it is not there yet.
    let known = |found: Place, known: Place| if found.within(&known, 1.5, 0.018) { known } else { found };
    // The wheel first: the Quick Menu's row is not under it when it shows.
    let wheel_near = if at.wide { find_wheel(wheel, client) } else { None };
    let there = wheel_near.filter(|(_, w)| w.of() >= 1.0).map(|(place, _)| known(place, at.wheel)).or_else(|| wheel_there(wheel, client, &at.wheel).then_some(at.wheel));
    if there.is_some() {
        return MenuSight { menu: Some(Around::Wheel), place: there, coming: at.rim, wheel_near, ..MenuSight::default() };
    }
    let row_near = if at.wide { find_row(row, client) } else { None };
    let (center, unit) = at.quick_menu.frame(client);
    let there = row_near
        .filter(|(_, icons)| *icons >= ICONS_ANYWHERE)
        .map(|(place, _)| known(place, at.quick_menu))
        .or_else(|| (detect::icons_found_at(row, center, unit) >= detect::ICONS_NEEDED).then_some(at.quick_menu));
    let coming = at.rim && {
        let (center, unit) = at.wheel.frame(client);
        detect::wheel_scores_at(wheel, center, unit * 100.0).0 >= detect::WHEEL_EDGE
    };
    MenuSight {
        menu: there.map(|_| Around::QuickMenu),
        place: there,
        coming,
        left: (at.open && there.is_none()).then(|| detect::icons_left_at(row, center, unit)),
        wheel_near,
        row_near,
        taller: None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::detect::{MenuKey, Seen, Watcher, Went, STILL_FOR};
    use super::*;
    use image::RgbaImage;
    use std::path::Path;
    use std::time::{Duration, Instant};

    const CLIENT: Vec2 = vec2(1280.0, 720.0);

    fn picture(path: &str) -> RgbaImage {
        image::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit").join(path)).unwrap().to_rgba8()
    }

    /// A real picture of a whole window, `bright` times as bright, moved up by `up` pixels.
    fn world(name: &str, bright: f32, up: u32) -> RgbaImage {
        let real = picture(&format!("testdata_camera/desktop/{name}.jpg"));
        RgbaImage::from_fn(real.width(), real.height(), |x, y| {
            let p = real.get_pixel(x, (y + up).min(real.height() - 1));
            let lit = |c: usize| (p[c] as f32 * bright).min(255.0) as u8;
            image::Rgba([lit(0), lit(1), lit(2), 255])
        })
    }

    /// VRChat's real wheel over a world, `along` of its usual way out from the window's middle and `size` times as large.
    fn with_wheel(mut world: RgbaImage, along: f32, size: f32) -> (RgbaImage, Pos2, f32) {
        let wheel = picture("testdata/wheel-forest-1280x720_1280x720_642_364.png");
        let (usual, unit) = zones::frame(Around::Wheel, CLIENT);
        let middle = pos2(640.0, 360.0);
        let (center, radius) = (middle + (usual - middle) * along, unit * 100.0 * size);
        let bgra = wheel.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect::<Vec<u8>>();
        let part = Part { x0: 642, y0: 364, width: wheel.width(), height: wheel.height(), stride: wheel.width() * 4, bgra: &bgra };
        for (x, y, p) in world.enumerate_pixels_mut() {
            let from = pos2(x as f32, y as f32) - center;
            if from.length() <= radius * 1.005 {
                let at = usual + from / size;
                let [b, g, r] = part.at(at.x, at.y);
                *p = image::Rgba([r as u8, g as u8, b as u8, 255]);
            }
        }
        (world, center, radius)
    }

    /// A look at a whole picture, through the parts the capture reads.
    fn seen(frame: &RgbaImage, at: &Where) -> MenuSight {
        let client = vec2(frame.width() as f32, frame.height() as f32);
        let [wheel, row] = parts(client, at).map(|r| {
            let (x0, y0, width, height) = (r.min.x as u32, r.min.y as u32, r.width() as u32, r.height() as u32);
            let bgra = (y0..y0 + height).flat_map(|y| (x0..x0 + width).flat_map(move |x| { let p = frame.get_pixel(x, y); [p[2], p[1], p[0], 255] })).collect::<Vec<u8>>();
            (x0, y0, width, height, bgra)
        });
        fn part((x0, y0, width, height, bgra): &(u32, u32, u32, u32, Vec<u8>)) -> Part<'_> {
            Part { x0: *x0, y0: *y0, width: *width, height: *height, stride: width * 4, bgra }
        }
        look(&part(&wheel), &part(&row), client, at)
    }

    const WIDE: Where = Where {
        wheel: Place { menu: Around::Wheel, off: Vec2::ZERO, size: 1.0 },
        quick_menu: Place { menu: Around::QuickMenu, off: Vec2::ZERO, size: 1.0 },
        wide: true,
        rim: false,
        open: false,
    };

    /// Production, 2026-12-29: the wheel nearer the window's middle and smaller never had ours; a Mac's lies further out and larger. In its usual place neither is seen.
    #[test]
    fn the_wheel_is_found_where_a_field_of_view_puts_it() {
        for (name, along, size) in [("none-street", 0.697, 0.874), ("panel-corridor", 1.19, 1.25), ("none-after-esc", 1.0, 1.0)] {
            let (frame, center, radius) = with_wheel(world(name, 1.0, 0), along, size);
            assert_eq!(seen(&frame, &Where::default()).menu.is_some(), along == 1.0, "{name}: in its usual place");
            let look = seen(&frame, &WIDE);
            assert_eq!(look.menu, Some(Around::Wheel), "{name}: {look:?}");
            let place = look.place.unwrap();
            let (at, unit) = place.frame(CLIENT);
            assert!((at - center).length() <= 0.04 * radius && (unit * 100.0 / radius - 1.0).abs() <= 0.03, "{name}: {place}");
            // From then on that place alone.
            let there = Where { wheel: place, ..Where::default() };
            assert_eq!(seen(&frame, &there).place, Some(place), "{name}");
        }
    }

    /// The same person's Quick Menu: its row rests 11 units over every fixture's. In its usual place it is not seen.
    #[test]
    fn the_quick_menu_is_found_where_it_rests_and_ours_go_there() {
        let frame = world("none-quick-menu", 1.0, 11);
        assert_eq!(seen(&frame, &Where::default()).menu, None);
        let look = seen(&frame, &WIDE);
        assert_eq!(look.menu, Some(Around::QuickMenu), "{look:?}");
        let place = look.place.unwrap();
        assert!((place.off.y * 720.0 + 10.0).abs() <= 1.5 && place.off.x.abs() * 720.0 <= 1.5 && place.frame(CLIENT).1 == 1.0, "{place}");
        assert_eq!(seen(&frame, &Where { quick_menu: place, open: true, ..Where::default() }).place, Some(place));
        assert_eq!(seen(&world("none-quick-menu", 1.0, 0), &WIDE).place, Some(Place::usual(Around::QuickMenu)), "nobody else's moves");
        let (ours, usual) = (zones::layout_at(Around::QuickMenu, CLIENT, false, place.frame(CLIENT), false), zones::layout(Around::QuickMenu, CLIENT));
        assert_eq!(ours.len(), usual.len());
        for (a, b) in ours.iter().zip(&usual) {
            assert!(a.zone == b.zone && (a.rect.top() - b.rect.top() + 10.0).abs() <= 2.0 && a.rect.size().y >= b.rect.size().y - 1.0, "{:?}", a.zone);
        }
    }

    /// VRChat's taller Quick Menu, made of the usual one's picture: what is over the middle of its wings `more` units higher, the gap filled with the row there.
    fn stretched(usual: &RgbaImage, more: u32) -> RgbaImage {
        let (center, unit) = zones::quick_menu(vec2(usual.width() as f32, usual.height() as f32));
        let (at, more) = ((center.y - 140.0 * unit) as u32, (more as f32 * unit) as u32);
        RgbaImage::from_fn(usual.width(), usual.height(), |x, y| *usual.get_pixel(x, if y >= at { y } else { (y + more).min(at) }))
    }

    /// How tall the menu in this picture is, read through the part the capture reads.
    fn tall(frame: &RgbaImage, at: &Where, place: Place) -> Option<bool> {
        let client = vec2(frame.width() as f32, frame.height() as f32);
        let r = corner(client, at);
        let (x0, y0, width, height) = (r.min.x as u32, r.min.y as u32, r.width() as u32, r.height() as u32);
        let bgra = (y0..y0 + height).flat_map(|y| (x0..x0 + width).flat_map(move |x| { let p = frame.get_pixel(x, y); [p[2], p[1], p[0], 255] })).collect::<Vec<u8>>();
        taller(&Part { x0, y0, width, height, stride: width * 4, bgra: &bgra }, place.frame(client))
    }

    /// One person's Quick Menu is 50 units taller (their picture, 2026-12-29). Read from its corner, where the menu rests, in the first looks and in the later ones.
    #[test]
    fn a_taller_quick_menu_is_told_from_the_usual_one() {
        for up in [0, 11] {
            let usual = world("none-quick-menu", 1.0, up);
            let place = seen(&usual, &WIDE).place.unwrap();
            for at in [WIDE, Where { quick_menu: place, open: true, ..Where::default() }] {
                assert_eq!(tall(&usual, &at, place), Some(false), "the usual one, {up} up, wide {}", at.wide);
                assert_eq!(tall(&stretched(&usual, 50), &at, place), Some(true), "the taller one, {up} up, wide {}", at.wide);
                assert_eq!(tall(&stretched(&usual, 24), &at, place), None, "half-way it is neither");
            }
        }
        let large = image::imageops::resize(&world("none-quick-menu", 1.0, 0), 1920, 1080, image::imageops::FilterType::Triangle);
        assert_eq!(tall(&large, &WIDE, Place::usual(Around::QuickMenu)), Some(false));
        assert_eq!(tall(&stretched(&large, 50), &WIDE, Place::usual(Around::QuickMenu)), Some(true));
    }

    /// One picture says nothing; two do, and it is known at the next opening.
    #[test]
    fn the_taller_menu_is_believed_after_two_pictures_and_remembered() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        let look = |w: &mut Watcher, taller| {
            w.looked(MenuSight { taller, ..row_at(0.0, 1.0) }, t0);
            w.taller()
        };
        assert_eq!([Some(true), None, Some(true), Some(false), Some(true)].map(|t| look(&mut w, t)), [false; 5]);
        assert!(look(&mut w, Some(true)));
        w.reset();
        assert!(w.taller() && look(&mut w, None) && look(&mut w, Some(false)) && !look(&mut w, Some(false)));
    }

    /// Everywhere is far more places than one: no world without a menu has one in any of them, three times as bright either.
    #[test]
    fn nothing_is_found_in_a_world_without_a_menu() {
        for (i, name) in ["none-after-esc", "none-corridor-window", "none-street", "panel-bright-station", "panel-corridor", "panel-dark-side", "panel-flying", "panel-forest-960", "panel-full-1066", "panel-full-cut"].into_iter().enumerate() {
            let look = seen(&world(name, if i % 2 == 0 { 3.0 } else { 1.0 }, 0), &WIDE);
            assert_eq!(look.menu, None, "{name}: {look:?}");
            assert!(look.wheel_near.is_none_or(|(_, w)| w.of() < 0.9) && look.row_near.is_none_or(|(_, icons)| icons <= 3), "{name}: {look:?}");
        }
    }

    fn row_at(units: f32, size: f32) -> MenuSight {
        let place = Place { menu: Around::QuickMenu, off: vec2(0.0, units / 720.0), size };
        MenuSight { menu: Some(Around::QuickMenu), place: Some(place), ..MenuSight::default() }
    }

    /// That person's menu as it opens and closes, every 33 ms: it goes through its usual place on its way both times, and ours came there and went.
    #[test]
    fn nothing_opens_on_a_menu_that_still_moves() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut w = Watcher::default();
        w.pressed(MenuKey::Esc, t0);
        // (measured: where its row is, and how large it is)
        for (i, (up, size)) in [(-18.0, 0.963), (-6.0, 1.012), (-6.0, 1.012), (-4.0, 1.025), (-7.0, 1.012), (-7.0, 1.012)].into_iter().enumerate() {
            assert_eq!(w.looked(row_at(up, size), at(150 + 33 * i as u64)), Seen::Looking, "sliding at {up}");
        }
        for ms in [348, 381] {
            assert_eq!(w.looked(row_at(-10.0, 0.988), at(ms)), Seen::Looking);
        }
        assert_eq!(w.looked(row_at(-10.0, 0.988), at(348) + STILL_FOR), Seen::Open(Around::QuickMenu));
        assert_eq!(w.place_of(Around::QuickMenu), row_at(-10.0, 0.988).place.unwrap());
        assert!(!w.looks_at(at(2000)).wide, "that place alone from then on");
        w.looked(row_at(-10.0, 0.988), at(2940));
        // It closes with no key, through other places: they are not it.
        for (ms, up) in [(3000, -6.0), (3060, -4.0), (3120, 0.0)] {
            w.looked(row_at(up, 1.0), at(ms));
        }
        for ms in [3180, 3240, 3300] {
            w.looked(MenuSight { left: Some(0), ..MenuSight::default() }, at(ms));
        }
        assert_eq!(w.seen(), Seen::Resting);
        assert!(matches!(w.take_went(), Some((Around::QuickMenu, Went::NotSeen { .. }, _))));
        // Where it was the last time, two looks are enough, there and not on the way.
        w.pressed(MenuKey::Esc, at(5000));
        for (ms, up) in [(5200, -8.0), (5211, -8.0)] {
            assert_eq!(w.looked(row_at(up, 1.0), at(ms)), Seen::Looking);
        }
        w.looked(row_at(-10.0, 0.988), at(5230));
        assert_eq!(w.looked(row_at(-10.0, 0.988), at(5241)), Seen::Open(Around::QuickMenu));
    }

    /// A menu that was open with none of ours round it, and the key that closes it: it stands there a moment more, then slides away.
    #[test]
    fn the_key_that_closes_a_menu_ours_missed_opens_nothing() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.pressed(MenuKey::Esc, t0);
        for (ms, up) in [(10, -10.0), (30, -10.0), (60, -10.0), (90, -10.0), (120, -8.0), (150, -8.0), (180, -4.0), (210, -6.0), (240, -6.0)] {
            assert_eq!(w.looked(row_at(up, 1.0), t0 + Duration::from_millis(ms)), Seen::Looking, "at {ms} ms");
        }
        // Still there long after: that key did not close it.
        w.looked(row_at(-10.0, 1.0), t0 + Duration::from_millis(400));
        w.looked(row_at(-10.0, 1.0), t0 + Duration::from_millis(430));
        assert_eq!(w.looked(row_at(-10.0, 1.0), t0 + Duration::from_millis(460)), Seen::Open(Around::QuickMenu));
    }

    /// R with no wheel recognised leaves its line: how near the nearest was, and where.
    #[test]
    fn a_wheel_that_was_asked_for_and_not_recognised_is_said() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.pressed(MenuKey::R, t0);
        let near = Wheel { edge: 1.0, uniform: 0.2, line: 0.5, hub: 1.0 };
        let place = Place { menu: Around::Wheel, off: vec2(-0.047, -0.048), size: 0.87 };
        w.looked(MenuSight { wheel_near: Some((place, near)), ..MenuSight::default() }, t0 + Duration::from_millis(300));
        w.looked(MenuSight::default(), t0 + Duration::from_millis(310));
        assert_eq!(w.take_missed(), None);
        assert_eq!(w.tick(t0 + Duration::from_millis(1600)), Seen::Resting);
        let said = w.take_missed().expect("said once").to_string();
        assert!(said.contains("2 looks") && said.contains("one colour 0.20 of 0.60") && said.contains("0.87 of its size"), "{said}");
        assert_eq!(w.take_missed(), None);
        // One that opened is no miss.
        w.pressed(MenuKey::R, t0 + Duration::from_millis(5000));
        let wheel = MenuSight { menu: Some(Around::Wheel), place: Some(place), wheel_near: Some((place, WHEEL)), ..MenuSight::default() };
        w.looked(wheel, t0 + Duration::from_millis(5300));
        w.looked(wheel, t0 + Duration::from_millis(5330));
        assert_eq!(w.looked(wheel, t0 + Duration::from_millis(5360)), Seen::Open(Around::Wheel));
        w.pressed(MenuKey::R, t0 + Duration::from_millis(6000));
        w.tick(t0 + Duration::from_millis(8000));
        assert_eq!((w.seen(), w.take_missed()), (Seen::Resting, None));
    }

    /// Wherever a field of view of 50 to 100 degrees puts the Quick Menu, all of ours still show, inside the window and clear of VRChat's wings.
    #[test]
    fn ours_keep_every_part_round_a_moved_quick_menu() {
        for client in [CLIENT, vec2(1920.0, 1080.0), vec2(2560.0, 1369.0), vec2(1000.0, 900.0)] {
            for strip in [false, true] {
                let usual = zones::layout_as(Around::QuickMenu, client, strip);
                for up in [-19.0, -10.0, 0.0, 9.0] {
                    let menu = Place { menu: Around::QuickMenu, off: vec2(0.0, up / 720.0), size: 1.0 }.frame(client);
                    let ours = zones::layout_at(Around::QuickMenu, client, strip, menu, false);
                    assert!(usual.iter().all(|p| ours.iter().any(|q| q.zone == p.zone)), "{client:?} {strip} {up}");
                    let window = Rect::from_min_size(Pos2::ZERO, client);
                    assert!(ours.iter().all(|p| window.contains_rect(p.rect)));
                    let wings = menu.0.x + zones::VRCHAT_QM_RIGHT_WING.right() * menu.1;
                    assert!(ours.iter().filter(|p| zones::Zone::WING.contains(&p.zone)).all(|p| p.rect.left() >= wings), "{client:?} {up}");
                }
            }
        }
    }
}
