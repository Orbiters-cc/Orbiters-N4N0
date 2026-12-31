//! Knowing that VRChat's wheel or Quick Menu is open, in desktop mode, without touching the game.
//!
//! **What VRChat says about it: nothing.** OSC reports no menu state, and the log says nothing when a menu opens (only a page
//! of a selected user leaves a line, late). Keys say only that someone pressed Esc or R, and the game may have ignored them
//! (typing in the chatbox, a loading screen, the Main Menu in front). So a key only makes this look, and what is on the screen
//! decides: **Windows Graphics Capture of VRChat's own window**, small parts of each frame, while a key has just been pressed
//! or a menu shows. Between those no capture runs at all.
//!
//! - **The wheel:** a disc of one colour at the exact place its geometry gives ([`super::zones::wheel`]), its edge against the world
//!   all the way round, and the bright line of its rim against its own inside. On frames of 10 window sizes in 2 worlds the edge shows at 100% of
//!   its angles, the rim's line at 67 to 97% and the ring inside it is one colour at 66 to 96%, whatever hovers or which page; on everything else
//!   (no menu, Quick Menu, Main Menu) they hold at 70% and 30% at most. The rim's line is what a dark forest cannot hide: at first the edge alone
//!   was asked for, with a stronger difference, and the wheel over that forest was missed at 1280 x 720 (88%). The colour itself is not looked at: VRChat lets people
//!   choose it.
//! - **The Quick Menu:** its row of icons, on every page of it and on nothing else, compared in shape (normalised correlation, so any
//!   theme or brightness) with what they look like. 4 or more of the 7 at 0.5 or better: on 18 frames of it at 10 window
//!   sizes and 4 pages, 5 to 7; on every other frame 0. On a Mac by their outlines too: a bright sign behind the row leaves those.
//!
//! **Both are looked for everywhere they can be, and ours go round where they are found** ([`super::find_menu`], Windows): a person's field of view moves them, and the checks
//! above hold within 3% of a radius and 4 units alone. Nothing opens on a menu that still moves ([`STILL_FOR`]).
//!
//! **To stay, the Quick Menu needs less than to open** (2026-12-29): its row lets the world through, and over a bright world the icons' shades come and go from one
//! frame to the next, so any two good frames opened the panels and three bad ones took them away at once, for good. Once open its icons are looked for in each
//! colour too, by shades or outlines ([`icons_left_at`]): 6 or 7 on every real frame of it, 0 or 1 on every frame without it.
//!
//! Once open, looks without it close the panels: two frames in a row just after Esc or R, else three looks in a row, about 180 ms, as a
//! sub-page's slide lasts that long. And it takes two frames in a row to open: a frame caught mid-animation opens nothing. When frames stop coming (a hitch, a loading screen) a new
//! capture is asked for, whose first frame is what the window shows now; with none for [`NO_FRAME_AT_MOST`] nothing can be said, and the
//! panels go: **a wrong "open" is worse than a late one.**

use super::find_menu::{Place, Wheel, Where};
use super::zones::{self, Around};
use egui::{pos2, vec2, Rect, Vec2};
use std::time::{Duration, Instant};

/// A part of a frame in window pixels: top-down BGRA, `stride` bytes a row.
#[derive(Clone, Copy)]
pub struct Part<'a> {
    pub x0: u32,
    pub y0: u32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub bgra: &'a [u8],
}

impl Part<'_> {
    /// The colour at window pixel (x, y), blended between pixels (BGR). Off the part: the nearest.
    pub(super) fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let fx = (x - self.x0 as f32).clamp(0.0, self.width as f32 - 1.001);
        let fy = (y - self.y0 as f32).clamp(0.0, self.height as f32 - 1.001);
        let (ix, iy) = (fx as usize, fy as usize);
        let (ax, ay) = (fx - ix as f32, fy - iy as f32);
        let px = |x: usize, y: usize| -> [f32; 3] {
            let i = y * self.stride as usize + x * 4;
            self.bgra.get(i..i + 3).map_or([0.0; 3], |p| [p[0] as f32, p[1] as f32, p[2] as f32])
        };
        let (a, b, c, d) = (px(ix, iy), px(ix + 1, iy), px(ix, iy + 1), px(ix + 1, iy + 1));
        std::array::from_fn(|i| (a[i] * (1.0 - ax) + b[i] * ax) * (1.0 - ay) + (c[i] * (1.0 - ax) + d[i] * ax) * ay)
    }

    /// The colour of the pixel (x, y) is on, unblended (BGR). Off the part: the nearest.
    pub fn nearest(&self, x: f32, y: f32) -> [f32; 3] {
        let ix = (x - self.x0 as f32).clamp(0.0, self.width as f32 - 1.0) as usize;
        let iy = (y - self.y0 as f32).clamp(0.0, self.height as f32 - 1.0) as usize;
        let i = iy * self.stride as usize + ix * 4;
        self.bgra.get(i..i + 3).map_or([0.0; 3], |p| [p[0] as f32, p[1] as f32, p[2] as f32])
    }

    fn grey(&self, x: f32, y: f32) -> f32 {
        let c = self.at(x, y);
        (c[0] + c[1] + c[2]) / 3.0
    }
}

/// What of a frame holds the wheel's box and the icons' row in their usual places, in window pixels, inside the window ([`super::find_menu::parts`]).
#[cfg_attr(not(test), allow(dead_code))]
pub fn parts(client: Vec2) -> [Rect; 2] {
    super::find_menu::parts(client, &super::find_menu::Where::default())
}

const WHEEL_ANGLES: usize = 96;
/// Where the disc's own ring and the world outside it are sampled, in radii.
const WHEEL_INSIDE: f32 = 0.955;
pub(super) const WHEEL_OUTSIDE: f32 = 1.07;
/// Sum of three channels' differences that counts as a different colour.
const WHEEL_DIFFERENT: f32 = 15.0;
/// Where the rim's bright line is, in radii, and how much brighter than the disc inside it (one channel's worth).
const WHEEL_RIM: [f32; 2] = [0.985, 1.0];
const WHEEL_BRIGHTER: f32 = 6.0;
/// How near a ring's sample keeps to the ring's middle colour, to count as that colour.
const WHEEL_SAME: f32 = 36.0;
/// The share of the rim that must stand out from the world, of the ring that must be one colour, and of the rim's line brighter than the disc. A highlighted slice takes its share of the
/// last two away: a third in a page of three slices, measured at 66% and 67%, which at 70% closed the ring under an open wheel. Anything else holds the line at 30% at most, and the edge at 70%.
pub const WHEEL_EDGE: f32 = 0.85;
pub const WHEEL_UNIFORM: f32 = 0.45;
pub const WHEEL_LINE: f32 = 0.45;

/// How the wheel's place looks: (share of the rim that stands out from the world, share of the ring inside it of one colour, share of the rim's line brighter than the disc).
pub fn wheel_scores(part: &Part, client: Vec2) -> (f32, f32, f32) {
    let (center, radius) = zones::wheel(client);
    wheel_scores_at(part, center, radius)
}

/// The same of a wheel centred on `center`, of that radius.
pub fn wheel_scores_at(part: &Part, center: egui::Pos2, radius: f32) -> (f32, f32, f32) {
    wheel_scores_with::<WHEEL_ANGLES>(part, center, radius)
}

/// The same, looked at along `N` angles.
pub(super) fn wheel_scores_with<const N: usize>(part: &Part, center: egui::Pos2, radius: f32) -> (f32, f32, f32) {
    let ring = |r: f32| -> [[f32; 3]; N] {
        std::array::from_fn(|i| {
            let (s, c) = (i as f32 / N as f32 * std::f32::consts::TAU).sin_cos();
            part.at(center.x + radius * r * c, center.y + radius * r * s)
        })
    };
    let (inside, outside) = (ring(WHEEL_INSIDE), ring(WHEEL_OUTSIDE));
    let differ = |a: &[f32; 3], b: &[f32; 3]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs();
    let edge = inside.iter().zip(&outside).filter(|(a, b)| differ(a, b) > WHEEL_DIFFERENT).count() as f32 / N as f32;
    let middle: [f32; 3] = std::array::from_fn(|c| {
        let mut channel: [f32; N] = std::array::from_fn(|i| inside[i][c]);
        channel.sort_by(f32::total_cmp);
        channel[N / 2]
    });
    let uniform = inside.iter().filter(|a| differ(a, &middle) < WHEEL_SAME).count() as f32 / N as f32;
    let grey = |c: &[f32; 3]| (c[0] + c[1] + c[2]) / 3.0;
    let (near, on) = (ring(WHEEL_RIM[0]), ring(WHEEL_RIM[1]));
    let line = (0..N).filter(|&i| grey(&near[i]).max(grey(&on[i])) - grey(&inside[i]) > WHEEL_BRIGHTER).count() as f32 / N as f32;
    (edge, uniform, line)
}

/// The wheel's rim is in place, whatever is inside it yet. VRChat shows nothing for about 200 ms after R, then the rim is there at about 235 ms and all the rest
/// at about 300: right after R this is reason enough to start, and the whole of it must follow within [`TO_CONFIRM`].
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn wheel_coming(part: &Part, client: Vec2) -> bool {
    wheel_scores(part, client).0 >= WHEEL_EDGE
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn wheel_seen(part: &Part, client: Vec2) -> bool {
    let (edge, uniform, line) = wheel_scores(part, client);
    edge >= WHEEL_EDGE && uniform >= WHEEL_UNIFORM && line >= WHEEL_LINE
}

/// The icons' pictures: 7 of 24 x 24 grey bytes, averaged over real frames where each is not the selected page.
const ICONS: &[u8; 7 * ICON_PATCH * ICON_PATCH] = include_bytes!("qm_icons.bin");
pub const ICON_PATCH: usize = 24;
/// Half an icon's box, in the Quick Menu's units.
pub const ICON_HALF: f32 = 15.0;
/// Each frame's row is tried at these small shifts too (units): the scale's fit is within 1%, which is a few pixels that far down.
pub(super) const SHIFTS: [f32; 3] = [-4.0, 0.0, 4.0];
/// And these up and down. On a Mac's full screen (1470 x 956) the row lies 7 units lower than its place on every Windows size measured: at 4 the icons were at 0.6
/// at best, and one bright sign behind them was enough to lose the menu (2026-12-23, `testdata/mac`). On Windows the row is found wherever it is, these round there
/// ([`super::find_menu`]).
pub(super) const DOWN: &[f32] = if cfg!(target_os = "macos") { &[-4.0, 0.0, 4.0, 7.0] } else { &[-4.0, 0.0, 4.0] };
pub const ICON_MATCH: f32 = 0.5;
/// How much an icon's outline must be the template's ([`outline`]), where outlines are looked at too: on a Mac alone, where they were measured. A bright sign seen
/// through the row spoils an icon's shades and leaves most of its outline: 4 to 6 icons there. At 215,000 other places of 160 real pictures never more than 1.
const OUTLINE_MATCH: Option<f32> = if cfg!(target_os = "macos") { Some(0.4) } else { None };
/// Steps of a patch steeper than this count as this steep: one bright edge does not outweigh an icon.
const OUTLINE_STEEPEST: f32 = 12.0;
pub const ICONS_NEEDED: usize = 4;
/// Of [`icons_left_at`]: with this many an open Quick Menu is still there, with this few it is gone, and between them a look tells nothing.
pub const ICONS_TO_STAY: usize = 3;
pub const ICONS_GONE: usize = 1;
/// How much an icon's outline must be the template's in one colour, for a menu that is open already.
const OUTLINE_LEFT: f32 = 0.4;

/// One icon's box from a frame, sampled to the template's size, the menu's centre and unit being these.
fn icon_patch(part: &Part, (center, unit): (egui::Pos2, f32), icon: usize, dx: f32, dy: f32) -> [f32; ICON_PATCH * ICON_PATCH] {
    let at = center + vec2(zones::QM_ICONS_X[icon] + dx, zones::QM_ICONS_Y + dy) * unit;
    std::array::from_fn(|i| {
        let (x, y) = (i % ICON_PATCH, i / ICON_PATCH);
        let g = |v: usize| ((v as f32 + 0.5) / ICON_PATCH as f32 * 2.0 - 1.0) * ICON_HALF * unit;
        part.grey(at.x + g(x), at.y + g(y))
    })
}

fn correlation(a: &[f32; ICON_PATCH * ICON_PATCH], b: &[u8]) -> f32 {
    let n = (ICON_PATCH * ICON_PATCH) as f32;
    let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().map(|v| *v as f32).sum::<f32>() / n);
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - ma, *y as f32 - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    // A flat patch is no icon, whatever the rounding makes of it.
    if aa < n * 4.0 || bb < n {
        return 0.0;
    }
    ab / (aa * bb).sqrt()
}

type Outline = [[f32; 2]; (ICON_PATCH - 1) * (ICON_PATCH - 1)];

/// A patch's steps from each of its pixels to the next ones, across and down.
fn outline(patch: &[f32; ICON_PATCH * ICON_PATCH]) -> Outline {
    std::array::from_fn(|i| {
        let (x, y) = (i % (ICON_PATCH - 1), i / (ICON_PATCH - 1));
        let p = |dx: usize, dy: usize| patch[(y + dy) * ICON_PATCH + x + dx];
        let across = (p(1, 0) + p(1, 1) - p(0, 0) - p(0, 1)) / 2.0;
        let down = (p(0, 1) + p(1, 1) - p(0, 0) - p(1, 0)) / 2.0;
        let steep = across.hypot(down);
        let k = if steep < 1.0 { 0.0 } else { steep.min(OUTLINE_STEEPEST) / steep };
        [across * k, down * k]
    })
}

/// How much two outlines are one another's, 1 at most.
fn outlines_match(a: &Outline, b: &Outline) -> f32 {
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().flatten().zip(b.iter().flatten()) {
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    // (Next to nothing in it is no icon.)
    if aa < 50.0 || bb < 50.0 { 0.0 } else { ab / (aa * bb).sqrt() }
}

/// The templates' outlines.
fn icon_outlines() -> &'static [Outline] {
    static OUTLINES: std::sync::OnceLock<Vec<Outline>> = std::sync::OnceLock::new();
    OUTLINES.get_or_init(|| (0..zones::QM_ICONS_X.len()).map(|i| outline(&std::array::from_fn(|k| icon_template(i)[k] as f32))).collect())
}

/// Icon `icon`'s picture ([`ICONS`]).
pub fn icon_template(icon: usize) -> &'static [u8] {
    &ICONS[icon * ICON_PATCH * ICON_PATCH..(icon + 1) * ICON_PATCH * ICON_PATCH]
}

/// How much a patch sampled where icon `icon` should be looks like it (normalised correlation): in VR the patch is sampled through the eye's projection
/// (`qm_buttons`).
pub fn icon_correlation(patch: &[f32; ICON_PATCH * ICON_PATCH], icon: usize) -> f32 {
    correlation(patch, icon_template(icon))
}

/// How many of the row's icons are there, at the shift that finds most: by their shades, or by their outlines where those are looked at.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub fn icons_found(part: &Part, client: Vec2) -> usize {
    let (center, unit) = zones::quick_menu(client);
    icons_found_at(part, center, unit)
}

/// The same of a Quick Menu whose centre and unit are these.
pub(super) fn icons_found_at(part: &Part, center: egui::Pos2, unit: f32) -> usize {
    let mut best = 0;
    for &dy in DOWN {
        for dx in SHIFTS {
            let (mut shades, mut outlines) = (0, 0);
            for i in 0..zones::QM_ICONS_X.len() {
                let patch = icon_patch(part, (center, unit), i, dx, dy);
                shades += usize::from(icon_correlation(&patch, i) >= ICON_MATCH);
                outlines += usize::from(OUTLINE_MATCH.is_some_and(|enough| outlines_match(&outline(&patch), &icon_outlines()[i]) >= enough));
            }
            best = best.max(shades).max(outlines);
        }
    }
    best
}

/// How many of the row's icons are left, for a Quick Menu that is open already: each by its shades or its outline, in the grey or in any one colour. VRChat blends the
/// row with the world in linear light, 9% of it through the glass and 6% through an icon (measured on `qm-audio-row`): over a white wall an icon is as grey as what is
/// behind it, and still has its own colour. On every fixture with the menu 6 or 7, on every one without it 0 or 1.
pub(super) fn icons_left_at(part: &Part, center: egui::Pos2, unit: f32) -> usize {
    let mut best = 0;
    for &dy in DOWN {
        for dx in SHIFTS {
            let left = (0..zones::QM_ICONS_X.len())
                .filter(|&i| {
                    let at = center + vec2(zones::QM_ICONS_X[i] + dx, zones::QM_ICONS_Y + dy) * unit;
                    let g = |v: usize| ((v as f32 + 0.5) / ICON_PATCH as f32 * 2.0 - 1.0) * ICON_HALF * unit;
                    let seen: [[f32; 3]; ICON_PATCH * ICON_PATCH] = std::array::from_fn(|k| part.at(at.x + g(k % ICON_PATCH), at.y + g(k / ICON_PATCH)));
                    let like = |patch: [f32; ICON_PATCH * ICON_PATCH]| icon_correlation(&patch, i) >= ICON_MATCH || outlines_match(&outline(&patch), &icon_outlines()[i]) >= OUTLINE_LEFT;
                    like(seen.map(|c| (c[0] + c[1] + c[2]) / 3.0)) || (0..3).any(|c| like(seen.map(|p| p[c])))
                })
                .count();
            best = best.max(left);
        }
    }
    best
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn quick_menu_seen(part: &Part, client: Vec2) -> bool {
    icons_found(part, client) >= ICONS_NEEDED
}

/// What a look at a frame found ([`super::find_menu::look`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MenuSight {
    pub menu: Option<Around>,
    /// Where; `None` where it was only looked for in one place.
    pub place: Option<Place>,
    /// The wheel's rim is in place ([`wheel_coming`]).
    pub coming: bool,
    /// With no menu found: how many of the Quick Menu's icons are left ([`icons_left_at`]), where that was asked.
    pub left: Option<usize>,
    /// What came nearest to each menu, where they were looked for everywhere: for the log.
    pub wheel_near: Option<(Place, Wheel)>,
    pub row_near: Option<(Place, usize)>,
    /// The Quick Menu found is the taller one or the usual one; `None` where its corner does not say.
    pub taller: Option<bool>,
}

// --------------------------------------------------------------------------------------------- VRChat's camera panel on the desktop

/// **VRChat's camera on the desktop** (L-desk-camera, 2026-11-15): its panel is drawn in the middle of the window, centred both ways, its picture in a dark rim of one
/// thickness, and its own row of buttons hanging under it. Measured on real frames at 1280 x 720 (the add-on's reports `p1-stream-camera`, `07-after-walk`,
/// `32-cam-open`, Enzo's `desktop-camera.png`) and 960 x 540 (`testdata_camera/camera-desktop-960x540.jpg`): the rim's outside is 616 x 350 at 720 tall, 8 thick,
/// 462 x 266 and 6 thick at 540 tall: it scales with the window. It does not move while open (the camera flies, the panel stays). How it scales in windows narrower or
/// wider than 16:9 was not measured (the game was not ours to resize), so the rim is looked for at every size that fits, from its own symmetry: two dark upright bands
/// at the same distance either side of the middle, and two level ones at the panel's proportion above and below it.
pub const CAMERA_PANEL: [f32; 2] = [616.0, 350.0];
/// The rim's thickness against the panel's longer side (its width, unless it is upright).
pub(super) const CAMERA_RIM: f32 = 8.0 / 616.0;
/// The same panel turned upright by VRChat's rotate button: its two sides exchanged, still in the middle of the window, its buttons in a column at its right instead
/// of a row under it. Measured on a Mac's real frame (2026-12-21, `testdata_camera/desktop_portrait`: 462 x 815 at 956 tall).
pub(super) const CAMERA_UPRIGHT: [f32; 2] = [CAMERA_PANEL[1], CAMERA_PANEL[0]];
/// Whether an upright panel is looked for: on a Mac alone, where it was seen. Windows' desktop looks for the lying one only, as it always did.
const LOOKS_UPRIGHT: bool = cfg!(target_os = "macos");
/// The rows looked along, in window heights from the middle, and the columns, in heights either side of the middle (clear of the panel's icons in its top corners
/// and of the arrow tab at its foot).
const CAMERA_ROWS: [f32; 5] = [-0.16, -0.08, 0.0, 0.08, 0.16];
const CAMERA_COLUMNS: [f32; 2] = [-0.12, 0.12];
/// The rim stands out from what lies on one of its sides by this much at least (grey, 0 to 255); it is at most about half as bright as that side (it is a dark
/// glass: about 50 over a bright sky, under 15 over a dark room), and even along its thickness.
const CAMERA_RIM_STANDS_OUT: f32 = 12.0;
const CAMERA_RIM_BRIGHTEST: f32 = 75.0;
/// Where the world is as dark as the rim (a dark room at the panel's side, Enzo's corridor in `41-avatar-back`), nothing can be told: a band this dark there does not
/// say "no rim".
const CAMERA_RIM_QUIET: f32 = 24.0;
/// The share of rows that must agree on each side, and of all the looks that must find the rim itself.
const CAMERA_RIM_FOUND: f32 = 0.8;
const CAMERA_RIM_SEEN: f32 = 0.65;
/// How far from each way it may scale it is looked for ([`camera_halves`]): a dark centred window frame of a world at 0.46 and the Quick Menu's frame at 1.57 of the
/// 16:9 size are not it.
const CAMERA_SCALE: [f32; 2] = [0.8, 1.25];

/// Half the rim's outside width it would have in a window of `client`, each way VRChat may scale it. Measured with the window's height at 16:9 (720, 540, 600 tall in
/// Enzo's `two-vrchats.png`, 1080): `h / 720`. Other shapes were not measured (no game was ours to resize, 2026-11-15, and his screen is 2560 x 1440, 16:9, where all
/// three agree), so the panel is also looked for as VRChat's own Quick Menu scales (`zones::quick_menu`) and as the width alone would scale it.
pub fn camera_halves(client: Vec2) -> [f32; 3] {
    let (w, h) = (client.x, client.y);
    let by_height = h / 720.0;
    let menu = by_height * ((w / h.max(1.0)) / (16.0 / 9.0)).min(1.0).powf(0.28);
    [by_height, menu, w / 1280.0].map(|k| CAMERA_PANEL[0] / 2.0 * k)
}

/// Where its rim would be, centred, each way it may scale ([`camera_halves`]).
pub fn camera_expected(client: Vec2) -> Vec<Rect> {
    let tall = CAMERA_PANEL[1] / CAMERA_PANEL[0];
    camera_halves(client).iter().map(|half| Rect::from_center_size(pos2(client.x / 2.0, client.y / 2.0), vec2(half * 2.0, half * 2.0 * tall)).round()).collect()
}

/// The same places, the panel upright, where one fits.
fn upright_expected(client: Vec2) -> impl Iterator<Item = Rect> {
    camera_expected(client).into_iter().map(|r| Rect::from_center_size(r.center(), vec2(r.height(), r.width()))).filter(move |r| r.height() < client.y)
}

/// What of a frame the camera's look reads: thin rows across the whole window and thin columns down it ([`CAMERA_ROWS`], [`CAMERA_COLUMNS`]), about 1% of it.
pub fn camera_parts(client: Vec2) -> Vec<Rect> {
    let (w, h) = (client.x, client.y);
    let rows = CAMERA_ROWS.iter().map(|f| Rect::from_min_size(pos2(0.0, (h / 2.0 + f * h).floor()), vec2(w, 2.0)));
    let columns = CAMERA_COLUMNS.iter().map(|f| Rect::from_min_size(pos2((w / 2.0 + f * h).floor(), 0.0), vec2(2.0, h)));
    rows.chain(columns).map(|r| r.intersect(Rect::from_min_size(pos2(0.0, 0.0), client))).collect()
}

/// A part's two lines, as one line of greys: along a row, or down a column.
fn line_of(part: &Part, across: bool) -> Vec<f32> {
    let grey = |x: u32, y: u32| -> f32 {
        let i = (y * part.stride + x * 4) as usize;
        part.bgra.get(i..i + 3).map_or(0.0, |p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0)
    };
    if across {
        (0..part.width).map(|x| (0..part.height.min(2)).map(|y| grey(x, y)).sum::<f32>() / part.height.clamp(1, 2) as f32).collect()
    } else {
        (0..part.height).map(|y| (0..part.width.min(2)).map(|x| grey(x, y)).sum::<f32>() / part.width.clamp(1, 2) as f32).collect()
    }
}

fn mean(line: &[f32], a: i32, b: i32) -> f32 {
    (a..b).map(|i| line[i as usize]).sum::<f32>() / (b - a).max(1) as f32
}

/// How much a dark band of `thick` from `from` along `line` stands out from what lies on either side of it: `None` when it is no rim there.
fn rim_at(line: &[f32], from: i32, thick: i32) -> Option<f32> {
    if from < 4 || from + thick + 4 > line.len() as i32 {
        return None;
    }
    let band = mean(line, from, from + thick);
    let core = (from + 1..from + thick - 1).map(|i| line[i as usize]).fold(band, f32::max);
    let side = mean(line, from - 4, from - 1).max(mean(line, from + thick + 1, from + thick + 4));
    (band < CAMERA_RIM_BRIGHTEST && band <= 0.45 * side + 10.0 && core < band + 25.0 && side - band >= CAMERA_RIM_STANDS_OUT).then_some(side - band)
}

// Tests: how often a rim was looked for in a line, on this thread.
#[cfg(test)]
thread_local!(static LOOKED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });

/// The best of a rim within `slack` pixels of `from`: where, and how much it stands out.
fn rim_near(line: &[f32], from: i32, thick: i32, slack: i32) -> Option<(i32, f32)> {
    #[cfg(test)]
    LOOKED.set(LOOKED.get() + 1);
    (-slack..=slack).filter_map(|d| rim_at(line, from + d, thick).map(|s| (from + d, s))).max_by(|a, b| a.1.total_cmp(&b.1))
}

/// Nothing there says no rim: a band as dark as one, in a world as dark.
fn quiet_near(line: &[f32], from: i32, thick: i32, slack: i32) -> bool {
    (-slack..=slack).any(|d| {
        let (a, b) = (from + d, from + d + thick);
        a >= 0 && b <= line.len() as i32 && mean(line, a, b) < CAMERA_RIM_QUIET && (a..b).all(|i| line[i as usize] < 40.0)
    })
}

/// VRChat's camera panel in a frame, from the parts [`camera_parts`] gave, in their order: the outside of its rim, in window pixels. `None` when it is not there.
///
/// Every width it may have is tried: its two sides at that distance either side of the middle, along the rows that cross their straight part, and its top at the
/// panel's proportion, down both columns. Most of those looks must find the rim, each side must find it or be too dark to tell, and the best fit wins. On the real
/// frames (`testdata_camera/desktop`) this finds every panel to a pixel and nothing else.
pub fn camera_panel(parts: &[Part], client: Vec2) -> Option<Rect> {
    camera_panel_shaped(parts, client, CAMERA_PANEL)
}

/// [`camera_panel`], the panel's outside being `shape` at 720 tall.
fn camera_panel_shaped(parts: &[Part], client: Vec2, shape: [f32; 2]) -> Option<Rect> {
    if parts.len() != CAMERA_ROWS.len() + CAMERA_COLUMNS.len() {
        return None;
    }
    let (w, h) = (client.x.round() as i32, client.y.round() as i32);
    let rows: Vec<(i32, Vec<f32>)> = parts[..CAMERA_ROWS.len()].iter().map(|p| (p.y0 as i32, line_of(p, true))).collect();
    let columns: Vec<Vec<f32>> = parts[CAMERA_ROWS.len()..].iter().map(|p| line_of(p, false)).collect();
    let tall = shape[1] / shape[0];
    let rim = CAMERA_RIM * CAMERA_PANEL[0] / shape[0];
    let across = shape[0] / CAMERA_PANEL[0];
    let fits = ((w / 2 - 6) as f32).min((h / 2 - 6) as f32 / tall) as i32;
    let mut halves: Vec<i32> = camera_halves(client).iter().map(|m| m * across).flat_map(|m| ((m * CAMERA_SCALE[0]).max(60.0) as i32)..=((m * CAMERA_SCALE[1]) as i32).min(fits)).collect();
    halves.sort_unstable();
    halves.dedup();
    let mut best: Option<(f32, Rect)> = None;
    for half in halves {
        let thick = ((half * 2) as f32 * rim).round().max(3.0) as i32;
        let high = half as f32 * tall;
        let left = w / 2 - half;
        let (mut rows_crossed, mut strong, mut told, mut standing) = (0, [0; 2], [0; 2], 0.0);
        // Along the rows that cross its straight sides, clear of the round corners. The right side's place is allowed a pixel or two: a window of odd width,
        // a picture cut by hand.
        for (y, line) in &rows {
            if ((*y - h / 2).abs() as f32) > high * 0.75 {
                continue;
            }
            rows_crossed += 1;
            for (side, (from, slack)) in [(left, 0), (w - left - thick, 2)].into_iter().enumerate() {
                if let Some((_, s)) = rim_near(line, from, thick, slack) {
                    strong[side] += 1;
                    told[side] += 1;
                    standing += s;
                } else if quiet_near(line, from, thick, slack) {
                    told[side] += 1;
                }
            }
        }
        let enough = rows_crossed as f32 * CAMERA_RIM_FOUND;
        if rows_crossed < 2 || (told[0].min(told[1]) as f32) < enough || (strong[0].max(strong[1]) as f32) < enough || strong[0] + strong[1] < rows_crossed {
            continue;
        }
        // Its top, down the columns: at the panel's proportion, centred.
        let top = (h as f32 / 2.0 - high).round() as i32;
        let (mut tops, mut quiet) = (Vec::new(), 0);
        for line in &columns {
            if let Some((at, s)) = rim_near(line, top, thick, 3) {
                tops.push(at);
                standing += s;
            } else if quiet_near(line, top, thick, 3) {
                quiet += 1;
            }
        }
        let found = strong[0] + strong[1] + tops.len();
        let looks = 2 * rows_crossed + columns.len();
        if tops.is_empty() || tops.len() + quiet < columns.len() || (found as f32) < looks as f32 * CAMERA_RIM_SEEN {
            continue;
        }
        let score = found as f32 * 1000.0 + standing;
        if best.is_none_or(|(b, _)| score > b) {
            let top = tops.iter().sum::<i32>() as f32 / tops.len() as f32;
            best = Some((score, Rect::from_min_max(pos2(left as f32, top), pos2((w - left) as f32, h as f32 - top))));
        }
    }
    best.map(|(_, r)| r)
}

/// What a look says of the rim at a place where the panel was: there, clearly gone, or nothing can be told (a world as dark as the rim, a cursor or a flash over it).
/// Gone: hardly any look finds it, and most of them see something else than a dark band in a dark world (pitch dark tells nothing either way).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rim {
    There,
    Gone,
    Unclear,
}

/// The share of the rim's looks ([`camera_rim_at`]) that find it, at or above which it is there, and at or under which it is gone. On 90 real 1280 x 720 frames
/// (2026-11-15, reports, nofocus, the fixtures) at the panel's place: 8 to 14 of 14 with the panel, 0 to 6 without it (the Quick Menu's frames reach 6).
const RIM_THERE: f32 = 0.5;
const RIM_GONE: f32 = 0.3;
/// Brighter than this where the rim should be, nothing of a dark glass is there (it is about 50 over the brightest sky).
const RIM_GONE_BRIGHT: f32 = 95.0;

/// The rim at `rect` (where the panel is, or would be): its two sides along the rows that cross them, its top and its foot down the columns.
pub fn camera_rim_at(parts: &[Part], client: Vec2, rect: Rect) -> Rim {
    if parts.len() != CAMERA_ROWS.len() + CAMERA_COLUMNS.len() || rect.width() < 20.0 {
        return Rim::Unclear;
    }
    let h = client.y.round() as i32;
    let thick = (rect.width().max(rect.height()) * CAMERA_RIM).round().max(3.0) as i32;
    let high = rect.height() / 2.0;
    let (mut there, mut against, mut quiet, mut looks) = (0, 0, 0, 0);
    let mut look = |line: &[f32], from: i32, slack: i32| {
        looks += 1;
        if rim_near(line, from, thick, slack).is_some() {
            there += 1;
        } else if quiet_near(line, from, thick, slack) {
            quiet += 1;
        } else if (-slack..=slack).all(|d| {
            let (a, b) = (from + d, from + d + thick);
            a < 0 || b > line.len() as i32 || mean(line, a, b) > RIM_GONE_BRIGHT
        }) {
            against += 1;
        }
    };
    for part in &parts[..CAMERA_ROWS.len()] {
        if ((part.y0 as i32 - h / 2).abs() as f32) > high * 0.75 {
            continue;
        }
        let line = line_of(part, true);
        look(&line, rect.left().round() as i32, 2);
        look(&line, rect.right().round() as i32 - thick, 2);
    }
    for part in &parts[CAMERA_ROWS.len()..] {
        if !(rect.left()..=rect.right()).contains(&(part.x0 as f32)) {
            continue;
        }
        let line = line_of(part, false);
        look(&line, rect.top().round() as i32, 3);
        look(&line, rect.bottom().round() as i32 - thick, 3);
    }
    if looks == 0 {
        return Rim::Unclear;
    }
    let (there, against, quiet, looks) = (there as f32, against as f32, quiet as f32, looks as f32);
    if there >= looks * RIM_THERE {
        Rim::There
    } else if against >= looks * 0.6 || (there <= looks * RIM_GONE && quiet < looks * 0.5) {
        Rim::Gone
    } else {
        Rim::Unclear
    }
}

/// One look for the camera's panel: where it is found, and what became of its rim where it was shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraLook {
    pub found: Option<Rect>,
    pub at_shown: Rim,
}

/// A look at a frame's camera parts. Where the panel shows and its rim is still there, that is all (no search). Otherwise it is searched for at every size; and where
/// VRChat says its camera is open (`open`), also at the places it would be, which a dark world can leave too faint for the search (`41-avatar-back`: 8 of 12 looks).
pub fn camera_look(parts: &[Part], client: Vec2, shown: Option<Rect>, open: bool) -> CameraLook {
    let at_shown = shown.map_or(Rim::Unclear, |r| camera_rim_at(parts, client, r));
    if at_shown == Rim::There {
        return CameraLook { found: shown, at_shown };
    }
    let found = camera_panel(parts, client).or_else(|| if open { camera_expected(client).into_iter().find(|r| camera_rim_at(parts, client, *r) == Rim::There) } else { None });
    // Upright only where VRChat says its camera is open: nothing else than its panel is worth a tall dark frame in the middle of a world.
    let found = found.or_else(|| {
        (open && LOOKS_UPRIGHT)
            .then(|| camera_panel_shaped(parts, client, CAMERA_UPRIGHT).or_else(|| upright_expected(client).find(|r| camera_rim_at(parts, client, *r) == Rim::There)))
            .flatten()
    });
    CameraLook { found, at_shown }
}

/// The camera parts of a whole frame of `width` x `height` (top-down BGRA, no padding), as the capture reads them.
pub fn camera_parts_in(bgra: &[u8], width: u32, height: u32) -> Vec<Part<'_>> {
    camera_parts(vec2(width as f32, height as f32))
        .iter()
        .map(|r| {
            let (x0, y0) = (r.min.x as u32, r.min.y as u32);
            let start = ((y0 * width + x0) * 4) as usize;
            Part { x0, y0, width: r.width().ceil() as u32, height: r.height().ceil() as u32, stride: width * 4, bgra: &bgra[start.min(bgra.len())..] }
        })
        .collect()
}

/// [`camera_panel`] on a whole frame of `width` x `height` (top-down BGRA, no padding), read through the same parts as the capture reads: for tests and pictures.
pub fn camera_panel_in(bgra: &[u8], width: u32, height: u32) -> Option<Rect> {
    camera_panel(&camera_parts_in(bgra, width, height), vec2(width as f32, height as f32))
}

/// Looks while VRChat's camera panel shows: tiny, so often enough that what goes is gone within a few frames.
pub const CAMERA_LOOK_EVERY: Duration = Duration::from_millis(30);
/// With VRChat's OSC silent (turned off), a menu that closed may have opened the camera: looked for that long after.
pub const CAMERA_LOOK_AFTER_MENU: Duration = Duration::from_millis(2500);
/// The rim must be seen gone for this long, and in this many looks, with no look seeing it there in between, before the column goes on the frames' word alone.
pub const CAMERA_GONE_FOR: Duration = Duration::from_millis(350);
pub const CAMERA_GONE_LOOKS: u32 = 4;
/// With VRChat's OSC silent, a panel nothing has seen there for this long (a world too dark to tell) goes: nothing else would ever take it away.
pub const CAMERA_UNSEEN_FOR: Duration = Duration::from_secs(3);

/// Why the column went (`vr-test.log`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraGone {
    /// VRChat said over OSC that its camera closed.
    Closed,
    /// Esc: VRChat's Quick Menu comes, which closes the camera.
    Esc,
    /// Its rim was seen gone, long enough and often enough.
    RimGone,
    /// With VRChat's OSC silent: not seen there for a long time, or no frames.
    Unseen,
    /// The game behind another window, the setting off, an agent's VRChat.
    Reset,
}

/// From VRChat's word over OSC and the frames to whether its camera panel shows on the desktop, and where (tested without any window).
///
/// VRChat says over OSC when its camera opens and closes (`/usercamera/Mode`, 0 when closed: 2 then 0 at a world change, `nofocus-plan.md`), but a value written to it
/// is kept while no camera opens (the memory note `vrchat-camera-desktop`). So OSC says when to look, and closes at once; the frames say whether the panel is there:
/// two looks in a row that find it to show. **Once shown, it stays until there is evidence that the panel is gone** (L-deskcam-glitch, 2026-11-15: two looks without
/// it took it away, and in a dark world or a busy one a look in three could not tell, so it blinked): OSC saying closed, Esc, or its rim seen gone at its place for
/// [`CAMERA_GONE_FOR`] and [`CAMERA_GONE_LOOKS`] with no look seeing it there. A look that cannot tell ([`Rim::Unclear`]) changes nothing, nor do frames that stop
/// coming while VRChat says its camera is open.
#[derive(Debug, Default)]
pub struct CameraWatch {
    shown: Option<Rect>,
    candidate: Option<Rect>,
    hits: u32,
    /// Since when, and in how many looks, its rim has been seen gone with no look seeing it there.
    gone_since: Option<Instant>,
    gone_looks: u32,
    /// The last look that saw it there.
    seen_there: Option<Instant>,
    /// Found somewhere else than where it shows, in so many looks in a row.
    elsewhere: Option<(Rect, u32)>,
    last_frame: Option<Instant>,
    /// Esc was pressed: until then the panel's frames are its closing.
    gone_until: Option<Instant>,
    /// With OSC silent, looked for until then.
    look_until: Option<Instant>,
    /// The size of VRChat's window's client area the places above are in.
    client: Option<Vec2>,
    /// `shown` was carried over from another size of the window, not yet seen at this one: the next look that finds it near takes its place to the pixel.
    carried: bool,
    /// Why it last went, once: for the log.
    went: Option<CameraGone>,
}

/// Two places of the panel that are the same one: within a few pixels, and a little more in a large window.
fn near(a: Rect, b: Rect) -> bool {
    let slack = 4.0 + 0.004 * a.height().max(b.height()) * 4.0;
    (a.min - b.min).length() <= slack && (a.max - b.max).length() <= slack
}

impl CameraWatch {
    /// Where its panel shows now.
    pub fn shown(&self) -> Option<Rect> {
        self.shown
    }

    /// Why it went, once, since this was last asked.
    pub fn take_went(&mut self) -> Option<CameraGone> {
        self.went.take()
    }

    /// Whether the capture should look for it, with VRChat's `said` over OSC.
    pub fn wants_frames(&self, said: Option<bool>, now: Instant) -> bool {
        match said {
            Some(false) => false,
            Some(true) => true,
            None => self.shown.is_some() || self.look_until.is_some_and(|u| now < u),
        }
    }

    /// A menu of VRChat's just went: its camera may have been opened from it.
    pub fn menu_went(&mut self, now: Instant) {
        self.look_until = Some(now + CAMERA_LOOK_AFTER_MENU);
    }

    /// VRChat's window's client area is `client` now. Of another size (full screen, maximised, dragged, another screen), the panel is where it now goes at once: it is
    /// centred in the window and scales with it (`done7-deskcam.md`: the same at 960 x 540, 1280 x 720 and 1920 x 1080), so its place is carried over, and the frames
    /// of the new size confirm it. Until then the column would stand at the old size and place over the new window (L-fullscreen-resize), and two looks that miss it
    /// there would take it away and bring it back.
    pub fn follow_size(&mut self, client: Vec2) {
        let Some(was) = self.client.replace(client) else { return };
        if was == client || was.y <= 0.0 || client.y <= 0.0 {
            return;
        }
        let k = client.y / was.y;
        let carry = |r: Rect| Rect::from_center_size(pos2(client.x / 2.0, client.y / 2.0) + (r.center() - pos2(was.x / 2.0, was.y / 2.0)) * k, r.size() * k);
        self.shown = self.shown.map(carry);
        self.candidate = self.candidate.map(carry);
        self.carried = self.shown.is_some();
        self.gone_since = None;
        self.gone_looks = 0;
        self.elsewhere = None;
    }

    /// Esc: VRChat's Quick Menu comes, its camera goes. Gone now, and its closing is not taken for it.
    pub fn esc(&mut self, now: Instant) {
        if self.shown.is_some() {
            self.went = Some(CameraGone::Esc);
        }
        self.hide();
        self.gone_until = Some(now + STILL_GOING);
    }

    fn hide(&mut self) {
        self.shown = None;
        self.candidate = None;
        self.hits = 0;
        self.gone_since = None;
        self.gone_looks = 0;
        self.elsewhere = None;
        self.carried = false;
    }

    /// A new frame's look that only says where it found the panel: its rim where it shows counts as there when found there, and as unclear otherwise.
    pub fn frame(&mut self, found: Option<Rect>, now: Instant) -> Option<Rect> {
        let at_shown = match (found, self.shown) {
            (Some(f), Some(s)) if near(f, s) => Rim::There,
            _ => Rim::Unclear,
        };
        self.look(CameraLook { found, at_shown }, now)
    }

    /// A new frame's look ([`camera_look`]).
    pub fn look(&mut self, look: CameraLook, now: Instant) -> Option<Rect> {
        self.last_frame = Some(now);
        let closing = self.gone_until.is_some_and(|u| now < u);
        let found = look.found.filter(|_| !closing);
        match self.shown {
            Some(shown) => {
                let there = look.at_shown == Rim::There || found.is_some_and(|f| near(f, shown));
                if there {
                    self.seen_there = Some(now);
                    self.gone_since = None;
                    self.gone_looks = 0;
                    self.elsewhere = None;
                    if std::mem::take(&mut self.carried) {
                        self.shown = found.or(Some(shown));
                    }
                    return self.shown;
                }
                // Found whole somewhere else, twice in a row: it moved (another size of window, settled).
                if let Some(f) = found {
                    let again = self.elsewhere.filter(|(e, _)| near(*e, f)).map_or(1, |(_, n)| n + 1);
                    self.elsewhere = Some((f, again));
                    if again >= LOOKS_TO_OPEN {
                        self.shown = Some(f);
                        self.seen_there = Some(now);
                        self.gone_since = None;
                        self.gone_looks = 0;
                        self.elsewhere = None;
                        self.carried = false;
                        return self.shown;
                    }
                } else {
                    self.elsewhere = None;
                }
                if look.at_shown == Rim::Gone {
                    let since = *self.gone_since.get_or_insert(now);
                    self.gone_looks += 1;
                    if self.gone_looks >= CAMERA_GONE_LOOKS && now.duration_since(since) >= CAMERA_GONE_FOR {
                        self.went = Some(CameraGone::RimGone);
                        self.hide();
                    }
                }
            }
            None => {
                match (found, self.candidate) {
                    (Some(f), Some(c)) if near(f, c) => self.hits += 1,
                    _ => {
                        self.candidate = found;
                        self.hits = u32::from(found.is_some());
                    }
                }
                if self.hits >= LOOKS_TO_OPEN {
                    self.shown = found;
                    self.seen_there = Some(now);
                    self.gone_since = None;
                    self.gone_looks = 0;
                }
            }
        }
        self.shown
    }

    /// Time passing, with VRChat's `said`: closed over OSC, it goes at once. With OSC silent, frames that stop or a long time unseen take it away; while VRChat says
    /// its camera is open, nothing but the evidence above does.
    pub fn tick(&mut self, said: Option<bool>, now: Instant) -> Option<Rect> {
        if said == Some(false) {
            let went = self.shown.is_some().then_some(CameraGone::Closed);
            self.reset();
            self.went = went;
            return None;
        }
        if self.shown.is_some() && said.is_none() {
            let no_frames = self.last_frame.is_none_or(|f| now.duration_since(f) >= NO_FRAME);
            let unseen = self.seen_there.is_none_or(|t| now.duration_since(t) >= CAMERA_UNSEEN_FOR);
            if no_frames || unseen {
                self.went = Some(CameraGone::Unseen);
                self.hide();
            }
        }
        self.shown
    }

    /// VRChat behind another window, the setting off, an agent's VRChat: nothing shows, nothing is looked for.
    pub fn reset(&mut self) {
        let went = self.shown.is_some().then_some(CameraGone::Reset);
        *self = Self::default();
        self.went = went;
    }
}

/// How long after a key a menu may take to show. VRChat's menus show within 300 ms of it on 60 frames a second (seen in the frames);
/// a hitch can take longer, and then the panels are late, not wrong.
pub const LOOK_AFTER_KEY: Duration = Duration::from_millis(1500);
/// Looks in a row it takes to say a menu opened, or went.
pub const LOOKS_TO_OPEN: u32 = 2;
pub const LOOKS_TO_CLOSE: u32 = 2;
/// A look while a menu shows and no key was pressed: three of them, about 180 ms, ride out a sub-page's slide. Just after a key the looks come at each new frame, so
/// that the panels follow VRChat's own menu at once.
pub const LOOK_EVERY: Duration = Duration::from_millis(60);
/// Looks in a row it takes to say a menu went with no key pressed: its sub-pages slide through frames that do not look like it.
pub const LOOKS_TO_CLOSE_UNASKED: u32 = 3;
/// With no new frame for this long nothing can be said (a frame of VRChat's comes at least every 100 ms at 10 frames a second): the camera's tools go, and an open
/// menu asks for a new capture ([`Watcher::starved`]).
pub const NO_FRAME: Duration = Duration::from_millis(600);
/// With none for this long, new captures included, an open menu's panels go.
pub const NO_FRAME_AT_MOST: Duration = Duration::from_millis(2000);
/// Looks at an open Quick Menu that tell neither that it is there nor that it is gone count as without it after this long.
pub const UNCLEAR_AT_MOST: Duration = Duration::from_millis(1500);

/// How long a menu may still look like itself after the key that closes it: VRChat's own closing lasts about 80 ms for the wheel and 200 ms for the Quick
/// Menu. Past this, a menu that still shows did not close, and its panels come back.
pub const STILL_GOING: Duration = Duration::from_millis(350);

/// How long a wheel opened on its rim alone has to be seen whole.
pub const TO_CONFIRM: Duration = Duration::from_millis(400);

/// How long a menu must stand still where it is found before ours open round it: they slide and grow for 100 to 200 ms as they open and as they close (2026-12-29: that
/// flashed ours at a person whose Quick Menu passes its usual place only then). A menu found where it was the last time needs its two looks alone, any other
/// [`LOOKS_AT_REST`]: at 15 pictures a second two of them can be either side of where the slide turns back.
pub const STILL_FOR: Duration = Duration::from_millis(60);
const LOOKS_AT_REST: u32 = 3;
/// And how long an open one must in a new place, whose looks are further apart: longer than its closing takes.
const STILL_ELSEWHERE_FOR: Duration = Duration::from_millis(200);
/// A menu there this soon after a key was open before it, and that key closes it: VRChat's take 200 ms to show.
const TOO_SOON: Duration = Duration::from_millis(100);
/// How long an open menu may be found in other places than its own before those looks count as without it.
const MOVES_AT_MOST: Duration = Duration::from_millis(300);

/// The keys that open and close VRChat's menus on the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    Esc,
    R,
}

/// What VRChat's menus seem to be doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Nothing to look for: no capture runs.
    Resting,
    /// A key was just pressed: looking, nothing shows yet.
    Looking,
    Open(Around),
}

/// Why the panels round an open menu went: a line of the app's log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Went {
    /// The key that closes it.
    Key(MenuKey),
    /// Looks without it, so many in a row, the last with so many of the Quick Menu's icons left.
    NotSeen { looks: u32, icons: Option<usize>, other: Option<Around> },
    /// No new picture of VRChat's window.
    NoFrame,
    /// The wheel's rim came and never its inside.
    RimOnly,
    /// VRChat's log says a room was left or joined.
    World,
    /// VRChat's window went, or the person said it should be off.
    Reset,
}

impl std::fmt::Display for Went {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Key(key) => write!(f, "{key:?} was pressed"), // i18n: not shown (the log)
            Self::NotSeen { looks, other: Some(other), .. } => write!(f, "{other:?} was seen instead, {looks} looks in a row"), // i18n: not shown (the log)
            Self::NotSeen { looks, icons: Some(icons), other: None } => write!(f, "it was not seen in {looks} looks in a row (icons left in the last: {icons} of 7)"), // i18n: not shown (the log)
            Self::NotSeen { looks, icons: None, other: None } => write!(f, "it was not seen in {looks} looks in a row"), // i18n: not shown (the log)
            Self::NoFrame => write!(f, "no new picture of VRChat's window for {} ms", NO_FRAME_AT_MOST.as_millis()), // i18n: not shown (the log)
            Self::RimOnly => f.write_str("only the wheel's rim was seen"), // i18n: not shown (the log)
            Self::World => f.write_str("VRChat left or joined a world"), // i18n: not shown (the log)
            Self::Reset => f.write_str("VRChat's window went, or the person said it should be off"), // i18n: not shown (the log)
        }
    }
}

/// A key after which no menu was found: what came nearest to one, for the log.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Missed {
    pub key: MenuKey,
    pub looks: u32,
    pub wheel: Option<(Place, Wheel)>,
    pub row: Option<(Place, usize)>,
}

impl std::fmt::Display for Missed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.key, self.wheel, self.row) {
            (_, _, _) if self.looks == 0 => f.write_str("no picture of VRChat's window came"), // i18n: not shown (the log)
            (MenuKey::R, Some((place, wheel)), _) => write!(f, "{} looks, the nearest to a wheel: {wheel}; {place}", self.looks), // i18n: not shown (the log)
            (MenuKey::R, None, _) => write!(f, "{} looks, no round edge anywhere it can be", self.looks), // i18n: not shown (the log)
            (MenuKey::Esc, _, Some((place, icons))) => write!(f, "{} looks, the nearest to its row of icons: {icons} of 7; {place}", self.looks), // i18n: not shown (the log)
            (MenuKey::Esc, _, None) => write!(f, "{} looks, none of its icons", self.looks), // i18n: not shown (the log)
        }
    }
}

/// From keys and frames to what shows (tested without any window). `key`, `frame` and `reset` are told as they happen.
#[derive(Debug)]
pub struct Watcher {
    seen: Seen,
    until: Option<Instant>,
    candidate: Option<Around>,
    /// Where the candidate stands, and since when.
    standing: Option<(Place, Instant)>,
    hits: u32,
    misses: u32,
    last_frame: Option<Instant>,
    /// Where the open menu is, and where each was the last time: the wheel, the Quick Menu.
    place: Option<Place>,
    known: [Option<Place>; 2],
    /// When a key was pressed with nothing looked for.
    fresh: Option<Instant>,
    /// What the looks since the last key came nearest to, and, once, that they found no menu.
    tried: Option<Missed>,
    missed: Option<Missed>,
    /// The menu a key just closed, and until when frames of it are its closing.
    going: Option<(Around, Instant)>,
    /// R was just pressed with nothing showing: the wheel's rim alone is enough to start.
    early: bool,
    /// Opened on the rim alone: by when the whole wheel must have been seen.
    confirm_by: Option<Instant>,
    /// When the open menu opened, and when a look last saw it there.
    opened: Option<Instant>,
    there: Option<Instant>,
    /// When a new capture was last asked for ([`Watcher::starved`]).
    anew: Option<Instant>,
    /// Why the last menu went and how long it had been open, once: for the log.
    went: Option<(Around, Went, Duration)>,
    /// VRChat's Quick Menu is the taller one ([`super::zones::VRCHAT_QM_TALLER`]), and how many looks running said otherwise. It stays so from one opening to the next.
    taller: bool,
    otherwise: u32,
}

impl Default for Watcher {
    fn default() -> Self {
        Self { seen: Seen::Resting, until: None, candidate: None, standing: None, place: None, known: [None; 2], fresh: None, tried: None, missed: None, hits: 0, misses: 0, last_frame: None, going: None, early: false, confirm_by: None, opened: None, there: None, anew: None, went: None, taller: false, otherwise: 0 }
    }
}

impl Watcher {
    /// VRChat's Quick Menu is the taller one, as its corner last said.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn taller(&self) -> bool {
        self.taller
    }

    pub fn seen(&self) -> Seen {
        self.seen
    }

    /// Where its counting stands, for a menu mismatch report ([`crate::mismatch`]).
    pub fn why(&self) -> String {
        format!(
            "candidate {:?}, hits {} (opens at {LOOKS_TO_OPEN}), misses {}, closing {:?}, R pressed first {}, opened on the rim alone {}, looking after a key {}", // i18n: not shown (a menu mismatch report's line)
            self.candidate,
            self.hits,
            self.misses,
            self.going.map(|(menu, _)| menu),
            self.early,
            self.confirm_by.is_some(),
            self.until.is_some()
        ) // i18n: not shown (a report's line)
    }

    /// Why the panels round a menu went, once, since this was last asked: which, why, and how long it had been open.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn take_went(&mut self) -> Option<(Around, Went, Duration)> {
        self.went.take()
    }

    /// A key after which no menu was found, once: R always, Esc (which closes other things too) where some of the Quick Menu's icons were there.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn take_missed(&mut self) -> Option<Missed> {
        self.missed.take()
    }

    fn known(&self, menu: Around) -> Option<Place> {
        self.known[usize::from(menu != Around::Wheel)]
    }

    /// Where `menu` is: where it is open, else where it was the last time, else its usual place.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn place_of(&self, menu: Around) -> Place {
        self.place.filter(|p| p.menu == menu).or_else(|| self.known(menu)).unwrap_or_else(|| Place::usual(menu))
    }

    /// What the next look looks for and where: everywhere after a key, and while an open menu is not where it was.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn looks_at(&self, now: Instant) -> Where {
        let open = matches!(self.seen, Seen::Open(_));
        Where {
            wheel: self.place_of(Around::Wheel),
            quick_menu: self.place_of(Around::QuickMenu),
            wide: !open || self.misses > 0 || self.standing.is_some() || self.confirm_by.is_some() || self.until.is_some_and(|u| now < u),
            rim: self.known(Around::Wheel).is_some(),
            open: self.seen == Seen::Open(Around::QuickMenu),
        }
    }

    /// `place` is where the menu found stands, from `now` on or since it was first found there: for how long.
    fn stands(&mut self, place: Place, now: Instant) -> Duration {
        let since = match self.standing {
            Some((at, since)) if at.same(&place) => since,
            _ => {
                self.standing = Some((place, now));
                now
            }
        };
        now.saturating_duration_since(since)
    }

    /// The open menu is at `place`.
    fn settles(&mut self, place: Option<Place>) {
        self.place = place;
        self.standing = None;
        if let Some(place) = place {
            self.known[usize::from(place.menu != Around::Wheel)] = Some(place);
        }
    }

    /// The open menu goes, for `why`.
    fn goes(&mut self, why: Went, now: Instant) {
        if let Seen::Open(menu) = self.seen {
            self.went = Some((menu, why, self.opened.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))));
        }
    }

    /// [`Watcher::reset`], for `why`.
    fn rest(&mut self, why: Went, now: Instant) {
        self.goes(why, now);
        *self = Self { went: self.went.take(), missed: self.missed.take(), known: self.known, taller: self.taller, ..Self::default() };
    }

    /// VRChat's log says a room was left or joined: its menus closed for the load, whatever its last frames show.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn left_world(&mut self, now: Instant) {
        self.rest(Went::World, now);
    }

    /// An open menu whose frames stopped, every [`NO_FRAME`] they do: a new capture is due, whose first frame is what VRChat's window shows now. A picture that does not
    /// change gives no frame of its own.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn starved(&mut self, now: Instant) -> bool {
        let since = self.last_frame.max(self.anew);
        let due = matches!(self.seen, Seen::Open(_)) && since.is_some_and(|t| now.saturating_duration_since(t) >= NO_FRAME);
        if due {
            self.anew = Some(now);
        }
        due
    }

    /// Whether the capture should run: there is something to look for.
    pub fn wants_frames(&self) -> bool {
        self.seen != Seen::Resting
    }

    /// How long since the last look before the next: none just after a key, which is when a menu opens or closes.
    pub fn look_every(&self, now: Instant) -> Duration {
        match self.seen {
            Seen::Open(_) if !self.until.is_some_and(|u| now < u) => LOOK_EVERY,
            _ => Duration::ZERO,
        }
    }

    /// A key pressed with the game in front, and what it does. Esc closes whichever shows, R the wheel: the panels go at that very moment rather than after
    /// VRChat's own closing. R over the Quick Menu closes nothing.
    pub fn pressed(&mut self, key: MenuKey, now: Instant) {
        self.fresh = (self.seen == Seen::Resting).then_some(now);
        self.tried = (!matches!(self.seen, Seen::Open(_))).then_some(Missed { key, looks: 0, wheel: None, row: None });
        self.key(now);
        self.going = None;
        self.early = key == MenuKey::R;
        if let Seen::Open(menu) = self.seen {
            self.early = false;
            if key == MenuKey::Esc || menu == Around::Wheel {
                self.goes(Went::Key(key), now);
                self.going = Some((menu, now + STILL_GOING));
                self.seen = Seen::Looking;
                self.candidate = None;
                self.standing = None;
                self.place = None;
                self.hits = 0;
                self.confirm_by = None;
            }
        }
    }

    /// VRChat's window has the keyboard again (batch 1202): a look as after a key, with nothing pressed (`desk_shared::Refocus`). Coming back is no key, and
    /// without this nothing looked: a menu let go while frames stopped stayed closed.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn refocused(&mut self, now: Instant) {
        self.key(now);
    }

    /// A key was pressed with the game in front.
    fn key(&mut self, now: Instant) {
        self.until = Some(now + LOOK_AFTER_KEY);
        self.last_frame.get_or_insert(now);
        if self.seen == Seen::Resting {
            self.seen = Seen::Looking;
            self.candidate = None;
            self.hits = 0;
        }
    }

    /// A new frame's look. Returns what is seen now.
    pub fn frame(&mut self, found: Option<Around>, now: Instant) -> Seen {
        self.frame_coming(found, false, now)
    }

    /// A new frame's look, with whether the wheel's rim is in place ([`wheel_coming`]).
    pub fn frame_coming(&mut self, found: Option<Around>, coming: bool, now: Instant) -> Seen {
        self.looked(MenuSight { menu: found, coming, left: Some(0), ..MenuSight::default() }, now)
    }

    /// A new frame's look, whole ([`super::find_menu::look`]).
    pub fn looked(&mut self, look: MenuSight, now: Instant) -> Seen {
        let MenuSight { menu: found, place, coming, left, wheel_near, row_near, taller } = look;
        self.last_frame = Some(now);
        // Twice running, as for a menu: one picture of it sliding or fading in says little.
        self.otherwise = if taller.is_some_and(|t| t != self.taller) { self.otherwise + 1 } else { 0 };
        if self.otherwise >= LOOKS_TO_OPEN {
            self.taller = !self.taller;
            self.otherwise = 0;
        }
        if let Some(tried) = self.tried.as_mut() {
            tried.looks += 1;
            if let Some(near) = wheel_near.filter(|n| tried.wheel.is_none_or(|w| n.1.of() > w.1.of())) {
                tried.wheel = Some(near);
            }
            if let Some(near) = row_near.filter(|n| tried.row.is_none_or(|r| n.1 > r.1)) {
                tried.row = Some(near);
            }
        }
        match self.seen {
            Seen::Resting => {}
            Seen::Looking => {
                if let (Some(menu), Some(at), Some(_)) = (found, self.fresh, place) {
                    if now.saturating_duration_since(at) < TOO_SOON {
                        self.going = Some((menu, at + STILL_GOING));
                        self.tried = None;
                    }
                    self.fresh = None;
                }
                let found = found.filter(|f| !self.going.is_some_and(|(menu, until)| menu == *f && now < until));
                let on_rim = found.is_none() && coming && self.early;
                let found = if on_rim { Some(Around::Wheel) } else { found };
                let place = if on_rim { self.known(Around::Wheel) } else { place.filter(|_| found.is_some()) };
                let stood = match place {
                    Some(at) => self.stands(at, now),
                    None => {
                        self.standing = None;
                        Duration::ZERO
                    }
                };
                if found.is_some() && found == self.candidate && (place.is_none() || !stood.is_zero()) {
                    self.hits += 1;
                } else {
                    self.candidate = found;
                    self.hits = u32::from(found.is_some());
                }
                let there = place.is_none_or(|at| self.known(at.menu) == Some(at) || self.hits >= LOOKS_AT_REST && stood >= STILL_FOR);
                if self.hits >= LOOKS_TO_OPEN && there {
                    self.settles(place);
                    if !on_rim {
                        self.tried = None;
                    }
                    self.seen = Seen::Open(found.expect("hits count a found menu"));
                    self.misses = 0;
                    self.until = None;
                    self.early = false;
                    self.confirm_by = on_rim.then_some(now + TO_CONFIRM);
                    self.opened = Some(now);
                    self.there = Some(now);
                    self.anew = None;
                }
            }
            Seen::Open(menu) => {
                let row = found.is_none() && menu == Around::QuickMenu;
                let unclear_for = self.there.map_or(Duration::MAX, |t| now.saturating_duration_since(t));
                let place = place.filter(|_| found == Some(menu));
                // It slides: closing, or to a new place, where it is again once it stands still.
                let moved = place.is_some_and(|p| self.place.is_some_and(|was| !was.same(&p)));
                let sliding = moved && place.is_some_and(|p| self.stands(p, now) < STILL_ELSEWHERE_FOR);
                let there = !sliding && (found == Some(menu) || row && left.is_some_and(|n| n >= ICONS_TO_STAY));
                // (`None` left: a frame from before it opened, whose icons nobody asked for)
                let unclear = sliding && unclear_for < MOVES_AT_MOST || row && left.is_none_or(|n| n > ICONS_GONE) && unclear_for < UNCLEAR_AT_MOST;
                if there {
                    if place.is_some() {
                        self.settles(if moved { place } else { self.place.or(place) });
                        self.tried = None;
                    }
                    self.misses = 0;
                    self.confirm_by = None;
                    self.there = Some(now);
                } else if !unclear && self.confirm_by.is_none() {
                    self.misses += 1;
                    if !sliding {
                        self.standing = None;
                    }
                    let asked = self.until.is_some_and(|u| now < u);
                    if self.misses >= if asked { LOOKS_TO_CLOSE } else { LOOKS_TO_CLOSE_UNASKED } {
                        // Gone, or become the other one. After a key it goes on looking for what is left of that key's time: if the menu was still
                        // there it comes back, and the next menu does not need a new capture.
                        self.goes(Went::NotSeen { looks: self.misses, icons: left.filter(|_| row), other: found }, now);
                        self.candidate = found;
                        self.hits = u32::from(found.is_some());
                        self.seen = if found.is_some() || asked { Seen::Looking } else { Seen::Resting };
                        self.until = if found.is_some() { Some(now + LOOK_AFTER_KEY) } else { self.until.filter(|_| asked) };
                        if self.until.is_none() {
                            self.last_frame = None;
                        }
                    }
                }
            }
        }
        self.tick(now)
    }

    /// Time passing: a look that found nothing ends; frames that stopped close what shows.
    pub fn tick(&mut self, now: Instant) -> Seen {
        match self.seen {
            Seen::Resting => {}
            Seen::Looking => {
                if self.until.is_none_or(|u| now >= u) {
                    self.missed = self.tried.take().filter(|t| t.key == MenuKey::R || t.row.is_some_and(|(_, icons)| icons >= ICONS_TO_STAY));
                    self.reset();
                }
            }
            Seen::Open(_) => {
                if self.last_frame.is_none_or(|f| now.saturating_duration_since(f) >= NO_FRAME_AT_MOST) {
                    self.rest(Went::NoFrame, now);
                } else if self.confirm_by.is_some_and(|by| now >= by) {
                    self.missed = self.tried.take();
                    self.rest(Went::RimOnly, now);
                }
            }
        }
        self.seen
    }

    /// The game went behind another window, closed, or the setting went off: nothing shows, nothing is looked for.
    pub fn reset(&mut self) {
        self.rest(Went::Reset, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Real frames: `testdata/<what>_<width>x<height>_<x0>_<y0>.png`, the part of a real VRChat frame at that window size that
    /// a look reads (see `scripts/orbit-fixtures.py`), and whether it shows a menu by its first word: wheel, qm or none.
    fn frames() -> Vec<(String, Vec2, Vec<u8>, u32, u32, u32, u32)> {
        frames_in("")
    }

    fn frames_in(folder: &str) -> Vec<(String, Vec2, Vec<u8>, u32, u32, u32, u32)> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata").join(folder);
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).expect("the real frames") {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            // The folder also holds the camera tools' own pictures: only the frames named by what they show are read here.
            let shows = name.split('-').next().unwrap_or_default().split('_').next().unwrap_or_default();
            if path.extension().is_none_or(|e| e != "png") || !["wheel", "qm", "none"].contains(&shows) {
                continue;
            }
            let fields: Vec<&str> = name.split('_').collect();
            let size: Vec<f32> = fields[fields.len() - 3].split('x').map(|v| v.parse().unwrap()).collect();
            let (x0, y0): (u32, u32) = (fields[fields.len() - 2].parse().unwrap(), fields[fields.len() - 1].parse().unwrap());
            let image = image::open(&path).unwrap().to_rgba8();
            let (w, h) = image.dimensions();
            let bgra: Vec<u8> = image.pixels().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
            out.push((name, vec2(size[0], size[1]), bgra, x0, y0, w, h));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// A Mac's full screen (1470 x 956), from the session of 2026-12-23 (`testdata/mac`, the row's own strip): the row lies 7 units lower
    /// there, and bright signs behind it left too few icons. Every menu is found, with room to spare, and nothing else is one.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_quick_menu_is_found_on_a_mac_with_bright_signs_behind_its_row() {
        let frames = frames_in("mac");
        assert_eq!(frames.len(), 7);
        for (name, client, bgra, x0, y0, width, height) in &frames {
            let part = Part { x0: *x0, y0: *y0, width: *width, height: *height, stride: width * 4, bgra };
            let found = icons_found(&part, *client);
            if name.starts_with("qm") {
                assert!(found > ICONS_NEEDED, "{name}: {found} icons");
            } else {
                assert!(found <= 1, "{name}: {found} icons on a frame without it");
            }
        }
    }

    #[test]
    fn real_frames_say_what_they_show() {
        let frames = frames();
        assert!(frames.len() >= 40, "{}", frames.len());
        for (name, client, bgra, x0, y0, width, height) in &frames {
            let part = Part { x0: *x0, y0: *y0, width: *width, height: *height, stride: width * 4, bgra };
            let kind = name.split(['-', '_']).next().unwrap();
            let row = name.contains("-row");
            if row {
                let found = icons_found(&part, *client);
                match kind {
                    "qm" => assert!(found >= ICONS_NEEDED, "{name}: {found} icons"),
                    _ => assert!(found < ICONS_NEEDED, "{name}: {found} icons on a frame without it"),
                }
            } else {
                // The headset reader looks inside the wheel so that our
                // own ring, even if still present, cannot confirm it.
                let (center, radius) = zones::wheel(*client);
                let hub = super::super::qm_buttons::wheel_hub(|x, y| part.grey(center.x + x * radius / 100., center.y + y * radius / 100.));
                assert_eq!(hub, kind == "wheel", "{name}: wheel hub");
                let (edge, uniform, line) = wheel_scores(&part, *client);
                let seen = edge >= WHEEL_EDGE && uniform >= WHEEL_UNIFORM && line >= WHEEL_LINE;
                match kind {
                    "wheel" => {
                        assert!(seen, "{name}: {edge} {uniform} {line}");
                    }
                    _ => {
                        assert!(!seen, "{name}: {edge} {uniform} {line} on a frame without it");
                        assert!(!wheel_coming(&part, *client) || kind == "qm", "{name}: a rim at {edge} where there is none");
                    }
                }
            }
        }
    }

    /// What [`camera_panel`] finds on a whole frame, read through the same parts as the capture reads.
    fn panel_on(path: &Path) -> (Vec2, Option<Rect>) {
        let image = image::open(path).unwrap().to_rgba8();
        let (w, h) = image.dimensions();
        let bgra: Vec<u8> = image.pixels().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        (vec2(w as f32, h as f32), camera_panel_in(&bgra, w, h))
    }

    /// L-desk-camera: VRChat's camera panel on the desktop, on real frames (`testdata_camera/desktop`): bright and dark worlds, a dark room hiding one side of its rim,
    /// flying, 960 x 540, Enzo's own picture (cut by hand, 1276 x 704); and frames without it that look most like it: a dark window centred in a corridor, the Quick
    /// Menu, its camera page, the moment after Esc.
    #[test]
    fn the_desktop_camera_panel_is_found_on_real_frames_and_nowhere_else() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/desktop");
        let mut seen = 0;
        for entry in std::fs::read_dir(dir).expect("the real frames") {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            let (client, found) = panel_on(&path);
            if name.starts_with("none") {
                assert_eq!(found, None, "{name}: a panel where there is none");
                continue;
            }
            let found = found.unwrap_or_else(|| panic!("{name}: the panel was not found"));
            // Measured by hand on each: the rim's outside.
            let want = match name.as_str() {
                "panel-full-cut" => Rect::from_min_max(pos2(329.0, 174.0), pos2(947.0, 530.0)),
                "panel-forest-960" => Rect::from_min_max(pos2(249.0, 138.0), pos2(711.0, 403.0)),
                // His second window (`logs7/two-vrchats.png`, cut to its client area).
                "panel-full-1066" => Rect::from_min_max(pos2(276.0, 154.0), pos2(790.0, 446.0)),
                _ => Rect::from_min_max(pos2(332.0, 185.0), pos2(948.0, 535.0)),
            };
            assert!((found.min - want.min).length() <= 2.5 && (found.max - want.max).length() <= 2.5, "{name} ({client:?}): {found:?}, not {want:?}");
            seen += 1;
        }
        assert!(seen >= 6, "{seen} frames with the panel");
    }

    #[test]
    fn the_camera_look_takes_only_thin_lines_of_a_frame() {
        let client = vec2(1920.0, 1080.0);
        let share = camera_parts(client).iter().map(|r| r.area()).sum::<f32>() / (client.x * client.y);
        assert!(share < 0.012, "{share}");
    }

    fn panel() -> Rect {
        Rect::from_min_max(pos2(332.0, 185.0), pos2(948.0, 535.0))
    }

    #[test]
    fn the_camera_tools_come_on_two_frames_of_the_panel_and_stay_through_looks_that_cannot_tell() {
        let t0 = Instant::now();
        let mut c = CameraWatch::default();
        assert!(!c.wants_frames(None, t0), "nothing to look for with OSC silent and no menu gone");
        assert!(!c.wants_frames(Some(false), t0));
        assert!(c.wants_frames(Some(true), t0), "VRChat says its camera is open: look");
        assert_eq!(c.frame(Some(panel()), at(t0, 16)), None, "one frame is not enough");
        assert_eq!(c.frame(Some(panel()), at(t0, 33)), Some(panel()));
        // Looks that find nothing and cannot tell (a hitch, the avatar's hand, a dark world) take nothing away, however many in a row.
        for ms in (60..5000).step_by(30) {
            assert_eq!(c.frame(None, at(t0, ms)), Some(panel()), "at {ms}");
            assert_eq!(c.tick(Some(true), at(t0, ms)), Some(panel()));
        }
        // A panel that moved a pixel is the same panel.
        let moved = panel().translate(vec2(1.0, 0.0));
        assert_eq!(c.frame(Some(moved), at(t0, 5100)), Some(panel()));
        assert_eq!(c.take_went(), None);
    }

    /// L-deskcam-glitch: the frames alone take the column away only on evidence: its rim seen gone at its place in [`CAMERA_GONE_LOOKS`] looks over
    /// [`CAMERA_GONE_FOR`], with no look seeing it there in between.
    #[test]
    fn the_rim_seen_gone_long_enough_takes_the_tools_and_less_does_not() {
        let t0 = Instant::now();
        let mut c = CameraWatch::default();
        let gone = CameraLook { found: None, at_shown: Rim::Gone };
        let there = CameraLook { found: Some(panel()), at_shown: Rim::There };
        c.look(there, at(t0, 0));
        c.look(there, at(t0, 30));
        // Three looks see it gone, then one sees it: nothing changes.
        for ms in [60, 90, 120] {
            assert_eq!(c.look(gone, at(t0, ms)), Some(panel()));
        }
        c.look(there, at(t0, 150));
        // Four quick looks are not long enough.
        for ms in [180, 210, 240, 270] {
            assert_eq!(c.look(gone, at(t0, ms)), Some(panel()), "at {ms}");
        }
        // Gone for long enough, in enough looks: it goes, saying why.
        assert_eq!(c.look(gone, at(t0, 180) + CAMERA_GONE_FOR), None);
        assert_eq!(c.take_went(), Some(CameraGone::RimGone));
    }

    /// L-fullscreen-resize: VRChat's window goes full screen (and back) with its camera open. The column's place is the new window's at once, in the turn the size
    /// changed, not the old window's for two looks and then nothing for two more; the frames of the new size then confirm it, to the pixel.
    #[test]
    fn the_camera_panel_follows_the_window_s_size_at_once() {
        let t0 = Instant::now();
        let mut c = CameraWatch::default();
        let (small, full) = (vec2(1280.0, 720.0), vec2(1920.0, 1080.0));
        // Measured at 1080 (`done7-deskcam.md`): the 1280 x 720 rim scaled by 1.5 about the window's centre.
        let at_full = Rect::from_min_max(pos2(498.0, 277.5), pos2(1422.0, 802.5));
        c.follow_size(small);
        c.frame(Some(panel()), at(t0, 16));
        assert_eq!(c.frame(Some(panel()), at(t0, 33)), Some(panel()));
        c.follow_size(small);
        assert_eq!(c.shown(), Some(panel()), "the same size: nothing moves");
        c.follow_size(full);
        assert_eq!(c.shown(), Some(at_full), "full screen: where the panel now is, before any frame");
        // The first frames of the new size find it a pixel off: it stays, and takes the place the frame measured.
        let seen = at_full.translate(vec2(1.0, -1.0));
        assert_eq!(c.frame(Some(seen), at(t0, 60)), Some(seen));
        assert_eq!(c.frame(Some(at_full), at(t0, 90)), Some(seen), "then it is held, as ever");
        // And back to the window.
        c.follow_size(small);
        let back = c.shown().expect("still shown");
        assert!((back.min - panel().min).length() < 1.5 && (back.max - panel().max).length() < 1.5, "{back:?}");
        assert_eq!(c.frame(Some(panel()), at(t0, 120)), Some(panel()));
        // A window of another shape, where the panel does not lie where it was carried: two looks put it where the frames see it, as before.
        c.follow_size(vec2(1600.0, 720.0));
        let elsewhere = Rect::from_min_max(pos2(400.0, 150.0), pos2(1100.0, 550.0));
        c.frame(Some(elsewhere), at(t0, 150));
        c.frame(Some(elsewhere), at(t0, 180));
        c.frame(Some(elsewhere), at(t0, 210));
        assert_eq!(c.frame(Some(elsewhere), at(t0, 240)), Some(elsewhere));
        // Reset (game behind another window): the next size is only taken as it is.
        c.reset();
        c.follow_size(full);
        assert_eq!(c.shown(), None);
    }

    #[test]
    fn vrchat_saying_its_camera_closed_takes_the_tools_at_once() {
        let t0 = Instant::now();
        let mut c = CameraWatch::default();
        c.frame(Some(panel()), at(t0, 16));
        c.frame(Some(panel()), at(t0, 33));
        assert_eq!(c.tick(Some(false), at(t0, 34)), None, "closed over OSC: gone with no look");
        assert!(!c.wants_frames(Some(false), at(t0, 35)));
    }

    #[test]
    fn esc_takes_the_camera_tools_with_the_key_and_its_closing_brings_nothing_back() {
        let t0 = Instant::now();
        let mut c = CameraWatch::default();
        c.frame(Some(panel()), at(t0, 16));
        c.frame(Some(panel()), at(t0, 33));
        c.esc(at(t0, 1000));
        assert_eq!(c.shown(), None);
        // VRChat's panel fades for a moment: that shows nothing.
        for ms in [1016, 1033, 1100, 1300] {
            assert_eq!(c.frame(Some(panel()), at(t0, ms)), None, "at {ms}");
        }
        // Esc again closed the Quick Menu and VRChat's camera is still there: it comes back.
        c.frame(Some(panel()), at(t0, 1400));
        assert_eq!(c.frame(Some(panel()), at(t0, 1430)), Some(panel()));
    }

    #[test]
    fn with_osc_silent_the_camera_is_looked_for_after_a_menu_went_and_while_it_shows() {
        let t0 = Instant::now();
        let mut c = CameraWatch::default();
        c.menu_went(t0);
        assert!(c.wants_frames(None, at(t0, 100)));
        c.frame(Some(panel()), at(t0, 400));
        c.frame(Some(panel()), at(t0, 430));
        assert!(c.wants_frames(None, at(t0, 60_000)), "it shows: looked at as long as it does");
        // With nothing to say it is closed, a panel unseen for a long time goes.
        for ms in (460..3700).step_by(30) {
            c.frame(None, at(t0, ms));
            c.tick(None, at(t0, ms));
        }
        assert_eq!(c.shown(), None);
        assert_eq!(c.take_went(), Some(CameraGone::Unseen));
        assert!(!c.wants_frames(None, at(t0, 60_100)), "gone, and no menu since: no capture");
    }

    /// Frames that stop (a hitch, a loading screen) take nothing away while VRChat says its camera is open; with OSC silent, nothing else can say it, and it goes.
    #[test]
    fn frames_that_stop_take_the_tools_only_when_vrchat_says_nothing() {
        let t0 = Instant::now();
        let mut c = CameraWatch::default();
        c.frame(Some(panel()), at(t0, 16));
        c.frame(Some(panel()), at(t0, 33));
        assert_eq!(c.tick(Some(true), at(t0, 33) + NO_FRAME * 5), Some(panel()));
        assert_eq!(c.tick(None, at(t0, 33) + NO_FRAME * 5), None);
    }

    /// One frame of the panel cut from a real one, scaled to `client` (VRChat's panel scales with the window's height: 540, 600, 720 and 1080 measured): the parts a
    /// look reads, as BGRA.
    fn frame_at(name: &str, client: Vec2) -> Vec<u8> {
        scaled_to(&real_frame(name), client)
    }

    fn real_frame(name: &str) -> image::RgbaImage {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/desktop").join(name);
        image::open(path).unwrap().to_rgba8()
    }

    fn scaled_to(image: &image::RgbaImage, client: Vec2) -> Vec<u8> {
        let (w, h) = (client.x as u32, client.y as u32);
        // Scaled by the height about the centre; a wider or narrower window gets the world's edges stretched to its sides, the panel staying as the height scales it.
        let k = client.y / image.height() as f32;
        let scaled = image::imageops::resize(image, (image.width() as f32 * k).round() as u32, h, image::imageops::FilterType::Triangle);
        let mut out = image::imageops::resize(&scaled, w, h, image::imageops::FilterType::Triangle);
        let left = (w as i64 - scaled.width() as i64) / 2;
        image::imageops::overlay(&mut out, &scaled, left, 0);
        out.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect()
    }

    /// The rim's place in `client`, scaled by the height from the 1280 x 720 one.
    fn rim_in(client: Vec2) -> Rect {
        Rect::from_center_size(pos2(client.x / 2.0, client.y / 2.0), vec2(616.0, 350.0) * client.y / 720.0)
    }

    /// L-deskcam-glitch, missing in full screen: the panel at Enzo's screen (2560 x 1440, 16:9, 100 % scale), in his own second window (1066 x 600,
    /// cut from `logs7/two-vrchats.png`), and in windows of other shapes (ultrawide, 4:3) where it scales with the height; in the dark-room frame too.
    #[test]
    fn the_desktop_camera_panel_is_found_at_his_sizes_and_other_shapes() {
        let with = ["panel-bright-station.jpg", "panel-dark-side.jpg", "panel-corridor.jpg"].map(|name| (name, real_frame(name)));
        let without = [("none-after-esc.jpg", None), ("none-street.jpg", Some(Rim::Gone))].map(|(name, want)| (name, want, real_frame(name)));
        for client in [vec2(2560.0, 1440.0), vec2(3440.0, 1440.0), vec2(1440.0, 1080.0)] {
            for (name, image) in &with {
                let bgra = scaled_to(image, client);
                let parts = camera_parts_in(&bgra, client.x as u32, client.y as u32);
                let found = camera_panel(&parts, client).unwrap_or_else(|| panic!("{name} at {client:?}: not found"));
                let want = rim_in(client);
                let slack = 2.5 * client.y / 720.0;
                assert!((found.min - want.min).length() <= slack && (found.max - want.max).length() <= slack, "{name} at {client:?}: {found:?}, not {want:?}");
                assert_eq!(camera_rim_at(&parts, client, want), Rim::There, "{name} at {client:?}");
            }
            // Without the panel: a dark corridor where nothing can be told (never "there"), and a bright street where it is clearly gone.
            for (name, want, image) in &without {
                let bgra = scaled_to(image, client);
                let parts = camera_parts_in(&bgra, client.x as u32, client.y as u32);
                assert_eq!(camera_panel(&parts, client), None, "{name} at {client:?}");
                let rim = camera_rim_at(&parts, client, rim_in(client));
                assert_ne!(rim, Rim::There, "{name} at {client:?}");
                if let Some(want) = want {
                    assert_eq!(rim, *want, "{name} at {client:?}");
                }
            }
        }
        let two = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/desktop/panel-full-1066.jpg");
        let (client, found) = panel_on(&two);
        assert_eq!(client, vec2(1066.0, 600.0));
        let found = found.expect("his second window");
        assert!((found.width() - 514.0).abs() <= 3.0 && (found.center() - pos2(533.0, 300.0)).length() <= 3.0, "{found:?}: scaled with the height (616 x 600 / 720)");
    }

    /// What a look costs the looks' thread at Enzo's screen size: the search at every size, and the look while the panel shows, which only checks its rim.
    #[test]
    fn what_a_camera_look_costs_at_his_screen_size() {
        let client = vec2(2560.0, 1440.0);
        let bgra = frame_at("panel-bright-station.jpg", client);
        let parts = camera_parts_in(&bgra, 2560, 1440);
        // How often a rim is looked for in a line of the picture, which is what a look costs: what a clock says of it on a loaded
        // computer held three releases (2026-11).
        let looked = |shown: Option<Rect>| {
            LOOKED.set(0);
            std::hint::black_box(camera_look(&parts, client, shown, true));
            LOOKED.get()
        };
        let (search, held) = (looked(None), looked(Some(rim_in(client))));
        assert!(held > 0 && held * 10 < search, "the look while shown checks the rim only: {held}, a search {search}");
    }

    /// L-deskcam-glitch, blinking: a replay of looks at real frames in which one look in three cannot tell (the world gone pitch dark around and inside the panel) and
    /// one in seven is a flash over everything: the column comes once and never goes; then VRChat's camera closes with no word from OSC (the frame after Esc, with
    /// a bright street where the rim was), and it goes once, within half a second. (In a dark world nothing can tell it is gone, and OSC's word is what closes it.)
    #[test]
    fn a_replay_with_ambiguous_frames_never_flickers() {
        let client = vec2(2560.0, 1440.0);
        let (w, h) = (client.x as u32, client.y as u32);
        let shown_frames: Vec<Vec<u8>> = ["panel-bright-station.jpg", "panel-dark-side.jpg", "panel-corridor.jpg", "panel-flying.jpg"].iter().map(|n| frame_at(n, client)).collect();
        let dark: Vec<u8> = shown_frames[1].iter().enumerate().map(|(i, v)| if i % 4 == 3 { 255 } else { v / 9 }).collect();
        let flash: Vec<u8> = shown_frames[0].iter().enumerate().map(|(i, v)| if i % 4 == 3 { 255 } else { v.saturating_add(70) }).collect();
        // VRChat's camera closed, over a bright street (where its rim was, the street's bright walls: clearly gone).
        let gone = frame_at("none-street.jpg", client);
        let t0 = Instant::now();
        let mut c = CameraWatch::default();
        let (mut changes, mut was) = (0, None);
        let mut unclear = 0;
        // The frames repeat every 84 looks, and which of them cannot tell every 21: three times through those, from the start of a round.
        for n in 336..400u64 {
            let bgra = if n % 3 == 2 { &dark } else if n % 7 == 6 { &flash } else { &shown_frames[(n % 4) as usize] };
            let parts = camera_parts_in(bgra, w, h);
            let look = camera_look(&parts, client, c.shown(), true);
            unclear += u32::from(look.at_shown != Rim::There && c.shown().is_some());
            let now = at(t0, n * 30);
            c.look(look, now);
            let shown = c.tick(Some(true), now);
            if shown.is_some() != was.is_some() {
                changes += 1;
            }
            was = shown;
        }
        assert_eq!(changes, 1, "it came once and stayed");
        assert!(unclear > 15, "the replay had {unclear} looks that did not see the rim there: it is a test of something");
        let parts = camera_parts_in(&gone, w, h);
        let mut went_at = None;
        for n in 400..440u64 {
            let now = at(t0, n * 30);
            c.look(camera_look(&parts, client, c.shown(), true), now);
            if c.tick(Some(true), now).is_none() {
                went_at = Some(n);
                break;
            }
        }
        let went_at = went_at.expect("the panel's closing seen");
        assert!((went_at - 400) * 30 <= 500, "gone {} ms after", (went_at - 400) * 30);
        assert_eq!(c.take_went(), Some(CameraGone::RimGone));
    }

    #[test]
    fn looks_take_only_small_parts_of_a_frame() {
        let client = vec2(1920.0, 1080.0);
        let [wheel, row] = parts(client);
        let share = (wheel.area() + row.area()) / (client.x * client.y);
        assert!(share < 0.12, "{share}");
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn a_key_alone_opens_nothing_and_ends_without_a_menu() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        assert_eq!(w.seen(), Seen::Resting);
        assert!(!w.wants_frames(), "no capture at rest");
        w.key(t0);
        assert_eq!(w.seen(), Seen::Looking);
        assert!(w.wants_frames());
        for ms in (0..1400).step_by(100) {
            assert_eq!(w.frame(None, at(t0, ms)), Seen::Looking, "at {ms}");
        }
        assert_eq!(w.tick(at(t0, 1600)), Seen::Resting);
        assert!(!w.wants_frames());
    }

    #[test]
    fn it_takes_two_looks_in_a_row_to_open_and_one_frame_is_no_menu() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.key(t0);
        assert_eq!(w.frame(Some(Around::Wheel), at(t0, 50)), Seen::Looking);
        assert_eq!(w.frame(None, at(t0, 100)), Seen::Looking, "only one, then nothing");
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 150)), Seen::Looking);
        assert_eq!(w.frame(Some(Around::Wheel), at(t0, 200)), Seen::Looking, "two different ones");
        assert_eq!(w.frame(Some(Around::Wheel), at(t0, 250)), Seen::Open(Around::Wheel));
    }

    #[test]
    fn it_goes_when_the_menu_goes_without_a_key() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.key(t0);
        w.frame(Some(Around::QuickMenu), at(t0, 50));
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 100)), Seen::Open(Around::QuickMenu));
        // It stays open long after the key, and through one bad frame.
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 9000)), Seen::Open(Around::QuickMenu));
        assert_eq!(w.frame(None, at(t0, 9100)), Seen::Open(Around::QuickMenu));
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 9200)), Seen::Open(Around::QuickMenu));
        // No key: the menu closed on its own, or a sub-page slides, which takes more looks.
        assert_eq!(w.frame(None, at(t0, 9300)), Seen::Open(Around::QuickMenu));
        assert_eq!(w.frame(None, at(t0, 9360)), Seen::Open(Around::QuickMenu));
        assert_eq!(w.frame(None, at(t0, 9420)), Seen::Resting);
        assert!(!w.wants_frames(), "the capture stops");
    }

    #[test]
    fn a_key_makes_it_follow_at_each_frame_and_only_then() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.key(t0);
        assert_eq!(w.look_every(at(t0, 10)), Duration::ZERO, "opening");
        w.frame(Some(Around::Wheel), at(t0, 200));
        // Two frames in a row are enough, and they come a frame apart.
        assert_eq!(w.frame(Some(Around::Wheel), at(t0, 216)), Seen::Open(Around::Wheel));
        assert_eq!(w.look_every(at(t0, 217)), LOOK_EVERY, "open, and nothing asked");
        // A key that does not close it by itself: two frames after the menu starts to go.
        w.key(at(t0, 5000));
        assert_eq!(w.look_every(at(t0, 5001)), Duration::ZERO);
        assert_eq!(w.frame(None, at(t0, 5050)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame(None, at(t0, 5066)), Seen::Looking, "gone, with the capture kept for the next menu");
        assert_eq!(w.look_every(at(t0, 5067)), Duration::ZERO);
        assert!(w.wants_frames());
        // That time runs out, as any look does.
        assert_eq!(w.tick(at(t0, 6600)), Seen::Resting);
        assert!(!w.wants_frames());
    }

    #[test]
    fn the_key_that_closes_a_menu_takes_the_panels_at_once_through_its_closing() {
        for (menu, key) in [(Around::Wheel, MenuKey::R), (Around::Wheel, MenuKey::Esc), (Around::QuickMenu, MenuKey::Esc)] {
            let t0 = Instant::now();
            let mut w = Watcher::default();
            w.pressed(key, t0);
            w.frame(Some(menu), at(t0, 50));
            assert_eq!(w.frame(Some(menu), at(t0, 66)), Seen::Open(menu));
            // The panels go with the key, with no look at all.
            w.pressed(key, at(t0, 5000));
            assert_eq!(w.tick(at(t0, 5000)), Seen::Looking, "{menu:?}");
            // VRChat's menu still looks like itself for a while: that opens nothing.
            for ms in [5016, 5032, 5048, 5100, 5200, 5300] {
                assert_eq!(w.frame(Some(menu), at(t0, ms)), Seen::Looking, "{menu:?} at {ms}");
            }
            // Gone: the capture stays for what is left of the key's time, then rests.
            assert_eq!(w.frame(None, at(t0, 5340)), Seen::Looking);
            assert_eq!(w.tick(at(t0, 6600)), Seen::Resting);
        }
    }

    #[test]
    fn right_after_r_the_wheels_rim_starts_it_and_the_whole_of_it_must_follow() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.pressed(MenuKey::R, t0);
        assert_eq!(w.frame_coming(None, false, at(t0, 200)), Seen::Looking);
        assert_eq!(w.frame_coming(None, true, at(t0, 220)), Seen::Looking, "one frame is no wheel");
        assert_eq!(w.frame_coming(None, true, at(t0, 236)), Seen::Open(Around::Wheel));
        // Not whole yet: that is its opening, no reason to go.
        assert_eq!(w.frame_coming(None, true, at(t0, 260)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame_coming(None, true, at(t0, 280)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame_coming(None, true, at(t0, 296)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame_coming(Some(Around::Wheel), true, at(t0, 310)), Seen::Open(Around::Wheel));
        // Whole once: from now on as any wheel, a long time on.
        assert_eq!(w.frame(None, at(t0, 800)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame(Some(Around::Wheel), at(t0, 860)), Seen::Open(Around::Wheel));
    }

    #[test]
    fn a_rim_that_never_becomes_a_wheel_goes_again() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.pressed(MenuKey::R, t0);
        w.frame_coming(None, true, at(t0, 220));
        assert_eq!(w.frame_coming(None, true, at(t0, 236)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame_coming(None, false, at(t0, 300)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame_coming(None, false, at(t0, 236) + TO_CONFIRM), Seen::Resting);
    }

    #[test]
    fn only_r_with_nothing_showing_can_start_on_the_rim() {
        let t0 = Instant::now();
        // Esc opens no wheel.
        let mut w = Watcher::default();
        w.pressed(MenuKey::Esc, t0);
        w.frame_coming(None, true, at(t0, 100));
        assert_eq!(w.frame_coming(None, true, at(t0, 116)), Seen::Looking);
        // R over the Quick Menu opens no wheel.
        let mut w = Watcher::default();
        w.pressed(MenuKey::Esc, t0);
        w.frame(Some(Around::QuickMenu), at(t0, 50));
        w.frame(Some(Around::QuickMenu), at(t0, 66));
        w.frame(Some(Around::QuickMenu), at(t0, 500));
        w.pressed(MenuKey::R, at(t0, 510));
        w.frame_coming(Some(Around::QuickMenu), true, at(t0, 530));
        assert_eq!(w.frame_coming(Some(Around::QuickMenu), true, at(t0, 546)), Seen::Open(Around::QuickMenu));
        // The wheel R just closed: its rim stays through its closing, and opens nothing.
        let mut w = Watcher::default();
        w.pressed(MenuKey::R, t0);
        w.frame(Some(Around::Wheel), at(t0, 50));
        w.frame(Some(Around::Wheel), at(t0, 66));
        w.frame(Some(Around::Wheel), at(t0, 500));
        w.pressed(MenuKey::R, at(t0, 510));
        w.frame_coming(None, true, at(t0, 530));
        assert_eq!(w.frame_coming(None, true, at(t0, 546)), Seen::Looking);
    }

    #[test]
    fn a_menu_the_key_did_not_close_comes_back() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.pressed(MenuKey::Esc, t0);
        w.frame(Some(Around::QuickMenu), at(t0, 50));
        w.frame(Some(Around::QuickMenu), at(t0, 66));
        w.pressed(MenuKey::Esc, at(t0, 5000));
        w.frame(Some(Around::QuickMenu), at(t0, 5340));
        w.frame(Some(Around::QuickMenu), at(t0, 5356));
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 5372)), Seen::Open(Around::QuickMenu));
    }

    #[test]
    fn r_over_the_quick_menu_closes_nothing_and_esc_over_the_wheel_can_bring_it() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.pressed(MenuKey::Esc, t0);
        w.frame(Some(Around::QuickMenu), at(t0, 50));
        w.frame(Some(Around::QuickMenu), at(t0, 66));
        w.frame(Some(Around::QuickMenu), at(t0, 2990));
        w.pressed(MenuKey::R, at(t0, 3000));
        assert_eq!(w.tick(at(t0, 3000)), Seen::Open(Around::QuickMenu));
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 3016)), Seen::Open(Around::QuickMenu));

        let mut w = Watcher::default();
        w.pressed(MenuKey::R, t0);
        w.frame(Some(Around::Wheel), at(t0, 50));
        w.frame(Some(Around::Wheel), at(t0, 66));
        w.pressed(MenuKey::Esc, at(t0, 3000));
        // Another menu is no closing of this one.
        w.frame(Some(Around::QuickMenu), at(t0, 3100));
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 3116)), Seen::Open(Around::QuickMenu));
    }

    #[test]
    fn a_key_pressed_again_at_once_reopens_through_the_closing() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.pressed(MenuKey::R, t0);
        w.frame(Some(Around::Wheel), at(t0, 50));
        w.frame(Some(Around::Wheel), at(t0, 66));
        w.pressed(MenuKey::R, at(t0, 3000));
        w.pressed(MenuKey::R, at(t0, 3100));
        w.frame(Some(Around::Wheel), at(t0, 3300));
        assert_eq!(w.frame(Some(Around::Wheel), at(t0, 3316)), Seen::Open(Around::Wheel));
    }

    #[test]
    fn a_slice_pressed_right_after_opening_keeps_the_panels_through_its_slide() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.key(t0);
        w.frame(Some(Around::Wheel), at(t0, 200));
        w.frame(Some(Around::Wheel), at(t0, 216));
        // Well inside the time of the key that opened it: the slide of a sub-page is not taken for a close.
        assert_eq!(w.frame(None, at(t0, 300)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame(None, at(t0, 360)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame(Some(Around::Wheel), at(t0, 420)), Seen::Open(Around::Wheel));
    }

    #[test]
    fn when_frames_stop_nothing_shows() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.key(t0);
        w.frame(Some(Around::Wheel), at(t0, 50));
        w.frame(Some(Around::Wheel), at(t0, 100));
        assert!(!w.starved(at(t0, 500)));
        assert_eq!(w.tick(at(t0, 500)), Seen::Open(Around::Wheel));
        // No frame is no news while VRChat is in front: a new capture is asked for, now and then, and its first frame says what the window shows.
        assert!(w.starved(at(t0, 700)) && !w.starved(at(t0, 708)));
        assert_eq!(w.tick(at(t0, 700)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame(Some(Around::Wheel), at(t0, 720)), Seen::Open(Around::Wheel));
        assert!(!w.starved(at(t0, 1300)) && w.starved(at(t0, 1330)) && w.starved(at(t0, 1940)));
        // Not one of them either: the panels are not left standing.
        assert_eq!(w.tick(at(t0, 720) + NO_FRAME_AT_MOST), Seen::Resting, "stay away when not sure");
        assert_eq!(w.take_went().map(|(menu, why, _)| (menu, why)), Some((Around::Wheel, Went::NoFrame)));
    }

    /// [`icons_left_at`] with the menu in its usual place, or on a Mac's full screen, 7 units lower.
    fn icons_left(part: &Part, client: Vec2) -> usize {
        let (center, unit) = zones::quick_menu(client);
        let lower = if client.x / client.y == 1470.0 / 956.0 { 7.0 } else { 0.0 };
        icons_left_at(part, center + vec2(0.0, lower * unit), unit)
    }

    /// The real row of icons over crops of real pictures of worlds, blended as VRChat does ([`icons_left_at`]), `bright` times as bright, with a theme's icons at `ink` of
    /// the default's light; `None`: that part of the world with no menu.
    fn over_a_world(row: &image::RgbaImage, world: &image::RgbaImage, at: (u32, u32), bright: f32, ink: Option<f32>) -> Vec<u8> {
        let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        let shown = |v: f32| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        let mut out = Vec::with_capacity((row.width() * row.height() * 4) as usize);
        for (x, y, p) in row.enumerate_pixels() {
            let behind = world.get_pixel(at.0 + x, at.1 + y);
            let icon = ((p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0 - 14.0).clamp(0.0, 65.0) / 65.0;
            for c in [2, 1, 0] {
                let world = (behind[c] as f32 * bright).min(255.0) / 255.0;
                let seen = ink.map_or(world, |ink| shown(linear(p[c] as f32 / 255.0) * (icon * ink + 1.0 - icon) + linear(world) * (0.093 - 0.031 * icon)));
                out.push((seen * 255.0).round().min(255.0) as u8);
            }
            out.push(255);
        }
        out
    }

    /// Production, 2026-12-29: the panels round the Quick Menu came and went at once. Its row lets the world through, and over a bright one, with a darker colour of the
    /// menu's icons, their shades are there in one frame and not in the next: enough to open, not to stay.
    #[test]
    fn over_a_bright_moving_world_the_panels_stay_until_the_menu_goes() {
        let client = vec2(1280.0, 720.0);
        let picture = |path: &str| image::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit").join(path)).unwrap().to_rgba8();
        let row = picture("testdata/qm-forest-1280x720-row_1280x720_488_600.png");
        let worlds = ["panel-bright-station", "none-street", "none-corridor-window"].map(|name| picture(&format!("testdata_camera/desktop/{name}.jpg")));
        let frame = |i: u32, ink: Option<f32>| {
            // Four looks at each, a quarter of a second: a turn of the head.
            let world = &worlds[i as usize / 4 % worlds.len()];
            let (across, down) = (world.width() - row.width(), world.height() - row.height());
            over_a_world(&row, world, (i * 211 % across, i * 97 % down), 3.0, ink)
        };
        fn part<'a>(row: &image::RgbaImage, bgra: &'a [u8]) -> Part<'a> {
            Part { x0: 488, y0: 600, width: row.width(), height: row.height(), stride: row.width() * 4, bgra }
        }
        // A look at the row as `look` does it, there being no wheel.
        let looked = |bgra: &[u8]| {
            let menu = quick_menu_seen(&part(&row, bgra), client).then_some(Around::QuickMenu);
            MenuSight { menu, coming: false, left: menu.is_none().then(|| icons_left(&part(&row, bgra), client)), ..MenuSight::default() }
        };
        let t0 = Instant::now();
        let opened = || {
            let mut w = Watcher::default();
            w.pressed(MenuKey::Esc, t0);
            w.frame(Some(Around::QuickMenu), at(t0, 250));
            assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 266)), Seen::Open(Around::QuickMenu));
            w
        };
        let (mut w, mut before, mut unseen) = (opened(), opened(), 0);
        for i in 0..36 {
            let now = at(t0, 330 + 60 * i as u64);
            let look = looked(&frame(i, Some(0.35)));
            unseen += u32::from(look.menu.is_none());
            before.frame(look.menu, now);
            assert_eq!(w.looked(look, now), Seen::Open(Around::QuickMenu), "frame {i}: {look:?}");
        }
        assert!(unseen >= 5, "{unseen}: these frames are no trouble");
        assert_ne!(before.seen(), Seen::Open(Around::QuickMenu), "by the opening's rule alone they went");
        // Closed by a click beside it, no key: the same worlds with no menu over them.
        for i in 0..3 {
            let look = looked(&frame(i, None));
            assert!(look.menu.is_none() && look.left <= Some(ICONS_GONE), "world {i}: {look:?}");
            w.looked(look, at(t0, 2500 + 60 * i as u64));
        }
        assert_eq!(w.seen(), Seen::Resting, "gone in three looks");
        assert!(matches!(w.take_went(), Some((Around::QuickMenu, Went::NotSeen { looks: 3, .. }, _))));
        assert_eq!(w.take_went(), None, "said once");
    }

    /// Every real frame: what is left of the row tells the Quick Menu from all else, VRChat's Main Menu included, on a screen of a Mac's shape too.
    #[test]
    fn what_is_left_of_the_row_tells_the_quick_menu_from_all_else() {
        for (name, client, bgra, x0, y0, width, height) in frames().iter().chain(&frames_in("mac")).filter(|f| f.0.contains("-row")) {
            let left = icons_left(&Part { x0: *x0, y0: *y0, width: *width, height: *height, stride: width * 4, bgra }, *client);
            if name.starts_with("qm") {
                assert!(left > ICONS_TO_STAY, "{name}: {left} icons left");
            } else {
                // On a Mac's shape a crowded world can look a little like two of them (2026-12-29): that says nothing, and the panels go after [`UNCLEAR_AT_MOST`].
                let most = if client.x / client.y == 1470.0 / 956.0 { ICONS_TO_STAY - 1 } else { ICONS_GONE };
                assert!(left <= most, "{name}: {left} icons left on a frame without it");
            }
        }
    }

    #[test]
    fn looks_that_cannot_tell_keep_the_panels_for_a_while_only() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.pressed(MenuKey::Esc, t0);
        w.frame(Some(Around::QuickMenu), at(t0, 0));
        w.frame(Some(Around::QuickMenu), at(t0, 16));
        let look = |left| MenuSight { left, ..MenuSight::default() };
        // Frames read before it opened say nothing of its icons.
        for ms in [20, 24, 28, 32] {
            assert_eq!(w.looked(look(None), at(t0, ms)), Seen::Open(Around::QuickMenu));
        }
        assert_eq!(w.looked(look(Some(ICONS_TO_STAY)), at(t0, 100)), Seen::Open(Around::QuickMenu));
        for ms in (160..1600).step_by(60) {
            assert_eq!(w.looked(look(Some(2)), at(t0, ms)), Seen::Open(Around::QuickMenu), "at {ms}");
        }
        for ms in [1610, 1670, 1730] {
            w.looked(look(Some(2)), at(t0, ms));
        }
        assert_eq!(w.seen(), Seen::Resting, "never left standing");
    }

    /// On the way to VRChat's Main Menu: a second Esc takes ours with the key, and neither its frames nor the Quick Menu's closing bring them back. A world left or
    /// joined takes them with no look.
    #[test]
    fn a_second_esc_and_a_world_change_take_the_panels_at_once() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.pressed(MenuKey::Esc, t0);
        w.frame(Some(Around::QuickMenu), at(t0, 230));
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 246)), Seen::Open(Around::QuickMenu));
        w.pressed(MenuKey::Esc, at(t0, 300));
        assert_eq!(w.seen(), Seen::Looking);
        for (ms, found) in [(316, Some(Around::QuickMenu)), (332, Some(Around::QuickMenu)), (400, None), (600, None)] {
            assert_eq!(w.frame(found, at(t0, ms)), Seen::Looking);
        }
        assert_eq!(w.take_went(), Some((Around::QuickMenu, Went::Key(MenuKey::Esc), Duration::from_millis(54))));
        let mut w = Watcher::default();
        w.pressed(MenuKey::Esc, t0);
        w.frame(Some(Around::QuickMenu), at(t0, 230));
        w.frame(Some(Around::QuickMenu), at(t0, 246));
        w.left_world(at(t0, 900));
        assert_eq!(w.seen(), Seen::Resting);
        assert!(matches!(w.take_went(), Some((_, Went::World, _))));
    }

    #[test]
    fn one_menu_can_become_the_other() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.key(t0);
        w.frame(Some(Around::Wheel), at(t0, 50));
        w.frame(Some(Around::Wheel), at(t0, 100));
        w.key(at(t0, 2000));
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 2100)), Seen::Open(Around::Wheel));
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 2200)), Seen::Looking, "the wheel's panels go first");
        assert_eq!(w.frame(Some(Around::QuickMenu), at(t0, 2300)), Seen::Open(Around::QuickMenu));
    }

    #[test]
    fn behind_another_window_everything_rests() {
        let t0 = Instant::now();
        let mut w = Watcher::default();
        w.key(t0);
        w.frame(Some(Around::Wheel), at(t0, 50));
        w.frame(Some(Around::Wheel), at(t0, 100));
        w.reset();
        assert_eq!(w.seen(), Seen::Resting);
        assert!(!w.wants_frames());
        assert_eq!(w.frame(Some(Around::Wheel), at(t0, 200)), Seen::Resting, "frames still in the pipe open nothing");
    }
}
